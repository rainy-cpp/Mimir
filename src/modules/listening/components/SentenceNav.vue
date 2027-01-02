<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { Check } from 'lucide-vue-next'
import type { SentenceProgress, SentenceSegment } from '@/types/core'
import { formatTime, pad2 } from '@/utils/format'
import { blurOnPointerClick } from '@/utils/keyboard'

const props = withDefaults(
  defineProps<{
    sentences: SentenceSegment[]
    currentIndex: number
    progressBySeq: Record<number, SentenceProgress>
    practicedCount: number
    embedded?: boolean
  }>(),
  { embedded: false },
)

const emit = defineEmits<{
  select: [index: number]
}>()

const listRef = ref<HTMLOListElement | null>(null)

watch(
  () => props.currentIndex,
  async () => {
    await nextTick()
    const active = listRef.value?.querySelector('.sentence-row.is-current')
    active?.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
  },
)

function select(index: number, event: MouseEvent): void {
  blurOnPointerClick(event)
  if (index === props.currentIndex) {
    emit('select', index)
    return
  }
  emit('select', index)
}

function rowLabel(sentence: SentenceSegment, index: number): string {
  const done = Boolean(props.progressBySeq[sentence.seqIndex])
  const current = index === props.currentIndex
  const duration = formatTime(sentence.endMs - sentence.startMs)
  return `第 ${index + 1} 句，时长 ${duration}，${done ? '已练' : '未练'}${current ? '，当前句' : ''}`
}
</script>

<template>
  <section
    class="sentence-nav"
    :class="embedded ? 'sentence-nav--embedded' : 'paper-card'"
    aria-labelledby="sentence-nav-title"
  >
    <header v-if="!embedded" class="sentence-nav__head">
      <div>
        <p class="eyebrow">句子</p>
        <h2 id="sentence-nav-title" class="sentence-nav__title font-editorial">本段句子</h2>
      </div>
      <span class="sentence-nav__count">
        已练 <b class="tabular-nums">{{ practicedCount }}</b> / {{ sentences.length }}
      </span>
    </header>

    <ol ref="listRef" class="sentence-nav__list scroll-soft">
      <li v-for="(sentence, index) in sentences" :key="sentence.id">
        <button
          type="button"
          class="sentence-row"
          :class="{
            'is-current': index === currentIndex,
            'is-practiced': Boolean(progressBySeq[sentence.seqIndex]),
          }"
          :aria-current="index === currentIndex ? 'true' : undefined"
          :aria-label="rowLabel(sentence, index)"
          @click="select(index, $event)"
        >
          <span class="sentence-row__index tabular-nums">{{ pad2(index + 1) }}</span>
          <span
            class="sentence-row__state"
            :class="{ 'is-done': Boolean(progressBySeq[sentence.seqIndex]) }"
            aria-hidden="true"
          >
            <Check v-if="progressBySeq[sentence.seqIndex]" :size="11" :stroke-width="3" />
            <span v-else-if="index === currentIndex" class="sentence-row__dot"></span>
            <span v-else class="sentence-row__ring"></span>
          </span>
          <span class="sentence-row__label">第 {{ index + 1 }} 句</span>
          <span class="sentence-row__duration tabular-nums">
            {{ formatTime(sentence.endMs - sentence.startMs) }}
          </span>
        </button>
      </li>
    </ol>

    <slot name="footer" />
  </section>
</template>

<style scoped>
.sentence-nav {
  padding: 14px 12px 10px;
  border-radius: 22px;
}

.sentence-nav--embedded {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  padding: 0;
  border: none;
  background: transparent;
}

.sentence-nav--embedded .sentence-nav__list {
  max-height: none;
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.sentence-nav__head {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 10px;
  padding: 0 8px 8px;
}

.sentence-nav__title {
  margin-top: 6px;
  color: var(--text-primary);
  font-size: 20px;
  font-weight: 600;
  line-height: 1.2;
  letter-spacing: -0.015em;
}

.sentence-nav__count {
  flex: none;
  margin-bottom: 2px;
  padding: 4px 8px;
  border-radius: 999px;
  background: var(--bg-sidebar);
  border: 1px solid var(--border-subtle);
  color: var(--text-secondary);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.sentence-nav__count b {
  color: var(--text-primary);
}

.sentence-nav__list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 334px;
  overflow-y: auto;
  padding-right: 2px;
}

.sentence-row {
  display: grid;
  grid-template-columns: 24px 18px minmax(0, 1fr) auto;
  align-items: center;
  gap: 7px;
  width: 100%;
  min-height: 38px;
  padding: 4px 9px;
  border-radius: 12px;
  color: var(--text-primary);
  text-align: left;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.sentence-row:hover {
  background: var(--bg-subtle);
}

.sentence-row.is-practiced:not(.is-current) .sentence-row__label {
  color: var(--text-primary);
}

.sentence-row.is-current {
  background: var(--hero-bg);
  color: #ffffff;
}

.sentence-row__index {
  color: var(--text-muted);
  font-size: 10px;
  font-weight: 700;
  letter-spacing: 0.05em;
}

.sentence-row.is-current .sentence-row__index {
  color: var(--accent);
}

.sentence-row__state {
  display: grid;
  place-items: center;
  width: 17px;
  height: 17px;
  border-radius: 999px;
  color: var(--accent);
}

.sentence-row__state.is-done {
  background: var(--accent-soft);
}

.sentence-row.is-current .sentence-row__state.is-done {
  background: rgba(239, 203, 119, 0.92);
  color: var(--text-primary);
}

.sentence-row__dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--accent);
}

.sentence-row.is-current .sentence-row__dot {
  background: var(--hero-accent);
}

.sentence-row__ring {
  width: 6px;
  height: 6px;
  border: 1.5px solid var(--border-strong);
  border-radius: 999px;
}

.sentence-row__label {
  overflow: hidden;
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.3;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sentence-row__duration {
  color: var(--text-muted);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.02em;
}

.sentence-row.is-current .sentence-row__duration {
  color: var(--hero-muted);
}

@media (max-width: 640px) {
  .sentence-row {
    min-height: 46px;
    grid-template-columns: 24px 18px minmax(0, 1fr) auto;
  }
  .sentence-row__label {
    font-size: 13px;
  }
  .sentence-nav__list {
    max-height: 364px;
  }
}
</style>
