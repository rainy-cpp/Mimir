//! Streaming helpers for the Speaking free-talk LLM response.
//!
//! Pure logic (no network, no I/O, no clock) so it is easy to unit-test:
//!
//! - [`SentenceSplitter`] turns an incremental stream of assistant text chunks
//!   into complete sentences (for per-sentence TTS + `speaking://sentence_ready`).
//! - [`extract_sse_delta`] pulls the incremental text out of one OpenAI-compatible
//!   Server-Sent-Events `data:` payload.
//!
//! # Sentence splitting rules
//!
//! A sentence ends at a run of `.` `!` `?` (or the Chinese `。` `！` `？`). The
//! run is part of the sentence, and so are closing quotes/brackets that follow
//! it (`"`, `'`, `”`, `’`, `)`, `]`, `」`, `』`, `》`, ...). Text is never
//! duplicated or dropped: everything up to and including the boundary is
//! emitted once, trimmed, and removed from the buffer.
//!
//! - **Whitespace / end of chunk / closing quote.** An ASCII terminator run is
//!   a boundary when it is followed by whitespace, by the end of the currently
//!   buffered text, by a CJK character, or when a closing quote directly
//!   follows the run. `Hello.World` (no space after the dot) is therefore not
//!   split. Chinese terminators always end a sentence (Chinese uses no spaces).
//! - **Eager at chunk end.** A chunk ending in `?`/`!`/`.` emits immediately so
//!   the caller can start TTS without waiting for the next chunk. Exceptions
//!   that stay buffered until more text arrives:
//!   - abbreviations: `Mr. Mrs. Ms. Dr. Prof. Sr. Jr. St. vs. etc. e.g. i.e.
//!     U.S. a.m. p.m.` (case-insensitive), plus a small conservative set of
//!     titles, months and `U.S.A. / U.K. / U.N. / Ph.D. / M.D. / Inc. / Ltd. /
//!     Dept. / approx. / Mt. / Ave. / Rd.`-style abbreviations;
//!   - single-letter initials and dotted-abbreviation prefixes (`J. K. Rowling`,
//!     `e.` + `g.`, `a.` + `m.`, `U.` + `S.`) — a single ASCII letter directly
//!     before the dot never triggers a split;
//!   - a trailing decimal split: `"It costs 3."` waits because the next chunk
//!     may start with `"50"`; `"3.5"` is never split (the dot is between
//!     digits). A dot after a number that already contains a dot (`"2.0."`)
//!     does emit, so `"Version 2.0. It works."` splits correctly.
//! - **Chunk boundaries anywhere.** Chunks may split mid-word, mid-abbreviation
//!   (`"D"` | `"r. Smith"`, `"Dr"` | `". Smith"`, `"Dr."` | `" Smith"`),
//!   mid-decimal (`"3."` | `"50"`) or mid-dotted-abbreviation (`"e."` | `"g."`):
//!   the buffer is only emitted at a verified boundary, so no fragment is lost
//!   or emitted early.
//! - **Multiple sentences per chunk** are all returned, in order.
//! - [`SentenceSplitter::flush`] returns whatever non-empty text is left as a
//!   single trimmed sentence and clears the buffer; call it once at stream end.
//!
//! Note: the mandated abbreviation rule means a sentence that genuinely ends
//! in `Dr.`, `etc.`, `U.S.`, `a.m.`, ... is not split at that dot; it stays
//! buffered and is joined with the following sentence (or returned by `flush`).
//!
//! # SSE payloads
//!
//! [`extract_sse_delta`] accepts the JSON payload after `data:` and, for
//! convenience, also a full `data: {...}` line with surrounding whitespace /
//! `\r\n` / an optional UTF-8 BOM. It returns `choices[0].delta.content` only
//! when it is a **non-empty string**; the content is returned verbatim
//! (leading/trailing spaces and newlines are meaningful model tokens).
//! `[DONE]`, role-only deltas, `content: null`, empty content, empty `choices`,
//! other response shapes and malformed JSON all yield `None` without panicking.

use serde_json::Value;

/// Abbreviations whose trailing period must not end a sentence. Compared
/// lowercased without the final period (the token before the dot), so
/// `"e.g."` is matched as `"e.g"` and `"U.S."` as `"u.s"`.
const ABBREVIATIONS: &[&str] = &[
    // Titles, Latin abbreviations and reference forms required by the contract.
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "e.g", "i.e", "u.s", "a.m",
    "p.m", // Conservative extras: low collision risk with ordinary English words.
    "u.s.a", "u.k", "u.n", "b.c", "a.d", "ph.d", "m.d", "b.a", "m.a", "b.sc", "m.sc", "inc", "ltd",
    "dept", "approx", "mt", "ft", "ave", "blvd", "rd", "jan", "feb", "apr", "jun", "jul", "aug",
    "sep", "sept", "oct", "nov", "dec",
];

/// Incremental sentence splitter for streamed assistant text.
///
/// Feed every delta chunk to [`push`](Self::push); it returns the sentences that
/// became complete with this chunk. Call [`flush`](Self::flush) once when the
/// stream ends to obtain any trailing fragment. See the module docs for the
/// exact splitting rules.
#[derive(Debug, Default)]
pub struct SentenceSplitter {
    buffer: String,
}

impl SentenceSplitter {
    /// Create an empty splitter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a streamed chunk and return any sentences completed by it.
    ///
    /// Returned sentences are trimmed, non-empty, in reading order, and are
    /// removed from the internal buffer so no text is ever duplicated or lost.
    /// May return more than one sentence when `chunk` contains several.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        let mut completed = Vec::new();
        if chunk.is_empty() {
            return completed;
        }
        self.buffer.push_str(chunk);
        while let Some(end) = find_sentence_boundary(&self.buffer) {
            if end == 0 {
                break; // defensive: a boundary always contains at least one terminator
            }
            let sentence = self.buffer[..end].trim().to_string();
            if !sentence.is_empty() {
                completed.push(sentence);
            }
            self.buffer.drain(..end);
        }
        completed
    }

    /// Return the remaining buffered text as one trimmed sentence (or `None`
    /// when only whitespace / nothing is left) and clear the buffer.
    pub fn flush(&mut self) -> Option<String> {
        let remaining = self.buffer.trim().to_string();
        self.buffer.clear();
        if remaining.is_empty() {
            None
        } else {
            Some(remaining)
        }
    }
}

/// Parse the JSON payload after `data:` and return `choices[0].delta.content`.
///
/// `data_payload` may be the bare JSON payload or the whole `data: {...}` line
/// (leading/trailing whitespace and `\r\n` are tolerated). Returns `None` for
/// `[DONE]`, role-only / empty deltas, empty or non-string content, payloads
/// without `choices[0].delta.content`, and malformed JSON. The content string
/// is returned verbatim — it is never trimmed, because whitespace-only deltas
/// are meaningful tokens.
pub fn extract_sse_delta(data_payload: &str) -> Option<String> {
    let mut payload = data_payload.trim().trim_start_matches('\u{feff}').trim();
    if let Some(rest) = payload.strip_prefix("data:") {
        payload = rest.trim();
    }
    if payload.is_empty() || payload.eq_ignore_ascii_case("[DONE]") {
        return None;
    }

    let value: Value = serde_json::from_str(payload).ok()?;
    let content = value
        .get("choices")?
        .get(0)?
        .get("delta")?
        .get("content")?
        .as_str()?;
    if content.is_empty() {
        None
    } else {
        Some(content.to_string())
    }
}

// ---------------------------------------------------------------------------
// Boundary detection
// ---------------------------------------------------------------------------

fn is_sentence_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '。' | '！' | '？')
}

fn is_cjk_terminator(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}

fn is_closing_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\''
            | '”'
            | '’'
            | '»'
            | ')'
            | ']'
            | '}'
            | '」'
            | '』'
            | '》'
            | '）'
            | '】'
            | '〉'
            | '〕'
    )
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{02BC}' | '\u{FF07}')
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
            | 0x20000..=0x2FA1F
    )
}

/// Find the byte index just past the first complete sentence in `buffer`.
///
/// The returned index includes the terminator run and any immediately following
/// closing quotes/brackets. `None` means no verified boundary yet (the buffer
/// must wait for more text or for `flush`).
fn find_sentence_boundary(buffer: &str) -> Option<usize> {
    let chars: Vec<char> = buffer.chars().collect();
    let mut offsets: Vec<usize> = buffer.char_indices().map(|(index, _)| index).collect();
    offsets.push(buffer.len());
    let n = chars.len();

    let mut i = 0usize;
    while i < n {
        if !chars.get(i).copied().is_some_and(is_sentence_terminator) {
            i += 1;
            continue;
        }

        // The complete terminator run: "?!", "...", "！？", ...
        let mut run_end = i;
        let mut has_cjk_terminator = false;
        while run_end < n
            && chars
                .get(run_end)
                .copied()
                .is_some_and(is_sentence_terminator)
        {
            if chars.get(run_end).copied().is_some_and(is_cjk_terminator) {
                has_cjk_terminator = true;
            }
            run_end += 1;
        }

        // Keep closing quotes / brackets attached to the sentence.
        let mut after_quotes = run_end;
        while after_quotes < n
            && chars
                .get(after_quotes)
                .copied()
                .is_some_and(is_closing_quote)
        {
            after_quotes += 1;
        }
        let after = chars.get(after_quotes).copied();
        let single_dot = run_end == i + 1 && chars.get(i).copied() == Some('.');
        let followed_by_quote = after_quotes > run_end;

        let boundary = if has_cjk_terminator {
            true
        } else if single_dot
            && (is_abbreviation_before(&chars, i) || preceded_by_single_letter(&chars, i))
        {
            false
        } else {
            match after {
                None => !(single_dot && could_extend_decimal(&chars, i)),
                Some(next) if next.is_whitespace() || is_cjk(next) => true,
                Some(_) => followed_by_quote,
            }
        };

        if boundary {
            return offsets.get(after_quotes).copied();
        }
        i = run_end;
    }
    None
}

fn word_before_dot(chars: &[char], dot_idx: usize) -> &[char] {
    let mut start = dot_idx;
    while start > 0 {
        let Some(&c) = chars.get(start - 1) else {
            break;
        };
        if c.is_alphanumeric() || c == '.' || is_apostrophe(c) {
            start -= 1;
        } else {
            break;
        }
    }
    while start < dot_idx && chars.get(start).copied().is_some_and(is_apostrophe) {
        start += 1;
    }
    chars.get(start..dot_idx).unwrap_or(&[])
}

fn is_abbreviation_before(chars: &[char], dot_idx: usize) -> bool {
    let token = word_before_dot(chars, dot_idx);
    if token.is_empty() {
        return false;
    }
    let lowered: String = token.iter().collect::<String>().to_lowercase();
    ABBREVIATIONS
        .iter()
        .any(|abbreviation| *abbreviation == lowered)
}

fn preceded_by_single_letter(chars: &[char], dot_idx: usize) -> bool {
    let token = word_before_dot(chars, dot_idx);
    token.len() == 1 && token.first().is_some_and(char::is_ascii_alphabetic)
}

fn could_extend_decimal(chars: &[char], dot_idx: usize) -> bool {
    if dot_idx == 0 || !chars.get(dot_idx - 1).is_some_and(|c| c.is_numeric()) {
        return false;
    }
    let mut index = dot_idx;
    let mut saw_dot = false;
    while index > 0 {
        let Some(&c) = chars.get(index - 1) else {
            break;
        };
        if c.is_numeric() {
            index -= 1;
        } else if c == '.' {
            saw_dot = true;
            index -= 1;
        } else {
            break;
        }
    }
    !saw_dot
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
