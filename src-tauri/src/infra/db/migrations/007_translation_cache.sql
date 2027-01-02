-- Mimir local/AI translation permanent cache (PRAGMA user_version = 7)
CREATE TABLE IF NOT EXISTS translation_cache (
    cache_key       TEXT PRIMARY KEY,
    direction       TEXT NOT NULL,
    source_text     TEXT NOT NULL,
    translated_text TEXT NOT NULL,
    provider        TEXT NOT NULL,
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_translation_cache_dir
    ON translation_cache(direction, created_at DESC);
