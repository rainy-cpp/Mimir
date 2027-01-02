/**
 * 口语与发音训练 IPC 封装（Speaking Lab）。
 * 统一走 src/api/client 的 call<T>，后端命令参数为 snake_case，由 Tauri 自动映射 camelCase。
 */

import { call } from './client'
import type {
  AsrResult,
  LocalModelStatus,
  PronunciationReport,
  RolePreset,
  SpeakingMode,
  SpeakingSession,
  SpeakingSessionDetail,
  SpeakingStreamReply,
  SpeechMetrics,
} from '@/types/speaking'

export interface SendFreeTalkStreamArgs {
  sessionId: string
  userText: string
  role: RolePreset
  mode?: SpeakingMode
  topic?: string
  metrics?: SpeechMetrics | null
  audioPath?: string | null
}

/** 离线识别 16k 单声道 WAV（字节数组）并统计语速 / 停顿 / 口头禅。 */
export function transcribeAudioOffline(wavBytes: number[]): Promise<AsrResult> {
  return call<AsrResult>('transcribe_audio_offline', { wavBytes })
}

/**
 * 自由对话 / 雅思模拟：发送用户发言，后端流式返回 sentence_ready 事件与完整回复。
 * 后端命令 `send_free_talk_stream` 使用扁平参数（session_id / user_text / role / mode / topic /
 * metrics / audio_path），不是单个 `args` 结构体；这里展开为顶层 camelCase 键，由 Tauri 映射。
 */
export function sendFreeTalkStream(args: SendFreeTalkStreamArgs): Promise<SpeakingStreamReply> {
  return call<SpeakingStreamReply>('send_free_talk_stream', { ...args })
}

/** 离线发音评估：目标文本 + 录音 WAV → 音素对齐与音高报告。 */
export function evaluatePronunciationOffline(
  targetText: string,
  wavBytes: number[],
): Promise<PronunciationReport> {
  return call<PronunciationReport>('evaluate_pronunciation_offline', { targetText, wavBytes })
}

/** 列出本地语音模型及安装 / 加载状态。 */
export function listLocalModels(): Promise<LocalModelStatus[]> {
  return call<LocalModelStatus[]>('list_local_models')
}

/** 从本地文件夹导入语音模型。 */
export function importLocalModel(category: string, sourceDir: string): Promise<LocalModelStatus> {
  return call<LocalModelStatus>('import_local_model', { category, sourceDir })
}

/** 释放内存中已加载的语音模型。 */
export function unloadAllModels(): Promise<void> {
  return call<void>('unload_all_models')
}

/** 下载内置语音模型（默认离线 ASR 模型 asr-whisper-tiny-en）。 */
export function downloadSpeechModel(
  modelId = 'asr-whisper-tiny-en',
  taskId?: string,
): Promise<LocalModelStatus> {
  return call<LocalModelStatus>('download_speech_model', { modelId, taskId })
}

/** 从 GitHub 或 HTTPS 链接下载模型文件（.onnx 或 .tar.bz2）并自动导入本地 models/ 目录。 */
export function downloadModelFromUrl(
  category: string,
  url: string,
  taskId?: string,
): Promise<LocalModelStatus> {
  return call<LocalModelStatus>('download_model_from_url', { category, url, taskId })
}

/** 删除已安装的本地模型目录与记录（释放磁盘空间）。 */
export function deleteLocalModel(modelId: string): Promise<null> {
  return call<null>('delete_local_model', { modelId })
}

/** 最近的口语会话（默认 20 条）。 */
export function listSpeakingSessions(limit = 20): Promise<SpeakingSession[]> {
  return call<SpeakingSession[]>('list_speaking_sessions', { limit })
}

/** 某个会话的完整对话记录。 */
export function getSpeakingSession(id: string): Promise<SpeakingSessionDetail> {
  return call<SpeakingSessionDetail>('get_speaking_session', { id })
}

/** 删除会话及其对话记录。 */
export function deleteSpeakingSession(id: string): Promise<boolean> {
  return call<boolean>('delete_speaking_session', { id })
}

/** 把口语中的好表达 / 弱点加入复习队列（默认 speaking_weakness）。 */
export function addSpeakingMistake(word: string, errorType = 'speaking_weakness'): Promise<string> {
  return call<string>('add_speaking_mistake', { word, errorType })
}
