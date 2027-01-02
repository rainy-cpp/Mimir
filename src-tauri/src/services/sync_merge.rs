//! Thin adapter over [`mimir_core::sync_merge`], mapping pure merge errors to
//! `AppError` (including `CFG_SYNC_SCHEMA_OUTDATED` version gate) and logging
//! any merge warnings.

pub use mimir_core::sync_merge::{
    merge_records, MergeDelta, MergeOutcome, MergeResolution, MergeStats, SyncMergeError,
    LOCAL_SCHEMA_VERSION, MAX_SNAPSHOT_ITEMS, SNAPSHOT_SCHEMA_VERSION,
};

use crate::error::{AppError, AppResult};
use crate::models::SyncSnapshot;

fn map_error(err: SyncMergeError) -> AppError {
    match err {
        SyncMergeError::RemoteVersionTooNew {
            remote_version,
            local_version,
        } => AppError::cfg(
            "CFG_SYNC_SCHEMA_OUTDATED",
            format!(
                "远端同步快照版本（v{remote_version}）高于本机支持版本（v{local_version}），已阻止覆盖，请先升级 Mimir"
            ),
            "请更新当前设备的 Mimir 到最新版本后再执行 WebDAV 同步",
        ),
        SyncMergeError::RemoteInvalid(msg) => AppError::coded("SYNC_REMOTE_INVALID", msg),
        SyncMergeError::LocalInvalid(msg) => AppError::coded("SYNC_LOCAL_INVALID", msg),
    }
}

pub fn validate_remote_snapshot(snapshot: &SyncSnapshot) -> AppResult<()> {
    mimir_core::sync_merge::validate_remote_snapshot(snapshot).map_err(map_error)
}

pub fn merge_snapshots(local: &SyncSnapshot, remote: &SyncSnapshot) -> AppResult<MergeOutcome> {
    let outcome = mimir_core::sync_merge::merge_snapshots(local, remote).map_err(map_error)?;
    for warning in &outcome.warnings {
        log::warn!("{warning}");
    }
    Ok(outcome)
}
