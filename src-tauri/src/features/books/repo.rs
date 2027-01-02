//! Books persistence repository (Phase 3.1 + Question Bank extensions).

use mimir_core::book_md_parser::ParsedQuestion;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookSummary {
    pub id: String,
    pub title: String,
    pub description: String,
    pub cover_path: Option<String>,
    pub source_type: String,
    pub listening_count: i64,
    pub reading_count: i64,
    pub writing_count: i64,
    pub speaking_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookListeningItem {
    pub id: String,
    pub unit_label: String,
    pub title: String,
    pub audio_path: String,
    pub audio_source: String,
    pub total_sentences: i64,
    pub practiced_sentences: i64,
    pub duration_ms: i64,
    pub question_count: usize,
    pub questions: Vec<ParsedQuestion>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookReadingItem {
    pub id: String,
    pub unit_label: String,
    pub title: String,
    pub word_count: i64,
    pub time_limit_sec: i64,
    pub question_count: i64,
    pub latest_score: Option<f64>,
    pub latest_correct: Option<i64>,
    pub latest_total: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookWritingTask {
    pub id: String,
    pub book_id: String,
    pub unit_label: String,
    pub task_type: String,
    pub title: String,
    pub prompt_md: String,
    pub image_path: Option<String>,
    pub sample_md: Option<String>,
    pub notes_md: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookSpeakingSet {
    pub id: String,
    pub book_id: String,
    pub unit_label: String,
    pub title: String,
    pub part1_questions: Vec<String>,
    pub part2_cue_card: Option<String>,
    pub part3_questions: Vec<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookDetail {
    pub book: BookSummary,
    pub listening: Vec<BookListeningItem>,
    pub reading: Vec<BookReadingItem>,
    pub writing_tasks: Vec<BookWritingTask>,
    pub speaking_sets: Vec<BookSpeakingSet>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookRecord {
    pub id: String,
    pub title: String,
    pub description: String,
    pub cover_path: Option<String>,
    pub source_type: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub fn upsert_book(conn: &Connection, book: &BookRecord) -> AppResult<()> {
    conn.execute(
        "INSERT INTO books (id, title, description, cover_path, source_type, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            description = excluded.description,
            cover_path = excluded.cover_path,
            source_type = excluded.source_type,
            updated_at = excluded.updated_at",
        params![
            book.id,
            book.title,
            book.description,
            book.cover_path,
            book.source_type,
            book.created_at,
            book.updated_at
        ],
    )?;
    Ok(())
}

pub fn find_book(conn: &Connection, book_id: &str) -> AppResult<Option<BookRecord>> {
    let row = conn
        .query_row(
            "SELECT id, title, description, cover_path, source_type, created_at, updated_at
               FROM books WHERE id = ?1",
            params![book_id],
            |r| {
                Ok(BookRecord {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    description: r.get(2)?,
                    cover_path: r.get(3)?,
                    source_type: r.get(4)?,
                    created_at: r.get(5)?,
                    updated_at: r.get(6)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

fn map_book_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<BookSummary> {
    Ok(BookSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        description: r.get(2)?,
        cover_path: r.get(3)?,
        source_type: r.get(4)?,
        listening_count: r.get(5)?,
        reading_count: r.get(6)?,
        writing_count: r.get(7)?,
        speaking_count: r.get(8)?,
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
    })
}

pub fn list_books(conn: &Connection) -> AppResult<Vec<BookSummary>> {
    let mut stmt = conn.prepare_cached(
        "SELECT
            b.id,
            b.title,
            b.description,
            b.cover_path,
            b.source_type,
            (SELECT COUNT(*) FROM materials m WHERE m.book_id = b.id),
            (SELECT COUNT(*) FROM reading_passages r WHERE r.book_id = b.id),
            (SELECT COUNT(*) FROM writing_materials w WHERE w.book_id = b.id)
              + (SELECT COUNT(*) FROM book_writing_tasks wt WHERE wt.book_id = b.id),
            (SELECT COUNT(*) FROM book_speaking_sets sp WHERE sp.book_id = b.id),
            b.created_at,
            b.updated_at
         FROM books b
         ORDER BY b.created_at ASC, b.id ASC",
    )?;
    let rows = stmt.query_map([], map_book_summary)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_book_detail(conn: &Connection, book_id: &str) -> AppResult<Option<BookDetail>> {
    let Some(book) = conn
        .query_row(
            "SELECT
                b.id,
                b.title,
                b.description,
                b.cover_path,
                b.source_type,
                (SELECT COUNT(*) FROM materials m WHERE m.book_id = b.id),
                (SELECT COUNT(*) FROM reading_passages r WHERE r.book_id = b.id),
                (SELECT COUNT(*) FROM writing_materials w WHERE w.book_id = b.id)
                  + (SELECT COUNT(*) FROM book_writing_tasks wt WHERE wt.book_id = b.id),
                (SELECT COUNT(*) FROM book_speaking_sets sp WHERE sp.book_id = b.id),
                b.created_at,
                b.updated_at
             FROM books b
             WHERE b.id = ?1",
            params![book_id],
            map_book_summary,
        )
        .optional()?
    else {
        return Ok(None);
    };

    let mut l_stmt = conn.prepare_cached(
        "SELECT
            m.id,
            COALESCE(m.unit_label, ''),
            m.title,
            COALESCE(m.audio_path, ''),
            COALESCE(m.audio_source, 'local_audio_srt'),
            (SELECT COUNT(*) FROM sentences s WHERE s.material_id = m.id),
            (SELECT COUNT(DISTINCT dl.sentence_id)
               FROM dictation_logs dl
               JOIN sentences s2 ON s2.id = dl.sentence_id
              WHERE s2.material_id = m.id),
            COALESCE((SELECT MAX(end_ms) FROM sentences s3 WHERE s3.material_id = m.id), 0),
            m.questions_json,
            m.created_at
         FROM materials m
         WHERE m.book_id = ?1
         ORDER BY m.unit_label ASC, m.created_at ASC, m.id ASC",
    )?;
    let listening = l_stmt
        .query_map(params![book_id], |r| {
            let q_raw: Option<String> = r.get(8)?;
            let questions: Vec<ParsedQuestion> = q_raw
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            let question_count = questions.len();
            Ok(BookListeningItem {
                id: r.get(0)?,
                unit_label: r.get(1)?,
                title: r.get(2)?,
                audio_path: r.get(3)?,
                audio_source: r.get(4)?,
                total_sentences: r.get(5)?,
                practiced_sentences: r.get(6)?,
                duration_ms: r.get(7)?,
                question_count,
                questions,
                created_at: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut r_stmt = conn.prepare_cached(
        "SELECT
            p.id,
            COALESCE(p.unit_label, ''),
            p.title,
            p.word_count,
            p.time_limit_sec,
            (SELECT COUNT(*) FROM reading_questions q WHERE q.passage_id = p.id),
            (SELECT ra.score FROM reading_attempts ra WHERE ra.passage_id = p.id ORDER BY ra.created_at DESC LIMIT 1),
            (SELECT ra.correct_count FROM reading_attempts ra WHERE ra.passage_id = p.id ORDER BY ra.created_at DESC LIMIT 1),
            (SELECT ra.total_count FROM reading_attempts ra WHERE ra.passage_id = p.id ORDER BY ra.created_at DESC LIMIT 1),
            p.created_at
         FROM reading_passages p
         WHERE p.book_id = ?1
         ORDER BY p.unit_label ASC, p.created_at ASC, p.id ASC",
    )?;
    let reading = r_stmt
        .query_map(params![book_id], |r| {
            Ok(BookReadingItem {
                id: r.get(0)?,
                unit_label: r.get(1)?,
                title: r.get(2)?,
                word_count: r.get(3)?,
                time_limit_sec: r.get(4)?,
                question_count: r.get(5)?,
                latest_score: r.get(6)?,
                latest_correct: r.get(7)?,
                latest_total: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut w_stmt = conn.prepare_cached(
        "SELECT id, book_id, unit_label, task_type, title, prompt_md, image_path, sample_md, notes_md, created_at
           FROM book_writing_tasks
          WHERE book_id = ?1
          ORDER BY unit_label ASC, created_at ASC, id ASC",
    )?;
    let writing_tasks = w_stmt
        .query_map(params![book_id], |r| {
            Ok(BookWritingTask {
                id: r.get(0)?,
                book_id: r.get(1)?,
                unit_label: r.get(2)?,
                task_type: r.get(3)?,
                title: r.get(4)?,
                prompt_md: r.get(5)?,
                image_path: r.get(6)?,
                sample_md: r.get(7)?,
                notes_md: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut s_stmt = conn.prepare_cached(
        "SELECT id, book_id, unit_label, title, part1_json, part2_cue_card, part3_json, created_at
           FROM book_speaking_sets
          WHERE book_id = ?1
          ORDER BY unit_label ASC, created_at ASC, id ASC",
    )?;
    let speaking_sets = s_stmt
        .query_map(params![book_id], |r| {
            let p1_raw: String = r.get(4)?;
            let p3_raw: String = r.get(6)?;
            let part1_questions: Vec<String> = serde_json::from_str(&p1_raw).unwrap_or_default();
            let part3_questions: Vec<String> = serde_json::from_str(&p3_raw).unwrap_or_default();
            Ok(BookSpeakingSet {
                id: r.get(0)?,
                book_id: r.get(1)?,
                unit_label: r.get(2)?,
                title: r.get(3)?,
                part1_questions,
                part2_cue_card: r.get(5)?,
                part3_questions,
                created_at: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Some(BookDetail {
        book,
        listening,
        reading,
        writing_tasks,
        speaking_sets,
    }))
}

pub fn list_book_material_ids(conn: &Connection, book_id: &str) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare_cached("SELECT id FROM materials WHERE book_id = ?1")?;
    let rows = stmt.query_map(params![book_id], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn delete_book_cascade(conn: &Connection, book_id: &str) -> AppResult<bool> {
    conn.execute(
        "DELETE FROM reading_passages WHERE book_id = ?1",
        params![book_id],
    )?;
    conn.execute(
        "DELETE FROM writing_materials WHERE book_id = ?1",
        params![book_id],
    )?;
    conn.execute(
        "DELETE FROM book_writing_tasks WHERE book_id = ?1",
        params![book_id],
    )?;
    conn.execute(
        "DELETE FROM book_speaking_sets WHERE book_id = ?1",
        params![book_id],
    )?;
    conn.execute("DELETE FROM materials WHERE book_id = ?1", params![book_id])?;
    let affected = conn.execute("DELETE FROM books WHERE id = ?1", params![book_id])?;
    Ok(affected > 0)
}

pub fn count_books(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM books", [], |r| r.get(0))?)
}
