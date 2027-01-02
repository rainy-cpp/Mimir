<script setup lang="ts">
/**
 * Copilot Agent 预设、自定义系统提示词与长期记忆（含导入记忆）设置页。
 * 参考 DeepSeek Harness「Agent 预设」与 Gemini「Personal Intelligence / Import memory」交互。
 */
import { computed, reactive, ref } from 'vue'
import {
  Brain,
  Check,
  Code2,
  Download,
  Plus,
  RotateCcw,
  Sparkles,
  Trash2,
  Upload,
} from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import {
  useCopilotConfig,
  type AgentPreset,
  type MemoryCategory,
  type MemorySource,
} from '@/composables/useCopilotConfig'
import { useAppStore } from '@/stores/app'

const app = useAppStore()
const copilot = useCopilotConfig()

type SubTab = 'presets' | 'memory' | 'prefs'
const activeTab = ref<SubTab>('presets')

/* -------------------------------- Agent 预设 ------------------------------- */
const editingPresetId = ref<string | null>(null)
const presetEditorOpen = ref(false)
const presetForm = reactive({
  name: '',
  description: '',
  systemPrompt: '',
  temperature: 0.3,
  maxHistoryTurns: 6,
  includeSnapshot: true,
  includeMemory: true,
})

function openNewPreset(): void {
  editingPresetId.value = null
  Object.assign(presetForm, {
    name: '',
    description: '',
    systemPrompt: '',
    temperature: 0.3,
    maxHistoryTurns: 6,
    includeSnapshot: true,
    includeMemory: true,
  })
  presetEditorOpen.value = true
}

function openEditPreset(preset: AgentPreset): void {
  editingPresetId.value = preset.id
  Object.assign(presetForm, {
    name: preset.name,
    description: preset.description,
    systemPrompt: preset.systemPrompt,
    temperature: preset.temperature,
    maxHistoryTurns: preset.maxHistoryTurns,
    includeSnapshot: preset.includeSnapshot,
    includeMemory: preset.includeMemory,
  })
  presetEditorOpen.value = true
}

function closePresetEditor(): void {
  presetEditorOpen.value = false
  editingPresetId.value = null
}

function handleSavePreset(): void {
  if (!presetForm.name.trim()) {
    app.toast('error', '请填写 Agent 预设名称')
    return
  }
  if (!presetForm.systemPrompt.trim()) {
    app.toast('error', '请填写系统提示词内容')
    return
  }
  const saved = copilot.saveAgentPreset({
    id: editingPresetId.value ?? undefined,
    name: presetForm.name,
    description: presetForm.description,
    systemPrompt: presetForm.systemPrompt,
    temperature: presetForm.temperature,
    maxHistoryTurns: presetForm.maxHistoryTurns,
    includeSnapshot: presetForm.includeSnapshot,
    includeMemory: presetForm.includeMemory,
  })
  closePresetEditor()
  app.toast('success', `已保存并启用「${saved.name}」`)
}

function handleSelectPreset(preset: AgentPreset): void {
  copilot.setActivePreset(preset.id)
  app.toast('success', `当前 Agent 已切换为「${preset.name}」`)
}

function handleResetBuiltIn(preset: AgentPreset): void {
  copilot.resetBuiltInPreset(preset.id)
  if (editingPresetId.value === preset.id) {
    const fresh = copilot.config.value.presets.find((p) => p.id === preset.id)
    if (fresh) openEditPreset(fresh)
  }
  app.toast('info', `已恢复「${preset.name}」默认提示词`)
}

function handleDeletePreset(preset: AgentPreset): void {
  copilot.deleteAgentPreset(preset.id)
  if (editingPresetId.value === preset.id) closePresetEditor()
  app.toast('info', `已删除预设「${preset.name}」`)
}

/* -------------------------------- 长期记忆与导入 ---------------------------- */
const MEMORY_CATEGORIES: MemoryCategory[] = ['目标分数', '学习习惯', '薄弱项', '背景偏好', '通用']
const SOURCE_LABELS: Record<MemorySource, string> = {
  manual: '手动',
  gemini: 'Gemini',
  chatgpt: 'ChatGPT',
  claude: 'Claude',
  file: '文件导入',
}

const newMemoryText = ref('')
const newMemoryCategory = ref<MemoryCategory>('目标分数')

const importPanelOpen = ref(false)
const importSource = ref<MemorySource>('gemini')
const importRawText = ref('')
const fileInputRef = ref<HTMLInputElement | null>(null)
const clearConfirm = ref(false)

const memories = computed(() => copilot.config.value.memories)

function handleAddMemory(): void {
  const created = copilot.addMemoryItem(newMemoryText.value, newMemoryCategory.value, 'manual')
  if (!created) {
    app.toast('info', '内容为空或该条记忆已存在')
    return
  }
  newMemoryText.value = ''
  app.toast('success', '已添加到长期记忆')
}

function handleImportBulk(): void {
  const count = copilot.importMemoriesBulk(importRawText.value, importSource.value)
  if (count === 0) {
    app.toast('info', '未识别到新的有效记忆条目（可能为空或已全部存在）')
    return
  }
  importRawText.value = ''
  importPanelOpen.value = false
  app.toast('success', `成功导入 ${count} 条记忆`)
}

function triggerFileImport(): void {
  fileInputRef.value?.click()
}

async function onMemoryFileChange(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement | null
  const file = input?.files?.[0]
  if (!file) return
  try {
    const text = await file.text()
    const count = copilot.importMemoriesBulk(text, 'file')
    if (count > 0) {
      app.toast('success', `从「${file.name}」导入了 ${count} 条记忆`)
      importPanelOpen.value = false
    } else {
      app.toast('info', '文件中未发现新的可导入记忆')
    }
  } catch {
    app.toast('error', '读取记忆文件失败')
  } finally {
    if (input) input.value = ''
  }
}

function handleExportMemories(): void {
  if (memories.value.length === 0) {
    app.toast('info', '当前暂无可导出的记忆')
    return
  }
  const md = copilot.exportMemoriesAsMarkdown()
  const blob = new Blob([md], { type: 'text/markdown;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `mimir-copilot-memory-${new Date().toISOString().slice(0, 10)}.md`
  a.click()
  URL.revokeObjectURL(url)
  app.toast('success', '已导出 Markdown 记忆文件')
}

function handleClearAllMemories(): void {
  if (!clearConfirm.value) {
    clearConfirm.value = true
    return
  }
  copilot.clearAllMemories()
  clearConfirm.value = false
  app.toast('info', '已清空全部记忆')
}
</script>

<template>
  <div class="agent-settings">
    <!-- 顶部子导航（Agent 预设 / 记忆导入 / 偏好） -->
    <div class="as-tabs" role="tablist" aria-label="Copilot Agent 设置">
      <button
        type="button"
        role="tab"
        class="as-tab"
        :class="{ 'is-active': activeTab === 'presets' }"
        :aria-selected="activeTab === 'presets'"
        @click="activeTab = 'presets'"
      >
        <Sparkles :size="13" aria-hidden="true" />
        <span>Agent 预设</span>
      </button>
      <button
        type="button"
        role="tab"
        class="as-tab"
        :class="{ 'is-active': activeTab === 'memory' }"
        :aria-selected="activeTab === 'memory'"
        @click="activeTab = 'memory'"
      >
        <Brain :size="13" aria-hidden="true" />
        <span>记忆与导入</span>
        <span v-if="copilot.enabledMemoryCount.value > 0" class="as-tab__count tabular-nums">
          {{ copilot.enabledMemoryCount.value }}
        </span>
      </button>
      <button
        type="button"
        role="tab"
        class="as-tab"
        :class="{ 'is-active': activeTab === 'prefs' }"
        :aria-selected="activeTab === 'prefs'"
        @click="activeTab = 'prefs'"
      >
        <Code2 :size="13" aria-hidden="true" />
        <span>高级偏好</span>
      </button>
    </div>

    <!-- ======================= 1. Agent 预设与自定义提示词 ======================= -->
    <section v-if="activeTab === 'presets'" class="as-section">
      <div class="as-head">
        <div>
          <h3 class="as-title">Agent 角色与系统提示词</h3>
          <p class="as-sub">切换预设或编写自定义提示词，每次向 Copilot 提问时自动生效。</p>
        </div>
        <button
          v-if="!presetEditorOpen"
          type="button"
          class="btn btn-primary btn-sm"
          @click="openNewPreset"
        >
          <Plus :size="14" aria-hidden="true" />
          新建预设
        </button>
      </div>

      <ul class="as-preset-list">
        <li
          v-for="preset in copilot.config.value.presets"
          :key="preset.id"
          class="as-preset-row"
          :class="{ 'is-active': copilot.activePreset.value.id === preset.id }"
        >
          <div class="as-preset-info" @click="handleSelectPreset(preset)">
            <div class="as-preset-top">
              <strong class="as-preset-name">{{ preset.name }}</strong>
              <span v-if="copilot.activePreset.value.id === preset.id" class="as-badge">
                <Check :size="11" aria-hidden="true" />
                当前使用
              </span>
              <span class="as-meta-pill tabular-nums">T={{ preset.temperature }}</span>
              <span class="as-meta-pill tabular-nums">{{ preset.maxHistoryTurns }} 轮记忆</span>
            </div>
            <p class="as-preset-desc">
              {{ preset.description || preset.systemPrompt.slice(0, 72) }}
            </p>
          </div>
          <div class="as-preset-actions">
            <button
              v-if="copilot.activePreset.value.id !== preset.id"
              type="button"
              class="as-btn"
              @click="handleSelectPreset(preset)"
            >
              启用
            </button>
            <button type="button" class="as-btn" @click="openEditPreset(preset)">编辑</button>
            <button
              v-if="preset.builtIn"
              type="button"
              class="as-icon-btn"
              title="恢复默认提示词"
              @click="handleResetBuiltIn(preset)"
            >
              <RotateCcw :size="13" aria-hidden="true" />
            </button>
            <button
              v-else
              type="button"
              class="as-btn as-btn--danger"
              @click="handleDeletePreset(preset)"
            >
              删除
            </button>
          </div>
        </li>
      </ul>

      <!-- 预设编辑器 -->
      <div v-if="presetEditorOpen" class="as-editor">
        <div class="as-editor__head">
          <strong>{{ editingPresetId ? '编辑 Agent 预设' : '新建自定义 Agent 预设' }}</strong>
        </div>

        <div class="as-grid-2">
          <div class="as-field">
            <label for="as-preset-name" class="as-label">预设名称</label>
            <input
              id="as-preset-name"
              v-model="presetForm.name"
              type="text"
              class="field-input"
              placeholder="例如：听力精听复盘教练"
            />
          </div>
          <div class="as-field">
            <label for="as-preset-desc" class="as-label">一句话说明</label>
            <input
              id="as-preset-desc"
              v-model="presetForm.description"
              type="text"
              class="field-input"
              placeholder="说明该角色的定位或输出风格"
            />
          </div>
        </div>

        <div class="as-field">
          <label for="as-preset-prompt" class="as-label">系统提示词（System Prompt）</label>
          <textarea
            id="as-preset-prompt"
            v-model="presetForm.systemPrompt"
            rows="6"
            class="field-input as-textarea"
            placeholder="定义 Copilot 的身份、回答风格、语言与输出结构…"
          ></textarea>
        </div>

        <div class="as-grid-2">
          <div class="as-field">
            <label for="as-temp" class="as-label">
              创造性（Temperature：{{ presetForm.temperature.toFixed(2) }}）
            </label>
            <input
              id="as-temp"
              v-model.number="presetForm.temperature"
              type="range"
              min="0"
              max="1.2"
              step="0.05"
              class="as-range"
            />
          </div>
          <div class="as-field">
            <label for="as-turns" class="as-label">
              多轮上下文携带（最近 {{ presetForm.maxHistoryTurns }} 轮）
            </label>
            <input
              id="as-turns"
              v-model.number="presetForm.maxHistoryTurns"
              type="range"
              min="0"
              max="12"
              step="1"
              class="as-range"
            />
          </div>
        </div>

        <div class="as-checks">
          <label class="as-check">
            <input v-model="presetForm.includeSnapshot" type="checkbox" />
            <span>自动注入本地学情快照</span>
          </label>
          <label class="as-check">
            <input v-model="presetForm.includeMemory" type="checkbox" />
            <span>自动注入已启用的长期记忆</span>
          </label>
        </div>

        <div class="as-editor__foot">
          <button type="button" class="btn btn-secondary btn-sm" @click="closePresetEditor">
            取消
          </button>
          <button type="button" class="btn btn-ink btn-sm" @click="handleSavePreset">
            保存并启用
          </button>
        </div>
      </div>
    </section>

    <!-- ======================= 2. 长期记忆与导入记忆 ======================= -->
    <section v-else-if="activeTab === 'memory'" class="as-section">
      <div class="as-head">
        <div>
          <h3 class="as-title">长期记忆与导入</h3>
          <p class="as-sub">
            将目标分数、备考习惯或从 Gemini / ChatGPT / Claude 导出的记忆注入 Copilot 上下文。
          </p>
        </div>
        <div class="as-head__btns">
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            @click="importPanelOpen = !importPanelOpen"
          >
            <Upload :size="13" aria-hidden="true" />
            导入记忆
          </button>
          <button
            v-if="memories.length > 0"
            type="button"
            class="btn btn-secondary btn-sm"
            @click="handleExportMemories"
          >
            <Download :size="13" aria-hidden="true" />
            导出
          </button>
        </div>
      </div>

      <!-- 导入记忆面板（仿 Gemini Import memory） -->
      <div v-if="importPanelOpen" class="as-import-box">
        <div class="as-import-top">
          <div class="as-source-pills" role="group" aria-label="记忆来源">
            <button
              v-for="src in ['gemini', 'chatgpt', 'claude', 'file'] as MemorySource[]"
              :key="src"
              type="button"
              class="as-pill"
              :class="{ 'is-active': importSource === src }"
              @click="importSource = src"
            >
              {{ SOURCE_LABELS[src] }}
            </button>
          </div>
          <button type="button" class="as-btn" @click="triggerFileImport">
            选择 .md / .txt / .json 文件
          </button>
          <input
            ref="fileInputRef"
            type="file"
            accept=".md,.txt,.json"
            class="sr-only"
            @change="onMemoryFileChange"
          />
        </div>

        <textarea
          v-model="importRawText"
          rows="5"
          class="field-input as-textarea"
          placeholder="粘贴来自 Gemini / ChatGPT / Claude 的记忆列表、Markdown 要点或 JSON（每行一条将自动拆分并去重）&#10;例如：&#10;- 我计划今年 9 月考雅思 A 类，目标总分 7.5（写作至少 6.5）&#10;- 我偏好直接指出中式英语并给出 2 个地道替换，不需要过多客套"
        ></textarea>

        <div class="as-editor__foot">
          <button type="button" class="btn btn-secondary btn-sm" @click="importPanelOpen = false">
            收起
          </button>
          <button type="button" class="btn btn-ink btn-sm" @click="handleImportBulk">
            解析并导入
          </button>
        </div>
      </div>

      <!-- 快速新增单条记忆 -->
      <form class="as-quick-add" @submit.prevent="handleAddMemory">
        <select v-model="newMemoryCategory" class="field-input as-cat-select" aria-label="记忆分类">
          <option v-for="cat in MEMORY_CATEGORIES" :key="cat" :value="cat">{{ cat }}</option>
        </select>
        <input
          v-model="newMemoryText"
          type="text"
          class="field-input as-quick-input"
          placeholder="添加一条长期记忆，例如：目标总分 7.5，阅读常在 T/F/NG 丢分…"
        />
        <button type="submit" class="btn btn-primary btn-sm" :disabled="!newMemoryText.trim()">
          添加
        </button>
      </form>

      <!-- 记忆列表 -->
      <div v-if="memories.length === 0" class="as-empty">
        还没有长期记忆。点击上方「导入记忆」可一键迁移 Gemini / ChatGPT
        记忆，或直接添加你的目标分数与备考偏好。
      </div>

      <template v-else>
        <ul class="as-mem-list">
          <li
            v-for="item in memories"
            :key="item.id"
            class="as-mem-row"
            :class="{ 'is-disabled': !item.enabled }"
          >
            <div class="as-mem-body">
              <div class="as-mem-meta">
                <span class="as-mem-cat">{{ item.category }}</span>
                <span class="as-mem-src">{{ SOURCE_LABELS[item.source] }}</span>
              </div>
              <p class="as-mem-text">{{ item.content }}</p>
            </div>
            <div class="as-mem-actions">
              <ToggleSwitch
                :model-value="item.enabled"
                :label="item.enabled ? '停用该记忆' : '启用该记忆'"
                @update:model-value="copilot.toggleMemoryItem(item.id)"
              />
              <button
                type="button"
                class="as-icon-btn as-icon-btn--danger"
                title="删除记忆"
                @click="copilot.removeMemoryItem(item.id)"
              >
                <Trash2 :size="13" aria-hidden="true" />
              </button>
            </div>
          </li>
        </ul>

        <div class="as-mem-foot">
          <span class="as-mem-count tabular-nums">
            已启用 {{ copilot.enabledMemoryCount.value }} / {{ memories.length }} 条记忆
          </span>
          <button type="button" class="as-btn as-btn--danger" @click="handleClearAllMemories">
            {{ clearConfirm ? '再次点击确认清空' : '清空全部记忆' }}
          </button>
        </div>
      </template>
    </section>

    <!-- ======================= 3. 高级偏好（Developer Mode 等） ======================= -->
    <section v-else class="as-section">
      <div class="as-pref-list">
        <div class="as-pref-row">
          <div>
            <strong class="as-pref-name">开发者模式（Developer Mode）</strong>
            <p class="as-pref-desc">
              在每条 Copilot 回复旁显示模型名称、单次耗时、生成速率（tok/s）与真实 Token 消耗明细。
            </p>
          </div>
          <ToggleSwitch
            :model-value="copilot.config.value.developerMode"
            label="切换开发者模式"
            @update:model-value="copilot.setDeveloperMode"
          />
        </div>

        <div class="as-pref-row">
          <div>
            <strong class="as-pref-name">当前激活的 Agent 预设</strong>
            <p class="as-pref-desc">
              {{ copilot.activePreset.value.name }} · 携带最近
              {{ copilot.activePreset.value.maxHistoryTurns }} 轮对话 ·
              {{ copilot.activePreset.value.includeSnapshot ? '已注入学情快照' : '未注入学情快照' }}
              ·
              {{
                copilot.activePreset.value.includeMemory
                  ? `已注入 ${copilot.enabledMemoryCount.value} 条记忆`
                  : '未注入记忆'
              }}
            </p>
          </div>
          <button type="button" class="as-btn" @click="activeTab = 'presets'">去调整</button>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.agent-settings {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.as-tabs {
  display: inline-flex;
  align-self: flex-start;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-subtle);
}

.as-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 11px;
  border: 1px solid transparent;
  border-radius: 7px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.as-tab:hover {
  color: var(--text-primary);
}

.as-tab.is-active {
  border-color: var(--border-subtle);
  background: var(--bg-surface);
  color: var(--text-primary);
}

.as-tab__count {
  padding: 0 5px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 700;
}

.as-section {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.as-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.as-head__btns {
  display: flex;
  align-items: center;
  gap: 6px;
}

.as-title {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 600;
}

.as-sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.5;
}

/* 预设列表 */
.as-preset-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.as-preset-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 11px 13px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  transition: border-color 0.14s ease;
}

.as-preset-row.is-active {
  border-color: var(--accent-border);
  background: var(--bg-sidebar);
}

.as-preset-info {
  flex: 1 1 220px;
  min-width: 0;
  cursor: pointer;
}

.as-preset-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.as-preset-name {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
}

.as-badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.as-meta-pill {
  padding: 1px 6px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-canvas);
  color: var(--text-muted);
  font-size: 10.5px;
}

.as-preset-desc {
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.45;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.as-preset-actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
}

.as-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.as-btn:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.as-btn--danger {
  border-color: transparent;
  background: transparent;
  color: var(--sem-err);
}

.as-btn--danger:hover {
  border-color: rgba(244, 63, 94, 0.25);
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

.as-icon-btn {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.as-icon-btn:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.as-icon-btn--danger:hover {
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

/* 编辑器与导入框 */
.as-editor,
.as-import-box {
  display: flex;
  flex-direction: column;
  gap: 11px;
  padding: 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
}

.as-editor__head {
  color: var(--text-primary);
  font-size: 13px;
}

.as-grid-2 {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

@media (max-width: 540px) {
  .as-grid-2 {
    grid-template-columns: minmax(0, 1fr);
  }
}

.as-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.as-label {
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.as-textarea {
  resize: vertical;
  min-height: 110px;
  font-size: 12.5px;
  line-height: 1.6;
}

.as-range {
  width: 100%;
  accent-color: var(--accent);
}

.as-checks {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
}

.as-check {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 12px;
  cursor: pointer;
}

.as-editor__foot {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

/* 导入记忆 */
.as-import-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.as-source-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.as-pill {
  height: 26px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.as-pill.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.as-quick-add {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.as-cat-select {
  flex: 0 0 110px;
  width: 110px;
  padding: 8px 10px;
  font-size: 12.5px;
}

.as-quick-input {
  flex: 1 1 200px;
  padding: 8px 12px;
  font-size: 12.5px;
}

.as-empty {
  padding: 20px 14px;
  border: 1px dashed var(--border-subtle);
  border-radius: 12px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
  text-align: center;
}

.as-mem-list {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.as-mem-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.as-mem-row.is-disabled {
  opacity: 0.55;
}

.as-mem-body {
  flex: 1 1 auto;
  min-width: 0;
}

.as-mem-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 3px;
}

.as-mem-cat {
  padding: 0 6px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 600;
}

.as-mem-src {
  color: var(--text-faint);
  font-size: 10.5px;
}

.as-mem-text {
  color: var(--text-primary);
  font-size: 12.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.as-mem-actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: 8px;
}

.as-mem-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding-top: 6px;
  border-top: 1px solid var(--border-subtle);
}

.as-mem-count {
  color: var(--text-muted);
  font-size: 11.5px;
}

/* 偏好列表 */
.as-pref-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.as-pref-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.as-pref-name {
  display: block;
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
}

.as-pref-desc {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}
</style>
