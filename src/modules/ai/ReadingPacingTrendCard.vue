<script setup lang="ts">
/**
 * 单篇阅读配速趋势（分钟/篇，对照 20 分钟机考标准配速基准线）：
 * 替代失真的「单题耗时 vs 正确率散点图」。零毛玻璃、无 drop-shadow。
 */
import { computed, useId } from 'vue'
import { Timer } from 'lucide-vue-next'
import type { ReadingPacingPoint } from '@/types/analytics'
import { formatNumber, formatShortDate } from './diagnosticsUtils'

const props = withDefaults(
  defineProps<{
    points: ReadingPacingPoint[]
    benchmarkMin?: number
  }>(),
  { benchmarkMin: 20 },
)

const titleId = `pacing-title-${useId()}`

const W = 560
const H = 240
const L = 44
const R = 22
const T = 22
const B = 44

const chart = computed(() => {
  const innerW = W - L - R
  const innerH = H - T - B
  const bottom = T + innerH
  const list = Array.isArray(props.points) ? props.points : []
  const maxVal = Math.max(props.benchmarkMin + 8, ...list.map((p) => p.elapsedMinutes + 3), 30)
  const yMax = Math.ceil(maxVal / 5) * 5

  const sx = (idx: number): number =>
    list.length <= 1 ? L + innerW / 2 : L + (idx / (list.length - 1)) * innerW
  const sy = (mins: number): number => T + (1 - Math.min(yMax, Math.max(0, mins)) / yMax) * innerH

  const plotted = list.map((p, idx) => {
    const x = sx(idx)
    const y = sy(p.elapsedMinutes)
    return {
      key: `${p.attemptId}-${idx}`,
      x,
      y,
      minutes: p.elapsedMinutes,
      minutesText: `${formatNumber(p.elapsedMinutes, 1)}m`,
      title: p.title || p.unitLabel || '阅读练习',
      unitLabel: p.unitLabel,
      accuracyPct: p.accuracyPct,
      overBenchmark: p.overBenchmark,
      dateText: formatShortDate(p.createdAtMs),
      showDate: idx % Math.max(1, Math.ceil(list.length / 6)) === 0 || idx === list.length - 1,
      labelY: y < T + 18 ? y + 15 : y - 9,
    }
  })

  const linePath = plotted
    .map((p, idx) => `${idx === 0 ? 'M' : 'L'} ${p.x.toFixed(1)} ${p.y.toFixed(1)}`)
    .join(' ')

  const ticks: Array<{ value: number; y: number }> = []
  const step = yMax <= 30 ? 5 : 10
  for (let v = 0; v <= yMax; v += step) {
    ticks.push({ value: v, y: sy(v) })
  }

  return {
    innerW,
    innerH,
    bottom,
    benchmarkY: sy(props.benchmarkMin),
    plotted,
    linePath,
    ticks,
  }
})

const avgMinutes = computed(() => {
  const list = props.points
  if (!list.length) return null
  const sum = list.reduce((acc, p) => acc + p.elapsedMinutes, 0)
  return formatNumber(sum / list.length, 1)
})
</script>

<template>
  <section class="diag-card" :aria-labelledby="titleId">
    <header class="diag-card__head">
      <span class="diag-card__icon" aria-hidden="true">
        <Timer :size="15" :stroke-width="1.9" />
      </span>
      <div class="diag-card__copy">
        <h3 :id="titleId" class="diag-card__title">单篇阅读配速趋势</h3>
        <p class="diag-card__sub">
          统计每篇阅读实际用时（分钟/篇），虚线为 {{ benchmarkMin }} 分钟机考标准线
        </p>
      </div>
      <span v-if="avgMinutes" class="diag-card__badge tabular-nums">
        篇均 {{ avgMinutes }} 分钟
      </span>
    </header>

    <div v-if="chart.plotted.length === 0" class="diag-empty">
      <p class="diag-empty__title">暂无单篇阅读用时记录</p>
      <p class="diag-empty__desc">
        在题库完成并提交任意 1 篇阅读文章后，这里会持续追踪你的单篇配速与 20 分钟标准线的差距。
      </p>
    </div>

    <div v-else class="diag-scroll">
      <svg
        class="pacing-svg"
        :viewBox="`0 0 ${W} ${H}`"
        role="img"
        :aria-label="`单篇阅读配速趋势图，共 ${chart.plotted.length} 篇`"
        preserveAspectRatio="xMidYMid meet"
      >
        <g class="grid" aria-hidden="true">
          <line
            v-for="tick in chart.ticks"
            :key="`t-${tick.value}`"
            :x1="L"
            :x2="L + chart.innerW"
            :y1="tick.y"
            :y2="tick.y"
          />
        </g>

        <g class="axis-ticks" aria-hidden="true">
          <text
            v-for="tick in chart.ticks"
            :key="`lbl-${tick.value}`"
            :x="L - 8"
            :y="tick.y + 3.5"
            text-anchor="end"
          >
            {{ tick.value }}m
          </text>
        </g>

        <!-- 20 分钟机考基准线 -->
        <line
          class="benchmark-line"
          :x1="L"
          :x2="L + chart.innerW"
          :y1="chart.benchmarkY"
          :y2="chart.benchmarkY"
        />
        <text
          class="benchmark-label"
          :x="L + chart.innerW - 2"
          :y="chart.benchmarkY - 5"
          text-anchor="end"
        >
          标准配速 {{ benchmarkMin }} 分钟
        </text>

        <line
          class="axis-line"
          :x1="L"
          :x2="L + chart.innerW"
          :y1="chart.bottom"
          :y2="chart.bottom"
        />

        <path v-if="chart.plotted.length > 1" class="pacing-line" :d="chart.linePath" fill="none" />

        <g
          v-for="pt in chart.plotted"
          :key="pt.key"
          class="pacing-point"
          :class="{ 'is-over': pt.overBenchmark }"
        >
          <circle :cx="pt.x" :cy="pt.y" r="4.2" />
          <text class="pacing-val" :x="pt.x" :y="pt.labelY" text-anchor="middle">
            {{ pt.minutesText }}
          </text>
          <text
            v-if="pt.showDate"
            class="pacing-date"
            :x="pt.x"
            :y="chart.bottom + 16"
            text-anchor="middle"
          >
            {{ pt.dateText }}
          </text>
          <title>
            {{ pt.title }} · 用时 {{ pt.minutesText }} · 正确率 {{ pt.accuracyPct }}% ·
            {{ pt.dateText }}
          </title>
        </g>
      </svg>
    </div>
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
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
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
  max-width: 440px;
  margin: 5px auto 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.6;
}

.diag-scroll {
  min-width: 0;
  overflow-x: auto;
}

.pacing-svg {
  display: block;
  width: 100%;
  height: auto;
}

.grid line {
  stroke: var(--border-subtle);
  stroke-width: 1;
}

.axis-line {
  stroke: var(--border-strong);
  stroke-width: 1.2;
}

.axis-ticks text {
  fill: var(--text-muted);
  font-size: 10px;
}

.benchmark-line {
  stroke: var(--sem-warn);
  stroke-width: 1.5;
  stroke-dasharray: 5 4;
}

.benchmark-label {
  fill: var(--sem-warn);
  font-size: 10px;
  font-weight: 650;
}

.pacing-line {
  stroke: var(--accent);
  stroke-width: 2.2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.pacing-point circle {
  fill: var(--bg-surface);
  stroke: var(--sem-ok);
  stroke-width: 2.3;
}

.pacing-point.is-over circle {
  stroke: var(--sem-err);
}

.pacing-val {
  fill: var(--text-primary);
  font-size: 10.5px;
  font-weight: 700;
}

.pacing-date {
  fill: var(--text-muted);
  font-size: 10px;
}
</style>
