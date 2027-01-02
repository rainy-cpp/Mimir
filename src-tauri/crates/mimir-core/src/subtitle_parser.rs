//! SRT subtitle time-line parser (pure function, zero I/O, never panics).
//!
//! Contract (see `docs/02_DATA_CONTRACTS.md` and `docs/04_TESTING_AND_AI_GUIDE.md`):
//! `parse_srt(&str) -> Result<Vec<RawSegment>, ParseError>`.
//!
//! Supported input shapes:
//! - UTF-8 text with an optional leading BOM (`\u{feff}`), Windows `\r\n`, Unix `\n`
//!   or classic Mac `\r` line endings.
//! - Standard numbered cues (`index`, timing line, one or more text lines, blank line).
//! - Index-less cues (timing line directly followed by text), including files that mix
//!   numbered and unnumbered cues.
//! - Missing blank lines between cues: a new cue starts whenever a timing line appears,
//!   or whenever an integer line is immediately followed by a timing line.
//! - Any number of blank/whitespace-only lines between cues and at the end of the file.
//! - Multi-line cue text is merged into one line with single spaces.
//! - HTML-style markup (`<i>`, `<b>`, `<font color=...>`, `<br>`, comments, WebVTT
//!   timestamp tags, ASS override blocks like `{\an8}`) is stripped; `<br>` becomes a
//!   space. Then common HTML entities (`&amp;`, `&lt;`, `&gt;`, `&nbsp;`, `&#39;`,
//!   `&#x1F600;`, ...) are decoded exactly once. Markup is stripped *before* entity
//!   decoding so `&lt;i&gt;` stays the literal text `<i>`.
//! - All whitespace runs (including non-breaking spaces) collapse to one ASCII space and
//!   the result is trimmed.
//!
//! `seq_index` is assigned by the parser as a 0-based sequential index in output order
//! (it matches the `sentences.seq_index` schema comment "从 0 开始"). Explicit SRT cue
//! numbers are validated as integers but are not trusted for ordering/contiguity.
//!
//! Rejected with a typed [`ParseError`] (never a panic):
//! - empty / whitespace-only / BOM-only input (`EmptyInput`),
//! - a first line that is neither an integer cue index nor a timing line (`UnexpectedLine`),
//! - a cue index without a following timing line (`MissingTimestamp`),
//! - malformed timing lines: missing/extra `-->`, non-ASCII digits, wrong field widths
//!   (minutes/seconds must be exactly 2 digits, milliseconds exactly 3 digits, hours 1-2
//!   digits), unsupported separators (`InvalidTimestamp`),
//! - hours >= 24, minutes >= 60 or seconds >= 60 (`TimestampOutOfRange`),
//! - `end_ms <= start_ms` (`InvalidTimeRange`),
//! - cue text that is empty or becomes empty after markup/entity/whitespace cleanup
//!   (`EmptyContent`).
//!
//! Hard limits: hours 0..=23, so every accepted timestamp fits in 0..=86_399_999 ms and
//! all arithmetic is exact `i64` milliseconds. Formatting supports `,` or `.` as the
//! millisecond separator.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One parsed subtitle cue, before it is attached to a material / database row.
///
/// Serialized with camelCase keys so it lines up with the frontend `SentenceSegment`
/// contract (`seqIndex`, `startMs`, `endMs`, `content`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawSegment {
    /// 0-based sequential cue index in output order (`seq_index` in SQLite).
    pub seq_index: usize,
    /// Cue start time in milliseconds from the beginning of the audio.
    pub start_ms: i64,
    /// Cue end time in milliseconds; always strictly greater than `start_ms`.
    pub end_ms: i64,
    /// Cleaned, single-line cue text.
    pub content: String,
}

/// Typed errors returned by [`parse_srt`]. Line numbers are 1-based line numbers in the
/// input text after newline normalization (so they match the original file lines).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    /// The input contained no subtitles at all (empty, whitespace-only or BOM-only).
    #[error("subtitle input is empty")]
    EmptyInput,

    /// A cue started with a line that is neither an integer index nor a timing line.
    #[error("unexpected line {line} at start of subtitle block: {raw:?} (expected a cue index or a timing line)")]
    UnexpectedLine { line: usize, raw: String },

    /// A cue index (or a damaged timing line without `-->`) was not followed by timing.
    #[error("missing timing line for the subtitle block starting at line {line}")]
    MissingTimestamp { line: usize },

    /// The timing line is syntactically malformed.
    #[error("invalid timestamp at line {line}: {raw:?} (expected HH:MM:SS,mmm --> HH:MM:SS,mmm)")]
    InvalidTimestamp { line: usize, raw: String },

    /// The timing line is well formed but outside the supported range (hours 0-23,
    /// minutes 0-59, seconds 0-59; milliseconds are exactly 3 digits so 0-999).
    #[error("timestamp out of range at line {line}: {raw:?} (hours must be 00-23, minutes and seconds 00-59)")]
    TimestampOutOfRange { line: usize, raw: String },

    /// The cue ends at or before it starts (`end_ms <= start_ms`).
    #[error("invalid subtitle time range at line {line}: start {start_ms} ms must be before end {end_ms} ms")]
    InvalidTimeRange {
        line: usize,
        start_ms: i64,
        end_ms: i64,
    },

    /// The cue has no text once markup, entities and whitespace are cleaned up.
    #[error("empty subtitle content in the block starting at line {line}")]
    EmptyContent { line: usize },
}

impl From<ParseError> for String {
    fn from(value: ParseError) -> Self {
        value.to_string()
    }
}

/// Parse the full text of an `.srt` file into cleaned cues.
///
/// See the module documentation for the exact accepted input shapes and error cases.
/// The function is pure and deterministic and never panics, even on adversarial input.
pub fn parse_srt(input: &str) -> Result<Vec<RawSegment>, ParseError> {
    // Strip one optional UTF-8 BOM, then normalize CRLF and lone CR to LF so the rest of
    // the parser only deals with '\n'. Line numbers are preserved by this normalization.
    let without_bom = input.strip_prefix('\u{feff}').unwrap_or(input);
    let normalized = without_bom.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let total_lines = lines.len();

    let mut segments: Vec<RawSegment> = Vec::new();
    let mut cursor: usize = 0;

    while cursor < total_lines {
        let first_raw = match lines.get(cursor) {
            Some(line) => *line,
            None => break,
        };
        let first = first_raw.trim();
        if first.is_empty() {
            cursor += 1;
            continue;
        }

        let block_start_line = cursor + 1; // 1-based line number for diagnostics
        let (start_ms, end_ms, content_start) = if is_index_line(first) {
            // Numbered cue: integer index line, optional blank padding, then timing.
            let mut timing_idx = cursor + 1;
            while let Some(line) = lines.get(timing_idx) {
                if line.trim().is_empty() {
                    timing_idx += 1;
                } else {
                    break;
                }
            }
            let timing_line = match lines.get(timing_idx) {
                Some(line) => line.trim(),
                None => {
                    return Err(ParseError::MissingTimestamp {
                        line: block_start_line,
                    })
                }
            };
            if !looks_like_timing_attempt(timing_line) {
                return Err(ParseError::MissingTimestamp {
                    line: block_start_line,
                });
            }
            let (start, end) = parse_timing_line(timing_line, timing_idx + 1)?;
            (start, end, timing_idx + 1)
        } else if looks_like_timing_attempt(first) {
            // Index-less cue: the timing line starts the block directly.
            let (start, end) = parse_timing_line(first, block_start_line)?;
            (start, end, cursor + 1)
        } else {
            return Err(ParseError::UnexpectedLine {
                line: block_start_line,
                raw: first.to_string(),
            });
        };

        // Collect text lines until EOF, a blank line, or the start of the next cue.
        let mut raw_text_lines: Vec<&str> = Vec::new();
        let mut text_cursor = content_start;
        while text_cursor < total_lines {
            let line = match lines.get(text_cursor) {
                Some(raw) => raw.trim(),
                None => break,
            };
            if line.is_empty() {
                break;
            }
            if looks_like_timing_attempt(line) {
                // Next (index-less) cue starts here without a blank separator.
                break;
            }
            if is_index_line(line) && next_is_timing(&lines, text_cursor + 1) {
                // Next numbered cue starts here without a blank separator.
                break;
            }
            raw_text_lines.push(line);
            text_cursor += 1;
        }

        let content = clean_content(&raw_text_lines);
        if content.is_empty() {
            return Err(ParseError::EmptyContent {
                line: block_start_line,
            });
        }

        segments.push(RawSegment {
            seq_index: segments.len(),
            start_ms,
            end_ms,
            content,
        });
        cursor = text_cursor;
    }

    if segments.is_empty() {
        return Err(ParseError::EmptyInput);
    }
    Ok(segments)
}

/// A trimmed line consisting only of ASCII digits is an SRT cue number.
fn is_index_line(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit())
}

/// Whether the left side of a timing arrow looks like a timestamp attempt: empty or at
/// least two colons (`HH:MM:SS`). HTML comments (`<!-- ... -->`) start with `<` and are
/// cue text, never timing lines.
fn looks_like_timing_side(left: &str) -> bool {
    let left = left.trim();
    !left.starts_with('<') && (left.is_empty() || left.matches(':').count() >= 2)
}

/// Whether the line contains the standard SRT arrow and a timestamp-like left side.
fn looks_like_timing(line: &str) -> bool {
    line.split_once("-->")
        .is_some_and(|(left, _)| looks_like_timing_side(left))
}

/// Like [`looks_like_timing`], but also recognises an obviously mistyped single-dash
/// arrow (`00:00:01,000 -> 00:00:02,000`) so it can be reported as an invalid timestamp
/// instead of being merged into neighbouring cue text.
fn looks_like_timing_attempt(line: &str) -> bool {
    if looks_like_timing(line) {
        return true;
    }
    line.split_once("->")
        .is_some_and(|(left, _)| looks_like_timing_side(left))
}

fn next_is_timing(lines: &[&str], index: usize) -> bool {
    // Look past blank padding: a cue index may be separated from its timing line by
    // blank lines (the parser tolerates that at block start), so the boundary detector
    // must apply the same rule when deciding whether a numeric line ends the previous
    // cue's text or starts the next cue.
    let mut cursor = index;
    while let Some(line) = lines.get(cursor) {
        if line.trim().is_empty() {
            cursor += 1;
            continue;
        }
        return looks_like_timing_attempt(line);
    }
    false
}

/// Parse `HH:MM:SS,mmm --> HH:MM:SS,mmm` (`.` is also accepted before milliseconds).
fn parse_timing_line(line: &str, line_no: usize) -> Result<(i64, i64), ParseError> {
    let raw = line.trim();
    let invalid = || ParseError::InvalidTimestamp {
        line: line_no,
        raw: raw.to_string(),
    };

    let mut parts = raw.splitn(3, "-->");
    let left = match parts.next() {
        Some(part) => part,
        None => return Err(invalid()),
    };
    let right = match parts.next() {
        Some(part) => part,
        None => return Err(invalid()),
    };
    if parts.next().is_some() {
        return Err(invalid());
    }

    let start_ms = parse_timestamp(left, line_no, raw)?;
    let end_ms = parse_timestamp(right, line_no, raw)?;
    if end_ms <= start_ms {
        return Err(ParseError::InvalidTimeRange {
            line: line_no,
            start_ms,
            end_ms,
        });
    }
    Ok((start_ms, end_ms))
}

/// Parse a single timestamp (`H:MM:SS,mmm` / `HH:MM:SS.mmm`) into exact milliseconds.
///
/// Rules: ASCII only; hours 1-2 digits in 0..=23; minutes and seconds exactly 2 digits in
/// 0..=59; a `,` or `.` separator followed by exactly 3 millisecond digits.
fn parse_timestamp(raw: &str, line_no: usize, whole_line: &str) -> Result<i64, ParseError> {
    let text = raw.trim();
    let invalid = || ParseError::InvalidTimestamp {
        line: line_no,
        raw: whole_line.to_string(),
    };
    let out_of_range = || ParseError::TimestampOutOfRange {
        line: line_no,
        raw: whole_line.to_string(),
    };

    let bytes = text.as_bytes();
    if !bytes.is_ascii() {
        return Err(invalid());
    }
    // Minimum valid shape is "0:00:00,000" (11 bytes); the separator sits before the last
    // three millisecond digits.
    if bytes.len() < 11 {
        return Err(invalid());
    }
    let sep_index = bytes.len() - 4;
    match bytes.get(sep_index) {
        Some(b',') | Some(b'.') => {}
        _ => return Err(invalid()),
    }
    let ms_digits = match bytes.get(sep_index + 1..) {
        Some(digits) if digits.len() == 3 && digits.iter().all(|b| b.is_ascii_digit()) => digits,
        _ => return Err(invalid()),
    };
    let hms = match text.get(..sep_index) {
        Some(part) => part,
        None => return Err(invalid()),
    };
    let mut fields = hms.split(':');
    let (hours_text, minutes_text, seconds_text) =
        match (fields.next(), fields.next(), fields.next(), fields.next()) {
            (Some(h), Some(m), Some(s), None) => (h, m, s),
            _ => return Err(invalid()),
        };

    if hours_text.is_empty()
        || hours_text.len() > 2
        || !hours_text.bytes().all(|b| b.is_ascii_digit())
        || minutes_text.len() != 2
        || !minutes_text.bytes().all(|b| b.is_ascii_digit())
        || seconds_text.len() != 2
        || !seconds_text.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }

    // Widths are bounded above, so these parses cannot fail or overflow; still handle the
    // Result explicitly instead of unwrapping.
    let hours: i64 = match hours_text.parse() {
        Ok(value) => value,
        Err(_) => return Err(invalid()),
    };
    let minutes: i64 = match minutes_text.parse() {
        Ok(value) => value,
        Err(_) => return Err(invalid()),
    };
    let seconds: i64 = match seconds_text.parse() {
        Ok(value) => value,
        Err(_) => return Err(invalid()),
    };
    if hours > 23 || minutes > 59 || seconds > 59 {
        return Err(out_of_range());
    }
    let mut millis: i64 = 0;
    for digit in ms_digits {
        millis = millis * 10 + i64::from(digit.saturating_sub(b'0'));
    }
    Ok(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

/// Turn raw text lines of one cue into a clean single-line string.
fn clean_content(lines: &[&str]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let joined = lines.join(" ");
    let without_markup = strip_markup(&joined);
    let decoded = decode_entities(&without_markup);
    collapse_whitespace(&decoded)
}

/// Result of matching one HTML-style tag starting at `<`.
struct MarkupMatch {
    /// Index just past the closing `>`.
    end: usize,
    /// `<br>` / `<br/>` should become a space so words do not get glued together.
    insert_space: bool,
}

/// Strip HTML-style tags, comments, WebVTT timestamp tags and ASS override blocks.
///
/// Only known markup tag names are removed; a stray `a < b` or `x <y> z` keeps its
/// angle brackets unless the tag name is a recognised markup element.
fn strip_markup(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < len {
        let c = match chars.get(i) {
            Some(&ch) => ch,
            None => break,
        };
        if c == '<' {
            if let Some(found) = match_markup_tag(&chars, i) {
                if found.insert_space {
                    out.push(' ');
                }
                i = found.end;
                continue;
            }
        } else if c == '{' && chars.get(i + 1) == Some(&'\\') {
            // ASS/SSA override block such as {\an8} or {\pos(100,200)}: drop it.
            if let Some(relative_end) = chars
                .get(i + 1..)
                .and_then(|rest| rest.iter().position(|&ch| ch == '}'))
            {
                i = i + 2 + relative_end;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

fn match_markup_tag(chars: &[char], start: usize) -> Option<MarkupMatch> {
    // `chars[start]` is '<'. Find the closing '>'.
    let rest = chars.get(start + 1..)?;
    let relative_end = rest.iter().position(|&ch| ch == '>')?;
    let inner = rest.get(..relative_end)?;
    let end = start + 1 + relative_end + 1;
    let first = *inner.first()?;

    // Comments, doctypes and processing instructions: <!-- ... -->, <!DOCTYPE ...>, <?...?>.
    if first == '!' || first == '?' {
        return Some(MarkupMatch {
            end,
            insert_space: false,
        });
    }

    let (is_closing, name_part) = if first == '/' {
        (true, inner.get(1..)?)
    } else {
        (false, inner)
    };

    // WebVTT cue timestamp tags such as <00:00:01.000>.
    if !is_closing && first.is_ascii_digit() {
        if inner.contains(&':') {
            return Some(MarkupMatch {
                end,
                insert_space: false,
            });
        }
        return None;
    }

    let name_len = name_part
        .iter()
        .take_while(|ch| ch.is_ascii_alphanumeric())
        .count();
    if name_len == 0 {
        return None;
    }
    let name: String = name_part
        .iter()
        .take(name_len)
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    if !is_known_markup_tag(&name) {
        return None;
    }
    let insert_space = !is_closing && name == "br";
    Some(MarkupMatch { end, insert_space })
}

fn is_known_markup_tag(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr"
            | "b"
            | "big"
            | "blockquote"
            | "br"
            | "caption"
            | "center"
            | "cite"
            | "code"
            | "dd"
            | "del"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "font"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "i"
            | "img"
            | "ins"
            | "kbd"
            | "li"
            | "mark"
            | "ol"
            | "p"
            | "pre"
            | "q"
            | "s"
            | "small"
            | "span"
            | "strike"
            | "strong"
            | "sub"
            | "sup"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "tt"
            | "u"
            | "ul"
            | "var"
            | "wbr"
            | "ruby"
            | "rt"
            | "rp"
            | "c"
            | "v"
            | "lang"
    )
}

/// Decode common named and numeric HTML entities exactly once.
///
/// Unknown or malformed entities are kept verbatim. `&amp;lt;` therefore becomes the
/// literal text `&lt;`, not `<`.
fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        match rest.get(..pos) {
            Some(prefix) => out.push_str(prefix),
            None => break,
        }
        let after = match rest.get(pos + 1..) {
            Some(tail) => tail,
            None => {
                out.push('&');
                rest = "";
                break;
            }
        };
        match parse_entity(after) {
            Some((decoded, consumed)) => {
                out.push(decoded);
                rest = after.get(consumed..).unwrap_or_default();
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse the body of an entity after `&`; returns `(decoded char, consumed bytes incl. ';')`.
fn parse_entity(after_amp: &str) -> Option<(char, usize)> {
    let bytes = after_amp.as_bytes();
    let max_scan = bytes.len().min(16);
    let semicolon = bytes.iter().take(max_scan).position(|&b| b == b';')?;
    let body = after_amp.get(..semicolon)?;
    if body.is_empty() {
        return None;
    }
    let decoded = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let code = u32::from_str_radix(hex, 16).ok()?;
        char::from_u32(code)?
    } else if let Some(decimal) = body.strip_prefix('#') {
        if decimal.is_empty() || decimal.len() > 7 || !decimal.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let code = decimal.parse::<u32>().ok()?;
        char::from_u32(code)?
    } else {
        match body {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => '\u{00A0}',
            "ndash" => '\u{2013}',
            "mdash" => '\u{2014}',
            "hellip" => '\u{2026}',
            "lsquo" => '\u{2018}',
            "rsquo" => '\u{2019}',
            "ldquo" => '\u{201C}',
            "rdquo" => '\u{201D}',
            "middot" => '\u{00B7}',
            "bull" => '\u{2022}',
            "copy" => '\u{00A9}',
            "reg" => '\u{00AE}',
            "trade" => '\u{2122}',
            "deg" => '\u{00B0}',
            "eacute" => '\u{00E9}',
            "egrave" => '\u{00E8}',
            "agrave" => '\u{00E0}',
            "ccedil" => '\u{00E7}',
            "uuml" => '\u{00FC}',
            "ouml" => '\u{00F6}',
            "auml" => '\u{00E4}',
            _ => return None,
        }
    };
    Some((decoded, semicolon + 1))
}

/// Collapse every run of Unicode whitespace to one ASCII space and trim both ends.
fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

const MAX_MERGED_CUES: usize = 6;
const MAX_MERGED_DURATION_MS: i64 = 35_000;
const MAX_MERGE_GAP_MS: i64 = 5_000;

fn is_abbreviation_ending(trimmed_before_closing: &str) -> bool {
    let last_token = trimmed_before_closing
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_start_matches(['"', '\'', '(', '[', '“', '‘', '（']);
    let lower = last_token.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "mr."
            | "mrs."
            | "ms."
            | "dr."
            | "prof."
            | "st."
            | "no."
            | "vs."
            | "etc."
            | "e.g."
            | "i.e."
            | "a.m."
            | "p.m."
            | "u.s."
            | "u.k."
    )
}

/// Return true when `text` ends with a complete sentence terminator (`.`, `?`, `!`, `。`, `？`, `！`, `…`),
/// ignoring trailing quotes/brackets and common English abbreviations like `Mr.` / `Dr.`.
pub fn ends_with_sentence_terminator(text: &str) -> bool {
    let stripped = text
        .trim_end()
        .trim_end_matches(['"', '\'', '”', '’', ')', ']', '）', '」', '》']);
    let Some(last) = stripped.chars().last() else {
        return false;
    };
    match last {
        '?' | '!' | '。' | '？' | '！' | '…' => true,
        '.' => !is_abbreviation_ending(stripped),
        _ => false,
    }
}

/// Merge fragmented subtitle cues into complete sentences ending at `.` / `?` / `!`
/// (or CJK equivalents), while respecting long silence pauses and safety bounds.
pub fn merge_segments_into_sentences(segments: Vec<RawSegment>) -> Vec<RawSegment> {
    if segments.len() <= 1 {
        return segments;
    }

    let mut merged: Vec<RawSegment> = Vec::with_capacity(segments.len());
    let mut iter = segments.into_iter();
    let Some(mut current) = iter.next() else {
        return merged;
    };
    let mut merged_cues = 1usize;

    for next in iter {
        let gap_ms = next.start_ms.saturating_sub(current.end_ms);
        let projected_duration = next.end_ms.saturating_sub(current.start_ms);
        let should_flush = ends_with_sentence_terminator(&current.content)
            || gap_ms >= MAX_MERGE_GAP_MS
            || merged_cues >= MAX_MERGED_CUES
            || projected_duration > MAX_MERGED_DURATION_MS;

        if should_flush {
            current.seq_index = merged.len();
            merged.push(current);
            current = next;
            merged_cues = 1;
        } else {
            if !current.content.is_empty() && !next.content.is_empty() {
                current.content.push(' ');
            }
            current.content.push_str(&next.content);
            if next.end_ms > current.end_ms {
                current.end_ms = next.end_ms;
            }
            merged_cues += 1;
        }
    }

    current.seq_index = merged.len();
    merged.push(current);
    merged
}
