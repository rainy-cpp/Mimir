//! Pure-function unit test suite for `mimir-core` (Phase 4, Dimension 1).

use mimir_core::analytics::{
    build_learner_profile_snapshot, compute_learning_diagnostics, serialize_compact_profile,
    QuestionStatInput, StrictMockInput, WordLookupInput,
};
use mimir_core::audio_dsp::{
    energy_vad_spans, mix_to_mono, refine_vad_segments, resample_to_16k, VadSpan,
    TARGET_SAMPLE_RATE,
};
use mimir_core::book_md_parser::{
    parse_book_manifest, parse_listening_md, parse_reading_md, parse_speaking_md,
    parse_transcript_turns, parse_writing_md, QuestionType,
};
use mimir_core::diff_engine::{evaluate_dictation, TokenStatus};
use mimir_core::exam_grader::{
    estimate_ielts_band, grade_exam, grade_single_question, GradeSubmissionItem,
};
use mimir_core::export_md::{
    apply_paragraph_highlights, render_obsidian_reading_note, sanitize_export_filename,
    ExportAnnotation, ExportVocabItem, ExportWrongQuestion, ObsidianReadingExportInput,
};
use mimir_core::file_parser::{count_words, parse_plain_text_bytes};
use mimir_core::fsrs_engine::{
    replay_review_logs, review, FsrsCard, FsrsRating, FsrsState, ReviewLogEvent, DAY_MS,
};
use mimir_core::phoneme_diff::{diff_phonemes, tokenize_ipa};
use mimir_core::pitch_analyzer::extract_pitch_curve;
use mimir_core::speech_metrics::analyze_speech;
use mimir_core::subtitle_parser::{merge_segments_into_sentences, parse_srt};
use mimir_core::sync_merge::{
    merge_records, merge_snapshots, MergeResolution, SyncFsrsCard, SyncMaterial, SyncMergeError,
    SyncReviewLog, SyncSentence, SyncSnapshot, LOCAL_SCHEMA_VERSION,
};

#[test]
fn subtitle_parser_merges_fragmented_cues_into_complete_sentences() {
    let parsed = parse_srt(
        "1\n00:00:01,000 --> 00:00:03,000\nI need to book somewhere,\n\n2\n00:00:03,000 --> 00:00:06,000\nand I liked that place.\n\n3\n00:00:06,500 --> 00:00:09,000\nIs Dr.\n\n4\n00:00:09,000 --> 00:00:11,500\nSmith available?\n",
    )
    .unwrap();
    let merged = merge_segments_into_sentences(parsed);
    assert_eq!(merged.len(), 2);
    assert_eq!(
        merged[0].content,
        "I need to book somewhere, and I liked that place."
    );
    assert_eq!(merged[0].start_ms, 1000);
    assert_eq!(merged[0].end_ms, 6000);
    assert_eq!(merged[1].content, "Is Dr. Smith available?");
    assert_eq!(merged[1].start_ms, 6500);
    assert_eq!(merged[1].end_ms, 11500);
}

// ---------------------------------------------------------------------------
// 1. book_md_parser
// ---------------------------------------------------------------------------

#[test]
fn book_md_parser_rejects_missing_title_and_missing_cover() {
    let missing_title = "---\ndescription: hello\n---\n";
    let err = parse_book_manifest("book.md", missing_title, |_| true).unwrap_err();
    assert_eq!(err.file, "book.md");
    assert_eq!(err.field, "title");

    let missing_cover = "---\ntitle: \"Cam 18: Test 1\"\ncover: img/missing.png\n---\n";
    let err = parse_book_manifest("book.md", missing_cover, |_| false).unwrap_err();
    assert_eq!(err.field, "cover");
}

#[test]
fn book_md_parser_handles_yaml_colons_quotes_and_invalid_question_enum() {
    let md = r#"---
unit: "Test 1: Passage 1"
title: "Urban Farming: A New Era"
time_limit_sec: 1200
---

## Passage

Urban agriculture has expanded rapidly in metropolitan centres.

## Questions
```yaml
- type: invalid_enum_xyz
  prompt: "Question 1"
  answer: "TRUE"
```
"#;
    let err = parse_reading_md("reading/p1.md", md, |_| true).unwrap_err();
    assert_eq!(err.file, "reading/p1.md");
    assert!(err.field.contains("questions[0].type"));
}

#[test]
fn book_md_parser_parses_transcript_speakers_and_pauses() {
    let section = r#"
[Receptionist] Good morning, how can I help you? [pause: 750]
[Student] I would like to register for the library tour.
[pause: 1200]
Can we start at ten?
"#;
    let turns = parse_transcript_turns(section);
    assert_eq!(turns.len(), 3);
    assert_eq!(turns[0].speaker, "Receptionist");
    assert_eq!(turns[0].pause_after_ms, 750);
    assert_eq!(turns[1].speaker, "Student");
    assert_eq!(turns[1].pause_after_ms, 1200);
    assert_eq!(turns[2].speaker, "Student");
    assert_eq!(turns[2].text, "Can we start at ten?");
}

#[test]
fn book_md_parser_validates_listening_reading_writing_speaking() {
    let listening_md = r#"---
unit: Test 1 Section 1
title: Library Tour
audio_source: tts_transcript
---

## Transcript
[Host] Welcome to the campus tour. [pause: 500]

## Questions
```yaml
- type: fill_blank
  prompt: "Tour starts at ____."
  answer: "10 am|10:00"
```
"#;
    let l = parse_listening_md("listening/s1.md", listening_md, |_| true).unwrap();
    assert_eq!(l.audio_source, "tts_transcript");
    assert_eq!(l.transcript.len(), 1);
    assert_eq!(l.questions.len(), 1);

    let writing_md = "---\nunit: Task 2\nmode: imitation\ntopic: education\nprompt_cn: 教育很重要\nreference_en: Education matters greatly.\n---\n";
    let w = parse_writing_md("writing/w1.md", writing_md).unwrap();
    assert_eq!(w.mode, "imitation");

    let speaking_md = "---\nunit: Part 2\npart: part2\ntopic: Favorite Book\n---\n\n## Cue Card\nDescribe a book you enjoyed.\n\n## Questions\n- Why did you read it?\n";
    let s = parse_speaking_md("speaking/sp1.md", speaking_md).unwrap();
    assert_eq!(s.part, "ielts_part2");
    assert_eq!(s.questions.len(), 1);
}

// ---------------------------------------------------------------------------
// 2. exam_grader
// ---------------------------------------------------------------------------

#[test]
fn exam_grader_handles_case_spaces_multichoice_order_and_equivalents() {
    assert!(grade_single_question(
        QuestionType::Tfng,
        &["NOT GIVEN".to_string()],
        &["  ng ".to_string()]
    ));
    assert!(grade_single_question(
        QuestionType::Ynng,
        &["YES".to_string()],
        &["y".to_string()]
    ));
    assert!(grade_single_question(
        QuestionType::FillBlank,
        &["colour|color".to_string()],
        &["  Color. ".to_string()]
    ));
    assert!(grade_single_question(
        QuestionType::MultiChoice,
        &["A".to_string(), "C".to_string()],
        &["c".to_string(), "a".to_string()]
    ));
    assert!(!grade_single_question(
        QuestionType::MultiChoice,
        &["A".to_string(), "C".to_string()],
        &["A".to_string()]
    ));

    let res = grade_exam(&[
        GradeSubmissionItem {
            question_key: "q1".into(),
            question_type: QuestionType::Tfng,
            expected_answers: vec!["TRUE".into()],
            user_answers: vec!["true".into()],
        },
        GradeSubmissionItem {
            question_key: "q2".into(),
            question_type: QuestionType::FillBlank,
            expected_answers: vec!["museum".into()],
            user_answers: vec!["library".into()],
        },
    ]);
    assert_eq!(res.total_count, 2);
    assert_eq!(res.correct_count, 1);
    assert_eq!(res.score_percent, 50.0);
    assert_eq!(estimate_ielts_band(40, 40), 9.0);
    assert_eq!(estimate_ielts_band(30, 40), 7.0);
    assert_eq!(estimate_ielts_band(23, 40), 6.0);
}

// ---------------------------------------------------------------------------
// 3. audio_dsp
// ---------------------------------------------------------------------------

#[test]
fn audio_dsp_mix_resample_and_vad_refinement() {
    let stereo = vec![0.5, -0.5, 0.8, 0.2, f32::NAN, 0.4];
    let mono = mix_to_mono(&stereo, 2);
    assert_eq!(mono.len(), 3);
    assert!((mono[0] - 0.0).abs() < 1e-6);
    assert!((mono[1] - 0.5).abs() < 1e-6);
    assert!((mono[2] - 0.2).abs() < 1e-6);

    // 44.1 kHz 1 second sine wave -> 16 kHz ~16000 samples, amplitude preserved
    let src_rate = 44_100u32;
    let sine: Vec<f32> = (0..src_rate)
        .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / src_rate as f32).sin() * 0.6)
        .collect();
    let resampled = resample_to_16k(&sine, src_rate);
    assert!((resampled.len() as i64 - TARGET_SAMPLE_RATE as i64).abs() <= 2);
    let peak = resampled.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(peak > 0.55 && peak <= 0.61);

    // VAD refinement filters short noise, merges tiny gap, enforces monotonicity
    let raw = vec![
        VadSpan {
            start_ms: 100,
            end_ms: 200,
        }, // too short (< 250ms) -> dropped
        VadSpan {
            start_ms: 1000,
            end_ms: 2000,
        }, // keep
        VadSpan {
            start_ms: 2150,
            end_ms: 3500,
        }, // gap 150ms <= 300ms -> merge
        VadSpan {
            start_ms: 6000,
            end_ms: 7500,
        }, // separate
    ];
    let refined = refine_vad_segments(&raw, 250, 300, 25_000);
    assert_eq!(refined.len(), 2);
    assert_eq!(
        refined[0],
        VadSpan {
            start_ms: 1000,
            end_ms: 3500
        }
    );
    assert_eq!(
        refined[1],
        VadSpan {
            start_ms: 6000,
            end_ms: 7500
        }
    );

    // Energy VAD on synthetic 2-burst 16k PCM
    let mut pcm = vec![0.0_f32; 16_000 * 4];
    for s in pcm.iter_mut().take(16_000).skip(3_200) {
        *s = 0.25;
    }
    for s in pcm.iter_mut().take(48_000).skip(32_000) {
        *s = 0.25;
    }
    let spans = energy_vad_spans(&pcm, 20, 0.05, 400, 250);
    assert_eq!(spans.len(), 2);
    assert!(spans[0].end_ms <= spans[1].start_ms);
}

#[test]
fn audio_dsp_resamples_48khz_to_16khz_with_preserved_amplitude() {
    let src_rate = 48_000u32;
    let sine: Vec<f32> = (0..src_rate)
        .map(|i| (2.0 * std::f32::consts::PI * 330.0 * i as f32 / src_rate as f32).sin() * 0.5)
        .collect();
    let resampled = resample_to_16k(&sine, src_rate);
    assert!((resampled.len() as i64 - TARGET_SAMPLE_RATE as i64).abs() <= 2);
    let peak = resampled.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(peak > 0.45 && peak <= 0.52, "unexpected peak {peak}");
    assert!(resampled.iter().all(|s| s.is_finite()));
}

// ---------------------------------------------------------------------------
// 4. sync_merge generic combinator & schema version gate
// ---------------------------------------------------------------------------

#[test]
fn sync_merge_generic_combinator_and_version_gate() {
    let local = vec![("a", 10), ("b", 20)];
    let remote = vec![("b", 30), ("c", 40)];
    let (merged, delta) = merge_records(
        &local,
        &remote,
        |x| x.0,
        |l, r| {
            if r.1 > l.1 {
                MergeResolution::TakeRemote(*r)
            } else {
                MergeResolution::KeepLocal(*l)
            }
        },
    );
    assert_eq!(merged, vec![("a", 10), ("b", 30), ("c", 40)]);
    assert_eq!(delta.added, 1);
    assert_eq!(delta.updated, 1);

    // High remote schema_version must be blocked!
    let local_snap = SyncSnapshot {
        schema_version: LOCAL_SCHEMA_VERSION,
        exported_at: 100,
        device_id: "dev_local".into(),
        ..Default::default()
    };
    let future_remote = SyncSnapshot {
        schema_version: LOCAL_SCHEMA_VERSION + 5,
        exported_at: 200,
        device_id: "dev_new".into(),
        ..Default::default()
    };
    let err = merge_snapshots(&local_snap, &future_remote).unwrap_err();
    assert!(matches!(err, SyncMergeError::RemoteVersionTooNew { .. }));

    // Legacy JSON without schemaVersion deserializes as schema_version = 1
    let legacy_json = r#"{"exportedAt":100,"deviceId":"d1"}"#;
    let parsed: SyncSnapshot = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(parsed.schema_version, 1);

    // Card aliasing + review_log remapping + idempotency
    let s1 = SyncSnapshot {
        schema_version: 1,
        exported_at: 1000,
        device_id: "dev_a".into(),
        materials: vec![SyncMaterial {
            id: "mat_1".into(),
            module_type: "listening".into(),
            title: "T1".into(),
            total_sentences: 1,
            created_at: 10,
        }],
        sentences: vec![SyncSentence {
            id: "sent_1".into(),
            material_id: "mat_1".into(),
            seq_index: 0,
            start_ms: 0,
            end_ms: 1000,
            content: "Hello".into(),
        }],
        dictation_logs: vec![],
        fsrs_cards: vec![SyncFsrsCard {
            id: "card_local".into(),
            module_type: "listening".into(),
            word: "abandon".into(),
            context_sentence_id: Some("sent_1".into()),
            error_type: Some("spelling_error".into()),
            reps: 1,
            last_review_at: Some(500),
            ..Default::default()
        }],
        review_logs: vec![],
        ..Default::default()
    };
    let s2 = SyncSnapshot {
        schema_version: 1,
        exported_at: 2000,
        device_id: "dev_b".into(),
        fsrs_cards: vec![SyncFsrsCard {
            id: "card_remote".into(),
            module_type: "listening".into(),
            word: "abandon".into(),
            reps: 3,
            last_review_at: Some(1500),
            ..Default::default()
        }],
        review_logs: vec![SyncReviewLog {
            id: "rl_1".into(),
            card_id: "card_remote".into(),
            rating: 3,
            reviewed_at: 1500,
            scheduled_days: 4,
        }],
        ..Default::default()
    };
    let out1 = merge_snapshots(&s1, &s2).unwrap();
    assert_eq!(out1.snapshot.fsrs_cards.len(), 1);
    assert_eq!(out1.snapshot.fsrs_cards[0].id, "card_local");
    assert_eq!(out1.snapshot.fsrs_cards[0].reps, 3);
    assert_eq!(out1.snapshot.review_logs[0].card_id, "card_local");
    // Idempotency check
    let out2 = merge_snapshots(&out1.snapshot, &s2).unwrap();
    assert_eq!(out2.stats.cards_added, 0);
    assert_eq!(out2.stats.cards_updated, 0);
    assert_eq!(out2.stats.review_logs_added, 0);
}

// ---------------------------------------------------------------------------
// 5. export_md & analytics
// ---------------------------------------------------------------------------

#[test]
fn export_md_applies_overlapping_highlights_and_callouts() {
    let text = "Hello brilliant world!";
    let highlighted = apply_paragraph_highlights(text, &[(6, 15), (10, 21)]);
    assert_eq!(highlighted, "Hello ==brilliant world==!");

    let md = render_obsidian_reading_note(&ObsidianReadingExportInput {
        title: "Cam 18: Passage 1".into(),
        book_title: Some("Cambridge 18".into()),
        unit_label: Some("Test 1".into()),
        date_iso: "2026-12-28".into(),
        score_percent: Some(85.0),
        estimated_band: Some(7.5),
        content_md: "First paragraph text.\n\nSecond paragraph text.".into(),
        annotations: vec![ExportAnnotation {
            paragraph_key: "p0".into(),
            start_offset: 0,
            end_offset: 5,
            highlight_color: "yellow".into(),
            note_md: "Key topic sentence".into(),
        }],
        wrong_questions: vec![ExportWrongQuestion {
            question_label: "Q2".into(),
            question_type: "tfng".into(),
            prompt_md: "Claim X".into(),
            user_answer: "FALSE".into(),
            expected_answer: "NOT GIVEN".into(),
            explanation_md: Some("Not stated in text".into()),
        }],
        scratchpad_md: Some("- Paragraph A: intro".into()),
        vocab_items: vec![ExportVocabItem {
            word: "metropolitan".into(),
            phonetic: "/ˌmetrəˈpɒlɪtən/".into(),
            meaning: "大都市的".into(),
            context_sentence: None,
        }],
    });
    assert!(md.contains("==First== paragraph text."));
    assert!(md.contains("> [!note]- 原文批注"));
    assert!(md.contains("> [!failure]- 错题复盘"));
    assert!(md.contains("> [!tip]- 草稿纸笔记"));
    assert!(md.contains("> [!quote]- 本场生词"));
    assert_eq!(
        sanitize_export_filename("Cam 18: Test 1/P1"),
        "Cam 18_ Test 1_P1"
    );
}

#[test]
fn analytics_computes_four_charts_and_compact_snapshot() {
    let questions = vec![
        QuestionStatInput {
            module: "reading".into(),
            question_type: "tfng".into(),
            is_correct: false,
            elapsed_sec: 55.0,
        },
        QuestionStatInput {
            module: "reading".into(),
            question_type: "tfng".into(),
            is_correct: false,
            elapsed_sec: 45.0,
        },
        QuestionStatInput {
            module: "listening".into(),
            question_type: "fill_blank".into(),
            is_correct: true,
            elapsed_sec: 15.0,
        },
    ];
    let lookups = vec![
        WordLookupInput {
            word: "Ubiquitous".into(),
            created_at_ms: 100,
        },
        WordLookupInput {
            word: "ubiquitous".into(),
            created_at_ms: 200,
        },
        WordLookupInput {
            word: "mitigate".into(),
            created_at_ms: 150,
        },
    ];
    let mocks = vec![
        StrictMockInput {
            session_id: "m2".into(),
            title: "Mock 2".into(),
            started_at_ms: 2000,
            estimated_band: 7.0,
        },
        StrictMockInput {
            session_id: "m1".into(),
            title: "Mock 1".into(),
            started_at_ms: 1000,
            estimated_band: 6.0,
        },
    ];
    let diag = compute_learning_diagnostics(&questions, &lookups, &mocks);
    assert_eq!(diag.weakness_radar[0].question_type, "tfng");
    assert_eq!(diag.weakness_radar[0].accuracy_percent, 0.0);
    assert_eq!(diag.stubborn_words[0].word, "ubiquitous");
    assert_eq!(diag.stubborn_words[0].lookup_count, 2);
    assert_eq!(diag.strict_mock_trend[0].session_id, "m1");
    assert_eq!(diag.strict_mock_trend[1].session_id, "m2");

    let snap = build_learner_profile_snapshot(30, 12, &diag, &["tfng strategy".into()]);
    let json = serialize_compact_profile(&snap, 3200);
    assert!(json.len() <= 3200);
    assert!(json.contains("ubiquitous"));
}

// ---------------------------------------------------------------------------
// 6. Existing pure core regression tests (FSRS replay, SRT, diff, IPA, pitch, metrics)
// ---------------------------------------------------------------------------

#[test]
fn existing_pure_core_regressions_and_fsrs_replay() {
    // FSRS replay equals step-by-step review
    let t0 = 1_700_000_000_000_i64;
    let c1 = review(&FsrsCard::new(t0), FsrsRating::Good, t0).unwrap();
    let t1 = t0 + 3 * DAY_MS;
    let c2 = review(&c1, FsrsRating::Hard, t1).unwrap();
    let t2 = t1 + 4 * DAY_MS;
    let c3 = review(&c2, FsrsRating::Again, t2).unwrap();
    assert_eq!(c3.state, FsrsState::Relearning);

    let replayed = replay_review_logs(
        t0,
        &[
            ReviewLogEvent {
                rating: 3,
                reviewed_at: t0,
            },
            ReviewLogEvent {
                rating: 2,
                reviewed_at: t1,
            },
            ReviewLogEvent {
                rating: 1,
                reviewed_at: t2,
            },
        ],
    )
    .unwrap();
    assert_eq!(replayed, c3);

    // SRT
    let segs = parse_srt("1\n00:00:01,000 --> 00:00:03,500\nHello world.\n").unwrap();
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].start_ms, 1000);
    assert_eq!(segs[0].end_ms, 3500);

    // Word diff
    let diff = evaluate_dictation("I like apples.", "I like aplles.");
    assert!(diff.accuracy > 50.0 && diff.accuracy < 100.0);
    assert!(diff
        .tokens
        .iter()
        .any(|t| t.status == TokenStatus::SpellingError));

    // IPA phoneme diff
    let exp = tokenize_ipa("/θɪŋk/");
    let act = tokenize_ipa("/sɪŋk/");
    let p_diff = diff_phonemes(&exp, &act);
    assert!(p_diff.error_tags.contains(&"th_s_confusion".to_string()));

    // Pitch + speech metrics + file parser
    let sine_16k: Vec<f32> = (0..16_000)
        .map(|i| (2.0 * std::f32::consts::PI * 180.0 * i as f32 / 16_000.0).sin() * 0.5)
        .collect();
    let curve = extract_pitch_curve(&sine_16k, 16_000);
    assert!(!curve.is_empty());
    let metrics = analyze_speech(&sine_16k, 16_000, "um hello world");
    assert_eq!(metrics.word_count, 3);
    assert_eq!(metrics.filler_count, 1);
    assert_eq!(count_words("don't stop moving"), 3);
    assert_eq!(
        parse_plain_text_bytes(b"\xEF\xBB\xBFLine 1\r\nLine 2  \r\n").unwrap(),
        "Line 1\nLine 2"
    );
}
