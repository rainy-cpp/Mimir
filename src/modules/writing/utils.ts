/** 写作模块内部工具：GEC 应用/错误映射、FSRS 截断、AI 配置错误识别、文件标题。 */

import { errorCode, errorMessage } from '@/utils/errors'
import type { GecIssue, GecIssueType } from '@/types/writing'

export const GEC_ISSUE_TYPE_LABELS: Record<GecIssueType, string> = {
  spelling: '拼写',
  grammar: '语法',
  style: '表达',
  punctuation: '标点',
}

export type WritingMistakeErrorType = 'spelling_error' | 'grammar_form_error' | 'writing_weakness'

/** 本地 GEC 的错误类型 → FSRS 卡片 errorType（仅拼写归 spelling_error，其余 grammar_form_error）。 */
export function mapGecToMistake(errorType: GecIssueType): WritingMistakeErrorType {
  return errorType === 'spelling' ? 'spelling_error' : 'grammar_form_error'
}

/** 按 UTF-16 索引应用一条 GEC 建议（空字符串表示删除）；非法/越界区间按原文安全返回。 */
export function applyGecSuggestion(text: string, issue: GecIssue, suggestion: string): string {
  const source = text ?? ''
  const length = source.length
  const start = Math.max(0, Math.min(length, Math.trunc(issue.startChar)))
  const end = Math.max(start, Math.min(length, Math.trunc(issue.endChar)))
  return `${source.slice(0, start)}${suggestion}${source.slice(end)}`
}

/** FSRS 卡片/写法校验上限 100：折叠空白并截断，避免长句式/弱点触发后端校验错误。 */
export function truncateForFsrs(text: string, max = 100): string {
  const clean = (text ?? '').replace(/\s+/g, ' ').trim()
  if (!clean) return ''
  return clean.length <= max ? clean : clean.slice(0, max).trimEnd()
}

/** 按空白分词（英文作文词数）；空文本为 0。 */
export function countWords(text: string): number {
  const clean = (text ?? '').trim()
  if (!clean) return 0
  return clean.split(/\s+/).filter(Boolean).length
}

export function formatBand(score: number): string {
  return Number.isFinite(score) ? Number(score).toFixed(1) : '—'
}

/**
 * 判断错误是否属于「AI 教练尚未配置」：兼容 AI_NOT_CONFIGURED / LLM_NOT_CONFIGURED 等 code
 * 以及后端/前端的常见中文提示；普通网络、超时、JSON 解析错误不会被误判。
 */
export function isAiNotConfigured(error: unknown): boolean {
  const code = errorCode(error).toUpperCase()
  if (code) {
    if (
      code.includes('NOT_CONFIGURED') ||
      code.includes('CONFIG_MISSING') ||
      code.includes('NO_LLM') ||
      code.includes('NO_PROFILE') ||
      code.includes('PROFILE_NOT_FOUND') ||
      code.includes('API_KEY_MISSING') ||
      code.includes('KEY_MISSING') ||
      code.includes('AI_DISABLED') ||
      code.includes('LLM_DISABLED')
    ) {
      return true
    }
  }
  const message = errorMessage(error)
  return (
    /(尚未|还未|还没有|未|没有)(配置|设置|可用).{0,10}(AI|LLM|教练|模型)/i.test(message) ||
    /(AI|LLM|教练|模型).{0,10}(尚未|还未|未|没有)(配置|设置|可用)/i.test(message) ||
    /(请先|需要|请).{0,8}(配置|设置).{0,8}(AI|LLM|教练|模型)/i.test(message) ||
    /(缺少|没有可用|无可用).{0,8}(AI|LLM|教练|模型|配置)/i.test(message) ||
    /not configured|no (llm|ai) (profile|config)/i.test(message)
  )
}

export function fileBaseName(filePath: string): string {
  const clean = (filePath ?? '').replace(/\\/g, '/')
  const name = clean.split('/').filter(Boolean).pop() ?? ''
  return name.trim()
}

export function titleFromFileName(filePath: string): string {
  const name = fileBaseName(filePath)
  const withoutExt = name.replace(/\.[^.]+$/, '').trim()
  return withoutExt || '未命名短文'
}
