//! High-order infrastructure combinators: bounded blocking execution, atomic
//! file writes, streaming 64 KB copy+hash, and sanitized HTTP error wrapping.

use std::fs::{self, File};
use std::future::Future;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::infra::dev_trace::mask_secret;
use crate::infra::error::{AppError, AppResult};

/// Fixed 64 KB streaming buffer size for disk I/O and hashing.
pub const STREAM_BUF_BYTES: usize = 64 * 1024;

/// Run a blocking closure on Tokio's blocking pool with a hard upper timeout.
///
/// Prevents heavy file I/O, archive extraction or native inference from
/// stalling either the UI thread or Tokio's async worker threads.
pub async fn run_blocking_timeout<F, T>(
    timeout: Duration,
    op_name: &'static str,
    f: F,
) -> AppResult<T>
where
    F: FnOnce() -> AppResult<T> + Send + 'static,
    T: Send + 'static,
{
    let handle = tokio::task::spawn_blocking(f);
    match tokio::time::timeout(timeout, handle).await {
        Ok(Ok(result)) => result,
        Ok(Err(join_err)) => Err(AppError::bug(
            "BUG_BLOCKING_JOIN",
            format!("后台任务 `{op_name}` 异常中断：{join_err}"),
            "请重试当前操作；若频繁出现请导出开发者诊断包",
        )),
        Err(_) => Err(AppError::ext(
            "EXT_OPERATION_TIMEOUT",
            format!(
                "操作 `{op_name}` 超时（{} 秒），已中止等待",
                timeout.as_secs()
            ),
            "请检查文件体积或磁盘负载后重试",
        )),
    }
}

/// Atomically write `bytes` to `path` via `<filename>.tmp-<uuid>` + rename.
/// Creates parent directories automatically and cleans up temp files on error.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp-{}", Uuid::new_v4().simple()));

    let write_res = (|| -> std::io::Result<()> {
        let file = File::create(&tmp_path)?;
        let mut writer = BufWriter::with_capacity(STREAM_BUF_BYTES, file);
        writer.write_all(bytes)?;
        writer.flush()?;
        writer
            .into_inner()
            .map_err(|err| err.into_error())?
            .sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(err));
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        // Windows rename fails if destination already exists; fall back to
        // replace-after-remove while keeping the temp file intact until copied.
        if path.exists() {
            let _ = fs::remove_file(path);
            if fs::rename(&tmp_path, path).is_ok() {
                return Ok(());
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(err));
    }
    Ok(())
}

/// Stream-copy `src` to `dst` using a 64 KB buffer while computing its
/// lowercase SHA-256 hex digest in a single pass. Uses a temp file + rename
/// so partial files never appear at `dst`.
pub fn stream_copy_and_hash(src: &Path, dst: &Path) -> AppResult<(u64, String)> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = dst
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("asset");
    let tmp_path = dst.with_file_name(format!(".{file_name}.tmp-{}", Uuid::new_v4().simple()));

    let copy_res = (|| -> std::io::Result<(u64, String)> {
        let mut reader = BufReader::with_capacity(STREAM_BUF_BYTES, File::open(src)?);
        let mut writer = BufWriter::with_capacity(STREAM_BUF_BYTES, File::create(&tmp_path)?);
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; STREAM_BUF_BYTES];
        let mut total_bytes = 0u64;

        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let chunk = buf.get(..n).unwrap_or(&[]);
            writer.write_all(chunk)?;
            hasher.update(chunk);
            total_bytes = total_bytes.saturating_add(n as u64);
        }
        writer.flush()?;
        Ok((total_bytes, hex::encode(hasher.finalize())))
    })();

    let outcome = match copy_res {
        Ok(outcome) => outcome,
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(AppError::Io(err));
        }
    };

    if let Err(err) = fs::rename(&tmp_path, dst) {
        if dst.exists() {
            let _ = fs::remove_file(dst);
            if fs::rename(&tmp_path, dst).is_ok() {
                return Ok(outcome);
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(err));
    }

    Ok(outcome)
}

/// Compute lowercase SHA-256 hex digest of a file using a 64 KB streaming buffer.
pub fn stream_hash_file(path: &Path) -> AppResult<String> {
    let mut reader = BufReader::with_capacity(STREAM_BUF_BYTES, File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_BUF_BYTES];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
        }
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Execute an async HTTP operation and scrub `secret` (plus generic credentials)
/// from any returned error message.
pub async fn with_sanitized_http<F, Fut, T>(
    secret: &str,
    operation: &'static str,
    f: F,
) -> AppResult<T>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    match f().await {
        Ok(value) => Ok(value),
        Err(err) => {
            let code = err.code();
            let cleaned = mask_secret(&err.to_string(), secret);
            // Avoid double-prefixing if the message already starts with `CODE: `.
            if cleaned.starts_with(&format!("{code}:")) {
                Err(AppError::Message(cleaned))
            } else {
                Err(AppError::ext(
                    "EXT_HTTP_ERROR",
                    format!("{operation} 失败：{cleaned}"),
                    "请检查网络连接、代理或 API 密钥配置",
                ))
            }
        }
    }
}
