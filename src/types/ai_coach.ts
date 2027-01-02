/** LLM 配置、批改报告与 AI CLI 教练数据契约（docs/06_ai.md §2.2，v1.3）。 */

export interface LlmProfile {
  id: string
  name: string
  baseUrl: string
  apiKey: string
  modelName: string
  essayPrompt?: string | null
  sentencePrompt?: string | null
  isDefault: boolean
  createdAt?: number
}

export interface LlmUsageStats {
  promptTokens: number
  cachedTokens: number
  uncachedInputTokens: number
  completionTokens: number
  totalTokens: number
  elapsedMs: number
  tokensPerSec: number
}

export interface CoachHistoryTurn {
  role: 'user' | 'assistant'
  content: string
}

export interface CoachQueryRequest {
  input: string
  daysWindow?: number
  systemPrompt?: string
  memoryContext?: string
  history?: CoachHistoryTurn[]
  temperature?: number
  includeSnapshot?: boolean
}

export interface CoachQueryResponse {
  commandType: 'slash_command' | 'chat'
  markdownReply: string
  snapshotUsed: boolean
  usage?: LlmUsageStats
  modelName?: string
}

export interface CoachCommand {
  command: string
  usage: string
  description: string
}

/** CLI 面板的命令补全（与后端斜杠指令路由保持一致）。 */
export const COACH_COMMANDS: CoachCommand[] = [
  { command: '/weakness', usage: '/weakness', description: '跨听力与写作的高频错词 + 句式诊断' },
  { command: '/summary', usage: '/summary 7d', description: '近 N 天学习趋势复盘（默认 14 天）' },
  { command: '/plan', usage: '/plan', description: '结合今日到期量与薄弱项生成 30 分钟计划' },
  {
    command: '/drill',
    usage: '/drill education',
    description: '按题材即时生成 3 道中译英单句练笔',
  },
  { command: '/help', usage: '/help', description: '查看 AI CLI 指令说明' },
]

export interface CoachMessage {
  id: string
  role: 'user' | 'assistant'
  content: string
  commandType?: 'slash_command' | 'chat'
  snapshotUsed?: boolean
  usage?: LlmUsageStats
  modelName?: string
  error?: string
  createdAt: number
}
