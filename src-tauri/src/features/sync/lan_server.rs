//! On-demand ephemeral HTTP/1.1 LAN sync host server.
//!
//! Zero background threads when idle; binds `0.0.0.0:0` only while hosting.
//! Auto-destroys via `CancellationToken` on:
//! - 3 consecutive wrong `X-Mimir-Pin` attempts (brute-force lock)
//! - `POST /api/lan/done` (after 300 ms grace)
//! - 5 minutes idle timeout
//! - manual `stop_lan_sync_host`

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use mimir_core::sync_merge::{merge_snapshots, MergeStats, SyncSnapshot};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use crate::db::repo_settings::{get_or_create_device_id, set_setting, KEY_LAST_SYNC_AT};
use crate::db::repo_sync::{apply_snapshot, export_snapshot};
use crate::db::{Database, LATEST_SCHEMA_VERSION};

use super::lan_assets::{
    index_local_assets_with_db, is_valid_sha256_hex, link_material_audio_paths,
    received_asset_path, send_file_stream, write_asset_stream_verified, LanAssetMeta,
};

pub const HEADER_PIN: &str = "x-mimir-pin";
pub const HEADER_AUTH: &str = "x-mimir-auth";
pub const HEADER_SCHEMA: &str = "x-mimir-schema";
pub const HEADER_ASSET_KIND: &str = "x-mimir-asset-kind";
pub const HEADER_MATERIAL_IDS: &str = "x-mimir-material-ids";
const MAX_WRONG_PIN_ATTEMPTS: usize = 3;
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
const CONNECTION_IO_TIMEOUT: Duration = Duration::from_secs(30);
const INITIAL_BODY_CAP_BYTES: usize = 256 * 1024;
const MAX_JSON_GZIP_BYTES: usize = 64 * 1024 * 1024;
const MAX_ASSET_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandshakeResponse {
    pub device_id: String,
    pub device_name: String,
    pub schema_version: u32,
    pub assets: Vec<LanAssetMeta>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanServerEvent {
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<LanHostStats>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanHostStats {
    pub materials_merged: i64,
    pub dictation_logs_merged: i64,
    pub cards_merged: i64,
    pub cards_updated: i64,
    pub review_logs_merged: i64,
    pub scratchpad_merged: i64,
    pub vocab_words_merged: i64,
    pub annotations_merged: i64,
    pub analyzed_sentences_merged: i64,
}

impl From<MergeStats> for LanHostStats {
    fn from(s: MergeStats) -> Self {
        Self {
            materials_merged: s.materials_added,
            dictation_logs_merged: s.dictation_logs_added,
            cards_merged: s.cards_added,
            cards_updated: s.cards_updated,
            review_logs_merged: s.review_logs_added,
            scratchpad_merged: s.scratchpad_merged,
            vocab_words_merged: s.vocab_words_merged,
            annotations_merged: s.annotations_merged,
            analyzed_sentences_merged: s.analyzed_sentences_merged,
        }
    }
}

/// RFC 2104 HMAC-SHA256 using the 6-digit PIN as key over `nonce:method:path`.
/// Prevents plaintext PIN transmission over untrusted LAN / Wi-Fi networks.
pub fn compute_pin_hmac(pin: &str, nonce: &str, method: &str, path: &str) -> String {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    let key_bytes = pin.as_bytes();
    if key_bytes.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key_bytes);
        if let Some(dst) = key_block.get_mut(..digest.len()) {
            dst.copy_from_slice(&digest);
        }
    } else if let Some(dst) = key_block.get_mut(..key_bytes.len()) {
        dst.copy_from_slice(key_bytes);
    }

    let mut o_key_pad = [0x5cu8; BLOCK_SIZE];
    let mut i_key_pad = [0x36u8; BLOCK_SIZE];
    for (i, &kb) in key_block.iter().enumerate() {
        if let Some(o) = o_key_pad.get_mut(i) {
            *o ^= kb;
        }
        if let Some(ip) = i_key_pad.get_mut(i) {
            *ip ^= kb;
        }
    }

    let mut inner = Sha256::new();
    inner.update(i_key_pad);
    inner.update(nonce.as_bytes());
    inner.update(b":");
    inner.update(method.as_bytes());
    inner.update(b":");
    inner.update(path.as_bytes());
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_key_pad);
    outer.update(inner_hash);
    hex::encode(outer.finalize())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn generate_pin() -> String {
    let bytes = *uuid::Uuid::new_v4().as_bytes();
    let num = match bytes.get(..4) {
        Some(&[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]),
        _ => 123_456,
    };
    let pin = 100_000 + (num % 900_000);
    format!("{pin:06}")
}

pub struct RunningLanServer {
    pub port: u16,
    pub pin: String,
    pub cancel: CancellationToken,
    pub wrong_attempts: Arc<AtomicUsize>,
}

struct ServerShared {
    db: Database,
    data_dir: PathBuf,
    device_id: String,
    device_name: String,
    pin: String,
    challenge_nonce: String,
    include_assets: bool,
    assets_map: HashMap<String, PathBuf>,
    assets_meta: Vec<LanAssetMeta>,
    wrong_attempts: Arc<AtomicUsize>,
    cancel: CancellationToken,
    last_activity: Mutex<std::time::Instant>,
    on_event: Arc<dyn Fn(LanServerEvent) + Send + Sync>,
}

pub async fn start_ephemeral_server<F>(
    db: Database,
    data_dir: PathBuf,
    device_id: String,
    device_name: String,
    include_assets: bool,
    on_event: F,
    cancel: CancellationToken,
) -> Result<RunningLanServer, String>
where
    F: Fn(LanServerEvent) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("0.0.0.0:0")
        .await
        .map_err(|e| format!("无法启动局域网临时端口：{e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("无法读取监听端口：{e}"))?
        .port();
    let pin = generate_pin();
    let challenge_nonce = uuid::Uuid::new_v4().simple().to_string();
    let (assets_map, assets_meta) = if include_assets {
        index_local_assets_with_db(&data_dir, &db)
    } else {
        (HashMap::new(), Vec::new())
    };
    let wrong_attempts = Arc::new(AtomicUsize::new(0));
    let shared = Arc::new(ServerShared {
        db,
        data_dir,
        device_id,
        device_name,
        pin: pin.clone(),
        challenge_nonce,
        include_assets,
        assets_map,
        assets_meta,
        wrong_attempts: Arc::clone(&wrong_attempts),
        cancel: cancel.clone(),
        last_activity: Mutex::new(std::time::Instant::now()),
        on_event: Arc::new(on_event),
    });

    // Accept loop + 5-minute idle watchdog.
    let srv_cancel = cancel.clone();
    tokio::spawn(async move {
        let mut watchdog = tokio::time::interval(Duration::from_secs(30));
        watchdog.tick().await;
        loop {
            tokio::select! {
                biased;
                _ = srv_cancel.cancelled() => break,
                _ = watchdog.tick() => {
                    let idle = shared
                        .last_activity
                        .lock()
                        .map(|t| t.elapsed() >= IDLE_TIMEOUT)
                        .unwrap_or(false);
                    if idle {
                        (shared.on_event)(LanServerEvent {
                            kind: "closed".into(),
                            message: "超过 5 分钟未连接，已自动关闭".into(),
                            stats: None,
                        });
                        shared.cancel.cancel();
                        break;
                    }
                }
                accepted = listener.accept() => {
                    if let Ok((stream, _peer)) = accepted {
                        if let Ok(mut t) = shared.last_activity.lock() {
                            *t = std::time::Instant::now();
                        }
                        let st = Arc::clone(&shared);
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, st).await;
                        });
                    }
                }
            }
        }
    });

    Ok(RunningLanServer {
        port,
        pin,
        cancel,
        wrong_attempts,
    })
}

async fn handle_connection(stream: TcpStream, shared: Arc<ServerShared>) -> Result<(), String> {
    let mut reader = BufReader::new(stream);

    // 1. Read request line with bounded per-connection timeout.
    let mut req_line = String::new();
    let read_n = tokio::time::timeout(CONNECTION_IO_TIMEOUT, reader.read_line(&mut req_line))
        .await
        .map_err(|_| "读取请求行超时".to_string())?
        .map_err(|e| e.to_string())?;
    if read_n == 0 {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_ascii_uppercase();
    let path = parts.next().unwrap_or_default().to_string();

    // 2. Read headers (bounded at 128 headers, single 30s deadline for header block).
    let mut headers: HashMap<String, String> = HashMap::new();
    tokio::time::timeout(CONNECTION_IO_TIMEOUT, async {
        for _ in 0..128 {
            let mut line = String::new();
            let n = reader
                .read_line(&mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|_| "读取请求头超时".to_string())??;

    // 3. Challenge endpoint returns session nonce without requiring PIN.
    if method == "GET" && path == "/api/lan/challenge" {
        if shared.cancel.is_cancelled() {
            return write_json_response(
                &mut reader,
                403,
                "Forbidden",
                r#"{"error":"配对会话已关闭"}"#,
            )
            .await;
        }
        let body = serde_json::json!({ "nonce": shared.challenge_nonce }).to_string();
        return write_json_response(&mut reader, 200, "OK", &body).await;
    }

    // 4. Validate HMAC-SHA256 signature (`X-Mimir-Auth`, preferred) or legacy `X-Mimir-Pin`
    //    (3 wrong attempts => self-destruct).
    if shared.cancel.is_cancelled() {
        return write_json_response(
            &mut reader,
            403,
            "Forbidden",
            r#"{"error":"配对会话已关闭"}"#,
        )
        .await;
    }
    let auth_ok = if let Some(sig) = headers.get(HEADER_AUTH) {
        let expected = compute_pin_hmac(&shared.pin, &shared.challenge_nonce, &method, &path);
        constant_time_eq(sig.trim(), &expected)
    } else {
        let provided_pin = headers.get(HEADER_PIN).map(String::as_str).unwrap_or("");
        constant_time_eq(provided_pin, &shared.pin)
    };
    if !auth_ok {
        let attempts = shared.wrong_attempts.fetch_add(1, Ordering::AcqRel) + 1;
        if attempts >= MAX_WRONG_PIN_ATTEMPTS {
            (shared.on_event)(LanServerEvent {
                kind: "locked".into(),
                message: "配对码连续输错 3 次，已自动关闭等待连接，请重新发起".into(),
                stats: None,
            });
            shared.cancel.cancel();
            return write_json_response(
                &mut reader,
                403,
                "Forbidden",
                r#"{"error":"配对码错误次数过多，服务已自动关闭，请重新发起"}"#,
            )
            .await;
        }
        let remain = MAX_WRONG_PIN_ATTEMPTS.saturating_sub(attempts);
        let body = format!(r#"{{"error":"配对码不正确，还剩 {remain} 次机会"}}"#);
        return write_json_response(&mut reader, 403, "Forbidden", &body).await;
    }

    // Reset wrong-attempt counter on valid PIN.
    shared.wrong_attempts.store(0, Ordering::Release);

    let content_length: u64 = headers
        .get("content-length")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);

    // 4. Dispatch endpoints.
    match (method.as_str(), path.as_str()) {
        ("GET", "/api/lan/handshake") => {
            let peer_schema = headers
                .get(HEADER_SCHEMA)
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            if peer_schema != LATEST_SCHEMA_VERSION {
                return write_json_response(
                    &mut reader,
                    409,
                    "Conflict",
                    r#"{"error":"两端软件版本不一致，请先更新后再同步"}"#,
                )
                .await;
            }
            let payload = HandshakeResponse {
                device_id: shared.device_id.clone(),
                device_name: shared.device_name.clone(),
                schema_version: LATEST_SCHEMA_VERSION,
                assets: if shared.include_assets {
                    shared.assets_meta.clone()
                } else {
                    Vec::new()
                },
            };
            let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
            write_json_response(&mut reader, 200, "OK", &json).await
        }

        ("POST", "/api/lan/data") => {
            let target_len = usize::try_from(content_length).unwrap_or(usize::MAX);
            if target_len > MAX_JSON_GZIP_BYTES {
                return write_json_response(
                    &mut reader,
                    413,
                    "Payload Too Large",
                    r#"{"error":"同步数据过大"}"#,
                )
                .await;
            }
            let mut body = Vec::with_capacity(target_len.min(INITIAL_BODY_CAP_BYTES));
            let mut limited = (&mut reader).take(content_length);
            let read_bytes =
                tokio::time::timeout(CONNECTION_IO_TIMEOUT, limited.read_to_end(&mut body))
                    .await
                    .map_err(|_| "读取对端数据超时".to_string())?
                    .map_err(|e| format!("读取对端数据失败：{e}"))?;
            if read_bytes as u64 != content_length {
                return write_json_response(
                    &mut reader,
                    400,
                    "Bad Request",
                    r#"{"error":"对端数据传输不完整"}"#,
                )
                .await;
            }

            let is_gzip = headers
                .get("content-encoding")
                .is_some_and(|v| v.eq_ignore_ascii_case("gzip"));
            let remote_json = if is_gzip {
                let mut dec = GzDecoder::new(body.as_slice());
                let mut out = Vec::new();
                dec.read_to_end(&mut out)
                    .map_err(|e| format!("解压对端数据失败：{e}"))?;
                out
            } else {
                body
            };
            let remote_snapshot: SyncSnapshot = match serde_json::from_slice(&remote_json) {
                Ok(s) => s,
                Err(e) => {
                    let msg = format!(r#"{{"error":"无法解析对端学习记录：{e}"}}"#);
                    return write_json_response(&mut reader, 400, "Bad Request", &msg).await;
                }
            };

            let now_ms = crate::clock::now_ms();
            let merged_result = shared.db.transaction(|tx| {
                let device_id = get_or_create_device_id(tx)?;
                let local_snapshot = export_snapshot(tx, &device_id, now_ms)?;
                let outcome = merge_snapshots(&local_snapshot, &remote_snapshot)
                    .map_err(|e| crate::error::AppError::validation(e.to_string()))?;
                apply_snapshot(tx, &outcome.snapshot)?;
                set_setting(tx, KEY_LAST_SYNC_AT, &now_ms.to_string())?;
                Ok(outcome)
            });

            let outcome = match merged_result {
                Ok(o) => o,
                Err(e) => {
                    let msg = serde_json::json!({ "error": e.user_message() }).to_string();
                    return write_json_response(&mut reader, 409, "Conflict", &msg).await;
                }
            };

            (shared.on_event)(LanServerEvent {
                kind: "merged".into(),
                message: "已合并学习记录".into(),
                stats: Some(outcome.stats.into()),
            });

            let merged_json = serde_json::to_vec(&outcome.snapshot)
                .map_err(|e| format!("序列化合并结果失败：{e}"))?;
            let mut enc = GzEncoder::new(Vec::new(), Compression::default());
            enc.write_all(&merged_json)
                .map_err(|e| format!("压缩合并结果失败：{e}"))?;
            let gz_bytes = enc.finish().map_err(|e| format!("完成压缩失败：{e}"))?;

            write_binary_response(
                &mut reader,
                200,
                "OK",
                "application/json; charset=utf-8",
                Some("gzip"),
                &gz_bytes,
            )
            .await
        }

        ("GET", p) if p.starts_with("/api/lan/asset/") => {
            let hash = p.trim_start_matches("/api/lan/asset/");
            if !is_valid_sha256_hex(hash) {
                return write_json_response(
                    &mut reader,
                    400,
                    "Bad Request",
                    r#"{"error":"素材哈希无效"}"#,
                )
                .await;
            }
            let Some(file_path) = shared.assets_map.get(hash) else {
                return write_json_response(
                    &mut reader,
                    404,
                    "Not Found",
                    r#"{"error":"未找到对应素材"}"#,
                )
                .await;
            };
            let size = tokio::fs::metadata(file_path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
            );
            let stream = reader.get_mut();
            tokio::time::timeout(CONNECTION_IO_TIMEOUT, stream.write_all(head.as_bytes()))
                .await
                .map_err(|_| "写入素材响应头超时".to_string())?
                .map_err(|e| e.to_string())?;
            send_file_stream(stream, file_path).await?;
            Ok(())
        }

        ("POST", p) if p.starts_with("/api/lan/asset/") => {
            let hash = p.trim_start_matches("/api/lan/asset/");
            if !is_valid_sha256_hex(hash) || content_length > MAX_ASSET_BYTES {
                return write_json_response(
                    &mut reader,
                    400,
                    "Bad Request",
                    r#"{"error":"素材参数无效或文件过大"}"#,
                )
                .await;
            }
            let kind = headers
                .get(HEADER_ASSET_KIND)
                .map(String::as_str)
                .unwrap_or("md");
            let dest = received_asset_path(&shared.data_dir, hash, kind);
            if let Err(err) =
                write_asset_stream_verified(&mut reader, hash, content_length, &dest).await
            {
                let msg = serde_json::json!({ "error": err }).to_string();
                return write_json_response(&mut reader, 400, "Bad Request", &msg).await;
            }
            if let Some(raw_ids) = headers.get(HEADER_MATERIAL_IDS) {
                let material_ids: Vec<String> = raw_ids
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                if !material_ids.is_empty() {
                    let _ = link_material_audio_paths(&shared.db, &material_ids, &dest);
                }
            }
            write_json_response(&mut reader, 200, "OK", r#"{"ok":true}"#).await
        }

        ("POST", "/api/lan/done") => {
            let _ = write_json_response(&mut reader, 200, "OK", r#"{"ok":true}"#).await;
            (shared.on_event)(LanServerEvent {
                kind: "done".into(),
                message: "同步完成，正在关闭临时服务".into(),
                stats: None,
            });
            let c = shared.cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                c.cancel();
            });
            Ok(())
        }

        _ => write_json_response(&mut reader, 404, "Not Found", r#"{"error":"接口不存在"}"#).await,
    }
}

async fn write_json_response(
    reader: &mut BufReader<TcpStream>,
    status: u16,
    reason: &str,
    json: &str,
) -> Result<(), String> {
    write_binary_response(
        reader,
        status,
        reason,
        "application/json; charset=utf-8",
        None,
        json.as_bytes(),
    )
    .await
}

async fn write_binary_response(
    reader: &mut BufReader<TcpStream>,
    status: u16,
    reason: &str,
    content_type: &str,
    content_encoding: Option<&str>,
    body: &[u8],
) -> Result<(), String> {
    let enc_hdr = match content_encoding {
        Some(enc) => format!("Content-Encoding: {enc}\r\n"),
        None => String::new(),
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\n{enc_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let stream = reader.get_mut();
    tokio::time::timeout(CONNECTION_IO_TIMEOUT, async {
        stream
            .write_all(head.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stream.write_all(body).await.map_err(|e| e.to_string())?;
        stream.flush().await.map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    })
    .await
    .map_err(|_| "写入响应超时".to_string())??;
    Ok(())
}
