/** FSRS 错词与双轨（单词 / 句子）复习队列 IPC 封装。 */

import { call } from './client'
import type {
  CatchupStrategy,
  DailyPlan,
  StudyPreferences,
  VelocityProfile,
} from '@/types/analytics'
import type { FsrsRating, ReviewCardDTO, ReviewItemType } from '@/types/core'

export function addMistakeToFsrs(
  word: string,
  sentenceId: string,
  errorType: string,
): Promise<string> {
  return call<string>('add_mistake_to_fsrs', { word, sentenceId, errorType })
}

export function getDueReviewCards(limit = 30): Promise<ReviewCardDTO[]> {
  return call<ReviewCardDTO[]>('get_due_review_cards', { limit })
}

/** 返回下一次到期时间戳（ms）。 */
export function submitReviewRating(cardId: string, rating: FsrsRating): Promise<number> {
  return call<number>('submit_review_rating', { cardId, rating })
}

export interface AddReviewItemParams {
  itemType: ReviewItemType
  text: string
  translation?: string
  note?: string
  contextSentenceText?: string
  sourceAudioPath?: string
}

export function addReviewItem(params: AddReviewItemParams): Promise<string> {
  return call<string>('add_review_item', {
    itemType: params.itemType,
    text: params.text,
    translation: params.translation ?? null,
    note: params.note ?? null,
    contextSentenceText: params.contextSentenceText ?? null,
    sourceAudioPath: params.sourceAudioPath ?? null,
  })
}

export interface ListReviewCardsParams {
  itemType?: ReviewItemType
  dueOnly?: boolean
  query?: string
  limit?: number
}

export function listReviewCards(params: ListReviewCardsParams = {}): Promise<ReviewCardDTO[]> {
  return call<ReviewCardDTO[]>('list_review_cards', {
    itemType: params.itemType ?? null,
    dueOnly: params.dueOnly ?? false,
    query: params.query ?? null,
    limit: params.limit ?? 100,
  })
}

export interface ListReviewCardsByScopeParams {
  /** 书本 ID；不传 / null 表示全部书本。 */
  bookId?: string | null
  /** 后端 `module_type` 过滤值（如 listening / reading / writing / speaking / sentence）；空表示全部模块。 */
  moduleType?: string | null
  /** 卡片题型（word / sentence）；不传表示全部题型。 */
  itemType?: ReviewItemType | null
  /** true 时仅返回已到期卡片（后端自动取当前时间判断，无需前端传 nowMs）。 */
  dueOnly?: boolean
  limit?: number
}

/**
 * 复习专项筛选（Mimir 2.0）：按书本 / 模块 / 题型加载卡片。
 * 对应后端 `list_review_cards_by_scope`，返回结构与旧 `ReviewCardDTO` 完全一致，
 * 可直接复用现有闪卡、评分与删除逻辑。
 */
export function listReviewCardsByScope(
  params: ListReviewCardsByScopeParams = {},
): Promise<ReviewCardDTO[]> {
  return call<ReviewCardDTO[]>('list_review_cards_by_scope', {
    bookId: params.bookId || null,
    moduleType: params.moduleType || null,
    itemType: params.itemType || null,
    dueOnly: params.dueOnly ?? false,
    limit: params.limit ?? 100,
  })
}

export function deleteReviewCard(cardId: string): Promise<boolean> {
  return call<boolean>('delete_review_card', { cardId })
}

/** 极简单词「标熟 / 跳过」：移出本轮队列并安排较长复习间隔。 */
export function markReviewCardKnown(cardId: string): Promise<number> {
  return call<number>('mark_review_card_known_cmd', { cardId })
}

export function getStudyPreferences(): Promise<StudyPreferences> {
  return call<StudyPreferences>('get_study_preferences_cmd')
}

export function saveStudyPreferences(preferences: StudyPreferences): Promise<StudyPreferences> {
  return call<StudyPreferences>('save_study_preferences_cmd', { preferences })
}

export interface GenerateDailyPlanParams {
  budgetOverrideMin?: number | null
  examDateMs?: number | null
  catchupStrategy?: CatchupStrategy | null
}

export function generateDailyStudyPlan(params: GenerateDailyPlanParams = {}): Promise<DailyPlan> {
  return call<DailyPlan>('generate_daily_study_plan_cmd', {
    budgetOverrideMin: params.budgetOverrideMin ?? null,
    examDateMs: params.examDateMs ?? null,
    catchupStrategy: params.catchupStrategy ?? null,
  })
}

/** 用户明确选择「轻装重开」时触发：将 R < 0.25 的死卡移回待学池，返回移动张数。 */
export function applyCatchupRescueOnly(): Promise<number> {
  return call<number>('apply_catchup_rescue_only_cmd')
}

export function recordStudyVelocity(
  kind: 'card_sec' | 'intensive_min' | 'reading_min',
  actualValue: number,
): Promise<VelocityProfile> {
  return call<VelocityProfile>('record_study_velocity_cmd', { kind, actualValue })
}
