//! Acoustic fluency metrics for the Speaking & Pronunciation module.
//!
//! Pure, deterministic and panic-free: no I/O, no clocks, no randomness.
//!
//! - [`compute_speech_metrics`]: turn already-known facts (duration, word count,
//!   pauses, filler count) into a [`SpeechMetrics`] DTO. Non-finite/negative
//!   numbers are sanitised to `0`; `duration_sec` is rounded to 2 decimals,
//!   `wpm` to 1 decimal (`word_count / (duration_sec / 60)`), and
//!   `max_pause_sec` is the largest sanitised pause (or `0`).
//! - [`count_words`]: English word count. A word is a run of alphanumeric
//!   characters; apostrophes inside a word keep it together, so contractions
//!   and possessives (`don't`, `it’s`, `students'`) count as one word.
//!   Punctuation (commas, periods, hyphens, dashes, quotes, ...) separates
//!   words, so `well-known` counts as two and `3.14` as two; numbers count as
//!   words.
//! - [`count_fillers`]: case-insensitive, whole-word count of spoken fillers
//!   `um`, `uh`, `er`, `erm`, `ah`, `hmm`, `mm` (`Summer` / `her` do not count).
//! - [`detect_pause_secs`]: 20 ms non-overlapping RMS frames over 16 kHz mono
//!   PCM. A frame is silent when its RMS is below
//!   `max(SILENCE_ABS_FLOOR, peak_frame_rms * SILENCE_PEAK_RATIO)`. Silent runs
//!   separated by a tiny non-silent gap (≤ `PAUSE_MERGE_GAP_SECS`, 60 ms) are
//!   merged, then runs of at least `MIN_PAUSE_SECS` (0.25 s) are returned in
//!   chronological order, measured from real sample positions. Leading and
//!   trailing silence count as pauses; a completely silent clip is one pause
//!   equal to its full duration. Other sample rates work too (frame size scales
//!   with `sample_rate`).
//! - [`analyze_speech`]: convenience composition — duration and pauses from the
//!   PCM samples, words and fillers from the transcript.
//!
//! Note on WPM: it is derived from the *rounded* `duration_sec` so the returned
//! fields stay consistent (e.g. a 0.004 s clip rounds to `0.0` s and therefore
//! reports `0.0` wpm instead of an absurd spike). `max_pause_sec` is not
//! rounded. `analyze_speech`/`detect_pause_secs` produce clean sample-based
//! pause lengths for common sample rates.

use serde::{Deserialize, Serialize};

/// Acoustic fluency metrics computed from a recorded answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpeechMetrics {
    pub duration_sec: f64,
    pub word_count: u32,
    pub wpm: f64,
    pub max_pause_sec: f64,
    pub filler_count: u32,
}

/// Analysis frame length used by [`detect_pause_secs`] (20 ms).
pub const PAUSE_FRAME_SECS: f64 = 0.02;
/// Minimum silence run length that counts as a pause (0.25 s).
pub const MIN_PAUSE_SECS: f64 = 0.25;
/// Absolute RMS floor below which a frame is always silence.
pub const SILENCE_ABS_FLOOR: f32 = 0.004;
/// A frame is silent when its RMS is below `peak_frame_rms * this ratio`.
pub const SILENCE_PEAK_RATIO: f32 = 0.08;
/// Non-silent gaps up to this length (60 ms) are merged inside a pause.
pub const PAUSE_MERGE_GAP_SECS: f64 = 0.06;

/// Input to [`compute_speech_metrics`]. All fields are caller-supplied; invalid
/// numeric values are sanitised to `0` rather than rejected.
#[derive(Debug, Clone, Default)]
pub struct SpeechMetricsInput {
    /// Recording duration in seconds.
    pub duration_sec: f64,
    /// Number of spoken words (see [`count_words`]).
    pub word_count: u32,
    /// Durations (seconds) of detected pauses; only the largest is kept.
    pub pause_secs: Vec<f64>,
    /// Number of filler words (see [`count_fillers`]).
    pub filler_count: u32,
}

/// Compute the fluency metrics DTO from pre-computed facts.
///
/// - Non-finite or negative `duration_sec` / pauses are treated as `0`.
/// - `duration_sec` is rounded to 2 decimals.
/// - `wpm = word_count / (duration_sec / 60)` rounded to 1 decimal; `0.0` when
///   the sanitised, rounded duration is zero.
/// - `max_pause_sec` is the maximum sanitised pause, or `0.0` when there are none.
/// - `word_count` and `filler_count` are passed through unchanged.
pub fn compute_speech_metrics(input: &SpeechMetricsInput) -> SpeechMetrics {
    let duration_sec = round_to_decimals(sanitize_non_negative(input.duration_sec), 2);
    let wpm = if duration_sec > 0.0 {
        // Derive from the rounded duration so duration_sec == 0.0 implies wpm == 0.0.
        let raw_wpm = input.word_count as f64 / (duration_sec / 60.0);
        round_to_decimals(raw_wpm, 1)
    } else {
        0.0
    };
    let max_pause_sec = input
        .pause_secs
        .iter()
        .map(|&pause| sanitize_non_negative(pause))
        .fold(0.0_f64, f64::max);

    SpeechMetrics {
        duration_sec,
        word_count: input.word_count,
        wpm,
        max_pause_sec,
        filler_count: input.filler_count,
    }
}

/// Count English words in a transcript.
///
/// A word starts at an alphanumeric character. Apostrophes (`'`, `’`, `ʼ`, `＇`)
/// keep a word together only when they sit between word characters, so
/// `don't`, `it’s`, `O'Brien` and `students'` each count as one word while
/// `rock 'n' roll` counts as three. All other punctuation is a word separator
/// (`hello,world` → 2, `well-known` → 2). Pure punctuation / whitespace text
/// yields `0`.
pub fn count_words(text: &str) -> u32 {
    let mut count = 0u32;
    let mut in_word = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            if !in_word {
                count = count.saturating_add(1);
                in_word = true;
            }
        } else if is_apostrophe(c) && in_word {
            // Keep the word open only when this apostrophe is followed by a word character.
            match chars.peek() {
                Some(next) if next.is_alphanumeric() => {}
                _ => in_word = false,
            }
        } else {
            in_word = false;
        }
    }
    count
}

/// Count spoken filler words: `um`, `uh`, `er`, `erm`, `ah`, `hmm`, `mm`.
///
/// Matching is case-insensitive and whole-word: text is split into runs of
/// alphanumeric characters, so `Um,`, `UH...` and `Hmm!` count but `Summer`,
/// `her` and `umbrella` do not. Apostrophes/dashes are separators, so
/// `uh-huh` counts one filler (`uh`) and `mm-hmm` counts two (`mm`, `hmm`).
pub fn count_fillers(text: &str) -> u32 {
    const FILLERS: &[&str] = &["um", "uh", "er", "erm", "ah", "hmm", "mm"];

    let mut count = 0u32;
    let mut token = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() {
            token.push(c);
        } else if !token.is_empty() {
            if FILLERS
                .iter()
                .any(|filler| token.eq_ignore_ascii_case(filler))
            {
                count = count.saturating_add(1);
            }
            token.clear();
        }
    }
    count
}

/// Detect pauses in mono PCM samples.
///
/// Returns silence runs of at least 0.25 s in chronological order, in seconds.
/// See the module docs for the exact RMS/threshold/merge heuristic. Empty
/// samples, `sample_rate == 0`, pure speech and clips shorter than 0.25 s all
/// return an empty vector; non-finite samples are treated as silence (`0`).
pub fn detect_pause_secs(samples: &[f32], sample_rate: u32) -> Vec<f64> {
    if samples.is_empty() || sample_rate == 0 {
        return Vec::new();
    }

    let sr = sample_rate as f64;
    let frame_len = ((sample_rate as f64) * PAUSE_FRAME_SECS).round().max(1.0) as usize;
    let total_frames = samples.len().div_ceil(frame_len);

    // RMS per non-overlapping frame; the last frame may be partial.
    let mut frame_rms = Vec::with_capacity(total_frames);
    let mut peak_rms = 0.0_f32;
    for frame in samples.chunks(frame_len) {
        let sum_sq: f64 = frame
            .iter()
            .map(|&sample| {
                let value = if sample.is_finite() {
                    sample as f64
                } else {
                    0.0
                };
                value * value
            })
            .sum();
        let rms = (sum_sq / frame.len() as f64).sqrt() as f32;
        peak_rms = peak_rms.max(rms);
        frame_rms.push(rms);
    }

    let threshold = (peak_rms * SILENCE_PEAK_RATIO).max(SILENCE_ABS_FLOOR);
    // A frame is silent when strictly below the threshold (and therefore also all-zero audio).
    let is_silent: Vec<bool> = frame_rms.iter().map(|&rms| rms < threshold).collect();

    // Collect maximal runs of silent frames as (start_frame, end_frame_exclusive).
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut frame = 0usize;
    while frame < total_frames {
        if !is_silent.get(frame).copied().unwrap_or(false) {
            frame += 1;
            continue;
        }
        let start = frame;
        while frame < total_frames && is_silent.get(frame).copied().unwrap_or(false) {
            frame += 1;
        }
        runs.push((start, frame));
    }

    // Merge silent runs separated by only a tiny non-silent blip.
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    for (start, end) in runs {
        if let Some(last) = merged.last_mut() {
            let gap_secs = (start - last.1) as f64 * frame_len as f64 / sr;
            if gap_secs <= PAUSE_MERGE_GAP_SECS {
                last.1 = end;
                continue;
            }
        }
        merged.push((start, end));
    }

    // Convert to seconds from real sample positions (exact for a trailing partial frame),
    // keeping only runs of at least MIN_PAUSE_SECS.
    let mut pauses = Vec::new();
    for (start, end) in merged {
        let start_sample = (start * frame_len).min(samples.len());
        let end_sample = (end * frame_len).min(samples.len());
        let secs = (end_sample - start_sample) as f64 / sr;
        if secs >= MIN_PAUSE_SECS {
            pauses.push(secs);
        }
    }
    pauses
}

/// Analyse one recorded answer: duration and pauses come from the PCM samples
/// (mono, `sample_rate` Hz), word and filler counts from `transcript`.
///
/// Never panics. Empty/short samples yield `duration_sec == 0.0` (or the very
/// short true duration for tiny clips), no pauses and `wpm == 0.0`; an empty
/// transcript yields zero words and zero fillers. `sample_rate == 0` is treated
/// as unknown, contributing `0.0` duration and no pauses.
pub fn analyze_speech(samples: &[f32], sample_rate: u32, transcript: &str) -> SpeechMetrics {
    let duration_sec = if sample_rate == 0 {
        0.0
    } else {
        samples.len() as f64 / sample_rate as f64
    };
    let pause_secs = detect_pause_secs(samples, sample_rate);
    compute_speech_metrics(&SpeechMetricsInput {
        duration_sec,
        word_count: count_words(transcript),
        pause_secs,
        filler_count: count_fillers(transcript),
    })
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn sanitize_non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn round_to_decimals(value: f64, decimals: i32) -> f64 {
    let factor = 10_f64.powi(decimals);
    (value * factor).round() / factor
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{02BC}' | '\u{FF07}')
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
