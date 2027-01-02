//! Developer mode & task cancellation IPC commands (Phase 1.2 + Phase 3.9).

use std::path::Path;

use tauri::{AppHandle, Manager, State};

use crate::error::{AppError, IntoCommandResult};
use crate::infra::dev_trace::DevTraceEntry;
use crate::state::AppState;

use super::service::{
    build_ipc_trace_entry, export_sanitized_diagnostic_bundle, run_dev_diagnostics,
    DevDiagnosticsReport,
};

fn open_dir_in_file_manager(dir: &Path) -> Result<String, AppError> {
    std::fs::create_dir_all(dir)?;
    #[cfg(target_os = "windows")]
    let spawn_res = std::process::Command::new("explorer").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let spawn_res = std::process::Command::new("open").arg(dir).spawn();
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let spawn_res = std::process::Command::new("xdg-open").arg(dir).spawn();

    spawn_res.map_err(|err| {
        AppError::bug(
            "BUG_OPEN_DIR_FAILED",
            format!("无法打开目录（{}）：{err}", dir.display()),
            "请检查系统文件管理器权限后重试",
        )
    })?;
    Ok(dir.to_string_lossy().into_owned())
}

/// Open the local application data directory (`%APPDATA%/...`) in the OS file manager.
#[tauri::command]
pub fn open_data_dir_cmd(state: State<'_, AppState>) -> Result<String, String> {
    open_dir_in_file_manager(&state.data_dir).cmd()
}

/// Open the local application logs directory in the OS file manager.
#[tauri::command]
pub fn open_logs_dir_cmd(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let dir = app
        .path()
        .app_log_dir()
        .unwrap_or_else(|_| state.data_dir.join("logs"));
    open_dir_in_file_manager(&dir).cmd()
}

/// Unified cancellation entry point for any registered long-running task.
#[tauri::command]
pub fn cancel_task(state: State<'_, AppState>, task_id: String) -> bool {
    state.tasks.cancel(task_id.trim())
}

#[tauri::command]
pub fn run_dev_diagnostics_cmd(state: State<'_, AppState>) -> Result<DevDiagnosticsReport, String> {
    run_dev_diagnostics(&state).cmd()
}

#[tauri::command]
pub fn export_dev_diagnostic_bundle(state: State<'_, AppState>) -> Result<String, String> {
    export_sanitized_diagnostic_bundle(&state).cmd()
}

#[tauri::command]
pub fn get_dev_traces(state: State<'_, AppState>) -> Vec<DevTraceEntry> {
    state.dev_trace.snapshot()
}

#[tauri::command]
pub fn clear_dev_traces(state: State<'_, AppState>) {
    state.dev_trace.clear();
}

/// Record one finished IPC invocation in the developer-mode ring buffer.
///
/// The frontend calls this as `record_ipc_trace` with camelCase arguments:
/// `command`, `elapsedMs`, `ok`, `errorCode`, `errorMessage`, `sanitizedArgs`.
/// All fields are scrubbed through the secret firewall here and again inside
/// [`crate::infra::dev_trace::DevTraceBuffer::record`] before being stored.
#[tauri::command]
pub fn record_ipc_trace(
    state: State<'_, AppState>,
    command: String,
    elapsed_ms: u64,
    ok: bool,
    error_code: Option<String>,
    error_message: Option<String>,
    sanitized_args: Option<String>,
) -> bool {
    let entry = build_ipc_trace_entry(
        crate::clock::now_ms(),
        &command,
        elapsed_ms,
        ok,
        error_code.as_deref(),
        error_message.as_deref(),
        sanitized_args.as_deref(),
    );
    state.dev_trace.record(entry);
    true
}
