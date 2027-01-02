/**
 * 复习页轻量文本工具：答案归一化、挖空原句、错误类型中文映射。
 * 注意：这里不做词级 Diff（Diff 只由后端返回并由 DiffViewer 按 status 渲染）。
 */

import type { DiffToken } from '@/types/core'

const CURLY_APOSTROPHES = /[\u2018\u2019\u201B\u02BC\u0060\u00B4]/g
const EDGE_PUNCTUATION = /^[\s.,!?;:"'()[\]{}<>…—–\-_/\\|]+|[\s.,!?;:"'()[\]{}<>…—–\-_/\\|]+$/g

/** 仅用于复习页“拼写是否正确”的轻量比较，不参与听写 Diff。 */
export function normalizeAnswer(value: string): string {
  return (value ?? '')
    .replace(CURLY_APOSTROPHES, "'")
    .replace(/[\u201C\u201D]/g, '"')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase()
    .replace(EDGE_PUNCTUATION, '')
    .trim()
}

export function isAnswerCorrect(input: string, answer: string): boolean {
  const normalized = normalizeAnswer(input)
  return normalized.length > 0 && normalized === normalizeAnswer(answer)
}

export interface ClozeSentence {
  before: string
  match: string
  after: string
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/**
 * 将原句中的目标词切出来（大小写不敏感、按整词匹配、保留原句大小写与标点）。
 * 找不到目标词时返回 null，由调用方隐藏该行。
 */
export function splitClozeSentence(sentence: string, word: string): ClozeSentence | null {
  const source = sentence ?? ''
  const target = (word ?? '').trim()
  if (!source || !target) return null
  const pattern = escapeRegExp(target).replace(/\s+/g, '\\s+')
  const matcher = new RegExp(`(^|[^A-Za-z0-9])(${pattern})(?=$|[^A-Za-z0-9])`, 'i')
  const found = matcher.exec(source)
  if (!found) return null
  const prefix = found[1] ?? ''
  const match = found[2] ?? ''
  if (!match) return null
  const start = found.index + prefix.length
  return {
    before: source.slice(0, start),
    match,
    after: source.slice(start + match.length),
  }
}

const ERROR_TYPE_LABELS: Record<string, string> = {
  spelling_error: '拼写错误',
  grammar_form_error: '语法形式',
  missing: '漏词',
  extra: '多写',
}

export function errorTypeLabel(errorType?: string | null): string | null {
  if (!errorType) return null
  return ERROR_TYPE_LABELS[errorType] ?? null
}

/** 非正确 token 的展示词：多写取 actual，其余取 expected。 */
export function tokenDisplayWord(token: DiffToken): string {
  return (token.status === 'extra' ? token.actual : token.expected).trim()
}
