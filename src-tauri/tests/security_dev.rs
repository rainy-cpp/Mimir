//! Security sanitization & AI-Agent Developer Mode diagnostic tests
//! (Phase 4, Dimension 6).

use mimir_lib::error::{AppError, ErrorCategory};
use mimir_lib::features::dev::{build_ipc_trace_entry, run_dev_diagnostics};
use mimir_lib::infra::dev_trace::{
    mask_secret, sanitize_secret, DevTraceBuffer, DevTraceEntry, DEV_TRACE_CAPACITY,
};

#[test]
fn sanitize_secret_redacts_keys_bearer_basic_json_and_os_usernames() {
    let raw = r#"HTTP 401 Authorization: Bearer my_super_secret_token_123, Basic dXNlcjpwYXNz, key sk-proj-9988776655443322, {"apiKey":"secret_val","password":"p@ss"}, path C:\Users\alice\AppData\mimir.db /home/bob/data"#;
    let cleaned = sanitize_secret(raw);

    assert!(!cleaned.contains("my_super_secret_token_123"));
    assert!(!cleaned.contains("dXNlcjpwYXNz"));
    assert!(!cleaned.contains("sk-proj-9988776655443322"));
    assert!(!cleaned.contains("secret_val"));
    assert!(!cleaned.contains("p@ss"));
    assert!(!cleaned.contains("alice"));
    assert!(!cleaned.contains("bob"));

    assert!(cleaned.contains("Bearer ***"));
    assert!(cleaned.contains("Basic ***"));
    assert!(cleaned.contains("sk-***"));
    assert!(cleaned.contains(r#""apiKey":"***""#));
    assert!(cleaned.contains(r#""password":"***""#));
    assert!(cleaned.contains(r"\Users\***\"));
    assert!(cleaned.contains("/home/***/"));

    let masked = mask_secret("custom_pw_999 leaked", "custom_pw_999");
    assert!(!masked.contains("custom_pw_999"));
    assert!(masked.contains("***"));
}

#[test]
fn sanitize_secret_redacts_key_value_headers_and_url_userinfo() {
    let raw = concat!(
        "password=hunter2_password ",
        "passwd=letmein_passwd ",
        "token=tok_live_123456 ",
        "secret=topsecret_value ",
        "api_key=key_abc_123456 ",
        "api-key=key_def_123456 ",
        "x-api-key: key_ghi_123456\n",
        "Authorization: raw_auth_123456\n",
        "webdav https://dav_user:dav_pass_987@dav.example.com/dav/ ",
        "postgres://dbuser:dbpass_654@localhost:5432/mimir ",
        "json {\"passwd\":\"json_pw_111\",\"token\":\"json_tok_222\"} ",
        "shell API_KEY=\"quoted secret 333\"",
    );
    let cleaned = sanitize_secret(raw);

    for secret in [
        "hunter2_password",
        "letmein_passwd",
        "tok_live_123456",
        "topsecret_value",
        "key_abc_123456",
        "key_def_123456",
        "key_ghi_123456",
        "raw_auth_123456",
        "dav_user",
        "dav_pass_987",
        "dbuser",
        "dbpass_654",
        "json_pw_111",
        "json_tok_222",
        "quoted secret 333",
    ] {
        assert!(
            !cleaned.contains(secret),
            "secret leaked: {secret} in {cleaned}"
        );
    }

    assert!(cleaned.contains("password=***"));
    assert!(cleaned.contains("passwd=***"));
    assert!(cleaned.contains("token=***"));
    assert!(cleaned.contains("secret=***"));
    assert!(cleaned.contains("api_key=***"));
    assert!(cleaned.contains("api-key=***"));
    assert!(cleaned.contains("x-api-key: ***"));
    assert!(cleaned.contains("Authorization: ***"));
    assert!(cleaned.contains("https://***@dav.example.com/dav/"));
    assert!(cleaned.contains("postgres://***@localhost:5432/mimir"));
    assert!(cleaned.contains(r#""passwd":"***""#));
    assert!(cleaned.contains(r#""token":"***""#));
    assert!(cleaned.contains("API_KEY=\"***\""));

    // The firewall must be idempotent: masking twice never restores a secret.
    let cleaned_twice = sanitize_secret(&cleaned);
    for secret in [
        "hunter2_password",
        "raw_auth_123456",
        "dav_pass_987",
        "quoted secret 333",
    ] {
        assert!(
            !cleaned_twice.contains(secret),
            "second pass leaked {secret}"
        );
    }
    assert!(cleaned_twice.contains("password=***"));
    assert!(cleaned_twice.contains("https://***@dav.example.com/dav/"));
}

#[test]
fn sanitize_secret_keeps_ordinary_english_and_plain_urls_intact() {
    let plain = "The password reset flow explains how a token bucket works, and your secret stays on this device. Ask for authorization before sharing an API key. Visit https://example.com/docs?tab=api#intro or write to support@example.com.";
    assert_eq!(sanitize_secret(plain), plain);
}

#[test]
fn four_tier_semantic_errors_capture_category_caller_and_sanitize_diagnostics() {
    let e_cfg = AppError::cfg(
        "CFG_LLM_NOT_SET",
        "未配置 sk-secret12345678",
        "前往设置页配置",
    );
    assert_eq!(e_cfg.code(), "CFG_LLM_NOT_SET");
    assert_eq!(e_cfg.category(), ErrorCategory::Config);
    let diag = e_cfg.diagnostic("grade_essay_with_ai");
    assert_eq!(diag.category, "config");
    assert!(!diag.cause.contains("sk-secret12345678"));
    assert!(diag.source_loc.contains("security_dev.rs:"));

    let e_asset = AppError::asset("ASSET_MODEL_MISSING", "缺少模型", "请下载模型");
    assert_eq!(e_asset.category(), ErrorCategory::Asset);

    let e_ext = AppError::ext("EXT_LLM_TIMEOUT", "请求超时", "请检查网络");
    assert_eq!(e_ext.category(), ErrorCategory::External);

    let e_bug = AppError::bug("BUG_LOCK_POISONED", "锁异常", "请重启");
    assert_eq!(e_bug.category(), ErrorCategory::Bug);
}

#[test]
fn dev_trace_ring_buffer_caps_at_100_and_redacts_every_entry() {
    let buf = DevTraceBuffer::new();
    for i in 0..(DEV_TRACE_CAPACITY + 25) {
        buf.record(DevTraceEntry {
            timestamp_ms: i as i64,
            command: format!("cmd_{i}"),
            elapsed_ms: 5,
            ok: true,
            status_code: "OK".into(),
            sanitized_args: format!(r#"{{"apiKey":"sk-abcde123456","idx":{i}}}"#),
            diagnostic: None,
        });
    }

    let snap = buf.snapshot();
    assert_eq!(snap.len(), DEV_TRACE_CAPACITY);
    assert_eq!(snap[0].command, "cmd_25");
    assert_eq!(snap[DEV_TRACE_CAPACITY - 1].command, "cmd_124");
    for entry in &snap {
        assert!(!entry.sanitized_args.contains("sk-abcde123456"));
    }

    buf.clear();
    assert!(buf.is_empty());
}

#[test]
fn dev_diagnostics_bundle_never_leaks_llm_key_or_webdav_password() {
    use mimir_lib::db::repo_llm::upsert_profile;
    use mimir_lib::db::repo_settings::{set_setting, KEY_WEBDAV_CONFIG};
    use mimir_lib::db::Database;
    use mimir_lib::features::dev::export_sanitized_diagnostic_bundle;
    use mimir_lib::features::sync::LanSyncRuntime;
    use mimir_lib::features::translation::OpusTranslatorManager;
    use mimir_lib::infra::tasks::TaskRegistry;
    use mimir_lib::models::LlmProfile;
    use mimir_lib::services::dict_service::DictService;
    use mimir_lib::services::model_manager::ModelManager;
    use mimir_lib::services::tts::TtsManager;
    use mimir_lib::state::AppState;
    use std::sync::Arc;
    use uuid::Uuid;

    let dir = std::env::temp_dir().join(format!("mimir_sec_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let dict_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("ecdict_lite.db");
    let db = Database::open_in_memory().unwrap();

    upsert_profile(
        &db.lock().unwrap(),
        &LlmProfile {
            id: "p1".into(),
            name: "DeepSeek".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            api_key: "sk-ultra-secret-llm-key-987654".into(),
            model_name: "deepseek-chat".into(),
            essay_prompt: None,
            sentence_prompt: None,
            is_default: true,
            created_at: 100,
        },
        100,
    )
    .unwrap();
    db.with_conn(|conn| {
        set_setting(
            conn,
            KEY_WEBDAV_CONFIG,
            r#"{"baseUrl":"https://dav.example.com/dav/","username":"user@example.com","password":"webdav_super_secret_pw","remoteDir":"Mimir"}"#,
        )
    })
    .unwrap();

    let state = AppState {
        db,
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
    };
    // Exercise the exact production builder used by the `record_ipc_trace` command.
    state.dev_trace.record(build_ipc_trace_entry(
        1234,
        "sync_webdav_now",
        12,
        false,
        Some("EXT_WEBDAV_AUTH_FAILED"),
        Some(
            "request failed for https://davuser:webdav_super_secret_pw@dav.example.com/dav/ \
             with api_key=sk-ultra-secret-llm-key-987654",
        ),
        Some(r#"{"password":"webdav_super_secret_pw","apiKey":"sk-ultra-secret-llm-key-987654"}"#),
    ));
    state.dev_trace.record(build_ipc_trace_entry(
        2000,
        "list_books",
        3,
        true,
        None,
        None,
        Some(r#"{"limit":20}"#),
    ));

    let report = run_dev_diagnostics(&state).unwrap();
    assert_eq!(report.recent_traces.len(), 2);
    let trace = &report.recent_traces[0];
    assert_eq!(trace.timestamp_ms, 1234);
    assert_eq!(trace.command, "sync_webdav_now");
    assert!(!trace.ok);
    assert_eq!(trace.status_code, "EXT_WEBDAV_AUTH_FAILED");
    let diagnostic = trace
        .diagnostic
        .as_ref()
        .expect("failed IPC trace must carry a diagnostic");
    assert_eq!(diagnostic.code, "EXT_WEBDAV_AUTH_FAILED");
    assert_eq!(diagnostic.category, "EXTERNAL");
    assert_eq!(diagnostic.command, "sync_webdav_now");
    assert_eq!(diagnostic.source_loc, "ipc");
    assert!(diagnostic.hint.starts_with('请'));
    assert!(!diagnostic.cause.contains("webdav_super_secret_pw"));
    assert!(!diagnostic.cause.contains("sk-ultra-secret-llm-key-987654"));
    assert!(!diagnostic.cause.contains("davuser"));
    assert!(!trace.sanitized_args.contains("webdav_super_secret_pw"));
    assert!(!trace
        .sanitized_args
        .contains("sk-ultra-secret-llm-key-987654"));

    let ok_trace = &report.recent_traces[1];
    assert!(ok_trace.ok);
    assert_eq!(ok_trace.command, "list_books");
    assert_eq!(ok_trace.status_code, "OK");
    assert!(ok_trace.diagnostic.is_none());

    let bundle = export_sanitized_diagnostic_bundle(&state).unwrap();
    assert!(bundle.contains("\"llmConfigured\": true"));
    assert!(bundle.contains(&format!(
        "\"sqliteUserVersion\": {}",
        mimir_lib::db::LATEST_SCHEMA_VERSION
    )));
    assert!(bundle.contains("\"command\": \"sync_webdav_now\""));
    assert!(bundle.contains("\"category\": \"EXTERNAL\""));
    assert!(bundle.contains("\"sourceLoc\": \"ipc\""));
    assert!(bundle.contains("\"command\": \"list_books\""));
    assert!(!bundle.contains("sk-ultra-secret-llm-key-987654"));
    assert!(!bundle.contains("webdav_super_secret_pw"));
    assert!(!bundle.contains("davuser"));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn record_ipc_trace_is_registered_after_the_existing_commands() {
    let lib_rs = include_str!("../src/lib.rs");
    let (_, after_macro) = lib_rs
        .split_once("tauri::generate_handler![")
        .expect("generate_handler! macro must exist");
    let (handler, _) = after_macro
        .split_once("])")
        .expect("generate_handler! must be closed");
    let registered: Vec<&str> = handler
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .map(|line| line.trim_end_matches(','))
        .collect();

    // 138 + 2 dev directory commands (open_data_dir_cmd, open_logs_dir_cmd) = 140.
    assert_eq!(registered.len(), 140);
    assert_eq!(
        registered[0],
        "commands::listening::import_listening_material"
    );
    assert!(registered.contains(&"features::dev::commands::clear_dev_traces"));
    assert!(registered.contains(&"features::dev::commands::record_ipc_trace"));
    assert!(registered.contains(&"features::plugins::commands::list_installed_plugins"));
    assert!(registered.contains(&"features::vocab::commands::import_vocab_passages"));
    assert!(registered.contains(&"features::vocab::commands::submit_vocab_dictation"));
    assert!(registered.contains(&"features::dev::commands::run_dev_diagnostics_cmd"));
    assert!(registered.contains(&"commands::speaking::send_free_talk_stream"));
}
