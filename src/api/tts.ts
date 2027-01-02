/** 可插拔 TTS 音色管理、合成与试听 IPC 封装。 */

import { call } from './client'
import type { SynthesizeResult, VoiceProfile } from '@/types/tts'

export function listVoiceProfiles(): Promise<VoiceProfile[]> {
  return call<VoiceProfile[]>('list_voice_profiles')
}

export function saveVoiceProfile(profile: VoiceProfile): Promise<string> {
  return call<string>('save_voice_profile', { profile })
}

export function deleteVoiceProfile(id: string): Promise<null> {
  return call<null>('delete_voice_profile', { id })
}

/** profileId 为空时由后端使用默认音色（无默认取最早创建）。 */
export function synthesizeSpeech(
  text: string,
  profileId: string | null | undefined,
  speed: number,
): Promise<SynthesizeResult> {
  const args: Record<string, unknown> = { text, speed }
  if (profileId) args.profileId = profileId
  return call<SynthesizeResult>('synthesize_speech', args)
}

export function synthesizeRandomAccent(text: string, speed: number): Promise<SynthesizeResult> {
  return call<SynthesizeResult>('synthesize_random_accent', { text, speed })
}
