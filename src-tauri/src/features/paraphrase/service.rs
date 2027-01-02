//! Paraphrase Vault service with optional FSRS enqueueing.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::features::review::service as review_slice;

use super::repo::{delete_paraphrase_at, list_paraphrases, upsert_paraphrase, ParaphrasePair};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParaphraseInput {
    #[serde(default)]
    pub id: Option<String>,
    pub source_expr: String,
    pub target_expr: String,
    #[serde(default)]
    pub passage_id: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default = "default_true")]
    pub enqueue_fsrs: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParaphraseResult {
    pub pair: ParaphrasePair,
    pub fsrs_card_id: Option<String>,
}

pub fn save_paraphrase_pair(
    db: &Database,
    input: SaveParaphraseInput,
    now_ms: i64,
) -> AppResult<SaveParaphraseResult> {
    let source = input.source_expr.trim();
    let target = input.target_expr.trim();
    if source.is_empty() || target.is_empty() {
        return Err(AppError::validation("题干表达与原文替换均不能为空"));
    }
    if source.chars().count() > 160 || target.chars().count() > 160 {
        return Err(AppError::validation("单条表达长度不能超过 160 字符"));
    }

    let id = input
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("para_{}", Uuid::new_v4().simple()));

    let pair = ParaphrasePair {
        id,
        source_expr: source.to_string(),
        target_expr: target.to_string(),
        passage_id: input
            .passage_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        note: input.note.unwrap_or_default().trim().to_string(),
        created_at: now_ms,
        updated_at: now_ms,
    };

    db.with_write(|conn| upsert_paraphrase(conn, &pair))?;

    let fsrs_card_id = if input.enqueue_fsrs {
        let context = format!("{} ⇄ {}", pair.source_expr, pair.target_expr);
        review_slice::add_review_item(
            db,
            "word",
            &pair.source_expr,
            Some(&pair.target_expr),
            if pair.note.is_empty() {
                Some("同义替换")
            } else {
                Some(pair.note.as_str())
            },
            Some(&context),
            None,
            now_ms,
        )
        .ok()
    } else {
        None
    };

    Ok(SaveParaphraseResult { pair, fsrs_card_id })
}

pub fn list_paraphrase_pairs(
    db: &Database,
    query: Option<&str>,
    passage_id: Option<&str>,
    limit: usize,
) -> AppResult<Vec<ParaphrasePair>> {
    db.with_read(|conn| list_paraphrases(conn, query, passage_id, limit as i64))
}

pub fn delete_paraphrase_pair(db: &Database, id: &str, now_ms: i64) -> AppResult<bool> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("同义替换 ID 不能为空"));
    }
    db.with_write(|conn| delete_paraphrase_at(conn, trimmed, now_ms))
}
