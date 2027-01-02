//! Reading passages, questions, attempts, and independent annotations repository (Phase 3.3).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPassageSummary {
    pub id: String,
    pub book_id: Option<String>,
    pub unit_label: Option<String>,
    pub title: String,
    pub word_count: i64,
    pub time_limit_sec: i64,
    pub question_count: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPassage {
    pub id: String,
    pub book_id: Option<String>,
    pub unit_label: Option<String>,
    pub title: String,
    pub content_md: String,
    pub word_count: i64,
    pub time_limit_sec: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingQuestion {
    pub id: String,
    pub passage_id: String,
    pub seq_index: i64,
    pub question_number: Option<i64>,
    pub question_type: String,
    pub instruction_md: Option<String>,
    pub prompt_md: String,
    pub options: Vec<String>,
    pub answers: Vec<String>,
    pub evidence_paragraph: Option<String>,
    pub explanation_md: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingAnnotation {
    pub id: String,
    pub passage_id: String,
    pub paragraph_key: String,
    pub start_offset: i64,
    pub end_offset: i64,
    pub highlight_color: String,
    pub note_md: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingAttempt {
    pub id: String,
    pub passage_id: String,
    pub answers_json: String,
    pub score: f64,
    pub correct_count: i64,
    pub total_count: i64,
    pub elapsed_sec: i64,
    pub created_at: i64,
}

pub fn list_passages(
    conn: &Connection,
    book_id: Option<&str>,
) -> AppResult<Vec<ReadingPassageSummary>> {
    let mut out = Vec::new();
    let mapper = |r: &rusqlite::Row<'_>| -> rusqlite::Result<ReadingPassageSummary> {
        Ok(ReadingPassageSummary {
            id: r.get(0)?,
            book_id: r.get(1)?,
            unit_label: r.get(2)?,
            title: r.get(3)?,
            word_count: r.get(4)?,
            time_limit_sec: r.get(5)?,
            question_count: r.get(6)?,
            created_at: r.get(7)?,
        })
    };

    if let Some(bid) = book_id.map(str::trim).filter(|s| !s.is_empty()) {
        let mut stmt = conn.prepare_cached(
            "SELECT p.id, p.book_id, p.unit_label, p.title, p.word_count, p.time_limit_sec,
                    (SELECT COUNT(*) FROM reading_questions q WHERE q.passage_id = p.id),
                    p.created_at
               FROM reading_passages p
              WHERE p.book_id = ?1
              ORDER BY p.created_at ASC, p.id ASC",
        )?;
        let rows = stmt.query_map(params![bid], mapper)?;
        for row in rows {
            out.push(row?);
        }
    } else {
        let mut stmt = conn.prepare_cached(
            "SELECT p.id, p.book_id, p.unit_label, p.title, p.word_count, p.time_limit_sec,
                    (SELECT COUNT(*) FROM reading_questions q WHERE q.passage_id = p.id),
                    p.created_at
               FROM reading_passages p
              ORDER BY p.created_at ASC, p.id ASC",
        )?;
        let rows = stmt.query_map([], mapper)?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

pub fn get_passage(conn: &Connection, passage_id: &str) -> AppResult<Option<ReadingPassage>> {
    let row = conn
        .query_row(
            "SELECT id, book_id, unit_label, title, content_md, word_count, time_limit_sec, created_at
               FROM reading_passages WHERE id = ?1",
            params![passage_id],
            |r| {
                Ok(ReadingPassage {
                    id: r.get(0)?,
                    book_id: r.get(1)?,
                    unit_label: r.get(2)?,
                    title: r.get(3)?,
                    content_md: r.get(4)?,
                    word_count: r.get(5)?,
                    time_limit_sec: r.get(6)?,
                    created_at: r.get(7)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub fn list_questions(conn: &Connection, passage_id: &str) -> AppResult<Vec<ReadingQuestion>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, passage_id, seq_index, question_type, prompt_md, options_json,
                answer_json, explanation_md, question_number, instruction_md, evidence_paragraph
           FROM reading_questions
          WHERE passage_id = ?1
          ORDER BY seq_index ASC",
    )?;
    let rows = stmt.query_map(params![passage_id], |r| {
        let options_raw: Option<String> = r.get(5)?;
        let answers_raw: String = r.get(6)?;
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            options_raw,
            answers_raw,
            r.get::<_, Option<String>>(7)?,
            r.get::<_, Option<i64>>(8)?,
            r.get::<_, Option<String>>(9)?,
            r.get::<_, Option<String>>(10)?,
        ))
    })?;
    let mut questions = Vec::new();
    for row in rows {
        let (
            id,
            passage_id,
            seq_index,
            question_type,
            prompt_md,
            options_raw,
            answers_raw,
            explanation_md,
            question_number,
            instruction_md,
            evidence_paragraph,
        ) = row?;
        let options: Vec<String> = match options_raw {
            Some(raw) if !raw.trim().is_empty() => serde_json::from_str(&raw).map_err(|err| {
                AppError::bug(
                    "BUG_READING_OPTIONS_JSON",
                    format!("阅读题目 `{id}` 的选项 JSON 损坏：{err}"),
                    "请重新导入该书本包或修复 reading_questions.options_json",
                )
            })?,
            _ => Vec::new(),
        };
        let answers: Vec<String> = serde_json::from_str(&answers_raw).map_err(|err| {
            AppError::bug(
                "BUG_READING_ANSWERS_JSON",
                format!("阅读题目 `{id}` 的答案 JSON 损坏：{err}"),
                "请重新导入该书本包或修复 reading_questions.answer_json",
            )
        })?;
        questions.push(ReadingQuestion {
            id,
            passage_id,
            seq_index,
            question_type,
            prompt_md,
            options,
            answers,
            explanation_md,
            question_number,
            instruction_md,
            evidence_paragraph,
        });
    }
    Ok(questions)
}

pub fn upsert_annotation(conn: &Connection, ann: &ReadingAnnotation) -> AppResult<()> {
    conn.execute(
        "INSERT INTO reading_annotations
            (id, passage_id, paragraph_key, start_offset, end_offset, highlight_color, note_md, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)
         ON CONFLICT(id) DO UPDATE SET
            paragraph_key = excluded.paragraph_key,
            start_offset = excluded.start_offset,
            end_offset = excluded.end_offset,
            highlight_color = excluded.highlight_color,
            note_md = excluded.note_md,
            updated_at = excluded.updated_at,
            deleted_at = NULL",
        params![
            ann.id,
            ann.passage_id,
            ann.paragraph_key,
            ann.start_offset,
            ann.end_offset,
            ann.highlight_color,
            ann.note_md,
            ann.updated_at
        ],
    )?;
    Ok(())
}

pub fn list_annotations(conn: &Connection, passage_id: &str) -> AppResult<Vec<ReadingAnnotation>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, passage_id, paragraph_key, start_offset, end_offset, highlight_color, note_md, updated_at
           FROM reading_annotations
          WHERE passage_id = ?1 AND deleted_at IS NULL
          ORDER BY paragraph_key ASC, start_offset ASC, updated_at ASC",
    )?;
    let rows = stmt.query_map(params![passage_id], |r| {
        Ok(ReadingAnnotation {
            id: r.get(0)?,
            passage_id: r.get(1)?,
            paragraph_key: r.get(2)?,
            start_offset: r.get(3)?,
            end_offset: r.get(4)?,
            highlight_color: r.get(5)?,
            note_md: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn delete_annotation(conn: &Connection, annotation_id: &str) -> AppResult<bool> {
    delete_annotation_at(conn, annotation_id, crate::clock::now_ms())
}

pub fn delete_annotation_at(
    conn: &Connection,
    annotation_id: &str,
    now_ms: i64,
) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE reading_annotations
            SET deleted_at = ?2,
                updated_at = MAX(updated_at, ?2)
          WHERE id = ?1 AND deleted_at IS NULL",
        params![annotation_id, now_ms],
    )?;
    Ok(affected > 0)
}

pub fn insert_attempt(conn: &Connection, attempt: &ReadingAttempt) -> AppResult<()> {
    conn.execute(
        "INSERT INTO reading_attempts
            (id, passage_id, answers_json, score, correct_count, total_count, elapsed_sec, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            attempt.id,
            attempt.passage_id,
            attempt.answers_json,
            attempt.score,
            attempt.correct_count,
            attempt.total_count,
            attempt.elapsed_sec,
            attempt.created_at
        ],
    )?;
    Ok(())
}

pub fn latest_attempt(conn: &Connection, passage_id: &str) -> AppResult<Option<ReadingAttempt>> {
    let row = conn
        .query_row(
            "SELECT id, passage_id, answers_json, score, correct_count, total_count, elapsed_sec, created_at
               FROM reading_attempts
              WHERE passage_id = ?1
              ORDER BY created_at DESC LIMIT 1",
            params![passage_id],
            |r| {
                Ok(ReadingAttempt {
                    id: r.get(0)?,
                    passage_id: r.get(1)?,
                    answers_json: r.get(2)?,
                    score: r.get(3)?,
                    correct_count: r.get(4)?,
                    total_count: r.get(5)?,
                    elapsed_sec: r.get(6)?,
                    created_at: r.get(7)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}
