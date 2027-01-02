<script setup lang="ts">
/**
 * 语音音色：随机口音盲听开关（与复习页共享）→ 音色库（试听 / 默认切换 / 删除）→
 * 新增自定义 Edge / OpenAI 兼容 API / 系统语音 / Piper ONNX 音色。
 */
import { computed, onBeforeUnmount, onMounted, reactive, ref, type Component } from 'vue'
import {
  AlertCircle,
  AudioLines,
  Cloud,
  Cpu,
  LoaderCircle,
  Monitor,
  PlugZap,
  Plus,
  RefreshCw,
  ShieldCheck,
  Square,
  Trash2,
  Volume2,
} from 'lucide-vue-next'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import PageHeader from '@/components/PageHeader.vue'
import SkeletonBlock from '@/components/SkeletonBlock.vue'
import StatePanel from '@/components/StatePanel.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import VoiceProfileModal from './VoiceProfileModal.vue'
import { toAudioUrl } from '@/api/audio'
import {
  deleteVoiceProfile,
  listVoiceProfiles,
  saveVoiceProfile,
  synthesizeSpeech,
} from '@/api/tts'
import { useAppStore } from '@/stores/app'
import { useSettingsStore } from '@/stores/settings'
import { errorMessage } from '@/utils/errors'
import { PREVIEW_TEXT, accentMeta, describeVoiceProfile, providerMeta } from '@/utils/voice'
import type { TtsProviderType, VoiceProfile } from '@/types/tts'

const props = withDefaults(defineProps<{ embedded?: boolean; compact?: boolean }>(), {
  embedded: false,
  compact: false,
})

const app = useAppStore()
const settings = useSettingsStore()

const profiles = ref<VoiceProfile[]>([])
const loading = ref(true)
const loadError = ref('')
const modalOpen = ref(false)

const previewingId = ref<string | null>(null)
const previewLoadingId = ref<string | null>(null)
const previewErrors = reactive<Record<string, string>>({})

const settingDefaultId = ref<string | null>(null)
const deleteTarget = ref<VoiceProfile | null>(null)
const deleting = ref(false)
const deleteError = ref('')

const providerIcons: Record<TtsProviderType, Component> = {
  edge: Cloud,
  openai_api: PlugZap,
  system: Monitor,
  local_onnx: Cpu,
}

let previewAudio: HTMLAudioElement | null = null
let previewToken = 0

const availableAccents = computed(() => {
  const seen = new Set<string>()
  const result: { code: string; label: string }[] = []
  for (const profile of profiles.value) {
    if (seen.has(profile.accent)) continue
    seen.add(profile.accent)
    const meta = accentMeta(profile.accent)
    result.push({ code: meta.code, label: meta.label })
  }
  return result
})

const deleteDescription = computed(() => {
  const target = deleteTarget.value
  if (!target) return ''
  if (profiles.value.length <= 1) {
    return `「${target.name}」是目前唯一的音色。删除后需要重新添加音色，才能继续合成听写音频与词典发音。此操作无法撤销。`
  }
  if (target.isDefault) {
    return `「${target.name}」是目前默认音色。删除后，系统会自动将最早创建的剩余音色设为默认；已缓存的音频文件不受影响。`
  }
  return `删除「${target.name}」后，它会从试听与随机口音列表中移除；历史缓存音频不受影响，其他音色保持不变。`
})

/* --------------------------------- loading --------------------------------- */

async function loadVoices(silent = false): Promise<void> {
  if (!silent) loading.value = true
  loadError.value = ''
  try {
    profiles.value = await listVoiceProfiles()
  } catch (error) {
    loadError.value = errorMessage(error)
  } finally {
    if (!silent) loading.value = false
  }
}

async function refreshVoices(): Promise<void> {
  if (loading.value) return
  stopPreview()
  await loadVoices()
  if (loadError.value) app.toast('error', `刷新音色列表失败：${loadError.value}`)
}

/* --------------------------------- preview --------------------------------- */

function stopPreview(): void {
  previewToken += 1
  if (previewAudio) {
    try {
      previewAudio.pause()
    } catch {
      /* ignore */
    }
    previewAudio = null
  }
  previewingId.value = null
  previewLoadingId.value = null
}

async function togglePreview(profile: VoiceProfile): Promise<void> {
  if (previewLoadingId.value === profile.id) return
  if (previewingId.value === profile.id) {
    stopPreview()
    return
  }
  stopPreview()
  const token = ++previewToken
  previewLoadingId.value = profile.id
  previewErrors[profile.id] = ''
  try {
    const result = await synthesizeSpeech(PREVIEW_TEXT, profile.id, 1.0)
    if (token !== previewToken) return
    const audio = new Audio(toAudioUrl(result.audioLocalPath))
    previewAudio = audio
    previewingId.value = profile.id
    previewLoadingId.value = null
    audio.addEventListener('ended', () => {
      if (token !== previewToken) return
      previewingId.value = null
      previewAudio = null
    })
    audio.addEventListener('error', () => {
      if (token !== previewToken) return
      const message = '音频无法播放，请检查该音色的配置后重试。'
      previewErrors[profile.id] = message
      app.toast('error', message)
      stopPreview()
    })
    try {
      await audio.play()
    } catch (error) {
      if (token !== previewToken) return
      const name = error instanceof Error ? error.name : ''
      const message =
        name === 'NotAllowedError'
          ? '浏览器阻止了试听播放，请再点一次试听。'
          : '音频无法播放，请检查该音色的配置后重试。'
      previewErrors[profile.id] = message
      app.toast('error', message)
      stopPreview()
    }
  } catch (error) {
    if (token !== previewToken) return
    previewLoadingId.value = null
    previewingId.value = null
    previewAudio = null
    const message = errorMessage(error)
    previewErrors[profile.id] = message
    app.toast('error', `试听失败：${message}`)
  }
}

/* --------------------------------- default --------------------------------- */

async function toggleDefault(profile: VoiceProfile, next: boolean): Promise<void> {
  if (settingDefaultId.value) return
  if (!next && profile.isDefault) {
    app.toast('info', '至少保留一个默认音色')
    return
  }
  if (next === profile.isDefault) return
  stopPreview()
  settingDefaultId.value = profile.id
  try {
    await saveVoiceProfile({ ...profile, isDefault: true })
    await loadVoices(true)
    app.toast('success', `已将「${profile.name}」设为默认音色`)
  } catch (error) {
    app.toast('error', `设置默认音色失败：${errorMessage(error)}`)
    void loadVoices(true)
  } finally {
    settingDefaultId.value = null
  }
}

/* ---------------------------------- delete --------------------------------- */

function openDelete(profile: VoiceProfile): void {
  stopPreview()
  deleteError.value = ''
  deleteTarget.value = profile
}

function onDeleteDialogToggle(value: boolean): void {
  if (value) return
  if (deleting.value) return
  deleteTarget.value = null
  deleteError.value = ''
}

async function confirmDelete(): Promise<void> {
  const target = deleteTarget.value
  if (!target || deleting.value) return
  deleting.value = true
  deleteError.value = ''
  try {
    await deleteVoiceProfile(target.id)
    stopPreview()
    deleteTarget.value = null
    await loadVoices(true)
    app.toast('success', `已删除音色「${target.name}」`)
  } catch (error) {
    deleteError.value = errorMessage(error)
    app.toast('error', `删除音色失败：${deleteError.value}`)
  } finally {
    deleting.value = false
  }
}

/* ---------------------------------- modal ---------------------------------- */

function openCreateModal(): void {
  stopPreview()
  modalOpen.value = true
}

async function onVoiceSaved(profile: VoiceProfile): Promise<void> {
  modalOpen.value = false
  await loadVoices(true)
  app.toast('success', `音色「${profile.name}」已保存`)
}

onMounted(() => {
  void loadVoices()
})

onBeforeUnmount(() => {
  stopPreview()
})
</script>

<template>
  <div class="voice-page" :class="{ 'voice-page--embedded': props.embedded }">
    <PageHeader
      v-if="!props.embedded"
      eyebrow=""
      title="语音音色"
      subtitle="同一个词，换一种口音听。让耳朵提前适应真实考场。"
    >
      <template #actions>
        <button type="button" class="btn btn-primary add-voice-btn" @click="openCreateModal">
          <Plus :size="17" :stroke-width="2.2" aria-hidden="true" />
          新增音色
        </button>
      </template>
    </PageHeader>

    <!-- 随机口音盲听 -->
    <section class="random-row" aria-labelledby="voice-random-title">
      <div class="min-w-0">
        <h2 id="voice-random-title" class="random-row__title">随机口音盲听</h2>
        <p class="random-row__desc">复习时从全部音色中随机抽取口音</p>
        <div v-if="availableAccents.length > 0 && !props.compact" class="random-row__accents">
          <span v-for="accent in availableAccents" :key="accent.code" class="banner-accent">
            {{ accent.code }} · {{ accent.label }}
          </span>
        </div>
      </div>
      <div class="random-row__control">
        <span class="random-row__status" :class="{ 'is-on': settings.randomAccent }">
          {{ settings.randomAccent ? '已开启' : '未开启' }}
        </span>
        <ToggleSwitch
          :model-value="settings.randomAccent"
          label="随机口音盲听"
          @update:model-value="settings.setRandomAccent($event)"
        />
      </div>
    </section>

    <!-- 音色库 -->
    <div class="voice-list-head">
      <h2 class="voice-list-title">
        我的音色
        <span class="voice-count tabular-nums">{{ profiles.length }}</span>
      </h2>
      <div class="voice-list-head__actions">
        <button
          type="button"
          class="icon-btn"
          aria-label="刷新音色列表"
          title="刷新音色列表"
          :disabled="loading"
          @click="refreshVoices"
        >
          <LoaderCircle v-if="loading" :size="15" class="animate-spin" aria-hidden="true" />
          <RefreshCw v-else :size="15" :stroke-width="1.75" aria-hidden="true" />
        </button>
        <button type="button" class="btn btn-primary btn-sm" @click="openCreateModal">
          <Plus :size="14" :stroke-width="1.75" aria-hidden="true" />
          新增音色
        </button>
      </div>
    </div>

    <!-- 骨架 -->
    <div
      v-if="loading && profiles.length === 0"
      class="voice-grid"
      aria-busy="true"
      aria-label="正在加载音色列表"
    >
      <div v-for="n in 4" :key="n" class="paper-card voice-skeleton" aria-hidden="true">
        <div class="voice-skeleton__top">
          <SkeletonBlock width="52px" height="52px" radius="15px" />
          <div class="voice-skeleton__lines">
            <SkeletonBlock width="58%" height="18px" />
            <SkeletonBlock width="38%" height="11px" />
          </div>
        </div>
        <SkeletonBlock height="44px" radius="12px" />
        <div class="voice-skeleton__foot">
          <SkeletonBlock width="74px" height="38px" radius="11px" />
          <SkeletonBlock width="118px" height="26px" radius="999px" />
        </div>
      </div>
      <span class="sr-only">正在加载音色，请稍候…</span>
    </div>

    <!-- 首次加载失败 -->
    <StatePanel
      v-else-if="loadError && profiles.length === 0"
      tone="error"
      title="音色列表加载失败"
      :description="loadError"
    >
      <button type="button" class="btn btn-primary" :disabled="loading" @click="refreshVoices">
        <LoaderCircle v-if="loading" :size="16" class="animate-spin" aria-hidden="true" />
        <RefreshCw v-else :size="16" aria-hidden="true" />
        重新加载
      </button>
      <button type="button" class="btn btn-secondary" @click="openCreateModal">
        <Plus :size="16" aria-hidden="true" />
        新增音色
      </button>
    </StatePanel>

    <!-- 空态 -->
    <StatePanel
      v-else-if="profiles.length === 0"
      title="还没有音色"
      description="添加一个 Edge、OpenAI 兼容 API、系统或本地 ONNX 音色，就能开始试听、设为默认，并在复习时随机抽取口音。"
    >
      <template #art>
        <div class="voice-empty-art" aria-hidden="true">
          <span class="voice-empty-art__ring"></span>
          <span class="voice-empty-art__disc">
            <AudioLines :size="38" :stroke-width="1.6" />
          </span>
          <span class="voice-empty-art__dot voice-empty-art__dot--a"></span>
          <span class="voice-empty-art__dot voice-empty-art__dot--b"></span>
        </div>
      </template>
      <button type="button" class="btn btn-primary" @click="openCreateModal">
        <Plus :size="16" :stroke-width="2.2" aria-hidden="true" />
        新增第一个音色
      </button>
    </StatePanel>

    <!-- 列表 -->
    <template v-else>
      <div v-if="loadError" class="inline-alert inline-alert--info mb-4" role="status">
        <AlertCircle :size="16" class="inline-alert__icon" aria-hidden="true" />
        <p class="inline-alert__body">
          <span class="font-semibold">刷新音色列表失败，当前显示的是上一次的数据：</span
          >{{ loadError }}
        </p>
        <button type="button" class="inline-alert__action" @click="refreshVoices">重试</button>
      </div>

      <div class="voice-grid">
        <article
          v-for="profile in profiles"
          :key="profile.id"
          class="paper-card voice-card"
          :class="{ 'is-default': profile.isDefault }"
        >
          <div class="voice-card__top">
            <span
              class="accent-badge"
              :class="`accent-badge--${accentMeta(profile.accent).tone}`"
              :aria-label="`${accentMeta(profile.accent).label}（${profile.accent}）`"
            >
              <span class="accent-badge__code font-display">{{
                accentMeta(profile.accent).code
              }}</span>
              <span class="accent-badge__label">{{ accentMeta(profile.accent).label }}</span>
            </span>
            <div class="min-w-0 flex-1">
              <div class="voice-card__title-row">
                <h3 class="voice-card__name font-editorial">{{ profile.name }}</h3>
                <span v-if="profile.isDefault" class="default-badge">
                  <span class="default-badge__dot" aria-hidden="true"></span>
                  默认
                </span>
              </div>
              <p class="voice-card__provider">
                <component
                  :is="providerIcons[profile.providerType] ?? Cloud"
                  :size="12"
                  :stroke-width="1.9"
                  aria-hidden="true"
                />
                <span>{{ providerMeta(profile.providerType).label }}</span>
                <span class="voice-card__avail">
                  · {{ providerMeta(profile.providerType).availability }}
                </span>
              </p>
            </div>
          </div>

          <div class="voice-config">
            <span class="voice-config__label">配置</span>
            <code class="voice-config__value" :title="describeVoiceProfile(profile)">{{
              describeVoiceProfile(profile)
            }}</code>
          </div>

          <p v-if="previewErrors[profile.id]" class="voice-card__error" role="alert">
            <AlertCircle :size="13" :stroke-width="2" aria-hidden="true" />
            <span>{{ previewErrors[profile.id] }}</span>
          </p>

          <div class="voice-card__foot">
            <button
              type="button"
              class="btn btn-secondary btn-sm voice-preview-btn"
              :class="{ 'is-playing': previewingId === profile.id }"
              :disabled="previewLoadingId === profile.id"
              :aria-label="
                previewingId === profile.id
                  ? `停止试听 ${profile.name}`
                  : previewLoadingId === profile.id
                    ? `正在合成 ${profile.name}`
                    : `试听 ${profile.name}`
              "
              :aria-busy="previewLoadingId === profile.id || undefined"
              @click="togglePreview(profile)"
            >
              <LoaderCircle
                v-if="previewLoadingId === profile.id"
                :size="14"
                class="animate-spin"
                aria-hidden="true"
              />
              <Square
                v-else-if="previewingId === profile.id"
                :size="12"
                fill="currentColor"
                aria-hidden="true"
              />
              <Volume2 v-else :size="15" :stroke-width="1.9" aria-hidden="true" />
              {{
                previewLoadingId === profile.id
                  ? '合成中…'
                  : previewingId === profile.id
                    ? '停止'
                    : '试听'
              }}
            </button>

            <div class="voice-default">
              <span class="voice-default__label">
                {{ profile.isDefault ? '当前默认' : '设为默认' }}
              </span>
              <ToggleSwitch
                :model-value="profile.isDefault"
                :label="`将 ${profile.name} 设为默认音色`"
                :loading="settingDefaultId === profile.id"
                :disabled="Boolean(settingDefaultId) && settingDefaultId !== profile.id"
                @update:model-value="toggleDefault(profile, $event)"
              />
            </div>

            <button
              type="button"
              class="icon-btn voice-delete"
              :aria-label="`删除音色 ${profile.name}`"
              :title="`删除音色 ${profile.name}`"
              :disabled="deleting"
              @click="openDelete(profile)"
            >
              <Trash2 :size="16" :stroke-width="1.9" aria-hidden="true" />
            </button>
          </div>
        </article>

        <button type="button" class="voice-add-card" @click="openCreateModal">
          <span class="voice-add-card__icon">
            <Plus :size="20" :stroke-width="2" aria-hidden="true" />
          </span>
          <span class="min-w-0">
            <span class="voice-add-card__title">新增音色</span>
            <span class="voice-add-card__desc"> 接入自定义 API、系统语音或 Piper ONNX 模型 </span>
          </span>
        </button>
      </div>

      <p v-if="!props.compact" class="voice-footnote">
        <ShieldCheck :size="14" :stroke-width="1.75" aria-hidden="true" />
        音色配置与 API Key 只保存在本机数据库，不会随 WebDAV 同步上传。
      </p>
    </template>

    <VoiceProfileModal :open="modalOpen" @close="modalOpen = false" @saved="onVoiceSaved" />

    <ConfirmDialog
      :open="Boolean(deleteTarget)"
      title="删除这个音色？"
      :description="deleteDescription"
      confirm-label="删除音色"
      cancel-label="保留音色"
      :loading="deleting"
      :error="deleteError"
      @update:open="onDeleteDialogToggle"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.voice-page {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

.random-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 16px;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-sidebar);
}

.random-row__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
}

.random-row__desc {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 12px;
}

.random-row__accents {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 8px;
}

.banner-accent {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-surface);
  color: var(--text-muted);
  font-size: 10.5px;
}

.random-row__control {
  display: flex;
  flex: none;
  align-items: center;
  gap: 10px;
}

.random-row__status {
  color: var(--text-muted);
  font-size: 12px;
}

.random-row__status.is-on {
  color: var(--text-primary);
  font-weight: 500;
}

.voice-list-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.voice-list-title {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--text-primary);
  font-size: 14px;
  font-weight: 600;
}

.voice-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
}

.voice-list-head__actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.voice-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 10px;
}

.voice-page:not(.voice-page--embedded) .voice-grid {
  grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
}

.voice-skeleton {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px;
}

.voice-skeleton__top {
  display: flex;
  align-items: center;
  gap: 12px;
}

.voice-skeleton__lines {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 6px;
}

.voice-skeleton__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.voice-empty-art {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border: 1px solid var(--border-subtle);
  border-radius: 14px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
}

.voice-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  border-radius: 14px;
}

.voice-card.is-default {
  border-color: var(--border-strong);
  background: var(--bg-sidebar);
}

.voice-card__top {
  display: flex;
  align-items: center;
  gap: 11px;
}

.accent-badge {
  display: flex;
  flex: none;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  width: 42px;
  height: 42px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-subtle);
  color: var(--text-primary);
}

.accent-badge__code {
  font-size: 12px;
  font-weight: 700;
  line-height: 1;
}

.accent-badge__label {
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 9.5px;
  line-height: 1;
}

.voice-card__title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.voice-card__name {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.3;
}

.default-badge {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  font-size: 10px;
  font-weight: 600;
}

.default-badge__dot {
  display: none;
}

.voice-card__provider {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.voice-config {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border-radius: 10px;
  background: var(--bg-subtle);
  font-size: 11.5px;
}

.voice-config__label {
  flex: none;
  color: var(--text-muted);
}

.voice-config__value {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-secondary);
}

.voice-card__error {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  color: #e11d48;
  font-size: 12px;
}

.voice-card__foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding-top: 4px;
}

.voice-preview-btn.is-playing {
  background: var(--accent-solid);
  color: var(--accent-solid-fg);
  border-color: transparent;
}

.voice-default {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

.voice-default__label {
  color: var(--text-muted);
  font-size: 11.5px;
}

.voice-delete {
  width: 32px;
  height: 32px;
}

.voice-add-card {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 14px;
  border: 1px dashed var(--border-strong);
  border-radius: 14px;
  background: transparent;
  color: var(--text-secondary);
  text-align: left;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.voice-add-card:hover {
  background: var(--bg-sidebar);
  color: var(--text-primary);
}

.voice-add-card__icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  border-radius: 999px;
  background: var(--bg-subtle);
}

.voice-add-card__title {
  display: block;
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
}

.voice-add-card__desc {
  display: block;
  margin-top: 2px;
  color: var(--text-muted);
  font-size: 11.5px;
}

.voice-footnote {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--text-faint);
  font-size: 11.5px;
}
</style>
