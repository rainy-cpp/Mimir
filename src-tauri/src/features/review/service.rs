//! Review 2.0 extensions: book/module-filtered FSRS decks, lossless
//! `review_logs` replay, Study Planner Engine, preferences & catch-up recovery.

use std::collections::BTreeSet;

use chrono::{Duration as ChronoDuration, Local, TimeZone};
use mimir_core::fsrs_engine::{
    forgetting_curve, replay_review_logs, FsrsCard, ReviewLogEvent, DAY_MS,
};
use mimir_core::planner_engine::{
    build_daily_plan, partition_rescue_only, update_velocity_ewma, CatchupStrategy, DailyPlan,
    PlannerCardSnapshot, PlannerSnapshotInput, StudyPreferences, VelocityProfile,
    LEECH_LAPSES_THRESHOLD,
};
use rusqlite::params;

use crate::db::repo_dictation::all_activity_timestamps;
use crate::db::repo_fsrs::find_card_by_id;
use crate::db::repo_settings::{
    get_setting, set_setting, KEY_STUDY_PREFERENCES, KEY_STUDY_VELOCITY, KEY_VACATION_DATES,
};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::features::ai_coach::service::get_mastery_analytics;
use crate::models::ReviewCardDTO;
pub use crate::services::review_service::{
    add_review_item, add_review_item_with_meta, mark_card_known, normalize_card_word,
    reset_cards_to_waiting_pool, submit_rating,
};

/// Due word card projection exposed to vertical feature slices (e.g. `features/vocab`)
/// so other slices never access `repo_fsrs` directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueVocabReviewCard {
    pub card_id: String,
    pub word: String,
    pub translation: Option<String>,
    pub note: Option<String>,
    pub sentence_text: Option<String>,
    pub chapter: Option<String>,
    pub due_at: i64,
    pub reps: i64,
    pub state: i64,
}

/// Query FSRS cards with optional `book_id`, `module_type`, `item_type`, and
/// `due_only` filters while preserving the default global due-queue ordering.
pub fn list_filtered_review_cards(
    db: &Database,
    book_id: Option<&str>,
    module_type: Option<&str>,
    item_type: Option<&str>,
    due_only: bool,
    now_ms: i64,
    limit: usize,
) -> AppResult<Vec<ReviewCardDTO>> {
    let b_filter = book_id.map(str::trim).filter(|s| !s.is_empty());
    let m_filter = module_type.map(str::trim).filter(|s| !s.is_empty());
    let i_filter = item_type.map(str::trim).filter(|s| !s.is_empty());
    let capped = (limit as i64).clamp(1, 500);

    db.with_read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT
                c.id,
                c.word,
                COALESCE(c.error_type, ''),
                COALESCE(c.item_type, 'word'),
                c.translation,
                c.note,
                COALESCE(s.content, c.context_sentence_text),
                COALESCE(m.audio_path, c.source_audio_path),
                s.start_ms,
                s.end_ms,
                c.due_at,
                c.reps,
                c.state
             FROM fsrs_cards c
             LEFT JOIN sentences s ON s.id = c.context_sentence_id
             LEFT JOIN materials m ON m.id = s.material_id
            WHERE (?1 IS NULL OR c.book_id = ?1 OR m.book_id = ?1)
              AND (?2 IS NULL OR c.module_type = ?2)
              AND (?3 IS NULL OR COALESCE(c.item_type, 'word') = ?3)
              AND (?4 = 0 OR c.due_at <= ?5)
            ORDER BY c.due_at ASC, c.id ASC
            LIMIT ?6",
        )?;
        let rows = stmt.query_map(
            params![
                b_filter,
                m_filter,
                i_filter,
                if due_only { 1 } else { 0 },
                now_ms,
                capped
            ],
            |r| {
                Ok(ReviewCardDTO {
                    card_id: r.get(0)?,
                    word: r.get(1)?,
                    error_type: r.get(2)?,
                    item_type: r.get(3)?,
                    translation: r.get(4)?,
                    note: r.get(5)?,
                    sentence_text: r.get(6)?,
                    audio_path: r.get(7)?,
                    start_ms: r.get(8)?,
                    end_ms: r.get(9)?,
                    due_at: r.get(10)?,
                    reps: r.get(11)?,
                    state: r.get(12)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })
}

/// List due word-track FSRS cards for vocabulary dictation, optionally filtered
/// by `chapter` (stored in `fsrs_cards.unit_label`).
/// Uses descending retrievability `R_i(t)` ordering so overdue cards closest to
/// being saved are rescued first.
pub fn list_due_vocab_word_cards(
    db: &Database,
    chapter: Option<&str>,
    now_ms: i64,
    limit: usize,
) -> AppResult<Vec<DueVocabReviewCard>> {
    let chapter_filter = chapter.map(str::trim).filter(|s| !s.is_empty());
    let capped = limit.clamp(1, 500);

    let mut scored: Vec<(f64, DueVocabReviewCard)> = db.with_read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT
                c.id,
                c.word,
                c.translation,
                c.note,
                COALESCE(s.content, c.context_sentence_text),
                c.unit_label,
                c.due_at,
                c.reps,
                c.state,
                c.stability,
                c.last_review_at
             FROM fsrs_cards c
             LEFT JOIN sentences s ON s.id = c.context_sentence_id
            WHERE COALESCE(c.item_type, 'word') = 'word'
              AND c.due_at <= ?1
              AND (?2 IS NULL OR c.unit_label = ?2)",
        )?;
        let rows = stmt.query_map(params![now_ms, chapter_filter], |r| {
            let state: i64 = r.get(8)?;
            let stability: f64 = r.get(9)?;
            let last_review_at: Option<i64> = r.get(10)?;
            let retr = if state == 0 || !stability.is_finite() || stability <= 0.0 {
                0.5
            } else {
                let elapsed = last_review_at
                    .map(|last| (now_ms.saturating_sub(last).max(0) as f64) / (DAY_MS as f64))
                    .unwrap_or(0.0);
                forgetting_curve(elapsed, stability)
            };
            Ok((
                retr,
                DueVocabReviewCard {
                    card_id: r.get(0)?,
                    word: r.get(1)?,
                    translation: r.get(2)?,
                    note: r.get(3)?,
                    sentence_text: r.get(4)?,
                    chapter: r.get(5)?,
                    due_at: r.get(6)?,
                    reps: r.get(7)?,
                    state,
                },
            ))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })?;

    scored.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.due_at.cmp(&b.1.due_at))
            .then_with(|| a.1.card_id.cmp(&b.1.card_id))
    });
    Ok(scored.into_iter().take(capped).map(|(_, c)| c).collect())
}

/// Ensure a vocabulary word exists in FSRS and apply a dictation review rating
/// atomically via `review_service` (writing `fsrs_cards` and `review_logs`).
/// Returns `(fsrs_card_id, next_due_at_ms)`.
#[allow(clippy::too_many_arguments)]
pub fn record_vocab_dictation_review(
    db: &Database,
    word: &str,
    translation: Option<&str>,
    note: Option<&str>,
    context_sentence: Option<&str>,
    chapter: Option<&str>,
    rating: u8,
    now_ms: i64,
) -> AppResult<(String, i64)> {
    let card_id = add_review_item_with_meta(
        db,
        "word",
        word,
        translation,
        note,
        context_sentence,
        None,
        None,
        None,
        chapter,
        now_ms,
    )?;
    let next_due_at = submit_rating(db, &card_id, rating, now_ms)?;
    Ok((card_id, next_due_at))
}

/// Losslessly recompute one card's FSRS state by replaying all persisted
/// `review_logs` through `mimir_core::fsrs_engine::replay_review_logs`.
/// This is a read-only preview: it never mutates the live card so repeated
/// replays are deterministic and cannot damage the learner's current schedule.
pub fn replay_card_state_from_logs(db: &Database, card_id: &str) -> AppResult<FsrsCard> {
    db.with_read(|conn| {
        let Some(card) = find_card_by_id(conn, card_id)? else {
            return Err(AppError::not_found(format!("复习卡片 `{card_id}` 不存在")));
        };
        let mut stmt = conn.prepare_cached(
            "SELECT rating, reviewed_at FROM review_logs WHERE card_id = ?1 ORDER BY reviewed_at ASC",
        )?;
        let rows = stmt.query_map(params![card_id], |r| {
            let rating: i64 = r.get(0)?;
            Ok(ReviewLogEvent {
                rating: rating.clamp(1, 4) as u8,
                reviewed_at: r.get(1)?,
            })
        })?;
        let events: Vec<ReviewLogEvent> = rows.collect::<Result<Vec<_>, _>>()?;
        let initial_due = events.first().map(|e| e.reviewed_at).unwrap_or(card.due_at);
        let replayed = replay_review_logs(initial_due, &events)
            .map_err(|err| AppError::coded("FSRS_ERROR", err.to_string()))?;
        Ok(replayed)
    })
}

// ---------------------------------------------------------------------------
// Study Preferences, Velocity Calibration & Daily Study Planner
// ---------------------------------------------------------------------------

pub fn get_study_preferences(db: &Database) -> AppResult<StudyPreferences> {
    db.with_read(|conn| {
        let Some(raw) = get_setting(conn, KEY_STUDY_PREFERENCES)? else {
            return Ok(StudyPreferences::default());
        };
        let parsed = serde_json::from_str::<StudyPreferences>(&raw).unwrap_or_default();
        Ok(parsed.sanitized())
    })
}

pub fn save_study_preferences(
    db: &Database,
    prefs: &StudyPreferences,
    now_ms: i64,
) -> AppResult<StudyPreferences> {
    let clean = prefs.sanitized();
    let json = serde_json::to_string(&clean)
        .map_err(|err| AppError::validation(format!("序列化学习计划配置失败：{err}")))?;

    db.transaction(|tx| {
        set_setting(tx, KEY_STUDY_PREFERENCES, &json)?;
        // Record vacation calendar dates for heatmap rendering & streak freeze
        // WITHOUT ever mutating FSRS card `due_at` timestamps.
        if let Some(until_ms) = clean.pause_until_ts_ms {
            if until_ms > now_ms {
                let mut existing: BTreeSet<String> = get_setting(tx, KEY_VACATION_DATES)?
                    .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .collect();

                if let (Some(start_dt), Some(end_dt)) = (
                    Local.timestamp_millis_opt(now_ms).single(),
                    Local.timestamp_millis_opt(until_ms).single(),
                ) {
                    let start_day = start_dt.date_naive();
                    let end_day = end_dt.date_naive();
                    let span = (end_day - start_day).num_days().clamp(0, 60);
                    for offset in 0..=span {
                        let d = start_day + ChronoDuration::days(offset);
                        existing.insert(d.format("%Y-%m-%d").to_string());
                    }
                    let list: Vec<String> = existing.into_iter().collect();
                    if let Ok(vac_json) = serde_json::to_string(&list) {
                        set_setting(tx, KEY_VACATION_DATES, &vac_json)?;
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(clean)
}

pub fn get_velocity_profile(db: &Database) -> AppResult<VelocityProfile> {
    db.with_read(|conn| {
        let Some(raw) = get_setting(conn, KEY_STUDY_VELOCITY)? else {
            return Ok(VelocityProfile::default());
        };
        Ok(serde_json::from_str::<VelocityProfile>(&raw).unwrap_or_default())
    })
}

/// Update one velocity channel (`card_sec | intensive_min | reading_min`) using
/// EWMA (`v_t = 0.2 * v_actual + 0.8 * v_{t-1}`).
pub fn record_velocity_sample(
    db: &Database,
    kind: &str,
    actual_value: f64,
) -> AppResult<VelocityProfile> {
    if !actual_value.is_finite() || actual_value <= 0.0 {
        return get_velocity_profile(db);
    }
    let mut profile = get_velocity_profile(db)?;
    match kind.trim() {
        "card_sec" => {
            profile.sec_per_card =
                update_velocity_ewma(profile.sec_per_card, actual_value.clamp(3.0, 120.0));
        }
        "intensive_min" => {
            profile.min_per_intensive_sentence = update_velocity_ewma(
                profile.min_per_intensive_sentence,
                actual_value.clamp(0.5, 15.0),
            );
        }
        "reading_min" => {
            profile.min_per_reading_passage = update_velocity_ewma(
                profile.min_per_reading_passage,
                actual_value.clamp(5.0, 45.0),
            );
        }
        _ => return Ok(profile),
    }
    let json = serde_json::to_string(&profile)
        .map_err(|err| AppError::validation(format!("序列化速度校准数据失败：{err}")))?;
    db.with_write(|conn| set_setting(conn, KEY_STUDY_VELOCITY, &json))?;
    Ok(profile)
}

/// Generate an actionable cross-module daily plan from live local DB state.
pub fn generate_daily_study_plan(
    db: &Database,
    budget_override_min: Option<u16>,
    exam_date_ms: Option<i64>,
    catchup_strategy: Option<CatchupStrategy>,
    now_ms: i64,
) -> AppResult<DailyPlan> {
    let mut prefs = get_study_preferences(db)?;
    if let Some(budget) = budget_override_min {
        prefs.daily_budget_min = budget.clamp(10, 360);
    }
    let velocity = get_velocity_profile(db)?;
    let mastery = get_mastery_analytics(db, 30, now_ms)?;

    let (due_cards, total_leech_cards, intensive_queue_pending, days_since_last_study) = db
        .with_read(|conn| {
            let mut due_stmt = conn.prepare_cached(
                "SELECT id, word, stability, due_at, last_review_at, state, lapses
                   FROM fsrs_cards
                  WHERE due_at <= ?1",
            )?;
            let due_rows = due_stmt.query_map(params![now_ms], |r| {
                Ok(PlannerCardSnapshot {
                    card_id: r.get(0)?,
                    word: r.get(1)?,
                    stability: r.get(2)?,
                    due_at: r.get(3)?,
                    last_review_at: r.get(4)?,
                    state: r.get(5)?,
                    lapses: r.get(6)?,
                })
            })?;
            let due_cards: Vec<PlannerCardSnapshot> = due_rows.collect::<Result<Vec<_>, _>>()?;

            let leech_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM fsrs_cards WHERE lapses >= ?1",
                params![LEECH_LAPSES_THRESHOLD],
                |r| r.get(0),
            )?;

            let intensive_pending: i64 = conn.query_row(
                "SELECT COUNT(*) FROM intensive_queue WHERE status = 'pending'",
                [],
                |r| r.get(0),
            )?;

            let timestamps = all_activity_timestamps(conn)?;
            let last_ts = timestamps.into_iter().max();
            let days_absent = match last_ts {
                Some(ts) if now_ms > ts => ((now_ms.saturating_sub(ts)) / DAY_MS) as u32,
                _ => 0,
            };

            Ok((
                due_cards,
                leech_count.max(0) as usize,
                intensive_pending.max(0) as usize,
                days_absent,
            ))
        })?;

    let days_left = exam_date_ms.map(|exam_ms| {
        let diff = exam_ms.saturating_sub(now_ms);
        if diff <= 0 {
            0
        } else {
            (diff + DAY_MS - 1) / DAY_MS
        }
    });

    let input = PlannerSnapshotInput {
        days_left,
        days_since_last_study,
        due_cards,
        intensive_queue_pending,
        total_leech_cards,
        roi_question_types: mastery.question_type_mastery,
        velocity,
        active_catchup_strategy: catchup_strategy,
    };

    Ok(build_daily_plan(&prefs, &input, now_ms))
}

/// Explicitly triggered when the user selects `轻装重开 (RescueOnly)`:
/// partitions currently due cards by `R >= 0.25` vs `R < 0.25` and moves dead
/// cards back into the waiting pool at the learner's daily new-card pace.
pub fn apply_catchup_rescue_only(db: &Database, now_ms: i64) -> AppResult<usize> {
    let prefs = get_study_preferences(db)?;
    let due_cards: Vec<PlannerCardSnapshot> = db.with_read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT id, word, stability, due_at, last_review_at, state, lapses
               FROM fsrs_cards
              WHERE due_at <= ?1",
        )?;
        let rows = stmt.query_map(params![now_ms], |r| {
            Ok(PlannerCardSnapshot {
                card_id: r.get(0)?,
                word: r.get(1)?,
                stability: r.get(2)?,
                due_at: r.get(3)?,
                last_review_at: r.get(4)?,
                state: r.get(5)?,
                lapses: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })?;

    let partition = partition_rescue_only(&due_cards, now_ms);
    reset_cards_to_waiting_pool(
        db,
        &partition.reset_to_waiting_ids,
        prefs.daily_new_cap,
        now_ms,
    )
}
