<script setup lang="ts">
/**
 * 单词背诵与生词本工作区（#/vocab）：
 * - 「单词书」：一级单词书架（如《雅思词汇真经》）→ 二级章节列表 → 短文记忆 / 本篇听写抽查；
 * - 「生词本」：划词收藏与抽查沉淀生词检索、朗读与删除；
 * - 全局「今日到期复习」已统一收口至「学习计划 → Anki 卡片复习」。
 */
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  AlertTriangle,
  BookMarked,
  BookOpen,
  LoaderCircle,
  RefreshCw,
  Search,
  Trash2,
  Volume2,
  X,
} from 'lucide-vue-next'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import PageHeader from '@/components/PageHeader.vue'
import VocabDictationView from '@/modules/vocab/VocabDictationView.vue'
import VocabPassageReader from '@/modules/vocab/VocabPassageReader.vue'
import VocabPassageShelf from '@/modules/vocab/VocabPassageShelf.vue'
import { toAudioUrl } from '@/api/audio'
import { synthesizeSpeech } from '@/api/tts'
import {
  deleteVocabWord,
  listVocabPassages,
  listVocabWords,
  subscribeVocabChanges,
  type DictationSource,
  type VocabPassageSummary,
  type VocabWord,
} from '@/api/vocab'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'

type VocabTab = 'passages' | 'notebook'

const SEARCH_DEBOUNCE_MS = 250

const MODULE_LABELS: Record<string, string> = {
  books: '题库',
  listening: '精听',
  reading: '阅读',
  writing: '写作',
  speaking: '口语',
  review: '复习',
  mock: '模考',
  'ai-cli': 'Copilot',
  plan: '学习计划',
  vocab: '短文背词',
  global: '划词收藏',
}

const app = useAppStore()

// 顶层工作区模式切换
const activeTab = ref<VocabTab>('passages')

// 单词书架 / 章节 / 短文阅读 / 本篇抽查状态（shallowRef 保证大列表性能）
const passages = shallowRef<VocabPassageSummary[]>([])
const passagesLoading = ref(false)
const passagesError = ref('')
const activeBookId = ref<string | null>(null)
const activePassageId = ref<number | null>(null)
const passageDictationSource = ref<DictationSource | null>(null)

// 原有生词本状态
const words = ref<VocabWord[]>([])
const loading = ref(false)
const loaded = ref(false)
const error = ref('')
const query = ref('')

const deletingId = ref<string | null>(null)
const deleting = ref(false)
const deleteError = ref('')

const syncingId = ref<string | null>(null)
const playingId = ref<string | null>(null)

let requestSeq = 0
let passagesSeq = 0
let searchTimer: ReturnType<typeof setTimeout> | null = null
let audioInstance: HTMLAudioElement | null = null
let audioSeq = 0
let unsubscribeVocabChanges: (() => void) | null = null

const trimmedQuery = computed(() => query.value.trim())
const hasQuery = computed(() => trimmedQuery.value.length > 0)
const deleteTarget = computed(
  () => words.value.find((word) => word.id === deletingId.value) ?? null,
)
const deleteDescription = computed(() => {
  const target = deleteTarget.value
  if (!target) return '确定将这个词移出单词本吗？'
  return `确定将「${target.word}」移出单词本吗？已加入复习队列的卡片不受影响。`
})

const pageSubtitle = computed(() => {
  if (activeTab.value === 'passages') {
    return '选择词汇书进入章节短文记忆与本篇听写抽查；到期复习请前往「学习计划 → Anki 卡片复习」。'
  }
  return '收藏在精听、阅读、写作与短文背词中遇到的生词，连同语境一起回看。'
})

function sourceModuleLabel(sourceModule: string): string {
  const key = (sourceModule ?? '').trim()
  if (!key) return '划词收藏'
  return MODULE_LABELS[key] ?? key
}

function formatDate(timestampMs: number): string {
  const date = new Date(timestampMs)
  if (Number.isNaN(date.getTime())) return ''
  const pad = (value: number): string => String(value).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

async function loadPassages(): Promise<void> {
  const seq = ++passagesSeq
  passagesLoading.value = true
  passagesError.value = ''
  try {
    const list = await listVocabPassages()
    if (seq !== passagesSeq) return
    passages.value = list
  } catch (err) {
    if (seq !== passagesSeq) return
    passagesError.value = errorMessage(err, '加载短文书架失败')
  } finally {
    if (seq === passagesSeq) passagesLoading.value = false
  }
}

async function loadWords(): Promise<void> {
  const seq = ++requestSeq
  loading.value = true
  error.value = ''
  try {
    const list = await listVocabWords({
      query: trimmedQuery.value || undefined,
      limit: 500,
    })
    if (seq !== requestSeq) return
    words.value = list
    loaded.value = true
  } catch (err) {
    if (seq !== requestSeq) return
    error.value = errorMessage(err, '加载单词本失败')
  } finally {
    if (seq === requestSeq) loading.value = false
  }
}

function openPassage(passageId: number): void {
  passageDictationSource.value = null
  activePassageId.value = passageId
  activeTab.value = 'passages'
}

function startPassageDictation(options: {
  passageId: number
  excludeMastered: boolean
  shuffle: boolean
}): void {
  passageDictationSource.value = {
    kind: 'passage',
    passageId: options.passageId,
    excludeMastered: options.excludeMastered,
    shuffle: options.shuffle,
  }
  activeTab.value = 'passages'
}

function startPassageDictationQuick(passageId: number): void {
  startPassageDictation({ passageId, excludeMastered: true, shuffle: false })
}

function handleTabClick(tab: VocabTab): void {
  if (tab === 'passages' && activeTab.value === 'passages') {
    passageDictationSource.value = null
    activePassageId.value = null
    activeBookId.value = null
  }
  activeTab.value = tab
}

function clearSearch(): void {
  query.value = ''
}

function stopAudio(): void {
  audioSeq += 1
  syncingId.value = null
  if (audioInstance) {
    const audio = audioInstance
    audioInstance = null
    audio.onended = null
    audio.onerror = null
    try {
      audio.pause()
      audio.removeAttribute('src')
    } catch {
      /* 忽略停止播放时的异常 */
    }
  }
  playingId.value = null
}

async function playWord(word: VocabWord): Promise<void> {
  if (syncingId.value === word.id) return
  if (playingId.value === word.id) {
    stopAudio()
    return
  }
  stopAudio()
  const seq = ++audioSeq
  syncingId.value = word.id
  try {
    const synth = await synthesizeSpeech(word.word, null, 1.0)
    if (seq !== audioSeq) return
    syncingId.value = null
    const url = toAudioUrl(synth.audioLocalPath)
    if (!url) throw new Error('合成结果为空')
    const audio = new Audio(url)
    audioInstance = audio
    playingId.value = word.id
    audio.onended = () => {
      if (audioInstance === audio) {
        audioInstance = null
        playingId.value = null
      }
    }
    audio.onerror = () => {
      if (audioInstance === audio) {
        audioInstance = null
        playingId.value = null
      }
    }
    await audio.play()
  } catch (err) {
    if (seq !== audioSeq) return
    stopAudio()
    app.toast('error', `朗读暂不可用：${errorMessage(err, 'TTS 合成失败')}`)
  }
}

function requestDelete(word: VocabWord): void {
  deletingId.value = word.id
  deleteError.value = ''
}

function closeDeleteDialog(): void {
  if (deleting.value) return
  deletingId.value = null
  deleteError.value = ''
}

async function handleDeleteConfirm(): Promise<void> {
  const id = deletingId.value
  if (!id || deleting.value) return
  deleting.value = true
  deleteError.value = ''
  try {
    await deleteVocabWord(id)
    words.value = words.value.filter((word) => word.id !== id)
    if (playingId.value === id || syncingId.value === id) stopAudio()
    deletingId.value = null
    app.toast('success', '已从单词本移除')
  } catch (err) {
    deleteError.value = errorMessage(err, '删除失败，请稍后重试')
  } finally {
    deleting.value = false
  }
}

watch(query, () => {
  if (searchTimer !== null) clearTimeout(searchTimer)
  searchTimer = setTimeout(() => {
    searchTimer = null
    void loadWords()
  }, SEARCH_DEBOUNCE_MS)
})

onMounted(() => {
  unsubscribeVocabChanges = subscribeVocabChanges(() => {
    void loadWords()
  })
  void loadPassages()
  void loadWords()
})

onBeforeUnmount(() => {
  unsubscribeVocabChanges?.()
  unsubscribeVocabChanges = null
  requestSeq += 1
  passagesSeq += 1
  if (searchTimer !== null) {
    clearTimeout(searchTimer)
    searchTimer = null
  }
  stopAudio()
})
</script>

<template>
  <div class="vocab-book">
    <PageHeader title="单词本" :subtitle="pageSubtitle">
      <template #actions>
        <div class="mode-tabs" role="tablist" aria-label="词汇学习模式">
          <button
            type="button"
            role="tab"
            class="mode-tab"
            :class="{ 'is-active': activeTab === 'passages' }"
            :aria-selected="activeTab === 'passages'"
            @click="handleTabClick('passages')"
          >
            <BookOpen :size="14" :stroke-width="1.9" aria-hidden="true" />
            <span>单词书</span>
          </button>
          <button
            type="button"
            role="tab"
            class="mode-tab"
            :class="{ 'is-active': activeTab === 'notebook' }"
            :aria-selected="activeTab === 'notebook'"
            @click="handleTabClick('notebook')"
          >
            <BookMarked :size="14" :stroke-width="1.9" aria-hidden="true" />
            <span>生词本</span>
          </button>
        </div>
      </template>
    </PageHeader>

    <!-- 单词书：书架 → 章节列表 → 短文记忆 / 本篇听写抽查 -->
    <template v-if="activeTab === 'passages'">
      <VocabDictationView
        v-if="passageDictationSource !== null"
        :source="passageDictationSource"
        :passages="passages"
        @back="
          () => {
            passageDictationSource = null
            void loadPassages()
          }
        "
        @completed="
          () => {
            void loadPassages()
            void app.refreshOverview()
          }
        "
      />
      <VocabPassageReader
        v-else-if="activePassageId !== null"
        :passage-id="activePassageId"
        :passages="passages"
        @back="activePassageId = null"
        @select-passage="(id) => (activePassageId = id)"
        @start-dictation="startPassageDictation"
        @progress-changed="loadPassages"
      />
      <VocabPassageShelf
        v-else
        v-model:active-book-id="activeBookId"
        :passages="passages"
        :loading="passagesLoading"
        :error="passagesError"
        @refresh="loadPassages"
        @open-passage="openPassage"
        @start-passage-dictation="startPassageDictationQuick"
      />
    </template>

    <!-- 原有生词本 -->
    <template v-else>
      <div class="notebook-bar">
        <div class="vocab-search">
          <Search :size="14" :stroke-width="1.9" aria-hidden="true" />
          <input
            v-model="query"
            type="search"
            class="vocab-search__input"
            placeholder="搜索单词或释义…"
            aria-label="搜索单词或释义"
            autocomplete="off"
            spellcheck="false"
          />
          <LoaderCircle
            v-if="loading && loaded"
            :size="13"
            class="animate-spin"
            aria-hidden="true"
          />
          <button
            v-else-if="query"
            type="button"
            class="vocab-search__clear"
            aria-label="清空搜索"
            title="清空搜索"
            @click="clearSearch"
          >
            <X :size="13" :stroke-width="2" aria-hidden="true" />
          </button>
        </div>
        <button
          type="button"
          class="vocab-refresh"
          :disabled="loading"
          aria-label="刷新单词本"
          title="刷新单词本"
          @click="loadWords"
        >
          <RefreshCw
            :size="14"
            :stroke-width="1.9"
            :class="{ 'animate-spin': loading }"
            aria-hidden="true"
          />
        </button>
      </div>

      <div v-if="loading && !loaded" class="vocab-state" role="status">
        <LoaderCircle :size="22" class="animate-spin" aria-hidden="true" />
        <p>正在加载单词本…</p>
      </div>

      <div
        v-else-if="error && words.length === 0"
        class="vocab-state vocab-state--error"
        role="alert"
      >
        <AlertTriangle :size="22" aria-hidden="true" />
        <p>{{ error }}</p>
        <button type="button" class="btn btn-secondary btn-sm" @click="loadWords">重试</button>
      </div>

      <div v-else-if="words.length === 0" class="vocab-state vocab-state--empty">
        <div class="vocab-state__icon">
          <BookMarked :size="28" :stroke-width="1.6" aria-hidden="true" />
        </div>
        <template v-if="hasQuery">
          <p class="vocab-state__title">没有找到匹配的单词</p>
          <p class="vocab-state__desc">换个关键词试试，或清空搜索查看全部收藏。</p>
          <button type="button" class="btn btn-secondary btn-sm" @click="clearSearch">
            清空搜索
          </button>
        </template>
        <template v-else>
          <p class="vocab-state__title">单词本还是空的</p>
          <p class="vocab-state__desc">
            在精听、阅读、写作中划词收藏，或在「短文背词」中完成听写抽查，词汇都会自动沉淀到这里。
          </p>
        </template>
      </div>

      <template v-else>
        <div v-if="error" class="vocab-inline-error" role="alert">
          <AlertTriangle :size="14" aria-hidden="true" />
          <span>{{ error }}</span>
          <button type="button" class="vocab-inline-error__retry" @click="loadWords">重试</button>
        </div>

        <div class="vocab-meta">
          <span class="tabular-nums">
            {{ hasQuery ? `找到 ${words.length} 个结果` : `共 ${words.length} 个单词` }}
          </span>
          <span class="vocab-meta__hint">按最近更新排序</span>
        </div>

        <ul class="vocab-list">
          <li v-for="word in words" :key="word.id" class="vocab-card">
            <div class="vocab-card__head">
              <div class="vocab-card__word-group">
                <h2 class="vocab-card__word">{{ word.word }}</h2>
                <span v-if="word.phonetic" class="vocab-card__phonetic">{{ word.phonetic }}</span>
                <button
                  type="button"
                  class="vocab-card__play"
                  :class="{ 'is-playing': playingId === word.id || syncingId === word.id }"
                  :aria-label="
                    syncingId === word.id
                      ? `正在合成 ${word.word} 的读音`
                      : playingId === word.id
                        ? `停止朗读 ${word.word}`
                        : `朗读 ${word.word}`
                  "
                  :title="playingId === word.id ? '停止朗读' : '朗读单词'"
                  :disabled="syncingId === word.id"
                  @click="playWord(word)"
                >
                  <LoaderCircle
                    v-if="syncingId === word.id"
                    :size="13"
                    class="animate-spin"
                    aria-hidden="true"
                  />
                  <Volume2 v-else :size="14" :stroke-width="1.9" aria-hidden="true" />
                </button>
              </div>
              <button
                type="button"
                class="vocab-card__delete"
                :aria-label="`删除 ${word.word}`"
                title="移出单词本"
                @click="requestDelete(word)"
              >
                <Trash2 :size="14" :stroke-width="1.9" aria-hidden="true" />
              </button>
            </div>

            <p v-if="word.meaningSnapshot" class="vocab-card__meaning">
              {{ word.meaningSnapshot }}
            </p>
            <p v-else class="vocab-card__meaning vocab-card__meaning--empty">暂无释义</p>

            <blockquote v-if="word.contextSentence" class="vocab-card__context">
              {{ word.contextSentence }}
            </blockquote>

            <div class="vocab-card__foot">
              <span class="vocab-card__source">{{ sourceModuleLabel(word.sourceModule) }}</span>
              <span v-for="tag in word.tags" :key="tag" class="vocab-card__tag">#{{ tag }}</span>
              <span
                v-if="word.createdAt"
                class="vocab-card__date tabular-nums"
                :title="`收藏于 ${formatDate(word.createdAt)}`"
              >
                {{ formatDate(word.createdAt) }}
              </span>
            </div>
          </li>
        </ul>
      </template>

      <ConfirmDialog
        :open="deletingId !== null"
        title="移出单词本"
        :description="deleteDescription"
        confirm-label="删除"
        :loading="deleting"
        :error="deleteError || null"
        @confirm="handleDeleteConfirm"
        @cancel="closeDeleteDialog"
        @update:open="(value) => !value && closeDeleteDialog()"
      />
    </template>
  </div>
</template>

<style scoped>
.vocab-book {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
  padding-bottom: 32px;
}

.mode-tabs {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-subtle);
}

.mode-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 11px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.mode-tab:hover {
  color: var(--text-primary);
}

.mode-tab.is-active {
  border-color: var(--border-subtle);
  background: var(--bg-surface);
  color: var(--accent);
}

.notebook-bar {
  display: flex;
  align-items: center;
  gap: 8px;
}

.vocab-search {
  display: flex;
  align-items: center;
  gap: 7px;
  width: min(300px, 72vw);
  height: 36px;
  padding: 0 10px 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  transition: border-color 0.14s ease;
}

.vocab-search:focus-within {
  border-color: var(--accent);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.vocab-search__input {
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--text-primary);
  font-size: 12.5px;
}

.vocab-search__input::placeholder {
  color: var(--text-faint);
}

.vocab-search__input::-webkit-search-cancel-button {
  display: none;
}

.vocab-search__clear {
  display: grid;
  flex: none;
  place-items: center;
  width: 20px;
  height: 20px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.vocab-search__clear:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.vocab-refresh {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.vocab-refresh:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.vocab-refresh:disabled {
  opacity: 0.55;
}

.vocab-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 56px 20px;
  border: 1px dashed var(--border-subtle);
  border-radius: 20px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 12.5px;
  text-align: center;
}

.vocab-state--error {
  color: var(--sem-err);
}

.vocab-state__icon {
  display: grid;
  place-items: center;
  width: 56px;
  height: 56px;
  border-radius: 18px;
  background: var(--accent-soft);
  color: var(--accent);
}

.vocab-state__title {
  color: var(--text-primary);
  font-size: 15px;
  font-weight: 600;
}

.vocab-state__desc {
  max-width: 34em;
  color: var(--text-muted);
  line-height: 1.7;
}

.vocab-inline-error {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid color-mix(in srgb, var(--sem-err) 35%, var(--border-subtle));
  border-radius: 12px;
  background: var(--sem-err-bg);
  color: var(--sem-err);
  font-size: 12.5px;
}

.vocab-inline-error__retry {
  flex: none;
  margin-left: auto;
  color: inherit;
  font-weight: 600;
  text-decoration: underline;
}

.vocab-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 0 2px;
  color: var(--text-muted);
  font-size: 12px;
}

.vocab-meta__hint {
  color: var(--text-faint);
}

.vocab-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.vocab-card {
  padding: 14px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  transition: border-color 0.14s ease;
}

.vocab-card:hover {
  border-color: var(--border-strong);
}

.vocab-card__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.vocab-card__word-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  min-width: 0;
}

.vocab-card__word {
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 650;
  line-height: 1.3;
  letter-spacing: -0.015em;
  overflow-wrap: anywhere;
}

.vocab-card__phonetic {
  color: var(--text-muted);
  font-size: 12.5px;
  line-height: 1.4;
}

.vocab-card__play {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 27px;
  height: 27px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.vocab-card__play:hover:not(:disabled),
.vocab-card__play.is-playing {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.vocab-card__play:disabled {
  cursor: wait;
}

.vocab-card__delete {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.vocab-card__delete:hover {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.vocab-card__meaning {
  margin-top: 8px;
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.65;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.vocab-card__meaning--empty {
  color: var(--text-faint);
}

.vocab-card__context {
  margin: 10px 0 0;
  padding: 8px 11px;
  border-left: 2px solid var(--accent-border);
  border-radius: 0 8px 8px 0;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.65;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.vocab-card__foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  margin-top: 10px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.vocab-card__source {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.vocab-card__tag {
  color: var(--text-muted);
}

.vocab-card__date {
  margin-left: auto;
  color: var(--text-faint);
}

@media (max-width: 640px) {
  .vocab-card {
    padding: 12px 13px;
  }

  .vocab-card__word {
    font-size: 17.5px;
  }
}
</style>
