-- Mimir 2.0+ Sentence Patterns & Long-Sentence Syntax Analysis (PRAGMA user_version = 5)

-- 1. 句式练习题库（支持导入 100 组或更多 Markdown 手册）
CREATE TABLE IF NOT EXISTS sentence_patterns (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    sync_id           TEXT NOT NULL UNIQUE,
    source_name       TEXT NOT NULL DEFAULT '',
    category          TEXT NOT NULL,               -- 听力 | 口语 | 作文
    sub_category      TEXT NOT NULL DEFAULT '',    -- 场景/小类
    seq_no            INTEGER NOT NULL DEFAULT 0,
    pattern_en        TEXT NOT NULL,
    pattern_zh        TEXT NOT NULL DEFAULT '',
    example_en        TEXT NOT NULL DEFAULT '',
    prompt_zh         TEXT NOT NULL,
    answer_en         TEXT NOT NULL,
    practice_cnt      INTEGER NOT NULL DEFAULT 0,
    last_input        TEXT,
    last_practiced_at INTEGER,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    deleted_at        INTEGER
);

CREATE INDEX IF NOT EXISTS idx_sp_cat ON sentence_patterns(category, sub_category, seq_no);

-- 2. 长难句「句式分析」库（来自阅读划线、单句练习收藏或手动粘贴）
CREATE TABLE IF NOT EXISTS analyzed_sentences (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    sync_id            TEXT NOT NULL UNIQUE,
    sentence_hash      TEXT NOT NULL UNIQUE,       -- sha256(归一化英文句)，防重复与缓存复用
    sentence_en        TEXT NOT NULL,
    source_label       TEXT NOT NULL DEFAULT '',
    source_material_id INTEGER,
    engine_kind        TEXT NOT NULL,              -- local_ud | ai_cache | local_rule
    chunks_json        TEXT NOT NULL,              -- Vec<SentenceChunk> JSON
    translation_zh     TEXT NOT NULL DEFAULT '',
    note_zh            TEXT NOT NULL DEFAULT '',
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    deleted_at         INTEGER
);

CREATE INDEX IF NOT EXISTS idx_as_created ON analyzed_sentences(created_at DESC);
