//! Aggregated learning statistics for the sidebar, listening overview and
//! review page. Everything is computed from persisted facts, never cached.

use std::collections::HashSet;

use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDate, TimeZone};

use crate::db::repo_activity::{all_learning_events, ActivityKind};
use crate::db::repo_dictation::{
    all_activity_timestamps, average_accuracy, count_logs_between, count_practiced_sentences,
};
use crate::db::repo_fsrs::{count_cards, count_due_cards, count_reviews_between};
use crate::db::repo_materials::{count_visible_materials, count_visible_sentences};
use crate::db::repo_settings::{get_setting, KEY_STUDY_PREFERENCES, KEY_VACATION_DATES};
use crate::db::Database;
use crate::error::AppResult;
use crate::models::{LearningOverview, StudyActivityDay, StudyHeatmap};
use mimir_core::planner_engine::StudyPreferences;

/// Default number of Monday-first week columns in the study heatmap (a full year).
pub const DEFAULT_HEATMAP_WEEKS: u32 = 53;
/// Hard upper bound for the heatmap window; requests above this are clamped to 53.
const MAX_HEATMAP_WEEKS: u32 = 53;

/// Local calendar-day bounds `[start_ms, end_ms)` containing `now_ms`.
pub fn today_bounds(now_ms: i64) -> (i64, i64, NaiveDate) {
    let now_local: DateTime<Local> = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let today = now_local.date_naive();
    let start = today
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| naive.and_local_timezone(Local).earliest())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(now_ms);
    let end = (today + ChronoDuration::days(1))
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| naive.and_local_timezone(Local).earliest())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(now_ms + 86_400_000);
    (start, end, today)
}

/// Count consecutive activity days ending today, treating vacation days as
/// transparent bridges that freeze (preserve) the streak without inflating it.
pub fn streak_from_dates_with_vacation(
    dates: &HashSet<NaiveDate>,
    vacation_dates: &HashSet<NaiveDate>,
    today: NaiveDate,
) -> i64 {
    let mut cursor = today;
    // Walk back through today / yesterday if protected by vacation or grace window
    let mut found_start = false;
    for _ in 0..366 {
        if dates.contains(&cursor) {
            found_start = true;
            break;
        }
        if vacation_dates.contains(&cursor) {
            match cursor.pred_opt() {
                Some(prev) => cursor = prev,
                None => break,
            }
            continue;
        }
        // Standard grace window: if today has no activity yet, check yesterday once.
        if cursor == today {
            if let Some(yesterday) = today.pred_opt() {
                if dates.contains(&yesterday) {
                    cursor = yesterday;
                    found_start = true;
                    break;
                }
                if vacation_dates.contains(&yesterday) {
                    cursor = yesterday;
                    continue;
                }
            }
        }
        break;
    }
    if !found_start {
        return 0;
    }
    let mut streak = 0_i64;
    for _ in 0..3660 {
        if dates.contains(&cursor) {
            streak += 1;
        } else if !vacation_dates.contains(&cursor) {
            break;
        }
        match cursor.pred_opt() {
            Some(previous) => cursor = previous,
            None => break,
        }
    }
    streak
}

/// Count consecutive activity days ending today. If there is no activity
/// today, a streak ending yesterday is still shown as active (typical study
/// streak behaviour); a gap of a full day resets it to 0.
pub fn streak_from_dates(dates: &HashSet<NaiveDate>, today: NaiveDate) -> i64 {
    streak_from_dates_with_vacation(dates, &HashSet::new(), today)
}

fn load_vacation_dates(conn: &rusqlite::Connection, now_ms: i64) -> HashSet<NaiveDate> {
    let mut set = HashSet::new();
    if let Ok(Some(raw)) = get_setting(conn, KEY_VACATION_DATES) {
        if let Ok(items) = serde_json::from_str::<Vec<String>>(&raw) {
            for item in items {
                if let Ok(date) = NaiveDate::parse_from_str(item.trim(), "%Y-%m-%d") {
                    set.insert(date);
                }
            }
        }
    }
    // Also mark today if an active pause covers now_ms.
    if let Ok(Some(raw_prefs)) = get_setting(conn, KEY_STUDY_PREFERENCES) {
        if let Ok(prefs) = serde_json::from_str::<StudyPreferences>(&raw_prefs) {
            if let Some(until) = prefs.pause_until_ts_ms {
                if now_ms < until {
                    let (_, _, today) = today_bounds(now_ms);
                    set.insert(today);
                }
            }
        }
    }
    set
}

pub fn overview(db: &Database, now_ms: i64) -> AppResult<LearningOverview> {
    let (start, end, today) = today_bounds(now_ms);
    db.with_read(|conn| {
        let timestamps = all_activity_timestamps(conn)?;
        let dates: HashSet<NaiveDate> = timestamps
            .into_iter()
            .filter_map(|ms| {
                Local
                    .timestamp_millis_opt(ms)
                    .single()
                    .map(|dt| dt.date_naive())
            })
            .collect();
        let vacation_dates = load_vacation_dates(conn, now_ms);
        let raw_average = average_accuracy(conn)?;
        let average_accuracy = (raw_average * 10.0).round() / 10.0;
        Ok(LearningOverview {
            due_count: count_due_cards(conn, now_ms)?,
            total_cards: count_cards(conn)?,
            total_materials: count_visible_materials(conn)?,
            total_sentences: count_visible_sentences(conn)?,
            practiced_sentences: count_practiced_sentences(conn)?,
            today_dictations: count_logs_between(conn, start, end)?,
            today_reviews: count_reviews_between(conn, start, end)?,
            streak_days: streak_from_dates_with_vacation(&dates, &vacation_dates, today),
            average_accuracy,
        })
    })
}

/// Build the GitHub-style learning-intensity heatmap for the `weeks` Monday-first
/// week columns ending on the local calendar day containing `now_ms`.
///
/// `weeks` defaults to [`DEFAULT_HEATMAP_WEEKS`] (53) when `None` and is clamped
/// to `1..=53`. The range always starts on a Monday and ends today (inclusive):
/// it contains `(weeks - 1) * 7 + weekday_index(today) + 1` days, so with 53
/// weeks a Sunday yields 371 days and a Monday 365. Only the final week column
/// can be partial; the backend never pads it with future days (the UI does).
/// Every calendar day in the range appears exactly once, ascending, zero-filled.
///
/// Activity is the unified stream of dictation attempts, FSRS reviews, writing
/// submissions, the learner's own speaking turns and pronunciation drills, each
/// bucketed by local calendar date; events outside the range are ignored.
/// `current_streak` uses the overview rule (a run may end today or yesterday),
/// while `longest_streak` is the longest active run inside the returned range.
pub fn heatmap(db: &Database, weeks: Option<u32>, now_ms: i64) -> AppResult<StudyHeatmap> {
    let requested_weeks = weeks
        .unwrap_or(DEFAULT_HEATMAP_WEEKS)
        .clamp(1, MAX_HEATMAP_WEEKS);
    let (_, _, today) = today_bounds(now_ms);
    let today_offset = i64::from(today.weekday().num_days_from_monday());
    // Monday of the current week, minus the full weeks that precede it.
    let start = today - ChronoDuration::days(today_offset + i64::from(requested_weeks - 1) * 7);
    let total_days = (today - start).num_days() + 1;
    let actual_weeks = u32::try_from((total_days + 6) / 7).unwrap_or(requested_weeks);

    let (events, vacation_dates) = db.with_read(|conn| {
        let ev = all_learning_events(conn)?;
        let vac = load_vacation_dates(conn, now_ms);
        Ok((ev, vac))
    })?;
    let mut days: Vec<StudyActivityDay> = (0..total_days)
        .map(|offset| {
            let date = start + ChronoDuration::days(offset);
            StudyActivityDay {
                date: date.format("%Y-%m-%d").to_string(),
                count: 0,
                dictation: 0,
                review: 0,
                writing: 0,
                speaking: 0,
                pronunciation: 0,
                is_vacation: vacation_dates.contains(&date),
            }
        })
        .collect();

    for event in &events {
        let Some(local) = Local.timestamp_millis_opt(event.timestamp_ms).single() else {
            continue;
        };
        let offset = (local.date_naive() - start).num_days();
        if !(0..total_days).contains(&offset) {
            // Before the first Monday or after today (the range is contiguous).
            continue;
        }
        let Some(day) = days.get_mut(offset as usize) else {
            continue;
        };
        match event.kind {
            ActivityKind::Dictation => day.dictation += 1,
            ActivityKind::Review => day.review += 1,
            ActivityKind::Writing => day.writing += 1,
            ActivityKind::Speaking => day.speaking += 1,
            ActivityKind::Pronunciation => day.pronunciation += 1,
        }
        day.count += 1;
    }

    let mut active_dates = HashSet::new();
    let mut total_activities = 0_i64;
    let mut active_days = 0_i64;
    let mut max_day_count = 0_i64;
    let mut longest_streak = 0_i64;
    let mut run = 0_i64;
    for (offset, day) in days.iter().enumerate() {
        total_activities += day.count;
        max_day_count = max_day_count.max(day.count);
        if day.count > 0 {
            active_days += 1;
            run += 1;
            longest_streak = longest_streak.max(run);
            active_dates.insert(start + ChronoDuration::days(offset as i64));
        } else if !day.is_vacation {
            run = 0;
        }
    }
    let current_streak = streak_from_dates_with_vacation(&active_dates, &vacation_dates, today);

    Ok(StudyHeatmap {
        weeks: actual_weeks,
        start_date: start.format("%Y-%m-%d").to_string(),
        end_date: today.format("%Y-%m-%d").to_string(),
        total_activities,
        active_days,
        current_streak,
        longest_streak,
        max_day_count,
        days,
    })
}
