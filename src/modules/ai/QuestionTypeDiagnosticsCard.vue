<script setup lang="ts">
/**
 * 题型诊断卡片（Mimir v2.0+）：
 * 1. 本周最值得优先练 Top 3（提分 ROI 榜 + 推荐理由 + 一键练习入口）；
 * 2. 各题型贝叶斯平滑掌握度横向条形图（中文题型名 + 低样本 `样本偏少 (n=...)` 灰标）。
 */
import { computed, useId } from 'vue'
import { ArrowRight, Crosshair, Flame } from 'lucide-vue-next'
import type { QuestionTypeMastery } from '@/types/analytics'
import { formatQuestionType } from '@/utils/questionTypes'
import { formatNumber } from './diagnosticsUtils'

const props = defineProps<{
  topPriorities: QuestionTypeMastery[]
  allMastery: QuestionTypeMastery[]
}>()

const emit = defineEmits<{
  practice: [questionType: string]
}>()

const roiTitleId = `roi-title-${useId()}`
const barTitleId = `bayes-title-${useId()}`

const top3 = computed(() =>
  Array.isArray(props.topPriorities) ? props.topPriorities.slice(0, 3) : [],
)
const masteryBars = computed(() => {
  const list = Array.isArray(props.allMastery) ? [...props.allMastery] : []
  return list.sort((a, b) => a.smoothedMasteryPct - b.smoothedMasteryPct || b.total - a.total)
})

function barTone(pct: number): 'err' | 'warn' | 'ok' {
  if (pct < 60) return 'err'
  if (pct < 78) return 'warn'
  return 'ok'
}
</script>

<template>
  <div class="qdiag-stack">
    <!-- 顶部：本周最值得优先练 Top 3 -->
    <section class="diag-card" :aria-labelledby="roiTitleId">
      <header class="diag-card__head">
        <span class="diag-card__icon diag-card__icon--warn" aria-hidden="true">
          <Flame :size="15" :stroke-width="1.9" />
        </span>
        <div class="diag-card__copy">
          <h3 :id="roiTitleId" class="diag-card__title">优先练习题型 Top 3</h3>
          <p class="diag-card__sub">综合真题考频权重、近期水平与样本量算出的提分优先级</p>
        </div>
      </header>

      <div v-if="top3.length === 0" class="diag-empty">
        <p class="diag-empty__title">暂无题型作答数据</p>
        <p class="diag-empty__desc">完成阅读或听力练习后显示题型排序。</p>
      </div>

      <div v-else class="roi-grid">
        <article v-for="(item, idx) in top3" :key="item.questionType" class="roi-item">
          <div class="roi-item__top">
            <span class="roi-rank tabular-nums">TOP {{ idx + 1 }}</span>
            <span v-if="item.lowConfidence" class="low-conf-badge tabular-nums">
              样本偏少 (n={{ item.total }})
            </span>
            <span v-else class="roi-score tabular-nums">
              提分指数 {{ formatNumber(item.roiScore * 100, 0) }}
            </span>
          </div>
          <h4 class="roi-item__name">{{ formatQuestionType(item.questionType) }}</h4>
          <p class="roi-item__stats tabular-nums">
            近期正确率 {{ formatNumber(item.ewmaAccuracyPct, 1) }}% · 贝叶斯掌握度
            {{ formatNumber(item.smoothedMasteryPct, 1) }}%
          </p>
          <p class="roi-item__reason">{{ item.reason }}</p>
          <button type="button" class="roi-item__btn" @click="emit('practice', item.questionType)">
            <span>去专项练习</span>
            <ArrowRight :size="12" aria-hidden="true" />
          </button>
        </article>
      </div>
    </section>

    <!-- 中部：各题型贝叶斯掌握度横向条形图 -->
    <section class="diag-card" :aria-labelledby="barTitleId">
      <header class="diag-card__head">
        <span class="diag-card__icon" aria-hidden="true">
          <Crosshair :size="15" :stroke-width="1.9" />
        </span>
        <div class="diag-card__copy">
          <h3 :id="barTitleId" class="diag-card__title">各题型贝叶斯掌握度</h3>
          <p class="diag-card__sub">引入平滑先验消除小样本抖动，按掌握度由低到高排列</p>
        </div>
        <span v-if="masteryBars.length" class="diag-card__badge tabular-nums">
          {{ masteryBars.length }} 类题型
        </span>
      </header>

      <div v-if="masteryBars.length === 0" class="diag-empty">
        <p class="diag-empty__title">当前时间窗口内暂无题型记录</p>
        <p class="diag-empty__desc">在题库或模考提交答案后，这里会展示各中文题型的平滑掌握度。</p>
      </div>

      <ul v-else class="bayes-list">
        <li v-for="item in masteryBars" :key="item.questionType" class="bayes-row">
          <div class="bayes-row__head">
            <div class="bayes-row__title-wrap">
              <span class="bayes-row__name">{{ formatQuestionType(item.questionType) }}</span>
              <span v-if="item.lowConfidence" class="low-conf-badge tabular-nums">
                样本偏少 (n={{ item.total }})
              </span>
            </div>
            <span class="bayes-row__pct tabular-nums">
              {{ formatNumber(item.smoothedMasteryPct, 1) }}%
            </span>
          </div>
          <div class="bayes-track" aria-hidden="true">
            <span
              class="bayes-fill"
              :class="`bayes-fill--${barTone(item.smoothedMasteryPct)}`"
              :style="{ width: `${Math.min(100, Math.max(4, item.smoothedMasteryPct))}%` }"
            ></span>
          </div>
          <p class="bayes-row__meta tabular-nums">
            对 {{ item.correct }} / {{ item.total }} 题（裸正确率
            {{ formatNumber(item.rawAccuracyPct, 1) }}% · 近期趋势
            {{ formatNumber(item.ewmaAccuracyPct, 1) }}%）
          </p>
        </li>
      </ul>
    </section>
  </div>
</template>

<style scoped>
.qdiag-stack {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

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

.diag-card__icon--warn {
  background: var(--sem-warn-bg);
  color: var(--sem-warn);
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
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 600;
}

.diag-empty {
  padding: 14px 6px 10px;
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

.roi-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
}

.roi-item {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 11px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
}

.roi-item__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.roi-rank {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 700;
}

.roi-score {
  color: var(--sem-warn);
  font-size: 11px;
  font-weight: 700;
}

.low-conf-badge {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10px;
  font-weight: 600;
  white-space: nowrap;
}

.roi-item__name {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 700;
}

.roi-item__stats {
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.roi-item__reason {
  flex: 1 1 auto;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.45;
}

.roi-item__btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  height: 28px;
  margin-top: 2px;
  border: 1px solid var(--accent-border);
  border-radius: 8px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 650;
}

.roi-item__btn:hover {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.bayes-list {
  display: flex;
  flex-direction: column;
  gap: 11px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.bayes-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.bayes-row__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.bayes-row__title-wrap {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.bayes-row__name {
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 650;
}

.bayes-row__pct {
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 700;
}

.bayes-track {
  height: 7px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.bayes-fill {
  display: block;
  height: 100%;
  border-radius: 999px;
}

.bayes-fill--err {
  background: var(--sem-err);
}

.bayes-fill--warn {
  background: var(--sem-warn);
}

.bayes-fill--ok {
  background: var(--sem-ok);
}

.bayes-row__meta {
  color: var(--text-faint);
  font-size: 11px;
}

@media (max-width: 720px) {
  .roi-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
