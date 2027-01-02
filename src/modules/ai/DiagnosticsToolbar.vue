<script setup lang="ts">
/** 学情诊断工具栏：7 / 30 / 90 天统计窗口切换 + 最近更新时间 + 刷新按钮。 */
import { LoaderCircle, RefreshCw } from 'lucide-vue-next'
import { formatDateTime } from './diagnosticsUtils'

const WINDOW_OPTIONS = [7, 30, 90] as const

defineProps<{
  daysWindow: number
  isRefreshing: boolean
  lastUpdatedAt: number | null
}>()

const emit = defineEmits<{
  selectWindow: [days: number]
  refresh: []
}>()
</script>

<template>
  <div class="diagnostics-toolbar">
    <div class="diagnostics-window" role="group" aria-label="统计时间窗口">
      <button
        v-for="option in WINDOW_OPTIONS"
        :key="option"
        type="button"
        class="diagnostics-window__btn"
        :class="{ 'is-active': daysWindow === option }"
        :aria-pressed="daysWindow === option"
        :disabled="isRefreshing"
        :data-testid="`diagnostics-window-${option}`"
        @click="emit('selectWindow', option)"
      >
        近 {{ option }} 天
      </button>
    </div>
    <div class="diagnostics-toolbar__right">
      <span v-if="lastUpdatedAt" class="diagnostics-updated tabular-nums">
        更新于 {{ formatDateTime(lastUpdatedAt) }}
      </span>
      <button
        type="button"
        class="diagnostics-refresh"
        :disabled="isRefreshing"
        data-testid="diagnostics-refresh"
        @click="emit('refresh')"
      >
        <LoaderCircle v-if="isRefreshing" :size="13" class="animate-spin" aria-hidden="true" />
        <RefreshCw v-else :size="13" :stroke-width="2" aria-hidden="true" />
        {{ isRefreshing ? '刷新中…' : '刷新' }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.diagnostics-toolbar {
  position: sticky;
  top: 0;
  z-index: 2;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 9px 0 7px;
  background: var(--bg-surface);
}

.diagnostics-window {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.diagnostics-window__btn {
  height: 27px;
  padding: 0 11px;
  border-radius: 999px;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.diagnostics-window__btn:hover:not(:disabled) {
  color: var(--text-primary);
}

.diagnostics-window__btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-weight: 600;
}

.diagnostics-window__btn:disabled {
  opacity: 0.6;
  cursor: wait;
}

.diagnostics-toolbar__right {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.diagnostics-updated {
  color: var(--text-faint);
  font-size: 10.5px;
  white-space: nowrap;
}

.diagnostics-refresh {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 29px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
  transition:
    border-color 0.14s ease,
    color 0.14s ease;
}

.diagnostics-refresh:hover:not(:disabled) {
  border-color: var(--accent-border);
  color: var(--accent);
}

.diagnostics-refresh:disabled {
  opacity: 0.65;
  cursor: wait;
}

@media (max-width: 639px) {
  .diagnostics-toolbar {
    position: static;
  }
}
</style>
