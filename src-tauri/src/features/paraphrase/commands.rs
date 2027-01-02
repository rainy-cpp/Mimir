//! Tauri IPC commands for Paraphrase Vault.

use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::repo::ParaphrasePair;
use super::service::{
    delete_paraphrase_pair, list_paraphrase_pairs, save_paraphrase_pair, SaveParaphraseInput,
    SaveParaphraseResult,
};

#[tauri::command]
pub fn save_paraphrase_pair_cmd(
    state: State<'_, AppState>,
    input: SaveParaphraseInput,
) -> Result<SaveParaphraseResult, String> {
    save_paraphrase_pair(&state.db, input, now_ms()).cmd()
}

#[tauri::command]
pub fn list_paraphrase_pairs_cmd(
    state: State<'_, AppState>,
    query: Option<String>,
    passage_id: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<ParaphrasePair>, String> {
    list_paraphrase_pairs(
        &state.db,
        query.as_deref(),
        passage_id.as_deref(),
        limit.unwrap_or(100),
    )
    .cmd()
}

#[tauri::command]
pub fn delete_paraphrase_pair_cmd(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    delete_paraphrase_pair(&state.db, &id, now_ms()).cmd()
}
