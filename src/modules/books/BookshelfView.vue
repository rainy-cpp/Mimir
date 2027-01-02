<script setup lang="ts">
/**
 * 题库一级页面：可视化书架（BookshelfView）。
 * - 每本已导入的真题以立体精装书封面陈列在书架上，支持封面图或雅致排版封面；
 * - 点击任意书本进入二级「书本页面」浏览听、读、写、说真题；
 * - 书架末尾提供「导入新书本」卡槽，顶部按钮同样支持一键干跑校验并导入。
 */
import { computed, ref } from 'vue'
import {
  AlertTriangle,
  ArrowDownAZ,
  BookOpen,
  Clock,
  FolderPlus,
  Headphones,
  Library,
  LoaderCircle,
  Mic,
  PenLine,
  Plus,
  Trash2,
  X,
} from 'lucide-vue-next'
import PageHeader from '@/components/PageHeader.vue'
import { toAudioUrl } from '@/api/audio'
import { pickBookFolder } from '@/api/dialog'
import { EXAM_CATEGORIES, examBadgeForBook, useBooksStore } from '@/stores/books'
import type { BookSummary } from '@/types/books'

const emit = defineEmits<{
  (e: 'open-book', bookId: string): void
}>()

const books = useBooksStore()
const confirmDeleteId = ref<string | null>(null)

const COVER_THEMES = [
  'cover--navy',
  'cover--emerald',
  'cover--burgundy',
  'cover--indigo',
  'cover--slate',
] as const

function coverThemeClass(book: BookSummary, index: number): string {
  let hash = index
  for (let i = 0; i < book.id.length; i += 1) {
    hash = (hash * 31 + book.id.charCodeAt(i)) >>> 0
  }
  return COVER_THEMES[hash % COVER_THEMES.length] ?? COVER_THEMES[0]
}

function sourceBadge(book: BookSummary): string {
  return examBadgeForBook(book)
}

const displayedBooks = computed(() =>
  books.getFilteredSortedBooks(books.examFilter, books.sortMode),
)

/** 将书本按每行 4 本拆分成书架层，营造真实分层书架视觉。 */
const shelfRows = computed<Array<{ books: BookSummary[]; isLast: boolean }>>(() => {
  const list = displayedBooks.value
  if (list.length === 0) return []
  const perRow = 4
  const rows: Array<{ books: BookSummary[]; isLast: boolean }> = []
  for (let i = 0; i < list.length; i += perRow) {
    rows.push({
      books: list.slice(i, i + perRow),
      isLast: i + perRow >= list.length,
    })
  }
  return rows
})

async function handleImportFolder(): Promise<void> {
  const folder = await pickBookFolder()
  if (!folder) return
  await books.validateAndImport(folder)
}

async function handleDeleteBook(bookId: string): Promise<void> {
  if (confirmDeleteId.value !== bookId) {
    confirmDeleteId.value = bookId
    return
  }
  confirmDeleteId.value = null
  await books.removeBook(bookId)
}
</script>

<template>
  <div class="shelf-page">
    <PageHeader
      eyebrow=""
      title="题库书架"
      subtitle="点选一本真题集进入书本页面，按套题练习听、读、写、说。"
    >
      <template #actions>
        <span v-if="books.books.length > 0" class="shelf-count tabular-nums">
          共 {{ books.books.length }} 本书
        </span>
        <button
          type="button"
          class="shelf-import-btn"
          :disabled="books.importing"
          @click="handleImportFolder"
        >
          <LoaderCircle v-if="books.importing" :size="15" class="spin" aria-hidden="true" />
          <FolderPlus v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
          {{ books.importing ? '正在校验导入…' : '导入题库文件夹' }}
        </button>
      </template>
    </PageHeader>

    <!-- 干跑校验失败明细 -->
    <section v-if="books.lastDryRun && !books.lastDryRun.ok" class="shelf-error-box" role="alert">
      <div class="shelf-error-box__head">
        <span class="shelf-error-box__title">
          <AlertTriangle :size="15" aria-hidden="true" />
          导入前校验未通过（数据库未做任何写入）
        </span>
        <button
          type="button"
          class="shelf-icon-btn"
          aria-label="关闭错误提示"
          @click="books.lastDryRun = null"
        >
          <X :size="14" />
        </button>
      </div>
      <ul class="shelf-error-list">
        <li v-for="(err, idx) in books.lastDryRun.errors.slice(0, 8)" :key="idx">
          <code>{{ err.file }}</code> · <code>{{ err.field }}</code>：{{ err.message }}
        </li>
      </ul>
    </section>

    <!-- 加载中 / 报错 / 空书架 -->
    <div v-if="books.loading && !books.loaded" class="shelf-state">
      <LoaderCircle :size="22" class="spin" />
      <p>正在整理书架…</p>
    </div>

    <div v-else-if="books.error" class="shelf-state">
      <AlertTriangle :size="22" />
      <p>{{ books.error }}</p>
      <button type="button" class="shelf-secondary-btn" @click="books.loadBooks(true)">重试</button>
    </div>

    <div v-else-if="books.books.length === 0" class="shelf-state">
      <div class="shelf-state__icon">
        <Library :size="28" :stroke-width="1.6" />
      </div>
      <h2 class="font-editorial">书架还是空的</h2>
      <p>
        选择一个包含 <code>book.md</code> 及 <code>listening/</code>、<code>reading/</code>、
        <code>writing/</code>、<code>speaking/</code> 的 Markdown 真题文件夹即可上架。
      </p>
      <button type="button" class="shelf-import-btn" @click="handleImportFolder">
        <FolderPlus :size="15" />
        导入第一本题库
      </button>
    </div>

    <!-- 考试分类 + 排序工具条 -->
    <div v-if="books.books.length > 0" class="shelf-controls">
      <div class="exam-pills" role="tablist" aria-label="按考试类型筛选">
        <button
          v-for="cat in EXAM_CATEGORIES"
          :key="cat.id"
          type="button"
          role="tab"
          class="exam-pill"
          :class="{ 'is-active': books.examFilter === cat.id }"
          :aria-selected="books.examFilter === cat.id"
          @click="books.setExamFilter(cat.id)"
        >
          <span>{{ cat.shortLabel }}</span>
          <span class="exam-pill__count tabular-nums">{{ books.examCounts[cat.id] }}</span>
        </button>
      </div>

      <div class="sort-segment" role="radiogroup" aria-label="书架排序">
        <button
          type="button"
          role="radio"
          class="sort-btn"
          :class="{ 'is-active': books.sortMode === 'default' }"
          :aria-checked="books.sortMode === 'default'"
          @click="books.setSortMode('default')"
        >
          <ArrowDownAZ :size="13" />
          默认排序
        </button>
        <button
          type="button"
          role="radio"
          class="sort-btn"
          :class="{ 'is-active': books.sortMode === 'recent' }"
          :aria-checked="books.sortMode === 'recent'"
          @click="books.setSortMode('recent')"
        >
          <Clock :size="13" />
          最近打开
        </button>
      </div>
    </div>

    <!-- 分层书架主体 -->
    <div v-if="books.books.length > 0 && displayedBooks.length === 0" class="shelf-state">
      <div class="shelf-state__icon">
        <Library :size="26" :stroke-width="1.6" />
      </div>
      <h2 class="font-editorial">该考试分类下还没有课本</h2>
      <p>可以切换其他考试分类，或直接导入该考试的 Markdown 题库文件夹。</p>
      <button type="button" class="shelf-import-btn" @click="handleImportFolder">
        <FolderPlus :size="15" />
        导入题库文件夹
      </button>
    </div>

    <div v-else-if="books.books.length > 0" class="bookcase" aria-label="真题书架">
      <section v-for="(row, rowIdx) in shelfRows" :key="rowIdx" class="shelf-tier">
        <div class="shelf-row">
          <article
            v-for="(book, colIdx) in row.books"
            :key="book.id"
            class="book-volume"
            :class="[
              coverThemeClass(book, rowIdx * 4 + colIdx),
              { 'is-recent': book.id === books.activeBookId },
            ]"
            role="button"
            tabindex="0"
            :aria-label="`打开《${book.title}》`"
            @click="emit('open-book', book.id)"
            @keydown.enter.prevent="emit('open-book', book.id)"
          >
            <!-- 左侧书脊与右侧纸页厚度装饰 -->
            <span class="book-spine" aria-hidden="true" />
            <span class="book-pages" aria-hidden="true" />

            <!-- 可选自定义封面图 -->
            <img
              v-if="book.coverPath"
              class="book-cover-img"
              :src="toAudioUrl(book.coverPath)"
              :alt="book.title"
            />

            <div class="book-face">
              <div class="book-face__top">
                <span class="book-foil">{{ sourceBadge(book) }}</span>
                <button
                  type="button"
                  class="book-del"
                  :class="{ 'is-confirm': confirmDeleteId === book.id }"
                  :title="confirmDeleteId === book.id ? '再次点击确认删除' : '移出书架'"
                  @click.stop="handleDeleteBook(book.id)"
                >
                  <Trash2 :size="12" />
                  <span v-if="confirmDeleteId === book.id">确认</span>
                </button>
              </div>

              <div class="book-face__center">
                <span class="book-rule" aria-hidden="true" />
                <h2 class="book-title font-editorial">{{ book.title }}</h2>
                <p v-if="book.description" class="book-desc">{{ book.description }}</p>
              </div>

              <div class="book-face__stats tabular-nums">
                <span title="听力"><Headphones :size="11" /> {{ book.listeningCount }}</span>
                <span title="阅读"><BookOpen :size="11" /> {{ book.readingCount }}</span>
                <span title="写作"><PenLine :size="11" /> {{ book.writingCount }}</span>
                <span title="口语"><Mic :size="11" /> {{ book.speakingCount }}</span>
              </div>
            </div>
          </article>

          <!-- 最后一行附带「上架新书」书本槽位 -->
          <button
            v-if="row.isLast"
            type="button"
            class="book-add-slot"
            :disabled="books.importing"
            @click="handleImportFolder"
          >
            <span class="book-add-slot__icon">
              <LoaderCircle v-if="books.importing" :size="20" class="spin" />
              <Plus v-else :size="22" :stroke-width="1.8" />
            </span>
            <strong>导入新书本</strong>
            <span>选择 Markdown 题库目录</span>
          </button>
        </div>

        <!-- 书架隔板 -->
        <div class="shelf-ledge" aria-hidden="true" />
      </section>
    </div>
  </div>
</template>

<style scoped>
.shelf-page {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  padding-bottom: 36px;
}

.shelf-count {
  display: inline-flex;
  align-items: center;
  height: 34px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.shelf-import-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 36px;
  padding: 0 14px;
  border-radius: 999px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 12px;
  font-weight: 600;
  transition:
    opacity 0.16s ease,
    transform 0.16s ease;
}

.shelf-import-btn:hover:not(:disabled) {
  opacity: 0.92;
  transform: translateY(-1px);
}

.shelf-import-btn:disabled {
  opacity: 0.6;
  cursor: wait;
}

.shelf-secondary-btn {
  height: 34px;
  padding: 0 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.shelf-error-box {
  padding: 12px 14px;
  border: 1px solid color-mix(in srgb, #e11d48 35%, var(--border-subtle));
  border-radius: 16px;
  background: color-mix(in srgb, #e11d48 6%, var(--bg-surface));
}

.shelf-error-box__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 6px;
}

.shelf-error-box__title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: #be123c;
  font-size: 12px;
  font-weight: 700;
}

.shelf-error-list {
  margin: 0;
  padding-left: 18px;
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.65;
}

.shelf-icon-btn {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 8px;
  color: var(--text-muted);
}

.shelf-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 56px 20px;
  border: 1px dashed var(--border-subtle);
  border-radius: 22px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  text-align: center;
}

.shelf-state__icon {
  display: grid;
  place-items: center;
  width: 56px;
  height: 56px;
  border-radius: 16px;
  background: var(--accent-soft);
  color: var(--accent);
}

.shelf-state h2 {
  margin: 0;
  color: var(--text-primary);
  font-size: 20px;
}

.shelf-state p {
  max-width: 460px;
  margin: 0;
  font-size: 13px;
  line-height: 1.6;
}

/* Exam & Sort controls */
.shelf-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.exam-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.exam-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 11px;
  border-radius: 999px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.exam-pill:hover:not(.is-active) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.exam-pill.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.exam-pill__count {
  font-size: 10.5px;
  opacity: 0.78;
}

.sort-segment {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.sort-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 10px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
}

.sort-btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

/* Bookcase & Tiers */
.bookcase {
  display: flex;
  flex-direction: column;
  gap: 28px;
  padding-top: 6px;
}

.shelf-tier {
  display: flex;
  flex-direction: column;
}

.shelf-row {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(190px, 220px));
  gap: 22px 24px;
  padding: 0 18px;
  align-items: end;
}

.shelf-ledge {
  height: 14px;
  margin-top: 2px;
  border-radius: 6px 6px 12px 12px;
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
}

/* Physical Book Volume */
.book-volume {
  position: relative;
  aspect-ratio: 3 / 4.05;
  border: 1px solid rgba(255, 255, 255, 0.14);
  border-radius: 5px 14px 14px 5px;
  overflow: hidden;
  cursor: pointer;
  color: #f8fafc;
  transition:
    transform 0.15s ease,
    border-color 0.15s ease;
}

.book-volume:hover {
  transform: translateY(-4px);
  border-color: rgba(255, 255, 255, 0.32);
}

.book-volume:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 3px;
}

/* Curated academic book cover palettes */
.cover--navy {
  background: linear-gradient(155deg, #172554 0%, #1e3a8a 52%, #0f172a 100%);
}

.cover--emerald {
  background: linear-gradient(155deg, #064e3b 0%, #0f766e 52%, #022c22 100%);
}

.cover--burgundy {
  background: linear-gradient(155deg, #6b1d2f 0%, #881337 52%, #3b0a17 100%);
}

.cover--indigo {
  background: linear-gradient(155deg, #312e81 0%, #4338ca 52%, #1e1b4b 100%);
}

.cover--slate {
  background: linear-gradient(155deg, #1e293b 0%, #334155 52%, #0f172a 100%);
}

.book-spine {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  width: 14px;
  z-index: 2;
  background: linear-gradient(
    90deg,
    rgba(255, 255, 255, 0.22) 0%,
    rgba(0, 0, 0, 0.24) 45%,
    rgba(255, 255, 255, 0.12) 78%,
    rgba(0, 0, 0, 0.18) 100%
  );
}

.book-pages {
  position: absolute;
  top: 5px;
  right: 0;
  bottom: 5px;
  width: 5px;
  z-index: 2;
  border-radius: 0 4px 4px 0;
  background: repeating-linear-gradient(
    90deg,
    rgba(248, 250, 252, 0.65) 0 1px,
    rgba(148, 163, 184, 0.35) 1px 2px
  );
}

.book-cover-img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  opacity: 0.26;
}

.book-face {
  position: relative;
  z-index: 3;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  height: 100%;
  padding: 14px 16px 14px 24px;
}

.book-face__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.book-foil {
  padding: 2px 7px;
  border: 1px solid rgba(253, 230, 138, 0.35);
  border-radius: 999px;
  background: rgba(253, 230, 138, 0.12);
  color: #fde68a;
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.08em;
}

.book-del {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 3px 6px;
  border-radius: 999px;
  color: rgba(248, 250, 252, 0.55);
  font-size: 10.5px;
  transition:
    background-color 0.15s ease,
    color 0.15s ease;
}

.book-del:hover,
.book-del.is-confirm {
  background: rgba(244, 63, 94, 0.28);
  color: #ffe4e6;
}

.book-face__center {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: auto 0;
}

.book-rule {
  width: 28px;
  height: 2px;
  border-radius: 999px;
  background: rgba(253, 230, 138, 0.72);
}

.book-title {
  margin: 0;
  font-size: 21px;
  font-weight: 700;
  line-height: 1.25;
  color: #ffffff;
}

.book-desc {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.5;
  color: rgba(226, 232, 240, 0.8);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.book-face__stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 4px;
  padding-top: 9px;
  border-top: 1px solid rgba(255, 255, 255, 0.14);
  font-size: 10.5px;
  font-weight: 600;
  color: rgba(241, 245, 249, 0.88);
}

.book-face__stats span {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

/* Add Book Slot */
.book-add-slot {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  aspect-ratio: 3 / 4.05;
  padding: 18px;
  border: 1.5px dashed var(--border-strong);
  border-radius: 6px 14px 14px 6px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  text-align: center;
  transition:
    border-color 0.15s ease,
    background-color 0.15s ease,
    transform 0.15s ease;
}

.book-add-slot:hover:not(:disabled) {
  transform: translateY(-4px);
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.book-add-slot__icon {
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.book-add-slot:hover:not(:disabled) .book-add-slot__icon {
  background: var(--bg-surface);
}

.book-add-slot strong {
  font-size: 14px;
  color: var(--text-primary);
}

.book-add-slot span {
  font-size: 11.5px;
  color: var(--text-muted);
}

.spin {
  animation: spin 0.9s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
