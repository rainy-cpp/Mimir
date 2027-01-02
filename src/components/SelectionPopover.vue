<script setup lang="ts">
/**
 * 全局划词查词与整句翻译悬浮组件（Doc 09 §5.2）。
 * - 挂载于 App.vue 根节点，覆盖精听原文、写作批改、Copilot 回复及后续阅读文章；
 * - 防打扰触发：选中英文文本后先在选区上方浮现极小微图标，点击才展开翻译卡片；
 * - 智能分流：≤ 3 词走有道三级查词（音标 / 英美发音 / 释义 + 加入单词复习，自动抓取上下文例句）；
 *   > 3 词走整句翻译（译文 + 加入句子复习）；
 * - 严禁干扰输入框、文本框、可编辑区域与弹窗内的正常文本编辑。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  BookOpen,
  Check,
  GitFork,
  Languages,
  LoaderCircle,
  Plus,
  Volume2,
  X,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { lookupWord } from '@/api/dict'
import { addReviewItem } from '@/api/review'
import { addAndAnalyzeSentence } from '@/api/syntax'
import { translateText, type TranslationResult } from '@/api/translation'
import { synthesizeSpeech } from '@/api/tts'
import { saveVocabWord } from '@/api/vocab'
import { useAudioClip } from '@/composables/useAudioClip'
import { openSettingsModal } from '@/composables/useSettingsModal'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'
import type { WordEntry } from '@/types/core'

export type SelectionMode = 'word' | 'sentence'

const app = useAppStore()

const visible = ref(false)
const expanded = ref(false)
const selectedText = ref('')
const contextSentence = ref('')
const mode = ref<SelectionMode>('word')
const anchorX = ref(0)
const anchorY = ref(0)

const loading = ref(false)
const errorText = ref('')
const errorCode = ref('')
const wordEntry = ref<WordEntry | null>(null)
const sentenceResult = ref<TranslationResult | null>(null)
const adding = ref(false)
const added = ref(false)
const splitting = ref(false)
const splitDone = ref(false)
const audioClip = useAudioClip()
const playingAccent = computed<'uk' | 'us' | null>(() =>
  audioClip.playingKey.value === 'uk' || audioClip.playingKey.value === 'us'
    ? audioClip.playingKey.value
    : null,
)

let requestSeq = 0

const sourceLabel = computed(() => {
  const src = wordEntry.value?.source
  if (src === 'cache') return '有道 · 缓存'
  if (src === 'youdao_api') return '有道 API'
  if (src === 'youdao_web') return '有道词典'
  if (src === 'ecdict') return '离线词典'
  return ''
})

const translateProviderLabel = computed(() => {
  const res = sentenceResult.value
  if (!res) return ''
  if (res.fromCache) return '缓存'
  if (res.provider === 'local_opus') return '离线'
  if (res.provider === 'copilot_api') return 'AI'
  return ''
})

function openModelDownload(): void {
  hidePopover()
  openSettingsModal('voice', 'models')
}

function openAiSettings(): void {
  hidePopover()
  openSettingsModal('ai')
}

const triggerStyle = computed(() => ({
  left: `${anchorX.value}px`,
  top: `${anchorY.value}px`,
}))

const cardStyle = computed(() => {
  const vw = typeof window !== 'undefined' ? window.innerWidth : 1280
  const vh = typeof window !== 'undefined' ? window.innerHeight : 800
  const cardWidth = Math.min(348, vw - 24)
  const left = Math.max(12, Math.min(anchorX.value - cardWidth / 2, vw - cardWidth - 12))
  const preferTop = anchorY.value
  const top = preferTop + 260 > vh ? Math.max(12, anchorY.value - 280) : Math.max(12, preferTop)
  return {
    left: `${left}px`,
    top: `${top}px`,
    width: `${cardWidth}px`,
  }
})

function countEnglishWords(text: string): number {
  return text
    .trim()
    .split(/\s+/)
    .filter((token) => /[A-Za-z]/.test(token)).length
}

function isIgnoredTarget(node: Node | null): boolean {
  if (!node) return true
  const el = node instanceof HTMLElement ? node : node.parentElement
  if (!el) return true
  if (
    el.closest(
      'input, textarea, [contenteditable="true"], [data-selection-ignore], [data-selection-popover], [role="dialog"]',
    )
  ) {
    return true
  }
  return false
}

function extractContextSentence(selection: Selection, phrase: string): string {
  const node = selection.anchorNode
  const raw =
    node?.parentElement?.closest('p, li, blockquote, .sentence-item, .diff-line, .msg-body')
      ?.textContent ??
    node?.textContent ??
    ''
  const normalized = raw.replace(/\s+/g, ' ').trim()
  if (!normalized || normalized.length <= phrase.length + 3) return ''
  // Split into sentence-like chunks and pick the one containing the selected phrase
  const chunks = normalized.split(/(?<=[.!?。！？])\s+/)
  const lower = phrase.toLowerCase()
  const matched = chunks.find((chunk) => chunk.toLowerCase().includes(lower))
  const result = (matched ?? normalized).trim()
  return result.length > 360 ? `${result.slice(0, 357)}…` : result
}

function stopAudio(): void {
  audioClip.stop()
}

function hidePopover(): void {
  requestSeq += 1
  stopAudio()
  visible.value = false
  expanded.value = false
  loading.value = false
  errorText.value = ''
  errorCode.value = ''
  wordEntry.value = null
  sentenceResult.value = null
  adding.value = false
  added.value = false
  splitting.value = false
  splitDone.value = false
}

function inspectSelection(): void {
  if (typeof window === 'undefined') return
  const selection = window.getSelection()
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) {
    if (!expanded.value) hidePopover()
    return
  }
  if (isIgnoredTarget(selection.anchorNode) || isIgnoredTarget(selection.focusNode)) {
    if (!expanded.value) hidePopover()
    return
  }

  const raw = selection.toString().replace(/\s+/g, ' ').trim()
  if (raw.length < 2 || raw.length > 600 || !/[A-Za-z\u4e00-\u9fff]/.test(raw)) {
    if (!expanded.value) hidePopover()
    return
  }

  const range = selection.getRangeAt(0)
  const rect = range.getBoundingClientRect()
  if (!rect || (rect.width === 0 && rect.height === 0)) return

  const vw = window.innerWidth
  const centerX = rect.left + rect.width / 2
  anchorX.value = Math.max(44, Math.min(centerX, vw - 44))
  anchorY.value = Math.max(12, rect.bottom + 8)

  const hasChinese = /[\u4e00-\u9fff]/.test(raw)
  const words = countEnglishWords(raw)
  selectedText.value = raw
  mode.value = hasChinese || words > 3 ? 'sentence' : 'word'
  contextSentence.value = mode.value === 'word' ? extractContextSentence(selection, raw) : ''
  errorText.value = ''
  wordEntry.value = null
  sentenceResult.value = null
  added.value = false
  visible.value = true

  // 选词或常规短句（≤25 词且 ≤120 字）松手即自动弹出翻译卡片；超长段落显示高亮触发按钮防误触。
  if (words <= 25 && raw.length <= 120) {
    void expandAndQuery()
  } else {
    expanded.value = false
  }
}

async function expandAndQuery(): Promise<void> {
  if (!selectedText.value) return
  expanded.value = true
  loading.value = true
  errorText.value = ''
  errorCode.value = ''
  wordEntry.value = null
  sentenceResult.value = null
  added.value = false

  const seq = ++requestSeq
  try {
    if (mode.value === 'word') {
      const entry = await lookupWord(selectedText.value)
      if (seq !== requestSeq) return
      wordEntry.value = entry
    } else {
      const direction = /[\u4e00-\u9fff]/.test(selectedText.value) ? 'zh_to_en' : 'en_to_zh'
      const res = await translateText(selectedText.value, direction)
      if (seq !== requestSeq) return
      sentenceResult.value = res
    }
  } catch (err) {
    if (seq !== requestSeq) return
    const appErr = err as { code?: string; message?: string } | null
    const code = typeof appErr?.code === 'string' ? appErr.code : ''
    const msg = errorMessage(err)
    if (code === 'CFG_TRANSLATION_UNCONFIGURED' || msg.includes('还没有离线翻译包')) {
      errorCode.value = 'CFG_TRANSLATION_UNCONFIGURED'
      errorText.value = '还没有离线翻译包，也没配置 AI 接口'
    } else if (code === 'CFG_TRANSLATION_LOCAL_MISSING') {
      errorCode.value = 'CFG_TRANSLATION_LOCAL_MISSING'
      errorText.value = msg
    } else if (code === 'CFG_TRANSLATION_AI_MISSING') {
      errorCode.value = 'CFG_TRANSLATION_AI_MISSING'
      errorText.value = msg
    } else {
      errorCode.value = ''
      errorText.value = msg
    }
  } finally {
    if (seq === requestSeq) loading.value = false
  }
}

async function playPronunciation(accent: 'uk' | 'us'): Promise<void> {
  const entry = wordEntry.value
  if (!entry) return
  stopAudio()

  let localPath =
    accent === 'uk'
      ? (entry.ukAudioPath ?? entry.audioLocalPath ?? entry.usAudioPath)
      : (entry.usAudioPath ?? entry.audioLocalPath ?? entry.ukAudioPath)

  if (!localPath) {
    try {
      const synth = await synthesizeSpeech(entry.word, null, 1.0)
      localPath = synth.audioLocalPath
    } catch {
      app.toast('error', '发音暂时不可用')
      return
    }
  }

  await audioClip.play(toAudioUrl(localPath), accent)
}

async function addToReview(): Promise<void> {
  if (adding.value || added.value) return
  adding.value = true
  try {
    if (mode.value === 'word') {
      const text = wordEntry.value?.word || selectedText.value
      const phonetic = wordEntry.value?.phoneticUk || wordEntry.value?.phoneticUs || ''
      try {
        await saveVocabWord({
          word: text,
          phonetic,
          meaningSnapshot: wordEntry.value?.translation ?? '',
          contextSentence: contextSentence.value || null,
          sourceModule: app.route,
          enqueueFsrs: true,
        })
      } catch {
        await addReviewItem({
          itemType: 'word',
          text,
          translation: wordEntry.value?.translation,
          contextSentenceText: contextSentence.value || undefined,
          sourceAudioPath: wordEntry.value?.ukAudioPath ?? wordEntry.value?.audioLocalPath,
        })
      }
      added.value = true
      app.toast('success', `已将「${text}」加入单词本与复习队列`)
    } else {
      const text = sentenceResult.value?.sourceText || selectedText.value
      await addReviewItem({
        itemType: 'sentence',
        text,
        translation: sentenceResult.value?.translatedText,
      })
      added.value = true
      app.toast('success', '已将该句加入句子复习')
    }
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', `加入复习失败：${errorMessage(err)}`)
  } finally {
    adding.value = false
  }
}

async function splitSentenceToSyntax(): Promise<void> {
  if (splitting.value || splitDone.value) return
  const text = (sentenceResult.value?.sourceText || selectedText.value).trim()
  if (!text) return
  splitting.value = true
  try {
    await addAndAnalyzeSentence({
      sentenceEn: text,
      sourceLabel:
        app.route === 'books' ? '阅读划线' : app.route === 'vocab' ? '词汇短文' : '精听原文',
    })
    splitDone.value = true
    app.toast('success', '已加入「句式分析」，可随时在左侧打开查看')
  } catch (err) {
    app.toast('error', `拆句子失败：${errorMessage(err)}`)
  } finally {
    splitting.value = false
  }
}

function goSyntaxView(): void {
  hidePopover()
  app.navigate('syntax')
}

function onMouseUp(event: MouseEvent): void {
  const target = event.target as HTMLElement | null
  if (target?.closest('[data-selection-popover]')) return
  setTimeout(() => {
    inspectSelection()
  }, 25)
}

function onDblClick(event: MouseEvent): void {
  const target = event.target as HTMLElement | null
  if (target?.closest('[data-selection-popover]')) return
  setTimeout(() => {
    inspectSelection()
  }, 20)
}

function onMouseDown(event: MouseEvent): void {
  const target = event.target as HTMLElement | null
  if (target?.closest('[data-selection-popover]')) return
  if (visible.value) hidePopover()
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && visible.value) {
    hidePopover()
  }
}

onMounted(() => {
  document.addEventListener('mouseup', onMouseUp)
  document.addEventListener('dblclick', onDblClick)
  document.addEventListener('mousedown', onMouseDown)
  window.addEventListener('keydown', onKeydown)
})

onBeforeUnmount(() => {
  document.removeEventListener('mouseup', onMouseUp)
  document.removeEventListener('dblclick', onDblClick)
  document.removeEventListener('mousedown', onMouseDown)
  window.removeEventListener('keydown', onKeydown)
  stopAudio()
})
</script>

<template>
  <Teleport to="body">
    <div v-if="visible" data-selection-popover class="sel-layer">
      <!-- 第一阶段：防打扰极小胶囊微图标 -->
      <button
        v-if="!expanded"
        type="button"
        class="sel-trigger"
        :style="triggerStyle"
        :aria-label="mode === 'word' ? '查词释义' : '翻译句子'"
        :title="mode === 'word' ? '有道查词' : '翻译整句'"
        data-testid="selection-trigger"
        @mousedown.prevent
        @click.stop="expandAndQuery"
      >
        <BookOpen v-if="mode === 'word'" :size="13" :stroke-width="2" aria-hidden="true" />
        <Languages v-else :size="13" :stroke-width="2" aria-hidden="true" />
        <span>{{ mode === 'word' ? '查词' : '译句' }}</span>
      </button>

      <!-- 第二阶段：展开悬浮卡片 -->
      <section
        v-else
        class="sel-card"
        :style="cardStyle"
        role="region"
        aria-label="划词查词与翻译"
        data-testid="selection-card"
      >
        <header class="sel-card__head">
          <div class="sel-card__title-wrap">
            <span class="sel-badge">{{ mode === 'word' ? '单词' : '句子' }}</span>
            <span v-if="mode === 'word' && sourceLabel" class="sel-source">{{ sourceLabel }}</span>
            <span v-if="mode === 'sentence' && translateProviderLabel" class="sel-source">
              {{ translateProviderLabel }}
            </span>
          </div>
          <button type="button" class="sel-close" aria-label="关闭划词卡片" @click="hidePopover">
            <X :size="14" :stroke-width="2" aria-hidden="true" />
          </button>
        </header>

        <div v-if="loading" class="sel-loading" role="status">
          <LoaderCircle :size="15" class="animate-spin" aria-hidden="true" />
          <span>{{ mode === 'word' ? '正在查询有道词典…' : '正在翻译整句…' }}</span>
        </div>

        <div v-else-if="errorText" class="sel-error">
          <p class="sel-error__text">{{ errorText }}</p>
          <div class="sel-error__actions">
            <template
              v-if="
                errorCode === 'CFG_TRANSLATION_UNCONFIGURED' ||
                errorCode === 'CFG_TRANSLATION_LOCAL_MISSING' ||
                errorCode === 'CFG_TRANSLATION_AI_MISSING'
              "
            >
              <button
                v-if="errorCode !== 'CFG_TRANSLATION_AI_MISSING'"
                type="button"
                class="btn btn-primary btn-sm"
                @click="openModelDownload"
              >
                去下载
              </button>
              <button
                type="button"
                :class="
                  errorCode === 'CFG_TRANSLATION_AI_MISSING'
                    ? 'btn btn-primary btn-sm'
                    : 'btn btn-secondary btn-sm'
                "
                @click="openAiSettings"
              >
                去设置
              </button>
            </template>
            <button v-else type="button" class="btn btn-secondary btn-sm" @click="expandAndQuery">
              重试
            </button>
            <button
              v-if="mode === 'sentence' && !splitDone"
              type="button"
              class="btn btn-secondary btn-sm"
              :disabled="splitting"
              @click="splitSentenceToSyntax"
            >
              <GitFork :size="13" aria-hidden="true" />
              {{ splitting ? '导入中…' : '拆句子' }}
            </button>
            <button
              v-else-if="mode === 'sentence' && splitDone"
              type="button"
              class="btn btn-secondary btn-sm"
              @click="goSyntaxView"
            >
              <Check :size="13" aria-hidden="true" />
              去查看
            </button>
          </div>
        </div>

        <!-- 单词 / 短语模式 -->
        <div v-else-if="mode === 'word' && wordEntry" class="sel-body">
          <p class="sel-word">{{ wordEntry.word }}</p>
          <div class="sel-phonetics">
            <button
              type="button"
              class="sel-audio-btn"
              :class="{ 'is-playing': playingAccent === 'uk' }"
              aria-label="播放英式发音"
              @click="playPronunciation('uk')"
            >
              <Volume2 :size="12" :stroke-width="2" aria-hidden="true" />
              <span>英 {{ wordEntry.phoneticUk || 'UK' }}</span>
            </button>
            <button
              type="button"
              class="sel-audio-btn"
              :class="{ 'is-playing': playingAccent === 'us' }"
              aria-label="播放美式发音"
              @click="playPronunciation('us')"
            >
              <Volume2 :size="12" :stroke-width="2" aria-hidden="true" />
              <span>美 {{ wordEntry.phoneticUs || 'US' }}</span>
            </button>
          </div>
          <p class="sel-translation">{{ wordEntry.translation }}</p>
          <p v-if="contextSentence" class="sel-context" title="将自动作为例句语境保存">
            {{ contextSentence }}
          </p>
        </div>

        <!-- 长句模式 -->
        <div v-else-if="mode === 'sentence' && sentenceResult" class="sel-body">
          <p class="sel-sentence-src">{{ sentenceResult.sourceText }}</p>
          <p class="sel-translation">{{ sentenceResult.translatedText }}</p>
        </div>

        <footer v-if="!loading && !errorText && (wordEntry || sentenceResult)" class="sel-foot">
          <button
            type="button"
            class="sel-add-btn"
            :class="{ 'is-added': added }"
            :disabled="adding || added"
            data-testid="selection-add-review"
            @click="addToReview"
          >
            <LoaderCircle v-if="adding" :size="13" class="animate-spin" aria-hidden="true" />
            <Check v-else-if="added" :size="13" :stroke-width="2.4" aria-hidden="true" />
            <Plus v-else :size="13" :stroke-width="2.2" aria-hidden="true" />
            <span>
              {{
                added
                  ? mode === 'word'
                    ? '已加入单词复习'
                    : '已加入句子复习'
                  : mode === 'word'
                    ? '加入单词复习'
                    : '加入句子复习'
              }}
            </span>
          </button>

          <button
            v-if="mode === 'sentence' && !splitDone"
            type="button"
            class="sel-add-btn"
            :disabled="splitting"
            @click="splitSentenceToSyntax"
          >
            <LoaderCircle v-if="splitting" :size="13" class="animate-spin" aria-hidden="true" />
            <GitFork v-else :size="13" aria-hidden="true" />
            <span>拆句子</span>
          </button>
          <button
            v-else-if="mode === 'sentence' && splitDone"
            type="button"
            class="sel-add-btn is-added"
            @click="goSyntaxView"
          >
            <Check :size="13" aria-hidden="true" />
            <span>去查看</span>
          </button>
        </footer>
      </section>
    </div>
  </Teleport>
</template>

<style scoped>
.sel-layer {
  position: fixed;
  inset: 0;
  z-index: 120;
  pointer-events: none;
}

.sel-trigger {
  position: fixed;
  transform: translateX(-50%);
  pointer-events: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 12px;
  border: 1px solid transparent;
  border-radius: var(--ui-radius-pill);
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color var(--ui-duration-fast) var(--ui-ease-standard),
    border-color var(--ui-duration-fast) var(--ui-ease-standard),
    color var(--ui-duration-fast) var(--ui-ease-standard);
}

.sel-trigger:hover {
  background: var(--accent-hover);
}

.sel-card {
  position: fixed;
  pointer-events: auto;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--border-strong);
  border-radius: var(--ui-radius-lg);
  background: var(--ui-bg-container-high);
  color: var(--text-primary);
}

.sel-card__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sel-card__title-wrap {
  display: flex;
  align-items: center;
  gap: 6px;
}

.sel-badge {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
}

.sel-source {
  color: var(--text-faint);
  font-size: 11px;
}

.sel-close {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 999px;
  color: var(--text-muted);
}

.sel-close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.sel-loading {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 0;
  color: var(--text-muted);
  font-size: 12.5px;
}

.sel-error {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}

.sel-error__text {
  color: var(--danger);
  font-size: 12px;
  line-height: 1.5;
}

.sel-error__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sel-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.sel-word {
  color: var(--text-primary);
  font-size: 17px;
  font-weight: 700;
  letter-spacing: -0.02em;
  line-height: 1.2;
}

.sel-phonetics {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sel-audio-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 11.5px;
  transition:
    border-color 0.12s ease,
    color 0.12s ease;
}

.sel-audio-btn:hover,
.sel-audio-btn.is-playing {
  border-color: var(--accent);
  color: var(--accent);
}

.sel-sentence-src {
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.5;
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.sel-translation {
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-line;
}

.sel-context {
  padding: 6px 9px;
  border-left: 2px solid var(--accent);
  border-radius: 0 8px 8px 0;
  background: var(--bg-sidebar);
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.sel-foot {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
  padding-top: 6px;
  border-top: 1px solid var(--border-subtle);
}

.sel-add-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 12px;
  border-radius: 999px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 12px;
  font-weight: 600;
  transition: opacity 0.12s ease;
}

.sel-add-btn:hover:not(:disabled) {
  opacity: 0.92;
}

.sel-add-btn.is-added {
  background: var(--bg-subtle);
  color: var(--success, #16a34a);
}
</style>
