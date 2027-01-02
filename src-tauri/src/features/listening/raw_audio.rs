//! Raw audio import pipeline: pure-Rust `symphonia` decode -> Silero/Energy VAD
//! -> segment-wise Whisper offline transcription with `CancellationToken` ->
//! editable [`RawAudioDraft`] -> single-transaction DB commit (Phase 3.2).

use std::fs;
use std::path::Path;
use std::sync::Arc;

use mimir_core::audio_dsp::TARGET_SAMPLE_RATE;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::db::repo_materials::sentence_id;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::infra::combinators::stream_copy_and_hash;
use crate::services::asr::{decode_audio_file_to_16k_mono, AsrEngine, VadSegmenter};

/// One candidate transcribed sentence returned for preview & manual tweaking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawAudioDraftSegment {
    pub seq_index: usize,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// Editable draft returned to the frontend before committing to SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawAudioDraft {
    pub draft_id: String,
    pub title: String,
    pub source_audio_path: String,
    pub duration_ms: i64,
    pub segments: Vec<RawAudioDraftSegment>,
}

/// Incremental progress payload emitted during background VAD + Whisper runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawAudioProgress {
    pub task_id: String,
    pub current_segment: usize,
    pub total_segments: usize,
    pub phase: String,
    pub message: String,
}

/// Trait over offline 16 kHz PCM segment transcription so tests can inject a
/// deterministic mock Whisper engine without loading 100 MB ONNX files.
pub trait SegmentTranscriber: Send + Sync {
    fn transcribe_pcm_16k(&self, samples_16k: &[f32]) -> AppResult<String>;
}

impl SegmentTranscriber for AsrEngine {
    fn transcribe_pcm_16k(&self, samples_16k: &[f32]) -> AppResult<String> {
        Ok(AsrEngine::transcribe_pcm_16k(self, samples_16k))
    }
}

impl<T: SegmentTranscriber> SegmentTranscriber for Arc<T> {
    fn transcribe_pcm_16k(&self, samples_16k: &[f32]) -> AppResult<String> {
        (**self).transcribe_pcm_16k(samples_16k)
    }
}

/// Execute the full pure-Rust decode -> VAD -> segment ASR pipeline inside a
/// blocking context, honoring `cancel` before every segment so cancellation
/// stops immediately with zero database writes.
pub fn transcribe_raw_audio_to_draft(
    task_id: &str,
    title: &str,
    audio_path: &Path,
    vad: &dyn VadSegmenter,
    transcriber: &dyn SegmentTranscriber,
    cancel: &CancellationToken,
    on_progress: &(dyn Fn(RawAudioProgress) + Send + Sync),
) -> AppResult<RawAudioDraft> {
    let cleaned_title = title.trim();
    if cleaned_title.is_empty() {
        return Err(AppError::validation("听力材料标题不能为空"));
    }
    if cancel.is_cancelled() {
        return Err(AppError::coded("TASK_CANCELLED", "裸音频导入任务已取消"));
    }

    on_progress(RawAudioProgress {
        task_id: task_id.to_string(),
        current_segment: 0,
        total_segments: 0,
        phase: "decoding".to_string(),
        message: "正在纯 Rust 解码并重采样音频至 16kHz…".to_string(),
    });

    let decoded = decode_audio_file_to_16k_mono(audio_path)?;
    if cancel.is_cancelled() {
        return Err(AppError::coded("TASK_CANCELLED", "裸音频导入任务已取消"));
    }

    on_progress(RawAudioProgress {
        task_id: task_id.to_string(),
        current_segment: 0,
        total_segments: 0,
        phase: "vad".to_string(),
        message: "正在通过 VAD 切分自然句段…".to_string(),
    });

    let spans = vad.segment_16k(&decoded.samples)?;
    if spans.is_empty() {
        return Err(AppError::asset(
            "ASSET_AUDIO_UNSUPPORTED",
            "未在音频中检测到有效人声片段，请检查音频内容",
            "请确认音频包含清晰英文语音而非纯静音",
        ));
    }

    let total = spans.len();
    let mut segments: Vec<RawAudioDraftSegment> = Vec::with_capacity(total);

    for (idx, span) in spans.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(AppError::coded("TASK_CANCELLED", "裸音频转写已被用户取消"));
        }
        let start_sample =
            ((span.start_ms.max(0) as u64 * u64::from(TARGET_SAMPLE_RATE)) / 1000) as usize;
        let end_sample = (((span.end_ms.max(span.start_ms) as u64 * u64::from(TARGET_SAMPLE_RATE))
            / 1000) as usize)
            .min(decoded.samples.len());
        let slice = decoded.samples.get(start_sample..end_sample).unwrap_or(&[]);

        let text = transcriber.transcribe_pcm_16k(slice)?;
        // Cancellation can arrive while the (blocking) Whisper inference is
        // running. Check immediately after it returns so the final segment can
        // never leak a partial draft and the task ends as CANCELLED.
        if cancel.is_cancelled() {
            return Err(AppError::coded("TASK_CANCELLED", "裸音频转写已被用户取消"));
        }
        let cleaned_text = text.trim().to_string();
        segments.push(RawAudioDraftSegment {
            seq_index: idx,
            start_ms: span.start_ms,
            end_ms: span.end_ms,
            text: cleaned_text,
        });

        on_progress(RawAudioProgress {
            task_id: task_id.to_string(),
            current_segment: idx + 1,
            total_segments: total,
            phase: "transcribing".to_string(),
            message: format!("已完成第 {}/{total} 句离线转写", idx + 1),
        });
    }

    if cancel.is_cancelled() {
        return Err(AppError::coded("TASK_CANCELLED", "裸音频转写已被用户取消"));
    }

    on_progress(RawAudioProgress {
        task_id: task_id.to_string(),
        current_segment: total,
        total_segments: total,
        phase: "done".to_string(),
        message: format!("自动切句与转写完成，共 {total} 句，请预览微调后确认导入"),
    });

    Ok(RawAudioDraft {
        draft_id: format!("draft_{}", Uuid::new_v4().simple()),
        title: cleaned_title.to_string(),
        source_audio_path: audio_path.to_string_lossy().into_owned(),
        duration_ms: decoded.duration_ms,
        segments,
    })
}

/// Commit a user-reviewed [`RawAudioDraft`] into `materials` + `sentences`
/// inside a single atomic SQLite transaction (streaming the audio into
/// `materials_root`).
pub fn confirm_raw_audio_draft(
    db: &Database,
    materials_root: &Path,
    draft: &RawAudioDraft,
    book_id: Option<&str>,
    unit_label: Option<&str>,
    now_ms: i64,
) -> AppResult<String> {
    let title = draft.title.trim();
    if title.is_empty() {
        return Err(AppError::validation("材料标题不能为空"));
    }
    let valid_segments: Vec<&RawAudioDraftSegment> = draft
        .segments
        .iter()
        .filter(|seg| !seg.text.trim().is_empty() && seg.end_ms > seg.start_ms)
        .collect();
    if valid_segments.is_empty() {
        return Err(AppError::validation(
            "没有可导入的有效句子，请至少保留一句非空文本",
        ));
    }
    let src_audio = Path::new(&draft.source_audio_path);
    if !src_audio.is_file() {
        return Err(AppError::asset(
            "ASSET_AUDIO_UNSUPPORTED",
            format!("源音频文件已不存在：{}", src_audio.display()),
            "请重新选择音频文件进行导入",
        ));
    }

    let ext = src_audio
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| "mp3".to_string());

    let mut id_hasher = Sha256::new();
    id_hasher.update(b"raw_audio|");
    id_hasher.update(title.as_bytes());
    id_hasher.update(b"|");
    id_hasher.update(draft.draft_id.as_bytes());
    let mat_id = format!("mat_{}", &hex::encode(id_hasher.finalize())[..24]);

    let mat_dir = materials_root.join(&mat_id);
    fs::create_dir_all(&mat_dir)?;
    let dst_audio = mat_dir.join(format!("audio.{ext}"));
    if let Err(err) = stream_copy_and_hash(src_audio, &dst_audio) {
        let _ = fs::remove_dir_all(&mat_dir);
        return Err(err);
    }

    let stored_audio_str = dst_audio.to_string_lossy().into_owned();
    let tx_res = db.transaction(|tx| {
        tx.execute(
            "INSERT INTO materials
                (id, module_type, title, audio_path, total_sentences, created_at,
                 book_id, unit_label, audio_source)
             VALUES (?1, 'listening', ?2, ?3, ?4, ?5, ?6, ?7, 'raw_audio_auto_asr')",
            params![
                mat_id,
                title,
                stored_audio_str,
                valid_segments.len() as i64,
                now_ms,
                book_id.map(str::trim).filter(|s| !s.is_empty()),
                unit_label.map(str::trim).filter(|s| !s.is_empty()),
            ],
        )?;
        let mut stmt = tx.prepare_cached(
            "INSERT INTO sentences (id, material_id, seq_index, start_ms, end_ms, content)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (seq, seg) in valid_segments.iter().enumerate() {
            stmt.execute(params![
                sentence_id(&mat_id, seq),
                mat_id,
                seq as i64,
                seg.start_ms,
                seg.end_ms,
                seg.text.trim()
            ])?;
        }
        Ok(())
    });

    if let Err(err) = tx_res {
        let _ = fs::remove_dir_all(&mat_dir);
        return Err(err);
    }

    Ok(mat_id)
}
