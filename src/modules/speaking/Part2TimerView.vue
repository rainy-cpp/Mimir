<script setup lang="ts">
/** 口语 Part 2 计时练习（1 分钟准备 + 2 分钟作答 + 离线转写指标）。 */
import { computed, onBeforeUnmount, ref } from 'vue'
import { LoaderCircle, Mic, Play, RotateCcw, Square } from 'lucide-vue-next'
import { transcribeAudioOffline } from '@/api/speaking'
import { useAppStore } from '@/stores/app'
import type { AsrResult } from '@/types/speaking'
import { VoiceRecorder } from '@/utils/audio_recorder'
import { errorMessage } from '@/utils/errors'

interface CueCard {
  id: string
  title: string
  bullets: string[]
}

const CUE_CARDS: CueCard[] = [
  {
    id: 'place',
    title: 'Describe a quiet place you like to go',
    bullets: ['Where it is', 'How you knew it', 'How often you go there', 'Why you like it'],
  },
  {
    id: 'skill',
    title: 'Describe a practical skill you learned',
    bullets: ['What the skill is', 'Who taught you', 'How long it took', 'Why it is useful'],
  },
  {
    id: 'change',
    title: 'Describe a positive change in your life',
    bullets: [
      'What the change was',
      'When it happened',
      'How it affected you',
      'How you feel about it',
    ],
  },
  {
    id: 'book',
    title: 'Describe an article or book you found helpful',
    bullets: ['What it was about', 'Where you read it', 'What you learned', 'Why you recommend it'],
  },
]

const emit = defineEmits<{ 'go-models': [] }>()
const app = useAppStore()

const selectedId = ref(CUE_CARDS[0]!.id)
const customTopic = ref('')
const notes = ref('')

type Phase = 'idle' | 'prep' | 'speak' | 'processing' | 'done'
const phase = ref<Phase>('idle')
const remainingSec = ref(60)
const result = ref<AsrResult | null>(null)
const errorText = ref('')

const recorder = new VoiceRecorder()
let timerId: ReturnType<typeof setInterval> | null = null

const activeCard = computed(() => CUE_CARDS.find((c) => c.id === selectedId.value) ?? CUE_CARDS[0]!)

const displayTopic = computed(() => customTopic.value.trim() || activeCard.value.title)

function formatClock(sec: number): string {
  const safe = Math.max(0, sec)
  const m = Math.floor(safe / 60)
  const s = safe % 60
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
}

function stopTimer(): void {
  if (timerId !== null) {
    clearInterval(timerId)
    timerId = null
  }
}

function startPrep(): void {
  stopTimer()
  result.value = null
  errorText.value = ''
  phase.value = 'prep'
  remainingSec.value = 60
  timerId = setInterval(() => {
    if (remainingSec.value <= 1) {
      stopTimer()
      void startSpeaking()
      return
    }
    remainingSec.value -= 1
  }, 1000)
}

async function startSpeaking(): Promise<void> {
  stopTimer()
  errorText.value = ''
  try {
    await recorder.start()
  } catch (err) {
    errorText.value = errorMessage(err, '无法启动录音')
    phase.value = 'idle'
    return
  }
  phase.value = 'speak'
  remainingSec.value = 120
  timerId = setInterval(() => {
    if (remainingSec.value <= 1) {
      void finishSpeaking()
      return
    }
    remainingSec.value -= 1
  }, 1000)
}

async function finishSpeaking(): Promise<void> {
  if (phase.value !== 'speak') return
  stopTimer()
  phase.value = 'processing'
  try {
    const audio = await recorder.stop()
    if (audio.durationSec < 0.5) {
      errorText.value = '录音时间过短'
      phase.value = 'idle'
      return
    }
    const asr = await transcribeAudioOffline(Array.from(audio.wavBytes))
    result.value = asr
    phase.value = 'done'
  } catch (err) {
    const msg = errorMessage(err, '离线语音识别失败')
    errorText.value = msg
    phase.value = 'idle'
    app.toast('error', msg)
  }
}

function resetAll(): void {
  stopTimer()
  recorder.cancel()
  phase.value = 'idle'
  remainingSec.value = 60
  result.value = null
  errorText.value = ''
}

function selectCueCard(id: string): void {
  selectedId.value = id
  customTopic.value = ''
}

onBeforeUnmount(() => {
  stopTimer()
  recorder.dispose()
})
</script>

<template>
  <section class="paper-card part2-card">
    <div class="part2-top">
      <div class="part2-pills">
        <button
          v-for="card in CUE_CARDS"
          :key="card.id"
          type="button"
          class="part2-pill ui-interactive"
          :class="{ 'is-active': selectedId === card.id && !customTopic.trim() }"
          :disabled="phase === 'speak' || phase === 'processing'"
          @click="selectCueCard(card.id)"
        >
          {{ card.title }}
        </button>
      </div>
      <input
        v-model="customTopic"
        type="text"
        class="field-input part2-custom"
        placeholder="或输入自定义 Part 2 题目…"
        :disabled="phase === 'speak' || phase === 'processing'"
      />
    </div>

    <div class="part2-grid">
      <div class="part2-cue">
        <h3 class="part2-cue__title">{{ displayTopic }}</h3>
        <ul v-if="!customTopic.trim()" class="part2-cue__list">
          <li v-for="b in activeCard.bullets" :key="b">{{ b }}</li>
        </ul>
      </div>

      <div class="part2-notes">
        <textarea
          v-model="notes"
          class="field-input part2-notes__area"
          rows="5"
          placeholder="准备提纲（关键词）…"
        ></textarea>
      </div>
    </div>

    <div class="part2-controls">
      <span class="part2-clock tabular-nums">
        {{ phase === 'prep' ? '准备' : phase === 'speak' ? '作答' : '计时' }}
        <strong>{{ formatClock(remainingSec) }}</strong>
      </span>

      <div class="part2-btns">
        <button
          v-if="phase === 'idle' || phase === 'done'"
          type="button"
          class="btn btn-secondary btn-sm"
          @click="startPrep"
        >
          <Play :size="14" aria-hidden="true" />
          1 分钟准备
        </button>
        <button
          v-if="phase === 'idle' || phase === 'prep' || phase === 'done'"
          type="button"
          class="btn btn-primary btn-sm"
          @click="startSpeaking"
        >
          <Mic :size="14" aria-hidden="true" />
          开始 2 分钟作答
        </button>
        <button
          v-if="phase === 'speak'"
          type="button"
          class="btn btn-danger btn-sm"
          @click="finishSpeaking"
        >
          <Square :size="13" aria-hidden="true" />
          结束录音
        </button>
        <span v-if="phase === 'processing'" class="part2-busy">
          <LoaderCircle :size="14" class="animate-spin" aria-hidden="true" />
          识别中…
        </span>
        <button
          v-if="phase !== 'idle' && phase !== 'processing'"
          type="button"
          class="btn btn-ghost btn-sm"
          @click="resetAll"
        >
          <RotateCcw :size="13" aria-hidden="true" />
          重置
        </button>
      </div>
    </div>

    <div v-if="errorText" class="inline-alert inline-alert--error" role="alert">
      <p class="inline-alert__body">{{ errorText }}</p>
      <button type="button" class="inline-alert__action" @click="emit('go-models')">
        模型设置
      </button>
    </div>

    <div v-if="result" class="part2-result">
      <div class="part2-stats tabular-nums">
        <span>时长 {{ result.metrics.durationSec.toFixed(1) }}s</span>
        <span>词数 {{ result.metrics.wordCount }}</span>
        <span>语速 {{ Math.round(result.metrics.wpm) }} WPM</span>
        <span>最长停顿 {{ result.metrics.maxPauseSec.toFixed(1) }}s</span>
        <span>口头禅 {{ result.metrics.fillerCount }}</span>
      </div>
      <p class="part2-transcript">{{ result.transcript }}</p>
    </div>
  </section>
</template>

<style scoped>
.part2-card {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px 18px;
}

.part2-top {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.part2-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.part2-pill {
  padding: 5px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
}

.part2-pill.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
  font-weight: 600;
}

.part2-custom {
  padding: 7px 12px;
  font-size: 13px;
}

.part2-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
  gap: 12px;
}

.part2-cue {
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-canvas);
}

.part2-cue__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
}

.part2-cue__list {
  margin-top: 8px;
  padding-left: 16px;
  list-style: disc;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.65;
}

.part2-notes__area {
  height: 100%;
  resize: vertical;
  font-size: 13px;
}

.part2-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.part2-clock {
  display: inline-flex;
  align-items: baseline;
  gap: 8px;
  color: var(--text-muted);
  font-size: 12.5px;
}

.part2-clock strong {
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 700;
}

.part2-btns {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.part2-busy {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
  font-size: 12.5px;
}

.part2-result {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-canvas);
}

.part2-stats {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.part2-transcript {
  color: var(--text-primary);
  font-size: 13.5px;
  line-height: 1.7;
  white-space: pre-wrap;
}
</style>
