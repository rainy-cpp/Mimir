//! Shared lightweight infrastructure layer for Mimir 2.0.
//!
//! Cross-cutting primitives shared by all vertical feature slices:
//! - [`db`]: WAL read/write split SQLite pool, `PRAGMA user_version` migrator,
//!   `FromRow` + `prepare_cached` helpers.
//! - [`combinators`]: `run_blocking_timeout`, `atomic_write`, 64 KB streaming
//!   copy/hash, sanitized HTTP wrapper.
//! - [`tasks`]: `TaskRegistry` + `CancellationToken` + RAII `TaskGuard`.
//! - [`error`]: four-tier semantic error codes (`CFG_*` / `ASSET_*` / `EXT_*` /
//!   `BUG_*`) with `#[track_caller]`.
//! - [`dev_trace`]: 100-entry IPC ring buffer + secret-sanitization firewall.
//! - [`asr`], [`gec`], [`llm`], [`tts`]: unified infrastructure facades over
//!   speech decoding/VAD/ASR, lazy Harper GEC, LLM HTTP/SSE, and LRU-bounded TTS.

pub mod combinators;
pub mod db;
pub mod dev_trace;
pub mod error;
pub mod http;
pub mod tasks;

pub mod gec {
    pub use crate::core::local_gec::*;
}

pub mod llm {
    pub use crate::services::llm::*;
}

pub mod tts {
    pub use crate::services::tts::*;
}

pub mod asr {
    pub use crate::services::asr::*;
}
