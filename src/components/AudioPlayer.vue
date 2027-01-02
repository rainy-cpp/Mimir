<script setup lang="ts">
/**
 * 精确区间音频播放器。
 * - startMs..endMs 严格区间播放，timeupdate + 定时器双保险到达 endMs 自动暂停 / 循环；
 * - 支持倍速、单句循环、点击/拖动波形 seek、键盘方向键 seek、热键重播（Tab / Space）；
 * - 暴露 play / pause / replay / stop / seek / seekToRatio；
 * - 浏览器拦截自动播放时降级为「点击播放开始」，不抛未处理异常。
 */
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { matchesShortcut } from '@/composables/useShortcuts'
import { AlertCircle, LoaderCircle, Pause, Play, Repeat, RotateCcw } from 'lucide-vue-next'
import { blurOnPointerClick, hasOpenModal, isInteractiveElement } from '@/utils/keyboard'
import { buildWaveBars } from '@/utils/wave'
import { clamp, formatTime } from '@/utils/format'

const props = withDefaults(
  defineProps<{
    audioSrc: string
    startMs?: number
    endMs?: number | null
    playbackRate?: number
    loop?: boolean
    autoPlay?: boolean
    autoPlayKey?: string | number | null
    theme?: 'dark' | 'light'
    label?: string
    showControls?: boolean
    showRate?: boolean
    showLoop?: boolean
    showReplay?: boolean
    hotkey?: 'tab' | 'space' | null
    errorText?: string
    rateOptions?: number[]
    hidePlayButton?: boolean
  }>(),
  {
    startMs: 0,
    endMs: null,
    playbackRate: 1,
    loop: false,
    autoPlay: false,
    autoPlayKey: null,
    theme: 'light',
    label: '本句音频',
    showControls: true,
    showRate: true,
    hidePlayButton: false,
    showLoop: true,
    showReplay: true,
    hotkey: null,
    errorText: '音频无法播放，请重新导入',
    rateOptions: () => [0.75, 1.0, 1.25, 1.5, 1.75, 2.0],
  },
)

const emit = defineEmits<{
  ended: []
  play: []
  pause: []
  'play-blocked': []
  error: [message: string]
  'time-update': [ms: number]
  'update:loop': [value: boolean]
  'update:playbackRate': [value: number]
}>()

const audioEl = ref<HTMLAudioElement | null>(null)
const isPlaying = ref(false)
const loading = ref(false)
const failed = ref(false)
const blocked = ref(false)
const currentMs = ref(props.startMs)
const durationMs = ref(0)

const wave = buildWaveBars(64, 23)

const hasEnd = computed(() => props.endMs != null && Number.isFinite(props.endMs))

const totalMs = computed(() => {
  if (hasEnd.value) return Math.max(0, (props.endMs as number) - props.startMs)
  if (Number.isFinite(durationMs.value) && durationMs.value > 0) {
    return Math.max(0, durationMs.value - props.startMs)
  }
  return 0
})

const elapsedMs = computed(() => {
  if (totalMs.value <= 0) return 0
  return clamp(currentMs.value - props.startMs, 0, totalMs.value)
})

const progress = computed(() =>
  totalMs.value > 0 ? clamp(elapsedMs.value / totalMs.value, 0, 1) : 0,
)
const activeBarCount = computed(() => Math.round(progress.value * wave.length))

const playLabel = computed(() => (isPlaying.value ? `暂停${props.label}` : `播放${props.label}`))

const statusText = computed(() => {
  if (failed.value) return ''
  if (blocked.value) return '点击播放开始'
  if (loading.value && !isPlaying.value) return '音频加载中…'
  if (isPlaying.value) return props.loop ? '单句循环中' : '正在播放'
  return ''
})

let finishTimer: ReturnType<typeof setTimeout> | null = null
let endedHandled = false
let boundSrc = ''
let dragging = false

function safeCurrentMs(el: HTMLAudioElement): number {
  const value = Number.isFinite(el.currentTime) ? el.currentTime : 0
  return Math.round(value * 1000)
}

function runtimeEndMs(): number | null {
  if (hasEnd.value) return props.endMs as number
  if (Number.isFinite(durationMs.value) && durationMs.value > 0) return durationMs.value
  return null
}

function clearFinishTimer(): void {
  if (finishTimer !== null) {
    clearTimeout(finishTimer)
    finishTimer = null
  }
}

function applyRate(): void {
  const el = audioEl.value
  if (!el) return
  const rate = clamp(Number.isFinite(props.playbackRate) ? props.playbackRate : 1, 0.25, 4)
  try {
    el.playbackRate = rate
    el.defaultPlaybackRate = rate
  } catch {
    /* ignore unsupported rate */
  }
}

function seekToStart(): void {
  const el = audioEl.value
  try {
    if (el) el.currentTime = props.startMs / 1000
  } catch {
    /* metadata 尚未就绪时忽略，loadedmetadata 会再次归位 */
  }
  currentMs.value = props.startMs
  endedHandled = false
}

function scheduleFinish(): void {
  clearFinishTimer()
  if (!isPlaying.value) return
  const el = audioEl.value
  if (!el) return
  const end = runtimeEndMs()
  if (end == null) return
  const rate = Math.max(0.25, props.playbackRate || 1)
  const firstWait = Math.max(30, (end - Math.max(props.startMs, safeCurrentMs(el))) / rate + 30)
  finishTimer = setTimeout(() => {
    finishTimer = null
    const currentEl = audioEl.value
    if (!currentEl || !isPlaying.value) return
    const target = runtimeEndMs()
    if (target == null) return
    const nowMs = safeCurrentMs(currentEl)
    if (currentEl.ended || nowMs >= target - 45) {
      void handleReachedEnd()
      return
    }
    // 缓冲或主线程延迟：按当前真实进度重新安排，避免提前截断
    scheduleFinish()
  }, firstWait)
}

async function restartLoop(): Promise<void> {
  const el = audioEl.value
  if (!el) return
  clearFinishTimer()
  endedHandled = false
  try {
    el.currentTime = props.startMs / 1000
  } catch {
    /* ignore */
  }
  currentMs.value = props.startMs
  try {
    await el.play()
    isPlaying.value = true
  } catch {
    isPlaying.value = false
    blocked.value = true
    emit('play-blocked')
  }
  scheduleFinish()
}

async function handleReachedEnd(): Promise<void> {
  const el = audioEl.value
  if (!el || endedHandled) return
  if (props.loop) {
    await restartLoop()
    return
  }
  endedHandled = true
  clearFinishTimer()
  const end = runtimeEndMs()
  if (end != null) {
    try {
      el.currentTime = end / 1000
    } catch {
      /* ignore */
    }
    currentMs.value = end
  }
  if (!el.paused) {
    try {
      el.pause()
    } catch {
      /* ignore */
    }
  }
  isPlaying.value = false
  emit('ended')
}

function resetPlaybackState(): void {
  clearFinishTimer()
  endedHandled = false
  isPlaying.value = false
  blocked.value = false
  failed.value = false
  currentMs.value = props.startMs
  durationMs.value = 0
  loading.value = Boolean(props.audioSrc)
  const el = audioEl.value
  if (!el) return
  try {
    el.pause()
  } catch {
    /* ignore */
  }
  applyRate()
  const srcChanged = boundSrc !== props.audioSrc
  boundSrc = props.audioSrc
  if (!props.audioSrc) return
  if (srcChanged) {
    try {
      el.load()
    } catch {
      /* ignore */
    }
  }
  try {
    el.currentTime = props.startMs / 1000
  } catch {
    /* ignore */
  }
}

async function play(): Promise<void> {
  const el = audioEl.value
  if (!el || !props.audioSrc || failed.value) return
  if (!el.paused) {
    isPlaying.value = true
    return
  }
  const end = runtimeEndMs()
  const nowMs = safeCurrentMs(el)
  if (endedHandled || (end != null && nowMs >= end - 25) || nowMs < props.startMs - 25) {
    seekToStart()
  }
  try {
    await el.play()
    isPlaying.value = true
    blocked.value = false
    scheduleFinish()
  } catch (error) {
    isPlaying.value = false
    const name = error instanceof Error ? error.name : ''
    if (name === 'AbortError') return
    if (el.error) {
      markFailed()
      return
    }
    loading.value = false
    blocked.value = true
    emit('play-blocked')
  }
}

function pause(): void {
  clearFinishTimer()
  const el = audioEl.value
  if (el && !el.paused) {
    try {
      el.pause()
    } catch {
      /* ignore */
    }
  }
  isPlaying.value = false
}

function seek(ms: number): void {
  const el = audioEl.value
  if (!el) return
  const end = runtimeEndMs()
  const lower = props.startMs
  const upper = end != null && end > lower ? end : Math.max(lower, durationMs.value || lower)
  const target = clamp(Number.isFinite(ms) ? ms : lower, lower, upper)
  try {
    el.currentTime = target / 1000
  } catch {
    /* ignore */
  }
  currentMs.value = target
  emit('time-update', target)
  endedHandled = end != null && target >= end - 2
  if (isPlaying.value) scheduleFinish()
}

function seekToRatio(ratio: number): void {
  seek(props.startMs + clamp(ratio, 0, 1) * totalMs.value)
}

function stop(): void {
  pause()
  seekToStart()
}

async function replay(): Promise<void> {
  const el = audioEl.value
  if (!el || !props.audioSrc) return
  if (failed.value) {
    failed.value = false
    blocked.value = false
    loading.value = true
    endedHandled = false
    try {
      el.load()
    } catch {
      /* ignore */
    }
  }
  clearFinishTimer()
  endedHandled = false
  try {
    el.currentTime = props.startMs / 1000
  } catch {
    /* ignore */
  }
  currentMs.value = props.startMs
  await play()
}

function markFailed(): void {
  clearFinishTimer()
  loading.value = false
  failed.value = true
  blocked.value = false
  isPlaying.value = false
  emit('error', props.errorText)
}

/* ------------------------------ media events ------------------------------ */

function onLoadedMetadata(): void {
  const el = audioEl.value
  if (!el) return
  loading.value = false
  if (Number.isFinite(el.duration) && el.duration > 0) {
    durationMs.value = Math.round(el.duration * 1000)
  }
  applyRate()
  seekToStart()
}

function onDurationChange(): void {
  const el = audioEl.value
  if (el && Number.isFinite(el.duration) && el.duration > 0) {
    durationMs.value = Math.round(el.duration * 1000)
  }
}

function onCanPlay(): void {
  loading.value = false
}

function onPlay(): void {
  isPlaying.value = true
  loading.value = false
  blocked.value = false
  endedHandled = false
  scheduleFinish()
  emit('play')
}

function onPlaying(): void {
  isPlaying.value = true
  loading.value = false
  blocked.value = false
  scheduleFinish()
}

function onPause(): void {
  isPlaying.value = false
  clearFinishTimer()
  emit('pause')
}

function onNativeEnded(): void {
  if (props.loop) {
    void restartLoop()
    return
  }
  if (endedHandled) return
  endedHandled = true
  clearFinishTimer()
  isPlaying.value = false
  const end = runtimeEndMs()
  if (end != null) currentMs.value = end
  emit('ended')
}

function onTimeUpdate(): void {
  const el = audioEl.value
  if (!el) return
  currentMs.value = safeCurrentMs(el)
  emit('time-update', currentMs.value)
  if (isPlaying.value && hasEnd.value && currentMs.value >= (props.endMs as number) - 12) {
    void handleReachedEnd()
  }
}

function onError(): void {
  markFailed()
}

/* ------------------------------ interaction ------------------------------ */

function togglePlayback(event?: MouseEvent): void {
  if (event) blurOnPointerClick(event)
  if (isPlaying.value) pause()
  else void play()
}

function handleReplay(event: MouseEvent): void {
  blurOnPointerClick(event)
  void replay()
}

function handleRetry(event: MouseEvent): void {
  blurOnPointerClick(event)
  void replay()
}

function selectRate(rate: number, event: MouseEvent): void {
  blurOnPointerClick(event)
  if (Math.abs(rate - props.playbackRate) < 0.001) return
  const el = audioEl.value
  if (el) {
    try {
      el.playbackRate = rate
    } catch {
      /* ignore */
    }
  }
  emit('update:playbackRate', rate)
  if (isPlaying.value) scheduleFinish()
}

function toggleLoop(event: MouseEvent): void {
  blurOnPointerClick(event)
  emit('update:loop', !props.loop)
}

function formatRate(rate: number): string {
  return `${Number.isInteger(rate * 10) ? rate.toFixed(1) : String(rate)}×`
}

function ratioFromPointer(event: PointerEvent | MouseEvent): number | null {
  const track = event.currentTarget instanceof HTMLElement ? event.currentTarget : null
  if (!track) return null
  const rect = track.getBoundingClientRect()
  if (!rect || rect.width <= 0) return null
  return clamp((event.clientX - rect.left) / rect.width, 0, 1)
}

function onWavePointerDown(event: PointerEvent): void {
  if (event.pointerType === 'mouse' && event.button !== 0) return
  if (!props.audioSrc || failed.value) return
  const ratio = ratioFromPointer(event)
  if (ratio == null) return
  dragging = true
  const track = event.currentTarget instanceof HTMLElement ? event.currentTarget : null
  try {
    track?.setPointerCapture?.(event.pointerId)
  } catch {
    /* ignore */
  }
  seekToRatio(ratio)
}

function onWavePointerMove(event: PointerEvent): void {
  if (!dragging) return
  const ratio = ratioFromPointer(event)
  if (ratio != null) seekToRatio(ratio)
}

function onWavePointerUp(event: PointerEvent): void {
  if (!dragging) return
  dragging = false
  const track = event.currentTarget instanceof HTMLElement ? event.currentTarget : null
  try {
    track?.releasePointerCapture?.(event.pointerId)
  } catch {
    /* ignore */
  }
}

function onWaveClick(event: MouseEvent): void {
  if (!props.audioSrc || failed.value) return
  const ratio = ratioFromPointer(event)
  if (ratio != null) seekToRatio(ratio)
}

function onWaveKeydown(event: KeyboardEvent): void {
  if (!props.audioSrc || failed.value) return
  const total = totalMs.value
  const step = Math.max(250, Math.min(2000, Math.round(total / 20)))
  const page = Math.max(1000, Math.round(total / 5))
  const from = clamp(currentMs.value, props.startMs, props.startMs + Math.max(total, 0))
  let handled = true
  switch (event.key) {
    case 'ArrowLeft':
    case 'ArrowDown':
      seek(from - step)
      break
    case 'ArrowRight':
    case 'ArrowUp':
      seek(from + step)
      break
    case 'Home':
      seek(props.startMs)
      break
    case 'End':
      seek(props.startMs + total)
      break
    case 'PageUp':
      seek(from + page)
      break
    case 'PageDown':
      seek(from - page)
      break
    default:
      handled = false
  }
  if (handled) event.preventDefault()
}

function onGlobalKeydown(event: KeyboardEvent): void {
  if (!props.hotkey || event.defaultPrevented || event.repeat || event.isComposing) return
  if (event.metaKey) return
  let matched = false
  if (props.hotkey === 'tab') {
    matched = matchesShortcut(event, 'audio_replay')
  } else {
    if (event.ctrlKey || event.altKey) return
    matched =
      (event.key === ' ' || event.key === 'Spacebar' || event.code === 'Space') && !event.shiftKey
  }
  if (!matched) return
  if (hasOpenModal()) return
  if (isInteractiveElement(document.activeElement)) return
  event.preventDefault()
  void replay()
}

watch(
  () => [props.audioSrc, props.startMs, props.endMs, props.autoPlayKey] as const,
  (next, previous) => {
    if (!previous) return
    const sourceChanged =
      next[0] !== previous[0] || next[1] !== previous[1] || next[2] !== previous[2]
    const keyChanged = next[3] !== previous[3]
    if (!sourceChanged && !keyChanged) return
    resetPlaybackState()
    const shouldAutoPlay =
      props.autoPlay && (props.autoPlayKey != null ? keyChanged : sourceChanged)
    if (shouldAutoPlay) void play()
  },
  { flush: 'post' },
)

watch(
  () => props.playbackRate,
  () => {
    applyRate()
    if (isPlaying.value) scheduleFinish()
  },
)

onMounted(() => {
  boundSrc = ''
  resetPlaybackState()
  if (props.hotkey) window.addEventListener('keydown', onGlobalKeydown)
  if (props.autoPlay) void play()
})

onBeforeUnmount(() => {
  clearFinishTimer()
  window.removeEventListener('keydown', onGlobalKeydown)
  const el = audioEl.value
  if (el) {
    try {
      el.pause()
      el.removeAttribute('src')
      el.load()
    } catch {
      /* ignore */
    }
  }
})

defineExpose({ play, pause, replay, stop, seek, seekToRatio, togglePlayback })
</script>

<template>
  <div class="audio-player" :class="[`audio-player--${theme}`, { 'is-failed': failed }]">
    <div class="ap-main">
      <button
        v-if="!hidePlayButton"
        type="button"
        class="ap-play"
        :aria-label="playLabel"
        :title="playLabel"
        :disabled="!audioSrc || failed"
        @click="togglePlayback"
      >
        <LoaderCircle
          v-if="loading && !isPlaying && !blocked"
          :size="24"
          class="animate-spin"
          aria-hidden="true"
        />
        <Pause v-else-if="isPlaying" :size="24" fill="currentColor" aria-hidden="true" />
        <Play v-else :size="24" fill="currentColor" class="ap-play__icon" aria-hidden="true" />
      </button>

      <div class="ap-track">
        <div
          class="ap-wave"
          :class="{ 'is-playing': isPlaying, 'is-disabled': !audioSrc || failed }"
          role="slider"
          tabindex="0"
          :aria-label="`${label}播放进度`"
          :aria-valuemin="0"
          :aria-valuemax="Math.max(1, Math.round(totalMs))"
          :aria-valuenow="Math.round(elapsedMs)"
          :aria-valuetext="`${formatTime(elapsedMs)} / ${formatTime(totalMs)}`"
          :aria-disabled="!audioSrc || failed"
          @pointerdown="onWavePointerDown"
          @pointermove="onWavePointerMove"
          @pointerup="onWavePointerUp"
          @pointercancel="onWavePointerUp"
          @click="onWaveClick"
          @keydown="onWaveKeydown"
        >
          <span
            v-for="(height, index) in wave"
            :key="index"
            class="ap-bar"
            :class="{ 'is-active': index < activeBarCount }"
            :style="{ height: `${height}%`, '--bar-i': index }"
            aria-hidden="true"
          ></span>
        </div>
        <div class="ap-times">
          <span class="ap-times__clock tabular-nums">
            <span class="ap-times__now">{{ formatTime(elapsedMs) }}</span>
            <span class="ap-times__sep" aria-hidden="true">/</span>
            <span>{{ formatTime(totalMs) }}</span>
          </span>
          <span
            v-if="statusText"
            class="ap-status"
            :class="{ 'is-blocked': blocked }"
            aria-live="polite"
          >
            {{ statusText }}
          </span>
        </div>
      </div>
    </div>

    <div v-if="showControls" class="ap-controls">
      <div class="ap-controls__left">
        <button
          v-if="showReplay"
          type="button"
          class="ap-ctl"
          aria-label="重播本句"
          title="重播本句"
          @click="handleReplay"
        >
          <RotateCcw :size="14" :stroke-width="2" aria-hidden="true" />
          <span>重播</span>
        </button>

        <div v-if="showRate" class="ap-rates" role="group" aria-label="播放速度">
          <button
            v-for="rate in rateOptions"
            :key="rate"
            type="button"
            class="ap-rate"
            :class="{ 'is-active': Math.abs(rate - playbackRate) < 0.001 }"
            :aria-pressed="Math.abs(rate - playbackRate) < 0.001"
            :aria-label="`${rate} 倍速`"
            @click="selectRate(rate, $event)"
          >
            {{ formatRate(rate) }}
          </button>
        </div>

        <button
          v-if="showLoop"
          type="button"
          class="ap-ctl ap-toggle"
          :class="{ 'is-active': loop }"
          :aria-pressed="loop"
          :aria-label="loop ? '关闭单句循环' : '开启单句循环'"
          :title="loop ? '当前：单句循环（再次点击关闭）' : '开启后本句播完自动重播'"
          @click="toggleLoop"
        >
          <Repeat :size="14" :stroke-width="2" aria-hidden="true" />
          <span>{{ loop ? '循环中' : '单句循环' }}</span>
        </button>
      </div>
      <div v-if="$slots['controls-end']" class="ap-controls__right">
        <slot name="controls-end" />
      </div>
    </div>

    <div v-if="failed" class="ap-alert" role="alert">
      <AlertCircle :size="15" :stroke-width="2" aria-hidden="true" />
      <span>{{ errorText }}</span>
      <button type="button" class="ap-alert__retry" @click="handleRetry">重试</button>
    </div>

    <slot name="footer" />

    <audio
      ref="audioEl"
      class="ap-audio"
      :src="audioSrc || undefined"
      preload="metadata"
      aria-hidden="true"
      tabindex="-1"
      @loadedmetadata="onLoadedMetadata"
      @durationchange="onDurationChange"
      @canplay="onCanPlay"
      @play="onPlay"
      @playing="onPlaying"
      @pause="onPause"
      @ended="onNativeEnded"
      @timeupdate="onTimeUpdate"
      @error="onError"
    ></audio>
  </div>
</template>

<style scoped>
.audio-player {
  --ap-text: var(--accent);
  --ap-muted: var(--border-subtle);
  --ap-bar: var(--border-subtle);
  --ap-bar-active: var(--accent);
  --ap-btn-bg: var(--accent);
  --ap-btn-fg: var(--bg-surface);
  --ap-ctl-bg: var(--border-subtle);
  --ap-ctl-border: var(--border-subtle);
  --ap-ctl-hover: var(--border-subtle);
  --ap-active-bg: var(--accent);
  --ap-active-fg: var(--bg-surface);
  --ap-focus: var(--accent);
  --ap-rule: var(--border-subtle);
  width: 100%;
  color: var(--ap-text);
}

.audio-player--dark {
  --ap-text: var(--bg-surface);
  --ap-muted: rgba(253, 251, 247, 0.7);
  --ap-bar: rgba(253, 251, 247, 0.2);
  --ap-bar-active: var(--accent);
  --ap-btn-bg: var(--bg-surface);
  --ap-btn-fg: var(--accent);
  --ap-ctl-bg: rgba(253, 251, 247, 0.07);
  --ap-ctl-border: rgba(253, 251, 247, 0.17);
  --ap-ctl-hover: rgba(253, 251, 247, 0.14);
  --ap-active-bg: var(--accent);
  --ap-active-fg: var(--accent);
  --ap-focus: #f7e1ad;
  --ap-rule: rgba(253, 251, 247, 0.13);
}

.audio-player :focus-visible {
  outline: 2px solid var(--ap-focus);
  outline-offset: 3px;
}

.ap-main {
  display: flex;
  align-items: center;
  gap: 18px;
}

.ap-play {
  position: relative;
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 60px;
  height: 60px;
  border-radius: 999px;
  background: var(--ap-btn-bg);
  color: var(--ap-btn-fg);
  border: 1px solid rgba(255, 255, 255, 0.14);
  transition:
    transform 0.14s ease,
    opacity 0.14s ease;
}

.ap-play:hover:not(:disabled) {
  transform: scale(1.045);
}

.ap-play:active:not(:disabled) {
  transform: scale(0.95);
}

.ap-play:disabled {
  opacity: 0.45;
}

.ap-play__icon {
  margin-left: 3px;
}

.ap-track {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  gap: 7px;
  min-width: 0;
}

.ap-wave {
  display: flex;
  align-items: center;
  gap: 2px;
  min-width: 0;
  overflow: hidden;
  height: 50px;
  padding: 4px 2px;
  border-radius: 12px;
  cursor: pointer;
  touch-action: none;
  user-select: none;
  -webkit-user-select: none;
}

.ap-wave.is-disabled {
  cursor: default;
}

.ap-bar {
  flex: 1 1 0;
  min-width: 2px;
  max-width: 8px;
  border-radius: 999px;
  background: var(--ap-bar);
  transition: background-color 0.14s ease;
}

.ap-bar.is-active {
  background: var(--ap-bar-active);
}

.ap-times {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 0 2px;
  color: var(--ap-muted);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.02em;
  line-height: 1.2;
}

.ap-times__clock {
  display: inline-flex;
  align-items: baseline;
  gap: 5px;
  white-space: nowrap;
}

.ap-times__now {
  color: var(--ap-text);
}

.ap-times__sep {
  opacity: 0.45;
}

.ap-status {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ap-status.is-blocked {
  color: var(--ap-bar-active);
}

.ap-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-top: 18px;
  padding-top: 14px;
  border-top: 1px solid var(--ap-rule);
}

.ap-controls__left {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.ap-controls__right {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

.ap-ctl {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 38px;
  padding: 7px 13px;
  border: 1px solid var(--ap-ctl-border);
  border-radius: 999px;
  background: var(--ap-ctl-bg);
  color: var(--ap-text);
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.ap-ctl:hover {
  background: var(--ap-ctl-hover);
}

.ap-ctl:active {
  transform: scale(0.97);
}

.ap-toggle {
  border-style: dashed;
}

.ap-toggle.is-active {
  border-style: solid;
  border-color: transparent;
  background: var(--ap-active-bg);
  color: var(--ap-active-fg);
}

.ap-rates {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--ap-ctl-border);
  border-radius: 999px;
  background: var(--ap-ctl-bg);
}

.ap-rate {
  min-width: 40px;
  min-height: 30px;
  padding: 4px 8px;
  border-radius: 999px;
  color: var(--ap-muted);
  font-size: 11px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  letter-spacing: 0.01em;
  line-height: 1;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.ap-rate:hover {
  color: var(--ap-text);
}

.ap-rate.is-active {
  background: var(--ap-active-bg);
  color: var(--ap-active-fg);
}

.ap-alert {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  padding: 9px 12px;
  border: 1px solid rgba(200, 77, 53, 0.22);
  border-radius: 12px;
  background: rgba(200, 77, 53, 0.1);
  color: var(--accent);
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.45;
}

.audio-player--dark .ap-alert {
  border-color: rgba(249, 165, 143, 0.32);
  background: rgba(249, 165, 143, 0.14);
  color: #ffd9cf;
}

.ap-alert__retry {
  flex: none;
  margin-left: auto;
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 3px;
  white-space: nowrap;
}

.ap-audio {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  opacity: 0;
  pointer-events: none;
}

@media (max-width: 640px) {
  .ap-main {
    gap: 13px;
  }
  .ap-play {
    width: 54px;
    height: 54px;
  }
  .ap-wave {
    height: 44px;
    gap: 1px;
  }
  .ap-bar {
    min-width: 1px;
  }
  .ap-ctl {
    min-height: 44px;
    padding: 8px 12px;
  }
  .ap-rate {
    min-width: 36px;
    min-height: 38px;
    padding: 4px 6px;
  }
  .ap-controls {
    gap: 8px;
    margin-top: 14px;
    padding-top: 12px;
  }
  .ap-controls__left {
    gap: 6px;
  }
  .ap-rates {
    padding: 2px;
  }
  .ap-times {
    font-size: 10.5px;
  }
  .ap-alert {
    flex-wrap: wrap;
  }
}
</style>
