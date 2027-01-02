//! 默认在线语音引擎：Microsoft Edge-TTS（`msedge-tts` 的 tokio 异步客户端）。
//!
//! 配置格式（`config_json`）：
//! ```json
//! { "voice_name": "en-GB-SoniaNeural" }
//! ```
//! 可选字段 `proxy_url`（如 `http://127.0.0.1:7897`、`socks5://127.0.0.1:1080`）。
//!
//! 代理优先级：`config.proxy_url` → 环境变量 `HTTPS_PROXY` / `https_proxy` / `ALL_PROXY` /
//! `all_proxy` → Windows 系统代理（`HKCU\...\Internet Settings` 的 `ProxyEnable` + `ProxyServer`）。

use std::time::Duration;

use async_trait::async_trait;
use msedge_tts::tts::client::tokio_runtime;
use msedge_tts::tts::SpeechConfig;
use serde_json::Value;

use super::{validate_speed, validate_text, TtsProvider};

/// Edge-TTS 单次请求允许的最大字符数（防止超长文本导致服务端拒绝）。
pub(crate) const EDGE_MAX_TEXT_CHARS: usize = 2000;
/// Edge 神经语音固定使用 24kHz / 48kbps 单声道 MP3。
pub(crate) const EDGE_AUDIO_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";
/// 连接 + 合成总超时（秒）。
pub(crate) const EDGE_TIMEOUT_SECS: u64 = 30;

const EDGE_TIMEOUT: Duration = Duration::from_secs(EDGE_TIMEOUT_SECS);

/// 代理环境变量，按优先级排列。
const PROXY_ENV_KEYS: [&str; 4] = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"];

/// 校验并解析后的 Edge-TTS 配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EdgeConfig {
    pub(crate) voice_name: String,
    pub(crate) proxy_url: Option<String>,
}

/// Edge-TTS Provider。
#[derive(Debug, Default, Clone, Copy)]
pub struct EdgeTtsProvider;

impl EdgeTtsProvider {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl TtsProvider for EdgeTtsProvider {
    async fn synthesize(
        &self,
        text: &str,
        config_json: &str,
        speed: f32,
    ) -> Result<Vec<u8>, String> {
        let cfg = parse_edge_config(config_json)?;
        let text = validate_text(text)?;
        validate_speed(speed)?;
        let text_chars = text.chars().count();
        if text_chars > EDGE_MAX_TEXT_CHARS {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: Edge-TTS 单次合成文本不能超过 {EDGE_MAX_TEXT_CHARS} 个字符（当前 {text_chars} 个），请拆分后重试"
            ));
        }

        // msedge-tts 内部直接做字符串拼接生成 SSML，这里必须先做 XML 转义/非法控制字符清理。
        let escaped_text = escape_ssml_text(text);
        let speech = SpeechConfig {
            voice_name: cfg.voice_name.clone(),
            audio_format: EDGE_AUDIO_FORMAT.to_string(),
            pitch: 0,
            rate: edge_rate_percent(speed),
            volume: 0,
        };
        let proxy = resolve_proxy(cfg.proxy_url.as_deref());

        let audio = match tokio::time::timeout(
            EDGE_TIMEOUT,
            synthesize_via_edge(escaped_text, speech, proxy),
        )
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(err)) => return Err(err),
            Err(_) => {
                return Err(format!(
                    "TTS_SYNTHESIS_FAILED: Edge-TTS 合成超时（{EDGE_TIMEOUT_SECS} 秒），请检查网络连接或代理设置（proxy_url / HTTPS_PROXY / 系统代理）"
                ));
            }
        };

        if audio.is_empty() {
            return Err(
                "TTS_SYNTHESIS_FAILED: Edge-TTS 返回了空音频，请稍后重试或切换语音引擎".to_string(),
            );
        }
        Ok(audio)
    }
}

/// 校验 Edge-TTS 配置（供 `TtsManager::validate_config` / 音色保存前校验）。
pub(crate) fn validate_edge_config(config_json: &str) -> Result<(), String> {
    parse_edge_config(config_json).map(|_| ())
}

/// 解析并校验 Edge-TTS 配置；任何非法输入都返回中文可读的 `Err`，绝不 panic。
pub(crate) fn parse_edge_config(config_json: &str) -> Result<EdgeConfig, String> {
    let value: Value = serde_json::from_str(config_json).map_err(|err| {
        format!("TTS_CONFIG_INVALID: edge 配置不是合法 JSON：{err}（示例：{{\"voice_name\":\"en-GB-SoniaNeural\"}}）")
    })?;
    let obj = value
        .as_object()
        .ok_or_else(|| "TTS_CONFIG_INVALID: edge 配置必须是 JSON 对象，例如 {\"voice_name\":\"en-GB-SoniaNeural\"}".to_string())?;

    let voice_name = match obj.get("voice_name") {
        Some(Value::String(raw)) => raw.trim().to_string(),
        Some(_) => {
            return Err(
                "TTS_CONFIG_INVALID: edge 配置的 voice_name 必须是字符串（如 en-GB-SoniaNeural）"
                    .to_string(),
            );
        }
        None => {
            return Err(
                "TTS_CONFIG_INVALID: edge 配置缺少必填字段 voice_name（如 en-GB-SoniaNeural）"
                    .to_string(),
            );
        }
    };
    if voice_name.is_empty() {
        return Err(
            "TTS_CONFIG_INVALID: edge 配置的 voice_name 不能为空（如 en-GB-SoniaNeural）"
                .to_string(),
        );
    }
    // voice_name 会被 msedge-tts 拼进 SSML 的 <voice name='...'>，只允许真实音色名里会出现的字符。
    if !voice_name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(
            "TTS_CONFIG_INVALID: edge 配置的 voice_name 含非法字符（仅允许字母、数字、连字符与下划线，如 en-GB-SoniaNeural）"
                .to_string(),
        );
    }

    let proxy_url = match obj.get("proxy_url") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                match normalize_proxy_url(trimmed) {
                    Some(url) => Some(url),
                    None => {
                        return Err(
                            "TTS_CONFIG_INVALID: edge 配置的 proxy_url 格式不合法（示例：http://127.0.0.1:7897 或 socks5://127.0.0.1:1080）"
                                .to_string(),
                        );
                    }
                }
            }
        }
        Some(_) => {
            return Err("TTS_CONFIG_INVALID: edge 配置的 proxy_url 必须是字符串".to_string());
        }
    };

    Ok(EdgeConfig {
        voice_name,
        proxy_url,
    })
}

/// 把语速（0.5 ~ 2.0）映射为 Edge-TTS 的 `rate` 百分比偏移：`(speed - 1.0) * 100`，clamp 到 -50..=100。
pub(crate) fn edge_rate_percent(speed: f32) -> i32 {
    (((speed - 1.0) * 100.0).round() as i32).clamp(-50, 100)
}

/// 转义文本用于 SSML 文本节点，并丢弃 XML 1.0 不允许的控制字符。
///
/// 注意：`msedge-tts` 的 `build_ssml_message` 只做字符串插值，不做任何转义，因此必须在调用前处理。
pub(crate) fn escape_ssml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(ch),
            // XML 1.0 禁止除 \t \n \r 外的 C0 控制字符与 U+FFFE/U+FFFF。
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// 调用 msedge-tts 建立连接并合成；代理与非代理分支各自使用具体客户端类型。
async fn synthesize_via_edge(
    escaped_text: String,
    speech: SpeechConfig,
    proxy: Option<String>,
) -> Result<Vec<u8>, String> {
    match proxy {
        Some(proxy_url) => {
            let mut client = tokio_runtime::connect_proxy_async(&proxy_url)
                .await
                .map_err(|err| {
                    format!(
                        "TTS_SYNTHESIS_FAILED: Edge-TTS 代理连接失败（{}），请检查代理是否可用：{err}",
                        redact_proxy(&proxy_url)
                    )
                })?;
            let audio = client
                .synthesize(&escaped_text, &speech)
                .await
                .map_err(|err| format!("TTS_SYNTHESIS_FAILED: Edge-TTS 合成失败：{err}"))?;
            Ok(audio.audio_bytes)
        }
        None => {
            let mut client = tokio_runtime::connect_async().await.map_err(|err| {
                format!(
                    "TTS_SYNTHESIS_FAILED: Edge-TTS 连接失败（当前未使用代理；请检查网络，或在音色配置中设置 proxy_url / 环境变量 HTTPS_PROXY）：{err}"
                )
            })?;
            let audio = client
                .synthesize(&escaped_text, &speech)
                .await
                .map_err(|err| format!("TTS_SYNTHESIS_FAILED: Edge-TTS 合成失败：{err}"))?;
            Ok(audio.audio_bytes)
        }
    }
}

/// 解析实际使用的代理：配置 → 环境变量 → Windows 系统代理。
pub(crate) fn resolve_proxy(config_proxy: Option<&str>) -> Option<String> {
    resolve_proxy_with(
        config_proxy,
        |key| std::env::var(key).ok(),
        system_proxy_url,
    )
}

/// 可注入依赖的代理解析（便于离线单测优先级与规范化逻辑）。
fn resolve_proxy_with<F, G>(
    config_proxy: Option<&str>,
    env_lookup: F,
    system_lookup: G,
) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
    G: FnOnce() -> Option<String>,
{
    if let Some(raw) = config_proxy {
        if let Some(url) = normalize_proxy_url(raw) {
            log::info!("Edge-TTS 使用音色配置指定的代理：{}", redact_proxy(&url));
            return Some(url);
        }
        log::warn!(
            "Edge-TTS 音色配置的 proxy_url 不受支持，已忽略：{}",
            redact_proxy(raw)
        );
    }

    for key in PROXY_ENV_KEYS {
        if let Some(raw) = env_lookup(key) {
            if raw.trim().is_empty() {
                continue;
            }
            if let Some(url) = normalize_proxy_url(&raw) {
                log::info!(
                    "Edge-TTS 使用环境变量 {} 指定的代理：{}",
                    key,
                    redact_proxy(&url)
                );
                return Some(url);
            }
            log::warn!(
                "环境变量 {} 的代理格式不受支持，已忽略：{}",
                key,
                redact_proxy(&raw)
            );
        }
    }

    match system_lookup() {
        Some(raw) => match normalize_proxy_url(&raw) {
            Some(url) => {
                log::info!("Edge-TTS 使用 Windows 系统代理：{}", redact_proxy(&url));
                Some(url)
            }
            None => {
                log::warn!(
                    "Windows 系统代理格式不受支持，已忽略：{}",
                    redact_proxy(&raw)
                );
                None
            }
        },
        None => None,
    }
}

/// 规范化代理地址：无 scheme 时按 HTTP 代理补 `http://`；只接受 msedge-tts 支持的 scheme。
///
/// 允许：`http` / `https` / `socks` / `socks4` / `socks4a` / `socks5` / `socks5h`。
pub(crate) fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let scheme = scheme.to_ascii_lowercase();
        let supported = matches!(
            scheme.as_str(),
            "http" | "https" | "socks" | "socks4" | "socks4a" | "socks5" | "socks5h"
        );
        let rest = rest.trim();
        if !supported || rest.is_empty() || rest.chars().any(char::is_whitespace) {
            return None;
        }
        return Some(format!("{scheme}://{rest}"));
    }
    if trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    Some(format!("http://{trimmed}"))
}

/// 从 Windows 注册表语义解析系统代理（纯函数，便于离线单测）。
///
/// - `enabled == 0`（`ProxyEnable` 为 0）时一律忽略 `ProxyServer`；
/// - `ProxyServer` 可能是 `host:port` 或 `http=host:port;https=host:port;socks=host:port`；
/// - 逐协议格式优先使用 `https=`，其次 `http=`，最后 `socks=`；无 scheme 的一律补 `http://`。
pub(crate) fn system_proxy_url_from_registry(enabled: u32, server: &str) -> Option<String> {
    if enabled == 0 {
        return None;
    }
    let server = server.trim().trim_matches('"').trim();
    if server.is_empty() {
        return None;
    }

    if server.contains('=') {
        let mut http: Option<&str> = None;
        let mut https: Option<&str> = None;
        let mut socks: Option<&str> = None;
        for part in server.split(';') {
            let Some((proto, value)) = part.split_once('=') else {
                continue;
            };
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match proto.trim().to_ascii_lowercase().as_str() {
                "https" => https = Some(value),
                "http" => http = Some(value),
                "socks" => socks = Some(value),
                _ => {}
            }
        }
        if let Some(value) = https.or(http) {
            return normalize_proxy_url(value);
        }
        if let Some(value) = socks {
            if value.contains("://") {
                return normalize_proxy_url(value);
            }
            return normalize_proxy_url(&format!("socks5://{value}"));
        }
        return None;
    }

    normalize_proxy_url(server)
}

/// 读取 Windows 当前用户系统代理；非 Windows 或读取失败时返回 `None`。
#[cfg(target_os = "windows")]
fn system_proxy_url() -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
    {
        Ok(key) => key,
        Err(err) => {
            log::debug!("读取 Windows Internet Settings 失败，跳过系统代理：{err}");
            return None;
        }
    };
    let enabled: u32 = match key.get_value::<u32, _>("ProxyEnable") {
        Ok(value) => value,
        Err(err) => {
            log::debug!("读取 ProxyEnable 失败，跳过系统代理：{err}");
            return None;
        }
    };
    if enabled == 0 {
        return None;
    }
    let server: String = match key.get_value::<String, _>("ProxyServer") {
        Ok(value) => value,
        Err(err) => {
            log::debug!("读取 ProxyServer 失败，跳过系统代理：{err}");
            return None;
        }
    };
    system_proxy_url_from_registry(enabled, &server)
}

#[cfg(not(target_os = "windows"))]
fn system_proxy_url() -> Option<String> {
    None
}

/// 日志/错误信息中隐藏代理 URL 里的账号密码（保留 scheme 与 host）。
pub(crate) fn redact_proxy(raw: &str) -> String {
    match raw.split_once("://") {
        Some((scheme, rest)) => match rest.rsplit_once('@') {
            Some((_, host)) => format!("{scheme}://***@{host}"),
            None => raw.to_string(),
        },
        None => match raw.rsplit_once('@') {
            Some((_, host)) => format!("***@{host}"),
            None => raw.to_string(),
        },
    }
}
