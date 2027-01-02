//! Books IPC commands (Phase 3.1 + Question Bank detail).

use std::path::PathBuf;
use std::time::Duration;

use tauri::State;

use crate::clock::now_ms;
use crate::error::IntoCommandResult;
use crate::infra::combinators::run_blocking_timeout;
use crate::state::AppState;

use super::repo::{BookDetail, BookSummary};
use super::service::{
    delete_book as delete_book_svc, get_book_detail_svc,
    import_book_folder as import_book_folder_svc, list_all_books, parse_and_validate_book_folder,
    BookDryRunReport,
};

#[tauri::command]
pub async fn validate_book_pack(folder_path: String) -> Result<BookDryRunReport, String> {
    let path = PathBuf::from(folder_path);
    run_blocking_timeout(Duration::from_secs(60), "validate_book_pack", move || {
        let (_, report) = parse_and_validate_book_folder(&path);
        Ok(report)
    })
    .await
    .cmd()
}

#[tauri::command]
pub async fn import_book_pack(
    state: State<'_, AppState>,
    folder_path: String,
) -> Result<BookSummary, String> {
    let db = state.db.clone();
    let books_dir = state.books_dir();
    let materials_dir = state.materials_dir();
    let path = PathBuf::from(folder_path);
    let now = now_ms();
    run_blocking_timeout(Duration::from_secs(180), "import_book_pack", move || {
        import_book_folder_svc(&db, &books_dir, &materials_dir, &path, now)
    })
    .await
    .cmd()
}

#[tauri::command]
pub fn list_books(state: State<'_, AppState>) -> Result<Vec<BookSummary>, String> {
    list_all_books(&state.db).cmd()
}

#[tauri::command]
pub fn get_book_detail(state: State<'_, AppState>, book_id: String) -> Result<BookDetail, String> {
    get_book_detail_svc(&state.db, &book_id).cmd()
}

#[tauri::command]
pub async fn delete_book(state: State<'_, AppState>, book_id: String) -> Result<bool, String> {
    let db = state.db.clone();
    let books_dir = state.books_dir();
    let materials_dir = state.materials_dir();
    run_blocking_timeout(Duration::from_secs(60), "delete_book", move || {
        delete_book_svc(&db, &books_dir, &materials_dir, &book_id)
    })
    .await
    .cmd()
}
