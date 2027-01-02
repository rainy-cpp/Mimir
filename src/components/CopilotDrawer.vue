<script setup lang="ts">
/**
 * 全局右侧推挤式 Copilot 侧边栏（桌面端 360px 推挤分栏，窄屏悬浮覆盖）。
 * 自动感知当前路由与活跃学习内容，提供动态快捷提问胶囊。
 */
import { computed, watch } from 'vue'
import { ArrowUpRight, Trash2, X } from 'lucide-vue-next'
import BrandMark from '@/components/BrandMark.vue'
import { useCopilotDrawer } from '@/composables/useCopilotDrawer'
import CoachConsole from '@/modules/ai/CoachConsole.vue'
import { useAiCoachStore } from '@/stores/aiCoach'
import { useAppStore } from '@/stores/app'
import { useListeningStore } from '@/stores/listening'

interface ContextPrompt {
  label: string
  prompt: string
}

const app = useAppStore()
const aiCoach = useAiCoachStore()
const listening = useListeningStore()
const drawer = useCopilotDrawer()

watch(
  () => drawer.open.value,
  (isOpen) => {
    if (isOpen) void aiCoach.ensureLlmProfiles()
  },
)

const contextPrompts = computed<ContextPrompt[]>(() => {
  if (app.route === 'listening') {
    const sentence = listening.currentSentence?.content?.trim()
    const items: ContextPrompt[] = []
    if (sentence) {
      items.push({
        label: '精讲当前句',
        prompt: `请分析这句听力原句的连读/生词与句型难点：「${sentence}」`,
      })
    }
    items.push({ label: '错词诊断', prompt: '/weakness' })
    items.push({ label: '今日计划', prompt: '/plan' })
    return items.slice(0, 3)
  }

  if (app.route === 'writing') {
    return [
      { label: '写作薄弱项', prompt: '/weakness' },
      { label: '中译英练笔', prompt: '/drill education' },
      { label: '高分句式建议', prompt: '请给我 3 个适合雅思 Task 2 论证段的高分复杂句模板。' },
    ]
  }

  if (app.route === 'speaking') {
    return [
      { label: 'Part 2 框架', prompt: '请给我一个通用的雅思口语 Part 2 两分钟答题结构模板。' },
      { label: '近期弱点', prompt: '/weakness' },
      { label: '今日计划', prompt: '/plan' },
    ]
  }

  return [
    { label: '弱点诊断', prompt: '/weakness' },
    { label: '7天复盘', prompt: '/summary 7d' },
    { label: '30分钟计划', prompt: '/plan' },
  ]
})

function sendContextPrompt(prompt: string): void {
  if (aiCoach.loading) return
  void aiCoach.send(prompt)
}

function openFullCopilot(): void {
  drawer.closeCopilotDrawer()
  app.navigate('ai-cli')
}

function clearMessages(): void {
  if (aiCoach.loading || aiCoach.messages.length === 0) return
  aiCoach.clearMessages()
}
</script>

<template>
  <aside
    v-if="drawer.open.value"
    class="copilot-drawer"
    aria-label="Copilot 侧边栏"
    data-testid="copilot-drawer"
  >
    <header class="copilot-drawer__head">
      <div class="copilot-drawer__brand">
        <BrandMark :size="20" />
        <span class="copilot-drawer__title">Copilot</span>
        <span class="copilot-drawer__tag">对话</span>
      </div>
      <div class="copilot-drawer__actions">
        <button
          type="button"
          class="copilot-drawer__icon"
          title="清空对话"
          aria-label="清空对话"
          :disabled="aiCoach.loading || aiCoach.messages.length === 0"
          @click="clearMessages"
        >
          <Trash2 :size="14" :stroke-width="1.75" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="copilot-drawer__icon"
          title="打开完整页面"
          aria-label="打开 Copilot 完整页面"
          @click="openFullCopilot"
        >
          <ArrowUpRight :size="15" :stroke-width="1.75" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="copilot-drawer__icon"
          title="关闭 Copilot 侧边栏"
          aria-label="关闭 Copilot 侧边栏"
          @click="drawer.closeCopilotDrawer()"
        >
          <X :size="15" :stroke-width="1.75" aria-hidden="true" />
        </button>
      </div>
    </header>

    <div class="copilot-drawer__context" role="group" aria-label="当前页面快捷提问">
      <button
        v-for="item in contextPrompts"
        :key="item.label"
        type="button"
        class="copilot-drawer__chip"
        :disabled="aiCoach.loading"
        @click="sendContextPrompt(item.prompt)"
      >
        {{ item.label }}
      </button>
    </div>

    <div class="copilot-drawer__body">
      <CoachConsole
        variant="page"
        :profile="aiCoach.defaultProfile"
        :llm-loading="aiCoach.llmProfilesLoading"
        :llm-error="aiCoach.llmProfilesError"
      />
    </div>
  </aside>
</template>

<style scoped>
.copilot-drawer {
  display: flex;
  flex: 0 0 360px;
  flex-direction: column;
  width: 360px;
  height: 100%;
  border-left: 1px solid var(--border-subtle);
  background: var(--bg-surface);
  color: var(--text-primary);
  z-index: 45;
}

.copilot-drawer__head {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  height: 48px;
  padding: 0 12px 0 14px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.copilot-drawer__brand {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.copilot-drawer__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
}

.copilot-drawer__tag {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.copilot-drawer__actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.copilot-drawer__icon {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.copilot-drawer__icon:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.copilot-drawer__icon:disabled {
  opacity: 0.35;
}

.copilot-drawer__context {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  gap: 6px;
  padding: 8px 14px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.copilot-drawer__chip {
  height: 25px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.copilot-drawer__chip:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.copilot-drawer__body {
  display: flex;
  flex: 1 1 0%;
  min-height: 0;
  padding: 0 12px 8px;
}

@media (max-width: 899px) {
  .copilot-drawer {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    width: min(360px, 100vw);
    border-left: 1px solid var(--border-strong);
  }
}
</style>
