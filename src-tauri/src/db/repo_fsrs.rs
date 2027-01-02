//! FSRS card and review-log persistence.

use rusqlite::{params, Connection, OptionalExtension};

use crate::core::fsrs_engine::{FsrsCard, FsrsState};
use crate::error::{AppError, AppResult};
use crate::models::ReviewCardDTO;

/// Persisted FSRS card. Mirrors `fsrs_cards` plus context/error metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct CardRecord {
    pub id: String,
    pub module_type: String,
    pub word: String,
    pub context_sentence_id: Option<String>,
    pub error_type: Option<String>,
    pub stability: f64,
    pub difficulty: f64,
    pub elapsed_days: i64,
    pub scheduled_days: i64,
    pub reps: i64,
    pub lapses: i64,
    pub state: FsrsState,
    pub due_at: i64,
    pub last_review_at: Option<i64>,
}

impl CardRecord {
    pub fn fsrs_card(&self) -> FsrsCard {
        FsrsCard {
            stability: self.stability,
            difficulty: self.difficulty,
            elapsed_days: self.elapsed_days,
            scheduled_days: self.scheduled_days,
            reps: self.reps,
            lapses: self.lapses,
            state: self.state,
            due_at: self.due_at,
            last_review_at: self.last_review_at,
        }
    }

    pub fn apply_fsrs(&mut self, card: FsrsCard) {
        self.stability = card.stability;
        self.difficulty = card.difficulty;
        self.elapsed_days = card.elapsed_days;
        self.scheduled_days = card.scheduled_days;
        self.reps = card.reps;
        self.lapses = card.lapses;
        self.state = card.state;
        self.due_at = card.due_at;
        self.last_review_at = card.last_review_at;
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<CardRecord> {
    let state_raw: i64 = row.get(11)?;
    // Unknown values cannot be represented as `FsrsState`; reading defensively
    // keeps a corrupted row from panicking. The scheduler always writes valid states.
    let state = FsrsState::from_i64(state_raw).unwrap_or(FsrsState::New);
    Ok(CardRecord {
        id: row.get(0)?,
        module_type: row.get(1)?,
        word: row.get(2)?,
        context_sentence_id: row.get(3)?,
        error_type: row.get(4)?,
        stability: row.get(5)?,
        difficulty: row.get(6)?,
        elapsed_days: row.get(7)?,
        scheduled_days: row.get(8)?,
        reps: row.get(9)?,
        lapses: row.get(10)?,
        state,
        due_at: row.get(12)?,
        last_review_at: row.get(13)?,
    })
}

const CARD_COLUMNS: &str = "id, module_type, word, context_sentence_id, error_type, stability, \
    difficulty, elapsed_days, scheduled_days, reps, lapses, state, due_at, last_review_at";

pub fn find_card_by_word(
    conn: &Connection,
    module_type: &str,
    word: &str,
) -> AppResult<Option<CardRecord>> {
    let sql = format!("SELECT {CARD_COLUMNS} FROM fsrs_cards WHERE module_type = ?1 AND word = ?2");
    Ok(conn
        .query_row(&sql, params![module_type, word], row_to_record)
        .optional()?)
}

pub fn find_card_by_id(conn: &Connection, card_id: &str) -> AppResult<Option<CardRecord>> {
    let sql = format!("SELECT {CARD_COLUMNS} FROM fsrs_cards WHERE id = ?1");
    Ok(conn
        .query_row(&sql, params![card_id], row_to_record)
        .optional()?)
}

pub fn list_all_cards(conn: &Connection) -> AppResult<Vec<CardRecord>> {
    let sql = format!("SELECT {CARD_COLUMNS} FROM fsrs_cards ORDER BY due_at ASC, id ASC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row_to_record)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Insert a new due-now card. Returns `false` when the deterministic ID or the
/// `(module_type, word)` unique index already exists.
pub fn insert_new_card(
    conn: &Connection,
    card_id: &str,
    word: &str,
    sentence_id: &str,
    error_type: Option<&str>,
    now_ms: i64,
) -> AppResult<bool> {
    let affected = conn.execute(
        "INSERT OR IGNORE INTO fsrs_cards
            (id, module_type, word, context_sentence_id, error_type,
             stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
             state, due_at, last_review_at)
         VALUES (?1, 'listening', ?2, ?3, ?4, 0, 0, 0, 0, 0, 0, 0, ?5, NULL)",
        params![card_id, word, sentence_id, error_type, now_ms],
    )?;
    Ok(affected > 0)
}

/// Fill missing context for a card already in the notebook without resetting
/// its FSRS state.
pub fn set_context_if_missing(
    conn: &Connection,
    card_id: &str,
    sentence_id: &str,
    error_type: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "UPDATE fsrs_cards
            SET context_sentence_id = ?2,
                error_type = COALESCE(error_type, ?3)
          WHERE id = ?1 AND context_sentence_id IS NULL",
        params![card_id, sentence_id, error_type],
    )?;
    Ok(())
}

pub fn update_card_state(conn: &Connection, card_id: &str, card: &FsrsCard) -> AppResult<()> {
    let affected = conn.execute(
        "UPDATE fsrs_cards
            SET stability = ?2, difficulty = ?3, elapsed_days = ?4,
                scheduled_days = ?5, reps = ?6, lapses = ?7, state = ?8,
                due_at = ?9, last_review_at = ?10
          WHERE id = ?1",
        params![
            card_id,
            card.stability,
            card.difficulty,
            card.elapsed_days,
            card.scheduled_days,
            card.reps,
            card.lapses,
            card.state.as_i64(),
            card.due_at,
            card.last_review_at
        ],
    )?;
    if affected == 0 {
        return Err(AppError::not_found(format!("卡片 `{card_id}` 不存在")));
    }
    Ok(())
}

/// Insert a new dual-track review card (`item_type`: `'word' | 'sentence'`).
/// Returns `false` when the deterministic ID or `(module_type, word)` already exists.
#[allow(clippy::too_many_arguments)]
pub fn insert_review_item(
    conn: &Connection,
    card_id: &str,
    module_type: &str,
    item_type: &str,
    word: &str,
    context_sentence_text: Option<&str>,
    translation: Option<&str>,
    note: Option<&str>,
    source_audio_path: Option<&str>,
    error_type: Option<&str>,
    now_ms: i64,
) -> AppResult<bool> {
    insert_review_item_with_context(
        conn,
        card_id,
        module_type,
        item_type,
        word,
        context_sentence_text,
        translation,
        note,
        source_audio_path,
        error_type,
        None,
        None,
        None,
        now_ms,
    )
}

/// Extended review-item insert that also persists the source sentence id and
/// book/unit ownership (used by blind-listening sentence cards so the review
/// queue can play the original audio slice and filter by book).
#[allow(clippy::too_many_arguments)]
pub fn insert_review_item_with_context(
    conn: &Connection,
    card_id: &str,
    module_type: &str,
    item_type: &str,
    word: &str,
    context_sentence_text: Option<&str>,
    translation: Option<&str>,
    note: Option<&str>,
    source_audio_path: Option<&str>,
    error_type: Option<&str>,
    context_sentence_id: Option<&str>,
    book_id: Option<&str>,
    unit_label: Option<&str>,
    now_ms: i64,
) -> AppResult<bool> {
    let affected = conn.execute(
        "INSERT OR IGNORE INTO fsrs_cards
            (id, module_type, item_type, word, context_sentence_text, error_type,
             translation, note, source_audio_path, context_sentence_id,
             book_id, unit_label,
             stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
             state, due_at, last_review_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                 0, 0, 0, 0, 0, 0, 0, ?13, NULL)",
        params![
            card_id,
            module_type,
            item_type,
            word,
            context_sentence_text,
            error_type,
            translation,
            note,
            source_audio_path,
            context_sentence_id,
            book_id,
            unit_label,
            now_ms
        ],
    )?;
    Ok(affected > 0)
}

/// Fill optional metadata on an existing card without resetting its FSRS state.
pub fn enrich_card_metadata(
    conn: &Connection,
    card_id: &str,
    context_sentence_text: Option<&str>,
    translation: Option<&str>,
    note: Option<&str>,
    source_audio_path: Option<&str>,
) -> AppResult<()> {
    enrich_card_context_meta(
        conn,
        card_id,
        context_sentence_text,
        translation,
        note,
        source_audio_path,
        None,
        None,
        None,
    )
}

/// Extended metadata backfill that also fills missing sentence/book ownership
/// without touching scheduling state or overwriting existing non-empty values.
#[allow(clippy::too_many_arguments)]
pub fn enrich_card_context_meta(
    conn: &Connection,
    card_id: &str,
    context_sentence_text: Option<&str>,
    translation: Option<&str>,
    note: Option<&str>,
    source_audio_path: Option<&str>,
    context_sentence_id: Option<&str>,
    book_id: Option<&str>,
    unit_label: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "UPDATE fsrs_cards
            SET context_sentence_text = COALESCE(NULLIF(context_sentence_text, ''), ?2),
                translation = COALESCE(NULLIF(translation, ''), ?3),
                note = COALESCE(NULLIF(note, ''), ?4),
                source_audio_path = COALESCE(NULLIF(source_audio_path, ''), ?5),
                context_sentence_id = COALESCE(context_sentence_id, ?6),
                book_id = COALESCE(NULLIF(book_id, ''), ?7),
                unit_label = COALESCE(NULLIF(unit_label, ''), ?8)
          WHERE id = ?1",
        params![
            card_id,
            context_sentence_text,
            translation,
            note,
            source_audio_path,
            context_sentence_id,
            book_id,
            unit_label
        ],
    )?;
    Ok(())
}

pub fn delete_review_card(conn: &Connection, card_id: &str) -> AppResult<bool> {
    let affected = conn.execute("DELETE FROM fsrs_cards WHERE id = ?1", params![card_id])?;
    Ok(affected > 0)
}

fn row_to_review_dto(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewCardDTO> {
    let audio_path: Option<String> = row.get(10)?;
    let sentence_text: Option<String> = row.get(7)?;
    let translation: Option<String> = row.get(4)?;
    let note: Option<String> = row.get(5)?;
    Ok(ReviewCardDTO {
        card_id: row.get(0)?,
        word: row.get(1)?,
        error_type: row.get(2)?,
        item_type: row.get(3)?,
        translation: translation.filter(|s| !s.trim().is_empty()),
        note: note.filter(|s| !s.trim().is_empty()),
        due_at: row.get(6)?,
        sentence_text: sentence_text.filter(|s| !s.trim().is_empty()),
        start_ms: row.get(8)?,
        end_ms: row.get(9)?,
        audio_path: audio_path.filter(|p| !p.trim().is_empty()),
        reps: row.get(11)?,
        state: row.get(12)?,
    })
}

/// Cards due at or before `now_ms`, joined with their original sentence slice
/// and material audio path for review playback.
pub fn due_review_cards(
    conn: &Connection,
    now_ms: i64,
    limit: i64,
) -> AppResult<Vec<ReviewCardDTO>> {
    list_review_cards(conn, None, true, None, now_ms, limit)
}

/// Flexible dual-track review card query supporting `[ word | sentence ]`,
/// `[ due_only | all collection ]`, and optional substring search.
pub fn list_review_cards(
    conn: &Connection,
    item_type: Option<&str>,
    due_only: bool,
    query: Option<&str>,
    now_ms: i64,
    limit: i64,
) -> AppResult<Vec<ReviewCardDTO>> {
    let limit = limit.clamp(1, 200);
    let item_filter = item_type.map(str::trim).filter(|s| !s.is_empty());
    let query_like = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|q| format!("%{}%", q.to_lowercase()));

    let mut stmt = conn.prepare(
        "SELECT c.id,
                c.word,
                COALESCE(c.error_type, ''),
                COALESCE(NULLIF(c.item_type, ''), 'word'),
                c.translation,
                c.note,
                c.due_at,
                COALESCE(NULLIF(s.content, ''), c.context_sentence_text),
                s.start_ms,
                s.end_ms,
                COALESCE(NULLIF(m.audio_path, ''), c.source_audio_path),
                c.reps,
                c.state
           FROM fsrs_cards c
           LEFT JOIN sentences s ON s.id = c.context_sentence_id
           LEFT JOIN materials m ON m.id = s.material_id
          WHERE (?1 IS NULL OR COALESCE(NULLIF(c.item_type, ''), 'word') = ?1)
            AND (?2 = 0 OR c.due_at <= ?3)
            AND (?4 IS NULL OR lower(c.word) LIKE ?4
                 OR lower(COALESCE(c.translation, '')) LIKE ?4
                 OR lower(COALESCE(s.content, c.context_sentence_text, '')) LIKE ?4)
          ORDER BY c.due_at ASC, c.id ASC
          LIMIT ?5",
    )?;
    let rows = stmt.query_map(
        params![item_filter, i64::from(due_only), now_ms, query_like, limit],
        row_to_review_dto,
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn count_cards(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM fsrs_cards", [], |row| row.get(0))?)
}

pub fn count_due_cards(conn: &Connection, now_ms: i64) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM fsrs_cards WHERE due_at <= ?1",
        params![now_ms],
        |row| row.get(0),
    )?)
}

pub fn insert_review_log(
    conn: &Connection,
    id: &str,
    card_id: &str,
    rating: u8,
    reviewed_at: i64,
    scheduled_days: i64,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO review_logs (id, card_id, rating, reviewed_at, scheduled_days)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, card_id, rating, reviewed_at, scheduled_days],
    )?;
    Ok(())
}

pub fn count_reviews_between(conn: &Connection, start_ms: i64, end_ms: i64) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM review_logs WHERE reviewed_at >= ?1 AND reviewed_at < ?2",
        params![start_ms, end_ms],
        |row| row.get(0),
    )?)
}
