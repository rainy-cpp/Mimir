/**
 * 浏览器端录音工具（Speaking Lab 共用）：
 * - getUserMedia 采集麦克风 PCM（WebAudio ScriptProcessor），停止后重采样为 16k 单声道 PCM16 WAV；
 * - 后端 transcribe_audio_offline / evaluate_pronunciation_offline 均要求 16k 单声道 WAV；
 * - 所有采集异常都转成清晰的中文提示，不把浏览器原始英文错误直接抛给界面。
 */

const TARGET_SAMPLE_RATE = 16000
/** 单个 WAV 文件上限：15MB（约 8 分钟 16k 单声道 PCM16）。 */
const MAX_WAV_FILE_BYTES = 15 * 1024 * 1024

export interface RecordedAudio {
  wavBytes: Uint8Array
  durationSec: number
  sampleRate: number
}

/** 线性插值重采样到 16k 单声道。输入为空或采样率非法时返回空数组。 */
function resampleTo16k(samples: Float32Array, inputRate: number): Float32Array {
  const rate = Number.isFinite(inputRate) ? inputRate : 0
  if (!samples || samples.length === 0 || rate <= 0) return new Float32Array(0)
  if (Math.abs(rate - TARGET_SAMPLE_RATE) < 1e-6) return samples.slice()
  const ratio = rate / TARGET_SAMPLE_RATE
  const outLength = Math.max(1, Math.round(samples.length / ratio))
  const output = new Float32Array(outLength)
  const lastIndex = samples.length - 1
  for (let i = 0; i < outLength; i += 1) {
    const position = i * ratio
    const index = Math.floor(position)
    const frac = position - index
    const a = samples[Math.min(index, lastIndex)] ?? 0
    const b = samples[Math.min(index + 1, lastIndex)] ?? a
    output[i] = a + (b - a) * frac
  }
  return output
}

/** Float32 归一化样本 → PCM16 单声道 RIFF/WAVE 字节。 */
function encodeWav(samples: Float32Array, sampleRate: number): Uint8Array {
  const rate =
    Number.isFinite(sampleRate) && sampleRate > 0 ? Math.round(sampleRate) : TARGET_SAMPLE_RATE
  const frames = samples?.length ?? 0
  const dataBytes = frames * 2
  const buffer = new ArrayBuffer(44 + dataBytes)
  const view = new DataView(buffer)

  const writeAscii = (offset: number, text: string): void => {
    for (let i = 0; i < text.length; i += 1) view.setUint8(offset + i, text.charCodeAt(i))
  }

  writeAscii(0, 'RIFF')
  view.setUint32(4, 36 + dataBytes, true)
  writeAscii(8, 'WAVE')
  writeAscii(12, 'fmt ')
  view.setUint32(16, 16, true) // PCM fmt chunk size
  view.setUint16(20, 1, true) // audio format: PCM
  view.setUint16(22, 1, true) // channels: mono
  view.setUint32(24, rate, true)
  view.setUint32(28, rate * 2, true) // byte rate
  view.setUint16(32, 2, true) // block align
  view.setUint16(34, 16, true) // bits per sample
  writeAscii(36, 'data')
  view.setUint32(40, dataBytes, true)

  let offset = 44
  for (let i = 0; i < frames; i += 1) {
    const raw = samples[i] ?? 0
    const clamped = Number.isFinite(raw) ? Math.max(-1, Math.min(1, raw)) : 0
    const int16 = clamped < 0 ? Math.round(clamped * 0x8000) : Math.round(clamped * 0x7fff)
    view.setInt16(offset, int16, true)
    offset += 2
  }

  return new Uint8Array(buffer)
}

/** 读取本地 WAV 文件原始字节（仅做 15MB 大小保护，不做格式转换）。 */
export async function readWavFileBytes(file: File): Promise<Uint8Array> {
  if (!file) throw new Error('没有选择音频文件，请重新选择。')
  if (file.size > MAX_WAV_FILE_BYTES) {
    throw new Error('音频文件不能超过 15MB，请选择更短的录音或压缩后再试。')
  }
  const buffer = await file.arrayBuffer()
  return new Uint8Array(buffer)
}

function describeMicError(error: unknown): string {
  const record = (error ?? {}) as { name?: unknown; message?: unknown }
  const name = typeof record.name === 'string' ? record.name : ''
  const detail = typeof record.message === 'string' ? record.message : ''
  if (name === 'NotAllowedError' || name === 'PermissionDeniedError' || name === 'SecurityError') {
    return '没有麦克风权限，请在系统设置或窗口权限提示中允许 Mimir 访问麦克风后重试。'
  }
  if (
    name === 'NotFoundError' ||
    name === 'DevicesNotFoundError' ||
    name === 'OverconstrainedError'
  ) {
    return '没有检测到可用的麦克风，请连接麦克风后重试。'
  }
  if (name === 'NotReadableError' || name === 'TrackStartError' || name === 'AbortError') {
    return '麦克风暂时无法使用，可能正被其他应用占用，请关闭后重试。'
  }
  return detail ? `无法启动录音：${detail}` : '无法启动录音，请检查麦克风后重试。'
}

function stopStream(stream: MediaStream | null): void {
  if (!stream) return
  try {
    stream.getTracks().forEach((track) => {
      try {
        track.stop()
      } catch {
        /* 释放失败不影响界面 */
      }
    })
  } catch {
    /* ignore */
  }
}

function mergeChunks(chunks: Float32Array[]): Float32Array {
  const total = chunks.reduce((sum, chunk) => sum + chunk.length, 0)
  const merged = new Float32Array(total)
  let offset = 0
  for (const chunk of chunks) {
    merged.set(chunk, offset)
    offset += chunk.length
  }
  return merged
}

type AudioContextConstructor = new () => AudioContext

function resolveAudioContext(): AudioContextConstructor | null {
  if (typeof window === 'undefined') return null
  const w = window as unknown as {
    AudioContext?: AudioContextConstructor
    webkitAudioContext?: AudioContextConstructor
  }
  return w.AudioContext ?? w.webkitAudioContext ?? null
}

/**
 * 麦克风录音器：start() 开始采集，stop() 返回 16k 单声道 WAV，cancel() 丢弃。
 * 任何方法都不会在取消 / 释放时抛出未处理异常；start() 的采集错误为中文 Error。
 */
export class VoiceRecorder {
  private recording = false
  private stream: MediaStream | null = null
  private context: AudioContext | null = null
  private source: MediaStreamAudioSourceNode | null = null
  private processor: ScriptProcessorNode | null = null
  private chunks: Float32Array[] = []
  private sampleRate = TARGET_SAMPLE_RATE
  private disposed = false

  get isRecording(): boolean {
    return this.recording
  }

  async start(): Promise<void> {
    if (this.disposed) throw new Error('录音器已释放，请重新打开页面后再试。')
    if (this.recording) return
    if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia) {
      throw new Error('当前环境不支持录音，请使用桌面客户端，并确认系统已连接麦克风。')
    }
    const AudioContextCtor = resolveAudioContext()
    if (!AudioContextCtor) {
      throw new Error('当前环境不支持音频采集，请更新系统 WebView 或使用桌面客户端。')
    }

    let stream: MediaStream
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          channelCount: 1,
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
        },
      })
    } catch (error) {
      throw new Error(describeMicError(error))
    }

    // 等待授权期间被 dispose（组件卸载等）：立即释放刚拿到的音轨，不再创建 AudioContext。
    if (this.disposed) {
      stopStream(stream)
      throw new Error('录音已取消。')
    }

    try {
      const context = new AudioContextCtor()
      const source = context.createMediaStreamSource(stream)
      const processor = context.createScriptProcessor(4096, 1, 1)
      const chunks: Float32Array[] = []
      processor.onaudioprocess = (event: AudioProcessingEvent): void => {
        if (!this.recording) return
        const channel = event.inputBuffer.getChannelData(0)
        if (channel && channel.length > 0) chunks.push(new Float32Array(channel))
      }
      source.connect(processor)
      // ScriptProcessor 必须连接到 destination 才会持续触发 onaudioprocess；输出缓冲区为空，不会外放。
      processor.connect(context.destination)

      this.stream = stream
      this.context = context
      this.source = source
      this.processor = processor
      this.chunks = chunks
      this.sampleRate = context.sampleRate > 0 ? context.sampleRate : TARGET_SAMPLE_RATE
      this.recording = true
      if (context.state === 'suspended') {
        try {
          await context.resume()
        } catch {
          /* 部分 WebView 无需手动 resume */
        }
      }
    } catch (error) {
      this.recording = false
      this.chunks = []
      this.releaseResources()
      stopStream(stream)
      const detail = error instanceof Error && error.message ? `：${error.message}` : ''
      throw new Error(`无法启动录音${detail || '，请检查麦克风后重试。'}`)
    }
  }

  async stop(): Promise<RecordedAudio> {
    const chunks = this.chunks
    const inputRate = this.sampleRate
    const wasRecording = this.recording
    this.recording = false
    this.releaseResources()

    if (!wasRecording || chunks.length === 0) {
      return {
        wavBytes: encodeWav(new Float32Array(0), TARGET_SAMPLE_RATE),
        durationSec: 0,
        sampleRate: TARGET_SAMPLE_RATE,
      }
    }

    const merged = mergeChunks(chunks)
    const resampled = resampleTo16k(merged, inputRate)
    return {
      wavBytes: encodeWav(resampled, TARGET_SAMPLE_RATE),
      durationSec: Math.round((resampled.length / TARGET_SAMPLE_RATE) * 100) / 100,
      sampleRate: TARGET_SAMPLE_RATE,
    }
  }

  cancel(): void {
    this.recording = false
    this.chunks = []
    this.releaseResources()
  }

  dispose(): void {
    this.disposed = true
    this.cancel()
  }

  /** 断开节点、停止音轨并关闭 AudioContext；任何一步失败都静默忽略。 */
  private releaseResources(): void {
    this.chunks = []
    const processor = this.processor
    this.processor = null
    if (processor) {
      try {
        processor.onaudioprocess = null
        processor.disconnect()
      } catch {
        /* ignore */
      }
    }
    const source = this.source
    this.source = null
    if (source) {
      try {
        source.disconnect()
      } catch {
        /* ignore */
      }
    }
    stopStream(this.stream)
    this.stream = null
    const context = this.context
    this.context = null
    if (context) {
      try {
        const closing = context.close()
        if (closing && typeof closing.catch === 'function') closing.catch(() => undefined)
      } catch {
        /* ignore */
      }
    }
    this.sampleRate = TARGET_SAMPLE_RATE
  }
}
