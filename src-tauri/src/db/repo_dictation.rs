//! Dictation attempt logs and derived progress aggregates.

use rusqlite::{params, Connection, OptionalExtension};

use crate::db::repo_activity::all_learning_events;
use crate::error::AppResult;
use crate::models::SentenceProgress;

pub fn insert_log(
    conn: &Connection,
    id: &str,
    sentence_id: &str,
    user_input: &str,
    accuracy: f64,
    created_at: i64,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO dictation_logs (id, sentence_id, user_input, accuracy, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, sentence_id, user_input, accuracy, created_at],
    )?;
    Ok(())
}

/// Per-sentence attempt summary for one material. Only sentences with at
/// least one attempt are returned.
pub fn get_material_progress(
    conn: &Connection,
    material_id: &str,
) -> AppResult<Vec<SentenceProgress>> {
    let mut stmt = conn.prepare(
        "SELECT
            s.seq_index,
            COUNT(d.id),
            MAX(d.accuracy),
            (SELECT d2.accuracy
               FROM dictation_logs d2
              WHERE d2.sentence_id = s.id
              ORDER BY d2.created_at DESC, d2.rowid DESC
              LIMIT 1),
            MAX(d.created_at)
         FROM sentences s
         JOIN dictation_logs d ON d.sentence_id = s.id
         WHERE s.material_id = ?1
         GROUP BY s.id, s.seq_index
         ORDER BY s.seq_index ASC",
    )?;
    let rows = stmt.query_map(params![material_id], |row| {
        Ok(SentenceProgress {
            seq_index: row.get(0)?,
            attempts: row.get(1)?,
            best_accuracy: row.get(2)?,
            last_accuracy: row.get(3)?,
            last_attempt_at: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn count_practiced_sentences(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(DISTINCT sentence_id) FROM dictation_logs",
        [],
        |row| row.get(0),
    )?)
}

pub fn count_logs_between(conn: &Connection, start_ms: i64, end_ms: i64) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM dictation_logs WHERE created_at >= ?1 AND created_at < ?2",
        params![start_ms, end_ms],
        |row| row.get(0),
    )?)
}

pub fn average_accuracy(conn: &Connection) -> AppResult<f64> {
    let value: Option<f64> = conn
        .query_row("SELECT AVG(accuracy) FROM dictation_logs", [], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();
    Ok(value.unwrap_or(0.0))
}

/// All activity timestamps used to compute the study streak: dictation, FSRS
/// review, writing, speaking (learner turns only) and pronunciation. Shares the
/// unified event stream with the study heatmap so the overview streak and the
/// heatmap `current_streak` always agree.
pub fn all_activity_timestamps(conn: &Connection) -> AppResult<Vec<i64>> {
    Ok(all_learning_events(conn)?
        .into_iter()
        .map(|event| event.timestamp_ms)
        .collect())
}
