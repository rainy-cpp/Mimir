-- Mimir v8: Paraphrase Vault (Reading <-> FSRS <-> Writing)
CREATE TABLE IF NOT EXISTS paraphrase_pairs (
    id          TEXT PRIMARY KEY,
    source_expr TEXT NOT NULL,
    target_expr TEXT NOT NULL,
    passage_id  TEXT,
    note        TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);

CREATE INDEX IF NOT EXISTS idx_paraphrase_updated
    ON paraphrase_pairs(updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_paraphrase_passage
    ON paraphrase_pairs(passage_id);
