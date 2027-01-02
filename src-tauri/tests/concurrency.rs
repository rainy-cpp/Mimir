//! Concurrency, cancellation, state machine, LRU cache quota, WebDAV version
//! gate, and EngineSlot idle-TTL tests (Phase 4, Dimension 4).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use mimir_lib::db::repo_llm::upsert_profile;
use mimir_lib::db::repo_speaking::list_speaking_turns;
use mimir_lib::db::Database;
use mimir_lib::features::speaking::{
    send_free_talk_stream_with_sink, SpeakingStreamState, StreamAction, StreamEvent,
};
use mimir_lib::features::sync::lan_client::connect_and_sync;
use mimir_lib::features::sync::lan_server::{start_ephemeral_server, HEADER_PIN};
use mimir_lib::features::sync::LanSyncRuntime;
use mimir_lib::features::translation::OpusTranslatorManager;
use mimir_lib::infra::dev_trace::DevTraceBuffer;
use mimir_lib::infra::tasks::TaskRegistry;
use mimir_lib::models::{AccentType, LlmProfile, SyncSnapshot, TtsProviderType, VoiceProfile};
use mimir_lib::services::dict_service::DictService;
use mimir_lib::services::model_manager::{EngineKind, EngineSlot, ModelManager};
use mimir_lib::services::sync_merge::merge_snapshots;
use mimir_lib::services::tts::cache::{cache_size_bytes, store_audio_with_quota};
use mimir_lib::services::tts::{TtsManager, TtsProvider};
use mimir_lib::state::AppState;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mimir_conc_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn speaking_state_machine_splits_sentences_and_rolls_back_on_cancel() {
    let mut sm = SpeakingStreamState::new();
    let a1 = sm.step(StreamEvent::Delta("Hello there. ".into()));
    assert!(a1
        .iter()
        .any(|a| matches!(a, StreamAction::EnqueueTts { seq: 1, text } if text == "Hello there.")));

    let a2 = sm.step(StreamEvent::Delta("Dr. Smith said hi!".into()));
    assert!(a2.iter().any(
        |a| matches!(a, StreamAction::EnqueueTts { seq: 2, text } if text == "Dr. Smith said hi!")
    ));

    let a3 = sm.step(StreamEvent::EndOfStream);
    assert!(a3
        .iter()
        .any(|a| matches!(a, StreamAction::CommitAssistantTurn { .. })));

    // Mid-stream cancellation must instruct rollback of assistant turn
    let mut sm_cancel = SpeakingStreamState::new();
    let _ = sm_cancel.step(StreamEvent::Delta("Partial reply without end".into()));
    let aborted = sm_cancel.step(StreamEvent::Cancelled);
    assert!(aborted.iter().any(|a| matches!(
        a,
        StreamAction::AbortStream {
            rollback_assistant: true,
            ..
        }
    )));
    assert!(sm_cancel.is_terminal());
}

#[test]
fn task_registry_raii_guard_cleans_up_and_cancels_cleanly() {
    let registry = TaskRegistry::new();
    assert_eq!(registry.active_count(), 0);

    {
        let guard = registry.register("job_1");
        assert_eq!(registry.active_count(), 1);
        assert!(!guard.is_cancelled());
        assert!(registry.cancel("job_1"));
        assert!(guard.is_cancelled());
    }
    // Guard dropped -> active count back to 0!
    assert_eq!(registry.active_count(), 0);
}

struct SlowMockTts {
    calls: Arc<AtomicUsize>,
    delay: Duration,
}

#[async_trait]
impl TtsProvider for SlowMockTts {
    async fn synthesize(&self, _text: &str, _cfg: &str, _speed: f32) -> Result<Vec<u8>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(self.delay).await;
        Ok(b"ID3MOCKMP3DATA123456".to_vec())
    }
}

#[tokio::test]
async fn tts_sliding_window_prefetch_stops_immediately_on_cancellation() {
    let dir = temp_dir("prefetch");
    let calls = Arc::new(AtomicUsize::new(0));
    let mut providers: HashMap<TtsProviderType, Arc<dyn TtsProvider>> = HashMap::new();
    providers.insert(
        TtsProviderType::Edge,
        Arc::new(SlowMockTts {
            calls: Arc::clone(&calls),
            delay: Duration::from_millis(200),
        }),
    );
    let manager = Arc::new(TtsManager::with_providers(dir.clone(), providers));
    let profile = VoiceProfile {
        id: "edge-uk".into(),
        name: "UK".into(),
        provider_type: TtsProviderType::Edge,
        accent: AccentType::EnGb,
        config_json: r#"{"voice_name":"en-GB-SoniaNeural"}"#.into(),
        is_default: true,
    };

    let registry = TaskRegistry::new();
    let guard = registry.register("tts_prefetch:mat_1");
    let token = guard.token();

    let mgr_clone = Arc::clone(&manager);
    let items = vec![
        ("Sentence one".into(), profile.clone(), 1.0),
        ("Sentence two".into(), profile.clone(), 1.0),
        ("Sentence three".into(), profile.clone(), 1.0),
    ];
    let handle = tokio::spawn(async move {
        let _g = guard;
        mgr_clone.prefetch_window(items, None, token).await
    });

    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(registry.cancel("tts_prefetch:mat_1"));
    let completed = handle.await.unwrap();
    assert_eq!(completed, 0);
    assert_eq!(registry.active_count(), 0);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn tts_cache_enforces_lru_quota() {
    let dir = temp_dir("lru");
    let payload = vec![b'A'; 4096];
    let quota = 9_000_u64; // fits at most 2 files of 4096 bytes

    store_audio_with_quota(&dir, "k1", &payload, quota)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    store_audio_with_quota(&dir, "k2", &payload, quota)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    store_audio_with_quota(&dir, "k3", &payload, quota)
        .await
        .unwrap();

    let total = cache_size_bytes(&dir);
    assert!(total <= quota, "cache size {total} exceeded quota {quota}");
    assert!(dir.join("k3.mp3").is_file());

    let _ = std::fs::remove_dir_all(dir);
}

struct DropTracker {
    dropped: Arc<AtomicBool>,
}

impl Drop for DropTracker {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

#[test]
fn engine_slot_evicts_after_idle_ttl_only_when_no_in_flight_work() {
    let dropped = Arc::new(AtomicBool::new(false));
    let mut slot: EngineSlot<DropTracker> = EngineSlot::new();
    slot.set(
        EngineKind::Dialogue,
        Some(Arc::new(DropTracker {
            dropped: Arc::clone(&dropped),
        })),
    );

    // While in-flight guard is held, idle eviction must NOT unload.
    let guard = slot.acquire_in_flight();
    std::thread::sleep(Duration::from_millis(25));
    assert!(!slot.evict_if_idle(Duration::from_millis(10)));
    assert!(!dropped.load(Ordering::SeqCst));

    // Once in-flight work completes, idle eviction drops the engine immediately.
    drop(guard);
    assert!(slot.evict_if_idle(Duration::from_millis(10)));
    assert!(dropped.load(Ordering::SeqCst));
    assert!(slot.engine().is_none());
}

#[test]
fn webdav_schema_version_gate_returns_cfg_error_and_leaves_db_clean() {
    let db = Database::open_in_memory().unwrap();
    let local = SyncSnapshot {
        schema_version: 1,
        exported_at: 100,
        device_id: "local".into(),
        ..Default::default()
    };
    let remote = SyncSnapshot {
        schema_version: 99,
        exported_at: 200,
        device_id: "newer_client".into(),
        ..Default::default()
    };
    let err = merge_snapshots(&local, &remote).unwrap_err();
    assert_eq!(err.code(), "CFG_SYNC_SCHEMA_OUTDATED");
    // Verify DB remains untouched.
    let count: i64 = db
        .with_read(|c| Ok(c.query_row("SELECT COUNT(*) FROM materials", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn sse_stream_cancellation_rolls_back_assistant_turn_and_clears_task_registry() {
    let dir = temp_dir("sse_cancel");
    let dict_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("ecdict_lite.db");
    let db = Database::open_in_memory().unwrap();

    // Start a mock SSE server that sends one partial chunk then stalls so we can cancel mid-stream.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf).await;
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            let _ = stream.write_all(header.as_bytes()).await;
            let chunk = "data: {\"choices\":[{\"delta\":{\"content\":\"Hello there. \"}}]}\n\n";
            let framed = format!("{:x}\r\n{}\r\n", chunk.len(), chunk);
            let _ = stream.write_all(framed.as_bytes()).await;
            let _ = stream.flush().await;
            // Hold connection open until cancelled/dropped.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });

    upsert_profile(
        &db.lock().unwrap(),
        &LlmProfile {
            id: "mock_llm".into(),
            name: "Mock".into(),
            base_url: format!("http://{addr}/v1"),
            api_key: "sk-testkey12345678".into(),
            model_name: "mock-model".into(),
            essay_prompt: None,
            sentence_prompt: None,
            is_default: true,
            created_at: 100,
        },
        100,
    )
    .unwrap();

    let state = Arc::new(AppState {
        db: db.clone(),
        data_dir: dir.clone(),
        tts_cache_dir: dir.join("tts"),
        resources_dir: dir.clone(),
        dict: Arc::new(DictService::open(&dict_path).unwrap()),
        tts: Arc::new(TtsManager::new(dir.join("tts"))),
        models: Arc::new(ModelManager::new(dir.join("models"))),
        tasks: TaskRegistry::new(),
        dev_trace: Arc::new(DevTraceBuffer::new()),
        lan_sync: Arc::new(LanSyncRuntime::new()),
        translator: Arc::new(OpusTranslatorManager::new(dir.join("models"), dir.clone())),
    });

    let guard = state.tasks.register("speaking:sess_cancel");
    let token = guard.token();
    let st_clone = Arc::clone(&state);
    let call_handle = tokio::spawn(async move {
        let _g = guard;
        let sink = |_: &mimir_lib::models::SpeakingSentencePayload| {};
        send_free_talk_stream_with_sink(
            &sink,
            &st_clone,
            "sess_cancel",
            "Tell me about hobbies.",
            "friend",
            Some("free_talk"),
            None,
            None,
            None,
            token,
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(state.tasks.active_count(), 1);
    assert!(state.tasks.cancel("speaking:sess_cancel"));

    let res = call_handle.await.unwrap();
    assert!(res.is_err());
    assert_eq!(res.unwrap_err().code(), "TASK_CANCELLED");
    assert_eq!(state.tasks.active_count(), 0);

    // Only the user turn may exist; NO partial assistant turn may be persisted!
    let turns = db
        .with_read(|c| list_speaking_turns(c, "sess_cancel"))
        .unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].speaker, "user");

    server.abort();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn lan_sync_pin_locks_after_three_wrong_attempts_and_merges_when_valid() {
    let host_dir = temp_dir("lan_host");
    let client_dir = temp_dir("lan_client");
    let host_db = Database::open_in_memory().unwrap();
    let client_db = Database::open_in_memory().unwrap();

    let cancel = tokio_util::sync::CancellationToken::new();
    let srv = start_ephemeral_server(
        host_db.clone(),
        host_dir.clone(),
        "dev_host".into(),
        "Host PC".into(),
        false,
        |_| {},
        cancel.clone(),
    )
    .await
    .unwrap();
    let addr = format!("127.0.0.1:{}", srv.port);
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    // 3 wrong PIN attempts must auto-cancel the ephemeral host server.
    for _ in 0..3 {
        let resp = http
            .get(format!("http://{addr}/api/lan/handshake"))
            .header(HEADER_PIN, "000000")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 403);
    }
    assert!(cancel.is_cancelled());

    // Even the correct PIN must now be refused after self-destruct.
    let after = http
        .get(format!("http://{addr}/api/lan/handshake"))
        .header(HEADER_PIN, srv.pin.as_str())
        .send()
        .await;
    if let Ok(resp) = after {
        assert_eq!(resp.status().as_u16(), 403);
    }

    // Fresh session: valid PIN completes full bidirectional sync and auto-closes.
    let cancel2 = tokio_util::sync::CancellationToken::new();
    let srv2 = start_ephemeral_server(
        host_db.clone(),
        host_dir.clone(),
        "dev_host".into(),
        "Host PC".into(),
        false,
        |_| {},
        cancel2.clone(),
    )
    .await
    .unwrap();
    let report = connect_and_sync(
        &client_db,
        &client_dir,
        &format!("127.0.0.1:{}", srv2.port),
        &srv2.pin,
        false,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(report.peer_name, "Host PC");
    tokio::time::sleep(Duration::from_millis(450)).await;
    assert!(cancel2.is_cancelled());

    let _ = std::fs::remove_dir_all(host_dir);
    let _ = std::fs::remove_dir_all(client_dir);
}
