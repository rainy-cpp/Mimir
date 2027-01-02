//! Regression tests for the 2.0 completion fixes: local-first dictionary,
//! reading-aware AI drill-down, and telemetry recording.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use mimir_lib::db::Database;
use mimir_lib::features::ai_coach::{
    drill_down_wrong_items, get_learning_diagnostics, record_telemetry_event,
};
use mimir_lib::models::CoachQueryRequest;
use mimir_lib::services::dict_service::{DictService, WordEntry};
use rusqlite::Connection;
use uuid::Uuid;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mimir_fix_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn online_entry(word: &str) -> WordEntry {
    WordEntry {
        word: word.to_string(),
        phonetic_uk: String::new(),
        phonetic_us: String::new(),
        translation: "在线释义".to_string(),
        audio_local_path: None,
        uk_audio_path: None,
        us_audio_path: None,
        source: Some("youdao_web".to_string()),
    }
}

#[tokio::test]
async fn dictionary_lookup_prefers_local_ecdict_and_only_calls_online_on_miss() {
    let dir = temp_dir("dict");
    let dict_path = dir.join("ecdict_lite.db");
    {
        let conn = Connection::open(&dict_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE words (word TEXT PRIMARY KEY, phonetic_uk TEXT, phonetic_us TEXT, translation TEXT);
             INSERT INTO words (word, phonetic_uk, phonetic_us, translation)
             VALUES ('hello', 'həˈləʊ', 'həˈloʊ', 'int. 你好；喂');",
        )
        .unwrap();
    }
    let service = DictService::open(&dict_path).unwrap();
    let db = Database::open_in_memory().unwrap();
    let online_calls = Arc::new(AtomicUsize::new(0));

    let calls = Arc::clone(&online_calls);
    let local = service
        .lookup_tiered_with_fetcher(&db, "Hello", 1_000, move |query| {
            let calls = Arc::clone(&calls);
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(online_entry(&query))
            }
        })
        .await
        .unwrap();
    assert_eq!(local.word, "hello");
    assert_eq!(local.source.as_deref(), Some("ecdict"));
    assert_eq!(local.translation, "int. 你好；喂");
    assert_eq!(online_calls.load(Ordering::SeqCst), 0);

    let calls = Arc::clone(&online_calls);
    let online = service
        .lookup_tiered_with_fetcher(&db, "zzzzunknownword", 2_000, move |query| {
            let calls = Arc::clone(&calls);
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(online_entry(&query))
            }
        })
        .await
        .unwrap();
    assert_eq!(online_calls.load(Ordering::SeqCst), 1);
    assert_eq!(online.word, "zzzzunknownword");
    assert_eq!(online.source.as_deref(), Some("youdao_web"));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ai_drill_down_includes_reading_wrong_items_with_exact_unit_filter() {
    let db = Database::open_in_memory().unwrap();
    db.with_write(|conn| {
        conn.execute_batch(
            "INSERT INTO reading_passages
                (id, book_id, unit_label, title, content_md, word_count, time_limit_sec, created_at)
             VALUES ('p1', 'book_cam20', 'Test 1', 'Reading Passage 1', 'Body', 120, 1200, 1000);
             INSERT INTO reading_questions
                (id, passage_id, seq_index, question_type, prompt_md, options_json, answer_json,
                 explanation_md, question_number, instruction_md, evidence_paragraph)
             VALUES ('q1', 'p1', 0, 'tfng', 'The statement is TRUE.', NULL, '[\"TRUE\"]',
                     NULL, 1, NULL, NULL);
             INSERT INTO reading_attempts
                (id, passage_id, answers_json, score, correct_count, total_count, elapsed_sec, created_at)
             VALUES ('a1', 'p1', '{\"q1\":[\"FALSE\"]}', 0, 0, 1, 30, 2000);",
        )?;
        Ok(())
    })
    .unwrap();

    let wrongs = drill_down_wrong_items(&db, Some("book_cam20"), Some("Test 1"), 10).unwrap();
    assert_eq!(wrongs.len(), 1);
    assert_eq!(wrongs[0].source_type, "reading");
    assert_eq!(wrongs[0].question_key, "q1");
    assert_eq!(wrongs[0].unit_label.as_deref(), Some("Test 1"));
    assert!(wrongs[0].expected_answer.contains("TRUE"));
    assert!(wrongs[0].user_answer.contains("FALSE"));

    let other_unit = drill_down_wrong_items(&db, Some("book_cam20"), Some("Test 2"), 10).unwrap();
    assert!(other_unit.is_empty());
    let other_book = drill_down_wrong_items(&db, Some("book_other"), None, 10).unwrap();
    assert!(other_book.is_empty());
}

#[test]
fn telemetry_event_recording_feeds_learning_diagnostics() {
    let db = Database::open_in_memory().unwrap();
    record_telemetry_event(
        &db,
        "word_lookup",
        "dict",
        "ubiquitous",
        Some("{\"source\":\"ecdict\"}"),
        12,
        None,
        5_000,
    )
    .unwrap();
    record_telemetry_event(
        &db,
        "word_lookup",
        "dict",
        "ubiquitous",
        Some("{\"source\":\"ecdict\"}"),
        10,
        None,
        6_000,
    )
    .unwrap();
    record_telemetry_event(
        &db,
        "question_answer",
        "reading",
        "tfng",
        Some("{\"questionKey\":\"q1\"}"),
        30_000,
        Some(false),
        7_000,
    )
    .unwrap();
    record_telemetry_event(
        &db,
        "ai_topic",
        "ai_coach",
        "为什么 tfng 总是错",
        Some("{\"commandType\":\"chat\"}"),
        50,
        None,
        8_000,
    )
    .unwrap();

    let count: i64 = db
        .with_read(|conn| {
            Ok(conn.query_row("SELECT COUNT(*) FROM telemetry_events", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(count, 4);
    let diag = get_learning_diagnostics(&db, 30, 30 * 86_400_000 + 5_000).unwrap();
    assert_eq!(diag.weakness_radar.len(), 1);
    assert_eq!(diag.weakness_radar[0].question_type, "tfng");
    assert!(diag
        .stubborn_words
        .iter()
        .any(|item| item.word == "ubiquitous" && item.lookup_count >= 2));
}

#[tokio::test]
async fn ai_coach_query_uses_new_snapshot_path_and_records_ai_topic_telemetry() {
    let db = Database::open_in_memory().unwrap();
    let req = CoachQueryRequest {
        input: "/help".to_string(),
        days_window: Some(14),
        ..Default::default()
    };
    let response = mimir_lib::services::ai_coach_service::query_coach(&db, &req, 5_000)
        .await
        .unwrap();
    assert_eq!(response.command_type, "slash_command");
    assert!(response.snapshot_used);

    let (count, topic): (i64, String) = db
        .with_read(|conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM telemetry_events WHERE event_type = 'ai_topic'",
                [],
                |r| r.get(0),
            )?;
            let topic: String = conn.query_row(
                "SELECT topic_or_key FROM telemetry_events WHERE event_type = 'ai_topic' LIMIT 1",
                [],
                |r| r.get(0),
            )?;
            Ok((count, topic))
        })
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(topic, "/help");
}
