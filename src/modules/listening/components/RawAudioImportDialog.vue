<script setup lang="ts">
/**
 * 裸音频导入（raw_audio_auto_asr）对话框：
 * 选择 .mp3/.m4a/.wav → 生成 taskId 并监听 `listening://raw_audio_progress`（仅处理当前 taskId）
 * → 展示阶段/进度与取消 → 返回草稿后预览微调标题与各句文本 → 确认事务入库。
 */
import { onBeforeUnmount, ref, watch } from 'vue'
import { listen } from '@tauri-apps/api/event'
import { open as openDialog } from '@tauri-apps/plugin-dialog'
import { AlertCircle, CheckCircle2, FileAudio, LoaderCircle, Upload } from 'lucide-vue-next'
import BaseModal from '@/components/BaseModal.vue'
import {
  cancelRawAudioTask,
  confirmRawAudioImport,
  transcribeRawAudioDraft,
  type RawAudioDraft,
  type RawAudioDraftSegment,
  type RawAudioProgress,
} from '@/api/listening'
import { errorMessage } from '@/utils/errors'
import { titleFromAudioPath } from '@/utils/format'

const RAW_AUDIO_EXTENSIONS = ['mp3', 'm4a', 'wav']
const RAW_AUDIO_PROGRESS_EVENT = 'listening://raw_audio_progress'

const props = defineProps<{
  open: boolean
}>()

const emit = defineEmits<{
  'update:open': [open: boolean]
  imported: [materialId: string]
}>()

type Stage = 'idle' | 'transcribing' | 'draft' | 'confirming'

const stage = ref<Stage>('idle')
const audioPath = ref('')
const taskId = ref('')
const progress = ref<RawAudioProgress | null>(null)
const draft = ref<RawAudioDraft | null>(null)
const draftTitle = ref('')
const draftSegments = ref<RawAudioDraftSegment[]>([])
const error = ref('')
const cancelling = ref(false)

let unlisten: (() => void) | null = null
/** 当前正在监听的任务 ID（事件只处理与它完全匹配的负载）。 */
let listeningTaskId = ''
let disposed = false
let runSeq = 0
let cancelledRun = -1

function newTaskId(): string {
  const cryptoApi = globalThis.crypto
  if (cryptoApi && typeof cryptoApi.randomUUID === 'function') {
    return `raw_audio_${cryptoApi.randomUUID()}`
  }
  return `raw_audio_${Date.now()}_${Math.random().toString(36).slice(2, 12)}`
}

function pad(value: number, width = 2): string {
  return String(value).padStart(width, '0')
}

/** 时间戳只读展示：mm:ss.S（毫秒精度取 0.1 秒）。 */
function formatTimestamp(ms: number): string {
  const total = Math.max(0, Math.round(ms))
  const minutes = Math.floor(total / 60_000)
  const seconds = Math.floor((total % 60_000) / 1000)
  const tenths = Math.floor((total % 1000) / 100)
  return `${pad(minutes)}:${pad(seconds)}.${tenths}`
}

function phaseLabel(phase: string): string {
  switch (phase) {
    case 'decoding':
      return '解码音频'
    case 'vad':
      return 'VAD 切句'
    case 'transcribing':
      return '逐句转写'
    case 'done':
      return '整理草稿'
    case 'cancelling':
      return '取消中'
    default:
      return '准备中'
  }
}

const validSegmentCount = (): number =>
  draftSegments.value.filter((seg) => seg.text.trim().length > 0 && seg.endMs > seg.startMs).length

const progressPercent = (): number => {
  const p = progress.value
  if (!p || p.totalSegments <= 0) return 0
  return Math.min(100, Math.round((p.currentSegment / p.totalSegments) * 100))
}

function detachProgressListener(): void {
  listeningTaskId = ''
  if (unlisten) {
    try {
      unlisten()
    } catch {
      /* ignore */
    }
    unlisten = null
  }
}

async function ensureProgressListener(): Promise<void> {
  if (unlisten) return
  const off = await listen<RawAudioProgress>(RAW_AUDIO_PROGRESS_EVENT, (event) => {
    const payload = event.payload
    if (!payload) return
    if (!listeningTaskId || payload.taskId !== listeningTaskId) return
    if (!taskId.value || payload.taskId !== taskId.value) return
    progress.value = payload
  })
  if (disposed || !props.open || !listeningTaskId) {
    off()
    return
  }
  unlisten = off
}

function resetState(): void {
  runSeq += 1
  cancelledRun = -1
  stage.value = 'idle'
  audioPath.value = ''
  taskId.value = ''
  progress.value = null
  draft.value = null
  draftTitle.value = ''
  draftSegments.value = []
  error.value = ''
  cancelling.value = false
  detachProgressListener()
}

async function startTranscription(path: string): Promise<void> {
  resetState()
  const token = ++runSeq
  const tid = newTaskId()
  listeningTaskId = tid
  taskId.value = tid
  audioPath.value = path
  stage.value = 'transcribing'
  progress.value = {
    taskId: tid,
    currentSegment: 0,
    totalSegments: 0,
    phase: 'preparing',
    message: '正在准备离线识别模型与音频解码…',
  }
  try {
    await ensureProgressListener()
    if (token !== runSeq) return
    const result = await transcribeRawAudioDraft({
      taskId: tid,
      title: titleFromAudioPath(path),
      audioPath: path,
    })
    if (token !== runSeq) return
    detachProgressListener()
    draft.value = result
    draftTitle.value = result.title || titleFromAudioPath(path)
    draftSegments.value = result.segments.map((seg) => ({ ...seg }))
    stage.value = 'draft'
    error.value = ''
  } catch (err) {
    if (token !== runSeq) return
    detachProgressListener()
    stage.value = 'idle'
    taskId.value = ''
    progress.value = null
    error.value =
      cancelledRun === token ? '' : `识别失败：${errorMessage(err, '请检查音频文件后重试')}`
  }
}

async function pickAudio(): Promise<void> {
  if (stage.value === 'transcribing' || stage.value === 'confirming') return
  error.value = ''
  try {
    const result = await openDialog({
      title: '选择要自动切句识别的裸音频',
      multiple: false,
      directory: false,
      filters: [{ name: '音频文件（MP3 / M4A / WAV）', extensions: RAW_AUDIO_EXTENSIONS }],
    })
    const picked = Array.isArray(result) ? (result[0] ?? null) : result
    if (!picked) return
    await startTranscription(picked)
  } catch (err) {
    error.value = `打开文件选择器失败：${errorMessage(err, '请稍后重试')}`
  }
}

async function handleCancelTranscription(): Promise<void> {
  if (stage.value !== 'transcribing' || cancelling.value) return
  cancelling.value = true
  const token = runSeq
  const tid = taskId.value
  if (!tid) {
    cancelling.value = false
    return
  }
  try {
    const cancelled = await cancelRawAudioTask(tid)
    if (token !== runSeq) return
    if (!cancelled) {
      error.value = '取消请求未生效：任务可能已结束，请稍候再试或直接关闭对话框。'
      return
    }
    cancelledRun = token
    if (progress.value) {
      progress.value = {
        ...progress.value,
        phase: 'cancelling',
        message: '正在取消识别任务，已完成的中间结果不会入库…',
      }
    }
  } catch (err) {
    if (token === runSeq) error.value = `取消识别失败：${errorMessage(err, '请稍后重试')}`
  } finally {
    if (token === runSeq) cancelling.value = false
  }
}

async function handleConfirmImport(): Promise<void> {
  if (!draft.value || stage.value !== 'draft') return
  const title = draftTitle.value.trim()
  if (!title) {
    error.value = '请填写材料标题'
    return
  }
  const segments = draftSegments.value.map((seg) => ({
    seqIndex: seg.seqIndex,
    startMs: seg.startMs,
    endMs: seg.endMs,
    text: seg.text.trim(),
  }))
  if (validSegmentCount() === 0) {
    error.value = '至少保留一句非空文本的有效句子'
    return
  }
  const token = runSeq
  stage.value = 'confirming'
  error.value = ''
  try {
    const materialId = await confirmRawAudioImport({
      draft: { ...draft.value, title, segments },
      bookId: null,
      unitLabel: null,
    })
    if (token !== runSeq) return
    detachProgressListener()
    emit('imported', materialId)
    resetState()
    emit('update:open', false)
  } catch (err) {
    if (token !== runSeq) return
    // 失败保留草稿内容与编辑结果，仅回到可编辑状态并展示错误。
    stage.value = 'draft'
    error.value = `导入失败：${errorMessage(err, '请稍后重试')}`
  }
}

function requestClose(): void {
  if (stage.value === 'transcribing' || stage.value === 'confirming') return
  resetState()
  emit('update:open', false)
}

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      resetState()
      return
    }
    if (stage.value === 'transcribing' && taskId.value) {
      void cancelRawAudioTask(taskId.value).catch(() => {})
    }
    resetState()
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  disposed = true
  if (stage.value === 'transcribing' && taskId.value) {
    void cancelRawAudioTask(taskId.value).catch(() => {})
  }
  runSeq += 1
  detachProgressListener()
})
</script>

<template>
  <BaseModal
    :open="open"
    title="导入裸音频（自动切句识别）"
    description="选择 MP3 / M4A / WAV 音频，本地离线 VAD 自动切句并由 Whisper 逐句转写；确认前可微调标题与每句文本。"
    size="lg"
    :close-disabled="stage === 'transcribing' || stage === 'confirming'"
    @close="requestClose"
  >
    <div class="raw-import">
      <div v-if="error" class="raw-error" role="alert">
        <AlertCircle :size="15" :stroke-width="2" aria-hidden="true" />
        <p>{{ error }}</p>
        <button
          type="button"
          class="raw-error__close"
          aria-label="关闭错误提示"
          @click="error = ''"
        >
          关闭
        </button>
      </div>

      <!-- 1. 选择文件 -->
      <div v-if="stage === 'idle'" class="raw-idle">
        <div class="raw-idle__art" aria-hidden="true">
          <FileAudio :size="28" :stroke-width="1.6" />
        </div>
        <p class="raw-idle__text">
          无需准备 SRT 字幕：导入后会自动按静音停顿切分成自然句，并给出毫秒级时间戳与逐句转写文本。
        </p>
        <button type="button" class="btn btn-primary" @click="pickAudio">
          <Upload :size="15" :stroke-width="2" aria-hidden="true" />
          选择音频文件（.mp3 / .m4a / .wav）
        </button>
        <p class="raw-idle__note">
          整个识别在本机离线运行，不会上传音频；识别过程可随时取消，取消不会写入任何材料。
        </p>
      </div>

      <!-- 2. 识别进度 -->
      <div v-else-if="stage === 'transcribing'" class="raw-progress" aria-live="polite">
        <div class="raw-file">
          <FileAudio :size="15" :stroke-width="1.9" aria-hidden="true" />
          <span class="raw-file__path" :title="audioPath">{{ audioPath }}</span>
        </div>

        <div class="raw-progress__head">
          <span class="raw-progress__phase">
            <LoaderCircle :size="14" class="spin" aria-hidden="true" />
            {{ progress ? phaseLabel(progress.phase) : '准备中' }}
          </span>
          <span
            v-if="progress && progress.totalSegments > 0"
            class="raw-progress__count tabular-nums"
          >
            第 {{ progress.currentSegment }} / {{ progress.totalSegments }} 句
          </span>
        </div>

        <div
          class="raw-progress__track"
          role="progressbar"
          aria-label="裸音频转写进度"
          aria-valuemin="0"
          aria-valuemax="100"
          :aria-valuenow="progress && progress.totalSegments > 0 ? progressPercent() : undefined"
        >
          <span
            class="raw-progress__fill"
            :class="{ 'is-indeterminate': !progress || progress.totalSegments <= 0 }"
            :style="{
              width: progress && progress.totalSegments > 0 ? `${progressPercent()}%` : '38%',
            }"
          ></span>
        </div>

        <p class="raw-progress__message">
          {{ progress?.message || '正在解码音频并切分句段…' }}
        </p>
        <p class="raw-progress__hint">离线转写逐句进行中，每完成一句都会实时刷新进度。</p>
      </div>

      <!-- 3. 草稿预览 / 4. 确认中 -->
      <div v-else class="raw-draft" :aria-busy="stage === 'confirming'">
        <div class="raw-draft__meta">
          <span class="raw-draft__badge">
            <CheckCircle2 :size="13" :stroke-width="2" aria-hidden="true" />
            识别完成
          </span>
          <span class="tabular-nums">
            共 {{ draftSegments.length }} 句 · {{ formatTimestamp(draft?.durationMs ?? 0) }}
          </span>
        </div>

        <label for="raw-audio-title" class="raw-field">
          <span class="raw-field__label">材料标题</span>
          <input
            id="raw-audio-title"
            v-model="draftTitle"
            type="text"
            class="raw-input"
            maxlength="120"
            placeholder="给这份材料起个标题"
            :disabled="stage === 'confirming'"
          />
        </label>

        <div class="raw-segment-head">
          <span>句段文本（可修改专有名词或误识别）</span>
          <span class="tabular-nums">{{ validSegmentCount() }} 句有效</span>
        </div>

        <ol class="raw-segment-list scroll-soft">
          <li
            v-for="(seg, index) in draftSegments"
            :key="`${seg.seqIndex}-${index}`"
            class="raw-segment"
          >
            <div class="raw-segment__side">
              <span class="raw-segment__index tabular-nums">{{ pad(index + 1) }}</span>
              <span class="raw-segment__time tabular-nums">
                {{ formatTimestamp(seg.startMs) }} → {{ formatTimestamp(seg.endMs) }}
              </span>
            </div>
            <input
              v-model="seg.text"
              type="text"
              class="raw-input raw-segment__input"
              :aria-label="`第 ${index + 1} 句文本`"
              :disabled="stage === 'confirming'"
              placeholder="（本句未识别到文本，可手动补写或留空忽略）"
            />
          </li>
        </ol>
        <p class="raw-draft__hint">
          时间戳由 VAD 切句生成，只读不可编辑；确认后将在一个事务内写入材料与句子，可立即进入精听。
        </p>
      </div>
    </div>

    <template #footer>
      <template v-if="stage === 'transcribing'">
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="cancelling"
          @click="handleCancelTranscription"
        >
          <LoaderCircle v-if="cancelling" :size="13" class="spin" aria-hidden="true" />
          {{ cancelling ? '正在取消…' : '取消识别' }}
        </button>
      </template>
      <template v-else-if="stage === 'draft' || stage === 'confirming'">
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="stage === 'confirming'"
          @click="requestClose"
        >
          取消
        </button>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          :disabled="stage === 'confirming'"
          @click="handleConfirmImport"
        >
          <LoaderCircle v-if="stage === 'confirming'" :size="13" class="spin" aria-hidden="true" />
          {{ stage === 'confirming' ? '正在导入…' : `确认导入（${validSegmentCount()} 句）` }}
        </button>
      </template>
      <template v-else>
        <button type="button" class="btn btn-secondary btn-sm" @click="requestClose">关闭</button>
      </template>
    </template>
  </BaseModal>
</template>

<style scoped>
.raw-import {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.raw-error {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 9px 11px;
  border-radius: 11px;
  background: rgba(225, 29, 72, 0.09);
  color: #be123c;
  font-size: 12.5px;
  line-height: 1.55;
}

.raw-error svg {
  flex: none;
  margin-top: 2px;
}

.raw-error p {
  flex: 1 1 auto;
  min-width: 0;
  margin: 0;
  overflow-wrap: anywhere;
}

.raw-error__close {
  flex: none;
  color: inherit;
  font-size: 11.5px;
  font-weight: 700;
  text-decoration: underline;
}

.raw-idle {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  padding: 10px 6px 4px;
  text-align: center;
}

.raw-idle__art {
  display: grid;
  place-items: center;
  width: 64px;
  height: 64px;
  border-radius: 20px;
  background: var(--accent-soft);
  color: var(--accent);
}

.raw-idle__text {
  max-width: 430px;
  margin: 0;
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.7;
}

.raw-idle__note {
  max-width: 430px;
  margin: 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.6;
}

.raw-file {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
}

.raw-file svg {
  flex: none;
  color: var(--accent);
}

.raw-file__path {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.raw-progress {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.raw-progress__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12.5px;
}

.raw-progress__phase {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-primary);
  font-weight: 700;
}

.raw-progress__phase svg {
  color: var(--accent);
}

.raw-progress__count {
  color: var(--text-secondary);
  font-weight: 600;
}

.raw-progress__track {
  height: 7px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.raw-progress__fill {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent);
}

.raw-progress__fill.is-indeterminate {
  width: 100%;
  opacity: 0.55;
}

.raw-progress__message {
  margin: 0;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.raw-progress__hint {
  margin: 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.raw-draft {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.raw-draft__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  color: var(--text-secondary);
  font-size: 12px;
}

.raw-draft__badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 9px;
  border-radius: 999px;
  background: rgba(16, 185, 129, 0.12);
  color: #047857;
  font-size: 11.5px;
  font-weight: 700;
}

.raw-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.raw-field__label {
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 700;
}

.raw-input {
  width: 100%;
  height: 34px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.4;
}

.raw-input:focus {
  outline: none;
  border-color: var(--accent);
}

.raw-input:disabled {
  opacity: 0.65;
}

.raw-segment-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.raw-segment-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 300px;
  margin: 0;
  padding: 2px 4px 2px 0;
  overflow-y: auto;
  list-style: none;
}

.raw-segment {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 7px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-canvas);
}

.raw-segment__side {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 2px;
  width: 88px;
}

.raw-segment__index {
  color: var(--accent);
  font-size: 11px;
  font-weight: 800;
  letter-spacing: 0.04em;
}

.raw-segment__time {
  color: var(--text-muted);
  font-size: 9.5px;
  font-weight: 600;
  white-space: nowrap;
}

.raw-segment__input {
  flex: 1 1 auto;
  min-width: 0;
  height: 32px;
  font-size: 12.5px;
}

.raw-draft__hint {
  margin: 0;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.55;
}

.spin {
  animation: raw-spin 0.9s linear infinite;
}

@keyframes raw-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (max-width: 520px) {
  .raw-segment {
    align-items: stretch;
    flex-direction: column;
    gap: 5px;
  }

  .raw-segment__side {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    width: auto;
  }
}
</style>
