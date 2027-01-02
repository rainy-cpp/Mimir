<script setup lang="ts">
/**
 * 全局课本切换胶囊（顶部栏）：
 * 点击后弹出居中悬浮的「题库书架」小界面（BookshelfModal），支持按考试分类与排序选书。
 */
import { computed, onMounted } from 'vue'
import { BookOpen, ChevronDown, FolderPlus, LoaderCircle } from 'lucide-vue-next'
import { useBookshelfModal } from '@/composables/useBookshelfModal'
import { useBooksStore } from '@/stores/books'

withDefaults(defineProps<{ grow?: boolean }>(), { grow: false })

const books = useBooksStore()
const bookshelfModal = useBookshelfModal()

const showEmptyLink = computed(() => books.loaded && books.books.length === 0 && !books.error)
const activeTitle = computed(() => books.activeBook?.title ?? '选择课本')

function handleOpenShelf(): void {
  bookshelfModal.openBookshelfModal()
}

onMounted(() => {
  if (!books.loaded && !books.loading) void books.loadBooks()
})
</script>

<template>
  <button
    v-if="books.books.length > 0"
    type="button"
    class="book-switcher"
    :class="{
      'book-switcher--grow': grow,
      'is-open': bookshelfModal.open.value,
    }"
    :disabled="books.loading"
    aria-label="打开题库书架选择课本"
    title="打开题库书架选择课本"
    data-testid="book-switcher"
    @click="handleOpenShelf"
  >
    <BookOpen :size="14" :stroke-width="1.8" class="book-switcher__icon" aria-hidden="true" />
    <span class="book-switcher__label">{{ activeTitle }}</span>
    <LoaderCircle
      v-if="books.loading"
      :size="12"
      class="animate-spin book-switcher__chevron"
      aria-hidden="true"
    />
    <ChevronDown
      v-else
      :size="13"
      :stroke-width="1.8"
      class="book-switcher__chevron"
      aria-hidden="true"
    />
  </button>
  <button
    v-else-if="showEmptyLink"
    type="button"
    class="book-switcher book-switcher__empty"
    :class="{ 'book-switcher--grow': grow }"
    title="打开书架导入题库"
    @click="handleOpenShelf"
  >
    <FolderPlus :size="14" :stroke-width="1.8" aria-hidden="true" />
    <span>导入书本包</span>
  </button>
</template>

<style scoped>
.book-switcher {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  min-width: 0;
  max-width: 280px;
  padding: 0 9px 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  cursor: pointer;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.book-switcher:hover,
.book-switcher.is-open {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.book-switcher--grow {
  flex: 1 1 auto;
  max-width: none;
}

.book-switcher__icon {
  flex: none;
  color: var(--text-muted);
}

.book-switcher:hover .book-switcher__icon,
.book-switcher.is-open .book-switcher__icon {
  color: var(--accent);
}

.book-switcher__label {
  flex: 1 1 auto;
  min-width: 0;
  max-width: 210px;
  overflow: hidden;
  font-size: 12px;
  font-weight: 500;
  text-align: left;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.book-switcher--grow .book-switcher__label {
  max-width: none;
}

.book-switcher:disabled {
  cursor: wait;
  opacity: 0.65;
}

.book-switcher__chevron {
  flex: none;
  color: var(--text-muted);
}

.book-switcher__empty {
  justify-content: center;
  padding: 0 11px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
}
</style>
