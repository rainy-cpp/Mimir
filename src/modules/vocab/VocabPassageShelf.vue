<script setup lang="ts">
/**
 * 单词书架与章节目录（仿照题库 BookshelfView 两级结构）：
 * - 一级（单词书书架）：立体精装书封面陈列（如《雅思词汇真经》22 章），所有导入书本/短文入口统一收口于此；
 * - 二级（书本章节目录）：极简章节卡片列表，去掉多余的章节筛选小字与导入工具条，专注进入「短文记忆」或「听写抽查」；
 * - 全局「今日到期复习」已统一移至「学习计划 → Anki 卡片复习」。
 */
import { computed, ref, shallowRef } from 'vue'
import {
  AlertTriangle,
  ArrowLeft,
  BookOpen,
  FilePlus2,
  FolderInput,
  Headphones,
  Library,
  LoaderCircle,
  Plus,
  Sparkles,
  Trash2,
} from 'lucide-vue-next'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import { pickVocabMarkdownFiles, pickVocabPassageFolder } from '@/api/dialog'
import {
  deleteVocabPassage,
  importBuiltinIeltsVocabChapters,
  importVocabPassages,
  type HighlightSyntax,
  type VocabPassageSummary,
} from '@/api/vocab'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'

interface VocabBookGroup {
  id: string
  badge: string
  title: string
  description: string
  theme: 'cover--emerald' | 'cover--navy' | 'cover--indigo'
  passages: VocabPassageSummary[]
  totalTargets: number
  totalMastered: number
}

const props = defineProps<{
  passages: VocabPassageSummary[]
  loading: boolean
  error: string
  activeBookId: string | null
}>()

const emit = defineEmits<{
  'update:activeBookId': [bookId: string | null]
  refresh: []
  openPassage: [passageId: number]
  startPassageDictation: [passageId: number]
}>()

const app = useAppStore()

const syntax = ref<HighlightSyntax>('auto')
const importing = ref(false)
const importBanner = ref('')
const importWarnings = shallowRef<string[]>([])

const deletingPassage = ref<VocabPassageSummary | null>(null)
const deleting = ref(false)
const deleteError = ref('')

function isIeltsTrueCanonChapter(p: VocabPassageSummary): boolean {
  return /^\d{2}_/.test(p.chapter) || p.title.includes('雅思词汇真经')
}

const vocabBooks = computed<VocabBookGroup[]>(() => {
  const ieltsList: VocabPassageSummary[] = []
  const customList: VocabPassageSummary[] = []

  for (const p of props.passages) {
    if (isIeltsTrueCanonChapter(p)) {
      ieltsList.push(p)
    } else {
      customList.push(p)
    }
  }

  const groups: VocabBookGroup[] = []
  if (ieltsList.length > 0) {
    groups.push({
      id: 'ielts_vocab_true_canon',
      badge: 'IELTS VOCAB',
      title: '雅思词汇真经',
      description: '22 大核心场景短文串联，语境记词 + 听写巩固',
      theme: 'cover--emerald',
      passages: ieltsList,
      totalTargets: ieltsList.reduce((acc, item) => acc + item.targetCount, 0),
      totalMastered: ieltsList.reduce((acc, item) => acc + item.masteredCount, 0),
    })
  }
  if (customList.length > 0) {
    groups.push({
      id: 'custom_vocab_passages',
      badge: 'CUSTOM BOOK',
      title: '自定义词汇短文',
      description: '个人导入的高亮 Markdown 记忆短文合集',
      theme: 'cover--navy',
      passages: customList,
      totalTargets: customList.reduce((acc, item) => acc + item.targetCount, 0),
      totalMastered: customList.reduce((acc, item) => acc + item.masteredCount, 0),
    })
  }
  return groups
})

const currentBook = computed<VocabBookGroup | null>(() => {
  if (!props.activeBookId) return null
  return vocabBooks.value.find((b) => b.id === props.activeBookId) ?? null
})

function progressPercent(mastered: number, total: number): number {
  if (total <= 0) return 0
  return Math.min(100, Math.round((mastered / total) * 100))
}

function formatDate(ts: number | null): string {
  if (!ts) return '未开始'
  const d = new Date(ts)
  if (Number.isNaN(d.getTime())) return '未开始'
  const pad = (v: number): string => String(v).padStart(2, '0')
  return `${d.getMonth() + 1}-${pad(d.getDate())}`
}

function chapterBadge(chapter: string): string {
  if (!chapter) return '自定义短文'
  return chapter.replace('_', ' · ')
}

async function handleImportFiles(): Promise<void> {
  if (importing.value) return
  const paths = await pickVocabMarkdownFiles()
  if (paths.length === 0) return
  await runImport(paths)
}

async function handleImportFolder(): Promise<void> {
  if (importing.value) return
  const folder = await pickVocabPassageFolder()
  if (!folder) return
  await runImport([folder])
}

async function runImport(paths: string[]): Promise<void> {
  importing.value = true
  importBanner.value = ''
  importWarnings.value = []
  try {
    const report = await importVocabPassages(paths, syntax.value)
    importBanner.value = `已导入 ${report.importedCount} 篇短文，共提取 ${report.totalTargets} 个目标词`
    importWarnings.value = report.warnings
    app.toast('success', importBanner.value)
    emit('refresh')
  } catch (err) {
    app.toast('error', errorMessage(err, '导入短文失败'))
  } finally {
    importing.value = false
  }
}

async function handleImportBuiltinIelts(): Promise<void> {
  if (importing.value) return
  importing.value = true
  importBanner.value = ''
  importWarnings.value = []
  try {
    const report = await importBuiltinIeltsVocabChapters()
    importBanner.value = `已导入《雅思词汇真经》${report.importedCount} 章，共 ${report.totalTargets} 个目标词`
    importWarnings.value = report.warnings
    app.toast('success', importBanner.value)
    emit('refresh')
  } catch (err) {
    app.toast('error', errorMessage(err, '导入内置 22 章失败'))
  } finally {
    importing.value = false
  }
}

async function confirmDelete(): Promise<void> {
  const target = deletingPassage.value
  if (!target || deleting.value) return
  deleting.value = true
  deleteError.value = ''
  try {
    await deleteVocabPassage(target.id)
    deletingPassage.value = null
    app.toast('success', `已删除「${target.title}」`)
    emit('refresh')
  } catch (err) {
    deleteError.value = errorMessage(err, '删除短文失败')
  } finally {
    deleting.value = false
  }
}
</script>

<template>
  <!-- ======================= 一级：单词书架（仿照题库书架） ======================= -->
  <section v-if="!currentBook" class="vocab-shelf-page" aria-label="单词书架">
    <!-- 导入工具条收口在书架这一级 -->
    <div class="shelf-bar">
      <div class="shelf-bar__left">
        <span class="shelf-count tabular-nums">共 {{ vocabBooks.length }} 本单词书</span>
        <select
          v-model="syntax"
          class="shelf-select"
          aria-label="高亮语法模式"
          title="导入短文时的高亮标记语法"
        >
          <option value="auto">自动检测 (==词== / **词**)</option>
          <option value="double_equals">双等号 ==词==</option>
          <option value="double_asterisk">双星号 **词**</option>
        </select>
      </div>

      <div class="shelf-bar__actions">
        <button type="button" class="shelf-btn" :disabled="importing" @click="handleImportFiles">
          <FilePlus2 :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>导入 .md</span>
        </button>
        <button type="button" class="shelf-btn" :disabled="importing" @click="handleImportFolder">
          <FolderInput :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>导入词汇书文件夹</span>
        </button>
        <button
          type="button"
          class="shelf-btn shelf-btn--primary"
          :disabled="importing"
          @click="handleImportBuiltinIelts"
        >
          <LoaderCircle v-if="importing" :size="14" class="animate-spin" aria-hidden="true" />
          <Sparkles v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>同步雅思词汇真经</span>
        </button>
      </div>
    </div>

    <div v-if="importBanner" class="shelf-notice" role="status">
      <span>{{ importBanner }}</span>
      <span v-if="importWarnings.length > 0" class="shelf-notice__warn">
        （{{ importWarnings.length }} 章含少量词典未收录词条）
      </span>
    </div>

    <div v-if="loading && passages.length === 0" class="shelf-state" role="status">
      <LoaderCircle :size="20" class="animate-spin" aria-hidden="true" />
      <p>正在整理单词书架…</p>
    </div>

    <div
      v-else-if="error && passages.length === 0"
      class="shelf-state shelf-state--err"
      role="alert"
    >
      <AlertTriangle :size="20" aria-hidden="true" />
      <p>{{ error }}</p>
      <button type="button" class="shelf-btn" @click="emit('refresh')">重试</button>
    </div>

    <div v-else-if="vocabBooks.length === 0" class="shelf-state">
      <div class="shelf-state__icon">
        <Library :size="26" :stroke-width="1.6" aria-hidden="true" />
      </div>
      <p class="shelf-state__title">单词书架还是空的</p>
      <p class="shelf-state__desc">
        点击「同步雅思词汇真经」上架全部 22 章故事短文，或导入本地 Markdown 词汇短文文件夹。
      </p>
      <button
        type="button"
        class="shelf-btn shelf-btn--primary"
        :disabled="importing"
        @click="handleImportBuiltinIelts"
      >
        <Sparkles :size="14" aria-hidden="true" />
        <span>上架《雅思词汇真经》</span>
      </button>
    </div>

    <!-- 立体精装单词书书架 -->
    <div v-else class="bookcase" aria-label="单词书书架">
      <section class="shelf-tier">
        <div class="shelf-row">
          <article
            v-for="book in vocabBooks"
            :key="book.id"
            class="book-volume"
            :class="book.theme"
            role="button"
            tabindex="0"
            :aria-label="`打开《${book.title}》`"
            @click="emit('update:activeBookId', book.id)"
            @keydown.enter.prevent="emit('update:activeBookId', book.id)"
          >
            <span class="book-spine" aria-hidden="true" />
            <span class="book-pages" aria-hidden="true" />

            <div class="book-face">
              <div class="book-face__top">
                <span class="book-foil">{{ book.badge }}</span>
                <span class="book-pct tabular-nums">
                  {{ progressPercent(book.totalMastered, book.totalTargets) }}%
                </span>
              </div>

              <div class="book-face__center">
                <span class="book-rule" aria-hidden="true" />
                <h2 class="book-title font-editorial">{{ book.title }}</h2>
                <p class="book-desc">{{ book.description }}</p>
              </div>

              <div class="book-face__foot">
                <div class="book-face__bar" aria-hidden="true">
                  <span
                    class="book-face__bar-fill"
                    :style="{ width: `${progressPercent(book.totalMastered, book.totalTargets)}%` }"
                  />
                </div>
                <div class="book-face__stats tabular-nums">
                  <span>{{ book.passages.length }} 章</span>
                  <span>已熟 {{ book.totalMastered }} / {{ book.totalTargets }}</span>
                </div>
              </div>
            </div>
          </article>

          <!-- 书架末尾导入卡槽 -->
          <button
            type="button"
            class="book-add-slot"
            :disabled="importing"
            @click="handleImportFolder"
          >
            <span class="book-add-slot__icon">
              <LoaderCircle v-if="importing" :size="20" class="animate-spin" aria-hidden="true" />
              <Plus v-else :size="22" :stroke-width="1.8" aria-hidden="true" />
            </span>
            <strong>导入新词汇书</strong>
            <span>选择章节 .md 文件夹</span>
          </button>
        </div>

        <div class="shelf-ledge" aria-hidden="true" />
      </section>
    </div>
  </section>

  <!-- ======================= 二级：书本章节目录（极简清爽，无筛选小字与导入杂项） ======================= -->
  <section v-else class="book-chapters-page" aria-label="词汇书章节列表">
    <header class="book-chap-header">
      <div class="book-chap-header__left">
        <button type="button" class="back-btn" @click="emit('update:activeBookId', null)">
          <ArrowLeft :size="14" :stroke-width="2" aria-hidden="true" />
          <span>返回单词书架</span>
        </button>
        <div class="book-chap-title-wrap">
          <h2 class="book-chap-title font-editorial">{{ currentBook.title }}</h2>
          <span class="book-chap-meta tabular-nums">
            共 {{ currentBook.passages.length }} 章 · 已熟 {{ currentBook.totalMastered }} /
            {{ currentBook.totalTargets }} 词
          </span>
        </div>
      </div>
    </header>

    <div class="passage-grid">
      <article v-for="item in currentBook.passages" :key="item.id" class="passage-card">
        <div class="passage-card__top">
          <span class="passage-card__chapter">{{ chapterBadge(item.chapter) }}</span>
          <button
            type="button"
            class="passage-card__del"
            :aria-label="`删除 ${item.title}`"
            title="删除章节"
            @click="deletingPassage = item"
          >
            <Trash2 :size="13" :stroke-width="1.9" aria-hidden="true" />
          </button>
        </div>

        <h3 class="passage-card__title" :title="item.title">{{ item.title }}</h3>

        <div class="passage-card__metrics tabular-nums">
          <span>{{ item.targetCount }} 词</span>
          <span>已熟 {{ item.masteredCount }}</span>
          <span class="passage-card__date">上次 {{ formatDate(item.lastStudiedAt) }}</span>
        </div>

        <div class="passage-card__bar" aria-hidden="true">
          <div
            class="passage-card__bar-fill"
            :style="{ width: `${progressPercent(item.masteredCount, item.targetCount)}%` }"
          ></div>
        </div>

        <div class="passage-card__actions">
          <button
            type="button"
            class="card-btn card-btn--read"
            @click="emit('openPassage', item.id)"
          >
            <BookOpen :size="13" :stroke-width="1.9" aria-hidden="true" />
            <span>短文记忆</span>
          </button>
          <button
            type="button"
            class="card-btn card-btn--dict"
            @click="emit('startPassageDictation', item.id)"
          >
            <Headphones :size="13" :stroke-width="1.9" aria-hidden="true" />
            <span>听写抽查 ({{ Math.max(0, item.targetCount - item.masteredCount) }})</span>
          </button>
        </div>
      </article>
    </div>

    <ConfirmDialog
      :open="deletingPassage !== null"
      title="删除章节短文"
      :description="
        deletingPassage
          ? `确定删除「${deletingPassage.title}」及其关联的目标词进度吗？已进入 FSRS 复习队列的卡片不受影响。`
          : ''
      "
      confirm-label="删除"
      :loading="deleting"
      :error="deleteError || null"
      @confirm="confirmDelete"
      @cancel="deletingPassage = null"
      @update:open="(v) => !v && (deletingPassage = null)"
    />
  </section>
</template>

<style scoped>
.vocab-shelf-page,
.book-chapters-page {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

/* 一级：书架工具条 */
.shelf-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.shelf-bar__left,
.shelf-bar__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.shelf-count {
  display: inline-flex;
  align-items: center;
  height: 30px;
  padding: 0 10px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.shelf-select {
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
}

.shelf-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

.shelf-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.shelf-btn--primary {
  border-color: var(--accent-solid);
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.shelf-btn--primary:hover:not(:disabled) {
  border-color: var(--accent-hover);
  background: var(--accent-hover);
}

.shelf-btn:disabled {
  opacity: 0.55;
}

.shelf-notice {
  padding: 9px 12px;
  border: 1px solid var(--accent-border);
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--text-primary);
  font-size: 12.5px;
}

.shelf-notice__warn {
  color: var(--text-muted);
}

.shelf-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 52px 20px;
  border: 1px dashed var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
  color: var(--text-muted);
  text-align: center;
  font-size: 13px;
}

.shelf-state--err {
  color: var(--sem-err);
}

.shelf-state__icon {
  display: grid;
  place-items: center;
  width: 54px;
  height: 54px;
  border-radius: 16px;
  background: var(--accent-soft);
  color: var(--accent);
}

.shelf-state__title {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 700;
}

.shelf-state__desc {
  max-width: 36em;
  line-height: 1.6;
}

/* 仿照题库 BookshelfView 的立体书架样式 */
.bookcase {
  display: flex;
  flex-direction: column;
  gap: 24px;
  padding-top: 6px;
}

.shelf-tier {
  display: flex;
  flex-direction: column;
}

.shelf-row {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(195px, 224px));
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
  border-color: rgba(255, 255, 255, 0.34);
}

.book-volume:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 3px;
}

.cover--emerald {
  background: linear-gradient(155deg, #064e3b 0%, #065f46 52%, #022c22 100%);
}

.cover--navy {
  background: linear-gradient(155deg, #172554 0%, #1e3a8a 52%, #0f172a 100%);
}

.cover--indigo {
  background: linear-gradient(155deg, #312e81 0%, #3730a3 52%, #1e1b4b 100%);
}

.book-spine {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  width: 14px;
  background: rgba(0, 0, 0, 0.24);
  border-right: 1px solid rgba(255, 255, 255, 0.12);
}

.book-pages {
  position: absolute;
  top: 6px;
  right: 0;
  bottom: 6px;
  width: 5px;
  border-radius: 2px 0 0 2px;
  background: rgba(255, 255, 255, 0.22);
}

.book-face {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  height: 100%;
  padding: 16px 16px 15px 24px;
}

.book-face__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.book-foil {
  padding: 2px 7px;
  border: 1px solid rgba(255, 255, 255, 0.28);
  border-radius: 4px;
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.08em;
  color: rgba(248, 250, 252, 0.92);
}

.book-pct {
  font-size: 11px;
  font-weight: 700;
  color: rgba(248, 250, 252, 0.85);
}

.book-face__center {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.book-rule {
  width: 28px;
  height: 2px;
  border-radius: 2px;
  background: rgba(255, 255, 255, 0.55);
}

.book-title {
  margin: 0;
  color: #ffffff;
  font-size: 20px;
  font-weight: 750;
  line-height: 1.25;
  letter-spacing: -0.015em;
}

.book-desc {
  margin: 0;
  color: rgba(241, 245, 249, 0.8);
  font-size: 11.5px;
  line-height: 1.5;
}

.book-face__foot {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding-top: 10px;
  border-top: 1px solid rgba(255, 255, 255, 0.16);
}

.book-face__bar {
  height: 4px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.18);
  overflow: hidden;
}

.book-face__bar-fill {
  display: block;
  height: 100%;
  border-radius: 999px;
  background: #6ee7b7;
}

.book-face__stats {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 11px;
  color: rgba(241, 245, 249, 0.88);
}

.book-add-slot {
  aspect-ratio: 3 / 4.05;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 16px;
  border: 1.5px dashed var(--border-strong);
  border-radius: 8px 14px 14px 8px;
  background: var(--bg-surface);
  color: var(--text-muted);
  text-align: center;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.book-add-slot:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.book-add-slot__icon {
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  border-radius: 12px;
  background: var(--bg-subtle);
}

.book-add-slot strong {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 650;
}

.book-add-slot span {
  font-size: 11.5px;
}

/* 二级：极简章节列表顶栏 */
.book-chap-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.book-chap-header__left {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
}

.back-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.back-btn:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.book-chap-title-wrap {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px 12px;
}

.book-chap-title {
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 700;
}

.book-chap-meta {
  color: var(--text-muted);
  font-size: 12.5px;
}

.passage-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(270px, 1fr));
  gap: 10px;
}

.passage-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
  padding: 13px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  transition: border-color 0.14s ease;
}

.passage-card:hover {
  border-color: var(--border-strong);
}

.passage-card__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.passage-card__chapter {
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

.passage-card__del {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  color: var(--text-faint);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.passage-card__del:hover {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.passage-card__title {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 650;
  line-height: 1.4;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.passage-card__metrics {
  display: flex;
  align-items: center;
  gap: 10px;
  color: var(--text-muted);
  font-size: 12px;
}

.passage-card__date {
  margin-left: auto;
  color: var(--text-faint);
}

.passage-card__bar {
  height: 4px;
  border-radius: 999px;
  background: var(--bg-subtle);
  overflow: hidden;
}

.passage-card__bar-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--sem-ok);
}

.passage-card__actions {
  display: flex;
  gap: 8px;
  margin-top: auto;
  padding-top: 2px;
}

.card-btn {
  display: inline-flex;
  flex: 1 1 0;
  align-items: center;
  justify-content: center;
  gap: 5px;
  height: 31px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

.card-btn--read {
  background: var(--bg-canvas);
  color: var(--text-primary);
}

.card-btn--read:hover {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.card-btn--dict {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.card-btn--dict:hover {
  border-color: var(--accent);
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}
</style>
