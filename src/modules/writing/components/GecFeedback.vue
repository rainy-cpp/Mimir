<script setup lang="ts">
/**
 * 本地 GEC 结果展示（单句仿写 / 题材进阶 / 自由短文共用）。
 * - 原文用 UTF-16 slice 分段高亮（绝不 v-html）；先按 startChar 排序并处理重叠/越界。
 * - 建议 chip：空字符串显示「删除」；点击 emit apply(index, suggestion)。
 * - 「加入错词本」：已加入集合由父级传入（addedWords），映射 errorType 后 emit add-word。
 */
import { computed } from 'vue'
import { ArrowRight, Check, Info, LoaderCircle } from 'lucide-vue-next'
import {
  GEC_ISSUE_TYPE_LABELS,
  countWords,
  mapGecToMistake,
  type WritingMistakeErrorType,
} from '../utils'
import type { GecIssue } from '@/types/writing'

const props = withDefaults(
  defineProps<{
    text: string
    issues: GecIssue[]
    addedWords?: string[]
    loading?: boolean
    stale?: boolean
  }>(),
  { addedWords: () => [], loading: false, stale: false },
)

const emit = defineEmits<{
  apply: [index: number, suggestion: string]
  'add-word': [word: string, errorType: WritingMistakeErrorType]
}>()

interface PreviewSegment {
  before: string
  issue: string
  issueType: string
  index: number
}

const wordCount = computed(() => countWords(props.text))
const issueCount = computed(() => props.issues.length)

const addedSet = computed(
  () => new Set((props.addedWords ?? []).map((word) => word.trim().toLowerCase())),
)

function isAdded(issue: GecIssue): boolean {
  return addedSet.value.has(issue.originalText.trim().toLowerCase())
}

/** 原文高亮：按 startChar 排序，忽略越界/空区间，重叠部分合并到前一条高亮。 */
const segments = computed<PreviewSegment[]>(() => {
  const text = props.text ?? ''
  const length = text.length
  const ordered = props.issues
    .map((issue, index) => ({ issue, index }))
    .filter(({ issue }) => {
      const start = Number.isFinite(issue.startChar) ? issue.startChar : -1
      const end = Number.isFinite(issue.endChar) ? issue.endChar : -1
      return start >= 0 && end > start && start < length
    })
    .sort((a, b) => a.issue.startChar - b.issue.startChar)

  const result: PreviewSegment[] = []
  let cursor = 0
  for (const { issue, index } of ordered) {
    const start = Math.max(cursor, Math.min(length, Math.trunc(issue.startChar)))
    const end = Math.max(start, Math.min(length, Math.trunc(issue.endChar)))
    if (end <= start) continue
    result.push({
      before: text.slice(cursor, start),
      issue: text.slice(start, end),
      issueType: issue.issueType,
      index,
    })
    cursor = end
  }
  const tail = text.slice(cursor)
  if (tail) result.push({ before: tail, issue: '', issueType: '', index: -1 })
  return result
})

function issueTypeLabel(issue: GecIssue): string {
  return GEC_ISSUE_TYPE_LABELS[issue.issueType] ?? issue.issueType
}

function handleApply(index: number, suggestion: string): void {
  if (props.loading || props.stale) return
  emit('apply', index, suggestion)
}

function handleAdd(issue: GecIssue): void {
  if (isAdded(issue)) return
  emit('add-word', issue.originalText, mapGecToMistake(issue.issueType))
}
</script>

<template>
  <section class="gec-feedback" aria-label="本地纠错结果">
    <div v-if="loading" class="gec-loading" role="status" aria-live="polite">
      <LoaderCircle :size="17" class="animate-spin" aria-hidden="true" />
      <div>
        <p class="gec-loading__title">正在做本地拼写与语法检查…</p>
        <p class="gec-loading__hint">离线引擎 harper-core 通常只需片刻。</p>
      </div>
    </div>

    <template v-else>
      <header class="gec-head">
        <div class="gec-summary" role="status" aria-live="polite">
          <span class="gec-engine">
            <span class="gec-engine__dot" aria-hidden="true"></span>
            本地语法检查
          </span>
          <span class="gec-summary__meta">
            {{ wordCount }} 词 ·
            {{ issueCount > 0 ? `${issueCount} 处问题` : '未发现明显语法或拼写问题' }}
          </span>
        </div>
        <span v-if="issueCount > 0" class="gec-count" :aria-label="`${issueCount} 处问题`">
          {{ issueCount }}
        </span>
      </header>

      <p v-if="stale" class="gec-stale" role="status">
        <Info :size="13" :stroke-width="2" aria-hidden="true" />
        内容已修改，请重新检查后再应用建议；下面仍保留上一次的检查结果。
      </p>

      <template v-if="issueCount > 0">
        <p v-if="text" class="gec-preview" aria-label="本地纠错高亮">
          <template v-for="(segment, segmentIndex) in segments" :key="segmentIndex">
            <span>{{ segment.before }}</span>
            <mark
              v-if="segment.issue"
              class="gec-preview__mark"
              :class="`gec-preview__mark--${segment.issueType}`"
              >{{ segment.issue }}</mark
            >
          </template>
        </p>

        <ul class="gec-issues" aria-label="本地纠错问题列表">
          <li
            v-for="(issue, index) in issues"
            :key="`${index}-${issue.startChar}-${issue.endChar}`"
            class="gec-issue"
            :class="`gec-issue--${issue.issueType}`"
            :data-issue-index="index"
          >
            <div class="gec-issue__head">
              <span class="gec-issue__type">{{ issueTypeLabel(issue) }}</span>
              <span class="gec-issue__original">{{ issue.originalText || '（空）' }}</span>
              <button
                type="button"
                class="gec-add"
                :class="{ 'is-added': isAdded(issue) }"
                :aria-label="`加入错词本：${issue.originalText}`"
                :disabled="isAdded(issue)"
                @click="handleAdd(issue)"
              >
                <Check v-if="isAdded(issue)" :size="12" :stroke-width="2.6" aria-hidden="true" />
                {{ isAdded(issue) ? '已加入' : '加入错词本' }}
              </button>
            </div>
            <p class="gec-issue__message">{{ issue.message }}</p>
            <div
              v-if="issue.suggestions.length > 0"
              class="gec-suggestions"
              role="group"
              :aria-label="`修改建议：${issue.originalText}`"
            >
              <button
                v-for="(suggestion, suggestionIndex) in issue.suggestions"
                :key="suggestionIndex"
                type="button"
                class="gec-suggestion"
                :class="{ 'is-delete': suggestion === '' }"
                :disabled="loading || stale"
                :aria-label="`应用建议：${suggestion === '' ? '删除' : suggestion}（${issue.originalText}）`"
                @click="handleApply(index, suggestion)"
              >
                <span class="gec-suggestion__text">{{
                  suggestion === '' ? '删除' : suggestion
                }}</span>
                <ArrowRight :size="11" :stroke-width="2.2" aria-hidden="true" />
              </button>
            </div>
          </li>
        </ul>
      </template>

      <p v-else class="gec-clean">
        <span class="gec-clean__icon" aria-hidden="true"
          ><Check :size="13" :stroke-width="2.6"
        /></span>
        未发现明显语法或拼写问题。可以继续提交 AI 点评，或换个更地道的表达。
      </p>
    </template>
  </section>
</template>

<style scoped>
.gec-feedback {
  padding: 13px 14px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 18px;
  background: var(--bg-surface);
}

.gec-loading {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 4px 2px;
  color: var(--text-secondary);
}

.gec-loading > svg {
  flex: none;
  margin-top: 2px;
  color: var(--accent);
}

.gec-loading__title {
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 700;
}

.gec-loading__hint {
  margin-top: 3px;
  font-size: 10px;
  line-height: 1.6;
}

.gec-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.gec-summary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 9px;
  min-width: 0;
}

.gec-engine {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 23px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 700;
  letter-spacing: 0.01em;
  white-space: nowrap;
}

.gec-engine__dot {
  width: 5px;
  height: 5px;
  border-radius: 999px;
  background: var(--accent);
}

.gec-summary__meta {
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.gec-count {
  display: grid;
  flex: none;
  place-items: center;
  min-width: 22px;
  height: 22px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: #c55038;
  font-size: 9.5px;
  font-weight: 800;
}

.gec-stale {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-top: 9px;
  padding: 7px 9px;
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--sem-warn);
  font-size: 9.5px;
  line-height: 1.6;
}

.gec-stale svg {
  flex: none;
  margin-top: 2px;
}

.gec-preview {
  margin-top: 10px;
  padding: 10px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 14px;
  line-height: 1.9;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.gec-preview__mark {
  padding: 1px 2px;
  border-radius: 4px;
  background: var(--accent-soft);
  color: inherit;
  text-decoration: underline wavy rgba(200, 77, 53, 0.66);
  text-underline-offset: 4px;
}

.gec-preview__mark--grammar {
  background: var(--accent-soft);
  text-decoration-color: rgba(154, 113, 31, 0.7);
}

.gec-preview__mark--style {
  background: var(--accent-soft);
  text-decoration-color: var(--accent-soft);
}

.gec-preview__mark--punctuation {
  background: rgba(90, 110, 160, 0.12);
  text-decoration-color: rgba(90, 110, 160, 0.6);
}

.gec-issues {
  display: flex;
  flex-direction: column;
  gap: 7px;
  margin-top: 10px;
}

.gec-issue {
  padding: 9px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
}

.gec-issue__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 7px;
}

.gec-issue__type {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: #b34a34;
  font-size: 8.5px;
  font-weight: 700;
  white-space: nowrap;
}

.gec-issue--grammar .gec-issue__type {
  background: var(--accent-soft);
  color: var(--accent);
}

.gec-issue--style .gec-issue__type {
  background: var(--accent-soft);
  color: var(--accent);
}

.gec-issue--punctuation .gec-issue__type {
  background: rgba(90, 110, 160, 0.12);
  color: var(--sem-violet);
}

.gec-issue__original {
  color: var(--text-primary);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 13px;
  font-weight: 600;
  line-height: 1.35;
  overflow-wrap: anywhere;
}

.gec-add {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 24px;
  margin-left: auto;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 8.5px;
  font-weight: 600;
  white-space: nowrap;
  transition:
    background-color 0.2s ease,
    color 0.2s ease,
    border-color 0.2s ease;
}

.gec-add:hover:not(:disabled) {
  border-color: rgba(200, 77, 53, 0.22);
  background: #fff3ee;
  color: #b34a34;
}

.gec-add.is-added {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.gec-issue__message {
  margin-top: 5px;
  color: var(--text-secondary);
  font-size: 10px;
  line-height: 1.65;
}

.gec-suggestions {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-top: 7px;
}

.gec-suggestion {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  min-height: 28px;
  padding: 4px 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.3;
  overflow-wrap: anywhere;
  transition:
    background-color 0.2s ease,
    border-color 0.2s ease,
    transform 0.18s ease;
}

.gec-suggestion:hover:not(:disabled) {
  transform: translateY(-1px);
  border-color: var(--accent-border);
  background: #fff7f3;
}

.gec-suggestion:disabled {
  cursor: not-allowed;
  opacity: 0.45;
}

.gec-suggestion.is-delete {
  color: #a44935;
}

.gec-suggestion svg {
  flex: none;
  color: var(--accent);
}

.gec-clean {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  margin-top: 9px;
  color: var(--text-secondary);
  font-size: 10.5px;
  line-height: 1.65;
}

.gec-clean__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 20px;
  height: 20px;
  margin-top: 1px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
}

@media (prefers-reduced-motion: reduce) {
  .gec-suggestion:hover:not(:disabled) {
    transform: none;
  }
}
</style>
