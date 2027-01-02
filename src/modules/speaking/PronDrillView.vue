<script setup lang="ts">
/**
 * 读音纠正（SpeakingHub 子视图）：跟读目标句 → 录音 / 上传 WAV → 离线评测 → 音素与语调报告。
 *
 * - 目标句：10 句雅思口语常用句 + 可编辑输入（≤500 字符）；
 * - 音频：VoiceRecorder 录音，或上传 WAV 文件（无麦克风 / 自查用）；
 * - 模型状态：来自 listLocalModels()，未安装 ASR 时给出「去模型设置」入口（emit go-models，
 *   由 SpeakingHub 导航到 设置 → 口语模型）；
 * - 评测：evaluatePronunciationOffline(target, wavBytes) → 分数 / 音素对齐 / 错误标签 / YIN 语调；
 * - 报告可「加入复习」（addSpeakingMistake）或「再测一次」（保留目标句，清空录音与报告）。
 *
 * 所有异步回调都带请求序号 / 卸载守卫，避免切换目标句或卸载后写入过期结果。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  AlertCircle,
  ArrowUpRight,
  AudioLines,
  BookmarkPlus,
  CheckCircle2,
  Download,
  FileAudio,
  Gauge,
  Info,
  LoaderCircle,
  Mic,
  RefreshCw,
  RotateCcw,
  Settings2,
  Sparkles,
  Square,
  Trash2,
  Upload,
} from 'lucide-vue-next'
import PitchChart from './PitchChart.vue'
import { addSpeakingMistake, evaluatePronunciationOffline, listLocalModels } from '@/api/speaking'
import { useAppStore } from '@/stores/app'
import { readWavFileBytes, VoiceRecorder } from '@/utils/audio_recorder'
import { errorCode, errorMessage } from '@/utils/errors'
import type {
  LocalModelStatus,
  PhonemeDiffToken,
  PhonemeStatus,
  PronunciationReport,
} from '@/types/speaking'

const MAX_TARGET_CHARS = 500
const EVAL_LOADING_TEXT = '离线评测中…'
/** 与 ModelManagerView 约定的窗口事件：下载 / 导入 / 卸载模型后刷新本页模型状态。 */
const MODELS_CHANGED_EVENT = 'ielts-lite:speaking-models-changed'

/** 雅思口语高频句：兼顾咬舌音、长短元音、辅音连缀与尾音。 */
const TARGET_SENTENCES: readonly string[] = [
  'I think this is the most important thing.',
  'The weather in the north is rather cold.',
  'I would like to visit the UK next year.',
  'She usually walks to work in the morning.',
  'There are three healthy habits I want to keep.',
  'I really enjoy travelling with my friends.',
  'This is the best place I have ever visited.',
  'Thank you for giving me this opportunity.',
  'I usually spend my weekends reading and cooking at home.',
  'Although the weather was terrible, we still enjoyed the trip.',
]

const TOKEN_STATUSES: readonly PhonemeStatus[] = ['match', 'substitution', 'deletion', 'insertion']
const TOKEN_STATUS_LABELS: Record<PhonemeStatus, string> = {
  match: '匹配',
  substitution: '替换',
  deletion: '漏音',
  insertion: '多音',
}
const LEGEND: ReadonlyArray<{ status: PhonemeStatus; label: string }> = TOKEN_STATUSES.map(
  (status) => ({ status, label: TOKEN_STATUS_LABELS[status] }),
)

/** 后端错误标签 → 中文说明；未知标签原样展示。 */
const ERROR_TAG_LABELS: Record<string, string> = {
  th_s_confusion: '咬舌音 θ/s 混淆',
  th_z_confusion: '咬舌浊音 /ð/ 混淆',
  missing_final_consonant: '吞尾音',
  vowel_length_confusion: '长短元音混淆',
  vowel_confusion: '元音偏差',
  consonant_confusion: '辅音偏差',
  consonant_deletion: '辅音漏读',
  vowel_deletion: '元音漏读',
  extra_sound: '多读',
}

interface ScoreBand {
  label: string
  tone: 'great' | 'good' | 'fair' | 'low'
  note: string
}

interface ErrorState {
  title: string
  message: string
  hint: string
  needsModel: boolean
}

interface IssueHint {
  key: string
  pair: string
  hint: string
}

function bandForScore(score: number): ScoreBand {
  if (score >= 90) {
    return { label: '优秀', tone: 'great', note: '音素清晰、语调自然，保持这个状态。' }
  }
  if (score >= 75) {
    return { label: '不错', tone: 'good', note: '整体清楚，再盯住下面标出的音素多读两遍。' }
  }
  if (score >= 60) {
    return { label: '继续练', tone: 'fair', note: '对照音素提示放慢速度，逐词把音读完整。' }
  }
  return { label: '多听多读', tone: 'low', note: '先听标准朗读，再逐句跟读模仿，不必着急。' }
}

const emit = defineEmits<{ (e: 'go-models'): void }>()
const app = useAppStore()

// ---------------------------------------------------------------------------
// 模型状态
// ---------------------------------------------------------------------------

const models = ref<LocalModelStatus[] | null>(null)
const modelsLoading = ref(true)
const modelsLoaded = ref(false)
const modelsError = ref('')
let modelsSeq = 0

type ModelStatus = 'loading' | 'error' | 'missing' | 'ready'

function isAsrModel(model: LocalModelStatus): boolean {
  const category = (model.category ?? '').trim().toLowerCase()
  const id = (model.id ?? '').trim().toLowerCase()
  return category === 'asr' || category.includes('asr') || id.startsWith('asr')
}

const installedAsrModels = computed(() =>
  (models.value ?? []).filter((model) => isAsrModel(model) && model.isInstalled),
)
const asrInstalled = computed(() => installedAsrModels.value.length > 0)
const activeAsrModel = computed(() => installedAsrModels.value[0] ?? null)

const modelStatus = computed<ModelStatus>(() => {
  if (!modelsLoaded.value || modelsLoading.value) return 'loading'
  if (modelsError.value) return 'error'
  return asrInstalled.value ? 'ready' : 'missing'
})
const modelReady = computed(() => modelStatus.value === 'ready')

const modelPillText = computed(() => {
  switch (modelStatus.value) {
    case 'loading':
      return '正在检查离线模型…'
    case 'error':
      return '模型状态读取失败'
    case 'missing':
      return '离线模型未安装'
    default:
      return `离线模型已就绪 · ${activeAsrModel.value?.displayName ?? 'ASR'}`
  }
})

async function loadModels(): Promise<void> {
  const seq = ++modelsSeq
  modelsLoading.value = true
  modelsError.value = ''
  try {
    const list = await listLocalModels()
    if (disposed || seq !== modelsSeq) return
    models.value = Array.isArray(list) ? list : []
    modelsLoaded.value = true
  } catch (error) {
    if (disposed || seq !== modelsSeq) return
    modelsError.value = errorMessage(error, '读取本地模型状态失败')
    modelsLoaded.value = true
  } finally {
    if (!disposed && seq === modelsSeq) modelsLoading.value = false
  }
}

function onModelsChanged(): void {
  void loadModels()
}

// ---------------------------------------------------------------------------
// 目标句与音频状态
// ---------------------------------------------------------------------------

const targetText = ref<string>(TARGET_SENTENCES[0] ?? '')
const trimmedTarget = computed(() => targetText.value.trim())
const hasTarget = computed(() => trimmedTarget.value.length > 0)
const targetLength = computed(() => targetText.value.length)

const audioBytes = ref<Uint8Array | null>(null)
const audioDurationSec = ref(0)
const audioSource = ref<'record' | 'file' | null>(null)
const audioFileName = ref('')
const hasAudio = computed(() => (audioBytes.value?.length ?? 0) > 0)

const recording = ref(false)
const startingRecording = ref(false)
const stoppingRecording = ref(false)
const elapsedSec = ref(0)
const uploading = ref(false)

const report = ref<PronunciationReport | null>(null)
const evaluating = ref(false)
const addedToReview = ref(false)
const addingToReview = ref(false)
const errorState = ref<ErrorState | null>(null)

const fileInput = ref<HTMLInputElement | null>(null)
const reportRef = ref<HTMLElement | null>(null)
const recordButtonRef = ref<HTMLButtonElement | null>(null)

let recorder: VoiceRecorder | null = null
let timer: ReturnType<typeof setInterval> | null = null
let recordStartedAt = 0
let evaluationSeq = 0
let disposed = false

const interactionLocked = computed(() => evaluating.value || addingToReview.value)

const recordedSecondsLabel = computed(() => {
  const raw = audioDurationSec.value
  if (!Number.isFinite(raw) || raw <= 0) return '0'
  return raw >= 10 ? String(Math.round(raw)) : String(Math.round(raw * 10) / 10)
})

const fileSizeLabel = computed(() => {
  const size = audioBytes.value?.length ?? 0
  if (size <= 0) return ''
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`
  return `${(size / (1024 * 1024)).toFixed(1)} MB`
})

const elapsedLabel = computed(() => {
  const total = Math.max(0, elapsedSec.value)
  return `${String(Math.floor(total / 60)).padStart(2, '0')}:${String(total % 60).padStart(2, '0')}`
})

const recordButtonLabel = computed(() => {
  if (stoppingRecording.value) return '保存录音中…'
  if (recording.value) return '停止录音'
  if (startingRecording.value) return '正在打开麦克风…'
  return '开始录音'
})

const uploadButtonLabel = computed(() => (uploading.value ? '读取中…' : '上传 WAV 文件'))

const audioActionsDisabled = computed(
  () =>
    evaluating.value ||
    addingToReview.value ||
    startingRecording.value ||
    stoppingRecording.value ||
    uploading.value,
)

const canEvaluate = computed(
  () =>
    modelReady.value &&
    hasTarget.value &&
    hasAudio.value &&
    !evaluating.value &&
    !uploading.value &&
    !recording.value &&
    !startingRecording.value &&
    !stoppingRecording.value &&
    !addingToReview.value,
)

const evaluateHint = computed(() => {
  if (evaluating.value) return '正在本机对齐音素与语调，请稍候…'
  if (modelStatus.value === 'loading') return '正在检查本地模型状态…'
  if (modelStatus.value === 'error') return '暂时无法确认本地模型状态，请先重试或去模型设置。'
  if (modelStatus.value === 'missing') return '安装离线 ASR 模型后才能开始评测；目标句可以先选好。'
  if (startingRecording.value) return '正在打开麦克风，请稍候…'
  if (recording.value) return '先点击「停止录音」，保存录音后再开始评测。'
  if (stoppingRecording.value) return '正在保存录音，请稍候…'
  if (uploading.value) return '正在读取录音文件，请稍候…'
  if (!hasTarget.value) return '先选择或输入一句英文，再开始评测。'
  if (!hasAudio.value) return '先录音或上传 WAV 文件，再开始评测。'
  if (!modelReady.value) return '离线模型还没有准备好，请先去模型设置。'
  return '全程在本机完成：离线 ASR 转写 → 音标对齐 → YIN 语调分析。'
})

// ---------------------------------------------------------------------------
// 报告派生数据
// ---------------------------------------------------------------------------

const normalizedScore = computed(() => {
  const raw = Number(report.value?.score)
  if (!Number.isFinite(raw)) return 0
  return Math.round(Math.min(100, Math.max(0, raw)))
})
const scoreBand = computed<ScoreBand>(() => bandForScore(normalizedScore.value))
const displayScore = computed(() => String(normalizedScore.value))
const recognizedLabel = computed(() => {
  const text = (report.value?.recognizedText ?? '').trim()
  return text || '未识别到有效英文'
})

const reportTokens = computed<PhonemeDiffToken[]>(() =>
  report.value && Array.isArray(report.value.tokens) ? report.value.tokens : [],
)
const reportErrorTags = computed<string[]>(() =>
  report.value && Array.isArray(report.value.errorTags) ? report.value.errorTags : [],
)

function formatIpa(value: string | undefined): string {
  const text = (value ?? '').trim()
  if (!text) return ''
  return text.startsWith('/') || text.startsWith('[') ? text : `/${text}/`
}
const expectedIpaLabel = computed(() => formatIpa(report.value?.expectedIpa))
const actualIpaLabel = computed(() => formatIpa(report.value?.actualIpa))

/** 空字符串与 ∅ 一律显示为 ∅，避免出现「 → 」这种缺字。 */
function phonemeText(value: string | undefined | null): string {
  const text = (value ?? '').trim()
  return text === '' || text === '∅' ? '∅' : text
}

function tokenText(token: PhonemeDiffToken): string {
  const expected = phonemeText(token.expected)
  const actual = phonemeText(token.actual)
  if (token.status === 'match') return expected === '∅' ? actual : expected
  if (token.status === 'deletion') return `${expected} → ∅`
  if (token.status === 'insertion') return `∅ → ${actual}`
  return `${expected} → ${actual}`
}

function tokenTitle(token: PhonemeDiffToken): string {
  const expected = phonemeText(token.expected)
  const actual = phonemeText(token.actual)
  let base = ''
  if (token.status === 'match') base = `匹配：/${expected}/`
  else if (token.status === 'deletion') base = `漏音：标准 /${expected}/ 没有读出`
  else if (token.status === 'insertion') base = `多音：多读了 /${actual}/`
  else base = `替换：标准 /${expected}/ → 实际 /${actual}/`
  const hint = (token.hint ?? '').trim()
  return hint ? `${base} · ${hint}` : base
}

function tokenHint(token: PhonemeDiffToken): string {
  const provided = (token.hint ?? '').trim()
  if (provided) return provided
  const expected = phonemeText(token.expected)
  const actual = phonemeText(token.actual)
  if (token.status === 'substitution') {
    return `标准音 /${expected}/ 读成了 /${actual}/，注意口型与发音位置。`
  }
  if (token.status === 'deletion') return `标准音 /${expected}/ 没有读出来，不要吞音。`
  if (token.status === 'insertion') return `多读了 /${actual}/，这里不需要额外发音。`
  return '与标准发音有差异，放慢速度再读一遍。'
}

const issueHints = computed<IssueHint[]>(() => {
  const list: IssueHint[] = []
  reportTokens.value.forEach((token, index) => {
    if (token.status === 'match') return
    list.push({
      key: `hint-${index}-${token.expected}-${token.actual}`,
      pair: tokenText(token),
      hint: tokenHint(token),
    })
  })
  return list
})

function tagLabel(tag: string): string {
  const key = (tag ?? '').trim()
  if (!key) return '未知问题'
  return Object.prototype.hasOwnProperty.call(ERROR_TAG_LABELS, key) ? ERROR_TAG_LABELS[key]! : key
}

// ---------------------------------------------------------------------------
// 错误判定与状态重置
// ---------------------------------------------------------------------------

function isModelRelatedError(error: unknown, message: string): boolean {
  const code = errorCode(error)
  const raw =
    error instanceof Error
      ? `${error.message} ${(error as Error & { raw?: string }).raw ?? ''}`
      : typeof error === 'string'
        ? error
        : ''
  return code === 'MODEL_NOT_INSTALLED' || /MODEL_NOT_INSTALLED/.test(raw) || /模型/.test(message)
}

function setError(next: ErrorState): void {
  errorState.value = next
}

function resetFileInput(): void {
  const input = fileInput.value
  if (!input) return
  try {
    input.value = ''
  } catch {
    /* 某些环境不允许写 file input，忽略 */
  }
}

/** 清空本次尝试（录音 / 报告 / 错误），保留目标句。 */
function resetAttempt(options: { focus?: boolean } = {}): void {
  evaluationSeq += 1
  evaluating.value = false
  report.value = null
  errorState.value = null
  addedToReview.value = false
  audioBytes.value = null
  audioDurationSec.value = 0
  audioSource.value = null
  audioFileName.value = ''
  elapsedSec.value = 0
  resetFileInput()
  if (options.focus) {
    void nextTick(() => {
      if (!disposed) recordButtonRef.value?.focus()
    })
  }
}

function retryAttempt(): void {
  resetAttempt({ focus: true })
}

function removeAudio(): void {
  resetAttempt({ focus: true })
}

function selectTarget(sentence: string): void {
  if (interactionLocked.value) return
  if (targetText.value === sentence) return
  targetText.value = sentence
}

function onTargetInput(event: Event): void {
  const target = event.target as HTMLTextAreaElement | null
  const value = target?.value ?? ''
  const next = value.slice(0, MAX_TARGET_CHARS)
  targetText.value = next
  if (target && target.value !== next) target.value = next
}

// 目标句变化：旧报告、错误与已加入状态全部失效；正在进行的评测结果也会被丢弃。
watch(targetText, () => {
  evaluationSeq += 1
  evaluating.value = false
  if (report.value) report.value = null
  if (errorState.value) errorState.value = null
  if (addedToReview.value) addedToReview.value = false
})

// ---------------------------------------------------------------------------
// 录音（VoiceRecorder）
// ---------------------------------------------------------------------------

function stopTimer(): void {
  if (timer !== null) {
    clearInterval(timer)
    timer = null
  }
}

function startTimer(): void {
  stopTimer()
  recordStartedAt = Date.now()
  elapsedSec.value = 0
  timer = setInterval(() => {
    elapsedSec.value = Math.floor((Date.now() - recordStartedAt) / 1000)
  }, 250)
}

function getRecorder(): VoiceRecorder {
  if (!recorder) recorder = new VoiceRecorder()
  return recorder
}

function releaseRecorder(): void {
  if (!recorder) return
  try {
    recorder.dispose()
  } catch {
    /* 释放失败不阻塞界面 */
  }
  recorder = null
}

async function startRecording(): Promise<void> {
  if (
    startingRecording.value ||
    recording.value ||
    stoppingRecording.value ||
    evaluating.value ||
    uploading.value ||
    addingToReview.value
  ) {
    return
  }
  startingRecording.value = true
  errorState.value = null
  try {
    const instance = getRecorder()
    await instance.start()
    if (disposed) {
      try {
        instance.cancel()
      } catch {
        /* ignore */
      }
      return
    }
    evaluationSeq += 1
    report.value = null
    addedToReview.value = false
    recording.value = true
    startTimer()
  } catch (error) {
    if (disposed) return
    recording.value = false
    stopTimer()
    releaseRecorder()
    setError({
      title: '无法开始录音',
      message: `录音没有开始：${errorMessage(error, '无法访问麦克风')}`,
      hint: '请检查系统麦克风权限，或是否有其他应用正在占用麦克风；也可以直接上传 WAV 文件。',
      needsModel: false,
    })
  } finally {
    if (!disposed) startingRecording.value = false
  }
}

async function stopRecording(): Promise<void> {
  if (!recording.value || stoppingRecording.value) return
  stoppingRecording.value = true
  stopTimer()
  const instance = recorder
  try {
    if (!instance) throw new Error('录音器尚未准备好')
    const audio = await instance.stop()
    if (disposed) return
    recording.value = false
    const bytes =
      audio.wavBytes instanceof Uint8Array ? audio.wavBytes : new Uint8Array(audio.wavBytes ?? [])
    if (bytes.length === 0) {
      setError({
        title: '没有录到声音',
        message: '这次录音是空的，请检查麦克风后再试一次。',
        hint: '请靠近麦克风、提高音量，保持 2–10 秒清晰朗读；也可以上传 WAV 文件。',
        needsModel: false,
      })
      elapsedSec.value = 0
      return
    }
    const duration = Number(audio.durationSec)
    audioBytes.value = bytes
    audioDurationSec.value =
      Number.isFinite(duration) && duration > 0 ? duration : Math.max(1, elapsedSec.value)
    audioSource.value = 'record'
    audioFileName.value = ''
    elapsedSec.value = 0
    report.value = null
    errorState.value = null
    addedToReview.value = false
    evaluationSeq += 1
    resetFileInput()
    void nextTick(() => {
      if (!disposed) recordButtonRef.value?.focus()
    })
  } catch (error) {
    if (disposed) return
    recording.value = false
    releaseRecorder()
    elapsedSec.value = 0
    setError({
      title: '录音没有保存成功',
      message: `保存录音失败：${errorMessage(error, '录音器没有返回音频')}`,
      hint: '请重新点击「开始录音」再试一次；也可以上传 WAV 文件。',
      needsModel: false,
    })
  } finally {
    if (!disposed) stoppingRecording.value = false
  }
}

function cancelRecording(): void {
  if (!recording.value || stoppingRecording.value) return
  stopTimer()
  try {
    recorder?.cancel()
  } catch {
    /* ignore */
  }
  recording.value = false
  elapsedSec.value = 0
}

function onRecordClick(): void {
  if (recording.value) {
    void stopRecording()
    return
  }
  void startRecording()
}

// ---------------------------------------------------------------------------
// 上传 WAV 文件
// ---------------------------------------------------------------------------

function openFilePicker(): void {
  if (audioActionsDisabled.value || recording.value) return
  fileInput.value?.click()
}

async function onFileChange(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement | null
  const file = input?.files?.[0] ?? null
  if (!input || !file) return
  if (
    uploading.value ||
    evaluating.value ||
    startingRecording.value ||
    stoppingRecording.value ||
    recording.value
  ) {
    resetFileInput()
    return
  }
  uploading.value = true
  errorState.value = null
  report.value = null
  addedToReview.value = false
  evaluationSeq += 1
  try {
    const bytes = await readWavFileBytes(file)
    if (disposed) return
    const normalized = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes ?? [])
    if (normalized.length === 0) {
      setError({
        title: '录音文件是空的',
        message: '这个 WAV 文件里没有可用的音频数据。',
        hint: '请换一个有效的 WAV 文件，或直接用麦克风录音。',
        needsModel: false,
      })
      return
    }
    audioBytes.value = normalized
    audioDurationSec.value = 0
    audioSource.value = 'file'
    audioFileName.value = file.name || '未命名.wav'
    errorState.value = null
  } catch (error) {
    if (disposed) return
    setError({
      title: '无法使用这个录音文件',
      message: `读取录音失败：${errorMessage(error, '无法读取该 WAV 文件')}`,
      hint: '只支持 WAV 文件；请换一个文件重试，或直接用麦克风录音。',
      needsModel: false,
    })
  } finally {
    if (!disposed) uploading.value = false
    resetFileInput()
  }
}

// ---------------------------------------------------------------------------
// 评测
// ---------------------------------------------------------------------------

async function startEvaluation(): Promise<void> {
  if (evaluating.value || addingToReview.value) return
  if (!canEvaluate.value) {
    if (modelStatus.value === 'missing') {
      setError({
        title: '还缺少离线识别模型',
        message: '本机还没有安装离线 ASR 模型，请先到模型设置下载或导入。',
        hint: '',
        needsModel: true,
      })
    }
    return
  }
  const bytes = audioBytes.value
  if (!bytes || bytes.length === 0) return
  const text = trimmedTarget.value
  const requestId = ++evaluationSeq
  evaluating.value = true
  errorState.value = null
  report.value = null
  addedToReview.value = false
  try {
    const result = await evaluatePronunciationOffline(text, Array.from(bytes))
    if (disposed || requestId !== evaluationSeq) return
    report.value = result
    await nextTick()
    if (disposed || requestId !== evaluationSeq) return
    try {
      reportRef.value?.scrollIntoView({ behavior: 'smooth', block: 'nearest' })
    } catch {
      /* 忽略滚动失败 */
    }
  } catch (error) {
    if (disposed || requestId !== evaluationSeq) return
    const message = errorMessage(error, '评测没有完成，请稍后重试')
    const needsModel = isModelRelatedError(error, message)
    setError({
      title: needsModel ? '还缺少离线识别模型' : '这次没有评测成功',
      message,
      hint: needsModel
        ? ''
        : '请检查录音是否清晰、目标句是否为英文，或直接再次点击「开始评测」重试。目标句和录音会保留。',
      needsModel,
    })
    if (needsModel) void loadModels()
  } finally {
    if (!disposed && requestId === evaluationSeq) evaluating.value = false
  }
}

// ---------------------------------------------------------------------------
// 加入复习
// ---------------------------------------------------------------------------

async function addToReview(): Promise<void> {
  if (!report.value || addedToReview.value || addingToReview.value) return
  const word = targetText.value.trim().slice(0, 100)
  if (!word) return
  addingToReview.value = true
  try {
    await addSpeakingMistake(word, 'pronunciation_issue')
    if (disposed) return
    addedToReview.value = true
    app.toast('success', '已加入复习队列')
  } catch (error) {
    if (disposed) return
    app.toast('error', `加入复习失败：${errorMessage(error)}`)
  } finally {
    if (!disposed) addingToReview.value = false
  }
}

onMounted(() => {
  if (typeof window !== 'undefined') window.addEventListener(MODELS_CHANGED_EVENT, onModelsChanged)
  void loadModels()
})

onBeforeUnmount(() => {
  disposed = true
  if (typeof window !== 'undefined') {
    window.removeEventListener(MODELS_CHANGED_EVENT, onModelsChanged)
  }
  evaluationSeq += 1
  modelsSeq += 1
  stopTimer()
  if (recorder) {
    if (recording.value) {
      try {
        recorder.cancel()
      } catch {
        /* ignore */
      }
    }
    try {
      recorder.dispose()
    } catch {
      /* ignore */
    }
    recorder = null
  }
})
</script>

<template>
  <div class="pron">
    <!-- ============================== 介绍 + 模型状态 ============================== -->
    <section class="paper-card pron-intro" aria-labelledby="pron-title">
      <div class="pron-intro__copy">
        <p class="eyebrow pron-eyebrow">
          <AudioLines :size="14" :stroke-width="1.9" aria-hidden="true" />
          读音检查
        </p>
        <h2 id="pron-title" class="pron-intro__title font-editorial">
          跟读一句，看看音素和语调差在哪
        </h2>
        <p class="pron-intro__lead">
          离线 ASR 识别你读出的词，ECDICT 提供标准音标逐音对比，YIN
          画出语调曲线；全程在本机完成，不需要 LLM，也不会上传录音。
        </p>
        <ul class="pron-pipeline" aria-label="评测流程">
          <li><span class="pron-pipeline__num tabular-nums">01</span>离线 ASR 词音识别</li>
          <li><span class="pron-pipeline__num tabular-nums">02</span>ECDICT 音标对齐</li>
          <li><span class="pron-pipeline__num tabular-nums">03</span>YIN 语调曲线</li>
        </ul>
      </div>
      <div class="pron-intro__aside">
        <span class="pron-model-pill" :class="`pron-model-pill--${modelStatus}`" role="status">
          <span class="pron-model-pill__dot" aria-hidden="true"></span>
          <span class="pron-model-pill__text">{{ modelPillText }}</span>
        </span>
        <button type="button" class="pron-model-link" @click="emit('go-models')">
          <Settings2 :size="13" :stroke-width="2" aria-hidden="true" />
          模型设置
          <ArrowUpRight :size="13" :stroke-width="2" aria-hidden="true" />
        </button>
      </div>
    </section>

    <!-- 模型加载中 / 读取失败 / 未安装 -->
    <div
      v-if="modelStatus === 'loading'"
      class="paper-card pron-model-notice pron-model-notice--loading"
      role="status"
    >
      <span class="pron-model-notice__icon" aria-hidden="true">
        <LoaderCircle :size="18" class="animate-spin" />
      </span>
      <div class="pron-model-notice__body">
        <p class="pron-model-notice__title font-editorial">正在检查本地离线模型…</p>
        <p class="pron-model-notice__text">正在确认 ASR 模型是否已安装；目标句可以先选好。</p>
      </div>
    </div>

    <div
      v-else-if="modelStatus === 'error'"
      class="paper-card pron-model-notice pron-model-notice--error"
      role="alert"
    >
      <span class="pron-model-notice__icon" aria-hidden="true">
        <AlertCircle :size="19" :stroke-width="1.9" />
      </span>
      <div class="pron-model-notice__body">
        <p class="pron-model-notice__title font-editorial">读取本地模型状态失败</p>
        <p class="pron-model-notice__text">{{ modelsError || '暂时无法确认本机模型状态。' }}</p>
        <p class="pron-model-notice__text">
          读取失败时无法开始评测；请重试，或到模型设置查看本机模型。
        </p>
      </div>
      <div class="pron-model-notice__actions">
        <button
          type="button"
          class="btn btn-primary btn-sm pron-go-models"
          @click="emit('go-models')"
        >
          <Settings2 :size="14" :stroke-width="2" aria-hidden="true" />
          去模型设置
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm pron-retry-models"
          :disabled="modelsLoading"
          @click="loadModels"
        >
          <LoaderCircle v-if="modelsLoading" :size="14" class="animate-spin" aria-hidden="true" />
          <RefreshCw v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          {{ modelsLoading ? '重试中…' : '重试' }}
        </button>
      </div>
    </div>

    <div v-else-if="modelStatus === 'missing'" class="paper-card pron-model-notice" role="status">
      <span class="pron-model-notice__icon" aria-hidden="true">
        <Download :size="19" :stroke-width="1.9" />
      </span>
      <div class="pron-model-notice__body">
        <p class="pron-model-notice__title font-editorial">还没有可用的离线识别模型</p>
        <p class="pron-model-notice__text">
          读音评测需要本机的 Whisper tiny.en（ASR）模型；模型不随安装包附带，请先到「设置 →
          口语模型」下载或导入。安装完成后回到本页点「刷新状态」即可开始评测。
        </p>
      </div>
      <div class="pron-model-notice__actions">
        <button
          type="button"
          class="btn btn-primary btn-sm pron-go-models"
          @click="emit('go-models')"
        >
          <Settings2 :size="14" :stroke-width="2" aria-hidden="true" />
          去模型设置
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm pron-retry-models"
          :disabled="modelsLoading"
          @click="loadModels"
        >
          <LoaderCircle v-if="modelsLoading" :size="14" class="animate-spin" aria-hidden="true" />
          <RefreshCw v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          刷新状态
        </button>
      </div>
    </div>

    <!-- ============================== 目标句 + 音频 + 评测 ============================== -->
    <div class="pron-workspace">
      <!-- 01 目标句 -->
      <section class="paper-card pron-step pron-target" aria-labelledby="pron-target-title">
        <header class="pron-step__head">
          <span class="pron-step__index font-editorial tabular-nums" aria-hidden="true">01</span>
          <div class="pron-step__heading">
            <h3 id="pron-target-title" class="pron-step__title font-editorial">选择跟读目标句</h3>
            <p class="pron-step__sub">从雅思口语常用句里选一句，或自己输入想练的英文句子。</p>
          </div>
        </header>

        <div class="pron-sentences" role="group" aria-label="推荐跟读句">
          <button
            v-for="(sentence, index) in TARGET_SENTENCES"
            :key="sentence"
            type="button"
            class="pron-sentence"
            :class="{ 'is-active': trimmedTarget === sentence }"
            :aria-pressed="trimmedTarget === sentence"
            :disabled="interactionLocked"
            @click="selectTarget(sentence)"
          >
            <span class="pron-sentence__index tabular-nums" aria-hidden="true">
              {{ String(index + 1).padStart(2, '0') }}
            </span>
            <span class="pron-sentence__text">{{ sentence }}</span>
          </button>
        </div>

        <div class="pron-target-field">
          <div class="pron-target-field__row">
            <label for="pron-target-input" class="pron-label">
              跟读目标句 <span>TARGET SENTENCE</span>
            </label>
            <span
              class="pron-counter tabular-nums"
              :class="{ 'is-near-limit': targetLength >= 450 }"
            >
              {{ targetLength }} / {{ MAX_TARGET_CHARS }}
            </span>
          </div>
          <textarea
            id="pron-target-input"
            class="pron-textarea"
            :value="targetText"
            aria-label="跟读目标句"
            rows="2"
            :maxlength="MAX_TARGET_CHARS"
            :disabled="interactionLocked"
            placeholder="选择上面的句子，或在这里输入 / 粘贴一段英文…"
            @input="onTargetInput"
          ></textarea>
          <p class="pron-target-field__hint">
            <Sparkles :size="13" :stroke-width="1.9" aria-hidden="true" />
            <span>建议选 5–20 个词、读起来顺口的完整句子；句子越清晰，音素对齐越准确。</span>
          </p>
        </div>
      </section>

      <div class="pron-side">
        <!-- 02 录音 / 上传 -->
        <section class="paper-card pron-step pron-audio" aria-labelledby="pron-audio-title">
          <header class="pron-step__head">
            <span class="pron-step__index font-editorial tabular-nums" aria-hidden="true">02</span>
            <div class="pron-step__heading">
              <h3 id="pron-audio-title" class="pron-step__title font-editorial">录下你的跟读</h3>
              <p class="pron-step__sub">
                保持 2–10 秒清晰朗读；没有麦克风或想自查时，可以上传现成的 WAV 文件。
              </p>
            </div>
          </header>

          <!-- 录音中 -->
          <div v-if="recording || stoppingRecording" class="pron-recording">
            <span class="pron-recording__dot" aria-hidden="true"></span>
            <div class="pron-recording__text">
              <span class="pron-recording__title">
                {{ stoppingRecording ? '正在保存录音…' : '正在录音…' }}
              </span>
              <span class="pron-recording__time tabular-nums">{{ elapsedLabel }}</span>
            </div>
            <button
              type="button"
              class="btn btn-primary btn-sm pron-record-btn pron-record-btn--stop"
              :disabled="stoppingRecording || evaluating"
              @click="onRecordClick"
            >
              <LoaderCircle
                v-if="stoppingRecording"
                :size="15"
                class="animate-spin"
                aria-hidden="true"
              />
              <Square v-else :size="13" fill="currentColor" aria-hidden="true" />
              {{ recordButtonLabel }}
            </button>
            <button
              v-if="!stoppingRecording"
              type="button"
              class="btn btn-ghost btn-sm pron-record-cancel"
              :disabled="evaluating"
              @click="cancelRecording"
            >
              取消
            </button>
          </div>

          <!-- 空闲 / 开始录音 -->
          <div v-else class="pron-audio-actions">
            <button
              ref="recordButtonRef"
              type="button"
              class="btn btn-primary pron-record-btn"
              :disabled="audioActionsDisabled"
              :aria-busy="startingRecording"
              @click="onRecordClick"
            >
              <LoaderCircle
                v-if="startingRecording"
                :size="17"
                class="animate-spin"
                aria-hidden="true"
              />
              <Mic v-else :size="17" :stroke-width="1.9" aria-hidden="true" />
              {{ recordButtonLabel }}
            </button>
            <button
              type="button"
              class="btn btn-secondary pron-upload-btn"
              :disabled="audioActionsDisabled"
              :aria-busy="uploading"
              @click="openFilePicker"
            >
              <LoaderCircle v-if="uploading" :size="16" class="animate-spin" aria-hidden="true" />
              <Upload v-else :size="16" :stroke-width="1.9" aria-hidden="true" />
              {{ uploadButtonLabel }}
            </button>
            <input
              ref="fileInput"
              class="pron-file-input"
              type="file"
              accept=".wav,audio/wav"
              aria-label="上传跟读录音 WAV"
              tabindex="-1"
              @change="onFileChange"
            />
          </div>

          <!-- 已有音频 -->
          <div
            v-if="hasAudio && !recording && !startingRecording && !stoppingRecording && !uploading"
            class="pron-audio-state"
            role="status"
          >
            <p class="pron-audio-state__main">
              <template v-if="audioSource === 'record'">
                <CheckCircle2 :size="15" :stroke-width="2" aria-hidden="true" />
                <span>已录音 {{ recordedSecondsLabel }} 秒</span>
              </template>
              <template v-else>
                <FileAudio :size="15" :stroke-width="1.9" aria-hidden="true" />
                <span>已选择：</span>
                <span class="pron-audio-state__name">{{ audioFileName }}</span>
                <span v-if="fileSizeLabel" class="pron-audio-state__meta"
                  >· {{ fileSizeLabel }}</span
                >
              </template>
            </p>
            <button
              type="button"
              class="pron-audio-remove"
              aria-label="移除当前录音"
              :disabled="audioActionsDisabled"
              @click="removeAudio"
            >
              <Trash2 :size="13" :stroke-width="1.9" aria-hidden="true" />
              移除
            </button>
          </div>

          <p class="pron-audio-tip">
            <Info :size="13" :stroke-width="1.9" aria-hidden="true" />
            <span>录音只保存在本机内存中；上传仅接受 <code>.wav</code> 文件。</span>
          </p>
        </section>

        <!-- 评测按钮（可能禁用） -->
        <div class="paper-card pron-eval">
          <button
            type="button"
            class="btn btn-primary pron-evaluate"
            :disabled="!canEvaluate"
            :aria-busy="evaluating"
            @click="startEvaluation"
          >
            <LoaderCircle v-if="evaluating" :size="17" class="animate-spin" aria-hidden="true" />
            <Gauge v-else :size="17" :stroke-width="1.9" aria-hidden="true" />
            {{ evaluating ? EVAL_LOADING_TEXT : '开始评测' }}
          </button>
          <p class="pron-eval__hint" role="status" aria-live="polite">
            <Info :size="13" :stroke-width="1.9" aria-hidden="true" />
            <span>{{ evaluateHint }}</span>
          </p>
        </div>

        <!-- 错误提示：模型缺失给 CTA，其他给重试提示 -->
        <div v-if="errorState" class="pron-error" role="alert">
          <AlertCircle :size="17" :stroke-width="2" aria-hidden="true" />
          <div class="pron-error__body">
            <p class="pron-error__title">{{ errorState.title }}</p>
            <p class="pron-error__message">{{ errorState.message }}</p>
            <p v-if="!errorState.needsModel && errorState.hint" class="pron-error__hint">
              {{ errorState.hint }}
            </p>
            <div class="pron-error__actions">
              <button
                v-if="errorState.needsModel"
                type="button"
                class="btn btn-primary btn-sm pron-go-models"
                @click="emit('go-models')"
              >
                <Settings2 :size="14" :stroke-width="2" aria-hidden="true" />
                去模型设置
              </button>
              <button
                type="button"
                class="btn btn-secondary btn-sm pron-error-reset"
                @click="resetAttempt({ focus: true })"
              >
                <RotateCcw :size="14" :stroke-width="1.9" aria-hidden="true" />
                重新选择
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- ============================== 评测报告 ============================== -->
    <section v-if="report" ref="reportRef" class="paper-card pron-report" aria-label="读音评测报告">
      <header class="pron-report__head">
        <div class="pron-report__heading">
          <p class="eyebrow">报告</p>
          <h3 class="pron-report__title font-editorial">这次跟读的结果</h3>
        </div>
        <p class="pron-report__target">
          <span class="pron-report__target-label">目标句</span>
          <span class="pron-report__target-text">{{ report.targetText || trimmedTarget }}</span>
        </p>
      </header>

      <div class="pron-report__grid">
        <!-- 分数 -->
        <div class="pron-score" :class="`pron-score--${scoreBand.tone}`">
          <div
            class="pron-ring"
            role="img"
            :aria-label="`综合得分 ${displayScore} 分（满分 100），${scoreBand.label}`"
          >
            <svg class="pron-ring__svg" viewBox="0 0 120 120" aria-hidden="true">
              <circle class="pron-ring__track" cx="60" cy="60" r="52" />
              <circle
                class="pron-ring__value"
                cx="60"
                cy="60"
                r="52"
                pathLength="100"
                :stroke-dasharray="`${normalizedScore} 100`"
                transform="rotate(-90 60 60)"
              />
            </svg>
            <div class="pron-ring__center" aria-hidden="true">
              <span class="pron-ring__number font-editorial tabular-nums">{{ displayScore }}</span>
              <span class="pron-ring__max tabular-nums">/ 100</span>
            </div>
          </div>
          <div class="pron-score__meta">
            <span class="pron-band">{{ scoreBand.label }}</span>
            <p class="pron-recognized">识别到：{{ recognizedLabel }}</p>
            <p class="pron-score__note">{{ scoreBand.note }}</p>
          </div>
        </div>

        <!-- 音素对比 -->
        <div class="pron-phonemes">
          <div class="pron-subhead">
            <h4 class="pron-subhead__title font-editorial">音素对比</h4>
            <span class="pron-subhead__note">按顺序对比：标准音 → 你的实际发音</span>
          </div>
          <ul class="pron-legend" aria-label="音素状态图例">
            <li
              v-for="item in LEGEND"
              :key="item.status"
              class="pron-legend__item"
              :class="`pron-legend__item--${item.status}`"
            >
              <i class="pron-legend__dot" aria-hidden="true"></i>{{ item.label }}
            </li>
          </ul>
          <div v-if="reportTokens.length" class="pron-tokens" role="list" aria-label="音素逐项对比">
            <span
              v-for="(token, index) in reportTokens"
              :key="`${index}-${token.expected}-${token.actual}-${token.status}`"
              role="listitem"
              class="pron-token"
              :class="`pron-token--${token.status}`"
              :title="tokenTitle(token)"
            >
              {{ tokenText(token) }}
            </span>
          </div>
          <p v-else class="pron-empty-note">这次没有拿到音素对齐结果，可以再测一次。</p>

          <div v-if="issueHints.length" class="pron-hints">
            <p class="pron-hints__title">需要留意的音素</p>
            <ul class="pron-hints__list">
              <li v-for="item in issueHints" :key="item.key" class="pron-hint">
                <span class="pron-hint__pair tabular-nums">{{ item.pair }}</span>
                <span class="pron-hint__text">{{ item.hint }}</span>
              </li>
            </ul>
          </div>

          <p v-if="expectedIpaLabel || actualIpaLabel" class="pron-ipa">
            <span v-if="expectedIpaLabel"
              >标准音标：<span class="pron-ipa__value">{{ expectedIpaLabel }}</span></span
            >
            <span v-if="actualIpaLabel"
              >你的音标：<span class="pron-ipa__value">{{ actualIpaLabel }}</span></span
            >
          </p>
        </div>
      </div>

      <!-- 错误标签 -->
      <div class="pron-tags">
        <div class="pron-subhead">
          <h4 class="pron-subhead__title font-editorial">错误标签</h4>
          <span class="pron-subhead__note">按常见发音问题归类</span>
        </div>
        <ul v-if="reportErrorTags.length" class="pron-tag-list" aria-label="错误标签">
          <li
            v-for="(tag, index) in reportErrorTags"
            :key="`${tag}-${index}`"
            class="pron-tag"
            :title="tag"
          >
            {{ tagLabel(tag) }}
          </li>
        </ul>
        <p v-else class="pron-empty-note">没有命中常见音素错误标签，继续保持。</p>
      </div>

      <!-- 语调曲线 -->
      <div class="pron-pitch">
        <div class="pron-subhead">
          <h4 class="pron-subhead__title font-editorial">语调曲线</h4>
          <span class="pron-subhead__note">YIN 基频 · 0–1 归一化</span>
        </div>
        <PitchChart
          :user="report.userPitchCurve ?? []"
          :reference="report.refPitchCurve ?? null"
          :height="148"
        />
      </div>

      <p class="pron-boundary">
        <Info :size="14" :stroke-width="1.9" aria-hidden="true" />
        <span>当前为离线 ASR 词音 + ECDICT 音标 + YIN 语调评估（非人工/官方评分）。</span>
      </p>

      <div class="pron-report__actions">
        <button
          type="button"
          class="btn btn-primary pron-add-review"
          :disabled="addedToReview || addingToReview"
          @click="addToReview"
        >
          <LoaderCircle v-if="addingToReview" :size="16" class="animate-spin" aria-hidden="true" />
          <CheckCircle2 v-else-if="addedToReview" :size="16" :stroke-width="2" aria-hidden="true" />
          <BookmarkPlus v-else :size="16" :stroke-width="1.9" aria-hidden="true" />
          {{ addedToReview ? '已加入复习' : addingToReview ? '加入中…' : '加入复习' }}
        </button>
        <button
          type="button"
          class="btn btn-secondary pron-retry"
          :disabled="addingToReview || evaluating"
          @click="retryAttempt"
        >
          <RotateCcw :size="15" :stroke-width="1.9" aria-hidden="true" />
          再测一次
        </button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.pron {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

/* ============================== 介绍 ============================== */

.pron-intro {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 14px 20px;
  padding: 18px 18px 16px;
  overflow: hidden;
  background: var(--bg-surface);
}

.pron-intro__copy {
  flex: 1 1 320px;
  min-width: 0;
}

.pron-eyebrow {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 8px;
  color: var(--text-secondary);
}

.pron-eyebrow svg {
  flex: none;
  color: var(--accent);
}

.pron-intro__title {
  color: var(--ink-900, var(--text-primary));
  font-size: clamp(21px, 2.3vw, 28px);
  font-weight: 600;
  line-height: 1.25;
  letter-spacing: -0.015em;
  text-wrap: balance;
}

.pron-intro__lead {
  margin-top: 8px;
  max-width: 46em;
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.75;
}

.pron-pipeline {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 11px;
}

.pron-pipeline li {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 27px;
  padding: 3px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.4;
  white-space: nowrap;
}

.pron-pipeline__num {
  color: var(--accent);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.03em;
}

.pron-intro__aside {
  display: flex;
  flex: 0 1 auto;
  flex-direction: column;
  align-items: flex-end;
  gap: 7px;
  min-width: 0;
  max-width: 100%;
}

.pron-model-pill {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  max-width: 100%;
  min-height: 32px;
  padding: 6px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.45;
}

.pron-model-pill__dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.pron-model-pill__text {
  min-width: 0;
  overflow-wrap: anywhere;
}

.pron-model-pill--loading .pron-model-pill__dot {
  background: var(--accent);
  opacity: 0.7;
}

.pron-model-pill--ready {
  border-color: var(--accent-border);
  background: #f0f7f2;
  color: var(--sem-ok);
}

.pron-model-pill--ready .pron-model-pill__dot {
  background: var(--success, var(--accent));
}

.pron-model-pill--missing {
  border-color: rgba(206, 158, 55, 0.34);
  background: #fbf5e8;
  color: var(--accent);
}

.pron-model-pill--missing .pron-model-pill__dot {
  background: var(--honey-400, var(--accent));
}

.pron-model-pill--error {
  border-color: rgba(200, 77, 53, 0.22);
  background: #fff5f1;
  color: #9c402d;
}

.pron-model-pill--error .pron-model-pill__dot {
  background: var(--coral-500, var(--accent));
}

.pron-model-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 32px;
  padding: 4px 8px;
  border: 0;
  border-radius: 9px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 700;
  transition:
    background-color 0.2s ease,
    color 0.2s ease;
}

.pron-model-link:hover {
  background: var(--bg-subtle);
  color: var(--ink-900, var(--text-primary));
}

/* ============================== 模型提示卡 ============================== */

.pron-model-notice {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 12px;
  padding: 13px 14px;
  border-color: var(--accent-border);
  background: #fffbf2;
}

.pron-model-notice--loading {
  border-color: var(--border-subtle);
  background: var(--bg-surface);
}

.pron-model-notice--error {
  border-color: rgba(200, 77, 53, 0.24);
  background: #fff7f3;
}

.pron-model-notice__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  border-radius: 12px;
  background: var(--accent-soft);
  color: #9a6d1d;
}

.pron-model-notice--loading .pron-model-notice__icon {
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.pron-model-notice--error .pron-model-notice__icon {
  background: var(--accent-soft);
  color: #b34a34;
}

.pron-model-notice__body {
  flex: 1 1 260px;
  min-width: 0;
}

.pron-model-notice__title {
  color: var(--ink-900, var(--text-primary));
  font-size: 16px;
  font-weight: 600;
  line-height: 1.35;
}

.pron-model-notice__text {
  margin-top: 4px;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.pron-model-notice__text + .pron-model-notice__text {
  margin-top: 2px;
}

.pron-model-notice__actions {
  display: flex;
  flex: 0 1 auto;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
}

.pron-model-notice__actions .btn {
  min-height: 38px;
}

.pron-model-notice__actions .btn svg {
  flex: none;
}

/* ============================== 工作区布局 ============================== */

.pron-workspace {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  align-items: start;
  gap: 12px;
}

.pron-side {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

/* 桌面侧栏（约 236px）存在时，1180px 视口下内容约 880px，双栏才不显局促。 */
@media (min-width: 1180px) {
  .pron-workspace {
    grid-template-columns: minmax(0, 1.06fr) minmax(0, 0.94fr);
  }
}

/* ============================== 步骤卡 ============================== */

.pron-step {
  min-width: 0;
  padding: 16px 15px 15px;
}

@media (min-width: 720px) {
  .pron-step {
    padding: 18px 18px 17px;
  }
}

.pron-step__head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.pron-step__index {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 11px;
  background: var(--bg-subtle);
  color: var(--accent);
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.02em;
}

.pron-step__heading {
  min-width: 0;
}

.pron-step__title {
  color: var(--ink-900, var(--text-primary));
  font-size: 18px;
  font-weight: 600;
  line-height: 1.3;
}

.pron-step__sub {
  margin-top: 3px;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.6;
}

/* 目标句 chips */

.pron-sentences {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 13px;
}

.pron-sentence {
  display: inline-flex;
  align-items: flex-start;
  gap: 7px;
  max-width: 100%;
  min-height: 36px;
  padding: 7px 11px 7px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: var(--font-editorial);
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.5;
  text-align: left;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.pron-sentence:hover:not(:disabled):not(.is-active) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--ink-900, var(--text-primary));
}

.pron-sentence.is-active {
  border-color: transparent;
  background: var(--hero-bg);
  color: #ffffff;
}

.pron-sentence__index {
  flex: none;
  color: var(--accent);
  font-family: var(--font-sans);
  font-size: 9.5px;
  font-weight: 700;
  line-height: 1.95;
  letter-spacing: 0.04em;
}

.pron-sentence.is-active .pron-sentence__index {
  color: var(--accent);
}

.pron-sentence__text {
  min-width: 0;
  overflow-wrap: anywhere;
}

.pron-sentence:disabled {
  opacity: 0.62;
}

/* 目标句输入 */

.pron-target-field {
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px dashed var(--border-subtle);
}

.pron-target-field__row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 10px;
}

.pron-label {
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 700;
}

.pron-label span {
  margin-left: 5px;
  color: var(--text-muted);
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.08em;
}

.pron-counter {
  flex: none;
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.pron-counter.is-near-limit {
  color: #b34a34;
}

.pron-textarea {
  display: block;
  width: 100%;
  min-height: 78px;
  margin-top: 7px;
  padding: 11px 12px;
  resize: vertical;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  color: var(--ink-900, var(--text-primary));
  font-family: var(--font-editorial);
  font-size: 15px;
  line-height: 1.65;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.pron-textarea:focus {
  border-color: var(--accent);
  background: var(--bg-surface);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.pron-textarea:focus-visible {
  outline: 2px solid var(--accent-soft);
  outline-offset: 2px;
}

.pron-textarea:disabled {
  opacity: 0.68;
}

.pron-target-field__hint {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 7px;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.6;
}

.pron-target-field__hint svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

/* 录音 / 上传 */

.pron-audio-actions {
  position: relative;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 14px;
}

.pron-record-btn {
  flex: 1 1 150px;
  min-height: 44px;
}

.pron-upload-btn {
  flex: 1 1 150px;
  min-height: 44px;
}

.pron-file-input {
  position: absolute;
  width: 1px;
  height: 1px;
  margin: -1px;
  padding: 0;
  overflow: hidden;
  clip: rect(0 0 0 0);
  clip-path: inset(50%);
  border: 0;
  opacity: 0;
  white-space: nowrap;
}

.pron-recording {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
  margin-top: 14px;
  padding: 10px 11px;
  border: 1px solid var(--accent-border);
  border-radius: 15px;
  background: var(--sem-err-bg);
}

.pron-recording__dot {
  flex: none;
  width: 10px;
  height: 10px;
  border-radius: 999px;
  background: var(--coral-500, var(--accent));
}

.pron-recording__text {
  display: flex;
  flex: 1 1 80px;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.pron-recording__title {
  color: #a8402d;
  font-size: 12px;
  font-weight: 700;
  line-height: 1.4;
}

.pron-recording__time {
  color: var(--ink-900, var(--text-primary));
  font-family: var(--font-editorial);
  font-size: 18px;
  font-weight: 600;
  line-height: 1.2;
}

.pron-recording .btn {
  flex: 0 1 auto;
  min-height: 38px;
}

.pron-recording .pron-record-btn--stop {
  background: var(--ink-900, var(--accent));
}

.pron-recording .pron-record-btn--stop:hover:not(:disabled) {
  background: var(--ink-700, var(--accent));
}

.pron-audio-state {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  margin-top: 12px;
  padding: 9px 11px;
  border: 1px solid var(--accent-border);
  border-radius: 13px;
  background: #f1f8f3;
  color: var(--sem-ok);
}

.pron-audio-state__main {
  display: flex;
  flex: 1 1 180px;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 6px;
  min-width: 0;
  font-size: 12px;
  font-weight: 600;
  line-height: 1.55;
}

.pron-audio-state__main svg {
  flex: none;
}

.pron-audio-state__name {
  min-width: 0;
  overflow-wrap: anywhere;
}

.pron-audio-state__meta {
  color: var(--sem-ok);
  font-size: 11px;
  font-weight: 500;
}

.pron-audio-remove {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  min-height: 32px;
  padding: 4px 8px;
  border: 0;
  border-radius: 9px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
  transition:
    background-color 0.2s ease,
    color 0.2s ease;
}

.pron-audio-remove:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--ink-900, var(--text-primary));
}

.pron-audio-remove:disabled {
  opacity: 0.5;
}

.pron-audio-tip {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 9px;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.6;
}

.pron-audio-tip svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

.pron-audio-tip code,
.pron-target-field__hint code {
  padding: 1px 4px;
  border: 1px solid var(--border-subtle);
  border-radius: 5px;
  background: var(--bg-surface);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 10px;
}

/* 评测按钮卡 */

.pron-eval {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 13px 14px;
}

.pron-evaluate {
  width: 100%;
  min-height: 46px;
  font-size: 14px;
}

.pron-eval__hint {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  color: var(--text-secondary);
  font-size: 11.5px;
  line-height: 1.6;
}

.pron-eval__hint svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

.pron-eval__hint span {
  min-width: 0;
  overflow-wrap: anywhere;
}

/* 错误卡 */

.pron-error {
  display: flex;
  align-items: flex-start;
  gap: 9px;
  padding: 12px 13px;
  border: 1px solid rgba(200, 77, 53, 0.24);
  border-radius: 16px;
  background: #fff5f1;
  color: #9c3f2c;
}

.pron-error > svg {
  flex: none;
  margin-top: 2px;
}

.pron-error__body {
  flex: 1 1 auto;
  min-width: 0;
}

.pron-error__title {
  color: #8f3524;
  font-size: 12.5px;
  font-weight: 700;
  line-height: 1.45;
}

.pron-error__message {
  margin-top: 2px;
  font-size: 12px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.pron-error__hint {
  margin-top: 4px;
  color: rgba(143, 53, 36, 0.78);
  font-size: 11.5px;
  line-height: 1.6;
}

.pron-error__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  margin-top: 9px;
}

.pron-error__actions .btn {
  min-height: 38px;
}

/* ============================== 报告 ============================== */

.pron-report {
  display: flex;
  flex-direction: column;
  gap: 13px;
  min-width: 0;
  padding: 15px 14px 14px;
  background: var(--bg-surface);
}

@media (min-width: 720px) {
  .pron-report {
    gap: 15px;
    padding: 20px 20px 18px;
  }
}

.pron-report__head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 9px 16px;
}

.pron-report__heading {
  flex: 0 1 auto;
  min-width: 0;
}

.pron-report__title {
  margin-top: 5px;
  color: var(--ink-900, var(--text-primary));
  font-size: 22px;
  font-weight: 600;
  line-height: 1.25;
}

.pron-report__target {
  display: flex;
  flex: 1 1 260px;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  max-width: 100%;
  padding: 8px 11px;
  border-left: 2px solid var(--accent-border);
  border-radius: 0 12px 12px 0;
  background: var(--bg-sidebar);
}

@media (min-width: 720px) {
  .pron-report__target {
    max-width: 460px;
  }
}

.pron-report__target-label {
  color: var(--text-muted);
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.1em;
  line-height: 1.4;
  text-transform: uppercase;
}

.pron-report__target-text {
  color: var(--text-primary);
  font-family: var(--font-editorial);
  font-size: 13px;
  font-weight: 500;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.pron-report__grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  align-items: stretch;
  gap: 10px;
}

@media (min-width: 1180px) {
  .pron-report__grid {
    grid-template-columns: minmax(0, 0.72fr) minmax(0, 1.28fr);
    gap: 12px;
  }
}

/* 分数卡 */

.pron-score {
  --score-color: var(--accent);
  --score-soft: var(--accent-soft);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px 14px;
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 20px;
  background: var(--bg-sidebar);
}

@media (min-width: 720px) {
  .pron-score {
    padding: 17px;
  }
}

.pron-score--great {
  --score-color: var(--accent);
  --score-soft: var(--accent-soft);
}

.pron-score--good {
  --score-color: #a9761f;
  --score-soft: var(--accent-soft);
}

.pron-score--fair {
  --score-color: #c25a42;
  --score-soft: var(--accent-soft);
}

.pron-score--low {
  --score-color: #a8402d;
  --score-soft: rgba(200, 77, 53, 0.14);
}

.pron-ring {
  position: relative;
  flex: none;
  width: 112px;
  height: 112px;
  margin: 0 auto;
}

.pron-ring__svg {
  display: block;
  width: 100%;
  height: 100%;
}

.pron-ring__track {
  fill: none;
  stroke: var(--border-subtle);
  stroke-width: 8;
}

.pron-ring__value {
  fill: none;
  stroke: var(--score-color);
  stroke-width: 8;
  stroke-linecap: round;
  transition: stroke-dasharray 0.6s cubic-bezier(0.22, 1, 0.36, 1);
}

.pron-ring__center {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
}

.pron-ring__number {
  color: var(--ink-900, var(--text-primary));
  font-size: 36px;
  font-weight: 600;
  line-height: 1;
  letter-spacing: -0.02em;
}

.pron-ring__max {
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.2;
}

.pron-score__meta {
  display: flex;
  flex: 1 1 128px;
  flex-direction: column;
  align-items: flex-start;
  gap: 5px;
  min-width: 0;
}

.pron-band {
  display: inline-flex;
  align-items: center;
  min-height: 26px;
  padding: 3px 10px;
  border-radius: 999px;
  background: var(--score-soft);
  color: var(--score-color);
  font-size: 12px;
  font-weight: 700;
  line-height: 1.3;
}

.pron-recognized {
  color: var(--ink-900, var(--text-primary));
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.pron-score__note {
  color: var(--text-secondary);
  font-size: 11.5px;
  line-height: 1.65;
}

/* 音素 / 标签 / 语调子卡 */

.pron-phonemes,
.pron-tags,
.pron-pitch {
  min-width: 0;
  padding: 13px 13px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

@media (min-width: 720px) {
  .pron-phonemes,
  .pron-tags,
  .pron-pitch {
    padding: 14px 15px 13px;
  }
}

.pron-subhead {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 2px 10px;
  margin-bottom: 9px;
}

.pron-subhead__title {
  color: var(--ink-900, var(--text-primary));
  font-size: 15.5px;
  font-weight: 600;
  line-height: 1.35;
}

.pron-subhead__note {
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1.5;
}

.pron-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 11px;
  margin-bottom: 10px;
  color: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}

.pron-legend__item {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.pron-legend__dot {
  width: 8px;
  height: 8px;
  border-radius: 999px;
  background: var(--tone-dot, #3f8b68);
}

.pron-legend__item--match {
  --tone-dot: #3f8b68;
}

.pron-legend__item--substitution {
  --tone-dot: #d9a53c;
}

.pron-legend__item--deletion {
  --tone-dot: #dd6a51;
}

.pron-legend__item--insertion {
  --tone-dot: #5b93a5;
}

.pron-tokens {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pron-token {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  max-width: 100%;
  min-height: 32px;
  padding: 4px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-family:
    'Manrope Variable', 'Segoe UI', 'Microsoft YaHei', 'Lucida Sans Unicode', Arial, sans-serif;
  font-size: 14px;
  font-weight: 600;
  line-height: 1.4;
  letter-spacing: 0.01em;
  white-space: nowrap;
  cursor: default;
}

.pron-token--match {
  border-color: #b4d4c4;
  background: #eaf4ef;
  color: var(--sem-ok);
}

.pron-token--substitution {
  border-color: #e8c883;
  background: #fbf3df;
  color: #7a5815;
}

.pron-token--deletion {
  border-color: #f0b7a8;
  background: #fdeee9;
  color: #a23f2c;
}

.pron-token--insertion {
  border-color: #a6c9d4;
  background: #eaf3f6;
  color: #2a5c6b;
}

.pron-hints {
  margin-top: 11px;
  padding-top: 10px;
  border-top: 1px dashed var(--border-subtle);
}

.pron-hints__title {
  margin-bottom: 6px;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 700;
  line-height: 1.5;
}

.pron-hints__list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.pron-hint {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  min-width: 0;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.65;
}

.pron-hint__pair {
  display: inline-flex;
  flex: none;
  align-items: center;
  min-height: 24px;
  padding: 2px 7px;
  border-radius: 8px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-family:
    'Manrope Variable', 'Segoe UI', 'Microsoft YaHei', 'Lucida Sans Unicode', Arial, sans-serif;
  font-size: 11.5px;
  font-weight: 700;
  line-height: 1.4;
  white-space: nowrap;
}

.pron-hint__text {
  min-width: 0;
  padding-top: 2px;
  overflow-wrap: anywhere;
}

.pron-ipa {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  margin-top: 10px;
  color: var(--text-secondary);
  font-size: 11.5px;
  line-height: 1.6;
}

.pron-ipa__value {
  color: var(--text-primary);
  font-family:
    'Manrope Variable', 'Segoe UI', 'Microsoft YaHei', 'Lucida Sans Unicode', Arial, sans-serif;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.pron-empty-note {
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.65;
}

.pron-tag-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pron-tag {
  display: inline-flex;
  align-items: center;
  min-height: 30px;
  padding: 4px 10px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 999px;
  background: #fff4ef;
  color: #9c402d;
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
}

.pron-boundary {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 9px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 13px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 11.5px;
  line-height: 1.65;
}

.pron-boundary svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

.pron-boundary span {
  min-width: 0;
  overflow-wrap: anywhere;
}

.pron-report__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.pron-add-review {
  flex: 1 1 160px;
}

.pron-retry {
  flex: 1 1 140px;
}

@media (min-width: 620px) {
  .pron-add-review {
    flex: 0 0 auto;
    min-width: 172px;
  }

  .pron-retry {
    flex: 0 0 auto;
  }
}

/* ============================== 小屏适配 ============================== */

@media (max-width: 720px) {
  .pron-intro {
    align-items: flex-start;
    padding: 16px 14px 14px;
  }

  .pron-intro__aside {
    flex-direction: row;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    width: 100%;
  }

  .pron-model-pill {
    border-radius: 14px;
  }
}

@media (max-width: 560px) {
  .pron-model-notice {
    padding: 12px;
  }

  .pron-model-notice__actions {
    flex: 1 1 100%;
  }

  .pron-model-notice__actions .btn {
    flex: 1 1 140px;
  }

  .pron-step {
    padding: 14px 13px;
  }

  .pron-report {
    padding: 14px 12px 13px;
  }

  .pron-score {
    padding: 13px;
  }

  .pron-report__target {
    flex-basis: 100%;
  }

  .pron-phonemes,
  .pron-tags,
  .pron-pitch {
    padding: 12px 11px;
  }
}

@media (max-width: 380px) {
  .pron-pipeline li {
    white-space: normal;
  }

  .pron-hint {
    flex-wrap: wrap;
  }
}

@media (prefers-reduced-motion: reduce) {
  .pron-sentence,
  .pron-model-link,
  .pron-audio-remove {
    transition: none;
  }

  .pron-sentence:hover:not(:disabled):not(.is-active) {
    transform: none;
  }

  .pron-recording__dot,
  .pron-model-pill--loading .pron-model-pill__dot {
    animation: none;
  }

  .pron-ring__value {
    transition: none;
  }
}
</style>
