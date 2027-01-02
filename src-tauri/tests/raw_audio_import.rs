//! Integration tests for pure-Rust `symphonia` raw-audio decoding, VAD
//! segmentation, cancellable offline transcription, and atomic draft import
//! (Phase 4, Dimension 2).

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use hound::{SampleFormat, WavSpec, WavWriter};
use mimir_core::audio_dsp::VadSpan;
use mimir_lib::db::repo_materials::{find_material, get_sentences};
use mimir_lib::db::Database;
use mimir_lib::error::AppResult;
use mimir_lib::features::listening::{
    confirm_raw_audio_draft, transcribe_raw_audio_to_draft, SegmentTranscriber,
};
use mimir_lib::services::asr::{
    decode_audio_file_to_16k_mono, EnergyVadSegmenter, VadSegmenter, TARGET_SAMPLE_RATE,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimir_raw_audio_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Synthesize a stereo 44.1 kHz 16-bit WAV containing two clear 0.7 s speech-like
/// tone bursts separated by 0.8 s silence.
fn write_synthetic_stereo_wav(path: &Path) {
    let spec = WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec).unwrap();
    let total_sec = 3.0_f64;
    let total_frames = (total_sec * f64::from(spec.sample_rate)) as usize;
    for i in 0..total_frames {
        let t = i as f64 / f64::from(spec.sample_rate);
        let active = (0.3..1.0).contains(&t) || (1.8..2.5).contains(&t);
        let amp = if active {
            ((2.0 * std::f64::consts::PI * 300.0 * t).sin() * 0.6 * f64::from(i16::MAX)) as i16
        } else {
            0i16
        };
        writer.write_sample(amp).unwrap();
        writer.write_sample(amp).unwrap();
    }
    writer.finalize().unwrap();
}

struct MockTranscriber {
    calls: AtomicUsize,
    cancel_on_call: Option<(usize, CancellationToken)>,
}

impl SegmentTranscriber for MockTranscriber {
    fn transcribe_pcm_16k(&self, samples_16k: &[f32]) -> AppResult<String> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((target, token)) = &self.cancel_on_call {
            if n == *target {
                token.cancel();
            }
        }
        Ok(format!(
            "Recognized sentence {n} ({} samples)",
            samples_16k.len()
        ))
    }
}

struct StaticVad(Vec<VadSpan>);

impl VadSegmenter for StaticVad {
    fn segment_16k(&self, _samples_16k: &[f32]) -> AppResult<Vec<VadSpan>> {
        Ok(self.0.clone())
    }
}

#[test]
fn symphonia_decodes_stereo_wav_to_16k_mono_and_vad_produces_monotonic_spans() {
    let dir = temp_dir("decode_vad");
    let wav_path = dir.join("sample.wav");
    write_synthetic_stereo_wav(&wav_path);

    let decoded = decode_audio_file_to_16k_mono(&wav_path).unwrap();
    assert_eq!(decoded.sample_rate, TARGET_SAMPLE_RATE);
    assert!((decoded.duration_ms - 3000).abs() <= 50);

    let vad = EnergyVadSegmenter::default();
    let transcriber = MockTranscriber {
        calls: AtomicUsize::new(0),
        cancel_on_call: None,
    };
    let cancel = CancellationToken::new();
    let progress_events = Arc::new(AtomicUsize::new(0));
    let cb_counter = Arc::clone(&progress_events);

    let mut draft = transcribe_raw_audio_to_draft(
        "task_1",
        "Raw IELTS Clip",
        &wav_path,
        &vad,
        &transcriber,
        &cancel,
        &move |_| {
            cb_counter.fetch_add(1, Ordering::SeqCst);
        },
    )
    .unwrap();

    assert_eq!(draft.segments.len(), 2);
    assert!(draft.segments[0].start_ms < draft.segments[0].end_ms);
    assert!(draft.segments[0].end_ms <= draft.segments[1].start_ms);
    assert!(progress_events.load(Ordering::SeqCst) >= 4);

    // User tweaks text during preview before confirming atomic import
    draft.segments[0].text = "Welcome to the IELTS listening test.".to_string();
    draft.segments[1].text = "Please write no more than two words.".to_string();

    let db = Database::open_in_memory().unwrap();
    let materials_dir = dir.join("materials");
    let mat_id = confirm_raw_audio_draft(
        &db,
        &materials_dir,
        &draft,
        None,
        Some("Section 1"),
        1_700_000_000_000,
    )
    .unwrap();

    let mat = db
        .with_read(|c| find_material(c, &mat_id))
        .unwrap()
        .unwrap();
    assert_eq!(mat.title, "Raw IELTS Clip");
    assert_eq!(mat.total_sentences, 2);
    assert!(Path::new(&mat.audio_path).is_file());

    let sentences = db.with_read(|c| get_sentences(c, &mat_id)).unwrap();
    assert_eq!(sentences.len(), 2);
    assert_eq!(sentences[0].content, "Welcome to the IELTS listening test.");
    assert_eq!(sentences[1].content, "Please write no more than two words.");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn raw_audio_import_aborts_immediately_on_cancel_with_zero_db_writes() {
    let dir = temp_dir("cancel");
    let wav_path = dir.join("sample.wav");
    write_synthetic_stereo_wav(&wav_path);

    let cancel = CancellationToken::new();
    let vad = StaticVad(vec![
        VadSpan {
            start_ms: 0,
            end_ms: 800,
        },
        VadSpan {
            start_ms: 900,
            end_ms: 1700,
        },
        VadSpan {
            start_ms: 1800,
            end_ms: 2600,
        },
    ]);
    let transcriber = MockTranscriber {
        calls: AtomicUsize::new(0),
        cancel_on_call: Some((1, cancel.clone())),
    };

    let err = transcribe_raw_audio_to_draft(
        "task_cancel",
        "Cancelled Clip",
        &wav_path,
        &vad,
        &transcriber,
        &cancel,
        &|_| {},
    )
    .unwrap_err();

    assert_eq!(err.code(), "TASK_CANCELLED");
    // Must stop right after segment 1 and never transcribe segments 2 or 3.
    assert_eq!(transcriber.calls.load(Ordering::SeqCst), 1);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn corrupt_audio_returns_asset_audio_unsupported() {
    let dir = temp_dir("corrupt");
    let bad_path = dir.join("broken.mp3");
    std::fs::write(&bad_path, b"not actually an mp3 file at all 123456").unwrap();

    let err = decode_audio_file_to_16k_mono(&bad_path).unwrap_err();
    assert_eq!(err.code(), "ASSET_AUDIO_UNSUPPORTED");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn symphonia_decodes_real_bundled_mp3_and_vad_segments_monotonically() {
    let mp3_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("demo")
        .join("renting.mp3");
    if !mp3_path.is_file() {
        return;
    }

    let decoded = decode_audio_file_to_16k_mono(&mp3_path).unwrap();
    assert_eq!(decoded.sample_rate, TARGET_SAMPLE_RATE);
    assert!(decoded.duration_ms > 5_000);

    let vad = EnergyVadSegmenter::default();
    let spans = vad.segment_16k(&decoded.samples).unwrap();
    assert!(!spans.is_empty());
    for pair in spans.windows(2) {
        assert!(pair[0].start_ms < pair[0].end_ms);
        assert!(pair[0].end_ms <= pair[1].start_ms);
    }
}

#[test]
fn cancel_during_last_segment_returns_cancelled_and_never_emits_done() {
    let dir = temp_dir("cancel_last");
    let wav_path = dir.join("last.wav");
    write_synthetic_stereo_wav(&wav_path);

    let cancel = CancellationToken::new();
    let transcriber = MockTranscriber {
        calls: AtomicUsize::new(0),
        cancel_on_call: Some((1, cancel.clone())),
    };
    let vad = StaticVad(vec![VadSpan {
        start_ms: 200,
        end_ms: 900,
    }]);
    let done_events = Arc::new(AtomicUsize::new(0));
    let done_counter = Arc::clone(&done_events);

    let err = transcribe_raw_audio_to_draft(
        "task_cancel_last",
        "Cancel During Only Segment",
        &wav_path,
        &vad,
        &transcriber,
        &cancel,
        &move |progress| {
            if progress.phase == "done" {
                done_counter.fetch_add(1, Ordering::SeqCst);
            }
        },
    )
    .unwrap_err();

    assert_eq!(err.code(), "TASK_CANCELLED");
    assert_eq!(transcriber.calls.load(Ordering::SeqCst), 1);
    assert_eq!(done_events.load(Ordering::SeqCst), 0);

    let _ = std::fs::remove_dir_all(dir);
}
