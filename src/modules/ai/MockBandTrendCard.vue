<script setup lang="ts">
/**
 * 模考走势（Mimir v2.0+）：
 * 全真模考分数散点（按听/读/写/综合分色）+ EWMA 平滑能力走势折线。
 * 零毛玻璃、无 drop-shadow。
 */
import { computed, useId } from 'vue'
import { TrendingUp } from 'lucide-vue-next'
import type { MockBandPoint, MockTrendPoint } from '@/types/analytics'
import { clampNumber, formatBand, formatShortDate } from './diagnosticsUtils'

const props = defineProps<{ points: Array<MockTrendPoint | MockBandPoint> }>()

const uid = useId()
const titleId = `band-title-${uid}`

const W = 560
const H = 270
const L = 44
const R = 24
const T = 26
const B = 52

const MODULE_META: Record<string, { label: string; color: string }> = {
  listening: { label: '听力', color: '#2563eb' },
  reading: { label: '阅读', color: '#059669' },
  writing: { label: '写作', color: '#d97706' },
  overall: { label: '全科', color: 'var(--accent)' },
}

function moduleMeta(mod: string): { label: string; color: string } {
  const key = (mod ?? '').trim().toLowerCase()
  return MODULE_META[key] ?? MODULE_META.overall!
}

const chart = computed(() => {
  const innerW = W - L - R
  const innerH = H - T - B
  const bottom = T + innerH

  const valid = (Array.isArray(props.points) ? props.points : [])
    .filter((p) => Number.isFinite(p.estimatedBand))
    .sort((a, b) => a.startedAtMs - b.startedAtMs)

  const count = valid.length
  const labelStep = Math.max(1, Math.ceil(count / 7))
  const sx = (index: number): number =>
    count <= 1 ? L + innerW / 2 : L + (index / (count - 1)) * innerW
  const sy = (band: number): number => T + (1 - clampNumber(band, 4, 9) / 9) * innerH

  const syScaled = (band: number): number => {
    const norm = (clampNumber(band, 4, 9) - 4) / 5
    return T + (1 - norm) * innerH
  }
  void sy

  const points = valid.map((item, index) => {
    const x = sx(index)
    const y = syScaled(item.estimatedBand)
    const ewmaVal =
      'ewmaBand' in item && Number.isFinite(item.ewmaBand) ? item.ewmaBand : item.estimatedBand
    const ewmaY = syScaled(ewmaVal)
    const mod = 'module' in item ? item.module : 'overall'
    const meta = moduleMeta(mod)
    return {
      key: `${item.sessionId}-${index}`,
      title: (item.title || '').trim() || '全真模考',
      moduleLabel: meta.label,
      color: meta.color,
      band: item.estimatedBand,
      bandText: formatBand(item.estimatedBand),
      ewmaText: formatBand(ewmaVal),
      x,
      y,
      ewmaY,
      dateText: formatShortDate(item.startedAtMs),
      showDate: index % labelStep === 0 || index === count - 1,
      labelY: y < T + 20 ? y + 16 : y - 9,
    }
  })

  const ewmaLinePath = points
    .map((pt, idx) => `${idx === 0 ? 'M' : 'L'} ${pt.x.toFixed(1)} ${pt.ewmaY.toFixed(1)}`)
    .join(' ')

  return {
    points,
    ewmaLinePath,
    innerW,
    innerH,
    bottom,
    yTicks: [4, 5, 6, 7, 8, 9].map((value) => ({ value, y: syScaled(value) })),
  }
})

const latest = computed(() => chart.value.points[chart.value.points.length - 1] ?? null)
</script>

<template>
  <section class="diag-card band-card" :aria-labelledby="titleId">
    <header class="diag-card__head">
      <span class="diag-card__icon" aria-hidden="true">
        <TrendingUp :size="15" :stroke-width="1.9" />
      </span>
      <div class="diag-card__copy">
        <h3 :id="titleId" class="diag-card__title">模考走势</h3>
        <p class="diag-card__sub">圆点为历次全真模考实测分，实线为 EWMA 平滑能力走势</p>
      </div>
      <span v-if="latest" class="diag-card__badge tabular-nums">
        平滑趋势 {{ latest.ewmaText }}
      </span>
    </header>

    <div v-if="chart.points.length === 0" class="diag-empty">
      <p class="diag-empty__title">暂无全真模考记录</p>
      <p class="diag-empty__desc">
        完成并提交一次全真模考后，这里会按时间顺序呈现成绩散点与平滑能力走势。
      </p>
    </div>

    <template v-else>
      <div class="legend-row" aria-label="模块图例">
        <span class="legend-item">
          <span class="legend-dot" style="background: #2563eb"></span>听力
        </span>
        <span class="legend-item">
          <span class="legend-dot" style="background: #059669"></span>阅读
        </span>
        <span class="legend-item">
          <span class="legend-dot" style="background: #d97706"></span>写作
        </span>
        <span class="legend-item">
          <span class="legend-dot" style="background: var(--accent)"></span>全科 / EWMA 平滑线
        </span>
      </div>

      <div class="diag-chart__scroll">
        <svg
          class="band-svg"
          :viewBox="`0 0 ${W} ${H}`"
          role="img"
          :aria-label="`模考走势图，共 ${chart.points.length} 次记录`"
          preserveAspectRatio="xMidYMid meet"
        >
          <g class="grid" aria-hidden="true">
            <line
              v-for="tick in chart.yTicks"
              :key="`gy-${tick.value}`"
              :x1="L"
              :x2="L + chart.innerW"
              :y1="tick.y"
              :y2="tick.y"
            />
          </g>
          <g class="axis-ticks" aria-hidden="true">
            <text
              v-for="tick in chart.yTicks"
              :key="`ty-${tick.value}`"
              :x="L - 8"
              :y="tick.y + 3.5"
              text-anchor="end"
            >
              {{ tick.value }}.0
            </text>
          </g>
          <line
            class="axis-line"
            :x1="L"
            :x2="L + chart.innerW"
            :y1="chart.bottom"
            :y2="chart.bottom"
          />

          <!-- EWMA 平滑能力折线 -->
          <path
            v-if="chart.points.length > 1"
            class="band-line"
            :d="chart.ewmaLinePath"
            fill="none"
          />

          <!-- 全真模考实测散点 -->
          <g v-for="point in chart.points" :key="point.key" class="band-point">
            <circle
              :cx="point.x"
              :cy="point.y"
              r="4.5"
              :stroke="point.color"
              fill="var(--bg-surface)"
              stroke-width="2.4"
            />
            <text class="band-value" :x="point.x" :y="point.labelY" text-anchor="middle">
              {{ point.bandText }}
            </text>
            <text
              v-if="point.showDate"
              class="band-date"
              :x="point.x"
              :y="chart.bottom + 17"
              text-anchor="middle"
            >
              {{ point.dateText }}
            </text>
            <title>
              {{ point.title }}（{{ point.moduleLabel }}）· 实测 {{ point.bandText }} · EWMA
              {{ point.ewmaText }} · {{ point.dateText }}
            </title>
          </g>

          <text class="axis-title" :x="L + chart.innerW / 2" :y="H - 10" text-anchor="middle">
            模考日期
          </text>
        </svg>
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
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 700;
}

.legend-row {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  color: var(--text-muted);
  font-size: 11px;
}

.legend-item {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.legend-dot {
  width: 8px;
  height: 8px;
  border-radius: 999px;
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

.band-svg {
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

.axis-title {
  fill: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.band-line {
  stroke: var(--accent);
  stroke-width: 2.3;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.band-value {
  fill: var(--text-primary);
  font-size: 10.5px;
  font-weight: 700;
}

.band-date {
  fill: var(--text-muted);
  font-size: 10px;
}
</style>
