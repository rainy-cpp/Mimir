/** 长难句「句式分析」IPC 封装。 */

import { call } from './client'

export type ChunkRole =
  'subject' | 'predicate' | 'object' | 'attributive' | 'adverbial' | 'connector'

export interface SentenceChunk {
  text: string
  role: ChunkRole
  note: string
  foldable: boolean
}

export interface AnalyzedSentenceDTO {
  id: number
  syncId: string
  sentenceHash: string
  sentenceEn: string
  sourceLabel: string
  sourceMaterialId: number | null
  /** `local_ud` | `ai_cache` | `local_rule` */
  engineKind: 'local_ud' | 'ai_cache' | 'local_rule' | string
  chunks: SentenceChunk[]
  translationZh: string
  noteZh: string
  createdAt: number
  updatedAt: number
}

export interface AddAnalyzeSentencePayload {
  sentenceEn: string
  sourceLabel?: string | null
  sourceMaterialId?: number | null
}

export interface ListAnalyzedQuery {
  sourceLabel?: string | null
  query?: string | null
  limit?: number | null
}

export interface SyntaxEngineStatus {
  localModelInstalled: boolean
  aiConfigured: boolean
}

export const CHUNK_ROLE_META: Array<{
  role: ChunkRole
  label: string
  foldable: boolean
}> = [
  { role: 'subject', label: '主语', foldable: false },
  { role: 'predicate', label: '谓语', foldable: false },
  { role: 'object', label: '宾语', foldable: false },
  { role: 'attributive', label: '定语', foldable: true },
  { role: 'adverbial', label: '状语', foldable: true },
  { role: 'connector', label: '连接', foldable: false },
]

export function chunkRoleLabel(role: ChunkRole): string {
  switch (role) {
    case 'subject':
      return '主语'
    case 'predicate':
      return '谓语'
    case 'object':
      return '宾语'
    case 'attributive':
      return '定语'
    case 'adverbial':
      return '状语'
    case 'connector':
      return '连接'
  }
}

export function addAndAnalyzeSentence(
  payload: AddAnalyzeSentencePayload,
): Promise<AnalyzedSentenceDTO> {
  return call<AnalyzedSentenceDTO>('add_and_analyze_sentence', { payload })
}

export function listAnalyzedSentences(query?: ListAnalyzedQuery): Promise<AnalyzedSentenceDTO[]> {
  return call<AnalyzedSentenceDTO[]>('list_analyzed_sentences', { query: query ?? null })
}

export function reanalyzeSentence(
  id: number,
  preferEngine?: 'auto' | 'local' | 'ai' | null,
): Promise<AnalyzedSentenceDTO> {
  return call<AnalyzedSentenceDTO>('reanalyze_sentence', {
    id,
    preferEngine: preferEngine ?? null,
  })
}

export function deleteAnalyzedSentence(id: number): Promise<boolean> {
  return call<boolean>('delete_analyzed_sentence', { id })
}

export function getSyntaxEngineStatus(): Promise<SyntaxEngineStatus> {
  return call<SyntaxEngineStatus>('get_syntax_engine_status')
}
