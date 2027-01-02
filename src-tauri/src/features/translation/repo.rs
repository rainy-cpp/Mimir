//! SQLite persistence for `translation_cache`.

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::AppResult;

#[derive(Debug, Clone)]
pub struct CachedTranslationRow {
    pub source_text: String,
    pub translated_text: String,
    pub direction: String,
    pub provider: String,
}

pub fn get_cached_translation(
    conn: &Connection,
    cache_key: &str,
) -> AppResult<Option<CachedTranslationRow>> {
    let row = conn
        .query_row(
            "SELECT source_text, translated_text, direction, provider
               FROM translation_cache
              WHERE cache_key = ?1",
            params![cache_key],
            |r| {
                Ok(CachedTranslationRow {
                    source_text: r.get(0)?,
                    translated_text: r.get(1)?,
                    direction: r.get(2)?,
                    provider: r.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub fn upsert_cached_translation(
    conn: &Connection,
    cache_key: &str,
    direction: &str,
    source_text: &str,
    translated_text: &str,
    provider: &str,
    now_ms: i64,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO translation_cache
             (cache_key, direction, source_text, translated_text, provider, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(cache_key) DO UPDATE SET
             translated_text = excluded.translated_text,
             provider = excluded.provider,
             created_at = excluded.created_at",
        params![
            cache_key,
            direction,
            source_text,
            translated_text,
            provider,
            now_ms
        ],
    )?;
    Ok(())
}

pub fn count_cached_translations(conn: &Connection) -> AppResult<i64> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM translation_cache", [], |r| r.get(0))?;
    Ok(count)
}

pub fn clear_cached_translations(conn: &Connection) -> AppResult<usize> {
    let deleted = conn.execute("DELETE FROM translation_cache", [])?;
    Ok(deleted)
}
