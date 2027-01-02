/** 用户偏好：目前承载「随机口音盲听」开关，localStorage 持久化，供复习页与音色页共享。 */

import { defineStore } from 'pinia'
import { readStorage, writeStorage } from '@/utils/storage'

export const RANDOM_ACCENT_STORAGE_KEY = 'ielts-lite:random-accent'

function readRandomAccent(): boolean {
  const stored = readStorage(RANDOM_ACCENT_STORAGE_KEY)
  return stored === '1' || stored === 'true'
}

export const useSettingsStore = defineStore('settings', {
  state: () => ({
    randomAccent: readRandomAccent(),
  }),

  actions: {
    setRandomAccent(value: boolean): void {
      this.randomAccent = Boolean(value)
      writeStorage(RANDOM_ACCENT_STORAGE_KEY, this.randomAccent ? '1' : '0')
    },

    toggleRandomAccent(): void {
      this.setRandomAccent(!this.randomAccent)
    },
  },
})
