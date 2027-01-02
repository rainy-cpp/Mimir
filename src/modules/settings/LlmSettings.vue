<script setup lang="ts">
/**
 * Copilot 模型配置（仿 DeepSeek Harness 风格）：
 * - 已配置模型精简列表（默认徽标 / 设为默认 / 编辑 / 删除）；
 * - 内联圆角配置卡片：预设提供商（22 家国内外常用/本地 OpenAI 兼容平台一键填入）与自定义 API 切换；
 * - 累计 Token 用量卡片（仿 DeepSeek Harness：总用量 / 缓存命中 / 未缓存输入 / 缓存读取 / 输出 / 按模型拆分）。
 */
import { computed, nextTick, onMounted, reactive, ref } from 'vue'
import {
  AlertCircle,
  ChevronDown,
  ChevronUp,
  Database,
  Eye,
  EyeOff,
  LoaderCircle,
  Plus,
  RotateCcw,
} from 'lucide-vue-next'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import { deleteLlmProfile, listLlmProfiles, saveLlmProfile } from '@/api/ai_coach'
import { calcCacheHitRate, useCopilotConfig } from '@/composables/useCopilotConfig'
import { useAiCoachStore } from '@/stores/aiCoach'
import { useAppStore } from '@/stores/app'
import type { LlmProfile } from '@/types/ai_coach'
import { errorMessage } from '@/utils/errors'
import {
  LLM_PROVIDER_PRESETS,
  PROVIDER_GROUPS,
  findProviderById,
  formatTokensExact,
  matchProviderByBaseUrl,
  type LlmProviderPreset,
} from '@/utils/llmProviders'

type ConfigTabMode = 'preset' | 'custom'

interface LlmFormState {
  name: string
  baseUrl: string
  modelName: string
  apiKey: string
  essayPrompt: string
  sentencePrompt: string
  isDefault: boolean
}

type LlmFormField = 'name' | 'baseUrl' | 'modelName' | 'apiKey' | 'essayPrompt' | 'sentencePrompt'
type LlmFormErrors = Partial<Record<LlmFormField, string>>

const props = withDefaults(defineProps<{ compact?: boolean }>(), { compact: false })
const app = useAppStore()
const aiCoach = useAiCoachStore()
const copilotConfig = useCopilotConfig()

const MAX_PROMPT_LENGTH = 12000

const profiles = ref<LlmProfile[]>([])
const loading = ref(true)
const loadError = ref('')
const actionError = ref('')

const tabMode = ref<ConfigTabMode>('preset')
const selectedProviderId = ref<string>('deepseek')
const showAdvanced = ref(false)
const showWritingPrompts = ref(false)

const formOpen = ref(false)
const editingId = ref<string | null>(null)
const showErrors = ref(false)
const showApiKey = ref(false)
const saving = ref(false)
const formError = ref('')
const busyProfileId = ref<string | null>(null)

const deleteOpen = ref(false)
const deleteTarget = ref<LlmProfile | null>(null)
const deleting = ref(false)
const deleteError = ref('')

const formCardRef = ref<HTMLElement | null>(null)

function createFormFromProvider(providerId: string, isDefault = false): LlmFormState {
  const preset = findProviderById(providerId) ?? LLM_PROVIDER_PRESETS[0]!
  return {
    name: `${preset.id} · ${preset.defaultModel}`,
    baseUrl: preset.baseUrl,
    modelName: preset.defaultModel,
    apiKey: '',
    essayPrompt: '',
    sentencePrompt: '',
    isDefault,
  }
}

const form = reactive<LlmFormState>(createFormFromProvider('deepseek', true))

const selectedProvider = computed<LlmProviderPreset>(
  () => findProviderById(selectedProviderId.value) ?? LLM_PROVIDER_PRESETS[0]!,
)

const groupedProviders = computed(() =>
  PROVIDER_GROUPS.map((group) => ({
    group,
    items: LLM_PROVIDER_PRESETS.filter((p) => p.group === group),
  })),
)

const editingProfile = computed<LlmProfile | null>(
  () => profiles.value.find((profile) => profile.id === editingId.value) ?? null,
)
const errors = computed<LlmFormErrors>(() => (showErrors.value ? validateForm(form) : {}))
const busy = computed(() => saving.value || deleting.value || busyProfileId.value !== null)
const hasDefault = computed(() => profiles.value.some((profile) => profile.isDefault))

const lifetimeUsage = computed(() => copilotConfig.config.value.lifetimeUsage)
const lifetimeCacheHit = computed(() => calcCacheHitRate(lifetimeUsage.value))

function validateForm(state: LlmFormState): LlmFormErrors {
  const result: LlmFormErrors = {}
  const name = state.name.trim()
  if (!name) result.name = '请填写配置名称，例如 DeepSeek-Chat。'
  else if (name.length > 60) result.name = '配置名称不超过 60 个字符。'

  const baseUrl = state.baseUrl.trim()
  if (!baseUrl) {
    result.baseUrl = '请填写 Base URL，例如 https://api.deepseek.com/v1。'
  } else if (/\s/.test(baseUrl)) {
    result.baseUrl = 'Base URL 不能包含空格。'
  } else if (baseUrl.length > 500) {
    result.baseUrl = 'Base URL 过长（不超过 500 个字符）。'
  } else {
    try {
      const parsed = new URL(baseUrl)
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        result.baseUrl = 'Base URL 仅支持 http:// 或 https:// 开头的地址。'
      } else if (!parsed.hostname) {
        result.baseUrl = 'Base URL 需要包含有效的主机名。'
      }
    } catch {
      result.baseUrl = 'Base URL 格式不正确，请填写完整地址。'
    }
  }

  const modelName = state.modelName.trim()
  if (!modelName) result.modelName = '请填写模型名称，例如 deepseek-chat。'
  else if (modelName.length > 120) result.modelName = '模型名称不超过 120 个字符。'

  if (state.apiKey.trim().length > 400) result.apiKey = 'API Key 过长（不超过 400 个字符）。'
  if (state.essayPrompt.length > MAX_PROMPT_LENGTH) {
    result.essayPrompt = `作文批改 Prompt 不超过 ${MAX_PROMPT_LENGTH} 个字符。`
  }
  if (state.sentencePrompt.length > MAX_PROMPT_LENGTH) {
    result.sentencePrompt = `单句点评 Prompt 不超过 ${MAX_PROMPT_LENGTH} 个字符。`
  }
  return result
}

function normalizeBaseUrl(raw: string): string {
  return raw.trim().replace(/\/+$/, '')
}

function providerTag(profile: LlmProfile): string {
  const matched = matchProviderByBaseUrl(profile.baseUrl)
  if (matched) return matched.id
  try {
    return new URL(profile.baseUrl).hostname
  } catch {
    return 'custom'
  }
}

function syncStore(next: LlmProfile[]): void {
  aiCoach.setLlmProfiles(next)
}

async function loadProfiles(options: { silent?: boolean } = {}): Promise<boolean> {
  const silent = options.silent === true
  if (!silent) {
    loading.value = true
    loadError.value = ''
  }
  try {
    const data = await listLlmProfiles()
    const list = Array.isArray(data) ? data : []
    profiles.value = list
    loadError.value = ''
    syncStore(list)
    if (list.length === 0 && !formOpen.value) {
      openCreate()
    }
    return true
  } catch (error) {
    const message = errorMessage(error, '读取模型配置失败')
    if (!silent || profiles.value.length === 0) loadError.value = message
    return false
  } finally {
    if (!silent) loading.value = false
  }
}

function onProviderChange(): void {
  const preset = selectedProvider.value
  form.baseUrl = preset.baseUrl
  form.modelName = preset.defaultModel
  if (!editingId.value) {
    form.name = `${preset.id} · ${preset.defaultModel}`
  }
  onFieldEdited()
}

function pickQuickModel(model: string): void {
  form.modelName = model
  if (!editingId.value && tabMode.value === 'preset') {
    form.name = `${selectedProvider.value.id} · ${model}`
  }
  onFieldEdited()
}

function switchTabMode(mode: ConfigTabMode): void {
  tabMode.value = mode
  if (mode === 'preset') {
    const preset = selectedProvider.value
    if (!form.baseUrl.trim()) form.baseUrl = preset.baseUrl
    if (!form.modelName.trim()) form.modelName = preset.defaultModel
    if (!form.name.trim()) form.name = `${preset.id} · ${form.modelName}`
  }
  onFieldEdited()
}

function scrollToForm(): void {
  void nextTick(() => {
    formCardRef.value?.scrollIntoView({ behavior: 'smooth', block: 'nearest' })
  })
}

function openCreate(): void {
  if (saving.value) return
  editingId.value = null
  tabMode.value = 'preset'
  selectedProviderId.value = 'deepseek'
  showErrors.value = false
  showApiKey.value = false
  showAdvanced.value = false
  showWritingPrompts.value = false
  formError.value = ''
  actionError.value = ''
  Object.assign(form, createFormFromProvider('deepseek', !hasDefault.value))
  formOpen.value = true
  scrollToForm()
}

function openEdit(profile: LlmProfile): void {
  if (saving.value) return
  editingId.value = profile.id
  showErrors.value = false
  showApiKey.value = false
  formError.value = ''
  actionError.value = ''
  const matched = matchProviderByBaseUrl(profile.baseUrl)
  if (matched) {
    tabMode.value = 'preset'
    selectedProviderId.value = matched.id
  } else {
    tabMode.value = 'custom'
  }
  showAdvanced.value = false
  showWritingPrompts.value = Boolean(profile.essayPrompt || profile.sentencePrompt)
  Object.assign(form, {
    name: profile.name,
    baseUrl: profile.baseUrl,
    modelName: profile.modelName,
    apiKey: profile.apiKey ?? '',
    essayPrompt: profile.essayPrompt ?? '',
    sentencePrompt: profile.sentencePrompt ?? '',
    isDefault: Boolean(profile.isDefault),
  })
  formOpen.value = true
  scrollToForm()
}

function closeForm(): void {
  if (saving.value) return
  editingId.value = null
  showErrors.value = false
  showApiKey.value = false
  formError.value = ''
  formOpen.value = false
}

function onFieldEdited(): void {
  if (formError.value) formError.value = ''
  if (actionError.value) actionError.value = ''
}

function upsertLocalProfile(saved: LlmProfile): void {
  const index = profiles.value.findIndex((profile) => profile.id === saved.id)
  let next = [...profiles.value]
  if (index >= 0) next[index] = saved
  else next.push(saved)
  if (saved.isDefault) {
    next = next.map((profile) =>
      profile.id === saved.id ? profile : { ...profile, isDefault: false },
    )
  }
  profiles.value = next
  syncStore(next)
}

async function handleSave(): Promise<void> {
  if (saving.value) return
  if (!form.name.trim() && form.modelName.trim()) {
    form.name =
      tabMode.value === 'preset'
        ? `${selectedProvider.value.id} · ${form.modelName.trim()}`
        : form.modelName.trim()
  }
  showErrors.value = true
  formError.value = ''
  if (Object.keys(validateForm(form)).length > 0) {
    formError.value = '请先修正标红字段后再保存。'
    return
  }

  saving.value = true
  const editing = editingProfile.value
  const now = Date.now()
  const essayPrompt = form.essayPrompt.trim()
  const sentencePrompt = form.sentencePrompt.trim()
  const payload: LlmProfile = {
    id: editingId.value ?? `llm_${now}`,
    name: form.name.trim(),
    baseUrl: normalizeBaseUrl(form.baseUrl),
    modelName: form.modelName.trim(),
    apiKey: form.apiKey.trim(),
    essayPrompt: essayPrompt || null,
    sentencePrompt: sentencePrompt || null,
    isDefault: form.isDefault,
    createdAt: editing?.createdAt && editing.createdAt > 0 ? editing.createdAt : now,
  }

  try {
    const returnedId = await saveLlmProfile(payload)
    const savedId =
      typeof returnedId === 'string' && returnedId.trim() ? returnedId.trim() : payload.id
    upsertLocalProfile({ ...payload, id: savedId })
    closeForm()
    app.toast('success', '模型配置已保存')
    void loadProfiles({ silent: true })
  } catch (error) {
    const message = errorMessage(error, '保存模型配置失败')
    formError.value = message
    app.toast('error', `保存失败：${message}`)
  } finally {
    saving.value = false
  }
}

async function setDefault(profile: LlmProfile): Promise<void> {
  if (busy.value || profile.isDefault) return
  actionError.value = ''
  busyProfileId.value = profile.id
  try {
    await saveLlmProfile({ ...profile, isDefault: true })
    profiles.value = profiles.value.map((item) =>
      item.id === profile.id ? { ...item, isDefault: true } : { ...item, isDefault: false },
    )
    syncStore(profiles.value)
    if (editingId.value === profile.id) form.isDefault = true
    app.toast('success', `已将「${profile.name}」设为默认模型`)
    void loadProfiles({ silent: true })
  } catch (error) {
    const message = errorMessage(error, '设为默认失败')
    actionError.value = message
    app.toast('error', `设为默认失败：${message}`)
  } finally {
    busyProfileId.value = null
  }
}

function askDelete(profile: LlmProfile): void {
  if (busy.value) return
  deleteTarget.value = profile
  deleteError.value = ''
  deleteOpen.value = true
}

function cancelDelete(): void {
  if (deleting.value) return
  deleteOpen.value = false
  deleteTarget.value = null
  deleteError.value = ''
}

async function confirmDelete(): Promise<void> {
  const target = deleteTarget.value
  if (!target || deleting.value) return
  deleting.value = true
  deleteError.value = ''
  try {
    await deleteLlmProfile(target.id)
    const next = profiles.value.filter((profile) => profile.id !== target.id)
    profiles.value = next
    syncStore(next)
    if (editingId.value === target.id) closeForm()
    deleteOpen.value = false
    deleteTarget.value = null
    app.toast('success', `已删除「${target.name}」`)
    void loadProfiles({ silent: true })
  } catch (error) {
    const message = errorMessage(error, '删除模型配置失败')
    deleteError.value = message
    app.toast('error', `删除失败：${message}`)
  } finally {
    deleting.value = false
  }
}

function handleResetUsage(): void {
  copilotConfig.resetLifetimeUsage()
  copilotConfig.resetSessionUsage()
  app.toast('info', '已清空累计 Token 统计')
}

onMounted(() => {
  void loadProfiles()
})
</script>

<template>
  <div class="harness-llm" :class="{ 'harness-llm--compact': props.compact }">
    <!-- 顶部标题与新增按钮（仿 DeepSeek Harness 模型页） -->
    <div class="hl-header">
      <div>
        <h3 class="hl-title">模型提供商</h3>
        <p class="hl-sub">选择常见提供商并填入 API 密钥即可使用，密钥仅保存在本机 SQLite。</p>
      </div>
      <div class="hl-header__actions">
        <button
          v-if="!formOpen"
          type="button"
          class="btn btn-primary btn-sm"
          :disabled="busy"
          @click="openCreate"
        >
          <Plus :size="14" aria-hidden="true" />
          添加模型
        </button>
      </div>
    </div>

    <div v-if="actionError" class="inline-alert inline-alert--error" role="alert">
      <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
      <span class="inline-alert__body">{{ actionError }}</span>
    </div>

    <!-- 已配置模型卡片列表 -->
    <div v-if="loading && profiles.length === 0" class="hl-loading">
      <LoaderCircle :size="16" class="animate-spin" aria-hidden="true" />
      <span>正在读取已配置模型…</span>
    </div>

    <div v-else-if="loadError && profiles.length === 0" class="inline-alert inline-alert--error">
      <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
      <span class="inline-alert__body">{{ loadError }}</span>
      <button type="button" class="inline-alert__action" @click="loadProfiles()">重试</button>
    </div>

    <ul v-else-if="profiles.length > 0" class="hl-list" aria-label="已配置的模型">
      <li
        v-for="profile in profiles"
        :key="profile.id"
        class="hl-row"
        :class="{ 'is-default': profile.isDefault, 'is-editing': editingId === profile.id }"
      >
        <div class="hl-row__info">
          <div class="hl-row__top">
            <span class="hl-row__name">{{ profile.name }}</span>
            <span class="hl-row__provider">{{ providerTag(profile) }}</span>
            <span v-if="profile.isDefault" class="hl-row__badge">默认</span>
          </div>
          <p class="hl-row__meta">
            <code>{{ profile.modelName }}</code>
            <span aria-hidden="true">·</span>
            <span class="hl-row__url">{{ profile.baseUrl }}</span>
          </p>
        </div>

        <div class="hl-row__actions">
          <button
            v-if="!profile.isDefault"
            type="button"
            class="hl-btn"
            :disabled="busy"
            @click="setDefault(profile)"
          >
            <LoaderCircle
              v-if="busyProfileId === profile.id"
              :size="12"
              class="animate-spin"
              aria-hidden="true"
            />
            <span v-else>设为默认</span>
          </button>
          <button type="button" class="hl-btn" :disabled="busy" @click="openEdit(profile)">
            编辑
          </button>
          <button
            type="button"
            class="hl-btn hl-btn--danger"
            :disabled="busy"
            @click="askDelete(profile)"
          >
            删除
          </button>
        </div>
      </li>
    </ul>

    <!-- DeepSeek Harness 风格内联配置卡片 -->
    <section v-if="formOpen" ref="formCardRef" class="hl-card" aria-label="模型配置表单">
      <div class="hl-card__top">
        <div class="hl-tabs" role="tablist" aria-label="配置模式">
          <button
            type="button"
            role="tab"
            class="hl-tab"
            :class="{ 'is-active': tabMode === 'preset' }"
            :aria-selected="tabMode === 'preset'"
            @click="switchTabMode('preset')"
          >
            预设提供商
          </button>
          <button
            type="button"
            role="tab"
            class="hl-tab"
            :class="{ 'is-active': tabMode === 'custom' }"
            :aria-selected="tabMode === 'custom'"
            @click="switchTabMode('custom')"
          >
            自定义 API
          </button>
        </div>
        <span class="hl-card__mode-tag">{{ editingId ? '编辑现有配置' : '新增配置' }}</span>
      </div>

      <p class="hl-card__desc">
        支持 DeepSeek、OpenAI、Gemini、Kimi、通义千问、智谱、OpenRouter 及本地 Ollama 等提供方，填入
        API 密钥即可使用。
      </p>

      <div v-if="formError" class="inline-alert inline-alert--error" role="alert">
        <AlertCircle :size="15" class="inline-alert__icon" aria-hidden="true" />
        <span class="inline-alert__body">{{ formError }}</span>
      </div>

      <form class="hl-form" novalidate @submit.prevent="handleSave">
        <!-- 预设提供商下拉选择器（仿 DeepSeek Harness） -->
        <template v-if="tabMode === 'preset'">
          <div class="hl-field">
            <label for="hl-provider" class="hl-label">提供商</label>
            <select
              id="hl-provider"
              v-model="selectedProviderId"
              class="field-input hl-select"
              :disabled="saving"
              @change="onProviderChange"
            >
              <optgroup v-for="group in groupedProviders" :key="group.group" :label="group.group">
                <option v-for="item in group.items" :key="item.id" :value="item.id">
                  {{ item.label }}
                </option>
              </optgroup>
            </select>
          </div>

          <div class="hl-field">
            <label for="hl-model" class="hl-label">模型名称</label>
            <input
              id="hl-model"
              v-model="form.modelName"
              type="text"
              class="field-input"
              :aria-invalid="Boolean(errors.modelName)"
              placeholder="例如 deepseek-chat"
              :disabled="saving"
              @input="onFieldEdited"
            />
            <div v-if="selectedProvider.models.length > 0" class="hl-chips">
              <button
                v-for="m in selectedProvider.models"
                :key="m"
                type="button"
                class="hl-chip"
                :class="{ 'is-active': form.modelName === m }"
                @click="pickQuickModel(m)"
              >
                {{ m }}
              </button>
            </div>
            <p v-if="errors.modelName" class="field-error">{{ errors.modelName }}</p>
          </div>
        </template>

        <!-- 自定义 API 字段 -->
        <template v-else>
          <div class="hl-grid-2">
            <div class="hl-field">
              <label for="hl-custom-name" class="hl-label">配置名称</label>
              <input
                id="hl-custom-name"
                v-model="form.name"
                type="text"
                class="field-input"
                :aria-invalid="Boolean(errors.name)"
                placeholder="例如 公司代理 / 本地网关"
                :disabled="saving"
                @input="onFieldEdited"
              />
              <p v-if="errors.name" class="field-error">{{ errors.name }}</p>
            </div>
            <div class="hl-field">
              <label for="hl-custom-model" class="hl-label">模型名称</label>
              <input
                id="hl-custom-model"
                v-model="form.modelName"
                type="text"
                class="field-input"
                :aria-invalid="Boolean(errors.modelName)"
                placeholder="例如 gpt-4o-mini"
                :disabled="saving"
                @input="onFieldEdited"
              />
              <p v-if="errors.modelName" class="field-error">{{ errors.modelName }}</p>
            </div>
          </div>

          <div class="hl-field">
            <label for="hl-custom-url" class="hl-label">Base URL</label>
            <input
              id="hl-custom-url"
              v-model="form.baseUrl"
              type="url"
              class="field-input"
              :aria-invalid="Boolean(errors.baseUrl)"
              placeholder="https://api.example.com/v1"
              :disabled="saving"
              @input="onFieldEdited"
            />
            <p v-if="errors.baseUrl" class="field-error">{{ errors.baseUrl }}</p>
          </div>
        </template>

        <!-- API 密钥 -->
        <div class="hl-field">
          <label for="hl-api-key" class="hl-label">
            API 密钥
            <span v-if="tabMode === 'preset' && selectedProvider.apiKeyOptional" class="hl-opt">
              可选
            </span>
          </label>
          <div class="hl-key-wrap">
            <input
              id="hl-api-key"
              v-model="form.apiKey"
              :type="showApiKey ? 'text' : 'password'"
              class="field-input hl-key-input"
              :aria-invalid="Boolean(errors.apiKey)"
              :placeholder="
                tabMode === 'preset'
                  ? selectedProvider.keyPlaceholder
                  : '填入 API Key（本地模型可留空）'
              "
              autocomplete="off"
              :disabled="saving"
              @input="onFieldEdited"
            />
            <button
              type="button"
              class="hl-eye"
              :aria-label="showApiKey ? '隐藏密钥' : '显示密钥'"
              @click="showApiKey = !showApiKey"
            >
              <EyeOff v-if="showApiKey" :size="15" aria-hidden="true" />
              <Eye v-else :size="15" aria-hidden="true" />
            </button>
          </div>
          <p v-if="errors.apiKey" class="field-error">{{ errors.apiKey }}</p>
        </div>

        <!-- 预设模式下可展开修改 Base URL 与显示名称 -->
        <div v-if="tabMode === 'preset'" class="hl-collapse">
          <button type="button" class="hl-collapse__btn" @click="showAdvanced = !showAdvanced">
            <span>端点地址与名称（{{ form.baseUrl }}）</span>
            <ChevronUp v-if="showAdvanced" :size="14" aria-hidden="true" />
            <ChevronDown v-else :size="14" aria-hidden="true" />
          </button>
          <div v-if="showAdvanced" class="hl-grid-2 hl-collapse__body">
            <div class="hl-field">
              <label for="hl-preset-name" class="hl-label">配置名称</label>
              <input
                id="hl-preset-name"
                v-model="form.name"
                type="text"
                class="field-input"
                :aria-invalid="Boolean(errors.name)"
                :disabled="saving"
                @input="onFieldEdited"
              />
              <p v-if="errors.name" class="field-error">{{ errors.name }}</p>
            </div>
            <div class="hl-field">
              <label for="hl-preset-url" class="hl-label">Base URL</label>
              <input
                id="hl-preset-url"
                v-model="form.baseUrl"
                type="url"
                class="field-input"
                :aria-invalid="Boolean(errors.baseUrl)"
                :disabled="saving"
                @input="onFieldEdited"
              />
              <p v-if="errors.baseUrl" class="field-error">{{ errors.baseUrl }}</p>
            </div>
          </div>
        </div>

        <!-- 写作批改自定义 Prompt（可选折叠） -->
        <div class="hl-collapse">
          <button
            type="button"
            class="hl-collapse__btn"
            @click="showWritingPrompts = !showWritingPrompts"
          >
            <span>写作四维批改 / 单句点评专用 Prompt（可选）</span>
            <ChevronUp v-if="showWritingPrompts" :size="14" aria-hidden="true" />
            <ChevronDown v-else :size="14" aria-hidden="true" />
          </button>
          <div v-if="showWritingPrompts" class="hl-collapse__body hl-prompts">
            <div class="hl-field">
              <label for="hl-essay-prompt" class="hl-label">作文批改 Prompt</label>
              <textarea
                id="hl-essay-prompt"
                v-model="form.essayPrompt"
                rows="3"
                class="field-input hl-textarea"
                placeholder="留空使用内置雅思四维标准 Prompt"
                :disabled="saving"
                @input="onFieldEdited"
              ></textarea>
            </div>
            <div class="hl-field">
              <label for="hl-sentence-prompt" class="hl-label">单句点评 Prompt</label>
              <textarea
                id="hl-sentence-prompt"
                v-model="form.sentencePrompt"
                rows="3"
                class="field-input hl-textarea"
                placeholder="留空使用默认单句点评提示词"
                :disabled="saving"
                @input="onFieldEdited"
              ></textarea>
            </div>
          </div>
        </div>

        <!-- 底部操作行（仿 DeepSeek Harness：取消 + 高对比保存） -->
        <div class="hl-form-foot">
          <label class="hl-default-check">
            <input v-model="form.isDefault" type="checkbox" :disabled="saving" />
            <span>设为默认模型</span>
          </label>
          <div class="hl-form-foot__btns">
            <button
              v-if="profiles.length > 0"
              type="button"
              class="btn btn-secondary btn-sm"
              :disabled="saving"
              @click="closeForm"
            >
              取消
            </button>
            <button type="submit" class="btn btn-ink btn-sm" :disabled="saving">
              <LoaderCircle v-if="saving" :size="14" class="animate-spin" aria-hidden="true" />
              <span>{{ saving ? '保存中…' : '保存' }}</span>
            </button>
          </div>
        </div>
      </form>
    </section>

    <!-- 累计 Token 用量统计卡（仿第二张图） -->
    <section class="hl-usage-card" aria-label="Token 用量统计">
      <div class="hl-usage-head">
        <div class="hl-usage-title">
          <Database :size="15" :stroke-width="1.8" aria-hidden="true" />
          <span>累计 Token 用量</span>
        </div>
        <div class="hl-usage-head__right">
          <strong class="hl-usage-total tabular-nums">
            {{ formatTokensExact(lifetimeUsage.totalTokens) }} tok
          </strong>
          <button
            v-if="lifetimeUsage.totalTokens > 0"
            type="button"
            class="hl-usage-reset"
            title="清零 Token 统计"
            @click="handleResetUsage"
          >
            <RotateCcw :size="12" aria-hidden="true" />
            <span>清零</span>
          </button>
        </div>
      </div>

      <div class="hl-usage-rows">
        <div class="hl-usage-row">
          <span>缓存命中</span>
          <span class="tabular-nums">{{ lifetimeCacheHit }}%</span>
        </div>
        <div class="hl-usage-row">
          <span>未缓存输入</span>
          <span class="tabular-nums"
            >{{ formatTokensExact(lifetimeUsage.uncachedInputTokens) }} tok</span
          >
        </div>
        <div class="hl-usage-row">
          <span>缓存读取</span>
          <span class="tabular-nums">{{ formatTokensExact(lifetimeUsage.cachedTokens) }} tok</span>
        </div>
        <div class="hl-usage-row">
          <span>输出</span>
          <span class="tabular-nums"
            >{{ formatTokensExact(lifetimeUsage.completionTokens) }} tok</span
          >
        </div>
      </div>

      <div v-if="copilotConfig.modelUsageList.value.length > 0" class="hl-usage-models">
        <p class="hl-usage-models__title">按模型分布（共 {{ lifetimeUsage.turns }} 轮）</p>
        <div
          v-for="item in copilotConfig.modelUsageList.value"
          :key="item.modelName"
          class="hl-usage-model-row"
        >
          <code class="hl-usage-model-name">{{ item.modelName }}</code>
          <span class="hl-usage-model-meta tabular-nums">
            {{ item.turns }} 轮 · {{ formatTokensExact(item.totalTokens) }} tok
          </span>
        </div>
      </div>
    </section>

    <ConfirmDialog
      :open="deleteOpen"
      title="删除这个模型配置？"
      :description="
        deleteTarget ? `将移除「${deleteTarget.name}」及其 API 密钥，此操作不可撤销。` : ''
      "
      confirm-label="删除"
      cancel-label="取消"
      :loading="deleting"
      :error="deleteError"
      @update:open="(v) => !v && cancelDelete()"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.harness-llm {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.hl-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.hl-title {
  color: var(--text-primary);
  font-size: 15px;
  font-weight: 600;
  line-height: 1.3;
}

.hl-sub {
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.hl-header__actions {
  flex: none;
}

.hl-loading {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 18px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  color: var(--text-muted);
  font-size: 12.5px;
}

/* 模型行列表（仿 DeepSeek Harness 圆角行卡） */
.hl-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.hl-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 11px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  transition: border-color 0.14s ease;
}

.hl-row.is-default {
  border-color: var(--accent-border);
}

.hl-row.is-editing {
  border-color: var(--accent);
  background: var(--bg-sidebar);
}

.hl-row__info {
  flex: 1 1 220px;
  min-width: 0;
}

.hl-row__top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.hl-row__name {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
}

.hl-row__provider {
  padding: 1px 7px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 10.5px;
  font-weight: 600;
}

.hl-row__badge {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 600;
}

.hl-row__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.hl-row__meta code {
  color: var(--text-secondary);
  font-family: ui-monospace, 'Cascadia Code', Consolas, monospace;
  font-size: 11px;
}

.hl-row__url {
  max-width: 260px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.hl-row__actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
}

.hl-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 8px;
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.hl-btn:hover:not(:disabled) {
  border-color: var(--border-strong);
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.hl-btn--danger {
  border-color: transparent;
  background: transparent;
  color: var(--sem-err);
}

.hl-btn--danger:hover:not(:disabled) {
  border-color: rgba(244, 63, 94, 0.25);
  background: var(--sem-err-bg);
  color: var(--sem-err);
}

/* 内联配置卡片 */
.hl-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
}

.hl-card__top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.hl-tabs {
  display: inline-flex;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 10px;
  background: var(--bg-subtle);
}

.hl-tab {
  height: 28px;
  padding: 0 12px;
  border-radius: 7px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.hl-tab:hover {
  color: var(--text-primary);
}

.hl-tab.is-active {
  background: var(--bg-surface);
  color: var(--text-primary);
  border: 1px solid var(--border-subtle);
}

.hl-card__mode-tag {
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
}

.hl-card__desc {
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.55;
}

.hl-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.hl-grid-2 {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

@media (max-width: 540px) {
  .hl-grid-2 {
    grid-template-columns: minmax(0, 1fr);
  }
}

.hl-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.hl-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.hl-opt {
  padding: 0 6px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 500;
}

.hl-select {
  cursor: pointer;
}

.hl-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-top: 2px;
}

.hl-chip {
  height: 24px;
  padding: 0 9px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-family: ui-monospace, 'Cascadia Code', Consolas, monospace;
  font-size: 11px;
  transition:
    background-color 0.14s ease,
    border-color 0.14s ease,
    color 0.14s ease;
}

.hl-chip:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.hl-chip.is-active {
  border-color: var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
}

.hl-key-wrap {
  position: relative;
  display: flex;
  align-items: center;
}

.hl-key-input {
  padding-right: 40px;
}

.hl-eye {
  position: absolute;
  right: 6px;
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  color: var(--text-muted);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.hl-eye:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.hl-collapse {
  border-top: 1px solid var(--border-subtle);
  padding-top: 8px;
}

.hl-collapse__btn {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  padding: 4px 0;
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
  text-align: left;
  transition: color 0.14s ease;
}

.hl-collapse__btn:hover {
  color: var(--text-primary);
}

.hl-collapse__body {
  margin-top: 8px;
}

.hl-prompts {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.hl-textarea {
  resize: vertical;
  min-height: 70px;
  font-size: 12.5px;
  line-height: 1.55;
}

.hl-form-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 8px;
  border-top: 1px solid var(--border-subtle);
}

.hl-default-check {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 12px;
  cursor: pointer;
}

.hl-form-foot__btns {
  display: flex;
  align-items: center;
  gap: 8px;
}

/* Token 用量卡片（仿第二张图） */
.hl-usage-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-surface);
}

.hl-usage-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-bottom: 10px;
  border-bottom: 1px solid var(--border-subtle);
}

.hl-usage-title {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
}

.hl-usage-head__right {
  display: flex;
  align-items: center;
  gap: 8px;
}

.hl-usage-total {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 700;
}

.hl-usage-reset {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  color: var(--text-muted);
  font-size: 11px;
  transition:
    color 0.14s ease,
    border-color 0.14s ease;
}

.hl-usage-reset:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.hl-usage-rows {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.hl-usage-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12.5px;
  color: var(--text-secondary);
}

.hl-usage-row span:first-child {
  color: var(--text-muted);
}

.hl-usage-models {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding-top: 9px;
  border-top: 1px solid var(--border-subtle);
}

.hl-usage-models__title {
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.hl-usage-model-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 11.5px;
}

.hl-usage-model-name {
  color: var(--text-primary);
  font-family: ui-monospace, 'Cascadia Code', Consolas, monospace;
  font-size: 11px;
}

.hl-usage-model-meta {
  color: var(--text-muted);
}
</style>
