<script setup lang="ts">
/**
 * 独立双轨「复习」页面（Doc 09 §4.2）：
 * - 顶部双控：左胶囊 Segmented Control `[ 单词 | 句子 ]`，右胶囊 `[ 今日到期 | 全部收藏 ]`；
 * - 单词轨：正面展示单词音频 / 音标 + 英美音朗读 + 挖空原句与拼写核对；翻面展示有道释义 + 原句语境 + 笔记；
 * - 句子轨：听不懂的句优先播原声切片，否则展示英文原句 + TTS 朗读；翻面展示中文译文 + 重点解析；
 * - 底部 4 枚极简 FSRS 评分胶囊（忘记 / 困难 / 良好 / 简单），支持键盘 `1~4` 快捷评分；
 * - 全部收藏视图支持实时检索与一键移出。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  BookMarked,
  Check,
  CheckCircle2,
  Eye,
  Headphones,
  LoaderCircle,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  Volume2,
  X,
} from 'lucide-vue-next'
import AudioPlayer from '@/components/AudioPlayer.vue'
import PageHeader from '@/components/PageHeader.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import StatePanel from '@/components/StatePanel.vue'
import ReviewScopeBar from '@/modules/review/ReviewScopeBar.vue'
import { toAudioUrl } from '@/api/audio'
import { lookupWord } from '@/api/dict'
import { deleteReviewCard, listReviewCards, listReviewCardsByScope } from '@/api/review'
import { synthesizeSpeech } from '@/api/tts'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import { useReviewStore } from '@/stores/review'
import { errorMessage } from '@/utils/errors'
import { formatNextReviewToast, pad2 } from '@/utils/format'
import { hasOpenModal, isEditableElement } from '@/utils/keyboard'
import {
  errorTypeLabel,
  isAnswerCorrect,
  normalizeAnswer,
  splitClozeSentence,
} from '@/utils/review'
import type { FsrsRating, ReviewCardDTO, ReviewItemType, WordEntry } from '@/types/core'

type ReviewScope = 'due' | 'collection'
type RatingTone = 'again' | 'hard' | 'good'

interface ScopeModuleOption {
  value: string
  label: string
}

interface RatingOption {
  value: FsrsRating
  label: string
  keyHint: string
  tone: RatingTone
}

const RATINGS: RatingOption[] = [
  { value: 1, label: '遗忘', keyHint: '1', tone: 'again' },
  { value: 2, label: '模糊', keyHint: '2', tone: 'hard' },
  { value: 3, label: '掌握', keyHint: '3', tone: 'good' },
]

// 专项筛选的模块选项：与后端 fsrs_cards.module_type 取值对齐。
// 单词卡来自听力 / 写作等模块；句子卡在后端以 module_type='sentence' 落库。
const WORD_MODULE_OPTIONS: ScopeModuleOption[] = [
  { value: '', label: '全部模块' },
  { value: 'listening', label: '听力' },
  { value: 'reading', label: '阅读' },
  { value: 'writing', label: '写作' },
  { value: 'speaking', label: '口语' },
]

const SENTENCE_MODULE_OPTIONS: ScopeModuleOption[] = [
  { value: '', label: '全部模块' },
  { value: 'sentence', label: '句子卡' },
]

const props = withDefaults(defineProps<{ embedded?: boolean }>(), { embedded: false })

const app = useAppStore()
const review = useReviewStore()
const booksStore = useBooksStore()

const track = ref<ReviewItemType>('word')
const scope = ref<ReviewScope>('due')

// 专项筛选（全部书本 / 全部模块 = 默认，继续走旧队列逻辑）
const filterBookId = ref('')
const filterModule = ref('')

// Collection state
const collectionCards = ref<ReviewCardDTO[]>([])
const collectionLoading = ref(false)
const collectionError = ref('')
const searchQuery = ref('')
const deletingId = ref<string | null>(null)

// Flashcard state
const playerRef = ref<InstanceType<typeof AudioPlayer> | null>(null)
const inputRef = ref<HTMLInputElement | null>(null)
const answer = ref('')
const flipped = ref(false)
const wasCorrect = ref<boolean | null>(null)
const pendingRating = ref<FsrsRating | null>(null)
const playSignal = ref(0)

// Enriched dictionary info for word cards (UK/US phonetic + audio + translation)
const dictCache = new Map<string, WordEntry>()
const activeDict = ref<WordEntry | null>(null)
const playingPron = ref<'uk' | 'us' | 'tts' | null>(null)
let pronAudio: HTMLAudioElement | null = null
let cardSeq = 0

const card = computed<ReviewCardDTO | null>(() => review.currentCard)
const isSentenceTrack = computed(() => track.value === 'sentence')
const cloze = computed(() => {
  if (!card.value?.sentenceText || isSentenceTrack.value) return null
  return splitClozeSentence(card.value.sentenceText, card.value.word)
})
const errorType = computed(() => errorTypeLabel(card.value?.errorType))
const hasInput = computed(() => normalizeAnswer(answer.value).length > 0)

const hasOriginalSlice = computed(() => {
  const value = card.value
  if (!value) return false
  return (
    Boolean(value.audioPath) &&
    typeof value.startMs === 'number' &&
    typeof value.endMs === 'number' &&
    value.endMs > value.startMs
  )
})

const sliceAudioSrc = computed(() => {
  if (!hasOriginalSlice.value || !card.value?.audioPath) return ''
  return toAudioUrl(card.value.audioPath)
})

const displayTranslation = computed(() => {
  return card.value?.translation || activeDict.value?.translation || ''
})

const progressPercent = computed(() =>
  review.total > 0 ? Math.min(100, Math.round((review.ratedCount / review.total) * 100)) : 0,
)

const moduleOptions = computed<ScopeModuleOption[]>(() =>
  track.value === 'sentence' ? SENTENCE_MODULE_OPTIONS : WORD_MODULE_OPTIONS,
)
const isScoped = computed(() => filterBookId.value !== '' || filterModule.value !== '')
const filterBookLabel = computed(
  () => booksStore.books.find((book) => book.id === filterBookId.value)?.title ?? '全部书本',
)
const filterModuleLabel = computed(
  () =>
    moduleOptions.value.find((option) => option.value === filterModule.value)?.label ?? '全部模块',
)
const scopeSummary = computed(
  () =>
    `${filterBookLabel.value} · ${filterModuleLabel.value} · ${track.value === 'word' ? '单词' : '句子'}`,
)
const visibleCollectionCards = computed<ReviewCardDTO[]>(() => {
  const keyword = searchQuery.value.trim().toLowerCase()
  if (!isScoped.value || !keyword) return collectionCards.value
  return collectionCards.value.filter((item) =>
    [item.word, item.translation, item.sentenceText, item.note].some((field) =>
      (field ?? '').toLowerCase().includes(keyword),
    ),
  )
})
const scopedCollectionHint = computed(() => {
  const keyword = searchQuery.value.trim()
  const count = visibleCollectionCards.value.length
  return `专项范围「${scopeSummary.value}」共 ${count} 张${keyword ? `（已按「${keyword}」过滤）` : ''}`
})
const emptyDueTitle = computed(() => {
  if (isScoped.value) return '该筛选条件下暂无到期卡片'
  return track.value === 'word' ? '今日到期单词已清空' : '今日到期句子已清空'
})
const emptyDueDescription = computed(() => {
  if (isScoped.value) {
    return '可以切换到「全部收藏」查看该范围的所有卡片，或清空筛选回到今日全局到期。'
  }
  return '划选页面中的英文词句可随时加入队列，也可切换到「全部收藏」回顾已保存条目。'
})
const emptyCollectionTitle = computed(() => {
  if (searchQuery.value.trim()) return '没有找到匹配的条目'
  if (isScoped.value) return '该筛选条件下暂无收藏卡片'
  return track.value === 'word' ? '暂无收藏单词' : '暂无收藏句子'
})
const emptyCollectionDescription = computed(() => {
  if (searchQuery.value.trim()) return '没有找到匹配的条目，请更换关键词试试。'
  if (isScoped.value) {
    return `专项范围「${scopeSummary.value}」内还没有卡片。可以清空筛选回到全部收藏，或切换书本 / 模块再试。`
  }
  return '在精听、写作或 Copilot 页面划选任意英文，即可一键加入复习队列。'
})

function stopPronAudio(): void {
  if (pronAudio) {
    try {
      pronAudio.pause()
    } catch {
      /* ignore */
    }
    pronAudio = null
  }
  playingPron.value = null
}

async function playLocalAudioFile(path: string, tag: 'uk' | 'us' | 'tts'): Promise<void> {
  stopPronAudio()
  playingPron.value = tag
  try {
    const audio = new Audio(toAudioUrl(path))
    pronAudio = audio
    audio.onended = () => {
      if (pronAudio === audio) playingPron.value = null
    }
    audio.onerror = () => {
      if (pronAudio === audio) playingPron.value = null
    }
    await audio.play()
  } catch {
    playingPron.value = null
  }
}

async function playWordAccent(accent: 'uk' | 'us'): Promise<void> {
  if (!card.value) return
  const entry = activeDict.value
  const path =
    accent === 'uk'
      ? (entry?.ukAudioPath ?? entry?.audioLocalPath ?? card.value.audioPath)
      : (entry?.usAudioPath ?? entry?.audioLocalPath ?? card.value.audioPath)
  if (path && !hasOriginalSlice.value) {
    await playLocalAudioFile(path, accent)
    return
  }
  if (entry?.ukAudioPath || entry?.usAudioPath) {
    const chosen =
      accent === 'uk'
        ? (entry.ukAudioPath ?? entry.usAudioPath)
        : (entry.usAudioPath ?? entry.ukAudioPath)
    if (chosen) {
      await playLocalAudioFile(chosen, accent)
      return
    }
  }
  try {
    const res = await synthesizeSpeech(card.value.word, null, 1.0)
    await playLocalAudioFile(res.audioLocalPath, accent)
  } catch {
    app.toast('error', '发音暂时不可用')
  }
}

async function playSentenceTts(): Promise<void> {
  if (!card.value) return
  if (hasOriginalSlice.value && playerRef.value) {
    void playerRef.value.replay()
    return
  }
  try {
    const res = await synthesizeSpeech(card.value.word, null, 1.0)
    await playLocalAudioFile(res.audioLocalPath, 'tts')
  } catch {
    app.toast('error', '朗读暂时不可用')
  }
}

async function enrichWordCard(target: ReviewCardDTO, seq: number): Promise<void> {
  activeDict.value = null
  if (track.value !== 'word') return
  const key = target.word.trim().toLowerCase()
  const cached = dictCache.get(key)
  if (cached) {
    if (seq === cardSeq) activeDict.value = cached
    return
  }
  try {
    const entry = await lookupWord(target.word)
    dictCache.set(key, entry)
    if (seq === cardSeq) activeDict.value = entry
  } catch {
    /* keep card usable offline */
  }
}

function resetCardState(): void {
  stopPronAudio()
  answer.value = ''
  flipped.value = false
  wasCorrect.value = null
  pendingRating.value = null
  review.clearRateError()
}

function checkAnswer(): void {
  if (flipped.value || review.submitting || !card.value) return
  if (!hasInput.value) return
  wasCorrect.value = isAnswerCorrect(answer.value, card.value.word)
  flipped.value = true
}

function revealCard(): void {
  if (flipped.value || review.submitting || !card.value) return
  if (!isSentenceTrack.value && hasInput.value) {
    wasCorrect.value = isAnswerCorrect(answer.value, card.value.word)
  } else {
    wasCorrect.value = null
  }
  flipped.value = true
}

async function rateCard(rating: FsrsRating): Promise<void> {
  if (!flipped.value || review.submitting || !review.currentCard) return
  const wasFreeRecheck = review.isCurrentFreeRecheck
  pendingRating.value = rating
  const nextDueAt = await review.submitRating(rating, wasCorrect.value)
  pendingRating.value = null
  if (nextDueAt == null) {
    if (review.rateError) app.toast('error', `评分提交失败：${review.rateError}`)
    return
  }
  if (wasFreeRecheck) {
    app.toast('info', rating === 1 ? '已再次加入队尾回炉' : '已完成本轮复查')
  } else if (rating === 2) {
    app.toast('info', '已记为模糊，本轮末尾会免费再过一眼')
  } else {
    app.toast('success', formatNextReviewToast(nextDueAt))
  }
  void app.refreshOverview()
}

async function markKnown(): Promise<void> {
  if (review.submitting || !review.currentCard) return
  const nextDueAt = await review.markKnownAndSkip()
  if (nextDueAt == null) {
    if (review.rateError) app.toast('error', `标熟失败：${review.rateError}`)
    return
  }
  app.toast('success', '已标熟并移出本轮队列')
  void app.refreshOverview()
}

async function loadDue(): Promise<void> {
  if (isScoped.value) {
    await review.loadScopedQueue(track.value, {
      bookId: filterBookId.value || null,
      moduleType: filterModule.value || null,
      dueOnly: true,
      limit: 100,
    })
    return
  }
  await review.loadTrackQueue(track.value, 50)
}

async function loadCollection(): Promise<void> {
  collectionLoading.value = true
  collectionError.value = ''
  try {
    if (isScoped.value) {
      collectionCards.value = await listReviewCardsByScope({
        bookId: filterBookId.value || null,
        moduleType: filterModule.value || null,
        itemType: track.value,
        dueOnly: false,
        limit: 200,
      })
    } else {
      collectionCards.value = await listReviewCards({
        itemType: track.value,
        dueOnly: false,
        query: searchQuery.value.trim() || undefined,
        limit: 200,
      })
    }
  } catch (err) {
    collectionError.value = errorMessage(err)
  } finally {
    collectionLoading.value = false
  }
}

function setTrack(next: ReviewItemType): void {
  if (track.value === next) return
  // 句子卡在后端 module_type='sentence'，切轨时把不适用于新轨道的模块筛选复位。
  const nextOptions = next === 'sentence' ? SENTENCE_MODULE_OPTIONS : WORD_MODULE_OPTIONS
  if (!nextOptions.some((option) => option.value === filterModule.value)) {
    filterModule.value = ''
  }
  track.value = next
}

function clearScopeFilters(): void {
  if (!isScoped.value) return
  filterBookId.value = ''
  filterModule.value = ''
}

async function reloadActive(): Promise<void> {
  if (scope.value === 'due') {
    await loadDue()
  } else {
    await loadCollection()
  }
  void app.refreshOverview()
}

async function removeFromCollection(cardId: string): Promise<void> {
  if (deletingId.value) return
  deletingId.value = cardId
  try {
    await deleteReviewCard(cardId)
    collectionCards.value = collectionCards.value.filter((item) => item.cardId !== cardId)
    app.toast('success', '已从收藏中移出')
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', `移出失败：${errorMessage(err)}`)
  } finally {
    deletingId.value = null
  }
}

function formatDueLabel(dueAt: number): string {
  const diff = dueAt - Date.now()
  if (diff <= 0) return '今日到期'
  const days = Math.ceil(diff / 86_400_000)
  return `${days} 天后`
}

function onGlobalKeydown(event: KeyboardEvent): void {
  if (scope.value !== 'due' || !flipped.value || review.submitting) return
  if (event.defaultPrevented || event.repeat || event.metaKey || event.ctrlKey || event.altKey)
    return
  if (hasOpenModal()) return
  if (isEditableElement(event.target) || isEditableElement(document.activeElement)) return
  if (event.key === '1' || event.key === '2' || event.key === '3') {
    event.preventDefault()
    void rateCard(Number(event.key) as FsrsRating)
  }
}

let searchTimer: ReturnType<typeof setTimeout> | null = null
watch(searchQuery, () => {
  // 专项模式的收藏列表已在本地过滤，无需重新请求。
  if (scope.value !== 'collection' || isScoped.value) return
  if (searchTimer) clearTimeout(searchTimer)
  searchTimer = setTimeout(() => {
    void loadCollection()
  }, 180)
})

watch([track, scope, filterBookId, filterModule], () => {
  resetCardState()
  void reloadActive()
})

watch(
  () => review.currentCard?.cardId ?? null,
  (cardId) => {
    resetCardState()
    cardSeq += 1
    playSignal.value += 1
    const target = review.currentCard
    if (cardId && target) {
      void enrichWordCard(target, cardSeq)
      if (!isSentenceTrack.value && typeof window !== 'undefined' && window.innerWidth >= 1024) {
        void nextTick(() => inputRef.value?.focus({ preventScroll: true }))
      }
    } else {
      activeDict.value = null
    }
  },
)

onMounted(() => {
  window.addEventListener('keydown', onGlobalKeydown)
  void booksStore.loadBooks()
  void loadDue()
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
  if (searchTimer) clearTimeout(searchTimer)
  stopPronAudio()
})
</script>

<template>
  <div class="review-view" :class="{ 'review-view--embedded': props.embedded }">
    <PageHeader v-if="!props.embedded" title="复习">
      <template #actions>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="review.loading || collectionLoading || review.submitting"
          @click="reloadActive"
        >
          <LoaderCircle
            v-if="review.loading || collectionLoading"
            :size="14"
            class="animate-spin"
            aria-hidden="true"
          />
          <RefreshCw v-else :size="14" :stroke-width="2" aria-hidden="true" />
          刷新
        </button>
      </template>
    </PageHeader>

    <!-- 顶部双控栏：左 [ 单词 | 句子 ]，右 [ 今日到期 | 全部收藏 ] -->
    <div class="review-toolbar">
      <div class="pill-segment" role="tablist" aria-label="复习轨道">
        <button
          type="button"
          role="tab"
          class="pill-segment__btn"
          :class="{ 'is-active': track === 'word' }"
          :aria-selected="track === 'word'"
          data-testid="track-word"
          @click="setTrack('word')"
        >
          单词
        </button>
        <button
          type="button"
          role="tab"
          class="pill-segment__btn"
          :class="{ 'is-active': track === 'sentence' }"
          :aria-selected="track === 'sentence'"
          data-testid="track-sentence"
          @click="setTrack('sentence')"
        >
          句子
        </button>
      </div>

      <div class="pill-segment" role="tablist" aria-label="复习范围">
        <button
          type="button"
          role="tab"
          class="pill-segment__btn"
          :class="{ 'is-active': scope === 'due' }"
          :aria-selected="scope === 'due'"
          data-testid="scope-due"
          @click="scope = 'due'"
        >
          今日到期
        </button>
        <button
          type="button"
          role="tab"
          class="pill-segment__btn"
          :class="{ 'is-active': scope === 'collection' }"
          :aria-selected="scope === 'collection'"
          data-testid="scope-collection"
          @click="scope = 'collection'"
        >
          全部收藏
        </button>
      </div>
    </div>

    <!-- 专项筛选：全部书本 + 全部模块 = 默认全局队列；任选其一即进入按范围加载 -->
    <ReviewScopeBar
      v-model:book-id="filterBookId"
      v-model:module="filterModule"
      :books="booksStore.books"
      :module-options="moduleOptions"
      :books-loading="booksStore.loading"
      :books-error="booksStore.error"
      :scoped="isScoped"
      :summary="scopeSummary"
      :loading="review.loading || collectionLoading"
      @clear="clearScopeFilters"
    />

    <!-- 模式 A：全部收藏（检索与移出） -->
    <section v-if="scope === 'collection'" class="collection-panel">
      <div class="collection-search">
        <Search :size="15" :stroke-width="2" class="collection-search__icon" aria-hidden="true" />
        <input
          v-model="searchQuery"
          type="search"
          class="collection-search__input"
          :placeholder="track === 'word' ? '检索单词、释义或例句…' : '检索英文原句或中文译文…'"
          aria-label="检索收藏"
          data-testid="collection-search"
        />
        <button
          v-if="searchQuery"
          type="button"
          class="collection-search__clear"
          aria-label="清空搜索"
          @click="searchQuery = ''"
        >
          <X :size="14" :stroke-width="2" aria-hidden="true" />
        </button>
      </div>

      <p
        v-if="isScoped && !collectionLoading && !collectionError"
        class="collection-scope-note"
        role="status"
      >
        {{ scopedCollectionHint }}
      </p>

      <div v-if="collectionLoading" class="collection-skeleton">
        <SkeletonBlock v-for="n in 4" :key="n" height="68px" radius="12px" />
      </div>

      <StatePanel
        v-else-if="collectionError"
        tone="error"
        title="加载收藏失败"
        :description="collectionError"
      >
        <button type="button" class="btn btn-primary btn-sm" @click="loadCollection">重试</button>
      </StatePanel>

      <StatePanel
        v-else-if="visibleCollectionCards.length === 0"
        :title="emptyCollectionTitle"
        :description="emptyCollectionDescription"
      >
        <button
          v-if="isScoped"
          type="button"
          class="btn btn-primary btn-sm"
          @click="clearScopeFilters"
        >
          <RotateCcw :size="14" :stroke-width="2" aria-hidden="true" />
          清空筛选
        </button>
        <button
          type="button"
          class="btn btn-sm"
          :class="isScoped ? 'btn-secondary' : 'btn-primary'"
          @click="app.navigate('listening')"
        >
          <Headphones :size="14" :stroke-width="2" aria-hidden="true" />
          去精听
        </button>
      </StatePanel>

      <ul v-else class="collection-list" data-testid="collection-list">
        <li v-for="item in visibleCollectionCards" :key="item.cardId" class="collection-item">
          <div class="collection-item__main">
            <div class="collection-item__head">
              <p class="collection-item__word">{{ item.word }}</p>
              <span
                class="collection-item__due tabular-nums"
                :class="{ 'is-due': item.dueAt <= Date.now() }"
              >
                {{ formatDueLabel(item.dueAt) }}
              </span>
            </div>
            <p v-if="item.translation" class="collection-item__tran">{{ item.translation }}</p>
            <p v-if="item.sentenceText && track === 'word'" class="collection-item__ctx">
              {{ item.sentenceText }}
            </p>
            <p v-if="item.note" class="collection-item__note">{{ item.note }}</p>
          </div>
          <button
            type="button"
            class="collection-item__del"
            :disabled="deletingId === item.cardId"
            aria-label="移出收藏"
            title="移出收藏"
            :data-testid="`delete-card-${item.cardId}`"
            @click="removeFromCollection(item.cardId)"
          >
            <LoaderCircle
              v-if="deletingId === item.cardId"
              :size="14"
              class="animate-spin"
              aria-hidden="true"
            />
            <Trash2 v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          </button>
        </li>
      </ul>
    </section>

    <!-- 模式 B：今日到期闪卡队列 -->
    <section v-else class="due-panel">
      <div v-if="review.loading || !review.loaded" class="due-skeleton">
        <SkeletonBlock height="320px" radius="18px" />
      </div>

      <StatePanel
        v-else-if="review.error"
        tone="error"
        title="复习队列加载失败"
        :description="review.error"
      >
        <button type="button" class="btn btn-primary btn-sm" @click="loadDue">重新加载</button>
      </StatePanel>

      <!-- 本轮完成 -->
      <div v-else-if="review.roundComplete" class="paper-card summary-box">
        <span class="summary-box__icon" aria-hidden="true">
          <CheckCircle2 :size="28" :stroke-width="2" />
        </span>
        <h2 class="summary-box__title">
          {{ isScoped ? '本轮专项复习完成' : `本轮${track === 'word' ? '单词' : '句子'}复习完成` }}
        </h2>
        <p class="summary-box__desc tabular-nums">
          已完成 {{ review.ratedCount }} 张卡片，FSRS 已自动安排下一次复习。
        </p>
        <div class="summary-box__actions">
          <button type="button" class="btn btn-primary btn-sm" @click="loadDue">
            <RefreshCw :size="14" :stroke-width="2" aria-hidden="true" />
            再查一次
          </button>
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            @click="setTrack(track === 'word' ? 'sentence' : 'word')"
          >
            切换到{{ track === 'word' ? '句子' : '单词' }}复习
          </button>
        </div>
      </div>

      <!-- 空态 -->
      <StatePanel
        v-else-if="review.cards.length === 0"
        :title="emptyDueTitle"
        :description="emptyDueDescription"
      >
        <template v-if="isScoped">
          <button type="button" class="btn btn-primary btn-sm" @click="clearScopeFilters">
            <RotateCcw :size="14" :stroke-width="2" aria-hidden="true" />
            清空筛选
          </button>
          <button type="button" class="btn btn-secondary btn-sm" @click="scope = 'collection'">
            <BookMarked :size="14" :stroke-width="2" aria-hidden="true" />
            查看该范围全部收藏
          </button>
        </template>
        <template v-else>
          <button type="button" class="btn btn-primary btn-sm" @click="scope = 'collection'">
            <BookMarked :size="14" :stroke-width="2" aria-hidden="true" />
            查看全部收藏
          </button>
          <button type="button" class="btn btn-secondary btn-sm" @click="app.navigate('listening')">
            <Headphones :size="14" :stroke-width="2" aria-hidden="true" />
            去精听
          </button>
        </template>
      </StatePanel>

      <!-- 活跃闪卡 -->
      <template v-else-if="card">
        <div class="progress-bar-row">
          <span class="progress-bar-row__num tabular-nums">
            {{ pad2(review.index + 1) }} / {{ pad2(review.total) }}
          </span>
          <div class="progress-bar-row__track">
            <span class="progress-bar-row__fill" :style="{ width: `${progressPercent}%` }"></span>
          </div>
          <span v-if="review.isCurrentFreeRecheck" class="progress-bar-row__tag"
            >末尾复查（不重复计日志）</span
          >
          <span v-else-if="errorType" class="progress-bar-row__tag">{{ errorType }}</span>
        </div>

        <article class="paper-card flashcard" data-testid="review-flashcard">
          <!-- 原声切片播放器（有原声切片时优先展示） -->
          <div v-if="hasOriginalSlice" class="flashcard-audio">
            <AudioPlayer
              ref="playerRef"
              :audio-src="sliceAudioSrc"
              :start-ms="card.startMs ?? 0"
              :end-ms="card.endMs ?? null"
              :playback-rate="1"
              :loop="false"
              :auto-play="true"
              :auto-play-key="playSignal"
              theme="light"
              :show-controls="false"
              label="原声切片"
              hotkey="space"
            />
          </div>

          <!-- 单词轨闪卡 -->
          <template v-if="!isSentenceTrack">
            <div class="flashcard-word-head">
              <h2 v-if="flipped" class="flashcard-word" data-testid="review-answer">
                {{ card.word }}
              </h2>
              <h2 v-else class="flashcard-prompt">听发音或看语境，回忆拼写与释义</h2>

              <div class="phonetic-row">
                <button
                  type="button"
                  class="pron-pill"
                  :class="{ 'is-playing': playingPron === 'uk' }"
                  @click="playWordAccent('uk')"
                >
                  <Volume2 :size="13" :stroke-width="2" aria-hidden="true" />
                  <span>英 {{ activeDict?.phoneticUk || 'UK' }}</span>
                </button>
                <button
                  type="button"
                  class="pron-pill"
                  :class="{ 'is-playing': playingPron === 'us' }"
                  @click="playWordAccent('us')"
                >
                  <Volume2 :size="13" :stroke-width="2" aria-hidden="true" />
                  <span>美 {{ activeDict?.phoneticUs || 'US' }}</span>
                </button>
              </div>
            </div>

            <p v-if="cloze && !flipped" class="flashcard-cloze">
              {{ cloze.before }}<span class="flashcard-cloze__blank">_______</span>{{ cloze.after }}
            </p>

            <form v-if="!flipped" class="spell-form" @submit.prevent="checkAnswer">
              <input
                ref="inputRef"
                v-model="answer"
                type="text"
                class="spell-input"
                placeholder="输入拼写（可直接翻面）"
                autocomplete="off"
                spellcheck="false"
                :disabled="review.submitting"
              />
              <div class="spell-actions">
                <button
                  v-if="hasInput"
                  type="submit"
                  class="btn btn-primary"
                  :disabled="review.submitting"
                >
                  <Check :size="15" :stroke-width="2.2" aria-hidden="true" />
                  核对答案
                </button>
                <button
                  type="button"
                  class="btn"
                  :class="hasInput ? 'btn-secondary' : 'btn-primary'"
                  data-testid="reveal-card-btn"
                  @click="revealCard"
                >
                  <Eye :size="15" :stroke-width="2" aria-hidden="true" />
                  显示答案
                </button>
              </div>
            </form>

            <div v-else class="flashcard-back">
              <p v-if="wasCorrect === true" class="spell-badge spell-badge--ok">拼写正确</p>
              <p v-else-if="wasCorrect === false" class="spell-badge spell-badge--err">
                你的拼写：{{ answer.trim() }}
              </p>
              <p v-if="displayTranslation" class="flashcard-translation">
                {{ displayTranslation }}
              </p>
              <p v-if="cloze" class="flashcard-sentence">
                {{ cloze.before }}<mark class="flashcard-mark">{{ cloze.match }}</mark
                >{{ cloze.after }}
              </p>
              <p v-else-if="card.sentenceText" class="flashcard-sentence">
                {{ card.sentenceText }}
              </p>
              <p v-if="card.note" class="flashcard-note">{{ card.note }}</p>
            </div>
          </template>

          <!-- 句子轨闪卡 -->
          <template v-else>
            <div class="flashcard-sentence-head">
              <p class="flashcard-sentence-main" data-testid="sentence-card-text">
                {{ card.word }}
              </p>
              <button
                type="button"
                class="pron-pill"
                :class="{ 'is-playing': playingPron === 'tts' }"
                @click="playSentenceTts"
              >
                <RotateCcw
                  v-if="hasOriginalSlice"
                  :size="13"
                  :stroke-width="2"
                  aria-hidden="true"
                />
                <Volume2 v-else :size="13" :stroke-width="2" aria-hidden="true" />
                <span>{{ hasOriginalSlice ? '重播原声' : '朗读整句' }}</span>
              </button>
            </div>

            <div v-if="!flipped" class="sentence-front-actions">
              <button
                type="button"
                class="btn btn-primary"
                data-testid="reveal-card-btn"
                @click="revealCard"
              >
                <Eye :size="15" :stroke-width="2" aria-hidden="true" />
                显示译文与解析
              </button>
            </div>

            <div v-else class="flashcard-back">
              <p
                v-if="displayTranslation"
                class="flashcard-translation"
                data-testid="sentence-translation"
              >
                {{ displayTranslation }}
              </p>
              <p v-else class="flashcard-translation flashcard-translation--muted">
                暂未保存中文译文，可划选上方句子即时翻译。
              </p>
              <p v-if="card.note" class="flashcard-note">{{ card.note }}</p>
            </div>
          </template>

          <!-- 底部 3 枚极简 FSRS 评分胶囊（1 遗忘 / 2 模糊 / 3 掌握）+ 标熟跳过 -->
          <div v-if="flipped" class="rating-bar" role="group" aria-label="记忆评分">
            <button
              v-for="item in RATINGS"
              :key="item.value"
              type="button"
              class="rating-pill"
              :class="`rating-pill--${item.tone}`"
              :disabled="review.submitting"
              :data-testid="`rate-${item.value}`"
              @click="rateCard(item.value)"
            >
              <LoaderCircle
                v-if="pendingRating === item.value"
                :size="13"
                class="animate-spin"
                aria-hidden="true"
              />
              <span v-else class="rating-pill__num tabular-nums">{{ item.keyHint }}</span>
              <span>{{ item.label }}</span>
            </button>
            <button
              type="button"
              class="rating-pill rating-pill--easy"
              :disabled="review.submitting"
              title="极简单词直接标熟并移出本轮队列"
              @click="markKnown"
            >
              <span>标熟 / 跳过</span>
            </button>
          </div>
        </article>
      </template>
    </section>
  </div>
</template>

<style scoped>
.review-view {
  display: flex;
  flex-direction: column;
  gap: 18px;
  max-width: 820px;
  margin: 0 auto;
}

.review-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.pill-segment {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.pill-segment__btn {
  height: 30px;
  padding: 0 14px;
  border-radius: 999px;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.pill-segment__btn:hover {
  color: var(--text-primary);
}

.pill-segment__btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-weight: 600;
}

/* 全部收藏 */
.collection-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.collection-search {
  position: relative;
  display: flex;
  align-items: center;
}

.collection-search__icon {
  position: absolute;
  left: 12px;
  color: var(--text-faint);
  pointer-events: none;
}

.collection-search__input {
  width: 100%;
  height: 38px;
  padding: 0 36px 0 36px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13px;
}

.collection-search__input:focus {
  outline: none;
  border-color: var(--accent);
}

.collection-search__clear {
  position: absolute;
  right: 10px;
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 999px;
  color: var(--text-muted);
}

.collection-scope-note {
  color: var(--accent);
  font-size: 12px;
  font-weight: 500;
  line-height: 1.5;
}

.collection-skeleton {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.collection-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  list-style: none;
  padding: 0;
  margin: 0;
}

.collection-item {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 13px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.collection-item__main {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: 1 1 auto;
}

.collection-item__head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.collection-item__word {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 600;
  line-height: 1.4;
}

.collection-item__due {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 8px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.collection-item__due.is-due {
  background: var(--accent-soft);
  color: var(--accent);
}

.collection-item__tran {
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.5;
  white-space: pre-line;
}

.collection-item__ctx,
.collection-item__note {
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.collection-item__del {
  display: grid;
  place-items: center;
  flex: none;
  width: 30px;
  height: 30px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.collection-item__del:hover {
  background: var(--bg-subtle);
  color: var(--danger);
}

/* 闪卡区 */
.due-panel {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.progress-bar-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.progress-bar-row__num {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
}

.progress-bar-row__track {
  flex: 1 1 auto;
  height: 5px;
  border-radius: 999px;
  background: var(--bg-subtle);
  overflow: hidden;
}

.progress-bar-row__fill {
  display: block;
  height: 100%;
  border-radius: 999px;
  background: var(--accent);
}

.progress-bar-row__tag {
  height: 22px;
  padding: 0 9px;
  border-radius: 999px;
  background: var(--bg-sidebar);
  border: 1px solid var(--border-subtle);
  color: var(--text-muted);
  font-size: 11px;
  line-height: 20px;
}

.flashcard {
  display: flex;
  flex-direction: column;
  gap: 18px;
  padding: 26px 24px;
  border-radius: 18px;
}

.flashcard-word-head,
.flashcard-sentence-head {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  text-align: center;
}

.flashcard-prompt {
  color: var(--text-secondary);
  font-size: 15px;
  font-weight: 500;
}

.flashcard-word {
  color: var(--text-primary);
  font-size: 30px;
  font-weight: 700;
  letter-spacing: -0.025em;
}

.flashcard-sentence-main {
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 500;
  line-height: 1.65;
  max-width: 640px;
}

.phonetic-row {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 8px;
}

.pron-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 12px;
  transition:
    border-color 0.14s ease,
    color 0.14s ease;
}

.pron-pill:hover,
.pron-pill.is-playing {
  border-color: var(--accent);
  color: var(--accent);
}

.flashcard-cloze {
  text-align: center;
  color: var(--text-secondary);
  font-size: 15px;
  line-height: 1.7;
}

.flashcard-cloze__blank {
  display: inline-block;
  margin: 0 4px;
  color: var(--accent);
  font-weight: 600;
}

.spell-form {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
}

.spell-input {
  width: min(360px, 100%);
  height: 44px;
  padding: 0 14px;
  border: 1px solid var(--border-strong);
  border-radius: 12px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 16px;
  text-align: center;
}

.spell-input:focus {
  outline: none;
  border-color: var(--accent);
}

.spell-actions,
.sentence-front-actions {
  display: flex;
  justify-content: center;
  gap: 10px;
}

.flashcard-back {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
  text-align: center;
}

.spell-badge {
  display: inline-flex;
  align-items: center;
  height: 24px;
  padding: 0 10px;
  border-radius: 999px;
  font-size: 12px;
  font-weight: 600;
}

.spell-badge--ok {
  background: rgba(22, 163, 74, 0.12);
  color: #16a34a;
}

.spell-badge--err {
  background: rgba(220, 38, 38, 0.12);
  color: #dc2626;
}

.flashcard-translation {
  color: var(--text-primary);
  font-size: 15.5px;
  line-height: 1.65;
  white-space: pre-line;
  max-width: 600px;
}

.flashcard-translation--muted {
  color: var(--text-muted);
  font-size: 13.5px;
}

.flashcard-sentence {
  color: var(--text-secondary);
  font-size: 14px;
  line-height: 1.65;
  max-width: 600px;
}

.flashcard-mark {
  padding: 1px 5px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.flashcard-note {
  padding: 6px 12px;
  border-radius: 10px;
  background: var(--bg-sidebar);
  color: var(--text-muted);
  font-size: 12.5px;
  max-width: 560px;
}

.rating-bar {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  padding-top: 14px;
  border-top: 1px solid var(--border-subtle);
}

.rating-pill {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 40px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.rating-pill__num {
  color: var(--text-faint);
  font-size: 11px;
}

.rating-pill--again:hover {
  border-color: #ef4444;
  color: #ef4444;
}

.rating-pill--hard:hover {
  border-color: #f59e0b;
  color: #d97706;
}

.rating-pill--good:hover {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.rating-pill--easy:hover {
  border-color: #16a34a;
  color: #16a34a;
}

.summary-box {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 36px 24px;
  text-align: center;
}

.summary-box__icon {
  color: var(--accent);
}

.summary-box__title {
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 600;
}

.summary-box__desc {
  color: var(--text-muted);
  font-size: 13.5px;
}

.summary-box__actions {
  display: flex;
  gap: 10px;
  margin-top: 8px;
}
</style>
