//! Four-tier semantic backend error type (`CFG_*` / `ASSET_*` / `EXT_*` / `BUG_*`)
//! with `#[track_caller]` source locations and full backward compatibility with
//! the existing `CODE: message` IPC wire format.

use std::panic::Location;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::infra::dev_trace::{sanitize_secret, ErrorDiagnostic};

/// High-level diagnostic attribution bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    /// User configuration error (`CFG_*`).
    Config,
    /// Local material / model missing or malformed (`ASSET_*`).
    Asset,
    /// External network / upstream API failure (`EXT_*`).
    External,
    /// Internal software defect (`BUG_*`).
    Bug,
}

impl ErrorCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Asset => "asset",
            Self::External => "external",
            Self::Bug => "bug",
        }
    }

    pub fn infer_from_code(code: &str) -> Self {
        if code.starts_with("CFG_")
            || matches!(
                code,
                "AI_NOT_CONFIGURED"
                    | "LLM_CONFIG_INVALID"
                    | "SYNC_CONFIG_INVALID"
                    | "SYNC_NOT_CONFIGURED"
                    | "TTS_NO_PROFILE"
                    | "TTS_NO_VOICE_PROFILE"
                    | "TTS_PROFILE_INVALID"
                    | "TTS_CONFIG_INVALID"
                    | "VALIDATION_ERROR"
            )
        {
            Self::Config
        } else if code.starts_with("ASSET_")
            || matches!(
                code,
                "MATERIAL_ERROR"
                    | "SUBTITLE_ERROR"
                    | "NOT_FOUND"
                    | "MODEL_NOT_INSTALLED"
                    | "MODEL_LOAD_FAILED"
                    | "MODEL_IMPORT_FAILED"
                    | "MODEL_EXTRACT_FAILED"
                    | "WRITING_SEED_INVALID"
                    | "SYNC_LOCAL_INVALID"
                    | "ASR_FAILED"
                    | "PRONUNCIATION_FAILED"
                    | "DICT_DB_OPEN_FAILED"
                    | "DICT_SCHEMA_INVALID"
                    | "DICT_NOT_FOUND"
                    | "ASR_EMPTY"
            )
        {
            Self::Asset
        } else if code.starts_with("EXT_")
            || matches!(
                code,
                "LLM_TIMEOUT"
                    | "LLM_REQUEST_FAILED"
                    | "LLM_HTTP_ERROR"
                    | "LLM_BAD_RESPONSE"
                    | "LLM_BAD_JSON"
                    | "MODEL_DOWNLOAD_FAILED"
                    | "SYNC_AUTH_FAILED"
                    | "SYNC_NETWORK_ERROR"
                    | "SYNC_HTTP_ERROR"
                    | "SYNC_REMOTE_INVALID"
                    | "TTS_SYNTHESIS_FAILED"
            )
        {
            Self::External
        } else {
            Self::Bug
        }
    }
}

#[derive(Debug, Error)]
pub enum AppError {
    #[error("VALIDATION_ERROR: {0}")]
    Validation(String),
    #[error("NOT_FOUND: {0}")]
    NotFound(String),
    #[error("MATERIAL_ERROR: {0}")]
    Material(String),
    #[error("SUBTITLE_ERROR: {0}")]
    Subtitle(String),
    #[error("FSRS_ERROR: {0}")]
    Fsrs(String),
    #[error("DB_ERROR: 数据库操作失败（{0}）")]
    Db(#[from] rusqlite::Error),
    #[error("IO_ERROR: 文件读写失败（{0}）")]
    Io(#[from] std::io::Error),
    #[error("JSON_ERROR: 数据格式错误（{0}）")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Message(String),
    /// Structured Mimir 2.0 four-tier semantic error carrying caller location
    /// and actionable remediation hint while still formatting as `CODE: message`.
    #[error("{code}: {message}")]
    Semantic {
        code: String,
        category: ErrorCategory,
        message: String,
        hint: String,
        source_loc: String,
    },
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation(message.into())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn material(message: impl Into<String>) -> Self {
        Self::Material(message.into())
    }

    /// Backward-compatible constructor used by legacy call sites. It emits a
    /// structured [`AppError::Semantic`] value with automatic four-tier
    /// classification (`CFG_` / `ASSET_` / `EXT_` / `BUG_`), caller source
    /// location and a category-specific hint, while keeping the wire format
    /// `CODE: message`. `TASK_CANCELLED` keeps its exact legacy code unchanged.
    #[track_caller]
    pub fn coded(code: &str, message: impl AsRef<str>) -> Self {
        let loc = Location::caller();
        if code == "TASK_CANCELLED" {
            return Self::Semantic {
                code: code.to_string(),
                category: ErrorCategory::Bug,
                message: message.as_ref().to_string(),
                hint: "操作已取消，可重新发起".to_string(),
                source_loc: format!("{}:{}", loc.file(), loc.line()),
            };
        }
        let category = ErrorCategory::infer_from_code(code);
        let prefixed = if code.starts_with("CFG_")
            || code.starts_with("ASSET_")
            || code.starts_with("EXT_")
            || code.starts_with("BUG_")
        {
            code.to_string()
        } else {
            let prefix = match category {
                ErrorCategory::Config => "CFG_",
                ErrorCategory::Asset => "ASSET_",
                ErrorCategory::External => "EXT_",
                ErrorCategory::Bug => "BUG_",
            };
            format!("{prefix}{code}")
        };
        let hint = match category {
            ErrorCategory::Config => "请检查设置页中的模型、同步、目录或密钥配置后重试",
            ErrorCategory::Asset => "请检查本地素材、书本包、音频或离线模型文件是否完整",
            ErrorCategory::External => "请检查网络连接、代理设置、上游服务状态或稍后重试",
            ErrorCategory::Bug => "请重试当前操作；若持续出现请在开发者模式复制诊断包排查",
        };
        Self::Semantic {
            code: prefixed,
            category,
            message: message.as_ref().to_string(),
            hint: hint.to_string(),
            source_loc: format!("{}:{}", loc.file(), loc.line()),
        }
    }

    /// Construct a `CFG_*` user-configuration error with caller location.
    #[track_caller]
    pub fn cfg(code: &str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        let loc = Location::caller();
        let code = if code.starts_with("CFG_") {
            code.to_string()
        } else {
            format!("CFG_{code}")
        };
        Self::Semantic {
            code,
            category: ErrorCategory::Config,
            message: message.into(),
            hint: hint.into(),
            source_loc: format!("{}:{}", loc.file(), loc.line()),
        }
    }

    /// Construct an `ASSET_*` local-asset/model error with caller location.
    #[track_caller]
    pub fn asset(code: &str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        let loc = Location::caller();
        let code = if code.starts_with("ASSET_") {
            code.to_string()
        } else {
            format!("ASSET_{code}")
        };
        Self::Semantic {
            code,
            category: ErrorCategory::Asset,
            message: message.into(),
            hint: hint.into(),
            source_loc: format!("{}:{}", loc.file(), loc.line()),
        }
    }

    /// Construct an `EXT_*` external network/API error with caller location.
    #[track_caller]
    pub fn ext(code: &str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        let loc = Location::caller();
        let code = if code.starts_with("EXT_") {
            code.to_string()
        } else {
            format!("EXT_{code}")
        };
        Self::Semantic {
            code,
            category: ErrorCategory::External,
            message: message.into(),
            hint: hint.into(),
            source_loc: format!("{}:{}", loc.file(), loc.line()),
        }
    }

    /// Construct a `BUG_*` internal-defect error with caller location.
    #[track_caller]
    pub fn bug(code: &str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        let loc = Location::caller();
        let code = if code.starts_with("BUG_") {
            code.to_string()
        } else {
            format!("BUG_{code}")
        };
        Self::Semantic {
            code,
            category: ErrorCategory::Bug,
            message: message.into(),
            hint: hint.into(),
            source_loc: format!("{}:{}", loc.file(), loc.line()),
        }
    }

    /// Extract the stable leading error code (e.g. `CFG_LLM_NOT_SET`, `VALIDATION_ERROR`).
    pub fn code(&self) -> String {
        match self {
            Self::Validation(_) => "VALIDATION_ERROR".to_string(),
            Self::NotFound(_) => "NOT_FOUND".to_string(),
            Self::Material(_) => "MATERIAL_ERROR".to_string(),
            Self::Subtitle(_) => "SUBTITLE_ERROR".to_string(),
            Self::Fsrs(_) => "FSRS_ERROR".to_string(),
            Self::Db(_) => "BUG_DB_SQL_ERROR".to_string(),
            Self::Io(_) => "ASSET_IO_ERROR".to_string(),
            Self::Json(_) => "BUG_JSON_ERROR".to_string(),
            Self::Semantic { code, .. } => code.clone(),
            Self::Message(msg) => msg
                .split_once(':')
                .map(|(prefix, _)| prefix.trim().to_string())
                .filter(|prefix| !prefix.is_empty())
                .unwrap_or_else(|| "BUG_UNKNOWN".to_string()),
        }
    }

    pub fn category(&self) -> ErrorCategory {
        match self {
            Self::Semantic { category, .. } => *category,
            other => ErrorCategory::infer_from_code(&other.code()),
        }
    }

    /// Build a sanitized structured diagnostic suitable for developer mode and AI reports.
    pub fn diagnostic(&self, command: &str) -> ErrorDiagnostic {
        let code = self.code();
        let category = self.category().as_str().to_string();
        let (source_loc, hint) = match self {
            Self::Semantic {
                source_loc, hint, ..
            } => (source_loc.clone(), hint.clone()),
            Self::Db(_) => (
                "infra/db".to_string(),
                "检查 SQLite 数据库完整性或重启应用重试".to_string(),
            ),
            Self::Io(_) => (
                "infra/io".to_string(),
                "检查本地文件路径、磁盘剩余空间及读写权限".to_string(),
            ),
            _ => (
                "backend".to_string(),
                match self.category() {
                    ErrorCategory::Config => "请检查设置页中的模型、同步或目录配置".to_string(),
                    ErrorCategory::Asset => {
                        "请检查本地书本包、音频或离线模型文件是否完整".to_string()
                    }
                    ErrorCategory::External => "请检查网络连接、代理设置或上游服务状态".to_string(),
                    ErrorCategory::Bug => "请在开发者模式复制诊断包提交排查".to_string(),
                },
            ),
        };

        ErrorDiagnostic {
            code,
            category,
            command: command.to_string(),
            source_loc: sanitize_secret(&source_loc),
            cause: sanitize_secret(&self.to_string()),
            hint: sanitize_secret(&hint),
        }
    }

    pub fn user_message(&self) -> String {
        self.to_string()
    }

    /// Convenience for the Tauri command boundary (`Result<T, String>`).
    pub fn into_user_message(self) -> String {
        self.to_string()
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

/// Convert any `AppError` into the `Result<_, String>` shape required by Tauri IPC.
pub trait IntoCommandResult<T> {
    fn cmd(self) -> Result<T, String>;
}

impl<T> IntoCommandResult<T> for AppResult<T> {
    fn cmd(self) -> Result<T, String> {
        self.map_err(AppError::into_user_message)
    }
}
