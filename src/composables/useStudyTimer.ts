/**
 * 有效学习时间追踪器（防挂机）：
 * - 仅在窗口前台可见且聚焦、位于学习页面、且满足以下任一条件时计入有效学习时间：
 *   1. 最近 60 秒内有真实操作（键盘输入、点击、滚轮阅读）；
 *   2. 页面有音频正在播放（如精听播放原声），且单段纯听音频无交互上限为 5 分钟，防循环挂机。
 * - 每 15 秒检查一次并累加，每满 60 秒（或切页/切后台/打开统计前）批量写入 `record_telemetry('study_heartbeat')`。
 */
import { ref, watch } from 'vue'
import { recordTelemetry } from '@/api/ai_coach'
import type { RouteName } from '@/router'
import { useAppStore } from '@/stores/app'

const STUDY_ROUTES: ReadonlySet<string> = new Set<RouteName>([
  'books',
  'listening',
  'vocab',
  'plan',
  'writing',
  'speaking',
  'syntax',
  'mock',
])

const TICK_MS = 15_000
const IDLE_CUTOFF_MS = 60_000
const MAX_AUDIO_ONLY_MS = 300_000
const FLUSH_THRESHOLD_MS = 60_000
const MIN_FLUSH_MS = 15_000
const INTERACTION_THROTTLE_MS = 1_000

const isActivelyStudying = ref(false)

let installed = false
let tickHandle: ReturnType<typeof setInterval> | null = null
let lastInteractionAt = 0
let lastInteractionThrottle = 0
let pendingModule = ''
let pendingMs = 0

function isAnyAudioPlaying(): boolean {
  if (typeof document === 'undefined') return false
  const audios = document.querySelectorAll('audio')
  for (const audio of audios) {
    if (!audio.paused && !audio.ended && audio.readyState >= 2) {
      return true
    }
  }
  return false
}

function onUserActivity(): void {
  const now = Date.now()
  if (now - lastInteractionThrottle < INTERACTION_THROTTLE_MS) return
  lastInteractionThrottle = now
  lastInteractionAt = now
}

function checkIsActive(route: string): boolean {
  if (typeof document === 'undefined') return false
  if (!STUDY_ROUTES.has(route)) return false
  if (document.visibilityState !== 'visible') return false
  if (typeof document.hasFocus === 'function' && !document.hasFocus()) return false

  const now = Date.now()
  const sinceInteraction = now - lastInteractionAt
  if (sinceInteraction <= IDLE_CUTOFF_MS) return true
  if (isAnyAudioPlaying() && sinceInteraction <= MAX_AUDIO_ONLY_MS) return true
  return false
}

export async function flushPendingStudyTime(): Promise<void> {
  if (pendingMs < MIN_FLUSH_MS || !pendingModule) return
  const moduleToSend = pendingModule
  const msToSend = Math.min(pendingMs, 120_000)
  pendingMs = 0
  try {
    await recordTelemetry('study_heartbeat', moduleToSend, 'active', msToSend)
  } catch {
    /* 遥测写入失败不打扰学习 */
  }
}

function onVisibilityOrBlur(): void {
  if (typeof document !== 'undefined' && document.visibilityState !== 'visible') {
    isActivelyStudying.value = false
    void flushPendingStudyTime()
  }
}

export function startStudyTimeTracker(): () => void {
  if (installed || typeof window === 'undefined') return () => {}
  installed = true
  const app = useAppStore()
  lastInteractionAt = Date.now()

  window.addEventListener('keydown', onUserActivity, { passive: true })
  window.addEventListener('pointerdown', onUserActivity, { passive: true })
  window.addEventListener('wheel', onUserActivity, { passive: true })
  window.addEventListener('input', onUserActivity, { passive: true })
  document.addEventListener('visibilitychange', onVisibilityOrBlur)
  window.addEventListener('blur', onVisibilityOrBlur)

  const stopWatch = watch(
    () => app.route,
    (newRoute, oldRoute) => {
      if (oldRoute && oldRoute !== newRoute && pendingMs >= MIN_FLUSH_MS) {
        void flushPendingStudyTime()
      }
      pendingModule = STUDY_ROUTES.has(newRoute) ? newRoute : ''
    },
    { immediate: true },
  )

  tickHandle = setInterval(() => {
    const route = app.route
    const active = checkIsActive(route)
    isActivelyStudying.value = active
    if (!active) {
      if (pendingMs >= MIN_FLUSH_MS) void flushPendingStudyTime()
      return
    }
    if (pendingModule && pendingModule !== route && pendingMs >= MIN_FLUSH_MS) {
      void flushPendingStudyTime()
    }
    pendingModule = route
    pendingMs += TICK_MS
    if (pendingMs >= FLUSH_THRESHOLD_MS) {
      void flushPendingStudyTime()
    }
  }, TICK_MS)

  return () => {
    if (!installed) return
    installed = false
    stopWatch()
    if (tickHandle !== null) {
      clearInterval(tickHandle)
      tickHandle = null
    }
    window.removeEventListener('keydown', onUserActivity)
    window.removeEventListener('pointerdown', onUserActivity)
    window.removeEventListener('wheel', onUserActivity)
    window.removeEventListener('input', onUserActivity)
    document.removeEventListener('visibilitychange', onVisibilityOrBlur)
    window.removeEventListener('blur', onVisibilityOrBlur)
    void flushPendingStudyTime()
  }
}

export function useStudyTimerState() {
  return {
    isActivelyStudying,
    flushPendingStudyTime,
  }
}
