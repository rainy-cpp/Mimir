/** 词典查询（有道三级降级 + 本地缓存 + ECDICT 离线兜底）IPC 封装。 */

import { call } from './client'
import type { WordEntry, YoudaoConfig } from '@/types/core'

export function lookupWord(word: string): Promise<WordEntry> {
  return call<WordEntry>('lookup_word', { word })
}

export function getYoudaoConfig(): Promise<YoudaoConfig> {
  return call<YoudaoConfig>('get_youdao_config')
}

export function saveYoudaoConfig(config: YoudaoConfig): Promise<YoudaoConfig> {
  return call<YoudaoConfig>('save_youdao_config', { config })
}
