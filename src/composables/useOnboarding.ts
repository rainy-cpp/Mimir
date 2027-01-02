/** 首次启动引导状态管理（支持跳过与在设置中随时重新打开）。 */

import { ref } from 'vue'
import { readStorage, writeStorage } from '@/utils/storage'

const COMPLETED_KEY = 'mimir:onboarding:completed'
const EXAMS_KEY = 'mimir:onboarding:exams'

export type ExamTargetId = 'ielts' | 'toefl' | 'cet4' | 'cet6' | 'kaoyan'

function readCompleted(): boolean {
  return readStorage(COMPLETED_KEY) === '1'
}

function readStoredExams(): ExamTargetId[] {
  const raw = readStorage(EXAMS_KEY)
  if (!raw) return ['ielts']
  try {
    const parsed = JSON.parse(raw) as unknown
    if (Array.isArray(parsed)) {
      const valid = parsed.filter((v): v is ExamTargetId =>
        ['ielts', 'toefl', 'cet4', 'cet6', 'kaoyan'].includes(String(v)),
      )
      return valid.length > 0 ? valid : ['ielts']
    }
  } catch {
    /* ignore */
  }
  return ['ielts']
}

const open = ref(!readCompleted())
const examTargets = ref<ExamTargetId[]>(readStoredExams())

export function openOnboarding(): void {
  open.value = true
}

export function completeOnboarding(selectedExams?: ExamTargetId[]): void {
  if (selectedExams && selectedExams.length > 0) {
    examTargets.value = [...selectedExams]
    writeStorage(EXAMS_KEY, JSON.stringify(examTargets.value))
  }
  writeStorage(COMPLETED_KEY, '1')
  open.value = false
}

export function useOnboarding() {
  return {
    open,
    examTargets,
    openOnboarding,
    completeOnboarding,
  }
}
