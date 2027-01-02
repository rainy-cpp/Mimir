<script setup lang="ts">
/**
 * 今日学习计划引擎卡片（Mimir v2.0+）：
 * - 时间预算滑块（15–180 分钟，拖动实时重算今日计划块）
 * - 三档复习强度预设（轻松维持 / 标准备考 / 考前强化）+ 自定义微调
 * - 主动请假保护（休假模式，冻结连击且不篡改 FSRS 到期时间戳）
 * - 断更平滑恢复三选一（温和恢复 / 快速追平 / 轻装重开）
 * - 点击计划块直达对应学习模块；零毛玻璃、纯色扁平、shallowRef 优化。
 */
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  AlertTriangle,
  ArrowRight,
  CalendarClock,
  Check,
  Clock3,
  LoaderCircle,
  PauseCircle,
  PlayCircle,
  SlidersHorizontal,
  Sparkles,
} from 'lucide-vue-next'
import {
  applyCatchupRescueOnly,
  generateDailyStudyPlan,
  getStudyPreferences,
  saveStudyPreferences,
} from '@/api/review'
import { useAppStore } from '@/stores/app'
import { useStudyPlanStore } from '@/stores/studyPlan'
import type { RouteName } from '@/router'
import type {
  CatchupStrategy,
  DailyPlan,
  DailyPlanBlock,
  IntensityPreset,
  StudyPreferences,
} from '@/types/analytics'
import { errorMessage } from '@/utils/errors'

const props = withDefaults(
  defineProps<{
    compact?: boolean
  }>(),
  { compact: false },
)

const emit = defineEmits<{
  openAnki: []
  navigate: [route: RouteName]
  planUpdated: []
}>()

const app = useAppStore()
const studyPlan = useStudyPlanStore()

const PRESETS: Array<{
  value: IntensityPreset
  label: string
  hint: string
  reviewCap: number
  newCap: number
  retention: number
}> = [
  {
    value: 'light',
    label: '轻松维持',
    hint: '保留率 0.85 · 上限 40 词',
    reviewCap: 40,
    newCap: 10,
    retention: 0.85,
  },
  {
    value: 'balanced',
    label: '标准备考',
    hint: '保留率 0.89 · 上限 80 词',
    reviewCap: 80,
    newCap: 20,
    retention: 0.89,
  },
  {
    value: 'intensive',
    label: '考前强化',
    hint: '保留率 0.93 · 间隔 ≤14天',
    reviewCap: 120,
    newCap: 15,
    retention: 0.93,
  },
  {
    value: 'custom',
    label: '自定义',
    hint: '手动微调保留率与上限',
    reviewCap: 80,
    newCap: 20,
    retention: 0.89,
  },
]

const STAGE_LABELS: Record<string, { label: string; tone: string }> = {
  foundation: { label: '夯实期', tone: 'neutral' },
  improvement: { label: '提分期', tone: 'accent' },
  sprint: { label: '考前冲刺期', tone: 'warn' },
}

const CATEGORY_LABELS: Record<string, string> = {
  retention: '守成复习',
  weakness: '攻坚提分',
  new_input: '新输入',
}

const prefs = ref<StudyPreferences>({
  intensity: 'balanced',
  dailyBudgetMin: 60,
  dailyReviewCap: 80,
  dailyNewCap: 20,
  catchupSpreadDays: 5,
  pauseUntilTsMs: null,
  customTargetRetention: 0.89,
  customMaxIntervalDays: null,
})

const budgetSlider = ref(60)
const activeCatchup = ref<CatchupStrategy>('gentle')
const plan = shallowRef<DailyPlan | null>(null)
const loading = ref(false)
const saving = ref(false)
const rescuing = ref(false)
const error = ref('')

const showVacationPicker = ref(false)
const vacationDays = ref(3)
const showCustomPanel = ref(false)

let recalcTimer: ReturnType<typeof setTimeout> | null = null
let planSeq = 0

const examDateMs = computed<number | null>(() => {
  const raw = studyPlan.plan.examDate
  if (!raw) return null
  const parsed = Date.parse(`${raw}T23:59:59`)
  return Number.isFinite(parsed) ? parsed : null
})

const stageMeta = computed(() => {
  const st = plan.value?.stage ?? 'foundation'
  return STAGE_LABELS[st] ?? STAGE_LABELS.foundation!
})

const pauseUntilLabel = computed(() => {
  const ts = plan.value?.pauseUntilTsMs ?? prefs.value.pauseUntilTsMs
  if (!ts || ts <= Date.now()) return ''
  const d = new Date(ts)
  const m = String(d.getMonth() + 1).padStart(2, '0')
  const day = String(d.getDate()).padStart(2, '0')
  return `${d.getFullYear()}-${m}-${day}`
})

async function fetchPlan(budgetOverride?: number): Promise<void> {
  const seq = ++planSeq
  loading.value = true
  error.value = ''
  try {
    const result = await generateDailyStudyPlan({
      budgetOverrideMin: budgetOverride ?? budgetSlider.value,
      examDateMs: examDateMs.value,
      catchupStrategy: activeCatchup.value,
    })
    if (seq !== planSeq) return
    plan.value = result
  } catch (err) {
    if (seq !== planSeq) return
    error.value = errorMessage(err, '生成今日学习计划失败')
  } finally {
    if (seq === planSeq) loading.value = false
  }
}

async function initLoad(): Promise<void> {
  try {
    const loaded = await getStudyPreferences()
    prefs.value = loaded
    budgetSlider.value = loaded.dailyBudgetMin
    showCustomPanel.value = loaded.intensity === 'custom'
  } catch {
    /* 使用默认配置继续生成计划 */
  }
  await fetchPlan(budgetSlider.value)
}

async function persistPreferences(next: StudyPreferences, toastMsg?: string): Promise<void> {
  saving.value = true
  try {
    const saved = await saveStudyPreferences(next)
    prefs.value = saved
    budgetSlider.value = saved.dailyBudgetMin
    if (toastMsg) app.toast('success', toastMsg)
    await fetchPlan(saved.dailyBudgetMin)
    emit('planUpdated')
  } catch (err) {
    app.toast('error', errorMessage(err, '保存复习配置失败'))
  } finally {
    saving.value = false
  }
}

function onBudgetInput(event: Event): void {
  const val = Number((event.target as HTMLInputElement).value)
  if (!Number.isFinite(val)) return
  budgetSlider.value = Math.min(180, Math.max(15, Math.round(val)))
  if (recalcTimer) clearTimeout(recalcTimer)
  recalcTimer = setTimeout(() => {
    void fetchPlan(budgetSlider.value)
  }, 110)
}

function onBudgetCommit(): void {
  if (budgetSlider.value === prefs.value.dailyBudgetMin) return
  void persistPreferences({
    ...prefs.value,
    dailyBudgetMin: budgetSlider.value,
  })
}

function selectPreset(preset: IntensityPreset): void {
  showCustomPanel.value = preset === 'custom'
  const meta = PRESETS.find((p) => p.value === preset)
  const next: StudyPreferences = {
    ...prefs.value,
    intensity: preset,
    dailyBudgetMin: budgetSlider.value,
    dailyReviewCap: preset === 'custom' ? prefs.value.dailyReviewCap : (meta?.reviewCap ?? 80),
    dailyNewCap: preset === 'custom' ? prefs.value.dailyNewCap : (meta?.newCap ?? 20),
    customTargetRetention: preset === 'custom' ? (prefs.value.customTargetRetention ?? 0.89) : null,
    customMaxIntervalDays:
      preset === 'intensive' ? 14 : preset === 'custom' ? prefs.value.customMaxIntervalDays : null,
  }
  void persistPreferences(next, `已切换至「${meta?.label ?? preset}」模式`)
}

function saveCustomPrefs(): void {
  void persistPreferences(
    {
      ...prefs.value,
      intensity: 'custom',
      dailyBudgetMin: budgetSlider.value,
    },
    '自定义复习强度已保存',
  )
}

function startVacation(): void {
  const days = Math.min(30, Math.max(1, Math.round(Number(vacationDays.value) || 3)))
  const untilMs = Date.now() + days * 86_400_000
  showVacationPicker.value = false
  void persistPreferences(
    {
      ...prefs.value,
      pauseUntilTsMs: untilMs,
    },
    `已开启休假保护 ${days} 天（连击已冻结，FSRS 时间戳保持不变）`,
  )
}

function endVacationEarly(): void {
  void persistPreferences(
    {
      ...prefs.value,
      pauseUntilTsMs: null,
    },
    '已恢复正常学习计划',
  )
}

async function chooseCatchup(strategy: CatchupStrategy): Promise<void> {
  activeCatchup.value = strategy
  if (strategy === 'rescue_only') {
    rescuing.value = true
    try {
      const moved = await applyCatchupRescueOnly()
      app.toast(
        'success',
        moved > 0
          ? `已将 ${moved} 张彻底遗忘卡移回待学池，今日仅抢救可保住的卡片`
          : '当前所有到期卡回忆概率均 ≥ 25%，已按降序排入今日队列',
      )
      await fetchPlan(budgetSlider.value)
      void app.refreshOverview()
      emit('planUpdated')
    } catch (err) {
      app.toast('error', errorMessage(err, '轻装重开执行失败'))
    } finally {
      rescuing.value = false
    }
    return
  }
  await fetchPlan(budgetSlider.value)
  app.toast(
    'info',
    strategy === 'fast'
      ? '已切换为快速追平（临时提额集中消化积压）'
      : `已切换为温和恢复（按 ${prefs.value.catchupSpreadDays} 天平滑分摊）`,
  )
}

function jumpToBlock(block: DailyPlanBlock): void {
  if (block.targetRoute === 'anki') {
    emit('openAnki')
    return
  }
  const route = block.targetRoute as RouteName
  emit('navigate', route)
}

watch(examDateMs, () => {
  void fetchPlan(budgetSlider.value)
})

onMounted(() => {
  void initLoad()
})

onBeforeUnmount(() => {
  if (recalcTimer) clearTimeout(recalcTimer)
})

defineExpose({
  refresh: () => fetchPlan(budgetSlider.value),
})
</script>

<template>
  <section
    class="paper-card engine-card"
    :class="{ 'engine-card--compact': props.compact }"
    aria-label="今日学习计划"
  >
    <header class="engine-head">
      <div class="engine-head__left">
        <div class="engine-title-row">
          <Sparkles :size="15" class="engine-title-icon" aria-hidden="true" />
          <h2 class="engine-title">今日学习计划</h2>
          <span v-if="plan" class="stage-pill" :class="`stage-pill--${stageMeta.tone}`">
            {{ stageMeta.label }}
            <template v-if="plan.daysLeft !== null"> · 距考 {{ plan.daysLeft }} 天</template>
          </span>
        </div>
        <p v-if="plan && !plan.isPaused" class="engine-sub tabular-nums">
          预计耗时 {{ plan.estimatedTotalMin }} / {{ plan.totalBudgetMin }} 分钟 · 复习
          {{ plan.allowedReviewCount }} 张 · 新词 {{ plan.allowedNewCount }} 词
          <template v-if="plan.maxIntervalDays"> · 间隔封顶 {{ plan.maxIntervalDays }} 天</template>
        </p>
      </div>

      <div class="engine-head__actions">
        <button
          v-if="!plan?.isPaused"
          type="button"
          class="engine-btn"
          :disabled="saving"
          @click="showVacationPicker = !showVacationPicker"
        >
          <PauseCircle :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>休假</span>
        </button>
        <button
          v-else
          type="button"
          class="engine-btn engine-btn--accent"
          :disabled="saving"
          @click="endVacationEarly"
        >
          <PlayCircle :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>恢复学习</span>
        </button>
      </div>
    </header>

    <!-- 主动请假选择条 -->
    <div v-if="showVacationPicker && !plan?.isPaused" class="vacation-bar">
      <CalendarClock :size="14" aria-hidden="true" />
      <span>开启休假保护（冻结连击、暂停新词，不篡改 FSRS 到期时间）：</span>
      <label class="vacation-days">
        <input
          v-model.number="vacationDays"
          type="number"
          min="1"
          max="30"
          class="vacation-input tabular-nums"
          aria-label="休假天数"
        />
        <span>天</span>
      </label>
      <button
        type="button"
        class="btn btn-primary btn-sm"
        :disabled="saving"
        @click="startVacation"
      >
        确认休假
      </button>
      <button type="button" class="btn btn-secondary btn-sm" @click="showVacationPicker = false">
        取消
      </button>
    </div>

    <!-- 休假生效横幅 -->
    <div v-if="plan?.isPaused" class="pause-banner" role="status">
      <PauseCircle :size="16" aria-hidden="true" />
      <div class="pause-banner__copy">
        <strong>休假保护进行中（至 {{ pauseUntilLabel }}）</strong>
        <p>已暂停新词推送，连击天数已冻结，卡片到期时间保持不变。</p>
      </div>
    </div>

    <!-- 预算滑块 + 强度预设控制区 -->
    <div v-if="!plan?.isPaused" class="controls-strip">
      <div class="budget-control">
        <div class="budget-control__top">
          <span class="control-label">
            <Clock3 :size="13" aria-hidden="true" />
            今日可用时间
          </span>
          <strong class="budget-val tabular-nums">{{ budgetSlider }} 分钟</strong>
        </div>
        <input
          type="range"
          min="15"
          max="180"
          step="5"
          class="budget-slider"
          :value="budgetSlider"
          aria-label="今日可用时间预算（分钟）"
          @input="onBudgetInput"
          @change="onBudgetCommit"
        />
      </div>

      <div class="preset-control">
        <span class="control-label">
          <SlidersHorizontal :size="13" aria-hidden="true" />
          复习强度
        </span>
        <div class="preset-pills" role="radiogroup" aria-label="复习强度档位">
          <button
            v-for="p in PRESETS"
            :key="p.value"
            type="button"
            role="radio"
            :aria-checked="prefs.intensity === p.value"
            class="preset-pill"
            :class="{ 'is-active': prefs.intensity === p.value }"
            :title="p.hint"
            :disabled="saving"
            @click="selectPreset(p.value)"
          >
            {{ p.label }}
          </button>
        </div>
      </div>
    </div>

    <!-- 自定义微调行 -->
    <div v-if="showCustomPanel && !plan?.isPaused" class="custom-panel">
      <label class="custom-field">
        <span>目标保留率 (0.80–0.94)</span>
        <input
          v-model.number="prefs.customTargetRetention"
          type="number"
          min="0.80"
          max="0.94"
          step="0.01"
          class="custom-input tabular-nums"
        />
      </label>
      <label class="custom-field">
        <span>每日复习上限</span>
        <input
          v-model.number="prefs.dailyReviewCap"
          type="number"
          min="10"
          max="300"
          step="10"
          class="custom-input tabular-nums"
        />
      </label>
      <label class="custom-field">
        <span>每日新词上限</span>
        <input
          v-model.number="prefs.dailyNewCap"
          type="number"
          min="0"
          max="100"
          step="5"
          class="custom-input tabular-nums"
        />
      </label>
      <label class="custom-field">
        <span>断更分摊天数</span>
        <input
          v-model.number="prefs.catchupSpreadDays"
          type="number"
          min="2"
          max="14"
          class="custom-input tabular-nums"
        />
      </label>
      <button
        type="button"
        class="btn btn-primary btn-sm"
        :disabled="saving"
        @click="saveCustomPrefs"
      >
        <Check :size="13" aria-hidden="true" />
        应用
      </button>
    </div>

    <!-- 断更恢复三选一横幅 -->
    <div
      v-if="plan && !plan.isPaused && plan.catchupSuggestion"
      class="catchup-banner"
      role="region"
      aria-label="断更平滑恢复方案"
    >
      <div class="catchup-banner__head">
        <AlertTriangle :size="15" aria-hidden="true" />
        <strong>
          距上次学习已过 {{ plan.catchupSuggestion.daysAbsent }} 天，积压
          {{ plan.catchupSuggestion.overdueCount }} 张待复习卡（超出每日上限
          {{ plan.catchupSuggestion.dailyReviewCap }} 张）
        </strong>
      </div>
      <div class="catchup-options">
        <button
          type="button"
          class="catchup-opt"
          :class="{ 'is-active': activeCatchup === 'gentle' }"
          :disabled="rescuing"
          @click="chooseCatchup('gentle')"
        >
          <span class="catchup-opt__title">温和恢复（推荐）</span>
          <span class="catchup-opt__desc tabular-nums">
            {{ plan.catchupSuggestion.spreadDays }} 天分摊 · 每日约
            {{ plan.catchupSuggestion.gentleDailyTarget }} 张
          </span>
        </button>
        <button
          type="button"
          class="catchup-opt"
          :class="{ 'is-active': activeCatchup === 'fast' }"
          :disabled="rescuing"
          @click="chooseCatchup('fast')"
        >
          <span class="catchup-opt__title">快速追平</span>
          <span class="catchup-opt__desc tabular-nums">
            临时提额集中 2–3 天 · 每日约 {{ plan.catchupSuggestion.fastDailyTarget }} 张
          </span>
        </button>
        <button
          type="button"
          class="catchup-opt"
          :class="{ 'is-active': activeCatchup === 'rescue_only' }"
          :disabled="rescuing"
          @click="chooseCatchup('rescue_only')"
        >
          <span class="catchup-opt__title">轻装重开</span>
          <span class="catchup-opt__desc tabular-nums">
            抢救 {{ plan.catchupSuggestion.rescueKeepCount }} 张（R≥25%），{{
              plan.catchupSuggestion.rescueResetCount
            }}
            张死卡回待学池
          </span>
        </button>
      </div>
    </div>

    <!-- 积压熔断 / 冲刺期温和提示 -->
    <p v-if="plan?.notice && !plan.isPaused" class="engine-notice" role="status">
      <AlertTriangle v-if="plan.backlogCircuitBreaker" :size="13" aria-hidden="true" />
      <span>{{ plan.notice }}</span>
    </p>

    <!-- 计划块列表 -->
    <div v-if="loading && !plan" class="engine-state" role="status">
      <LoaderCircle :size="16" class="animate-spin" aria-hidden="true" />
      <span>正在测算今日最优提分计划…</span>
    </div>

    <p v-else-if="error && !plan" class="engine-error" role="alert">{{ error }}</p>

    <ul v-else-if="plan && !plan.isPaused && plan.blocks.length > 0" class="plan-blocks">
      <li v-for="block in plan.blocks" :key="block.id" class="plan-block">
        <button type="button" class="plan-block__btn" @click="jumpToBlock(block)">
          <span class="plan-block__cat" :class="`plan-block__cat--${block.category}`">
            {{ CATEGORY_LABELS[block.category] ?? '专项任务' }}
          </span>
          <div class="plan-block__body">
            <p class="plan-block__title">{{ block.title }}</p>
            <p class="plan-block__reason">{{ block.reason }}</p>
          </div>
          <span class="plan-block__min tabular-nums">{{ block.estimatedMin }} 分钟</span>
          <span class="plan-block__go" aria-hidden="true">
            <ArrowRight :size="14" :stroke-width="2" />
          </span>
        </button>
      </li>
    </ul>

    <p v-else-if="plan && !plan.isPaused" class="engine-empty">
      当前暂无待清积压，可以拖动上方时间滑块，或前往题库 / 单词本开始新练习。
    </p>
  </section>
</template>

<style scoped>
.engine-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-lg);
  background: var(--bg-surface);
}

.engine-card--compact {
  padding: 14px 16px;
}

.engine-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.engine-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
}

.engine-title-icon {
  color: var(--accent);
}

.engine-title {
  color: var(--text-primary);
  font-size: 15px;
  font-weight: 700;
  line-height: 1.25;
}

.stage-pill {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 650;
}

.stage-pill--neutral {
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.stage-pill--accent {
  background: var(--accent-soft);
  color: var(--accent);
}

.stage-pill--warn {
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
}

.engine-sub {
  margin-top: 4px;
  color: var(--text-muted);
  font-size: 12px;
}

.engine-btn {
  position: relative;
  overflow: hidden;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color var(--ui-duration-fast) var(--ui-ease-standard),
    border-color var(--ui-duration-fast) var(--ui-ease-standard),
    color var(--ui-duration-fast) var(--ui-ease-standard),
    transform var(--ui-duration-fast) var(--ui-ease-emphasized);
}

.engine-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.engine-btn:active:not(:disabled) {
  transform: scale(0.975);
}

.engine-btn--accent {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.vacation-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 12px;
}

.vacation-days {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.vacation-input {
  width: 54px;
  height: 28px;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 7px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
  text-align: center;
}

.pause-banner {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--border-strong);
  border-radius: 11px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.pause-banner__copy strong {
  color: var(--text-primary);
  font-size: 13px;
}

.pause-banner__copy p {
  margin-top: 3px;
  font-size: 12px;
  line-height: 1.5;
}

.controls-strip {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 14px;
  align-items: center;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-sidebar);
}

.budget-control {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.budget-control__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.control-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 600;
}

.budget-val {
  color: var(--accent);
  font-size: 13px;
  font-weight: 700;
}

.budget-slider {
  width: 100%;
  accent-color: var(--accent);
  cursor: pointer;
}

.preset-control {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.preset-pills {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 4px;
}

.preset-pill {
  height: 28px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color var(--ui-duration-fast) var(--ui-ease-standard),
    border-color var(--ui-duration-fast) var(--ui-ease-standard),
    color var(--ui-duration-fast) var(--ui-ease-standard),
    transform var(--ui-duration-fast) var(--ui-ease-emphasized);
}

.preset-pill:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.preset-pill:active:not(:disabled) {
  transform: scale(0.975);
}

.preset-pill.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
}

.custom-panel {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 10px;
  padding: 10px 12px;
  border: 1px dashed var(--border-strong);
  border-radius: 10px;
  background: var(--bg-canvas);
}

.custom-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.custom-input {
  width: 86px;
  height: 29px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 7px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
}

.catchup-banner {
  display: flex;
  flex-direction: column;
  gap: 9px;
  padding: 11px 13px;
  border: 1px solid var(--sem-warn);
  border-radius: 11px;
  background: var(--sem-warn-bg);
}

.catchup-banner__head {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--sem-warn);
  font-size: 12.5px;
}

.catchup-options {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
}

.catchup-opt {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  text-align: left;
}

.catchup-opt.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.catchup-opt__title {
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 700;
}

.catchup-opt__desc {
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.45;
}

.engine-notice {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 11px;
  border-radius: 9px;
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
  font-size: 12px;
  font-weight: 600;
}

.plan-blocks {
  display: flex;
  flex-direction: column;
  gap: 7px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.plan-block__btn {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 11px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-canvas);
  text-align: left;
  transition:
    border-color var(--ui-duration-fast) var(--ui-ease-standard),
    background-color var(--ui-duration-fast) var(--ui-ease-standard),
    transform var(--ui-duration-fast) var(--ui-ease-emphasized);
}

.plan-block__btn:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.plan-block__btn:active {
  transform: scale(0.99);
}

.plan-block__cat {
  flex: none;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 700;
}

.plan-block__cat--retention {
  background: var(--accent-soft);
  color: var(--accent);
}

.plan-block__cat--weakness {
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
}

.plan-block__cat--new_input {
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.plan-block__body {
  flex: 1 1 auto;
  min-width: 0;
}

.plan-block__title {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.35;
}

.plan-block__reason {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.45;
}

.plan-block__min {
  flex: none;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 700;
  white-space: nowrap;
}

.plan-block__go {
  flex: none;
  color: var(--text-muted);
}

.engine-state,
.engine-empty,
.engine-error {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 12px 4px;
  color: var(--text-muted);
  font-size: 12.5px;
}

.engine-error {
  color: var(--sem-err);
}

@media (max-width: 720px) {
  .controls-strip {
    grid-template-columns: minmax(0, 1fr);
  }
  .catchup-options {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
