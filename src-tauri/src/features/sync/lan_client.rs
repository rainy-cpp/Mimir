//! LAN sync client: connects to a hosting peer using `host:port` + 6-digit PIN
//! and executes the 4-phase bidirectional sync (handshake -> gzip JSON merge ->
//! optional 64 KB streaming asset exchange -> done).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use mimir_core::sync_merge::SyncSnapshot;
use reqwest::header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use crate::db::repo_settings::{get_or_create_device_id, set_setting, KEY_LAST_SYNC_AT};
use crate::db::repo_sync::{apply_snapshot, export_snapshot};
use crate::db::{Database, LATEST_SCHEMA_VERSION};
use crate::error::{AppError, AppResult};

use super::lan_assets::{
    index_local_assets_with_db, link_material_audio_paths, received_asset_path, STREAM_CHUNK_BYTES,
};
use super::lan_server::{
    compute_pin_hmac, HandshakeResponse, HEADER_ASSET_KIND, HEADER_AUTH, HEADER_MATERIAL_IDS,
    HEADER_PIN, HEADER_SCHEMA,
};

const CLIENT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CLIENT_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncProgress {
    pub phase: String,
    pub message: String,
    pub current: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncReport {
    pub peer_name: String,
    pub synced_at: i64,
    pub materials_merged: i64,
    pub cards_merged: i64,
    pub review_logs_merged: i64,
    pub scratchpad_merged: i64,
    pub vocab_words_merged: i64,
    pub annotations_merged: i64,
    pub analyzed_sentences_merged: i64,
    pub assets_downloaded: usize,
    pub assets_uploaded: usize,
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChallengeResponse {
    nonce: String,
}

fn attach_auth(
    req: reqwest::RequestBuilder,
    pin: &str,
    nonce: Option<&str>,
    method: &str,
    path: &str,
) -> reqwest::RequestBuilder {
    match nonce {
        Some(n) if !n.is_empty() => req.header(HEADER_AUTH, compute_pin_hmac(pin, n, method, path)),
        _ => req.header(HEADER_PIN, pin),
    }
}

fn normalize_host_addr(raw: &str) -> AppResult<String> {
    let trimmed = raw
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(AppError::validation(
            "请输入对方设备地址（例如 192.168.1.8:54321）",
        ));
    }
    let Some((host, port_str)) = trimmed.rsplit_once(':') else {
        return Err(AppError::validation(
            "地址格式应为 IP:端口（例如 192.168.1.8:54321）",
        ));
    };
    let port: u16 = port_str
        .trim()
        .parse()
        .map_err(|_| AppError::validation("端口号无效，请检查地址"))?;
    if host.trim().is_empty() || port == 0 {
        return Err(AppError::validation("IP 或端口不能为空"));
    }
    Ok(format!("http://{}:{port}", host.trim()))
}

fn parse_error_message(status: u16, body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<ErrorBody>(body) {
        if let Some(msg) = parsed.error {
            if !msg.trim().is_empty() {
                return msg;
            }
        }
    }
    match status {
        403 => "配对码不正确或会话已关闭".to_string(),
        409 => "两端软件版本不一致，请先更新后再同步".to_string(),
        _ => format!("对方设备返回异常（HTTP {status}）"),
    }
}

fn snapshot_counts(snapshot: &SyncSnapshot) -> (i64, i64, i64, i64, i64, i64, i64) {
    (
        snapshot.materials.len() as i64,
        snapshot.fsrs_cards.len() as i64,
        snapshot.review_logs.len() as i64,
        snapshot.scratchpad_notes.len() as i64,
        snapshot.vocab_words.len() as i64,
        snapshot.reading_annotations.len() as i64,
        snapshot.analyzed_sentences.len() as i64,
    )
}

pub async fn connect_and_sync<F>(
    db: &Database,
    data_dir: &Path,
    host_addr: &str,
    pin: &str,
    include_assets: bool,
    on_progress: F,
) -> AppResult<LanSyncReport>
where
    F: Fn(LanSyncProgress) + Send + Sync,
{
    let base_url = normalize_host_addr(host_addr)?;
    let pin = pin.trim();
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::validation("请输入 6 位数字配对码"));
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CLIENT_CONNECT_TIMEOUT)
        .timeout(CLIENT_REQUEST_TIMEOUT)
        .build()
        .map_err(|e| AppError::coded("LAN_CLIENT_ERR", format!("初始化连接失败：{e}")))?;

    // Phase 0: Fetch session challenge nonce so the PIN is never sent in plaintext over LAN.
    let challenge_nonce: Option<String> = match client
        .get(format!("{base_url}/api/lan/challenge"))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => resp
            .json::<ChallengeResponse>()
            .await
            .ok()
            .map(|c| c.nonce)
            .filter(|n| !n.is_empty()),
        _ => None,
    };

    // Phase 1: Handshake & version gate.
    on_progress(LanSyncProgress {
        phase: "handshake".into(),
        message: "正在连接对方设备…".into(),
        current: 0,
        total: 0,
    });
    let hs_path = "/api/lan/handshake";
    let hs_resp = attach_auth(
        client.get(format!("{base_url}{hs_path}")),
        pin,
        challenge_nonce.as_deref(),
        "GET",
        hs_path,
    )
    .header(HEADER_SCHEMA, LATEST_SCHEMA_VERSION.to_string())
    .send()
    .await
    .map_err(|e| AppError::coded("LAN_CONNECT_FAILED", format!("无法连接对方设备：{e}")))?;
    let hs_status = hs_resp.status();
    let hs_body = hs_resp.text().await.unwrap_or_default();
    if !hs_status.is_success() {
        return Err(AppError::coded(
            "LAN_HANDSHAKE_FAILED",
            parse_error_message(hs_status.as_u16(), &hs_body),
        ));
    }
    let handshake: HandshakeResponse = serde_json::from_str(&hs_body)
        .map_err(|e| AppError::coded("LAN_HANDSHAKE_FAILED", format!("握手响应格式异常：{e}")))?;

    // Phase 2: Export local snapshot (release DB lock before await!), gzip, POST, apply merged.
    on_progress(LanSyncProgress {
        phase: "merging".into(),
        message: "正在合并学习记录…".into(),
        current: 0,
        total: 0,
    });
    let now_ms = crate::clock::now_ms();
    let local_snapshot = db.with_read(|conn| {
        let device_id = get_or_create_device_id(conn)?;
        export_snapshot(conn, &device_id, now_ms)
    })?;
    let before_counts = snapshot_counts(&local_snapshot);

    let local_json = serde_json::to_vec(&local_snapshot)
        .map_err(|e| AppError::coded("LAN_ENCODE_FAILED", format!("序列化学习记录失败：{e}")))?;
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&local_json)
        .map_err(|e| AppError::coded("LAN_ENCODE_FAILED", format!("压缩学习记录失败：{e}")))?;
    let gz_body = enc
        .finish()
        .map_err(|e| AppError::coded("LAN_ENCODE_FAILED", format!("完成压缩失败：{e}")))?;

    let data_path = "/api/lan/data";
    let data_resp = attach_auth(
        client.post(format!("{base_url}{data_path}")),
        pin,
        challenge_nonce.as_deref(),
        "POST",
        data_path,
    )
    .header(CONTENT_TYPE, "application/json; charset=utf-8")
    .header(CONTENT_ENCODING, "gzip")
    .header(CONTENT_LENGTH, gz_body.len())
    .body(gz_body)
    .send()
    .await
    .map_err(|e| AppError::coded("LAN_DATA_FAILED", format!("发送学习记录失败：{e}")))?;

    let data_status = data_resp.status();
    let is_gzip = data_resp
        .headers()
        .get(CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("gzip"));
    let data_bytes = data_resp
        .bytes()
        .await
        .map_err(|e| AppError::coded("LAN_DATA_FAILED", format!("读取合并结果失败：{e}")))?;
    if !data_status.is_success() {
        let text = String::from_utf8_lossy(&data_bytes);
        return Err(AppError::coded(
            "LAN_DATA_FAILED",
            parse_error_message(data_status.as_u16(), &text),
        ));
    }

    let merged_json = if is_gzip {
        let mut dec = GzDecoder::new(data_bytes.as_ref());
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .map_err(|e| AppError::coded("LAN_DATA_FAILED", format!("解压合并结果失败：{e}")))?;
        out
    } else {
        data_bytes.to_vec()
    };
    let merged: SyncSnapshot = serde_json::from_slice(&merged_json)
        .map_err(|e| AppError::coded("LAN_DATA_FAILED", format!("解析合并结果失败：{e}")))?;

    let after_counts = snapshot_counts(&merged);

    db.transaction(|tx| {
        apply_snapshot(tx, &merged)?;
        set_setting(tx, KEY_LAST_SYNC_AT, &now_ms.to_string())?;
        Ok(())
    })?;

    // Phase 3: Optional streaming asset exchange by SHA-256 diff.
    let mut assets_downloaded = 0usize;
    let mut assets_uploaded = 0usize;
    if include_assets {
        let (local_map, local_metas) = index_local_assets_with_db(data_dir, db);
        let remote_hashes: HashSet<&str> =
            handshake.assets.iter().map(|a| a.sha256.as_str()).collect();

        // If an asset already exists locally by SHA-256, still backfill any newly
        // synced remote-only material rows whose `audio_path` is empty.
        for asset in &handshake.assets {
            if !asset.material_ids.is_empty() {
                if let Some(existing_path) = local_map.get(&asset.sha256) {
                    let _ = link_material_audio_paths(db, &asset.material_ids, existing_path);
                }
            }
        }

        let to_download: Vec<_> = handshake
            .assets
            .iter()
            .filter(|a| !local_map.contains_key(&a.sha256))
            .collect();
        let to_upload: Vec<_> = local_metas
            .iter()
            .filter(|a| !remote_hashes.contains(a.sha256.as_str()))
            .collect();
        let total = to_download.len() + to_upload.len();
        let mut idx = 0usize;

        for asset in to_download {
            idx += 1;
            on_progress(LanSyncProgress {
                phase: "assets".into(),
                message: format!("正在接收素材 ({idx}/{total})：{}", asset.filename),
                current: idx,
                total,
            });
            let asset_path = format!("/api/lan/asset/{}", asset.sha256);
            let resp = attach_auth(
                client.get(format!("{base_url}{asset_path}")),
                pin,
                challenge_nonce.as_deref(),
                "GET",
                &asset_path,
            )
            .send()
            .await
            .map_err(|e| AppError::coded("LAN_ASSET_FAILED", format!("下载素材失败：{e}")))?;
            if !resp.status().is_success() {
                continue;
            }
            let len = resp.content_length().unwrap_or(asset.size);
            let dest = received_asset_path(data_dir, &asset.sha256, &asset.kind);
            if stream_response_to_asset(resp, &asset.sha256, len, &dest)
                .await
                .is_ok()
            {
                if !asset.material_ids.is_empty() {
                    let _ = link_material_audio_paths(db, &asset.material_ids, &dest);
                }
                assets_downloaded += 1;
            }
        }

        let local_map_ref: HashMap<&str, &PathBuf> =
            local_map.iter().map(|(k, v)| (k.as_str(), v)).collect();
        for asset in to_upload {
            let Some(path) = local_map_ref.get(asset.sha256.as_str()) else {
                continue;
            };
            idx += 1;
            on_progress(LanSyncProgress {
                phase: "assets".into(),
                message: format!("正在发送素材 ({idx}/{total})：{}", asset.filename),
                current: idx,
                total,
            });
            let Ok(file) = tokio::fs::File::open(*path).await else {
                continue;
            };
            let body_stream = futures_util::stream::unfold(file, |mut f| async move {
                let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
                match f.read(&mut buf).await {
                    Ok(0) => None,
                    Ok(n) => {
                        buf.truncate(n);
                        Some((Ok::<_, std::io::Error>(buf), f))
                    }
                    Err(e) => Some((Err(e), f)),
                }
            });
            let upload_path = format!("/api/lan/asset/{}", asset.sha256);
            let mut req = attach_auth(
                client.post(format!("{base_url}{upload_path}")),
                pin,
                challenge_nonce.as_deref(),
                "POST",
                &upload_path,
            )
            .header(HEADER_ASSET_KIND, asset.kind.as_str())
            .header(CONTENT_LENGTH, asset.size);
            if !asset.material_ids.is_empty() {
                req = req.header(HEADER_MATERIAL_IDS, asset.material_ids.join(","));
            }
            if let Ok(resp) = req
                .body(reqwest::Body::wrap_stream(body_stream))
                .send()
                .await
            {
                if resp.status().is_success() {
                    assets_uploaded += 1;
                }
            }
        }
    }

    // Phase 4: Notify host to shut down cleanly.
    let done_path = "/api/lan/done";
    let _ = attach_auth(
        client.post(format!("{base_url}{done_path}")),
        pin,
        challenge_nonce.as_deref(),
        "POST",
        done_path,
    )
    .send()
    .await;

    let report = LanSyncReport {
        peer_name: handshake.device_name,
        synced_at: now_ms,
        materials_merged: (after_counts.0 - before_counts.0).max(0),
        cards_merged: (after_counts.1 - before_counts.1).max(0),
        review_logs_merged: (after_counts.2 - before_counts.2).max(0),
        scratchpad_merged: (after_counts.3 - before_counts.3).max(0),
        vocab_words_merged: (after_counts.4 - before_counts.4).max(0),
        annotations_merged: (after_counts.5 - before_counts.5).max(0),
        analyzed_sentences_merged: (after_counts.6 - before_counts.6).max(0),
        assets_downloaded,
        assets_uploaded,
    };

    on_progress(LanSyncProgress {
        phase: "done".into(),
        message: "同步完成".into(),
        current: 0,
        total: 0,
    });
    Ok(report)
}

/// Stream a `reqwest::Response` straight to `<dest>.tmp` while verifying SHA-256.
async fn stream_response_to_asset(
    mut response: reqwest::Response,
    expected_sha256: &str,
    _expected_len: u64,
    dest: &Path,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncWriteExt;

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建素材目录失败：{e}"))?;
    }
    let tmp_path = dest.with_extension("tmp");
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|e| format!("创建临时素材文件失败：{e}"))?;
    let mut hasher = Sha256::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("读取素材流失败：{e}"))?
    {
        if !chunk.is_empty() {
            hasher.update(&chunk);
            if let Err(e) = file.write_all(&chunk).await {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(format!("写入临时素材文件失败：{e}"));
            }
        }
    }
    if let Err(e) = file.flush().await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(format!("刷新临时素材文件失败：{e}"));
    }
    drop(file);
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err("素材 SHA-256 校验失败".to_string());
    }
    tokio::fs::rename(&tmp_path, dest)
        .await
        .map_err(|e| format!("保存素材文件失败：{e}"))?;
    Ok(())
}
