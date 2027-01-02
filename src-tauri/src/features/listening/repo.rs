//! Listening 2.0 repository: intensive queue and material metadata extensions.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntensiveQueueItem {
    pub id: String,
    pub material_id: String,
    pub sentence_id: String,
    pub seq_index: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub content: String,
    pub status: String,
    pub created_at: i64,
}

pub fn enqueue_intensive_sentence(
    conn: &Connection,
    id: &str,
    material_id: &str,
    sentence_id: &str,
    now_ms: i64,
) -> AppResult<String> {
    conn.execute(
        "INSERT INTO intensive_queue (id, material_id, sentence_id, status, created_at)
         VALUES (?1, ?2, ?3, 'pending', ?4)
         ON CONFLICT(material_id, sentence_id) DO UPDATE SET
            status = 'pending'",
        params![id, material_id, sentence_id, now_ms],
    )?;
    let actual_id: String = conn.query_row(
        "SELECT id FROM intensive_queue WHERE material_id = ?1 AND sentence_id = ?2",
        params![material_id, sentence_id],
        |r| r.get(0),
    )?;
    Ok(actual_id)
}

pub fn list_intensive_queue(
    conn: &Connection,
    material_id: &str,
) -> AppResult<Vec<IntensiveQueueItem>> {
    let mut stmt = conn.prepare_cached(
        "SELECT
            q.id, q.material_id, q.sentence_id,
            s.seq_index, s.start_ms, s.end_ms, s.content,
            q.status, q.created_at
         FROM intensive_queue q
         JOIN sentences s ON s.id = q.sentence_id
         WHERE q.material_id = ?1
         ORDER BY s.seq_index ASC",
    )?;
    let rows = stmt.query_map(params![material_id], |r| {
        Ok(IntensiveQueueItem {
            id: r.get(0)?,
            material_id: r.get(1)?,
            sentence_id: r.get(2)?,
            seq_index: r.get(3)?,
            start_ms: r.get(4)?,
            end_ms: r.get(5)?,
            content: r.get(6)?,
            status: r.get(7)?,
            created_at: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub type IntensiveItemLookup = (String, String, String, Option<String>);
pub type MaterialJsonFields = (String, Option<String>, Option<String>);

pub fn find_intensive_item(
    conn: &Connection,
    queue_id: &str,
) -> AppResult<Option<IntensiveItemLookup>> {
    let row = conn
        .query_row(
            "SELECT q.sentence_id, s.content, q.material_id, m.audio_path
               FROM intensive_queue q
               JOIN sentences s ON s.id = q.sentence_id
               JOIN materials m ON m.id = q.material_id
              WHERE q.id = ?1",
            params![queue_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    Ok(row)
}

pub fn set_intensive_status(conn: &Connection, queue_id: &str, status: &str) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE intensive_queue SET status = ?2 WHERE id = ?1",
        params![queue_id, status],
    )?;
    Ok(affected > 0)
}

pub fn get_material_json_fields(
    conn: &Connection,
    material_id: &str,
) -> AppResult<Option<MaterialJsonFields>> {
    let row = conn
        .query_row(
            "SELECT audio_source, transcript_json, questions_json
               FROM materials WHERE id = ?1",
            params![material_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(row)
}

/// Book/unit ownership of a material (used when promoting sentences to FSRS).
pub fn get_material_book_fields(
    conn: &Connection,
    material_id: &str,
) -> AppResult<(Option<String>, Option<String>)> {
    let row = conn
        .query_row(
            "SELECT book_id, unit_label FROM materials WHERE id = ?1",
            params![material_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.unwrap_or((None, None)))
}
