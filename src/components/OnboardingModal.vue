<script setup lang="ts">
/**
 * 首次启动引导卡片：
 * 1. 选择备考目标与每日时长；
 * 2. 配置语言分析方式（在线 AI 接口或跳过下载本地离线模型）；
 * 3. 导入学习资料或查看内置《数据导入说明》；
 * 4. 完成并进入工作区。
 */
import { ref } from 'vue'
import { BookOpen, Check, ChevronLeft, ChevronRight, Download, FileUp, X } from 'lucide-vue-next'
import importGuideRaw from '../../docs/USER_DATA_IMPORT_GUIDE.md?raw'
import { saveLlmProfile } from '@/api/ai_coach'
import { importBookPack } from '@/api/books'
import { pickBookFolder, pickSentencePatternFile } from '@/api/dialog'
import { getStudyPreferences, saveStudyPreferences } from '@/api/review'
import { downloadSpeechModel } from '@/api/speaking'
import { importSentencePatterns } from '@/api/writing'
import { useOnboarding, type ExamTargetId } from '@/composables/useOnboarding'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'

const app = useAppStore()
const onboarding = useOnboarding()

const EXAM_OPTIONS: { id: ExamTargetId; label: string }[] = [
  { id: 'ielts', label: '雅思' },
  { id: 'toefl', label: '托福' },
  { id: 'cet4', label: '四级' },
  { id: 'cet6', label: '六级' },
  { id: 'kaoyan', label: '考研' },
]

const BUDGET_OPTIONS = [15, 30, 60, 90]

const LOCAL_MODEL_OPTIONS = [
  { id: 'opus-mt-en-zh', label: '离线英译中（约 123 MB）', desc: '用于阅读与精听划句翻译' },
  { id: 'syntax-ud-en', label: '本地句式分析（约 15.5 MB）', desc: '用于离线拆分长难句主干' },
  { id: 'asr-whisper-tiny-en', label: '本地语音识别（约 112 MB）', desc: '用于口语转写与跟读评估' },
]

const step = ref<1 | 2 | 3>(1)
const selectedExams = ref<ExamTargetId[]>([...onboarding.examTargets.value])
const dailyBudgetMin = ref(30)

// Step 2: AI API or local models
const useLocalModels = ref(false)
const apiBaseUrl = ref('')
const apiKey = ref('')
const apiModelName = ref('')
const apiSaving = ref(false)
const selectedLocalModels = ref<string[]>(['opus-mt-en-zh', 'syntax-ud-en'])

// Step 3: Import / Guide preview
const guidePreviewOpen = ref(false)
const importing = ref(false)

function toggleExam(id: ExamTargetId): void {
  if (selectedExams.value.includes(id)) {
    if (selectedExams.value.length > 1) {
      selectedExams.value = selectedExams.value.filter((item) => item !== id)
    }
  } else {
    selectedExams.value = [...selectedExams.value, id]
  }
}

function toggleLocalModel(id: string): void {
  if (selectedLocalModels.value.includes(id)) {
    selectedLocalModels.value = selectedLocalModels.value.filter((item) => item !== id)
  } else {
    selectedLocalModels.value = [...selectedLocalModels.value, id]
  }
}

async function applyStep1Preferences(): Promise<void> {
  try {
    const existing = await getStudyPreferences()
    await saveStudyPreferences({
      ...existing,
      dailyBudgetMin: dailyBudgetMin.value,
    })
  } catch {
    /* 使用默认配置继续 */
  }
}

async function saveApiAndNext(): Promise<void> {
  if (useLocalModels.value) {
    if (selectedLocalModels.value.length > 0) {
      const targets = [...selectedLocalModels.value]
      for (const modelId of targets) {
        void downloadSpeechModel(modelId).catch(() => {
          /* 后台静默下载失败可在设置页重试 */
        })
      }
      app.toast('info', `已开始后台下载 ${targets.length} 个本地模型`)
    }
    step.value = 3
    return
  }

  const base = apiBaseUrl.value.trim()
  const key = apiKey.value.trim()
  const model = apiModelName.value.trim()
  if (base && key && model) {
    apiSaving.value = true
    try {
      await saveLlmProfile({
        id: `llm_${Date.now().toString(36)}`,
        name: model,
        baseUrl: base,
        apiKey: key,
        modelName: model,
        isDefault: true,
      })
      app.toast('success', '已保存 AI 接口配置')
    } catch (err) {
      app.toast('error', errorMessage(err, '保存 AI 接口失败'))
      apiSaving.value = false
      return
    } finally {
      apiSaving.value = false
    }
  }
  step.value = 3
}

async function handleNext(): Promise<void> {
  if (step.value === 1) {
    await applyStep1Preferences()
    step.value = 2
    return
  }
  if (step.value === 2) {
    await saveApiAndNext()
    return
  }
  finish()
}

async function handleImportBook(): Promise<void> {
  if (importing.value) return
  const folder = await pickBookFolder()
  if (!folder) return
  importing.value = true
  try {
    const book = await importBookPack(folder)
    app.toast('success', `已导入真题：${book.title}`)
  } catch (err) {
    app.toast('error', errorMessage(err, '导入真题目录失败'))
  } finally {
    importing.value = false
  }
}

async function handleImportPatterns(): Promise<void> {
  if (importing.value) return
  const file = await pickSentencePatternFile()
  if (!file) return
  importing.value = true
  try {
    const res = await importSentencePatterns(file)
    app.toast('success', `已导入 ${res.importedCount} 条句式练习`)
  } catch (err) {
    app.toast('error', errorMessage(err, '导入句式手册失败'))
  } finally {
    importing.value = false
  }
}

function finish(): void {
  onboarding.completeOnboarding(selectedExams.value)
}
</script>

<template>
  <Teleport to="body">
    <div v-if="onboarding.open.value" class="ob-layer">
      <div class="ob-backdrop" aria-hidden="true"></div>
      <div class="ob-wrap">
        <section class="ob-panel" role="dialog" aria-modal="true" aria-label="首次使用引导">
          <header class="ob-head">
            <span class="ob-step tabular-nums">步骤 {{ step }} / 3</span>
            <button
              type="button"
              class="ob-close ui-interactive"
              aria-label="跳过引导"
              title="跳过"
              @click="finish"
            >
              <X :size="16" aria-hidden="true" />
            </button>
          </header>

          <div class="ob-body scroll-soft">
            <!-- 步骤 1 -->
            <template v-if="step === 1">
              <h2 class="ob-title">欢迎使用 Mimir</h2>
              <p class="ob-desc">
                请选择当前备考的考试类型及每日计划学习时长，系统将据此调整题型统计与复习计划。
              </p>

              <div class="ob-group">
                <span class="ob-label">考试类型</span>
                <div class="ob-pills">
                  <button
                    v-for="item in EXAM_OPTIONS"
                    :key="item.id"
                    type="button"
                    class="ob-pill ui-interactive"
                    :class="{ 'is-active': selectedExams.includes(item.id) }"
                    @click="toggleExam(item.id)"
                  >
                    {{ item.label }}
                  </button>
                </div>
              </div>

              <div class="ob-group">
                <span class="ob-label">每日学习时长</span>
                <div class="ob-pills">
                  <button
                    v-for="min in BUDGET_OPTIONS"
                    :key="min"
                    type="button"
                    class="ob-pill ui-interactive tabular-nums"
                    :class="{ 'is-active': dailyBudgetMin === min }"
                    @click="dailyBudgetMin = min"
                  >
                    {{ min }} 分钟
                  </button>
                </div>
              </div>
            </template>

            <!-- 步骤 2 -->
            <template v-else-if="step === 2">
              <h2 class="ob-title">配置翻译与句式分析方式</h2>
              <p class="ob-desc">
                Mimir 支持使用在线 AI 接口，或下载本地离线模型运行。两者均可稍后在「设置」中修改。
              </p>

              <div class="ob-mode-switch">
                <button
                  type="button"
                  class="ob-pill ui-interactive"
                  :class="{ 'is-active': !useLocalModels }"
                  @click="useLocalModels = false"
                >
                  使用在线 AI 接口
                </button>
                <button
                  type="button"
                  class="ob-pill ui-interactive"
                  :class="{ 'is-active': useLocalModels }"
                  @click="useLocalModels = true"
                >
                  跳过 API，使用本地模型
                </button>
              </div>

              <div v-if="!useLocalModels" class="ob-form">
                <label class="ob-field">
                  <span class="ob-label">接口地址 (Base URL)</span>
                  <input
                    v-model="apiBaseUrl"
                    type="url"
                    class="field-input"
                    placeholder="https://api.deepseek.com/v1"
                  />
                </label>
                <label class="ob-field">
                  <span class="ob-label">API 密钥 (API Key)</span>
                  <input
                    v-model="apiKey"
                    type="password"
                    class="field-input"
                    placeholder="sk-..."
                  />
                </label>
                <label class="ob-field">
                  <span class="ob-label">模型名称</span>
                  <input
                    v-model="apiModelName"
                    type="text"
                    class="field-input"
                    placeholder="deepseek-chat"
                  />
                </label>
              </div>

              <div v-else class="ob-models">
                <label v-for="m in LOCAL_MODEL_OPTIONS" :key="m.id" class="ob-model-item">
                  <input
                    type="checkbox"
                    :checked="selectedLocalModels.includes(m.id)"
                    @change="toggleLocalModel(m.id)"
                  />
                  <div class="ob-model-info">
                    <strong>{{ m.label }}</strong>
                    <span>{{ m.desc }}</span>
                  </div>
                </label>
              </div>
            </template>

            <!-- 步骤 3 -->
            <template v-else>
              <h2 class="ob-title">导入学习资料</h2>
              <p class="ob-desc">
                Mimir 为本地离线软件，不内置版权真题。您可以现在导入整理好的 Markdown
                资料，或跳过此步稍后在对应模块导入。
              </p>

              <div class="ob-import-actions">
                <button
                  type="button"
                  class="btn btn-secondary btn-sm"
                  :disabled="importing"
                  @click="handleImportBook"
                >
                  <FileUp :size="14" aria-hidden="true" />
                  导入真题 / 阅读材料
                </button>
                <button
                  type="button"
                  class="btn btn-secondary btn-sm"
                  :disabled="importing"
                  @click="handleImportPatterns"
                >
                  <FileUp :size="14" aria-hidden="true" />
                  导入句式练习手册
                </button>
                <button
                  type="button"
                  class="btn btn-ghost btn-sm"
                  @click="guidePreviewOpen = !guidePreviewOpen"
                >
                  <BookOpen :size="14" aria-hidden="true" />
                  {{ guidePreviewOpen ? '收起说明' : '查看《数据导入说明》' }}
                </button>
              </div>

              <pre v-if="guidePreviewOpen" class="ob-guide-pre scroll-soft">{{
                importGuideRaw
              }}</pre>
            </template>
          </div>

          <footer class="ob-foot">
            <button type="button" class="btn btn-ghost btn-sm" @click="finish">跳过</button>
            <div class="ob-foot__right">
              <button
                v-if="step > 1"
                type="button"
                class="btn btn-secondary btn-sm"
                @click="step = (step - 1) as 1 | 2"
              >
                <ChevronLeft :size="14" aria-hidden="true" />
                上一步
              </button>
              <button
                type="button"
                class="btn btn-primary btn-sm"
                :disabled="apiSaving"
                @click="handleNext"
              >
                <template v-if="step === 2 && useLocalModels && selectedLocalModels.length > 0">
                  <Download :size="14" aria-hidden="true" />
                  开始下载并继续
                </template>
                <template v-else-if="step < 3">
                  下一步
                  <ChevronRight :size="14" aria-hidden="true" />
                </template>
                <template v-else>
                  <Check :size="14" aria-hidden="true" />
                  完成
                </template>
              </button>
            </div>
          </footer>
        </section>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.ob-layer {
  position: fixed;
  inset: 0;
  z-index: 85;
}

.ob-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
}

.ob-wrap {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  padding: 20px;
}

.ob-panel {
  display: flex;
  flex-direction: column;
  width: min(540px, 100%);
  max-height: calc(100dvh - 40px);
  overflow: hidden;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-lg);
  background: var(--bg-canvas);
  color: var(--text-primary);
}

.ob-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 18px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.ob-step {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
}

.ob-close {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: var(--ui-radius-pill);
  color: var(--text-muted);
}

.ob-body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 14px;
  padding: 20px;
  overflow-y: auto;
}

.ob-title {
  color: var(--text-primary);
  font-size: 17px;
  font-weight: 600;
}

.ob-desc {
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.6;
}

.ob-group {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ob-label {
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
}

.ob-pills,
.ob-mode-switch,
.ob-import-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.ob-pill {
  padding: 6px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-pill);
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
}

.ob-pill.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--ui-accent-on-soft);
  font-weight: 600;
}

.ob-form,
.ob-models {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.ob-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.ob-model-item {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-surface);
  cursor: pointer;
}

.ob-model-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.ob-model-info strong {
  color: var(--text-primary);
  font-size: 13px;
}

.ob-model-info span {
  color: var(--text-muted);
  font-size: 12px;
}

.ob-guide-pre {
  max-height: 220px;
  margin: 0;
  padding: 12px;
  overflow: auto;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 11.5px;
  line-height: 1.55;
  white-space: pre-wrap;
}

.ob-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 18px;
  border-top: 1px solid var(--border-subtle);
  background: var(--bg-sidebar);
}

.ob-foot__right {
  display: flex;
  align-items: center;
  gap: 8px;
}
</style>
