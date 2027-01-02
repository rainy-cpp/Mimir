<script setup lang="ts">
/**
 * 设置 → 使用说明与数据导入：内置标准书面语《数据导入说明》、快捷键与目录定位。
 */
import { ref } from 'vue'
import { Copy, FolderOpen, RotateCcw } from 'lucide-vue-next'
import importGuideRaw from '../../../docs/USER_DATA_IMPORT_GUIDE.md?raw'
import { openDataDir, openLogsDir } from '@/api/dev'
import { openOnboarding } from '@/composables/useOnboarding'
import { useSettingsModal } from '@/composables/useSettingsModal'
import { useAppStore } from '@/stores/app'
import { COACH_COMMANDS } from '@/types/ai_coach'
import { errorMessage } from '@/utils/errors'

type DocTopic = 'import' | 'copilot' | 'listening' | 'writing-speaking' | 'sync-models'

const TOPICS: { id: DocTopic; label: string }[] = [
  { id: 'import', label: '数据导入说明' },
  { id: 'copilot', label: 'AI 对话' },
  { id: 'listening', label: '精听与复习' },
  { id: 'writing-speaking', label: '写作与口语' },
  { id: 'sync-models', label: '同步与模型' },
]

const PATTERN_TEMPLATE = `## 作文\n### 观点表达\n#### 001. \`play a pivotal role in\`（在……中起关键作用）\n- **例句**：*Education plays a pivotal role in social mobility.*\n- **练习**：公共交通在缓解城市拥堵中起关键作用。\n- **答案**：Public transport plays a pivotal role in alleviating urban congestion.`

const app = useAppStore()
const settingsModal = useSettingsModal()
const activeTopic = ref<DocTopic>('import')

async function copyPatternTemplate(): Promise<void> {
  try {
    await navigator.clipboard.writeText(PATTERN_TEMPLATE)
    app.toast('success', '已复制句式手册模板')
  } catch {
    app.toast('error', '复制失败')
  }
}

async function handleOpenDataDir(): Promise<void> {
  try {
    await openDataDir()
  } catch (err) {
    app.toast('error', errorMessage(err, '无法打开数据目录'))
  }
}

async function handleOpenLogsDir(): Promise<void> {
  try {
    await openLogsDir()
  } catch (err) {
    app.toast('error', errorMessage(err, '无法打开日志目录'))
  }
}

function handleReopenOnboarding(): void {
  settingsModal.closeSettingsModal()
  openOnboarding()
}
</script>

<template>
  <div class="guide-docs">
    <div class="guide-tabs" role="tablist" aria-label="说明文档分类">
      <button
        v-for="topic in TOPICS"
        :key="topic.id"
        type="button"
        role="tab"
        class="guide-tab"
        :class="{ 'is-active': activeTopic === topic.id }"
        :aria-selected="activeTopic === topic.id"
        @click="activeTopic = topic.id"
      >
        {{ topic.label }}
      </button>
    </div>

    <!-- 数据导入说明 -->
    <div v-if="activeTopic === 'import'" class="guide-section">
      <div class="guide-toolbar">
        <button type="button" class="btn btn-secondary btn-sm" @click="copyPatternTemplate">
          <Copy :size="13" aria-hidden="true" />
          复制句式格式模板
        </button>
        <button type="button" class="btn btn-secondary btn-sm" @click="handleOpenDataDir">
          <FolderOpen :size="13" aria-hidden="true" />
          打开数据目录
        </button>
        <button type="button" class="btn btn-secondary btn-sm" @click="handleOpenLogsDir">
          <FolderOpen :size="13" aria-hidden="true" />
          打开日志目录
        </button>
        <button type="button" class="btn btn-ghost btn-sm" @click="handleReopenOnboarding">
          <RotateCcw :size="13" aria-hidden="true" />
          重新查看首次引导
        </button>
      </div>
      <pre class="guide-md-raw scroll-soft">{{ importGuideRaw }}</pre>
    </div>

    <!-- AI 对话 -->
    <div v-else-if="activeTopic === 'copilot'" class="guide-section">
      <article class="guide-block">
        <h3 class="guide-block__title">本地学情快照（只读聚合）</h3>
        <p class="guide-block__desc">
          Copilot 回答前仅在本地读取三类聚合统计（约 500
          token），不包含完整文章、原始录音，也不会上传整个数据库：
        </p>
        <ul class="guide-list">
          <li><strong>听力</strong>：近 14 天练习量与准确率、高频错词 Top 10、错误类型占比</li>
          <li><strong>写作</strong>：近 14 天批改篇数、平均分、最弱维度、高频弱点 Top 5</li>
          <li><strong>复习</strong>：今日 FSRS 到期卡片总数</li>
        </ul>
      </article>

      <article class="guide-block">
        <h3 class="guide-block__title">快捷指令（未配置 LLM 亦可离线使用）</h3>
        <ul class="guide-cmd-list">
          <li v-for="cmd in COACH_COMMANDS" :key="cmd.command" class="guide-cmd-item">
            <code>{{ cmd.usage }}</code>
            <span>{{ cmd.description }}</span>
          </li>
        </ul>
      </article>

      <article class="guide-block">
        <h3 class="guide-block__title">默认 Windows 快捷键（可在「快捷键」分页自定义）</h3>
        <ul class="guide-list">
          <li>
            <kbd class="kbd">Ctrl</kbd>+<kbd class="kbd">L</kbd> 打开 / 关闭右侧 Copilot 侧边栏
          </li>
          <li><kbd class="kbd">Alt</kbd>+<kbd class="kbd">V</kbd> 开始 / 停止口语语音录入</li>
          <li><kbd class="kbd">Ctrl</kbd>+<kbd class="kbd">B</kbd> 折叠 / 展开左侧导航栏</li>
          <li><kbd class="kbd">Tab</kbd> 精听重播当前句</li>
          <li><kbd class="kbd">Ctrl</kbd>+<kbd class="kbd">Enter</kbd> 提交听写 / 写作批改</li>
          <li><kbd class="kbd">Alt</kbd>+<kbd class="kbd">R</kbd> 快速跳转复习页</li>
        </ul>
      </article>
    </div>

    <!-- 精听与复习 -->
    <div v-else-if="activeTopic === 'listening'" class="guide-section">
      <article class="guide-block">
        <h3 class="guide-block__title">精听工作台</h3>
        <ul class="guide-list">
          <li>
            支持导入本地音频（MP3 / WAV / M4A / AAC / OGG / FLAC / WEBM）与对应 SRT
            字幕，逐句切片听写。
          </li>
          <li>
            提供三级渐进提示（词数提示 → 首字母提示 → 查看原句），提交后按词级 Diff
            标记漏词、拼写与多词。
          </li>
          <li>点击任意错词可离线查阅 ECDICT 词典与音标，并一键加入 FSRS 错词队列。</li>
        </ul>
      </article>

      <article class="guide-block">
        <h3 class="guide-block__title">学习计划与 FSRS 复习队列</h3>
        <p class="guide-block__desc">
          今日复习加载上限 =
          <strong>每日目标 − 今日已复习</strong
          >，且不超过当前到期卡片数。达到今日目标后剩余到期卡片会顺延至次日，不会丢失。
        </p>
        <ul class="guide-list">
          <li>
            复习卡片优先播放原声切片；开启「随机口音盲听」后将从已配置音色中随机朗读，帮助适应考场多口音。
          </li>
          <li>
            评分按键 1–4 对应「忘记 / 困难 / 良好 / 简单」，按 FSRS 记忆曲线自动调度下次复习时间。
          </li>
        </ul>
      </article>
    </div>

    <!-- 写作与口语 -->
    <div v-else-if="activeTopic === 'writing-speaking'" class="guide-section">
      <article class="guide-block">
        <h3 class="guide-block__title">写作训练三种模式</h3>
        <ul class="guide-list">
          <li>
            <strong>单句仿写</strong>：先看中文独立成句；第 1 次提示给句式，第 2
            次提示给关键句；提交后对比参考句、查看本地 GEC 纠错与 AI 点评。
          </li>
          <li>
            <strong>小作文引导</strong>：输入题目后由 AI 拆解为 5–7
            句中文要点；逐句作答（提示仅给关键词），全部完成后自动拼成完整书信。
          </li>
          <li>
            <strong>自由短文</strong>：支持 <code>.txt</code> / <code>.md</code> /
            <code>.docx</code> 导入与本地预检；AI
            输出预估分、四维评语（TR/TA、CC、LR、GRA）、逐句修改与润色范文。
          </li>
        </ul>
      </article>

      <article class="guide-block">
        <h3 class="guide-block__title">口语训练三种模式</h3>
        <ul class="guide-list">
          <li>
            <strong>自由对话</strong
            >：可选「朋友」或「语法伙伴」，支持按空格录音或文字输入，实时反馈语速、最长停顿与口头禅。
          </li>
          <li>
            <strong>雅思模拟考</strong>：固定考官角色，覆盖 Part 1 / 2 / 3（Part 2 提供 1 分钟准备 +
            2 分钟作答计时题卡）。
          </li>
          <li>
            <strong>读音纠正</strong>：本机离线运行 ASR + ECDICT 音标 + YIN
            语调分析，高亮标注读偏的音素并对比语调曲线。
          </li>
        </ul>
      </article>
    </div>

    <!-- 同步与模型 -->
    <div v-else class="guide-section">
      <article class="guide-block">
        <h3 class="guide-block__title">局域网双向同步</h3>
        <ul class="guide-list">
          <li>
            <strong>使用方式</strong>：在同一局域网下，一端点击「等待连接」生成 6
            位配对码，另一端切到「连接设备」点击设备并输码（搜不到可手动输入 IP:端口）。
          </li>
          <li>
            <strong>会同步</strong>：FSRS
            卡片与复习日志、听写记录、单词本、阅读批注、长难句分析、草稿纸与学习偏好；可选勾选同步真题
            `.md` 与音频 `.mp3`。
          </li>
          <li><strong>不同步</strong>：API Key、本地模型和 TTS 缓存不会离开本机。</li>
          <li>
            <strong>安全与清理</strong>：配对码连续输错 3
            次自动关闭临时端口；关闭弹窗或同步完成后立即释放。
          </li>
        </ul>
      </article>

      <article class="guide-block">
        <h3 class="guide-block__title">离线语音模型与本地目录</h3>
        <ul class="guide-list">
          <li>
            应用数据目录：<code>%APPDATA%\com.ieltslite.app</code>；离线语音模型位于其
            <code>models/</code> 子目录，不随安装包分发。
          </li>
          <li>
            推荐 ASR 模型为 Whisper tiny.en（int8 量化，约 112
            MB），可在「语音与离线模型」中一键下载、导入本地目录或随时卸载内存。
          </li>
        </ul>
      </article>
    </div>
  </div>
</template>

<style scoped>
.guide-toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.guide-md-raw {
  margin: 0;
  padding: 14px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--ui-radius-md);
  background: var(--bg-sidebar);
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 12.5px;
  line-height: 1.7;
  white-space: pre-wrap;
  word-break: break-word;
}

.guide-docs {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.guide-tabs {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 3px;
  border: 1px solid var(--border-subtle);
  border-radius: 999px;
  background: var(--bg-sidebar);
  align-self: flex-start;
}

.guide-tab {
  height: 26px;
  padding: 0 11px;
  border-radius: 999px;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.guide-tab:hover {
  color: var(--text-primary);
}

.guide-tab.is-active {
  background: var(--accent);
  color: var(--accent-solid-fg);
}

.guide-section {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.guide-block {
  padding: 14px 16px;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-sidebar);
}

.guide-block__title {
  color: var(--text-primary);
  font-size: 13.5px;
  font-weight: 600;
}

.guide-block__desc {
  margin-top: 6px;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.65;
}

.guide-list {
  display: flex;
  flex-direction: column;
  gap: 7px;
  margin-top: 8px;
  padding-left: 16px;
  list-style: disc;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.guide-list strong {
  color: var(--text-primary);
  font-weight: 600;
}

.guide-docs code {
  padding: 1px 5px;
  border-radius: 6px;
  background: var(--bg-subtle);
  color: var(--text-primary);
  font-family: ui-monospace, 'SFMono-Regular', Consolas, monospace;
  font-size: 11.5px;
}

.guide-cmd-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 10px;
}

.guide-cmd-item {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px 12px;
  font-size: 12.5px;
  color: var(--text-secondary);
}

.guide-cmd-item code {
  min-width: 132px;
  color: var(--accent);
  background: var(--accent-soft);
  font-weight: 600;
}
</style>
