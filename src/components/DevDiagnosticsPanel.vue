<script setup lang="ts">
/**
 * 开发者模式诊断面板（5.9）：纯只读展示 + 复制脱敏诊断包 / 清空内存轨迹。
 * - 诊断报告来自 run_dev_diagnostics_cmd；
 * - 轨迹列表来自 get_dev_traces（后端的 100 条内存 Ring Buffer，展示时新的在前）；
 * - 复制内容来自 export_dev_diagnostic_bundle（后端已做 sanitize_secret 脱敏）。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  AlertTriangle,
  Check,
  ClipboardCopy,
  LoaderCircle,
  RefreshCw,
  Trash2,
} from 'lucide-vue-next'
import {
  clearDevTraces,
  exportDevDiagnosticBundle,
  getDevTraces,
  runDevDiagnosticsCmd,
  type DevDiagnosticsReport,
  type DevTraceEntry,
} from '@/api/dev'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'

interface MetricItem {
  label: string
  value: string
  hint?: string
}

const app = useAppStore()

const report = ref<DevDiagnosticsReport | null>(null)
const traces = ref<DevTraceEntry[]>([])
const loading = ref(false)
const exporting = ref(false)
const clearing = ref(false)
const error = ref('')
const copied = ref(false)
const refreshedAt = ref<number | null>(null)

let copiedTimer: ReturnType<typeof setTimeout> | null = null

/** 后端 snapshot 为旧 → 新，界面按最新在前展示。 */
const recentTraces = computed<DevTraceEntry[]>(() => [...traces.value].reverse())

const metrics = computed<MetricItem[]>(() => {
  const r = report.value
  if (!r) return []
  const asrHint = r.asrActiveKind
    ? `${r.asrActiveKind} · 在途 ${r.asrInFlight}`
    : `在途 ${r.asrInFlight}`
  const items: MetricItem[] = [
    { label: '应用版本', value: `v${r.appVersion}` },
    { label: '操作系统', value: `${r.os} · ${r.arch}` },
    { label: 'SQLite user_version', value: String(r.sqliteUserVersion) },
    { label: 'WAL 体积', value: formatBytes(r.walSizeBytes) },
    { label: 'TTS 缓存', value: formatBytes(r.ttsCacheBytes) },
    { label: '已导入书本', value: String(r.booksCount) },
    { label: '素材总数', value: String(r.materialsCount) },
    { label: '阅读篇目', value: String(r.readingPassagesCount) },
    { label: '生词', value: String(r.vocabWordsCount) },
    {
      label: 'LLM 配置',
      value: r.llmConfigured ? '已配置' : '未配置',
      hint: r.llmConfigured && r.llmModelName ? r.llmModelName : undefined,
    },
    { label: 'ASR 引擎', value: r.asrEngineLoaded ? '已加载' : '未加载', hint: asrHint },
    { label: 'Harper GEC', value: r.harperGecLoaded ? '已加载' : '未加载' },
    {
      label: '活跃任务',
      value: String(r.activeTaskCount),
      hint: r.activeTaskIds.length > 0 ? r.activeTaskIds.join('、') : undefined,
    },
  ]
  return items
})

function formatBytes(bytes: number): string {
  const value = Number.isFinite(bytes) ? Math.max(0, bytes) : 0
  if (value < 1024) return `${value} B`
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`
  return `${(value / (1024 * 1024)).toFixed(2)} MB`
}

function formatTimestamp(timestampMs: number): string {
  const date = new Date(timestampMs)
  if (Number.isNaN(date.getTime())) return '--'
  const pad = (value: number): string => String(value).padStart(2, '0')
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
}

function formatClock(timestampMs: number): string {
  const date = new Date(timestampMs)
  const pad = (value: number): string => String(value).padStart(2, '0')
  return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
}

async function refresh(): Promise<void> {
  if (loading.value) return
  loading.value = true
  error.value = ''
  try {
    // 两个命令分别覆盖「诊断报告」与「最近轨迹」；轨迹以 get_dev_traces 为准。
    const [nextReport, nextTraces] = await Promise.all([runDevDiagnosticsCmd(), getDevTraces()])
    report.value = nextReport
    traces.value = nextTraces
    refreshedAt.value = Date.now()
  } catch (err) {
    error.value = errorMessage(err, '读取诊断信息失败')
  } finally {
    loading.value = false
  }
}

/** 剪贴板写入：优先 Clipboard API，失败时退回隐藏 textarea + execCommand，并保留错误处理。 */
async function writeClipboard(text: string): Promise<void> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text)
      return
    } catch {
      /* 权限被拒绝或非安全上下文：尝试降级方案 */
    }
  }
  if (typeof document === 'undefined') throw new Error('剪贴板不可用')
  const area = document.createElement('textarea')
  area.value = text
  area.setAttribute('readonly', '')
  area.style.position = 'fixed'
  area.style.top = '-1000px'
  area.style.opacity = '0'
  document.body.appendChild(area)
  area.select()
  let ok = false
  try {
    ok = document.execCommand('copy')
  } finally {
    area.remove()
  }
  if (!ok) throw new Error('剪贴板写入被拒绝')
}

async function copyBundle(): Promise<void> {
  if (exporting.value) return
  exporting.value = true
  copied.value = false
  try {
    const bundle = await exportDevDiagnosticBundle()
    if (!bundle) throw new Error('诊断包内容为空')
    await writeClipboard(bundle)
    copied.value = true
    app.toast('success', '已复制脱敏诊断包，可直接粘贴给 AI')
    if (copiedTimer !== null) clearTimeout(copiedTimer)
    copiedTimer = setTimeout(() => {
      copied.value = false
      copiedTimer = null
    }, 2500)
  } catch (err) {
    app.toast('error', `复制诊断包失败：${errorMessage(err, '无法写入剪贴板')}`)
  } finally {
    exporting.value = false
  }
}

async function handleClearTraces(): Promise<void> {
  if (clearing.value) return
  clearing.value = true
  try {
    await clearDevTraces()
    traces.value = []
    if (report.value) report.value = { ...report.value, recentTraces: [] }
    app.toast('success', '已清空 IPC 轨迹')
  } catch (err) {
    app.toast('error', `清空轨迹失败：${errorMessage(err)}`)
  } finally {
    clearing.value = false
  }
}

onMounted(() => {
  void refresh()
})

onBeforeUnmount(() => {
  if (copiedTimer !== null) {
    clearTimeout(copiedTimer)
    copiedTimer = null
  }
})
</script>

<template>
  <section class="dev-panel" aria-label="开发者诊断">
    <div class="dev-panel__toolbar">
      <div class="dev-panel__meta">
        <span class="dev-panel__eyebrow">诊断</span>
        <span v-if="refreshedAt" class="dev-panel__time tabular-nums">
          刷新于 {{ formatClock(refreshedAt) }}
        </span>
      </div>
      <div class="dev-panel__actions">
        <button type="button" class="btn btn-secondary btn-sm" :disabled="loading" @click="refresh">
          <LoaderCircle v-if="loading" :size="13" class="animate-spin" aria-hidden="true" />
          <RefreshCw v-else :size="13" :stroke-width="1.9" aria-hidden="true" />
          <span>{{ loading ? '刷新中…' : '刷新诊断' }}</span>
        </button>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          :disabled="exporting"
          @click="copyBundle"
        >
          <LoaderCircle v-if="exporting" :size="13" class="animate-spin" aria-hidden="true" />
          <Check v-else-if="copied" :size="13" :stroke-width="2.2" aria-hidden="true" />
          <ClipboardCopy v-else :size="13" :stroke-width="1.9" aria-hidden="true" />
          <span>{{ copied ? '已复制' : exporting ? '正在生成…' : '复制诊断包' }}</span>
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="clearing"
          @click="handleClearTraces"
        >
          <LoaderCircle v-if="clearing" :size="13" class="animate-spin" aria-hidden="true" />
          <Trash2 v-else :size="13" :stroke-width="1.9" aria-hidden="true" />
          <span>{{ clearing ? '清空中…' : '清空轨迹' }}</span>
        </button>
      </div>
    </div>

    <div v-if="error" class="dev-panel__error" role="alert">
      <AlertTriangle :size="14" aria-hidden="true" />
      <span>{{ error }}</span>
      <button type="button" class="dev-panel__retry" @click="refresh">重试</button>
    </div>

    <div v-if="loading && !report" class="dev-panel__loading" role="status">
      <LoaderCircle :size="16" class="animate-spin" aria-hidden="true" />
      <span>正在读取诊断报告…</span>
    </div>

    <template v-else-if="report">
      <dl class="dev-metrics">
        <div v-for="item in metrics" :key="item.label" class="dev-metric">
          <dt class="dev-metric__label">{{ item.label }}</dt>
          <dd class="dev-metric__value tabular-nums">{{ item.value }}</dd>
          <dd v-if="item.hint" class="dev-metric__hint" :title="item.hint">{{ item.hint }}</dd>
        </div>
      </dl>

      <div class="dev-traces">
        <div class="dev-traces__head">
          <h4 class="dev-traces__title">最近 IPC 轨迹</h4>
          <span class="dev-traces__count tabular-nums">{{ traces.length }} / 100</span>
        </div>
        <p v-if="recentTraces.length === 0" class="dev-traces__empty">
          暂无轨迹记录。操作任意功能后再次点击「刷新诊断」即可看到。
        </p>
        <ol v-else class="dev-traces__list scroll-soft">
          <li
            v-for="(trace, index) in recentTraces"
            :key="`${trace.timestampMs}-${trace.command}-${index}`"
            class="dev-trace"
            :class="{ 'is-failed': !trace.ok }"
          >
            <div class="dev-trace__row">
              <span class="dev-trace__status" :class="trace.ok ? 'is-ok' : 'is-error'">
                {{ trace.ok ? 'OK' : trace.statusCode || 'ERR' }}
              </span>
              <code class="dev-trace__command">{{ trace.command }}</code>
              <span class="dev-trace__elapsed tabular-nums">{{ trace.elapsedMs }} ms</span>
              <span class="dev-trace__time tabular-nums">
                {{ formatTimestamp(trace.timestampMs) }}
              </span>
            </div>
            <p v-if="trace.sanitizedArgs" class="dev-trace__args">{{ trace.sanitizedArgs }}</p>
            <div v-if="trace.diagnostic" class="dev-trace__diag">
              <p>
                <strong>{{ trace.diagnostic.code }}</strong> · {{ trace.diagnostic.category }} ·
                {{ trace.diagnostic.command }} @ {{ trace.diagnostic.sourceLoc }}
              </p>
              <p v-if="trace.diagnostic.cause">原因：{{ trace.diagnostic.cause }}</p>
              <p v-if="trace.diagnostic.hint">建议：{{ trace.diagnostic.hint }}</p>
            </div>
          </li>
        </ol>
      </div>
    </template>

    <p v-else-if="!loading" class="dev-panel__empty">点击「刷新诊断」读取当前状态。</p>
  </section>
</template>

<style scoped>
.dev-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-top: 10px;
  padding: 12px 14px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
}

.dev-panel__toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
}

.dev-panel__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.dev-panel__eyebrow {
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.07em;
}

.dev-panel__time {
  color: var(--text-faint);
  font-size: 11px;
}

.dev-panel__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.dev-panel__actions .btn {
  min-height: 30px;
  padding: 0 10px;
  font-size: 11.5px;
}

.dev-panel__error {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 10px;
  background: var(--sem-err-bg);
  color: var(--sem-err);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.dev-panel__retry {
  flex: none;
  margin-left: auto;
  color: inherit;
  font-weight: 600;
  text-decoration: underline;
}

.dev-panel__loading,
.dev-panel__empty {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 10px 2px;
  color: var(--text-muted);
  font-size: 12px;
}

.dev-metrics {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 8px;
}

.dev-metric {
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
}

.dev-metric__label {
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.4;
  letter-spacing: 0.02em;
}

.dev-metric__value {
  margin: 3px 0 0;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.dev-metric__hint {
  display: -webkit-box;
  margin: 2px 0 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.45;
  overflow-wrap: anywhere;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
}

.dev-traces {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.dev-traces__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.dev-traces__title {
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
}

.dev-traces__count {
  color: var(--text-faint);
  font-size: 11px;
}

.dev-traces__empty {
  padding: 10px 2px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.dev-traces__list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  max-height: 300px;
  padding-right: 2px;
  overflow-y: auto;
}

.dev-trace {
  padding: 7px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
}

.dev-trace.is-failed {
  border-color: color-mix(in srgb, var(--sem-err) 35%, var(--border-subtle));
}

.dev-trace__row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  min-width: 0;
}

.dev-trace__status {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  height: 18px;
  padding: 0 6px;
  overflow: hidden;
  border-radius: 999px;
  font-size: 10px;
  font-weight: 700;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dev-trace__status.is-ok {
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.dev-trace__status.is-error {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.dev-trace__command {
  flex: 1 1 auto;
  min-width: 0;
  color: var(--text-primary);
  font-size: 11.5px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.dev-trace__elapsed {
  color: var(--text-secondary);
  font-size: 11px;
}

.dev-trace__time {
  color: var(--text-faint);
  font-size: 10.5px;
}

.dev-trace__args {
  margin: 4px 0 0;
  color: var(--text-muted);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 10.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

.dev-trace__diag {
  margin-top: 5px;
  padding: 6px 8px;
  border-radius: 7px;
  background: var(--sem-err-bg);
  color: var(--text-secondary);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.dev-trace__diag p + p {
  margin-top: 2px;
}

.dev-trace__diag strong {
  color: var(--sem-err);
  font-weight: 700;
}
</style>
