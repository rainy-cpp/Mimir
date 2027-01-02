/** 右侧草稿纸（Scratchpad）IPC 封装：Markdown 笔记按 scope 列出、保存与删除。 */

import { call } from './client'

/** 与后端 `ScratchpadNote`（serde camelCase）一致。 */
export interface ScratchpadNote {
  id: string
  title: string
  contentMd: string
  scopeType: string
  scopeRefId: string | null
  updatedAt: number
}

/** 与后端 `SaveScratchpadInput`（serde camelCase）一致。 */
export interface SaveScratchpadInput {
  id?: string | null
  title: string
  contentMd: string
  scopeType?: string | null
  scopeRefId?: string | null
}

/** 新增或更新草稿；不传 id 时由后端生成 `sp_*` 并返回完整记录。 */
export function saveScratchpadNote(input: SaveScratchpadInput): Promise<ScratchpadNote> {
  return call<ScratchpadNote>('save_scratchpad_note_cmd', { input })
}

/** 列出草稿；scopeType/scopeRefId 留空表示不按该维度过滤（后端参数：scope_type / scope_ref_id）。 */
export function listScratchpadNotes(
  scopeType?: string,
  scopeRefId?: string,
): Promise<ScratchpadNote[]> {
  const args: Record<string, unknown> = {}
  if (scopeType) args.scopeType = scopeType
  if (scopeRefId) args.scopeRefId = scopeRefId
  return call<ScratchpadNote[]>('list_scratchpad_notes_cmd', args)
}

export function deleteScratchpadNote(id: string): Promise<boolean> {
  return call<boolean>('delete_scratchpad_note_cmd', { id })
}
