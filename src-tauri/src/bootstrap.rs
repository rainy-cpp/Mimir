//! Application startup: paths, database, dictionary, TTS and first-run seeding.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tauri::Manager;

use crate::clock::now_ms;
use crate::db::repo_materials::{count_materials, find_material};
use crate::db::repo_settings::{
    get_setting, set_setting, KEY_DEMO_CATALOG_VERSION, KEY_DEMO_MEDIA_VERSION, KEY_DEMO_SEEDED,
};
use crate::db::repo_voice::ensure_defaults;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::infra::dev_trace::DevTraceBuffer;
use crate::infra::tasks::TaskRegistry;
use crate::services::dict_service::DictService;
use crate::services::material_service::{
    import_material, import_material_with_id, is_valid_material_id,
    refresh_material_media_from_files, validate_title,
};
use crate::services::model_manager::{ModelManager, ENGINE_IDLE_TTL};
use crate::services::tts::TtsManager;
use crate::state::AppState;

/// New Mimir 2.0 database filename.
pub const MIMIR_DB_FILENAME: &str = "mimir.db";
/// Legacy v1.x database filename (migrated atomically on first launch).
pub const LEGACY_DB_FILENAME: &str = "ielts-lite.db";

/// Marker stored in `app_settings.demo_media_version` once this generation of
/// bundled demo audio/SRT/timeline has been applied to a library (freshly
/// seeded from a stable-ID manifest or refreshed in place). The v1.2 bundle
/// keeps the natural-speed media from v1.1; the version string is bumped so a
/// v1.1 library runs through the refresh/catalog pass once. Changing
/// `DEMO_MEDIA_VERSION` makes existing libraries refresh again.
pub const DEMO_MEDIA_VERSION: &str = "natural-1.2.0";

/// Current bundled demo **catalog** generation. Entries in `manifest.json`
/// carry `catalogVersion` (default 1); an entry whose `catalogVersion` is
/// greater than the highest catalog generation this library has already seen
/// is a *new catalog entry* and is imported once if it is missing. Entries
/// from an already-seen catalog generation are never resurrected after the
/// user deletes them. v1.2 adds the third set (`garden`) with version 2.
pub const DEMO_CATALOG_VERSION: u32 = 2;

/// Upper bound for `catalogVersion` in a manifest (sanity check only).
const MAX_DEMO_CATALOG_VERSION: u32 = 1_000;

/// Stable IDs pinned by the demo manifest (`resources/demo/manifest.json`) and
/// by existing user libraries, so audio/timeline refreshes and catalog
/// additions keep the same material/sentence IDs (dictation history, FSRS
/// contexts, WebDAV sync).
pub const DEMO_RENTING_ID: &str = "mat_4356474dbdaf637ab358f4d6";
pub const DEMO_CAMPUS_ID: &str = "mat_ffe7830d12b2921f6ff3f5fe";
pub const DEMO_GARDEN_ID: &str = "mat_7a4e9c2b1d6f8035a1c4e9b7";

fn default_catalog_version() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoEntry {
    /// Optional stable material ID (v1.1 manifests). Legacy manifests without
    /// `id` keep the deterministic content-hash ID behaviour.
    #[serde(default)]
    pub id: Option<String>,
    /// Catalog generation that introduced this entry (v1.2 manifests;
    /// defaults to 1 for legacy manifests that omit `catalogVersion`).
    #[serde(default = "default_catalog_version")]
    pub catalog_version: u32,
    pub title: String,
    pub audio_file: String,
    pub srt_file: String,
}

fn boxed(err: impl std::fmt::Display) -> Box<dyn std::error::Error> {
    Box::new(std::io::Error::other(err.to_string()))
}

/// Find the directory that contains `ecdict_lite.db` and `demo/`.
/// Handles bundled resources, dev binaries and `cargo test` layouts.
pub fn resolve_resources_dir(handle: &tauri::AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = handle.path().resource_dir() {
        candidates.push(dir.join("resources"));
        candidates.push(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join("resources"));
            if let Some(parent) = exe_dir.parent() {
                candidates.push(parent.join("resources"));
            }
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources"));

    candidates
        .iter()
        .find(|candidate| candidate.join("ecdict_lite.db").is_file())
        .or_else(|| candidates.first())
        .cloned()
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources"))
}

/// Losslessly migrate legacy v1.x data (`ielts-lite.db` or sibling legacy app
/// data directory) into `data_dir/mimir.db` before opening the database.
/// Never overwrites an existing `mimir.db`.
pub fn migrate_legacy_data_if_needed(data_dir: &Path) -> AppResult<bool> {
    let target_db = data_dir.join(MIMIR_DB_FILENAME);
    if target_db.is_file() && fs::metadata(&target_db).map(|m| m.len()).unwrap_or(0) > 0 {
        return Ok(false);
    }

    // 1. Same directory rename: `ielts-lite.db` -> `mimir.db` (+ WAL/SHM sidecars).
    let same_dir_legacy = data_dir.join(LEGACY_DB_FILENAME);
    if same_dir_legacy.is_file() && fs::metadata(&same_dir_legacy).map(|m| m.len()).unwrap_or(0) > 0
    {
        move_sqlite_with_sidecars(&same_dir_legacy, &target_db)?;
        log::info!(
            "已无损迁移旧数据库：{} -> {}",
            same_dir_legacy.display(),
            target_db.display()
        );
        return Ok(true);
    }

    // 2. Sibling legacy app_data_dir (e.g. `com.ieltslite.app` -> `com.mimir.app`).
    // Stage every copied artifact first, move media dirs, then atomically rename
    // the staged DB as the final commit point. A failure never leaves a partial
    // `mimir.db` behind (so startup can abort instead of opening an empty DB).
    if let Some(parent) = data_dir.parent() {
        for legacy_dir_name in ["com.ieltslite.app", "ielts-lite"] {
            let legacy_dir = parent.join(legacy_dir_name);
            if legacy_dir == data_dir || !legacy_dir.is_dir() {
                continue;
            }
            let legacy_db = legacy_dir.join(LEGACY_DB_FILENAME);
            if legacy_db.is_file() && fs::metadata(&legacy_db).map(|m| m.len()).unwrap_or(0) > 0 {
                fs::create_dir_all(data_dir)?;
                migrate_sibling_dir(&legacy_dir, data_dir, &target_db)?;
                log::info!(
                    "已从旧应用目录无损迁移数据：{} -> {}",
                    legacy_dir.display(),
                    data_dir.display()
                );
                return Ok(true);
            }
        }
    }

    Ok(false)
}

fn move_sqlite_with_sidecars(src: &Path, dst: &Path) -> AppResult<()> {
    fs::rename(src, dst)?;
    for suffix in ["-wal", "-shm"] {
        let mut s_os = src.as_os_str().to_os_string();
        s_os.push(suffix);
        let src_sidecar = PathBuf::from(s_os);
        if src_sidecar.is_file() {
            let mut d_os = dst.as_os_str().to_os_string();
            d_os.push(suffix);
            let dst_sidecar = PathBuf::from(d_os);
            if let Err(err) = fs::rename(&src_sidecar, &dst_sidecar) {
                // Best-effort rollback of the main DB rename so the legacy
                // database remains usable after an incomplete migration.
                let _ = fs::rename(dst, src);
                return Err(err.into());
            }
        }
    }
    Ok(())
}

fn copy_sqlite_with_sidecars(src: &Path, dst: &Path) -> AppResult<()> {
    fs::copy(src, dst)?;
    for suffix in ["-wal", "-shm"] {
        let mut s_os = src.as_os_str().to_os_string();
        s_os.push(suffix);
        let src_sidecar = PathBuf::from(s_os);
        if src_sidecar.is_file() {
            let mut d_os = dst.as_os_str().to_os_string();
            d_os.push(suffix);
            let dst_sidecar = PathBuf::from(d_os);
            fs::copy(&src_sidecar, &dst_sidecar)?;
        }
    }
    Ok(())
}

fn cleanup_staged_db(db_path: &Path) {
    let _ = fs::remove_file(db_path);
    for suffix in ["-wal", "-shm"] {
        let mut os = db_path.as_os_str().to_os_string();
        os.push(suffix);
        let _ = fs::remove_file(PathBuf::from(os));
    }
}

fn migrate_sibling_dir(legacy_dir: &Path, data_dir: &Path, target_db: &Path) -> AppResult<()> {
    let staging = data_dir.join(".legacy-migration-staging");
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let staged_db = staging.join(MIMIR_DB_FILENAME);

    let staged_result = (|| -> AppResult<()> {
        copy_sqlite_with_sidecars(&legacy_dir.join(LEGACY_DB_FILENAME), &staged_db)?;
        for sub in ["materials", "models"] {
            let src_sub = legacy_dir.join(sub);
            if src_sub.is_dir() {
                copy_dir_recursive(&src_sub, &staging.join(sub))?;
            }
        }
        Ok(())
    })();
    if let Err(err) = staged_result {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    // Move media directories first (only when the destination does not exist),
    // remembering what we created so a later DB commit failure can roll back.
    let mut moved_dirs: Vec<PathBuf> = Vec::new();
    let mut commit_result: AppResult<()> = Ok(());
    for sub in ["materials", "models"] {
        let staged_sub = staging.join(sub);
        let dst_sub = data_dir.join(sub);
        if staged_sub.is_dir() && !dst_sub.exists() {
            if let Err(err) = fs::rename(&staged_sub, &dst_sub) {
                commit_result = Err(err.into());
                break;
            }
            moved_dirs.push(dst_sub);
        }
    }
    if commit_result.is_ok() {
        // Commit point: rename the database into place, then its WAL sidecars.
        if let Err(err) = fs::rename(&staged_db, target_db) {
            commit_result = Err(err.into());
        } else {
            for suffix in ["-wal", "-shm"] {
                let mut s_os = staged_db.as_os_str().to_os_string();
                s_os.push(suffix);
                let staged_sidecar = PathBuf::from(s_os);
                if staged_sidecar.is_file() {
                    let mut d_os = target_db.as_os_str().to_os_string();
                    d_os.push(suffix);
                    if let Err(err) = fs::rename(&staged_sidecar, PathBuf::from(d_os)) {
                        cleanup_staged_db(target_db);
                        commit_result = Err(err.into());
                        break;
                    }
                }
            }
        }
    }
    if let Err(err) = commit_result {
        cleanup_staged_db(target_db);
        for dir in moved_dirs {
            let _ = fs::remove_dir_all(dir);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> AppResult<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

pub fn build_state(app: &tauri::App) -> Result<AppState, Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let data_dir = handle.path().app_data_dir().map_err(boxed)?;
    let cache_dir = handle.path().app_cache_dir().map_err(boxed)?;
    let resources_dir = resolve_resources_dir(&handle);
    let tts_cache_dir = cache_dir.join("tts");

    fs::create_dir_all(&data_dir).map_err(boxed)?;
    fs::create_dir_all(&tts_cache_dir).map_err(boxed)?;
    let models_dir = data_dir.join("models");
    fs::create_dir_all(&models_dir).map_err(boxed)?;

    // Never silently create an empty mimir.db when legacy data exists but could
    // not be migrated: abort startup and surface the error to the caller.
    migrate_legacy_data_if_needed(&data_dir).map_err(boxed)?;

    let db_path = data_dir.join(MIMIR_DB_FILENAME);
    let db = Database::open(&db_path).map_err(boxed)?;
    log::info!("数据库已就绪：{}", db_path.display());

    let dict_path = resources_dir.join("ecdict_lite.db");
    let dict = DictService::open(&dict_path).map_err(boxed)?;
    log::info!(
        "离线词典已加载：{}（{} bytes）",
        dict_path.display(),
        fs::metadata(&dict_path).map(|m| m.len()).unwrap_or(0)
    );

    let tts = Arc::new(TtsManager::new(tts_cache_dir.clone()));
    let models = Arc::new(ModelManager::new(models_dir.clone()));
    let translator = Arc::new(crate::features::translation::OpusTranslatorManager::new(
        models_dir,
        resources_dir.clone(),
    ));
    let tasks = TaskRegistry::new();
    let dev_trace = Arc::new(DevTraceBuffer::new());
    let now = now_ms();
    db.with_conn(|conn| ensure_defaults(conn, now))
        .map_err(boxed)?;

    let materials_dir = data_dir.join("materials");
    let demo_dir = resources_dir.join("demo");
    match seed_demo_materials(&db, &materials_dir, &demo_dir, now) {
        Ok(imported) if imported > 0 => log::info!("首次启动：已植入 {imported} 套演示材料"),
        Ok(_) => log::debug!("演示材料无需植入或已存在"),
        Err(err) => log::warn!("植入演示材料失败（不影响启动）：{err}"),
    }
    match refresh_demo_media(&db, &materials_dir, &demo_dir) {
        Ok(changed) if changed > 0 => {
            log::info!("已刷新/新增 {changed} 套内置演示材料（v1.2 本地语料库）");
        }
        Ok(_) => log::debug!("内置演示材料无需刷新/新增"),
        Err(err) => log::warn!("刷新演示音频失败（不影响启动）：{err}"),
    }

    match db.with_conn(crate::db::repo_writing::seed_builtin_writing_materials) {
        Ok(inserted) if inserted > 0 => {
            log::info!("首次启动：已植入 {inserted} 条内置写作素材")
        }
        Ok(_) => log::debug!("内置写作素材无需植入或已存在"),
        Err(err) => log::warn!("植入内置写作素材失败（不影响启动）：{err}"),
    }

    match crate::features::writing::patterns::seed_builtin_sentence_patterns(
        &db,
        &resources_dir,
        now,
        false,
    ) {
        Ok(report) if report.imported_count > 0 => {
            log::info!(
                "首次启动：已自动导入 {} 组雅思高频句式题库",
                report.imported_count
            );
        }
        Ok(_) => {}
        Err(err) => log::warn!("植入内置 100 组句式失败（不影响启动）：{err}"),
    }

    match crate::features::vocab::service::seed_builtin_ielts_vocab_passages(
        &db,
        &dict,
        &resources_dir,
        now,
        false,
    ) {
        Ok(report) if report.imported_count > 0 => {
            log::info!(
                "首次启动：已按雅思词汇书章节自动导入 {} 章短文（共 {} 个目标词）",
                report.imported_count,
                report.total_targets
            );
        }
        Ok(_) => log::debug!("内置雅思 22 章背单词短文无需植入或已存在"),
        Err(err) => log::warn!("植入内置雅思 22 章短文失败（不影响启动）：{err}"),
    }

    // Phase 1.2: Harper GEC worker is strictly lazy-loaded on first writing check
    // (no startup warm-up). Spawn a lightweight idle reaper to release idle ASR
    // engines after 5 minutes and periodically shrink SQLite memory / WAL.
    let reaper_models = Arc::clone(&models);
    let reaper_translator = Arc::clone(&translator);
    let reaper_db = db.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        // Skip immediate first tick.
        interval.tick().await;
        loop {
            interval.tick().await;
            let asr_evicted = reaper_models.evict_if_idle(ENGINE_IDLE_TTL);
            let tr_evicted =
                reaper_translator.evict_if_idle(crate::features::translation::OPUS_IDLE_TTL);
            if asr_evicted || tr_evicted {
                reaper_db.checkpoint_and_shrink();
            }
        }
    });

    Ok(AppState {
        db,
        data_dir,
        tts_cache_dir,
        resources_dir,
        dict: Arc::new(dict),
        tts,
        models,
        tasks,
        dev_trace,
        lan_sync: Arc::new(crate::features::sync::LanSyncRuntime::new()),
        translator,
    })
}

fn safe_demo_file_name(name: &str) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    let path = Path::new(name);
    path.file_name().and_then(|part| part.to_str()) == Some(name) && !name.contains(['/', '\\'])
}

/// Read and deserialize `<demo_root>/manifest.json`. Returns `Ok(None)` when
/// the manifest file is absent (unbundled dev/test layout).
fn load_demo_manifest(demo_root: &Path) -> AppResult<Option<Vec<DemoEntry>>> {
    let manifest_path = demo_root.join("manifest.json");
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|err| AppError::material(format!("无法读取演示材料 manifest：{err}")))?;
    let entries: Vec<DemoEntry> = serde_json::from_str(&raw)
        .map_err(|err| AppError::material(format!("演示材料 manifest 格式错误：{err}")))?;
    for (index, entry) in entries.iter().enumerate() {
        if !(1..=MAX_DEMO_CATALOG_VERSION).contains(&entry.catalog_version) {
            return Err(AppError::material(format!(
                "演示材料 manifest 第 {} 项 catalogVersion 非法（{}，允许 1..={MAX_DEMO_CATALOG_VERSION}）",
                index + 1,
                entry.catalog_version
            )));
        }
    }
    Ok(Some(entries))
}

fn valid_stable_id(entry: &DemoEntry) -> Option<&str> {
    entry.id.as_deref().filter(|id| is_valid_material_id(id))
}

/// True when the manifest carries a non-empty, fully stable-ID demo set
/// (the v1.1 bundle). Legacy manifests without IDs must not write the media
/// version marker: the old deterministic-ID behaviour stays in effect.
fn all_entries_have_stable_ids(entries: &[DemoEntry]) -> bool {
    !entries.is_empty() && entries.iter().all(|entry| valid_stable_id(entry).is_some())
}

/// Seed bundled demo materials once. Returns how many materials were imported.
///
/// - If `demo_seeded=1`, do nothing (deleted demos stay deleted).
/// - If any user material already exists, just mark seeded and do nothing.
/// - If the demo manifest is missing, leave the flag unset so a later packaged
///   resource can still seed.
/// - Entries with a valid stable `id` (v1.1 manifests) are imported under that
///   exact ID via `import_material_with_id`; entries without `id` keep the
///   legacy deterministic-ID import.
/// - A new catalog entry (`catalogVersion > 1`, e.g. v1.2 garden) must carry a
///   valid stable `id`; otherwise the manifest is rejected during pre-flight.
/// - After a fully successful seed of a manifest where every entry has a valid
///   stable ID, `demo_media_version` (current media generation) and
///   `demo_catalog_version` (highest `catalogVersion` in the manifest; 1 for a
///   legacy manifest without the field) are written too. A fresh install then
///   has nothing left to refresh/add on the next startup, while a legacy
///   manifest without stable IDs gets no version markers at all.
pub fn seed_demo_materials(
    db: &Database,
    materials_root: &Path,
    demo_root: &Path,
    now: i64,
) -> AppResult<usize> {
    if db
        .with_conn(|conn| get_setting(conn, KEY_DEMO_SEEDED))?
        .as_deref()
        == Some("1")
    {
        return Ok(0);
    }
    if db.with_conn(count_materials)? > 0 {
        db.with_conn(|conn| set_setting(conn, KEY_DEMO_SEEDED, "1"))?;
        return Ok(0);
    }
    let Some(entries) = load_demo_manifest(demo_root)? else {
        log::warn!(
            "未找到演示材料 manifest：{}",
            demo_root.join("manifest.json").display()
        );
        return Ok(0);
    };
    let write_media_version = all_entries_have_stable_ids(&entries);

    // Pre-flight every entry before importing anything, so a malformed
    // manifest (unsafe id, missing files, bad title) never leaves a half-seeded
    // library behind that would then be marked as seeded on the next launch.
    let mut validated: Vec<(&DemoEntry, PathBuf, PathBuf)> = Vec::with_capacity(entries.len());
    let mut failures: Vec<String> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if !safe_demo_file_name(&entry.audio_file) || !safe_demo_file_name(&entry.srt_file) {
            failures.push(format!("manifest 第 {} 项文件名非法", index + 1));
            continue;
        }
        if entry.id.is_some() && valid_stable_id(entry).is_none() {
            failures.push(format!(
                "manifest 第 {} 项 id 非法：{}",
                index + 1,
                entry.id.as_deref().unwrap_or_default()
            ));
            continue;
        }
        if entry.id.is_none() && entry.catalog_version > 1 {
            failures.push(format!(
                "manifest 第 {} 项缺少稳定 id（catalogVersion {} 的新目录条目必须带 id）",
                index + 1,
                entry.catalog_version
            ));
            continue;
        }
        if let Err(err) = validate_title(&entry.title) {
            failures.push(format!("manifest 第 {} 项标题非法：{err}", index + 1));
            continue;
        }
        let audio_path = demo_root.join(&entry.audio_file);
        let srt_path = demo_root.join(&entry.srt_file);
        if !audio_path.is_file() || !srt_path.is_file() {
            failures.push(format!(
                "演示音频或字幕缺失：{} / {}",
                entry.audio_file, entry.srt_file
            ));
            continue;
        }
        validated.push((entry, audio_path, srt_path));
    }
    if !failures.is_empty() {
        return Err(AppError::material(format!(
            "部分演示材料植入失败：{}",
            failures.join("；")
        )));
    }

    let mut imported = 0_usize;
    for (index, (entry, audio_path, srt_path)) in validated.iter().enumerate() {
        let now_ms = now + index as i64;
        let result = match entry.id.as_deref() {
            Some(stable_id) => import_material_with_id(
                db,
                materials_root,
                stable_id,
                &entry.title,
                audio_path,
                srt_path,
                now_ms,
            ),
            None => import_material(
                db,
                materials_root,
                &entry.title,
                audio_path,
                srt_path,
                now_ms,
            ),
        };
        match result {
            Ok(_) => imported += 1,
            Err(err) => failures.push(format!("{}：{err}", entry.title)),
        }
    }
    if !failures.is_empty() {
        return Err(AppError::material(format!(
            "部分演示材料植入失败：{}",
            failures.join("；")
        )));
    }

    let manifest_catalog_version = entries
        .iter()
        .map(|entry| entry.catalog_version)
        .max()
        .unwrap_or(1);
    db.transaction(|tx| {
        set_setting(tx, KEY_DEMO_SEEDED, "1")?;
        if write_media_version {
            set_setting(tx, KEY_DEMO_MEDIA_VERSION, DEMO_MEDIA_VERSION)?;
            set_setting(
                tx,
                KEY_DEMO_CATALOG_VERSION,
                &manifest_catalog_version.to_string(),
            )?;
        }
        Ok(())
    })?;
    Ok(imported)
}

/// One entry's outcome in a refresh/catalog pass.
enum RefreshOutcome {
    Refreshed,
    Added,
    Skipped,
}

/// Process one manifest entry for `refresh_demo_media`.
///
/// - Material exists: refresh its media/timeline in place only when the stored
///   media marker is not current (`needs_media_refresh`); otherwise skip it
///   entirely (existing data is never touched during a catalog-only pass).
/// - Material is missing and `catalogVersion > previous_catalog`: this is a new
///   catalog entry -> import it under its stable ID (counts as "added").
/// - Material is missing but its catalog generation was already seen: the user
///   deleted it -> never resurrect it; skip.
/// - A new catalog entry without a valid stable ID is an error, so no markers
///   are written and the next startup retries.
fn refresh_catalog_entry(
    db: &Database,
    materials_root: &Path,
    demo_root: &Path,
    entry: &DemoEntry,
    needs_media_refresh: bool,
    previous_catalog: u32,
    imported_at: i64,
) -> AppResult<RefreshOutcome> {
    if !safe_demo_file_name(&entry.audio_file) || !safe_demo_file_name(&entry.srt_file) {
        return Err(AppError::material("manifest 条目文件名非法"));
    }
    let audio_path = demo_root.join(&entry.audio_file);
    let srt_path = demo_root.join(&entry.srt_file);
    let is_new_catalog_entry = entry.catalog_version > previous_catalog;

    match valid_stable_id(entry) {
        Some(stable_id) => {
            let existing = db.with_conn(|conn| find_material(conn, stable_id))?;
            if existing.is_some() {
                if !needs_media_refresh {
                    // Media already current: only catalog additions are handled
                    // in this pass, existing entries stay untouched.
                    return Ok(RefreshOutcome::Skipped);
                }
                let refreshed = refresh_material_media_from_files(
                    db,
                    materials_root,
                    stable_id,
                    &entry.title,
                    &audio_path,
                    &srt_path,
                )?;
                return Ok(if refreshed {
                    RefreshOutcome::Refreshed
                } else {
                    // Title mismatch (warned inside) or the row vanished
                    // concurrently: never overwrite foreign data.
                    RefreshOutcome::Skipped
                });
            }
            if !is_new_catalog_entry {
                // Deleted by the user inside a catalog generation this library
                // has already seen: never resurrect it.
                return Ok(RefreshOutcome::Skipped);
            }
            import_material_with_id(
                db,
                materials_root,
                stable_id,
                &entry.title,
                &audio_path,
                &srt_path,
                imported_at,
            )?;
            Ok(RefreshOutcome::Added)
        }
        None => {
            if let Some(invalid_id) = entry.id.as_deref() {
                if is_new_catalog_entry {
                    return Err(AppError::material(format!(
                        "新目录条目缺少合法稳定 id（{invalid_id}）"
                    )));
                }
                log::warn!(
                    "演示 manifest 条目 `{}` 的 id 非法，已跳过刷新：{invalid_id}",
                    entry.title
                );
                return Ok(RefreshOutcome::Skipped);
            }
            if is_new_catalog_entry {
                return Err(AppError::material(format!(
                    "新目录条目 `{}`（catalogVersion {}）缺少稳定 id，无法按稳定 ID 导入",
                    entry.title, entry.catalog_version
                )));
            }
            // Legacy entry without an ID (mixed/old manifest): nothing we can
            // address in place; leave it alone.
            Ok(RefreshOutcome::Skipped)
        }
    }
}

/// Apply the bundled demo media + catalog to an existing library (v1.2).
///
/// This is the single startup migration entry point; it decouples two jobs:
///
/// 1. **Media refresh** (existing materials): when `demo_media_version` is not
///    `DEMO_MEDIA_VERSION`, every existing demo material whose title still
///    matches the manifest is refreshed in place by
///    `refresh_material_media_from_files` (audio/SRT swapped via temp files +
///    rename, sentence timeline upserted in one transaction). Material ID,
///    sentence IDs, `created_at`, dictation logs, FSRS cards/contexts and
///    review logs are preserved; hidden (`audio_path = ''`) demos are restored.
/// 2. **Catalog additions** (missing materials): the highest catalog generation
///    this library has already seen is `demo_catalog_version` if present, else
///    `1` when `demo_seeded=1` (a pre-v1.2 library) and `0` otherwise. A
///    missing material whose manifest `catalogVersion` is greater than that is
///    imported once as a new catalog entry (`import_material_with_id`). A
///    missing material from an already-seen generation is treated as
///    user-deleted and is never resurrected.
///
/// Early return: only when `demo_media_version == DEMO_MEDIA_VERSION` **and**
/// the stored `demo_catalog_version` is at least the current catalog
/// generation (`max(DEMO_CATALOG_VERSION, manifest max catalogVersion)`).
///
/// Markers: on success (every entry refreshed/added or legitimately skipped)
/// one transaction writes `demo_media_version = DEMO_MEDIA_VERSION`,
/// `demo_catalog_version = max(current catalog, previous)`, and
/// `demo_seeded = 1`. On any entry failure the markers are left untouched and
/// an `Err` is returned so the next startup retries (entries already handled
/// are idempotent on retry). The returned count is refreshed + added.
///
/// Missing manifest -> `Ok(0)` (markers untouched). A legacy manifest with
/// neither stable IDs nor any `catalogVersion > 1` is a pre-v1.1 fixture:
/// `Ok(0)` and no markers are written, so a later stable-ID bundle can still
/// migrate the library.
pub fn refresh_demo_media(
    db: &Database,
    materials_root: &Path,
    demo_root: &Path,
) -> AppResult<usize> {
    let stored_media = db.with_conn(|conn| get_setting(conn, KEY_DEMO_MEDIA_VERSION))?;
    let stored_catalog_raw = db.with_conn(|conn| get_setting(conn, KEY_DEMO_CATALOG_VERSION))?;
    let stored_catalog = stored_catalog_raw
        .as_deref()
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| raw.parse::<u32>().ok());
    if stored_catalog_raw
        .as_deref()
        .is_some_and(|raw| !raw.trim().is_empty())
        && stored_catalog.is_none()
    {
        log::warn!("忽略无法解析的 demo_catalog_version 设置，将重新执行目录检查");
    }

    let Some(entries) = load_demo_manifest(demo_root)? else {
        log::debug!(
            "未找到演示材料 manifest，跳过演示媒体/目录刷新：{}",
            demo_root.join("manifest.json").display()
        );
        return Ok(0);
    };
    let manifest_catalog_version = entries
        .iter()
        .map(|entry| entry.catalog_version)
        .max()
        .unwrap_or(1);
    let current_catalog_version = DEMO_CATALOG_VERSION.max(manifest_catalog_version);

    if stored_media.as_deref() == Some(DEMO_MEDIA_VERSION)
        && stored_catalog.is_some_and(|seen| seen >= current_catalog_version)
    {
        return Ok(0);
    }

    // A manifest with neither stable IDs nor any catalogVersion > 1 is a
    // legacy (pre-v1.1) fixture: nothing to address in place and no markers to
    // write (a later stable-ID bundle must still be able to migrate).
    let has_stable_or_catalog_entries = entries
        .iter()
        .any(|entry| entry.catalog_version > 1 || valid_stable_id(entry).is_some());
    if !has_stable_or_catalog_entries {
        log::debug!("演示材料 manifest 未带稳定 id / catalogVersion，跳过演示媒体/目录刷新");
        return Ok(0);
    }

    // Highest catalog generation this library has already seen. A pre-v1.2
    // library has no catalog marker: seeded libraries are treated as having
    // seen catalog 1 (so their catalog-2 entries are new, catalog-1 entries
    // are not resurrected); unseeded libraries start from 0 (all entries new).
    let previous_catalog = match stored_catalog {
        Some(seen) => seen,
        None => {
            let seeded = db.with_conn(|conn| get_setting(conn, KEY_DEMO_SEEDED))?;
            if seeded.as_deref() == Some("1") {
                1
            } else {
                0
            }
        }
    };
    let needs_media_refresh = stored_media.as_deref() != Some(DEMO_MEDIA_VERSION);
    let imported_at = now_ms();

    let mut refreshed = 0_usize;
    let mut added = 0_usize;
    let mut failures: Vec<String> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        // Stagger created_at by manifest index so newly imported entries keep
        // manifest order in the material list.
        let entry_imported_at = imported_at + index as i64;
        match refresh_catalog_entry(
            db,
            materials_root,
            demo_root,
            entry,
            needs_media_refresh,
            previous_catalog,
            entry_imported_at,
        ) {
            Ok(RefreshOutcome::Refreshed) => refreshed += 1,
            Ok(RefreshOutcome::Added) => added += 1,
            Ok(RefreshOutcome::Skipped) => {}
            Err(err) => {
                log::warn!(
                    "刷新/新增演示材料失败（第 {} 项 {}）：{err}",
                    index + 1,
                    entry.title
                );
                failures.push(format!(
                    "{}（{}）：{err}",
                    entry.title,
                    entry.id.as_deref().unwrap_or("无 id")
                ));
            }
        }
    }
    if !failures.is_empty() {
        log::warn!(
            "刷新/新增演示材料失败（{} 项，未写入版本标记，下次启动重试）：{}",
            failures.len(),
            failures.join("；")
        );
        return Err(AppError::material(format!(
            "部分演示材料刷新/新增失败：{}",
            failures.join("；")
        )));
    }

    let next_catalog_version = current_catalog_version.max(previous_catalog);
    db.transaction(|tx| {
        set_setting(tx, KEY_DEMO_MEDIA_VERSION, DEMO_MEDIA_VERSION)?;
        set_setting(
            tx,
            KEY_DEMO_CATALOG_VERSION,
            &next_catalog_version.to_string(),
        )?;
        set_setting(tx, KEY_DEMO_SEEDED, "1")?;
        Ok(())
    })?;
    log::info!(
        "演示材料同步完成：刷新 {refreshed} 套、新增 {added} 套（media={DEMO_MEDIA_VERSION}，catalog={next_catalog_version}）"
    );
    Ok(refreshed + added)
}
