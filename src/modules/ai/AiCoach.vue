<script setup lang="ts">
/**
 * Copilot（副驾驶）主界面（#/ai-cli）：对标 Claude Code 的极简单栏对话布局。
 * 教程与指令手册已统一收纳至「设置 → 使用说明」。
 */
import { computed } from 'vue'
import { LoaderCircle, RotateCcw, Settings2, Trash2 } from 'lucide-vue-next'
import CoachConsole from '@/modules/ai/CoachConsole.vue'
import LearnerDiagnostics from '@/modules/ai/LearnerDiagnostics.vue'
import { useAiCoachStore } from '@/stores/aiCoach'
import { useAppStore } from '@/stores/app'

const app = useAppStore()
const aiCoach = useAiCoachStore()

void aiCoach.ensureLlmProfiles()

type LlmState = 'ready' | 'loading' | 'error' | 'unconfigured'
const llmState = computed<LlmState>(() => {
  if (aiCoach.defaultProfile) return 'ready'
  if (aiCoach.llmProfilesLoading) return 'loading'
  if (aiCoach.llmProfilesError) return 'error'
  return 'unconfigured'
})

const clearDisabled = computed(() => aiCoach.loading || aiCoach.messages.length === 0)

function clearConversation(): void {
  if (clearDisabled.value) return
  aiCoach.clearMessages()
}

function goSettings(): void {
  app.navigate('ai-settings')
}

function retryProfiles(): void {
  void aiCoach.ensureLlmProfiles(true)
}
</script>

<template>
  <div class="copilot-page">
    <header class="copilot-header">
      <div class="copilot-header__left">
        <h1 class="copilot-header__title">Copilot</h1>
        <span class="copilot-header__tag">对话</span>
      </div>

      <div class="copilot-header__actions">
        <button
          v-if="llmState === 'error'"
          type="button"
          class="copilot-model-pill is-error"
          title="重新读取模型配置"
          @click="retryProfiles"
        >
          <RotateCcw :size="12" :stroke-width="1.75" aria-hidden="true" />
          <span>配置读取失败 · 重试</span>
        </button>
        <button
          v-else
          type="button"
          class="copilot-model-pill"
          :class="{ 'is-ready': llmState === 'ready' }"
          title="配置模型与提示词"
          @click="goSettings"
        >
          <LoaderCircle
            v-if="llmState === 'loading'"
            :size="12"
            class="animate-spin"
            aria-hidden="true"
          />
          <span
            v-else
            class="copilot-model-pill__dot"
            :class="{ 'is-ready': llmState === 'ready' }"
            aria-hidden="true"
          ></span>
          <span
            v-if="llmState === 'ready' && aiCoach.defaultProfile"
            class="truncate max-w-[180px]"
          >
            {{ aiCoach.defaultProfile.name }}
          </span>
          <span v-else-if="llmState === 'loading'">检查模型…</span>
          <span v-else>未配置模型</span>
          <Settings2 :size="12" :stroke-width="1.75" class="opacity-60" aria-hidden="true" />
        </button>

        <button
          type="button"
          class="btn btn-ghost btn-sm copilot-clear-btn"
          :disabled="clearDisabled"
          @click="clearConversation"
        >
          <Trash2 :size="14" :stroke-width="1.75" aria-hidden="true" />
          清空对话
        </button>
      </div>
    </header>

    <!-- 学情诊断：默认折叠、按需加载的四张图 + Copilot 压缩快照 + 错题下钻 -->
    <LearnerDiagnostics />

    <div class="copilot-body">
      <CoachConsole
        variant="page"
        :profile="aiCoach.defaultProfile"
        :llm-loading="aiCoach.llmProfilesLoading"
        :llm-error="aiCoach.llmProfilesError"
      />
    </div>
  </div>
</template>

<style scoped>
.copilot-page {
  display: flex;
  flex-direction: column;
  width: 100%;
  max-width: 780px;
  height: calc(100dvh - 80px);
  min-height: 520px;
  margin: 0 auto;
}

.copilot-header {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 16px;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border-subtle);
}

.copilot-header__left {
  display: flex;
  align-items: center;
  gap: 8px;
}

.copilot-header__title {
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 600;
  letter-spacing: -0.02em;
  line-height: 1.2;
}

.copilot-header__tag {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
}

.copilot-header__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.copilot-model-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 30px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.copilot-model-pill:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.copilot-model-pill.is-error {
  border-color: rgba(244, 63, 94, 0.3);
  color: #e11d48;
}

.copilot-model-pill__dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--text-faint);
}

.copilot-model-pill__dot.is-ready {
  background: #10b981;
}

.copilot-body {
  display: flex;
  flex: 1 1 0%;
  min-height: 0;
  padding-top: 8px;
}

@media (max-width: 899px) {
  .copilot-page {
    height: calc(100dvh - 150px);
    min-height: 440px;
  }
}
</style>
