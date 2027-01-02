//! Integration tests for Mock Exam strict enforcement, wall-clock crash
//! recovery, offline submission decoupling, Books dry-run/atomic import,
//! Listening 2.0 intensive queue + FSRS promotion, Reading independent
//! annotations + Obsidian export, and Vocab/Scratchpad (Phase 4, Dimension 5).

use std::collections::HashMap;
use std::path::Path;

use mimir_core::subtitle_parser::RawSegment;
use mimir_lib::db::repo_fsrs::list_all_cards;
use mimir_lib::db::repo_materials::{insert_material, MaterialRecord};
use mimir_lib::db::Database;
use mimir_lib::features::ai_coach::{
    drill_down_wrong_items, get_compact_copilot_context, get_learning_diagnostics,
};
use mimir_lib::features::books::{import_book_folder, parse_and_validate_book_folder};
use mimir_lib::features::listening::{
    complete_intensive_item, get_intensive_queue, mark_sentence_for_intensive,
};
use mimir_lib::features::mock::{
    draft_writing_essay, ensure_assistance_allowed, recover_unfinished_mock_sessions,
    save_mock_draft, start_mock_session, submit_mock_session_sync,
    submit_mock_session_with_async_writing, MockEndReason, MockExamConfig, MockObjectiveSubmission,
    MockWritingPayload,
};
use mimir_lib::features::reading::{
    export_reading_to_obsidian, get_reading_passage_detail, list_reading_passages,
    save_reading_annotation, submit_reading_attempt, SaveAnnotationInput,
};
use mimir_lib::features::review::{list_filtered_review_cards, replay_card_state_from_logs};
use mimir_lib::features::scratchpad::{save_scratchpad_note, SaveScratchpadInput};
use mimir_lib::features::vocab::{list_vocab, save_vocab_word, SaveVocabInput};
use uuid::Uuid;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mimir_mock_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn strict_mock_exam_backend_overrides_all_assistance_flags() {
    let db = Database::open_in_memory().unwrap();
    let hostile_config = MockExamConfig {
        book_id: None,
        title: "Strict IELTS Mock 1".into(),
        is_strict: true,
        // Frontend maliciously or mistakenly passes all aids enabled:
        allow_pause: true,
        allow_lookup: true,
        allow_copilot: true,
        show_annotations: true,
        duration_limit_sec: 0,
        sections: vec!["reading".into()],
    };

    let (session, enforced) = start_mock_session(&db, hostile_config, 1_000_000).unwrap();
    assert!(session.is_strict);
    assert!(!enforced.allow_pause);
    assert!(!enforced.allow_lookup);
    assert!(!enforced.allow_copilot);
    assert!(!enforced.show_annotations);
    assert_eq!(enforced.duration_limit_sec, 3600);

    let persisted: MockExamConfig = serde_json::from_str(&session.config_snapshot_json).unwrap();
    assert!(!persisted.allow_pause);
    assert!(!persisted.allow_lookup);
    assert!(!persisted.allow_copilot);
    assert!(!persisted.show_annotations);
}

#[test]
fn mock_exam_crash_recovery_handles_wall_clock_timeout_and_resumable_sessions() {
    let db = Database::open_in_memory().unwrap();
    let t0 = 1_700_000_000_000_i64;

    // Session 1: started 2 hours ago, 1-hour limit -> must auto-timeout and grade saved draft
    let (s_expired, _) = start_mock_session(
        &db,
        MockExamConfig {
            book_id: None,
            title: "Expired Strict Mock".into(),
            is_strict: true,
            allow_pause: false,
            allow_lookup: false,
            allow_copilot: false,
            show_annotations: false,
            duration_limit_sec: 3600,
            sections: vec!["reading".into()],
        },
        t0,
    )
    .unwrap();
    save_mock_draft(
        &db,
        &s_expired.id,
        &[MockObjectiveSubmission {
            section: "reading".into(),
            question_key: "q1".into(),
            question_type: "tfng".into(),
            expected_answers: vec!["TRUE".into()],
            user_answers: vec!["true".into()],
            elapsed_sec: 30,
        }],
        r#"{"saved":true}"#,
        t0 + 60_000,
    )
    .unwrap();

    // Session 2: started 10 min ago, 1-hour limit -> resumable with 3000 s remaining
    let now = t0 + 7_200_000;
    let (s_active, _) = start_mock_session(
        &db,
        MockExamConfig {
            book_id: None,
            title: "Active Strict Mock".into(),
            is_strict: true,
            allow_pause: false,
            allow_lookup: false,
            allow_copilot: false,
            show_annotations: false,
            duration_limit_sec: 3600,
            sections: vec!["reading".into()],
        },
        now - 600_000,
    )
    .unwrap();

    let recovered = recover_unfinished_mock_sessions(&db, now).unwrap();
    assert_eq!(recovered.len(), 2);

    let r_exp = recovered
        .iter()
        .find(|r| r.session_id == s_expired.id)
        .unwrap();
    assert_eq!(r_exp.action, "auto_timed_out");
    assert_eq!(r_exp.remaining_sec, 0);
    assert_eq!(r_exp.session.end_reason.as_deref(), Some("Timeout"));
    assert_eq!(r_exp.session.objective_score, Some(100.0));

    let r_act = recovered
        .iter()
        .find(|r| r.session_id == s_active.id)
        .unwrap();
    assert_eq!(r_act.action, "resumable");
    assert_eq!(r_act.remaining_sec, 3000);
}

#[test]
fn offline_mock_submission_grades_objectives_and_marks_writing_pending() {
    let db = Database::open_in_memory().unwrap();
    let t0 = 1_700_000_000_000_i64;
    let (session, _) = start_mock_session(
        &db,
        MockExamConfig {
            book_id: Some("book_cam18".into()),
            title: "Cam 18 Test 1".into(),
            is_strict: true,
            allow_pause: false,
            allow_lookup: false,
            allow_copilot: false,
            show_annotations: false,
            duration_limit_sec: 7200,
            sections: vec!["reading".into(), "writing".into()],
        },
        t0,
    )
    .unwrap();

    let submit = submit_mock_session_with_async_writing(
        &db,
        &session.id,
        MockEndReason::Completed,
        &[
            MockObjectiveSubmission {
                section: "reading".into(),
                question_key: "q1".into(),
                question_type: "tfng".into(),
                expected_answers: vec!["TRUE".into()],
                user_answers: vec!["TRUE".into()],
                elapsed_sec: 25,
            },
            MockObjectiveSubmission {
                section: "reading".into(),
                question_key: "q2".into(),
                question_type: "tfng".into(),
                expected_answers: vec!["FALSE".into()],
                user_answers: vec!["NOT GIVEN".into()],
                elapsed_sec: 40,
            },
        ],
        Some(MockWritingPayload {
            title: "Task 2".into(),
            content: "Some people believe technology isolates individuals.".into(),
        }),
        t0 + 300_000,
        false, // offline deterministic path
    )
    .unwrap();

    assert_eq!(submit.objective_grade.correct_count, 1);
    assert_eq!(submit.objective_grade.total_count, 2);
    assert_eq!(submit.session.writing_grade_status, "pending");
    assert_eq!(submit.session.status, "completed");

    // Verify telemetry + analytics + drill-down all wired seamlessly!
    let diag = get_learning_diagnostics(&db, 30, t0 + 300_000).unwrap();
    assert_eq!(diag.weakness_radar[0].question_type, "tfng");
    assert_eq!(diag.strict_mock_trend.len(), 1);
    let compact = get_compact_copilot_context(&db, 30, t0 + 300_000).unwrap();
    assert!(compact.compact_json.contains("tfng"));
    let wrongs = drill_down_wrong_items(&db, Some("book_cam18"), None, 10).unwrap();
    assert_eq!(wrongs.len(), 1);
    assert_eq!(wrongs[0].question_key, "q2");
}

#[test]
fn books_dry_run_atomic_import_reading_annotations_obsidian_export_and_intensive_flow() {
    let dir = temp_dir("e2e_features");
    let book_folder = dir.join("cam18_pack");
    std::fs::create_dir_all(book_folder.join("reading")).unwrap();
    std::fs::create_dir_all(book_folder.join("listening")).unwrap();
    std::fs::create_dir_all(book_folder.join("writing")).unwrap();

    std::fs::write(
        book_folder.join("book.md"),
        "---\ntitle: Cambridge IELTS 18\ndescription: Official practice tests\n---\n",
    )
    .unwrap();
    std::fs::write(
        book_folder.join("reading/p1.md"),
        r#"---
unit: Test 1 Passage 1
title: Urban Farming
time_limit_sec: 1200
---

## Passage

Urban farming transforms rooftops into productive gardens.

Cities benefit from shorter food supply chains.

## Questions
```yaml
- type: tfng
  prompt: "Rooftops can be used for farming."
  answer: "TRUE"
- type: fill_blank
  prompt: "Cities gain shorter ____ chains."
  answer: "food supply|supply"
```
"#,
    )
    .unwrap();
    std::fs::write(
        book_folder.join("listening/s1.md"),
        r#"---
unit: Test 1 Section 1
title: Campus Library
audio_source: tts_transcript
---

## Transcript
[Librarian] Welcome to the campus library. [pause: 500]
[Student] Thank you very much.
"#,
    )
    .unwrap();
    std::fs::write(
        book_folder.join("writing/w1.md"),
        "---\nunit: Test 1 Task 2\nmode: imitation\ntopic: environment\nprompt_cn: 城市绿化很重要\nreference_en: Urban greening plays a vital role.\n---\n",
    )
    .unwrap();

    let (_, dry) = parse_and_validate_book_folder(&book_folder);
    assert!(dry.ok, "errors: {:?}", dry.errors);
    assert_eq!(dry.reading_count, 1);
    assert_eq!(dry.listening_count, 1);
    assert_eq!(dry.writing_count, 1);

    let db = Database::open_in_memory().unwrap();
    let now = 1_700_000_000_000_i64;
    let book = import_book_folder(
        &db,
        &dir.join("books"),
        &dir.join("materials"),
        &book_folder,
        now,
    )
    .unwrap();
    assert_eq!(book.reading_count, 1);
    assert_eq!(book.listening_count, 1);
    assert_eq!(book.writing_count, 1);

    // Reading independent annotation + attempt + scratchpad + vocab + Obsidian non-clobber export
    let passages = list_reading_passages(&db, Some(&book.id)).unwrap();
    assert_eq!(passages.len(), 1);
    let pid = &passages[0].id;
    let detail = get_reading_passage_detail(&db, pid).unwrap();
    assert_eq!(detail.questions.len(), 2);

    save_reading_annotation(
        &db,
        SaveAnnotationInput {
            id: None,
            passage_id: pid.clone(),
            paragraph_key: "p0".into(),
            start_offset: 0,
            end_offset: 13,
            highlight_color: Some("yellow".into()),
            note_md: Some("Core concept".into()),
        },
        now,
    )
    .unwrap();

    let mut answers = HashMap::new();
    answers.insert(detail.questions[0].id.clone(), vec!["TRUE".into()]);
    answers.insert(detail.questions[1].id.clone(), vec!["wrong".into()]);
    let graded = submit_reading_attempt(&db, pid, &answers, 600, now).unwrap();
    assert_eq!(graded.correct_count, 1);

    save_scratchpad_note(
        &db,
        SaveScratchpadInput {
            id: None,
            title: "Reading Notes".into(),
            content_md: "- Rooftop farming".into(),
            scope_type: Some("reading".into()),
            scope_ref_id: Some(pid.clone()),
        },
        now,
    )
    .unwrap();

    let voc = save_vocab_word(
        &db,
        SaveVocabInput {
            word: "rooftop".into(),
            phonetic: "/ˈruːftɒp/".into(),
            meaning_snapshot: "屋顶".into(),
            context_sentence: Some("Urban farming transforms rooftops.".into()),
            source_module: Some("reading".into()),
            source_ref_id: Some(pid.clone()),
            tags: vec!["ielts".into()],
            enqueue_fsrs: true,
        },
        now,
    )
    .unwrap();
    assert!(voc.fsrs_card_id.is_some());
    assert_eq!(list_vocab(&db, Some("roof"), None, 20).unwrap().len(), 1);

    let vault = dir.join("obsidian_vault");
    std::fs::create_dir_all(&vault).unwrap();
    let exp1 = export_reading_to_obsidian(&db, pid, Some(vault.to_str().unwrap()), now).unwrap();
    let exp2 = export_reading_to_obsidian(&db, pid, Some(vault.to_str().unwrap()), now).unwrap();
    assert!(Path::new(&exp1.file_path).is_file());
    assert!(Path::new(&exp2.file_path).is_file());
    assert_ne!(exp1.file_path, exp2.file_path); // Non-clobbering!
    assert!(exp1.markdown.contains("==Urban farming=="));
    assert!(exp1.markdown.contains("rooftop"));

    // Listening coarse-to-intensive (-1200ms) + smart FSRS promotion rule
    db.transaction(|tx| {
        insert_material(
            tx,
            &MaterialRecord {
                id: "mat_q_test".into(),
                title: "Queue Test".into(),
                module_type: "listening".into(),
                audio_path: "/tmp/test.mp3".into(),
                total_sentences: 2,
                created_at: now,
            },
            &[
                RawSegment {
                    seq_index: 0,
                    start_ms: 0,
                    end_ms: 4000,
                    content: "First difficult sentence.".into(),
                },
                RawSegment {
                    seq_index: 1,
                    start_ms: 4000,
                    end_ms: 8000,
                    content: "Second easy sentence.".into(),
                },
            ],
        )
    })
    .unwrap();

    // User clicks mark at 4500ms -> 4500 - 1200 = 3300ms -> matches sentence 0!
    let q1 = mark_sentence_for_intensive(&db, "mat_q_test", 4500, 0, now).unwrap();
    assert_eq!(q1.seq_index, 0);
    // Nudge +1 to sentence 1
    let q2 = mark_sentence_for_intensive(&db, "mat_q_test", 4500, 1, now).unwrap();
    assert_eq!(q2.seq_index, 1);
    assert_eq!(get_intensive_queue(&db, "mat_q_test").unwrap().len(), 2);

    // Easy sentence passed in 1 attempt without reveal -> NO auto FSRS card
    let c_easy = complete_intensive_item(&db, &q2.id, 1, false, true, now).unwrap();
    assert!(c_easy.fsrs_card_id.is_none());

    // Difficult sentence passed in 3 attempts -> auto FSRS sentence card!
    let c_hard = complete_intensive_item(&db, &q1.id, 3, false, true, now).unwrap();
    assert!(c_hard.fsrs_card_id.is_some());
    assert!(db.with_read(list_all_cards).unwrap().len() >= 2);
    assert!(!list_filtered_review_cards(
        &db,
        None,
        Some("sentence"),
        Some("sentence"),
        false,
        now,
        50
    )
    .unwrap()
    .is_empty());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn strict_mock_always_overrides_nonstandard_duration_and_blocks_assistance() {
    let db = Database::open_in_memory().unwrap();
    let t0 = 1_700_100_000_000_i64;
    let (session, enforced) = start_mock_session(
        &db,
        MockExamConfig {
            book_id: None,
            title: "Strict Standard Duration".into(),
            is_strict: true,
            allow_pause: true,
            allow_lookup: true,
            allow_copilot: true,
            show_annotations: true,
            duration_limit_sec: 120, // hostile non-standard duration
            sections: vec!["listening".into(), "reading".into(), "writing".into()],
        },
        t0,
    )
    .unwrap();
    assert_eq!(enforced.duration_limit_sec, 152 * 60);
    assert_eq!(session.duration_limit_sec, 152 * 60);

    let blocked = ensure_assistance_allowed(&db, "划词查词").unwrap_err();
    assert_eq!(blocked.code(), "CFG_MOCK_STRICT_LOCKED");
    assert!(blocked.to_string().contains("划词查词"));

    // Finishing the strict session releases the backend lock.
    let done = submit_mock_session_sync(
        &db,
        &session.id,
        MockEndReason::Completed,
        &[],
        false,
        t0 + 1_000,
    )
    .unwrap();
    assert_eq!(done.session.status, "completed");
    ensure_assistance_allowed(&db, "划词查词").unwrap();

    // A non-strict custom session keeps assistance available.
    let (_custom, _) = start_mock_session(
        &db,
        MockExamConfig {
            book_id: None,
            title: "Custom Practice".into(),
            is_strict: false,
            allow_pause: true,
            allow_lookup: true,
            allow_copilot: true,
            show_annotations: true,
            duration_limit_sec: 600,
            sections: vec!["reading".into()],
        },
        t0 + 2_000,
    )
    .unwrap();
    ensure_assistance_allowed(&db, "划词查词").unwrap();
}

#[test]
fn mock_timeout_recovery_preserves_draft_essay_and_marks_writing_pending() {
    let db = Database::open_in_memory().unwrap();
    let t0 = 1_700_200_000_000_i64;
    let (session, _) = start_mock_session(
        &db,
        MockExamConfig {
            book_id: None,
            title: "Strict Writing Recovery".into(),
            is_strict: true,
            allow_pause: false,
            allow_lookup: false,
            allow_copilot: false,
            show_annotations: false,
            duration_limit_sec: 0,
            sections: vec!["reading".into()],
        },
        t0,
    )
    .unwrap();
    save_mock_draft(
        &db,
        &session.id,
        &[],
        r#"{"writingTexts":{"task2":"Technology changes how people learn and work every day."}}"#,
        t0 + 30_000,
    )
    .unwrap();

    let recovered = recover_unfinished_mock_sessions(&db, t0 + 3_700_000).unwrap();
    let timed_out = recovered
        .iter()
        .find(|r| r.session_id == session.id)
        .unwrap();
    assert_eq!(timed_out.action, "auto_timed_out");
    assert_eq!(timed_out.session.end_reason.as_deref(), Some("Timeout"));
    assert_eq!(timed_out.session.writing_grade_status, "pending");
    let essay = draft_writing_essay(&timed_out.session).expect("draft essay must be preserved");
    assert!(essay
        .content
        .contains("Technology changes how people learn"));
}

#[test]
fn listening_sentence_card_carries_audio_slice_and_replay_is_read_only() {
    let db = Database::open_in_memory().unwrap();
    let now = 1_700_300_000_000_i64;
    db.with_write(|conn| {
        insert_material(
            conn,
            &MaterialRecord {
                id: "mat_sentence_meta".into(),
                title: "Sentence Meta".into(),
                module_type: "listening".into(),
                audio_path: "/tmp/sentence_meta.mp3".into(),
                total_sentences: 1,
                created_at: now,
            },
            &[RawSegment {
                seq_index: 0,
                start_ms: 500,
                end_ms: 4500,
                content: "A sentence worth reviewing with audio.".into(),
            }],
        )
    })
    .unwrap();
    let item = mark_sentence_for_intensive(&db, "mat_sentence_meta", 2_000, 0, now).unwrap();
    let done = complete_intensive_item(&db, &item.id, 3, false, true, now).unwrap();
    let card_id = done.fsrs_card_id.expect("third attempt must promote");

    let cards = db.with_read(list_all_cards).unwrap();
    let card = cards.iter().find(|c| c.id == card_id).unwrap();
    assert_eq!(
        card.context_sentence_id.as_deref(),
        Some(item.sentence_id.as_str())
    );

    let dto = list_filtered_review_cards(
        &db,
        None,
        Some("sentence"),
        Some("sentence"),
        false,
        now,
        50,
    )
    .unwrap()
    .into_iter()
    .find(|c| c.card_id == card_id)
    .unwrap();
    assert_eq!(dto.start_ms, Some(500));
    assert_eq!(dto.end_ms, Some(4500));
    assert_eq!(dto.audio_path.as_deref(), Some("/tmp/sentence_meta.mp3"));

    // Replaying persisted logs is a preview and must not mutate the live card.
    let before = db
        .with_read(list_all_cards)
        .unwrap()
        .into_iter()
        .find(|c| c.id == card_id)
        .unwrap();
    let _preview = replay_card_state_from_logs(&db, &card_id).unwrap();
    let after = db
        .with_read(list_all_cards)
        .unwrap()
        .into_iter()
        .find(|c| c.id == card_id)
        .unwrap();
    assert_eq!(before.due_at, after.due_at);
    assert_eq!(before.reps, after.reps);
    assert_eq!(before.state, after.state);
}
