//! Default local GEC provider backed by pure-Rust `harper-core` 3.2 (offline, no model
//! download, no network).
//!
//! Mimir 2.0 upgrades (Phase 0.4 + Phase 1.2):
//! - **Lazy spawn**: worker thread is only spawned on the first actual English check
//!   (no startup warm-up in `bootstrap.rs`).
//! - **Bounded wait (`recv_timeout`)**: caller waits at most [`GEC_REQUEST_TIMEOUT`]
//!   (30 s), returning a recoverable `GEC_TIMEOUT` error instead of hanging forever.
//! - **Idle auto-release**: when idle for [`GEC_IDLE_TTL`] (5 min) with no incoming
//!   jobs, the worker drops its `LintGroup` (~50 MB) and exits cleanly; the next
//!   check transparently respawns it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use harper_core::linting::{Lint, LintGroup, LintKind, Linter, Suggestion};
use harper_core::parsers::PlainEnglish;
use harper_core::spell::FstDictionary;
use harper_core::{Dialect, Document};

use super::{char_span_to_utf16_chars, GecIssue, LocalGecProvider, LocalGecResult};
use crate::core::file_parser::count_words;

/// `engineName` reported to the frontend for this provider.
pub const ENGINE_NAME: &str = "harper-core";
/// Maximum number of issues returned for one check.
pub const MAX_ISSUES: usize = 100;
/// Maximum time a caller waits for a single Harper check before returning `GEC_TIMEOUT`.
pub const GEC_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Idle TTL after which the Harper worker automatically drops its rule set and exits.
pub const GEC_IDLE_TTL: Duration = Duration::from_secs(300);

/// Default local GEC provider: Harper (`harper-core` 3.2, curated British English).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HarperGecProvider;

impl LocalGecProvider for HarperGecProvider {
    fn check(&self, text: &str) -> Result<LocalGecResult, String> {
        check_harper(text)
    }
}

fn cached_dictionary() -> Arc<FstDictionary> {
    static DICTIONARY: OnceLock<Arc<FstDictionary>> = OnceLock::new();
    Arc::clone(DICTIONARY.get_or_init(FstDictionary::curated))
}

enum WorkerCommand {
    Check {
        text: String,
        reply: SyncSender<Result<LocalGecResult, String>>,
    },
    Shutdown,
}

static WORKER_SLOT: OnceLock<Mutex<Option<SyncSender<WorkerCommand>>>> = OnceLock::new();
static WORKER_ACTIVE: AtomicBool = AtomicBool::new(false);

fn slot() -> &'static Mutex<Option<SyncSender<WorkerCommand>>> {
    WORKER_SLOT.get_or_init(|| Mutex::new(None))
}

/// Whether the lazy Harper GEC worker is currently resident in memory.
pub fn is_worker_loaded() -> bool {
    WORKER_ACTIVE.load(Ordering::Relaxed)
}

/// Explicitly unload the Harper GEC worker if it is currently running.
pub fn unload_worker() {
    let sender = {
        let mut guard = slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.take()
    };
    if let Some(tx) = sender {
        let _ = tx.try_send(WorkerCommand::Shutdown);
    }
}

const GEC_COMMAND_CAPACITY: usize = 64;

fn spawn_worker(idle_ttl: Duration) -> Result<SyncSender<WorkerCommand>, String> {
    let (sender, receiver) = mpsc::sync_channel::<WorkerCommand>(GEC_COMMAND_CAPACITY);
    let tx_clone = sender.clone();

    thread::Builder::new()
        .name("harper-gec".to_string())
        .spawn(move || {
            WORKER_ACTIVE.store(true, Ordering::Relaxed);
            let mut linter = LintGroup::new_curated(cached_dictionary(), Dialect::British);
            loop {
                match receiver.recv_timeout(idle_ttl) {
                    Ok(WorkerCommand::Check { text, reply }) => {
                        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                            || run_check(&text, &mut linter),
                        ))
                        .unwrap_or_else(|_| {
                            Err("HARPER_INTERNAL_PANIC: 本地纠错引擎内部异常，已安全降级；请重试或改写句子".to_string())
                        });
                        // Reply capacity is 1; use try_send so a timed-out
                        // caller can never block the worker thread.
                        let _ = reply.try_send(outcome);
                    }
                    Ok(WorkerCommand::Shutdown)
                    | Err(RecvTimeoutError::Timeout)
                    | Err(RecvTimeoutError::Disconnected) => {
                        log::info!("Harper GEC 工作线程已空闲超时或收到卸载指令，正在释放内存");
                        break;
                    }
                }
            }
            drop(linter);
            WORKER_ACTIVE.store(false, Ordering::Relaxed);
            // Clear the global sender slot only if it still points to us.
            let mut guard = slot()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ = tx_clone;
            if guard
                .as_ref()
                .is_some_and(|s| s.try_send(WorkerCommand::Shutdown).is_err())
            {
                *guard = None;
            }
        })
        .map_err(|err| format!("GEC_ENGINE_UNAVAILABLE: 无法启动本地纠错工作线程（{err}）"))?;

    Ok(sender)
}

fn get_or_spawn_sender() -> Result<SyncSender<WorkerCommand>, String> {
    let mut guard = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = guard.as_ref() {
        return Ok(existing.clone());
    }
    let tx = spawn_worker(GEC_IDLE_TTL)?;
    *guard = Some(tx.clone());
    drop(guard);
    Ok(tx)
}

/// Optional explicit warm-up (no longer called during `bootstrap.rs`; kept for
/// API compatibility and tests).
pub fn warm_up() -> Result<(), String> {
    get_or_spawn_sender().map(|_| ())
}

fn has_latin_letters(text: &str) -> bool {
    text.chars().any(|ch| ch.is_ascii_alphabetic())
}

fn empty_result(text: &str) -> LocalGecResult {
    LocalGecResult {
        engine_name: ENGINE_NAME.to_string(),
        word_count: count_words(text),
        issues: Vec::new(),
    }
}

/// Run Harper on `text` with bounded `recv_timeout` (never hangs indefinitely).
fn check_harper(text: &str) -> Result<LocalGecResult, String> {
    if !has_latin_letters(text) {
        return Ok(empty_result(text));
    }

    let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<LocalGecResult, String>>(1);
    let mut sender = get_or_spawn_sender()?;
    if let Err(send_err) = sender.try_send(WorkerCommand::Check {
        text: text.to_string(),
        reply: reply_tx.clone(),
    }) {
        if matches!(send_err, mpsc::TrySendError::Full(_)) {
            return Err("GEC_ENGINE_BUSY: 本地纠错队列已满，请稍后重试".to_string());
        }
        // Worker exited due to idle TTL between lookup and send; respawn once.
        {
            let mut guard = slot()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = None;
        }
        sender = get_or_spawn_sender()?;
        sender
            .try_send(WorkerCommand::Check {
                text: text.to_string(),
                reply: reply_tx,
            })
            .map_err(|err| match err {
                mpsc::TrySendError::Full(_) => {
                    "GEC_ENGINE_BUSY: 本地纠错队列已满，请稍后重试".to_string()
                }
                _ => "GEC_ENGINE_UNAVAILABLE: 本地纠错工作线程已退出，请重试或重启应用".to_string(),
            })?;
    }

    match reply_rx.recv_timeout(GEC_REQUEST_TIMEOUT) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            Err("GEC_TIMEOUT: 本地纠错超时，请缩短文本或稍后重试".to_string())
        }
        Err(RecvTimeoutError::Disconnected) => {
            Err("GEC_ENGINE_UNAVAILABLE: 本地纠错工作线程未返回结果，请重试".to_string())
        }
    }
}

fn run_check(text: &str, linter: &mut LintGroup) -> Result<LocalGecResult, String> {
    let chars: Vec<char> = text.chars().collect();
    let char_len = chars.len();

    let document = Document::new_curated(text, &PlainEnglish);
    let lints: Vec<Lint> = linter.lint(&document);

    let mut issues: Vec<GecIssue> = Vec::with_capacity(lints.len().min(MAX_ISSUES));
    for lint in &lints {
        let start_char = lint.span.start.min(char_len);
        let end_char = lint.span.end.max(start_char).min(char_len);
        let original_text: String = match chars.get(start_char..end_char) {
            Some(slice) => slice.iter().collect(),
            None => continue,
        };
        let (start_utf16, end_utf16) = char_span_to_utf16_chars(&chars, start_char, end_char);

        let mut suggestions: Vec<String> = Vec::new();
        for suggestion in &lint.suggestions {
            if let Some(replacement) = suggestion_replacement(suggestion, &original_text) {
                if !suggestions.contains(&replacement) {
                    suggestions.push(replacement);
                }
            }
        }

        issues.push(GecIssue {
            start_char: start_utf16,
            end_char: end_utf16,
            original_text,
            issue_type: map_issue_type(lint).to_string(),
            message: lint.message.clone(),
            suggestions,
        });
    }

    issues.sort_by(|left, right| {
        left.start_char
            .cmp(&right.start_char)
            .then(left.end_char.cmp(&right.end_char))
            .then(left.message.cmp(&right.message))
            .then(left.issue_type.cmp(&right.issue_type))
    });
    let mut seen: std::collections::HashSet<(usize, usize, String)> =
        std::collections::HashSet::new();
    issues.retain(|issue| seen.insert((issue.start_char, issue.end_char, issue.message.clone())));
    issues.truncate(MAX_ISSUES);

    Ok(LocalGecResult {
        engine_name: ENGINE_NAME.to_string(),
        word_count: count_words(text),
        issues,
    })
}

fn map_issue_type(lint: &Lint) -> &'static str {
    match lint.lint_kind {
        LintKind::Spelling | LintKind::Typo => "spelling",
        LintKind::Punctuation | LintKind::Capitalization | LintKind::Formatting => "punctuation",
        LintKind::Grammar
        | LintKind::Agreement
        | LintKind::WordOrder
        | LintKind::Usage
        | LintKind::BoundaryError
        | LintKind::WordChoice => "grammar",
        LintKind::Miscellaneous => {
            let message = lint.message.to_ascii_lowercase();
            let grammar_keywords = [
                "article",
                "verb",
                "plural",
                "grammar",
                "agreement",
                "tense",
                "singular",
                "pronoun",
                "clause",
                "subject",
            ];
            if grammar_keywords
                .iter()
                .any(|keyword| message.contains(keyword))
            {
                "grammar"
            } else {
                "style"
            }
        }
        _ => "style",
    }
}

fn suggestion_replacement(suggestion: &Suggestion, original_text: &str) -> Option<String> {
    match suggestion {
        Suggestion::ReplaceWith(chars) => Some(chars.iter().collect()),
        Suggestion::Remove => Some(String::new()),
        Suggestion::InsertAfter(chars) => {
            let mut replacement = String::with_capacity(original_text.len() + chars.len());
            replacement.push_str(original_text);
            replacement.extend(chars.iter());
            Some(replacement)
        }
    }
}
