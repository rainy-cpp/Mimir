-- Mimir 2.0 Dual-Mode Vocabulary Study (PRAGMA user_version = 4):
-- Context Reading passages + deduplicated target vocabulary items.

-- 1. 背单词短文主表
CREATE TABLE IF NOT EXISTS vocab_passages (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    title           TEXT NOT NULL,
    chapter         TEXT NOT NULL DEFAULT '',
    highlight_mode  TEXT NOT NULL DEFAULT 'double_equals',
    raw_md          TEXT NOT NULL,
    target_count    INTEGER NOT NULL DEFAULT 0,
    last_studied_at INTEGER,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

-- 2. 短文提取出的目标高亮词表（同篇去重，支持词形变化与标熟跳过）
CREATE TABLE IF NOT EXISTS vocab_passage_targets (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    passage_id       INTEGER NOT NULL REFERENCES vocab_passages(id) ON DELETE CASCADE,
    vocab_word_id    TEXT REFERENCES vocab_words(id) ON DELETE SET NULL,
    target_key       TEXT NOT NULL,
    surface          TEXT NOT NULL,
    lemma            TEXT,
    context_sentence TEXT NOT NULL,
    cloze_sentence   TEXT NOT NULL,
    phonetic         TEXT NOT NULL DEFAULT '',
    meaning_snapshot TEXT NOT NULL DEFAULT '',
    occurrence_count INTEGER NOT NULL DEFAULT 1,
    sort_order       INTEGER NOT NULL DEFAULT 0,
    is_mastered      INTEGER NOT NULL DEFAULT 0,
    last_grade       TEXT,
    UNIQUE(passage_id, target_key)
);

CREATE INDEX IF NOT EXISTS idx_vp_chapter ON vocab_passages(chapter);
CREATE INDEX IF NOT EXISTS idx_vpt_passage ON vocab_passage_targets(passage_id, sort_order);
CREATE INDEX IF NOT EXISTS idx_vpt_mastered ON vocab_passage_targets(passage_id, is_mastered);
