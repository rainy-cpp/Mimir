<script setup lang="ts">
/**
 * 题库入口与二级书本详情页（#/books）：
 * - 一级：BookshelfView（书架视图，按立体书本陈列与导入管理）；
 * - 二级：书本详情页（带「返回书架」与书本切换器，按 Test 与 听/读/写/说 分栏练习）；
 * - 三级：全屏阅读做题（ReadingPracticeView）与听力考试（ListeningExamView）。
 */
import { computed, onMounted, ref } from 'vue'
import {
  AlertTriangle,
  ArrowLeft,
  ArrowUpRight,
  BookOpen,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clock,
  Headphones,
  LoaderCircle,
  Mic,
  PenLine,
  X,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import { MATERIAL_STORAGE_KEY, useListeningStore } from '@/stores/listening'
import type { BookListeningItem, BookSpeakingSet, BookWritingTask } from '@/types/books'
import { writeStorage } from '@/utils/storage'
import BookshelfView from './BookshelfView.vue'
import ListeningExamView from './ListeningExamView.vue'
import ReadingPracticeView from './ReadingPracticeView.vue'

type SkillTab = 'listening' | 'reading' | 'writing' | 'speaking'

const app = useAppStore()
const books = useBooksStore()
const listening = useListeningStore()

const activeTab = ref<SkillTab>('listening')
const activeUnitGroup = ref<string>('ALL')
const expandedNotes = ref<Record<string, boolean>>({})
const zoomImageSrc = ref<string | null>(null)

function extractTestGroup(unitLabel: string): string {
  const match = unitLabel.match(/^(Test\s+\d+|Unit\s+\d+)/i)
  if (match && match[1]) return match[1]
  const dash = unitLabel.split(/\s*[-–·]\s*/)[0]?.trim()
  return dash || '其他'
}

const unitGroups = computed<string[]>(() => {
  const detail = books.activeDetail
  if (!detail) return []
  const seen = new Set<string>()
  const labels = [
    ...detail.listening.map((i) => i.unitLabel),
    ...detail.reading.map((i) => i.unitLabel),
    ...detail.writingTasks.map((i) => i.unitLabel),
    ...detail.speakingSets.map((i) => i.unitLabel),
  ]
  for (const label of labels) {
    if (label) seen.add(extractTestGroup(label))
  }
  return Array.from(seen)
})

function matchesGroup(unitLabel: string): boolean {
  if (activeUnitGroup.value === 'ALL') return true
  return extractTestGroup(unitLabel) === activeUnitGroup.value
}

const filteredListening = computed(() =>
  (books.activeDetail?.listening ?? []).filter((item) => matchesGroup(item.unitLabel)),
)
const filteredReading = computed(() =>
  (books.activeDetail?.reading ?? []).filter((item) => matchesGroup(item.unitLabel)),
)
const filteredWriting = computed(() =>
  (books.activeDetail?.writingTasks ?? []).filter((item) => matchesGroup(item.unitLabel)),
)
const filteredSpeaking = computed(() =>
  (books.activeDetail?.speakingSets ?? []).filter((item) => matchesGroup(item.unitLabel)),
)

const skillTabs = computed(() => [
  {
    id: 'listening' as const,
    label: '听力',
    icon: Headphones,
    count: filteredListening.value.length,
  },
  { id: 'reading' as const, label: '阅读', icon: BookOpen, count: filteredReading.value.length },
  { id: 'writing' as const, label: '写作', icon: PenLine, count: filteredWriting.value.length },
  { id: 'speaking' as const, label: '口语', icon: Mic, count: filteredSpeaking.value.length },
])

const activeListeningExamItem = computed<BookListeningItem | null>(() => {
  const id = books.activeListeningExamId
  if (!id) return null
  return books.activeDetail?.listening.find((item) => item.id === id) ?? null
})

function formatDuration(ms: number): string {
  if (!ms || ms <= 0) return '--:--'
  const totalSec = Math.round(ms / 1000)
  const min = Math.floor(totalSec / 60)
  const sec = totalSec % 60
  return `${String(min).padStart(2, '0')}:${String(sec).padStart(2, '0')}`
}

function cleanPromptMd(raw: string): string {
  return raw.replace(/!\[[^\]]*\]\([^)]+\)/g, '').trim()
}

function taskTypeLabel(taskType: string): string {
  if (taskType === 'academic_task1') return 'Academic Task 1'
  if (taskType === 'general_task1') return 'General Task 1'
  if (taskType === 'task2') return 'Task 2 议论文'
  return taskType
}

async function handleOpenBook(bookId: string): Promise<void> {
  activeUnitGroup.value = 'ALL'
  await books.openBook(bookId)
}

async function handleSwitchBook(event: Event): Promise<void> {
  const id = (event.target as HTMLSelectElement).value
  if (!id || id === books.activeBookId) return
  activeUnitGroup.value = 'ALL'
  await books.openBook(id)
}

async function openListeningItem(item: BookListeningItem): Promise<void> {
  writeStorage(MATERIAL_STORAGE_KEY, item.id)
  listening.currentMaterialId = item.id
  await listening.loadMaterials()
  listening.currentMaterialId = item.id
  await listening.loadSelectedMaterial()
  app.navigate('listening')
}

function openWritingTask(task: BookWritingTask): void {
  books.handoffToWriting(task)
}

function openSpeakingSet(set: BookSpeakingSet): void {
  books.handoffToSpeaking(set)
}

function toggleNotes(taskId: string): void {
  expandedNotes.value[taskId] = !expandedNotes.value[taskId]
}

onMounted(() => {
  void books.loadBooks()
})
</script>

<template>
  <!-- 三级：阅读做题全屏视图 -->
  <ReadingPracticeView
    v-if="books.activeReadingPassageId"
    :passage-id="books.activeReadingPassageId"
    @back="books.closeReadingPassage()"
  />

  <!-- 三级：听力考试（粗听做题）全屏视图 -->
  <ListeningExamView
    v-else-if="activeListeningExamItem"
    :item="activeListeningExamItem"
    @back="books.closeListeningExam()"
    @go-intensive="
      (item) => {
        books.closeListeningExam()
        void openListeningItem(item)
      }
    "
  />

  <!-- 一级：书架视图 -->
  <BookshelfView v-else-if="books.viewMode === 'shelf'" @open-book="handleOpenBook" />

  <!-- 二级：书本详情页面 -->
  <div v-else class="book-page">
    <!-- 书本页顶栏（返回书架 + 书本信息 + 快速换书） -->
    <header class="book-header">
      <div class="book-header__top">
        <button type="button" class="back-shelf-btn" @click="books.backToShelf()">
          <ArrowLeft :size="15" :stroke-width="2" aria-hidden="true" />
          返回书架
        </button>

        <select
          v-if="books.books.length > 1 && books.activeBookId"
          class="book-quick-switch"
          aria-label="切换其他题库书本"
          :value="books.activeBookId"
          @change="handleSwitchBook"
        >
          <option v-for="b in books.books" :key="b.id" :value="b.id">
            {{ b.title }}
          </option>
        </select>
      </div>

      <div v-if="books.activeDetail" class="book-hero">
        <div class="book-hero__badge">
          {{
            books.activeDetail.book.sourceType === 'cambridge_ielts'
              ? 'CAMBRIDGE IELTS'
              : 'QUESTION BANK'
          }}
        </div>
        <h1 class="book-hero__title font-editorial">{{ books.activeDetail.book.title }}</h1>
        <p v-if="books.activeDetail.book.description" class="book-hero__desc">
          {{ books.activeDetail.book.description }}
        </p>
        <div class="book-hero__stats tabular-nums">
          <span>听力 {{ books.activeDetail.book.listeningCount }}</span>
          <span>·</span>
          <span>阅读 {{ books.activeDetail.book.readingCount }}</span>
          <span>·</span>
          <span>写作 {{ books.activeDetail.book.writingCount }}</span>
          <span>·</span>
          <span>口语 {{ books.activeDetail.book.speakingCount }}</span>
        </div>
      </div>
    </header>

    <!-- 加载中 / 错误 -->
    <div v-if="books.detailLoading" class="book-state">
      <LoaderCircle :size="20" class="spin" />
      <p>正在打开书本内容…</p>
    </div>

    <div v-else-if="books.detailError" class="book-state">
      <AlertTriangle :size="20" />
      <p>{{ books.detailError }}</p>
      <button type="button" class="back-shelf-btn" @click="books.refreshActiveBook()">重试</button>
    </div>

    <!-- 书本科目内容区 -->
    <section v-else-if="books.activeDetail" class="bank-content">
      <div class="bank-toolbar">
        <div class="bank-tabs" role="tablist" aria-label="题库科目">
          <button
            v-for="tab in skillTabs"
            :key="tab.id"
            type="button"
            role="tab"
            class="bank-tab"
            :class="{ 'is-active': activeTab === tab.id }"
            :aria-selected="activeTab === tab.id"
            @click="activeTab = tab.id"
          >
            <component :is="tab.icon" :size="15" :stroke-width="1.85" aria-hidden="true" />
            <span>{{ tab.label }}</span>
            <span class="bank-tab__count tabular-nums">{{ tab.count }}</span>
          </button>
        </div>

        <div v-if="unitGroups.length > 1" class="unit-filter" role="group" aria-label="按套题筛选">
          <button
            type="button"
            class="unit-pill"
            :class="{ 'is-active': activeUnitGroup === 'ALL' }"
            @click="activeUnitGroup = 'ALL'"
          >
            全部
          </button>
          <button
            v-for="grp in unitGroups"
            :key="grp"
            type="button"
            class="unit-pill"
            :class="{ 'is-active': activeUnitGroup === grp }"
            @click="activeUnitGroup = grp"
          >
            {{ grp }}
          </button>
        </div>
      </div>

      <!-- 1. 听力列表 -->
      <div v-if="activeTab === 'listening'" class="item-grid">
        <article v-for="item in filteredListening" :key="item.id" class="item-card">
          <div class="item-card__meta">
            <span class="item-tag">{{ item.unitLabel || 'Listening' }}</span>
            <span class="item-subtle tabular-nums">
              <Clock :size="12" aria-hidden="true" />
              {{ formatDuration(item.durationMs) }}
              <template v-if="item.questionCount > 0"> · {{ item.questionCount }} 题</template>
            </span>
          </div>
          <h3 class="item-card__title">{{ item.title }}</h3>
          <div class="item-progress">
            <div class="item-progress__bar">
              <div
                class="item-progress__fill"
                :style="{
                  width: `${item.totalSentences ? Math.round((item.practicedSentences / item.totalSentences) * 100) : 0}%`,
                }"
              />
            </div>
            <span class="item-progress__text tabular-nums">
              {{ item.practicedSentences }} / {{ item.totalSentences }} 句
            </span>
          </div>
          <div class="item-card__foot item-card__foot--dual">
            <button type="button" class="item-action-btn" @click="books.openListeningExam(item.id)">
              {{ item.questionCount > 0 ? '考试做题' : '做题 / 答题卡' }}
            </button>
            <button
              type="button"
              class="item-action-btn item-action-btn--primary"
              @click="openListeningItem(item)"
            >
              逐句精听
              <ArrowUpRight :size="14" />
            </button>
          </div>
        </article>
        <p v-if="filteredListening.length === 0" class="bank-empty-inline">
          当前筛选下暂无听力材料。
        </p>
      </div>

      <!-- 2. 阅读列表 -->
      <div v-else-if="activeTab === 'reading'" class="item-grid">
        <article v-for="item in filteredReading" :key="item.id" class="item-card">
          <div class="item-card__meta">
            <span class="item-tag">{{ item.unitLabel || 'Reading' }}</span>
            <span v-if="item.latestScore !== null" class="score-pill tabular-nums">
              <CheckCircle2 :size="12" aria-hidden="true" />
              {{ item.latestCorrect }}/{{ item.latestTotal }} ({{ Math.round(item.latestScore) }}%)
            </span>
            <span v-else class="item-subtle tabular-nums">{{ item.questionCount }} 题</span>
          </div>
          <h3 class="item-card__title font-editorial">{{ item.title }}</h3>
          <div class="item-card__sub tabular-nums">
            <span>约 {{ item.wordCount }} 词</span>
            <span>·</span>
            <span>建议 {{ Math.round(item.timeLimitSec / 60) }} 分钟</span>
            <span>·</span>
            <span>{{ item.questionCount }} 道客观题</span>
          </div>
          <div class="item-card__foot">
            <button
              type="button"
              class="item-action-btn item-action-btn--primary"
              @click="books.openReadingPassage(item.id)"
            >
              {{ item.latestScore !== null ? '继续复盘 / 重做' : '开始做题' }}
              <ArrowUpRight :size="14" />
            </button>
          </div>
        </article>
        <p v-if="filteredReading.length === 0" class="bank-empty-inline">
          当前筛选下暂无阅读文章。
        </p>
      </div>

      <!-- 3. 写作列表 -->
      <div v-else-if="activeTab === 'writing'" class="essay-list">
        <article v-for="task in filteredWriting" :key="task.id" class="essay-card">
          <div class="essay-card__head">
            <div class="essay-card__tags">
              <span class="item-tag">{{ task.unitLabel }}</span>
              <span class="item-tag item-tag--muted">{{ taskTypeLabel(task.taskType) }}</span>
            </div>
            <button
              type="button"
              class="item-action-btn item-action-btn--primary"
              @click="openWritingTask(task)"
            >
              去写作练习
              <ArrowUpRight :size="14" />
            </button>
          </div>

          <h3 class="essay-card__title font-editorial">{{ task.title }}</h3>

          <div class="essay-card__body">
            <p class="essay-card__prompt">{{ cleanPromptMd(task.promptMd) }}</p>
            <figure v-if="task.imagePath" class="essay-chart">
              <img
                :src="toAudioUrl(task.imagePath)"
                :alt="task.title"
                loading="lazy"
                @click="zoomImageSrc = toAudioUrl(task.imagePath)"
              />
              <figcaption>点击图表放大查看</figcaption>
            </figure>
          </div>

          <div v-if="task.notesMd || task.sampleMd" class="essay-notes">
            <button type="button" class="essay-notes__toggle" @click="toggleNotes(task.id)">
              <span>审题要点与参考笔记</span>
              <ChevronUp v-if="expandedNotes[task.id]" :size="14" />
              <ChevronDown v-else :size="14" />
            </button>
            <div v-if="expandedNotes[task.id]" class="essay-notes__content">
              <p v-if="task.notesMd" class="pre-wrap">{{ task.notesMd }}</p>
              <div v-if="task.sampleMd" class="essay-sample">
                <strong>参考范文</strong>
                <p class="pre-wrap">{{ task.sampleMd }}</p>
              </div>
            </div>
          </div>
        </article>
        <p v-if="filteredWriting.length === 0" class="bank-empty-inline">
          当前筛选下暂无写作真题。
        </p>
      </div>

      <!-- 4. 口语套题列表 -->
      <div v-else class="speaking-list">
        <article v-for="sp in filteredSpeaking" :key="sp.id" class="speaking-card">
          <div class="essay-card__head">
            <div class="essay-card__tags">
              <span class="item-tag">{{ sp.unitLabel }}</span>
              <span class="item-tag item-tag--muted">Part 1 · 2 · 3 全套</span>
            </div>
            <button
              type="button"
              class="item-action-btn item-action-btn--primary"
              @click="openSpeakingSet(sp)"
            >
              去口语模拟
              <ArrowUpRight :size="14" />
            </button>
          </div>

          <h3 class="essay-card__title font-editorial">{{ sp.title }}</h3>

          <div class="speaking-parts">
            <div v-if="sp.part1Questions.length" class="speaking-part">
              <h4>Part 1 · 日常问答</h4>
              <ul>
                <li v-for="(q, idx) in sp.part1Questions" :key="idx">{{ q }}</li>
              </ul>
            </div>

            <div v-if="sp.part2CueCard" class="speaking-part speaking-part--cue">
              <h4>Part 2 · 题卡</h4>
              <p class="pre-wrap">{{ sp.part2CueCard }}</p>
            </div>

            <div v-if="sp.part3Questions.length" class="speaking-part">
              <h4>Part 3 · 讨论</h4>
              <ul>
                <li v-for="(q, idx) in sp.part3Questions" :key="idx">{{ q }}</li>
              </ul>
            </div>
          </div>
        </article>
        <p v-if="filteredSpeaking.length === 0" class="bank-empty-inline">
          当前筛选下暂无口语套题。
        </p>
      </div>
    </section>

    <!-- 图表放大 Lightbox -->
    <div
      v-if="zoomImageSrc"
      class="chart-lightbox"
      role="dialog"
      aria-modal="true"
      aria-label="图表预览"
      @click="zoomImageSrc = null"
    >
      <button
        type="button"
        class="chart-lightbox__close"
        aria-label="关闭预览"
        @click.stop="zoomImageSrc = null"
      >
        <X :size="18" />
      </button>
      <img :src="zoomImageSrc" alt="写作真题图表放大预览" @click.stop />
    </div>
  </div>
</template>

<style scoped>
.book-page {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
  padding-bottom: 32px;
}

.book-header {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 20px;
  border: 1px solid var(--border-subtle);
  border-radius: 22px;
  background: var(--hero-bg);
  color: #ffffff;
}

.book-header__top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.back-shelf-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 12px;
  border: 1px solid rgba(255, 255, 255, 0.2);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.08);
  color: #ffffff;
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

.back-shelf-btn:hover {
  border-color: rgba(255, 255, 255, 0.4);
  background: rgba(255, 255, 255, 0.16);
}

.book-quick-switch {
  height: 32px;
  padding: 0 12px;
  border: 1px solid rgba(255, 255, 255, 0.2);
  border-radius: 999px;
  background: rgba(15, 23, 42, 0.55);
  color: #f8fafc;
  font-size: 12px;
  font-weight: 600;
}

.book-hero {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.book-hero__badge {
  align-self: flex-start;
  padding: 2px 8px;
  border: 1px solid rgba(253, 230, 138, 0.35);
  border-radius: 999px;
  background: rgba(253, 230, 138, 0.12);
  color: #fde68a;
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.08em;
}

.book-hero__title {
  margin: 2px 0 0;
  font-size: 24px;
  font-weight: 700;
  line-height: 1.25;
  color: #ffffff;
}

.book-hero__desc {
  margin: 0;
  font-size: 12.5px;
  color: rgba(226, 232, 240, 0.78);
  line-height: 1.5;
}

.book-hero__stats {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 4px;
  font-size: 11.5px;
  font-weight: 600;
  color: rgba(253, 230, 138, 0.9);
}

.book-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 40px 20px;
  border: 1px dashed var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
  color: var(--text-secondary);
}

/* Toolbar & Content */
.bank-content {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.bank-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

.bank-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.bank-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 34px;
  padding: 0 12px;
  border-radius: 12px;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.bank-tab:hover:not(.is-active) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.bank-tab.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.bank-tab__count {
  padding: 1px 6px;
  border-radius: 999px;
  background: color-mix(in srgb, currentColor 14%, transparent);
  font-size: 10.5px;
}

.unit-filter {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.unit-pill {
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.unit-pill.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.item-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(280px, 1fr));
  gap: 10px;
}

.item-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 15px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.item-card__meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.item-tag {
  display: inline-flex;
  align-items: center;
  padding: 2px 9px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.item-tag--muted {
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.item-subtle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.score-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border-radius: 999px;
  background: color-mix(in srgb, #10b981 14%, transparent);
  color: #059669;
  font-size: 11px;
  font-weight: 700;
}

.item-card__title {
  margin: 0;
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 600;
  line-height: 1.35;
}

.item-card__sub {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  color: var(--text-muted);
  font-size: 12px;
}

.item-progress {
  display: flex;
  align-items: center;
  gap: 8px;
}

.item-progress__bar {
  flex: 1;
  height: 5px;
  border-radius: 999px;
  background: var(--bg-subtle);
  overflow: hidden;
}

.item-progress__fill {
  height: 100%;
  border-radius: 999px;
  background: var(--accent);
}

.item-progress__text {
  font-size: 11px;
  color: var(--text-muted);
}

.item-card__foot {
  margin-top: auto;
  display: flex;
  justify-content: flex-end;
  gap: 6px;
}

.item-card__foot--dual {
  flex-wrap: wrap;
}

.item-action-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

.item-action-btn:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.item-action-btn--primary {
  border-color: transparent;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.item-action-btn--primary:hover {
  opacity: 0.92;
  color: var(--accent-solid-fg);
}

.essay-list,
.speaking-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.essay-card,
.speaking-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 18px 20px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

.essay-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.essay-card__tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.essay-card__title {
  margin: 0;
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 600;
  line-height: 1.3;
}

.essay-card__body {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 14px;
}

@media (min-width: 960px) {
  .essay-card__body:has(.essay-chart) {
    grid-template-columns: minmax(0, 1fr) minmax(260px, 380px);
    align-items: start;
  }
}

.essay-card__prompt {
  margin: 0;
  white-space: pre-wrap;
  color: var(--text-primary);
  font-size: 13.5px;
  line-height: 1.75;
}

.essay-chart {
  margin: 0;
  padding: 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: #ffffff;
  text-align: center;
}

.essay-chart img {
  display: block;
  width: 100%;
  max-height: 280px;
  object-fit: contain;
  border-radius: 8px;
  cursor: zoom-in;
}

.essay-chart figcaption {
  margin-top: 6px;
  color: #64748b;
  font-size: 11px;
}

.essay-notes {
  border-top: 1px solid var(--border-subtle);
  padding-top: 10px;
}

.essay-notes__toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.essay-notes__content {
  margin-top: 8px;
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.7;
}

.essay-sample {
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid var(--border-subtle);
}

.speaking-parts {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 12px;
}

.speaking-part {
  padding: 13px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-canvas);
}

.speaking-part--cue {
  border-color: color-mix(in srgb, var(--accent) 40%, var(--border-subtle));
  background: color-mix(in srgb, var(--accent-soft) 45%, var(--bg-surface));
}

.speaking-part h4 {
  margin: 0 0 8px;
  color: var(--accent);
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.03em;
}

.speaking-part ul {
  margin: 0;
  padding-left: 17px;
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.65;
}

.speaking-part p {
  margin: 0;
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.7;
}

.pre-wrap {
  white-space: pre-wrap;
  margin: 0;
}

.bank-empty-inline {
  grid-column: 1 / -1;
  padding: 28px;
  color: var(--text-muted);
  text-align: center;
  font-size: 13px;
}

.chart-lightbox {
  position: fixed;
  inset: 0;
  z-index: 90;
  display: grid;
  place-items: center;
  padding: 28px;
  background: rgba(0, 0, 0, 0.72);
}

.chart-lightbox img {
  max-width: min(92vw, 1100px);
  max-height: 86vh;
  border: 1px solid var(--border-strong);
  border-radius: var(--ui-radius-lg);
  background: #ffffff;
  padding: 12px;
}

.chart-lightbox__close {
  position: fixed;
  top: 20px;
  right: 20px;
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.16);
  color: #ffffff;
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
