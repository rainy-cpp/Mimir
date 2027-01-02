/**
 * 口语与发音训练模块数据契约（Speaking Lab）。
 * 与后端 IPC（transcribe_audio_offline / send_free_talk_stream / evaluate_pronunciation_offline /
 * list_local_models 等）以及 speaking://sentence_ready 流式事件保持一致。
 */

export type SpeakingMode = 'free_talk' | 'ielts_part1' | 'ielts_part2' | 'ielts_part3'

export type RolePreset = 'friend' | 'examiner' | 'grammar_partner'

/** 一轮语音发言的本地声学指标（由离线 ASR 统计）。 */
export interface SpeechMetrics {
  durationSec: number
  wordCount: number
  wpm: number
  maxPauseSec: number
  fillerCount: number
}

/** 离线语音识别结果：转写文本 + 语音指标。 */
export interface AsrResult {
  transcript: string
  metrics: SpeechMetrics
}

export type PhonemeStatus = 'match' | 'substitution' | 'deletion' | 'insertion'

/** 单个音素的期望 / 实际对比。 */
export interface PhonemeDiffToken {
  expected: string
  actual: string
  status: PhonemeStatus
  hint?: string
}

/** 离线发音评估报告（音素对齐 + 音高曲线）。 */
export interface PronunciationReport {
  targetText: string
  score: number
  tokens: PhonemeDiffToken[]
  errorTags: string[]
  userPitchCurve: number[]
  refPitchCurve?: number[]
  recognizedText?: string
  expectedIpa?: string
  actualIpa?: string
}

/** 本地语音模型状态（ASR / 发音评估 / 声学模型等）。 */
export interface LocalModelStatus {
  id: string
  category: string
  displayName: string
  isInstalled: boolean
  isLoadedInMemory: boolean
  sizeMb: number
  description?: string
  missingFiles?: string[]
  installedAt?: number | null
  error?: string | null
}

/** 口语会话摘要。 */
export interface SpeakingSession {
  id: string
  mode: SpeakingMode | string
  rolePreset: RolePreset | string
  topic?: string | null
  avgWpm?: number | null
  aiReviewJson?: string | null
  createdAt: number
  turnCount?: number
}

/** 单条对话记录（用户或 AI）。 */
export interface SpeakingTurn {
  id: string
  sessionId: string
  speaker: 'user' | 'assistant' | string
  transcript: string
  audioPath?: string | null
  metrics?: SpeechMetrics | null
  createdAt: number
}

export interface SpeakingSessionDetail {
  session: SpeakingSession
  turns: SpeakingTurn[]
}

/** 流式回复中已合成语音的一句（speaking://sentence_ready 事件载荷）。 */
export interface SpeakingSentencePayload {
  sessionId: string
  seq: number
  text: string
  audioLocalPath: string
}

/** send_free_talk_stream 的返回值：完整回复 + 已合成句子。 */
export interface SpeakingStreamReply {
  sessionId: string
  assistantText: string
  sentences: SpeakingSentencePayload[]
}

/** 模型下载 / 导入进度（speaking://model_download_progress 事件载荷）。 */
export interface SpeakingModelProgress {
  modelId: string
  phase: string
  progress: number
  message: string
}
