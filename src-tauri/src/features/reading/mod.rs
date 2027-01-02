//! Vertical feature slice for Reading Studio + Obsidian Export (Phase 3.3).

pub mod commands;
pub mod repo;
pub mod service;

pub use repo::{
    ReadingAnnotation, ReadingAttempt, ReadingPassage, ReadingPassageSummary, ReadingQuestion,
};
pub use service::{
    delete_reading_annotation, export_reading_to_obsidian, get_obsidian_vault_dir,
    get_reading_passage_detail, list_reading_passages, save_obsidian_vault_dir,
    save_reading_annotation, submit_reading_attempt, ObsidianExportResult, ReadingPassageDetail,
    SaveAnnotationInput, KEY_OBSIDIAN_VAULT_DIR,
};
