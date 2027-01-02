/**
 * 核心插件开关与第三方本地插件运行时（仿 Obsidian Core / Community Plugins）。
 * - 核心插件：可按需开关题库、模考、划词翻译、Copilot、写作/口语/学习计划等模块；
 * - 第三方插件：支持安全模式（默认开启，仅注入 CSS 样式插件），关闭安全模式后支持运行 main.js 扩展。
 */
import { defineStore } from 'pinia'
import {
  createSamplePlugin,
  getPluginsDir,
  installPluginFolder,
  listInstalledPlugins,
  togglePlugin,
  uninstallPlugin,
  type InstalledPlugin,
} from '@/api/plugins'
import type { RouteName } from '@/router'
import { APP_VERSION } from '@/utils/appInfo'
import { errorMessage } from '@/utils/errors'
import { readStorage, writeStorage } from '@/utils/storage'
import { useAppStore } from './app'

export type CorePluginId =
  | 'questionBank'
  | 'mockExam'
  | 'selectionTranslate'
  | 'copilot'
  | 'studyPlan'
  | 'writingLab'
  | 'speakingLab'

export interface CorePluginMeta {
  id: CorePluginId
  name: string
  desc: string
  route?: RouteName
}

export const CORE_PLUGIN_LIST: CorePluginMeta[] = [
  {
    id: 'questionBank',
    name: '题库书架',
    desc: '管理已导入的 Markdown 真题书本、阅读机考与听力双模式',
    route: 'books',
  },
  {
    id: 'mockExam',
    name: '雅思模拟考',
    desc: '全真限时锁定与自定义模拟考、闪退防丢自动恢复',
    route: 'mock',
  },
  {
    id: 'selectionTranslate',
    name: '全局划词翻译',
    desc: '在应用内选中或双击英文单词/短句时自动弹出释义、发音与生词收藏',
  },
  {
    id: 'copilot',
    name: 'AI 对话与命令面板',
    desc: '右侧对话抽屉（Ctrl+L）与命令面板（Ctrl+K）',
  },
  {
    id: 'studyPlan',
    name: '学习计划与 FSRS 复习',
    desc: '每日复习目标、热力图与间隔重复记忆曲线',
    route: 'plan',
  },
  {
    id: 'writingLab',
    name: '写作训练实验室',
    desc: '单句仿写、小作文引导与自由短文四维精批',
    route: 'writing',
  },
  {
    id: 'speakingLab',
    name: '口语训练实验室',
    desc: '离线语音转写、自由对话、雅思模拟考与音素发音纠正',
    route: 'speaking',
  },
]

const CORE_STORAGE_KEY = 'mimir:core-plugins:v1'
const SAFE_MODE_KEY = 'mimir:plugins-safe-mode'

const activeCleanups = new Map<string, Array<() => void>>()

function defaultCoreState(): Record<CorePluginId, boolean> {
  return {
    questionBank: true,
    mockExam: true,
    selectionTranslate: true,
    copilot: true,
    studyPlan: true,
    writingLab: true,
    speakingLab: true,
  }
}

function readStoredCore(): Record<CorePluginId, boolean> {
  const raw = readStorage(CORE_STORAGE_KEY)
  if (!raw) return defaultCoreState()
  try {
    return { ...defaultCoreState(), ...(JSON.parse(raw) as Partial<Record<CorePluginId, boolean>>) }
  } catch {
    return defaultCoreState()
  }
}

function unloadPluginRuntime(pluginId: string): void {
  if (typeof document !== 'undefined') {
    document
      .querySelectorAll(`style[data-mimir-plugin="${CSS.escape(pluginId)}"]`)
      .forEach((el) => el.remove())
  }
  const cleanups = activeCleanups.get(pluginId)
  if (cleanups) {
    for (const fn of cleanups) {
      try {
        fn()
      } catch {
        /* ignore plugin cleanup errors */
      }
    }
    activeCleanups.delete(pluginId)
  }
}

function applyPluginRuntime(plugin: InstalledPlugin, safeMode: boolean): void {
  unloadPluginRuntime(plugin.id)
  if (!plugin.enabled || typeof document === 'undefined') return

  const cleanups: Array<() => void> = []

  if (plugin.cssContent) {
    const style = document.createElement('style')
    style.setAttribute('data-mimir-plugin', plugin.id)
    style.textContent = plugin.cssContent
    document.head.appendChild(style)
  }

  if (!safeMode && plugin.scriptContent) {
    const app = useAppStore()
    const api = {
      appVersion: APP_VERSION,
      toast: (kind: 'success' | 'error' | 'info', msg: string) => app.toast(kind, msg),
      navigate: (route: RouteName) => app.navigate(route),
      injectCss: (css: string) => {
        const s = document.createElement('style')
        s.setAttribute('data-mimir-plugin', plugin.id)
        s.textContent = css
        document.head.appendChild(s)
        cleanups.push(() => s.remove())
      },
      onUnload: (fn: () => void) => {
        if (typeof fn === 'function') cleanups.push(fn)
      },
    }
    try {
      const runner = new Function('api', plugin.scriptContent) as (a: typeof api) => void
      runner(api)
    } catch (err) {
      app.toast('error', `插件「${plugin.name}」脚本执行出错：${errorMessage(err)}`)
    }
  }

  if (cleanups.length > 0) {
    activeCleanups.set(plugin.id, cleanups)
  }
}

export const usePluginsStore = defineStore('plugins', {
  state: () => ({
    core: readStoredCore(),
    safeMode: readStorage(SAFE_MODE_KEY) !== '0',
    pluginsDir: '',
    installed: [] as InstalledPlugin[],
    loading: false,
    loaded: false,
    busyId: null as string | null,
  }),

  actions: {
    isCoreEnabled(id: CorePluginId): boolean {
      return this.core[id] !== false
    },

    isRouteEnabled(route: RouteName): boolean {
      const meta = CORE_PLUGIN_LIST.find((item) => item.route === route)
      if (!meta) return true
      return this.isCoreEnabled(meta.id)
    },

    setCoreEnabled(id: CorePluginId, enabled: boolean): void {
      this.core = { ...this.core, [id]: enabled }
      writeStorage(CORE_STORAGE_KEY, JSON.stringify(this.core))
    },

    setSafeMode(enabled: boolean): void {
      this.safeMode = enabled
      writeStorage(SAFE_MODE_KEY, enabled ? '1' : '0')
      for (const plugin of this.installed) {
        applyPluginRuntime(plugin, this.safeMode)
      }
    },

    async loadInstalled(force = false): Promise<void> {
      if (this.loading) return
      if (this.loaded && !force) return
      this.loading = true
      try {
        const [dir, list] = await Promise.all([getPluginsDir(), listInstalledPlugins()])
        this.pluginsDir = dir
        this.installed = list
        this.loaded = true
        for (const plugin of list) {
          applyPluginRuntime(plugin, this.safeMode)
        }
      } catch {
        /* ignore outside Tauri runtime */
      } finally {
        this.loading = false
      }
    },

    async installFromFolder(folderPath: string): Promise<void> {
      const app = useAppStore()
      try {
        const installed = await installPluginFolder(folderPath)
        await this.loadInstalled(true)
        app.toast('success', `已安装并启用插件「${installed.name}」`)
      } catch (err) {
        app.toast('error', errorMessage(err, '安装插件失败'))
      }
    },

    async toggleInstalled(pluginId: string, enabled: boolean): Promise<void> {
      const app = useAppStore()
      this.busyId = pluginId
      try {
        const updated = await togglePlugin(pluginId, enabled)
        this.installed = this.installed.map((p) => (p.id === pluginId ? updated : p))
        applyPluginRuntime(updated, this.safeMode)
        app.toast('info', `已${enabled ? '启用' : '停用'}插件「${updated.name}」`)
      } catch (err) {
        app.toast('error', errorMessage(err, '切换插件状态失败'))
      } finally {
        this.busyId = null
      }
    },

    async removeInstalled(pluginId: string): Promise<void> {
      const app = useAppStore()
      this.busyId = pluginId
      try {
        unloadPluginRuntime(pluginId)
        await uninstallPlugin(pluginId)
        this.installed = this.installed.filter((p) => p.id !== pluginId)
        app.toast('success', '已卸载该插件')
      } catch (err) {
        app.toast('error', errorMessage(err, '卸载插件失败'))
      } finally {
        this.busyId = null
      }
    },

    async generateSample(): Promise<void> {
      const app = useAppStore()
      try {
        const created = await createSamplePlugin()
        await this.loadInstalled(true)
        app.toast('success', `已生成示例插件「${created.name}」，可开启试用或进入目录 DIY`)
      } catch (err) {
        app.toast('error', errorMessage(err, '生成示例插件失败'))
      }
    },
  },
})
