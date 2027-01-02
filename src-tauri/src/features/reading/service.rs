//! Reading studio service: read-only passage queries, independent annotations,
//! objective grading, and Obsidian Vault atomic Markdown export (Phase 3.3).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use mimir_core::book_md_parser::QuestionType;
use mimir_core::exam_grader::{
    estimate_ielts_band, grade_exam, ExamGradeResult, GradeSubmissionItem,
};
use mimir_core::export_md::{
    render_obsidian_reading_note, sanitize_export_filename, ExportAnnotation, ExportVocabItem,
    ExportWrongQuestion, ObsidianReadingExportInput,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::repo_settings::{get_setting, set_setting};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::infra::combinators::atomic_write;

use super::repo::{
    delete_annotation, get_passage, insert_attempt, latest_attempt, list_annotations,
    list_passages, list_questions, upsert_annotation, ReadingAnnotation, ReadingAttempt,
    ReadingPassage, ReadingPassageSummary, ReadingQuestion,
};

pub const KEY_OBSIDIAN_VAULT_DIR: &str = "obsidian_vault_dir";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPassageDetail {
    pub passage: ReadingPassage,
    pub questions: Vec<ReadingQuestion>,
    pub annotations: Vec<ReadingAnnotation>,
    pub latest_attempt: Option<ReadingAttempt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAnnotationInput {
    pub id: Option<String>,
    pub passage_id: String,
    pub paragraph_key: String,
    pub start_offset: i64,
    pub end_offset: i64,
    pub highlight_color: Option<String>,
    pub note_md: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianExportResult {
    pub file_path: String,
    pub markdown: String,
}

pub fn list_reading_passages(
    db: &Database,
    book_id: Option<&str>,
) -> AppResult<Vec<ReadingPassageSummary>> {
    db.with_read(|conn| list_passages(conn, book_id))
}

pub fn get_reading_passage_detail(
    db: &Database,
    passage_id: &str,
) -> AppResult<ReadingPassageDetail> {
    db.with_read(|conn| {
        let Some(passage) = get_passage(conn, passage_id)? else {
            return Err(AppError::not_found(format!(
                "阅读文章 `{passage_id}` 不存在"
            )));
        };
        let questions = list_questions(conn, passage_id)?;
        let annotations = list_annotations(conn, passage_id)?;
        let attempt = latest_attempt(conn, passage_id)?;
        Ok(ReadingPassageDetail {
            passage,
            questions,
            annotations,
            latest_attempt: attempt,
        })
    })
}

pub fn save_reading_annotation(
    db: &Database,
    input: SaveAnnotationInput,
    now_ms: i64,
) -> AppResult<ReadingAnnotation> {
    if input.start_offset < 0 || input.end_offset <= input.start_offset {
        return Err(AppError::validation(
            "批注字符偏移范围无效（endOffset 必须大于 startOffset）",
        ));
    }
    let paragraph_key = input.paragraph_key.trim();
    if paragraph_key.is_empty() {
        return Err(AppError::validation("批注段落标识 paragraphKey 不能为空"));
    }
    let id = input
        .id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("ann_{}", Uuid::new_v4().simple()));

    let ann = ReadingAnnotation {
        id,
        passage_id: input.passage_id.trim().to_string(),
        paragraph_key: paragraph_key.to_string(),
        start_offset: input.start_offset,
        end_offset: input.end_offset,
        highlight_color: input
            .highlight_color
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "yellow".to_string()),
        note_md: input.note_md.unwrap_or_default(),
        updated_at: now_ms,
    };

    db.with_write(|conn| {
        if get_passage(conn, &ann.passage_id)?.is_none() {
            return Err(AppError::not_found(format!(
                "阅读文章 `{}` 不存在",
                ann.passage_id
            )));
        }
        upsert_annotation(conn, &ann)?;
        Ok(ann)
    })
}

pub fn delete_reading_annotation(db: &Database, annotation_id: &str) -> AppResult<bool> {
    db.with_write(|conn| delete_annotation(conn, annotation_id))
}

/// Grade a reading submission using `mimir_core::exam_grader`, persist
/// `reading_attempts`, and log per-question telemetry for analytics.
pub fn submit_reading_attempt(
    db: &Database,
    passage_id: &str,
    user_answers: &HashMap<String, Vec<String>>,
    elapsed_sec: i64,
    now_ms: i64,
) -> AppResult<ExamGradeResult> {
    let questions = db.with_read(|conn| {
        if get_passage(conn, passage_id)?.is_none() {
            return Err(AppError::not_found(format!(
                "阅读文章 `{passage_id}` 不存在"
            )));
        }
        list_questions(conn, passage_id)
    })?;

    let submissions = build_grade_submissions(&questions, user_answers);

    let result = grade_exam(&submissions);
    let attempt = ReadingAttempt {
        id: format!("ra_{}", Uuid::new_v4().simple()),
        passage_id: passage_id.to_string(),
        answers_json: serde_json::to_string(user_answers)?,
        score: result.score_percent,
        correct_count: result.correct_count as i64,
        total_count: result.total_count as i64,
        elapsed_sec: elapsed_sec.max(0),
        created_at: now_ms,
    };

    let per_q_ms = if result.total_count == 0 {
        0
    } else {
        (elapsed_sec.max(0) * 1000) / result.total_count as i64
    };

    db.transaction(|tx| {
        insert_attempt(tx, &attempt)?;
        let mut tel_stmt = tx.prepare_cached(
            "INSERT INTO telemetry_events
                (id, event_type, module, topic_or_key, payload_json, duration_ms, is_correct, created_at)
             VALUES (?1, 'question_answer', 'reading', ?2, ?3, ?4, ?5, ?6)",
        )?;
        for item in &result.items {
            tel_stmt.execute(params![
                format!("tel_{}", Uuid::new_v4().simple()),
                item.question_type.as_str(),
                serde_json::json!({ "passageId": passage_id, "questionKey": item.question_key }).to_string(),
                per_q_ms,
                if item.is_correct { 1 } else { 0 },
                now_ms
            ])?;
        }
        Ok(())
    })?;

    Ok(result)
}

pub fn get_obsidian_vault_dir(db: &Database) -> AppResult<Option<String>> {
    db.with_read(|conn| get_setting(conn, KEY_OBSIDIAN_VAULT_DIR))
}

pub fn save_obsidian_vault_dir(db: &Database, dir: &str) -> AppResult<String> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return Err(AppError::cfg(
            "CFG_OBSIDIAN_DIR_MISSING",
            "Obsidian Vault 导出目录不能为空",
            "请选择一个已存在的本地目录作为 Obsidian Vault",
        ));
    }
    let path = Path::new(trimmed);
    if !path.is_dir() {
        return Err(AppError::cfg(
            "CFG_OBSIDIAN_DIR_MISSING",
            format!("Obsidian 导出目录不存在：`{trimmed}`"),
            "请确认目录已创建或重新选择 Obsidian Vault 路径",
        ));
    }
    db.with_write(|conn| set_setting(conn, KEY_OBSIDIAN_VAULT_DIR, trimmed))?;
    Ok(trimmed.to_string())
}

/// Resolve a non-clobbering `.md` path (`Title-YYYY-MM-DD.md`, appending `-2`, `-3`, ... on conflict).
pub fn resolve_non_clobber_export_path(dir: &Path, title: &str, date_iso: &str) -> PathBuf {
    let stem = sanitize_export_filename(title);
    let base = format!("{stem}-{date_iso}");
    let first = dir.join(format!("{base}.md"));
    if !first.exists() {
        return first;
    }
    for seq in 2..=999 {
        let candidate = dir.join(format!("{base}-{seq}.md"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base}-{}.md", Uuid::new_v4().simple()))
}

/// Render and atomically write an Obsidian-compatible reading note to the
/// configured Obsidian Vault directory (never mutating the original passage).
pub fn export_reading_to_obsidian(
    db: &Database,
    passage_id: &str,
    target_dir_override: Option<&str>,
    now_ms: i64,
) -> AppResult<ObsidianExportResult> {
    let vault_dir_str = match target_dir_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    {
        Some(dir) => dir,
        None => db
            .with_read(|conn| get_setting(conn, KEY_OBSIDIAN_VAULT_DIR))?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                AppError::cfg(
                    "CFG_OBSIDIAN_DIR_MISSING",
                    "尚未配置 Obsidian 默认导出目录",
                    "请先在「设置」中指定 Obsidian Vault 目录后再一键导出",
                )
            })?,
    };
    let vault_dir = PathBuf::from(&vault_dir_str);
    if !vault_dir.is_dir() {
        return Err(AppError::cfg(
            "CFG_OBSIDIAN_DIR_MISSING",
            format!("Obsidian 导出目录不存在：`{vault_dir_str}`"),
            "请检查目录路径是否被移动或重新配置 Obsidian Vault",
        ));
    }

    let detail = get_reading_passage_detail(db, passage_id)?;
    let (book_title, scratchpad_md, vocab_items) = db.with_read(|conn| {
        let book_title: Option<String> = match &detail.passage.book_id {
            Some(bid) => conn
                .query_row("SELECT title FROM books WHERE id = ?1", params![bid], |r| {
                    r.get(0)
                })
                .ok(),
            None => None,
        };
        let scratchpad_md: Option<String> = conn
            .query_row(
                "SELECT content_md FROM scratchpad_notes
                  WHERE scope_type = 'reading' AND scope_ref_id = ?1 AND deleted_at IS NULL
                  ORDER BY updated_at DESC LIMIT 1",
                params![passage_id],
                |r| r.get(0),
            )
            .ok();
        let mut v_stmt = conn.prepare_cached(
            "SELECT word, phonetic, meaning_snapshot, context_sentence
               FROM vocab_words
              WHERE source_module = 'reading' AND source_ref_id = ?1 AND deleted_at IS NULL
              ORDER BY created_at ASC",
        )?;
        let rows = v_stmt.query_map(params![passage_id], |r| {
            Ok(ExportVocabItem {
                word: r.get(0)?,
                phonetic: r.get(1)?,
                meaning: r.get(2)?,
                context_sentence: r.get(3)?,
            })
        })?;
        let vocab = rows.collect::<Result<Vec<_>, _>>()?;
        Ok((book_title, scratchpad_md, vocab))
    })?;

    let mut wrong_questions = Vec::new();
    let mut score_percent = None;
    let mut estimated_band = None;
    if let Some(attempt) = &detail.latest_attempt {
        score_percent = Some(attempt.score);
        estimated_band = Some(estimate_ielts_band(
            attempt.correct_count.max(0) as usize,
            attempt.total_count.max(0) as usize,
        ));
        let user_map: HashMap<String, Vec<String>> =
            serde_json::from_str(&attempt.answers_json).unwrap_or_default();
        let submissions = build_grade_submissions(&detail.questions, &user_map);
        let graded = grade_exam(&submissions);
        for (q, item) in detail.questions.iter().zip(graded.items.iter()) {
            if !item.is_correct {
                wrong_questions.push(ExportWrongQuestion {
                    question_label: format!("Q{}", q.seq_index + 1),
                    question_type: q.question_type.clone(),
                    prompt_md: q.prompt_md.clone(),
                    user_answer: item.user_display.clone(),
                    expected_answer: item.expected_display.clone(),
                    explanation_md: q.explanation_md.clone(),
                });
            }
        }
    }

    let date_iso = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now)
        .format("%Y-%m-%d")
        .to_string();

    let export_input = ObsidianReadingExportInput {
        title: detail.passage.title.clone(),
        book_title,
        unit_label: detail.passage.unit_label.clone(),
        date_iso: date_iso.clone(),
        score_percent,
        estimated_band,
        content_md: detail.passage.content_md.clone(),
        annotations: detail
            .annotations
            .into_iter()
            .map(|a| ExportAnnotation {
                paragraph_key: a.paragraph_key,
                start_offset: a.start_offset.max(0) as usize,
                end_offset: a.end_offset.max(0) as usize,
                highlight_color: a.highlight_color,
                note_md: a.note_md,
            })
            .collect(),
        wrong_questions,
        scratchpad_md,
        vocab_items,
    };

    let markdown = render_obsidian_reading_note(&export_input);
    let target_path = resolve_non_clobber_export_path(&vault_dir, &detail.passage.title, &date_iso);
    atomic_write(&target_path, markdown.as_bytes())?;

    Ok(ObsidianExportResult {
        file_path: target_path.to_string_lossy().into_owned(),
        markdown,
    })
}

fn build_grade_submissions(
    questions: &[ReadingQuestion],
    user_answers: &HashMap<String, Vec<String>>,
) -> Vec<GradeSubmissionItem> {
    questions
        .iter()
        .map(|q| {
            let qtype = QuestionType::parse(&q.question_type).unwrap_or(QuestionType::ShortAnswer);
            let ans = user_answers
                .get(&q.id)
                .or_else(|| user_answers.get(&format!("q{}", q.seq_index + 1)))
                .cloned()
                .unwrap_or_default();
            GradeSubmissionItem {
                question_key: q.id.clone(),
                question_type: qtype,
                expected_answers: q.answers.clone(),
                user_answers: ans,
            }
        })
        .collect()
}
