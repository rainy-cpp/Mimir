/** 局域网自动发现与 6 位配对码双向同步数据契约。 */

export interface LanSyncHostInfo {
  pin: string
  ips: string[]
  port: number
  deviceName: string
}

export interface DiscoveredDevice {
  ip: string
  httpPort: number
  deviceId: string
  deviceName: string
  schemaVersion: number
  lastSeenMs: number
}

export interface LanHostStats {
  materialsMerged: number
  dictationLogsMerged: number
  cardsMerged: number
  cardsUpdated: number
  reviewLogsMerged: number
  scratchpadMerged: number
  vocabWordsMerged: number
  annotationsMerged: number
  analyzedSentencesMerged: number
}

export interface LanServerEvent {
  kind: 'merged' | 'locked' | 'closed' | 'done' | string
  message: string
  stats?: LanHostStats | null
}

export interface LanSyncProgress {
  phase: string
  message: string
  current: number
  total: number
}

export interface LanSyncReport {
  peerName: string
  syncedAt: number
  materialsMerged: number
  cardsMerged: number
  reviewLogsMerged: number
  scratchpadMerged: number
  vocabWordsMerged: number
  annotationsMerged: number
  analyzedSentencesMerged: number
  assetsDownloaded: number
  assetsUploaded: number
}

export interface BackupExportReport {
  filePath: string
  totalBytes: number
  assetsCount: number
  exportedAt: number
}

export interface BackupImportReport {
  backupPath?: string | null
  materialsMerged: number
  cardsMerged: number
  reviewLogsMerged: number
  vocabWordsMerged: number
  scratchpadMerged: number
  annotationsMerged: number
  assetsRestored: number
  materialsLinked: number
}
