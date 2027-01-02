//! LLM profile configuration, writing AI grading and AI coach IPC commands
//! (v1.3).
//!
//! Thin Tauri boundary: snake_case Rust parameters map automatically from the
//! frontend's camelCase payloads (`materialId` → `material_id`, `userText` →
//! `user_text`, `sourceFile` → `source_file`, `errorType` → `error_type`,
//! `req` stays `req`). Errors are converted with `.cmd()` into the stable
//! `CODE: message` strings expected by the UI.

use tauri::State;

use crate::clock::now_ms;
use crate::db::repo_llm::{delete_profile, list_profiles, upsert_profile};
use crate::error::IntoCommandResult;
use crate::models::{
    CoachQueryRequest, CoachQueryResponse, EssayAiFeedback, LlmProfile, SentenceAiFeedback,
    WritingMaterial,
};
use crate::services::{ai_coach_service, writing_service};
use crate::state::AppState;

#[tauri::command]
pub fn list_llm_profiles(state: State<'_, AppState>) -> Result<Vec<LlmProfile>, String> {
    state.db.with_read(list_profiles).cmd()
}

#[tauri::command]
pub fn save_llm_profile(state: State<'_, AppState>, profile: LlmProfile) -> Result<String, String> {
    state
        .db
        .with_conn(|conn| upsert_profile(conn, &profile, now_ms()))
        .cmd()
}

#[tauri::command]
pub fn delete_llm_profile(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    state.db.with_conn(|conn| delete_profile(conn, &id)).cmd()
}

/// Free-essay AI grading: local GEC pre-check → LLM four-dimension feedback →
/// atomic submission/weakness persistence.
#[tauri::command]
pub async fn grade_essay_with_ai(
    state: State<'_, AppState>,
    title: String,
    content: String,
    source_file: Option<String>,
) -> Result<EssayAiFeedback, String> {
    writing_service::grade_essay(
        &state.db,
        &title,
        &content,
        source_file.as_deref(),
        now_ms(),
    )
    .await
    .cmd()
}

/// Single-sentence AI coaching with the material's context.
#[tauri::command]
pub async fn grade_sentence_with_ai(
    state: State<'_, AppState>,
    material_id: String,
    user_text: String,
) -> Result<SentenceAiFeedback, String> {
    writing_service::grade_sentence(&state.db, &material_id, &user_text, now_ms())
        .await
        .cmd()
}

/// Generate topic-based drills with the LLM and import them into the material
/// library; returns the newly created materials.
#[tauri::command]
pub async fn generate_topic_drills(
    state: State<'_, AppState>,
    topic: String,
    count: usize,
) -> Result<Vec<WritingMaterial>, String> {
    writing_service::generate_drills(&state.db, &topic, count, now_ms())
        .await
        .cmd()
}

/// Add a writing mistake to the shared FSRS queue (`module_type='writing'`).
#[tauri::command]
pub fn add_writing_mistake(
    state: State<'_, AppState>,
    word: String,
    error_type: String,
) -> Result<String, String> {
    writing_service::add_writing_mistake(&state.db, &word, &error_type, now_ms()).cmd()
}

/// Unified AI CLI coach entry: slash commands + natural-language chat, always
/// grounded in the local learning snapshot (deterministic offline fallbacks
/// when no LLM profile is configured).
#[tauri::command]
pub async fn query_ai_coach(
    state: State<'_, AppState>,
    req: CoachQueryRequest,
) -> Result<CoachQueryResponse, String> {
    crate::features::mock::service::ensure_assistance_allowed(&state.db, "Copilot").cmd()?;
    ai_coach_service::query_coach(&state.db, &req, now_ms())
        .await
        .cmd()
}
