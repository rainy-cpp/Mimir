/** 题库（Books）与阅读（Reading）IPC 封装。 */

import { call } from './client'
import type {
  BookDetail,
  BookDryRunReport,
  BookSummary,
  ExamGradeResult,
  ObsidianExportResult,
  ReadingAnnotation,
  ReadingPassageDetail,
  ReadingPassageSummary,
  SaveAnnotationInput,
} from '@/types/books'

export function validateBookPack(folderPath: string): Promise<BookDryRunReport> {
  return call<BookDryRunReport>('validate_book_pack', { folderPath })
}

export function importBookPack(folderPath: string): Promise<BookSummary> {
  return call<BookSummary>('import_book_pack', { folderPath })
}

export function listBooks(): Promise<BookSummary[]> {
  return call<BookSummary[]>('list_books')
}

export function getBookDetail(bookId: string): Promise<BookDetail> {
  return call<BookDetail>('get_book_detail', { bookId })
}

export function deleteBook(bookId: string): Promise<boolean> {
  return call<boolean>('delete_book', { bookId })
}

export function listReadingPassages(bookId?: string): Promise<ReadingPassageSummary[]> {
  return call<ReadingPassageSummary[]>('list_reading_passages_cmd', bookId ? { bookId } : {})
}

export function getReadingPassage(passageId: string): Promise<ReadingPassageDetail> {
  return call<ReadingPassageDetail>('get_reading_passage', { passageId })
}

export function saveReadingAnnotation(input: SaveAnnotationInput): Promise<ReadingAnnotation> {
  return call<ReadingAnnotation>('save_reading_annotation_cmd', { input })
}

export function deleteReadingAnnotation(annotationId: string): Promise<boolean> {
  return call<boolean>('delete_reading_annotation_cmd', { annotationId })
}

export function submitReadingAttempt(
  passageId: string,
  userAnswers: Record<string, string[]>,
  elapsedSec: number,
): Promise<ExamGradeResult> {
  return call<ExamGradeResult>('submit_reading_attempt_cmd', {
    passageId,
    answers: userAnswers,
    elapsedSec,
  })
}

export function getObsidianVaultDir(): Promise<string | null> {
  return call<string | null>('get_obsidian_vault_dir_cmd')
}

export function saveObsidianVaultDir(dir: string): Promise<string> {
  return call<string>('save_obsidian_vault_dir_cmd', { dir })
}

export function exportReadingObsidian(
  passageId: string,
  targetDir?: string,
): Promise<ObsidianExportResult> {
  const args: Record<string, unknown> = { passageId }
  if (targetDir) args.targetDirOverride = targetDir
  return call<ObsidianExportResult>('export_reading_obsidian', args)
}
