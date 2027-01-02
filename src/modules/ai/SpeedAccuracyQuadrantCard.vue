<script setup lang="ts">
/**
 * 学情诊断图 2：耗时 vs 正确率象限散点。
 * 每个点 = 一个 (module, question_type) 聚合：
 * 横轴为平均作答耗时（越靠左越快），纵轴为正确率（越高越准）；
 * 虚线分界：平均耗时（快 / 慢）与 60% 正确率（准 / 不准）。
 * 布局计算（坐标映射 / 刻度 / 标签避让）见 ./quadrantLayout.ts。
 */
import { computed, useId } from 'vue'
import { Target } from 'lucide-vue-next'
import type { SpeedAccuracyPoint } from '@/types/analytics'
import { formatNumber, formatPercent, formatSeconds } from './diagnosticsUtils'
import {
  QUADRANT_H as H,
  QUADRANT_L as L,
  QUADRANT_T as T,
  QUADRANT_W as W,
  buildQuadrantChart,
  quadrantLegend,
} from './quadrantLayout'

const props = defineProps<{ points: SpeedAccuracyPoint[] }>()

const titleId = `quadrant-title-${useId()}`

const chart = computed(() => buildQuadrantChart(props.points))
const legend = computed(() => quadrantLegend(chart.value.points))
const ariaLabel = computed(
  () =>
    `耗时与正确率象限散点图，共 ${chart.value.points.length} 个数据点。横轴为平均耗时（秒），纵轴为正确率（%），分界线为平均耗时与 60% 正确率。`,
)
</script>

<template>
  <section class="diag-card quadrant-card" :aria-labelledby="titleId">
    <header class="diag-card__head">
      <span class="diag-card__icon" aria-hidden="true">
        <Target :size="15" :stroke-width="1.9" />
      </span>
      <div class="diag-card__copy">
        <h3 :id="titleId" class="diag-card__title">耗时 vs 正确率象限</h3>
        <p class="diag-card__sub">
          横轴为平均耗时（越靠左越快），纵轴为正确率（越高越准），虚线为分界（平均耗时 / 60%）
        </p>
      </div>
      <span v-if="chart.points.length" class="diag-card__badge tabular-nums">
        {{ chart.points.length }} 组
      </span>
    </header>

    <div v-if="chart.points.length === 0" class="diag-empty">
      <p class="diag-empty__title">暂无做题耗时记录</p>
      <p class="diag-empty__desc">
        需要作答遥测（模块 + 题型 + 耗时 + 对错）才会生成象限点，完成一轮阅读 / 听力练习后再来看看。
      </p>
    </div>

    <template v-else>
      <div class="diag-chart__scroll">
        <svg
          class="quadrant-svg"
          :viewBox="`0 0 ${W} ${H}`"
          role="img"
          :aria-label="ariaLabel"
          preserveAspectRatio="xMidYMid meet"
        >
          <!-- 四象限底色 -->
          <rect
            v-for="(quadrant, index) in chart.quadrants"
            :key="index"
            class="quadrant-bg"
            :class="`quadrant-bg--${quadrant.tone}`"
            :x="quadrant.x"
            :y="quadrant.y"
            :width="quadrant.width"
            :height="quadrant.height"
          />

          <!-- 网格与坐标轴 -->
          <g class="grid" aria-hidden="true">
            <line
              v-for="tick in chart.yTicks"
              :key="`gy-${tick.value}`"
              :x1="L"
              :x2="L + chart.innerW"
              :y1="tick.y"
              :y2="tick.y"
            />
            <line
              v-for="tick in chart.xTicks"
              :key="`gx-${tick.value}`"
              :x1="tick.x"
              :x2="tick.x"
              :y1="T"
              :y2="T + chart.innerH"
            />
          </g>
          <rect class="quadrant-frame" :x="L" :y="T" :width="chart.innerW" :height="chart.innerH" />
          <line
            class="split-line"
            :x1="chart.splitX"
            :x2="chart.splitX"
            :y1="T"
            :y2="T + chart.innerH"
          />
          <line
            class="split-line"
            :x1="L"
            :x2="L + chart.innerW"
            :y1="chart.splitY"
            :y2="chart.splitY"
          />

          <!-- 象限说明 -->
          <g class="quadrant-labels" aria-hidden="true">
            <text
              v-for="label in chart.quadrantLabels"
              :key="label.text"
              :x="label.x"
              :y="label.y"
              :text-anchor="label.anchor"
            >
              {{ label.text }}
            </text>
          </g>

          <!-- 刻度 -->
          <g class="axis-ticks" aria-hidden="true">
            <text
              v-for="tick in chart.xTicks"
              :key="`tx-${tick.value}`"
              :x="tick.x"
              :y="T + chart.innerH + 17"
              text-anchor="middle"
            >
              {{ formatNumber(tick.value, 1) }}
            </text>
            <text
              v-for="tick in chart.yTicks"
              :key="`ty-${tick.value}`"
              :x="L - 8"
              :y="tick.y + 3.5"
              text-anchor="end"
            >
              {{ tick.value }}
            </text>
          </g>
          <text class="axis-title" :x="L + chart.innerW / 2" :y="H - 12" text-anchor="middle">
            平均耗时（秒）
          </text>
          <text
            class="axis-title"
            :x="14"
            :y="T + chart.innerH / 2"
            text-anchor="middle"
            :transform="`rotate(-90 14 ${T + chart.innerH / 2})`"
          >
            正确率（%）
          </text>

          <!-- 数据点 + 点标签 -->
          <g v-for="point in chart.points" :key="point.key" class="plot-point">
            <circle
              :cx="point.cx"
              :cy="point.cy"
              r="4.5"
              :fill="point.color"
              stroke="var(--bg-surface)"
              stroke-width="1.5"
            />
            <text
              class="point-label"
              :x="point.cx + point.dx"
              :y="point.cy + point.dy"
              :text-anchor="point.anchor"
            >
              {{ point.label }}
            </text>
            <title>
              {{ point.fullLabel }} · 平均 {{ formatSeconds(point.x) }} · 正确率
              {{ formatPercent(point.y) }} · {{ point.count }} 次作答
            </title>
          </g>
        </svg>
      </div>

      <div class="quadrant-foot">
        <ul v-if="legend.length > 1" class="quadrant-legend" aria-label="模块图例">
          <li v-for="entry in legend" :key="entry.key">
            <span class="quadrant-legend__dot" :style="{ background: entry.color }"></span>
            {{ entry.label }}
          </li>
        </ul>
        <p class="quadrant-note">悬停数据点可查看完整标签、耗时、正确率与作答次数。</p>
      </div>
    </template>
  </section>
</template>

<style scoped>
.diag-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 14px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.diag-card__head {
  display: flex;
  align-items: flex-start;
  gap: 9px;
}

.diag-card__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 26px;
  height: 26px;
  border-radius: 8px;
  background: var(--accent-soft);
  color: var(--accent);
}

.diag-card__copy {
  flex: 1 1 auto;
  min-width: 0;
}

.diag-card__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.35;
}

.diag-card__sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.diag-card__badge {
  flex: none;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 600;
}

.diag-empty {
  padding: 18px 6px 14px;
  text-align: center;
}

.diag-empty__title {
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
}

.diag-empty__desc {
  max-width: 460px;
  margin: 5px auto 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.6;
}

.diag-chart__scroll {
  min-width: 0;
  overflow-x: auto;
}

.quadrant-svg {
  display: block;
  width: 100%;
  height: auto;
}

.quadrant-bg--good {
  fill: rgba(16, 185, 129, 0.07);
}

.quadrant-bg--slow {
  fill: rgba(37, 99, 235, 0.06);
}

.quadrant-bg--rush {
  fill: rgba(245, 158, 11, 0.08);
}

.quadrant-bg--weak {
  fill: rgba(244, 63, 94, 0.07);
}

.grid line {
  stroke: var(--border-subtle);
  stroke-width: 1;
}

.quadrant-frame {
  fill: none;
  stroke: var(--border-strong);
  stroke-width: 1.2;
}

.split-line {
  stroke: var(--text-faint);
  stroke-width: 1.2;
  stroke-dasharray: 5 4;
  opacity: 0.85;
}

.quadrant-labels text {
  fill: var(--text-faint);
  font-size: 11px;
  font-weight: 600;
}

.axis-ticks text {
  fill: var(--text-muted);
  font-size: 10.5px;
}

.axis-title {
  fill: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.point-label {
  fill: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 500;
  paint-order: stroke;
  stroke: var(--bg-surface);
  stroke-width: 3px;
  stroke-linejoin: round;
}

.quadrant-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 14px;
}

.quadrant-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.quadrant-legend li {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-muted);
  font-size: 11px;
}

.quadrant-legend__dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
}

.quadrant-note {
  color: var(--text-faint);
  font-size: 10.5px;
  line-height: 1.5;
}

@media (max-width: 559px) {
  .quadrant-svg {
    min-width: 480px;
  }
}
</style>
