<script setup lang="ts">
/**
 * 居中悬浮题库书架小界面（样式与尺寸完全对齐 SettingsModal）：
 * - 点击顶部课本切换胶囊（如「剑桥雅思 4」）弹出；
 * - 左侧按考试分类筛选（全部考试 / 雅思 / 托福 / 四级 / 六级 / 考研 / 其他）；
 * - 右侧为立体分层书架，支持「默认排序（自然序号）」与「最近打开」两种排序切换、搜索与一键导入。
 */
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import {
  ArrowDownAZ,
  ArrowUpRight,
  BookOpen,
  Check,
  Clock,
  FolderPlus,
  GraduationCap,
  Headphones,
  Library,
  LoaderCircle,
  Mic,
  PenLine,
  Plus,
  Search,
  Trash2,
  X,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { pickBookFolder } from '@/api/dialog'
import { useBookshelfModal } from '@/composables/useBookshelfModal'
import { useAppStore } from '@/stores/app'
import {
  EXAM_CATEGORIES,
  examBadgeForBook,
  useBooksStore,
  type BookshelfSortMode,
  type ExamCategoryId,
} from '@/stores/books'
import type { BookSummary } from '@/types/books'

const app = useAppStore()
const books = useBooksStore()
const modal = useBookshelfModal()

const panelRef = ref<HTMLElement | null>(null)
const bodyRef = ref<HTMLElement | null>(null)
const query = ref('')
const confirmDeleteId = ref<string | null>(null)

const COVER_THEMES = [
  'cover--navy',
  'cover--emerald',
  'cover--burgundy',
  'cover--indigo',
  'cover--slate',
] as const

const currentCategory = computed(
  () => EXAM_CATEGORIES.find((c) => c.id === books.examFilter) ?? EXAM_CATEGORIES[0]!,
)

const visibleBooks = computed(() =>
  books.getFilteredSortedBooks(books.examFilter, books.sortMode, query.value),
)

const shelfRows = computed<Array<{ books: BookSummary[]; isLast: boolean }>>(() => {
  const list = visibleBooks.value
  if (list.length === 0) return []
  const perRow = 3
  const rows: Array<{ books: BookSummary[]; isLast: boolean }> = []
  for (let i = 0; i < list.length; i += perRow) {
    rows.push({
      books: list.slice(i, i + perRow),
      isLast: i + perRow >= list.length,
    })
  }
  return rows
})

function coverThemeClass(book: BookSummary, index: number): string {
  let hash = index
  for (let i = 0; i < book.id.length; i += 1) {
    hash = (hash * 31 + book.id.charCodeAt(i)) >>> 0
  }
  return COVER_THEMES[hash % COVER_THEMES.length] ?? COVER_THEMES[0]
}

function formatLastOpened(bookId: string): string {
  const ts = books.lastOpenedMap[bookId]
  if (!ts) return ''
  const diffMin = Math.floor((Date.now() - ts) / 60000)
  if (diffMin < 1) return '刚刚打开'
  if (diffMin < 60) return `${diffMin} 分钟前`
  const diffHour = Math.floor(diffMin / 60)
  if (diffHour < 24) return `${diffHour} 小时前`
  const diffDay = Math.floor(diffHour / 24)
  return `${diffDay} 天前`
}

function selectCategory(id: ExamCategoryId): void {
  books.setExamFilter(id)
  confirmDeleteId.value = null
  void nextTick(() => {
    bodyRef.value?.scrollTo({ top: 0, behavior: 'auto' })
  })
}

function selectSort(mode: BookshelfSortMode): void {
  books.setSortMode(mode)
}

async function handlePickBook(book: BookSummary): Promise<void> {
  confirmDeleteId.value = null
  if (app.route === 'books') {
    await books.openBook(book.id)
  } else {
    await books.selectBook(book.id, true)
  }
  if (books.detailError) {
    app.toast('error', books.detailError)
  }
  modal.closeBookshelfModal()
}

async function handleImport(): Promise<void> {
  const folder = await pickBookFolder()
  if (!folder) return
  const imported = await books.validateAndImport(folder)
  if (imported) {
    modal.closeBookshelfModal()
  }
}

async function handleDelete(bookId: string): Promise<void> {
  if (confirmDeleteId.value !== bookId) {
    confirmDeleteId.value = bookId
    return
  }
  confirmDeleteId.value = null
  await books.removeBook(bookId)
}

function goBooksDetail(): void {
  if (books.activeBookId) {
    void books.openBook(books.activeBookId)
  }
  modal.closeBookshelfModal()
  app.navigate('books')
}

function onKeydown(event: KeyboardEvent): void {
  if (!modal.open.value || event.defaultPrevented) return
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    modal.closeBookshelfModal()
  }
}

let engaged = false
let previousFocus: HTMLElement | null = null

async function activate(): Promise<void> {
  if (engaged) return
  engaged = true
  previousFocus =
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  if (typeof document !== 'undefined') document.body.classList.add('modal-open')
  if (typeof window !== 'undefined') window.addEventListener('keydown', onKeydown)
  if (!books.loaded && !books.loading) void books.loadBooks()
  await nextTick()
  panelRef.value?.focus()
}

function deactivate(): void {
  if (!engaged) return
  engaged = false
  if (typeof window !== 'undefined') window.removeEventListener('keydown', onKeydown)
  if (typeof document !== 'undefined') document.body.classList.remove('modal-open')
  confirmDeleteId.value = null
  const target = previousFocus
  previousFocus = null
  void nextTick(() => {
    if (target && document.contains(target)) target.focus()
  })
}

watch(
  () => modal.open.value,
  (isOpen) => {
    if (isOpen) void activate()
    else deactivate()
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  deactivate()
})
</script>

<template>
  <Teleport to="body">
    <Transition name="bookshelf-modal">
      <div v-if="modal.open.value" class="bm-layer">
        <div class="bm-backdrop" aria-hidden="true" @click="modal.closeBookshelfModal()"></div>
        <div class="bm-wrap" @click.self="modal.closeBookshelfModal()">
          <section
            ref="panelRef"
            class="bm-panel"
            role="dialog"
            aria-modal="true"
            aria-label="选择课本与题库书架"
            tabindex="-1"
            data-testid="bookshelf-modal"
          >
            <!-- 左侧考试分类栏（对齐 SettingsModal） -->
            <aside class="bm-nav" aria-label="考试分类">
              <div class="bm-nav__head">
                <span class="bm-nav__title">题库书架</span>
                <button
                  type="button"
                  class="bm-close bm-close--mobile"
                  aria-label="关闭书架"
                  title="关闭（Esc）"
                  @click="modal.closeBookshelfModal()"
                >
                  <X :size="17" :stroke-width="1.75" aria-hidden="true" />
                </button>
              </div>

              <div class="bm-nav__group">
                <p class="bm-nav__group-title">考试类型</p>
                <nav class="bm-nav__list">
                  <button
                    v-for="cat in EXAM_CATEGORIES"
                    :key="cat.id"
                    type="button"
                    class="bm-nav__item"
                    :class="{ 'is-active': books.examFilter === cat.id }"
                    :aria-current="books.examFilter === cat.id ? 'page' : undefined"
                    @click="selectCategory(cat.id)"
                  >
                    <GraduationCap
                      v-if="cat.id !== 'all'"
                      :size="14"
                      :stroke-width="1.75"
                      aria-hidden="true"
                    />
                    <Library v-else :size="14" :stroke-width="1.75" aria-hidden="true" />
                    <span class="bm-nav__label">{{ cat.label }}</span>
                    <span class="bm-nav__count tabular-nums">{{ books.examCounts[cat.id] }}</span>
                  </button>
                </nav>
              </div>
            </aside>

            <!-- 右侧书架主体 -->
            <div class="bm-main">
              <header class="bm-main__head">
                <div class="bm-main__title-group">
                  <h2 class="bm-main__title">{{ currentCategory.label }}</h2>
                  <div class="bm-sort" role="radiogroup" aria-label="书架排序方式">
                    <button
                      type="button"
                      role="radio"
                      class="bm-sort__btn"
                      :class="{ 'is-active': books.sortMode === 'default' }"
                      :aria-checked="books.sortMode === 'default'"
                      @click="selectSort('default')"
                    >
                      <ArrowDownAZ :size="12" />
                      默认排序
                    </button>
                    <button
                      type="button"
                      role="radio"
                      class="bm-sort__btn"
                      :class="{ 'is-active': books.sortMode === 'recent' }"
                      :aria-checked="books.sortMode === 'recent'"
                      @click="selectSort('recent')"
                    >
                      <Clock :size="12" />
                      最近打开
                    </button>
                  </div>
                </div>

                <div class="bm-head__right">
                  <label class="bm-search">
                    <Search :size="13" aria-hidden="true" />
                    <input
                      v-model="query"
                      type="text"
                      placeholder="搜索课本…"
                      aria-label="搜索课本"
                    />
                  </label>
                  <button
                    type="button"
                    class="bm-close bm-close--desktop"
                    aria-label="关闭书架"
                    title="关闭（Esc）"
                    @click="modal.closeBookshelfModal()"
                  >
                    <X :size="16" :stroke-width="1.75" aria-hidden="true" />
                  </button>
                </div>
              </header>

              <div ref="bodyRef" class="bm-body scroll-soft">
                <div v-if="books.loading && !books.loaded" class="bm-empty">
                  <LoaderCircle :size="20" class="spin" />
                  <p>正在整理书架…</p>
                </div>

                <div v-else-if="visibleBooks.length === 0" class="bm-empty">
                  <div class="bm-empty__icon">
                    <Library :size="24" :stroke-width="1.6" />
                  </div>
                  <strong>
                    {{
                      query.trim()
                        ? `没有找到包含「${query.trim()}」的课本`
                        : `「${currentCategory.label}」分类下还没有课本`
                    }}
                  </strong>
                  <p>
                    你可以直接导入该考试的 Markdown 题库文件夹（支持雅思、托福、四六级、考研等）。
                  </p>
                  <button
                    type="button"
                    class="btn btn-primary btn-sm"
                    :disabled="books.importing"
                    @click="handleImport"
                  >
                    <FolderPlus :size="14" />
                    {{ books.importing ? '正在导入…' : '导入题库文件夹' }}
                  </button>
                </div>

                <div v-else class="bm-bookcase">
                  <section v-for="(row, rowIdx) in shelfRows" :key="rowIdx" class="bm-tier">
                    <div class="bm-row">
                      <article
                        v-for="(book, colIdx) in row.books"
                        :key="book.id"
                        class="bm-book"
                        :class="[
                          coverThemeClass(book, rowIdx * 3 + colIdx),
                          { 'is-active': book.id === books.activeBookId },
                        ]"
                        role="button"
                        tabindex="0"
                        :aria-label="`选择《${book.title}》`"
                        @click="handlePickBook(book)"
                        @keydown.enter.prevent="handlePickBook(book)"
                      >
                        <span class="bm-spine" aria-hidden="true" />
                        <span class="bm-pages" aria-hidden="true" />
                        <img
                          v-if="book.coverPath"
                          class="bm-cover-img"
                          :src="toAudioUrl(book.coverPath)"
                          :alt="book.title"
                        />

                        <div class="bm-face">
                          <div class="bm-face__top">
                            <span class="bm-foil">{{ examBadgeForBook(book) }}</span>
                            <div class="bm-face__top-right">
                              <span v-if="book.id === books.activeBookId" class="bm-active-tag">
                                <Check :size="10" :stroke-width="3" /> 当前
                              </span>
                              <button
                                type="button"
                                class="bm-del"
                                :class="{ 'is-confirm': confirmDeleteId === book.id }"
                                :title="
                                  confirmDeleteId === book.id ? '再次点击确认删除' : '移出书架'
                                "
                                @click.stop="handleDelete(book.id)"
                              >
                                <Trash2 :size="11" />
                                <span v-if="confirmDeleteId === book.id">删?</span>
                              </button>
                            </div>
                          </div>

                          <div class="bm-face__center">
                            <span class="bm-rule" aria-hidden="true" />
                            <h3 class="bm-title font-editorial">{{ book.title }}</h3>
                            <p v-if="book.description" class="bm-desc">{{ book.description }}</p>
                            <span
                              v-if="books.sortMode === 'recent' && formatLastOpened(book.id)"
                              class="bm-recent-hint"
                            >
                              <Clock :size="10" /> {{ formatLastOpened(book.id) }}
                            </span>
                          </div>

                          <div class="bm-face__stats tabular-nums">
                            <span title="听力"
                              ><Headphones :size="10" /> {{ book.listeningCount }}</span
                            >
                            <span title="阅读"
                              ><BookOpen :size="10" /> {{ book.readingCount }}</span
                            >
                            <span title="写作"><PenLine :size="10" /> {{ book.writingCount }}</span>
                            <span title="口语"><Mic :size="10" /> {{ book.speakingCount }}</span>
                          </div>
                        </div>
                      </article>

                      <button
                        v-if="row.isLast && !query.trim()"
                        type="button"
                        class="bm-add-slot"
                        :disabled="books.importing"
                        @click="handleImport"
                      >
                        <LoaderCircle v-if="books.importing" :size="18" class="spin" />
                        <Plus v-else :size="20" :stroke-width="1.8" />
                        <strong>导入新课本</strong>
                        <span>支持雅思 / 托福 / 四六级</span>
                      </button>
                    </div>
                    <div class="bm-ledge" aria-hidden="true" />
                  </section>
                </div>
              </div>

              <footer class="bm-foot">
                <span class="bm-foot__meta tabular-nums">
                  当前：{{ books.activeBook?.title ?? '未选择' }} · 共 {{ books.books.length }} 本
                </span>
                <div class="bm-foot__actions">
                  <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    :disabled="books.importing"
                    @click="handleImport"
                  >
                    <FolderPlus :size="13" />
                    导入题库
                  </button>
                  <button
                    v-if="app.route !== 'books' && books.activeBook"
                    type="button"
                    class="btn btn-secondary btn-sm"
                    @click="goBooksDetail"
                  >
                    进入书本页
                    <ArrowUpRight :size="13" />
                  </button>
                  <button
                    type="button"
                    class="btn btn-primary btn-sm"
                    @click="modal.closeBookshelfModal()"
                  >
                    完成
                  </button>
                </div>
              </footer>
            </div>
          </section>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.bm-layer {
  position: fixed;
  inset: 0;
  z-index: 70;
}

.bm-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
}

:global(.dark) .bm-backdrop {
  background: rgba(0, 0, 0, 0.62);
}

.bm-wrap {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: flex-end;
  justify-content: center;
  width: 100%;
  height: 100%;
}

.bm-panel {
  position: relative;
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 88dvh;
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-xl) var(--ui-radius-xl) 0 0;
  background: var(--bg-canvas);
  color: var(--text-primary);
  outline: none;
}

/* 左侧导航（复刻 SettingsModal） */
.bm-nav {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px 12px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.bm-nav__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.bm-nav__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.015em;
}

.bm-nav__group {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.bm-nav__group-title {
  display: none;
  margin: 0 0 2px;
  padding: 0 10px;
  color: var(--text-faint);
  font-size: 11px;
  font-weight: 700;
}

.bm-nav__list {
  display: flex;
  gap: 4px;
  overflow-x: auto;
  scrollbar-width: none;
}

.bm-nav__list::-webkit-scrollbar {
  display: none;
}

.bm-nav__item {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 7px;
  height: 32px;
  padding: 0 11px;
  border-radius: 999px;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  white-space: nowrap;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.bm-nav__item:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.bm-nav__item.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.bm-nav__label {
  flex: 1;
  text-align: left;
}

.bm-nav__count {
  font-size: 10.5px;
  opacity: 0.72;
}

/* 右侧主体 */
.bm-main {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--bg-surface);
}

.bm-main__head {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-height: 52px;
  padding: 10px 18px;
  border-bottom: 1px solid var(--border-subtle);
}

.bm-main__title-group,
.bm-head__right {
  display: flex;
  align-items: center;
  gap: 10px;
}

.bm-main__title {
  margin: 0;
  font-size: 14.5px;
  font-weight: 600;
  color: var(--text-primary);
}

.bm-sort {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.bm-sort__btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 9px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
}

.bm-sort__btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.bm-search {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-muted);
}

.bm-search input {
  width: 116px;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--text-primary);
  font-size: 12px;
}

.bm-close {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  color: var(--text-muted);
}

.bm-close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.bm-close--desktop {
  display: none;
}

.bm-body {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 18px 20px 22px;
}

.bm-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  min-height: 260px;
  text-align: center;
  color: var(--text-secondary);
}

.bm-empty__icon {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border-radius: 14px;
  background: var(--accent-soft);
  color: var(--accent);
}

.bm-empty p {
  max-width: 340px;
  margin: 0;
  font-size: 12.5px;
  color: var(--text-muted);
}

/* 弹窗内分层书架 */
.bm-bookcase {
  display: flex;
  flex-direction: column;
  gap: 22px;
}

.bm-tier {
  display: flex;
  flex-direction: column;
}

.bm-row {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(156px, 1fr));
  gap: 16px;
  padding: 0 6px;
  align-items: end;
}

.bm-ledge {
  height: 11px;
  margin-top: 2px;
  border-radius: 5px 5px 10px 10px;
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
}

.bm-book {
  position: relative;
  aspect-ratio: 3 / 3.95;
  border: 1px solid rgba(255, 255, 255, 0.14);
  border-radius: 5px 12px 12px 5px;
  overflow: hidden;
  cursor: pointer;
  color: #f8fafc;
  transition:
    transform 0.15s ease,
    border-color 0.15s ease;
}

.bm-book:hover {
  transform: translateY(-4px);
  border-color: rgba(255, 255, 255, 0.32);
}

.bm-book.is-active {
  outline: 2.5px solid var(--accent);
  outline-offset: 2px;
}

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

.bm-spine {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  width: 11px;
  z-index: 2;
  background: linear-gradient(
    90deg,
    rgba(255, 255, 255, 0.22) 0%,
    rgba(0, 0, 0, 0.24) 48%,
    rgba(255, 255, 255, 0.1) 80%,
    rgba(0, 0, 0, 0.18) 100%
  );
}

.bm-pages {
  position: absolute;
  top: 4px;
  right: 0;
  bottom: 4px;
  width: 4px;
  z-index: 2;
  background: repeating-linear-gradient(
    90deg,
    rgba(248, 250, 252, 0.65) 0 1px,
    rgba(148, 163, 184, 0.35) 1px 2px
  );
}

.bm-cover-img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  opacity: 0.24;
}

.bm-face {
  position: relative;
  z-index: 3;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  height: 100%;
  padding: 11px 12px 11px 19px;
}

.bm-face__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 4px;
}

.bm-face__top-right {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

.bm-foil {
  padding: 1px 6px;
  border: 1px solid rgba(253, 230, 138, 0.35);
  border-radius: 999px;
  background: rgba(253, 230, 138, 0.12);
  color: #fde68a;
  font-size: 8px;
  font-weight: 700;
  letter-spacing: 0.06em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 95px;
}

.bm-active-tag {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 1px 5px;
  border-radius: 999px;
  background: #fde68a;
  color: #0f172a;
  font-size: 9px;
  font-weight: 800;
}

.bm-del {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px 4px;
  border-radius: 999px;
  color: rgba(248, 250, 252, 0.5);
  font-size: 9.5px;
}

.bm-del:hover,
.bm-del.is-confirm {
  background: rgba(244, 63, 94, 0.32);
  color: #ffe4e6;
}

.bm-face__center {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: auto 0;
}

.bm-rule {
  width: 22px;
  height: 2px;
  border-radius: 999px;
  background: rgba(253, 230, 138, 0.72);
}

.bm-title {
  margin: 0;
  font-size: 17px;
  font-weight: 700;
  line-height: 1.25;
  color: #ffffff;
}

.bm-desc {
  margin: 0;
  font-size: 10.5px;
  line-height: 1.45;
  color: rgba(226, 232, 240, 0.78);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.bm-recent-hint {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  font-size: 9.5px;
  color: #fde68a;
}

.bm-face__stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 2px;
  padding-top: 7px;
  border-top: 1px solid rgba(255, 255, 255, 0.14);
  font-size: 9.5px;
  font-weight: 600;
  color: rgba(241, 245, 249, 0.88);
}

.bm-face__stats span {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.bm-add-slot {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  aspect-ratio: 3 / 3.95;
  padding: 12px;
  border: 1.5px dashed var(--border-strong);
  border-radius: 6px 12px 12px 6px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  text-align: center;
  transition:
    border-color 0.15s ease,
    background-color 0.15s ease,
    transform 0.15s ease;
}

.bm-add-slot:hover:not(:disabled) {
  transform: translateY(-4px);
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.bm-add-slot strong {
  font-size: 12.5px;
  color: var(--text-primary);
}

.bm-add-slot span {
  font-size: 10.5px;
  color: var(--text-muted);
}

.bm-foot {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 18px calc(12px + env(safe-area-inset-bottom));
  border-top: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.bm-foot__meta {
  color: var(--text-faint);
  font-size: 11.5px;
}

.bm-foot__actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

/* 桌面端：与 SettingsModal 一致的居中悬浮双栏小界面 */
@media (min-width: 640px) {
  .bm-wrap {
    align-items: center;
    padding: 24px;
  }

  .bm-panel {
    flex-direction: row;
    width: min(840px, 100%);
    height: min(600px, calc(100dvh - 48px));
    border-radius: 16px;
  }

  .bm-nav {
    flex: 0 0 180px;
    width: 180px;
    padding: 16px 10px;
    border-right: 1px solid var(--border-subtle);
    border-bottom: none;
  }

  .bm-nav__head {
    padding: 0 8px 4px;
  }

  .bm-nav__group-title {
    display: block;
  }

  .bm-nav__list {
    flex-direction: column;
    gap: 2px;
    overflow: visible;
  }

  .bm-nav__item {
    justify-content: flex-start;
    width: 100%;
    height: 34px;
    padding: 0 10px;
    border-radius: 10px;
  }

  .bm-nav__item.is-active {
    background: var(--accent-soft);
    color: var(--accent);
    font-weight: 600;
  }

  .bm-close--mobile {
    display: none;
  }

  .bm-close--desktop {
    display: grid;
  }

  .bm-row {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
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

<style>
.bookshelf-modal-enter-active,
.bookshelf-modal-leave-active {
  transition: opacity 0.14s ease;
}

.bookshelf-modal-enter-active .bm-panel,
.bookshelf-modal-leave-active .bm-panel {
  transition:
    transform 0.15s ease,
    opacity 0.14s ease;
}

.bookshelf-modal-enter-from,
.bookshelf-modal-leave-to {
  opacity: 0;
}

.bookshelf-modal-enter-from .bm-panel,
.bookshelf-modal-leave-to .bm-panel {
  opacity: 0;
  transform: translateY(10px) scale(0.985);
}
</style>
