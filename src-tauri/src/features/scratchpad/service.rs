//! Scratchpad Markdown note service (Phase 3.5).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::{AppError, AppResult};

use super::repo::{delete_note, list_notes, upsert_note, ScratchpadNote};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveScratchpadInput {
    pub id: Option<String>,
    pub title: String,
    pub content_md: String,
    pub scope_type: Option<String>,
    pub scope_ref_id: Option<String>,
}

pub fn save_scratchpad_note(
    db: &Database,
    input: SaveScratchpadInput,
    now_ms: i64,
) -> AppResult<ScratchpadNote> {
    let title = input.title.trim();
    let title = if title.is_empty() {
        "未命名草稿"
    } else {
        title
    };
    let id = input
        .id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("sp_{}", Uuid::new_v4().simple()));
    let scope_type = input
        .scope_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("global")
        .to_string();
    let scope_ref_id = input
        .scope_ref_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let note = ScratchpadNote {
        id,
        title: title.to_string(),
        content_md: input.content_md,
        scope_type,
        scope_ref_id,
        updated_at: now_ms,
    };
    db.with_write(|conn| upsert_note(conn, &note))?;
    Ok(note)
}

pub fn list_scratchpad_notes(
    db: &Database,
    scope_type: Option<&str>,
    scope_ref_id: Option<&str>,
) -> AppResult<Vec<ScratchpadNote>> {
    db.with_read(|conn| list_notes(conn, scope_type, scope_ref_id))
}

pub fn delete_scratchpad_note(db: &Database, id: &str) -> AppResult<bool> {
    if id.trim().is_empty() {
        return Err(AppError::validation("草稿纸 ID 不能为空"));
    }
    db.with_write(|conn| delete_note(conn, id.trim()))
}
