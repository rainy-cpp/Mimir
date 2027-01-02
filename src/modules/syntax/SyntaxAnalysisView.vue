<script setup lang="ts">
/**
 * 「句式分析」页：长难句成分高亮拆分（主/谓/宾/定/状/连接）。
 * - 左侧句单：按时间倒序展示，支持搜索、按出处筛选与删除（shallowRef 渲染）；
 * - 右侧拆解：顶部开关「只看主干 / 显示成分标签 / 朗读 / 加入复习」；
 *   大字号低饱和纯色高亮 + 细下划线；点击折叠胶囊可单独展开；
 *   底部折叠抽屉展示中文翻译与大白话结构说明；角落显示「本地分析」或「云端缓存」。
 */
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'
import {
  BookmarkPlus,
  Check,
  ChevronDown,
  ChevronUp,
  LoaderCircle,
  RefreshCw,
  Trash2,
  Volume2,
} from 'lucide-vue-next'
import { toAudioUrl } from '@/api/audio'
import { addReviewItem } from '@/api/review'
import {
  CHUNK_ROLE_META,
  addAndAnalyzeSentence,
  chunkRoleLabel,
  deleteAnalyzedSentence,
  listAnalyzedSentences,
  reanalyzeSentence,
  type AnalyzedSentenceDTO,
  type ChunkRole,
  type SentenceChunk,
} from '@/api/syntax'
import { synthesizeSpeech } from '@/api/tts'
import { useAppStore } from '@/stores/app'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { errorMessage } from '@/utils/errors'

const app = useAppStore()
const settingsModal = useSettingsModal()

const items = shallowRef<AnalyzedSentenceDTO[]>([])
const loading = ref(true)
const error = ref('')
const activeId = ref<number | null>(null)
const searchQuery = ref('')
const sourceFilter = ref('')

// 手动添加输入
const newSentence = ref('')
const analyzing = ref(false)
const reanalyzing = ref(false)

// 视图开关
const backboneOnly = ref(false)
const showLabels = ref(false)
const activeRoleFilter = ref<ChunkRole | null>(null)
const expandedCollapsed = ref<Record<number, boolean>>({})
const selectedChunkIdx = ref<number | null>(null)
const noteDrawerOpen = ref(true)

// 朗读 / 加入复习状态
const playing = ref(false)
const addedReview = ref(false)
let activeAudio: HTMLAudioElement | null = null

const sourceOptions = computed(() => {
  const seen = new Set<string>()
  const out: string[] = []
  for (const row of items.value) {
    if (row.sourceLabel && !seen.has(row.sourceLabel)) {
      seen.add(row.sourceLabel)
      out.push(row.sourceLabel)
    }
  }
  return out
})

const filteredItems = computed(() => {
  const q = searchQuery.value.trim().toLowerCase()
  const src = sourceFilter.value
  return items.value.filter((row) => {
    if (src && row.sourceLabel !== src) return false
    if (!q) return true
    return (
      row.sentenceEn.toLowerCase().includes(q) ||
      row.sourceLabel.toLowerCase().includes(q) ||
      row.translationZh.toLowerCase().includes(q)
    )
  })
})

const current = computed<AnalyzedSentenceDTO | null>(() => {
  if (activeId.value != null) {
    const found = items.value.find((i) => i.id === activeId.value)
    if (found) return found
  }
  return filteredItems.value[0] ?? items.value[0] ?? null
})

const engineLabel = computed(() => {
  const kind = current.value?.engineKind
  if (kind === 'local_ud') return '本地分析'
  if (kind === 'ai_cache') return '云端缓存'
  return '本地分析'
})

const selectedChunk = computed<SentenceChunk | null>(() => {
  const idx = selectedChunkIdx.value
  const item = current.value
  if (idx == null || !item) return null
  return item.chunks[idx] ?? null
})

function isFolded(chunk: SentenceChunk, idx: number): boolean {
  if (!backboneOnly.value) return false
  if (expandedCollapsed.value[idx]) return false
  return (
    chunk.role === 'attributive' ||
    chunk.role === 'adverbial' ||
    (chunk.role === 'connector' && chunk.foldable)
  )
}

function toggleFoldedChunk(idx: number): void {
  expandedCollapsed.value = {
    ...expandedCollapsed.value,
    [idx]: !expandedCollapsed.value[idx],
  }
  selectedChunkIdx.value = idx
}

function selectRoleLegend(role: ChunkRole): void {
  activeRoleFilter.value = activeRoleFilter.value === role ? null : role
}

function stopAudio(): void {
  if (activeAudio) {
    try {
      activeAudio.pause()
    } catch {
      /* ignore */
    }
    activeAudio = null
  }
  playing.value = false
}

function selectItem(id: number): void {
  stopAudio()
  activeId.value = id
  expandedCollapsed.value = {}
  selectedChunkIdx.value = null
  activeRoleFilter.value = null
  addedReview.value = false
}

async function fetchList(selectId?: number): Promise<void> {
  loading.value = true
  error.value = ''
  try {
    const list = await listAnalyzedSentences({ limit: 150 })
    items.value = list
    if (selectId != null) {
      selectItem(selectId)
    } else if (activeId.value == null && list[0]) {
      activeId.value = list[0].id
    }
  } catch (err) {
    error.value = errorMessage(err, '读取句单失败，请重试')
  } finally {
    loading.value = false
  }
}

async function handleAnalyzeSubmit(): Promise<void> {
  const text = newSentence.value.trim()
  if (!text || analyzing.value) return
  analyzing.value = true
  try {
    const created = await addAndAnalyzeSentence({
      sentenceEn: text,
      sourceLabel: '手动添加',
    })
    newSentence.value = ''
    await fetchList(created.id)
    app.toast('success', '已完成句式拆解')
  } catch (err) {
    app.toast('error', errorMessage(err, '句式分析失败'))
  } finally {
    analyzing.value = false
  }
}

async function handleReanalyze(prefer?: 'auto' | 'local' | 'ai'): Promise<void> {
  const item = current.value
  if (!item || reanalyzing.value) return
  reanalyzing.value = true
  try {
    const updated = await reanalyzeSentence(item.id, prefer ?? 'auto')
    items.value = items.value.map((row) => (row.id === updated.id ? updated : row))
    expandedCollapsed.value = {}
    selectedChunkIdx.value = null
    app.toast('success', '已更新拆解结果')
  } catch (err) {
    app.toast('error', errorMessage(err, '重新分析失败'))
  } finally {
    reanalyzing.value = false
  }
}

async function handleDelete(id: number): Promise<void> {
  try {
    await deleteAnalyzedSentence(id)
    items.value = items.value.filter((row) => row.id !== id)
    if (activeId.value === id) {
      activeId.value = items.value[0]?.id ?? null
    }
    app.toast('success', '已删除')
  } catch (err) {
    app.toast('error', errorMessage(err, '删除失败'))
  }
}

async function handlePlay(): Promise<void> {
  const text = current.value?.sentenceEn
  if (!text) return
  stopAudio()
  playing.value = true
  try {
    const res = await synthesizeSpeech(text, null, 1.0)
    const audio = new Audio(toAudioUrl(res.audioLocalPath))
    activeAudio = audio
    audio.onended = () => {
      if (activeAudio === audio) playing.value = false
    }
    audio.onerror = () => {
      if (activeAudio === audio) playing.value = false
    }
    await audio.play()
  } catch {
    playing.value = false
    app.toast('error', '暂时无法朗读')
  }
}

async function handleAddReview(): Promise<void> {
  const item = current.value
  if (!item || addedReview.value) return
  try {
    await addReviewItem({
      itemType: 'sentence',
      text: item.sentenceEn,
      translation: item.translationZh || undefined,
      note: item.noteZh || undefined,
    })
    addedReview.value = true
    app.toast('success', '已加入句子复习')
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', errorMessage(err, '加入复习失败'))
  }
}

function openModelSettings(): void {
  settingsModal.openSettingsModal('voice', 'models')
}

onMounted(() => {
  void fetchList()
})

onBeforeUnmount(() => {
  stopAudio()
})
</script>

<template>
  <div class="syn-page">
    <!-- 顶部极简输入条 -->
    <header class="syn-top">
      <h1 class="syn-title">句式分析</h1>
      <form class="syn-add-form" @submit.prevent="handleAnalyzeSubmit">
        <input
          v-model="newSentence"
          type="text"
          class="syn-add-input"
          placeholder="粘贴一句英文长难句，回车拆开看…"
          aria-label="输入待分析英文句子"
        />
        <button
          type="submit"
          class="btn btn-primary btn-sm"
          :disabled="analyzing || !newSentence.trim()"
        >
          <LoaderCircle v-if="analyzing" :size="14" class="animate-spin" aria-hidden="true" />
          <span>{{ analyzing ? '分析中…' : '分析' }}</span>
        </button>
      </form>
    </header>

    <div v-if="loading" class="syn-empty">
      <LoaderCircle :size="18" class="animate-spin" aria-hidden="true" />
      <span>正在加载句单…</span>
    </div>

    <div v-else-if="error" class="syn-empty syn-empty--err">
      <span>{{ error }}</span>
      <button type="button" class="btn btn-secondary btn-sm" @click="fetchList()">重试</button>
    </div>

    <div v-else class="syn-layout">
      <!-- 左侧句单 -->
      <aside class="syn-list-panel" aria-label="已收藏长难句">
        <div class="syn-list-filters">
          <input
            v-model="searchQuery"
            type="search"
            class="syn-filter-input"
            placeholder="搜句子或出处…"
            aria-label="搜索句单"
          />
          <select
            v-if="sourceOptions.length > 1"
            v-model="sourceFilter"
            class="syn-filter-select"
            aria-label="按出处筛选"
          >
            <option value="">全部出处</option>
            <option v-for="src in sourceOptions" :key="src" :value="src">{{ src }}</option>
          </select>
        </div>

        <div class="syn-list scroll-soft">
          <div
            v-for="row in filteredItems"
            :key="row.id"
            class="syn-row"
            :class="{ 'is-active': current?.id === row.id }"
            @click="selectItem(row.id)"
          >
            <div class="syn-row__body">
              <p class="syn-row__text">{{ row.sentenceEn }}</p>
              <span v-if="row.sourceLabel" class="syn-row__src">{{ row.sourceLabel }}</span>
            </div>
            <button
              type="button"
              class="syn-row__del"
              aria-label="删除句子"
              title="删除"
              @click.stop="handleDelete(row.id)"
            >
              <Trash2 :size="13" aria-hidden="true" />
            </button>
          </div>
          <p v-if="filteredItems.length === 0" class="syn-list-empty">
            还没有句子。在阅读页划线点「拆句子」，或在顶部粘贴一句试试。
          </p>
        </div>
      </aside>

      <!-- 右侧拆解区 -->
      <main class="syn-detail-panel">
        <div v-if="!current" class="syn-empty-detail">
          在左侧选一句，或在上方粘贴一句英文点「分析」。
        </div>

        <template v-else>
          <!-- 顶部控制条 -->
          <div class="syn-controls">
            <div class="syn-controls__left">
              <button
                type="button"
                class="syn-toggle"
                :class="{ 'is-active': backboneOnly }"
                @click="backboneOnly = !backboneOnly"
              >
                只看主干
              </button>
              <button
                type="button"
                class="syn-toggle"
                :class="{ 'is-active': showLabels }"
                @click="showLabels = !showLabels"
              >
                显示成分标签
              </button>
              <button
                type="button"
                class="syn-toggle"
                :class="{ 'is-active': playing }"
                @click="handlePlay"
              >
                <Volume2 :size="13" aria-hidden="true" />
                <span>朗读</span>
              </button>
              <button
                type="button"
                class="syn-toggle"
                :class="{ 'is-active': addedReview }"
                :disabled="addedReview"
                @click="handleAddReview"
              >
                <Check v-if="addedReview" :size="13" aria-hidden="true" />
                <BookmarkPlus v-else :size="13" aria-hidden="true" />
                <span>{{ addedReview ? '已加入复习' : '加入复习' }}</span>
              </button>
            </div>

            <button
              type="button"
              class="syn-engine-badge"
              title="查看本地模型设置"
              @click="openModelSettings"
            >
              {{ engineLabel }}
            </button>
          </div>

          <!-- 主视图：大字号成分高亮 -->
          <section class="syn-stage" aria-label="句子成分拆解">
            <p class="syn-sentence">
              <template v-for="(chunk, idx) in current.chunks" :key="idx">
                <button
                  v-if="isFolded(chunk, idx)"
                  type="button"
                  class="syn-fold-pill"
                  :title="`点击展开${chunkRoleLabel(chunk.role)}`"
                  @click="toggleFoldedChunk(idx)"
                >
                  [{{ chunkRoleLabel(chunk.role) }}]
                </button>
                <span
                  v-else
                  class="syn-chunk"
                  :class="[
                    `syn-chunk--${chunk.role}`,
                    {
                      'is-dimmed': activeRoleFilter !== null && activeRoleFilter !== chunk.role,
                      'is-selected': selectedChunkIdx === idx,
                    },
                  ]"
                  @mouseenter="selectedChunkIdx = idx"
                  @click="selectedChunkIdx = idx"
                >
                  <span v-if="showLabels" class="syn-chunk__tag">{{
                    chunkRoleLabel(chunk.role)
                  }}</span>
                  <span>{{ chunk.text }}</span>
                </span>
              </template>
            </p>

            <p v-if="selectedChunk" class="syn-chunk-tip">
              <strong>{{ chunkRoleLabel(selectedChunk.role) }}</strong>
              <span>{{ selectedChunk.note || '句子组成部分' }}</span>
            </p>
          </section>

          <!-- 6 类成分图例（点击可单类高亮） -->
          <div class="syn-legend" aria-label="成分图例">
            <button
              v-for="meta in CHUNK_ROLE_META"
              :key="meta.role"
              type="button"
              class="syn-legend-btn"
              :class="{ 'is-active': activeRoleFilter === meta.role }"
              @click="selectRoleLegend(meta.role)"
            >
              <span class="syn-dot" :class="`syn-dot--${meta.role}`"></span>
              <span>{{ meta.label }}</span>
            </button>
          </div>

          <!-- 底部抽屉：中文翻译 + 白话讲解 -->
          <section class="syn-note-card">
            <button type="button" class="syn-note-head" @click="noteDrawerOpen = !noteDrawerOpen">
              <span>翻译与结构说明</span>
              <ChevronUp v-if="noteDrawerOpen" :size="14" aria-hidden="true" />
              <ChevronDown v-else :size="14" aria-hidden="true" />
            </button>

            <div v-if="noteDrawerOpen" class="syn-note-body">
              <p v-if="current.translationZh" class="syn-trans">{{ current.translationZh }}</p>
              <p v-if="current.noteZh" class="syn-note">{{ current.noteZh }}</p>
              <div class="syn-note-actions">
                <button
                  type="button"
                  class="syn-toggle"
                  :disabled="reanalyzing"
                  @click="handleReanalyze('ai')"
                >
                  <LoaderCircle
                    v-if="reanalyzing"
                    :size="13"
                    class="animate-spin"
                    aria-hidden="true"
                  />
                  <RefreshCw v-else :size="13" aria-hidden="true" />
                  <span>{{ current.translationZh ? '重新分析' : '补充中文讲解' }}</span>
                </button>
              </div>
            </div>
          </section>
        </template>
      </main>
    </div>
  </div>
</template>

<style scoped>
.syn-page {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.syn-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.syn-title {
  margin: 0;
  color: var(--text-primary);
  font-size: 22px;
  font-weight: 700;
}

.syn-add-form {
  display: flex;
  flex: 1 1 320px;
  max-width: 640px;
  align-items: center;
  gap: 8px;
}

.syn-add-input {
  flex: 1 1 auto;
  height: 36px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13px;
}

.syn-add-input:focus-visible {
  outline: 2px solid var(--ring-focus);
  border-color: var(--accent);
}

.syn-layout {
  display: grid;
  grid-template-columns: 270px minmax(0, 1fr);
  gap: 12px;
  min-height: 500px;
}

.syn-list-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  min-height: 0;
  max-height: 70vh;
}

.syn-list-filters {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.syn-filter-input,
.syn-filter-select {
  height: 30px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12px;
}

.syn-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  overflow-y: auto;
  flex: 1 1 auto;
}

.syn-row {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 9px 10px;
  border: 1px solid transparent;
  border-radius: 10px;
  background: var(--bg-canvas);
  cursor: pointer;
}

.syn-row:hover {
  border-color: var(--border-strong);
}

.syn-row.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
}

.syn-row__body {
  flex: 1 1 auto;
  min-width: 0;
}

.syn-row__text {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  color: var(--text-primary);
  font-size: 12.5px;
  line-height: 1.45;
}

.syn-row__src {
  display: inline-block;
  margin-top: 4px;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
}

.syn-row__del {
  flex: none;
  padding: 3px;
  color: var(--text-faint);
  border-radius: 6px;
}

.syn-row__del:hover {
  color: var(--sem-err);
  background: var(--sem-err-bg);
}

.syn-list-empty {
  padding: 20px 6px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
  text-align: center;
}

.syn-detail-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 18px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
  min-width: 0;
}

.syn-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.syn-controls__left {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.syn-toggle {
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
}

.syn-toggle:hover:not(:disabled) {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.syn-toggle.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.syn-engine-badge {
  height: 24px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.syn-stage {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 20px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.syn-sentence {
  margin: 0;
  color: var(--text-primary);
  font-size: clamp(19px, 2.2vw, 24px);
  line-height: 2;
}

.syn-chunk {
  display: inline;
  padding: 2px 3px;
  border-radius: 5px;
  border-bottom: 2px solid transparent;
  cursor: pointer;
}

.syn-chunk.is-dimmed {
  opacity: 0.35;
}

.syn-chunk.is-selected {
  outline: 1.5px solid var(--accent);
}

.syn-chunk__tag {
  display: inline-block;
  margin-right: 3px;
  padding: 0 4px;
  border-radius: 4px;
  background: rgba(0, 0, 0, 0.08);
  font-size: 10px;
  font-weight: 700;
  vertical-align: middle;
}

/* 低饱和纯色底 + 细下划线（适配明暗主题） */
.syn-chunk--subject {
  background: rgba(37, 99, 235, 0.12);
  border-bottom-color: #2563eb;
}
.syn-chunk--predicate {
  background: rgba(220, 38, 38, 0.12);
  border-bottom-color: #dc2626;
}
.syn-chunk--object {
  background: rgba(5, 150, 105, 0.12);
  border-bottom-color: #059669;
}
.syn-chunk--attributive {
  background: rgba(217, 119, 6, 0.13);
  border-bottom-color: #d97706;
}
.syn-chunk--adverbial {
  background: rgba(124, 58, 237, 0.12);
  border-bottom-color: #7c3aed;
}
.syn-chunk--connector {
  background: rgba(100, 116, 139, 0.12);
  border-bottom-color: #64748b;
}

.syn-fold-pill {
  display: inline-flex;
  align-items: center;
  margin: 0 3px;
  padding: 1px 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
  vertical-align: middle;
}

.syn-fold-pill:hover {
  border-color: var(--accent-border);
  color: var(--accent);
}

.syn-chunk-tip {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 7px 11px;
  border-radius: 8px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12.5px;
}

.syn-chunk-tip strong {
  color: var(--text-primary);
}

.syn-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
}

.syn-legend-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 26px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.syn-legend-btn.is-active {
  border-color: var(--accent);
  color: var(--accent);
}

.syn-dot {
  width: 8px;
  height: 8px;
  border-radius: 999px;
}
.syn-dot--subject {
  background: #2563eb;
}
.syn-dot--predicate {
  background: #dc2626;
}
.syn-dot--object {
  background: #059669;
}
.syn-dot--attributive {
  background: #d97706;
}
.syn-dot--adverbial {
  background: #7c3aed;
}
.syn-dot--connector {
  background: #64748b;
}

.syn-note-card {
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-canvas);
}

.syn-note-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  padding: 10px 13px;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 650;
}

.syn-note-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 13px 13px;
}

.syn-trans {
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.6;
}

.syn-note {
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.syn-empty,
.syn-empty-detail {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 48px 16px;
  color: var(--text-muted);
  font-size: 13px;
}

.syn-empty--err {
  color: var(--sem-err);
}

@media (max-width: 820px) {
  .syn-layout {
    grid-template-columns: minmax(0, 1fr);
  }
  .syn-list-panel {
    max-height: 240px;
  }
}
</style>
