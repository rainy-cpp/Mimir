/** 学习计划 store：本地计划偏好的响应式包装，全部落 localStorage（ielts-lite:study-plan）。 */

import { defineStore } from 'pinia'
import {
  isDailyReviewGoal,
  parseExamDate,
  readStudyPlan,
  writeStudyPlan,
  type DailyReviewGoal,
  type StudyPlan,
} from '@/utils/studyPlan'

export const useStudyPlanStore = defineStore('studyPlan', {
  state: () => ({
    plan: readStudyPlan() as StudyPlan,
  }),

  getters: {
    dailyReviewGoal: (state): DailyReviewGoal => state.plan.dailyReviewGoal,
    examDate: (state): string | null => state.plan.examDate,
  },

  actions: {
    setDailyReviewGoal(goal: DailyReviewGoal): boolean {
      if (!isDailyReviewGoal(goal)) return false
      if (goal === this.plan.dailyReviewGoal) return true
      this.plan = { ...this.plan, dailyReviewGoal: goal }
      writeStudyPlan(this.plan)
      return true
    },

    /** 设置考试日期；空值清除，非法日期忽略（不改动当前值），成功返回 true。 */
    setExamDate(value: string | null | undefined): boolean {
      if (value === null || value === undefined || value.trim() === '') {
        this.clearExamDate()
        return true
      }
      const normalized = parseExamDate(value)
      if (!normalized) return false
      if (normalized === this.plan.examDate) return true
      this.plan = { ...this.plan, examDate: normalized }
      writeStudyPlan(this.plan)
      return true
    },

    clearExamDate(): void {
      if (this.plan.examDate === null) return
      this.plan = { ...this.plan, examDate: null }
      writeStudyPlan(this.plan)
    },

    reload(): void {
      this.plan = readStudyPlan()
    },
  },
})
