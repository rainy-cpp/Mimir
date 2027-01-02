//! FSRS-4.5 spaced-repetition memory model + IELTS-Lite session scheduler.
//!
//! Pure, deterministic, side-effect free: no clock, no RNG, no I/O. All timestamps are
//! exact `i64` Unix milliseconds and `review` never panics — invalid timestamps or
//! non-finite memory fields are reported through [`FsrsError`].
//!
//! # Formula source
//!
//! The memory model follows **FSRS-4.5** (Free Spaced Repetition Scheduler v4.5, Jarrett
//! Ye / Open Spaced Repetition), using the 17 default weights published for FSRS-4.5 and
//! mirrored in the reference `py-fsrs` 3.x implementation
//! (<https://github.com/open-spaced-repetition/py-fsrs>). With
//! `w = DEFAULT_WEIGHTS` and rating `G in {Again=1, Hard=2, Good=3, Easy=4}`:
//!
//! - Initial stability: `S0(G) = max(w[G-1], 0.1)`
//!   (`Again 0.4072`, `Hard 1.1829`, `Good 3.1262`, `Easy 15.4722` days).
//! - Initial difficulty: `D0(G) = clamp(w[4] - e^(w[5] * (G-1)) + 1, 1, 10)`.
//! - Difficulty update (mean reversion towards `D0(Easy)`):
//!   `D' = clamp(w[7] * D0(Easy) + (1 - w[7]) * (D - w[6] * (G-3)), 1, 10)`.
//! - Forgetting curve: `R(t, S) = (1 + 19/81 * t / S)^(-0.5)` where `t` is the elapsed
//!   time in days (`19/81 = 0.9^(-2) - 1`, the FSRS-4.5 power-law forgetting curve with
//!   decay `-0.5` for a 90% desired retention).
//! - Stability after a successful recall (`Hard` / `Good` / `Easy`):
//!   `S' = S * (1 + e^(w[8]) * (11 - D) * S^(-w[9]) * (e^(w[10] * (1 - R)) - 1)
//!              * hardPenalty * easyBonus)`
//!   with `hardPenalty = w[15]` for `Hard` and `easyBonus = w[16]` for `Easy`.
//! - Stability after forgetting (`Again` on a Review card):
//!   `S_f = w[11] * D^(-w[12]) * ((S + 1)^(w[13]) - 1) * e^(w[14] * (1 - R))`.
//! - Next interval: `round(S)` whole days (the FSRS-4.5 `requestRetention = 0.9` factor
//!   cancels against `S`), clamped to `[1, 36500]` days.
//!
//! # Scheduling extension (IELTS-Lite word cards) — differences from stock FSRS-4.5
//!
//! Stock FSRS only models long-term memory; Anki/py-fsrs wrap it in sub-day learning
//! steps (typically `1m`, `10m`; Again on a New card stays in Learning, Easy on a New card
//! is scheduled with `S0(Easy)`, and hard/good/easy on Review cards use the formula
//! intervals). IELTS-Lite uses one flat, deterministic state machine with **fixed 5/10
//! minute steps** and no fuzz, so the same card, rating and timestamp always produce the
//! exact same result:
//!
//! | Previous state | Rating | Next state | `scheduled_days` | `due_at` |
//! |---|---|---|---|---|
//! | `New` | `Again` | `Relearning` | `0` | `now + 5 min`, `lapses += 1` |
//! | `New` | `Hard` | `Learning` | `0` | `now + 10 min` |
//! | `New` | `Good` | `Review` | `round(S0(Good)) = 3` | `now + 3 days` |
//! | `New` | `Easy` | `Review` | `round(S0(Easy)) = 15` | `now + 15 days` |
//! | `Learning` / `Relearning` | `Again` | unchanged | `0` | `now + 5 min` |
//! | `Learning` / `Relearning` | `Hard` | unchanged | `0` | `now + 10 min` |
//! | `Learning` / `Relearning` | `Good` | `Review` | `round(max(recall_S, S0(Good))) >= 3` | whole-day interval |
//! | `Learning` / `Relearning` | `Easy` | `Review` | `max(round(max(recall_S, S0(Easy))), good_days + 1) >= 15` | whole-day interval |
//! | `Review` | `Again` | `Relearning` | `0` | `now + 5 min`, `lapses += 1`, `S = S_f` |
//! | `Review` | `Hard` / `Good` / `Easy` | `Review` | formula interval (whole days) | `now + scheduled_days days` |
//!
//! Additional differences and guarantees:
//!
//! - **New + Again counts as a lapse** (`lapses += 1`) and enters `Relearning` directly;
//!   New + Hard enters `Learning` directly (stock FSRS would put both in Learning with
//!   `1m`/`5m`/`10m` steps). `Again` in `Learning`/`Relearning` never increments `lapses`
//!   again — only `New + Again` and `Review + Again` do.
//! - **Learning / Relearning steps do not run the memory formulas**: on `Again` and
//!   `Hard` the card stays in its current learning state, `stability` is unchanged and
//!   only `difficulty` is updated through `next_difficulty`. On graduation (`Good` /
//!   `Easy`) stability becomes `max(next_recall_stability(...), S0(rating))`, i.e. a
//!   short-term memory gain is floored by the initial stability of the chosen rating, so
//!   `Good` graduates to at least ~3 days and `Easy` to at least ~15 days. In practice
//!   `elapsed_days` is `0` during learning (sub-day steps), so `R = 1` and the recall
//!   formula leaves `S` unchanged; the floor provides the graduation interval.
//! - **Review ratings** apply the stock FSRS-4.5 formulas to `(D, S, R)` where `R` is
//!   computed from the *floored* elapsed days since `last_review_at`.
//! - **Whole-day intervals are strictly ordered**: for a Review card `Hard < Good < Easy`
//!   in both `scheduled_days` and `due_at`. The ordering is enforced after rounding (and
//!   with `Hard` capped at `Good` when raw rounding would tie), mirroring the reference
//!   implementation. `Easy` additionally guarantees `scheduled_days >= previous
//!   scheduled_days + 1`, so consecutive `Easy` ratings strictly lengthen the interval
//!   even when the card is reviewed early (`R = 1`, no stability growth) or when rounding
//!   would tie. After saturation at `36500` days, this guard keeps incrementing by one
//!   day per `Easy` rather than stalling.
//! - **No fuzz**: stock FSRS-4.5 schedulers apply random fuzz to intervals >= 2.5 days.
//!   This engine is fully deterministic and never randomizes `due_at` or `scheduled_days`.
//! - **Elapsed days**: `elapsed_days = floor((now_ms - last_review_at) / DAY_MS)` using
//!   integer division on non-negative deltas. If `last_review_at` is absent, `New` cards
//!   use `0` and other states fall back to the stored `card.elapsed_days` (clamped >= 0).
//!   A `last_review_at` in the future is treated as `elapsed_days = 0` (clock skew).
//! - **`reps`** increments by one on every call. `lapses` is non-decreasing.
//! - **Clamps**: `difficulty` is kept in `[1, 10]`; `stability` in `[0.1, 1e9]`;
//!   `scheduled_days`/`elapsed_days` are non-negative; formula intervals are clamped to
//!   `[1, 36500]` days; `due_at` arithmetic saturates instead of overflowing. A `Review`
//!   card whose stored stability is `<= 0` is clamped to the `0.1` floor before use.
//! - **Validation**: `now_ms <= 0`, `last_review_at <= 0` (when present), non-finite
//!   `stability` / `difficulty` return `Err(FsrsError::...)`; numeric state/rating codes
//!   outside their valid ranges are rejected by `FsrsState::from_i64` /
//!   `FsrsRating::from_u8` (`InvalidState` / `InvalidRating`).
//! - `last_review_at` is set to `Some(now_ms)` on every successful review, and `due_at` is
//!   computed as exact `i64` milliseconds: `now_ms + scheduled_days * DAY_MS` (whole-day
//!   intervals) or `now_ms + 5/10 min` (learning steps).

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One day in milliseconds.
pub const DAY_MS: i64 = 86_400_000;
/// One minute in milliseconds.
pub const MINUTE_MS: i64 = 60_000;
/// Delay before an `Again`-rated card (New or Review) is shown again: 5 minutes.
pub const AGAIN_DELAY_MS: i64 = 5 * MINUTE_MS;
/// Delay before a `Hard`-rated Learning/Relearning (or New) card is shown again: 10 minutes.
pub const HARD_DELAY_MS: i64 = 10 * MINUTE_MS;
/// Maximum whole-day interval produced by [`next_interval`] (FSRS default: 36500 days).
pub const MAX_INTERVAL_DAYS: i64 = 36_500;
/// Lower clamp for memory stability (days).
pub const MIN_STABILITY: f64 = 0.1;
/// Upper safety clamp for memory stability (days); far above any practical interval.
pub const MAX_STABILITY: f64 = 1_000_000_000.0;
/// Lower clamp for memory difficulty.
pub const MIN_DIFFICULTY: f64 = 1.0;
/// Upper clamp for memory difficulty.
pub const MAX_DIFFICULTY: f64 = 10.0;

/// FSRS-4.5 default weights (17 parameters), in formula order `w[0] ..= w[16]`.
pub const DEFAULT_WEIGHTS: [f64; 17] = [
    0.4072,  // w0  initial stability Again
    1.1829,  // w1  initial stability Hard
    3.1262,  // w2  initial stability Good
    15.4722, // w3 initial stability Easy
    7.2102,  // w4  initial difficulty base
    0.5316,  // w5  initial difficulty exponent scale
    1.0651,  // w6  difficulty delta per rating step
    0.0234,  // w7  difficulty mean-reversion weight
    1.616,   // w8  recall stability base growth
    0.1544,  // w9  recall stability stability decay
    1.0824,  // w10 recall stability retrievability sensitivity
    1.9813,  // w11 forget stability base
    0.0953,  // w12 forget stability difficulty decay
    0.2975,  // w13 forget stability stability exponent
    2.2042,  // w14 forget stability retrievability sensitivity
    0.2407,  // w15 hard penalty
    2.9466,  // w16 easy bonus
];

/// Learning state of a card. Discriminants match the SQLite `fsrs_cards.state` column
/// (`0: New, 1: Learning, 2: Review, 3: Relearning`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FsrsState {
    /// Never reviewed.
    New = 0,
    /// In the short-term learning steps.
    Learning = 1,
    /// Graduated; scheduled by the FSRS memory model in whole days.
    Review = 2,
    /// Forgotten after having graduated; in short-term relearning steps.
    Relearning = 3,
}

impl FsrsState {
    /// Numeric code stored in `fsrs_cards.state` (`0..=3`).
    pub fn as_i64(&self) -> i64 {
        match self {
            FsrsState::New => 0,
            FsrsState::Learning => 1,
            FsrsState::Review => 2,
            FsrsState::Relearning => 3,
        }
    }

    /// Convert the integer stored in SQLite into a state, rejecting unknown codes.
    pub fn from_i64(value: i64) -> Result<Self, FsrsError> {
        match value {
            0 => Ok(FsrsState::New),
            1 => Ok(FsrsState::Learning),
            2 => Ok(FsrsState::Review),
            3 => Ok(FsrsState::Relearning),
            other => Err(FsrsError::InvalidState(other)),
        }
    }
}

impl TryFrom<i64> for FsrsState {
    type Error = FsrsError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        FsrsState::from_i64(value)
    }
}

impl TryFrom<u8> for FsrsState {
    type Error = FsrsError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        FsrsState::from_i64(i64::from(value))
    }
}

impl From<FsrsState> for i64 {
    fn from(value: FsrsState) -> Self {
        value.as_i64()
    }
}

/// The four review ratings. Discriminants match the `FsrsRating` TypeScript union
/// (`1: Again, 2: Hard, 3: Good, 4: Easy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FsrsRating {
    /// Forgot the word (1).
    Again = 1,
    /// Recalled with serious difficulty (2).
    Hard = 2,
    /// Recalled with some hesitation (3).
    Good = 3,
    /// Recalled effortlessly (4).
    Easy = 4,
}

impl FsrsRating {
    /// Numeric code as received from the IPC boundary (`1..=4`).
    pub fn as_u8(&self) -> u8 {
        match self {
            FsrsRating::Again => 1,
            FsrsRating::Hard => 2,
            FsrsRating::Good => 3,
            FsrsRating::Easy => 4,
        }
    }

    /// Validate a raw rating (`1..=4`) received from the IPC layer or SQLite.
    pub fn from_u8(value: u8) -> Result<Self, FsrsError> {
        match value {
            1 => Ok(FsrsRating::Again),
            2 => Ok(FsrsRating::Hard),
            3 => Ok(FsrsRating::Good),
            4 => Ok(FsrsRating::Easy),
            other => Err(FsrsError::InvalidRating(i64::from(other))),
        }
    }

    fn as_f64(&self) -> f64 {
        f64::from(self.as_u8())
    }
}

impl TryFrom<u8> for FsrsRating {
    type Error = FsrsError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        FsrsRating::from_u8(value)
    }
}

impl TryFrom<i64> for FsrsRating {
    type Error = FsrsError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        match u8::try_from(value) {
            Ok(small) => FsrsRating::from_u8(small),
            Err(_) => Err(FsrsError::InvalidRating(value)),
        }
    }
}

impl From<FsrsRating> for u8 {
    fn from(value: FsrsRating) -> Self {
        value.as_u8()
    }
}

/// Errors returned by [`review`], [`FsrsState::from_i64`], [`FsrsRating::from_u8`] and
/// the `TryFrom` conversions. All variants are non-panicking, explicit validation errors.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum FsrsError {
    /// `now_ms` was zero or negative; a review needs a positive Unix-ms timestamp.
    #[error(
        "invalid review timestamp now_ms={0}: must be a positive Unix timestamp in milliseconds"
    )]
    InvalidNow(i64),
    /// Integer state code outside `0..=3`.
    #[error(
        "invalid FSRS state {0}: expected 0 (New), 1 (Learning), 2 (Review) or 3 (Relearning)"
    )]
    InvalidState(i64),
    /// Integer rating code outside `1..=4`.
    #[error("invalid FSRS rating {0}: expected 1 (Again), 2 (Hard), 3 (Good) or 4 (Easy)")]
    InvalidRating(i64),
    /// `last_review_at` was present but not a positive Unix-ms timestamp.
    #[error("invalid last_review_at={0}: must be a positive Unix timestamp in milliseconds when present")]
    InvalidLastReviewAt(i64),
    /// `stability` was NaN or infinite.
    #[error("invalid stability {0}: must be a finite number of days")]
    InvalidStability(f64),
    /// `difficulty` was NaN or infinite.
    #[error("invalid difficulty {0}: must be a finite number between 1 and 10")]
    InvalidDifficulty(f64),
}

impl From<FsrsError> for String {
    fn from(value: FsrsError) -> Self {
        value.to_string()
    }
}

/// Full FSRS state of one review card. Field names match the `fsrs_cards` SQLite columns;
/// all fields are public so the repository layer can map rows directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FsrsCard {
    /// Memory stability in days (FSRS `S`). `0.0` for a brand-new card.
    pub stability: f64,
    /// Memory difficulty in `[1, 10]` (FSRS `D`). `0.0` for a brand-new card.
    pub difficulty: f64,
    /// Whole days elapsed since the previous review (floored; computed by [`review`]).
    pub elapsed_days: i64,
    /// Whole-day interval scheduled by the last review (`0` for learning steps).
    pub scheduled_days: i64,
    /// Total number of reviews.
    pub reps: i64,
    /// Number of times the card was forgotten (`New + Again` or `Review + Again`).
    pub lapses: i64,
    /// Current learning state.
    pub state: FsrsState,
    /// Next due time as Unix milliseconds.
    pub due_at: i64,
    /// Timestamp of the previous review as Unix milliseconds, if ever reviewed.
    pub last_review_at: Option<i64>,
}

impl FsrsCard {
    /// Convenience constructor for a brand-new card (`state = New`, zeroed memory state,
    /// `due_at = due_at`, no previous review).
    pub fn new(due_at: i64) -> Self {
        Self {
            stability: 0.0,
            difficulty: 0.0,
            elapsed_days: 0,
            scheduled_days: 0,
            reps: 0,
            lapses: 0,
            state: FsrsState::New,
            due_at,
            last_review_at: None,
        }
    }
}

fn weight(index: usize) -> f64 {
    match DEFAULT_WEIGHTS.get(index) {
        Some(value) => *value,
        None => 0.0,
    }
}

fn clamp_difficulty(value: f64) -> f64 {
    if value.is_nan() {
        return 5.0;
    }
    value.clamp(MIN_DIFFICULTY, MAX_DIFFICULTY)
}

fn clamp_stability(value: f64) -> f64 {
    if value.is_nan() {
        return MIN_STABILITY;
    }
    value.clamp(MIN_STABILITY, MAX_STABILITY)
}

/// Initial stability `S0(G) = max(w[G-1], 0.1)` (days) for a card first rated `rating`.
pub fn init_stability(rating: FsrsRating) -> f64 {
    let index = match rating {
        FsrsRating::Again => 0,
        FsrsRating::Hard => 1,
        FsrsRating::Good => 2,
        FsrsRating::Easy => 3,
    };
    weight(index).max(MIN_STABILITY)
}

/// Initial difficulty `D0(G) = clamp(w[4] - e^(w[5] * (G - 1)) + 1, 1, 10)`.
pub fn init_difficulty(rating: FsrsRating) -> f64 {
    let grade = rating.as_f64();
    let raw = weight(4) - (weight(5) * (grade - 1.0)).exp() + 1.0;
    clamp_difficulty(raw)
}

/// Difficulty update with mean reversion:
/// `D' = clamp(w[7] * D0(Easy) + (1 - w[7]) * (D - w[6] * (G - 3)), 1, 10)`.
///
/// `Again`/`Hard` increase difficulty, `Good` keeps it (modulo mean reversion) and
/// `Easy` lowers it; the result always stays inside `[1, 10]`.
pub fn next_difficulty(difficulty: f64, rating: FsrsRating) -> f64 {
    let current = clamp_difficulty(difficulty);
    let delta = -weight(6) * (rating.as_f64() - 3.0);
    let adjusted = current + delta;
    let reverted = weight(7) * init_difficulty(FsrsRating::Easy) + (1.0 - weight(7)) * adjusted;
    clamp_difficulty(reverted)
}

/// FSRS-4.5 power-law forgetting curve: `R(t, S) = (1 + 19/81 * t / S)^(-0.5)`,
/// where `t` is the elapsed time in days and `S` the stability in days.
///
/// `forgetting_curve(0, S) == 1.0`; `forgetting_curve(S, S) == 0.9`. Negative/NaN inputs
/// are treated as zero elapsed time / the minimum stability so the function stays finite.
pub fn forgetting_curve(elapsed_days: f64, stability: f64) -> f64 {
    let safe_stability = if stability.is_finite() && stability > 0.0 {
        stability
    } else {
        MIN_STABILITY
    };
    let safe_elapsed = if elapsed_days.is_finite() && elapsed_days > 0.0 {
        elapsed_days
    } else {
        0.0
    };
    (1.0 + (19.0 / 81.0) * safe_elapsed / safe_stability).powf(-0.5)
}

/// Stability after a successful recall (`Hard`, `Good` or `Easy`) of a Review card:
///
/// `S' = S * (1 + e^(w[8]) * (11 - D) * S^(-w[9]) * (e^(w[10] * (1 - R)) - 1)
///            * hardPenalty * easyBonus)`.
///
/// `hardPenalty = w[15]` for `Hard`; `easyBonus = w[16]` for `Easy`; otherwise `1.0`.
/// With `R = 1` (no elapsed time) the factor is exactly `S` (no growth). `Again` is not a
/// recall; callers should use [`next_forget_stability`] for it.
pub fn next_recall_stability(
    difficulty: f64,
    stability: f64,
    retrievability: f64,
    rating: FsrsRating,
) -> f64 {
    let d = clamp_difficulty(difficulty);
    let s = if stability.is_finite() && stability > 0.0 {
        stability
    } else {
        MIN_STABILITY
    };
    let r = if retrievability.is_finite() {
        retrievability.clamp(0.0, 1.0)
    } else {
        0.9
    };
    let hard_penalty = if rating == FsrsRating::Hard {
        weight(15)
    } else {
        1.0
    };
    let easy_bonus = if rating == FsrsRating::Easy {
        weight(16)
    } else {
        1.0
    };
    let growth = weight(8).exp()
        * (11.0 - d)
        * s.powf(-weight(9))
        * (((1.0 - r) * weight(10)).exp() - 1.0)
        * hard_penalty
        * easy_bonus;
    s * (1.0 + growth)
}

/// Stability after forgetting a Review card (`Again`):
///
/// `S_f = w[11] * D^(-w[12]) * ((S + 1)^(w[13]) - 1) * e^(w[14] * (1 - R))`.
///
/// `R` is the retrievability just before the failed review (see [`forgetting_curve`]).
pub fn next_forget_stability(difficulty: f64, stability: f64, retrievability: f64) -> f64 {
    let d = clamp_difficulty(difficulty);
    let s = if stability.is_finite() {
        stability.max(0.0)
    } else {
        0.0
    };
    let r = if retrievability.is_finite() {
        retrievability.clamp(0.0, 1.0)
    } else {
        0.9
    };
    weight(11)
        * d.powf(-weight(12))
        * ((s + 1.0).powf(weight(13)) - 1.0)
        * (((1.0 - r) * weight(14)).exp())
}

/// Whole-day interval for a given stability: `round(stability)` days, clamped to
/// `[1, MAX_INTERVAL_DAYS]`. The FSRS-4.5 `requestRetention = 0.9` conversion factor is
/// `1.0` for `S`, so the interval is simply `round(S)`.
///
/// Non-finite / non-positive inputs map to `1`; `+infinity` maps to `MAX_INTERVAL_DAYS`.
/// Ties round away from zero (`2.5 -> 3`).
pub fn next_interval(stability: f64) -> i64 {
    if stability.is_nan() || stability <= 0.0 {
        return 1;
    }
    if stability == f64::INFINITY {
        return MAX_INTERVAL_DAYS;
    }
    let rounded = stability.round();
    if rounded >= MAX_INTERVAL_DAYS as f64 {
        MAX_INTERVAL_DAYS
    } else if rounded < 1.0 {
        1
    } else {
        rounded as i64
    }
}

fn due_after_days(now_ms: i64, days: i64) -> i64 {
    let safe_days = days.max(1);
    now_ms.saturating_add(safe_days.saturating_mul(DAY_MS))
}

/// Apply one review rating to `card` at `now_ms` and return the updated card.
///
/// Pure: `card` is never mutated, there is no clock/RNG/I/O, and the same
/// `(card, rating, now_ms)` always yields the same `FsrsCard` (exact equality, including
/// all `f64` fields). See the module documentation for the full state-transition table,
/// formulas, clamps and the differences from stock FSRS-4.5.
///
/// # Errors
/// - [`FsrsError::InvalidNow`] if `now_ms <= 0`.
/// - [`FsrsError::InvalidLastReviewAt`] if `card.last_review_at` is `Some(t)` with `t <= 0`.
/// - [`FsrsError::InvalidStability`] / [`FsrsError::InvalidDifficulty`] if the corresponding
///   field is NaN or infinite.
///
/// Unknown numeric state/rating codes never reach this function; they are rejected when
/// converting to [`FsrsState`] / [`FsrsRating`] (`InvalidState` / `InvalidRating`).
pub fn review(card: &FsrsCard, rating: FsrsRating, now_ms: i64) -> Result<FsrsCard, FsrsError> {
    if now_ms <= 0 {
        return Err(FsrsError::InvalidNow(now_ms));
    }
    if !card.stability.is_finite() {
        return Err(FsrsError::InvalidStability(card.stability));
    }
    if !card.difficulty.is_finite() {
        return Err(FsrsError::InvalidDifficulty(card.difficulty));
    }
    if let Some(last) = card.last_review_at {
        if last <= 0 {
            return Err(FsrsError::InvalidLastReviewAt(last));
        }
    }

    let previous_state = card.state;

    // Elapsed whole days: floor((now - last_review_at) / DAY_MS), using only non-negative
    // deltas. Without a previous review timestamp, fall back to the stored elapsed_days
    // for non-New cards and to 0 for New cards.
    let elapsed_days: i64 = match (card.last_review_at, previous_state) {
        (Some(last), _) => {
            let delta = now_ms.saturating_sub(last);
            if delta <= 0 {
                0
            } else {
                delta / DAY_MS
            }
        }
        (None, FsrsState::New) => 0,
        (None, _) => card.elapsed_days.max(0),
    };

    let reps = card.reps.max(0).saturating_add(1);
    let base_lapses = card.lapses.max(0);
    let previous_scheduled_days = card.scheduled_days.max(0);
    let previous_stability = clamp_stability(card.stability);
    let previous_difficulty = clamp_difficulty(card.difficulty);

    let mut next = FsrsCard {
        stability: previous_stability,
        difficulty: previous_difficulty,
        elapsed_days,
        scheduled_days: 0,
        reps,
        lapses: base_lapses,
        state: previous_state,
        due_at: now_ms,
        last_review_at: Some(now_ms),
    };

    match previous_state {
        FsrsState::New => {
            // First exposure: initial memory state from the chosen rating. Again -> 5 min
            // relearning, Hard -> 10 min learning, Good/Easy -> graduate straight to
            // Review with round(S0(rating)) days (3 / 15 days with default weights).
            next.stability = init_stability(rating);
            next.difficulty = init_difficulty(rating);
            match rating {
                FsrsRating::Again => {
                    next.state = FsrsState::Relearning;
                    next.lapses = base_lapses.saturating_add(1);
                    next.scheduled_days = 0;
                    next.due_at = now_ms.saturating_add(AGAIN_DELAY_MS);
                }
                FsrsRating::Hard => {
                    next.state = FsrsState::Learning;
                    next.scheduled_days = 0;
                    next.due_at = now_ms.saturating_add(HARD_DELAY_MS);
                }
                FsrsRating::Good | FsrsRating::Easy => {
                    let days = next_interval(next.stability);
                    next.state = FsrsState::Review;
                    next.scheduled_days = days;
                    next.due_at = due_after_days(now_ms, days);
                }
            }
        }
        FsrsState::Learning | FsrsState::Relearning => {
            // Short-term steps: Again -> +5 min (same state), Hard -> +10 min (same state),
            // Good / Easy -> graduate to Review. Difficulty is updated on every rating;
            // stability is untouched on Again/Hard and floored by S0(rating) on graduation.
            let updated_difficulty = next_difficulty(previous_difficulty, rating);
            next.difficulty = updated_difficulty;
            match rating {
                FsrsRating::Again => {
                    next.state = previous_state;
                    next.scheduled_days = 0;
                    next.due_at = now_ms.saturating_add(AGAIN_DELAY_MS);
                }
                FsrsRating::Hard => {
                    next.state = previous_state;
                    next.scheduled_days = 0;
                    next.due_at = now_ms.saturating_add(HARD_DELAY_MS);
                }
                FsrsRating::Good | FsrsRating::Easy => {
                    let retrievability = forgetting_curve(elapsed_days as f64, previous_stability);
                    let recalled_good = next_recall_stability(
                        updated_difficulty,
                        previous_stability,
                        retrievability,
                        FsrsRating::Good,
                    );
                    let recalled_easy = next_recall_stability(
                        updated_difficulty,
                        previous_stability,
                        retrievability,
                        FsrsRating::Easy,
                    );
                    let graduated_good =
                        clamp_stability(recalled_good.max(init_stability(FsrsRating::Good)));
                    let graduated_easy =
                        clamp_stability(recalled_easy.max(init_stability(FsrsRating::Easy)));
                    let good_days = next_interval(graduated_good);
                    let easy_days = next_interval(graduated_easy).max(good_days.saturating_add(1));
                    match rating {
                        FsrsRating::Easy => {
                            next.stability = graduated_easy;
                            next.scheduled_days = easy_days;
                        }
                        _ => {
                            next.stability = graduated_good;
                            next.scheduled_days = good_days;
                        }
                    }
                    next.state = FsrsState::Review;
                    next.due_at = due_after_days(now_ms, next.scheduled_days);
                }
            }
        }
        FsrsState::Review => {
            let retrievability = forgetting_curve(elapsed_days as f64, previous_stability);
            match rating {
                FsrsRating::Again => {
                    // Lapse: Relearning +5 min, lapses + 1, stability from the forget
                    // formula, difficulty updated as for any review.
                    next.stability = clamp_stability(next_forget_stability(
                        previous_difficulty,
                        previous_stability,
                        retrievability,
                    ));
                    next.difficulty = next_difficulty(previous_difficulty, rating);
                    next.lapses = base_lapses.saturating_add(1);
                    next.state = FsrsState::Relearning;
                    next.scheduled_days = 0;
                    next.due_at = now_ms.saturating_add(AGAIN_DELAY_MS);
                }
                FsrsRating::Hard | FsrsRating::Good | FsrsRating::Easy => {
                    // Successful recall: update stability from the recall formula and
                    // difficulty from the mean-reverting update, then schedule whole days.
                    let stability_hard = next_recall_stability(
                        previous_difficulty,
                        previous_stability,
                        retrievability,
                        FsrsRating::Hard,
                    );
                    let stability_good = next_recall_stability(
                        previous_difficulty,
                        previous_stability,
                        retrievability,
                        FsrsRating::Good,
                    );
                    let stability_easy = next_recall_stability(
                        previous_difficulty,
                        previous_stability,
                        retrievability,
                        FsrsRating::Easy,
                    );

                    // Enforce Hard < Good < Easy after rounding, like the reference
                    // schedulers: Hard is capped at Good, Good is then raised to at
                    // least Hard + 1 day, and Easy to at least Good + 1 day.
                    let hard_raw = next_interval(stability_hard);
                    let good_raw = next_interval(stability_good);
                    let easy_raw = next_interval(stability_easy);
                    let hard_days = hard_raw.min(good_raw);
                    let good_days = good_raw.max(hard_days.saturating_add(1));
                    let easy_days = easy_raw.max(good_days.saturating_add(1));

                    next.state = FsrsState::Review;
                    next.difficulty = next_difficulty(previous_difficulty, rating);
                    match rating {
                        FsrsRating::Hard => {
                            next.stability = clamp_stability(stability_hard);
                            next.scheduled_days = hard_days;
                        }
                        FsrsRating::Easy => {
                            // Consecutive Easy ratings must strictly extend the interval,
                            // even when rounding ties or the card is reviewed early with
                            // R = 1 (zero stability growth).
                            let days = easy_days.max(previous_scheduled_days.saturating_add(1));
                            next.stability = clamp_stability(stability_easy);
                            next.scheduled_days = days;
                        }
                        _ => {
                            next.stability = clamp_stability(stability_good);
                            next.scheduled_days = good_days;
                        }
                    }
                    next.due_at = due_after_days(now_ms, next.scheduled_days);
                }
            }
        }
    }

    Ok(next)
}

/// Apply one review rating with an optional maximum interval cap in whole days
/// (used by `Sprint` stage and `Intensive` preset where intervals cap at `<= 14` days).
pub fn review_with_max_interval(
    card: &FsrsCard,
    rating: FsrsRating,
    now_ms: i64,
    max_interval_days: Option<u16>,
) -> Result<FsrsCard, FsrsError> {
    let mut updated = review(card, rating, now_ms)?;
    if let Some(cap) = max_interval_days {
        let cap_i64 = i64::from(cap.max(1));
        if updated.scheduled_days > cap_i64 {
            updated.scheduled_days = cap_i64;
            updated.due_at = due_after_days(now_ms, cap_i64);
        }
    }
    Ok(updated)
}

/// Historical review event used to replay an FSRS card's memory state from scratch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewLogEvent {
    pub rating: u8,
    pub reviewed_at: i64,
}

/// Recompute an [`FsrsCard`] deterministically by replaying chronological
/// [`ReviewLogEvent`] records from a fresh card created at `initial_due_at`.
///
/// This enables lossless algorithm evolution (e.g. upgrading weights or
/// scheduler versions) directly from persisted `review_logs`.
pub fn replay_review_logs(
    initial_due_at: i64,
    events: &[ReviewLogEvent],
) -> Result<FsrsCard, FsrsError> {
    let mut sorted: Vec<ReviewLogEvent> = events.to_vec();
    sorted.sort_by_key(|event| event.reviewed_at);

    let mut card = FsrsCard::new(initial_due_at);
    for event in sorted {
        let rating = FsrsRating::from_u8(event.rating)?;
        card = review(&card, rating, event.reviewed_at)?;
    }
    Ok(card)
}
