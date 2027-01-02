<script setup lang="ts">
/**
 * 学情诊断图 3：高频重复划词「顽固榜」。
 * 数据来自本地 `word_lookup` 遥测，按查询次数降序展示词、次数与最近查询时间。
 */
import { computed, ref, useId } from 'vue'
import { Check, Plus, Repeat2 } from 'lucide-vue-next'
import { addReviewItem } from '@/api/review'
import { useAppStore } from '@/stores/app'
import type { StubbornWordStat } from '@/types/analytics'
import { errorMessage } from '@/utils/errors'
import { formatShortDate } from './diagnosticsUtils'

const props = defineProps<{ items: StubbornWordStat[] }>()

const app = useAppStore()
const titleId = `stubborn-title-${useId()}`
const MAX_ROWS = 20

const addingWord = ref<string | null>(null)
const addedWords = ref<Record<string, boolean>>({})

async function enqueueWord(word: string): Promise<void> {
  if (addingWord.value || addedWords.value[word]) return
  addingWord.value = word
  try {
    await addReviewItem({
      itemType: 'word',
      text: word,
      note: '来自错题复盘 · 高频重复划词 Top 20',
    })
    addedWords.value = { ...addedWords.value, [word]: true }
    app.toast('success', `已将「${word}」加入复习队列`)
    void app.refreshOverview()
  } catch (err) {
    app.toast('error', errorMessage(err, '加入复习失败'))
  } finally {
    addingWord.value = null
  }
}

const allItems = computed<StubbornWordStat[]>(() => (Array.isArray(props.items) ? props.items : []))

const rows = computed(() =>
  allItems.value
    .map((item) => ({
      word: String(item.word ?? '').trim(),
      lookupCount: Number.isFinite(item.lookupCount) ? Math.max(0, item.lookupCount) : 0,
      lastSeenMs: Number.isFinite(item.lastSeenMs) ? item.lastSeenMs : 0,
    }))
    .filter((item) => item.word !== '')
    .sort((a, b) => b.lookupCount - a.lookupCount || b.lastSeenMs - a.lastSeenMs)
    .slice(0, MAX_ROWS),
)

const maxCount = computed(() => Math.max(1, ...rows.value.map((row) => row.lookupCount)))
const totalCount = computed(() => rows.value.reduce((sum, row) => sum + row.lookupCount, 0))
</script>

<template>
  <section class="diag-card stubborn-card" :aria-labelledby="titleId">
    <header class="diag-card__head">
      <span class="diag-card__icon" aria-hidden="true">
        <Repeat2 :size="15" :stroke-width="1.9" />
      </span>
      <div class="diag-card__copy">
        <h3 :id="titleId" class="diag-card__title">高频重复划词 Top 20</h3>
        <p class="diag-card__sub">反复查过的词可一键加入 FSRS 复习队列</p>
      </div>
      <span v-if="rows.length" class="diag-card__badge tabular-nums">{{ allItems.length }} 词</span>
    </header>

    <div v-if="rows.length === 0" class="diag-empty">
      <p class="diag-empty__title">当前统计窗口内暂无划词查询</p>
      <p class="diag-empty__desc">
        在阅读、精听或 Copilot 中划选英文查词后，高频生词会汇总到这里。
      </p>
    </div>

    <template v-else>
      <ol class="stubborn-list" aria-label="高频重复划词榜（按查询次数降序）">
        <li v-for="(item, index) in rows" :key="item.word" class="stubborn-row">
          <span class="stubborn-row__rank tabular-nums" aria-hidden="true">{{ index + 1 }}</span>
          <div class="stubborn-row__body">
            <div class="stubborn-row__top">
              <span class="stubborn-row__word">{{ item.word }}</span>
              <div class="stubborn-row__actions">
                <span class="stubborn-row__count tabular-nums">× {{ item.lookupCount }}</span>
                <button
                  type="button"
                  class="stubborn-add-btn"
                  :class="{ 'is-added': addedWords[item.word] }"
                  :disabled="addingWord === item.word || addedWords[item.word]"
                  @click="enqueueWord(item.word)"
                >
                  <Check v-if="addedWords[item.word]" :size="11" aria-hidden="true" />
                  <Plus v-else :size="11" aria-hidden="true" />
                  <span>{{ addedWords[item.word] ? '已入复习' : '加入复习' }}</span>
                </button>
              </div>
            </div>
            <div class="stubborn-row__bar" role="presentation">
              <span
                class="stubborn-row__fill"
                :style="{
                  width: `${Math.max(4, Math.round((item.lookupCount / maxCount) * 100))}%`,
                }"
              ></span>
            </div>
            <p class="stubborn-row__meta tabular-nums">
              最近查询 {{ formatShortDate(item.lastSeenMs) }}
            </p>
          </div>
        </li>
      </ol>
      <p class="stubborn-foot tabular-nums">
        前 {{ rows.length }} 个词合计查询 {{ totalCount }} 次
        <template v-if="allItems.length > rows.length">（共 {{ allItems.length }} 个词）</template>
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
  background: var(--sem-violet-bg);
  color: var(--sem-violet);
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

.stubborn-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.stubborn-row {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}

.stubborn-row__rank {
  display: grid;
  place-items: center;
  flex: none;
  width: 18px;
  height: 18px;
  margin-top: 1px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 700;
}

.stubborn-row__body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.stubborn-row__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.stubborn-row__actions {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex: none;
}

.stubborn-add-btn {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 6px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 600;
}

.stubborn-add-btn:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.stubborn-add-btn.is-added {
  border-color: transparent;
  background: var(--sem-ok-bg);
  color: var(--sem-ok);
}

.stubborn-row__word {
  overflow: hidden;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.stubborn-row__count {
  flex: none;
  color: var(--sem-violet);
  font-size: 12px;
  font-weight: 700;
}

.stubborn-row__bar {
  height: 4px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.stubborn-row__fill {
  display: block;
  height: 100%;
  border-radius: 999px;
  background: var(--sem-violet);
  opacity: 0.7;
}

.stubborn-row__meta {
  color: var(--text-faint);
  font-size: 10.5px;
  line-height: 1.4;
}

.stubborn-foot {
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.5;
}
</style>
