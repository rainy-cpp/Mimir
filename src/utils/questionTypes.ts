/**
 * 雅思题型中文化映射表（Mimir v2.0+）：
 * 全站所有图表、列表、筛选器统一通过本模块将底层枚举转为清晰中文，严禁裸露枚举名。
 */

const QUESTION_TYPE_LABELS: Record<string, string> = {
  tfng: '判断题 (TFNG)',
  true_false_not_given: '判断题 (TFNG)',
  ynng: '观点判断 (YNNG)',
  yes_no_not_given: '观点判断 (YNNG)',
  single_choice: '单选题',
  mcq: '单选题',
  choice: '单选题',
  multi_choice: '多选题',
  multiple_choice: '多选题',
  mcq_multi: '多选题',
  fill_blank: '填空题',
  fill_in_blank: '填空题',
  gap_fill: '填空题',
  completion: '填空题',
  matching: '配对题',
  match: '配对题',
  heading_match: '段落配对题',
  short_answer: '简答题',
  short: '简答题',
  map_label: '地图/图表题',
  map: '地图/图表题',
  diagram: '地图/图表题',
}

export interface QuestionTypeOption {
  value: string
  label: string
}

export const QUESTION_TYPE_FILTER_OPTIONS: QuestionTypeOption[] = [
  { value: '', label: '全部题型' },
  { value: 'tfng', label: '判断题 (TFNG)' },
  { value: 'ynng', label: '观点判断 (YNNG)' },
  { value: 'fill_blank', label: '填空题' },
  { value: 'matching', label: '配对题' },
  { value: 'single_choice', label: '单选题' },
  { value: 'multi_choice', label: '多选题' },
  { value: 'short_answer', label: '简答题' },
  { value: 'map_label', label: '地图/图表题' },
]

export function normalizeQuestionTypeKey(raw: string | null | undefined): string {
  const lowered = (raw ?? '')
    .trim()
    .toLowerCase()
    .replace(/[-\s]+/g, '_')
  if (lowered === 'multiple_choice' || lowered === 'mcq_multi') return 'multi_choice'
  if (lowered === 'mcq' || lowered === 'choice') return 'single_choice'
  if (lowered === 'true_false_not_given') return 'tfng'
  if (lowered === 'yes_no_not_given') return 'ynng'
  if (lowered === 'fill_in_blank' || lowered === 'gap_fill' || lowered === 'completion') {
    return 'fill_blank'
  }
  if (lowered === 'match' || lowered === 'heading_match') return 'matching'
  if (lowered === 'short') return 'short_answer'
  if (lowered === 'map' || lowered === 'diagram') return 'map_label'
  return lowered
}

/** 将数据库/遥测题型枚举安全映射为中文展示名。 */
export function formatQuestionType(raw: string | null | undefined): string {
  const key = (raw ?? '')
    .trim()
    .toLowerCase()
    .replace(/[-\s]+/g, '_')
  if (!key) return '综合题型'
  if (QUESTION_TYPE_LABELS[key]) return QUESTION_TYPE_LABELS[key]
  const canonical = normalizeQuestionTypeKey(key)
  if (QUESTION_TYPE_LABELS[canonical]) return QUESTION_TYPE_LABELS[canonical]
  return raw?.trim() || '综合题型'
}
