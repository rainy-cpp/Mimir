/** 模拟考（Mock Exam）IPC 封装。 */

import { call } from './client'
import type {
  MockEndReason,
  MockExamConfig,
  MockObjectiveSubmission,
  MockRecoveryStatus,
  MockSessionDetailResponse,
  MockSessionRecord,
  MockSubmitResult,
  MockWritingPayload,
  StartMockResponse,
} from '@/types/mock'

export function startMockExam(config: MockExamConfig): Promise<StartMockResponse> {
  return call<StartMockResponse>('start_mock_exam', { config })
}

export function saveMockExamDraft(
  sessionId: string,
  objectiveDrafts: MockObjectiveSubmission[],
  draftJson: string,
): Promise<boolean> {
  return call<boolean>('save_mock_exam_draft', {
    sessionId,
    objectiveDrafts,
    draftJson,
  })
}

export function recoverMockExams(): Promise<MockRecoveryStatus[]> {
  return call<MockRecoveryStatus[]>('recover_mock_exams')
}

export function submitMockExam(
  sessionId: string,
  endReason: MockEndReason,
  objectiveItems: MockObjectiveSubmission[],
  writingEssay?: MockWritingPayload | null,
): Promise<MockSubmitResult> {
  return call<MockSubmitResult>('submit_mock_exam', {
    sessionId,
    endReason,
    objectiveItems,
    writingEssay: writingEssay ?? null,
  })
}

export function listMockExams(limit = 30): Promise<MockSessionRecord[]> {
  return call<MockSessionRecord[]>('list_mock_exams', { limit })
}

export function getMockExamDetail(sessionId: string): Promise<MockSessionDetailResponse> {
  return call<MockSessionDetailResponse>('get_mock_exam_detail', { sessionId })
}
