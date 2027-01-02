//! Pure-Rust streaming audio decoder (`symphonia`) with zero FFmpeg dependency
//! (Phase 3.2).
//!
//! Decodes `.mp3`, `.wav`, `.m4a` / `.aac` files into mono 16 kHz `f32` PCM
//! samples via [`mimir_core::audio_dsp`]. Corrupt or unsupported audio returns
//! `ASSET_AUDIO_UNSUPPORTED`.

use std::fs::File;
use std::path::Path;

use mimir_core::audio_dsp::{mix_to_mono, resample_to_16k, TARGET_SAMPLE_RATE};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::error::{AppError, AppResult};

/// Maximum duration supported for raw long-form listening audio (3 hours).
pub const MAX_RAW_AUDIO_SECS: u64 = 3 * 3600;

/// Decoded mono 16 kHz PCM audio ready for VAD and Whisper ASR.
#[derive(Debug, Clone)]
pub struct DecodedPcm16k {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub duration_ms: i64,
}

fn unsupported(detail: impl AsRef<str>) -> AppError {
    AppError::asset(
        "ASSET_AUDIO_UNSUPPORTED",
        format!("音频文件不受支持或已损坏：{}", detail.as_ref()),
        "请提供有效的 MP3 / WAV / M4A / AAC 音频文件",
    )
}

/// Stream-decode an audio file from disk into mono 16 kHz `f32` PCM.
pub fn decode_audio_file_to_16k_mono(path: &Path) -> AppResult<DecodedPcm16k> {
    if !path.is_file() {
        return Err(AppError::asset(
            "ASSET_AUDIO_UNSUPPORTED",
            format!("找不到音频文件：{}", path.display()),
            "请确认音频文件路径存在且可读",
        ));
    }
    let file = File::open(path).map_err(|err| unsupported(format!("无法打开音频文件：{err}")))?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    decode_media_stream(mss, hint)
}

/// Decode in-memory audio bytes (with optional format extension hint like `"wav"`
/// or `"mp3"`) into mono 16 kHz `f32` PCM.
pub fn decode_audio_bytes_to_16k_mono(
    bytes: Vec<u8>,
    ext_hint: Option<&str>,
) -> AppResult<DecodedPcm16k> {
    if bytes.is_empty() {
        return Err(unsupported("音频内容为空"));
    }
    let mut hint = Hint::new();
    if let Some(ext) = ext_hint.filter(|e| !e.trim().is_empty()) {
        hint.with_extension(ext.trim());
    }
    let cursor = std::io::Cursor::new(bytes);
    let mss = MediaSourceStream::new(Box::new(cursor), Default::default());
    decode_media_stream(mss, hint)
}

fn decode_media_stream(mss: MediaSourceStream, hint: Hint) -> AppResult<DecodedPcm16k> {
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|err| unsupported(format!("无法识别音频容器格式（{err}）")))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| unsupported("未在文件中找到有效的音频轨道"))?;

    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|err| unsupported(format!("不支持的音频编码格式（{err}）")))?;

    let mut pcm_16k: Vec<f32> = Vec::new();
    let max_samples = (MAX_RAW_AUDIO_SECS * u64::from(TARGET_SAMPLE_RATE)) as usize;

    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                return Err(unsupported(format!("读取音频数据包失败（{err}）")));
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(_)) => {
                // Skip isolated corrupt frames rather than aborting whole MP3s.
                continue;
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(err) => {
                return Err(unsupported(format!("解码音频帧失败（{err}）")));
            }
        };

        let spec = *decoded.spec();
        let channels = spec.channels.count();
        let src_rate = spec.rate;
        if channels == 0 || src_rate == 0 {
            continue;
        }

        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }
        let mut sample_buf = SampleBuffer::<f32>::new(frames as u64, spec);
        sample_buf.copy_interleaved_ref(decoded);
        let mono = mix_to_mono(sample_buf.samples(), channels);
        let resampled = resample_to_16k(&mono, src_rate);
        pcm_16k.extend_from_slice(&resampled);

        if pcm_16k.len() > max_samples {
            return Err(unsupported("音频时长超过 3 小时上限，请分段导入"));
        }
    }

    if pcm_16k.is_empty() {
        return Err(unsupported("未能解码出任何有效音频采样"));
    }

    let duration_ms = ((pcm_16k.len() as i64) * 1000) / i64::from(TARGET_SAMPLE_RATE);
    Ok(DecodedPcm16k {
        samples: pcm_16k,
        sample_rate: TARGET_SAMPLE_RATE,
        duration_ms,
    })
}
