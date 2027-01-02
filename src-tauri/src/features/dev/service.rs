//! AI-Agent oriented Developer Mode diagnostics & sanitized export (Phase 3.9).
//!
//! Strictly read-only: NEVER exposes API keys, WebDAV passwords, or OS user
//! names — every diagnostic bundle passes through the [`sanitize_secret`]
//! firewall.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::core::local_gec::is_worker_loaded;
use crate::db::repo_llm::find_default_profile;
use crate::db::repo_materials::count_materials;
use crate::error::AppResult;
use crate::infra::dev_trace::{sanitize_secret, DevTraceEntry, ErrorDiagnostic};
use crate::services::tts::cache::cache_size_bytes;
use crate::state::AppState;

/// Maximum number of characters kept for the IPC command name in a trace entry.
pub const IPC_TRACE_COMMAND_MAX_CHARS: usize = 128;
/// Maximum number of characters kept for the sanitized arguments preview.
pub const IPC_TRACE_ARGS_MAX_CHARS: usize = 512;
/// Maximum number of characters kept for a trace status/error code.
pub const IPC_TRACE_CODE_MAX_CHARS: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevDiagnosticsReport {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub sqlite_user_version: u32,
    pub wal_size_bytes: u64,
    pub tts_cache_bytes: u64,
    pub books_count: i64,
    pub materials_count: i64,
    pub reading_passages_count: i64,
    pub vocab_words_count: i64,
    pub llm_configured: bool,
    pub llm_model_name: Option<String>,
    pub asr_engine_loaded: bool,
    pub asr_active_kind: Option<String>,
    pub asr_in_flight: usize,
    pub harper_gec_loaded: bool,
    pub active_task_count: usize,
    pub active_task_ids: Vec<String>,
    pub recent_traces: Vec<DevTraceEntry>,
}

fn count_table(conn: &Connection, sql: &str) -> AppResult<i64> {
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

fn ipc_error_category(code: &str) -> &'static str {
    if code.starts_with("CFG_") {
        "CONFIG"
    } else if code.starts_with("ASSET_") {
        "ASSET"
    } else if code.starts_with("EXT_") {
        "EXTERNAL"
    } else if code.starts_with("BUG_") {
        "BUG"
    } else {
        "UNKNOWN"
    }
}

fn ipc_error_hint(code: &str) -> &'static str {
    match ipc_error_category(code) {
        "CONFIG" => "请检查设置页中的模型、目录或同步配置后重试",
        "ASSET" => "请检查本地书本、音频或离线模型文件是否完整",
        "EXTERNAL" => "请检查网络连接、代理设置或外部服务状态后重试",
        "BUG" => "请在开发者模式复制诊断包并反馈排查",
        _ => "请在开发者模式复制诊断包查看详情后重试",
    }
}

/// Build a fully sanitized [`DevTraceEntry`] for one finished IPC invocation.
///
/// This is the single production path used by the `record_ipc_trace` command
/// and by the security/runtime tests, so the exact same sanitization, field
/// limits, status-code and diagnostic rules are exercised everywhere.
///
/// * `command` is trimmed, sanitized and capped at
///   [`IPC_TRACE_COMMAND_MAX_CHARS`] characters (empty names become `unknown`).
/// * On success `status_code` is `OK` and no diagnostic is attached.
/// * On failure `status_code` falls back to `ERROR`, and the diagnostic carries
///   the semantic category (`CONFIG`/`ASSET`/`EXTERNAL`/`BUG`/`UNKNOWN`), a
///   short Chinese remediation hint and the sanitized error message as `cause`.
/// * `sanitized_args` is run through the secret firewall before being capped at
///   [`IPC_TRACE_ARGS_MAX_CHARS`] characters, so a secret can never be cut into
///   a half-masked prefix that survives truncation.
pub fn build_ipc_trace_entry(
    timestamp_ms: i64,
    command: &str,
    elapsed_ms: u64,
    ok: bool,
    error_code: Option<&str>,
    error_message: Option<&str>,
    sanitized_args: Option<&str>,
) -> DevTraceEntry {
    let clean_command = {
        let sanitized = sanitize_secret(command.trim());
        let truncated = truncate_chars(&sanitized, IPC_TRACE_COMMAND_MAX_CHARS);
        if truncated.is_empty() {
            "unknown".to_string()
        } else {
            truncated
        }
    };
    let args = sanitized_args
        .map(sanitize_secret)
        .map(|value| truncate_chars(&value, IPC_TRACE_ARGS_MAX_CHARS))
        .unwrap_or_default();

    let (status_code, diagnostic) = if ok {
        ("OK".to_string(), None)
    } else {
        let code = error_code
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(sanitize_secret)
            .map(|value| truncate_chars(&value, IPC_TRACE_CODE_MAX_CHARS))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "ERROR".to_string());
        let cause = error_message
            .map(|message| sanitize_secret(message.trim()))
            .unwrap_or_default();
        let diagnostic = ErrorDiagnostic {
            code: code.clone(),
            category: ipc_error_category(&code).to_string(),
            command: clean_command.clone(),
            source_loc: "ipc".to_string(),
            cause,
            hint: ipc_error_hint(&code).to_string(),
        };
        (code, Some(diagnostic))
    };

    DevTraceEntry {
        timestamp_ms,
        command: clean_command,
        elapsed_ms,
        ok,
        status_code,
        sanitized_args: args,
        diagnostic,
    }
}

/// Run a read-only system health check (never leaks secrets or mutates state).
pub fn run_dev_diagnostics(state: &AppState) -> AppResult<DevDiagnosticsReport> {
    let user_version = state.db.user_version()?;
    let wal_size_bytes = state.db.wal_size_bytes();
    let tts_cache_bytes = cache_size_bytes(&state.tts_cache_dir);

    let (books_count, materials_count, reading_count, vocab_count, llm_configured, llm_model_name) =
        state.db.with_read(|conn| {
            let books = count_table(conn, "SELECT COUNT(*) FROM books")?;
            let materials = count_materials(conn)?;
            let reading = count_table(conn, "SELECT COUNT(*) FROM reading_passages")?;
            let vocab = count_table(
                conn,
                "SELECT COUNT(*) FROM vocab_words WHERE deleted_at IS NULL",
            )?;
            let llm = find_default_profile(conn)?;
            let (configured, model_name) = match llm {
                Some(p) => (true, Some(sanitize_secret(&p.model_name))),
                None => (false, None),
            };
            Ok((books, materials, reading, vocab, configured, model_name))
        })?;

    let active_kind = state.models.active_kind();

    Ok(DevDiagnosticsReport {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        sqlite_user_version: user_version,
        wal_size_bytes,
        tts_cache_bytes,
        books_count,
        materials_count,
        reading_passages_count: reading_count,
        vocab_words_count: vocab_count,
        llm_configured,
        llm_model_name,
        asr_engine_loaded: active_kind.is_some(),
        asr_active_kind: active_kind.map(|k| k.as_str().to_string()),
        asr_in_flight: state.models.in_flight_count(),
        harper_gec_loaded: is_worker_loaded(),
        active_task_count: state.tasks.active_count(),
        active_task_ids: state.tasks.active_task_ids(),
        recent_traces: state.dev_trace.snapshot(),
    })
}

/// Render a 100% sanitized "Copy for AI" JSON diagnostic payload.
pub fn export_sanitized_diagnostic_bundle(state: &AppState) -> AppResult<String> {
    let report = run_dev_diagnostics(state)?;
    let raw = serde_json::to_string_pretty(&report)?;
    Ok(sanitize_secret(&raw))
}
