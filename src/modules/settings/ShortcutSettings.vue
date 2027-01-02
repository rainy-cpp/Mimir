<script setup lang="ts">
/**
 * 设置 → 快捷键（纯 Windows 自定义快捷键录制、冲突检测与恢复默认）。
 */
import { onBeforeUnmount, ref } from 'vue'
import { AlertCircle, RotateCcw } from 'lucide-vue-next'
import { useShortcuts, type ShortcutActionId, formatKeyEvent } from '@/composables/useShortcuts'

const { shortcuts, definitions, isCustom, setShortcut, resetShortcuts } = useShortcuts()

const recordingId = ref<ShortcutActionId | null>(null)
const errorText = ref('')

function stopRecording(): void {
  if (recordingId.value !== null && typeof window !== 'undefined') {
    window.removeEventListener('keydown', onRecordKeydown, true)
  }
  recordingId.value = null
}

function onRecordKeydown(event: KeyboardEvent): void {
  const targetId = recordingId.value
  if (!targetId) return

  event.preventDefault()
  event.stopPropagation()

  if (event.key === 'Escape') {
    errorText.value = ''
    stopRecording()
    return
  }

  if (event.metaKey) {
    errorText.value = '纯 Windows 快捷键不支持 Win 键，请使用 Ctrl / Alt / Shift 组合。'
    return
  }

  const combo = formatKeyEvent(event)
  if (!combo) return

  const result = setShortcut(targetId, combo)
  if (!result.ok) {
    errorText.value = result.reason
    return
  }
  errorText.value = ''
  stopRecording()
}

function startRecording(id: ShortcutActionId): void {
  errorText.value = ''
  if (recordingId.value === id) {
    stopRecording()
    return
  }
  stopRecording()
  recordingId.value = id
  if (typeof window !== 'undefined') {
    window.addEventListener('keydown', onRecordKeydown, true)
  }
}

function handleReset(): void {
  stopRecording()
  errorText.value = ''
  resetShortcuts()
}

onBeforeUnmount(() => {
  stopRecording()
})
</script>

<template>
  <div class="shortcut-settings">
    <div v-if="errorText" class="inline-alert inline-alert--error" role="alert">
      <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
      <span class="inline-alert__body">{{ errorText }}</span>
    </div>

    <ul class="shortcut-list" aria-label="Windows 快捷键配置">
      <li v-for="item in definitions" :key="item.id" class="shortcut-row">
        <div class="min-w-0">
          <p class="shortcut-row__label">{{ item.label }}</p>
        </div>
        <button
          type="button"
          class="shortcut-pill"
          :class="{ 'is-recording': recordingId === item.id }"
          :aria-pressed="recordingId === item.id"
          :data-action="item.id"
          @click="startRecording(item.id)"
        >
          <template v-if="recordingId === item.id">按下组合键… (Esc 取消)</template>
          <template v-else>{{ shortcuts[item.id] }}</template>
        </button>
      </li>
    </ul>

    <div class="shortcut-foot">
      <span class="shortcut-foot__hint"
        >仅支持 Windows 键位（Ctrl / Alt / Shift），自动避让输入框打字。</span
      >
      <button
        type="button"
        class="btn btn-secondary btn-sm"
        :disabled="!isCustom"
        @click="handleReset"
      >
        <RotateCcw :size="13" :stroke-width="1.75" aria-hidden="true" />
        恢复默认
      </button>
    </div>
  </div>
</template>

<style scoped>
.shortcut-settings {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.shortcut-list {
  display: flex;
  flex-direction: column;
}

.shortcut-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 11px 0;
  border-bottom: 1px solid var(--border-subtle);
}

.shortcut-row:first-child {
  border-top: 1px solid var(--border-subtle);
}

.shortcut-row__label {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 500;
}

.shortcut-pill {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  min-width: 104px;
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-primary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 12px;
  font-weight: 600;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease,
    color 0.14s ease;
}

.shortcut-pill:hover {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
}

.shortcut-pill.is-recording {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.shortcut-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 4px;
}

.shortcut-foot__hint {
  color: var(--text-muted);
  font-size: 12px;
}
</style>
