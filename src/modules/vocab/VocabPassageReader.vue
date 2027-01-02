<script setup lang="ts">
/**
 * 模式 2：短文记忆（Context Reading）
 * - 严格按后端下发的 segments 数组安全渲染（零 v-html）；
 * - 顶部轻量纯色扁平工具条：[返回/切换章节]、[显示释义]、[遮挡高亮词]、[朗读全文]；
 * - 点击任意高亮词弹出紧凑纯色卡片：音标、释义、原形 lemma、发音按钮与「已熟，跳过抽查」开关；
 * - 底部固定衔接栏：勾选仅抽查未熟词 / 随机打乱 → 一键无缝切入模式 1「Anki 听写抽查」。
 */
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import {
  ArrowLeft,
  Check,
  Eye,
  EyeOff,
  Headphones,
  Languages,
  LoaderCircle,
  Pause,
  Play,
  Square,
  Volume2,
  X,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { cancelTask } from '@/api/dev'
import {
  getVocabPassageDetail,
  getWordTtsAudio,
  togglePassageTargetMastered,
  type PassageSegment,
  type VocabPassageDetail,
  type VocabPassageSummary,
  type VocabPassageTarget,
} from '@/api/vocab'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'

const WORD_TTS_TASK_ID = 'vocab_reader_word_tts'
const FULL_TTS_TASK_ID = 'vocab_reader_full_tts'

const props = defineProps<{
  passageId: number
  passages: VocabPassageSummary[]
}>()

const emit = defineEmits<{
  back: []
  selectPassage: [passageId: number]
  startDictation: [options: { passageId: number; excludeMastered: boolean; shuffle: boolean }]
  progressChanged: []
}>()

const app = useAppStore()

const detail = shallowRef<VocabPassageDetail | null>(null)
const loading = ref(false)
const error = ref('')

// 顶部阅读辅助开关
const showMeanings = ref(false)
const maskHighlights = ref(false)
const revealedKeys = ref<Set<string>>(new Set())

// 点词卡片状态
const selectedTargetKey = ref<string | null>(null)
const togglingMastered = ref(false)

// 底部抽查衔接选项
const excludeMastered = ref(true)
const shuffleQueue = ref(false)

// 音频播放状态
const playingWord = ref(false)
const fullReadState = ref<'idle' | 'playing' | 'paused'>('idle')
const fullReadChunkIndex = ref(0)
let activeAudio: HTMLAudioElement | null = null
let audioSeq = 0
let loadSeq = 0

interface RenderBlock {
  kind: 'heading' | 'paragraph' | 'translation'
  level?: number
  text?: string
  summary?: string
  content?: string
  inline?: PassageSegment[]
}

const targetByKey = computed(() => {
  const map = new Map<string, VocabPassageTarget>()
  for (const t of detail.value?.targets ?? []) {
    map.set(t.targetKey, t)
  }
  return map
})

const selectedTarget = computed<VocabPassageTarget | null>(() => {
  if (!selectedTargetKey.value) return null
  return targetByKey.value.get(selectedTargetKey.value) ?? null
})

const unmasteredCount = computed(() => {
  const list = detail.value?.targets ?? []
  return list.filter((t) => !t.isMastered).length
})

const dictationCount = computed(() => {
  const list = detail.value?.targets ?? []
  return excludeMastered.value ? unmasteredCount.value : list.length
})

const renderBlocks = computed<RenderBlock[]>(() => {
  const segs = detail.value?.segments ?? []
  const blocks: RenderBlock[] = []
  let currentInline: PassageSegment[] = []

  const flushInline = () => {
    if (currentInline.length > 0) {
      blocks.push({ kind: 'paragraph', inline: currentInline })
      currentInline = []
    }
  }

  for (const seg of segs) {
    if (seg.kind === 'heading') {
      flushInline()
      blocks.push({ kind: 'heading', level: seg.level, text: seg.text })
    } else if (seg.kind === 'translation_block') {
      flushInline()
      blocks.push({
        kind: 'translation',
        summary: seg.summary,
        content: seg.content,
      })
    } else if (seg.kind === 'paragraph_break') {
      flushInline()
    } else {
      currentInline.push(seg)
    }
  }
  flushInline()
  return blocks
})

/** 按英文段落切分待朗读文本块（跳过中文对照块）。 */
const fullReadParagraphs = computed<string[]>(() => {
  const chunks: string[] = []
  for (const block of renderBlocks.value) {
    if (block.kind !== 'paragraph' || !block.inline) continue
    const plain = block.inline
      .map((s) => (s.kind === 'text' ? s.content : s.kind === 'highlight' ? s.surface : ''))
      .join('')
      .trim()
    // 跳过纯中文导语段落，专注朗读英文故事正文
    if (plain && /[A-Za-z]{3,}/.test(plain)) {
      chunks.push(plain)
    }
  }
  return chunks
})

function shortMeaning(meaning: string): string {
  const cleaned = meaning.replace(/\s+/g, ' ').trim()
  if (!cleaned) return ''
  const first = cleaned.split(/[；;。\n]/)[0] ?? cleaned
  return first.length > 14 ? `${first.slice(0, 14)}…` : first
}

function isWordMasked(targetKey: string): boolean {
  return maskHighlights.value && !revealedKeys.value.has(targetKey)
}

function stopAudioAndCancel(): void {
  audioSeq += 1
  playingWord.value = false
  fullReadState.value = 'idle'
  if (activeAudio) {
    const a = activeAudio
    activeAudio = null
    a.onended = null
    a.onerror = null
    try {
      a.pause()
      a.removeAttribute('src')
    } catch {
      /* 忽略停止播放异常 */
    }
  }
  void cancelTask(WORD_TTS_TASK_ID).catch(() => {})
  void cancelTask(FULL_TTS_TASK_ID).catch(() => {})
}

async function loadPassage(id: number): Promise<void> {
  stopAudioAndCancel()
  const seq = ++loadSeq
  loading.value = true
  error.value = ''
  selectedTargetKey.value = null
  revealedKeys.value = new Set()
  try {
    const res = await getVocabPassageDetail(id)
    if (seq !== loadSeq) return
    detail.value = res
  } catch (err) {
    if (seq !== loadSeq) return
    error.value = errorMessage(err, '加载短文详情失败')
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

function handleClickHighlight(targetKey: string): void {
  if (maskHighlights.value) {
    const next = new Set(revealedKeys.value)
    next.add(targetKey)
    revealedKeys.value = next
  }
  selectedTargetKey.value = targetKey
  const target = targetByKey.value.get(targetKey)
  if (target) {
    void playWordAudio(target.surface)
  }
}

async function playWordAudio(word: string, accent?: string): Promise<void> {
  stopAudioAndCancel()
  const seq = ++audioSeq
  playingWord.value = true
  try {
    const path = await getWordTtsAudio(word, accent ?? null, WORD_TTS_TASK_ID)
    if (seq !== audioSeq) return
    const url = toAudioUrl(path)
    if (!url) throw new Error('音频路径为空')
    const audio = new Audio(url)
    activeAudio = audio
    audio.onended = () => {
      if (activeAudio === audio) {
        activeAudio = null
        playingWord.value = false
      }
    }
    audio.onerror = () => {
      if (activeAudio === audio) {
        activeAudio = null
        playingWord.value = false
      }
    }
    await audio.play()
  } catch (err) {
    if (seq !== audioSeq) return
    playingWord.value = false
    const msg = errorMessage(err, '')
    if (!msg.includes('TASK_CANCELLED')) {
      app.toast('error', `单词发音不可用：${msg || 'TTS 合成失败'}`)
    }
  }
}

async function toggleFullRead(): Promise<void> {
  if (fullReadState.value === 'playing') {
    activeAudio?.pause()
    fullReadState.value = 'paused'
    return
  }
  if (fullReadState.value === 'paused' && activeAudio) {
    fullReadState.value = 'playing'
    try {
      await activeAudio.play()
    } catch {
      stopAudioAndCancel()
    }
    return
  }

  const chunks = fullReadParagraphs.value
  if (chunks.length === 0) return

  stopAudioAndCancel()
  const seq = ++audioSeq
  fullReadState.value = 'playing'
  fullReadChunkIndex.value = 0

  for (let i = 0; i < chunks.length; i += 1) {
    if (seq !== audioSeq) return
    fullReadChunkIndex.value = i
    const chunk = chunks[i]
    if (!chunk) continue
    try {
      const path = await getWordTtsAudio(chunk, null, FULL_TTS_TASK_ID)
      if (seq !== audioSeq) return
      const url = toAudioUrl(path)
      if (!url) continue
      await new Promise<void>((resolve, reject) => {
        const audio = new Audio(url)
        activeAudio = audio
        audio.onended = () => {
          if (activeAudio === audio) activeAudio = null
          resolve()
        }
        audio.onerror = () => {
          if (activeAudio === audio) activeAudio = null
          reject(new Error('音频播放失败'))
        }
        audio.play().catch(reject)
      })
    } catch (err) {
      if (seq !== audioSeq) return
      const msg = errorMessage(err, '')
      if (!msg.includes('TASK_CANCELLED')) {
        app.toast('error', `全文朗读中断：${msg || 'TTS 合成失败'}`)
      }
      stopAudioAndCancel()
      return
    }
  }

  if (seq === audioSeq) {
    fullReadState.value = 'idle'
  }
}

async function handleToggleMastered(target: VocabPassageTarget): Promise<void> {
  if (togglingMastered.value || !detail.value) return
  togglingMastered.value = true
  const nextMastered = !target.isMastered
  try {
    await togglePassageTargetMastered(target.id, nextMastered)
    const updatedTargets = detail.value.targets.map((item) =>
      item.id === target.id ? { ...item, isMastered: nextMastered } : item,
    )
    const masteredCount = updatedTargets.filter((item) => item.isMastered).length
    detail.value = {
      ...detail.value,
      passage: {
        ...detail.value.passage,
        masteredCount,
      },
      targets: updatedTargets,
    }
    emit('progressChanged')
  } catch (err) {
    app.toast('error', errorMessage(err, '切换已熟状态失败'))
  } finally {
    togglingMastered.value = false
  }
}

function handleSwitchPassage(event: Event): void {
  const val = Number((event.target as HTMLSelectElement).value)
  if (!Number.isNaN(val) && val > 0 && val !== props.passageId) {
    emit('selectPassage', val)
  }
}

function handleStartDictation(): void {
  if (dictationCount.value === 0) {
    app.toast('info', '当前筛选下没有待抽查单词，可取消「仅抽查未熟词」复习全部词条')
    return
  }
  stopAudioAndCancel()
  emit('startDictation', {
    passageId: props.passageId,
    excludeMastered: excludeMastered.value,
    shuffle: shuffleQueue.value,
  })
}

watch(
  () => props.passageId,
  (id) => {
    void loadPassage(id)
  },
  { immediate: true },
)

watch(maskHighlights, () => {
  revealedKeys.value = new Set()
})

onBeforeUnmount(() => {
  loadSeq += 1
  stopAudioAndCancel()
})
</script>

<template>
  <div class="reader">
    <!-- 顶部轻量工具条（纯色底 + 1px solid 细边框） -->
    <header class="reader-bar">
      <div class="reader-bar__left">
        <button type="button" class="bar-btn" @click="emit('back')">
          <ArrowLeft :size="14" :stroke-width="2" aria-hidden="true" />
          <span>返回书架</span>
        </button>
        <select
          v-if="passages.length > 1"
          class="bar-select"
          :value="passageId"
          aria-label="切换章节短文"
          @change="handleSwitchPassage"
        >
          <option v-for="p in passages" :key="p.id" :value="p.id">
            {{ p.chapter ? `${p.chapter} · ` : '' }}{{ p.title }}
          </option>
        </select>
      </div>

      <div class="reader-bar__controls">
        <button
          type="button"
          class="bar-btn"
          :class="{ 'is-active': showMeanings }"
          @click="showMeanings = !showMeanings"
        >
          <Languages :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>显示释义</span>
        </button>
        <button
          type="button"
          class="bar-btn"
          :class="{ 'is-active': maskHighlights }"
          @click="maskHighlights = !maskHighlights"
        >
          <EyeOff v-if="maskHighlights" :size="14" :stroke-width="1.9" aria-hidden="true" />
          <Eye v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>遮挡高亮词</span>
        </button>
        <button
          type="button"
          class="bar-btn"
          :class="{ 'is-active': fullReadState !== 'idle' }"
          @click="toggleFullRead"
        >
          <Pause
            v-if="fullReadState === 'playing'"
            :size="14"
            :stroke-width="1.9"
            aria-hidden="true"
          />
          <Play v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
          <span>
            {{
              fullReadState === 'playing'
                ? `暂停朗读 (${fullReadChunkIndex + 1}/${fullReadParagraphs.length})`
                : fullReadState === 'paused'
                  ? '继续朗读'
                  : '朗读全文'
            }}
          </span>
        </button>
        <button
          v-if="fullReadState !== 'idle'"
          type="button"
          class="bar-btn"
          aria-label="停止朗读"
          title="停止朗读"
          @click="stopAudioAndCancel"
        >
          <Square :size="12" :stroke-width="2" aria-hidden="true" />
        </button>
      </div>
    </header>

    <div v-if="loading" class="reader-state" role="status">
      <LoaderCircle :size="20" class="animate-spin" aria-hidden="true" />
      <p>正在解析短文与目标词…</p>
    </div>

    <div v-else-if="error" class="reader-state reader-state--err" role="alert">
      <p>{{ error }}</p>
      <button type="button" class="bar-btn" @click="loadPassage(passageId)">重试</button>
    </div>

    <template v-else-if="detail">
      <div class="reader-layout">
        <!-- 正文渲染区：严格按 segments 渲染，绝不使用 v-html -->
        <article class="reader-article">
          <div class="reader-header">
            <span v-if="detail.passage.chapter" class="reader-chapter">
              {{ detail.passage.chapter.replace('_', ' · ') }}
            </span>
            <h2 class="reader-title">{{ detail.passage.title }}</h2>
            <p class="reader-sub tabular-nums">
              共 {{ detail.passage.targetCount }} 个高亮词 · 已熟
              {{ detail.passage.masteredCount }} · 待抽查 {{ unmasteredCount }}
            </p>
          </div>

          <div class="reader-body">
            <template v-for="(block, bIdx) in renderBlocks" :key="bIdx">
              <h3 v-if="block.kind === 'heading'" class="reader-h2">
                {{ block.text }}
              </h3>

              <details v-else-if="block.kind === 'translation'" class="reader-details">
                <summary class="reader-details__summary">{{ block.summary }}</summary>
                <p class="reader-details__content">{{ block.content }}</p>
              </details>

              <p v-else-if="block.kind === 'paragraph' && block.inline" class="reader-para">
                <template v-for="(seg, sIdx) in block.inline" :key="sIdx">
                  <template v-if="seg.kind === 'text'">{{ seg.content }}</template>
                  <span v-else-if="seg.kind === 'highlight'" class="hl-wrap">
                    <button
                      type="button"
                      class="hl-word"
                      :class="{
                        'is-selected': selectedTargetKey === seg.targetKey,
                        'is-mastered': targetByKey.get(seg.targetKey)?.isMastered,
                        'is-masked': isWordMasked(seg.targetKey),
                      }"
                      @click="handleClickHighlight(seg.targetKey)"
                    >
                      {{ isWordMasked(seg.targetKey) ? '•••••' : seg.surface }}
                    </button>
                    <span
                      v-if="
                        showMeanings &&
                        !isWordMasked(seg.targetKey) &&
                        targetByKey.get(seg.targetKey)?.meaningSnapshot
                      "
                      class="hl-gloss"
                    >
                      {{ shortMeaning(targetByKey.get(seg.targetKey)?.meaningSnapshot ?? '') }}
                    </span>
                  </span>
                </template>
              </p>
            </template>
          </div>
        </article>

        <!-- 紧凑纯色点词气泡卡片（零毛玻璃） -->
        <aside v-if="selectedTarget" class="word-popover" aria-label="目标词详情">
          <div class="word-popover__head">
            <div class="word-popover__title-group">
              <strong class="word-popover__word">{{ selectedTarget.surface }}</strong>
              <span v-if="selectedTarget.lemma" class="word-popover__lemma">
                原形 {{ selectedTarget.lemma }}
              </span>
            </div>
            <button
              type="button"
              class="word-popover__close"
              aria-label="关闭词卡"
              @click="selectedTargetKey = null"
            >
              <X :size="14" :stroke-width="2" aria-hidden="true" />
            </button>
          </div>

          <div class="word-popover__phonetic-row">
            <span v-if="selectedTarget.phonetic" class="word-popover__phonetic">
              {{ selectedTarget.phonetic }}
            </span>
            <div class="word-popover__audio-btns">
              <button
                type="button"
                class="audio-chip"
                :disabled="playingWord"
                @click="playWordAudio(selectedTarget.surface, 'en-GB')"
              >
                <LoaderCircle
                  v-if="playingWord"
                  :size="12"
                  class="animate-spin"
                  aria-hidden="true"
                />
                <Volume2 v-else :size="13" :stroke-width="1.9" aria-hidden="true" />
                <span>英音</span>
              </button>
              <button
                type="button"
                class="audio-chip"
                :disabled="playingWord"
                @click="playWordAudio(selectedTarget.surface, 'en-US')"
              >
                <Volume2 :size="13" :stroke-width="1.9" aria-hidden="true" />
                <span>美音</span>
              </button>
            </div>
          </div>

          <p v-if="selectedTarget.meaningSnapshot" class="word-popover__meaning">
            {{ selectedTarget.meaningSnapshot }}
          </p>
          <p v-else class="word-popover__meaning word-popover__meaning--empty">
            本地词典暂未收录该词条，可结合语境记忆。
          </p>

          <p class="word-popover__ctx">{{ selectedTarget.contextSentence }}</p>

          <div class="word-popover__foot">
            <span class="word-popover__occ tabular-nums">
              本文出现 {{ selectedTarget.occurrenceCount }} 次
            </span>
            <button
              type="button"
              class="master-toggle"
              :class="{ 'is-mastered': selectedTarget.isMastered }"
              :disabled="togglingMastered"
              @click="handleToggleMastered(selectedTarget)"
            >
              <Check :size="13" :stroke-width="2.2" aria-hidden="true" />
              <span>{{
                selectedTarget.isMastered ? '已熟（跳过抽查）' : '标为已熟，跳过抽查'
              }}</span>
            </button>
          </div>
        </aside>
      </div>

      <!-- 底部固定衔接栏 -->
      <footer class="bridge-bar">
        <div class="bridge-bar__options">
          <label class="bridge-check">
            <input v-model="excludeMastered" type="checkbox" />
            <span>仅抽查未熟词</span>
          </label>
          <label class="bridge-check">
            <input v-model="shuffleQueue" type="checkbox" />
            <span>随机打乱</span>
          </label>
        </div>

        <button
          type="button"
          class="bridge-cta"
          :disabled="dictationCount === 0"
          @click="handleStartDictation"
        >
          <Headphones :size="15" :stroke-width="2" aria-hidden="true" />
          <span class="tabular-nums">记完本篇 · 开始抽查（{{ dictationCount }} 词）</span>
        </button>
      </footer>
    </template>
  </div>
</template>

<style scoped>
.reader {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding-bottom: 16px;
}

.reader-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.reader-bar__left,
.reader-bar__controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.bar-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.bar-btn:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.bar-btn.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.bar-select {
  max-width: 280px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
}

.reader-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 48px 20px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  color: var(--text-muted);
}

.reader-state--err {
  color: var(--sem-err);
}

.reader-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  align-items: start;
}

@media (min-width: 1024px) {
  .reader-layout {
    grid-template-columns: minmax(0, 1fr) 310px;
  }
}

.reader-article {
  padding: 20px 22px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
}

.reader-header {
  padding-bottom: 14px;
  margin-bottom: 16px;
  border-bottom: 1px solid var(--border-subtle);
}

.reader-chapter {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  margin-bottom: 6px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.reader-title {
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 700;
  line-height: 1.35;
}

.reader-sub {
  margin-top: 6px;
  color: var(--text-muted);
  font-size: 12.5px;
}

.reader-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.reader-h2 {
  margin-top: 8px;
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 700;
}

.reader-para {
  color: var(--text-primary);
  font-size: 15.5px;
  line-height: 1.9;
  overflow-wrap: anywhere;
}

.hl-wrap {
  display: inline;
}

.hl-word {
  display: inline;
  padding: 1px 5px;
  margin: 0 1px;
  border: 0;
  border-bottom: 1.5px solid var(--accent);
  border-radius: 5px;
  background: var(--accent-soft);
  color: var(--text-primary);
  font-weight: 600;
  line-height: 1.45;
  transition:
    background-color 0.12s ease,
    color 0.12s ease;
}

.hl-word:hover {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.hl-word.is-selected {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.hl-word.is-mastered {
  border-bottom-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-weight: 500;
}

.hl-word.is-masked {
  border-bottom-color: var(--accent);
  background: var(--accent);
  color: var(--accent-solid-fg);
  letter-spacing: 0.08em;
}

.hl-gloss {
  display: inline-block;
  margin: 0 3px 0 2px;
  padding: 0 5px;
  border-radius: 4px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
  vertical-align: baseline;
}

.reader-details {
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
}

.reader-details__summary {
  cursor: pointer;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
}

.reader-details__content {
  margin-top: 8px;
  color: var(--text-secondary);
  font-size: 13.5px;
  line-height: 1.75;
  white-space: pre-wrap;
}

/* 紧凑纯色点词卡片 */
.word-popover {
  position: sticky;
  top: 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 15px;
  border: 1px solid var(--border-strong);
  border-radius: 14px;
  background: var(--bg-surface);
}

.word-popover__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.word-popover__title-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.word-popover__word {
  color: var(--text-primary);
  font-size: 18px;
  font-weight: 700;
}

.word-popover__lemma {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.word-popover__close {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  color: var(--text-muted);
}

.word-popover__close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.word-popover__phonetic-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.word-popover__phonetic {
  color: var(--text-muted);
  font-size: 12.5px;
}

.word-popover__audio-btns {
  display: flex;
  gap: 6px;
}

.audio-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.audio-chip:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.word-popover__meaning {
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.65;
  white-space: pre-wrap;
}

.word-popover__meaning--empty {
  color: var(--text-muted);
}

.word-popover__ctx {
  padding: 8px 10px;
  border-left: 2px solid var(--accent-border);
  border-radius: 0 8px 8px 0;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.word-popover__foot {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 4px;
  border-top: 1px solid var(--border-subtle);
}

.word-popover__occ {
  color: var(--text-faint);
  font-size: 11.5px;
}

.master-toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 32px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.master-toggle:hover:not(:disabled) {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.master-toggle.is-mastered {
  border-color: var(--sem-ok);
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

/* 底部固定衔接栏 */
.bridge-bar {
  position: sticky;
  bottom: 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 11px 14px;
  border: 1px solid var(--border-strong);
  border-radius: 12px;
  background: var(--bg-surface);
}

.bridge-bar__options {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 14px;
}

.bridge-check {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  cursor: pointer;
}

.bridge-cta {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 36px;
  padding: 0 16px;
  border: 1px solid var(--accent-solid);
  border-radius: 10px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 13px;
  font-weight: 650;
  transition: background-color 0.14s ease;
}

.bridge-cta:hover:not(:disabled) {
  background: var(--accent-hover);
}

.bridge-cta:disabled {
  opacity: 0.5;
}
</style>
