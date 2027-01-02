/**
 * 核心数据契约（docs/02_DATA_CONTRACTS.md + docs/06_IMPLEMENTATION_CONTRACTS.md）。
 * 字段名与 Rust 端 serde(camelCase) 严格对齐，禁止在 UI 层随意扩展语义。
 */

export interface SentenceSegment {
  id: string
  materialId: string
  seqIndex: number
  startMs: number
  endMs: number
  content: string
}

export type TokenStatus = 'correct' | 'spelling_error' | 'grammar_form_error' | 'missing' | 'extra'

export interface DiffToken {
  expected: string
  actual: string
  status: TokenStatus
}

export interface DiffResult {
  accuracy: number
  tokens: DiffToken[]
  mistakeWords: string[]
}

export interface WordEntry {
  word: string
  phoneticUk: string
  phoneticUs: string
  translation: string
  audioLocalPath?: string
  ukAudioPath?: string
  usAudioPath?: string
  source?: 'cache' | 'youdao_api' | 'youdao_web' | 'ecdict' | string
}

export interface YoudaoConfig {
  appKey: string
  appSecret: string
}

/** 1: 忘记 2: 困难 3: 良好 4: 简单 */
export type FsrsRating = 1 | 2 | 3 | 4

export type ReviewItemType = 'word' | 'sentence'

export interface ReviewCardDTO {
  cardId: string
  word: string
  errorType: string
  itemType?: ReviewItemType
  translation?: string
  note?: string
  sentenceText?: string
  audioPath?: string
  startMs?: number
  endMs?: number
  dueAt: number
  reps?: number
  state?: number
}

export interface MaterialSummary {
  id: string
  title: string
  moduleType: 'listening' | string
  audioPath: string
  totalSentences: number
  durationMs: number
  createdAt: number
  practicedSentences: number
}

export interface SentenceProgress {
  seqIndex: number
  attempts: number
  bestAccuracy: number
  lastAccuracy: number
  lastAttemptAt: number
}

export interface LearningOverview {
  dueCount: number
  totalCards: number
  totalMaterials: number
  totalSentences: number
  practicedSentences: number
  todayDictations: number
  todayReviews: number
  streakDays: number
  averageAccuracy: number
}

/** 学习热力图：单日学习活动明细（按本地日期聚合，count 为五项活动次数之和）。 */
export interface StudyActivityDay {
  date: string
  count: number
  dictation: number
  review: number
  writing: number
  speaking: number
  pronunciation: number
  isVacation?: boolean
}

/** 学习热力图：过去 N 周（默认 53 周）的每日学习强度，startDate 为周一、endDate 为今天。 */
export interface StudyHeatmap {
  weeks: number
  startDate: string
  endDate: string
  totalActivities: number
  activeDays: number
  currentStreak: number
  longestStreak: number
  maxDayCount: number
  days: StudyActivityDay[]
}
