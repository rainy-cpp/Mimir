<script setup lang="ts">
import { CheckCircle2, Info, TriangleAlert, X } from 'lucide-vue-next'
import { useAppStore, type ToastKind } from '@/stores/app'

const app = useAppStore()

const ICONS = {
  success: CheckCircle2,
  error: TriangleAlert,
  info: Info,
} satisfies Record<ToastKind, unknown>
</script>

<template>
  <Teleport to="body">
    <div class="toast-viewport" aria-live="polite" aria-atomic="false">
      <TransitionGroup name="toast" tag="div" class="toast-stack">
        <div
          v-for="toast in app.toasts"
          :key="toast.id"
          class="toast"
          :class="`toast--${toast.kind}`"
        >
          <span class="toast__icon">
            <component :is="ICONS[toast.kind]" :size="16" :stroke-width="1.75" aria-hidden="true" />
          </span>
          <p class="toast__message">{{ toast.message }}</p>
          <button
            type="button"
            class="toast__close"
            aria-label="关闭提示"
            title="关闭提示"
            @click="app.dismissToast(toast.id)"
          >
            <X :size="14" :stroke-width="1.75" aria-hidden="true" />
          </button>
        </div>
      </TransitionGroup>
    </div>
  </Teleport>
</template>

<style>
.toast-viewport {
  position: fixed;
  top: calc(12px + env(safe-area-inset-top));
  left: 12px;
  right: 12px;
  z-index: 95;
  display: flex;
  justify-content: center;
  pointer-events: none;
}

.toast-stack {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  max-width: 360px;
}

.toast {
  position: relative;
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 10px 10px 10px 14px;
  border-radius: var(--ui-radius-pill);
  background: #1f1f1f;
  color: #f8f9fa;
  border: 1px solid rgba(255, 255, 255, 0.1);
  pointer-events: auto;
}

.dark .toast {
  background: var(--ui-bg-container-high);
  color: var(--ui-text-primary);
  border-color: var(--ui-border-subtle);
}

.toast__icon {
  display: inline-flex;
  flex: none;
  color: #34d399;
}

.toast--error .toast__icon {
  color: #fb7185;
}

.toast--info .toast__icon {
  color: #a1a1aa;
}

.toast__message {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

.toast__close {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 999px;
  color: #a1a1aa;
  transition:
    background-color 0.15s ease,
    color 0.15s ease;
}

.toast__close:hover {
  background: rgba(255, 255, 255, 0.1);
  color: #fafafa;
}

.toast-enter-active,
.toast-leave-active {
  transition:
    opacity var(--ui-duration-fast) var(--ui-ease-standard),
    transform var(--ui-duration-normal) var(--ui-ease-emphasized);
}

.toast-enter-from,
.toast-leave-to {
  opacity: 0;
  transform: translateY(-6px) scale(0.98);
}

@media (min-width: 768px) {
  .toast-viewport {
    top: auto;
    left: auto;
    right: 20px;
    bottom: 20px;
    justify-content: flex-end;
  }
  .toast-stack {
    width: 340px;
  }
  .toast-enter-from,
  .toast-leave-to {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}
</style>
