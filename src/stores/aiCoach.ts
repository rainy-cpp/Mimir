/**
 * AI CLI 教练全局状态（v1.3）。
 *
 * - 页面（#/ai-cli）与全局 CommandPalette 共用同一份会话消息（仅内存，不落库）；
 * - `send` 统一处理：防重入、trim 空输入、失败保留输入、消息 id 唯一；
 * - LLM 配置列表也在这里缓存，页面 / 面板 / 设置页共享，避免重复请求。
 */

import { defineStore } from 'pinia'
import { listLlmProfiles, queryAiCoach } from '@/api/ai_coach'
import {
  buildActiveMemoryContext,
  recordCopilotUsage,
  resetSessionUsage,
  useCopilotConfig,
} from '@/composables/useCopilotConfig'
import type { CoachHistoryTurn, CoachMessage, LlmProfile } from '@/types/ai_coach'
import { errorMessage } from '@/utils/errors'

let messageSequence = 0

function nextMessageId(): string {
  messageSequence += 1
  return `msg_${messageSequence}`
}

export interface AiCoachState {
  /** 全局 CommandPalette 是否打开。 */
  paletteOpen: boolean
  /** 当前会话的消息流（页面与面板共享，关闭面板不清空）。 */
  messages: CoachMessage[]
  /** 是否正在等待 AI 回复（防重入）。 */
  loading: boolean
  /** 最近一次失败的中文可读信息（成功后清空）。 */
  lastError: string | null
  /** 输入框草稿（页面与面板共享）。 */
  draft: string
  llmProfiles: LlmProfile[]
  llmProfilesLoaded: boolean
  llmProfilesLoading: boolean
  llmProfilesError: string | null
}

export const useAiCoachStore = defineStore('aiCoach', {
  state: (): AiCoachState => ({
    paletteOpen: false,
    messages: [],
    loading: false,
    lastError: null,
    draft: '',
    llmProfiles: [],
    llmProfilesLoaded: false,
    llmProfilesLoading: false,
    llmProfilesError: null,
  }),

  getters: {
    /** 默认 LLM 配置（后端保证有配置时存在默认；无默认视为未配置）。 */
    defaultProfile(state): LlmProfile | null {
      return state.llmProfiles.find((profile) => profile.isDefault) ?? null
    },
    llmConfigured(): boolean {
      return this.defaultProfile !== null
    },
    hasMessages: (state): boolean => state.messages.length > 0,
  },

  actions: {
    openPalette(): void {
      this.paletteOpen = true
    },

    closePalette(): void {
      this.paletteOpen = false
    },

    togglePalette(): void {
      this.paletteOpen = !this.paletteOpen
    },

    setDraft(value: string): void {
      this.draft = value ?? ''
    },

    clearMessages(): void {
      this.messages = []
      this.lastError = null
      resetSessionUsage()
    },

    /** 由设置页在读取 / 保存 / 删除后写入，保持页面与面板的 LLM 状态同步。 */
    setLlmProfiles(profiles: LlmProfile[]): void {
      this.llmProfiles = Array.isArray(profiles) ? profiles.slice() : []
      this.llmProfilesLoaded = true
      this.llmProfilesError = null
    },

    /**
     * 读取 LLM 配置（带缓存）。页面与面板同时调用时只发一次请求；
     * 失败不抛错，只记录 `llmProfilesError`，UI 仍可离线使用斜杠指令。
     */
    async ensureLlmProfiles(force = false): Promise<void> {
      if (this.llmProfilesLoading) return
      if (this.llmProfilesLoaded && !force) return
      this.llmProfilesLoading = true
      this.llmProfilesError = null
      try {
        const profiles = await listLlmProfiles()
        this.llmProfiles = Array.isArray(profiles) ? profiles : []
        this.llmProfilesLoaded = true
      } catch (error) {
        this.llmProfilesError = errorMessage(error, '读取 LLM 配置失败')
      } finally {
        this.llmProfilesLoading = false
      }
    },

    /**
     * 发送一条教练请求。
     * @param input 不传则使用共享草稿 `draft`；快捷指令 / 补全可直接传入。
     * @returns 是否成功获得回复；空输入、重入或请求失败返回 false。
     */
    async send(input?: string): Promise<boolean> {
      const text = (input ?? this.draft ?? '').trim()
      if (!text || this.loading) return false

      const { activePreset } = useCopilotConfig()
      const preset = activePreset.value
      const maxHistoryMessages = Math.max(0, preset.maxHistoryTurns) * 2
      const history: CoachHistoryTurn[] =
        maxHistoryMessages > 0
          ? this.messages
              .filter((m) => !m.error && m.content.trim().length > 0)
              .slice(-maxHistoryMessages)
              .map((m) => ({ role: m.role, content: m.content }))
          : []
      const memoryContext = preset.includeMemory ? buildActiveMemoryContext() : ''

      this.messages.push({
        id: nextMessageId(),
        role: 'user',
        content: text,
        createdAt: Date.now(),
      })
      this.loading = true
      this.lastError = null
      this.draft = ''

      try {
        const response = await queryAiCoach({
          input: text,
          systemPrompt: preset.systemPrompt,
          memoryContext: memoryContext || undefined,
          history,
          temperature: preset.temperature,
          includeSnapshot: preset.includeSnapshot,
        })
        const reply = (response?.markdownReply ?? '').trim()
        if (response?.usage) {
          recordCopilotUsage(response.usage, response.modelName ?? this.defaultProfile?.modelName)
        }
        this.messages.push({
          id: nextMessageId(),
          role: 'assistant',
          content: reply || 'Copilot 暂时没有返回内容，请稍后再试一次。',
          commandType: response?.commandType === 'slash_command' ? 'slash_command' : 'chat',
          snapshotUsed: Boolean(response?.snapshotUsed),
          usage: response?.usage,
          modelName: response?.modelName ?? this.defaultProfile?.modelName,
          createdAt: Date.now(),
        })
        return true
      } catch (error) {
        const message = errorMessage(error, 'Copilot 暂时无法回答，请稍后重试')
        this.lastError = message
        this.messages.push({
          id: nextMessageId(),
          role: 'assistant',
          content: '',
          error: message,
          createdAt: Date.now(),
        })
        // 失败时保留输入，方便用户修改后重试（不覆盖等待期间新输入的内容）。
        if (!this.draft.trim()) this.draft = text
        return false
      } finally {
        this.loading = false
      }
    },

    /** 快捷指令：等价于 send(command)。 */
    async runCommand(command: string): Promise<boolean> {
      return this.send(command)
    },
  },
})
