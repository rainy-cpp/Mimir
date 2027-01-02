<script setup lang="ts">
/**
 * 设置 · 通用与外观：主题切换（浅色 / 深色 / 跟随系统）、侧边栏与材料栏开关、
 * 学习计划摘要与极简关于信息。
 */
import { computed, onMounted, ref } from 'vue'
import { ArrowRight, Check, LoaderCircle, Monitor, Moon, Sun } from 'lucide-vue-next'
import BookPackSettings from '@/components/BookPackSettings.vue'
import BrandMark from '@/components/BrandMark.vue'
import DevDiagnosticsPanel from '@/components/DevDiagnosticsPanel.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { getYoudaoConfig, saveYoudaoConfig } from '@/api/dict'
import {
  clearTranslationCache,
  getTranslationStatus,
  saveTranslationMode,
  type TranslationMode,
  type TranslationSettingsStatus,
} from '@/api/translation'
import { openSettingsModal } from '@/composables/useSettingsModal'
import { useTheme, type ThemeMode } from '@/composables/useTheme'
import { useAppStore } from '@/stores/app'
import { useStudyPlanStore } from '@/stores/studyPlan'
import { APP_NAME, APP_VERSION } from '@/utils/appInfo'
import { errorMessage } from '@/utils/errors'
import { readStorage, writeStorage } from '@/utils/storage'
import { remainingReviewCount, describeExamCountdown } from '@/utils/studyPlan'

withDefaults(defineProps<{ compact?: boolean }>(), { compact: false })
const emit = defineEmits<{ 'navigate-plan': [] }>()

const app = useAppStore()
const studyPlan = useStudyPlanStore()
const { themeMode, setThemeMode } = useTheme()

const THEME_OPTIONS: { id: ThemeMode; label: string; icon: typeof Sun }[] = [
  { id: 'light', label: '浅色', icon: Sun },
  { id: 'dark', label: '深色', icon: Moon },
  { id: 'system', label: '跟随系统', icon: Monitor },
]

const goal = computed(() => studyPlan.plan.dailyReviewGoal)
const todayReviews = computed(() => app.overview?.todayReviews ?? 0)
const remaining = computed(() => remainingReviewCount(goal.value, todayReviews.value))
const goalReached = computed(() => Boolean(app.overview) && remaining.value === 0)
const goalPercent = computed(() =>
  Math.min(100, Math.round((todayReviews.value / Math.max(1, goal.value)) * 100)),
)
const examCountdown = computed(() => describeExamCountdown(studyPlan.plan.examDate))

const DEV_MODE_STORAGE_KEY = 'mimir:developer-mode'
/** 开发者模式开关：localStorage 持久化；关闭时仅保留这一行开关，不加载诊断面板。 */
const devMode = ref(readStorage(DEV_MODE_STORAGE_KEY) === '1')

function setDevMode(value: boolean): void {
  devMode.value = Boolean(value)
  writeStorage(DEV_MODE_STORAGE_KEY, devMode.value ? '1' : '0')
}

function setSidebarHidden(value: boolean): void {
  app.setSidebarHidden(value)
}

function setLibraryHidden(value: boolean): void {
  app.setLibraryHidden(value)
}

function goStudyPlan(): void {
  emit('navigate-plan')
  app.navigate('plan')
}

const youdaoAppKey = ref('')
const youdaoAppSecret = ref('')
const savingYoudao = ref(false)
const savedYoudao = ref(false)

const TRANSLATION_MODE_OPTIONS: { id: TranslationMode; label: string }[] = [
  { id: 'auto', label: '自动' },
  { id: 'local', label: '本地模型' },
  { id: 'ai', label: 'AI 翻译' },
]
const translationStatus = ref<TranslationSettingsStatus | null>(null)
const translationMode = ref<TranslationMode>('auto')
const clearingCache = ref(false)

const translationModeHint = computed(() => {
  if (translationMode.value === 'local') {
    return '仅使用本机 OPUS-MT 离线翻译，不联网；未下载对应方向模型时会提示去下载。'
  }
  if (translationMode.value === 'ai') {
    return '仅使用「AI 模型」里配置的默认接口翻译，不加载本地翻译模型。'
  }
  return '优先使用已下载的本地模型离线翻译，未下载时自动改用已配置的 AI 接口。'
})

async function refreshTranslationStatus(): Promise<void> {
  try {
    const status = await getTranslationStatus()
    translationStatus.value = status
    if (status.mode === 'local' || status.mode === 'ai' || status.mode === 'auto') {
      translationMode.value = status.mode
    }
  } catch {
    /* ignore in mock/web mode */
  }
}

async function setTranslationMode(mode: TranslationMode): Promise<void> {
  translationMode.value = mode
  try {
    const saved = await saveTranslationMode(mode)
    translationMode.value = saved
    if (translationStatus.value) translationStatus.value.mode = saved
    app.toast('success', '划句翻译方式已保存')
  } catch (err) {
    app.toast('error', `保存失败：${errorMessage(err)}`)
  }
}

async function handleClearTranslationCache(): Promise<void> {
  if (clearingCache.value) return
  clearingCache.value = true
  try {
    const deleted = await clearTranslationCache()
    if (translationStatus.value) translationStatus.value.cacheCount = 0
    app.toast('success', deleted > 0 ? `已清空 ${deleted} 条翻译缓存` : '当前没有翻译缓存')
  } catch (err) {
    app.toast('error', `清空失败：${errorMessage(err)}`)
  } finally {
    clearingCache.value = false
  }
}

function goDownloadTranslationModels(): void {
  openSettingsModal('voice', 'models')
}

function goConfigureAi(): void {
  openSettingsModal('ai')
}

async function loadYoudao(): Promise<void> {
  try {
    const [cfg] = await Promise.all([getYoudaoConfig(), refreshTranslationStatus()])
    youdaoAppKey.value = cfg.appKey
    youdaoAppSecret.value = cfg.appSecret
  } catch {
    /* ignore in mock/web mode */
  }
}

async function handleSaveYoudao(): Promise<void> {
  if (savingYoudao.value) return
  savingYoudao.value = true
  savedYoudao.value = false
  try {
    const saved = await saveYoudaoConfig({
      appKey: youdaoAppKey.value.trim(),
      appSecret: youdaoAppSecret.value.trim(),
    })
    youdaoAppKey.value = saved.appKey
    youdaoAppSecret.value = saved.appSecret
    savedYoudao.value = true
    app.toast(
      'success',
      saved.appKey ? '已保存有道智云配置' : '已清除有道智云配置，将使用零配置查词',
    )
  } catch (err) {
    app.toast('error', `保存失败：${errorMessage(err)}`)
  } finally {
    savingYoudao.value = false
  }
}

onMounted(() => {
  void loadYoudao()
})
</script>

<template>
  <div class="general-grid" :class="{ 'general-grid--compact': compact }">
    <div class="general-main">
      <!-- 外观与导航 -->
      <section class="general-section" aria-labelledby="general-appearance-title">
        <h3 id="general-appearance-title" class="general-section__title">外观与导航</h3>

        <div class="general-theme-row">
          <div class="general-row__text">
            <p class="general-row__title">主题外观</p>
            <p class="general-row__desc">选择浅色、深色或跟随系统</p>
          </div>
          <div class="theme-segment" role="radiogroup" aria-label="主题外观">
            <button
              v-for="option in THEME_OPTIONS"
              :key="option.id"
              type="button"
              role="radio"
              class="theme-segment__btn"
              :class="{ 'is-active': themeMode === option.id }"
              :aria-checked="themeMode === option.id"
              @click="setThemeMode(option.id)"
            >
              <component :is="option.icon" :size="13" :stroke-width="1.75" aria-hidden="true" />
              <span>{{ option.label }}</span>
            </button>
          </div>
        </div>

        <div class="general-row">
          <div class="general-row__text">
            <p class="general-row__title">自动收起侧边栏</p>
            <p class="general-row__desc">收起后主工作区更宽敞（支持在「快捷键」中自定义）</p>
          </div>
          <div class="general-row__control">
            <span class="general-state" :class="{ 'is-on': app.sidebarHidden }">
              {{ app.sidebarHidden ? '已收起' : '已展开' }}
            </span>
            <ToggleSwitch
              :model-value="app.sidebarHidden"
              label="自动收起侧边栏"
              @update:model-value="setSidebarHidden"
            />
          </div>
        </div>

        <div class="general-row">
          <div class="general-row__text">
            <p class="general-row__title">自动收起材料栏</p>
            <p class="general-row__desc">仅作用于宽屏精听页面右侧面板</p>
          </div>
          <div class="general-row__control">
            <span class="general-state" :class="{ 'is-on': app.libraryHidden }">
              {{ app.libraryHidden ? '已收起' : '已展开' }}
            </span>
            <ToggleSwitch
              :model-value="app.libraryHidden"
              label="自动收起材料栏"
              @update:model-value="setLibraryHidden"
            />
          </div>
        </div>
      </section>

      <!-- 学习计划 -->
      <section class="general-section" aria-labelledby="general-plan-title">
        <h3 id="general-plan-title" class="general-section__title">学习计划</h3>

        <div class="general-plan">
          <div class="general-plan__meta">
            <span class="general-plan__label">每日复习目标</span>
            <span class="general-plan__value tabular-nums">
              {{ todayReviews }} / {{ goal }} 张
              <template v-if="goalReached"> · 已达成</template>
            </span>
          </div>
          <div
            class="general-plan__track"
            role="progressbar"
            aria-label="今日复习目标进度"
            aria-valuemin="0"
            :aria-valuemax="goal"
            :aria-valuenow="Math.min(todayReviews, goal)"
          >
            <span class="general-plan__fill" :style="{ width: `${goalPercent}%` }"></span>
          </div>
          <div class="general-plan__foot">
            <span class="general-plan__exam">
              考试日期：{{ examCountdown.label }}
              <template v-if="examCountdown.days !== null && examCountdown.days > 0">
                · {{ examCountdown.hint }}
              </template>
            </span>
            <button type="button" class="btn btn-secondary btn-sm" @click="goStudyPlan">
              打开学习计划设置
              <ArrowRight :size="13" :stroke-width="1.75" aria-hidden="true" />
            </button>
          </div>
        </div>
      </section>

      <!-- 书本包管理（5.1：设置页只负责导入/删除，主界面顶部负责高频切换） -->
      <section class="general-section" aria-labelledby="general-bookpack-title">
        <h3 id="general-bookpack-title" class="general-section__title">书本包管理</h3>
        <BookPackSettings />
      </section>

      <!-- 划句翻译配置 -->
      <section class="general-section" aria-labelledby="general-tr-title">
        <h3 id="general-tr-title" class="general-section__title">划句翻译</h3>
        <div class="general-row">
          <div class="general-row__text">
            <p class="general-row__title">翻译引擎</p>
            <p class="general-row__desc">{{ translationModeHint }}</p>
          </div>
          <div class="theme-segment" role="radiogroup" aria-label="划句翻译引擎">
            <button
              v-for="option in TRANSLATION_MODE_OPTIONS"
              :key="option.id"
              type="button"
              role="radio"
              class="theme-segment__btn"
              :class="{ 'is-active': translationMode === option.id }"
              :aria-checked="translationMode === option.id"
              @click="setTranslationMode(option.id)"
            >
              <span>{{ option.label }}</span>
            </button>
          </div>
        </div>

        <div v-if="translationStatus" class="tr-status-panel">
          <div class="tr-status-row">
            <span class="tr-status-label">离线英译中</span>
            <span
              class="tr-status-tag"
              :class="translationStatus.enZhInstalled ? 'is-ready' : 'is-missing'"
            >
              {{ translationStatus.enZhInstalled ? '已就绪' : '未下载' }}
            </span>
            <button
              v-if="!translationStatus.enZhInstalled"
              type="button"
              class="tr-link-btn"
              @click="goDownloadTranslationModels"
            >
              去下载
            </button>
          </div>
          <div class="tr-status-row">
            <span class="tr-status-label">离线中译英</span>
            <span
              class="tr-status-tag"
              :class="translationStatus.zhEnInstalled ? 'is-ready' : 'is-missing'"
            >
              {{ translationStatus.zhEnInstalled ? '已就绪' : '未下载' }}
            </span>
            <button
              v-if="!translationStatus.zhEnInstalled"
              type="button"
              class="tr-link-btn"
              @click="goDownloadTranslationModels"
            >
              去下载
            </button>
          </div>
          <div class="tr-status-row">
            <span class="tr-status-label">AI 接口</span>
            <span
              class="tr-status-tag"
              :class="translationStatus.aiConfigured ? 'is-ready' : 'is-missing'"
            >
              {{
                translationStatus.aiConfigured
                  ? translationStatus.aiProfileName || '已配置'
                  : '未配置'
              }}
            </span>
            <button type="button" class="tr-link-btn" @click="goConfigureAi">
              {{ translationStatus.aiConfigured ? '管理' : '去设置' }}
            </button>
          </div>
          <div class="tr-status-foot">
            <span class="tr-cache-meta tabular-nums">
              本地翻译缓存：{{ translationStatus.cacheCount }} 条
            </span>
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              :disabled="clearingCache || translationStatus.cacheCount === 0"
              @click="handleClearTranslationCache"
            >
              {{ clearingCache ? '清空中…' : '清空缓存' }}
            </button>
          </div>
        </div>
      </section>

      <!-- 单词查词词典 -->
      <section class="general-section" aria-labelledby="general-dict-title">
        <h3 id="general-dict-title" class="general-section__title">单词查词（可选）</h3>
        <div class="dict-config">
          <p class="general-row__desc">
            留空时默认使用零配置有道查词（自动缓存到本地）+ 离线 ECDICT 兜底；填写有道智云 AppKey
            后可启用官方稳定查词与整句翻译接口。
          </p>
          <div class="dict-config__grid">
            <label class="dict-field">
              <span class="dict-field__label">有道 AppKey</span>
              <input
                v-model="youdaoAppKey"
                type="text"
                class="dict-field__input"
                placeholder="可选，例如 4f2a..."
                autocomplete="off"
              />
            </label>
            <label class="dict-field">
              <span class="dict-field__label">有道 AppSecret</span>
              <input
                v-model="youdaoAppSecret"
                type="password"
                class="dict-field__input"
                placeholder="可选，本地保存不上传"
                autocomplete="off"
              />
            </label>
          </div>
          <div class="dict-config__actions">
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              :disabled="savingYoudao"
              @click="handleSaveYoudao"
            >
              <LoaderCircle
                v-if="savingYoudao"
                :size="13"
                class="animate-spin"
                aria-hidden="true"
              />
              <Check v-else-if="savedYoudao" :size="13" :stroke-width="2.2" aria-hidden="true" />
              <span>{{ savedYoudao ? '已保存' : '保存词典配置' }}</span>
            </button>
          </div>
        </div>
      </section>

      <!-- 开发者模式（5.9） -->
      <section class="general-section" aria-labelledby="general-dev-title">
        <h3 id="general-dev-title" class="general-section__title">开发者模式</h3>
        <div class="general-row">
          <div class="general-row__text">
            <p class="general-row__title">开发者模式</p>
            <p class="general-row__desc">
              开启后显示只读诊断报告、最近 IPC 轨迹与脱敏诊断包导出；关闭后零 UI 负担
            </p>
          </div>
          <div class="general-row__control">
            <span class="general-state" :class="{ 'is-on': devMode }">
              {{ devMode ? '已开启' : '已关闭' }}
            </span>
            <ToggleSwitch
              :model-value="devMode"
              label="开发者模式"
              @update:model-value="setDevMode"
            />
          </div>
        </div>
        <DevDiagnosticsPanel v-if="devMode" />
      </section>
    </div>

    <!-- 关于 -->
    <aside class="general-aside">
      <section class="general-about" aria-labelledby="general-about-title">
        <div class="general-about__brand">
          <BrandMark :size="28" />
          <div class="min-w-0">
            <p id="general-about-title" class="general-about__name">{{ APP_NAME }}</p>
            <p class="general-about__version tabular-nums">v{{ APP_VERSION }}</p>
          </div>
        </div>
        <p class="general-about__desc">数据保存在本机 <code>%APPDATA%\com.ieltslite.app</code>。</p>
      </section>
    </aside>
  </div>
</template>

<style scoped>
.general-grid {
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.general-main {
  display: flex;
  flex-direction: column;
  gap: 20px;
  min-width: 0;
}

.general-section {
  display: flex;
  flex-direction: column;
}

.general-section__title {
  margin-bottom: 10px;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.general-row,
.general-theme-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 16px;
  padding: 12px 0;
  border-top: 1px solid var(--border-subtle);
}

.general-row__text {
  flex: 1 1 200px;
  min-width: 0;
}

.general-row__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 500;
  line-height: 1.35;
}

.general-row__desc {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 3px;
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.general-row__control {
  display: flex;
  flex: none;
  align-items: center;
  gap: 10px;
}

.general-state {
  color: var(--text-muted);
  font-size: 12px;
  white-space: nowrap;
}

.general-state.is-on {
  color: var(--text-primary);
  font-weight: 500;
}

/* Theme segmented control */
.theme-segment {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
}

.theme-segment__btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 26px;
  padding: 0 10px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.theme-segment__btn:hover {
  color: var(--text-primary);
}

.theme-segment__btn.is-active {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

/* Study plan summary */
.general-plan {
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
}

.general-plan__meta {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  font-size: 13px;
}

.general-plan__label {
  color: var(--text-primary);
  font-weight: 500;
}

.general-plan__value {
  color: var(--text-secondary);
  font-size: 12.5px;
}

.general-plan__track {
  height: 6px;
  margin-top: 8px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.general-plan__fill {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent-solid);
}

.general-plan__foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-top: 12px;
}

.general-plan__exam {
  color: var(--text-muted);
  font-size: 12px;
}

/* Translation status panel */
.tr-status-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.tr-status-row {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
}

.tr-status-label {
  width: 78px;
  color: var(--text-secondary);
}

.tr-status-tag {
  padding: 1px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
}

.tr-status-tag.is-ready {
  background: rgba(16, 185, 129, 0.12);
  color: #047857;
}
.dark .tr-status-tag.is-ready {
  color: #6ee7b7;
}

.tr-status-tag.is-missing {
  background: var(--bg-subtle);
  color: var(--text-muted);
}

.tr-link-btn {
  margin-left: auto;
  color: var(--accent);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.tr-status-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 2px;
  padding-top: 8px;
  border-top: 1px solid var(--border-subtle);
}

.tr-cache-meta {
  color: var(--text-muted);
  font-size: 12px;
}

/* Dictionary config */
.dict-config {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
}

.dict-config__grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.dict-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.dict-field__label {
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
}

.dict-field__input {
  height: 34px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 12.5px;
}

.dict-field__input:focus {
  outline: none;
  border-color: var(--accent);
}

.dict-config__actions {
  display: flex;
  justify-content: flex-end;
}

/* About */
.general-about {
  padding-top: 16px;
  border-top: 1px solid var(--border-subtle);
}

.general-about__brand {
  display: flex;
  align-items: center;
  gap: 10px;
}

.general-about__name {
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
  line-height: 1.2;
}

.general-about__version {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.general-about__desc {
  margin-top: 10px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.65;
}

.general-about__desc code {
  padding: 1px 5px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 11px;
  word-break: break-all;
}
</style>
