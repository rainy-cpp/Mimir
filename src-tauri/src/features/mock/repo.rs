//! Mock exam sessions & answers repository (Phase 3.6).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockSessionRecord {
    pub id: String,
    pub book_id: Option<String>,
    pub title: String,
    pub config_snapshot_json: String,
    pub is_strict: bool,
    pub status: String,
    pub end_reason: Option<String>,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub duration_limit_sec: i64,
    pub objective_score: Option<f64>,
    pub estimated_band: Option<f64>,
    pub writing_grade_status: String,
    pub writing_feedback_json: Option<String>,
    pub draft_json: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockAnswerRecord {
    pub id: String,
    pub session_id: String,
    pub section: String,
    pub question_key: String,
    pub question_type: String,
    pub user_answer_json: String,
    pub expected_answer_json: Option<String>,
    pub is_correct: Option<bool>,
    pub elapsed_sec: i64,
    pub updated_at: i64,
}

fn row_to_session(r: &rusqlite::Row<'_>) -> rusqlite::Result<MockSessionRecord> {
    Ok(MockSessionRecord {
        id: r.get(0)?,
        book_id: r.get(1)?,
        title: r.get(2)?,
        config_snapshot_json: r.get(3)?,
        is_strict: r.get::<_, i64>(4)? != 0,
        status: r.get(5)?,
        end_reason: r.get(6)?,
        started_at_ms: r.get(7)?,
        ended_at_ms: r.get(8)?,
        duration_limit_sec: r.get(9)?,
        objective_score: r.get(10)?,
        estimated_band: r.get(11)?,
        writing_grade_status: r.get(12)?,
        writing_feedback_json: r.get(13)?,
        draft_json: r.get(14)?,
        updated_at: r.get(15)?,
    })
}

const SESSION_COLS: &str = "id, book_id, title, config_snapshot_json, is_strict, status, \
    end_reason, started_at_ms, ended_at_ms, duration_limit_sec, objective_score, estimated_band, \
    writing_grade_status, writing_feedback_json, draft_json, updated_at";

pub fn insert_session(conn: &Connection, rec: &MockSessionRecord) -> AppResult<()> {
    conn.execute(
        "INSERT INTO mock_sessions
            (id, book_id, title, config_snapshot_json, is_strict, status, end_reason,
             started_at_ms, ended_at_ms, duration_limit_sec, objective_score, estimated_band,
             writing_grade_status, writing_feedback_json, draft_json, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            rec.id,
            rec.book_id,
            rec.title,
            rec.config_snapshot_json,
            if rec.is_strict { 1 } else { 0 },
            rec.status,
            rec.end_reason,
            rec.started_at_ms,
            rec.ended_at_ms,
            rec.duration_limit_sec,
            rec.objective_score,
            rec.estimated_band,
            rec.writing_grade_status,
            rec.writing_feedback_json,
            rec.draft_json,
            rec.updated_at
        ],
    )?;
    Ok(())
}

pub fn get_session(conn: &Connection, session_id: &str) -> AppResult<Option<MockSessionRecord>> {
    let sql = format!("SELECT {SESSION_COLS} FROM mock_sessions WHERE id = ?1");
    Ok(conn
        .query_row(&sql, params![session_id], row_to_session)
        .optional()?)
}

pub fn list_sessions(conn: &Connection, limit: i64) -> AppResult<Vec<MockSessionRecord>> {
    let sql =
        format!("SELECT {SESSION_COLS} FROM mock_sessions ORDER BY started_at_ms DESC LIMIT ?1");
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params![limit.clamp(1, 200)], row_to_session)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn list_in_progress_sessions(conn: &Connection) -> AppResult<Vec<MockSessionRecord>> {
    let sql = format!(
        "SELECT {SESSION_COLS} FROM mock_sessions WHERE status = 'in_progress' ORDER BY started_at_ms ASC"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], row_to_session)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn list_pending_writing_sessions(conn: &Connection) -> AppResult<Vec<MockSessionRecord>> {
    let sql = format!(
        "SELECT {SESSION_COLS} FROM mock_sessions
          WHERE status = 'completed' AND writing_grade_status = 'pending'
          ORDER BY started_at_ms ASC"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], row_to_session)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn update_session_draft(
    conn: &Connection,
    session_id: &str,
    draft_json: &str,
    updated_at: i64,
) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE mock_sessions
            SET draft_json = ?2, updated_at = ?3
          WHERE id = ?1 AND status = 'in_progress'",
        params![session_id, draft_json, updated_at],
    )?;
    Ok(affected > 0)
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_session(
    conn: &Connection,
    session_id: &str,
    end_reason: &str,
    ended_at_ms: i64,
    objective_score: f64,
    estimated_band: f64,
    writing_grade_status: &str,
    updated_at: i64,
) -> AppResult<()> {
    conn.execute(
        "UPDATE mock_sessions
            SET status = 'completed',
                end_reason = ?2,
                ended_at_ms = ?3,
                objective_score = ?4,
                estimated_band = ?5,
                writing_grade_status = ?6,
                updated_at = ?7
          WHERE id = ?1",
        params![
            session_id,
            end_reason,
            ended_at_ms,
            objective_score,
            estimated_band,
            writing_grade_status,
            updated_at
        ],
    )?;
    Ok(())
}

pub fn update_writing_grade_result(
    conn: &Connection,
    session_id: &str,
    status: &str,
    feedback_json: Option<&str>,
    updated_at: i64,
) -> AppResult<()> {
    conn.execute(
        "UPDATE mock_sessions
            SET writing_grade_status = ?2,
                writing_feedback_json = ?3,
                updated_at = ?4
          WHERE id = ?1",
        params![session_id, status, feedback_json, updated_at],
    )?;
    Ok(())
}

pub fn upsert_answer(conn: &Connection, ans: &MockAnswerRecord) -> AppResult<()> {
    conn.execute(
        "INSERT INTO mock_answers
            (id, session_id, section, question_key, question_type, user_answer_json,
             expected_answer_json, is_correct, elapsed_sec, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(session_id, section, question_key) DO UPDATE SET
            question_type = excluded.question_type,
            user_answer_json = excluded.user_answer_json,
            expected_answer_json = excluded.expected_answer_json,
            is_correct = excluded.is_correct,
            elapsed_sec = excluded.elapsed_sec,
            updated_at = excluded.updated_at",
        params![
            ans.id,
            ans.session_id,
            ans.section,
            ans.question_key,
            ans.question_type,
            ans.user_answer_json,
            ans.expected_answer_json,
            ans.is_correct.map(|b| if b { 1 } else { 0 }),
            ans.elapsed_sec,
            ans.updated_at
        ],
    )?;
    Ok(())
}

pub fn list_answers(conn: &Connection, session_id: &str) -> AppResult<Vec<MockAnswerRecord>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, session_id, section, question_key, question_type, user_answer_json,
                expected_answer_json, is_correct, elapsed_sec, updated_at
           FROM mock_answers
          WHERE session_id = ?1
          ORDER BY section ASC, question_key ASC",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        Ok(MockAnswerRecord {
            id: r.get(0)?,
            session_id: r.get(1)?,
            section: r.get(2)?,
            question_key: r.get(3)?,
            question_type: r.get(4)?,
            user_answer_json: r.get(5)?,
            expected_answer_json: r.get(6)?,
            is_correct: r.get::<_, Option<i64>>(7)?.map(|v| v != 0),
            elapsed_sec: r.get(8)?,
            updated_at: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
