<script setup lang="ts">
import { computed } from 'vue'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { MAIN_ROUTES, isRouteActive, type RouteMeta, type RouteName } from '@/router'
import { useAppStore } from '@/stores/app'
import { usePluginsStore } from '@/stores/plugins'

const app = useAppStore()
const pluginsStore = usePluginsStore()
const settingsModal = useSettingsModal()
const navRoutes = computed(() =>
  MAIN_ROUTES.filter((route) => route.name !== 'ai-cli' && pluginsStore.isRouteEnabled(route.name)),
)
const dueCount = computed(() => app.overview?.dueCount ?? 0)
const badgeText = computed(() => (dueCount.value > 99 ? '99+' : String(dueCount.value)))

function go(route: RouteName): void {
  settingsModal.closeSettingsModal()
  app.navigate(route)
}

function isActive(route: RouteMeta): boolean {
  return !settingsModal.open.value && isRouteActive(route.name, app.route)
}

function shortLabel(route: RouteMeta): string {
  if (route.name === 'plan') return '计划'
  if (route.name === 'ai-cli') return 'Copilot'
  return route.label
}

function ariaLabel(route: RouteMeta): string {
  if (route.name === 'plan') {
    return dueCount.value > 0 ? `学习计划，今日复习 ${dueCount.value} 张到期` : '学习计划'
  }
  return route.label
}
</script>

<template>
  <nav class="mobile-nav" aria-label="移动端主导航">
    <div class="mobile-nav__pill">
      <a
        v-for="route in navRoutes"
        :key="route.name"
        :href="route.hash"
        class="mobile-nav__item ui-interactive"
        :class="{ 'is-active': isActive(route) }"
        :aria-current="isActive(route) ? 'page' : undefined"
        :aria-label="ariaLabel(route)"
        @click.prevent="go(route.name)"
      >
        <span class="mobile-nav__icon-wrap">
          <component :is="route.icon" :size="17" :stroke-width="1.75" aria-hidden="true" />
          <span
            v-if="route.name === 'plan' && dueCount > 0"
            class="mobile-nav__badge tabular-nums"
            aria-hidden="true"
          >
            {{ badgeText }}
          </span>
        </span>
        <span class="mobile-nav__label">{{ shortLabel(route) }}</span>
      </a>
    </div>
  </nav>
</template>

<style scoped>
.mobile-nav {
  position: fixed;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 40;
  display: flex;
  justify-content: center;
  padding: 0 12px calc(12px + env(safe-area-inset-bottom));
  pointer-events: none;
}

.mobile-nav__pill {
  display: grid;
  grid-template-columns: repeat(8, minmax(0, 1fr));
  gap: 2px;
  width: 100%;
  max-width: 560px;
  padding: 4px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--ui-bg-container-high);
  pointer-events: auto;
}

.mobile-nav__item {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-width: 0;
  min-height: 46px;
  padding: 4px 2px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-muted);
}

.mobile-nav__item.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.mobile-nav__icon-wrap {
  position: relative;
  display: grid;
  place-items: center;
}

.mobile-nav__label {
  font-size: 10px;
  font-weight: 600;
  line-height: 1.15;
  white-space: nowrap;
}

.mobile-nav__badge {
  position: absolute;
  top: -5px;
  right: -13px;
  display: grid;
  place-items: center;
  min-width: 15px;
  height: 15px;
  padding: 0 4px;
  border-radius: 999px;
  background: #e11d48;
  color: #ffffff;
  font-size: 9px;
  font-weight: 700;
  line-height: 1;
}

@media (min-width: 900px) {
  .mobile-nav {
    display: none;
  }
}
</style>
