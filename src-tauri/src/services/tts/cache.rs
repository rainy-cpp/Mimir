//! 内容哈希音频缓存：`{tts_cache_dir}/{sha256}.mp3`（WAV 兜底为 `.wav`），
//! 带容量上限（默认 180 MB）与基于访问时间的自动 LRU 淘汰（Phase 0.4 Y4）。

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// 默认 TTS 缓存上限：180 MB（符合 150–200 MB 配额要求）。
pub const DEFAULT_MAX_TTS_CACHE_BYTES: u64 = 180 * 1024 * 1024;

/// 计算小写十六进制 SHA-256。
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// 文档约定的缓存键：文本先 trim，语速固定两位小数。
pub fn cache_key(text: &str, profile_id: &str, speed: f32) -> String {
    sha256_hex(&format!("{}:{}:{:.2}", text.trim(), profile_id, speed))
}

/// 根据音频字节魔数决定缓存扩展名：`RIFF....WAVE` → `wav`，其余按 `mp3`。
pub fn audio_extension(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 12
        && bytes.get(0..4) == Some(b"RIFF".as_slice())
        && bytes.get(8..12) == Some(b"WAVE".as_slice())
    {
        "wav"
    } else {
        "mp3"
    }
}

/// 查找已落盘且非空的缓存文件（优先 `.mp3`，再兜底 `.wav`）。
///
/// 命中时尝试刷新修改时间以维护 LRU 顺序；刷新失败不影响命中返回。
pub fn find_cached(cache_dir: &Path, key: &str) -> Option<PathBuf> {
    for ext in ["mp3", "wav"] {
        let path = cache_dir.join(format!("{key}.{ext}"));
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.is_file() && meta.len() > 0 {
                touch_mtime(&path);
                return Some(path);
            }
        }
    }
    None
}

fn touch_mtime(path: &Path) {
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// 统计缓存目录内 `.mp3` / `.wav` 文件的总字节数。
pub fn cache_size_bytes(cache_dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !is_cache_audio_file(&path) {
                return None;
            }
            entry
                .metadata()
                .ok()
                .filter(|m| m.is_file())
                .map(|m| m.len())
        })
        .sum()
}

fn is_cache_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3") || ext.eq_ignore_ascii_case("wav"))
}

/// 按最久未使用（mtime 升序）淘汰 `cache_dir` 中的 `.mp3`/`.wav` 文件，直到总容量
/// 不超过 `max_bytes`。`keep_path`（刚写入的新文件）不会被淘汰。
/// 返回本次删除的文件数量。
pub fn enforce_lru_quota(cache_dir: &Path, max_bytes: u64, keep_path: Option<&Path>) -> usize {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };

    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total_bytes = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_cache_audio_file(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        total_bytes = total_bytes.saturating_add(len);
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((path, len, mtime));
    }

    if total_bytes <= max_bytes {
        return 0;
    }

    // Oldest mtime first (LRU). Tie-break deterministically by path.
    files.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));

    let mut removed = 0usize;
    for (path, len, _) in files {
        if total_bytes <= max_bytes {
            break;
        }
        if keep_path.is_some_and(|keep| keep == path.as_path()) {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(len);
            removed += 1;
        }
    }
    if removed > 0 {
        log::info!(
            "TTS 缓存 LRU 清理：删除 {removed} 个旧音频文件，当前剩余约 {} KB",
            total_bytes / 1024
        );
    }
    removed
}

/// 将合成结果原子写入缓存：`{key}.tmp-{uuid}` → `rename` → `{key}.{ext}`，
/// 并在写入后按默认 180 MB 上限执行 LRU 淘汰。
pub async fn store_audio(cache_dir: &Path, key: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    store_audio_with_quota(cache_dir, key, bytes, DEFAULT_MAX_TTS_CACHE_BYTES).await
}

/// 指定容量配额的原子写入（便于单测以小配额验证 LRU 行为）。
pub async fn store_audio_with_quota(
    cache_dir: &Path,
    key: &str,
    bytes: &[u8],
    max_cache_bytes: u64,
) -> Result<PathBuf, String> {
    if bytes.is_empty() {
        return Err("TTS_SYNTHESIS_FAILED: 语音引擎返回了空音频，未写入缓存".to_string());
    }

    tokio::fs::create_dir_all(cache_dir).await.map_err(|err| {
        format!(
            "TTS_CACHE_WRITE_FAILED: 无法创建 TTS 缓存目录 `{}`：{err}",
            cache_dir.display()
        )
    })?;

    let ext = audio_extension(bytes);
    let final_path = cache_dir.join(format!("{key}.{ext}"));
    let tmp_path = cache_dir.join(format!("{key}.tmp-{}", Uuid::new_v4().simple()));

    let write_result = async {
        tokio::fs::write(&tmp_path, bytes)
            .await
            .map_err(|err| format!("写入临时文件 `{}` 失败：{err}", tmp_path.display()))?;
        tokio::fs::rename(&tmp_path, &final_path)
            .await
            .map_err(|err| {
                format!(
                    "原子重命名 `{}` → `{}` 失败：{err}",
                    tmp_path.display(),
                    final_path.display()
                )
            })?;
        Ok::<(), String>(())
    }
    .await;

    if let Err(err) = write_result {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        if let Ok(meta) = tokio::fs::metadata(&final_path).await {
            if meta.is_file() && meta.len() > 0 {
                log::warn!(
                    "TTS 缓存并发写入：目标 `{}` 已完整落盘，忽略本次 rename 失败（{err}）",
                    final_path.display()
                );
                return Ok(final_path);
            }
        }
        return Err(format!(
            "TTS_CACHE_WRITE_FAILED: 无法写入 TTS 缓存 `{}`：{err}",
            final_path.display()
        ));
    }

    // Best-effort LRU eviction in blocking thread so disk scan never stalls async workers.
    let dir_for_evict = cache_dir.to_path_buf();
    let keep = final_path.clone();
    let _ = tokio::task::spawn_blocking(move || {
        enforce_lru_quota(&dir_for_evict, max_cache_bytes, Some(&keep))
    })
    .await;

    Ok(final_path)
}
