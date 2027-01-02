//! Writing-domain persistence: material library, submissions, weakness tags and
//! built-in seed loading (v1.3, docs/06_ai.md §2.1).
//!
//! Every function accepts a plain `&Connection` so callers can run it inside
//! `Database::with_conn` or inside their own transaction. Functions that write
//! more than one row manage their own `unchecked_transaction` and roll back as
//! a unit on any error.

use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::{
    NewWritingWeakness, WritingMaterial, WritingSubmissionRecord, WritingWeaknessRecord,
};

/// `app_settings` marker written once the bundled material library has been seeded.
pub const KEY_WRITING_SEEDED: &str = "writing_seeded";
/// Allowed `writing_materials.mode` values.
pub const MODE_IMITATION: &str = "imitation";
/// Allowed `writing_materials.mode` values.
pub const MODE_TOPIC_DRILL: &str = "topic_drill";
/// Allowed `writing_weaknesses.category` values.
pub const CATEGORY_WORD: &str = "word";
/// Allowed `writing_weaknesses.category` values.
pub const CATEGORY_PATTERN: &str = "pattern";

/// Built-in single-sentence writing materials (16 records, camelCase JSON matching
/// the TypeScript `WritingMaterial` contract). Embedded at compile time so the
/// seed is available offline on every platform.
const BUILTIN_SEED_JSON: &str = include_str!("../../resources/writing_seed.json");

const MAX_ID_CHARS: usize = 128;
const MAX_TOPIC_CHARS: usize = 64;
const MAX_TEXT_CHARS: usize = 4_000;
const MAX_REFERENCE_CHARS: usize = 8_000;
const MAX_KEY_VOCAB_ITEMS: usize = 32;
const MAX_KEY_VOCAB_CHARS: usize = 100;
const MAX_WEAKNESS_LABEL_CHARS: usize = 200;

// ---------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------

fn validate_mode(raw: &str) -> AppResult<&'static str> {
    match raw.trim() {
        MODE_IMITATION => Ok(MODE_IMITATION),
        MODE_TOPIC_DRILL => Ok(MODE_TOPIC_DRILL),
        other => Err(AppError::validation(format!(
            "不支持的写作素材模式 `{other}`（仅支持 imitation / topic_drill）"
        ))),
    }
}

fn validate_weakness_category(raw: &str) -> AppResult<&'static str> {
    match raw.trim() {
        CATEGORY_WORD => Ok(CATEGORY_WORD),
        CATEGORY_PATTERN => Ok(CATEGORY_PATTERN),
        other => Err(AppError::validation(format!(
            "不支持的写作弱点类别 `{other}`（仅支持 word / pattern）"
        ))),
    }
}

fn normalize_opt_text(
    raw: Option<&str>,
    max_chars: usize,
    field: &str,
) -> AppResult<Option<String>> {
    match raw {
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.chars().count() > max_chars {
                return Err(AppError::validation(format!(
                    "{field} 过长（最多 {max_chars} 个字符）"
                )));
            }
            Ok(Some(trimmed.to_string()))
        }
        None => Ok(None),
    }
}

fn require_text(raw: &str, max_chars: usize, field: &str) -> AppResult<String> {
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

/// Clean and validate a `WritingMaterial` before it is written.
struct NormalizedMaterial {
    id: String,
    mode: &'static str,
    topic: String,
    difficulty: i64,
    example_en: Option<String>,
    pattern_hint: Option<String>,
    prompt_cn: String,
    key_vocab_json: String,
    reference_en: String,
}

fn normalize_material(material: &WritingMaterial) -> AppResult<NormalizedMaterial> {
    let id = require_text(&material.id, MAX_ID_CHARS, "素材 id")?;
    let mode = validate_mode(&material.mode)?;

    let topic_raw = material.topic.trim();
    let topic = if topic_raw.is_empty() {
        "general".to_string()
    } else {
        if topic_raw.chars().count() > MAX_TOPIC_CHARS {
            return Err(AppError::validation(format!(
                "素材题材过长（最多 {MAX_TOPIC_CHARS} 个字符）"
            )));
        }
        topic_raw.to_string()
    };

    // `difficulty` is clamped into 1..=3 (1 basic / 2 advanced / 3 band 7+).
    let difficulty = material.difficulty.clamp(1, 3);

    let example_en = normalize_opt_text(
        material.example_en.as_deref(),
        MAX_TEXT_CHARS,
        "例句 exampleEn",
    )?;
    let pattern_hint = normalize_opt_text(
        material.pattern_hint.as_deref(),
        MAX_TEXT_CHARS,
        "句型骨架 patternHint",
    )?;
    let prompt_cn = require_text(&material.prompt_cn, MAX_TEXT_CHARS, "中文题目 promptCn")?;
    let reference_en = require_text(
        &material.reference_en,
        MAX_REFERENCE_CHARS,
        "参考英文 referenceEn",
    )?;

    let mut vocab: Vec<String> = Vec::new();
    for raw in &material.key_vocab {
        let word = raw.trim();
        if word.is_empty() || vocab.iter().any(|existing| existing == word) {
            continue;
        }
        if word.chars().count() > MAX_KEY_VOCAB_CHARS {
            return Err(AppError::validation(format!(
                "提示词 `{word}` 过长（最多 {MAX_KEY_VOCAB_CHARS} 个字符）"
            )));
        }
        vocab.push(word.to_string());
        if vocab.len() > MAX_KEY_VOCAB_ITEMS {
            return Err(AppError::validation(format!(
                "提示词 keyVocab 最多 {MAX_KEY_VOCAB_ITEMS} 个"
            )));
        }
    }
    let key_vocab_json = serde_json::to_string(&vocab).map_err(|err| {
        AppError::coded(
            "VALIDATION_ERROR",
            format!("提示词列表无法序列化为 JSON：{err}"),
        )
    })?;

    Ok(NormalizedMaterial {
        id,
        mode,
        topic,
        difficulty,
        example_en,
        pattern_hint,
        prompt_cn,
        key_vocab_json,
        reference_en,
    })
}

/// Decode `key_vocab_json` defensively: corrupt/legacy JSON degrades to an empty list
/// (with a warning) instead of failing the whole read.
fn parse_key_vocab(raw: Option<&str>) -> Vec<String> {
    let Some(text) = raw else {
        return Vec::new();
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<Vec<String>>(trimmed) {
        Ok(items) => items
            .into_iter()
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect(),
        Err(err) => {
            log::warn!("writing_materials.key_vocab_json 不是合法 JSON 字符串数组，已忽略：{err}");
            Vec::new()
        }
    }
}

const MATERIAL_COLUMNS: &str =
    "id, mode, topic, difficulty, example_en, pattern_hint, prompt_cn, key_vocab_json, reference_en";

fn row_to_material(row: &rusqlite::Row<'_>) -> rusqlite::Result<WritingMaterial> {
    let key_vocab_json: Option<String> = row.get(7)?;
    Ok(WritingMaterial {
        id: row.get(0)?,
        mode: row.get(1)?,
        topic: row.get(2)?,
        difficulty: row.get(3)?,
        example_en: row.get(4)?,
        pattern_hint: row.get(5)?,
        prompt_cn: row.get(6)?,
        key_vocab: parse_key_vocab(key_vocab_json.as_deref()),
        reference_en: row.get(8)?,
    })
}

// ---------------------------------------------------------------------------------------
// Writing materials
// ---------------------------------------------------------------------------------------

/// List writing materials, optionally filtered by mode and topic.
///
/// `mode`: `None`/empty returns all modes; otherwise must be `imitation` or
/// `topic_drill`. `topic`: `None`/empty/`all`/`全部` returns all topics; otherwise an
/// exact (trimmed) topic match. Results are ordered by `created_at ASC, rowid ASC`:
/// oldest first, and records created in the same millisecond keep their insertion
/// order (the bundled seed therefore lists in its authored JSON order, and imported
/// batches keep the order they were imported in).
pub fn list_materials(
    conn: &Connection,
    mode: Option<&str>,
    topic: Option<&str>,
) -> AppResult<Vec<WritingMaterial>> {
    let mode_filter: Option<&'static str> = match mode.map(str::trim).filter(|m| !m.is_empty()) {
        Some(raw) => Some(validate_mode(raw)?),
        None => None,
    };
    let topic_filter: Option<&str> = topic
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "all" && *t != "全部");

    let mut sql = format!("SELECT {MATERIAL_COLUMNS} FROM writing_materials");
    let mut clauses: Vec<&str> = Vec::new();
    if mode_filter.is_some() {
        clauses.push("mode = ?1");
    }
    if topic_filter.is_some() {
        clauses.push(if mode_filter.is_some() {
            "topic = ?2"
        } else {
            "topic = ?1"
        });
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" ORDER BY created_at ASC, rowid ASC");

    let mut stmt = conn.prepare(&sql)?;
    let rows = match (mode_filter, topic_filter) {
        (Some(mode), Some(topic)) => stmt
            .query_map(params![mode, topic], row_to_material)?
            .collect::<Result<Vec<_>, _>>()?,
        (Some(mode), None) => stmt
            .query_map(params![mode], row_to_material)?
            .collect::<Result<Vec<_>, _>>()?,
        (None, Some(topic)) => stmt
            .query_map(params![topic], row_to_material)?
            .collect::<Result<Vec<_>, _>>()?,
        (None, None) => stmt
            .query_map([], row_to_material)?
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(rows)
}

/// Fetch one material by id.
pub fn get_material(conn: &Connection, id: &str) -> AppResult<Option<WritingMaterial>> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(None);
    }
    let sql = format!("SELECT {MATERIAL_COLUMNS} FROM writing_materials WHERE id = ?1");
    let material = conn
        .query_row(&sql, params![lookup], row_to_material)
        .optional()?;
    Ok(material)
}

/// Insert or update a writing material (`ON CONFLICT(id) DO UPDATE`).
///
/// Validation: non-empty `id`, `mode` in `{imitation, topic_drill}`, non-empty
/// `prompt_cn` / `reference_en`, `difficulty` clamped into `1..=3`, empty `topic`
/// defaults to `general`. `key_vocab` is trimmed, de-duplicated and stored as JSON.
/// On update the original `created_at` is preserved (only the content columns change).
pub fn upsert_material(
    conn: &Connection,
    material: &WritingMaterial,
    now_ms: i64,
) -> AppResult<()> {
    let clean = normalize_material(material)?;
    conn.execute(
        "INSERT INTO writing_materials
            (id, mode, topic, difficulty, example_en, pattern_hint, prompt_cn, key_vocab_json, reference_en, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(id) DO UPDATE SET
            mode = excluded.mode,
            topic = excluded.topic,
            difficulty = excluded.difficulty,
            example_en = excluded.example_en,
            pattern_hint = excluded.pattern_hint,
            prompt_cn = excluded.prompt_cn,
            key_vocab_json = excluded.key_vocab_json,
            reference_en = excluded.reference_en",
        params![
            clean.id,
            clean.mode,
            clean.topic,
            clean.difficulty,
            clean.example_en,
            clean.pattern_hint,
            clean.prompt_cn,
            clean.key_vocab_json,
            clean.reference_en,
            now_ms,
        ],
    )?;
    Ok(())
}

/// Delete a writing material by id. Returns `true` when a row was removed.
/// Existing submissions keep their historical `material_id` (no FK / no cascade).
pub fn delete_material(conn: &Connection, id: &str) -> AppResult<bool> {
    let affected = conn.execute(
        "DELETE FROM writing_materials WHERE id = ?1",
        params![id.trim()],
    )?;
    Ok(affected > 0)
}

// ---------------------------------------------------------------------------------------
// Submissions + weaknesses
// ---------------------------------------------------------------------------------------

const SUBMISSION_COLUMNS: &str = "id, submission_type, material_id, title, source_file_name, content, word_count, local_gec_json, ai_feedback_json, overall_band, created_at";

struct NormalizedSubmission {
    id: String,
    submission_type: String,
    material_id: Option<String>,
    title: Option<String>,
    source_file_name: Option<String>,
    content: String,
    word_count: i64,
    local_gec_json: Option<String>,
    ai_feedback_json: Option<String>,
    overall_band: Option<f64>,
    created_at: i64,
}

fn normalize_submission(submission: &WritingSubmissionRecord) -> AppResult<NormalizedSubmission> {
    let id = require_text(&submission.id, MAX_ID_CHARS, "提交记录 id")?;
    let submission_type = match submission.submission_type.trim() {
        "sentence" => "sentence".to_string(),
        "essay" => "essay".to_string(),
        other => {
            return Err(AppError::validation(format!(
                "不支持的提交类型 `{other}`（仅支持 sentence / essay）"
            )))
        }
    };

    let material_id = normalize_opt_text(
        submission.material_id.as_deref(),
        MAX_ID_CHARS,
        "素材 id materialId",
    )?;
    let title = normalize_opt_text(submission.title.as_deref(), 300, "标题 title")?;
    let source_file_name = normalize_opt_text(
        submission.source_file_name.as_deref(),
        255,
        "来源文件名 sourceFileName",
    )?;

    let content_trimmed = submission.content.trim();
    if content_trimmed.is_empty() {
        return Err(AppError::validation("提交的英文正文不能为空"));
    }
    if content_trimmed.chars().count() > 200_000 {
        return Err(AppError::validation(
            "提交的英文正文过长（最多 200000 个字符）",
        ));
    }
    if submission.word_count < 0 {
        return Err(AppError::validation("词数 wordCount 不能为负数"));
    }
    if let Some(band) = submission.overall_band {
        if !band.is_finite() || !(0.0..=9.0).contains(&band) {
            return Err(AppError::validation(format!(
                "分数 overallBand 超出范围（0.0 ~ 9.0）：{band}"
            )));
        }
    }

    let local_gec_json = normalize_opt_text(
        submission.local_gec_json.as_deref(),
        2_000_000,
        "本地纠错结果 localGecJson",
    )?;
    let ai_feedback_json = normalize_opt_text(
        submission.ai_feedback_json.as_deref(),
        4_000_000,
        "AI 批改结果 aiFeedbackJson",
    )?;

    Ok(NormalizedSubmission {
        id,
        submission_type,
        material_id,
        title,
        source_file_name,
        content: content_trimmed.to_string(),
        word_count: submission.word_count,
        local_gec_json,
        ai_feedback_json,
        overall_band: submission.overall_band,
        created_at: submission.created_at,
    })
}

fn row_to_submission(row: &rusqlite::Row<'_>) -> rusqlite::Result<WritingSubmissionRecord> {
    Ok(WritingSubmissionRecord {
        id: row.get(0)?,
        submission_type: row.get(1)?,
        material_id: row.get(2)?,
        title: row.get(3)?,
        source_file_name: row.get(4)?,
        content: row.get(5)?,
        word_count: row.get(6)?,
        local_gec_json: row.get(7)?,
        ai_feedback_json: row.get(8)?,
        overall_band: row.get(9)?,
        created_at: row.get(10)?,
    })
}

/// Atomically persist one writing submission together with its weakness tags.
///
/// The `writing_submissions` row and every `writing_weaknesses` row are written in the
/// same SQLite transaction: any failure (invalid weakness category/label, duplicate
/// submission id, FK/constraint error, ...) rolls back the whole batch so no partial
/// submission or orphan weakness remains.
///
/// Generated weakness ids are `ww_<uuid>`; each weakness inherits
/// `submission.created_at` as its `created_at`. `category` must be `word` or `pattern`
/// and `label` must be non-empty (<= 200 chars).
pub fn insert_submission_atomic(
    conn: &Connection,
    submission: &WritingSubmissionRecord,
    weaknesses: &[NewWritingWeakness],
) -> AppResult<()> {
    let clean = normalize_submission(submission)?;

    let tx = conn.unchecked_transaction()?;

    tx.execute(
        "INSERT INTO writing_submissions
            (id, submission_type, material_id, title, source_file_name, content, word_count,
             local_gec_json, ai_feedback_json, overall_band, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            clean.id,
            clean.submission_type,
            clean.material_id,
            clean.title,
            clean.source_file_name,
            clean.content,
            clean.word_count,
            clean.local_gec_json,
            clean.ai_feedback_json,
            clean.overall_band,
            clean.created_at,
        ],
    )?;

    for weakness in weaknesses {
        // Validated inside the transaction on purpose: an invalid entry in the middle
        // of the list must roll back the submission and all earlier weaknesses.
        let category = validate_weakness_category(&weakness.category)?;
        let label = weakness.label.trim();
        if label.is_empty() {
            return Err(AppError::validation("写作弱点标签 label 不能为空"));
        }
        if label.chars().count() > MAX_WEAKNESS_LABEL_CHARS {
            return Err(AppError::validation(format!(
                "写作弱点标签过长（最多 {MAX_WEAKNESS_LABEL_CHARS} 个字符）"
            )));
        }
        let weakness_id = format!("ww_{}", Uuid::new_v4().simple());
        tx.execute(
            "INSERT INTO writing_weaknesses (id, submission_id, category, label, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![weakness_id, clean.id, category, label, clean.created_at],
        )?;
    }

    tx.commit()?;
    Ok(())
}

/// List recent submissions, newest first (`created_at DESC, rowid DESC`; records
/// created in the same millisecond list the most recently inserted first).
/// `limit == 0` returns an empty list; the limit is capped at 1000 rows.
pub fn list_submissions(
    conn: &Connection,
    limit: usize,
) -> AppResult<Vec<WritingSubmissionRecord>> {
    let cap = limit.min(1000) as i64;
    let sql = format!(
        "SELECT {SUBMISSION_COLUMNS} FROM writing_submissions ORDER BY created_at DESC, rowid DESC LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![cap], row_to_submission)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn row_to_weakness(row: &rusqlite::Row<'_>) -> rusqlite::Result<WritingWeaknessRecord> {
    Ok(WritingWeaknessRecord {
        id: row.get(0)?,
        submission_id: row.get(1)?,
        category: row.get(2)?,
        label: row.get(3)?,
        created_at: row.get(4)?,
    })
}

/// List weakness tags, newest first (`created_at DESC, rowid ASC`; tags created in
/// the same millisecond list in insertion order, i.e. the order authored within a
/// submission). When `since_ms` is `Some(t)`, only rows with `created_at >= t` are
/// returned.
pub fn list_weaknesses(
    conn: &Connection,
    since_ms: Option<i64>,
) -> AppResult<Vec<WritingWeaknessRecord>> {
    let rows = match since_ms {
        Some(since) => {
            let mut stmt = conn.prepare(
                "SELECT id, submission_id, category, label, created_at
                 FROM writing_weaknesses
                 WHERE created_at >= ?1
                 ORDER BY created_at DESC, rowid ASC",
            )?;
            let collected = stmt
                .query_map(params![since], row_to_weakness)?
                .collect::<Result<Vec<_>, _>>()?;
            collected
        }
        None => {
            let mut stmt = conn.prepare(
                "SELECT id, submission_id, category, label, created_at
                 FROM writing_weaknesses
                 ORDER BY created_at DESC, rowid ASC",
            )?;
            let collected = stmt
                .query_map([], row_to_weakness)?
                .collect::<Result<Vec<_>, _>>()?;
            collected
        }
    };
    Ok(rows)
}

// ---------------------------------------------------------------------------------------
// Built-in seed
// ---------------------------------------------------------------------------------------

/// Parse the embedded built-in seed (camelCase `WritingMaterial[]`).
fn parse_builtin_seed() -> AppResult<Vec<WritingMaterial>> {
    let materials: Vec<WritingMaterial> =
        serde_json::from_str(BUILTIN_SEED_JSON).map_err(|err| {
            AppError::coded(
                "WRITING_SEED_INVALID",
                format!("内置写作素材数据格式无效：{err}"),
            )
        })?;
    if materials.is_empty() {
        return Err(AppError::coded(
            "WRITING_SEED_INVALID",
            "内置写作素材数据为空",
        ));
    }
    Ok(materials)
}

/// Seed the 16 bundled writing materials exactly once.
///
/// Behaviour:
/// - If `app_settings.writing_seeded` already exists, returns `Ok(0)` (no-op).
/// - If `writing_materials` is not empty (e.g. user imports happened first), the
///   bundled seed is skipped and `Ok(0)` is returned without writing the marker, so
///   the existing library is never polluted with built-in rows.
/// - Otherwise every embedded record is validated and upserted together with the
///   marker `writing_seeded = "1"` in one transaction. On any error the transaction is
///   rolled back (no materials and no marker are left behind), so the next launch can
///   retry. Returns the number of inserted materials (16 for the bundled data).
pub fn seed_builtin_writing_materials(conn: &Connection) -> AppResult<usize> {
    if crate::db::repo_settings::get_setting(conn, KEY_WRITING_SEEDED)?.is_some() {
        return Ok(0);
    }

    // Only seed an empty library: never inject built-ins over existing materials.
    let existing: i64 = conn.query_row("SELECT COUNT(*) FROM writing_materials", [], |row| {
        row.get(0)
    })?;
    if existing > 0 {
        return Ok(0);
    }

    let materials = parse_builtin_seed()?;
    let now_ms = crate::clock::now_ms().max(1);

    let tx = conn.unchecked_transaction()?;
    for material in &materials {
        upsert_material(&tx, material, now_ms)?;
    }
    crate::db::repo_settings::set_setting(&tx, KEY_WRITING_SEEDED, "1")?;
    tx.commit()?;
    Ok(materials.len())
}
