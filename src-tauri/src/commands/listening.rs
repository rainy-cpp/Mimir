//! Material / dictation / overview IPC commands.

use std::path::PathBuf;
use std::time::Duration;

use tauri::State;

use crate::clock::now_ms;
use crate::core::DiffResult;
use crate::error::IntoCommandResult;
use crate::infra::combinators::run_blocking_timeout;
use crate::models::{
    LearningOverview, MaterialSummary, SentenceProgress, SentenceSegment, StudyHeatmap,
};
use crate::services::{learning_service, listening_service, material_service};
use crate::state::AppState;

const HEAVY_IO_TIMEOUT: Duration = Duration::from_secs(120);

#[tauri::command]
pub async fn import_listening_material(
    state: State<'_, AppState>,
    title: String,
    audio_path: String,
    srt_path: String,
) -> Result<String, String> {
    let db = state.db.clone();
    let materials_dir = state.materials_dir();
    let audio = PathBuf::from(audio_path);
    let srt = PathBuf::from(srt_path);
    let now = now_ms();
    run_blocking_timeout(HEAVY_IO_TIMEOUT, "import_listening_material", move || {
        material_service::import_material(&db, &materials_dir, &title, &audio, &srt, now)
    })
    .await
    .cmd()
}

#[tauri::command]
pub fn get_material_sentences(
    state: State<'_, AppState>,
    material_id: String,
) -> Result<Vec<SentenceSegment>, String> {
    material_service::get_sentences(&state.db, &material_id).cmd()
}

#[tauri::command]
pub fn list_materials(state: State<'_, AppState>) -> Result<Vec<MaterialSummary>, String> {
    material_service::list_materials(&state.db).cmd()
}

#[tauri::command]
pub async fn delete_material(
    state: State<'_, AppState>,
    material_id: String,
) -> Result<(), String> {
    let db = state.db.clone();
    let materials_dir = state.materials_dir();
    run_blocking_timeout(HEAVY_IO_TIMEOUT, "delete_material", move || {
        material_service::delete_material(&db, &materials_dir, &material_id)
    })
    .await
    .cmd()
}

#[tauri::command]
pub fn get_material_progress(
    state: State<'_, AppState>,
    material_id: String,
) -> Result<Vec<SentenceProgress>, String> {
    material_service::get_progress(&state.db, &material_id).cmd()
}

#[tauri::command]
pub fn get_learning_overview(state: State<'_, AppState>) -> Result<LearningOverview, String> {
    learning_service::overview(&state.db, now_ms()).cmd()
}

#[tauri::command]
pub fn get_study_heatmap(
    state: State<'_, AppState>,
    weeks: Option<u32>,
) -> Result<StudyHeatmap, String> {
    learning_service::heatmap(&state.db, weeks, now_ms()).cmd()
}

#[tauri::command]
pub fn evaluate_dictation(
    state: State<'_, AppState>,
    expected: String,
    actual: String,
    sentence_id: Option<String>,
) -> Result<DiffResult, String> {
    listening_service::evaluate_dictation(
        &state.db,
        &expected,
        &actual,
        sentence_id.as_deref(),
        now_ms(),
    )
    .cmd()
}
