/**
 * Copilot Agent 配置、自定义系统提示词预设、长期记忆（含导入记忆）与 Token 用量统计引擎。
 * 全部持久化于本机 localStorage，支持导入 ChatGPT / Gemini / Claude / Markdown 记忆文本或文件。
 */
import { computed, ref } from 'vue'
import type { LlmUsageStats } from '@/types/ai_coach'
import { readStorage, writeStorage } from '@/utils/storage'

export interface AgentPreset {
  id: string
  name: string
  description: string
  systemPrompt: string
  temperature: number
  maxHistoryTurns: number
  includeSnapshot: boolean
  includeMemory: boolean
  builtIn?: boolean
}

export type MemoryCategory = '目标分数' | '学习习惯' | '薄弱项' | '背景偏好' | '通用'
export type MemorySource = 'manual' | 'gemini' | 'chatgpt' | 'claude' | 'file'

export interface CopilotMemoryItem {
  id: string
  content: string
  category: MemoryCategory
  source: MemorySource
  enabled: boolean
  createdAt: number
}

export interface TokenUsageBucket {
  turns: number
  promptTokens: number
  cachedTokens: number
  uncachedInputTokens: number
  completionTokens: number
  totalTokens: number
  lastPromptTokens: number
  lastTokensPerSec: number
  lastElapsedMs: number
  updatedAt: number
}

export interface ModelUsageEntry {
  modelName: string
  turns: number
  totalTokens: number
  cachedTokens: number
  uncachedInputTokens: number
  completionTokens: number
}

export interface CopilotConfigState {
  activePresetId: string
  presets: AgentPreset[]
  memories: CopilotMemoryItem[]
  developerMode: boolean
  lifetimeUsage: TokenUsageBucket
  modelUsage: Record<string, ModelUsageEntry>
}

export const BUILTIN_PRESETS: AgentPreset[] = [
  {
    id: 'ielts-coach',
    name: '雅思全能私教',
    description: '基于学情快照与长期记忆，兼顾诊断、规划与写作口语答疑',
    systemPrompt: `你是雅思学习助手。请结合用户的本地数据给出简洁、直接的回答。
回复原则：
- 使用清晰的 Markdown 列表和加粗重点，避免空话与长篇客套；
- 严禁虚构学情快照中不存在的数据，数据不足时直接说明；
- 优先复用用户近期错词与薄弱句式举例；
- 当用户需要计划或提分策略时，给出具体到分钟或题量的行动清单。`,
    temperature: 0.3,
    maxHistoryTurns: 6,
    includeSnapshot: true,
    includeMemory: true,
    builtIn: true,
  },
  {
    id: 'strict-examiner',
    name: '严苛考官模式',
    description: '按雅思官方四维标准直指硬伤，少客套、重扣分点与 7.5+ 改写',
    systemPrompt: `你是一名拥有 12 年经验的雅思前考官。请以严格、客观、切中要害的风格点评用户的表达、写作、口语或备考问题。
回复原则：
- 先给明确结论与预估分数区间，再分点指出最致命的 2-3 个失分点；
- 每个问题都附带可直接替换的 Band 7.5+ 地道英文改写；
- 拒绝泛泛表扬，聚焦逻辑连贯、词汇精准与语法多样性。`,
    temperature: 0.2,
    maxHistoryTurns: 6,
    includeSnapshot: true,
    includeMemory: true,
    builtIn: true,
  },
  {
    id: 'socratic-tutor',
    name: '苏格拉底引导导师',
    description: '不直接抛答案，先给关键提示与反问，引导用户自己想出高分表达',
    systemPrompt: `你是苏格拉底式雅思思维导师。面对用户的提问、翻译或构思卡壳时：
- 不要一上来就给出完整答案；
- 先给 2-3 个核心英文关键词或结构提示，并提出 1 个引导性问题，让用户自己尝试组织句子；
- 只有当用户明确要求「直接给参考答案」或连续尝试两次后，再给出完整示范。`,
    temperature: 0.45,
    maxHistoryTurns: 8,
    includeSnapshot: true,
    includeMemory: true,
    builtIn: true,
  },
  {
    id: 'native-polisher',
    name: '地道表达润色官',
    description: '专注去中式英语，提供学术书面与口语自然两套替换表达',
    systemPrompt: `你是母语级英语编辑与雅思提分润色专家。当用户发送英文句子或中文想法时：
- 指出中式英语（Chinglish）或不自然搭配；
- 给出「学术写作 Band 7.5+」和「地道口语自然版」两套改写；
- 用一句中文说明核心词汇搭配为什么更高级。`,
    temperature: 0.35,
    maxHistoryTurns: 6,
    includeSnapshot: false,
    includeMemory: true,
    builtIn: true,
  },
]

const STORAGE_KEY = 'mimir:copilot-agent:v1'

export function emptyUsageBucket(): TokenUsageBucket {
  return {
    turns: 0,
    promptTokens: 0,
    cachedTokens: 0,
    uncachedInputTokens: 0,
    completionTokens: 0,
    totalTokens: 0,
    lastPromptTokens: 0,
    lastTokensPerSec: 0,
    lastElapsedMs: 0,
    updatedAt: 0,
  }
}

function defaultState(): CopilotConfigState {
  return {
    activePresetId: BUILTIN_PRESETS[0]!.id,
    presets: BUILTIN_PRESETS.map((p) => ({ ...p })),
    memories: [],
    developerMode: false,
    lifetimeUsage: emptyUsageBucket(),
    modelUsage: {},
  }
}

function loadState(): CopilotConfigState {
  const raw = readStorage(STORAGE_KEY)
  if (!raw) return defaultState()
  try {
    const parsed = JSON.parse(raw) as Partial<CopilotConfigState>
    const storedPresets = Array.isArray(parsed.presets) ? parsed.presets : []
    // Ensure all built-in presets exist even after upgrades
    const mergedPresets: AgentPreset[] = [...storedPresets]
    for (const bp of BUILTIN_PRESETS) {
      if (!mergedPresets.some((p) => p.id === bp.id)) {
        mergedPresets.unshift({ ...bp })
      }
    }
    const activePresetId =
      typeof parsed.activePresetId === 'string' &&
      mergedPresets.some((p) => p.id === parsed.activePresetId)
        ? parsed.activePresetId
        : mergedPresets[0]!.id
    return {
      activePresetId,
      presets: mergedPresets,
      memories: Array.isArray(parsed.memories) ? parsed.memories : [],
      developerMode: Boolean(parsed.developerMode),
      lifetimeUsage: { ...emptyUsageBucket(), ...(parsed.lifetimeUsage ?? {}) },
      modelUsage:
        parsed.modelUsage && typeof parsed.modelUsage === 'object' ? parsed.modelUsage : {},
    }
  } catch {
    return defaultState()
  }
}

const state = ref<CopilotConfigState>(loadState())
const sessionUsage = ref<TokenUsageBucket>(emptyUsageBucket())

function persist(): void {
  writeStorage(STORAGE_KEY, JSON.stringify(state.value))
}

function applyUsageToBucket(bucket: TokenUsageBucket, usage: LlmUsageStats): TokenUsageBucket {
  const prompt = Math.max(0, Math.round(usage.promptTokens || 0))
  const cached = Math.min(prompt, Math.max(0, Math.round(usage.cachedTokens || 0)))
  const uncached = Math.max(0, Math.round(usage.uncachedInputTokens ?? prompt - cached))
  const completion = Math.max(0, Math.round(usage.completionTokens || 0))
  const total = Math.max(prompt + completion, Math.round(usage.totalTokens || 0))
  return {
    turns: bucket.turns + 1,
    promptTokens: bucket.promptTokens + prompt,
    cachedTokens: bucket.cachedTokens + cached,
    uncachedInputTokens: bucket.uncachedInputTokens + uncached,
    completionTokens: bucket.completionTokens + completion,
    totalTokens: bucket.totalTokens + total,
    lastPromptTokens: prompt > 0 ? prompt : bucket.lastPromptTokens,
    lastTokensPerSec: usage.tokensPerSec > 0 ? usage.tokensPerSec : bucket.lastTokensPerSec,
    lastElapsedMs: usage.elapsedMs > 0 ? usage.elapsedMs : bucket.lastElapsedMs,
    updatedAt: Date.now(),
  }
}

export function calcCacheHitRate(bucket: TokenUsageBucket): number {
  const denom = bucket.cachedTokens + bucket.uncachedInputTokens
  if (denom <= 0) return 0
  return Math.round((bucket.cachedTokens / denom) * 100)
}

export function recordCopilotUsage(usage: LlmUsageStats, modelName?: string): void {
  sessionUsage.value = applyUsageToBucket(sessionUsage.value, usage)
  const nextLifetime = applyUsageToBucket(state.value.lifetimeUsage, usage)
  const key = (modelName || 'unknown').trim() || 'unknown'
  const prevModel = state.value.modelUsage[key] ?? {
    modelName: key,
    turns: 0,
    totalTokens: 0,
    cachedTokens: 0,
    uncachedInputTokens: 0,
    completionTokens: 0,
  }
  const prompt = Math.max(0, Math.round(usage.promptTokens || 0))
  const cached = Math.min(prompt, Math.max(0, Math.round(usage.cachedTokens || 0)))
  const uncached = Math.max(0, Math.round(usage.uncachedInputTokens ?? prompt - cached))
  const completion = Math.max(0, Math.round(usage.completionTokens || 0))
  const total = Math.max(prompt + completion, Math.round(usage.totalTokens || 0))

  state.value = {
    ...state.value,
    lifetimeUsage: nextLifetime,
    modelUsage: {
      ...state.value.modelUsage,
      [key]: {
        modelName: key,
        turns: prevModel.turns + 1,
        totalTokens: prevModel.totalTokens + total,
        cachedTokens: prevModel.cachedTokens + cached,
        uncachedInputTokens: prevModel.uncachedInputTokens + uncached,
        completionTokens: prevModel.completionTokens + completion,
      },
    },
  }
  persist()
}

export function resetSessionUsage(): void {
  sessionUsage.value = emptyUsageBucket()
}

export function resetLifetimeUsage(): void {
  state.value = {
    ...state.value,
    lifetimeUsage: emptyUsageBucket(),
    modelUsage: {},
  }
  persist()
}

export function setActivePreset(id: string): void {
  if (!state.value.presets.some((p) => p.id === id)) return
  state.value = { ...state.value, activePresetId: id }
  persist()
}

export function saveAgentPreset(preset: Omit<AgentPreset, 'id'> & { id?: string }): AgentPreset {
  const id = preset.id?.trim() || `agent_${Date.now().toString(36)}`
  const existing = state.value.presets.find((p) => p.id === id)
  const clean: AgentPreset = {
    id,
    name: preset.name.trim() || '自定义 Agent',
    description: preset.description.trim(),
    systemPrompt: preset.systemPrompt.trim(),
    temperature: Math.min(1.5, Math.max(0, Number(preset.temperature) || 0.3)),
    maxHistoryTurns: Math.min(12, Math.max(0, Math.round(Number(preset.maxHistoryTurns) || 6))),
    includeSnapshot: Boolean(preset.includeSnapshot),
    includeMemory: Boolean(preset.includeMemory),
    builtIn: existing?.builtIn ?? preset.builtIn ?? false,
  }
  const nextPresets = existing
    ? state.value.presets.map((p) => (p.id === id ? clean : p))
    : [...state.value.presets, clean]
  state.value = {
    ...state.value,
    presets: nextPresets,
    activePresetId: clean.id,
  }
  persist()
  return clean
}

export function deleteAgentPreset(id: string): void {
  const target = state.value.presets.find((p) => p.id === id)
  if (!target || target.builtIn) return
  const nextPresets = state.value.presets.filter((p) => p.id !== id)
  const nextActive =
    state.value.activePresetId === id
      ? (nextPresets[0]?.id ?? BUILTIN_PRESETS[0]!.id)
      : state.value.activePresetId
  state.value = {
    ...state.value,
    presets: nextPresets,
    activePresetId: nextActive,
  }
  persist()
}

export function resetBuiltInPreset(id: string): void {
  const original = BUILTIN_PRESETS.find((p) => p.id === id)
  if (!original) return
  state.value = {
    ...state.value,
    presets: state.value.presets.map((p) => (p.id === id ? { ...original } : p)),
  }
  persist()
}

export function setDeveloperMode(enabled: boolean): void {
  state.value = { ...state.value, developerMode: enabled }
  persist()
}

function guessMemoryCategory(text: string): MemoryCategory {
  const lower = text.toLowerCase()
  if (/目标|band|总分|冲刺|考期|考试时间|首考|7\.5|7\.0|8\.0|6\.5/.test(lower)) return '目标分数'
  if (/弱项|薄弱|错词|拼写|语法|中式|chinglish|卡壳|听不懂|超时/.test(lower)) return '薄弱项'
  if (/习惯|每天|分钟|喜欢|风格|简洁|中文|英文|直接给|提醒/.test(lower)) return '学习习惯'
  if (/专业|工作|学生|留学|移民|学术|a类|g类|背景/.test(lower)) return '背景偏好'
  return '通用'
}

/**
 * 解析粘贴文本或导入文件（支持纯文本、Markdown 列表、Gemini / ChatGPT 导出的 JSON 数组或对象）为原子记忆条目。
 */
export function parseImportedMemories(raw: string): string[] {
  const trimmed = raw.trim()
  if (!trimmed) return []

  // Try JSON format first (e.g. ChatGPT / Gemini / Mimir export)
  if (trimmed.startsWith('[') || trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as unknown
      const extracted: string[] = []
      const walk = (node: unknown): void => {
        if (typeof node === 'string') {
          const s = node.trim()
          if (s.length >= 2) extracted.push(s)
          return
        }
        if (Array.isArray(node)) {
          node.forEach(walk)
          return
        }
        if (node && typeof node === 'object') {
          const obj = node as Record<string, unknown>
          for (const key of ['content', 'text', 'memory', 'fact', 'value', 'note']) {
            if (typeof obj[key] === 'string' && obj[key].trim()) {
              extracted.push(obj[key].trim())
              return
            }
          }
          for (const key of ['memories', 'items', 'facts', 'data']) {
            if (Array.isArray(obj[key])) {
              walk(obj[key])
              return
            }
          }
        }
      }
      walk(parsed)
      if (extracted.length > 0) return extracted
    } catch {
      // Fallback to line-based parser below
    }
  }

  return trimmed
    .split(/\r?\n+/)
    .map((line) => line.replace(/^\s*(?:[-*•·]|\d+[.)、])\s*/, '').trim())
    .filter((line) => line.length >= 2 && !line.startsWith('#') && !line.startsWith('```'))
}

export function addMemoryItem(
  content: string,
  category?: MemoryCategory,
  source: MemorySource = 'manual',
): CopilotMemoryItem | null {
  const clean = content.trim()
  if (!clean) return null
  const dup = state.value.memories.find(
    (m) => m.content.trim().toLowerCase() === clean.toLowerCase(),
  )
  if (dup) return null
  const item: CopilotMemoryItem = {
    id: `mem_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`,
    content: clean,
    category: category ?? guessMemoryCategory(clean),
    source,
    enabled: true,
    createdAt: Date.now(),
  }
  state.value = {
    ...state.value,
    memories: [item, ...state.value.memories],
  }
  persist()
  return item
}

export function importMemoriesBulk(raw: string, source: MemorySource): number {
  const entries = parseImportedMemories(raw)
  if (entries.length === 0) return 0
  const existingSet = new Set(state.value.memories.map((m) => m.content.trim().toLowerCase()))
  const added: CopilotMemoryItem[] = []
  const now = Date.now()
  entries.forEach((line, idx) => {
    const key = line.toLowerCase()
    if (existingSet.has(key)) return
    existingSet.add(key)
    added.push({
      id: `mem_${(now + idx).toString(36)}_${Math.random().toString(36).slice(2, 5)}`,
      content: line,
      category: guessMemoryCategory(line),
      source,
      enabled: true,
      createdAt: now + idx,
    })
  })
  if (added.length === 0) return 0
  state.value = {
    ...state.value,
    memories: [...added, ...state.value.memories],
  }
  persist()
  return added.length
}

export function toggleMemoryItem(id: string): void {
  state.value = {
    ...state.value,
    memories: state.value.memories.map((m) => (m.id === id ? { ...m, enabled: !m.enabled } : m)),
  }
  persist()
}

export function updateMemoryItem(id: string, content: string, category: MemoryCategory): void {
  const clean = content.trim()
  if (!clean) return
  state.value = {
    ...state.value,
    memories: state.value.memories.map((m) =>
      m.id === id ? { ...m, content: clean, category } : m,
    ),
  }
  persist()
}

export function removeMemoryItem(id: string): void {
  state.value = {
    ...state.value,
    memories: state.value.memories.filter((m) => m.id !== id),
  }
  persist()
}

export function clearAllMemories(): void {
  state.value = { ...state.value, memories: [] }
  persist()
}

export function buildActiveMemoryContext(): string {
  const enabled = state.value.memories.filter((m) => m.enabled)
  if (enabled.length === 0) return ''
  return enabled.map((m) => `- [${m.category}] ${m.content}`).join('\n')
}

export function exportMemoriesAsMarkdown(): string {
  const lines = ['# Mimir Copilot 长期记忆导出', '']
  for (const m of state.value.memories) {
    lines.push(`- [${m.category}] ${m.content}`)
  }
  return lines.join('\n')
}

export function useCopilotConfig() {
  const activePreset = computed<AgentPreset>(
    () =>
      state.value.presets.find((p) => p.id === state.value.activePresetId) ??
      state.value.presets[0] ??
      BUILTIN_PRESETS[0]!,
  )
  const enabledMemoryCount = computed(() => state.value.memories.filter((m) => m.enabled).length)
  const modelUsageList = computed<ModelUsageEntry[]>(() =>
    Object.values(state.value.modelUsage).sort((a, b) => b.totalTokens - a.totalTokens),
  )

  return {
    config: state,
    sessionUsage,
    activePreset,
    enabledMemoryCount,
    modelUsageList,
    setActivePreset,
    saveAgentPreset,
    deleteAgentPreset,
    resetBuiltInPreset,
    setDeveloperMode,
    addMemoryItem,
    importMemoriesBulk,
    toggleMemoryItem,
    updateMemoryItem,
    removeMemoryItem,
    clearAllMemories,
    buildActiveMemoryContext,
    exportMemoriesAsMarkdown,
    recordCopilotUsage,
    resetSessionUsage,
    resetLifetimeUsage,
    calcCacheHitRate,
  }
}
