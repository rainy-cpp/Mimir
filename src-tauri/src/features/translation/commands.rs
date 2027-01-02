//! Tauri IPC commands for unified translation (`translate_text`,
//! `get_translation_status`, `save_translation_mode`, `clear_translation_cache`).

use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::service;
use super::{TranslationDirection, TranslationResult, TranslationSettingsStatus};

#[tauri::command]
pub async fn translate_text(
    state: State<'_, AppState>,
    text: String,
    direction: Option<String>,
) -> Result<TranslationResult, String> {
    crate::features::mock::service::ensure_assistance_allowed(&state.db, "划句翻译").cmd()?;
    let dir = TranslationDirection::parse_loose(direction.as_deref().unwrap_or("en_to_zh"));
    service::translate_text(&state.db, &state.translator, &text, dir, now_ms())
        .await
        .cmd()
}

#[tauri::command]
pub fn get_translation_status(
    state: State<'_, AppState>,
) -> Result<TranslationSettingsStatus, String> {
    service::get_translation_status(&state.db, &state.translator).cmd()
}

#[tauri::command]
pub fn save_translation_mode(state: State<'_, AppState>, mode: String) -> Result<String, String> {
    service::save_translation_mode(&state.db, &mode).cmd()
}

#[tauri::command]
pub fn clear_translation_cache(state: State<'_, AppState>) -> Result<usize, String> {
    service::clear_cache(&state.db).cmd()
}
