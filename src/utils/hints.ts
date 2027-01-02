/**
 * 三级渐进提示工具（不懂的地方先自己撑一下，再逐级求助）。
 * 仅处理英文句子的词形遮罩，不参与任何 Diff 判断。
 */

export type HintLevel = 0 | 1 | 2 | 3
export type MaskLevel = 1 | 2

export interface HintOption {
  level: 1 | 2 | 3
  label: string
  description: string
}

export const HINT_OPTIONS: HintOption[] = [
  { level: 1, label: '词数下划线', description: '只告诉你这句话有几个词' },
  { level: 2, label: '首字母提示', description: '亮出每个词的开头字母' },
  { level: 3, label: '显示原文', description: '显示完整原文' },
]

const WORD_PATTERN = /[A-Za-z0-9]+(?:['’-][A-Za-z0-9]+)*/g

/** 从英文句子中提取“词”：连字符与缩写撇号算同一个词。 */
function extractWords(sentence: string): string[] {
  return (sentence ?? '').match(WORD_PATTERN) ?? []
}

export function countSentenceWords(sentence: string): number {
  return extractWords(sentence).length
}

/** 用户草稿的词数：按空白切分（允许空输入 → 0）。 */
export function countDraftWords(text: string): number {
  const trimmed = (text ?? '').trim()
  return trimmed ? trimmed.split(/\s+/).length : 0
}

/**
 * 遮罩单个单词。
 * - level 1：等长下划线，不暴露任何字母；
 * - level 2：保留首字符，其余字母替换为下划线，保留连字符与撇号结构。
 */
function maskWord(word: string, level: MaskLevel): string {
  const characters = Array.from(word)
  if (level === 1) return '_'.repeat(Math.max(1, characters.length))
  let seenFirst = false
  return characters
    .map((char) => {
      if (/[A-Za-z0-9]/.test(char)) {
        if (!seenFirst) {
          seenFirst = true
          return char
        }
        return '_'
      }
      return char
    })
    .join('')
}

export interface HintWord {
  word: string
  mask: string
  head: string
  tail: string
}

export function buildHintWords(sentence: string, level: MaskLevel): HintWord[] {
  return extractWords(sentence).map((word) => {
    const mask = maskWord(word, level)
    return { word, mask, head: mask.slice(0, 1), tail: mask.slice(1) }
  })
}
