/** LLM 配置、作文批改、单句 AI 点评与 CLI 教练 IPC 封装（docs/06_ai.md §2.3）。 */

import { call } from './client'
import type { CoachQueryRequest, CoachQueryResponse, LlmProfile } from '@/types/ai_coach'
import type {
  CompactCopilotContext,
  LearningDiagnostics,
  MasteryAnalyticsReport,
  WrongItemDrillDown,
} from '@/types/analytics'
import type { EssayAiFeedback, SentenceAiFeedback, WritingMaterial } from '@/types/writing'

export function listLlmProfiles(): Promise<LlmProfile[]> {
  return call<LlmProfile[]>('list_llm_profiles')
}

/** 保存/更新 LLM 配置；返回 profile id。isDefault=true 时后端会取消旧默认。 */
export function saveLlmProfile(profile: LlmProfile): Promise<string> {
  return call<string>('save_llm_profile', { profile })
}

export function deleteLlmProfile(id: string): Promise<boolean> {
  return call<boolean>('delete_llm_profile', { id })
}

/** 自由短文：本地 GEC 预检 → LLM 四维精批 → 落库 + 沉淀弱点。 */
export function gradeEssayWithAi(
  title: string,
  content: string,
  sourceFile?: string | null,
): Promise<EssayAiFeedback> {
  return call<EssayAiFeedback>('grade_essay_with_ai', {
    title,
    content,
    sourceFile: sourceFile ?? null,
  })
}

/** 单句 AI 进阶点评（写/刷新素材 + 落库 + 弱点沉淀）。 */
export function gradeSentenceWithAi(
  materialId: string,
  userText: string,
): Promise<SentenceAiFeedback> {
  return call<SentenceAiFeedback>('grade_sentence_with_ai', { materialId, userText })
}

/** 按题材用 LLM 生成 count 道中译英单句并入库；返回新素材。 */
export function generateTopicDrills(topic: string, count: number): Promise<WritingMaterial[]> {
  return call<WritingMaterial[]>('generate_topic_drills', { topic, count })
}

/** 把写作错词/句式一键加入现有 FSRS 复习队列（module_type='writing'）。 */
export function addWritingMistake(word: string, errorType = 'writing_weakness'): Promise<string> {
  return call<string>('add_writing_mistake', { word, errorType })
}

/** AI CLI 统一入口：斜杠指令 + 自然语言，加上本地学情快照。 */
export function queryAiCoach(req: CoachQueryRequest): Promise<CoachQueryResponse> {
  return call<CoachQueryResponse>('query_ai_coach', { req })
}

/**
 * 四张学情诊断图（§5.8）：题型短板排行、耗时 vs 正确率象限、高频重复划词、
 * 严格模考估分趋势。`daysWindow` 默认 30 天（后端限制 1–365）。
 */
export function getLearningDiagnostics(daysWindow = 30): Promise<LearningDiagnostics> {
  return call<LearningDiagnostics>('get_learning_diagnostics_cmd', { daysWindow })
}

/** 数据化掌握度分析报告（贝叶斯掌握度、ROI 提分榜、EWMA/Elo 估分、FSRS 掌握量、阅读配速趋势）。 */
export function getMasteryAnalytics(daysWindow = 30): Promise<MasteryAnalyticsReport> {
  return call<MasteryAnalyticsReport>('get_mastery_analytics_cmd', { daysWindow })
}

/**
 * 600–1000 token 的压缩学情快照：返回结构化 `snapshot` 与后端裁剪后的
 * `compactJson` 原文，供 Copilot 上下文展示与核对。
 */
export function getCopilotProfileSnapshot(daysWindow = 30): Promise<CompactCopilotContext> {
  return call<CompactCopilotContext>('get_copilot_profile_snapshot', { daysWindow })
}

export interface DrillDownWrongItemsParams {
  bookId?: string | null
  unitLabel?: string | null
  limit?: number
}

/** 写入本地学习遥测事件（如有效学习心跳 `study_heartbeat`）。 */
export function recordTelemetry(
  eventType: string,
  module: string,
  topicOrKey: string,
  durationMs = 0,
  isCorrect?: boolean,
  payloadJson?: string,
): Promise<string> {
  return call<string>('record_telemetry', {
    eventType,
    module,
    topicOrKey,
    payloadJson: payloadJson ?? null,
    durationMs,
    isCorrect: isCorrect ?? null,
  })
}

/**
 * 按书本 + unit 按需下钻具体错题，对应 `drill_down_wrong_items_cmd`。
 * 参数 camelCase 映射到后端 `book_id` / `unit_label` / `limit`；空值传 null 表示不过滤。
 */
export function drillDownWrongItems(
  params: DrillDownWrongItemsParams = {},
): Promise<WrongItemDrillDown[]> {
  return call<WrongItemDrillDown[]>('drill_down_wrong_items_cmd', {
    bookId: params.bookId || null,
    unitLabel: params.unitLabel || null,
    limit: params.limit ?? 20,
  })
}
