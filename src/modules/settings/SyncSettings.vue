<script setup lang="ts">
/**
 * 设置 → 数据同步：局域网自动发现与 6 位配对码双向同步。
 * 零服务器、平时零后台占用；关闭页面/弹窗时自动停止广播与发现监听。
 */
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Download,
  Laptop,
  LoaderCircle,
  Radio,
  RefreshCw,
  Upload,
  Wifi,
} from 'lucide-vue-next'
import { pickBackupArchiveFile, pickBackupSavePath } from '@/api/dialog'
import {
  connectAndLanSync,
  exportBackupArchive,
  importBackupArchive,
  startLanDiscovery,
  startLanSyncHost,
  stopLanDiscovery,
  stopLanSyncHost,
} from '@/api/sync'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'
import { formatDateTime } from '@/utils/format'
import type {
  DiscoveredDevice,
  LanServerEvent,
  LanSyncHostInfo,
  LanSyncProgress,
  LanSyncReport,
} from '@/types/sync'

const EVENT_LAN_PEERS = 'sync://lan_peers'
const EVENT_LAN_HOST = 'sync://lan_host_event'
const EVENT_LAN_PROGRESS = 'sync://lan_progress'
const LOCAL_SCHEMA_VERSION = 8

const props = withDefaults(defineProps<{ embedded?: boolean; compact?: boolean }>(), {
  embedded: false,
  compact: false,
})

const app = useAppStore()

type SyncTab = 'host' | 'connect'
const activeTab = ref<SyncTab>('host')
const includeAssets = ref(false)

// ---- Host state ----
const hostStarting = ref(false)
const hostInfo = ref<LanSyncHostInfo | null>(null)
const selectedIp = ref('')
const hostStatus = ref('')
const hostError = ref('')
const hostEvent = ref<LanServerEvent | null>(null)

// ---- Discovery / client state ----
const discovering = ref(false)
const devices = shallowRef<DiscoveredDevice[]>([])
const selectedDevice = ref<DiscoveredDevice | null>(null)
const manualOpen = ref(false)
const manualAddr = ref('')
const pinInput = ref('')
const syncing = ref(false)
const progress = ref<LanSyncProgress | null>(null)
const connectError = ref('')
const report = ref<LanSyncReport | null>(null)
const backupBusy = ref(false)
const backupIncludeAssets = ref(false)

async function handleExportBackup(): Promise<void> {
  if (backupBusy.value) return
  const today = new Date().toISOString().slice(0, 10)
  const dest = await pickBackupSavePath(`mimir-backup-${today}.mimir-backup`)
  if (!dest) return
  backupBusy.value = true
  try {
    const res = await exportBackupArchive(dest, backupIncludeAssets.value)
    const sizeKb = Math.max(1, Math.round(res.totalBytes / 1024))
    app.toast('success', `已导出备份（${sizeKb} KB）`)
  } catch (err) {
    app.toast('error', errorMessage(err, '导出备份失败'))
  } finally {
    backupBusy.value = false
  }
}

async function handleImportBackup(): Promise<void> {
  if (backupBusy.value) return
  const src = await pickBackupArchiveFile()
  if (!src) return
  backupBusy.value = true
  try {
    const res = await importBackupArchive(src)
    const total =
      res.materialsMerged +
      res.cardsMerged +
      res.reviewLogsMerged +
      res.vocabWordsMerged +
      res.scratchpadMerged +
      res.annotationsMerged
    app.toast('success', `恢复完成：合并 ${total} 条记录`)
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', errorMessage(err, '导入备份失败'))
  } finally {
    backupBusy.value = false
  }
}

let unlistenPeers: UnlistenFn | null = null
let unlistenHost: UnlistenFn | null = null
let unlistenProgress: UnlistenFn | null = null
let disposed = false

const formattedPin = computed(() => {
  const pin = hostInfo.value?.pin ?? ''
  if (pin.length !== 6) return pin
  return `${pin.slice(0, 3)} ${pin.slice(3)}`
})

const displayHostAddr = computed(() => {
  if (!hostInfo.value) return ''
  const ip = selectedIp.value || hostInfo.value.ips[0] || '本机IP'
  return `${ip}:${hostInfo.value.port}`
})

const progressPercent = computed(() => {
  const p = progress.value
  if (!p) return 0
  if (p.phase === 'done') return 100
  if (p.phase === 'assets' && p.total > 0) {
    return Math.min(99, Math.round(45 + (p.current / p.total) * 50))
  }
  if (p.phase === 'merging') return 35
  return 15
})

const reportSummary = computed(() => {
  const r = report.value
  if (!r) return []
  return [
    { label: '复习记录', value: r.reviewLogsMerged },
    { label: '记忆卡片', value: r.cardsMerged },
    { label: '听力材料', value: r.materialsMerged },
    { label: '单词本', value: r.vocabWordsMerged },
    { label: '长难句', value: r.analyzedSentencesMerged },
    { label: '草稿批注', value: r.scratchpadMerged + r.annotationsMerged },
    ...(includeAssets.value || r.assetsDownloaded + r.assetsUploaded > 0
      ? [
          { label: '接收素材', value: r.assetsDownloaded },
          { label: '发送素材', value: r.assetsUploaded },
        ]
      : []),
  ]
})

function cleanupListeners(): void {
  if (unlistenPeers) {
    try {
      unlistenPeers()
    } catch {
      /* ignore */
    }
    unlistenPeers = null
  }
  if (unlistenHost) {
    try {
      unlistenHost()
    } catch {
      /* ignore */
    }
    unlistenHost = null
  }
  if (unlistenProgress) {
    try {
      unlistenProgress()
    } catch {
      /* ignore */
    }
    unlistenProgress = null
  }
}

async function ensureHost(): Promise<void> {
  if (hostStarting.value || hostInfo.value) return
  hostStarting.value = true
  hostError.value = ''
  hostStatus.value = ''
  hostEvent.value = null
  try {
    if (!unlistenHost) {
      unlistenHost = await listen<LanServerEvent>(EVENT_LAN_HOST, (event) => {
        if (disposed || !event?.payload) return
        hostEvent.value = event.payload
        hostStatus.value = event.payload.message
        if (
          event.payload.kind === 'locked' ||
          event.payload.kind === 'closed' ||
          event.payload.kind === 'done'
        ) {
          hostInfo.value = null
          if (event.payload.kind === 'done') {
            app.toast('success', '局域网同步完成')
            void app.refreshOverview()
          }
        }
      })
    }
    const info = await startLanSyncHost(includeAssets.value)
    if (disposed) {
      void stopLanSyncHost()
      return
    }
    hostInfo.value = info
    selectedIp.value = info.ips[0] ?? ''
    hostStatus.value = '正在等待对方输入配对码…'
  } catch (error) {
    hostError.value = errorMessage(error, '启动等待连接失败')
  } finally {
    hostStarting.value = false
  }
}

async function stopHost(): Promise<void> {
  hostInfo.value = null
  hostStatus.value = ''
  try {
    await stopLanSyncHost()
  } catch {
    /* ignore */
  }
}

async function restartHostWithAssets(): Promise<void> {
  if (!hostInfo.value) return
  await stopHost()
  await ensureHost()
}

async function ensureDiscovery(): Promise<void> {
  if (discovering.value) return
  connectError.value = ''
  try {
    if (!unlistenPeers) {
      unlistenPeers = await listen<DiscoveredDevice[]>(EVENT_LAN_PEERS, (event) => {
        if (disposed) return
        devices.value = Array.isArray(event?.payload) ? event.payload : []
      })
    }
    await startLanDiscovery()
    if (!disposed) discovering.value = true
  } catch (error) {
    connectError.value = errorMessage(error, '启动附近设备搜索失败，可手动输入地址')
    manualOpen.value = true
  }
}

async function stopDiscoveryQuiet(): Promise<void> {
  discovering.value = false
  try {
    await stopLanDiscovery()
  } catch {
    /* ignore */
  }
}

function selectDevice(dev: DiscoveredDevice): void {
  selectedDevice.value = dev
  manualAddr.value = `${dev.ip}:${dev.httpPort}`
  pinInput.value = ''
  connectError.value = ''
  report.value = null
}

function sanitizePin(): void {
  const digits = pinInput.value.replace(/\D/g, '').slice(0, 6)
  pinInput.value = digits
  // Auto-submit once all 6 digits are entered when a device/address is ready.
  if (digits.length === 6 && !syncing.value && targetHostAddr.value) {
    void runSync()
  }
}

const targetHostAddr = computed(() => {
  if (selectedDevice.value) {
    return `${selectedDevice.value.ip}:${selectedDevice.value.httpPort}`
  }
  return manualAddr.value.trim()
})

async function runSync(): Promise<void> {
  if (syncing.value) return
  const addr = targetHostAddr.value
  const pin = pinInput.value.trim()
  if (!addr) {
    connectError.value = '请先选择附近设备或输入 IP:端口'
    return
  }
  if (!/^\d{6}$/.test(pin)) {
    connectError.value = '请输入 6 位数字配对码'
    return
  }
  connectError.value = ''
  report.value = null
  syncing.value = true
  progress.value = { phase: 'handshake', message: '正在连接对方设备…', current: 0, total: 0 }
  try {
    if (!unlistenProgress) {
      unlistenProgress = await listen<LanSyncProgress>(EVENT_LAN_PROGRESS, (event) => {
        if (disposed || !event?.payload) return
        progress.value = event.payload
      })
    }
    const res = await connectAndLanSync(addr, pin, includeAssets.value)
    if (disposed) return
    report.value = res
    pinInput.value = ''
    app.toast('success', '局域网同步完成')
    void app.refreshOverview()
  } catch (error) {
    if (disposed) return
    connectError.value = errorMessage(error, '同步失败，请检查地址与配对码后重试')
  } finally {
    if (!disposed) {
      syncing.value = false
      progress.value = null
    }
  }
}

watch(
  activeTab,
  (tab) => {
    if (tab === 'host') {
      void stopDiscoveryQuiet()
    } else {
      void stopHost()
      void ensureDiscovery()
    }
  },
  { immediate: false },
)

onBeforeUnmount(() => {
  disposed = true
  void stopHost()
  void stopDiscoveryQuiet()
  cleanupListeners()
})
</script>

<template>
  <div class="lan-sync" :class="{ 'lan-sync--compact': props.compact }">
    <div class="lan-sync__tabs" role="tablist" aria-label="局域网同步方式">
      <button
        type="button"
        role="tab"
        class="lan-sync__tab"
        :class="{ 'is-active': activeTab === 'host' }"
        :aria-selected="activeTab === 'host'"
        @click="activeTab = 'host'"
      >
        等待连接
      </button>
      <button
        type="button"
        role="tab"
        class="lan-sync__tab"
        :class="{ 'is-active': activeTab === 'connect' }"
        :aria-selected="activeTab === 'connect'"
        @click="activeTab = 'connect'"
      >
        连接设备
      </button>
    </div>

    <label class="lan-sync__option">
      <input
        v-model="includeAssets"
        type="checkbox"
        :disabled="syncing || hostStarting"
        @change="restartHostWithAssets"
      />
      <span>同时同步真题与音频</span>
    </label>

    <!-- ======================== 标签一：等待连接 ======================== -->
    <section v-if="activeTab === 'host'" class="paper-card lan-card">
      <div v-if="!hostInfo" class="lan-host-idle">
        <p class="lan-text">点击下方按钮生成 6 位配对码，同一局域网下的设备可直接搜索并连接。</p>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          :disabled="hostStarting"
          @click="ensureHost"
        >
          <LoaderCircle v-if="hostStarting" :size="15" class="animate-spin" aria-hidden="true" />
          <Radio v-else :size="15" aria-hidden="true" />
          {{ hostStarting ? '正在启动…' : '等待连接' }}
        </button>
      </div>

      <div v-else class="lan-host-active">
        <p class="lan-label">6 位配对码</p>
        <div class="lan-pin tabular-nums" aria-live="polite">{{ formattedPin }}</div>

        <div class="lan-addr-row">
          <span class="lan-addr-label">本机地址</span>
          <select
            v-if="hostInfo.ips.length > 1"
            v-model="selectedIp"
            class="lan-select"
            aria-label="选择本机网卡 IP"
          >
            <option v-for="ip in hostInfo.ips" :key="ip" :value="ip">{{ ip }}</option>
          </select>
          <code class="lan-code tabular-nums">{{ displayHostAddr }}</code>
        </div>

        <div class="lan-host-actions">
          <button type="button" class="btn btn-secondary btn-sm" @click="stopHost">关闭等待</button>
          <button type="button" class="btn btn-ghost btn-sm" @click="restartHostWithAssets">
            <RefreshCw :size="14" aria-hidden="true" />
            更换配对码
          </button>
        </div>

        <p class="lan-hint">若系统弹出防火墙提示，请允许“专用网络”访问。</p>
      </div>

      <div v-if="hostStatus && !hostError" class="lan-status" role="status">
        <CheckCircle2
          v-if="hostEvent?.kind === 'done' || hostEvent?.kind === 'merged'"
          :size="15"
          aria-hidden="true"
        />
        <LoaderCircle v-else-if="hostInfo" :size="14" class="animate-spin" aria-hidden="true" />
        <span>{{ hostStatus }}</span>
      </div>

      <div v-if="hostError" class="inline-alert inline-alert--error" role="alert">
        <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
        <p class="inline-alert__body">{{ hostError }}</p>
      </div>
    </section>

    <!-- ======================== 标签二：连接设备 ======================== -->
    <section v-else class="paper-card lan-card">
      <div class="lan-peers-head">
        <span class="lan-label">发现附近设备</span>
        <button
          type="button"
          class="btn btn-ghost btn-sm"
          :disabled="syncing"
          @click="ensureDiscovery"
        >
          <RefreshCw :size="13" aria-hidden="true" />
          {{ discovering ? '搜索中' : '重新搜索' }}
        </button>
      </div>

      <div v-if="devices.length === 0" class="lan-empty">
        <Wifi :size="18" aria-hidden="true" />
        <span>正在同一局域网下搜索设备…</span>
      </div>

      <div v-else class="lan-peers-list">
        <button
          v-for="dev in devices"
          :key="dev.deviceId"
          type="button"
          class="lan-peer-card"
          :class="{ 'is-selected': selectedDevice?.deviceId === dev.deviceId }"
          :disabled="syncing"
          @click="selectDevice(dev)"
        >
          <Laptop :size="18" aria-hidden="true" />
          <div class="lan-peer-info">
            <span class="lan-peer-name">{{ dev.deviceName }}</span>
            <span class="lan-peer-meta tabular-nums">{{ dev.ip }}:{{ dev.httpPort }}</span>
          </div>
          <span v-if="dev.schemaVersion !== LOCAL_SCHEMA_VERSION" class="lan-peer-warn">
            版本不一致
          </span>
        </button>
      </div>

      <!-- 选中设备后的 6 位配对码输入 -->
      <form v-if="selectedDevice" class="lan-pin-form" @submit.prevent="runSync">
        <label class="lan-label" for="lan-pin-input">
          输入「{{ selectedDevice.deviceName }}」上的 6 位配对码
        </label>
        <div class="lan-pin-input-row">
          <input
            id="lan-pin-input"
            v-model="pinInput"
            type="text"
            inputmode="numeric"
            maxlength="6"
            placeholder="000000"
            class="lan-input lan-input--pin tabular-nums"
            :disabled="syncing"
            @input="sanitizePin"
          />
          <button
            type="submit"
            class="btn btn-primary btn-sm"
            :disabled="syncing || pinInput.length !== 6"
          >
            <LoaderCircle v-if="syncing" :size="15" class="animate-spin" aria-hidden="true" />
            {{ syncing ? '同步中…' : '开始同步' }}
          </button>
        </div>
      </form>

      <!-- 手动输入地址兜底 -->
      <div class="lan-manual">
        <button type="button" class="lan-manual-toggle" @click="manualOpen = !manualOpen">
          <span>没搜到设备？手动输入地址</span>
          <ChevronUp v-if="manualOpen" :size="14" aria-hidden="true" />
          <ChevronDown v-else :size="14" aria-hidden="true" />
        </button>
        <form v-if="manualOpen" class="lan-manual-form" @submit.prevent="runSync">
          <input
            v-model="manualAddr"
            type="text"
            placeholder="IP:端口，例如 192.168.1.8:54321"
            class="lan-input tabular-nums"
            :disabled="syncing"
            @input="selectedDevice = null"
          />
          <div class="lan-pin-input-row">
            <input
              v-model="pinInput"
              type="text"
              inputmode="numeric"
              maxlength="6"
              placeholder="6 位配对码"
              class="lan-input lan-input--pin tabular-nums"
              :disabled="syncing"
              @input="sanitizePin"
            />
            <button
              type="submit"
              class="btn btn-primary btn-sm"
              :disabled="syncing || !manualAddr.trim() || pinInput.length !== 6"
            >
              开始同步
            </button>
          </div>
        </form>
      </div>

      <!-- 进度条 -->
      <div v-if="progress" class="lan-progress" role="status" aria-live="polite">
        <div class="lan-progress__head">
          <span>{{ progress.message }}</span>
          <span class="tabular-nums">{{ progressPercent }}%</span>
        </div>
        <div class="lan-progress__track">
          <div class="lan-progress__bar" :style="{ width: `${progressPercent}%` }"></div>
        </div>
      </div>

      <div v-if="connectError" class="inline-alert inline-alert--error" role="alert">
        <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
        <p class="inline-alert__body">{{ connectError }}</p>
      </div>

      <!-- 同步结果 -->
      <div v-if="report" class="lan-report" aria-live="polite">
        <div class="lan-report__head">
          <CheckCircle2 :size="16" aria-hidden="true" />
          <span
            >已与「{{ report.peerName }}」完成同步（{{ formatDateTime(report.syncedAt) }}）</span
          >
        </div>
        <div class="lan-report__grid">
          <div v-for="item in reportSummary" :key="item.label" class="lan-report__item">
            <span class="lan-report__num tabular-nums">{{ item.value }}</span>
            <span class="lan-report__label">{{ item.label }}</span>
          </div>
        </div>
      </div>
    </section>

    <!-- 本地备份与恢复 -->
    <section class="lan-backup-card">
      <div class="lan-backup-head">
        <span class="lan-backup-title">本地备份</span>
        <label class="lan-backup-opt">
          <input v-model="backupIncludeAssets" type="checkbox" :disabled="backupBusy" />
          <span>含音频素材</span>
        </label>
      </div>
      <div class="lan-backup-actions">
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="backupBusy"
          @click="handleExportBackup"
        >
          <Download :size="14" aria-hidden="true" />
          导出备份
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="backupBusy"
          @click="handleImportBackup"
        >
          <Upload :size="14" aria-hidden="true" />
          导入恢复
        </button>
      </div>
    </section>

    <p class="lan-footnote">
      仅同步学习进度（卡片、复习记录、单词本、批注、长难句、草稿与偏好）。API
      密钥、本地模型和缓存不会离开本机。
    </p>
  </div>
</template>

<style scoped>
.lan-backup-card {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-surface);
}

.lan-backup-head {
  display: flex;
  align-items: center;
  gap: 12px;
}

.lan-backup-title {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
}

.lan-backup-opt {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
  font-size: 12px;
  cursor: pointer;
}

.lan-backup-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.lan-sync {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.lan-sync__tabs {
  display: inline-flex;
  align-self: flex-start;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
}

.lan-sync__tab {
  padding: 6px 14px;
  border-radius: 7px;
  color: var(--text-muted);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
}

.lan-sync__tab.is-active {
  background: var(--bg-surface);
  color: var(--text-primary);
  font-weight: 600;
}

.lan-sync__option {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--text-secondary);
  font-size: 12.5px;
  cursor: pointer;
}

.lan-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
}

.lan-host-idle {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 12px;
}

.lan-host-active {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 8px 0;
}

.lan-label {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
}

.lan-text {
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.55;
}

.lan-pin {
  padding: 10px 22px;
  border: 1px solid var(--border-strong);
  border-radius: 12px;
  background: var(--bg-sidebar);
  color: var(--text-primary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 32px;
  font-weight: 700;
  letter-spacing: 0.16em;
}

.lan-addr-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 8px;
  font-size: 12px;
  color: var(--text-muted);
}

.lan-select {
  padding: 3px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 6px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 12px;
}

.lan-code {
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
}

.lan-host-actions {
  display: flex;
  gap: 8px;
}

.lan-hint {
  color: var(--text-faint);
  font-size: 11.5px;
}

.lan-status {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 12px;
}

.lan-peers-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.lan-empty {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 14px;
  border: 1px dashed var(--border-subtle);
  border-radius: 10px;
  color: var(--text-muted);
  font-size: 12.5px;
}

.lan-peers-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.lan-peer-card {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
  color: var(--text-primary);
  text-align: left;
  cursor: pointer;
}

.lan-peer-card.is-selected {
  border-color: var(--accent-solid);
}

.lan-peer-info {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.lan-peer-name {
  font-size: 13px;
  font-weight: 600;
}

.lan-peer-meta {
  color: var(--text-muted);
  font-size: 11.5px;
}

.lan-peer-warn {
  color: #b45309;
  font-size: 11px;
}

.lan-pin-form,
.lan-manual-form {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 4px;
}

.lan-pin-input-row {
  display: flex;
  gap: 8px;
}

.lan-input {
  flex: 1;
  min-width: 0;
  padding: 7px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 13px;
  outline: none;
}

.lan-input:focus {
  border-color: var(--accent-solid);
}

.lan-input--pin {
  max-width: 160px;
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  letter-spacing: 0.16em;
  font-weight: 600;
}

.lan-manual {
  border-top: 1px solid var(--border-subtle);
  padding-top: 10px;
}

.lan-manual-toggle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  font-size: 12px;
  cursor: pointer;
}

.lan-progress {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.lan-progress__head {
  display: flex;
  justify-content: space-between;
  font-size: 12px;
  color: var(--text-secondary);
}

.lan-progress__track {
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.lan-progress__bar {
  height: 100%;
  border-radius: inherit;
  background: var(--accent-solid);
}

.lan-report {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-sidebar);
}

.lan-report__head {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
}

.lan-report__grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(72px, 1fr));
  gap: 8px;
}

.lan-report__item {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 6px;
  border-radius: 8px;
  background: var(--bg-surface);
}

.lan-report__num {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 700;
}

.lan-report__label {
  color: var(--text-muted);
  font-size: 11px;
}

.lan-footnote {
  color: var(--text-faint);
  font-size: 11.5px;
  line-height: 1.5;
}
</style>
