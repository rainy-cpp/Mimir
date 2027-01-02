<script setup lang="ts">
/**
 * 模考大厅（#/mock）：
 * - 闪退/异常重启恢复检测（按墙上时钟续考或展示自动超时结算结果）；
 * - 考前配置：选择题库与套题（如《剑桥雅思 20 · Test 1》），切换「全真模考 / 自定义模考」；
 * - 历史模考记录与估分回看。
 */
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  AlertTriangle,
  BookOpen,
  Clock,
  Headphones,
  History,
  LoaderCircle,
  Lock,
  PenLine,
  Play,
  RotateCcw,
  ShieldCheck,
  SlidersHorizontal,
} from 'lucide-vue-next'
import PageHeader from '@/components/PageHeader.vue'
import { getBookDetail, getReadingPassage } from '@/api/books'
import { listMockExams, recoverMockExams, startMockExam } from '@/api/mock'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import type {
  BookDetail,
  BookListeningItem,
  BookWritingTask,
  ReadingPassageDetail,
} from '@/types/books'
import type { MockExamConfig, MockRecoveryStatus, MockSessionRecord } from '@/types/mock'
import { errorMessage } from '@/utils/errors'
import MockExamRunner from './MockExamRunner.vue'

interface ActiveExamState {
  session: MockSessionRecord
  enforcedConfig: MockExamConfig
  initialRemainingSec: number
  testGroup: string
  listeningItems: BookListeningItem[]
  readingDetails: ReadingPassageDetail[]
  writingTasks: BookWritingTask[]
  initialDraft: {
    bookId: string | null
    testGroup: string
    readingAnswers: Record<string, string[]>
    writingTexts: Record<string, string>
    listeningNotes: string
  } | null
}

const app = useAppStore()
const booksStore = useBooksStore()

const selectedBookId = ref<string>('')
const selectedBookDetail = ref<BookDetail | null>(null)
const selectedTestGroup = ref<string>('Test 1')

const isStrict = ref(true)
const selectedSections = ref<string[]>(['reading', 'writing'])
const customMinutes = ref(120)
const allowPause = ref(true)
const allowLookup = ref(false)
const allowCopilot = ref(false)

const starting = ref(false)
const loadingHistory = ref(false)
const history = ref<MockSessionRecord[]>([])
const recoveries = ref<MockRecoveryStatus[]>([])
const activeExam = ref<ActiveExamState | null>(null)

const HUB_POLL_INTERVAL_MS = 3000
const HUB_MAX_POLLS = 40
let hubPollTimer: number | null = null
let hubPollAttempts = 0
let hubDisposed = false

function extractTestGroup(unitLabel: string): string {
  const match = unitLabel.match(/^(Test\s+\d+|Unit\s+\d+)/i)
  if (match && match[1]) return match[1]
  return unitLabel.split(/\s*[-–·]\s*/)[0]?.trim() || 'Test 1'
}

const testGroups = computed<string[]>(() => {
  const det = selectedBookDetail.value
  if (!det) return []
  const set = new Set<string>()
  for (const item of [...det.listening, ...det.reading, ...det.writingTasks]) {
    if (item.unitLabel) set.add(extractTestGroup(item.unitLabel))
  }
  return Array.from(set)
})

const testListening = computed(() =>
  (selectedBookDetail.value?.listening ?? []).filter(
    (i) => extractTestGroup(i.unitLabel) === selectedTestGroup.value,
  ),
)
const testReading = computed(() =>
  (selectedBookDetail.value?.reading ?? []).filter(
    (i) => extractTestGroup(i.unitLabel) === selectedTestGroup.value,
  ),
)
const testWriting = computed(() =>
  (selectedBookDetail.value?.writingTasks ?? []).filter(
    (i) => extractTestGroup(i.unitLabel) === selectedTestGroup.value,
  ),
)
const totalReadingQuestions = computed(() =>
  testReading.value.reduce((acc, item) => acc + item.questionCount, 0),
)

const standardMinutes = computed(() => {
  let min = 0
  for (const sec of selectedSections.value) {
    if (sec === 'listening') min += 32
    else if (sec === 'reading') min += 60
    else if (sec === 'writing') min += 60
  }
  return Math.max(5, min)
})

const resumableRecoveries = computed(() => recoveries.value.filter((r) => r.action === 'resumable'))
const timedOutRecoveries = computed(() =>
  recoveries.value.filter((r) => r.action === 'auto_timed_out'),
)
/** 历史记录 / 超时恢复会话中写作仍在后台评分的场次。 */
const pendingWritingHistory = computed(() =>
  history.value.filter((item) => item.writingGradeStatus === 'pending'),
)
const pendingWritingInTimedOut = computed(() =>
  timedOutRecoveries.value.filter((rec) => rec.session?.writingGradeStatus === 'pending'),
)

function stopHubPolling(): void {
  if (hubPollTimer !== null) {
    window.clearInterval(hubPollTimer)
    hubPollTimer = null
  }
}

/** 历史记录仍存在 pending 写作评分时，每 3 秒轻量刷新一次列表（最多 40 次），全部完成即停。 */
function scheduleHubPolling(reset = true): void {
  if (hubDisposed) return
  if (pendingWritingHistory.value.length === 0) {
    stopHubPolling()
    return
  }
  if (hubPollTimer !== null) {
    if (reset) hubPollAttempts = 0
    return
  }
  hubPollAttempts = 0
  hubPollTimer = window.setInterval(async () => {
    hubPollAttempts += 1
    if (hubPollAttempts > HUB_MAX_POLLS) {
      stopHubPolling()
      return
    }
    try {
      const list = await listMockExams(30)
      if (hubDisposed) return
      history.value = list
      recoveries.value = recoveries.value.map((rec) => {
        const latest = list.find((item) => item.id === rec.sessionId)
        return latest ? { ...rec, session: latest } : rec
      })
      if (pendingWritingHistory.value.length === 0) stopHubPolling()
    } catch {
      /* 后台轮询失败静默，下次再试 */
    }
  }, HUB_POLL_INTERVAL_MS)
}

function toggleSection(sec: string): void {
  const set = new Set(selectedSections.value)
  if (set.has(sec)) {
    if (set.size === 1) return
    set.delete(sec)
  } else {
    set.add(sec)
  }
  const order = ['listening', 'reading', 'writing']
  selectedSections.value = order.filter((s) => set.has(s))
  customMinutes.value = standardMinutes.value
}

async function loadSelectedBookDetail(): Promise<void> {
  if (!selectedBookId.value) {
    selectedBookDetail.value = null
    return
  }
  try {
    selectedBookDetail.value = await getBookDetail(selectedBookId.value)
    if (testGroups.value.length > 0 && !testGroups.value.includes(selectedTestGroup.value)) {
      selectedTestGroup.value = testGroups.value[0]!
    }
  } catch (err) {
    app.toast('error', errorMessage(err, '读取题库详情失败'))
  }
}

async function loadLobby(): Promise<void> {
  loadingHistory.value = true
  try {
    await booksStore.loadBooks()
    if (!selectedBookId.value && booksStore.books.length > 0) {
      selectedBookId.value = booksStore.activeBookId ?? booksStore.books[0]!.id
      await loadSelectedBookDetail()
    }
    const [rec, list] = await Promise.all([recoverMockExams(), listMockExams(30)])
    recoveries.value = rec
    history.value = list
    scheduleHubPolling()
  } catch (err) {
    app.toast('error', errorMessage(err, '加载模考大厅失败'))
  } finally {
    loadingHistory.value = false
  }
}

async function buildSectionAssets(bookId: string | null, testGroup: string) {
  if (!bookId) {
    return { listeningItems: [], readingDetails: [], writingTasks: [] }
  }
  const detail =
    selectedBookDetail.value?.book.id === bookId
      ? selectedBookDetail.value
      : await getBookDetail(bookId)
  const listeningItems = detail.listening.filter((i) => extractTestGroup(i.unitLabel) === testGroup)
  const readingMeta = detail.reading.filter((i) => extractTestGroup(i.unitLabel) === testGroup)
  const readingDetails = await Promise.all(readingMeta.map((p) => getReadingPassage(p.id)))
  const writingTasks = detail.writingTasks.filter(
    (i) => extractTestGroup(i.unitLabel) === testGroup,
  )
  return { listeningItems, readingDetails, writingTasks }
}

async function handleStartExam(): Promise<void> {
  if (starting.value || !selectedBookDetail.value) return
  starting.value = true
  try {
    const durationLimitSec = (isStrict.value ? standardMinutes.value : customMinutes.value) * 60
    const bookTitle = selectedBookDetail.value.book.title
    const config: MockExamConfig = {
      bookId: selectedBookDetail.value.book.id,
      title: `${bookTitle} · ${selectedTestGroup.value}`,
      isStrict: isStrict.value,
      allowPause: isStrict.value ? false : allowPause.value,
      allowLookup: isStrict.value ? false : allowLookup.value,
      allowCopilot: isStrict.value ? false : allowCopilot.value,
      showAnnotations: false,
      durationLimitSec,
      sections: [...selectedSections.value],
    }

    const [started, assets] = await Promise.all([
      startMockExam(config),
      buildSectionAssets(config.bookId, selectedTestGroup.value),
    ])

    activeExam.value = {
      session: started.session,
      enforcedConfig: started.enforcedConfig,
      initialRemainingSec: started.enforcedConfig.durationLimitSec,
      testGroup: selectedTestGroup.value,
      ...assets,
      initialDraft: null,
    }
  } catch (err) {
    app.toast('error', errorMessage(err, '启动模拟考失败'))
  } finally {
    starting.value = false
  }
}

async function handleResumeRecovery(rec: MockRecoveryStatus): Promise<void> {
  starting.value = true
  try {
    const enforcedConfig: MockExamConfig = JSON.parse(rec.session.configSnapshotJson)
    const parsedDraft = rec.session.draftJson ? JSON.parse(rec.session.draftJson) : null
    const testGroup = parsedDraft?.testGroup ?? 'Test 1'
    const assets = await buildSectionAssets(rec.session.bookId, testGroup)

    activeExam.value = {
      session: rec.session,
      enforcedConfig,
      initialRemainingSec: rec.remainingSec,
      testGroup,
      ...assets,
      initialDraft: parsedDraft,
    }
  } catch (err) {
    app.toast('error', errorMessage(err, '恢复模拟考失败'))
  } finally {
    starting.value = false
  }
}

function handleExamFinished(): void {
  activeExam.value = null
  void loadLobby()
}

function formatDate(ms: number): string {
  return new Date(ms).toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

function endReasonLabel(reason: string | null, status: string): string {
  if (status === 'in_progress') return '进行中'
  if (reason === 'Completed') return '正常交卷'
  if (reason === 'Timeout') return '超时自动交卷'
  if (reason === 'EarlyExit') return '提前退出'
  return status
}

watch(selectedBookId, () => {
  void loadSelectedBookDetail()
})

onMounted(() => {
  void loadLobby()
})

onBeforeUnmount(() => {
  hubDisposed = true
  stopHubPolling()
})
</script>

<template>
  <MockExamRunner
    v-if="activeExam"
    :session="activeExam.session"
    :enforced-config="activeExam.enforcedConfig"
    :initial-remaining-sec="activeExam.initialRemainingSec"
    :test-group="activeExam.testGroup"
    :listening-items="activeExam.listeningItems"
    :reading-details="activeExam.readingDetails"
    :writing-tasks="activeExam.writingTasks"
    :initial-draft="activeExam.initialDraft"
    @finished="handleExamFinished"
  />

  <div v-else class="mock-hub">
    <PageHeader
      eyebrow=""
      title="雅思模拟考"
      subtitle="全真机考锁定与自定义模考，按真实墙上时钟计时、自动防崩恢复。"
    />

    <!-- 异常中断恢复提醒 -->
    <section v-if="resumableRecoveries.length > 0" class="recovery-card">
      <div class="recovery-card__head">
        <AlertTriangle :size="16" />
        <strong>检测到未结算的模拟考会话，可扣时续考</strong>
      </div>
      <div v-for="rec in resumableRecoveries" :key="rec.sessionId" class="recovery-row">
        <div>
          <b>{{ rec.title }}</b>
          <span class="recovery-meta tabular-nums">
            · {{ rec.isStrict ? '全真模式' : '自定义' }} · 剩余
            {{ Math.ceil(rec.remainingSec / 60) }} 分钟
          </span>
        </div>
        <button
          type="button"
          class="primary-btn"
          :disabled="starting"
          @click="handleResumeRecovery(rec)"
        >
          <RotateCcw :size="14" />
          继续模考
        </button>
      </div>
    </section>

    <section v-if="timedOutRecoveries.length > 0" class="notice-card">
      已按真实墙上时钟自动结算
      {{ timedOutRecoveries.length }} 场超时未完成的模考，成绩已归档到下方历史记录。
      <template v-if="pendingWritingInTimedOut.length > 0">
        其中 {{ pendingWritingInTimedOut.length }}
        场写作仍在后台异步评分，完成后会自动刷新状态。
      </template>
    </section>

    <!-- 考前配置卡片 -->
    <section class="config-card">
      <div class="preset-switch" role="tablist" aria-label="模考模式预设">
        <button
          type="button"
          role="tab"
          class="preset-btn"
          :class="{ 'is-active': isStrict }"
          :aria-selected="isStrict"
          @click="isStrict = true"
        >
          <ShieldCheck :size="18" />
          <div>
            <strong>全真模考模式（Strict）</strong>
            <p>后端强制锁定：禁止暂停、禁用划词、关闭 Copilot、标准机考限时</p>
          </div>
        </button>

        <button
          type="button"
          role="tab"
          class="preset-btn"
          :class="{ 'is-active': !isStrict }"
          :aria-selected="!isStrict"
          @click="isStrict = false"
        >
          <SlidersHorizontal :size="18" />
          <div>
            <strong>自定义模考模式（Custom）</strong>
            <p>自由组合科目与倒计时，可按需开启暂停、划词或 Copilot 辅助</p>
          </div>
        </button>
      </div>

      <div class="config-grid">
        <div class="field">
          <label for="mock-book-select">选择题库书本</label>
          <select id="mock-book-select" v-model="selectedBookId" class="select-input">
            <option v-for="book in booksStore.books" :key="book.id" :value="book.id">
              {{ book.title }}
            </option>
          </select>
        </div>

        <div class="field">
          <label>选择套题（Test）</label>
          <div class="pill-group">
            <button
              v-for="grp in testGroups"
              :key="grp"
              type="button"
              class="pill"
              :class="{ 'is-active': selectedTestGroup === grp }"
              @click="selectedTestGroup = grp"
            >
              {{ grp }}
            </button>
          </div>
        </div>

        <div class="field">
          <label>包含科目</label>
          <div class="pill-group">
            <button
              type="button"
              class="pill"
              :class="{ 'is-active': selectedSections.includes('listening') }"
              @click="toggleSection('listening')"
            >
              <Headphones :size="13" />
              听力 ({{ testListening.length }} Part)
            </button>
            <button
              type="button"
              class="pill"
              :class="{ 'is-active': selectedSections.includes('reading') }"
              @click="toggleSection('reading')"
            >
              <BookOpen :size="13" />
              阅读 ({{ testReading.length }} 篇 / {{ totalReadingQuestions }} 题)
            </button>
            <button
              type="button"
              class="pill"
              :class="{ 'is-active': selectedSections.includes('writing') }"
              @click="toggleSection('writing')"
            >
              <PenLine :size="13" />
              写作 ({{ testWriting.length }} 题)
            </button>
          </div>
        </div>

        <div class="field">
          <label>考试时长与辅助权限</label>
          <div v-if="isStrict" class="strict-locks">
            <span><Clock :size="13" /> 标准总时长：{{ standardMinutes }} 分钟</span>
            <span><Lock :size="13" /> 禁用暂停 / 划词 / Copilot / 批注</span>
          </div>
          <div v-else class="custom-opts">
            <label class="inline-opt">
              时长（分钟）
              <input
                v-model.number="customMinutes"
                type="number"
                min="5"
                max="240"
                class="num-input"
              />
            </label>
            <label class="inline-opt">
              <input v-model="allowPause" type="checkbox" /> 允许暂停
            </label>
            <label class="inline-opt">
              <input v-model="allowLookup" type="checkbox" /> 允许划词查词
            </label>
            <label class="inline-opt">
              <input v-model="allowCopilot" type="checkbox" /> 允许 Copilot
            </label>
          </div>
        </div>
      </div>

      <div class="config-foot">
        <p class="config-hint">未导入题库？可先前往左侧「题库」导入真题文件夹。</p>
        <button
          type="button"
          class="primary-btn primary-btn--lg"
          :disabled="starting || !selectedBookDetail"
          @click="handleStartExam"
        >
          <LoaderCircle v-if="starting" :size="16" class="spin" />
          <Play v-else :size="16" />
          {{ starting ? '正在准备考场…' : '开始模拟考' }}
        </button>
      </div>
    </section>

    <!-- 历史模考记录 -->
    <section class="history-card">
      <div class="history-head">
        <h2>
          <History :size="16" />
          历史模考记录
        </h2>
        <span class="tabular-nums">{{ history.length }} 场</span>
      </div>

      <div v-if="loadingHistory" class="history-empty">
        <LoaderCircle :size="18" class="spin" />
        加载中…
      </div>
      <div v-else-if="history.length === 0" class="history-empty">
        还没有模拟考记录，配置好套题后即可开始第一场全真模考。
      </div>
      <div v-else class="history-list">
        <article v-for="item in history" :key="item.id" class="history-row">
          <div class="history-row__main">
            <span class="tag" :class="item.isStrict ? 'tag--strict' : 'tag--custom'">
              {{ item.isStrict ? '全真' : '自定义' }}
            </span>
            <strong>{{ item.title }}</strong>
            <span class="history-status">{{ endReasonLabel(item.endReason, item.status) }}</span>
          </div>
          <div class="history-row__stats tabular-nums">
            <span v-if="item.objectiveScore !== null">
              客观题 {{ item.objectiveScore.toFixed(1) }}%
            </span>
            <span v-if="item.estimatedBand !== null" class="band-chip">
              Band {{ item.estimatedBand.toFixed(1) }}
            </span>
            <span
              v-if="item.writingGradeStatus === 'pending'"
              class="writing-chip writing-chip--pending"
              title="写作 AI 评分在后台异步进行，完成后会自动更新"
            >
              <LoaderCircle :size="10" :stroke-width="2" class="spin" aria-hidden="true" />
              写作评分中
            </span>
            <span
              v-else-if="item.writingGradeStatus === 'completed'"
              class="writing-chip"
              title="写作 AI 评分已完成，可在结果页查看反馈"
            >
              写作评分已完成
            </span>
            <span class="date-txt">{{ formatDate(item.startedAtMs) }}</span>
          </div>
        </article>
      </div>
    </section>
  </div>
</template>

<style scoped>
.mock-hub {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding-bottom: 32px;
}

.recovery-card {
  padding: 14px 16px;
  border: 1px solid rgba(245, 158, 11, 0.45);
  border-radius: 16px;
  background: rgba(245, 158, 11, 0.08);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.recovery-card__head {
  display: flex;
  align-items: center;
  gap: 6px;
  color: #b45309;
  font-size: 13px;
}

.recovery-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  font-size: 13px;
}

.recovery-meta {
  color: var(--text-secondary);
}

.notice-card {
  padding: 11px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  font-size: 12.5px;
  color: var(--text-secondary);
}

.config-card,
.history-card {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 18px 20px;
  border: 1px solid var(--border-subtle);
  border-radius: 20px;
  background: var(--bg-surface);
}

.preset-switch {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 10px;
}

.preset-btn {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 13px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  text-align: left;
}

.preset-btn strong {
  display: block;
  font-size: 14px;
  margin-bottom: 3px;
}

.preset-btn p {
  margin: 0;
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.5;
}

.preset-btn.is-active {
  border-color: transparent;
  background: var(--hero-bg);
  color: #ffffff;
}

.preset-btn.is-active p {
  color: rgba(247, 242, 232, 0.72);
}

.config-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 14px;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.field > label {
  font-size: 12px;
  font-weight: 700;
  color: var(--text-secondary);
}

.select-input {
  height: 36px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 13px;
}

.pill-group {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 32px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.pill.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.strict-locks {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bg-subtle);
  font-size: 12px;
  color: var(--text-secondary);
}

.strict-locks span {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.custom-opts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  font-size: 12.5px;
  color: var(--text-secondary);
}

.inline-opt {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.num-input {
  width: 66px;
  height: 30px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
}

.config-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 10px;
  border-top: 1px solid var(--border-subtle);
}

.config-hint {
  margin: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.primary-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 34px;
  padding: 0 14px;
  border-radius: 999px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 12.5px;
  font-weight: 600;
}

.primary-btn--lg {
  height: 40px;
  padding: 0 20px;
  font-size: 13.5px;
}

.primary-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.history-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.history-head h2 {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0;
  font-size: 15px;
}

.history-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 28px;
  color: var(--text-muted);
  font-size: 13px;
}

.history-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.history-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 11px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.history-row__main {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}

.tag {
  padding: 2px 7px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 700;
}

.tag--strict {
  background: rgba(225, 29, 72, 0.12);
  color: #be123c;
}

.tag--custom {
  background: var(--accent-soft);
  color: var(--accent);
}

.history-status {
  font-size: 11.5px;
  color: var(--text-muted);
}

.history-row__stats {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 12px;
  color: var(--text-secondary);
}

.band-chip {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 700;
}

.writing-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border-radius: 999px;
  background: rgba(16, 185, 129, 0.12);
  color: #047857;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.writing-chip--pending {
  background: rgba(245, 158, 11, 0.16);
  color: #b45309;
}

.writing-chip svg {
  flex: none;
}

.date-txt {
  color: var(--text-muted);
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
