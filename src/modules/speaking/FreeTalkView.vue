<script setup lang="ts">
/**
 * 口语训练 · 自由对话 / 雅思模拟考（Speaking Lab）。
 *
 * - 自由对话：AI 朋友 / 语法伙伴，可选话题；雅思模拟考：固定考官，Part 1–3 本地题库，
 *   Part 2 题卡，结束后仅生成本地指标小结（不调用 AI 点评，aiReviewJson 保持 null）。
 * - 录音：VoiceRecorder 采集 16k 单声道 WAV → transcribeAudioOffline → 自动发送。
 * - 文本兜底：Enter 发送、Shift+Enter 换行；焦点不在输入框 / 按钮时，空格键开始 / 停止录音。
 * - 流式回复：监听 speaking://sentence_ready，按 sessionId 过滤后把句子追加到占位消息，
 *   同时交给 AudioQueue 按 seq 顺序播放；resolve 时用 reply.assistantText 校准全文。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  AudioLines,
  Bookmark,
  BookmarkCheck,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  Clock,
  Gauge,
  History,
  Info,
  Lightbulb,
  LoaderCircle,
  MessageCircleMore,
  Mic,
  RefreshCw,
  RotateCcw,
  Send,
  Sparkles,
  Square,
  Timer,
  Trash2,
  Volume2,
} from 'lucide-vue-next'
import { listLlmProfiles } from '@/api/ai_coach'
import {
  addSpeakingMistake,
  deleteSpeakingSession,
  getSpeakingSession,
  listLocalModels,
  listSpeakingSessions,
  sendFreeTalkStream,
  transcribeAudioOffline,
} from '@/api/speaking'
import { useAppStore } from '@/stores/app'
import type { LlmProfile } from '@/types/ai_coach'
import type {
  LocalModelStatus,
  RolePreset,
  SpeakingMode,
  SpeakingSentencePayload,
  SpeakingSession,
  SpeakingTurn,
  SpeechMetrics,
} from '@/types/speaking'
import { AudioQueue } from '@/utils/audio_queue'
import { VoiceRecorder } from '@/utils/audio_recorder'
import { errorCode, errorMessage } from '@/utils/errors'
import { hasOpenModal, isEditableElement } from '@/utils/keyboard'

const props = withDefaults(
  defineProps<{
    mode: 'free' | 'mock'
    /** 仅当前可见的 FreeTalkView 响应空格录音（SpeakingHub 用 v-show 保留状态）。 */
    active?: boolean
  }>(),
  { active: true },
)

const emit = defineEmits<{ (e: 'go-models'): void }>()

const app = useAppStore()
const isMock = computed(() => props.mode === 'mock')

/* ------------------------------------------------------------------ */
/* 本地题库（不调用 AI 生成题目）                                       */
/* ------------------------------------------------------------------ */

type MockPart = 1 | 2 | 3

interface MockPrompt {
  id: string
  part: MockPart
  title: string
  /** 发送给后端的 topic / cue（Part 2 为题卡主题）。 */
  topic: string
  questions?: string[]
  cuePoints?: string[]
}

const MOCK_PARTS: { value: MockPart; label: string; sub: string }[] = [
  { value: 1, label: 'Part 1', sub: '日常问答' },
  { value: 2, label: 'Part 2', sub: '个人陈述' },
  { value: 3, label: 'Part 3', sub: '讨论' },
]

const MOCK_PROMPTS: MockPrompt[] = [
  {
    id: 'p1-hometown',
    part: 1,
    title: 'Hometown',
    topic: 'Hometown: where you are from and what you like about it',
    questions: [
      'Where are you from originally?',
      'What do you like most about your hometown?',
      'Has your hometown changed much in recent years?',
      'Would you like to live there in the future?',
    ],
  },
  {
    id: 'p1-study',
    part: 1,
    title: 'Study & Work',
    topic: 'Study and work: what you study or do for a living',
    questions: [
      'Do you work or are you a student?',
      'What do you enjoy most about your studies or your job?',
      'Why did you choose this subject or career?',
      'What would you like to do in the future?',
    ],
  },
  {
    id: 'p1-free-time',
    part: 1,
    title: 'Free Time',
    topic: 'Free time: how you relax and spend your weekends',
    questions: [
      'What do you usually do in your free time?',
      'Do you prefer to spend weekends alone or with friends?',
      'Have you started any new hobbies recently?',
      'Is there an activity you would like to try in the future?',
    ],
  },
  {
    id: 'p2-person',
    part: 2,
    title: 'A person who inspired you',
    topic: 'Describe a person who has inspired you.',
    cuePoints: [
      'Who this person is',
      'How you know about him or her',
      'What he or she has done to inspire you',
    ],
  },
  {
    id: 'p2-place',
    part: 2,
    title: 'A place you like to visit',
    topic: 'Describe a place you enjoy visiting.',
    cuePoints: [
      'Where it is',
      'What it looks like and what you do there',
      'Why you like visiting it',
    ],
  },
  {
    id: 'p2-skill',
    part: 2,
    title: 'A skill you learned',
    topic: 'Describe a skill you learned that was difficult at first.',
    cuePoints: [
      'What the skill is',
      'How you learned it',
      'Why it was difficult and how you felt afterwards',
    ],
  },
  {
    id: 'p3-education',
    part: 3,
    title: 'Education & Learning',
    topic: 'Education: what makes a good learner and how people learn best',
    questions: [
      'What makes a good teacher?',
      'Do you think exams are the best way to test learning?',
      'How has online learning changed education?',
    ],
  },
  {
    id: 'p3-technology',
    part: 3,
    title: 'Technology & Communication',
    topic: 'Technology: how technology changes the way people communicate',
    questions: [
      'How has social media changed the way people keep in touch?',
      'Do people communicate better or worse than in the past?',
      'What role should governments play in regulating technology?',
    ],
  },
]

const TOPIC_PRESETS: { label: string; topic: string }[] = [
  { label: '日常闲聊', topic: '日常闲聊：聊聊你今天的生活和心情' },
  { label: '旅行', topic: '旅行：分享一次难忘的旅行经历' },
  { label: '学习', topic: '学习：聊聊你最近在学什么、怎么学' },
  { label: '工作', topic: '工作：谈谈你的工作或理想职业' },
]

const STARTERS: string[] = [
  "Hi! I'd like to practise speaking English with you.",
  'Let me tell you about my day.',
  "Can we talk about travel? I'd love some tips.",
]

const MODE_LABELS: Record<string, string> = {
  free_talk: '自由对话',
  ielts_part1: '雅思 Part 1',
  ielts_part2: '雅思 Part 2',
  ielts_part3: '雅思 Part 3',
}

/* ------------------------------------------------------------------ */
/* 对话消息与会话                                                      */
/* ------------------------------------------------------------------ */

interface TalkMessage {
  id: string
  role: 'user' | 'assistant'
  text: string
  metrics?: SpeechMetrics | null
  /** 已合成语音的本地路径（按句子顺序），用于「重播」。 */
  audioPaths?: string[]
  streaming?: boolean
  failed?: boolean
  collected?: boolean
  createdAt: number
}

interface SendOptions {
  metrics?: SpeechMetrics | null
  audioPath?: string | null
}

type TalkErrorAction = 'ai-settings' | 'models' | null

interface TalkErrorState {
  message: string
  action: TalkErrorAction
}

const messages = ref<TalkMessage[]>([])
const draft = ref('')
const sending = ref(false)
const streamingAssistantId = ref<string | null>(null)
const talkError = ref<TalkErrorState | null>(null)
const messagesEl = ref<HTMLElement | null>(null)
const textareaRef = ref<HTMLTextAreaElement | null>(null)
const collectingId = ref<string | null>(null)

let messageSequence = 0
function nextMessageId(prefix: string): string {
  messageSequence += 1
  return `${prefix}_${Date.now()}_${messageSequence}`
}

function createSessionId(): string {
  return `spk_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`
}

const sessionId = ref(createSessionId())

/* ------------------------------------------------------------------ */
/* 角色 / 部分 / 话题                                                  */
/* ------------------------------------------------------------------ */

const rolePreset = ref<RolePreset>('friend')
const topic = ref('')
const mockPart = ref<MockPart>(1)
const promptIndex = ref(0)
const ended = ref(false)

const promptsForPart = computed<MockPrompt[]>(() =>
  MOCK_PROMPTS.filter((prompt) => prompt.part === mockPart.value),
)
const currentPrompt = computed<MockPrompt>(
  () => promptsForPart.value[promptIndex.value] ?? promptsForPart.value[0]!,
)

const locked = computed(() => isMock.value && ended.value)
const activeRole = computed<RolePreset>(() => (isMock.value ? 'examiner' : rolePreset.value))
const activeMode = computed<SpeakingMode>(() => {
  if (!isMock.value) return 'free_talk'
  if (mockPart.value === 2) return 'ielts_part2'
  if (mockPart.value === 3) return 'ielts_part3'
  return 'ielts_part1'
})
const activeTopic = computed<string | undefined>(() => {
  if (isMock.value) return currentPrompt.value.topic
  const value = topic.value.trim()
  return value || undefined
})

function selectRole(role: RolePreset): void {
  rolePreset.value = role
}

function toggleTopic(preset: (typeof TOPIC_PRESETS)[number]): void {
  topic.value = topic.value === preset.topic ? '' : preset.topic
}

function useStarter(text: string): void {
  draft.value = text
  void nextTick(() => textareaRef.value?.focus())
}

/* ------------------------------------------------------------------ */
/* 模型 / LLM 状态                                                     */
/* ------------------------------------------------------------------ */

const models = ref<LocalModelStatus[]>([])
const modelsLoading = ref(true)
const modelsError = ref('')
const profiles = ref<LlmProfile[]>([])
const llmLoading = ref(true)
const llmError = ref('')

function isAsrModel(model: LocalModelStatus): boolean {
  const category = String(model.category ?? '').toLowerCase()
  const id = String(model.id ?? '').toLowerCase()
  const name = String(model.displayName ?? '').toLowerCase()
  return (
    category.includes('asr') ||
    id.includes('asr') ||
    id.includes('whisper') ||
    name.includes('whisper') ||
    name.includes('语音识别')
  )
}

const installedAsr = computed<LocalModelStatus[]>(() =>
  models.value.filter((model) => isAsrModel(model) && model.isInstalled),
)
const hasAsr = computed(() => installedAsr.value.length > 0)
const hasLlm = computed(() => profiles.value.length > 0)

const asrStatusText = computed(() => {
  if (modelsLoading.value) return '检测中…'
  if (modelsError.value) return '状态未知'
  return hasAsr.value ? '已安装' : '未安装'
})

const llmStatusText = computed(() => {
  if (llmLoading.value) return '检测中…'
  if (llmError.value) return '状态未知'
  return hasLlm.value ? '已配置' : '未配置'
})

async function refreshModels(): Promise<void> {
  modelsLoading.value = true
  modelsError.value = ''
  try {
    models.value = (await listLocalModels()) ?? []
  } catch (error) {
    models.value = []
    modelsError.value = errorMessage(error, '模型状态读取失败')
  } finally {
    modelsLoading.value = false
  }
}

async function refreshLlm(): Promise<void> {
  llmLoading.value = true
  llmError.value = ''
  try {
    profiles.value = (await listLlmProfiles()) ?? []
  } catch (error) {
    profiles.value = []
    llmError.value = errorMessage(error, 'Copilot 配置读取失败')
  } finally {
    llmLoading.value = false
  }
}

async function refreshStatus(): Promise<void> {
  await Promise.all([refreshModels(), refreshLlm()])
}

function goAiSettings(): void {
  app.navigate('ai-settings')
}

/* ------------------------------------------------------------------ */
/* 错误识别                                                            */
/* ------------------------------------------------------------------ */

/** 与写作模块一致的 AI 未配置识别（AI_NOT_CONFIGURED / LLM_NOT_CONFIGURED / 中文提示）。 */
function isAiConfigError(error: unknown): boolean {
  const code = errorCode(error).toUpperCase()
  if (code) {
    if (
      code.includes('NOT_CONFIGURED') ||
      code.includes('CONFIG_MISSING') ||
      code.includes('NO_LLM') ||
      code.includes('NO_PROFILE') ||
      code.includes('PROFILE_NOT_FOUND') ||
      code.includes('API_KEY_MISSING') ||
      code.includes('KEY_MISSING') ||
      code.includes('AI_DISABLED') ||
      code.includes('LLM_DISABLED')
    ) {
      return true
    }
  }
  const message = errorMessage(error)
  return (
    /(尚未|还未|还没有|未|没有)(配置|设置|可用).{0,10}(AI|LLM|教练)/i.test(message) ||
    /(AI|LLM|教练).{0,10}(尚未|还未|未|没有)(配置|设置|可用)/i.test(message) ||
    /(请先|需要|请).{0,8}(配置|设置).{0,8}(AI|LLM|教练)/i.test(message) ||
    /(缺少|没有可用|无可用).{0,8}(AI|LLM|教练|配置)/i.test(message) ||
    /not configured|no (llm|ai) (profile|config)/i.test(message)
  )
}

/** 离线语音 / 发音模型缺失类错误（MODEL_NOT_INSTALLED / ASR_* / 中文「尚未安装…模型」）。 */
function isSpeechModelError(error: unknown): boolean {
  const code = errorCode(error).toUpperCase()
  if (code) {
    if (code.includes('NOT_CONFIGURED') || code.includes('NO_LLM') || code.includes('NO_PROFILE')) {
      return false
    }
    if (
      code.includes('MODEL_NOT_INSTALLED') ||
      code.includes('ASR_NOT') ||
      code.includes('ASR_MODEL') ||
      code.includes('SPEECH_MODEL') ||
      code.includes('MODEL_MISSING') ||
      code.includes('MODEL_NOT_FOUND') ||
      (code.includes('ASR') && code.includes('MISSING'))
    ) {
      return true
    }
  }
  const message = errorMessage(error)
  return (
    /(未安装|尚未安装|没有安装|缺少|未找到|找不到).{0,12}(离线)?(语音|ASR|识别|发音|语音识别)?模型/i.test(
      message,
    ) ||
    /(语音|ASR|识别|发音).{0,8}模型.{0,8}(未安装|尚未安装|不存在|缺失|未找到)/i.test(message) ||
    /去.{0,4}模型(管理|设置)|请先.{0,6}安装.{0,8}模型/.test(message)
  )
}

function setTalkError(message: string, action: TalkErrorAction = null): void {
  talkError.value = { message, action }
}

const errorActionLabel = computed(() => {
  if (talkError.value?.action === 'ai-settings') return '去配置 Copilot'
  if (talkError.value?.action === 'models') return '去模型设置'
  return ''
})

function handleErrorAction(): void {
  const action = talkError.value?.action
  if (action === 'ai-settings') {
    goAiSettings()
    return
  }
  if (action === 'models') emit('go-models')
}

/* ------------------------------------------------------------------ */
/* 录音                                                                */
/* ------------------------------------------------------------------ */

const recorder = new VoiceRecorder()
const audioQueue = new AudioQueue()
const replayQueue = new AudioQueue()

const recording = ref(false)
const startingRecording = ref(false)
const transcribing = ref(false)
const elapsedSec = ref(0)

let recordTimer: ReturnType<typeof setInterval> | null = null
let recordStartedAt = 0
let recordRequestId = 0

function stopRecordTimer(): void {
  if (recordTimer !== null) {
    clearInterval(recordTimer)
    recordTimer = null
  }
}

function startRecordTimer(): void {
  stopRecordTimer()
  recordStartedAt = Date.now()
  elapsedSec.value = 0
  recordTimer = setInterval(() => {
    if (!recording.value) return
    elapsedSec.value = Math.max(0, Math.floor((Date.now() - recordStartedAt) / 1000))
  }, 250)
}

function formatElapsed(totalSec: number): string {
  const safe = Math.max(0, Math.floor(totalSec))
  const minutes = Math.floor(safe / 60)
  const seconds = safe % 60
  return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`
}

const canToggleRecord = computed(
  () =>
    recording.value ||
    (hasAsr.value &&
      !sending.value &&
      !transcribing.value &&
      !startingRecording.value &&
      !locked.value),
)

const canSend = computed(
  () =>
    draft.value.trim().length > 0 &&
    !sending.value &&
    !transcribing.value &&
    !startingRecording.value &&
    !recording.value &&
    !locked.value,
)

const recordButtonTitle = computed(() => {
  if (recording.value) return '停止录音'
  if (!hasAsr.value && !modelsLoading.value)
    return '未安装离线语音识别模型，请先到「设置 → 口语模型」安装'
  if (startingRecording.value) return '正在打开麦克风…'
  if (sending.value) return '请等待 AI 回复结束后再录音'
  return '开始录音（空格）'
})

function cancelRecording(): void {
  recordRequestId += 1
  if (recording.value || startingRecording.value) {
    try {
      recorder.cancel()
    } catch {
      /* ignore */
    }
  }
  recording.value = false
  startingRecording.value = false
  stopRecordTimer()
  elapsedSec.value = 0
}

async function startRecording(): Promise<void> {
  if (startingRecording.value || recording.value || sending.value || transcribing.value) return
  if (locked.value) return
  if (!hasAsr.value) {
    setTalkError(
      '还没有安装离线语音识别模型，请先到「设置 → 口语模型」安装后再录音；现在仍可直接输入英文。',
      'models',
    )
    return
  }
  talkError.value = null
  const requestId = ++recordRequestId
  startingRecording.value = true
  try {
    await recorder.start()
    if (requestId !== recordRequestId || disposed) {
      recorder.cancel()
      return
    }
    recording.value = true
    startRecordTimer()
  } catch (error) {
    if (requestId !== recordRequestId) return
    recording.value = false
    stopRecordTimer()
    const message = errorMessage(error, '无法启动录音，请检查麦克风权限后重试')
    setTalkError(message)
    app.toast('error', message)
  } finally {
    if (requestId === recordRequestId) startingRecording.value = false
  }
}

async function stopRecording(): Promise<void> {
  if (!recording.value || transcribing.value) return
  recordRequestId += 1
  recording.value = false
  stopRecordTimer()
  transcribing.value = true
  let transcript = ''
  let metrics: SpeechMetrics | null = null
  try {
    const audio = await recorder.stop()
    if (disposed) return
    const bytes = audio?.wavBytes ?? new Uint8Array(0)
    if (!bytes.length) {
      setTalkError('没有录到声音，请靠近麦克风再试一次。')
      return
    }
    const asr = await transcribeAudioOffline(Array.from(bytes))
    if (disposed) return
    transcript = String(asr?.transcript ?? '').trim()
    if (!transcript) {
      setTalkError('没有识别到清晰的英语，请再试一次。')
      app.toast('info', '没有识别到清晰的英语，请再试一次')
      return
    }
    metrics = asr?.metrics ?? null
    talkError.value = null
  } catch (error) {
    if (disposed) return
    const message = errorMessage(error, '语音识别失败，请稍后重试')
    const aiConfig = isAiConfigError(error)
    const modelMissing = !aiConfig && isSpeechModelError(error)
    setTalkError(message, aiConfig ? 'ai-settings' : modelMissing ? 'models' : null)
    app.toast('error', message)
    return
  } finally {
    transcribing.value = false
    elapsedSec.value = 0
  }
  // 识别结束即释放「识别中」状态，再自动发送；发送期间不再阻塞录音 UI 的识别提示。
  if (!disposed && transcript) await sendUtterance(transcript, { metrics, audioPath: null })
}

function toggleRecording(): void {
  if (recording.value) {
    void stopRecording()
    return
  }
  void startRecording()
}

/* ------------------------------------------------------------------ */
/* 发送与流式接收                                                      */
/* ------------------------------------------------------------------ */

let streamedEvents = 0

function parseSentencePayload(raw: unknown): SpeakingSentencePayload | null {
  let value: unknown = raw
  if (typeof value === 'string') {
    try {
      value = JSON.parse(value)
    } catch {
      return null
    }
  }
  if (!value || typeof value !== 'object') return null
  const record = value as Record<string, unknown>
  const payloadSession = typeof record.sessionId === 'string' ? record.sessionId : ''
  const seq = Number(record.seq)
  if (!payloadSession || !Number.isFinite(seq)) return null
  return {
    sessionId: payloadSession,
    seq,
    text: typeof record.text === 'string' ? record.text : '',
    audioLocalPath: typeof record.audioLocalPath === 'string' ? record.audioLocalPath : '',
  }
}

function handleSentenceEvent(raw: unknown): void {
  if (disposed) return
  const payload = parseSentencePayload(raw)
  if (!payload) return
  // 两个 FreeTalkView 实例同时监听同一事件：按 sessionId 与本轮 sending 过滤。
  if (!sending.value || payload.sessionId !== sessionId.value) return
  const assistant = messages.value.find((item) => item.id === streamingAssistantId.value)
  if (!assistant) return

  streamedEvents += 1
  const piece = payload.text.trim()
  if (piece) {
    assistant.text = assistant.text ? `${assistant.text} ${piece}` : piece
  }
  if (payload.audioLocalPath.trim()) {
    if (!assistant.audioPaths) assistant.audioPaths = []
    assistant.audioPaths.push(payload.audioLocalPath)
  }
  audioQueue.enqueue(payload)
  void scrollToBottom()
}

async function sendUtterance(rawText: string, options: SendOptions = {}): Promise<boolean> {
  const text = rawText.trim()
  if (!text || sending.value || transcribing.value || recording.value || locked.value) return false

  talkError.value = null
  const metrics = options.metrics ?? null
  const audioPath = options.audioPath ?? null

  // 重试上一条发送失败的用户消息：复用原气泡，不重复插入。
  const last = messages.value[messages.value.length - 1]
  let userMessage: TalkMessage
  if (last && last.role === 'user' && last.failed && last.text === text) {
    userMessage = last
    userMessage.failed = false
    userMessage.metrics = metrics
  } else {
    userMessage = {
      id: nextMessageId('user'),
      role: 'user',
      text,
      metrics,
      createdAt: Date.now(),
    }
    messages.value.push(userMessage)
  }

  const assistantMessage: TalkMessage = {
    id: nextMessageId('assistant'),
    role: 'assistant',
    text: '',
    audioPaths: [],
    streaming: true,
    createdAt: Date.now(),
  }
  messages.value.push(assistantMessage)
  streamingAssistantId.value = assistantMessage.id
  streamedEvents = 0
  sending.value = true
  draft.value = ''
  void scrollToBottom()

  try {
    const reply = await sendFreeTalkStream({
      sessionId: sessionId.value,
      userText: text,
      role: activeRole.value,
      mode: activeMode.value,
      topic: activeTopic.value,
      metrics,
      audioPath,
    })
    if (disposed) return true

    const target = messages.value.find((item) => item.id === assistantMessage.id)
    if (target) {
      const streamed = target.text.trim()
      const replyText = typeof reply?.assistantText === 'string' ? reply.assistantText.trim() : ''
      let finalText = replyText || streamed

      // 非流式服务器（没有 sentence_ready 事件）时，用 reply.sentences 兜底文本与音频。
      if (streamedEvents === 0 && reply && Array.isArray(reply.sentences)) {
        const fallbackPaths: string[] = []
        const fallbackTexts: string[] = []
        for (const sentence of reply.sentences) {
          if (!sentence) continue
          if (typeof sentence.text === 'string' && sentence.text.trim()) {
            fallbackTexts.push(sentence.text.trim())
          }
          if (typeof sentence.audioLocalPath === 'string' && sentence.audioLocalPath.trim()) {
            fallbackPaths.push(sentence.audioLocalPath)
          }
        }
        if (!finalText && fallbackTexts.length) finalText = fallbackTexts.join(' ')
        if (fallbackPaths.length) {
          target.audioPaths = fallbackPaths
          fallbackPaths.forEach((path, index) => {
            audioQueue.enqueue({
              sessionId: reply.sessionId || sessionId.value,
              seq: index + 1,
              text: fallbackTexts[index] ?? '',
              audioLocalPath: path,
            })
          })
        }
      }

      target.text = finalText || '（AI 没有返回内容，请再试一次）'
      target.streaming = false
    }

    sending.value = false
    streamingAssistantId.value = null
    void scrollToBottom()
    // 历史列表为 best effort，失败不影响当前对话。
    void refreshHistory()
    return true
  } catch (error) {
    if (disposed) return false
    const target = messages.value.find((item) => item.id === assistantMessage.id)
    const partial = target?.text.trim() ?? ''
    if (target) {
      if (partial) target.streaming = false
      else messages.value = messages.value.filter((item) => item.id !== target.id)
    }

    const message = errorMessage(error, '发送失败，请稍后重试')
    const aiConfig = isAiConfigError(error)
    const modelMissing = !aiConfig && isSpeechModelError(error)
    setTalkError(message, aiConfig ? 'ai-settings' : modelMissing ? 'models' : null)
    app.toast('error', `发送失败：${message}`)

    // 未收到任何回复内容时：保留用户发言并标记失败，把原文放回输入框方便重试。
    if (!partial) {
      const failedUser = messages.value.find((item) => item.id === userMessage.id)
      if (failedUser) failedUser.failed = true
      if (!draft.value.trim()) draft.value = text
    }
    sending.value = false
    streamingAssistantId.value = null
    void scrollToBottom()
    return false
  }
}

function onSubmit(): void {
  if (!canSend.value) return
  void sendUtterance(draft.value)
}

function onTextareaKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Enter' || event.shiftKey) return
  if (event.isComposing || event.keyCode === 229) return
  event.preventDefault()
  if (canSend.value) void sendUtterance(draft.value)
}

async function scrollToBottom(): Promise<void> {
  await nextTick()
  const el = messagesEl.value
  if (!el) return
  try {
    el.scrollTop = el.scrollHeight
  } catch {
    /* ignore */
  }
}

/* ------------------------------------------------------------------ */
/* 全局空格录音                                                        */
/* ------------------------------------------------------------------ */

function isInteractiveForSpace(target: EventTarget | null): boolean {
  if (typeof Element === 'undefined' || !(target instanceof Element)) return false
  return Boolean(
    target.closest(
      'button, a[href], summary, select, [role="button"], [role="tab"], [role="switch"], [role="radio"], [role="checkbox"], [role="link"], [tabindex]:not([tabindex="-1"])',
    ),
  )
}

function onToggleVoiceEvent(): void {
  if (!props.active || hasOpenModal() || locked.value) return
  if (!recording.value && !canToggleRecord.value) return
  toggleRecording()
}

function onWindowKeydown(event: KeyboardEvent): void {
  if (event.key !== ' ' && event.code !== 'Space') return
  if (event.defaultPrevented || event.repeat || event.ctrlKey || event.metaKey || event.altKey) {
    return
  }
  if (!props.active) return
  if (hasOpenModal()) return
  if (isEditableElement(event.target) || isEditableElement(document.activeElement)) return
  if (isInteractiveForSpace(event.target) || isInteractiveForSpace(document.activeElement)) return
  if (locked.value) return
  if (!recording.value && !canToggleRecord.value) return
  event.preventDefault()
  toggleRecording()
}

/* ------------------------------------------------------------------ */
/* 收藏 / 重播                                                         */
/* ------------------------------------------------------------------ */

function expressionToCollect(text: string): string {
  const clean = (text ?? '').replace(/\s+/g, ' ').trim()
  return Array.from(clean).slice(0, 80).join('').trim()
}

async function collectExpression(message: TalkMessage): Promise<void> {
  if (message.collected || collectingId.value) return
  const word = expressionToCollect(message.text)
  if (!word) {
    app.toast('info', '这条回复还没有可收藏的内容')
    return
  }
  collectingId.value = message.id
  try {
    await addSpeakingMistake(word, 'speaking_expression')
    message.collected = true
    app.toast('success', '已收藏表达')
  } catch (error) {
    app.toast('error', `收藏失败：${errorMessage(error)}`)
  } finally {
    collectingId.value = null
  }
}

function hasReplay(message: TalkMessage): boolean {
  return (message.audioPaths?.length ?? 0) > 0
}

function replayMessage(message: TalkMessage): void {
  const paths = (message.audioPaths ?? []).filter(
    (path) => typeof path === 'string' && path.trim().length > 0,
  )
  if (!paths.length) return
  audioQueue.clear()
  replayQueue.clear()
  paths.forEach((path, index) => {
    replayQueue.enqueue({
      sessionId: sessionId.value,
      seq: index + 1,
      text: '',
      audioLocalPath: path,
    })
  })
}

/* ------------------------------------------------------------------ */
/* 会话小结 / 新会话                                                   */
/* ------------------------------------------------------------------ */

const userMessages = computed(() => messages.value.filter((item) => item.role === 'user'))

const summary = computed(() => {
  const userTurns = userMessages.value.length
  const withMetrics = userMessages.value
    .map((item) => item.metrics)
    .filter((item): item is SpeechMetrics => Boolean(item))
  const hasMetrics = withMetrics.length > 0
  const avgWpm =
    hasMetrics && withMetrics.some((item) => Number(item.wpm) > 0)
      ? Math.round(
          withMetrics.reduce((sum, item) => sum + Math.max(0, Number(item.wpm) || 0), 0) /
            withMetrics.length,
        )
      : null
  const maxPauseSec = hasMetrics
    ? Math.round(
        Math.max(...withMetrics.map((item) => Math.max(0, Number(item.maxPauseSec) || 0))) * 10,
      ) / 10
    : null
  const fillerTotal = withMetrics.reduce(
    (sum, item) => sum + Math.max(0, Number(item.fillerCount) || 0),
    0,
  )

  const tips: string[] = []
  if (!hasMetrics) {
    tips.push('本轮还没有录音指标；下一次试着用麦克风作答，结束后就能看到语速、停顿与口头禅。')
  } else {
    if (avgWpm !== null && avgWpm > 170) {
      tips.push(`平均语速 ${avgWpm} WPM 偏快，试着放慢到 120–160 WPM，把每个词说清楚。`)
    } else if (avgWpm !== null && avgWpm < 95) {
      tips.push(`平均语速 ${avgWpm} WPM 偏慢，先想好两个关键词，再连贯地说完整句。`)
    } else if (avgWpm !== null) {
      tips.push(`平均语速 ${avgWpm} WPM 接近自然对话区间，继续保持清楚、稳定的节奏。`)
    }
    if (maxPauseSec !== null && maxPauseSec >= 3) {
      tips.push(`最长停顿 ${maxPauseSec} 秒偏长，Part 2 可以先用 1 分钟写下 3 个关键词再展开。`)
    }
    if (fillerTotal >= 3) {
      tips.push(`口头禅共出现 ${fillerTotal} 次，试着用短暂停顿代替 um / er / you know。`)
    }
  }
  tips.push('Part 2 准备 1 分钟：按「是什么 → 细节 → 感受」写下 3 个关键词，再连续说满 2 分钟。')
  tips.push('回答 Part 1 用「直接回答 + 一句原因或例子」，不要只答 Yes / No。')

  return { userTurns, avgWpm, maxPauseSec, fillerTotal, hasMetrics, tips }
})

const canEndMock = computed(
  () =>
    isMock.value &&
    !ended.value &&
    summary.value.userTurns > 0 &&
    !sending.value &&
    !recording.value &&
    !transcribing.value &&
    !startingRecording.value,
)

function endMock(): void {
  if (!isMock.value || ended.value || sending.value) return
  if (recording.value || startingRecording.value) cancelRecording()
  ended.value = true
  talkError.value = null
  app.toast('info', '模拟已结束，已生成本地小结')
  void scrollToBottom()
}

function selectPart(part: MockPart): void {
  if (part === mockPart.value || sending.value || transcribing.value || startingRecording.value) {
    return
  }
  if (recording.value) cancelRecording()
  mockPart.value = part
  promptIndex.value = 0
  if (messages.value.length > 0 || ended.value) resetConversation()
}

function changePrompt(step: number): void {
  const list = promptsForPart.value
  if (list.length <= 1 || sending.value || transcribing.value || startingRecording.value) return
  const next = Math.min(list.length - 1, Math.max(0, promptIndex.value + step))
  if (next === promptIndex.value) return
  if (recording.value) cancelRecording()
  promptIndex.value = next
  if (messages.value.length > 0 || ended.value) resetConversation()
}

function newSession(): void {
  if (sending.value || transcribing.value || startingRecording.value || loadingSessionId.value) {
    return
  }
  resetConversation()
}

function resetConversation(): void {
  if (recording.value || startingRecording.value) cancelRecording()
  stopRecordTimer()
  recording.value = false
  elapsedSec.value = 0
  audioQueue.clear()
  replayQueue.clear()
  messages.value = []
  draft.value = ''
  talkError.value = null
  ended.value = false
  streamingAssistantId.value = null
  streamedEvents = 0
  sessionId.value = createSessionId()
}

/* ------------------------------------------------------------------ */
/* 历史对话                                                            */
/* ------------------------------------------------------------------ */

const recentSessions = ref<SpeakingSession[]>([])
const historyLoading = ref(false)
const historyError = ref('')
const loadingSessionId = ref<string | null>(null)
const deletingId = ref<string | null>(null)
const confirmDeleteId = ref<string | null>(null)

function isMockSessionMode(mode: string): boolean {
  return /^ielts/.test(mode)
}

const visibleSessions = computed<SpeakingSession[]>(() =>
  recentSessions.value
    .filter((session) =>
      isMock.value
        ? isMockSessionMode(String(session.mode))
        : !isMockSessionMode(String(session.mode)),
    )
    .slice(0, 6),
)

async function refreshHistory(): Promise<void> {
  historyLoading.value = true
  historyError.value = ''
  try {
    recentSessions.value = (await listSpeakingSessions(8)) ?? []
  } catch {
    historyError.value = '历史记录暂不可用'
  } finally {
    historyLoading.value = false
  }
}

function sessionModeLabel(mode: string): string {
  return MODE_LABELS[mode] ?? (isMockSessionMode(mode) ? '雅思模拟考' : '自由对话')
}

function sessionTitle(session: SpeakingSession): string {
  const raw = String(session.topic ?? '')
    .replace(/\s+/g, ' ')
    .trim()
  if (!raw) return sessionModeLabel(String(session.mode))
  return raw.length > 34 ? `${raw.slice(0, 34)}…` : raw
}

function formatSessionTime(createdAt: number): string {
  if (!Number.isFinite(createdAt)) return ''
  const date = new Date(createdAt)
  if (Number.isNaN(date.getTime())) return ''
  const now = new Date()
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate()
  if (sameDay) {
    return date.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false })
  }
  return date.toLocaleDateString('zh-CN', { month: 'numeric', day: 'numeric' })
}

function turnsToMessages(turns: SpeakingTurn[]): TalkMessage[] {
  return turns
    .slice()
    .sort((a, b) => (Number(a.createdAt) || 0) - (Number(b.createdAt) || 0))
    .map((turn, index) => ({
      id: String(turn.id || `history_${index}`),
      role: turn.speaker === 'assistant' ? ('assistant' as const) : ('user' as const),
      text: String(turn.transcript ?? ''),
      metrics: turn.metrics ?? null,
      audioPaths: turn.audioPath ? [turn.audioPath] : [],
      createdAt: Number(turn.createdAt) || Date.now(),
    }))
}

function applySessionDetail(session: SpeakingSession, turns: SpeakingTurn[]): void {
  sessionId.value = session.id
  draft.value = ''
  talkError.value = null
  streamingAssistantId.value = null
  streamedEvents = 0
  ended.value = false
  audioQueue.clear()
  replayQueue.clear()
  messages.value = turnsToMessages(turns ?? [])

  if (isMock.value) {
    const mode = String(session.mode ?? '')
    if (mode === 'ielts_part2') mockPart.value = 2
    else if (mode === 'ielts_part3') mockPart.value = 3
    else if (mode === 'ielts_part1') mockPart.value = 1
    const list = promptsForPart.value
    const matched = list.findIndex((prompt) => prompt.topic === session.topic)
    promptIndex.value = matched >= 0 ? matched : 0
    ended.value = messages.value.length > 0
  } else {
    if (session.rolePreset === 'friend' || session.rolePreset === 'grammar_partner') {
      rolePreset.value = session.rolePreset
    }
    topic.value = typeof session.topic === 'string' ? session.topic : ''
  }

  void scrollToBottom()
}

async function loadSession(session: SpeakingSession): Promise<void> {
  if (
    sending.value ||
    transcribing.value ||
    startingRecording.value ||
    loadingSessionId.value !== null
  ) {
    return
  }
  if (recording.value) cancelRecording()
  loadingSessionId.value = session.id
  try {
    const detail = await getSpeakingSession(session.id)
    if (disposed) return
    if (detail?.session) applySessionDetail(detail.session, detail.turns ?? [])
  } catch (error) {
    app.toast('error', `加载对话失败：${errorMessage(error)}`)
  } finally {
    loadingSessionId.value = null
  }
}

function askDelete(id: string): void {
  if (deletingId.value) return
  confirmDeleteId.value = confirmDeleteId.value === id ? null : id
}

function cancelDelete(): void {
  confirmDeleteId.value = null
}

async function removeSession(session: SpeakingSession): Promise<void> {
  if (deletingId.value) return
  deletingId.value = session.id
  try {
    await deleteSpeakingSession(session.id)
    recentSessions.value = recentSessions.value.filter((item) => item.id !== session.id)
    confirmDeleteId.value = null
    if (sessionId.value === session.id) resetConversation()
    app.toast('success', '已删除历史对话')
  } catch (error) {
    app.toast('error', `删除失败：${errorMessage(error)}`)
  } finally {
    deletingId.value = null
  }
}

/* ------------------------------------------------------------------ */
/* 生命周期                                                            */
/* ------------------------------------------------------------------ */

let disposed = false
let unlisten: UnlistenFn | null = null

async function registerStreamListener(): Promise<void> {
  try {
    const off = await listen<SpeakingSentencePayload>('speaking://sentence_ready', (event) => {
      handleSentenceEvent(event?.payload)
    })
    if (disposed) {
      off()
      return
    }
    unlisten = off
  } catch {
    /* 非 Tauri 环境 / 事件总线不可用：仍可通过 reply.assistantText 完成对话 */
  }
}

watch(
  () => props.active,
  (active) => {
    if (!active) cancelRecording()
  },
)

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown)
  window.addEventListener('mimir:toggle-voice-input', onToggleVoiceEvent)
  void refreshStatus()
  void refreshHistory()
  void registerStreamListener()
})

onBeforeUnmount(() => {
  disposed = true
  window.removeEventListener('keydown', onWindowKeydown)
  window.removeEventListener('mimir:toggle-voice-input', onToggleVoiceEvent)
  cancelRecording()
  stopRecordTimer()
  try {
    recorder.dispose()
  } catch {
    /* ignore */
  }
  audioQueue.dispose()
  replayQueue.dispose()
  const off = unlisten
  unlisten = null
  if (off) {
    try {
      off()
    } catch {
      /* ignore */
    }
  }
})
</script>

<template>
  <div class="talk-view" :data-talk-mode="mode">
    <div class="talk-layout">
      <article class="talk-main paper-card">
        <header class="talk-head">
          <div class="talk-head__title">
            <span class="talk-head__icon" aria-hidden="true">
              <component
                :is="isMock ? AudioLines : MessageCircleMore"
                :size="18"
                :stroke-width="1.8"
              />
            </span>
            <div class="min-w-0">
              <p class="talk-head__eyebrow">
                {{ isMock ? '模拟考试' : '自由对话' }}
              </p>
              <h2 class="talk-head__heading font-editorial">
                {{ isMock ? '按考官节奏，完整练一轮' : '想聊什么，就开口说' }}
              </h2>
            </div>
          </div>
          <button
            type="button"
            class="btn btn-secondary btn-sm talk-new-btn"
            :disabled="sending || transcribing || startingRecording || loadingSessionId !== null"
            @click="newSession"
          >
            <RotateCcw :size="14" :stroke-width="1.9" aria-hidden="true" />
            {{ isMock ? '重新开始' : '新对话' }}
          </button>
        </header>

        <!-- 模型 / AI 教练状态 -->
        <div class="talk-status">
          <span class="talk-chip" :class="hasAsr ? 'is-ok' : 'is-warn'" data-status="asr">
            <span class="talk-chip__dot" aria-hidden="true"></span>
            离线语音识别 · <b>{{ asrStatusText }}</b>
          </span>
          <button
            v-if="!modelsLoading && !hasAsr"
            type="button"
            class="talk-status__link"
            @click="emit('go-models')"
          >
            去模型设置
          </button>
          <span class="talk-chip" :class="hasLlm ? 'is-ok' : 'is-warn'" data-status="llm">
            <span class="talk-chip__dot" aria-hidden="true"></span>
            Copilot · <b>{{ llmStatusText }}</b>
          </span>
          <button
            type="button"
            class="talk-status__refresh"
            aria-label="刷新模型与 Copilot 状态"
            title="刷新状态"
            :disabled="modelsLoading || llmLoading"
            @click="refreshStatus"
          >
            <RefreshCw
              :size="13"
              :stroke-width="1.9"
              :class="{ 'is-spinning': modelsLoading || llmLoading }"
              aria-hidden="true"
            />
            <span>刷新</span>
          </button>
        </div>

        <div
          v-if="!llmLoading && !hasLlm"
          class="talk-banner inline-alert inline-alert--info"
          role="status"
        >
          <Info :size="14" :stroke-width="2" class="inline-alert__icon" aria-hidden="true" />
          <div class="inline-alert__body">
            {{
              llmError
                ? `Copilot 配置读取失败：${llmError}。`
                : '还没有配置 Copilot，配置一个 OpenAI 兼容模型后就能开始对话。'
            }}
          </div>
          <button type="button" class="talk-banner__cta" @click="goAiSettings">
            去配置 Copilot
          </button>
        </div>

        <!-- 自由对话：角色 + 可选话题 -->
        <div v-if="!isMock" class="talk-settings">
          <div class="talk-setting">
            <span class="talk-setting__label">对话角色</span>
            <div class="talk-chips" role="group" aria-label="对话角色">
              <button
                type="button"
                class="talk-pill"
                :class="{ 'is-active': rolePreset === 'friend' }"
                :aria-pressed="rolePreset === 'friend'"
                @click="selectRole('friend')"
              >
                <span class="talk-pill__title">朋友</span>
                <span class="talk-pill__sub">轻松闲聊，像朋友一样</span>
              </button>
              <button
                type="button"
                class="talk-pill"
                :class="{ 'is-active': rolePreset === 'grammar_partner' }"
                :aria-pressed="rolePreset === 'grammar_partner'"
                @click="selectRole('grammar_partner')"
              >
                <span class="talk-pill__title">语法伙伴</span>
                <span class="talk-pill__sub">温和指出表达问题</span>
              </button>
            </div>
          </div>
          <div class="talk-setting">
            <span class="talk-setting__label">话题 <em>可选</em></span>
            <div class="talk-topic-row">
              <div class="talk-chips" role="group" aria-label="对话话题">
                <button
                  v-for="preset in TOPIC_PRESETS"
                  :key="preset.label"
                  type="button"
                  class="talk-pill talk-pill--sm"
                  :class="{ 'is-active': topic === preset.topic }"
                  :aria-pressed="topic === preset.topic"
                  @click="toggleTopic(preset)"
                >
                  {{ preset.label }}
                </button>
              </div>
              <input
                v-model="topic"
                type="text"
                class="talk-topic-input field-input"
                aria-label="自定义话题"
                placeholder="也可以自己写一个话题（可选）"
                maxlength="120"
              />
            </div>
          </div>
        </div>

        <!-- 雅思模拟考：固定考官 + Part 选择 + 本地题库 / Part 2 题卡 -->
        <div v-else class="talk-settings talk-settings--mock">
          <div class="talk-setting talk-setting--role">
            <span class="talk-setting__label">对话角色</span>
            <span class="talk-chip talk-chip--role">考官</span>
            <span class="talk-setting__hint">角色固定为考官，按真实考试节奏提问。</span>
          </div>
          <div class="talk-part-row">
            <div class="talk-chips" role="group" aria-label="考试部分">
              <button
                v-for="part in MOCK_PARTS"
                :key="part.value"
                type="button"
                class="talk-pill talk-pill--part"
                :class="{ 'is-active': mockPart === part.value }"
                :aria-pressed="mockPart === part.value"
                :data-part="part.value"
                :disabled="sending || transcribing || startingRecording"
                @click="selectPart(part.value)"
              >
                <span class="talk-pill__title">{{ part.label }}</span>
                <span class="talk-pill__sub">{{ part.sub }}</span>
              </button>
            </div>
            <button
              v-if="canEndMock"
              type="button"
              class="btn btn-secondary btn-sm talk-end-btn"
              @click="endMock"
            >
              结束模拟
            </button>
            <span v-else-if="ended" class="talk-chip is-ok">
              <CircleCheck :size="13" :stroke-width="2" aria-hidden="true" />
              模拟已结束
            </span>
          </div>

          <div
            class="talk-prompt-card"
            :class="{ 'talk-cue-card': currentPrompt.part === 2 }"
            :data-prompt-part="currentPrompt.part"
          >
            <div class="talk-prompt-card__head">
              <div class="min-w-0">
                <p class="talk-prompt-card__eyebrow">
                  {{
                    currentPrompt.part === 2
                      ? '题卡 · Part 2'
                      : `PART ${currentPrompt.part} · 本地题库`
                  }}
                </p>
                <h3 class="talk-prompt-card__title font-editorial">{{ currentPrompt.title }}</h3>
              </div>
              <div class="talk-prompt-nav">
                <button
                  type="button"
                  class="talk-prompt-nav__btn"
                  aria-label="上一题"
                  :disabled="promptIndex === 0 || sending || transcribing"
                  @click="changePrompt(-1)"
                >
                  <ChevronLeft :size="15" :stroke-width="2" aria-hidden="true" />
                </button>
                <span class="talk-prompt-nav__count tabular-nums">
                  {{ promptIndex + 1 }} / {{ promptsForPart.length }}
                </span>
                <button
                  type="button"
                  class="talk-prompt-nav__btn"
                  aria-label="下一题"
                  :disabled="promptIndex >= promptsForPart.length - 1 || sending || transcribing"
                  @click="changePrompt(1)"
                >
                  <ChevronRight :size="15" :stroke-width="2" aria-hidden="true" />
                </button>
              </div>
            </div>

            <template v-if="currentPrompt.part === 2">
              <p class="talk-cue-card__lead">{{ currentPrompt.topic }}</p>
              <p class="talk-cue-card__sub">You should say:</p>
              <ul class="talk-cue-card__points">
                <li v-for="point in currentPrompt.cuePoints ?? []" :key="point">{{ point }}</li>
              </ul>
              <p class="talk-cue-card__meta">
                <Clock :size="12" :stroke-width="2" aria-hidden="true" />
                准备 1 分钟 · 作答 2 分钟
              </p>
            </template>
            <template v-else>
              <p class="talk-prompt-card__lead">{{ currentPrompt.topic }}</p>
              <div class="talk-question-bank">
                <p class="talk-question-bank__label">代表性考题</p>
                <ul class="talk-question-bank__list">
                  <li v-for="question in currentPrompt.questions ?? []" :key="question">
                    <MessageCircleMore :size="12" :stroke-width="1.9" aria-hidden="true" />
                    <span>{{ question }}</span>
                  </li>
                </ul>
              </div>
            </template>
          </div>
        </div>

        <!-- 消息列表 -->
        <div
          ref="messagesEl"
          class="talk-messages scroll-soft"
          role="log"
          aria-live="polite"
          aria-label="对话记录"
          :aria-busy="sending ? 'true' : 'false'"
        >
          <div v-if="messages.length === 0" class="talk-empty">
            <span class="talk-empty__icon" aria-hidden="true">
              <Mic :size="21" :stroke-width="1.8" />
            </span>
            <p class="talk-empty__title font-editorial">
              {{ isMock ? '准备好开始模拟了吗？' : '准备好开口了吗？' }}
            </p>
            <p class="talk-empty__desc">
              {{
                isMock
                  ? '选好 Part 与题目，点击麦克风或按空格键作答；也可以先输入英文回答。'
                  : '按空格键或点击麦克风，用英语说说今天的事；不想开口时，直接输入英文也可以。'
              }}
            </p>
            <div v-if="!isMock" class="talk-starters">
              <button
                v-for="starter in STARTERS"
                :key="starter"
                type="button"
                class="talk-starter"
                @click="useStarter(starter)"
              >
                {{ starter }}
              </button>
            </div>
          </div>

          <template v-else>
            <article
              v-for="message in messages"
              :key="message.id"
              class="talk-msg"
              :class="[`talk-msg--${message.role}`, { 'is-failed': message.failed }]"
              :aria-label="message.role === 'user' ? '你的发言' : 'AI 回复'"
            >
              <span v-if="message.role === 'assistant'" class="talk-msg__avatar" aria-hidden="true">
                <Sparkles :size="13" :stroke-width="2" />
              </span>
              <div class="talk-msg__body">
                <div class="talk-msg__bubble">
                  <template v-if="message.role === 'assistant'">
                    <p v-if="message.streaming && !message.text" class="talk-thinking">
                      <span class="talk-thinking__dots" aria-hidden="true">
                        <i></i><i></i><i></i>
                      </span>
                      正在思考…
                    </p>
                    <template v-else>
                      <p
                        class="talk-msg__text"
                        :class="{ 'talk-msg__text--streaming': message.streaming }"
                      >
                        {{ message.text }}
                      </p>
                      <span v-if="message.streaming" class="talk-caret" aria-hidden="true"></span>
                    </template>
                  </template>
                  <template v-else>
                    <p class="talk-msg__text">{{ message.text }}</p>
                    <div v-if="message.metrics" class="talk-metrics">
                      <span class="talk-metric">
                        <Gauge :size="11" :stroke-width="2" aria-hidden="true" />
                        {{ message.metrics.wpm }} WPM
                      </span>
                      <span class="talk-metric">
                        <Timer :size="11" :stroke-width="2" aria-hidden="true" />
                        停顿 {{ message.metrics.maxPauseSec }}s
                      </span>
                      <span class="talk-metric">
                        <MessageCircleMore :size="11" :stroke-width="2" aria-hidden="true" />
                        口头禅 {{ message.metrics.fillerCount }}
                      </span>
                    </div>
                    <p v-if="message.failed" class="talk-msg__failed">
                      <CircleAlert :size="11" :stroke-width="2" aria-hidden="true" />
                      未发送成功，可点击「发送」重试
                    </p>
                  </template>
                </div>
                <div
                  v-if="message.role === 'assistant' && !message.streaming && message.text"
                  class="talk-msg__actions"
                >
                  <button
                    v-if="hasReplay(message)"
                    type="button"
                    class="talk-msg__action talk-replay-btn"
                    aria-label="重播 AI 语音"
                    @click="replayMessage(message)"
                  >
                    <Volume2 :size="12" :stroke-width="2" aria-hidden="true" />
                    重播
                  </button>
                  <button
                    type="button"
                    class="talk-msg__action talk-collect-btn"
                    :class="{ 'is-collected': message.collected }"
                    :disabled="message.collected || collectingId === message.id"
                    @click="collectExpression(message)"
                  >
                    <component
                      :is="message.collected ? BookmarkCheck : Bookmark"
                      :size="12"
                      :stroke-width="2"
                      aria-hidden="true"
                    />
                    {{ message.collected ? '已收藏' : '收藏表达' }}
                  </button>
                </div>
              </div>
            </article>
          </template>
        </div>

        <!-- 错误提示（发送 / 录音 / 模型） -->
        <div v-if="talkError" class="talk-error inline-alert inline-alert--error" role="alert">
          <div class="talk-error__body">
            <CircleAlert :size="14" :stroke-width="2" aria-hidden="true" />
            <span class="talk-error__text">{{ talkError.message }}</span>
          </div>
          <button
            v-if="talkError.action"
            type="button"
            class="talk-error__cta"
            @click="handleErrorAction"
          >
            {{ errorActionLabel }}
          </button>
        </div>

        <!-- 模拟考本地小结（不调用 AI 点评） -->
        <section v-if="isMock && ended" class="talk-summary" aria-label="模拟考本地小结">
          <div class="talk-summary__head">
            <div>
              <p class="talk-summary__eyebrow">总结</p>
              <h3 class="talk-summary__title font-editorial">模拟考 · 本地小结</h3>
            </div>
            <button
              type="button"
              class="btn btn-primary btn-sm talk-summary__restart"
              @click="newSession"
            >
              再练一轮
            </button>
          </div>
          <p class="talk-summary__hint">
            仅根据本轮录音的本地指标生成，不调用 AI 点评；aiReviewJson 保持为空。
          </p>
          <dl class="talk-summary__stats">
            <div>
              <dt>作答轮数</dt>
              <dd>{{ summary.userTurns }}<small>轮</small></dd>
            </div>
            <div>
              <dt>平均语速</dt>
              <dd>{{ summary.avgWpm ?? '—' }}<small v-if="summary.avgWpm !== null">WPM</small></dd>
            </div>
            <div>
              <dt>最长停顿</dt>
              <dd>
                {{ summary.maxPauseSec ?? '—' }}
                <small v-if="summary.maxPauseSec !== null">秒</small>
              </dd>
            </div>
            <div>
              <dt>口头禅</dt>
              <dd>
                {{ summary.hasMetrics ? summary.fillerTotal : '—'
                }}<small v-if="summary.hasMetrics">次</small>
              </dd>
            </div>
          </dl>
          <div class="talk-summary__tips">
            <p class="talk-summary__tips-label">
              <Lightbulb :size="13" :stroke-width="2" aria-hidden="true" />
              下一步小建议
            </p>
            <ul>
              <li v-for="tip in summary.tips" :key="tip">{{ tip }}</li>
            </ul>
          </div>
        </section>

        <!-- 输入区 -->
        <form class="talk-composer" @submit.prevent="onSubmit">
          <template v-if="locked">
            <p class="talk-composer__done">
              <CircleCheck :size="15" :stroke-width="2" aria-hidden="true" />
              模拟已结束。点击「重新开始」或上方「再练一轮」再来一轮。
            </p>
          </template>
          <template v-else>
            <div
              v-if="recording || transcribing || startingRecording"
              class="talk-rec-status"
              :class="{ 'is-transcribing': transcribing || startingRecording }"
              role="status"
              aria-live="polite"
            >
              <template v-if="recording">
                <span class="talk-rec-dot" aria-hidden="true"></span>
                <span class="talk-rec-label">录音中 {{ formatElapsed(elapsedSec) }}</span>
                <span class="talk-rec-wave" aria-hidden="true">
                  <i></i><i></i><i></i><i></i><i></i>
                </span>
                <span class="talk-rec-hint">再按一次空格或点击停止</span>
              </template>
              <template v-else-if="transcribing">
                <LoaderCircle class="is-spinning" :size="14" :stroke-width="2" aria-hidden="true" />
                <span>正在识别语音…</span>
              </template>
              <template v-else>
                <LoaderCircle class="is-spinning" :size="14" :stroke-width="2" aria-hidden="true" />
                <span>正在打开麦克风…</span>
              </template>
            </div>

            <label class="talk-input-wrap">
              <span class="sr-only">输入英文发言</span>
              <textarea
                ref="textareaRef"
                v-model="draft"
                class="talk-input field-input scroll-soft"
                rows="2"
                aria-label="输入英文发言"
                placeholder="输入英文发言，或按空格录音…"
                @keydown="onTextareaKeydown"
              ></textarea>
            </label>

            <div class="talk-composer__bar">
              <div class="talk-composer__tools">
                <button
                  type="button"
                  class="talk-record-btn"
                  :class="{ 'is-recording': recording }"
                  :disabled="!canToggleRecord"
                  :aria-label="recording ? '停止录音' : '开始录音'"
                  :aria-pressed="recording"
                  :title="recordButtonTitle"
                  @click="toggleRecording"
                >
                  <LoaderCircle
                    v-if="startingRecording"
                    class="is-spinning"
                    :size="19"
                    :stroke-width="2"
                    aria-hidden="true"
                  />
                  <Square v-else-if="recording" :size="16" fill="currentColor" aria-hidden="true" />
                  <Mic v-else :size="19" :stroke-width="2" aria-hidden="true" />
                </button>
                <div class="talk-composer__meta">
                  <p class="talk-record-hint" :class="{ 'is-warn': !hasAsr && !modelsLoading }">
                    <template v-if="modelsLoading">正在检查本地语音模型…</template>
                    <template v-else-if="!hasAsr">
                      未安装离线语音识别模型，录音已停用；文字输入仍可使用。
                    </template>
                    <template v-else-if="recording">录音中，再按一次空格停止。</template>
                    <template v-else-if="transcribing">正在把语音转成文字…</template>
                    <template v-else>
                      <span class="talk-kbd">空格</span> 开始 / 停止录音 ·
                      <span class="talk-kbd">Enter</span> 发送
                    </template>
                  </p>
                  <button
                    v-if="!modelsLoading && !hasAsr"
                    type="button"
                    class="talk-record-link"
                    @click="emit('go-models')"
                  >
                    去模型设置
                  </button>
                </div>
              </div>
              <button
                type="button"
                class="btn btn-primary btn-sm talk-send-btn"
                :disabled="!canSend"
                @click="onSubmit"
              >
                <LoaderCircle
                  v-if="sending"
                  class="is-spinning"
                  :size="14"
                  :stroke-width="2"
                  aria-hidden="true"
                />
                <Send v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
                <span>{{ sending ? '发送中…' : '发送' }}</span>
              </button>
            </div>
          </template>
        </form>
      </article>

      <!-- 最近对话（按当前模式过滤；点击加载、可删除） -->
      <aside class="talk-history paper-card" aria-label="最近对话">
        <header class="talk-history__head">
          <div>
            <p class="talk-history__eyebrow">历史记录</p>
            <h3 class="talk-history__title font-editorial">
              <History :size="14" :stroke-width="1.9" aria-hidden="true" />
              最近对话
            </h3>
          </div>
          <button
            type="button"
            class="talk-history__refresh"
            aria-label="刷新历史对话"
            title="刷新历史"
            :disabled="historyLoading"
            @click="refreshHistory"
          >
            <RefreshCw
              :size="14"
              :stroke-width="1.9"
              :class="{ 'is-spinning': historyLoading }"
              aria-hidden="true"
            />
          </button>
        </header>

        <p v-if="historyError" class="talk-history__note">{{ historyError }}</p>
        <p v-else-if="historyLoading && recentSessions.length === 0" class="talk-history__note">
          正在读取历史对话…
        </p>
        <p v-else-if="visibleSessions.length === 0" class="talk-history__note">
          还没有{{ isMock ? '模拟考' : '自由对话' }}记录，开始第一轮练习吧。
        </p>
        <ul v-else class="talk-history__list">
          <li
            v-for="session in visibleSessions"
            :key="session.id"
            class="talk-history__item"
            :class="{ 'is-current': session.id === sessionId }"
          >
            <button
              type="button"
              class="talk-history__open"
              :disabled="sending || transcribing || startingRecording || loadingSessionId !== null"
              @click="loadSession(session)"
            >
              <span class="talk-history__mode">{{ sessionModeLabel(String(session.mode)) }}</span>
              <span class="talk-history__name">{{ sessionTitle(session) }}</span>
              <span class="talk-history__meta">
                <span>{{ formatSessionTime(session.createdAt) }}</span>
                <span v-if="typeof session.turnCount === 'number'">{{ session.turnCount }} 轮</span>
                <span v-if="session.avgWpm != null"
                  >{{ Math.round(Number(session.avgWpm)) }} WPM</span
                >
                <LoaderCircle
                  v-if="loadingSessionId === session.id"
                  class="is-spinning"
                  :size="11"
                  :stroke-width="2"
                  aria-hidden="true"
                />
              </span>
            </button>
            <button
              type="button"
              class="talk-history__delete"
              :aria-label="`删除历史对话：${sessionTitle(session)}`"
              :disabled="deletingId === session.id"
              @click="askDelete(session.id)"
            >
              <Trash2 :size="14" :stroke-width="1.9" aria-hidden="true" />
            </button>
            <div
              v-if="confirmDeleteId === session.id"
              class="talk-history__confirm"
              role="group"
              aria-label="确认删除对话"
            >
              <span>删除这通对话？</span>
              <button
                type="button"
                class="talk-history__confirm-yes"
                :disabled="deletingId === session.id"
                @click="removeSession(session)"
              >
                确认删除
              </button>
              <button type="button" class="talk-history__confirm-no" @click="cancelDelete">
                取消
              </button>
            </div>
          </li>
        </ul>
      </aside>
    </div>
  </div>
</template>

<style scoped>
.talk-view {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.talk-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  align-items: start;
  min-width: 0;
}

.talk-main {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  padding: 12px 12px;
  overflow: hidden;
}

/* header */

.talk-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 9px;
}

.talk-head__title {
  display: flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
}

.talk-head__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 34px;
  height: 34px;
  border-radius: 11px;
  background: var(--hero-bg);
  color: var(--accent);
}

.talk-head__eyebrow {
  color: var(--accent);
  font-size: 8.5px;
  font-weight: 700;
  letter-spacing: 0.16em;
  line-height: 1.4;
}

.talk-head__heading {
  margin-top: 1px;
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 600;
  line-height: 1.25;
}

.talk-new-btn {
  flex: none;
  min-height: 36px;
}

/* model status */

.talk-status {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.talk-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 25px;
  padding: 3px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.3;
  white-space: nowrap;
}

.talk-chip b {
  font-weight: 800;
}

.talk-chip.is-ok {
  border-color: var(--accent-border);
  background: var(--bg-subtle);
  color: var(--accent);
}

.talk-chip.is-warn {
  border-color: rgba(173, 120, 32, 0.24);
  background: var(--bg-subtle);
  color: #8a5a1a;
}

.talk-chip__dot {
  flex: none;
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: currentColor;
}

.talk-chip--role {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.talk-status__link {
  padding: 2px 3px;
  border: 0;
  background: transparent;
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.talk-status__link:hover {
  color: #a5432e;
}

.talk-status__refresh {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 28px;
  margin-left: auto;
  padding: 3px 8px;
  border: 1px solid transparent;
  border-radius: 999px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 600;
}

.talk-status__refresh:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.talk-status__refresh:disabled {
  opacity: 0.55;
}

.talk-banner {
  flex-wrap: wrap;
  align-items: center;
  gap: 7px 10px;
  padding: 8px 10px;
}

.talk-banner__cta {
  flex: none;
  min-height: 30px;
  padding: 4px 10px;
  border: 1px solid rgba(173, 120, 32, 0.3);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
  white-space: nowrap;
}

.talk-banner__cta:hover {
  background: #fff8e8;
}

/* settings */

.talk-settings {
  display: flex;
  flex-direction: column;
  gap: 7px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 15px;
  background: var(--bg-sidebar);
}

.talk-setting {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.talk-setting--role {
  flex-direction: row;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 8px;
}

.talk-setting__label {
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 700;
  letter-spacing: 0.05em;
  white-space: nowrap;
}

.talk-setting__label em {
  margin-left: 2px;
  color: var(--text-muted);
  font-style: normal;
  font-weight: 500;
}

.talk-setting__hint {
  color: var(--text-muted);
  font-size: 10px;
  line-height: 1.5;
}

.talk-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  min-width: 0;
}

.talk-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  min-height: 30px;
  padding: 4px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.25;
  text-align: left;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.talk-pill:hover:not(:disabled):not(.is-active) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.talk-pill.is-active {
  border-color: transparent;
  background: var(--hero-bg);
  color: #ffffff;
}

.talk-pill:disabled {
  opacity: 0.55;
}

.talk-pill__sub {
  display: none;
  color: var(--text-muted);
  font-size: 9.5px;
  font-weight: 500;
}

.talk-pill.is-active .talk-pill__sub {
  color: rgba(247, 242, 232, 0.62);
}

.talk-pill--sm {
  min-height: 26px;
  padding: 3px 9px;
  border-radius: 999px;
  font-size: 10.5px;
}

.talk-pill--part {
  flex: 1 1 96px;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  min-height: 42px;
  padding: 5px 10px;
}

.talk-pill--part .talk-pill__title {
  font-size: 12px;
  font-weight: 700;
}

.talk-pill--part .talk-pill__sub {
  display: block;
}

.talk-topic-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 6px;
  min-width: 0;
}

.talk-topic-input {
  flex: 1 1 190px;
  min-width: 0;
  min-height: 32px;
  padding: 5px 10px;
  border-radius: 10px;
  font-size: 11.5px;
  background: var(--bg-surface);
}

.talk-part-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 7px;
}

.talk-part-row .talk-chips {
  flex: 1 1 250px;
}

.talk-end-btn {
  flex: none;
  min-height: 36px;
}

.talk-prompt-card {
  position: relative;
  min-width: 0;
  padding: 10px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.talk-cue-card {
  border-color: rgba(181, 86, 63, 0.18);
  background: var(--bg-surface);
}

.talk-prompt-card__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.talk-prompt-card__eyebrow {
  color: var(--accent);
  font-size: 8.5px;
  font-weight: 800;
  letter-spacing: 0.14em;
  line-height: 1.4;
}

.talk-prompt-card__title {
  margin-top: 2px;
  color: var(--text-primary);
  font-size: 17px;
  font-weight: 600;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.talk-prompt-nav {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 2px;
}

.talk-prompt-nav__btn {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  transition:
    background-color 0.18s ease,
    color 0.18s ease;
}

.talk-prompt-nav__btn:hover:not(:disabled) {
  background: var(--bg-surface);
  color: var(--text-primary);
}

.talk-prompt-nav__btn:disabled {
  opacity: 0.36;
}

.talk-prompt-nav__count {
  min-width: 38px;
  text-align: center;
  color: var(--text-muted);
  font-size: 9.5px;
  font-weight: 700;
}

.talk-prompt-card__lead {
  margin-top: 7px;
  color: var(--text-primary);
  font-size: 12px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.talk-cue-card__lead {
  color: var(--text-primary);
  font-family: var(--font-editorial);
  font-size: 15px;
  font-weight: 500;
  line-height: 1.45;
}

.talk-cue-card__sub {
  margin-top: 7px;
  color: var(--accent);
  font-size: 9.5px;
  font-weight: 800;
  letter-spacing: 0.08em;
}

.talk-cue-card__points {
  display: flex;
  flex-direction: column;
  gap: 3px;
  margin-top: 4px;
  padding-left: 17px;
  list-style: disc;
  color: var(--text-primary);
  font-size: 11.5px;
  line-height: 1.6;
}

.talk-cue-card__points li::marker {
  color: var(--accent);
}

.talk-cue-card__meta {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin-top: 9px;
  padding: 4px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 700;
  line-height: 1.4;
}

.talk-question-bank {
  margin-top: 8px;
}

.talk-question-bank__label {
  color: var(--text-muted);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.08em;
}

.talk-question-bank__list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 4px;
}

.talk-question-bank__list li {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  color: var(--text-primary);
  font-size: 11.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.talk-question-bank__list svg {
  flex: none;
  margin-top: 3px;
  color: var(--text-secondary);
}

/* messages */

.talk-messages {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 150px;
  max-height: min(44vh, 420px);
  padding: 8px 2px 4px;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: thin;
  scrollbar-color: var(--border-subtle) transparent;
}

.talk-empty {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 132px;
  padding: 6px 8px;
  text-align: center;
}

.talk-empty__icon {
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  margin-bottom: 1px;
  border-radius: 13px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.talk-empty__title {
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 600;
  line-height: 1.3;
}

.talk-empty__desc {
  max-width: 34em;
  color: var(--text-secondary);
  font-size: 11px;
  line-height: 1.6;
}

.talk-starters {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 5px;
  margin-top: 4px;
}

.talk-starter {
  max-width: 100%;
  padding: 5px 10px;
  border: 1px dashed var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 10.5px;
  line-height: 1.45;
  overflow-wrap: anywhere;
  transition:
    border-color 0.18s ease,
    background-color 0.18s ease,
    color 0.18s ease;
}

.talk-starter:hover {
  border-style: solid;
  border-color: var(--accent-border);
  background: var(--bg-surface);
  color: var(--text-primary);
}

.talk-msg {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  min-width: 0;
  max-width: 100%;
}

.talk-msg--user {
  justify-content: flex-end;
}

.talk-msg__avatar {
  display: grid;
  flex: none;
  place-items: center;
  width: 25px;
  height: 25px;
  border-radius: 9px;
  background: var(--hero-bg);
  color: var(--accent);
}

.talk-msg__body {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  max-width: 88%;
}

.talk-msg--user .talk-msg__body {
  align-items: flex-end;
  max-width: 86%;
}

.talk-msg__bubble {
  max-width: 100%;
  padding: 8px 11px;
  border-radius: 16px;
  font-size: 13px;
  line-height: 1.68;
  overflow-wrap: anywhere;
  word-break: break-word;
}

.talk-msg--assistant .talk-msg__bubble {
  border: 1px solid var(--border-subtle);
  border-top-left-radius: 6px;
  background: var(--bg-sidebar);
  color: var(--text-primary);
}

.talk-msg--user .talk-msg__bubble {
  border-top-right-radius: 6px;
  background: var(--hero-bg);
  color: #ffffff;
}

.talk-msg--user.is-failed .talk-msg__bubble {
  opacity: 0.88;
}

.talk-msg__text {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.talk-msg__text--streaming {
  display: inline;
}

.talk-metrics {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 6px;
}

.talk-metric {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 2px 6px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.1);
  color: var(--hero-fg);
  font-size: 9px;
  font-weight: 600;
  line-height: 1.4;
  white-space: nowrap;
}

.talk-msg__failed {
  display: flex;
  align-items: center;
  gap: 4px;
  margin-top: 5px;
  color: #ffc3b4;
  font-size: 9.5px;
  line-height: 1.5;
}

.talk-msg__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 2px;
}

.talk-msg__action {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 27px;
  padding: 3px 7px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 9.5px;
  font-weight: 600;
  line-height: 1.2;
  transition:
    background-color 0.18s ease,
    color 0.18s ease;
}

.talk-msg__action:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.talk-msg__action:disabled {
  opacity: 0.62;
}

.talk-collect-btn {
  color: var(--accent);
}

.talk-collect-btn:hover:not(:disabled) {
  background: var(--accent-soft);
  color: #a5432e;
}

.talk-msg__action.is-collected {
  color: var(--accent);
  opacity: 1;
}

.talk-thinking {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.6;
}

.talk-thinking__dots {
  display: inline-flex;
  gap: 3px;
}

.talk-thinking__dots i {
  width: 4px;
  height: 4px;
  border-radius: 999px;
  background: var(--accent);
  opacity: 0.75;
}

.talk-caret {
  display: inline-block;
  width: 2px;
  height: 12px;
  margin-left: 2px;
  border-radius: 2px;
  background: var(--accent);
  vertical-align: -1px;
}

/* errors */

.talk-error {
  flex-wrap: wrap;
  align-items: center;
  gap: 7px 10px;
}

.talk-error__body {
  display: flex;
  flex: 1 1 180px;
  align-items: flex-start;
  gap: 7px;
  min-width: 0;
}

.talk-error__body svg {
  flex: none;
  margin-top: 2px;
}

.talk-error__text {
  overflow-wrap: anywhere;
}

.talk-error__cta {
  flex: none;
  min-height: 32px;
  padding: 5px 11px;
  border: 1px solid rgba(200, 77, 53, 0.35);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 700;
  white-space: nowrap;
}

.talk-error__cta:hover {
  background: rgba(244, 63, 94, 0.1);
}

/* mock summary */

.talk-summary {
  min-width: 0;
  padding: 12px 13px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

.talk-summary__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.talk-summary__eyebrow {
  color: var(--accent);
  font-size: 8.5px;
  font-weight: 800;
  letter-spacing: 0.16em;
  line-height: 1.4;
}

.talk-summary__title {
  margin-top: 2px;
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 600;
  line-height: 1.25;
}

.talk-summary__hint {
  margin-top: 5px;
  color: var(--text-muted);
  font-size: 10px;
  line-height: 1.6;
}

.talk-summary__stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 6px;
  margin: 10px 0 0;
}

.talk-summary__stats > div {
  min-width: 0;
  padding: 8px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.talk-summary__stats dt {
  color: var(--text-muted);
  font-size: 9px;
  font-weight: 600;
  line-height: 1.4;
  white-space: nowrap;
}

.talk-summary__stats dd {
  margin: 2px 0 0;
  color: var(--text-primary);
  font-family: var(--font-editorial);
  font-size: 21px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  line-height: 1.15;
  white-space: nowrap;
}

.talk-summary__stats dd small {
  margin-left: 2px;
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 8.5px;
  font-weight: 600;
}

.talk-summary__tips {
  margin-top: 10px;
  padding-top: 9px;
  border-top: 1px dashed var(--border-subtle);
}

.talk-summary__tips-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 700;
}

.talk-summary__tips-label svg {
  color: #b59a5c;
}

.talk-summary__tips ul {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 5px;
  padding-left: 15px;
  list-style: disc;
}

.talk-summary__tips li {
  color: var(--text-secondary);
  font-size: 11px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.talk-summary__tips li::marker {
  color: var(--accent);
}

/* composer */

.talk-composer {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding-top: 9px;
  border-top: 1px solid var(--border-subtle);
}

.talk-input-wrap {
  display: block;
  min-width: 0;
}

.talk-input {
  display: block;
  width: 100%;
  min-height: 56px;
  max-height: 140px;
  padding: 8px 11px;
  border-radius: 15px;
  background: var(--bg-sidebar);
  font-size: 14px;
  line-height: 1.55;
  resize: vertical;
}

.talk-composer__bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.talk-composer__tools {
  display: flex;
  flex: 1 1 200px;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.talk-record-btn {
  display: grid;
  flex: none;
  place-items: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--border-subtle);
  border-radius: 15px;
  background: var(--hero-bg);
  color: var(--accent);
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    opacity 0.14s ease;
}

.talk-record-btn:hover:not(:disabled) {
  border-color: var(--accent);
}

.talk-record-btn:active:not(:disabled) {
  opacity: 0.9;
}

.talk-record-btn:disabled {
  opacity: 0.4;
}

.talk-record-btn.is-recording {
  border-color: var(--accent);
  background: var(--accent);
  color: #ffffff;
  outline: 2px solid var(--accent-soft);
  outline-offset: 1px;
}

.talk-composer__meta {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.talk-record-hint {
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1.55;
}

.talk-record-hint.is-warn {
  color: #8a5a1a;
}

.talk-kbd {
  display: inline-block;
  padding: 0 4px;
  border: 1px solid var(--border-subtle);
  border-radius: 4px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 700;
  line-height: 1.5;
}

.talk-record-link {
  align-self: flex-start;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--accent);
  font-size: 9.5px;
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.talk-send-btn {
  flex: none;
  min-width: 86px;
  min-height: 40px;
  padding: 7px 14px;
  border-radius: 13px;
}

.talk-composer__done {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 9px 11px;
  border: 1px solid var(--accent-border);
  border-radius: 13px;
  background: var(--bg-subtle);
  color: var(--accent);
  font-size: 11.5px;
  line-height: 1.6;
}

.talk-rec-status {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  border: 1px solid var(--accent-border);
  border-radius: 12px;
  background: rgba(244, 63, 94, 0.1);
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.5;
}

.talk-rec-status.is-transcribing {
  border-color: var(--border-subtle);
  background: var(--bg-sidebar);
  color: var(--text-secondary);
}

.talk-rec-dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--accent);
}

.talk-rec-label {
  font-variant-numeric: tabular-nums;
}

.talk-rec-wave {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  height: 14px;
}

.talk-rec-wave i {
  width: 2px;
  height: 6px;
  border-radius: 2px;
  background: currentColor;
  opacity: 0.85;
}

.talk-rec-wave i:nth-child(2) {
  height: 10px;
}

.talk-rec-wave i:nth-child(3) {
  height: 13px;
}

.talk-rec-wave i:nth-child(4) {
  height: 9px;
}

.talk-rec-wave i:nth-child(5) {
  height: 5px;
}

.talk-rec-hint {
  color: rgba(168, 61, 43, 0.7);
  font-size: 9.5px;
  font-weight: 500;
}

.is-spinning {
  animation: talk-spin 0.9s linear infinite;
}

@keyframes talk-spin {
  to {
    transform: rotate(360deg);
  }
}

/* history aside */

.talk-history {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 12px 11px;
}

.talk-history__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.talk-history__eyebrow {
  color: var(--accent);
  font-size: 8px;
  font-weight: 800;
  letter-spacing: 0.16em;
  line-height: 1.4;
}

.talk-history__title {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: 1px;
  color: var(--text-primary);
  font-size: 17px;
  font-weight: 600;
  line-height: 1.25;
}

.talk-history__title svg {
  color: #b59a5c;
}

.talk-history__refresh {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
}

.talk-history__refresh:hover:not(:disabled) {
  background: var(--bg-surface);
  color: var(--text-primary);
}

.talk-history__refresh:disabled {
  opacity: 0.55;
}

.talk-history__note {
  padding: 6px 2px;
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1.65;
}

.talk-history__list {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.talk-history__item {
  position: relative;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px;
  border-radius: 12px;
}

.talk-history__item.is-current {
  background: var(--bg-subtle);
}

.talk-history__open {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 7px 6px;
  border: 0;
  border-radius: 10px;
  background: transparent;
  text-align: left;
  transition: background-color 0.18s ease;
}

.talk-history__open:hover:not(:disabled) {
  background: var(--bg-subtle);
}

.talk-history__open:disabled {
  opacity: 0.6;
}

.talk-history__mode {
  color: var(--accent);
  font-size: 8px;
  font-weight: 800;
  letter-spacing: 0.06em;
  line-height: 1.4;
}

.talk-history__name {
  display: -webkit-box;
  overflow: hidden;
  color: var(--text-primary);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.45;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}

.talk-history__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.4;
}

.talk-history__delete {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--text-muted);
  transition:
    background-color 0.18s ease,
    color 0.18s ease;
}

.talk-history__delete:hover:not(:disabled) {
  background: var(--accent-soft);
  color: var(--accent);
}

.talk-history__confirm {
  display: flex;
  flex: 1 1 100%;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 7px;
  margin: 0 4px 5px;
  padding: 6px 7px;
  border: 1px solid rgba(200, 77, 53, 0.16);
  border-radius: 10px;
  background: rgba(244, 63, 94, 0.1);
  color: var(--accent);
  font-size: 9.5px;
  line-height: 1.5;
}

.talk-history__confirm-yes {
  padding: 2px 7px;
  border: 0;
  border-radius: 6px;
  background: var(--accent);
  color: #ffffff;
  font-size: 9.5px;
  font-weight: 700;
}

.talk-history__confirm-yes:disabled {
  opacity: 0.6;
}

.talk-history__confirm-no {
  padding: 2px 7px;
  border: 1px solid rgba(200, 77, 53, 0.25);
  border-radius: 6px;
  background: var(--bg-surface);
  color: var(--accent);
  font-size: 9.5px;
  font-weight: 600;
}

/* responsive */

@media (min-width: 700px) {
  .talk-main {
    padding: 14px 16px 12px;
    gap: 10px;
  }
  .talk-head__heading {
    font-size: 20px;
  }
  .talk-pill__sub {
    display: inline;
  }
  .talk-pill--part .talk-pill__sub {
    display: block;
  }
  .talk-messages {
    padding: 10px 4px 5px;
  }
}

@media (min-width: 1180px) {
  .talk-layout {
    grid-template-columns: minmax(0, 1fr) 248px;
    gap: 14px;
  }
  .talk-main {
    padding: 14px 18px 12px;
  }
}

@media (max-width: 520px) {
  .talk-summary__stats {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .talk-head__heading {
    font-size: 18px;
  }
  .talk-msg__avatar {
    display: none;
  }
  .talk-msg__body {
    max-width: 92%;
  }
  .talk-msg--user .talk-msg__body {
    max-width: 92%;
  }
  .talk-messages {
    max-height: 50vh;
    padding-right: 0;
    padding-left: 0;
  }
  .talk-send-btn {
    flex: 1 1 auto;
  }
  .talk-status__refresh {
    margin-left: 0;
  }
}

@media (max-width: 380px) {
  .talk-main {
    padding: 12px 10px;
  }
  .talk-pill--part {
    flex-basis: 100%;
  }
}

@media (prefers-reduced-motion: reduce) {
  .talk-pill:hover:not(:disabled):not(.is-active),
  .talk-record-btn:hover:not(:disabled) {
    transform: none;
  }
  .is-spinning,
  .talk-thinking__dots i,
  .talk-caret,
  .talk-rec-dot,
  .talk-rec-wave i {
    animation: none;
  }
}
</style>
