//! Pure functional mastery analytics models and 3-key review rating kernel.
//!
//! Compile-time boundary guarantee:
//! - Zero filesystem I/O
//! - Zero SQLite / database access
//! - Zero Tauri runtime dependency
//! - Zero system clock calls (`now_ms` is always passed explicitly)
//! - Zero `unwrap()`, `expect()`, `panic!()`, or bare indexing/slicing

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::fsrs_engine::{forgetting_curve, DAY_MS};

/// Default mild Beta prior parameters (`alpha0 = 2.0, beta0 = 2.0`) to avoid
/// misleading 0% / 100% swings on tiny sample counts.
pub const DEFAULT_BETA_ALPHA: f64 = 2.0;
pub const DEFAULT_BETA_BETA: f64 = 2.0;
/// Threshold below which question-type mastery is tagged as low confidence.
pub const LOW_CONFIDENCE_MIN_SAMPLES: usize = 10;
/// Default EWMA smoothing factor (`alpha = 0.25`).
pub const DEFAULT_EWMA_ALPHA: f64 = 0.25;
/// Initial user Elo rating for Reading and Listening tracks.
pub const DEFAULT_INITIAL_ELO: f64 = 1300.0;
/// Standard Elo K-factor for practice updates.
pub const DEFAULT_ELO_K: f64 = 32.0;
/// Computer-based IELTS reading pacing benchmark (minutes per passage).
pub const READING_BENCHMARK_MIN: f64 = 20.0;

// ---------------------------------------------------------------------------
// 3-Key Review Rating (`遗忘 / 模糊 / 掌握`)
// ---------------------------------------------------------------------------

/// Simplified 3-button review rating eliminating `Good` vs `Easy` fatigue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRating {
    /// 遗忘 -> FSRS 1 (Again)
    Forgot,
    /// 模糊 -> FSRS 2 (Hard)
    Fuzzy,
    /// 掌握 -> FSRS 3 (Good)
    Mastered,
}

impl ReviewRating {
    /// Map to underlying FSRS-4.5 numeric rating (`1..=3`).
    pub fn to_fsrs_rating(self) -> u8 {
        match self {
            Self::Forgot => 1,
            Self::Fuzzy => 2,
            Self::Mastered => 3,
        }
    }

    /// Map a numeric FSRS rating (`1..=4`, where legacy `4` folds into `Mastered`)
    /// into the 3-key model.
    pub fn from_fsrs_rating(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Forgot),
            2 => Some(Self::Fuzzy),
            3 | 4 => Some(Self::Mastered),
            _ => None,
        }
    }
}

impl TryFrom<u8> for ReviewRating {
    type Error = String;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::from_fsrs_rating(value)
            .ok_or_else(|| format!("invalid review rating {value}: expected 1, 2, or 3"))
    }
}

// ---------------------------------------------------------------------------
// 2.1 Bayesian Smoothed Mastery
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BayesianMastery {
    pub correct: usize,
    pub total: usize,
    /// Raw accuracy in `[0.0, 1.0]` (`0.0` when `total == 0`).
    pub raw_accuracy: f64,
    /// Smoothed mastery `(c + alpha0) / (n + alpha0 + beta0)` in `[0.0, 1.0]`.
    pub smoothed_mastery: f64,
    /// `true` when `total < 10`.
    pub low_confidence: bool,
}

/// Compute Beta-smoothed mastery `(c + alpha0) / (n + alpha0 + beta0)`.
/// Zero-division safe for `total == 0` and non-finite / negative priors.
pub fn bayesian_mastery(correct: usize, total: usize, alpha0: f64, beta0: f64) -> BayesianMastery {
    let safe_correct = correct.min(total);
    let safe_alpha = if alpha0.is_finite() && alpha0 > 0.0 {
        alpha0
    } else {
        DEFAULT_BETA_ALPHA
    };
    let safe_beta = if beta0.is_finite() && beta0 > 0.0 {
        beta0
    } else {
        DEFAULT_BETA_BETA
    };

    let raw_accuracy = if total == 0 {
        0.0
    } else {
        (safe_correct as f64 / total as f64).clamp(0.0, 1.0)
    };
    let denom = total as f64 + safe_alpha + safe_beta;
    let smoothed = if denom > 0.0 && denom.is_finite() {
        ((safe_correct as f64 + safe_alpha) / denom).clamp(0.0, 1.0)
    } else {
        0.5
    };

    BayesianMastery {
        correct: safe_correct,
        total,
        raw_accuracy,
        smoothed_mastery: smoothed,
        low_confidence: total < LOW_CONFIDENCE_MIN_SAMPLES,
    }
}

// ---------------------------------------------------------------------------
// 2.2 EWMA & Band Conversion
// ---------------------------------------------------------------------------

/// Compute Exponentially Weighted Moving Average over chronological samples:
/// `S_0 = x_0`, `S_t = alpha * x_t + (1 - alpha) * S_{t-1}`.
pub fn compute_ewma(series: &[f64], alpha: f64) -> Vec<f64> {
    let safe_alpha = if alpha.is_finite() && alpha > 0.0 && alpha <= 1.0 {
        alpha
    } else {
        DEFAULT_EWMA_ALPHA
    };
    let mut out = Vec::with_capacity(series.len());
    let mut prev: Option<f64> = None;
    for &raw in series {
        if !raw.is_finite() {
            continue;
        }
        let next = match prev {
            Some(p) => safe_alpha * raw + (1.0 - safe_alpha) * p,
            None => raw,
        };
        prev = Some(next);
        out.push(next);
    }
    out
}

/// Convert an accuracy ratio in `[0.0, 1.0]` to an IELTS estimated Band in `[4.5, 9.0]`.
pub fn accuracy_to_ielts_band(accuracy: f64) -> f64 {
    if !accuracy.is_finite() {
        return 4.5;
    }
    let clamped = accuracy.clamp(0.0, 1.0);
    round1((4.5 + clamped * 4.5).clamp(4.5, 9.0))
}

/// Compute recent Band delta over the last `lookback` points (e.g. 7 sessions).
pub fn recent_band_delta(ewma_bands: &[f64], lookback: usize) -> f64 {
    let Some(&latest) = ewma_bands.last() else {
        return 0.0;
    };
    if ewma_bands.len() < 2 {
        return 0.0;
    }
    let step = lookback.max(1);
    let baseline_idx = ewma_bands.len().saturating_sub(step + 1);
    let baseline = ewma_bands.get(baseline_idx).copied().unwrap_or(latest);
    if latest.is_finite() && baseline.is_finite() {
        round1(latest - baseline)
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// 2.3 Score-Impact / ROI Model
// ---------------------------------------------------------------------------

/// IELTS exam-frequency weight `W_k` for each canonical question type.
pub fn question_type_exam_weight(question_type: &str) -> f64 {
    match normalize_question_type_key(question_type).as_str() {
        "fill_blank" => 1.00,
        "tfng" => 0.95,
        "matching" => 0.90,
        "ynng" => 0.85,
        "single_choice" => 0.80,
        "multi_choice" => 0.72,
        "short_answer" => 0.62,
        "map_label" => 0.55,
        _ => 0.65,
    }
}

/// Normalize database / telemetry question-type identifiers into canonical keys.
pub fn normalize_question_type_key(raw: &str) -> String {
    let lowered = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    match lowered.as_str() {
        "multiple_choice" | "multi_choice" | "mcq_multi" => "multi_choice".to_string(),
        "mcq" | "single_choice" | "choice" => "single_choice".to_string(),
        "true_false_not_given" | "tfng" => "tfng".to_string(),
        "yes_no_not_given" | "ynng" => "ynng".to_string(),
        "fill_in_blank" | "gap_fill" | "completion" | "fill_blank" => "fill_blank".to_string(),
        "match" | "heading_match" | "matching" => "matching".to_string(),
        "short_answer" | "short" => "short_answer".to_string(),
        "map" | "diagram" | "map_label" => "map_label".to_string(),
        other => other.to_string(),
    }
}

/// Sample confidence factor `Conf(n) = min(1.0, n / 10.0)`.
pub fn sample_confidence(sample_count: usize) -> f64 {
    ((sample_count as f64) / (LOW_CONFIDENCE_MIN_SAMPLES as f64)).clamp(0.0, 1.0)
}

/// Score-impact ROI: `ROI_k = W_k * (1 - S_{t,k}) * Conf(n_k)`.
pub fn compute_question_type_roi(
    question_type: &str,
    ewma_accuracy: f64,
    sample_count: usize,
) -> f64 {
    let w = question_type_exam_weight(question_type);
    let safe_acc = if ewma_accuracy.is_finite() {
        ewma_accuracy.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let conf = sample_confidence(sample_count);
    round3(w * (1.0 - safe_acc) * conf)
}

// ---------------------------------------------------------------------------
// 2.4 Difficulty-Weighted Elo & FSRS Effective Mastered Vocab
// ---------------------------------------------------------------------------

/// Preset difficulty rating for IELTS Reading passages (`P1=1200, P2=1350, P3=1500`).
pub fn reading_passage_difficulty(unit_label: &str) -> f64 {
    let lower = unit_label.to_ascii_lowercase();
    if lower.contains("passage 3") || lower.contains("p3") || lower.contains("section 3") {
        1500.0
    } else if lower.contains("passage 1") || lower.contains("p1") || lower.contains("section 1") {
        1200.0
    } else {
        1350.0
    }
}

/// Preset difficulty rating for IELTS Listening parts
/// (`Part1=1150, Part2=1300, Part3=1450, Part4=1550`).
pub fn listening_part_difficulty(unit_label: &str) -> f64 {
    let lower = unit_label.to_ascii_lowercase();
    if lower.contains("part 4") || lower.contains("section 4") || lower.contains("s4") {
        1550.0
    } else if lower.contains("part 3") || lower.contains("section 3") || lower.contains("s3") {
        1450.0
    } else if lower.contains("part 1") || lower.contains("section 1") || lower.contains("s1") {
        1150.0
    } else {
        1300.0
    }
}

/// Standard Elo update:
/// `E_expected = 1 / (1 + 10^((D_item - E_user) / 400))`
/// `E_next = E_user + K * (actual_score - E_expected)`.
pub fn update_elo(user_elo: f64, item_difficulty: f64, actual_score: f64, k_factor: f64) -> f64 {
    let safe_elo = if user_elo.is_finite() {
        user_elo
    } else {
        DEFAULT_INITIAL_ELO
    };
    let safe_diff = if item_difficulty.is_finite() {
        item_difficulty
    } else {
        DEFAULT_INITIAL_ELO
    };
    let safe_score = if actual_score.is_finite() {
        actual_score.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let safe_k = if k_factor.is_finite() && k_factor > 0.0 {
        k_factor
    } else {
        DEFAULT_ELO_K
    };
    let exponent = ((safe_diff - safe_elo) / 400.0).clamp(-10.0, 10.0);
    let expected = 1.0 / (1.0 + 10.0_f64.powf(exponent));
    round1(safe_elo + safe_k * (safe_score - expected))
}

/// Map a user Elo score (anchored at `1300 -> 6.5`, `1550 -> 8.0`) into IELTS Band `[4.5, 9.0]`.
pub fn elo_to_ielts_band(elo: f64) -> f64 {
    if !elo.is_finite() {
        return 6.0;
    }
    let band = 6.5 + (elo - 1300.0) / 165.0;
    round1(band.clamp(4.5, 9.0))
}

// ---------------------------------------------------------------------------
// Input & Output Report DTOs
// ---------------------------------------------------------------------------

/// Chronological answer event input for Bayesian mastery + EWMA + ROI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerHistoryInput {
    pub module: String,
    pub question_type: String,
    pub is_correct: bool,
    pub created_at_ms: i64,
}

/// Practice session input for Reading / Listening Elo updates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EloAttemptInput {
    pub module: String,
    pub unit_label: String,
    /// Accuracy in `[0.0, 1.0]`.
    pub score_ratio: f64,
    pub created_at_ms: i64,
}

/// Minimal FSRS card fields needed to compute `EffectiveMastered(t) = sum R_i(t)`
/// and the 7-day projected review load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsrsCardMetricInput {
    pub card_id: String,
    pub stability: f64,
    pub due_at: i64,
    pub last_review_at: Option<i64>,
    pub state: i64,
    pub lapses: i64,
}

/// Per-passage reading attempt for pacing trend (minutes/passage vs 20-min line).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPacingInput {
    pub attempt_id: String,
    pub title: String,
    pub unit_label: String,
    pub elapsed_sec: i64,
    pub correct_count: i64,
    pub total_count: i64,
    pub created_at_ms: i64,
}

/// Strict mock session input (listening / reading / writing / overall).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockScoreInput {
    pub session_id: String,
    pub title: String,
    pub module: String,
    pub started_at_ms: i64,
    pub estimated_band: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionTypeMastery {
    pub question_type: String,
    pub correct: usize,
    pub total: usize,
    pub wrong: usize,
    pub raw_accuracy_pct: f64,
    pub smoothed_mastery_pct: f64,
    pub ewma_accuracy_pct: f64,
    pub low_confidence: bool,
    pub exam_weight: f64,
    pub roi_score: f64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayLoadPoint {
    /// Day offset from today (`0` = today including overdue, `1..=6` = future days).
    pub day_offset: u8,
    pub due_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsrsVocabMasterySummary {
    pub total_cards: usize,
    pub reviewed_cards: usize,
    /// `sum_i R_i(t)` across reviewed cards.
    pub effective_mastered: f64,
    pub due_now_count: usize,
    pub leech_count: usize,
    /// 7-day forecast (index 0 = today/overdue, indices 1..6 = next 6 days).
    pub next_7_days_load: Vec<DayLoadPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPacingPoint {
    pub attempt_id: String,
    pub title: String,
    pub unit_label: String,
    pub elapsed_minutes: f64,
    pub accuracy_pct: f64,
    pub created_at_ms: i64,
    pub over_benchmark: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockTrendPoint {
    pub session_id: String,
    pub title: String,
    pub module: String,
    pub started_at_ms: i64,
    pub estimated_band: f64,
    pub ewma_band: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimatedBandSummary {
    pub estimated_band: f64,
    pub recent_band_delta: f64,
    pub reading_elo: f64,
    pub listening_elo: f64,
    pub reading_band: f64,
    pub listening_band: f64,
    pub sample_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyHeartbeatInput {
    pub module: String,
    pub duration_ms: i64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleStudyTime {
    pub module: String,
    pub minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyTimeSummary {
    /// Fuzzy effective study minutes today (excludes idle/AFK time).
    pub today_minutes: u32,
    /// Total effective study minutes in the selected window (7/30/90 days).
    pub window_minutes: u32,
    /// Average effective minutes per active study day in the window.
    pub daily_avg_minutes: u32,
    /// Number of days in the window with at least 1 effective minute.
    pub active_days: u32,
    /// Effective minutes grouped by study module (sorted descending).
    pub by_module: Vec<ModuleStudyTime>,
}

/// Unified mastery analytics payload consumed by the 4-module Analytics view
/// and the cross-module Study Planner engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MasteryAnalyticsReport {
    pub band_summary: EstimatedBandSummary,
    pub vocab_mastery: FsrsVocabMasterySummary,
    /// All question types sorted by ROI descending (for Top-3 priorities & horizontal bars).
    pub question_type_mastery: Vec<QuestionTypeMastery>,
    /// Top 3 highest-ROI question types to focus on this week.
    pub top_roi_priorities: Vec<QuestionTypeMastery>,
    pub reading_pacing_trend: Vec<ReadingPacingPoint>,
    pub reading_benchmark_min: f64,
    pub mock_trend: Vec<MockTrendPoint>,
    #[serde(default)]
    pub study_time: StudyTimeSummary,
}

const MAX_HEARTBEAT_MS: i64 = 120_000;
const MAX_DAILY_STUDY_MS: i64 = 12 * 3_600_000;
const MAX_FALLBACK_DAILY_SECS: i64 = 3 * 3_600;

/// Aggregate effective study time from anti-idle heartbeats (and fallback completed
/// practice durations for historical days without heartbeats).
pub fn compute_study_time_summary(
    heartbeats: &[StudyHeartbeatInput],
    fallback_daily_secs: &[(i64, i64)],
    today_start_ms: i64,
) -> StudyTimeSummary {
    let mut daily_ms: BTreeMap<i64, i64> = BTreeMap::new();
    let mut module_ms: BTreeMap<String, i64> = BTreeMap::new();

    for hb in heartbeats {
        let clamped = hb.duration_ms.clamp(0, MAX_HEARTBEAT_MS);
        if clamped == 0 {
            continue;
        }
        let day_idx = hb
            .created_at_ms
            .saturating_sub(today_start_ms)
            .div_euclid(DAY_MS);
        let entry = daily_ms.entry(day_idx).or_insert(0);
        *entry = entry.saturating_add(clamped).min(MAX_DAILY_STUDY_MS);

        let mod_key = normalize_study_module(&hb.module);
        if !mod_key.is_empty() {
            let m_entry = module_ms.entry(mod_key).or_insert(0);
            *m_entry = m_entry.saturating_add(clamped);
        }
    }

    // Backfill historical days that have completed practice logs but no heartbeat yet.
    for &(day_idx, raw_secs) in fallback_daily_secs {
        if daily_ms.contains_key(&day_idx) || raw_secs <= 0 {
            continue;
        }
        let ms = raw_secs
            .clamp(0, MAX_FALLBACK_DAILY_SECS)
            .saturating_mul(1_000);
        daily_ms.insert(day_idx, ms);
    }

    let today_ms = daily_ms.get(&0).copied().unwrap_or(0);
    let today_minutes = ms_to_fuzzy_minutes(today_ms);

    let mut total_ms: i64 = 0;
    let mut active_days: u32 = 0;
    for &ms in daily_ms.values() {
        total_ms = total_ms.saturating_add(ms);
        if ms >= 30_000 {
            active_days = active_days.saturating_add(1);
        }
    }
    let window_minutes = ms_to_fuzzy_minutes(total_ms);
    let daily_avg_minutes = if active_days > 0 {
        ((window_minutes as f64) / (active_days as f64)).round() as u32
    } else {
        0
    };

    let mut by_module: Vec<ModuleStudyTime> = module_ms
        .into_iter()
        .filter_map(|(module, ms)| {
            let mins = ms_to_fuzzy_minutes(ms);
            if mins > 0 {
                Some(ModuleStudyTime {
                    module,
                    minutes: mins,
                })
            } else {
                None
            }
        })
        .collect();
    by_module.sort_by(|a, b| {
        b.minutes
            .cmp(&a.minutes)
            .then_with(|| a.module.cmp(&b.module))
    });

    StudyTimeSummary {
        today_minutes,
        window_minutes,
        daily_avg_minutes,
        active_days,
        by_module,
    }
}

fn ms_to_fuzzy_minutes(ms: i64) -> u32 {
    if ms < 30_000 {
        return 0;
    }
    ((ms as f64) / 60_000.0).round().max(1.0) as u32
}

fn normalize_study_module(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "books" | "reading" => "reading".to_string(),
        "listening" => "listening".to_string(),
        "vocab" => "vocab".to_string(),
        "writing" => "writing".to_string(),
        "speaking" => "speaking".to_string(),
        "plan" | "review" => "review".to_string(),
        "syntax" => "syntax".to_string(),
        "mock" => "mock".to_string(),
        _ => String::new(),
    }
}

/// Compute FSRS effective mastered vocabulary count (`sum R_i(t)`) and 7-day due load.
pub fn compute_fsrs_vocab_mastery(
    cards: &[FsrsCardMetricInput],
    now_ms: i64,
) -> FsrsVocabMasterySummary {
    let mut effective_mastered = 0.0_f64;
    let mut reviewed_cards = 0usize;
    let mut due_now_count = 0usize;
    let mut leech_count = 0usize;
    let mut daily_counts = [0usize; 7];

    for card in cards {
        if card.lapses >= 4 {
            leech_count += 1;
        }
        if card.due_at <= now_ms {
            due_now_count += 1;
            if let Some(slot) = daily_counts.get_mut(0) {
                *slot += 1;
            }
        } else {
            let delta = card.due_at.saturating_sub(now_ms);
            let day_idx = (delta / DAY_MS) as usize;
            if day_idx < 7 {
                if let Some(slot) = daily_counts.get_mut(day_idx) {
                    *slot += 1;
                }
            }
        }

        if card.state != 0 && card.stability.is_finite() && card.stability > 0.0 {
            reviewed_cards += 1;
            let elapsed_days = match card.last_review_at {
                Some(last) if now_ms > last => {
                    (now_ms.saturating_sub(last) as f64) / (DAY_MS as f64)
                }
                _ => 0.0,
            };
            let r = forgetting_curve(elapsed_days, card.stability);
            if r.is_finite() {
                effective_mastered += r.clamp(0.0, 1.0);
            }
        }
    }

    let next_7_days_load = daily_counts
        .iter()
        .enumerate()
        .map(|(idx, &due_count)| DayLoadPoint {
            day_offset: idx as u8,
            due_count,
        })
        .collect();

    FsrsVocabMasterySummary {
        total_cards: cards.len(),
        reviewed_cards,
        effective_mastered: round1(effective_mastered),
        due_now_count,
        leech_count,
        next_7_days_load,
    }
}

/// Aggregate all 5 pure statistical models into a single [`MasteryAnalyticsReport`].
pub fn compute_mastery_analytics(
    answers: &[AnswerHistoryInput],
    elo_attempts: &[EloAttemptInput],
    fsrs_cards: &[FsrsCardMetricInput],
    reading_pacing: &[ReadingPacingInput],
    strict_mocks: &[MockScoreInput],
    now_ms: i64,
) -> MasteryAnalyticsReport {
    // 1. Group chronological answers by canonical question type
    let mut by_qtype: BTreeMap<String, Vec<(i64, bool)>> = BTreeMap::new();
    for ans in answers {
        let key = normalize_question_type_key(&ans.question_type);
        if key.is_empty() {
            continue;
        }
        by_qtype
            .entry(key)
            .or_default()
            .push((ans.created_at_ms, ans.is_correct));
    }

    let mut question_type_mastery: Vec<QuestionTypeMastery> = Vec::with_capacity(by_qtype.len());
    for (qtype, mut events) in by_qtype {
        events.sort_by_key(|(ts, _)| *ts);
        let total = events.len();
        let correct = events.iter().filter(|(_, ok)| *ok).count();
        let wrong = total.saturating_sub(correct);
        let bayes = bayesian_mastery(correct, total, DEFAULT_BETA_ALPHA, DEFAULT_BETA_BETA);
        let series: Vec<f64> = events
            .iter()
            .map(|(_, ok)| if *ok { 1.0 } else { 0.0 })
            .collect();
        let ewma_vals = compute_ewma(&series, DEFAULT_EWMA_ALPHA);
        let ewma_acc = ewma_vals.last().copied().unwrap_or(bayes.smoothed_mastery);
        let exam_weight = question_type_exam_weight(&qtype);
        let roi_score = compute_question_type_roi(&qtype, ewma_acc, total);

        let reason = if bayes.low_confidence {
            format!("样本偏少 (n={total})，建议先补充练习建立基准")
        } else if ewma_acc < 0.65 {
            format!(
                "考频权重高且近期正确率偏低（{}%），提分空间最大",
                round1(ewma_acc * 100.0)
            )
        } else if ewma_acc < 0.80 {
            format!(
                "已有基础但仍有失分（{}%），专项巩固见效快",
                round1(ewma_acc * 100.0)
            )
        } else {
            format!(
                "当前掌握较稳（{}%），保持定期抽查即可",
                round1(ewma_acc * 100.0)
            )
        };

        question_type_mastery.push(QuestionTypeMastery {
            question_type: qtype,
            correct,
            total,
            wrong,
            raw_accuracy_pct: round1(bayes.raw_accuracy * 100.0),
            smoothed_mastery_pct: round1(bayes.smoothed_mastery * 100.0),
            ewma_accuracy_pct: round1(ewma_acc * 100.0),
            low_confidence: bayes.low_confidence,
            exam_weight,
            roi_score,
            reason,
        });
    }

    question_type_mastery.sort_by(|a, b| {
        b.roi_score
            .total_cmp(&a.roi_score)
            .then_with(|| a.smoothed_mastery_pct.total_cmp(&b.smoothed_mastery_pct))
            .then_with(|| a.question_type.cmp(&b.question_type))
    });

    let top_roi_priorities: Vec<QuestionTypeMastery> =
        question_type_mastery.iter().take(3).cloned().collect();

    // 2. Reading & Listening difficulty-weighted Elo
    let mut sorted_elo = elo_attempts.to_vec();
    sorted_elo.sort_by_key(|a| a.created_at_ms);

    let mut reading_elo = DEFAULT_INITIAL_ELO;
    let mut listening_elo = DEFAULT_INITIAL_ELO;
    let mut reading_samples = 0usize;
    let mut listening_samples = 0usize;
    let mut overall_band_history: Vec<f64> = Vec::new();

    for attempt in &sorted_elo {
        let mod_lower = attempt.module.trim().to_ascii_lowercase();
        if mod_lower == "reading" {
            let diff = reading_passage_difficulty(&attempt.unit_label);
            reading_elo = update_elo(reading_elo, diff, attempt.score_ratio, DEFAULT_ELO_K);
            reading_samples += 1;
            overall_band_history.push(elo_to_ielts_band(reading_elo));
        } else if mod_lower == "listening" {
            let diff = listening_part_difficulty(&attempt.unit_label);
            listening_elo = update_elo(listening_elo, diff, attempt.score_ratio, DEFAULT_ELO_K);
            listening_samples += 1;
            overall_band_history.push(elo_to_ielts_band(listening_elo));
        }
    }

    // 3. Strict mock trend with EWMA smoothed curve
    let mut sorted_mocks: Vec<MockScoreInput> = strict_mocks
        .iter()
        .filter(|m| m.estimated_band.is_finite())
        .cloned()
        .collect();
    sorted_mocks.sort_by_key(|m| m.started_at_ms);

    let raw_mock_bands: Vec<f64> = sorted_mocks.iter().map(|m| m.estimated_band).collect();
    let mock_ewma = compute_ewma(&raw_mock_bands, DEFAULT_EWMA_ALPHA);

    let mock_trend: Vec<MockTrendPoint> = sorted_mocks
        .iter()
        .enumerate()
        .map(|(idx, m)| {
            let ewma_band = mock_ewma.get(idx).copied().unwrap_or(m.estimated_band);
            MockTrendPoint {
                session_id: m.session_id.clone(),
                title: m.title.clone(),
                module: m.module.clone(),
                started_at_ms: m.started_at_ms,
                estimated_band: round1(m.estimated_band),
                ewma_band: round1(ewma_band),
            }
        })
        .collect();

    // 4. Overall estimated Band (prefers mock EWMA + Elo blend, falls back cleanly)
    let reading_band = elo_to_ielts_band(reading_elo);
    let listening_band = elo_to_ielts_band(listening_elo);
    let total_samples = reading_samples + listening_samples + mock_trend.len();

    let (estimated_band, delta_band) = if !mock_ewma.is_empty() {
        let latest_mock = mock_ewma.last().copied().unwrap_or(6.0);
        let blended = if reading_samples + listening_samples > 0 {
            let elo_avg = match (reading_samples > 0, listening_samples > 0) {
                (true, true) => (reading_band + listening_band) / 2.0,
                (true, false) => reading_band,
                (false, true) => listening_band,
                (false, false) => latest_mock,
            };
            round1(latest_mock * 0.65 + elo_avg * 0.35)
        } else {
            round1(latest_mock)
        };
        (blended, recent_band_delta(&mock_ewma, 7))
    } else if !overall_band_history.is_empty() {
        let hist_ewma = compute_ewma(&overall_band_history, DEFAULT_EWMA_ALPHA);
        let latest = hist_ewma.last().copied().unwrap_or(6.0);
        (round1(latest), recent_band_delta(&hist_ewma, 7))
    } else if !answers.is_empty() {
        let mut sorted_answers = answers.to_vec();
        sorted_answers.sort_by_key(|a| a.created_at_ms);
        let seq: Vec<f64> = sorted_answers
            .iter()
            .map(|a| if a.is_correct { 1.0 } else { 0.0 })
            .collect();
        let ewma_acc = compute_ewma(&seq, DEFAULT_EWMA_ALPHA);
        let band_seq: Vec<f64> = ewma_acc
            .iter()
            .map(|&a| accuracy_to_ielts_band(a))
            .collect();
        let latest = band_seq.last().copied().unwrap_or(5.5);
        (round1(latest), recent_band_delta(&band_seq, 7))
    } else {
        (0.0, 0.0)
    };

    let band_summary = EstimatedBandSummary {
        estimated_band,
        recent_band_delta: delta_band,
        reading_elo: round1(reading_elo),
        listening_elo: round1(listening_elo),
        reading_band,
        listening_band,
        sample_count: total_samples,
    };

    // 5. FSRS effective mastered vocab + 7-day due pressure
    let vocab_mastery = compute_fsrs_vocab_mastery(fsrs_cards, now_ms);

    // 6. Per-passage reading pacing trend (minutes / passage vs 20-min line)
    let mut sorted_pacing = reading_pacing.to_vec();
    sorted_pacing.sort_by_key(|p| p.created_at_ms);
    let reading_pacing_trend: Vec<ReadingPacingPoint> = sorted_pacing
        .into_iter()
        .filter(|p| p.elapsed_sec > 0)
        .map(|p| {
            let mins = round1((p.elapsed_sec as f64) / 60.0);
            let acc = if p.total_count > 0 {
                round1((p.correct_count.max(0) as f64 / p.total_count as f64) * 100.0)
            } else {
                0.0
            };
            ReadingPacingPoint {
                attempt_id: p.attempt_id,
                title: p.title,
                unit_label: p.unit_label,
                elapsed_minutes: mins,
                accuracy_pct: acc,
                created_at_ms: p.created_at_ms,
                over_benchmark: mins > READING_BENCHMARK_MIN,
            }
        })
        .collect();

    MasteryAnalyticsReport {
        band_summary,
        vocab_mastery,
        question_type_mastery,
        top_roi_priorities,
        reading_pacing_trend,
        reading_benchmark_min: READING_BENCHMARK_MIN,
        mock_trend,
        study_time: StudyTimeSummary::default(),
    }
}

fn round1(value: f64) -> f64 {
    if value.is_finite() {
        (value * 10.0).round() / 10.0
    } else {
        0.0
    }
}

fn round3(value: f64) -> f64 {
    if value.is_finite() {
        (value * 1000.0).round() / 1000.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab_passage_parser::grade_dictation;

    #[test]
    fn bayesian_mastery_guards_zero_and_small_samples() {
        // n = 0 must never divide by zero and should return neutral prior 0.5
        let empty = bayesian_mastery(0, 0, DEFAULT_BETA_ALPHA, DEFAULT_BETA_BETA);
        assert!(empty.smoothed_mastery.is_finite());
        assert!((empty.smoothed_mastery - 0.5).abs() < 1e-6);
        assert!((empty.raw_accuracy - 0.0).abs() < 1e-6);
        assert!(empty.low_confidence);

        // n = 2, c = 0 must NOT output extreme 0% (prior pulls it to 2/6 = 33.3%)
        let small_zero = bayesian_mastery(0, 2, DEFAULT_BETA_ALPHA, DEFAULT_BETA_BETA);
        assert!(small_zero.smoothed_mastery > 0.30);
        assert!(small_zero.smoothed_mastery < 0.35);
        assert!(small_zero.low_confidence);

        // n = 10 clears low_confidence flag
        let enough = bayesian_mastery(8, 10, DEFAULT_BETA_ALPHA, DEFAULT_BETA_BETA);
        assert!(!enough.low_confidence);
        assert!((enough.smoothed_mastery - (10.0 / 14.0)).abs() < 1e-6);
    }

    #[test]
    fn ewma_reflects_recent_high_scores_and_p3_elo_rewards_difficulty() {
        // Early struggles followed by recent high scores lift EWMA well above early baseline
        let seq = [0.3, 0.35, 0.4, 0.85, 0.9, 0.92, 0.95];
        let ewma = compute_ewma(&seq, DEFAULT_EWMA_ALPHA);
        let first = ewma.first().copied().unwrap_or(0.0);
        let last = ewma.last().copied().unwrap_or(0.0);
        assert!(
            last > 0.72,
            "recent high scores should lift EWMA, got {last}"
        );
        assert!(last > first + 0.40);

        // Passage 3 (1500) at 70% for a 1300-Elo learner must INCREASE Elo,
        // because expected score against 1500 is only ~24%.
        let p3_diff = reading_passage_difficulty("Test 1 · Passage 3");
        assert!((p3_diff - 1500.0).abs() < 1e-6);
        let after_p3 = update_elo(1300.0, p3_diff, 0.70, DEFAULT_ELO_K);
        assert!(
            after_p3 > 1310.0,
            "70% on P3 (1500) must increase Elo above 1300, got {after_p3}"
        );

        // By contrast, 70% on Passage 1 (1200) for a 1300-Elo learner is near expected (~64%),
        // yielding a much smaller gain than P3 at 70%.
        let p1_diff = reading_passage_difficulty("Test 1 · Passage 1");
        let after_p1 = update_elo(1300.0, p1_diff, 0.70, DEFAULT_ELO_K);
        assert!(after_p3 > after_p1 + 10.0);
    }

    #[test]
    fn three_key_review_rating_maps_cleanly_with_dictation_grader() {
        assert_eq!(ReviewRating::Forgot.to_fsrs_rating(), 1);
        assert_eq!(ReviewRating::Fuzzy.to_fsrs_rating(), 2);
        assert_eq!(ReviewRating::Mastered.to_fsrs_rating(), 3);
        assert_eq!(
            ReviewRating::from_fsrs_rating(1),
            Some(ReviewRating::Forgot)
        );
        assert_eq!(ReviewRating::from_fsrs_rating(2), Some(ReviewRating::Fuzzy));
        assert_eq!(
            ReviewRating::from_fsrs_rating(3),
            Some(ReviewRating::Mastered)
        );

        // 0 hints Exact -> Mastered (3)
        let exact = grade_dictation("sustainably", Some("sustain"), "sustainably", 0);
        assert_eq!(
            exact.suggested_rating,
            ReviewRating::Mastered.to_fsrs_rating()
        );
        assert!(!exact.requeue_in_round);

        // 1 hint Exact -> Fuzzy (2)
        let exact_1_hint = grade_dictation("sustainably", Some("sustain"), "sustainably", 1);
        assert_eq!(
            exact_1_hint.suggested_rating,
            ReviewRating::Fuzzy.to_fsrs_rating()
        );

        // >= 2 hints Exact -> Forgot (1)
        let exact_2_hints = grade_dictation("sustainably", Some("sustain"), "sustainably", 2);
        assert_eq!(
            exact_2_hints.suggested_rating,
            ReviewRating::Forgot.to_fsrs_rating()
        );

        // LemmaOnly / MinorTypo -> Fuzzy (2)
        let lemma = grade_dictation("running", Some("run"), "run", 0);
        assert_eq!(lemma.suggested_rating, ReviewRating::Fuzzy.to_fsrs_rating());
        let typo = grade_dictation("environment", None, "enviroment", 0);
        assert_eq!(typo.suggested_rating, ReviewRating::Fuzzy.to_fsrs_rating());

        // Wrong / empty -> Forgot (1)
        let wrong = grade_dictation("environment", None, "apple", 0);
        assert_eq!(
            wrong.suggested_rating,
            ReviewRating::Forgot.to_fsrs_rating()
        );
        let empty = grade_dictation("environment", None, "", 0);
        assert_eq!(
            empty.suggested_rating,
            ReviewRating::Forgot.to_fsrs_rating()
        );
    }

    #[test]
    fn fsrs_effective_mastered_and_7day_load_work() {
        let now = 1_700_000_000_000_i64;
        let cards = vec![
            // Reviewed 10 days ago with S=10 => R = 0.9, due today
            FsrsCardMetricInput {
                card_id: "c1".into(),
                stability: 10.0,
                due_at: now - 1000,
                last_review_at: Some(now - 10 * DAY_MS),
                state: 2,
                lapses: 0,
            },
            // Reviewed just now with S=15 => R = 1.0, due in 3 days
            FsrsCardMetricInput {
                card_id: "c2".into(),
                stability: 15.0,
                due_at: now + 3 * DAY_MS + 1000,
                last_review_at: Some(now),
                state: 2,
                lapses: 5,
            },
            // Brand new card => does not add to effective_mastered
            FsrsCardMetricInput {
                card_id: "c3".into(),
                stability: 0.0,
                due_at: now,
                last_review_at: None,
                state: 0,
                lapses: 0,
            },
        ];

        let summary = compute_fsrs_vocab_mastery(&cards, now);
        assert_eq!(summary.total_cards, 3);
        assert_eq!(summary.reviewed_cards, 2);
        assert_eq!(summary.due_now_count, 2);
        assert_eq!(summary.leech_count, 1);
        assert!((summary.effective_mastered - 1.9).abs() < 0.05);
        assert_eq!(summary.next_7_days_load.len(), 7);
        assert_eq!(
            summary.next_7_days_load.first().map(|d| d.due_count),
            Some(2)
        );
        assert_eq!(
            summary.next_7_days_load.get(3).map(|d| d.due_count),
            Some(1)
        );
    }

    #[test]
    fn study_time_summary_clamps_outliers_and_aggregates_modules() {
        let today0 = 1_700_000_000_000_i64;
        let heartbeats = vec![
            // Normal 60s reading heartbeat today
            StudyHeartbeatInput {
                module: "books".into(),
                duration_ms: 60_000,
                created_at_ms: today0 + 10_000,
            },
            // Huge clock-skew heartbeat today -> clamped to 120s (2 min)
            StudyHeartbeatInput {
                module: "listening".into(),
                duration_ms: 9_999_999,
                created_at_ms: today0 + 90_000,
            },
            // Yesterday 5 min vocab
            StudyHeartbeatInput {
                module: "vocab".into(),
                duration_ms: 60_000,
                created_at_ms: today0 - DAY_MS + 10_000,
            },
            StudyHeartbeatInput {
                module: "vocab".into(),
                duration_ms: 60_000,
                created_at_ms: today0 - DAY_MS + 70_000,
            },
        ];
        // Day -2 has historical fallback (10 min); day 0 has heartbeat so fallback ignored
        let fallback = vec![(0, 3_600), (-2, 600)];
        let s = compute_study_time_summary(&heartbeats, &fallback, today0);
        assert_eq!(s.today_minutes, 3); // 1m + 2m clamped
        assert_eq!(s.window_minutes, 15); // 3m + 2m + 10m fallback
        assert_eq!(s.active_days, 3);
        assert_eq!(s.daily_avg_minutes, 5);
        assert_eq!(
            s.by_module.first().map(|m| m.module.as_str()),
            Some("listening")
        );
    }
}
