/**
 * 复盘 / 学习统计数据加载 composable：
 * 并行请求数据化掌握度模型（MasteryAnalyticsReport）、基础诊断与 Copilot 压缩快照；
 * 使用 shallowRef 避免图表与列表数据的深层响应式开销。
 */
import { computed, ref, shallowRef } from 'vue'
import {
  getCopilotProfileSnapshot,
  getLearningDiagnostics,
  getMasteryAnalytics,
} from '@/api/ai_coach'
import { errorMessage } from '@/utils/errors'
import type {
  CompactCopilotContext,
  LearningDiagnostics,
  MasteryAnalyticsReport,
} from '@/types/analytics'
import { normalizeDiagnostics } from './diagnosticsUtils'

export function useLearnerDiagnostics() {
  const daysWindow = ref(30)

  const mastery = shallowRef<MasteryAnalyticsReport | null>(null)
  const masteryLoading = ref(false)
  const masteryError = ref('')

  const diagnostics = shallowRef<LearningDiagnostics | null>(null)
  const diagnosticsLoading = ref(false)
  const diagnosticsError = ref('')

  const context = shallowRef<CompactCopilotContext | null>(null)
  const contextLoading = ref(false)
  const contextError = ref('')

  const hasLoaded = ref(false)
  const lastUpdatedAt = ref<number | null>(null)
  let requestSeq = 0

  const isRefreshing = computed(
    () => masteryLoading.value || diagnosticsLoading.value || contextLoading.value,
  )
  const safeDiagnostics = computed(() => normalizeDiagnostics(diagnostics.value))

  const summaryText = computed(() => {
    const data = safeDiagnostics.value
    const qCount = mastery.value?.questionTypeMastery.length ?? data.weaknessRadar.length
    const mockCount = mastery.value?.mockTrend.length ?? data.strictMockTrend.length
    const total = qCount + data.stubbornWords.length + mockCount
    if (total === 0) {
      return `近 ${daysWindow.value} 天暂无做题、划词或模考记录；完成一次练习后再来看看。`
    }
    return `近 ${daysWindow.value} 天：${qCount} 类题型数据 · ${data.stubbornWords.length} 个高频划词 · ${mockCount} 次全真模考`
  })

  async function loadAll(): Promise<void> {
    const sequence = ++requestSeq
    const windowDays = daysWindow.value
    masteryLoading.value = true
    diagnosticsLoading.value = true
    contextLoading.value = true
    masteryError.value = ''
    diagnosticsError.value = ''
    contextError.value = ''

    const [masteryResult, diagResult, contextResult] = await Promise.allSettled([
      getMasteryAnalytics(windowDays),
      getLearningDiagnostics(windowDays),
      getCopilotProfileSnapshot(windowDays),
    ])
    if (sequence !== requestSeq) return

    if (masteryResult.status === 'fulfilled') {
      mastery.value = masteryResult.value
      masteryError.value = ''
    } else {
      masteryError.value = errorMessage(masteryResult.reason, '掌握度模型加载失败，请稍后重试')
    }

    if (diagResult.status === 'fulfilled') {
      diagnostics.value = normalizeDiagnostics(diagResult.value)
      diagnosticsError.value = ''
    } else {
      diagnosticsError.value = errorMessage(diagResult.reason, '诊断数据加载失败，请稍后重试')
    }

    if (contextResult.status === 'fulfilled') {
      context.value = contextResult.value ?? null
      contextError.value = ''
    } else {
      contextError.value = errorMessage(contextResult.reason, '压缩快照加载失败，请稍后重试')
    }

    hasLoaded.value = true
    lastUpdatedAt.value = Date.now()
    masteryLoading.value = false
    diagnosticsLoading.value = false
    contextLoading.value = false
  }

  function reset(): void {
    requestSeq += 1
    mastery.value = null
    diagnostics.value = null
    context.value = null
    masteryError.value = ''
    diagnosticsError.value = ''
    contextError.value = ''
    masteryLoading.value = false
    diagnosticsLoading.value = false
    contextLoading.value = false
    hasLoaded.value = false
    lastUpdatedAt.value = null
  }

  return {
    daysWindow,
    mastery,
    masteryLoading,
    masteryError,
    diagnostics,
    diagnosticsLoading,
    diagnosticsError,
    context,
    contextLoading,
    contextError,
    hasLoaded,
    lastUpdatedAt,
    isRefreshing,
    safeDiagnostics,
    summaryText,
    loadAll,
    reset,
  }
}
