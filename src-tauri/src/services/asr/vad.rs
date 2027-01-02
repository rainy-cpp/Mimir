//! Silero VAD segmenter (via `sherpa-onnx::VoiceActivityDetector`) with a
//! pure-Rust energy-VAD fallback and trait abstraction for deterministic testing
//! (Phase 3.2).

use std::path::{Path, PathBuf};

use mimir_core::audio_dsp::{energy_vad_spans, refine_vad_segments, VadSpan, TARGET_SAMPLE_RATE};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::error::{AppError, AppResult};

/// Default Silero VAD ONNX file name looked up under `<models_dir>/vad/` or `<models_dir>/`.
pub const SILERO_VAD_FILENAME: &str = "silero_vad.onnx";

/// Pluggable VAD strategy operating on mono 16 kHz `f32` PCM.
pub trait VadSegmenter: Send + Sync {
    fn segment_16k(&self, samples_16k: &[f32]) -> AppResult<Vec<VadSpan>>;
}

/// Real Silero VAD backed by `sherpa-onnx`'s `VoiceActivityDetector` (RAII Drop).
pub struct SileroVadSegmenter {
    model_path: PathBuf,
    threshold: f32,
    min_silence_sec: f32,
    min_speech_sec: f32,
    max_speech_sec: f32,
}

impl SileroVadSegmenter {
    pub fn new(model_path: PathBuf) -> Self {
        Self {
            model_path,
            threshold: 0.45,
            min_silence_sec: 0.45,
            min_speech_sec: 0.30,
            max_speech_sec: 20.0,
        }
    }

    /// Locate `silero_vad.onnx` inside `<models_dir>` or `<models_dir>/vad/`.
    pub fn discover_model(models_dir: &Path) -> Option<PathBuf> {
        let candidates = [
            models_dir.join("vad").join(SILERO_VAD_FILENAME),
            models_dir.join(SILERO_VAD_FILENAME),
        ];
        candidates.into_iter().find(|p| p.is_file())
    }
}

impl VadSegmenter for SileroVadSegmenter {
    fn segment_16k(&self, samples_16k: &[f32]) -> AppResult<Vec<VadSpan>> {
        if samples_16k.is_empty() {
            return Ok(Vec::new());
        }
        if !self.model_path.is_file() {
            return Err(AppError::asset(
                "ASSET_MODEL_MISSING",
                format!("找不到 Silero VAD 模型文件：{}", self.model_path.display()),
                "请安装 silero_vad.onnx 或使用能量切分降级模式",
            ));
        }

        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(self.model_path.to_string_lossy().into_owned()),
                threshold: self.threshold,
                min_silence_duration: self.min_silence_sec,
                min_speech_duration: self.min_speech_sec,
                window_size: 512,
                max_speech_duration: self.max_speech_sec,
            },
            sample_rate: TARGET_SAMPLE_RATE as i32,
            num_threads: 1,
            provider: Some("cpu".to_string()),
            debug: false,
            ..Default::default()
        };

        let detector = VoiceActivityDetector::create(&config, 60.0).ok_or_else(|| {
            AppError::asset(
                "ASSET_MODEL_MISSING",
                "无法初始化 Silero VAD 检测器，模型文件可能已损坏",
                "请重新下载 silero_vad.onnx 模型",
            )
        })?;

        let window = 512usize;
        for chunk in samples_16k.chunks(window) {
            detector.accept_waveform(chunk);
        }
        detector.flush();

        let mut raw_spans = Vec::new();
        while let Some(seg) = detector.front() {
            let start_ms = (seg.start() * 1000) / i64::from(TARGET_SAMPLE_RATE);
            let len_samples = i64::from(seg.n().max(0));
            let end_ms = ((seg.start() + len_samples) * 1000) / i64::from(TARGET_SAMPLE_RATE);
            if end_ms > start_ms {
                raw_spans.push(VadSpan { start_ms, end_ms });
            }
            detector.pop();
        }

        Ok(refine_vad_segments(&raw_spans, 250, 300, 25_000))
    }
}

/// Deterministic pure-Rust energy-based VAD fallback when `silero_vad.onnx` is absent.
#[derive(Debug, Clone, Copy)]
pub struct EnergyVadSegmenter {
    pub frame_ms: u32,
    pub rms_threshold: f32,
    pub min_silence_ms: i64,
    pub min_speech_ms: i64,
}

impl Default for EnergyVadSegmenter {
    fn default() -> Self {
        Self {
            frame_ms: 20,
            rms_threshold: 0.015,
            min_silence_ms: 450,
            min_speech_ms: 300,
        }
    }
}

impl VadSegmenter for EnergyVadSegmenter {
    fn segment_16k(&self, samples_16k: &[f32]) -> AppResult<Vec<VadSpan>> {
        Ok(energy_vad_spans(
            samples_16k,
            self.frame_ms,
            self.rms_threshold,
            self.min_silence_ms,
            self.min_speech_ms,
        ))
    }
}

/// Select Silero VAD when `silero_vad.onnx` exists in `models_dir`, otherwise
/// cleanly fall back to [`EnergyVadSegmenter`].
pub fn build_default_vad(models_dir: &Path) -> Box<dyn VadSegmenter> {
    if let Some(model_path) = SileroVadSegmenter::discover_model(models_dir) {
        Box::new(SileroVadSegmenter::new(model_path))
    } else {
        Box::new(EnergyVadSegmenter::default())
    }
}
