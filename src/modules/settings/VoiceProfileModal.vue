<script setup lang="ts">
/**
 * 新增音色弹窗：引擎类型（Edge / OpenAI 兼容 API / 系统语音 / 本地 Piper ONNX）
 * → 按引擎动态字段 → 表单校验（字段下方中文错误）→ configJson 自动生成 → 保存。
 */
import { computed, nextTick, reactive, ref, watch, type Component } from 'vue'
import {
  AlertCircle,
  Check,
  Cloud,
  Cpu,
  Eye,
  EyeOff,
  FolderOpen,
  LoaderCircle,
  Monitor,
  PlugZap,
} from 'lucide-vue-next'
import BaseModal from '@/components/BaseModal.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { pickExecutableFile, pickOnnxModelFile } from '@/api/dialog'
import { saveVoiceProfile } from '@/api/tts'
import { useAppStore } from '@/stores/app'
import { errorMessage } from '@/utils/errors'
import {
  ACCENT_OPTIONS,
  EDGE_VOICES,
  NAME_MAX_LENGTH,
  PROVIDER_META,
  PROVIDER_ORDER,
  buildVoiceProfile,
  createVoiceForm,
  edgeVoicesFor,
  validateVoiceForm,
  type VoiceFormErrors,
  type VoiceFormField,
  type VoiceFormState,
} from '@/utils/voice'
import type { TtsProviderType, VoiceProfile } from '@/types/tts'

const props = defineProps<{ open: boolean }>()

const emit = defineEmits<{
  close: []
  saved: [profile: VoiceProfile]
}>()

const app = useAppStore()

const form = reactive<VoiceFormState>(createVoiceForm())
const submitted = ref(false)
const saving = ref(false)
const submitError = ref('')
const showKey = ref(false)

const desktopAtOpen = ref(typeof window !== 'undefined' && window.innerWidth >= 1024)

const providerIcons: Record<TtsProviderType, Component> = {
  edge: Cloud,
  openai_api: PlugZap,
  system: Monitor,
  local_onnx: Cpu,
}

const errors = computed<VoiceFormErrors>(() => (submitted.value ? validateVoiceForm(form) : {}))

const edgeVoices = computed(() => edgeVoicesFor(form.accent))
const nameLength = computed(() => Array.from(form.name.trim()).length)

const FIELD_ORDER: VoiceFormField[] = [
  'name',
  'edgeVoiceName',
  'openaiBaseUrl',
  'openaiModel',
  'openaiVoice',
  'onnxModelPath',
  'onnxSpeakerId',
]

function fieldElementId(field: VoiceFormField): string {
  switch (field) {
    case 'name':
      return 'voice-form-name'
    case 'edgeVoiceName':
      return form.accent === 'other' ? 'voice-form-edge-custom' : 'voice-form-edge-voice'
    case 'openaiBaseUrl':
      return 'voice-form-base-url'
    case 'openaiModel':
      return 'voice-form-model'
    case 'openaiVoice':
      return 'voice-form-voice'
    case 'onnxModelPath':
      return 'voice-form-onnx-path'
    case 'onnxSpeakerId':
      return 'voice-form-onnx-speaker'
  }
}

function resetForm(): void {
  Object.assign(form, createVoiceForm())
  submitted.value = false
  saving.value = false
  submitError.value = ''
  showKey.value = false
  desktopAtOpen.value = typeof window !== 'undefined' && window.innerWidth >= 1024
}

function onProviderChange(type: TtsProviderType): void {
  form.providerType = type
  if (
    type === 'edge' &&
    form.accent !== 'other' &&
    !edgeVoices.value.some((v) => v.value === form.edgeVoiceName)
  ) {
    form.edgeVoiceName = edgeVoices.value[0]?.value ?? ''
  }
}

function onAccentChange(): void {
  if (form.providerType !== 'edge') return
  if (form.accent === 'other') return
  const voices = edgeVoicesFor(form.accent)
  if (!voices.some((voice) => voice.value === form.edgeVoiceName)) {
    form.edgeVoiceName = voices[0]?.value ?? ''
  }
}

async function pickModelPath(): Promise<void> {
  try {
    const path = await pickOnnxModelFile()
    if (path) form.onnxModelPath = path
  } catch (error) {
    submitError.value = `选择模型文件失败：${errorMessage(error)}`
  }
}

async function pickPiperPath(): Promise<void> {
  try {
    const path = await pickExecutableFile()
    if (path) form.onnxPiperPath = path
  } catch (error) {
    submitError.value = `选择 Piper 可执行文件失败：${errorMessage(error)}`
  }
}

function close(): void {
  if (saving.value) return
  emit('close')
}

async function save(): Promise<void> {
  if (saving.value) return
  submitted.value = true
  submitError.value = ''
  const firstError = FIELD_ORDER.find((field) => errors.value[field])
  if (firstError) {
    await nextTick()
    const element = document.getElementById(fieldElementId(firstError))
    if (element instanceof HTMLElement) element.focus()
    return
  }
  saving.value = true
  try {
    const profile = buildVoiceProfile(form)
    await saveVoiceProfile(profile)
    emit('saved', profile)
  } catch (error) {
    submitError.value = `保存音色失败：${errorMessage(error)}`
    app.toast('error', submitError.value)
  } finally {
    saving.value = false
  }
}

watch(
  () => props.open,
  (open) => {
    if (open) resetForm()
  },
)

watch(
  () => ({ ...form }),
  () => {
    if (submitError.value) submitError.value = ''
  },
  { deep: true },
)
</script>

<template>
  <BaseModal
    :open="open"
    eyebrow=""
    title="新增音色"
    description="为同一个词，换一种口音听。配置只保存在本机。"
    size="lg"
    :close-disabled="saving"
    @close="close"
  >
    <form class="voice-form" novalidate @submit.prevent="save">
      <div v-if="submitError" class="inline-alert inline-alert--error mb-4" role="alert">
        <AlertCircle :size="16" class="inline-alert__icon" aria-hidden="true" />
        <p class="inline-alert__body">{{ submitError }}</p>
      </div>

      <!-- 名称 -->
      <div class="form-field">
        <div class="form-label-row">
          <label for="voice-form-name" class="field-label">
            显示名称 <span class="required-mark">必填</span>
          </label>
          <span class="counter" :class="{ 'is-over': nameLength > NAME_MAX_LENGTH }">
            {{ nameLength }}/{{ NAME_MAX_LENGTH }}
          </span>
        </div>
        <input
          id="voice-form-name"
          v-model="form.name"
          class="field-input"
          type="text"
          :maxlength="NAME_MAX_LENGTH"
          placeholder="例如：英音男声 · Ryan（雅思 Part 1）"
          autocomplete="off"
          :aria-invalid="errors.name ? 'true' : undefined"
          :aria-describedby="errors.name ? 'voice-form-name-error' : undefined"
          :data-autofocus="desktopAtOpen ? 'true' : undefined"
        />
        <p v-if="errors.name" id="voice-form-name-error" class="field-error" role="alert">
          <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
          {{ errors.name }}
        </p>
      </div>

      <!-- 口音 -->
      <div class="form-field">
        <label for="voice-form-accent" class="field-label">口音</label>
        <select
          id="voice-form-accent"
          v-model="form.accent"
          class="field-input"
          @change="onAccentChange"
        >
          <option v-for="option in ACCENT_OPTIONS" :key="option.value" :value="option.value">
            {{ option.label }}
          </option>
        </select>
        <p class="field-hint">口音决定标签展示与 Edge 可选音色；随机口音盲听会从全部音色中抽取。</p>
      </div>

      <!-- 引擎类型 -->
      <div class="form-field">
        <p id="provider-label" class="field-label">引擎类型</p>
        <div class="provider-grid" role="radiogroup" aria-labelledby="provider-label">
          <label
            v-for="type in PROVIDER_ORDER"
            :key="type"
            class="provider-option"
            :class="{ 'is-selected': form.providerType === type }"
          >
            <input
              class="sr-only"
              type="radio"
              name="voice-provider"
              :value="type"
              :checked="form.providerType === type"
              @change="onProviderChange(type)"
            />
            <span class="provider-option__icon">
              <component
                :is="providerIcons[type]"
                :size="18"
                :stroke-width="1.8"
                aria-hidden="true"
              />
            </span>
            <span class="min-w-0 flex-1">
              <span class="provider-option__title">
                {{ PROVIDER_META[type].label }}
                <span v-if="type === 'edge'" class="provider-option__badge">推荐</span>
              </span>
              <span class="provider-option__desc">{{ PROVIDER_META[type].tagline }}</span>
            </span>
            <span class="provider-option__check" aria-hidden="true">
              <Check v-if="form.providerType === type" :size="12" :stroke-width="3" />
            </span>
          </label>
        </div>
      </div>

      <!-- Edge -->
      <div v-if="form.providerType === 'edge'" class="engine-panel">
        <div class="form-field">
          <template v-if="form.accent !== 'other'">
            <label for="voice-form-edge-voice" class="field-label">Edge 音色</label>
            <select
              id="voice-form-edge-voice"
              v-model="form.edgeVoiceName"
              class="field-input"
              :aria-invalid="errors.edgeVoiceName ? 'true' : undefined"
              :aria-describedby="errors.edgeVoiceName ? 'voice-form-edge-error' : undefined"
            >
              <option
                v-for="voice in EDGE_VOICES[form.accent]"
                :key="voice.value"
                :value="voice.value"
              >
                {{ voice.name }} · {{ voice.style }}（{{ voice.value }}）
              </option>
            </select>
          </template>
          <template v-else>
            <label for="voice-form-edge-custom" class="field-label">
              Edge 音色名 <span class="required-mark">必填</span>
            </label>
            <input
              id="voice-form-edge-custom"
              v-model="form.edgeCustomVoice"
              class="field-input"
              type="text"
              placeholder="例如：en-IE-EmilyNeural"
              autocomplete="off"
              spellcheck="false"
              :aria-invalid="errors.edgeVoiceName ? 'true' : undefined"
              :aria-describedby="errors.edgeVoiceName ? 'voice-form-edge-error' : undefined"
            />
            <p class="field-hint">仅支持字母、数字与连字符；请填写 Edge 官方音色名。</p>
          </template>
          <p
            v-if="errors.edgeVoiceName"
            id="voice-form-edge-error"
            class="field-error"
            role="alert"
          >
            <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
            {{ errors.edgeVoiceName }}
          </p>
          <p v-else class="field-hint">
            免费 · 需联网 · 由 Microsoft Edge 神经语音合成，无需 API Key。
          </p>
        </div>
      </div>

      <!-- OpenAI 兼容 API -->
      <div v-else-if="form.providerType === 'openai_api'" class="engine-panel">
        <div class="form-field">
          <label for="voice-form-base-url" class="field-label">
            Base URL <span class="required-mark">必填</span>
          </label>
          <input
            id="voice-form-base-url"
            v-model="form.openaiBaseUrl"
            class="field-input"
            type="url"
            placeholder="https://api.openai.com/v1/audio/speech"
            autocomplete="off"
            spellcheck="false"
            :aria-invalid="errors.openaiBaseUrl ? 'true' : undefined"
            :aria-describedby="errors.openaiBaseUrl ? 'voice-form-base-url-error' : undefined"
          />
          <p
            v-if="errors.openaiBaseUrl"
            id="voice-form-base-url-error"
            class="field-error"
            role="alert"
          >
            <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
            {{ errors.openaiBaseUrl }}
          </p>
          <p v-else class="field-hint">兼容 OpenAI <code>/v1/audio/speech</code> 的服务地址。</p>
        </div>

        <div class="form-field">
          <label for="voice-form-api-key" class="field-label">
            API Key <span class="optional-mark">可选</span>
          </label>
          <div class="input-with-action">
            <input
              id="voice-form-api-key"
              v-model="form.openaiApiKey"
              class="field-input"
              :type="showKey ? 'text' : 'password'"
              placeholder="sk-…（仅保存在本机）"
              autocomplete="new-password"
              spellcheck="false"
            />
            <button
              type="button"
              class="input-action"
              :aria-label="showKey ? '隐藏 API Key' : '显示 API Key'"
              :title="showKey ? '隐藏 API Key' : '显示 API Key'"
              @click="showKey = !showKey"
            >
              <EyeOff v-if="showKey" :size="16" aria-hidden="true" />
              <Eye v-else :size="16" aria-hidden="true" />
            </button>
          </div>
          <p class="field-hint">
            本地兼容端点可留空。API Key 只保存在本机数据库，不会随 WebDAV
            同步上传，也不会出现在列表中。
          </p>
        </div>

        <div class="form-grid">
          <div class="form-field">
            <label for="voice-form-model" class="field-label">
              Model <span class="required-mark">必填</span>
            </label>
            <input
              id="voice-form-model"
              v-model="form.openaiModel"
              class="field-input"
              type="text"
              placeholder="tts-1"
              autocomplete="off"
              spellcheck="false"
              :aria-invalid="errors.openaiModel ? 'true' : undefined"
              :aria-describedby="errors.openaiModel ? 'voice-form-model-error' : undefined"
            />
            <p
              v-if="errors.openaiModel"
              id="voice-form-model-error"
              class="field-error"
              role="alert"
            >
              <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
              {{ errors.openaiModel }}
            </p>
          </div>
          <div class="form-field">
            <label for="voice-form-voice" class="field-label">
              Voice <span class="required-mark">必填</span>
            </label>
            <input
              id="voice-form-voice"
              v-model="form.openaiVoice"
              class="field-input"
              type="text"
              placeholder="alloy"
              autocomplete="off"
              spellcheck="false"
              :aria-invalid="errors.openaiVoice ? 'true' : undefined"
              :aria-describedby="errors.openaiVoice ? 'voice-form-voice-error' : undefined"
            />
            <p
              v-if="errors.openaiVoice"
              id="voice-form-voice-error"
              class="field-error"
              role="alert"
            >
              <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
              {{ errors.openaiVoice }}
            </p>
          </div>
        </div>
      </div>

      <!-- 系统语音 -->
      <div v-else-if="form.providerType === 'system'" class="engine-panel">
        <div class="form-field">
          <label for="voice-form-system-voice" class="field-label">
            系统语音名称 <span class="optional-mark">可选</span>
          </label>
          <input
            id="voice-form-system-voice"
            v-model="form.systemVoiceName"
            class="field-input"
            type="text"
            placeholder="留空使用默认英文语音"
            autocomplete="off"
          />
          <p class="field-hint">
            完全离线 · 调用 Windows 系统语音 · 音质取决于本机已安装的语音包。
          </p>
        </div>
      </div>

      <!-- 本地 ONNX -->
      <div v-else class="engine-panel">
        <div class="form-field">
          <label for="voice-form-onnx-path" class="field-label">
            ONNX 模型文件路径 <span class="required-mark">必填</span>
          </label>
          <div class="input-with-action">
            <input
              id="voice-form-onnx-path"
              v-model="form.onnxModelPath"
              class="field-input input-with-action__field"
              type="text"
              placeholder="D:\models\en_GB-alba-medium.onnx"
              autocomplete="off"
              spellcheck="false"
              :aria-invalid="errors.onnxModelPath ? 'true' : undefined"
              :aria-describedby="errors.onnxModelPath ? 'voice-form-onnx-path-error' : undefined"
            />
            <button
              type="button"
              class="input-action input-action--browse"
              aria-label="选择 ONNX 模型文件"
              title="选择 ONNX 模型文件"
              @click="pickModelPath"
            >
              <FolderOpen :size="16" aria-hidden="true" />
            </button>
          </div>
          <p
            v-if="errors.onnxModelPath"
            id="voice-form-onnx-path-error"
            class="field-error"
            role="alert"
          >
            <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
            {{ errors.onnxModelPath }}
          </p>
          <p v-else class="field-hint">需本机安装 Piper，模型文件需自行放置。</p>
        </div>

        <div class="form-grid form-grid--onnx">
          <div class="form-field">
            <label for="voice-form-onnx-speaker" class="field-label">Speaker ID</label>
            <input
              id="voice-form-onnx-speaker"
              v-model="form.onnxSpeakerId"
              class="field-input"
              type="number"
              min="0"
              step="1"
              inputmode="numeric"
              placeholder="0"
              :aria-invalid="errors.onnxSpeakerId ? 'true' : undefined"
              :aria-describedby="errors.onnxSpeakerId ? 'voice-form-onnx-speaker-error' : undefined"
            />
            <p
              v-if="errors.onnxSpeakerId"
              id="voice-form-onnx-speaker-error"
              class="field-error"
              role="alert"
            >
              <AlertCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
              {{ errors.onnxSpeakerId }}
            </p>
          </div>
          <div class="form-field">
            <label for="voice-form-onnx-piper" class="field-label">
              Piper 可执行路径 <span class="optional-mark">可选</span>
            </label>
            <div class="input-with-action">
              <input
                id="voice-form-onnx-piper"
                v-model="form.onnxPiperPath"
                class="field-input input-with-action__field"
                type="text"
                placeholder="留空从 PATH 查找 piper"
                autocomplete="off"
                spellcheck="false"
              />
              <button
                type="button"
                class="input-action input-action--browse"
                aria-label="选择 Piper 可执行文件"
                title="选择 Piper 可执行文件"
                @click="pickPiperPath"
              >
                <FolderOpen :size="16" aria-hidden="true" />
              </button>
            </div>
          </div>
        </div>
      </div>

      <!-- 默认音色 -->
      <div class="default-row">
        <div class="min-w-0">
          <p class="default-row__title">设为默认音色</p>
          <p class="default-row__desc">
            保存后，听写音频与词典发音会优先使用它；原默认音色会自动取消。
          </p>
        </div>
        <ToggleSwitch v-model="form.isDefault" label="设为默认音色" />
      </div>

      <p v-if="submitted && Object.keys(errors).length > 0" class="form-summary-error" role="alert">
        请检查标红的字段后再保存。
      </p>
    </form>

    <template #footer>
      <button type="button" class="btn btn-secondary" :disabled="saving" @click="close">
        取消
      </button>
      <button type="button" class="btn btn-primary voice-save" :disabled="saving" @click="save">
        <LoaderCircle v-if="saving" :size="16" class="animate-spin" aria-hidden="true" />
        保存音色
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.voice-form {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.form-field {
  min-width: 0;
}

.form-label-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.form-label-row .field-label {
  margin-bottom: 0;
}
.form-label-row + input {
  margin-top: 6px;
}

.required-mark {
  color: #e11d48;
  font-size: 11px;
  font-weight: 500;
}

.optional-mark {
  color: var(--text-faint);
  font-size: 11px;
  font-weight: 400;
}

.counter {
  color: var(--text-faint);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.counter.is-over {
  color: #e11d48;
  font-weight: 600;
}

.form-field .field-label {
  margin-bottom: 0;
}
.form-field > .field-input,
.form-field > .input-with-action,
.form-field > select {
  margin-top: 6px;
}

.form-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}

.form-grid--onnx {
  grid-template-columns: 120px minmax(0, 1fr);
}

.engine-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.provider-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
  margin-top: 6px;
}

.provider-option {
  display: flex;
  align-items: center;
  gap: 9px;
  min-height: 52px;
  padding: 8px 10px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-surface);
  cursor: pointer;
  transition:
    border-color 0.14s ease,
    background-color 0.14s ease;
}

.provider-option:hover {
  border-color: var(--border-strong);
}

.provider-option.is-selected {
  border-color: var(--text-primary);
  background: var(--bg-sidebar);
}

.provider-option__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 10px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.provider-option.is-selected .provider-option__icon {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.provider-option__title {
  display: flex;
  align-items: center;
  gap: 5px;
  color: var(--text-primary);
  font-size: 12.5px;
  font-weight: 600;
}

.provider-option__badge {
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 10px;
}

.provider-option__desc {
  display: block;
  margin-top: 1px;
  color: var(--text-muted);
  font-size: 11px;
}

.provider-option__check {
  display: grid;
  flex: none;
  place-items: center;
  width: 18px;
  height: 18px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: transparent;
}

.provider-option.is-selected .provider-option__check {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
}

.input-with-action {
  position: relative;
  display: flex;
  align-items: center;
}
.input-with-action__field {
  padding-right: 42px;
}

.input-action {
  position: absolute;
  top: 50%;
  right: 6px;
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 999px;
  color: var(--text-muted);
  transform: translateY(-50%);
}

.input-action:hover {
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.default-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.default-row__title {
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
}
.default-row__desc {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.form-summary-error {
  padding: 9px 12px;
  border: 1px solid rgba(244, 63, 94, 0.25);
  border-radius: 12px;
  background: rgba(244, 63, 94, 0.08);
  color: #be123c;
  font-size: 12px;
}
.dark .form-summary-error {
  color: #fda4af;
}

@media (max-width: 639px) {
  .form-grid,
  .form-grid--onnx,
  .provider-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
