/**
 * Obsidian 风格外观 DIY 引擎：
 * - 预设配色主题（经典蓝 / 剑桥墨绿 / 羊皮纸书房 / 午夜紫罗兰 / 酒红学术）+ 自定义强调色；
 * - 界面字体、阅读正文字体（支持预设或自由输入本机已安装字体）、基础字号与行距；
 * - 自定义 CSS 代码片段（CSS Snippets）：可多段独立启停、实时注入并持久化。
 */
import { ref } from 'vue'
import { readStorage, writeStorage } from '@/utils/storage'

export type ThemePresetId = 'default' | 'cambridge' | 'parchment' | 'violet' | 'rose'
export type FontPresetId = 'default' | 'serif' | 'mono' | 'custom'

export interface CssSnippet {
  id: string
  name: string
  enabled: boolean
  css: string
}

export interface AppearanceConfig {
  preset: ThemePresetId
  customAccent: string
  uiFont: FontPresetId
  customUiFont: string
  readingFont: FontPresetId
  customReadingFont: string
  fontSizePx: number
  lineHeight: number
  snippets: CssSnippet[]
}

export interface ThemePresetMeta {
  id: ThemePresetId
  name: string
  desc: string
  accent: string
  swatchBg: string
  lightVars: Record<string, string>
  darkVars: Record<string, string>
}

export const THEME_PRESETS: ThemePresetMeta[] = [
  {
    id: 'default',
    name: 'Mimir 经典蓝',
    desc: 'Google M3 极简蓝白，默认推荐',
    accent: '#1a73e8',
    swatchBg: '#f0f4f9',
    lightVars: {},
    darkVars: {},
  },
  {
    id: 'cambridge',
    name: '剑桥墨绿',
    desc: '沉静学术绿，长时间刷题耐看',
    accent: '#0f766e',
    swatchBg: '#f4fbf9',
    lightVars: {
      '--bg-canvas': '#fbfdfc',
      '--bg-sidebar': '#f2f7f5',
      '--hero-bg': '#0c2c28',
    },
    darkVars: {
      '--hero-bg': '#0b2220',
    },
  },
  {
    id: 'parchment',
    name: '羊皮纸书房',
    desc: '暖纸护眼底色，仿纸质真题观感',
    accent: '#b45309',
    swatchBg: '#faf6ee',
    lightVars: {
      '--bg-canvas': '#faf6ee',
      '--bg-sidebar': '#f2ebdd',
      '--bg-surface': '#fffdf8',
      '--bg-subtle': '#ede5d5',
      '--hero-bg': '#261e17',
    },
    darkVars: {
      '--bg-canvas': '#14110e',
      '--bg-sidebar': '#1a1612',
      '--bg-surface': '#201b16',
      '--hero-bg': '#2a2118',
    },
  },
  {
    id: 'violet',
    name: '午夜紫罗兰',
    desc: 'Obsidian 经典深紫强调色',
    accent: '#7c3aed',
    swatchBg: '#faf8ff',
    lightVars: {
      '--bg-sidebar': '#f7f5fc',
      '--hero-bg': '#1b1433',
    },
    darkVars: {
      '--bg-canvas': '#0c0a14',
      '--bg-sidebar': '#120f1e',
      '--bg-surface': '#181426',
      '--hero-bg': '#221a3a',
    },
  },
  {
    id: 'rose',
    name: '酒红书院',
    desc: '复古学院绯红点缀',
    accent: '#be123c',
    swatchBg: '#fff8f9',
    lightVars: {
      '--bg-sidebar': '#fbf5f6',
      '--hero-bg': '#2c111b',
    },
    darkVars: {
      '--hero-bg': '#2a1019',
    },
  },
]

const STORAGE_KEY = 'mimir:appearance:v1'
const STYLE_EL_ID = 'mimir-appearance-overrides'
const SNIPPET_EL_ID = 'mimir-user-css-snippets'

const DEFAULT_SANS =
  "'Inter', 'Google Sans', -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Microsoft YaHei UI', 'PingFang SC', 'Noto Sans SC', sans-serif"
const SERIF_STACK =
  "Georgia, 'Noto Serif SC', 'Source Han Serif SC', 'Songti SC', 'Times New Roman', serif"
const MONO_STACK =
  "'JetBrains Mono', 'Cascadia Code', Consolas, 'SFMono-Regular', 'PingFang SC', monospace"

export function defaultAppearance(): AppearanceConfig {
  return {
    preset: 'default',
    customAccent: '',
    uiFont: 'default',
    customUiFont: '',
    readingFont: 'default',
    customReadingFont: '',
    fontSizePx: 14,
    lineHeight: 1.6,
    snippets: [],
  }
}

function loadStoredAppearance(): AppearanceConfig {
  const raw = readStorage(STORAGE_KEY)
  if (!raw) return defaultAppearance()
  try {
    const parsed = JSON.parse(raw) as Partial<AppearanceConfig>
    return {
      ...defaultAppearance(),
      ...parsed,
      fontSizePx: Math.min(18, Math.max(12, Number(parsed.fontSizePx) || 14)),
      lineHeight: Math.min(2.0, Math.max(1.35, Number(parsed.lineHeight) || 1.6)),
      snippets: Array.isArray(parsed.snippets) ? parsed.snippets : [],
    }
  } catch {
    return defaultAppearance()
  }
}

const appearance = ref<AppearanceConfig>(loadStoredAppearance())

function resolveFontStack(preset: FontPresetId, customName: string, fallback: string): string {
  if (preset === 'serif') return SERIF_STACK
  if (preset === 'mono') return MONO_STACK
  if (preset === 'custom') {
    const clean = customName.trim().replace(/[;{}]/g, '')
    return clean ? `'${clean}', ${fallback}` : fallback
  }
  return fallback
}

function ensureStyleElement(id: string): HTMLStyleElement | null {
  if (typeof document === 'undefined') return null
  let el = document.getElementById(id) as HTMLStyleElement | null
  if (!el) {
    el = document.createElement('style')
    el.id = id
    document.head.appendChild(el)
  }
  return el
}

function formatVarBlock(vars: Record<string, string>): string {
  return Object.entries(vars)
    .map(([k, v]) => `  ${k}: ${v};`)
    .join('\n')
}

export function applyAppearanceToDocument(): void {
  const styleEl = ensureStyleElement(STYLE_EL_ID)
  const snippetEl = ensureStyleElement(SNIPPET_EL_ID)
  if (!styleEl || !snippetEl) return

  const cfg = appearance.value
  const preset = THEME_PRESETS.find((p) => p.id === cfg.preset) ?? THEME_PRESETS[0]!
  const hasCustomAccent = /^#[0-9a-fA-F]{6}$/.test(cfg.customAccent.trim())
  const accent = hasCustomAccent ? cfg.customAccent.trim() : preset.accent
  const useDefaultM3Accent = preset.id === 'default' && !hasCustomAccent

  const uiFontStack = resolveFontStack(cfg.uiFont, cfg.customUiFont, DEFAULT_SANS)
  const readingFontStack =
    cfg.readingFont === 'default'
      ? uiFontStack
      : resolveFontStack(cfg.readingFont, cfg.customReadingFont, uiFontStack)

  const baseFontVars: Record<string, string> = {
    '--font-sans': uiFontStack,
    '--font-editorial': readingFontStack,
  }

  const accentVars: Record<string, string> = useDefaultM3Accent
    ? baseFontVars
    : {
        ...baseFontVars,
        '--accent': accent,
        '--accent-solid': accent,
        '--accent-solid-fg': '#ffffff',
        '--accent-hover': `color-mix(in srgb, ${accent} 86%, #000000)`,
        '--accent-soft': `color-mix(in srgb, ${accent} 11%, transparent)`,
        '--accent-border': `color-mix(in srgb, ${accent} 28%, transparent)`,
        '--ring-focus': `color-mix(in srgb, ${accent} 26%, transparent)`,
      }

  const lightVars = { ...accentVars, ...preset.lightVars }
  const darkVars = {
    ...accentVars,
    ...(useDefaultM3Accent
      ? {}
      : {
          '--accent-soft': `color-mix(in srgb, ${accent} 18%, transparent)`,
          '--accent-border': `color-mix(in srgb, ${accent} 36%, transparent)`,
        }),
    ...preset.darkVars,
  }

  styleEl.textContent = `
:root {
${formatVarBlock(lightVars)}
}
html.dark {
${formatVarBlock(darkVars)}
}
body {
  font-size: ${cfg.fontSizePx}px;
  line-height: ${cfg.lineHeight};
}
.para-text,
.essay-card__prompt,
.prompt-body,
.writing-textarea,
.dictation-input {
  font-family: var(--font-editorial);
}
`.trim()

  const enabledCss = cfg.snippets
    .filter((s) => s.enabled && s.css.trim().length > 0)
    .map((s) => `/* Snippet: ${s.name} */\n${s.css}`)
    .join('\n\n')
  snippetEl.textContent = enabledCss
}

function saveAndApply(): void {
  writeStorage(STORAGE_KEY, JSON.stringify(appearance.value))
  applyAppearanceToDocument()
}

export function initAppearance(): void {
  applyAppearanceToDocument()
}

export function updateAppearance(patch: Partial<AppearanceConfig>): void {
  appearance.value = { ...appearance.value, ...patch }
  saveAndApply()
}

export function addCssSnippet(name: string, css: string): void {
  const trimmedName = name.trim() || `自定义片段 ${appearance.value.snippets.length + 1}`
  appearance.value = {
    ...appearance.value,
    snippets: [
      ...appearance.value.snippets,
      {
        id: `snip_${Date.now().toString(36)}`,
        name: trimmedName,
        enabled: true,
        css,
      },
    ],
  }
  saveAndApply()
}

export function updateCssSnippet(id: string, patch: Partial<CssSnippet>): void {
  appearance.value = {
    ...appearance.value,
    snippets: appearance.value.snippets.map((s) => (s.id === id ? { ...s, ...patch } : s)),
  }
  saveAndApply()
}

export function removeCssSnippet(id: string): void {
  appearance.value = {
    ...appearance.value,
    snippets: appearance.value.snippets.filter((s) => s.id !== id),
  }
  saveAndApply()
}

export function resetAppearance(): void {
  appearance.value = defaultAppearance()
  saveAndApply()
}

export function useAppearance() {
  return {
    appearance,
    presets: THEME_PRESETS,
    updateAppearance,
    addCssSnippet,
    updateCssSnippet,
    removeCssSnippet,
    resetAppearance,
  }
}
