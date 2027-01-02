//! Writing & local GEC IPC commands (v1.3).
//!
//! Thin Tauri boundary: validate/forward arguments, call the service or repo,
//! and convert errors into `Result<T, String>` with the stable `CODE: message`
//! convention. Argument names are snake_case here; Tauri maps the frontend's
//! camelCase payload keys (`filePath`, `mode`, `topic`, …) automatically.

use std::path::PathBuf;
use std::time::Duration;

use tauri::State;

use crate::clock::now_ms;
use crate::core::file_parser::parse_essay_file as parse_essay_file_text;
use crate::core::local_gec::check_local_gec_text;
use crate::db::repo_writing::{delete_material, list_materials};
use crate::error::{AppError, IntoCommandResult};
use crate::infra::combinators::run_blocking_timeout;
use crate::models::{GuidedLetter, LocalGecResult, WritingMaterial};
use crate::services::{guided_writing_service, writing_service};
use crate::state::AppState;

const GEC_CMD_TIMEOUT: Duration = Duration::from_secs(35);
const IO_CMD_TIMEOUT: Duration = Duration::from_secs(60);

/// Offline millisecond-level spelling/grammar pre-check (`harper-core`).
#[tauri::command]
pub async fn check_local_gec(text: String) -> Result<LocalGecResult, String> {
    run_blocking_timeout(GEC_CMD_TIMEOUT, "check_local_gec", move || {
        check_local_gec_text(&text).map_err(AppError::Message)
    })
    .await
    .cmd()
}

/// Import topic/imitation materials from a `.json`/`.csv` file; returns the
/// number of rows imported.
#[tauri::command]
pub async fn import_writing_materials(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<usize, String> {
    let db = state.db.clone();
    let now = now_ms();
    run_blocking_timeout(IO_CMD_TIMEOUT, "import_writing_materials", move || {
        writing_service::import_writing_materials(&db, &file_path, now)
    })
    .await
    .cmd()
}

/// List writing materials, optionally filtered by `mode` and `topic`.
#[tauri::command]
pub fn list_writing_materials(
    state: State<'_, AppState>,
    mode: Option<String>,
    topic: Option<String>,
) -> Result<Vec<WritingMaterial>, String> {
    state
        .db
        .with_read(|conn| list_materials(conn, mode.as_deref(), topic.as_deref()))
        .cmd()
}

/// Extract plain text from an uploaded `.txt` / `.md` / `.docx` essay file.
#[tauri::command]
pub async fn parse_essay_file(file_path: String) -> Result<String, String> {
    let path = PathBuf::from(file_path);
    run_blocking_timeout(IO_CMD_TIMEOUT, "parse_essay_file", move || {
        parse_essay_file_text(&path)
    })
    .await
    .cmd()
}

/// Delete one writing material by id; returns whether a row was removed.
#[tauri::command]
pub fn delete_writing_material(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    state.db.with_conn(|conn| delete_material(conn, &id)).cmd()
}

/// AI-guided short letter (小作文 · 书信类): the user's topic + letter type →
/// 5–7 Chinese sentence prompts with pattern/keyword hints and reference
/// sentences. Requires a default LLM profile; does not write to the database.
#[tauri::command]
pub async fn generate_guided_letter(
    state: State<'_, AppState>,
    topic: String,
    letter_type: Option<String>,
) -> Result<GuidedLetter, String> {
    guided_writing_service::generate_guided_letter(&state.db, &topic, letter_type.as_deref())
        .await
        .cmd()
}
