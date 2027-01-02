/** 同义替换库（阅读 <-> FSRS <-> 写作）IPC 封装。 */

import { call } from './client'

export interface ParaphrasePair {
  id: string
  sourceExpr: string
  targetExpr: string
  passageId?: string | null
  note: string
  createdAt: number
  updatedAt: number
}

export interface SaveParaphraseInput {
  id?: string
  sourceExpr: string
  targetExpr: string
  passageId?: string | null
  note?: string
  enqueueFsrs?: boolean
}

export interface SaveParaphraseResult {
  pair: ParaphrasePair
  fsrsCardId?: string | null
}

export function saveParaphrasePair(input: SaveParaphraseInput): Promise<SaveParaphraseResult> {
  return call<SaveParaphraseResult>('save_paraphrase_pair_cmd', { input })
}

export function listParaphrasePairs(
  query?: string | null,
  passageId?: string | null,
  limit = 100,
): Promise<ParaphrasePair[]> {
  return call<ParaphrasePair[]>('list_paraphrase_pairs_cmd', {
    query: query ?? null,
    passageId: passageId ?? null,
    limit,
  })
}

export function deleteParaphrasePair(id: string): Promise<boolean> {
  return call<boolean>('delete_paraphrase_pair_cmd', { id })
}
