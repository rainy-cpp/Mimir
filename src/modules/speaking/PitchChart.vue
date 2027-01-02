<script setup lang="ts">
/**
 * 语调曲线（YIN）：纯 SVG 折线图，无第三方图表依赖。
 *
 * - viewBox 固定 0 0 100 40，preserveAspectRatio="none"，随容器宽度自适应拉伸；
 * - 输入为 0–1 归一化音高序列，x 按点数均匀分布，y 做上下留白映射；
 * - 自动忽略 NaN / Infinity 等非法点；0 或 1 个有效点也能安全渲染（画一小段水平线）；
 * - 用户曲线用珊瑚色 + 渐变填充，参考曲线用灰色虚线；无有效用户数据时显示占位说明。
 */
import { computed, useId } from 'vue'
import { Activity } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    /** 用户音高曲线（0–1 归一化）。 */
    user: number[]
    /** 参考音高曲线（可选，0–1 归一化）。 */
    reference?: number[] | null
    /** SVG 渲染高度（px）。 */
    height?: number
  }>(),
  { reference: null, height: 132 },
)

const VIEW_W = 100
const VIEW_H = 40
/** 上下留白，避免线宽与端点被裁切。 */
const PAD_Y = 4
const PLOT_TOP = PAD_Y
const PLOT_BOTTOM = VIEW_H - PAD_Y
const GRID_Y = [PLOT_TOP, VIEW_H / 2, PLOT_BOTTOM] as const
const GRID_X = [25, 50, 75] as const
const EMPTY_TEXT = '未检测到稳定的语调曲线（语速过快或声音过轻时可能出现）'

const gradientId = `pitch-gradient-${useId().replace(/[^a-zA-Z0-9_-]/g, '')}`

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.min(1, Math.max(0, value))
}

/** 清洗输入：只保留有限数值并归一到 0–1。 */
function cleanCurve(values: number[] | null | undefined): number[] {
  if (!Array.isArray(values)) return []
  return values
    .filter((value): value is number => typeof value === 'number' && Number.isFinite(value))
    .map(clamp01)
}

function yOf(value: number): number {
  return PLOT_BOTTOM - clamp01(value) * (PLOT_BOTTOM - PLOT_TOP)
}

function xOf(index: number, count: number): number {
  if (count <= 1) return VIEW_W / 2
  return (index / (count - 1)) * VIEW_W
}

function toPolyline(values: number[]): string {
  if (values.length === 0) return ''
  // 单点无法连成线：在中间高度画一小段水平线，保证图表可见。
  if (values.length === 1) {
    const y = yOf(values[0]!)
    return `${(VIEW_W / 2 - 4).toFixed(2)},${y.toFixed(2)} ${(VIEW_W / 2 + 4).toFixed(2)},${y.toFixed(2)}`
  }
  return values
    .map((value, index) => `${xOf(index, values.length).toFixed(2)},${yOf(value).toFixed(2)}`)
    .join(' ')
}

/** 曲线下方渐变填充区域：必须是合法的 path 命令（M/L/Z），不能直接复用 polyline 的点串。 */
function toAreaPath(values: number[]): string {
  if (values.length === 0) return ''
  let path = `M 0 ${VIEW_H}`
  if (values.length === 1) {
    const y = yOf(values[0]!).toFixed(2)
    path += ` L ${(VIEW_W / 2 - 4).toFixed(2)} ${y} L ${(VIEW_W / 2 + 4).toFixed(2)} ${y}`
  } else {
    values.forEach((value, index) => {
      path += ` L ${xOf(index, values.length).toFixed(2)} ${yOf(value).toFixed(2)}`
    })
  }
  return `${path} L ${VIEW_W} ${VIEW_H} Z`
}

const userPoints = computed(() => cleanCurve(props.user))
const referencePoints = computed(() => cleanCurve(props.reference))
const hasUser = computed(() => userPoints.value.length > 0)
const hasReference = computed(() => hasUser.value && referencePoints.value.length > 0)
const userPolyline = computed(() => toPolyline(userPoints.value))
const referencePolyline = computed(() => toPolyline(referencePoints.value))
/** 曲线下方渐变填充区域：从底边闭合。 */
const userArea = computed(() => toAreaPath(userPoints.value))

const safeHeight = computed(() => {
  const value = Number(props.height)
  return Number.isFinite(value) && value > 0 ? value : 132
})
</script>

<template>
  <div class="pitch-chart" :class="{ 'pitch-chart--empty': !hasUser }">
    <div v-if="!hasUser" class="pitch-chart__empty" role="status">
      <span class="pitch-chart__empty-icon" aria-hidden="true">
        <Activity :size="16" :stroke-width="1.9" />
      </span>
      <span>{{ EMPTY_TEXT }}</span>
    </div>

    <template v-else>
      <div class="pitch-chart__canvas" :style="{ height: `${safeHeight}px` }">
        <svg
          class="pitch-chart__svg"
          :viewBox="`0 0 ${VIEW_W} ${VIEW_H}`"
          preserveAspectRatio="none"
          role="img"
          aria-label="语调曲线"
        >
          <defs>
            <linearGradient :id="gradientId" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stop-color="#2563eb" stop-opacity="0.24" />
              <stop offset="100%" stop-color="#2563eb" stop-opacity="0" />
            </linearGradient>
          </defs>

          <g class="pitch-chart__grid" aria-hidden="true">
            <line v-for="y in GRID_Y" :key="`h-${y}`" x1="0" :y1="y" :x2="VIEW_W" :y2="y" />
            <line v-for="x in GRID_X" :key="`v-${x}`" :x1="x" y1="0" :x2="x" :y2="VIEW_H" />
          </g>

          <polyline
            v-if="hasReference"
            class="pitch-chart__ref"
            :points="referencePolyline"
            fill="none"
            vector-effect="non-scaling-stroke"
            aria-hidden="true"
          />

          <path class="pitch-chart__area" :d="userArea" :fill="`url(#${gradientId})`" />

          <polyline
            class="pitch-chart__user"
            :points="userPolyline"
            fill="none"
            vector-effect="non-scaling-stroke"
            aria-hidden="true"
          />
        </svg>
      </div>

      <div class="pitch-chart__legend" aria-hidden="true">
        <span class="pitch-chart__key">
          <i class="pitch-chart__swatch pitch-chart__swatch--user"></i>
          你的语调
        </span>
        <span v-if="hasReference" class="pitch-chart__key">
          <i class="pitch-chart__swatch pitch-chart__swatch--ref"></i>
          参考语调
        </span>
        <span class="pitch-chart__axis">左：句首 · 右：句尾</span>
      </div>
    </template>
  </div>
</template>

<style scoped>
.pitch-chart {
  min-width: 0;
}

.pitch-chart__canvas {
  width: 100%;
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.pitch-chart__svg {
  display: block;
  width: 100%;
  height: 100%;
}

.pitch-chart__grid line {
  stroke: var(--border-subtle);
  stroke-width: 1;
  stroke-dasharray: 3 5;
  vector-effect: non-scaling-stroke;
}

.pitch-chart__ref {
  stroke: var(--border-subtle);
  stroke-width: 1.5;
  stroke-dasharray: 5 4;
  stroke-linecap: round;
  stroke-linejoin: round;
  vector-effect: non-scaling-stroke;
}

.pitch-chart__user {
  stroke: var(--coral-500, var(--accent));
  stroke-width: 2.2;
  stroke-linecap: round;
  stroke-linejoin: round;
  vector-effect: non-scaling-stroke;
}

.pitch-chart__area {
  pointer-events: none;
}

.pitch-chart__legend {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 14px;
  margin-top: 8px;
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.4;
}

.pitch-chart__key {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.pitch-chart__swatch {
  display: inline-block;
  width: 18px;
  height: 0;
  border-top: 2.5px solid var(--coral-500, var(--accent));
  border-radius: 999px;
}

.pitch-chart__swatch--ref {
  border-top: 2px dashed var(--border-strong);
}

.pitch-chart__axis {
  margin-left: auto;
  color: var(--text-muted);
  font-weight: 500;
  white-space: nowrap;
}

.pitch-chart__empty {
  display: flex;
  align-items: center;
  gap: 9px;
  min-height: 76px;
  padding: 14px;
  border: 1px dashed var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.pitch-chart__empty-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 11px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

@media (max-width: 480px) {
  .pitch-chart__axis {
    margin-left: 0;
    flex-basis: 100%;
  }
}
</style>
