/**
 * 耗时 vs 正确率象限图的纯布局计算（与视图解耦）：
 * 把后端 `SpeedAccuracyPoint[]` 映射为 viewBox 坐标、四象限、刻度与避让后的点标签。
 */
import type { SpeedAccuracyPoint } from '@/types/analytics'
import { clampNumber, moduleLabel, pointLabel } from './diagnosticsUtils'

// SVG 坐标系（viewBox 560 × 336），小屏时通过横向滚动保持标签可读。
export const QUADRANT_W = 560
export const QUADRANT_H = 336
export const QUADRANT_L = 54
export const QUADRANT_R = 20
export const QUADRANT_T = 20
export const QUADRANT_B = 54

const QUADRANT_ACCURACY_SPLIT = 60
const LABEL_HEIGHT = 13

export interface PlotPoint {
  key: string
  label: string
  fullLabel: string
  module: string
  x: number
  y: number
  count: number
  cx: number
  cy: number
  anchor: 'start' | 'end'
  dx: number
  dy: number
  color: string
}

export interface QuadrantRect {
  x: number
  y: number
  width: number
  height: number
  tone: 'good' | 'slow' | 'rush' | 'weak'
}

export interface QuadrantLabel {
  text: string
  x: number
  y: number
  anchor: 'start' | 'end'
}

export interface QuadrantChart {
  points: PlotPoint[]
  quadrants: QuadrantRect[]
  quadrantLabels: QuadrantLabel[]
  xTicks: { x: number; value: number }[]
  yTicks: { y: number; value: number }[]
  splitX: number
  splitY: number
  innerW: number
  innerH: number
}

interface LabelRect {
  left: number
  right: number
  top: number
  bottom: number
}

interface LabelCandidate {
  dx: number
  dy: number
  anchor: 'start' | 'end'
}

// 标签候选位置按优先级排列：右上 / 右下 / 左上 / 左下 / 更远的上方与下方。
const LABEL_CANDIDATES: LabelCandidate[] = [
  { dx: 8, dy: -10, anchor: 'start' },
  { dx: 8, dy: 15, anchor: 'start' },
  { dx: -8, dy: -10, anchor: 'end' },
  { dx: -8, dy: 15, anchor: 'end' },
  { dx: 8, dy: -23, anchor: 'start' },
  { dx: 8, dy: 28, anchor: 'start' },
  { dx: -8, dy: -23, anchor: 'end' },
  { dx: -8, dy: 28, anchor: 'end' },
]

const MODULE_COLORS: Record<string, string> = {
  listening: '#2563eb',
  reading: '#7c3aed',
  writing: '#0f766e',
  speaking: '#d97706',
}

function moduleColor(module: string): string {
  return MODULE_COLORS[(module ?? '').trim().toLowerCase()] ?? '#64748b'
}

function niceMax(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 10
  const target = value * 1.15
  const magnitude = 10 ** Math.floor(Math.log10(target))
  const normalized = target / magnitude
  const step = normalized <= 1 ? 1 : normalized <= 2 ? 2 : normalized <= 5 ? 5 : 10
  return step * magnitude
}

function estimateLabelWidth(text: string): number {
  let width = 2
  for (const char of text) {
    width += (char.codePointAt(0) ?? 0) > 0x2e80 ? 10.8 : 6.1
  }
  return width
}

function overlapArea(a: LabelRect, b: LabelRect): number {
  const width = Math.min(a.right, b.right) - Math.max(a.left, b.left)
  const height = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top)
  return width > 0 && height > 0 ? width * height : 0
}

export function buildQuadrantChart(points: SpeedAccuracyPoint[]): QuadrantChart {
  const W = QUADRANT_W
  const H = QUADRANT_H
  const L = QUADRANT_L
  const R = QUADRANT_R
  const T = QUADRANT_T
  const B = QUADRANT_B
  const innerW = W - L - R
  const innerH = H - T - B
  const right = L + innerW
  const bottom = T + innerH

  const valid = (Array.isArray(points) ? points : [])
    .map((point) => ({
      label: pointLabel(point),
      module: point.module ?? '',
      x: Number.isFinite(point.avgElapsedSec) ? Math.max(0, point.avgElapsedSec) : Number.NaN,
      y: Number.isFinite(point.accuracyPercent)
        ? clampNumber(point.accuracyPercent, 0, 100)
        : Number.NaN,
      count: Number.isFinite(point.sampleCount) ? Math.max(0, point.sampleCount) : 0,
    }))
    .filter((point) => Number.isFinite(point.x) && Number.isFinite(point.y))

  const maxXValue = valid.reduce((max, point) => Math.max(max, point.x), 0)
  const xMax = niceMax(maxXValue)
  const meanX = valid.length
    ? valid.reduce((sum, point) => sum + point.x, 0) / valid.length
    : xMax / 2
  const xSplitValue = clampNumber(meanX, xMax * 0.2, xMax * 0.8)
  const ySplitValue = QUADRANT_ACCURACY_SPLIT

  const sx = (value: number): number => L + (value / xMax) * innerW
  const sy = (value: number): number => T + (1 - value / 100) * innerH

  // 贪心避让标签：以数据点为障碍、已放置标签为约束，为每个点选择重叠面积最小的候选位置，
  // 避免作答分布接近时标签互相遮挡（完整信息仍保留在 <title> 悬停提示中）。
  const seeds = valid.map((point, index) => ({ point, index }))
  const obstacleRects: LabelRect[] = valid.map((point) => {
    const cx = sx(point.x)
    const cy = sy(point.y)
    return { left: cx - 6, right: cx + 6, top: cy - 6, bottom: cy + 6 }
  })
  const placed: LabelRect[] = []
  const labelLayout = new Map<
    number,
    { text: string; anchor: 'start' | 'end'; dx: number; dy: number }
  >()
  const placementOrder = [...seeds].sort((a, b) => a.point.y - b.point.y || a.point.x - b.point.x)
  for (const seed of placementOrder) {
    const cx = sx(seed.point.x)
    const cy = sy(seed.point.y)
    const text =
      seed.point.label.length > 18 ? `${seed.point.label.slice(0, 17)}…` : seed.point.label
    const width = estimateLabelWidth(text)
    let best: { candidate: LabelCandidate; rect: LabelRect } | null = null
    let bestArea = Number.POSITIVE_INFINITY
    let fallback: { candidate: LabelCandidate; rect: LabelRect } | null = null
    for (const candidate of LABEL_CANDIDATES) {
      const left = candidate.anchor === 'start' ? cx + candidate.dx : cx + candidate.dx - width
      const rect: LabelRect = {
        left,
        right: left + width,
        top: cy + candidate.dy - 10,
        bottom: cy + candidate.dy - 10 + LABEL_HEIGHT,
      }
      if (rect.left < 2 || rect.right > W - 2 || rect.top < 2 || rect.bottom > bottom - 2) {
        continue
      }
      if (!fallback) fallback = { candidate, rect }
      const area = [...obstacleRects, ...placed].reduce(
        (sum, other) => sum + overlapArea(rect, other),
        0,
      )
      if (area === 0) {
        best = { candidate, rect }
        break
      }
      if (area < bestArea) {
        bestArea = area
        best = { candidate, rect }
      }
    }
    const chosen = best ??
      fallback ?? {
        candidate: LABEL_CANDIDATES[0],
        rect: {
          left: cx + 8,
          right: cx + 8 + width,
          top: cy - 20,
          bottom: cy - 20 + LABEL_HEIGHT,
        },
      }
    placed.push(chosen.rect)
    labelLayout.set(seed.index, {
      text,
      anchor: chosen.candidate.anchor,
      dx: chosen.candidate.dx,
      dy: chosen.candidate.dy,
    })
  }

  const plotPoints: PlotPoint[] = [...seeds]
    .sort((a, b) => a.point.x - b.point.x || a.point.y - b.point.y)
    .map(({ point, index }) => {
      const cx = sx(point.x)
      const cy = sy(point.y)
      const layout = labelLayout.get(index) ?? {
        text: point.label,
        anchor: 'start' as const,
        dx: 8,
        dy: -10,
      }
      return {
        key: `${point.label}-${index}`,
        label: layout.text,
        fullLabel: point.label,
        module: point.module,
        x: point.x,
        y: point.y,
        count: point.count,
        cx,
        cy,
        anchor: layout.anchor,
        dx: layout.dx,
        dy: layout.dy,
        color: moduleColor(point.module),
      }
    })

  const splitX = sx(xSplitValue)
  const splitY = sy(ySplitValue)

  return {
    points: plotPoints,
    quadrants: [
      {
        x: L,
        y: T,
        width: Math.max(0, splitX - L),
        height: Math.max(0, splitY - T),
        tone: 'good',
      },
      {
        x: splitX,
        y: T,
        width: Math.max(0, right - splitX),
        height: Math.max(0, splitY - T),
        tone: 'slow',
      },
      {
        x: L,
        y: splitY,
        width: Math.max(0, splitX - L),
        height: Math.max(0, bottom - splitY),
        tone: 'rush',
      },
      {
        x: splitX,
        y: splitY,
        width: Math.max(0, right - splitX),
        height: Math.max(0, bottom - splitY),
        tone: 'weak',
      },
    ],
    quadrantLabels: [
      { text: '高效掌握', x: L + 9, y: T + 17, anchor: 'start' },
      { text: '准确但偏慢', x: right - 9, y: T + 17, anchor: 'end' },
      { text: '仓促易错', x: L + 9, y: bottom - 9, anchor: 'start' },
      { text: '重点攻坚', x: right - 9, y: bottom - 9, anchor: 'end' },
    ],
    xTicks: [0, 1, 2, 3, 4].map((step) => ({
      x: sx((xMax * step) / 4),
      value: (xMax * step) / 4,
    })),
    yTicks: [0, 25, 50, 75, 100].map((value) => ({ y: sy(value), value })),
    splitX,
    splitY,
    innerW,
    innerH,
  }
}

/** 图例：按数据中出现的模块去重（保持首次出现顺序）。 */
export function quadrantLegend(
  points: PlotPoint[],
): { key: string; label: string; color: string }[] {
  const seen = new Map<string, { key: string; label: string; color: string }>()
  for (const point of points) {
    const key = (point.module || '').trim().toLowerCase() || 'other'
    if (!seen.has(key)) {
      seen.set(key, {
        key,
        label: moduleLabel(point.module),
        color: point.color,
      })
    }
  }
  return [...seen.values()]
}
