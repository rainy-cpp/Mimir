<script setup lang="ts">
/**
 * 模式 1：单词抽查（Anki 听写）
 * - 双入口共用：承接短文记忆跳转来的本篇队列，也支持直接刷今日到期全局 `fsrs_due` 队列；
 * - 队列使用 shallowRef，零毛玻璃、纯色扁平卡片；
 * - 正面：进度计数（含回炉微标）、自动播音（Ctrl+R / F1 重播）、可折叠原文挖空例句、
 *   Tab 渐进提示（① 中文释义 → ② 首字母与词长）、单个干净输入框 + Enter 提交判分；
 * - 背面：逐字母红绿 Diff、完整高亮原文例句、音标/释义/原形词形提示、1~4 评分键（高亮建议档位，Enter 确认并切下一张）；
 * - 切词与卸载时立即停止 Audio 并调用 cancelTask 取消在途 TTS 合成请求。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  ArrowLeft,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  HelpCircle,
  LoaderCircle,
  RotateCcw,
  Volume2,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { cancelTask } from '@/api/dev'
import { markReviewCardKnown } from '@/api/review'
import {
  buildVocabDictationQueue,
  getWordTtsAudio,
  submitVocabDictation,
  togglePassageTargetMastered,
  type DictationCard,
  type DictationOutcome,
  type DictationSource,
  type VocabPassageSummary,
} from '@/api/vocab'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'
import { formatNextReviewToast } from '@/utils/format'
import { readStorage, writeStorage } from '@/utils/storage'

const BATCH_STORAGE_KEY = 'mimir:dictation-batch:v1'
const GROUP_SIZE_OPTIONS = [
  { value: 10, label: '10 词/组' },
  { value: 20, label: '20 词/组' },
  { value: 30, label: '30 词/组' },
  { value: 0, label: '全部' },
] as const
const GROUP_COUNT_OPTIONS = [1, 2, 3, 5] as const

function loadBatchPrefs(): { groupSize: number; groupCount: number; newRatioPct: number } {
  const raw = readStorage(BATCH_STORAGE_KEY)
  if (!raw) return { groupSize: 20, groupCount: 1, newRatioPct: 70 }
  try {
    const parsed = JSON.parse(raw) as Partial<{
      groupSize: number
      groupCount: number
      newRatioPct: number
    }>
    const groupSize = [0, 10, 20, 30].includes(Number(parsed.groupSize))
      ? Number(parsed.groupSize)
      : 20
    const groupCount = [1, 2, 3, 5].includes(Number(parsed.groupCount))
      ? Number(parsed.groupCount)
      : 1
    const newRatioPct =
      typeof parsed.newRatioPct === 'number' && Number.isFinite(parsed.newRatioPct)
        ? Math.min(100, Math.max(0, Math.round(parsed.newRatioPct)))
        : 70
    return { groupSize, groupCount, newRatioPct }
  } catch {
    return { groupSize: 20, groupCount: 1, newRatioPct: 70 }
  }
}

const DICTATION_TTS_TASK_ID = 'vocab_dictation_tts'

interface QueueEntry {
  uid: string
  card: DictationCard
  isRequeue: boolean
  /** 模糊 (2) 末尾免费再过一眼，确认时不重复写 review_logs。 */
  isFreeRecheck: boolean
}

const props = withDefaults(
  defineProps<{
    source: DictationSource
    passages: VocabPassageSummary[]
    embedded?: boolean
  }>(),
  { embedded: false },
)

const emit = defineEmits<{
  back: []
  changeDueChapter: [chapter: string | null]
  completed: []
}>()

const app = useAppStore()

const queue = shallowRef<QueueEntry[]>([])
const currentIndex = ref(0)
const loading = ref(false)
const error = ref('')

// 分组与新旧比例配置
const initialBatch = loadBatchPrefs()
const groupSize = ref<number>(initialBatch.groupSize)
const groupCount = ref<number>(initialBatch.groupCount)
const newRatioPct = ref<number>(initialBatch.newRatioPct)
const currentGroup = ref<number>(1)
const seenCardKeys = ref<string[]>([])
const hasMoreGroups = computed(() => groupSize.value > 0 && currentGroup.value < groupCount.value)
const currentQueueTagLabel = computed(() => {
  const tag = currentCard.value?.queueTag
  if (tag === 'review_wrong') return '错词复习'
  if (tag === 'new') return '新词'
  if (tag === 'review') return '复习'
  return ''
})

function saveBatchPrefs(): void {
  writeStorage(
    BATCH_STORAGE_KEY,
    JSON.stringify({
      groupSize: groupSize.value,
      groupCount: groupCount.value,
      newRatioPct: newRatioPct.value,
    }),
  )
}

function buildEffectiveSource(excludeKeys: string[]): DictationSource {
  const effectiveSize = groupSize.value > 0 ? groupSize.value : null
  const ratio = newRatioPct.value
  if (props.source.kind === 'passage') {
    return {
      ...props.source,
      groupSize: effectiveSize,
      newRatioPct: ratio,
      excludeKeys,
    }
  }
  return {
    ...props.source,
    limit: effectiveSize ? Math.max(effectiveSize * 3, 120) : (props.source.limit ?? 100),
    groupSize: effectiveSize,
    newRatioPct: ratio,
    excludeKeys,
  }
}

// 卡片正面状态
const inputRef = ref<HTMLInputElement | null>(null)
const userInput = ref('')
const hintsUsed = ref(0)
const showCloze = ref(true)
const submitting = ref(false)

// 卡片背面状态
const flipped = ref(false)
const currentOutcome = ref<DictationOutcome | null>(null)
const selectedRating = ref<1 | 2 | 3>(3)
const committing = ref(false)

// 本轮统计
const completedCount = ref(0)
const exactFirstTryCount = ref(0)
const requeuedTotal = ref(0)

// 音频状态
const playingAudio = ref(false)
let activeAudio: HTMLAudioElement | null = null
let audioSeq = 0
let loadSeq = 0
let requeueSeq = 0

const RATINGS: Array<{ value: 1 | 2 | 3; label: string; key: string; tone: string }> = [
  { value: 1, label: '遗忘', key: '1', tone: 'again' },
  { value: 2, label: '模糊', key: '2', tone: 'hard' },
  { value: 3, label: '掌握', key: '3', tone: 'good' },
]

const chapters = computed(() => {
  const seen = new Set<string>()
  const out: string[] = []
  for (const p of props.passages) {
    if (p.chapter && !seen.has(p.chapter)) {
      seen.add(p.chapter)
      out.push(p.chapter)
    }
  }
  return out
})

const currentEntry = computed<QueueEntry | null>(() => queue.value[currentIndex.value] ?? null)
const currentCard = computed<DictationCard | null>(() => currentEntry.value?.card ?? null)
const isFinished = computed(
  () =>
    !loading.value &&
    !error.value &&
    queue.value.length > 0 &&
    currentIndex.value >= queue.value.length,
)

const firstLetterMask = computed(() => {
  const surface = currentCard.value?.surface ?? ''
  if (!surface) return ''
  const parts = surface.split(/\s+/).map((word) => {
    const chars = Array.from(word)
    if (chars.length <= 1) return word
    return `${chars[0]} ${'_ '.repeat(chars.length - 1).trim()} (${chars.length})`
  })
  return parts.join('   ')
})

/** 将完整原文例句安全切分为「前缀 / 目标词 / 后缀」（零 v-html）。 */
const highlightedSentenceParts = computed(() => {
  const card = currentCard.value
  if (!card || !card.contextSentence) return null
  const sentence = card.contextSentence
  const surface = card.surface
  const idx = sentence.toLowerCase().indexOf(surface.toLowerCase())
  if (idx < 0) {
    return { before: sentence, match: '', after: '' }
  }
  return {
    before: sentence.slice(0, idx),
    match: sentence.slice(idx, idx + surface.length),
    after: sentence.slice(idx + surface.length),
  }
})

const gradeBannerText = computed(() => {
  const outcome = currentOutcome.value
  const card = currentCard.value
  if (!outcome || !card) return ''
  switch (outcome.grade) {
    case 'exact':
      return hintsUsed.value === 0
        ? '拼写完全正确'
        : `拼写正确（使用了 ${hintsUsed.value} 次提示，本轮队尾再确认一遍）`
    case 'lemma_only':
      return `已拼出词典原形，原文词形为「${card.surface}」（已自动加入本轮队尾回炉）`
    case 'minor_typo':
      return '仅差 1 个字母，已高亮差异并加入本轮队尾重测'
    default:
      return '拼写有误，已加入本轮队尾回炉重测'
  }
})

function stopAudioAndCancel(): void {
  audioSeq += 1
  playingAudio.value = false
  if (activeAudio) {
    const a = activeAudio
    activeAudio = null
    a.onended = null
    a.onerror = null
    try {
      a.pause()
      a.removeAttribute('src')
    } catch {
      /* 忽略停止播放异常 */
    }
  }
  void cancelTask(DICTATION_TTS_TASK_ID).catch(() => {})
}

async function playCurrentWord(): Promise<void> {
  const card = currentCard.value
  if (!card) return
  stopAudioAndCancel()
  const seq = ++audioSeq
  playingAudio.value = true
  try {
    const path = await getWordTtsAudio(card.surface, null, DICTATION_TTS_TASK_ID)
    if (seq !== audioSeq) return
    const url = toAudioUrl(path)
    if (!url) throw new Error('音频路径为空')
    const audio = new Audio(url)
    activeAudio = audio
    audio.onended = () => {
      if (activeAudio === audio) {
        activeAudio = null
        playingAudio.value = false
      }
    }
    audio.onerror = () => {
      if (activeAudio === audio) {
        activeAudio = null
        playingAudio.value = false
      }
    }
    await audio.play()
  } catch (err) {
    if (seq !== audioSeq) return
    playingAudio.value = false
    const msg = errorMessage(err, '')
    if (!msg.includes('TASK_CANCELLED')) {
      app.toast('error', `发音不可用：${msg || 'TTS 合成失败'}`)
    }
  }
}

async function loadQueue(opts?: { keepRound?: boolean }): Promise<void> {
  stopAudioAndCancel()
  const seq = ++loadSeq
  loading.value = true
  error.value = ''
  queue.value = []
  currentIndex.value = 0
  completedCount.value = 0
  exactFirstTryCount.value = 0
  requeuedTotal.value = 0
  if (!opts?.keepRound) {
    currentGroup.value = 1
    seenCardKeys.value = []
  }
  resetCardState()

  try {
    const excludeKeys = opts?.keepRound ? seenCardKeys.value : []
    const cards = await buildVocabDictationQueue(buildEffectiveSource(excludeKeys))
    if (seq !== loadSeq) return
    seenCardKeys.value = [...excludeKeys, ...cards.map((c) => c.cardKey)]
    queue.value = cards.map((card, idx) => ({
      uid: `${card.cardKey}_g${currentGroup.value}_${idx}`,
      card,
      isRequeue: false,
      isFreeRecheck: false,
    }))
    await nextTick()
    if (cards.length > 0) {
      inputRef.value?.focus()
      void playCurrentWord()
    }
  } catch (err) {
    if (seq !== loadSeq) return
    error.value = errorMessage(err, '构建听写队列失败')
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

function applyBatchSettings(): void {
  saveBatchPrefs()
  void loadQueue({ keepRound: false })
}

function startNextGroup(): void {
  if (!hasMoreGroups.value) return
  currentGroup.value += 1
  void loadQueue({ keepRound: true })
}

function resetCardState(): void {
  userInput.value = ''
  hintsUsed.value = 0
  flipped.value = false
  currentOutcome.value = null
  selectedRating.value = 3
}

function revealNextHint(): void {
  if (flipped.value) return
  if (hintsUsed.value < 2) {
    hintsUsed.value += 1
  }
}

async function handleCheckInput(): Promise<void> {
  const card = currentCard.value
  if (!card || flipped.value || submitting.value) return
  submitting.value = true
  try {
    const res = await submitVocabDictation({
      targetId: card.targetId,
      fsrsCardId: card.fsrsCardId,
      expectedSurface: card.surface,
      lemma: card.lemma,
      userInput: userInput.value,
      hintsUsed: hintsUsed.value,
      commitFsrs: false,
    })
    currentOutcome.value = res.outcome
    selectedRating.value = (res.outcome.suggestedRating >= 3 ? 3 : res.outcome.suggestedRating) as
      1 | 2 | 3
    flipped.value = true
  } catch (err) {
    app.toast('error', errorMessage(err, '判分失败'))
  } finally {
    submitting.value = false
  }
}

async function handleConfirmRating(rating: 1 | 2 | 3): Promise<void> {
  const entry = currentEntry.value
  const card = currentCard.value
  const outcome = currentOutcome.value
  if (!entry || !card || !outcome || committing.value) return

  committing.value = true
  try {
    // 若当前属于「模糊」触发的末尾免费再过一眼，不重复写入 review_logs
    const shouldCommit = !entry.isFreeRecheck
    const res = shouldCommit
      ? await submitVocabDictation({
          targetId: card.targetId,
          fsrsCardId: card.fsrsCardId,
          expectedSurface: card.surface,
          lemma: card.lemma,
          userInput: userInput.value,
          hintsUsed: hintsUsed.value,
          ratingOverride: rating,
          commitFsrs: true,
        })
      : null

    completedCount.value += 1
    if (!entry.isRequeue && outcome.grade === 'exact' && hintsUsed.value === 0) {
      exactFirstTryCount.value += 1
    }

    // 遗忘 (1) -> 强制追加至本轮队尾回炉；模糊 (2) -> 末尾免费再过一眼（不重复写日志）
    const shouldRequeueForgot = rating === 1
    const shouldFreeRecheckFuzzy = rating === 2 && !entry.isFreeRecheck
    if (shouldRequeueForgot || shouldFreeRecheckFuzzy) {
      requeueSeq += 1
      requeuedTotal.value += 1
      queue.value = [
        ...queue.value,
        {
          uid: `${card.cardKey}_re_${requeueSeq}`,
          card: {
            ...card,
            fsrsCardId: res?.fsrsCardId ?? card.fsrsCardId,
            lastGrade: outcome.grade,
          },
          isRequeue: true,
          isFreeRecheck: shouldFreeRecheckFuzzy,
        },
      ]
    }

    if (res?.nextDueAt && !shouldRequeueForgot && !shouldFreeRecheckFuzzy) {
      const toastText = formatNextReviewToast(res.nextDueAt, Date.now())
      if (toastText) app.toast('info', toastText)
    }

    stopAudioAndCancel()
    currentIndex.value += 1
    resetCardState()

    if (currentIndex.value >= queue.value.length) {
      emit('completed')
    } else {
      await nextTick()
      inputRef.value?.focus()
      void playCurrentWord()
    }
  } catch (err) {
    app.toast('error', errorMessage(err, '保存听写评分失败'))
  } finally {
    committing.value = false
  }
}

async function handleMarkKnownAndSkip(): Promise<void> {
  const entry = currentEntry.value
  const card = currentCard.value
  if (!entry || !card || committing.value) return
  committing.value = true
  try {
    if (!entry.isFreeRecheck) {
      if (card.targetId != null) {
        await togglePassageTargetMastered(card.targetId, true)
      }
      if (card.fsrsCardId) {
        await markReviewCardKnown(card.fsrsCardId)
      }
    }
    app.toast('success', '已标熟并移出本轮队列')
    stopAudioAndCancel()
    currentIndex.value += 1
    resetCardState()
    if (currentIndex.value >= queue.value.length) {
      emit('completed')
    } else {
      await nextTick()
      inputRef.value?.focus()
      void playCurrentWord()
    }
  } catch (err) {
    app.toast('error', errorMessage(err, '标熟跳过失败'))
  } finally {
    committing.value = false
  }
}

function handleKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.metaKey) return

  // Ctrl+R 或 F1：重播当前单词发音
  if (
    (event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'r') ||
    event.key === 'F1'
  ) {
    event.preventDefault()
    void playCurrentWord()
    return
  }

  // 卡片正面：Tab 渐进唤出提示
  if (!flipped.value && event.key === 'Tab') {
    event.preventDefault()
    revealNextHint()
    return
  }

  // 卡片背面：1/2/3 快捷评分，Enter 确认当前建议档位
  if (flipped.value && !committing.value) {
    if (event.key === '1' || event.key === '2' || event.key === '3') {
      event.preventDefault()
      const rating = Number(event.key) as 1 | 2 | 3
      selectedRating.value = rating
      void handleConfirmRating(rating)
      return
    }
    if (event.key === 'Enter') {
      event.preventDefault()
      void handleConfirmRating(selectedRating.value)
    }
  }
}

function handleDueChapterChange(event: Event): void {
  const val = (event.target as HTMLSelectElement).value
  emit('changeDueChapter', val || null)
}

watch(
  () => JSON.stringify(props.source),
  () => {
    void loadQueue()
  },
  { immediate: true },
)

onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
})

onBeforeUnmount(() => {
  loadSeq += 1
  window.removeEventListener('keydown', handleKeydown)
  stopAudioAndCancel()
})
</script>

<template>
  <section class="dictation" aria-label="Anki 听写抽查">
    <header class="dict-bar">
      <div class="dict-bar__left">
        <button v-if="!embedded" type="button" class="dict-btn" @click="emit('back')">
          <ArrowLeft :size="14" :stroke-width="2" aria-hidden="true" />
          <span>返回章节列表</span>
        </button>
        <span class="dict-mode-pill">
          {{ source.kind === 'passage' ? '本篇抽查队列' : 'FSRS 到期听写' }}
        </span>
        <select
          v-if="source.kind === 'fsrs_due' && chapters.length > 0"
          class="dict-select"
          :value="source.chapter ?? ''"
          aria-label="按章节筛选到期词"
          @change="handleDueChapterChange"
        >
          <option value="">全部章节到期词</option>
          <option v-for="c in chapters" :key="c" :value="c">{{ c.replace('_', ' · ') }}</option>
        </select>
      </div>

      <div v-if="queue.length > 0 && !isFinished" class="dict-progress tabular-nums">
        <span v-if="groupSize > 0 && groupCount > 1" class="dict-group-pill">
          第 {{ currentGroup }} / {{ groupCount }} 组
        </span>
        <span>{{ Math.min(currentIndex + 1, queue.length) }} / {{ queue.length }}</span>
        <span v-if="currentEntry?.isFreeRecheck" class="requeue-badge">末尾免费复查</span>
        <span v-else-if="currentEntry?.isRequeue" class="requeue-badge">回炉重测</span>
      </div>
    </header>

    <!-- 分组与新旧比例控制条 -->
    <div class="dict-batch-bar" aria-label="抽查分组与比例">
      <div class="dict-batch-item">
        <span class="dict-batch-lbl">每组</span>
        <select
          v-model.number="groupSize"
          class="dict-select"
          aria-label="每组单词数"
          @change="applyBatchSettings"
        >
          <option v-for="opt in GROUP_SIZE_OPTIONS" :key="opt.value" :value="opt.value">
            {{ opt.label }}
          </option>
        </select>
      </div>

      <div v-if="groupSize > 0" class="dict-batch-item">
        <span class="dict-batch-lbl">组数</span>
        <select
          v-model.number="groupCount"
          class="dict-select"
          aria-label="抽查组数"
          @change="applyBatchSettings"
        >
          <option v-for="cnt in GROUP_COUNT_OPTIONS" :key="cnt" :value="cnt">{{ cnt }} 组</option>
        </select>
      </div>

      <div v-if="groupSize > 0" class="dict-batch-item dict-batch-ratio">
        <span class="dict-batch-lbl tabular-nums">
          新词 {{ newRatioPct }}% / 错词 {{ 100 - newRatioPct }}%
        </span>
        <input
          v-model.number="newRatioPct"
          type="range"
          min="0"
          max="100"
          step="10"
          class="dict-ratio-slider"
          aria-label="新词与错词比例"
          @change="applyBatchSettings"
        />
      </div>

      <button type="button" class="dict-btn" :disabled="loading" @click="applyBatchSettings">
        <RotateCcw :size="13" aria-hidden="true" />
        <span>重抽</span>
      </button>
    </div>

    <div v-if="loading" class="dict-state" role="status">
      <LoaderCircle :size="20" class="animate-spin" aria-hidden="true" />
      <p>正在加载听写队列…</p>
    </div>

    <div v-else-if="error" class="dict-state dict-state--err" role="alert">
      <p>{{ error }}</p>
      <button type="button" class="dict-btn" @click="loadQueue()">重试</button>
    </div>

    <div v-else-if="queue.length === 0" class="dict-state">
      <CheckCircle2 :size="26" :stroke-width="1.8" aria-hidden="true" />
      <p class="dict-state__title">
        {{ source.kind === 'fsrs_due' ? '今日到期词已全部清空' : '本篇没有待抽查的单词' }}
      </p>
      <p class="dict-state__desc">
        {{
          source.kind === 'fsrs_due'
            ? '去「短文背词」挑选一章开始语境阅读与抽查，新词会自动进入 FSRS 排期。'
            : '可以返回短文取消部分词条的「已熟」标记，或取消勾选「仅抽查未熟词」。'
        }}
      </p>
      <button v-if="!embedded" type="button" class="dict-btn" @click="emit('back')">
        返回章节列表
      </button>
    </div>

    <!-- 本轮完成态 -->
    <div v-else-if="isFinished" class="dict-state">
      <CheckCircle2 :size="28" :stroke-width="1.8" class="dict-done-icon" aria-hidden="true" />
      <p class="dict-state__title">
        {{ hasMoreGroups ? `第 ${currentGroup} / ${groupCount} 组完成` : '本轮听写抽查完成' }}
      </p>
      <p class="dict-state__desc tabular-nums">
        完成 {{ completedCount }} 次听写 · 一次拼对 {{ exactFirstTryCount }} 词 · 回炉
        {{ requeuedTotal }} 次。
      </p>
      <div class="dict-done-actions">
        <button
          v-if="hasMoreGroups"
          type="button"
          class="dict-btn dict-btn--primary"
          @click="startNextGroup"
        >
          <span>开始第 {{ currentGroup + 1 }} 组</span>
        </button>
        <button type="button" class="dict-btn" @click="loadQueue()">
          <RotateCcw :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>重新抽查</span>
        </button>
        <button v-if="!embedded" type="button" class="dict-btn" @click="emit('back')">
          返回章节列表
        </button>
      </div>
    </div>

    <!-- Anki 听写卡片 -->
    <div v-else-if="currentCard" class="anki-card">
      <div class="anki-card__meta">
        <div class="anki-card__meta-left">
          <span v-if="currentCard.chapter" class="anki-card__chapter">
            {{ currentCard.chapter.replace('_', ' · ') }}
          </span>
          <span
            v-if="currentQueueTagLabel"
            class="dict-qtag"
            :class="`dict-qtag--${currentCard.queueTag}`"
          >
            {{ currentQueueTagLabel }}
          </span>
        </div>
        <button
          type="button"
          class="audio-btn"
          :class="{ 'is-playing': playingAudio }"
          title="重播发音（Ctrl+R / F1）"
          @click="playCurrentWord"
        >
          <LoaderCircle v-if="playingAudio" :size="15" class="animate-spin" aria-hidden="true" />
          <Volume2 v-else :size="16" :stroke-width="2" aria-hidden="true" />
          <span>播发音</span>
          <kbd class="kbd-chip">F1</kbd>
        </button>
      </div>

      <!-- 卡片正面 -->
      <template v-if="!flipped">
        <div v-if="currentCard.clozeSentence" class="cloze-box">
          <button type="button" class="cloze-toggle" @click="showCloze = !showCloze">
            <span>原文挖空例句</span>
            <ChevronUp v-if="showCloze" :size="14" aria-hidden="true" />
            <ChevronDown v-else :size="14" aria-hidden="true" />
          </button>
          <p v-if="showCloze" class="cloze-text">{{ currentCard.clozeSentence }}</p>
        </div>

        <!-- 渐进提示区（按 Tab 唤出） -->
        <div v-if="hintsUsed >= 1" class="hints-box">
          <p class="hint-line">
            <span class="hint-tag">释义</span>
            <span>{{ currentCard.meaningSnapshot || '暂无释义' }}</span>
          </p>
          <p v-if="hintsUsed >= 2" class="hint-line hint-line--mono">
            <span class="hint-tag">词形</span>
            <span>{{ firstLetterMask }}</span>
          </p>
        </div>

        <form class="dict-form" @submit.prevent="handleCheckInput">
          <input
            ref="inputRef"
            v-model="userInput"
            type="text"
            class="dict-input"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            aria-label="听写输入"
          />
          <div class="dict-form__actions">
            <button
              type="button"
              class="hint-btn"
              :disabled="hintsUsed >= 2"
              @click="revealNextHint"
            >
              <HelpCircle :size="14" :stroke-width="1.9" aria-hidden="true" />
              <span>{{
                hintsUsed === 0 ? '提示释义' : hintsUsed === 1 ? '提示首字母' : '已全部提示'
              }}</span>
              <kbd class="kbd-chip">Tab</kbd>
            </button>
            <button type="submit" class="submit-btn" :disabled="submitting">
              <span>核对</span>
              <kbd class="kbd-chip kbd-chip--solid">Enter</kbd>
            </button>
          </div>
        </form>
      </template>

      <!-- 卡片背面 -->
      <template v-else-if="currentOutcome">
        <div class="grade-banner" :class="`grade-banner--${currentOutcome.grade}`">
          {{ gradeBannerText }}
        </div>

        <!-- 逐字母红绿 Diff -->
        <div class="diff-panel" aria-label="逐字母拼写对比">
          <div class="diff-row">
            <span class="diff-label">拼写核对</span>
            <div class="diff-chars">
              <span
                v-for="(cell, idx) in currentOutcome.charDiff"
                :key="idx"
                class="diff-char"
                :class="`diff-char--${cell.kind}`"
                :title="
                  cell.kind === 'replace'
                    ? `应为 ${cell.expected}，输入为 ${cell.actual}`
                    : cell.kind === 'missing'
                      ? `漏写 ${cell.expected}`
                      : cell.kind === 'extra'
                        ? `多写 ${cell.actual}`
                        : ''
                "
              >
                <template v-if="cell.kind === 'equal'">{{ cell.expected }}</template>
                <template v-else-if="cell.kind === 'missing'">{{ cell.expected }}</template>
                <template v-else-if="cell.kind === 'extra'">{{ cell.actual }}</template>
                <template v-else>
                  <span class="diff-char__wrong">{{ cell.actual }}</span>
                  <span class="diff-char__expect">{{ cell.expected }}</span>
                </template>
              </span>
            </div>
          </div>

          <div class="answer-summary">
            <strong class="answer-word">{{ currentCard.surface }}</strong>
            <span v-if="currentCard.phonetic" class="answer-phonetic">
              {{ currentCard.phonetic }}
            </span>
            <span v-if="currentCard.lemma" class="answer-lemma">
              原形：{{ currentCard.lemma }}
            </span>
          </div>
          <p v-if="currentCard.meaningSnapshot" class="answer-meaning">
            {{ currentCard.meaningSnapshot }}
          </p>
        </div>

        <!-- 完整高亮原文例句 -->
        <p v-if="highlightedSentenceParts" class="full-context">
          {{ highlightedSentenceParts.before
          }}<mark class="full-context__mark">{{ highlightedSentenceParts.match }}</mark
          >{{ highlightedSentenceParts.after }}
        </p>

        <!-- 三键 FSRS 评分按键（1 遗忘 / 2 模糊 / 3 掌握）+ 标熟跳过 -->
        <div class="rating-row" role="group" aria-label="记忆掌握评分">
          <button
            v-for="r in RATINGS"
            :key="r.value"
            type="button"
            class="rating-btn"
            :class="[`rating-btn--${r.tone}`, { 'is-suggested': selectedRating === r.value }]"
            :disabled="committing"
            @click="handleConfirmRating(r.value)"
          >
            <span class="rating-btn__key">{{ r.key }}</span>
            <span class="rating-btn__label">{{ r.label }}</span>
            <span v-if="selectedRating === r.value" class="rating-btn__rec">Enter</span>
          </button>
          <button
            type="button"
            class="rating-btn rating-btn--easy"
            :disabled="committing"
            title="极简单词直接标熟并移出本轮队列"
            @click="handleMarkKnownAndSkip"
          >
            <span class="rating-btn__label">标熟 / 跳过</span>
          </button>
        </div>
      </template>
    </div>
  </section>
</template>

<style scoped>
.dictation {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.dict-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.dict-bar__left {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.dict-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.dict-btn:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.dict-btn--primary {
  border-color: var(--accent-solid);
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.dict-mode-pill {
  display: inline-flex;
  align-items: center;
  height: 24px;
  padding: 0 9px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 600;
}

.dict-select {
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
}

.dict-progress {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 650;
}

.dict-group-pill {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-size: 11px;
  font-weight: 600;
}

.dict-batch-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 14px;
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-surface);
}

.dict-batch-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.dict-batch-lbl {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
}

.dict-batch-ratio {
  flex: 1 1 200px;
  min-width: 180px;
  max-width: 300px;
}

.dict-ratio-slider {
  flex: 1 1 auto;
  accent-color: var(--accent);
  cursor: pointer;
}

.anki-card__meta-left {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.dict-qtag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
}

.dict-qtag--new {
  background: var(--accent-soft);
  color: var(--accent);
}

.dict-qtag--review_wrong {
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
}

.dict-qtag--review {
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.requeue-badge {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
  font-size: 11px;
  font-weight: 700;
}

.dict-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 56px 20px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  color: var(--text-muted);
  text-align: center;
}

.dict-state--err {
  color: var(--sem-err);
}

.dict-done-icon {
  color: var(--sem-ok);
}

.dict-state__title {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 700;
}

.dict-state__desc {
  max-width: 36em;
  font-size: 13px;
  line-height: 1.65;
}

.dict-done-actions {
  display: flex;
  gap: 8px;
  margin-top: 4px;
}

/* Anki 极简纯色卡片 */
.anki-card {
  display: flex;
  flex-direction: column;
  gap: 16px;
  max-width: 720px;
  width: 100%;
  margin: 0 auto;
  padding: 22px 24px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.anki-card__meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.anki-card__chapter {
  padding: 2px 9px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.audio-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 12px;
  margin-left: auto;
  border: 1px solid var(--accent-border);
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 12.5px;
  font-weight: 600;
}

.audio-btn:hover,
.audio-btn.is-playing {
  background: var(--accent-solid);
  border-color: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.cloze-box {
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.cloze-toggle {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 600;
}

.cloze-text {
  margin-top: 8px;
  color: var(--text-primary);
  font-size: 15.5px;
  line-height: 1.75;
}

.hints-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
}

.hint-line {
  display: flex;
  align-items: baseline;
  gap: 8px;
  color: var(--text-secondary);
  font-size: 13px;
}

.hint-line--mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-weight: 600;
  color: var(--text-primary);
}

.hint-tag {
  flex: none;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.dict-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.dict-input {
  width: 100%;
  height: 48px;
  padding: 0 14px;
  border: 1.5px solid var(--border-strong);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 600;
  letter-spacing: 0.01em;
}

.dict-input:focus {
  outline: 2px solid var(--ring-focus);
  border-color: var(--accent);
}

.dict-form__actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.hint-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.hint-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.hint-btn:disabled {
  opacity: 0.5;
}

.submit-btn {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 36px;
  padding: 0 18px;
  border: 1px solid var(--accent-solid);
  border-radius: 9px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 13px;
  font-weight: 650;
}

.submit-btn:hover:not(:disabled) {
  background: var(--accent-hover);
}

.kbd-chip {
  padding: 1px 5px;
  border: 1px solid var(--border-subtle);
  border-radius: 4px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}

.kbd-chip--solid {
  border-color: rgba(255, 255, 255, 0.35);
  background: rgba(255, 255, 255, 0.16);
  color: var(--accent-solid-fg);
}

/* 卡片背面 */
.grade-banner {
  padding: 9px 12px;
  border-radius: 10px;
  font-size: 13px;
  font-weight: 650;
}

.grade-banner--exact {
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.grade-banner--lemma_only,
.grade-banner--minor_typo {
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
}

.grade-banner--wrong {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.diff-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.diff-row {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.diff-label {
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 600;
}

.diff-chars {
  display: flex;
  flex-wrap: wrap;
  gap: 3px;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 20px;
  font-weight: 700;
}

.diff-char {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px 5px;
  border-radius: 5px;
}

.diff-char--equal {
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.diff-char--missing {
  background: var(--sem-err-bg);
  color: var(--sem-err);
  text-decoration: underline;
}

.diff-char--extra {
  background: var(--sem-err-bg);
  color: var(--sem-err);
  text-decoration: line-through;
}

.diff-char--replace {
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
}

.diff-char__wrong {
  color: var(--sem-err);
  text-decoration: line-through;
}

.diff-char__expect {
  color: var(--sem-ok);
}

.answer-summary {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px;
}

.answer-word {
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 700;
}

.answer-phonetic {
  color: var(--text-muted);
  font-size: 13px;
}

.answer-lemma {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.answer-meaning {
  color: var(--text-secondary);
  font-size: 13.5px;
  line-height: 1.65;
  white-space: pre-wrap;
}

.full-context {
  padding: 10px 12px;
  border-left: 2.5px solid var(--accent);
  border-radius: 0 8px 8px 0;
  background: var(--bg-sidebar);
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.75;
}

.full-context__mark {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 700;
}

.rating-row {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
}

@media (max-width: 640px) {
  .rating-row {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

.rating-btn {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding: 10px 8px;
  border: 1.5px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-weight: 650;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

.rating-btn__key {
  color: var(--text-muted);
  font-size: 11px;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}

.rating-btn__label {
  font-size: 13.5px;
}

.rating-btn__rec {
  font-size: 10.5px;
  color: var(--accent);
}

.rating-btn--again.is-suggested,
.rating-btn--again:hover:not(:disabled) {
  border-color: var(--sem-err);
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.rating-btn--hard.is-suggested,
.rating-btn--hard:hover:not(:disabled) {
  border-color: var(--sem-warn);
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
}

.rating-btn--good.is-suggested,
.rating-btn--good:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.rating-btn--easy.is-suggested,
.rating-btn--easy:hover:not(:disabled) {
  border-color: var(--sem-ok);
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}
</style>
