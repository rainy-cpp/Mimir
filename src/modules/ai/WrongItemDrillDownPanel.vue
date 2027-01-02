<script setup lang="ts">
/**
 * 学情诊断 · 错题下钻（§5.8）：
 * 按书本 + unit 调用 `drill_down_wrong_items_cmd`，按需读取具体错题，
 * 展示来源模块、题型、题干、你的答案与正确答案。书本列表来自 books store；
 * 选中书本后额外读取书内 unit 候选，可下拉选择或直接输入，留空表示全部单元。
 */
import { computed, onMounted, ref, watch } from 'vue'
import { CircleAlert, LoaderCircle, Search } from 'lucide-vue-next'
import { drillDownWrongItems } from '@/api/ai_coach'
import { getBookDetail } from '@/api/books'
import { useBooksStore } from '@/stores/books'
import type { BookDetail } from '@/types/books'
import type { WrongItemDrillDown } from '@/types/analytics'
import { errorMessage } from '@/utils/errors'
import { QUESTION_TYPE_FILTER_OPTIONS, normalizeQuestionTypeKey } from '@/utils/questionTypes'
import WrongItemList from './WrongItemList.vue'

const books = useBooksStore()

const bookId = ref('')
const unitLabel = ref('')
const selectedQuestionType = ref('')
const items = ref<WrongItemDrillDown[]>([])
const loading = ref(false)
const error = ref('')
const searched = ref(false)
const appliedLabel = ref('')
const unitOptions = ref<string[]>([])
const detailLoading = ref(false)
const detailError = ref('')

const UNIT_LIST_ID = 'diagnostics-unit-options'
const MAX_UNIT_OPTIONS = 60

let drillSeq = 0
let detailSeq = 0

const selectedBook = computed(() => books.books.find((book) => book.id === bookId.value) ?? null)
const submitDisabled = computed(() => loading.value)
const filteredItems = computed(() => {
  const qFilter = selectedQuestionType.value
  if (!qFilter) return items.value
  return items.value.filter((item) => normalizeQuestionTypeKey(item.questionType) === qFilter)
})

function collectUnits(detail: BookDetail | null): string[] {
  if (!detail) return []
  const units = new Set<string>()
  const push = (value: string | null | undefined): void => {
    const text = (value ?? '').trim()
    if (text) units.add(text)
  }
  detail.listening?.forEach((item) => push(item.unitLabel))
  detail.reading?.forEach((item) => push(item.unitLabel))
  detail.writingTasks?.forEach((item) => push(item.unitLabel))
  detail.speakingSets?.forEach((item) => push(item.unitLabel))
  return Array.from(units).slice(0, MAX_UNIT_OPTIONS)
}

async function loadUnits(targetBookId: string): Promise<void> {
  const sequence = ++detailSeq
  detailError.value = ''
  unitOptions.value = []
  if (!targetBookId) {
    detailLoading.value = false
    return
  }
  detailLoading.value = true
  try {
    const detail = await getBookDetail(targetBookId)
    if (sequence !== detailSeq) return
    unitOptions.value = collectUnits(detail)
  } catch (err) {
    if (sequence !== detailSeq) return
    detailError.value = errorMessage(err, '读取书本单元失败，可直接手动输入 unit')
  } finally {
    if (sequence === detailSeq) detailLoading.value = false
  }
}

watch(bookId, (next) => {
  unitLabel.value = ''
  void loadUnits(next)
})

async function runDrillDown(): Promise<void> {
  if (loading.value) return
  const sequence = ++drillSeq
  const requestedBook = bookId.value
  const requestedUnit = unitLabel.value.trim()
  loading.value = true
  error.value = ''
  try {
    const result = await drillDownWrongItems({
      bookId: requestedBook || undefined,
      unitLabel: requestedUnit || undefined,
      limit: 20,
    })
    if (sequence !== drillSeq) return
    items.value = Array.isArray(result) ? result : []
    searched.value = true
    const bookTitle = books.books.find((book) => book.id === requestedBook)?.title ?? '全部书本'
    appliedLabel.value = `${bookTitle} · ${requestedUnit ? `单元含「${requestedUnit}」` : '全部单元'}`
  } catch (err) {
    if (sequence !== drillSeq) return
    error.value = errorMessage(err, '读取错题失败，请稍后重试')
  } finally {
    if (sequence === drillSeq) loading.value = false
  }
}

function resetFilters(): void {
  drillSeq += 1
  loading.value = false
  bookId.value = ''
  unitLabel.value = ''
  selectedQuestionType.value = ''
  items.value = []
  searched.value = false
  appliedLabel.value = ''
  error.value = ''
}

onMounted(() => {
  void books.loadBooks()
})
</script>

<template>
  <section class="drill-panel" aria-labelledby="drill-title">
    <header class="drill-panel__head">
      <span class="drill-panel__icon" aria-hidden="true">
        <Search :size="16" :stroke-width="1.9" />
      </span>
      <div class="drill-panel__copy">
        <h3 id="drill-title" class="drill-panel__title">错题检索</h3>
        <p class="drill-panel__sub">按书本、单元与题型检索具体错题，回看你的答案与正确答案。</p>
      </div>
    </header>

    <form class="drill-form" novalidate @submit.prevent="runDrillDown">
      <label class="drill-field">
        <span class="drill-field__label">书本</span>
        <select
          v-model="bookId"
          class="drill-field__control"
          :disabled="loading || books.loading"
          data-testid="drill-book"
        >
          <option value="">全部书本</option>
          <option v-for="book in books.books" :key="book.id" :value="book.id">
            {{ book.title }}
          </option>
        </select>
      </label>

      <label class="drill-field">
        <span class="drill-field__label">题型</span>
        <select v-model="selectedQuestionType" class="drill-field__control" :disabled="loading">
          <option v-for="opt in QUESTION_TYPE_FILTER_OPTIONS" :key="opt.value" :value="opt.value">
            {{ opt.label }}
          </option>
        </select>
      </label>

      <label class="drill-field drill-field--grow">
        <span class="drill-field__label">单元 / 试卷</span>
        <input
          v-model="unitLabel"
          class="drill-field__control"
          type="text"
          :list="UNIT_LIST_ID"
          :disabled="loading"
          placeholder="如 Test 1（留空 = 全部单元）"
          autocomplete="off"
          data-testid="drill-unit"
        />
        <datalist :id="UNIT_LIST_ID">
          <option v-for="unit in unitOptions" :key="unit" :value="unit"></option>
        </datalist>
      </label>

      <div class="drill-form__actions">
        <button
          type="submit"
          class="btn btn-primary btn-sm"
          :disabled="submitDisabled"
          data-testid="drill-submit"
        >
          <LoaderCircle v-if="loading" :size="14" class="animate-spin" aria-hidden="true" />
          <Search v-else :size="14" :stroke-width="2" aria-hidden="true" />
          {{ loading ? '检索中…' : '查找错题' }}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="loading"
          data-testid="drill-reset"
          @click="resetFilters"
        >
          重置
        </button>
      </div>
    </form>

    <div class="drill-hints">
      <p v-if="books.error" class="drill-hint drill-hint--warn" role="status">
        书本列表加载失败：{{ books.error }}（仍可按「全部书本」查询）
      </p>
      <p v-else-if="books.loading" class="drill-hint" role="status">正在读取书本列表…</p>
      <p v-else-if="!books.books.length" class="drill-hint">
        尚未导入书本，可按「全部书本」查看模考错题。
      </p>
      <p v-if="detailLoading" class="drill-hint" role="status">正在读取书内 unit 候选…</p>
      <p v-else-if="detailError" class="drill-hint drill-hint--warn" role="status">
        {{ detailError }}
      </p>
      <p v-else-if="selectedBook && unitOptions.length" class="drill-hint">
        已从《{{ selectedBook.title }}》读取 {{ unitOptions.length }} 个 unit
        候选，可从下拉选择或直接输入。
      </p>
    </div>

    <div v-if="loading" class="drill-state" role="status">
      <LoaderCircle :size="15" class="animate-spin" aria-hidden="true" />
      正在按范围读取错题…
    </div>

    <div v-else-if="error" class="drill-state drill-state--error" role="alert">
      <span class="drill-state__text">
        <CircleAlert :size="14" :stroke-width="1.9" aria-hidden="true" />
        {{ error }}
      </span>
      <button type="button" class="drill-retry" @click="runDrillDown">重试</button>
    </div>

    <WrongItemList v-else-if="searched" :items="filteredItems" :scope-label="appliedLabel" />

    <p v-else class="drill-idle">选择书本、题型或单元后点击「查找错题」。</p>
  </section>
</template>

<style scoped>
.drill-panel {
  display: flex;
  flex-direction: column;
  gap: 11px;
  min-width: 0;
  padding: 14px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.drill-panel__head {
  display: flex;
  align-items: flex-start;
  gap: 9px;
}

.drill-panel__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 28px;
  height: 28px;
  border-radius: 9px;
  background: var(--accent-soft);
  color: var(--accent);
}

.drill-panel__copy {
  min-width: 0;
}

.drill-panel__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.35;
}

.drill-panel__sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.drill-form {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 8px;
}

.drill-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: 0 1 200px;
}

.drill-field--grow {
  flex: 1 1 190px;
}

.drill-field__label {
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.drill-field__control {
  width: 100%;
  height: 34px;
  min-width: 0;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12.5px;
}

.drill-field__control:focus-visible {
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
  border-color: var(--accent);
}

.drill-field__control:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.drill-form__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.drill-hints {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.drill-hint {
  margin: 0;
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.5;
}

.drill-hint--warn {
  color: var(--sem-warn);
}

.drill-state {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  padding: 16px 8px;
  color: var(--text-muted);
  font-size: 12px;
}

.drill-state--error {
  justify-content: space-between;
  gap: 10px;
  border-radius: 10px;
  background: var(--sem-err-bg);
  color: var(--sem-err);
  text-align: left;
}

.drill-state__text {
  display: inline-flex;
  align-items: flex-start;
  gap: 6px;
  min-width: 0;
  line-height: 1.5;
}

.drill-retry {
  flex: none;
  padding: 3px 10px;
  border: 1px solid currentColor;
  border-radius: 999px;
  color: inherit;
  font-size: 11px;
  font-weight: 600;
}

.drill-idle {
  margin: 0;
  padding: 4px 0;
  color: var(--text-faint);
  font-size: 11.5px;
  line-height: 1.5;
}

@media (max-width: 559px) {
  .drill-field,
  .drill-field--grow {
    flex: 1 1 100%;
  }
}
</style>
