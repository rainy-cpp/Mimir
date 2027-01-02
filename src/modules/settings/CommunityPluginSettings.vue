<script setup lang="ts">
/**
 * 设置 · 第三方插件（仿 Obsidian Community Plugins）：
 * - 安全模式开关（默认开启，仅加载 CSS 主题/样式插件；关闭后允许运行 main.js 扩展脚本）；
 * - 支持从本地文件夹导入含 manifest.json 的 DIY 插件、一键生成示例模板、热重载/启停/卸载。
 */
import { onMounted, ref } from 'vue'
import {
  FolderPlus,
  LoaderCircle,
  Puzzle,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
} from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { pickPluginFolder } from '@/api/dialog'
import { usePluginsStore } from '@/stores/plugins'

const plugins = usePluginsStore()
const showGuide = ref(false)

async function handleInstallFolder(): Promise<void> {
  const dir = await pickPluginFolder()
  if (!dir) return
  await plugins.installFromFolder(dir)
}

onMounted(() => {
  void plugins.loadInstalled(true)
})
</script>

<template>
  <div class="comm-plugins">
    <!-- 安全模式卡片 -->
    <section class="safe-card" :class="{ 'is-unsafe': !plugins.safeMode }">
      <div class="safe-card__left">
        <ShieldCheck v-if="plugins.safeMode" :size="18" class="safe-icon" />
        <ShieldAlert v-else :size="18" class="unsafe-icon" />
        <div>
          <strong>安全模式（Restricted Mode）</strong>
          <p>
            {{
              plugins.safeMode
                ? '已开启：仅允许 CSS 样式/主题插件生效，拦截所有第三方 JS 脚本。'
                : '已关闭：允许已启用的本地插件执行 main.js 扩展脚本，请只安装信任的插件。'
            }}
          </p>
        </div>
      </div>
      <ToggleSwitch
        :model-value="plugins.safeMode"
        label="插件安全模式"
        @update:model-value="plugins.setSafeMode($event)"
      />
    </section>

    <!-- 工具栏 -->
    <div class="cp-toolbar">
      <div class="cp-toolbar__actions">
        <button type="button" class="btn btn-primary btn-sm" @click="handleInstallFolder">
          <FolderPlus :size="14" />
          导入本地插件
        </button>
        <button type="button" class="btn btn-secondary btn-sm" @click="plugins.generateSample()">
          <Sparkles :size="14" />
          生成示例 DIY 插件
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          :disabled="plugins.loading"
          @click="plugins.loadInstalled(true)"
        >
          <LoaderCircle v-if="plugins.loading" :size="14" class="spin" />
          <RefreshCw v-else :size="14" />
          刷新
        </button>
      </div>
      <button type="button" class="guide-link" @click="showGuide = !showGuide">
        {{ showGuide ? '收起开发规范' : '如何制作自己的 DIY 插件？' }}
      </button>
    </div>

    <p v-if="plugins.pluginsDir" class="dir-line">
      本地插件目录：<code>{{ plugins.pluginsDir }}</code>
    </p>

    <!-- 插件开发规范速览 -->
    <section v-if="showGuide" class="guide-box">
      <p>
        在任意文件夹中放入 <code>manifest.json</code> + 可选 <code>styles.css</code> /
        <code>main.js</code>，点「导入本地插件」即可安装：
      </p>
      <pre>
{
  "id": "my-theme-pack",
  "name": "我的 DIY 主题",
  "version": "1.0.0",
  "author": "Me",
  "description": "自定义配色与快捷增强",
  "styles": "styles.css",
  "main": "main.js"
}</pre>
      <p>
        <code>main.js</code> 会收到沙箱化的 <code>api</code> 对象：
        <code>api.toast(kind, msg)</code>、<code>api.navigate(route)</code>、
        <code>api.injectCss(css)</code>、<code>api.onUnload(fn)</code>。
      </p>
    </section>

    <!-- 已安装插件列表 -->
    <div v-if="plugins.installed.length === 0" class="empty-box">
      <Puzzle :size="22" />
      <p>还没有安装第三方插件。点击「生成示例 DIY 插件」可立即体验热插拔样式与脚本扩展。</p>
    </div>

    <div v-else class="plugin-list">
      <article v-for="p in plugins.installed" :key="p.id" class="plugin-card">
        <div class="plugin-card__main">
          <div class="plugin-card__title">
            <strong>{{ p.name }}</strong>
            <span class="ver tabular-nums">v{{ p.version }}</span>
            <span v-if="p.hasCss" class="badge">CSS</span>
            <span v-if="p.hasScript" class="badge badge--js">
              JS{{ plugins.safeMode ? ' (安全模式已拦截)' : '' }}
            </span>
          </div>
          <p v-if="p.description" class="plugin-card__desc">{{ p.description }}</p>
          <span class="plugin-card__meta">
            ID: <code>{{ p.id }}</code>
            <template v-if="p.author"> · 作者 {{ p.author }}</template>
          </span>
        </div>

        <div class="plugin-card__ops">
          <ToggleSwitch
            :model-value="p.enabled"
            :disabled="plugins.busyId === p.id"
            :label="`启用 ${p.name}`"
            @update:model-value="plugins.toggleInstalled(p.id, $event)"
          />
          <button
            type="button"
            class="del-btn"
            :disabled="plugins.busyId === p.id"
            title="卸载插件"
            @click="plugins.removeInstalled(p.id)"
          >
            <Trash2 :size="14" />
          </button>
        </div>
      </article>
    </div>
  </div>
</template>

<style scoped>
.comm-plugins {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.safe-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 13px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
}

.safe-card.is-unsafe {
  border-color: rgba(245, 158, 11, 0.45);
  background: rgba(245, 158, 11, 0.08);
}

.safe-card__left {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.safe-icon {
  color: #059669;
  flex: none;
  margin-top: 2px;
}

.unsafe-icon {
  color: #d97706;
  flex: none;
  margin-top: 2px;
}

.safe-card strong {
  display: block;
  font-size: 13px;
}

.safe-card p {
  margin: 3px 0 0;
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.5;
}

.cp-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.cp-toolbar__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.guide-link {
  font-size: 12px;
  color: var(--accent);
  font-weight: 600;
}

.dir-line {
  margin: 0;
  font-size: 11.5px;
  color: var(--text-muted);
}

.dir-line code {
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  word-break: break-all;
}

.guide-box {
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.6;
}

.guide-box pre {
  margin: 8px 0;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--bg-canvas);
  font-size: 11.5px;
  overflow-x: auto;
}

.empty-box {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 32px 16px;
  border: 1px dashed var(--border-subtle);
  border-radius: 14px;
  color: var(--text-muted);
  text-align: center;
  font-size: 12.5px;
}

.plugin-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.plugin-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-canvas);
}

.plugin-card__main {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.plugin-card__title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  font-size: 13.5px;
}

.ver {
  font-size: 11px;
  color: var(--text-muted);
}

.badge {
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 700;
}

.badge--js {
  background: rgba(245, 158, 11, 0.14);
  color: #b45309;
}

.plugin-card__desc {
  margin: 0;
  font-size: 12px;
  color: var(--text-secondary);
}

.plugin-card__meta {
  font-size: 11px;
  color: var(--text-muted);
}

.plugin-card__ops {
  display: flex;
  align-items: center;
  gap: 10px;
  flex: none;
}

.del-btn {
  padding: 6px;
  border-radius: 8px;
  color: var(--text-muted);
}

.del-btn:hover:not(:disabled) {
  background: rgba(225, 29, 72, 0.12);
  color: #e11d48;
}

.spin {
  animation: spin 0.9s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
