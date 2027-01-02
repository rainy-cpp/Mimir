<script setup lang="ts">
import type { Component } from 'vue'
import { AlertCircle, Inbox } from 'lucide-vue-next'

withDefaults(
  defineProps<{
    tone?: 'empty' | 'error' | 'info'
    title: string
    description?: string
    icon?: Component
    compact?: boolean
  }>(),
  { tone: 'empty', description: '', icon: undefined, compact: false },
)
</script>

<template>
  <section
    class="state-panel paper-card"
    :class="[`state-panel--${tone}`, { 'state-panel--compact': compact }]"
    :role="tone === 'error' ? 'alert' : undefined"
  >
    <div class="state-panel__art">
      <slot name="art">
        <div class="state-panel__icon">
          <component
            :is="icon ?? (tone === 'error' ? AlertCircle : Inbox)"
            :size="22"
            :stroke-width="1.75"
            aria-hidden="true"
          />
        </div>
      </slot>
    </div>
    <h2 class="state-panel__title">{{ title }}</h2>
    <p v-if="description" class="state-panel__desc text-pretty">{{ description }}</p>
    <div v-if="$slots.default" class="state-panel__actions">
      <slot />
    </div>
    <div v-if="$slots.extra" class="state-panel__extra">
      <slot name="extra" />
    </div>
  </section>
</template>

<style scoped>
.state-panel {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 40px 24px;
  text-align: center;
}

.state-panel--error {
  border-color: rgba(244, 63, 94, 0.25);
}

.state-panel__art {
  margin-bottom: 14px;
}

.state-panel__icon {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border-radius: 14px;
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.state-panel--error .state-panel__icon {
  border-color: rgba(244, 63, 94, 0.2);
  background: rgba(244, 63, 94, 0.08);
  color: #e11d48;
}

.state-panel__title {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 600;
  line-height: 1.35;
  letter-spacing: -0.015em;
}

.state-panel__desc {
  max-width: 32em;
  margin-top: 6px;
  color: var(--text-muted);
  font-size: 13px;
  line-height: 1.65;
}

.state-panel__actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 8px;
  margin-top: 18px;
}

.state-panel__extra {
  margin-top: 16px;
  width: 100%;
  max-width: 440px;
}

.state-panel--compact {
  padding: 28px 20px;
}

.state-panel--compact .state-panel__title {
  font-size: 15px;
}
</style>
