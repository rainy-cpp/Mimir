/**
 * Mimir 2.0 学情诊断与 AI Copilot 压缩快照数据契约（§5.8）。
 * 字段名与 Rust 端 `mimir_core::analytics` / `features::ai_coach::service`
 * 的 serde(camelCase) 严格对齐，禁止在 UI 层随意扩展语义。
 */

/** 1. 题型短板排行项（按 question_type 聚合）。 */
export interface QuestionTypeWeakness {
  questionType: string
  total: number
  wrong: number
  accuracyPercent: number
  avgElapsedSec: number
}

/** 2. 耗时 vs 正确率象限散点（按 module + question_type 聚合）。 */
export interface SpeedAccuracyPoint {
  label: string
  module: string
  avgElapsedSec: number
  accuracyPercent: number
  sampleCount: number
}

/** 3. 高频重复划词「顽固榜」条目。 */
export interface StubbornWordStat {
  word: string
  lookupCount: number
  lastSeenMs: number
}

/** 4. 严格模考估分趋势点（按 started_at_ms 升序）。 */
export interface MockBandPoint {
  sessionId: string
  title: string
  startedAtMs: number
  estimatedBand: number
}

/** 四张核心学情诊断图的完整载荷（`get_learning_diagnostics_cmd`）。 */
export interface LearningDiagnostics {
  weaknessRadar: QuestionTypeWeakness[]
  speedAccuracyQuadrant: SpeedAccuracyPoint[]
  stubbornWords: StubbornWordStat[]
  strictMockTrend: MockBandPoint[]
}

/** 600–1000 token 的压缩学情快照（Copilot 上下文，非全量原始日志）。 */
export interface LearnerProfileSnapshot {
  windowDays: number
  dueReviewCount: number
  topWeakQuestionTypes: QuestionTypeWeakness[]
  topStubbornWords: StubbornWordStat[]
  recentStrictMockBands: MockBandPoint[]
  topAiTopics: string[]
}

/** `get_copilot_profile_snapshot` 返回：结构化快照 + 后端压缩后的 JSON 原文。 */
export interface CompactCopilotContext {
  snapshot: LearnerProfileSnapshot
  compactJson: string
}

/** `drill_down_wrong_items_cmd` 返回的单条错题（按书本 + unit 复盘）。 */
export interface WrongItemDrillDown {
  sourceType: string
  unitLabel: string | null
  title: string
  questionKey: string
  questionType: string
  /** 原始 JSON 字符串（如 `["A"]`），展示前用 formatAnswerText 解析。 */
  userAnswer: string
  /** 原始 JSON 字符串，展示前用 formatAnswerText 解析。 */
  expectedAnswer: string
  createdAt: number
}

// ---------------------------------------------------------------------------
// Mastery Analytics Models (`mimir_core::analytics_models`)
// ---------------------------------------------------------------------------

export type ReviewRatingKey = 'forgot' | 'fuzzy' | 'mastered'

export interface QuestionTypeMastery {
  questionType: string
  correct: number
  total: number
  wrong: number
  rawAccuracyPct: number
  smoothedMasteryPct: number
  ewmaAccuracyPct: number
  lowConfidence: boolean
  examWeight: number
  roiScore: number
  reason: string
}

export interface DayLoadPoint {
  dayOffset: number
  dueCount: number
}

export interface FsrsVocabMasterySummary {
  totalCards: number
  reviewedCards: number
  effectiveMastered: number
  dueNowCount: number
  leechCount: number
  next7DaysLoad: DayLoadPoint[]
}

export interface ReadingPacingPoint {
  attemptId: string
  title: string
  unitLabel: string
  elapsedMinutes: number
  accuracyPct: number
  createdAtMs: number
  overBenchmark: boolean
}

export interface MockTrendPoint {
  sessionId: string
  title: string
  module: string
  startedAtMs: number
  estimatedBand: number
  ewmaBand: number
}

export interface EstimatedBandSummary {
  estimatedBand: number
  recentBandDelta: number
  readingElo: number
  listeningElo: number
  readingBand: number
  listeningBand: number
  sampleCount: number
}

export interface ModuleStudyTime {
  module: string
  minutes: number
}

export interface StudyTimeSummary {
  todayMinutes: number
  windowMinutes: number
  dailyAvgMinutes: number
  activeDays: number
  byModule: ModuleStudyTime[]
}

export interface MasteryAnalyticsReport {
  bandSummary: EstimatedBandSummary
  vocabMastery: FsrsVocabMasterySummary
  questionTypeMastery: QuestionTypeMastery[]
  topRoiPriorities: QuestionTypeMastery[]
  readingPacingTrend: ReadingPacingPoint[]
  readingBenchmarkMin: number
  mockTrend: MockTrendPoint[]
  studyTime?: StudyTimeSummary
}

// ---------------------------------------------------------------------------
// Cross-Module Study Planner Engine (`mimir_core::planner_engine`)
// ---------------------------------------------------------------------------

export type IntensityPreset = 'light' | 'balanced' | 'intensive' | 'custom'
export type CatchupStrategy = 'gentle' | 'fast' | 'rescue_only'
export type ExamStage = 'foundation' | 'improvement' | 'sprint'

export interface StudyPreferences {
  intensity: IntensityPreset
  dailyBudgetMin: number
  dailyReviewCap: number
  dailyNewCap: number
  catchupSpreadDays: number
  pauseUntilTsMs: number | null
  customTargetRetention?: number | null
  customMaxIntervalDays?: number | null
}

export interface VelocityProfile {
  secPerCard: number
  minPerIntensiveSentence: number
  minPerReadingPassage: number
}

export interface CatchupSuggestion {
  daysAbsent: number
  overdueCount: number
  dailyReviewCap: number
  spreadDays: number
  gentleDailyTarget: number
  fastDailyTarget: number
  rescueKeepCount: number
  rescueResetCount: number
}

export interface DailyPlanBlock {
  id: string
  category: 'retention' | 'weakness' | 'new_input' | string
  module: string
  title: string
  reason: string
  estimatedMin: number
  itemCount: number
  targetRoute: string
  targetFilter: string | null
  priorityScore: number
}

export interface DailyPlan {
  stage: ExamStage
  daysLeft: number | null
  totalBudgetMin: number
  estimatedTotalMin: number
  isPaused: boolean
  pauseUntilTsMs: number | null
  backlogCircuitBreaker: boolean
  notice: string | null
  retentionQuotaMin: number
  weaknessQuotaMin: number
  newInputQuotaMin: number
  targetRetention: number
  maxIntervalDays: number | null
  dueTotalCount: number
  allowedReviewCount: number
  allowedNewCount: number
  prioritizedReviewCardIds: string[]
  rescueResetCardIds: string[]
  catchupSuggestion: CatchupSuggestion | null
  blocks: DailyPlanBlock[]
}
