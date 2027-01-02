<script setup lang="ts">
/**
 * 设置 · 外观（仿 Obsidian 外观页）：
 * - 基础配色模式（浅色 / 深色 / 跟随系统）+ 5 套预设主题 + 自定义强调色；
 * - 界面字体 & 阅读/写作正文字体（支持本机任意字体名）+ 字号与行距滑块；
 * - 自定义 CSS 代码片段（CSS Snippets）与一键还原默认。
 */
import { ref } from 'vue'
import { Code2, Monitor, Moon, Plus, RotateCcw, Sun, Trash2 } from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { useAppearance, type FontPresetId, type ThemePresetId } from '@/composables/useAppearance'
import { useTheme, type ThemeMode } from '@/composables/useTheme'
import { useAppStore } from '@/stores/app'

const app = useAppStore()
const { themeMode, setThemeMode } = useTheme()
const {
  appearance,
  presets,
  updateAppearance,
  addCssSnippet,
  updateCssSnippet,
  removeCssSnippet,
  resetAppearance,
} = useAppearance()

const THEME_MODES: { id: ThemeMode; label: string; icon: typeof Sun }[] = [
  { id: 'light', label: '浅色', icon: Sun },
  { id: 'dark', label: '深色', icon: Moon },
  { id: 'system', label: '跟随系统', icon: Monitor },
]

const FONT_OPTIONS: { id: FontPresetId; label: string }[] = [
  { id: 'default', label: '默认无衬线' },
  { id: 'serif', label: '学术衬线 (Serif)' },
  { id: 'mono', label: '等宽字体 (Mono)' },
  { id: 'custom', label: '自定义本机字体' },
]

const newSnippetName = ref('')
const newSnippetCss = ref('')
const showNewSnippet = ref(false)

function selectPreset(id: ThemePresetId): void {
  updateAppearance({ preset: id, customAccent: '' })
}

function onAccentPick(event: Event): void {
  const value = (event.target as HTMLInputElement).value
  updateAppearance({ customAccent: value })
}

function handleCreateSnippet(): void {
  if (!newSnippetCss.value.trim()) {
    app.toast('error', '请先输入 CSS 代码内容')
    return
  }
  addCssSnippet(newSnippetName.value, newSnippetCss.value)
  newSnippetName.value = ''
  newSnippetCss.value = ''
  showNewSnippet.value = false
  app.toast('success', '已添加并启用自定义 CSS 片段')
}

function handleReset(): void {
  resetAppearance()
  setThemeMode('light')
  app.toast('success', '已恢复默认外观、字体与配色')
}
</script>

<template>
  <div class="appear">
    <!-- 1. 配色模式与预设主题 -->
    <section class="ap-section">
      <div class="ap-section__head">
        <h3>配色与主题</h3>
        <button type="button" class="ap-link-btn" @click="handleReset">
          <RotateCcw :size="12" />
          恢复默认
        </button>
      </div>

      <div class="ap-row">
        <div class="ap-row__info">
          <strong>基础配色方案</strong>
          <span>选择浅色、深色或跟随 Windows 系统自动切换</span>
        </div>
        <div class="ap-segment" role="radiogroup" aria-label="基础配色方案">
          <button
            v-for="m in THEME_MODES"
            :key="m.id"
            type="button"
            role="radio"
            class="ap-seg-btn"
            :class="{ 'is-active': themeMode === m.id }"
            :aria-checked="themeMode === m.id"
            @click="setThemeMode(m.id)"
          >
            <component :is="m.icon" :size="13" />
            {{ m.label }}
          </button>
        </div>
      </div>

      <div class="ap-block">
        <div class="ap-row__info">
          <strong>主题预设</strong>
          <span>一键切换书房氛围，可再叠加下方自定义强调色</span>
        </div>
        <div class="preset-grid">
          <button
            v-for="p in presets"
            :key="p.id"
            type="button"
            class="preset-card"
            :class="{ 'is-active': appearance.preset === p.id && !appearance.customAccent }"
            @click="selectPreset(p.id)"
          >
            <span class="preset-swatch" :style="{ background: p.swatchBg }">
              <i :style="{ background: p.accent }" />
            </span>
            <span class="preset-meta">
              <b>{{ p.name }}</b>
              <small>{{ p.desc }}</small>
            </span>
          </button>
        </div>
      </div>

      <div class="ap-row">
        <div class="ap-row__info">
          <strong>自定义强调色（Accent Color）</strong>
          <span>自由挑选按钮、高亮与导航激活色，实时全局生效</span>
        </div>
        <div class="accent-controls">
          <input
            type="color"
            class="color-picker"
            :value="
              appearance.customAccent ||
              presets.find((p) => p.id === appearance.preset)?.accent ||
              '#2563eb'
            "
            aria-label="选择强调色"
            @input="onAccentPick"
          />
          <input
            type="text"
            class="ap-input ap-input--hex tabular-nums"
            :value="appearance.customAccent"
            placeholder="#2563eb"
            maxlength="7"
            @change="onAccentPick"
          />
          <button
            v-if="appearance.customAccent"
            type="button"
            class="ap-link-btn"
            @click="updateAppearance({ customAccent: '' })"
          >
            清除
          </button>
        </div>
      </div>
    </section>

    <!-- 2. 字体与排版 -->
    <section class="ap-section">
      <h3>字体与排版</h3>

      <div class="ap-row">
        <div class="ap-row__info">
          <strong>界面字体（Interface Font）</strong>
          <span>控制侧边栏、按钮、卡片与系统文案的字体</span>
        </div>
        <div class="font-controls">
          <select
            class="ap-select"
            :value="appearance.uiFont"
            aria-label="选择界面字体"
            @change="
              updateAppearance({
                uiFont: ($event.target as HTMLSelectElement).value as FontPresetId,
              })
            "
          >
            <option v-for="f in FONT_OPTIONS" :key="f.id" :value="f.id">{{ f.label }}</option>
          </select>
          <input
            v-if="appearance.uiFont === 'custom'"
            type="text"
            class="ap-input"
            :value="appearance.customUiFont"
            placeholder="输入本机字体名，如 LXGW WenKai"
            @input="updateAppearance({ customUiFont: ($event.target as HTMLInputElement).value })"
          />
        </div>
      </div>

      <div class="ap-row">
        <div class="ap-row__info">
          <strong>阅读与写作正文字体（Text Font）</strong>
          <span>独立设定阅读文章、真题题干与写作编辑区字体</span>
        </div>
        <div class="font-controls">
          <select
            class="ap-select"
            :value="appearance.readingFont"
            aria-label="选择阅读正文字体"
            @change="
              updateAppearance({
                readingFont: ($event.target as HTMLSelectElement).value as FontPresetId,
              })
            "
          >
            <option v-for="f in FONT_OPTIONS" :key="f.id" :value="f.id">{{ f.label }}</option>
          </select>
          <input
            v-if="appearance.readingFont === 'custom'"
            type="text"
            class="ap-input"
            :value="appearance.customReadingFont"
            placeholder="输入本机字体名，如 Georgia / 霞鹜文楷"
            @input="
              updateAppearance({ customReadingFont: ($event.target as HTMLInputElement).value })
            "
          />
        </div>
      </div>

      <div class="ap-row">
        <div class="ap-row__info">
          <strong>全局基础字号</strong>
          <span>实时缩放界面与正文文字大小（当前 {{ appearance.fontSizePx }}px）</span>
        </div>
        <div class="slider-wrap">
          <input
            type="range"
            min="12"
            max="18"
            step="1"
            :value="appearance.fontSizePx"
            @input="
              updateAppearance({ fontSizePx: Number(($event.target as HTMLInputElement).value) })
            "
          />
          <span class="tabular-nums">{{ appearance.fontSizePx }}px</span>
        </div>
      </div>

      <div class="ap-row">
        <div class="ap-row__info">
          <strong>正文行距（Line Height）</strong>
          <span>调整阅读与长文本的行间距（当前 {{ appearance.lineHeight.toFixed(2) }}）</span>
        </div>
        <div class="slider-wrap">
          <input
            type="range"
            min="1.4"
            max="1.95"
            step="0.05"
            :value="appearance.lineHeight"
            @input="
              updateAppearance({ lineHeight: Number(($event.target as HTMLInputElement).value) })
            "
          />
          <span class="tabular-nums">{{ appearance.lineHeight.toFixed(2) }}</span>
        </div>
      </div>

      <div class="font-preview">
        <small>实时字体预览</small>
        <p class="font-editorial">
          The quick brown fox jumps over the lazy dog. 剑桥雅思真题阅读与精听排版预览（123456）。
        </p>
      </div>
    </section>

    <!-- 3. 自定义 CSS 代码片段（Obsidian CSS Snippets） -->
    <section class="ap-section">
      <div class="ap-section__head">
        <h3>CSS 代码片段（Snippets）</h3>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          @click="showNewSnippet = !showNewSnippet"
        >
          <Plus :size="13" />
          新建片段
        </button>
      </div>

      <p class="ap-desc">
        仿 Obsidian 的自定义 CSS 片段：你可以独立开关多段
        CSS，自由定制任意卡片圆角、高亮色或背景，无需改源码。
      </p>

      <div v-if="showNewSnippet" class="snippet-editor">
        <input
          v-model="newSnippetName"
          type="text"
          class="ap-input"
          placeholder="片段名称，例如：加大阅读正文字号"
        />
        <textarea
          v-model="newSnippetCss"
          rows="4"
          class="ap-textarea"
          placeholder="/* 示例 */&#10;.para-text { font-size: 16px; line-height: 1.95; }"
          spellcheck="false"
        />
        <div class="snippet-editor__foot">
          <button type="button" class="ap-link-btn" @click="showNewSnippet = false">取消</button>
          <button type="button" class="btn btn-primary btn-sm" @click="handleCreateSnippet">
            保存并启用
          </button>
        </div>
      </div>

      <div v-if="appearance.snippets.length === 0" class="snippet-empty">
        <Code2 :size="16" />
        <span>还没有自定义 CSS 片段，点击右上角「新建片段」开始 DIY。</span>
      </div>

      <div v-else class="snippet-list">
        <div v-for="snip in appearance.snippets" :key="snip.id" class="snippet-item">
          <div class="snippet-item__head">
            <strong>{{ snip.name }}</strong>
            <div class="snippet-item__actions">
              <ToggleSwitch
                :model-value="snip.enabled"
                :label="`启用 ${snip.name}`"
                @update:model-value="updateCssSnippet(snip.id, { enabled: $event })"
              />
              <button
                type="button"
                class="snip-del"
                aria-label="删除片段"
                @click="removeCssSnippet(snip.id)"
              >
                <Trash2 :size="13" />
              </button>
            </div>
          </div>
          <pre class="snippet-code">{{ snip.css }}</pre>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.appear {
  display: flex;
  flex-direction: column;
  gap: 22px;
}

.ap-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.ap-section h3 {
  margin: 0;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 700;
  letter-spacing: 0.04em;
}

.ap-section__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.ap-desc {
  margin: 0;
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.55;
}

.ap-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 16px;
  padding: 12px 0;
  border-top: 1px solid var(--border-subtle);
}

.ap-block {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 0;
  border-top: 1px solid var(--border-subtle);
}

.ap-row__info {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1 1 200px;
}

.ap-row__info strong {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}

.ap-row__info span {
  font-size: 12px;
  color: var(--text-muted);
}

.ap-segment {
  display: inline-flex;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.ap-seg-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 26px;
  padding: 0 10px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
}

.ap-seg-btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.preset-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
  gap: 8px;
}

.preset-card {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 9px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
  text-align: left;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.preset-card.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.preset-swatch {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  border: 1px solid var(--border-subtle);
  flex: none;
}

.preset-swatch i {
  display: block;
  width: 14px;
  height: 14px;
  border-radius: 999px;
}

.preset-meta {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.preset-meta b {
  font-size: 12.5px;
  color: var(--text-primary);
}

.preset-meta small {
  font-size: 10.5px;
  color: var(--text-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.accent-controls,
.font-controls,
.slider-wrap {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.color-picker {
  width: 34px;
  height: 30px;
  padding: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  cursor: pointer;
}

.ap-select,
.ap-input {
  height: 32px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12.5px;
}

.ap-input--hex {
  width: 86px;
}

.slider-wrap input[type='range'] {
  width: 120px;
  accent-color: var(--accent);
}

.slider-wrap span {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
  min-width: 38px;
}

.font-preview {
  padding: 12px 14px;
  border: 1px dashed var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.font-preview small {
  display: block;
  margin-bottom: 4px;
  color: var(--text-muted);
  font-size: 11px;
}

.font-preview p {
  margin: 0;
  color: var(--text-primary);
}

.ap-link-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
  color: var(--text-muted);
}

.ap-link-btn:hover {
  color: var(--accent);
}

.snippet-editor {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.ap-textarea {
  width: 100%;
  padding: 9px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-family: Consolas, monospace;
  font-size: 12px;
  line-height: 1.5;
}

.snippet-editor__foot {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
}

.snippet-empty {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 14px;
  border: 1px dashed var(--border-subtle);
  border-radius: 12px;
  color: var(--text-muted);
  font-size: 12px;
}

.snippet-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.snippet-item {
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.snippet-item__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12.5px;
}

.snippet-item__actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.snip-del {
  color: var(--text-muted);
  padding: 4px;
}

.snip-del:hover {
  color: #e11d48;
}

.snippet-code {
  margin: 8px 0 0;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--bg-subtle);
  font-size: 11px;
  line-height: 1.5;
  overflow-x: auto;
  color: var(--text-secondary);
}
</style>
