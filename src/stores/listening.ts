/** 精听工作台 store：材料、句子、进度、听写结果与进行中的异步请求。 */

import { defineStore } from 'pinia'
import {
  deleteMaterial,
  evaluateDictation,
  getMaterialProgress,
  getMaterialSentences,
  importListeningMaterial,
  listMaterials,
  type ImportMaterialInput,
} from '@/api/listening'
import { errorMessage } from '@/utils/errors'
import { readStorage, removeStorage, writeStorage } from '@/utils/storage'
import type { DiffResult, MaterialSummary, SentenceProgress, SentenceSegment } from '@/types/core'
import { useAppStore } from './app'

export const MATERIAL_STORAGE_KEY = 'ielts-lite:current-material'

let materialSequence = 0
let submitSequence = 0

export const useListeningStore = defineStore('listening', {
  state: () => ({
    materials: [] as MaterialSummary[],
    materialsLoaded: false,
    materialsLoading: false,
    materialsError: null as string | null,
    currentMaterialId: null as string | null,
    sentences: [] as SentenceSegment[],
    progress: [] as SentenceProgress[],
    sentencesLoading: false,
    sentencesError: null as string | null,
    currentIndex: 0,
    diff: null as DiffResult | null,
    submitting: false,
    submitError: null as string | null,
    importing: false,
    importError: null as string | null,
    deleting: false,
    deleteError: null as string | null,
  }),

  getters: {
    currentMaterial: (state): MaterialSummary | null =>
      state.materials.find((item) => item.id === state.currentMaterialId) ?? null,
    currentSentence: (state): SentenceSegment | null => state.sentences[state.currentIndex] ?? null,
    totalSentences: (state): number => state.sentences.length,
    practicedCount: (state): number => {
      const material = state.materials.find((item) => item.id === state.currentMaterialId)
      return Math.max(state.progress.length, material?.practicedSentences ?? 0)
    },
    allPracticed: (state): boolean => {
      const total = state.sentences.length
      if (total === 0) return false
      const material = state.materials.find((item) => item.id === state.currentMaterialId)
      return Math.max(state.progress.length, material?.practicedSentences ?? 0) >= total
    },
    isFirst: (state): boolean => state.currentIndex <= 0,
    isLast: (state): boolean =>
      state.sentences.length > 0 && state.currentIndex >= state.sentences.length - 1,
    progressBySeq: (state): Record<number, SentenceProgress> => {
      const map: Record<number, SentenceProgress> = {}
      for (const item of state.progress) map[item.seqIndex] = item
      return map
    },
    currentProgress: (state): SentenceProgress | null => {
      const sentence = state.sentences[state.currentIndex]
      if (!sentence) return null
      return state.progress.find((item) => item.seqIndex === sentence.seqIndex) ?? null
    },
  },

  actions: {
    /** 清空当前材料的句子与结果，并使进行中的请求失效。 */
    resetSelectionState(): void {
      materialSequence += 1
      submitSequence += 1
      this.sentences = []
      this.progress = []
      this.currentIndex = 0
      this.diff = null
      this.submitError = null
      this.sentencesError = null
      this.sentencesLoading = false
      this.submitting = false
    },

    syncMaterialPracticed(): void {
      const material = this.materials.find((item) => item.id === this.currentMaterialId)
      if (material) material.practicedSentences = this.progress.length
    },

    /** 加载材料列表并按「当前 > localStorage > 第一个」确定选中项。 */
    async loadMaterials(): Promise<boolean> {
      this.materialsLoading = true
      this.materialsError = null
      try {
        const list = await listMaterials()
        this.materials = list
        this.materialsLoaded = true
        const stored = readStorage(MATERIAL_STORAGE_KEY)
        const previousId = this.currentMaterialId
        const nextId =
          list.find((item) => item.id === previousId)?.id ??
          list.find((item) => item.id === stored)?.id ??
          list[0]?.id ??
          null
        this.currentMaterialId = nextId
        if (nextId) {
          writeStorage(MATERIAL_STORAGE_KEY, nextId)
          if (nextId !== previousId) this.resetSelectionState()
        } else {
          removeStorage(MATERIAL_STORAGE_KEY)
          if (previousId !== null || this.sentences.length > 0) this.resetSelectionState()
        }
        return true
      } catch (error) {
        this.materialsError = errorMessage(error)
        return false
      } finally {
        this.materialsLoading = false
      }
    },

    /** 加载当前材料的句子与进度；保留同材料下的当前句位置（刷新时）。 */
    async loadSelectedMaterial(): Promise<void> {
      const materialId = this.currentMaterialId
      if (!materialId) {
        this.resetSelectionState()
        return
      }
      const token = ++materialSequence
      const sameMaterial = this.sentences.length > 0 && this.sentences[0]?.materialId === materialId
      const previousIndex = this.currentIndex
      this.sentencesLoading = true
      this.sentencesError = null
      try {
        const [sentences, progress] = await Promise.all([
          getMaterialSentences(materialId),
          getMaterialProgress(materialId),
        ])
        if (token !== materialSequence || this.currentMaterialId !== materialId) return
        const orderedSentences = [...sentences].sort((a, b) => a.seqIndex - b.seqIndex)
        const orderedProgress = [...progress].sort((a, b) => a.seqIndex - b.seqIndex)
        this.sentences = orderedSentences
        this.progress = orderedProgress
        if (sameMaterial) {
          this.currentIndex = Math.min(
            Math.max(previousIndex, 0),
            Math.max(orderedSentences.length - 1, 0),
          )
        } else {
          const done = new Set(orderedProgress.map((item) => item.seqIndex))
          const firstUnpracticed = orderedSentences.findIndex(
            (sentence) => !done.has(sentence.seqIndex),
          )
          this.currentIndex = firstUnpracticed >= 0 ? firstUnpracticed : 0
        }
        this.diff = null
        this.submitError = null
        this.submitting = false
        submitSequence += 1
        this.syncMaterialPracticed()
      } catch (error) {
        if (token === materialSequence) this.sentencesError = errorMessage(error)
      } finally {
        if (token === materialSequence) this.sentencesLoading = false
      }
    },

    /** 首次进入 / 重试：拉材料 → 拉当前材料的句子与进度。 */
    async bootstrap(): Promise<void> {
      const ok = await this.loadMaterials()
      if (!ok) return
      if (!this.currentMaterialId) return
      await this.loadSelectedMaterial()
    },

    async retryLoad(): Promise<void> {
      if (this.materialsError || !this.materialsLoaded) {
        await this.bootstrap()
        return
      }
      await this.loadSelectedMaterial()
    },

    async selectMaterial(materialId: string): Promise<void> {
      if (materialId === this.currentMaterialId) return
      if (!this.materials.some((item) => item.id === materialId)) return
      this.currentMaterialId = materialId
      writeStorage(MATERIAL_STORAGE_KEY, materialId)
      this.resetSelectionState()
      await this.loadSelectedMaterial()
    },

    setCurrentIndex(index: number): void {
      if (this.submitting) return
      if (!Number.isInteger(index) || index < 0 || index >= this.sentences.length) return
      if (index === this.currentIndex) return
      submitSequence += 1
      this.currentIndex = index
      this.diff = null
      this.submitError = null
    },

    goNext(): boolean {
      if (this.submitting) return false
      if (this.currentIndex + 1 >= this.sentences.length) return false
      this.setCurrentIndex(this.currentIndex + 1)
      return true
    },

    goPrev(): boolean {
      if (this.submitting) return false
      if (this.currentIndex <= 0) return false
      this.setCurrentIndex(this.currentIndex - 1)
      return true
    },

    restartSegment(): void {
      if (this.sentences.length === 0) return
      submitSequence += 1
      this.submitting = false
      this.currentIndex = 0
      this.diff = null
      this.submitError = null
    },

    /** 清空当前结果，回到输入态（保留草稿由组件处理）。 */
    resetResult(): void {
      submitSequence += 1
      this.submitting = false
      this.diff = null
      this.submitError = null
    },

    /** 提交听写：带 sentenceId 写入日志；成功后乐观更新本句进度与总览。 */
    async submitDictation(actual: string): Promise<DiffResult | null> {
      const sentence = this.currentSentence
      if (!sentence || this.submitting) return null
      const token = ++submitSequence
      this.submitting = true
      this.submitError = null
      try {
        const result = await evaluateDictation(sentence.content, actual, sentence.id)
        if (token !== submitSequence || this.currentSentence?.id !== sentence.id) return null
        this.diff = result
        const now = Date.now()
        const existing = this.progress.find((item) => item.seqIndex === sentence.seqIndex)
        if (existing) {
          this.progress = this.progress.map((item) =>
            item.seqIndex === sentence.seqIndex
              ? {
                  ...item,
                  attempts: item.attempts + 1,
                  bestAccuracy: Math.max(item.bestAccuracy, result.accuracy),
                  lastAccuracy: result.accuracy,
                  lastAttemptAt: now,
                }
              : item,
          )
        } else {
          this.progress = [
            ...this.progress,
            {
              seqIndex: sentence.seqIndex,
              attempts: 1,
              bestAccuracy: result.accuracy,
              lastAccuracy: result.accuracy,
              lastAttemptAt: now,
            },
          ].sort((a, b) => a.seqIndex - b.seqIndex)
        }
        this.syncMaterialPracticed()
        void useAppStore().refreshOverview()
        return result
      } catch (error) {
        if (token === submitSequence) this.submitError = errorMessage(error)
        return null
      } finally {
        if (token === submitSequence) this.submitting = false
      }
    },

    async importMaterial(input: ImportMaterialInput): Promise<string | null> {
      if (this.importing) return null
      this.importing = true
      this.importError = null
      try {
        const id = await importListeningMaterial(input)
        const listed = await this.loadMaterials()
        if (!listed) throw new Error(this.materialsError ?? '材料已导入，但刷新列表失败，请重试')
        this.currentMaterialId = id
        writeStorage(MATERIAL_STORAGE_KEY, id)
        this.resetSelectionState()
        await this.loadSelectedMaterial()
        void useAppStore().refreshOverview()
        return id
      } catch (error) {
        this.importError = errorMessage(error)
        return null
      } finally {
        this.importing = false
      }
    },

    /**
     * 按 id 删除材料（v1.2）：支持在本地语料库里直接删除非当前材料。
     * - 当前材料：清空句子与结果，按原逻辑自动切到列表中的下一份材料；
     * - 非当前材料：只从列表移除，当前材料/句子/草稿与结果不受影响；
     * - 失败时保留原列表与当前选择，deleteError 交给确认弹窗展示。
     */
    async deleteMaterialById(materialId: string): Promise<boolean> {
      if (this.deleting) return false
      const target = this.materials.find((item) => item.id === materialId)
      if (!target) return false
      const wasCurrent = this.currentMaterialId === materialId
      this.deleting = true
      this.deleteError = null
      try {
        await deleteMaterial(materialId)
        this.materials = this.materials.filter((item) => item.id !== materialId)
        if (wasCurrent) {
          this.currentMaterialId = null
          this.resetSelectionState()
          const listed = await this.loadMaterials()
          if (listed && this.currentMaterialId) await this.loadSelectedMaterial()
        }
        void useAppStore().refreshOverview()
        return true
      } catch (error) {
        this.deleteError = errorMessage(error)
        return false
      } finally {
        this.deleting = false
      }
    },

    async deleteCurrentMaterial(): Promise<boolean> {
      const material = this.currentMaterial
      if (!material || this.deleting) return false
      return this.deleteMaterialById(material.id)
    },

    clearImportError(): void {
      this.importError = null
    },

    clearDeleteError(): void {
      this.deleteError = null
    },

    clearSubmitError(): void {
      this.submitError = null
    },
  },
})
