<script setup lang="ts">
/**
 * 题库听力「考试做题（粗听）」视图：
 * - 顶部返回 + 音频播放（支持进度拖拽与倍速）+ 边听边标重点句（-1200ms 延迟补偿）+ 一键切换「逐句精听」；
 * - 若 listening/*.md 包含 ## Questions，渲染全部雅思客观题（单选/多选/填空/匹配/地图题/判断）并调用后端秒级判分；
 * - 若暂未包含 ## Questions，提供 10 题模拟答题卡与速记区（可配合纸质/PDF 题目作答并随时标记重点句进精听池）。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  ArrowLeft,
  BookmarkPlus,
  CheckCircle2,
  Headphones,
  Info,
  LoaderCircle,
  RotateCcw,
  Send,
  XCircle,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import {
  gradeListeningMaterial,
  listListeningIntensiveQueue,
  markListeningIntensive,
  type IntensiveQueueItem,
} from '@/api/listening'
import { useAppStore } from '@/stores/app'
import type {
  BookListeningItem,
  ExamGradeResult,
  ParsedListeningQuestion,
  QuestionGradeItem,
} from '@/types/books'
import { errorMessage } from '@/utils/errors'

const props = defineProps<{
  item: BookListeningItem
}>()

const emit = defineEmits<{
  (e: 'back'): void
  (e: 'go-intensive', item: BookListeningItem): void
}>()

const app = useAppStore()
const audioEl = ref<HTMLAudioElement | null>(null)
const playbackRate = ref(1)
const rates = [0.75, 1, 1.25, 1.5]

const answers = ref<Record<string, string[]>>({})
const paperSheetAnswers = ref<Record<number, string>>({})
const examNotes = ref('')

const submitting = ref(false)
const gradeResult = ref<ExamGradeResult | null>(null)
const intensiveItems = ref<IntensiveQueueItem[]>([])
const marking = ref(false)

const hasQuestions = computed(() => props.item.questions.length > 0)

const gradeByKey = computed<Record<string, QuestionGradeItem>>(() => {
  const map: Record<string, QuestionGradeItem> = {}
  for (const g of gradeResult.value?.items ?? []) {
    map[g.questionKey] = g
  }
  return map
})

const answeredCount = computed(
  () =>
    props.item.questions.filter((q) => {
      const k = `q${q.seqIndex + 1}`
      return (answers.value[k] ?? []).some((s) => s.trim().length > 0)
    }).length,
)

const pendingMarkedCount = computed(
  () => intensiveItems.value.filter((i) => i.status === 'pending').length,
)

function qKey(q: ParsedListeningQuestion): string {
  return `q${q.seqIndex + 1}`
}

function qNumber(q: ParsedListeningQuestion): number {
  return q.questionNumber ?? q.seqIndex + 1
}

function shouldShowInstruction(index: number): boolean {
  const curr = props.item.questions[index]?.instructionMd?.trim()
  if (!curr) return false
  if (index === 0) return true
  return curr !== props.item.questions[index - 1]?.instructionMd?.trim()
}

function extractOptionCode(option: string): string {
  const m = option.trim().match(/^([A-Za-z0-9]{1,5})[.)]\s+/)
  return m && m[1] ? m[1] : option.trim()
}

function setSingle(key: string, val: string): void {
  if (gradeResult.value) return
  answers.value[key] = val.trim() ? [val] : []
}

function toggleMulti(key: string, code: string): void {
  if (gradeResult.value) return
  const set = new Set(answers.value[key] ?? [])
  if (set.has(code)) set.delete(code)
  else set.add(code)
  answers.value[key] = Array.from(set).sort()
}

function isSelected(key: string, opt: string): boolean {
  const code = extractOptionCode(opt)
  const arr = answers.value[key] ?? []
  return arr.includes(code) || arr.includes(opt)
}

function applyRate(r: number): void {
  playbackRate.value = r
  if (audioEl.value) audioEl.value.playbackRate = r
}

async function refreshIntensiveQueue(): Promise<void> {
  try {
    intensiveItems.value = await listListeningIntensiveQueue(props.item.id)
  } catch {
    intensiveItems.value = []
  }
}

async function handleMarkCurrentSentence(indexNudge = 0): Promise<void> {
  if (marking.value) return
  marking.value = true
  try {
    const ms = Math.round((audioEl.value?.currentTime ?? 0) * 1000)
    const marked = await markListeningIntensive(props.item.id, ms, indexNudge)
    await refreshIntensiveQueue()
    app.toast(
      'success',
      `已标记第 ${marked.seqIndex + 1} 句进精听池：「${marked.content.slice(0, 32)}…」`,
    )
  } catch (err) {
    app.toast('error', errorMessage(err, '标记重点句失败'))
  } finally {
    marking.value = false
  }
}

async function handleSubmit(): Promise<void> {
  if (!hasQuestions.value || submitting.value) return
  submitting.value = true
  try {
    const res = await gradeListeningMaterial(props.item.id, answers.value)
    gradeResult.value = res
    app.toast(
      'success',
      `交卷完成：答对 ${res.correctCount}/${res.totalCount} 题（预估 Band ${res.estimatedBand.toFixed(1)}）`,
    )
  } catch (err) {
    app.toast('error', errorMessage(err, '听力评分失败'))
  } finally {
    submitting.value = false
  }
}

function handleRetry(): void {
  gradeResult.value = null
  answers.value = {}
}

function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName.toLowerCase()
  return tag === 'input' || tag === 'textarea' || tag === 'select'
}

/** 粗听快捷键：M 标记当前播放句进入精听池（忽略输入框、修饰键与长按重复事件）。 */
function onGlobalKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.repeat) return
  if (event.ctrlKey || event.metaKey || event.altKey) return
  if (event.key.toLowerCase() !== 'm') return
  if (isTypingTarget(event.target)) return
  event.preventDefault()
  void handleMarkCurrentSentence(0)
}

onMounted(() => {
  void refreshIntensiveQueue()
  window.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
})
</script>

<template>
  <div class="lexam">
    <!-- 顶部栏 -->
    <header class="lexam-bar">
      <div class="lexam-bar__left">
        <button type="button" class="lexam-btn" @click="emit('back')">
          <ArrowLeft :size="15" />
          返回题库
        </button>
        <span class="lexam-tag">{{ item.unitLabel || 'Listening' }}</span>
        <h1 class="lexam-title font-editorial">{{ item.title }}</h1>
      </div>

      <div class="lexam-bar__right">
        <button
          type="button"
          class="lexam-btn"
          :disabled="marking"
          title="快捷键 M：自动按当前播放时间 -1.2 秒匹配完整句并加入精听池"
          @click="handleMarkCurrentSentence(0)"
        >
          <BookmarkPlus :size="14" />
          标当前句进精听 ({{ pendingMarkedCount }})
          <kbd class="lexam-kbd">M</kbd>
        </button>

        <button type="button" class="lexam-btn" @click="emit('go-intensive', item)">
          <Headphones :size="14" />
          切到逐句精听
        </button>

        <button
          v-if="hasQuestions && !gradeResult"
          type="button"
          class="lexam-btn lexam-btn--primary"
          :disabled="submitting"
          @click="handleSubmit"
        >
          <LoaderCircle v-if="submitting" :size="14" class="spin" />
          <Send v-else :size="14" />
          交卷评分 ({{ answeredCount }}/{{ item.questions.length }})
        </button>
        <button
          v-else-if="hasQuestions && gradeResult"
          type="button"
          class="lexam-btn"
          @click="handleRetry"
        >
          <RotateCcw :size="14" />
          重新作答
        </button>
      </div>
    </header>

    <!-- 音频播放器（支持拖拽与倍速） -->
    <section class="lexam-audio-card">
      <audio ref="audioEl" class="lexam-audio" :src="toAudioUrl(item.audioPath)" controls />
      <div class="lexam-audio-tools">
        <div class="rate-group" role="group" aria-label="倍速">
          <button
            v-for="r in rates"
            :key="r"
            type="button"
            class="rate-pill tabular-nums"
            :class="{ 'is-active': playbackRate === r }"
            @click="applyRate(r)"
          >
            {{ r }}×
          </button>
        </div>
        <button
          type="button"
          class="nudge-btn"
          :disabled="marking"
          @click="handleMarkCurrentSentence(-1)"
        >
          反应慢了？改标上一句
        </button>
        <span class="shortcut-hint">
          <kbd class="lexam-kbd">M</kbd>
          标记当前句进精听（输入框内不触发）
        </span>
      </div>
    </section>

    <!-- 成绩横幅 -->
    <section v-if="gradeResult" class="grade-banner">
      <div class="grade-stat">
        <span>答对题数</span>
        <strong class="tabular-nums"
          >{{ gradeResult.correctCount }} / {{ gradeResult.totalCount }}</strong
        >
      </div>
      <div class="grade-stat">
        <span>正确率</span>
        <strong class="tabular-nums">{{ gradeResult.scorePercent.toFixed(1) }}%</strong>
      </div>
      <div class="grade-stat grade-stat--accent">
        <span>预估雅思听力分</span>
        <strong class="tabular-nums">Band {{ gradeResult.estimatedBand.toFixed(1) }}</strong>
      </div>
      <button
        type="button"
        class="lexam-btn lexam-btn--primary"
        @click="emit('go-intensive', item)"
      >
        <Headphones :size="14" />
        立即精听本篇{{ pendingMarkedCount > 0 ? `（含 ${pendingMarkedCount} 句重点）` : '' }}
      </button>
    </section>

    <!-- 主作答区 -->
    <div class="lexam-body scroll-soft">
      <!-- A. 已配置客观题 -->
      <div v-if="hasQuestions" class="q-list">
        <div v-for="(q, idx) in item.questions" :key="q.seqIndex" class="q-block">
          <div v-if="shouldShowInstruction(idx)" class="q-inst">{{ q.instructionMd }}</div>
          <div
            class="q-card"
            :class="{
              'is-ok': gradeByKey[qKey(q)]?.isCorrect === true,
              'is-bad': gradeByKey[qKey(q)]?.isCorrect === false,
            }"
          >
            <div class="q-head">
              <span class="q-num tabular-nums">Q{{ qNumber(q) }}</span>
              <p class="q-prompt">{{ q.promptMd }}</p>
            </div>

            <img
              v-if="q.imageRelPath"
              class="q-map-img"
              :src="toAudioUrl(q.imageRelPath)"
              :alt="`Q${qNumber(q)} 配图`"
            />

            <div v-if="q.questionType === 'tfng'" class="pill-row">
              <button
                v-for="opt in ['TRUE', 'FALSE', 'NOT GIVEN']"
                :key="opt"
                type="button"
                class="pill-opt"
                :class="{ 'is-selected': isSelected(qKey(q), opt) }"
                :disabled="Boolean(gradeResult)"
                @click="setSingle(qKey(q), opt)"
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
                :class="{ 'is-selected': isSelected(qKey(q), opt) }"
                :disabled="Boolean(gradeResult)"
                @click="setSingle(qKey(q), opt)"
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
                :class="{ 'is-selected': isSelected(qKey(q), opt) }"
                :disabled="Boolean(gradeResult)"
                @click="toggleMulti(qKey(q), extractOptionCode(opt))"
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
                  { 'is-selected': isSelected(qKey(q), opt) },
                ]"
                :disabled="Boolean(gradeResult)"
                @click="setSingle(qKey(q), extractOptionCode(opt))"
              >
                {{ opt }}
              </button>
            </div>

            <input
              v-else
              type="text"
              class="blank-input"
              :value="answers[qKey(q)]?.[0] ?? ''"
              :disabled="Boolean(gradeResult)"
              placeholder="输入听力答案…"
              @input="setSingle(qKey(q), ($event.target as HTMLInputElement).value)"
            />

            <div v-if="gradeByKey[qKey(q)]" class="q-feedback">
              <span :class="gradeByKey[qKey(q)]?.isCorrect ? 'txt-ok' : 'txt-bad'">
                <CheckCircle2 v-if="gradeByKey[qKey(q)]?.isCorrect" :size="14" />
                <XCircle v-else :size="14" />
                标准答案：{{ gradeByKey[qKey(q)]?.expectedDisplay }}
              </span>
              <p v-if="q.explanationMd">{{ q.explanationMd }}</p>
            </div>
          </div>
        </div>
      </div>

      <!-- B. 该篇 listening/*.md 尚未写入 ## Questions 时的答题卡兜底 -->
      <div v-else class="sheet-fallback">
        <div class="info-banner">
          <Info :size="16" />
          <div>
            <strong>本篇听力原文件暂未包含 <code>## Questions</code> 题目与选项</strong>
            <p>
              当前题库包（如《剑桥雅思 20》的
              <code>listening/*.md</code>）仅带音频与字幕。你可以直接用下方 10 题答题卡配合纸质/PDF
              题目做题并随时标记重点句；在 <code>listening/*.md</code> 中补充
              <code>## Questions</code> YAML 并重新导入后，这里会自动显示完整选项与即时判分。
            </p>
          </div>
        </div>

        <div class="sheet-grid">
          <label v-for="n in 10" :key="n" class="sheet-slot">
            <span class="q-num tabular-nums">Q{{ n }}</span>
            <input
              v-model="paperSheetAnswers[n]"
              type="text"
              class="blank-input"
              :placeholder="`第 ${n} 题答案…`"
            />
          </label>
        </div>

        <div class="notes-wrap">
          <label for="lexam-notes">听力速记草稿</label>
          <textarea
            id="lexam-notes"
            v-model="examNotes"
            rows="6"
            placeholder="边听边记关键词、时间、地点或同义替换…"
          />
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.lexam {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  gap: 10px;
}

.lexam-bar {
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

.lexam-bar__left,
.lexam-bar__right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.lexam-tag {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.lexam-title {
  margin: 0;
  font-size: 16px;
}

.lexam-btn {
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

.lexam-btn--primary {
  border-color: transparent;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.lexam-audio-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  flex: none;
}

.lexam-audio {
  width: 100%;
}

.lexam-audio-tools {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.rate-group {
  display: flex;
  gap: 4px;
}

.rate-pill {
  height: 24px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.rate-pill.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.nudge-btn {
  font-size: 11.5px;
  color: var(--text-muted);
  text-decoration: underline;
}

.nudge-btn:hover {
  color: var(--accent);
}

.lexam-kbd {
  display: inline-block;
  min-width: 18px;
  margin-left: 2px;
  padding: 1px 5px;
  border: 1px solid var(--border-subtle);
  border-bottom-width: 2px;
  border-radius: 5px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-family: inherit;
  font-size: 10px;
  font-weight: 700;
  line-height: 1.4;
  text-align: center;
}

.shortcut-hint {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.4;
}

.shortcut-hint .lexam-kbd {
  margin-left: 0;
}

.grade-banner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  flex: none;
}

.grade-stat {
  display: flex;
  flex-direction: column;
}

.grade-stat span {
  font-size: 11px;
  color: var(--text-muted);
}

.grade-stat strong {
  font-size: 17px;
}

.grade-stat--accent strong {
  color: var(--accent);
}

.lexam-body {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

.q-list,
.sheet-fallback {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.q-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.q-inst {
  padding: 10px 12px;
  border-left: 3px solid var(--accent);
  border-radius: 8px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12.5px;
}

.q-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
  padding: 13px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-canvas);
}

.q-card.is-ok {
  border-color: rgba(16, 185, 129, 0.5);
}

.q-card.is-bad {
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
  border-radius: 7px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.q-prompt {
  margin: 0;
  font-size: 13.5px;
  line-height: 1.6;
}

.q-map-img {
  max-width: 100%;
  max-height: 320px;
  object-fit: contain;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: #ffffff;
  padding: 6px;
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
  padding: 9px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
  font-size: 12.5px;
  text-align: left;
}

.opt-card.is-selected {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.blank-input {
  width: 100%;
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13px;
}

.q-feedback {
  padding-top: 6px;
  border-top: 1px dashed var(--border-subtle);
  font-size: 12px;
}

.q-feedback p {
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

.info-banner {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--accent-border);
  border-radius: 14px;
  background: var(--accent-soft);
  color: var(--text-primary);
  font-size: 12.5px;
  line-height: 1.6;
}

.info-banner svg {
  flex: none;
  margin-top: 2px;
  color: var(--accent);
}

.info-banner p {
  margin: 4px 0 0;
  color: var(--text-secondary);
}

.sheet-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 10px;
}

.sheet-slot {
  display: flex;
  align-items: center;
  gap: 8px;
}

.notes-wrap {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.notes-wrap label {
  font-size: 12px;
  font-weight: 700;
  color: var(--text-secondary);
}

.notes-wrap textarea {
  width: 100%;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.65;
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
