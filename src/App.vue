<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onBeforeUnmount,
  onMounted,
  ref,
  watch,
} from 'vue'
import { NotebookPen, PanelLeft, PanelRight, PanelRightOpen } from 'lucide-vue-next'
import AppSidebar from '@/components/AppSidebar.vue'
import MobileHeader from '@/components/MobileHeader.vue'
import MobileNav from '@/components/MobileNav.vue'
import SelectionPopover from '@/components/SelectionPopover.vue'
import ToastHost from '@/components/ToastHost.vue'
import { useAnalyticsModal } from '@/composables/useAnalyticsModal'
import { startStudyTimeTracker } from '@/composables/useStudyTimer'
import { useBookshelfModal } from '@/composables/useBookshelfModal'
import { useCopilotDrawer } from '@/composables/useCopilotDrawer'
import { useOnboarding } from '@/composables/useOnboarding'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { getShortcut, isComboAllowedInEditable, matchesShortcut } from '@/composables/useShortcuts'
import {
  ROUTE_TITLES,
  defaultRouteForWidth,
  isSettingsRoute,
  parseHashRoute,
  type RouteName,
} from '@/router'
import { useAiCoachStore } from '@/stores/aiCoach'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import { useMockStore } from '@/stores/mock'
import { usePluginsStore } from '@/stores/plugins'
import { APP_NAME } from '@/utils/appInfo'
import { hasOpenModal, isEditableElement } from '@/utils/keyboard'

// 路由与重型弹窗按需懒加载（Code Splitting），显著降低首屏 JS 解析耗时与冷启动内存占用。
const AnalyticsModal = defineAsyncComponent(() => import('@/components/AnalyticsModal.vue'))
const BookshelfModal = defineAsyncComponent(() => import('@/components/BookshelfModal.vue'))
const CommandPalette = defineAsyncComponent(() => import('@/components/CommandPalette.vue'))
const CopilotDrawer = defineAsyncComponent(() => import('@/components/CopilotDrawer.vue'))
const OnboardingModal = defineAsyncComponent(() => import('@/components/OnboardingModal.vue'))
const ScratchpadDrawer = defineAsyncComponent(() => import('@/components/ScratchpadDrawer.vue'))
const SettingsModal = defineAsyncComponent(() => import('@/components/SettingsModal.vue'))

const AiCoach = defineAsyncComponent(() => import('@/modules/ai/AiCoach.vue'))
const QuestionBankHub = defineAsyncComponent(() => import('@/modules/books/QuestionBankHub.vue'))
const ListeningWorkspace = defineAsyncComponent(
  () => import('@/modules/listening/ListeningWorkspace.vue'),
)
const MockExamHub = defineAsyncComponent(() => import('@/modules/mock/MockExamHub.vue'))
const StudyPlan = defineAsyncComponent(() => import('@/modules/plan/StudyPlan.vue'))
const ReviewView = defineAsyncComponent(() => import('@/modules/review/ReviewView.vue'))
const SpeakingHub = defineAsyncComponent(() => import('@/modules/speaking/SpeakingHub.vue'))
const SyntaxAnalysisView = defineAsyncComponent(
  () => import('@/modules/syntax/SyntaxAnalysisView.vue'),
)
const VocabBook = defineAsyncComponent(() => import('@/modules/vocab/VocabBook.vue'))
const WritingHub = defineAsyncComponent(() => import('@/modules/writing/WritingHub.vue'))

const app = useAppStore()
const aiCoach = useAiCoachStore()
const booksStore = useBooksStore()
const mockStore = useMockStore()
const pluginsStore = usePluginsStore()
const settingsModal = useSettingsModal()
const analyticsModal = useAnalyticsModal()
const bookshelfModal = useBookshelfModal()
const onboarding = useOnboarding()

const copilotAllowed = computed(
  () => mockStore.allowCopilot && pluginsStore.isCoreEnabled('copilot'),
)
const lookupAllowed = computed(
  () => mockStore.allowLookup && pluginsStore.isCoreEnabled('selectionTranslate'),
)
const copilotDrawer = useCopilotDrawer()

const mainRef = ref<HTMLElement | null>(null)
const isWide = ref(typeof window === 'undefined' ? true : window.innerWidth >= 1280)
/** 草稿纸抽屉独立于 Copilot 状态；与 Copilot 同为右侧推挤抽屉，打开其中一个时收起另一个。 */
const scratchpadOpen = ref(false)

/** 最近访问的非设置工作区路由，用于悬浮设置弹窗开启时保持底层画布连续。 */
const lastWorkspaceRoute = ref<RouteName>(
  isSettingsRoute(app.route)
    ? defaultRouteForWidth(typeof window === 'undefined' ? 1440 : window.innerWidth)
    : app.route,
)

const activeWorkspaceRoute = computed<RouteName>(() =>
  isSettingsRoute(app.route) ? lastWorkspaceRoute.value : app.route,
)

/** 右侧材料栏只在宽屏精听页且 Copilot 侧边栏未展开时显示恢复按钮。 */
const showLibraryRestore = computed(
  () =>
    activeWorkspaceRoute.value === 'listening' &&
    app.libraryHidden &&
    isWide.value &&
    !copilotDrawer.open.value &&
    !scratchpadOpen.value,
)
const backgroundInert = computed(
  () =>
    aiCoach.paletteOpen ||
    settingsModal.open.value ||
    analyticsModal.open.value ||
    bookshelfModal.open.value ||
    onboarding.open.value ||
    undefined,
)

/** 打开/关闭右侧 Copilot 侧边栏：宽屏推挤 360px；与草稿纸互斥，避免主内容被双重挤压。 */
function toggleCopilotSidebar(): void {
  if (!scratchpadOpen.value && copilotDrawer.open.value) {
    copilotDrawer.closeCopilotDrawer()
    return
  }
  scratchpadOpen.value = false
  copilotDrawer.toggleCopilotDrawer()
}

/** 草稿纸开关：严格模考下 Copilot 被禁用时仍可用（不读取 allowCopilot）。 */
function toggleScratchpad(): void {
  if (!scratchpadOpen.value && copilotDrawer.open.value) copilotDrawer.closeCopilotDrawer()
  scratchpadOpen.value = !scratchpadOpen.value
}

function closeScratchpad(): void {
  scratchpadOpen.value = false
}

// 移动端 Copilot 入口由 MobileHeader 直接切换 copilotDrawer，因此在这里统一做互斥兜底。
watch(
  () => copilotDrawer.open.value,
  (open) => {
    if (open && mockStore.allowCopilot) scratchpadOpen.value = false
  },
)

function syncRouteFromLocation(): void {
  const hash = window.location.hash
  const queryRoute = hash.includes('?') ? parseHashRoute(hash) : null
  if (queryRoute) {
    app.route = queryRoute
    return
  }
  app.syncRoute(hash)
}

function onHashChange(): void {
  syncRouteFromLocation()
}

function focusMain(): void {
  mainRef.value?.focus()
  mainRef.value?.scrollTo({ top: 0, behavior: 'auto' })
}

function updateTitle(): void {
  document.title = `${ROUTE_TITLES[app.route]} · ${APP_NAME}`
}

function syncSettingsModalWithRoute(route: RouteName): void {
  if (isSettingsRoute(route)) {
    const mapped = settingsModal.mapRouteToSettingsSection(route)
    settingsModal.openSettingsModal(mapped.section, mapped.voiceTab)
  } else {
    settingsModal.closeSettingsModal()
    lastWorkspaceRoute.value = route
  }
}

function handleSettingsModalClose(): void {
  settingsModal.closeSettingsModal()
  if (isSettingsRoute(app.route)) {
    app.navigate(lastWorkspaceRoute.value)
  }
}

/**
 * 全局纯 Windows 快捷键（严禁监听 event.metaKey，防误触 Win 键）：
 * - 自定义 toggle_copilot（默认 Ctrl+L）：打开 / 关闭右侧推挤式 Copilot 侧边栏；
 * - Ctrl+K：打开 / 关闭悬浮 Copilot 命令面板（向后兼容）；
 * - 自定义 toggle_sidebar（默认 Ctrl+B）：左侧栏；Ctrl+Shift+B：宽屏精听右侧材料栏；
 * - 自定义 open_review（默认 Alt+R）：快速跳转复习页；
 * - 自定义 toggle_voice_input（默认 Alt+V）：广播语音录入切换事件；
 * - Ctrl+,：打开 / 关闭悬浮设置小界面。
 */
function onGlobalKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.repeat || event.metaKey) return

  const key = event.key.toLowerCase()
  const inEditable = isEditableElement(event.target) || isEditableElement(document.activeElement)

  // 悬浮 CommandPalette（Ctrl+K）
  if (event.ctrlKey && !event.altKey && !event.shiftKey && key === 'k') {
    if (!copilotAllowed.value) return
    if (aiCoach.paletteOpen) {
      event.preventDefault()
      aiCoach.closePalette()
      return
    }
    if (hasOpenModal()) return
    event.preventDefault()
    aiCoach.openPalette()
    return
  }

  // 设置小界面（Ctrl+,）
  if (event.ctrlKey && !event.altKey && !event.shiftKey && key === ',') {
    if (settingsModal.open.value) {
      event.preventDefault()
      handleSettingsModalClose()
      return
    }
    if (hasOpenModal()) return
    event.preventDefault()
    settingsModal.openSettingsModal('general')
    return
  }

  if (hasOpenModal()) return

  // 自定义快捷键：Copilot 右侧侧边栏（默认 Ctrl+L）
  if (matchesShortcut(event, 'toggle_copilot')) {
    if (!copilotAllowed.value) return
    if (inEditable && !isComboAllowedInEditable(getShortcut('toggle_copilot'))) return
    event.preventDefault()
    toggleCopilotSidebar()
    return
  }

  // 自定义快捷键：跳转复习页（默认 Alt+R）
  if (matchesShortcut(event, 'open_review')) {
    if (inEditable && !isComboAllowedInEditable(getShortcut('open_review'))) return
    event.preventDefault()
    app.navigate('review')
    return
  }

  // 自定义快捷键：口语语音录入（默认 Alt+V）
  if (matchesShortcut(event, 'toggle_voice_input')) {
    if (inEditable && !isComboAllowedInEditable(getShortcut('toggle_voice_input'))) return
    event.preventDefault()
    window.dispatchEvent(new CustomEvent('mimir:toggle-voice-input'))
    return
  }

  // 宽屏精听页材料栏（Ctrl+Shift+B）
  if (event.ctrlKey && event.shiftKey && !event.altKey && key === 'b') {
    if (inEditable) return
    if (window.innerWidth < 1280 || activeWorkspaceRoute.value !== 'listening') return
    event.preventDefault()
    app.toggleLibrary()
    return
  }

  // 自定义快捷键：左侧导航栏（默认 Ctrl+B）
  if (matchesShortcut(event, 'toggle_sidebar')) {
    if (inEditable) return
    if (window.innerWidth < 900) return
    event.preventDefault()
    app.toggleSidebar()
  }
}

function updateViewport(): void {
  isWide.value = window.innerWidth >= 1280
}

watch(
  () => app.route,
  async (route) => {
    syncSettingsModalWithRoute(route)
    await nextTick()
    if (!isSettingsRoute(route)) {
      mainRef.value?.scrollTo({ top: 0, behavior: 'auto' })
    }
    updateTitle()
    void app.refreshOverview()
  },
)

let stopStudyTracker: (() => void) | null = null

onMounted(() => {
  syncRouteFromLocation()
  syncSettingsModalWithRoute(app.route)
  updateTitle()
  window.addEventListener('hashchange', onHashChange)
  window.addEventListener('keydown', onGlobalKeydown)
  window.addEventListener('resize', updateViewport)
  updateViewport()
  stopStudyTracker = startStudyTimeTracker()
  void app.refreshOverview()
  void pluginsStore.loadInstalled()
})

onBeforeUnmount(() => {
  stopStudyTracker?.()
  stopStudyTracker = null
  window.removeEventListener('hashchange', onHashChange)
  window.removeEventListener('keydown', onGlobalKeydown)
  window.removeEventListener('resize', updateViewport)
})
</script>

<template>
  <a href="#main-content" class="skip-link" @click.prevent="focusMain">跳到主要内容</a>
  <div class="app-shell">
    <AppSidebar v-if="!app.sidebarHidden" :inert="backgroundInert" />
    <div class="app-column" :inert="backgroundInert">
      <MobileHeader />
      <div class="desktop-chrome" role="region" aria-label="工作区侧栏控制">
        <div class="desktop-chrome__side desktop-chrome__side--left">
          <button
            type="button"
            class="chrome-toggle-btn ui-interactive"
            :class="{ 'is-active': !app.sidebarHidden }"
            :aria-label="app.sidebarHidden ? '显示侧边栏' : '隐藏侧边栏'"
            :title="`${app.sidebarHidden ? '显示左侧栏' : '隐藏左侧栏'}（${getShortcut('toggle_sidebar')}）`"
            @click="app.toggleSidebar()"
          >
            <PanelLeft :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
        </div>
        <div class="desktop-chrome__side desktop-chrome__side--right">
          <button
            v-if="showLibraryRestore"
            type="button"
            class="chrome-toggle-btn library-restore__btn ui-interactive"
            aria-label="显示材料栏"
            title="显示材料栏（Ctrl+Shift+B）"
            @click="app.setLibraryHidden(false)"
          >
            <PanelRightOpen :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="chrome-toggle-btn ui-interactive"
            :class="{ 'is-active': scratchpadOpen }"
            :aria-pressed="scratchpadOpen"
            aria-label="切换草稿纸侧边栏"
            title="草稿纸（Markdown 自动保存）"
            data-testid="scratchpad-toggle-desktop"
            @click="toggleScratchpad"
          >
            <NotebookPen :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
          <button
            v-if="copilotAllowed"
            type="button"
            class="chrome-toggle-btn ui-interactive"
            :class="{ 'is-active': copilotDrawer.open.value }"
            aria-label="切换 Copilot 侧边栏"
            :title="`Copilot 侧边栏（${getShortcut('toggle_copilot')}）`"
            @click="toggleCopilotSidebar()"
          >
            <PanelRight :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
        </div>
      </div>
      <!-- 移动端顶栏补充条：草稿纸入口（宽度 <900px 显示） -->
      <div class="mobile-workspace-bar" role="region" aria-label="草稿纸">
        <button
          type="button"
          class="mobile-workspace-btn ui-interactive"
          :class="{ 'is-active': scratchpadOpen }"
          :aria-pressed="scratchpadOpen"
          aria-label="切换草稿纸侧边栏"
          title="草稿纸"
          data-testid="scratchpad-toggle-mobile"
          @click="toggleScratchpad"
        >
          <NotebookPen :size="15" :stroke-width="1.75" aria-hidden="true" />
          <span>草稿纸</span>
        </button>
      </div>
      <main id="main-content" ref="mainRef" class="app-main" tabindex="-1">
        <div
          class="page-frame"
          :class="{
            'page-frame--full':
              activeWorkspaceRoute === 'listening' ||
              (activeWorkspaceRoute === 'books' && booksStore.inReadingPractice) ||
              (activeWorkspaceRoute === 'mock' && mockStore.inExam),
          }"
        >
          <Transition name="page" mode="out-in">
            <QuestionBankHub v-if="activeWorkspaceRoute === 'books'" key="books" />
            <MockExamHub v-else-if="activeWorkspaceRoute === 'mock'" key="mock" />
            <ListeningWorkspace v-else-if="activeWorkspaceRoute === 'listening'" key="listening" />
            <StudyPlan v-else-if="activeWorkspaceRoute === 'plan'" key="plan" />
            <WritingHub v-else-if="activeWorkspaceRoute === 'writing'" key="writing" />
            <SyntaxAnalysisView v-else-if="activeWorkspaceRoute === 'syntax'" key="syntax" />
            <SpeakingHub v-else-if="activeWorkspaceRoute === 'speaking'" key="speaking" />
            <VocabBook v-else-if="activeWorkspaceRoute === 'vocab'" key="vocab" />
            <AiCoach v-else-if="activeWorkspaceRoute === 'ai-cli'" key="ai-cli" />
            <ReviewView v-else key="review" />
          </Transition>
        </div>
      </main>
      <MobileNav />
    </div>
    <CopilotDrawer v-if="copilotAllowed" :inert="backgroundInert" />
    <ScratchpadDrawer v-if="scratchpadOpen" :inert="backgroundInert" @close="closeScratchpad" />
    <SelectionPopover v-if="lookupAllowed" />
    <ToastHost />
    <CommandPalette v-if="copilotAllowed" />
    <BookshelfModal />
    <AnalyticsModal />
    <SettingsModal @close="handleSettingsModalClose" />
    <OnboardingModal v-if="onboarding.open.value" />
  </div>
</template>

<style scoped>
.desktop-chrome {
  display: none;
  flex: none;
  align-items: center;
  justify-content: space-between;
  height: 40px;
  padding: 0 14px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
}

.desktop-chrome__side {
  display: flex;
  align-items: center;
  gap: 6px;
}

.chrome-toggle-btn {
  display: grid;
  flex: none;
  place-items: center;
  width: 30px;
  height: 30px;
  border: 1px solid transparent;
  border-radius: var(--ui-radius-sm);
  color: var(--text-muted);
}

.chrome-toggle-btn:hover {
  color: var(--text-primary);
}

.chrome-toggle-btn.is-active {
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
}

.mobile-workspace-bar {
  display: none;
  flex: none;
  align-items: center;
  gap: 8px;
  min-height: 40px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
}

.mobile-workspace-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  margin-left: auto;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    color 0.14s ease,
    border-color 0.14s ease;
}

.mobile-workspace-btn:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.mobile-workspace-btn.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.page-frame--full {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding-top: 20px;
  padding-bottom: 18px;
}

@media (min-width: 900px) {
  .desktop-chrome {
    display: flex;
  }
}

@media (max-width: 899px) {
  .mobile-workspace-bar {
    display: flex;
  }
}
</style>
