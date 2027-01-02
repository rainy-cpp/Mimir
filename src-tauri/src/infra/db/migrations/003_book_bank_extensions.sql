-- Mimir 2.0.1 Book Bank Extensions (v3): IELTS Writing Exam Tasks & Speaking Test Sets

CREATE TABLE IF NOT EXISTS book_writing_tasks (
    id          TEXT PRIMARY KEY,
    book_id     TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    unit_label  TEXT NOT NULL,
    task_type   TEXT NOT NULL,
    title       TEXT NOT NULL,
    prompt_md   TEXT NOT NULL,
    image_path  TEXT,
    sample_md   TEXT,
    notes_md    TEXT,
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_book_writing_tasks_book
    ON book_writing_tasks(book_id, created_at);

CREATE TABLE IF NOT EXISTS book_speaking_sets (
    id              TEXT PRIMARY KEY,
    book_id         TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    unit_label      TEXT NOT NULL,
    title           TEXT NOT NULL,
    part1_json      TEXT NOT NULL,
    part2_cue_card  TEXT,
    part3_json      TEXT NOT NULL,
    created_at      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_book_speaking_sets_book
    ON book_speaking_sets(book_id, created_at);
