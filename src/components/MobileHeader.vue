<script setup lang="ts">
import { Moon, Settings, Sparkles, Sun } from 'lucide-vue-next'
import BrandMark from './BrandMark.vue'
import { useCopilotDrawer } from '@/composables/useCopilotDrawer'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { useTheme } from '@/composables/useTheme'
import { useAppStore } from '@/stores/app'
import { APP_NAME } from '@/utils/appInfo'

const app = useAppStore()
const copilotDrawer = useCopilotDrawer()
const settingsModal = useSettingsModal()
const { isDark, toggleTheme } = useTheme()

function openCoach(): void {
  copilotDrawer.toggleCopilotDrawer()
}

function openSettings(): void {
  settingsModal.openSettingsModal('general')
}
</script>

<template>
  <header class="mobile-header">
    <a
      href="#/listening"
      class="mobile-brand"
      :aria-label="`${APP_NAME} 精听工作台`"
      @click.prevent="app.navigate('listening')"
    >
      <BrandMark :size="24" />
      <span class="mobile-brand__word">{{ APP_NAME }}</span>
    </a>
    <div class="mobile-header__actions">
      <button
        type="button"
        class="mobile-icon-btn ui-interactive"
        aria-label="打开 AI 对话"
        title="AI 对话（Ctrl+L）"
        @click="openCoach"
      >
        <Sparkles :size="17" :stroke-width="1.75" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="mobile-icon-btn ui-interactive"
        :aria-label="isDark ? '切换到浅色模式' : '切换到深色模式'"
        @click="toggleTheme"
      >
        <Sun v-if="isDark" :size="17" :stroke-width="1.75" aria-hidden="true" />
        <Moon v-else :size="17" :stroke-width="1.75" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="mobile-icon-btn ui-interactive"
        aria-label="打开设置"
        title="设置"
        @click="openSettings"
      >
        <Settings :size="17" :stroke-width="1.75" aria-hidden="true" />
      </button>
    </div>
  </header>
</template>

<style scoped>
.mobile-header {
  position: relative;
  z-index: 30;
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  height: 52px;
  padding: 0 12px 0 16px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
}

.mobile-brand {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  border-radius: 10px;
}

.mobile-brand__word {
  color: var(--text-primary);
  font-size: 15.5px;
  font-weight: 700;
  letter-spacing: -0.025em;
  line-height: 1;
}

.mobile-header__actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: 4px;
}

.mobile-icon-btn {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-secondary);
}

.mobile-icon-btn:hover {
  color: var(--text-primary);
}

@media (min-width: 900px) {
  .mobile-header {
    display: none;
  }
}
</style>
