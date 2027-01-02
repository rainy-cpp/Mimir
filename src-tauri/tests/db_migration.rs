//! Integration tests for SQLite `PRAGMA user_version` migrations, backup
//! creation, rollback on SQL failure, legacy `ielts-lite.db` migration, and WAL
//! concurrent readers + single writer (Phase 4, Dimension 3).

use std::thread;

use mimir_lib::bootstrap::{migrate_legacy_data_if_needed, LEGACY_DB_FILENAME, MIMIR_DB_FILENAME};
use mimir_lib::db::{
    backup_path_for, read_user_version, run_migration_steps, Database, MigrationStep,
    LATEST_SCHEMA_VERSION,
};
use rusqlite::{params, Connection};
use uuid::Uuid;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mimir_db_mig_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn v1_6_0_legacy_db_upgrades_losslessly_with_bak_file() {
    let dir = temp_dir("upgrade");
    let db_path = dir.join("mimir.db");

    // 1. Simulate a v1.6.0 database at PRAGMA user_version = 0 with user data.
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(include_str!("../src/db/schema.sql"))
            .unwrap();
        assert_eq!(read_user_version(&conn).unwrap(), 0);
        conn.execute(
            "INSERT INTO materials (id, module_type, title, audio_path, total_sentences, created_at)
             VALUES ('mat_legacy_1', 'listening', 'Cambridge 17 T1', '/tmp/a.mp3', 1, 1000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sentences (id, material_id, seq_index, start_ms, end_ms, content)
             VALUES ('sent_legacy_1', 'mat_legacy_1', 0, 0, 2000, 'Legacy sentence kept.')",
            [],
        )
        .unwrap();
    }

    // 2. Open through Mimir 2.0 Database::open -> runs migrator.
    let db = Database::open(&db_path).unwrap();
    assert_eq!(db.user_version().unwrap(), LATEST_SCHEMA_VERSION);

    // Backup `<db>.v0.bak` must exist.
    let bak = backup_path_for(&db_path, 0);
    assert!(bak.is_file(), "expected backup file at {}", bak.display());

    // Legacy data must be 100% intact AND new Mimir 2.0 tables must be queryable.
    db.with_read(|conn| {
        let title: String = conn.query_row(
            "SELECT title FROM materials WHERE id = 'mat_legacy_1'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(title, "Cambridge 17 T1");

        let audio_source: String = conn.query_row(
            "SELECT audio_source FROM materials WHERE id = 'mat_legacy_1'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(audio_source, "local_audio_srt");

        let books_cnt: i64 = conn.query_row("SELECT COUNT(*) FROM books", [], |r| r.get(0))?;
        assert_eq!(books_cnt, 0);
        let mock_cnt: i64 =
            conn.query_row("SELECT COUNT(*) FROM mock_sessions", [], |r| r.get(0))?;
        assert_eq!(mock_cnt, 0);
        Ok(())
    })
    .unwrap();

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_migration_rolls_back_atomically_and_preserves_backup() {
    let dir = temp_dir("rollback");
    let db_path = dir.join("mimir.db");
    let db = Database::open(&db_path).unwrap();
    assert_eq!(db.user_version().unwrap(), LATEST_SCHEMA_VERSION);
    drop(db);

    let mut conn = Connection::open(&db_path).unwrap();
    let faulty_steps = vec![MigrationStep {
        version: LATEST_SCHEMA_VERSION + 1,
        name: "003_broken",
        sql: "CREATE TABLE partial_should_rollback (id TEXT PRIMARY KEY);
              THIS IS INVALID SQL SYNTAX;",
        post_hook: None,
    }];

    let err = run_migration_steps(&mut conn, Some(&db_path), &faulty_steps).unwrap_err();
    assert_eq!(err.code(), "BUG_MIGRATION_FAILED");

    // Version must remain unchanged and partial table must NOT exist.
    assert_eq!(read_user_version(&conn).unwrap(), LATEST_SCHEMA_VERSION);
    let partial_exists: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'partial_should_rollback'",
            [],
            |r| r.get(0),
        )
        .ok();
    assert!(partial_exists.is_none());

    // Pre-upgrade backup `.v2.bak` must be preserved.
    let bak = backup_path_for(&db_path, LATEST_SCHEMA_VERSION);
    assert!(bak.is_file());

    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn legacy_ielts_lite_db_migrates_to_mimir_db_without_creating_empty_db() {
    let dir = temp_dir("rename_db");
    let legacy_path = dir.join(LEGACY_DB_FILENAME);
    {
        let conn = Connection::open(&legacy_path).unwrap();
        conn.execute_batch(include_str!("../src/db/schema.sql"))
            .unwrap();
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES ('device_id', 'dev_preserved')",
            [],
        )
        .unwrap();
    }

    let migrated = migrate_legacy_data_if_needed(&dir).unwrap();
    assert!(migrated);
    assert!(dir.join(MIMIR_DB_FILENAME).is_file());

    let db = Database::open(dir.join(MIMIR_DB_FILENAME)).unwrap();
    let dev_id: String = db
        .with_read(|c| {
            Ok(c.query_row(
                "SELECT value FROM app_settings WHERE key = 'device_id'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(dev_id, "dev_preserved");

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn wal_read_write_pool_handles_concurrent_readers_and_writer_without_sqlite_busy() {
    let dir = temp_dir("wal_conc");
    let db_path = dir.join("mimir.db");
    let db = Database::open(&db_path).unwrap();

    let writer_db = db.clone();
    let writer = thread::spawn(move || {
        for i in 0..80 {
            writer_db
                .transaction(|tx| {
                    tx.execute(
                        "INSERT INTO scratchpad_notes (id, title, content_md, scope_type, scope_ref_id, updated_at)
                         VALUES (?1, ?2, 'body', 'global', NULL, ?3)",
                        params![format!("sp_{i}"), format!("Note {i}"), i as i64],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
    });

    let mut readers = Vec::new();
    for _ in 0..4 {
        let reader_db = db.clone();
        readers.push(thread::spawn(move || {
            for _ in 0..100 {
                let count: i64 = reader_db
                    .with_read(|conn| {
                        Ok(conn
                            .query_row("SELECT COUNT(*) FROM scratchpad_notes", [], |r| r.get(0))?)
                    })
                    .unwrap();
                assert!(count >= 0);
            }
        }));
    }

    writer.join().unwrap();
    for handle in readers {
        handle.join().unwrap();
    }

    let final_count: i64 = db
        .with_read(|conn| {
            Ok(conn.query_row("SELECT COUNT(*) FROM scratchpad_notes", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(final_count, 80);

    db.checkpoint_and_shrink();
    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn multi_step_migration_failure_rolls_back_every_pending_step() {
    let dir = temp_dir("multi_rollback");
    let db_path = dir.join("mimir.db");
    // Start from a fully migrated database (user_version = LATEST).
    let db = Database::open(&db_path).unwrap();
    drop(db);

    let mut conn = Connection::open(&db_path).unwrap();
    let base = LATEST_SCHEMA_VERSION;
    let steps = vec![
        MigrationStep {
            version: base + 1,
            name: "next_additive_step",
            sql: "CREATE TABLE pending_step_one (id TEXT PRIMARY KEY);
                  INSERT INTO pending_step_one (id) VALUES ('kept_only_on_success');",
            post_hook: None,
        },
        MigrationStep {
            version: base + 2,
            name: "faulty_later_step",
            sql: "CREATE TABLE pending_step_two (id TEXT PRIMARY KEY);
                  THIS IS INVALID SQL SYNTAX;",
            post_hook: None,
        },
    ];

    let err = run_migration_steps(&mut conn, Some(&db_path), &steps).unwrap_err();
    assert_eq!(err.code(), "BUG_MIGRATION_FAILED");

    // The whole pending batch rolled back: version unchanged, neither new table
    // exists, and the pre-upgrade backup for the original version is preserved.
    assert_eq!(read_user_version(&conn).unwrap(), base);
    for table in ["pending_step_one", "pending_step_two"] {
        let exists: Option<String> = conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .ok();
        assert!(
            exists.is_none(),
            "table {table} should have been rolled back"
        );
    }
    assert!(backup_path_for(&db_path, base).is_file());

    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}
