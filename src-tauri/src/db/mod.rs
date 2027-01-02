//! SQLite persistence layer.
//!
//! `Database` now lives in [`crate::infra::db`] with WAL read/write separation,
//! `PRAGMA user_version` migrations and 4 MB per-connection cache caps, and is
//! re-exported here for full compatibility with existing repositories.

pub mod repo_activity;
pub mod repo_dictation;
pub mod repo_fsrs;
pub mod repo_llm;
pub mod repo_materials;
pub mod repo_settings;
pub mod repo_speaking;
pub mod repo_sync;
pub mod repo_voice;
pub mod repo_writing;

pub use crate::infra::db::migrator::{
    backup_path_for, builtin_migrations, read_user_version, run_migration_steps, run_migrations,
    MigrationStep, LATEST_SCHEMA_VERSION,
};
pub use crate::infra::db::query::{query_list, query_one, FromRow};
pub use crate::infra::db::Database;
