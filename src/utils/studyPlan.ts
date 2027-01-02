/** 学习计划：纯本地偏好（localStorage），纯函数便于校验与单测。 */

import { readStorage, writeStorage } from './storage'

const STUDY_PLAN_STORAGE_KEY = 'ielts-lite:study-plan'
export const DAILY_REVIEW_GOALS = [10, 20, 30, 50] as const
export type DailyReviewGoal = (typeof DAILY_REVIEW_GOALS)[number]
const DEFAULT_DAILY_REVIEW_GOAL: DailyReviewGoal = 30

export interface StudyPlan {
  dailyReviewGoal: DailyReviewGoal
  /** 目标考试日期，`YYYY-MM-DD`（本地日期，无时区含义）；未设置为 null。 */
  examDate: string | null
}

const DEFAULT_STUDY_PLAN: StudyPlan = {
  dailyReviewGoal: DEFAULT_DAILY_REVIEW_GOAL,
  examDate: null,
}

export function isDailyReviewGoal(value: unknown): value is DailyReviewGoal {
  return typeof value === 'number' && (DAILY_REVIEW_GOALS as readonly number[]).includes(value)
}

/** 解析并校验严格 `YYYY-MM-DD` 的本地日期；非法/不存在的日期返回 null。 */
export function parseExamDate(value: unknown): string | null {
  if (typeof value !== 'string') return null
  const text = value.trim()
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text)
  if (!match) return null
  const year = Number(match[1])
  const month = Number(match[2])
  const day = Number(match[3])
  if (year < 1970 || year > 2100 || month < 1 || month > 12 || day < 1 || day > 31) return null
  const date = new Date(Date.UTC(year, month - 1, day))
  if (
    date.getUTCFullYear() !== year ||
    date.getUTCMonth() !== month - 1 ||
    date.getUTCDate() !== day
  ) {
    return null
  }
  return text
}

/** 将任意读入值规整为合法计划；任何非法字段回退默认值（不抛错）。 */
function normalizeStudyPlan(raw: unknown): StudyPlan {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return { ...DEFAULT_STUDY_PLAN }
  const record = raw as { dailyReviewGoal?: unknown; examDate?: unknown }
  return {
    dailyReviewGoal: isDailyReviewGoal(record.dailyReviewGoal)
      ? record.dailyReviewGoal
      : DEFAULT_DAILY_REVIEW_GOAL,
    examDate: parseExamDate(record.examDate),
  }
}

function parseStudyPlan(raw: string | null | undefined): StudyPlan {
  if (!raw) return { ...DEFAULT_STUDY_PLAN }
  try {
    return normalizeStudyPlan(JSON.parse(raw) as unknown)
  } catch {
    return { ...DEFAULT_STUDY_PLAN }
  }
}

function serializeStudyPlan(plan: StudyPlan): string {
  const normalized = normalizeStudyPlan(plan)
  return JSON.stringify({
    dailyReviewGoal: normalized.dailyReviewGoal,
    examDate: normalized.examDate,
  })
}

export function readStudyPlan(): StudyPlan {
  return parseStudyPlan(readStorage(STUDY_PLAN_STORAGE_KEY))
}

export function writeStudyPlan(plan: StudyPlan): void {
  writeStorage(STUDY_PLAN_STORAGE_KEY, serializeStudyPlan(plan))
}

/**
 * 今日复习队列还可加载多少张：max(0, goal - todayReviews)。
 * 与后端单次上限 100 对齐（目标最大 50，正常不会触顶）。
 */
export function remainingReviewCount(goal: number, todayReviews: number): number {
  const safeGoal = Number.isFinite(goal) ? Math.max(0, Math.min(100, Math.floor(goal))) : 0
  const done = Number.isFinite(todayReviews) ? Math.max(0, Math.floor(todayReviews)) : 0
  return Math.max(0, safeGoal - done)
}

function dateToUtcDay(value: string | null | undefined): number | null {
  const parsed = parseExamDate(value ?? '')
  if (!parsed) return null
  const [year, month, day] = parsed.split('-').map(Number) as [number, number, number]
  return Date.UTC(year, month - 1, day)
}

function localTodayAsUtcDay(today: Date): number {
  return Date.UTC(today.getFullYear(), today.getMonth(), today.getDate())
}

/** 距考试的天数：今天为 0，未来为正，过去为负；无/非法日期返回 null。 */
function daysUntilExam(
  examDate: string | null | undefined,
  today: Date = new Date(),
): number | null {
  const exam = dateToUtcDay(examDate)
  if (exam === null) return null
  return Math.round((exam - localTodayAsUtcDay(today)) / 86_400_000)
}

export type ExamCountdownState = 'none' | 'today' | 'future' | 'past'

export interface ExamCountdown {
  state: ExamCountdownState
  days: number | null
  label: string
  hint: string
}

/** 考试日期文案（温和提示，不制造焦虑）。 */
export function describeExamCountdown(
  examDate: string | null | undefined,
  today: Date = new Date(),
): ExamCountdown {
  const days = daysUntilExam(examDate, today)
  if (days === null) {
    return {
      state: 'none',
      days: null,
      label: '还没有设定考试日期',
      hint: '设一个目标日期，让每天的计划更有方向。',
    }
  }
  if (days === 0) {
    return {
      state: 'today',
      days,
      label: '就是今天',
      hint: '带着平时的节奏，稳稳走进考场。',
    }
  }
  if (days > 0) {
    const hint =
      days > 60
        ? '时间还充裕，按自己的节奏积累就好。'
        : days > 14
          ? '把每天的听写和复习稳住，就是最好的准备。'
          : '临近考试，保持手感，也别忘了好好休息。'
    return { state: 'future', days, label: `还有 ${days} 天`, hint }
  }
  return {
    state: 'past',
    days,
    label: `已过去 ${Math.abs(days)} 天`,
    hint: '考试已经过去啦。可以设定下一个目标，或清除这个日期。',
  }
}
