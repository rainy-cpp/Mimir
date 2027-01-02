//! Materials and sentence segments repository.

use rusqlite::{params, Connection, OptionalExtension};

use crate::core::subtitle_parser::RawSegment;
use crate::error::{AppError, AppResult};
use crate::models::{MaterialSummary, SentenceSegment};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialRecord {
    pub id: String,
    pub title: String,
    pub module_type: String,
    pub audio_path: String,
    pub total_sentences: i64,
    pub created_at: i64,
}

/// Deterministic sentence ID: makes imports and synced cards align across devices.
pub fn sentence_id(material_id: &str, seq_index: usize) -> String {
    format!("sent_{material_id}_{seq_index:04}")
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<MaterialRecord> {
    Ok(MaterialRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        module_type: row.get(2)?,
        audio_path: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        total_sentences: row.get(4)?,
        created_at: row.get(5)?,
    })
}

pub fn find_material(conn: &Connection, material_id: &str) -> AppResult<Option<MaterialRecord>> {
    let record = conn
        .query_row(
            "SELECT id, title, module_type, audio_path, total_sentences, created_at
             FROM materials WHERE id = ?1",
            params![material_id],
            row_to_record,
        )
        .optional()?;
    Ok(record)
}

pub fn list_materials(conn: &Connection) -> AppResult<Vec<MaterialSummary>> {
    let mut stmt = conn.prepare(
        "SELECT
            m.id,
            m.title,
            m.module_type,
            COALESCE(m.audio_path, ''),
            (SELECT COUNT(*) FROM sentences s WHERE s.material_id = m.id),
            COALESCE((SELECT MAX(end_ms) FROM sentences s WHERE s.material_id = m.id), 0),
            m.created_at,
            (SELECT COUNT(DISTINCT dl.sentence_id)
               FROM dictation_logs dl
               JOIN sentences s2 ON s2.id = dl.sentence_id
              WHERE s2.material_id = m.id)
         FROM materials m
         WHERE COALESCE(m.audio_path, '') <> ''
         ORDER BY m.created_at ASC, m.id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(MaterialSummary {
            id: row.get(0)?,
            title: row.get(1)?,
            module_type: row.get(2)?,
            audio_path: row.get(3)?,
            total_sentences: row.get(4)?,
            duration_ms: row.get(5)?,
            created_at: row.get(6)?,
            practiced_sentences: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_sentences(conn: &Connection, material_id: &str) -> AppResult<Vec<SentenceSegment>> {
    let mut stmt = conn.prepare(
        "SELECT id, material_id, seq_index, start_ms, end_ms, content
         FROM sentences WHERE material_id = ?1 ORDER BY seq_index ASC",
    )?;
    let rows = stmt.query_map(params![material_id], |row| {
        Ok(SentenceSegment {
            id: row.get(0)?,
            material_id: row.get(1)?,
            seq_index: row.get(2)?,
            start_ms: row.get(3)?,
            end_ms: row.get(4)?,
            content: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn sentence_exists(conn: &Connection, sentence_id: &str) -> AppResult<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sentences WHERE id = ?1",
            params![sentence_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Insert a material and all of its parsed sentence segments.
/// Callers should wrap this in `Database::transaction`.
pub fn insert_material(
    conn: &Connection,
    record: &MaterialRecord,
    segments: &[RawSegment],
) -> AppResult<()> {
    if segments.is_empty() {
        return Err(AppError::material("SRT 中没有可导入的句子"));
    }
    conn.execute(
        "INSERT INTO materials (id, module_type, title, audio_path, total_sentences, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            record.id,
            record.module_type,
            record.title,
            record.audio_path,
            segments.len() as i64,
            record.created_at
        ],
    )?;
    let mut stmt = conn.prepare(
        "INSERT INTO sentences (id, material_id, seq_index, start_ms, end_ms, content)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (index, segment) in segments.iter().enumerate() {
        stmt.execute(params![
            sentence_id(&record.id, index),
            record.id,
            index as i64,
            segment.start_ms,
            segment.end_ms,
            segment.content
        ])?;
    }
    Ok(())
}

/// Delete a material. Sentences, dictation logs and review-card contexts are
/// handled by the database (`ON DELETE CASCADE` / `SET NULL`).
pub fn delete_material(conn: &Connection, material_id: &str) -> AppResult<bool> {
    let affected = conn.execute("DELETE FROM materials WHERE id = ?1", params![material_id])?;
    Ok(affected > 0)
}

pub fn count_materials(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM materials", [], |row| row.get(0))?)
}

pub fn count_sentences(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM sentences", [], |row| row.get(0))?)
}

/// Materials with local audio. Remote-only materials inserted by WebDAV sync
/// have an empty `audio_path` and stay hidden until the same audio/SRT is
/// imported locally (which repairs the path deterministically).
pub fn count_visible_materials(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM materials WHERE COALESCE(audio_path, '') <> ''",
        [],
        |row| row.get(0),
    )?)
}

pub fn count_visible_sentences(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM sentences s
           JOIN materials m ON m.id = s.material_id
          WHERE COALESCE(m.audio_path, '') <> ''",
        [],
        |row| row.get(0),
    )?)
}

/// Repair a locally hidden/missing-audio material (typically a material
/// received through WebDAV sync) once the same audio + SRT is imported.
/// Upserts sentences by deterministic ID without cascading deletes.
pub fn repair_material_media(
    conn: &Connection,
    material_id: &str,
    title: &str,
    audio_path: &str,
    segments: &[RawSegment],
) -> AppResult<()> {
    let affected = conn.execute(
        "UPDATE materials
            SET title = ?2, audio_path = ?3, total_sentences = ?4
          WHERE id = ?1",
        params![material_id, title, audio_path, segments.len() as i64],
    )?;
    if affected == 0 {
        return Err(AppError::not_found(format!("材料 `{material_id}` 不存在")));
    }
    let mut stmt = conn.prepare(
        "INSERT INTO sentences (id, material_id, seq_index, start_ms, end_ms, content)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            material_id = excluded.material_id,
            seq_index = excluded.seq_index,
            start_ms = excluded.start_ms,
            end_ms = excluded.end_ms,
            content = excluded.content",
    )?;
    for (index, segment) in segments.iter().enumerate() {
        stmt.execute(params![
            sentence_id(material_id, index),
            material_id,
            index as i64,
            segment.start_ms,
            segment.end_ms,
            segment.content
        ])?;
    }
    Ok(())
}
