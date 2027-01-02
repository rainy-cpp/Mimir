//! Vertical feature slice for Mock Exam (Phase 3.6).

pub mod commands;
pub mod repo;
pub mod service;

pub use repo::{MockAnswerRecord, MockSessionRecord};
pub use service::{
    draft_writing_essay, enforce_mock_config, ensure_assistance_allowed, get_mock_session_detail,
    list_mock_sessions, recover_unfinished_mock_sessions, retry_pending_mock_writing_grading,
    save_mock_draft, start_mock_session, submit_mock_session_sync,
    submit_mock_session_with_async_writing, MockEndReason, MockExamConfig, MockObjectiveSubmission,
    MockRecoveryStatus, MockSubmitResult, MockWritingPayload,
};
