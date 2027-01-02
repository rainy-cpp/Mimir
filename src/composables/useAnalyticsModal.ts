/** 独立悬浮「学习情况分析」专业数据分析面板状态（与 SettingsModal 一致）。 */

import { ref } from 'vue'

export type AnalyticsSectionId = 'overview' | 'weakness' | 'mock' | 'drilldown'

const analyticsModalOpen = ref(false)
const activeSection = ref<AnalyticsSectionId>('overview')

export function openAnalyticsModal(section: AnalyticsSectionId = 'overview'): void {
  activeSection.value = section
  analyticsModalOpen.value = true
}

export function closeAnalyticsModal(): void {
  analyticsModalOpen.value = false
}

export function useAnalyticsModal() {
  return {
    open: analyticsModalOpen,
    activeSection,
    openAnalyticsModal,
    closeAnalyticsModal,
  }
}
