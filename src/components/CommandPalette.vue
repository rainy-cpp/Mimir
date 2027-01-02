<script setup lang="ts">
/**
 * 全局 Copilot（副驾驶）悬浮面板，对标 Claude Code。
 */
import { nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { ArrowRight, X } from 'lucide-vue-next'
import BrandMark from '@/components/BrandMark.vue'
import CoachConsole from '@/modules/ai/CoachConsole.vue'
import { useAiCoachStore } from '@/stores/aiCoach'
import { useAppStore } from '@/stores/app'

const aiCoach = useAiCoachStore()
const app = useAppStore()
const panelRef = ref<HTMLElement | null>(null)

let engaged = false
let previousFocus: HTMLElement | null = null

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

function focusConsole(): void {
  const input = panelRef.value?.querySelector<HTMLTextAreaElement>(
    'textarea[aria-label="向 Copilot 提问"]',
  )
  if (input) {
    input.focus()
    return
  }
  panelRef.value?.focus()
}

function close(): void {
  aiCoach.closePalette()
}

function openFullPage(): void {
  aiCoach.closePalette()
  app.navigate('ai-cli')
}

function onWindowKeydown(event: KeyboardEvent): void {
  if (!aiCoach.paletteOpen || event.defaultPrevented) return
  if (event.key === 'Escape') {
    event.preventDefault()
    close()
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
  if (event.shiftKey && active === first) {
    event.preventDefault()
    last.focus()
  } else if (!event.shiftKey && active === last) {
    event.preventDefault()
    first.focus()
  }
}

function activate(): void {
  if (engaged) return
  engaged = true
  previousFocus =
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  if (typeof document !== 'undefined') document.body.classList.add('modal-open')
  if (typeof window !== 'undefined') window.addEventListener('keydown', onWindowKeydown)
  void nextTick(() => focusConsole())
}

function deactivate(): void {
  if (!engaged) return
  engaged = false
  if (typeof window !== 'undefined') window.removeEventListener('keydown', onWindowKeydown)
  if (typeof document !== 'undefined') document.body.classList.remove('modal-open')
  const target = previousFocus
  previousFocus = null
  void nextTick(() => {
    if (target && document.contains(target)) target.focus()
  })
}

watch(
  () => aiCoach.paletteOpen,
  (open) => {
    if (open) {
      activate()
      void aiCoach.ensureLlmProfiles()
    } else {
      deactivate()
    }
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  deactivate()
})
</script>

<template>
  <Teleport to="body">
    <Transition name="palette">
      <div v-if="aiCoach.paletteOpen" class="command-palette-layer">
        <div class="command-palette__backdrop" aria-hidden="true" @click="close"></div>
        <div class="command-palette__scroll" @click.self="close">
          <section
            ref="panelRef"
            class="command-palette"
            role="dialog"
            aria-modal="true"
            aria-label="AI 对话"
            tabindex="-1"
            data-testid="command-palette"
          >
            <header class="command-palette__head">
              <div class="command-palette__brand">
                <BrandMark :size="20" />
                <h2 class="command-palette__title">Copilot</h2>
                <span class="command-palette__tag">对话</span>
              </div>
              <div class="command-palette__headactions">
                <a
                  href="#/ai-cli"
                  class="command-palette__full ui-interactive"
                  @click.prevent="openFullPage"
                >
                  打开完整页面
                  <ArrowRight :size="12" :stroke-width="1.75" aria-hidden="true" />
                </a>
                <button
                  type="button"
                  class="command-palette__close ui-interactive"
                  aria-label="关闭 Copilot 面板"
                  title="关闭（Esc）"
                  @click="close"
                >
                  <X :size="16" :stroke-width="1.75" aria-hidden="true" />
                </button>
              </div>
            </header>

            <div class="command-palette__body">
              <CoachConsole
                variant="palette"
                :profile="aiCoach.defaultProfile"
                :llm-loading="aiCoach.llmProfilesLoading"
                :llm-error="aiCoach.llmProfilesError"
              />
            </div>

            <footer class="command-palette__foot">
              <p class="command-palette__shortcuts">
                <kbd class="kbd">Esc</kbd> 关闭
                <span aria-hidden="true">·</span>
                <kbd class="kbd">Ctrl</kbd>+<kbd class="kbd">L</kbd>
                随时唤醒
                <span aria-hidden="true">·</span>
                <kbd class="kbd">/</kbd> 指令补全
              </p>
            </footer>
          </section>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.command-palette-layer {
  position: fixed;
  inset: 0;
  z-index: 80;
}

.command-palette__backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
}

:global(.dark) .command-palette__backdrop {
  background: rgba(0, 0, 0, 0.62);
}

.command-palette__scroll {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: clamp(20px, 7vh, 72px) 16px 24px;
  overflow-y: auto;
}

.command-palette {
  position: relative;
  display: flex;
  flex-direction: column;
  width: min(720px, 100%);
  height: min(78dvh, 620px);
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-lg);
  background: var(--bg-canvas);
  color: var(--text-primary);
  outline: none;
}

.command-palette__head {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  height: 50px;
  padding: 0 14px 0 18px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.command-palette__brand {
  display: flex;
  align-items: center;
  gap: 8px;
}

.command-palette__title {
  color: var(--text-primary);
  font-size: 14.5px;
  font-weight: 600;
  letter-spacing: -0.015em;
}

.command-palette__tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.command-palette__headactions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.command-palette__full {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0 10px;
  height: 28px;
  border-radius: 999px;
  color: var(--accent);
  font-size: 12px;
  font-weight: 500;
  transition: background-color 0.14s ease;
}

.command-palette__full:hover {
  background: var(--accent-soft);
}

.command-palette__close {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 999px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.command-palette__close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.command-palette__body {
  display: flex;
  flex: 1 1 0%;
  min-height: 0;
}

.command-palette__foot {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  padding: 8px 18px;
  border-top: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.command-palette__shortcuts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  color: var(--text-muted);
  font-size: 11px;
}

@media (max-width: 639px) {
  .command-palette__scroll {
    padding: 8px;
  }
  .command-palette {
    height: min(88dvh, 760px);
  }
}
</style>

<style>
.palette-enter-active,
.palette-leave-active {
  transition: opacity var(--ui-duration-fast) var(--ui-ease-standard);
}

.palette-enter-active .command-palette,
.palette-leave-active .command-palette {
  transition:
    transform var(--ui-duration-normal) var(--ui-ease-emphasized),
    opacity var(--ui-duration-fast) var(--ui-ease-standard);
}

.palette-enter-from,
.palette-leave-to {
  opacity: 0;
}

.palette-enter-from .command-palette,
.palette-leave-to .command-palette {
  opacity: 0;
  transform: translateY(10px) scale(0.985);
}
</style>
