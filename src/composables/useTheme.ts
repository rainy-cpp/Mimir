/** 纯 UI 主题偏好（浅色 / 深色 / 跟随系统），localStorage 持久化，切换 html.dark。 */

import { computed, ref } from 'vue'
import { readStorage, writeStorage } from '@/utils/storage'

export type ThemeMode = 'light' | 'dark' | 'system'

const THEME_STORAGE_KEY = 'mimir:theme'

function readStoredTheme(): ThemeMode {
  const raw = readStorage(THEME_STORAGE_KEY)
  if (raw === 'light' || raw === 'dark' || raw === 'system') return raw
  return 'light'
}

function prefersSystemDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

const themeMode = ref<ThemeMode>(readStoredTheme())
const systemDark = ref<boolean>(prefersSystemDark())
let listenerAttached = false

const isDark = computed(() =>
  themeMode.value === 'system' ? systemDark.value : themeMode.value === 'dark',
)

function applyThemeToDocument(): void {
  if (typeof document === 'undefined') return
  const dark = isDark.value
  document.documentElement.classList.toggle('dark', dark)
  document.documentElement.style.colorScheme = dark ? 'dark' : 'light'
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]')
  if (meta) meta.content = dark ? '#131314' : '#ffffff'
}

function attachSystemListener(): void {
  if (
    listenerAttached ||
    typeof window === 'undefined' ||
    typeof window.matchMedia !== 'function'
  ) {
    return
  }
  listenerAttached = true
  const media = window.matchMedia('(prefers-color-scheme: dark)')
  const onChange = (event: MediaQueryListEvent): void => {
    systemDark.value = event.matches
    applyThemeToDocument()
  }
  if (typeof media.addEventListener === 'function') {
    media.addEventListener('change', onChange)
  }
}

export function initTheme(): void {
  attachSystemListener()
  applyThemeToDocument()
}

export function setThemeMode(mode: ThemeMode): void {
  themeMode.value = mode
  writeStorage(THEME_STORAGE_KEY, mode)
  applyThemeToDocument()
}

export function toggleTheme(): void {
  setThemeMode(isDark.value ? 'light' : 'dark')
}

export function useTheme() {
  return {
    themeMode,
    isDark,
    setThemeMode,
    toggleTheme,
    initTheme,
  }
}
