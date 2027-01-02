/**
 * 音色表单：选项、默认值、校验与 VoiceProfile 构造。
 * 所有 configJson 均按 docs/05、docs/06 的 snake_case 字段生成，不让用户手写 JSON。
 */

import type {
  AccentType,
  LocalOnnxVoiceConfig,
  OpenAiVoiceConfig,
  TtsProviderType,
  VoiceProfile,
} from '@/types/tts'
import { baseName } from './format'
import { voiceId } from './id'
import { isHttpUrl } from './validation'

export interface AccentMeta {
  code: string
  label: string
  english: string
  tone: 'uk' | 'au' | 'us' | 'in' | 'other'
}

const ACCENT_META: Record<AccentType, AccentMeta> = {
  'en-GB': { code: 'UK', label: '英音', english: 'British', tone: 'uk' },
  'en-AU': { code: 'AU', label: '澳音', english: 'Australian', tone: 'au' },
  'en-US': { code: 'US', label: '美音', english: 'American', tone: 'us' },
  'en-IN': { code: 'IN', label: '印音', english: 'Indian', tone: 'in' },
  other: { code: 'Other', label: '其他', english: 'Other', tone: 'other' },
}

export const ACCENT_OPTIONS: { value: AccentType; label: string }[] = [
  { value: 'en-GB', label: '英音 · en-GB' },
  { value: 'en-AU', label: '澳音 · en-AU' },
  { value: 'en-US', label: '美音 · en-US' },
  { value: 'en-IN', label: '印音 · en-IN' },
  { value: 'other', label: '其他 · other' },
]

export interface ProviderMeta {
  label: string
  shortLabel: string
  tagline: string
  description: string
  availability: string
}

export const PROVIDER_META: Record<TtsProviderType, ProviderMeta> = {
  edge: {
    label: 'Edge 神经语音',
    shortLabel: 'Edge',
    tagline: '免费 · 需联网',
    description: '微软 Edge 神经语音，音质自然，覆盖英 / 澳 / 美 / 印常见口音。',
    availability: '免费 · 需联网',
  },
  openai_api: {
    label: 'OpenAI 兼容 API',
    shortLabel: 'OpenAI',
    tagline: '自定义端点',
    description: '兼容 /v1/audio/speech 的服务，支持 OpenAI、硅基流动或本机兼容端点。',
    availability: '需联网 · 可自定义',
  },
  system: {
    label: '系统语音',
    shortLabel: '系统',
    tagline: '完全离线',
    description: '调用 Windows 本机语音，完全离线可用；音质取决于系统已安装的语音包。',
    availability: '完全离线 · 兜底',
  },
  local_onnx: {
    label: '本地 ONNX',
    shortLabel: 'ONNX',
    tagline: 'Piper',
    description: '通过本机 Piper 运行 ONNX 模型，模型不随应用分发；适合离线高自然度发声。',
    availability: '需安装 Piper',
  },
}

export const PROVIDER_ORDER: TtsProviderType[] = ['edge', 'openai_api', 'system', 'local_onnx']

export interface EdgeVoiceOption {
  value: string
  name: string
  style: string
}

export const EDGE_VOICES: Record<'en-GB' | 'en-AU' | 'en-US' | 'en-IN', EdgeVoiceOption[]> = {
  'en-GB': [
    { value: 'en-GB-SoniaNeural', name: 'Sonia', style: '女声 · 雅思常用' },
    { value: 'en-GB-RyanNeural', name: 'Ryan', style: '男声 · 沉稳' },
    { value: 'en-GB-LibbyNeural', name: 'Libby', style: '女声 · 轻快' },
    { value: 'en-GB-MaisieNeural', name: 'Maisie', style: '女声 · 年轻' },
  ],
  'en-AU': [
    { value: 'en-AU-NatashaNeural', name: 'Natasha', style: '女声 · 自然' },
    { value: 'en-AU-WilliamNeural', name: 'William', style: '男声 · 清晰' },
  ],
  'en-US': [
    { value: 'en-US-JennyNeural', name: 'Jenny', style: '女声 · 标准' },
    { value: 'en-US-GuyNeural', name: 'Guy', style: '男声 · 新闻感' },
    { value: 'en-US-AriaNeural', name: 'Aria', style: '女声 · 柔和' },
    { value: 'en-US-AvaNeural', name: 'Ava', style: '女声 · 明亮' },
  ],
  'en-IN': [
    { value: 'en-IN-NeerjaNeural', name: 'Neerja', style: '女声 · 清晰' },
    { value: 'en-IN-PrabhatNeural', name: 'Prabhat', style: '男声 · 沉稳' },
  ],
}

export const PREVIEW_TEXT = 'Could you tell me when the accommodation will be available?'
export const NAME_MAX_LENGTH = 40
const DEFAULT_ACCENT: AccentType = 'en-GB'

export function accentMeta(accent: AccentType | string | null | undefined): AccentMeta {
  return ACCENT_META[(accent ?? 'other') as AccentType] ?? ACCENT_META.other
}

export function providerMeta(type: TtsProviderType | string | null | undefined): ProviderMeta {
  return PROVIDER_META[type as TtsProviderType] ?? PROVIDER_META.edge
}

export function edgeVoicesFor(accent: AccentType): EdgeVoiceOption[] {
  if (accent === 'other') return []
  return EDGE_VOICES[accent]
}

export interface VoiceFormState {
  name: string
  accent: AccentType
  providerType: TtsProviderType
  edgeVoiceName: string
  edgeCustomVoice: string
  openaiBaseUrl: string
  openaiApiKey: string
  openaiModel: string
  openaiVoice: string
  systemVoiceName: string
  onnxModelPath: string
  onnxSpeakerId: string
  onnxPiperPath: string
  isDefault: boolean
}

export function createVoiceForm(accent: AccentType = DEFAULT_ACCENT): VoiceFormState {
  return {
    name: '',
    accent,
    providerType: 'edge',
    edgeVoiceName: accent === 'other' ? '' : (edgeVoicesFor(accent)[0]?.value ?? ''),
    edgeCustomVoice: '',
    openaiBaseUrl: '',
    openaiApiKey: '',
    openaiModel: 'tts-1',
    openaiVoice: 'alloy',
    systemVoiceName: '',
    onnxModelPath: '',
    onnxSpeakerId: '0',
    onnxPiperPath: '',
    isDefault: false,
  }
}

export type VoiceFormField =
  | 'name'
  | 'edgeVoiceName'
  | 'openaiBaseUrl'
  | 'openaiModel'
  | 'openaiVoice'
  | 'onnxModelPath'
  | 'onnxSpeakerId'

export type VoiceFormErrors = Partial<Record<VoiceFormField, string>>

function edgeVoiceValue(form: VoiceFormState): string {
  return (form.accent === 'other' ? form.edgeCustomVoice : form.edgeVoiceName).trim()
}

export function validateVoiceForm(form: VoiceFormState): VoiceFormErrors {
  const errors: VoiceFormErrors = {}
  const name = form.name.trim()
  if (!name) errors.name = '请给这个音色起个名字'
  else if (Array.from(name).length > NAME_MAX_LENGTH) {
    errors.name = `名称不能超过 ${NAME_MAX_LENGTH} 个字符`
  }

  switch (form.providerType) {
    case 'edge': {
      const voice = edgeVoiceValue(form)
      if (!voice) {
        errors.edgeVoiceName =
          form.accent === 'other' ? '请填写 Edge 音色名' : '请选择一个 Edge 音色'
      } else if (!/^[A-Za-z0-9-]+$/.test(voice)) {
        errors.edgeVoiceName = '音色名只能包含字母、数字与连字符，例如 en-GB-SoniaNeural'
      }
      break
    }
    case 'openai_api': {
      const baseUrl = form.openaiBaseUrl.trim()
      if (!baseUrl) errors.openaiBaseUrl = '请填写 Base URL'
      else if (!isHttpUrl(baseUrl)) errors.openaiBaseUrl = 'Base URL 需以 http:// 或 https:// 开头'
      if (!form.openaiModel.trim()) errors.openaiModel = '请填写 Model 名称'
      if (!form.openaiVoice.trim()) errors.openaiVoice = '请填写 Voice 名称'
      break
    }
    case 'system':
      break
    case 'local_onnx': {
      if (!form.onnxModelPath.trim()) errors.onnxModelPath = '请填写 ONNX 模型文件路径'
      const speaker = form.onnxSpeakerId.trim()
      if (speaker && !/^\d+$/.test(speaker)) errors.onnxSpeakerId = 'Speaker ID 需为非负整数'
      break
    }
  }
  return errors
}

function buildVoiceConfigJson(form: VoiceFormState): string {
  switch (form.providerType) {
    case 'edge':
      return JSON.stringify({ voice_name: edgeVoiceValue(form) })
    case 'openai_api': {
      const config: OpenAiVoiceConfig = {
        base_url: form.openaiBaseUrl.trim(),
        model: form.openaiModel.trim(),
        voice: form.openaiVoice.trim(),
      }
      const key = form.openaiApiKey.trim()
      if (key) config.api_key = key
      return JSON.stringify(config)
    }
    case 'system': {
      const voice = form.systemVoiceName.trim()
      return JSON.stringify(voice ? { voice_name: voice } : {})
    }
    case 'local_onnx': {
      const config: LocalOnnxVoiceConfig = {
        model_path: form.onnxModelPath.trim(),
        speaker_id: form.onnxSpeakerId.trim() === '' ? 0 : Number(form.onnxSpeakerId),
      }
      const piper = form.onnxPiperPath.trim()
      if (piper) config.piper_path = piper
      return JSON.stringify(config)
    }
    default:
      return '{}'
  }
}

export function buildVoiceProfile(form: VoiceFormState, id: string = voiceId()): VoiceProfile {
  return {
    id,
    name: form.name.trim(),
    providerType: form.providerType,
    accent: form.accent,
    configJson: buildVoiceConfigJson(form),
    isDefault: form.isDefault,
  }
}

function parseVoiceConfig(configJson: string): Record<string, unknown> {
  try {
    const parsed: unknown = JSON.parse(configJson || '{}')
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>
    }
    return {}
  } catch {
    return {}
  }
}

/** 列表摘要：绝不显示 API Key。 */
export function describeVoiceProfile(profile: VoiceProfile): string {
  const config = parseVoiceConfig(profile.configJson)
  const text = (key: string): string => {
    const value = config[key]
    return typeof value === 'string' ? value.trim() : ''
  }
  switch (profile.providerType) {
    case 'edge':
      return text('voice_name') || '未配置音色'
    case 'openai_api':
      return `${text('model') || '未设置模型'} · ${text('voice') || '未设置音色'}`
    case 'system':
      return text('voice_name') || '系统默认语音'
    case 'local_onnx': {
      const path = text('model_path')
      return path ? baseName(path) || path : '未选择模型'
    }
    default:
      return '—'
  }
}
