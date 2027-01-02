/** 全真 / 自定义模拟考（Mock Exam）前后端数据结构。 */

import type { ExamGradeResult } from './books'

export type MockEndReason = 'Completed' | 'Timeout' | 'EarlyExit'

export interface MockExamConfig {
  bookId: string | null
  title: string
  isStrict: boolean
  allowPause: boolean
  allowLookup: boolean
  allowCopilot: boolean
  showAnnotations: boolean
  durationLimitSec: number
  sections: string[]
}

export interface MockObjectiveSubmission {
  section: string
  questionKey: string
  questionType: string
  expectedAnswers: string[]
  userAnswers: string[]
  elapsedSec: number
}

export interface MockWritingPayload {
  title: string
  content: string
}

export interface MockSessionRecord {
  id: string
  bookId: string | null
  title: string
  configSnapshotJson: string
  isStrict: boolean
  status: string
  endReason: string | null
  startedAtMs: number
  endedAtMs: number | null
  durationLimitSec: number
  objectiveScore: number | null
  estimatedBand: number | null
  writingGradeStatus: string
  writingFeedbackJson: string | null
  draftJson: string | null
  updatedAt: number
}

export interface MockAnswerRecord {
  id: string
  sessionId: string
  section: string
  questionKey: string
  questionType: string
  userAnswerJson: string
  expectedAnswerJson: string | null
  isCorrect: boolean | null
  elapsedSec: number
  updatedAt: number
}

export interface StartMockResponse {
  session: MockSessionRecord
  enforcedConfig: MockExamConfig
}

export interface MockSubmitResult {
  session: MockSessionRecord
  objectiveGrade: ExamGradeResult
}

export interface MockRecoveryStatus {
  sessionId: string
  title: string
  isStrict: boolean
  action: 'auto_timed_out' | 'resumable' | string
  remainingSec: number
  session: MockSessionRecord
}

export interface MockSessionDetailResponse {
  session: MockSessionRecord
  answers: MockAnswerRecord[]
}
