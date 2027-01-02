//! One-shot CLI helper to import a Markdown Question Bank folder into a Mimir data directory.
//!
//! Usage: `cargo run --bin import_book -- <data_dir> <book_folder>`

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use mimir_lib::bootstrap::{migrate_legacy_data_if_needed, MIMIR_DB_FILENAME};
use mimir_lib::clock::now_ms;
use mimir_lib::db::Database;
use mimir_lib::features::books::service::import_book_folder;

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(data_dir_arg) = args.next() else {
        eprintln!("Usage: import_book <data_dir> <book_folder>");
        return ExitCode::FAILURE;
    };
    let Some(book_folder_arg) = args.next() else {
        eprintln!("Usage: import_book <data_dir> <book_folder>");
        return ExitCode::FAILURE;
    };

    let data_dir = PathBuf::from(data_dir_arg);
    let book_folder = PathBuf::from(book_folder_arg);

    if let Err(err) = migrate_legacy_data_if_needed(&data_dir) {
        eprintln!("Legacy DB migration failed: {err}");
        return ExitCode::FAILURE;
    }

    let db_path = data_dir.join(MIMIR_DB_FILENAME);
    let db = match Database::open(&db_path) {
        Ok(db) => db,
        Err(err) => {
            eprintln!("Failed to open {}: {err}", db_path.display());
            return ExitCode::FAILURE;
        }
    };

    let books_dir = data_dir.join("books");
    let materials_dir = data_dir.join("materials");
    match import_book_folder(&db, &books_dir, &materials_dir, &book_folder, now_ms()) {
        Ok(summary) => {
            db.checkpoint_and_shrink();
            println!(
                "Imported book `{}` (id={}): listening={}, reading={}, writing={}, speaking={}",
                summary.title,
                summary.id,
                summary.listening_count,
                summary.reading_count,
                summary.writing_count,
                summary.speaking_count
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Book import failed: {err}");
            ExitCode::FAILURE
        }
    }
}
