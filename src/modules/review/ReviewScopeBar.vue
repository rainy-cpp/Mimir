<script setup lang="ts">
/**
 * 复习专项筛选条（Mimir 2.0 §5.7）：按书本 + 模块筛选。
 * 两个条件均为默认值时（全部书本 + 全部模块），ReviewView 继续走旧的全局队列逻辑；
 * 任选其一即进入「专项复习」，由 `list_review_cards_by_scope` 加载。
 */
import { BookOpen, Layers, RotateCcw } from 'lucide-vue-next'
import type { BookSummary } from '@/types/books'

interface ScopeModuleOption {
  value: string
  label: string
}

const props = withDefaults(
  defineProps<{
    bookId: string
    module: string
    moduleOptions: ScopeModuleOption[]
    books: BookSummary[]
    booksLoading?: boolean
    booksError?: string | null
    scoped: boolean
    summary: string
    loading?: boolean
  }>(),
  { booksLoading: false, booksError: null, loading: false },
)

const emit = defineEmits<{
  'update:bookId': [value: string]
  'update:module': [value: string]
  clear: []
}>()

function onBookChange(event: Event): void {
  const target = event.target as HTMLSelectElement | null
  emit('update:bookId', target?.value ?? '')
}

function onModuleChange(event: Event): void {
  const target = event.target as HTMLSelectElement | null
  emit('update:module', target?.value ?? '')
}
</script>

<template>
  <section class="scope-bar" :class="{ 'is-active': props.scoped }" aria-label="复习专项筛选">
    <div class="scope-bar__lead">
      <span class="scope-bar__icon" aria-hidden="true">
        <BookOpen :size="15" :stroke-width="1.9" />
      </span>
      <div class="scope-bar__copy">
        <p class="scope-bar__title">专项筛选</p>
        <p class="scope-bar__sub">
          {{
            props.scoped
              ? '仅加载所选书本 / 模块的卡片，评分照常写入 FSRS。'
              : '默认为今日全局到期队列；选择书本或模块可切换到专项复习。'
          }}
        </p>
      </div>
    </div>

    <div class="scope-bar__controls">
      <label class="scope-field">
        <span class="scope-field__label">
          <BookOpen :size="12" :stroke-width="1.9" aria-hidden="true" />
          书本
        </span>
        <select
          class="scope-field__select"
          :value="props.bookId"
          :disabled="props.loading || props.booksLoading"
          aria-label="按书本筛选"
          data-testid="review-filter-book"
          @change="onBookChange"
        >
          <option value="">全部书本</option>
          <option v-for="book in props.books" :key="book.id" :value="book.id">
            {{ book.title }}
          </option>
        </select>
      </label>

      <label class="scope-field">
        <span class="scope-field__label">
          <Layers :size="12" :stroke-width="1.9" aria-hidden="true" />
          模块
        </span>
        <select
          class="scope-field__select"
          :value="props.module"
          :disabled="props.loading"
          aria-label="按模块筛选"
          data-testid="review-filter-module"
          @change="onModuleChange"
        >
          <option v-for="option in props.moduleOptions" :key="option.value" :value="option.value">
            {{ option.label }}
          </option>
        </select>
      </label>

      <button
        v-if="props.scoped"
        type="button"
        class="scope-bar__clear"
        :disabled="props.loading"
        data-testid="review-filter-clear"
        @click="emit('clear')"
      >
        <RotateCcw :size="13" :stroke-width="2" aria-hidden="true" />
        清空筛选
      </button>
    </div>

    <p v-if="props.booksLoading" class="scope-bar__hint" role="status">正在读取书本列表…</p>
    <p v-else-if="props.booksError" class="scope-bar__hint scope-bar__hint--warn" role="status">
      书本列表加载失败，仍可按模块筛选。
    </p>
    <p v-else-if="props.books.length === 0" class="scope-bar__hint" role="status">
      尚未导入书本，可先按模块筛选，或前往「题库」导入书本包。
    </p>
    <p
      v-if="props.scoped"
      class="scope-bar__status tabular-nums"
      role="status"
      data-testid="review-scope-active"
    >
      专项复习中：{{ props.summary }}
    </p>
  </section>
</template>

<style scoped>
.scope-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 14px;
  padding: 11px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
  transition:
    border-color 0.16s ease,
    background-color 0.16s ease;
}

.scope-bar.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
}

.scope-bar__lead {
  display: flex;
  align-items: flex-start;
  gap: 9px;
  flex: 1 1 220px;
  min-width: 0;
}

.scope-bar__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 28px;
  height: 28px;
  border-radius: 9px;
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  color: var(--accent);
}

.scope-bar__copy {
  min-width: 0;
}

.scope-bar__title {
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.35;
}

.scope-bar__sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.scope-bar__controls {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 8px;
}

.scope-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.scope-field__label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.scope-field__select {
  height: 32px;
  max-width: 200px;
  min-width: 112px;
  padding: 0 26px 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background-color: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12.5px;
  text-overflow: ellipsis;
  cursor: pointer;
}

.scope-field__select:focus-visible {
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
  border-color: var(--accent);
}

.scope-field__select:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.scope-bar__clear {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 11px;
  border: 1px solid var(--accent-border);
  border-radius: 10px;
  background: var(--bg-surface);
  color: var(--accent);
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.scope-bar__clear:hover:not(:disabled) {
  background: var(--accent);
  color: var(--accent-solid-fg);
}

.scope-bar__clear:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.scope-bar__hint,
.scope-bar__status {
  flex-basis: 100%;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.scope-bar__hint--warn {
  color: var(--sem-warn);
}

.scope-bar__status {
  color: var(--accent);
  font-weight: 600;
}

@media (max-width: 639px) {
  .scope-bar__controls {
    width: 100%;
  }

  .scope-field {
    flex: 1 1 130px;
  }

  .scope-field__select {
    width: 100%;
    max-width: none;
  }
}
</style>
