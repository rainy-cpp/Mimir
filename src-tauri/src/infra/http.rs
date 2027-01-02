//! Shared pooled HTTP clients and URL/error-text helpers.
//!
//! Avoids rebuilding `reqwest::Client` (TLS root store, DNS resolver, and
//! keep-alive connection pool) on every LLM, speaking, dictionary, TTS, or
//! WebDAV request.

use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

/// Default TCP/TLS connect timeout shared by pooled clients.
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 15;

static STANDARD_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static LOOPBACK_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

/// Return whether `url`'s host is a loopback address (`localhost`, `127.0.0.0/8`,
/// or `::1`). Zero-allocation.
pub fn is_loopback_url(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// Parse `endpoint` and check whether it targets a loopback host.
pub fn is_loopback_endpoint(endpoint: &str) -> bool {
    reqwest::Url::parse(endpoint)
        .ok()
        .is_some_and(|url| is_loopback_url(&url))
}

/// Return a lazily initialized, pooled `reqwest::Client`.
///
/// Loopback clients disable system/env HTTP proxies via `no_proxy()` so local
/// gateways and test servers are never intercepted by proxy software. Callers
/// should set per-request `.timeout(...)` and `.header(USER_AGENT, ...)` as
/// needed.
pub fn shared_client(loopback: bool) -> Result<reqwest::Client, String> {
    let slot = if loopback {
        &LOOPBACK_CLIENT
    } else {
        &STANDARD_CLIENT
    };
    slot.get_or_init(|| {
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS));
        if loopback {
            builder = builder.no_proxy();
        }
        builder.build().map_err(|err| err.to_string())
    })
    .clone()
}

/// Select the loopback or standard pooled client for a parsed URL.
pub fn shared_client_for_url(url: &reqwest::Url) -> Result<reqwest::Client, String> {
    shared_client(is_loopback_url(url))
}

/// Select the loopback or standard pooled client for an endpoint string.
pub fn shared_client_for_endpoint(endpoint: &str) -> Result<reqwest::Client, String> {
    shared_client(is_loopback_endpoint(endpoint))
}

/// Collapse runs of ASCII/Unicode whitespace into single spaces and truncate to
/// at most `max_chars` Unicode scalar values (appending `…` if truncated), in a
/// single pass without allocating an intermediate `Vec<&str>`.
pub fn collapse_and_truncate(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars.saturating_mul(4)));
    let mut chars_written = 0usize;
    let mut pending_space = false;

    for ch in text.chars() {
        if ch.is_whitespace() {
            if chars_written > 0 {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if chars_written >= max_chars {
                out.push('…');
                return out;
            }
            out.push(' ');
            chars_written += 1;
            pending_space = false;
        }
        if chars_written >= max_chars {
            out.push('…');
            return out;
        }
        out.push(ch);
        chars_written += 1;
    }

    out
}

/// Summarize a `reqwest::Error` onto a single bounded line.
pub fn reqwest_error_summary(err: &reqwest::Error, max_chars: usize) -> String {
    collapse_and_truncate(&err.to_string(), max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection_handles_v4_v6_and_localhost() {
        assert!(is_loopback_endpoint("http://localhost:8080/v1"));
        assert!(is_loopback_endpoint("http://LOCALHOST/api"));
        assert!(is_loopback_endpoint("http://127.0.0.1:18081/v1"));
        assert!(is_loopback_endpoint("http://127.0.0.2:18081/v1"));
        assert!(is_loopback_endpoint("http://[::1]:18081/v1"));
        assert!(!is_loopback_endpoint("https://api.openai.com/v1"));
        assert!(!is_loopback_endpoint("not-a-url"));
    }

    #[test]
    fn collapse_and_truncate_handles_whitespace_and_unicode() {
        assert_eq!(collapse_and_truncate("   \n\t  ", 10), "");
        assert_eq!(
            collapse_and_truncate("  hello   \n\t world  ", 20),
            "hello world"
        );
        assert_eq!(collapse_and_truncate("hello   ", 5), "hello");
        assert_eq!(collapse_and_truncate("hello world", 5), "hello…");
        assert_eq!(collapse_and_truncate("你好 世界 测试", 4), "你好 世…");
        assert_eq!(collapse_and_truncate("a b ", 1), "a…");
    }
}
