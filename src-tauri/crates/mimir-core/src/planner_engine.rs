//! Pure functional cross-module daily study planner engine.
//!
//! Compile-time boundary guarantee:
//! - Zero filesystem I/O
//! - Zero SQLite / database access
//! - Zero Tauri runtime dependency
//! - Zero system clock calls (`now_ms` is always passed explicitly)
//! - Time Honesty: NEVER mutates or shifts FSRS `due_at` timestamps during
//!   vacation/pause or backlog catch-up.

use serde::{Deserialize, Serialize};

use crate::analytics_models::QuestionTypeMastery;
use crate::fsrs_engine::{forgetting_curve, DAY_MS};

/// Threshold below which overdue cards are classified as dead/forgotten under
/// `CatchupStrategy::RescueOnly`.
pub const RESCUE_MIN_RETRIEVABILITY: f64 = 0.25;
/// Threshold of lapses at or above which a card is considered a leech card.
pub const LEECH_LAPSES_THRESHOLD: i64 = 4;
/// Minimum pending intensive-listening sentences to trigger an intensive drill block.
pub const INTENSIVE_QUEUE_TRIGGER_COUNT: usize = 5;
/// Minimum leech cards to trigger a stubborn-word story/review redirect block.
pub const LEECH_TRIGGER_COUNT: usize = 5;
/// Sprint stage interval cap in days (`<= 14`).
pub const SPRINT_MAX_INTERVAL_DAYS: u16 = 14;
/// Default EWMA alpha for personal velocity calibration.
pub const VELOCITY_EWMA_ALPHA: f64 = 0.2;

// ---------------------------------------------------------------------------
// Preferences & Configuration DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntensityPreset {
    /// 轻松维持 (R=0.85, 10 new, 40 rev)
    Light,
    /// 标准备考 (R=0.89, 20 new, 80 rev)
    #[default]
    Balanced,
    /// 考前强化 (R=0.93, 15 new [0 in Sprint], 120 rev, <=14d cap)
    Intensive,
    /// 自定义微调
    Custom,
}

impl IntensityPreset {
    pub fn target_retention(self, custom: Option<f64>) -> f64 {
        match self {
            Self::Light => 0.85,
            Self::Balanced => 0.89,
            Self::Intensive => 0.93,
            Self::Custom => custom
                .filter(|v| v.is_finite())
                .unwrap_or(0.89)
                .clamp(0.80, 0.94),
        }
    }

    pub fn default_daily_new_cap(self) -> u16 {
        match self {
            Self::Light => 10,
            Self::Balanced => 20,
            Self::Intensive => 15,
            Self::Custom => 20,
        }
    }

    pub fn default_daily_review_cap(self) -> u16 {
        match self {
            Self::Light => 40,
            Self::Balanced => 80,
            Self::Intensive => 120,
            Self::Custom => 80,
        }
    }

    pub fn default_max_interval_days(self) -> Option<u16> {
        match self {
            Self::Intensive => Some(SPRINT_MAX_INTERVAL_DAYS),
            Self::Light | Self::Balanced | Self::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchupStrategy {
    /// 温和分摊（默认 5 天，严格受限于 daily_review_cap）
    #[default]
    Gentle,
    /// 快速追平（临时提升上限 40%，集中 2-3 天消化）
    Fast,
    /// 轻装重开（只抢救 R >= 0.25，彻底忘光的回炉待学池）
    RescueOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyPreferences {
    #[serde(default)]
    pub intensity: IntensityPreset,
    #[serde(default = "default_daily_budget_min")]
    pub daily_budget_min: u16,
    #[serde(default = "default_daily_review_cap")]
    pub daily_review_cap: u16,
    #[serde(default = "default_daily_new_cap")]
    pub daily_new_cap: u16,
    #[serde(default = "default_catchup_spread_days")]
    pub catchup_spread_days: u8,
    #[serde(default)]
    pub pause_until_ts_ms: Option<i64>,
    #[serde(default)]
    pub custom_target_retention: Option<f64>,
    #[serde(default)]
    pub custom_max_interval_days: Option<u16>,
}

fn default_daily_budget_min() -> u16 {
    60
}
fn default_daily_review_cap() -> u16 {
    80
}
fn default_daily_new_cap() -> u16 {
    20
}
fn default_catchup_spread_days() -> u8 {
    5
}

impl Default for StudyPreferences {
    fn default() -> Self {
        Self {
            intensity: IntensityPreset::Balanced,
            daily_budget_min: default_daily_budget_min(),
            daily_review_cap: default_daily_review_cap(),
            daily_new_cap: default_daily_new_cap(),
            catchup_spread_days: default_catchup_spread_days(),
            pause_until_ts_ms: None,
            custom_target_retention: None,
            custom_max_interval_days: None,
        }
    }
}

impl StudyPreferences {
    /// Build preferences initialized from a preset while preserving budget/pause.
    pub fn from_preset(preset: IntensityPreset, daily_budget_min: u16) -> Self {
        Self {
            intensity: preset,
            daily_budget_min: daily_budget_min.clamp(10, 360),
            daily_review_cap: preset.default_daily_review_cap(),
            daily_new_cap: preset.default_daily_new_cap(),
            catchup_spread_days: default_catchup_spread_days(),
            pause_until_ts_ms: None,
            custom_target_retention: None,
            custom_max_interval_days: preset.default_max_interval_days(),
        }
    }

    pub fn sanitized(&self) -> Self {
        let mut copy = self.clone();
        copy.daily_budget_min = copy.daily_budget_min.clamp(10, 360);
        copy.daily_review_cap = copy.daily_review_cap.clamp(10, 500);
        copy.daily_new_cap = copy.daily_new_cap.clamp(0, 200);
        copy.catchup_spread_days = copy.catchup_spread_days.clamp(2, 14);
        copy.custom_target_retention = copy
            .custom_target_retention
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.80, 0.94));
        copy.custom_max_interval_days = copy.custom_max_interval_days.map(|d| d.clamp(3, 365));
        copy
    }
}

// ---------------------------------------------------------------------------
// Exam Stage State Machine & Velocity Calibration
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExamStage {
    /// `days_left > 45` or unset (30% retention / 30% weakness / 40% new input)
    Foundation,
    /// `15 <= days_left <= 45` (35% retention / 45% weakness / 20% new input)
    Improvement,
    /// `days_left <= 14` (40% retention with interval cap / 60% weakness / 0% new input)
    Sprint,
}

pub fn determine_exam_stage(days_left: Option<i64>) -> ExamStage {
    match days_left {
        Some(d) if d <= 14 => ExamStage::Sprint,
        Some(d) if d <= 45 => ExamStage::Improvement,
        _ => ExamStage::Foundation,
    }
}

/// Time split ratios `(retention, weakness, new_input)` summing to `1.0`.
pub fn exam_stage_ratios(stage: ExamStage) -> (f64, f64, f64) {
    match stage {
        ExamStage::Foundation => (0.30, 0.30, 0.40),
        ExamStage::Improvement => (0.35, 0.45, 0.20),
        ExamStage::Sprint => (0.40, 0.60, 0.00),
    }
}

/// Personal study speed profile calibrated via EWMA (`v_t = 0.2 * v_actual + 0.8 * v_{t-1}`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VelocityProfile {
    /// Seconds per FSRS review card (default 15.0 s/card => 4 cards/min).
    pub sec_per_card: f64,
    /// Minutes per intensive listening sentence (default 2.0 min/sentence).
    pub min_per_intensive_sentence: f64,
    /// Minutes per reading passage (default 18.0 min/passage).
    pub min_per_reading_passage: f64,
}

impl Default for VelocityProfile {
    fn default() -> Self {
        Self {
            sec_per_card: 15.0,
            min_per_intensive_sentence: 2.0,
            min_per_reading_passage: 18.0,
        }
    }
}

/// EWMA velocity calibration: `v_t = 0.2 * v_actual + 0.8 * v_{t-1}`.
pub fn update_velocity_ewma(previous: f64, actual: f64) -> f64 {
    let safe_prev = if previous.is_finite() && previous > 0.0 {
        previous
    } else {
        1.0
    };
    if !actual.is_finite() || actual <= 0.0 {
        return safe_prev;
    }
    let updated = VELOCITY_EWMA_ALPHA * actual + (1.0 - VELOCITY_EWMA_ALPHA) * safe_prev;
    (updated * 100.0).round() / 100.0
}

// ---------------------------------------------------------------------------
// Card Snapshot, Retrievability Ordering & RescueOnly Partitioning
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannerCardSnapshot {
    pub card_id: String,
    pub word: String,
    pub stability: f64,
    pub due_at: i64,
    pub last_review_at: Option<i64>,
    pub state: i64,
    pub lapses: i64,
}

/// Compute a card's current retrievability `R_i(t)` at `now_ms` without ever
/// modifying `due_at`. Brand-new cards (`state == 0` / no prior review) return `0.9`
/// so they sort cleanly after urgent review cards with higher retrievability if mixed.
pub fn card_retrievability(card: &PlannerCardSnapshot, now_ms: i64) -> f64 {
    if card.state == 0 || !card.stability.is_finite() || card.stability <= 0.0 {
        return 0.5;
    }
    let elapsed_days = match card.last_review_at {
        Some(last) if now_ms > last => (now_ms.saturating_sub(last) as f64) / (DAY_MS as f64),
        _ => {
            if now_ms > card.due_at {
                ((now_ms.saturating_sub(card.due_at) as f64) / (DAY_MS as f64)) + card.stability
            } else {
                0.0
            }
        }
    };
    forgetting_curve(elapsed_days, card.stability).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RescuePartition {
    /// Cards with `R >= 0.25`, sorted by descending retrievability `R` (easiest to rescue first).
    pub keep_card_ids: Vec<String>,
    /// Cards with `R < 0.25` to be moved back to the waiting pool upon user confirmation.
    pub reset_to_waiting_ids: Vec<String>,
}

/// Partition due cards for `CatchupStrategy::RescueOnly`:
/// - `R_i(t) >= 0.25` -> keep, sorted by descending retrievability;
/// - `R_i(t) < 0.25` -> reset back to waiting pool.
pub fn partition_rescue_only(due_cards: &[PlannerCardSnapshot], now_ms: i64) -> RescuePartition {
    let mut keep_scored: Vec<(f64, &str)> = Vec::new();
    let mut reset_ids: Vec<String> = Vec::new();

    for card in due_cards {
        let r = card_retrievability(card, now_ms);
        if r >= RESCUE_MIN_RETRIEVABILITY {
            keep_scored.push((r, card.card_id.as_str()));
        } else {
            reset_ids.push(card.card_id.clone());
        }
    }

    keep_scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    let keep_card_ids = keep_scored
        .into_iter()
        .map(|(_, id)| id.to_string())
        .collect();

    RescuePartition {
        keep_card_ids,
        reset_to_waiting_ids: reset_ids,
    }
}

/// Sort due cards by descending retrievability `R_i(t)` so cards closest to
/// being saved are rescued before deeply forgotten cards.
pub fn sort_due_cards_descending_retrievability(
    due_cards: &[PlannerCardSnapshot],
    now_ms: i64,
) -> Vec<String> {
    let mut scored: Vec<(f64, i64, &str)> = due_cards
        .iter()
        .map(|c| (card_retrievability(c, now_ms), c.due_at, c.card_id.as_str()))
        .collect();
    scored.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(b.2))
    });
    scored
        .into_iter()
        .map(|(_, _, id)| id.to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// Planner Inputs & Outputs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannerSnapshotInput {
    pub days_left: Option<i64>,
    /// Days elapsed since the learner's last recorded activity (`0` if studied today).
    pub days_since_last_study: u32,
    pub due_cards: Vec<PlannerCardSnapshot>,
    /// Total pending sentences in `intensive_queue`.
    pub intensive_queue_pending: usize,
    /// Total leech cards (`lapses >= 4`), if tracked separately or derived from `due_cards`.
    pub total_leech_cards: usize,
    /// Question-type mastery & ROI ranking from `analytics_models`.
    pub roi_question_types: Vec<QuestionTypeMastery>,
    pub velocity: VelocityProfile,
    /// Active catch-up strategy chosen by the user (defaults to `Gentle`).
    pub active_catchup_strategy: Option<CatchupStrategy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatchupSuggestion {
    pub days_absent: u32,
    pub overdue_count: usize,
    pub daily_review_cap: u16,
    pub spread_days: u8,
    pub gentle_daily_target: usize,
    pub fast_daily_target: usize,
    pub rescue_keep_count: usize,
    pub rescue_reset_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyPlanBlock {
    pub id: String,
    /// `"retention" | "weakness" | "new_input"`
    pub category: String,
    /// `"review" | "listening" | "reading" | "vocab" | "mock"`
    pub module: String,
    pub title: String,
    pub reason: String,
    pub estimated_min: u16,
    pub item_count: usize,
    /// Frontend target route or action (`"anki"`, `"listening"`, `"books"`, `"vocab"`, `"mock"`).
    pub target_route: String,
    pub target_filter: Option<String>,
    pub priority_score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyPlan {
    pub stage: ExamStage,
    pub days_left: Option<i64>,
    pub total_budget_min: u16,
    pub estimated_total_min: u16,
    pub is_paused: bool,
    pub pause_until_ts_ms: Option<i64>,
    pub backlog_circuit_breaker: bool,
    pub notice: Option<String>,
    pub retention_quota_min: u16,
    pub weakness_quota_min: u16,
    pub new_input_quota_min: u16,
    pub target_retention: f64,
    pub max_interval_days: Option<u16>,
    pub due_total_count: usize,
    pub allowed_review_count: usize,
    pub allowed_new_count: u16,
    /// Ordered card IDs for today's review queue (descending retrievability, capped).
    pub prioritized_review_card_ids: Vec<String>,
    /// Populated when `CatchupStrategy::RescueOnly` is selected: `R < 0.25` cards to move to waiting pool.
    pub rescue_reset_card_ids: Vec<String>,
    pub catchup_suggestion: Option<CatchupSuggestion>,
    pub blocks: Vec<DailyPlanBlock>,
}

struct WeaknessCandidate {
    id: String,
    module: String,
    title: String,
    reason: String,
    est_min: u16,
    min_flexible_min: u16,
    item_count: usize,
    target_route: String,
    target_filter: Option<String>,
    priority_density: f64,
}

/// Pure daily study planner engine.
///
/// Guarantees:
/// - Never mutates `due_cards` or any FSRS timestamps (Time Honesty).
/// - `estimated_total_min <= total_budget_min`.
/// - During pause (`now_ms < pause_until_ts_ms`): `is_paused = true`, `allowed_new_count = 0`.
/// - During backlog circuit breaker: `backlog_circuit_breaker = true`, `allowed_new_count = 0`.
/// - During `Sprint` (`days_left <= 14`): `allowed_new_count = 0`, `max_interval_days <= 14`.
pub fn build_daily_plan(
    raw_prefs: &StudyPreferences,
    input: &PlannerSnapshotInput,
    now_ms: i64,
) -> DailyPlan {
    let prefs = raw_prefs.sanitized();
    let stage = determine_exam_stage(input.days_left);
    let budget = prefs.daily_budget_min;
    let is_paused = prefs.pause_until_ts_ms.is_some_and(|until| now_ms < until);

    let target_retention = prefs
        .intensity
        .target_retention(prefs.custom_target_retention);

    let max_interval_days = match stage {
        ExamStage::Sprint => Some(
            prefs
                .custom_max_interval_days
                .map(|d| d.min(SPRINT_MAX_INTERVAL_DAYS))
                .unwrap_or(SPRINT_MAX_INTERVAL_DAYS),
        ),
        _ => prefs
            .custom_max_interval_days
            .or_else(|| prefs.intensity.default_max_interval_days()),
    };

    let (r_ratio, w_ratio, n_ratio) = exam_stage_ratios(stage);
    let retention_quota_min = ((budget as f64) * r_ratio).round() as u16;
    let mut weakness_quota_min = ((budget as f64) * w_ratio).round() as u16;
    let mut new_input_quota_min = budget.saturating_sub(retention_quota_min + weakness_quota_min);
    if stage == ExamStage::Sprint || n_ratio <= 0.0 {
        new_input_quota_min = 0;
        weakness_quota_min = budget.saturating_sub(retention_quota_min);
    }

    let due_total_count = input.due_cards.len();
    let sec_per_card =
        if input.velocity.sec_per_card.is_finite() && input.velocity.sec_per_card > 2.0 {
            input.velocity.sec_per_card.clamp(4.0, 120.0)
        } else {
            15.0
        };
    let est_full_due_min = (due_total_count as f64) * sec_per_card / 60.0;

    // Detect passive absence catch-up (>= 2 days absent AND overdue > daily_review_cap)
    let rescue_partition = partition_rescue_only(&input.due_cards, now_ms);
    let spread = usize::from(prefs.catchup_spread_days.max(2));
    let daily_cap = usize::from(prefs.daily_review_cap);
    let fast_cap = ((daily_cap as f64) * 1.4).ceil() as usize;

    let catchup_suggestion = if input.days_since_last_study >= 2 && due_total_count > daily_cap {
        let gentle_daily = due_total_count.div_ceil(spread).min(daily_cap).max(1);
        let fast_daily = due_total_count.div_ceil(3).min(fast_cap).max(1);
        Some(CatchupSuggestion {
            days_absent: input.days_since_last_study,
            overdue_count: due_total_count,
            daily_review_cap: prefs.daily_review_cap,
            spread_days: prefs.catchup_spread_days,
            gentle_daily_target: gentle_daily,
            fast_daily_target: fast_daily,
            rescue_keep_count: rescue_partition.keep_card_ids.len(),
            rescue_reset_count: rescue_partition.reset_to_waiting_ids.len(),
        })
    } else {
        None
    };

    // Apply catch-up strategy and descending-retrievability ordering
    let strategy = input
        .active_catchup_strategy
        .unwrap_or(CatchupStrategy::Gentle);

    let (ordered_candidates, rescue_reset_card_ids, effective_review_cap) = match strategy {
        CatchupStrategy::RescueOnly => (
            rescue_partition.keep_card_ids,
            rescue_partition.reset_to_waiting_ids,
            daily_cap,
        ),
        CatchupStrategy::Fast if catchup_suggestion.is_some() => (
            sort_due_cards_descending_retrievability(&input.due_cards, now_ms),
            Vec::new(),
            fast_cap,
        ),
        _ => (
            sort_due_cards_descending_retrievability(&input.due_cards, now_ms),
            Vec::new(),
            daily_cap,
        ),
    };

    // Backlog circuit breaker: triggered when full due review exceeds 50% of total
    // budget OR exceeds the retention quota (or catch-up is active).
    let backlog_circuit_breaker = due_total_count > 0
        && (est_full_due_min > (budget as f64) * 0.5
            || est_full_due_min > (retention_quota_min as f64)
            || catchup_suggestion.is_some());

    // Pause mode: freeze streak (handled by service/heatmap), disable new input,
    // keep FSRS timestamps completely untouched.
    if is_paused {
        return DailyPlan {
            stage,
            days_left: input.days_left,
            total_budget_min: budget,
            estimated_total_min: 0,
            is_paused: true,
            pause_until_ts_ms: prefs.pause_until_ts_ms,
            backlog_circuit_breaker: false,
            notice: Some(
                "当前处于休假保护模式：连击已冻结、暂停新词推送，FSRS 记忆时间戳保持诚实不变。"
                    .to_string(),
            ),
            retention_quota_min,
            weakness_quota_min,
            new_input_quota_min: 0,
            target_retention,
            max_interval_days,
            due_total_count,
            allowed_review_count: 0,
            allowed_new_count: 0,
            prioritized_review_card_ids: Vec::new(),
            rescue_reset_card_ids: Vec::new(),
            catchup_suggestion: None,
            blocks: Vec::new(),
        };
    }

    let mut allowed_new_count = if stage == ExamStage::Sprint || backlog_circuit_breaker {
        0
    } else {
        prefs.daily_new_cap
    };

    if backlog_circuit_breaker {
        new_input_quota_min = 0;
        weakness_quota_min = budget.saturating_sub(retention_quota_min);
    }

    let mut blocks: Vec<DailyPlanBlock> = Vec::new();
    let mut remaining_budget: u16 = budget;

    // 1. Retention block (FSRS due review, descending R, capped by effective_review_cap & budget)
    let max_cards_by_budget = if remaining_budget == 0 {
        0
    } else {
        // Under circuit breaker allow up to 65% of budget (or at least all of retention_quota_min)
        let max_review_min = if backlog_circuit_breaker {
            ((budget as f64) * 0.65).ceil() as u16
        } else {
            retention_quota_min.max(5)
        }
        .min(remaining_budget);
        ((max_review_min as f64) * 60.0 / sec_per_card).floor() as usize
    };

    let allowed_review_count = ordered_candidates
        .len()
        .min(effective_review_cap)
        .min(max_cards_by_budget.max(usize::from(due_total_count > 0 && remaining_budget >= 2)));

    let prioritized_review_card_ids: Vec<String> = ordered_candidates
        .into_iter()
        .take(allowed_review_count)
        .collect();

    if allowed_review_count > 0 && remaining_budget > 0 {
        let est_min = (((allowed_review_count as f64) * sec_per_card / 60.0).ceil() as u16)
            .max(1)
            .min(remaining_budget);
        let title = if backlog_circuit_breaker {
            format!("优先抢救复习卡（{allowed_review_count} 张）")
        } else {
            format!("完成今日到期复习（{allowed_review_count} 张）")
        };
        let reason = if backlog_circuit_breaker {
            format!(
                "当前共 {due_total_count} 张到期，已按回忆概率从高到低排序优先抢救，先清复习暂停新词"
            )
        } else {
            "按 FSRS 记忆曲线及时巩固，防止遗忘雪崩".to_string()
        };
        blocks.push(DailyPlanBlock {
            id: "plan_retention_fsrs".to_string(),
            category: "retention".to_string(),
            module: "review".to_string(),
            title,
            reason,
            estimated_min: est_min,
            item_count: allowed_review_count,
            target_route: "anki".to_string(),
            target_filter: None,
            priority_score: 10.0,
        });
        remaining_budget = remaining_budget.saturating_sub(est_min);
    }

    // 2. Weakness greedy knapsack: Priority(k) = (ROI_k * Urgency_k) / EstMinutes_k
    let mut weakness_candidates: Vec<WeaknessCandidate> = Vec::new();

    // 2a. Intensive listening queue (>= 5 pending sentences -> 10-15 min drill)
    if input.intensive_queue_pending >= INTENSIVE_QUEUE_TRIGGER_COUNT {
        let sentences = input.intensive_queue_pending.min(7);
        let raw_min = ((sentences as f64) * input.velocity.min_per_intensive_sentence)
            .round()
            .clamp(10.0, 15.0) as u16;
        let urgency = 1.5_f64;
        let roi = 0.85_f64;
        weakness_candidates.push(WeaknessCandidate {
            id: "plan_weak_intensive_listening".to_string(),
            module: "listening".to_string(),
            title: format!("难点精听回炉（{} 句待消化）", input.intensive_queue_pending),
            reason: format!(
                "待精听队列已累积 {} 句，优先打包 10–15 分钟集中突破辨音盲区",
                input.intensive_queue_pending
            ),
            est_min: raw_min,
            min_flexible_min: 6,
            item_count: sentences,
            target_route: "listening".to_string(),
            target_filter: Some("intensive_queue".to_string()),
            priority_density: (roi * urgency) / f64::from(raw_min.max(1)),
        });
    }

    // 2b. Leech cards (lapses >= 4, count >= 5 -> stubborn word story/context review)
    let leech_in_due = input
        .due_cards
        .iter()
        .filter(|c| c.lapses >= LEECH_LAPSES_THRESHOLD)
        .count();
    let effective_leech_count = input.total_leech_cards.max(leech_in_due);
    if effective_leech_count >= LEECH_TRIGGER_COUNT {
        let est_min = 12_u16;
        let urgency = 1.35_f64;
        let roi = 0.80_f64;
        weakness_candidates.push(WeaknessCandidate {
            id: "plan_weak_leech_redirect".to_string(),
            module: "vocab".to_string(),
            title: format!("顽固词短文语境回炉（{effective_leech_count} 词）"),
            reason: format!(
                "检测到 {effective_leech_count} 张反复遗忘卡（lapses ≥ 4），改用短文语境重塑记忆连接"
            ),
            est_min,
            min_flexible_min: 6,
            item_count: effective_leech_count,
            target_route: "vocab".to_string(),
            target_filter: Some("leech".to_string()),
            priority_density: (roi * urgency) / f64::from(est_min),
        });
    }

    // 2c. High-ROI question types from analytics_models
    for (idx, q) in input.roi_question_types.iter().take(3).enumerate() {
        let est_min = if stage == ExamStage::Sprint { 20 } else { 15 };
        let urgency = if stage == ExamStage::Sprint { 1.3 } else { 1.0 };
        let effective_roi = q.roi_score.max(0.15);
        weakness_candidates.push(WeaknessCandidate {
            id: format!("plan_weak_qtype_{idx}_{}", q.question_type),
            module: "reading".to_string(),
            title: format!("专项提分：{}", chinese_question_type_name(&q.question_type)),
            reason: q.reason.clone(),
            est_min,
            min_flexible_min: 5,
            item_count: 1,
            target_route: "books".to_string(),
            target_filter: Some(q.question_type.clone()),
            priority_density: (effective_roi * urgency) / f64::from(est_min),
        });
    }

    // Sprint fallback: if no specific weakness signals exist yet, schedule mock + wrong-item review
    if stage == ExamStage::Sprint && weakness_candidates.is_empty() && remaining_budget >= 5 {
        let est_min = remaining_budget.min(weakness_quota_min.max(10));
        weakness_candidates.push(WeaknessCandidate {
            id: "plan_sprint_mock_review".to_string(),
            module: "mock".to_string(),
            title: "考前全真模考与错题复盘".to_string(),
            reason: "进入考前 14 天冲刺期，集中做真题模考与错题清零，不再盲目开新词".to_string(),
            est_min,
            min_flexible_min: 5,
            item_count: 1,
            target_route: "mock".to_string(),
            target_filter: None,
            priority_density: 0.1,
        });
    }

    weakness_candidates.sort_by(|a, b| {
        b.priority_density
            .total_cmp(&a.priority_density)
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut weakness_budget_left = weakness_quota_min.min(remaining_budget);
    // If new input is 0 (Sprint or circuit breaker), weakness may use all remaining budget.
    if new_input_quota_min == 0 {
        weakness_budget_left = remaining_budget;
    }

    for cand in weakness_candidates {
        if remaining_budget == 0 || weakness_budget_left == 0 {
            break;
        }
        let alloc = if cand.est_min <= weakness_budget_left {
            cand.est_min
        } else if weakness_budget_left >= cand.min_flexible_min {
            weakness_budget_left
        } else {
            continue;
        };
        let safe_alloc = alloc.min(remaining_budget);
        if safe_alloc == 0 {
            continue;
        }
        blocks.push(DailyPlanBlock {
            id: cand.id,
            category: "weakness".to_string(),
            module: cand.module,
            title: cand.title,
            reason: cand.reason,
            estimated_min: safe_alloc,
            item_count: cand.item_count,
            target_route: cand.target_route,
            target_filter: cand.target_filter,
            priority_score: round3(cand.priority_density),
        });
        remaining_budget = remaining_budget.saturating_sub(safe_alloc);
        weakness_budget_left = weakness_budget_left.saturating_sub(safe_alloc);
    }

    // 3. New input block (strictly skipped in Sprint, pause, or backlog circuit breaker)
    if allowed_new_count > 0 && remaining_budget >= 5 && new_input_quota_min > 0 {
        let vocab_new_min = remaining_budget.min(new_input_quota_min).min(20);
        if vocab_new_min >= 5 {
            // Scale new cards proportionally if remaining budget is tight
            let max_new_by_time =
                ((vocab_new_min as f64) * 60.0 / (sec_per_card * 2.0)).floor() as u16;
            allowed_new_count = allowed_new_count.min(max_new_by_time.max(1));
            blocks.push(DailyPlanBlock {
                id: "plan_new_vocab_passage".to_string(),
                category: "new_input".to_string(),
                module: "vocab".to_string(),
                title: format!("语境新词短文学习（约 {allowed_new_count} 词）"),
                reason: "在真题语境短文中学习新词，随后自动进入 FSRS 记忆循环".to_string(),
                estimated_min: vocab_new_min,
                item_count: usize::from(allowed_new_count),
                target_route: "vocab".to_string(),
                target_filter: None,
                priority_score: 0.5,
            });
            remaining_budget = remaining_budget.saturating_sub(vocab_new_min);
        }

        // If substantial budget still remains (e.g. Foundation 60+ min), add a fresh passage/listening block
        if remaining_budget >= 15 {
            let read_min = (input.velocity.min_per_reading_passage.round() as u16)
                .clamp(15, 25)
                .min(remaining_budget);
            blocks.push(DailyPlanBlock {
                id: "plan_new_reading_passage".to_string(),
                category: "new_input".to_string(),
                module: "reading".to_string(),
                title: "限时精读 1 篇真题文章（对照 20 分钟标准配速）".to_string(),
                reason: "保持每日真题输入手感，并持续校准阅读配速与 Elo 能力值".to_string(),
                estimated_min: read_min,
                item_count: 1,
                target_route: "books".to_string(),
                target_filter: None,
                priority_score: 0.4,
            });
        }
    } else if remaining_budget < 5 {
        allowed_new_count = 0;
    }

    let estimated_total_min: u16 = blocks.iter().map(|b| b.estimated_min).sum();

    let notice = if backlog_circuit_breaker {
        Some("先清复习，今日暂停新词".to_string())
    } else if stage == ExamStage::Sprint {
        Some(
            "已进入考前 14 天冲刺期：锁定复习与攻坚提分，暂停新词输入（间隔封顶 14 天）"
                .to_string(),
        )
    } else {
        None
    };

    DailyPlan {
        stage,
        days_left: input.days_left,
        total_budget_min: budget,
        estimated_total_min: estimated_total_min.min(budget),
        is_paused: false,
        pause_until_ts_ms: prefs.pause_until_ts_ms,
        backlog_circuit_breaker,
        notice,
        retention_quota_min,
        weakness_quota_min,
        new_input_quota_min,
        target_retention,
        max_interval_days,
        due_total_count,
        allowed_review_count,
        allowed_new_count,
        prioritized_review_card_ids,
        rescue_reset_card_ids,
        catchup_suggestion,
        blocks,
    }
}

/// Human-readable Chinese question type name for plan block titles.
pub fn chinese_question_type_name(raw: &str) -> &'static str {
    match crate::analytics_models::normalize_question_type_key(raw).as_str() {
        "tfng" => "判断题 (TFNG)",
        "ynng" => "观点判断 (YNNG)",
        "single_choice" => "单选题",
        "multi_choice" => "多选题",
        "fill_blank" => "填空题",
        "matching" => "配对题",
        "short_answer" => "简答题",
        "map_label" => "地图/图表题",
        _ => "高频薄弱题型",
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

    fn make_due_cards(
        count: usize,
        now_ms: i64,
        stability: f64,
        days_overdue: i64,
    ) -> Vec<PlannerCardSnapshot> {
        (0..count)
            .map(|i| PlannerCardSnapshot {
                card_id: format!("card_{i:03}"),
                word: format!("word_{i}"),
                stability,
                due_at: now_ms - days_overdue * DAY_MS,
                last_review_at: Some(now_ms - (days_overdue + stability as i64) * DAY_MS),
                state: 2,
                lapses: 0,
            })
            .collect()
    }

    #[test]
    fn backlog_300_cards_triggers_circuit_breaker_and_respects_daily_cap() {
        let now = 1_700_000_000_000_i64;
        let prefs = StudyPreferences {
            intensity: IntensityPreset::Balanced,
            daily_budget_min: 60,
            daily_review_cap: 80,
            daily_new_cap: 20,
            catchup_spread_days: 5,
            pause_until_ts_ms: None,
            ..StudyPreferences::default()
        };
        let input = PlannerSnapshotInput {
            days_left: Some(60),
            days_since_last_study: 7,
            due_cards: make_due_cards(300, now, 5.0, 7),
            intensive_queue_pending: 0,
            total_leech_cards: 0,
            roi_question_types: Vec::new(),
            velocity: VelocityProfile::default(),
            active_catchup_strategy: Some(CatchupStrategy::Gentle),
        };

        let plan = build_daily_plan(&prefs, &input, now);
        assert!(plan.backlog_circuit_breaker);
        assert_eq!(plan.allowed_new_count, 0);
        assert_eq!(plan.new_input_quota_min, 0);
        assert!(plan.allowed_review_count <= usize::from(prefs.daily_review_cap));
        assert!(plan.prioritized_review_card_ids.len() <= usize::from(prefs.daily_review_cap));
        assert!(plan.catchup_suggestion.is_some());
    }

    #[test]
    fn pause_mode_disables_new_input_without_mutating_fsrs_due_at() {
        let now = 1_700_000_000_000_i64;
        let pause_until = now + 3 * DAY_MS;
        let cards = make_due_cards(25, now, 4.0, 1);
        let original_due_times: Vec<i64> = cards.iter().map(|c| c.due_at).collect();

        let prefs = StudyPreferences {
            pause_until_ts_ms: Some(pause_until),
            ..StudyPreferences::default()
        };
        let input = PlannerSnapshotInput {
            days_left: Some(40),
            days_since_last_study: 1,
            due_cards: cards,
            intensive_queue_pending: 6,
            total_leech_cards: 6,
            roi_question_types: Vec::new(),
            velocity: VelocityProfile::default(),
            active_catchup_strategy: None,
        };

        let plan = build_daily_plan(&prefs, &input, now);
        assert!(plan.is_paused);
        assert_eq!(plan.allowed_new_count, 0);
        assert_eq!(plan.new_input_quota_min, 0);
        assert!(plan.blocks.is_empty());
        // Verify Time Honesty: card timestamps are completely unchanged
        let after_due_times: Vec<i64> = input.due_cards.iter().map(|c| c.due_at).collect();
        assert_eq!(original_due_times, after_due_times);
    }

    #[test]
    fn rescue_only_filters_below_0_25_and_sorts_survivors_descending() {
        let now = 1_700_000_000_000_i64;
        let cards = vec![
            // Very old, low stability => R << 0.25 (dead card -> reset)
            PlannerCardSnapshot {
                card_id: "dead_card".into(),
                word: "obscure".into(),
                stability: 0.5,
                due_at: now - 40 * DAY_MS,
                last_review_at: Some(now - 45 * DAY_MS),
                state: 2,
                lapses: 2,
            },
            // Moderate R (~0.62)
            PlannerCardSnapshot {
                card_id: "mid_card".into(),
                word: "mitigate".into(),
                stability: 5.0,
                due_at: now - 30 * DAY_MS,
                last_review_at: Some(now - 35 * DAY_MS),
                state: 2,
                lapses: 0,
            },
            // High R (~0.88) -> should be rescued FIRST
            PlannerCardSnapshot {
                card_id: "high_r_card".into(),
                word: "sustainable".into(),
                stability: 10.0,
                due_at: now - 2 * DAY_MS,
                last_review_at: Some(now - 12 * DAY_MS),
                state: 2,
                lapses: 0,
            },
        ];

        assert!(cards
            .first()
            .is_some_and(|c| card_retrievability(c, now) < RESCUE_MIN_RETRIEVABILITY));
        assert!(cards
            .get(1)
            .is_some_and(|c| card_retrievability(c, now) >= RESCUE_MIN_RETRIEVABILITY));
        if let (Some(mid), Some(high)) = (cards.get(1), cards.get(2)) {
            assert!(card_retrievability(high, now) > card_retrievability(mid, now));
        }

        let prefs = StudyPreferences {
            daily_review_cap: 2,
            ..StudyPreferences::default()
        };
        let input = PlannerSnapshotInput {
            days_left: Some(30),
            days_since_last_study: 5,
            due_cards: cards,
            intensive_queue_pending: 0,
            total_leech_cards: 0,
            roi_question_types: Vec::new(),
            velocity: VelocityProfile::default(),
            active_catchup_strategy: Some(CatchupStrategy::RescueOnly),
        };

        let plan = build_daily_plan(&prefs, &input, now);
        assert_eq!(plan.rescue_reset_card_ids, vec!["dead_card".to_string()]);
        assert_eq!(
            plan.prioritized_review_card_ids,
            vec!["high_r_card".to_string(), "mid_card".to_string()]
        );
    }

    #[test]
    fn sprint_stage_within_14_days_locks_new_input_to_zero() {
        let now = 1_700_000_000_000_i64;
        let prefs = StudyPreferences::default();
        let input = PlannerSnapshotInput {
            days_left: Some(5),
            days_since_last_study: 0,
            due_cards: make_due_cards(10, now, 8.0, 0),
            intensive_queue_pending: 0,
            total_leech_cards: 0,
            roi_question_types: Vec::new(),
            velocity: VelocityProfile::default(),
            active_catchup_strategy: None,
        };

        let plan = build_daily_plan(&prefs, &input, now);
        assert_eq!(plan.stage, ExamStage::Sprint);
        assert_eq!(plan.allowed_new_count, 0);
        assert_eq!(plan.new_input_quota_min, 0);
        assert_eq!(plan.max_interval_days, Some(SPRINT_MAX_INTERVAL_DAYS));
        assert!(plan.blocks.iter().all(|b| b.category != "new_input"));
    }

    #[test]
    fn tight_15_minute_budget_never_overflows() {
        let now = 1_700_000_000_000_i64;
        let prefs = StudyPreferences {
            daily_budget_min: 15,
            ..StudyPreferences::default()
        };
        let input = PlannerSnapshotInput {
            days_left: Some(30),
            days_since_last_study: 0,
            due_cards: make_due_cards(40, now, 5.0, 1),
            intensive_queue_pending: 8,
            total_leech_cards: 7,
            roi_question_types: vec![QuestionTypeMastery {
                question_type: "tfng".into(),
                correct: 5,
                total: 12,
                wrong: 7,
                raw_accuracy_pct: 41.7,
                smoothed_mastery_pct: 43.8,
                ewma_accuracy_pct: 42.0,
                low_confidence: false,
                exam_weight: 0.95,
                roi_score: 0.551,
                reason: "高权重短板".into(),
            }],
            velocity: VelocityProfile::default(),
            active_catchup_strategy: None,
        };

        let plan = build_daily_plan(&prefs, &input, now);
        let sum_min: u16 = plan.blocks.iter().map(|b| b.estimated_min).sum();
        assert!(
            sum_min <= 15 && plan.estimated_total_min <= 15,
            "15-min budget must not overflow: sum={sum_min}, est={}",
            plan.estimated_total_min
        );
    }

    #[test]
    fn intensive_queue_and_leech_cards_generate_weakness_blocks() {
        let now = 1_700_000_000_000_i64;
        let prefs = StudyPreferences {
            daily_budget_min: 90,
            ..StudyPreferences::default()
        };
        let mut cards = make_due_cards(6, now, 5.0, 0);
        for card in &mut cards {
            card.lapses = 5;
        }
        let input = PlannerSnapshotInput {
            days_left: Some(30),
            days_since_last_study: 0,
            due_cards: cards,
            intensive_queue_pending: 6,
            total_leech_cards: 6,
            roi_question_types: Vec::new(),
            velocity: VelocityProfile::default(),
            active_catchup_strategy: None,
        };

        let plan = build_daily_plan(&prefs, &input, now);
        assert!(
            plan.blocks
                .iter()
                .any(|b| b.id == "plan_weak_intensive_listening"),
            "expected intensive listening block when >= 5 pending sentences"
        );
        assert!(
            plan.blocks
                .iter()
                .any(|b| b.id == "plan_weak_leech_redirect"),
            "expected leech redirect block when >= 5 leech cards"
        );
    }

    #[test]
    fn velocity_ewma_calibrates_smoothly() {
        let v1 = update_velocity_ewma(15.0, 25.0);
        assert!((v1 - 17.0).abs() < 1e-6);
    }
}
