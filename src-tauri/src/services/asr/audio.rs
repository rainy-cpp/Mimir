//! WAV 解码工具：把任意常见 PCM / 浮点 WAV 转成 16 kHz 单声道 `f32`。
//!
//! 仅用于离线语音识别与发音评估的输入预处理：
//! - 支持 8/16/24/32 位整数 PCM 与 32 位浮点 WAV；
//! - 多声道按帧取平均混为单声道；
//! - 非 16 kHz 采样率使用线性插值重采样到 16 kHz；
//! - 录音时长超过 [`MAX_AUDIO_SECONDS`] 秒直接返回 `VALIDATION_ERROR`；
//! - 任何格式错误都转换为中文 `VALIDATION_ERROR: 录音 WAV 无法解析…`，绝不 panic。
//!
//! 该模块不依赖 sherpa-onnx，可被 `pron_service` 单独复用（用于音高曲线提取）。

use std::io::Cursor;

use hound::{SampleFormat, WavReader};

use crate::error::{AppError, AppResult};

/// ASR / 音高分析统一使用的采样率。
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// 单次录音允许的最大时长（秒）。超过后返回 `VALIDATION_ERROR`。
pub const MAX_AUDIO_SECONDS: u32 = 120;

/// 把 WAV 字节解码为 16 kHz 单声道 `f32` 样本（范围约 `-1.0..=1.0`）。
///
/// 空 WAV（0 样本）返回空 `Vec`；格式错误、位深不支持、时长超过 120 秒返回
/// `VALIDATION_ERROR`。
pub fn decode_wav_mono_16k(bytes: &[u8]) -> AppResult<Vec<f32>> {
    let mut reader = WavReader::new(Cursor::new(bytes)).map_err(|err| {
        wav_error(format!(
            "无法读取 WAV 头或音频数据（{err}）；请确认录音文件完整且为有效的 WAV"
        ))
    })?;

    let spec = reader.spec();
    if spec.channels == 0 {
        return Err(wav_error("声道数为 0，无法解析音频"));
    }
    if spec.sample_rate == 0 {
        return Err(wav_error("采样率为 0，无法解析音频"));
    }

    let channels = spec.channels as usize;
    let sample_rate = spec.sample_rate;
    // `len()` 是交错后的样本总数（包含所有声道）。
    let total_interleaved = reader.len() as u64;
    let frames = total_interleaved / channels as u64;

    // 先按头部信息检查时长，避免为超长录音分配大块内存。
    let duration_sec = frames as f64 / sample_rate as f64;
    if duration_sec > MAX_AUDIO_SECONDS as f64 {
        return Err(wav_error(format!(
            "录音时长约 {:.1} 秒，超过 {} 秒上限，请缩短录音后重试",
            duration_sec, MAX_AUDIO_SECONDS
        )));
    }

    let mut interleaved: Vec<f32> =
        Vec::with_capacity(total_interleaved.min(usize::MAX as u64) as usize);
    match spec.sample_format {
        SampleFormat::Int => {
            let bits = spec.bits_per_sample;
            // hound 支持把 8/16/24/32 位整数样本统一读入 i32（符号扩展）。
            if !matches!(bits, 8 | 16 | 24 | 32) {
                return Err(wav_error(format!(
                    "不支持的整数 PCM 位深（{bits} 位）；仅支持 8/16/24/32 位整数或 32 位浮点 WAV"
                )));
            }
            let scale = (1u32 << (bits - 1)) as f32;
            for sample in reader.samples::<i32>() {
                let value =
                    sample.map_err(|err| wav_error(format!("读取 PCM 样本失败（{err}）")))?;
                // 整数 PCM 是满量程对称的：-2^(bits-1) ..= 2^(bits-1)-1。
                interleaved.push((value as f32 / scale).clamp(-1.0, 1.0));
            }
        }
        SampleFormat::Float => {
            if spec.bits_per_sample != 32 {
                return Err(wav_error(format!(
                    "不支持的浮点位深（{} 位）；仅支持 32 位浮点 WAV",
                    spec.bits_per_sample
                )));
            }
            for sample in reader.samples::<f32>() {
                let value =
                    sample.map_err(|err| wav_error(format!("读取浮点样本失败（{err}）")))?;
                // 非有限值按静音处理，避免 NaN 污染下游 ASR / YIN。
                let value = if value.is_finite() { value } else { 0.0 };
                interleaved.push(value.clamp(-1.0, 1.0));
            }
        }
    }

    let mono = mix_down_to_mono(&interleaved, channels);
    let resampled = resample_linear(&mono, sample_rate, TARGET_SAMPLE_RATE);

    // 重采样后再次检查（防止取整导致略微超出）。
    let out_duration = resampled.len() as f64 / TARGET_SAMPLE_RATE as f64;
    if out_duration > MAX_AUDIO_SECONDS as f64 + 0.001 {
        return Err(wav_error(format!(
            "录音时长约 {:.1} 秒，超过 {} 秒上限，请缩短录音后重试",
            out_duration, MAX_AUDIO_SECONDS
        )));
    }

    Ok(resampled)
}

fn wav_error(reason: impl AsRef<str>) -> AppError {
    AppError::coded(
        "VALIDATION_ERROR",
        format!(
            "录音 WAV 无法解析，请重新录制后再试；原因：{}",
            reason.as_ref()
        ),
    )
}

/// 多声道按帧取平均混为单声道；单声道原样返回。
fn mix_down_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    debug_assert!(channels >= 1);
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let mut mono = Vec::with_capacity(interleaved.len() / channels + 1);
    for frame in interleaved.chunks(channels) {
        if frame.len() == channels {
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum / channels as f32);
        } else {
            // 末尾不完整帧（极少数截断文件）：按已有声道平均，不 panic。
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum / frame.len() as f32);
        }
    }
    mono
}

/// 线性插值重采样。`from_rate == to_rate` 时直接克隆。
fn resample_linear(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if from_rate == to_rate || input.is_empty() {
        return input.to_vec();
    }
    if from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_len = ((input.len() as f64) * to_rate as f64 / from_rate as f64).round() as usize;
    if out_len == 0 {
        return Vec::new();
    }
    let last_sample = input.last().copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(out_len);
    for index in 0..out_len {
        let position = index as f64 * ratio;
        let left_index = position.floor() as usize;
        let frac = (position - left_index as f64) as f32;
        let left = input.get(left_index).copied().unwrap_or(last_sample);
        let right = input.get(left_index + 1).copied().unwrap_or(left);
        out.push(left + (right - left) * frac);
    }
    out
}
