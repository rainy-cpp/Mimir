//! Mock exam service: strict-mode backend enforcement, silent draft auto-save,
//! wall-clock crash recovery, instant objective grading + decoupled async AI
//! writing grading (Phase 3.6).

use mimir_core::book_md_parser::QuestionType;
use mimir_core::exam_grader::{grade_exam, ExamGradeResult, GradeSubmissionItem};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::clock::now_ms;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::services::writing_service;

use super::repo::{
    finalize_session, get_session, insert_session, list_answers, list_in_progress_sessions,
    list_pending_writing_sessions, list_sessions, update_session_draft,
    update_writing_grade_result, upsert_answer, MockAnswerRecord, MockSessionRecord,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MockEndReason {
    Completed,
    Timeout,
    EarlyExit,
}

impl MockEndReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Timeout => "Timeout",
            Self::EarlyExit => "EarlyExit",
        }
    }
}

/// Pre-exam configuration sent by the UI. When `is_strict == true`, the backend
/// forcibly locks all assistance flags to `false` (Phase 3.6 secondary check).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockExamConfig {
    pub book_id: Option<String>,
    pub title: String,
    pub is_strict: bool,
    #[serde(default)]
    pub allow_pause: bool,
    #[serde(default)]
    pub allow_lookup: bool,
    #[serde(default)]
    pub allow_copilot: bool,
    #[serde(default)]
    pub show_annotations: bool,
    #[serde(default)]
    pub duration_limit_sec: i64,
    /// Ordered sections included, e.g. `["listening", "reading", "writing"]`.
    #[serde(default)]
    pub sections: Vec<String>,
}

/// Objective answer submitted inside a mock exam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockObjectiveSubmission {
    pub section: String,
    pub question_key: String,
    pub question_type: String,
    pub expected_answers: Vec<String>,
    pub user_answers: Vec<String>,
    #[serde(default)]
    pub elapsed_sec: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockWritingPayload {
    pub title: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockSubmitResult {
    pub session: MockSessionRecord,
    pub objective_grade: ExamGradeResult,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockRecoveryStatus {
    pub session_id: String,
    pub title: String,
    pub is_strict: bool,
    /// `auto_timed_out` | `resumable`
    pub action: String,
    pub remaining_sec: i64,
    pub session: MockSessionRecord,
}

/// Standard IELTS section durations in seconds: Listening 32m (30+2), Reading 60m, Writing 60m.
fn standard_duration_for_sections(sections: &[String]) -> i64 {
    if sections.is_empty() {
        return 3600;
    }
    let mut total = 0i64;
    for sec in sections {
        match sec.trim().to_ascii_lowercase().as_str() {
            "listening" => total += 32 * 60,
            "reading" => total += 60 * 60,
            "writing" => total += 60 * 60,
            _ => total += 20 * 60,
        }
    }
    total.max(300)
}

/// Backend secondary enforcement for strict mock exam rules (Phase 3.6).
/// Even if a malicious or buggy client sends `is_strict: true, allow_pause: true`,
/// the backend unconditionally locks all assistance switches to `false`.
pub fn enforce_mock_config(mut config: MockExamConfig) -> AppResult<MockExamConfig> {
    let title = config.title.trim();
    if title.is_empty() {
        return Err(AppError::validation("模拟考标题不能为空"));
    }
    config.title = title.to_string();
    if config.sections.is_empty() {
        config.sections = vec![
            "listening".to_string(),
            "reading".to_string(),
            "writing".to_string(),
        ];
    }

    if config.is_strict {
        config.allow_pause = false;
        config.allow_lookup = false;
        config.allow_copilot = false;
        config.show_annotations = false;
        // Strict mode always applies the official IELTS duration; a client
        // supplied duration can never shorten or extend a full mock exam.
        config.duration_limit_sec = standard_duration_for_sections(&config.sections);
    } else if config.duration_limit_sec <= 0 {
        config.duration_limit_sec = standard_duration_for_sections(&config.sections);
    }

    Ok(config)
}

/// Backend-level enforcement for features disabled during an active strict
/// mock exam (selection lookup / Copilot). Frontends already hide those
/// affordances, but IPC must reject them too so a stale or buggy client cannot
/// bypass the strict exam rules.
pub fn ensure_assistance_allowed(db: &Database, feature: &str) -> AppResult<()> {
    let strict_active: bool = db.with_read(|conn| {
        let found: i64 = conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM mock_sessions
                 WHERE status = 'in_progress' AND is_strict = 1
             )",
            [],
            |row| row.get(0),
        )?;
        Ok(found != 0)
    })?;
    if strict_active {
        return Err(AppError::cfg(
            "CFG_MOCK_STRICT_LOCKED",
            format!("全真模拟考进行中，已禁用{feature}"),
            "请先交卷或等待本场全真模考结束后再使用该功能",
        ));
    }
    Ok(())
}

/// Extract writing drafts saved by the runner (its `draft_json` holds
/// `writingTexts: { taskId: text }`) so crash recovery / retry never discards
/// already written essays.
pub fn draft_writing_essay(session: &MockSessionRecord) -> Option<MockWritingPayload> {
    let draft_json = session.draft_json.as_deref()?.trim();
    if draft_json.is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(draft_json).ok()?;
    let mut parts: Vec<String> = Vec::new();
    if let Some(map) = value.get("writingTexts").and_then(|v| v.as_object()) {
        for text in map.values() {
            if let Some(text) = text.as_str() {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        for key in ["writingEssay", "writing_essay", "essay"] {
            if let Some(text) = value.get(key).and_then(|v| v.as_str()) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(MockWritingPayload {
        title: format!("{} - Writing", session.title),
        content: parts.join("\n\n"),
    })
}

/// Start a new mock exam session with an immutable `config_snapshot_json`.
pub fn start_mock_session(
    db: &Database,
    raw_config: MockExamConfig,
    started_at_ms: i64,
) -> AppResult<(MockSessionRecord, MockExamConfig)> {
    let enforced = enforce_mock_config(raw_config)?;
    let config_snapshot_json = serde_json::to_string(&enforced)?;
    let record = MockSessionRecord {
        id: format!("mock_{}", Uuid::new_v4().simple()),
        book_id: enforced
            .book_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        title: enforced.title.clone(),
        config_snapshot_json,
        is_strict: enforced.is_strict,
        status: "in_progress".to_string(),
        end_reason: None,
        started_at_ms,
        ended_at_ms: None,
        duration_limit_sec: enforced.duration_limit_sec,
        objective_score: None,
        estimated_band: None,
        writing_grade_status: "none".to_string(),
        writing_feedback_json: None,
        draft_json: None,
        updated_at: started_at_ms,
    };
    db.with_write(|conn| insert_session(conn, &record))?;
    Ok((record, enforced))
}

/// Silently persist in-progress answers and draft payload (called every 5–10 s).
pub fn save_mock_draft(
    db: &Database,
    session_id: &str,
    objective_drafts: &[MockObjectiveSubmission],
    draft_json: &str,
    now_ms: i64,
) -> AppResult<bool> {
    db.transaction(|tx| {
        let updated = update_session_draft(tx, session_id, draft_json, now_ms)?;
        if !updated {
            return Ok(false);
        }
        for item in objective_drafts {
            let rec = MockAnswerRecord {
                id: format!("ma_{}", Uuid::new_v4().simple()),
                session_id: session_id.to_string(),
                section: item.section.clone(),
                question_key: item.question_key.clone(),
                question_type: item.question_type.clone(),
                user_answer_json: serde_json::to_string(&item.user_answers)?,
                expected_answer_json: Some(serde_json::to_string(&item.expected_answers)?),
                is_correct: None,
                elapsed_sec: item.elapsed_sec.max(0),
                updated_at: now_ms,
            };
            upsert_answer(tx, &rec)?;
        }
        Ok(true)
    })
}

/// Crash-recovery check on restart: inspect all `in_progress` sessions against
/// real wall-clock time (`now_ms - started_at_ms`). Expired strict sessions are
/// automatically graded from saved answers and finalized with `Timeout`;
/// unexpired sessions return the exact remaining wall-clock seconds to resume.
pub fn recover_unfinished_mock_sessions(
    db: &Database,
    now_ms: i64,
) -> AppResult<Vec<MockRecoveryStatus>> {
    let active = db.with_read(list_in_progress_sessions)?;
    let mut results = Vec::with_capacity(active.len());

    for session in active {
        let elapsed_ms = now_ms.saturating_sub(session.started_at_ms).max(0);
        let limit_ms = session.duration_limit_sec.saturating_mul(1_000);
        let remaining_ms = limit_ms.saturating_sub(elapsed_ms);

        if remaining_ms <= 0 {
            let saved_answers = db.with_read(|conn| list_answers(conn, &session.id))?;
            let objective_items: Vec<MockObjectiveSubmission> = saved_answers
                .into_iter()
                .map(|a| MockObjectiveSubmission {
                    section: a.section,
                    question_key: a.question_key,
                    question_type: a.question_type,
                    expected_answers: a
                        .expected_answer_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default(),
                    user_answers: serde_json::from_str(&a.user_answer_json).unwrap_or_default(),
                    elapsed_sec: a.elapsed_sec,
                })
                .collect();

            let writing_essay = draft_writing_essay(&session);
            let submitted = submit_mock_session_with_async_writing(
                db,
                &session.id,
                MockEndReason::Timeout,
                &objective_items,
                writing_essay,
                now_ms,
                true,
            )?;
            results.push(MockRecoveryStatus {
                session_id: session.id,
                title: session.title,
                is_strict: session.is_strict,
                action: "auto_timed_out".to_string(),
                remaining_sec: 0,
                session: submitted.session,
            });
        } else {
            results.push(MockRecoveryStatus {
                session_id: session.id.clone(),
                title: session.title.clone(),
                is_strict: session.is_strict,
                action: "resumable".to_string(),
                remaining_sec: (remaining_ms + 999) / 1000,
                session,
            });
        }
    }

    // A previous AI grading attempt may have failed offline and left sessions
    // in `pending`. Retry those in the background now that the app restarted.
    let _ = retry_pending_mock_writing_grading(db, now_ms, true);

    Ok(results)
}

/// Instant objective grading + single-transaction archive.
/// If `has_writing_essay` is true, marks `writing_grade_status = 'pending'` so
/// offline submission never fails and writing grading can run asynchronously.
pub fn submit_mock_session_sync(
    db: &Database,
    session_id: &str,
    end_reason: MockEndReason,
    objective_items: &[MockObjectiveSubmission],
    has_writing_essay: bool,
    now_ms: i64,
) -> AppResult<MockSubmitResult> {
    let existing = db
        .with_read(|conn| get_session(conn, session_id))?
        .ok_or_else(|| AppError::not_found(format!("模拟考会话 `{session_id}` 不存在")))?;

    let grade_inputs: Vec<GradeSubmissionItem> = objective_items
        .iter()
        .map(|item| GradeSubmissionItem {
            question_key: item.question_key.clone(),
            question_type: QuestionType::parse(&item.question_type)
                .unwrap_or(QuestionType::ShortAnswer),
            expected_answers: item.expected_answers.clone(),
            user_answers: item.user_answers.clone(),
        })
        .collect();
    let objective_grade = grade_exam(&grade_inputs);
    let writing_status = if has_writing_essay { "pending" } else { "none" };

    db.transaction(|tx| {
        for (sub, graded) in objective_items.iter().zip(objective_grade.items.iter()) {
            let rec = MockAnswerRecord {
                id: format!("ma_{}", Uuid::new_v4().simple()),
                session_id: session_id.to_string(),
                section: sub.section.clone(),
                question_key: sub.question_key.clone(),
                question_type: sub.question_type.clone(),
                user_answer_json: serde_json::to_string(&sub.user_answers)?,
                expected_answer_json: Some(serde_json::to_string(&sub.expected_answers)?),
                is_correct: Some(graded.is_correct),
                elapsed_sec: sub.elapsed_sec.max(0),
                updated_at: now_ms,
            };
            upsert_answer(tx, &rec)?;

            tx.execute(
                "INSERT INTO telemetry_events
                    (id, event_type, module, topic_or_key, payload_json, duration_ms, is_correct, created_at)
                 VALUES (?1, 'question_answer', ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    format!("tel_{}", Uuid::new_v4().simple()),
                    sub.section,
                    graded.question_type.as_str(),
                    serde_json::json!({ "mockSessionId": session_id, "questionKey": sub.question_key }).to_string(),
                    sub.elapsed_sec.max(0) * 1000,
                    if graded.is_correct { 1 } else { 0 },
                    now_ms
                ],
            )?;
        }

        finalize_session(
            tx,
            session_id,
            end_reason.as_str(),
            now_ms,
            objective_grade.score_percent,
            objective_grade.estimated_band,
            writing_status,
            now_ms,
        )?;
        Ok(())
    })?;

    let updated = db
        .with_read(|conn| get_session(conn, &existing.id))?
        .unwrap_or(existing);

    Ok(MockSubmitResult {
        session: updated,
        objective_grade,
    })
}

/// Full submit entry point: archives objective results immediately, and if a
/// writing essay is provided, spawns a background task to call AI grading and
/// backfill `writing_feedback_json` without blocking or failing offline submits.
pub fn submit_mock_session_with_async_writing(
    db: &Database,
    session_id: &str,
    end_reason: MockEndReason,
    objective_items: &[MockObjectiveSubmission],
    writing_essay: Option<MockWritingPayload>,
    now: i64,
    spawn_async_writing: bool,
) -> AppResult<MockSubmitResult> {
    let has_essay = writing_essay
        .as_ref()
        .is_some_and(|w| !w.content.trim().is_empty());
    let result =
        submit_mock_session_sync(db, session_id, end_reason, objective_items, has_essay, now)?;

    if has_essay && spawn_async_writing {
        if let Some(essay) = writing_essay {
            spawn_writing_grading(db, session_id.to_string(), essay);
        }
    }

    Ok(result)
}

fn spawn_writing_grading(db: &Database, session_id: String, essay: MockWritingPayload) {
    let db_clone = db.clone();
    tauri::async_runtime::spawn(async move {
        match writing_service::grade_essay(&db_clone, &essay.title, &essay.content, None, now_ms())
            .await
        {
            Ok(feedback) => {
                let json_str = serde_json::to_string(&feedback).ok();
                let _ = db_clone.with_write(|conn| {
                    update_writing_grade_result(
                        conn,
                        &session_id,
                        "completed",
                        json_str.as_deref(),
                        now_ms(),
                    )
                });
            }
            Err(err) => {
                log::warn!("模拟考写作后台 AI 评分失败（已保留 pending 降级记录，可重试）：{err}");
                let _ = db_clone.with_write(|conn| {
                    update_writing_grade_result(conn, &session_id, "pending", None, now_ms())
                });
            }
        }
    });
}

/// Retry AI writing grading for completed sessions still marked `pending`.
/// Returns how many grading jobs were scheduled.
pub fn retry_pending_mock_writing_grading(
    db: &Database,
    _now_ms: i64,
    spawn_async_writing: bool,
) -> AppResult<usize> {
    if !spawn_async_writing {
        return Ok(0);
    }
    let pending = db.with_read(list_pending_writing_sessions)?;
    let mut scheduled = 0usize;
    for session in pending {
        if let Some(essay) = draft_writing_essay(&session) {
            spawn_writing_grading(db, session.id, essay);
            scheduled += 1;
        }
    }
    Ok(scheduled)
}

pub fn list_mock_sessions(db: &Database, limit: usize) -> AppResult<Vec<MockSessionRecord>> {
    db.with_read(|conn| list_sessions(conn, limit as i64))
}

pub fn get_mock_session_detail(
    db: &Database,
    session_id: &str,
) -> AppResult<(MockSessionRecord, Vec<MockAnswerRecord>)> {
    db.with_read(|conn| {
        let Some(session) = get_session(conn, session_id)? else {
            return Err(AppError::not_found(format!(
                "模拟考会话 `{session_id}` 不存在"
            )));
        };
        let answers = list_answers(conn, session_id)?;
        Ok((session, answers))
    })
}
