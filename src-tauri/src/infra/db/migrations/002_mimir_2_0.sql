-- Mimir 2.0 schema migration (PRAGMA user_version = 2).
-- Adds books, listening intensive queue, reading studio + independent annotations,
-- vocab notebook, scratchpad notes, mock exam sessions/answers, and local-only
-- telemetry events.

CREATE TABLE IF NOT EXISTS books (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    cover_path TEXT,
    source_type TEXT NOT NULL DEFAULT 'markdown_folder',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS intensive_queue (
    id TEXT PRIMARY KEY,
    material_id TEXT NOT NULL,
    sentence_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    created_at INTEGER NOT NULL,
    FOREIGN KEY (material_id) REFERENCES materials(id) ON DELETE CASCADE,
    FOREIGN KEY (sentence_id) REFERENCES sentences(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS reading_passages (
    id TEXT PRIMARY KEY,
    book_id TEXT,
    unit_label TEXT,
    title TEXT NOT NULL,
    content_md TEXT NOT NULL,
    word_count INTEGER NOT NULL DEFAULT 0,
    time_limit_sec INTEGER NOT NULL DEFAULT 1200,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS reading_questions (
    id TEXT PRIMARY KEY,
    passage_id TEXT NOT NULL,
    seq_index INTEGER NOT NULL,
    question_type TEXT NOT NULL,
    prompt_md TEXT NOT NULL,
    options_json TEXT,
    answer_json TEXT NOT NULL,
    explanation_md TEXT,
    FOREIGN KEY (passage_id) REFERENCES reading_passages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS reading_attempts (
    id TEXT PRIMARY KEY,
    passage_id TEXT NOT NULL,
    answers_json TEXT NOT NULL,
    score REAL NOT NULL,
    correct_count INTEGER NOT NULL,
    total_count INTEGER NOT NULL,
    elapsed_sec INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    FOREIGN KEY (passage_id) REFERENCES reading_passages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS reading_annotations (
    id TEXT PRIMARY KEY,
    passage_id TEXT NOT NULL,
    paragraph_key TEXT NOT NULL,
    start_offset INTEGER NOT NULL,
    end_offset INTEGER NOT NULL,
    highlight_color TEXT NOT NULL DEFAULT 'yellow',
    note_md TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (passage_id) REFERENCES reading_passages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS vocab_words (
    id TEXT PRIMARY KEY,
    word TEXT NOT NULL UNIQUE,
    phonetic TEXT NOT NULL DEFAULT '',
    meaning_snapshot TEXT NOT NULL DEFAULT '',
    context_sentence TEXT,
    source_module TEXT NOT NULL DEFAULT 'global',
    source_ref_id TEXT,
    tags_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS scratchpad_notes (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    content_md TEXT NOT NULL DEFAULT '',
    scope_type TEXT NOT NULL DEFAULT 'global',
    scope_ref_id TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mock_sessions (
    id TEXT PRIMARY KEY,
    book_id TEXT,
    title TEXT NOT NULL,
    config_snapshot_json TEXT NOT NULL,
    is_strict INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'in_progress',
    end_reason TEXT,
    started_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER,
    duration_limit_sec INTEGER NOT NULL,
    objective_score REAL,
    estimated_band REAL,
    writing_grade_status TEXT NOT NULL DEFAULT 'none',
    writing_feedback_json TEXT,
    draft_json TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mock_answers (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    section TEXT NOT NULL,
    question_key TEXT NOT NULL,
    question_type TEXT NOT NULL,
    user_answer_json TEXT NOT NULL,
    expected_answer_json TEXT,
    is_correct INTEGER,
    elapsed_sec INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES mock_sessions(id) ON DELETE CASCADE
);

-- Local-only telemetry events (strictly excluded from WebDAV sync snapshots).
CREATE TABLE IF NOT EXISTS telemetry_events (
    id TEXT PRIMARY KEY,
    event_type TEXT NOT NULL,
    module TEXT NOT NULL,
    topic_or_key TEXT NOT NULL,
    payload_json TEXT NOT NULL DEFAULT '{}',
    duration_ms INTEGER NOT NULL DEFAULT 0,
    is_correct INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_books_created ON books(created_at);
CREATE UNIQUE INDEX IF NOT EXISTS idx_intensive_queue_unique ON intensive_queue(material_id, sentence_id);
CREATE INDEX IF NOT EXISTS idx_intensive_queue_status ON intensive_queue(material_id, status);
CREATE INDEX IF NOT EXISTS idx_reading_passages_book ON reading_passages(book_id, unit_label);
CREATE INDEX IF NOT EXISTS idx_reading_questions_passage ON reading_questions(passage_id, seq_index);
CREATE INDEX IF NOT EXISTS idx_reading_attempts_passage ON reading_attempts(passage_id, created_at);
CREATE INDEX IF NOT EXISTS idx_reading_annotations_passage ON reading_annotations(passage_id, paragraph_key, start_offset);
CREATE INDEX IF NOT EXISTS idx_vocab_words_updated ON vocab_words(updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_scratchpad_scope ON scratchpad_notes(scope_type, scope_ref_id, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_mock_sessions_status ON mock_sessions(status, started_at_ms DESC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_mock_answers_unique ON mock_answers(session_id, section, question_key);
CREATE INDEX IF NOT EXISTS idx_telemetry_events_type_time ON telemetry_events(event_type, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_telemetry_events_module ON telemetry_events(module, created_at DESC);
