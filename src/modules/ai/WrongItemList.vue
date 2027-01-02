<script setup lang="ts">
/** 错题复盘列表：空态提示 + 错题卡片（来源模块 / 中文题型 / 题干 / 你的答案 / 正确答案）。 */
import type { WrongItemDrillDown } from '@/types/analytics'
import { formatQuestionType } from '@/utils/questionTypes'
import { formatAnswerText, formatDateTime } from './diagnosticsUtils'

defineProps<{
  items: WrongItemDrillDown[]
  scopeLabel: string
}>()

function sourceLabel(sourceType: string): string {
  const key = (sourceType ?? '').trim().toLowerCase()
  if (key === 'mock') return '严格模考'
  if (key === 'reading') return '阅读练习'
  if (key === 'listening') return '听力练习'
  if (!key) return '错题记录'
  return key
}
</script>

<template>
  <div v-if="items.length === 0" class="drill-empty">
    <p class="drill-empty__title">该范围暂无错题记录</p>
    <p class="drill-empty__desc">
      范围：{{ scopeLabel }}。完成并交卷一次模考后，答错的客观题会自动汇总到这里；
      也可以放宽书本或清空 unit 再试。
    </p>
  </div>

  <div v-else class="drill-results">
    <p class="drill-count tabular-nums" role="status">
      共 {{ items.length }} 道错题 · {{ scopeLabel }}
    </p>
    <ul class="drill-list">
      <li
        v-for="(item, index) in items"
        :key="`${item.sourceType}-${item.questionKey}-${item.createdAt}-${index}`"
        class="drill-item"
      >
        <div class="drill-item__head">
          <span class="drill-item__source" :title="`原始来源：${item.sourceType || '未知'}`">
            {{ sourceLabel(item.sourceType) }}
          </span>
          <span class="drill-item__type">{{ formatQuestionType(item.questionType) }}</span>
          <span class="drill-item__time tabular-nums">{{ formatDateTime(item.createdAt) }}</span>
        </div>
        <p class="drill-item__title">
          {{ item.title || '未命名试卷' }}
          <span v-if="item.unitLabel" class="drill-item__unit">· {{ item.unitLabel }}</span>
        </p>
        <p class="drill-item__key">
          题号
          <span class="drill-item__key-value tabular-nums">{{ item.questionKey || '—' }}</span>
        </p>
        <dl class="drill-item__answers">
          <div class="drill-answer drill-answer--wrong">
            <dt>你的答案</dt>
            <dd>{{ formatAnswerText(item.userAnswer) }}</dd>
          </div>
          <div class="drill-answer drill-answer--right">
            <dt>正确答案</dt>
            <dd>{{ formatAnswerText(item.expectedAnswer) }}</dd>
          </div>
        </dl>
      </li>
    </ul>
  </div>
</template>

<style scoped>
.drill-empty {
  padding: 16px 10px;
  border-radius: 11px;
  background: var(--bg-sidebar);
  text-align: center;
}

.drill-empty__title {
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
}

.drill-empty__desc {
  max-width: 480px;
  margin: 4px auto 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.6;
}

.drill-results {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.drill-count {
  margin: 0;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.drill-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  max-height: 420px;
  margin: 0;
  padding: 0 2px 0 0;
  overflow-y: auto;
  list-style: none;
}

.drill-item {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 10px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 11px;
  background: var(--bg-sidebar);
}

.drill-item__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 7px;
}

.drill-item__source {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 700;
  line-height: 1.7;
}

.drill-item__type {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.7;
}

.drill-item__time {
  margin-left: auto;
  color: var(--text-faint);
  font-size: 10.5px;
}

.drill-item__title {
  margin: 0;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.5;
}

.drill-item__unit {
  color: var(--text-muted);
  font-weight: 500;
}

.drill-item__key {
  margin: 0;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.45;
}

.drill-item__key-value {
  color: var(--text-secondary);
  font-weight: 600;
}

.drill-item__answers {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px;
  margin: 2px 0 0;
}

.drill-answer {
  min-width: 0;
  padding: 6px 8px;
  border-radius: 8px;
}

.drill-answer--wrong {
  background: var(--sem-err-bg);
}

.drill-answer--right {
  background: var(--sem-ok-bg);
}

.drill-answer dt {
  color: var(--text-muted);
  font-size: 10px;
  font-weight: 600;
}

.drill-answer dd {
  margin: 2px 0 0;
  color: var(--text-primary);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

@media (max-width: 559px) {
  .drill-item__answers {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
