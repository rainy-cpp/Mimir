<script setup lang="ts">
/**
 * Copilot（副驾驶）对话核心：对标 Claude Code 的极简单栏对话流与底部悬浮输入框。
 * 复用同一个 Pinia store（useAiCoachStore），主页面、右侧抽屉与悬浮面板共享会话。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from 'vue'
import {
  AlertCircle,
  ArrowUp,
  Database,
  Gauge,
  LoaderCircle,
  RotateCcw,
  Settings2,
  Slash,
  Sparkles,
  Trash2,
} from 'lucide-vue-next'
import BrandMark from '@/components/BrandMark.vue'
import { calcCacheHitRate, useCopilotConfig } from '@/composables/useCopilotConfig'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { useAiCoachStore } from '@/stores/aiCoach'
import { useAppStore } from '@/stores/app'
import { COACH_COMMANDS, type CoachCommand, type LlmProfile } from '@/types/ai_coach'
import { formatTokensCompact, formatTokensExact, guessContextWindow } from '@/utils/llmProviders'
import { renderMarkdown } from '@/utils/markdown'

const props = withDefaults(
  defineProps<{
    variant?: 'page' | 'palette'
    profile?: LlmProfile | null
    llmLoading?: boolean
    llmError?: string | null
  }>(),
  { variant: 'page', profile: null, llmLoading: false, llmError: null },
)

const app = useAppStore()
const aiCoach = useAiCoachStore()
const copilot = useCopilotConfig()
const settingsModal = useSettingsModal()

const QUICK_CHIPS = ['/weakness', '/summary 7d', '/plan', '/drill education', '/help'] as const

const uid = useId()
const inputRef = ref<HTMLTextAreaElement | null>(null)
const messagesRef = ref<HTMLElement | null>(null)
const usageWrapRef = ref<HTMLElement | null>(null)
const suggestionsDismissed = ref(false)
const activeIndex = ref(0)

const usagePopoverOpen = ref(false)
const usageScope = ref<'session' | 'lifetime'>('session')

const activeUsageBucket = computed(() =>
  usageScope.value === 'session' ? copilot.sessionUsage.value : copilot.config.value.lifetimeUsage,
)
const activeCacheHitRate = computed(() => calcCacheHitRate(activeUsageBucket.value))
const contextLimit = computed(() =>
  guessContextWindow(props.profile?.modelName, props.profile?.baseUrl),
)
const contextPercent = computed(() => {
  const used = copilot.sessionUsage.value.lastPromptTokens
  if (used <= 0 || contextLimit.value <= 0) return 0
  return Math.min(100, Math.round((used / contextLimit.value) * 100))
})
const contextRingDash = computed(() => {
  const circumference = 2 * Math.PI * 6
  const filled = (contextPercent.value / 100) * circumference
  return `${filled.toFixed(1)} ${circumference.toFixed(1)}`
})

function toggleUsagePopover(): void {
  usagePopoverOpen.value = !usagePopoverOpen.value
}

function onDocumentClick(event: MouseEvent): void {
  if (!usagePopoverOpen.value) return
  const target = event.target as Node | null
  if (usageWrapRef.value && target && !usageWrapRef.value.contains(target)) {
    usagePopoverOpen.value = false
  }
}

function openAgentSettings(): void {
  usagePopoverOpen.value = false
  if (aiCoach.paletteOpen) aiCoach.closePalette()
  settingsModal.openSettingsModal('agent')
}

function onQuickPresetChange(event: Event): void {
  const select = event.target as HTMLSelectElement | null
  if (select?.value) copilot.setActivePreset(select.value)
}

function resetActiveUsage(): void {
  if (usageScope.value === 'session') copilot.resetSessionUsage()
  else copilot.resetLifetimeUsage()
}

onMounted(() => {
  document.addEventListener('click', onDocumentClick)
})

onBeforeUnmount(() => {
  document.removeEventListener('click', onDocumentClick)
})

const trimmedDraft = computed(() => aiCoach.draft.trim())
const suggestionToken = computed(() => {
  const draft = aiCoach.draft
  if (!draft.startsWith('/')) return ''
  if (/\s/.test(draft)) return ''
  return draft.toLowerCase()
})
const suggestions = computed<CoachCommand[]>(() => {
  const token = suggestionToken.value
  if (!token || suggestionsDismissed.value) return []
  if (token === '/') return COACH_COMMANDS
  return COACH_COMMANDS.filter((command) => command.command.toLowerCase().startsWith(token))
})
const isActiveConsole = computed(() => props.variant === 'palette' || !aiCoach.paletteOpen)
const showSuggestions = computed(() => isActiveConsole.value && suggestions.value.length > 0)
const activeSuggestionIndex = computed(() => {
  if (suggestions.value.length === 0) return 0
  return Math.min(Math.max(activeIndex.value, 0), suggestions.value.length - 1)
})
const activeSuggestion = computed<CoachCommand | null>(
  () => suggestions.value[activeSuggestionIndex.value] ?? null,
)
const canSend = computed(() => !aiCoach.loading && trimmedDraft.value.length > 0)

type LlmState = 'ready' | 'loading' | 'error' | 'unconfigured'
const llmState = computed<LlmState>(() => {
  if (props.profile) return 'ready'
  if (props.llmLoading) return 'loading'
  if (props.llmError) return 'error'
  return 'unconfigured'
})
const showOfflineNotice = computed(
  () => llmState.value === 'unconfigured' || llmState.value === 'error',
)

const suggestionListId = computed(() => `coach-suggestions-${uid}`)

function suggestionOptionId(index: number): string {
  return `coach-suggestion-${uid}-${index}`
}

function formatClock(timestamp: number): string {
  const date = new Date(timestamp)
  if (Number.isNaN(date.getTime())) return ''
  return `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`
}

function focusInput(): void {
  const element = inputRef.value
  if (!element) return
  element.focus()
  try {
    const length = element.value.length
    element.setSelectionRange(length, length)
  } catch {
    /* ignore */
  }
}

async function scrollToBottom(): Promise<void> {
  await nextTick()
  const element = messagesRef.value
  if (element) element.scrollTop = element.scrollHeight
}

watch(
  () => [aiCoach.messages.length, aiCoach.loading] as const,
  () => {
    void scrollToBottom()
  },
)

function onInput(event: Event): void {
  const target = event.target as HTMLTextAreaElement | null
  aiCoach.setDraft(target?.value ?? '')
  suggestionsDismissed.value = false
  activeIndex.value = 0
}

function applySuggestion(command: CoachCommand): void {
  aiCoach.setDraft(command.usage)
  suggestionsDismissed.value = true
  activeIndex.value = 0
  void nextTick(() => focusInput())
}

function onSuggestionHover(index: number): void {
  activeIndex.value = index
}

function keepInputFocus(): void {
  /* noop */
}

function moveActive(step: number): void {
  const count = suggestions.value.length
  if (count === 0) return
  activeIndex.value = (activeSuggestionIndex.value + step + count) % count
}

async function submit(): Promise<void> {
  if (aiCoach.loading) return
  const text = aiCoach.draft.trim()
  if (!text) {
    focusInput()
    return
  }
  suggestionsDismissed.value = true
  activeIndex.value = 0
  await aiCoach.send(text)
  await nextTick()
  focusInput()
}

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing || event.keyCode === 229) return
  const list = showSuggestions.value ? suggestions.value : []

  if (list.length > 0) {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      moveActive(1)
      return
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      moveActive(-1)
      return
    }
    if (event.key === 'Tab') {
      event.preventDefault()
      event.stopPropagation()
      const chosen = activeSuggestion.value
      if (chosen) applySuggestion(chosen)
      return
    }
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      suggestionsDismissed.value = true
      return
    }
    if (event.key === 'Enter' && !event.shiftKey) {
      const chosen = activeSuggestion.value
      if (chosen) {
        event.preventDefault()
        if (chosen.usage.toLowerCase() === trimmedDraft.value.toLowerCase()) {
          suggestionsDismissed.value = true
          void submit()
        } else {
          event.stopPropagation()
          applySuggestion(chosen)
        }
        return
      }
    }
  }

  if (event.key === 'Enter' && !event.shiftKey) {
    event.preventDefault()
    void submit()
  }
}

function useChip(command: string): void {
  if (aiCoach.loading) return
  suggestionsDismissed.value = true
  activeIndex.value = 0
  void aiCoach.send(command)
  void nextTick(() => focusInput())
}

function clearConversation(): void {
  if (aiCoach.loading) return
  aiCoach.clearMessages()
  suggestionsDismissed.value = true
  activeIndex.value = 0
  void nextTick(() => focusInput())
}

function goSettings(): void {
  if (aiCoach.paletteOpen) aiCoach.closePalette()
  app.navigate('ai-settings')
}

defineExpose({
  focusInput,
  isSuggestionsOpen: () => showSuggestions.value,
})
</script>

<template>
  <section
    class="coach-console"
    :class="[`coach-console--${variant}`, { 'is-loading': aiCoach.loading }]"
    aria-label="AI 对话控制台"
  >
    <!-- 悬浮面板顶部的极简清空条 -->
    <div v-if="variant === 'palette' && aiCoach.messages.length > 0" class="coach-palette-bar">
      <span class="coach-palette-bar__status">
        {{ props.profile ? props.profile.name : '离线模式' }}
      </span>
      <button
        type="button"
        class="coach-clear"
        :disabled="aiCoach.loading || aiCoach.messages.length === 0"
        @click="clearConversation"
      >
        <Trash2 :size="13" :stroke-width="1.75" aria-hidden="true" />
        清空对话
      </button>
    </div>

    <!-- 对话消息流 -->
    <div
      ref="messagesRef"
      class="coach-messages scroll-soft"
      role="log"
      aria-live="polite"
      aria-label="Copilot 对话记录"
    >
      <!-- Claude Code 风格极简空态 -->
      <div v-if="aiCoach.messages.length === 0 && !aiCoach.loading" class="coach-welcome">
        <BrandMark :size="36" />
        <h2 class="coach-welcome__title">今天想一起复盘什么？</h2>
        <p class="coach-welcome__sub">输入问题，或使用快捷指令读取本地学情快照</p>
        <div class="coach-welcome__chips" role="group" aria-label="快捷指令">
          <button
            v-for="chip in QUICK_CHIPS"
            :key="chip"
            type="button"
            class="coach-chip"
            :disabled="aiCoach.loading"
            @click="useChip(chip)"
          >
            {{ chip }}
          </button>
        </div>
      </div>

      <!-- eslint-disable vue/no-v-html -->
      <article
        v-for="message in aiCoach.messages"
        :key="message.id"
        class="coach-message"
        :class="[
          `coach-message--${message.role}`,
          { 'coach-message--error': Boolean(message.error) },
        ]"
      >
        <template v-if="message.role === 'user'">
          <div class="coach-user-bubble">
            <p class="coach-message__text">{{ message.content }}</p>
          </div>
        </template>

        <template v-else>
          <div class="coach-assistant-row">
            <div class="coach-assistant-avatar" aria-hidden="true">
              <BrandMark :size="22" />
            </div>
            <div class="coach-assistant-body">
              <header class="coach-message__meta">
                <span class="coach-message__who">Copilot</span>
                <template v-if="!message.error">
                  <span class="coach-tag">
                    {{ message.commandType === 'slash_command' ? '斜杠指令' : 'AI 对话' }}
                  </span>
                  <span v-if="message.snapshotUsed" class="coach-tag coach-tag--snapshot">
                    已用本地学情快照
                  </span>
                  <span
                    v-if="copilot.config.value.developerMode && message.usage"
                    class="coach-tag coach-tag--dev tabular-nums"
                  >
                    {{ formatTokensCompact(message.usage.totalTokens) }} tok
                    <template v-if="message.usage.tokensPerSec > 0">
                      · {{ message.usage.tokensPerSec }} tok/s
                    </template>
                    <template v-if="message.usage.elapsedMs > 0">
                      · {{ (message.usage.elapsedMs / 1000).toFixed(1) }}s
                    </template>
                  </span>
                </template>
                <span class="coach-message__time tabular-nums">{{
                  formatClock(message.createdAt)
                }}</span>
              </header>

              <div v-if="message.error" class="coach-message__error" role="alert">
                <AlertCircle
                  :size="15"
                  :stroke-width="1.75"
                  class="shrink-0 mt-0.5"
                  aria-hidden="true"
                />
                <p class="coach-message__error-text">{{ message.error }}</p>
              </div>
              <div v-else class="coach-markdown" v-html="renderMarkdown(message.content)"></div>
            </div>
          </div>
        </template>
      </article>
      <!-- eslint-enable vue/no-v-html -->

      <article
        v-if="aiCoach.loading"
        class="coach-message coach-message--assistant coach-message--loading"
        aria-label="Copilot 正在思考"
      >
        <div class="coach-assistant-row">
          <div class="coach-assistant-avatar" aria-hidden="true">
            <BrandMark :size="22" />
          </div>
          <div class="coach-assistant-body">
            <header class="coach-message__meta">
              <span class="coach-message__who">Copilot</span>
              <span class="coach-tag">思考中…</span>
            </header>
            <div class="coach-typing" aria-hidden="true">
              <span></span>
              <span></span>
              <span></span>
            </div>
            <p class="sr-only">思考中…</p>
          </div>
        </div>
      </article>
    </div>

    <!-- Claude Code 风格底部输入区 -->
    <footer class="coach-footer">
      <div
        v-if="aiCoach.messages.length > 0"
        class="coach-inline-chips"
        role="group"
        aria-label="快捷指令"
      >
        <button
          v-for="chip in QUICK_CHIPS"
          :key="chip"
          type="button"
          class="coach-chip coach-chip--sm"
          :disabled="aiCoach.loading"
          @click="useChip(chip)"
        >
          {{ chip }}
        </button>
      </div>

      <form class="coach-composer" novalidate @submit.prevent="submit">
        <div v-if="showSuggestions" class="coach-suggestions">
          <ul
            :id="suggestionListId"
            class="coach-suggestions__list"
            role="listbox"
            aria-label="斜杠指令建议"
          >
            <li v-for="(command, index) in suggestions" :key="command.command" role="presentation">
              <button
                :id="suggestionOptionId(index)"
                type="button"
                class="coach-suggestion"
                :class="{ 'is-active': index === activeSuggestionIndex }"
                role="option"
                tabindex="-1"
                :aria-selected="index === activeSuggestionIndex"
                @mouseenter="onSuggestionHover(index)"
                @mousedown.prevent="keepInputFocus"
                @click="applySuggestion(command)"
              >
                <span class="coach-suggestion__cmd">{{ command.usage }}</span>
                <span class="coach-suggestion__desc">{{ command.description }}</span>
              </button>
            </li>
          </ul>
        </div>

        <textarea
          ref="inputRef"
          class="coach-input"
          :value="aiCoach.draft"
          rows="2"
          placeholder="向 Copilot 提问，或输入 / 调用指令…"
          aria-label="向 Copilot 提问"
          :aria-expanded="showSuggestions ? 'true' : 'false'"
          :aria-controls="showSuggestions ? suggestionListId : undefined"
          :aria-activedescendant="
            showSuggestions ? suggestionOptionId(activeSuggestionIndex) : undefined
          "
          :disabled="aiCoach.loading"
          @input="onInput"
          @keydown="onKeydown"
        ></textarea>

        <div class="coach-composer__bar">
          <div class="coach-composer__hints">
            <span class="coach-composer__hint">
              <Slash :size="12" :stroke-width="1.75" aria-hidden="true" />
              指令
            </span>
            <label class="coach-preset-picker" title="切换 Agent 预设">
              <Sparkles :size="11" aria-hidden="true" />
              <select
                :value="copilot.activePreset.value.id"
                class="coach-preset-select"
                aria-label="选择 Agent 预设"
                @change="onQuickPresetChange"
              >
                <option v-for="p in copilot.config.value.presets" :key="p.id" :value="p.id">
                  {{ p.name }}
                </option>
              </select>
            </label>
            <a
              v-if="showOfflineNotice"
              href="#/ai-settings"
              class="coach-offline coach-offline__cta"
              @click.prevent="goSettings"
            >
              离线模式 · 去配置模型
            </a>
            <span v-else-if="props.profile" class="coach-composer__model">
              {{ props.profile.modelName }}
            </span>
          </div>

          <button
            type="submit"
            class="coach-send"
            :disabled="!canSend"
            aria-label="发送"
            title="发送（Enter）"
          >
            <LoaderCircle
              v-if="aiCoach.loading"
              :size="15"
              class="animate-spin"
              aria-hidden="true"
            />
            <ArrowUp v-else :size="16" :stroke-width="2" aria-hidden="true" />
          </button>
        </div>
      </form>

      <!-- DeepSeek Harness 风格底部 Token 状态条与悬浮用量卡（仿第二张图） -->
      <div ref="usageWrapRef" class="harness-bar">
        <span class="harness-metric tabular-nums">
          <Gauge :size="13" :stroke-width="1.75" aria-hidden="true" />
          <span>{{ activeUsageBucket.turns }} 轮</span>
          <template v-if="activeUsageBucket.lastTokensPerSec > 0">
            <span aria-hidden="true">·</span>
            <span>{{ activeUsageBucket.lastTokensPerSec }} tok/s</span>
          </template>
        </span>

        <button
          type="button"
          class="harness-token-pill tabular-nums"
          :class="{ 'is-open': usagePopoverOpen }"
          :aria-expanded="usagePopoverOpen"
          aria-label="查看 Token 用量明细"
          @click.stop="toggleUsagePopover"
        >
          <Database :size="13" :stroke-width="1.75" aria-hidden="true" />
          <span>{{ formatTokensCompact(activeUsageBucket.totalTokens) }} tok</span>
          <span aria-hidden="true">·</span>
          <span>缓存命中 {{ activeCacheHitRate }}%</span>
        </button>

        <span
          class="harness-ctx tabular-nums"
          :title="`最近一次输入上下文约 ${formatTokensExact(copilot.sessionUsage.value.lastPromptTokens)} / ${formatTokensExact(contextLimit)} tok`"
        >
          <svg class="harness-ring" viewBox="0 0 16 16" aria-hidden="true">
            <circle cx="8" cy="8" r="6" class="harness-ring__track" />
            <circle
              cx="8"
              cy="8"
              r="6"
              class="harness-ring__fill"
              :stroke-dasharray="contextRingDash"
            />
          </svg>
          <span>{{ contextPercent }}%</span>
        </span>

        <button
          type="button"
          class="harness-settings-btn"
          title="Agent 预设与导入记忆"
          aria-label="打开 Agent 预设与记忆设置"
          @click="openAgentSettings"
        >
          <Settings2 :size="13" aria-hidden="true" />
        </button>

        <!-- Token 用量悬浮详情卡片（仿第二张图） -->
        <div
          v-if="usagePopoverOpen"
          class="token-popover"
          role="dialog"
          aria-label="Token 用量详情"
          @click.stop
        >
          <div class="token-popover__head">
            <span class="token-popover__title">
              <Database :size="15" :stroke-width="1.8" aria-hidden="true" />
              <span>Token 用量</span>
            </span>
            <strong class="token-popover__total tabular-nums">
              {{ formatTokensExact(activeUsageBucket.totalTokens) }} tok
            </strong>
          </div>

          <div class="token-popover__rows">
            <div class="token-popover__row">
              <span>缓存命中</span>
              <span class="tabular-nums">{{ activeCacheHitRate }}%</span>
            </div>
            <div class="token-popover__row">
              <span>未缓存输入</span>
              <span class="tabular-nums"
                >{{ formatTokensExact(activeUsageBucket.uncachedInputTokens) }} tok</span
              >
            </div>
            <div class="token-popover__row">
              <span>缓存读取</span>
              <span class="tabular-nums"
                >{{ formatTokensExact(activeUsageBucket.cachedTokens) }} tok</span
              >
            </div>
            <div class="token-popover__row">
              <span>输出</span>
              <span class="tabular-nums"
                >{{ formatTokensExact(activeUsageBucket.completionTokens) }} tok</span
              >
            </div>
          </div>

          <div class="token-popover__foot">
            <div class="token-popover__scope" role="tablist" aria-label="统计范围">
              <button
                type="button"
                role="tab"
                class="token-popover__scope-btn"
                :class="{ 'is-active': usageScope === 'session' }"
                :aria-selected="usageScope === 'session'"
                @click="usageScope = 'session'"
              >
                本次会话
              </button>
              <button
                type="button"
                role="tab"
                class="token-popover__scope-btn"
                :class="{ 'is-active': usageScope === 'lifetime' }"
                :aria-selected="usageScope === 'lifetime'"
                @click="usageScope = 'lifetime'"
              >
                历史累计
              </button>
            </div>
            <button
              v-if="activeUsageBucket.totalTokens > 0"
              type="button"
              class="token-popover__reset"
              @click="resetActiveUsage"
            >
              <RotateCcw :size="11" aria-hidden="true" />
              <span>清零</span>
            </button>
          </div>
        </div>
      </div>
    </footer>
  </section>
</template>

<style scoped>
.coach-console {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.coach-palette-bar {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  padding: 6px 18px;
  border-bottom: 1px solid var(--border-subtle);
}

.coach-palette-bar__status {
  color: var(--text-muted);
  font-size: 11.5px;
}

.coach-clear {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 26px;
  padding: 0 9px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 11.5px;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.coach-clear:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.coach-clear:disabled {
  opacity: 0.4;
}

/* Message stream */
.coach-messages {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  gap: 20px;
  min-height: 0;
  overflow-y: auto;
  padding: 20px 6px;
}

.coach-console--palette .coach-messages {
  padding: 18px 20px;
}

/* Welcome state */
.coach-welcome {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: 24px 12px;
  text-align: center;
}

.coach-welcome__title {
  margin-top: 14px;
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 600;
  letter-spacing: -0.02em;
}

.coach-welcome__sub {
  margin-top: 5px;
  color: var(--text-muted);
  font-size: 13px;
}

.coach-welcome__chips {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 7px;
  margin-top: 20px;
  max-width: 520px;
}

.coach-chip {
  display: inline-flex;
  align-items: center;
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 12px;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.coach-chip:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.coach-chip--sm {
  height: 26px;
  padding: 0 10px;
  font-size: 11.5px;
}

/* User message */
.coach-message--user {
  display: flex;
  justify-content: flex-end;
}

.coach-user-bubble {
  max-width: min(82%, 560px);
  padding: 10px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px 18px 6px 18px;
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.coach-message__text {
  font-size: 14px;
  line-height: 1.6;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* Assistant message (Claude Code borderless editorial style) */
.coach-assistant-row {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
}

.coach-assistant-avatar {
  flex: none;
  padding-top: 2px;
}

.coach-assistant-body {
  flex: 1 1 auto;
  min-width: 0;
}

.coach-message__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin-bottom: 6px;
}

.coach-message__who {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
}

.coach-tag {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 500;
}

.coach-tag--snapshot {
  background: var(--accent-soft);
  color: var(--accent);
}

.coach-message__time {
  margin-left: auto;
  color: var(--text-faint);
  font-size: 11px;
}

.coach-message__error {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid rgba(244, 63, 94, 0.28);
  border-radius: 12px;
  background: rgba(244, 63, 94, 0.08);
  color: #be123c;
  font-size: 13px;
  line-height: 1.55;
}

:global(.dark) .coach-message__error {
  color: #fecdd3;
}

/* Markdown typography */
.coach-markdown {
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.72;
  overflow-wrap: anywhere;
}

.coach-markdown :deep(h1),
.coach-markdown :deep(h2),
.coach-markdown :deep(h3) {
  margin: 14px 0 6px;
  color: var(--text-primary);
  font-weight: 600;
  line-height: 1.35;
}

.coach-markdown :deep(h2) {
  font-size: 15.5px;
}
.coach-markdown :deep(h3) {
  font-size: 14.5px;
}
.coach-markdown :deep(p + p) {
  margin-top: 8px;
}
.coach-markdown :deep(ul),
.coach-markdown :deep(ol) {
  margin: 8px 0;
  padding-left: 20px;
}
.coach-markdown :deep(ul) {
  list-style: disc;
}
.coach-markdown :deep(ol) {
  list-style: decimal;
}
.coach-markdown :deep(li + li) {
  margin-top: 4px;
}
.coach-markdown :deep(code) {
  padding: 1px 5px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 12.5px;
}
.coach-markdown :deep(blockquote) {
  margin: 8px 0;
  padding: 4px 12px;
  border-left: 2px solid var(--accent);
  color: var(--text-secondary);
}

/* Typing indicator */
.coach-typing {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 6px 0;
}

.coach-typing span {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--accent);
  opacity: 0.45;
}

.coach-typing span:nth-child(2) {
  opacity: 0.7;
}
.coach-typing span:nth-child(3) {
  opacity: 0.95;
}

/* Footer composer */
.coach-footer {
  flex: none;
  padding: 8px 0 4px;
}

.coach-console--palette .coach-footer {
  padding: 8px 18px 14px;
}

.coach-inline-chips {
  display: flex;
  flex-wrap: nowrap;
  gap: 6px;
  margin-bottom: 8px;
  overflow-x: auto;
  scrollbar-width: none;
}

.coach-inline-chips::-webkit-scrollbar {
  display: none;
}

.coach-composer {
  position: relative;
  display: flex;
  flex-direction: column;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  transition: border-color 0.14s ease;
}

.coach-composer:focus-within {
  border-color: var(--accent);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.coach-suggestions {
  position: absolute;
  right: 0;
  bottom: calc(100% + 6px);
  left: 0;
  z-index: 20;
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.coach-suggestions__list {
  display: flex;
  flex-direction: column;
  padding: 4px;
}

.coach-suggestion {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  padding: 8px 10px;
  border-radius: 8px;
  color: var(--text-secondary);
  text-align: left;
  transition: background-color 0.12s ease;
}

.coach-suggestion.is-active {
  background: var(--accent-soft);
  color: var(--accent);
}

.coach-suggestion__cmd {
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 12.5px;
  font-weight: 600;
  white-space: nowrap;
}

.coach-suggestion__desc {
  color: var(--text-muted);
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.coach-input {
  width: 100%;
  min-height: 48px;
  max-height: 160px;
  padding: 12px 14px 4px;
  border: none;
  background: transparent;
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.55;
  resize: none;
  outline: none;
}

.coach-input::placeholder {
  color: var(--text-faint);
}

.coach-composer__bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 6px 10px 8px 14px;
}

.coach-composer__hints {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.coach-composer__hint {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  color: var(--text-faint);
  font-size: 11.5px;
}

.coach-composer__model {
  color: var(--text-muted);
  font-size: 11.5px;
  white-space: nowrap;
}

.coach-offline__cta {
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 500;
}

.coach-offline__cta:hover {
  text-decoration: underline;
  text-underline-offset: 3px;
}

.coach-send {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 999px;
  background: var(--accent);
  color: var(--accent-solid-fg);
  transition:
    background-color 0.14s ease,
    opacity 0.14s ease;
}

.coach-send:hover:not(:disabled) {
  background: var(--accent-hover);
}

.coach-send:disabled {
  background: var(--bg-subtle);
  color: var(--text-faint);
}

.coach-tag--dev {
  background: var(--bg-subtle);
  color: var(--text-muted);
}

.coach-preset-picker {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 11px;
}

.coach-preset-select {
  max-width: 116px;
  border: 0;
  background: transparent;
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 500;
  outline: none;
  cursor: pointer;
}

/* ---------------- DeepSeek Harness 底部 Token 状态条与悬浮卡片 ---------------- */
.harness-bar {
  position: relative;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin-top: 7px;
  padding: 0 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.harness-metric {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  white-space: nowrap;
}

.harness-token-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.harness-token-pill:hover,
.harness-token-pill.is-open {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.harness-ctx {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  white-space: nowrap;
}

.harness-ring {
  width: 15px;
  height: 15px;
  transform: rotate(-90deg);
}

.harness-ring__track {
  fill: none;
  stroke: var(--border-subtle);
  stroke-width: 2.2;
}

.harness-ring__fill {
  fill: none;
  stroke: var(--text-muted);
  stroke-width: 2.2;
  stroke-linecap: round;
}

.harness-settings-btn {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  margin-left: auto;
  border-radius: 7px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.harness-settings-btn:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.token-popover {
  position: absolute;
  right: 0;
  bottom: calc(100% + 8px);
  z-index: 40;
  width: min(296px, calc(100vw - 32px));
  padding: 14px 16px 12px;
  border: 1px solid var(--border-strong);
  border-radius: var(--ui-radius-lg);
  background: var(--ui-bg-container-high);
  color: var(--text-primary);
}

.token-popover__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-bottom: 10px;
  border-bottom: 1px solid var(--border-subtle);
}

.token-popover__title {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
}

.token-popover__total {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 700;
}

.token-popover__rows {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 11px 0;
}

.token-popover__row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12.5px;
  color: var(--text-secondary);
}

.token-popover__row span:first-child {
  color: var(--text-muted);
}

.token-popover__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 9px;
  border-top: 1px solid var(--border-subtle);
}

.token-popover__scope {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-subtle);
}

.token-popover__scope-btn {
  height: 22px;
  padding: 0 8px;
  border-radius: 6px;
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
}

.token-popover__scope-btn.is-active {
  background: var(--bg-surface);
  color: var(--text-primary);
}

.token-popover__reset {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 11px;
  transition:
    color 0.14s ease,
    border-color 0.14s ease;
}

.token-popover__reset:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}
</style>
