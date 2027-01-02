<script setup lang="ts">
import type { Component } from 'vue'
import { LoaderCircle, TriangleAlert } from 'lucide-vue-next'
import BaseModal from './BaseModal.vue'

const props = withDefaults(
  defineProps<{
    open: boolean
    title: string
    description: string
    confirmLabel?: string
    cancelLabel?: string
    loading?: boolean
    error?: string | null
    tone?: 'danger' | 'default'
    icon?: Component
  }>(),
  {
    confirmLabel: '确认',
    cancelLabel: '取消',
    loading: false,
    error: null,
    tone: 'danger',
    icon: undefined,
  },
)

const emit = defineEmits<{
  confirm: []
  cancel: []
  'update:open': [value: boolean]
}>()

function close(): void {
  if (props.loading) return
  emit('update:open', false)
  emit('cancel')
}

function confirm(): void {
  if (props.loading) return
  emit('confirm')
}
</script>

<template>
  <BaseModal :open="open" :title="title" size="sm" :close-disabled="loading" @close="close">
    <div class="confirm-body">
      <div class="confirm-icon" :class="`confirm-icon--${tone}`">
        <component :is="icon ?? TriangleAlert" :size="18" :stroke-width="1.75" aria-hidden="true" />
      </div>
      <div class="min-w-0 flex-1">
        <p class="confirm-text text-pretty">{{ description }}</p>
        <slot />
      </div>
    </div>
    <p v-if="error" class="confirm-error" role="alert">{{ error }}</p>
    <template #footer>
      <button type="button" class="btn btn-secondary btn-sm" :disabled="loading" @click="close">
        {{ cancelLabel }}
      </button>
      <button
        type="button"
        class="btn btn-sm"
        :class="tone === 'danger' ? 'btn-danger' : 'btn-primary'"
        :disabled="loading"
        @click="confirm"
      >
        <LoaderCircle v-if="loading" :size="14" class="animate-spin" aria-hidden="true" />
        {{ loading ? '处理中…' : confirmLabel }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.confirm-body {
  display: flex;
  align-items: flex-start;
  gap: 12px;
}

.confirm-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  border-radius: 12px;
  background: rgba(244, 63, 94, 0.1);
  color: #e11d48;
}

.confirm-icon--default {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.confirm-text {
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.65;
}

.confirm-error {
  margin-top: 12px;
  border-radius: 12px;
  background: rgba(244, 63, 94, 0.1);
  padding: 9px 12px;
  color: #be123c;
  font-size: 12.5px;
  line-height: 1.55;
}

.dark .confirm-error {
  color: #fda4af;
}
</style>
