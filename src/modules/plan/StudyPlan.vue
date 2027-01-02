<script setup lang="ts">
/**
 * 学习计划工作台（极简双分区结构）：
 * 1. 今日计划：核心概览指标 → 今日学习计划清单 + 复习参数设置（深度数据分析已独立至 AnalyticsModal）；
 * 2. Anki 卡片复习：统一承接书本切换器（BookSwitcher）、FSRS 卡片复习（单词/句子）与今日到期词汇听写。
 */
import { computed, onMounted, ref, shallowRef, watch } from 'vue'
import {
  ArrowRight,
  BarChart3,
  CalendarDays,
  Check,
  Clock3,
  Flame,
  Gauge,
  Headphones,
  Info,
  Layers,
  LoaderCircle,
  Plus,
  RefreshCw,
  Sparkles,
  Target,
  Trash2,
  Volume2,
} from 'lucide-vue-next'
import BookSwitcher from '@/components/BookSwitcher.vue'
import DailyStudyPlanCard from '@/components/DailyStudyPlanCard.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import StatePanel from '@/components/StatePanel.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import ReviewView from '@/modules/review/ReviewView.vue'
import VocabDictationView from '@/modules/vocab/VocabDictationView.vue'
import { listVocabPassages, type DictationSource, type VocabPassageSummary } from '@/api/vocab'
import { useAnalyticsModal } from '@/composables/useAnalyticsModal'
import { useAppStore } from '@/stores/app'
import { useSettingsStore } from '@/stores/settings'
import { useStudyPlanStore } from '@/stores/studyPlan'
import type { RouteName } from '@/router'
import { formatAccuracy, formatDateLabel } from '@/utils/format'
import { readStorage, writeStorage } from '@/utils/storage'
import {
  DAILY_REVIEW_GOALS,
  describeExamCountdown,
  remainingReviewCount,
  type DailyReviewGoal,
} from '@/utils/studyPlan'

type PlanTab = 'plan' | 'anki'
type AnkiMode = 'cards' | 'dictation'
type TaskModuleTag = '复习' | '精听' | '阅读' | '写作' | '口语' | '模考'

interface DailyPlanTask {
  id: string
  title: string
  tag: TaskModuleTag
  minutes: number
  done: boolean
}

const TASKS_STORAGE_KEY = 'mimir:plan-tasks:v1'
const MODULE_TAGS: TaskModuleTag[] = ['复习', '精听', '阅读', '写作', '口语', '模考']
const TAG_ROUTES: Record<TaskModuleTag, RouteName | 'anki'> = {
  复习: 'anki',
  精听: 'listening',
  阅读: 'books',
  写作: 'writing',
  口语: 'speaking',
  模考: 'mock',
}

const app = useAppStore()
const settings = useSettingsStore()
const studyPlan = useStudyPlanStore()
const analyticsModal = useAnalyticsModal()

const activeTab = ref<PlanTab>('plan')
const ankiMode = ref<AnkiMode>('cards')
const vocabPassages = shallowRef<VocabPassageSummary[]>([])
const dueDictationChapter = ref<string | null>(null)
const dueDictationSource = computed<DictationSource>(() => ({
  kind: 'fsrs_due',
  limit: 40,
  chapter: dueDictationChapter.value,
}))

function todayKey(): string {
  const now = new Date()
  const y = now.getFullYear()
  const m = String(now.getMonth() + 1).padStart(2, '0')
  const d = String(now.getDate()).padStart(2, '0')
  return `${y}-${m}-${d}`
}

function loadTodayTasks(): DailyPlanTask[] {
  const raw = readStorage(TASKS_STORAGE_KEY)
  if (!raw) return []
  try {
    const parsed = JSON.parse(raw) as { date?: string; items?: DailyPlanTask[] }
    if (!Array.isArray(parsed.items)) return []
    if (parsed.date === todayKey()) return parsed.items
    // 跨天时仅保留未完成任务，自动清理前一天已完成项
    return parsed.items.filter((item) => !item.done)
  } catch {
    return []
  }
}

const tasks = ref<DailyPlanTask[]>(loadTodayTasks())
const newTaskTitle = ref('')
const newTaskTag = ref<TaskModuleTag>('精听')
const newTaskMinutes = ref(15)

function saveTasks(): void {
  writeStorage(
    TASKS_STORAGE_KEY,
    JSON.stringify({
      date: todayKey(),
      items: tasks.value,
    }),
  )
}

const overview = computed(() => app.overview)
const goal = computed(() => studyPlan.plan.dailyReviewGoal)
const todayReviews = computed(() => overview.value?.todayReviews ?? 0)
const dueCount = computed(() => overview.value?.dueCount ?? 0)
const remaining = computed(() => remainingReviewCount(goal.value, todayReviews.value))
const goalPercent = computed(() =>
  Math.min(100, Math.round((todayReviews.value / Math.max(1, goal.value)) * 100)),
)
const examCountdown = computed(() => describeExamCountdown(studyPlan.plan.examDate))
const todayLabel = computed(() => formatDateLabel(new Date()))
const showLoading = computed(() => app.overviewLoading && !app.overview)
const showError = computed(() => Boolean(app.overviewError) && !app.overview)
const showStale = computed(() => Boolean(app.overviewError) && Boolean(app.overview))

const completedTaskCount = computed(() => tasks.value.filter((t) => t.done).length)
const totalPlanMinutes = computed(() => tasks.value.reduce((sum, t) => sum + t.minutes, 0))
const taskPercent = computed(() =>
  tasks.value.length > 0 ? Math.round((completedTaskCount.value / tasks.value.length) * 100) : 0,
)

async function loadVocabPassages(): Promise<void> {
  try {
    vocabPassages.value = await listVocabPassages()
  } catch {
    /* 章节列表加载失败时仍可使用全局到期听写 */
  }
}

async function refreshAll(): Promise<void> {
  await Promise.all([app.refreshOverview(), loadVocabPassages()])
  if (app.overviewError && app.overview) {
    app.toast('error', `刷新今日数据失败：${app.overviewError}`)
  }
}

function chooseGoal(option: DailyReviewGoal): void {
  if (option === studyPlan.plan.dailyReviewGoal) return
  studyPlan.setDailyReviewGoal(option)
  app.toast('success', `每日复习目标已设为 ${option} 张`)
}

function onExamDateChange(event: Event): void {
  const input = event.target as HTMLInputElement
  if (!input.value) {
    if (studyPlan.plan.examDate !== null) {
      studyPlan.clearExamDate()
      app.toast('success', '已清除考试日期')
    }
    return
  }
  if (!studyPlan.setExamDate(input.value)) {
    input.value = studyPlan.plan.examDate ?? ''
    return
  }
  app.toast('success', '考试日期已保存')
}

function clearExamDate(): void {
  if (studyPlan.plan.examDate === null) return
  studyPlan.clearExamDate()
  app.toast('success', '已清除考试日期')
}

function setRandomAccent(value: boolean): void {
  settings.setRandomAccent(value)
}

function addTask(): void {
  const title = newTaskTitle.value.trim()
  if (!title) return
  const minutes = Math.min(180, Math.max(5, Math.round(Number(newTaskMinutes.value) || 15)))
  tasks.value = [
    ...tasks.value,
    {
      id: `task_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 5)}`,
      title,
      tag: newTaskTag.value,
      minutes,
      done: false,
    },
  ]
  newTaskTitle.value = ''
  saveTasks()
}

function toggleTask(id: string): void {
  tasks.value = tasks.value.map((t) => (t.id === id ? { ...t, done: !t.done } : t))
  saveTasks()
}

function removeTask(id: string): void {
  tasks.value = tasks.value.filter((t) => t.id !== id)
  saveTasks()
}

function generateSmartPlan(): void {
  const items: DailyPlanTask[] = []
  const now = Date.now()
  if (dueCount.value > 0) {
    const count = Math.min(dueCount.value, Math.max(remaining.value, 1))
    items.push({
      id: `smart_${now}_1`,
      title: `清空今日到期 Anki 卡片（${count} 张）`,
      tag: '复习',
      minutes: Math.max(5, Math.ceil(count * 0.8)),
      done: false,
    })
  }
  items.push(
    {
      id: `smart_${now}_2`,
      title: '完成 1 段听力精听并听写 5 句关键句',
      tag: '精听',
      minutes: 15,
      done: false,
    },
    {
      id: `smart_${now}_3`,
      title: '精读 1 篇真题文章，划词收藏陌生高频词',
      tag: '阅读',
      minutes: 20,
      done: false,
    },
    {
      id: `smart_${now}_4`,
      title: '完成 3 句单句仿写或 1 篇题库小作文',
      tag: '写作',
      minutes: 15,
      done: false,
    },
  )
  tasks.value = items
  saveTasks()
  app.toast('success', `已生成 ${items.length} 项今日学习计划`)
}

function goTaskTarget(tag: TaskModuleTag): void {
  const dest = TAG_ROUTES[tag]
  if (dest === 'anki') {
    activeTab.value = 'anki'
    return
  }
  app.navigate(dest)
}

watch(activeTab, (tab) => {
  if (tab === 'plan') {
    void app.refreshOverview()
  } else if (tab === 'anki' && vocabPassages.value.length === 0) {
    void loadVocabPassages()
  }
})

onMounted(() => {
  void app.refreshOverview()
  void loadVocabPassages()
})
</script>

<template>
  <div class="plan-page">
    <!-- 顶部紧凑栏：标题 + 双分区切换（今日计划 / Anki 卡片复习）+ 独立学情分析入口 -->
    <header class="plan-topbar">
      <div class="plan-topbar__left">
        <h1 class="plan-title">学习计划</h1>
        <div class="plan-tabs" role="tablist" aria-label="学习计划分区">
          <button
            type="button"
            role="tab"
            class="plan-tab"
            :class="{ 'is-active': activeTab === 'plan' }"
            :aria-selected="activeTab === 'plan'"
            @click="activeTab = 'plan'"
          >
            <CalendarDays :size="14" :stroke-width="1.9" aria-hidden="true" />
            <span>今日计划</span>
          </button>
          <button
            type="button"
            role="tab"
            class="plan-tab"
            :class="{ 'is-active': activeTab === 'anki' }"
            :aria-selected="activeTab === 'anki'"
            @click="activeTab = 'anki'"
          >
            <Layers :size="14" :stroke-width="1.9" aria-hidden="true" />
            <span>Anki 卡片复习</span>
            <span v-if="dueCount > 0" class="plan-tab__badge tabular-nums">{{ dueCount }}</span>
          </button>
        </div>
      </div>

      <div class="plan-topbar__right">
        <button
          type="button"
          class="btn btn-secondary btn-sm plan-analytics-btn"
          @click="analyticsModal.openAnalyticsModal('overview')"
        >
          <BarChart3 :size="14" :stroke-width="1.9" aria-hidden="true" />
          学习统计
        </button>
        <span v-if="examCountdown.state !== 'none'" class="plan-chip plan-chip--accent">
          <Target :size="12" aria-hidden="true" />
          {{ examCountdown.state === 'today' ? '今天考试' : examCountdown.label }}
        </span>
        <span class="plan-chip">
          <CalendarDays :size="12" aria-hidden="true" />
          {{ todayLabel }}
        </span>
        <button
          v-if="activeTab === 'plan'"
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="app.overviewLoading"
          @click="refreshAll"
        >
          <LoaderCircle
            v-if="app.overviewLoading"
            :size="14"
            class="animate-spin"
            aria-hidden="true"
          />
          <RefreshCw v-else :size="14" :stroke-width="2" aria-hidden="true" />
          刷新
        </button>
      </div>
    </header>

    <!-- ======================= 分区 1：今日计划 ======================= -->
    <template v-if="activeTab === 'plan'">
      <div v-if="showLoading" class="plan-loading" aria-busy="true">
        <div class="kpi-grid">
          <div v-for="n in 4" :key="n" class="paper-card kpi-card">
            <SkeletonBlock width="45%" height="11px" />
            <SkeletonBlock width="60%" height="28px" />
          </div>
        </div>
        <div class="paper-card plan-skeleton">
          <SkeletonBlock width="30%" height="16px" />
          <SkeletonBlock height="110px" />
        </div>
      </div>

      <StatePanel
        v-else-if="showError"
        tone="error"
        title="学习数据暂时加载失败"
        :description="app.overviewError ?? '请稍后重试。'"
      >
        <button
          type="button"
          class="btn btn-primary"
          :disabled="app.overviewLoading"
          @click="refreshAll"
        >
          <RefreshCw :size="15" aria-hidden="true" />
          重试
        </button>
        <button type="button" class="btn btn-secondary" @click="app.navigate('listening')">
          <Headphones :size="15" aria-hidden="true" />
          去精听
        </button>
      </StatePanel>

      <template v-else-if="overview">
        <p v-if="showStale" class="plan-stale" role="status">
          <Info :size="14" aria-hidden="true" />
          今日数据可能不是最新（{{ app.overviewError }}）。
          <button type="button" @click="refreshAll">重试</button>
        </p>

        <!-- 1. 四项去重核心统计指标 -->
        <section class="kpi-grid" aria-label="核心学习数据">
          <button
            type="button"
            class="paper-card kpi-card kpi-card--action"
            @click="activeTab = 'anki'"
          >
            <div class="kpi-card__top">
              <span class="kpi-card__label">到期待复习</span>
              <Layers :size="14" class="kpi-card__icon kpi-card__icon--accent" aria-hidden="true" />
            </div>
            <div class="kpi-card__val-row">
              <strong class="kpi-card__val tabular-nums">{{ dueCount }}<small>张</small></strong>
              <span class="kpi-card__link">
                去刷卡
                <ArrowRight :size="12" aria-hidden="true" />
              </span>
            </div>
          </button>

          <div class="paper-card kpi-card">
            <div class="kpi-card__top">
              <span class="kpi-card__label">今日复习进度</span>
              <Target :size="14" class="kpi-card__icon" aria-hidden="true" />
            </div>
            <div class="kpi-card__val-row">
              <strong class="kpi-card__val tabular-nums">
                {{ todayReviews }}<small>/ {{ goal }} 张</small>
              </strong>
              <span class="kpi-card__sub tabular-nums">{{ goalPercent }}%</span>
            </div>
            <div class="kpi-bar" aria-hidden="true">
              <span class="kpi-bar__fill" :style="{ width: `${goalPercent}%` }"></span>
            </div>
          </div>

          <div class="paper-card kpi-card">
            <div class="kpi-card__top">
              <span class="kpi-card__label">连续学习</span>
              <Flame :size="14" class="kpi-card__icon" aria-hidden="true" />
            </div>
            <div class="kpi-card__val-row">
              <strong class="kpi-card__val tabular-nums">
                {{ overview.streakDays }}<small>天</small>
              </strong>
              <span class="kpi-card__sub tabular-nums">
                今日听写 {{ overview.todayDictations }} 句
              </span>
            </div>
          </div>

          <div class="paper-card kpi-card">
            <div class="kpi-card__top">
              <span class="kpi-card__label">听写平均准确率</span>
              <Gauge :size="14" class="kpi-card__icon" aria-hidden="true" />
            </div>
            <div class="kpi-card__val-row">
              <strong class="kpi-card__val tabular-nums">
                {{ formatAccuracy(overview.averageAccuracy) }}<small>%</small>
              </strong>
              <span class="kpi-card__sub">
                {{ overview.averageAccuracy >= 85 ? '表现稳健' : '可加强精听' }}
              </span>
            </div>
          </div>
        </section>

        <!-- 1.5 跨模块每日学习计划引擎卡片（预算滑块 / 强度预设 / 休假保护 / 断更恢复） -->
        <DailyStudyPlanCard
          @open-anki="activeTab = 'anki'"
          @navigate="(dest) => app.navigate(dest)"
          @plan-updated="() => void app.refreshOverview()"
        />

        <!-- 2. 制作学习计划（左：今日计划清单；右：目标与参数配置） -->
        <div class="planner-grid">
          <section class="paper-card planner-card" aria-labelledby="planner-list-title">
            <header class="planner-head">
              <div>
                <h2 id="planner-list-title" class="planner-title">今日学习计划</h2>
                <p v-if="tasks.length > 0" class="planner-meta tabular-nums">
                  已完成 {{ completedTaskCount }} / {{ tasks.length }} 项 · 预计
                  {{ totalPlanMinutes }} 分钟
                </p>
              </div>
              <button type="button" class="btn btn-secondary btn-sm" @click="generateSmartPlan">
                <Sparkles :size="13" aria-hidden="true" />
                按学情生成
              </button>
            </header>

            <div v-if="tasks.length > 0" class="planner-progress" aria-hidden="true">
              <span class="planner-progress__fill" :style="{ width: `${taskPercent}%` }"></span>
            </div>

            <form class="planner-add" @submit.prevent="addTask">
              <select
                v-model="newTaskTag"
                class="field-input planner-tag-select"
                aria-label="模块分类"
              >
                <option v-for="t in MODULE_TAGS" :key="t" :value="t">{{ t }}</option>
              </select>
              <input
                v-model="newTaskTitle"
                type="text"
                class="field-input planner-title-input"
                placeholder="添加今日任务，例如：剑桥20 Test1 听力精听…"
              />
              <label class="planner-min-wrap" title="预计用时（分钟）">
                <Clock3 :size="13" aria-hidden="true" />
                <input
                  v-model.number="newTaskMinutes"
                  type="number"
                  min="5"
                  max="180"
                  step="5"
                  class="planner-min-input tabular-nums"
                  aria-label="预计分钟数"
                />
                <span>分</span>
              </label>
              <button type="submit" class="btn btn-primary btn-sm" :disabled="!newTaskTitle.trim()">
                <Plus :size="14" aria-hidden="true" />
                添加
              </button>
            </form>

            <div v-if="tasks.length === 0" class="planner-empty">
              还没有制定今日任务。可手动添加，或点右上角「按学情生成」一键排好今天的学习节奏。
            </div>

            <ul v-else class="planner-list">
              <li
                v-for="task in tasks"
                :key="task.id"
                class="planner-item"
                :class="{ 'is-done': task.done }"
              >
                <button
                  type="button"
                  class="planner-check"
                  :class="{ 'is-checked': task.done }"
                  :aria-pressed="task.done"
                  :aria-label="task.done ? '标为未完成' : '标为已完成'"
                  @click="toggleTask(task.id)"
                >
                  <Check v-if="task.done" :size="12" :stroke-width="2.6" aria-hidden="true" />
                </button>
                <span class="planner-item__tag">{{ task.tag }}</span>
                <span class="planner-item__title">{{ task.title }}</span>
                <span class="planner-item__min tabular-nums">{{ task.minutes }}m</span>
                <button
                  type="button"
                  class="planner-item__go"
                  :title="`前往${task.tag}`"
                  @click="goTaskTarget(task.tag)"
                >
                  前往
                  <ArrowRight :size="11" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  class="planner-item__del"
                  aria-label="删除任务"
                  @click="removeTask(task.id)"
                >
                  <Trash2 :size="13" aria-hidden="true" />
                </button>
              </li>
            </ul>
          </section>

          <section class="paper-card settings-card" aria-labelledby="plan-settings-title">
            <header class="planner-head">
              <h2 id="plan-settings-title" class="planner-title">计划参数</h2>
              <span class="saved-tag">
                <Check :size="11" :stroke-width="2.6" aria-hidden="true" />
                即时保存
              </span>
            </header>

            <div class="setting-block">
              <span class="setting-label">
                <Target :size="14" aria-hidden="true" />
                每日 Anki 复习上限
              </span>
              <div class="goal-pills" role="radiogroup" aria-label="每日复习目标">
                <button
                  v-for="option in DAILY_REVIEW_GOALS"
                  :key="option"
                  type="button"
                  role="radio"
                  :aria-checked="goal === option"
                  class="goal-pill tabular-nums"
                  :class="{ 'is-active': goal === option }"
                  @click="chooseGoal(option)"
                >
                  {{ option }} 张
                </button>
              </div>
            </div>

            <div class="setting-block">
              <span class="setting-label">
                <CalendarDays :size="14" aria-hidden="true" />
                目标考试日期
              </span>
              <div class="exam-row">
                <input
                  id="plan-exam-date"
                  type="date"
                  class="field-input exam-input"
                  :value="studyPlan.plan.examDate ?? ''"
                  @change="onExamDateChange"
                />
                <button
                  v-if="studyPlan.plan.examDate"
                  type="button"
                  class="exam-clear"
                  @click="clearExamDate"
                >
                  清除
                </button>
              </div>
              <p v-if="examCountdown.state !== 'none'" class="exam-hint">
                {{ examCountdown.label }} · {{ examCountdown.hint }}
              </p>
            </div>

            <div class="setting-block setting-block--row">
              <div class="min-w-0">
                <span class="setting-label">
                  <Volume2 :size="14" aria-hidden="true" />
                  随机口音盲听
                </span>
                <p class="setting-sub">复习发声时随机切换英美澳等音色</p>
              </div>
              <ToggleSwitch
                :model-value="settings.randomAccent"
                label="随机口音盲听"
                @update:model-value="setRandomAccent"
              />
            </div>
          </section>
        </div>
      </template>
    </template>

    <!-- ======================= 分区 2：Anki 风格 FSRS 闪卡复习 ======================= -->
    <section v-else class="anki-stage" aria-label="Anki 卡片复习">
      <div class="paper-card anki-deck-bar">
        <div class="anki-deck-left">
          <div class="anki-subtabs" role="tablist" aria-label="复习模式">
            <button
              type="button"
              role="tab"
              class="anki-subtab"
              :class="{ 'is-active': ankiMode === 'cards' }"
              :aria-selected="ankiMode === 'cards'"
              @click="ankiMode = 'cards'"
            >
              <Layers :size="13" :stroke-width="1.9" aria-hidden="true" />
              <span>卡片复习</span>
            </button>
            <button
              type="button"
              role="tab"
              class="anki-subtab"
              :class="{ 'is-active': ankiMode === 'dictation' }"
              :aria-selected="ankiMode === 'dictation'"
              @click="ankiMode = 'dictation'"
            >
              <Headphones :size="13" :stroke-width="1.9" aria-hidden="true" />
              <span>到期单词听写</span>
            </button>
          </div>

          <div class="anki-deck-stats">
            <span class="anki-stat">
              <span>今日到期</span>
              <strong class="tabular-nums">{{ dueCount }}</strong>
            </span>
            <span class="anki-sep" aria-hidden="true">·</span>
            <span class="anki-stat">
              <span>今日已刷</span>
              <strong class="tabular-nums">{{ todayReviews }} / {{ goal }}</strong>
            </span>
          </div>
        </div>

        <div class="anki-deck-right">
          <BookSwitcher />
          <div class="anki-deck-keys" aria-label="评分快捷键说明">
            <span><kbd class="kbd">1</kbd> 遗忘</span>
            <span><kbd class="kbd">2</kbd> 模糊</span>
            <span><kbd class="kbd">3</kbd> 掌握</span>
          </div>
        </div>
      </div>

      <ReviewView v-if="ankiMode === 'cards'" embedded />
      <VocabDictationView
        v-else
        embedded
        :source="dueDictationSource"
        :passages="vocabPassages"
        @back="ankiMode = 'cards'"
        @change-due-chapter="(chap) => (dueDictationChapter = chap)"
        @completed="
          () => {
            void app.refreshOverview()
            void loadVocabPassages()
          }
        "
      />
    </section>
  </div>
</template>

<style scoped>
.plan-page {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

/* 顶部栏 */
.plan-topbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.plan-topbar__left {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 14px;
}

.plan-title {
  color: var(--text-primary);
  font-size: 22px;
  font-weight: 700;
  letter-spacing: -0.02em;
  line-height: 1.2;
}

.plan-tabs {
  display: inline-flex;
  gap: 3px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-subtle);
}

.plan-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 13px;
  border: 1px solid transparent;
  border-radius: 8px;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.plan-tab:hover {
  color: var(--text-primary);
}

.plan-tab.is-active {
  border-color: var(--border-subtle);
  background: var(--bg-surface);
  color: var(--text-primary);
}

.plan-tab__badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--accent);
  color: var(--accent-solid-fg);
  font-size: 10.5px;
  font-weight: 700;
  line-height: 1;
}

.plan-topbar__right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.plan-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
}

.plan-chip--accent {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.plan-stale {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 9px 12px;
  border: 1px solid var(--accent-border);
  border-radius: 12px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 12px;
}

.plan-stale button {
  margin-left: auto;
  font-weight: 600;
  text-decoration: underline;
}

/* 1. 四项核心指标卡（紧凑单排） */
.kpi-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 10px;
}

@media (max-width: 820px) {
  .kpi-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

.kpi-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px 16px;
  text-align: left;
}

.kpi-card--action {
  cursor: pointer;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.kpi-card--action:hover {
  border-color: var(--accent-border);
  background: var(--bg-sidebar);
}

.kpi-card__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.kpi-card__label {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
}

.kpi-card__icon {
  color: var(--text-faint);
}

.kpi-card__icon--accent {
  color: var(--accent);
}

.kpi-card__val-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}

.kpi-card__val {
  color: var(--text-primary);
  font-size: 24px;
  font-weight: 700;
  line-height: 1.1;
  letter-spacing: -0.02em;
}

.kpi-card__val small {
  margin-left: 3px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
}

.kpi-card__sub {
  color: var(--text-muted);
  font-size: 11.5px;
  white-space: nowrap;
}

.kpi-card__link {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  color: var(--accent);
  font-size: 12px;
  font-weight: 600;
}

.kpi-bar {
  height: 4px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.kpi-bar__fill {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent);
}

.plan-loading {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.plan-skeleton {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 18px;
}

/* 3. 计划制作双栏 */
.planner-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.55fr) minmax(260px, 1fr);
  gap: 12px;
  align-items: start;
}

@media (max-width: 860px) {
  .planner-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}

.planner-card,
.settings-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 18px;
}

.planner-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.planner-title {
  color: var(--text-primary);
  font-size: 15px;
  font-weight: 600;
}

.planner-meta {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.planner-progress {
  height: 4px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.planner-progress__fill {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--sem-ok);
}

.planner-add {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
}

.planner-tag-select {
  flex: 0 0 82px;
  width: 82px;
  padding: 7px 8px;
  font-size: 12.5px;
}

.planner-title-input {
  flex: 1 1 180px;
  padding: 7px 11px;
  font-size: 12.5px;
}

.planner-min-wrap {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 36px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-muted);
  font-size: 12px;
}

.planner-min-input {
  width: 38px;
  border: 0;
  background: transparent;
  color: var(--text-primary);
  font-size: 12.5px;
  text-align: right;
  outline: none;
}

.planner-empty {
  padding: 20px 14px;
  border: 1px dashed var(--border-subtle);
  border-radius: 12px;
  color: var(--text-muted);
  font-size: 12.5px;
  text-align: center;
}

.planner-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.planner-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-canvas);
}

.planner-item.is-done {
  opacity: 0.6;
}

.planner-item.is-done .planner-item__title {
  text-decoration: line-through;
}

.planner-check {
  display: grid;
  flex: none;
  place-items: center;
  width: 19px;
  height: 19px;
  border: 1.5px solid var(--border-strong);
  border-radius: 6px;
  background: var(--bg-surface);
  color: #ffffff;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

.planner-check.is-checked {
  border-color: var(--accent);
  background: var(--accent);
}

.planner-item__tag {
  flex: none;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
}

.planner-item__title {
  flex: 1 1 auto;
  min-width: 0;
  color: var(--text-primary);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.planner-item__min {
  flex: none;
  color: var(--text-muted);
  font-size: 11.5px;
}

.planner-item__go {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 2px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 500;
  transition:
    border-color 0.14s ease,
    color 0.14s ease;
}

.planner-item__go:hover {
  border-color: var(--accent-border);
  color: var(--accent);
}

.planner-item__del {
  display: grid;
  flex: none;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 7px;
  color: var(--text-faint);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.planner-item__del:hover {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

/* 右侧计划参数 */
.saved-tag {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
  font-size: 11px;
  font-weight: 600;
}

.setting-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 10px;
  border-top: 1px solid var(--border-subtle);
}

.setting-block--row {
  flex-direction: row;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.setting-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
}

.setting-sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.goal-pills {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 6px;
}

.goal-pill {
  height: 34px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.goal-pill:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.goal-pill.is-active {
  border-color: var(--accent);
  background: var(--accent);
  color: var(--accent-solid-fg);
}

.exam-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.exam-input {
  flex: 1 1 auto;
  padding: 7px 10px;
  font-size: 12.5px;
}

.exam-clear {
  flex: none;
  color: var(--text-muted);
  font-size: 12px;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.exam-clear:hover {
  color: var(--text-primary);
}

.exam-hint {
  color: var(--text-muted);
  font-size: 11.5px;
}

/* ======================= 分区 2：Anki 卡片复习 ======================= */
.plan-analytics-btn {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.plan-analytics-btn:hover {
  border-color: var(--accent);
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.anki-stage {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.anki-deck-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding: 10px 14px;
}

.anki-deck-left,
.anki-deck-right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 12px;
}

.anki-subtabs {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-subtle);
}

.anki-subtab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border-radius: 7px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.anki-subtab:hover {
  color: var(--text-primary);
}

.anki-subtab.is-active {
  background: var(--bg-surface);
  color: var(--accent);
}

.anki-deck-stats {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 12.5px;
  color: var(--text-muted);
}

.anki-stat {
  display: inline-flex;
  align-items: baseline;
  gap: 5px;
}

.anki-stat strong {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 700;
}

.anki-sep {
  opacity: 0.4;
}

.anki-deck-keys {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.anki-deck-keys span {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
</style>
