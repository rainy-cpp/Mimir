//! Vertical feature slice for zero-server LAN Sync (UDP discovery + 6-digit PIN).

pub mod backup;
pub mod commands;
pub mod lan_assets;
pub mod lan_client;
pub mod lan_discovery;
pub mod lan_server;

use std::sync::Mutex;

use serde::Serialize;
use tokio_util::sync::CancellationToken;

pub use backup::{BackupExportReport, BackupImportReport};

pub use crate::services::sync_merge;
pub use lan_assets::LanAssetMeta;
pub use lan_client::{LanSyncProgress, LanSyncReport};
pub use lan_discovery::{DiscoveredDevice, LanBeacon};
pub use lan_server::LanServerEvent;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncHostInfo {
    pub pin: String,
    pub ips: Vec<String>,
    pub port: u16,
    pub device_name: String,
}

/// Lazy runtime holding active cancellation tokens for host & discovery tasks.
/// Zero background threads or sockets exist when both slots are `None`.
#[derive(Default)]
pub struct LanSyncRuntime {
    host_cancel: Mutex<Option<CancellationToken>>,
    discovery_cancel: Mutex<Option<CancellationToken>>,
}

impl LanSyncRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn replace_host(&self, token: CancellationToken) {
        if let Ok(mut guard) = self.host_cancel.lock() {
            if let Some(prev) = guard.replace(token) {
                prev.cancel();
            }
        }
    }

    pub fn stop_host(&self) {
        if let Ok(mut guard) = self.host_cancel.lock() {
            if let Some(prev) = guard.take() {
                prev.cancel();
            }
        }
    }

    pub fn replace_discovery(&self, token: CancellationToken) {
        if let Ok(mut guard) = self.discovery_cancel.lock() {
            if let Some(prev) = guard.replace(token) {
                prev.cancel();
            }
        }
    }

    pub fn stop_discovery(&self) {
        if let Ok(mut guard) = self.discovery_cancel.lock() {
            if let Some(prev) = guard.take() {
                prev.cancel();
            }
        }
    }

    pub fn stop_all(&self) {
        self.stop_host();
        self.stop_discovery();
    }
}
