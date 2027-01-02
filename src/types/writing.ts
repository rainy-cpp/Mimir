/** 写作训练与本地 GEC 数据契约（docs/06_ai.md §2.2，v1.3）。 */

export type WritingMode = 'imitation' | 'topic_drill'
export type GecIssueType = 'spelling' | 'grammar' | 'style' | 'punctuation'

// --- 本地语法/拼写纠错结果 (Local GEC) ---
export interface GecIssue {
  startChar: number // UTF-16 字符索引
  endChar: number
  originalText: string
  issueType: GecIssueType
  message: string
  suggestions: string[]
}

export interface LocalGecResult {
  engineName: string
  wordCount: number
  issues: GecIssue[]
}

// --- 单句写作素材 ---
export interface WritingMaterial {
  id: string
  mode: WritingMode
  topic: string
  difficulty: number
  exampleEn?: string
  patternHint?: string
  promptCn: string
  keyVocab: string[]
  referenceEn: string
}

// --- AI 自由短文四维批改报告（字段与 Prompt JSON 严格一致） ---
export interface DimensionScore {
  band: number
  comment: string
}

export type SentenceRevisionErrorType = 'grammar' | 'chinglish' | 'vocabulary' | 'coherence'

export interface SentenceRevision {
  original: string
  revised: string
  error_type: SentenceRevisionErrorType
  explanation: string
}

export interface RecurringWeaknesses {
  words: string[]
  patterns: string[]
}

export interface EssayAiFeedback {
  overall_band: number
  scores: {
    tr_ta: DimensionScore
    cc: DimensionScore
    lr: DimensionScore
    gra: DimensionScore
  }
  sentence_revisions: SentenceRevision[]
  recurring_weaknesses: RecurringWeaknesses
  polished_essay: string
  actionable_advice: string
}

// --- 单句 AI 进阶点评（grade_sentence_with_ai；snake_case 对齐 Prompt JSON） ---
export interface SentenceUpgrade {
  original: string
  better: string
  reason: string
}

export interface SentenceAiFeedback {
  band: number
  comment: string
  revised: string
  strengths: string[]
  improvements: string[]
  upgrades: SentenceUpgrade[]
  pattern_tip: string
}

export const WRITING_MODE_LABELS: Record<WritingMode, string> = {
  imitation: '单句仿写',
  topic_drill: '题材单句练习',
}

export const WRITING_TOPIC_LABELS: Record<string, string> = {
  education: '教育',
  technology: '科技',
  environment: '环境',
  health: '健康',
  society: '社会',
  work: '工作',
  general: '综合',
}

export function topicLabel(topic: string): string {
  return WRITING_TOPIC_LABELS[topic] ?? topic
}

export function difficultyLabel(level: number): string {
  if (level <= 1) return '1'
  if (level === 2) return '2'
  return '3'
}

export const REVISION_ERROR_LABELS: Record<string, string> = {
  grammar: '语法',
  chinglish: '中式表达',
  vocabulary: '词汇',
  coherence: '衔接',
}

// --- AI 引导小作文 · 书信类（v1.4.0；v1.4.1 起提示只给 5–6 个关键词） ---
export type GuidedLetterType =
  'invitation' | 'thanks' | 'advice' | 'application' | 'apology' | 'other'

export interface GuidedSentence {
  id: string
  /** 要写的中文内容（用户据此写英文） */
  promptCn: string
  /** 唯一提示（v1.4.1）：5–6 个英文关键词/短语；不再提供句型/完整句子提示 */
  keyVocab: string[]
  /** 提交本句后才显示的英文参考句 */
  referenceEn: string
}

export interface GuidedLetter {
  id: string
  guideType: 'letter' | string
  letterType: GuidedLetterType | string
  topic: string
  title: string
  salutation: string
  closing: string
  signature: string
  sentences: GuidedSentence[]
  referenceLetter: string
  tips: string[]
}

export const GUIDED_LETTER_TYPE_LABELS: Record<GuidedLetterType, string> = {
  invitation: '邀请信',
  thanks: '感谢信',
  advice: '建议信',
  application: '申请信',
  apology: '道歉信',
  other: '其他书信',
}

export const GUIDED_LETTER_TYPE_OPTIONS: GuidedLetterType[] = [
  'invitation',
  'thanks',
  'advice',
  'application',
  'apology',
  'other',
]

export function guidedLetterTypeLabel(value: string): string {
  return GUIDED_LETTER_TYPE_LABELS[value as GuidedLetterType] ?? '其他书信'
}
