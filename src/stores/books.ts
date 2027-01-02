/** 题库管理、考试分类、书架排序（默认/最近打开）与跨模块联动 store。 */

import { defineStore } from 'pinia'
import { deleteBook, getBookDetail, importBookPack, listBooks, validateBookPack } from '@/api/books'
import type {
  BookDetail,
  BookDryRunReport,
  BookSpeakingSet,
  BookSummary,
  BookWritingTask,
} from '@/types/books'
import { errorMessage } from '@/utils/errors'
import { readStorage, removeStorage, writeStorage } from '@/utils/storage'
import { useAppStore } from './app'

export type BookshelfSortMode = 'default' | 'recent'
export type ExamCategoryId = 'all' | 'ielts' | 'toefl' | 'cet4' | 'cet6' | 'kaoyan' | 'other'

export interface ExamCategoryMeta {
  id: ExamCategoryId
  label: string
  shortLabel: string
  badge: string
}

export const EXAM_CATEGORIES: ExamCategoryMeta[] = [
  { id: 'all', label: '全部考试', shortLabel: '全部', badge: 'ALL EXAMS' },
  { id: 'ielts', label: '雅思 IELTS', shortLabel: '雅思', badge: 'CAMBRIDGE IELTS' },
  { id: 'toefl', label: '托福 TOEFL', shortLabel: '托福', badge: 'TOEFL iBT' },
  { id: 'cet4', label: '大学四级 CET-4', shortLabel: '四级', badge: 'CET-4' },
  { id: 'cet6', label: '大学六级 CET-6', shortLabel: '六级', badge: 'CET-6' },
  { id: 'kaoyan', label: '考研英语', shortLabel: '考研', badge: 'POSTGRADUATE' },
  { id: 'other', label: '其他 / 自定义', shortLabel: '其他', badge: 'QUESTION BANK' },
]

/** 根据 sourceType、书名与简介自动识别所属考试分类。 */
export function classifyBookExam(book: BookSummary): Exclude<ExamCategoryId, 'all'> {
  const src = (book.sourceType || '').toLowerCase()
  const hay = `${src} ${book.title} ${book.description}`.toLowerCase()
  if (
    src.includes('ielts') ||
    hay.includes('ielts') ||
    hay.includes('雅思') ||
    hay.includes('剑桥')
  ) {
    return 'ielts'
  }
  if (
    src.includes('toefl') ||
    hay.includes('toefl') ||
    hay.includes('托福') ||
    hay.includes('tpo')
  ) {
    return 'toefl'
  }
  if (
    src.includes('cet4') ||
    hay.includes('cet-4') ||
    hay.includes('cet4') ||
    hay.includes('四级')
  ) {
    return 'cet4'
  }
  if (
    src.includes('cet6') ||
    hay.includes('cet-6') ||
    hay.includes('cet6') ||
    hay.includes('六级')
  ) {
    return 'cet6'
  }
  if (src.includes('kaoyan') || hay.includes('考研') || hay.includes('kaoyan')) {
    return 'kaoyan'
  }
  return 'other'
}

export function examBadgeForBook(book: BookSummary): string {
  const cat = classifyBookExam(book)
  return EXAM_CATEGORIES.find((c) => c.id === cat)?.badge ?? 'QUESTION BANK'
}

const ACTIVE_BOOK_STORAGE_KEY = 'mimir:active-book-id'
const SORT_STORAGE_KEY = 'mimir:bookshelf-sort'
const EXAM_STORAGE_KEY = 'mimir:bookshelf-exam'
const LAST_OPENED_STORAGE_KEY = 'mimir:bookshelf-last-opened'

function readSortMode(): BookshelfSortMode {
  return readStorage(SORT_STORAGE_KEY) === 'recent' ? 'recent' : 'default'
}

function readExamFilter(): ExamCategoryId {
  const raw = readStorage(EXAM_STORAGE_KEY)
  if (EXAM_CATEGORIES.some((c) => c.id === raw)) return raw as ExamCategoryId
  return 'all'
}

function readLastOpenedMap(): Record<string, number> {
  const raw = readStorage(LAST_OPENED_STORAGE_KEY)
  if (!raw) return {}
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>
    const out: Record<string, number> = {}
    for (const [k, v] of Object.entries(parsed)) {
      if (typeof v === 'number' && Number.isFinite(v)) out[k] = v
    }
    return out
  } catch {
    return {}
  }
}

export const useBooksStore = defineStore('books', {
  state: () => ({
    books: [] as BookSummary[],
    loaded: false,
    loading: false,
    error: null as string | null,

    /** 一级书架页（shelf）与二级书本详情页（book）。 */
    viewMode: 'shelf' as 'shelf' | 'book',

    /** 书架排序方式：default（自然序号默认排序） / recent（按最后打开时间倒序）。 */
    sortMode: readSortMode(),
    /** 书架考试分类筛选。 */
    examFilter: readExamFilter(),
    /** 每本书最后打开的毫秒时间戳。 */
    lastOpenedMap: readLastOpenedMap(),

    activeBookId: null as string | null,
    activeDetail: null as BookDetail | null,
    detailLoading: false,
    detailError: null as string | null,

    /** 非空时，题库页切换为全屏雅思机考阅读界面。 */
    activeReadingPassageId: null as string | null,
    /** 非空时，题库页切换为全屏听力考试（粗听做题）界面。 */
    activeListeningExamId: null as string | null,

    importing: false,
    lastDryRun: null as BookDryRunReport | null,

    /** 从题库点击「去写作练习」时暂存，WritingHub / FreeEssayEditor 自动消费。 */
    pendingWritingTask: null as BookWritingTask | null,
    /** 从题库点击「去口语练习」时暂存，SpeakingHub 自动消费。 */
    pendingSpeakingSet: null as BookSpeakingSet | null,
  }),

  getters: {
    activeBook: (state): BookSummary | null =>
      state.books.find((b) => b.id === state.activeBookId) ?? null,
    inReadingPractice: (state): boolean =>
      state.activeReadingPassageId !== null || state.activeListeningExamId !== null,

    examCounts: (state): Record<ExamCategoryId, number> => {
      const counts: Record<ExamCategoryId, number> = {
        all: state.books.length,
        ielts: 0,
        toefl: 0,
        cet4: 0,
        cet6: 0,
        kaoyan: 0,
        other: 0,
      }
      for (const b of state.books) {
        counts[classifyBookExam(b)] += 1
      }
      return counts
    },
  },

  actions: {
    setSortMode(mode: BookshelfSortMode): void {
      this.sortMode = mode
      writeStorage(SORT_STORAGE_KEY, mode)
    },

    setExamFilter(exam: ExamCategoryId): void {
      this.examFilter = exam
      writeStorage(EXAM_STORAGE_KEY, exam)
    },

    recordBookOpened(bookId: string): void {
      this.lastOpenedMap = { ...this.lastOpenedMap, [bookId]: Date.now() }
      writeStorage(LAST_OPENED_STORAGE_KEY, JSON.stringify(this.lastOpenedMap))
    },

    getFilteredSortedBooks(
      exam?: ExamCategoryId,
      sort?: BookshelfSortMode,
      query = '',
    ): BookSummary[] {
      const activeExam = exam ?? this.examFilter
      const activeSort = sort ?? this.sortMode
      const kw = query.trim().toLowerCase()
      const filtered = this.books.filter((book) => {
        if (activeExam !== 'all' && classifyBookExam(book) !== activeExam) return false
        if (kw) {
          const hay = `${book.title} ${book.description}`.toLowerCase()
          if (!hay.includes(kw)) return false
        }
        return true
      })

      return [...filtered].sort((a, b) => {
        if (activeSort === 'recent') {
          const ta = this.lastOpenedMap[a.id] ?? 0
          const tb = this.lastOpenedMap[b.id] ?? 0
          if (tb !== ta) return tb - ta
        }
        return a.title.localeCompare(b.title, 'zh-CN', { numeric: true, sensitivity: 'base' })
      })
    },

    async loadBooks(force = false): Promise<void> {
      if (this.loading) return
      if (this.loaded && !force && this.books.length > 0) {
        if (this.activeBookId && !this.activeDetail) {
          await this.selectBook(this.activeBookId, false)
        }
        return
      }
      this.loading = true
      this.error = null
      try {
        const list = await listBooks()
        this.books = list
        this.loaded = true

        const preferred =
          this.activeBookId ?? readStorage(ACTIVE_BOOK_STORAGE_KEY) ?? list[0]?.id ?? null
        const resolved = list.find((b) => b.id === preferred)?.id ?? list[0]?.id ?? null
        if (resolved) {
          await this.selectBook(resolved, false)
        } else {
          this.activeBookId = null
          this.activeDetail = null
          removeStorage(ACTIVE_BOOK_STORAGE_KEY)
        }
      } catch (err) {
        this.error = errorMessage(err, '加载题库列表失败')
      } finally {
        this.loading = false
      }
    },

    async selectBook(bookId: string, markOpened = true): Promise<void> {
      this.activeBookId = bookId
      writeStorage(ACTIVE_BOOK_STORAGE_KEY, bookId)
      if (markOpened) {
        this.recordBookOpened(bookId)
      }
      this.detailLoading = true
      this.detailError = null
      try {
        this.activeDetail = await getBookDetail(bookId)
      } catch (err) {
        this.detailError = errorMessage(err, '加载题库详情失败')
      } finally {
        this.detailLoading = false
      }
    },

    async refreshActiveBook(): Promise<void> {
      if (!this.activeBookId) return
      await this.selectBook(this.activeBookId, false)
    },

    async validateAndImport(folderPath: string): Promise<BookSummary | null> {
      const app = useAppStore()
      this.importing = true
      this.lastDryRun = null
      try {
        const report = await validateBookPack(folderPath)
        this.lastDryRun = report
        if (!report.ok) {
          app.toast('error', `题库校验未通过，发现 ${report.errors.length} 处问题`)
          return null
        }
        const summary = await importBookPack(folderPath)
        await this.loadBooks(true)
        await this.openBook(summary.id)
        app.toast(
          'success',
          `已导入《${summary.title}》（听力 ${summary.listeningCount} · 阅读 ${summary.readingCount} · 写作 ${summary.writingCount} · 口语 ${summary.speakingCount}）`,
        )
        return summary
      } catch (err) {
        app.toast('error', errorMessage(err, '导入题库失败'))
        return null
      } finally {
        this.importing = false
      }
    },

    async removeBook(bookId: string): Promise<boolean> {
      const app = useAppStore()
      try {
        const deleted = await deleteBook(bookId)
        if (deleted) {
          if (this.activeBookId === bookId) {
            this.activeBookId = null
            this.activeDetail = null
            this.activeReadingPassageId = null
            this.activeListeningExamId = null
            this.viewMode = 'shelf'
          }
          await this.loadBooks(true)
          app.toast('success', '已移除该题库及其关联媒体')
        }
        return deleted
      } catch (err) {
        app.toast('error', errorMessage(err, '删除题库失败'))
        return false
      }
    },

    async openBook(bookId: string): Promise<void> {
      this.activeReadingPassageId = null
      this.activeListeningExamId = null
      this.viewMode = 'book'
      await this.selectBook(bookId, true)
    },

    backToShelf(): void {
      this.activeReadingPassageId = null
      this.activeListeningExamId = null
      this.viewMode = 'shelf'
    },

    openReadingPassage(passageId: string): void {
      this.activeListeningExamId = null
      this.activeReadingPassageId = passageId
    },

    closeReadingPassage(): void {
      this.activeReadingPassageId = null
      void this.refreshActiveBook()
    },

    openListeningExam(materialId: string): void {
      this.activeReadingPassageId = null
      this.activeListeningExamId = materialId
    },

    closeListeningExam(): void {
      this.activeListeningExamId = null
      void this.refreshActiveBook()
    },

    handoffToWriting(task: BookWritingTask): void {
      this.pendingWritingTask = task
      useAppStore().navigate('writing')
    },

    clearPendingWritingTask(): void {
      this.pendingWritingTask = null
    },

    handoffToSpeaking(set: BookSpeakingSet): void {
      this.pendingSpeakingSet = set
      useAppStore().navigate('speaking')
    },

    clearPendingSpeakingSet(): void {
      this.pendingSpeakingSet = null
    },
  },
})
