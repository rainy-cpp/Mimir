//! Voice profile repository (docs/05_TTS_PLUGIN_DESIGN.md, Task T.1).

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{AppError, AppResult};
use crate::models::{AccentType, TtsProviderType, VoiceProfile};

pub const DEFAULT_UK_ID: &str = "edge-uk-sonia";
pub const DEFAULT_AU_ID: &str = "edge-au-natasha";
pub const DEFAULT_US_ID: &str = "edge-us-jenny";

/// The three built-in Edge neural voices, seeded only when the table is empty.
pub fn builtin_profiles() -> Vec<VoiceProfile> {
    vec![
        VoiceProfile {
            id: DEFAULT_UK_ID.to_string(),
            name: "英音女声 · Sonia".to_string(),
            provider_type: TtsProviderType::Edge,
            accent: AccentType::EnGb,
            config_json: r#"{"voice_name":"en-GB-SoniaNeural"}"#.to_string(),
            is_default: true,
        },
        VoiceProfile {
            id: DEFAULT_AU_ID.to_string(),
            name: "澳音女声 · Natasha".to_string(),
            provider_type: TtsProviderType::Edge,
            accent: AccentType::EnAu,
            config_json: r#"{"voice_name":"en-AU-NatashaNeural"}"#.to_string(),
            is_default: false,
        },
        VoiceProfile {
            id: DEFAULT_US_ID.to_string(),
            name: "美音女声 · Jenny".to_string(),
            provider_type: TtsProviderType::Edge,
            accent: AccentType::EnUs,
            config_json: r#"{"voice_name":"en-US-JennyNeural"}"#.to_string(),
            is_default: false,
        },
    ]
}

fn row_to_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<VoiceProfile> {
    let provider_raw: String = row.get(2)?;
    let accent_raw: String = row.get(3)?;
    // Unknown persisted enum values are tolerated (mapped to safe fallbacks)
    // instead of panicking on a hand-edited database.
    let provider_type = TtsProviderType::parse(&provider_raw).unwrap_or(TtsProviderType::System);
    let accent = AccentType::parse(&accent_raw).unwrap_or(AccentType::Other);
    Ok(VoiceProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        provider_type,
        accent,
        config_json: row.get(4)?,
        is_default: row.get::<_, i64>(5)? != 0,
    })
}

const PROFILE_COLUMNS: &str = "id, name, provider_type, accent, config_json, is_default";

pub fn ensure_defaults(conn: &Connection, now_ms: i64) -> AppResult<bool> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM voice_profiles", [], |row| row.get(0))?;
    if count > 0 {
        return Ok(false);
    }
    let tx = conn.unchecked_transaction()?;
    for (index, profile) in builtin_profiles().iter().enumerate() {
        tx.execute(
            "INSERT INTO voice_profiles
                (id, name, provider_type, accent, config_json, is_default, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                profile.id,
                profile.name,
                profile.provider_type.as_str(),
                profile.accent.as_str(),
                profile.config_json,
                if profile.is_default { 1 } else { 0 },
                now_ms + index as i64
            ],
        )?;
    }
    tx.commit()?;
    Ok(true)
}

pub fn list_profiles(conn: &Connection) -> AppResult<Vec<VoiceProfile>> {
    let sql = format!(
        "SELECT {PROFILE_COLUMNS} FROM voice_profiles
         ORDER BY is_default DESC, created_at ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row_to_profile)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_profile(conn: &Connection, id: &str) -> AppResult<Option<VoiceProfile>> {
    let sql = format!("SELECT {PROFILE_COLUMNS} FROM voice_profiles WHERE id = ?1");
    Ok(conn
        .query_row(&sql, params![id], row_to_profile)
        .optional()?)
}

/// Return the unique default profile; falls back to the earliest profile if
/// all rows have `is_default = 0` (e.g. after a hand-edited database).
pub fn find_default_profile(conn: &Connection) -> AppResult<Option<VoiceProfile>> {
    let sql = format!(
        "SELECT {PROFILE_COLUMNS} FROM voice_profiles
         ORDER BY is_default DESC, created_at ASC, id ASC LIMIT 1"
    );
    Ok(conn.query_row(&sql, [], row_to_profile).optional()?)
}

pub fn count_profiles(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM voice_profiles", [], |row| row.get(0))?)
}

/// Insert or update a profile. When `is_default` is true, every other profile
/// is atomically demoted so the database always has at most one default.
pub fn upsert_profile(conn: &Connection, profile: &VoiceProfile, now_ms: i64) -> AppResult<()> {
    if profile.id.trim().is_empty() {
        return Err(AppError::validation("音色 ID 不能为空"));
    }
    if profile.name.trim().is_empty() {
        return Err(AppError::validation("音色名称不能为空"));
    }
    if profile.id.trim() != profile.id {
        return Err(AppError::validation("音色 ID 不能包含首尾空白"));
    }
    let tx = conn.unchecked_transaction()?;
    if profile.is_default {
        tx.execute(
            "UPDATE voice_profiles SET is_default = 0 WHERE id <> ?1",
            params![profile.id],
        )?;
    }
    tx.execute(
        "INSERT INTO voice_profiles
            (id, name, provider_type, accent, config_json, is_default, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            provider_type = excluded.provider_type,
            accent = excluded.accent,
            config_json = excluded.config_json,
            is_default = excluded.is_default",
        params![
            profile.id,
            profile.name.trim(),
            profile.provider_type.as_str(),
            profile.accent.as_str(),
            profile.config_json,
            if profile.is_default { 1 } else { 0 },
            now_ms
        ],
    )?;
    tx.commit()?;
    Ok(())
}

/// Delete a profile. If it was the default, the earliest remaining profile is
/// promoted atomically. Returns `false` if no profile with that ID exists.
pub fn delete_profile(conn: &Connection, id: &str) -> AppResult<bool> {
    let existing = get_profile(conn, id)?;
    let Some(existing) = existing else {
        return Ok(false);
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM voice_profiles WHERE id = ?1", params![id])?;
    if existing.is_default {
        tx.execute(
            "UPDATE voice_profiles SET is_default = 1
              WHERE id = (SELECT id FROM voice_profiles ORDER BY created_at ASC, id ASC LIMIT 1)",
            [],
        )?;
    }
    tx.commit()?;
    Ok(true)
}
