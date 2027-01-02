//! 离线语音识别（ASR）、纯 Rust `symphonia` 解码与 Silero VAD 子系统。

pub mod audio;
pub mod decoder;
pub mod provider_sherpa;
pub mod vad;

pub use audio::{decode_wav_mono_16k, MAX_AUDIO_SECONDS, TARGET_SAMPLE_RATE};
pub use decoder::{decode_audio_bytes_to_16k_mono, decode_audio_file_to_16k_mono, DecodedPcm16k};
pub use provider_sherpa::{
    find_whisper_files, missing_whisper_files, AsrEngine, REQUIRED_MODEL_FILES,
};
pub use vad::{
    build_default_vad, EnergyVadSegmenter, SileroVadSegmenter, VadSegmenter, SILERO_VAD_FILENAME,
};
