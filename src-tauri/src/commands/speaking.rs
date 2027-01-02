//! Speaking & pronunciation IPC commands (v1.5.0).
//!
//! Thin Tauri boundary over [`speaking_service`] and the speaking repositories:
//! validate/forward arguments, convert results with `.cmd()` into the stable
//! `CODE: message` strings expected by the UI. All heavy lifting (ASR,
//! pronunciation scoring, SSE streaming, TTS queue, persistence) lives in the
//! service / repository layers.
//!
//! Command names (registered by the lead in `lib.rs`):
//! `transcribe_audio_offline`, `send_free_talk_stream`,
//! `evaluate_pronunciation_offline`, `list_local_models`, `import_local_model`,
//! `unload_all_models`, `download_speech_model`, `list_speaking_sessions`,
//! `get_speaking_session`, `delete_speaking_session`, `add_speaking_mistake`.

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, State};

use crate::clock::now_ms;
use crate::db::repo_speaking as speaking_repo;
use crate::error::{AppError, IntoCommandResult};
use crate::infra::combinators::run_blocking_timeout;
use crate::models::{
    AsrResult, LocalModelStatus, PronunciationReport, SpeakingSession, SpeakingSessionDetail,
    SpeakingStreamReply, SpeechMetrics,
};
use crate::services::model_manager::{
    OPUS_EN_ZH_MODEL_ID, OPUS_ZH_EN_MODEL_ID, SYNTAX_MODEL_ID, WHISPER_MODEL_ID,
};
use crate::services::speaking_service;
use crate::state::AppState;

/// Default number of sessions returned when the caller does not pass `limit`.
const DEFAULT_SESSION_LIST_LIMIT: u32 = 30;

// ---------------------------------------------------------------------------
// Offline speech: ASR + pronunciation
// ---------------------------------------------------------------------------

/// Transcribe a recorded WAV with the shared offline ASR engine (Dialogue slot).
#[tauri::command]
pub async fn transcribe_audio_offline(
    state: State<'_, AppState>,
    wav_bytes: Vec<u8>,
) -> Result<AsrResult, String> {
    speaking_service::transcribe_audio(&state, wav_bytes)
        .await
        .cmd()
}

/// Score a read-aloud recording against the target text (Pronunciation slot).
#[tauri::command]
pub async fn evaluate_pronunciation_offline(
    state: State<'_, AppState>,
    target_text: String,
    wav_bytes: Vec<u8>,
) -> Result<PronunciationReport, String> {
    speaking_service::evaluate_pronunciation(&state, &target_text, wav_bytes)
        .await
        .cmd()
}

// ---------------------------------------------------------------------------
// Free talk / IELTS mock: SSE streaming reply + sentence TTS events
// ---------------------------------------------------------------------------

/// Persist the user turn, stream the coach reply sentence by sentence over
/// `speaking://sentence_ready`, and return the full assistant reply.
///
/// Tauri maps the frontend's camelCase payload (`sessionId`, `userText`,
/// `audioPath`) onto these snake_case parameters.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn send_free_talk_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    user_text: String,
    role: String,
    mode: Option<String>,
    topic: Option<String>,
    metrics: Option<SpeechMetrics>,
    audio_path: Option<String>,
) -> Result<SpeakingStreamReply, String> {
    speaking_service::send_free_talk_stream(
        &app,
        &state,
        &session_id,
        &user_text,
        &role,
        mode.as_deref(),
        topic.as_deref(),
        metrics,
        audio_path.as_deref(),
    )
    .await
    .cmd()
}

// ---------------------------------------------------------------------------
// Offline model management
// ---------------------------------------------------------------------------

/// List every known local model slot with its installation / active state.
#[tauri::command]
pub fn list_local_models(state: State<'_, AppState>) -> Result<Vec<LocalModelStatus>, String> {
    state.models.list_models(&state.db).cmd()
}

/// Import an already-downloaded model directory into the app model store.
#[tauri::command]
pub async fn import_local_model(
    state: State<'_, AppState>,
    category: String,
    source_dir: String,
) -> Result<LocalModelStatus, String> {
    let models = Arc::clone(&state.models);
    let db = state.db.clone();
    let now = now_ms();
    run_blocking_timeout(Duration::from_secs(180), "import_local_model", move || {
        models.import_model(&db, &category, &source_dir, now)
    })
    .await
    .cmd()
}

/// Unload whichever inference engine is currently resident in memory.
#[tauri::command]
pub fn unload_all_models(state: State<'_, AppState>) -> Result<(), String> {
    state.models.unload_all();
    state.translator.unload();
    Ok(())
}

/// Download (and install) a recommended offline model (`asr-whisper-tiny-en`,
/// `syntax-ud-en`, `opus-mt-en-zh`, or `opus-mt-zh-en`).
#[tauri::command]
pub async fn download_speech_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: Option<String>,
    task_id: Option<String>,
) -> Result<LocalModelStatus, String> {
    let target_id = model_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(WHISPER_MODEL_ID)
        .to_string();
    let is_supported = matches!(
        target_id.as_str(),
        WHISPER_MODEL_ID | SYNTAX_MODEL_ID | OPUS_EN_ZH_MODEL_ID | OPUS_ZH_EN_MODEL_ID
    );
    if !is_supported {
        return Err(AppError::validation(format!(
            "不支持的模型 `{target_id}`，仅支持一键下载 {WHISPER_MODEL_ID}、{SYNTAX_MODEL_ID}、{OPUS_EN_ZH_MODEL_ID} 或 {OPUS_ZH_EN_MODEL_ID}"
        ))
        .into_user_message());
    }

    let task_id = task_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| format!("model_download:{target_id}"));
    let task_guard = state.tasks.register(task_id.clone());
    let cancel = task_guard.token();
    let progress_app = app.clone();
    let progress_task_id = task_id.clone();
    let emit_fn = move |mut progress: crate::models::SpeakingModelProgress| {
        progress.task_id = Some(progress_task_id.clone());
        progress.session_id = Some(progress_task_id.clone());
        if let Err(err) = progress_app.emit("speaking://model_download_progress", progress) {
            log::warn!("发送模型下载进度事件失败：{err}");
        }
    };
    let result = if target_id == SYNTAX_MODEL_ID {
        state
            .models
            .download_syntax_model_cancellable(&state.db, &emit_fn, &cancel)
            .await
    } else if target_id == OPUS_EN_ZH_MODEL_ID || target_id == OPUS_ZH_EN_MODEL_ID {
        state
            .models
            .download_opus_model_cancellable(&state.db, &target_id, &emit_fn, &cancel)
            .await
    } else {
        state
            .models
            .download_whisper_model_cancellable(&state.db, &emit_fn, &cancel)
            .await
    };
    drop(task_guard);
    result.cmd()
}

/// Delete an installed local model directory and its SQLite record.
#[tauri::command]
pub fn delete_local_model(state: State<'_, AppState>, model_id: String) -> Result<(), String> {
    if model_id.trim() == OPUS_EN_ZH_MODEL_ID || model_id.trim() == OPUS_ZH_EN_MODEL_ID {
        state.translator.unload();
    }
    state.models.delete_model(&state.db, &model_id).cmd()
}

/// Download a model archive (`.tar.bz2`) or syntax ONNX file (`.onnx`) from a
/// GitHub / HTTPS URL and import it atomically into the local `models/` store.
#[tauri::command]
pub async fn download_model_from_url(
    app: AppHandle,
    state: State<'_, AppState>,
    category: String,
    url: String,
    task_id: Option<String>,
) -> Result<LocalModelStatus, String> {
    let category_key = category.trim().to_ascii_lowercase();
    let task_id = task_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| format!("model_download_url:{category_key}"));
    let task_guard = state.tasks.register(task_id.clone());
    let cancel = task_guard.token();
    let progress_app = app.clone();
    let progress_task_id = task_id.clone();
    let result = state
        .models
        .download_model_from_url_cancellable(
            &state.db,
            &category_key,
            &url,
            &move |mut progress| {
                progress.task_id = Some(progress_task_id.clone());
                progress.session_id = Some(progress_task_id.clone());
                if let Err(err) = progress_app.emit("speaking://model_download_progress", progress)
                {
                    log::warn!("发送模型下载进度事件失败：{err}");
                }
            },
            &cancel,
        )
        .await;
    drop(task_guard);
    result.cmd()
}

// ---------------------------------------------------------------------------
// Speaking sessions
// ---------------------------------------------------------------------------

/// List recent speaking sessions, newest first.
#[tauri::command]
pub fn list_speaking_sessions(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<SpeakingSession>, String> {
    let limit = limit.unwrap_or(DEFAULT_SESSION_LIST_LIMIT);
    state
        .db
        .with_read(|conn| speaking_repo::list_speaking_sessions(conn, limit))
        .cmd()
}

/// Return one session together with its turns in playback order.
#[tauri::command]
pub fn get_speaking_session(
    state: State<'_, AppState>,
    id: String,
) -> Result<SpeakingSessionDetail, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(AppError::validation("会话 ID 不能为空").into_user_message());
    }
    state
        .db
        .with_read(|conn| {
            let Some(session) = speaking_repo::get_speaking_session(conn, &id)? else {
                return Err(AppError::not_found(format!("口语会话 `{id}` 不存在")));
            };
            let turns = speaking_repo::list_speaking_turns(conn, &id)?;
            Ok(SpeakingSessionDetail { session, turns })
        })
        .cmd()
}

/// Delete a session; its turns are removed by the foreign-key cascade.
/// Returns `false` when the id did not exist.
#[tauri::command]
pub fn delete_speaking_session(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    state
        .db
        .with_conn(|conn| speaking_repo::delete_speaking_session(conn, &id))
        .cmd()
}

// ---------------------------------------------------------------------------
// Speaking mistake → FSRS
// ---------------------------------------------------------------------------

/// Add a speaking weakness / expression / pronunciation item to the shared
/// FSRS review queue (`module_type = 'speaking'`). Idempotent; returns the card id.
#[tauri::command]
pub fn add_speaking_mistake(
    state: State<'_, AppState>,
    word: String,
    error_type: Option<String>,
) -> Result<String, String> {
    speaking_service::add_speaking_mistake(&state, &word, error_type.as_deref()).cmd()
}
