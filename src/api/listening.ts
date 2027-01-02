/** 材料 / 听写 / 学习总览 / 学习热力图 IPC 封装（docs/06 第 3 节）。 */

import { call } from './client'
import type {
  DiffResult,
  LearningOverview,
  MaterialSummary,
  SentenceProgress,
  SentenceSegment,
  StudyHeatmap,
} from '@/types/core'

export interface ImportMaterialInput {
  title: string
  audioPath: string
  srtPath: string
}

/** 听力材料摘要（兼容后端新增的 audioSource 字段，旧数据缺省为 undefined）。 */
export interface ListeningMaterialSummary extends MaterialSummary {
  audioSource?: string | null
}

/** 裸音频自动切句识别后的单句候选（时间戳单位毫秒）。 */
export interface RawAudioDraftSegment {
  seqIndex: number
  startMs: number
  endMs: number
  text: string
}

/** 裸音频识别草稿：前端可编辑标题与各句文本，确认后一次性入库。 */
export interface RawAudioDraft {
  draftId: string
  title: string
  sourceAudioPath: string
  durationMs: number
  segments: RawAudioDraftSegment[]
}

/** `listening://raw_audio_progress` 事件负载。 */
export interface RawAudioProgress {
  taskId: string
  currentSegment: number
  totalSegments: number
  phase: string
  message: string
}

export interface TranscribeRawAudioInput {
  taskId: string
  title: string
  audioPath: string
}

/** TTS 合成结果的真实字段（models.rs `SynthesizeResult`）。 */
export interface SynthesizeResult {
  audioLocalPath: string
  fromCache: boolean
}

/** `play_tts_transcript_sentence` 返回值。 */
export interface TtsTranscriptPlaybackResult {
  sentenceIndex: number
  speaker: string
  text: string
  pauseAfterMs: number
  audio: SynthesizeResult
  prefetchedIndices: number[]
}

/** 精听完成结果（后端 `CompleteIntensiveResult` 使用 camelCase）。 */
export interface CompleteIntensiveResult {
  completed: boolean
  fsrsCardId: string | null
}

export function listMaterials(): Promise<MaterialSummary[]> {
  return call<MaterialSummary[]>('list_materials')
}

export function getMaterialSentences(materialId: string): Promise<SentenceSegment[]> {
  return call<SentenceSegment[]>('get_material_sentences', { materialId })
}

export function getMaterialProgress(materialId: string): Promise<SentenceProgress[]> {
  return call<SentenceProgress[]>('get_material_progress', { materialId })
}

export function getLearningOverview(): Promise<LearningOverview> {
  return call<LearningOverview>('get_learning_overview')
}

/** 学习热力图：过去 N 周（默认 53 周）每天的听写 / 复习 / 写作 / 口语 / 跟读次数。 */
export function getStudyHeatmap(weeks = 53): Promise<StudyHeatmap> {
  return call<StudyHeatmap>('get_study_heatmap', { weeks })
}

export function importListeningMaterial(input: ImportMaterialInput): Promise<string> {
  return call<string>('import_listening_material', {
    title: input.title,
    audioPath: input.audioPath,
    srtPath: input.srtPath,
  })
}

export function deleteMaterial(materialId: string): Promise<null> {
  return call<null>('delete_material', { materialId })
}

/**
 * 听写批改：仅把后端返回的 DiffResult 交给 UI。
 * 传入 sentenceId 时后端会同时写入听写日志；不传则保持纯函数行为。
 */
export function evaluateDictation(
  expected: string,
  actual: string,
  sentenceId?: string,
): Promise<DiffResult> {
  const args: Record<string, unknown> = { expected, actual }
  if (sentenceId !== undefined) args.sentenceId = sentenceId
  return call<DiffResult>('evaluate_dictation', args)
}

export interface IntensiveQueueItem {
  id: string
  materialId: string
  sentenceId: string
  seqIndex: number
  startMs: number
  endMs: number
  content: string
  status: string
  createdAt: number
}

export function markListeningIntensive(
  materialId: string,
  currentTimeMs: number,
  indexNudge = 0,
): Promise<IntensiveQueueItem> {
  return call<IntensiveQueueItem>('mark_listening_intensive', {
    materialId,
    currentTimeMs,
    indexNudge,
  })
}

export function listListeningIntensiveQueue(materialId: string): Promise<IntensiveQueueItem[]> {
  return call<IntensiveQueueItem[]>('list_listening_intensive_queue', { materialId })
}

export function completeListeningIntensive(
  queueId: string,
  attempts = 1,
  revealedAnswer = false,
  autoEnqueueFsrs = true,
): Promise<CompleteIntensiveResult> {
  return call<CompleteIntensiveResult>('complete_listening_intensive', {
    queueId,
    attempts,
    revealedAnswer,
    autoEnqueueFsrs,
  })
}

export function gradeListeningMaterial(
  materialId: string,
  answers: Record<string, string[]>,
): Promise<import('@/types/books').ExamGradeResult> {
  return call<import('@/types/books').ExamGradeResult>('grade_listening_material', {
    materialId,
    answers,
  })
}

/**
 * 纯原文 TTS 材料：合成第 `sentenceIndex` 句并返回可播放的本地音频路径。
 * 后端同时会并发预合成后续两句（滑动窗口），断网自动降级离线 Piper。
 */
export function playTtsTranscriptSentence(
  materialId: string,
  sentenceIndex: number,
  speed: number,
): Promise<TtsTranscriptPlaybackResult> {
  return call<TtsTranscriptPlaybackResult>('play_tts_transcript_sentence', {
    materialId,
    sentenceIndex,
    speed,
  })
}

/**
 * 裸音频转写为可编辑草稿（.mp3 / .m4a / .wav）。
 * 进度通过 `listening://raw_audio_progress` 事件推送，可用 `cancelRawAudioTask(taskId)` 中断。
 */
export function transcribeRawAudioDraft(input: TranscribeRawAudioInput): Promise<RawAudioDraft> {
  return call<RawAudioDraft>('transcribe_raw_audio_draft', {
    taskId: input.taskId,
    title: input.title,
    audioPath: input.audioPath,
  })
}

export interface ConfirmRawAudioImportInput {
  draft: RawAudioDraft
  bookId?: string | null
  unitLabel?: string | null
}

/** 确认裸音频草稿并事务入库，返回新建材料 ID。 */
export function confirmRawAudioImport(input: ConfirmRawAudioImportInput): Promise<string> {
  return call<string>('confirm_raw_audio_import', {
    draft: input.draft,
    bookId: input.bookId ?? null,
    unitLabel: input.unitLabel ?? null,
  })
}

/** 取消长耗时任务（裸音频转写 / TTS 预合成等），统一走 `cancel_task`。 */
export function cancelRawAudioTask(taskId: string): Promise<boolean> {
  return call<boolean>('cancel_task', { taskId })
}
