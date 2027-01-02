/** 学情诊断展示用的纯函数格式化工具（不涉及 IPC 与状态）。 */

import type {
  LearningDiagnostics,
  MockBandPoint,
  QuestionTypeWeakness,
  SpeedAccuracyPoint,
  StubbornWordStat,
} from '@/types/analytics'

export function clampNumber(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min
  return Math.min(max, Math.max(min, value))
}

/** 最多保留 digits 位小数并去掉无意义的尾随 0；非数字返回 “—”。 */
export function formatNumber(value: number, digits = 1): string {
  if (!Number.isFinite(value)) return '—'
  const factor = 10 ** digits
  const rounded = Math.round(value * factor) / factor
  return String(rounded)
}

export function formatPercent(value: number, digits = 1): string {
  if (!Number.isFinite(value)) return '—'
  return `${formatNumber(value, digits)}%`
}

export function formatSeconds(value: number): string {
  if (!Number.isFinite(value)) return '—'
  return `${formatNumber(value, 1)} 秒`
}

/** 雅思 Band 分保留 1 位小数（如 6.5）；非数字返回 “—”。 */
export function formatBand(value: number): string {
  if (!Number.isFinite(value)) return '—'
  return value.toFixed(1)
}

function pad2(value: number): string {
  return String(value).padStart(2, '0')
}

function validTimestamp(ms: number): Date | null {
  if (!Number.isFinite(ms) || ms <= 0) return null
  const date = new Date(ms)
  return Number.isNaN(date.getTime()) ? null : date
}

export function formatShortDate(ms: number): string {
  const date = validTimestamp(ms)
  if (!date) return '—'
  return `${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`
}

export function formatDateTime(ms: number): string {
  const date = validTimestamp(ms)
  if (!date) return '—'
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())} ${pad2(
    date.getHours(),
  )}:${pad2(date.getMinutes())}`
}

/**
 * 粗略估算 token 数，仅用于界面提示（后端按约 3200 字符上限输出 600–1000 token）。
 * 拉丁字符按 ~4 字符/token，CJK 等宽字符按 ~1.5 字符/token 估算。
 */
export function estimateTokens(text: string): number {
  if (!text) return 0
  let latin = 0
  let wide = 0
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0
    if (code > 0x2e80) wide += 1
    else latin += 1
  }
  return Math.max(1, Math.round(latin / 4 + wide / 1.5))
}

/** 把后端返回的 JSON 答案文本（`["A"]` / `"A"` / 纯文本）转为可读展示。 */
export function formatAnswerText(raw: string | null | undefined): string {
  const text = (raw ?? '').trim()
  if (!text) return '（未作答）'
  try {
    const parsed: unknown = JSON.parse(text)
    if (Array.isArray(parsed)) {
      const parts = parsed
        .map((value) => (typeof value === 'string' ? value : JSON.stringify(value)))
        .map((value) => (value ?? '').trim())
        .filter((value) => value !== '' && value !== 'null')
      return parts.length ? parts.join('、') : '（未作答）'
    }
    if (typeof parsed === 'string') return parsed.trim() || '（未作答）'
    if (parsed === null) return '（未作答）'
    if (typeof parsed === 'number' || typeof parsed === 'boolean') return String(parsed)
    return JSON.stringify(parsed)
  } catch {
    return text
  }
}

const MODULE_LABELS: Record<string, string> = {
  listening: '听力',
  reading: '阅读',
  writing: '写作',
  speaking: '口语',
  sentence: '句子',
  vocab: '词汇',
  mock: '模考',
  global: '全局',
  all: '全部',
}

/** 后端遥测里的模块标识（listening / reading / ...）→ 中文标签。 */
export function moduleLabel(module: string | null | undefined): string {
  const key = (module ?? '').trim().toLowerCase()
  if (!key) return '未标注'
  return MODULE_LABELS[key] ?? key
}

/** 象限散点标签（`reading:matching`）→ “阅读 · matching”。 */
export function pointLabel(point: Pick<SpeedAccuracyPoint, 'label' | 'module'>): string {
  const raw = (point.label ?? '').trim()
  const module = moduleLabel(point.module)
  if (!raw) return module
  const separator = raw.indexOf(':')
  if (separator > 0) {
    const rest = raw.slice(separator + 1).trim()
    return rest ? `${moduleLabel(raw.slice(0, separator))} · ${rest}` : module
  }
  return raw
}

function finiteNumber(value: unknown, fallback = 0): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback
}

function asArray<T>(value: T[] | null | undefined): T[] {
  return Array.isArray(value) ? value : []
}

/** 兜底后端缺字段 / null 的情况，保证四张图始终拿到合法数组。 */
export function normalizeDiagnostics(value: LearningDiagnostics | null | undefined): {
  weaknessRadar: QuestionTypeWeakness[]
  speedAccuracyQuadrant: SpeedAccuracyPoint[]
  stubbornWords: StubbornWordStat[]
  strictMockTrend: MockBandPoint[]
} {
  return {
    weaknessRadar: asArray(value?.weaknessRadar).map((item) => ({
      questionType: item?.questionType ?? '',
      total: finiteNumber(item?.total),
      wrong: finiteNumber(item?.wrong),
      accuracyPercent: finiteNumber(item?.accuracyPercent),
      avgElapsedSec: finiteNumber(item?.avgElapsedSec),
    })),
    speedAccuracyQuadrant: asArray(value?.speedAccuracyQuadrant).map((item) => ({
      label: item?.label ?? '',
      module: item?.module ?? '',
      avgElapsedSec: finiteNumber(item?.avgElapsedSec),
      accuracyPercent: finiteNumber(item?.accuracyPercent),
      sampleCount: finiteNumber(item?.sampleCount),
    })),
    stubbornWords: asArray(value?.stubbornWords).map((item) => ({
      word: item?.word ?? '',
      lookupCount: finiteNumber(item?.lookupCount),
      lastSeenMs: finiteNumber(item?.lastSeenMs),
    })),
    strictMockTrend: asArray(value?.strictMockTrend).map((item) => ({
      sessionId: item?.sessionId ?? '',
      title: item?.title ?? '',
      startedAtMs: finiteNumber(item?.startedAtMs),
      estimatedBand: finiteNumber(item?.estimatedBand),
    })),
  }
}
