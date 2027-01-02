<script setup lang="ts">
/**
 * 设置页 · 书本包管理（5.1）：
 * 真实复用 useBooksStore 的「干跑校验 → 原子导入 → 删除」流程与 dry-run 报告状态；
 * 题库页（QuestionBankHub）仍保留自己的入口与书架视图，两者共享同一份 store。
 */
import { computed, onMounted, ref, watch } from 'vue'
import {
  AlertTriangle,
  BookOpen,
  CheckCircle2,
  FolderPlus,
  LoaderCircle,
  Trash2,
} from 'lucide-vue-next'
import { pickBookFolder } from '@/api/dialog'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import type { BookSummary } from '@/types/books'
import { errorMessage } from '@/utils/errors'

const app = useAppStore()
const books = useBooksStore()

const confirmDeleteId = ref<string | null>(null)
const deletingId = ref<string | null>(null)
/** 本次会话中真正导入成功的书本；校验通过但导入失败时不会误显示「成功」横幅。 */
const importedBook = ref<BookSummary | null>(null)

const dryRun = computed(() => books.lastDryRun)
const showDryRunError = computed(() => Boolean(dryRun.value && !dryRun.value.ok))
const showDryRunSuccess = computed(() => Boolean(importedBook.value && dryRun.value?.ok))

watch(
  () => books.books.map((book) => book.id).join('|'),
  () => {
    confirmDeleteId.value = null
  },
)

async function handleImport(): Promise<void> {
  if (books.importing) return
  confirmDeleteId.value = null
  try {
    const folder = await pickBookFolder()
    if (!folder) return
    // 与题库页一致：store 内先 validateBookPack 干跑校验，全绿后才调用 importBookPack。
    importedBook.value = null
    importedBook.value = await books.validateAndImport(folder)
  } catch (err) {
    app.toast('error', errorMessage(err, '选择书本文件夹失败'))
  }
}

async function handleSetActive(book: BookSummary): Promise<void> {
  if (book.id === books.activeBookId || deletingId.value) return
  confirmDeleteId.value = null
  await books.selectBook(book.id)
  if (books.detailError) app.toast('error', books.detailError)
}

async function handleDelete(book: BookSummary): Promise<void> {
  if (books.importing || deletingId.value) return
  if (confirmDeleteId.value !== book.id) {
    confirmDeleteId.value = book.id
    return
  }
  confirmDeleteId.value = null
  deletingId.value = book.id
  try {
    await books.removeBook(book.id)
  } finally {
    deletingId.value = null
  }
}

onMounted(() => {
  if (!books.loaded && !books.loading) void books.loadBooks()
})
</script>

<template>
  <div class="bookpack">
    <div class="bookpack__intro">
      <p class="bookpack__desc">
        选择一个包含 <code>book.md</code> 以及
        <code>listening/</code>、<code>reading/</code>、<code>writing/</code>、<code
          >speaking/</code
        >
        子目录的 Markdown 书本文件夹。导入前先做全量干跑校验，任一文件出错都不会写入数据库。
      </p>
      <button
        type="button"
        class="btn btn-primary btn-sm bookpack__import"
        :disabled="books.importing"
        @click="handleImport"
      >
        <LoaderCircle v-if="books.importing" :size="14" class="animate-spin" aria-hidden="true" />
        <FolderPlus v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
        <span>{{ books.importing ? '正在校验并导入…' : '导入书本文件夹' }}</span>
      </button>
    </div>

    <!-- 干跑校验失败明细 -->
    <div
      v-if="showDryRunError && dryRun"
      class="bookpack__result bookpack__result--error"
      role="alert"
    >
      <div class="bookpack__result-head">
        <span class="bookpack__result-title">
          <AlertTriangle :size="14" aria-hidden="true" />
          校验未通过（数据库未做任何写入）
        </span>
        <button type="button" class="bookpack__link" @click="books.lastDryRun = null">关闭</button>
      </div>
      <ul class="bookpack__errors scroll-soft">
        <li v-for="(err, idx) in dryRun.errors" :key="`${err.file}-${err.field}-${idx}`">
          <code>{{ err.file || '未知文件' }}</code> · <code>{{ err.field || '未知字段' }}</code>：{{
            err.message
          }}
        </li>
      </ul>
    </div>

    <!-- 干跑校验通过结果 -->
    <div
      v-else-if="showDryRunSuccess && dryRun"
      class="bookpack__result bookpack__result--ok"
      role="status"
    >
      <CheckCircle2 :size="14" aria-hidden="true" />
      <span>
        校验通过<template v-if="dryRun.bookTitle">：《{{ dryRun.bookTitle }}》</template> · 听力
        {{ dryRun.listeningCount }} · 阅读 {{ dryRun.readingCount }} · 写作
        {{ dryRun.writingCount }} · 口语 {{ dryRun.speakingCount }}
      </span>
      <button type="button" class="bookpack__link" @click="books.lastDryRun = null">关闭</button>
    </div>

    <div v-if="books.loading && !books.loaded" class="bookpack__state" role="status">
      <LoaderCircle :size="16" class="animate-spin" aria-hidden="true" />
      <span>正在加载书本包…</span>
    </div>

    <div v-else-if="books.error" class="bookpack__state bookpack__state--error" role="alert">
      <AlertTriangle :size="16" aria-hidden="true" />
      <span>{{ books.error }}</span>
      <button type="button" class="btn btn-secondary btn-sm" @click="books.loadBooks(true)">
        重试
      </button>
    </div>

    <div v-else-if="books.books.length === 0" class="bookpack__state">
      <BookOpen :size="18" :stroke-width="1.7" aria-hidden="true" />
      <span>还没有导入书本包。点击上方按钮选择 Markdown 书本文件夹即可开始。</span>
    </div>

    <ul v-else class="bookpack__list">
      <li
        v-for="book in books.books"
        :key="book.id"
        class="bookpack__item"
        :class="{ 'is-active': book.id === books.activeBookId }"
      >
        <div class="bookpack__item-main">
          <div class="bookpack__item-title-row">
            <span class="bookpack__item-title">{{ book.title }}</span>
            <span v-if="book.id === books.activeBookId" class="bookpack__badge">当前书本</span>
          </div>
          <p v-if="book.description" class="bookpack__item-desc">{{ book.description }}</p>
          <p class="bookpack__item-stats tabular-nums">
            听力 {{ book.listeningCount }} · 阅读 {{ book.readingCount }} · 写作
            {{ book.writingCount }} · 口语 {{ book.speakingCount }}
          </p>
        </div>
        <div class="bookpack__item-actions">
          <button
            v-if="book.id !== books.activeBookId"
            type="button"
            class="btn btn-secondary btn-sm bookpack__use"
            :disabled="Boolean(deletingId) || books.importing || books.loading"
            @click="handleSetActive(book)"
          >
            设为当前
          </button>
          <button
            type="button"
            class="bookpack__delete"
            :class="{ 'is-confirm': confirmDeleteId === book.id }"
            :disabled="Boolean(deletingId) || books.importing"
            :title="confirmDeleteId === book.id ? '再次点击确认删除' : '删除书本包及其关联媒体'"
            @click="handleDelete(book)"
          >
            <LoaderCircle
              v-if="deletingId === book.id"
              :size="13"
              class="animate-spin"
              aria-hidden="true"
            />
            <Trash2 v-else :size="13" aria-hidden="true" />
            <span>{{
              deletingId === book.id ? '删除中…' : confirmDeleteId === book.id ? '确认删除' : '删除'
            }}</span>
          </button>
        </div>
      </li>
    </ul>
  </div>
</template>

<style scoped>
.bookpack {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
}

.bookpack__intro {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 16px;
}

.bookpack__desc {
  flex: 1 1 240px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.65;
}

.bookpack__desc code,
.bookpack__errors code {
  padding: 1px 5px;
  border-radius: 5px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  word-break: break-all;
}

.bookpack__import {
  flex: none;
}

.bookpack__result {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.55;
}

.bookpack__result--ok {
  border-color: color-mix(in srgb, var(--sem-ok) 35%, var(--border-subtle));
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.bookpack__result--error {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 6px;
  border-color: color-mix(in srgb, var(--sem-err) 35%, var(--border-subtle));
  background: var(--sem-err-bg);
}

.bookpack__result-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.bookpack__result-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--sem-err);
  font-size: 12px;
  font-weight: 700;
}

.bookpack__link {
  flex: none;
  margin-left: auto;
  color: inherit;
  font-size: 11.5px;
  font-weight: 600;
  text-decoration: underline;
  opacity: 0.85;
}

.bookpack__errors {
  max-height: 150px;
  margin: 0;
  padding-left: 18px;
  overflow-y: auto;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.65;
  list-style: disc;
  overflow-wrap: anywhere;
}

.bookpack__state {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
  border: 1px dashed var(--border-subtle);
  border-radius: 12px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.bookpack__state--error {
  border-style: solid;
  border-color: color-mix(in srgb, var(--sem-err) 35%, var(--border-subtle));
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.bookpack__list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.bookpack__item {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 9px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  transition: border-color 0.14s ease;
}

.bookpack__item.is-active {
  border-color: var(--accent-border);
}

.bookpack__item-main {
  flex: 1 1 200px;
  min-width: 0;
}

.bookpack__item-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.bookpack__item-title {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.bookpack__badge {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.bookpack__item-desc {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.bookpack__item-stats {
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.bookpack__item-actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
}

.bookpack__use {
  min-height: 28px;
  padding: 0 10px;
  font-size: 11.5px;
}

.bookpack__delete {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.bookpack__delete:hover:not(:disabled) {
  border-color: color-mix(in srgb, var(--sem-err) 40%, var(--border-subtle));
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.bookpack__delete.is-confirm {
  border-color: color-mix(in srgb, var(--sem-err) 55%, var(--border-subtle));
  background: var(--sem-err-bg);
  color: var(--sem-err);
  font-weight: 600;
}

.bookpack__delete:disabled,
.bookpack__use:disabled {
  opacity: 0.55;
}
</style>
