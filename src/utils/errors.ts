/**
 * 错误清洗：后端所有 command 返回 `CODE: 中文可读说明`。
 * 界面只展示中文说明，不依赖具体 code 分支（DICT_NOT_FOUND 除外）。
 */

const CODE_PATTERN = /^([A-Z][A-Z0-9_]*):\s*([\s\S]*)$/

export interface ErrorParts {
  code: string
  message: string
}

function splitErrorCode(raw: string): ErrorParts {
  const text = (raw ?? '').trim()
  const match = CODE_PATTERN.exec(text)
  if (!match) return { code: '', message: text }
  return { code: match[1] ?? '', message: (match[2] ?? '').trim() }
}

function stripErrorCode(raw: string): string {
  return splitErrorCode(raw).message
}

function extractRawError(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof AppError) return error.raw
  if (error instanceof Error) {
    const raw = (error as Error & { raw?: unknown }).raw
    return typeof raw === 'string' ? raw : error.message
  }
  if (error && typeof error === 'object') {
    const record = error as { raw?: unknown; message?: unknown }
    if (typeof record.raw === 'string') return record.raw
    if (typeof record.message === 'string') return record.message
  }
  if (error == null) return ''
  return String(error)
}

export function errorMessage(error: unknown, fallback = '操作失败，请稍后重试'): string {
  const message = stripErrorCode(extractRawError(error))
  return message || fallback
}

export function errorCode(error: unknown): string {
  if (error instanceof AppError) return error.code
  return splitErrorCode(extractRawError(error)).code
}

export function isDictNotFound(error: unknown): boolean {
  if (errorCode(error) === 'DICT_NOT_FOUND') return true
  return extractRawError(error).includes('DICT_NOT_FOUND')
}

/** 统一的前端 API 错误；保存原始串以便调试，message 已清洗为中文可读文案。 */
export class AppError extends Error {
  readonly code: string
  readonly raw: string

  constructor(raw: unknown) {
    const text = extractRawError(raw)
    const { code, message } = splitErrorCode(text)
    super(message || '操作失败，请稍后重试')
    this.name = 'AppError'
    this.code = code
    this.raw = text
  }
}

export function toAppError(error: unknown): AppError {
  if (error instanceof AppError) return error
  return new AppError(error)
}
