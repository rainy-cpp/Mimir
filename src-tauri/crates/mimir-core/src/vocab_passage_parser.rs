//! Pure functional parser and dictation grader for dual-mode vocabulary study
//! (Context Reading + Anki Dictation).
//!
//! Compile-time boundary guarantee:
//! - Zero filesystem I/O
//! - Zero SQLite / database access
//! - Zero Tauri runtime dependency
//! - Zero `unwrap()`, `expect()`, `panic!()`, or bare indexing/slicing

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Highlight marker syntax inside a Markdown vocabulary passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HighlightSyntax {
    /// Explicit `==word==` highlight syntax (spec default).
    #[default]
    DoubleEquals,
    /// Markdown bold `**word**` highlight syntax (e.g. IELTS 22-chapter stories).
    DoubleAsterisk,
    /// Detect `==word==` first; if none found, fall back to `**word**`.
    Auto,
}

impl HighlightSyntax {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DoubleEquals => "double_equals",
            Self::DoubleAsterisk => "double_asterisk",
            Self::Auto => "auto",
        }
    }

    pub fn parse_stored(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "double_asterisk" | "bold" | "**" => Self::DoubleAsterisk,
            "auto" => Self::Auto,
            _ => Self::DoubleEquals,
        }
    }

    fn delimiter(self) -> &'static str {
        match self {
            Self::DoubleAsterisk => "**",
            Self::DoubleEquals | Self::Auto => "==",
        }
    }
}

/// Render-safe segment emitted by [`parse_vocab_passage`] so the Vue frontend
/// never relies on `v-html` or regex string concatenation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PassageSegment {
    Text {
        content: String,
    },
    Highlight {
        #[serde(rename = "targetKey")]
        target_key: String,
        surface: String,
    },
    Heading {
        level: u8,
        text: String,
    },
    ParagraphBreak,
    TranslationBlock {
        summary: String,
        content: String,
    },
}

/// Deduplicated target vocabulary item extracted from a passage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedTarget {
    pub target_key: String,
    pub surface: String,
    pub context_sentence: String,
    pub cloze_sentence: String,
    pub occurrence_count: u32,
    pub sort_order: u32,
}

/// Full parsed representation of one vocabulary Markdown passage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedVocabPassage {
    pub title: String,
    pub chapter: String,
    pub highlight_mode: HighlightSyntax,
    pub segments: Vec<PassageSegment>,
    pub targets: Vec<ExtractedTarget>,
}

/// Pure parsing error for vocabulary passages.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum VocabParseError {
    #[error("ASSET_MD_NO_HIGHLIGHTS: 短文中未检测到任何高亮目标词，请检查 `==词==` 或 `**加粗**` 标记语法")]
    NoHighlights,
}

impl VocabParseError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoHighlights => "ASSET_MD_NO_HIGHLIGHTS",
        }
    }
}

/// Grading tier for an Anki dictation submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationGrade {
    Exact,
    LemmaOnly,
    MinorTypo,
    Wrong,
}

impl DictationGrade {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::LemmaOnly => "lemma_only",
            Self::MinorTypo => "minor_typo",
            Self::Wrong => "wrong",
        }
    }
}

/// Single aligned character cell for red/green letter-level Diff display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharDiffKind {
    Equal,
    Missing,
    Extra,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharDiffCell {
    pub kind: CharDiffKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<String>,
}

/// Result returned by [`grade_dictation`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationOutcome {
    pub grade: DictationGrade,
    /// Suggested FSRS rating: `1` (Again), `2` (Hard), `3` (Good), `4` (Easy).
    pub suggested_rating: u8,
    /// Whether the card should be re-queued to the tail of the current session.
    pub requeue_in_round: bool,
    pub normalized_expected: String,
    pub normalized_input: String,
    pub edit_distance: usize,
    pub char_diff: Vec<CharDiffCell>,
}

#[derive(Debug, Default, Deserialize)]
struct PassageFrontmatter {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    chapter: Option<String>,
}

/// Normalize a target word or phrase into a stable deduplication key:
/// trim, straighten curly apostrophes/quotes, lowercase, collapse internal
/// whitespace to a single ASCII space, and strip outer punctuation.
pub fn normalize_target_key(input: &str) -> String {
    let straightened: String = input
        .trim()
        .chars()
        .map(|ch| match ch {
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{02BC}' | '\u{FF07}' | '\u{2032}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{2033}' | '\u{FF02}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            other => other,
        })
        .collect();

    let lowered = straightened.to_lowercase();
    let collapsed = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
        .trim_matches(|c: char| c == '\'' || c == '-')
        .to_string()
}

/// Parse a Markdown passage into safe rendering segments and deduplicated
/// vocabulary targets with sentence context and cloze blanks.
///
/// `fallback_title` is typically the filename stem (e.g. `01_自然地理`) and is
/// also used to infer `chapter` when YAML frontmatter omits it.
pub fn parse_vocab_passage(
    raw_md: &str,
    syntax: HighlightSyntax,
    fallback_title: Option<&str>,
) -> Result<ParsedVocabPassage, VocabParseError> {
    let normalized = raw_md.replace("\r\n", "\n").replace('\r', "\n");
    let (fm, body) = split_optional_frontmatter(&normalized);

    let effective_syntax = match syntax {
        HighlightSyntax::Auto => {
            if has_valid_double_equals(body) {
                HighlightSyntax::DoubleEquals
            } else {
                HighlightSyntax::DoubleAsterisk
            }
        }
        concrete => concrete,
    };

    let mut extracted_h1: Option<String> = None;
    let blocks = parse_markdown_blocks(body, &mut extracted_h1);

    let fallback_clean = fallback_title
        .map(unescape_md_underscores)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let title = fm
        .title
        .as_deref()
        .map(unescape_md_underscores)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| extracted_h1.clone())
        .or_else(|| fallback_clean.clone())
        .unwrap_or_else(|| "Untitled Passage".to_string());

    let chapter = fm
        .chapter
        .as_deref()
        .map(unescape_md_underscores)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| infer_chapter(fallback_clean.as_deref(), extracted_h1.as_deref()))
        .unwrap_or_default();

    let mut segments: Vec<PassageSegment> = Vec::new();
    let mut targets: Vec<ExtractedTarget> = Vec::new();
    let mut target_index: HashMap<String, usize> = HashMap::new();

    let mut need_break = false;
    for block in blocks {
        match block {
            MdBlock::Heading { level, text } => {
                // Avoid duplicating the document's top H1 inside the body if it
                // is strictly the title line, while keeping H2+ chapter headers.
                if level == 1 {
                    continue;
                }
                segments.push(PassageSegment::Heading { level, text });
                need_break = false;
            }
            MdBlock::Quote { text } => {
                if need_break {
                    segments.push(PassageSegment::ParagraphBreak);
                }
                if effective_syntax == HighlightSyntax::DoubleEquals {
                    // Explicit ==highlights== inside blockquotes are still honored.
                    scan_paragraph_highlights(
                        &text,
                        effective_syntax,
                        &mut segments,
                        &mut targets,
                        &mut target_index,
                    );
                } else {
                    // In **bold** mode, leading intro blockquotes (e.g. "> 本文串联了 **01_自然地理**...")
                    // are metadata prose, not target vocabulary sentences.
                    let plain = strip_double_asterisks(&text);
                    if !plain.is_empty() {
                        segments.push(PassageSegment::Text { content: plain });
                    }
                }
                need_break = true;
            }
            MdBlock::Details { summary, content } => {
                segments.push(PassageSegment::TranslationBlock { summary, content });
                need_break = false;
            }
            MdBlock::Paragraph { text } => {
                if need_break {
                    segments.push(PassageSegment::ParagraphBreak);
                }
                scan_paragraph_highlights(
                    &text,
                    effective_syntax,
                    &mut segments,
                    &mut targets,
                    &mut target_index,
                );
                need_break = true;
            }
        }
    }

    if targets.is_empty() {
        return Err(VocabParseError::NoHighlights);
    }

    Ok(ParsedVocabPassage {
        title,
        chapter,
        highlight_mode: effective_syntax,
        segments,
        targets,
    })
}

/// Build a cloze sentence by replacing the first case-insensitive word-boundary
/// match of `target` in `sentence` with `_______`.
pub fn build_cloze_sentence(sentence: &str, target: &str) -> String {
    let trimmed_target = target.trim();
    if sentence.trim().is_empty() || trimmed_target.is_empty() {
        return sentence.to_string();
    }

    let sent_chars: Vec<(usize, char)> = sentence.char_indices().collect();
    let lower_sent: Vec<char> = sentence
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let lower_target: Vec<char> = trimmed_target
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let t_len = lower_target.len();
    if t_len == 0 || t_len > lower_sent.len() {
        return sentence.to_string();
    }

    // Prefer whole-word boundary match; fall back to substring match.
    let mut fallback_pos: Option<(usize, usize)> = None;
    for i in 0..=lower_sent.len().saturating_sub(t_len) {
        if lower_sent.get(i..i + t_len) != Some(lower_target.as_slice()) {
            continue;
        }
        let start_byte = match sent_chars.get(i) {
            Some(&(b, _)) => b,
            None => continue,
        };
        let end_byte = match sent_chars.get(i + t_len) {
            Some(&(b, _)) => b,
            None => sentence.len(),
        };
        if fallback_pos.is_none() {
            fallback_pos = Some((start_byte, end_byte));
        }
        let left_ok = i == 0
            || lower_sent
                .get(i.saturating_sub(1))
                .is_none_or(|c| !c.is_alphanumeric());
        let right_ok = i + t_len == lower_sent.len()
            || lower_sent
                .get(i + t_len)
                .is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            return replace_byte_range(sentence, start_byte, end_byte, "_______");
        }
    }

    if let Some((start_byte, end_byte)) = fallback_pos {
        replace_byte_range(sentence, start_byte, end_byte, "_______")
    } else {
        sentence.to_string()
    }
}

/// Grade a learner's dictation attempt against `expected_surface` (and optional
/// dictionary `lemma`) with hint-aware FSRS rating recommendations and
/// character-level Diff alignment.
pub fn grade_dictation(
    expected_surface: &str,
    lemma: Option<&str>,
    user_input: &str,
    hints_used: u8,
) -> DictationOutcome {
    let norm_expected = normalize_target_key(expected_surface);
    let norm_input = normalize_target_key(user_input);
    let norm_lemma = lemma
        .map(normalize_target_key)
        .filter(|s| !s.is_empty() && s != &norm_expected);

    let (edit_distance, char_diff) = align_chars(&norm_expected, &norm_input);

    if norm_input.is_empty() {
        return DictationOutcome {
            grade: DictationGrade::Wrong,
            suggested_rating: 1,
            requeue_in_round: true,
            normalized_expected: norm_expected,
            normalized_input: norm_input,
            edit_distance,
            char_diff,
        };
    }

    if norm_input == norm_expected {
        let (suggested_rating, requeue_in_round) = match hints_used {
            0 => (3, false),
            1 => (2, true),
            _ => (1, true),
        };
        return DictationOutcome {
            grade: DictationGrade::Exact,
            suggested_rating,
            requeue_in_round,
            normalized_expected: norm_expected,
            normalized_input: norm_input,
            edit_distance: 0,
            char_diff,
        };
    }

    if let Some(ref lem) = norm_lemma {
        if &norm_input == lem {
            let suggested_rating = if hints_used == 0 { 2 } else { 1 };
            return DictationOutcome {
                grade: DictationGrade::LemmaOnly,
                suggested_rating,
                requeue_in_round: true,
                normalized_expected: norm_expected,
                normalized_input: norm_input,
                edit_distance,
                char_diff,
            };
        }
    }

    if norm_expected.chars().count() >= 5 && edit_distance == 1 {
        return DictationOutcome {
            grade: DictationGrade::MinorTypo,
            suggested_rating: 2,
            requeue_in_round: true,
            normalized_expected: norm_expected,
            normalized_input: norm_input,
            edit_distance,
            char_diff,
        };
    }

    DictationOutcome {
        grade: DictationGrade::Wrong,
        suggested_rating: 1,
        requeue_in_round: true,
        normalized_expected: norm_expected,
        normalized_input: norm_input,
        edit_distance,
        char_diff,
    }
}

// ---------------------------------------------------------------------------
// Batched Dictation Selection (Unseen New Words + Previously Wrong Review)
// ---------------------------------------------------------------------------

/// Metadata used by [`select_dictation_batch`] to mix unseen words and
/// previously missed words according to the user's chosen ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DictationCandidateMeta {
    /// Never tested before (`last_grade.is_none()`).
    pub is_new: bool,
    /// Previously wrong / minor typo / lemma-only (or due/lapsed card).
    pub is_wrong: bool,
    /// Higher = more urgent to review (`wrong = 3`, `lemma_only = 2`, `minor_typo = 1`).
    pub error_priority: u8,
    pub sort_order: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationBatchResult {
    /// Selected indices into the input `candidates` slice, interleaved (new + review).
    pub indices: Vec<usize>,
    pub new_count: usize,
    pub review_count: usize,
    pub fallback_count: usize,
}

/// Select a group of `group_size` dictation cards mixing:
/// 1. Unseen/new words (`is_new`), target ratio = `new_ratio_pct` (0..=100);
/// 2. Previously wrong/missed words (`is_wrong`), target ratio = `100 - new_ratio_pct`;
/// 3. Automatic backfill if one pool runs short (and previously exact words last).
pub fn select_dictation_batch(
    candidates: &[DictationCandidateMeta],
    group_size: usize,
    new_ratio_pct: u8,
) -> DictationBatchResult {
    if candidates.is_empty() || group_size == 0 {
        return DictationBatchResult {
            indices: Vec::new(),
            new_count: 0,
            review_count: 0,
            fallback_count: 0,
        };
    }

    let limit = group_size.min(candidates.len());
    let ratio = u32::from(new_ratio_pct.min(100));
    let want_new = ((limit as u32 * ratio + 50) / 100) as usize;
    let want_review = limit.saturating_sub(want_new);

    let mut review_pool: Vec<(usize, u8, usize)> = Vec::new();
    let mut new_pool: Vec<(usize, usize)> = Vec::new();
    let mut fallback_pool: Vec<(usize, usize)> = Vec::new();

    for (idx, meta) in candidates.iter().enumerate() {
        if meta.is_wrong {
            review_pool.push((idx, meta.error_priority, meta.sort_order));
        } else if meta.is_new {
            new_pool.push((idx, meta.sort_order));
        } else {
            fallback_pool.push((idx, meta.sort_order));
        }
    }

    // Most error-prone / urgent review items first.
    review_pool.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    new_pool.sort_by_key(|item| item.1);
    fallback_pool.sort_by_key(|item| item.1);

    let mut take_review = want_review.min(review_pool.len());
    let mut take_new = want_new.min(new_pool.len());

    // Backfill shortfall from the opposite primary pool first.
    let mut deficit = limit.saturating_sub(take_review + take_new);
    if deficit > 0 && take_new < new_pool.len() {
        let extra = deficit.min(new_pool.len() - take_new);
        take_new += extra;
        deficit -= extra;
    }
    if deficit > 0 && take_review < review_pool.len() {
        let extra = deficit.min(review_pool.len() - take_review);
        take_review += extra;
        deficit -= extra;
    }
    let take_fallback = deficit.min(fallback_pool.len());

    let picked_new: Vec<usize> = new_pool
        .into_iter()
        .take(take_new)
        .map(|(i, _)| i)
        .collect();
    let picked_review: Vec<usize> = review_pool
        .into_iter()
        .take(take_review)
        .map(|(i, _, _)| i)
        .collect();
    let picked_fallback: Vec<usize> = fallback_pool
        .into_iter()
        .take(take_fallback)
        .map(|(i, _)| i)
        .collect();

    // Interleave review and new cards evenly so the learner alternates naturally.
    let mut indices = Vec::with_capacity(take_new + take_review + take_fallback);
    let mut ni = 0usize;
    let mut ri = 0usize;
    while ni < picked_new.len() || ri < picked_review.len() {
        if let Some(&idx) = picked_new.get(ni) {
            indices.push(idx);
            ni += 1;
        }
        if let Some(&idx) = picked_review.get(ri) {
            indices.push(idx);
            ri += 1;
        }
    }
    indices.extend(picked_fallback);

    DictationBatchResult {
        indices,
        new_count: take_new,
        review_count: take_review,
        fallback_count: take_fallback,
    }
}

// ---------------------------------------------------------------------------
// Internal Markdown & Frontmatter Helpers
// ---------------------------------------------------------------------------

fn split_optional_frontmatter(input: &str) -> (PassageFrontmatter, &str) {
    let trimmed_start = input.trim_start_matches('\u{feff}');
    let Some(rest) = trimmed_start
        .strip_prefix("---\n")
        .or_else(|| trimmed_start.strip_prefix("--- \n"))
    else {
        return (PassageFrontmatter::default(), trimmed_start);
    };

    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let stripped = line.trim();
        if stripped == "---" {
            let yaml_slice = rest.get(..offset).unwrap_or("");
            let body_slice = rest.get(offset + line.len()..).unwrap_or("");
            let parsed =
                serde_yaml_ng::from_str::<PassageFrontmatter>(yaml_slice).unwrap_or_default();
            return (parsed, body_slice);
        }
        offset = offset.saturating_add(line.len());
    }
    (PassageFrontmatter::default(), trimmed_start)
}

fn unescape_md_underscores(input: &str) -> String {
    input.replace("\\_", "_")
}

fn infer_chapter(fallback_title: Option<&str>, h1: Option<&str>) -> Option<String> {
    if let Some(stem) = fallback_title {
        let clean = unescape_md_underscores(stem);
        if looks_like_chapter_code(&clean) {
            return Some(clean);
        }
    }
    if let Some(heading) = h1 {
        let clean = unescape_md_underscores(heading);
        // Extract e.g. `01_自然地理` from `Title（雅思词汇真经 01_自然地理）`.
        for (open, close) in [('（', '）'), ('(', ')')] {
            if let (Some(start), Some(end)) = (clean.rfind(open), clean.rfind(close)) {
                let inner_start = start.saturating_add(open.len_utf8());
                if inner_start < end {
                    if let Some(inside) = clean.get(inner_start..end) {
                        for token in inside.split_whitespace() {
                            if looks_like_chapter_code(token) {
                                return Some(token.to_string());
                            }
                        }
                        let trimmed = inside.trim();
                        if !trimmed.is_empty() {
                            return Some(trimmed.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

fn looks_like_chapter_code(text: &str) -> bool {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let first = chars.next();
    let second = chars.next();
    matches!((first, second), (Some(a), Some(b)) if a.is_ascii_digit() && (b.is_ascii_digit() || b == '_' || b == '-'))
}

fn has_valid_double_equals(body: &str) -> bool {
    let mut cursor = 0usize;
    while let Some(rest) = body.get(cursor..) {
        let Some(open_rel) = rest.find("==") else {
            break;
        };
        let content_start = cursor + open_rel + 2;
        let Some(after_open) = body.get(content_start..) else {
            break;
        };
        let Some(close_rel) = after_open.find("==") else {
            break;
        };
        let inner = after_open.get(..close_rel).unwrap_or("");
        if !inner.contains('\n') && !normalize_target_key(inner).is_empty() {
            return true;
        }
        cursor = content_start + close_rel + 2;
    }
    false
}

fn strip_double_asterisks(text: &str) -> String {
    text.replace("**", "").replace("\\_", "_")
}

enum MdBlock {
    Heading { level: u8, text: String },
    Quote { text: String },
    Details { summary: String, content: String },
    Paragraph { text: String },
}

fn parse_markdown_blocks(body: &str, first_h1: &mut Option<String>) -> Vec<MdBlock> {
    let lines: Vec<&str> = body.lines().collect();
    let mut blocks: Vec<MdBlock> = Vec::new();
    let mut para_lines: Vec<&str> = Vec::new();
    let mut i = 0usize;

    let flush_para = |para: &mut Vec<&str>, out: &mut Vec<MdBlock>| {
        if !para.is_empty() {
            let joined = para.join(" ");
            let trimmed = joined.trim();
            if !trimmed.is_empty() {
                out.push(MdBlock::Paragraph {
                    text: trimmed.to_string(),
                });
            }
            para.clear();
        }
    };

    while let Some(&line) = lines.get(i) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_para(&mut para_lines, &mut blocks);
            i += 1;
            continue;
        }

        // Collapsible `<details>...</details>` parallel translation block.
        if trimmed.eq_ignore_ascii_case("<details>") || trimmed.starts_with("<details ") {
            flush_para(&mut para_lines, &mut blocks);
            i += 1;
            let mut summary = "中文对照".to_string();
            let mut detail_lines: Vec<String> = Vec::new();
            while let Some(&d_line) = lines.get(i) {
                let dt = d_line.trim();
                if dt.eq_ignore_ascii_case("</details>") {
                    i += 1;
                    break;
                }
                if let Some(rest) = dt
                    .strip_prefix("<summary>")
                    .and_then(|s| s.strip_suffix("</summary>"))
                {
                    let clean = rest.trim();
                    if !clean.is_empty() {
                        summary = clean.to_string();
                    }
                } else {
                    detail_lines.push(d_line.to_string());
                }
                i += 1;
            }
            let content = detail_lines.join("\n").trim().to_string();
            if !content.is_empty() {
                blocks.push(MdBlock::Details { summary, content });
            }
            continue;
        }

        // Markdown ATX headings (`#` .. `######`).
        if let Some((level, heading_text)) = parse_atx_heading(trimmed) {
            flush_para(&mut para_lines, &mut blocks);
            let clean = unescape_md_underscores(heading_text);
            if level == 1 && first_h1.is_none() {
                *first_h1 = Some(clean.clone());
            }
            blocks.push(MdBlock::Heading { level, text: clean });
            i += 1;
            continue;
        }

        // Markdown blockquote lines (`> ...`).
        if let Some(quoted) = trimmed.strip_prefix('>') {
            flush_para(&mut para_lines, &mut blocks);
            let mut quote_parts: Vec<String> = vec![quoted.trim().to_string()];
            i += 1;
            while let Some(&next_line) = lines.get(i) {
                let nt = next_line.trim();
                if let Some(more) = nt.strip_prefix('>') {
                    quote_parts.push(more.trim().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            let joined = quote_parts.join(" ").trim().to_string();
            if !joined.is_empty() {
                blocks.push(MdBlock::Quote { text: joined });
            }
            continue;
        }

        para_lines.push(trimmed);
        i += 1;
    }

    flush_para(&mut para_lines, &mut blocks);
    blocks
}

fn parse_atx_heading(trimmed: &str) -> Option<(u8, &str)> {
    let mut hashes = 0u8;
    for ch in trimmed.chars() {
        if ch == '#' && hashes < 6 {
            hashes += 1;
        } else {
            break;
        }
    }
    if hashes == 0 {
        return None;
    }
    let after = trimmed.get(usize::from(hashes)..)?;
    let rest = after.strip_prefix(' ')?;
    let text = rest.trim().trim_end_matches('#').trim();
    if text.is_empty() {
        None
    } else {
        Some((hashes, text))
    }
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{F900}'..='\u{FAFF}'
                | '\u{3000}'..='\u{303F}'
                | '\u{FF00}'..='\u{FFEF}'
        )
    })
}

fn is_valid_vocab_span(inner: &str, syntax: HighlightSyntax) -> bool {
    let trimmed = inner.trim();
    if trimmed.is_empty() || trimmed.contains('\n') {
        return false;
    }
    if normalize_target_key(trimmed).is_empty() {
        return false;
    }
    if syntax == HighlightSyntax::DoubleAsterisk {
        // In `**bold**` mode, skip Chinese labels or numeric-only bold metadata
        // (e.g. `**01_自然地理**`, `**241 个单词**`, `**加粗**`) while keeping
        // English words/phrases including accented Latin words like `résumé`.
        if contains_cjk(trimmed) {
            return false;
        }
        if !trimmed.chars().any(|c| c.is_alphabetic()) {
            return false;
        }
    }
    true
}

struct HighlightHit {
    target_key: String,
    surface: String,
    plain_start: usize,
    plain_end: usize,
}

fn push_text_segment(segments: &mut Vec<PassageSegment>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(PassageSegment::Text { content }) = segments.last_mut() {
        content.push_str(text);
    } else {
        segments.push(PassageSegment::Text {
            content: text.to_string(),
        });
    }
}

fn scan_paragraph_highlights(
    paragraph: &str,
    syntax: HighlightSyntax,
    segments: &mut Vec<PassageSegment>,
    targets: &mut Vec<ExtractedTarget>,
    target_index: &mut HashMap<String, usize>,
) {
    let delim = syntax.delimiter();
    let delim_len = delim.len();
    let mut plain = String::with_capacity(paragraph.len());
    let mut hits: Vec<HighlightHit> = Vec::new();

    let mut cursor = 0usize;
    while let Some(rest) = paragraph.get(cursor..) {
        let Some(open_rel) = rest.find(delim) else {
            push_text_segment(segments, rest);
            plain.push_str(rest);
            break;
        };

        let before = rest.get(..open_rel).unwrap_or("");
        push_text_segment(segments, before);
        plain.push_str(before);

        let content_start = cursor + open_rel + delim_len;
        let Some(after_open) = paragraph.get(content_start..) else {
            // Trailing unclosed delimiter -> emit safely as plain text.
            push_text_segment(segments, delim);
            plain.push_str(delim);
            break;
        };

        let Some(close_rel) = after_open.find(delim) else {
            // Unclosed delimiter -> fall back to plain text without dropping trailing content.
            let remainder = paragraph.get(cursor + open_rel..).unwrap_or("");
            push_text_segment(segments, remainder);
            plain.push_str(remainder);
            break;
        };

        let inner = after_open.get(..close_rel).unwrap_or("");
        if is_valid_vocab_span(inner, syntax) {
            let surface = inner.trim().to_string();
            let target_key = normalize_target_key(&surface);
            let leading_ws_len = inner.len().saturating_sub(inner.trim_start().len());
            let trailing_ws_len = inner.len().saturating_sub(inner.trim_end().len());
            let lead_ws = inner.get(..leading_ws_len).unwrap_or("");
            let trail_ws = inner
                .get(inner.len().saturating_sub(trailing_ws_len)..)
                .unwrap_or("");

            push_text_segment(segments, lead_ws);
            plain.push_str(lead_ws);

            let plain_start = plain.len();
            plain.push_str(&surface);
            let plain_end = plain.len();

            segments.push(PassageSegment::Highlight {
                target_key: target_key.clone(),
                surface: surface.clone(),
            });
            hits.push(HighlightHit {
                target_key,
                surface,
                plain_start,
                plain_end,
            });

            push_text_segment(segments, trail_ws);
            plain.push_str(trail_ws);
        } else {
            let cleaned = unescape_md_underscores(inner);
            push_text_segment(segments, &cleaned);
            plain.push_str(&cleaned);
        }

        cursor = content_start + close_rel + delim_len;
    }

    for hit in hits {
        if let Some(&idx) = target_index.get(&hit.target_key) {
            if let Some(existing) = targets.get_mut(idx) {
                existing.occurrence_count = existing.occurrence_count.saturating_add(1);
            }
            continue;
        }

        let (context_sentence, cloze_sentence) =
            extract_sentence_and_cloze(&plain, hit.plain_start, hit.plain_end);
        let sort_order = targets.len() as u32;
        target_index.insert(hit.target_key.clone(), targets.len());
        targets.push(ExtractedTarget {
            target_key: hit.target_key,
            surface: hit.surface,
            context_sentence,
            cloze_sentence,
            occurrence_count: 1,
            sort_order,
        });
    }
}

// ---------------------------------------------------------------------------
// Sentence Boundary Extraction (Abbreviation & Decimal Safe)
// ---------------------------------------------------------------------------

const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "eg", "e.g", "ie", "i.e",
    "fig", "no", "vol", "ch", "inc", "ltd", "co", "jan", "feb", "mar", "apr", "aug", "sep", "sept",
    "oct", "nov", "dec", "u.s", "u.k", "a.m", "p.m", "ph.d",
];

fn is_sentence_boundary_dot(text: &str, dot_idx: usize) -> bool {
    let prev_char = text.get(..dot_idx).and_then(|s| s.chars().next_back());
    let next_slice = text.get(dot_idx + 1..).unwrap_or("");
    let next_char = next_slice.chars().next();

    // 1. Decimal number: `3.5`
    if prev_char.is_some_and(|c| c.is_ascii_digit())
        && next_char.is_some_and(|c| c.is_ascii_digit())
    {
        return false;
    }

    // 2. Ellipsis (`...`) or internal multi-dot abbreviation (`e.g.` / `i.e.` / `U.S.`)
    if next_char == Some('.') {
        return false;
    }
    if next_char.is_some_and(|c| c.is_ascii_alphabetic()) {
        // e.g. the first dot in `e.g.` or `U.S.` or `a.m.` or domain `example.com`
        return false;
    }

    // 3. Must be at end of text or followed by whitespace / closing quote / closing bracket.
    let valid_follower = match next_char {
        None => true,
        Some(c) => {
            c.is_whitespace() || matches!(c, '"' | '\'' | '\u{201D}' | '\u{2019}' | ')' | ']')
        }
    };
    if !valid_follower {
        return false;
    }

    // 4. Check preceding word against known abbreviations (case-insensitive).
    let before = text.get(..dot_idx).unwrap_or("");
    let token_start = before
        .char_indices()
        .rev()
        .find(|&(_, c)| !(c.is_ascii_alphabetic() || c == '.'))
        .map(|(idx, c)| idx + c.len_utf8())
        .unwrap_or(0);
    let token = before.get(token_start..).unwrap_or("");
    if token.is_empty() {
        return true;
    }
    let lower = token.to_ascii_lowercase();
    if ABBREVIATIONS.contains(&lower.as_str()) {
        return false;
    }

    // 5. Single uppercase initial like `J. Smith`
    if token.len() == 1 && token.chars().all(|c| c.is_ascii_uppercase()) {
        let after_ws = next_slice.trim_start();
        if after_ws
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
        {
            return false;
        }
    }

    true
}

fn is_sentence_terminator(text: &str, idx: usize, ch: char) -> bool {
    match ch {
        '.' => is_sentence_boundary_dot(text, idx),
        '!' | '?' | '。' | '！' | '？' => true,
        _ => false,
    }
}

fn extract_sentence_and_cloze(plain: &str, hit_start: usize, hit_end: usize) -> (String, String) {
    // 1. Scan backward from `hit_start` for previous sentence boundary.
    let mut sent_start = 0usize;
    if let Some(before) = plain.get(..hit_start) {
        for (idx, ch) in before.char_indices().rev() {
            if is_sentence_terminator(plain, idx, ch) {
                let mut candidate = idx + ch.len_utf8();
                // Skip trailing closing quotes/parens attached to the previous sentence.
                while let Some(next_ch) = plain.get(candidate..).and_then(|s| s.chars().next()) {
                    if matches!(next_ch, '"' | '\'' | '\u{201D}' | '\u{2019}' | ')' | ']') {
                        candidate += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                sent_start = candidate;
                break;
            }
        }
    }
    // Trim leading whitespace after previous sentence terminator.
    while sent_start < hit_start {
        match plain.get(sent_start..).and_then(|s| s.chars().next()) {
            Some(c) if c.is_whitespace() => sent_start += c.len_utf8(),
            _ => break,
        }
    }

    // 2. Scan forward from `hit_end` for end of current sentence.
    let mut sent_end = plain.len();
    if let Some(after) = plain.get(hit_end..) {
        for (rel_idx, ch) in after.char_indices() {
            let abs_idx = hit_end + rel_idx;
            if is_sentence_terminator(plain, abs_idx, ch) {
                let mut candidate = abs_idx + ch.len_utf8();
                while let Some(next_ch) = plain.get(candidate..).and_then(|s| s.chars().next()) {
                    if matches!(next_ch, '"' | '\'' | '\u{201D}' | '\u{2019}' | ')' | ']') {
                        candidate += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                sent_end = candidate;
                break;
            }
        }
    }

    let raw_sentence = plain.get(sent_start..sent_end).unwrap_or(plain);
    let trimmed_right_sentence = raw_sentence.trim_end();
    let rel_start = hit_start.saturating_sub(sent_start);
    let rel_end = hit_end
        .saturating_sub(sent_start)
        .min(trimmed_right_sentence.len());

    let cloze = if rel_start <= rel_end {
        replace_byte_range(trimmed_right_sentence, rel_start, rel_end, "_______")
    } else {
        trimmed_right_sentence.to_string()
    };

    (trimmed_right_sentence.to_string(), cloze)
}

fn replace_byte_range(source: &str, start: usize, end: usize, replacement: &str) -> String {
    let left = source.get(..start).unwrap_or("");
    let right = source.get(end..).unwrap_or("");
    let mut out = String::with_capacity(left.len() + replacement.len() + right.len());
    out.push_str(left);
    out.push_str(replacement);
    out.push_str(right);
    out
}

// ---------------------------------------------------------------------------
// Character-Level Levenshtein Distance & Optimal Diff Alignment
// ---------------------------------------------------------------------------

fn align_chars(expected: &str, actual: &str) -> (usize, Vec<CharDiffCell>) {
    let exp: Vec<char> = expected.chars().collect();
    let act: Vec<char> = actual.chars().collect();
    let n = exp.len();
    let m = act.len();

    let mut dp: Vec<Vec<usize>> = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        if let Some(cell) = row.first_mut() {
            *cell = i;
        }
    }
    if let Some(first_row) = dp.first_mut() {
        for (j, cell) in first_row.iter_mut().enumerate() {
            *cell = j;
        }
    }

    for i in 1..=n {
        for j in 1..=m {
            let cost = if exp.get(i - 1) == act.get(j - 1) {
                0
            } else {
                1
            };
            let del = dp
                .get(i - 1)
                .and_then(|r| r.get(j))
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            let ins = dp
                .get(i)
                .and_then(|r| r.get(j - 1))
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            let sub = dp
                .get(i - 1)
                .and_then(|r| r.get(j - 1))
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(cost);
            if let Some(cell) = dp.get_mut(i).and_then(|r| r.get_mut(j)) {
                *cell = del.min(ins).min(sub);
            }
        }
    }

    let distance = dp
        .get(n)
        .and_then(|r| r.get(m))
        .copied()
        .unwrap_or(n.max(m));

    // Backtrack for clean letter-by-letter diff.
    let mut cells: Vec<CharDiffCell> = Vec::with_capacity(n.max(m));
    let mut i = n;
    let mut j = m;
    while i > 0 || j > 0 {
        let cur = dp.get(i).and_then(|r| r.get(j)).copied().unwrap_or(0);
        if i > 0 && j > 0 {
            let e_ch = exp.get(i - 1).copied();
            let a_ch = act.get(j - 1).copied();
            let diag = dp
                .get(i - 1)
                .and_then(|r| r.get(j - 1))
                .copied()
                .unwrap_or(usize::MAX);
            if e_ch == a_ch && diag == cur {
                cells.push(CharDiffCell {
                    kind: CharDiffKind::Equal,
                    expected: e_ch.map(|c| c.to_string()),
                    actual: a_ch.map(|c| c.to_string()),
                });
                i -= 1;
                j -= 1;
                continue;
            }
            if diag.saturating_add(1) == cur {
                cells.push(CharDiffCell {
                    kind: CharDiffKind::Replace,
                    expected: e_ch.map(|c| c.to_string()),
                    actual: a_ch.map(|c| c.to_string()),
                });
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 {
            let up = dp
                .get(i - 1)
                .and_then(|r| r.get(j))
                .copied()
                .unwrap_or(usize::MAX);
            if up.saturating_add(1) == cur {
                cells.push(CharDiffCell {
                    kind: CharDiffKind::Missing,
                    expected: exp.get(i - 1).map(|c| c.to_string()),
                    actual: None,
                });
                i -= 1;
                continue;
            }
        }
        if j > 0 {
            cells.push(CharDiffCell {
                kind: CharDiffKind::Extra,
                expected: None,
                actual: act.get(j - 1).map(|c| c.to_string()),
            });
            j -= 1;
        } else {
            break;
        }
    }

    cells.reverse();
    (distance, cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_single_words_and_multiword_phrases_with_punctuation_boundaries() {
        let md = "We should ==take advantage of== every ==opportunity==, even when ==risks==! Wait; ==resilience==.";
        let parsed = parse_vocab_passage(md, HighlightSyntax::DoubleEquals, Some("unit_1"))
            .ok()
            .unwrap_or_else(|| unreachable!("valid markdown"));

        assert_eq!(parsed.targets.len(), 4);
        assert_eq!(
            parsed.targets.first().map(|t| t.target_key.as_str()),
            Some("take advantage of")
        );
        assert_eq!(
            parsed.targets.get(1).map(|t| t.target_key.as_str()),
            Some("opportunity")
        );
        assert_eq!(
            parsed.targets.get(2).map(|t| t.target_key.as_str()),
            Some("risks")
        );
        assert_eq!(
            parsed.targets.get(3).map(|t| t.target_key.as_str()),
            Some("resilience")
        );
        assert_eq!(
            parsed.targets.first().map(|t| t.cloze_sentence.as_str()),
            Some("We should _______ every opportunity, even when risks!")
        );
    }

    #[test]
    fn deduplicates_repeated_targets_while_keeping_all_highlight_segments() {
        let md = "The ==glacier== melts. Each ==Glacier== shrinks as the ==glacier== retreats.";
        let parsed = parse_vocab_passage(md, HighlightSyntax::DoubleEquals, None);
        assert!(parsed.is_ok());
        if let Ok(p) = parsed {
            assert_eq!(p.targets.len(), 1);
            assert_eq!(p.targets.first().map(|t| t.occurrence_count), Some(3));
            assert_eq!(
                p.targets.first().map(|t| t.surface.as_str()),
                Some("glacier")
            );
            let highlight_count = p
                .segments
                .iter()
                .filter(|seg| matches!(seg, PassageSegment::Highlight { .. }))
                .count();
            assert_eq!(highlight_count, 3);
        }
    }

    #[test]
    fn handles_utf8_chinese_fullwidth_punctuation_and_emoji_without_panic() {
        let md = "---\ntitle: 测试短文 🌍\nchapter: 01_自然地理\n---\n中文批注（测试）🚀：The ==exacerbated== drought hit hard！再看一个 ==résumé==。";
        let parsed = parse_vocab_passage(md, HighlightSyntax::DoubleEquals, None);
        assert!(parsed.is_ok());
        if let Ok(p) = parsed {
            assert_eq!(p.title, "测试短文 🌍");
            assert_eq!(p.chapter, "01_自然地理");
            assert_eq!(p.targets.len(), 2);
            assert_eq!(
                p.targets.first().map(|t| t.target_key.as_str()),
                Some("exacerbated")
            );
            assert_eq!(
                p.targets.get(1).map(|t| t.target_key.as_str()),
                Some("résumé")
            );
        }
    }

    #[test]
    fn unclosed_delimiter_falls_back_to_plain_text_without_dropping_content() {
        let md = "First ==valid== word, then ==unclosed trailing text stays intact.";
        let parsed = parse_vocab_passage(md, HighlightSyntax::DoubleEquals, None);
        assert!(parsed.is_ok());
        if let Ok(p) = parsed {
            assert_eq!(p.targets.len(), 1);
            let joined: String = p
                .segments
                .iter()
                .map(|seg| match seg {
                    PassageSegment::Text { content } => content.as_str(),
                    PassageSegment::Highlight { surface, .. } => surface.as_str(),
                    _ => "",
                })
                .collect();
            assert!(joined.contains("==unclosed trailing text stays intact."));
        }
    }

    #[test]
    fn returns_asset_md_no_highlights_when_no_targets_exist() {
        let md = "# Plain Essay\n\nNo highlights appear anywhere in this paragraph.";
        let err = parse_vocab_passage(md, HighlightSyntax::DoubleEquals, None);
        assert_eq!(err, Err(VocabParseError::NoHighlights));
        if let Err(e) = err {
            assert_eq!(e.code(), "ASSET_MD_NO_HIGHLIGHTS");
        }
    }

    #[test]
    fn abbreviation_and_decimal_do_not_split_context_sentence() {
        let md =
            "Mr. Smith has ==mitigated== the risk, e.g. in 3.5 hours. Next sentence starts here.";
        let parsed = parse_vocab_passage(md, HighlightSyntax::DoubleEquals, None);
        assert!(parsed.is_ok());
        if let Ok(p) = parsed {
            let target = p.targets.first();
            assert_eq!(
                target.map(|t| t.context_sentence.as_str()),
                Some("Mr. Smith has mitigated the risk, e.g. in 3.5 hours.")
            );
            assert_eq!(
                target.map(|t| t.cloze_sentence.as_str()),
                Some("Mr. Smith has _______ the risk, e.g. in 3.5 hours.")
            );
        }
    }

    #[test]
    fn ielts_chapter_markdown_with_bold_blockquote_and_details_parses_cleanly() {
        let md = "\
# A Journey Across the Living Earth（雅思词汇真经 01\\_自然地理）

> 本文串联了 **01\\_自然地理** 板块全部 **241 个单词**。目标词均已**加粗**。

## Chapter 1: Inside the Living Globe

My mentor Dr. Lin checked the **calendar** and water **displace**ment in 3.5 days.

<details>
<summary>点击展开 Chapter 1 中文对照</summary>

中文对照段落。

</details>";
        let parsed = parse_vocab_passage(md, HighlightSyntax::Auto, Some("01_自然地理"));
        assert!(parsed.is_ok());
        if let Ok(p) = parsed {
            assert_eq!(p.highlight_mode, HighlightSyntax::DoubleAsterisk);
            assert_eq!(p.chapter, "01_自然地理");
            assert_eq!(p.targets.len(), 2);
            assert_eq!(
                p.targets.first().map(|t| t.target_key.as_str()),
                Some("calendar")
            );
            assert_eq!(
                p.targets.get(1).map(|t| t.target_key.as_str()),
                Some("displace")
            );
            assert_eq!(
                p.targets.first().map(|t| t.context_sentence.as_str()),
                Some("My mentor Dr. Lin checked the calendar and water displacement in 3.5 days.")
            );
            assert!(p
                .segments
                .iter()
                .any(|seg| matches!(seg, PassageSegment::TranslationBlock { .. })));
        }
    }

    #[test]
    fn dictation_grading_covers_exact_hints_lemma_minor_typo_and_wrong() {
        // 1. Exact with 0 / 1 / 2 hints + case & whitespace normalization
        let exact0 = grade_dictation("Exacerbated", Some("exacerbate"), "  exacerbated ", 0);
        assert_eq!(exact0.grade, DictationGrade::Exact);
        assert_eq!(exact0.suggested_rating, 3);
        assert!(!exact0.requeue_in_round);

        let exact1 = grade_dictation("Exacerbated", Some("exacerbate"), "exacerbated", 1);
        assert_eq!(exact1.grade, DictationGrade::Exact);
        assert_eq!(exact1.suggested_rating, 2);
        assert!(exact1.requeue_in_round);

        let exact2 = grade_dictation("Exacerbated", Some("exacerbate"), "exacerbated", 2);
        assert_eq!(exact2.grade, DictationGrade::Exact);
        assert_eq!(exact2.suggested_rating, 1);
        assert!(exact2.requeue_in_round);

        // 2. LemmaOnly (0 hints -> 2 Hard; >=1 hints -> 1 Again)
        let lemma0 = grade_dictation("exacerbated", Some("exacerbate"), "exacerbate", 0);
        assert_eq!(lemma0.grade, DictationGrade::LemmaOnly);
        assert_eq!(lemma0.suggested_rating, 2);
        assert!(lemma0.requeue_in_round);

        let lemma1 = grade_dictation("exacerbated", Some("exacerbate"), "exacerbate", 1);
        assert_eq!(lemma1.grade, DictationGrade::LemmaOnly);
        assert_eq!(lemma1.suggested_rating, 1);
        assert!(lemma1.requeue_in_round);

        // 3. MinorTypo: length >= 5 with edit distance == 1 -> MinorTypo
        let typo = grade_dictation("horizon", None, "horizan", 0);
        assert_eq!(typo.grade, DictationGrade::MinorTypo);
        assert_eq!(typo.suggested_rating, 2);
        assert_eq!(typo.edit_distance, 1);
        assert!(typo.requeue_in_round);

        // 4. Short word (length < 5) with edit distance == 1 -> Wrong
        let short_wrong = grade_dictation("core", None, "cora", 0);
        assert_eq!(short_wrong.grade, DictationGrade::Wrong);
        assert_eq!(short_wrong.suggested_rating, 1);
        assert!(short_wrong.requeue_in_round);

        // 5. Empty input -> Wrong
        let empty = grade_dictation("horizon", None, "   ", 0);
        assert_eq!(empty.grade, DictationGrade::Wrong);
        assert_eq!(empty.suggested_rating, 1);
        assert!(empty.requeue_in_round);
        assert_eq!(empty.char_diff.len(), 7);
    }

    #[test]
    fn dictation_batch_selection_splits_new_and_wrong_and_backfills() {
        let mut candidates = Vec::new();
        // 15 unseen new words
        for i in 0..15 {
            candidates.push(DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: i,
            });
        }
        // 10 previously wrong words (higher priority = worse grade)
        for i in 0..10 {
            candidates.push(DictationCandidateMeta {
                is_new: false,
                is_wrong: true,
                error_priority: if i < 4 { 3 } else { 1 },
                sort_order: 100 + i,
            });
        }

        // 20 words, 70% new / 30% review -> 14 new + 6 review
        let batch = select_dictation_batch(&candidates, 20, 70);
        assert_eq!(batch.indices.len(), 20);
        assert_eq!(batch.new_count, 14);
        assert_eq!(batch.review_count, 6);
        assert_eq!(batch.fallback_count, 0);

        // Verify the 4 highest-priority wrong words (indices 15..19) are ALL included
        for must_have in 15..19 {
            assert!(batch.indices.contains(&must_have));
        }

        // Shortfall backfill: ask 10 words at 20% new (wants 8 wrong), only 3 wrong exist
        let small = vec![
            DictationCandidateMeta {
                is_new: false,
                is_wrong: true,
                error_priority: 3,
                sort_order: 0,
            },
            DictationCandidateMeta {
                is_new: false,
                is_wrong: true,
                error_priority: 2,
                sort_order: 1,
            },
            DictationCandidateMeta {
                is_new: false,
                is_wrong: true,
                error_priority: 1,
                sort_order: 2,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 3,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 4,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 5,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 6,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 7,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 8,
            },
            DictationCandidateMeta {
                is_new: true,
                is_wrong: false,
                error_priority: 0,
                sort_order: 9,
            },
        ];
        let backfilled = select_dictation_batch(&small, 10, 20);
        assert_eq!(backfilled.indices.len(), 10);
        assert_eq!(backfilled.review_count, 3);
        assert_eq!(backfilled.new_count, 7);

        // 0% new -> review pool prioritized first
        let review_only = select_dictation_batch(&candidates, 6, 0);
        assert_eq!(review_only.review_count, 6);
        assert_eq!(review_only.new_count, 0);

        // 100% new -> unseen pool only
        let new_only = select_dictation_batch(&candidates, 10, 100);
        assert_eq!(new_only.new_count, 10);
        assert_eq!(new_only.review_count, 0);
    }
}
