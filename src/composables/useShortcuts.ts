/**
 * 纯 Windows 自定义快捷键系统（严格忽略 event.metaKey，防误触 Win 键）。
 * 持久化于 localStorage（mimir:shortcuts），支持录制、冲突检测与恢复默认。
 */
import { computed, ref } from 'vue'
import { readStorage, writeStorage } from '@/utils/storage'

export type ShortcutActionId =
  | 'toggle_copilot'
  | 'toggle_voice_input'
  | 'toggle_sidebar'
  | 'audio_replay'
  | 'submit_answer'
  | 'open_review'

export interface ShortcutDefinition {
  id: ShortcutActionId
  label: string
  defaultCombo: string
  /** 是否允许在输入框/编辑器聚焦时触发 */
  allowInEditable: boolean
}

const SHORTCUT_STORAGE_KEY = 'mimir:shortcuts'

const SHORTCUT_DEFINITIONS: ShortcutDefinition[] = [
  {
    id: 'toggle_copilot',
    label: '打开 / 关闭 Copilot 侧边栏',
    defaultCombo: 'Ctrl+L',
    allowInEditable: true,
  },
  {
    id: 'toggle_voice_input',
    label: '开始 / 停止口语语音录入',
    defaultCombo: 'Alt+V',
    allowInEditable: true,
  },
  {
    id: 'toggle_sidebar',
    label: '折叠 / 展开左侧导航栏',
    defaultCombo: 'Ctrl+B',
    allowInEditable: false,
  },
  {
    id: 'audio_replay',
    label: '精听重播当前句',
    defaultCombo: 'Tab',
    allowInEditable: true,
  },
  {
    id: 'submit_answer',
    label: '提交听写 / 写作批改',
    defaultCombo: 'Ctrl+Enter',
    allowInEditable: true,
  },
  {
    id: 'open_review',
    label: '快速跳转复习页',
    defaultCombo: 'Alt+R',
    allowInEditable: true,
  },
]

export type ShortcutMap = Record<ShortcutActionId, string>

function defaultShortcutMap(): ShortcutMap {
  return {
    toggle_copilot: 'Ctrl+L',
    toggle_voice_input: 'Alt+V',
    toggle_sidebar: 'Ctrl+B',
    audio_replay: 'Tab',
    submit_answer: 'Ctrl+Enter',
    open_review: 'Alt+R',
  }
}

const MODIFIER_ONLY_KEYS = new Set(['Control', 'Alt', 'Shift', 'Meta', 'OS'])

function normalizeKeyName(rawKey: string): string {
  if (!rawKey) return ''
  if (rawKey === ' ') return 'Space'
  if (rawKey === 'Escape') return 'Esc'
  if (rawKey === 'Enter') return 'Enter'
  if (rawKey === 'Tab') return 'Tab'
  if (rawKey === 'Backspace') return 'Backspace'
  if (rawKey === 'Delete') return 'Delete'
  if (rawKey.startsWith('Arrow')) return rawKey
  if (/^F([1-9]|1[0-2])$/i.test(rawKey)) return rawKey.toUpperCase()
  if (rawKey.length === 1) return rawKey.toUpperCase()
  return rawKey
}

/** 将原生 KeyboardEvent 格式化为标准 Windows 快捷键字符串；按下 Win 键或纯修饰键返回 null。 */
export function formatKeyEvent(event: KeyboardEvent): string | null {
  // 架构红线：严禁监听 metaKey（Win 键）
  if (event.metaKey) return null
  if (MODIFIER_ONLY_KEYS.has(event.key)) return null

  const key = normalizeKeyName(event.key)
  if (!key) return null

  const parts: string[] = []
  if (event.ctrlKey) parts.push('Ctrl')
  if (event.altKey) parts.push('Alt')
  if (event.shiftKey) parts.push('Shift')
  parts.push(key)
  return parts.join('+')
}

/** 校验用户录制的组合键是否合法（非单字符字母/数字，防止打字冲突；允许 Tab / F1-F12 或带 Ctrl/Alt）。 */
function isValidWindowsShortcut(combo: string): boolean {
  if (!combo) return false
  const parts = combo.split('+').filter(Boolean)
  if (parts.length === 0) return false
  const hasCtrlOrAlt = parts.includes('Ctrl') || parts.includes('Alt')
  const key = parts[parts.length - 1]!
  if (hasCtrlOrAlt) return true
  return key === 'Tab' || /^F([1-9]|1[0-2])$/.test(key)
}

function loadShortcuts(): ShortcutMap {
  const defaults = defaultShortcutMap()
  const raw = readStorage(SHORTCUT_STORAGE_KEY)
  if (!raw) return defaults
  try {
    const parsed = JSON.parse(raw) as Partial<Record<ShortcutActionId, unknown>>
    for (const def of SHORTCUT_DEFINITIONS) {
      const value = parsed[def.id]
      if (typeof value === 'string' && isValidWindowsShortcut(value)) {
        defaults[def.id] = value
      }
    }
  } catch {
    /* ignore malformed storage */
  }
  return defaults
}

const shortcuts = ref<ShortcutMap>(loadShortcuts())

function persist(): void {
  writeStorage(SHORTCUT_STORAGE_KEY, JSON.stringify(shortcuts.value))
}

export function getShortcut(actionId: ShortcutActionId): string {
  return shortcuts.value[actionId]
}

function findShortcutConflict(
  actionId: ShortcutActionId,
  combo: string,
): ShortcutDefinition | null {
  const normalized = combo.trim().toLowerCase()
  for (const def of SHORTCUT_DEFINITIONS) {
    if (def.id === actionId) continue
    if (shortcuts.value[def.id].toLowerCase() === normalized) {
      return def
    }
  }
  return null
}

export function setShortcut(
  actionId: ShortcutActionId,
  combo: string,
): { ok: true } | { ok: false; reason: string } {
  if (!isValidWindowsShortcut(combo)) {
    return {
      ok: false,
      reason: '请使用 Ctrl / Alt 组合键，或 Tab / F1–F12 功能键（不支持 Win 键与普通单键）。',
    }
  }
  const conflict = findShortcutConflict(actionId, combo)
  if (conflict) {
    return { ok: false, reason: `与「${conflict.label}」冲突（${combo}）。` }
  }
  shortcuts.value = { ...shortcuts.value, [actionId]: combo }
  persist()
  return { ok: true }
}

export function resetShortcuts(): void {
  shortcuts.value = defaultShortcutMap()
  persist()
}

export function matchesShortcut(event: KeyboardEvent, actionId: ShortcutActionId): boolean {
  if (event.metaKey) return false
  const formatted = formatKeyEvent(event)
  if (!formatted) return false
  return formatted.toLowerCase() === shortcuts.value[actionId].toLowerCase()
}

/** 焦点在输入框/编辑器内时，仅允许带 Ctrl / Alt 的组合键以及白名单键（Tab / Ctrl+Enter）。 */
export function isComboAllowedInEditable(combo: string): boolean {
  const parts = combo.split('+')
  if (parts.includes('Ctrl') || parts.includes('Alt')) return true
  return combo === 'Tab'
}

export function useShortcuts() {
  const isCustom = computed(() => {
    const defaults = defaultShortcutMap()
    return SHORTCUT_DEFINITIONS.some((def) => shortcuts.value[def.id] !== defaults[def.id])
  })

  return {
    shortcuts,
    definitions: SHORTCUT_DEFINITIONS,
    isCustom,
    getShortcut,
    setShortcut,
    resetShortcuts,
    findShortcutConflict,
    matchesShortcut,
    formatKeyEvent,
    isComboAllowedInEditable,
  }
}
