<script setup lang="ts">
/**
 * 写作训练 Hub（#/writing）：极简 3 模式 —— 单句仿写 / 小作文专题 / 大作文与自由短文。
 * - 小作文专题直接读取当前课本的 Task 1 真题（支持换书与按 Test 切换），并保留「书信引导」子项；
 * - 大作文同样支持直接选取当前课本的 Task 2 真题或自由命题。
 */
import { computed, onMounted, ref, watch, type Component } from 'vue'
import { BookOpen, ChevronDown, ChevronUp, FileText, Mail, PencilLine, X } from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { useBookshelfModal } from '@/composables/useBookshelfModal'
import { useBooksStore } from '@/stores/books'
import type { BookWritingTask } from '@/types/books'
import FreeEssayEditor from './components/FreeEssayEditor.vue'
import GuidedWriting from './components/GuidedWriting.vue'
import SentenceImitation from './components/SentenceImitation.vue'

type WritingHubMode = 'imitation' | 'task1' | 'essay'
type Task1SubMode = 'book' | 'letter'

interface ModeTab {
  id: WritingHubMode
  label: string
  icon: Component
}

const MODES: ModeTab[] = [
  { id: 'imitation', label: '单句练习', icon: PencilLine },
  { id: 'task1', label: '小作文', icon: Mail },
  { id: 'essay', label: '大作文 / 短文', icon: FileText },
]

const booksStore = useBooksStore()
const bookshelfModal = useBookshelfModal()

function initialMode(): WritingHubMode {
  const pending = booksStore.pendingWritingTask
  if (!pending) return 'imitation'
  return pending.taskType === 'task2' ? 'essay' : 'task1'
}

const mode = ref<WritingHubMode>(initialMode())
const task1SubMode = ref<Task1SubMode>('book')
const selectedTask1Id = ref<string | null>(null)
const selectedTask2Id = ref<string | null>(null)
const showTask1Notes = ref(false)
const showTask2Notes = ref(false)
const zoomImageSrc = ref<string | null>(null)

const bookTask1List = computed<BookWritingTask[]>(() =>
  (booksStore.activeDetail?.writingTasks ?? []).filter(
    (t) => t.taskType === 'academic_task1' || t.taskType === 'general_task1',
  ),
)

const bookTask2List = computed<BookWritingTask[]>(() =>
  (booksStore.activeDetail?.writingTasks ?? []).filter((t) => t.taskType === 'task2'),
)

const activeTask1 = computed<BookWritingTask | null>(() => {
  const list = bookTask1List.value
  if (list.length === 0) return null
  return list.find((t) => t.id === selectedTask1Id.value) ?? list[0] ?? null
})

const activeTask2 = computed<BookWritingTask | null>(() => {
  if (!selectedTask2Id.value) return null
  return bookTask2List.value.find((t) => t.id === selectedTask2Id.value) ?? null
})

function shortUnit(unitLabel: string): string {
  const match = unitLabel.match(/^(Test\s+\d+|Unit\s+\d+)/i)
  return match && match[1] ? match[1] : unitLabel
}

function cleanPromptText(raw: string): string {
  return raw.replace(/!\[[^\]]*\]\([^)]+\)/g, '').trim()
}

function selectTask1(id: string): void {
  selectedTask1Id.value = id
  showTask1Notes.value = false
}

function selectTask2(id: string): void {
  selectedTask2Id.value = id
  showTask2Notes.value = false
}

watch(
  () => booksStore.pendingWritingTask,
  (task) => {
    if (!task) return
    if (task.taskType === 'task2') {
      mode.value = 'essay'
      selectedTask2Id.value = task.id
    } else {
      mode.value = 'task1'
      task1SubMode.value = 'book'
      selectedTask1Id.value = task.id
    }
    booksStore.clearPendingWritingTask()
  },
  { immediate: true },
)

watch(
  () => booksStore.activeBookId,
  () => {
    selectedTask1Id.value = null
    selectedTask2Id.value = null
    showTask1Notes.value = false
    showTask2Notes.value = false
  },
)

onMounted(() => {
  if (!booksStore.loaded && !booksStore.loading) {
    void booksStore.loadBooks()
  }
})
</script>

<template>
  <div class="writing-hub" :data-mode="mode">
    <!-- 极简顶栏：标题 + 模式分段切换 -->
    <header class="wh-top">
      <h1 class="wh-title font-editorial">写作训练</h1>
      <div class="wh-tabs" role="tablist" aria-label="写作模式">
        <button
          v-for="item in MODES"
          :id="`writing-tab-${item.id}`"
          :key="item.id"
          type="button"
          role="tab"
          class="wh-tab"
          :class="{ 'is-active': mode === item.id }"
          :aria-selected="mode === item.id"
          @click="mode = item.id"
        >
          <component :is="item.icon" :size="15" :stroke-width="1.85" aria-hidden="true" />
          <span>{{ item.label }}</span>
        </button>
      </div>
    </header>

    <div class="writing-panels">
      <!-- 1. 单句仿写 -->
      <section v-show="mode === 'imitation'" role="tabpanel" class="writing-panel">
        <SentenceImitation />
      </section>

      <!-- 2. 小作文专题（直选题库 Task 1 + 书信引导） -->
      <section v-show="mode === 'task1'" role="tabpanel" class="writing-panel">
        <div class="topic-bar">
          <div class="sub-switch" role="tablist" aria-label="小作文类型">
            <button
              type="button"
              role="tab"
              class="sub-pill"
              :class="{ 'is-active': task1SubMode === 'book' }"
              @click="task1SubMode = 'book'"
            >
              题库小作文 ({{ bookTask1List.length }})
            </button>
            <button
              type="button"
              role="tab"
              class="sub-pill"
              :class="{ 'is-active': task1SubMode === 'letter' }"
              @click="task1SubMode = 'letter'"
            >
              书信引导
            </button>
          </div>

          <div v-if="task1SubMode === 'book'" class="book-pick-group">
            <button
              type="button"
              class="book-pick-btn"
              title="打开书架切换课本"
              @click="bookshelfModal.openBookshelfModal()"
            >
              <BookOpen :size="13" />
              <span>{{ booksStore.activeBook?.title ?? '选择课本' }}</span>
            </button>

            <div v-if="bookTask1List.length > 0" class="test-pills">
              <button
                v-for="task in bookTask1List"
                :key="task.id"
                type="button"
                class="test-pill"
                :class="{ 'is-active': activeTask1?.id === task.id }"
                @click="selectTask1(task.id)"
              >
                {{ shortUnit(task.unitLabel) }}
              </button>
            </div>
          </div>
        </div>

        <template v-if="task1SubMode === 'book'">
          <div v-if="activeTask1" class="prompt-card">
            <div class="prompt-card__head">
              <span class="prompt-badge">{{ activeTask1.unitLabel }}</span>
              <h2 class="prompt-title font-editorial">{{ activeTask1.title }}</h2>
              <button
                v-if="activeTask1.notesMd"
                type="button"
                class="notes-toggle"
                @click="showTask1Notes = !showTask1Notes"
              >
                <span>审题要点</span>
                <ChevronUp v-if="showTask1Notes" :size="13" />
                <ChevronDown v-else :size="13" />
              </button>
            </div>

            <div class="prompt-card__body">
              <p class="prompt-text">{{ cleanPromptText(activeTask1.promptMd) }}</p>
              <figure v-if="activeTask1.imagePath" class="prompt-chart">
                <img
                  :src="toAudioUrl(activeTask1.imagePath)"
                  :alt="activeTask1.title"
                  @click="zoomImageSrc = toAudioUrl(activeTask1.imagePath)"
                />
              </figure>
            </div>

            <p v-if="showTask1Notes && activeTask1.notesMd" class="prompt-notes">
              {{ activeTask1.notesMd }}
            </p>
          </div>

          <div v-else class="empty-bar">
            <span>当前课本暂无小作文题目</span>
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              @click="bookshelfModal.openBookshelfModal()"
            >
              切换课本
            </button>
          </div>

          <FreeEssayEditor
            :preset-title="activeTask1 ? `${activeTask1.unitLabel} - ${activeTask1.title}` : ''"
            :min-words-hint="150"
          />
        </template>

        <GuidedWriting v-else />
      </section>

      <!-- 3. 大作文 / 自由短文（支持直选题库 Task 2 或自由命题） -->
      <section v-show="mode === 'essay'" role="tabpanel" class="writing-panel">
        <div class="topic-bar">
          <div class="book-pick-group">
            <button
              type="button"
              class="book-pick-btn"
              title="打开书架切换课本"
              @click="bookshelfModal.openBookshelfModal()"
            >
              <BookOpen :size="13" />
              <span>{{ booksStore.activeBook?.title ?? '选择课本' }}</span>
            </button>

            <div class="test-pills">
              <button
                type="button"
                class="test-pill"
                :class="{ 'is-active': selectedTask2Id === null }"
                @click="selectedTask2Id = null"
              >
                自由命题
              </button>
              <button
                v-for="task in bookTask2List"
                :key="task.id"
                type="button"
                class="test-pill"
                :class="{ 'is-active': selectedTask2Id === task.id }"
                @click="selectTask2(task.id)"
              >
                {{ shortUnit(task.unitLabel) }}
              </button>
            </div>
          </div>
        </div>

        <div v-if="activeTask2" class="prompt-card">
          <div class="prompt-card__head">
            <span class="prompt-badge">{{ activeTask2.unitLabel }}</span>
            <h2 class="prompt-title font-editorial">{{ activeTask2.title }}</h2>
            <button
              v-if="activeTask2.notesMd"
              type="button"
              class="notes-toggle"
              @click="showTask2Notes = !showTask2Notes"
            >
              <span>审题要点</span>
              <ChevronUp v-if="showTask2Notes" :size="13" />
              <ChevronDown v-else :size="13" />
            </button>
          </div>
          <p class="prompt-text">{{ cleanPromptText(activeTask2.promptMd) }}</p>
          <p v-if="showTask2Notes && activeTask2.notesMd" class="prompt-notes">
            {{ activeTask2.notesMd }}
          </p>
        </div>

        <FreeEssayEditor
          :preset-title="activeTask2 ? `${activeTask2.unitLabel} - ${activeTask2.title}` : ''"
          :min-words-hint="250"
        />
      </section>
    </div>

    <!-- 图表点击放大 -->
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
      <img :src="zoomImageSrc" alt="小作文图表放大预览" @click.stop />
    </div>
  </div>
</template>

<style scoped>
.writing-hub {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.wh-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.wh-title {
  margin: 0;
  font-size: 24px;
  font-weight: 700;
  color: var(--text-primary);
  letter-spacing: -0.02em;
}

.wh-tabs {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 4px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
}

.wh-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 34px;
  padding: 0 14px;
  border-radius: 999px;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.wh-tab:hover:not(.is-active) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.wh-tab.is-active {
  background: var(--hero-bg);
  color: #ffffff;
}

.writing-panels,
.writing-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

/* 题库专题选条 */
.topic-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.sub-switch {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.sub-pill {
  height: 28px;
  padding: 0 11px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
}

.sub-pill.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.book-pick-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.book-pick-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.book-pick-btn:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.test-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.test-pill {
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.test-pill.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

/* 题目卡 */
.prompt-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.prompt-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.prompt-badge {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.prompt-title {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  color: var(--text-primary);
}

.notes-toggle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin-left: auto;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
}

.prompt-card__body {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
}

@media (min-width: 900px) {
  .prompt-card__body:has(.prompt-chart) {
    grid-template-columns: minmax(0, 1fr) minmax(240px, 360px);
    align-items: start;
  }
}

.prompt-text {
  margin: 0;
  white-space: pre-wrap;
  font-size: 13.5px;
  line-height: 1.7;
  color: var(--text-primary);
}

.prompt-chart {
  margin: 0;
  padding: 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: #ffffff;
}

.prompt-chart img {
  display: block;
  width: 100%;
  max-height: 260px;
  object-fit: contain;
  cursor: zoom-in;
}

.prompt-notes {
  margin: 0;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bg-subtle);
  white-space: pre-wrap;
  font-size: 12px;
  line-height: 1.65;
  color: var(--text-secondary);
}

.empty-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 16px;
  border: 1px dashed var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  font-size: 13px;
  color: var(--text-muted);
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
</style>
