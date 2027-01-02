//! Mock exam IPC commands (Phase 3.6).

use serde::Serialize;
use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::repo::{MockAnswerRecord, MockSessionRecord};
use super::service::{
    get_mock_session_detail, list_mock_sessions, recover_unfinished_mock_sessions, save_mock_draft,
    start_mock_session, submit_mock_session_with_async_writing, MockEndReason, MockExamConfig,
    MockObjectiveSubmission, MockRecoveryStatus, MockSubmitResult, MockWritingPayload,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartMockResponse {
    pub session: MockSessionRecord,
    pub enforced_config: MockExamConfig,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MockSessionDetailResponse {
    pub session: MockSessionRecord,
    pub answers: Vec<MockAnswerRecord>,
}

#[tauri::command]
pub fn start_mock_exam(
    state: State<'_, AppState>,
    config: MockExamConfig,
) -> Result<StartMockResponse, String> {
    let (session, enforced_config) = start_mock_session(&state.db, config, now_ms()).cmd()?;
    Ok(StartMockResponse {
        session,
        enforced_config,
    })
}

#[tauri::command]
pub fn save_mock_exam_draft(
    state: State<'_, AppState>,
    session_id: String,
    objective_drafts: Vec<MockObjectiveSubmission>,
    draft_json: String,
) -> Result<bool, String> {
    save_mock_draft(
        &state.db,
        &session_id,
        &objective_drafts,
        &draft_json,
        now_ms(),
    )
    .cmd()
}

#[tauri::command]
pub fn recover_mock_exams(state: State<'_, AppState>) -> Result<Vec<MockRecoveryStatus>, String> {
    recover_unfinished_mock_sessions(&state.db, now_ms()).cmd()
}

#[tauri::command]
pub fn submit_mock_exam(
    state: State<'_, AppState>,
    session_id: String,
    end_reason: MockEndReason,
    objective_items: Vec<MockObjectiveSubmission>,
    writing_essay: Option<MockWritingPayload>,
) -> Result<MockSubmitResult, String> {
    submit_mock_session_with_async_writing(
        &state.db,
        &session_id,
        end_reason,
        &objective_items,
        writing_essay,
        now_ms(),
        true,
    )
    .cmd()
}

#[tauri::command]
pub fn list_mock_exams(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<MockSessionRecord>, String> {
    list_mock_sessions(&state.db, limit.unwrap_or(50)).cmd()
}

#[tauri::command]
pub fn get_mock_exam_detail(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<MockSessionDetailResponse, String> {
    let (session, answers) = get_mock_session_detail(&state.db, &session_id).cmd()?;
    Ok(MockSessionDetailResponse { session, answers })
}
