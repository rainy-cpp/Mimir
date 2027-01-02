//! LLM profile + custom prompt persistence (v1.3, docs/06_ai.md §2.1).
//!
//! Profiles are stored locally in SQLite; API keys never leave the device except in
//! the outbound request to the user-configured `base_url`. Invariants maintained here:
//! - `is_default` is unique: at most one profile has `is_default = 1`.
//! - Whenever at least one profile exists, exactly one of them is the default.
//!   The first saved profile becomes the default automatically; deleting the default
//!   promotes the earliest remaining profile (`created_at ASC, id ASC`).

use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::LlmProfile;

const MAX_ID_CHARS: usize = 128;
const MAX_NAME_CHARS: usize = 120;
const MAX_URL_CHARS: usize = 512;
const MAX_MODEL_CHARS: usize = 120;
const MAX_API_KEY_CHARS: usize = 4_096;
const MAX_PROMPT_CHARS: usize = 20_000;

const PROFILE_COLUMNS: &str =
    "id, name, base_url, api_key, model_name, essay_prompt, sentence_prompt, is_default, created_at";

// ---------------------------------------------------------------------------------------
// Validation / normalization
// ---------------------------------------------------------------------------------------

fn validate_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("LLM 配置名称 name 不能为空"));
    }
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(AppError::validation(format!(
            "LLM 配置名称过长（最多 {MAX_NAME_CHARS} 个字符）"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validate an OpenAI-compatible base URL: must be `http://` or `https://` with a
/// non-empty host, no whitespace/control characters, and at most 512 chars. The
/// trailing path / version prefix is preserved exactly as entered (trimmed).
fn validate_base_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("Base URL 不能为空"));
    }
    if trimmed.chars().count() > MAX_URL_CHARS {
        return Err(AppError::validation(format!(
            "Base URL 过长（最多 {MAX_URL_CHARS} 个字符）"
        )));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::validation(
            "Base URL 不能包含空白或控制字符（示例：https://api.deepseek.com/v1）",
        ));
    }
    let rest = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else {
        return Err(AppError::validation(
            "Base URL 必须以 http:// 或 https:// 开头（示例：https://api.deepseek.com/v1）",
        ));
    };

    // Authority = everything before the first '/', '?' or '#'.
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest.get(..authority_end).unwrap_or("").trim();
    if authority.is_empty() {
        return Err(AppError::validation(
            "Base URL 缺少主机名（示例：https://api.deepseek.com/v1）",
        ));
    }
    // Drop optional userinfo (`user:pass@host`), then extract the host.
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        // IPv6 literal: `[::1]` or `[::1]:8080`.
        match bracketed.split_once(']') {
            Some((host, _)) => host,
            None => return Err(AppError::validation("Base URL 的 IPv6 主机格式无效")),
        }
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') && host.len() == 1 {
        return Err(AppError::validation(format!(
            "Base URL 主机名无效：`{trimmed}`"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_model_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("模型名称 modelName 不能为空"));
    }
    if trimmed.chars().count() > MAX_MODEL_CHARS {
        return Err(AppError::validation(format!(
            "模型名称过长（最多 {MAX_MODEL_CHARS} 个字符）"
        )));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(AppError::validation("模型名称不能包含控制字符"));
    }
    Ok(trimmed.to_string())
}

fn validate_api_key(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_API_KEY_CHARS {
        return Err(AppError::validation(format!(
            "API Key 过长（最多 {MAX_API_KEY_CHARS} 个字符）"
        )));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(AppError::validation("API Key 不能包含换行或控制字符"));
    }
    // Empty key is allowed for local/self-hosted OpenAI-compatible endpoints.
    Ok(trimmed.to_string())
}

fn validate_opt_prompt(raw: Option<&str>, field: &str) -> AppResult<Option<String>> {
    match raw {
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.chars().count() > MAX_PROMPT_CHARS {
                return Err(AppError::validation(format!(
                    "{field} 过长（最多 {MAX_PROMPT_CHARS} 个字符）"
                )));
            }
            Ok(Some(trimmed.to_string()))
        }
        None => Ok(None),
    }
}

struct NormalizedProfile {
    id: String,
    name: String,
    base_url: String,
    api_key: String,
    model_name: String,
    essay_prompt: Option<String>,
    sentence_prompt: Option<String>,
    requested_default: bool,
    created_at: i64,
}

fn resolve_created_at(profile: &LlmProfile, now_ms: i64) -> i64 {
    if profile.created_at > 0 {
        profile.created_at
    } else if now_ms > 0 {
        now_ms
    } else {
        1
    }
}

fn normalize_profile(profile: &LlmProfile, now_ms: i64) -> AppResult<NormalizedProfile> {
    let raw_id = profile.id.trim();
    if raw_id.chars().count() > MAX_ID_CHARS {
        return Err(AppError::validation(format!(
            "LLM 配置 id 过长（最多 {MAX_ID_CHARS} 个字符）"
        )));
    }
    let id = if raw_id.is_empty() {
        format!("llm_{}", Uuid::new_v4().simple())
    } else {
        raw_id.to_string()
    };
    let name = validate_name(&profile.name)?;
    let base_url = validate_base_url(&profile.base_url)?;
    let api_key = validate_api_key(&profile.api_key)?;
    let model_name = validate_model_name(&profile.model_name)?;
    let essay_prompt = validate_opt_prompt(profile.essay_prompt.as_deref(), "作文批改 Prompt")?;
    let sentence_prompt =
        validate_opt_prompt(profile.sentence_prompt.as_deref(), "单句点评 Prompt")?;

    Ok(NormalizedProfile {
        id,
        name,
        base_url,
        api_key,
        model_name,
        essay_prompt,
        sentence_prompt,
        requested_default: profile.is_default,
        created_at: resolve_created_at(profile, now_ms),
    })
}

fn row_to_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<LlmProfile> {
    let is_default: i64 = row.get(7)?;
    Ok(LlmProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        base_url: row.get(2)?,
        api_key: row.get(3)?,
        model_name: row.get(4)?,
        essay_prompt: row.get(5)?,
        sentence_prompt: row.get(6)?,
        is_default: is_default != 0,
        created_at: row.get(8)?,
    })
}

// ---------------------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------------------

/// List all LLM profiles. The default profile comes first, then profiles in creation
/// order (`is_default DESC, created_at ASC, id ASC`).
pub fn list_profiles(conn: &Connection) -> AppResult<Vec<LlmProfile>> {
    let sql = format!(
        "SELECT {PROFILE_COLUMNS} FROM llm_profiles ORDER BY is_default DESC, created_at ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], row_to_profile)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Fetch one profile by id (trimmed); `None` when missing or the id is blank.
pub fn get_profile(conn: &Connection, id: &str) -> AppResult<Option<LlmProfile>> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(None);
    }
    let sql = format!("SELECT {PROFILE_COLUMNS} FROM llm_profiles WHERE id = ?1");
    let profile = conn
        .query_row(&sql, params![lookup], row_to_profile)
        .optional()?;
    Ok(profile)
}

/// Find the current default profile (`is_default = 1`), earliest-created first if a
/// legacy/corrupt database ever contains duplicates. `None` when no profile exists.
pub fn find_default_profile(conn: &Connection) -> AppResult<Option<LlmProfile>> {
    let sql = format!(
        "SELECT {PROFILE_COLUMNS} FROM llm_profiles WHERE is_default = 1 ORDER BY created_at ASC, id ASC LIMIT 1"
    );
    let profile = conn.query_row(&sql, [], row_to_profile).optional()?;
    Ok(profile)
}

/// Insert or update an LLM profile and return its id.
///
/// - Blank `id` -> a fresh `llm_<uuid>` id is generated.
/// - `created_at <= 0` -> `now_ms` (or `1` if `now_ms` is also non-positive).
/// - Validation: non-empty `name`, `base_url` starting with `http://` / `https://`
///   and containing a host, non-empty `model_name`, no control characters in the key.
///   `api_key` may be empty for local OpenAI-compatible servers; prompts that are
///   blank after trimming are stored as `NULL`.
/// - Default handling inside the same transaction:
///   * `is_default = true` -> every other profile is set to non-default, this one is
///     stored as the unique default.
///   * `is_default = false` -> if another profile is already the default, it stays the
///     default. If no other default exists (first profile, or this profile is the
///     current default), this profile is stored as the default so that a non-empty
///     table always keeps exactly one default.
pub fn upsert_profile(conn: &Connection, profile: &LlmProfile, now_ms: i64) -> AppResult<String> {
    let clean = normalize_profile(profile, now_ms)?;

    let tx = conn.unchecked_transaction()?;

    // Is there already a *different* default profile? If not, this profile must be the
    // default to preserve the "exactly one default whenever profiles exist" invariant.
    let other_default: i64 = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM llm_profiles WHERE is_default = 1 AND id <> ?1)",
        params![clean.id],
        |row| row.get(0),
    )?;
    let make_default = clean.requested_default || other_default == 0;

    if make_default {
        // Clear the flag from every other profile before writing this one.
        tx.execute(
            "UPDATE llm_profiles SET is_default = 0 WHERE id <> ?1 AND is_default <> 0",
            params![clean.id],
        )?;
    }

    tx.execute(
        "INSERT INTO llm_profiles
            (id, name, base_url, api_key, model_name, essay_prompt, sentence_prompt, is_default, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            base_url = excluded.base_url,
            api_key = excluded.api_key,
            model_name = excluded.model_name,
            essay_prompt = excluded.essay_prompt,
            sentence_prompt = excluded.sentence_prompt,
            is_default = excluded.is_default,
            created_at = excluded.created_at",
        params![
            clean.id,
            clean.name,
            clean.base_url,
            clean.api_key,
            clean.model_name,
            clean.essay_prompt,
            clean.sentence_prompt,
            i64::from(make_default),
            clean.created_at,
        ],
    )?;

    tx.commit()?;
    Ok(clean.id)
}

/// Delete an LLM profile by id. Returns `true` when a row was removed.
///
/// If the deleted profile was the default and other profiles remain, the earliest
/// remaining profile (`created_at ASC, id ASC`) is promoted to default in the same
/// transaction. If no profiles remain there is simply no default.
pub fn delete_profile(conn: &Connection, id: &str) -> AppResult<bool> {
    let lookup = id.trim();
    if lookup.is_empty() {
        return Ok(false);
    }
    let tx = conn.unchecked_transaction()?;
    let affected = tx.execute("DELETE FROM llm_profiles WHERE id = ?1", params![lookup])?;
    if affected == 0 {
        tx.commit()?;
        return Ok(false);
    }

    let default_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM llm_profiles WHERE is_default = 1",
        [],
        |row| row.get(0),
    )?;
    if default_count == 0 {
        let next_id: Option<String> = tx
            .query_row(
                "SELECT id FROM llm_profiles ORDER BY created_at ASC, id ASC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(next_id) = next_id {
            tx.execute(
                "UPDATE llm_profiles SET is_default = 1 WHERE id = ?1",
                params![next_id],
            )?;
        }
    }
    tx.commit()?;
    Ok(true)
}
