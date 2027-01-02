//! Scratchpad IPC commands (Phase 3.5).

use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::repo::ScratchpadNote;
use super::service::{
    delete_scratchpad_note, list_scratchpad_notes, save_scratchpad_note, SaveScratchpadInput,
};

#[tauri::command]
pub fn save_scratchpad_note_cmd(
    state: State<'_, AppState>,
    input: SaveScratchpadInput,
) -> Result<ScratchpadNote, String> {
    save_scratchpad_note(&state.db, input, now_ms()).cmd()
}

#[tauri::command]
pub fn list_scratchpad_notes_cmd(
    state: State<'_, AppState>,
    scope_type: Option<String>,
    scope_ref_id: Option<String>,
) -> Result<Vec<ScratchpadNote>, String> {
    list_scratchpad_notes(&state.db, scope_type.as_deref(), scope_ref_id.as_deref()).cmd()
}

#[tauri::command]
pub fn delete_scratchpad_note_cmd(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    delete_scratchpad_note(&state.db, &id).cmd()
}
