//! Pure Rust PCM audio DSP helpers for zero-FFmpeg raw audio import (Phase 3.2).
//!
//! - [`mix_to_mono`]: downmix interleaved multi-channel `f32` PCM to mono.
//! - [`resample_to_16k`]: resample mono PCM from any positive sample rate to
//!   16 kHz `f32` PCM (linear interpolation with NaN/Inf clamping).
//! - [`refine_vad_segments`]: filter tiny noise bursts, merge fragmented
//!   pauses, split overly long spans, and guarantee monotonic non-overlapping
//!   millisecond timestamps.
//! - [`energy_vad_spans`]: deterministic energy-based fallback VAD when an
//!   external Silero VAD ONNX model is not installed.

use serde::{Deserialize, Serialize};

/// Target Whisper / Silero VAD sample rate (16 kHz).
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// One detected speech interval in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VadSpan {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl VadSpan {
    pub fn duration_ms(self) -> i64 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

/// Mix interleaved multi-channel `f32` PCM samples down to mono.
/// Non-finite values are treated as silence (`0.0`).
pub fn mix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if interleaved.is_empty() || channels == 0 {
        return Vec::new();
    }
    if channels == 1 {
        return interleaved
            .iter()
            .map(|&s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
    }

    let mut mono = Vec::with_capacity(interleaved.len() / channels + 1);
    for frame in interleaved.chunks(channels) {
        let sum: f32 = frame
            .iter()
            .map(|&s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .sum();
        mono.push((sum / frame.len() as f32).clamp(-1.0, 1.0));
    }
    mono
}

/// Linearly resample mono PCM from `from_rate` Hz to `to_rate` Hz.
pub fn resample_linear(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if input.is_empty() || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    if from_rate == to_rate {
        return input
            .iter()
            .map(|&s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
    }
    let ratio = f64::from(from_rate) / f64::from(to_rate);
    let out_len =
        ((input.len() as f64) * f64::from(to_rate) / f64::from(from_rate)).round() as usize;
    if out_len == 0 {
        return Vec::new();
    }
    let last_idx = input.len() - 1;
    let last_sample = input.get(last_idx).copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let left_idx = pos.floor() as usize;
        let frac = (pos - left_idx as f64) as f32;
        let left = input.get(left_idx).copied().unwrap_or(last_sample);
        let right = input.get(left_idx + 1).copied().unwrap_or(left);
        let val = left + (right - left) * frac;
        out.push(if val.is_finite() {
            val.clamp(-1.0, 1.0)
        } else {
            0.0
        });
    }
    out
}

/// Resample mono PCM directly to 16 kHz.
pub fn resample_to_16k(mono: &[f32], src_rate: u32) -> Vec<f32> {
    resample_linear(mono, src_rate, TARGET_SAMPLE_RATE)
}

/// Filter tiny noise fragments (`duration < min_speech_ms`), merge adjacent
/// speech spans separated by pauses `<= max_merge_gap_ms` (without exceeding
/// `max_segment_ms`), and enforce strict monotonic non-overlapping timestamps.
pub fn refine_vad_segments(
    raw_spans: &[VadSpan],
    min_speech_ms: i64,
    max_merge_gap_ms: i64,
    max_segment_ms: i64,
) -> Vec<VadSpan> {
    let mut cleaned: Vec<VadSpan> = raw_spans
        .iter()
        .copied()
        .filter(|span| span.start_ms >= 0 && span.end_ms > span.start_ms)
        .filter(|span| span.duration_ms() >= min_speech_ms.max(1))
        .collect();

    cleaned.sort_by_key(|s| (s.start_ms, s.end_ms));

    let mut merged: Vec<VadSpan> = Vec::with_capacity(cleaned.len());
    for span in cleaned {
        match merged.last_mut() {
            Some(prev) => {
                let gap = span.start_ms.saturating_sub(prev.end_ms);
                let combined_end = prev.end_ms.max(span.end_ms);
                let combined_dur = combined_end.saturating_sub(prev.start_ms);
                if gap <= max_merge_gap_ms && combined_dur <= max_segment_ms {
                    prev.end_ms = combined_end;
                } else {
                    let clamped_start = span.start_ms.max(prev.end_ms);
                    if span.end_ms > clamped_start {
                        merged.push(VadSpan {
                            start_ms: clamped_start,
                            end_ms: span.end_ms,
                        });
                    }
                }
            }
            None => merged.push(span),
        }
    }

    // Split any individual segment still longer than `max_segment_ms` so Whisper
    // never exceeds its 30-second context window.
    let mut final_spans: Vec<VadSpan> = Vec::with_capacity(merged.len());
    let cap = max_segment_ms.max(1_000);
    for span in merged {
        let mut cursor = span.start_ms;
        while cursor < span.end_ms {
            let next_end = (cursor + cap).min(span.end_ms);
            if next_end - cursor >= min_speech_ms.max(1) || final_spans.is_empty() {
                final_spans.push(VadSpan {
                    start_ms: cursor,
                    end_ms: next_end,
                });
            }
            cursor = next_end;
        }
    }
    final_spans
}

/// Pure-Rust energy-based VAD fallback operating on 16 kHz mono PCM.
pub fn energy_vad_spans(
    samples_16k: &[f32],
    frame_ms: u32,
    rms_threshold: f32,
    min_silence_ms: i64,
    min_speech_ms: i64,
) -> Vec<VadSpan> {
    if samples_16k.is_empty() || frame_ms == 0 {
        return Vec::new();
    }
    let frame_samples = ((TARGET_SAMPLE_RATE as usize * frame_ms as usize) / 1000).max(1);
    let mut raw_spans: Vec<VadSpan> = Vec::new();
    let mut active_start: Option<i64> = None;
    let mut silence_run_ms: i64 = 0;
    let mut last_speech_end_ms: i64 = 0;

    for (idx, chunk) in samples_16k.chunks(frame_samples).enumerate() {
        let energy: f32 = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
        let rms = energy.sqrt();
        let frame_start_ms = (idx as i64) * i64::from(frame_ms);
        let frame_end_ms =
            frame_start_ms + ((chunk.len() as i64 * 1000) / i64::from(TARGET_SAMPLE_RATE)).max(1);

        if rms >= rms_threshold {
            if active_start.is_none() {
                active_start = Some(frame_start_ms);
            }
            last_speech_end_ms = frame_end_ms;
            silence_run_ms = 0;
        } else if let Some(start) = active_start {
            silence_run_ms += i64::from(frame_ms);
            if silence_run_ms >= min_silence_ms {
                raw_spans.push(VadSpan {
                    start_ms: start,
                    end_ms: last_speech_end_ms.max(start),
                });
                active_start = None;
                silence_run_ms = 0;
            }
        }
    }

    if let Some(start) = active_start {
        raw_spans.push(VadSpan {
            start_ms: start,
            end_ms: last_speech_end_ms.max(start),
        });
    }

    refine_vad_segments(&raw_spans, min_speech_ms, min_silence_ms / 2, 25_000)
}
