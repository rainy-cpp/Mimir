<script setup lang="ts">
/**
 * 自由短文（Task 2）：标题 + 正文 → 上传 txt/md/docx → 本地预检 → AI 四维精批。
 * 报告：总分 / 四维卡 / 逐句修改（复用 DiffViewer，evaluateDictation 纯函数）/
 * 高频弱点加入 FSRS / 润色范文 / 可执行建议。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  AlertCircle,
  ArrowLeftRight,
  ArrowRight,
  ChevronDown,
  ChevronUp,
  Feather,
  FileText,
  FileUp,
  Info,
  Lightbulb,
  LoaderCircle,
  RefreshCw,
  ScanLine,
  Sparkles,
  X,
} from 'lucide-vue-next'
import DiffViewer from '@/components/DiffViewer.vue'
import GecFeedback from './GecFeedback.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import { addWritingMistake, gradeEssayWithAi } from '@/api/ai_coach'
import { pickEssayFile } from '@/api/dialog'
import { evaluateDictation } from '@/api/listening'
import { listParaphrasePairs, type ParaphrasePair } from '@/api/paraphrase'
import { checkLocalGec, parseEssayFile } from '@/api/writing'
import { analyzeEssayMetrics } from '../writingDiagnostics'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import { matchesShortcut } from '@/composables/useShortcuts'
import { errorMessage } from '@/utils/errors'
import { pad2 } from '@/utils/format'
import {
  REVISION_ERROR_LABELS,
  type DimensionScore,
  type EssayAiFeedback,
  type LocalGecResult,
} from '@/types/writing'
import type { DiffResult } from '@/types/core'
import {
  applyGecSuggestion,
  countWords,
  fileBaseName,
  formatBand,
  isAiNotConfigured,
  titleFromFileName,
  truncateForFsrs,
  type WritingMistakeErrorType,
} from '../utils'

const props = withDefaults(
  defineProps<{
    presetTitle?: string
    minWordsHint?: number
  }>(),
  {
    presetTitle: '',
    minWordsHint: 250,
  },
)

const app = useAppStore()
const booksStore = useBooksStore()

const title = ref(props.presetTitle || booksStore.pendingWritingTask?.title || '')
const content = ref('')

watch(
  () => props.presetTitle,
  (next) => {
    if (next) title.value = next
  },
)

watch(
  () => booksStore.pendingWritingTask,
  (task) => {
    if (task && !props.presetTitle) {
      title.value = `${task.unitLabel} - ${task.title}`
    }
  },
  { immediate: true },
)
const sourceFileName = ref('')
const contentRef = ref<HTMLTextAreaElement | null>(null)

const fileLoading = ref(false)
const fileError = ref('')
const editorError = ref('')

const gec = ref<LocalGecResult | null>(null)
const gecCheckedText = ref('')
const gecLoading = ref(false)
const gecError = ref('')

const aiLoading = ref(false)
const aiError = ref('')
const aiConfigError = ref(false)
const report = ref<EssayAiFeedback | null>(null)
const reportSnapshot = ref<{ title: string; content: string; source: string } | null>(null)

const revisionDiffs = ref<Array<DiffResult | null>>([])
const revisionDiffErrors = ref<Record<number, string>>({})
const openRevisions = ref<Record<number, boolean>>({})
let diffSequence = 0

const addedWords = ref<string[]>([])
const addingKey = ref<string | null>(null)

const wordCount = computed(() => countWords(content.value))
const charCount = computed(() => content.value.length)
const diagnostics = computed(() => analyzeEssayMetrics(content.value))
const savedParaphrases = ref<ParaphrasePair[]>([])
const matchedParaphrases = computed(() => {
  const lower = content.value.toLowerCase()
  if (!lower.trim() || savedParaphrases.value.length === 0) return []
  return savedParaphrases.value
    .filter((p) => {
      const src = p.sourceExpr.trim().toLowerCase()
      return src.length >= 3 && lower.includes(src)
    })
    .slice(0, 6)
})

function insertUpgradeText(text: string): void {
  const el = contentRef.value
  if (!el) {
    content.value = content.value ? `${content.value} ${text}` : text
    return
  }
  const start = el.selectionStart ?? content.value.length
  const end = el.selectionEnd ?? content.value.length
  const before = content.value.slice(0, start)
  const after = content.value.slice(end)
  const needsSpace = before.length > 0 && !/\s$/.test(before)
  content.value = `${before}${needsSpace ? ' ' : ''}${text}${after}`
  void nextTick(() => {
    const pos = start + (needsSpace ? 1 : 0) + text.length
    el.focus()
    el.setSelectionRange(pos, pos)
  })
}

onMounted(() => {
  void listParaphrasePairs(null, null, 120)
    .then((rows) => {
      savedParaphrases.value = rows
    })
    .catch(() => {
      /* ignore */
    })
})
const gecStale = computed(() => gec.value !== null && gecCheckedText.value !== content.value)
const reportStale = computed(() => {
  const snapshot = reportSnapshot.value
  if (!report.value || !snapshot) return false
  return (
    snapshot.content !== content.value ||
    snapshot.title !== title.value ||
    snapshot.source !== sourceFileName.value
  )
})

interface DimensionView {
  key: string
  label: string
  score: DimensionScore
}

const dimensions = computed<DimensionView[]>(() => {
  const current = report.value
  if (!current) return []
  return [
    { key: 'tr_ta', label: '任务回应 TR/TA', score: current.scores.tr_ta },
    { key: 'cc', label: '连贯与衔接 CC', score: current.scores.cc },
    { key: 'lr', label: '词汇资源 LR', score: current.scores.lr },
    { key: 'gra', label: '语法多样性与准确性 GRA', score: current.scores.gra },
  ]
})

interface RevisionView {
  index: number
  original: string
  revised: string
  typeLabel: string
  explanation: string
  diff: DiffResult | null
  error: string
  open: boolean
}

const revisionView = computed<RevisionView[]>(() => {
  const revisions = report.value?.sentence_revisions ?? []
  return revisions.map((revision, index) => ({
    index,
    original: revision.original,
    revised: revision.revised,
    typeLabel: REVISION_ERROR_LABELS[revision.error_type] ?? revision.error_type,
    explanation: revision.explanation,
    diff: revisionDiffs.value[index] ?? null,
    error: revisionDiffErrors.value[index] ?? '',
    open: openRevisions.value[index] === true,
  }))
})

const weaknessWords = computed(() => report.value?.recurring_weaknesses?.words ?? [])
const weaknessPatterns = computed(() => report.value?.recurring_weaknesses?.patterns ?? [])
const weaknessCount = computed(() => weaknessWords.value.length + weaknessPatterns.value.length)

function goAiSettings(): void {
  ;(app.navigate as unknown as (route: string) => void)('ai-settings')
}

function isAdded(word: string): boolean {
  const key = (word ?? '').trim().toLowerCase()
  return Boolean(key) && addedWords.value.includes(key)
}

function isAdding(word: string): boolean {
  return addingKey.value === (word ?? '').trim().toLowerCase()
}

function onTitleInput(): void {
  if (editorError.value) editorError.value = ''
  if (aiError.value) {
    aiError.value = ''
    aiConfigError.value = false
  }
}

function onContentInput(): void {
  if (editorError.value) editorError.value = ''
  if (gecError.value) gecError.value = ''
  if (aiError.value) {
    aiError.value = ''
    aiConfigError.value = false
  }
}

function onContentKeydown(event: KeyboardEvent): void {
  if (matchesShortcut(event, 'submit_answer')) {
    event.preventDefault()
    void handleGrade()
  }
}

function removeSource(): void {
  if (aiLoading.value) return
  sourceFileName.value = ''
  if (aiError.value) {
    aiError.value = ''
    aiConfigError.value = false
  }
}

async function handleUpload(): Promise<void> {
  if (fileLoading.value || aiLoading.value) return
  fileError.value = ''
  let path: string | null = null
  try {
    path = await pickEssayFile()
  } catch (error) {
    fileError.value = `打开文件选择器失败：${errorMessage(error)}`
    app.toast('error', fileError.value)
    return
  }
  if (!path) return
  fileLoading.value = true
  try {
    const text = await parseEssayFile(path)
    const parsed = (text ?? '').replace(/^\uFEFF/, '')
    if (!parsed.trim()) {
      fileError.value = '文件里没有读到文本内容，请检查文件后重试。'
      app.toast('error', fileError.value)
      return
    }
    content.value = parsed
    sourceFileName.value = fileBaseName(path)
    if (!title.value.trim()) title.value = titleFromFileName(path)
    editorError.value = ''
    fileError.value = ''
    if (aiError.value) {
      aiError.value = ''
      aiConfigError.value = false
    }
    app.toast('success', '短文已读取，可以继续编辑或直接批改')
  } catch (error) {
    fileError.value = errorMessage(
      error,
      '读取短文文件失败，请检查文件格式（支持 .txt / .md / .docx）',
    )
    app.toast('error', `上传短文失败：${fileError.value}`)
  } finally {
    fileLoading.value = false
  }
}

async function runLocalCheck(text: string): Promise<void> {
  gecLoading.value = true
  gecError.value = ''
  try {
    const result = await checkLocalGec(text)
    gec.value = result
    gecCheckedText.value = text
  } catch (error) {
    gecError.value = errorMessage(error, '本地预检暂时不可用，请稍后重试')
    app.toast('error', `本地预检失败：${gecError.value}`)
  } finally {
    gecLoading.value = false
  }
}

async function handleLocalPrecheck(): Promise<void> {
  if (gecLoading.value || fileLoading.value) return
  if (!content.value.trim()) {
    editorError.value = '先写下或上传一篇短文，再开始本地预检。'
    await nextTick()
    contentRef.value?.focus()
    return
  }
  editorError.value = ''
  await runLocalCheck(content.value)
}

async function applyIssue(index: number, suggestion: string): Promise<void> {
  if (!gec.value || gecStale.value) return
  const issue = gec.value.issues[index]
  if (!issue) return
  const next = applyGecSuggestion(content.value, issue, suggestion)
  if (next === content.value) return
  content.value = next
  editorError.value = ''
  await runLocalCheck(next)
}

async function addWord(
  rawWord: string,
  errorType: WritingMistakeErrorType = 'writing_weakness',
): Promise<void> {
  const word = truncateForFsrs(rawWord, 100)
  const key = (rawWord ?? '').trim().toLowerCase()
  if (!word || !key || isAdded(rawWord) || addingKey.value === key) return
  addingKey.value = key
  try {
    await addWritingMistake(word, errorType)
    if (!addedWords.value.includes(key)) addedWords.value = [...addedWords.value, key]
    app.toast('success', '已加入复习队列')
  } catch (error) {
    app.toast('error', `加入复习失败：${errorMessage(error)}`)
  } finally {
    if (addingKey.value === key) addingKey.value = null
  }
}

function handleGecAddWord(word: string, errorType: WritingMistakeErrorType): void {
  void addWord(word, errorType)
}

function handleWeakness(word: string): void {
  void addWord(word, 'writing_weakness')
}

async function loadRevisionDiffs(feedback: EssayAiFeedback): Promise<void> {
  const sequence = ++diffSequence
  const revisions = feedback.sentence_revisions ?? []
  await Promise.all(
    revisions.map(async (revision, index) => {
      try {
        const diff = await evaluateDictation(revision.original, revision.revised)
        if (sequence !== diffSequence) return
        const next = [...revisionDiffs.value]
        next[index] = diff
        revisionDiffs.value = next
      } catch (error) {
        if (sequence !== diffSequence) return
        revisionDiffErrors.value = {
          ...revisionDiffErrors.value,
          [index]: errorMessage(error, '逐词对比暂不可用'),
        }
      }
    }),
  )
}

function toggleRevision(index: number): void {
  openRevisions.value = { ...openRevisions.value, [index]: !openRevisions.value[index] }
}

function applyReport(
  feedback: EssayAiFeedback,
  snapshot: { title: string; content: string; source: string },
): void {
  report.value = feedback
  reportSnapshot.value = snapshot
  revisionDiffs.value = []
  revisionDiffErrors.value = {}
  const initialOpen: Record<number, boolean> = {}
  ;(feedback.sentence_revisions ?? []).forEach((_, index) => {
    if (index < 2) initialOpen[index] = true
  })
  openRevisions.value = initialOpen
  void loadRevisionDiffs(feedback)
}

async function handleGrade(): Promise<void> {
  if (aiLoading.value || fileLoading.value) return
  if (!content.value.trim()) {
    editorError.value = '先写下或上传一篇短文，再让 AI 进行四维精批。'
    await nextTick()
    contentRef.value?.focus()
    return
  }
  editorError.value = ''
  aiError.value = ''
  aiConfigError.value = false
  aiLoading.value = true
  const submittedTitle = title.value
  const submittedContent = content.value
  const submittedSource = sourceFileName.value
  try {
    const feedback = await gradeEssayWithAi(
      submittedTitle.trim() || '未命名短文',
      submittedContent,
      submittedSource || null,
    )
    applyReport(feedback, {
      title: submittedTitle,
      content: submittedContent,
      source: submittedSource,
    })
  } catch (error) {
    aiError.value = errorMessage(error, 'AI 批改暂时不可用，请稍后重试')
    aiConfigError.value = isAiNotConfigured(error)
    app.toast('error', `AI 四维精批失败：${aiError.value}`)
  } finally {
    aiLoading.value = false
  }
}

function handleClear(): void {
  if (aiLoading.value || gecLoading.value || fileLoading.value) return
  diffSequence += 1
  title.value = ''
  content.value = ''
  sourceFileName.value = ''
  fileError.value = ''
  editorError.value = ''
  gec.value = null
  gecCheckedText.value = ''
  gecError.value = ''
  aiError.value = ''
  aiConfigError.value = false
  report.value = null
  reportSnapshot.value = null
  revisionDiffs.value = []
  revisionDiffErrors.value = {}
  openRevisions.value = {}
}

onBeforeUnmount(() => {
  diffSequence += 1
})
</script>

<template>
  <div class="essay">
    <div class="essay-intro">
      <div class="min-w-0">
        <p class="eyebrow">作文</p>
        <h2 class="essay-intro__title font-editorial">Task 2 · 四维精批</h2>
        <p class="essay-intro__desc text-pretty">
          写下或上传一篇 Task 2 短文：先做离线预检，再让 AI
          从四个维度逐句精批，并给出可执行的修改路线。
        </p>
      </div>
      <span class="essay-intro__pill">
        <Sparkles :size="13" :stroke-width="1.9" aria-hidden="true" />
        上传 · 预检 · 四维精批
      </span>
    </div>

    <div class="essay-layout">
      <!-- ============================== 左：编辑区 ============================== -->
      <div class="essay-editor-col">
        <section class="paper-card essay-card" aria-labelledby="essay-editor-title">
          <header class="essay-card__head">
            <span
              class="essay-count tabular-nums"
              :class="{ 'is-short': wordCount > 0 && wordCount < minWordsHint }"
            >
              {{ wordCount }} 词 · {{ charCount }} 字符
            </span>
          </header>

          <div class="essay-field">
            <label for="essay-title-input" class="sr-only">短文标题</label>
            <input
              id="essay-title-input"
              v-model="title"
              type="text"
              class="field-input essay-title-input"
              aria-label="短文标题"
              placeholder="标题…"
              autocomplete="off"
              @input="onTitleInput"
            />
          </div>

          <div class="essay-tools">
            <button
              type="button"
              class="btn btn-secondary btn-sm essay-upload-btn"
              :disabled="fileLoading || aiLoading"
              @click="handleUpload"
            >
              <LoaderCircle v-if="fileLoading" :size="14" class="animate-spin" aria-hidden="true" />
              <FileUp v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
              {{ fileLoading ? '解析中…' : '导入文件' }}
            </button>
            <div v-if="sourceFileName" class="essay-file-chip">
              <FileText :size="13" :stroke-width="1.9" aria-hidden="true" />
              <span class="essay-file-chip__name" :title="sourceFileName">{{
                sourceFileName
              }}</span>
              <button
                type="button"
                class="essay-file-chip__remove"
                aria-label="移除原文件名"
                title="移除原文件名（正文保留）"
                :disabled="fileLoading"
                @click="removeSource"
              >
                <X :size="12" :stroke-width="2.2" aria-hidden="true" />
              </button>
            </div>
          </div>
          <p v-if="fileError" class="essay-inline-error" role="alert">
            <AlertCircle :size="14" :stroke-width="2" aria-hidden="true" />
            <span>{{ fileError }}</span>
          </p>

          <div class="essay-textarea-wrap">
            <label for="essay-content-input" class="sr-only">短文正文</label>
            <textarea
              id="essay-content-input"
              ref="contentRef"
              v-model="content"
              class="essay-textarea"
              :class="{ 'is-invalid': Boolean(editorError) }"
              aria-label="短文正文"
              placeholder="在此输入英文正文…"
              rows="13"
              spellcheck="false"
              :aria-invalid="editorError ? 'true' : undefined"
              :aria-describedby="editorError ? 'essay-editor-error' : undefined"
              @input="onContentInput"
              @keydown="onContentKeydown"
            ></textarea>
          </div>
          <p v-if="editorError" id="essay-editor-error" class="essay-inline-error" role="alert">
            <AlertCircle :size="14" :stroke-width="2" aria-hidden="true" />
            <span>{{ editorError }}</span>
          </p>

          <!-- 离线词汇与句式统计条 -->
          <div v-if="diagnostics.wordCount >= 10" class="essay-metrics-bar">
            <div class="essay-metrics-row tabular-nums">
              <span>词汇多样性 {{ diagnostics.lexicalDiversityPct }}%</span>
              <span>均句长 {{ diagnostics.avgSentenceLen }} 词</span>
              <span
                >短/中/长 {{ diagnostics.shortSentences }}/{{ diagnostics.mediumSentences }}/{{
                  diagnostics.longSentences
                }}</span
              >
            </div>
            <div v-if="diagnostics.repeatedWords.length > 0" class="essay-metrics-chips">
              <span class="essay-metrics-label">高频重复</span>
              <span
                v-for="item in diagnostics.repeatedWords"
                :key="item.word"
                class="essay-repeat-chip"
              >
                <strong>{{ item.word }}</strong> ×{{ item.count }}
                <template v-if="item.suggestions.length > 0">
                  →
                  <button
                    v-for="sug in item.suggestions"
                    :key="sug"
                    type="button"
                    class="essay-sug-btn"
                    @click="insertUpgradeText(sug)"
                  >
                    {{ sug }}
                  </button>
                </template>
              </span>
            </div>
            <div v-if="matchedParaphrases.length > 0" class="essay-metrics-chips">
              <span class="essay-metrics-label">
                <ArrowLeftRight :size="11" aria-hidden="true" />
                同义替换
              </span>
              <button
                v-for="pair in matchedParaphrases"
                :key="pair.id"
                type="button"
                class="essay-para-chip"
                :title="`点击插入 ${pair.targetExpr}`"
                @click="insertUpgradeText(pair.targetExpr)"
              >
                {{ pair.sourceExpr }} ⇄ <strong>{{ pair.targetExpr }}</strong>
              </button>
            </div>
          </div>

          <div class="essay-actions">
            <button
              type="button"
              class="btn btn-secondary btn-sm essay-precheck-btn"
              :disabled="gecLoading || fileLoading"
              @click="handleLocalPrecheck"
            >
              <LoaderCircle v-if="gecLoading" :size="14" class="animate-spin" aria-hidden="true" />
              <ScanLine v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
              {{ gecLoading ? '预检中…' : '本地预检' }}
            </button>
            <button
              type="button"
              class="essay-clear-btn"
              :disabled="aiLoading || gecLoading || fileLoading"
              @click="handleClear"
            >
              清空
            </button>
            <button
              type="button"
              class="btn btn-primary essay-grade-btn"
              title="AI 四维精批（Ctrl+Enter）"
              :disabled="aiLoading || fileLoading || gecLoading"
              @click="handleGrade"
            >
              <LoaderCircle v-if="aiLoading" :size="15" class="animate-spin" aria-hidden="true" />
              <Sparkles v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
              {{ aiLoading ? 'AI 批改中…' : 'AI 四维精批' }}
            </button>
          </div>
        </section>

        <p v-if="gecError" class="essay-alert" role="alert">
          <AlertCircle :size="15" :stroke-width="2" aria-hidden="true" />
          <span class="min-w-0 flex-1">本地预检没有完成：{{ gecError }}</span>
          <button type="button" @click="handleLocalPrecheck">重试</button>
        </p>

        <GecFeedback
          v-if="gec || gecLoading"
          :text="gecCheckedText || content"
          :issues="gec?.issues ?? []"
          :added-words="addedWords"
          :loading="gecLoading"
          :stale="gecStale"
          @apply="applyIssue"
          @add-word="handleGecAddWord"
        />
      </div>

      <!-- ============================== 右：结果区 ============================== -->
      <div class="essay-report-col">
        <!-- loading -->
        <section
          v-if="aiLoading"
          class="paper-card report-loading"
          aria-busy="true"
          aria-label="AI 正在批改短文"
        >
          <div class="report-loading__head">
            <span class="report-loading__icon" aria-hidden="true">
              <LoaderCircle :size="20" class="animate-spin" />
            </span>
            <div>
              <p class="eyebrow">批改中</p>
              <h3 class="report-loading__title font-editorial">AI 正在逐句审阅你的短文…</h3>
              <p class="report-loading__hint">
                AI
                批改中：按任务回应、连贯、词汇、语法四个维度精批，并生成逐句修改、润色范文与可执行建议。
              </p>
            </div>
          </div>
          <div class="report-loading__overall">
            <SkeletonBlock width="76px" height="46px" radius="12px" />
            <div class="report-loading__overall-lines">
              <SkeletonBlock width="104px" height="14px" />
              <SkeletonBlock width="160px" height="10px" />
            </div>
          </div>
          <div class="report-loading__dims">
            <SkeletonBlock v-for="n in 4" :key="n" height="94px" radius="16px" />
          </div>
          <SkeletonBlock height="112px" radius="16px" />
          <SkeletonBlock height="92px" radius="16px" />
          <span class="sr-only">AI 批改中，请稍候…</span>
        </section>

        <template v-else>
          <!-- 无报告时的错误 -->
          <section v-if="aiError && !report" class="paper-card report-error" role="alert">
            <span class="report-error__icon" aria-hidden="true">
              <AlertCircle :size="24" :stroke-width="1.9" />
            </span>
            <p class="eyebrow">批改失败</p>
            <h3 class="report-error__title font-editorial">这次精批没有完成</h3>
            <p class="report-error__text">{{ aiError }}</p>
            <p class="report-error__hint">
              你的短文仍完整保留在左侧，可以直接修改后重试；本地预检仍然可用。
            </p>
            <div class="report-error__actions">
              <button
                v-if="aiConfigError"
                type="button"
                class="btn btn-primary"
                @click="goAiSettings"
              >
                去配置 Copilot
              </button>
              <button type="button" class="btn btn-secondary" @click="handleGrade">
                <RefreshCw :size="15" :stroke-width="2" aria-hidden="true" />
                重新批改
              </button>
            </div>
          </section>

          <!-- 初始空态 -->
          <section v-else-if="!report" class="paper-card report-empty">
            <div class="report-empty__art" aria-hidden="true">
              <span class="report-empty__ring"></span>
              <span class="report-empty__badge"><Feather :size="28" :stroke-width="1.5" /></span>
            </div>
            <p class="eyebrow">等待提交</p>
            <h3 class="report-empty__title font-editorial">等待你的第一篇短文</h3>
            <p class="report-empty__text text-pretty">
              写下或上传文章，点击「AI
              四维精批」。这里会出现雅思预估分、四维评语、逐句修改、润色范文与下一步建议。
            </p>
            <div class="report-empty__dims" aria-hidden="true">
              <span><b>TR/TA</b>任务回应</span>
              <span><b>CC</b>连贯与衔接</span>
              <span><b>LR</b>词汇资源</span>
              <span><b>GRA</b>语法多样性</span>
            </div>
            <p class="report-empty__steps">
              <span><ArrowRight :size="11" aria-hidden="true" /> 左侧写/传短文</span>
              <span><ArrowRight :size="11" aria-hidden="true" /> 本地预检</span>
              <span><ArrowRight :size="11" aria-hidden="true" /> AI 四维精批</span>
            </p>
          </section>

          <template v-else>
            <!-- 有报告时的错误提示（保留上一份报告） -->
            <div v-if="aiError" class="essay-ai-banner" role="alert">
              <AlertCircle :size="16" :stroke-width="2" aria-hidden="true" />
              <div class="min-w-0 flex-1">
                <p class="essay-ai-banner__title">这次重新批改没有完成，下面仍是上一版报告</p>
                <p class="essay-ai-banner__text">{{ aiError }}</p>
                <div class="essay-ai-banner__actions">
                  <button
                    v-if="aiConfigError"
                    type="button"
                    class="btn btn-primary btn-sm"
                    @click="goAiSettings"
                  >
                    去配置 Copilot
                  </button>
                  <button type="button" class="btn btn-secondary btn-sm" @click="handleGrade">
                    重新批改
                  </button>
                </div>
              </div>
            </div>

            <section class="essay-report" aria-label="AI 四维精批报告" aria-live="polite">
              <!-- 报告头：标题 + 雅思预估分 -->
              <header class="report-head">
                <div class="report-head__top">
                  <div class="min-w-0">
                    <p class="eyebrow report-head__eyebrow">批改结果</p>
                    <h3 class="report-head__title font-editorial">AI 四维精批</h3>
                    <p class="report-head__sub">Task 2</p>
                  </div>
                  <div
                    class="report-overall"
                    :aria-label="`雅思预估分：${formatBand(report.overall_band)} / 9`"
                  >
                    <span class="report-overall__label">雅思预估分</span>
                    <span class="report-overall__score">
                      <b class="font-display tabular-nums">{{ formatBand(report.overall_band) }}</b>
                      <small>/ 9</small>
                    </span>
                  </div>
                </div>
                <p v-if="reportStale" class="report-stale" role="status">
                  <Info :size="13" :stroke-width="2" aria-hidden="true" />
                  内容已修改，下面仍是上一版的批改报告；请重新点击「AI 四维精批」。
                </p>
              </header>

              <!-- 四维卡 -->
              <section class="report-dims" aria-label="四维评分">
                <article
                  v-for="dim in dimensions"
                  :key="dim.key"
                  class="paper-card dimension-card"
                  :aria-label="`${dim.label}：${formatBand(dim.score.band)} 分`"
                >
                  <div class="dimension-card__head">
                    <span class="dimension-card__label">{{ dim.label }}</span>
                    <span class="dimension-card__band font-display tabular-nums">
                      {{ formatBand(dim.score.band) }}
                    </span>
                  </div>
                  <p class="dimension-card__comment text-pretty">{{ dim.score.comment }}</p>
                </article>
              </section>

              <!-- 逐句修改 + DiffViewer -->
              <section
                class="paper-card report-section revisions-section"
                aria-labelledby="report-revisions-title"
              >
                <header class="report-section__head">
                  <div class="min-w-0">
                    <p class="eyebrow">逐句修改</p>
                    <h4 id="report-revisions-title" class="report-section__title font-editorial">
                      逐句修改
                    </h4>
                  </div>
                  <span class="report-section__count">{{ revisionView.length }} 句</span>
                </header>
                <p v-if="revisionView.length === 0" class="report-muted">
                  这次没有需要逐句修改的句子，整体表达已经比较清楚。
                </p>
                <ol v-else class="revision-list">
                  <li v-for="item in revisionView" :key="item.index" class="revision-card">
                    <header class="revision-card__head">
                      <div class="revision-card__meta">
                        <span class="revision-card__num font-display tabular-nums">{{
                          pad2(item.index + 1)
                        }}</span>
                        <span class="revision-card__type">{{ item.typeLabel }}</span>
                      </div>
                      <button
                        type="button"
                        class="revision-toggle"
                        :aria-expanded="item.open"
                        :aria-controls="`revision-diff-${item.index}`"
                        @click="toggleRevision(item.index)"
                      >
                        {{ item.open ? '收起逐词对比' : '展开逐词对比' }}
                        <ChevronUp
                          v-if="item.open"
                          :size="13"
                          :stroke-width="2"
                          aria-hidden="true"
                        />
                        <ChevronDown v-else :size="13" :stroke-width="2" aria-hidden="true" />
                      </button>
                    </header>
                    <div class="revision-pair">
                      <div class="revision-original">
                        <span class="revision-tag">原句</span>
                        <p>{{ item.original }}</p>
                      </div>
                      <div class="revision-revised">
                        <span class="revision-tag revision-tag--new">修改</span>
                        <p>{{ item.revised }}</p>
                      </div>
                    </div>
                    <p class="revision-explain">
                      <Lightbulb :size="13" :stroke-width="1.9" aria-hidden="true" />
                      <span>{{ item.explanation }}</span>
                    </p>
                    <div :id="`revision-diff-${item.index}`" class="revision-diff">
                      <template v-if="item.open">
                        <p v-if="item.error" class="revision-diff-note" role="status">
                          逐词对比暂不可用，已保留上方原句与修改（{{ item.error }}）。
                        </p>
                        <p v-else-if="!item.diff" class="revision-diff-loading" role="status">
                          <LoaderCircle :size="13" class="animate-spin" aria-hidden="true" />
                          正在生成逐词对比…
                        </p>
                        <DiffViewer v-else :result="item.diff" />
                      </template>
                    </div>
                  </li>
                </ol>
              </section>

              <!-- 高频弱点 -->
              <section
                class="paper-card report-section weaknesses-section"
                aria-labelledby="report-weaknesses-title"
              >
                <header class="report-section__head">
                  <div class="min-w-0">
                    <p class="eyebrow">常见错误</p>
                    <h4 id="report-weaknesses-title" class="report-section__title font-editorial">
                      高频弱点
                    </h4>
                  </div>
                  <span class="report-section__count">{{ weaknessCount }} 项</span>
                </header>
                <p v-if="weaknessCount === 0" class="report-muted">
                  本篇没有识别到明显的高频弱点，继续保持。
                </p>
                <div v-else class="weakness-groups">
                  <div v-if="weaknessWords.length" class="weakness-group">
                    <p class="weakness-group__title"><span>词汇</span> WORDS</p>
                    <ul class="weakness-list">
                      <li v-for="word in weaknessWords" :key="`word-${word}`" class="weakness-item">
                        <span class="weakness-item__text">{{ word }}</span>
                        <button
                          type="button"
                          class="weakness-add"
                          :class="{ 'is-added': isAdded(word) }"
                          :disabled="isAdded(word) || isAdding(word)"
                          :title="`加入复习：${word}`"
                          @click="handleWeakness(word)"
                        >
                          {{ isAdded(word) ? '已加入' : '加入复习' }}
                        </button>
                      </li>
                    </ul>
                  </div>
                  <div v-if="weaknessPatterns.length" class="weakness-group">
                    <p class="weakness-group__title"><span>句式</span> PATTERNS</p>
                    <ul class="weakness-list">
                      <li
                        v-for="pattern in weaknessPatterns"
                        :key="`pattern-${pattern}`"
                        class="weakness-item"
                      >
                        <span class="weakness-item__text weakness-item__text--pattern">{{
                          pattern
                        }}</span>
                        <button
                          type="button"
                          class="weakness-add"
                          :class="{ 'is-added': isAdded(pattern) }"
                          :disabled="isAdded(pattern) || isAdding(pattern)"
                          :title="`加入复习：${pattern}`"
                          @click="handleWeakness(pattern)"
                        >
                          {{ isAdded(pattern) ? '已加入' : '加入复习' }}
                        </button>
                      </li>
                    </ul>
                  </div>
                </div>
                <p class="weakness-hint">
                  <Info :size="12" :stroke-width="1.9" aria-hidden="true" />
                  加入后会沉淀为复习卡（最长 100 字符），与听力错词一起进入 FSRS 队列。
                </p>
              </section>

              <!-- 润色范文 -->
              <section
                class="paper-card report-section polished-section"
                aria-labelledby="report-polished-title"
              >
                <header class="report-section__head">
                  <div class="min-w-0">
                    <p class="eyebrow">参考范文</p>
                    <h4 id="report-polished-title" class="report-section__title font-editorial">
                      润色范文
                    </h4>
                  </div>
                  <span class="report-section__badge">保留原意 · 提升表达</span>
                </header>
                <div v-if="report.polished_essay" class="polished-text">
                  {{ report.polished_essay }}
                </div>
                <p v-else class="report-muted">本次没有返回润色范文，可参考逐句修改自行润色。</p>
              </section>

              <!-- 可执行建议 -->
              <section
                class="paper-card report-section advice-section"
                aria-labelledby="report-advice-title"
              >
                <header class="report-section__head">
                  <div class="min-w-0">
                    <p class="eyebrow">修改建议</p>
                    <h4 id="report-advice-title" class="report-section__title font-editorial">
                      可执行建议
                    </h4>
                  </div>
                  <span class="advice-icon" aria-hidden="true">
                    <Lightbulb :size="19" :stroke-width="1.7" />
                  </span>
                </header>
                <div v-if="report.actionable_advice" class="advice-text">
                  {{ report.actionable_advice }}
                </div>
                <p v-else class="report-muted">暂无额外建议，先按逐句修改和润色范文重写一遍吧。</p>
              </section>
            </section>
          </template>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.essay {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

/* --------------------------------- intro --------------------------------- */

.essay-intro {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 8px 14px;
  padding: 2px 3px 0;
}

.essay-intro__title {
  margin-top: 4px;
  color: var(--text-primary);
  font-size: 25px;
  font-weight: 600;
  line-height: 1.18;
}

.essay-intro__desc {
  max-width: 640px;
  margin-top: 4px;
  color: var(--text-secondary);
  font-size: 10.5px;
  line-height: 1.65;
}

.essay-intro__pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
  white-space: nowrap;
}

.essay-intro__pill svg {
  color: var(--accent);
}

/* --------------------------------- layout -------------------------------- */

.essay-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  align-items: start;
  min-width: 0;
}

.essay-editor-col,
.essay-report-col {
  display: flex;
  flex-direction: column;
  gap: 11px;
  min-width: 0;
}

/* --------------------------------- editor -------------------------------- */

.essay-card {
  padding: 17px 16px 14px;
  border-radius: 24px;
}

.essay-card__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.essay-card__title {
  margin-top: 4px;
  color: var(--text-primary);
  font-size: 22px;
  font-weight: 600;
  line-height: 1.2;
}

.essay-count {
  flex: none;
  padding: 4px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
  white-space: nowrap;
}

.essay-count.is-short {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.essay-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin-top: 12px;
}

.essay-label {
  color: var(--text-secondary);
  font-size: 9.5px;
  font-weight: 700;
}

.essay-title-input {
  width: 100%;
  height: 42px;
  min-height: 42px;
  padding: 8px 11px;
  border-radius: 12px;
  font-size: 12px;
  font-weight: 600;
}

.essay-tools {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  margin-top: 9px;
}

.essay-upload-btn {
  min-height: 34px;
  padding: 0 10px;
  font-size: 10px;
  white-space: nowrap;
}

.essay-tools__hint {
  color: var(--text-muted);
  font-size: 8.5px;
  line-height: 1.5;
}

.essay-file-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 100%;
  min-height: 28px;
  padding: 3px 3px 3px 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--sem-warn);
  font-size: 9px;
  font-weight: 600;
}

.essay-file-chip > svg {
  flex: none;
}

.essay-file-chip__name {
  max-width: 190px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.essay-file-chip__remove {
  display: grid;
  flex: none;
  place-items: center;
  width: 22px;
  height: 22px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.2s ease,
    color 0.2s ease;
}

.essay-file-chip__remove:hover:not(:disabled) {
  background: rgba(200, 77, 53, 0.1);
  color: #b34a34;
}

.essay-inline-error {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 7px;
  color: #b34a34;
  font-size: 10.5px;
  line-height: 1.6;
}

.essay-inline-error svg {
  flex: none;
  margin-top: 2px;
}

.essay-textarea-wrap {
  position: relative;
  margin-top: 10px;
}

.essay-textarea {
  display: block;
  width: 100%;
  min-height: 300px;
  padding: 13px 13px 30px;
  resize: vertical;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 16.5px;
  line-height: 1.78;
  outline: none;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.essay-textarea::placeholder {
  color: var(--text-muted);
  font-size: 13.5px;
  line-height: 1.75;
}

.essay-textarea:focus {
  border-color: var(--accent);
  background: var(--bg-surface);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.essay-textarea.is-invalid {
  border-color: rgba(200, 77, 53, 0.5);
}

.essay-textarea__target {
  position: absolute;
  right: 11px;
  bottom: 9px;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 8px;
  font-weight: 600;
  pointer-events: none;
}

.essay-metrics-bar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-surface);
  font-size: 11.5px;
  color: var(--text-secondary);
}

.essay-metrics-row {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
}

.essay-metrics-chips {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.essay-metrics-label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  font-weight: 600;
}

.essay-repeat-chip,
.essay-para-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 11px;
}

.essay-para-chip:hover {
  border-color: var(--accent-border);
  background: var(--accent-soft);
}

.essay-sug-btn {
  padding: 0 4px;
  border-radius: 4px;
  color: var(--accent);
  font-weight: 600;
}

.essay-sug-btn:hover {
  background: var(--accent-soft);
}

.essay-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
  margin-top: 11px;
}

.essay-precheck-btn {
  min-height: 40px;
  padding: 0 12px;
  font-size: 11px;
}

.essay-clear-btn {
  min-height: 36px;
  padding: 5px 7px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 3px;
  transition: color 0.14s ease;
}

.essay-clear-btn:hover:not(:disabled) {
  color: #b34a34;
}

.essay-clear-btn:disabled {
  opacity: 0.4;
}

.essay-kbd {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  margin-left: auto;
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
  white-space: nowrap;
}

.essay-kbd kbd,
.essay-kbd :deep(kbd) {
  display: inline-block;
  min-width: 17px;
  padding: 1px 4px;
  border: 1px solid var(--border-subtle);
  border-bottom-width: 2px;
  border-radius: 5px;
  background: var(--bg-surface);
  font-family: 'Manrope Variable', sans-serif;
  font-size: 8px;
  font-weight: 700;
  line-height: 1.35;
  text-align: center;
}

.essay-grade-btn {
  min-height: 42px;
  padding: 0 15px;
  font-size: 12px;
  white-space: nowrap;
}

.essay-tip {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin-top: 9px;
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1.65;
}

.essay-tip svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

.essay-alert {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  padding: 10px 12px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 13px;
  background: rgba(200, 77, 53, 0.07);
  color: var(--accent);
  font-size: 11px;
  line-height: 1.55;
}

.essay-alert svg {
  flex: none;
}

.essay-alert button {
  margin-left: auto;
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 2px;
  white-space: nowrap;
}

/* ------------------------------ result: loading --------------------------- */

.report-loading {
  display: flex;
  flex-direction: column;
  gap: 11px;
  padding: 18px 17px 17px;
  border-radius: 24px;
  background: var(--bg-surface);
}

.report-loading__head {
  display: flex;
  align-items: flex-start;
  gap: 9px;
}

.report-loading__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: 12px;
  background: var(--accent-soft);
  color: var(--accent);
}

.report-loading__title {
  margin-top: 3px;
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 600;
  line-height: 1.3;
}

.report-loading__hint {
  margin-top: 4px;
  color: var(--text-muted);
  font-size: 10px;
  line-height: 1.65;
}

.report-loading__overall {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 11px;
  border-radius: 16px;
  background: var(--bg-subtle);
}

.report-loading__overall-lines {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.report-loading__dims {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

/* ------------------------------- result: error ---------------------------- */

.report-error {
  padding: 21px 18px;
  border-radius: 24px;
  background: var(--bg-surface);
}

.report-error__icon {
  display: grid;
  place-items: center;
  width: 46px;
  height: 46px;
  margin-bottom: 11px;
  border-radius: 15px;
  background: rgba(200, 77, 53, 0.1);
  color: #b34a34;
}

.report-error__title {
  margin-top: 4px;
  color: var(--text-primary);
  font-size: 23px;
  font-weight: 600;
  line-height: 1.25;
}

.report-error__text {
  margin-top: 7px;
  color: var(--accent);
  font-size: 11.5px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}

.report-error__hint {
  margin-top: 6px;
  color: var(--text-muted);
  font-size: 10px;
  line-height: 1.65;
}

.report-error__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  margin-top: 12px;
}

.report-error__actions .btn {
  min-height: 38px;
  padding: 0 13px;
  font-size: 11px;
}

/* ------------------------------- result: empty ---------------------------- */

.report-empty {
  position: relative;
  overflow: hidden;
  padding: 28px 20px 24px;
  border-radius: 24px;
  text-align: center;
  background: var(--bg-surface);
}

.report-empty__art {
  position: relative;
  display: grid;
  place-items: center;
  width: 92px;
  height: 92px;
  margin: 0 auto 12px;
}

.report-empty__ring {
  position: absolute;
  inset: 0;
  border: 1px dashed var(--border-subtle);
  border-radius: 999px;
}

.report-empty__ring::after {
  content: '';
  position: absolute;
  top: 5px;
  right: 9px;
  width: 9px;
  height: 9px;
  border-radius: 999px;
  background: var(--accent);
}

.report-empty__badge {
  display: grid;
  place-items: center;
  width: 60px;
  height: 60px;
  border-radius: 20px;
  background: var(--hero-bg);
  color: var(--accent);
}

.report-empty__title {
  margin-top: 5px;
  color: var(--text-primary);
  font-size: 24px;
  font-weight: 600;
  line-height: 1.25;
}

.report-empty__text {
  max-width: 420px;
  margin: 7px auto 0;
  color: var(--text-secondary);
  font-size: 10.5px;
  line-height: 1.75;
}

.report-empty__dims {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 5px;
  margin-top: 13px;
}

.report-empty__dims span {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 27px;
  padding: 3px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
}

.report-empty__dims b {
  color: var(--accent);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 10px;
  font-weight: 600;
}

.report-empty__steps {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 5px 10px;
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px dashed var(--border-subtle);
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
}

.report-empty__steps span {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  white-space: nowrap;
}

.report-empty__steps svg {
  color: #d9a349;
}

/* -------------------------------- report --------------------------------- */

.essay-report {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

.essay-ai-banner {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 11px 12px;
  border: 1px solid rgba(200, 77, 53, 0.2);
  border-radius: 15px;
  background: var(--accent-soft);
  color: var(--accent);
}

.essay-ai-banner > svg {
  flex: none;
  margin-top: 2px;
}

.essay-ai-banner__title {
  font-size: 11px;
  font-weight: 700;
}

.essay-ai-banner__text {
  margin-top: 2px;
  font-size: 10px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.essay-ai-banner__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 7px;
}

.essay-ai-banner__actions .btn {
  min-height: 32px;
  padding: 0 10px;
  font-size: 10px;
}

.report-head {
  position: relative;
  overflow: hidden;
  padding: 18px 17px 16px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  border-radius: 24px;
  background: var(--hero-bg);
  color: #f7f2e8;
}

.report-head::after {
  content: '';
  position: absolute;
  right: -38px;
  bottom: -58px;
  width: 170px;
  height: 170px;
  border: 1px solid var(--accent-border);
  border-radius: 999px;
  pointer-events: none;
}

.report-head__top {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.report-head__eyebrow {
  color: rgba(247, 225, 173, 0.68);
}

.report-head__title {
  margin-top: 4px;
  color: #ffffff;
  font-size: 24px;
  font-weight: 600;
  line-height: 1.2;
}

.report-head__sub {
  margin-top: 4px;
  color: rgba(247, 242, 232, 0.46);
  font-size: 8.5px;
  font-weight: 600;
  letter-spacing: 0.02em;
}

.report-overall {
  display: flex;
  flex: none;
  flex-direction: column;
  align-items: flex-end;
  gap: 2px;
  padding: 7px 11px 8px;
  border: 1px solid var(--accent-border);
  border-radius: 16px;
  background: var(--accent-soft);
}

.report-overall__label {
  color: rgba(247, 225, 173, 0.74);
  font-size: 8.5px;
  font-weight: 700;
  letter-spacing: 0.05em;
  white-space: nowrap;
}

.report-overall__score {
  display: inline-flex;
  align-items: baseline;
  gap: 2px;
  color: #f6d990;
}

.report-overall__score b {
  font-size: 34px;
  font-weight: 600;
  line-height: 1;
}

.report-overall__score small {
  color: rgba(247, 242, 232, 0.54);
  font-size: 10px;
  font-weight: 600;
}

.report-stale {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 11px;
  padding: 7px 9px;
  border-radius: 10px;
  background: var(--accent-soft);
  color: #f0d492;
  font-size: 9.5px;
  line-height: 1.6;
}

.report-stale svg {
  flex: none;
  margin-top: 2px;
}

.report-dims {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.dimension-card {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 11px 11px 10px;
  border-radius: 17px;
}

.dimension-card__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 6px;
}

.dimension-card__label {
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 700;
  line-height: 1.45;
}

.dimension-card__band {
  flex: none;
  color: var(--text-primary);
  font-size: 22px;
  font-weight: 600;
  line-height: 1;
}

.dimension-card__comment {
  color: var(--text-secondary);
  font-size: 9.5px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.report-section {
  padding: 15px 14px 14px;
  border-radius: 21px;
}

.report-section__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.report-section__title {
  margin-top: 3px;
  color: var(--text-primary);
  font-size: 21px;
  font-weight: 600;
  line-height: 1.22;
}

.report-section__count,
.report-section__badge {
  flex: none;
  display: inline-flex;
  align-items: center;
  min-height: 25px;
  padding: 3px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
  white-space: nowrap;
}

.report-muted {
  margin-top: 9px;
  color: var(--text-muted);
  font-size: 10px;
  line-height: 1.7;
}

/* revisions */

.revision-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 10px;
}

.revision-card {
  padding: 10px 10px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.revision-card__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.revision-card__meta {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}

.revision-card__num {
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
  line-height: 1;
}

.revision-card__type {
  display: inline-flex;
  align-items: center;
  height: 21px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: #b34a34;
  font-size: 8.5px;
  font-weight: 700;
  white-space: nowrap;
}

.revision-toggle {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  min-height: 28px;
  padding: 3px 6px;
  border-radius: 8px;
  color: var(--text-muted);
  font-size: 8.5px;
  font-weight: 600;
  white-space: nowrap;
  transition:
    background-color 0.2s ease,
    color 0.2s ease;
}

.revision-toggle:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.revision-pair {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 6px;
  margin-top: 8px;
}

.revision-original,
.revision-revised {
  padding: 7px 9px;
  border-radius: 10px;
}

.revision-original {
  background: var(--bg-subtle);
}

.revision-revised {
  background: var(--accent-soft);
}

.revision-tag {
  display: inline-block;
  margin-bottom: 3px;
  color: var(--text-muted);
  font-size: 8px;
  font-weight: 700;
  letter-spacing: 0.04em;
}

.revision-tag--new {
  color: var(--accent);
}

.revision-original p {
  color: var(--text-secondary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 13px;
  line-height: 1.6;
  text-decoration: line-through;
  text-decoration-color: var(--border-subtle);
  overflow-wrap: anywhere;
}

.revision-revised p {
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 14px;
  font-weight: 500;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.revision-explain {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 7px;
  color: var(--text-secondary);
  font-size: 9.5px;
  line-height: 1.65;
}

.revision-explain svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

.revision-diff {
  margin-top: 7px;
}

.revision-diff:empty {
  display: none;
}

.revision-diff-loading,
.revision-diff-note {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  padding: 7px 9px;
  border-radius: 9px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.6;
}

.revision-diff-loading svg {
  flex: none;
  margin-top: 2px;
  color: var(--accent);
}

.revision-diff-note {
  background: var(--accent-soft);
  color: var(--sem-warn);
}

/* weaknesses */

.weakness-groups {
  display: flex;
  flex-direction: column;
  gap: 11px;
  margin-top: 10px;
}

.weakness-group__title {
  display: flex;
  align-items: baseline;
  gap: 5px;
  color: var(--text-muted);
  font-size: 7.5px;
  font-weight: 700;
  letter-spacing: 0.12em;
}

.weakness-group__title span {
  color: var(--text-secondary);
  font-size: 9px;
  letter-spacing: 0.02em;
}

.weakness-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 5px;
}

.weakness-item {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 7px 6px 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
}

.weakness-item__text {
  min-width: 0;
  padding-top: 3px;
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.weakness-item__text--pattern {
  font-size: 11.5px;
  font-weight: 400;
  line-height: 1.6;
}

.weakness-add {
  flex: none;
  min-height: 28px;
  padding: 4px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 600;
  white-space: nowrap;
  transition:
    border-color 0.2s ease,
    background-color 0.2s ease,
    color 0.2s ease;
}

.weakness-add:hover:not(:disabled) {
  border-color: rgba(200, 77, 53, 0.24);
  background: #fff3ee;
  color: #b34a34;
}

.weakness-add.is-added,
.weakness-add:disabled {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.weakness-hint {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 10px;
  color: var(--text-muted);
  font-size: 8.5px;
  line-height: 1.6;
}

.weakness-hint svg {
  flex: none;
  margin-top: 2px;
}

/* polished + advice */

.polished-section {
  background: var(--bg-surface);
}

.polished-text {
  margin-top: 10px;
  padding: 12px 13px;
  border-left: 2px solid var(--accent-border);
  border-radius: 0 12px 12px 0;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 15.5px;
  line-height: 1.85;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.advice-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 34px;
  height: 34px;
  border-radius: 11px;
  background: var(--accent-soft);
  color: #9a742a;
}

.advice-text {
  margin-top: 10px;
  color: var(--text-secondary);
  font-size: 11px;
  line-height: 1.85;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

@media (min-width: 1120px) {
  .essay-layout {
    grid-template-columns: minmax(0, 1.06fr) minmax(0, 1fr);
    gap: 14px;
  }
  .essay-card {
    padding: 19px 19px 15px;
  }
  .report-section {
    padding: 17px 16px 15px;
  }
  .report-head {
    padding: 20px 19px 18px;
  }
}

@media (min-width: 760px) {
  .revision-pair {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 7px;
  }
}

@media (max-width: 520px) {
  .essay-card {
    padding: 14px 13px 12px;
    border-radius: 21px;
  }
  .essay-textarea {
    min-height: 270px;
    font-size: 15.5px;
  }
  .essay-intro__title {
    font-size: 22px;
  }
  .essay-kbd {
    display: none;
  }
  .essay-actions .essay-grade-btn {
    flex: 1 1 100%;
    min-height: 44px;
  }
  .report-head {
    padding: 15px 13px 14px;
  }
  .report-head__title {
    font-size: 21px;
  }
  .report-overall__score b {
    font-size: 30px;
  }
  .report-section {
    padding: 13px 12px 12px;
  }
  .report-loading {
    padding: 15px 13px 14px;
  }
  .report-error {
    padding: 17px 14px;
  }
  .report-empty {
    padding: 23px 15px 20px;
  }
  .dimension-card {
    padding: 10px 9px 9px;
  }
  .dimension-card__label {
    font-size: 8.5px;
  }
  .essay-file-chip__name {
    max-width: 140px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .essay-textarea {
    transition: none;
  }
}
</style>
