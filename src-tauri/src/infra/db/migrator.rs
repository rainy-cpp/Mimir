//! SQLite `PRAGMA user_version` incremental schema migrator (Phase 0.2).
//!
//! Upgrade contract:
//! 1. Read `PRAGMA user_version`.
//! 2. If `user_version == 0` and legacy v1.6.0 tables already exist, reconcile
//!    baseline tables/columns idempotently and bump `user_version = 1`.
//! 3. Before executing any migration `v > current_version` on a file-backed DB,
//!    create a backup `<db_path>.v{current}.bak`.
//! 4. Run **all** pending migrations inside one SQLite transaction, advancing
//!    `PRAGMA user_version` after each step. Any SQL/post-hook error rolls the
//!    whole upgrade back (including earlier pending steps) while preserving the
//!    `.bak` backup file.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::infra::error::{AppError, AppResult};

/// Current latest SQLite schema version for Mimir 2.0.
pub const LATEST_SCHEMA_VERSION: u32 = 8;

const SQL_001_BASELINE: &str = include_str!("migrations/001_baseline.sql");
const SQL_002_MIMIR_2_0: &str = include_str!("migrations/002_mimir_2_0.sql");
const SQL_003_BOOK_BANK_EXTENSIONS: &str = include_str!("migrations/003_book_bank_extensions.sql");
const SQL_004_VOCAB_DUAL_MODE: &str = include_str!("migrations/004_vocab_dual_mode.sql");
const SQL_005_SENTENCE_PRACTICE_AND_ANALYSIS: &str =
    include_str!("migrations/005_sentence_practice_and_analysis.sql");
const SQL_006_LAN_SYNC_METADATA: &str = include_str!("migrations/006_lan_sync_metadata.sql");
const SQL_007_TRANSLATION_CACHE: &str = include_str!("migrations/007_translation_cache.sql");
const SQL_008_PARAPHRASE_VAULT: &str = include_str!("migrations/008_paraphrase_vault.sql");

/// Declarative migration step (also reusable by tests to inject faulty SQL).
pub struct MigrationStep<'a> {
    pub version: u32,
    pub name: &'a str,
    pub sql: &'a str,
    pub post_hook: Option<fn(&Connection) -> AppResult<()>>,
}

/// Read `PRAGMA user_version` from a connection.
pub fn read_user_version(conn: &Connection) -> AppResult<u32> {
    let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(version)
}

fn table_exists(conn: &Connection, table: &str) -> AppResult<bool> {
    let found: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .ok();
    Ok(found.is_some())
}

fn ensure_column(conn: &Connection, table: &str, column: &str, alter_sql: &str) -> AppResult<()> {
    let pragma = match table {
        "fsrs_cards" => "PRAGMA table_info(fsrs_cards)",
        "materials" => "PRAGMA table_info(materials)",
        "writing_materials" => "PRAGMA table_info(writing_materials)",
        "reading_questions" => "PRAGMA table_info(reading_questions)",
        "vocab_words" => "PRAGMA table_info(vocab_words)",
        "scratchpad_notes" => "PRAGMA table_info(scratchpad_notes)",
        "reading_annotations" => "PRAGMA table_info(reading_annotations)",
        other => {
            return Err(AppError::bug(
                "BUG_MIGRATION_FAILED",
                format!("迁移尝试检查未知表 `{other}`"),
                "请检查迁移白名单配置",
            ));
        }
    };
    let mut stmt = conn.prepare(pragma)?;
    let existing: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !existing
        .iter()
        .any(|name| name.eq_ignore_ascii_case(column))
    {
        conn.execute_batch(alter_sql)?;
    }
    Ok(())
}

/// Reconcile pre-v1.6 `fsrs_cards` columns and index on baseline (v1).
fn reconcile_v1_fsrs_columns(conn: &Connection) -> AppResult<()> {
    let additions: [(&str, &str); 5] = [
        (
            "item_type",
            "ALTER TABLE fsrs_cards ADD COLUMN item_type TEXT NOT NULL DEFAULT 'word'",
        ),
        (
            "context_sentence_text",
            "ALTER TABLE fsrs_cards ADD COLUMN context_sentence_text TEXT",
        ),
        (
            "translation",
            "ALTER TABLE fsrs_cards ADD COLUMN translation TEXT",
        ),
        ("note", "ALTER TABLE fsrs_cards ADD COLUMN note TEXT"),
        (
            "source_audio_path",
            "ALTER TABLE fsrs_cards ADD COLUMN source_audio_path TEXT",
        ),
    ];
    for (col, ddl) in additions {
        ensure_column(conn, "fsrs_cards", col, ddl)?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_fsrs_item_type ON fsrs_cards(item_type, due_at);",
    )?;
    Ok(())
}

/// Add Mimir 2.0 additive columns to legacy v1.6.0 tables (v2).
fn apply_v2_additive_columns(conn: &Connection) -> AppResult<()> {
    let material_cols: [(&str, &str); 5] = [
        ("book_id", "ALTER TABLE materials ADD COLUMN book_id TEXT"),
        (
            "unit_label",
            "ALTER TABLE materials ADD COLUMN unit_label TEXT",
        ),
        (
            "audio_source",
            "ALTER TABLE materials ADD COLUMN audio_source TEXT NOT NULL DEFAULT 'local_audio_srt'",
        ),
        (
            "transcript_json",
            "ALTER TABLE materials ADD COLUMN transcript_json TEXT",
        ),
        (
            "questions_json",
            "ALTER TABLE materials ADD COLUMN questions_json TEXT",
        ),
    ];
    for (col, ddl) in material_cols {
        ensure_column(conn, "materials", col, ddl)?;
    }

    let writing_cols: [(&str, &str); 2] = [
        (
            "book_id",
            "ALTER TABLE writing_materials ADD COLUMN book_id TEXT",
        ),
        (
            "unit_label",
            "ALTER TABLE writing_materials ADD COLUMN unit_label TEXT",
        ),
    ];
    for (col, ddl) in writing_cols {
        ensure_column(conn, "writing_materials", col, ddl)?;
    }

    let fsrs_cols: [(&str, &str); 3] = [
        ("book_id", "ALTER TABLE fsrs_cards ADD COLUMN book_id TEXT"),
        (
            "unit_label",
            "ALTER TABLE fsrs_cards ADD COLUMN unit_label TEXT",
        ),
        (
            "meta_json",
            "ALTER TABLE fsrs_cards ADD COLUMN meta_json TEXT",
        ),
    ];
    for (col, ddl) in fsrs_cols {
        ensure_column(conn, "fsrs_cards", col, ddl)?;
    }

    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_materials_book ON materials(book_id, unit_label);
         CREATE INDEX IF NOT EXISTS idx_writing_materials_book ON writing_materials(book_id, unit_label);
         CREATE INDEX IF NOT EXISTS idx_fsrs_book ON fsrs_cards(book_id, module_type, due_at);",
    )?;
    Ok(())
}

/// Add IELTS reading question metadata columns (v3).
fn apply_v3_reading_question_columns(conn: &Connection) -> AppResult<()> {
    let rq_cols: [(&str, &str); 3] = [
        (
            "question_number",
            "ALTER TABLE reading_questions ADD COLUMN question_number INTEGER",
        ),
        (
            "instruction_md",
            "ALTER TABLE reading_questions ADD COLUMN instruction_md TEXT",
        ),
        (
            "evidence_paragraph",
            "ALTER TABLE reading_questions ADD COLUMN evidence_paragraph TEXT",
        ),
    ];
    for (col, ddl) in rq_cols {
        ensure_column(conn, "reading_questions", col, ddl)?;
    }
    Ok(())
}

/// Add soft-delete columns (`deleted_at`) for LAN sync LWW tombstones (v6).
fn apply_v6_lan_sync_columns(conn: &Connection) -> AppResult<()> {
    ensure_column(
        conn,
        "vocab_words",
        "deleted_at",
        "ALTER TABLE vocab_words ADD COLUMN deleted_at INTEGER",
    )?;
    ensure_column(
        conn,
        "scratchpad_notes",
        "deleted_at",
        "ALTER TABLE scratchpad_notes ADD COLUMN deleted_at INTEGER",
    )?;
    ensure_column(
        conn,
        "reading_annotations",
        "deleted_at",
        "ALTER TABLE reading_annotations ADD COLUMN deleted_at INTEGER",
    )?;
    Ok(())
}

/// Built-in ordered schema migrations.
pub fn builtin_migrations() -> Vec<MigrationStep<'static>> {
    vec![
        MigrationStep {
            version: 1,
            name: "001_baseline",
            sql: SQL_001_BASELINE,
            post_hook: Some(reconcile_v1_fsrs_columns),
        },
        MigrationStep {
            version: 2,
            name: "002_mimir_2_0",
            sql: SQL_002_MIMIR_2_0,
            post_hook: Some(apply_v2_additive_columns),
        },
        MigrationStep {
            version: 3,
            name: "003_book_bank_extensions",
            sql: SQL_003_BOOK_BANK_EXTENSIONS,
            post_hook: Some(apply_v3_reading_question_columns),
        },
        MigrationStep {
            version: 4,
            name: "004_vocab_dual_mode",
            sql: SQL_004_VOCAB_DUAL_MODE,
            post_hook: None,
        },
        MigrationStep {
            version: 5,
            name: "005_sentence_practice_and_analysis",
            sql: SQL_005_SENTENCE_PRACTICE_AND_ANALYSIS,
            post_hook: None,
        },
        MigrationStep {
            version: 6,
            name: "006_lan_sync_metadata",
            sql: SQL_006_LAN_SYNC_METADATA,
            post_hook: Some(apply_v6_lan_sync_columns),
        },
        MigrationStep {
            version: 7,
            name: "007_translation_cache",
            sql: SQL_007_TRANSLATION_CACHE,
            post_hook: None,
        },
        MigrationStep {
            version: 8,
            name: "008_paraphrase_vault",
            sql: SQL_008_PARAPHRASE_VAULT,
            post_hook: None,
        },
    ]
}

/// Compute the deterministic backup path `<db>.v{old}.bak`.
pub fn backup_path_for(db_path: &Path, old_version: u32) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(format!(".v{old_version}.bak"));
    PathBuf::from(os)
}

/// Run all built-in migrations on `conn`. When `db_path` is `Some`, a pre-upgrade
/// backup is written to `<db_path>.v{old}.bak` before upgrading an existing DB.
pub fn run_migrations(conn: &mut Connection, db_path: Option<&Path>) -> AppResult<u32> {
    let steps = builtin_migrations();
    run_migration_steps(conn, db_path, &steps)
}

/// Run an explicit list of ordered [`MigrationStep`]s on `conn`.
pub fn run_migration_steps(
    conn: &mut Connection,
    db_path: Option<&Path>,
    steps: &[MigrationStep<'_>],
) -> AppResult<u32> {
    let current = read_user_version(conn)?;
    let had_legacy_tables = current == 0 && table_exists(conn, "materials")?;
    let max_target = steps.iter().map(|s| s.version).max().unwrap_or(0);

    if current > max_target {
        return Err(AppError::cfg(
            "CFG_DB_VERSION_TOO_NEW",
            format!(
                "本地数据库版本（v{current}）高于当前应用支持的版本（v{max_target}），请升级 Mimir"
            ),
            "请下载最新版 Mimir 后重新打开该数据目录",
        ));
    }

    // Back up an existing file-backed database whenever higher-version scripts
    // are about to run (either a legacy v0 DB with existing tables or an older vN DB).
    let needs_upgrade = steps.iter().any(|step| step.version > current);
    if needs_upgrade && (current > 0 || had_legacy_tables) {
        if let Some(path) = db_path {
            if path.is_file() {
                let bak = backup_path_for(path, current);
                // Flush WAL frames into the main DB file before copying backup.
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                fs::copy(path, &bak).map_err(|err| {
                    AppError::bug(
                        "BUG_MIGRATION_BACKUP_FAILED",
                        format!("数据库升级前备份失败（{}）：{err}", bak.display()),
                        "请检查磁盘剩余空间和目录写入权限",
                    )
                })?;
                log::info!("数据库迁移前已自动备份：{}", bak.display());
            }
        }
    }

    // Run every pending step in ONE transaction. Legacy v1.6.0 databases at
    // user_version=0 (existing baseline tables) simply re-run the idempotent
    // 001 baseline first, then all newer steps, inside this same transaction.
    // If any later step fails, the earlier pending steps roll back too and the
    // database stays at its original version.
    let pending: Vec<&MigrationStep<'_>> =
        steps.iter().filter(|step| step.version > current).collect();
    if pending.is_empty() {
        return Ok(current);
    }

    let tx = conn.transaction().map_err(|err| {
        AppError::bug(
            "BUG_MIGRATION_FAILED",
            format!("开启迁移事务失败：{err}"),
            "迁移已中止，原始备份文件已保留",
        )
    })?;
    let mut final_version = current;
    for step in &pending {
        if let Err(err) = tx.execute_batch(step.sql) {
            return Err(AppError::bug(
                "BUG_MIGRATION_FAILED",
                format!(
                    "执行迁移脚本 `{}`（v{}）失败：{err}",
                    step.name, step.version
                ),
                "事务已完整回滚且保留了 .bak 备份",
            ));
        }
        if let Some(hook) = step.post_hook {
            hook(&tx).map_err(|err| {
                AppError::bug(
                    "BUG_MIGRATION_FAILED",
                    format!(
                        "执行迁移后置步骤 `{}`（v{}）失败：{}",
                        step.name, step.version, err
                    ),
                    "事务已完整回滚且保留了 .bak 备份",
                )
            })?;
        }
        tx.pragma_update(None, "user_version", step.version)
            .map_err(|err| {
                AppError::bug(
                    "BUG_MIGRATION_FAILED",
                    format!("更新 user_version={} 失败：{err}", step.version),
                    "事务已回滚且保留了 .bak 备份",
                )
            })?;
        final_version = step.version;
    }
    tx.commit().map_err(|err| {
        AppError::bug(
            "BUG_MIGRATION_FAILED",
            format!("提交迁移事务（目标 v{final_version}）失败：{err}"),
            "请检查磁盘空间后重试",
        )
    })?;
    if let Some(last) = pending.last() {
        log::info!(
            "数据库迁移完成：v{current} -> v{final_version}（{} 个脚本，单事务提交）",
            pending.len()
        );
        log::debug!("最后执行的迁移脚本：{}", last.name);
    }

    Ok(final_version)
}
