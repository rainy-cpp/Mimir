<script setup lang="ts">
/**
 * 精听语料库选书 / 选 Test / 选 Part 小窗（样式对齐 BookshelfModal）：
 * - 左侧栏：题库书本列表（剑桥雅思各册等）+ 本地自导入/演示素材；
 * - 右侧栏：按 Test 1 / Test 2 / Test 3 / Test 4 分组筛选，清晰展示每个 Part 卡片（题数、句数、时长与已练进度）；
 * - 点击任意 Part 即刻切换并关闭小窗，彻底告别扁平长列表翻找。
 */
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import {
  BookOpen,
  Check,
  Clock,
  FileAudio,
  FolderOpen,
  Headphones,
  ListChecks,
  LoaderCircle,
  Search,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next'
import { getBookDetail } from '@/api/books'
import { useBooksStore } from '@/stores/books'
import type { BookDetail, BookListeningItem, BookSummary } from '@/types/books'
import type { MaterialSummary } from '@/types/core'
import { errorMessage } from '@/utils/errors'
import { formatTime } from '@/utils/format'

const STANDALONE_ID = '__standalone__'

const props = defineProps<{
  open: boolean
  materials: MaterialSummary[]
  currentMaterialId: string | null
  bookDetails: Record<string, BookDetail>
  busy?: boolean
}>()

const emit = defineEmits<{
  close: []
  select: [payload: { materialId: string; bookId: string | null; item: BookListeningItem | null }]
  delete: [materialId: string]
  importSrt: []
  importRaw: []
  'detail-loaded': [payload: { bookId: string; detail: BookDetail }]
}>()

const books = useBooksStore()
const panelRef = ref<HTMLElement | null>(null)
const bodyRef = ref<HTMLElement | null>(null)

const selectedSourceId = ref<string>(STANDALONE_ID)
const activeTestGroup = ref<string>('ALL')
const searchQuery = ref('')
const loadingDetail = ref(false)
const detailError = ref('')

let engaged = false
let previousFocus: HTMLElement | null = null

const listeningBooks = computed<BookSummary[]>(() =>
  books.getFilteredSortedBooks('all', 'default').filter((b) => b.listeningCount > 0),
)

/** 建立 materialId -> 所属 bookId 映射（基于已加载的 bookDetails）。 */
const materialToBookId = computed<Map<string, string>>(() => {
  const map = new Map<string, string>()
  for (const [bookId, detail] of Object.entries(props.bookDetails)) {
    for (const item of detail.listening) {
      map.set(item.id, bookId)
    }
  }
  return map
})

/** 已存在本地听力列表里的 material 映射，用于实时读取最新 practicedSentences。 */
const materialMap = computed<Map<string, MaterialSummary>>(() => {
  const map = new Map<string, MaterialSummary>()
  for (const m of props.materials) {
    map.set(m.id, m)
  }
  return map
})

/** 不属于任何已加载书本的本地独立素材（内置演示 / 手动导入音频等）。 */
const standaloneMaterials = computed<MaterialSummary[]>(() =>
  props.materials.filter((m) => !materialToBookId.value.has(m.id)),
)

const currentBookSummary = computed<BookSummary | null>(
  () => listeningBooks.value.find((b) => b.id === selectedSourceId.value) ?? null,
)

const currentBookDetail = computed<BookDetail | null>(() => {
  if (selectedSourceId.value === STANDALONE_ID) return null
  return props.bookDetails[selectedSourceId.value] ?? null
})

function extractTestGroup(unitLabel: string, title: string): string {
  const src = unitLabel || title
  const match = src.match(/(Test\s*\d+|Unit\s*\d+)/i)
  if (match && match[1]) {
    return match[1].replace(/\s+/g, ' ').replace(/^test/i, 'Test').replace(/^unit/i, 'Unit')
  }
  return '其他'
}

function extractPartTag(unitLabel: string, title: string): string {
  const src = unitLabel || title
  const match = src.match(/(Part\s*\d+|Section\s*\d+)/i)
  if (match && match[1]) {
    return match[1]
      .replace(/\s+/g, ' ')
      .replace(/^part/i, 'Part')
      .replace(/^section/i, 'Section')
  }
  return unitLabel || 'Listening'
}

function cleanItemTitle(item: BookListeningItem): string {
  let text = item.title.trim()
  if (item.unitLabel) {
    const escaped = item.unitLabel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    text = text.replace(new RegExp(`^${escaped}\\s*[·\\-–:]\\s*`, 'i'), '').trim()
  }
  return text || item.title
}

const testGroups = computed<string[]>(() => {
  const detail = currentBookDetail.value
  if (!detail) return []
  const seen = new Set<string>()
  const list: string[] = []
  for (const item of detail.listening) {
    const grp = extractTestGroup(item.unitLabel, item.title)
    if (!seen.has(grp)) {
      seen.add(grp)
      list.push(grp)
    }
  }
  return list.sort((a, b) => a.localeCompare(b, 'en', { numeric: true }))
})

const filteredBookItems = computed<BookListeningItem[]>(() => {
  const detail = currentBookDetail.value
  if (!detail) return []
  const kw = searchQuery.value.trim().toLowerCase()
  return detail.listening.filter((item) => {
    if (activeTestGroup.value !== 'ALL') {
      if (extractTestGroup(item.unitLabel, item.title) !== activeTestGroup.value) return false
    }
    if (kw) {
      const hay = `${item.unitLabel} ${item.title}`.toLowerCase()
      if (!hay.includes(kw)) return false
    }
    return true
  })
})

const filteredStandalone = computed<MaterialSummary[]>(() => {
  const kw = searchQuery.value.trim().toLowerCase()
  if (!kw) return standaloneMaterials.value
  return standaloneMaterials.value.filter((m) => m.title.toLowerCase().includes(kw))
})

function itemProgress(item: BookListeningItem): {
  practiced: number
  total: number
  percent: number
} {
  const live = materialMap.value.get(item.id)
  const total = Math.max(0, live?.totalSentences ?? item.totalSentences)
  const practiced = Math.min(
    total,
    Math.max(0, live?.practicedSentences ?? item.practicedSentences),
  )
  const percent = total > 0 ? Math.min(100, Math.round((practiced / total) * 100)) : 0
  return { practiced, total, percent }
}

function materialProgress(m: MaterialSummary): {
  practiced: number
  total: number
  percent: number
} {
  const total = Math.max(0, m.totalSentences)
  const practiced = Math.min(total, Math.max(0, m.practicedSentences ?? 0))
  const percent = total > 0 ? Math.min(100, Math.round((practiced / total) * 100)) : 0
  return { practiced, total, percent }
}

async function ensureDetailLoaded(bookId: string): Promise<void> {
  if (bookId === STANDALONE_ID || props.bookDetails[bookId]) {
    detailError.value = ''
    return
  }
  loadingDetail.value = true
  detailError.value = ''
  try {
    const detail = await getBookDetail(bookId)
    emit('detail-loaded', { bookId, detail })
  } catch (err) {
    detailError.value = errorMessage(err, '加载书本听力目录失败')
  } finally {
    loadingDetail.value = false
  }
}

async function selectSource(id: string): Promise<void> {
  selectedSourceId.value = id
  activeTestGroup.value = 'ALL'
  searchQuery.value = ''
  detailError.value = ''
  await ensureDetailLoaded(id)
  void nextTick(() => {
    bodyRef.value?.scrollTo({ top: 0, behavior: 'auto' })
  })
}

function pickBookItem(item: BookListeningItem): void {
  if (props.busy) return
  emit('select', {
    materialId: item.id,
    bookId: selectedSourceId.value === STANDALONE_ID ? null : selectedSourceId.value,
    item,
  })
  emit('close')
}

function pickStandalone(m: MaterialSummary): void {
  if (props.busy) return
  emit('select', { materialId: m.id, bookId: null, item: null })
  emit('close')
}

function onKeydown(event: KeyboardEvent): void {
  if (!props.open || event.defaultPrevented) return
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    emit('close')
  }
}

async function activate(): Promise<void> {
  if (engaged) return
  engaged = true
  previousFocus =
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  if (typeof document !== 'undefined') document.body.classList.add('modal-open')
  if (typeof window !== 'undefined') window.addEventListener('keydown', onKeydown)

  if (!books.loaded && !books.loading) {
    await books.loadBooks()
  }

  // 默认定位到当前精听材料所在的书本；否则定位到第一本有听力的书或本地素材
  const currentBookId = props.currentMaterialId
    ? materialToBookId.value.get(props.currentMaterialId)
    : undefined
  const defaultSource =
    currentBookId ??
    (books.activeBookId && listeningBooks.value.some((b) => b.id === books.activeBookId)
      ? books.activeBookId
      : (listeningBooks.value[0]?.id ?? STANDALONE_ID))

  selectedSourceId.value = defaultSource
  activeTestGroup.value = 'ALL'
  searchQuery.value = ''
  await ensureDetailLoaded(defaultSource)

  // 若当前精听材料就在这本书内，自动高亮并定位到对应 Test 分组
  if (props.currentMaterialId && defaultSource !== STANDALONE_ID) {
    const detail = props.bookDetails[defaultSource]
    const hit = detail?.listening.find((i) => i.id === props.currentMaterialId)
    if (hit) {
      activeTestGroup.value = extractTestGroup(hit.unitLabel, hit.title)
    }
  }

  await nextTick()
  panelRef.value?.focus()
}

function deactivate(): void {
  if (!engaged) return
  engaged = false
  if (typeof window !== 'undefined') window.removeEventListener('keydown', onKeydown)
  if (typeof document !== 'undefined') document.body.classList.remove('modal-open')
  const target = previousFocus
  previousFocus = null
  void nextTick(() => {
    if (target && document.contains(target)) target.focus()
  })
}

watch(
  () => props.open,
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
    <div v-if="open" class="lc-layer">
      <div class="lc-backdrop" aria-hidden="true" @click="emit('close')"></div>
      <div class="lc-wrap" @click.self="emit('close')">
        <section
          ref="panelRef"
          class="lc-panel"
          role="dialog"
          aria-modal="true"
          aria-label="选择精听题目与语料库"
          tabindex="-1"
          data-testid="listening-corpus-modal"
        >
          <!-- 左侧：书本与素材分组栏（对齐 BookshelfModal） -->
          <aside class="lc-nav" aria-label="题库与语料分类">
            <div class="lc-nav__head">
              <div class="lc-brand">
                <Headphones :size="15" :stroke-width="2" aria-hidden="true" />
                <span>精听语料库</span>
              </div>
              <button
                type="button"
                class="lc-close lc-close--mobile"
                aria-label="关闭语料库"
                @click="emit('close')"
              >
                <X :size="16" :stroke-width="2" aria-hidden="true" />
              </button>
            </div>

            <div class="lc-nav__scroll scroll-soft">
              <div v-if="listeningBooks.length > 0" class="lc-nav__group">
                <p class="lc-nav__group-title">真题书本 ({{ listeningBooks.length }})</p>
                <button
                  v-for="book in listeningBooks"
                  :key="book.id"
                  type="button"
                  class="lc-nav__item"
                  :class="{
                    'is-active': selectedSourceId === book.id,
                    'has-current':
                      currentMaterialId && materialToBookId.get(currentMaterialId) === book.id,
                  }"
                  @click="selectSource(book.id)"
                >
                  <BookOpen
                    :size="14"
                    :stroke-width="1.8"
                    class="lc-nav__icon"
                    aria-hidden="true"
                  />
                  <span class="lc-nav__label">{{ book.title }}</span>
                  <span class="lc-nav__count tabular-nums">{{ book.listeningCount }}</span>
                </button>
              </div>

              <div class="lc-nav__group">
                <p class="lc-nav__group-title">其他语料</p>
                <button
                  type="button"
                  class="lc-nav__item"
                  :class="{ 'is-active': selectedSourceId === STANDALONE_ID }"
                  @click="selectSource(STANDALONE_ID)"
                >
                  <FolderOpen
                    :size="14"
                    :stroke-width="1.8"
                    class="lc-nav__icon"
                    aria-hidden="true"
                  />
                  <span class="lc-nav__label">本地自定义 / 演示</span>
                  <span class="lc-nav__count tabular-nums">{{ standaloneMaterials.length }}</span>
                </button>
              </div>
            </div>

            <div class="lc-nav__foot">
              <button
                type="button"
                class="lc-import-btn"
                @click="
                  () => {
                    emit('close')
                    emit('importSrt')
                  }
                "
              >
                <Upload :size="13" :stroke-width="2" aria-hidden="true" />
                <span>导入音频 + SRT</span>
              </button>
              <button
                type="button"
                class="lc-import-btn"
                @click="
                  () => {
                    emit('close')
                    emit('importRaw')
                  }
                "
              >
                <FileAudio :size="13" :stroke-width="2" aria-hidden="true" />
                <span>导入裸音频</span>
              </button>
            </div>
          </aside>

          <!-- 右侧：Test 分组筛选 + Part 题目卡片网格 -->
          <div class="lc-main">
            <header class="lc-header">
              <div class="lc-header__copy">
                <h2 class="lc-header__title">
                  {{
                    selectedSourceId === STANDALONE_ID
                      ? '本地自定义 / 演示语料'
                      : (currentBookSummary?.title ?? '真题听力')
                  }}
                </h2>
                <p class="lc-header__sub">
                  {{
                    selectedSourceId === STANDALONE_ID
                      ? '手动导入的音频字幕与内置演示素材'
                      : '先选 Test，再点选具体 Part 即可加载精听'
                  }}
                </p>
              </div>

              <div class="lc-header__actions">
                <div class="lc-search">
                  <Search :size="13" :stroke-width="2" aria-hidden="true" />
                  <input
                    v-model="searchQuery"
                    type="search"
                    class="lc-search__input"
                    placeholder="筛选标题或 Part…"
                    aria-label="筛选精听题目"
                  />
                  <button
                    v-if="searchQuery"
                    type="button"
                    class="lc-search__clear"
                    aria-label="清空搜索"
                    @click="searchQuery = ''"
                  >
                    <X :size="12" aria-hidden="true" />
                  </button>
                </div>

                <button
                  type="button"
                  class="lc-close lc-close--desktop"
                  aria-label="关闭语料库"
                  title="关闭（Esc）"
                  @click="emit('close')"
                >
                  <X :size="16" :stroke-width="2" aria-hidden="true" />
                </button>
              </div>
            </header>

            <!-- Test 1 / Test 2 / Test 3 / Test 4 分组切换条 -->
            <div
              v-if="selectedSourceId !== STANDALONE_ID && testGroups.length > 0"
              class="lc-tests"
            >
              <button
                type="button"
                class="lc-test-pill"
                :class="{ 'is-active': activeTestGroup === 'ALL' }"
                @click="activeTestGroup = 'ALL'"
              >
                全部 ({{ currentBookDetail?.listening.length ?? 0 }})
              </button>
              <button
                v-for="grp in testGroups"
                :key="grp"
                type="button"
                class="lc-test-pill"
                :class="{ 'is-active': activeTestGroup === grp }"
                @click="activeTestGroup = grp"
              >
                {{ grp }}
              </button>
            </div>

            <div ref="bodyRef" class="lc-body scroll-soft">
              <!-- 加载中 / 错误 -->
              <div v-if="loadingDetail" class="lc-state" role="status">
                <LoaderCircle :size="20" class="animate-spin" aria-hidden="true" />
                <p>正在读取书本听力目录…</p>
              </div>

              <div v-else-if="detailError" class="lc-state lc-state--err" role="alert">
                <p>{{ detailError }}</p>
                <button
                  type="button"
                  class="lc-import-btn"
                  @click="ensureDetailLoaded(selectedSourceId)"
                >
                  重试
                </button>
              </div>

              <!-- 书本 Part 卡片列表 -->
              <template v-else-if="selectedSourceId !== STANDALONE_ID">
                <div v-if="filteredBookItems.length === 0" class="lc-state">
                  <p>当前筛选下没有匹配的听力 Part。</p>
                </div>

                <div v-else class="part-grid">
                  <article
                    v-for="item in filteredBookItems"
                    :key="item.id"
                    class="part-card"
                    :class="{ 'is-active': item.id === currentMaterialId }"
                    role="button"
                    tabindex="0"
                    @click="pickBookItem(item)"
                    @keydown.enter.prevent="pickBookItem(item)"
                  >
                    <div class="part-card__top">
                      <div class="part-card__badges">
                        <span class="part-badge">
                          {{ extractTestGroup(item.unitLabel, item.title) }} ·
                          {{ extractPartTag(item.unitLabel, item.title) }}
                        </span>
                        <span v-if="item.questionCount > 0" class="part-q-badge tabular-nums">
                          <ListChecks :size="11" aria-hidden="true" />
                          {{ item.questionCount }} 题
                        </span>
                      </div>
                      <span v-if="item.id === currentMaterialId" class="part-current-tag">
                        <Check :size="11" :stroke-width="2.6" aria-hidden="true" />
                        当前
                      </span>
                    </div>

                    <h3 class="part-card__title">{{ cleanItemTitle(item) }}</h3>

                    <div class="part-card__meta tabular-nums">
                      <span>{{ itemProgress(item).total }} 句</span>
                      <span>·</span>
                      <span>
                        <Clock :size="11" aria-hidden="true" />
                        {{ formatTime(item.durationMs) }}
                      </span>
                      <span class="part-card__practiced">
                        已练 {{ itemProgress(item).practiced }}/{{ itemProgress(item).total }}
                      </span>
                    </div>

                    <div class="part-card__bar" aria-hidden="true">
                      <span
                        class="part-card__bar-fill"
                        :style="{ width: `${itemProgress(item).percent}%` }"
                      />
                    </div>
                  </article>
                </div>
              </template>

              <!-- 本地自定义 / 演示素材列表 -->
              <template v-else>
                <div v-if="filteredStandalone.length === 0" class="lc-state">
                  <p>暂无本地自定义或演示素材。</p>
                </div>

                <div v-else class="part-grid">
                  <article
                    v-for="m in filteredStandalone"
                    :key="m.id"
                    class="part-card"
                    :class="{ 'is-active': m.id === currentMaterialId }"
                    role="button"
                    tabindex="0"
                    @click="pickStandalone(m)"
                    @keydown.enter.prevent="pickStandalone(m)"
                  >
                    <div class="part-card__top">
                      <span class="part-badge">本地语料</span>
                      <div class="part-card__right-ops">
                        <span v-if="m.id === currentMaterialId" class="part-current-tag">
                          <Check :size="11" :stroke-width="2.6" aria-hidden="true" />
                          当前
                        </span>
                        <button
                          type="button"
                          class="part-del-btn"
                          :aria-label="`删除 ${m.title}`"
                          title="删除素材"
                          @click.stop="emit('delete', m.id)"
                        >
                          <Trash2 :size="13" aria-hidden="true" />
                        </button>
                      </div>
                    </div>

                    <h3 class="part-card__title">{{ m.title }}</h3>

                    <div class="part-card__meta tabular-nums">
                      <span>{{ materialProgress(m).total }} 句</span>
                      <span>·</span>
                      <span>
                        <Clock :size="11" aria-hidden="true" />
                        {{ formatTime(m.durationMs) }}
                      </span>
                      <span class="part-card__practiced">
                        已练 {{ materialProgress(m).practiced }}/{{ materialProgress(m).total }}
                      </span>
                    </div>

                    <div class="part-card__bar" aria-hidden="true">
                      <span
                        class="part-card__bar-fill"
                        :style="{ width: `${materialProgress(m).percent}%` }"
                      />
                    </div>
                  </article>
                </div>
              </template>
            </div>
          </div>
        </section>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.lc-layer {
  position: fixed;
  inset: 0;
  z-index: 95;
}

.lc-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(9, 11, 16, 0.56);
}

.lc-wrap {
  position: fixed;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
}

.lc-panel {
  display: flex;
  width: min(980px, 100%);
  height: min(680px, 88vh);
  border: 1px solid var(--border-strong);
  border-radius: 18px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  overflow: hidden;
  outline: none;
}

/* 左侧栏 */
.lc-nav {
  display: flex;
  flex: 0 0 220px;
  flex-direction: column;
  padding: 14px 10px 12px;
  border-right: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
  min-height: 0;
}

.lc-nav__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 2px 6px 12px;
  border-bottom: 1px solid var(--border-subtle);
}

.lc-brand {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 700;
}

.lc-nav__scroll {
  flex: 1 1 auto;
  overflow-y: auto;
  padding: 10px 2px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.lc-nav__group {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.lc-nav__group-title {
  padding: 0 8px 5px;
  color: var(--text-faint);
  font-size: 11px;
  font-weight: 650;
}

.lc-nav__item {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 34px;
  padding: 6px 9px;
  border-radius: 9px;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  text-align: left;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.lc-nav__item:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.lc-nav__item.is-active {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 650;
}

.lc-nav__icon {
  flex: none;
  opacity: 0.8;
}

.lc-nav__label {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.lc-nav__count {
  flex: none;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 650;
}

.lc-nav__item.is-active .lc-nav__count {
  background: var(--accent);
  color: var(--accent-solid-fg);
}

.lc-nav__foot {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding-top: 10px;
  border-top: 1px solid var(--border-subtle);
}

.lc-import-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 31px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.lc-import-btn:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

/* 右侧主区 */
.lc-main {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}

.lc-header {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 14px 18px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-surface);
}

.lc-header__title {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 700;
}

.lc-header__sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 12px;
}

.lc-header__actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.lc-search {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 210px;
  height: 31px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-muted);
}

.lc-search:focus-within {
  border-color: var(--accent);
}

.lc-search__input {
  flex: 1 1 auto;
  min-width: 0;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--text-primary);
  font-size: 12px;
}

.lc-search__clear {
  display: grid;
  place-items: center;
  color: var(--text-muted);
}

.lc-close {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  color: var(--text-muted);
}

.lc-close:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.lc-close--mobile {
  display: none;
}

/* Test 切换胶囊行 */
.lc-tests {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  gap: 6px;
  padding: 10px 18px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
}

.lc-test-pill {
  height: 29px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.lc-test-pill:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.lc-test-pill.is-active {
  border-color: var(--accent-solid);
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.lc-body {
  flex: 1 1 auto;
  overflow-y: auto;
  padding: 16px 18px 20px;
}

.lc-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 52px 16px;
  color: var(--text-muted);
  font-size: 13px;
}

.lc-state--err {
  color: var(--sem-err);
}

.part-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.part-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 13px 14px;
  border: 1.5px solid var(--border-subtle);
  border-radius: 13px;
  background: var(--bg-surface);
  cursor: pointer;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.part-card:hover {
  border-color: var(--accent-border);
  background: var(--bg-sidebar);
}

.part-card.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.part-card__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.part-card__badges,
.part-card__right-ops {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.part-badge {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.part-card.is-active .part-badge {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.part-q-badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 22px;
  padding: 0 7px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.part-current-tag {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.part-del-btn {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  color: var(--text-faint);
}

.part-del-btn:hover {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.part-card__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.4;
}

.part-card__meta {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.part-card__meta span {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

.part-card__practiced {
  margin-left: auto;
  color: var(--text-secondary);
  font-weight: 600;
}

.part-card__bar {
  height: 4px;
  border-radius: 999px;
  background: var(--bg-subtle);
  overflow: hidden;
}

.part-card__bar-fill {
  display: block;
  height: 100%;
  border-radius: 999px;
  background: var(--accent);
}

@media (max-width: 780px) {
  .lc-wrap {
    padding: 0;
    align-items: flex-end;
  }

  .lc-panel {
    flex-direction: column;
    height: 90vh;
    border-radius: 18px 18px 0 0;
  }

  .lc-nav {
    flex: none;
    max-height: 170px;
    border-right: 0;
    border-bottom: 1px solid var(--border-subtle);
  }

  .lc-nav__foot,
  .lc-close--desktop {
    display: none;
  }

  .lc-close--mobile {
    display: grid;
  }

  .part-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
