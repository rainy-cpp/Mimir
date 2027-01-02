//! Unified translation vertical feature slice:
//! - Real local OPUS-MT INT8 ONNX engine (`ort` dynamic-loaded via existing `onnxruntime.dll`)
//! - Copilot LLM API fallback (`temperature: 0.1`, isolated single-turn)
//! - Permanent SQLite `translation_cache`
//! - User-configurable mode: `auto` | `local` | `ai`

pub mod commands;
pub mod opus_engine;
pub mod repo;
pub mod service;
pub mod tokenizer;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use opus_engine::{OpusTranslatorManager, OPUS_IDLE_TTL};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranslationDirection {
    #[serde(rename = "en_to_zh")]
    EnToZh,
    #[serde(rename = "zh_to_en")]
    ZhToEn,
}

impl TranslationDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EnToZh => "en_to_zh",
            Self::ZhToEn => "zh_to_en",
        }
    }

    pub fn parse_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "zh_to_en" | "zh-en" | "zh2en" => Self::ZhToEn,
            _ => Self::EnToZh,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TranslationResult {
    pub source_text: String,
    pub translated_text: String,
    pub direction: String,
    /// `"local_opus"` | `"copilot_api"`
    pub provider: String,
    pub from_cache: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TranslationSettingsStatus {
    pub mode: String,
    pub en_zh_installed: bool,
    pub zh_en_installed: bool,
    pub ai_configured: bool,
    pub ai_profile_name: Option<String>,
    pub cache_count: i64,
}

pub fn normalize_source_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn compute_cache_key(direction: TranslationDirection, normalized: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(direction.as_str().as_bytes());
    hasher.update(b"\n");
    hasher.update(normalized.as_bytes());
    hex::encode(hasher.finalize())
}
