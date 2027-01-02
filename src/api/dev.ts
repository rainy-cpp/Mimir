/** 开发者模式（Dev）IPC 封装：只读诊断、脱敏诊断包导出、IPC 轨迹与任务取消。 */

import { call } from './client'

/** 与后端 `ErrorDiagnostic`（serde camelCase）一致。 */
export interface ErrorDiagnostic {
  code: string
  category: string
  command: string
  sourceLoc: string
  cause: string
  hint: string
}

/** 与后端 `DevTraceEntry`（serde camelCase）一致。 */
export interface DevTraceEntry {
  timestampMs: number
  command: string
  elapsedMs: number
  ok: boolean
  statusCode: string
  sanitizedArgs: string
  diagnostic?: ErrorDiagnostic | null
}

/** 与后端 `DevDiagnosticsReport`（serde camelCase）一致。 */
export interface DevDiagnosticsReport {
  appVersion: string
  os: string
  arch: string
  sqliteUserVersion: number
  walSizeBytes: number
  ttsCacheBytes: number
  booksCount: number
  materialsCount: number
  readingPassagesCount: number
  vocabWordsCount: number
  llmConfigured: boolean
  llmModelName: string | null
  asrEngineLoaded: boolean
  asrActiveKind: string | null
  asrInFlight: number
  harperGecLoaded: boolean
  activeTaskCount: number
  activeTaskIds: string[]
  recentTraces: DevTraceEntry[]
}

/** 一键只读体检：版本、OS、SQLite/WAL、资源统计、模型与任务状态。 */
export function runDevDiagnosticsCmd(): Promise<DevDiagnosticsReport> {
  return call<DevDiagnosticsReport>('run_dev_diagnostics_cmd')
}

/** 导出经后端 `sanitize_secret` 脱敏的 JSON 诊断包（"复制给 AI" 载荷）。 */
export function exportDevDiagnosticBundle(): Promise<string> {
  return call<string>('export_dev_diagnostic_bundle')
}

/** 读取后端 100 条环形缓冲区中的最近 IPC 轨迹（旧 → 新）。 */
export function getDevTraces(): Promise<DevTraceEntry[]> {
  return call<DevTraceEntry[]>('get_dev_traces')
}

/** 清空 IPC 轨迹缓冲区（纯内存操作，不影响业务数据）。 */
export function clearDevTraces(): Promise<void> {
  return call<void>('clear_dev_traces')
}

/** 统一取消任意已注册的长任务；不存在/已完成时后端返回 false。 */
export function cancelTask(taskId: string): Promise<boolean> {
  return call<boolean>('cancel_task', { taskId })
}

/** 在系统文件管理器中打开本地应用数据目录。 */
export function openDataDir(): Promise<string> {
  return call<string>('open_data_dir_cmd')
}

/** 在系统文件管理器中打开本地日志目录。 */
export function openLogsDir(): Promise<string> {
  return call<string>('open_logs_dir_cmd')
}
