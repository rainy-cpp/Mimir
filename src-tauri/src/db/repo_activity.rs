//! Unified learning-activity stream across all five practice sources.
//!
//! Both the study heatmap and the overview streak read this stream, so a day
//! counts as active — and a streak stays unbroken — no matter which module the
//! learner used. `speaking_turns` stores the learner's utterances next to the
//! AI partner's replies; only `speaker = 'user'` rows represent learner effort
//! and are included here.

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

/// The learning module a timestamped event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Dictation,
    Review,
    Writing,
    Speaking,
    Pronunciation,
}

/// One timestamped learner action from any module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LearningEvent {
    /// Unix epoch milliseconds (`created_at` / `reviewed_at` column value).
    pub timestamp_ms: i64,
    pub kind: ActivityKind,
}

/// All learner actions across dictation, FSRS review, writing, speaking and
/// pronunciation, ordered by timestamp ascending (ties are broken by kind name
/// so repeated calls are deterministic).
///
/// Timestamps are returned untouched; callers bucket them into local calendar
/// days. Only the learner's own speaking turns are included — assistant replies
/// are not learning activity.
pub fn all_learning_events(conn: &Connection) -> AppResult<Vec<LearningEvent>> {
    let mut stmt = conn.prepare(
        "SELECT created_at, 'dictation' FROM dictation_logs
         UNION ALL
         SELECT reviewed_at, 'review' FROM review_logs
         UNION ALL
         SELECT created_at, 'writing' FROM writing_submissions
         UNION ALL
         SELECT created_at, 'speaking' FROM speaking_turns WHERE speaker = 'user'
         UNION ALL
         SELECT created_at, 'pronunciation' FROM pronunciation_logs
         ORDER BY 1 ASC, 2 ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut events = Vec::new();
    for row in rows {
        let (timestamp_ms, code) = row?;
        let kind = match code.as_str() {
            "dictation" => ActivityKind::Dictation,
            "review" => ActivityKind::Review,
            "writing" => ActivityKind::Writing,
            "speaking" => ActivityKind::Speaking,
            "pronunciation" => ActivityKind::Pronunciation,
            other => {
                return Err(AppError::coded(
                    "DB_ERROR",
                    format!("未知的学习活动类型 `{other}`"),
                ))
            }
        };
        events.push(LearningEvent { timestamp_ms, kind });
    }
    Ok(events)
}
