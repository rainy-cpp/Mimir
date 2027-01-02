//! Reserved placeholder for a future local ONNX deep-learning GEC model
//! (docs/06_ai.md §1 "provider_onnx.rs (预留)").
//!
//! v1.3 ships only the pure-Rust `harper-core` backend; no ONNX runtime/model is
//! bundled. This provider therefore always returns a clear
//! `GEC_ONNX_NOT_CONFIGURED: ...` error instead of pretending to check text, so a
//! misconfigured caller fails loudly rather than silently showing "no issues".

use super::{LocalGecProvider, LocalGecResult};

/// Stable error prefix for the unconfigured ONNX backend.
pub const ONNX_NOT_CONFIGURED_CODE: &str = "GEC_ONNX_NOT_CONFIGURED";

/// Placeholder provider for a future ONNX GEC model. Not usable in v1.3.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OnnxGecProvider;

impl LocalGecProvider for OnnxGecProvider {
    fn check(&self, _text: &str) -> Result<LocalGecResult, String> {
        Err(format!(
            "{ONNX_NOT_CONFIGURED_CODE}: 本地 ONNX 语法纠错模型尚未配置/打包，请使用默认的 harper-core 本地纠错；如需接入 ONNX 模型请在 provider_onnx.rs 中实现"
        ))
    }
}
