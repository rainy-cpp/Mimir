//! Optional asset indexing and safe 64 KB streaming storage for LAN sync
//! (`.md` and `.mp3` files hashed with SHA-256).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::db::Database;

pub const STREAM_CHUNK_BYTES: usize = 64 * 1024;
pub const ASSET_IO_TIMEOUT: Duration = Duration::from_secs(30);
const ALLOWED_EXTS: &[&str] = &["md", "mp3", "srt", "wav", "m4a", "aac", "ogg", "flac"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanAssetMeta {
    pub sha256: String,
    pub filename: String,
    pub size: u64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub material_ids: Vec<String>,
}

pub fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ' '))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "asset.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sha256_file(path: &Path) -> Option<(String, u64)> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
        }
    }
    Some((hex::encode(hasher.finalize()), size))
}

fn scan_dir(dir: &Path, map: &mut HashMap<String, PathBuf>, out: &mut Vec<LanAssetMeta>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir(&path, map, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !ALLOWED_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some((sha256, size)) = sha256_file(&path) else {
            continue;
        };
        if map.contains_key(&sha256) {
            continue;
        }
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(sanitize_filename)
            .unwrap_or_else(|| format!("{sha256}.{ext}"));
        map.insert(sha256.clone(), path);
        out.push(LanAssetMeta {
            sha256,
            filename,
            size,
            kind: ext,
            material_ids: Vec::new(),
        });
    }
}

/// Scan `materials/`, `books/`, and `lan_assets/` under `data_dir`.
pub fn index_local_assets(data_dir: &Path) -> (HashMap<String, PathBuf>, Vec<LanAssetMeta>) {
    let mut map = HashMap::new();
    let mut metas = Vec::new();
    for sub in ["materials", "books", "lan_assets"] {
        let dir = data_dir.join(sub);
        if dir.is_dir() {
            scan_dir(&dir, &mut map, &mut metas);
        }
    }
    metas.sort_by(|a, b| a.sha256.cmp(&b.sha256));
    (map, metas)
}

/// Scan local assets and attach associated `materials.id` values for each audio file
/// so receiving peers can automatically backfill `materials.audio_path`.
pub fn index_local_assets_with_db(
    data_dir: &Path,
    db: &Database,
) -> (HashMap<String, PathBuf>, Vec<LanAssetMeta>) {
    let (mut map, mut metas) = index_local_assets(data_dir);
    let material_rows: Vec<(String, String)> = db
        .with_read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, audio_path FROM materials WHERE COALESCE(audio_path, '') <> ''",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap_or_default();

    let mut meta_idx_by_hash: HashMap<String, usize> = metas
        .iter()
        .enumerate()
        .map(|(idx, meta)| (meta.sha256.clone(), idx))
        .collect();

    for (material_id, audio_path_raw) in material_rows {
        let trimmed = audio_path_raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let raw_path = PathBuf::from(trimmed);
        let path = if raw_path.is_absolute() {
            raw_path
        } else {
            data_dir.join(raw_path)
        };
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !ALLOWED_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some((sha256, size)) = sha256_file(&path) else {
            continue;
        };
        if let Some(&idx) = meta_idx_by_hash.get(&sha256) {
            if let Some(meta) = metas.get_mut(idx) {
                if !meta.material_ids.contains(&material_id) {
                    meta.material_ids.push(material_id);
                }
            }
        } else {
            let filename = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(sanitize_filename)
                .unwrap_or_else(|| format!("{sha256}.{ext}"));
            let idx = metas.len();
            map.insert(sha256.clone(), path);
            meta_idx_by_hash.insert(sha256.clone(), idx);
            metas.push(LanAssetMeta {
                sha256,
                filename,
                size,
                kind: ext,
                material_ids: vec![material_id],
            });
        }
    }

    for meta in &mut metas {
        meta.material_ids.sort();
        meta.material_ids.dedup();
    }
    metas.sort_by(|a, b| a.sha256.cmp(&b.sha256));
    (map, metas)
}

/// Backfill `materials.audio_path` for remote-only synced materials (`audio_path = ''`)
/// once their corresponding asset file is verified on local disk.
pub fn link_material_audio_paths(db: &Database, material_ids: &[String], dest: &Path) -> usize {
    if material_ids.is_empty() || !dest.is_file() {
        return 0;
    }
    let audio_path = dest.to_string_lossy().into_owned();
    db.with_write(|conn| {
        let mut updated = 0usize;
        for raw_id in material_ids {
            let id = raw_id.trim();
            if id.is_empty() {
                continue;
            }
            let affected = conn.execute(
                "UPDATE materials
                    SET audio_path = ?2
                  WHERE id = ?1 AND COALESCE(audio_path, '') = ''",
                params![id, audio_path],
            )?;
            updated = updated.saturating_add(affected);
        }
        Ok(updated)
    })
    .unwrap_or(0)
}

/// Target folder for received LAN assets (`<data_dir>/lan_assets/`).
pub fn received_asset_path(data_dir: &Path, sha256: &str, kind: &str) -> PathBuf {
    let ext = match kind.trim().to_ascii_lowercase().as_str() {
        "mp3" => "mp3",
        "srt" => "srt",
        "wav" => "wav",
        "m4a" => "m4a",
        "aac" => "aac",
        "ogg" => "ogg",
        "flac" => "flac",
        _ => "md",
    };
    data_dir.join("lan_assets").join(format!("{sha256}.{ext}"))
}

/// Stream a body reader to `<dest>.tmp` in 64 KB chunks, verify SHA-256, and rename atomically.
pub async fn write_asset_stream_verified<R>(
    reader: &mut R,
    expected_sha256: &str,
    content_length: u64,
    dest: &Path,
) -> Result<(), String>
where
    R: tokio::io::AsyncRead + Unpin,
{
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
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut remaining = content_length;

    while remaining > 0 {
        let to_read = (remaining as usize).min(STREAM_CHUNK_BYTES);
        let Some(slice) = buf.get_mut(..to_read) else {
            break;
        };
        let n = match tokio::time::timeout(ASSET_IO_TIMEOUT, reader.read(slice)).await {
            Ok(Ok(0)) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err("素材传输中断（未收满字节）".to_string());
            }
            Ok(Ok(n)) => n,
            Ok(Err(e)) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(format!("读取素材流失败：{e}"));
            }
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err("接收素材流超时".to_string());
            }
        };
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
            if let Err(e) = file.write_all(chunk).await {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(format!("写入临时素材文件失败：{e}"));
            }
        }
        remaining = remaining.saturating_sub(n as u64);
    }

    if let Err(e) = file.flush().await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(format!("刷新临时素材文件失败：{e}"));
    }
    drop(file);

    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err("素材 SHA-256 校验失败，已丢弃损坏文件".to_string());
    }

    tokio::fs::rename(&tmp_path, dest)
        .await
        .map_err(|e| format!("保存素材文件失败：{e}"))?;
    Ok(())
}

/// Read a file in 64 KB chunks and write directly to a TCP stream.
pub async fn send_file_stream<W>(writer: &mut W, path: &Path) -> Result<u64, String>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("打开素材文件失败：{e}"))?;
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut sent: u64 = 0;
    loop {
        let n = file
            .read(&mut buf)
            .await
            .map_err(|e| format!("读取素材文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            tokio::time::timeout(ASSET_IO_TIMEOUT, writer.write_all(chunk))
                .await
                .map_err(|_| "发送素材流超时".to_string())?
                .map_err(|e| format!("发送素材流失败：{e}"))?;
        }
        sent = sent.saturating_add(n as u64);
    }
    tokio::time::timeout(ASSET_IO_TIMEOUT, writer.flush())
        .await
        .map_err(|_| "刷新网络发送流超时".to_string())?
        .map_err(|e| format!("刷新网络发送流失败：{e}"))?;
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::subtitle_parser::RawSegment;
    use crate::db::repo_materials::{find_material, insert_material, MaterialRecord};

    #[test]
    fn lan_assets_index_and_link_remote_material_audio() {
        let base = std::env::temp_dir().join(format!(
            "mimir_lan_assets_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let src_dir = base.join("src_data");
        let dst_dir = base.join("dst_data");
        let _ = fs::create_dir_all(src_dir.join("materials"));
        let _ = fs::create_dir_all(dst_dir.join("lan_assets"));

        let audio_file = src_dir.join("materials").join("clip.mp3");
        let bytes = b"ID3-fake-mp3-payload-for-lan-sync";
        assert!(fs::write(&audio_file, bytes).is_ok());

        let src_db = Database::open_in_memory().ok();
        assert!(src_db.is_some());
        if let Some(src_db) = src_db {
            let rec = MaterialRecord {
                id: "mat_lan_1".into(),
                title: "Clip 1".into(),
                module_type: "listening".into(),
                audio_path: audio_file.to_string_lossy().into_owned(),
                total_sentences: 1,
                created_at: 100,
            };
            let segs = vec![RawSegment {
                seq_index: 0,
                start_ms: 0,
                end_ms: 1000,
                content: "Hello world.".into(),
            }];
            assert!(src_db
                .with_write(|conn| insert_material(conn, &rec, &segs))
                .is_ok());

            let (_map, metas) = index_local_assets_with_db(&src_dir, &src_db);
            assert_eq!(metas.len(), 1);
            let Some(meta) = metas.first() else {
                return;
            };
            assert_eq!(meta.material_ids, vec!["mat_lan_1".to_string()]);

            let dst_db = Database::open_in_memory().ok();
            assert!(dst_db.is_some());
            if let Some(dst_db) = dst_db {
                let remote_rec = MaterialRecord {
                    audio_path: String::new(),
                    ..rec
                };
                assert!(dst_db
                    .with_write(|conn| insert_material(conn, &remote_rec, &segs))
                    .is_ok());

                let dest = received_asset_path(&dst_dir, &meta.sha256, &meta.kind);
                assert!(fs::write(&dest, bytes).is_ok());

                let linked = link_material_audio_paths(&dst_db, &meta.material_ids, &dest);
                assert_eq!(linked, 1);

                let found = dst_db
                    .with_read(|conn| find_material(conn, "mat_lan_1"))
                    .ok()
                    .flatten();
                assert_eq!(
                    found.map(|m| m.audio_path),
                    Some(dest.to_string_lossy().into_owned())
                );
            }
        }
        let _ = fs::remove_dir_all(&base);
    }
}
