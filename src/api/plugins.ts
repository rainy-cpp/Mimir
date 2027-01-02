/** 本地 DIY 插件管理 IPC 封装。 */

import { call } from './client'

export interface InstalledPlugin {
  id: string
  name: string
  version: string
  author: string
  description: string
  enabled: boolean
  hasCss: boolean
  hasScript: boolean
  cssContent: string | null
  scriptContent: string | null
  dirPath: string
}

export function getPluginsDir(): Promise<string> {
  return call<string>('get_plugins_dir')
}

export function listInstalledPlugins(): Promise<InstalledPlugin[]> {
  return call<InstalledPlugin[]>('list_installed_plugins')
}

export function installPluginFolder(folderPath: string): Promise<InstalledPlugin> {
  return call<InstalledPlugin>('install_plugin_folder', { folderPath })
}

export function togglePlugin(pluginId: string, enabled: boolean): Promise<InstalledPlugin> {
  return call<InstalledPlugin>('toggle_plugin', { pluginId, enabled })
}

export function uninstallPlugin(pluginId: string): Promise<boolean> {
  return call<boolean>('uninstall_plugin_cmd', { pluginId })
}

export function createSamplePlugin(): Promise<InstalledPlugin> {
  return call<InstalledPlugin>('create_sample_plugin')
}
