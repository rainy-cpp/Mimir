//! OpenAI-compatible chat-completions client plus tolerant JSON cleaning.
//!
//! Everything in this module is transport/format only: no database access and
//! no knowledge of the writing/coach workflows. API keys are never logged and
//! are redacted from every error message that can contain external text.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::infra::combinators::with_sanitized_http;
use crate::infra::http::{collapse_and_truncate, shared_client_for_endpoint};
use crate::models::{EssayAiFeedback, LlmProfile, LlmUsageStats, SentenceAiFeedback};

/// Output of a single chat-completion call including token usage metrics.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatCompletionOutput {
    pub content: String,
    pub usage: LlmUsageStats,
}

/// One chat message in the OpenAI `/chat/completions` wire format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
        }
    }
}

const REQUEST_TIMEOUT_SECS: u64 = 90;
const ERROR_BODY_LIMIT_CHARS: usize = 300;
const ERROR_TEXT_LIMIT_CHARS: usize = 240;
const RAW_SNIPPET_LIMIT_CHARS: usize = 160;

/// Build the OpenAI-compatible `/chat/completions` endpoint from a user-supplied
/// base URL. Trailing `/` is trimmed; a URL that already ends in
/// `/chat/completions` is returned unchanged; otherwise `/chat/completions` is
/// appended (supports `https://api.deepseek.com/v1`, `https://api.openai.com/v1`,
/// `http://127.0.0.1:18081/v1`, …). An empty/whitespace input yields `""`.
pub fn normalize_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

/// Redact the configured API key (and its Bearer form) from an error message.
/// We never put request headers into messages, but an upstream error body or a
/// URL with an embedded key must not leak either.
fn sanitize_secret(message: &str, api_key: &str) -> String {
    let key = api_key.trim();
    if key.is_empty() || !message.contains(key) {
        return message.to_string();
    }
    let mut sanitized = message.replace(&format!("Bearer {key}"), "Bearer ***");
    sanitized = sanitized.replace(&format!("bearer {key}"), "Bearer ***");
    sanitized = sanitized.replace(&format!("BEARER {key}"), "Bearer ***");
    sanitized = sanitized.replace(key, "***");
    sanitized
}

fn reqwest_error_summary(err: &reqwest::Error) -> String {
    crate::infra::http::reqwest_error_summary(err, ERROR_TEXT_LIMIT_CHARS)
}

pub(crate) fn extract_message_content(value: &Value) -> Option<String> {
    let choice = value.get("choices")?.as_array()?.first()?;
    let from_message = match choice.pointer("/message/content") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Array(parts)) => {
            let joined = parts
                .iter()
                .filter_map(|part| match part {
                    Value::String(text) => Some(text.as_str()),
                    Value::Object(_) => part.get("text").and_then(Value::as_str),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("");
            if joined.is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        _ => None,
    };
    from_message.or_else(|| {
        choice
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

fn extract_usage_stats(value: &Value, elapsed_ms: u64) -> LlmUsageStats {
    let Some(usage) = value.get("usage").and_then(Value::as_object) else {
        return LlmUsageStats {
            elapsed_ms,
            ..Default::default()
        };
    };
    let read_u64 = |key: &str| -> u64 { usage.get(key).and_then(Value::as_u64).unwrap_or(0) };

    let prompt_tokens = read_u64("prompt_tokens").max(read_u64("input_tokens"));
    let completion_tokens = read_u64("completion_tokens").max(read_u64("output_tokens"));
    let cached_from_details = usage
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached_tokens = cached_from_details
        .max(read_u64("prompt_cache_hit_tokens"))
        .max(read_u64("cache_read_input_tokens"))
        .min(prompt_tokens);
    let uncached_input_tokens = prompt_tokens.saturating_sub(cached_tokens);
    let total_tokens =
        read_u64("total_tokens").max(prompt_tokens.saturating_add(completion_tokens));
    let tokens_per_sec = if elapsed_ms > 0 && completion_tokens > 0 {
        ((completion_tokens as f64 / (elapsed_ms as f64 / 1000.0)) * 10.0).round() / 10.0
    } else {
        0.0
    };

    LlmUsageStats {
        prompt_tokens,
        cached_tokens,
        uncached_input_tokens,
        completion_tokens,
        total_tokens,
        elapsed_ms,
        tokens_per_sec,
    }
}

/// Send one chat-completion request and return `choices[0].message.content`.
///
/// Error codes (all `AppError::coded`):
/// - `LLM_CONFIG_INVALID`: missing/invalid Base URL or model name (no request).
/// - `LLM_TIMEOUT`: request exceeded the 90 s client timeout.
/// - `LLM_REQUEST_FAILED`: connection/transport/body-read failure.
/// - `LLM_HTTP_ERROR`: non-2xx response (401/403 message says auth failed).
/// - `LLM_BAD_RESPONSE`: 2xx but not JSON or missing/empty content.
///
/// Logs contain only the model name, HTTP status and elapsed time — never the
/// API key, Authorization header or message/prompt contents. Error messages are
/// scrubbed of the configured API key.
pub async fn chat_completion(
    profile: &LlmProfile,
    messages: &[ChatMessage],
    temperature: f32,
) -> AppResult<String> {
    chat_completion_with_usage(profile, messages, temperature)
        .await
        .map(|out| out.content)
}

/// Send one chat-completion request and return both message content and parsed
/// token usage statistics (prompt/cached/completion/total + tok/s).
pub async fn chat_completion_with_usage(
    profile: &LlmProfile,
    messages: &[ChatMessage],
    temperature: f32,
) -> AppResult<ChatCompletionOutput> {
    with_sanitized_http(&profile.api_key, "AI 对话请求", || {
        chat_completion_inner(profile, messages, temperature)
    })
    .await
}

async fn chat_completion_inner(
    profile: &LlmProfile,
    messages: &[ChatMessage],
    temperature: f32,
) -> AppResult<ChatCompletionOutput> {
    let base_url = profile.base_url.trim();
    if base_url.is_empty() {
        return Err(AppError::coded(
            "LLM_CONFIG_INVALID",
            "尚未填写 AI 服务的 Base URL",
        ));
    }
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Err(AppError::coded(
            "LLM_CONFIG_INVALID",
            "Base URL 必须以 http:// 或 https:// 开头",
        ));
    }
    let model = profile.model_name.trim();
    if model.is_empty() {
        return Err(AppError::coded("LLM_CONFIG_INVALID", "尚未填写模型名称"));
    }
    let endpoint = normalize_endpoint(base_url);
    let api_key = profile.api_key.trim();

    let client = shared_client_for_endpoint(&endpoint).map_err(|err| {
        AppError::coded(
            "LLM_REQUEST_FAILED",
            format!(
                "初始化 AI 网络客户端失败：{}",
                sanitize_secret(
                    &collapse_and_truncate(&err, ERROR_TEXT_LIMIT_CHARS),
                    api_key
                )
            ),
        )
    })?;

    let temperature = if temperature.is_finite() {
        temperature.clamp(0.0, 2.0)
    } else {
        0.3
    };
    let payload = serde_json::json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
        "stream": false,
    });
    let mut request = client
        .post(&endpoint)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .json(&payload);
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }
    if endpoint.to_ascii_lowercase().contains("opencode.ai") {
        request = request.header("x-opencode-session", "mimir-copilot-session");
    }

    let started = Instant::now();
    let response = match request.send().await {
        Ok(response) => response,
        Err(err) => {
            let elapsed_ms = started.elapsed().as_millis();
            if err.is_timeout() {
                log::warn!("AI 请求超时：model={model} elapsed_ms={elapsed_ms}");
                return Err(AppError::coded(
                    "LLM_TIMEOUT",
                    format!("AI 请求超时（{REQUEST_TIMEOUT_SECS} 秒），请检查网络或稍后重试"),
                ));
            }
            log::warn!("AI 请求失败：model={model} elapsed_ms={elapsed_ms}");
            return Err(AppError::coded(
                "LLM_REQUEST_FAILED",
                format!(
                    "无法连接 AI 服务（model={model}）：{}。请检查 Base URL、网络或代理设置",
                    sanitize_secret(&reqwest_error_summary(&err), api_key)
                ),
            ));
        }
    };

    let status = response.status();
    let body_text = match response.text().await {
        Ok(text) => text,
        Err(err) => {
            log::warn!("读取 AI 响应失败：model={model} status={}", status.as_u16());
            return Err(AppError::coded(
                "LLM_REQUEST_FAILED",
                format!(
                    "读取 AI 响应失败：{}",
                    sanitize_secret(&reqwest_error_summary(&err), api_key)
                ),
            ));
        }
    };
    let elapsed_ms = started.elapsed().as_millis();

    if !status.is_success() {
        log::warn!(
            "AI 请求返回错误：model={model} status={} elapsed_ms={elapsed_ms}",
            status.as_u16()
        );
        let detail = sanitize_secret(
            &collapse_and_truncate(&body_text, ERROR_BODY_LIMIT_CHARS),
            api_key,
        );
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!("：{detail}")
        };
        let code = status.as_u16();
        let message = match code {
            401 | 403 => {
                format!("AI 服务鉴权失败（HTTP {code}），请检查 API Key 或模型权限{suffix}")
            }
            404 => format!(
                "AI 服务接口不存在（HTTP 404），请检查 Base URL 是否包含正确路径（如 /v1）{suffix}"
            ),
            429 => format!("AI 服务请求过于频繁或额度不足（HTTP 429）{suffix}"),
            _ => format!("AI 服务调用失败（HTTP {code}）{suffix}"),
        };
        return Err(AppError::coded("LLM_HTTP_ERROR", message));
    }

    let parsed: Value = match serde_json::from_str(&body_text) {
        Ok(value) => value,
        Err(_) => {
            log::warn!(
                "AI 响应不是合法 JSON：model={model} status={} elapsed_ms={elapsed_ms}",
                status.as_u16()
            );
            return Err(AppError::coded(
                "LLM_BAD_RESPONSE",
                "AI 服务返回了无法解析的响应（不是合法 JSON）",
            ));
        }
    };
    let content = extract_message_content(&parsed)
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| {
            log::warn!(
                "AI 响应缺少内容：model={model} status={} elapsed_ms={elapsed_ms}",
                status.as_u16()
            );
            AppError::coded(
                "LLM_BAD_RESPONSE",
                "AI 服务响应中缺少 choices[0].message.content（模型可能未返回内容）",
            )
        })?;
    let elapsed_u64 = elapsed_ms.min(u64::MAX as u128) as u64;
    let usage = extract_usage_stats(&parsed, elapsed_u64);
    log::info!(
        "AI 请求完成：model={model} status={} elapsed_ms={elapsed_ms} total_tokens={}",
        status.as_u16(),
        usage.total_tokens
    );
    Ok(ChatCompletionOutput {
        content: content.trim().to_string(),
        usage,
    })
}

// ---------------------------------------------------------------------------
// Tolerant JSON extraction / validation
// ---------------------------------------------------------------------------

fn strip_bom(raw: &str) -> &str {
    raw.trim_start_matches('\u{feff}').trim()
}

/// If the (already trimmed) text contains a Markdown code fence, return the
/// first fenced block's body; otherwise return the input. This lets trailing
/// prose (even one containing braces) stay outside the JSON slice while keeping
/// the documented "first `{` to last `}`" behaviour for the selected payload.
fn strip_code_fences(text: &str) -> String {
    let Some(open) = text.find("```") else {
        return text.to_string();
    };
    let after_open = &text[open + 3..];
    let body = after_open
        .find('\n')
        .map(|index| &after_open[index + 1..])
        .unwrap_or(after_open);
    let end = body.rfind("```").unwrap_or(body.len());
    body[..end].trim().to_string()
}

fn bad_json(reason: &str, raw: &str) -> AppError {
    let snippet = collapse_and_truncate(raw, RAW_SNIPPET_LIMIT_CHARS);
    if snippet.is_empty() {
        AppError::coded("LLM_BAD_JSON", format!("{reason}（AI 返回内容为空）"))
    } else {
        AppError::coded("LLM_BAD_JSON", format!("{reason}：{snippet}"))
    }
}

fn cleaned_payload(raw: &str) -> String {
    let trimmed = strip_bom(raw);
    let unfenced = strip_code_fences(trimmed);
    strip_bom(&unfenced).to_string()
}

fn extract_delimited(raw: &str, open: char, close: char, what: &str) -> AppResult<String> {
    let payload = cleaned_payload(raw);
    let Some(start) = payload.find(open) else {
        return Err(bad_json(
            &format!("AI 返回内容中没有找到 JSON {what}"),
            &payload,
        ));
    };
    let Some(end) = payload.rfind(close) else {
        return Err(bad_json(
            &format!("AI 返回内容中的 JSON {what} 不完整"),
            &payload,
        ));
    };
    if end <= start {
        return Err(bad_json(
            &format!("AI 返回内容中的 JSON {what} 不完整"),
            &payload,
        ));
    }
    Ok(payload[start..=end].to_string())
}

/// Strip BOM/Markdown fences and extract the first `{` … last `}` slice as JSON.
/// Any failure (no braces, unbalanced, invalid JSON, wrong shape) becomes
/// `AppError::coded("LLM_BAD_JSON", …)`; this function never panics.
pub fn clean_json_value(raw: &str) -> AppResult<Value> {
    let payload = extract_delimited(raw, '{', '}', "对象")?;
    let value: Value = serde_json::from_str(&payload)
        .map_err(|_| bad_json("AI 返回内容不是合法的 JSON 对象", raw))?;
    if !value.is_object() {
        return Err(bad_json("AI 返回内容不是 JSON 对象", raw));
    }
    Ok(value)
}

/// Strip BOM/Markdown fences and extract the first `[` … last `]` slice as a
/// JSON array of values. Errors are `LLM_BAD_JSON` and never panic.
pub fn clean_json_array(raw: &str) -> AppResult<Vec<Value>> {
    let payload = extract_delimited(raw, '[', ']', "数组")?;
    let value: Value = serde_json::from_str(&payload)
        .map_err(|_| bad_json("AI 返回内容不是合法的 JSON 数组", raw))?;
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(bad_json("AI 返回内容不是 JSON 数组", raw)),
    }
}

const REVISION_ERROR_TYPES: [&str; 4] = ["grammar", "chinglish", "vocabulary", "coherence"];

/// Normalise `error_type` to one of the four contract values. Weaker models
/// sometimes echo the prompt's `grammar|chinglish|vocabulary|coherence`
/// placeholder or capitalise the word; map those to a valid category.
fn normalize_revision_error_type(raw: &str) -> String {
    let lowered = raw.trim().to_ascii_lowercase();
    if REVISION_ERROR_TYPES.contains(&lowered.as_str()) {
        return lowered;
    }
    for kind in REVISION_ERROR_TYPES {
        if lowered.contains(kind) {
            return kind.to_string();
        }
    }
    "grammar".to_string()
}

fn validate_essay_band(field: &str, band: f64) -> AppResult<()> {
    if band.is_finite() && (0.0..=9.0).contains(&band) {
        Ok(())
    } else {
        Err(AppError::coded(
            "LLM_BAD_JSON",
            format!("AI 批改结果中的 {field} 分数超出 0–9 范围（{band}）"),
        ))
    }
}

/// Parse an essay-grading reply into [`EssayAiFeedback`].
///
/// The raw model output may be plain JSON, fenced ```` ```json ```` JSON, or
/// JSON surrounded by extra prose. Missing/ill-typed contract fields, invalid
/// JSON, or any band outside 0..=9 (overall or any of the four dimensions)
/// produce `LLM_BAD_JSON`.
pub fn parse_essay_feedback(raw: &str) -> AppResult<EssayAiFeedback> {
    let value = clean_json_value(raw)?;
    let mut feedback: EssayAiFeedback = serde_json::from_value(value).map_err(|err| {
        AppError::coded(
            "LLM_BAD_JSON",
            format!("AI 批改结果字段缺失或类型不符：{err}"),
        )
    })?;
    validate_essay_band("overall_band", feedback.overall_band)?;
    validate_essay_band("scores.tr_ta.band", feedback.scores.tr_ta.band)?;
    validate_essay_band("scores.cc.band", feedback.scores.cc.band)?;
    validate_essay_band("scores.lr.band", feedback.scores.lr.band)?;
    validate_essay_band("scores.gra.band", feedback.scores.gra.band)?;
    for revision in &mut feedback.sentence_revisions {
        revision.error_type = normalize_revision_error_type(&revision.error_type);
    }
    Ok(feedback)
}

/// Parse a single-sentence coaching reply into [`SentenceAiFeedback`].
///
/// Required fields (missing → `LLM_BAD_JSON`): `band`, `comment`, `revised`,
/// `pattern_tip`. Array fields (`strengths`, `improvements`, `upgrades`) may
/// be omitted or `null` and default to empty. `band` tolerates a numeric string
/// and is clamped to 0..=9 ("容错") instead of failing the whole reply.
pub fn parse_sentence_feedback(raw: &str) -> AppResult<SentenceAiFeedback> {
    let value = clean_json_value(raw)?;
    let Some(object) = value.as_object() else {
        return Err(bad_json("AI 单句点评结果不是 JSON 对象", raw));
    };
    let band = parse_sentence_band(object.get("band"))?;
    for required in ["comment", "revised", "pattern_tip"] {
        if !object.contains_key(required) {
            return Err(AppError::coded(
                "LLM_BAD_JSON",
                format!("AI 单句点评结果缺少字段 `{required}`"),
            ));
        }
    }
    let mut normalized = object.clone();
    normalized.insert("band".to_string(), serde_json::json!(band));
    for array_field in ["strengths", "improvements", "upgrades"] {
        if normalized.get(array_field).is_none_or(Value::is_null) {
            normalized.insert(array_field.to_string(), serde_json::json!([]));
        }
    }
    let feedback: SentenceAiFeedback =
        serde_json::from_value(Value::Object(normalized)).map_err(|err| {
            AppError::coded(
                "LLM_BAD_JSON",
                format!("AI 单句点评结果字段缺失或类型不符：{err}"),
            )
        })?;
    Ok(feedback)
}

fn parse_sentence_band(value: Option<&Value>) -> AppResult<f64> {
    let Some(value) = value else {
        return Err(AppError::coded(
            "LLM_BAD_JSON",
            "AI 单句点评结果缺少字段 `band`",
        ));
    };
    let parsed = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    let Some(band) = parsed.filter(|band| band.is_finite()) else {
        return Err(AppError::coded(
            "LLM_BAD_JSON",
            "AI 单句点评结果中的 `band` 不是合法数字",
        ));
    };
    if !(0.0..=9.0).contains(&band) {
        log::warn!("AI 单句点评 band 超出 0-9，已按边界修正：{band}");
    }
    Ok(band.clamp(0.0, 9.0))
}
