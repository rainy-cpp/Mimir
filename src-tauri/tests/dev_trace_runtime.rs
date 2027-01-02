//! Runtime tests for the developer-mode IPC trace ring buffer, the production
//! trace-entry builder and the repository `FromRow` query layer (Phases 4.3/5.9).
//!
//! These tests never touch Tauri or the frontend: they exercise the same pure
//! `build_ipc_trace_entry` + `DevTraceBuffer` path used by the `record_ipc_trace`
//! command, and the shared `query_list`/`query_one` helpers used by the
//! scratchpad and vocabulary repositories.

use std::sync::Arc;
use std::thread;

use mimir_lib::db::Database;
use mimir_lib::features::dev::{
    build_ipc_trace_entry, IPC_TRACE_ARGS_MAX_CHARS, IPC_TRACE_COMMAND_MAX_CHARS,
};
use mimir_lib::features::scratchpad::repo::{delete_note, list_notes, upsert_note, ScratchpadNote};
use mimir_lib::features::vocab::repo::{
    delete_vocab_word, list_vocab_words, upsert_vocab_word, VocabWord,
};
use mimir_lib::infra::dev_trace::{DevTraceBuffer, DEV_TRACE_CAPACITY};

#[test]
fn ring_buffer_keeps_the_latest_100_entries_in_order() {
    let buffer = DevTraceBuffer::new();
    for i in 0..125u64 {
        buffer.record(build_ipc_trace_entry(
            i as i64,
            &format!("cmd_{i}"),
            i,
            true,
            None,
            None,
            Some(&format!("{{\"i\":{i}}}")),
        ));
    }

    let snap = buffer.snapshot();
    assert_eq!(DEV_TRACE_CAPACITY, 100);
    assert_eq!(snap.len(), DEV_TRACE_CAPACITY);
    assert_eq!(buffer.len(), DEV_TRACE_CAPACITY);
    assert_eq!(snap[0].command, "cmd_25");
    assert_eq!(snap[0].timestamp_ms, 25);
    assert_eq!(snap[0].elapsed_ms, 25);
    assert_eq!(snap[DEV_TRACE_CAPACITY - 1].command, "cmd_124");
    assert_eq!(snap[DEV_TRACE_CAPACITY - 1].timestamp_ms, 124);
    assert!(snap
        .windows(2)
        .all(|pair| pair[0].timestamp_ms < pair[1].timestamp_ms));
    assert!(snap
        .iter()
        .all(|entry| entry.ok && entry.status_code == "OK"));
}

#[test]
fn builder_marks_success_and_drops_stale_error_fields() {
    let entry = build_ipc_trace_entry(
        1_700_000_000_000,
        "  list_books  ",
        42,
        true,
        Some("EXT_LLM_TIMEOUT"),
        Some("stale error message"),
        Some("{\"query\":\"cambridge\"}"),
    );

    assert!(entry.ok);
    assert_eq!(entry.timestamp_ms, 1_700_000_000_000);
    assert_eq!(entry.command, "list_books");
    assert_eq!(entry.elapsed_ms, 42);
    assert_eq!(entry.status_code, "OK");
    assert_eq!(entry.sanitized_args, "{\"query\":\"cambridge\"}");
    assert!(entry.diagnostic.is_none());
}

#[test]
fn builder_classifies_error_prefixes_and_fills_sanitized_diagnostic() {
    let cases = [
        ("CFG_LLM_NOT_SET", "CONFIG"),
        ("ASSET_MODEL_MISSING", "ASSET"),
        ("EXT_LLM_TIMEOUT", "EXTERNAL"),
        ("BUG_DB_SQL_ERROR", "BUG"),
        ("VALIDATION_ERROR", "UNKNOWN"),
    ];

    for (code, expected_category) in cases {
        let entry = build_ipc_trace_entry(
            1234,
            "grade_essay_with_ai",
            12,
            false,
            Some(code),
            Some("请求失败：sk-live-1234567890 password=hunter2"),
            Some("{\"password\":\"hunter2\",\"apiKey\":\"sk-live-1234567890\"}"),
        );

        assert!(!entry.ok);
        assert_eq!(entry.status_code, code);
        let diagnostic = entry
            .diagnostic
            .as_ref()
            .expect("failed trace needs diagnostic");
        assert_eq!(diagnostic.code, code);
        assert_eq!(diagnostic.category, expected_category);
        assert_eq!(diagnostic.command, "grade_essay_with_ai");
        assert_eq!(diagnostic.source_loc, "ipc");
        assert!(
            diagnostic.hint.starts_with('请'),
            "hint must be actionable Chinese"
        );
        assert_eq!(diagnostic.cause, "请求失败：sk-*** password=***");
        assert!(!diagnostic.cause.contains("hunter2"));
        assert!(!entry.sanitized_args.contains("hunter2"));
        assert!(!entry.sanitized_args.contains("sk-live-1234567890"));
        assert_eq!(
            entry.sanitized_args,
            "{\"password\":\"***\",\"apiKey\":\"***\"}"
        );
    }
}

#[test]
fn builder_falls_back_to_error_and_truncates_without_breaking_sanitization() {
    // Missing/blank error code falls back to ERROR + UNKNOWN with an empty cause.
    for error_code in [None, Some("   ")] {
        let entry = build_ipc_trace_entry(1, "cmd", 0, false, error_code, None, None);
        assert_eq!(entry.status_code, "ERROR");
        let diagnostic = entry.diagnostic.as_ref().expect("diagnostic");
        assert_eq!(diagnostic.code, "ERROR");
        assert_eq!(diagnostic.category, "UNKNOWN");
        assert!(diagnostic.cause.is_empty());
        assert!(diagnostic.hint.starts_with('请'));
    }

    // Blank command names get a stable placeholder.
    let entry = build_ipc_trace_entry(1, "   ", 0, true, None, None, None);
    assert_eq!(entry.command, "unknown");
    assert!(entry.sanitized_args.is_empty());

    // Oversized arguments are sanitized first and only then capped at 512 chars.
    let oversized = format!("{} password=boundary-secret-123", "a".repeat(500));
    let entry = build_ipc_trace_entry(1, "cmd", 0, true, None, None, Some(&oversized));
    assert_eq!(
        entry.sanitized_args.chars().count(),
        IPC_TRACE_ARGS_MAX_CHARS
    );
    assert!(!entry.sanitized_args.contains("boundary-secret-123"));
    let long_prefix = "a".repeat(500);
    assert!(entry.sanitized_args.starts_with(long_prefix.as_str()));
    assert!(!entry.sanitized_args.contains("boundary"));

    // Multi-byte arguments are truncated on a character boundary, never mid-char.
    let unicode = "密".repeat(600);
    let entry = build_ipc_trace_entry(1, "cmd", 0, true, None, None, Some(&unicode));
    assert_eq!(
        entry.sanitized_args.chars().count(),
        IPC_TRACE_ARGS_MAX_CHARS
    );
    assert!(entry.sanitized_args.chars().all(|ch| ch == '密'));
    assert_eq!(entry.sanitized_args.len(), IPC_TRACE_ARGS_MAX_CHARS * 3);

    // Commands are sanitized before truncation and capped at 128 chars.
    let long_command = format!("sync password=command-secret-123 {}", "x".repeat(300));
    let entry = build_ipc_trace_entry(1, &long_command, 0, true, None, None, None);
    assert_eq!(entry.command.chars().count(), IPC_TRACE_COMMAND_MAX_CHARS);
    assert!(!entry.command.contains("command-secret-123"));
    assert!(entry.command.starts_with("sync password=*** "));

    let entry = build_ipc_trace_entry(
        1,
        "password=short-command-secret",
        0,
        true,
        None,
        None,
        None,
    );
    assert_eq!(entry.command, "password=***");
}

#[test]
fn recorded_entries_are_sanitized_end_to_end() {
    let buffer = DevTraceBuffer::new();
    let entry = build_ipc_trace_entry(
        1_700_000_000_000,
        "sync_webdav_now password=cmdline-secret",
        37,
        false,
        Some("EXT_WEBDAV_AUTH_FAILED"),
        Some(
            "Authorization: Basic dXNlcjpwYXNz https://davuser:davpass@dav.example.com/dav/ \
             x-api-key: raw-key-123456",
        ),
        Some("token=args-secret-123456&api_key=abc123456"),
    );
    buffer.record(entry);

    let snap = buffer.snapshot();
    assert_eq!(snap.len(), 1);
    let entry = &snap[0];
    let serialized = serde_json::to_string(entry).unwrap();
    for secret in [
        "cmdline-secret",
        "dXNlcjpwYXNz",
        "davuser",
        "davpass",
        "raw-key-123456",
        "args-secret-123456",
        "abc123456",
    ] {
        assert!(
            !serialized.contains(secret),
            "snapshot leaked {secret}: {serialized}"
        );
    }

    assert_eq!(entry.command, "sync_webdav_now password=***");
    assert!(entry.sanitized_args.contains("token=***"));
    assert!(entry.sanitized_args.contains("api_key=***"));
    let diagnostic = entry.diagnostic.as_ref().expect("diagnostic");
    assert_eq!(diagnostic.category, "EXTERNAL");
    assert_eq!(diagnostic.source_loc, "ipc");
    assert!(diagnostic.cause.contains("Basic ***"));
    assert!(diagnostic
        .cause
        .contains("https://***@dav.example.com/dav/"));
    assert!(diagnostic.cause.contains("x-api-key: ***"));
}

#[test]
fn ring_buffer_is_thread_safe_and_never_exceeds_capacity() {
    let buffer = Arc::new(DevTraceBuffer::new());
    let mut handles = Vec::new();
    for worker in 0..8i64 {
        let worker_buffer = Arc::clone(&buffer);
        handles.push(thread::spawn(move || {
            for seq in 0..40i64 {
                worker_buffer.record(build_ipc_trace_entry(
                    worker * 1000 + seq,
                    &format!("cmd_{worker}_{seq}"),
                    seq as u64,
                    seq % 2 == 0,
                    (seq % 2 != 0).then_some("EXT_LLM_TIMEOUT"),
                    (seq % 2 != 0).then_some("simulated failure sk-thread-secret-123456"),
                    Some("token=thread-secret-654321"),
                ));
            }
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }

    let snap = buffer.snapshot();
    assert_eq!(snap.len(), DEV_TRACE_CAPACITY);
    assert_eq!(buffer.len(), DEV_TRACE_CAPACITY);
    for entry in &snap {
        let serialized = serde_json::to_string(entry).unwrap();
        assert!(!serialized.contains("sk-thread-secret-123456"));
        assert!(!serialized.contains("thread-secret-654321"));
    }
    assert!(snap.iter().any(|entry| !entry.ok));
    assert!(snap.iter().any(|entry| entry.ok));
}

fn scratchpad_note(
    id: &str,
    title: &str,
    scope_type: &str,
    scope_ref_id: Option<&str>,
    updated_at: i64,
) -> ScratchpadNote {
    ScratchpadNote {
        id: id.to_string(),
        title: title.to_string(),
        content_md: format!("# {title}"),
        scope_type: scope_type.to_string(),
        scope_ref_id: scope_ref_id.map(str::to_string),
        updated_at,
    }
}

#[test]
fn scratchpad_list_notes_round_trips_rows_scope_and_order() {
    let db = Database::open_in_memory().unwrap();
    db.with_write(|conn| {
        upsert_note(conn, &scratchpad_note("sp_old", "Old", "global", None, 100))?;
        upsert_note(conn, &scratchpad_note("sp_new", "New", "global", None, 300))?;
        upsert_note(
            conn,
            &scratchpad_note("sp_book", "Book", "book", Some("book_1"), 200),
        )?;
        upsert_note(
            conn,
            &scratchpad_note("sp_tie_a", "Tie A", "global", None, 300),
        )?;
        Ok(())
    })
    .unwrap();

    // ORDER BY updated_at DESC, id ASC — verifies column mapping of FromRow.
    let all = db.with_read(|conn| list_notes(conn, None, None)).unwrap();
    let ids: Vec<&str> = all.iter().map(|note| note.id.as_str()).collect();
    assert_eq!(ids, vec!["sp_new", "sp_tie_a", "sp_book", "sp_old"]);
    assert_eq!(all[0].title, "New");
    assert_eq!(all[0].content_md, "# New");
    assert_eq!(all[0].scope_type, "global");
    assert!(all[0].scope_ref_id.is_none());
    assert_eq!(all[0].updated_at, 300);
    assert_eq!(all[2].scope_ref_id.as_deref(), Some("book_1"));

    // Scope filters are trimmed; blank filters mean "no filter".
    let global = db
        .with_read(|conn| list_notes(conn, Some(" global "), None))
        .unwrap();
    assert_eq!(global.len(), 3);
    assert!(global
        .iter()
        .all(|note| note.scope_type == "global" && note.scope_ref_id.is_none()));

    let book = db
        .with_read(|conn| list_notes(conn, Some("book"), Some("book_1")))
        .unwrap();
    assert_eq!(book.len(), 1);
    assert_eq!(book[0].id, "sp_book");

    let blank = db
        .with_read(|conn| list_notes(conn, Some("  "), Some("")))
        .unwrap();
    assert_eq!(blank.len(), 4);

    let missing = db
        .with_read(|conn| list_notes(conn, Some("book"), Some("book_404")))
        .unwrap();
    assert!(missing.is_empty());

    assert!(db.with_write(|conn| delete_note(conn, "sp_old")).unwrap());
    assert!(!db.with_write(|conn| delete_note(conn, "sp_old")).unwrap());
    let remaining = db.with_read(|conn| list_notes(conn, None, None)).unwrap();
    assert_eq!(remaining.len(), 3);
}

fn vocab_word(id: &str, word: &str, module: &str, tags: &[&str], updated_at: i64) -> VocabWord {
    VocabWord {
        id: id.to_string(),
        word: word.to_string(),
        phonetic: String::new(),
        meaning_snapshot: format!("meaning of {word}"),
        context_sentence: Some(format!("A sentence with {word}.")),
        source_module: module.to_string(),
        source_ref_id: None,
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        created_at: 50,
        updated_at,
    }
}

#[test]
fn vocab_list_words_round_trips_rows_filters_tags_and_limits() {
    let db = Database::open_in_memory().unwrap();
    let inserted_id = db
        .with_write(|conn| {
            upsert_vocab_word(
                conn,
                &vocab_word("voc_1", "Abandon", "reading", &["ielts", "core"], 100),
            )
        })
        .unwrap();
    assert_eq!(inserted_id, "voc_1");

    db.with_write(|conn| {
        upsert_vocab_word(
            conn,
            &vocab_word("voc_2", "abandoned", "listening", &[], 200),
        )?;
        upsert_vocab_word(
            conn,
            &vocab_word("voc_3", "benefit", "reading", &["core"], 300),
        )?;

        // The same word hits ON CONFLICT(word): the existing id is returned by
        // query_one, empty fields keep their old values and tags are replaced.
        let existing_id = upsert_vocab_word(
            conn,
            &VocabWord {
                id: "voc_duplicate".to_string(),
                word: "Abandon".to_string(),
                phonetic: "/əˈbændən/".to_string(),
                meaning_snapshot: "放弃".to_string(),
                context_sentence: None,
                source_module: "reading".to_string(),
                source_ref_id: Some("passage_1".to_string()),
                tags: vec!["updated".to_string()],
                created_at: 999,
                updated_at: 400,
            },
        )?;
        assert_eq!(existing_id, "voc_1");
        Ok(())
    })
    .unwrap();

    // ORDER BY updated_at DESC, word ASC.
    let all = db
        .with_read(|conn| list_vocab_words(conn, None, None, 100))
        .unwrap();
    let words: Vec<&str> = all.iter().map(|word| word.word.as_str()).collect();
    assert_eq!(words, vec!["Abandon", "benefit", "abandoned"]);
    let updated = &all[0];
    assert_eq!(updated.id, "voc_1");
    assert_eq!(updated.phonetic, "/əˈbændən/");
    assert_eq!(updated.meaning_snapshot, "放弃");
    assert_eq!(
        updated.context_sentence.as_deref(),
        Some("A sentence with Abandon.")
    );
    assert_eq!(updated.source_ref_id.as_deref(), Some("passage_1"));
    assert_eq!(updated.tags, vec!["updated".to_string()]);
    assert_eq!(updated.created_at, 50);
    assert_eq!(updated.updated_at, 400);
    assert_eq!(all[1].tags, vec!["core".to_string()]);
    assert!(all[2].tags.is_empty());

    // Case-insensitive LIKE over word OR meaning_snapshot.
    let by_word = db
        .with_read(|conn| list_vocab_words(conn, Some(" ABAND "), None, 100))
        .unwrap();
    assert_eq!(by_word.len(), 2);
    let by_meaning = db
        .with_read(|conn| list_vocab_words(conn, Some("放弃"), None, 100))
        .unwrap();
    assert_eq!(by_meaning.len(), 1);
    assert_eq!(by_meaning[0].id, "voc_1");

    let by_module = db
        .with_read(|conn| list_vocab_words(conn, None, Some(" listening "), 100))
        .unwrap();
    assert_eq!(by_module.len(), 1);
    assert_eq!(by_module[0].id, "voc_2");

    let combined = db
        .with_read(|conn| list_vocab_words(conn, Some("benefit"), Some("reading"), 100))
        .unwrap();
    assert_eq!(combined.len(), 1);
    assert_eq!(combined[0].id, "voc_3");

    // Limit is enforced and clamped to 1..=500 instead of failing.
    let limited = db
        .with_read(|conn| list_vocab_words(conn, None, None, 1))
        .unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].id, "voc_1");
    let clamped_low = db
        .with_read(|conn| list_vocab_words(conn, None, None, 0))
        .unwrap();
    assert_eq!(clamped_low.len(), 1);
    let clamped_high = db
        .with_read(|conn| list_vocab_words(conn, None, None, 10_000))
        .unwrap();
    assert_eq!(clamped_high.len(), 3);

    assert!(db
        .with_write(|conn| delete_vocab_word(conn, "voc_2"))
        .unwrap());
    assert!(!db
        .with_write(|conn| delete_vocab_word(conn, "voc_2"))
        .unwrap());
    assert!(!db
        .with_write(|conn| delete_vocab_word(conn, "voc_missing"))
        .unwrap());
    let remaining = db
        .with_read(|conn| list_vocab_words(conn, None, None, 100))
        .unwrap();
    assert_eq!(remaining.len(), 2);

    // Tombstone row stays in SQLite for LAN sync propagation (`deleted_at IS NOT NULL`)
    // and re-upserting the same word clears `deleted_at` cleanly.
    let tombstone: Option<i64> = db
        .with_read(|conn| {
            Ok(conn.query_row(
                "SELECT deleted_at FROM vocab_words WHERE id = 'voc_2'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(tombstone.is_some());

    db.with_write(|conn| {
        upsert_vocab_word(
            conn,
            &vocab_word("voc_2_reborn", "abandoned", "listening", &["reborn"], 999),
        )
    })
    .unwrap();
    let resurrected = db
        .with_read(|conn| list_vocab_words(conn, None, None, 100))
        .unwrap();
    assert_eq!(resurrected.len(), 3);
}
