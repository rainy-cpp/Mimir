//! AI-guided short letter writing ("小作文引导 · 书信类", v1.4.0).
//!
//! Flow: user supplies a topic + letter type → one LLM call returns a 5–7
//! sentence Chinese outline (one sentence per user step) with **5–6 key
//! words/phrases only** as the single hint (v1.4.1: no sentence patterns or
//! full-sentence hints) and a reference English sentence shown after submit →
//! the frontend guides the user sentence by sentence. Generated tasks are kept
//! by the frontend (localStorage draft); this service performs **no DB writes**.
//!
//! The model output is untrusted text: the parser tolerates Markdown fences /
//! surrounding prose / camelCase aliases, validates every field, clamps sizes
//! and never panics on malformed JSON.

use std::collections::HashSet;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::db::repo_llm::find_default_profile;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{GuidedLetter, GuidedSentence, LlmProfile};
use crate::services::llm::{
    build_guided_letter_messages, chat_completion, clean_json_value, ChatMessage,
};
use crate::services::writing_service::{AI_NOT_CONFIGURED_CODE, AI_NOT_CONFIGURED_MESSAGE};

/// Maximum accepted topic length at the service boundary.
pub const MAX_GUIDED_TOPIC_CHARS: usize = 600;
/// Prompt asks for 5–7 sentences; the parser accepts 3–8 for model tolerance.
pub const MIN_GUIDED_SENTENCES: usize = 3;
pub const MAX_GUIDED_SENTENCES: usize = 8;
/// Default letter type when the caller omits it.
pub const DEFAULT_GUIDED_LETTER_TYPE: &str = "invitation";
/// Supported letter types for the MVP (`value`, 中文 label).
pub const GUIDED_LETTER_TYPES: [(&str, &str); 6] = [
    ("invitation", "邀请信"),
    ("thanks", "感谢信"),
    ("advice", "建议信"),
    ("application", "申请信"),
    ("apology", "道歉信"),
    ("other", "其他书信"),
];

const LLM_TEMPERATURE: f32 = 0.45;
const MAX_TITLE_CHARS: usize = 200;
const MAX_SALUTATION_CHARS: usize = 200;
const MAX_SENTENCE_PROMPT_CHARS: usize = 1_000;
const MAX_REFERENCE_SENTENCE_CHARS: usize = 2_000;
const MAX_REFERENCE_LETTER_CHARS: usize = 8_000;
/// v1.4.1: hints are keyword-only; the model must return 5–6 items and values
/// beyond six are truncated.
pub const MIN_GUIDED_KEY_VOCAB: usize = 5;
pub const MAX_GUIDED_KEY_VOCAB: usize = 6;
const MAX_KEY_VOCAB_CHARS: usize = 80;
const MAX_TIPS: usize = 5;
const MAX_TIP_CHARS: usize = 300;

fn bad_json(message: impl AsRef<str>) -> AppError {
    AppError::coded("LLM_BAD_JSON", message.as_ref())
}

fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars()
        .take(limit)
        .collect::<String>()
        .trim()
        .to_string()
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Map a supported letter-type value to its Chinese label; unknown values fall
/// back to the generic「书信」.
pub fn guided_letter_type_label(value: &str) -> &'static str {
    GUIDED_LETTER_TYPES
        .iter()
        .find(|(key, _)| *key == value)
        .map(|(_, label)| *label)
        .unwrap_or("书信")
}

/// Normalise the optional IPC `letter_type` (blank → default `invitation`).
pub fn normalize_guided_letter_type(raw: Option<&str>) -> AppResult<String> {
    let value = raw.unwrap_or("").trim().to_ascii_lowercase();
    let value = if value.is_empty() {
        DEFAULT_GUIDED_LETTER_TYPE.to_string()
    } else {
        value
    };
    if GUIDED_LETTER_TYPES.iter().any(|(key, _)| *key == value) {
        Ok(value)
    } else {
        Err(AppError::validation(format!(
            "书信类型 `{value}` 不受支持（可选：invitation / thanks / advice / application / apology / other）"
        )))
    }
}

fn string_field(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        map.get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

fn required_string(
    map: &Map<String, Value>,
    keys: &[&str],
    message: impl FnOnce() -> String,
) -> AppResult<String> {
    string_field(map, keys).ok_or_else(|| bad_json(message()))
}

/// Parse a `key_vocab` field: array of strings, or a `|` / `;` separated
/// string. Empty entries and duplicates are dropped; sizes are clamped.
fn key_vocab_field(value: Option<&Value>) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    match value {
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    raw.push(text.to_string());
                }
            }
        }
        Some(Value::String(text)) => {
            for part in text.split(['|', ';']) {
                raw.push(part.to_string());
            }
        }
        _ => {}
    }
    let mut seen = HashSet::new();
    raw.into_iter()
        .map(|word| truncate_chars(&collapse_whitespace(&word), MAX_KEY_VOCAB_CHARS))
        .filter(|word| !word.is_empty() && seen.insert(word.clone()))
        .take(MAX_GUIDED_KEY_VOCAB)
        .collect()
}

fn tips_field(map: &Map<String, Value>) -> Vec<String> {
    let mut seen = HashSet::new();
    map.get("tips")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|tip| truncate_chars(tip.trim(), MAX_TIP_CHARS))
                .filter(|tip| !tip.is_empty() && seen.insert(tip.clone()))
                .take(MAX_TIPS)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// Join salutation + reference sentences + closing + signature when the model
/// omitted `reference_letter` (or returned it blank).
fn assemble_reference_letter(
    salutation: &str,
    sentences: &[GuidedSentence],
    closing: &str,
    signature: &str,
) -> String {
    let body = sentences
        .iter()
        .map(|sentence| sentence.reference_en.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut parts = vec![salutation.trim().to_string(), String::new(), body];
    let footer = [closing.trim(), signature.trim()]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if !footer.is_empty() {
        parts.push(String::new());
        parts.push(footer);
    }
    parts.join("\n").trim().to_string()
}

/// Parse an already-decoded JSON value into a validated `GuidedLetter`.
/// `topic` and `letter_type` come from the trusted request (not the model).
pub fn parse_guided_letter_value(
    value: &Value,
    topic: &str,
    letter_type: &str,
) -> AppResult<GuidedLetter> {
    let Some(map) = value.as_object() else {
        return Err(bad_json("AI 返回的小作文内容不是 JSON 对象，请重试"));
    };
    let raw_sentences = match map.get("sentences") {
        Some(Value::Array(items)) if !items.is_empty() => items,
        _ => {
            return Err(bad_json(
                "AI 返回的小作文缺少逐句内容（sentences），请重新生成",
            ))
        }
    };
    if raw_sentences.len() < MIN_GUIDED_SENTENCES {
        return Err(bad_json(format!(
            "AI 返回的句子太少（{} 句），至少需要 {MIN_GUIDED_SENTENCES} 句，请重新生成",
            raw_sentences.len()
        )));
    }
    if raw_sentences.len() > MAX_GUIDED_SENTENCES {
        return Err(bad_json(format!(
            "AI 返回的句子过多（{} 句），最多支持 {MAX_GUIDED_SENTENCES} 句，请重新生成",
            raw_sentences.len()
        )));
    }

    let mut sentences = Vec::with_capacity(raw_sentences.len());
    for (index, item) in raw_sentences.iter().enumerate() {
        let number = index + 1;
        let Some(sentence_map) = item.as_object() else {
            return Err(bad_json(format!(
                "AI 返回的第 {number} 句不是 JSON 对象，请重新生成"
            )));
        };
        let prompt_cn =
            required_string(sentence_map, &["prompt_cn", "promptCn", "prompt"], || {
                format!("AI 返回的第 {number} 句缺少中文内容（prompt_cn），请重新生成")
            })?;
        let prompt_cn = truncate_chars(&prompt_cn, MAX_SENTENCE_PROMPT_CHARS);
        if prompt_cn.is_empty() {
            return Err(bad_json(format!(
                "AI 返回的第 {number} 句中文内容为空，请重新生成"
            )));
        }
        let key_vocab = key_vocab_field(
            sentence_map
                .get("key_vocab")
                .or_else(|| sentence_map.get("keyVocab")),
        );
        if key_vocab.len() < MIN_GUIDED_KEY_VOCAB {
            return Err(bad_json(format!(
                "AI 返回的第 {number} 句关键词不足（需 5–6 个英文关键词或短语，实际 {} 个），请重新生成",
                key_vocab.len()
            )));
        }
        let reference_en = required_string(
            sentence_map,
            &["reference_en", "referenceEn", "reference"],
            || format!("AI 返回的第 {number} 句缺少英文参考句（reference_en），请重新生成"),
        )?;
        let reference_en = truncate_chars(&reference_en, MAX_REFERENCE_SENTENCE_CHARS);
        sentences.push(GuidedSentence {
            id: format!("s{number}"),
            prompt_cn,
            key_vocab,
            reference_en,
        });
    }

    let title = string_field(map, &["title"])
        .map(|value| truncate_chars(&collapse_whitespace(&value), MAX_TITLE_CHARS))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "A Letter".to_string());
    let salutation = string_field(map, &["salutation"])
        .map(|value| truncate_chars(&collapse_whitespace(&value), MAX_SALUTATION_CHARS))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Dear friend,".to_string());
    let closing = string_field(map, &["closing"])
        .map(|value| truncate_chars(&collapse_whitespace(&value), MAX_SALUTATION_CHARS))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Best regards,".to_string());
    let signature = string_field(map, &["signature"])
        .map(|value| truncate_chars(&collapse_whitespace(&value), MAX_SALUTATION_CHARS))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Li Hua".to_string());

    let reference_letter_raw =
        string_field(map, &["reference_letter", "referenceLetter"]).unwrap_or_default();
    let reference_letter = if reference_letter_raw.trim().is_empty() {
        assemble_reference_letter(&salutation, &sentences, &closing, &signature)
    } else {
        truncate_chars(reference_letter_raw.trim(), MAX_REFERENCE_LETTER_CHARS)
    };
    let tips = tips_field(map);

    let topic = truncate_chars(topic.trim(), MAX_GUIDED_TOPIC_CHARS);
    let letter_type = letter_type.trim().to_string();
    Ok(GuidedLetter {
        id: format!("guide_{}", Uuid::new_v4().simple()),
        guide_type: "letter".to_string(),
        letter_type,
        topic,
        title,
        salutation,
        closing,
        signature,
        sentences,
        reference_letter,
        tips,
    })
}

/// Parse the raw assistant content (may include Markdown fences / prose) into
/// a validated `GuidedLetter`.
pub fn parse_guided_letter(raw: &str, topic: &str, letter_type: &str) -> AppResult<GuidedLetter> {
    let value = clean_json_value(raw)?;
    parse_guided_letter_value(&value, topic, letter_type)
}

fn require_default_profile(db: &Database) -> AppResult<LlmProfile> {
    db.with_conn(find_default_profile)?
        .ok_or_else(|| AppError::coded(AI_NOT_CONFIGURED_CODE, AI_NOT_CONFIGURED_MESSAGE))
}

/// Generate a guided short-letter task from the user's topic + letter type.
///
/// - Validates the topic (non-empty, ≤600 chars) and letter type **before**
///   touching the LLM profile, so bad input is a clear `VALIDATION_ERROR`.
/// - Requires a default LLM profile; otherwise `AI_NOT_CONFIGURED`.
/// - One `chat_completion` call; malformed/insufficient model output returns
///   `LLM_BAD_JSON` with a Chinese message (never panics, never writes DB).
/// - Logs only metadata (letter type, sentence count, topic length), never the
///   topic text or model output.
pub async fn generate_guided_letter(
    db: &Database,
    topic: &str,
    letter_type: Option<&str>,
) -> AppResult<GuidedLetter> {
    let topic = topic.trim();
    if topic.is_empty() {
        return Err(AppError::validation(
            "请先输入作文题目或写作要求，例如：给朋友写一封邀请信，邀请他参加毕业典礼",
        ));
    }
    if topic.chars().count() > MAX_GUIDED_TOPIC_CHARS {
        return Err(AppError::validation(format!(
            "作文题目过长（最多 {MAX_GUIDED_TOPIC_CHARS} 个字符），请精简后再生成"
        )));
    }
    let letter_type = normalize_guided_letter_type(letter_type)?;
    let profile = require_default_profile(db)?;
    let label = guided_letter_type_label(&letter_type);
    let messages: Vec<ChatMessage> = build_guided_letter_messages(topic, label);
    let raw = chat_completion(&profile, &messages, LLM_TEMPERATURE).await?;
    let letter = parse_guided_letter(&raw, topic, &letter_type)?;
    log::info!(
        "AI 小作文引导已生成：type={} sentences={} topic_chars={}",
        letter.letter_type,
        letter.sentences.len(),
        topic.chars().count()
    );
    Ok(letter)
}
