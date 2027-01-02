//! Speaking & pronunciation persistence (v1.5.0, requirements 07.md §2.1).
//!
//! Four additive tables back the module:
//! - `local_models`: external ONNX model registry (installed files + active slot);
//! - `speaking_sessions` / `speaking_turns`: free-talk and IELTS mock sessions, where
//!   turns are removed by `ON DELETE CASCADE` together with their session;
//! - `pronunciation_logs`: phoneme-alignment drill history.
//!
//! Every function accepts a plain `&Connection` so callers can run it inside
//! `Database::with_conn` or inside their own transaction. All SQL is parameterized.
//! Reads never fail on corrupt optional JSON: malformed `metrics_json` degrades to
//! `None` and malformed `error_tags_json` to an empty list (with a warning), so a
//! hand-edited or legacy database cannot break a page load.
//!
//! Invariants maintained here:
//! - At most one `local_models` row per `category` has `is_active = 1`.
//!   `upsert_local_model` (when `is_active`) and `set_local_model_active(true)` clear
//!   the other active rows of the same category in the same transaction; other
//!   categories keep their own active slot.
//! - `speaking_sessions.turn_count` is not a column; it is derived on every read from
//!   `speaking_turns` so it can never drift from the stored turns.
//! - List limits are clamped to `1..=100` and rows are returned newest first.
//! - `speaking_turns.session_id` must reference an existing session (FK enforced by
//!   `PRAGMA foreign_keys = ON`, which `Database` sets when opening a connection).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::models::{SpeakingSession, SpeakingTurn, SpeechMetrics};

/// Maximum number of rows returned by the speaking list queries.
pub const MAX_LIST_LIMIT: u32 = 100;

const MAX_ID_CHARS: usize = 128;
const MAX_LABEL_CHARS: usize = 64;
const MAX_MODEL_NAME_CHARS: usize = 256;
const MAX_MODEL_PATH_CHARS: usize = 4_096;
const MAX_SHA256_CHARS: usize = 128;
const MAX_TOPIC_CHARS: usize = 500;
const MAX_JSON_CHARS: usize = 1_000_000;
const MAX_TRANSCRIPT_CHARS: usize = 200_000;
const MAX_PRON_TEXT_CHARS: usize = 10_000;
const MAX_IPA_CHARS: usize = 10_000;

// ---------------------------------------------------------------------------------------
// Persistence records
// ---------------------------------------------------------------------------------------

/// Persistence-facing record for one row of `local_models`.
///
/// Field names mirror the SQLite columns (snake_case). `is_active` maps to the
/// integer `0`/`1` column; `sha256` is optional (`NULL` when unknown).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalModelRecord {
    pub id: String,
    pub category: String,
    pub display_name: String,
    pub dir_path: String,
    pub sha256: Option<String>,
    pub size_bytes: i64,
    pub is_active: bool,
    pub installed_at: i64,
}

/// Persistence-facing record for one row of `pronunciation_logs`.
///
/// `error_tags` is stored as a JSON array in `error_tags_json` and round-trips
/// exactly as supplied (empty list -> `"[]"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PronunciationLogRecord {
    pub id: String,
    pub target_text: String,
    pub expected_ipa: String,
    pub actual_ipa: String,
    pub score: f64,
    pub error_tags: Vec<String>,
    pub created_at: i64,
}

// ---------------------------------------------------------------------------------------
// Shared validation helpers
// ---------------------------------------------------------------------------------------

fn clean_id(raw: &str, field: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation(format!("{field} 不能为空")));
    }
    if trimmed.chars().count() > MAX_ID_CHARS {
        return Err(AppError::validation(format!(
            "{field} 过长（最多 {MAX_ID_CHARS} 个字符）"
        )));
    }
    Ok(trimmed.to_string())
}

fn require_text(raw: &str, field: &str, max_chars: usize) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation(format!("{field} 不能为空")));
    }
    if trimmed.chars().count() > max_chars {
        return Err(AppError::validation(format!(
            "{field} 过长（最多 {max_chars} 个字符）"
        )));
    }
    Ok(trimmed.to_string())
}

/// Trim an optional text column; blank strings are stored as `NULL`.
fn optional_text(raw: Option<&str>, field: &str, max_chars: usize) -> AppResult<Option<String>> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => {
            if value.chars().count() > max_chars {
                return Err(AppError::validation(format!(
                    "{field} 过长（最多 {max_chars} 个字符）"
                )));
            }
            Ok(Some(value.to_string()))
        }
        None => Ok(None),
    }
}

fn validate_avg_wpm(value: Option<f64>) -> AppResult<()> {
    if let Some(wpm) = value {
        if !wpm.is_finite() || wpm < 0.0 {
            return Err(AppError::validation(
                "平均语速 avgWpm 必须为不小于 0 的有限数值",
            ));
        }
    }
    Ok(())
}

/// `SpeechMetrics` is serialized into `metrics_json`; non-finite or negative values
/// would not survive a JSON round-trip, so they are rejected before writing.
fn validate_metrics(metrics: Option<&SpeechMetrics>) -> AppResult<()> {
    let Some(metrics) = metrics else {
        return Ok(());
    };
    for (label, value) in [
        ("durationSec", metrics.duration_sec),
        ("wpm", metrics.wpm),
        ("maxPauseSec", metrics.max_pause_sec),
    ] {
        if !value.is_finite() || value < 0.0 {
            return Err(AppError::validation(format!(
                "语音指标 {label} 必须为不小于 0 的有限数值"
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Local model registry
// ---------------------------------------------------------------------------------------

const MODEL_COLUMNS: &str =
    "id, category, display_name, dir_path, sha256, size_bytes, is_active, installed_at";

fn row_to_local_model(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalModelRecord> {
    let is_active: i64 = row.get(6)?;
    Ok(LocalModelRecord {
        id: row.get(0)?,
        category: row.get(1)?,
        display_name: row.get(2)?,
        dir_path: row.get(3)?,
        sha256: row.get(4)?,
        size_bytes: row.get(5)?,
        is_active: is_active != 0,
        installed_at: row.get(7)?,
    })
}

fn normalize_local_model(model: &LocalModelRecord) -> AppResult<LocalModelRecord> {
    let id = clean_id(&model.id, "本地模型 id")?;
    let category = require_text(&model.category, "本地模型类别 category", MAX_LABEL_CHARS)?;
    let display_name = require_text(
        &model.display_name,
        "本地模型名称 displayName",
        MAX_MODEL_NAME_CHARS,
    )?;
    let dir_path = require_text(
        &model.dir_path,
        "本地模型目录 dirPath",
        MAX_MODEL_PATH_CHARS,
    )?;
    let sha256 = optional_text(model.sha256.as_deref(), "模型哈希 sha256", MAX_SHA256_CHARS)?;
    if model.size_bytes < 0 {
        return Err(AppError::validation("本地模型大小 sizeBytes 不能为负数"));
    }
    Ok(LocalModelRecord {
        id,
        category,
        display_name,
        dir_path,
        sha256,
        size_bytes: model.size_bytes,
        is_active: model.is_active,
        installed_at: model.installed_at,
    })
}

/// Insert or update a local model record (`ON CONFLICT(id) DO UPDATE`).
///
/// Every column except `id` is replaced on conflict, including `installed_at`.
/// `id`, `category`, `display_name` and `dir_path` are trimmed and must be
/// non-empty; a blank `sha256` is stored as `NULL`; `size_bytes` must be >= 0.
///
/// When `model.is_active` is `true`, all other rows of the same `category` are
/// demoted to `is_active = 0` in the same transaction so a category never has two
/// active models. Upserting with `is_active = false` never steals the active slot,
/// but it does clear it if the row being updated was the active one.
pub fn upsert_local_model(conn: &Connection, model: &LocalModelRecord) -> AppResult<()> {
    let clean = normalize_local_model(model)?;
    let tx = conn.unchecked_transaction()?;
    if clean.is_active {
        tx.execute(
            "UPDATE local_models SET is_active = 0
              WHERE category = ?1 AND id <> ?2 AND is_active <> 0",
            params![clean.category, clean.id],
        )?;
    }
    tx.execute(
        "INSERT INTO local_models
            (id, category, display_name, dir_path, sha256, size_bytes, is_active, installed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET
            category = excluded.category,
            display_name = excluded.display_name,
            dir_path = excluded.dir_path,
            sha256 = excluded.sha256,
            size_bytes = excluded.size_bytes,
            is_active = excluded.is_active,
            installed_at = excluded.installed_at",
        params![
            clean.id,
            clean.category,
            clean.display_name,
            clean.dir_path,
            clean.sha256,
            clean.size_bytes,
            i64::from(clean.is_active),
            clean.installed_at,
        ],
    )?;
    tx.commit()?;
    Ok(())
}

/// Fetch one local model by id. A blank or missing id returns `Ok(None)`.
pub fn get_local_model(conn: &Connection, id: &str) -> AppResult<Option<LocalModelRecord>> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(None);
    }
    let sql = format!("SELECT {MODEL_COLUMNS} FROM local_models WHERE id = ?1");
    let record = conn
        .query_row(&sql, params![lookup], row_to_local_model)
        .optional()?;
    Ok(record)
}

/// List every installed local model in a deterministic order:
/// `installed_at ASC, id ASC`.
pub fn list_local_model_records(conn: &Connection) -> AppResult<Vec<LocalModelRecord>> {
    let sql = format!("SELECT {MODEL_COLUMNS} FROM local_models ORDER BY installed_at ASC, id ASC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], row_to_local_model)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Activate or deactivate a local model.
///
/// - `active = true`: marks this row active and clears every other active row of
///   the same `category` in the same transaction.
/// - `active = false`: clears only this row.
///
/// A blank/invalid id returns `VALIDATION_ERROR`; an unknown id returns
/// `NOT_FOUND` (for both `true` and `false`).
pub fn set_local_model_active(conn: &Connection, id: &str, active: bool) -> AppResult<()> {
    let lookup = clean_id(id, "本地模型 id")?;
    let tx = conn.unchecked_transaction()?;
    let category: Option<String> = tx
        .query_row(
            "SELECT category FROM local_models WHERE id = ?1",
            params![lookup],
            |row| row.get(0),
        )
        .optional()?;
    let Some(category) = category else {
        return Err(AppError::not_found(format!("本地模型不存在：{lookup}")));
    };
    if active {
        tx.execute(
            "UPDATE local_models SET is_active = 0
              WHERE category = ?1 AND id <> ?2 AND is_active <> 0",
            params![category, lookup],
        )?;
    }
    tx.execute(
        "UPDATE local_models SET is_active = ?1 WHERE id = ?2",
        params![i64::from(active), lookup],
    )?;
    tx.commit()?;
    Ok(())
}

/// Delete a local model by id. Returns `true` when a row was removed; a blank or
/// unknown id returns `false`.
pub fn delete_local_model(conn: &Connection, id: &str) -> AppResult<bool> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(false);
    }
    let affected = conn.execute("DELETE FROM local_models WHERE id = ?1", params![lookup])?;
    Ok(affected > 0)
}

// ---------------------------------------------------------------------------------------
// Speaking sessions
// ---------------------------------------------------------------------------------------

/// `turn_count` is derived from `speaking_turns` on every read (the sessions table
/// has no such column), so it always matches the rows actually stored.
const SESSION_COLUMNS: &str =
    "s.id, s.mode, s.role_preset, s.topic, s.avg_wpm, s.ai_review_json, s.created_at, \
     (SELECT COUNT(*) FROM speaking_turns t WHERE t.session_id = s.id) AS turn_count";

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SpeakingSession> {
    let turn_count: i64 = row.get(7)?;
    Ok(SpeakingSession {
        id: row.get(0)?,
        mode: row.get(1)?,
        role_preset: row.get(2)?,
        topic: row.get(3)?,
        avg_wpm: row.get(4)?,
        ai_review_json: row.get(5)?,
        created_at: row.get(6)?,
        // SQLite COUNT(*) is never negative; guard the cast defensively anyway.
        turn_count: turn_count.clamp(0, i64::from(u32::MAX)) as u32,
    })
}

/// Create a speaking session row.
///
/// `session.turn_count` is ignored (it is derived on read). Required: non-empty
/// `id`, `mode`, `role_preset`. Optional text columns are trimmed and blank values
/// stored as `NULL`. `avg_wpm`, when present, must be finite and >= 0. A duplicate
/// id surfaces as `DB_ERROR`.
pub fn create_speaking_session(conn: &Connection, session: &SpeakingSession) -> AppResult<()> {
    let id = clean_id(&session.id, "口语会话 id")?;
    let mode = require_text(&session.mode, "会话模式 mode", MAX_LABEL_CHARS)?;
    let role_preset = require_text(&session.role_preset, "角色预设 rolePreset", MAX_LABEL_CHARS)?;
    let topic = optional_text(session.topic.as_deref(), "话题 topic", MAX_TOPIC_CHARS)?;
    validate_avg_wpm(session.avg_wpm)?;
    let ai_review_json = optional_text(
        session.ai_review_json.as_deref(),
        "AI 复盘 aiReviewJson",
        MAX_JSON_CHARS,
    )?;
    conn.execute(
        "INSERT INTO speaking_sessions
            (id, mode, role_preset, topic, avg_wpm, ai_review_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            mode,
            role_preset,
            topic,
            session.avg_wpm,
            ai_review_json,
            session.created_at,
        ],
    )?;
    Ok(())
}

/// Fetch one speaking session by id with its derived `turn_count`.
/// A blank or missing id returns `Ok(None)`.
pub fn get_speaking_session(conn: &Connection, id: &str) -> AppResult<Option<SpeakingSession>> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(None);
    }
    let sql = format!("SELECT {SESSION_COLUMNS} FROM speaking_sessions s WHERE s.id = ?1");
    let session = conn
        .query_row(&sql, params![lookup], row_to_session)
        .optional()?;
    Ok(session)
}

/// List speaking sessions, newest first (`created_at DESC, id DESC`), each with its
/// derived `turn_count`. The limit is clamped to `1..=100` (`0` -> 1, values above
/// 100 -> 100).
pub fn list_speaking_sessions(conn: &Connection, limit: u32) -> AppResult<Vec<SpeakingSession>> {
    let cap = i64::from(limit.clamp(1, MAX_LIST_LIMIT));
    let sql = format!(
        "SELECT {SESSION_COLUMNS} FROM speaking_sessions s
         ORDER BY s.created_at DESC, s.id DESC LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![cap], row_to_session)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Update the optional end-of-session metadata of a speaking session.
///
/// Both fields use `COALESCE`: passing `None` (or a blank `ai_review_json`) keeps
/// the stored value, so callers can update the average WPM and the AI review
/// independently. `avg_wpm`, when provided, must be finite and >= 0.
///
/// Returns `NOT_FOUND` when no session has this id; a blank/invalid id returns
/// `VALIDATION_ERROR`. Updating an existing row with identical values succeeds.
pub fn update_speaking_session_meta(
    conn: &Connection,
    id: &str,
    avg_wpm: Option<f64>,
    ai_review_json: Option<&str>,
) -> AppResult<()> {
    let lookup = clean_id(id, "口语会话 id")?;
    validate_avg_wpm(avg_wpm)?;
    let review = optional_text(ai_review_json, "AI 复盘 aiReviewJson", MAX_JSON_CHARS)?;
    let affected = conn.execute(
        "UPDATE speaking_sessions
            SET avg_wpm = COALESCE(?1, avg_wpm),
                ai_review_json = COALESCE(?2, ai_review_json)
          WHERE id = ?3",
        params![avg_wpm, review, lookup],
    )?;
    if affected == 0 {
        return Err(AppError::not_found(format!("口语会话不存在：{lookup}")));
    }
    Ok(())
}

/// Delete a speaking session; its turns are removed by the `ON DELETE CASCADE`
/// foreign key attached to `speaking_turns.session_id`. Returns `true` when a row
/// was removed; a blank or unknown id returns `false`.
pub fn delete_speaking_session(conn: &Connection, id: &str) -> AppResult<bool> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(false);
    }
    let affected = conn.execute(
        "DELETE FROM speaking_sessions WHERE id = ?1",
        params![lookup],
    )?;
    Ok(affected > 0)
}

// ---------------------------------------------------------------------------------------
// Speaking turns
// ---------------------------------------------------------------------------------------

const TURN_COLUMNS: &str =
    "id, session_id, speaker, transcript, audio_path, metrics_json, created_at";

/// Decode `metrics_json` defensively: missing, blank or malformed JSON degrades to
/// `None` (with a warning) instead of failing the whole read.
fn parse_metrics_json(raw: Option<&str>) -> Option<SpeechMetrics> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    match serde_json::from_str::<SpeechMetrics>(text) {
        Ok(metrics) => Some(metrics),
        Err(err) => {
            log::warn!(
                "speaking_turns.metrics_json 不是合法的 SpeechMetrics JSON，已按无指标处理：{err}"
            );
            None
        }
    }
}

fn row_to_turn(row: &rusqlite::Row<'_>) -> rusqlite::Result<SpeakingTurn> {
    let metrics_json: Option<String> = row.get(5)?;
    Ok(SpeakingTurn {
        id: row.get(0)?,
        session_id: row.get(1)?,
        speaker: row.get(2)?,
        transcript: row.get(3)?,
        audio_path: row.get(4)?,
        metrics: parse_metrics_json(metrics_json.as_deref()),
        created_at: row.get(6)?,
    })
}

/// Insert one speaking turn.
///
/// `turn.metrics` is serialized to `metrics_json` (`NULL` when `None`); malformed
/// in-memory metrics (non-finite or negative float fields) are rejected with
/// `VALIDATION_ERROR`. `audio_path` is trimmed and a blank value is stored as
/// `NULL`. `transcript` is stored exactly as supplied (an empty transcript is
/// allowed). `id`, `session_id` and `speaker` must be non-empty.
///
/// The session must already exist (`foreign_keys = ON`): an orphan turn surfaces
/// as `DB_ERROR`, as does a duplicate turn id.
pub fn insert_speaking_turn(conn: &Connection, turn: &SpeakingTurn) -> AppResult<()> {
    let id = clean_id(&turn.id, "对话轮次 id")?;
    let session_id = clean_id(&turn.session_id, "口语会话 id")?;
    let speaker = require_text(&turn.speaker, "说话人 speaker", MAX_LABEL_CHARS)?;
    if turn.transcript.chars().count() > MAX_TRANSCRIPT_CHARS {
        return Err(AppError::validation(format!(
            "轮次文本 transcript 过长（最多 {MAX_TRANSCRIPT_CHARS} 个字符）"
        )));
    }
    let audio_path = optional_text(
        turn.audio_path.as_deref(),
        "音频路径 audioPath",
        MAX_MODEL_PATH_CHARS,
    )?;
    validate_metrics(turn.metrics.as_ref())?;
    let metrics_json = match &turn.metrics {
        Some(metrics) => Some(serde_json::to_string(metrics)?),
        None => None,
    };
    conn.execute(
        "INSERT INTO speaking_turns
            (id, session_id, speaker, transcript, audio_path, metrics_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            session_id,
            speaker,
            turn.transcript.as_str(),
            audio_path,
            metrics_json,
            turn.created_at,
        ],
    )?;
    Ok(())
}

/// List the turns of a session in playback order: `created_at ASC, id ASC`.
///
/// A blank or unknown session id yields an empty list. Corrupt `metrics_json`
/// rows are still returned, with `metrics: None`.
pub fn list_speaking_turns(conn: &Connection, session_id: &str) -> AppResult<Vec<SpeakingTurn>> {
    let lookup = session_id.trim();
    if lookup.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {TURN_COLUMNS} FROM speaking_turns WHERE session_id = ?1
         ORDER BY created_at ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![lookup], row_to_turn)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------------------------------------------------------------------------------------
// Pronunciation logs
// ---------------------------------------------------------------------------------------

const PRON_LOG_COLUMNS: &str =
    "id, target_text, expected_ipa, actual_ipa, score, error_tags_json, created_at";

/// Decode `error_tags_json` defensively: missing, blank, malformed or wrongly typed
/// JSON degrades to an empty tag list (with a warning).
fn parse_error_tags_json(raw: Option<&str>) -> Vec<String> {
    let Some(text) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(text).unwrap_or_else(|err| {
        log::warn!(
            "pronunciation_logs.error_tags_json 不是合法的 JSON 字符串数组，已按空标签处理：{err}"
        );
        Vec::new()
    })
}

fn row_to_pronunciation_log(row: &rusqlite::Row<'_>) -> rusqlite::Result<PronunciationLogRecord> {
    let error_tags_json: Option<String> = row.get(5)?;
    Ok(PronunciationLogRecord {
        id: row.get(0)?,
        target_text: row.get(1)?,
        expected_ipa: row.get(2)?,
        actual_ipa: row.get(3)?,
        score: row.get(4)?,
        error_tags: parse_error_tags_json(error_tags_json.as_deref()),
        created_at: row.get(6)?,
    })
}

/// Insert one pronunciation drill record.
///
/// `error_tags` is stored as a JSON array in `error_tags_json` exactly as supplied
/// (`[]` for an empty list). Required: non-empty `id` and `target_text`; the IPA
/// columns may be empty strings when no phoneme alignment is available. `score`
/// must be finite and within `0.0..=100.0` (the documented phoneme match score
/// range). A duplicate id surfaces as `DB_ERROR`.
pub fn insert_pronunciation_log(
    conn: &Connection,
    record: &PronunciationLogRecord,
) -> AppResult<()> {
    let id = clean_id(&record.id, "读音记录 id")?;
    let target_text = require_text(
        &record.target_text,
        "读音目标文本 targetText",
        MAX_PRON_TEXT_CHARS,
    )?;
    let expected_ipa = record.expected_ipa.trim();
    let actual_ipa = record.actual_ipa.trim();
    if expected_ipa.chars().count() > MAX_IPA_CHARS || actual_ipa.chars().count() > MAX_IPA_CHARS {
        return Err(AppError::validation(format!(
            "IPA 音标过长（最多 {MAX_IPA_CHARS} 个字符）"
        )));
    }
    if !record.score.is_finite() || !(0.0..=100.0).contains(&record.score) {
        return Err(AppError::validation(format!(
            "读音评分 score 必须在 0.0 ~ 100.0 之间（实际：{}）",
            record.score
        )));
    }
    let error_tags_json = serde_json::to_string(&record.error_tags)?;
    conn.execute(
        "INSERT INTO pronunciation_logs
            (id, target_text, expected_ipa, actual_ipa, score, error_tags_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            target_text,
            expected_ipa,
            actual_ipa,
            record.score,
            error_tags_json,
            record.created_at,
        ],
    )?;
    Ok(())
}

/// List recent pronunciation drill records, newest first
/// (`created_at DESC, id DESC`). The limit is clamped to `1..=100` (`0` -> 1,
/// values above 100 -> 100). Corrupt `error_tags_json` values come back as an empty
/// tag list.
pub fn list_pronunciation_logs(
    conn: &Connection,
    limit: u32,
) -> AppResult<Vec<PronunciationLogRecord>> {
    let cap = i64::from(limit.clamp(1, MAX_LIST_LIMIT));
    let sql = format!(
        "SELECT {PRON_LOG_COLUMNS} FROM pronunciation_logs
         ORDER BY created_at DESC, id DESC LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![cap], row_to_pronunciation_log)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------
