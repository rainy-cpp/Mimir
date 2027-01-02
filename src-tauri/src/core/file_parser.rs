//! Thin filesystem I/O wrapper around `mimir_core::file_parser`.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

pub use mimir_core::file_parser::{
    count_words, parse_docx_bytes, parse_essay_bytes, parse_plain_text_bytes,
    MAX_DOCUMENT_XML_BYTES, MAX_ESSAY_FILE_BYTES,
};

use crate::error::{AppError, AppResult};

/// Extract essay text from a `.txt`, `.md` or `.docx` file on disk.
pub fn parse_essay_file(path: &Path) -> AppResult<String> {
    let metadata = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::not_found(format!(
                "找不到要解析的文件：{}",
                path.display()
            )));
        }
        Err(err) => {
            return Err(AppError::Io(err));
        }
    };
    if metadata.is_dir() {
        return Err(AppError::validation(format!(
            "请选择文件而不是文件夹：{}",
            path.display()
        )));
    }

    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_default();

    if !matches!(extension.as_str(), "txt" | "md" | "docx") {
        let shown = if extension.is_empty() {
            "无扩展名".to_string()
        } else {
            format!(".{extension}")
        };
        return Err(AppError::validation(format!(
            "仅支持 .txt / .md / .docx 文件（当前文件类型：{shown}）"
        )));
    }

    if metadata.len() > MAX_ESSAY_FILE_BYTES {
        return Err(AppError::validation(format!(
            "文件过大（当前 {} 字节，上限 5 MB），请压缩到 5 MB 以内后重试",
            metadata.len()
        )));
    }

    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_ESSAY_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)?;

    let text = parse_essay_bytes(&extension, &bytes)
        .map_err(|err| AppError::validation(err.to_string()))?;

    if text.trim().is_empty() {
        return Err(AppError::validation(format!(
            "文件内容为空，未能提取到英文正文：{}",
            path.display()
        )));
    }
    Ok(text)
}
