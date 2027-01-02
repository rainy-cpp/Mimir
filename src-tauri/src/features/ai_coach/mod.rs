//! Vertical feature slice for AI Coach & Learning Analytics (Phase 3.8).

pub mod commands;
pub mod service;

pub use crate::services::ai_coach_service::{build_snapshot, query_coach};
pub use service::{
    drill_down_wrong_items, get_compact_copilot_context, get_learning_diagnostics,
    record_telemetry_event, CompactCopilotContext, WrongItemDrillDown,
};
