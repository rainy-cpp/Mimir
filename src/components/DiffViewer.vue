<script setup lang="ts">
/**
 * DiffViewer 只读后端 DiffResult：逐 token 按 status 渲染五种状态，绝不在前端比较字符串。
 * 非 correct token 可点击，emit select-token，由父级打开词典弹窗 / 加入错词本。
 */
import { computed } from 'vue'
import { Check } from 'lucide-vue-next'
import type { DiffResult, DiffToken, TokenStatus } from '@/types/core'
import { clamp, formatAccuracy } from '@/utils/format'
import { tokenDisplayWord } from '@/utils/review'

interface StatusMeta {
  label: string
  description: string
  action: string
}

const STATUS_ORDER: TokenStatus[] = [
  'correct',
  'spelling_error',
  'grammar_form_error',
  'missing',
  'extra',
]

const STATUS_META: Record<TokenStatus, StatusMeta> = {
  correct: { label: '正确', description: '拼写完全正确', action: '正确' },
  spelling_error: { label: '拼写', description: '拼写错误，点击查看释义', action: '拼写错误' },
  grammar_form_error: {
    label: '语法形式',
    description: '语法形式差异，点击查看释义',
    action: '语法形式差异',
  },
  missing: { label: '漏词', description: '漏写了这个词，点击查看释义', action: '漏写了这个词' },
  extra: { label: '多写', description: '多写了这个词，点击查看释义', action: '多写了这个词' },
}

const props = withDefaults(
  defineProps<{
    result: DiffResult
    addedWords?: string[]
  }>(),
  { addedWords: () => [] },
)

const emit = defineEmits<{
  'select-token': [token: DiffToken]
}>()

const addedSet = computed(() => {
  const set = new Set<string>()
  for (const word of props.addedWords ?? []) {
    const normalized = (word ?? '').trim().toLowerCase()
    if (normalized) set.add(normalized)
  }
  return set
})

const counts = computed<Record<TokenStatus, number>>(() => {
  const value: Record<TokenStatus, number> = {
    correct: 0,
    spelling_error: 0,
    grammar_form_error: 0,
    missing: 0,
    extra: 0,
  }
  for (const token of props.result.tokens ?? []) {
    if (token.status in value) value[token.status] += 1
  }
  return value
})

const countItems = computed(() =>
  STATUS_ORDER.map((status) => ({
    status,
    count: counts.value[status],
    label: STATUS_META[status].label,
    description: STATUS_META[status].description,
  })),
)

const accuracyValue = computed(() => {
  const raw = Number(props.result.accuracy)
  return clamp(Number.isFinite(raw) ? raw : 0, 0, 100)
})

const accuracyText = computed(() => formatAccuracy(accuracyValue.value))

const accuracyTone = computed<'high' | 'mid' | 'low'>(() => {
  if (accuracyValue.value >= 85) return 'high'
  if (accuracyValue.value >= 60) return 'mid'
  return 'low'
})

const ringColor = computed(() => {
  if (accuracyTone.value === 'high') return '#3b82f6'
  if (accuracyTone.value === 'mid') return '#60a5fa'
  return '#2563eb'
})

const ringBackground = computed(
  () => `conic-gradient(${ringColor.value} ${accuracyValue.value * 3.6}deg, var(--bg-subtle) 0deg)`,
)

const accuracyNote = computed(() => {
  if (accuracyValue.value >= 100) return '全对，这一句听得很干净。'
  if (accuracyTone.value === 'high') return '听得很准，保持这个节奏。'
  if (accuracyTone.value === 'mid') return '大部分都抓住了，再磨一下细节。'
  return '已核对，可加入复习后继续练习。'
})

const renderedTokens = computed(() =>
  (props.result.tokens ?? [])
    .map((token, index) => {
      const word = tokenDisplayWord(token)
      const clickable = token.status !== 'correct' && word.length > 0
      const added = clickable && addedSet.value.has(word.toLowerCase())
      let ariaLabel = ''
      if (clickable) {
        const meta = STATUS_META[token.status] ?? STATUS_META.spelling_error
        const prefix =
          token.status === 'extra'
            ? '查看多写的'
            : token.status === 'missing'
              ? '查看漏写的'
              : '查看'
        ariaLabel = `${prefix} ${word} 的释义（${meta.action}）${added ? '，已加入错词本' : ''}`
      }
      return {
        token,
        index,
        word,
        clickable,
        added,
        ariaLabel,
        title: clickable
          ? `${STATUS_META[token.status]?.description ?? ''}${added ? ' · 已加入错词本' : ''}`
          : '',
      }
    })
    .filter((item) => item.word.length > 0),
)

function handleSelect(token: DiffToken): void {
  if (token.status === 'correct') return
  emit('select-token', token)
}
</script>

<template>
  <section class="diff-viewer" aria-label="听写批改结果" aria-live="polite">
    <header class="diff-head">
      <div class="diff-score">
        <div
          class="diff-ring"
          :class="`diff-ring--${accuracyTone}`"
          :style="{ background: ringBackground }"
          role="img"
          :aria-label="`本句准确率 ${accuracyText}%`"
        >
          <div class="diff-ring__inner">
            <span class="diff-ring__num font-display">{{ accuracyText }}</span>
            <span class="diff-ring__unit">%</span>
          </div>
        </div>
        <div class="diff-score__copy">
          <p class="eyebrow">得分</p>
          <p class="diff-score__title font-editorial">本句准确率</p>
          <p class="diff-score__note text-pretty">{{ accuracyNote }}</p>
        </div>
      </div>

      <ul class="diff-counts" aria-label="逐项错误计数">
        <li
          v-for="item in countItems"
          :key="item.status"
          class="diff-count"
          :class="`diff-count--${item.status}`"
          :title="item.description"
        >
          <span class="diff-count__dot" aria-hidden="true"></span>
          <span class="diff-count__num tabular-nums">{{ item.count }}</span>
          <span class="diff-count__label">{{ item.label }}</span>
        </li>
      </ul>
    </header>

    <div v-if="renderedTokens.length > 0" class="diff-tokens" role="group" aria-label="逐词批改">
      <template v-for="item in renderedTokens" :key="item.index">
        <button
          v-if="item.clickable"
          type="button"
          class="diff-token"
          :class="[`diff-token--${item.token.status}`, { 'is-added': item.added }]"
          :data-status="item.token.status"
          :data-added="item.added ? 'true' : undefined"
          :aria-label="item.ariaLabel"
          :title="item.title"
          @click="handleSelect(item.token)"
        >
          <span v-if="item.token.status === 'missing'" class="diff-token__plus" aria-hidden="true"
            >+</span
          >
          <span class="diff-token__word">{{ item.word }}</span>
          <span v-if="item.added" class="diff-token__check" aria-hidden="true">
            <Check :size="11" :stroke-width="3.2" />
          </span>
        </button>
        <span
          v-else
          class="diff-token diff-token--correct"
          :data-status="item.token.status"
          :title="item.title || undefined"
        >
          <span class="diff-token__word">{{ item.word }}</span>
        </span>
      </template>
    </div>

    <p v-else class="diff-empty">本句没有可批改的单词</p>
  </section>
</template>

<style scoped>
.diff-viewer {
  width: 100%;
}

.diff-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 16px 22px;
}

.diff-score {
  display: flex;
  align-items: center;
  gap: 15px;
  min-width: 0;
}

.diff-ring {
  display: grid;
  flex: none;
  place-items: center;
  width: 104px;
  height: 104px;
  border-radius: 999px;
}

.diff-ring__inner {
  display: flex;
  align-items: baseline;
  justify-content: center;
  width: 84px;
  height: 84px;
  padding-top: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
}

.diff-ring__num {
  color: var(--text-primary);
  font-size: 33px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  line-height: 78px;
  letter-spacing: -0.03em;
}

.diff-ring__unit {
  margin-left: 1px;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 700;
  line-height: 1;
}

.diff-score__copy {
  min-width: 0;
}

.diff-score__copy .eyebrow {
  font-size: 10px;
  color: var(--text-secondary);
}

.diff-score__title {
  margin-top: 6px;
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 600;
  line-height: 1.2;
  letter-spacing: -0.015em;
}

.diff-score__note {
  margin-top: 6px;
  max-width: 15em;
  color: var(--text-secondary);
  font-size: 11.5px;
  line-height: 1.65;
}

.diff-counts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.diff-count {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  white-space: nowrap;
}

.diff-count__dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: #9fbdaf;
}

.diff-count__num {
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 800;
  line-height: 1;
}

.diff-count__label {
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.02em;
  line-height: 1;
}

.diff-count--correct {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--sem-ok);
}
.diff-count--correct .diff-count__dot {
  background: var(--accent);
}

.diff-count--spelling_error {
  border-color: #ffe2d9;
  background: rgba(244, 63, 94, 0.1);
  color: var(--accent);
}
.diff-count--spelling_error .diff-count__dot {
  background: var(--accent);
}

.diff-count--grammar_form_error {
  border-color: #f8e9c6;
  background: #fdf5e3;
  color: var(--accent);
}
.diff-count--grammar_form_error .diff-count__dot {
  background: var(--accent);
}

.diff-count--missing {
  border-color: rgba(200, 77, 53, 0.18);
  background: var(--bg-surface);
  color: var(--accent);
}
.diff-count--missing .diff-count__dot {
  background: transparent;
  border: 1.5px solid var(--accent);
}

.diff-count--extra {
  border-color: #e7e0ef;
  background: #f4f0f8;
  color: var(--sem-violet);
}
.diff-count--extra .diff-count__dot {
  background: #9585ad;
}

.diff-tokens {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 7px;
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px dashed var(--border-subtle);
}

.diff-token {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 36px;
  padding: 6px 11px;
  border: 1px solid transparent;
  border-radius: 11px;
  font-size: 16.5px;
  font-weight: 600;
  line-height: 1.3;
  letter-spacing: -0.005em;
  text-align: left;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease;
}

button.diff-token {
  cursor: pointer;
}

button.diff-token:hover {
  border-color: var(--border-strong);
}

button.diff-token:active {
  transform: translateY(0) scale(0.98);
}

.diff-token--correct {
  background: #eef5f0;
  color: var(--sem-ok);
}

.diff-token--spelling_error {
  border-color: #ffd4c7;
  background: #ffeae3;
  color: var(--accent);
}
button.diff-token--spelling_error:hover {
  border-color: #f0b3a2;
  background: #ffe1d7;
}
.diff-token--spelling_error .diff-token__word {
  text-decoration: underline wavy var(--accent) 1.5px;
  text-underline-offset: 4px;
}

.diff-token--grammar_form_error {
  border-color: #f6e1b0;
  background: #fdf2d9;
  color: var(--sem-warn);
}
button.diff-token--grammar_form_error:hover {
  border-color: #e9cc85;
  background: #fbeaca;
}
.diff-token--grammar_form_error .diff-token__word {
  text-decoration: underline wavy var(--accent) 1.5px;
  text-underline-offset: 4px;
}

.diff-token--missing {
  padding-left: 8px;
  border: 1.5px dashed #e79a86;
  background: var(--bg-surface);
  color: var(--accent);
}
button.diff-token--missing:hover {
  border-color: #d97660;
  background: rgba(244, 63, 94, 0.1);
}
.diff-token__plus {
  margin-right: 1px;
  color: var(--accent);
  font-size: 12px;
  font-weight: 800;
  line-height: 1;
}

.diff-token--extra {
  border-color: #e0d7eb;
  background: #efeaf5;
  color: var(--sem-violet);
}
button.diff-token--extra:hover {
  border-color: #cdc0df;
  background: #e8e1f1;
}
.diff-token--extra .diff-token__word {
  text-decoration: line-through;
  text-decoration-thickness: 1.5px;
}

.diff-token__check {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  margin-left: 2px;
  border: 1px solid var(--bg-surface);
  border-radius: 999px;
  background: var(--accent);
  color: #ffffff;
}

.diff-empty {
  margin-top: 18px;
  padding: 20px 16px;
  border: 1px dashed var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-size: 13px;
  text-align: center;
}

@media (max-width: 640px) {
  .diff-head {
    gap: 14px;
  }
  .diff-ring {
    width: 88px;
    height: 88px;
  }
  .diff-ring__inner {
    width: 72px;
    height: 72px;
  }
  .diff-ring__num {
    font-size: 28px;
    line-height: 66px;
  }
  .diff-ring__unit {
    font-size: 11px;
  }
  .diff-score {
    gap: 11px;
  }
  .diff-score__title {
    font-size: 17px;
  }
  .diff-score__note {
    font-size: 11px;
  }
  .diff-count {
    height: 28px;
    padding: 0 7px;
    gap: 4px;
  }
  .diff-count__label {
    font-size: 10px;
  }
  .diff-tokens {
    gap: 6px;
    margin-top: 15px;
    padding-top: 13px;
  }
  .diff-token {
    min-height: 34px;
    padding: 5px 9px;
    border-radius: 10px;
    font-size: 15px;
  }
}
</style>
