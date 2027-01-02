/** 统一轻量音频片段播放与卸载清理 composable（零内存泄漏）。 */

import { onBeforeUnmount, ref } from 'vue'

export function useAudioClip() {
  const playingKey = ref<string | null>(null)
  let current: HTMLAudioElement | null = null

  function stop(): void {
    if (current) {
      try {
        current.pause()
        current.onended = null
        current.onerror = null
        current.src = ''
      } catch {
        /* ignore */
      }
      current = null
    }
    playingKey.value = null
  }

  async function play(src: string, key = 'default'): Promise<boolean> {
    if (!src) return false
    stop()
    const audio = new Audio(src)
    current = audio
    playingKey.value = key
    audio.onended = () => {
      if (current === audio) stop()
    }
    audio.onerror = () => {
      if (current === audio) stop()
    }
    try {
      await audio.play()
      return true
    } catch {
      if (current === audio) stop()
      return false
    }
  }

  onBeforeUnmount(() => {
    stop()
  })

  return {
    playingKey,
    play,
    stop,
  }
}
