/** 离线写作词汇重复度与句式多样性分析（纯本地零延迟计算）。 */

export interface RepeatedWordHint {
  word: string
  count: number
  suggestions: string[]
}

export interface EssayDiagnostics {
  wordCount: number
  uniqueWords: number
  lexicalDiversityPct: number
  sentenceCount: number
  avgSentenceLen: number
  shortSentences: number
  mediumSentences: number
  longSentences: number
  repeatedWords: RepeatedWordHint[]
}

const STOP_WORDS = new Set([
  'the',
  'and',
  'that',
  'this',
  'with',
  'from',
  'they',
  'them',
  'their',
  'there',
  'have',
  'has',
  'had',
  'were',
  'been',
  'will',
  'would',
  'could',
  'should',
  'about',
  'which',
  'when',
  'where',
  'what',
  'while',
  'into',
  'than',
  'then',
  'also',
  'more',
  'most',
  'some',
  'such',
  'only',
  'over',
  'other',
  'each',
  'many',
  'much',
  'very',
  'just',
  'like',
  'even',
  'because',
  'through',
  'between',
  'after',
  'before',
  'being',
  'these',
  'those',
  'does',
  'doing',
  'done',
  'your',
  'ours',
  'ourselves',
  'herself',
  'himself',
  'itself',
  'themselves',
  'however',
  'therefore',
  'although',
  'though',
])

const ACADEMIC_UPGRADES: Record<string, string[]> = {
  important: ['crucial', 'vital', 'pivotal'],
  people: ['individuals', 'residents', 'citizens'],
  good: ['beneficial', 'favorable', 'advantageous'],
  bad: ['detrimental', 'adverse', 'harmful'],
  big: ['substantial', 'considerable', 'significant'],
  small: ['minimal', 'marginal', 'modest'],
  problem: ['issue', 'challenge', 'dilemma'],
  problems: ['issues', 'challenges', 'obstacles'],
  think: ['contend', 'maintain', 'argue'],
  make: ['generate', 'foster', 'facilitate'],
  get: ['obtain', 'acquire', 'attain'],
  use: ['utilize', 'employ', 'adopt'],
  help: ['assist', 'facilitate', 'bolster'],
  need: ['require', 'necessitate'],
  change: ['transform', 'alter', 'shift'],
  increase: ['escalate', 'surge', 'expand'],
  reduce: ['mitigate', 'curb', 'alleviate'],
  children: ['juveniles', 'youngsters', 'minors'],
  government: ['authorities', 'policymakers', 'legislators'],
  society: ['community', 'the public'],
  money: ['funding', 'capital', 'financial resources'],
  work: ['employment', 'occupation', 'profession'],
  study: ['pursue', 'examine', 'investigate'],
}

export function analyzeEssayMetrics(rawText: string): EssayDiagnostics {
  const trimmed = rawText.trim()
  if (!trimmed) {
    return {
      wordCount: 0,
      uniqueWords: 0,
      lexicalDiversityPct: 0,
      sentenceCount: 0,
      avgSentenceLen: 0,
      shortSentences: 0,
      mediumSentences: 0,
      longSentences: 0,
      repeatedWords: [],
    }
  }

  const tokens = trimmed.toLowerCase().match(/[a-z]+(?:'[a-z]+)?/g) ?? []
  const wordCount = tokens.length
  const freq = new Map<string, number>()
  for (const tok of tokens) {
    freq.set(tok, (freq.get(tok) ?? 0) + 1)
  }
  const uniqueWords = freq.size
  const lexicalDiversityPct = wordCount > 0 ? Math.round((uniqueWords / wordCount) * 100) : 0

  const sentences = trimmed
    .split(/[.!?]+/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)

  let shortSentences = 0
  let mediumSentences = 0
  let longSentences = 0
  let totalSentenceWords = 0

  for (const s of sentences) {
    const wc = (s.match(/[a-zA-Z]+(?:'[a-zA-Z]+)?/g) ?? []).length
    if (wc === 0) continue
    totalSentenceWords += wc
    if (wc < 10) shortSentences += 1
    else if (wc <= 22) mediumSentences += 1
    else longSentences += 1
  }

  const sentenceCount = shortSentences + mediumSentences + longSentences
  const avgSentenceLen = sentenceCount > 0 ? Math.round(totalSentenceWords / sentenceCount) : 0

  const repeatedWords: RepeatedWordHint[] = []
  for (const [word, count] of freq.entries()) {
    if (count >= 3 && word.length >= 4 && !STOP_WORDS.has(word)) {
      repeatedWords.push({
        word,
        count,
        suggestions: ACADEMIC_UPGRADES[word] ?? [],
      })
    }
  }
  repeatedWords.sort((a, b) => {
    const aHas = a.suggestions.length > 0 ? 1 : 0
    const bHas = b.suggestions.length > 0 ? 1 : 0
    if (bHas !== aHas) return bHas - aHas
    return b.count - a.count
  })

  return {
    wordCount,
    uniqueWords,
    lexicalDiversityPct,
    sentenceCount,
    avgSentenceLen,
    shortSentences,
    mediumSentences,
    longSentences,
    repeatedWords: repeatedWords.slice(0, 6),
  }
}
