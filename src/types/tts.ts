/** 可插拔语音模型契约（docs/05_TTS_PLUGIN_DESIGN.md + docs/06 第 5 节）。 */

export type TtsProviderType = 'edge' | 'openai_api' | 'local_onnx' | 'system'

export type AccentType = 'en-GB' | 'en-AU' | 'en-US' | 'en-IN' | 'other'

export interface VoiceProfile {
  id: string
  name: string
  providerType: TtsProviderType
  accent: AccentType
  configJson: string
  isDefault: boolean
}

export interface SynthesizeResult {
  /** 本地缓存文件路径，前端通过 asset 协议转换为可播放 URL。 */
  audioLocalPath: string
  fromCache: boolean
}

/** 各引擎 config_json 的强类型描述（仅用于前端表单生成与摘要展示）。 */
export interface EdgeVoiceConfig {
  voice_name: string
  proxy_url?: string
}

export interface OpenAiVoiceConfig {
  base_url: string
  api_key?: string
  model: string
  voice: string
  timeout_secs?: number
}

export interface SystemVoiceConfig {
  voice_name?: string
}

export interface LocalOnnxVoiceConfig {
  model_path: string
  speaker_id?: number
  piper_path?: string
}
