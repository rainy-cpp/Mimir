//! Material import / deletion / progress orchestration.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::core::subtitle_parser::{merge_segments_into_sentences, parse_srt, RawSegment};
use crate::db::repo_dictation::get_material_progress;
use crate::db::repo_materials::{
    delete_material as repo_delete_material, find_material, get_sentences as repo_get_sentences,
    insert_material, list_materials as repo_list_materials, repair_material_media, MaterialRecord,
};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::infra::combinators::{stream_copy_and_hash, stream_hash_file};
use crate::models::{MaterialSummary, SentenceProgress, SentenceSegment};

pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_SRT_BYTES: u64 = 5 * 1024 * 1024;
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "wav", "m4a", "aac", "ogg", "flac", "webm"];

/// Return the supported lowercase audio extension, or a clear validation error.
pub fn audio_extension(path: &Path) -> AppResult<String> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    if ext.is_empty() {
        return Err(AppError::material(
            "音频文件缺少扩展名，请选择 MP3 / WAV / M4A / OGG / FLAC 等常见格式",
        ));
    }
    if !AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return Err(AppError::material(format!(
            "暂不支持 `.{ext}` 音频，请转换为 MP3 / WAV / M4A / OGG / FLAC 后重试"
        )));
    }
    Ok(ext)
}

/// Validate and trim a material title (`<= MAX_TITLE_CHARS`, no control
/// characters). Shared by import, seeded demo import and demo media refresh.
pub fn validate_title(title: &str) -> AppResult<String> {
    let cleaned = title.trim();
    if cleaned.is_empty() {
        return Err(AppError::validation("材料标题不能为空"));
    }
    if cleaned.chars().count() > MAX_TITLE_CHARS {
        return Err(AppError::validation(format!(
            "材料标题不能超过 {MAX_TITLE_CHARS} 个字符"
        )));
    }
    if cleaned.chars().any(|c| c.is_control()) {
        return Err(AppError::validation("材料标题不能包含控制字符"));
    }
    Ok(cleaned.to_string())
}

pub fn normalize_srt_text(srt: &str) -> String {
    srt.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .to_string()
}

fn hash_file_hex(path: &Path) -> AppResult<String> {
    stream_hash_file(path)
}

/// Deterministic material ID from normalized title + SRT text + audio bytes.
/// This lets identical imports on two devices align their sentence/card IDs
/// during WebDAV sync.
pub fn material_id_from_parts(title: &str, normalized_srt: &str, audio_hash_hex: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(title.trim().as_bytes());
    hasher.update(b"\n");
    hasher.update(normalized_srt.as_bytes());
    hasher.update(b"\n");
    hasher.update(audio_hash_hex.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("mat_{}", digest.get(..24).unwrap_or(&digest))
}

fn cleanup_dir(path: &Path) {
    if path.exists() {
        if let Err(err) = fs::remove_dir_all(path) {
            log::warn!("清理导入目录失败（{}）：{err}", path.display());
        }
    }
}

fn write_material_assets(
    material_dir: &Path,
    audio_path: &Path,
    audio_ext: &str,
    normalized_srt: &str,
) -> AppResult<PathBuf> {
    fs::create_dir_all(material_dir)?;
    let stored_audio = material_dir.join(format!("audio.{audio_ext}"));
    // 64 KB buffered streaming copy + SHA-256 in one pass (no whole-file Vec).
    let _ = stream_copy_and_hash(audio_path, &stored_audio)?;
    let stored_srt = material_dir.join("subtitle.srt");
    let mut srt_file = File::create(&stored_srt)?;
    srt_file.write_all(normalized_srt.as_bytes())?;
    srt_file.write_all(b"\n")?;
    Ok(stored_audio)
}

/// Validate a stable material ID: `mat_` followed by exactly 24 lowercase
/// hexadecimal characters (the shape produced by `material_id_from_parts`).
///
/// Stable IDs are used as directory names under the app-owned materials root,
/// so anything outside this shape (`/`, `\`, `..`, uppercase, ...) must be
/// rejected before it can reach the filesystem. v1.1 bundled demo materials
/// pin these IDs so existing dictation/review history and WebDAV snapshots
/// keep pointing at the same material/sentence IDs after the audio changes.
pub fn is_valid_material_id(id: &str) -> bool {
    let Some(hex) = id.strip_prefix("mat_") else {
        return false;
    };
    hex.len() == 24
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Everything validated/parsed up-front for an import or an in-place demo
/// media refresh. Produced by [`prepare_import`] so import, import-with-id and
/// refresh all share exactly the same validation and SRT parsing.
struct PreparedImport {
    title: String,
    audio_source: PathBuf,
    audio_ext: String,
    normalized_srt: String,
    segments: Vec<RawSegment>,
}

fn prepare_import(title: &str, audio_path: &Path, srt_path: &Path) -> AppResult<PreparedImport> {
    let title = validate_title(title)?;
    let audio_ext = audio_extension(audio_path)?;
    let metadata = fs::metadata(audio_path).map_err(|err| {
        AppError::material(format!(
            "找不到音频文件或无法读取：{}（{err}）",
            audio_path.display()
        ))
    })?;
    if !metadata.is_file() {
        return Err(AppError::material("请选择有效的音频文件（不是文件夹）"));
    }
    if metadata.len() == 0 {
        return Err(AppError::material("音频文件内容为空，请重新选择"));
    }
    let srt_metadata = fs::metadata(srt_path).map_err(|err| {
        AppError::material(format!(
            "找不到字幕文件或无法读取：{}（{err}）",
            srt_path.display()
        ))
    })?;
    if !srt_metadata.is_file() {
        return Err(AppError::material(
            "请选择有效的 SRT 字幕文件（不是文件夹）",
        ));
    }
    if srt_metadata.len() > MAX_SRT_BYTES {
        return Err(AppError::material(
            "SRT 文件过大（上限 5 MB），请检查是否选错文件",
        ));
    }
    let raw_srt = fs::read_to_string(srt_path).map_err(|err| {
        AppError::material(format!("SRT 字幕读取失败，请确认文件为 UTF-8 编码：{err}"))
    })?;
    let normalized_srt = normalize_srt_text(&raw_srt);
    let segments = merge_segments_into_sentences(
        parse_srt(&normalized_srt)
            .map_err(|err| AppError::coded("SUBTITLE_ERROR", err.to_string()))?,
    );
    if segments.is_empty() {
        return Err(AppError::material("SRT 中没有有效的字幕句子"));
    }
    Ok(PreparedImport {
        title,
        audio_source: audio_path.to_path_buf(),
        audio_ext,
        normalized_srt,
        segments,
    })
}

/// Shared import/repair core for a concrete material ID.
///
/// - Existing material with a valid local audio file: idempotent, returns the
///   existing ID without touching anything.
/// - Existing material that is hidden / misses its local audio file (WebDAV
///   sync row or lost copy): re-copy the assets and repair the DB row in a
///   transaction, keeping logs, cards, contexts and `created_at`.
/// - New material: copy assets, then insert material + sentences atomically;
///   on failure the app-owned material directory is cleaned up.
fn import_prepared(
    db: &Database,
    materials_root: &Path,
    material_id: &str,
    prepared: &PreparedImport,
    now_ms: i64,
) -> AppResult<String> {
    fs::create_dir_all(materials_root)?;
    let material_dir = materials_root.join(material_id);

    if let Some(existing) = db.with_read(|conn| find_material(conn, material_id))? {
        let local_audio_ok =
            !existing.audio_path.is_empty() && Path::new(&existing.audio_path).is_file();
        if local_audio_ok {
            log::info!("材料已存在，直接复用：{material_id}");
            return Ok(existing.id);
        }
        let stored_audio = write_material_assets(
            &material_dir,
            &prepared.audio_source,
            &prepared.audio_ext,
            &prepared.normalized_srt,
        )?;
        let audio_path_str = stored_audio.to_string_lossy().into_owned();
        db.transaction(|tx| {
            repair_material_media(
                tx,
                material_id,
                &prepared.title,
                &audio_path_str,
                &prepared.segments,
            )
        })?;
        log::info!("已为同步/缺失音频的材料修复本地原声：{material_id}");
        return Ok(material_id.to_string());
    }

    cleanup_dir(&material_dir);

    let result = (|| -> AppResult<String> {
        let stored_audio = write_material_assets(
            &material_dir,
            &prepared.audio_source,
            &prepared.audio_ext,
            &prepared.normalized_srt,
        )?;

        let record = MaterialRecord {
            id: material_id.to_string(),
            title: prepared.title.clone(),
            module_type: "listening".to_string(),
            audio_path: stored_audio.to_string_lossy().into_owned(),
            total_sentences: prepared.segments.len() as i64,
            created_at: now_ms,
        };
        db.transaction(|tx| insert_material(tx, &record, &prepared.segments))?;
        Ok(material_id.to_string())
    })();

    if let Err(err) = result {
        cleanup_dir(&material_dir);
        return Err(err);
    }
    log::info!(
        "已导入材料：{}（{material_id}，{} 句）",
        prepared.title,
        prepared.segments.len()
    );
    Ok(material_id.to_string())
}

/// Import a listening material by copying its audio and SRT into app-owned
/// storage and inserting the material + parsed sentences atomically.
///
/// Identical content returns the existing material ID (idempotent import).
pub fn import_material(
    db: &Database,
    materials_root: &Path,
    title: &str,
    audio_path: &Path,
    srt_path: &Path,
    now_ms: i64,
) -> AppResult<String> {
    let prepared = prepare_import(title, audio_path, srt_path)?;
    let audio_hash = hash_file_hex(audio_path)?;
    let material_id =
        material_id_from_parts(&prepared.title, &prepared.normalized_srt, &audio_hash);
    import_prepared(db, materials_root, &material_id, &prepared, now_ms)
}

/// Import a material under a caller-supplied stable ID.
///
/// Used by bundled demo seeding (v1.1 manifest `id` fields) so the same
/// material/sentence IDs survive an audio/timeline refresh and continue to
/// match existing user history and WebDAV snapshots. All validation, copying,
/// idempotency and hidden-material repair behaviour is identical to
/// [`import_material`]; only the ID source differs.
///
/// `material_id` must be `mat_` + 24 lowercase hex characters, otherwise a
/// `VALIDATION_ERROR` is returned before any filesystem/database work.
pub fn import_material_with_id(
    db: &Database,
    materials_root: &Path,
    material_id: &str,
    title: &str,
    audio_path: &Path,
    srt_path: &Path,
    now_ms: i64,
) -> AppResult<String> {
    if !is_valid_material_id(material_id) {
        return Err(AppError::validation(format!(
            "材料 ID `{material_id}` 不合法（需为 mat_ 加 24 位小写十六进制字符）"
        )));
    }
    let prepared = prepare_import(title, audio_path, srt_path)?;
    import_prepared(db, materials_root, material_id, &prepared, now_ms)
}

/// Replace a material's local audio/SRT files via temp-file + rename so a
/// failed copy/write never leaves a half-written final asset. Returns the
/// final audio path (`materials_root/<id>/audio.<ext>`).
fn replace_material_assets_atomic(
    material_dir: &Path,
    audio_source: &Path,
    audio_ext: &str,
    normalized_srt: &str,
) -> AppResult<PathBuf> {
    fs::create_dir_all(material_dir)?;
    let stored_audio = material_dir.join(format!("audio.{audio_ext}"));
    let stored_srt = material_dir.join("subtitle.srt");
    let token = Uuid::new_v4().simple().to_string();
    let tmp_audio = material_dir.join(format!("audio.{audio_ext}.tmp-{token}"));
    let tmp_srt = material_dir.join(format!("subtitle.srt.tmp-{token}"));

    let staged = (|| -> AppResult<()> {
        let _ = stream_copy_and_hash(audio_source, &tmp_audio)?;
        {
            let mut srt_file = File::create(&tmp_srt)?;
            srt_file.write_all(normalized_srt.as_bytes())?;
            srt_file.write_all(b"\n")?;
        }
        Ok(())
    })();
    if let Err(err) = staged {
        let _ = fs::remove_file(&tmp_audio);
        let _ = fs::remove_file(&tmp_srt);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_audio, &stored_audio) {
        let _ = fs::remove_file(&tmp_audio);
        let _ = fs::remove_file(&tmp_srt);
        return Err(err.into());
    }
    if let Err(err) = fs::rename(&tmp_srt, &stored_srt) {
        let _ = fs::remove_file(&tmp_srt);
        return Err(err.into());
    }
    Ok(stored_audio)
}

/// Refresh a bundled demo material's local audio, SRT and sentence timeline
/// **in place** from the given bundled files (v1.1 natural-speed migration).
///
/// - Material ID, sentence IDs, `created_at`, dictation logs, FSRS cards and
///   their sentence contexts are all preserved: the material row is updated
///   with `repair_material_media` (never deleted/re-inserted) and sentences are
///   upserted by deterministic `sent_<materialId>_<seq>` IDs.
/// - Returns `Ok(false)` without side effects for:
///   * a material that does not exist (user deleted the demo; never resurrect),
///   * a material whose current title differs from `title` (not demo data;
///     never overwrite user data).
/// - The audio + SRT files are written via temp files and renamed into place,
///   then the DB is updated in one transaction. Returns `Ok(true)` on success.
/// - A hidden material (`audio_path = ''`, e.g. one restored from WebDAV) is
///   revived: the audio path is repaired and the files are written.
pub fn refresh_material_media_from_files(
    db: &Database,
    materials_root: &Path,
    material_id: &str,
    title: &str,
    audio_path: &Path,
    srt_path: &Path,
) -> AppResult<bool> {
    if !is_valid_material_id(material_id) {
        return Err(AppError::validation(format!(
            "材料 ID `{material_id}` 不合法（需为 mat_ 加 24 位小写十六进制字符）"
        )));
    }
    let title = validate_title(title)?;
    let Some(existing) = db.with_read(|conn| find_material(conn, material_id))? else {
        log::debug!("跳过刷新：演示材料 `{material_id}` 不存在（可能已被用户删除）");
        return Ok(false);
    };
    if existing.title != title {
        log::warn!(
            "跳过刷新：材料 `{material_id}` 的标题与演示 manifest 不一致（本地 `{}` / manifest `{title}`），不覆盖非演示数据",
            existing.title
        );
        return Ok(false);
    }

    let prepared = prepare_import(&title, audio_path, srt_path)?;
    let material_dir = materials_root.join(material_id);
    let stored_audio = replace_material_assets_atomic(
        &material_dir,
        &prepared.audio_source,
        &prepared.audio_ext,
        &prepared.normalized_srt,
    )?;
    let audio_path_str = stored_audio.to_string_lossy().into_owned();
    db.transaction(|tx| {
        repair_material_media(tx, material_id, &title, &audio_path_str, &prepared.segments)
    })?;

    // Best-effort cleanup when the refreshed audio uses a different extension
    // (e.g. old audio.wav, new audio.mp3). Only touch files inside this
    // material's app-owned directory that look like our own audio copies.
    let previous_audio = Path::new(&existing.audio_path);
    let previous_name = previous_audio.file_name().and_then(|name| name.to_str());
    if previous_audio != stored_audio.as_path()
        && previous_audio.parent() == Some(material_dir.as_path())
        && previous_name.is_some_and(|name| name.starts_with("audio."))
        && previous_audio.is_file()
    {
        if let Err(err) = fs::remove_file(previous_audio) {
            log::warn!(
                "已刷新演示材料，但清理旧音频副本失败（{}）：{err}",
                previous_audio.display()
            );
        }
    }

    log::info!("已刷新演示材料：{title}（{material_id}）");
    Ok(true)
}

pub fn list_materials(db: &Database) -> AppResult<Vec<MaterialSummary>> {
    db.with_read(repo_list_materials)
}

pub fn get_sentences(db: &Database, material_id: &str) -> AppResult<Vec<SentenceSegment>> {
    db.with_read(|conn| {
        if find_material(conn, material_id)?.is_none() {
            return Err(AppError::not_found(format!("材料 `{material_id}` 不存在")));
        }
        repo_get_sentences(conn, material_id)
    })
}

pub fn get_progress(db: &Database, material_id: &str) -> AppResult<Vec<SentenceProgress>> {
    db.with_read(|conn| {
        if find_material(conn, material_id)?.is_none() {
            return Err(AppError::not_found(format!("材料 `{material_id}` 不存在")));
        }
        get_material_progress(conn, material_id)
    })
}

pub fn delete_material(db: &Database, materials_root: &Path, material_id: &str) -> AppResult<()> {
    let existing = db.with_read(|conn| find_material(conn, material_id))?;
    let Some(existing) = existing else {
        return Err(AppError::not_found(format!("材料 `{material_id}` 不存在")));
    };
    let removed = db.with_conn(|conn| repo_delete_material(conn, material_id))?;
    if !removed {
        return Err(AppError::not_found(format!("材料 `{material_id}` 不存在")));
    }
    // Only remove the app-owned directory for this ID; never touch an
    // arbitrary path that an imported or synced DB row might point at.
    let owned_dir = materials_root.join(material_id);
    if owned_dir.is_dir() {
        if let Err(err) = fs::remove_dir_all(&owned_dir) {
            log::warn!(
                "材料记录已删除，但清理副本目录失败（{}）：{err}",
                owned_dir.display()
            );
        }
    }
    log::info!("已删除材料：{}（{material_id}）", existing.title);
    Ok(())
}

/// List all files in a demo manifest directory (used by setup tests).
pub fn material_dir(materials_root: &Path, material_id: &str) -> PathBuf {
    materials_root.join(material_id)
}
