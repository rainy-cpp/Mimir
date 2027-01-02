/** 全局 store：hash 路由、Toast、学习总览（侧栏 / 今日节奏共用）。 */

import { defineStore } from 'pinia'
import { getLearningOverview } from '@/api/listening'
import { resolveRouteFromHash, routeToHash, type RouteName } from '@/router'
import { errorMessage } from '@/utils/errors'
import { readStorage, writeStorage } from '@/utils/storage'
import type { LearningOverview } from '@/types/core'

export type ToastKind = 'success' | 'error' | 'info'

export interface ToastItem {
  id: number
  kind: ToastKind
  message: string
  duration: number
}

const MAX_TOASTS = 3
export const SIDEBAR_HIDDEN_STORAGE_KEY = 'ielts-lite:sidebar-hidden'
export const LIBRARY_HIDDEN_STORAGE_KEY = 'ielts-lite:library-hidden'
const toastTimers = new Map<number, ReturnType<typeof setTimeout>>()
let toastSequence = 0
let overviewSequence = 0

function viewportWidth(): number {
  return typeof window === 'undefined' ? 1440 : window.innerWidth || 1440
}

function readSidebarHidden(): boolean {
  const stored = readStorage(SIDEBAR_HIDDEN_STORAGE_KEY)
  return stored === '1' || stored === 'true'
}

function readLibraryHidden(): boolean {
  const stored = readStorage(LIBRARY_HIDDEN_STORAGE_KEY)
  return stored === '1' || stored === 'true'
}

export const useAppStore = defineStore('app', {
  state: () => ({
    route: resolveRouteFromHash(
      typeof window === 'undefined' ? '' : window.location.hash,
      viewportWidth(),
    ) as RouteName,
    toasts: [] as ToastItem[],
    overview: null as LearningOverview | null,
    overviewLoading: false,
    overviewError: null as string | null,
    overviewLoaded: false,
    /** 桌面侧边栏是否被隐藏（v1.1）；持久化在 localStorage。 */
    sidebarHidden: readSidebarHidden(),
    /** 精听页宽屏右侧材料/句子/节奏栏是否被隐藏（v1.2）；窄屏不生效。 */
    libraryHidden: readLibraryHidden(),
  }),

  getters: {
    dueCount: (state): number => state.overview?.dueCount ?? 0,
  },

  actions: {
    /** App 启动与 hashchange 时调用：解析 hash，未知/缺失时回退并规范化 URL。 */
    syncRoute(hash: string): void {
      const route = resolveRouteFromHash(hash, viewportWidth())
      this.route = route
      if (typeof window === 'undefined') return
      const canonical = routeToHash(route)
      if (hash !== canonical) {
        try {
          window.history.replaceState(
            null,
            '',
            `${window.location.pathname}${window.location.search}${canonical}`,
          )
        } catch {
          window.location.hash = canonical
        }
      }
    },

    navigate(route: RouteName): void {
      this.route = route
      if (typeof window === 'undefined') return
      const target = routeToHash(route)
      if (window.location.hash !== target) window.location.hash = target
    },

    setSidebarHidden(hidden: boolean): void {
      this.sidebarHidden = Boolean(hidden)
      writeStorage(SIDEBAR_HIDDEN_STORAGE_KEY, this.sidebarHidden ? '1' : '0')
    },

    toggleSidebar(): void {
      this.setSidebarHidden(!this.sidebarHidden)
    },

    setLibraryHidden(hidden: boolean): void {
      this.libraryHidden = Boolean(hidden)
      writeStorage(LIBRARY_HIDDEN_STORAGE_KEY, this.libraryHidden ? '1' : '0')
    },

    toggleLibrary(): void {
      this.setLibraryHidden(!this.libraryHidden)
    },

    /** 刷新学习总览；失败不抛出，由页面按 overviewError 展示重试入口。 */
    async refreshOverview(): Promise<LearningOverview | null> {
      const requestId = ++overviewSequence
      this.overviewLoading = true
      this.overviewError = null
      try {
        const data = await getLearningOverview()
        if (requestId !== overviewSequence) return this.overview
        this.overview = data
        this.overviewLoaded = true
        return data
      } catch (error) {
        if (requestId === overviewSequence) this.overviewError = errorMessage(error)
        return null
      } finally {
        if (requestId === overviewSequence) this.overviewLoading = false
      }
    },

    toast(kind: ToastKind, message: string, duration = 3600): void {
      const text = (message ?? '').trim()
      if (!text) return
      while (this.toasts.length >= MAX_TOASTS) {
        const oldest = this.toasts[0]
        if (!oldest) break
        this.dismissToast(oldest.id)
      }
      const id = ++toastSequence
      this.toasts.push({ id, kind, message: text, duration })
      const timer = setTimeout(
        () => {
          toastTimers.delete(id)
          this.toasts = this.toasts.filter((item) => item.id !== id)
        },
        Math.max(1200, duration),
      )
      toastTimers.set(id, timer)
    },

    dismissToast(id: number): void {
      const timer = toastTimers.get(id)
      if (timer) {
        clearTimeout(timer)
        toastTimers.delete(id)
      }
      this.toasts = this.toasts.filter((item) => item.id !== id)
    },

    clearToasts(): void {
      for (const timer of toastTimers.values()) clearTimeout(timer)
      toastTimers.clear()
      this.toasts = []
    },
  },
})
