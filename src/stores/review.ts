/** FSRS 复习队列 store：本轮队列、评分、轮次统计与失败保留。 */

import { defineStore } from 'pinia'
import {
  getDueReviewCards,
  listReviewCards,
  listReviewCardsByScope,
  markReviewCardKnown,
  submitReviewRating,
} from '@/api/review'
import { errorMessage } from '@/utils/errors'
import type { FsrsRating, ReviewCardDTO, ReviewItemType } from '@/types/core'

let loadSequence = 0

function emptyDistribution(): Record<FsrsRating, number> {
  return { 1: 0, 2: 0, 3: 0, 4: 0 }
}

export const useReviewStore = defineStore('review', {
  state: () => ({
    cards: [] as ReviewCardDTO[],
    index: 0,
    loading: false,
    loaded: false,
    error: null as string | null,
    submitting: false,
    rateError: null as string | null,
    distribution: emptyDistribution(),
    spellingChecked: 0,
    spellingCorrect: 0,
    freeRecheckSlots: {} as Record<number, boolean>,
  }),

  getters: {
    currentCard: (state): ReviewCardDTO | null => state.cards[state.index] ?? null,
    isCurrentFreeRecheck: (state): boolean => Boolean(state.freeRecheckSlots[state.index]),
    total: (state): number => state.cards.length,
    ratedCount: (state): number => Math.min(state.index, state.cards.length),
    remaining: (state): number => Math.max(0, state.cards.length - state.index),
    roundComplete: (state): boolean => state.cards.length > 0 && state.index >= state.cards.length,
    isEmpty: (state): boolean =>
      state.loaded && !state.loading && !state.error && state.cards.length === 0,
    progressPercent: (state): number =>
      state.cards.length > 0
        ? Math.min(100, Math.round((state.index / state.cards.length) * 100))
        : 0,
  },

  actions: {
    /**
     * 拉取本轮到期卡片（默认最多 30 张），重置轮次统计。
     * v1.1：学习计划会传入今日剩余额度，可为 0——此时不发请求、直接空队列；
     * 上限按后端单次最多 100 张截断。
     */
    async loadQueue(limit = 30): Promise<void> {
      const sequence = ++loadSequence
      const requested = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 30
      const count = Math.min(100, requested)
      this.loading = true
      this.error = null
      this.rateError = null
      this.submitting = false
      this.cards = []
      this.index = 0
      this.distribution = emptyDistribution()
      this.spellingChecked = 0
      this.spellingCorrect = 0
      this.freeRecheckSlots = {}
      try {
        if (count === 0) {
          if (sequence !== loadSequence) return
          this.cards = []
          this.loaded = true
          return
        }
        const cards = await getDueReviewCards(count)
        if (sequence !== loadSequence) return
        this.cards = cards
        this.loaded = true
      } catch (error) {
        if (sequence !== loadSequence) return
        this.error = errorMessage(error)
        this.loaded = true
      } finally {
        if (sequence === loadSequence) this.loading = false
      }
    },

    /** 按双轨（word | sentence）加载到期复习队列。 */
    async loadTrackQueue(itemType: ReviewItemType, limit = 50): Promise<void> {
      const sequence = ++loadSequence
      const requested = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 50
      const count = Math.min(100, requested)
      this.loading = true
      this.error = null
      this.rateError = null
      this.submitting = false
      this.cards = []
      this.index = 0
      this.distribution = emptyDistribution()
      this.spellingChecked = 0
      this.spellingCorrect = 0
      this.freeRecheckSlots = {}
      try {
        if (count === 0) {
          if (sequence !== loadSequence) return
          this.cards = []
          this.loaded = true
          return
        }
        const cards = await listReviewCards({ itemType, dueOnly: true, limit: count })
        if (sequence !== loadSequence) return
        this.cards = cards
        this.loaded = true
      } catch (error) {
        if (sequence !== loadSequence) return
        this.error = errorMessage(error)
        this.loaded = true
      } finally {
        if (sequence === loadSequence) this.loading = false
      }
    },

    /**
     * 专项复习队列（Mimir 2.0）：按书本 / 模块 / 题型加载卡片，复用本轮轮次统计、
     * 评分与错误处理。传 `dueOnly=false` 时返回该范围的全部卡片（用于专项收藏列表）。
     * 默认全局到期队列仍走 `loadTrackQueue`，互不影响。
     */
    async loadScopedQueue(
      itemType: ReviewItemType,
      options: {
        bookId?: string | null
        moduleType?: string | null
        dueOnly?: boolean
        limit?: number
      } = {},
    ): Promise<void> {
      const sequence = ++loadSequence
      const requested = Number.isFinite(options.limit)
        ? Math.max(0, Math.floor(options.limit ?? 100))
        : 100
      const count = Math.min(500, Math.max(1, requested))
      this.loading = true
      this.error = null
      this.rateError = null
      this.submitting = false
      this.cards = []
      this.index = 0
      this.distribution = emptyDistribution()
      this.spellingChecked = 0
      this.spellingCorrect = 0
      this.freeRecheckSlots = {}
      try {
        const cards = await listReviewCardsByScope({
          bookId: options.bookId || null,
          moduleType: options.moduleType || null,
          itemType,
          dueOnly: options.dueOnly ?? true,
          limit: count,
        })
        if (sequence !== loadSequence) return
        this.cards = Array.isArray(cards) ? cards : []
        this.loaded = true
      } catch (error) {
        if (sequence !== loadSequence) return
        this.error = errorMessage(error)
        this.loaded = true
      } finally {
        if (sequence === loadSequence) this.loading = false
      }
    },

    /**
     * 提交三键评分（1 遗忘 / 2 模糊 / 3 掌握）；
     * - 1 遗忘：写入 FSRS 1 并强制追加至本轮队尾回炉；
     * - 2 模糊：写入 FSRS 2 并在本轮末尾追加免费再过一眼（不重复写日志）；
     * - 3 掌握：写入 FSRS 3 并移出本轮队列；
     * - 若当前卡处于「免费再过一眼」槽位，则不重复写入 review_logs，评 1 时仍可回炉。
     */
    async submitRating(rating: FsrsRating, wasCorrect: boolean | null): Promise<number | null> {
      const card = this.currentCard
      if (!card || this.submitting) return null
      if (![1, 2, 3, 4].includes(rating)) {
        this.rateError = '无效的评分，请选择 1–3。'
        return null
      }
      const sequence = loadSequence
      const cardIndex = this.index
      const isFreeRecheck = Boolean(this.freeRecheckSlots[cardIndex])
      this.submitting = true
      this.rateError = null
      try {
        let nextDueAt = card.dueAt
        if (!isFreeRecheck) {
          nextDueAt = await submitReviewRating(card.cardId, rating)
          if (sequence !== loadSequence || this.cards[cardIndex]?.cardId !== card.cardId)
            return null
          this.distribution = {
            ...this.distribution,
            [rating]: this.distribution[rating] + 1,
          }
          if (wasCorrect !== null) {
            this.spellingChecked += 1
            if (wasCorrect) this.spellingCorrect += 1
          }
        }
        // 遗忘 (1) -> 追加至本轮队尾回炉；模糊 (2) -> 本轮末尾免费再过一眼（不重复写日志）
        if (rating === 1) {
          const nextIdx = this.cards.length
          this.cards = [...this.cards, card]
          this.freeRecheckSlots = { ...this.freeRecheckSlots, [nextIdx]: false }
        } else if (rating === 2 && !isFreeRecheck) {
          const nextIdx = this.cards.length
          this.cards = [...this.cards, card]
          this.freeRecheckSlots = { ...this.freeRecheckSlots, [nextIdx]: true }
        }
        this.index = cardIndex + 1
        return nextDueAt
      } catch (error) {
        if (sequence === loadSequence) this.rateError = errorMessage(error)
        return null
      } finally {
        if (sequence === loadSequence) this.submitting = false
      }
    },

    /** 极简单词「标熟 / 跳过」：跳过常规评分直接移出本轮队列。 */
    async markKnownAndSkip(): Promise<number | null> {
      const card = this.currentCard
      if (!card || this.submitting) return null
      const sequence = loadSequence
      const cardIndex = this.index
      const isFreeRecheck = Boolean(this.freeRecheckSlots[cardIndex])
      this.submitting = true
      this.rateError = null
      try {
        const nextDueAt = isFreeRecheck ? card.dueAt : await markReviewCardKnown(card.cardId)
        if (sequence !== loadSequence || this.cards[cardIndex]?.cardId !== card.cardId) return null
        this.index = cardIndex + 1
        return nextDueAt
      } catch (error) {
        if (sequence === loadSequence) this.rateError = errorMessage(error)
        return null
      } finally {
        if (sequence === loadSequence) this.submitting = false
      }
    },

    clearRateError(): void {
      this.rateError = null
    },
  },
})
