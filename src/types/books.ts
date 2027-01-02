/** 题库（Books）与雅思阅读（Reading）前后端数据结构。 */

export interface MdParseError {
  file: string
  field: string
  message: string
}

export interface BookDryRunReport {
  ok: boolean
  bookTitle: string | null
  listeningCount: number
  readingCount: number
  writingCount: number
  speakingCount: number
  errors: MdParseError[]
}

export interface BookSummary {
  id: string
  title: string
  description: string
  coverPath: string | null
  sourceType: string
  listeningCount: number
  readingCount: number
  writingCount: number
  speakingCount: number
  createdAt: number
  updatedAt: number
}

export interface ParsedListeningQuestion {
  seqIndex: number
  questionNumber: number | null
  questionType: string
  instructionMd: string | null
  promptMd: string
  options: string[]
  answers: string[]
  evidenceParagraph: string | null
  explanationMd: string | null
  imageRelPath: string | null
}

export interface BookListeningItem {
  id: string
  unitLabel: string
  title: string
  audioPath: string
  audioSource: string
  totalSentences: number
  practicedSentences: number
  durationMs: number
  questionCount: number
  questions: ParsedListeningQuestion[]
  createdAt: number
}

export interface BookReadingItem {
  id: string
  unitLabel: string
  title: string
  wordCount: number
  timeLimitSec: number
  questionCount: number
  latestScore: number | null
  latestCorrect: number | null
  latestTotal: number | null
  createdAt: number
}

export interface BookWritingTask {
  id: string
  bookId: string
  unitLabel: string
  taskType: string
  title: string
  promptMd: string
  imagePath: string | null
  sampleMd: string | null
  notesMd: string | null
  createdAt: number
}

export interface BookSpeakingSet {
  id: string
  bookId: string
  unitLabel: string
  title: string
  part1Questions: string[]
  part2CueCard: string | null
  part3Questions: string[]
  createdAt: number
}

export interface BookDetail {
  book: BookSummary
  listening: BookListeningItem[]
  reading: BookReadingItem[]
  writingTasks: BookWritingTask[]
  speakingSets: BookSpeakingSet[]
}

export interface ReadingPassageSummary {
  id: string
  bookId: string | null
  unitLabel: string | null
  title: string
  wordCount: number
  timeLimitSec: number
  questionCount: number
  createdAt: number
}

export interface ReadingPassage {
  id: string
  bookId: string | null
  unitLabel: string | null
  title: string
  contentMd: string
  wordCount: number
  timeLimitSec: number
  createdAt: number
}

export interface ReadingQuestion {
  id: string
  passageId: string
  seqIndex: number
  questionNumber: number | null
  questionType: string
  instructionMd: string | null
  promptMd: string
  options: string[]
  answers: string[]
  evidenceParagraph: string | null
  explanationMd: string | null
}

export interface ReadingAnnotation {
  id: string
  passageId: string
  paragraphKey: string
  startOffset: number
  endOffset: number
  highlightColor: string
  noteMd: string
  updatedAt: number
}

export interface ReadingAttempt {
  id: string
  passageId: string
  answersJson: string
  score: number
  correctCount: number
  totalCount: number
  elapsedSec: number
  createdAt: number
}

export interface ReadingPassageDetail {
  passage: ReadingPassage
  questions: ReadingQuestion[]
  annotations: ReadingAnnotation[]
  latestAttempt: ReadingAttempt | null
}

export interface SaveAnnotationInput {
  id?: string
  passageId: string
  paragraphKey: string
  startOffset: number
  endOffset: number
  highlightColor?: string
  noteMd?: string
}

export interface QuestionGradeItem {
  questionKey: string
  questionType: string
  isCorrect: boolean
  expectedDisplay: string
  userDisplay: string
}

export interface ExamGradeResult {
  totalCount: number
  correctCount: number
  scorePercent: number
  estimatedBand: number
  items: QuestionGradeItem[]
}

export interface ObsidianExportResult {
  filePath: string
  markdown: string
}
