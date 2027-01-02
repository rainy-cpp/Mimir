//! 自定义 OpenAI 兼容语音 API Provider（POST `{base_url}`）。
//!
//! 配置格式（`config_json`）：
//! ```json
//! {
//!   "base_url": "https://api.example.com/v1/audio/speech",
//!   "api_key": "sk-xxx",
//!   "model": "tts-1",
//!   "voice": "alloy",
//!   "timeout_secs": 30
//! }
//! ```
//! - `base_url` / `model` / `voice` 必填；
//! - `api_key` 可空（本机兼容服务可不鉴权；非空时以 `Authorization: Bearer <api_key>` 发送）；
//! - `timeout_secs` 可选，默认 30 秒（允许 1 ~ 600）。
//!
//! 请求体固定为 `{ "model", "voice", "input", "speed", "response_format": "mp3" }`，
//! 期望服务端直接返回音频字节流（MP3/WAV 均可，缓存层会按魔数识别）。

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::infra::http::{collapse_and_truncate, shared_client_for_url};

use super::{validate_speed, validate_text, TtsProvider};

const OPENAI_USER_AGENT: &str = concat!("Mimir/", env!("CARGO_PKG_VERSION"));

/// 默认请求超时（秒）。
pub(crate) const OPENAI_DEFAULT_TIMEOUT_SECS: u64 = 30;
/// 允许的最大请求超时（秒），防止恶意/误配的超大值。
pub(crate) const OPENAI_MAX_TIMEOUT_SECS: u64 = 600;
/// 错误响应体最多保留的字符数。
const ERROR_BODY_MAX_CHARS: usize = 300;

/// 校验并解析后的 OpenAI 兼容 TTS 配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenAiConfig {
    pub(crate) base_url: String,
    pub(crate) api_key: Option<String>,
    pub(crate) model: String,
    pub(crate) voice: String,
    pub(crate) timeout_secs: u64,
}

/// OpenAI 兼容语音 API Provider。
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenAiProvider;

impl OpenAiProvider {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl TtsProvider for OpenAiProvider {
    async fn synthesize(
        &self,
        text: &str,
        config_json: &str,
        speed: f32,
    ) -> Result<Vec<u8>, String> {
        let cfg = parse_openai_config(config_json)?;
        let text = validate_text(text)?;
        validate_speed(speed)?;

        let url = reqwest::Url::parse(&cfg.base_url).map_err(|err| {
            format!("TTS_CONFIG_INVALID: openai_api 配置的 base_url 不是合法 URL：{err}")
        })?;

        let client = shared_client_for_url(&url).map_err(|err| {
            format!("TTS_SYNTHESIS_FAILED: 初始化 OpenAI 兼容 TTS 客户端失败：{err}")
        })?;

        let payload = serde_json::json!({
            "model": cfg.model,
            "voice": cfg.voice,
            "input": text,
            "speed": speed,
            "response_format": "mp3",
        });

        let mut request = client
            .post(&cfg.base_url)
            .header(reqwest::header::USER_AGENT, OPENAI_USER_AGENT)
            .timeout(Duration::from_secs(cfg.timeout_secs))
            .json(&payload);
        if let Some(api_key) = cfg.api_key.as_deref() {
            request = request.bearer_auth(api_key);
        }

        let response = request
            .send()
            .await
            .map_err(|err| describe_reqwest_error(err, cfg.timeout_secs, "请求"))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.map_err(|err| {
                format!(
                    "TTS_SYNTHESIS_FAILED: 读取 OpenAI 兼容 TTS 错误响应失败（HTTP {}）：{err}",
                    status.as_u16()
                )
            })?;
            let snippet = truncate_for_error(&body, ERROR_BODY_MAX_CHARS);
            // 防御性脱敏：即使服务端在错误体中回显了 api_key，也不写入错误信息/日志。
            let snippet = mask_secret(&snippet, cfg.api_key.as_deref());
            let reason = status.canonical_reason().unwrap_or("");
            let detail = if snippet.is_empty() {
                "<空响应体>".to_string()
            } else {
                snippet
            };
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: OpenAI 兼容 TTS 服务返回错误状态 {}{}：{}",
                status.as_u16(),
                if reason.is_empty() {
                    String::new()
                } else {
                    format!(" {reason}")
                },
                detail
            ));
        }

        let bytes = response
            .bytes()
            .await
            .map_err(|err| describe_reqwest_error(err, cfg.timeout_secs, "读取响应体"))?;
        if bytes.is_empty() {
            return Err("TTS_SYNTHESIS_FAILED: OpenAI 兼容 TTS 服务返回了空音频".to_string());
        }
        Ok(bytes.to_vec())
    }
}

/// 校验 OpenAI 兼容配置（供 `TtsManager::validate_config` / 音色保存前校验）。
pub(crate) fn validate_openai_config(config_json: &str) -> Result<(), String> {
    parse_openai_config(config_json).map(|_| ())
}

/// 解析并校验 OpenAI 兼容配置；任何非法输入都返回明确 `Err`，绝不 panic。
pub(crate) fn parse_openai_config(config_json: &str) -> Result<OpenAiConfig, String> {
    let value: Value = serde_json::from_str(config_json).map_err(|err| {
        format!(
            "TTS_CONFIG_INVALID: openai_api 配置不是合法 JSON：{err}（示例：{{\"base_url\":\"https://api.example.com/v1/audio/speech\",\"model\":\"tts-1\",\"voice\":\"alloy\"}}）"
        )
    })?;
    let obj = value
        .as_object()
        .ok_or_else(|| "TTS_CONFIG_INVALID: openai_api 配置必须是 JSON 对象".to_string())?;

    let base_url = required_string(obj, "base_url", "openai_api")?;
    let parsed = reqwest::Url::parse(&base_url).map_err(|err| {
        format!(
            "TTS_CONFIG_INVALID: openai_api 配置的 base_url 不是合法 URL（{err}）；必须是以 http:// 或 https:// 开头的完整地址"
        )
    })?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "TTS_CONFIG_INVALID: openai_api 配置的 base_url 仅支持 http:// 或 https://（当前 scheme 为 `{other}`）"
            ));
        }
    }
    if parsed.host_str().map(str::is_empty).unwrap_or(true) {
        return Err(
            "TTS_CONFIG_INVALID: openai_api 配置的 base_url 缺少主机名（示例：http://127.0.0.1:8000/v1/audio/speech）"
                .to_string(),
        );
    }

    let model = required_string(obj, "model", "openai_api")?;
    let voice = required_string(obj, "voice", "openai_api")?;

    let api_key = match obj.get("api_key") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(_) => {
            return Err("TTS_CONFIG_INVALID: openai_api 配置的 api_key 必须是字符串".to_string());
        }
    };

    let timeout_secs = match obj.get("timeout_secs") {
        None | Some(Value::Null) => OPENAI_DEFAULT_TIMEOUT_SECS,
        Some(value) => {
            let parsed = value
                .as_u64()
                .or_else(|| {
                    value
                        .as_f64()
                        .filter(|num| num.is_finite() && *num > 0.0 && num.fract() == 0.0)
                        .map(|num| num as u64)
                })
                .ok_or_else(|| {
                    "TTS_CONFIG_INVALID: openai_api 配置的 timeout_secs 必须是正整数（单位：秒）"
                        .to_string()
                })?;
            if parsed == 0 || parsed > OPENAI_MAX_TIMEOUT_SECS {
                return Err(format!(
                    "TTS_CONFIG_INVALID: openai_api 配置的 timeout_secs 需在 1 ~ {OPENAI_MAX_TIMEOUT_SECS} 秒之间（当前 {parsed}）"
                ));
            }
            parsed
        }
    };

    Ok(OpenAiConfig {
        base_url,
        api_key,
        model,
        voice,
        timeout_secs,
    })
}

fn required_string(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    provider_label: &str,
) -> Result<String, String> {
    match obj.get(field) {
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Err(format!(
                    "TTS_CONFIG_INVALID: {provider_label} 配置的 {field} 不能为空"
                ))
            } else {
                Ok(trimmed.to_string())
            }
        }
        Some(_) => Err(format!(
            "TTS_CONFIG_INVALID: {provider_label} 配置的 {field} 必须是字符串"
        )),
        None => Err(format!(
            "TTS_CONFIG_INVALID: {provider_label} 配置缺少必填字段 {field}"
        )),
    }
}

/// 将 reqwest 错误转换为不泄露 api_key / 内嵌凭据的中文错误信息。
fn describe_reqwest_error(err: reqwest::Error, timeout_secs: u64, stage: &str) -> String {
    if err.is_timeout() {
        format!(
            "TTS_SYNTHESIS_FAILED: OpenAI 兼容 TTS {stage}超时（{timeout_secs} 秒），请检查 base_url、网络或代理设置"
        )
    } else if err.is_connect() {
        format!(
            "TTS_SYNTHESIS_FAILED: OpenAI 兼容 TTS {stage}无法连接服务（请检查 base_url 是否可达）：{}",
            err.without_url()
        )
    } else {
        format!(
            "TTS_SYNTHESIS_FAILED: OpenAI 兼容 TTS {stage}失败：{}",
            err.without_url()
        )
    }
}

/// 折叠空白并截断错误响应体，避免超长/多行内容污染错误信息。
fn truncate_for_error(text: &str, max_chars: usize) -> String {
    collapse_and_truncate(text, max_chars)
}

/// 把错误信息中可能回显的 api_key 替换为 `***`。
fn mask_secret(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(secret) if !secret.is_empty() => text.replace(secret, "***"),
        _ => text.to_string(),
    }
}
