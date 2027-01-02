/**
 * 常见 OpenAI 兼容模型提供商目录（仿 DeepSeek Harness 提供商选择器）与 Token 格式化工具。
 */

export interface LlmProviderPreset {
  id: string
  label: string
  group: '高性价比订阅套餐' | '国内常用' | '国际主流' | '聚合网关' | '本地部署'
  baseUrl: string
  defaultModel: string
  models: string[]
  keyPlaceholder: string
  apiKeyOptional?: boolean
  contextWindow: number
}

export const LLM_PROVIDER_PRESETS: LlmProviderPreset[] = [
  /* ------------------------ 高性价比订阅套餐 ($10 / Coding / Token Plan) ------------------------ */
  {
    id: 'opencode-go',
    label: 'opencode-go (OpenCode Go · $10/月)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://opencode.ai/zen/go/v1',
    defaultModel: 'kimi-k2.5',
    models: ['kimi-k2.5', 'glm-5', 'minimax-m2.5', 'deepseek-v3.2', 'qwen3-coder'],
    keyPlaceholder: 'OpenCode Console Go 订阅 API Key',
    contextWindow: 128_000,
  },
  {
    id: 'opencode-zen',
    label: 'opencode-zen (OpenCode Zen)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://opencode.ai/zen/v1',
    defaultModel: 'big-pickle',
    models: ['big-pickle', 'gpt-5-nano', 'kimi-k2.5-free', 'glm-4.7-free'],
    keyPlaceholder: 'OpenCode Zen API Key',
    contextWindow: 128_000,
  },
  {
    id: 'commandcode-goat',
    label: 'commandcode-goat (Command Code GOAT · $10/月)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://api.commandcode.ai/provider/v1',
    defaultModel: 'deepseek-chat',
    models: ['deepseek-chat', 'deepseek-reasoner', 'kimi-k2.5', 'glm-5', 'qwen3-coder', 'gpt-4.1'],
    keyPlaceholder: 'Command Code GOAT / Pro API Key',
    contextWindow: 128_000,
  },
  {
    id: 'qwen-coding-cn',
    label: 'qwen-token-plan-cn (阿里云百炼 Coding Plan 国内)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://coding.dashscope.aliyuncs.com/v1',
    defaultModel: 'qwen3-coder-plus',
    models: ['qwen3-coder-plus', 'qwen3-max', 'qwen-plus', 'qwq-plus'],
    keyPlaceholder: 'sk-sp-...（百炼 Coding Plan 专用 Key）',
    contextWindow: 128_000,
  },
  {
    id: 'qwen-coding-intl',
    label: 'qwen-token-plan (Qwen Coding Plan 海外)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://coding-intl.dashscope.aliyuncs.com/v1',
    defaultModel: 'qwen3-coder-plus',
    models: ['qwen3-coder-plus', 'qwen3-max', 'qwen-plus'],
    keyPlaceholder: 'sk-sp-...（DashScope Coding Plan 海外 Key）',
    contextWindow: 128_000,
  },
  {
    id: 'xiaomi-token-plan-cn',
    label: 'xiaomi-token-plan-cn (小米 MiMo Token Plan 国内)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://token-plan-cn.xiaomimimo.com/v1',
    defaultModel: 'mimo-v2-pro',
    models: ['mimo-v2-pro', 'mimo-v2-flash'],
    keyPlaceholder: 'tp-... / ttp-...（小米 Token Plan 专用 Key）',
    contextWindow: 128_000,
  },
  {
    id: 'xiaomi-token-plan-sgp',
    label: 'xiaomi-token-plan-sgp (小米 MiMo Token Plan 新加坡)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://token-plan-sgp.xiaomimimo.com/v1',
    defaultModel: 'mimo-v2-pro',
    models: ['mimo-v2-pro', 'mimo-v2-flash'],
    keyPlaceholder: 'tp-... / ttp-...（小米 Token Plan 新加坡 Key）',
    contextWindow: 128_000,
  },
  {
    id: 'xiaomi-token-plan-ams',
    label: 'xiaomi-token-plan-ams (小米 MiMo Token Plan 欧洲)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://token-plan-ams.xiaomimimo.com/v1',
    defaultModel: 'mimo-v2-pro',
    models: ['mimo-v2-pro', 'mimo-v2-flash'],
    keyPlaceholder: 'tp-... / ttp-...（小米 Token Plan 欧洲 Key）',
    contextWindow: 128_000,
  },
  {
    id: 'zai-coding-cn',
    label: 'zai-coding-cn (智谱 GLM Coding Plan)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://open.bigmodel.cn/api/coding/paas/v4',
    defaultModel: 'glm-4.7',
    models: ['glm-4.7', 'glm-4.5', 'glm-4.5-air'],
    keyPlaceholder: '智谱 Coding Plan API Key',
    contextWindow: 128_000,
  },
  {
    id: 'kimi-coding',
    label: 'kimi-coding (Kimi For Coding)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://api.kimi.com/coding/v1',
    defaultModel: 'kimi-for-coding',
    models: ['kimi-for-coding', 'kimi-k2.5'],
    keyPlaceholder: 'sk-kimi-...（Kimi Coding 套餐 Key）',
    contextWindow: 128_000,
  },
  {
    id: 'ark-coding-cn',
    label: 'volcengine-coding-cn (火山方舟 Coding Plan 国内)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://ark.cn-beijing.volces.com/api/coding/v3',
    defaultModel: 'doubao-seed-code',
    models: ['doubao-seed-code', 'deepseek-v3.2', 'kimi-k2.5'],
    keyPlaceholder: '火山方舟 Coding Plan API Key',
    contextWindow: 128_000,
  },
  {
    id: 'minimax-coding',
    label: 'minimax-coding (MiniMax Coding Plan)',
    group: '高性价比订阅套餐',
    baseUrl: 'https://api.minimax.io/v1',
    defaultModel: 'MiniMax-M2.5',
    models: ['MiniMax-M2.5', 'MiniMax-Text-01'],
    keyPlaceholder: 'MiniMax Coding Plan Key（国内可改 api.minimaxi.com/v1）',
    contextWindow: 200_000,
  },

  /* ---------------------------------- 国内常用 ---------------------------------- */
  {
    id: 'deepseek',
    label: 'deepseek (DeepSeek 官方)',
    group: '国内常用',
    baseUrl: 'https://api.deepseek.com/v1',
    defaultModel: 'deepseek-chat',
    models: ['deepseek-chat', 'deepseek-reasoner'],
    keyPlaceholder: 'sk-...（DeepSeek 开放平台 API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'moonshotai-cn',
    label: 'moonshotai-cn (Kimi / 月之暗面国内)',
    group: '国内常用',
    baseUrl: 'https://api.moonshot.cn/v1',
    defaultModel: 'kimi-k2-0711-preview',
    models: ['kimi-k2-0711-preview', 'moonshot-v1-128k', 'moonshot-v1-32k'],
    keyPlaceholder: 'sk-...（Moonshot 国内 API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'moonshotai',
    label: 'moonshotai (Moonshot Global)',
    group: '国际主流',
    baseUrl: 'https://api.moonshot.ai/v1',
    defaultModel: 'kimi-k2-0711-preview',
    models: ['kimi-k2-0711-preview', 'moonshot-v1-128k'],
    keyPlaceholder: 'sk-...（Moonshot Global API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'qwen-dashscope',
    label: 'qwen-dashscope (通义千问 / 阿里云百炼)',
    group: '国内常用',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    defaultModel: 'qwen-plus',
    models: ['qwen-plus', 'qwen-max', 'qwen-turbo', 'qwq-plus', 'qwen3-235b-a22b'],
    keyPlaceholder: 'sk-...（阿里云百炼 DashScope API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'qwen-intl',
    label: 'qwen-intl (Qwen International)',
    group: '国际主流',
    baseUrl: 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1',
    defaultModel: 'qwen-plus',
    models: ['qwen-plus', 'qwen-max', 'qwen-turbo'],
    keyPlaceholder: 'sk-...（DashScope International API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'zai-cn',
    label: 'zai / zhipu (智谱 GLM 国内)',
    group: '国内常用',
    baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
    defaultModel: 'glm-4-plus',
    models: ['glm-4-plus', 'glm-4-air', 'glm-4-flash', 'glm-z1-air'],
    keyPlaceholder: '智谱开放平台 API Key',
    contextWindow: 128_000,
  },
  {
    id: 'volcengine-ark',
    label: 'volcengine-ark (火山引擎 / 豆包 Ark)',
    group: '国内常用',
    baseUrl: 'https://ark.cn-beijing.volces.com/api/v3',
    defaultModel: 'doubao-1-5-pro-32k-250115',
    models: ['doubao-1-5-pro-32k-250115', 'deepseek-v3-250324', 'deepseek-r1-250120'],
    keyPlaceholder: '火山方舟 ARK_API_KEY',
    contextWindow: 128_000,
  },
  {
    id: 'siliconflow',
    label: 'siliconflow (硅基流动)',
    group: '国内常用',
    baseUrl: 'https://api.siliconflow.cn/v1',
    defaultModel: 'deepseek-ai/DeepSeek-V3',
    models: ['deepseek-ai/DeepSeek-V3', 'deepseek-ai/DeepSeek-R1', 'Qwen/Qwen2.5-72B-Instruct'],
    keyPlaceholder: 'sk-...（SiliconFlow API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'minimax-cn',
    label: 'minimax-cn (MiniMax 国内)',
    group: '国内常用',
    baseUrl: 'https://api.minimax.chat/v1',
    defaultModel: 'MiniMax-Text-01',
    models: ['MiniMax-Text-01', 'abab6.5s-chat'],
    keyPlaceholder: 'MiniMax API Key',
    contextWindow: 1_000_000,
  },
  {
    id: 'xiaomi',
    label: 'xiaomi (小米 MiMo)',
    group: '国内常用',
    baseUrl: 'https://api.xiaomimimo.com/v1',
    defaultModel: 'mimo-v2-flash',
    models: ['mimo-v2-flash', 'mimo-v2-pro'],
    keyPlaceholder: '小米 MiMo API Key',
    contextWindow: 128_000,
  },
  {
    id: 'stepfun',
    label: 'stepfun (阶跃星辰)',
    group: '国内常用',
    baseUrl: 'https://api.stepfun.com/v1',
    defaultModel: 'step-2-mini',
    models: ['step-2-mini', 'step-1-128k'],
    keyPlaceholder: '阶跃星辰 API Key',
    contextWindow: 128_000,
  },
  {
    id: 'openai',
    label: 'openai (OpenAI 官方)',
    group: '国际主流',
    baseUrl: 'https://api.openai.com/v1',
    defaultModel: 'gpt-4o-mini',
    models: ['gpt-4o-mini', 'gpt-4o', 'gpt-4.1', 'gpt-4.1-mini', 'o3-mini'],
    keyPlaceholder: 'sk-proj-...（OpenAI API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'google-gemini',
    label: 'google-gemini (Gemini OpenAI 兼容)',
    group: '国际主流',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    defaultModel: 'gemini-2.5-flash',
    models: ['gemini-2.5-flash', 'gemini-2.5-pro', 'gemini-2.0-flash'],
    keyPlaceholder: 'AIza...（Google AI Studio API Key）',
    contextWindow: 1_000_000,
  },
  {
    id: 'xai',
    label: 'xai (xAI Grok)',
    group: '国际主流',
    baseUrl: 'https://api.x.ai/v1',
    defaultModel: 'grok-3-mini',
    models: ['grok-3-mini', 'grok-3'],
    keyPlaceholder: 'xai-...（xAI API Key）',
    contextWindow: 131_072,
  },
  {
    id: 'groq',
    label: 'groq (Groq 高速推理)',
    group: '国际主流',
    baseUrl: 'https://api.groq.com/openai/v1',
    defaultModel: 'llama-3.3-70b-versatile',
    models: ['llama-3.3-70b-versatile', 'deepseek-r1-distill-llama-70b'],
    keyPlaceholder: 'gsk_...（Groq API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'nvidia',
    label: 'nvidia (NVIDIA NIM)',
    group: '国际主流',
    baseUrl: 'https://integrate.api.nvidia.com/v1',
    defaultModel: 'deepseek-ai/deepseek-r1',
    models: ['deepseek-ai/deepseek-r1', 'meta/llama-3.3-70b-instruct'],
    keyPlaceholder: 'nvapi-...（NVIDIA NIM API Key）',
    contextWindow: 128_000,
  },
  {
    id: 'openrouter',
    label: 'openrouter (OpenRouter 聚合)',
    group: '聚合网关',
    baseUrl: 'https://openrouter.ai/api/v1',
    defaultModel: 'anthropic/claude-sonnet-4',
    models: [
      'anthropic/claude-sonnet-4',
      'google/gemini-2.5-pro',
      'openai/gpt-4.1',
      'deepseek/deepseek-chat-v3-0324',
    ],
    keyPlaceholder: 'sk-or-v1-...（OpenRouter API Key）',
    contextWindow: 200_000,
  },
  {
    id: 'together',
    label: 'together (Together AI)',
    group: '聚合网关',
    baseUrl: 'https://api.together.xyz/v1',
    defaultModel: 'deepseek-ai/DeepSeek-V3',
    models: ['deepseek-ai/DeepSeek-V3', 'meta-llama/Llama-3.3-70B-Instruct-Turbo'],
    keyPlaceholder: 'Together AI API Key',
    contextWindow: 128_000,
  },
  {
    id: 'vercel-ai-gateway',
    label: 'vercel-ai-gateway (Vercel AI Gateway)',
    group: '聚合网关',
    baseUrl: 'https://ai-gateway.vercel.sh/v1',
    defaultModel: 'openai/gpt-4o-mini',
    models: ['openai/gpt-4o-mini', 'anthropic/claude-sonnet-4'],
    keyPlaceholder: 'Vercel AI Gateway API Key',
    contextWindow: 128_000,
  },
  {
    id: 'ollama',
    label: 'ollama (Ollama 本地模型)',
    group: '本地部署',
    baseUrl: 'http://127.0.0.1:11434/v1',
    defaultModel: 'qwen2.5:14b',
    models: ['qwen2.5:14b', 'deepseek-r1:8b', 'llama3.2'],
    keyPlaceholder: '本地 Ollama 可留空',
    apiKeyOptional: true,
    contextWindow: 32_768,
  },
  {
    id: 'lm-studio',
    label: 'lm-studio (LM Studio 本地)',
    group: '本地部署',
    baseUrl: 'http://127.0.0.1:1234/v1',
    defaultModel: 'local-model',
    models: ['local-model'],
    keyPlaceholder: '本地 LM Studio 可留空',
    apiKeyOptional: true,
    contextWindow: 32_768,
  },
]

export const PROVIDER_GROUPS: LlmProviderPreset['group'][] = [
  '高性价比订阅套餐',
  '国内常用',
  '国际主流',
  '聚合网关',
  '本地部署',
]

export function findProviderById(id: string): LlmProviderPreset | undefined {
  return LLM_PROVIDER_PRESETS.find((p) => p.id === id)
}

export function matchProviderByBaseUrl(baseUrl: string): LlmProviderPreset | undefined {
  const clean = baseUrl.trim().replace(/\/+$/, '').toLowerCase()
  if (!clean) return undefined
  return LLM_PROVIDER_PRESETS.find((p) => p.baseUrl.toLowerCase() === clean)
}

/** 估算模型上下文窗口上限（用于状态栏圆环百分比）。 */
export function guessContextWindow(modelName?: string | null, baseUrl?: string | null): number {
  const m = (modelName ?? '').toLowerCase()
  if (m.includes('gemini') || m.includes('minimax-text-01')) return 1_000_000
  if (m.includes('claude')) return 200_000
  if (m.includes('gpt-4.1')) return 1_000_000
  if (m.includes('32k')) return 32_768
  if (m.includes('16k')) return 16_384
  if (baseUrl) {
    const matched = matchProviderByBaseUrl(baseUrl)
    if (matched) return matched.contextWindow
  }
  return 128_000
}

/** 紧凑显示：282M tok / 14.5K tok / 842 tok */
export function formatTokensCompact(count: number): string {
  const n = Math.max(0, Math.round(count))
  if (n >= 1_000_000) {
    const v = n / 1_000_000
    return `${v >= 100 ? Math.round(v) : v.toFixed(1).replace(/\.0$/, '')}M`
  }
  if (n >= 1_000) {
    const v = n / 1_000
    return `${v >= 100 ? Math.round(v) : v.toFixed(1).replace(/\.0$/, '')}K`
  }
  return String(n)
}

/** 精确千分位显示：282,313,719 */
export function formatTokensExact(count: number): string {
  return Math.max(0, Math.round(count)).toLocaleString('en-US')
}
