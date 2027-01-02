//! Vertical feature slice for Books & Markdown pack import (Phase 3.1).

pub mod commands;
pub mod repo;
pub mod service;

pub use repo::BookSummary;
pub use service::{
    delete_book, import_book_folder, list_all_books, parse_and_validate_book_folder,
    BookDryRunReport,
};
