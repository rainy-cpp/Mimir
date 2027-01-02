//! Tauri IPC commands for「句式分析」.

use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::repo::AnalyzedSentenceDTO;
use super::service::{
    add_and_analyze_sentence as add_and_analyze_svc, delete_sentence, engine_status,
    list_sentences, reanalyze_sentence as reanalyze_svc, AddAnalyzeSentencePayload,
    ListAnalyzedQuery, SyntaxEngineStatus,
};

#[tauri::command]
pub async fn add_and_analyze_sentence(
    state: State<'_, AppState>,
    payload: AddAnalyzeSentencePayload,
) -> Result<AnalyzedSentenceDTO, String> {
    add_and_analyze_svc(
        &state.db,
        &state.models_dir(),
        &state.resources_dir,
        payload,
        now_ms(),
    )
    .await
    .cmd()
}

#[tauri::command]
pub fn list_analyzed_sentences(
    state: State<'_, AppState>,
    query: Option<ListAnalyzedQuery>,
) -> Result<Vec<AnalyzedSentenceDTO>, String> {
    list_sentences(&state.db, &query.unwrap_or_default()).cmd()
}

#[tauri::command]
pub async fn reanalyze_sentence(
    state: State<'_, AppState>,
    id: i64,
    prefer_engine: Option<String>,
) -> Result<AnalyzedSentenceDTO, String> {
    reanalyze_svc(
        &state.db,
        &state.models_dir(),
        &state.resources_dir,
        id,
        prefer_engine.as_deref(),
        now_ms(),
    )
    .await
    .cmd()
}

#[tauri::command]
pub fn delete_analyzed_sentence(state: State<'_, AppState>, id: i64) -> Result<bool, String> {
    delete_sentence(&state.db, id, now_ms()).cmd()
}

#[tauri::command]
pub fn get_syntax_engine_status(state: State<'_, AppState>) -> Result<SyntaxEngineStatus, String> {
    engine_status(&state.db, &state.models_dir()).cmd()
}
