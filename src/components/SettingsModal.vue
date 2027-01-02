<script setup lang="ts">
/**
 * 独立悬浮设置小界面（Antigravity / Linear / macOS 风格）。
 * - PC 端居中悬浮双栏小界面（左侧 180px 极简导航 + 右侧极简表单区）；
 * - 窄屏端（<640px）自动切换为全宽底部圆角抽屉（rounded-t-3xl）；
 * - 支持 Esc 键或点击毛玻璃遮罩关闭，内置焦点陷阱与背景滚动锁定。
 */
import { computed, nextTick, onBeforeUnmount, ref, watch, type Component } from 'vue'
import {
  AudioLines,
  Blocks,
  BookOpen,
  Bot,
  Cloud,
  Keyboard,
  Palette,
  Puzzle,
  SlidersHorizontal,
  Sparkles,
  X,
} from 'lucide-vue-next'
import {
  useSettingsModal,
  type SettingsSectionId,
  type VoiceSubTab,
} from '@/composables/useSettingsModal'
import AppearanceSettings from '@/modules/settings/AppearanceSettings.vue'
import CommunityPluginSettings from '@/modules/settings/CommunityPluginSettings.vue'
import CopilotAgentSettings from '@/modules/settings/CopilotAgentSettings.vue'
import CorePluginSettings from '@/modules/settings/CorePluginSettings.vue'
import GeneralSettings from '@/modules/settings/GeneralSettings.vue'
import GuideDocs from '@/modules/settings/GuideDocs.vue'
import LlmSettings from '@/modules/settings/LlmSettings.vue'
import ShortcutSettings from '@/modules/settings/ShortcutSettings.vue'
import SyncSettings from '@/modules/settings/SyncSettings.vue'
import VoiceSettings from '@/modules/settings/VoiceSettings.vue'
import ModelManagerView from '@/modules/speaking/ModelManagerView.vue'
import { APP_NAME, APP_VERSION_SHORT } from '@/utils/appInfo'

interface NavItem {
  id: SettingsSectionId
  label: string
  icon: Component
}

interface NavGroup {
  title: string
  items: NavItem[]
}

const NAV_GROUPS: NavGroup[] = [
  {
    title: '选项',
    items: [
      { id: 'appearance', label: '外观', icon: Palette },
      { id: 'general', label: '界面与通用', icon: SlidersHorizontal },
      { id: 'shortcuts', label: '快捷键', icon: Keyboard },
      { id: 'core-plugins', label: '核心插件', icon: Blocks },
      { id: 'community-plugins', label: '第三方插件', icon: Puzzle },
    ],
  },
  {
    title: '服务与配置',
    items: [
      { id: 'ai', label: 'Copilot 模型', icon: Bot },
      { id: 'agent', label: 'Agent 预设与记忆', icon: Sparkles },
      { id: 'voice', label: '语音与离线模型', icon: AudioLines },
      { id: 'sync', label: '局域网同步', icon: Cloud },
      { id: 'guide', label: '关于与说明', icon: BookOpen },
    ],
  },
]

const NAV_ITEMS: NavItem[] = NAV_GROUPS.flatMap((g) => g.items)

const VOICE_SUB_TABS: { id: VoiceSubTab; label: string }[] = [
  { id: 'voices', label: 'TTS 音色' },
  { id: 'models', label: '离线语音模型' },
]

const emit = defineEmits<{ close: [] }>()

const settingsModal = useSettingsModal()
const panelRef = ref<HTMLElement | null>(null)
const bodyRef = ref<HTMLElement | null>(null)

const currentItem = computed(
  () => NAV_ITEMS.find((item) => item.id === settingsModal.activeSection.value) ?? NAV_ITEMS[0]!,
)

let engaged = false
let previousFocus: HTMLElement | null = null

function focusableIn(panel: HTMLElement): HTMLElement[] {
  const nodes = panel.querySelectorAll<HTMLElement>(
    'a[href], button, input, select, textarea, [tabindex]:not([tabindex="-1"])',
  )
  return Array.from(nodes).filter(
    (node) =>
      !node.hasAttribute('disabled') &&
      node.getAttribute('aria-hidden') !== 'true' &&
      node.tabIndex >= 0,
  )
}

function requestClose(): void {
  emit('close')
}

function selectSection(id: SettingsSectionId): void {
  settingsModal.activeSection.value = id
  void nextTick(() => {
    bodyRef.value?.scrollTo({ top: 0, behavior: 'auto' })
  })
}

function selectVoiceSubTab(id: VoiceSubTab): void {
  settingsModal.voiceSubTab.value = id
  void nextTick(() => {
    bodyRef.value?.scrollTo({ top: 0, behavior: 'auto' })
  })
}

function goSpeakingPron(): void {
  settingsModal.closeSettingsModal()
  window.location.hash = '#/speaking?tab=pron'
}

function onKeydown(event: KeyboardEvent): void {
  if (!settingsModal.open.value || event.defaultPrevented) return
  // 若内部还有更顶层的 BaseModal（如新增音色或删除确认弹窗），让顶层弹窗先处理 Escape
  const dialogs = document.querySelectorAll('[role="dialog"][aria-modal="true"]')
  if (dialogs.length > 1 && dialogs[dialogs.length - 1] !== panelRef.value) return

  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    requestClose()
    return
  }

  if (event.key !== 'Tab') return
  const panel = panelRef.value
  if (!panel) return
  const items = focusableIn(panel)
  if (items.length === 0) {
    event.preventDefault()
    panel.focus()
    return
  }
  const first = items[0]!
  const last = items[items.length - 1]!
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null
  if (!active || !panel.contains(active)) {
    event.preventDefault()
    ;(event.shiftKey ? last : first).focus()
    return
  }
  if (event.shiftKey && (active === first || active === panel)) {
    event.preventDefault()
    last.focus()
  } else if (!event.shiftKey && active === last) {
    event.preventDefault()
    first.focus()
  }
}

async function activate(): Promise<void> {
  if (engaged) return
  engaged = true
  previousFocus =
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  if (typeof document !== 'undefined') document.body.classList.add('modal-open')
  if (typeof window !== 'undefined') window.addEventListener('keydown', onKeydown)
  await nextTick()
  panelRef.value?.focus()
}

function deactivate(): void {
  if (!engaged) return
  engaged = false
  if (typeof window !== 'undefined') window.removeEventListener('keydown', onKeydown)
  if (typeof document !== 'undefined') document.body.classList.remove('modal-open')
  const target = previousFocus
  previousFocus = null
  void nextTick(() => {
    if (target && document.contains(target)) target.focus()
  })
}

watch(
  () => settingsModal.open.value,
  (isOpen) => {
    if (isOpen) void activate()
    else deactivate()
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  deactivate()
})
</script>

<template>
  <Teleport to="body">
    <Transition name="settings-modal">
      <div v-if="settingsModal.open.value" class="sm-layer">
        <div class="sm-backdrop" aria-hidden="true" @click="requestClose"></div>
        <div class="sm-wrap" @click.self="requestClose">
          <section
            ref="panelRef"
            class="sm-panel"
            role="dialog"
            aria-modal="true"
            aria-label="设置"
            tabindex="-1"
            data-testid="settings-modal"
          >
            <!-- 左侧精简导航（桌面端 180px；移动端折叠为顶部胶囊滚动条） -->
            <aside class="sm-nav" aria-label="设置分类">
              <div class="sm-nav__head">
                <span class="sm-nav__title">设置</span>
                <button
                  type="button"
                  class="sm-close sm-close--mobile ui-interactive"
                  aria-label="关闭设置"
                  title="关闭（Esc）"
                  @click="requestClose"
                >
                  <X :size="17" :stroke-width="1.75" aria-hidden="true" />
                </button>
              </div>
              <nav class="sm-nav__list">
                <div v-for="group in NAV_GROUPS" :key="group.title" class="sm-nav__group">
                  <p class="sm-nav__group-title">{{ group.title }}</p>
                  <button
                    v-for="item in group.items"
                    :key="item.id"
                    type="button"
                    class="sm-nav__item ui-interactive"
                    :class="{ 'is-active': settingsModal.activeSection.value === item.id }"
                    :aria-current="
                      settingsModal.activeSection.value === item.id ? 'page' : undefined
                    "
                    @click="selectSection(item.id)"
                  >
                    <component :is="item.icon" :size="15" :stroke-width="1.75" aria-hidden="true" />
                    <span>{{ item.label }}</span>
                  </button>
                </div>
              </nav>
            </aside>

            <!-- 右侧极简内容区 -->
            <div class="sm-main">
              <header class="sm-main__head">
                <div class="sm-main__title-group">
                  <h2 class="sm-main__title">{{ currentItem.label }}</h2>
                  <div
                    v-if="settingsModal.activeSection.value === 'voice'"
                    class="sm-segment"
                    role="tablist"
                    aria-label="语音与离线模型子分类"
                  >
                    <button
                      v-for="sub in VOICE_SUB_TABS"
                      :key="sub.id"
                      type="button"
                      role="tab"
                      class="sm-segment__btn ui-interactive"
                      :class="{ 'is-active': settingsModal.voiceSubTab.value === sub.id }"
                      :aria-selected="settingsModal.voiceSubTab.value === sub.id"
                      @click="selectVoiceSubTab(sub.id)"
                    >
                      {{ sub.label }}
                    </button>
                  </div>
                </div>
                <button
                  type="button"
                  class="sm-close sm-close--desktop ui-interactive"
                  aria-label="关闭设置"
                  title="关闭（Esc）"
                  @click="requestClose"
                >
                  <X :size="16" :stroke-width="1.75" aria-hidden="true" />
                </button>
              </header>

              <div ref="bodyRef" class="sm-body scroll-soft">
                <AppearanceSettings v-if="settingsModal.activeSection.value === 'appearance'" />
                <GeneralSettings
                  v-else-if="settingsModal.activeSection.value === 'general'"
                  compact
                  @navigate-plan="requestClose"
                />
                <ShortcutSettings v-else-if="settingsModal.activeSection.value === 'shortcuts'" />
                <CorePluginSettings
                  v-else-if="settingsModal.activeSection.value === 'core-plugins'"
                />
                <CommunityPluginSettings
                  v-else-if="settingsModal.activeSection.value === 'community-plugins'"
                />
                <LlmSettings v-else-if="settingsModal.activeSection.value === 'ai'" compact />
                <CopilotAgentSettings v-else-if="settingsModal.activeSection.value === 'agent'" />
                <template v-else-if="settingsModal.activeSection.value === 'voice'">
                  <VoiceSettings
                    v-if="settingsModal.voiceSubTab.value === 'voices'"
                    embedded
                    compact
                  />
                  <ModelManagerView v-else compact @go-pron="goSpeakingPron" />
                </template>
                <SyncSettings
                  v-else-if="settingsModal.activeSection.value === 'sync'"
                  embedded
                  compact
                />
                <GuideDocs v-else />
              </div>

              <footer class="sm-foot">
                <span class="sm-foot__meta tabular-nums">
                  {{ APP_NAME }} {{ APP_VERSION_SHORT }}
                </span>
                <button type="button" class="btn btn-primary btn-sm" @click="requestClose">
                  完成
                </button>
              </footer>
            </div>
          </section>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.sm-layer {
  position: fixed;
  inset: 0;
  z-index: 70;
}

.sm-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
}

.sm-nav__group {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.sm-nav__group + .sm-nav__group {
  margin-top: 12px;
  padding-top: 10px;
  border-top: 1px solid var(--border-subtle);
}

.sm-nav__group-title {
  margin: 0 0 4px;
  padding: 0 10px;
  color: var(--text-faint);
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.04em;
}

@media (max-width: 639px) {
  .sm-nav__group {
    flex-direction: row;
    align-items: center;
  }
  .sm-nav__group + .sm-nav__group {
    margin-top: 0;
    padding-top: 0;
    border-top: none;
  }
  .sm-nav__group-title {
    display: none;
  }
}

:global(.dark) .sm-backdrop {
  background: rgba(0, 0, 0, 0.62);
}

.sm-wrap {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: flex-end;
  justify-content: center;
  width: 100%;
  height: 100%;
}

.sm-panel {
  position: relative;
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 88dvh;
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-xl) var(--ui-radius-xl) 0 0;
  background: var(--bg-canvas);
  color: var(--text-primary);
  outline: none;
}

/* 左侧 / 移动端顶栏导航 */
.sm-nav {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px 12px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.sm-nav__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.sm-nav__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.015em;
}

.sm-nav__list {
  display: flex;
  gap: 4px;
  overflow-x: auto;
  scrollbar-width: none;
}

.sm-nav__list::-webkit-scrollbar {
  display: none;
}

.sm-nav__item {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 7px;
  height: 32px;
  padding: 0 12px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  white-space: nowrap;
}

.sm-nav__item:hover {
  color: var(--text-primary);
}

.sm-nav__item.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

/* 右侧表单区 */
.sm-main {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--bg-canvas);
}

.sm-main__head {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  min-height: 52px;
  padding: 10px 18px;
  border-bottom: 1px solid var(--border-subtle);
}

.sm-main__title-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.sm-main__title {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 600;
  letter-spacing: -0.015em;
}

.sm-segment {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.sm-segment__btn {
  height: 24px;
  padding: 0 10px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.sm-segment__btn:hover {
  color: var(--text-primary);
}

.sm-segment__btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.sm-close {
  display: grid;
  flex: none;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.sm-close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.sm-close--desktop {
  display: none;
}

.sm-body {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 18px 18px 22px;
}

.sm-foot {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 18px calc(12px + env(safe-area-inset-bottom));
  border-top: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.sm-foot__meta {
  color: var(--text-faint);
  font-size: 11.5px;
}

/* 桌面端：居中悬浮双栏小界面 */
@media (min-width: 640px) {
  .sm-wrap {
    align-items: center;
    padding: 24px;
  }

  .sm-panel {
    flex-direction: row;
    width: min(780px, 100%);
    height: min(560px, calc(100dvh - 48px));
    border-radius: 16px;
  }

  .sm-nav {
    flex: 0 0 180px;
    width: 180px;
    padding: 16px 10px;
    border-right: 1px solid var(--border-subtle);
    border-bottom: none;
  }

  .sm-nav__head {
    padding: 0 8px 4px;
  }

  .sm-nav__list {
    flex-direction: column;
    gap: 2px;
    overflow: visible;
  }

  .sm-nav__item {
    justify-content: flex-start;
    width: 100%;
    height: 36px;
    padding: 0 12px;
    border-radius: var(--ui-radius-pill);
  }

  .sm-nav__item.is-active {
    background: var(--accent-soft);
    color: var(--ui-accent-on-soft);
    font-weight: 600;
  }

  .sm-close--mobile {
    display: none;
  }

  .sm-close--desktop {
    display: grid;
  }

  .sm-main__head {
    padding: 10px 20px;
  }

  .sm-body {
    padding: 20px;
  }

  .sm-foot {
    padding: 10px 20px;
  }
}
</style>

<style>
.settings-modal-enter-active,
.settings-modal-leave-active {
  transition: opacity var(--ui-duration-fast) var(--ui-ease-standard);
}

.settings-modal-enter-active .sm-panel,
.settings-modal-leave-active .sm-panel {
  transition:
    transform var(--ui-duration-normal) var(--ui-ease-emphasized),
    opacity var(--ui-duration-fast) var(--ui-ease-standard);
}

.settings-modal-enter-from,
.settings-modal-leave-to {
  opacity: 0;
}

.settings-modal-enter-from .sm-panel,
.settings-modal-leave-to .sm-panel {
  opacity: 0;
  transform: translateY(10px) scale(0.985);
}
</style>
