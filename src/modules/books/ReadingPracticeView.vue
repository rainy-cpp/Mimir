<script setup lang="ts">
/**
 * 雅思机考分屏阅读练习视图：
 * - 左侧只读原文（支持 [P1]/[PA] 段落编号、划词高亮与独立批注、交卷后点击证据段落高亮跳转）；
 * - 右侧客观题（TFNG / YNNG / 单选 / 多选 / 填空 / 匹配，按 instruction 自动分组展示题干指引）；
 * - 底部题号导航条 + 计时器 + 一键交卷评分 + Obsidian 笔记导出。
 */
import { computed, onBeforeUnmount, onMounted, ref, watch, type CSSProperties } from 'vue'
import {
  ArrowLeft,
  ArrowLeftRight,
  Bookmark,
  CheckCircle2,
  Clock,
  Download,
  GitFork,
  Highlighter,
  LoaderCircle,
  MapPin,
  Plus,
  RotateCcw,
  Send,
  Star,
  Trash2,
  X,
  XCircle,
} from 'lucide-vue-next'
import {
  deleteParaphrasePair,
  listParaphrasePairs,
  saveParaphrasePair,
  type ParaphrasePair,
} from '@/api/paraphrase'
import {
  deleteReadingAnnotation,
  exportReadingObsidian,
  getObsidianVaultDir,
  getReadingPassage,
  saveObsidianVaultDir,
  saveReadingAnnotation,
  submitReadingAttempt,
} from '@/api/books'
import { pickObsidianVaultDir } from '@/api/dialog'
import { addAndAnalyzeSentence } from '@/api/syntax'
import { useAppStore } from '@/stores/app'
import type {
  ExamGradeResult,
  QuestionGradeItem,
  ReadingAnnotation,
  ReadingPassageDetail,
  ReadingQuestion,
} from '@/types/books'
import { errorMessage } from '@/utils/errors'

const props = defineProps<{
  passageId: string
}>()

const emit = defineEmits<{
  (e: 'back'): void
}>()

const app = useAppStore()

const detail = ref<ReadingPassageDetail | null>(null)
const loading = ref(true)
const loadError = ref('')

const answers = ref<Record<string, string[]>>({})
const submitting = ref(false)
const gradeResult = ref<ExamGradeResult | null>(null)
const exporting = ref(false)
const paraphraseOpen = ref(false)
const paraphraseSource = ref('')
const paraphraseTarget = ref('')
const paraphraseSaving = ref(false)
const paraphrasePairs = ref<ParaphrasePair[]>([])

async function loadPassageParaphrases(passageId: string): Promise<void> {
  try {
    paraphrasePairs.value = await listParaphrasePairs(null, passageId, 80)
  } catch {
    paraphrasePairs.value = []
  }
}

async function handleSaveParaphrase(): Promise<void> {
  if (!detail.value || paraphraseSaving.value) return
  const src = paraphraseSource.value.trim()
  const tgt = paraphraseTarget.value.trim()
  if (!src || !tgt) return
  paraphraseSaving.value = true
  try {
    const res = await saveParaphrasePair({
      sourceExpr: src,
      targetExpr: tgt,
      passageId: detail.value.passage.id,
      enqueueFsrs: true,
    })
    paraphrasePairs.value = [res.pair, ...paraphrasePairs.value]
    paraphraseSource.value = ''
    paraphraseTarget.value = ''
    app.toast('success', '已保存并加入复习队列')
  } catch (err) {
    app.toast('error', errorMessage(err, '保存同义替换失败'))
  } finally {
    paraphraseSaving.value = false
  }
}

async function handleDeleteParaphrase(id: string): Promise<void> {
  try {
    await deleteParaphrasePair(id)
    paraphrasePairs.value = paraphrasePairs.value.filter((item) => item.id !== id)
  } catch (err) {
    app.toast('error', errorMessage(err, '删除同义替换失败'))
  }
}

const DEFAULT_TIME_LIMIT_SEC = 20 * 60
const MIN_SPLIT_PERCENT = 30
const MAX_SPLIT_PERCENT = 70

const elapsedSec = ref(0)
/** 真正倒计时：从 passage.timeLimitSec 开始递减，到 0 自动交卷一次。 */
const remainingSec = ref(0)
const timedOut = ref(false)
let timerHandle: number | null = null

const totalTimeSec = computed(() => {
  const raw = detail.value?.passage.timeLimitSec ?? 0
  return raw > 0 ? Math.floor(raw) : DEFAULT_TIME_LIMIT_SEC
})
/** 交卷后 / 倒计时归零后 / 提交中锁定全部作答控件。 */
const inputsLocked = computed(
  () => Boolean(gradeResult.value) || timedOut.value || submitting.value,
)

/** 题目标星：独立于作答与批改结果，按题目 ID 持久于本次练习会话。 */
const starred = ref<Record<string, boolean>>({})

/** 左右分栏拖拽：左栏占容器宽度的百分比，限制在 30%–70%。 */
const splitPercent = ref(54)
const isDraggingSplit = ref(false)
const splitContainerRef = ref<HTMLElement | null>(null)
const splitStyle = computed<CSSProperties>(() => ({
  '--split-left': `${splitPercent.value}%`,
}))

const activeEvidencePara = ref<string | null>(null)
const highlightColor = ref<'yellow' | 'green' | 'blue'>('yellow')
const pendingSelection = ref<{
  paragraphKey: string
  startOffset: number
  endOffset: number
  text: string
} | null>(null)
const noteDraft = ref('')
const savingNote = ref(false)
const splittingSelection = ref(false)

function annotationsForParagraph(paraKey: string): ReadingAnnotation[] {
  return (detail.value?.annotations ?? [])
    .filter((a) => a.paragraphKey === paraKey)
    .sort((a, b) => a.startOffset - b.startOffset)
}

function pendingIsSentence(): boolean {
  const txt = pendingSelection.value?.text ?? ''
  return (
    txt
      .trim()
      .split(/\s+/)
      .filter((t) => /[A-Za-z]/.test(t)).length > 3
  )
}

async function sendPendingToSyntax(): Promise<void> {
  if (!pendingSelection.value || !detail.value || splittingSelection.value) return
  splittingSelection.value = true
  try {
    await addAndAnalyzeSentence({
      sentenceEn: pendingSelection.value.text,
      sourceLabel: `${detail.value.passage.unitLabel || detail.value.passage.title} · ${pendingSelection.value.paragraphKey}`,
    })
    app.toast('success', '已加入「句式分析」')
    pendingSelection.value = null
    window.getSelection()?.removeAllRanges()
  } catch (err) {
    app.toast('error', errorMessage(err, '加入句式分析失败'))
  } finally {
    splittingSelection.value = false
  }
}

interface ParsedParagraph {
  key: string
  label: string
  text: string
}

interface TextSegment {
  text: string
  color?: string
  note?: string
}

const paragraphs = computed<ParsedParagraph[]>(() => {
  const md = detail.value?.passage.contentMd ?? ''
  if (!md.trim()) return []
  return md
    .split(/\r?\n\s*\r?\n/)
    .map((block, idx) => {
      const trimmed = block.trim()
      const tagMatch = trimmed.match(/^\[([A-Za-z0-9_-]+)\]\s*(.*)$/s)
      if (tagMatch && tagMatch[1]) {
        return {
          key: tagMatch[1],
          label: tagMatch[1],
          text: (tagMatch[2] ?? '').trim(),
        }
      }
      const key = `P${idx + 1}`
      return { key, label: key, text: trimmed }
    })
    .filter((p) => p.text.length > 0)
})

const gradeByQuestion = computed<Record<string, QuestionGradeItem>>(() => {
  const map: Record<string, QuestionGradeItem> = {}
  for (const item of gradeResult.value?.items ?? []) {
    map[item.questionKey] = item
  }
  return map
})

const answeredCount = computed(() => {
  const questions = detail.value?.questions ?? []
  return questions.filter((q) => {
    const val = answers.value[q.id] ?? []
    return val.some((s) => s.trim().length > 0)
  }).length
})

function formatTimer(sec: number): string {
  const m = Math.floor(sec / 60)
  const s = sec % 60
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
}

function startTimer(): void {
  stopTimer()
  if (gradeResult.value || timedOut.value || submitting.value) return
  timerHandle = window.setInterval(() => {
    if (gradeResult.value || submitting.value) return
    if (remainingSec.value <= 0) {
      stopTimer()
      return
    }
    remainingSec.value = Math.max(0, remainingSec.value - 1)
    elapsedSec.value += 1
    if (remainingSec.value === 0) {
      stopTimer()
      timedOut.value = true
      void handleSubmit({ auto: true })
    }
  }, 1000)
}

function stopTimer(): void {
  if (timerHandle !== null) {
    window.clearInterval(timerHandle)
    timerHandle = null
  }
}

/** 重置为完整考试时长并开始倒计时（进入文章 / 重新作答时调用）。 */
function resetCountdown(): void {
  stopTimer()
  elapsedSec.value = 0
  remainingSec.value = totalTimeSec.value
  timedOut.value = false
  startTimer()
}

function toggleStar(qId: string): void {
  starred.value = { ...starred.value, [qId]: !starred.value[qId] }
}

function isStarred(qId: string): boolean {
  return Boolean(starred.value[qId])
}

function clampSplitPercent(percent: number): number {
  return Math.min(MAX_SPLIT_PERCENT, Math.max(MIN_SPLIT_PERCENT, percent))
}

function onDividerPointerMove(event: PointerEvent): void {
  const container = splitContainerRef.value
  if (!container) return
  const rect = container.getBoundingClientRect()
  if (rect.width <= 0) return
  const raw = ((event.clientX - rect.left) / rect.width) * 100
  splitPercent.value = Math.round(clampSplitPercent(raw) * 10) / 10
}

function onDividerPointerEnd(): void {
  isDraggingSplit.value = false
  window.removeEventListener('pointermove', onDividerPointerMove)
  window.removeEventListener('pointerup', onDividerPointerEnd)
  window.removeEventListener('pointercancel', onDividerPointerEnd)
}

function onDividerPointerDown(event: PointerEvent): void {
  // 仅主指针（鼠标左键 / 触屏 / 触控笔）可拖动。
  if (event.button !== 0) return
  // 窄屏为单栏布局，分隔条隐藏，不启用拖拽。
  if (typeof window !== 'undefined' && !window.matchMedia('(min-width: 960px)').matches) return
  event.preventDefault()
  isDraggingSplit.value = true
  window.addEventListener('pointermove', onDividerPointerMove)
  window.addEventListener('pointerup', onDividerPointerEnd)
  window.addEventListener('pointercancel', onDividerPointerEnd)
}

function onDividerKeydown(event: KeyboardEvent): void {
  if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
  event.preventDefault()
  const delta = event.key === 'ArrowLeft' ? -2 : 2
  splitPercent.value = clampSplitPercent(splitPercent.value + delta)
}

function questionDisplayNumber(q: ReadingQuestion): number {
  return q.questionNumber ?? q.seqIndex + 1
}

function shouldShowInstruction(index: number): boolean {
  const list = detail.value?.questions ?? []
  const curr = list[index]?.instructionMd?.trim()
  if (!curr) return false
  if (index === 0) return true
  const prev = list[index - 1]?.instructionMd?.trim()
  return curr !== prev
}

function extractOptionCode(option: string): string {
  const m = option.trim().match(/^([A-Za-z0-9]{1,5})[.)]\s+/)
  return m && m[1] ? m[1] : option.trim()
}

function setSingleAnswer(qId: string, val: string): void {
  if (inputsLocked.value) return
  answers.value[qId] = val.trim() ? [val] : []
}

function toggleMultiAnswer(qId: string, code: string): void {
  if (inputsLocked.value) return
  const current = new Set(answers.value[qId] ?? [])
  if (current.has(code)) {
    current.delete(code)
  } else {
    current.add(code)
  }
  answers.value[qId] = Array.from(current).sort()
}

function isOptionSelected(qId: string, option: string): boolean {
  const code = extractOptionCode(option)
  const current = answers.value[qId] ?? []
  return current.includes(code) || current.includes(option)
}

function fillBlankValue(qId: string): string {
  return answers.value[qId]?.[0] ?? ''
}

function onFillBlankInput(qId: string, event: Event): void {
  if (inputsLocked.value) return
  const val = (event.target as HTMLInputElement).value
  answers.value[qId] = val ? [val] : []
}

function jumpToParagraph(paraKey: string): void {
  activeEvidencePara.value = paraKey
  const el = document.getElementById(`reading-para-${paraKey}`)
  el?.scrollIntoView({ behavior: 'smooth', block: 'center' })
}

function jumpToQuestion(qId: string): void {
  const el = document.getElementById(`reading-q-${qId}`)
  el?.scrollIntoView({ behavior: 'smooth', block: 'center' })
}

function buildParagraphSegments(para: ParsedParagraph): TextSegment[] {
  const anns = (detail.value?.annotations ?? [])
    .filter((a) => a.paragraphKey === para.key)
    .sort((a, b) => a.startOffset - b.startOffset)
  if (anns.length === 0) return [{ text: para.text }]

  const segments: TextSegment[] = []
  let cursor = 0
  const len = para.text.length
  for (const ann of anns) {
    const start = Math.max(cursor, Math.min(ann.startOffset, len))
    const end = Math.max(start, Math.min(ann.endOffset, len))
    if (start > cursor) {
      segments.push({ text: para.text.slice(cursor, start) })
    }
    if (end > start) {
      segments.push({
        text: para.text.slice(start, end),
        color: ann.highlightColor,
        note: ann.noteMd || undefined,
      })
      cursor = end
    }
  }
  if (cursor < len) {
    segments.push({ text: para.text.slice(cursor) })
  }
  return segments
}

function handleParagraphMouseUp(para: ParsedParagraph): void {
  const sel = window.getSelection()
  if (!sel || sel.isCollapsed) return
  const selectedText = sel.toString().trim()
  if (selectedText.length < 2) return
  const idx = para.text.indexOf(selectedText)
  if (idx < 0) return
  pendingSelection.value = {
    paragraphKey: para.key,
    startOffset: idx,
    endOffset: idx + selectedText.length,
    text: selectedText,
  }
  noteDraft.value = ''
}

async function confirmHighlight(): Promise<void> {
  if (!pendingSelection.value || !detail.value) return
  savingNote.value = true
  try {
    const saved = await saveReadingAnnotation({
      passageId: detail.value.passage.id,
      paragraphKey: pendingSelection.value.paragraphKey,
      startOffset: pendingSelection.value.startOffset,
      endOffset: pendingSelection.value.endOffset,
      highlightColor: highlightColor.value,
      noteMd: noteDraft.value.trim(),
    })
    detail.value.annotations.push(saved)
    pendingSelection.value = null
    noteDraft.value = ''
    window.getSelection()?.removeAllRanges()
  } catch (err) {
    app.toast('error', errorMessage(err, '保存批注失败'))
  } finally {
    savingNote.value = false
  }
}

async function removeAnnotation(ann: ReadingAnnotation): Promise<void> {
  if (!detail.value) return
  try {
    await deleteReadingAnnotation(ann.id)
    detail.value.annotations = detail.value.annotations.filter((a) => a.id !== ann.id)
  } catch (err) {
    app.toast('error', errorMessage(err, '删除批注失败'))
  }
}

async function handleSubmit(options: { auto?: boolean } = {}): Promise<void> {
  if (!detail.value || submitting.value || gradeResult.value) return
  // 倒计时归零后只允许 timer 触发的那一次自动交卷；手动提交一律忽略。
  if (timedOut.value && !options.auto) return
  submitting.value = true
  try {
    stopTimer()
    const result = await submitReadingAttempt(
      detail.value.passage.id,
      answers.value,
      elapsedSec.value,
    )
    gradeResult.value = result
    app.toast(
      'success',
      options.auto
        ? `考试时间到，已自动交卷：答对 ${result.correctCount}/${result.totalCount} 题（预估 Band ${result.estimatedBand.toFixed(1)}）`
        : `已交卷：答对 ${result.correctCount}/${result.totalCount} 题（预估 Band ${result.estimatedBand.toFixed(1)}）`,
    )
  } catch (err) {
    app.toast(
      'error',
      errorMessage(err, options.auto ? '时间到自动交卷失败，请检查后重试' : '提交评分失败'),
    )
    // 手动交卷失败：恢复倒计时；时间到后的自动交卷保持锁定，不再重复触发。
    if (!timedOut.value) startTimer()
  } finally {
    submitting.value = false
  }
}

function handleRetry(): void {
  gradeResult.value = null
  activeEvidencePara.value = null
  answers.value = {}
  pendingSelection.value = null
  resetCountdown()
}

async function handleExportObsidian(): Promise<void> {
  if (!detail.value || exporting.value) return
  exporting.value = true
  try {
    let dir = await getObsidianVaultDir()
    if (!dir) {
      dir = await pickObsidianVaultDir()
      if (!dir) return
      await saveObsidianVaultDir(dir)
    }
    const res = await exportReadingObsidian(detail.value.passage.id, dir)
    app.toast('success', `已导出 Obsidian 阅读笔记：${res.filePath}`)
  } catch (err) {
    app.toast('error', errorMessage(err, '导出 Obsidian 笔记失败'))
  } finally {
    exporting.value = false
  }
}

async function loadPassage(): Promise<void> {
  loading.value = true
  loadError.value = ''
  stopTimer()
  gradeResult.value = null
  answers.value = {}
  starred.value = {}
  pendingSelection.value = null
  activeEvidencePara.value = null
  elapsedSec.value = 0
  remainingSec.value = 0
  timedOut.value = false
  try {
    detail.value = await getReadingPassage(props.passageId)
    void loadPassageParaphrases(props.passageId)
    resetCountdown()
  } catch (err) {
    loadError.value = errorMessage(err, '加载阅读文章失败')
  } finally {
    loading.value = false
  }
}

watch(
  () => props.passageId,
  () => {
    void loadPassage()
  },
)

onMounted(() => {
  void loadPassage()
})

onBeforeUnmount(() => {
  stopTimer()
  onDividerPointerEnd()
})
</script>

<template>
  <div class="reading-studio">
    <!-- 顶部考试工具栏 -->
    <header class="reading-bar">
      <div class="reading-bar__left">
        <button type="button" class="reading-back-btn" @click="emit('back')">
          <ArrowLeft :size="15" />
          返回题库
        </button>
        <div v-if="detail" class="reading-bar__title">
          <span class="reading-unit">{{ detail.passage.unitLabel }}</span>
          <h1 class="font-editorial">{{ detail.passage.title }}</h1>
        </div>
      </div>

      <div v-if="detail" class="reading-bar__right">
        <span
          class="reading-timer tabular-nums"
          :class="{
            'is-warn': remainingSec <= 300 && remainingSec > 60,
            'is-danger': remainingSec <= 60,
          }"
          :title="`剩余时间 / 总时长 ${formatTimer(totalTimeSec)}`"
          role="timer"
          :aria-label="`考试剩余时间 ${formatTimer(remainingSec)}`"
        >
          <Clock :size="14" />
          剩余 {{ formatTimer(remainingSec) }}
          <span class="reading-timer__total">/ {{ formatTimer(totalTimeSec) }}</span>
        </span>

        <button
          type="button"
          class="reading-tool-btn"
          :class="{ 'is-active': paraphraseOpen }"
          @click="paraphraseOpen = !paraphraseOpen"
        >
          <ArrowLeftRight :size="14" />
          同义替换{{ paraphrasePairs.length > 0 ? ` (${paraphrasePairs.length})` : '' }}
        </button>

        <button
          type="button"
          class="reading-tool-btn"
          :disabled="exporting"
          title="导出带批注与错题的 Markdown 到 Obsidian Vault"
          @click="handleExportObsidian"
        >
          <LoaderCircle v-if="exporting" :size="14" class="spin" />
          <Download v-else :size="14" />
          导出笔记
        </button>

        <button
          v-if="!gradeResult"
          type="button"
          class="reading-submit-btn"
          :disabled="submitting || timedOut"
          @click="handleSubmit()"
        >
          <LoaderCircle v-if="submitting" :size="14" class="spin" />
          <Send v-else :size="14" />
          {{
            submitting
              ? timedOut
                ? '时间到，交卷中…'
                : '交卷中…'
              : timedOut
                ? '考试时间到'
                : `交卷评分 (${answeredCount}/${detail.questions.length})`
          }}
        </button>
        <button v-else type="button" class="reading-tool-btn" @click="handleRetry">
          <RotateCcw :size="14" />
          重新作答
        </button>
      </div>
    </header>

    <!-- 加载 / 错误 -->
    <div v-if="loading" class="reading-state">
      <LoaderCircle :size="22" class="spin" />
      <span>正在加载阅读文章与试题…</span>
    </div>
    <div v-else-if="loadError" class="reading-state">
      <p>{{ loadError }}</p>
      <button type="button" class="reading-tool-btn" @click="loadPassage">重试</button>
    </div>

    <template v-else-if="detail">
      <!-- 交卷成绩条 -->
      <section v-if="gradeResult" class="grade-banner">
        <div class="grade-stat">
          <span>答对题数</span>
          <strong class="tabular-nums">
            {{ gradeResult.correctCount }} / {{ gradeResult.totalCount }}
          </strong>
        </div>
        <div class="grade-stat">
          <span>正确率</span>
          <strong class="tabular-nums">{{ gradeResult.scorePercent.toFixed(1) }}%</strong>
        </div>
        <div class="grade-stat grade-stat--accent">
          <span>预估雅思阅读分</span>
          <strong class="tabular-nums">Band {{ gradeResult.estimatedBand.toFixed(1) }}</strong>
        </div>
        <div class="grade-stat">
          <span>用时</span>
          <strong class="tabular-nums">{{ formatTimer(elapsedSec) }}</strong>
        </div>
      </section>

      <!-- 同义替换速记条 -->
      <section v-if="paraphraseOpen" class="paraphrase-bar" aria-label="同义替换记录">
        <form class="paraphrase-form" @submit.prevent="handleSaveParaphrase">
          <input
            v-model="paraphraseSource"
            type="text"
            class="paraphrase-input"
            placeholder="题干表达"
            :disabled="paraphraseSaving"
          />
          <ArrowLeftRight :size="13" aria-hidden="true" />
          <input
            v-model="paraphraseTarget"
            type="text"
            class="paraphrase-input"
            placeholder="原文替换"
            :disabled="paraphraseSaving"
          />
          <button
            type="submit"
            class="btn btn-primary btn-sm"
            :disabled="paraphraseSaving || !paraphraseSource.trim() || !paraphraseTarget.trim()"
          >
            <Plus :size="13" aria-hidden="true" />
            保存
          </button>
        </form>
        <div v-if="paraphrasePairs.length > 0" class="paraphrase-chips">
          <span v-for="pair in paraphrasePairs" :key="pair.id" class="paraphrase-chip">
            <span
              >{{ pair.sourceExpr }} ⇄ <strong>{{ pair.targetExpr }}</strong></span
            >
            <button
              type="button"
              class="paraphrase-chip__del"
              aria-label="删除同义替换"
              @click="handleDeleteParaphrase(pair.id)"
            >
              <X :size="11" aria-hidden="true" />
            </button>
          </span>
        </div>
      </section>

      <!-- 左右分屏主体 -->
      <div
        ref="splitContainerRef"
        class="reading-split"
        :class="{ 'is-dragging': isDraggingSplit }"
        :style="splitStyle"
      >
        <!-- 左栏：只读原文 + 高亮批注 -->
        <section class="passage-pane" aria-label="阅读原文">
          <div class="passage-scroll scroll-soft">
            <article class="passage-article">
              <div
                v-for="para in paragraphs"
                :id="`reading-para-${para.key}`"
                :key="para.key"
                class="passage-para"
                :class="{ 'is-evidence': activeEvidencePara === para.key }"
                @mouseup="handleParagraphMouseUp(para)"
              >
                <span class="para-badge">{{ para.label }}</span>
                <div class="para-body">
                  <p class="para-text">
                    <template v-for="(seg, sIdx) in buildParagraphSegments(para)" :key="sIdx">
                      <mark
                        v-if="seg.color"
                        :class="`hl hl--${seg.color}`"
                        :title="seg.note || '已高亮'"
                        >{{ seg.text }}</mark
                      >
                      <template v-else>{{ seg.text }}</template>
                    </template>
                  </p>
                  <div
                    v-if="annotationsForParagraph(para.key).length"
                    class="para-inline-notes"
                    data-selection-ignore
                  >
                    <div
                      v-for="ann in annotationsForParagraph(para.key)"
                      :key="ann.id"
                      class="para-note-chip"
                      :class="`para-note-chip--${ann.highlightColor}`"
                    >
                      <Bookmark :size="11" aria-hidden="true" />
                      <span class="para-note-chip__text">{{ ann.noteMd || '高亮' }}</span>
                      <button
                        type="button"
                        class="ann-del"
                        aria-label="删除批注"
                        @click="removeAnnotation(ann)"
                      >
                        <Trash2 :size="11" />
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            </article>
          </div>

          <!-- 底部固定划词高亮条（绝不顶动上方原文位置，避免与划词翻译浮窗冲突） -->
          <div v-if="pendingSelection" class="highlight-bar" data-selection-ignore>
            <div class="highlight-bar__quote">
              <Highlighter :size="14" />
              <span
                >已选中（{{ pendingSelection.paragraphKey }}）：“{{
                  pendingSelection.text.slice(0, 48)
                }}{{ pendingSelection.text.length > 48 ? '…' : '' }}”</span
              >
            </div>
            <div class="highlight-bar__controls">
              <button
                v-for="color in ['yellow', 'green', 'blue'] as const"
                :key="color"
                type="button"
                class="color-dot"
                :class="[`color-dot--${color}`, { 'is-active': highlightColor === color }]"
                :aria-label="`选择${color}高亮`"
                @click="highlightColor = color"
              />
              <input
                v-model="noteDraft"
                type="text"
                class="highlight-note-input"
                placeholder="可选：写一句批注…"
                @keydown.enter.prevent="confirmHighlight"
              />
              <button
                type="button"
                class="reading-submit-btn reading-submit-btn--sm"
                :disabled="savingNote"
                @click="confirmHighlight"
              >
                保存高亮
              </button>
              <button
                v-if="pendingIsSentence()"
                type="button"
                class="reading-tool-btn reading-tool-btn--sm"
                :disabled="splittingSelection"
                @click="sendPendingToSyntax"
              >
                <GitFork :size="12" aria-hidden="true" />
                {{ splittingSelection ? '导入中…' : '拆句子' }}
              </button>
              <button
                type="button"
                class="reading-tool-btn reading-tool-btn--sm"
                @click="pendingSelection = null"
              >
                取消
              </button>
            </div>
          </div>
        </section>

        <!-- 可拖拽分隔条：鼠标 / 触屏 pointer 事件，30%–70% 限制 -->
        <div
          class="split-divider"
          role="separator"
          aria-orientation="vertical"
          aria-label="拖动调整原文与试题分栏宽度（也可用左右方向键微调）"
          aria-valuemin="30"
          aria-valuemax="70"
          :aria-valuenow="Math.round(splitPercent)"
          tabindex="0"
          title="拖动调整左右分栏宽度"
          @pointerdown="onDividerPointerDown"
          @keydown="onDividerKeydown"
        >
          <span class="split-divider__grip" aria-hidden="true"></span>
        </div>

        <!-- 右栏：客观题作答与解析 -->
        <section class="questions-pane scroll-soft" aria-label="试题区域">
          <div
            v-for="(q, idx) in detail.questions"
            :id="`reading-q-${q.id}`"
            :key="q.id"
            class="q-block"
          >
            <div v-if="shouldShowInstruction(idx)" class="q-instruction">
              {{ q.instructionMd }}
            </div>

            <div
              class="q-card"
              :class="{
                'is-correct': gradeByQuestion[q.id]?.isCorrect === true,
                'is-wrong': gradeByQuestion[q.id]?.isCorrect === false,
              }"
            >
              <div class="q-card__head">
                <span class="q-num tabular-nums">Q{{ questionDisplayNumber(q) }}</span>
                <p class="q-prompt">{{ q.promptMd }}</p>
                <button
                  type="button"
                  class="q-star-btn"
                  :class="{ 'is-starred': isStarred(q.id) }"
                  :aria-pressed="isStarred(q.id)"
                  :aria-label="
                    isStarred(q.id)
                      ? `取消标星第 ${questionDisplayNumber(q)} 题`
                      : `标星第 ${questionDisplayNumber(q)} 题`
                  "
                  :title="isStarred(q.id) ? '取消标星' : '标星，稍后回看（独立于作答，不影响得分）'"
                  @click.stop="toggleStar(q.id)"
                >
                  <Star
                    :size="13"
                    :stroke-width="1.8"
                    :fill="isStarred(q.id) ? 'currentColor' : 'none'"
                    aria-hidden="true"
                  />
                  {{ isStarred(q.id) ? '已标星' : '标星' }}
                </button>
              </div>

              <!-- TFNG -->
              <div v-if="q.questionType === 'tfng'" class="choice-row">
                <button
                  v-for="opt in ['TRUE', 'FALSE', 'NOT GIVEN']"
                  :key="opt"
                  type="button"
                  class="choice-pill"
                  :class="{ 'is-selected': isOptionSelected(q.id, opt) }"
                  :disabled="inputsLocked"
                  @click="setSingleAnswer(q.id, opt)"
                >
                  {{ opt }}
                </button>
              </div>

              <!-- YNNG -->
              <div v-else-if="q.questionType === 'ynng'" class="choice-row">
                <button
                  v-for="opt in ['YES', 'NO', 'NOT GIVEN']"
                  :key="opt"
                  type="button"
                  class="choice-pill"
                  :class="{ 'is-selected': isOptionSelected(q.id, opt) }"
                  :disabled="inputsLocked"
                  @click="setSingleAnswer(q.id, opt)"
                >
                  {{ opt }}
                </button>
              </div>

              <!-- Multi-choice -->
              <div v-else-if="q.questionType === 'multi_choice'" class="option-stack">
                <button
                  v-for="opt in q.options"
                  :key="opt"
                  type="button"
                  class="option-card"
                  :class="{ 'is-selected': isOptionSelected(q.id, opt) }"
                  :disabled="inputsLocked"
                  @click="toggleMultiAnswer(q.id, extractOptionCode(opt))"
                >
                  {{ opt }}
                </button>
              </div>

              <!-- Single choice / Matching / Map label with options -->
              <div
                v-else-if="
                  (q.questionType === 'single_choice' ||
                    q.questionType === 'matching' ||
                    q.questionType === 'map_label') &&
                  q.options.length > 0
                "
                :class="q.options.every((o) => o.length <= 4) ? 'choice-row' : 'option-stack'"
              >
                <button
                  v-for="opt in q.options"
                  :key="opt"
                  type="button"
                  :class="[
                    q.options.every((o) => o.length <= 4) ? 'choice-pill' : 'option-card',
                    { 'is-selected': isOptionSelected(q.id, opt) },
                  ]"
                  :disabled="inputsLocked"
                  @click="setSingleAnswer(q.id, extractOptionCode(opt))"
                >
                  {{ opt }}
                </button>
              </div>

              <!-- Fill blank / Short answer -->
              <div v-else class="blank-wrap">
                <input
                  type="text"
                  class="blank-input"
                  :value="fillBlankValue(q.id)"
                  :disabled="inputsLocked"
                  placeholder="在此输入答案（不区分大小写）…"
                  @input="onFillBlankInput(q.id, $event)"
                />
              </div>

              <!-- 交卷后解析区 -->
              <div v-if="gradeByQuestion[q.id]" class="q-feedback">
                <div class="q-feedback__row">
                  <span
                    class="q-verdict"
                    :class="gradeByQuestion[q.id]?.isCorrect ? 'is-ok' : 'is-bad'"
                  >
                    <CheckCircle2 v-if="gradeByQuestion[q.id]?.isCorrect" :size="14" />
                    <XCircle v-else :size="14" />
                    {{ gradeByQuestion[q.id]?.isCorrect ? '回答正确' : '回答有误' }}
                  </span>
                  <span class="q-answer-key">
                    标准答案：<b>{{ gradeByQuestion[q.id]?.expectedDisplay }}</b>
                  </span>
                  <button
                    v-if="q.evidenceParagraph"
                    type="button"
                    class="evidence-btn"
                    @click="jumpToParagraph(q.evidenceParagraph)"
                  >
                    <MapPin :size="12" />
                    定位原文 {{ q.evidenceParagraph }}
                  </button>
                </div>
                <p v-if="q.explanationMd" class="q-explanation">{{ q.explanationMd }}</p>
              </div>
            </div>
          </div>
        </section>
      </div>

      <!-- 底部题号导航条：未做 / 已做 / 标星（标星优先样式，交卷后保留对错颜色） -->
      <footer class="q-nav" aria-label="题号快速定位（未做 / 已做 / 标星）">
        <div v-for="q in detail.questions" :key="q.id" class="q-nav__item">
          <button
            type="button"
            class="q-nav__pill tabular-nums"
            :class="{
              'is-answered': !gradeResult && (answers[q.id] ?? []).some((s) => s.trim().length > 0),
              'is-correct': gradeByQuestion[q.id]?.isCorrect === true,
              'is-wrong': gradeByQuestion[q.id]?.isCorrect === false,
              'is-starred': isStarred(q.id),
            }"
            :aria-label="`第 ${questionDisplayNumber(q)} 题${isStarred(q.id) ? '，已标星' : ''}${
              (answers[q.id] ?? []).some((s) => s.trim().length > 0) ? '，已作答' : '，未作答'
            }`"
            :title="`跳到第 ${questionDisplayNumber(q)} 题`"
            @click="jumpToQuestion(q.id)"
          >
            <span>{{ questionDisplayNumber(q) }}</span>
            <Star
              v-if="isStarred(q.id)"
              :size="9"
              :stroke-width="2"
              fill="currentColor"
              aria-hidden="true"
            />
          </button>
          <button
            type="button"
            class="q-nav__star"
            :class="{ 'is-starred': isStarred(q.id) }"
            :aria-pressed="isStarred(q.id)"
            :aria-label="
              isStarred(q.id)
                ? `取消标星第 ${questionDisplayNumber(q)} 题`
                : `标星第 ${questionDisplayNumber(q)} 题`
            "
            :title="isStarred(q.id) ? '取消标星' : '标星'"
            @click.stop="toggleStar(q.id)"
          >
            <Star
              :size="10"
              :stroke-width="2"
              :fill="isStarred(q.id) ? 'currentColor' : 'none'"
              aria-hidden="true"
            />
          </button>
        </div>
      </footer>
    </template>
  </div>
</template>

<style scoped>
.reading-studio {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  gap: 10px;
}

.reading-bar {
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

.reading-bar__left {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
}

.reading-back-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
  flex: none;
}

.reading-back-btn:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.reading-bar__title {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
}

.reading-unit {
  flex: none;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.reading-bar__title h1 {
  margin: 0;
  font-size: 17px;
  font-weight: 600;
  color: var(--text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.reading-bar__right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.reading-timer {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 10px;
  height: 32px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.reading-timer__total {
  color: var(--text-muted);
  font-weight: 500;
}

.reading-timer.is-warn {
  background: rgba(245, 158, 11, 0.16);
  color: #b45309;
}

.reading-timer.is-danger {
  border: 1px solid rgba(225, 29, 72, 0.35);
  background: rgba(225, 29, 72, 0.16);
  color: #be123c;
}

.reading-tool-btn {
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

.reading-tool-btn--sm {
  height: 28px;
  padding: 0 10px;
  font-size: 11.5px;
}

.reading-submit-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 14px;
  border-radius: 999px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 12px;
  font-weight: 600;
}

.reading-submit-btn--sm {
  height: 28px;
  padding: 0 10px;
  font-size: 11.5px;
}

.reading-submit-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.reading-state {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  color: var(--text-muted);
}

.grade-banner {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 8px;
  padding: 12px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  flex: none;
}

.grade-stat {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.grade-stat span {
  font-size: 11px;
  color: var(--text-muted);
}

.grade-stat strong {
  font-size: 18px;
  color: var(--text-primary);
}

.grade-stat--accent strong {
  color: var(--accent);
}

.paraphrase-bar {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-surface);
}

.paraphrase-form {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  color: var(--text-muted);
}

.paraphrase-input {
  flex: 1 1 140px;
  height: 32px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-sm);
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12.5px;
}

.paraphrase-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.paraphrase-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 11.5px;
}

.paraphrase-chip__del {
  display: grid;
  place-items: center;
  width: 16px;
  height: 16px;
  border-radius: 999px;
  color: var(--text-muted);
}

.paraphrase-chip__del:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.reading-tool-btn.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
}

.reading-split {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 0;
}

@media (min-width: 960px) {
  .paraphrase-bar {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 14px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--ui-radius-md);
    background: var(--bg-surface);
  }

  .paraphrase-form {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
  }

  .paraphrase-input {
    flex: 1 1 140px;
    height: 32px;
    padding: 0 10px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--ui-radius-sm);
    background: var(--bg-canvas);
    color: var(--text-primary);
    font-size: 12.5px;
  }

  .paraphrase-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .paraphrase-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 9px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--ui-radius-pill);
    background: var(--bg-canvas);
    color: var(--text-primary);
    font-size: 11.5px;
  }

  .paraphrase-chip__del {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 999px;
    color: var(--text-muted);
  }

  .paraphrase-chip__del:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }

  .reading-tool-btn.is-active {
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--ui-accent-on-soft);
  }

  .reading-split {
    grid-template-columns: minmax(0, var(--split-left, 54%)) 12px minmax(0, 1fr);
  }
}

.reading-split.is-dragging {
  cursor: col-resize;
  user-select: none;
}

.split-divider {
  display: none;
  position: relative;
  align-items: center;
  justify-content: center;
  cursor: col-resize;
  touch-action: none;
  outline: none;
}

@media (min-width: 960px) {
  .split-divider {
    display: flex;
  }
}

.split-divider__grip {
  width: 4px;
  height: 46px;
  border-radius: 999px;
  background: var(--border-subtle);
  transition:
    background-color 0.18s ease,
    height 0.18s ease;
}

.split-divider:hover .split-divider__grip,
.split-divider:focus-visible .split-divider__grip,
.reading-split.is-dragging .split-divider__grip {
  height: 64px;
  background: var(--accent);
}

.split-divider:focus-visible {
  outline: 2px solid var(--accent-soft);
  outline-offset: 0;
  border-radius: 999px;
}

@media (max-width: 959px) {
  .reading-split > .questions-pane {
    margin-top: 12px;
  }
}

.passage-pane {
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

.passage-scroll {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 16px 18px;
}

.para-body {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.para-inline-notes {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.para-note-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  max-width: 100%;
  padding: 3px 8px;
  border-radius: 8px;
  border: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 11.5px;
  line-height: 1.4;
}

.para-note-chip--yellow {
  border-left: 3px solid #eab308;
}
.para-note-chip--green {
  border-left: 3px solid #22c55e;
}
.para-note-chip--blue {
  border-left: 3px solid #3b82f6;
}
.para-note-chip__text {
  overflow-wrap: anywhere;
}

.questions-pane {
  min-height: 0;
  overflow-y: auto;
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

/* Highlight bar */
.highlight-bar {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 14px;
  border-top: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
}

.highlight-bar__quote {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--text-secondary);
}

.highlight-bar__controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.color-dot {
  width: 18px;
  height: 18px;
  border-radius: 999px;
  border: 2px solid transparent;
}

.color-dot.is-active {
  border-color: var(--text-primary);
}

.color-dot--yellow {
  background: #fde047;
}

.color-dot--green {
  background: #86efac;
}

.color-dot--blue {
  background: #93c5fd;
}

.highlight-note-input {
  flex: 1;
  min-width: 140px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
}

/* Passage paragraphs */
.passage-article {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.passage-para {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 8px 10px;
  border-radius: 12px;
  border: 1px solid transparent;
  transition:
    background-color 0.25s ease,
    border-color 0.25s ease;
}

.passage-para.is-evidence {
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent-soft) 55%, transparent);
}

.para-badge {
  flex: none;
  margin-top: 3px;
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 700;
  user-select: none;
}

.para-text {
  margin: 0;
  color: var(--text-primary);
  font-size: 14.5px;
  line-height: 1.85;
}

.hl {
  border-radius: 3px;
  padding: 0 2px;
  color: inherit;
}

.hl--yellow {
  background: rgba(253, 224, 71, 0.48);
}

.hl--green {
  background: rgba(134, 239, 172, 0.45);
}

.hl--blue {
  background: rgba(147, 197, 253, 0.45);
}

.ann-list {
  margin-top: 20px;
  padding-top: 14px;
  border-top: 1px solid var(--border-subtle);
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ann-list h3 {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 4px;
  font-size: 12px;
  color: var(--text-secondary);
}

.ann-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  border-radius: 10px;
  background: var(--bg-subtle);
  font-size: 12px;
}

.ann-para {
  font-weight: 700;
  color: var(--accent);
}

.ann-text {
  flex: 1;
  color: var(--text-secondary);
}

.ann-del {
  color: var(--text-muted);
  padding: 3px;
}

.ann-del:hover {
  color: #e11d48;
}

/* Questions pane */
.questions-pane {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.q-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.q-instruction {
  padding: 10px 12px;
  border-left: 3px solid var(--accent);
  border-radius: 8px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.q-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 13px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-canvas);
}

.q-card.is-correct {
  border-color: color-mix(in srgb, #10b981 45%, var(--border-subtle));
}

.q-card.is-wrong {
  border-color: color-mix(in srgb, #e11d48 45%, var(--border-subtle));
}

.q-card__head {
  display: flex;
  align-items: flex-start;
  gap: 8px;
}

.q-num {
  flex: none;
  padding: 2px 7px;
  border-radius: 7px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.q-prompt {
  flex: 1 1 auto;
  min-width: 0;
  margin: 0;
  color: var(--text-primary);
  font-size: 13.5px;
  line-height: 1.6;
}

.q-star-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 26px;
  margin-left: auto;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease;
}

.q-star-btn:hover {
  border-color: #f59e0b;
  color: #b45309;
}

.q-star-btn.is-starred {
  border-color: #f59e0b;
  background: rgba(245, 158, 11, 0.18);
  color: #b45309;
}

.choice-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.choice-pill {
  min-width: 42px;
  height: 32px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
}

.choice-pill.is-selected {
  border-color: transparent;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.option-stack {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.option-card {
  padding: 9px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12.5px;
  line-height: 1.5;
  text-align: left;
}

.option-card.is-selected {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.blank-input {
  width: 100%;
  height: 36px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13.5px;
}

.blank-input:focus {
  outline: none;
  border-color: var(--accent);
}

.q-feedback {
  padding-top: 8px;
  border-top: 1px dashed var(--border-subtle);
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.q-feedback__row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  font-size: 12px;
}

.q-verdict {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-weight: 700;
}

.q-verdict.is-ok {
  color: #059669;
}

.q-verdict.is-bad {
  color: #e11d48;
}

.q-answer-key {
  color: var(--text-secondary);
}

.evidence-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin-left: auto;
  padding: 2px 9px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 600;
}

.q-explanation {
  margin: 0;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.65;
}

/* Bottom navigator */
.q-nav {
  flex: none;
  display: flex;
  flex-wrap: wrap;
  gap: 10px 8px;
  padding: 10px 12px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.q-nav__item {
  position: relative;
  display: inline-flex;
}

.q-nav__pill {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  min-width: 30px;
  height: 28px;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 700;
}

.q-nav__pill.is-answered {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.q-nav__pill.is-correct {
  border-color: transparent;
  background: #10b981;
  color: #ffffff;
}

.q-nav__pill.is-wrong {
  border-color: transparent;
  background: #e11d48;
  color: #ffffff;
}

/* 标星优先：声明在已答 / 对 / 错之后，命中时覆盖其配色 */
.q-nav__pill.is-starred {
  border-color: #f59e0b;
  background: rgba(245, 158, 11, 0.22);
  color: #b45309;
}

.q-nav__star {
  position: absolute;
  top: -7px;
  right: -7px;
  display: grid;
  place-items: center;
  width: 17px;
  height: 17px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.q-nav__star:hover {
  border-color: #f59e0b;
  color: #b45309;
  transform: scale(1.1);
}

.q-nav__star.is-starred {
  border-color: #f59e0b;
  background: #f59e0b;
  color: #ffffff;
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
