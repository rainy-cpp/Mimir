<script setup lang="ts">
/**
 * 独立「复盘 / 学习统计」面板（Mimir v2.0+ 极简备考风，零毛玻璃）：
 * - 概览：今日学习计划卡片 + 3 张核心纯色卡（预估 Band / FSRS 稳固掌握词数 / 待复习与未来 7 天压力小柱图）+ 53 周热力图；
 * - 题型诊断：本周最值得优先练 Top 3（ROI 榜）+ 各题型贝叶斯掌握度横向条形图 + 单篇阅读配速趋势（20 分钟基准线）；
 * - 模考走势：全真模考散点 + EWMA 平滑能力曲线；
 * - 错题复盘：按书本/题型筛选错题 + 高频重复划词 Top 20（一键入复习）+ 一键复制压缩诊断快照给 AI Copilot。
 */
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch, type Component } from 'vue'
import {
  Activity,
  BarChart3,
  BookOpen,
  CalendarClock,
  Check,
  CircleAlert,
  Clock,
  Copy,
  Layers,
  LoaderCircle,
  RefreshCw,
  SearchCheck,
  TrendingUp,
  X,
} from 'lucide-vue-next'
import DailyStudyPlanCard from '@/components/DailyStudyPlanCard.vue'
import MockBandTrendCard from '@/modules/ai/MockBandTrendCard.vue'
import QuestionTypeDiagnosticsCard from '@/modules/ai/QuestionTypeDiagnosticsCard.vue'
import ReadingPacingTrendCard from '@/modules/ai/ReadingPacingTrendCard.vue'
import StubbornWordsCard from '@/modules/ai/StubbornWordsCard.vue'
import WrongItemDrillDownPanel from '@/modules/ai/WrongItemDrillDownPanel.vue'
import { useLearnerDiagnostics } from '@/modules/ai/useLearnerDiagnostics'
import StudyHeatmapChart from '@/modules/plan/StudyHeatmap.vue'
import { getStudyHeatmap } from '@/api/listening'
import { useAnalyticsModal, type AnalyticsSectionId } from '@/composables/useAnalyticsModal'
import { flushPendingStudyTime } from '@/composables/useStudyTimer'
import type { RouteName } from '@/router'
import { useAppStore } from '@/stores/app'
import { useStudyPlanStore } from '@/stores/studyPlan'
import type { StudyHeatmap as StudyHeatmapData } from '@/types/core'
import { errorMessage } from '@/utils/errors'
import { describeExamCountdown } from '@/utils/studyPlan'

interface NavItem {
  id: AnalyticsSectionId
  label: string
  icon: Component
}

const NAV_ITEMS: NavItem[] = [
  { id: 'overview', label: '概览', icon: BarChart3 },
  { id: 'weakness', label: '题型诊断', icon: Activity },
  { id: 'mock', label: '模考走势', icon: TrendingUp },
  { id: 'drilldown', label: '错题复盘', icon: SearchCheck },
]

const WINDOWS = [
  { days: 7, label: '7天' },
  { days: 30, label: '30天' },
  { days: 90, label: '90天' },
] as const

const app = useAppStore()
const studyPlan = useStudyPlanStore()
const analyticsModal = useAnalyticsModal()

const panelRef = ref<HTMLElement | null>(null)
const bodyRef = ref<HTMLElement | null>(null)
const planCardRef = ref<InstanceType<typeof DailyStudyPlanCard> | null>(null)

const heatmap = shallowRef<StudyHeatmapData | null>(null)
const heatmapLoading = ref(false)
const heatmapError = ref('')
const copiedSnapshot = ref(false)

const {
  daysWindow,
  mastery,
  masteryLoading,
  masteryError,
  context,
  hasLoaded,
  lastUpdatedAt,
  isRefreshing,
  safeDiagnostics,
  loadAll,
  reset,
} = useLearnerDiagnostics()

let heatmapSeq = 0
let engaged = false
let previousFocus: HTMLElement | null = null

const currentNav = computed(
  () => NAV_ITEMS.find((item) => item.id === analyticsModal.activeSection.value) ?? NAV_ITEMS[0]!,
)

const examCountdown = computed(() => describeExamCountdown(studyPlan.plan.examDate))

const bandSummary = computed(() => mastery.value?.bandSummary ?? null)
const vocabMastery = computed(() => mastery.value?.vocabMastery ?? null)
const studyTime = computed(() => mastery.value?.studyTime ?? null)

const MODULE_LABELS: Record<string, string> = {
  reading: '阅读',
  listening: '精听',
  vocab: '单词',
  writing: '写作',
  speaking: '口语',
  review: '复习',
  syntax: '句式',
  mock: '模考',
}

function formatFuzzyMinutes(mins: number): string {
  if (!Number.isFinite(mins) || mins <= 0) return '不到 1 分钟'
  if (mins < 60) return `约 ${mins} 分钟`
  const hours = mins / 60
  if (hours < 10) return `约 ${hours.toFixed(1)} 小时`
  return `约 ${Math.round(hours)} 小时`
}

const todayStudyText = computed(() => {
  const mins = studyTime.value?.todayMinutes ?? 0
  return mins > 0 ? formatFuzzyMinutes(mins) : '0 分钟'
})

const studyTimeFootText = computed(() => {
  const st = studyTime.value
  if (!st || st.windowMinutes === 0) return '仅统计做题与听读操作，挂机不计入'
  const totalTxt = formatFuzzyMinutes(st.windowMinutes)
  const avgTxt = st.dailyAvgMinutes > 0 ? ` · 日均 ${st.dailyAvgMinutes} 分` : ''
  const topMods = (st.byModule ?? [])
    .slice(0, 2)
    .map((m) => `${MODULE_LABELS[m.module] ?? m.module} ${m.minutes}分`)
    .join(' / ')
  return `近 ${daysWindow.value} 天${totalTxt}${avgTxt}${topMods ? `（${topMods}）` : ''}`
})

const estimatedBandText = computed(() => {
  const val = bandSummary.value?.estimatedBand ?? 0
  return val > 0 ? val.toFixed(1) : '—'
})

const bandDeltaText = computed(() => {
  const delta = bandSummary.value?.recentBandDelta ?? 0
  if (!Number.isFinite(delta) || delta === 0) return ''
  return `${delta > 0 ? '+' : ''}${delta.toFixed(1)} Band`
})

const next7Days = computed(() => {
  const list = vocabMastery.value?.next7DaysLoad ?? []
  if (list.length === 7) return list
  return Array.from({ length: 7 }, (_, idx) => ({ dayOffset: idx, dueCount: 0 }))
})

const maxDayLoad = computed(() => Math.max(1, ...next7Days.value.map((d) => d.dueCount)))

const updatedLabel = computed(() => {
  if (!lastUpdatedAt.value) return '本地实时'
  const d = new Date(lastUpdatedAt.value)
  const pad = (v: number) => String(v).padStart(2, '0')
  return `更新于 ${pad(d.getHours())}:${pad(d.getMinutes())}`
})

async function loadHeatmap(): Promise<void> {
  const seq = ++heatmapSeq
  heatmapLoading.value = true
  heatmapError.value = ''
  try {
    const data = await getStudyHeatmap(53)
    if (seq === heatmapSeq) heatmap.value = data
  } catch (err) {
    if (seq === heatmapSeq) {
      heatmapError.value = errorMessage(err, '热力图加载失败')
    }
  } finally {
    if (seq === heatmapSeq) heatmapLoading.value = false
  }
}

async function refreshAll(): Promise<void> {
  await flushPendingStudyTime()
  await Promise.all([app.refreshOverview(), loadHeatmap(), loadAll(), planCardRef.value?.refresh()])
}

function selectSection(id: AnalyticsSectionId): void {
  analyticsModal.activeSection.value = id
  void nextTick(() => {
    bodyRef.value?.scrollTo({ top: 0, behavior: 'auto' })
  })
}

function selectWindow(days: number): void {
  if (daysWindow.value === days) return
  daysWindow.value = days
}

function requestClose(): void {
  analyticsModal.closeAnalyticsModal()
}

function navigateAndClose(route: RouteName): void {
  requestClose()
  app.navigate(route)
}

function openAnkiFromPlan(): void {
  requestClose()
  app.navigate('plan')
}

async function copyCopilotSnapshot(): Promise<void> {
  const raw = context.value?.compactJson?.trim()
  if (!raw) {
    app.toast('info', '暂无可复制的诊断快照')
    return
  }
  try {
    await navigator.clipboard.writeText(raw)
    copiedSnapshot.value = true
    app.toast('success', '已复制压缩诊断快照，可直接粘贴给 AI Copilot')
    setTimeout(() => {
      copiedSnapshot.value = false
    }, 1800)
  } catch {
    app.toast('error', '复制失败，请手动展开快照复制')
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (!analyticsModal.open.value || event.defaultPrevented) return
  const dialogs = document.querySelectorAll('[role="dialog"][aria-modal="true"]')
  if (dialogs.length > 1 && dialogs[dialogs.length - 1] !== panelRef.value) return
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    requestClose()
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
  await nextTick()
  panelRef.value?.focus()

  void flushPendingStudyTime().finally(() => {
    void app.refreshOverview()
    void loadHeatmap()
    if (!hasLoaded.value && !isRefreshing.value) {
      void loadAll()
    } else if (!isRefreshing.value) {
      void loadAll()
    }
  })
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
  () => analyticsModal.open.value,
  (isOpen) => {
    if (isOpen) void activate()
    else deactivate()
  },
  { immediate: true },
)

watch(daysWindow, () => {
  reset()
  if (analyticsModal.open.value) void loadAll()
})

onBeforeUnmount(() => {
  deactivate()
})
</script>

<template>
  <Teleport to="body">
    <div v-if="analyticsModal.open.value" class="an-layer">
      <div class="an-backdrop" aria-hidden="true" @click="requestClose"></div>
      <div class="an-wrap" @click.self="requestClose">
        <section
          ref="panelRef"
          class="an-panel"
          role="dialog"
          aria-modal="true"
          aria-label="学习统计与复盘"
          tabindex="-1"
          data-testid="analytics-modal"
        >
          <!-- 左侧极简备考导航 -->
          <aside class="an-nav" aria-label="统计视角">
            <div class="an-nav__head">
              <div class="an-brand">
                <span class="an-brand__icon" aria-hidden="true">
                  <BarChart3 :size="15" :stroke-width="2" />
                </span>
                <p class="an-brand__title">学习统计</p>
              </div>
              <button
                type="button"
                class="an-close an-close--mobile"
                aria-label="关闭学习统计"
                @click="requestClose"
              >
                <X :size="16" :stroke-width="2" aria-hidden="true" />
              </button>
            </div>

            <nav class="an-nav__list">
              <button
                v-for="item in NAV_ITEMS"
                :key="item.id"
                type="button"
                class="an-nav__item"
                :class="{ 'is-active': analyticsModal.activeSection.value === item.id }"
                :aria-current="analyticsModal.activeSection.value === item.id ? 'page' : undefined"
                @click="selectSection(item.id)"
              >
                <component :is="item.icon" :size="15" :stroke-width="1.85" aria-hidden="true" />
                <span>{{ item.label }}</span>
              </button>
            </nav>

            <div class="an-nav__foot">
              <div v-if="examCountdown.state !== 'none'" class="an-exam-card">
                <span class="an-exam-card__label">
                  <CalendarClock :size="12" aria-hidden="true" />
                  目标考试
                </span>
                <strong class="an-exam-card__val">{{ examCountdown.label }}</strong>
              </div>
              <p class="an-nav__note">本地实时计算</p>
            </div>
          </aside>

          <!-- 右侧内容区 -->
          <div class="an-main">
            <header class="an-header">
              <h2 class="an-header__title">{{ currentNav.label }}</h2>

              <div class="an-header__controls">
                <div class="an-window" role="group" aria-label="统计时间窗口">
                  <button
                    v-for="w in WINDOWS"
                    :key="w.days"
                    type="button"
                    class="an-window__btn tabular-nums"
                    :class="{ 'is-active': daysWindow === w.days }"
                    @click="selectWindow(w.days)"
                  >
                    {{ w.label }}
                  </button>
                </div>

                <span class="an-updated tabular-nums">{{ updatedLabel }}</span>

                <button
                  type="button"
                  class="an-action-btn"
                  :disabled="isRefreshing || heatmapLoading"
                  title="刷新数据"
                  @click="refreshAll"
                >
                  <LoaderCircle
                    v-if="isRefreshing || heatmapLoading"
                    :size="14"
                    class="animate-spin"
                    aria-hidden="true"
                  />
                  <RefreshCw v-else :size="14" :stroke-width="2" aria-hidden="true" />
                  <span>刷新</span>
                </button>

                <button
                  type="button"
                  class="an-close an-close--desktop"
                  aria-label="关闭学习统计"
                  title="关闭（Esc）"
                  @click="requestClose"
                >
                  <X :size="16" :stroke-width="2" aria-hidden="true" />
                </button>
              </div>
            </header>

            <div ref="bodyRef" class="an-body scroll-soft">
              <!-- 模块 1：概览 -->
              <template v-if="analyticsModal.activeSection.value === 'overview'">
                <DailyStudyPlanCard
                  ref="planCardRef"
                  compact
                  @open-anki="openAnkiFromPlan"
                  @navigate="navigateAndClose"
                  @plan-updated="loadHeatmap"
                />

                <!-- 中部：4 张极简纯色核心卡 -->
                <section class="core-three-grid" aria-label="核心掌握指标">
                  <!-- 卡 1：有效学习时间（防挂机） -->
                  <article class="core-card">
                    <div class="core-card__top">
                      <span class="core-card__label">今日有效学习</span>
                      <Clock :size="14" class="core-card__icon" aria-hidden="true" />
                    </div>
                    <div class="core-card__val-row tabular-nums">
                      <strong class="core-card__val core-card__val--time">{{
                        todayStudyText
                      }}</strong>
                    </div>
                    <p class="core-card__foot tabular-nums">{{ studyTimeFootText }}</p>
                  </article>

                  <!-- 卡 2：预估当前 Band（Elo / EWMA） -->
                  <article class="core-card">
                    <div class="core-card__top">
                      <span class="core-card__label">预估当前 Band</span>
                      <TrendingUp :size="14" class="core-card__icon" aria-hidden="true" />
                    </div>
                    <div class="core-card__val-row tabular-nums">
                      <strong class="core-card__val">{{ estimatedBandText }}</strong>
                      <span
                        v-if="bandDeltaText"
                        class="delta-pill"
                        :class="
                          (bandSummary?.recentBandDelta ?? 0) >= 0
                            ? 'delta-pill--up'
                            : 'delta-pill--down'
                        "
                      >
                        {{ bandDeltaText }}
                      </span>
                    </div>
                    <p class="core-card__foot tabular-nums">
                      阅读 {{ bandSummary?.readingBand.toFixed(1) ?? '—' }} · 听力
                      {{ bandSummary?.listeningBand.toFixed(1) ?? '—' }}（Elo / EWMA）
                    </p>
                  </article>

                  <!-- 卡 2：FSRS 稳固掌握词数（∑ R_i(t)） -->
                  <article class="core-card">
                    <div class="core-card__top">
                      <span class="core-card__label">FSRS 稳固掌握词数</span>
                      <BookOpen :size="14" class="core-card__icon" aria-hidden="true" />
                    </div>
                    <div class="core-card__val-row tabular-nums">
                      <strong class="core-card__val">
                        {{ vocabMastery ? vocabMastery.effectiveMastered.toFixed(1) : '0.0' }}
                      </strong>
                      <span class="core-card__unit">词</span>
                    </div>
                    <p class="core-card__foot tabular-nums">
                      已建卡 {{ vocabMastery?.totalCards ?? 0 }} 张（按当前回忆概率求和）
                      <template v-if="(vocabMastery?.leechCount ?? 0) > 0">
                        · 顽固词 {{ vocabMastery?.leechCount }}
                      </template>
                    </p>
                  </article>

                  <!-- 卡 3：待复习与未来 7 天压力小柱图 -->
                  <article class="core-card">
                    <div class="core-card__top">
                      <span class="core-card__label">待复习与未来 7 天压力</span>
                      <Layers :size="14" class="core-card__icon" aria-hidden="true" />
                    </div>
                    <div class="load-card__body">
                      <div class="core-card__val-row tabular-nums">
                        <strong class="core-card__val">
                          {{ vocabMastery?.dueNowCount ?? app.overview?.dueCount ?? 0 }}
                        </strong>
                        <span class="core-card__unit">今日到期</span>
                      </div>
                      <div class="mini-bars" aria-label="未来 7 天每日到期卡片数">
                        <div
                          v-for="d in next7Days"
                          :key="d.dayOffset"
                          class="mini-bar-col"
                          :title="`${d.dayOffset === 0 ? '今天' : `+${d.dayOffset}天`}：${d.dueCount} 张`"
                        >
                          <span
                            class="mini-bar-fill"
                            :class="{ 'is-today': d.dayOffset === 0 }"
                            :style="{
                              height: `${Math.max(12, Math.round((d.dueCount / maxDayLoad) * 100))}%`,
                            }"
                          ></span>
                          <span class="mini-bar-lbl tabular-nums">
                            {{ d.dayOffset === 0 ? '今' : `+${d.dayOffset}` }}
                          </span>
                        </div>
                      </div>
                    </div>
                  </article>
                </section>

                <!-- 底部：53 周热力图（含休假灰格） -->
                <StudyHeatmapChart
                  :heatmap="heatmap"
                  :loading="heatmapLoading"
                  :error="heatmapError"
                  @retry="loadHeatmap"
                />
              </template>

              <!-- 模块 2：题型诊断 -->
              <template v-else-if="analyticsModal.activeSection.value === 'weakness'">
                <div v-if="masteryLoading && !mastery" class="an-loading" role="status">
                  <LoaderCircle :size="18" class="animate-spin" aria-hidden="true" />
                  <span>正在计算各题型掌握度与提分优先级…</span>
                </div>
                <div v-else-if="masteryError && !mastery" class="an-error" role="alert">
                  <CircleAlert :size="16" aria-hidden="true" />
                  <span>{{ masteryError }}</span>
                  <button type="button" class="an-action-btn" @click="loadAll">重试</button>
                </div>
                <div v-else class="an-stack">
                  <QuestionTypeDiagnosticsCard
                    :top-priorities="mastery?.topRoiPriorities ?? []"
                    :all-mastery="mastery?.questionTypeMastery ?? []"
                    @practice="() => navigateAndClose('books')"
                  />
                  <ReadingPacingTrendCard
                    :points="mastery?.readingPacingTrend ?? []"
                    :benchmark-min="mastery?.readingBenchmarkMin ?? 20"
                  />
                </div>
              </template>

              <!-- 模块 3：模考走势 -->
              <template v-else-if="analyticsModal.activeSection.value === 'mock'">
                <div class="an-stack">
                  <MockBandTrendCard :points="mastery?.mockTrend ?? []" />
                </div>
              </template>

              <!-- 模块 4：错题复盘 -->
              <template v-else>
                <div class="an-stack">
                  <div class="copilot-copy-bar">
                    <div class="copilot-copy-bar__text">
                      <strong>AI Copilot 诊断摘要</strong>
                      <span
                        >一键复制近 {{ daysWindow }} 天压缩诊断 JSON，直接贴入 AI
                        对话定制提分方案</span
                      >
                    </div>
                    <button
                      type="button"
                      class="an-action-btn"
                      :disabled="!context?.compactJson"
                      @click="copyCopilotSnapshot"
                    >
                      <Check v-if="copiedSnapshot" :size="14" aria-hidden="true" />
                      <Copy v-else :size="14" aria-hidden="true" />
                      <span>{{ copiedSnapshot ? '已复制' : '复制诊断快照' }}</span>
                    </button>
                  </div>

                  <WrongItemDrillDownPanel />
                  <StubbornWordsCard :items="safeDiagnostics.stubbornWords" />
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
.an-layer {
  position: fixed;
  inset: 0;
  z-index: 95;
}

.an-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(9, 11, 16, 0.56);
}

.an-wrap {
  position: fixed;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
}

.an-panel {
  display: flex;
  width: min(1080px, 100%);
  height: min(760px, 90vh);
  border: 1px solid var(--border-strong);
  border-radius: 18px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  overflow: hidden;
  outline: none;
}

.an-nav {
  display: flex;
  flex: 0 0 192px;
  flex-direction: column;
  padding: 16px 12px;
  border-right: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.an-nav__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 2px 6px 14px;
  border-bottom: 1px solid var(--border-subtle);
}

.an-brand {
  display: flex;
  align-items: center;
  gap: 9px;
}

.an-brand__icon {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 9px;
  background: var(--accent-soft);
  color: var(--accent);
}

.an-brand__title {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 700;
}

.an-nav__list {
  display: flex;
  flex-direction: column;
  gap: 3px;
  margin-top: 14px;
}

.an-nav__item {
  position: relative;
  overflow: hidden;
  display: flex;
  align-items: center;
  gap: 9px;
  height: 36px;
  padding: 0 12px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 500;
  text-align: left;
  transition:
    background-color var(--ui-duration-fast) var(--ui-ease-standard),
    color var(--ui-duration-fast) var(--ui-ease-standard),
    transform var(--ui-duration-fast) var(--ui-ease-emphasized);
}

.an-nav__item:hover {
  background: var(--ui-state-hover);
  color: var(--text-primary);
}

.an-nav__item:active {
  transform: scale(0.975);
}

.an-nav__item.is-active {
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
  font-weight: 600;
}

.an-nav__foot {
  margin-top: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
}

.an-exam-card {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 9px 10px;
  border: 1px solid var(--accent-border);
  border-radius: 10px;
  background: var(--accent-soft);
}

.an-exam-card__label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
}

.an-exam-card__val {
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 700;
}

.an-nav__note {
  padding: 0 4px;
  color: var(--text-faint);
  font-size: 11px;
}

.an-main {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}

.an-header {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 13px 20px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-surface);
}

.an-header__title {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 700;
}

.an-header__controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.an-window {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-subtle);
}

.an-window__btn {
  height: 25px;
  padding: 0 9px;
  border-radius: 6px;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.an-window__btn.is-active {
  background: var(--bg-surface);
  color: var(--accent);
}

.an-updated {
  color: var(--text-faint);
  font-size: 11.5px;
}

.an-action-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.an-action-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.an-close {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 8px;
  color: var(--text-muted);
}

.an-close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.an-close--mobile {
  display: none;
}

.an-body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 14px;
  padding: 16px 20px 22px;
  overflow-y: auto;
}

/* 概览中部核心指标卡（2x2 响应式） */
.core-three-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.core-card__val--time {
  font-size: 20px;
}

.core-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.core-card__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.core-card__label {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
}

.core-card__icon {
  color: var(--accent);
}

.core-card__val-row {
  display: flex;
  align-items: baseline;
  gap: 7px;
}

.core-card__val {
  color: var(--text-primary);
  font-size: 26px;
  font-weight: 750;
  line-height: 1.1;
}

.core-card__unit {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
}

.delta-pill {
  padding: 2px 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 700;
}

.delta-pill--up {
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.delta-pill--down {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.core-card__foot {
  margin-top: auto;
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.45;
}

.load-card__body {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 12px;
}

.mini-bars {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  align-items: end;
  gap: 5px;
  height: 44px;
  flex: 1 1 auto;
  max-width: 150px;
}

.mini-bar-col {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: flex-end;
  gap: 3px;
  height: 100%;
}

.mini-bar-fill {
  width: 100%;
  min-height: 4px;
  border-radius: 3px;
  background: var(--border-strong);
}

.mini-bar-fill.is-today {
  background: var(--accent);
}

.mini-bar-lbl {
  color: var(--text-faint);
  font-size: 9px;
  line-height: 1;
}

.an-stack {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.copilot-copy-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 13px;
  background: var(--bg-surface);
}

.copilot-copy-bar__text {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.copilot-copy-bar__text strong {
  color: var(--text-primary);
  font-size: 13px;
}

.copilot-copy-bar__text span {
  color: var(--text-muted);
  font-size: 11.5px;
}

.an-loading,
.an-error {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 36px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 13px;
}

.an-error {
  color: var(--sem-err);
}

@media (max-width: 820px) {
  .an-panel {
    flex-direction: column;
    height: 92vh;
  }

  .an-nav {
    flex: none;
    border-right: none;
    border-bottom: 1px solid var(--border-subtle);
    padding: 10px 12px;
  }

  .an-nav__list {
    flex-direction: row;
    flex-wrap: wrap;
    margin-top: 8px;
  }

  .an-nav__foot,
  .an-close--desktop {
    display: none;
  }

  .an-close--mobile {
    display: grid;
  }

  .core-three-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
