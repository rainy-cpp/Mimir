//! SQLite repository for `paraphrase_pairs` with soft-delete tombstones.

use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};

use crate::db::{query_list, FromRow};
use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParaphrasePair {
    pub id: String,
    pub source_expr: String,
    pub target_expr: String,
    pub passage_id: Option<String>,
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl FromRow for ParaphrasePair {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            source_expr: row.get(1)?,
            target_expr: row.get(2)?,
            passage_id: row.get(3)?,
            note: row.get(4)?,
            created_at: row.get(5)?,
            updated_at: row.get(6)?,
        })
    }
}

pub fn upsert_paraphrase(conn: &Connection, pair: &ParaphrasePair) -> AppResult<()> {
    conn.execute(
        "INSERT INTO paraphrase_pairs
            (id, source_expr, target_expr, passage_id, note, created_at, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
         ON CONFLICT(id) DO UPDATE SET
            source_expr = excluded.source_expr,
            target_expr = excluded.target_expr,
            passage_id = excluded.passage_id,
            note = excluded.note,
            updated_at = excluded.updated_at,
            deleted_at = NULL",
        params![
            pair.id,
            pair.source_expr,
            pair.target_expr,
            pair.passage_id,
            pair.note,
            pair.created_at,
            pair.updated_at
        ],
    )?;
    Ok(())
}

pub fn list_paraphrases(
    conn: &Connection,
    query: Option<&str>,
    passage_id: Option<&str>,
    limit: i64,
) -> AppResult<Vec<ParaphrasePair>> {
    let capped = limit.clamp(1, 500);
    let q_like = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.to_ascii_lowercase()));
    let pid = passage_id.map(str::trim).filter(|s| !s.is_empty());

    query_list(
        conn,
        "SELECT id, source_expr, target_expr, passage_id, note, created_at, updated_at
           FROM paraphrase_pairs
          WHERE deleted_at IS NULL
            AND (?1 IS NULL OR LOWER(source_expr) LIKE ?1 OR LOWER(target_expr) LIKE ?1)
            AND (?2 IS NULL OR passage_id = ?2)
          ORDER BY updated_at DESC, id ASC
          LIMIT ?3",
        params![q_like, pid, capped],
    )
}

pub fn delete_paraphrase_at(conn: &Connection, id: &str, now_ms: i64) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE paraphrase_pairs
            SET deleted_at = ?2,
                updated_at = MAX(updated_at, ?2)
          WHERE id = ?1 AND deleted_at IS NULL",
        params![id, now_ms],
    )?;
    Ok(affected > 0)
}
