/**
 * 唯一 IPC 调用入口：整个 src/ 中只有 src/api/** 允许 import invoke / @tauri-apps。
 * 统一把后端 `CODE: 中文说明` 错误清洗为 AppError，并为开发者模式记录轻量 IPC 轨迹。
 */

import { invoke } from '@tauri-apps/api/core'
import { toAppError, type AppError } from '@/utils/errors'

const TRACE_COMMAND = 'record_ipc_trace'
const MAX_TRACE_VALUE_LENGTH = 160
const MAX_TRACE_ARGS_LENGTH = 300
const MAX_TRACE_DEPTH = 3
const MAX_TRACE_ARRAY_LENGTH = 20
const MAX_TRACE_OBJECT_KEYS = 24

/** 明显敏感的参数键：不入轨迹（含嵌套对象）。passageId 等业务键不受影响。 */
const SENSITIVE_KEY_PATTERN =
  /(password|passwd|pwd|secret|token|api[_-]?key|app[_-]?key|authorization|credential|cookie|private[_-]?key)/i

function truncateText(text: string, maxLength: number): string {
  if (maxLength <= 0) return ''
  return text.length > maxLength ? `${text.slice(0, maxLength - 1)}…` : text
}

/** 递归剔除敏感键并截断长字符串，避免把凭据/超长文本送进轨迹缓冲区。 */
function redactTraceValue(value: unknown, depth: number): unknown {
  if (value === null || typeof value !== 'object') {
    return typeof value === 'string' ? truncateText(value, MAX_TRACE_VALUE_LENGTH) : value
  }
  if (depth >= MAX_TRACE_DEPTH) return '[truncated]'
  if (Array.isArray(value)) {
    return value.slice(0, MAX_TRACE_ARRAY_LENGTH).map((item) => redactTraceValue(item, depth + 1))
  }
  const result: Record<string, unknown> = {}
  const entries = Object.entries(value as Record<string, unknown>).slice(0, MAX_TRACE_OBJECT_KEYS)
  for (const [key, item] of entries) {
    if (SENSITIVE_KEY_PATTERN.test(key)) continue
    result[key] = redactTraceValue(item, depth + 1)
  }
  return result
}

function stringifyTraceValue(value: unknown): string {
  if (typeof value === 'string') return value
  if (value === null || value === undefined) return ''
  if (typeof value === 'number' || typeof value === 'boolean' || typeof value === 'bigint') {
    return String(value)
  }
  try {
    return JSON.stringify(value) ?? ''
  } catch {
    return '[unserializable]'
  }
}

/**
 * 生成 ≤300 字符的脱敏入参摘要：`key=value` 以空格连接。
 * 敏感键直接跳过；每个值最多 160 字符，嵌套对象同样会剔除敏感键。
 */
export function sanitizeTraceArgs(args?: Record<string, unknown>): string {
  if (!args) return ''
  const parts: string[] = []
  for (const [key, value] of Object.entries(args)) {
    if (value === undefined) continue
    if (SENSITIVE_KEY_PATTERN.test(key)) continue
    const safeValue = redactTraceValue(value, 0)
    const text = truncateText(stringifyTraceValue(safeValue), MAX_TRACE_VALUE_LENGTH)
    parts.push(`${key}=${text}`)
  }
  return truncateText(parts.join(' '), MAX_TRACE_ARGS_LENGTH)
}

function nowMs(): number {
  return typeof performance !== 'undefined' && typeof performance.now === 'function'
    ? performance.now()
    : Date.now()
}

interface TracePayload {
  command: string
  elapsedMs: number
  ok: boolean
  errorCode?: string
  errorMessage?: string
  sanitizedArgs?: string
}

/**
 * 上报一条 IPC 轨迹：直接使用原始 invoke，绝不递归走 call()；
 * 不记录 record_ipc_trace 自身；任何上报失败都静默吞掉，不影响主调用。
 */
function reportIpcTrace(
  command: string,
  startedAt: number,
  ok: boolean,
  args: Record<string, unknown> | undefined,
  appError?: AppError,
): void {
  if (command === TRACE_COMMAND) return
  try {
    const payload: TracePayload = {
      command,
      elapsedMs: Math.max(0, Math.round(nowMs() - startedAt)),
      ok,
    }
    if (appError) {
      const code = appError.code
      const message = appError.message
      if (code) payload.errorCode = code
      if (message) payload.errorMessage = message
    }
    const sanitizedArgs = sanitizeTraceArgs(args)
    if (sanitizedArgs) payload.sanitizedArgs = sanitizedArgs
    const pending = invoke<void>(TRACE_COMMAND, { ...payload })
    if (pending && typeof pending.catch === 'function') pending.catch(() => {})
  } catch {
    /* 轨迹上报失败必须静默忽略 */
  }
}

export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const startedAt = nowMs()
  try {
    const result = args === undefined ? await invoke<T>(command) : await invoke<T>(command, args)
    reportIpcTrace(command, startedAt, true, args)
    return result
  } catch (error) {
    const appError = toAppError(error)
    reportIpcTrace(command, startedAt, false, args, appError)
    throw appError
  }
}
