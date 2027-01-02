//! IPC ring-buffer trace log and secret-sanitization firewall (Phase 5.9).
//!
//! Every diagnostic payload, error chain and trace record passes through
//! [`sanitize_secret`] before leaving the backend so API keys, Basic/Bearer
//! tokens, passwords and OS user names can never leak into logs or AI bug
//! reports.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Fixed capacity of the in-memory IPC trace ring buffer.
pub const DEV_TRACE_CAPACITY: usize = 100;

/// Structured error diagnostic attached to failed IPC traces in developer mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDiagnostic {
    pub code: String,
    pub category: String,
    pub command: String,
    pub source_loc: String,
    pub cause: String,
    pub hint: String,
}

/// One recorded IPC command invocation inside the ring buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevTraceEntry {
    pub timestamp_ms: i64,
    pub command: String,
    pub elapsed_ms: u64,
    pub ok: bool,
    pub status_code: String,
    pub sanitized_args: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<ErrorDiagnostic>,
}

/// Thread-safe 100-entry ring buffer of recent IPC invocations.
#[derive(Debug, Default)]
pub struct DevTraceBuffer {
    entries: Mutex<VecDeque<DevTraceEntry>>,
}

impl DevTraceBuffer {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(DEV_TRACE_CAPACITY)),
        }
    }

    pub fn record(&self, mut entry: DevTraceEntry) {
        entry.command = sanitize_secret(&entry.command);
        entry.sanitized_args = sanitize_secret(&entry.sanitized_args);
        entry.status_code = sanitize_secret(&entry.status_code);
        if let Some(diag) = &mut entry.diagnostic {
            diag.code = sanitize_secret(&diag.code);
            diag.command = sanitize_secret(&diag.command);
            diag.cause = sanitize_secret(&diag.cause);
            diag.hint = sanitize_secret(&diag.hint);
            diag.source_loc = sanitize_secret(&diag.source_loc);
        }

        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.len() >= DEV_TRACE_CAPACITY {
            guard.pop_front();
        }
        guard.push_back(entry);
    }

    pub fn snapshot(&self) -> Vec<DevTraceEntry> {
        let guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.iter().cloned().collect()
    }

    pub fn clear(&self) {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.clear();
    }

    pub fn len(&self) -> usize {
        let guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Mask a known secret value (plus Bearer/Basic encodings) and then run the
/// general secret-sanitization firewall.
pub fn mask_secret(text: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    let intermediate = if trimmed.is_empty() {
        text.to_string()
    } else {
        text.replace(&format!("Bearer {trimmed}"), "Bearer ***")
            .replace(&format!("bearer {trimmed}"), "Bearer ***")
            .replace(&format!("BEARER {trimmed}"), "Bearer ***")
            .replace(&format!("Basic {trimmed}"), "Basic ***")
            .replace(&format!("basic {trimmed}"), "Basic ***")
            .replace(trimmed, "***")
    };
    sanitize_secret(&intermediate)
}

/// Scrub common credentials, API keys, auth headers and OS usernames from any
/// string before exporting diagnostics or recording traces.
pub fn sanitize_secret(input: &str) -> String {
    let mut out = mask_auth_scheme(input, "Bearer ");
    out = mask_auth_scheme(&out, "Basic ");
    out = mask_prefixed_tokens(&out, "sk-");
    out = mask_json_secret_fields(&out);
    out = mask_key_value_secrets(&out);
    out = mask_url_userinfo(&out);
    out = mask_os_usernames(&out);
    out
}

fn mask_auth_scheme(input: &str, scheme: &str) -> String {
    let lower_scheme = scheme.to_ascii_lowercase();
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(&lower_scheme)) {
        let start = cursor + rel;
        if let Some(prefix) = input.get(cursor..start) {
            result.push_str(prefix);
        }
        result.push_str(scheme.trim_end());
        result.push_str(" ***");

        let token_start = start + scheme.len();
        let mut token_end = token_start;
        if let Some(rest) = input.get(token_start..) {
            for (idx, ch) in rest.char_indices() {
                if ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | '}' | ']' | ')' | ';') {
                    token_end = token_start + idx;
                    break;
                }
                token_end = token_start + idx + ch.len_utf8();
            }
        }
        cursor = token_end;
    }
    if let Some(tail) = input.get(cursor..) {
        result.push_str(tail);
    }
    result
}

fn mask_prefixed_tokens(input: &str, prefix: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = input.get(cursor..).and_then(|s| s.find(prefix)) {
        let start = cursor + rel;
        let boundary_ok = start == 0
            || input
                .get(..start)
                .and_then(|s| s.chars().next_back())
                .is_none_or(|c| !c.is_ascii_alphanumeric());

        if !boundary_ok {
            let next = start + prefix.len();
            if let Some(seg) = input.get(cursor..next) {
                result.push_str(seg);
            }
            cursor = next;
            continue;
        }

        let token_start = start + prefix.len();
        let mut token_len = 0usize;
        if let Some(rest) = input.get(token_start..) {
            for (idx, ch) in rest.char_indices() {
                if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                    token_len = idx + ch.len_utf8();
                } else {
                    break;
                }
            }
        }

        if token_len >= 4 {
            if let Some(before) = input.get(cursor..start) {
                result.push_str(before);
            }
            result.push_str(prefix);
            result.push_str("***");
            cursor = token_start + token_len;
        } else {
            let next = start + prefix.len();
            if let Some(seg) = input.get(cursor..next) {
                result.push_str(seg);
            }
            cursor = next;
        }
    }
    if let Some(tail) = input.get(cursor..) {
        result.push_str(tail);
    }
    result
}

fn mask_json_secret_fields(input: &str) -> String {
    const KEYS: [&str; 9] = [
        "\"apiKey\"",
        "\"api_key\"",
        "\"password\"",
        "\"appSecret\"",
        "\"app_secret\"",
        "\"authorization\"",
        "\"Authorization\"",
        "\"secret\"",
        "\"token\"",
    ];

    let mut current = input.to_string();
    for key in KEYS {
        let mut next = String::with_capacity(current.len());
        let mut cursor = 0usize;
        while let Some(rel) = current.get(cursor..).and_then(|s| s.find(key)) {
            let key_start = cursor + rel;
            let after_key = key_start + key.len();
            if let Some(before) = current.get(cursor..after_key) {
                next.push_str(before);
            }
            let tail = current.get(after_key..).unwrap_or("");
            let trimmed_ws = tail.trim_start();
            let ws_len = tail.len() - trimmed_ws.len();
            if let Some(after_colon) = trimmed_ws.strip_prefix(':') {
                let after_colon_ws = after_colon.trim_start();
                let colon_ws_len = after_colon.len() - after_colon_ws.len();
                if let Some(val_rest) = after_colon_ws.strip_prefix('"') {
                    // Walk until closing unescaped quote.
                    let mut escaped = false;
                    let mut end_idx = None;
                    for (idx, ch) in val_rest.char_indices() {
                        if escaped {
                            escaped = false;
                            continue;
                        }
                        if ch == '\\' {
                            escaped = true;
                            continue;
                        }
                        if ch == '"' {
                            end_idx = Some(idx);
                            break;
                        }
                    }
                    if let Some(close) = end_idx {
                        next.push_str(&tail[..ws_len]);
                        next.push(':');
                        next.push_str(&after_colon[..colon_ws_len]);
                        next.push_str("\"***\"");
                        cursor = after_key + ws_len + 1 + colon_ws_len + 1 + close + 1;
                        continue;
                    }
                }
            }
            cursor = after_key;
        }
        if let Some(tail) = current.get(cursor..) {
            next.push_str(tail);
        }
        current = next;
    }
    current
}

/// Key names whose values are treated as credentials. Matching is
/// case-insensitive and accepts `key=value`, `key: value`, `key="value"` and
/// JSON-style `"key":"value"` shapes. A key must start at a non-alphanumeric
/// boundary and be followed by a `=`/`:` separator, so ordinary prose such as
/// `password reset flow` or `token bucket` is left untouched.
const SECRET_KEY_NAMES: [&str; 18] = [
    "password",
    "passwd",
    "pwd",
    "access_token",
    "refresh_token",
    "auth_token",
    "id_token",
    "token",
    "secret",
    "client_secret",
    "app_secret",
    "appsecret",
    "api_key",
    "api-key",
    "apikey",
    "x-api-key",
    "authorization",
    "private_key",
];

/// Header-style keys whose values may legitimately contain spaces, so they are
/// masked up to the end of the line (or the next delimiter) instead of
/// stopping at the first whitespace.
const HEADER_SECRET_KEYS: [&str; 2] = ["authorization", "x-api-key"];

fn skip_inline_whitespace(input: &str, mut pos: usize) -> usize {
    while let Some(ch) = input.get(pos..).and_then(|rest| rest.chars().next()) {
        if ch == ' ' || ch == '\t' {
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    pos
}

/// Return the byte offset of the `=`/`:` separator that follows a secret key,
/// tolerating an optional closing quote (`"password": "..."`).
fn secret_separator(input: &str, key_end: usize) -> Option<usize> {
    let mut pos = skip_inline_whitespace(input, key_end);
    if let Some(quote) = input
        .get(pos..)
        .and_then(|rest| rest.chars().next())
        .filter(|ch| matches!(ch, '"' | '\''))
    {
        pos += quote.len_utf8();
        pos = skip_inline_whitespace(input, pos);
    }
    match input.get(pos..).and_then(|rest| rest.chars().next()) {
        Some('=') | Some(':') => Some(pos),
        _ => None,
    }
}

/// Find the earliest valid `key<separator>` occurrence at or after `from`.
/// Invalid occurrences (for example the word `token` in a sentence) are skipped,
/// so a later real credential of the same key is still masked.
fn find_next_secret_key(
    input: &str,
    lower: &str,
    from: usize,
) -> Option<(usize, usize, &'static str)> {
    let mut best: Option<(usize, usize, &'static str)> = None;
    for key in SECRET_KEY_NAMES {
        let mut search = from;
        while let Some(rel) = lower.get(search..).and_then(|rest| rest.find(key)) {
            let start = search + rel;
            let end = start + key.len();
            let boundary_ok = input
                .get(..start)
                .and_then(|before| before.chars().next_back())
                .is_none_or(|ch| !ch.is_ascii_alphanumeric());
            if boundary_ok && secret_separator(input, end).is_some() {
                if best.is_none_or(|(best_start, _, _)| start < best_start) {
                    best = Some((start, end, key));
                }
                break;
            }
            search = start + 1;
        }
    }
    best
}

/// Absolute byte offset of the closing `quote` for a value starting at
/// `start`, respecting backslash escapes. `None` when the quote is unterminated.
fn find_closing_quote(input: &str, start: usize, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (idx, ch) in input.get(start..)?.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            return Some(start + idx);
        }
    }
    None
}

/// End of the current line, used to contain an unterminated quoted value.
fn secret_line_end(input: &str, start: usize) -> usize {
    let mut end = start;
    for (idx, ch) in input.get(start..).unwrap_or("").char_indices() {
        if ch == '\n' || ch == '\r' {
            break;
        }
        end = start + idx + ch.len_utf8();
    }
    end
}

/// End of an unquoted secret value. Bare `key=value` pairs stop at whitespace
/// or a delimiter; header-style values additionally may contain spaces.
fn bare_secret_value_end(input: &str, start: usize, header_like: bool) -> usize {
    let mut end = start;
    for (idx, ch) in input.get(start..).unwrap_or("").char_indices() {
        let stop = if header_like {
            ch == '\n' || ch == '\r' || matches!(ch, ',' | ';' | '"' | '\'' | '}' | ']' | ')')
        } else {
            ch.is_ascii_whitespace()
                || matches!(
                    ch,
                    ',' | ';' | '&' | '}' | ']' | ')' | '"' | '\'' | '<' | '>' | '#' | '`'
                )
        };
        if stop {
            break;
        }
        end = start + idx + ch.len_utf8();
    }
    end
}

/// Mask `password=...`, `token: ...`, `x-api-key: ...`, `Authorization: ...`
/// and JSON-like `"api_key":"..."` credential fields while leaving ordinary
/// prose untouched. An `Authorization: Bearer|Basic ...` header is already
/// handled by [`mask_auth_scheme`] and is kept in its existing masked form.
fn mask_key_value_secrets(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;
    let mut search_from = 0usize;

    while let Some((_key_start, key_end, key)) = find_next_secret_key(input, &lower, search_from) {
        let Some(separator) = secret_separator(input, key_end) else {
            search_from = key_end;
            continue;
        };
        let value_start = skip_inline_whitespace(input, separator + 1);
        let header_like = HEADER_SECRET_KEYS.contains(&key);

        let already_masked_scheme = header_like
            && input
                .get(value_start..)
                .map(|rest| {
                    let rest_lower = rest.to_ascii_lowercase();
                    rest_lower.starts_with("bearer ") || rest_lower.starts_with("basic ")
                })
                .unwrap_or(false);
        if already_masked_scheme {
            if let Some(prefix) = input.get(cursor..separator + 1) {
                result.push_str(prefix);
            }
            cursor = separator + 1;
            search_from = separator + 1;
            continue;
        }

        let (content_start, value_end, quote) = match input
            .get(value_start..)
            .and_then(|rest| rest.chars().next())
        {
            Some(quote @ ('"' | '\'')) => {
                let content_start = value_start + quote.len_utf8();
                match find_closing_quote(input, content_start, quote) {
                    Some(close) => (content_start, close, Some(quote)),
                    None => (value_start, secret_line_end(input, value_start), None),
                }
            }
            _ => (
                value_start,
                bare_secret_value_end(input, value_start, header_like),
                None,
            ),
        };

        if value_end <= content_start {
            // Empty value: nothing to hide, leave it untouched.
            if let Some(prefix) = input.get(cursor..separator + 1) {
                result.push_str(prefix);
            }
            cursor = separator + 1;
            search_from = separator + 1;
            continue;
        }

        if let Some(prefix) = input.get(cursor..content_start) {
            result.push_str(prefix);
        }
        result.push_str("***");
        if let Some(quote) = quote {
            if let Some(closing) = input.get(value_end..value_end + quote.len_utf8()) {
                result.push_str(closing);
            }
            cursor = value_end + quote.len_utf8();
        } else {
            cursor = value_end;
        }
        search_from = cursor;
    }

    if let Some(tail) = input.get(cursor..) {
        result.push_str(tail);
    }
    result
}

/// Mask URL userinfo (`scheme://user:pass@host`) down to `scheme://***@host`.
/// Only the authority component is considered, so `@` inside a path or query
/// string is never touched.
fn mask_url_userinfo(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;
    let mut search_from = 0usize;

    while let Some(rel) = lower.get(search_from..).and_then(|rest| rest.find("://")) {
        let scheme_separator = search_from + rel;
        let mut scheme_start = scheme_separator;
        while scheme_start > 0 {
            let previous = input.as_bytes().get(scheme_start - 1).copied();
            match previous {
                Some(byte)
                    if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.') =>
                {
                    scheme_start -= 1;
                }
                _ => break,
            }
        }
        let scheme_ok = scheme_start < scheme_separator
            && input
                .as_bytes()
                .get(scheme_start)
                .is_some_and(|byte| byte.is_ascii_alphabetic());
        let authority_start = scheme_separator + 3;
        if !scheme_ok || authority_start <= cursor {
            search_from = authority_start;
            continue;
        }

        let mut authority_end = authority_start;
        for (idx, ch) in input.get(authority_start..).unwrap_or("").char_indices() {
            let stop = ch.is_whitespace()
                || matches!(ch, '/' | '?' | '#' | '\\' | '"' | '\'' | '<' | '>' | '`');
            if stop {
                break;
            }
            authority_end = authority_start + idx + ch.len_utf8();
        }

        let authority = input.get(authority_start..authority_end).unwrap_or("");
        if let Some(at) = authority.rfind('@') {
            if let Some(prefix) = input.get(cursor..authority_start) {
                result.push_str(prefix);
            }
            result.push_str("***");
            cursor = authority_start + at;
        }
        search_from = authority_end.max(authority_start);
    }

    if let Some(tail) = input.get(cursor..) {
        result.push_str(tail);
    }
    result
}

fn mask_os_usernames(input: &str) -> String {
    let mut out = mask_path_segment(input, "\\Users\\");
    out = mask_path_segment(&out, "/Users/");
    out = mask_path_segment(&out, "/home/");
    out
}

fn mask_path_segment(input: &str, marker: &str) -> String {
    let lower_marker = marker.to_ascii_lowercase();
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(&lower_marker)) {
        let start = cursor + rel;
        let seg_start = start + marker.len();
        if let Some(before) = input.get(cursor..seg_start) {
            result.push_str(before);
        }
        let mut seg_end = seg_start;
        if let Some(rest) = input.get(seg_start..) {
            for (idx, ch) in rest.char_indices() {
                if matches!(ch, '\\' | '/' | '"' | '\'' | ' ' | '\t' | '\n' | '\r' | ',') {
                    seg_end = seg_start + idx;
                    break;
                }
                seg_end = seg_start + idx + ch.len_utf8();
            }
        }
        if seg_end > seg_start {
            result.push_str("***");
        }
        cursor = seg_end;
    }
    if let Some(tail) = input.get(cursor..) {
        result.push_str(tail);
    }
    result
}
