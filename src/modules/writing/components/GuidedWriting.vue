<script setup lang="ts">
/**
 * 小作文引导 · 书信类（v1.4.0；v1.4.1 起提示只给关键词）：用户给题目 → AI 生成
 * 5–7 句中文内容 → 用户逐句写英文（每句提示只给 5–6 个关键词，不给句型/完整句子；
 * 提交后才显示参考句）→ 完成整篇书信。
 * 生成任务与草稿保存在 localStorage（`ielts-lite:guided-letter-v1`），不上传、不写 SQLite。
 */
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import {
  AlertCircle,
  ArrowLeft,
  ArrowRight,
  BookOpenCheck,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Lightbulb,
  LoaderCircle,
  Lock,
  Mail,
  RefreshCw,
  RotateCcw,
  ScanLine,
  WandSparkles,
} from 'lucide-vue-next'
import GecFeedback from './GecFeedback.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import { checkLocalGec, generateGuidedLetter } from '@/api/writing'
import { addWritingMistake } from '@/api/ai_coach'
import { useAppStore } from '@/stores/app'
import { matchesShortcut } from '@/composables/useShortcuts'
import { errorMessage } from '@/utils/errors'
import {
  GUIDED_LETTER_TYPE_LABELS,
  GUIDED_LETTER_TYPE_OPTIONS,
  guidedLetterTypeLabel,
  type GuidedLetter,
  type GuidedLetterType,
  type LocalGecResult,
} from '@/types/writing'
import {
  applyGecSuggestion,
  countWords,
  isAiNotConfigured,
  truncateForFsrs,
  type WritingMistakeErrorType,
} from '../utils'
import { pad2 } from '@/utils/format'

const STORAGE_KEY = 'ielts-lite:guided-letter-v1'
const FORM_KEY = 'ielts-lite:guided-letter-form-v1'
const MAX_TOPIC_CHARS = 600
/** v1.4.1：每句只有一个提示层级 —— 5–6 个关键词。 */
const MAX_HINTS = 1

const TOPIC_EXAMPLES: { label: string; type: GuidedLetterType; topic: string }[] = [
  {
    label: '邀请信 · 毕业典礼',
    type: 'invitation',
    topic: '给英国朋友 Tom 写信，邀请他下个月参加学校的毕业典礼，并介绍典礼的时间、地点和安排。',
  },
  {
    label: '感谢信 · 老师的帮助',
    type: 'thanks',
    topic: '给外教 Mrs. Smith 写一封感谢信，感谢她这学期在写作课上给你的耐心帮助和鼓励。',
  },
  {
    label: '建议信 · 备考雅思',
    type: 'advice',
    topic: '给正在准备雅思的朋友写一封建议信，就如何提高写作成绩给出三条具体建议。',
  },
  {
    label: '申请信 · 志愿者项目',
    type: 'application',
    topic: '给当地图书馆写一封申请信，申请参加暑期志愿者项目，并说明你的优势和时间安排。',
  },
]

interface GuidedDraft {
  version: 1
  letter: GuidedLetter
  answers: string[]
  submitted: boolean[]
  hintLevels: number[]
  currentIndex: number
  showSummary: boolean
}

const app = useAppStore()

const topicInput = ref('')
const letterType = ref<GuidedLetterType>('invitation')
const generating = ref(false)
const genError = ref('')
const genConfigError = ref(false)

const letter = ref<GuidedLetter | null>(null)
const answers = ref<string[]>([])
const submitted = ref<boolean[]>([])
const hintLevels = ref<number[]>([])
const currentIndex = ref(0)
const showSummary = ref(false)
const confirmReset = ref(false)
const referenceOpen = ref(false)

const inputError = ref('')
const gecResults = ref<Record<number, LocalGecResult | null>>({})
const gecCheckedText = ref<Record<number, string>>({})
const gecErrors = ref<Record<number, string>>({})
const gecLoadingIndex = ref<number | null>(null)
const addedWords = ref<string[]>([])

const topicRef = ref<HTMLTextAreaElement | null>(null)
const sentenceRef = ref<HTMLTextAreaElement | null>(null)

const sentenceCount = computed(() => letter.value?.sentences.length ?? 0)
const current = computed(() => letter.value?.sentences[currentIndex.value] ?? null)
const isLast = computed(() => currentIndex.value >= sentenceCount.value - 1)
const currentSubmitted = computed(() => Boolean(submitted.value[currentIndex.value]))
const completedCount = computed(() => submitted.value.filter(Boolean).length)
const allSubmitted = computed(
  () =>
    sentenceCount.value > 0 &&
    submitted.value.length === sentenceCount.value &&
    submitted.value.every(Boolean),
)
const progressPct = computed(() =>
  sentenceCount.value > 0 ? Math.round((completedCount.value / sentenceCount.value) * 100) : 0,
)
const currentHintLevel = computed(() => hintLevels.value[currentIndex.value] ?? 0)
const hintsExhausted = computed(() => currentHintLevel.value >= MAX_HINTS)
const hintButtonText = computed(() => {
  if (hintsExhausted.value) return '提示已查看'
  return '提示'
})
const hintButtonAria = computed(() => {
  if (hintsExhausted.value) return '提示已查看'
  return '提示：显示本句的 5–6 个关键词'
})
const hintHelper = computed(() => {
  if (currentHintLevel.value === 0) return '先独立写这一句；需要时再点「提示」看关键词。'
  return '已显示关键词；试着把它们组合成完整英文句子。'
})
const currentAnswer = computed<string>({
  get: () => answers.value[currentIndex.value] ?? '',
  set: (value: string) => {
    answers.value[currentIndex.value] = value
  },
})
const currentWordCount = computed(() => countWords(currentAnswer.value))
const totalWords = computed(() => answers.value.reduce((sum, text) => sum + countWords(text), 0))
const currentGec = computed<LocalGecResult | null>(
  () => gecResults.value[currentIndex.value] ?? null,
)
const currentGecText = computed(
  () => gecCheckedText.value[currentIndex.value] ?? currentAnswer.value,
)
const currentGecError = computed(() => gecErrors.value[currentIndex.value] ?? '')
const gecLoadingHere = computed(() => gecLoadingIndex.value === currentIndex.value)
const gecStale = computed(
  () => Boolean(currentGec.value) && currentGecText.value !== currentAnswer.value,
)
const canGoNext = computed(() => currentSubmitted.value && (!isLast.value || allSubmitted.value))
const navHint = computed(() => {
  if (!currentSubmitted.value) return '提交本句后，才能进入下一句。'
  if (isLast.value && !allSubmitted.value) {
    return `还有 ${sentenceCount.value - completedCount.value} 句未完成，可点上方句号补全。`
  }
  if (isLast.value) return '全部句子已完成，查看你的完整书信吧。'
  return '检查完这一句，继续下一句。'
})
const hasProgress = computed(
  () => answers.value.some((text) => text.trim().length > 0) || submitted.value.some(Boolean),
)
const assembledLetter = computed(() => {
  const source = letter.value
  if (!source) return ''
  const body = answers.value
    .map((text) => text.trim())
    .filter(Boolean)
    .join(' ')
  const parts = [
    source.salutation.trim(),
    '',
    body,
    '',
    source.closing.trim(),
    source.signature.trim(),
  ]
  return parts
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
})

function goAiSettings(): void {
  ;(app.navigate as unknown as (route: string) => void)('ai-settings')
}

function useExample(example: (typeof TOPIC_EXAMPLES)[number]): void {
  topicInput.value = example.topic
  letterType.value = example.type
  genError.value = ''
  genConfigError.value = false
  void nextTick(() => topicRef.value?.focus())
}

function onTopicKeydown(event: KeyboardEvent): void {
  if (matchesShortcut(event, 'submit_answer')) {
    event.preventDefault()
    void generate()
  }
}

function isGuidedLetter(value: unknown): value is GuidedLetter {
  if (!value || typeof value !== 'object') return false
  const candidate = value as Partial<GuidedLetter>
  if (candidate.guideType !== 'letter' || !Array.isArray(candidate.sentences)) return false
  if (candidate.sentences.length < 1 || candidate.sentences.length > 12) return false
  if (typeof candidate.salutation !== 'string' || typeof candidate.closing !== 'string')
    return false
  if (typeof candidate.signature !== 'string' || typeof candidate.title !== 'string') return false
  return candidate.sentences.every((item) => {
    if (!item || typeof item !== 'object') return false
    const sentence = item as unknown as Record<string, unknown>
    return (
      typeof sentence.promptCn === 'string' &&
      typeof sentence.referenceEn === 'string' &&
      Array.isArray(sentence.keyVocab)
    )
  })
}

function resetGecState(): void {
  gecResults.value = {}
  gecCheckedText.value = {}
  gecErrors.value = {}
  gecLoadingIndex.value = null
}

function clearLetterState(): void {
  letter.value = null
  answers.value = []
  submitted.value = []
  hintLevels.value = []
  currentIndex.value = 0
  showSummary.value = false
  confirmReset.value = false
  referenceOpen.value = false
  inputError.value = ''
  addedWords.value = []
  resetGecState()
}

function persistDraft(): void {
  try {
    if (!letter.value) {
      window.localStorage.removeItem(STORAGE_KEY)
      return
    }
    const payload: GuidedDraft = {
      version: 1,
      letter: letter.value,
      answers: answers.value,
      submitted: submitted.value,
      hintLevels: hintLevels.value,
      currentIndex: currentIndex.value,
      showSummary: showSummary.value,
    }
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(payload))
  } catch {
    // localStorage 不可用/已满时不影响练习，只是不再跨重启恢复草稿。
  }
}

function persistForm(): void {
  try {
    window.localStorage.setItem(
      FORM_KEY,
      JSON.stringify({ topic: topicInput.value, letterType: letterType.value }),
    )
  } catch {
    // ignore storage errors
  }
}

function restoreForm(): void {
  try {
    const raw = window.localStorage.getItem(FORM_KEY)
    if (!raw) return
    const data = JSON.parse(raw) as { topic?: unknown; letterType?: unknown }
    if (typeof data.topic === 'string') topicInput.value = data.topic.slice(0, MAX_TOPIC_CHARS)
    if (
      typeof data.letterType === 'string' &&
      GUIDED_LETTER_TYPE_OPTIONS.includes(data.letterType as GuidedLetterType)
    ) {
      letterType.value = data.letterType as GuidedLetterType
    }
  } catch {
    // ignore malformed form state
  }
}

function restoreDraft(): void {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return
    const data = JSON.parse(raw) as Partial<GuidedDraft>
    if (data.version !== 1 || !isGuidedLetter(data.letter)) {
      window.localStorage.removeItem(STORAGE_KEY)
      return
    }
    const restored = data.letter
    const count = restored.sentences.length
    const restoredAnswers = Array.from({ length: count }, (_, index) => {
      const value = Array.isArray(data.answers) ? data.answers[index] : ''
      return typeof value === 'string' ? value : ''
    })
    const restoredSubmitted = Array.from({ length: count }, (_, index) => {
      const value = Array.isArray(data.submitted) ? data.submitted[index] : false
      return value === true && restoredAnswers[index]!.trim().length > 0
    })
    const restoredHints = Array.from({ length: count }, (_, index) => {
      const value = Array.isArray(data.hintLevels) ? data.hintLevels[index] : 0
      return typeof value === 'number' && Number.isFinite(value)
        ? Math.max(0, Math.min(MAX_HINTS, Math.trunc(value)))
        : 0
    })
    const restoredIndex =
      typeof data.currentIndex === 'number' && Number.isFinite(data.currentIndex)
        ? Math.max(0, Math.min(count - 1, Math.trunc(data.currentIndex)))
        : 0
    letter.value = restored
    topicInput.value = restored.topic ?? ''
    letterType.value = GUIDED_LETTER_TYPE_OPTIONS.includes(restored.letterType as GuidedLetterType)
      ? (restored.letterType as GuidedLetterType)
      : 'invitation'
    answers.value = restoredAnswers
    submitted.value = restoredSubmitted
    hintLevels.value = restoredHints
    currentIndex.value = restoredIndex
    showSummary.value = data.showSummary === true && restoredSubmitted.every(Boolean)
    resetGecState()
  } catch {
    try {
      window.localStorage.removeItem(STORAGE_KEY)
    } catch {
      // ignore storage errors
    }
  }
}

onMounted(() => {
  restoreForm()
  restoreDraft()
})

watch([letter, answers, submitted, hintLevels, currentIndex, showSummary], () => persistDraft(), {
  deep: true,
})
watch([topicInput, letterType], () => persistForm())

function resetToForm(): void {
  const previousTopic = topicInput.value.trim() || letter.value?.topic || ''
  const previousType = letterType.value || 'invitation'
  clearLetterState()
  topicInput.value = previousTopic
  letterType.value = previousType
  void nextTick(() => topicRef.value?.focus())
}

function requestNewTopic(): void {
  if (hasProgress.value || allSubmitted.value) {
    confirmReset.value = true
    return
  }
  resetToForm()
}

function rewriteWhole(): void {
  if (!letter.value) return
  const count = letter.value.sentences.length
  answers.value = Array.from({ length: count }, () => '')
  submitted.value = Array.from({ length: count }, () => false)
  hintLevels.value = Array.from({ length: count }, () => 0)
  currentIndex.value = 0
  showSummary.value = false
  confirmReset.value = false
  referenceOpen.value = false
  inputError.value = ''
  addedWords.value = []
  resetGecState()
  void nextTick(() => sentenceRef.value?.focus())
}

async function generate(): Promise<void> {
  if (generating.value) return
  const topic = topicInput.value.trim()
  if (!topic) {
    genError.value = '请先输入作文题目，例如：给朋友写一封邀请信，邀请他参加毕业典礼。'
    genConfigError.value = false
    void nextTick(() => topicRef.value?.focus())
    return
  }
  genError.value = ''
  genConfigError.value = false
  generating.value = true
  try {
    const result = await generateGuidedLetter(topic, letterType.value)
    if (!isGuidedLetter(result) || result.sentences.length < 1) {
      throw new Error('AI 返回的小作文内容不完整，请重新生成')
    }
    const count = result.sentences.length
    letter.value = result
    answers.value = Array.from({ length: count }, () => '')
    submitted.value = Array.from({ length: count }, () => false)
    hintLevels.value = Array.from({ length: count }, () => 0)
    currentIndex.value = 0
    showSummary.value = false
    confirmReset.value = false
    referenceOpen.value = false
    inputError.value = ''
    addedWords.value = []
    resetGecState()
    await nextTick()
    sentenceRef.value?.focus()
  } catch (error) {
    genError.value = errorMessage(error, 'AI 生成小作文失败，请稍后重试')
    genConfigError.value = isAiNotConfigured(error)
    app.toast('error', `AI 生成失败：${genError.value}`)
  } finally {
    generating.value = false
  }
}

function selectSentence(index: number): void {
  if (index < 0 || index >= sentenceCount.value || index === currentIndex.value) {
    if (showSummary.value) {
      showSummary.value = false
    }
    return
  }
  currentIndex.value = index
  showSummary.value = false
  inputError.value = ''
  void nextTick(() => sentenceRef.value?.focus())
}

function nextHint(): void {
  if (!current.value || hintsExhausted.value) return
  const next = [...hintLevels.value]
  next[currentIndex.value] = Math.min(MAX_HINTS, (next[currentIndex.value] ?? 0) + 1)
  hintLevels.value = next
}

function onAnswerInput(): void {
  if (inputError.value) inputError.value = ''
}

function onAnswerKeydown(event: KeyboardEvent): void {
  if (matchesShortcut(event, 'submit_answer')) {
    event.preventDefault()
    void submitSentence()
  }
}

async function runGec(index: number, text: string): Promise<void> {
  gecLoadingIndex.value = index
  gecErrors.value[index] = ''
  try {
    const result = await checkLocalGec(text)
    gecResults.value[index] = result
    gecCheckedText.value[index] = text
  } catch (error) {
    gecErrors.value[index] = errorMessage(error, '本地预检暂时不可用，请稍后重试')
    app.toast('error', `本地预检失败：${gecErrors.value[index]}`)
  } finally {
    if (gecLoadingIndex.value === index) gecLoadingIndex.value = null
  }
}

async function submitSentence(): Promise<void> {
  if (gecLoadingIndex.value !== null) return
  const index = currentIndex.value
  const text = answers.value[index] ?? ''
  if (!text.trim()) {
    inputError.value = '先写下这一句的英文，再提交。'
    void nextTick(() => sentenceRef.value?.focus())
    return
  }
  inputError.value = ''
  const nextSubmitted = [...submitted.value]
  nextSubmitted[index] = true
  submitted.value = nextSubmitted
  await runGec(index, text)
}

async function retryGec(): Promise<void> {
  const index = currentIndex.value
  if (!answers.value[index]?.trim()) return
  await runGec(index, answers.value[index] ?? '')
}

function rewriteCurrent(): void {
  const index = currentIndex.value
  const nextAnswers = [...answers.value]
  nextAnswers[index] = ''
  answers.value = nextAnswers
  const nextSubmitted = [...submitted.value]
  nextSubmitted[index] = false
  submitted.value = nextSubmitted
  const nextResults = { ...gecResults.value }
  delete nextResults[index]
  gecResults.value = nextResults
  const nextChecked = { ...gecCheckedText.value }
  delete nextChecked[index]
  gecCheckedText.value = nextChecked
  const nextErrors = { ...gecErrors.value }
  delete nextErrors[index]
  gecErrors.value = nextErrors
  inputError.value = ''
  void nextTick(() => sentenceRef.value?.focus())
}

async function applyIssue(issueIndex: number, suggestion: string): Promise<void> {
  if (!currentGec.value || gecStale.value) return
  const issue = currentGec.value.issues[issueIndex]
  if (!issue) return
  const index = currentIndex.value
  const nextText = applyGecSuggestion(answers.value[index] ?? '', issue, suggestion)
  if (nextText === (answers.value[index] ?? '')) return
  answers.value[index] = nextText
  inputError.value = ''
  await runGec(index, nextText)
}

function isAddedWord(word: string): boolean {
  const key = (word ?? '').trim().toLowerCase()
  return Boolean(key) && addedWords.value.includes(key)
}

async function addWord(rawWord: string, errorType: WritingMistakeErrorType): Promise<void> {
  const word = truncateForFsrs(rawWord, 100)
  const key = word.toLowerCase()
  if (!word || isAddedWord(word)) return
  try {
    await addWritingMistake(word, errorType)
    if (!addedWords.value.includes(key)) addedWords.value = [...addedWords.value, key]
    app.toast('success', '已加入复习队列')
  } catch (error) {
    app.toast('error', `加入复习失败：${errorMessage(error)}`)
  }
}

function onAddWord(word: string, errorType: WritingMistakeErrorType): void {
  void addWord(word, errorType)
}

function prevSentence(): void {
  if (currentIndex.value <= 0) return
  selectSentence(currentIndex.value - 1)
}

function goNext(): void {
  if (!canGoNext.value) return
  if (!isLast.value) {
    selectSentence(currentIndex.value + 1)
    return
  }
  if (allSubmitted.value) {
    showSummary.value = true
    referenceOpen.value = false
    confirmReset.value = false
    void nextTick(() => {
      document
        .querySelector('.guided-complete')
        ?.scrollIntoView({ block: 'start', behavior: 'smooth' })
    })
  }
}

function backToSentences(): void {
  showSummary.value = false
  referenceOpen.value = false
}

async function copyLetter(): Promise<void> {
  try {
    await navigator.clipboard.writeText(assembledLetter.value)
    app.toast('success', '已复制完整书信')
  } catch {
    app.toast('error', '复制失败，请手动选择文字复制')
  }
}
</script>

<template>
  <div class="guided">
    <!-- ============================== 1. 出题 ============================== -->
    <template v-if="!letter">
      <section class="paper-card guided-setup" aria-label="书信引导出题">
        <form class="guided-form" novalidate @submit.prevent="generate">
          <div class="guided-field">
            <div class="guided-field__labelrow">
              <label for="guided-topic" class="guided-label">书信题目</label>
              <span class="guided-counter tabular-nums"
                >{{ topicInput.length }} / {{ MAX_TOPIC_CHARS }}</span
              >
            </div>
            <textarea
              id="guided-topic"
              ref="topicRef"
              v-model="topicInput"
              class="guided-topic"
              aria-label="作文题目"
              rows="3"
              :maxlength="MAX_TOPIC_CHARS"
              placeholder="输入书信题目与要点…"
              :disabled="generating"
              @keydown="onTopicKeydown"
            ></textarea>
            <div class="guided-examples" role="group" aria-label="示例题目">
              <button
                v-for="example in TOPIC_EXAMPLES"
                :key="example.label"
                type="button"
                class="guided-example"
                :disabled="generating"
                @click="useExample(example)"
              >
                {{ example.label }}
              </button>
            </div>
          </div>

          <div class="guided-form__row">
            <div class="guided-field guided-field--type">
              <label for="guided-letter-type" class="guided-label">类型</label>
              <select
                id="guided-letter-type"
                v-model="letterType"
                class="guided-select"
                aria-label="书信类型"
                :disabled="generating"
              >
                <option v-for="type in GUIDED_LETTER_TYPE_OPTIONS" :key="type" :value="type">
                  {{ GUIDED_LETTER_TYPE_LABELS[type] }}
                </option>
              </select>
            </div>
            <button
              type="submit"
              class="btn btn-primary guided-generate-btn"
              :disabled="generating || !topicInput.trim()"
            >
              <LoaderCircle v-if="generating" :size="16" class="animate-spin" aria-hidden="true" />
              <WandSparkles v-else :size="16" :stroke-width="1.9" aria-hidden="true" />
              {{ generating ? '生成中…' : '生成逐句引导' }}
            </button>
          </div>

          <div v-if="genError" class="guided-error" role="alert">
            <AlertCircle :size="16" :stroke-width="2" aria-hidden="true" />
            <div class="min-w-0 flex-1">
              <p class="guided-error__title">AI 出题没有完成</p>
              <p class="guided-error__text">{{ genError }}</p>
              <div class="guided-error__actions">
                <button
                  v-if="genConfigError"
                  type="button"
                  class="btn btn-primary btn-sm"
                  @click="goAiSettings"
                >
                  去配置 Copilot
                </button>
                <button
                  v-else
                  type="button"
                  class="btn btn-secondary btn-sm"
                  :disabled="generating"
                  @click="generate"
                >
                  <RefreshCw :size="13" :stroke-width="2" aria-hidden="true" />
                  重试生成
                </button>
              </div>
            </div>
          </div>
        </form>

        <div
          v-if="generating"
          class="guided-generating"
          aria-busy="true"
          aria-label="AI 正在生成逐句内容"
        >
          <div class="guided-generating__head">
            <LoaderCircle :size="17" class="animate-spin" aria-hidden="true" />
            <div>
              <p class="guided-generating__title">AI 正在把题目拆成逐句内容…</p>
              <p class="guided-generating__hint">
                通常需要几秒，请稍候；生成后你只需要一句一句写。
              </p>
            </div>
          </div>
          <SkeletonBlock height="66px" radius="14px" />
          <SkeletonBlock width="72%" height="20px" />
          <SkeletonBlock width="48%" height="14px" />
          <div class="guided-generating__grid">
            <SkeletonBlock height="80px" radius="14px" />
            <SkeletonBlock height="80px" radius="14px" />
          </div>
        </div>
      </section>
    </template>

    <!-- ============================== 2. 完成整篇 ============================== -->
    <template v-else-if="letter && showSummary && allSubmitted">
      <section class="paper-card guided-complete" aria-labelledby="guided-complete-title">
        <div class="guided-complete__head">
          <div class="min-w-0">
            <p class="eyebrow">已完成</p>
            <h3 id="guided-complete-title" class="guided-title font-editorial">你的书信写完了</h3>
            <p class="guided-lead">
              共 {{ sentenceCount }} 句 ·
              {{ totalWords }} 词。对照参考范文，看看哪些表达可以下次直接用上。
            </p>
          </div>
          <span class="guided-complete__medal" aria-hidden="true">
            <Check :size="26" :stroke-width="2.4" />
          </span>
        </div>
        <div class="guided-complete__meta">
          <span class="guided-tag">
            <Mail :size="13" :stroke-width="1.9" aria-hidden="true" />
            {{ guidedLetterTypeLabel(letter.letterType) }} · 小作文
          </span>
          <span class="guided-tag guided-tag--soft">{{ letter.title }}</span>
        </div>
      </section>

      <section class="paper-card guided-letter-paper" aria-label="你的完整书信">
        <header class="guided-letter-paper__head">
          <div>
            <p class="eyebrow">你的作文</p>
            <h4 class="guided-section-title font-editorial">你的书信</h4>
          </div>
          <button type="button" class="btn btn-secondary btn-sm guided-copy" @click="copyLetter">
            <Copy :size="14" :stroke-width="1.9" aria-hidden="true" />
            复制全文
          </button>
        </header>
        <div class="guided-letter-paper__body font-editorial">{{ assembledLetter }}</div>
      </section>

      <div class="guided-summary-actions">
        <button type="button" class="btn btn-secondary guided-back" @click="backToSentences">
          <ArrowLeft :size="15" :stroke-width="1.9" aria-hidden="true" />
          返回逐句检查
        </button>
        <button type="button" class="btn btn-secondary guided-rewrite" @click="rewriteWhole">
          <RotateCcw :size="15" :stroke-width="1.9" aria-hidden="true" />
          重写这一篇
        </button>
        <button type="button" class="btn btn-primary guided-change-topic" @click="requestNewTopic">
          <RefreshCw :size="15" :stroke-width="1.9" aria-hidden="true" />
          换一个题目
        </button>
      </div>

      <div v-if="confirmReset" class="paper-card guided-reset-confirm" role="alert">
        <p><b>换一个题目？</b>当前这篇已完成的书信与草稿会被清空，返回出题页重新输入。</p>
        <div class="guided-reset-confirm__actions">
          <button type="button" class="btn btn-secondary btn-sm" @click="confirmReset = false">
            继续看这篇
          </button>
          <button
            type="button"
            class="btn btn-primary btn-sm guided-reset-yes"
            @click="resetToForm"
          >
            换一个题目
          </button>
        </div>
      </div>

      <section
        class="paper-card guided-reference-letter"
        aria-labelledby="guided-reference-letter-title"
      >
        <div class="guided-reference-letter__head">
          <div>
            <p class="eyebrow">参考范文</p>
            <h4 id="guided-reference-letter-title" class="guided-section-title font-editorial">
              参考范文
            </h4>
          </div>
          <button
            type="button"
            class="btn btn-secondary btn-sm guided-ref-toggle"
            :aria-expanded="referenceOpen"
            @click="referenceOpen = !referenceOpen"
          >
            <BookOpenCheck :size="14" :stroke-width="1.9" aria-hidden="true" />
            {{ referenceOpen ? '收起参考范文' : '查看参考范文' }}
          </button>
        </div>
        <div v-if="referenceOpen" class="guided-reference-letter__body">
          <p class="guided-reference-letter__text">{{ letter.referenceLetter }}</p>
        </div>
      </section>

      <section
        v-if="letter.tips.length"
        class="paper-card guided-tips"
        aria-labelledby="guided-tips-title"
      >
        <p class="eyebrow">写作提示</p>
        <h4 id="guided-tips-title" class="guided-section-title font-editorial">写给这道题的提醒</h4>
        <ul class="guided-tips__list">
          <li v-for="(tip, index) in letter.tips" :key="index">{{ tip }}</li>
        </ul>
      </section>
    </template>

    <!-- ============================== 3. 逐句引导 ============================== -->
    <template v-else-if="letter">
      <section class="paper-card guided-overview" aria-labelledby="guided-letter-title">
        <div class="guided-overview__top">
          <div class="guided-overview__meta">
            <span class="guided-tag">
              <Mail :size="13" :stroke-width="1.9" aria-hidden="true" />
              {{ guidedLetterTypeLabel(letter.letterType) }} · 小作文
            </span>
            <span class="guided-tag guided-tag--soft tabular-nums">
              第 {{ pad2(currentIndex + 1) }} / {{ pad2(sentenceCount) }} 句
            </span>
          </div>
          <button
            type="button"
            class="guided-link-btn guided-reroll"
            :disabled="generating"
            @click="requestNewTopic"
          >
            <RefreshCw :size="13" :stroke-width="1.9" aria-hidden="true" />
            重新出题
          </button>
        </div>
        <h3 id="guided-letter-title" class="guided-title font-editorial">{{ letter.title }}</h3>
        <p class="guided-topic-text"><span>题目</span>{{ letter.topic }}</p>

        <div class="guided-progress">
          <div class="guided-progress__head">
            <span>完成进度</span>
            <b class="tabular-nums">{{ completedCount }} / {{ sentenceCount }} 句</b>
          </div>
          <div
            class="guided-progress__track"
            role="progressbar"
            aria-label="小作文完成进度"
            :aria-valuenow="completedCount"
            aria-valuemin="0"
            :aria-valuemax="sentenceCount"
          >
            <span :style="{ width: `${progressPct}%` }"></span>
          </div>
          <div class="guided-steps" role="group" aria-label="逐句进度">
            <button
              v-for="(sentence, index) in letter.sentences"
              :key="sentence.id"
              type="button"
              class="guided-step"
              :class="{ 'is-active': index === currentIndex, 'is-done': submitted[index] }"
              :aria-current="index === currentIndex ? 'step' : undefined"
              :aria-label="`第 ${index + 1} 句${submitted[index] ? '，已完成' : '，未完成'}`"
              :disabled="gecLoadingIndex !== null"
              @click="selectSentence(index)"
            >
              <Check v-if="submitted[index]" :size="13" :stroke-width="2.6" aria-hidden="true" />
              <span v-else class="tabular-nums">{{ index + 1 }}</span>
            </button>
          </div>
        </div>

        <div v-if="confirmReset" class="guided-reset-confirm" role="alert">
          <p>
            <b>重新出题？</b>已写的 {{ completedCount }} / {{ sentenceCount }} 句与草稿会被清空。
          </p>
          <div class="guided-reset-confirm__actions">
            <button type="button" class="btn btn-secondary btn-sm" @click="confirmReset = false">
              继续写
            </button>
            <button
              type="button"
              class="btn btn-primary btn-sm guided-reset-yes"
              @click="resetToForm"
            >
              重新出题
            </button>
          </div>
        </div>
      </section>

      <section class="paper-card guided-sentence" aria-labelledby="guided-sentence-title">
        <header class="guided-sentence__head">
          <div class="min-w-0">
            <p class="eyebrow">第 {{ pad2(currentIndex + 1) }} 句</p>
            <h3 id="guided-sentence-title" class="guided-sentence__title font-editorial">
              第 {{ currentIndex + 1 }} 句
            </h3>
          </div>
          <span class="guided-sentence__status" :class="{ 'is-done': currentSubmitted }">
            <Check v-if="currentSubmitted" :size="13" :stroke-width="2.6" aria-hidden="true" />
            {{ currentSubmitted ? '本句已完成' : '等待你的表达' }}
          </span>
        </header>

        <div v-if="current" class="guided-prompt">
          <p class="guided-label">这一句要写的内容 <span>WRITE THIS IN ENGLISH</span></p>
          <p class="guided-prompt__text text-pretty">{{ current.promptCn }}</p>
          <p class="guided-prompt__hint">
            根据中文，用英语写出完整的一句话；先独立完成，需要时再点「提示」。
          </p>
        </div>

        <div class="guided-hintbar">
          <button
            type="button"
            class="btn btn-secondary guided-hint-btn"
            :disabled="hintsExhausted"
            :aria-label="hintButtonAria"
            @click="nextHint"
          >
            <Lightbulb :size="15" :stroke-width="1.9" aria-hidden="true" />
            {{ hintButtonText }}
          </button>
          <span
            class="guided-hint-progress tabular-nums"
            aria-live="polite"
            :aria-label="`已显示 ${currentHintLevel} / 1 个关键词提示`"
          >
            关键词 {{ currentHintLevel }} / 1
          </span>
          <p class="guided-hint-note">{{ hintHelper }}</p>
        </div>

        <div
          v-if="currentHintLevel > 0 && current"
          class="guided-hints"
          aria-live="polite"
          aria-label="本句提示"
        >
          <section
            v-if="currentHintLevel >= 1"
            class="guided-hint-card guided-hint-card--words"
            aria-label="关键词提示"
          >
            <p class="guided-label">关键词</p>
            <ul class="guided-vocab">
              <li v-for="word in current.keyVocab" :key="word" class="guided-vocab__item">
                {{ word }}
              </li>
            </ul>
            <p class="guided-hint-card__note">
              试着用这些关键词写出完整句子；时态、单复数和搭配要自己检查。
            </p>
          </section>
        </div>

        <div v-if="current" class="guided-answer">
          <div class="guided-answer__labelrow">
            <label for="guided-answer" class="guided-label">
              写下这一句的英文 <span>YOUR SENTENCE</span>
            </label>
            <span class="guided-counter tabular-nums">
              {{ currentWordCount }} 词 · {{ currentAnswer.length }} 字符
            </span>
          </div>
          <textarea
            id="guided-answer"
            ref="sentenceRef"
            v-model="currentAnswer"
            class="guided-answer__input"
            :class="{ 'is-invalid': Boolean(inputError) }"
            aria-label="小作文句子作答"
            :aria-invalid="inputError ? 'true' : undefined"
            :aria-describedby="inputError ? 'guided-input-error' : undefined"
            rows="3"
            placeholder="根据中文，写出这一句的英文…"
            spellcheck="false"
            :disabled="gecLoadingHere"
            @input="onAnswerInput"
            @keydown="onAnswerKeydown"
          ></textarea>
          <p v-if="inputError" id="guided-input-error" class="guided-input-error" role="alert">
            <AlertCircle :size="13" :stroke-width="2" aria-hidden="true" />
            {{ inputError }}
          </p>
          <div class="guided-actions">
            <button
              type="button"
              class="btn btn-primary guided-submit"
              :disabled="gecLoadingHere"
              @click="submitSentence"
            >
              <LoaderCircle
                v-if="gecLoadingHere"
                :size="15"
                class="animate-spin"
                aria-hidden="true"
              />
              <ScanLine v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
              {{ gecLoadingHere ? '预检中…' : currentSubmitted ? '重新检查本句' : '提交本句' }}
            </button>
            <button
              v-if="currentSubmitted"
              type="button"
              class="btn btn-secondary guided-redo"
              :disabled="gecLoadingHere"
              @click="rewriteCurrent"
            >
              <RotateCcw :size="14" :stroke-width="1.9" aria-hidden="true" />
              重写本句
            </button>
          </div>
          <p class="guided-tip">
            <Lock :size="13" :stroke-width="1.9" aria-hidden="true" />
            提交本句后才会显示<strong>参考句</strong>；先试着自己写，需要时再点提示。
          </p>
        </div>

        <p v-if="currentGecError" class="guided-alert" role="alert">
          <AlertCircle :size="15" :stroke-width="2" aria-hidden="true" />
          <span>本地预检没有完成：{{ currentGecError }}</span>
          <button type="button" @click="retryGec">重新预检</button>
        </p>

        <GecFeedback
          v-if="currentGec || gecLoadingHere"
          :text="currentGecText"
          :issues="currentGec?.issues ?? []"
          :added-words="addedWords"
          :loading="gecLoadingHere"
          :stale="gecStale"
          @apply="applyIssue"
          @add-word="onAddWord"
        />

        <section
          v-if="currentSubmitted && current"
          class="paper-card guided-reference"
          aria-label="本句参考句"
        >
          <div class="guided-reference__head">
            <div>
              <p class="eyebrow">参考句</p>
              <h4 class="guided-reference__title font-editorial">参考句</h4>
            </div>
            <BookOpenCheck :size="22" :stroke-width="1.6" aria-hidden="true" />
          </div>
          <p class="guided-reference__text font-editorial">{{ current.referenceEn }}</p>
          <p class="guided-reference__note">
            参考句不是唯一答案；句式正确、意思完整、语气得体，就是好句子。
          </p>
        </section>

        <footer class="guided-nav">
          <button
            type="button"
            class="btn btn-secondary guided-prev"
            :disabled="currentIndex === 0 || gecLoadingHere"
            @click="prevSentence"
          >
            <ChevronLeft :size="15" :stroke-width="2" aria-hidden="true" />
            上一句
          </button>
          <p class="guided-nav__hint" role="status">{{ navHint }}</p>
          <button
            type="button"
            class="btn btn-primary guided-next"
            :disabled="!canGoNext || gecLoadingHere"
            @click="goNext"
          >
            {{ isLast ? '查看完整书信' : '下一句' }}
            <ChevronRight v-if="!isLast" :size="15" :stroke-width="2" aria-hidden="true" />
            <ArrowRight v-else :size="15" :stroke-width="2" aria-hidden="true" />
          </button>
        </footer>
      </section>
    </template>
  </div>
</template>

<style scoped>
.guided {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

/* ------------------------------- shared ---------------------------------- */

.guided-title {
  margin-top: 6px;
  color: var(--text-primary);
  font-size: clamp(24px, 3vw, 34px);
  font-weight: 600;
  line-height: 1.22;
  letter-spacing: -0.015em;
  overflow-wrap: anywhere;
}

.guided-lead {
  max-width: 64ch;
  margin-top: 8px;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.75;
}

.guided-label {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 5px;
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.05em;
}

.guided-label span {
  color: var(--text-muted);
  font-size: 7.5px;
  letter-spacing: 0.14em;
}

.guided-counter {
  color: var(--text-muted);
  font-size: 9px;
  font-weight: 600;
  white-space: nowrap;
}

.guided-tag {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 26px;
  padding: 2px 9px;
  border: 1px solid var(--accent-border);
  border-radius: 999px;
  background: var(--accent-soft);
  color: #a94732;
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.01em;
  white-space: nowrap;
}

.guided-tag--soft {
  border-color: var(--border-subtle);
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-weight: 600;
}

.guided-section-title {
  margin-top: 4px;
  color: var(--text-primary);
  font-size: 21px;
  font-weight: 600;
  line-height: 1.25;
}

/* ------------------------------- setup ----------------------------------- */

.guided-setup {
  padding: 22px 20px 20px;
  border-radius: 26px;
  background: var(--bg-surface);
}

.guided-setup__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
}

.guided-type-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: none;
  min-height: 32px;
  padding: 4px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 9.5px;
  font-weight: 700;
  white-space: nowrap;
}

.guided-steps-intro {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 6px;
  margin-top: 16px;
  padding: 0;
  list-style: none;
}

.guided-steps-intro li {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  min-width: 0;
  padding: 9px 9px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 13px;
  background: var(--bg-surface);
}

.guided-steps-intro__num {
  flex: none;
  color: var(--accent);
  font-size: 10px;
  font-weight: 700;
  letter-spacing: 0.03em;
  line-height: 1.5;
}

.guided-steps-intro b {
  display: block;
  color: var(--text-primary);
  font-size: 10px;
  font-weight: 700;
  line-height: 1.4;
}

.guided-steps-intro small {
  display: block;
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 8.5px;
  line-height: 1.5;
}

.guided-form {
  margin-top: 16px;
  padding-top: 14px;
  border-top: 1px solid var(--border-subtle);
}

.guided-field__labelrow,
.guided-answer__labelrow {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 10px;
}

.guided-topic {
  display: block;
  width: 100%;
  min-height: 92px;
  margin-top: 7px;
  padding: 12px 13px;
  resize: vertical;
  border: 1px solid var(--border-subtle);
  border-radius: 15px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: 'Fraunces Variable', 'Noto Serif SC', Georgia, serif;
  font-size: 15px;
  line-height: 1.7;
  outline: none;
  transition: border-color 0.14s ease;
}

.guided-topic:focus,
.guided-answer__input:focus {
  border-color: var(--accent);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.guided-topic:focus-visible,
.guided-answer__input:focus-visible {
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.guided-topic:disabled,
.guided-answer__input:disabled {
  opacity: 0.65;
}

.guided-field__hint {
  margin-top: 6px;
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1.65;
}

.guided-field__hint kbd,
.guided-kbd kbd {
  padding: 1px 4px;
  border: 1px solid var(--border-subtle);
  border-radius: 4px;
  background: var(--bg-surface);
  font-family: inherit;
  font-size: 8.5px;
  font-weight: 600;
}

.guided-examples {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  margin-top: 10px;
}

.guided-examples__label {
  margin-right: 2px;
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
}

.guided-example {
  min-height: 28px;
  padding: 3px 9px;
  border: 1px dashed var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
  line-height: 1.3;
  transition:
    border-color 0.2s ease,
    background-color 0.2s ease,
    color 0.2s ease;
}

.guided-example:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: #fff8f4;
  color: #a94732;
}

.guided-form__row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 10px;
  margin-top: 12px;
}

.guided-field--type {
  flex: 1 1 160px;
  min-width: 0;
}

.guided-select {
  display: block;
  width: 100%;
  min-height: 42px;
  margin-top: 6px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 13px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 11.5px;
  font-weight: 600;
  outline: none;
}

.guided-select:focus-visible {
  border-color: var(--accent);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.guided-generate-btn {
  flex: 1 1 210px;
  min-height: 42px;
  justify-content: center;
  font-size: 11.5px;
}

.guided-setup__note {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 10px;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.65;
}

.guided-setup__note svg {
  flex: none;
  margin-top: 2px;
  color: var(--accent);
}

.guided-error {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-top: 11px;
  padding: 11px 12px;
  border: 1px solid rgba(200, 77, 53, 0.22);
  border-radius: 14px;
  background: var(--accent-soft);
  color: var(--accent);
}

.guided-error > svg {
  flex: none;
  margin-top: 2px;
}

.guided-error__title {
  font-size: 11px;
  font-weight: 700;
}

.guided-error__text {
  margin-top: 2px;
  font-size: 10px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.guided-error__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 8px;
}

.guided-generating {
  display: flex;
  flex-direction: column;
  gap: 9px;
  margin-top: 13px;
  padding: 13px 13px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 17px;
  background: var(--bg-surface);
}

.guided-generating__head {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  color: var(--accent);
}

.guided-generating__head > svg {
  flex: none;
  margin-top: 2px;
}

.guided-generating__title {
  color: var(--text-primary);
  font-size: 11.5px;
  font-weight: 700;
}

.guided-generating__hint {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1.55;
}

.guided-generating__grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

/* ------------------------------ overview --------------------------------- */

.guided-overview {
  padding: 16px 17px 15px;
  border-radius: 24px;
}

.guided-overview__top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 7px;
}

.guided-overview__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.guided-link-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 32px;
  padding: 4px 8px;
  border-radius: 999px;
  color: var(--text-secondary);
  font-size: 9.5px;
  font-weight: 600;
  transition:
    background-color 0.2s ease,
    color 0.2s ease;
}

.guided-link-btn:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.guided-link-btn:disabled {
  opacity: 0.45;
}

.guided-topic-text {
  margin-top: 6px;
  color: var(--text-secondary);
  font-size: 10px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.guided-topic-text span {
  display: inline-block;
  margin-right: 6px;
  padding: 1px 6px;
  border-radius: 5px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 700;
}

.guided-progress {
  margin-top: 12px;
  padding-top: 11px;
  border-top: 1px solid var(--border-subtle);
}

.guided-progress__head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
}

.guided-progress__head b {
  color: var(--text-primary);
  font-size: 10px;
  font-weight: 700;
}

.guided-progress__track {
  height: 5px;
  margin-top: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.guided-progress__track span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent);
}

.guided-steps {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
}

.guided-step {
  display: inline-grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 700;
  transition:
    transform 0.18s ease,
    border-color 0.18s ease,
    background-color 0.18s ease,
    color 0.18s ease;
}

.guided-step:hover:not(:disabled) {
  transform: translateY(-1px);
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.guided-step.is-done {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.guided-step.is-active {
  border-color: transparent;
  background: var(--hero-bg);
  color: #ffffff;
}

.guided-step.is-active.is-done {
  background: var(--hero-bg);
  color: #ffffff;
}

.guided-step:disabled {
  opacity: 0.55;
}

.guided-reset-confirm {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 10px;
  padding: 10px 11px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 13px;
  background: var(--accent-soft);
  color: #8f3c2b;
  font-size: 10px;
  line-height: 1.6;
}

.guided-reset-confirm__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

/* ----------------------------- sentence card ------------------------------ */

.guided-sentence {
  padding: 18px 17px 16px;
  border-radius: 25px;
  background: var(--bg-surface);
}

.guided-sentence__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.guided-sentence__title {
  margin-top: 4px;
  color: var(--text-primary);
  font-size: 26px;
  font-weight: 600;
  line-height: 1.2;
}

.guided-sentence__status {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: none;
  min-height: 27px;
  padding: 2px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 700;
  white-space: nowrap;
}

.guided-sentence__status.is-done {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.guided-prompt {
  margin-top: 12px;
}

.guided-prompt__text {
  margin-top: 6px;
  color: var(--text-primary);
  font-family: 'Fraunces Variable', 'Noto Serif SC', Georgia, serif;
  font-size: clamp(20px, 2.5vw, 26px);
  font-weight: 500;
  line-height: 1.6;
  letter-spacing: -0.008em;
  overflow-wrap: anywhere;
}

.guided-prompt__hint {
  margin-top: 6px;
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1.65;
}

.guided-hintbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px 9px;
  margin-top: 13px;
  padding-top: 11px;
  border-top: 1px dashed var(--border-subtle);
}

.guided-hint-btn {
  min-height: 38px;
  padding: 0 13px;
  border-color: rgba(196, 148, 44, 0.32);
  background: var(--accent-soft);
  color: var(--sem-warn);
  font-size: 11px;
  font-weight: 700;
  gap: 5px;
}

.guided-hint-btn:hover:not(:disabled) {
  border-color: rgba(196, 148, 44, 0.5);
  background: var(--accent-soft);
  color: var(--sem-warn);
}

.guided-hint-btn:disabled {
  border-color: var(--border-subtle);
  background: var(--bg-subtle);
  color: var(--text-muted);
}

.guided-hint-progress {
  display: inline-flex;
  align-items: center;
  min-height: 26px;
  padding: 2px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
  white-space: nowrap;
}

.guided-hint-note {
  flex: 1 1 200px;
  min-width: 0;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.55;
}

.guided-hints {
  display: flex;
  flex-direction: column;
  gap: 7px;
  margin-top: 10px;
}

.guided-hint-card {
  padding: 11px 12px 10px;
  border: 1px solid rgba(196, 148, 44, 0.24);
  border-radius: 14px;
  background: var(--accent-soft);
  animation: guided-reveal 0.24s ease both;
}

.guided-hint-card--words {
  border-color: var(--border-subtle);
  background: rgba(255, 253, 249, 0.82);
}

.guided-hint-card__note {
  margin-top: 7px;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.55;
}

.guided-vocab {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-top: 6px;
  padding: 0;
  list-style: none;
}

.guided-vocab__item {
  display: inline-flex;
  align-items: center;
  min-height: 27px;
  padding: 3px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1.35;
  overflow-wrap: anywhere;
}

@keyframes guided-reveal {
  from {
    opacity: 0;
    transform: translateY(-4px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
}

.guided-answer {
  margin-top: 13px;
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
}

.guided-answer__input {
  display: block;
  width: 100%;
  min-height: 104px;
  margin-top: 7px;
  padding: 11px 12px;
  resize: vertical;
  border: 1px solid var(--border-subtle);
  border-radius: 15px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 17px;
  line-height: 1.72;
  outline: none;
  transition: border-color 0.14s ease;
}

.guided-answer__input.is-invalid {
  border-color: rgba(200, 77, 53, 0.5);
  outline: 2px solid rgba(244, 63, 94, 0.2);
  outline-offset: 0;
}

.guided-answer__input::placeholder {
  color: var(--text-muted);
  font-family: 'Manrope Variable', 'Noto Sans SC', sans-serif;
  font-size: 13px;
}

.guided-input-error {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 6px;
  color: var(--accent);
  font-size: 9.5px;
  line-height: 1.55;
}

.guided-input-error svg {
  flex: none;
  margin-top: 1px;
}

.guided-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
  margin-top: 10px;
}

.guided-submit {
  min-height: 40px;
  padding: 0 14px;
  font-size: 11px;
}

.guided-redo {
  min-height: 38px;
  padding: 0 11px;
  font-size: 10px;
  gap: 4px;
}

.guided-kbd {
  margin-left: auto;
  color: var(--text-muted);
  font-size: 8.5px;
  white-space: nowrap;
}

.guided-tip {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 9px;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.6;
}

.guided-tip svg {
  flex: none;
  margin-top: 1px;
}

.guided-tip strong {
  color: var(--text-secondary);
  font-weight: 700;
}

.guided-alert {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  margin-top: 9px;
  padding: 9px 11px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 13px;
  background: rgba(200, 77, 53, 0.07);
  color: var(--accent);
  font-size: 10px;
  line-height: 1.55;
}

.guided-alert svg {
  flex: none;
}

.guided-alert button {
  margin-left: auto;
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 2px;
  white-space: nowrap;
}

.guided-reference {
  margin-top: 10px;
  padding: 13px 14px 12px;
  border-radius: 19px;
  background: var(--bg-surface);
}

.guided-reference__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  color: var(--text-muted);
}

.guided-reference__title {
  margin-top: 3px;
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 600;
  line-height: 1.25;
}

.guided-reference__text {
  margin-top: 7px;
  color: var(--text-primary);
  font-size: 18px;
  line-height: 1.72;
  overflow-wrap: anywhere;
}

.guided-reference__note {
  margin-top: 7px;
  padding-top: 7px;
  border-top: 1px dashed var(--border-subtle);
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.6;
}

.guided-nav {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 7px;
  margin-top: 12px;
  padding-top: 11px;
  border-top: 1px solid var(--border-subtle);
}

.guided-prev,
.guided-next {
  min-height: 38px;
  padding: 0 11px;
  font-size: 10px;
  gap: 4px;
}

.guided-next:disabled,
.guided-prev:disabled {
  opacity: 0.42;
}

.guided-nav__hint {
  flex: 1 1 170px;
  min-width: 0;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.5;
  text-align: center;
}

/* ------------------------------- summary --------------------------------- */

.guided-complete {
  padding: 20px 19px 17px;
  border-radius: 25px;
  background: var(--bg-surface);
}

.guided-complete__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.guided-complete__medal {
  display: grid;
  place-items: center;
  flex: none;
  width: 52px;
  height: 52px;
  border: 1px solid var(--accent-border);
  border-radius: 18px;
  background: var(--accent-soft);
  color: var(--accent);
}

.guided-complete__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-top: 11px;
}

.guided-letter-paper {
  padding: 17px 18px 19px;
  border-radius: 23px;
  background: var(--bg-surface);
}

.guided-letter-paper__head,
.guided-reference-letter__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.guided-copy,
.guided-ref-toggle {
  min-height: 34px;
  padding: 0 10px;
  font-size: 9.5px;
  gap: 4px;
}

.guided-letter-paper__body {
  margin-top: 12px;
  padding: 15px 15px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 15px;
  background:
    repeating-linear-gradient(
      180deg,
      transparent 0,
      transparent 31px,
      var(--border-subtle) 31px,
      var(--border-subtle) 32px
    ),
    rgba(255, 253, 249, 0.7);
  color: var(--text-primary);
  font-size: 17px;
  line-height: 1.88;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.guided-summary-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
}

.guided-back,
.guided-rewrite,
.guided-change-topic {
  min-height: 38px;
  padding: 0 12px;
  font-size: 10px;
  gap: 4px;
}

.guided-change-topic {
  margin-left: auto;
}

.guided-reference-letter {
  padding: 15px 16px 14px;
  border-radius: 21px;
}

.guided-reference-letter__body {
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid var(--border-subtle);
}

.guided-reference-letter__text {
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 15px;
  line-height: 1.78;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.guided-tips {
  padding: 15px 16px 14px;
  border-radius: 21px;
}

.guided-tips__list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 8px;
  padding-left: 16px;
  color: var(--text-secondary);
  font-size: 10.5px;
  line-height: 1.7;
}

.guided-tips__list li::marker {
  color: var(--accent);
  font-weight: 700;
}

/* ------------------------------ responsive -------------------------------- */

@media (min-width: 760px) {
  .guided-setup {
    padding: 25px 25px 22px;
  }
  .guided-sentence {
    padding: 21px 22px 18px;
  }
  .guided-answer__input {
    min-height: 112px;
  }
}

@media (max-width: 640px) {
  .guided-setup,
  .guided-sentence,
  .guided-complete {
    padding: 15px 13px 14px;
    border-radius: 20px;
  }
  .guided-steps-intro {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .guided-overview,
  .guided-letter-paper,
  .guided-reference,
  .guided-reference-letter,
  .guided-tips {
    padding: 13px 12px;
  }
  .guided-sentence__title {
    font-size: 22px;
  }
  .guided-prompt__text {
    font-size: 19px;
  }
  .guided-answer__input {
    min-height: 96px;
    font-size: 16px;
  }
  .guided-kbd {
    display: none;
  }
  .guided-nav__hint {
    order: 3;
    flex-basis: 100%;
    text-align: left;
  }
  .guided-next {
    margin-left: auto;
  }
  .guided-change-topic {
    margin-left: 0;
  }
  .guided-letter-paper__body {
    font-size: 16px;
    padding: 12px 11px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .guided-hint-card {
    animation: none;
  }
  .guided-step,
  .guided-progress__track span {
    transition: none;
  }
}
</style>
