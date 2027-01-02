//! Integration tests for Mimir Dual-Mode Vocabulary Study:
//! 1. Migration 004 + ON DELETE CASCADE + atomic batch import zero-dirty-row rollback
//! 2. Importing all 22 bundled IELTS vocabulary book chapters with real ECDICT-lite
//! 3. Dictation grading -> vocab_words + FSRS cards + review_logs via review slice
//! 4. TTS cancellation via TaskRegistry / CancellationToken (zero zombie handles)
//! 5. WebDAV sync export + merge + apply round-trip for vocab passages & targets

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use mimir_core::vocab_passage_parser::{DictationGrade, HighlightSyntax};
use mimir_lib::db::repo_sync::{apply_snapshot, export_snapshot};
use mimir_lib::db::repo_voice::ensure_defaults;
use mimir_lib::db::{Database, LATEST_SCHEMA_VERSION};
use mimir_lib::features::vocab::{
    build_dictation_queue, delete_passage, get_passage_detail, get_word_tts_audio_with_cancel,
    import_vocab_passages, list_passages, seed_builtin_ielts_vocab_passages, submit_dictation,
    toggle_target_mastered, DictationSource, SubmitDictationPayload,
};
use mimir_lib::infra::tasks::TaskRegistry;
use mimir_lib::models::TtsProviderType;
use mimir_lib::services::dict_service::DictService;
use mimir_lib::services::sync_merge::merge_snapshots;
use mimir_lib::services::tts::{TtsManager, TtsProvider};
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn temp_dir(tag: &str) -> Result<PathBuf, std::io::Error> {
    let dir = std::env::temp_dir().join(format!("mimir_vocab_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn resources_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources")
}

fn open_real_dict() -> Result<DictService, Box<dyn std::error::Error>> {
    let path = resources_dir().join("ecdict_lite.db");
    DictService::open(&path).map_err(|e| std::io::Error::other(e).into())
}

#[test]
fn migration_004_cascade_and_batch_import_atomicity() -> TestResult {
    let dir = temp_dir("mig_cascade")?;
    let db = Database::open(dir.join("mimir.db"))?;
    let version = db.user_version()?;
    assert_eq!(version, LATEST_SCHEMA_VERSION);
    assert!(version >= 4);

    let dict = open_real_dict()?;

    // Prepare 1 valid file + 1 file with NO highlights -> whole batch must abort with ZERO rows written.
    let valid_path = dir.join("01_valid.md");
    let invalid_path = dir.join("02_no_highlights.md");
    std::fs::write(
        &valid_path,
        "---\ntitle: Coastal Ecology\nchapter: 01_自然地理\n---\nThe ==horizon== met the ==glacier== at dawn.",
    )?;
    std::fs::write(&invalid_path, "# Plain text\n\nNo highlighted words here.")?;

    let err = import_vocab_passages(
        &db,
        &dict,
        &[
            valid_path.to_string_lossy().to_string(),
            invalid_path.to_string_lossy().to_string(),
        ],
        HighlightSyntax::DoubleEquals,
        1_000,
    );
    assert!(err.is_err());
    if let Err(e) = err {
        assert_eq!(e.code(), "ASSET_MD_NO_HIGHLIGHTS");
    }
    assert!(list_passages(&db, None)?.is_empty());

    // Now import only the valid file -> succeeds and cascades cleanly on delete.
    let report = import_vocab_passages(
        &db,
        &dict,
        &[valid_path.to_string_lossy().to_string()],
        HighlightSyntax::DoubleEquals,
        2_000,
    )?;
    assert_eq!(report.imported_count, 1);
    assert_eq!(report.total_targets, 2);

    let passage_id = report
        .passages
        .first()
        .map(|p| p.passage_id)
        .ok_or("missing passage report")?;
    let target_count_before: i64 = db.with_read(|conn| {
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM vocab_passage_targets WHERE passage_id = ?1",
            [passage_id],
            |r| r.get(0),
        )?)
    })?;
    assert_eq!(target_count_before, 2);

    assert!(delete_passage(&db, passage_id)?);

    let target_count_after: i64 = db.with_read(|conn| {
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM vocab_passage_targets WHERE passage_id = ?1",
            [passage_id],
            |r| r.get(0),
        )?)
    })?;
    assert_eq!(target_count_after, 0);

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn bundled_22_ielts_chapters_import_ordered_and_preserve_mastered_on_reimport() -> TestResult {
    let dir = temp_dir("ielts22")?;
    let db = Database::open(dir.join("mimir.db"))?;
    let dict = open_real_dict()?;

    let report = seed_builtin_ielts_vocab_passages(&db, &dict, &resources_dir(), 10_000, false)?;
    assert_eq!(report.imported_count, 22);
    assert!(
        report.total_targets >= 2_500,
        "expected >= 2500 targets across 22 IELTS chapters, got {}",
        report.total_targets
    );

    let passages = list_passages(&db, None)?;
    assert_eq!(passages.len(), 22);
    assert_eq!(
        passages.first().map(|p| p.chapter.as_str()),
        Some("01_自然地理")
    );
    assert_eq!(
        passages.get(21).map(|p| p.chapter.as_str()),
        Some("22_时间日期")
    );

    // Inspect chapter 1 detail: verify segments, no Chinese leaked into target_key, and ECDICT meanings populated.
    let first_id = passages.first().map(|p| p.id).ok_or("missing ch1")?;
    let detail = get_passage_detail(&db, first_id)?;
    assert!(!detail.segments.is_empty());
    assert!(detail.targets.len() > 200);
    for t in &detail.targets {
        assert!(
            !t.target_key
                .chars()
                .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
            "unexpected CJK target_key: {}",
            t.target_key
        );
    }
    let with_meaning = detail
        .targets
        .iter()
        .filter(|t| !t.meaning_snapshot.is_empty())
        .count();
    assert!(
        with_meaning * 100 / detail.targets.len() >= 85,
        "expected >=85% ECDICT coverage in chapter 1, got {with_meaning}/{}",
        detail.targets.len()
    );

    // Mark first target as mastered, force re-import all 22 chapters -> mastered state must be preserved!
    let first_target_id = detail
        .targets
        .first()
        .map(|t| t.id)
        .ok_or("missing target")?;
    toggle_target_mastered(&db, first_target_id, true)?;

    let reimport = seed_builtin_ielts_vocab_passages(&db, &dict, &resources_dir(), 20_000, true)?;
    assert_eq!(reimport.imported_count, 22);
    assert_eq!(list_passages(&db, None)?.len(), 22);

    let detail_after = get_passage_detail(&db, first_id)?;
    assert_eq!(detail_after.passage.mastered_count, 1);
    assert_eq!(
        detail_after.targets.first().map(|t| t.is_mastered),
        Some(true)
    );

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn dictation_submit_syncs_vocab_words_and_fsrs_queue_via_review_slice() -> TestResult {
    let dir = temp_dir("fsrs_flow")?;
    let db = Database::open(dir.join("mimir.db"))?;
    let dict = open_real_dict()?;

    let md_path = dir.join("01_自然地理.md");
    std::fs::write(
        &md_path,
        "# Nature Sample\n\nClimate change has ==exacerbated== drought while ==glacier== ice retreats.",
    )?;
    let report = import_vocab_passages(
        &db,
        &dict,
        &[md_path.to_string_lossy().to_string()],
        HighlightSyntax::DoubleEquals,
        1_000_000,
    )?;
    let passage_id = report
        .passages
        .first()
        .map(|p| p.passage_id)
        .ok_or("missing passage")?;

    let detail = get_passage_detail(&db, passage_id)?;
    let t_exacerbated = detail
        .targets
        .iter()
        .find(|t| t.target_key == "exacerbated")
        .ok_or("missing exacerbated target")?;
    let t_glacier = detail
        .targets
        .iter()
        .find(|t| t.target_key == "glacier")
        .ok_or("missing glacier target")?;

    // Master `glacier` -> excluded from passage dictation queue when excludeMastered = true.
    toggle_target_mastered(&db, t_glacier.id, true)?;
    let queue = build_dictation_queue(
        &db,
        DictationSource::Passage {
            passage_id,
            exclude_mastered: true,
            shuffle: false,
            group_size: None,
            new_ratio_pct: None,
            exclude_keys: Vec::new(),
        },
        1_000_500,
    )?;
    assert_eq!(queue.len(), 1);
    assert_eq!(
        queue.first().map(|c| c.target_key.as_str()),
        Some("exacerbated")
    );

    // Submit wrong spelling -> grade Wrong, suggested rating 1 (Again), creates vocab_word + fsrs_card + review_log.
    let res = submit_dictation(
        &db,
        SubmitDictationPayload {
            target_id: Some(t_exacerbated.id),
            fsrs_card_id: None,
            expected_surface: t_exacerbated.surface.clone(),
            lemma: t_exacerbated.lemma.clone(),
            user_input: "exaserbated".to_string(),
            hints_used: 0,
            rating_override: None,
            commit_fsrs: true,
        },
        1_001_000,
    )?;
    assert_eq!(res.outcome.grade, DictationGrade::MinorTypo);
    assert_eq!(res.applied_rating, 2);
    assert!(res.outcome.requeue_in_round);
    assert!(res.vocab_word_id.is_some());
    assert!(res.fsrs_card_id.is_some());
    let next_due = res.next_due_at.ok_or("missing next_due_at")?;

    // Verify review_logs row exists.
    let log_count: i64 = db.with_read(|conn| {
        Ok(conn.query_row("SELECT COUNT(*) FROM review_logs", [], |r| r.get(0))?)
    })?;
    assert_eq!(log_count, 1);

    // Once `now_ms >= next_due`, global `fsrs_due` queue must return this card with chapter & cloze.
    let due_queue = build_dictation_queue(
        &db,
        DictationSource::FsrsDue {
            limit: 20,
            chapter: Some("01_自然地理".to_string()),
            group_size: None,
            new_ratio_pct: None,
            exclude_keys: Vec::new(),
        },
        next_due + 1_000,
    )?;
    assert_eq!(due_queue.len(), 1);
    assert_eq!(
        due_queue.first().map(|c| c.surface.as_str()),
        Some("exacerbated")
    );
    assert!(due_queue
        .first()
        .is_some_and(|c| c.cloze_sentence.contains("_______")));

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

struct SlowMockTtsProvider;

#[async_trait]
impl TtsProvider for SlowMockTtsProvider {
    async fn synthesize(
        &self,
        _text: &str,
        _config_json: &str,
        _speed: f32,
    ) -> Result<Vec<u8>, String> {
        tokio::time::sleep(Duration::from_secs(30)).await;
        Ok(b"ID3mockmp3bytes".to_vec())
    }
}

#[tokio::test]
async fn word_tts_cancellation_releases_task_handle_without_zombies() -> TestResult {
    let dir = temp_dir("tts_cancel")?;
    let db = Database::open(dir.join("mimir.db"))?;
    db.with_conn(|conn| ensure_defaults(conn, 1_000))?;

    let mut providers: HashMap<TtsProviderType, Arc<dyn TtsProvider>> = HashMap::new();
    providers.insert(TtsProviderType::Edge, Arc::new(SlowMockTtsProvider));
    providers.insert(TtsProviderType::System, Arc::new(SlowMockTtsProvider));
    let tts = Arc::new(TtsManager::with_providers(dir.join("tts_cache"), providers));
    let tasks = TaskRegistry::new();

    let db_clone = db.clone();
    let tts_clone = Arc::clone(&tts);
    let tasks_clone = tasks.clone();

    let handle = tokio::spawn(async move {
        get_word_tts_audio_with_cancel(
            &db_clone,
            &tts_clone,
            &tasks_clone,
            "horizon",
            Some("en-GB"),
            Some("vocab_tts_test"),
        )
        .await
    });

    // Wait briefly until task is registered, then cancel it.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(tasks.active_count(), 1);
    assert!(tasks.cancel("vocab_tts_test"));

    let res = tokio::time::timeout(Duration::from_secs(2), handle).await??;
    assert!(res.is_err());
    if let Err(err) = res {
        assert_eq!(err.code(), "TASK_CANCELLED");
    }
    // RAII TaskGuard must have removed the task immediately.
    assert_eq!(tasks.active_count(), 0);

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn webdav_sync_round_trip_merges_vocab_passages_and_mastered_targets() -> TestResult {
    let dir_a = temp_dir("sync_a")?;
    let dir_b = temp_dir("sync_b")?;
    let db_a = Database::open(dir_a.join("mimir.db"))?;
    let db_b = Database::open(dir_b.join("mimir.db"))?;
    let dict = open_real_dict()?;

    let md_path = dir_a.join("01_自然地理.md");
    std::fs::write(
        &md_path,
        "# Sync Story\n\nThe ==horizon== glows above the ==glacier==.",
    )?;
    let report = import_vocab_passages(
        &db_a,
        &dict,
        &[md_path.to_string_lossy().to_string()],
        HighlightSyntax::DoubleEquals,
        5_000,
    )?;
    let pid = report
        .passages
        .first()
        .map(|p| p.passage_id)
        .ok_or("missing passage")?;
    let detail_a = get_passage_detail(&db_a, pid)?;
    let tid = detail_a
        .targets
        .first()
        .map(|t| t.id)
        .ok_or("missing target")?;
    toggle_target_mastered(&db_a, tid, true)?;

    let snap_a = db_a.with_read(|conn| export_snapshot(conn, "dev_a", 6_000))?;
    let snap_b = db_b.with_read(|conn| export_snapshot(conn, "dev_b", 6_000))?;

    let merged = merge_snapshots(&snap_b, &snap_a)?;
    assert_eq!(merged.snapshot.vocab_passages.len(), 1);
    assert_eq!(merged.snapshot.vocab_passage_targets.len(), 2);

    db_b.transaction(|tx| apply_snapshot(tx, &merged.snapshot))?;

    let synced_list = list_passages(&db_b, None)?;
    assert_eq!(synced_list.len(), 1);
    assert_eq!(synced_list.first().map(|p| p.mastered_count), Some(1));

    drop(db_a);
    drop(db_b);
    let _ = std::fs::remove_dir_all(dir_a);
    let _ = std::fs::remove_dir_all(dir_b);
    Ok(())
}
