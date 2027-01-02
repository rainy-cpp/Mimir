/** 展示层格式化工具：时间、准确率、日期与文件名。纯函数，便于单测。 */

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value))
}

export function pad2(value: number): string {
  return String(Math.max(0, Math.floor(value))).padStart(2, '0')
}

/** 毫秒 → `mm:ss`（超过 1 小时为 `h:mm:ss`）。 */
export function formatTime(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor((Number.isFinite(ms) ? ms : 0) / 1000))
  const hours = Math.floor(totalSeconds / 3600)
  const minutes = Math.floor((totalSeconds % 3600) / 60)
  const seconds = totalSeconds % 60
  return hours > 0
    ? `${hours}:${pad2(minutes)}:${pad2(seconds)}`
    : `${pad2(minutes)}:${pad2(seconds)}`
}

/** 准确率去掉多余小数：整数原样显示，否则保留 1 位。 */
export function formatAccuracy(accuracy: number): string {
  const safe = clamp(Number.isFinite(accuracy) ? accuracy : 0, 0, 100)
  const rounded = Math.round(safe * 10) / 10
  return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1)
}

/**
 * 下一次复习间隔的人类可读形式：
 * 5 分钟 / 2 小时 / 3 天；不足 1 分钟显示「不到 1 分钟」。
 */
function formatInterval(deltaMs: number): string {
  const ms = Math.max(0, Number.isFinite(deltaMs) ? deltaMs : 0)
  if (ms < 60_000) return '不到 1 分钟'
  if (ms < 3_600_000) return `${Math.max(1, Math.round(ms / 60_000))} 分钟`
  if (ms < 86_400_000) return `${Math.max(1, Math.round(ms / 3_600_000))} 小时`
  return `${Math.max(1, Math.round(ms / 86_400_000))} 天`
}

const WEEKDAYS = ['周日', '周一', '周二', '周三', '周四', '周五', '周六']

/** 例：`12 月 26 日 · 周五` */
export function formatDateLabel(timestamp: number | Date, now: Date = new Date()): string {
  const date = timestamp instanceof Date ? timestamp : new Date(timestamp)
  if (Number.isNaN(date.getTime())) return ''
  const prefix = date.getFullYear() === now.getFullYear() ? '' : `${date.getFullYear()} 年 `
  return `${prefix}${date.getMonth() + 1} 月 ${date.getDate()} 日 · ${WEEKDAYS[date.getDay()]}`
}

/** 例：`12 月 26 日 18:59`（跨年时带年份） */
export function formatDateTime(
  timestamp: number | null | undefined,
  now: Date = new Date(),
): string {
  if (timestamp == null || !Number.isFinite(timestamp)) return ''
  const date = new Date(timestamp)
  if (Number.isNaN(date.getTime())) return ''
  const year = date.getFullYear() === now.getFullYear() ? '' : `${date.getFullYear()} 年 `
  return `${year}${date.getMonth() + 1} 月 ${date.getDate()} 日 ${pad2(date.getHours())}:${pad2(date.getMinutes())}`
}

/** 相对时间：刚刚 / N 分钟前 / N 小时前 / 昨天 / N 天前 / 日期。 */
export function formatRelativeTime(
  timestamp: number | null | undefined,
  now: number = Date.now(),
): string {
  if (timestamp == null || !Number.isFinite(timestamp)) return ''
  const diff = Math.max(0, now - timestamp)
  if (diff < 60_000) return '刚刚'
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分钟前`
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)} 小时前`
  if (diff < 172_800_000) return '昨天'
  if (diff < 7 * 86_400_000) return `${Math.floor(diff / 86_400_000)} 天前`
  return formatDateTime(timestamp, new Date(now))
}

/** 从音频路径提取默认材料标题（文件名去扩展名）。 */
export function titleFromAudioPath(path: string): string {
  const base = (path ?? '').split(/[\\/]/).pop() ?? ''
  const name = base.replace(/\.[^.]+$/, '').trim()
  return name || '未命名材料'
}

export function baseName(path: string): string {
  return (path ?? '').split(/[\\/]/).pop() ?? ''
}

/** 评分后 Toaster 文案。 */
export function formatNextReviewToast(nextDueAt: number, now: number = Date.now()): string {
  const interval = formatInterval(nextDueAt - now)
  if (interval === '不到 1 分钟') return '已加入复习，稍后再见'
  return `已安排 ${interval}后再见`
}
