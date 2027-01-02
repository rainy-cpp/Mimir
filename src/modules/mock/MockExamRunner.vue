<script setup lang="ts">
/**
 * 模拟考执行界面（MockExamRunner）：
 * - 顶部墙上时钟倒计时（超时自动提交 Timeout）+ 科目切换（听力 / 阅读 / 写作）+ 提前退出高警示二次确认；
 * - 每 8 秒静默保存草稿与客观题作答（闪退可恢复）；
 * - 全真模式强制禁用暂停、禁用划词与 Copilot，听力单次连播；
 * - 交卷后客观题秒出分与 IELTS Band 估分，写作后台异步 AI 评分不阻塞归档。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  BookOpen,
  CheckCircle2,
  Clock,
  Headphones,
  LoaderCircle,
  Lock,
  LogOut,
  Pause,
  PenLine,
  Play,
  RefreshCw,
  Send,
  XCircle,
} from 'lucide-vue-next'
import { getCurrentWindow } from '@tauri-apps/api/window'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import { toAudioUrl } from '@/api/audio'
import { getMockExamDetail, saveMockExamDraft, submitMockExam } from '@/api/mock'
import { useAppStore } from '@/stores/app'
import { useMockStore } from '@/stores/mock'
import type {
  BookListeningItem,
  BookWritingTask,
  ReadingPassageDetail,
  ReadingQuestion,
} from '@/types/books'
import type {
  MockEndReason,
  MockExamConfig,
  MockObjectiveSubmission,
  MockSessionRecord,
  MockSubmitResult,
} from '@/types/mock'
import { errorMessage } from '@/utils/errors'

interface MockDraftPayload {
  bookId: string | null
  testGroup: string
  listeningAnswers?: Record<string, string[]>
  listeningPaperSheet?: Record<string, string>
  readingAnswers: Record<string, string[]>
  writingTexts: Record<string, string>
  listeningNotes: string
}

const props = defineProps<{
  session: MockSessionRecord
  enforcedConfig: MockExamConfig
  initialRemainingSec: number
  testGroup: string
  listeningItems: BookListeningItem[]
  readingDetails: ReadingPassageDetail[]
  writingTasks: BookWritingTask[]
  initialDraft?: MockDraftPayload | null
}>()

const emit = defineEmits<{
  (e: 'finished'): void
}>()

const app = useAppStore()
const mockStore = useMockStore()

const activeSection = ref<string>(props.enforcedConfig.sections[0] ?? 'reading')
const activePassageIdx = ref(0)
const activeWritingIdx = ref(0)
const activeListeningIdx = ref(0)

const remainingSec = ref(Math.max(1, props.initialRemainingSec))
const paused = ref(false)
const submitting = ref(false)
const submitResult = ref<MockSubmitResult | null>(null)
const exitDialogOpen = ref(false)
const submitDialogOpen = ref(false)
const closeDialogOpen = ref(false)
const closingWindow = ref(false)
const refreshingGrade = ref(false)
const gradePollTimedOut = ref(false)

const listeningAnswers = ref<Record<string, string[]>>(
  props.initialDraft?.listeningAnswers ? { ...props.initialDraft.listeningAnswers } : {},
)
const listeningPaperSheet = ref<Record<string, string>>(
  props.initialDraft?.listeningPaperSheet ? { ...props.initialDraft.listeningPaperSheet } : {},
)
const readingAnswers = ref<Record<string, string[]>>(
  props.initialDraft?.readingAnswers ? { ...props.initialDraft.readingAnswers } : {},
)
const writingTexts = ref<Record<string, string>>(
  props.initialDraft?.writingTexts ? { ...props.initialDraft.writingTexts } : {},
)
const listeningNotes = ref(props.initialDraft?.listeningNotes ?? '')

const listeningAudioEl = ref<HTMLAudioElement | null>(null)
const listeningStarted = ref(false)
const listeningCompletedParts = ref<Record<number, boolean>>({})

let tickTimer: number | null = null
let draftTimer: number | null = null
let elapsedSinceStart = 0

const GRADE_POLL_INTERVAL_MS = 2500
const MAX_GRADE_POLLS = 60
let gradePollTimer: number | null = null
let gradePollAttempts = 0

/** 窗口关闭拦截：考试进行中必须二次确认，确认后放行。 */
let allowWindowClose = false
let unlistenCloseRequested: (() => void) | null = null
let beforeUnloadHandler: ((event: BeforeUnloadEvent) => void) | null = null
let disposed = false

const allListeningQuestions = computed(() => {
  const out: Array<{
    partIdx: number
    key: string
    question: BookListeningItem['questions'][number]
  }> = []
  props.listeningItems.forEach((item, pIdx) => {
    item.questions.forEach((q) => {
      out.push({ partIdx: pIdx, key: `${item.id}_q${q.seqIndex + 1}`, question: q })
    })
  })
  return out
})

const allReadingQuestions = computed<Array<{ passageIdx: number; question: ReadingQuestion }>>(
  () => {
    const out: Array<{ passageIdx: number; question: ReadingQuestion }> = []
    props.readingDetails.forEach((detail, pIdx) => {
      detail.questions.forEach((q) => out.push({ passageIdx: pIdx, question: q }))
    })
    return out
  },
)

const currentPassage = computed(() => props.readingDetails[activePassageIdx.value] ?? null)
const currentWriting = computed(() => props.writingTasks[activeWritingIdx.value] ?? null)
const currentListening = computed(() => props.listeningItems[activeListeningIdx.value] ?? null)

const currentParagraphs = computed(() => {
  const md = currentPassage.value?.passage.contentMd ?? ''
  if (!md.trim()) return []
  return md
    .split(/\r?\n\s*\r?\n/)
    .map((block, idx) => {
      const trimmed = block.trim()
      const tagMatch = trimmed.match(/^\[([A-Za-z0-9_-]+)\]\s*(.*)$/s)
      if (tagMatch && tagMatch[1]) {
        return { key: tagMatch[1], text: (tagMatch[2] ?? '').trim() }
      }
      return { key: `P${idx + 1}`, text: trimmed }
    })
    .filter((p) => p.text.length > 0)
})

const gradeByKey = computed(() => {
  const map: Record<string, { isCorrect: boolean; expectedDisplay: string; userDisplay: string }> =
    {}
  for (const item of submitResult.value?.objectiveGrade.items ?? []) {
    map[item.questionKey] = item
  }
  return map
})

const answeredReadingCount = computed(
  () =>
    allReadingQuestions.value.filter(({ question }) =>
      (readingAnswers.value[question.id] ?? []).some((s) => s.trim().length > 0),
    ).length,
)

const writingGradePending = computed(
  () => submitResult.value?.session.writingGradeStatus === 'pending',
)
const writingStatusLabel = computed(() => {
  const status = submitResult.value?.session.writingGradeStatus
  if (status === 'pending') {
    return gradePollTimedOut.value
      ? '后台批改中（自动轮询已超时）'
      : '后台异步批改中（自动轮询中…）'
  }
  if (status === 'completed') return '已完成'
  return '本次未提交作文'
})

function formatCountdown(sec: number): string {
  const safe = Math.max(0, Math.floor(sec))
  const h = Math.floor(safe / 3600)
  const m = Math.floor((safe % 3600) / 60)
  const s = safe % 60
  if (h > 0) {
    return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
  }
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
}

function countWords(text: string): number {
  const clean = text.trim()
  return clean ? clean.split(/\s+/).length : 0
}

function cleanPromptMd(raw: string): string {
  return raw.replace(/!\[[^\]]*\]\([^)]+\)/g, '').trim()
}

function extractOptionCode(option: string): string {
  const m = option.trim().match(/^([A-Za-z0-9]{1,5})[.)]\s+/)
  return m && m[1] ? m[1] : option.trim()
}

function setSingleAnswer(qId: string, val: string): void {
  if (submitResult.value || paused.value) return
  readingAnswers.value[qId] = val.trim() ? [val] : []
}

function toggleMultiAnswer(qId: string, code: string): void {
  if (submitResult.value || paused.value) return
  const set = new Set(readingAnswers.value[qId] ?? [])
  if (set.has(code)) set.delete(code)
  else set.add(code)
  readingAnswers.value[qId] = Array.from(set).sort()
}

function isSelected(qId: string, opt: string): boolean {
  const code = extractOptionCode(opt)
  const arr = readingAnswers.value[qId] ?? []
  return arr.includes(code) || arr.includes(opt)
}

function shouldShowInstruction(questions: ReadingQuestion[], index: number): boolean {
  const curr = questions[index]?.instructionMd?.trim()
  if (!curr) return false
  if (index === 0) return true
  return curr !== questions[index - 1]?.instructionMd?.trim()
}

function setListeningSingle(key: string, val: string): void {
  if (submitResult.value || paused.value) return
  listeningAnswers.value[key] = val.trim() ? [val] : []
}

function toggleListeningMulti(key: string, code: string): void {
  if (submitResult.value || paused.value) return
  const set = new Set(listeningAnswers.value[key] ?? [])
  if (set.has(code)) set.delete(code)
  else set.add(code)
  listeningAnswers.value[key] = Array.from(set).sort()
}

function isListeningSelected(key: string, opt: string): boolean {
  const code = extractOptionCode(opt)
  const arr = listeningAnswers.value[key] ?? []
  return arr.includes(code) || arr.includes(opt)
}

function shouldShowListeningInstruction(
  questions: BookListeningItem['questions'],
  index: number,
): boolean {
  const curr = questions[index]?.instructionMd?.trim()
  if (!curr) return false
  if (index === 0) return true
  return curr !== questions[index - 1]?.instructionMd?.trim()
}

function buildObjectiveSubmissions(): MockObjectiveSubmission[] {
  const totalQ = allListeningQuestions.value.length + allReadingQuestions.value.length
  const perQ = totalQ > 0 ? Math.round(elapsedSinceStart / totalQ) : 0
  const listeningSubs: MockObjectiveSubmission[] = allListeningQuestions.value.map(
    ({ key, question }) => ({
      section: 'listening',
      questionKey: key,
      questionType: question.questionType,
      expectedAnswers: question.answers,
      userAnswers: listeningAnswers.value[key] ?? [],
      elapsedSec: perQ,
    }),
  )
  const readingSubs: MockObjectiveSubmission[] = allReadingQuestions.value.map(({ question }) => ({
    section: 'reading',
    questionKey: question.id,
    questionType: question.questionType,
    expectedAnswers: question.answers,
    userAnswers: readingAnswers.value[question.id] ?? [],
    elapsedSec: perQ,
  }))
  return [...listeningSubs, ...readingSubs]
}

function buildDraftJson(): string {
  const payload: MockDraftPayload = {
    bookId: props.enforcedConfig.bookId,
    testGroup: props.testGroup,
    listeningAnswers: listeningAnswers.value,
    listeningPaperSheet: listeningPaperSheet.value,
    readingAnswers: readingAnswers.value,
    writingTexts: writingTexts.value,
    listeningNotes: listeningNotes.value,
  }
  return JSON.stringify(payload)
}

async function persistDraftSilently(): Promise<void> {
  if (submitResult.value || submitting.value) return
  try {
    await saveMockExamDraft(props.session.id, buildObjectiveSubmissions(), buildDraftJson())
  } catch {
    /* silent auto-save */
  }
}

function stopTimers(): void {
  if (tickTimer !== null) {
    window.clearInterval(tickTimer)
    tickTimer = null
  }
  if (draftTimer !== null) {
    window.clearInterval(draftTimer)
    draftTimer = null
  }
}

async function finalizeExam(reason: MockEndReason): Promise<void> {
  if (submitting.value || submitResult.value) return
  submitting.value = true
  submitDialogOpen.value = false
  exitDialogOpen.value = false
  closeDialogOpen.value = false
  stopTimers()
  try {
    listeningAudioEl.value?.pause()
    // Combine written essays (prioritize Task 2 for AI grading if both filled).
    const task2 = props.writingTasks.find((t) => t.taskType === 'task2') ?? props.writingTasks[0]
    const essayContent = props.writingTasks
      .map((t) => {
        const txt = (writingTexts.value[t.id] ?? '').trim()
        return txt ? `[${t.unitLabel} - ${t.title}]\n${txt}` : ''
      })
      .filter(Boolean)
      .join('\n\n')
    const writingPayload = essayContent
      ? {
          title: task2 ? `${task2.unitLabel} - ${task2.title}` : props.enforcedConfig.title,
          content: essayContent,
        }
      : null

    const result = await submitMockExam(
      props.session.id,
      reason,
      buildObjectiveSubmissions(),
      writingPayload,
    )
    submitResult.value = result
    if (result.session.writingGradeStatus === 'pending') {
      // 写作 AI 评分在后台异步进行：结果视图每 2.5 秒轮询，最多 60 次。
      startGradePolling(true)
    }
    mockStore.leaveExam()
    app.toast(
      'success',
      reason === 'Timeout'
        ? '考试时间到，已自动交卷评分'
        : `模考已交卷：预估 Band ${result.objectiveGrade.estimatedBand.toFixed(1)}`,
    )
  } catch (err) {
    app.toast('error', errorMessage(err, '交卷失败，请重试'))
  } finally {
    submitting.value = false
  }
}

function handleStartListeningPart(): void {
  const el = listeningAudioEl.value
  if (!el) return
  listeningStarted.value = true
  void el.play()
}

function onListeningEnded(): void {
  listeningCompletedParts.value[activeListeningIdx.value] = true
  if (activeListeningIdx.value + 1 < props.listeningItems.length) {
    activeListeningIdx.value += 1
    window.setTimeout(() => {
      if (props.enforcedConfig.isStrict) {
        void listeningAudioEl.value?.play()
      }
    }, 600)
  }
}

function togglePause(): void {
  if (props.enforcedConfig.isStrict || !props.enforcedConfig.allowPause) return
  paused.value = !paused.value
  if (paused.value) {
    listeningAudioEl.value?.pause()
  }
}

function jumpToReadingQuestion(pIdx: number, qId: string): void {
  activeSection.value = 'reading'
  activePassageIdx.value = pIdx
  window.setTimeout(() => {
    document
      .getElementById(`mock-q-${qId}`)
      ?.scrollIntoView({ behavior: 'smooth', block: 'center' })
  }, 40)
}

function sectionLabel(sec: string): string {
  if (sec === 'listening') return '听力'
  if (sec === 'reading') return '阅读'
  if (sec === 'writing') return '写作'
  return sec
}

/* ---------------------- 写作后台评分轮询 ---------------------- */

function stopGradePolling(): void {
  if (gradePollTimer !== null) {
    window.clearInterval(gradePollTimer)
    gradePollTimer = null
  }
}

async function fetchWritingGrade(manual: boolean): Promise<void> {
  const current = submitResult.value
  if (!current || refreshingGrade.value) return
  refreshingGrade.value = true
  try {
    const detail = await getMockExamDetail(current.session.id)
    if (disposed) return
    const latest = submitResult.value
    if (!latest || latest.session.id !== current.session.id) return
    const wasPending = latest.session.writingGradeStatus === 'pending'
    submitResult.value = { ...latest, session: detail.session }
    if (detail.session.writingGradeStatus !== 'pending') {
      stopGradePolling()
      gradePollTimedOut.value = false
      if (wasPending && detail.session.writingGradeStatus === 'completed') {
        app.toast('success', '写作 AI 评分已完成')
      }
    }
  } catch (err) {
    if (manual) app.toast('error', errorMessage(err, '刷新写作评分失败，请稍后重试'))
  } finally {
    refreshingGrade.value = false
  }
}

function startGradePolling(resetCount = true): void {
  if (!writingGradePending.value) return
  if (resetCount) {
    gradePollAttempts = 0
    gradePollTimedOut.value = false
  }
  if (gradePollTimer !== null) return
  gradePollTimer = window.setInterval(() => {
    if (!writingGradePending.value) {
      stopGradePolling()
      return
    }
    gradePollAttempts += 1
    if (gradePollAttempts > MAX_GRADE_POLLS) {
      stopGradePolling()
      gradePollTimedOut.value = true
      return
    }
    void fetchWritingGrade(false)
  }, GRADE_POLL_INTERVAL_MS)
}

function handleRefreshWritingGrade(): void {
  if (refreshingGrade.value) return
  gradePollTimedOut.value = false
  void fetchWritingGrade(true).then(() => {
    if (!disposed && writingGradePending.value) startGradePolling(true)
  })
}

/* ---------------------- 考试进行中的关窗二次确认 ---------------------- */

function cleanupWindowCloseGuard(): void {
  if (unlistenCloseRequested) {
    try {
      unlistenCloseRequested()
    } catch {
      /* ignore */
    }
    unlistenCloseRequested = null
  }
  if (beforeUnloadHandler) {
    window.removeEventListener('beforeunload', beforeUnloadHandler)
    beforeUnloadHandler = null
  }
}

/** 无 Tauri 窗口 API 时（浏览器 / 单测）降级为 beforeunload 原生提示。 */
function installBeforeUnloadFallback(): void {
  if (beforeUnloadHandler) return
  beforeUnloadHandler = (event: BeforeUnloadEvent) => {
    if (allowWindowClose || submitResult.value) return
    event.preventDefault()
    event.returnValue = ''
  }
  window.addEventListener('beforeunload', beforeUnloadHandler)
}

async function setupWindowCloseGuard(): Promise<void> {
  try {
    const win = getCurrentWindow()
    const unlisten = await win.onCloseRequested((event) => {
      if (allowWindowClose || submitResult.value) return
      // 考试进行中：阻止关闭，复用现有 ConfirmDialog 二次确认。
      event.preventDefault()
      exitDialogOpen.value = false
      submitDialogOpen.value = false
      closingWindow.value = false
      closeDialogOpen.value = true
    })
    if (disposed) {
      try {
        unlisten()
      } catch {
        /* ignore */
      }
      return
    }
    unlistenCloseRequested = unlisten
  } catch {
    installBeforeUnloadFallback()
  }
}

function onCloseDialogOpenChange(open: boolean): void {
  if (closingWindow.value) return
  closeDialogOpen.value = open
}

async function confirmWindowClose(): Promise<void> {
  if (closingWindow.value) return
  allowWindowClose = true
  closingWindow.value = true
  closeDialogOpen.value = false
  // 放行前移除拦截监听，随后销毁窗口。
  cleanupWindowCloseGuard()
  try {
    await saveMockExamDraft(props.session.id, buildObjectiveSubmissions(), buildDraftJson())
  } catch {
    /* 关闭前草稿保存失败不阻塞用户确认的退出 */
  }
  try {
    await getCurrentWindow().destroy()
  } catch {
    try {
      await getCurrentWindow().close()
    } catch {
      // 最后兜底：WebView 原生关闭；若仍不可用，拦截已解除，用户再次点关闭即可正常退出。
      try {
        window.close()
      } catch {
        /* ignore */
      }
      closingWindow.value = false
    }
  }
}

onMounted(() => {
  mockStore.enterExam({
    isStrict: props.enforcedConfig.isStrict,
    allowLookup: props.enforcedConfig.allowLookup,
    allowCopilot: props.enforcedConfig.allowCopilot,
  })
  tickTimer = window.setInterval(() => {
    if (paused.value || submitResult.value) return
    elapsedSinceStart += 1
    remainingSec.value = Math.max(0, remainingSec.value - 1)
    if (remainingSec.value === 0) {
      void finalizeExam('Timeout')
    }
  }, 1000)
  draftTimer = window.setInterval(() => {
    void persistDraftSilently()
  }, 8000)
  void setupWindowCloseGuard()
})

onBeforeUnmount(() => {
  disposed = true
  stopGradePolling()
  cleanupWindowCloseGuard()
  stopTimers()
  mockStore.leaveExam()
})
</script>

<template>
  <div class="mock-runner">
    <!-- 顶部考场状态栏 -->
    <header class="mock-bar">
      <div class="mock-bar__left">
        <span class="mode-badge" :class="enforcedConfig.isStrict ? 'is-strict' : 'is-custom'">
          <Lock v-if="enforcedConfig.isStrict" :size="12" />
          {{ enforcedConfig.isStrict ? '全真锁定' : '自定义模考' }}
        </span>
        <h1 class="mock-bar__title font-editorial">{{ enforcedConfig.title }}</h1>
      </div>

      <div class="mock-bar__sections" role="tablist">
        <button
          v-for="sec in enforcedConfig.sections"
          :key="sec"
          type="button"
          role="tab"
          class="sec-btn"
          :class="{ 'is-active': activeSection === sec }"
          @click="activeSection = sec"
        >
          <Headphones v-if="sec === 'listening'" :size="14" />
          <BookOpen v-else-if="sec === 'reading'" :size="14" />
          <PenLine v-else :size="14" />
          {{ sectionLabel(sec) }}
        </button>
      </div>

      <div class="mock-bar__right">
        <span
          class="countdown-pill tabular-nums"
          :class="{ 'is-warn': remainingSec <= 300, 'is-danger': remainingSec <= 60 }"
        >
          <Clock :size="14" />
          {{ formatCountdown(remainingSec) }}
        </span>

        <button
          v-if="!enforcedConfig.isStrict && enforcedConfig.allowPause && !submitResult"
          type="button"
          class="bar-btn"
          @click="togglePause"
        >
          <Play v-if="paused" :size="14" />
          <Pause v-else :size="14" />
          {{ paused ? '继续' : '暂停' }}
        </button>

        <template v-if="!submitResult">
          <button type="button" class="bar-btn bar-btn--warn" @click="exitDialogOpen = true">
            <LogOut :size="14" />
            提前退出
          </button>
          <button
            type="button"
            class="bar-btn bar-btn--primary"
            :disabled="submitting"
            @click="submitDialogOpen = true"
          >
            <LoaderCircle v-if="submitting" :size="14" class="spin" />
            <Send v-else :size="14" />
            交卷评分
          </button>
        </template>
        <button v-else type="button" class="bar-btn bar-btn--primary" @click="emit('finished')">
          返回模考大厅
        </button>
      </div>
    </header>

    <!-- 交卷结果总览 -->
    <section v-if="submitResult" class="result-banner">
      <div class="result-stat">
        <span>客观题得分</span>
        <strong class="tabular-nums">
          {{ submitResult.objectiveGrade.correctCount }} /
          {{ submitResult.objectiveGrade.totalCount }} ({{
            submitResult.objectiveGrade.scorePercent.toFixed(1)
          }}%)
        </strong>
      </div>
      <div class="result-stat result-stat--accent">
        <span>预估雅思分</span>
        <strong class="tabular-nums">
          Band {{ submitResult.objectiveGrade.estimatedBand.toFixed(1) }}
        </strong>
      </div>
      <div class="result-stat result-stat--grade">
        <span>写作 AI 评分状态</span>
        <div class="result-grade-row">
          <strong>{{ writingStatusLabel }}</strong>
          <button
            type="button"
            class="grade-refresh-btn"
            :disabled="refreshingGrade"
            title="立即重新获取写作 AI 评分状态与结果"
            @click="handleRefreshWritingGrade"
          >
            <LoaderCircle
              v-if="refreshingGrade"
              :size="12"
              :stroke-width="2"
              class="spin"
              aria-hidden="true"
            />
            <RefreshCw v-else :size="12" :stroke-width="2" aria-hidden="true" />
            {{ refreshingGrade ? '刷新中…' : '刷新评分' }}
          </button>
        </div>
        <small v-if="writingGradePending && gradePollTimedOut" class="grade-poll-note">
          自动轮询已超时，可点击「刷新评分」继续获取结果（评分仍在后台进行）。
        </small>
      </div>
    </section>

    <!-- 暂停遮罩（仅自定义模式允许） -->
    <div v-if="paused && !submitResult" class="pause-mask">
      <p>模拟考已暂停（自定义模式）</p>
      <button type="button" class="bar-btn bar-btn--primary" @click="togglePause">继续答题</button>
    </div>

    <!-- 主作答区 -->
    <div v-else class="mock-body">
      <!-- 1. 听力考场 -->
      <section v-if="activeSection === 'listening'" class="mock-listening">
        <div v-if="listeningItems.length === 0" class="mock-empty">本套题暂无听力音频。</div>
        <template v-else-if="currentListening">
          <div class="sub-tabs">
            <button
              v-for="(item, idx) in listeningItems"
              :key="item.id"
              type="button"
              class="sub-tab"
              :class="{ 'is-active': activeListeningIdx === idx }"
              :disabled="enforcedConfig.isStrict && idx !== activeListeningIdx"
              @click="activeListeningIdx = idx"
            >
              {{ item.unitLabel || `Part ${idx + 1}` }}
              <span v-if="listeningCompletedParts[idx]">✓</span>
            </button>
          </div>

          <div class="listen-card">
            <div class="listen-card__head">
              <h2>{{ currentListening.title }}</h2>
              <span v-if="enforcedConfig.isStrict" class="strict-note">
                <Lock :size="12" /> 全真模式：音频仅连播一次，禁止暂停与回拖
              </span>
            </div>

            <audio
              ref="listeningAudioEl"
              :src="toAudioUrl(currentListening.audioPath)"
              :controls="!enforcedConfig.isStrict"
              class="listen-audio"
              @ended="onListeningEnded"
            />

            <div v-if="enforcedConfig.isStrict && !listeningStarted" class="listen-start-wrap">
              <button
                type="button"
                class="bar-btn bar-btn--primary"
                @click="handleStartListeningPart"
              >
                <Play :size="15" />
                开始播放本套听力（单次连播）
              </button>
            </div>
          </div>

          <div class="notes-card scroll-soft">
            <!-- 若本 Part 配置了客观题，渲染完整做题区 -->
            <template v-if="currentListening.questions.length > 0">
              <div v-for="(q, idx) in currentListening.questions" :key="q.seqIndex" class="q-item">
                <div
                  v-if="shouldShowListeningInstruction(currentListening.questions, idx)"
                  class="q-inst"
                >
                  {{ q.instructionMd }}
                </div>
                <div
                  class="q-box"
                  :class="{
                    'is-ok':
                      gradeByKey[`${currentListening.id}_q${q.seqIndex + 1}`]?.isCorrect === true,
                    'is-bad':
                      gradeByKey[`${currentListening.id}_q${q.seqIndex + 1}`]?.isCorrect === false,
                  }"
                >
                  <div class="q-head">
                    <span class="q-num tabular-nums"
                      >Q{{ q.questionNumber ?? q.seqIndex + 1 }}</span
                    >
                    <p>{{ q.promptMd }}</p>
                  </div>
                  <img
                    v-if="q.imageRelPath"
                    class="writing-chart"
                    :src="toAudioUrl(q.imageRelPath)"
                    :alt="`Q${q.questionNumber ?? q.seqIndex + 1}`"
                  />
                  <div v-if="q.questionType === 'multi_choice'" class="opt-stack">
                    <button
                      v-for="opt in q.options"
                      :key="opt"
                      type="button"
                      class="opt-card"
                      :class="{
                        'is-selected': isListeningSelected(
                          `${currentListening.id}_q${q.seqIndex + 1}`,
                          opt,
                        ),
                      }"
                      :disabled="Boolean(submitResult)"
                      @click="
                        toggleListeningMulti(
                          `${currentListening.id}_q${q.seqIndex + 1}`,
                          extractOptionCode(opt),
                        )
                      "
                    >
                      {{ opt }}
                    </button>
                  </div>
                  <div
                    v-else-if="
                      (q.questionType === 'single_choice' ||
                        q.questionType === 'matching' ||
                        q.questionType === 'map_label') &&
                      q.options.length > 0
                    "
                    :class="q.options.every((o) => o.length <= 4) ? 'pill-row' : 'opt-stack'"
                  >
                    <button
                      v-for="opt in q.options"
                      :key="opt"
                      type="button"
                      :class="[
                        q.options.every((o) => o.length <= 4) ? 'pill-opt' : 'opt-card',
                        {
                          'is-selected': isListeningSelected(
                            `${currentListening.id}_q${q.seqIndex + 1}`,
                            opt,
                          ),
                        },
                      ]"
                      :disabled="Boolean(submitResult)"
                      @click="
                        setListeningSingle(
                          `${currentListening.id}_q${q.seqIndex + 1}`,
                          extractOptionCode(opt),
                        )
                      "
                    >
                      {{ opt }}
                    </button>
                  </div>
                  <input
                    v-else
                    type="text"
                    class="blank-field"
                    :value="
                      listeningAnswers[`${currentListening.id}_q${q.seqIndex + 1}`]?.[0] ?? ''
                    "
                    :disabled="Boolean(submitResult)"
                    placeholder="输入答案…"
                    @input="
                      setListeningSingle(
                        `${currentListening.id}_q${q.seqIndex + 1}`,
                        ($event.target as HTMLInputElement).value,
                      )
                    "
                  />
                  <div
                    v-if="gradeByKey[`${currentListening.id}_q${q.seqIndex + 1}`]"
                    class="q-result"
                  >
                    <span
                      :class="
                        gradeByKey[`${currentListening.id}_q${q.seqIndex + 1}`]?.isCorrect
                          ? 'txt-ok'
                          : 'txt-bad'
                      "
                    >
                      标准答案：{{
                        gradeByKey[`${currentListening.id}_q${q.seqIndex + 1}`]?.expectedDisplay
                      }}
                    </span>
                    <p v-if="q.explanationMd">{{ q.explanationMd }}</p>
                  </div>
                </div>
              </div>
            </template>

            <!-- 否则提供 10 题模拟答题卡 + 考场速记 -->
            <template v-else>
              <p class="listen-sheet-hint">
                当前书本的 <code>listening/*.md</code> 未内嵌
                <code>## Questions</code> 客观题，可使用下方 Part
                {{ activeListeningIdx + 1 }} 答题卡（Q{{ activeListeningIdx * 10 + 1 }}–Q{{
                  activeListeningIdx * 10 + 10
                }}）配合纸质/PDF 试卷作答；补充 <code>## Questions</code> 后重新导入即可自动判分。
              </p>
              <div class="listen-sheet-grid">
                <label v-for="n in 10" :key="n" class="listen-sheet-slot">
                  <span class="q-num tabular-nums">Q{{ activeListeningIdx * 10 + n }}</span>
                  <input
                    v-model="listeningPaperSheet[`${currentListening.id}_${n}`]"
                    type="text"
                    class="blank-field"
                    :disabled="Boolean(submitResult)"
                    :placeholder="`Q${activeListeningIdx * 10 + n} 答案…`"
                  />
                </label>
              </div>
              <label for="mock-listening-notes">听力考场草稿笔记（自动保存）</label>
              <textarea
                id="mock-listening-notes"
                v-model="listeningNotes"
                rows="5"
                placeholder="在此速记听力关键词、数字与答案…"
                :disabled="Boolean(submitResult)"
              />
            </template>
          </div>
        </template>
      </section>

      <!-- 2. 阅读考场（Passage 1-3 全真分屏） -->
      <section v-else-if="activeSection === 'reading'" class="mock-reading">
        <div v-if="readingDetails.length === 0" class="mock-empty">本套题暂无阅读文章。</div>
        <template v-else-if="currentPassage">
          <div class="sub-tabs">
            <button
              v-for="(det, idx) in readingDetails"
              :key="det.passage.id"
              type="button"
              class="sub-tab"
              :class="{ 'is-active': activePassageIdx === idx }"
              @click="activePassageIdx = idx"
            >
              {{ det.passage.unitLabel || `Passage ${idx + 1}` }} · {{ det.passage.title }}
            </button>
          </div>

          <div class="reading-split">
            <article class="pane scroll-soft">
              <h2 class="pane-title font-editorial">{{ currentPassage.passage.title }}</h2>
              <div v-for="p in currentParagraphs" :key="p.key" class="para-row">
                <span class="para-tag">{{ p.key }}</span>
                <p>{{ p.text }}</p>
              </div>
            </article>

            <div class="pane scroll-soft">
              <div
                v-for="(q, idx) in currentPassage.questions"
                :id="`mock-q-${q.id}`"
                :key="q.id"
                class="q-item"
              >
                <div v-if="shouldShowInstruction(currentPassage.questions, idx)" class="q-inst">
                  {{ q.instructionMd }}
                </div>

                <div
                  class="q-box"
                  :class="{
                    'is-ok': gradeByKey[q.id]?.isCorrect === true,
                    'is-bad': gradeByKey[q.id]?.isCorrect === false,
                  }"
                >
                  <div class="q-head">
                    <span class="q-num tabular-nums"
                      >Q{{ q.questionNumber ?? q.seqIndex + 1 }}</span
                    >
                    <p>{{ q.promptMd }}</p>
                  </div>

                  <div v-if="q.questionType === 'tfng'" class="pill-row">
                    <button
                      v-for="opt in ['TRUE', 'FALSE', 'NOT GIVEN']"
                      :key="opt"
                      type="button"
                      class="pill-opt"
                      :class="{ 'is-selected': isSelected(q.id, opt) }"
                      :disabled="Boolean(submitResult)"
                      @click="setSingleAnswer(q.id, opt)"
                    >
                      {{ opt }}
                    </button>
                  </div>

                  <div v-else-if="q.questionType === 'ynng'" class="pill-row">
                    <button
                      v-for="opt in ['YES', 'NO', 'NOT GIVEN']"
                      :key="opt"
                      type="button"
                      class="pill-opt"
                      :class="{ 'is-selected': isSelected(q.id, opt) }"
                      :disabled="Boolean(submitResult)"
                      @click="setSingleAnswer(q.id, opt)"
                    >
                      {{ opt }}
                    </button>
                  </div>

                  <div v-else-if="q.questionType === 'multi_choice'" class="opt-stack">
                    <button
                      v-for="opt in q.options"
                      :key="opt"
                      type="button"
                      class="opt-card"
                      :class="{ 'is-selected': isSelected(q.id, opt) }"
                      :disabled="Boolean(submitResult)"
                      @click="toggleMultiAnswer(q.id, extractOptionCode(opt))"
                    >
                      {{ opt }}
                    </button>
                  </div>

                  <div
                    v-else-if="
                      (q.questionType === 'single_choice' ||
                        q.questionType === 'matching' ||
                        q.questionType === 'map_label') &&
                      q.options.length > 0
                    "
                    :class="q.options.every((o) => o.length <= 4) ? 'pill-row' : 'opt-stack'"
                  >
                    <button
                      v-for="opt in q.options"
                      :key="opt"
                      type="button"
                      :class="[
                        q.options.every((o) => o.length <= 4) ? 'pill-opt' : 'opt-card',
                        { 'is-selected': isSelected(q.id, opt) },
                      ]"
                      :disabled="Boolean(submitResult)"
                      @click="setSingleAnswer(q.id, extractOptionCode(opt))"
                    >
                      {{ opt }}
                    </button>
                  </div>

                  <input
                    v-else
                    type="text"
                    class="blank-field"
                    :value="readingAnswers[q.id]?.[0] ?? ''"
                    :disabled="Boolean(submitResult)"
                    placeholder="输入答案…"
                    @input="setSingleAnswer(q.id, ($event.target as HTMLInputElement).value)"
                  />

                  <div v-if="gradeByKey[q.id]" class="q-result">
                    <span :class="gradeByKey[q.id]?.isCorrect ? 'txt-ok' : 'txt-bad'">
                      <CheckCircle2 v-if="gradeByKey[q.id]?.isCorrect" :size="13" />
                      <XCircle v-else :size="13" />
                      标准答案：{{ gradeByKey[q.id]?.expectedDisplay }}
                    </span>
                    <p v-if="q.explanationMd">{{ q.explanationMd }}</p>
                  </div>
                </div>
              </div>
            </div>
          </div>

          <!-- 1-40 全套题号导航 -->
          <footer class="q-nav">
            <span class="q-nav__summary tabular-nums">
              已答 {{ answeredReadingCount }} / {{ allReadingQuestions.length }}
            </span>
            <button
              v-for="entry in allReadingQuestions"
              :key="entry.question.id"
              type="button"
              class="q-pill tabular-nums"
              :class="{
                'is-answered':
                  !submitResult &&
                  (readingAnswers[entry.question.id] ?? []).some((s) => s.trim().length > 0),
                'is-ok': gradeByKey[entry.question.id]?.isCorrect === true,
                'is-bad': gradeByKey[entry.question.id]?.isCorrect === false,
              }"
              @click="jumpToReadingQuestion(entry.passageIdx, entry.question.id)"
            >
              {{ entry.question.questionNumber ?? entry.question.seqIndex + 1 }}
            </button>
          </footer>
        </template>
      </section>

      <!-- 3. 写作考场（Task 1 + Task 2） -->
      <section v-else-if="activeSection === 'writing'" class="mock-writing">
        <div v-if="writingTasks.length === 0" class="mock-empty">本套题暂无写作题目。</div>
        <template v-else-if="currentWriting">
          <div class="sub-tabs">
            <button
              v-for="(task, idx) in writingTasks"
              :key="task.id"
              type="button"
              class="sub-tab"
              :class="{ 'is-active': activeWritingIdx === idx }"
              @click="activeWritingIdx = idx"
            >
              {{ task.unitLabel }} · {{ task.taskType === 'task2' ? 'Task 2' : 'Task 1' }} ({{
                countWords(writingTexts[task.id] ?? '')
              }}
              词)
            </button>
          </div>

          <div class="reading-split">
            <article class="pane scroll-soft">
              <h2 class="pane-title font-editorial">{{ currentWriting.title }}</h2>
              <p class="prompt-body">{{ cleanPromptMd(currentWriting.promptMd) }}</p>
              <img
                v-if="currentWriting.imagePath"
                class="writing-chart"
                :src="toAudioUrl(currentWriting.imagePath)"
                :alt="currentWriting.title"
              />
            </article>

            <div class="pane writing-editor-pane">
              <div class="writing-editor-head">
                <strong>作答区</strong>
                <span class="tabular-nums">
                  当前 {{ countWords(writingTexts[currentWriting.id] ?? '') }} 词 · 建议 ≥
                  {{ currentWriting.taskType === 'task2' ? 250 : 150 }} 词
                </span>
              </div>
              <textarea
                v-model="writingTexts[currentWriting.id]"
                class="writing-textarea"
                placeholder="Write your response here..."
                spellcheck="false"
                :disabled="Boolean(submitResult)"
              />
            </div>
          </div>
        </template>
      </section>
    </div>

    <!-- 提前退出二次高警示确认 -->
    <ConfirmDialog
      :open="exitDialogOpen"
      title="确认提前退出模拟考？"
      description="提前退出会立即按当前已作答内容结算（标记为 EarlyExit），不可恢复继续答题。确认要现在退出吗？"
      confirm-label="确认提前退出并结算"
      cancel-label="继续答题"
      danger
      @update:open="exitDialogOpen = $event"
      @confirm="finalizeExam('EarlyExit')"
    />

    <!-- 正式交卷确认 -->
    <ConfirmDialog
      :open="submitDialogOpen"
      title="确认现在交卷？"
      :description="`当前阅读已作答 ${answeredReadingCount}/${allReadingQuestions.length} 题。交卷后客观题立即评分，作文将在后台异步调用 AI 批改（断网也会安全归档）。`"
      confirm-label="确认交卷"
      cancel-label="再检查一下"
      @update:open="submitDialogOpen = $event"
      @confirm="finalizeExam('Completed')"
    />

    <!-- 关窗二次高警示确认（考试进行中拦截窗口关闭） -->
    <ConfirmDialog
      :open="closeDialogOpen"
      title="确认关闭窗口并退出模拟考？"
      :description="
        enforcedConfig.isStrict
          ? '全真模考仍在进行中！关闭窗口会立即中断本场考试，未交卷的会话将在下次启动时按真实墙上时钟恢复或自动超时结算。建议先点击「交卷评分」完成本场考试。确认关闭窗口吗？'
          : '模拟考尚未交卷，关闭窗口会中断当前作答。草稿每 8 秒静默保存，重新启动后可扣时续考。确认关闭窗口吗？'
      "
      confirm-label="确认关闭窗口"
      cancel-label="继续考试"
      :loading="closingWindow"
      @update:open="onCloseDialogOpenChange"
      @confirm="confirmWindowClose"
    />
  </div>
</template>

<style scoped>
.mock-runner {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  gap: 10px;
}

.mock-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  flex: none;
}

.mock-bar__left {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.mode-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px 9px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 700;
  flex: none;
}

.mode-badge.is-strict {
  background: color-mix(in srgb, #e11d48 14%, transparent);
  color: #be123c;
}

.mode-badge.is-custom {
  background: var(--accent-soft);
  color: var(--accent);
}

.mock-bar__title {
  margin: 0;
  font-size: 16px;
  color: var(--text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.mock-bar__sections {
  display: flex;
  gap: 4px;
}

.sec-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 12px;
  border-radius: 10px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.sec-btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.mock-bar__right {
  display: flex;
  align-items: center;
  gap: 8px;
}

.countdown-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 12px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 700;
}

.countdown-pill.is-warn {
  background: rgba(245, 158, 11, 0.16);
  color: #b45309;
}

.countdown-pill.is-danger {
  background: rgba(225, 29, 72, 0.16);
  color: #be123c;
}

.bar-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.bar-btn--warn {
  color: #be123c;
  border-color: color-mix(in srgb, #e11d48 30%, var(--border-subtle));
}

.bar-btn--primary {
  border-color: transparent;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.result-banner {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
  gap: 10px;
  padding: 12px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  flex: none;
}

.result-stat {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.result-stat span {
  font-size: 11px;
  color: var(--text-muted);
}

.result-stat strong {
  font-size: 16px;
  color: var(--text-primary);
}

.result-stat--accent strong {
  color: var(--accent);
}

.result-stat--grade {
  min-width: 0;
}

.result-grade-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
}

.result-grade-row strong {
  font-size: 14px;
  line-height: 1.4;
}

.grade-refresh-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 26px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease;
}

.grade-refresh-btn:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.grade-refresh-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.grade-poll-note {
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1.5;
}

.pause-mask,
.mock-empty {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  border: 1px dashed var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
  color: var(--text-secondary);
}

.mock-body,
.mock-reading,
.mock-writing,
.mock-listening {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sub-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  flex: none;
}

.sub-tab {
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.sub-tab.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.sub-tab:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.listen-card,
.notes-card {
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.listen-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.listen-card__head h2 {
  margin: 0;
  font-size: 16px;
}

.strict-note {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
  color: #be123c;
  font-weight: 600;
}

.listen-audio {
  width: 100%;
}

.notes-card {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
}

.listen-sheet-hint {
  margin: 0;
  padding: 9px 12px;
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.55;
}

.listen-sheet-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
  gap: 8px;
}

.listen-sheet-slot {
  display: flex;
  align-items: center;
  gap: 6px;
}

.notes-card label {
  font-size: 12px;
  font-weight: 700;
  color: var(--text-secondary);
}

.notes-card textarea {
  width: 100%;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 13.5px;
  line-height: 1.65;
  resize: vertical;
}

.reading-split {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 10px;
}

@media (min-width: 960px) {
  .reading-split {
    grid-template-columns: minmax(0, 1.05fr) minmax(0, 0.95fr);
  }
}

.pane {
  min-height: 0;
  overflow-y: auto;
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.pane-title {
  margin: 0;
  font-size: 19px;
}

.para-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.para-tag {
  flex: none;
  margin-top: 3px;
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 700;
}

.para-row p {
  margin: 0;
  font-size: 14px;
  line-height: 1.8;
  color: var(--text-primary);
}

.q-item {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.q-inst {
  padding: 9px 11px;
  border-left: 3px solid var(--accent);
  border-radius: 8px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.55;
}

.q-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.q-box.is-ok {
  border-color: rgba(16, 185, 129, 0.5);
}

.q-box.is-bad {
  border-color: rgba(225, 29, 72, 0.5);
}

.q-head {
  display: flex;
  align-items: flex-start;
  gap: 8px;
}

.q-num {
  flex: none;
  padding: 2px 7px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.q-head p {
  margin: 0;
  font-size: 13px;
  line-height: 1.55;
}

.pill-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pill-opt {
  min-width: 40px;
  height: 30px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.pill-opt.is-selected {
  border-color: transparent;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.opt-stack {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.opt-card {
  padding: 8px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12.5px;
  text-align: left;
}

.opt-card.is-selected {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.blank-field {
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13px;
}

.q-result {
  padding-top: 6px;
  border-top: 1px dashed var(--border-subtle);
  font-size: 12px;
}

.q-result p {
  margin: 4px 0 0;
  color: var(--text-secondary);
}

.txt-ok {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: #059669;
  font-weight: 700;
}

.txt-bad {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: #e11d48;
  font-weight: 700;
}

.q-nav {
  flex: none;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.q-nav__summary {
  margin-right: 6px;
  font-size: 11.5px;
  font-weight: 700;
  color: var(--text-secondary);
}

.q-pill {
  min-width: 28px;
  height: 26px;
  padding: 0 6px;
  border: 1px solid var(--border-subtle);
  border-radius: 7px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 700;
}

.q-pill.is-answered {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.q-pill.is-ok {
  border-color: transparent;
  background: #10b981;
  color: #ffffff;
}

.q-pill.is-bad {
  border-color: transparent;
  background: #e11d48;
  color: #ffffff;
}

.prompt-body {
  margin: 0;
  white-space: pre-wrap;
  font-size: 13.5px;
  line-height: 1.75;
}

.writing-chart {
  width: 100%;
  max-height: 300px;
  object-fit: contain;
  padding: 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: #ffffff;
}

.writing-editor-pane {
  display: flex;
  flex-direction: column;
}

.writing-editor-head {
  display: flex;
  justify-content: space-between;
  font-size: 12px;
  color: var(--text-secondary);
}

.writing-textarea {
  flex: 1;
  min-height: 320px;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.75;
  resize: none;
}

.spin {
  animation: spin 0.9s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
