/** 模拟考全局状态（用于在全真模考期间锁定划词翻译与 Copilot 侧边栏）。 */

import { defineStore } from 'pinia'

export const useMockStore = defineStore('mock', {
  state: () => ({
    inExam: false,
    strictExamActive: false,
    allowLookup: true,
    allowCopilot: true,
  }),

  actions: {
    enterExam(opts: { isStrict: boolean; allowLookup: boolean; allowCopilot: boolean }): void {
      this.inExam = true
      this.strictExamActive = opts.isStrict
      this.allowLookup = opts.isStrict ? false : opts.allowLookup
      this.allowCopilot = opts.isStrict ? false : opts.allowCopilot
    },

    leaveExam(): void {
      this.inExam = false
      this.strictExamActive = false
      this.allowLookup = true
      this.allowCopilot = true
    },
  },
})
