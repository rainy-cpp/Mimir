/** 单词本与双模式背词（Vocab）IPC 封装。 */

import { call } from './client'

// ---------------------------------------------------------------------------
// 既有生词本类型与命令
// ---------------------------------------------------------------------------

/** 与后端 `VocabWord`（serde camelCase）一致；tags 由 tags_json 反序列化而来。 */
export interface VocabWord {
  id: string
  word: string
  phonetic: string
  meaningSnapshot: string
  contextSentence: string | null
  sourceModule: string
  sourceRefId: string | null
  tags: string[]
  createdAt: number
  updatedAt: number
}

/** 与后端 `SaveVocabInput`（serde camelCase）一致。 */
export interface SaveVocabInput {
  word: string
  phonetic?: string
  meaningSnapshot?: string
  contextSentence?: string | null
  sourceModule?: string | null
  sourceRefId?: string | null
  tags?: string[]
  /** 默认 true：同时推入 FSRS 复习队列。 */
  enqueueFsrs?: boolean
}

/** 与后端 `SaveVocabResult`（serde camelCase）一致。 */
export interface SaveVocabResult {
  vocabId: string
  fsrsCardId: string | null
}

export interface ListVocabOptions {
  query?: string
  sourceModule?: string
  limit?: number
}

type VocabChangeListener = () => void

const changeListeners = new Set<VocabChangeListener>()

/**
 * 订阅单词本变更（收藏 / 删除成功后触发），返回取消订阅函数。
 */
export function subscribeVocabChanges(listener: VocabChangeListener): () => void {
  changeListeners.add(listener)
  return () => {
    changeListeners.delete(listener)
  }
}

function notifyVocabChanged(): void {
  for (const listener of changeListeners) {
    try {
      listener()
    } catch {
      /* 单个订阅者异常不影响其他订阅者与主调用 */
    }
  }
}

export async function saveVocabWord(input: SaveVocabInput): Promise<SaveVocabResult> {
  const result = await call<SaveVocabResult>('save_vocab_word_cmd', { input })
  notifyVocabChanged()
  return result
}

export function listVocabWords(options: ListVocabOptions = {}): Promise<VocabWord[]> {
  const args: Record<string, unknown> = {}
  if (options.query) args.query = options.query
  if (options.sourceModule) args.sourceModule = options.sourceModule
  if (options.limit !== undefined) args.limit = options.limit
  return call<VocabWord[]>('list_vocab_words_cmd', args)
}

export async function deleteVocabWord(id: string): Promise<boolean> {
  const deleted = await call<boolean>('delete_vocab_word_cmd', { id })
  if (deleted) notifyVocabChanged()
  return deleted
}

// ---------------------------------------------------------------------------
// 双模式背词（短文记忆 + Anki 听写抽查）类型与命令
// ---------------------------------------------------------------------------

export type HighlightSyntax = 'double_equals' | 'double_asterisk' | 'auto'

export type PassageSegment =
  | { kind: 'text'; content: string }
  | { kind: 'highlight'; targetKey: string; surface: string }
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'paragraph_break' }
  | { kind: 'translation_block'; summary: string; content: string }

export interface VocabPassageSummary {
  id: number
  title: string
  chapter: string
  highlightMode: string
  targetCount: number
  masteredCount: number
  lastStudiedAt: number | null
  createdAt: number
  updatedAt: number
}

export interface VocabPassageTarget {
  id: number
  passageId: number
  vocabWordId: string | null
  targetKey: string
  surface: string
  lemma: string | null
  contextSentence: string
  clozeSentence: string
  phonetic: string
  meaningSnapshot: string
  occurrenceCount: number
  sortOrder: number
  isMastered: boolean
  lastGrade: string | null
  queueTag?: 'new' | 'review_wrong' | 'review' | string
}

export interface VocabPassageDetail {
  passage: VocabPassageSummary
  segments: PassageSegment[]
  targets: VocabPassageTarget[]
}

export interface ImportPassageItemReport {
  path: string
  passageId: number
  title: string
  chapter: string
  targetCount: number
  dictMissCount: number
}

export interface ImportReport {
  importedCount: number
  totalTargets: number
  dictMissCount: number
  warnings: string[]
  passages: ImportPassageItemReport[]
}

export type DictationSource =
  | {
      kind: 'passage'
      passageId: number
      excludeMastered: boolean
      shuffle: boolean
      groupSize?: number | null
      newRatioPct?: number | null
      excludeKeys?: string[]
    }
  | {
      kind: 'fsrs_due'
      limit?: number
      chapter?: string | null
      groupSize?: number | null
      newRatioPct?: number | null
      excludeKeys?: string[]
    }

export interface DictationCard {
  cardKey: string
  targetId: number | null
  passageId: number | null
  chapter: string
  fsrsCardId: string | null
  targetKey: string
  surface: string
  lemma: string | null
  contextSentence: string
  clozeSentence: string
  phonetic: string
  meaningSnapshot: string
  isMastered: boolean
  lastGrade: string | null
  queueTag?: 'new' | 'review_wrong' | 'review' | string
}

export type DictationGrade = 'exact' | 'lemma_only' | 'minor_typo' | 'wrong'
export type CharDiffKind = 'equal' | 'missing' | 'extra' | 'replace'

export interface CharDiffCell {
  kind: CharDiffKind
  expected?: string
  actual?: string
}

export interface DictationOutcome {
  grade: DictationGrade
  suggestedRating: 1 | 2 | 3 | 4
  requeueInRound: boolean
  normalizedExpected: string
  normalizedInput: string
  editDistance: number
  charDiff: CharDiffCell[]
}

export interface SubmitDictationPayload {
  targetId?: number | null
  fsrsCardId?: string | null
  expectedSurface: string
  lemma?: string | null
  userInput: string
  hintsUsed: number
  ratingOverride?: 1 | 2 | 3 | 4 | null
  commitFsrs?: boolean
}

export interface DictationSubmitResult {
  outcome: DictationOutcome
  appliedRating: 1 | 2 | 3 | 4
  vocabWordId: string | null
  fsrsCardId: string | null
  nextDueAt: number | null
}

export function importVocabPassages(
  paths: string[],
  syntax: HighlightSyntax = 'auto',
): Promise<ImportReport> {
  return call<ImportReport>('import_vocab_passages', { paths, syntax })
}

export function importBuiltinIeltsVocabChapters(): Promise<ImportReport> {
  return call<ImportReport>('import_builtin_ielts_vocab_chapters')
}

export function listVocabPassages(chapter?: string | null): Promise<VocabPassageSummary[]> {
  const args: Record<string, unknown> = {}
  if (chapter) args.chapter = chapter
  return call<VocabPassageSummary[]>('list_vocab_passages', args)
}

export function getVocabPassageDetail(passageId: number): Promise<VocabPassageDetail> {
  return call<VocabPassageDetail>('get_vocab_passage_detail', { passageId })
}

export function togglePassageTargetMastered(targetId: number, mastered: boolean): Promise<void> {
  return call<void>('toggle_passage_target_mastered', { targetId, mastered })
}

export function deleteVocabPassage(passageId: number): Promise<boolean> {
  return call<boolean>('delete_vocab_passage', { passageId })
}

export function buildVocabDictationQueue(source: DictationSource): Promise<DictationCard[]> {
  return call<DictationCard[]>('build_vocab_dictation_queue', { source })
}

export async function submitVocabDictation(
  payload: SubmitDictationPayload,
): Promise<DictationSubmitResult> {
  const result = await call<DictationSubmitResult>('submit_vocab_dictation', { payload })
  if (payload.commitFsrs !== false) {
    notifyVocabChanged()
  }
  return result
}

export function getWordTtsAudio(
  word: string,
  accent?: string | null,
  taskId?: string | null,
): Promise<string> {
  const args: Record<string, unknown> = { word }
  if (accent) args.accent = accent
  if (taskId) args.taskId = taskId
  return call<string>('get_word_tts_audio', args)
}
