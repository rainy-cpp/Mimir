/** 局域网自动发现与 6 位配对码双向同步 IPC 封装。 */

import { call } from './client'
import type {
  BackupExportReport,
  BackupImportReport,
  LanSyncHostInfo,
  LanSyncReport,
} from '@/types/sync'

export function startLanSyncHost(includeAssets: boolean): Promise<LanSyncHostInfo> {
  return call<LanSyncHostInfo>('start_lan_sync_host', { includeAssets })
}

export function stopLanSyncHost(): Promise<null> {
  return call<null>('stop_lan_sync_host')
}

export function startLanDiscovery(): Promise<null> {
  return call<null>('start_lan_discovery')
}

export function stopLanDiscovery(): Promise<null> {
  return call<null>('stop_lan_discovery')
}

export function connectAndLanSync(
  hostAddr: string,
  pin: string,
  includeAssets: boolean,
): Promise<LanSyncReport> {
  return call<LanSyncReport>('connect_and_lan_sync', { hostAddr, pin, includeAssets })
}

export function exportBackupArchive(
  destPath: string,
  includeAssets: boolean,
): Promise<BackupExportReport> {
  return call<BackupExportReport>('export_backup_archive_cmd', { destPath, includeAssets })
}

export function importBackupArchive(archivePath: string): Promise<BackupImportReport> {
  return call<BackupImportReport>('import_backup_archive_cmd', { archivePath })
}
