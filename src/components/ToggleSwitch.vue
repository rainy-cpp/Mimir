<script setup lang="ts">
import { LoaderCircle } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    modelValue: boolean
    label: string
    disabled?: boolean
    loading?: boolean
    tone?: 'default' | 'light'
  }>(),
  { disabled: false, loading: false, tone: 'default' },
)

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
}>()

function toggle(): void {
  if (props.disabled || props.loading) return
  emit('update:modelValue', !props.modelValue)
}
</script>

<template>
  <button
    type="button"
    class="toggle-switch"
    :class="[`toggle-switch--${tone}`, { 'is-on': modelValue }]"
    role="switch"
    :aria-checked="modelValue"
    :aria-label="label"
    :aria-busy="loading || undefined"
    :disabled="disabled || loading"
    @click="toggle"
  >
    <span class="toggle-switch__thumb">
      <LoaderCircle v-if="loading" :size="10" class="animate-spin" aria-hidden="true" />
    </span>
  </button>
</template>

<style scoped>
.toggle-switch {
  position: relative;
  display: inline-flex;
  flex: none;
  align-items: center;
  width: 40px;
  height: 22px;
  padding: 2px;
  border-radius: var(--ui-radius-pill);
  background: var(--ui-border-strong);
  transition:
    background-color var(--ui-duration-fast) var(--ui-ease-standard),
    opacity var(--ui-duration-fast) var(--ui-ease-standard),
    transform var(--ui-duration-fast) var(--ui-ease-emphasized);
}

.toggle-switch:active:not(:disabled) {
  transform: scale(0.95);
}

.dark .toggle-switch {
  background: var(--ui-border-strong);
}

.toggle-switch::before {
  content: '';
  position: absolute;
  inset: -10px -8px;
  border-radius: var(--ui-radius-pill);
}

.toggle-switch__thumb {
  display: grid;
  place-items: center;
  width: 18px;
  height: 18px;
  border-radius: var(--ui-radius-pill);
  background: #ffffff;
  color: #1f1f1f;
  transition: transform var(--ui-duration-normal) var(--ui-ease-emphasized);
}

.toggle-switch.is-on {
  background: var(--accent);
}

.dark .toggle-switch.is-on {
  background: var(--accent);
}

.toggle-switch.is-on .toggle-switch__thumb {
  transform: translateX(18px);
}

.dark .toggle-switch.is-on .toggle-switch__thumb {
  background: var(--ui-accent-on-solid);
  color: var(--accent);
}

.toggle-switch--light {
  background: rgba(255, 255, 255, 0.22);
}

.toggle-switch--light.is-on {
  background: #ffffff;
}

.toggle-switch--light.is-on .toggle-switch__thumb {
  background: #18181b;
  color: #ffffff;
}

.toggle-switch:disabled {
  opacity: 0.45;
}
</style>
