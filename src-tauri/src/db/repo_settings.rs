//! Key/value settings persisted in `app_settings` (sync config, device ID, etc.).

use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::error::AppResult;

pub const KEY_WEBDAV_CONFIG: &str = "webdav_config";
pub const KEY_YOUDAO_CONFIG: &str = "youdao_config";
pub const KEY_LAST_SYNC_AT: &str = "last_sync_at";
pub const KEY_DEVICE_ID: &str = "device_id";
pub const KEY_DEMO_SEEDED: &str = "demo_seeded";
/// Which generation of bundled demo audio/SRT has been applied to existing
/// demo materials (v1.1 natural-speed refresh marker, e.g. `natural-1.1.0`).
pub const KEY_DEMO_MEDIA_VERSION: &str = "demo_media_version";
/// Highest bundled demo **catalog** generation whose new entries have been
/// processed on this device (v1.2: `2` includes the garden set). Missing on
/// pre-v1.2 libraries, which are treated as having seen catalog `1` once
/// `demo_seeded=1`.
pub const KEY_DEMO_CATALOG_VERSION: &str = "demo_catalog_version";
/// Marker indicating the 22 built-in IELTS vocabulary chapter stories have been seeded once.
pub const KEY_IELTS_VOCAB_22_SEEDED: &str = "ielts_vocab_22_seeded";
/// Marker indicating the 100 built-in IELTS sentence patterns have been seeded once.
pub const KEY_IELTS_PATTERNS_100_SEEDED: &str = "ielts_patterns_100_seeded";
/// User study planner preferences (intensity preset, budget, caps, vacation pause).
pub const KEY_STUDY_PREFERENCES: &str = "study_preferences";
/// Personal EWMA velocity profile (`sec_per_card`, `min_per_intensive_sentence`, `min_per_reading_passage`).
pub const KEY_STUDY_VELOCITY: &str = "study_velocity";
/// JSON array of `"YYYY-MM-DD"` local calendar dates covered by user vacation/pause protection.
pub const KEY_VACATION_DATES: &str = "vacation_dates";
/// Selection/sentence translation engine preference (`auto` | `local` | `ai` | `youdao`).
pub const KEY_TRANSLATION_MODE: &str = "translation_mode";

pub fn get_setting(conn: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn delete_setting(conn: &Connection, key: &str) -> AppResult<()> {
    conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
    Ok(())
}

/// Stable anonymous device ID used to annotate sync snapshots.
pub fn get_or_create_device_id(conn: &Connection) -> AppResult<String> {
    if let Some(existing) = get_setting(conn, KEY_DEVICE_ID)? {
        if !existing.trim().is_empty() {
            return Ok(existing);
        }
    }
    let id = format!("device_{}", Uuid::new_v4().simple());
    set_setting(conn, KEY_DEVICE_ID, &id)?;
    Ok(id)
}
