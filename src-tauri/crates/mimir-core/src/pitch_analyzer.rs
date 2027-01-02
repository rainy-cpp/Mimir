//! Lightweight YIN pitch analysis for the Speaking & Pronunciation module.
//!
//! Pure Rust (`std` only): no DSP crates, no I/O, no clocks, no randomness.
//! Intended for short learner recordings (a few seconds to ~1 minute of 16 kHz
//! mono PCM, though 8 kHz / 44.1 kHz / 48 kHz work too).
//!
//! # Algorithm
//!
//! [`yin_pitch`] is the classic YIN estimator (de Cheveigné & Kawahara, 2002):
//!
//! 1. difference function `d(τ) = Σ (x[j] − x[j+τ])²` for lags `τ` from 1 up to
//!    `min(ceil(sr / fmin), n / 2)`;
//! 2. cumulative mean normalised difference `d'(τ) = d(τ) / ((1/τ) Σ_{k≤τ} d(k))`;
//! 3. the first lag in `[sr / fmax, sr / fmin]` whose `d'` drops below `0.15`
//!    is chosen, then walked down to the bottom of its dip;
//! 4. the period is refined with parabolic interpolation on `d` around the dip
//!    and converted to Hz (`sr / τ`). No dip below the threshold → `None`
//!    (unvoiced / silence / noise).
//!
//! [`extract_pitch_curve`] applies YIN frame by frame:
//!
//! - input is decimated to roughly 8 kHz (box-average anti-alias) for speed,
//!   because the analysed range is only [`PITCH_MIN_HZ`]..=[`PITCH_MAX_HZ`];
//! - frames are ~40 ms with a ~20 ms hop;
//! - frames below a voicing energy gate (`max(0.002, peak_frame_rms * 0.05)`)
//!   and frames for which YIN finds no period are skipped, so **only voiced
//!   frames** contribute;
//! - each voiced pitch is mapped to `0.0..=1.0` with [`normalize_pitch`] (log
//!   scale 70–400 Hz) and the resulting curve is evenly resampled to at most
//!   120 points.
//!
//! Silence, clips shorter than one 40 ms frame, `sample_rate == 0`, and clips
//! without any voiced frame all return an empty `Vec`. Nothing panics.
//!
//! All helper mappings are invertible on the valid range:
//! [`denormalize_pitch`] reverses [`normalize_pitch`], and [`median_pitch`]
//! returns the median pitch of a normalized curve in Hz.

/// Lowest analysed fundamental frequency (Hz) — also the `0.0` end of [`normalize_pitch`].
pub const PITCH_MIN_HZ: f32 = 70.0;
/// Highest analysed fundamental frequency (Hz) — also the `1.0` end of [`normalize_pitch`].
pub const PITCH_MAX_HZ: f32 = 400.0;

/// Internal analysis sample rate target (input above ~8 kHz is decimated).
const TARGET_SAMPLE_RATE: u32 = 8_000;
/// Analysis frame length.
const FRAME_MS: f64 = 40.0;
/// Hop between consecutive analysis frames.
const HOP_MS: f64 = 20.0;
/// Maximum number of points in a returned pitch curve.
pub const MAX_CURVE_POINTS: usize = 120;
/// YIN absolute threshold on the CMNDF dip.
const YIN_THRESHOLD: f64 = 0.15;
/// Absolute frame-RMS floor for the voicing energy gate.
const VOICING_FLOOR: f32 = 0.002;
/// A frame is considered for pitch when its RMS is at least `peak_frame_rms * this`.
const VOICING_PEAK_RATIO: f32 = 0.05;

/// Map a fundamental frequency (Hz) onto `0.0..=1.0` with a log scale from
/// [`PITCH_MIN_HZ`] (70 Hz → `0.0`) to [`PITCH_MAX_HZ`] (400 Hz → `1.0`).
///
/// Values outside the range are clamped (≤70 Hz → `0.0`, ≥400 Hz → `1.0`).
/// `NaN` maps to `0.0`; `+inf` clamps to `1.0`. The mapping is strictly
/// increasing on 70..400 Hz.
pub fn normalize_pitch(freq_hz: f32) -> f32 {
    if freq_hz.is_nan() || freq_hz <= PITCH_MIN_HZ {
        return 0.0;
    }
    if freq_hz >= PITCH_MAX_HZ {
        return 1.0;
    }
    let ratio = (freq_hz as f64 / PITCH_MIN_HZ as f64).ln()
        / (PITCH_MAX_HZ as f64 / PITCH_MIN_HZ as f64).ln();
    (ratio as f32).clamp(0.0, 1.0)
}

/// Inverse of [`normalize_pitch`]: map a `0.0..=1.0` curve value back to Hz.
///
/// Values outside `0.0..=1.0` are clamped; `NaN` maps to [`PITCH_MIN_HZ`].
pub fn denormalize_pitch(normalized: f32) -> f32 {
    if normalized.is_nan() {
        return PITCH_MIN_HZ;
    }
    let clamped = normalized.clamp(0.0, 1.0);
    let hz = PITCH_MIN_HZ as f64 * (PITCH_MAX_HZ as f64 / PITCH_MIN_HZ as f64).powf(clamped as f64);
    hz as f32
}

/// Median pitch (Hz) of a normalized curve produced by [`extract_pitch_curve`].
///
/// Non-finite curve values are ignored. Returns `None` for an empty (or
/// all-non-finite) curve. For an even number of points the mean of the two
/// middle values is returned.
pub fn median_pitch(curve: &[f32]) -> Option<f32> {
    let mut hz: Vec<f32> = curve
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .map(denormalize_pitch)
        .collect();
    if hz.is_empty() {
        return None;
    }
    hz.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = hz.len() / 2;
    if hz.len().is_multiple_of(2) {
        let left = hz.get(mid.saturating_sub(1)).copied()?;
        let right = hz.get(mid).copied()?;
        Some((left + right) / 2.0)
    } else {
        hz.get(mid).copied()
    }
}

/// Estimate the fundamental frequency (Hz) of one analysis buffer with YIN.
///
/// `samples` is treated as a single frame (for example 40 ms of 8–16 kHz mono
/// PCM). `fmin`/`fmax` bound the search (use [`PITCH_MIN_HZ`] /
/// [`PITCH_MAX_HZ`] for the app range; `fmax` should stay below `sample_rate / 2`).
///
/// Returns `None` for empty/too-short buffers, invalid bounds or sample rate,
/// silence, or unvoiced material whose CMNDF never dips below `0.15`. Never
/// panics.
pub fn yin_pitch(samples: &[f32], sample_rate: u32, fmin: f32, fmax: f32) -> Option<f32> {
    if samples.is_empty() || sample_rate == 0 {
        return None;
    }
    if !fmin.is_finite() || !fmax.is_finite() || fmin <= 0.0 || fmax <= fmin {
        return None;
    }

    let sr = sample_rate as f64;
    let n = samples.len();

    // Lag search range. Never search beyond half the buffer so the integration
    // window (n - tau_max) is at least as long as the longest lag considered.
    let tau_min = ((sr / fmax as f64).floor() as usize).max(1);
    let tau_max = ((sr / fmin as f64).ceil() as usize).min(n / 2);
    if tau_max <= tau_min + 1 {
        return None;
    }
    let window = n - tau_max;
    if window < 8 {
        return None;
    }

    // 1. Difference function. d[0] is unused.
    let mut diff = vec![0.0_f64; tau_max + 1];
    let head = samples.get(..window).unwrap_or(&[]);
    for (tau, slot) in diff.iter_mut().enumerate().skip(1) {
        let shifted = samples.get(tau..tau + window).unwrap_or(&[]);
        let mut sum = 0.0_f64;
        for (&raw_a, &raw_b) in head.iter().zip(shifted.iter()) {
            let delta = f64::from(finite_or_zero(raw_a)) - f64::from(finite_or_zero(raw_b));
            sum += delta * delta;
        }
        *slot = sum;
    }

    // 2. Cumulative mean normalised difference (CMNDF). cmndf[0] stays 1.0.
    let mut cmndf = vec![1.0_f64; tau_max + 1];
    let mut running_sum = 0.0_f64;
    for (tau, (d_val, c_slot)) in diff
        .iter()
        .copied()
        .zip(cmndf.iter_mut())
        .enumerate()
        .skip(1)
    {
        running_sum += d_val;
        *c_slot = if running_sum > 0.0 {
            d_val * tau as f64 / running_sum
        } else {
            1.0
        };
    }

    // 3. First dip below the threshold inside the allowed lag range.
    let mut tau_best: Option<usize> = None;
    let mut tau = tau_min;
    while tau <= tau_max {
        let cur = cmndf.get(tau).copied().unwrap_or(1.0);
        if cur < YIN_THRESHOLD {
            while tau < tau_max
                && cmndf.get(tau + 1).copied().unwrap_or(1.0)
                    < cmndf.get(tau).copied().unwrap_or(1.0)
            {
                tau += 1;
            }
            tau_best = Some(tau);
            break;
        }
        tau += 1;
    }
    let tau_best = tau_best?;

    // 4. Parabolic interpolation on the raw difference function around the dip.
    let mut refined_tau = tau_best as f64;
    if tau_best > 1 && tau_best < tau_max {
        if let (Some(&y0), Some(&y1), Some(&y2)) = (
            diff.get(tau_best - 1),
            diff.get(tau_best),
            diff.get(tau_best + 1),
        ) {
            let denominator = y0 - 2.0 * y1 + y2;
            if denominator.abs() > f64::EPSILON {
                let shift = 0.5 * (y0 - y2) / denominator;
                if shift.is_finite() {
                    refined_tau += shift.clamp(-0.5, 0.5);
                }
            }
        }
    }
    if refined_tau <= 0.0 {
        return None;
    }

    let frequency = sr / refined_tau;
    if !frequency.is_finite() || frequency <= 0.0 {
        return None;
    }
    Some(frequency.clamp(fmin as f64, fmax as f64) as f32)
}

/// Extract a normalised pitch contour (`0.0..=1.0`, ≤120 points) from mono PCM.
///
/// Only voiced frames contribute: silent frames and frames where YIN finds no
/// periodic dip are dropped. The voiced pitch values are mapped with
/// [`normalize_pitch`] and evenly resampled (endpoints inclusive) to at most
/// 120 points. Returns an empty vector when there is no voiced frame, the
/// clip is shorter than one ~40 ms frame, the samples are empty, or the sample
/// rate is zero. Never panics; non-finite samples are treated as silence.
///
/// 16 kHz input is decimated to 8 kHz internally; 8 kHz input is analysed as
/// is; other rates are decimated towards ~8 kHz. The effective rate is derived
/// from the integer decimation factor, so timing stays exact.
pub fn extract_pitch_curve(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    if samples.is_empty() || sample_rate == 0 {
        return Vec::new();
    }

    // Decimate towards ~8 kHz with a box average (mild anti-alias low-pass).
    let factor = ((sample_rate as f64 / TARGET_SAMPLE_RATE as f64).round() as usize).max(1);
    let signal = decimate(samples, factor);
    let effective_sr = ((sample_rate as f64 / factor as f64).round() as u32).max(1);

    let frame_len = ((effective_sr as f64 * FRAME_MS / 1000.0).round() as usize).max(8);
    let hop_len = ((effective_sr as f64 * HOP_MS / 1000.0).round() as usize).max(1);
    if signal.len() < frame_len {
        return Vec::new();
    }

    let frame_count = (signal.len() - frame_len) / hop_len + 1;

    // Frame energies first, so the voicing gate is relative to the loudest frame.
    let mut frame_rms = Vec::with_capacity(frame_count);
    for k in 0..frame_count {
        let start = k * hop_len;
        let frame = signal.get(start..start + frame_len).unwrap_or(&[]);
        let sum_sq: f64 = frame
            .iter()
            .map(|&value| {
                let value = f64::from(value);
                value * value
            })
            .sum();
        frame_rms.push((sum_sq / frame_len as f64).sqrt() as f32);
    }
    let peak_rms = frame_rms.iter().copied().fold(0.0_f32, f32::max);
    let gate = (peak_rms * VOICING_PEAK_RATIO).max(VOICING_FLOOR);

    // YIN on the voiced candidates only.
    let mut voiced = Vec::new();
    for (k, &rms) in frame_rms.iter().enumerate() {
        if rms < gate {
            continue;
        }
        let start = k * hop_len;
        let frame = signal.get(start..start + frame_len).unwrap_or(&[]);
        if let Some(frequency) = yin_pitch(frame, effective_sr, PITCH_MIN_HZ, PITCH_MAX_HZ) {
            voiced.push(normalize_pitch(frequency));
        }
    }

    if voiced.is_empty() {
        return Vec::new();
    }
    evenly_downsample(&voiced, MAX_CURVE_POINTS)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Box-average decimation by `factor`; sanitises non-finite samples to zero.
fn decimate(samples: &[f32], factor: usize) -> Vec<f32> {
    if factor <= 1 {
        return samples.iter().copied().map(finite_or_zero).collect();
    }
    let mut out = Vec::with_capacity(samples.len() / factor);
    for chunk in samples.chunks_exact(factor) {
        let sum: f64 = chunk
            .iter()
            .map(|&value| finite_or_zero(value) as f64)
            .sum();
        out.push((sum / factor as f64) as f32);
    }
    out
}

/// Evenly resample to at most `max_points` values, keeping both endpoints.
fn evenly_downsample(values: &[f32], max_points: usize) -> Vec<f32> {
    if values.len() <= max_points || max_points < 2 {
        return values.to_vec();
    }
    let last = (values.len() - 1) as f64;
    let step_denominator = (max_points - 1) as f64;
    (0..max_points)
        .map(|i| {
            let index = (i as f64 * last / step_denominator).round() as usize;
            values
                .get(index.min(values.len() - 1))
                .copied()
                .unwrap_or(0.0)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
