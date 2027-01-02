/** 写作、素材导入、文件解析、本地纠错 IPC 封装（docs/06_ai.md §2.3）。 */

import { call } from './client'
import type { DiffResult } from '@/types/core'
import type {
  GuidedLetter,
  GuidedLetterType,
  LocalGecResult,
  WritingMaterial,
  WritingMode,
} from '@/types/writing'

/** 离线毫秒级拼写/语法预检（harper-core）。suggestions 可含空字符串（表示删除）。 */
export function checkLocalGec(text: string): Promise<LocalGecResult> {
  return call<LocalGecResult>('check_local_gec', { text })
}

/** 从 JSON/CSV 文件导入单句写作素材，返回导入条数。 */
export function importWritingMaterials(filePath: string): Promise<number> {
  return call<number>('import_writing_materials', { filePath })
}

/** 按模式（可选）与题材（可选）拉取单句练习素材。 */
export function listWritingMaterials(
  mode?: WritingMode | null,
  topic?: string | null,
): Promise<WritingMaterial[]> {
  const args: Record<string, unknown> = {}
  if (mode) args.mode = mode
  if (topic) args.topic = topic
  return call<WritingMaterial[]>('list_writing_materials', args)
}

/** 提取 .txt / .md / .docx 纯文本。 */
export function parseEssayFile(filePath: string): Promise<string> {
  return call<string>('parse_essay_file', { filePath })
}

/** 删除单句写作素材（AI 生成或导入的自定义素材；内置素材也可删除）。 */
export function deleteWritingMaterial(id: string): Promise<boolean> {
  return call<boolean>('delete_writing_material', { id })
}

/**
 * AI 引导小作文（书信类）：用户题目 → 5–7 句中文内容 + 句型/关键词提示 + 参考句。
 * 需要默认 LLM 配置；不写数据库（草稿保存在前端 localStorage）。
 */
export function generateGuidedLetter(
  topic: string,
  letterType: GuidedLetterType = 'invitation',
): Promise<GuidedLetter> {
  return call<GuidedLetter>('generate_guided_letter', { topic, letterType })
}

// ---------------------------------------------------------------------------
// 100 组句式练习题库
// ---------------------------------------------------------------------------

export interface SentencePatternItem {
  id: number
  syncId: string
  sourceName: string
  category: string
  subCategory: string
  seqNo: number
  patternEn: string
  patternZh: string
  exampleEn: string
  promptZh: string
  answerEn: string
  practiceCnt: number
  lastInput: string | null
  lastPracticedAt: number | null
}

export interface PatternFilter {
  category?: string | null
  subCategory?: string | null
  status?: 'all' | 'unpracticed' | 'practiced' | null
  query?: string | null
}

export interface CategoryCount {
  category: string
  count: number
}

export interface PatternListResponse {
  items: SentencePatternItem[]
  totalCount: number
  categoryCounts: CategoryCount[]
  subCategories: string[]
}

export interface PatternImportWarning {
  line: number
  message: string
}

export interface PatternImportReport {
  sourceName: string
  importedCount: number
  updatedCount: number
  warnings: PatternImportWarning[]
}

export interface PracticeSubmitResult {
  id: number
  practiceCnt: number
  diff: DiffResult
  gec: LocalGecResult | null
  answerEn: string
}

export function importSentencePatterns(path: string): Promise<PatternImportReport> {
  return call<PatternImportReport>('import_sentence_patterns', { path })
}

export function importBuiltinSentencePatterns(): Promise<PatternImportReport> {
  return call<PatternImportReport>('import_builtin_sentence_patterns')
}

export function listSentencePatterns(filter?: PatternFilter): Promise<PatternListResponse> {
  return call<PatternListResponse>('list_sentence_patterns', { filter: filter ?? null })
}

export function submitSentencePractice(
  id: number,
  userInput: string,
): Promise<PracticeSubmitResult> {
  return call<PracticeSubmitResult>('submit_sentence_practice', { id, userInput })
}
