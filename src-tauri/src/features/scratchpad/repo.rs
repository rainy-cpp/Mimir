//! Scratchpad Markdown notes repository (Phase 3.5).

use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};

use crate::db::{query_list, FromRow};
use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScratchpadNote {
    pub id: String,
    pub title: String,
    pub content_md: String,
    pub scope_type: String,
    pub scope_ref_id: Option<String>,
    pub updated_at: i64,
}

impl FromRow for ScratchpadNote {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            title: row.get(1)?,
            content_md: row.get(2)?,
            scope_type: row.get(3)?,
            scope_ref_id: row.get(4)?,
            updated_at: row.get(5)?,
        })
    }
}

pub fn upsert_note(conn: &Connection, note: &ScratchpadNote) -> AppResult<()> {
    conn.execute(
        "INSERT INTO scratchpad_notes
            (id, title, content_md, scope_type, scope_ref_id, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            content_md = excluded.content_md,
            scope_type = excluded.scope_type,
            scope_ref_id = excluded.scope_ref_id,
            updated_at = excluded.updated_at,
            deleted_at = NULL",
        params![
            note.id,
            note.title,
            note.content_md,
            note.scope_type,
            note.scope_ref_id,
            note.updated_at
        ],
    )?;
    Ok(())
}

pub fn list_notes(
    conn: &Connection,
    scope_type: Option<&str>,
    scope_ref_id: Option<&str>,
) -> AppResult<Vec<ScratchpadNote>> {
    let st = scope_type.map(str::trim).filter(|s| !s.is_empty());
    let sr = scope_ref_id.map(str::trim).filter(|s| !s.is_empty());
    query_list(
        conn,
        "SELECT id, title, content_md, scope_type, scope_ref_id, updated_at
           FROM scratchpad_notes
          WHERE deleted_at IS NULL
            AND (?1 IS NULL OR scope_type = ?1)
            AND (?2 IS NULL OR scope_ref_id = ?2)
          ORDER BY updated_at DESC, id ASC",
        params![st, sr],
    )
}

pub fn delete_note(conn: &Connection, id: &str) -> AppResult<bool> {
    delete_note_at(conn, id, crate::clock::now_ms())
}

pub fn delete_note_at(conn: &Connection, id: &str, now_ms: i64) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE scratchpad_notes
            SET deleted_at = ?2,
                updated_at = MAX(updated_at, ?2)
          WHERE id = ?1 AND deleted_at IS NULL",
        params![id, now_ms],
    )?;
    Ok(affected > 0)
}
