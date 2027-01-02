<script setup lang="ts">
/**
 * 精听工作台：材料选择 / 导入 / 删除 → 声波 Hero 精确区间播放 → 三级提示 →
 * 听写提交（后端 Diff）→ 错词词典 → 加入 FSRS → 句子导航与今日节奏。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type Component } from 'vue'
import {
  AlertCircle,
  ArrowRight,
  BookmarkPlus,
  BookOpen,
  CalendarDays,
  CaseSensitive,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Clock3,
  Eye,
  FileAudio,
  Hash,
  Library,
  Lightbulb,
  LoaderCircle,
  Mic,
  PanelRightClose,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Sparkles,
  Square,
  SquarePen,
  Star,
  TextCursorInput,
  Trash2,
  Upload,
} from 'lucide-vue-next'
import { evaluatePronunciationOffline } from '@/api/speaking'
import type { PronunciationReport } from '@/types/speaking'
import { VoiceRecorder } from '@/utils/audio_recorder'
import AudioPlayer from '@/components/AudioPlayer.vue'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import DictPopup from '@/components/DictPopup.vue'
import DiffViewer from '@/components/DiffViewer.vue'
import PageHeader from '@/components/PageHeader.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import StatePanel from '@/components/StatePanel.vue'
import SentenceNav from './components/SentenceNav.vue'
import ListeningCorpusModal from './components/ListeningCorpusModal.vue'
import RawAudioImportDialog from './components/RawAudioImportDialog.vue'
import TtsTranscriptPanel from './components/TtsTranscriptPanel.vue'
import { useCopilotDrawer } from '@/composables/useCopilotDrawer'
import { toAudioUrl } from '@/api/audio'
import { getBookDetail } from '@/api/books'
import { pickAudioFile, pickSrtFile } from '@/api/dialog'
import {
  completeListeningIntensive,
  listListeningIntensiveQueue,
  markListeningIntensive,
  type ListeningMaterialSummary,
  type IntensiveQueueItem,
} from '@/api/listening'
import { addMistakeToFsrs, addReviewItem } from '@/api/review'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import { matchesShortcut } from '@/composables/useShortcuts'
import { useListeningStore } from '@/stores/listening'
import type { BookDetail, BookListeningItem } from '@/types/books'
import { errorMessage } from '@/utils/errors'
import { formatDateLabel, formatTime, pad2, titleFromAudioPath } from '@/utils/format'
import {
  HINT_OPTIONS,
  buildHintWords,
  countDraftWords,
  countSentenceWords,
  type HintLevel,
} from '@/utils/hints'
import { blurOnPointerClick } from '@/utils/keyboard'
import { tokenDisplayWord } from '@/utils/review'
import { buildWaveBars } from '@/utils/wave'
import type { DiffToken, MaterialSummary, SentenceSegment } from '@/types/core'

interface MistakeEntry {
  word: string
  errorType: string
  token: DiffToken
}

const AUDIO_FORMATS = ['MP3', 'WAV', 'M4A', 'AAC', 'OGG', 'FLAC', 'WEBM']

const app = useAppStore()
const booksStore = useBooksStore()
const listening = useListeningStore()
const copilotDrawer = useCopilotDrawer()
const corpusModalOpen = ref(false)
const bookDetailsCache = ref<Record<string, BookDetail>>({})
const isAsideCollapsed = computed(() => app.libraryHidden || copilotDrawer.open.value)

/** 当前精听材料对应的题库书本与 Part 详情。 */
const currentBookContext = computed<{
  bookId: string
  bookTitle: string
  item: BookListeningItem
} | null>(() => {
  const matId = listening.currentMaterialId
  if (!matId) return null
  for (const [bookId, detail] of Object.entries(bookDetailsCache.value)) {
    const hit = detail.listening.find((item) => item.id === matId)
    if (hit) {
      return { bookId, bookTitle: detail.book.title, item: hit }
    }
  }
  return null
})

async function loadListeningBookDetails(): Promise<void> {
  if (!booksStore.loaded && !booksStore.loading) {
    await booksStore.loadBooks()
  }
  const targets = booksStore.books.filter(
    (b) => b.listeningCount > 0 && !bookDetailsCache.value[b.id],
  )
  if (targets.length === 0) return
  const fetched = await Promise.all(
    targets.map(async (b) => {
      try {
        const detail = await getBookDetail(b.id)
        return [b.id, detail] as const
      } catch {
        return null
      }
    }),
  )
  const next = { ...bookDetailsCache.value }
  for (const entry of fetched) {
    if (entry) next[entry[0]] = entry[1]
  }
  bookDetailsCache.value = next
}

function onBookDetailLoaded(payload: { bookId: string; detail: BookDetail }): void {
  bookDetailsCache.value = {
    ...bookDetailsCache.value,
    [payload.bookId]: payload.detail,
  }
}

async function onCorpusModalSelect(payload: {
  materialId: string
  bookId: string | null
  item: BookListeningItem | null
}): Promise<void> {
  if (payload.bookId) {
    booksStore.recordBookOpened(payload.bookId)
  }
  await onLibrarySelect(payload.materialId)
}

function toggleVinylPlayback(): void {
  playerRef.value?.togglePlayback()
}

const playerRef = ref<InstanceType<typeof AudioPlayer> | null>(null)
const heroRef = ref<HTMLElement | null>(null)
const resultCardRef = ref<HTMLElement | null>(null)
const textareaRef = ref<HTMLTextAreaElement | null>(null)

const draft = ref('')
const hintLevel = ref<HintLevel>(0)
const loop = ref(false)
const rate = ref(1)
const addedWords = ref<string[]>([])
const dictToken = ref<DiffToken | null>(null)
const dictOpen = ref(false)
const confirmDeleteOpen = ref(false)
const pendingDeleteId = ref<string | null>(null)
const addingAll = ref(false)
const addAllError = ref('')
const autoPlaySignal = ref(0)
const autoPlayArmed = ref(false)
const audioPlaying = ref(false)

/** 播放模式：sentence=单句精听区间播放，continuous=全篇连播（可随进度条自由定位）。 */
const playMode = ref<'sentence' | 'continuous'>('sentence')
const fullTrackCurrentMs = ref(0)
const scrubbingFullTrack = ref(false)
const intensiveQueue = ref<IntensiveQueueItem[]>([])
const markingIntensive = ref(false)
const onlyIntensiveFilter = ref(false)
const rawImportOpen = ref(false)
/** 已完成的重点精听队列条目（同一 queueId 只自动入复习一次）。 */
const completedIntensiveIds = ref<Record<string, boolean>>({})
/** 本次会话内每个句子已点开“看答案”的状态（key = sentenceId）。 */
const revealedSentenceIds = ref<Record<string, boolean>>({})
const collectingSentence = ref(false)
/** 本次会话内手动“收藏句子”的句子（key = sentenceId）。 */
const collectedSentenceIds = ref<Record<string, boolean>>({})

/** 考点挖空模式 + 影子跟读（Shadowing）状态。 */
const clozeMode = ref(false)
const shadowRecording = ref(false)
const shadowBusy = ref(false)
const shadowReport = ref<PronunciationReport | null>(null)
const shadowRecorder = new VoiceRecorder()

const CLOZE_STOP = new Set([
  'the',
  'and',
  'for',
  'that',
  'this',
  'with',
  'from',
  'have',
  'has',
  'had',
  'were',
  'been',
  'will',
  'would',
  'could',
  'should',
  'there',
  'their',
  'they',
  'them',
  'about',
  'which',
  'when',
  'where',
  'what',
  'while',
  'into',
  'than',
  'then',
  'also',
  'some',
])

const clozePreview = computed(() => {
  const text = currentContent.value.trim()
  if (!clozeMode.value || !text) return ''
  const parts = text.split(/(\s+)/)
  let blanked = 0
  return parts
    .map((part) => {
      if (!part.trim()) return part
      const match = part.match(/^([^A-Za-z0-9]*)([A-Za-z0-9'-]+)([^A-Za-z0-9]*)$/)
      if (!match) return part
      const [, pre = '', core = '', post = ''] = match
      const lower = core.toLowerCase()
      const isNumber = /\d/.test(core)
      const isKeyWord = isNumber || (core.length >= 5 && !CLOZE_STOP.has(lower))
      if (isKeyWord && blanked < 8) {
        blanked += 1
        return `${pre}${'_'.repeat(Math.min(8, Math.max(4, core.length)))}${post}`
      }
      return part
    })
    .join('')
})

async function toggleShadowing(): Promise<void> {
  if (!currentSentence.value || shadowBusy.value) return
  if (shadowRecording.value) {
    shadowRecording.value = false
    shadowBusy.value = true
    try {
      const audio = await shadowRecorder.stop()
      if (audio.durationSec < 0.4) {
        app.toast('info', '录音时间过短')
        return
      }
      shadowReport.value = await evaluatePronunciationOffline(
        currentSentence.value.content,
        Array.from(audio.wavBytes),
      )
    } catch (err) {
      app.toast('error', errorMessage(err, '离线跟读评估失败'))
    } finally {
      shadowBusy.value = false
    }
    return
  }
  shadowReport.value = null
  try {
    await shadowRecorder.start()
    shadowRecording.value = true
  } catch (err) {
    app.toast('error', errorMessage(err, '无法启动麦克风录音'))
  }
}

watch(
  () => currentSentence.value?.id,
  () => {
    if (shadowRecording.value) {
      shadowRecorder.cancel()
      shadowRecording.value = false
    }
    shadowReport.value = null
  },
)

onBeforeUnmount(() => {
  shadowRecorder.dispose()
})

const hintIcons: Record<1 | 2 | 3, Component> = { 1: Hash, 2: CaseSensitive, 3: Eye }
const emptyWave = buildWaveBars(7, 11).map((height) => Math.max(30, height))

const todayLabel = computed(() => formatDateLabel(Date.now()))
const currentMaterial = computed(() => listening.currentMaterial)
const currentSentence = computed(() => listening.currentSentence)
const currentContent = computed(() => currentSentence.value?.content ?? '')
const sentenceDuration = computed(() =>
  currentSentence.value
    ? Math.max(0, currentSentence.value.endMs - currentSentence.value.startMs)
    : 0,
)
const totalSentences = computed(
  () => listening.totalSentences || currentMaterial.value?.totalSentences || 0,
)
const practicedCount = computed(() =>
  Math.min(listening.practicedCount, totalSentences.value || listening.practicedCount),
)
const progressPercent = computed(() =>
  totalSentences.value > 0
    ? Math.round(Math.min(1, practicedCount.value / totalSentences.value) * 100)
    : 0,
)

const initialLoading = computed(() => !listening.materialsLoaded && !listening.materialsError)
const fullError = computed(
  () => Boolean(listening.materialsError) && listening.materials.length === 0,
)
const emptyMaterials = computed(
  () => listening.materialsLoaded && listening.materials.length === 0 && !listening.materialsError,
)
const showSentenceSkeleton = computed(
  () => listening.sentencesLoading && listening.sentences.length === 0 && !listening.sentencesError,
)
const sentenceError = computed(
  () =>
    Boolean(listening.sentencesError) &&
    listening.sentences.length === 0 &&
    !listening.sentencesLoading,
)
const staleError = computed(() => {
  if (listening.materials.length === 0) return ''
  if (listening.materialsError) return listening.materialsError
  if (listening.sentences.length > 0 && listening.sentencesError) return listening.sentencesError
  return ''
})

const audioSrc = computed(() => toAudioUrl(currentMaterial.value?.audioPath ?? ''))
/** 纯原文 TTS 材料：后端摘要可能带 audioSource，旧数据则根据 tts:// 伪路径识别。 */
const isTtsMaterial = computed(() => {
  const material = currentMaterial.value as ListeningMaterialSummary | null
  if (!material) return false
  if ((material.audioSource ?? '').trim().toLowerCase() === 'tts_transcript') return true
  return (material.audioPath ?? '').trim().toLowerCase().startsWith('tts://')
})
const isCurrentCollected = computed(() => {
  const sid = currentSentence.value?.id
  return Boolean(sid && collectedSentenceIds.value[sid])
})
const startMs = computed(() =>
  playMode.value === 'continuous' ? 0 : (currentSentence.value?.startMs ?? 0),
)
const endMs = computed(() =>
  playMode.value === 'continuous' ? null : (currentSentence.value?.endMs ?? null),
)
const totalAudioMs = computed(() => {
  const matDur = currentMaterial.value?.durationMs ?? 0
  const lastEnd = listening.sentences[listening.sentences.length - 1]?.endMs ?? 0
  return Math.max(matDur, lastEnd, 1)
})
const intensiveSentenceIds = computed(
  () =>
    new Set(intensiveQueue.value.filter((q) => q.status === 'pending').map((q) => q.sentenceId)),
)
const pendingIntensiveItems = computed(() =>
  intensiveQueue.value.filter((q) => q.status === 'pending'),
)
const isCurrentMarkedIntensive = computed(() => {
  const sid = currentSentence.value?.id
  return Boolean(sid && intensiveSentenceIds.value.has(sid))
})
const displayedSentences = computed(() => {
  if (!onlyIntensiveFilter.value) return listening.sentences
  return listening.sentences.filter((s) => intensiveSentenceIds.value.has(s.id))
})

const draftWordCount = computed(() => countDraftWords(draft.value))
const hintWords = computed(() =>
  buildHintWords(currentContent.value, hintLevel.value === 2 ? 2 : 1),
)
const hintCount = computed(() => countSentenceWords(currentContent.value))

const mistakeEntries = computed<MistakeEntry[]>(() => {
  const result = listening.diff
  if (!result) return []
  const tokens = result.tokens ?? []
  const fallbackWords = tokens.filter((token) => token.status !== 'correct').map(tokenDisplayWord)
  const sourceWords =
    result.mistakeWords && result.mistakeWords.length > 0 ? result.mistakeWords : fallbackWords
  const seen = new Set<string>()
  const entries: MistakeEntry[] = []
  for (const raw of sourceWords) {
    const word = (raw ?? '').trim()
    const key = word.toLowerCase()
    if (!word || seen.has(key)) continue
    const token = tokens.find(
      (item) => item.status !== 'correct' && tokenDisplayWord(item).toLowerCase() === key,
    )
    seen.add(key)
    entries.push({
      word,
      errorType: token?.status ?? 'spelling_error',
      token: token ?? { expected: word, actual: '', status: 'spelling_error' },
    })
  }
  return entries
})

const addedSet = computed(() => new Set(addedWords.value.map((word) => word.trim().toLowerCase())))
const remainingMistakes = computed(() =>
  mistakeEntries.value.filter((entry) => !addedSet.value.has(entry.word.toLowerCase())),
)

const dictWord = computed(() => (dictToken.value ? tokenDisplayWord(dictToken.value) : ''))
const dictErrorType = computed(() => {
  const status = dictToken.value?.status
  return status && status !== 'correct' ? status : 'spelling_error'
})
const dictSentenceId = computed(() => currentSentence.value?.id ?? '')
const isDictWordAdded = computed(
  () => Boolean(dictWord.value) && addedSet.value.has(dictWord.value.toLowerCase()),
)

/** 确认弹窗的目标：材料库可删除任意一份，顶部材料条只删除当前材料。 */
const deleteTarget = computed<MaterialSummary | null>(
  () =>
    listening.materials.find((item) => item.id === pendingDeleteId.value) ??
    listening.currentMaterial,
)

const deleteDescription = computed(() => {
  const material = deleteTarget.value
  if (!material) return ''
  const count = material.totalSentences || listening.totalSentences
  return `「${material.title}」的 ${count} 句字幕、听写进度与记录会一并删除；已加入错词本的卡片会保留，但会失去原句上下文。此操作无法撤销。`
})

/* -------------------------------- helpers -------------------------------- */

function prefersReducedMotion(): boolean {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

function scrollToHero(): void {
  heroRef.value?.scrollIntoView?.({
    behavior: prefersReducedMotion() ? 'auto' : 'smooth',
    block: 'start',
  })
}

function scrollResultIntoView(): void {
  resultCardRef.value?.scrollIntoView?.({
    behavior: prefersReducedMotion() ? 'auto' : 'smooth',
    block: 'nearest',
  })
}

function resetLocal(): void {
  draft.value = ''
  hintLevel.value = 0
  addedWords.value = []
  addingAll.value = false
  addAllError.value = ''
  dictOpen.value = false
  dictToken.value = null
}

function markAdded(word: string): void {
  const clean = (word ?? '').trim()
  if (!clean) return
  if (addedSet.value.has(clean.toLowerCase())) return
  addedWords.value = [...addedWords.value, clean]
}

/* -------------------------------- actions -------------------------------- */

async function handleImport(): Promise<void> {
  if (listening.importing) return
  listening.clearImportError()
  let audioPath: string | null = null
  let srtPath: string | null = null
  try {
    audioPath = await pickAudioFile()
    if (!audioPath) return
    srtPath = await pickSrtFile()
    if (!srtPath) return
  } catch (error) {
    app.toast('error', `打开文件选择器失败：${errorMessage(error, '请稍后重试')}`)
    return
  }
  autoPlayArmed.value = false
  const id = await listening.importMaterial({
    title: titleFromAudioPath(audioPath),
    audioPath,
    srtPath,
  })
  if (id) {
    resetLocal()
    app.toast('success', '材料已导入，开始精听吧')
  } else {
    app.toast('error', listening.importError ?? '材料导入失败，请检查音频与 SRT 字幕')
  }
}

/**
 * 裸音频确认入库后：刷新材料列表并选中新素材。
 * loadMaterials 在“原无选中材料”时可能已自动选中首项，此处补齐句子加载。
 */
async function onRawImported(materialId: string): Promise<void> {
  autoPlayArmed.value = false
  resetLocal()
  const listed = await listening.loadMaterials()
  if (!listed) {
    app.toast('error', listening.materialsError ?? '导入成功，但刷新材料列表失败，请重试')
    return
  }
  if (!listening.materials.some((item) => item.id === materialId)) {
    app.toast('error', '导入成功，但材料列表中未找到新素材，请手动刷新')
    return
  }
  if (listening.currentMaterialId !== materialId) {
    await listening.selectMaterial(materialId)
  } else {
    await listening.loadSelectedMaterial()
  }
  if (listening.currentMaterialId === materialId) {
    autoPlayArmed.value = false
    resetLocal()
    app.toast('success', '裸音频已切句并导入，可开始精听')
    await nextTick()
    scrollToHero()
  } else {
    app.toast('success', '裸音频已切句并导入')
  }
}

/** 从右侧本地语料库切换材料：复用 selectMaterial，并滚回/聚焦 hero 方便立刻开始。 */
async function onLibrarySelect(materialId: string): Promise<void> {
  if (listening.submitting || listening.deleting) return
  if (materialId === listening.currentMaterialId) {
    scrollToHero()
    return
  }
  autoPlayArmed.value = false
  resetLocal()
  await listening.selectMaterial(materialId)
  if (listening.currentMaterialId === materialId) {
    await nextTick()
    scrollToHero()
    heroRef.value?.focus?.({ preventScroll: true })
  }
}

/** 从本地语料库删除任意材料：先记录目标 id，确认弹窗按该材料展示标题与说明。 */
function openLibraryDelete(materialId: string): void {
  if (listening.deleting) return
  if (!listening.materials.some((item) => item.id === materialId)) return
  listening.clearDeleteError()
  pendingDeleteId.value = materialId
  confirmDeleteOpen.value = true
}

function openDeleteDialog(): void {
  listening.clearDeleteError()
  pendingDeleteId.value = listening.currentMaterialId
  confirmDeleteOpen.value = true
}

async function confirmDelete(): Promise<void> {
  const targetId = pendingDeleteId.value ?? listening.currentMaterialId
  if (!targetId) return
  const wasCurrent = targetId === listening.currentMaterialId
  const ok = await listening.deleteMaterialById(targetId)
  if (ok) {
    confirmDeleteOpen.value = false
    pendingDeleteId.value = null
    autoPlayArmed.value = false
    if (wasCurrent) resetLocal()
    app.toast('success', '材料已删除')
  } else {
    app.toast('error', listening.deleteError ?? '删除材料失败，请稍后重试')
  }
}

function onDeleteDialogOpenChange(open: boolean): void {
  confirmDeleteOpen.value = open
  if (!open && !listening.deleting) pendingDeleteId.value = null
}

function goToSentence(index: number, event?: MouseEvent): void {
  if (event) blurOnPointerClick(event)
  if (listening.submitting) return
  if (index < 0 || index >= listening.totalSentences) return
  if (index === listening.currentIndex) {
    scrollToHero()
    return
  }
  listening.setCurrentIndex(index)
  if (listening.currentIndex === index) {
    autoPlayArmed.value = true
    autoPlaySignal.value += 1
    scrollToHero()
  }
}

function goRelative(delta: number, event?: MouseEvent): void {
  goToSentence(listening.currentIndex + delta, event)
}

function onSelectFromNav(index: number): void {
  goToSentence(index)
}

function chooseHint(level: 1 | 2 | 3, event?: MouseEvent): void {
  if (event) blurOnPointerClick(event)
  const nextLevel = hintLevel.value === level ? ((level - 1) as HintLevel) : level
  const wasRevealed = hintLevel.value === 3
  hintLevel.value = nextLevel
  const sid = currentSentence.value?.id
  if (sid && (nextLevel === 3 || (wasRevealed && nextLevel < 3))) {
    // 只要在本次精听中看过答案，后续提交即视为 revealed_answer（即使收起提示）。
    revealedSentenceIds.value = { ...revealedSentenceIds.value, [sid]: true }
  }
}

function onTextareaKeydown(event: KeyboardEvent): void {
  if (matchesShortcut(event, 'submit_answer')) {
    event.preventDefault()
    void handleSubmit()
  }
}

async function handleSubmit(): Promise<void> {
  if (listening.submitting || !listening.currentSentence) return
  addAllError.value = ''
  const sentence = listening.currentSentence
  const result = await listening.submitDictation(draft.value)
  if (result) {
    await maybeAutoPromoteIntensive(sentence)
    await nextTick()
    scrollResultIntoView()
    window.setTimeout(scrollResultIntoView, 180)
    return
  }
  if (listening.submitError) {
    app.toast('error', `批改失败：${listening.submitError}`)
    await nextTick()
    textareaRef.value?.focus()
  }
}

/**
 * 默写通关智能入复习（5.2）：
 * - 重点精听队列中的句子，仅当累计 attempts >= 3 或本次看过答案（revealed）时才调用
 *   completeListeningIntensive(queueId, attempts, revealed, true) 自动生成盲听句卡；
 * - 1–2 遍全对不自动入队，由「收藏句子」手动调用 addReviewItem；
 * - 同一 queueId 只调用一次，避免重复入队。
 */
async function maybeAutoPromoteIntensive(sentence: SentenceSegment): Promise<void> {
  if (!sentence) return
  const item = pendingIntensiveItems.value.find((entry) => entry.sentenceId === sentence.id)
  if (!item || completedIntensiveIds.value[item.id]) return
  const progress = listening.progress.find((entry) => entry.seqIndex === sentence.seqIndex)
  const attempts = Math.max(1, Math.round(progress?.attempts ?? 1))
  const revealed = Boolean(revealedSentenceIds.value[sentence.id])
  if (attempts < 3 && !revealed) return
  try {
    const outcome = await completeListeningIntensive(item.id, attempts, revealed, true)
    completedIntensiveIds.value = { ...completedIntensiveIds.value, [item.id]: true }
    await loadIntensiveQueue()
    if (outcome.fsrsCardId) {
      app.toast(
        'success',
        revealed
          ? '本句看过答案，已自动加入盲听复习队列'
          : `本句经 ${attempts} 遍精听完成，已自动加入盲听复习队列`,
      )
    } else {
      app.toast('info', '本句已完成精听；1–2 遍全对不会自动入复习，可手动收藏句子')
    }
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', errorMessage(err, '自动加入盲听复习失败，可手动收藏句子'))
  }
}

/** 手动收藏当前句为盲听复习卡片（1–2 遍即全对时使用）。 */
async function handleCollectSentence(): Promise<void> {
  const sentence = listening.currentSentence
  if (!sentence || collectingSentence.value) return
  if (collectedSentenceIds.value[sentence.id]) {
    app.toast('info', '本句已经收藏，可在今日复习中查看')
    return
  }
  const content = sentence.content.trim()
  if (!content) {
    app.toast('error', '当前句没有可收藏的文本')
    return
  }
  collectingSentence.value = true
  try {
    const audioPath = (currentMaterial.value?.audioPath ?? '').trim()
    const sourceAudioPath =
      audioPath && !audioPath.toLowerCase().startsWith('tts://') ? audioPath : undefined
    await addReviewItem({
      itemType: 'sentence',
      text: content,
      note: '精听手动收藏',
      contextSentenceText: content,
      sourceAudioPath,
    })
    collectedSentenceIds.value = { ...collectedSentenceIds.value, [sentence.id]: true }
    app.toast('success', '已收藏到复习队列（盲听句卡）')
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', errorMessage(err, '收藏句子失败，请稍后重试'))
  } finally {
    collectingSentence.value = false
  }
}

function onTtsSelect(index: number): void {
  goToSentence(index)
}

async function handleRewrite(): Promise<void> {
  listening.resetResult()
  resetLocal()
  autoPlayArmed.value = false
  await nextTick()
  scrollToHero()
  textareaRef.value?.focus()
}

function handleReplayResult(event: MouseEvent): void {
  blurOnPointerClick(event)
  void playerRef.value?.replay()
}

function handleNext(): void {
  goToSentence(listening.currentIndex + 1)
}

async function handleRestart(): Promise<void> {
  listening.restartSegment()
  resetLocal()
  autoPlayArmed.value = false
  await nextTick()
  scrollToHero()
}

function openDict(token: DiffToken): void {
  dictToken.value = token
  dictOpen.value = true
}

function closeDict(): void {
  dictOpen.value = false
}

function onDictAdded(word: string): void {
  markAdded(word)
  void app.refreshOverview()
  app.toast('success', `「${word}」已加入复习队列`)
}

async function handleAddAll(): Promise<void> {
  const sentence = listening.currentSentence
  if (!sentence || addingAll.value) return
  const pending = remainingMistakes.value
  if (pending.length === 0) return
  addingAll.value = true
  addAllError.value = ''
  const succeeded: string[] = []
  const failed: string[] = []
  for (const entry of pending) {
    try {
      await addMistakeToFsrs(entry.word, sentence.id, entry.errorType)
      markAdded(entry.word)
      succeeded.push(entry.word)
    } catch (error) {
      failed.push(`${entry.word}：${errorMessage(error)}`)
    }
  }
  addingAll.value = false
  void app.refreshOverview()
  if (succeeded.length > 0) {
    app.toast('success', `已将 ${succeeded.length} 个错词加入复习队列`)
  }
  if (failed.length > 0) {
    addAllError.value = `有 ${failed.length} 个词未能加入：${failed.join('；')}`
    app.toast('error', addAllError.value)
  }
}

function findSentenceIndexAtMs(ms: number): number {
  const list = listening.sentences
  if (list.length === 0) return 0
  for (let i = 0; i < list.length; i += 1) {
    const seg = list[i]!
    if (ms >= seg.startMs && ms < seg.endMs) return i
  }
  if (ms < list[0]!.startMs) return 0
  for (let i = list.length - 1; i >= 0; i -= 1) {
    if (ms >= list[i]!.startMs) return i
  }
  return list.length - 1
}

function onPlayerTimeUpdate(ms: number): void {
  if (scrubbingFullTrack.value) return
  fullTrackCurrentMs.value = ms
  if (playMode.value === 'continuous' && listening.sentences.length > 0) {
    const idx = findSentenceIndexAtMs(ms)
    if (idx !== listening.currentIndex) {
      listening.setCurrentIndex(idx)
    }
  }
}

function onFullTrackInput(event: Event): void {
  scrubbingFullTrack.value = true
  const val = Number((event.target as HTMLInputElement).value)
  if (Number.isFinite(val)) {
    fullTrackCurrentMs.value = val
  }
}

async function onFullTrackChange(event: Event): Promise<void> {
  const val = Number((event.target as HTMLInputElement).value)
  scrubbingFullTrack.value = false
  if (!Number.isFinite(val)) return
  fullTrackCurrentMs.value = val
  const targetIdx = findSentenceIndexAtMs(val)
  if (playMode.value === 'continuous') {
    if (targetIdx !== listening.currentIndex) {
      listening.setCurrentIndex(targetIdx)
    }
    playerRef.value?.seek(val)
    if (!audioPlaying.value) {
      void playerRef.value?.play()
    }
    return
  }
  if (targetIdx !== listening.currentIndex) {
    listening.setCurrentIndex(targetIdx)
    await nextTick()
  }
  playerRef.value?.seek(val)
  void playerRef.value?.play()
}

function togglePlayMode(): void {
  const wasPlaying = audioPlaying.value
  const currentPos = fullTrackCurrentMs.value || currentSentence.value?.startMs || 0
  playMode.value = playMode.value === 'sentence' ? 'continuous' : 'sentence'
  void nextTick(() => {
    playerRef.value?.seek(
      playMode.value === 'continuous' ? currentPos : (currentSentence.value?.startMs ?? 0),
    )
    if (wasPlaying) void playerRef.value?.play()
  })
}

async function loadIntensiveQueue(): Promise<void> {
  const matId = listening.currentMaterialId
  if (!matId) {
    intensiveQueue.value = []
    return
  }
  try {
    intensiveQueue.value = await listListeningIntensiveQueue(matId)
  } catch {
    intensiveQueue.value = []
  }
}

async function handleToggleIntensiveMark(): Promise<void> {
  const matId = listening.currentMaterialId
  const sent = currentSentence.value
  if (!matId || !sent || markingIntensive.value) return
  markingIntensive.value = true
  try {
    const existing = pendingIntensiveItems.value.find((item) => item.sentenceId === sent.id)
    if (existing) {
      await completeListeningIntensive(existing.id, 1, false, false)
      completedIntensiveIds.value = { ...completedIntensiveIds.value, [existing.id]: true }
      await loadIntensiveQueue()
      app.toast('info', '已将该句移出重点精听队列')
    } else {
      const anchorMs = Math.round((sent.startMs + sent.endMs) / 2) + 1200
      await markListeningIntensive(matId, anchorMs, 0)
      await loadIntensiveQueue()
      app.toast('success', '已加入本篇重点精听队列')
    }
  } catch (err) {
    app.toast('error', errorMessage(err, '更新重点精听标记失败'))
  } finally {
    markingIntensive.value = false
  }
}

watch(
  () => listening.currentMaterialId,
  () => {
    onlyIntensiveFilter.value = false
    void loadIntensiveQueue()
  },
  { immediate: true },
)

watch(
  () => [listening.currentMaterialId, listening.currentIndex] as const,
  () => {
    resetLocal()
    if (!scrubbingFullTrack.value && currentSentence.value && playMode.value === 'sentence') {
      fullTrackCurrentMs.value = currentSentence.value.startMs
    }
  },
)

onMounted(() => {
  void listening.bootstrap()
  void loadListeningBookDetails()
})
</script>

<template>
  <div class="listen-page">
    <PageHeader eyebrow="" title="精听工作台" subtitle="把每一句听不懂，变成下一次听得懂。">
      <template #actions>
        <span class="date-pill">
          <CalendarDays :size="14" :stroke-width="1.8" aria-hidden="true" />
          {{ todayLabel }}
        </span>
        <button
          type="button"
          class="btn btn-secondary raw-import-btn"
          title="没有 SRT 字幕？导入裸音频，自动切句并转写为可编辑草稿"
          :disabled="listening.importing"
          @click="rawImportOpen = true"
        >
          <FileAudio :size="16" :stroke-width="2" aria-hidden="true" />
          导入裸音频
        </button>
        <button
          type="button"
          class="btn btn-primary import-btn"
          :disabled="listening.importing"
          @click="handleImport"
        >
          <LoaderCircle
            v-if="listening.importing"
            :size="16"
            class="animate-spin"
            aria-hidden="true"
          />
          <Upload v-else :size="16" :stroke-width="2" aria-hidden="true" />
          {{ listening.importing ? '正在导入…' : '导入材料' }}
        </button>
      </template>
    </PageHeader>

    <div v-if="listening.importError" class="inline-alert inline-alert--error mb-4" role="alert">
      <AlertCircle :size="16" :stroke-width="2" class="inline-alert__icon" aria-hidden="true" />
      <p class="inline-alert__body">
        <span class="font-semibold">导入没有完成：</span>{{ listening.importError }}
      </p>
      <button type="button" class="inline-alert__action" @click="listening.clearImportError()">
        关闭
      </button>
    </div>

    <!-- 首次加载：完整骨架 -->
    <div
      v-if="initialLoading"
      class="listen-skeleton"
      aria-busy="true"
      aria-label="正在加载精听材料"
    >
      <div class="paper-card sk-material">
        <div class="sk-material__row">
          <SkeletonBlock width="46%" height="26px" />
          <SkeletonBlock width="170px" height="12px" />
        </div>
        <SkeletonBlock width="100%" height="4px" radius="999px" />
      </div>
      <div class="listen-grid" :class="{ 'is-library-hidden': app.libraryHidden }">
        <div class="listen-main">
          <div class="sk-hero">
            <SkeletonBlock width="28%" height="10px" />
            <SkeletonBlock width="44%" height="26px" />
            <div class="sk-hero__row">
              <span class="skeleton sk-circle"></span>
              <div class="sk-hero__track">
                <SkeletonBlock height="46px" />
                <SkeletonBlock width="32%" height="10px" />
              </div>
            </div>
            <SkeletonBlock width="58%" height="34px" radius="999px" />
          </div>
          <div class="paper-card sk-card">
            <SkeletonBlock width="24%" height="10px" />
            <SkeletonBlock width="40%" height="24px" />
            <SkeletonBlock height="112px" radius="18px" />
            <div class="sk-card__foot">
              <SkeletonBlock width="160px" height="12px" />
              <SkeletonBlock width="108px" height="44px" />
            </div>
          </div>
        </div>
        <aside class="listen-aside">
          <div class="paper-card sk-side">
            <SkeletonBlock width="42%" height="20px" />
            <SkeletonBlock v-for="n in 5" :key="n" height="40px" radius="12px" />
          </div>
          <div class="paper-card sk-side sk-side--short">
            <SkeletonBlock width="38%" height="20px" />
            <SkeletonBlock height="112px" radius="14px" />
          </div>
        </aside>
      </div>
      <span class="sr-only">正在加载，请稍候…</span>
    </div>

    <!-- 材料加载失败 -->
    <StatePanel
      v-else-if="fullError"
      tone="error"
      title="材料加载失败"
      :description="listening.materialsError || '无法读取精听材料，请稍后重试。'"
    >
      <button
        type="button"
        class="btn btn-primary"
        :disabled="listening.materialsLoading"
        @click="listening.bootstrap()"
      >
        <LoaderCircle
          v-if="listening.materialsLoading"
          :size="16"
          class="animate-spin"
          aria-hidden="true"
        />
        <RefreshCw v-else :size="16" :stroke-width="2" aria-hidden="true" />
        重新加载
      </button>
      <button type="button" class="btn btn-secondary" @click="app.navigate('review')">
        去今日复习
        <ArrowRight :size="15" aria-hidden="true" />
      </button>
    </StatePanel>

    <!-- 没有任何材料 -->
    <StatePanel
      v-else-if="emptyMaterials"
      title="还没有精听材料"
      description="导入一段音频和对应的 SRT 字幕，从第一句开始，把模糊的声音听成清晰的词。"
    >
      <template #art>
        <div class="empty-art" aria-hidden="true">
          <span class="empty-art__halo"></span>
          <span class="empty-art__disc">
            <span class="empty-art__bars">
              <i
                v-for="(height, index) in emptyWave"
                :key="index"
                :style="{ height: `${height}%` }"
              ></i>
            </span>
          </span>
          <span class="empty-art__paper">
            <span class="empty-art__paper-tag">SENTENCE 01</span>
            <span class="empty-art__line"></span>
            <span class="empty-art__line empty-art__line--short"></span>
            <span class="empty-art__line empty-art__line--tiny"></span>
          </span>
          <span class="empty-art__spark"></span>
          <span class="empty-art__caption"></span>
        </div>
      </template>
      <button
        type="button"
        class="btn btn-primary"
        :disabled="listening.importing"
        @click="handleImport"
      >
        <LoaderCircle
          v-if="listening.importing"
          :size="16"
          class="animate-spin"
          aria-hidden="true"
        />
        <Upload v-else :size="16" :stroke-width="2" aria-hidden="true" />
        {{ listening.importing ? '正在导入…' : '导入第一份材料' }}
      </button>
      <button type="button" class="btn btn-secondary" @click="app.navigate('review')">
        去复习错词
        <ArrowRight :size="15" aria-hidden="true" />
      </button>
      <template #extra>
        <div class="format-chips">
          <span class="format-chips__label">支持的音频格式</span>
          <span v-for="format in AUDIO_FORMATS" :key="format" class="format-chip">
            {{ format }}
          </span>
        </div>
        <p class="format-note">还需要一份 UTF-8 编码的 SRT 字幕文件；导入后会自动按句切分。</p>
      </template>
    </StatePanel>

    <!-- 有材料 -->
    <template v-else>
      <section v-if="currentMaterial" class="material-bar paper-card" aria-label="当前精听材料">
        <div class="material-main">
          <div class="material-pick">
            <span class="material-label">
              <span class="material-label__dot" aria-hidden="true"></span>
              {{ currentBookContext ? currentBookContext.bookTitle : '精听材料' }}
            </span>
            <button
              type="button"
              class="material-picker-btn"
              :disabled="listening.submitting"
              @click="corpusModalOpen = true"
            >
              <span class="material-picker-btn__title">{{ currentMaterial.title }}</span>
              <span class="material-picker-btn__action">
                <Library :size="13" aria-hidden="true" />
                选题目
              </span>
            </button>
          </div>
          <div class="material-meta">
            <span>{{ totalSentences }} 句</span>
            <span class="material-meta__sep" aria-hidden="true">·</span>
            <span class="tabular-nums">{{ formatTime(currentMaterial.durationMs) }}</span>
            <span class="material-meta__sep" aria-hidden="true">·</span>
            <span>
              已练 <b class="tabular-nums">{{ practicedCount }}/{{ totalSentences }}</b>
            </span>
          </div>
          <div
            class="material-progress"
            role="progressbar"
            aria-label="本材料练习进度"
            aria-valuemin="0"
            :aria-valuemax="Math.max(1, totalSentences)"
            :aria-valuenow="practicedCount"
            :aria-valuetext="`已练 ${practicedCount} / ${totalSentences} 句`"
          >
            <span class="material-progress__fill" :style="{ width: `${progressPercent}%` }"></span>
          </div>
        </div>
        <button
          type="button"
          class="material-delete"
          aria-label="删除当前材料"
          title="删除当前材料"
          :disabled="listening.submitting || listening.deleting"
          @click="openDeleteDialog"
        >
          <Trash2 :size="16" :stroke-width="1.9" aria-hidden="true" />
        </button>
      </section>

      <div v-if="staleError" class="inline-alert inline-alert--info mb-4" role="status">
        <AlertCircle :size="16" class="inline-alert__icon" aria-hidden="true" />
        <p class="inline-alert__body">
          <span class="font-semibold">刷新没有成功，当前显示的是上一次的数据：</span
          >{{ staleError }}
        </p>
        <button type="button" class="inline-alert__action" @click="listening.retryLoad()">
          重试
        </button>
      </div>

      <!-- 句子加载失败 -->
      <StatePanel
        v-if="sentenceError"
        tone="error"
        title="句子加载失败"
        :description="listening.sentencesError || '无法读取这份材料的句子，请重试。'"
      >
        <button
          type="button"
          class="btn btn-primary"
          :disabled="listening.sentencesLoading"
          @click="listening.loadSelectedMaterial()"
        >
          <LoaderCircle
            v-if="listening.sentencesLoading"
            :size="16"
            class="animate-spin"
            aria-hidden="true"
          />
          <RefreshCw v-else :size="16" aria-hidden="true" />
          重新加载句子
        </button>
        <button type="button" class="btn btn-secondary" @click="handleImport">
          <Upload :size="15" aria-hidden="true" />
          导入新材料
        </button>
      </StatePanel>

      <!-- 句子加载骨架 -->
      <div
        v-else-if="showSentenceSkeleton"
        class="listen-skeleton"
        aria-busy="true"
        aria-label="正在加载句子"
      >
        <div class="listen-grid" :class="{ 'is-library-hidden': app.libraryHidden }">
          <div class="listen-main">
            <div class="sk-hero">
              <SkeletonBlock width="28%" height="10px" />
              <SkeletonBlock width="46%" height="26px" />
              <div class="sk-hero__row">
                <span class="skeleton sk-circle"></span>
                <div class="sk-hero__track">
                  <SkeletonBlock height="46px" />
                  <SkeletonBlock width="32%" height="10px" />
                </div>
              </div>
              <SkeletonBlock width="58%" height="34px" radius="999px" />
            </div>
            <div class="paper-card sk-card">
              <SkeletonBlock width="24%" height="10px" />
              <SkeletonBlock width="42%" height="24px" />
              <SkeletonBlock height="112px" radius="18px" />
              <div class="sk-card__foot">
                <SkeletonBlock width="160px" height="12px" />
                <SkeletonBlock width="108px" height="44px" />
              </div>
            </div>
          </div>
          <aside class="listen-aside">
            <div class="paper-card sk-side">
              <SkeletonBlock width="42%" height="20px" />
              <SkeletonBlock v-for="n in 5" :key="n" height="40px" radius="12px" />
            </div>
            <div class="paper-card sk-side sk-side--short">
              <SkeletonBlock width="38%" height="20px" />
              <SkeletonBlock height="112px" radius="14px" />
            </div>
          </aside>
        </div>
        <span class="sr-only">正在加载句子，请稍候…</span>
      </div>

      <!-- 主内容 -->
      <div
        v-else-if="currentSentence && currentMaterial"
        class="listen-grid"
        :class="{ 'is-library-hidden': isAsideCollapsed }"
      >
        <div class="listen-main">
          <!-- 纯原文 TTS 材料：逐句合成朗读 + 句子/精听标记导航 -->
          <section
            v-if="isTtsMaterial && currentMaterial"
            ref="heroRef"
            class="audio-hero vinyl-hero tts-hero"
            tabindex="-1"
            aria-label="原文 TTS 朗读与句子导航"
          >
            <TtsTranscriptPanel
              :key="currentMaterial.id"
              :material-id="currentMaterial.id"
              :sentences="listening.sentences"
              :current-index="listening.currentIndex"
              @select="onTtsSelect"
            />
            <div class="tts-hero-nav">
              <button
                type="button"
                class="hero-nav"
                :class="{ 'is-marked': isCurrentMarkedIntensive }"
                :disabled="markingIntensive"
                title="把本句加入或移出重点精听队列"
                @click="handleToggleIntensiveMark"
              >
                <BookmarkPlus :size="14" :stroke-width="2" aria-hidden="true" />
                {{ isCurrentMarkedIntensive ? '已标精听' : '标为精听' }}
              </button>
              <button
                type="button"
                class="hero-nav"
                :disabled="listening.isFirst || listening.submitting"
                :aria-label="listening.isFirst ? '已经是第一句' : '上一句'"
                :title="listening.isFirst ? '已经是第一句' : '上一句'"
                @click="goRelative(-1, $event)"
              >
                <ChevronLeft :size="14" :stroke-width="2" aria-hidden="true" />
                上一句
              </button>
              <button
                type="button"
                class="hero-nav hero-nav--next"
                :disabled="listening.isLast || listening.submitting"
                :aria-label="listening.isLast ? '已经是最后一句' : '下一句'"
                :title="listening.isLast ? '已经是最后一句' : '下一句'"
                @click="goRelative(1, $event)"
              >
                下一句
                <ChevronRight :size="14" :stroke-width="2" aria-hidden="true" />
              </button>
            </div>
          </section>

          <!-- 现代极简唱片机播放器 -->
          <section
            v-else
            ref="heroRef"
            class="audio-hero vinyl-hero"
            tabindex="-1"
            aria-label="精听唱片机播放器"
          >
            <div class="vinyl-stage">
              <button
                type="button"
                class="vinyl-disc-btn"
                :aria-label="audioPlaying ? '暂停播放' : '开始播放'"
                :title="audioPlaying ? '暂停播放' : '开始播放'"
                @click="toggleVinylPlayback"
              >
                <span class="vinyl-disc" :class="{ 'is-playing': audioPlaying }">
                  <span class="vinyl-disc__grooves" aria-hidden="true"></span>
                  <span class="vinyl-disc__label">
                    <span class="vinyl-disc__seq tabular-nums">
                      {{ pad2(listening.currentIndex + 1) }}
                    </span>
                    <Pause v-if="audioPlaying" :size="11" fill="currentColor" aria-hidden="true" />
                    <Play v-else :size="11" fill="currentColor" aria-hidden="true" />
                  </span>
                </span>
              </button>
              <svg
                class="vinyl-arm"
                :class="{ 'is-playing': audioPlaying }"
                width="44"
                height="62"
                viewBox="0 0 44 62"
                fill="none"
                aria-hidden="true"
              >
                <circle cx="34" cy="10" r="6" fill="#27272a" stroke="#52525b" stroke-width="1.5" />
                <path
                  d="M34 10 L26 42 L18 52"
                  stroke="#a1a1aa"
                  stroke-width="2.4"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
                <rect
                  x="13"
                  y="49"
                  width="7"
                  height="10"
                  rx="2"
                  transform="rotate(24 13 49)"
                  fill="#4f75ff"
                />
              </svg>
            </div>

            <div class="vinyl-controls">
              <header class="hero-head">
                <div class="hero-status">
                  <span
                    class="hero-pulse"
                    :class="{ 'is-playing': audioPlaying }"
                    aria-hidden="true"
                  ></span>
                  <span class="tabular-nums hero-seq">
                    {{ pad2(listening.currentIndex + 1) }} / {{ pad2(totalSentences) }}
                  </span>
                  <span class="hero-material truncate">{{ currentMaterial.title }}</span>
                </div>
                <span class="hero-duration tabular-nums">
                  <Clock3 :size="12" :stroke-width="1.75" aria-hidden="true" />
                  {{ formatTime(sentenceDuration) }}
                </span>
              </header>

              <AudioPlayer
                ref="playerRef"
                :audio-src="audioSrc"
                :start-ms="startMs"
                :end-ms="endMs"
                v-model:playback-rate="rate"
                v-model:loop="loop"
                :auto-play="autoPlayArmed"
                :auto-play-key="autoPlaySignal"
                theme="dark"
                hotkey="tab"
                hide-play-button
                label="本句音频"
                @play="audioPlaying = true"
                @pause="audioPlaying = false"
                @ended="audioPlaying = false"
                @time-update="onPlayerTimeUpdate"
              >
                <template #controls-end>
                  <button
                    type="button"
                    class="hero-nav"
                    :class="{ 'is-marked': isCurrentMarkedIntensive }"
                    :disabled="markingIntensive"
                    title="把本句加入或移出重点精听队列"
                    @click="handleToggleIntensiveMark"
                  >
                    <BookmarkPlus :size="14" :stroke-width="2" aria-hidden="true" />
                    {{ isCurrentMarkedIntensive ? '已标精听' : '标为精听' }}
                  </button>
                  <button
                    type="button"
                    class="hero-nav"
                    :disabled="listening.isFirst || listening.submitting"
                    :aria-label="listening.isFirst ? '已经是第一句' : '上一句'"
                    :title="listening.isFirst ? '已经是第一句' : '上一句'"
                    @click="goRelative(-1, $event)"
                  >
                    <ChevronLeft :size="14" :stroke-width="2" aria-hidden="true" />
                    上一句
                  </button>
                  <button
                    type="button"
                    class="hero-nav hero-nav--next"
                    :disabled="listening.isLast || listening.submitting"
                    :aria-label="listening.isLast ? '已经是最后一句' : '下一句'"
                    :title="listening.isLast ? '已经是最后一句' : '下一句'"
                    @click="goRelative(1, $event)"
                  >
                    下一句
                    <ChevronRight :size="14" :stroke-width="2" aria-hidden="true" />
                  </button>
                </template>

                <template #footer>
                  <div class="full-track-bar" aria-label="全篇音频拖拽进度条">
                    <button
                      type="button"
                      class="full-track-mode"
                      :class="{ 'is-continuous': playMode === 'continuous' }"
                      title="切换单句精听 / 全篇连播模式"
                      @click="togglePlayMode"
                    >
                      {{ playMode === 'continuous' ? '全篇连播' : '单句精听' }}
                    </button>
                    <span class="full-track-time tabular-nums">
                      {{ formatTime(fullTrackCurrentMs) }}
                    </span>
                    <input
                      type="range"
                      class="full-track-slider"
                      :min="0"
                      :max="totalAudioMs"
                      :value="Math.min(fullTrackCurrentMs, totalAudioMs)"
                      aria-label="拖动跳转到音频任意位置"
                      @input="onFullTrackInput"
                      @change="onFullTrackChange"
                    />
                    <span class="full-track-time tabular-nums">
                      {{ formatTime(totalAudioMs) }}
                    </span>
                  </div>
                </template>
              </AudioPlayer>
            </div>
          </section>

          <!-- 听写工作区 + 下方常驻反馈与提示区（消除底部留白） -->
          <section class="paper-card dictation-workspace" aria-label="听写与反馈区">
            <div class="dictation-compose">
              <header class="dictation-head">
                <div class="hint-buttons" role="group" aria-label="三级渐进提示">
                  <button
                    v-for="option in HINT_OPTIONS"
                    :key="option.level"
                    type="button"
                    class="hint-btn"
                    :class="{
                      'is-active': hintLevel === option.level,
                      'hint-btn--reveal': option.level === 3,
                    }"
                    :aria-pressed="hintLevel === option.level"
                    :title="option.description"
                    :disabled="listening.submitting || Boolean(listening.diff)"
                    @click="chooseHint(option.level, $event)"
                  >
                    <component
                      :is="hintIcons[option.level]"
                      :size="13"
                      :stroke-width="1.75"
                      aria-hidden="true"
                    />
                    <span>{{ option.label }}</span>
                  </button>
                </div>
                <div class="dictation-head__right">
                  <p class="dictation-counts tabular-nums">
                    {{ draftWordCount }} 词 · {{ draft.length }} 字符
                  </p>
                  <button
                    type="button"
                    class="collect-sentence-btn"
                    :class="{ 'is-collected': clozeMode }"
                    :aria-pressed="clozeMode"
                    :disabled="!currentSentence || Boolean(listening.diff)"
                    @click="clozeMode = !clozeMode"
                  >
                    <TextCursorInput :size="13" :stroke-width="1.8" aria-hidden="true" />
                    {{ clozeMode ? '挖空中' : '挖空' }}
                  </button>
                  <button
                    type="button"
                    class="collect-sentence-btn"
                    :class="{ 'is-collected': shadowRecording }"
                    :disabled="!currentSentence || shadowBusy"
                    @click="toggleShadowing"
                  >
                    <LoaderCircle
                      v-if="shadowBusy"
                      :size="13"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <Square v-else-if="shadowRecording" :size="12" aria-hidden="true" />
                    <Mic v-else :size="13" :stroke-width="1.8" aria-hidden="true" />
                    {{ shadowBusy ? '评估中…' : shadowRecording ? '停止跟读' : '跟读' }}
                  </button>
                  <button
                    type="button"
                    class="collect-sentence-btn"
                    :class="{ 'is-collected': isCurrentCollected }"
                    :disabled="collectingSentence || !currentSentence || listening.submitting"
                    :aria-pressed="isCurrentCollected"
                    :title="
                      isCurrentCollected
                        ? '本句已收藏到复习队列'
                        : '手动收藏本句为盲听复习卡片（1–2 遍即全对不会自动入队）'
                    "
                    @click="handleCollectSentence"
                  >
                    <LoaderCircle
                      v-if="collectingSentence"
                      :size="13"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <Star
                      v-else
                      :size="13"
                      :stroke-width="1.8"
                      :fill="isCurrentCollected ? 'currentColor' : 'none'"
                      aria-hidden="true"
                    />
                    {{
                      collectingSentence ? '收藏中…' : isCurrentCollected ? '已收藏' : '收藏句子'
                    }}
                  </button>
                </div>
              </header>

              <p v-if="clozeMode && clozePreview && !listening.diff" class="cloze-preview">
                {{ clozePreview }}
              </p>

              <label for="dictation-input" class="sr-only">听写输入</label>
              <textarea
                id="dictation-input"
                ref="textareaRef"
                v-model="draft"
                class="dictation-input"
                rows="3"
                placeholder="听写当前句子…"
                spellcheck="false"
                autocomplete="off"
                autocapitalize="off"
                autocorrect="off"
                :disabled="listening.submitting || Boolean(listening.diff)"
                :aria-invalid="listening.submitError ? 'true' : undefined"
                @keydown="onTextareaKeydown"
              ></textarea>

              <div
                v-if="listening.submitError"
                class="inline-alert inline-alert--error mt-2"
                role="alert"
              >
                <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
                <p class="inline-alert__body">
                  <span class="font-semibold">批改没有完成：</span>{{ listening.submitError }}
                </p>
                <button
                  type="button"
                  class="inline-alert__action"
                  @click="listening.clearSubmitError()"
                >
                  关闭
                </button>
              </div>

              <div v-if="shadowReport" class="shadow-result">
                <span class="shadow-score tabular-nums"
                  >跟读 {{ Math.round(shadowReport.score) }} 分</span
                >
                <span v-if="shadowReport.recognizedText" class="shadow-text">
                  {{ shadowReport.recognizedText }}
                </span>
                <span
                  v-for="tag in shadowReport.errorTags.slice(0, 4)"
                  :key="tag"
                  class="shadow-tag"
                >
                  {{ tag }}
                </span>
              </div>

              <div v-if="!listening.diff" class="dictation-foot">
                <span class="dictation-status"></span>
                <button
                  type="button"
                  class="btn btn-primary dictation-submit"
                  :disabled="listening.submitting"
                  @click="handleSubmit"
                >
                  <LoaderCircle
                    v-if="listening.submitting"
                    :size="15"
                    class="animate-spin"
                    aria-hidden="true"
                  />
                  <Sparkles v-else :size="15" :stroke-width="1.75" aria-hidden="true" />
                  {{ listening.submitting ? '批改中…' : '提交批改' }}
                </button>
              </div>
            </div>

            <!-- 下方 flex-1 常驻反馈与提示区 -->
            <div ref="resultCardRef" class="dictation-feedback scroll-soft">
              <!-- 已提交：原地展示 Diff 纠错对比结果 -->
              <template v-if="listening.diff">
                <div class="result-top">
                  <span v-if="listening.diff.mistakeWords.length === 0" class="result-perfect">
                    <Sparkles :size="13" :stroke-width="1.75" aria-hidden="true" />
                    全对
                  </span>
                  <span v-else class="result-count">
                    发现 <b class="tabular-nums">{{ mistakeEntries.length }}</b> 个错词
                  </span>
                  <div class="result-actions__secondary">
                    <button
                      v-if="!isTtsMaterial"
                      type="button"
                      class="btn btn-secondary btn-sm"
                      @click="handleReplayResult"
                    >
                      <RotateCcw :size="13" :stroke-width="1.75" aria-hidden="true" />
                      重播
                    </button>
                    <button type="button" class="btn btn-ghost btn-sm" @click="handleRewrite">
                      <SquarePen :size="13" :stroke-width="1.75" aria-hidden="true" />
                      重写
                    </button>
                  </div>
                </div>

                <DiffViewer
                  :result="listening.diff"
                  :added-words="addedWords"
                  @select-token="openDict"
                />

                <div v-if="addAllError" class="inline-alert inline-alert--error mt-3" role="alert">
                  <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
                  <p class="inline-alert__body">{{ addAllError }}</p>
                </div>

                <div class="result-actions">
                  <button
                    v-if="remainingMistakes.length > 0"
                    type="button"
                    class="btn btn-secondary btn-sm result-add-all"
                    :disabled="addingAll"
                    @click="handleAddAll"
                  >
                    <LoaderCircle
                      v-if="addingAll"
                      :size="13"
                      class="animate-spin"
                      aria-hidden="true"
                    />
                    <BookmarkPlus v-else :size="14" :stroke-width="1.75" aria-hidden="true" />
                    {{ addingAll ? '加入中…' : `全部加入复习（${remainingMistakes.length}）` }}
                  </button>
                  <span v-else-if="mistakeEntries.length > 0" class="result-added-note">
                    <CheckCircle2 :size="14" :stroke-width="1.75" aria-hidden="true" />
                    已全部加入复习
                  </span>

                  <div class="result-actions__primary">
                    <template v-if="listening.isLast">
                      <button type="button" class="btn btn-secondary btn-sm" @click="handleRestart">
                        <RefreshCw :size="13" :stroke-width="1.75" aria-hidden="true" />
                        再练一遍
                      </button>
                      <button
                        type="button"
                        class="btn btn-primary btn-sm"
                        @click="app.navigate('review')"
                      >
                        去复习
                        <ArrowRight :size="14" :stroke-width="1.75" aria-hidden="true" />
                      </button>
                    </template>
                    <button v-else type="button" class="btn btn-primary btn-sm" @click="handleNext">
                      下一句
                      <ArrowRight :size="14" :stroke-width="1.75" aria-hidden="true" />
                    </button>
                  </div>
                </div>
              </template>

              <!-- 未提交：展示渐进提示或待提交反馈占位 -->
              <template v-else-if="hintLevel > 0">
                <div class="hint-panel" :class="`hint-panel--${hintLevel}`" aria-live="polite">
                  <template v-if="hintLevel === 3">
                    <div class="hint-reveal">
                      <span class="hint-reveal__badge">
                        <Eye :size="12" :stroke-width="1.75" aria-hidden="true" />
                        原文
                      </span>
                      <p class="hint-reveal__text">{{ currentContent }}</p>
                    </div>
                  </template>
                  <template v-else>
                    <div class="hint-head">
                      <span class="hint-head__title">
                        <Lightbulb :size="13" :stroke-width="1.75" aria-hidden="true" />
                        {{ hintLevel === 1 ? `共 ${hintCount} 个词` : '首字母提示' }}
                      </span>
                    </div>
                    <div
                      class="hint-words"
                      :class="{ 'is-initial': hintLevel === 2 }"
                      :aria-label="hintLevel === 1 ? `本句共 ${hintCount} 个词` : '首字母提示'"
                    >
                      <span
                        v-for="(item, index) in hintWords"
                        :key="index"
                        class="hint-word"
                        :class="{ 'hint-word--initial': hintLevel === 2 }"
                      >
                        <template v-if="hintLevel === 2">
                          <b>{{ item.head }}</b><span>{{ item.tail }}</span>
                        </template>
                        <template v-else>{{ item.mask }}</template>
                      </span>
                    </div>
                  </template>
                </div>
              </template>

              <div v-else class="feedback-idle">
                <span class="feedback-idle__label tabular-nums">
                  本句共 {{ hintCount }} 词 · 已练 {{ practicedCount }} / {{ totalSentences }} 句
                </span>
                <span class="feedback-idle__sub">提交后将在此展示词级 Diff 对比与点词查词</span>
              </div>
            </div>
          </section>
        </div>

        <!-- 右侧单卡：顶部「选书/选 Test/Part」语料库小窗入口 + 下方「本段句子」列表 -->
        <aside v-if="!isAsideCollapsed" class="listen-aside" aria-label="语料选择与句子面板">
          <div class="paper-card aside-merged">
            <!-- 顶部选题目卡片（点击打开类似题库书架的小窗） -->
            <div class="aside-corpus-card">
              <div class="aside-corpus-card__top">
                <span class="aside-corpus-badge">
                  <BookOpen :size="11" aria-hidden="true" />
                  {{ currentBookContext ? currentBookContext.bookTitle : '本地语料' }}
                </span>
                <div class="aside-corpus-card__ops">
                  <button
                    type="button"
                    class="aside-pick-btn"
                    :disabled="listening.submitting || listening.deleting"
                    @click="corpusModalOpen = true"
                  >
                    <Library :size="12" :stroke-width="2" aria-hidden="true" />
                    <span>选择题目</span>
                  </button>
                  <button
                    type="button"
                    class="icon-btn aside-merged__hide"
                    aria-label="隐藏右侧栏"
                    title="隐藏右侧栏"
                    @click="app.setLibraryHidden(true)"
                  >
                    <PanelRightClose :size="15" :stroke-width="1.75" aria-hidden="true" />
                  </button>
                </div>
              </div>
              <p class="aside-corpus-title" :title="currentMaterial?.title">
                {{ currentMaterial?.title }}
              </p>
            </div>

            <!-- 本段句子标题条 -->
            <header class="aside-merged__head">
              <span class="aside-sentences-label">本段句子</span>
              <span class="aside-sentences-count tabular-nums">
                已练 {{ practicedCount }} / {{ listening.sentences.length }}
              </span>
            </header>

            <div class="aside-merged__body">
              <div v-if="pendingIntensiveItems.length > 0" class="intensive-filter-bar">
                <button
                  type="button"
                  class="intensive-filter-pill"
                  :class="{ 'is-active': !onlyIntensiveFilter }"
                  @click="onlyIntensiveFilter = false"
                >
                  全部 ({{ listening.sentences.length }})
                </button>
                <button
                  type="button"
                  class="intensive-filter-pill"
                  :class="{ 'is-active': onlyIntensiveFilter }"
                  @click="onlyIntensiveFilter = true"
                >
                  重点精听 ({{ pendingIntensiveItems.length }})
                </button>
              </div>
              <SentenceNav
                embedded
                :sentences="displayedSentences"
                :current-index="
                  onlyIntensiveFilter
                    ? displayedSentences.findIndex((s) => s.id === currentSentence?.id)
                    : listening.currentIndex
                "
                :progress-by-seq="listening.progressBySeq"
                :practiced-count="practicedCount"
                @select="
                  (idx) => {
                    const target = displayedSentences[idx]
                    if (!target) return
                    const fullIdx = listening.sentences.findIndex((s) => s.id === target.id)
                    if (fullIdx >= 0) onSelectFromNav(fullIdx)
                  }
                "
              />
            </div>
          </div>
        </aside>
      </div>

      <!-- 极端兜底：材料存在但没有任何句子 -->
      <StatePanel
        v-else
        tone="info"
        title="这份材料还没有可练习的句子"
        description="重新导入一份带 SRT 字幕的材料，或切换另一份材料继续。"
      >
        <button type="button" class="btn btn-primary" @click="handleImport">
          <Upload :size="15" aria-hidden="true" />
          导入材料
        </button>
      </StatePanel>
    </template>

    <DictPopup
      :open="dictOpen"
      :word="dictWord"
      :sentence-id="dictSentenceId"
      :error-type="dictErrorType"
      :added="isDictWordAdded"
      @close="closeDict"
      @added="onDictAdded"
    />

    <ConfirmDialog
      :open="confirmDeleteOpen"
      title="删除这份精听材料？"
      :description="deleteDescription"
      confirm-label="删除材料"
      cancel-label="保留材料"
      :loading="listening.deleting"
      :error="listening.deleteError"
      @update:open="onDeleteDialogOpenChange"
      @confirm="confirmDelete"
    />

    <RawAudioImportDialog v-model:open="rawImportOpen" @imported="onRawImported" />

    <ListeningCorpusModal
      :open="corpusModalOpen"
      :materials="listening.materials"
      :current-material-id="listening.currentMaterialId"
      :book-details="bookDetailsCache"
      :busy="listening.submitting || listening.deleting"
      @close="corpusModalOpen = false"
      @select="onCorpusModalSelect"
      @delete="openLibraryDelete"
      @import-srt="handleImport"
      @import-raw="rawImportOpen = true"
      @detail-loaded="onBookDetailLoaded"
    />
  </div>
</template>

<style scoped>
.date-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 40px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.01em;
  white-space: nowrap;
}

.raw-import-btn {
  margin-left: auto;
}

.import-btn {
  margin-left: 0;
}

/* ------------------------------- material bar ------------------------------ */

.material-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 14px;
  padding: 10px 10px 10px 16px;
  border-radius: 20px;
  overflow: hidden;
}

.material-main {
  display: grid;
  flex: 1 1 auto;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  column-gap: 18px;
  row-gap: 6px;
  min-width: 0;
}

.material-pick {
  min-width: 0;
}

.material-label {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 2px;
  color: var(--text-muted);
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.14em;
  line-height: 1;
}

.material-label__dot {
  width: 5px;
  height: 5px;
  border-radius: 999px;
  background: var(--accent);
}

.material-select-wrap {
  position: relative;
  display: flex;
  align-items: center;
  max-width: 100%;
}

.material-select {
  width: 100%;
  max-width: 100%;
  padding: 2px 28px 2px 0;
  border: 0;
  background: transparent;
  color: var(--text-primary);
  font-family: var(--font-editorial);
  font-size: 19px;
  font-weight: 600;
  line-height: 1.35;
  letter-spacing: -0.015em;
  text-overflow: ellipsis;
  cursor: pointer;
  appearance: none;
  -webkit-appearance: none;
}

.material-select:disabled {
  cursor: not-allowed;
  opacity: 0.6;
}

.material-select__chevron {
  position: absolute;
  top: 50%;
  right: 2px;
  color: var(--text-secondary);
  pointer-events: none;
  transform: translateY(-50%);
}

.material-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 2px 6px;
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 500;
  white-space: nowrap;
}

.material-meta b {
  color: var(--text-primary);
  font-weight: 700;
}

.material-meta__sep {
  opacity: 0.35;
}

.material-progress {
  grid-column: 1 / -1;
  height: 3px;
  margin-top: 2px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.material-progress__fill {
  display: block;
  height: 100%;
  min-width: 0;
  border-radius: inherit;
  background: var(--accent);
}

.material-delete {
  display: grid;
  flex: none;
  place-items: center;
  width: 40px;
  height: 40px;
  border: 1px solid transparent;
  border-radius: 12px;
  color: var(--text-muted);
  transition:
    background-color 0.2s ease,
    color 0.2s ease,
    border-color 0.2s ease;
}

.material-delete:hover:not(:disabled) {
  border-color: rgba(200, 77, 53, 0.16);
  background: rgba(244, 63, 94, 0.1);
  color: var(--accent);
}

.material-delete:disabled {
  opacity: 0.4;
}

/* ---------------------------------- layout --------------------------------- */

.listen-grid {
  display: grid;
  gap: 18px;
  align-items: start;
}

.listen-main {
  min-width: 0;
}

.listen-aside {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

@media (min-width: 768px) and (max-width: 1279px) {
  .listen-aside {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 18px;
    align-items: start;
  }
}

@media (min-width: 1280px) {
  /* 宽屏：材料选择由右侧「本地语料库」承担，顶部材料条隐藏避免重复。 */
  .material-bar {
    display: none;
  }
  .listen-grid {
    grid-template-columns: minmax(0, 1fr) 304px;
    gap: 18px;
  }
  .listen-grid.is-library-hidden {
    grid-template-columns: minmax(0, 1fr);
    max-width: 1040px;
    margin-inline: auto;
  }
  .listen-grid.is-library-hidden .listen-aside {
    display: none;
  }
  .listen-aside {
    position: sticky;
    top: 22px;
  }
}

/* ----------------------------------- hero ---------------------------------- */

.audio-hero {
  position: relative;
  margin-bottom: 14px;
  padding: 18px 24px 12px;
  overflow: hidden;
  border: 1px solid rgba(255, 253, 249, 0.1);
  border-radius: 28px;
  color: #ffffff;
  background: var(--hero-bg);
}

.audio-hero:focus {
  outline: none;
}

.hero-decor {
  position: absolute;
  inset: 0;
  z-index: 0;
  overflow: hidden;
  border-radius: inherit;
  pointer-events: none;
}

.hero-arc {
  position: absolute;
  border-radius: 999px;
  border: 1px solid var(--accent-border);
}

.hero-arc--a {
  top: -170px;
  right: -100px;
  width: 360px;
  height: 360px;
}

.hero-arc--b {
  top: -240px;
  right: -170px;
  width: 500px;
  height: 500px;
  border-color: var(--accent-border);
}

.hero-arc--c {
  top: -310px;
  right: -240px;
  width: 640px;
  height: 640px;
  border-color: var(--accent-border);
}

.hero-glow {
  position: absolute;
  top: -160px;
  right: -60px;
  width: 340px;
  height: 340px;
  border-radius: 999px;
  background: none;
}

.hero-head {
  position: relative;
  z-index: 1;
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 8px 16px;
  margin-bottom: 11px;
}

.hero-eyebrow {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--hero-muted);
  font-size: 10px;
  font-weight: 700;
  letter-spacing: 0.18em;
  line-height: 1;
  text-transform: uppercase;
}

.hero-pulse {
  width: 7px;
  height: 7px;
  margin-right: 1px;
  border-radius: 999px;
  background: var(--accent);
}

.hero-pulse.is-playing {
  background: var(--hero-accent);
}

.hero-eyebrow__slash {
  opacity: 0.4;
}

.hero-eyebrow__status {
  margin-left: 6px;
  padding-left: 10px;
  border-left: 1px solid rgba(255, 255, 255, 0.16);
  color: var(--accent);
  font-size: 9.5px;
  letter-spacing: 0.1em;
}

.hero-title {
  margin-top: 7px;
  color: #ffffff;
  font-size: 24px;
  font-weight: 600;
  line-height: 1.28;
  letter-spacing: -0.015em;
}

.hero-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  max-width: 100%;
}

.hero-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.1);
  color: var(--hero-fg);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.01em;
  white-space: nowrap;
}

.hero-pill--material {
  max-width: 220px;
  min-width: 0;
}

.hero-pill--material span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.hero-nav {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-height: 38px;
  padding: 7px 11px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.1);
  color: #ffffff;
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
  transition:
    background-color 0.2s ease,
    color 0.2s ease,
    opacity 0.2s ease,
    transform 0.18s ease;
}

.hero-nav:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.1);
}

.hero-nav:active:not(:disabled) {
  transform: scale(0.97);
}

.hero-nav:disabled {
  opacity: 0.3;
}

.hero-nav--next {
  border-color: transparent;
  background: var(--bg-surface);
  color: var(--text-primary);
}

.hero-nav--next:hover:not(:disabled) {
  background: #f7e1ad;
}

.hero-nav--next:disabled {
  border-color: rgba(255, 255, 255, 0.16);
  background: rgba(255, 255, 255, 0.1);
  color: #ffffff;
  opacity: 0.38;
}

.hero-foot {
  position: relative;
  z-index: 1;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 12px;
  margin-top: 8px;
}

.hero-hint {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  color: var(--hero-muted);
  font-size: 10px;
  line-height: 1.5;
}

.hero-hint__keys {
  align-items: center;
  gap: 5px;
}

.hero-kbd {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 20px;
  padding: 0 6px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  border-radius: 5px;
  background: rgba(255, 255, 255, 0.1);
  color: var(--hero-fg);
  font-family: 'Manrope Variable', sans-serif;
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.04em;
  line-height: 1;
}

.hero-hint__sep {
  opacity: 0.4;
}

.hero-last {
  color: var(--accent);
  font-size: 10px;
  line-height: 1.5;
}

/* -------------------------------- dictation -------------------------------- */

.dictation-card {
  padding: 18px 22px 16px;
  border-radius: 26px;
}

.dictation-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  margin-bottom: 11px;
}

.dictation-title {
  margin-top: 6px;
  color: var(--text-primary);
  font-size: 22px;
  font-weight: 600;
  line-height: 1.25;
  letter-spacing: -0.015em;
}

.hint-buttons {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
}

.hint-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-height: 36px;
  padding: 6px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  transition:
    background-color 0.2s ease,
    color 0.2s ease,
    border-color 0.2s ease,
    transform 0.18s ease;
}

.hint-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-surface);
  color: var(--text-primary);
}

.hint-btn:active:not(:disabled) {
  transform: scale(0.97);
}

.hint-btn:disabled {
  opacity: 0.5;
}

.hint-btn__num {
  display: inline-grid;
  place-items: center;
  width: 16px;
  height: 16px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 800;
  line-height: 1;
}

.hint-btn.is-active {
  border-color: var(--accent);
  background: var(--accent);
  color: #ffffff;
}

.hint-btn.is-active .hint-btn__num {
  background: rgba(255, 255, 255, 0.1);
  color: #ffffff;
}

.hint-btn--reveal.is-active {
  border-color: var(--accent);
  background: #f7e1ad;
  color: var(--sem-warn);
}

.hint-btn--reveal.is-active .hint-btn__num {
  background: rgba(92, 67, 16, 0.12);
  color: var(--sem-warn);
}

.hint-panel {
  margin-bottom: 13px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-sidebar);
}

.hint-panel--3 {
  border-color: #f1dca9;
  background: #fdf4dd;
}

.hint-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 10px;
  margin-bottom: 9px;
}

.hint-head__title {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.hint-head__tag {
  padding: 3px 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.04em;
  white-space: nowrap;
}

.hint-words {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px 13px;
  color: var(--text-primary);
  font-family: 'Manrope Variable', sans-serif;
  font-size: 16.5px;
  font-weight: 700;
  letter-spacing: 0.06em;
  line-height: 1.35;
}

.hint-word {
  white-space: nowrap;
}

.hint-word--initial {
  letter-spacing: 0.07em;
  color: var(--text-muted);
}

.hint-word--initial b {
  color: var(--text-primary);
  font-weight: 800;
}

.hint-reveal {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.hint-reveal__badge {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 22px;
  margin-top: 2px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--sem-warn);
  font-size: 9px;
  font-weight: 800;
  letter-spacing: 0.06em;
  white-space: nowrap;
}

.hint-reveal__text {
  min-width: 0;
  color: var(--sem-warn);
  font-size: 17px;
  font-weight: 500;
  line-height: 1.55;
  letter-spacing: -0.005em;
  overflow-wrap: anywhere;
}

.hint-note {
  margin-top: 7px;
  padding-left: 42px;
  color: rgba(122, 85, 24, 0.68);
  font-size: 10.5px;
  line-height: 1.5;
}

.dictation-input {
  display: block;
  width: 100%;
  min-height: 102px;
  padding: 15px 17px;
  resize: vertical;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-size: 17px;
  font-weight: 500;
  line-height: 1.7;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.dictation-input::placeholder {
  color: var(--text-muted);
  font-size: 15px;
  font-weight: 500;
}

.dictation-input:focus {
  border-color: var(--accent);
  background: var(--bg-surface);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.dictation-input:disabled {
  cursor: wait;
  opacity: 0.7;
}

.dictation-input[aria-invalid='true'] {
  border-color: #e79a86;
}

.cloze-preview {
  margin-bottom: 8px;
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-family: var(--font-editorial);
  font-size: 14px;
  line-height: 1.65;
}

.shadow-result {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin-top: 8px;
  padding: 7px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-canvas);
  font-size: 12px;
  color: var(--text-secondary);
}

.shadow-score {
  padding: 2px 8px;
  border-radius: var(--ui-radius-pill);
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
  font-weight: 600;
}

.shadow-text {
  color: var(--text-primary);
}

.shadow-tag {
  padding: 1px 7px;
  border-radius: var(--ui-radius-pill);
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
  font-size: 11px;
}

.dictation-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 16px;
  margin-top: 11px;
}

.dictation-meta {
  min-width: 0;
}

.dictation-counts {
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 500;
  line-height: 1.5;
}

.dictation-counts b {
  color: var(--text-primary);
  font-weight: 700;
}

.dictation-meta__dot {
  margin: 0 3px;
  opacity: 0.4;
}

.dictation-tip {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1.6;
}

.dictation-shortcut {
  align-items: center;
  gap: 3px;
}

.dictation-submit {
  min-width: 124px;
}

/* --------------------------------- result ---------------------------------- */

.result-card {
  padding: 18px 22px 16px;
  border-radius: 26px;
}

.result-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 8px 14px;
  margin-bottom: 12px;
}

.result-perfect {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--accent-border);
  border-radius: 999px;
  background: #edf6f1;
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 700;
  white-space: nowrap;
}

.result-count {
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
}

.result-count b {
  color: var(--accent);
  font-weight: 800;
}

.result-hint-row {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  margin-top: 11px;
  color: var(--text-secondary);
  font-size: 11px;
  line-height: 1.65;
}

.mistake-hint__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 22px;
  height: 22px;
  border-radius: 7px;
  background: var(--accent-soft);
  color: #8a5e1c;
}

.result-perfect__note {
  color: var(--text-secondary);
}

.result-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px dashed var(--border-subtle);
}

.result-actions__secondary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  margin-left: -8px;
}

.result-actions__primary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  margin-left: auto;
}

.result-added-note {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin-right: 3px;
  color: var(--sem-ok);
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.reveal-enter-active {
  transition: opacity 0.14s ease;
}

.reveal-leave-active {
  transition: opacity 0.1s ease;
}

.reveal-enter-from {
  opacity: 0;
}

.reveal-leave-to {
  opacity: 0;
}

/* ------------------------------ empty / skeleton --------------------------- */

.empty-art {
  position: relative;
  width: 250px;
  height: 154px;
  margin: 0 auto;
}

.empty-art__halo {
  position: absolute;
  inset: 8px 26px;
  border-radius: 999px;
  background: none;
}

.empty-art__disc {
  position: absolute;
  top: 8px;
  left: 12px;
  display: grid;
  place-items: center;
  width: 110px;
  height: 110px;
  border: 1px solid rgba(255, 255, 255, 0.12);
  border-radius: 999px;
  background: var(--hero-bg);
}

.empty-art__bars {
  display: flex;
  align-items: center;
  gap: 3px;
  width: 64px;
  height: 54px;
}

.empty-art__bars i {
  flex: 1 1 0;
  min-width: 4px;
  border-radius: 999px;
  background: #f7e1ad;
  opacity: 0.92;
}

.empty-art__bars i:nth-child(3n + 2) {
  opacity: 0.6;
}

.empty-art__bars i:nth-child(4) {
  background: var(--accent);
  opacity: 1;
}

.empty-art__paper {
  position: absolute;
  top: 32px;
  right: 2px;
  display: flex;
  flex-direction: column;
  gap: 7px;
  width: 140px;
  padding: 14px 14px 13px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  text-align: left;
  transform: rotate(4.5deg);
}

.empty-art__paper-tag {
  color: var(--accent);
  font-size: 7.5px;
  font-weight: 800;
  letter-spacing: 0.18em;
  line-height: 1;
}

.empty-art__line {
  width: 100%;
  height: 4px;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.empty-art__line--short {
  width: 74%;
}

.empty-art__line--tiny {
  width: 46%;
}

.empty-art__spark {
  position: absolute;
  top: 12px;
  right: 24px;
  width: 15px;
  height: 15px;
  border: 2px solid var(--accent-soft);
  border-radius: 999px;
  background: var(--accent);
}

.empty-art__caption {
  position: absolute;
  bottom: 2px;
  left: 8px;
  color: var(--text-muted);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 8px;
  font-weight: 700;
  letter-spacing: 0.18em;
}

.format-chips {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 5px;
}

.format-chips__label {
  margin-right: 3px;
  color: var(--text-muted);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.format-chip {
  display: inline-flex;
  align-items: center;
  height: 23px;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 7px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.06em;
}

.format-note {
  margin-top: 9px;
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1.6;
}

.listen-skeleton {
  min-height: 420px;
}

.sk-material {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-bottom: 18px;
  padding: 16px 18px;
  border-radius: 20px;
}

.sk-material__row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.sk-hero {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-height: 270px;
  margin-bottom: 18px;
  padding: 24px 26px;
  border-radius: 28px;
  background: var(--bg-subtle);
}

.sk-hero :deep(.skeleton) {
  background: var(--bg-surface);
}

.sk-hero__row {
  display: flex;
  align-items: center;
  gap: 16px;
  margin-top: 8px;
}

.sk-circle {
  display: block;
  flex: none;
  width: 58px;
  height: 58px;
  border-radius: 999px;
  background: var(--bg-surface);
}

.sk-hero__track {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 9px;
}

.sk-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 22px 24px;
  border-radius: 26px;
}

.sk-card__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-top: 2px;
}

.sk-side {
  display: flex;
  flex-direction: column;
  gap: 9px;
  padding: 18px 15px;
  border-radius: 22px;
}

.sk-side--short {
  gap: 12px;
}

/* -------------------------------- responsive ------------------------------- */

.hero-nav.is-marked {
  border-color: rgba(251, 191, 36, 0.55);
  background: rgba(251, 191, 36, 0.16);
  color: #fde68a;
}

.full-track-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid rgba(253, 251, 247, 0.12);
}

.full-track-mode {
  flex: none;
  height: 24px;
  padding: 0 9px;
  border: 1px solid rgba(253, 251, 247, 0.22);
  border-radius: 999px;
  background: rgba(253, 251, 247, 0.08);
  color: rgba(253, 251, 247, 0.88);
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
}

.full-track-mode.is-continuous {
  border-color: var(--accent);
  background: var(--accent);
  color: #ffffff;
}

.full-track-time {
  flex: none;
  font-size: 11px;
  color: rgba(253, 251, 247, 0.72);
  min-width: 36px;
}

.full-track-slider {
  flex: 1;
  min-width: 80px;
  height: 5px;
  accent-color: var(--accent);
  cursor: pointer;
}

.intensive-filter-bar {
  display: flex;
  gap: 6px;
  margin-bottom: 8px;
}

.intensive-filter-pill {
  flex: 1;
  height: 28px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.intensive-filter-pill.is-active {
  border-color: transparent;
  background: var(--accent-soft);
  color: var(--accent);
}

@media (max-width: 640px) {
  .date-pill {
    height: 44px;
    padding: 0 10px;
    font-size: 10px;
  }
  .material-bar {
    padding: 11px 8px 11px 14px;
    border-radius: 18px;
    margin-bottom: 14px;
  }
  .material-main {
    column-gap: 10px;
    row-gap: 5px;
  }
  .material-select {
    font-size: 17px;
    padding-right: 24px;
  }
  .material-meta {
    grid-column: 1 / -1;
    justify-content: flex-start;
    font-size: 10.5px;
  }
  .material-delete {
    width: 44px;
    height: 44px;
  }
  .audio-hero {
    padding: 18px 18px 13px;
    border-radius: 24px;
    margin-bottom: 14px;
  }
  .hero-head {
    margin-bottom: 14px;
    gap: 8px 10px;
  }
  .hero-title {
    font-size: 21px;
  }
  .hero-pill {
    height: 26px;
    padding: 0 8px;
    font-size: 9.5px;
  }
  .hero-pill--material {
    max-width: 165px;
  }
  .hero-eyebrow {
    font-size: 9.5px;
    letter-spacing: 0.14em;
    gap: 5px;
  }
  .hero-eyebrow__status {
    padding-left: 7px;
    margin-left: 2px;
    font-size: 9px;
  }
  .hero-nav {
    min-height: 44px;
    padding: 8px 10px;
    font-size: 11.5px;
  }
  .hero-foot {
    margin-top: 8px;
  }
  .dictation-card,
  .result-card {
    padding: 18px 16px 16px;
    border-radius: 22px;
  }
  .dictation-title {
    font-size: 20px;
  }
  .dictation-head {
    margin-bottom: 12px;
  }
  .hint-btn {
    min-height: 44px;
    padding: 6px 10px;
  }
  .dictation-input {
    min-height: 108px;
    padding: 13px 14px;
    border-radius: 16px;
    font-size: 16px;
  }
  .cloze-preview {
    margin-bottom: 8px;
    padding: 8px 12px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--ui-radius-md);
    background: var(--bg-canvas);
    color: var(--text-primary);
    font-family: var(--font-editorial);
    font-size: 14px;
    line-height: 1.65;
  }

  .shadow-result {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    padding: 7px 11px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--ui-radius-md);
    background: var(--bg-canvas);
    font-size: 12px;
    color: var(--text-secondary);
  }

  .shadow-score {
    padding: 2px 8px;
    border-radius: var(--ui-radius-pill);
    background: var(--accent-soft);
    color: var(--ui-accent-on-soft);
    font-weight: 600;
  }

  .shadow-text {
    color: var(--text-primary);
  }

  .shadow-tag {
    padding: 1px 7px;
    border-radius: var(--ui-radius-pill);
    background: var(--sem-warn-bg);
    color: var(--sem-warn);
    font-size: 11px;
  }

  .dictation-foot {
    flex-direction: column-reverse;
    align-items: stretch;
    gap: 11px;
    margin-top: 12px;
  }
  .dictation-submit {
    width: 100%;
  }
  .dictation-shortcut {
    display: none;
  }
  .hint-reveal__text {
    font-size: 16px;
  }
  .hint-note {
    padding-left: 0;
  }
  .result-actions {
    flex-direction: column;
    align-items: stretch;
    gap: 9px;
  }
  .result-actions__secondary {
    margin-left: -6px;
  }
  .result-actions__primary {
    margin-left: 0;
    justify-content: flex-start;
    width: 100%;
  }
  .result-actions__primary > .btn {
    flex: 1 1 auto;
  }
  .result-add-all {
    flex-basis: 100%;
  }
  .result-added-note {
    margin-right: auto;
  }
  .empty-art {
    transform: scale(0.92);
  }
  .listen-skeleton {
    min-height: 360px;
  }
  .sk-hero {
    padding: 18px;
    min-height: 240px;
    border-radius: 24px;
  }
  .sk-card {
    padding: 18px 16px;
    border-radius: 22px;
  }
}
.listen-page {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  overflow: hidden;
}

.listen-grid {
  flex: 1 1 0%;
  min-height: 0;
  overflow: hidden;
  align-items: stretch !important;
}

.listen-main {
  display: flex;
  flex-direction: column;
  min-height: 0;
  height: 100%;
  overflow-y: auto;
  padding-right: 2px;
}

.listen-aside {
  min-height: 0;
  max-height: calc(100vh - 148px);
  overflow: hidden;
}

@media (max-width: 1279px) {
  .listen-page {
    height: auto;
    overflow: visible;
  }
  .listen-grid {
    overflow: visible;
  }
  .listen-main {
    height: auto;
    overflow-y: visible;
    padding-right: 0;
  }
  .listen-aside {
    max-height: 400px;
  }
}

/* --------------------- Vinyl Turntable Hero Player --------------------- */

.vinyl-hero {
  display: flex;
  flex: none;
  align-items: center;
  gap: 20px;
  padding: 18px 20px !important;
  border-radius: 18px !important;
  background: var(--hero-bg) !important;
  border: 1px solid rgba(148, 163, 184, 0.16) !important;
  color: var(--hero-fg);
}

.vinyl-stage {
  position: relative;
  flex: none;
  width: 118px;
  height: 108px;
  display: flex;
  align-items: center;
  justify-content: flex-start;
}

.vinyl-disc-btn {
  position: relative;
  display: grid;
  place-items: center;
  width: 104px;
  height: 104px;
  padding: 0;
  border-radius: 999px;
  background: transparent;
  transition: transform 0.16s ease;
}

.vinyl-disc-btn:hover {
  transform: scale(1.025);
}

.vinyl-disc {
  position: relative;
  display: grid;
  place-items: center;
  width: 104px;
  height: 104px;
  border-radius: 999px;
  background: #141416;
  border: 2px solid #27272a;
}

.vinyl-disc.is-playing {
  border-color: var(--hero-accent);
}

.vinyl-disc__grooves {
  position: absolute;
  inset: 10px;
  border: 1px solid rgba(255, 255, 255, 0.08);
  border-radius: 999px;
  pointer-events: none;
}

.vinyl-disc__label {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  width: 38px;
  height: 38px;
  border-radius: 999px;
  background: #4f75ff;
  color: #ffffff;
  font-size: 10px;
  font-weight: 700;
  line-height: 1;
}

.vinyl-arm {
  position: absolute;
  top: 2px;
  right: -4px;
  pointer-events: none;
  transform-origin: 34px 10px;
  transform: rotate(-18deg);
  transition: transform 0.16s ease;
}

.vinyl-arm.is-playing {
  transform: rotate(4deg);
}

.vinyl-controls {
  flex: 1 1 0%;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.hero-status {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.hero-seq {
  color: var(--hero-accent);
  font-size: 12px;
  font-weight: 700;
  white-space: nowrap;
}

.hero-material {
  color: var(--hero-fg);
  font-size: 13px;
  font-weight: 500;
}

.hero-duration {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--hero-muted);
  font-size: 11.5px;
  white-space: nowrap;
}

/* ------------------ Dictation + Persistent Feedback Zone ------------------ */

.dictation-workspace {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
  border-radius: 18px;
}

.dictation-compose {
  flex: none;
  padding: 16px 18px 14px;
  border-bottom: 1px solid var(--border-subtle);
}

.dictation-feedback {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  gap: 12px;
  min-height: 140px;
  overflow-y: auto;
  padding: 16px 18px;
  background: var(--bg-sidebar);
}

.feedback-idle {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 110px;
  text-align: center;
}

.feedback-idle__label {
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 500;
}

.feedback-idle__sub {
  color: var(--text-muted);
  font-size: 12px;
}

.result-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

/* ----------------------- Merged Single Right Card ----------------------- */

.listen-aside {
  display: flex;
  flex-direction: column;
  min-height: 0;
  height: 100%;
}

.aside-merged {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  min-height: 0;
  height: 100%;
  overflow: hidden;
  border-radius: 18px;
}

.aside-corpus-card {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-surface);
}

.aside-corpus-card__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.aside-corpus-card__ops {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.aside-corpus-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 150px;
  height: 22px;
  padding: 0 7px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.aside-pick-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 9px;
  border: 1px solid var(--accent-border);
  border-radius: 7px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 650;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.aside-pick-btn:hover:not(:disabled) {
  background: var(--accent-solid);
  border-color: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.aside-corpus-title {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.35;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.material-picker-btn {
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  min-width: 0;
  height: 36px;
  padding: 0 10px 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 650;
  text-align: left;
  transition: border-color 0.14s ease;
}

.material-picker-btn:hover:not(:disabled) {
  border-color: var(--accent);
}

.material-picker-btn__title {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.material-picker-btn__action {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 650;
}

.aside-merged__head {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.aside-sentences-label {
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 650;
}

.aside-sentences-count {
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 600;
}

.aside-merged__hide {
  width: 26px;
  height: 26px;
}

.aside-merged__body {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
  padding: 10px 12px 12px;
}

.hero-nav.is-marked {
  border-color: rgba(251, 191, 36, 0.55);
  background: rgba(251, 191, 36, 0.16);
  color: #fde68a;
}

.full-track-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid rgba(253, 251, 247, 0.12);
}

.full-track-mode {
  flex: none;
  height: 24px;
  padding: 0 9px;
  border: 1px solid rgba(253, 251, 247, 0.22);
  border-radius: 999px;
  background: rgba(253, 251, 247, 0.08);
  color: rgba(253, 251, 247, 0.88);
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
}

.full-track-mode.is-continuous {
  border-color: var(--accent);
  background: var(--accent);
  color: #ffffff;
}

.full-track-time {
  flex: none;
  font-size: 11px;
  color: rgba(253, 251, 247, 0.72);
  min-width: 36px;
}

.full-track-slider {
  flex: 1;
  min-width: 80px;
  height: 5px;
  accent-color: var(--accent);
  cursor: pointer;
}

.intensive-filter-bar {
  display: flex;
  gap: 6px;
  margin-bottom: 8px;
}

.intensive-filter-pill {
  flex: 1;
  height: 28px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.intensive-filter-pill.is-active {
  border-color: transparent;
  background: var(--accent-soft);
  color: var(--accent);
}

@media (max-width: 640px) {
  .vinyl-hero {
    flex-direction: column;
    align-items: stretch;
  }
  .vinyl-stage {
    margin: 0 auto;
  }
}

/* --------------------- TTS transcript hero & sentence collect --------------------- */

.tts-hero {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 10px;
  padding: 18px 20px !important;
}

.tts-hero-nav {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 7px;
}

.dictation-head__right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 6px 8px;
}

.collect-sentence-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 30px;
  padding: 4px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.2;
  white-space: nowrap;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease;
}

.collect-sentence-btn:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.collect-sentence-btn.is-collected {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.collect-sentence-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
</style>
