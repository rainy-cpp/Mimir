<script setup lang="ts">
/**
 * 口语训练 Hub（#/speaking）：3 个模式 —— 自由对话 / 雅思模拟考 / 读音纠正。
 * 使用 v-show 保留各模式输入、录音状态与对话；仅当前 FreeTalkView 通过 :active 响应空格快捷键，
 * 两个实例的流式事件都按各自 sessionId 过滤，互不干扰。页头 h1 仅此一处，子视图不再重复大标题。
 *
 * 离线语音模型管理（原「模型管理」页签）已移到 设置 → 口语模型（#/speaking-settings）；
 * 子视图的 go-models 与页头「模型设置」都导航过去。支持 #/speaking?tab=pron（或 tab=free /
 * tab=mock）直接打开对应页签：设置里的「去读音纠正」会带 tab=pron 跳转过来。
 */
import { computed, nextTick, ref, watch } from 'vue'
import type { Component } from 'vue'
import {
  ArrowUpRight,
  AudioLines,
  ClipboardCheck,
  Info,
  MessageCircleMore,
  Settings2,
  Sparkles,
  Timer,
  X,
} from 'lucide-vue-next'
import PageHeader from '@/components/PageHeader.vue'
import { useAppStore } from '@/stores/app'
import { useBooksStore } from '@/stores/books'
import FreeTalkView from './FreeTalkView.vue'
import Part2TimerView from './Part2TimerView.vue'
import PronDrillView from './PronDrillView.vue'

type SpeakingHubMode = 'free' | 'mock' | 'part2' | 'pron'

const HUB_MODES: readonly SpeakingHubMode[] = ['free', 'mock', 'part2', 'pron']

/** 读取 hash 查询串里的 tab（#/speaking?tab=pron）；未知值（含旧 models）回退自由对话。 */
function initialModeFromHash(): SpeakingHubMode {
  if (typeof window === 'undefined') return 'free'
  const query = window.location.hash.split('?')[1] ?? ''
  const tab = new URLSearchParams(query).get('tab')
  return (HUB_MODES as readonly string[]).includes(tab ?? '') ? (tab as SpeakingHubMode) : 'free'
}

interface ModeTab {
  id: SpeakingHubMode
  index: string
  label: string
  en: string
  desc: string
  note: string
  icon: Component
}

const MODES: ModeTab[] = [
  {
    id: 'free',
    index: '01',
    label: '自由对话',
    en: 'FREE TALK',
    desc: '想聊什么就聊什么，AI 陪你自然开口。',
    note: '选择「朋友」或「语法伙伴」，按空格或点麦克风开始说，也可以直接输入英文；每轮会显示语速、最长停顿与口头禅。',
    icon: MessageCircleMore,
  },
  {
    id: 'mock',
    index: '02',
    label: '雅思模拟考',
    en: 'IELTS MOCK',
    desc: 'Part 1–3 全真流程，按考官节奏练一轮。',
    note: '角色固定为考官，可选 Part 1 / 2 / 3；Part 2 提供 1 分钟准备、2 分钟作答的题卡。结束后只生成本地指标小结，不调用 AI 点评。',
    icon: ClipboardCheck,
  },
  {
    id: 'part2',
    index: '03',
    label: 'Part 2 计时',
    en: 'PART 2 TIMER',
    desc: '1 分钟准备 + 2 分钟作答。',
    note: 'Part 2 题卡倒计时与离线转写。',
    icon: Timer,
  },
  {
    id: 'pron',
    index: '04',
    label: '读音纠正',
    en: 'PRONUNCIATION',
    desc: '逐音标对比，找出每个读不准的音。',
    note: '选择目标句或单词跟读，离线评估音素、重音与音高曲线；标红的音素就是需要重点重练的位置。',
    icon: AudioLines,
  },
]

const app = useAppStore()
const booksStore = useBooksStore()
const mode = ref<SpeakingHubMode>(booksStore.pendingSpeakingSet ? 'mock' : initialModeFromHash())
const activeMode = computed<ModeTab>(
  () => MODES.find((item) => item.id === mode.value) ?? MODES[0]!,
)

watch(
  () => booksStore.pendingSpeakingSet,
  (set) => {
    if (set) mode.value = 'mock'
  },
)

function selectMode(next: SpeakingHubMode): void {
  if (next === mode.value) return
  mode.value = next
}

/** 模型管理已迁到 设置 → 口语模型；子视图的 go-models 与页头入口都走这里。 */
function goModelSettings(): void {
  app.navigate('speaking-settings')
}

function focusTab(index: number): void {
  const target = MODES[index]
  if (!target) return
  selectMode(target.id)
  void nextTick(() => {
    document.getElementById(`speaking-tab-${target.id}`)?.focus()
  })
}

function onTabKeydown(event: KeyboardEvent, index: number): void {
  if (event.key === 'ArrowRight') {
    event.preventDefault()
    focusTab((index + 1) % MODES.length)
  } else if (event.key === 'ArrowLeft') {
    event.preventDefault()
    focusTab((index - 1 + MODES.length) % MODES.length)
  } else if (event.key === 'Home') {
    event.preventDefault()
    focusTab(0)
  } else if (event.key === 'End') {
    event.preventDefault()
    focusTab(MODES.length - 1)
  }
}
</script>

<template>
  <div class="speaking-hub" :data-mode="mode">
    <PageHeader title="口语训练">
      <template #actions>
        <span class="speaking-header-pill">
          <Sparkles :size="13" :stroke-width="1.9" aria-hidden="true" />
          离线语音识别 · AI 实时陪练
        </span>
        <button type="button" class="speaking-model-settings-link" @click="goModelSettings">
          <Settings2 :size="14" :stroke-width="1.9" aria-hidden="true" />
          模型设置
          <ArrowUpRight :size="13" :stroke-width="2" aria-hidden="true" />
        </button>
      </template>
    </PageHeader>

    <!-- 三种模式导览 / 切换 -->
    <div class="speaking-switch" role="tablist" aria-label="口语训练模式">
      <button
        v-for="(item, index) in MODES"
        :id="`speaking-tab-${item.id}`"
        :key="item.id"
        type="button"
        role="tab"
        class="speaking-mode"
        :class="{ 'is-active': mode === item.id }"
        :aria-selected="mode === item.id"
        :aria-controls="`speaking-panel-${item.id}`"
        :tabindex="mode === item.id ? 0 : -1"
        @click="selectMode(item.id)"
        @keydown="onTabKeydown($event, index)"
      >
        <span class="speaking-mode__icon" aria-hidden="true">
          <component :is="item.icon" :size="20" :stroke-width="1.75" />
        </span>
        <span class="speaking-mode__body">
          <span class="speaking-mode__eyebrow">
            <span class="speaking-mode__index tabular-nums">{{ item.index }}</span>
            <span>{{ item.en }}</span>
          </span>
          <span class="speaking-mode__label font-editorial">{{ item.label }}</span>
          <span class="speaking-mode__desc">{{ item.desc }}</span>
        </span>
        <ArrowUpRight
          class="speaking-mode__arrow"
          :size="15"
          :stroke-width="1.9"
          aria-hidden="true"
        />
      </button>
    </div>

    <p class="speaking-mode-note sr-only" role="status" aria-live="polite">
      <Info :size="13" :stroke-width="1.9" aria-hidden="true" />
      <span>
        <b>{{ activeMode.label }}</b> · {{ activeMode.note }}
        <span class="speaking-mode-note__models"
          >离线语音模型已移到「设置 → 口语模型」，可在那里下载、导入或卸载内存。</span
        >
      </span>
    </p>

    <!-- 面板（v-show 保留输入、对话与录音上下文；:active 仅让当前自由对话响应空格录音） -->
    <div class="speaking-panels">
      <section
        id="speaking-panel-free"
        v-show="mode === 'free'"
        role="tabpanel"
        aria-labelledby="speaking-tab-free"
        class="speaking-panel"
      >
        <FreeTalkView mode="free" :active="mode === 'free'" @go-models="goModelSettings" />
      </section>
      <section
        id="speaking-panel-mock"
        v-show="mode === 'mock'"
        role="tabpanel"
        aria-labelledby="speaking-tab-mock"
        class="speaking-panel"
      >
        <div v-if="booksStore.pendingSpeakingSet" class="bank-speaking-card">
          <div class="bank-speaking-card__head">
            <div class="bank-speaking-card__meta">
              <span class="bank-speaking-badge">{{ booksStore.pendingSpeakingSet.unitLabel }}</span>
              <strong>{{ booksStore.pendingSpeakingSet.title }}</strong>
            </div>
            <button
              type="button"
              class="bank-speaking-close"
              aria-label="关闭题库口语参考卡"
              @click="booksStore.clearPendingSpeakingSet()"
            >
              <X :size="14" />
            </button>
          </div>
          <div class="bank-speaking-grid">
            <div
              v-if="booksStore.pendingSpeakingSet.part1Questions.length"
              class="bank-speaking-col"
            >
              <h4>Part 1</h4>
              <ul>
                <li v-for="(q, idx) in booksStore.pendingSpeakingSet.part1Questions" :key="idx">
                  {{ q }}
                </li>
              </ul>
            </div>
            <div
              v-if="booksStore.pendingSpeakingSet.part2CueCard"
              class="bank-speaking-col bank-speaking-col--cue"
            >
              <h4>Part 2 Cue Card</h4>
              <p>{{ booksStore.pendingSpeakingSet.part2CueCard }}</p>
            </div>
            <div
              v-if="booksStore.pendingSpeakingSet.part3Questions.length"
              class="bank-speaking-col"
            >
              <h4>Part 3</h4>
              <ul>
                <li v-for="(q, idx) in booksStore.pendingSpeakingSet.part3Questions" :key="idx">
                  {{ q }}
                </li>
              </ul>
            </div>
          </div>
        </div>
        <FreeTalkView mode="mock" :active="mode === 'mock'" @go-models="goModelSettings" />
      </section>
      <section
        id="speaking-panel-part2"
        v-show="mode === 'part2'"
        role="tabpanel"
        aria-labelledby="speaking-tab-part2"
        class="speaking-panel"
      >
        <Part2TimerView @go-models="goModelSettings" />
      </section>
      <section
        id="speaking-panel-pron"
        v-show="mode === 'pron'"
        role="tabpanel"
        aria-labelledby="speaking-tab-pron"
        class="speaking-panel"
      >
        <PronDrillView @go-models="goModelSettings" />
      </section>
    </div>
  </div>
</template>

<style scoped>
.speaking-hub {
  display: flex;
  flex-direction: column;
  gap: 11px;
  min-width: 0;
}

.speaking-header-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 9.5px;
  font-weight: 600;
  white-space: nowrap;
}

.speaking-header-pill svg {
  color: var(--accent);
}

.speaking-model-settings-link {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 10.5px;
  font-weight: 700;
  white-space: nowrap;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.speaking-model-settings-link:hover {
  border-color: var(--border-strong);
  background: var(--bg-surface);
  color: var(--text-primary);
}

.speaking-model-settings-link svg:first-child {
  color: var(--text-secondary);
}

.speaking-model-settings-link svg:last-child {
  color: var(--accent);
}

/* mode switch */

.speaking-switch {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 7px;
  padding: 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 23px;
  background: var(--bg-surface);
}

.speaking-mode {
  position: relative;
  display: flex;
  align-items: flex-start;
  gap: 9px;
  min-width: 0;
  min-height: 62px;
  padding: 10px 10px 10px 11px;
  border: 1px solid transparent;
  border-radius: 17px;
  color: var(--text-secondary);
  text-align: left;
  transition:
    background-color 0.15s ease,
    border-color 0.15s ease,
    color 0.15s ease;
}

.speaking-mode:hover:not(.is-active) {
  border-color: var(--border-subtle);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.speaking-mode.is-active {
  border-color: transparent;
  background: var(--hero-bg);
  color: #ffffff;
}

.speaking-mode__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 34px;
  height: 34px;
  border-radius: 11px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  transition:
    background-color 0.22s ease,
    color 0.22s ease;
}

.speaking-mode.is-active .speaking-mode__icon {
  background: var(--accent-soft);
  color: var(--accent);
}

.speaking-mode__body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.speaking-mode__eyebrow {
  display: flex;
  align-items: center;
  gap: 4px;
  color: var(--text-muted);
  font-size: 7px;
  font-weight: 700;
  letter-spacing: 0.08em;
  line-height: 1.4;
}

.speaking-mode__index {
  color: var(--accent);
  font-family: 'Fraunces Variable', Georgia, serif;
  font-size: 9px;
  font-weight: 500;
  letter-spacing: 0;
}

.speaking-mode.is-active .speaking-mode__eyebrow {
  color: rgba(247, 225, 173, 0.54);
}

.speaking-mode.is-active .speaking-mode__index {
  color: var(--accent);
}

.speaking-mode__label {
  color: var(--text-primary);
  font-size: 19px;
  font-weight: 600;
  line-height: 1.25;
}

.speaking-mode.is-active .speaking-mode__label {
  color: #ffffff;
}

.speaking-mode__desc {
  display: none;
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 9px;
  line-height: 1.55;
}

.speaking-mode.is-active .speaking-mode__desc {
  color: rgba(247, 242, 232, 0.56);
}

.speaking-mode__arrow {
  flex: none;
  margin-top: 2px;
  color: var(--text-muted);
  transition:
    color 0.22s ease,
    transform 0.22s ease;
}

.speaking-mode.is-active .speaking-mode__arrow {
  color: rgba(247, 225, 173, 0.66);
}

.speaking-mode-note {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  padding: 0 3px;
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1.65;
}

.speaking-mode-note svg {
  flex: none;
  margin-top: 2px;
  color: #b59a5c;
}

.speaking-mode-note b {
  color: var(--text-secondary);
  font-weight: 700;
}

.speaking-mode-note__models {
  display: inline-block;
  margin-left: 4px;
  color: var(--text-secondary);
  font-weight: 600;
}

.speaking-panels {
  min-width: 0;
}

.speaking-panel {
  min-width: 0;
}

.bank-speaking-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-bottom: 12px;
  padding: 14px 16px;
  border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--border-subtle));
  border-radius: 16px;
  background: var(--bg-surface);
}

.bank-speaking-card__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.bank-speaking-card__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  font-size: 13.5px;
  color: var(--text-primary);
}

.bank-speaking-badge {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}

.bank-speaking-close {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 8px;
  color: var(--text-muted);
}

.bank-speaking-close:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.bank-speaking-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 10px;
}

.bank-speaking-col {
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-canvas);
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-primary);
}

.bank-speaking-col--cue {
  border-color: color-mix(in srgb, var(--accent) 40%, var(--border-subtle));
  background: color-mix(in srgb, var(--accent-soft) 40%, var(--bg-surface));
}

.bank-speaking-col h4 {
  margin: 0 0 6px;
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 700;
}

.bank-speaking-col ul {
  margin: 0;
  padding-left: 16px;
}

.bank-speaking-col p {
  margin: 0;
  white-space: pre-wrap;
}

@media (min-width: 680px) {
  .speaking-switch {
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 5px;
  }
  .speaking-mode {
    padding: 11px 10px;
  }
  .speaking-mode__desc {
    display: block;
  }
}

@media (min-width: 1120px) {
  .speaking-switch {
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 4px;
  }
  .speaking-mode {
    min-height: 78px;
    padding: 13px 11px 12px 12px;
    gap: 9px;
  }
  .speaking-mode__icon {
    width: 38px;
    height: 38px;
    border-radius: 12px;
  }
  .speaking-mode__label {
    font-size: 20px;
  }
  .speaking-mode__desc {
    font-size: 9.5px;
  }
}

@media (max-width: 420px) {
  .speaking-mode {
    min-height: 58px;
    padding: 8px 9px;
    align-items: center;
  }
  .speaking-mode__icon {
    width: 32px;
    height: 32px;
  }
  .speaking-mode__label {
    font-size: 18px;
  }
  .speaking-header-pill {
    height: 30px;
  }
  .speaking-model-settings-link {
    height: 30px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .speaking-mode,
  .speaking-mode__arrow {
    transition: none;
  }
  .speaking-mode:hover:not(.is-active) {
    transform: none;
  }
}
</style>
