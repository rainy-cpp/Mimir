/** 原生文件选择：唯一允许 import @tauri-apps/plugin-dialog 的地方。 */

import { open, save } from '@tauri-apps/plugin-dialog'

/** 与 docs/06 材料导入白名单完全一致。 */
export const AUDIO_EXTENSIONS = ['mp3', 'wav', 'm4a', 'aac', 'ogg', 'flac', 'webm']

function firstPath(result: string | string[] | null): string | null {
  if (Array.isArray(result)) return result[0] ?? null
  return result ?? null
}

async function pickFile(title: string, extensions: string[]): Promise<string | null> {
  const result = await open({
    title,
    multiple: false,
    directory: false,
    filters: [{ name: title, extensions }],
  })
  return firstPath(result)
}

export function pickAudioFile(): Promise<string | null> {
  return pickFile('选择听力音频', AUDIO_EXTENSIONS)
}

export function pickSrtFile(): Promise<string | null> {
  return pickFile('选择 SRT 字幕', ['srt'])
}

export function pickOnnxModelFile(): Promise<string | null> {
  return pickFile('选择 ONNX 模型', ['onnx'])
}

export function pickExecutableFile(): Promise<string | null> {
  return pickFile('选择 Piper 可执行文件', ['exe'])
}

/** 写作素材库导入：JSON 或 CSV。 */
export function pickWritingMaterialFile(): Promise<string | null> {
  return pickFile('选择写作素材文件', ['json', 'csv'])
}

/** 自由短文上传：仅 .txt / .md / .docx（解析在后端完成）。 */
export function pickEssayFile(): Promise<string | null> {
  return pickFile('选择短文文件', ['txt', 'md', 'docx'])
}

/** 口语模型导入：选择一个离线语音模型文件夹。 */
export async function pickSpeechModelDirectory(): Promise<string | null> {
  const result = await open({
    title: '选择离线语音模型文件夹',
    multiple: false,
    directory: true,
  })
  return firstPath(result)
}

/** 题库导入：选择一个包含 book.md 的 Markdown 书本文件夹。 */
export async function pickBookFolder(): Promise<string | null> {
  const result = await open({
    title: '选择 Markdown 题库文件夹',
    multiple: false,
    directory: true,
  })
  return firstPath(result)
}

/** 阅读笔记导出：选择 Obsidian Vault 目录。 */
export async function pickObsidianVaultDir(): Promise<string | null> {
  const result = await open({
    title: '选择 Obsidian Vault 导出目录',
    multiple: false,
    directory: true,
  })
  return firstPath(result)
}

/** 第三方插件导入：选择包含 manifest.json 的本地插件文件夹。 */
export async function pickPluginFolder(): Promise<string | null> {
  const result = await open({
    title: '选择插件文件夹（含 manifest.json）',
    multiple: false,
    directory: true,
  })
  return firstPath(result)
}

/** 背单词短文导入：多选带高亮标记的 .md 文件。 */
export async function pickVocabMarkdownFiles(): Promise<string[]> {
  const result = await open({
    title: '选择背单词 Markdown 短文（可多选）',
    multiple: true,
    directory: false,
    filters: [{ name: 'Markdown 短文', extensions: ['md'] }],
  })
  if (Array.isArray(result)) return result.filter((item): item is string => Boolean(item))
  return result ? [result] : []
}

/** 背单词短文批量导入：选择包含章节 .md 短文的文件夹。 */
export async function pickVocabPassageFolder(): Promise<string | null> {
  const result = await open({
    title: '选择雅思章节短文文件夹',
    multiple: false,
    directory: true,
  })
  return firstPath(result)
}

/** 单句练习句式题库导入：选择 .md 手册文件。 */
export function pickSentencePatternFile(): Promise<string | null> {
  return pickFile('选择句式题库 Markdown 文件', ['md'])
}

/** 整库备份导出路径。 */
export async function pickBackupSavePath(defaultFileName: string): Promise<string | null> {
  const result = await save({
    title: '导出本地备份',
    defaultPath: defaultFileName,
    filters: [{ name: 'Mimir 备份包', extensions: ['mimir-backup', 'gz'] }],
  })
  return result ?? null
}

/** 选择待恢复的本地备份包。 */
export function pickBackupArchiveFile(): Promise<string | null> {
  return pickFile('选择 Mimir 备份包', ['mimir-backup', 'gz'])
}
