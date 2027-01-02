//! 离线 Whisper 语音识别引擎（sherpa-onnx）。
//!
//! - [`AsrEngine::from_model_dir`]：在模型目录中定位 `*encoder*.onnx`、`*decoder*.onnx`
//!   （均优先 `.int8.onnx`）与 `*tokens*.txt`，用 sherpa-onnx 的 `OfflineRecognizer`
//!   构建 Whisper 英文听写引擎；
//! - [`AsrEngine::transcribe`]：把 WAV 字节解码为 16 kHz 单声道 `f32`（见
//!   [`super::audio`]），送入识别器，返回去掉首尾空白的转写文本与
//!   [`SpeechMetrics`] 语音指标；
//! - 推理全程同步阻塞，调用方（Tauri command / `speaking_service`）应把它放进
//!   `tokio::task::spawn_blocking`，不要阻塞异步运行时；
//! - 所有失败均转换为带错误码的中文 `AppError`，不会 panic。空转写（静音/纯噪声）
//!   是合法结果，返回 `transcript = ""`。
//!
//! 模型文件完全外置：本模块只读取模型目录中的文件，不打包、不复制任何模型到仓库。

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineWhisperModelConfig};

use crate::core::speech_metrics;
use crate::error::{AppError, AppResult};
use crate::models::{AsrResult, SpeechMetrics};
use crate::services::asr::audio::{decode_wav_mono_16k, TARGET_SAMPLE_RATE};
use crate::services::model_manager::WHISPER_MODEL_ID;

/// 模型目录缺失文件时展示给用户的“标准文件名”（以官方 Whisper tiny.en 压缩包为准）。
///
/// 导入/加载并不要求文件名必须与这三项完全一致（只要是 `*encoder*.onnx`、
/// `*decoder*.onnx` 与 `*tokens*.txt` 即可），这里用于错误提示与 `missingFiles`。
pub const REQUIRED_MODEL_FILES: [&str; 3] = [
    "tiny.en-encoder.int8.onnx",
    "tiny.en-decoder.int8.onnx",
    "tiny.en-tokens.txt",
];

// 加载前的轻量完整性校验阈值（保守下限，避免把明显损坏/伪造的文件交给
// sherpa-onnx C++ 层；官方 tiny.en int8 实际约为 encoder 12.9 MB、decoder 89.9 MB、
// tokens 0.84 MB / 50256 行，fp32 更大，因此这些下限对真实模型有充足余量）。
const MIN_ENCODER_BYTES: u64 = 4 * 1024 * 1024;
const MIN_DECODER_BYTES: u64 = 16 * 1024 * 1024;
const MIN_TOKENS_BYTES: u64 = 8 * 1024;
const MIN_TOKENS_LINES: u64 = 1_000;

/// 一个 Whisper 模型目录中实际选中的三个必需文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhisperModelFiles {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub tokens: PathBuf,
}

impl WhisperModelFiles {
    /// 按 `[encoder, decoder, tokens]` 顺序返回引用，便于遍历 / 计算摘要。
    pub fn as_vec(&self) -> [&Path; 3] {
        [&self.encoder, &self.decoder, &self.tokens]
    }

    pub fn all_paths(&self) -> Vec<PathBuf> {
        vec![
            self.encoder.clone(),
            self.decoder.clone(),
            self.tokens.clone(),
        ]
    }
}

fn is_int8(name_lower: &str) -> bool {
    name_lower.contains(".int8.") || name_lower.ends_with(".int8.onnx")
}

/// 在 `dir`（不递归）中定位 Whisper 必需文件。
///
/// - encoder：文件名包含 `encoder` 且以 `.onnx` 结尾，`int8` 版本优先；
/// - decoder：文件名包含 `decoder` 且以 `.onnx` 结尾，`int8` 版本优先；
/// - tokens：文件名包含 `tokens` 且以 `.txt` 结尾。
///
/// 同类多个候选时按小写文件名字典序取第一个（确定性）。缺失时返回缺失项对应的
/// [`REQUIRED_MODEL_FILES`] 标准文件名列表（按 encoder、decoder、tokens 顺序）。
pub fn find_whisper_files(dir: &Path) -> Result<WhisperModelFiles, Vec<String>> {
    let mut encoders: Vec<(u8, String, PathBuf)> = Vec::new();
    let mut decoders: Vec<(u8, String, PathBuf)> = Vec::new();
    let mut tokens: Vec<(String, PathBuf)> = Vec::new();

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".onnx") {
                // 优先 int8：0 表示 int8，1 表示其他精度。
                let rank = if is_int8(&lower) { 0u8 } else { 1u8 };
                if lower.contains("encoder") {
                    encoders.push((rank, lower, path));
                } else if lower.contains("decoder") {
                    decoders.push((rank, lower, path));
                }
            } else if lower.ends_with(".txt") && lower.contains("tokens") {
                tokens.push((lower, path));
            }
        }
    }

    encoders.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    decoders.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    tokens.sort_by(|a, b| a.0.cmp(&b.0));

    let mut missing = Vec::new();
    if encoders.is_empty() {
        missing.push(REQUIRED_MODEL_FILES[0].to_string());
    }
    if decoders.is_empty() {
        missing.push(REQUIRED_MODEL_FILES[1].to_string());
    }
    if tokens.is_empty() {
        missing.push(REQUIRED_MODEL_FILES[2].to_string());
    }
    if !missing.is_empty() {
        return Err(missing);
    }

    Ok(WhisperModelFiles {
        encoder: encoders.remove(0).2,
        decoder: decoders.remove(0).2,
        tokens: tokens.remove(0).1,
    })
}

/// 返回模型目录中缺失的必需文件（标准文件名）；目录完整时返回空列表。
pub fn missing_whisper_files(dir: &Path) -> Vec<String> {
    match find_whisper_files(dir) {
        Ok(_) => Vec::new(),
        Err(missing) => missing,
    }
}

/// 在调用 sherpa-onnx 之前做一次保守的负载校验，把明显不是 Whisper tiny.en 的
/// 文件（例如空文件、随机文本、被截断的下载）拦在 C++ 层之外。
///
/// 说明：sherpa-onnx 2.0.4 在 tokens 文件格式非法时会在 C++ 层直接终止进程
/// （而不是返回 `None`），所以 tokens 的逐行格式检查必须在 `OfflineRecognizer::create`
/// 之前完成；ONNX 文件则用保守的体积下限拦截明显的损坏/占位文件。
fn validate_whisper_payload(files: &WhisperModelFiles) -> Result<(), String> {
    let encoder_len = fs::metadata(&files.encoder)
        .map(|meta| meta.len())
        .unwrap_or(0);
    if encoder_len < MIN_ENCODER_BYTES {
        return Err(format!(
            "encoder 文件过小（{:.1} MB，至少应约 12 MB 以上），可能不是完整的 Whisper tiny.en 模型",
            encoder_len as f64 / 1_000_000.0
        ));
    }
    let decoder_len = fs::metadata(&files.decoder)
        .map(|meta| meta.len())
        .unwrap_or(0);
    if decoder_len < MIN_DECODER_BYTES {
        return Err(format!(
            "decoder 文件过小（{:.1} MB，至少应约 89 MB 以上），可能不是完整的 Whisper tiny.en 模型",
            decoder_len as f64 / 1_000_000.0
        ));
    }
    let tokens_len = fs::metadata(&files.tokens)
        .map(|meta| meta.len())
        .unwrap_or(0);
    if tokens_len < MIN_TOKENS_BYTES {
        return Err(format!(
            "tokens 文件过小（{tokens_len} 字节），可能不是 Whisper 词表"
        ));
    }

    let file = File::open(&files.tokens).map_err(|err| format!("无法读取 tokens 文件（{err}）"))?;
    let reader = BufReader::new(file);
    let mut count: u64 = 0;
    for (index, line) in reader.lines().enumerate() {
        let line = line.map_err(|err| format!("读取 tokens 文件失败（{err}）"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((token, id)) = trimmed.rsplit_once(char::is_whitespace) else {
            return Err(format!(
                "tokens 文件第 {} 行格式异常（应为“token id”），可能不是 Whisper 词表",
                index + 1
            ));
        };
        if token.trim().is_empty() || id.trim().parse::<u32>().is_err() {
            return Err(format!(
                "tokens 文件第 {} 行格式异常（应为“token id”），可能不是 Whisper 词表",
                index + 1
            ));
        }
        count += 1;
    }
    if count < MIN_TOKENS_LINES {
        return Err(format!(
            "tokens 文件仅有 {count} 个词条，不足以构成 Whisper 词表（至少应有约 5 万个）"
        ));
    }
    Ok(())
}

/// 已加载的离线 Whisper 识别引擎。
///
/// `OfflineRecognizer` 内部由 sherpa-onnx 保证可跨线程使用，因此 `AsrEngine` 满足
/// `Send + Sync`，可放进 `Arc` 在多个 command / 服务之间共享。推理是阻塞调用，
/// 需要由调用方切换到阻塞线程池（`spawn_blocking`）。
pub struct AsrEngine {
    recognizer: OfflineRecognizer,
    model_id: String,
}

impl std::fmt::Debug for AsrEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsrEngine")
            .field("model_id", &self.model_id)
            .finish_non_exhaustive()
    }
}

fn load_failed(message: impl AsRef<str>) -> AppError {
    AppError::coded("MODEL_LOAD_FAILED", message.as_ref())
}

impl AsrEngine {
    /// 从模型目录加载 Whisper tiny.en 识别器（阻塞，可能耗时数百毫秒到数秒）。
    ///
    /// 目录不存在、缺少 encoder / decoder / tokens 或 sherpa-onnx 创建识别器失败时，
    /// 返回 `MODEL_LOAD_FAILED: <中文说明>`。
    pub fn from_model_dir(dir: &Path) -> AppResult<Self> {
        if !dir.is_dir() {
            return Err(load_failed(format!(
                "离线语音模型目录不存在（{}）。请到「口语 → 模型管理」下载或导入 Whisper tiny.en",
                dir.display()
            )));
        }

        let files = find_whisper_files(dir).map_err(|missing| {
            load_failed(format!(
                "离线语音模型文件不完整（缺少：{}）。请到「口语 → 模型管理」重新下载或导入 Whisper tiny.en",
                missing.join("、")
            ))
        })?;

        // 保守的负载校验：必须发生在 OfflineRecognizer::create 之前，否则损坏的
        // tokens / ONNX 可能让 sherpa-onnx C++ 层直接终止进程（而不是返回错误）。
        validate_whisper_payload(&files).map_err(|reason| {
            load_failed(format!(
                "离线语音模型文件校验失败（{reason}）；模型文件可能已损坏或不是 Whisper tiny.en，请到「口语 → 模型管理」重新下载或导入"
            ))
        })?;

        let encoder = files.encoder.to_string_lossy().into_owned();
        let decoder = files.decoder.to_string_lossy().into_owned();
        let tokens = files.tokens.to_string_lossy().into_owned();

        let mut config = OfflineRecognizerConfig::default();
        config.model_config.whisper = OfflineWhisperModelConfig {
            encoder: Some(encoder),
            decoder: Some(decoder),
            language: Some("en".to_string()),
            task: Some("transcribe".to_string()),
            ..Default::default()
        };
        config.model_config.tokens = Some(tokens);
        config.model_config.num_threads = 2;
        config.decoding_method = Some("greedy_search".to_string());

        let recognizer = OfflineRecognizer::create(&config).ok_or_else(|| {
            load_failed(
                "离线语音识别模型加载失败，请确认 Whisper tiny.en 模型文件完整（encoder / decoder / tokens 未被损坏或替换），或到「口语 → 模型管理」重新下载 / 导入",
            )
        })?;

        Ok(Self {
            recognizer,
            model_id: WHISPER_MODEL_ID.to_string(),
        })
    }

    /// 把 WAV 字节转写为英文文本，并附带基于采样点与转写文本计算的语音指标。
    ///
    /// - WAV 支持 8/16/24/32 位整数 PCM 与 32 位浮点，任意声道数（混为单声道）、
    ///   任意采样率（线性重采样到 16 kHz）；
    /// - 时长超过 120 秒、文件损坏或不是 WAV → `VALIDATION_ERROR: 录音 WAV 无法解析…`；
    /// - 空 WAV / 静音 / 纯噪声允许返回空转写（`transcript = ""`）；
    /// - 该方法是同步阻塞调用，请在 `spawn_blocking` 中执行。
    pub fn transcribe(&self, wav_bytes: &[u8]) -> AppResult<AsrResult> {
        let samples = decode_wav_mono_16k(wav_bytes)?;
        let transcript = self.transcribe_samples(&samples);
        let metrics: SpeechMetrics =
            speech_metrics::analyze_speech(&samples, TARGET_SAMPLE_RATE, &transcript);
        Ok(AsrResult {
            transcript,
            metrics,
        })
    }

    /// 对已解码好的 16 kHz 单声道样本执行识别（供裸音频 VAD 分段转写与内部复用）。
    pub fn transcribe_pcm_16k(&self, samples: &[f32]) -> String {
        self.transcribe_samples(samples)
    }

    /// 对已解码好的 16 kHz 单声道样本执行识别（内部使用；`transcribe` 的公共入口
    /// 负责 WAV 解码与指标计算）。
    fn transcribe_samples(&self, samples: &[f32]) -> String {
        if samples.is_empty() {
            return String::new();
        }
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(TARGET_SAMPLE_RATE as i32, samples);
        self.recognizer.decode(&stream);
        stream
            .get_result()
            .map(|result| result.text.trim().to_string())
            .unwrap_or_default()
    }

    /// 模型目录对应的目录模型 ID（当前固定为 `asr-whisper-tiny-en`）。
    pub fn model_id(&self) -> &str {
        &self.model_id
    }
}
