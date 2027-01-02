//! Pure essay text extraction from in-memory bytes (`.txt`, `.md`, `.docx`).
//!
//! Zero filesystem I/O, zero clocks, zero panics. The outer application reads
//! files in a blocking worker and delegates byte decoding and normalization
//! here.

use std::io::{Cursor, Read};

use quick_xml::events::{BytesRef, Event};
use quick_xml::Reader;
use thiserror::Error;

/// Maximum accepted essay file size: 5 MB.
pub const MAX_ESSAY_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Maximum decompressed size of `word/document.xml` (zip-bomb guard): 20 MB.
pub const MAX_DOCUMENT_XML_BYTES: u64 = 20 * 1024 * 1024;

const DOCX_DOCUMENT_PATH: &str = "word/document.xml";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FileParseError {
    #[error("{0}")]
    Validation(String),
}

/// Count English words in `text`: whitespace-separated tokens that contain at
/// least one alphanumeric character.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|token| token.chars().any(|ch| ch.is_alphanumeric()))
        .count()
}

/// Extract normalized plain text from raw `.txt` / `.md` bytes (UTF-8 only).
pub fn parse_plain_text_bytes(bytes: &[u8]) -> Result<String, FileParseError> {
    if bytes.len() as u64 > MAX_ESSAY_FILE_BYTES {
        return Err(FileParseError::Validation(
            "文件过大（上限 5 MB），请压缩到 5 MB 以内后重试".to_string(),
        ));
    }
    let raw = std::str::from_utf8(bytes).map_err(|_| {
        FileParseError::Validation(
            "文件不是有效的 UTF-8 文本，请另存为 UTF-8 编码的 .txt / .md 后重试".to_string(),
        )
    })?;
    let without_bom = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = normalize_newlines(without_bom);
    Ok(normalize_outer_whitespace(&normalized))
}

/// Extract normalized plain text from raw `.docx` ZIP bytes.
pub fn parse_docx_bytes(bytes: &[u8]) -> Result<String, FileParseError> {
    if bytes.len() as u64 > MAX_ESSAY_FILE_BYTES {
        return Err(FileParseError::Validation(
            "文件过大（上限 5 MB），请压缩到 5 MB 以内后重试".to_string(),
        ));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|err| docx_error(format!("不是有效的 Word 文档（ZIP 打开失败：{err}）")))?;

    let mut document = match archive.by_name(DOCX_DOCUMENT_PATH) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(docx_error(format!(
                "缺少 {DOCX_DOCUMENT_PATH}（请确认上传的是 .docx 而非改了扩展名的其他文件）"
            )));
        }
        Err(err) => {
            return Err(docx_error(format!(
                "无法读取 {DOCX_DOCUMENT_PATH}（{err}）"
            )));
        }
    };

    let mut xml_bytes: Vec<u8> = Vec::new();
    {
        let mut limited = (&mut document).take(MAX_DOCUMENT_XML_BYTES.saturating_add(1));
        limited
            .read_to_end(&mut xml_bytes)
            .map_err(|err| docx_error(format!("读取 {DOCX_DOCUMENT_PATH} 失败（{err}）")))?;
    }
    drop(document);
    if xml_bytes.len() as u64 > MAX_DOCUMENT_XML_BYTES {
        return Err(docx_error(format!(
            "{DOCX_DOCUMENT_PATH} 解压后超过 20 MB，文档过大"
        )));
    }
    let xml = String::from_utf8(xml_bytes)
        .map_err(|_| docx_error(format!("{DOCX_DOCUMENT_PATH} 不是有效的 UTF-8 XML")))?;

    let extracted = extract_wordprocessing_text(&xml)?;
    Ok(normalize_outer_whitespace(&normalize_newlines(&extracted)))
}

/// Dispatch byte parsing by lower-cased file extension (`txt` | `md` | `docx`).
pub fn parse_essay_bytes(extension: &str, bytes: &[u8]) -> Result<String, FileParseError> {
    let ext = extension.trim().to_ascii_lowercase();
    match ext.as_str() {
        "txt" | "md" => parse_plain_text_bytes(bytes),
        "docx" => parse_docx_bytes(bytes),
        other => {
            let shown = if other.is_empty() {
                "无扩展名".to_string()
            } else {
                format!(".{other}")
            };
            Err(FileParseError::Validation(format!(
                "仅支持 .txt / .md / .docx 文件（当前文件类型：{shown}）"
            )))
        }
    }
}

fn docx_error(message: impl Into<String>) -> FileParseError {
    FileParseError::Validation(format!("无法解析 .docx 文件：{}", message.into()))
}

fn normalize_newlines(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

fn normalize_outer_whitespace(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .split('\n')
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect();
    lines.join("\n").trim().to_string()
}

/// Extract plain text from `word/document.xml`.
pub fn extract_wordprocessing_text(xml: &str) -> Result<String, FileParseError> {
    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    let mut in_text = false;
    let mut open_depth: usize = 0;

    loop {
        match reader.read_event() {
            Ok(Event::Start(start)) => {
                open_depth = open_depth.saturating_add(1);
                match start.local_name().as_ref() {
                    "t" => in_text = true,
                    "tab" => out.push('\t'),
                    "br" | "cr" => out.push('\n'),
                    _ => {}
                }
            }
            Ok(Event::Empty(empty)) => match empty.local_name().as_ref() {
                "tab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                _ => {}
            },
            Ok(Event::End(end)) => {
                open_depth = open_depth.saturating_sub(1);
                match end.local_name().as_ref() {
                    "t" => in_text = false,
                    "p" => out.push('\n'),
                    _ => {}
                }
            }
            Ok(Event::Text(text)) => {
                if in_text {
                    let content = text.into_inner();
                    out.push_str(content.as_ref());
                }
            }
            Ok(Event::CData(data)) => {
                if in_text {
                    let content = data.xml10_content();
                    out.push_str(content.as_ref());
                }
            }
            Ok(Event::GeneralRef(reference)) => {
                if in_text {
                    push_reference(&reference, &mut out);
                }
            }
            Ok(Event::Eof) => {
                if open_depth != 0 {
                    return Err(docx_error(format!(
                        "{DOCX_DOCUMENT_PATH} 的 XML 结构不完整（存在未闭合的标签），文件可能已损坏"
                    )));
                }
                break;
            }
            Ok(_) => {}
            Err(err) => {
                return Err(docx_error(format!(
                    "{DOCX_DOCUMENT_PATH} 的 XML 内容损坏（{err}）"
                )));
            }
        }
    }
    Ok(out)
}

fn push_reference(reference: &BytesRef<'_>, out: &mut String) {
    match reference.resolve_char_ref() {
        Ok(Some(ch)) => out.push(ch),
        Ok(None) | Err(_) => {
            let name: &str = reference.as_ref();
            match name {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                "nbsp" => out.push('\u{00A0}'),
                other => {
                    out.push('&');
                    out.push_str(other);
                    out.push(';');
                }
            }
        }
    }
}
