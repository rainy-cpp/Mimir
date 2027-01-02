//! AI Coach 2.0 analytics, local telemetry recording, compact learner profile
//! snapshot (600–1000 tokens), and book/unit wrong-item drill-down (Phase 3.8).

use std::collections::HashMap;

use chrono::{Local, TimeZone};
use mimir_core::analytics::{
    build_learner_profile_snapshot, compute_learning_diagnostics, serialize_compact_profile,
    LearnerProfileSnapshot, LearningDiagnostics, QuestionStatInput, StrictMockInput,
    WordLookupInput,
};
use mimir_core::analytics_models::{
    compute_mastery_analytics, compute_study_time_summary, AnswerHistoryInput, EloAttemptInput,
    FsrsCardMetricInput, MasteryAnalyticsReport, MockScoreInput, ReadingPacingInput,
    StudyHeartbeatInput,
};
use mimir_core::book_md_parser::QuestionType;
use mimir_core::exam_grader::{grade_exam, GradeSubmissionItem};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::repo_fsrs::count_due_cards;
use crate::db::Database;
use crate::error::AppResult;
use crate::features::reading::repo::list_questions;

const MS_PER_DAY: i64 = 86_400_000;
const COMPACT_PROFILE_MAX_CHARS: usize = 3_200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrongItemDrillDown {
    pub source_type: String,
    pub unit_label: Option<String>,
    pub title: String,
    pub question_key: String,
    pub question_type: String,
    pub user_answer: String,
    pub expected_answer: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactCopilotContext {
    pub snapshot: LearnerProfileSnapshot,
    pub compact_json: String,
}

/// Record one local-only telemetry event (`word_lookup`, `ai_topic`, `question_answer`).
#[allow(clippy::too_many_arguments)]
pub fn record_telemetry_event(
    db: &Database,
    event_type: &str,
    module: &str,
    topic_or_key: &str,
    payload_json: Option<&str>,
    duration_ms: i64,
    is_correct: Option<bool>,
    now_ms: i64,
) -> AppResult<String> {
    let id = format!("tel_{}", Uuid::new_v4().simple());
    let payload = payload_json
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("{}");
    let safe_duration = if event_type.trim() == "study_heartbeat" {
        duration_ms.clamp(0, 120_000)
    } else {
        duration_ms.max(0)
    };
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO telemetry_events
                (id, event_type, module, topic_or_key, payload_json, duration_ms, is_correct, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                event_type.trim(),
                module.trim(),
                topic_or_key.trim(),
                payload,
                safe_duration,
                is_correct.map(|b| if b { 1 } else { 0 }),
                now_ms
            ],
        )?;
        Ok(())
    })?;
    Ok(id)
}

/// Compute all four core diagnostic charts for the past `days_window` days.
pub fn get_learning_diagnostics(
    db: &Database,
    days_window: u32,
    now_ms: i64,
) -> AppResult<LearningDiagnostics> {
    let days = i64::from(days_window.clamp(1, 365));
    let cutoff = now_ms.saturating_sub(days.saturating_mul(MS_PER_DAY));

    let (questions, lookups, strict_mocks) = db.with_read(|conn| {
        let mut q_stmt = conn.prepare_cached(
            "SELECT module, topic_or_key, COALESCE(is_correct, 0), duration_ms
               FROM telemetry_events
              WHERE event_type = 'question_answer' AND created_at >= ?1",
        )?;
        let q_rows = q_stmt.query_map(params![cutoff], |r| {
            let dur_ms: i64 = r.get(3)?;
            Ok(QuestionStatInput {
                module: r.get(0)?,
                question_type: r.get(1)?,
                is_correct: r.get::<_, i64>(2)? != 0,
                elapsed_sec: dur_ms as f64 / 1000.0,
            })
        })?;
        let questions: Vec<QuestionStatInput> = q_rows.collect::<Result<Vec<_>, _>>()?;

        let mut l_stmt = conn.prepare_cached(
            "SELECT topic_or_key, created_at
               FROM telemetry_events
              WHERE event_type = 'word_lookup' AND created_at >= ?1",
        )?;
        let l_rows = l_stmt.query_map(params![cutoff], |r| {
            Ok(WordLookupInput {
                word: r.get(0)?,
                created_at_ms: r.get(1)?,
            })
        })?;
        let lookups: Vec<WordLookupInput> = l_rows.collect::<Result<Vec<_>, _>>()?;

        let mut m_stmt = conn.prepare_cached(
            "SELECT id, title, started_at_ms, estimated_band
               FROM mock_sessions
              WHERE is_strict = 1 AND status = 'completed' AND estimated_band IS NOT NULL
                AND started_at_ms >= ?1
              ORDER BY started_at_ms ASC",
        )?;
        let m_rows = m_stmt.query_map(params![cutoff], |r| {
            Ok(StrictMockInput {
                session_id: r.get(0)?,
                title: r.get(1)?,
                started_at_ms: r.get(2)?,
                estimated_band: r.get(3)?,
            })
        })?;
        let strict_mocks: Vec<StrictMockInput> = m_rows.collect::<Result<Vec<_>, _>>()?;

        Ok((questions, lookups, strict_mocks))
    })?;

    Ok(compute_learning_diagnostics(
        &questions,
        &lookups,
        &strict_mocks,
    ))
}

fn infer_mock_module(title: &str, config_json: &str) -> String {
    let combined = format!(
        "{} {}",
        title.to_ascii_lowercase(),
        config_json.to_ascii_lowercase()
    );
    let has_l = combined.contains("listening") || combined.contains("听力");
    let has_r = combined.contains("reading") || combined.contains("阅读");
    let has_w = combined.contains("writing") || combined.contains("写作");
    match (has_l, has_r, has_w) {
        (true, false, false) => "listening".to_string(),
        (false, true, false) => "reading".to_string(),
        (false, false, true) => "writing".to_string(),
        _ => "overall".to_string(),
    }
}

/// Compute the full data-driven mastery analytics report:
/// Bayesian-smoothed question-type mastery, ROI priority ranking, EWMA & Elo
/// estimated Band, FSRS effective mastered vocab + 7-day load, and reading pacing trend.
pub fn get_mastery_analytics(
    db: &Database,
    days_window: u32,
    now_ms: i64,
) -> AppResult<MasteryAnalyticsReport> {
    let days = i64::from(days_window.clamp(1, 365));
    let cutoff = now_ms.saturating_sub(days.saturating_mul(MS_PER_DAY));

    let (
        answers,
        elo_attempts,
        fsrs_cards,
        reading_pacing,
        strict_mocks,
        heartbeats,
        fallback_secs,
    ) = db.with_read(|conn| {
        // 1. Chronological question answers for Bayesian + EWMA + ROI
        let mut a_stmt = conn.prepare_cached(
            "SELECT module, topic_or_key, COALESCE(is_correct, 0), created_at
               FROM telemetry_events
              WHERE event_type = 'question_answer' AND created_at >= ?1
              ORDER BY created_at ASC",
        )?;
        let a_rows = a_stmt.query_map(params![cutoff], |r| {
            Ok(AnswerHistoryInput {
                module: r.get(0)?,
                question_type: r.get(1)?,
                is_correct: r.get::<_, i64>(2)? != 0,
                created_at_ms: r.get(3)?,
            })
        })?;
        let answers: Vec<AnswerHistoryInput> = a_rows.collect::<Result<Vec<_>, _>>()?;

        // 2. Reading attempts -> Reading Elo + Per-passage pacing trend
        let mut r_stmt = conn.prepare_cached(
            "SELECT ra.id, rp.title, COALESCE(rp.unit_label, ''), ra.elapsed_sec,
                    ra.correct_count, ra.total_count, ra.created_at
               FROM reading_attempts ra
               JOIN reading_passages rp ON rp.id = ra.passage_id
              WHERE ra.created_at >= ?1
              ORDER BY ra.created_at ASC",
        )?;
        let r_rows = r_stmt.query_map(params![cutoff], |r| {
            Ok(ReadingPacingInput {
                attempt_id: r.get(0)?,
                title: r.get(1)?,
                unit_label: r.get(2)?,
                elapsed_sec: r.get(3)?,
                correct_count: r.get(4)?,
                total_count: r.get(5)?,
                created_at_ms: r.get(6)?,
            })
        })?;
        let reading_pacing: Vec<ReadingPacingInput> = r_rows.collect::<Result<Vec<_>, _>>()?;

        let mut elo_attempts: Vec<EloAttemptInput> = reading_pacing
            .iter()
            .filter(|p| p.total_count > 0)
            .map(|p| EloAttemptInput {
                module: "reading".to_string(),
                unit_label: p.unit_label.clone(),
                score_ratio: (p.correct_count.max(0) as f64 / p.total_count as f64).clamp(0.0, 1.0),
                created_at_ms: p.created_at_ms,
            })
            .collect();

        // 3. Listening dictation logs -> Listening Elo
        let mut l_stmt = conn.prepare_cached(
            "SELECT COALESCE(m.unit_label, m.title), dl.accuracy, dl.created_at
               FROM dictation_logs dl
               JOIN sentences s ON s.id = dl.sentence_id
               JOIN materials m ON m.id = s.material_id
              WHERE dl.created_at >= ?1
              ORDER BY dl.created_at ASC",
        )?;
        let l_rows = l_stmt.query_map(params![cutoff], |r| {
            let acc: f64 = r.get(1)?;
            let ratio = if acc > 1.0 { acc / 100.0 } else { acc };
            Ok(EloAttemptInput {
                module: "listening".to_string(),
                unit_label: r.get(0)?,
                score_ratio: ratio.clamp(0.0, 1.0),
                created_at_ms: r.get(2)?,
            })
        })?;
        for row in l_rows {
            elo_attempts.push(row?);
        }

        // 4. FSRS cards -> EffectiveMastered(t) = sum R_i(t) + 7-day load
        let mut f_stmt = conn.prepare_cached(
            "SELECT id, stability, due_at, last_review_at, state, lapses
               FROM fsrs_cards",
        )?;
        let f_rows = f_stmt.query_map([], |r| {
            Ok(FsrsCardMetricInput {
                card_id: r.get(0)?,
                stability: r.get(1)?,
                due_at: r.get(2)?,
                last_review_at: r.get(3)?,
                state: r.get(4)?,
                lapses: r.get(5)?,
            })
        })?;
        let fsrs_cards: Vec<FsrsCardMetricInput> = f_rows.collect::<Result<Vec<_>, _>>()?;

        // 5. Strict mock sessions -> scatter + EWMA smoothed curve
        let mut m_stmt = conn.prepare_cached(
            "SELECT id, title, config_snapshot_json, started_at_ms, estimated_band
               FROM mock_sessions
              WHERE is_strict = 1 AND status = 'completed' AND estimated_band IS NOT NULL
                AND started_at_ms >= ?1
              ORDER BY started_at_ms ASC",
        )?;
        let m_rows = m_stmt.query_map(params![cutoff], |r| {
            let title: String = r.get(1)?;
            let cfg: String = r.get(2)?;
            Ok(MockScoreInput {
                session_id: r.get(0)?,
                module: infer_mock_module(&title, &cfg),
                title,
                started_at_ms: r.get(3)?,
                estimated_band: r.get(4)?,
            })
        })?;
        let strict_mocks: Vec<MockScoreInput> = m_rows.collect::<Result<Vec<_>, _>>()?;

        // 6. Active study heartbeats (anti-idle)
        let mut h_stmt = conn.prepare_cached(
            "SELECT module, duration_ms, created_at
               FROM telemetry_events
              WHERE event_type = 'study_heartbeat' AND created_at >= ?1",
        )?;
        let h_rows = h_stmt.query_map(params![cutoff], |r| {
            Ok(StudyHeartbeatInput {
                module: r.get(0)?,
                duration_ms: r.get(1)?,
                created_at_ms: r.get(2)?,
            })
        })?;
        let heartbeats: Vec<StudyHeartbeatInput> = h_rows.collect::<Result<Vec<_>, _>>()?;

        // 7. Historical fallback daily seconds (from real completed reviews/dictations/reading)
        let today_start_ms = local_today_start_ms(now_ms);
        let mut daily_fallback: HashMap<i64, i64> = HashMap::new();
        for p in &reading_pacing {
            if p.elapsed_sec > 0 {
                let d = p
                    .created_at_ms
                    .saturating_sub(today_start_ms)
                    .div_euclid(MS_PER_DAY);
                let e = daily_fallback.entry(d).or_insert(0);
                *e = e.saturating_add(p.elapsed_sec);
            }
        }
        let mut rl_stmt =
            conn.prepare_cached("SELECT reviewed_at FROM review_logs WHERE reviewed_at >= ?1")?;
        let rl_rows = rl_stmt.query_map(params![cutoff], |r| r.get::<_, i64>(0))?;
        for ts in rl_rows {
            let ts = ts?;
            let d = ts.saturating_sub(today_start_ms).div_euclid(MS_PER_DAY);
            let e = daily_fallback.entry(d).or_insert(0);
            *e = e.saturating_add(15);
        }
        let mut dl_stmt =
            conn.prepare_cached("SELECT created_at FROM dictation_logs WHERE created_at >= ?1")?;
        let dl_rows = dl_stmt.query_map(params![cutoff], |r| r.get::<_, i64>(0))?;
        for ts in dl_rows {
            let ts = ts?;
            let d = ts.saturating_sub(today_start_ms).div_euclid(MS_PER_DAY);
            let e = daily_fallback.entry(d).or_insert(0);
            *e = e.saturating_add(25);
        }
        let fallback_secs: Vec<(i64, i64)> = daily_fallback.into_iter().collect();

        Ok((
            answers,
            elo_attempts,
            fsrs_cards,
            reading_pacing,
            strict_mocks,
            heartbeats,
            fallback_secs,
        ))
    })?;

    let mut report = compute_mastery_analytics(
        &answers,
        &elo_attempts,
        &fsrs_cards,
        &reading_pacing,
        &strict_mocks,
        now_ms,
    );
    report.study_time =
        compute_study_time_summary(&heartbeats, &fallback_secs, local_today_start_ms(now_ms));
    Ok(report)
}

fn local_today_start_ms(now_ms: i64) -> i64 {
    if let Some(dt) = Local.timestamp_millis_opt(now_ms).single() {
        let date = dt.date_naive();
        if let Some(midnight) = date.and_hms_opt(0, 0, 0) {
            if let Some(local_mid) = Local.from_local_datetime(&midnight).earliest() {
                return local_mid.timestamp_millis();
            }
        }
    }
    now_ms.div_euclid(MS_PER_DAY).saturating_mul(MS_PER_DAY)
}

/// Build the compact 600–1000 token `LearnerProfileSnapshot` for AI Copilot.
pub fn get_compact_copilot_context(
    db: &Database,
    days_window: u32,
    now_ms: i64,
) -> AppResult<CompactCopilotContext> {
    let diagnostics = get_learning_diagnostics(db, days_window, now_ms)?;
    let days = i64::from(days_window.clamp(1, 365));
    let cutoff = now_ms.saturating_sub(days.saturating_mul(MS_PER_DAY));

    let (due_count, ai_topics) = db.with_read(|conn| {
        let due = count_due_cards(conn, now_ms)?;
        let mut stmt = conn.prepare_cached(
            "SELECT topic_or_key FROM telemetry_events
              WHERE event_type = 'ai_topic' AND created_at >= ?1",
        )?;
        let rows = stmt.query_map(params![cutoff], |r| r.get::<_, String>(0))?;
        let topics: Vec<String> = rows.collect::<Result<Vec<_>, _>>()?;
        Ok((due, topics))
    })?;

    let snapshot = build_learner_profile_snapshot(days_window, due_count, &diagnostics, &ai_topics);
    let compact_json = serialize_compact_profile(&snapshot, COMPACT_PROFILE_MAX_CHARS);
    Ok(CompactCopilotContext {
        snapshot,
        compact_json,
    })
}

/// On-demand drill-down for AI Copilot: fetch concrete wrong objective items
/// scoped by `book_id` and optional `unit_label`.
pub fn drill_down_wrong_items(
    db: &Database,
    book_id: Option<&str>,
    unit_label: Option<&str>,
    limit: usize,
) -> AppResult<Vec<WrongItemDrillDown>> {
    let b_filter = book_id.map(str::trim).filter(|s| !s.is_empty());
    let u_filter = unit_label.map(str::trim).filter(|s| !s.is_empty());
    let capped = (limit as i64).clamp(1, 50);

    db.with_read(|conn| {
        let mut items: Vec<WrongItemDrillDown> = Vec::new();
        let mut stmt = conn.prepare_cached(
            "SELECT 'mock', ms.title, ma.question_key, ma.question_type,
                    ma.user_answer_json, COALESCE(ma.expected_answer_json, '[]'), ma.updated_at
               FROM mock_answers ma
               JOIN mock_sessions ms ON ms.id = ma.session_id
              WHERE ma.is_correct = 0
                AND (?1 IS NULL OR ms.book_id = ?1)
                AND (?2 IS NULL OR ms.title LIKE '%' || ?2 || '%')
              ORDER BY ma.updated_at DESC
              LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![b_filter, u_filter, capped], |r| {
            Ok(WrongItemDrillDown {
                source_type: r.get(0)?,
                unit_label: u_filter.map(str::to_string),
                title: r.get(1)?,
                question_key: r.get(2)?,
                question_type: r.get(3)?,
                user_answer: r.get(4)?,
                expected_answer: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        for row in rows {
            items.push(row?);
        }

        // Reading wrong answers from each passage's latest submitted attempt,
        // scoped by exact `book_id` and exact `unit_label`.
        let mut r_stmt = conn.prepare_cached(
            "SELECT rp.id, rp.unit_label, rp.title, ra.answers_json, ra.created_at
               FROM reading_passages rp
               JOIN reading_attempts ra ON ra.id = (
                    SELECT ra2.id FROM reading_attempts ra2
                     WHERE ra2.passage_id = rp.id
                     ORDER BY ra2.created_at DESC, ra2.id DESC
                     LIMIT 1
               )
              WHERE (?1 IS NULL OR rp.book_id = ?1)
                AND (?2 IS NULL OR rp.unit_label = ?2)
              ORDER BY ra.created_at DESC
              LIMIT ?3",
        )?;
        let passages = r_stmt
            .query_map(params![b_filter, u_filter, capped], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (passage_id, unit_label, title, answers_json, created_at) in passages {
            let questions = list_questions(conn, &passage_id)?;
            if questions.is_empty() {
                continue;
            }
            let submitted: HashMap<String, Vec<String>> =
                serde_json::from_str(&answers_json).unwrap_or_default();
            let submissions: Vec<GradeSubmissionItem> = questions
                .iter()
                .map(|q| {
                    let answer = submitted
                        .get(&q.id)
                        .or_else(|| submitted.get(&format!("q{}", q.seq_index + 1)))
                        .cloned()
                        .unwrap_or_default();
                    GradeSubmissionItem {
                        question_key: q.id.clone(),
                        question_type: QuestionType::parse(&q.question_type)
                            .unwrap_or(QuestionType::ShortAnswer),
                        expected_answers: q.answers.clone(),
                        user_answers: answer,
                    }
                })
                .collect();
            let graded = grade_exam(&submissions);
            for (idx, item) in graded.items.iter().enumerate() {
                if item.is_correct {
                    continue;
                }
                let Some(question) = questions.get(idx) else {
                    continue;
                };
                let user_answer = submissions
                    .get(idx)
                    .map(|s| serde_json::to_string(&s.user_answers).unwrap_or_default())
                    .unwrap_or_default();
                let expected_answer = serde_json::to_string(&question.answers).unwrap_or_default();
                items.push(WrongItemDrillDown {
                    source_type: "reading".to_string(),
                    unit_label: unit_label.clone(),
                    title: title.clone(),
                    question_key: question.id.clone(),
                    question_type: question.question_type.clone(),
                    user_answer,
                    expected_answer,
                    created_at,
                });
            }
        }

        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        items.truncate(capped as usize);
        Ok(items)
    })
}
