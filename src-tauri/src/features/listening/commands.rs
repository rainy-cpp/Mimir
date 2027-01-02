//! Listening 2.0 IPC commands (Phase 3.2).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mimir_core::exam_grader::ExamGradeResult;
use tauri::{AppHandle, Emitter, State};

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::infra::combinators::run_blocking_timeout;
use crate::services::asr::build_default_vad;
use crate::services::model_manager::EngineKind;
use crate::state::AppState;

use super::raw_audio::{
    confirm_raw_audio_draft, transcribe_raw_audio_to_draft, RawAudioDraft, RawAudioProgress,
};
use super::repo::IntensiveQueueItem;
use super::service::{
    complete_intensive_item, get_intensive_queue, grade_listening_questions,
    mark_sentence_for_intensive, synthesize_tts_transcript_sentence, CompleteIntensiveResult,
    TtsTranscriptPlaybackResult,
};

const EVENT_RAW_AUDIO_PROGRESS: &str = "listening://raw_audio_progress";

#[tauri::command]
pub fn mark_listening_intensive(
    state: State<'_, AppState>,
    material_id: String,
    current_time_ms: i64,
    index_nudge: Option<i32>,
) -> Result<IntensiveQueueItem, String> {
    mark_sentence_for_intensive(
        &state.db,
        &material_id,
        current_time_ms,
        index_nudge.unwrap_or(0),
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn list_listening_intensive_queue(
    state: State<'_, AppState>,
    material_id: String,
) -> Result<Vec<IntensiveQueueItem>, String> {
    get_intensive_queue(&state.db, &material_id).cmd()
}

#[tauri::command]
pub fn complete_listening_intensive(
    state: State<'_, AppState>,
    queue_id: String,
    attempts: u32,
    revealed_answer: bool,
    auto_enqueue_fsrs: Option<bool>,
) -> Result<CompleteIntensiveResult, String> {
    complete_intensive_item(
        &state.db,
        &queue_id,
        attempts,
        revealed_answer,
        auto_enqueue_fsrs.unwrap_or(true),
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn grade_listening_material(
    state: State<'_, AppState>,
    material_id: String,
    answers: HashMap<String, Vec<String>>,
) -> Result<ExamGradeResult, String> {
    grade_listening_questions(&state.db, &material_id, &answers).cmd()
}

#[tauri::command]
pub async fn play_tts_transcript_sentence(
    state: State<'_, AppState>,
    material_id: String,
    sentence_index: usize,
    speed: f32,
) -> Result<TtsTranscriptPlaybackResult, String> {
    synthesize_tts_transcript_sentence(&state, &material_id, sentence_index, speed)
        .await
        .cmd()
}

#[tauri::command]
pub async fn transcribe_raw_audio_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
    title: String,
    audio_path: String,
) -> Result<RawAudioDraft, String> {
    let task_guard = state.tasks.register(task_id.clone());
    let token = task_guard.token();

    let (engine, _in_flight) = state
        .models
        .ensure_asr_engine_async(&state.db, EngineKind::Dialogue)
        .await
        .cmd()?;
    let models_dir = state.models.models_dir().to_path_buf();
    let path = PathBuf::from(audio_path);
    let app_for_emit = app.clone();
    let tid = task_id.clone();

    let res = run_blocking_timeout(
        Duration::from_secs(600),
        "transcribe_raw_audio_draft",
        move || {
            let vad = build_default_vad(&models_dir);
            let progress_cb = move |progress: RawAudioProgress| {
                let _ = app_for_emit.emit(EVENT_RAW_AUDIO_PROGRESS, progress);
            };
            transcribe_raw_audio_to_draft(
                &tid,
                &title,
                &path,
                vad.as_ref(),
                &Arc::clone(&engine),
                &token,
                &progress_cb,
            )
        },
    )
    .await;
    drop(task_guard);
    res.cmd()
}

#[tauri::command]
pub async fn confirm_raw_audio_import(
    state: State<'_, AppState>,
    draft: RawAudioDraft,
    book_id: Option<String>,
    unit_label: Option<String>,
) -> Result<String, String> {
    let db = state.db.clone();
    let materials_dir = state.materials_dir();
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(120),
        "confirm_raw_audio_import",
        move || {
            confirm_raw_audio_draft(
                &db,
                &materials_dir,
                &draft,
                book_id.as_deref(),
                unit_label.as_deref(),
                now,
            )
        },
    )
    .await
    .cmd()
}
