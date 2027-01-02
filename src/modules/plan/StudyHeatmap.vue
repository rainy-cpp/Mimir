<script setup lang="ts">
/**
 * 学习热力图（v1.6.0）：GitHub 贡献图样式的年度学习强度。
 *
 * - 53 周 × 7 天（周一起始），5 级绿色强度（0 / 1–2 / 3–5 / 6–9 / ≥10 次活动）
 * - 悬停 / 聚焦显示日期、总次数与听写 / 复习 / 写作 / 口语 / 跟读明细；
 *   键盘方向键在格子间移动（←/→ ±7 天，↑/↓ ±1 天，Home/End 首尾），Esc 收起提示
 * - 今天描边；未来占位格不显示；移动端在卡片内横向滚动并默认停在最右（今天）
 * - 本组件只负责展示；数据加载 / 重试由父级 StudyPlan 管理
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Activity, CalendarCheck2, Flame, RefreshCw, TrendingUp } from 'lucide-vue-next'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import type { StudyActivityDay, StudyHeatmap } from '@/types/core'

const props = withDefaults(
  defineProps<{
    heatmap: StudyHeatmap | null
    loading?: boolean
    error?: string
  }>(),
  { loading: false, error: '' },
)

const emit = defineEmits<{ (e: 'retry'): void }>()

const WEEKDAY_LABELS = ['一', '', '三', '', '五', '', '日'] as const
const DAY_MS = 86_400_000
const LEVEL_THRESHOLDS = { one: 2, two: 5, three: 9 } as const
const MONTH_MIN_GAP = 3
const TOOLTIP_HALF_WIDTH = 86

interface TooltipState {
  day: StudyActivityDay
  x: number
  y: number
  below: boolean
}

const rootRef = ref<HTMLElement | null>(null)
const scrollRef = ref<HTMLElement | null>(null)
const hovered = ref<TooltipState | null>(null)
const selectedDate = ref<string | null>(null)
const tabDate = ref<string | null>(null)

function parseIsoDate(date: string): number {
  const [year, month, day] = date.split('-').map(Number)
  return Date.UTC(year ?? 1970, (month ?? 1) - 1, day ?? 1)
}

function formatIsoDate(ms: number): string {
  const date = new Date(ms)
  const y = date.getUTCFullYear()
  const m = String(date.getUTCMonth() + 1).padStart(2, '0')
  const d = String(date.getUTCDate()).padStart(2, '0')
  return `${y}-${m}-${d}`
}

function emptyDay(date: string): StudyActivityDay {
  return {
    date,
    count: 0,
    dictation: 0,
    review: 0,
    writing: 0,
    speaking: 0,
    pronunciation: 0,
    isVacation: false,
  }
}

/** 强度等级：0 = 无学习；1 = 1–2 次；2 = 3–5 次；3 = 6–9 次；4 = ≥10 次。 */
function levelForCount(count: number): number {
  if (!Number.isFinite(count) || count <= 0) return 0
  if (count <= LEVEL_THRESHOLDS.one) return 1
  if (count <= LEVEL_THRESHOLDS.two) return 2
  if (count <= LEVEL_THRESHOLDS.three) return 3
  return 4
}

const weeks = computed<(StudyActivityDay | null)[][]>(() => {
  const heatmap = props.heatmap
  if (!heatmap || heatmap.days.length === 0) return []
  const byDate = new Map(heatmap.days.map((day) => [day.date, day]))
  const start = parseIsoDate(heatmap.startDate)
  const end = parseIsoDate(heatmap.endDate)
  if (!Number.isFinite(start) || !Number.isFinite(end) || end < start) return []
  const dayCount = Math.round((end - start) / DAY_MS) + 1
  const weekCount = Math.max(1, Math.ceil(dayCount / 7))
  const result: (StudyActivityDay | null)[][] = Array.from({ length: weekCount }, () =>
    Array<StudyActivityDay | null>(7).fill(null),
  )
  for (let index = 0; index < dayCount; index += 1) {
    const date = formatIsoDate(start + index * DAY_MS)
    const day = byDate.get(date) ?? emptyDay(date)
    result[Math.floor(index / 7)]![index % 7] = day
  }
  return result
})

const monthLabels = computed<{ label: string; column: number }[]>(() => {
  const grid = weeks.value
  const raw: { label: string; column: number }[] = []
  let previousMonth = -1
  for (let wi = 0; wi < grid.length; wi += 1) {
    const first = grid[wi]?.[0]
    if (!first) continue
    const month = Number(first.date.slice(5, 7))
    if (month !== previousMonth) {
      raw.push({ label: `${month}月`, column: wi + 1 })
      previousMonth = month
    }
  }
  // 首尾月份可能只露出 1–2 列；过近时丢弃前一个标签，避免重叠。
  if (raw.length >= 2 && raw[1]!.column - raw[0]!.column < MONTH_MIN_GAP) raw.shift()
  return raw
})

const gridColumnCount = computed(() =>
  Math.max(1, weeks.value.length || props.heatmap?.weeks || 53),
)

const hasAnyActivity = computed(() => (props.heatmap?.totalActivities ?? 0) > 0)
const summaryItems = computed(() => {
  const heatmap = props.heatmap
  return [
    {
      key: 'total',
      label: '累计活动',
      value: heatmap?.totalActivities ?? 0,
      unit: '次',
      icon: Activity,
      tone: 'coral',
    },
    {
      key: 'days',
      label: '学习天数',
      value: heatmap?.activeDays ?? 0,
      unit: '天',
      icon: CalendarCheck2,
      tone: 'sage',
    },
    {
      key: 'current',
      label: '当前连续',
      value: heatmap?.currentStreak ?? 0,
      unit: '天',
      icon: Flame,
      tone: 'honey',
    },
    {
      key: 'longest',
      label: '最长连续',
      value: heatmap?.longestStreak ?? 0,
      unit: '天',
      icon: TrendingUp,
      tone: 'ink',
    },
  ]
})

const activeDetail = computed<StudyActivityDay | null>(() => {
  if (hovered.value) return hovered.value.day
  if (selectedDate.value && props.heatmap) {
    return props.heatmap.days.find((day) => day.date === selectedDate.value) ?? null
  }
  return null
})

const detailText = computed(() => {
  const day = activeDetail.value
  if (!day) return '把鼠标移到格子上，或用方向键浏览，查看当天的学习明细。'
  if (day.isVacation && day.count <= 0) return `${day.date} · 休假保护日（连击已冻结）`
  if (day.count <= 0) return `${day.date} · 当天没有学习记录`
  return `${day.date} · 学习 ${day.count} 次 — ${breakdownText(day)}`
})

const rangeText = computed(() => {
  const heatmap = props.heatmap
  if (!heatmap) return ''
  return `${heatmap.startDate.replaceAll('-', '.')} — ${heatmap.endDate.replaceAll('-', '.')}`
})

function breakdownEntries(day: StudyActivityDay): { label: string; count: number }[] {
  return [
    { label: '听写', count: day.dictation },
    { label: '复习', count: day.review },
    { label: '写作', count: day.writing },
    { label: '口语', count: day.speaking },
    { label: '跟读', count: day.pronunciation },
  ].filter((entry) => entry.count > 0)
}

function breakdownText(day: StudyActivityDay): string {
  const entries = breakdownEntries(day)
  return entries.length
    ? entries.map((entry) => `${entry.label} ${entry.count}`).join(' · ')
    : '没有学习记录'
}

function cellAriaLabel(day: StudyActivityDay | null): string {
  if (!day) return ''
  if (day.isVacation && day.count <= 0) return `${day.date}：休假保护日`
  if (day.count <= 0) return `${day.date}：没有学习记录`
  return `${day.date}：学习 ${day.count} 次（${breakdownText(day)}）`
}

function captureCell(day: StudyActivityDay, event: Event): void {
  const cell = event.currentTarget as HTMLElement | null
  const root = rootRef.value
  if (!cell || !root) {
    hovered.value = { day, x: 120, y: 80, below: false }
    return
  }
  const rootRect = root.getBoundingClientRect()
  const cellRect = cell.getBoundingClientRect()
  const rawX = cellRect.left - rootRect.left + cellRect.width / 2
  const x = Math.min(
    Math.max(rawX, TOOLTIP_HALF_WIDTH),
    Math.max(TOOLTIP_HALF_WIDTH, rootRect.width - TOOLTIP_HALF_WIDTH),
  )
  const above = cellRect.top - rootRect.top
  const below = above < 74
  const y = below ? cellRect.bottom - rootRect.top + 8 : above - 8
  hovered.value = { day, x, y, below }
}

function showTooltip(day: StudyActivityDay, event: Event): void {
  captureCell(day, event)
}

function onCellFocus(day: StudyActivityDay, event: Event): void {
  tabDate.value = day.date
  captureCell(day, event)
}

function hideTooltip(): void {
  hovered.value = null
}

function selectDay(day: StudyActivityDay): void {
  selectedDate.value = selectedDate.value === day.date ? null : day.date
  tabDate.value = day.date
}

function focusDay(date: string): void {
  tabDate.value = date
  void nextTick(() => {
    const selector = `.heatmap-cell[data-date="${date}"]`
    rootRef.value?.querySelector<HTMLElement>(selector)?.focus()
  })
}

function shiftDate(date: string, deltaDays: number): string | null {
  const heatmap = props.heatmap
  if (!heatmap) return null
  const target = parseIsoDate(date) + deltaDays * DAY_MS
  const start = parseIsoDate(heatmap.startDate)
  const end = parseIsoDate(heatmap.endDate)
  if (target < start || target > end) return null
  return formatIsoDate(target)
}

function onCellKeydown(event: KeyboardEvent, day: StudyActivityDay): void {
  let target: string | null = null
  if (event.key === 'ArrowLeft') target = shiftDate(day.date, -7)
  else if (event.key === 'ArrowRight') target = shiftDate(day.date, 7)
  else if (event.key === 'ArrowUp') target = shiftDate(day.date, -1)
  else if (event.key === 'ArrowDown') target = shiftDate(day.date, 1)
  else if (event.key === 'Home') target = props.heatmap?.startDate ?? null
  else if (event.key === 'End') target = props.heatmap?.endDate ?? null
  else if (event.key === 'Escape') {
    hovered.value = null
    selectedDate.value = null
    return
  } else {
    return
  }
  event.preventDefault()
  if (target) focusDay(target)
}

function scrollToLatest(): void {
  void nextTick(() => {
    const el = scrollRef.value
    if (el) el.scrollLeft = el.scrollWidth
  })
}

watch(
  () => props.heatmap,
  (heatmap) => {
    hovered.value = null
    selectedDate.value = null
    tabDate.value = heatmap?.endDate ?? null
    scrollToLatest()
  },
  { immediate: true },
)

watch(
  () => props.heatmap?.days.length,
  () => scrollToLatest(),
)

function onViewportResize(): void {
  // 桌面 → 移动等视口变化后重新对齐到最右（今天）；只在下方仍有空间时由浏览器钳制。
  scrollToLatest()
}

onMounted(() => {
  scrollToLatest()
  window.addEventListener('resize', onViewportResize)
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', onViewportResize)
})
</script>

<template>
  <section ref="rootRef" class="paper-card study-heatmap" aria-labelledby="study-heatmap-title">
    <header class="study-heatmap__head">
      <div class="study-heatmap__heading">
        <h2 id="study-heatmap-title" class="study-heatmap__title font-editorial">
          53 周学习热力图
        </h2>
        <p class="study-heatmap__sub text-pretty">
          每天完成的<strong>听写、复习、写作、口语与跟读</strong>次数；灰格代表休假保护日。
        </p>
      </div>
      <div class="study-heatmap__meta">
        <span v-if="rangeText" class="study-heatmap__range tabular-nums">{{ rangeText }}</span>
        <span class="study-heatmap__weeks tabular-nums">{{ gridColumnCount }} 周</span>
      </div>
    </header>

    <!-- 加载（首次 / 无数据） -->
    <div
      v-if="loading && !heatmap"
      class="study-heatmap__loading"
      aria-busy="true"
      aria-label="正在加载学习热力图"
    >
      <div class="study-heatmap__summary-skeleton">
        <SkeletonBlock v-for="n in 4" :key="n" height="54px" radius="14px" />
      </div>
      <SkeletonBlock width="100%" height="126px" radius="16px" />
      <p class="sr-only">正在加载学习热力图…</p>
    </div>

    <!-- 错误（无数据） -->
    <div v-else-if="error && !heatmap" class="study-heatmap__error" role="alert">
      <div class="min-w-0">
        <p class="study-heatmap__error-title">学习热力图暂时加载不出来</p>
        <p class="study-heatmap__error-text">{{ error }}</p>
      </div>
      <button
        type="button"
        class="btn btn-secondary btn-sm"
        :disabled="loading"
        @click="emit('retry')"
      >
        <RefreshCw :size="13" :stroke-width="2" aria-hidden="true" />
        重新加载
      </button>
    </div>

    <template v-else-if="heatmap">
      <p v-if="error" class="study-heatmap__stale" role="status">
        数据可能不是最新（{{ error }}）。
        <button type="button" :disabled="loading" @click="emit('retry')">重试</button>
      </p>

      <!-- 汇总 -->
      <div class="study-heatmap__summary" role="group" aria-label="学习热力图汇总">
        <div
          v-for="item in summaryItems"
          :key="item.key"
          class="heatmap-summary"
          :class="`heatmap-summary--${item.tone}`"
        >
          <span class="heatmap-summary__icon" aria-hidden="true">
            <component :is="item.icon" :size="15" :stroke-width="1.9" />
          </span>
          <span class="heatmap-summary__text">
            <span class="heatmap-summary__label">{{ item.label }}</span>
            <span class="heatmap-summary__value font-display tabular-nums">
              {{ item.value }}<small>{{ item.unit }}</small>
            </span>
          </span>
        </div>
      </div>

      <!-- 热力图 + 悬停提示 -->
      <div class="study-heatmap__board">
        <div
          v-if="hovered"
          class="heatmap-tooltip"
          :class="{ 'is-below': hovered.below }"
          role="tooltip"
          :style="{ left: `${hovered.x}px`, top: `${hovered.y}px` }"
        >
          <span class="heatmap-tooltip__date tabular-nums">{{ hovered.day.date }}</span>
          <strong class="heatmap-tooltip__count">
            {{
              hovered.day.count > 0
                ? `学习 ${hovered.day.count} 次`
                : hovered.day.isVacation
                  ? '休假保护日'
                  : '没有学习记录'
            }}
          </strong>
          <span v-if="hovered.day.count > 0" class="heatmap-tooltip__detail">
            {{ breakdownText(hovered.day) }}
          </span>
        </div>

        <div ref="scrollRef" class="heatmap-scroll scroll-soft" tabindex="-1">
          <div class="heatmap-inner" :style="{ '--heatmap-cols': gridColumnCount }">
            <div class="heatmap-months-row" aria-hidden="true">
              <span class="heatmap-weekday-spacer"></span>
              <div
                class="heatmap-months"
                :style="{ gridTemplateColumns: `repeat(${gridColumnCount}, 11px)` }"
              >
                <span
                  v-for="month in monthLabels"
                  :key="`${month.column}-${month.label}`"
                  class="heatmap-month"
                  :style="{ gridColumnStart: month.column }"
                >
                  {{ month.label }}
                </span>
              </div>
            </div>

            <div class="heatmap-body">
              <div class="heatmap-weekdays" aria-hidden="true">
                <span v-for="(label, index) in WEEKDAY_LABELS" :key="index">{{ label }}</span>
              </div>
              <div
                class="heatmap-grid"
                role="grid"
                aria-label="过去一年的学习强度热力图"
                :style="{
                  gridTemplateColumns: `repeat(${gridColumnCount}, 11px)`,
                  gridTemplateRows: 'repeat(7, 11px)',
                }"
                @mouseleave="hideTooltip"
              >
                <template v-for="(week, weekIndex) in weeks" :key="weekIndex">
                  <template v-for="(day, dayIndex) in week" :key="`${weekIndex}-${dayIndex}`">
                    <button
                      v-if="day"
                      type="button"
                      class="heatmap-cell"
                      :class="[
                        `heatmap-cell--level-${levelForCount(day.count)}`,
                        {
                          'is-vacation': day.isVacation && day.count <= 0,
                          'is-today': day.date === heatmap.endDate,
                          'is-selected': selectedDate === day.date,
                        },
                      ]"
                      role="gridcell"
                      :data-date="day.date"
                      :data-level="levelForCount(day.count)"
                      :data-count="day.count"
                      :aria-label="cellAriaLabel(day)"
                      :aria-selected="selectedDate === day.date ? 'true' : 'false'"
                      :tabindex="day.date === tabDate ? 0 : -1"
                      @mouseenter="showTooltip(day, $event)"
                      @focus="onCellFocus(day, $event)"
                      @blur="hideTooltip"
                      @click="selectDay(day)"
                      @keydown="onCellKeydown($event, day)"
                    ></button>
                    <span
                      v-else
                      class="heatmap-cell heatmap-cell--empty"
                      aria-hidden="true"
                      role="presentation"
                    ></span>
                  </template>
                </template>
              </div>
            </div>
          </div>
        </div>

        <p class="heatmap-detail" aria-live="polite">
          <span
            class="heatmap-detail__dot"
            :class="{ 'is-on': activeDetail && activeDetail.count > 0 }"
            aria-hidden="true"
          ></span>
          {{ detailText }}
        </p>
      </div>

      <footer class="study-heatmap__foot">
        <div class="heatmap-legend" aria-label="学习强度图例：从少到多">
          <span>休假</span>
          <span class="heatmap-legend__cell is-vacation" aria-label="休假保护日"></span>
          <span>少</span>
          <span
            v-for="level in [0, 1, 2, 3, 4]"
            :key="level"
            class="heatmap-legend__cell"
            :class="`heatmap-cell--level-${level}`"
            :aria-label="`强度 ${level} 级`"
          ></span>
          <span>多</span>
        </div>
        <p class="heatmap-footnote">
          每格 = 一天 · 每 1–2 次为第 1 档，3–5 次第 2 档，6–9 次第 3 档，10 次及以上第 4 档
        </p>
      </footer>

      <p v-if="!hasAnyActivity" class="study-heatmap__empty-note">暂无学习记录。</p>
    </template>
  </section>
</template>

<style scoped>
.study-heatmap {
  position: relative;
  min-width: 0;
  padding: 20px 20px 16px;
  border-radius: 24px;
  background: var(--bg-surface);
}

.study-heatmap__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
}

.study-heatmap__heading {
  min-width: 0;
}

.study-heatmap__title {
  margin-top: 5px;
  color: var(--text-primary);
  font-size: clamp(21px, 2.4vw, 27px);
  font-weight: 600;
  line-height: 1.25;
  letter-spacing: -0.012em;
}

.study-heatmap__sub {
  max-width: 68ch;
  margin-top: 5px;
  color: var(--text-secondary);
  font-size: 10.5px;
  line-height: 1.65;
}

.study-heatmap__sub strong {
  color: var(--text-primary);
  font-weight: 700;
}

.study-heatmap__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  flex: none;
}

.study-heatmap__range,
.study-heatmap__weeks {
  display: inline-flex;
  align-items: center;
  min-height: 28px;
  padding: 2px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
  white-space: nowrap;
}

.study-heatmap__weeks {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.study-heatmap__summary {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 7px;
  margin-top: 13px;
}

.heatmap-summary {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 13px;
  background: var(--bg-surface);
}

.heatmap-summary__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 29px;
  height: 29px;
  border-radius: 9px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.heatmap-summary--coral .heatmap-summary__icon {
  background: var(--accent-soft);
  color: var(--accent);
}
.heatmap-summary--sage .heatmap-summary__icon {
  background: var(--accent-soft);
  color: var(--accent);
}
.heatmap-summary--honey .heatmap-summary__icon {
  background: rgba(201, 149, 47, 0.13);
  color: #9a7425;
}
.heatmap-summary--ink .heatmap-summary__icon {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.heatmap-summary__text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.heatmap-summary__label {
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.heatmap-summary__value {
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 600;
  line-height: 1.15;
  white-space: nowrap;
}

.heatmap-summary__value small {
  margin-left: 2px;
  color: var(--text-muted);
  font-family: 'Manrope Variable', 'Noto Sans SC', sans-serif;
  font-size: 8.5px;
  font-weight: 600;
}

.study-heatmap__board {
  margin-top: 13px;
  padding: 11px 12px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.heatmap-scroll {
  overflow-x: auto;
  overflow-y: hidden;
  padding: 2px 1px 6px;
  scrollbar-width: thin;
}

.heatmap-inner {
  width: max-content;
  min-width: 100%;
}

.heatmap-months-row {
  display: flex;
  align-items: center;
  gap: 4px;
  height: 17px;
}

.heatmap-weekday-spacer {
  flex: none;
  width: 17px;
}

.heatmap-months {
  display: grid;
  column-gap: 3px;
  align-items: end;
  height: 17px;
}

.heatmap-month {
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  overflow: visible;
}

.heatmap-body {
  display: flex;
  align-items: flex-start;
  gap: 4px;
}

.heatmap-weekdays {
  display: grid;
  grid-template-rows: repeat(7, 11px);
  row-gap: 3px;
  flex: none;
  width: 13px;
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 8px;
  font-weight: 600;
  line-height: 11px;
  text-align: right;
}

.heatmap-grid {
  display: grid;
  gap: 3px;
  grid-auto-flow: column;
  width: max-content;
}

.heatmap-cell {
  display: block;
  width: 11px;
  height: 11px;
  padding: 0;
  border: 0;
  border-radius: 3px;
  background: #edf0e8;
  cursor: pointer;
  transition:
    transform 0.12s ease,
    outline-color 0.12s ease;
}

.heatmap-cell:hover,
.heatmap-cell:focus-visible {
  z-index: 1;
  outline: 2px solid var(--border-subtle);
  outline-offset: 1px;
  transform: scale(1.18);
}

.heatmap-cell--level-0 {
  background: var(--bg-subtle);
}
.heatmap-cell--level-1 {
  background: #dbeafe;
}
.heatmap-cell--level-2 {
  background: #93c5fd;
}
.heatmap-cell--level-3 {
  background: #3b82f6;
}
.heatmap-cell--level-4 {
  background: #1d4ed8;
}
.heatmap-cell.is-vacation,
.heatmap-legend__cell.is-vacation {
  background: #cbd5e1;
}

:global(.dark) .heatmap-cell.is-vacation,
:global(.dark) .heatmap-legend__cell.is-vacation {
  background: #475569;
}

:global(.dark) .heatmap-cell--level-1 {
  background: #1e3a8a;
}
:global(.dark) .heatmap-cell--level-2 {
  background: #1d4ed8;
}
:global(.dark) .heatmap-cell--level-3 {
  background: #3b82f6;
}
:global(.dark) .heatmap-cell--level-4 {
  background: #60a5fa;
}

.heatmap-cell.is-today {
  outline: 1px solid var(--accent);
  outline-offset: 1px;
}

.heatmap-cell.is-selected {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}

.heatmap-cell--empty {
  visibility: hidden;
  pointer-events: none;
}

.study-heatmap__error {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
  margin-top: 14px;
  padding: 12px 13px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 14px;
  background: rgba(200, 77, 53, 0.06);
}

.study-heatmap__error-title {
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.study-heatmap__error-text {
  margin-top: 2px;
  color: var(--sem-err);
  font-size: 9.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.study-heatmap__stale {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
  margin-top: 10px;
  padding: 5px 9px;
  border-radius: 8px;
  background: var(--accent-soft);
  color: var(--sem-warn);
  font-size: 9px;
}

.study-heatmap__stale button {
  color: var(--sem-warn);
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.study-heatmap__loading {
  display: flex;
  flex-direction: column;
  gap: 9px;
  margin-top: 14px;
}

.study-heatmap__summary-skeleton {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 7px;
}

.heatmap-tooltip {
  position: absolute;
  z-index: 30;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
  min-width: 156px;
  max-width: 220px;
  padding: 7px 10px 6px;
  border: 1px solid var(--border-strong);
  border-radius: var(--ui-radius-md);
  background: var(--hero-bg);
  color: var(--hero-fg);
  pointer-events: none;
  transform: translate(-50%, -100%);
  text-align: center;
}

.heatmap-tooltip.is-below {
  transform: translate(-50%, 0);
}

.heatmap-tooltip::after {
  content: '';
  position: absolute;
  left: 50%;
  bottom: -5px;
  width: 9px;
  height: 9px;
  background: var(--hero-bg);
  transform: translateX(-50%) rotate(45deg);
}

.heatmap-tooltip.is-below::after {
  top: -5px;
  bottom: auto;
}

.heatmap-tooltip__date {
  color: var(--hero-muted);
  font-size: 8px;
  font-weight: 600;
  letter-spacing: 0.03em;
}

.heatmap-tooltip__count {
  font-size: 11px;
  font-weight: 700;
  line-height: 1.4;
  white-space: nowrap;
}

.heatmap-tooltip__detail {
  color: var(--hero-accent);
  font-size: 8.5px;
  line-height: 1.45;
}

.heatmap-detail {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  min-height: 17px;
  margin-top: 4px;
  color: var(--text-secondary);
  font-size: 9.5px;
  line-height: 1.55;
}

.heatmap-detail__dot {
  flex: none;
  width: 5px;
  height: 5px;
  margin-top: 4px;
  border-radius: 50%;
  background: var(--bg-subtle);
}

.heatmap-detail__dot.is-on {
  background: #5fa581;
}

.study-heatmap__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 7px 14px;
  margin-top: 9px;
}

.heatmap-legend {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
  white-space: nowrap;
}

.heatmap-legend__cell {
  width: 11px;
  height: 11px;
  border-radius: 3px;
}

.heatmap-footnote {
  color: var(--text-muted);
  font-size: 8.5px;
  line-height: 1.55;
}

.study-heatmap__empty-note {
  margin-top: 9px;
  padding: 8px 10px;
  border: 1px dashed var(--border-subtle);
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--text-secondary);
  font-size: 9.5px;
  line-height: 1.6;
}

@media (max-width: 760px) {
  .study-heatmap {
    padding: 15px 13px 13px;
    border-radius: 20px;
  }
  .study-heatmap__summary {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .study-heatmap__summary-skeleton {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .heatmap-summary {
    padding: 7px 8px;
  }
  .heatmap-summary__value {
    font-size: 17px;
  }
  .study-heatmap__board {
    padding: 9px 8px 7px;
  }
  .heatmap-footnote {
    flex-basis: 100%;
  }
}

@media (prefers-reduced-motion: reduce) {
  .heatmap-cell {
    transition: none;
  }
}
</style>
