//! Vocabulary notebook & dual-mode study IPC commands.

use std::sync::Arc;
use std::time::Duration;

use mimir_core::vocab_passage_parser::HighlightSyntax;
use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::infra::combinators::run_blocking_timeout;
use crate::state::AppState;

use super::repo::{VocabPassageSummary, VocabWord};
use super::service::{
    build_dictation_queue, delete_passage, delete_vocab, get_passage_detail,
    get_word_tts_audio_with_cancel, import_vocab_passages as import_vocab_passages_svc,
    list_passages, list_vocab, save_vocab_word, seed_builtin_ielts_vocab_passages,
    submit_dictation, toggle_target_mastered, DictationCard, DictationSource,
    DictationSubmitResult, ImportReport, SaveVocabInput, SaveVocabResult, SubmitDictationPayload,
    VocabPassageDetail,
};

// ---------------------------------------------------------------------------
// Existing Vocab Notebook Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn save_vocab_word_cmd(
    state: State<'_, AppState>,
    input: SaveVocabInput,
) -> Result<SaveVocabResult, String> {
    save_vocab_word(&state.db, input, now_ms()).cmd()
}

#[tauri::command]
pub fn list_vocab_words_cmd(
    state: State<'_, AppState>,
    query: Option<String>,
    source_module: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<VocabWord>, String> {
    list_vocab(
        &state.db,
        query.as_deref(),
        source_module.as_deref(),
        limit.unwrap_or(200),
    )
    .cmd()
}

#[tauri::command]
pub fn delete_vocab_word_cmd(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    delete_vocab(&state.db, &id).cmd()
}

// ---------------------------------------------------------------------------
// Dual-Mode Vocabulary Study Commands (Context Reading + Anki Dictation)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn import_vocab_passages(
    state: State<'_, AppState>,
    paths: Vec<String>,
    syntax: Option<HighlightSyntax>,
) -> Result<ImportReport, String> {
    let db = state.db.clone();
    let dict = Arc::clone(&state.dict);
    let mode = syntax.unwrap_or(HighlightSyntax::DoubleEquals);
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(120),
        "import_vocab_passages",
        move || import_vocab_passages_svc(&db, &dict, &paths, mode, now),
    )
    .await
    .cmd()
}

#[tauri::command]
pub async fn import_builtin_ielts_vocab_chapters(
    state: State<'_, AppState>,
) -> Result<ImportReport, String> {
    let db = state.db.clone();
    let dict = Arc::clone(&state.dict);
    let resources_dir = state.resources_dir.clone();
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(120),
        "import_builtin_ielts_vocab_chapters",
        move || seed_builtin_ielts_vocab_passages(&db, &dict, &resources_dir, now, true),
    )
    .await
    .cmd()
}

#[tauri::command]
pub fn list_vocab_passages(
    state: State<'_, AppState>,
    chapter: Option<String>,
) -> Result<Vec<VocabPassageSummary>, String> {
    list_passages(&state.db, chapter.as_deref()).cmd()
}

#[tauri::command]
pub fn get_vocab_passage_detail(
    state: State<'_, AppState>,
    passage_id: i64,
) -> Result<VocabPassageDetail, String> {
    get_passage_detail(&state.db, passage_id).cmd()
}

#[tauri::command]
pub fn toggle_passage_target_mastered(
    state: State<'_, AppState>,
    target_id: i64,
    mastered: bool,
) -> Result<(), String> {
    toggle_target_mastered(&state.db, target_id, mastered).cmd()
}

#[tauri::command]
pub fn delete_vocab_passage(state: State<'_, AppState>, passage_id: i64) -> Result<bool, String> {
    delete_passage(&state.db, passage_id).cmd()
}

#[tauri::command]
pub fn build_vocab_dictation_queue(
    state: State<'_, AppState>,
    source: DictationSource,
) -> Result<Vec<DictationCard>, String> {
    build_dictation_queue(&state.db, source, now_ms()).cmd()
}

#[tauri::command]
pub fn submit_vocab_dictation(
    state: State<'_, AppState>,
    payload: SubmitDictationPayload,
) -> Result<DictationSubmitResult, String> {
    submit_dictation(&state.db, payload, now_ms()).cmd()
}

#[tauri::command]
pub async fn get_word_tts_audio(
    state: State<'_, AppState>,
    word: String,
    accent: Option<String>,
    task_id: Option<String>,
) -> Result<String, String> {
    get_word_tts_audio_with_cancel(
        &state.db,
        &state.tts,
        &state.tasks,
        &word,
        accent.as_deref(),
        task_id.as_deref(),
    )
    .await
    .cmd()
}
