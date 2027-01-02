//! Vertical feature slice for Review 2.0 (Phase 3.7).

pub mod commands;
pub mod service;

pub use crate::services::review_service::{
    add_mistake, add_review_item, delete_card, get_due_cards, list_cards, normalize_card_word,
    submit_rating,
};
pub use service::{list_filtered_review_cards, replay_card_state_from_logs};
