/**
 * 流式语音播放队列（Speaking Lab）：
 * speaking://sentence_ready 事件可能乱序到达，这里按 seq 顺序逐句播放；
 * 空 audioLocalPath 的句子直接跳过；播放被自动播放策略 / 设备拒绝时只回调 onError 并继续下一句。
 *
 * 注意：现有音频 URL 转换工具在 `@/api/audio`（仓库中不存在 `@/utils/audio`）。
 */

import { toAudioUrl } from '@/api/audio'
import type { SpeakingSentencePayload } from '@/types/speaking'

/** 首句不是 seq 0/1 时，等待更低序号句子到达的宽限窗口（毫秒）。 */
const FIRST_SEQ_GRACE_MS = 120

export interface AudioQueueOptions {
  onPlay?: (item: SpeakingSentencePayload) => void
  onError?: (item: SpeakingSentencePayload, error: unknown) => void
}

function hasPlayableAudio(item: SpeakingSentencePayload): boolean {
  return typeof item.audioLocalPath === 'string' && item.audioLocalPath.trim().length > 0
}

export class AudioQueue {
  onPlay?: (item: SpeakingSentencePayload) => void
  onError?: (item: SpeakingSentencePayload, error: unknown) => void

  /** 已到达但尚未轮到的句子（null 表示该 seq 没有音频、轮到时直接跳过）。 */
  private readonly buffer = new Map<number, SpeakingSentencePayload | null>()
  private nextSeq: number | null = null
  private current: HTMLAudioElement | null = null
  private beginTimer: ReturnType<typeof setTimeout> | null = null
  private disposed = false

  constructor(options: AudioQueueOptions = {}) {
    this.onPlay = options.onPlay
    this.onError = options.onError
  }

  get isDisposed(): boolean {
    return this.disposed
  }

  /** 队列中尚未播放（含等待补齐的乱序句）数量。 */
  get pendingCount(): number {
    return this.buffer.size
  }

  enqueue(item: SpeakingSentencePayload): void {
    if (this.disposed || !item) return
    const seq = Number(item.seq)
    if (!Number.isFinite(seq)) return
    if (this.nextSeq !== null && seq < this.nextSeq) return // 已播放或已跳过
    if (this.buffer.has(seq)) return // 重复事件

    this.buffer.set(seq, hasPlayableAudio(item) ? item : null)

    if (this.nextSeq === null) {
      this.maybeBegin()
    } else if (!this.current) {
      this.drain()
    }
  }

  clear(): void {
    this.cancelBeginTimer()
    this.buffer.clear()
    this.nextSeq = null
    const audio = this.current
    this.current = null
    if (audio) {
      audio.onended = null
      audio.onerror = null
      try {
        audio.pause()
      } catch {
        /* ignore */
      }
    }
  }

  dispose(): void {
    this.clear()
    this.disposed = true
    this.onPlay = undefined
    this.onError = undefined
  }

  /** 决定从哪个 seq 开始播放：优先 0 / 1；否则等一小段时间，从最小序号开始。 */
  private maybeBegin(): void {
    if (this.disposed || this.nextSeq !== null || this.current || this.buffer.size === 0) return
    if (this.buffer.has(1)) {
      this.nextSeq = 1
    } else if (this.buffer.has(0)) {
      this.nextSeq = 0
    } else {
      if (this.beginTimer === null) {
        this.beginTimer = setTimeout(() => {
          this.beginTimer = null
          if (this.disposed || this.nextSeq !== null || this.buffer.size === 0) return
          this.nextSeq = Math.min(...this.buffer.keys())
          this.drain()
        }, FIRST_SEQ_GRACE_MS)
      }
      return
    }
    this.cancelBeginTimer()
    this.drain()
  }

  /** 按 seq 连续消费缓冲区；遇到缺失序号则等待，遇到空音频则跳过。 */
  private drain(): void {
    if (this.disposed || this.current) return
    const startSeq = this.nextSeq
    if (startSeq === null) {
      this.maybeBegin()
      return
    }
    let seq: number = startSeq
    while (this.buffer.has(seq)) {
      const item = this.buffer.get(seq) ?? null
      this.buffer.delete(seq)
      seq += 1
      this.nextSeq = seq
      if (item && hasPlayableAudio(item)) {
        this.playItem(item)
        return
      }
    }
    this.nextSeq = seq
  }

  private playItem(item: SpeakingSentencePayload): void {
    const url = toAudioUrl(item.audioLocalPath)
    if (!url) {
      this.advance()
      return
    }

    let audio: HTMLAudioElement
    try {
      audio = new Audio(url)
    } catch (error) {
      this.reportError(item, error)
      this.advance()
      return
    }

    this.current = audio
    let settled = false
    const finish = (error?: unknown): void => {
      if (settled) return
      settled = true
      audio.onended = null
      audio.onerror = null
      // clear() 之后到达的旧播放回调直接丢弃，避免影响新会话。
      if (this.current !== audio) return
      this.current = null
      if (error !== undefined) this.reportError(item, error)
      this.advance()
    }

    audio.onended = () => finish()
    audio.onerror = () => finish(new Error('语音播放失败'))
    try {
      this.onPlay?.(item)
    } catch {
      /* 回调异常不影响播放队列 */
    }

    try {
      const result = audio.play()
      if (result && typeof (result as Promise<void>).catch === 'function') {
        ;(result as Promise<void>).catch((error: unknown) => finish(error))
      }
    } catch (error) {
      finish(error)
    }
  }

  private advance(): void {
    if (this.disposed) return
    if (this.current) return
    this.drain()
  }

  private reportError(item: SpeakingSentencePayload, error: unknown): void {
    if (this.disposed) return
    try {
      this.onError?.(item, error)
    } catch {
      /* 回调异常不影响播放队列 */
    }
  }

  private cancelBeginTimer(): void {
    if (this.beginTimer !== null) {
      clearTimeout(this.beginTimer)
      this.beginTimer = null
    }
  }
}
