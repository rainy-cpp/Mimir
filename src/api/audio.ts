/** 本地音频路径 → WebView 可播放 URL（Tauri asset 协议）。 */

import { convertFileSrc } from '@tauri-apps/api/core'

const ALREADY_URL = /^(https?:|blob:|data:|asset:)/i

export function toAudioUrl(path?: string | null): string {
  const raw = (path ?? '').trim()
  if (!raw) return ''
  if (ALREADY_URL.test(raw)) return raw
  try {
    return convertFileSrc(raw)
  } catch {
    return raw
  }
}
