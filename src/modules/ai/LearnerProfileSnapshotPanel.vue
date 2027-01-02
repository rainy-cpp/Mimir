<script setup lang="ts">
/**
 * Copilot 学情快照（§5.8）：展示后端压缩后的 600–1000 token `LearnerProfileSnapshot`。
 * 摘要区按技能弱点 / 顽固词 / 严格模考趋势 / AI 主题分组呈现，原文 compactJson 可折叠查看。
 */
import { computed, useId } from 'vue'
import { BrainCircuit, LoaderCircle, RefreshCw } from 'lucide-vue-next'
import type {
  CompactCopilotContext,
  LearnerProfileSnapshot,
  MockBandPoint,
  QuestionTypeWeakness,
  StubbornWordStat,
} from '@/types/analytics'
import { formatQuestionType } from '@/utils/questionTypes'
import {
  estimateTokens,
  formatBand,
  formatPercent,
  formatSeconds,
  formatShortDate,
} from './diagnosticsUtils'

const props = defineProps<{
  context: CompactCopilotContext | null
  loading: boolean
  error: string
}>()

const emit = defineEmits<{ retry: [] }>()

const titleId = `snapshot-title-${useId()}`

const snapshot = computed<LearnerProfileSnapshot | null>(() => props.context?.snapshot ?? null)
const compactJson = computed(() => (props.context?.compactJson ?? '').trim())
const tokenEstimate = computed(() => estimateTokens(compactJson.value))

const weakTypes = computed<QuestionTypeWeakness[]>(() => {
  const list = snapshot.value?.topWeakQuestionTypes
  return Array.isArray(list) ? list : []
})
const stubbornWords = computed<StubbornWordStat[]>(() => {
  const list = snapshot.value?.topStubbornWords
  return Array.isArray(list) ? list : []
})
const recentBands = computed<MockBandPoint[]>(() => {
  const list = snapshot.value?.recentStrictMockBands
  return Array.isArray(list) ? list : []
})
const aiTopics = computed<string[]>(() => {
  const list = snapshot.value?.topAiTopics
  return Array.isArray(list) ? list.filter((topic) => Boolean((topic ?? '').trim())) : []
})

const metrics = computed(() => {
  const value = snapshot.value
  if (!value) return []
  const windowDays = Number.isFinite(value.windowDays) ? value.windowDays : 0
  const due = Number.isFinite(value.dueReviewCount) ? value.dueReviewCount : 0
  return [
    { label: '统计窗口', value: `${windowDays} 天` },
    { label: '当前到期复习', value: `${due} 张` },
    { label: '近期严格模考', value: `${recentBands.value.length} 次` },
    { label: '近期 AI 主题', value: `${aiTopics.value.length} 个` },
  ]
})
</script>

<template>
  <section class="snapshot-panel" :aria-labelledby="titleId">
    <header class="snapshot-panel__head">
      <span class="snapshot-panel__icon" aria-hidden="true">
        <BrainCircuit :size="16" :stroke-width="1.9" />
      </span>
      <div class="snapshot-panel__copy">
        <h3 :id="titleId" class="snapshot-panel__title">Copilot 学情快照</h3>
        <p class="snapshot-panel__sub">
          600–1000 token 的结构化 LearnerProfileSnapshot；Copilot 读取这份压缩摘要而非全量原始日志。
        </p>
      </div>
      <span v-if="compactJson" class="snapshot-panel__tokens tabular-nums" title="按字符数保守估算">
        ≈ {{ tokenEstimate }} token
      </span>
    </header>

    <div v-if="props.loading && !snapshot" class="snapshot-state" role="status">
      <LoaderCircle :size="15" class="animate-spin" aria-hidden="true" />
      正在生成压缩快照…
    </div>

    <div
      v-else-if="props.error && !snapshot"
      class="snapshot-state snapshot-state--error"
      role="alert"
    >
      <span>{{ props.error }}</span>
      <button type="button" class="snapshot-retry" @click="emit('retry')">
        <RefreshCw :size="12" :stroke-width="2" aria-hidden="true" />
        重试
      </button>
    </div>

    <div v-else-if="!snapshot" class="snapshot-state">暂时无法生成学情快照。</div>

    <template v-else>
      <dl class="snapshot-metrics">
        <div v-for="metric in metrics" :key="metric.label" class="snapshot-metrics__cell">
          <dt>{{ metric.label }}</dt>
          <dd class="tabular-nums">{{ metric.value }}</dd>
        </div>
      </dl>

      <div class="snapshot-grid">
        <div class="snapshot-block">
          <h4 class="snapshot-block__title">
            薄弱题型
            <span v-if="weakTypes.length" class="tabular-nums">Top {{ weakTypes.length }}</span>
          </h4>
          <ul v-if="weakTypes.length" class="snapshot-list">
            <li v-for="(item, index) in weakTypes" :key="`${item.questionType}-${index}`">
              <span class="snapshot-list__name">{{ formatQuestionType(item.questionType) }}</span>
              <span class="snapshot-list__value tabular-nums">
                {{ formatPercent(item.accuracyPercent) }}
              </span>
              <span class="snapshot-list__meta tabular-nums">
                错 {{ item.wrong }}/{{ item.total }} · {{ formatSeconds(item.avgElapsedSec) }}
              </span>
            </li>
          </ul>
          <p v-else class="snapshot-block__empty">暂无做题记录，完成练习后自动补齐。</p>
        </div>

        <div class="snapshot-block">
          <h4 class="snapshot-block__title">
            顽固划词
            <span v-if="stubbornWords.length" class="tabular-nums"
              >Top {{ stubbornWords.length }}</span
            >
          </h4>
          <ul v-if="stubbornWords.length" class="snapshot-list">
            <li v-for="(item, index) in stubbornWords" :key="`${item.word}-${index}`">
              <span class="snapshot-list__name">{{ item.word }}</span>
              <span class="snapshot-list__value tabular-nums">× {{ item.lookupCount }}</span>
              <span class="snapshot-list__meta tabular-nums">
                最近 {{ formatShortDate(item.lastSeenMs) }}
              </span>
            </li>
          </ul>
          <p v-else class="snapshot-block__empty">暂无高频划词记录。</p>
        </div>

        <div class="snapshot-block">
          <h4 class="snapshot-block__title">近期严格模考估分</h4>
          <ul v-if="recentBands.length" class="snapshot-list">
            <li v-for="(item, index) in recentBands" :key="`${item.sessionId}-${index}`">
              <span class="snapshot-list__name" :title="item.title">{{
                item.title || '未命名模考'
              }}</span>
              <span class="snapshot-list__value tabular-nums"
                >Band {{ formatBand(item.estimatedBand) }}</span
              >
              <span class="snapshot-list__meta tabular-nums">{{
                formatShortDate(item.startedAtMs)
              }}</span>
            </li>
          </ul>
          <p v-else class="snapshot-block__empty">暂无严格模考估分记录。</p>
        </div>

        <div class="snapshot-block">
          <h4 class="snapshot-block__title">近期 AI 提问主题</h4>
          <div v-if="aiTopics.length" class="snapshot-topics">
            <span
              v-for="(topic, index) in aiTopics"
              :key="`${topic}-${index}`"
              class="snapshot-topic"
            >
              {{ topic }}
            </span>
          </div>
          <p v-else class="snapshot-block__empty">暂无 AI 提问主题记录。</p>
        </div>
      </div>

      <details v-if="compactJson" class="snapshot-raw">
        <summary>
          <span>查看压缩原文（compactJson）</span>
          <span class="snapshot-raw__meta tabular-nums">
            {{ compactJson.length }} 字符 · ≈ {{ tokenEstimate }} token
          </span>
        </summary>
        <pre class="snapshot-raw__json">{{ compactJson }}</pre>
      </details>

      <p v-if="props.error" class="snapshot-stale" role="status">
        刷新失败：{{ props.error }}（当前展示上一次成功刷新的结果）
      </p>
    </template>
  </section>
</template>

<style scoped>
.snapshot-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 14px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.snapshot-panel__head {
  display: flex;
  align-items: flex-start;
  gap: 9px;
}

.snapshot-panel__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 28px;
  height: 28px;
  border-radius: 9px;
  background: var(--accent-soft);
  color: var(--accent);
}

.snapshot-panel__copy {
  flex: 1 1 auto;
  min-width: 0;
}

.snapshot-panel__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.35;
}

.snapshot-panel__sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.snapshot-panel__tokens {
  flex: none;
  padding: 3px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 700;
  white-space: nowrap;
}

.snapshot-state {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  padding: 16px 8px;
  color: var(--text-muted);
  font-size: 12px;
}

.snapshot-state--error {
  justify-content: space-between;
  border-radius: 10px;
  background: var(--sem-err-bg);
  color: var(--sem-err);
  text-align: left;
}

.snapshot-retry {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: none;
  padding: 3px 9px;
  border: 1px solid currentColor;
  border-radius: 999px;
  color: inherit;
  font-size: 11px;
  font-weight: 600;
}

.snapshot-metrics {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  margin: 0;
}

.snapshot-metrics__cell {
  min-width: 0;
  padding: 8px 10px;
  border-radius: 10px;
  background: var(--bg-sidebar);
}

.snapshot-metrics__cell dt {
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1.4;
}

.snapshot-metrics__cell dd {
  margin: 2px 0 0;
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 700;
  line-height: 1.35;
}

.snapshot-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.snapshot-block {
  min-width: 0;
  padding: 10px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-sidebar);
}

.snapshot-block__title {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin: 0 0 6px;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.snapshot-block__title span {
  color: var(--text-faint);
  font-size: 10px;
  font-weight: 500;
}

.snapshot-block__empty {
  margin: 0;
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.5;
}

.snapshot-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.snapshot-list li {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 1px 8px;
  align-items: baseline;
}

.snapshot-list__name {
  overflow: hidden;
  color: var(--text-primary);
  font-size: 11.5px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.snapshot-list__value {
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 700;
  white-space: nowrap;
}

.snapshot-list__meta {
  grid-column: 1 / -1;
  color: var(--text-faint);
  font-size: 10.5px;
  line-height: 1.4;
}

.snapshot-topics {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.snapshot-topic {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  padding: 2px 8px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  line-height: 1.6;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.snapshot-raw {
  border-top: 1px dashed var(--border-subtle);
  padding-top: 9px;
}

.snapshot-raw summary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 10px;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
  cursor: pointer;
  list-style-position: inside;
}

.snapshot-raw__meta {
  color: var(--text-faint);
  font-size: 10.5px;
  font-weight: 500;
}

.snapshot-raw__json {
  max-height: 220px;
  margin: 8px 0 0;
  padding: 10px 11px;
  overflow: auto;
  border-radius: 9px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 10.5px;
  line-height: 1.55;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.snapshot-stale {
  margin: 0;
  color: var(--sem-warn);
  font-size: 11px;
  line-height: 1.5;
}

@media (max-width: 639px) {
  .snapshot-metrics {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .snapshot-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
