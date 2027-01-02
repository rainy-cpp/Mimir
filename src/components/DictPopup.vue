<script setup lang="ts">
/**
 * 错词词典弹窗：本地 ECDICT 查询 + 英音播放（优先本地缓存，否则 TTS）+ 加入 FSRS。
 * 未收录（DICT_NOT_FOUND）时仍可试听发音并加入错词本。
 */
import { computed, nextTick, ref, watch } from 'vue'
import {
  AlertCircle,
  BookmarkPlus,
  Check,
  LoaderCircle,
  Pause,
  RefreshCw,
  Search,
  Volume2,
} from 'lucide-vue-next'
import BaseModal from './BaseModal.vue'
import { lookupWord } from '@/api/dict'
import { addMistakeToFsrs } from '@/api/review'
import { synthesizeSpeech } from '@/api/tts'
import { toAudioUrl } from '@/api/audio'
import { useAppStore } from '@/stores/app'
import { errorMessage, isDictNotFound } from '@/utils/errors'
import type { WordEntry } from '@/types/core'

const props = withDefaults(
  defineProps<{
    open: boolean
    word: string
    sentenceId: string
    errorType: string
    added?: boolean
  }>(),
  { added: false },
)

const emit = defineEmits<{
  close: []
  added: [word: string]
}>()

const app = useAppStore()

type LookupStatus = 'idle' | 'loading' | 'ready' | 'not-found' | 'error'

const status = ref<LookupStatus>('idle')
const entry = ref<WordEntry | null>(null)
const lookupError = ref('')
const addedLocal = ref(false)
const adding = ref(false)
const addError = ref('')
const synthLoading = ref(false)
const synthPath = ref('')
const localAudioFailed = ref(false)
const audioPlaying = ref(false)
const audioError = ref('')
const audioEl = ref<HTMLAudioElement | null>(null)

let lookupSequence = 0
let synthSequence = 0

const queryWord = computed(() => props.word.trim())
const displayWord = computed(() => entry.value?.word?.trim() || queryWord.value || '单词')
const isAdded = computed(() => props.added || addedLocal.value)
const canAdd = computed(() => status.value === 'ready' || status.value === 'not-found')

const audioSrc = computed(() => {
  if (synthPath.value) return toAudioUrl(synthPath.value)
  if (entry.value?.audioLocalPath && !localAudioFailed.value) {
    return toAudioUrl(entry.value.audioLocalPath)
  }
  return ''
})

function formatPhonetic(raw: string | undefined | null): string {
  const text = (raw ?? '').trim()
  if (!text) return ''
  const inner = text.replace(/^\/+|\/+$/g, '')
  return inner ? `/${inner}/` : ''
}

const phoneticUk = computed(() => formatPhonetic(entry.value?.phoneticUk))
const phoneticUs = computed(() => formatPhonetic(entry.value?.phoneticUs))

function resetAudioState(): void {
  synthSequence += 1
  const el = audioEl.value
  if (el) {
    try {
      el.pause()
      el.currentTime = 0
    } catch {
      /* ignore */
    }
  }
  audioPlaying.value = false
  synthLoading.value = false
  synthPath.value = ''
  localAudioFailed.value = false
  audioError.value = ''
}

async function startLookup(): Promise<void> {
  const word = queryWord.value
  const sequence = ++lookupSequence
  resetAudioState()
  entry.value = null
  lookupError.value = ''
  addError.value = ''
  adding.value = false
  addedLocal.value = false
  if (!word) {
    status.value = 'idle'
    return
  }
  status.value = 'loading'
  try {
    const result = await lookupWord(word)
    if (sequence !== lookupSequence) return
    entry.value = result
    status.value = 'ready'
  } catch (error) {
    if (sequence !== lookupSequence) return
    if (isDictNotFound(error)) {
      status.value = 'not-found'
      return
    }
    lookupError.value = errorMessage(error)
    status.value = 'error'
  }
}

function resetAll(): void {
  lookupSequence += 1
  resetAudioState()
  entry.value = null
  lookupError.value = ''
  addError.value = ''
  adding.value = false
  addedLocal.value = false
  status.value = 'idle'
}

function close(): void {
  emit('close')
}

function onAudioError(): void {
  audioPlaying.value = false
  audioError.value = '发音无法播放，请再点一次喇叭重试。'
  if (synthPath.value) {
    synthPath.value = ''
  } else if (entry.value?.audioLocalPath) {
    localAudioFailed.value = true
  }
}

async function playElement(): Promise<void> {
  const el = audioEl.value
  if (!el) return
  if (el.ended) {
    try {
      el.currentTime = 0
    } catch {
      /* ignore */
    }
  }
  try {
    await el.play()
  } catch (error) {
    const name = error instanceof Error ? error.name : ''
    if (name === 'AbortError') return
    audioPlaying.value = false
    if (name === 'NotAllowedError') {
      audioError.value = '浏览器阻止了播放，请再点一次喇叭。'
    } else {
      audioError.value = '发音无法播放，请再点一次喇叭重试。'
    }
  }
}

async function togglePronunciation(): Promise<void> {
  if (synthLoading.value) return
  audioError.value = ''
  const el = audioEl.value
  if (audioPlaying.value) {
    el?.pause()
    return
  }
  if (audioSrc.value) {
    await playElement()
    return
  }
  const word = queryWord.value
  if (!word) return
  const sequence = ++synthSequence
  synthLoading.value = true
  try {
    const result = await synthesizeSpeech(word, null, 1.0)
    if (sequence !== synthSequence) return
    synthLoading.value = false
    synthPath.value = result.audioLocalPath
    await nextTick()
    if (sequence !== synthSequence) return
    await playElement()
  } catch (error) {
    if (sequence !== synthSequence) return
    synthLoading.value = false
    audioError.value = `发音暂不可用：${errorMessage(error)}`
  }
}

async function addToReview(): Promise<void> {
  if (isAdded.value || adding.value) return
  const word = queryWord.value || displayWord.value
  if (!word) return
  adding.value = true
  addError.value = ''
  try {
    await addMistakeToFsrs(word, props.sentenceId, props.errorType || 'spelling_error')
    addedLocal.value = true
    emit('added', word)
  } catch (error) {
    addError.value = `加入错词本失败：${errorMessage(error)}`
    app.toast('error', addError.value)
  } finally {
    adding.value = false
  }
}

watch(
  () => [props.open, queryWord.value] as const,
  ([open]) => {
    if (open) void startLookup()
    else resetAll()
  },
  { immediate: true },
)
</script>

<template>
  <BaseModal :open="open" :title="displayWord" size="md" @close="close">
    <!-- loading -->
    <div v-if="status === 'loading'" class="dict-loading" aria-live="polite">
      <div class="dict-loading__row">
        <div class="skeleton" style="width: 42%; height: 22px"></div>
        <div class="skeleton" style="width: 88px; height: 40px; border-radius: 999px"></div>
      </div>
      <div
        class="skeleton"
        style="width: 100%; height: 118px; margin-top: 18px; border-radius: 16px"
      ></div>
      <p class="dict-loading__text">
        <LoaderCircle :size="14" class="animate-spin" aria-hidden="true" />
        正在查询本地词典，并准备英音缓存…
      </p>
    </div>

    <!-- lookup error (non DICT_NOT_FOUND) -->
    <div v-else-if="status === 'error'" class="dict-error" role="alert">
      <div class="dict-error__icon">
        <AlertCircle :size="22" :stroke-width="1.9" aria-hidden="true" />
      </div>
      <div class="min-w-0 flex-1">
        <p class="dict-error__title">词典查询失败</p>
        <p class="dict-error__text text-pretty">{{ lookupError }}</p>
        <button type="button" class="btn btn-secondary btn-sm mt-3" @click="startLookup">
          <RefreshCw :size="14" aria-hidden="true" />
          重试
        </button>
      </div>
    </div>

    <template v-else-if="status === 'ready' || status === 'not-found'">
      <div class="dict-meta">
        <div class="phonetics">
          <span v-if="phoneticUk" class="phonetic">
            <span class="phonetic__tag">UK</span>{{ phoneticUk }}
          </span>
          <span v-if="phoneticUs" class="phonetic">
            <span class="phonetic__tag">US</span>{{ phoneticUs }}
          </span>
          <span v-if="!phoneticUk && !phoneticUs" class="phonetic phonetic--empty">
            点击右侧喇叭，听一听这个词的英音
          </span>
        </div>
        <button
          type="button"
          class="dict-speak"
          :class="{ 'is-playing': audioPlaying }"
          :aria-label="audioPlaying ? '暂停发音' : '播放英音'"
          :aria-pressed="audioPlaying"
          :disabled="synthLoading"
          data-testid="dict-speak"
          @click="togglePronunciation"
        >
          <LoaderCircle v-if="synthLoading" :size="16" class="animate-spin" aria-hidden="true" />
          <Pause v-else-if="audioPlaying" :size="16" fill="currentColor" aria-hidden="true" />
          <Volume2 v-else :size="16" :stroke-width="2" aria-hidden="true" />
          <span>{{ synthLoading ? '生成发音…' : audioPlaying ? '暂停' : '英音' }}</span>
        </button>
      </div>

      <div v-if="status === 'not-found'" class="dict-notfound">
        <span class="dict-notfound__icon">
          <Search :size="17" :stroke-width="1.9" aria-hidden="true" />
        </span>
        <div class="min-w-0">
          <p class="dict-notfound__title">本地词典暂未收录「{{ queryWord }}」</p>
          <p class="dict-notfound__desc text-pretty">
            你仍然可以试听发音，或把它加入错词本——稍后在复习里再遇见它。
          </p>
        </div>
      </div>

      <div v-else class="dict-translation">
        <p class="dict-section-label">释义 <span>MEANING</span></p>
        <div class="dict-translation__body scroll-soft">
          {{ entry?.translation || '暂无中文释义' }}
        </div>
      </div>

      <p v-if="audioError" class="dict-alert" role="alert">
        <AlertCircle :size="14" aria-hidden="true" />
        <span>{{ audioError }}</span>
      </p>
      <p v-if="addError" class="dict-alert" role="alert">
        <AlertCircle :size="14" aria-hidden="true" />
        <span>{{ addError }}</span>
      </p>
    </template>

    <audio
      ref="audioEl"
      class="dict-audio"
      :src="audioSrc || undefined"
      preload="metadata"
      aria-hidden="true"
      tabindex="-1"
      @play="audioPlaying = true"
      @pause="audioPlaying = false"
      @ended="audioPlaying = false"
      @error="onAudioError"
    ></audio>

    <template #footer>
      <button type="button" class="btn btn-secondary" @click="close">关闭</button>
      <button
        v-if="canAdd"
        type="button"
        class="btn btn-primary dict-add"
        :class="{ 'dict-add--done': isAdded }"
        :disabled="adding || isAdded"
        data-testid="dict-add"
        @click="addToReview"
      >
        <LoaderCircle v-if="adding" :size="15" class="animate-spin" aria-hidden="true" />
        <Check v-else-if="isAdded" :size="15" :stroke-width="2.6" aria-hidden="true" />
        <BookmarkPlus v-else :size="15" :stroke-width="2" aria-hidden="true" />
        {{ adding ? '加入中…' : isAdded ? '已加入复习队列' : '加入错词本' }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.dict-loading__row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
}

.dict-loading__text {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  margin-top: 16px;
  color: var(--text-secondary);
  font-size: 12px;
}

.dict-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
}

.phonetics {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 14px;
  min-width: 0;
}

.phonetic {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 500;
  letter-spacing: 0.01em;
  overflow-wrap: anywhere;
}

.phonetic__tag {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 18px;
  padding: 0 5px;
  border-radius: 5px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 800;
  letter-spacing: 0.08em;
  line-height: 1;
}

.phonetic--empty {
  color: var(--text-secondary);
  font-size: 12px;
}

.dict-speak {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 7px;
  min-height: 40px;
  padding: 8px 15px;
  border-radius: 999px;
  background: var(--accent);
  color: #ffffff;
  font-size: 12px;
  font-weight: 700;
  line-height: 1;
  transition:
    background-color 0.14s ease,
    opacity 0.14s ease;
}

.dict-speak:hover:not(:disabled) {
  background: var(--accent);
}

.dict-speak:active:not(:disabled) {
  transform: scale(0.97);
}

.dict-speak.is-playing {
  background: var(--accent);
}

.dict-speak:disabled {
  opacity: 0.7;
}

.dict-translation {
  margin-top: 17px;
}

.dict-section-label {
  display: flex;
  align-items: baseline;
  gap: 7px;
  color: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.12em;
}

.dict-section-label span {
  color: var(--text-muted);
  font-size: 8.5px;
  letter-spacing: 0.2em;
}

.dict-translation__body {
  margin-top: 8px;
  max-height: 210px;
  padding: 14px 16px;
  overflow-y: auto;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-sidebar);
  color: var(--sem-ok);
  font-size: 14px;
  line-height: 1.9;
  white-space: pre-line;
  overflow-wrap: anywhere;
}

.dict-notfound {
  display: flex;
  align-items: flex-start;
  gap: 11px;
  margin-top: 16px;
  padding: 14px 15px;
  border: 1px dashed rgba(200, 77, 53, 0.3);
  border-radius: 16px;
  background: #fff7f3;
}

.dict-notfound__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--accent);
}

.dict-notfound__title {
  color: var(--sem-err);
  font-size: 13.5px;
  font-weight: 700;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.dict-notfound__desc {
  margin-top: 4px;
  color: rgba(126, 58, 46, 0.72);
  font-size: 12px;
  line-height: 1.7;
}

.dict-error {
  display: flex;
  align-items: flex-start;
  gap: 12px;
}

.dict-error__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 44px;
  height: 44px;
  border-radius: 14px;
  background: #fff0ea;
  color: var(--accent);
}

.dict-error__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 700;
}

.dict-error__text {
  margin-top: 4px;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}

.dict-alert {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  margin-top: 12px;
  padding: 9px 11px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 11px;
  background: #fff7f3;
  color: var(--accent);
  font-size: 12px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.dict-audio {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  opacity: 0;
  pointer-events: none;
}

.dict-add {
  flex: 1 1 auto;
}

.dict-add--done:disabled,
.dict-add--done {
  border: 1px solid #b7d9c9;
  background: #edf5f0;
  color: var(--sem-ok);
  box-shadow: none;
  opacity: 1;
}

@media (max-width: 639px) {
  .dict-speak {
    min-height: 44px;
  }
  .dict-footer {
    width: 100%;
  }
}
</style>
