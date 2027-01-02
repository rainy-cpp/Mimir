//! Vertical feature slice for Developer Mode & Diagnostics (Phase 3.9).

pub mod commands;
pub mod service;

pub use service::{
    build_ipc_trace_entry, export_sanitized_diagnostic_bundle, run_dev_diagnostics,
    DevDiagnosticsReport, IPC_TRACE_ARGS_MAX_CHARS, IPC_TRACE_CODE_MAX_CHARS,
    IPC_TRACE_COMMAND_MAX_CHARS,
};
