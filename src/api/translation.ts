/** 统一翻译与划句翻译配置 IPC（缓存 → 本地 OPUS-MT → Copilot API）。 */

import { call } from './client'

export type TranslationDirection = 'en_to_zh' | 'zh_to_en'
export type TranslationMode = 'auto' | 'local' | 'ai'

export interface TranslationResult {
  sourceText: string
  translatedText: string
  direction: TranslationDirection | string
  provider: 'local_opus' | 'copilot_api' | string
  fromCache: boolean
}

export interface TranslationSettingsStatus {
  mode: TranslationMode | string
  enZhInstalled: boolean
  zhEnInstalled: boolean
  aiConfigured: boolean
  aiProfileName: string | null
  cacheCount: number
}

export function translateText(
  text: string,
  direction: TranslationDirection = 'en_to_zh',
): Promise<TranslationResult> {
  return call<TranslationResult>('translate_text', { text, direction })
}

export function getTranslationStatus(): Promise<TranslationSettingsStatus> {
  return call<TranslationSettingsStatus>('get_translation_status')
}

export function saveTranslationMode(mode: TranslationMode): Promise<TranslationMode> {
  return call<TranslationMode>('save_translation_mode', { mode })
}

export function clearTranslationCache(): Promise<number> {
  return call<number>('clear_translation_cache')
}
