//! Tauri IPC commands for zero-server LAN Sync.

use std::path::PathBuf;

use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;

use crate::clock::now_ms;
use crate::db::repo_settings::get_or_create_device_id;
use crate::db::LATEST_SCHEMA_VERSION;
use crate::error::IntoCommandResult;
use crate::state::AppState;

use super::backup::{
    export_backup_archive, import_backup_archive, BackupExportReport, BackupImportReport,
};

use super::lan_client::{connect_and_sync, LanSyncReport};
use super::lan_discovery::{
    list_lan_ipv4_candidates, local_device_name, spawn_beacon_broadcaster,
    spawn_discovery_listener, LanBeacon, LAN_BEACON_APP_ID,
};
use super::lan_server::start_ephemeral_server;
use super::LanSyncHostInfo;

pub const EVENT_LAN_PEERS: &str = "sync://lan_peers";
pub const EVENT_LAN_HOST: &str = "sync://lan_host_event";
pub const EVENT_LAN_PROGRESS: &str = "sync://lan_progress";

/// Start the temporary LAN HTTP server + UDP beacon broadcaster.
#[tauri::command]
pub async fn start_lan_sync_host(
    app: AppHandle,
    state: State<'_, AppState>,
    include_assets: bool,
) -> Result<LanSyncHostInfo, String> {
    let device_id = state.db.with_conn(get_or_create_device_id).cmd()?;
    let device_name = local_device_name();
    let ips = list_lan_ipv4_candidates();

    let cancel = CancellationToken::new();
    state.lan_sync.replace_host(cancel.clone());

    let app_evt = app.clone();
    let server = start_ephemeral_server(
        state.db.clone(),
        state.data_dir.clone(),
        device_id.clone(),
        device_name.clone(),
        include_assets,
        move |evt| {
            let _ = app_evt.emit(EVENT_LAN_HOST, evt);
        },
        cancel.clone(),
    )
    .await?;

    let beacon = LanBeacon {
        app: LAN_BEACON_APP_ID.to_string(),
        schema_version: LATEST_SCHEMA_VERSION,
        device_id,
        device_name: device_name.clone(),
        http_port: server.port,
    };
    drop(spawn_beacon_broadcaster(beacon, ips.clone(), cancel));

    Ok(LanSyncHostInfo {
        pin: server.pin,
        ips,
        port: server.port,
        device_name,
    })
}

/// Immediately stop the temporary LAN host server and UDP broadcaster.
#[tauri::command]
pub fn stop_lan_sync_host(state: State<'_, AppState>) -> Result<(), String> {
    state.lan_sync.stop_host();
    Ok(())
}

/// Start listening on UDP 45889 and emit discovered devices over `sync://lan_peers`.
#[tauri::command]
pub async fn start_lan_discovery(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let self_id = state.db.with_conn(get_or_create_device_id).cmd()?;
    let cancel = CancellationToken::new();
    state.lan_sync.replace_discovery(cancel.clone());

    let app_evt = app.clone();
    drop(
        spawn_discovery_listener(
            self_id,
            move |peers| {
                let _ = app_evt.emit(EVENT_LAN_PEERS, peers);
            },
            cancel,
        )
        .await?,
    );
    Ok(())
}

/// Stop listening on UDP 45889.
#[tauri::command]
pub fn stop_lan_discovery(state: State<'_, AppState>) -> Result<(), String> {
    state.lan_sync.stop_discovery();
    Ok(())
}

/// Connect to a hosting peer and run the 4-phase bidirectional LAN sync.
#[tauri::command]
pub async fn connect_and_lan_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    host_addr: String,
    pin: String,
    include_assets: bool,
) -> Result<LanSyncReport, String> {
    let app_evt = app.clone();
    connect_and_sync(
        &state.db,
        &state.data_dir,
        &host_addr,
        &pin,
        include_assets,
        move |progress| {
            let _ = app_evt.emit(EVENT_LAN_PROGRESS, progress);
        },
    )
    .await
    .cmd()
}

/// Export full local learning data (and optional assets) to a `.mimir-backup` archive.
#[tauri::command]
pub async fn export_backup_archive_cmd(
    state: State<'_, AppState>,
    dest_path: String,
    include_assets: bool,
) -> Result<BackupExportReport, String> {
    let db = state.db.clone();
    let data_dir = state.data_dir.clone();
    let dest = PathBuf::from(dest_path.trim());
    let ts = now_ms();
    tokio::task::spawn_blocking(move || {
        export_backup_archive(&db, &data_dir, &dest, include_assets, ts)
    })
    .await
    .map_err(|e| format!("备份导出任务异常：{e}"))?
    .cmd()
}

/// Import and merge a `.mimir-backup` archive with automatic pre-restore DB backup.
#[tauri::command]
pub async fn import_backup_archive_cmd(
    state: State<'_, AppState>,
    archive_path: String,
) -> Result<BackupImportReport, String> {
    let db = state.db.clone();
    let data_dir = state.data_dir.clone();
    let src = PathBuf::from(archive_path.trim());
    let ts = now_ms();
    tokio::task::spawn_blocking(move || import_backup_archive(&db, &data_dir, &src, ts))
        .await
        .map_err(|e| format!("备份恢复任务异常：{e}"))?
        .cmd()
}
