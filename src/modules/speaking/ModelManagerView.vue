<script setup lang="ts">
/**
 * 口语模型（设置 → 口语模型 页签）：外置语音模型的下载 / 导入 / 内存卸载。
 * v1.6 起由 SpeakingHub 的「模型管理」页签迁入设置；设置弹窗（SettingsModal）承载本组件。
 *
 * - 模型位于应用数据目录的 models/ 下，不随 exe 分发；
 * - 未安装：下载推荐 Whisper tiny.en（ASR，约 112 MB）或导入本地模型文件夹；
 * - 下载进度监听 speaking://model_download_progress：先注册监听，再发起下载；卸载时清理；
 * - 已安装：按需卸载内存 / 重新导入 / 刷新状态；
 * - 底部操作：卸载全部模型内存、刷新状态、去读音纠正（emit go-pron，由设置弹窗
 *   以 #/speaking?tab=pron 跳回口语页并打开读音纠正）。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  AlertCircle,
  ArrowRight,
  AudioLines,
  CheckCircle2,
  Cpu,
  Download,
  FolderClosed,
  FolderInput,
  Info,
  Link,
  LoaderCircle,
  MemoryStick,
  Mic,
  Package,
  RefreshCw,
  ShieldCheck,
  Trash2,
  TriangleAlert,
  X,
} from 'lucide-vue-next'
import {
  deleteLocalModel,
  downloadModelFromUrl,
  downloadSpeechModel,
  importLocalModel,
  listLocalModels,
  unloadAllModels,
} from '@/api/speaking'
import { cancelTask } from '@/api/dev'
import { pickSpeechModelDirectory } from '@/api/dialog'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'
import type { LocalModelStatus, SpeakingModelProgress } from '@/types/speaking'

const RECOMMENDED_MODEL_ID = 'asr-whisper-tiny-en'
const SYNTAX_MODEL_ID = 'syntax-ud-en'
const OPUS_EN_ZH_ID = 'opus-mt-en-zh'
const OPUS_ZH_EN_ID = 'opus-mt-zh-en'
const MODEL_PROGRESS_EVENT = 'speaking://model_download_progress'
/** 与 PronDrillView 约定的窗口事件：模型安装 / 导入 / 卸载成功后通知它刷新模型状态。 */
const MODELS_CHANGED_EVENT = 'ielts-lite:speaking-models-changed'

const PHASE_LABELS: Record<string, string> = {
  preparing: '准备下载',
  downloading: '下载中',
  extracting: '解压中',
  importing: '导入中',
  done: '已完成',
  error: '下载出错',
}

const PHASE_MESSAGES: Record<string, string> = {
  preparing: '正在准备下载模型…',
  downloading: '正在下载推荐模型…',
  extracting: '正在解压模型文件…',
  importing: '正在校验并导入模型文件…',
  done: '下载完成，正在刷新模型状态…',
  error: '下载过程中出现问题…',
}

interface DownloadProgress {
  modelId: string
  phase: string
  progress: number
  message: string
}

const props = withDefaults(defineProps<{ compact?: boolean }>(), { compact: false })
const app = useAppStore()
const emit = defineEmits<{ (e: 'go-pron'): void }>()

// ---------------------------------------------------------------------------
// 状态
// ---------------------------------------------------------------------------

const models = ref<LocalModelStatus[]>([])
const loading = ref(true)
const loaded = ref(false)
const loadError = ref('')

const downloading = ref(false)
const downloadModelId = ref<string | null>(null)
const downloadProgress = ref<DownloadProgress | null>(null)
const activeTaskId = ref<string | null>(null)
const urlPanelModelId = ref<string | null>(null)
const downloadUrlInput = ref('')
const importing = ref(false)
const importingModelId = ref<string | null>(null)
const unloading = ref(false)
const actionError = ref('')

let loadSeq = 0
let disposed = false
let stopProgressListener: (() => void) | null = null

// ---------------------------------------------------------------------------
// 工具
// ---------------------------------------------------------------------------

function isAsrModel(model: LocalModelStatus): boolean {
  const category = (model.category ?? '').trim().toLowerCase()
  const id = (model.id ?? '').trim().toLowerCase()
  return category === 'asr' || category.includes('asr') || id.startsWith('asr')
}

function canImportModel(model: LocalModelStatus): boolean {
  const category = (model.category ?? '').trim().toLowerCase()
  return isAsrModel(model) || category === 'syntax'
}

function modelCategoryKey(model: LocalModelStatus): 'asr' | 'syntax' {
  return (model.category ?? '').trim().toLowerCase() === 'syntax' ? 'syntax' : 'asr'
}

function isUrlPanelOpen(model: LocalModelStatus): boolean {
  return urlPanelModelId.value === model.id
}

function toggleUrlPanel(model: LocalModelStatus): void {
  if (urlPanelModelId.value === model.id) {
    urlPanelModelId.value = null
    return
  }
  urlPanelModelId.value = model.id
  actionError.value = ''
  downloadUrlInput.value = ''
}

function closeUrlPanel(): void {
  urlPanelModelId.value = null
}

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.min(1, Math.max(0, value))
}

function withPrefix(prefix: string, message: string): string {
  return message.startsWith(prefix) ? message : `${prefix}${message}`
}

function notifyModelsChanged(): void {
  if (typeof window === 'undefined') return
  try {
    window.dispatchEvent(new CustomEvent(MODELS_CHANGED_EVENT))
  } catch {
    /* 事件通知失败不影响模型操作结果 */
  }
}

function phaseLabel(phase: string): string {
  const key = (phase ?? '').trim()
  if (!key) return '处理中'
  return Object.prototype.hasOwnProperty.call(PHASE_LABELS, key) ? PHASE_LABELS[key]! : key
}

function phaseMessage(phase: string): string {
  const key = (phase ?? '').trim()
  if (!key) return '正在处理模型文件…'
  return Object.prototype.hasOwnProperty.call(PHASE_MESSAGES, key)
    ? PHASE_MESSAGES[key]!
    : '正在处理模型文件…'
}

function sizeLabel(sizeMb: number): string {
  const value = Number(sizeMb)
  if (!Number.isFinite(value) || value <= 0) return '大小未知'
  const rounded = Math.round(value * 10) / 10
  return `${rounded} MB`
}

/** 后端类别为小写（如 `asr`），界面统一显示大写；未知/空值给出兜底。 */
function categoryLabel(category: string | undefined): string {
  const text = (category ?? '').trim()
  return text ? text.toUpperCase() : '未分类'
}

function formatInstalledAt(value: number | null | undefined): string {
  if (value == null) return ''
  const raw = Number(value)
  if (!Number.isFinite(raw) || raw <= 0) return ''
  const ms = raw < 1e12 ? raw * 1000 : raw
  const date = new Date(ms)
  if (Number.isNaN(date.getTime())) return ''
  const pad = (part: number): string => String(part).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

// ---------------------------------------------------------------------------
// 派生状态
// ---------------------------------------------------------------------------

const initialLoading = computed(() => loading.value && !loaded.value)
const anyBusy = computed(() => downloading.value || importing.value || unloading.value)
const installedCount = computed(() => models.value.filter((model) => model.isInstalled).length)
const loadedCount = computed(() => models.value.filter((model) => model.isLoadedInMemory).length)

/** 下载按钮所对应的推荐模型卡：优先推荐 id，其次第一张未安装的 ASR 卡。 */
const downloadTargetId = computed(() => {
  if (models.value.some((model) => model.id === RECOMMENDED_MODEL_ID)) return RECOMMENDED_MODEL_ID
  return (
    models.value.find((model) => isAsrModel(model) && !model.isInstalled)?.id ??
    RECOMMENDED_MODEL_ID
  )
})

const downloadPercent = computed(() =>
  Math.round(clamp01(Number(downloadProgress.value?.progress ?? 0)) * 100),
)
const downloadPhaseLabel = computed(() => phaseLabel(downloadProgress.value?.phase ?? 'preparing'))
const downloadMessage = computed(() => {
  const message = (downloadProgress.value?.message ?? '').trim()
  return message || phaseMessage(downloadProgress.value?.phase ?? 'preparing')
})

function isTranslationModel(model: LocalModelStatus): boolean {
  return (model.category ?? '').trim().toLowerCase() === 'translation'
}

const primaryModels = computed(() => models.value.filter((m) => !isTranslationModel(m)))
const translationModels = computed(() => models.value.filter((m) => isTranslationModel(m)))

const deletingModelId = ref<string | null>(null)

function canDownloadOfficial(model: LocalModelStatus): boolean {
  return (
    model.id === RECOMMENDED_MODEL_ID ||
    model.id === SYNTAX_MODEL_ID ||
    model.id === OPUS_EN_ZH_ID ||
    model.id === OPUS_ZH_EN_ID
  )
}

function downloadButtonLabel(model: LocalModelStatus): string {
  if (model.id === SYNTAX_MODEL_ID) return '一键下载（约 15.5 MB）'
  if (model.id === OPUS_EN_ZH_ID || model.id === OPUS_ZH_EN_ID) return '下载（约 123 MB）'
  return '一键下载（约 112 MB）'
}

async function handleDeleteModel(model: LocalModelStatus): Promise<void> {
  if (anyBusy.value || loading.value || deletingModelId.value) return
  deletingModelId.value = model.id
  actionError.value = ''
  try {
    await deleteLocalModel(model.id)
    if (disposed) return
    await loadModels(true)
    notifyModelsChanged()
    app.toast('success', `已删除「${model.displayName}」`)
  } catch (error) {
    if (disposed) return
    actionError.value = withPrefix('删除失败：', errorMessage(error, '删除模型失败'))
  } finally {
    if (!disposed) deletingModelId.value = null
  }
}

function isDownloadingModel(model: LocalModelStatus): boolean {
  return downloading.value && downloadModelId.value === model.id
}

function isImportingModel(model: LocalModelStatus): boolean {
  return importing.value && importingModelId.value === model.id
}

// ---------------------------------------------------------------------------
// 列表读取
// ---------------------------------------------------------------------------

async function loadModels(silent = false): Promise<boolean> {
  const seq = ++loadSeq
  if (!silent) loading.value = true
  loadError.value = ''
  try {
    const list = await listLocalModels()
    if (disposed || seq !== loadSeq) return false
    models.value = Array.isArray(list) ? list : []
    loaded.value = true
    return true
  } catch (error) {
    if (disposed || seq !== loadSeq) return false
    loadError.value = errorMessage(error, '读取本地模型列表失败')
    loaded.value = true
    return false
  } finally {
    if (!disposed && seq === loadSeq) loading.value = false
  }
}

async function handleRefresh(): Promise<void> {
  if (anyBusy.value || loading.value) return
  actionError.value = ''
  await loadModels()
}

// ---------------------------------------------------------------------------
// 下载推荐模型（先监听进度，再发起下载；卸载 / 卸载组件时清理监听）
// ---------------------------------------------------------------------------

async function runDownloadWithProgress(
  targetId: string,
  taskId: string,
  runner: () => Promise<LocalModelStatus>,
  successToast: string,
): Promise<void> {
  if (anyBusy.value || loading.value || downloading.value) return
  actionError.value = ''
  downloading.value = true
  downloadModelId.value = targetId
  activeTaskId.value = taskId
  downloadProgress.value = {
    modelId: targetId,
    phase: 'preparing',
    progress: 0,
    message: phaseMessage('preparing'),
  }

  let active = true
  let remove: UnlistenFn | null = null
  const stop = (): void => {
    if (!active) return
    active = false
    if (remove) {
      try {
        remove()
      } catch {
        /* 监听已经失效时忽略 */
      }
      remove = null
    }
    if (stopProgressListener === stop) stopProgressListener = null
  }
  stopProgressListener = stop

  try {
    try {
      const unlisten = await listen<SpeakingModelProgress>(MODEL_PROGRESS_EVENT, (event) => {
        if (!active) return
        const payload = event?.payload
        if (!payload) return
        const eventModelId = (payload.modelId ?? '').trim()
        if (eventModelId && eventModelId !== targetId) {
          return
        }
        const rawProgress = Number(payload.progress)
        downloadProgress.value = {
          modelId: eventModelId || targetId,
          phase: (payload.phase ?? '').trim() || 'downloading',
          progress: Number.isFinite(rawProgress) ? clamp01(rawProgress) : 0,
          message: (payload.message ?? '').trim(),
        }
      })
      if (!active || disposed) {
        try {
          unlisten()
        } catch {
          /* ignore */
        }
        return
      }
      remove = unlisten
    } catch {
      remove = null
    }
    if (!active || disposed) return

    await runner()
    if (disposed || !active) return
    downloadProgress.value = {
      modelId: targetId,
      phase: 'done',
      progress: 1,
      message: phaseMessage('done'),
    }
    urlPanelModelId.value = null
    downloadUrlInput.value = ''
    await loadModels(true)
    if (disposed || !active) return
    notifyModelsChanged()
    app.toast('success', successToast)
  } catch (error) {
    if (disposed || !active) return
    const msg = errorMessage(error, '模型下载没有完成，请检查网络或链接后重试')
    actionError.value = withPrefix('下载失败：', msg)
  } finally {
    stop()
    if (!disposed) {
      downloading.value = false
      downloadModelId.value = null
      downloadProgress.value = null
      activeTaskId.value = null
    }
  }
}

async function handleDownload(model?: LocalModelStatus): Promise<void> {
  const targetId = model?.id ?? downloadTargetId.value
  const taskId = `model_download:${targetId}:${Date.now()}`
  await runDownloadWithProgress(
    targetId,
    taskId,
    () => downloadSpeechModel(targetId, taskId),
    '模型已下载并导入',
  )
}

async function handleDownloadFromUrl(model: LocalModelStatus): Promise<void> {
  const url = downloadUrlInput.value.trim()
  if (!url) {
    actionError.value = '请先粘贴 GitHub 或 HTTPS 模型下载链接'
    return
  }
  const category = modelCategoryKey(model)
  const taskId = `model_download_url:${category}:${Date.now()}`
  await runDownloadWithProgress(
    model.id,
    taskId,
    () => downloadModelFromUrl(category, url, taskId),
    '模型已下载并导入',
  )
}

async function handleCancelDownload(): Promise<void> {
  const taskId = activeTaskId.value
  if (!taskId) return
  try {
    await cancelTask(taskId)
  } catch {
    /* 取消请求失败时由下载任务自身收尾 */
  }
}

// ---------------------------------------------------------------------------
// 导入模型文件夹
// ---------------------------------------------------------------------------

async function handleImport(model?: LocalModelStatus): Promise<void> {
  if (anyBusy.value || loading.value) return
  actionError.value = ''
  let picked: string | null = null
  try {
    picked = await pickSpeechModelDirectory()
  } catch (error) {
    if (disposed) return
    actionError.value = withPrefix(
      '选择模型文件夹失败：',
      errorMessage(error, '无法打开文件夹选择器，请重试'),
    )
    return
  }
  if (disposed) return
  const sourceDir = (picked ?? '').trim()
  // 用户取消文件夹选择：静默返回，不提示、不报错。
  if (!sourceDir) return
  if (anyBusy.value) return

  importing.value = true
  importingModelId.value = model?.id ?? null
  const targetCategory = model?.category?.trim().toLowerCase() === 'syntax' ? 'syntax' : 'asr'
  try {
    await importLocalModel(targetCategory, sourceDir)
    if (disposed) return
    await loadModels(true)
    if (disposed) return
    notifyModelsChanged()
    app.toast('success', '模型已导入')
  } catch (error) {
    if (disposed) return
    actionError.value = withPrefix(
      '导入失败：',
      errorMessage(error, '导入没有完成，请检查模型文件后重试'),
    )
  } finally {
    if (!disposed) {
      importing.value = false
      importingModelId.value = null
    }
  }
}

// ---------------------------------------------------------------------------
// 卸载内存
// ---------------------------------------------------------------------------

async function handleUnload(): Promise<void> {
  if (anyBusy.value || loading.value) return
  actionError.value = ''
  unloading.value = true
  try {
    await unloadAllModels()
    if (disposed) return
    await loadModels(true)
    if (disposed) return
    notifyModelsChanged()
    app.toast('success', '模型内存已释放')
  } catch (error) {
    if (disposed) return
    const message = withPrefix('卸载失败：', errorMessage(error, '释放模型内存失败，请稍后重试'))
    actionError.value = message
    app.toast('error', message)
  } finally {
    if (!disposed) unloading.value = false
  }
}

function clearActionError(): void {
  actionError.value = ''
}

onMounted(() => {
  void loadModels()
})

onBeforeUnmount(() => {
  disposed = true
  loadSeq += 1
  // 组件卸载时务必注销进度监听，避免事件回调持有已卸载组件的状态。
  stopProgressListener?.()
  stopProgressListener = null
})
</script>

<template>
  <div class="model-manager" :class="{ 'model-manager--compact': props.compact }">
    <!-- ============================== 介绍 ============================== -->
    <section
      v-if="!props.compact"
      class="paper-card model-intro"
      aria-labelledby="model-intro-title"
    >
      <div class="model-intro__copy">
        <h2 id="model-intro-title" class="model-intro__title font-editorial">本地模型</h2>
        <p class="model-intro__lead">
          模型存放在本机应用数据目录的 <code>models/</code> 下，使用时加载到内存。
        </p>
      </div>

      <ul class="model-intro__facts" aria-label="外置模型要点">
        <li>
          <span class="model-intro__fact-icon" aria-hidden="true">
            <FolderClosed :size="17" :stroke-width="1.8" />
          </span>
          <span class="model-intro__fact-text">
            <b>外置存放</b>
            <small>位于应用数据目录 <code>models/</code>，不打进 exe</small>
          </span>
        </li>
        <li>
          <span class="model-intro__fact-icon" aria-hidden="true">
            <MemoryStick :size="17" :stroke-width="1.8" />
          </span>
          <span class="model-intro__fact-text">
            <b>按需加载</b>
            <small>切换引擎或卸载后释放内存</small>
          </span>
        </li>
        <li>
          <span class="model-intro__fact-icon" aria-hidden="true">
            <AudioLines :size="17" :stroke-width="1.8" />
          </span>
          <span class="model-intro__fact-text">
            <b>读音评测所需</b>
            <small>ASR + ECDICT 音标 + YIN 语调，无需额外音素模型</small>
          </span>
        </li>
      </ul>

      <div class="model-intro__notes">
        <p class="model-intro__path">
          <FolderClosed :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>
            桌面端模型目录：<code>%APPDATA%\com.ieltslite.app\models\</code> （应用数据目录下的
            <code>models/</code>）
          </span>
        </p>
        <p class="model-intro__note">
          <Info :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>
            读音纠正只依赖 ASR 模型 + ECDICT 音标 + YIN
            语调分析；本版本不需要额外下载音素模型，评测与识别都在本机完成。
          </span>
        </p>
      </div>
    </section>

    <!-- ============================== 模型列表 ============================== -->
    <section class="model-list" aria-labelledby="model-list-title">
      <div class="model-list__head">
        <div class="min-w-0">
          <h3 id="model-list-title" class="model-list__title font-editorial">本机模型</h3>
        </div>
        <span
          v-if="!initialLoading && !(loadError && models.length === 0)"
          class="model-list__count"
        >
          {{ models.length }} 个模型 · 已安装 {{ installedCount }} · 已加载 {{ loadedCount }}
        </span>
      </div>

      <!-- 首次加载骨架 -->
      <div
        v-if="initialLoading"
        class="model-skeletons"
        role="status"
        aria-label="正在读取本地模型"
      >
        <div v-for="index in 2" :key="index" class="paper-card model-skeleton" aria-hidden="true">
          <div class="skeleton model-skeleton__line model-skeleton__line--title"></div>
          <div class="skeleton model-skeleton__line"></div>
          <div class="skeleton model-skeleton__line model-skeleton__line--short"></div>
        </div>
        <p class="model-skeletons__text">正在读取本地模型状态…</p>
      </div>

      <template v-else>
        <!-- 首次加载失败 -->
        <div
          v-if="loadError && models.length === 0"
          class="paper-card model-load-error model-error"
          role="alert"
        >
          <span class="model-load-error__icon" aria-hidden="true">
            <AlertCircle :size="22" :stroke-width="1.9" />
          </span>
          <div class="model-load-error__copy">
            <h3 class="model-load-error__title font-editorial">读取本地模型失败</h3>
            <p class="model-load-error__text">{{ loadError }}</p>
            <p class="model-load-error__text">
              请确认应用后端已就绪后重试；也可以先到读音纠正查看页面。
            </p>
          </div>
          <div class="model-load-error__actions">
            <button
              type="button"
              class="btn btn-primary btn-sm model-retry model-retry--primary"
              :disabled="loading"
              @click="handleRefresh"
            >
              <LoaderCircle v-if="loading" :size="15" class="animate-spin" aria-hidden="true" />
              <RefreshCw v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
              {{ loading ? '加载中…' : '重新加载' }}
            </button>
            <button type="button" class="btn btn-secondary btn-sm" @click="emit('go-pron')">
              <Mic :size="15" :stroke-width="1.9" aria-hidden="true" />
              去读音纠正
            </button>
          </div>
        </div>

        <template v-else>
          <!-- 刷新失败但已有旧列表 -->
          <div
            v-if="loadError"
            class="inline-alert inline-alert--error model-error model-load-inline"
            role="alert"
          >
            <AlertCircle
              class="inline-alert__icon"
              :size="16"
              :stroke-width="2"
              aria-hidden="true"
            />
            <div class="inline-alert__body">刷新模型状态失败：{{ loadError }}</div>
            <button
              type="button"
              class="inline-alert__action model-retry"
              :disabled="loading || anyBusy"
              @click="handleRefresh"
            >
              重试
            </button>
          </div>

          <!-- 下载 / 导入 / 卸载失败：行内报错 -->
          <div
            v-if="actionError"
            class="inline-alert inline-alert--error model-error model-action-error"
            role="alert"
          >
            <AlertCircle
              class="inline-alert__icon"
              :size="16"
              :stroke-width="2"
              aria-hidden="true"
            />
            <div class="inline-alert__body">{{ actionError }}</div>
            <button
              type="button"
              class="inline-alert__action model-error-dismiss"
              @click="clearActionError"
            >
              关闭
            </button>
          </div>

          <!-- 空列表 -->
          <div v-if="models.length === 0" class="paper-card model-empty">
            <span class="model-empty__icon" aria-hidden="true">
              <Package :size="22" :stroke-width="1.8" />
            </span>
            <h3 class="model-empty__title font-editorial">没有发现可管理的模型</h3>
            <p class="model-empty__text">
              模型列表为空。可以刷新状态重试；若仍为空，请确认应用后端与模型目录是否正常。
            </p>
            <button
              type="button"
              class="btn btn-secondary btn-sm model-empty__refresh"
              :disabled="loading || anyBusy"
              @click="handleRefresh"
            >
              <LoaderCircle v-if="loading" :size="15" class="animate-spin" aria-hidden="true" />
              <RefreshCw v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
              {{ loading ? '刷新中…' : '刷新状态' }}
            </button>
          </div>

          <!-- 语音与句法模型卡片 -->
          <div v-else class="model-cards">
            <article
              v-for="model in primaryModels"
              :key="model.id"
              class="paper-card model-card"
              :class="{
                'is-installed': model.isInstalled,
                'is-loaded': model.isLoadedInMemory,
                'is-busy': isDownloadingModel(model) || isImportingModel(model),
              }"
              :data-model-id="model.id"
              :aria-label="model.displayName"
              :aria-busy="isDownloadingModel(model) || isImportingModel(model)"
            >
              <header class="model-card__head">
                <div class="model-card__identity">
                  <span class="model-card__icon" aria-hidden="true">
                    <Cpu :size="20" :stroke-width="1.8" />
                  </span>
                  <div class="model-card__titles">
                    <h3 class="model-card__name font-editorial">{{ model.displayName }}</h3>
                    <p class="model-card__meta">
                      <span class="model-badge model-badge--category">
                        {{ categoryLabel(model.category) }}
                      </span>
                      <code class="model-card__id">{{ model.id }}</code>
                    </p>
                  </div>
                </div>
                <div class="model-card__badges">
                  <span
                    class="model-badge model-badge--install"
                    :class="model.isInstalled ? 'is-on' : 'is-off'"
                  >
                    <CheckCircle2
                      v-if="model.isInstalled"
                      :size="13"
                      :stroke-width="2.1"
                      aria-hidden="true"
                    />
                    <i v-else class="model-badge__dot" aria-hidden="true"></i>
                    {{ model.isInstalled ? '已安装' : '未安装' }}
                  </span>
                  <span
                    v-if="model.isInstalled && isAsrModel(model)"
                    class="model-badge model-badge--memory"
                    :class="model.isLoadedInMemory ? 'is-on' : 'is-off'"
                  >
                    <MemoryStick :size="13" :stroke-width="1.9" aria-hidden="true" />
                    {{ model.isLoadedInMemory ? '已加载' : '空闲（按需加载）' }}
                  </span>
                </div>
              </header>

              <p class="model-card__desc">
                {{ (model.description ?? '').trim() || '离线语音模型，供口语练习模块在本机调用。' }}
              </p>

              <ul class="model-card__facts" aria-label="模型信息">
                <li>
                  <span class="model-card__fact-label">类别</span>
                  <span class="model-card__fact-value">{{ categoryLabel(model.category) }}</span>
                </li>
                <li>
                  <span class="model-card__fact-label">大小</span>
                  <span class="model-card__fact-value tabular-nums">{{
                    sizeLabel(model.sizeMb)
                  }}</span>
                </li>
                <li v-if="formatInstalledAt(model.installedAt)">
                  <span class="model-card__fact-label">安装于</span>
                  <span class="model-card__fact-value tabular-nums">
                    {{ formatInstalledAt(model.installedAt) }}
                  </span>
                </li>
                <li>
                  <span class="model-card__fact-label">存放</span>
                  <span class="model-card__fact-value">应用数据 <code>models/</code></span>
                </li>
              </ul>

              <p v-if="model.error" class="model-card__error" role="alert">
                <AlertCircle :size="15" :stroke-width="2" aria-hidden="true" />
                <span>{{ model.error }}</span>
              </p>

              <!-- 未安装：缺失文件清单 -->
              <div
                v-if="!model.isInstalled && model.missingFiles && model.missingFiles.length"
                class="model-missing"
              >
                <p class="model-missing__title">
                  <TriangleAlert :size="14" :stroke-width="1.9" aria-hidden="true" />
                  还缺少以下文件
                </p>
                <ul class="model-missing__list">
                  <li v-for="file in model.missingFiles" :key="file">
                    <code>{{ file }}</code>
                  </li>
                </ul>
              </div>

              <!-- 模型文件说明 -->
              <div v-if="isAsrModel(model) && !model.isInstalled" class="model-requirement">
                <Info :size="14" :stroke-width="1.9" aria-hidden="true" />
                <p>
                  需要 Whisper encoder / decoder 的 <code>.onnx</code> 与 tokens <code>.txt</code>。
                </p>
              </div>
              <div
                v-else-if="model.category === 'syntax' && !model.isInstalled"
                class="model-requirement"
              >
                <Info :size="14" :stroke-width="1.9" aria-hidden="true" />
                <p>点「一键下载」自动获取并校验（Hugging Face 优先，失败自动切镜像）。</p>
              </div>

              <!-- 下载进度（事件可能先于命令 Promise 到达，始终由进度状态驱动） -->
              <div
                v-if="isDownloadingModel(model)"
                class="model-progress"
                role="status"
                aria-live="polite"
              >
                <div class="model-progress__head">
                  <span class="model-progress__phase">
                    <LoaderCircle :size="13" class="animate-spin" aria-hidden="true" />
                    {{ downloadPhaseLabel }}
                  </span>
                  <div class="model-progress__right">
                    <span class="model-progress__percent tabular-nums">{{ downloadPercent }}%</span>
                    <button
                      type="button"
                      class="btn btn-ghost btn-xs model-progress__cancel"
                      @click="handleCancelDownload"
                    >
                      <X :size="12" :stroke-width="2" aria-hidden="true" />
                      取消
                    </button>
                  </div>
                </div>
                <div
                  class="model-progress__track"
                  role="progressbar"
                  aria-label="模型下载进度"
                  aria-valuemin="0"
                  aria-valuemax="100"
                  :aria-valuenow="downloadPercent"
                >
                  <span
                    class="model-progress__bar"
                    :style="{ width: `${downloadPercent}%` }"
                  ></span>
                </div>
                <p class="model-progress__message">{{ downloadMessage }}</p>
              </div>

              <!-- 从 GitHub / HTTPS 链接一键下载并导入 -->
              <form
                v-if="isUrlPanelOpen(model) && !isDownloadingModel(model)"
                class="model-url-box"
                @submit.prevent="handleDownloadFromUrl(model)"
              >
                <input
                  v-model="downloadUrlInput"
                  type="url"
                  class="input model-url-box__input"
                  :placeholder="
                    isAsrModel(model)
                      ? '粘贴 GitHub Releases / 镜像 .tar.bz2 链接'
                      : '粘贴 GitHub .onnx 或 .tar.bz2 下载链接'
                  "
                  :disabled="anyBusy || loading"
                  required
                />
                <div class="model-url-box__actions">
                  <button
                    type="submit"
                    class="btn btn-primary btn-sm"
                    :disabled="anyBusy || loading || !downloadUrlInput.trim()"
                  >
                    <Download :size="14" :stroke-width="1.9" aria-hidden="true" />
                    下载并导入
                  </button>
                  <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    :disabled="anyBusy"
                    @click="closeUrlPanel"
                  >
                    关闭
                  </button>
                </div>
                <p class="model-url-box__hint">
                  支持 GitHub Releases、blob / raw 链接或 HTTPS 镜像；下载后自动校验并写入本地
                  <code>models/</code>。
                </p>
              </form>

              <footer class="model-card__actions">
                <!-- 未安装 -->
                <template v-if="!model.isInstalled">
                  <button
                    v-if="canDownloadOfficial(model)"
                    type="button"
                    class="btn btn-primary btn-sm model-download-btn"
                    :disabled="anyBusy || loading"
                    :aria-busy="isDownloadingModel(model)"
                    @click="handleDownload(model)"
                  >
                    <LoaderCircle
                      v-if="isDownloadingModel(model)"
                      :size="15"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <Download v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
                    {{ isDownloadingModel(model) ? '下载中…' : downloadButtonLabel(model) }}
                  </button>
                  <button
                    v-if="canImportModel(model)"
                    type="button"
                    class="btn btn-secondary btn-sm model-import-btn"
                    :disabled="anyBusy || loading"
                    :aria-busy="isImportingModel(model)"
                    @click="handleImport(model)"
                  >
                    <LoaderCircle
                      v-if="isImportingModel(model)"
                      :size="15"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <FolderInput v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
                    {{ isImportingModel(model) ? '导入中…' : '导入本地文件夹' }}
                  </button>
                  <button
                    v-if="canImportModel(model)"
                    type="button"
                    class="btn btn-ghost btn-sm model-url-btn"
                    :disabled="anyBusy || loading"
                    @click="toggleUrlPanel(model)"
                  >
                    <Link :size="14" :stroke-width="1.9" aria-hidden="true" />
                    自定义链接
                  </button>
                  <span v-if="!canImportModel(model)" class="model-card__hint">
                    暂不支持在此导入该类型模型。
                  </span>
                </template>

                <!-- 已安装 -->
                <template v-else>
                  <button
                    v-if="model.isLoadedInMemory"
                    type="button"
                    class="btn btn-secondary btn-sm model-unload-btn"
                    :disabled="anyBusy || loading"
                    :aria-busy="unloading"
                    @click="handleUnload"
                  >
                    <LoaderCircle
                      v-if="unloading"
                      :size="15"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <MemoryStick v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
                    {{ unloading ? '卸载中…' : '卸载内存' }}
                  </button>
                  <button
                    v-if="canImportModel(model)"
                    type="button"
                    class="btn btn-secondary btn-sm model-url-btn"
                    :disabled="anyBusy || loading"
                    @click="toggleUrlPanel(model)"
                  >
                    <Link :size="15" :stroke-width="1.9" aria-hidden="true" />
                    从链接更新
                  </button>
                  <button
                    v-if="canImportModel(model)"
                    type="button"
                    class="btn btn-secondary btn-sm model-reimport-btn"
                    :disabled="anyBusy || loading"
                    :aria-busy="isImportingModel(model)"
                    @click="handleImport(model)"
                  >
                    <LoaderCircle
                      v-if="isImportingModel(model)"
                      :size="15"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <RefreshCw v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
                    {{ isImportingModel(model) ? '导入中…' : '重新导入' }}
                  </button>
                  <button
                    type="button"
                    class="btn btn-ghost btn-sm model-card-refresh"
                    :disabled="anyBusy || loading"
                    @click="handleRefresh"
                  >
                    <LoaderCircle
                      v-if="loading"
                      :size="15"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <RefreshCw v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
                    {{ loading ? '刷新中…' : '刷新状态' }}
                  </button>
                  <span
                    v-if="!model.isLoadedInMemory && isAsrModel(model)"
                    class="model-card__hint"
                  >
                    使用时自动加载，卸载后释放内存。
                  </span>
                </template>
              </footer>
            </article>

            <!-- 离线翻译模型：并排双卡片 -->
            <div v-if="translationModels.length" class="translation-section">
              <p class="translation-section__note">
                离线翻译按方向拆成英译中、中译英两个独立模型包，只看英文只需下载「离线英译中」。下载后可在「设置
                → 界面与通用 → 划句翻译」选择使用本地模型或 AI 翻译。
              </p>
              <div class="translation-cards-grid">
                <article
                  v-for="model in translationModels"
                  :key="model.id"
                  class="paper-card model-card translation-card"
                  :class="{
                    'is-installed': model.isInstalled,
                    'is-busy': isDownloadingModel(model),
                  }"
                  :data-model-id="model.id"
                >
                  <header class="model-card__head">
                    <div class="model-card__titles">
                      <h3 class="model-card__name font-editorial">{{ model.displayName }}</h3>
                      <p class="model-card__meta">
                        <span class="tabular-nums model-card__id">{{
                          sizeLabel(model.sizeMb)
                        }}</span>
                      </p>
                    </div>
                    <span
                      class="model-badge model-badge--install"
                      :class="model.isInstalled ? 'is-on' : 'is-off'"
                    >
                      <CheckCircle2 v-if="model.isInstalled" :size="12" aria-hidden="true" />
                      <i v-else class="model-badge__dot" aria-hidden="true"></i>
                      {{ model.isInstalled ? '已就绪' : '未下载' }}
                    </span>
                  </header>

                  <p class="model-card__desc">{{ model.description }}</p>

                  <div v-if="isDownloadingModel(model)" class="model-progress" role="status">
                    <div class="model-progress__head">
                      <span class="model-progress__phase">
                        <LoaderCircle :size="13" class="animate-spin" aria-hidden="true" />
                        {{ downloadPhaseLabel }}
                      </span>
                      <div class="model-progress__right">
                        <span class="model-progress__percent tabular-nums"
                          >{{ downloadPercent }}%</span
                        >
                        <button
                          type="button"
                          class="btn btn-ghost btn-xs model-progress__cancel"
                          @click="handleCancelDownload"
                        >
                          <X :size="12" aria-hidden="true" />
                          取消
                        </button>
                      </div>
                    </div>
                    <div class="model-progress__track">
                      <span
                        class="model-progress__bar"
                        :style="{ width: `${downloadPercent}%` }"
                      ></span>
                    </div>
                  </div>

                  <footer class="model-card__actions">
                    <button
                      v-if="!model.isInstalled"
                      type="button"
                      class="btn btn-primary btn-sm"
                      :disabled="anyBusy || loading"
                      @click="handleDownload(model)"
                    >
                      <Download :size="14" aria-hidden="true" />
                      {{ isDownloadingModel(model) ? '下载中…' : downloadButtonLabel(model) }}
                    </button>
                    <button
                      v-else
                      type="button"
                      class="btn btn-secondary btn-sm"
                      :disabled="anyBusy || loading || deletingModelId === model.id"
                      @click="handleDeleteModel(model)"
                    >
                      <Trash2 :size="14" aria-hidden="true" />
                      {{ deletingModelId === model.id ? '删除中…' : '删除' }}
                    </button>
                  </footer>
                </article>
              </div>
            </div>
          </div>
        </template>
      </template>
    </section>

    <!-- ============================== 全局操作 ============================== -->
    <div class="model-actions" role="group" aria-label="口语模型操作">
      <button
        type="button"
        class="btn btn-secondary model-unload-all"
        :disabled="anyBusy || loading"
        :aria-busy="unloading"
        @click="handleUnload"
      >
        <LoaderCircle v-if="unloading" :size="16" class="animate-spin" aria-hidden="true" />
        <MemoryStick v-else :size="16" :stroke-width="1.9" aria-hidden="true" />
        {{ unloading ? '卸载中…' : '卸载全部模型内存' }}
      </button>
      <button
        type="button"
        class="btn btn-secondary model-refresh"
        :disabled="anyBusy || loading"
        :aria-busy="loading"
        @click="handleRefresh"
      >
        <LoaderCircle v-if="loading" :size="16" class="animate-spin" aria-hidden="true" />
        <RefreshCw v-else :size="16" :stroke-width="1.9" aria-hidden="true" />
        {{ loading && loaded ? '刷新中…' : '刷新状态' }}
      </button>
      <span class="model-actions__spacer" aria-hidden="true"></span>
      <button type="button" class="btn btn-ink model-go-pron" @click="emit('go-pron')">
        <Mic :size="16" :stroke-width="1.9" aria-hidden="true" />
        去读音纠正
        <ArrowRight :size="15" :stroke-width="2" aria-hidden="true" />
      </button>
    </div>

    <!-- ============================== 技术说明 ============================== -->
    <section v-if="!props.compact" class="paper-card model-tech" aria-labelledby="model-tech-title">
      <div class="model-tech__head">
        <h3 id="model-tech-title" class="model-tech__title font-editorial">说明</h3>
      </div>
      <dl class="model-tech__grid">
        <div class="model-tech__item">
          <dt>
            <span class="model-tech__icon" aria-hidden="true">
              <Package :size="15" :stroke-width="1.9" />
            </span>
            外置模型不入安装包
          </dt>
          <dd>
            所有模型都放在应用数据目录的 <code>models/</code> 下（Windows 通常为
            <code>%APPDATA%\com.ieltslite.app\models\</code>，由后端
            <code>models_dir</code> 定位），不会打进 exe。下载或导入一次后即可离线使用。
          </dd>
        </div>
        <div class="model-tech__item">
          <dt>
            <span class="model-tech__icon" aria-hidden="true">
              <Download :size="15" :stroke-width="1.9" />
            </span>
            下载来源
          </dt>
          <dd>
            ASR：<code>k2-fsa/sherpa-onnx</code> GitHub Releases（Whisper tiny.en，约 112
            MB）。句法模型：<code>shawnwen-er/english-grammar-parser-bert-mini</code>（INT8 ONNX，约
            15.5 MB，Hugging Face 优先，失败自动切 <code>hf-mirror.com</code>）。
          </dd>
        </div>
        <div class="model-tech__item">
          <dt>
            <span class="model-tech__icon" aria-hidden="true">
              <AudioLines :size="15" :stroke-width="1.9" />
            </span>
            读音纠正的依赖
          </dt>
          <dd>
            使用 ASR 模型 + ECDICT 音标 + YIN
            语调分析，本版本不需要额外的音素模型；识别与评测都在本机完成，不需要 LLM。
          </dd>
        </div>
        <div class="model-tech__item">
          <dt>
            <span class="model-tech__icon" aria-hidden="true">
              <ShieldCheck :size="15" :stroke-width="1.9" />
            </span>
            内存与当前限制
          </dt>
          <dd>
            切换识别引擎或点击「卸载全部模型内存」会释放已加载的模型，下次需要时再加载。ASR
            与句法分析模型均支持从链接下载或导入本地文件夹。
          </dd>
        </div>
      </dl>
    </section>
  </div>
</template>

<style scoped>
.model-manager {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.model-manager code {
  padding: 1px 5px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 0.9em;
  overflow-wrap: anywhere;
}

.model-intro,
.model-tech {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
}

.model-eyebrow {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin-bottom: 4px;
}

.model-intro__title,
.model-list__title,
.model-tech__title {
  color: var(--text-primary);
  font-size: 15px;
  font-weight: 600;
}

.model-intro__lead {
  margin-top: 4px;
  color: var(--text-muted);
  font-size: 12.5px;
  line-height: 1.6;
}

.model-intro__facts {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
  gap: 8px;
}

.model-intro__facts li {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.model-intro__fact-icon {
  color: var(--text-muted);
  margin-top: 1px;
}
.model-intro__fact-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-size: 12px;
}
.model-intro__fact-text b {
  color: var(--text-primary);
  font-weight: 600;
}
.model-intro__fact-text small {
  color: var(--text-muted);
  font-size: 11.5px;
}

.model-intro__notes {
  display: flex;
  flex-direction: column;
  gap: 6px;
  color: var(--text-muted);
  font-size: 12px;
}

.model-intro__path,
.model-intro__note {
  display: flex;
  align-items: flex-start;
  gap: 6px;
}

.model-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.model-list__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.model-list__count {
  color: var(--text-muted);
  font-size: 12px;
}

.model-skeletons {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.model-skeleton {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px;
}

.model-skeleton__line {
  height: 12px;
  width: 70%;
}
.model-skeleton__line--title {
  height: 16px;
  width: 42%;
}
.model-skeleton__line--short {
  width: 32%;
}
.model-skeletons__text {
  color: var(--text-muted);
  font-size: 12px;
}

.model-load-error,
.model-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 24px 16px;
  text-align: center;
}

.model-load-error__icon,
.model-empty__icon {
  color: var(--text-muted);
}
.model-load-error__title,
.model-empty__title {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 600;
}
.model-load-error__text,
.model-empty__text {
  color: var(--text-muted);
  font-size: 12.5px;
}
.model-load-error__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 6px;
}

.model-cards {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.translation-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.translation-section__note {
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.translation-cards-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
  gap: 10px;
}

.model-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  border-radius: 14px;
}

.model-card.is-installed {
  border-color: var(--border-strong);
  background: var(--bg-sidebar);
}

.model-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px 12px;
}

.model-card__identity {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.model-card__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.model-card__name {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
}

.model-card__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin-top: 3px;
}

.model-card__id {
  font-size: 11px;
}

.model-card__badges {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.model-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.model-badge--install.is-on {
  border-color: rgba(16, 185, 129, 0.3);
  background: rgba(16, 185, 129, 0.1);
  color: #047857;
}
.dark .model-badge--install.is-on {
  color: #6ee7b7;
}

.model-badge--memory.is-on {
  border-color: transparent;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.model-badge__dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--text-faint);
}

.model-card__desc {
  color: var(--text-muted);
  font-size: 12.5px;
  line-height: 1.55;
}

.model-card__facts {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 18px;
  font-size: 12px;
}

.model-card__fact-label {
  color: var(--text-faint);
  margin-right: 5px;
}
.model-card__fact-value {
  color: var(--text-secondary);
}

.model-card__error {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 9px 11px;
  border-radius: 10px;
  background: rgba(244, 63, 94, 0.08);
  color: #be123c;
  font-size: 12px;
}
.dark .model-card__error {
  color: #fda4af;
}

.model-missing {
  padding: 10px 12px;
  border: 1px solid rgba(245, 158, 11, 0.25);
  border-radius: 10px;
  background: rgba(245, 158, 11, 0.08);
  color: #b45309;
  font-size: 12px;
}
.dark .model-missing {
  color: #fcd34d;
}

.model-missing__title {
  display: flex;
  align-items: center;
  gap: 5px;
  font-weight: 600;
  margin-bottom: 6px;
}
.model-missing__list {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.model-requirement {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  color: var(--text-muted);
  font-size: 12px;
}

.model-progress {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
}

.model-progress__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12px;
  color: var(--text-primary);
}

.model-progress__right {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.model-progress__cancel {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 2px 6px;
  font-size: 11px;
}

.model-url-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
}

.model-url-box__input {
  width: 100%;
  padding: 7px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12.5px;
  outline: none;
}

.model-url-box__input:focus {
  border-color: var(--accent-solid);
}

.model-url-box__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.model-url-box__hint {
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.model-progress__phase {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-weight: 500;
}
.model-progress__track {
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}
.model-progress__bar {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent-solid);
}
.model-progress__message {
  color: var(--text-muted);
  font-size: 11.5px;
}

.model-card__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding-top: 4px;
}

.model-card__hint {
  color: var(--text-faint);
  font-size: 11.5px;
}

.model-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding-top: 4px;
}

.model-actions__spacer {
  flex: 1 1 auto;
}

.model-tech__grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 12px;
}

.model-tech__item dt {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
}

.model-tech__item dd {
  margin-top: 4px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
}
</style>
