/** 纯 UI 状态：控制独立悬浮设置小界面（SettingsModal）的开关与当前分类。 */

import { ref } from 'vue'
import type { SettingsTabName } from '@/router'

export type SettingsSectionId =
  | 'appearance'
  | 'general'
  | 'shortcuts'
  | 'core-plugins'
  | 'community-plugins'
  | 'ai'
  | 'agent'
  | 'voice'
  | 'sync'
  | 'guide'
export type VoiceSubTab = 'voices' | 'models'

const settingsModalOpen = ref(false)
const activeSection = ref<SettingsSectionId>('general')
const voiceSubTab = ref<VoiceSubTab>('voices')

export function openSettingsModal(
  section: SettingsSectionId = 'general',
  subTab?: VoiceSubTab,
): void {
  activeSection.value = section
  if (subTab) voiceSubTab.value = subTab
  settingsModalOpen.value = true
}

export function closeSettingsModal(): void {
  settingsModalOpen.value = false
}

export function mapRouteToSettingsSection(route: SettingsTabName): {
  section: SettingsSectionId
  voiceTab?: VoiceSubTab
} {
  switch (route) {
    case 'ai-settings':
      return { section: 'ai' }
    case 'voices':
      return { section: 'voice', voiceTab: 'voices' }
    case 'speaking-settings':
      return { section: 'voice', voiceTab: 'models' }
    case 'sync':
      return { section: 'sync' }
    case 'settings':
    default:
      return { section: 'general' }
  }
}

export function useSettingsModal() {
  return {
    open: settingsModalOpen,
    activeSection,
    voiceSubTab,
    openSettingsModal,
    closeSettingsModal,
    mapRouteToSettingsSection,
  }
}
