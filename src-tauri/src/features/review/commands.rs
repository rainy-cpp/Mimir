//! Review 2.0 & Study Planner IPC commands.

use mimir_core::fsrs_engine::FsrsCard;
use mimir_core::planner_engine::{CatchupStrategy, DailyPlan, StudyPreferences, VelocityProfile};
use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::models::ReviewCardDTO;
use crate::state::AppState;

use super::service::{
    apply_catchup_rescue_only, generate_daily_study_plan, get_study_preferences,
    list_filtered_review_cards, mark_card_known, record_velocity_sample,
    replay_card_state_from_logs, save_study_preferences,
};

#[tauri::command]
pub fn list_review_cards_by_scope(
    state: State<'_, AppState>,
    book_id: Option<String>,
    module_type: Option<String>,
    item_type: Option<String>,
    due_only: Option<bool>,
    limit: Option<usize>,
) -> Result<Vec<ReviewCardDTO>, String> {
    list_filtered_review_cards(
        &state.db,
        book_id.as_deref(),
        module_type.as_deref(),
        item_type.as_deref(),
        due_only.unwrap_or(false),
        now_ms(),
        limit.unwrap_or(100),
    )
    .cmd()
}

#[tauri::command]
pub fn replay_fsrs_card(state: State<'_, AppState>, card_id: String) -> Result<FsrsCard, String> {
    replay_card_state_from_logs(&state.db, &card_id).cmd()
}

#[tauri::command]
pub fn get_study_preferences_cmd(state: State<'_, AppState>) -> Result<StudyPreferences, String> {
    get_study_preferences(&state.db).cmd()
}

#[tauri::command]
pub fn save_study_preferences_cmd(
    state: State<'_, AppState>,
    preferences: StudyPreferences,
) -> Result<StudyPreferences, String> {
    save_study_preferences(&state.db, &preferences, now_ms()).cmd()
}

#[tauri::command]
pub fn generate_daily_study_plan_cmd(
    state: State<'_, AppState>,
    budget_override_min: Option<u16>,
    exam_date_ms: Option<i64>,
    catchup_strategy: Option<CatchupStrategy>,
) -> Result<DailyPlan, String> {
    generate_daily_study_plan(
        &state.db,
        budget_override_min,
        exam_date_ms,
        catchup_strategy,
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn apply_catchup_rescue_only_cmd(state: State<'_, AppState>) -> Result<usize, String> {
    apply_catchup_rescue_only(&state.db, now_ms()).cmd()
}

#[tauri::command]
pub fn mark_review_card_known_cmd(
    state: State<'_, AppState>,
    card_id: String,
) -> Result<i64, String> {
    mark_card_known(&state.db, &card_id, now_ms()).cmd()
}

#[tauri::command]
pub fn record_study_velocity_cmd(
    state: State<'_, AppState>,
    kind: String,
    actual_value: f64,
) -> Result<VelocityProfile, String> {
    record_velocity_sample(&state.db, &kind, actual_value).cmd()
}
