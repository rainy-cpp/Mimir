<script setup lang="ts">
/**
 * 学情诊断图 1：题型短板排行。
 * 后端 `weaknessRadar` 为「按 question_type 聚合的弱点列表」（非多系列雷达），
 * 这里用按正确率升序的横向条形排行呈现，薄弱题型一眼可见。
 */
import { computed, useId } from 'vue'
import { ChartBar } from 'lucide-vue-next'
import type { QuestionTypeWeakness } from '@/types/analytics'
import { clampNumber, formatPercent, formatSeconds } from './diagnosticsUtils'

const props = defineProps<{ items: QuestionTypeWeakness[] }>()

const titleId = `weakness-title-${useId()}`
const MAX_ROWS = 12

type WeaknessTone = 'weak' | 'mid' | 'good'

function tone(accuracy: number): WeaknessTone {
  if (accuracy < 50) return 'weak'
  if (accuracy < 75) return 'mid'
  return 'good'
}

const allItems = computed<QuestionTypeWeakness[]>(() =>
  Array.isArray(props.items) ? props.items : [],
)

const rows = computed(() =>
  allItems.value
    .map((item) => {
      const accuracy = clampNumber(item.accuracyPercent, 0, 100)
      return {
        questionType: (item.questionType || '').trim() || '未标注题型',
        total: Number.isFinite(item.total) ? item.total : 0,
        wrong: Number.isFinite(item.wrong) ? item.wrong : 0,
        accuracy,
        elapsedSec: Number.isFinite(item.avgElapsedSec) ? item.avgElapsedSec : 0,
      }
    })
    .sort(
      (a, b) =>
        a.accuracy - b.accuracy ||
        b.wrong - a.wrong ||
        a.questionType.localeCompare(b.questionType),
    )
    .slice(0, MAX_ROWS),
)
</script>

<template>
  <section class="diag-card weakness-card" :aria-labelledby="titleId">
    <header class="diag-card__head">
      <span class="diag-card__icon" aria-hidden="true">
        <ChartBar :size="15" :stroke-width="1.9" />
      </span>
      <div class="diag-card__copy">
        <h3 :id="titleId" class="diag-card__title">题型短板排行</h3>
        <p class="diag-card__sub">按正确率从低到高排列，优先补强排在前面的题型</p>
      </div>
      <span v-if="allItems.length" class="diag-card__badge tabular-nums">
        {{ allItems.length }} 类
      </span>
    </header>

    <div v-if="rows.length === 0" class="diag-empty">
      <p class="diag-empty__title">暂无做题记录</p>
      <p class="diag-empty__desc">
        完成阅读、听力或模考客观题后，这里会按题型统计正确率与平均耗时。
      </p>
    </div>

    <template v-else>
      <ol class="weakness-list" aria-label="题型短板排行（正确率升序）">
        <li
          v-for="(item, index) in rows"
          :key="`${item.questionType}-${index}`"
          class="weakness-row"
        >
          <div class="weakness-row__top">
            <div class="weakness-row__name">
              <span class="weakness-row__rank tabular-nums" aria-hidden="true">{{
                index + 1
              }}</span>
              <span class="weakness-row__type">{{ item.questionType }}</span>
              <span
                v-if="index === 0 && item.accuracy < 60"
                class="weakness-row__flag"
                title="当前最薄弱题型"
              >
                优先补强
              </span>
            </div>
            <span class="weakness-row__value tabular-nums" :class="`is-${tone(item.accuracy)}`">
              {{ formatPercent(item.accuracy) }}
            </span>
          </div>
          <div class="weakness-row__bar" role="presentation">
            <span
              class="weakness-row__fill"
              :class="`is-${tone(item.accuracy)}`"
              :style="{ width: `${Math.max(2, item.accuracy)}%` }"
            ></span>
          </div>
          <p class="weakness-row__meta tabular-nums">
            答错 {{ item.wrong }} / {{ item.total }} 题 · 平均耗时
            {{ formatSeconds(item.elapsedSec) }}
          </p>
        </li>
      </ol>
      <p v-if="allItems.length > rows.length" class="weakness-more">
        共 {{ allItems.length }} 类题型，仅展示最薄弱的 {{ rows.length }} 类。
      </p>
    </template>
  </section>
</template>

<style scoped>
.diag-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 14px 15px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.diag-card__head {
  display: flex;
  align-items: flex-start;
  gap: 9px;
}

.diag-card__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 26px;
  height: 26px;
  border-radius: 8px;
  background: var(--accent-soft);
  color: var(--accent);
}

.diag-card__copy {
  flex: 1 1 auto;
  min-width: 0;
}

.diag-card__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.35;
}

.diag-card__sub {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.diag-card__badge {
  flex: none;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 600;
}

.diag-empty {
  padding: 14px 4px 10px;
  text-align: center;
}

.diag-empty__title {
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
}

.diag-empty__desc {
  margin-top: 4px;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.weakness-list {
  display: flex;
  flex-direction: column;
  gap: 11px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.weakness-row {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.weakness-row__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.weakness-row__name {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.weakness-row__rank {
  display: grid;
  place-items: center;
  flex: none;
  width: 18px;
  height: 18px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 700;
}

.weakness-row__type {
  overflow: hidden;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.weakness-row__flag {
  flex: none;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--sem-err-bg);
  color: var(--sem-err);
  font-size: 10px;
  font-weight: 600;
}

.weakness-row__value {
  flex: none;
  font-size: 12.5px;
  font-weight: 700;
}

.weakness-row__value.is-weak {
  color: var(--sem-err);
}

.weakness-row__value.is-mid {
  color: var(--sem-warn);
}

.weakness-row__value.is-good {
  color: var(--sem-ok);
}

.weakness-row__bar {
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.weakness-row__fill {
  display: block;
  height: 100%;
  border-radius: 999px;
}

.weakness-row__fill.is-weak {
  background: var(--sem-err);
  opacity: 0.8;
}

.weakness-row__fill.is-mid {
  background: #f59e0b;
}

.weakness-row__fill.is-good {
  background: #10b981;
}

.weakness-row__meta {
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.45;
}

.weakness-more {
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.5;
}
</style>
