<script setup lang="ts">
/**
 * 纯原文 TTS（tts_transcript）材料的逐句朗读面板：
 * 点击“朗读”调用 `play_tts_transcript_sentence` 合成当前句并播放返回的本地音频；
 * 同一时刻只保留一个 Audio 实例，切换句子 / 切换材料 / 卸载时暂停并清理。
 */
import { onBeforeUnmount, ref, watch } from 'vue'
import { AlertCircle, AudioLines, LoaderCircle, Pause, Play } from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { playTtsTranscriptSentence } from '@/api/listening'
import type { SentenceSegment } from '@/types/core'
import { errorMessage } from '@/utils/errors'
import { pad2 } from '@/utils/format'

const props = defineProps<{
  materialId: string
  sentences: SentenceSegment[]
  currentIndex: number
}>()

const emit = defineEmits<{
  select: [index: number]
}>()

const speeds = [0.75, 1, 1.25, 1.5]
const speed = ref(1)
const autoAdvance = ref(false)
const loadingIndex = ref<number | null>(null)
const playingIndex = ref<number | null>(null)
const error = ref('')

let audioEl: HTMLAudioElement | null = null
let pauseTimer: number | null = null
let lastPauseAfterMs = 0
let requestSeq = 0
let disposed = false

function clearPauseTimer(): void {
  if (pauseTimer !== null) {
    window.clearTimeout(pauseTimer)
    pauseTimer = null
  }
}

function disposeAudio(): void {
  if (!audioEl) return
  const audio = audioEl
  audioEl = null
  audio.onended = null
  audio.onerror = null
  try {
    audio.pause()
    audio.removeAttribute('src')
    audio.load()
  } catch {
    /* ignore */
  }
}

/** 停止当前播放 / 合成请求并清理 Audio 与等待定时器。 */
function stopPlayback(): void {
  requestSeq += 1
  clearPauseTimer()
  disposeAudio()
  loadingIndex.value = null
  playingIndex.value = null
}

function scheduleAutoNext(index: number, token: number): void {
  if (!autoAdvance.value) return
  const next = index + 1
  if (next >= props.sentences.length) return
  clearPauseTimer()
  const delay = Math.min(6000, Math.max(300, lastPauseAfterMs + 250))
  pauseTimer = window.setTimeout(() => {
    pauseTimer = null
    if (disposed || token !== requestSeq) return
    void toggleSentence(next)
  }, delay)
}

async function toggleSentence(index: number): Promise<void> {
  if (loadingIndex.value === index) return
  if (playingIndex.value === index && audioEl) {
    stopPlayback()
    return
  }
  stopPlayback()
  const sentence = props.sentences[index]
  if (!sentence) return
  const token = ++requestSeq
  loadingIndex.value = index
  error.value = ''
  emit('select', index)
  try {
    const result = await playTtsTranscriptSentence(props.materialId, sentence.seqIndex, speed.value)
    if (disposed || token !== requestSeq) return
    loadingIndex.value = null
    lastPauseAfterMs = Number.isFinite(result.pauseAfterMs) ? result.pauseAfterMs : 0
    const audio = new Audio(toAudioUrl(result.audio.audioLocalPath))
    audioEl = audio
    playingIndex.value = index
    audio.onended = () => {
      if (token !== requestSeq) return
      audioEl = null
      playingIndex.value = null
      scheduleAutoNext(index, token)
    }
    audio.onerror = () => {
      if (token !== requestSeq) return
      disposeAudio()
      playingIndex.value = null
      error.value = `第 ${index + 1} 句音频播放失败，请检查音频输出设备或重新合成。`
    }
    await audio.play()
  } catch (err) {
    if (disposed || token !== requestSeq) return
    stopPlayback()
    if (!error.value) {
      error.value = `第 ${index + 1} 句朗读失败：${errorMessage(
        err,
        '请先在「语音音色」中配置可用音色后重试',
      )}`
    }
  }
}

watch(
  () => props.materialId,
  () => {
    stopPlayback()
    error.value = ''
  },
)

onBeforeUnmount(() => {
  disposed = true
  stopPlayback()
})
</script>

<template>
  <section class="tts-panel" aria-label="原文 TTS 朗读">
    <header class="tts-panel__head">
      <div class="tts-panel__title">
        <span class="tts-panel__icon" aria-hidden="true">
          <AudioLines :size="18" :stroke-width="1.8" />
        </span>
        <div>
          <p class="tts-panel__eyebrow">朗读文本</p>
          <h2 class="tts-panel__heading font-editorial">原文朗读</h2>
        </div>
      </div>
      <div class="tts-panel__tools">
        <div class="tts-rate" role="group" aria-label="朗读速度">
          <button
            v-for="item in speeds"
            :key="item"
            type="button"
            class="tts-rate__btn tabular-nums"
            :class="{ 'is-active': speed === item }"
            :aria-pressed="speed === item"
            :title="`朗读速度 ${item} 倍`"
            @click="speed = item"
          >
            {{ item }}×
          </button>
        </div>
        <label class="tts-auto">
          <input v-model="autoAdvance" type="checkbox" />
          自动连播
        </label>
      </div>
    </header>

    <div v-if="error" class="tts-error" role="alert">
      <AlertCircle :size="14" :stroke-width="2" aria-hidden="true" />
      <p>{{ error }}</p>
      <button type="button" class="tts-error__close" @click="error = ''">关闭</button>
    </div>

    <ol v-if="sentences.length > 0" class="tts-list scroll-soft">
      <li v-for="(sentence, index) in sentences" :key="sentence.id" class="tts-item">
        <div
          class="tts-row"
          :class="{
            'is-current': index === currentIndex,
            'is-playing': playingIndex === index,
            'is-loading': loadingIndex === index,
          }"
        >
          <button
            type="button"
            class="tts-row__pick"
            :aria-current="index === currentIndex ? 'true' : undefined"
            :aria-label="`第 ${index + 1} 句${index === currentIndex ? '，当前精听句' : ''}，点击同步到精听输入`"
            :title="'点击同步到精听输入'"
            @click="emit('select', index)"
          >
            <span class="tts-row__index tabular-nums">{{ pad2(index + 1) }}</span>
            <span class="tts-row__text">{{ sentence.content || '（本句暂无文本）' }}</span>
          </button>
          <button
            type="button"
            class="tts-row__play"
            :aria-label="
              loadingIndex === index
                ? `正在合成第 ${index + 1} 句`
                : playingIndex === index
                  ? `停止播放第 ${index + 1} 句`
                  : `朗读第 ${index + 1} 句`
            "
            :aria-busy="loadingIndex === index"
            :title="playingIndex === index ? '停止播放' : '合成并朗读本句'"
            @click="toggleSentence(index)"
          >
            <LoaderCircle
              v-if="loadingIndex === index"
              :size="13"
              :stroke-width="2"
              class="spin"
              aria-hidden="true"
            />
            <Pause
              v-else-if="playingIndex === index"
              :size="12"
              fill="currentColor"
              aria-hidden="true"
            />
            <Play v-else :size="12" fill="currentColor" aria-hidden="true" />
            <span>
              {{ loadingIndex === index ? '合成中…' : playingIndex === index ? '停止' : '朗读' }}
            </span>
          </button>
        </div>
      </li>
    </ol>
    <p v-else class="tts-empty">当前材料暂无原文句子。</p>

    <p class="tts-hint">
      纯原文 TTS
      材料无本地音频：点击「朗读」逐句合成播放，同一时刻仅播放一句；后端会自动预合成后续两句。
    </p>
  </section>
</template>

<style scoped>
.tts-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  width: 100%;
  min-width: 0;
}

.tts-panel__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.tts-panel__title {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.tts-panel__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: 13px;
  background: rgba(255, 255, 255, 0.08);
  color: var(--accent);
}

.tts-panel__eyebrow {
  margin: 0;
  color: var(--hero-muted, rgba(255, 255, 255, 0.6));
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.18em;
  line-height: 1.2;
}

.tts-panel__heading {
  margin: 2px 0 0;
  color: #ffffff;
  font-size: 18px;
  font-weight: 600;
  line-height: 1.25;
}

.tts-panel__tools {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
}

.tts-rate {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.08);
}

.tts-rate__btn {
  height: 26px;
  padding: 0 9px;
  border-radius: 999px;
  color: rgba(255, 255, 255, 0.74);
  font-size: 11px;
  font-weight: 600;
  transition:
    background-color 0.18s ease,
    color 0.18s ease;
}

.tts-rate__btn:hover {
  color: #ffffff;
}

.tts-rate__btn.is-active {
  background: var(--accent);
  color: #1c1917;
}

.tts-auto {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: rgba(255, 255, 255, 0.72);
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
  cursor: pointer;
}

.tts-auto input {
  width: 13px;
  height: 13px;
  accent-color: var(--accent);
}

.tts-error {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 8px 10px;
  border-radius: 10px;
  background: rgba(244, 63, 94, 0.18);
  color: #fecdd3;
  font-size: 12px;
  line-height: 1.55;
}

.tts-error svg {
  flex: none;
  margin-top: 2px;
}

.tts-error p {
  flex: 1 1 auto;
  min-width: 0;
  margin: 0;
  overflow-wrap: anywhere;
}

.tts-error__close {
  flex: none;
  color: inherit;
  font-size: 11px;
  font-weight: 700;
  text-decoration: underline;
}

.tts-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  max-height: 268px;
  margin: 0;
  padding: 1px 4px 2px 1px;
  overflow-y: auto;
  list-style: none;
  overscroll-behavior: contain;
}

.tts-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 5px 7px 5px 5px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  border-radius: 12px;
  background: rgba(255, 255, 255, 0.05);
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease;
}

.tts-row.is-current {
  border-color: rgba(239, 203, 119, 0.46);
  background: rgba(239, 203, 119, 0.12);
}

.tts-row.is-playing {
  border-color: var(--accent);
  background: rgba(239, 203, 119, 0.16);
}

.tts-row__pick {
  display: flex;
  flex: 1 1 auto;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 4px 2px;
  border: 0;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
}

.tts-row__index {
  flex: none;
  padding-top: 2px;
  color: var(--accent);
  font-size: 10px;
  font-weight: 800;
  letter-spacing: 0.04em;
}

.tts-row__text {
  min-width: 0;
  color: rgba(255, 255, 255, 0.9);
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.62;
  overflow-wrap: anywhere;
}

.tts-row__play {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-width: 64px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.1);
  color: #ffffff;
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  transition:
    background-color 0.18s ease,
    color 0.18s ease,
    transform 0.16s ease;
}

.tts-row__play:hover {
  background: rgba(255, 255, 255, 0.18);
}

.tts-row__play:active {
  transform: scale(0.97);
}

.tts-row.is-playing .tts-row__play {
  border-color: transparent;
  background: var(--accent);
  color: #1c1917;
}

.tts-row.is-loading .tts-row__play {
  opacity: 0.82;
}

.tts-empty {
  margin: 0;
  padding: 14px;
  border: 1px dashed rgba(255, 255, 255, 0.16);
  border-radius: 12px;
  color: rgba(255, 255, 255, 0.6);
  font-size: 12px;
  text-align: center;
}

.tts-hint {
  margin: 0;
  color: rgba(255, 255, 255, 0.5);
  font-size: 10.5px;
  line-height: 1.55;
}

.spin {
  animation: tts-spin 0.9s linear infinite;
}

@keyframes tts-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (max-width: 640px) {
  .tts-row {
    align-items: stretch;
    flex-direction: column;
  }

  .tts-row__play {
    align-self: flex-end;
  }

  .tts-list {
    max-height: 320px;
  }
}
</style>
