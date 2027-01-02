<script setup lang="ts">
/**
 * 右侧推挤式 Markdown 草稿纸（与 Copilot 同级：360px 推挤分栏，窄屏悬浮覆盖）。
 * - 多标签：列出当前 scope 的 scratchpad_notes，支持新建 / 切换 / 删除；
 * - 原生 <textarea> 与轻量 Markdown 预览双态切换（先转义 HTML，安全渲染标题/粗体/列表等）；
 * - 500ms 防抖自动保存，新建时先落库拿到 id；切换/删除/关闭前 flush，卸载时清理定时器。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Check, Eye, LoaderCircle, NotebookPen, Pencil, Plus, X } from 'lucide-vue-next'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import {
  deleteScratchpadNote,
  listScratchpadNotes,
  saveScratchpadNote,
  type ScratchpadNote,
  type SaveScratchpadInput,
} from '@/api/scratchpad'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'

const emit = defineEmits<{ close: [] }>()

const AUTOSAVE_DELAY_MS = 500
const DEFAULT_TITLE = '未命名草稿'
const MAX_TITLE_LENGTH = 40
/**
 * 草稿按 scope 隔离。mock store 目前没有当前 mock session id，因此统一落到 global；
 * 接口已保留 scopeType / scopeRefId，后续接入会话 ID 后可直接切换为 mock scope。
 */
const SCOPE_TYPE = 'global'

const EDITOR_PLACEHOLDER = '# 标题\n\n支持 **粗体**、`行内代码`、列表与引用，每 0.5 秒自动保存…'

type SaveState = 'idle' | 'dirty' | 'saving' | 'saved' | 'error'

const app = useAppStore()

const notes = ref<ScratchpadNote[]>([])
const activeId = ref<string | null>(null)
const content = ref('')
const mode = ref<'edit' | 'preview'>('edit')
const loading = ref(false)
const loadError = ref('')
const creating = ref(false)
const deleting = ref(false)
const saveState = ref<SaveState>('idle')
const saveError = ref('')
const lastSavedAt = ref<number | null>(null)
const deleteTargetId = ref<string | null>(null)
const textareaRef = ref<HTMLTextAreaElement | null>(null)

/** 当前活动草稿已落库的正文基线：只有 content 与它不同才会触发自动保存。 */
let savedContent = ''
let saveTimer: ReturnType<typeof setTimeout> | null = null
let savePromise: Promise<void> | null = null
let disposed = false

const hasNotes = computed(() => notes.value.length > 0)
const activeNote = computed<ScratchpadNote | null>(
  () => notes.value.find((note) => note.id === activeId.value) ?? null,
)
const deleteTarget = computed(
  () => notes.value.find((note) => note.id === deleteTargetId.value) ?? null,
)
const deleteDescription = computed(() => {
  const target = deleteTarget.value
  if (!target) return '确定删除这份草稿吗？删除后无法恢复。'
  return `确定删除「${tabLabel(target)}」吗？删除后无法恢复。`
})

const saveStatusText = computed(() => {
  if (saveState.value === 'saving') return '保存中…'
  if (saveState.value === 'error') return `保存失败：${saveError.value || '请稍后重试'}`
  if (saveState.value === 'dirty') return '有未保存更改'
  if (saveState.value === 'saved') {
    return lastSavedAt.value ? `已保存 ${formatClock(lastSavedAt.value)}` : '已保存'
  }
  return hasNotes.value ? '自动保存' : ''
})

const saveStatusTone = computed(() => {
  if (saveState.value === 'error') return 'error'
  if (saveState.value === 'saving') return 'busy'
  if (saveState.value === 'saved') return 'ok'
  return 'idle'
})

const previewHtml = computed(() => renderMarkdown(content.value))

function formatClock(timestampMs: number): string {
  const date = new Date(timestampMs)
  const pad = (value: number): string => String(value).padStart(2, '0')
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`
}

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

/** 行内格式：`code`、**粗体**、__粗体__（调用前已做 HTML 转义）。 */
function renderInline(raw: string): string {
  return escapeHtml(raw)
    .replace(/`([^`\n]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>')
    .replace(/__([^_\n]+)__/g, '<strong>$1</strong>')
}

/**
 * 轻量 Markdown → HTML：标题、段落/换行、粗体、行内代码、列表与引用。
 * 所有用户文本先经过 escapeHtml，因此可安全用于 v-html。
 */
function renderMarkdown(source: string): string {
  const lines = source.replace(/\r\n?/g, '\n').split('\n')
  const html: string[] = []
  let paragraph: string[] = []
  let listType: 'ul' | 'ol' | null = null
  let listItems: string[] = []

  const flushParagraph = (): void => {
    if (paragraph.length === 0) return
    html.push(`<p>${paragraph.map(renderInline).join('<br>')}</p>`)
    paragraph = []
  }
  const flushList = (): void => {
    if (!listType || listItems.length === 0) {
      listType = null
      listItems = []
      return
    }
    const items = listItems.map((item) => `<li>${renderInline(item)}</li>`).join('')
    html.push(`<${listType}>${items}</${listType}>`)
    listType = null
    listItems = []
  }

  for (const rawLine of lines) {
    const line = rawLine.replace(/\s+$/, '')
    if (!line.trim()) {
      flushParagraph()
      flushList()
      continue
    }

    const heading = /^(#{1,6})\s+(.*)$/.exec(line)
    if (heading) {
      flushParagraph()
      flushList()
      const depth = Math.min(3, Math.max(1, (heading[1] ?? '#').length))
      const tag = depth === 1 ? 'h3' : depth === 2 ? 'h4' : 'h5'
      html.push(`<${tag}>${renderInline(heading[2] ?? '')}</${tag}>`)
      continue
    }

    const unordered = /^\s*[-*+]\s+(.*)$/.exec(line)
    if (unordered) {
      flushParagraph()
      if (listType !== 'ul') {
        flushList()
        listType = 'ul'
      }
      listItems.push(unordered[1] ?? '')
      continue
    }

    const ordered = /^\s*\d+[.)]\s+(.*)$/.exec(line)
    if (ordered) {
      flushParagraph()
      if (listType !== 'ol') {
        flushList()
        listType = 'ol'
      }
      listItems.push(ordered[1] ?? '')
      continue
    }

    const quote = /^\s*>\s?(.*)$/.exec(line)
    if (quote) {
      flushParagraph()
      flushList()
      html.push(`<blockquote>${renderInline(quote[1] ?? '')}</blockquote>`)
      continue
    }

    flushList()
    paragraph.push(line)
  }

  flushParagraph()
  flushList()
  return html.join('')
}

/** 标签标题取正文首行（去掉常见 Markdown 记号），未命名时回退默认标题。 */
function deriveTitle(markdown: string): string {
  const firstLine =
    markdown
      .split(/\r?\n/)
      .map((line) => line.trim())
      .find((line) => line.length > 0) ?? ''
  const plain = firstLine
    .replace(/^#{1,6}\s*/, '')
    .replace(/^>\s*/, '')
    .replace(/^[-*+]\s+/, '')
    .replace(/^\d+[.)]\s+/, '')
    .replace(/[*_`~]/g, '')
    .trim()
  if (!plain) return DEFAULT_TITLE
  return plain.length > MAX_TITLE_LENGTH ? `${plain.slice(0, MAX_TITLE_LENGTH - 1)}…` : plain
}

function tabLabel(note: ScratchpadNote): string {
  if (note.id === activeId.value && content.value !== savedContent) {
    return deriveTitle(content.value)
  }
  return note.title || DEFAULT_TITLE
}

function upsertNote(saved: ScratchpadNote): void {
  const index = notes.value.findIndex((note) => note.id === saved.id)
  if (index >= 0) notes.value.splice(index, 1, saved)
  else notes.value.unshift(saved)
}

function loadNoteIntoEditor(note: ScratchpadNote | null): void {
  clearSaveTimer()
  activeId.value = note?.id ?? null
  savedContent = note?.contentMd ?? ''
  content.value = note?.contentMd ?? ''
  saveError.value = ''
  lastSavedAt.value = note?.updatedAt ?? null
  saveState.value = note ? 'saved' : 'idle'
}

function clearSaveTimer(): void {
  if (saveTimer !== null) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
}

function scheduleSave(delay = AUTOSAVE_DELAY_MS): void {
  clearSaveTimer()
  saveTimer = setTimeout(() => {
    saveTimer = null
    void saveActive()
  }, delay)
}

/** 通过函数读取，避免 TS 因同一函数内先赋值 'saving' 而把 await 后的状态窄化。 */
function isSaveErrorState(): boolean {
  return saveState.value === 'error'
}

/** 把当前活动草稿保存到数据库；并发调用会串行等待，保存期间的新输入会在结束后再排一次保存。 */
async function saveActive(): Promise<void> {
  clearSaveTimer()
  if (savePromise) await savePromise
  const note = activeNote.value
  if (!note) return
  const snapshot = content.value
  if (snapshot === savedContent) {
    if (saveState.value === 'dirty') {
      saveState.value = lastSavedAt.value ? 'saved' : 'idle'
    }
    return
  }

  const targetId = note.id
  saveState.value = 'saving'
  saveError.value = ''
  const input: SaveScratchpadInput = {
    id: targetId,
    title: deriveTitle(snapshot),
    contentMd: snapshot,
    scopeType: note.scopeType || SCOPE_TYPE,
    scopeRefId: note.scopeRefId ?? null,
  }
  const task = (async () => {
    try {
      const saved = await saveScratchpadNote(input)
      upsertNote(saved)
      if (activeId.value === targetId) {
        savedContent = snapshot
        lastSavedAt.value = saved.updatedAt
        saveState.value = content.value === snapshot ? 'saved' : 'dirty'
      }
    } catch (err) {
      if (activeId.value === targetId) {
        saveState.value = 'error'
        saveError.value = errorMessage(err, '保存草稿失败')
      }
    }
  })()
  savePromise = task
  try {
    await task
  } finally {
    if (savePromise === task) savePromise = null
    if (!disposed && activeId.value && activeNote.value && content.value !== savedContent) {
      if (!isSaveErrorState()) scheduleSave()
    }
  }
}

/** 立即保存当前未落库的改动；返回当前正文是否已全部持久化。 */
async function flushSave(): Promise<boolean> {
  clearSaveTimer()
  if (savePromise) await savePromise
  if (activeNote.value && content.value !== savedContent) await saveActive()
  return content.value === savedContent
}

async function loadNotes(): Promise<void> {
  loading.value = true
  loadError.value = ''
  try {
    const list = await listScratchpadNotes(SCOPE_TYPE)
    notes.value = list
    const next = list.find((note) => note.id === activeId.value) ?? list[0] ?? null
    loadNoteIntoEditor(next)
  } catch (err) {
    loadError.value = errorMessage(err, '加载草稿失败')
  } finally {
    loading.value = false
  }
}

async function createNote(): Promise<void> {
  if (creating.value) return
  if (!(await flushSave())) {
    app.toast('error', '当前草稿尚未保存，请稍后重试')
    return
  }
  creating.value = true
  try {
    const saved = await saveScratchpadNote({
      title: DEFAULT_TITLE,
      contentMd: '',
      scopeType: SCOPE_TYPE,
    })
    upsertNote(saved)
    loadNoteIntoEditor(saved)
    mode.value = 'edit'
    await nextTick()
    textareaRef.value?.focus()
  } catch (err) {
    app.toast('error', `新建草稿失败：${errorMessage(err)}`)
  } finally {
    creating.value = false
  }
}

async function selectNote(id: string): Promise<void> {
  if (id === activeId.value) return
  if (!(await flushSave())) {
    app.toast('error', '当前草稿尚未保存，请稍后重试')
    return
  }
  const note = notes.value.find((item) => item.id === id) ?? null
  loadNoteIntoEditor(note)
}

function requestDelete(id: string): void {
  deleteTargetId.value = id
}

async function handleDeleteConfirm(): Promise<void> {
  const id = deleteTargetId.value
  if (!id || deleting.value) return
  const wasActive = id === activeId.value
  if (wasActive && !(await flushSave())) {
    deleteTargetId.value = null
    app.toast('error', '当前草稿尚未保存，已取消删除')
    return
  }
  deleting.value = true
  try {
    await deleteScratchpadNote(id)
    const index = notes.value.findIndex((note) => note.id === id)
    if (index >= 0) notes.value.splice(index, 1)
    deleteTargetId.value = null
    if (wasActive) {
      const next = notes.value[Math.min(index, notes.value.length - 1)] ?? null
      loadNoteIntoEditor(next)
    }
    app.toast('success', '已删除草稿')
  } catch (err) {
    app.toast('error', `删除草稿失败：${errorMessage(err)}`)
  } finally {
    deleting.value = false
  }
}

function closeDeleteDialog(): void {
  if (deleting.value) return
  deleteTargetId.value = null
}

watch(content, () => {
  if (!activeNote.value) return
  if (content.value === savedContent) {
    clearSaveTimer()
    if (!savePromise) saveState.value = lastSavedAt.value ? 'saved' : 'idle'
    return
  }
  saveState.value = 'dirty'
  scheduleSave()
})

onMounted(() => {
  void loadNotes()
})

onBeforeUnmount(() => {
  disposed = true
  clearSaveTimer()
  // 卸载时把尚未落库的改动 flush 到后端（App 用 v-if 关闭抽屉，必须在此保存）。
  void flushSave()
})
</script>

<template>
  <aside
    class="scratch-drawer"
    aria-label="草稿纸"
    data-testid="scratchpad-drawer"
    @keydown.esc.stop="emit('close')"
  >
    <header class="scratch-drawer__head">
      <div class="scratch-drawer__brand">
        <NotebookPen :size="18" :stroke-width="1.75" aria-hidden="true" />
        <span class="scratch-drawer__title">草稿纸</span>
        <span class="scratch-drawer__tag">Markdown</span>
      </div>
      <button
        type="button"
        class="scratch-drawer__icon"
        title="关闭草稿纸"
        aria-label="关闭草稿纸"
        @click="emit('close')"
      >
        <X :size="15" :stroke-width="1.75" aria-hidden="true" />
      </button>
    </header>

    <div class="scratch-drawer__tabs" role="tablist" aria-label="草稿标签">
      <div
        v-for="note in notes"
        :key="note.id"
        class="scratch-tab"
        :class="{ 'is-active': note.id === activeId }"
      >
        <button
          type="button"
          role="tab"
          class="scratch-tab__label"
          :aria-selected="note.id === activeId"
          :title="tabLabel(note)"
          @click="selectNote(note.id)"
        >
          <span class="scratch-tab__text">{{ tabLabel(note) }}</span>
        </button>
        <button
          type="button"
          class="scratch-tab__close"
          :aria-label="`删除草稿 ${tabLabel(note)}`"
          title="删除草稿"
          @click.stop="requestDelete(note.id)"
        >
          <X :size="11" :stroke-width="2" aria-hidden="true" />
        </button>
      </div>
      <button
        type="button"
        class="scratch-tab-add"
        :disabled="creating || loading || Boolean(loadError)"
        :aria-label="creating ? '正在新建草稿' : '新建草稿'"
        :title="creating ? '正在新建草稿' : '新建草稿'"
        @click="createNote"
      >
        <LoaderCircle v-if="creating" :size="14" class="animate-spin" aria-hidden="true" />
        <Plus v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
      </button>
    </div>

    <div class="scratch-drawer__body">
      <div v-if="loading" class="scratch-state" role="status">
        <LoaderCircle :size="20" class="animate-spin" aria-hidden="true" />
        <p>正在加载草稿…</p>
      </div>

      <div v-else-if="loadError" class="scratch-state scratch-state--error" role="alert">
        <p>{{ loadError }}</p>
        <button type="button" class="btn btn-secondary btn-sm" @click="loadNotes">重试</button>
      </div>

      <div v-else-if="!hasNotes" class="scratch-state scratch-state--empty">
        <NotebookPen :size="26" :stroke-width="1.6" aria-hidden="true" />
        <p class="scratch-state__title">还没有草稿</p>
        <p class="scratch-state__desc">新建一份草稿，随手记下阅读思路、写作提纲或听力线索。</p>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          :disabled="creating"
          @click="createNote"
        >
          <LoaderCircle v-if="creating" :size="13" class="animate-spin" aria-hidden="true" />
          <Plus v-else :size="14" :stroke-width="2" aria-hidden="true" />
          <span>新建草稿</span>
        </button>
      </div>

      <template v-else>
        <div class="scratch-toolbar">
          <div class="scratch-mode" role="group" aria-label="编辑或预览草稿">
            <button
              type="button"
              :class="{ 'is-active': mode === 'edit' }"
              :aria-pressed="mode === 'edit'"
              @click="mode = 'edit'"
            >
              <Pencil :size="12" :stroke-width="1.9" aria-hidden="true" />
              <span>编辑</span>
            </button>
            <button
              type="button"
              :class="{ 'is-active': mode === 'preview' }"
              :aria-pressed="mode === 'preview'"
              @click="mode = 'preview'"
            >
              <Eye :size="12" :stroke-width="1.9" aria-hidden="true" />
              <span>预览</span>
            </button>
          </div>
          <span
            class="scratch-status"
            :class="`scratch-status--${saveStatusTone}`"
            role="status"
            aria-live="polite"
            :title="saveState === 'error' ? saveError : saveStatusText"
          >
            <LoaderCircle
              v-if="saveState === 'saving'"
              :size="11"
              class="animate-spin"
              aria-hidden="true"
            />
            <Check
              v-else-if="saveState === 'saved'"
              :size="11"
              :stroke-width="2.2"
              aria-hidden="true"
            />
            <span>{{ saveStatusText }}</span>
          </span>
        </div>

        <textarea
          v-if="mode === 'edit'"
          ref="textareaRef"
          v-model="content"
          class="scratch-editor"
          :placeholder="EDITOR_PLACEHOLDER"
          :aria-label="`草稿正文：${activeNote?.title ?? DEFAULT_TITLE}`"
          spellcheck="false"
        ></textarea>
        <div v-else class="scratch-preview scroll-soft" aria-label="草稿预览">
          <!-- eslint-disable-next-line vue/no-v-html -->
          <div v-if="previewHtml" class="scratch-preview__content" v-html="previewHtml"></div>
          <p v-else class="scratch-preview__empty">还没有内容，切换到「编辑」开始写吧。</p>
        </div>
      </template>
    </div>

    <ConfirmDialog
      :open="deleteTargetId !== null"
      title="删除草稿"
      :description="deleteDescription"
      confirm-label="删除"
      :loading="deleting"
      @confirm="handleDeleteConfirm"
      @cancel="closeDeleteDialog"
      @update:open="(value) => !value && closeDeleteDialog()"
    />
  </aside>
</template>

<style scoped>
.scratch-drawer {
  display: flex;
  flex: 0 0 360px;
  flex-direction: column;
  width: 360px;
  height: 100%;
  border-left: 1px solid var(--border-subtle);
  background: var(--bg-surface);
  color: var(--text-primary);
  z-index: 45;
}

.scratch-drawer__head {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  height: 48px;
  padding: 0 12px 0 14px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.scratch-drawer__brand {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  color: var(--accent);
}

.scratch-drawer__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
}

.scratch-drawer__tag {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.scratch-drawer__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.scratch-drawer__icon:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.scratch-drawer__tabs {
  display: flex;
  flex: none;
  align-items: center;
  gap: 4px;
  padding: 8px 10px;
  overflow-x: auto;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
  scrollbar-width: none;
}

.scratch-drawer__tabs::-webkit-scrollbar {
  display: none;
}

.scratch-tab {
  display: inline-flex;
  flex: none;
  align-items: center;
  max-width: 172px;
  height: 28px;
  border: 1px solid transparent;
  border-radius: 9px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease,
    border-color 0.14s ease;
}

.scratch-tab:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.scratch-tab.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.scratch-tab__label {
  display: block;
  min-width: 0;
  height: 100%;
  padding: 0 4px 0 9px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  font-weight: 500;
  line-height: 26px;
}

.scratch-tab__text {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.scratch-tab.is-active .scratch-tab__label {
  font-weight: 600;
}

.scratch-tab__close {
  display: grid;
  flex: none;
  place-items: center;
  width: 20px;
  height: 20px;
  margin-right: 3px;
  border-radius: 6px;
  color: inherit;
  opacity: 0.5;
  transition:
    opacity 0.14s ease,
    background-color 0.14s ease;
}

.scratch-tab__close:hover {
  background: color-mix(in srgb, var(--accent) 14%, transparent);
  opacity: 1;
}

.scratch-tab-add {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 9px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.scratch-tab-add:hover:not(:disabled) {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.scratch-tab-add:disabled {
  opacity: 0.4;
}

.scratch-drawer__body {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  gap: 8px;
  min-height: 0;
  padding: 10px 12px 12px;
}

.scratch-toolbar {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.scratch-mode {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.scratch-mode button {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 9px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.scratch-mode button:hover {
  color: var(--text-primary);
}

.scratch-mode button.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.scratch-status {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.4;
  text-align: right;
  text-overflow: ellipsis;
}

.scratch-status--ok {
  color: var(--sem-ok);
}

.scratch-status--error {
  color: var(--sem-err);
  white-space: normal;
}

.scratch-editor {
  flex: 1 1 0%;
  width: 100%;
  min-height: 0;
  padding: 12px 13px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  outline: none;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.7;
  resize: none;
  transition: border-color 0.14s ease;
}

.scratch-editor::placeholder {
  color: var(--text-faint);
}

.scratch-editor:focus {
  border-color: var(--accent);
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.scratch-preview {
  flex: 1 1 0%;
  min-height: 0;
  padding: 12px 13px;
  overflow-y: auto;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.scratch-preview__content {
  color: var(--text-primary);
  font-size: 13px;
  line-height: 1.7;
  word-break: break-word;
}

.scratch-preview__content :deep(h3) {
  margin: 0 0 8px;
  font-size: 17px;
  font-weight: 650;
  line-height: 1.35;
}

.scratch-preview__content :deep(h4) {
  margin: 12px 0 6px;
  font-size: 15px;
  font-weight: 600;
  line-height: 1.4;
}

.scratch-preview__content :deep(h5) {
  margin: 10px 0 4px;
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.4;
}

.scratch-preview__content :deep(p) {
  margin: 0 0 8px;
}

.scratch-preview__content :deep(ul),
.scratch-preview__content :deep(ol) {
  margin: 0 0 8px;
  padding-left: 20px;
}

.scratch-preview__content :deep(ul) {
  list-style: disc;
}

.scratch-preview__content :deep(ol) {
  list-style: decimal;
}

.scratch-preview__content :deep(li) {
  margin: 2px 0;
}

.scratch-preview__content :deep(strong) {
  font-weight: 650;
}

.scratch-preview__content :deep(code) {
  padding: 1px 5px;
  border-radius: 5px;
  background: var(--bg-subtle);
  font-size: 12px;
}

.scratch-preview__content :deep(blockquote) {
  margin: 0 0 8px;
  padding-left: 10px;
  border-left: 2px solid var(--accent-border);
  color: var(--text-secondary);
}

.scratch-preview__empty {
  color: var(--text-faint);
  font-size: 12.5px;
}

.scratch-state {
  display: flex;
  flex: 1 1 0%;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 28px 18px;
  color: var(--text-muted);
  font-size: 12.5px;
  text-align: center;
}

.scratch-state--error {
  color: var(--sem-err);
}

.scratch-state__title {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
}

.scratch-state__desc {
  max-width: 26em;
  color: var(--text-muted);
  line-height: 1.65;
}

@media (max-width: 899px) {
  .scratch-drawer {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    width: min(360px, 100vw);
    border-left: 1px solid var(--border-strong);
  }
}
</style>
