//! FSRS notebook and review IPC commands.

use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::models::ReviewCardDTO;
use crate::services::review_service;
use crate::state::AppState;

#[tauri::command]
pub fn add_mistake_to_fsrs(
    state: State<'_, AppState>,
    word: String,
    sentence_id: String,
    error_type: String,
) -> Result<String, String> {
    review_service::add_mistake(&state.db, &word, &sentence_id, &error_type, now_ms()).cmd()
}

#[tauri::command]
pub fn get_due_review_cards(
    state: State<'_, AppState>,
    limit: usize,
) -> Result<Vec<ReviewCardDTO>, String> {
    review_service::get_due_cards(&state.db, limit, now_ms()).cmd()
}

#[tauri::command]
pub fn submit_review_rating(
    state: State<'_, AppState>,
    card_id: String,
    rating: u8,
) -> Result<i64, String> {
    review_service::submit_rating(&state.db, &card_id, rating, now_ms()).cmd()
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn add_review_item(
    state: State<'_, AppState>,
    item_type: String,
    text: String,
    translation: Option<String>,
    note: Option<String>,
    context_sentence_text: Option<String>,
    source_audio_path: Option<String>,
) -> Result<String, String> {
    review_service::add_review_item(
        &state.db,
        &item_type,
        &text,
        translation.as_deref(),
        note.as_deref(),
        context_sentence_text.as_deref(),
        source_audio_path.as_deref(),
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn list_review_cards(
    state: State<'_, AppState>,
    item_type: Option<String>,
    due_only: bool,
    query: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<ReviewCardDTO>, String> {
    review_service::list_cards(
        &state.db,
        item_type.as_deref(),
        due_only,
        query.as_deref(),
        limit.unwrap_or(100),
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn delete_review_card(state: State<'_, AppState>, card_id: String) -> Result<bool, String> {
    review_service::delete_card(&state.db, &card_id).cmd()
}
