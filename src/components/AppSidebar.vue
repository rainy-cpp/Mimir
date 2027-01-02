<script setup lang="ts">
import { computed } from 'vue'
import { BarChart3, Moon, Settings, Sun } from 'lucide-vue-next'
import BrandMark from './BrandMark.vue'
import { useAnalyticsModal } from '@/composables/useAnalyticsModal'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { useTheme } from '@/composables/useTheme'
import { MAIN_ROUTES, isRouteActive, type RouteName } from '@/router'
import { useAppStore } from '@/stores/app'
import { usePluginsStore } from '@/stores/plugins'
import { APP_NAME, APP_VERSION_SHORT } from '@/utils/appInfo'

const app = useAppStore()
const pluginsStore = usePluginsStore()
const settingsModal = useSettingsModal()
const analyticsModal = useAnalyticsModal()
const { isDark, toggleTheme } = useTheme()

const navRoutes = computed(() =>
  MAIN_ROUTES.filter((route) => route.name !== 'ai-cli' && pluginsStore.isRouteEnabled(route.name)),
)

const dueCount = computed(() => app.overview?.dueCount ?? 0)
const badgeText = computed(() => (dueCount.value > 99 ? '99+' : String(dueCount.value)))
const streakDays = computed(() => app.overview?.streakDays ?? 0)
const todayCount = computed(
  () => (app.overview?.todayDictations ?? 0) + (app.overview?.todayReviews ?? 0),
)

function go(route: RouteName): void {
  settingsModal.closeSettingsModal()
  analyticsModal.closeAnalyticsModal()
  app.navigate(route)
}

function openAnalytics(): void {
  settingsModal.closeSettingsModal()
  analyticsModal.openAnalyticsModal('overview')
}

function openSettings(): void {
  analyticsModal.closeAnalyticsModal()
  settingsModal.openSettingsModal('general')
}
</script>

<template>
  <aside class="app-sidebar" :aria-label="`${APP_NAME} 侧栏`">
    <div class="side-inner scroll-soft">
      <div class="side-brand-row">
        <a
          href="#/listening"
          class="side-brand"
          :aria-label="`${APP_NAME} 精听`"
          @click.prevent="go('listening')"
        >
          <BrandMark :size="26" />
          <span class="side-brand__word">{{ APP_NAME }}</span>
        </a>
      </div>

      <nav class="side-nav" aria-label="主导航">
        <a
          v-for="route in navRoutes"
          :key="route.name"
          :href="route.hash"
          class="side-link ui-interactive"
          :class="{
            'is-active': !settingsModal.open.value && isRouteActive(route.name, app.route),
          }"
          :aria-current="
            !settingsModal.open.value && isRouteActive(route.name, app.route) ? 'page' : undefined
          "
          :title="route.label"
          @click.prevent="go(route.name)"
        >
          <component
            :is="route.icon"
            :size="17"
            :stroke-width="1.75"
            class="side-link__icon"
            aria-hidden="true"
          />
          <span class="side-link__label">{{ route.label }}</span>
          <template v-if="route.name === 'plan' && dueCount > 0">
            <span class="sr-only">，{{ dueCount }} 张到期</span>
            <span class="side-badge tabular-nums" aria-hidden="true">{{ badgeText }}</span>
          </template>
        </a>
      </nav>

      <div class="side-spacer"></div>

      <div v-if="app.overview" class="side-meta" aria-label="今日学习状态">
        <span class="side-meta__item tabular-nums">今日 {{ todayCount }}</span>
        <span class="side-meta__sep" aria-hidden="true">·</span>
        <span class="side-meta__item tabular-nums">连续 {{ streakDays }} 天</span>
      </div>

      <div class="side-footer">
        <span class="side-version tabular-nums">{{ APP_VERSION_SHORT }}</span>
        <div class="side-footer__actions">
          <button
            type="button"
            class="side-icon-btn ui-interactive"
            :class="{ 'is-active': analyticsModal.open.value }"
            aria-label="打开学习统计"
            title="学习统计"
            @click="openAnalytics"
          >
            <BarChart3 :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="side-icon-btn ui-interactive"
            :aria-label="isDark ? '切换到浅色模式' : '切换到深色模式'"
            :title="isDark ? '浅色模式' : '深色模式'"
            @click="toggleTheme"
          >
            <Sun v-if="isDark" :size="16" :stroke-width="1.75" aria-hidden="true" />
            <Moon v-else :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="side-icon-btn ui-interactive"
            :class="{ 'is-active': settingsModal.open.value }"
            aria-label="打开设置"
            title="设置（Ctrl+,）"
            @click="openSettings"
          >
            <Settings :size="16" :stroke-width="1.75" aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>
  </aside>
</template>

<style scoped>
.app-sidebar {
  position: relative;
  display: none;
  flex: 0 0 220px;
  width: 220px;
  height: 100%;
  background: var(--bg-sidebar);
  border-right: 1px solid var(--border-subtle);
  color: var(--text-primary);
}

.side-inner {
  display: flex;
  flex-direction: column;
  height: 100%;
  padding: 14px 12px 12px;
  overflow-y: auto;
  scrollbar-width: none;
}

.side-inner::-webkit-scrollbar {
  display: none;
}

.side-brand-row {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 2px 4px 16px;
}

.side-brand {
  display: inline-flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
  border-radius: 10px;
}

.side-brand__word {
  color: var(--text-primary);
  font-size: 15.5px;
  font-weight: 700;
  letter-spacing: -0.025em;
  line-height: 1;
}

.side-nav {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 3px;
}

.side-link {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 38px;
  padding: 8px 14px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-secondary);
  font-size: 13.5px;
  font-weight: 500;
}

.side-link:hover {
  color: var(--text-primary);
}

.side-link.is-active {
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
  font-weight: 600;
}

.side-link__icon {
  flex: none;
  color: var(--text-muted);
  transition: color var(--ui-duration-fast) var(--ui-ease-standard);
}

.side-link:hover .side-link__icon {
  color: var(--text-primary);
}

.side-link.is-active .side-link__icon {
  color: var(--accent);
}

.side-link__label {
  flex: 1 1 auto;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.side-link__kbd {
  flex: none;
  height: 18px;
  font-size: 10px;
}

.side-badge {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 18px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--accent);
  color: var(--accent-solid-fg);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
}

.side-spacer {
  flex: 1 1 auto;
  min-height: 12px;
}

.side-meta {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
  padding: 0 10px 10px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.side-meta__sep {
  opacity: 0.45;
}

.side-footer {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 4px 0 10px;
  border-top: 1px solid var(--border-subtle);
}

.side-version {
  color: var(--text-faint);
  font-size: 11px;
}

.side-footer__actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.side-icon-btn {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-muted);
}

.side-icon-btn:hover {
  color: var(--text-primary);
}

.side-icon-btn.is-active {
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
}

@media (min-width: 900px) {
  .app-sidebar {
    display: block;
  }
}

@media (max-height: 620px) {
  .side-meta {
    display: none;
  }
}
</style>
