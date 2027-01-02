<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, useId, watch } from 'vue'
import { X } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    open: boolean
    title: string
    eyebrow?: string
    description?: string
    size?: 'sm' | 'md' | 'lg'
    closeDisabled?: boolean
  }>(),
  { eyebrow: '', description: '', size: 'md', closeDisabled: false },
)

const emit = defineEmits<{ close: [] }>()

const panelRef = ref<HTMLElement | null>(null)
const uid = useId()
const titleId = `modal-title-${uid}`
const descId = `modal-desc-${uid}`

let engaged = false
let previousFocus: HTMLElement | null = null

let bodyLockCount = 0
function lockBody(): void {
  if (typeof document === 'undefined') return
  bodyLockCount += 1
  document.body.classList.add('modal-open')
}
function unlockBody(): void {
  if (typeof document === 'undefined') return
  bodyLockCount = Math.max(0, bodyLockCount - 1)
  if (bodyLockCount === 0) document.body.classList.remove('modal-open')
}

function focusableIn(panel: HTMLElement): HTMLElement[] {
  const nodes = panel.querySelectorAll<HTMLElement>(
    'a[href], button, input, select, textarea, [tabindex]:not([tabindex="-1"])',
  )
  return Array.from(nodes).filter(
    (node) =>
      !node.hasAttribute('disabled') &&
      node.getAttribute('aria-hidden') !== 'true' &&
      node.tabIndex >= 0,
  )
}

function onKeydown(event: KeyboardEvent): void {
  if (!props.open) return
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    if (props.closeDisabled) return
    emit('close')
    return
  }
  if (event.key !== 'Tab') return
  const panel = panelRef.value
  if (!panel) return
  const items = focusableIn(panel)
  if (items.length === 0) {
    event.preventDefault()
    panel.focus()
    return
  }
  const first = items[0]!
  const last = items[items.length - 1]!
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null
  if (!active || !panel.contains(active)) {
    event.preventDefault()
    ;(event.shiftKey ? last : first).focus()
    return
  }
  if (event.shiftKey && (active === first || active === panel)) {
    event.preventDefault()
    last.focus()
  } else if (!event.shiftKey && active === last) {
    event.preventDefault()
    first.focus()
  }
}

async function activate(): Promise<void> {
  if (engaged) return
  engaged = true
  previousFocus =
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  lockBody()
  if (typeof window !== 'undefined') window.addEventListener('keydown', onKeydown, true)
  await nextTick()
  const panel = panelRef.value
  if (!panel) return
  const autofocus = panel.querySelector<HTMLElement>('[data-autofocus]')
  if (autofocus) autofocus.focus()
  else panel.focus()
}

function deactivate(): void {
  if (!engaged) return
  engaged = false
  if (typeof window !== 'undefined') window.removeEventListener('keydown', onKeydown, true)
  unlockBody()
  const target = previousFocus
  previousFocus = null
  void nextTick(() => {
    if (target && document.contains(target)) target.focus()
  })
}

watch(
  () => props.open,
  (open) => {
    if (open) void activate()
    else deactivate()
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  deactivate()
})

function requestClose(): void {
  if (props.closeDisabled) return
  emit('close')
}
</script>

<template>
  <Teleport to="body">
    <Transition name="modal">
      <div v-if="open" class="modal-layer">
        <div class="modal-backdrop" aria-hidden="true" @click="requestClose"></div>
        <div class="modal-scroll" @click.self="requestClose">
          <section
            ref="panelRef"
            class="modal-panel"
            :class="`modal-panel--${size}`"
            role="dialog"
            aria-modal="true"
            :aria-labelledby="titleId"
            :aria-describedby="description ? descId : undefined"
            tabindex="-1"
            data-testid="modal-panel"
          >
            <header class="modal-head">
              <div class="min-w-0">
                <h2 :id="titleId" class="modal-title break-anywhere">{{ title }}</h2>
                <p v-if="description" :id="descId" class="modal-desc text-pretty">
                  {{ description }}
                </p>
              </div>
              <button
                type="button"
                class="modal-close ui-interactive"
                aria-label="关闭弹窗"
                title="关闭（Esc）"
                :disabled="closeDisabled"
                @click="requestClose"
              >
                <X :size="17" :stroke-width="1.75" aria-hidden="true" />
              </button>
            </header>
            <div class="modal-body scroll-soft">
              <slot />
            </div>
            <footer v-if="$slots.footer" class="modal-foot">
              <slot name="footer" />
            </footer>
          </section>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style>
.modal-layer {
  position: fixed;
  inset: 0;
  z-index: 80;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.modal-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
}

.dark .modal-backdrop {
  background: rgba(0, 0, 0, 0.62);
}

.modal-scroll {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: flex-end;
  justify-content: center;
  min-height: 100%;
  width: 100%;
}

.modal-panel {
  position: relative;
  display: flex;
  flex-direction: column;
  width: 100%;
  max-height: 90dvh;
  overflow: hidden;
  background: var(--bg-canvas);
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-xl) var(--ui-radius-xl) 0 0;
  outline: none;
}

.modal-panel--sm {
  max-width: 420px;
}
.modal-panel--md {
  max-width: 480px;
}
.modal-panel--lg {
  max-width: 600px;
}

.modal-head {
  position: relative;
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 20px 22px 14px;
  border-bottom: 1px solid var(--border-subtle);
}

.modal-title {
  color: var(--text-primary);
  font-size: 16px;
  font-weight: 600;
  line-height: 1.3;
  letter-spacing: -0.015em;
}

.modal-desc {
  margin-top: 4px;
  color: var(--text-muted);
  font-size: 12.5px;
  line-height: 1.55;
}

.modal-close {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  margin: -4px -6px 0 0;
  border-radius: var(--ui-radius-pill);
  color: var(--text-muted);
}

.modal-close:hover:not(:disabled) {
  color: var(--text-primary);
}

.modal-close:disabled {
  opacity: 0.4;
}

.modal-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 18px 22px 20px;
}

.modal-foot {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 14px 22px calc(16px + env(safe-area-inset-bottom));
  border-top: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.modal-enter-active,
.modal-leave-active {
  transition: opacity var(--ui-duration-fast) var(--ui-ease-standard);
}

.modal-enter-active .modal-panel,
.modal-leave-active .modal-panel {
  transition:
    transform var(--ui-duration-normal) var(--ui-ease-emphasized),
    opacity var(--ui-duration-fast) var(--ui-ease-standard);
}

.modal-enter-from,
.modal-leave-to {
  opacity: 0;
}

.modal-enter-from .modal-panel,
.modal-leave-to .modal-panel {
  opacity: 0;
  transform: translateY(12px) scale(0.99);
}

@media (min-width: 640px) {
  .modal-scroll {
    align-items: center;
    padding: 24px 20px;
  }
  .modal-panel {
    max-height: calc(100dvh - 48px);
    border-radius: 16px;
  }
  .modal-foot {
    padding: 14px 22px;
  }
  .modal-enter-from .modal-panel,
  .modal-leave-to .modal-panel {
    transform: translateY(8px) scale(0.985);
  }
}

@media (max-width: 639px) {
  .modal-head {
    padding: 18px 18px 12px;
  }
  .modal-close {
    width: 38px;
    height: 38px;
    margin: -6px -6px 0 0;
  }
  .modal-body {
    padding: 16px 18px 18px;
  }
  .modal-foot {
    padding: 12px 18px calc(14px + env(safe-area-inset-bottom));
  }
}
</style>
