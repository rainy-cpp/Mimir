<script setup lang="ts">
/**
 * 设置 · 核心插件（仿 Obsidian Core Plugins）：
 * 按需开关 Mimir 内置模块，打造极简或全功能的个人雅思学习工作台。
 */
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { CORE_PLUGIN_LIST, usePluginsStore, type CorePluginId } from '@/stores/plugins'

const plugins = usePluginsStore()

function onToggle(id: CorePluginId, val: boolean): void {
  plugins.setCoreEnabled(id, val)
}
</script>

<template>
  <div class="core-plugins">
    <p class="cp-intro">
      像 Obsidian 一样按需启用或隐藏核心功能模块。停用模块不会删除任何学习数据，随时可重新开启。
    </p>

    <div class="cp-list">
      <div v-for="item in CORE_PLUGIN_LIST" :key="item.id" class="cp-row">
        <div class="cp-row__text">
          <strong>{{ item.name }}</strong>
          <span>{{ item.desc }}</span>
        </div>
        <ToggleSwitch
          :model-value="plugins.isCoreEnabled(item.id)"
          :label="`启用${item.name}`"
          @update:model-value="onToggle(item.id, $event)"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.core-plugins {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.cp-intro {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.cp-list {
  display: flex;
  flex-direction: column;
}

.cp-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 13px 0;
  border-top: 1px solid var(--border-subtle);
}

.cp-row__text {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.cp-row__text strong {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-primary);
}

.cp-row__text span {
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.5;
}
</style>
