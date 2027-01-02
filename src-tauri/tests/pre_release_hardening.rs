//! Pre-release hardening regression tests:
//! 1. Soft-delete tombstones across vocab_words, scratchpad_notes, reading_annotations
//!    survive bidirectional LAN merge and stay hidden from lists & Obsidian export.
//! 2. Heap-buffered streaming copy & SHA-256 hash run safely on constrained stacks.
//! 3. Ephemeral LAN sync server rejects oversized / truncated POST bodies safely and
//!    auto-links synced audio files into `materials.audio_path`.
//! 4. TaskRegistry returns sorted active IDs and supersedes older generations cleanly.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use mimir_core::sync_merge::merge_snapshots;
use mimir_lib::core::subtitle_parser::RawSegment;
use mimir_lib::db::repo_materials::{insert_material, list_materials, MaterialRecord};
use mimir_lib::db::repo_sync::{apply_snapshot, export_snapshot};
use mimir_lib::db::Database;
use mimir_lib::features::paraphrase::service::{
    delete_paraphrase_pair, list_paraphrase_pairs, save_paraphrase_pair, SaveParaphraseInput,
};
use mimir_lib::features::reading::repo::{
    delete_annotation_at, list_annotations, upsert_annotation, ReadingAnnotation,
};
use mimir_lib::features::reading::service::export_reading_to_obsidian;
use mimir_lib::features::scratchpad::repo::{
    delete_note_at, list_notes, upsert_note, ScratchpadNote,
};
use mimir_lib::features::sync::backup::{export_backup_archive, import_backup_archive};
use mimir_lib::features::sync::lan_client::connect_and_sync;
use mimir_lib::features::sync::lan_server::{
    compute_pin_hmac, start_ephemeral_server, HEADER_AUTH, HEADER_PIN,
};
use mimir_lib::features::vocab::repo::{
    delete_vocab_word_at, list_vocab_words, upsert_vocab_word, VocabWord,
};
use mimir_lib::infra::combinators::{stream_copy_and_hash, stream_hash_file};
use mimir_lib::infra::tasks::TaskRegistry;
use rusqlite::params;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimir_{prefix}_{}", Uuid::new_v4().simple()));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn seed_reading_passage(db: &Database, passage_id: &str) -> TestResult {
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO reading_passages
                (id, book_id, unit_label, title, content_md, word_count, time_limit_sec, created_at)
             VALUES (?1, NULL, 'Test 1', 'Urban Biodiversity', 'Paragraph A discusses biodiversity.', 5, 1200, 100)",
            params![passage_id],
        )?;
        Ok(())
    })?;
    Ok(())
}

#[test]
fn soft_delete_tombstones_survive_lan_merge_and_obsidian_export() -> TestResult {
    let vault_dir = temp_dir("obsidian_soft_del");
    let db_a = Database::open_in_memory()?;
    let db_b = Database::open_in_memory()?;

    seed_reading_passage(&db_a, "pas_1")?;
    seed_reading_passage(&db_b, "pas_1")?;

    let word = VocabWord {
        id: "voc_del_1".into(),
        word: "biodiversity".into(),
        phonetic: "/ˌbaɪəʊdaɪˈvɜːsəti/".into(),
        meaning_snapshot: "生物多样性".into(),
        context_sentence: Some("Paragraph A discusses biodiversity.".into()),
        source_module: "reading".into(),
        source_ref_id: Some("pas_1".into()),
        tags: vec!["ielts".into()],
        created_at: 100,
        updated_at: 100,
    };
    let note = ScratchpadNote {
        id: "sp_del_1".into(),
        title: "Reading Scratchpad".into(),
        content_md: "SHOULD_NOT_APPEAR_IN_EXPORT".into(),
        scope_type: "reading".into(),
        scope_ref_id: Some("pas_1".into()),
        updated_at: 100,
    };
    let ann = ReadingAnnotation {
        id: "ann_del_1".into(),
        passage_id: "pas_1".into(),
        paragraph_key: "p0".into(),
        start_offset: 0,
        end_offset: 11,
        highlight_color: "yellow".into(),
        note_md: "DELETED_ANNOTATION_NOTE".into(),
        updated_at: 100,
    };

    // Both devices start with identical live records at t = 100.
    for db in [&db_a, &db_b] {
        db.with_write(|conn| {
            upsert_vocab_word(conn, &word)?;
            upsert_note(conn, &note)?;
            upsert_annotation(conn, &ann)?;
            Ok(())
        })?;
    }

    // Device A soft-deletes all three at t = 200.
    assert!(db_a.with_write(|conn| delete_vocab_word_at(conn, "voc_del_1", 200))?);
    assert!(!db_a.with_write(|conn| delete_vocab_word_at(conn, "voc_del_1", 201))?);
    assert!(db_a.with_write(|conn| delete_note_at(conn, "sp_del_1", 200))?);
    assert!(!db_a.with_write(|conn| delete_note_at(conn, "sp_del_1", 201))?);
    assert!(db_a.with_write(|conn| delete_annotation_at(conn, "ann_del_1", 200))?);
    assert!(!db_a.with_write(|conn| delete_annotation_at(conn, "ann_del_1", 201))?);

    // Bidirectional merge between A (tombstones at 200) and B (live at 100).
    let snap_a = db_a.with_read(|conn| export_snapshot(conn, "dev_a", 250))?;
    let snap_b = db_b.with_read(|conn| export_snapshot(conn, "dev_b", 250))?;
    let merged = merge_snapshots(&snap_a, &snap_b)?;

    db_a.transaction(|tx| apply_snapshot(tx, &merged.snapshot))?;
    db_b.transaction(|tx| apply_snapshot(tx, &merged.snapshot))?;

    // Neither A nor B resurrects any deleted record.
    for db in [&db_a, &db_b] {
        assert!(db
            .with_read(|conn| list_vocab_words(conn, None, None, 100))?
            .is_empty());
        assert!(db
            .with_read(|conn| list_notes(conn, None, None))?
            .is_empty());
        assert!(db
            .with_read(|conn| list_annotations(conn, "pas_1"))?
            .is_empty());
    }

    // Obsidian export on Device B must omit soft-deleted scratchpad, vocab, and annotation.
    let exported = export_reading_to_obsidian(
        &db_b,
        "pas_1",
        Some(vault_dir.to_string_lossy().as_ref()),
        300,
    )?;
    assert!(!exported.markdown.contains("SHOULD_NOT_APPEAR_IN_EXPORT"));
    assert!(!exported.markdown.contains("DELETED_ANNOTATION_NOTE"));
    assert!(!exported.markdown.contains("生物多样性"));

    // Re-adding the word later (t = 400) clears `deleted_at` and restores visibility.
    let restored = VocabWord {
        id: "voc_reborn".into(),
        updated_at: 400,
        ..word
    };
    db_b.with_write(|conn| upsert_vocab_word(conn, &restored))?;
    let words_after = db_b.with_read(|conn| list_vocab_words(conn, None, None, 100))?;
    assert_eq!(words_after.len(), 1);
    assert_eq!(
        words_after.first().map(|w| w.word.as_str()),
        Some("biodiversity")
    );

    let _ = fs::remove_dir_all(vault_dir);
    Ok(())
}

#[test]
fn combinators_heap_streaming_handles_multi_chunk_payload_on_small_stack() -> TestResult {
    let dir = temp_dir("heap_stream");
    let src = dir.join("payload.bin");
    let dst = dir.join("copied.bin");

    // 200 KB (> 3 x 64 KB chunks) to verify multi-chunk heap streaming without stack bloat.
    let payload: Vec<u8> = (0..(200 * 1024usize)).map(|i| (i % 251) as u8).collect();
    fs::write(&src, &payload)?;

    let handle = std::thread::Builder::new()
        .name("small-stack-check".into())
        .stack_size(256 * 1024)
        .spawn(move || -> Result<(u64, String, String), String> {
            let (copied_len, copy_hash) =
                stream_copy_and_hash(&src, &dst).map_err(|e| e.to_string())?;
            let direct_hash = stream_hash_file(&dst).map_err(|e| e.to_string())?;
            Ok((copied_len, copy_hash, direct_hash))
        })?;

    let (copied_len, copy_hash, direct_hash) = handle
        .join()
        .map_err(|_| "small-stack worker thread panicked")??;
    assert_eq!(copied_len, payload.len() as u64);
    assert_eq!(copy_hash, direct_hash);
    assert_eq!(copy_hash.len(), 64);

    let _ = fs::remove_dir_all(dir);
    Ok(())
}

#[tokio::test]
async fn lan_server_guards_malformed_lengths_and_links_synced_audio() -> TestResult {
    let host_dir = temp_dir("lan_hard_host");
    let client_dir = temp_dir("lan_hard_client");
    fs::create_dir_all(host_dir.join("materials"))?;
    let audio_path = host_dir.join("materials").join("lecture01.mp3");
    fs::write(&audio_path, b"ID3-lan-sync-audio-bytes-0123456789")?;

    let host_db = Database::open_in_memory()?;
    let client_db = Database::open_in_memory()?;

    let material = MaterialRecord {
        id: "mat_sync_audio_1".into(),
        title: "Lecture 01".into(),
        module_type: "listening".into(),
        audio_path: audio_path.to_string_lossy().into_owned(),
        total_sentences: 1,
        created_at: 1000,
    };
    let segments = vec![RawSegment {
        seq_index: 0,
        start_ms: 0,
        end_ms: 2500,
        content: "Welcome to the architecture lecture.".into(),
    }];
    host_db.with_write(|conn| insert_material(conn, &material, &segments))?;

    let cancel = CancellationToken::new();
    let srv = start_ephemeral_server(
        host_db.clone(),
        host_dir.clone(),
        "dev_host".into(),
        "Host Desk".into(),
        true,
        |_| {},
        cancel.clone(),
    )
    .await?;
    let addr = format!("127.0.0.1:{}", srv.port);

    // 1. Oversized Content-Length (> 64 MB) must be rejected with 413 immediately (no OOM).
    {
        let mut sock = TcpStream::connect(&addr).await?;
        let req = format!(
            "POST /api/lan/data HTTP/1.1\r\nHost: {addr}\r\n{HEADER_PIN}: {}\r\nContent-Length: 999999999\r\n\r\n",
            srv.pin
        );
        sock.write_all(req.as_bytes()).await?;
        let mut resp = String::new();
        sock.read_to_string(&mut resp).await?;
        assert!(
            resp.starts_with("HTTP/1.1 413"),
            "expected 413 response, got: {resp}"
        );
    }

    // 2. Truncated body (peer closes write side before Content-Length) returns 400 cleanly.
    {
        let mut sock = TcpStream::connect(&addr).await?;
        let req = format!(
            "POST /api/lan/data HTTP/1.1\r\nHost: {addr}\r\n{HEADER_PIN}: {}\r\nContent-Length: 512\r\n\r\nshort",
            srv.pin
        );
        sock.write_all(req.as_bytes()).await?;
        sock.shutdown().await?;
        let mut resp = String::new();
        sock.read_to_string(&mut resp).await?;
        assert!(
            resp.starts_with("HTTP/1.1 400"),
            "expected 400 response, got: {resp}"
        );
    }

    // 3. Full LAN sync with `include_assets = true` transfers audio and auto-links `audio_path`.
    let report = connect_and_sync(&client_db, &client_dir, &addr, &srv.pin, true, |_| {}).await?;
    assert_eq!(report.materials_merged, 1);
    assert_eq!(report.assets_downloaded, 1);

    let synced_materials = client_db.with_read(list_materials)?;
    assert_eq!(synced_materials.len(), 1);
    let synced = synced_materials
        .first()
        .ok_or("expected synced material to be visible in list_materials")?;
    assert_eq!(synced.id, "mat_sync_audio_1");
    assert!(
        PathBuf::from(&synced.audio_path).is_file(),
        "auto-linked audio file should exist on client disk: {}",
        synced.audio_path
    );

    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(cancel.is_cancelled());

    let _ = fs::remove_dir_all(host_dir);
    let _ = fs::remove_dir_all(client_dir);
    Ok(())
}

#[test]
fn task_registry_active_ids_are_sorted_and_superseding_cancels_previous() {
    let reg = TaskRegistry::new();
    let g_z = reg.register("z_task");
    let g_a_old = reg.register("a_task");
    let g_m = reg.register("m_task");

    assert_eq!(
        reg.active_task_ids(),
        vec![
            "a_task".to_string(),
            "m_task".to_string(),
            "z_task".to_string()
        ]
    );

    let old_token = g_a_old.token();
    let g_a_new = reg.register("a_task");
    assert!(old_token.is_cancelled());
    assert!(!g_a_new.is_cancelled());

    drop(g_a_old);
    assert_eq!(reg.active_count(), 3);

    drop(g_z);
    drop(g_m);
    drop(g_a_new);
    assert_eq!(reg.active_count(), 0);
    assert!(reg.active_task_ids().is_empty());
}

#[test]
fn backup_archive_round_trip_restores_data_and_links_audio() -> TestResult {
    let src_dir = temp_dir("bak_src");
    let dst_dir = temp_dir("bak_dst");
    fs::create_dir_all(src_dir.join("materials"))?;
    let audio_path = src_dir.join("materials").join("clip_bak.mp3");
    fs::write(&audio_path, b"ID3-backup-roundtrip-audio-payload")?;

    let src_db = Database::open_in_memory()?;
    let material = MaterialRecord {
        id: "mat_bak_1".into(),
        title: "Backup Clip".into(),
        module_type: "listening".into(),
        audio_path: audio_path.to_string_lossy().into_owned(),
        total_sentences: 1,
        created_at: 500,
    };
    let segments = vec![RawSegment {
        seq_index: 0,
        start_ms: 0,
        end_ms: 1500,
        content: "Backup verification sentence.".into(),
    }];
    src_db.with_write(|conn| insert_material(conn, &material, &segments))?;
    src_db.with_write(|conn| {
        upsert_vocab_word(
            conn,
            &VocabWord {
                id: "voc_bak_1".into(),
                word: "resilient".into(),
                phonetic: "/rɪˈzɪliənt/".into(),
                meaning_snapshot: "有韧性的".into(),
                context_sentence: None,
                source_module: "reading".into(),
                source_ref_id: None,
                tags: vec!["ielts".into()],
                created_at: 500,
                updated_at: 500,
            },
        )
    })?;

    let archive_path = src_dir.join("export.mimir-backup");
    let exported = export_backup_archive(&src_db, &src_dir, &archive_path, true, 600)?;
    assert!(exported.total_bytes > 0);
    assert_eq!(exported.assets_count, 1);

    let dst_db = Database::open_in_memory()?;
    let imported = import_backup_archive(&dst_db, &dst_dir, &archive_path, 700)?;
    assert_eq!(imported.materials_merged, 1);
    assert_eq!(imported.assets_restored, 1);
    assert_eq!(imported.materials_linked, 1);

    let restored_mats = dst_db.with_read(list_materials)?;
    assert_eq!(restored_mats.len(), 1);
    let restored_words = dst_db.with_read(|conn| list_vocab_words(conn, None, None, 50))?;
    assert_eq!(restored_words.len(), 1);

    let _ = fs::remove_dir_all(src_dir);
    let _ = fs::remove_dir_all(dst_dir);
    Ok(())
}

#[test]
fn paraphrase_vault_crud_and_soft_delete_tombstone() -> TestResult {
    let db = Database::open_in_memory()?;
    let saved = save_paraphrase_pair(
        &db,
        SaveParaphraseInput {
            id: None,
            source_expr: "important".into(),
            target_expr: "pivotal".into(),
            passage_id: Some("pas_9".into()),
            note: Some("Reading T1".into()),
            enqueue_fsrs: true,
        },
        100,
    )?;
    assert!(saved.fsrs_card_id.is_some());

    let listed = list_paraphrase_pairs(&db, Some("piv"), Some("pas_9"), 20)?;
    assert_eq!(listed.len(), 1);

    assert!(delete_paraphrase_pair(&db, &saved.pair.id, 200)?);
    assert!(!delete_paraphrase_pair(&db, &saved.pair.id, 201)?);
    assert!(list_paraphrase_pairs(&db, None, Some("pas_9"), 20)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn lan_server_hmac_challenge_response_authenticates_without_plaintext_pin() -> TestResult {
    let host_dir = temp_dir("lan_hmac_host");
    let host_db = Database::open_in_memory()?;
    let cancel = CancellationToken::new();
    let srv = start_ephemeral_server(
        host_db,
        host_dir.clone(),
        "dev_hmac".into(),
        "HMAC Host".into(),
        false,
        |_| {},
        cancel.clone(),
    )
    .await?;
    let base = format!("http://127.0.0.1:{}", srv.port);
    let client = reqwest::Client::builder().no_proxy().build()?;

    let ch_val: serde_json::Value = client
        .get(format!("{base}/api/lan/challenge"))
        .send()
        .await?
        .json()
        .await?;
    let nonce = ch_val
        .get("nonce")
        .and_then(serde_json::Value::as_str)
        .ok_or("missing nonce")?;
    assert!(!nonce.is_empty());

    // Wrong HMAC signature is rejected with 403.
    let bad = client
        .get(format!("{base}/api/lan/handshake"))
        .header(HEADER_AUTH, "deadbeef")
        .send()
        .await?;
    assert_eq!(bad.status().as_u16(), 403);

    // Valid HMAC-SHA256 signature succeeds without ever sending `X-Mimir-Pin`.
    let sig = compute_pin_hmac(&srv.pin, nonce, "GET", "/api/lan/handshake");
    let ok = client
        .get(format!("{base}/api/lan/handshake"))
        .header(HEADER_AUTH, sig)
        .header(
            mimir_lib::features::sync::lan_server::HEADER_SCHEMA,
            mimir_lib::db::LATEST_SCHEMA_VERSION.to_string(),
        )
        .send()
        .await?;
    assert_eq!(ok.status().as_u16(), 200);

    cancel.cancel();
    let _ = fs::remove_dir_all(host_dir);
    Ok(())
}
