<script setup lang="ts">
/**
 * 学情诊断（Mimir 2.0 §5.8）可折叠面板：
 * - 四张核心诊断图：题型短板排行、耗时 vs 正确率象限、高频重复划词、严格模考估分趋势；
 * - Copilot 压缩快照（600–1000 token 的 LearnerProfileSnapshot 摘要 + compactJson 原文折叠）；
 * - 按书本 + unit 的错题下钻。
 * 默认折叠，首次展开才请求后端（按需加载）；支持 7 / 30 / 90 天窗口与手动刷新。
 * 数据加载逻辑见 ./useLearnerDiagnostics.ts。
 */
import { onMounted, ref, watch } from 'vue'
import { Activity, ChevronDown, CircleAlert, LoaderCircle } from 'lucide-vue-next'
import DiagnosticsToolbar from './DiagnosticsToolbar.vue'
import LearnerProfileSnapshotPanel from './LearnerProfileSnapshotPanel.vue'
import MockBandTrendCard from './MockBandTrendCard.vue'
import SpeedAccuracyQuadrantCard from './SpeedAccuracyQuadrantCard.vue'
import StubbornWordsCard from './StubbornWordsCard.vue'
import WeaknessRankingCard from './WeaknessRankingCard.vue'
import WrongItemDrillDownPanel from './WrongItemDrillDownPanel.vue'
import { useLearnerDiagnostics } from './useLearnerDiagnostics'

const props = withDefaults(
  defineProps<{
    /** 是否默认展开（默认折叠；展开后才按需加载）。 */
    defaultExpanded?: boolean
  }>(),
  { defaultExpanded: false },
)

const expanded = ref(props.defaultExpanded)
const {
  daysWindow,
  diagnostics,
  diagnosticsLoading,
  diagnosticsError,
  context,
  contextLoading,
  contextError,
  hasLoaded,
  lastUpdatedAt,
  isRefreshing,
  safeDiagnostics,
  summaryText,
  loadAll,
  reset,
} = useLearnerDiagnostics()

function ensureLoaded(): void {
  if (hasLoaded.value || isRefreshing.value) return
  void loadAll()
}

function toggleExpanded(): void {
  expanded.value = !expanded.value
  if (expanded.value) ensureLoaded()
}

function refresh(): void {
  void loadAll()
}

function selectWindow(days: number): void {
  if (daysWindow.value === days) return
  daysWindow.value = days
}

onMounted(() => {
  if (expanded.value) ensureLoaded()
})

// 切换窗口时清空旧窗口数据，展开状态下立即按新窗口重新加载；折叠状态等下次展开再加载。
watch(daysWindow, () => {
  reset()
  if (expanded.value) void loadAll()
})
</script>

<template>
  <section class="learner-diagnostics" :class="{ 'is-expanded': expanded }" aria-label="学情诊断">
    <button
      type="button"
      class="diagnostics-toggle"
      :aria-expanded="expanded"
      aria-controls="learner-diagnostics-body"
      data-testid="diagnostics-toggle"
      @click="toggleExpanded"
    >
      <span class="diagnostics-toggle__icon" aria-hidden="true">
        <Activity :size="16" :stroke-width="2" />
      </span>
      <span class="diagnostics-toggle__copy">
        <span class="diagnostics-toggle__title">学情诊断</span>
        <span class="diagnostics-toggle__sub"> 题型统计 · 诊断摘要 · 错题筛选 </span>
      </span>
      <span class="diagnostics-toggle__meta">
        <span class="diagnostics-toggle__chip tabular-nums">近 {{ daysWindow }} 天</span>
        <ChevronDown
          :size="16"
          :stroke-width="2"
          class="diagnostics-toggle__chevron"
          :class="{ 'is-open': expanded }"
          aria-hidden="true"
        />
      </span>
    </button>

    <div
      v-if="expanded"
      id="learner-diagnostics-body"
      class="diagnostics-body"
      role="region"
      aria-label="学情诊断详情"
      data-testid="diagnostics-panel"
    >
      <DiagnosticsToolbar
        :days-window="daysWindow"
        :is-refreshing="isRefreshing"
        :last-updated-at="lastUpdatedAt"
        @select-window="selectWindow"
        @refresh="refresh"
      />

      <!-- 四张诊断图 -->
      <div
        v-if="diagnosticsLoading && !diagnostics"
        class="diagnostics-skeleton"
        role="status"
        aria-live="polite"
      >
        <span class="diagnostics-skeleton__row">
          <LoaderCircle :size="15" class="animate-spin" aria-hidden="true" />
          正在汇总本地遥测，生成四张诊断图…
        </span>
        <span class="diagnostics-skeleton__grid">
          <span v-for="n in 4" :key="n" class="diagnostics-skeleton__card"></span>
        </span>
      </div>

      <div v-else-if="diagnosticsError && !diagnostics" class="diagnostics-error" role="alert">
        <CircleAlert
          :size="16"
          :stroke-width="1.9"
          class="diagnostics-error__icon"
          aria-hidden="true"
        />
        <div class="diagnostics-error__copy">
          <p class="diagnostics-error__title">学情诊断加载失败</p>
          <p class="diagnostics-error__desc">{{ diagnosticsError }}</p>
        </div>
        <button type="button" class="btn btn-primary btn-sm" @click="refresh">重试</button>
      </div>

      <template v-else>
        <p v-if="diagnosticsError" class="diagnostics-stale" role="status">
          刷新失败：{{ diagnosticsError }}（当前展示上一次成功刷新的结果）
        </p>
        <p class="diagnostics-summary tabular-nums" role="status">{{ summaryText }}</p>
        <div class="diagnostics-grid" data-testid="diagnostics-charts">
          <WeaknessRankingCard :items="safeDiagnostics.weaknessRadar" />
          <StubbornWordsCard :items="safeDiagnostics.stubbornWords" />
          <SpeedAccuracyQuadrantCard
            class="diagnostics-grid__wide"
            :points="safeDiagnostics.speedAccuracyQuadrant"
          />
          <MockBandTrendCard
            class="diagnostics-grid__wide"
            :points="safeDiagnostics.strictMockTrend"
          />
        </div>
      </template>

      <!-- 压缩快照 -->
      <LearnerProfileSnapshotPanel
        :context="context"
        :loading="contextLoading"
        :error="contextError"
        @retry="refresh"
      />

      <!-- 按书本 + unit 错题下钻 -->
      <WrongItemDrillDownPanel />

      <p class="diagnostics-foot">
        所有数据均来自本地 SQLite（telemetry_events / mock_sessions / mock_answers），不会上传云端；
        题型短板以排行条形图呈现，避免题型少于三类时雷达图难以辨读。
      </p>
    </div>
  </section>
</template>

<style scoped>
.learner-diagnostics {
  flex: none;
  margin-bottom: 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 16px;
  background: var(--bg-surface);
  transition: border-color 0.16s ease;
}

.learner-diagnostics.is-expanded {
  border-color: var(--accent-border);
}

.diagnostics-toggle {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 11px 14px;
  border-radius: 16px;
  text-align: left;
}

.diagnostics-toggle:focus-visible {
  outline: 2px solid var(--ring-focus);
  outline-offset: 0;
}

.diagnostics-toggle__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 30px;
  height: 30px;
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--accent);
}

.diagnostics-toggle__copy {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.diagnostics-toggle__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.4;
}

.diagnostics-toggle__sub {
  overflow: hidden;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.45;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.diagnostics-toggle__meta {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.diagnostics-toggle__chip {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.diagnostics-toggle__chevron {
  color: var(--text-muted);
  transition: transform 0.18s ease;
}

.diagnostics-toggle__chevron.is-open {
  transform: rotate(180deg);
}

.diagnostics-body {
  display: flex;
  flex-direction: column;
  gap: 11px;
  max-height: min(46vh, 560px);
  padding: 0 12px 12px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.diagnostics-summary {
  margin: 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.diagnostics-skeleton {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.diagnostics-skeleton__row {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
  font-size: 12px;
}

.diagnostics-skeleton__grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.diagnostics-skeleton__card {
  display: block;
  height: 150px;
  border-radius: 14px;
  background: var(--bg-subtle);
}

.diagnostics-error {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 8px;
  padding: 12px 13px;
  border: 1px solid rgba(244, 63, 94, 0.25);
  border-radius: 12px;
  background: var(--sem-err-bg);
}

.diagnostics-error__icon {
  flex: none;
  margin-top: 1px;
  color: var(--sem-err);
}

.diagnostics-error__copy {
  flex: 1 1 180px;
  min-width: 0;
}

.diagnostics-error__title {
  color: var(--sem-err);
  font-size: 12.5px;
  font-weight: 600;
}

.diagnostics-error__desc {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.diagnostics-stale {
  margin: 0;
  color: var(--sem-warn);
  font-size: 11px;
  line-height: 1.5;
}

.diagnostics-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
  align-items: start;
}

.diagnostics-grid__wide {
  grid-column: 1 / -1;
}

.diagnostics-foot {
  margin: 0;
  color: var(--text-faint);
  font-size: 10.5px;
  line-height: 1.55;
}

@media (max-width: 639px) {
  .diagnostics-toggle {
    padding: 10px 11px;
  }

  .diagnostics-toggle__sub {
    display: none;
  }

  .diagnostics-body {
    max-height: 40vh;
    padding: 0 9px 10px;
  }

  .diagnostics-grid,
  .diagnostics-skeleton__grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
