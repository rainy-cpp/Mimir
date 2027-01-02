//! Vertical feature slice for Sidebar Markdown Scratchpad (Phase 3.5).

pub mod commands;
pub mod repo;
pub mod service;

pub use repo::ScratchpadNote;
pub use service::{
    delete_scratchpad_note, list_scratchpad_notes, save_scratchpad_note, SaveScratchpadInput,
};
