//! Shared application state managed by Tauri (Mimir 2.0).

use std::path::PathBuf;
use std::sync::Arc;

use crate::db::Database;
use crate::features::sync::LanSyncRuntime;
use crate::features::translation::OpusTranslatorManager;
use crate::infra::dev_trace::DevTraceBuffer;
use crate::infra::tasks::TaskRegistry;
use crate::services::dict_service::DictService;
use crate::services::model_manager::ModelManager;
use crate::services::tts::TtsManager;

pub struct AppState {
    pub db: Database,
    pub data_dir: PathBuf,
    pub tts_cache_dir: PathBuf,
    pub resources_dir: PathBuf,
    pub dict: Arc<DictService>,
    pub tts: Arc<TtsManager>,
    /// External speech models + mutually-exclusive active inference engine
    /// with idle TTL auto-eviction (Phase 1.2).
    pub models: Arc<ModelManager>,
    /// Unified cancellable task registry (`CancellationToken` + RAII guards).
    pub tasks: TaskRegistry,
    /// In-memory 100-entry IPC trace ring buffer for developer mode.
    pub dev_trace: Arc<DevTraceBuffer>,
    /// Lazy LAN Sync host & discovery runtime (zero background threads when idle).
    pub lan_sync: Arc<LanSyncRuntime>,
    /// Lazy local OPUS-MT ONNX translator with 5-min idle eviction.
    pub translator: Arc<OpusTranslatorManager>,
}

impl AppState {
    pub fn materials_dir(&self) -> PathBuf {
        self.data_dir.join("materials")
    }

    pub fn books_dir(&self) -> PathBuf {
        self.data_dir.join("books")
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.data_dir.join("plugins")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }
}
