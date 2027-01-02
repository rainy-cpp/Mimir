//! 口语模块的外部模型管理：模型目录登记、导入、下载、内存引擎互斥槽位。
//!
//! 设计要点（docs/07.md 模型管理约定）：
//! - **模型外置**：Whisper tiny.en 不随安装包分发，统一放在 `<app_data>/models/` 下；
//!   推荐目录为 `<models_dir>/asr-whisper-tiny-en/`，只保留识别必需的
//!   encoder / decoder（优先 int8）与 tokens 三个文件；
//! - **目录与数据库一致性**：导入先复制到临时目录，再整体替换正式目录并 upsert
//!   `local_models` 记录；替换或写库失败时回滚旧目录，不会留下半成品；
//! - **模型互斥状态机**：内存中只有 [`EngineSlot`] 一个槽位，同一时刻只加载一个
//!   ASR 引擎（[`EngineKind::Dialogue`] 或 [`EngineKind::Pronunciation`]）。切换用途
//!   会重新加载并释放旧引擎；最后一个 `Arc` 释放后旧引擎立即 Drop（见单测
//!   `engine_slot_switching_releases_previous_engine`）；
//! - **列出模型绝不加载模型**：`list_models` 只查数据库、目录与内存槽位状态；
//! - **下载**：`download_whisper_model` 流式下载官方 tar.bz2 到 `_download/` 临时目录，
//!   解压 → 定位模型目录 → 复用 `import_model`（同样只复制必需文件）；任何失败都
//!   不会破坏已安装的模型目录，并通过回调上报 `error` 阶段后返回中文错误。
//!
//! 模型文件本体永远不会进入仓库或应用安装包。

pub mod catalog;
pub mod engine_slot;

pub use catalog::*;
pub use engine_slot::*;

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bzip2::read::BzDecoder;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};

use crate::db::repo_speaking::{self, LocalModelRecord};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{LocalModelStatus, SpeakingModelProgress};
use crate::services::asr::provider_sherpa::{find_whisper_files, missing_whisper_files};
use crate::services::asr::AsrEngine;

const DOWNLOAD_DIR_NAME: &str = "_download";
const IMPORT_TMP_PREFIX: &str = ".import-";
const BACKUP_TMP_PREFIX: &str = ".backup-";
const CONNECT_TIMEOUT_SECS: u64 = 20;
const USER_AGENT: &str = concat!("Mimir/", env!("CARGO_PKG_VERSION"));

// ---------------------------------------------------------------------------
// ModelManager
// ---------------------------------------------------------------------------

/// 外部模型管理器（由 `AppState` 以 `Arc<ModelManager>` 共享）。
///
/// - `slot` 为极短持锁的同步互斥锁，仅读写 `Arc` 指针，绝不包裹磁盘冷加载；
/// - `load_lock` 为异步互斥锁，保证并发冷加载只执行一次且绝不阻塞 `list_models`。
pub struct ModelManager {
    models_dir: PathBuf,
    slot: Mutex<EngineSlot<AsrEngine>>,
    load_lock: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for ModelManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelManager")
            .field("models_dir", &self.models_dir)
            .field("active_kind", &self.active_kind())
            .finish()
    }
}

impl ModelManager {
    /// 以模型根目录（通常是 `<app_data>/models`）创建管理器。目录在首次写入时
    /// 才创建（lazily），`list_models` 不会产生任何磁盘副作用。
    pub fn new(models_dir: PathBuf) -> Self {
        Self {
            models_dir,
            slot: Mutex::new(EngineSlot::new()),
            load_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// 模型根目录（`<models_dir>/<model_id>/` 为单个模型的安装目录）。
    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    fn lock_slot(&self) -> MutexGuard<'_, EngineSlot<AsrEngine>> {
        // 槽位里只有 Arc 指针，正常路径不会在持锁时 panic；即使中毒也恢复使用，
        // 避免整个口语模块因一次异常永久不可用。
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn model_dir_for(&self, id: &str) -> PathBuf {
        self.models_dir.join(id)
    }

    /// 把数据库记录的 `dir_path` 解析为实际目录：
    /// - 空路径 → `<models_dir>/<id>`；
    /// - 绝对路径 → 原样使用（`import_model` 写入的就是规范安装目录的绝对/原始路径）；
    /// - 相对路径 → 相对 `<models_dir>` 解析。
    fn resolve_record_dir(&self, record: &LocalModelRecord) -> PathBuf {
        let raw = record.dir_path.trim();
        if raw.is_empty() {
            return self.model_dir_for(&record.id);
        }
        let path = PathBuf::from(raw);
        if path.is_absolute() {
            path
        } else {
            self.models_dir.join(path)
        }
    }

    fn loaded_engine(&self) -> Option<Arc<AsrEngine>> {
        self.lock_slot().engine()
    }

    fn loaded_model_id(&self) -> Option<String> {
        self.loaded_engine()
            .map(|engine| engine.model_id().to_string())
    }

    /// 当前内存中已加载引擎的用途；未加载任何引擎时为 `None`。
    pub fn active_kind(&self) -> Option<EngineKind> {
        self.lock_slot().kind()
    }

    /// 卸载内存中的 ASR 引擎并释放引用。之后调用 [`Self::ensure_asr_engine`] 会重新
    /// 从磁盘加载。不修改数据库（安装状态与内存是否加载无关）。
    pub fn unload_all(&self) {
        self.lock_slot().unload();
    }

    // -----------------------------------------------------------------------
    // Catalog / list
    // -----------------------------------------------------------------------

    /// 列出推荐模型目录项与数据库中已登记的全部模型。
    ///
    /// 永远先返回 Whisper tiny.en 目录项（即使尚未安装），随后按
    /// `installed_at ASC, id ASC` 追加其他数据库记录。本方法只读数据库、扫描
    /// 模型目录元数据与内存槽位，**不会加载模型**。
    pub fn list_models(&self, db: &Database) -> AppResult<Vec<LocalModelStatus>> {
        let records = db.with_conn(repo_speaking::list_local_model_records)?;
        let loaded_model_id = self.loaded_model_id();

        let catalog_record = records.iter().find(|record| record.id == WHISPER_MODEL_ID);
        let syntax_record = records.iter().find(|record| record.id == SYNTAX_MODEL_ID);
        let en_zh_record = records
            .iter()
            .find(|record| record.id == OPUS_EN_ZH_MODEL_ID);
        let zh_en_record = records
            .iter()
            .find(|record| record.id == OPUS_ZH_EN_MODEL_ID);
        let mut statuses = Vec::with_capacity(records.len().max(4));
        statuses.push(self.catalog_status(catalog_record, loaded_model_id.as_deref()));
        statuses.push(self.syntax_catalog_status(syntax_record));
        statuses.push(self.opus_catalog_status(
            OPUS_EN_ZH_MODEL_ID,
            "离线英译中",
            "OPUS-MT 英译中 INT8 ONNX 模型（约 123 MB），用于划句翻译离线包。",
            en_zh_record,
        ));
        statuses.push(self.opus_catalog_status(
            OPUS_ZH_EN_MODEL_ID,
            "离线中译英",
            "OPUS-MT 中译英 INT8 ONNX 模型（约 123 MB），用于中文转英文离线包。",
            zh_en_record,
        ));

        for record in records.iter().filter(|record| {
            record.id != WHISPER_MODEL_ID
                && record.id != SYNTAX_MODEL_ID
                && record.id != OPUS_EN_ZH_MODEL_ID
                && record.id != OPUS_ZH_EN_MODEL_ID
        }) {
            statuses.push(self.record_status(record, loaded_model_id.as_deref()));
        }
        Ok(statuses)
    }

    fn opus_catalog_status(
        &self,
        model_id: &str,
        display_name: &str,
        description: &str,
        record: Option<&LocalModelRecord>,
    ) -> LocalModelStatus {
        let dir = match record {
            Some(r) => self.resolve_record_dir(r),
            None => self.model_dir_for(model_id),
        };
        let mut missing = Vec::new();
        for f in [
            "encoder_model_quantized.onnx",
            "decoder_model_merged_quantized.onnx",
            "tokenizer.json",
        ] {
            if !dir.join(f).is_file() {
                missing.push(f.to_string());
            }
        }
        let is_installed = missing.is_empty();
        let size_mb = if is_installed {
            bytes_to_mb(dir_size_bytes(&dir))
        } else {
            OPUS_CATALOG_SIZE_MB
        };
        let error = if record.is_some() && !is_installed {
            Some(format!(
                "翻译模型文件不完整（缺少：{}），请重新下载。",
                missing.join("、")
            ))
        } else {
            None
        };
        LocalModelStatus {
            id: model_id.to_string(),
            category: TRANSLATION_MODEL_CATEGORY.to_string(),
            display_name: display_name.to_string(),
            is_installed,
            is_loaded_in_memory: false,
            size_mb,
            description: description.to_string(),
            missing_files: if record.is_some() {
                missing
            } else {
                Vec::new()
            },
            installed_at: record.map(|r| r.installed_at),
            error,
        }
    }

    /// 删除指定已安装模型（释放磁盘空间并移除数据库记录）。
    pub fn delete_model(&self, db: &Database, model_id: &str) -> AppResult<()> {
        let id = model_id.trim();
        if id.is_empty() {
            return Err(AppError::validation("模型 ID 不能为空"));
        }
        if id == WHISPER_MODEL_ID {
            self.unload_loaded_whisper();
        }
        let target = self.model_dir_for(id);
        if target.exists() {
            remove_path(&target).map_err(|err| {
                AppError::coded("MODEL_DELETE_FAILED", format!("删除模型目录失败：{err}"))
            })?;
        }
        db.with_conn(|conn| {
            conn.execute("DELETE FROM local_models WHERE id = ?1", [id])?;
            Ok(())
        })?;
        Ok(())
    }

    /// 本地句法分析模型（syntax-ud-en）状态。
    fn syntax_catalog_status(&self, record: Option<&LocalModelRecord>) -> LocalModelStatus {
        let dir = match record {
            Some(r) => self.resolve_record_dir(r),
            None => self.model_dir_for(SYNTAX_MODEL_ID),
        };
        let has_onnx = dir.is_dir()
            && fs::read_dir(&dir)
                .ok()
                .map(|entries| {
                    entries.flatten().any(|e| {
                        e.path()
                            .extension()
                            .and_then(|x| x.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx"))
                    })
                })
                .unwrap_or(false);
        let is_installed = has_onnx;
        let size_mb = if is_installed {
            bytes_to_mb(dir_size_bytes(&dir))
        } else {
            SYNTAX_CATALOG_SIZE_MB
        };
        let (missing_files, error) = if record.is_some() && !has_onnx {
            (
                vec!["*.onnx".to_string()],
                Some("模型目录缺少 .onnx 文件，请重新导入。".to_string()),
            )
        } else {
            (Vec::new(), None)
        };
        LocalModelStatus {
            id: SYNTAX_MODEL_ID.to_string(),
            category: SYNTAX_MODEL_CATEGORY.to_string(),
            display_name: SYNTAX_DISPLAY_NAME.to_string(),
            is_installed,
            is_loaded_in_memory: false,
            size_mb,
            description: SYNTAX_DESCRIPTION.to_string(),
            missing_files,
            installed_at: record.map(|r| r.installed_at),
            error,
        }
    }

    /// 推荐目录项（Whisper tiny.en）的状态。`record` 为 `None` 表示未登记。
    fn catalog_status(
        &self,
        record: Option<&LocalModelRecord>,
        loaded_model_id: Option<&str>,
    ) -> LocalModelStatus {
        let dir = match record {
            Some(record) => self.resolve_record_dir(record),
            None => self.model_dir_for(WHISPER_MODEL_ID),
        };
        let missing_files = missing_whisper_files(&dir);
        let files_complete = missing_files.is_empty();
        let is_installed = record.is_some() && files_complete;
        let is_loaded_in_memory = record.is_some() && loaded_model_id == Some(WHISPER_MODEL_ID);

        let size_mb = if is_installed {
            bytes_to_mb(dir_size_bytes(&dir))
        } else {
            WHISPER_CATALOG_SIZE_MB
        };

        // 只有“已登记但文件不完整/丢失”才给出错误；未安装（尚无记录）是正常状态。
        let error = match record {
            Some(_) if !files_complete => Some(format!(
                "模型文件不完整或已丢失（缺少：{}），请重新下载或导入 Whisper tiny.en",
                missing_files.join("、")
            )),
            _ => None,
        };

        LocalModelStatus {
            id: WHISPER_MODEL_ID.to_string(),
            category: WHISPER_MODEL_CATEGORY.to_string(),
            display_name: WHISPER_DISPLAY_NAME.to_string(),
            is_installed,
            is_loaded_in_memory,
            size_mb,
            description: WHISPER_DESCRIPTION.to_string(),
            missing_files,
            installed_at: record.map(|record| record.installed_at),
            error,
        }
    }

    /// 非目录内模型的通用状态（前向兼容：未来可能出现其他类别/模型）。
    /// 无法知道其必需文件清单，只检查记录指向的目录是否存在。
    fn record_status(
        &self,
        record: &LocalModelRecord,
        loaded_model_id: Option<&str>,
    ) -> LocalModelStatus {
        let dir = self.resolve_record_dir(record);
        let dir_exists = dir.is_dir();
        let (missing_files, error) = if dir_exists {
            (Vec::new(), None)
        } else {
            (
                vec![format!("模型目录（{}）", dir.display())],
                Some(format!(
                    "模型目录不存在（{}），请重新导入或下载该模型",
                    dir.display()
                )),
            )
        };
        let size_mb = if dir_exists {
            bytes_to_mb(dir_size_bytes(&dir))
        } else {
            0.0
        };
        LocalModelStatus {
            id: record.id.clone(),
            category: record.category.clone(),
            display_name: record.display_name.clone(),
            is_installed: dir_exists,
            is_loaded_in_memory: loaded_model_id == Some(record.id.as_str()),
            size_mb,
            description: String::new(),
            missing_files,
            installed_at: Some(record.installed_at),
            error,
        }
    }

    /// 若 Whisper 模型已安装且文件完整，返回其当前状态（不加载模型）。
    fn installed_status(&self, db: &Database) -> AppResult<Option<LocalModelStatus>> {
        let Some(record) =
            db.with_conn(|conn| repo_speaking::get_local_model(conn, WHISPER_MODEL_ID))?
        else {
            return Ok(None);
        };
        let dir = self.resolve_record_dir(&record);
        if !missing_whisper_files(&dir).is_empty() {
            return Ok(None);
        }
        let loaded_model_id = self.loaded_model_id();
        Ok(Some(
            self.catalog_status(Some(&record), loaded_model_id.as_deref()),
        ))
    }

    // -----------------------------------------------------------------------
    // Import
    // -----------------------------------------------------------------------

    /// 从本地文件夹导入 Whisper tiny.en 模型。
    ///
    /// - 只支持 `category == "asr"`（大小写不敏感），否则返回
    ///   `VALIDATION_ERROR: 目前仅支持导入 ASR 语音识别模型（Whisper tiny.en）`；
    /// - `source_dir` 必须存在且直接包含 `*encoder*.onnx`、`*decoder*.onnx`
    ///   （均优先 `.int8.onnx`）与 `*tokens*.txt`；缺失时返回列出缺失项的
    ///   `VALIDATION_ERROR`；
    /// - 只复制上述 3 个必需文件（扁平化到安装目录），**不会**复制 `test_wavs/`、
    ///   fp32 大模型或其他无关文件；
    /// - 先复制到临时目录，再整体替换 `<models_dir>/asr-whisper-tiny-en/`；替换或
    ///   写库失败时恢复旧目录（若原来存在）。重复导入会用新文件完整替换旧目录；
    /// - `sha256` 为三个必需文件（按文件名排序）各自 SHA-256 摘要再拼接后的 SHA-256，
    ///   共 64 位小写十六进制；`size_bytes` 为三个文件字节数之和；
    /// - 成功后 upsert `local_models` 记录（`is_active = 1`，`installed_at = now_ms`）；
    ///   若该模型此前已加载进内存，会先卸载旧引擎，下次使用时重新加载新文件。
    pub fn import_model(
        &self,
        db: &Database,
        category: &str,
        source_dir: &str,
        now_ms: i64,
    ) -> AppResult<LocalModelStatus> {
        let category_key = category.trim().to_ascii_lowercase();
        if category_key == SYNTAX_MODEL_CATEGORY {
            return self.import_syntax_model(db, source_dir, now_ms);
        }
        if category_key != WHISPER_MODEL_CATEGORY {
            return Err(AppError::validation(
                "仅支持导入 asr 或 syntax 类别的模型文件夹",
            ));
        }

        let raw_source = source_dir.trim();
        if raw_source.is_empty() {
            return Err(AppError::validation(
                "请选择包含 Whisper tiny.en 模型文件的本地文件夹",
            ));
        }
        let source = PathBuf::from(raw_source);
        if !source.exists() {
            return Err(AppError::validation(format!(
                "模型文件夹不存在：{}。请选择包含 Whisper tiny.en 模型文件的文件夹",
                source.display()
            )));
        }
        if !source.is_dir() {
            return Err(AppError::validation(format!(
                "模型路径不是文件夹：{}。请选择包含 Whisper tiny.en 模型文件的文件夹",
                source.display()
            )));
        }

        // 1) 只定位三个必需文件（int8 优先；不读取 test_wavs 等其他内容）。
        let files = find_whisper_files(&source).map_err(|missing| {
            AppError::validation(format!(
                "源文件夹缺少 Whisper 模型文件：{}。需要直接包含 *encoder*.onnx、*decoder*.onnx（优先 .int8.onnx）和 *tokens*.txt，例如 tiny.en-encoder.int8.onnx、tiny.en-decoder.int8.onnx、tiny.en-tokens.txt",
                missing.join("、")
            ))
        })?;
        let required = files.all_paths();

        // 2) 校验/统计源文件并计算内容指纹（仅文件名检查，不解析 ONNX 内容）。
        let mut size_bytes: u64 = 0;
        for path in &required {
            let meta = fs::metadata(path).map_err(|err| {
                import_io(format!("读取模型文件信息失败（{}）", path.display()), err)
            })?;
            if !meta.is_file() {
                return Err(AppError::validation(format!(
                    "模型文件不是普通文件：{}",
                    path.display()
                )));
            }
            size_bytes = size_bytes.checked_add(meta.len()).ok_or_else(|| {
                AppError::coded("MODEL_IMPORT_FAILED", "模型文件体积超出可表示范围")
            })?;
        }
        let sha256 = compute_model_sha256(&required)?;

        // 3) 复制必需文件到临时目录（位于 models_dir 内，保证随后 rename 同盘原子）。
        fs::create_dir_all(&self.models_dir).map_err(|err| {
            import_io(
                format!("创建模型根目录失败（{}）", self.models_dir.display()),
                err,
            )
        })?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let temp_dir = self
            .models_dir
            .join(format!("{IMPORT_TMP_PREFIX}{WHISPER_MODEL_ID}-{token}"));
        if let Err(err) = fs::create_dir_all(&temp_dir) {
            return Err(import_io("创建模型导入临时目录失败", err));
        }
        for source_file in &required {
            let Some(file_name) = source_file.file_name() else {
                let _ = remove_path(&temp_dir);
                return Err(AppError::validation(format!(
                    "模型文件缺少文件名：{}",
                    source_file.display()
                )));
            };
            let destination = temp_dir.join(file_name);
            if let Err(err) = fs::copy(source_file, &destination) {
                let _ = remove_path(&temp_dir);
                return Err(import_io(
                    format!("复制模型文件失败（{}）", source_file.display()),
                    err,
                ));
            }
        }

        // 4) 替换正式安装目录。若当前加载的正是这个模型，先卸载旧引擎：
        //    既避免 Windows 上文件被占用，也保证下次 ensure 读取到新文件。
        let target = self.model_dir_for(WHISPER_MODEL_ID);
        let backup_dir = self
            .models_dir
            .join(format!("{BACKUP_TMP_PREFIX}{WHISPER_MODEL_ID}-{token}"));
        self.unload_loaded_whisper();

        let had_existing = fs::symlink_metadata(&target).is_ok();
        if had_existing {
            if let Err(err) = fs::rename(&target, &backup_dir) {
                let _ = remove_path(&temp_dir);
                return Err(import_io("备份旧模型目录失败", err));
            }
        }
        if let Err(err) = fs::rename(&temp_dir, &target) {
            // 恢复旧目录（若存在），清理临时目录。
            if had_existing {
                let _ = fs::rename(&backup_dir, &target);
            }
            let _ = remove_path(&temp_dir);
            return Err(import_io("写入新模型目录失败", err));
        }

        // 5) 写数据库记录（is_active = 1，同类别其他模型在同一事务内被取消激活）。
        let record = LocalModelRecord {
            id: WHISPER_MODEL_ID.to_string(),
            category: WHISPER_MODEL_CATEGORY.to_string(),
            display_name: WHISPER_DISPLAY_NAME.to_string(),
            dir_path: path_to_string(&target),
            sha256: Some(sha256),
            size_bytes: i64::try_from(size_bytes).map_err(|_| {
                AppError::coded("MODEL_IMPORT_FAILED", "模型文件体积超出可表示范围")
            })?,
            is_active: true,
            installed_at: now_ms,
        };
        if let Err(err) = db.with_conn(|conn| repo_speaking::upsert_local_model(conn, &record)) {
            // 写库失败：移除新目录并恢复旧目录，避免“文件已是新模型但数据库还是旧记录”。
            let _ = remove_path(&target);
            if had_existing {
                let _ = fs::rename(&backup_dir, &target);
            }
            return Err(err);
        }

        // 6) 清理旧目录备份，返回最新状态。
        if had_existing {
            let _ = remove_path(&backup_dir);
        }
        let loaded_model_id = self.loaded_model_id();
        Ok(self.catalog_status(Some(&record), loaded_model_id.as_deref()))
    }

    /// 从本地文件夹导入句法分析 ONNX 模型（至少包含一个 `.onnx` 文件）。
    fn import_syntax_model(
        &self,
        db: &Database,
        source_dir: &str,
        now_ms: i64,
    ) -> AppResult<LocalModelStatus> {
        let raw_source = source_dir.trim();
        if raw_source.is_empty() {
            return Err(AppError::validation(
                "请选择包含句法分析 .onnx 模型的本地文件夹",
            ));
        }
        let source = PathBuf::from(raw_source);
        if !source.is_dir() {
            return Err(AppError::validation(format!(
                "模型文件夹不存在或不是目录：{}",
                source.display()
            )));
        }

        let mut files: Vec<PathBuf> = Vec::new();
        let mut has_onnx = false;
        let entries = fs::read_dir(&source)
            .map_err(|err| import_io(format!("读取模型文件夹失败（{}）", source.display()), err))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "onnx" {
                has_onnx = true;
            }
            if matches!(ext.as_str(), "onnx" | "txt" | "json" | "vocab" | "model") {
                files.push(path);
            }
        }
        if !has_onnx {
            return Err(AppError::validation("源文件夹中未找到 .onnx 模型文件"));
        }
        files.sort();

        let mut size_bytes: u64 = 0;
        for path in &files {
            let meta = fs::metadata(path).map_err(|err| {
                import_io(format!("读取模型文件信息失败（{}）", path.display()), err)
            })?;
            size_bytes = size_bytes.saturating_add(meta.len());
        }
        let sha256 = compute_model_sha256(&files)?;

        fs::create_dir_all(&self.models_dir).map_err(|err| {
            import_io(
                format!("创建模型根目录失败（{}）", self.models_dir.display()),
                err,
            )
        })?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let temp_dir = self
            .models_dir
            .join(format!("{IMPORT_TMP_PREFIX}{SYNTAX_MODEL_ID}-{token}"));
        fs::create_dir_all(&temp_dir).map_err(|err| import_io("创建临时导入目录失败", err))?;

        for source_file in &files {
            if let Some(name) = source_file.file_name() {
                let dest = temp_dir.join(name);
                if let Err(err) = fs::copy(source_file, &dest) {
                    let _ = remove_path(&temp_dir);
                    return Err(import_io(
                        format!("复制模型文件失败（{}）", source_file.display()),
                        err,
                    ));
                }
            }
        }
        // Preserve tokenizer/ subdirectory when present (e.g. vocab.txt / tokenizer_config.json).
        let src_tokenizer = source.join("tokenizer");
        if src_tokenizer.is_dir() {
            let dst_tokenizer = temp_dir.join("tokenizer");
            if let Err(err) = fs::create_dir_all(&dst_tokenizer) {
                let _ = remove_path(&temp_dir);
                return Err(import_io("创建 tokenizer 目录失败", err));
            }
            if let Ok(tok_entries) = fs::read_dir(&src_tokenizer) {
                for entry in tok_entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        if let Some(name) = path.file_name() {
                            if let Err(err) = fs::copy(&path, dst_tokenizer.join(name)) {
                                let _ = remove_path(&temp_dir);
                                return Err(import_io(
                                    format!("复制词表文件失败（{}）", path.display()),
                                    err,
                                ));
                            }
                        }
                    }
                }
            }
        }

        let target = self.model_dir_for(SYNTAX_MODEL_ID);
        let backup_dir = self
            .models_dir
            .join(format!("{BACKUP_TMP_PREFIX}{SYNTAX_MODEL_ID}-{token}"));
        let had_existing = target.exists();
        if had_existing {
            if let Err(err) = fs::rename(&target, &backup_dir) {
                let _ = remove_path(&temp_dir);
                return Err(import_io("备份旧句法模型目录失败", err));
            }
        }
        if let Err(err) = fs::rename(&temp_dir, &target) {
            let _ = remove_path(&temp_dir);
            if had_existing {
                let _ = fs::rename(&backup_dir, &target);
            }
            return Err(import_io("写入句法模型目录失败", err));
        }

        let record = LocalModelRecord {
            id: SYNTAX_MODEL_ID.to_string(),
            category: SYNTAX_MODEL_CATEGORY.to_string(),
            display_name: SYNTAX_DISPLAY_NAME.to_string(),
            dir_path: path_to_string(&target),
            sha256: Some(sha256),
            size_bytes: i64::try_from(size_bytes).unwrap_or(0),
            is_active: true,
            installed_at: now_ms,
        };
        if let Err(err) = db.with_conn(|conn| repo_speaking::upsert_local_model(conn, &record)) {
            let _ = remove_path(&target);
            if had_existing {
                let _ = fs::rename(&backup_dir, &target);
            }
            return Err(err);
        }
        if had_existing {
            let _ = remove_path(&backup_dir);
        }
        Ok(self.syntax_catalog_status(Some(&record)))
    }

    /// 模型重新导入前卸载当前已加载的 Whisper 引擎（若存在）。
    fn unload_loaded_whisper(&self) {
        let mut slot = self.lock_slot();
        let loaded_whisper = slot
            .engine()
            .map(|engine| engine.model_id() == WHISPER_MODEL_ID)
            .unwrap_or(false);
        if loaded_whisper {
            slot.unload();
        }
    }

    // -----------------------------------------------------------------------
    // Active engine
    // -----------------------------------------------------------------------

    /// 同步确保内存中加载了指定用途的 ASR 引擎（不持槽位锁执行磁盘加载）。
    pub fn ensure_asr_engine(&self, db: &Database, kind: EngineKind) -> AppResult<Arc<AsrEngine>> {
        {
            let mut slot = self.lock_slot();
            if slot.kind() == Some(kind) {
                if let Some(engine) = slot.engine() {
                    slot.touch();
                    drop(slot);
                    return Ok(engine);
                }
            }
        }

        let record = db
            .with_read(|conn| repo_speaking::get_local_model(conn, WHISPER_MODEL_ID))?
            .ok_or_else(|| {
                AppError::coded(
                    "MODEL_NOT_INSTALLED",
                    "还没有导入离线语音模型，请到「口语 → 模型管理」下载或导入 Whisper tiny.en",
                )
            })?;

        let model_dir = self.resolve_record_dir(&record);
        let engine = Arc::new(AsrEngine::from_model_dir(&model_dir)?);
        self.lock_slot().set(kind, Some(Arc::clone(&engine)));
        Ok(engine)
    }

    fn try_acquire_asr_engine(&self, kind: EngineKind) -> Option<(Arc<AsrEngine>, InFlightGuard)> {
        let mut slot = self.lock_slot();
        if slot.kind() == Some(kind) {
            if let Some(engine) = slot.engine() {
                slot.touch();
                let guard = slot.acquire_in_flight();
                drop(slot);
                return Some((engine, guard));
            }
        }
        None
    }

    /// 异步非阻塞加载 ASR 引擎（Phase 0.4 Y2）：
    /// - 缓存命中直接返回并刷新 `last_used_at`；
    /// - 冷加载通过异步 `load_lock` 去重，并在 `spawn_blocking` 中加载 ONNX，
    ///   全程**绝不持有同步槽位锁跨 `.await`**，不阻塞 `list_models`。
    pub async fn ensure_asr_engine_async(
        &self,
        db: &Database,
        kind: EngineKind,
    ) -> AppResult<(Arc<AsrEngine>, InFlightGuard)> {
        if let Some(hit) = self.try_acquire_asr_engine(kind) {
            return Ok(hit);
        }

        let _loading = self.load_lock.lock().await;
        // Double-check after acquiring the async loader lock.
        if let Some(hit) = self.try_acquire_asr_engine(kind) {
            return Ok(hit);
        }

        let record = db
            .with_read(|conn| repo_speaking::get_local_model(conn, WHISPER_MODEL_ID))?
            .ok_or_else(|| {
                AppError::coded(
                    "MODEL_NOT_INSTALLED",
                    "还没有导入离线语音模型，请到「口语 → 模型管理」下载或导入 Whisper tiny.en",
                )
            })?;
        let model_dir = self.resolve_record_dir(&record);

        let engine = tokio::task::spawn_blocking(move || AsrEngine::from_model_dir(&model_dir))
            .await
            .map_err(|err| {
                AppError::bug(
                    "BUG_MODEL_LOAD_JOIN",
                    format!("离线语音模型加载任务异常中断：{err}"),
                    "请重试加载或检查本地模型文件",
                )
            })??;
        let engine = Arc::new(engine);

        let mut slot = self.lock_slot();
        slot.set(kind, Some(Arc::clone(&engine)));
        let guard = slot.acquire_in_flight();
        drop(slot);
        Ok((engine, guard))
    }

    /// 空闲巡检：连续空闲 >= `ttl` 且无在途推理时卸载 ASR 引擎释放内存。
    pub fn evict_if_idle(&self, ttl: Duration) -> bool {
        let evicted = self.lock_slot().evict_if_idle(ttl);
        if evicted {
            log::info!(
                "ASR 引擎空闲超时（{} 秒），已自动卸载释放内存",
                ttl.as_secs()
            );
        }
        evicted
    }

    /// 当前在途 ASR 推理任务数（用于开发者体检）。
    pub fn in_flight_count(&self) -> usize {
        self.lock_slot().in_flight_count()
    }

    // -----------------------------------------------------------------------
    // Download
    // -----------------------------------------------------------------------

    /// 下载并安装官方 Whisper tiny.en 模型（约 118 MB tar.bz2）。
    ///
    /// - 已安装且文件完整时直接返回现有状态，并上报一次 `done`，不访问网络；
    /// - 否则流式下载到 `<models_dir>/_download/`，解压并定位模型目录后复用
    ///   [`Self::import_model`]（只复制 encoder int8 / decoder int8 / tokens）；
    /// - 进度回调阶段：`downloading`（0.0–1.0，按 Content-Length 计算，约每 1% 或每秒
    ///   节流一次）→ `extracting` → `importing` → `done`（1.0）；任何失败都会先清理
    ///   临时文件，再上报 `error` 并返回原始错误；
    /// - 失败绝不会删除或覆盖已安装的模型目录（已安装时不会进入下载流程；导入阶段
    ///   的失败会回滚旧目录）。
    ///
    /// 回调是同步 `Fn`，在下载任务所在线程内直接调用，应保持轻量（例如只做事件
    /// 发送）。该方法为 `async`，内部网络 I/O 不阻塞运行时；解压在
    /// `spawn_blocking` 中执行。
    pub async fn download_whisper_model(
        &self,
        db: &Database,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
    ) -> AppResult<LocalModelStatus> {
        let token = tokio_util::sync::CancellationToken::new();
        self.download_whisper_model_cancellable(db, on_progress, &token)
            .await
    }

    /// Cancellable variant used by the IPC command so `cancel_task` can stop an
    /// in-flight model download and clean up its partial archive.
    pub async fn download_whisper_model_cancellable(
        &self,
        db: &Database,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        self.download_whisper_model_from(db, WHISPER_DOWNLOAD_URL, on_progress, cancel)
            .await
    }

    /// 实际下载流程；`url` 参数便于单测用本地 HTTP 服务器验证完整流程。
    async fn download_whisper_model_from(
        &self,
        db: &Database,
        url: &str,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        match self
            .download_whisper_model_inner(db, url, on_progress, cancel)
            .await
        {
            Ok(status) => {
                emit_progress(
                    on_progress,
                    WHISPER_MODEL_ID,
                    "done",
                    1.0,
                    "Whisper tiny.en 模型已下载并导入",
                );
                Ok(status)
            }
            Err(err) => {
                emit_progress(
                    on_progress,
                    WHISPER_MODEL_ID,
                    "error",
                    0.0,
                    event_error_message(&err),
                );
                Err(err)
            }
        }
    }

    async fn download_whisper_model_inner(
        &self,
        db: &Database,
        url: &str,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        // 已安装且文件完整：不访问网络、不覆盖现有模型（保底不删除已安装模型）。
        if let Some(status) = self.installed_status(db)? {
            return Ok(status);
        }

        let download_root = self.models_dir.join(DOWNLOAD_DIR_NAME);
        fs::create_dir_all(&download_root).map_err(|err| {
            download_io(
                format!("创建模型下载临时目录失败（{}）", download_root.display()),
                err,
            )
        })?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let archive_path = download_root.join(format!("whisper-tiny.en-{token}.tar.bz2"));
        let extract_dir = download_root.join(format!("extract-{token}"));

        // 进度回调阶段：`downloading`（0.0–1.0，按 Content-Length 计算，约每 1% 或每秒
        // 节流一次）→ `extracting` → `importing` → `done`（1.0）；任何失败都会先清理
        // 临时文件，再上报 `error` 并返回原始错误；
        emit_progress(
            on_progress,
            WHISPER_MODEL_ID,
            "downloading",
            0.0,
            "开始下载 Whisper tiny.en 离线语音模型（约 118 MB）…",
        );
        if let Err(err) = self
            .download_archive_for(
                WHISPER_MODEL_ID,
                WHISPER_DISPLAY_NAME,
                url,
                &archive_path,
                on_progress,
                cancel,
            )
            .await
        {
            cleanup_download(&download_root, &archive_path, &extract_dir);
            return Err(err);
        }
        if cancel.is_cancelled() {
            cleanup_download(&download_root, &archive_path, &extract_dir);
            return Err(download_cancelled_error());
        }

        // 解压是同步 CPU/磁盘密集操作，放到阻塞线程池，避免卡住异步运行时。
        emit_progress(
            on_progress,
            WHISPER_MODEL_ID,
            "extracting",
            0.0,
            "模型下载完成，正在解压…",
        );
        let archive_for_task = archive_path.clone();
        let extract_for_task = extract_dir.clone();
        let extract_outcome = match tokio::task::spawn_blocking(move || {
            extract_archive(&archive_for_task, &extract_for_task)
        })
        .await
        {
            Ok(result) => result,
            Err(join_err) => Err(AppError::coded(
                "MODEL_EXTRACT_FAILED",
                format!(
                    "解压离线语音模型的后台任务异常（{join_err}），请重试或从本地导入模型文件夹"
                ),
            )),
        };
        if let Err(err) = extract_outcome {
            cleanup_download(&download_root, &archive_path, &extract_dir);
            return Err(err);
        }
        if cancel.is_cancelled() {
            cleanup_download(&download_root, &archive_path, &extract_dir);
            return Err(download_cancelled_error());
        }

        let Some(model_source) = find_model_dir(&extract_dir) else {
            cleanup_download(&download_root, &archive_path, &extract_dir);
            return Err(AppError::coded(
                "MODEL_EXTRACT_FAILED",
                "下载的模型压缩包中未找到 Whisper 模型文件（encoder / decoder / tokens），请稍后重试，或从本地导入模型文件夹",
            ));
        };

        emit_progress(
            on_progress,
            WHISPER_MODEL_ID,
            "importing",
            0.0,
            "正在校验并导入 Whisper tiny.en 模型文件（仅保留识别必需的 3 个文件）…",
        );
        let now_ms = crate::clock::now_ms();
        let import_result = self.import_model(
            db,
            WHISPER_MODEL_CATEGORY,
            &model_source.to_string_lossy(),
            now_ms,
        );
        // 无论导入成功与否都清理下载/解压临时文件（正式安装目录已由 import_model 处理）。
        cleanup_download(&download_root, &archive_path, &extract_dir);
        import_result
    }

    /// 一键下载并安装 OPUS-MT 离线翻译包（`opus-mt-en-zh` 或 `opus-mt-zh-en`）。
    pub async fn download_opus_model_cancellable(
        &self,
        db: &Database,
        model_id: &str,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        let (display_name, bases, files) = match model_id {
            OPUS_EN_ZH_MODEL_ID => ("离线英译中", OPUS_EN_ZH_BASE_URLS, OPUS_EN_ZH_FILES),
            OPUS_ZH_EN_MODEL_ID => ("离线中译英", OPUS_ZH_EN_BASE_URLS, OPUS_ZH_EN_FILES),
            _ => {
                return Err(AppError::validation(format!(
                    "不支持的离线翻译模型：{model_id}"
                )));
            }
        };

        let download_root = self.models_dir.join(DOWNLOAD_DIR_NAME);
        fs::create_dir_all(&download_root)
            .map_err(|err| download_io("创建翻译模型临时目录失败", err))?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let archive_path = download_root.join(format!("{model_id}-unused-{token}.tmp"));
        let bundle_dir = download_root.join(format!("{model_id}-{token}"));
        if let Err(err) = fs::create_dir_all(&bundle_dir) {
            return Err(download_io("创建翻译模型暂存目录失败", err));
        }

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .user_agent(USER_AGENT)
            .build()
            .map_err(|err| download_error(format!("无法初始化下载客户端（{err}）")))?;

        let total_bytes: u64 = files.iter().map(|(_, _, sz, _)| *sz).sum();
        let mut completed_bytes: u64 = 0;
        let mut total_downloaded: u64 = 0;

        emit_progress(
            on_progress,
            model_id,
            "downloading",
            0.0,
            format!("开始下载{display_name}（约 123 MB）…"),
        );

        for (remote_rel, local_name, expected_size, expected_sha256) in files {
            if cancel.is_cancelled() {
                cleanup_download(&download_root, &archive_path, &bundle_dir);
                return Err(download_cancelled_error());
            }
            let dest_path = bundle_dir.join(local_name);
            let mut last_err: Option<AppError> = None;
            let mut ok = false;
            for (idx, base) in bases.iter().enumerate() {
                let url = format!("{}/{}", base.trim_end_matches('/'), remote_rel);
                if idx > 0 {
                    emit_progress(
                        on_progress,
                        model_id,
                        "downloading",
                        (completed_bytes as f64 / total_bytes.max(1) as f64).clamp(0.0, 0.99),
                        format!("正在切换镜像下载 {local_name}…"),
                    );
                }
                match download_single_file_checked_for(
                    &client,
                    model_id,
                    display_name,
                    &url,
                    &dest_path,
                    expected_sha256,
                    completed_bytes,
                    total_bytes,
                    local_name,
                    on_progress,
                    cancel,
                )
                .await
                {
                    Ok(sz) => {
                        total_downloaded = total_downloaded.saturating_add(sz);
                        ok = true;
                        break;
                    }
                    Err(err) if cancel.is_cancelled() => {
                        cleanup_download(&download_root, &archive_path, &bundle_dir);
                        return Err(err);
                    }
                    Err(err) => {
                        last_err = Some(err);
                    }
                }
            }
            if !ok {
                cleanup_download(&download_root, &archive_path, &bundle_dir);
                return Err(last_err.unwrap_or_else(|| {
                    download_error(format!("下载{display_name}失败：{local_name}"))
                }));
            }
            completed_bytes = completed_bytes.saturating_add(*expected_size);
        }

        emit_progress(
            on_progress,
            model_id,
            "importing",
            0.99,
            format!("正在写入{display_name}目录…"),
        );

        let target = self.model_dir_for(model_id);
        let backup = self
            .models_dir
            .join(format!("{BACKUP_TMP_PREFIX}{model_id}-{token}"));
        let had_existing = target.exists();
        if had_existing {
            if let Err(err) = fs::rename(&target, &backup) {
                cleanup_download(&download_root, &archive_path, &bundle_dir);
                return Err(import_io("备份旧翻译模型目录失败", err));
            }
        }
        if let Err(err) = fs::rename(&bundle_dir, &target) {
            if had_existing {
                let _ = fs::rename(&backup, &target);
            }
            cleanup_download(&download_root, &archive_path, &bundle_dir);
            return Err(import_io("写入新翻译模型目录失败", err));
        }

        let record = LocalModelRecord {
            id: model_id.to_string(),
            category: TRANSLATION_MODEL_CATEGORY.to_string(),
            display_name: display_name.to_string(),
            dir_path: path_to_string(&target),
            sha256: None,
            size_bytes: i64::try_from(total_downloaded).unwrap_or(0),
            is_active: true,
            installed_at: crate::clock::now_ms(),
        };
        if let Err(err) = db.with_conn(|conn| repo_speaking::upsert_local_model(conn, &record)) {
            let _ = remove_path(&target);
            if had_existing {
                let _ = fs::rename(&backup, &target);
            }
            cleanup_download(&download_root, &archive_path, &bundle_dir);
            return Err(err);
        }
        if had_existing {
            let _ = remove_path(&backup);
        }
        cleanup_download(&download_root, &archive_path, &bundle_dir);
        emit_progress(
            on_progress,
            model_id,
            "done",
            1.0,
            format!("{display_name}已就绪"),
        );
        let desc = if model_id == OPUS_EN_ZH_MODEL_ID {
            "OPUS-MT 英译中 INT8 ONNX 模型（约 123 MB），用于划句翻译离线包。"
        } else {
            "OPUS-MT 中译英 INT8 ONNX 模型（约 123 MB），用于中文转英文离线包。"
        };
        Ok(self.opus_catalog_status(model_id, display_name, desc, Some(&record)))
    }

    /// 一键下载并安装官方推荐句法分析模型（`syntax-ud-en`，INT8 ONNX，约 15.5 MB）。
    ///
    /// - 按 `SYNTAX_DOWNLOAD_BASE_URLS` 顺序自动尝试（官方 Hugging Face 优先，失败自动切镜像）；
    /// - 逐文件校验 SHA-256 与非空，完成后复用 `import_model` 原子替换目录并写库；
    /// - 任何失败或取消都会清理临时目录，不影响已有模型。
    pub async fn download_syntax_model_cancellable(
        &self,
        db: &Database,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        self.download_syntax_model_from_bases(db, SYNTAX_DOWNLOAD_BASE_URLS, on_progress, cancel)
            .await
    }

    async fn download_syntax_model_from_bases(
        &self,
        db: &Database,
        base_urls: &[&str],
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        match self
            .download_syntax_model_inner(db, base_urls, on_progress, cancel)
            .await
        {
            Ok(status) => {
                emit_progress(
                    on_progress,
                    SYNTAX_MODEL_ID,
                    "done",
                    1.0,
                    "句法分析模型（ONNX）已下载并导入",
                );
                Ok(status)
            }
            Err(err) => {
                emit_progress(
                    on_progress,
                    SYNTAX_MODEL_ID,
                    "error",
                    0.0,
                    event_error_message(&err),
                );
                Err(err)
            }
        }
    }

    async fn download_syntax_model_inner(
        &self,
        db: &Database,
        base_urls: &[&str],
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        let download_root = self.models_dir.join(DOWNLOAD_DIR_NAME);
        fs::create_dir_all(&download_root).map_err(|err| {
            download_io(
                format!("创建模型下载临时目录失败（{}）", download_root.display()),
                err,
            )
        })?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let archive_path = download_root.join(format!("syntax-unused-{token}.tmp"));
        let bundle_dir = download_root.join(format!("syntax-{token}"));
        if let Err(err) = fs::create_dir_all(&bundle_dir) {
            return Err(download_io("创建句法模型临时目录失败", err));
        }

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .user_agent(USER_AGENT)
            .build()
            .map_err(|err| download_error(format!("无法初始化下载客户端（{err}）")))?;

        let total_bytes: u64 = SYNTAX_DOWNLOAD_FILES.iter().map(|(_, sz, _)| *sz).sum();
        let mut completed_bytes: u64 = 0;

        emit_progress(
            on_progress,
            SYNTAX_MODEL_ID,
            "downloading",
            0.0,
            "开始下载句法分析模型（约 15.5 MB）…",
        );

        for (rel_path, expected_size, expected_sha256) in SYNTAX_DOWNLOAD_FILES {
            if cancel.is_cancelled() {
                cleanup_download(&download_root, &archive_path, &bundle_dir);
                return Err(download_cancelled_error());
            }
            let dest_path = bundle_dir.join(rel_path);
            if let Some(parent) = dest_path.parent() {
                if let Err(err) = fs::create_dir_all(parent) {
                    cleanup_download(&download_root, &archive_path, &bundle_dir);
                    return Err(download_io("创建句法模型子目录失败", err));
                }
            }

            let mut last_err: Option<AppError> = None;
            let mut succeeded = false;
            for (idx, base) in base_urls.iter().enumerate() {
                let url = format!("{}/{}", base.trim_end_matches('/'), rel_path);
                if idx > 0 {
                    emit_progress(
                        on_progress,
                        SYNTAX_MODEL_ID,
                        "downloading",
                        (completed_bytes as f64 / total_bytes.max(1) as f64).clamp(0.0, 1.0),
                        format!("正在切换镜像下载 {rel_path}…"),
                    );
                }
                match download_single_file_checked(
                    &client,
                    &url,
                    &dest_path,
                    expected_sha256,
                    completed_bytes,
                    total_bytes,
                    rel_path,
                    on_progress,
                    cancel,
                )
                .await
                {
                    Ok(()) => {
                        succeeded = true;
                        break;
                    }
                    Err(err) if cancel.is_cancelled() => {
                        cleanup_download(&download_root, &archive_path, &bundle_dir);
                        return Err(err);
                    }
                    Err(err) => {
                        last_err = Some(err);
                    }
                }
            }
            if !succeeded {
                cleanup_download(&download_root, &archive_path, &bundle_dir);
                return Err(last_err.unwrap_or_else(|| {
                    download_error(format!("下载句法模型文件失败：{rel_path}"))
                }));
            }
            completed_bytes = completed_bytes.saturating_add(*expected_size);
        }

        emit_progress(
            on_progress,
            SYNTAX_MODEL_ID,
            "importing",
            0.98,
            "正在校验并导入句法分析模型…",
        );
        let result = self.import_model(
            db,
            SYNTAX_MODEL_CATEGORY,
            &bundle_dir.to_string_lossy(),
            crate::clock::now_ms(),
        );
        cleanup_download(&download_root, &archive_path, &bundle_dir);
        result
    }

    /// 从 GitHub 或任意 HTTPS 直链下载模型文件并自动导入本地 `models/` 目录。
    ///
    /// - `asr` 类别：支持 `.tar.bz2` / `.tbz2` 压缩包（解压后校验 Whisper 必需文件）；
    /// - `syntax` 类别：支持 `.onnx` 单文件或 `.tar.bz2` / `.tbz2` 压缩包；
    /// - 自动把 GitHub `blob` 链接转成 `raw.githubusercontent.com` 直链；
    /// - 成功后复用 [`Self::import_model`] 原子替换目标目录并写入数据库；
    ///   任何失败或取消都会清理 `_download/` 临时文件，不影响已安装模型。
    pub async fn download_model_from_url_cancellable(
        &self,
        db: &Database,
        category: &str,
        raw_url: &str,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        let category_key = category.trim().to_ascii_lowercase();
        let (model_id, display_name) = match category_key.as_str() {
            WHISPER_MODEL_CATEGORY => (WHISPER_MODEL_ID, WHISPER_DISPLAY_NAME),
            SYNTAX_MODEL_CATEGORY => (SYNTAX_MODEL_ID, SYNTAX_DISPLAY_NAME),
            _ => {
                return Err(AppError::validation("仅支持下载 asr 或 syntax 类别的模型"));
            }
        };

        let normalized_url = match normalize_model_download_url(raw_url) {
            Ok(url) => url,
            Err(err) => {
                emit_progress(
                    on_progress,
                    model_id,
                    "error",
                    0.0,
                    event_error_message(&err),
                );
                return Err(err);
            }
        };

        match self
            .download_model_from_url_inner(
                db,
                &category_key,
                model_id,
                display_name,
                &normalized_url,
                on_progress,
                cancel,
            )
            .await
        {
            Ok(status) => {
                emit_progress(
                    on_progress,
                    model_id,
                    "done",
                    1.0,
                    format!("{display_name} 已下载并导入"),
                );
                Ok(status)
            }
            Err(err) => {
                emit_progress(
                    on_progress,
                    model_id,
                    "error",
                    0.0,
                    event_error_message(&err),
                );
                Err(err)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_model_from_url_inner(
        &self,
        db: &Database,
        category_key: &str,
        model_id: &str,
        display_name: &str,
        url: &str,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<LocalModelStatus> {
        let payload_kind = detect_payload_kind(category_key, url)?;
        let download_root = self.models_dir.join(DOWNLOAD_DIR_NAME);
        fs::create_dir_all(&download_root).map_err(|err| {
            download_io(
                format!("创建模型下载临时目录失败（{}）", download_root.display()),
                err,
            )
        })?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let archive_path = download_root.join(format!("{model_id}-{token}.tar.bz2"));
        let extract_dir = download_root.join(format!("extract-{token}"));

        match payload_kind {
            DownloadedPayloadKind::OnnxFile { filename } => {
                if let Err(err) = fs::create_dir_all(&extract_dir) {
                    return Err(download_io("创建临时目录失败", err));
                }
                let file_path = extract_dir.join(&filename);
                emit_progress(
                    on_progress,
                    model_id,
                    "downloading",
                    0.0,
                    format!("开始下载 {display_name}（{filename}）…"),
                );
                if let Err(err) = self
                    .download_archive_for(
                        model_id,
                        display_name,
                        url,
                        &file_path,
                        on_progress,
                        cancel,
                    )
                    .await
                {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    return Err(err);
                }
                if cancel.is_cancelled() {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    return Err(download_cancelled_error());
                }
                emit_progress(
                    on_progress,
                    model_id,
                    "importing",
                    0.0,
                    format!("正在校验并导入 {display_name}…"),
                );
                let result = self.import_model(
                    db,
                    category_key,
                    &extract_dir.to_string_lossy(),
                    crate::clock::now_ms(),
                );
                cleanup_download(&download_root, &archive_path, &extract_dir);
                result
            }
            DownloadedPayloadKind::TarBz2 => {
                emit_progress(
                    on_progress,
                    model_id,
                    "downloading",
                    0.0,
                    format!("开始下载 {display_name} 压缩包…"),
                );
                if let Err(err) = self
                    .download_archive_for(
                        model_id,
                        display_name,
                        url,
                        &archive_path,
                        on_progress,
                        cancel,
                    )
                    .await
                {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    return Err(err);
                }
                if cancel.is_cancelled() {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    return Err(download_cancelled_error());
                }
                emit_progress(
                    on_progress,
                    model_id,
                    "extracting",
                    0.0,
                    "下载完成，正在解压…",
                );
                let archive_for_task = archive_path.clone();
                let extract_for_task = extract_dir.clone();
                let extract_outcome = match tokio::task::spawn_blocking(move || {
                    extract_archive(&archive_for_task, &extract_for_task)
                })
                .await
                {
                    Ok(result) => result,
                    Err(join_err) => Err(AppError::coded(
                        "MODEL_EXTRACT_FAILED",
                        format!("解压模型压缩包任务异常（{join_err}）"),
                    )),
                };
                if let Err(err) = extract_outcome {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    return Err(err);
                }
                if cancel.is_cancelled() {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    return Err(download_cancelled_error());
                }
                let model_source = if category_key == WHISPER_MODEL_CATEGORY {
                    find_model_dir(&extract_dir)
                } else {
                    find_syntax_model_dir(&extract_dir)
                };
                let Some(model_source) = model_source else {
                    cleanup_download(&download_root, &archive_path, &extract_dir);
                    let detail = if category_key == WHISPER_MODEL_CATEGORY {
                        "未在压缩包中找到 Whisper 模型文件（encoder / decoder / tokens）"
                    } else {
                        "未在压缩包中找到 .onnx 模型文件"
                    };
                    return Err(AppError::coded("MODEL_EXTRACT_FAILED", detail));
                };
                emit_progress(
                    on_progress,
                    model_id,
                    "importing",
                    0.0,
                    format!("正在校验并导入 {display_name}…"),
                );
                let result = self.import_model(
                    db,
                    category_key,
                    &model_source.to_string_lossy(),
                    crate::clock::now_ms(),
                );
                cleanup_download(&download_root, &archive_path, &extract_dir);
                result
            }
        }
    }

    /// 流式下载模型文件到 `archive_path`，按 Content-Length 节流上报进度。
    async fn download_archive_for(
        &self,
        model_id: &str,
        display_name: &str,
        url: &str,
        archive_path: &Path,
        on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<()> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .user_agent(USER_AGENT)
            .build()
            .map_err(|err| download_error(format!("无法初始化下载客户端（{err}）")))?;
        let response = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(download_cancelled_error()),
            res = client.get(url).send() => res.map_err(|err| {
                download_error(format!(
                    "无法连接模型下载服务器（{}），请检查网络后重试，或从本地导入模型文件夹",
                    network_reason(&err)
                ))
            })?,
        };
        let status = response.status();
        if !status.is_success() {
            return Err(download_error(format!(
                "模型下载服务器返回异常状态（HTTP {}），请稍后重试，或从本地导入模型文件夹",
                status.as_u16()
            )));
        }

        let total = response.content_length();
        let mut stream = response.bytes_stream();
        let mut file = File::create(archive_path)
            .map_err(|err| download_error(format!("无法创建模型下载临时文件（{err}）")))?;

        let mut downloaded: u64 = 0;
        let mut last_fraction: f64 = -1.0;
        let mut last_emit = Instant::now();
        loop {
            let next = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    drop(file);
                    return Err(download_cancelled_error());
                }
                next = stream.next() => next,
            };
            let Some(next) = next else { break };
            let chunk = next.map_err(|err| {
                download_error(format!(
                    "模型下载中断（{}），请检查网络后重试",
                    network_reason(&err)
                ))
            })?;
            if chunk.is_empty() {
                continue;
            }
            file.write_all(&chunk)
                .map_err(|err| download_error(format!("写入模型下载临时文件失败（{err}）")))?;
            downloaded += chunk.len() as u64;

            let fraction = match total {
                Some(total) if total > 0 => (downloaded as f64 / total as f64).clamp(0.0, 1.0),
                _ => 0.0,
            };
            // 节流：首次、进度每前进 ≥1% 或距上次上报 ≥1 秒时触发回调。
            let should_emit = last_fraction < 0.0
                || fraction - last_fraction >= 0.01
                || last_emit.elapsed() >= Duration::from_secs(1);
            if should_emit {
                last_fraction = fraction.max(last_fraction);
                last_emit = Instant::now();
                let message = match total {
                    Some(total) if total > 0 => format!(
                        "正在下载 {display_name}… {:.0}%（{:.1} / {:.1} MB）",
                        fraction * 100.0,
                        downloaded as f64 / 1_000_000.0,
                        total as f64 / 1_000_000.0
                    ),
                    _ => format!(
                        "正在下载 {display_name}… 已下载 {:.1} MB",
                        downloaded as f64 / 1_000_000.0
                    ),
                };
                emit_progress(on_progress, model_id, "downloading", fraction, message);
            }
        }
        file.flush()
            .map_err(|err| download_error(format!("写入模型下载临时文件失败（{err}）")))?;
        drop(file);

        if let Some(total) = total {
            if total > 0 && downloaded != total {
                return Err(download_error(format!(
                    "模型下载不完整（已下载 {:.1} MB / 应下载 {:.1} MB），请检查网络后重试",
                    downloaded as f64 / 1_000_000.0,
                    total as f64 / 1_000_000.0
                )));
            }
        }
        if downloaded == 0 {
            return Err(download_error(
                "下载到的模型文件为空，请稍后重试，或从本地导入模型文件夹",
            ));
        }
        emit_progress(
            on_progress,
            model_id,
            "downloading",
            1.0,
            "下载完成，准备导入…",
        );
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Progress event helpers
// ---------------------------------------------------------------------------

fn emit_progress(
    on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
    model_id: &str,
    phase: &str,
    progress: f64,
    message: impl Into<String>,
) {
    let progress = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    on_progress(SpeakingModelProgress {
        model_id: model_id.to_string(),
        phase: phase.to_string(),
        progress,
        message: message.into(),
        task_id: None,
        session_id: None,
    });
}

/// 流式下载单个模型文件（通用 `model_id` / `display_name`），可选校验 SHA-256，返回实际字节数。
#[allow(clippy::too_many_arguments)]
async fn download_single_file_checked_for(
    client: &reqwest::Client,
    model_id: &str,
    display_name: &str,
    url: &str,
    dest_path: &Path,
    expected_sha256: &str,
    completed_bytes: u64,
    total_bytes: u64,
    label: &str,
    on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
    cancel: &tokio_util::sync::CancellationToken,
) -> AppResult<u64> {
    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(download_cancelled_error()),
        res = client.get(url).send() => res.map_err(|err| {
            download_error(format!("连接下载源失败（{}）", network_reason(&err)))
        })?,
    };
    let status = response.status();
    if !status.is_success() {
        return Err(download_error(format!(
            "下载服务器返回异常状态（HTTP {}）",
            status.as_u16()
        )));
    }

    let mut stream = response.bytes_stream();
    let mut file = File::create(dest_path)
        .map_err(|err| download_error(format!("创建临时文件失败（{err}）")))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_fraction: f64 = -1.0;
    let mut last_emit = Instant::now();

    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                drop(file);
                let _ = remove_path(dest_path);
                return Err(download_cancelled_error());
            }
            next = stream.next() => next,
        };
        let Some(next) = next else { break };
        let chunk = next.map_err(|err| {
            let _ = remove_path(dest_path);
            download_error(format!("下载中断（{}）", network_reason(&err)))
        })?;
        if chunk.is_empty() {
            continue;
        }
        file.write_all(&chunk)
            .map_err(|err| download_error(format!("写入临时文件失败（{err}）")))?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        let overall = completed_bytes.saturating_add(downloaded);
        let fraction = (overall as f64 / total_bytes.max(1) as f64).clamp(0.0, 0.99);
        if last_fraction < 0.0
            || fraction - last_fraction >= 0.02
            || last_emit.elapsed() >= Duration::from_secs(1)
        {
            last_fraction = fraction.max(last_fraction);
            last_emit = Instant::now();
            emit_progress(
                on_progress,
                model_id,
                "downloading",
                fraction,
                format!(
                    "正在下载{display_name}（{label}）… {:.0}%（{:.1} / {:.1} MB）",
                    fraction * 100.0,
                    overall as f64 / 1_000_000.0,
                    total_bytes as f64 / 1_000_000.0
                ),
            );
        }
    }
    file.flush()
        .map_err(|err| download_error(format!("写入临时文件失败（{err}）")))?;
    drop(file);

    if downloaded == 0 {
        let _ = remove_path(dest_path);
        return Err(download_error(format!("下载到的文件为空：{label}")));
    }
    if !expected_sha256.is_empty() {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            let _ = remove_path(dest_path);
            return Err(download_error(format!(
                "文件校验失败（SHA-256 不匹配）：{label}"
            )));
        }
    }
    Ok(downloaded)
}

/// 流式下载单个句法模型文件，可选校验 SHA-256（小写 hex），并按总体字节上报进度。
#[allow(clippy::too_many_arguments)]
async fn download_single_file_checked(
    client: &reqwest::Client,
    url: &str,
    dest_path: &Path,
    expected_sha256: &str,
    completed_bytes: u64,
    total_bytes: u64,
    label: &str,
    on_progress: &(dyn Fn(SpeakingModelProgress) + Send + Sync),
    cancel: &tokio_util::sync::CancellationToken,
) -> AppResult<()> {
    download_single_file_checked_for(
        client,
        SYNTAX_MODEL_ID,
        "句法分析模型",
        url,
        dest_path,
        expected_sha256,
        completed_bytes,
        total_bytes,
        label,
        on_progress,
        cancel,
    )
    .await
    .map(|_| ())
}

/// 下载文件类型。
#[derive(Debug, Clone, PartialEq, Eq)]
enum DownloadedPayloadKind {
    TarBz2,
    OnnxFile { filename: String },
}

/// 校验并规范化模型下载链接：
/// - 允许 `https://`；本地测试允许 `http://127.0.0.1` / `http://localhost` / `http://[::1]`；
/// - 自动把 GitHub `blob` 页面链接转换为 `raw.githubusercontent.com` 直链。
pub fn normalize_model_download_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("请输入模型下载链接"));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| AppError::validation("下载链接格式不正确，请输入完整的 https:// 链接"))?;
    let scheme = parsed.scheme();
    let is_local_http = scheme == "http"
        && matches!(
            parsed.host_str(),
            Some("127.0.0.1") | Some("localhost") | Some("::1")
        );
    if scheme != "https" && !is_local_http {
        return Err(AppError::validation("只支持 https:// 下载链接"));
    }

    // Rewrite https://github.com/<owner>/<repo>/blob/<ref>/<path...> -> raw.githubusercontent.com
    if parsed.host_str() == Some("github.com") {
        let segments: Vec<&str> = parsed.path().trim_start_matches('/').split('/').collect();
        if segments.len() >= 5 && segments.get(2) == Some(&"blob") {
            let owner = segments.first().copied().unwrap_or_default();
            let repo = segments.get(1).copied().unwrap_or_default();
            let rest = segments.get(3..).unwrap_or_default().join("/");
            if !owner.is_empty() && !repo.is_empty() && !rest.is_empty() {
                return Ok(format!(
                    "https://raw.githubusercontent.com/{owner}/{repo}/{rest}"
                ));
            }
        }
    }

    Ok(parsed.to_string())
}

fn detect_payload_kind(category_key: &str, url: &str) -> AppResult<DownloadedPayloadKind> {
    let path_part = url.split(['?', '#']).next().unwrap_or(url);
    let lower = path_part.to_ascii_lowercase();
    if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") {
        return Ok(DownloadedPayloadKind::TarBz2);
    }
    if category_key == SYNTAX_MODEL_CATEGORY && lower.ends_with(".onnx") {
        let raw_name = path_part.rsplit('/').next().unwrap_or("model.onnx");
        let sanitized: String = raw_name
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
            .collect();
        let filename = if sanitized.to_ascii_lowercase().ends_with(".onnx") && sanitized.len() > 5 {
            sanitized
        } else {
            "model.onnx".to_string()
        };
        return Ok(DownloadedPayloadKind::OnnxFile { filename });
    }

    if category_key == SYNTAX_MODEL_CATEGORY {
        Err(AppError::validation(
            "句法模型下载链接需指向 .onnx 或 .tar.bz2 文件",
        ))
    } else {
        Err(AppError::validation(
            "ASR 模型下载链接需指向 .tar.bz2 或 .tbz2 压缩包",
        ))
    }
}

/// 在解压目录中广度优先查找第一个包含 `.onnx` 文件的目录。
fn find_syntax_model_dir(root: &Path) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    queue.push_back(root.to_path_buf());
    let mut visited = 0usize;
    while let Some(dir) = queue.pop_front() {
        let has_onnx = fs::read_dir(&dir)
            .ok()
            .map(|entries| {
                entries.flatten().any(|entry| {
                    entry
                        .path()
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx"))
                })
            })
            .unwrap_or(false);
        if has_onnx {
            return Some(dir);
        }
        visited += 1;
        if visited > 2_000 {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        children.sort();
        queue.extend(children);
    }
    None
}

fn download_cancelled_error() -> AppError {
    AppError::coded("TASK_CANCELLED", "模型下载已取消")
}

/// 事件里的错误消息去掉 `CODE: ` 前缀，只保留面向用户的中文说明。
/// 返回给调用方的 `AppError` 仍保留稳定错误码。
fn event_error_message(err: &AppError) -> String {
    let text = err.user_message();
    if let Some((code, rest)) = text.split_once(": ") {
        if !code.is_empty() && code.chars().all(|ch| ch.is_ascii_uppercase() || ch == '_') {
            return rest.to_string();
        }
    }
    text
}

// ---------------------------------------------------------------------------
// Filesystem / hashing / archive helpers
// ---------------------------------------------------------------------------

fn import_io(action: impl AsRef<str>, err: std::io::Error) -> AppError {
    AppError::coded("MODEL_IMPORT_FAILED", format!("{}：{err}", action.as_ref()))
}

fn download_error(reason: impl AsRef<str>) -> AppError {
    AppError::coded("MODEL_DOWNLOAD_FAILED", reason.as_ref())
}

fn download_io(action: impl AsRef<str>, err: std::io::Error) -> AppError {
    AppError::coded(
        "MODEL_DOWNLOAD_FAILED",
        format!("{}：{err}", action.as_ref()),
    )
}

fn network_reason(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "连接或读取超时".to_string()
    } else if err.is_connect() {
        "无法建立网络连接".to_string()
    } else {
        format!("网络请求失败：{err}")
    }
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// 十进制 MB（1 MB = 1,000,000 字节），四舍五入保留 1 位小数。
fn bytes_to_mb(bytes: u64) -> f64 {
    ((bytes as f64 / 1_000_000.0) * 10.0).round() / 10.0
}

/// 目录占用字节数（递归统计普通文件；目录不存在或不可读时返回 0）。
fn dir_size_bytes(dir: &Path) -> u64 {
    fn walk(dir: &Path, total: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                walk(&path, total);
            } else if meta.is_file() {
                *total = total.saturating_add(meta.len());
            }
        }
    }
    let mut total = 0u64;
    walk(dir, &mut total);
    total
}

/// 删除文件、目录或符号链接；不存在视为成功。
fn remove_path(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// 计算模型指纹：三个必需文件按文件名（小写）排序，各自计算 SHA-256，
/// 再把 3 个 32 字节摘要依次拼接后做 SHA-256，输出 64 位小写十六进制。
fn compute_model_sha256(files: &[PathBuf]) -> AppResult<String> {
    let mut ordered: Vec<PathBuf> = files.to_vec();
    ordered.sort_by(|a, b| {
        let name_a = a
            .file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let name_b = b
            .file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        name_a.cmp(&name_b)
    });

    let mut overall = Sha256::new();
    for path in &ordered {
        let mut file = File::open(path)
            .map_err(|err| import_io(format!("读取模型文件失败（{}）", path.display()), err))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|err| import_io(format!("读取模型文件失败（{}）", path.display()), err))?;
            if read == 0 {
                break;
            }
            if let Some(chunk) = buffer.get(..read) {
                hasher.update(chunk);
            }
        }
        overall.update(hasher.finalize());
    }
    Ok(hex::encode(overall.finalize()))
}

/// 清理下载/解压临时文件；若 `_download` 目录已空则顺手删除。
fn cleanup_download(download_root: &Path, archive_path: &Path, extract_dir: &Path) {
    let _ = remove_path(archive_path);
    let _ = remove_path(extract_dir);
    let _ = fs::remove_dir(download_root);
}

/// 同步解压 tar.bz2 到 `dest`（`tar` crate 会拒绝绝对路径与 `..` 路径穿越）。
fn extract_archive(archive_path: &Path, dest: &Path) -> AppResult<()> {
    fs::create_dir_all(dest).map_err(|err| {
        AppError::coded(
            "MODEL_EXTRACT_FAILED",
            format!("无法创建模型解压目录（{err}）"),
        )
    })?;
    let file = File::open(archive_path).map_err(|err| {
        AppError::coded(
            "MODEL_EXTRACT_FAILED",
            format!("无法读取已下载的模型压缩包（{err}）"),
        )
    })?;
    let decoder = BzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    archive.unpack(dest).map_err(|err| {
        AppError::coded(
            "MODEL_EXTRACT_FAILED",
            format!("解压离线语音模型压缩包失败（{err}），请重试或从本地导入模型文件夹"),
        )
    })?;
    Ok(())
}

/// 在解压目录中广度优先查找第一个直接包含 Whisper 必需文件的目录
/// （官方压缩包形如 `sherpa-onnx-whisper-tiny.en/<model files>`）。
/// 带深度/目录数上限，避免异常压缩包造成长时间扫描。
fn find_model_dir(root: &Path) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    queue.push_back(root.to_path_buf());
    let mut visited = 0usize;
    while let Some(dir) = queue.pop_front() {
        if find_whisper_files(&dir).is_ok() {
            return Some(dir);
        }
        visited += 1;
        if visited > 2_000 {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        children.sort();
        queue.extend(children);
    }
    None
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn normalize_url_rewrites_github_blob_and_rejects_insecure_schemes() {
        let blob = "https://github.com/org/repo/blob/main/models/ud_en.onnx";
        assert_eq!(
            normalize_model_download_url(blob).ok().as_deref(),
            Some("https://raw.githubusercontent.com/org/repo/main/models/ud_en.onnx")
        );

        let release = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-tiny.en.tar.bz2";
        assert_eq!(
            normalize_model_download_url(release).ok().as_deref(),
            Some(release)
        );

        assert!(normalize_model_download_url("http://127.0.0.1:8080/model.onnx").is_ok());
        assert!(normalize_model_download_url("http://example.com/model.onnx").is_err());
        assert!(normalize_model_download_url("ftp://example.com/model.onnx").is_err());
        assert!(normalize_model_download_url("   ").is_err());
    }

    #[test]
    fn detect_payload_kind_validates_category_extensions() {
        assert_eq!(
            detect_payload_kind("syntax", "https://example.com/parser.onnx?download=1").ok(),
            Some(DownloadedPayloadKind::OnnxFile {
                filename: "parser.onnx".to_string()
            })
        );
        assert_eq!(
            detect_payload_kind("asr", "https://example.com/model.tar.bz2").ok(),
            Some(DownloadedPayloadKind::TarBz2)
        );
        assert_eq!(
            detect_payload_kind("syntax", "https://example.com/model.tbz2").ok(),
            Some(DownloadedPayloadKind::TarBz2)
        );
        assert!(detect_payload_kind("asr", "https://example.com/model.onnx").is_err());
        assert!(detect_payload_kind("syntax", "https://example.com/model.bin").is_err());
    }

    #[tokio::test]
    async fn download_syntax_onnx_from_local_server_imports_and_cleans_up() {
        let listener = match TcpListener::bind("127.0.0.1:0").await {
            Ok(l) => l,
            Err(_) => return,
        };
        let addr = match listener.local_addr() {
            Ok(a) => a,
            Err(_) => return,
        };
        let body = b"fake-onnx-model-bytes-for-unit-test";
        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = [0u8; 1024];
                let _ = sock.read(&mut req_buf).await;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(header.as_bytes()).await;
                let _ = sock.write_all(body).await;
            }
        });

        let temp_root =
            std::env::temp_dir().join(format!("mimir_dl_syntax_{}", uuid::Uuid::new_v4().simple()));
        let models_dir = temp_root.join("models");
        let manager = ModelManager::new(models_dir.clone());
        let db_res = Database::open_in_memory();
        assert!(db_res.is_ok(), "open_in_memory failed");
        let Ok(db) = db_res else {
            let _ = remove_path(&temp_root);
            return;
        };
        let url = format!("http://{addr}/ud_en_parser.onnx");
        let phases = Arc::new(Mutex::new(Vec::<String>::new()));
        let phases_ref = Arc::clone(&phases);
        let cancel = tokio_util::sync::CancellationToken::new();

        let status = manager
            .download_model_from_url_cancellable(
                &db,
                SYNTAX_MODEL_CATEGORY,
                &url,
                &move |p| {
                    if let Ok(mut list) = phases_ref.lock() {
                        list.push(p.phase);
                    }
                },
                &cancel,
            )
            .await;

        let _ = server.await;
        let _ = remove_path(&temp_root);

        assert!(status.is_ok(), "expected download success: {status:?}");
        if let Ok(s) = status {
            assert_eq!(s.id, SYNTAX_MODEL_ID);
            assert!(s.is_installed);
            let recorded = phases.lock().map(|g| g.clone()).unwrap_or_default();
            assert!(recorded.iter().any(|p| p == "downloading"));
            assert!(recorded.iter().any(|p| p == "importing"));
            assert_eq!(recorded.last().map(String::as_str), Some("done"));
        }
    }
}
