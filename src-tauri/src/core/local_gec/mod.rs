//! Pluggable local grammar/spelling correction (GEC) for the writing module
//! (v1.3, docs/06_ai.md §1 & §2.2).
//!
//! The writing UI calls [`check_local_gec_text`] before/without invoking a remote LLM.
//! The default backend is [`HarperGecProvider`] (pure-Rust `harper-core` 3.2, fully
//! offline, no model download). A future ONNX model can be plugged in behind the same
//! [`LocalGecProvider`] trait via [`OnnxGecProvider`] (currently a clearly-reporting
//! placeholder, not a fake implementation).
//!
//! ## Index contract (critical)
//! [`GecIssue::start_char`] / [`GecIssue::end_char`] are **UTF-16 code-unit offsets**
//! into the original text — exactly what JavaScript's `String.prototype.slice` uses.
//! The frontend can therefore do `text.slice(issue.startChar, issue.endChar)` and get
//! `issue.originalText`. Harper reports spans as Unicode scalar-value (`char`) indices,
//! so [`provider_harper`] converts them with [`char_span_to_utf16`]; CJK characters and
//! emoji (surrogate pairs) before an issue shift the UTF-16 offsets accordingly.
//!
//! ## Guarantees
//! - `issues` are sorted by `(start_char, end_char)`, de-duplicated by
//!   `(start_char, end_char, message)` and capped at 100 entries.
//! - `issue_type` is one of `spelling`, `grammar`, `punctuation`, `style`.
//! - `engine_name` is `"harper-core"` for the default backend; `word_count` matches
//!   [`crate::core::file_parser::count_words`].
//! - Empty / whitespace-only / non-Latin text (e.g. pure Chinese) returns `Ok` with an
//!   empty `issues` list instead of panicking or spraying bogus English spellings.
//! - `check_with` / `check_local_gec_text` never panic on any `&str`; provider errors
//!   are surfaced as `Err(String)` with a stable `CODE: message` prefix.

pub mod provider_harper;
pub mod provider_onnx;

pub use crate::models::{GecIssue, LocalGecResult};
pub use provider_harper::{
    is_worker_loaded, unload_worker, HarperGecProvider, GEC_IDLE_TTL, GEC_REQUEST_TIMEOUT,
};
pub use provider_onnx::OnnxGecProvider;

/// Strategy interface for a local GEC backend. Implementations must be stateless or
/// internally synchronized so a single shared instance can serve concurrent calls.
pub trait LocalGecProvider: Send + Sync {
    /// Check `text` and return sorted, UTF-16-indexed issues.
    fn check(&self, text: &str) -> Result<LocalGecResult, String>;
}

/// Run any [`LocalGecProvider`] implementation (trait-object friendly).
pub fn check_with(provider: &dyn LocalGecProvider, text: &str) -> Result<LocalGecResult, String> {
    provider.check(text)
}

/// Default local GEC entry point: run the bundled Harper backend (`harper-core`).
/// Equivalent to `HarperGecProvider.check(text)`.
pub fn check_local_gec_text(text: &str) -> Result<LocalGecResult, String> {
    HarperGecProvider.check(text)
}

/// Kick off the Harper worker thread and its one-time ~4–5 s rule-set / dictionary
/// build in the background, so the first interactive `check_local_gec_text` call is
/// fast (~4 ms instead of waiting for engine construction). Non-blocking: returns as
/// soon as the worker thread has been spawned. Safe to call multiple times and from
/// bootstrap / a background task; never panics.
pub fn warm_up_local_gec() -> Result<(), String> {
    provider_harper::warm_up()
}

/// Convert a `char`-index span `(start_char, end_char)` into UTF-16 code-unit offsets
/// (JavaScript `String.prototype.slice` indices).
///
/// - `start_char` / `end_char` are clamped to `0..=text.chars().count()`.
/// - If `end_char < start_char`, the end is clamped to `start_char` (empty span).
/// - Out-of-range spans collapse to the end of the text.
/// - ASCII and BMP characters count 1 each; emoji / supplementary-plane characters
///   (e.g. `😀`, U+1F600) count 2; CJK characters count 1 each (BMP).
///
/// The returned pair always satisfies `0 <= start <= end <= text.encode_utf16().count()`.
pub fn char_span_to_utf16(text: &str, start_char: usize, end_char: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    char_span_to_utf16_chars(&chars, start_char, end_char)
}

/// Same as [`char_span_to_utf16`] but reuses an already-collected `chars` buffer.
pub(crate) fn char_span_to_utf16_chars(
    chars: &[char],
    start_char: usize,
    end_char: usize,
) -> (usize, usize) {
    let len = chars.len();
    let start = start_char.min(len);
    let end = end_char.max(start).min(len);
    if end == 0 {
        return (0, 0);
    }
    let mut start_utf16 = 0usize;
    let mut end_utf16 = 0usize;
    for (index, ch) in chars.iter().enumerate() {
        if index >= end {
            break;
        }
        let units = ch.len_utf16();
        if index < start {
            start_utf16 = start_utf16.saturating_add(units);
        }
        end_utf16 = end_utf16.saturating_add(units);
    }
    (start_utf16, end_utf16)
}
