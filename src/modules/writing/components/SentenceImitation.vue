<script setup lang="ts">
/**
 * 单句练习（支持导入 100 组句式手册）：
 * - 顶部单行轻筛选条：大类胶囊 + 场景下拉 + 状态筛选 + 导入句式 + 题单抽屉按钮 + 随机一题；
 * - 题单抽屉：按场景分组、支持编号/中文/英文骨架秒搜跳转，shallowRef 渲染；
 * - 练习卡片：大白话短词文案、2 级渐进提示（句式骨架 → 例句朗读）、检查（Diff + 本地语法）、
 *   AI 点评、下一题、收藏到句式分析；零毛玻璃、无 drop-shadow。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  ChevronLeft,
  ChevronRight,
  GitFork,
  Lightbulb,
  List,
  LoaderCircle,
  Search,
  Shuffle,
  Sparkles,
  Upload,
  Volume2,
  X,
} from 'lucide-vue-next'
import GecFeedback from './GecFeedback.vue'
import DiffViewer from '@/components/DiffViewer.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import { toAudioUrl } from '@/api/audio'
import { gradeSentenceWithAi, addWritingMistake } from '@/api/ai_coach'
import { pickSentencePatternFile } from '@/api/dialog'
import { addAndAnalyzeSentence } from '@/api/syntax'
import { synthesizeSpeech } from '@/api/tts'
import {
  importBuiltinSentencePatterns,
  importSentencePatterns,
  listSentencePatterns,
  submitSentencePractice,
  type CategoryCount,
  type PracticeSubmitResult,
  type SentencePatternItem,
} from '@/api/writing'
import { useAppStore } from '@/stores/app'
import type { SentenceAiFeedback } from '@/types/writing'
import { errorMessage } from '@/utils/errors'
import { pad2 } from '@/utils/format'
import {
  applyGecSuggestion,
  isAiNotConfigured,
  truncateForFsrs,
  type WritingMistakeErrorType,
} from '../utils'

const app = useAppStore()

// 列表与筛选状态（使用 shallowRef 降低大题库响应式开销）
const items = shallowRef<SentencePatternItem[]>([])
const totalCount = ref(0)
const categoryCounts = shallowRef<CategoryCount[]>([])
const subCategories = shallowRef<string[]>([])

const activeCategory = ref<string>('全部')
const activeSubCategory = ref<string>('全部')
const activeStatus = ref<'all' | 'unpracticed' | 'practiced'>('all')
const loading = ref(true)
const importing = ref(false)
const error = ref('')

// 当前题目索引与抽屉
const currentIndex = ref(0)
const drawerOpen = ref(false)
const drawerQuery = ref('')

// 提示与作答状态
const hintLevel = ref(0)
const answer = ref('')
const textareaRef = ref<HTMLTextAreaElement | null>(null)
const checking = ref(false)
const submitResult = ref<PracticeSubmitResult | null>(null)
const checkedText = ref('')
const addedWords = ref<string[]>([])

// AI 点评
const aiLoading = ref(false)
const aiFeedback = ref<SentenceAiFeedback | null>(null)
const aiError = ref('')
const aiNeedsConfig = ref(false)

// 收藏到句式分析 / 例句朗读
const savingSyntax = ref(false)
const savedSyntax = ref(false)
const playingExample = ref(false)
let exampleAudio: HTMLAudioElement | null = null
let loadSeq = 0

const current = computed<SentencePatternItem | null>(() => items.value[currentIndex.value] ?? null)

const hintMax = computed(() => {
  const item = current.value
  if (!item) return 0
  return (item.patternEn ? 1 : 0) + (item.exampleEn ? 1 : 0)
})

const patternVisible = computed(() => Boolean(current.value?.patternEn) && hintLevel.value >= 1)
const exampleVisible = computed(
  () => Boolean(current.value?.exampleEn) && hintLevel.value >= (current.value?.patternEn ? 2 : 1),
)

const gecStale = computed(() => submitResult.value !== null && checkedText.value !== answer.value)

const drawerGroups = computed(() => {
  const q = drawerQuery.value.trim().toLowerCase()
  const filtered = items.value
    .map((item, index) => ({ item, index }))
    .filter(({ item }) => {
      if (!q) return true
      const num = String(item.seqNo).padStart(3, '0')
      return (
        num.includes(q) ||
        String(item.seqNo).includes(q) ||
        item.patternEn.toLowerCase().includes(q) ||
        item.patternZh.toLowerCase().includes(q) ||
        item.promptZh.toLowerCase().includes(q) ||
        item.subCategory.toLowerCase().includes(q)
      )
    })
  const groups: Array<{
    subCategory: string
    rows: Array<{ item: SentencePatternItem; index: number }>
  }> = []
  const bySub = new Map<string, Array<{ item: SentencePatternItem; index: number }>>()
  for (const row of filtered) {
    const key = row.item.subCategory || row.item.category || '其他'
    const bucket = bySub.get(key)
    if (bucket) {
      bucket.push(row)
    } else {
      const created = [row]
      bySub.set(key, created)
      groups.push({ subCategory: key, rows: created })
    }
  }
  return groups
})

function formatSeq(seqNo: number, fallbackIdx: number): string {
  const num = seqNo > 0 ? seqNo : fallbackIdx + 1
  return num >= 100 ? String(num) : pad2(num)
}

function stopExampleAudio(): void {
  if (exampleAudio) {
    try {
      exampleAudio.pause()
    } catch {
      /* ignore */
    }
    exampleAudio = null
  }
  playingExample.value = false
}

function resetQuestionState(): void {
  stopExampleAudio()
  hintLevel.value = 0
  answer.value = ''
  submitResult.value = null
  checkedText.value = ''
  aiFeedback.value = null
  aiError.value = ''
  aiNeedsConfig.value = false
  savedSyntax.value = false
  addedWords.value = []
}

async function fetchList(preserveId?: number): Promise<void> {
  const seq = ++loadSeq
  loading.value = true
  error.value = ''
  try {
    const res = await listSentencePatterns({
      category: activeCategory.value === '全部' ? null : activeCategory.value,
      subCategory: activeSubCategory.value === '全部' ? null : activeSubCategory.value,
      status: activeStatus.value,
    })
    if (seq !== loadSeq) return
    items.value = res.items
    totalCount.value = res.totalCount
    categoryCounts.value = res.categoryCounts
    subCategories.value = res.subCategories

    if (preserveId != null) {
      const found = res.items.findIndex((i) => i.id === preserveId)
      currentIndex.value = found >= 0 ? found : 0
    } else {
      currentIndex.value = Math.min(currentIndex.value, Math.max(0, res.items.length - 1))
    }
    resetQuestionState()
  } catch (err) {
    if (seq === loadSeq) error.value = errorMessage(err, '题库加载失败，请重试')
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

function selectCategory(cat: string): void {
  if (activeCategory.value === cat) return
  activeCategory.value = cat
  activeSubCategory.value = '全部'
  currentIndex.value = 0
  void fetchList()
}

function onSubCategoryChange(event: Event): void {
  activeSubCategory.value = (event.target as HTMLSelectElement).value
  currentIndex.value = 0
  void fetchList()
}

function onStatusChange(event: Event): void {
  activeStatus.value = (event.target as HTMLSelectElement).value as
    'all' | 'unpracticed' | 'practiced'
  currentIndex.value = 0
  void fetchList()
}

function prevQuestion(): void {
  if (items.value.length <= 1) return
  currentIndex.value = (currentIndex.value - 1 + items.value.length) % items.value.length
  resetQuestionState()
}

function nextQuestion(): void {
  if (items.value.length <= 1) return
  currentIndex.value = (currentIndex.value + 1) % items.value.length
  resetQuestionState()
}

function randomQuestion(): void {
  if (items.value.length <= 1) return
  let next = currentIndex.value
  for (let i = 0; i < 6 && next === currentIndex.value; i += 1) {
    next = Math.floor(Math.random() * items.value.length)
  }
  currentIndex.value = next
  resetQuestionState()
}

function jumpToIndex(idx: number): void {
  if (idx < 0 || idx >= items.value.length) return
  currentIndex.value = idx
  drawerOpen.value = false
  resetQuestionState()
}

function revealHint(): void {
  if (hintLevel.value < hintMax.value) hintLevel.value += 1
}

async function playExample(): Promise<void> {
  const text = current.value?.exampleEn?.trim()
  if (!text) return
  stopExampleAudio()
  playingExample.value = true
  try {
    const res = await synthesizeSpeech(text, null, 1.0)
    const audio = new Audio(toAudioUrl(res.audioLocalPath))
    exampleAudio = audio
    audio.onended = () => {
      if (exampleAudio === audio) playingExample.value = false
    }
    audio.onerror = () => {
      if (exampleAudio === audio) playingExample.value = false
    }
    await audio.play()
  } catch {
    playingExample.value = false
    app.toast('error', '暂时无法朗读例句')
  }
}

async function handleCheck(): Promise<void> {
  const item = current.value
  if (!item || checking.value || aiLoading.value) return
  const text = answer.value.trim()
  if (!text) {
    app.toast('info', '先写一句英文再检查')
    await nextTick()
    textareaRef.value?.focus()
    return
  }
  checking.value = true
  try {
    const res = await submitSentencePractice(item.id, text)
    submitResult.value = res
    checkedText.value = answer.value
    // 更新本地列表中该题的练习次数
    items.value = items.value.map((row) =>
      row.id === item.id ? { ...row, practiceCnt: res.practiceCnt, lastInput: text } : row,
    )
  } catch (err) {
    app.toast('error', errorMessage(err, '检查失败，请重试'))
  } finally {
    checking.value = false
  }
}

async function handleApplyGec(index: number, suggestion: string): Promise<void> {
  const gec = submitResult.value?.gec
  if (!gec || gecStale.value) return
  const issue = gec.issues[index]
  if (!issue) return
  const next = applyGecSuggestion(answer.value, issue, suggestion)
  if (next === answer.value) return
  answer.value = next
  await handleCheck()
}

async function handleGecAddWord(
  rawWord: string,
  errorType: WritingMistakeErrorType,
): Promise<void> {
  const word = truncateForFsrs(rawWord, 100)
  const key = word.toLowerCase()
  if (!word || addedWords.value.includes(key)) return
  try {
    await addWritingMistake(word, errorType)
    addedWords.value = [...addedWords.value, key]
    app.toast('success', '已加入复习')
  } catch (err) {
    app.toast('error', errorMessage(err, '加入复习失败'))
  }
}

async function handleAiReview(): Promise<void> {
  const item = current.value
  if (!item || aiLoading.value || checking.value) return
  const text = answer.value.trim()
  if (!text) {
    app.toast('info', '先写一句英文再点 AI 点评')
    await nextTick()
    textareaRef.value?.focus()
    return
  }
  aiLoading.value = true
  aiError.value = ''
  aiNeedsConfig.value = false
  try {
    const res = await gradeSentenceWithAi(item.syncId, text)
    aiFeedback.value = res
    if (!submitResult.value) {
      const checkRes = await submitSentencePractice(item.id, text)
      submitResult.value = checkRes
      checkedText.value = answer.value
    }
  } catch (err) {
    aiError.value = errorMessage(err, 'AI 点评暂时不可用')
    aiNeedsConfig.value = isAiNotConfigured(err)
  } finally {
    aiLoading.value = false
  }
}

function clearDraft(): void {
  if (checking.value || aiLoading.value) return
  answer.value = ''
  submitResult.value = null
  checkedText.value = ''
  aiFeedback.value = null
  aiError.value = ''
  aiNeedsConfig.value = false
  void nextTick(() => textareaRef.value?.focus())
}

async function saveToSyntaxAnalysis(): Promise<void> {
  const item = current.value
  if (!item || savingSyntax.value || savedSyntax.value) return
  const sentence =
    (answer.value.trim() && submitResult.value ? item.answerEn : item.answerEn) || item.exampleEn
  if (!sentence) return
  savingSyntax.value = true
  try {
    await addAndAnalyzeSentence({
      sentenceEn: sentence,
      sourceLabel: `句式 #${formatSeq(item.seqNo, currentIndex.value)} · ${item.category}`,
    })
    savedSyntax.value = true
    app.toast('success', '已收藏到「句式分析」')
  } catch (err) {
    app.toast('error', errorMessage(err, '收藏失败'))
  } finally {
    savingSyntax.value = false
  }
}

async function handleImportFile(): Promise<void> {
  if (importing.value) return
  try {
    const filePath = await pickSentencePatternFile()
    if (!filePath) return
    importing.value = true
    const report = await importSentencePatterns(filePath)
    app.toast(
      'success',
      `导入完成：新增 ${report.importedCount} 题，更新 ${report.updatedCount} 题` +
        (report.warnings.length ? `（跳过 ${report.warnings.length} 条格式不全）` : ''),
    )
    activeCategory.value = '全部'
    activeSubCategory.value = '全部'
    await fetchList()
  } catch (err) {
    app.toast('error', errorMessage(err, '导入句式文件失败'))
  } finally {
    importing.value = false
  }
}

async function handleImportBuiltin(): Promise<void> {
  if (importing.value) return
  importing.value = true
  try {
    const report = await importBuiltinSentencePatterns()
    app.toast('success', `已载入内置 ${report.importedCount + report.updatedCount} 组句式`)
    activeCategory.value = '全部'
    activeSubCategory.value = '全部'
    await fetchList()
  } catch (err) {
    app.toast('error', errorMessage(err, '载入内置题库失败'))
  } finally {
    importing.value = false
  }
}

function goAiSettings(): void {
  ;(app.navigate as unknown as (route: string) => void)('ai-settings')
}

function onDrawerKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && drawerOpen.value) {
    drawerOpen.value = false
  }
}

watch(drawerOpen, (open) => {
  if (open) {
    drawerQuery.value = ''
    window.addEventListener('keydown', onDrawerKeydown)
  } else {
    window.removeEventListener('keydown', onDrawerKeydown)
  }
})

onMounted(() => {
  void fetchList()
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onDrawerKeydown)
  stopExampleAudio()
})
</script>

<template>
  <div class="sp-page">
    <!-- 顶部单行轻筛选条 -->
    <header class="sp-toolbar">
      <div class="sp-toolbar__left">
        <div class="sp-cats" role="tablist" aria-label="句式大类">
          <button
            type="button"
            role="tab"
            class="sp-cat"
            :class="{ 'is-active': activeCategory === '全部' }"
            :aria-selected="activeCategory === '全部'"
            @click="selectCategory('全部')"
          >
            全部 <span class="sp-cat__num tabular-nums">({{ totalCount }})</span>
          </button>
          <button
            v-for="c in categoryCounts"
            :key="c.category"
            type="button"
            role="tab"
            class="sp-cat"
            :class="{ 'is-active': activeCategory === c.category }"
            :aria-selected="activeCategory === c.category"
            @click="selectCategory(c.category)"
          >
            {{ c.category }} <span class="sp-cat__num tabular-nums">({{ c.count }})</span>
          </button>
        </div>

        <select
          class="sp-select"
          :value="activeSubCategory"
          aria-label="筛选场景"
          @change="onSubCategoryChange"
        >
          <option value="全部">全部场景</option>
          <option v-for="sub in subCategories" :key="sub" :value="sub">{{ sub }}</option>
        </select>

        <select
          class="sp-select sp-select--short"
          :value="activeStatus"
          aria-label="筛选状态"
          @change="onStatusChange"
        >
          <option value="all">全部状态</option>
          <option value="unpracticed">未练</option>
          <option value="practiced">练过</option>
        </select>
      </div>

      <div class="sp-toolbar__right">
        <button
          type="button"
          class="sp-btn"
          :disabled="importing"
          title="导入 .md 句式题库"
          @click="handleImportFile"
        >
          <LoaderCircle v-if="importing" :size="14" class="animate-spin" aria-hidden="true" />
          <Upload v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>导入句式</span>
        </button>

        <div class="sp-nav-group">
          <button
            type="button"
            class="sp-icon-btn"
            aria-label="上一题"
            title="上一题"
            :disabled="items.length <= 1"
            @click="prevQuestion"
          >
            <ChevronLeft :size="15" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="sp-drawer-btn tabular-nums"
            :disabled="items.length === 0"
            @click="drawerOpen = true"
          >
            <List :size="13" aria-hidden="true" />
            <span
              >{{
                items.length
                  ? `${formatSeq(current?.seqNo ?? 0, currentIndex)} / ${items.length}`
                  : '0 / 0'
              }}
              题单</span
            >
          </button>
          <button
            type="button"
            class="sp-icon-btn"
            aria-label="下一题"
            title="下一题"
            :disabled="items.length <= 1"
            @click="nextQuestion"
          >
            <ChevronRight :size="15" aria-hidden="true" />
          </button>
        </div>

        <button type="button" class="sp-btn" :disabled="items.length <= 1" @click="randomQuestion">
          <Shuffle :size="13" aria-hidden="true" />
          <span>随机一题</span>
        </button>
      </div>
    </header>

    <!-- 加载态 -->
    <div v-if="loading" class="sp-card sp-loading">
      <SkeletonBlock width="28%" height="16px" />
      <SkeletonBlock width="78%" height="26px" />
      <SkeletonBlock height="110px" radius="12px" />
    </div>

    <!-- 错误态 -->
    <div v-else-if="error" class="sp-card sp-empty">
      <p class="sp-empty__title">{{ error }}</p>
      <button type="button" class="btn btn-primary btn-sm" @click="fetchList()">重试</button>
    </div>

    <!-- 空态 -->
    <div v-else-if="!current" class="sp-card sp-empty">
      <p class="sp-empty__title">当前筛选下没有题目</p>
      <div class="sp-empty__actions">
        <button type="button" class="btn btn-primary btn-sm" @click="handleImportFile">
          导入句式文件
        </button>
        <button type="button" class="btn btn-secondary btn-sm" @click="handleImportBuiltin">
          载入内置 100 题
        </button>
      </div>
    </div>

    <!-- 练习卡片 -->
    <template v-else>
      <article class="sp-card sp-question">
        <div class="sp-q-meta">
          <span v-if="current.subCategory" class="sp-badge">{{ current.subCategory }}</span>
          <span class="sp-badge sp-badge--num tabular-nums">
            #{{ formatSeq(current.seqNo, currentIndex) }}
          </span>
          <span v-if="current.practiceCnt > 0" class="sp-practiced tabular-nums">
            已练 {{ current.practiceCnt }} 次
          </span>
        </div>

        <p class="sp-prompt">{{ current.promptZh }}</p>

        <div class="sp-hint-bar">
          <button
            type="button"
            class="sp-hint-btn"
            :disabled="hintLevel >= hintMax"
            @click="revealHint"
          >
            <Lightbulb :size="14" aria-hidden="true" />
            <span>{{ hintLevel >= hintMax ? '提示已看' : '看提示' }}</span>
            <span class="tabular-nums">({{ hintLevel }} / {{ hintMax }})</span>
          </button>
        </div>

        <div v-if="patternVisible || exampleVisible" class="sp-hints">
          <div v-if="patternVisible" class="sp-hint-box">
            <span class="sp-hint-box__label">句式骨架</span>
            <p class="sp-hint-box__pattern">{{ current.patternEn }}</p>
            <p v-if="current.patternZh" class="sp-hint-box__zh">{{ current.patternZh }}</p>
          </div>
          <div v-if="exampleVisible" class="sp-hint-box sp-hint-box--example">
            <div class="sp-hint-box__top">
              <span class="sp-hint-box__label">例句</span>
              <button
                type="button"
                class="sp-audio-btn"
                :class="{ 'is-playing': playingExample }"
                aria-label="朗读例句"
                @click="playExample"
              >
                <Volume2 :size="13" aria-hidden="true" />
                <span>朗读</span>
              </button>
            </div>
            <p class="sp-hint-box__en">{{ current.exampleEn }}</p>
          </div>
        </div>
      </article>

      <!-- 作答区 -->
      <section class="sp-card sp-editor">
        <textarea
          ref="textareaRef"
          v-model="answer"
          class="sp-textarea"
          rows="4"
          placeholder="根据上面的中文，写一句英文…"
          spellcheck="false"
          @keydown.ctrl.enter.prevent="handleCheck"
        ></textarea>

        <div class="sp-actions">
          <button
            type="button"
            class="btn btn-primary"
            :disabled="checking || aiLoading"
            @click="handleCheck"
          >
            <LoaderCircle v-if="checking" :size="14" class="animate-spin" aria-hidden="true" />
            <span>{{ checking ? '检查中…' : '检查' }}</span>
          </button>

          <button
            type="button"
            class="btn btn-secondary"
            :disabled="checking || aiLoading"
            @click="handleAiReview"
          >
            <LoaderCircle v-if="aiLoading" :size="14" class="animate-spin" aria-hidden="true" />
            <Sparkles v-else :size="14" aria-hidden="true" />
            <span>{{ aiLoading ? '点评中…' : 'AI 点评' }}</span>
          </button>

          <button
            type="button"
            class="sp-text-btn"
            :disabled="checking || aiLoading || !answer"
            @click="clearDraft"
          >
            清空
          </button>
        </div>
      </section>

      <!-- 提交反馈：参考答案 + 逐词红绿对比 + 本地语法检查 -->
      <section v-if="submitResult" class="sp-card sp-feedback">
        <div class="sp-fb-head">
          <span class="sp-fb-label">参考答案</span>
          <span class="sp-fb-acc tabular-nums"
            >匹配度 {{ Math.round(submitResult.diff.accuracy) }}%</span
          >
        </div>
        <p class="sp-answer-text">{{ submitResult.answerEn }}</p>

        <div class="sp-diff-wrap">
          <span class="sp-fb-label">逐词对比</span>
          <DiffViewer :result="submitResult.diff" />
        </div>

        <GecFeedback
          v-if="submitResult.gec && submitResult.gec.issues.length > 0"
          :text="checkedText || answer"
          :issues="submitResult.gec.issues"
          :added-words="addedWords"
          :loading="checking"
          :stale="gecStale"
          @apply="handleApplyGec"
          @add-word="handleGecAddWord"
        />

        <div class="sp-fb-actions">
          <button
            type="button"
            class="btn btn-primary btn-sm"
            :disabled="items.length <= 1"
            @click="nextQuestion"
          >
            下一题
          </button>
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            :disabled="savingSyntax || savedSyntax"
            @click="saveToSyntaxAnalysis"
          >
            <GitFork :size="13" aria-hidden="true" />
            <span>{{ savedSyntax ? '已收藏' : '收藏到句式分析' }}</span>
          </button>
        </div>
      </section>

      <!-- AI 点评结果 -->
      <section v-if="aiError" class="sp-card sp-ai-error">
        <p>{{ aiError }}</p>
        <button
          v-if="aiNeedsConfig"
          type="button"
          class="btn btn-secondary btn-sm"
          @click="goAiSettings"
        >
          去设置 API
        </button>
      </section>

      <section v-if="aiFeedback" class="sp-card sp-ai-box">
        <div class="sp-fb-head">
          <span class="sp-fb-label">AI 点评</span>
          <span class="sp-badge sp-badge--num tabular-nums"
            >Band {{ aiFeedback.band.toFixed(1) }}</span
          >
        </div>
        <p class="sp-ai-comment">{{ aiFeedback.comment }}</p>
        <div v-if="aiFeedback.revised" class="sp-hint-box">
          <span class="sp-hint-box__label">推荐改写</span>
          <p class="sp-hint-box__en">{{ aiFeedback.revised }}</p>
        </div>
        <ul v-if="aiFeedback.improvements?.length" class="sp-ai-list">
          <li v-for="(tip, idx) in aiFeedback.improvements" :key="idx">{{ tip }}</li>
        </ul>
      </section>
    </template>

    <!-- 右侧纯色题单抽屉 -->
    <Teleport to="body">
      <div v-if="drawerOpen" class="sp-drawer-layer" @click.self="drawerOpen = false">
        <aside class="sp-drawer" role="dialog" aria-modal="true" aria-label="句式题单">
          <header class="sp-drawer__head">
            <h2 class="sp-drawer__title">题单（{{ items.length }} 题）</h2>
            <button
              type="button"
              class="sp-icon-btn"
              aria-label="关闭题单"
              @click="drawerOpen = false"
            >
              <X :size="16" aria-hidden="true" />
            </button>
          </header>

          <div class="sp-drawer__search">
            <Search :size="14" aria-hidden="true" />
            <input
              v-model="drawerQuery"
              type="search"
              class="sp-drawer__input"
              placeholder="搜编号 063、中文或 Not only…"
              aria-label="搜索句式"
            />
          </div>

          <div class="sp-drawer__body scroll-soft">
            <section v-for="group in drawerGroups" :key="group.subCategory" class="sp-group">
              <h3 class="sp-group__title">{{ group.subCategory }}</h3>
              <button
                v-for="row in group.rows"
                :key="row.item.id"
                type="button"
                class="sp-row"
                :class="{ 'is-active': row.index === currentIndex }"
                @click="jumpToIndex(row.index)"
              >
                <span class="sp-row__num tabular-nums"
                  >[{{ formatSeq(row.item.seqNo, row.index) }}]</span
                >
                <span class="sp-row__text">{{ row.item.patternZh || row.item.promptZh }}</span>
                <span
                  class="sp-row__dot"
                  :class="{ 'is-done': row.item.practiceCnt > 0 }"
                  :title="row.item.practiceCnt > 0 ? `已练 ${row.item.practiceCnt} 次` : '未练'"
                ></span>
              </button>
            </section>
            <p v-if="drawerGroups.length === 0" class="sp-drawer__empty">没有找到匹配的句式</p>
          </div>
        </aside>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.sp-page {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.sp-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.sp-toolbar__left,
.sp-toolbar__right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sp-cats {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-sidebar);
}

.sp-cat {
  height: 28px;
  padding: 0 10px;
  border-radius: 7px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
}

.sp-cat.is-active {
  background: var(--bg-surface);
  color: var(--accent);
}

.sp-cat__num {
  color: var(--text-faint);
  font-weight: 500;
}

.sp-cat.is-active .sp-cat__num {
  color: var(--accent);
}

.sp-select {
  height: 30px;
  max-width: 220px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
}

.sp-select--short {
  max-width: 110px;
}

.sp-btn,
.sp-drawer-btn,
.sp-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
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

.sp-btn:hover:not(:disabled),
.sp-drawer-btn:hover:not(:disabled),
.sp-icon-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.sp-nav-group {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

.sp-icon-btn {
  width: 30px;
  padding: 0;
}

.sp-drawer-btn {
  color: var(--accent);
  border-color: var(--accent-border);
  background: var(--accent-soft);
}

.sp-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.sp-q-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sp-badge {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.sp-badge--num {
  background: var(--accent-soft);
  color: var(--accent);
}

.sp-practiced {
  margin-left: auto;
  color: var(--text-faint);
  font-size: 11px;
}

.sp-prompt {
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 600;
  line-height: 1.55;
}

.sp-hint-bar {
  display: flex;
  align-items: center;
}

.sp-hint-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.sp-hint-btn:hover:not(:disabled) {
  border-color: var(--accent-border);
  color: var(--accent);
}

.sp-hints {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.sp-hint-box {
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
}

.sp-hint-box__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sp-hint-box__label {
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.sp-hint-box__pattern {
  margin-top: 4px;
  color: var(--text-primary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 13.5px;
  font-weight: 600;
}

.sp-hint-box__zh {
  margin-top: 3px;
  color: var(--text-secondary);
  font-size: 12px;
}

.sp-hint-box__en {
  margin-top: 4px;
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.6;
}

.sp-audio-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.sp-audio-btn.is-playing {
  border-color: var(--accent);
  color: var(--accent);
}

.sp-textarea {
  width: 100%;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 14.5px;
  line-height: 1.6;
  resize: vertical;
}

.sp-textarea:focus-visible {
  outline: 2px solid var(--ring-focus);
  border-color: var(--accent);
}

.sp-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sp-text-btn {
  padding: 0 10px;
  height: 32px;
  color: var(--text-muted);
  font-size: 12.5px;
  font-weight: 600;
}

.sp-text-btn:hover:not(:disabled) {
  color: var(--text-primary);
}

.sp-fb-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sp-fb-label {
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 600;
}

.sp-fb-acc {
  color: var(--accent);
  font-size: 12px;
  font-weight: 700;
}

.sp-answer-text {
  color: var(--text-primary);
  font-size: 15px;
  font-weight: 600;
  line-height: 1.6;
}

.sp-diff-wrap {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding-top: 8px;
  border-top: 1px solid var(--border-subtle);
}

.sp-fb-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding-top: 6px;
}

.sp-ai-error {
  flex-direction: row;
  align-items: center;
  justify-content: space-between;
  color: var(--sem-err);
  font-size: 13px;
}

.sp-ai-comment {
  color: var(--text-primary);
  font-size: 13.5px;
  line-height: 1.6;
}

.sp-ai-list {
  margin: 0;
  padding-left: 18px;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.sp-empty {
  align-items: center;
  justify-content: center;
  padding: 40px 20px;
  text-align: center;
}

.sp-empty__title {
  color: var(--text-secondary);
  font-size: 14px;
  font-weight: 600;
}

.sp-empty__actions {
  display: flex;
  gap: 8px;
}

/* 右侧纯色题单抽屉 */
.sp-drawer-layer {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: flex;
  justify-content: flex-end;
  background: rgba(9, 11, 16, 0.42);
}

.sp-drawer {
  display: flex;
  flex-direction: column;
  width: min(380px, 92vw);
  height: 100%;
  border-left: 1px solid var(--border-strong);
  background: var(--bg-canvas);
}

.sp-drawer__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 14px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-surface);
}

.sp-drawer__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 700;
}

.sp-drawer__search {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 10px 12px 6px;
  padding: 0 10px;
  height: 34px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-muted);
}

.sp-drawer__input {
  flex: 1 1 auto;
  min-width: 0;
  border: 0;
  background: transparent;
  color: var(--text-primary);
  font-size: 12.5px;
  outline: none;
}

.sp-drawer__body {
  flex: 1 1 auto;
  overflow-y: auto;
  padding: 6px 10px 18px;
}

.sp-group {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-bottom: 12px;
}

.sp-group__title {
  padding: 4px 6px;
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 700;
}

.sp-row {
  display: flex;
  align-items: center;
  gap: 7px;
  width: 100%;
  padding: 7px 8px;
  border-radius: 8px;
  color: var(--text-secondary);
  font-size: 12.5px;
  text-align: left;
}

.sp-row:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.sp-row.is-active {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.sp-row__num {
  flex: none;
  color: var(--text-faint);
  font-size: 11px;
}

.sp-row.is-active .sp-row__num {
  color: var(--accent);
}

.sp-row__text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sp-row__dot {
  flex: none;
  width: 7px;
  height: 7px;
  border: 1.5px solid var(--border-strong);
  border-radius: 999px;
}

.sp-row__dot.is-done {
  border-color: var(--sem-ok);
  background: var(--sem-ok);
}

.sp-drawer__empty {
  padding: 24px 8px;
  color: var(--text-muted);
  font-size: 12.5px;
  text-align: center;
}
</style>
