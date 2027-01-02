//! Single-machine full backup & restore archive (`.mimir-backup` / `.tar.gz`).
//!
//! Uses already-bundled `flate2` + `tar` (zero new crate dependencies):
//! - `manifest.json`: schema version, timestamp, device ID, asset index with `material_ids`.
//! - `snapshot.json`: full portable `SyncSnapshot` (soft-delete tombstones included).
//! - `assets/<sha256>.<ext>`: optional verified audio & Markdown assets.
//!
//! Safety guarantees:
//! - Atomic write via `.tmp` + rename on export.
//! - Automatic pre-restore `.bak` copy of `mimir.db` before merging.
//! - Strict archive path validation (no path traversal / symlinks) + SHA-256 verification.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use mimir_core::sync_merge::{merge_snapshots, SyncSnapshot};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::repo_settings::{get_or_create_device_id, set_setting, KEY_LAST_SYNC_AT};
use crate::db::repo_sync::{apply_snapshot, export_snapshot};
use crate::db::{Database, LATEST_SCHEMA_VERSION};
use crate::error::{AppError, AppResult};

use super::lan_assets::{
    index_local_assets_with_db, is_valid_sha256_hex, link_material_audio_paths,
    received_asset_path, LanAssetMeta, STREAM_CHUNK_BYTES,
};

const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_JSON_ENTRY_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupManifest {
    schema_version: u32,
    exported_at: i64,
    device_id: String,
    include_assets: bool,
    assets: Vec<LanAssetMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupExportReport {
    pub file_path: String,
    pub total_bytes: u64,
    pub assets_count: usize,
    pub exported_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupImportReport {
    pub backup_path: Option<String>,
    pub materials_merged: i64,
    pub cards_merged: i64,
    pub review_logs_merged: i64,
    pub vocab_words_merged: i64,
    pub scratchpad_merged: i64,
    pub annotations_merged: i64,
    pub assets_restored: usize,
    pub materials_linked: usize,
}

fn append_bytes_entry<W: Write>(
    builder: &mut tar::Builder<W>,
    rel_name: &str,
    bytes: &[u8],
) -> AppResult<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, rel_name, bytes)?;
    Ok(())
}

/// Export full local learning data (and optional assets) into an atomic `.mimir-backup` archive.
pub fn export_backup_archive(
    db: &Database,
    data_dir: &Path,
    dest_path: &Path,
    include_assets: bool,
    now_ms: i64,
) -> AppResult<BackupExportReport> {
    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let (device_id, snapshot) = db.with_read(|conn| {
        let device_id = get_or_create_device_id(conn)?;
        let snapshot = export_snapshot(conn, &device_id, now_ms)?;
        Ok((device_id, snapshot))
    })?;

    let (asset_map, asset_metas) = if include_assets {
        index_local_assets_with_db(data_dir, db)
    } else {
        (HashMap::new(), Vec::new())
    };

    let manifest = BackupManifest {
        schema_version: LATEST_SCHEMA_VERSION,
        exported_at: now_ms,
        device_id,
        include_assets,
        assets: asset_metas.clone(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let snapshot_bytes = serde_json::to_vec(&snapshot)?;

    let tmp_path = dest_path.with_extension("tmp");
    let build_res = (|| -> AppResult<()> {
        let out_file = File::create(&tmp_path)?;
        let encoder = GzEncoder::new(out_file, Compression::default());
        let mut tar = tar::Builder::new(encoder);

        append_bytes_entry(&mut tar, "manifest.json", &manifest_bytes)?;
        append_bytes_entry(&mut tar, "snapshot.json", &snapshot_bytes)?;

        for meta in &asset_metas {
            if let Some(src_path) = asset_map.get(&meta.sha256) {
                if src_path.is_file() {
                    let entry_name = format!("assets/{}.{}", meta.sha256, meta.kind);
                    let mut f = File::open(src_path)?;
                    tar.append_file(&entry_name, &mut f)?;
                }
            }
        }

        let encoder = tar.into_inner()?;
        let mut file = encoder.finish()?;
        file.flush()?;
        Ok(())
    })();

    if let Err(err) = build_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    fs::rename(&tmp_path, dest_path)?;

    let total_bytes = fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0);
    Ok(BackupExportReport {
        file_path: dest_path.to_string_lossy().into_owned(),
        total_bytes,
        assets_count: asset_metas.len(),
        exported_at: now_ms,
    })
}

fn is_safe_archive_path(path: &Path) -> bool {
    !path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn create_pre_restore_db_backup(db: &Database, data_dir: &Path, now_ms: i64) -> Option<String> {
    let db_file = data_dir.join("mimir.db");
    if !db_file.is_file() {
        return None;
    }
    db.checkpoint_and_shrink();
    let bak = data_dir.join(format!("mimir.db.pre-restore-{now_ms}.bak"));
    fs::copy(&db_file, &bak)
        .ok()
        .map(|_| bak.to_string_lossy().into_owned())
}

/// Import and merge a `.mimir-backup` archive safely with automatic pre-restore DB snapshot.
pub fn import_backup_archive(
    db: &Database,
    data_dir: &Path,
    archive_path: &Path,
    now_ms: i64,
) -> AppResult<BackupImportReport> {
    if !archive_path.is_file() {
        return Err(AppError::not_found(format!(
            "备份文件不存在：{}",
            archive_path.display()
        )));
    }
    let meta = fs::metadata(archive_path)?;
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(AppError::validation("备份文件超过 1 GB 上限"));
    }

    // Pass 1: Read manifest & snapshot before mutating DB.
    let mut manifest_opt: Option<BackupManifest> = None;
    let mut snapshot_opt: Option<SyncSnapshot> = None;
    {
        let file = File::open(archive_path)?;
        let decoder = GzDecoder::new(file);
        let mut archive = tar::Archive::new(decoder);
        for entry_res in archive.entries()? {
            let mut entry = entry_res?;
            let path = entry.path()?.into_owned();
            if !is_safe_archive_path(&path) || !entry.header().entry_type().is_file() {
                continue;
            }
            let name = path.to_string_lossy();
            if name == "manifest.json" {
                if entry.size() > MAX_JSON_ENTRY_BYTES {
                    return Err(AppError::validation("备份清单过大"));
                }
                let mut raw = Vec::new();
                entry.read_to_end(&mut raw)?;
                manifest_opt = Some(serde_json::from_slice(&raw)?);
            } else if name == "snapshot.json" {
                if entry.size() > MAX_JSON_ENTRY_BYTES {
                    return Err(AppError::validation("备份数据快照过大"));
                }
                let mut raw = Vec::new();
                entry.read_to_end(&mut raw)?;
                snapshot_opt = Some(serde_json::from_slice(&raw)?);
            }
        }
    }

    let manifest =
        manifest_opt.ok_or_else(|| AppError::validation("无效的备份文件：缺少 manifest.json"))?;
    if manifest.schema_version > LATEST_SCHEMA_VERSION {
        return Err(AppError::cfg(
            "CFG_BACKUP_VERSION_TOO_NEW",
            format!(
                "备份数据版本（v{}）高于当前应用支持的版本（v{LATEST_SCHEMA_VERSION}）",
                manifest.schema_version
            ),
            "请升级到最新版 Mimir 后再导入该备份",
        ));
    }
    let remote_snapshot =
        snapshot_opt.ok_or_else(|| AppError::validation("无效的备份文件：缺少 snapshot.json"))?;

    let backup_path = create_pre_restore_db_backup(db, data_dir, now_ms);

    let outcome = db.transaction(|tx| {
        let device_id = get_or_create_device_id(tx)?;
        let local_snapshot = export_snapshot(tx, &device_id, now_ms)?;
        let merged = merge_snapshots(&local_snapshot, &remote_snapshot)
            .map_err(|e| AppError::validation(e.to_string()))?;
        apply_snapshot(tx, &merged.snapshot)?;
        set_setting(tx, KEY_LAST_SYNC_AT, &now_ms.to_string())?;
        Ok(merged)
    })?;

    // Pass 2: Restore verified assets & auto-link `materials.audio_path`.
    let asset_meta_by_hash: HashMap<String, &LanAssetMeta> = manifest
        .assets
        .iter()
        .map(|a| (a.sha256.to_ascii_lowercase(), a))
        .collect();

    let mut assets_restored = 0usize;
    let mut materials_linked = 0usize;

    if !asset_meta_by_hash.is_empty() {
        let file = File::open(archive_path)?;
        let decoder = GzDecoder::new(file);
        let mut archive = tar::Archive::new(decoder);
        let mut buf = vec![0u8; STREAM_CHUNK_BYTES];

        for entry_res in archive.entries()? {
            let mut entry = entry_res?;
            let path = entry.path()?.into_owned();
            if !is_safe_archive_path(&path) || !entry.header().entry_type().is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let is_asset_dir = path
                .parent()
                .and_then(|p| p.to_str())
                .is_some_and(|p| p == "assets");
            if !is_asset_dir {
                continue;
            }
            let Some((stem, ext)) = file_name.rsplit_once('.') else {
                continue;
            };
            let hash_lower = stem.to_ascii_lowercase();
            if !is_valid_sha256_hex(&hash_lower) {
                continue;
            }
            let dest = received_asset_path(data_dir, &hash_lower, ext);
            if !dest.is_file() {
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                let tmp = dest.with_extension("tmp");
                let write_res = (|| -> Result<String, std::io::Error> {
                    let mut out = File::create(&tmp)?;
                    let mut hasher = Sha256::new();
                    loop {
                        let n = entry.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        if let Some(chunk) = buf.get(..n) {
                            hasher.update(chunk);
                            out.write_all(chunk)?;
                        }
                    }
                    out.flush()?;
                    Ok(hex::encode(hasher.finalize()))
                })();
                match write_res {
                    Ok(actual) if actual.eq_ignore_ascii_case(&hash_lower) => {
                        if fs::rename(&tmp, &dest).is_ok() {
                            assets_restored += 1;
                        }
                    }
                    _ => {
                        let _ = fs::remove_file(&tmp);
                        continue;
                    }
                }
            }
            if let Some(asset_meta) = asset_meta_by_hash.get(&hash_lower) {
                if !asset_meta.material_ids.is_empty() {
                    materials_linked +=
                        link_material_audio_paths(db, &asset_meta.material_ids, &dest);
                }
            }
        }
    }

    let stats = outcome.stats;
    Ok(BackupImportReport {
        backup_path,
        materials_merged: stats.materials_added,
        cards_merged: stats.cards_added + stats.cards_updated,
        review_logs_merged: stats.review_logs_added,
        vocab_words_merged: stats.vocab_words_merged,
        scratchpad_merged: stats.scratchpad_merged,
        annotations_merged: stats.annotations_merged,
        assets_restored,
        materials_linked,
    })
}
