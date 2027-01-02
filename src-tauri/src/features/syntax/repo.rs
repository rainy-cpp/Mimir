//! SQLite persistence for `analyzed_sentences`.

use mimir_core::sentence_structure::SentenceChunk;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzedSentenceDTO {
    pub id: i64,
    pub sync_id: String,
    pub sentence_hash: String,
    pub sentence_en: String,
    pub source_label: String,
    pub source_material_id: Option<i64>,
    /// `"local_ud" | "ai_cache" | "local_rule"`
    pub engine_kind: String,
    pub chunks: Vec<SentenceChunk>,
    pub translation_zh: String,
    pub note_zh: String,
    pub created_at: i64,
    pub updated_at: i64,
}

fn row_to_dto(row: &rusqlite::Row<'_>) -> rusqlite::Result<AnalyzedSentenceDTO> {
    let chunks_raw: String = row.get(7)?;
    let chunks: Vec<SentenceChunk> = serde_json::from_str(&chunks_raw).unwrap_or_default();
    Ok(AnalyzedSentenceDTO {
        id: row.get(0)?,
        sync_id: row.get(1)?,
        sentence_hash: row.get(2)?,
        sentence_en: row.get(3)?,
        source_label: row.get(4)?,
        source_material_id: row.get(5)?,
        engine_kind: row.get(6)?,
        chunks,
        translation_zh: row.get(8)?,
        note_zh: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

pub fn find_by_hash(
    conn: &Connection,
    sentence_hash: &str,
) -> AppResult<Option<AnalyzedSentenceDTO>> {
    Ok(conn
        .query_row(
            "SELECT id, sync_id, sentence_hash, sentence_en, source_label,
                    source_material_id, engine_kind, chunks_json, translation_zh,
                    note_zh, created_at, updated_at
               FROM analyzed_sentences
              WHERE sentence_hash = ?1 AND deleted_at IS NULL",
            params![sentence_hash],
            row_to_dto,
        )
        .optional()?)
}

pub fn find_by_id(conn: &Connection, id: i64) -> AppResult<Option<AnalyzedSentenceDTO>> {
    Ok(conn
        .query_row(
            "SELECT id, sync_id, sentence_hash, sentence_en, source_label,
                    source_material_id, engine_kind, chunks_json, translation_zh,
                    note_zh, created_at, updated_at
               FROM analyzed_sentences
              WHERE id = ?1 AND deleted_at IS NULL",
            params![id],
            row_to_dto,
        )
        .optional()?)
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_analyzed_sentence(
    conn: &Connection,
    sync_id: &str,
    sentence_hash: &str,
    sentence_en: &str,
    source_label: &str,
    source_material_id: Option<i64>,
    engine_kind: &str,
    chunks: &[SentenceChunk],
    translation_zh: &str,
    note_zh: &str,
    now_ms: i64,
) -> AppResult<i64> {
    let chunks_json = serde_json::to_string(chunks).unwrap_or_else(|_| "[]".to_string());
    conn.execute(
        "INSERT INTO analyzed_sentences
            (sync_id, sentence_hash, sentence_en, source_label, source_material_id,
             engine_kind, chunks_json, translation_zh, note_zh, created_at, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, NULL)
         ON CONFLICT(sentence_hash) DO UPDATE SET
             source_label = CASE WHEN excluded.source_label <> '' THEN excluded.source_label ELSE analyzed_sentences.source_label END,
             engine_kind = excluded.engine_kind,
             chunks_json = excluded.chunks_json,
             translation_zh = CASE WHEN excluded.translation_zh <> '' THEN excluded.translation_zh ELSE analyzed_sentences.translation_zh END,
             note_zh = CASE WHEN excluded.note_zh <> '' THEN excluded.note_zh ELSE analyzed_sentences.note_zh END,
             deleted_at = NULL,
             updated_at = excluded.updated_at",
        params![
            sync_id,
            sentence_hash,
            sentence_en,
            source_label,
            source_material_id,
            engine_kind,
            chunks_json,
            translation_zh,
            note_zh,
            now_ms
        ],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM analyzed_sentences WHERE sentence_hash = ?1",
        params![sentence_hash],
        |r| r.get(0),
    )?;
    Ok(id)
}

pub fn list_analyzed(
    conn: &Connection,
    source_filter: Option<&str>,
    query: Option<&str>,
    limit: usize,
) -> AppResult<Vec<AnalyzedSentenceDTO>> {
    let src = source_filter.map(str::trim).filter(|s| !s.is_empty());
    let q_like = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.to_lowercase()));
    let capped = (limit as i64).clamp(1, 200);

    let mut stmt = conn.prepare_cached(
        "SELECT id, sync_id, sentence_hash, sentence_en, source_label,
                source_material_id, engine_kind, chunks_json, translation_zh,
                note_zh, created_at, updated_at
           FROM analyzed_sentences
          WHERE deleted_at IS NULL
            AND (?1 IS NULL OR source_label = ?1)
            AND (?2 IS NULL OR lower(sentence_en) LIKE ?2 OR lower(source_label) LIKE ?2)
          ORDER BY created_at DESC, id DESC
          LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![src, q_like, capped], row_to_dto)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn soft_delete_analyzed(conn: &Connection, id: i64, now_ms: i64) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE analyzed_sentences SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
        params![id, now_ms],
    )?;
    Ok(affected > 0)
}
