//! Reading studio IPC commands (Phase 3.3).

use std::collections::HashMap;
use std::time::Duration;

use mimir_core::exam_grader::ExamGradeResult;
use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::infra::combinators::run_blocking_timeout;
use crate::state::AppState;

use super::repo::{ReadingAnnotation, ReadingPassageSummary};
use super::service::{
    delete_reading_annotation, export_reading_to_obsidian, get_obsidian_vault_dir,
    get_reading_passage_detail, list_reading_passages, save_obsidian_vault_dir,
    save_reading_annotation, submit_reading_attempt, ObsidianExportResult, ReadingPassageDetail,
    SaveAnnotationInput,
};

#[tauri::command]
pub fn list_reading_passages_cmd(
    state: State<'_, AppState>,
    book_id: Option<String>,
) -> Result<Vec<ReadingPassageSummary>, String> {
    list_reading_passages(&state.db, book_id.as_deref()).cmd()
}

#[tauri::command]
pub fn get_reading_passage(
    state: State<'_, AppState>,
    passage_id: String,
) -> Result<ReadingPassageDetail, String> {
    get_reading_passage_detail(&state.db, &passage_id).cmd()
}

#[tauri::command]
pub fn save_reading_annotation_cmd(
    state: State<'_, AppState>,
    input: SaveAnnotationInput,
) -> Result<ReadingAnnotation, String> {
    save_reading_annotation(&state.db, input, now_ms()).cmd()
}

#[tauri::command]
pub fn delete_reading_annotation_cmd(
    state: State<'_, AppState>,
    annotation_id: String,
) -> Result<bool, String> {
    delete_reading_annotation(&state.db, &annotation_id).cmd()
}

#[tauri::command]
pub fn submit_reading_attempt_cmd(
    state: State<'_, AppState>,
    passage_id: String,
    answers: HashMap<String, Vec<String>>,
    elapsed_sec: i64,
) -> Result<ExamGradeResult, String> {
    submit_reading_attempt(&state.db, &passage_id, &answers, elapsed_sec, now_ms()).cmd()
}

#[tauri::command]
pub fn get_obsidian_vault_dir_cmd(state: State<'_, AppState>) -> Result<Option<String>, String> {
    get_obsidian_vault_dir(&state.db).cmd()
}

#[tauri::command]
pub fn save_obsidian_vault_dir_cmd(
    state: State<'_, AppState>,
    dir: String,
) -> Result<String, String> {
    save_obsidian_vault_dir(&state.db, &dir).cmd()
}

#[tauri::command]
pub async fn export_reading_obsidian(
    state: State<'_, AppState>,
    passage_id: String,
    target_dir_override: Option<String>,
) -> Result<ObsidianExportResult, String> {
    let db = state.db.clone();
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(30),
        "export_reading_obsidian",
        move || export_reading_to_obsidian(&db, &passage_id, target_dir_override.as_deref(), now),
    )
    .await
    .cmd()
}
