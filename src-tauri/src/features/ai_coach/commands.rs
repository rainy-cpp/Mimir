//! AI Coach 2.0 analytics & drill-down IPC commands (Phase 3.8).

use mimir_core::analytics::LearningDiagnostics;
use mimir_core::analytics_models::MasteryAnalyticsReport;
use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::service::{
    drill_down_wrong_items, get_compact_copilot_context, get_learning_diagnostics,
    get_mastery_analytics, record_telemetry_event, CompactCopilotContext, WrongItemDrillDown,
};

#[tauri::command]
pub fn record_telemetry(
    state: State<'_, AppState>,
    event_type: String,
    module: String,
    topic_or_key: String,
    payload_json: Option<String>,
    duration_ms: Option<i64>,
    is_correct: Option<bool>,
) -> Result<String, String> {
    record_telemetry_event(
        &state.db,
        &event_type,
        &module,
        &topic_or_key,
        payload_json.as_deref(),
        duration_ms.unwrap_or(0),
        is_correct,
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn get_learning_diagnostics_cmd(
    state: State<'_, AppState>,
    days_window: Option<u32>,
) -> Result<LearningDiagnostics, String> {
    get_learning_diagnostics(&state.db, days_window.unwrap_or(30), now_ms()).cmd()
}

#[tauri::command]
pub fn get_mastery_analytics_cmd(
    state: State<'_, AppState>,
    days_window: Option<u32>,
) -> Result<MasteryAnalyticsReport, String> {
    get_mastery_analytics(&state.db, days_window.unwrap_or(30), now_ms()).cmd()
}

#[tauri::command]
pub fn get_copilot_profile_snapshot(
    state: State<'_, AppState>,
    days_window: Option<u32>,
) -> Result<CompactCopilotContext, String> {
    get_compact_copilot_context(&state.db, days_window.unwrap_or(30), now_ms()).cmd()
}

#[tauri::command]
pub fn drill_down_wrong_items_cmd(
    state: State<'_, AppState>,
    book_id: Option<String>,
    unit_label: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<WrongItemDrillDown>, String> {
    drill_down_wrong_items(
        &state.db,
        book_id.as_deref(),
        unit_label.as_deref(),
        limit.unwrap_or(20),
    )
    .cmd()
}
