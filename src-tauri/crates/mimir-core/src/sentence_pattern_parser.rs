//! Pure functional parser for IELTS sentence pattern Markdown handbooks
//! (e.g. `ielts_sentence_patterns.md` with 100 Listening / Speaking / Writing items).
//!
//! Compile-time boundary guarantee:
//! - Zero filesystem I/O
//! - Zero SQLite / database access
//! - Zero Tauri runtime dependency
//! - Zero `unwrap()`, `expect()`, `panic!()`, or bare indexing/slicing

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One parsed sentence pattern practice item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSentencePattern {
    pub seq_no: u32,
    /// Top-level category (`听力` / `口语` / `作文`, or cleaned `##` heading).
    pub category: String,
    /// Sub-category / scenario (`###` heading cleaned of leading numbering and trailing range).
    pub sub_category: String,
    /// Skeleton inside backticks (e.g. `Not only + 助动词 + S + V1, but S + also + V2.`).
    pub pattern_en: String,
    /// Chinese explanation inside parentheses after the backticks.
    pub pattern_zh: String,
    /// Example sentence with outer italics `*...*` stripped.
    pub example_en: String,
    /// Chinese imitation prompt.
    pub prompt_zh: String,
    /// Reference English answer.
    pub answer_en: String,
}

/// Non-fatal warning emitted when an entry is missing a required field or malformed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternParseWarning {
    pub line: usize,
    pub message: String,
}

/// Output of parsing one sentence-pattern Markdown file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedPatternHandbook {
    pub items: Vec<ParsedSentencePattern>,
    pub warnings: Vec<PatternParseWarning>,
}

/// Pure parsing errors.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PatternParseError {
    #[error("ASSET_PATTERN_MD_EMPTY: 未在文件中解析出任何有效句式条目，请检查 Markdown 格式")]
    Empty,
}

impl PatternParseError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty => "ASSET_PATTERN_MD_EMPTY",
        }
    }
}

struct DraftEntry {
    header_line: usize,
    seq_no: u32,
    category: String,
    sub_category: String,
    pattern_en: String,
    pattern_zh: String,
    example_en: String,
    prompt_zh: String,
    answer_en: String,
}

impl DraftEntry {
    fn finalize(
        self,
        items: &mut Vec<ParsedSentencePattern>,
        warnings: &mut Vec<PatternParseWarning>,
    ) {
        let prompt = self.prompt_zh.trim();
        let answer = self.answer_en.trim();
        if prompt.is_empty() || answer.is_empty() {
            let missing = match (prompt.is_empty(), answer.is_empty()) {
                (true, true) => "练习和答案",
                (true, false) => "练习",
                (false, true) => "答案",
                (false, false) => "",
            };
            warnings.push(PatternParseWarning {
                line: self.header_line,
                message: format!("第 {:03} 条缺少{missing}，已跳过", self.seq_no),
            });
            return;
        }
        items.push(ParsedSentencePattern {
            seq_no: self.seq_no,
            category: self.category,
            sub_category: self.sub_category,
            pattern_en: self.pattern_en.trim().to_string(),
            pattern_zh: self.pattern_zh.trim().to_string(),
            example_en: strip_outer_italics(self.example_en.trim()),
            prompt_zh: prompt.to_string(),
            answer_en: answer.to_string(),
        });
    }
}

/// Parse an `ielts_sentence_patterns.md` handbook into structured items and warnings.
pub fn parse_sentence_patterns_md(
    raw_md: &str,
) -> Result<ParsedPatternHandbook, PatternParseError> {
    let normalized = raw_md.replace("\r\n", "\n").replace('\r', "\n");
    let mut current_category = String::from("综合");
    let mut current_sub_category = String::new();
    let mut current_entry: Option<DraftEntry> = None;
    let mut items: Vec<ParsedSentencePattern> = Vec::new();
    let mut warnings: Vec<PatternParseWarning> = Vec::new();

    for (idx, line) in normalized.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();

        if trimmed.is_empty() {
            continue;
        }

        // Top-level category (`## ...`)
        if let Some(rest) = strip_exact_heading(trimmed, 2) {
            if let Some(draft) = current_entry.take() {
                draft.finalize(&mut items, &mut warnings);
            }
            let cleaned = clean_category_heading(rest);
            if !cleaned.is_empty() {
                current_category = cleaned;
            }
            current_sub_category.clear();
            continue;
        }

        // Scenario / sub-category (`### ...`)
        if let Some(rest) = strip_exact_heading(trimmed, 3) {
            if let Some(draft) = current_entry.take() {
                draft.finalize(&mut items, &mut warnings);
            }
            current_sub_category = clean_sub_category_heading(rest);
            continue;
        }

        // Single sentence entry (`#### 001. \`pattern\`（中文说明）`)
        if let Some(rest) = strip_exact_heading(trimmed, 4) {
            if let Some(draft) = current_entry.take() {
                draft.finalize(&mut items, &mut warnings);
            }
            match parse_entry_header(rest, items.len() as u32 + 1) {
                Some((seq_no, pattern_en, pattern_zh)) => {
                    current_entry = Some(DraftEntry {
                        header_line: line_no,
                        seq_no,
                        category: current_category.clone(),
                        sub_category: current_sub_category.clone(),
                        pattern_en,
                        pattern_zh,
                        example_en: String::new(),
                        prompt_zh: String::new(),
                        answer_en: String::new(),
                    });
                }
                None => {
                    warnings.push(PatternParseWarning {
                        line: line_no,
                        message: "无法识别句式标题格式，已跳过".to_string(),
                    });
                }
            }
            continue;
        }

        // Field bullet lines inside an active entry (`- **例句**：...` / `* **练习**: ...`)
        if let Some(draft) = current_entry.as_mut() {
            if let Some((label, value)) = parse_bullet_field(trimmed) {
                match label {
                    "例句" | "example" => draft.example_en = value.to_string(),
                    "练习" | "题目" | "prompt" => draft.prompt_zh = value.to_string(),
                    "答案" | "参考答案" | "answer" => draft.answer_en = value.to_string(),
                    _ => {}
                }
            }
        }
    }

    if let Some(draft) = current_entry.take() {
        draft.finalize(&mut items, &mut warnings);
    }

    if items.is_empty() {
        return Err(PatternParseError::Empty);
    }

    Ok(ParsedPatternHandbook { items, warnings })
}

/// Match an ATX heading with the exact number of leading `#` characters followed by whitespace.
fn strip_exact_heading(trimmed: &str, level: usize) -> Option<&str> {
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch == '#' {
            count += 1;
        } else {
            break;
        }
    }
    if count != level {
        return None;
    }
    let after = trimmed.get(level..)?;
    let rest = after
        .strip_prefix(' ')
        .or_else(|| after.strip_prefix('\t'))?;
    let cleaned = rest.trim().trim_end_matches('#').trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Clean `## 一、雅思听力高频句式（001–025）` -> `听力`.
fn clean_category_heading(raw: &str) -> String {
    let without_range = strip_trailing_paren_range(raw.trim());
    let without_prefix = strip_chinese_section_prefix(without_range.trim());
    let trimmed = without_prefix.trim();

    if trimmed.contains("听力") {
        return "听力".to_string();
    }
    if trimmed.contains("口语") {
        return "口语".to_string();
    }
    if trimmed.contains("作文") || trimmed.contains("写作") {
        return "作文".to_string();
    }

    trimmed
        .trim_start_matches("雅思")
        .trim_end_matches("高频句式")
        .trim_end_matches("句式")
        .trim()
        .to_string()
}

/// Clean `### 1.1 Part 1–2：生活场景、预订、修正与提示（001–010）` -> `Part 1–2：生活场景、预订、修正与提示`.
fn clean_sub_category_heading(raw: &str) -> String {
    let without_range = strip_trailing_paren_range(raw.trim());
    let without_num = strip_decimal_prefix(without_range.trim());
    without_num.trim().to_string()
}

fn strip_chinese_section_prefix(text: &str) -> &str {
    for sep in ['、', '.', '．', ':'] {
        if let Some(pos) = text.find(sep) {
            let prefix = text.get(..pos).unwrap_or("").trim();
            if !prefix.is_empty()
                && prefix.chars().count() <= 3
                && prefix
                    .chars()
                    .all(|c| matches!(c, '一'..='十' | '0'..='9' | '百'))
            {
                let start = pos.saturating_add(sep.len_utf8());
                return text.get(start..).unwrap_or(text).trim();
            }
        }
    }
    text
}

fn strip_decimal_prefix(text: &str) -> &str {
    let mut seen_digit = false;
    for (idx, ch) in text.char_indices() {
        if ch.is_ascii_digit() {
            seen_digit = true;
        } else if ch == '.' && seen_digit {
            continue;
        } else if (ch == ' ' || ch == '\t') && seen_digit {
            let end = idx + ch.len_utf8();
            return text.get(end..).unwrap_or(text).trim();
        } else {
            break;
        }
    }
    text
}

/// Strip trailing `（001–025）` or `(001-025)` style ranges safely using UTF-8 boundaries.
fn strip_trailing_paren_range(text: &str) -> &str {
    for (open, close) in [('（', '）'), ('(', ')')] {
        if let Some(without_close) = text.strip_suffix(close) {
            if let Some(open_pos) = without_close.rfind(open) {
                let inner_start = open_pos.saturating_add(open.len_utf8());
                let inner = without_close.get(inner_start..).unwrap_or("").trim();
                let looks_like_range = !inner.is_empty()
                    && inner.chars().any(|c| c.is_ascii_digit())
                    && inner.chars().all(|c| {
                        c.is_ascii_digit() || matches!(c, '-' | '–' | '—' | '~' | ' ' | '至')
                    });
                if looks_like_range {
                    return text.get(..open_pos).unwrap_or(text).trim();
                }
            }
        }
    }
    text
}

/// Parse `001. \`pattern_en\`（pattern_zh）` into `(seq_no, pattern_en, pattern_zh)`.
fn parse_entry_header(rest: &str, fallback_seq: u32) -> Option<(u32, String, String)> {
    let trimmed = rest.trim();
    // Parse leading digits + optional dot/space
    let mut num_end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() {
            num_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    let (seq_no, after_num) = if num_end > 0 {
        let num_str = trimmed.get(..num_end).unwrap_or("");
        let parsed = num_str.parse::<u32>().unwrap_or(fallback_seq);
        let tail = trimmed
            .get(num_end..)
            .unwrap_or("")
            .trim_start_matches(['.', '．', '、', ' ', '\t']);
        (parsed, tail)
    } else {
        (fallback_seq, trimmed)
    };

    // Extract backtick-wrapped English skeleton
    let (pattern_en, after_pattern) = if let Some(after_open) = after_num.strip_prefix('`') {
        if let Some(close_idx) = after_open.find('`') {
            let pat = after_open.get(..close_idx).unwrap_or("").trim().to_string();
            let tail = after_open.get(close_idx + 1..).unwrap_or("").trim();
            (pat, tail)
        } else {
            (after_open.trim().to_string(), "")
        }
    } else if let Some(paren_pos) = after_num.find('（').or_else(|| after_num.find('(')) {
        let pat = after_num.get(..paren_pos).unwrap_or("").trim().to_string();
        let tail = after_num.get(paren_pos..).unwrap_or("").trim();
        (pat, tail)
    } else {
        (after_num.trim().to_string(), "")
    };

    if pattern_en.is_empty() {
        return None;
    }

    let pattern_zh = extract_outer_paren_content(after_pattern);
    Some((seq_no, pattern_en, pattern_zh))
}

fn extract_outer_paren_content(text: &str) -> String {
    let trimmed = text.trim();
    for (open, close) in [('（', '）'), ('(', ')')] {
        if let Some(inner) = trimmed
            .strip_prefix(open)
            .and_then(|s| s.strip_suffix(close))
        {
            return inner.trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Parse `- **例句**：...` or `* **练习**: ...` into `(label, value)`.
fn parse_bullet_field(trimmed: &str) -> Option<(&str, &str)> {
    let after_bullet = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))?;
    let body = after_bullet.trim();

    // Unwrap optional bold label `**例句**`
    let (label, tail) = if let Some(after_bold) = body.strip_prefix("**") {
        let close = after_bold.find("**")?;
        let lbl = after_bold.get(..close)?.trim();
        let rest = after_bold.get(close + 2..)?.trim_start();
        (lbl, rest)
    } else {
        let sep_pos = body.find('：').or_else(|| body.find(':'))?;
        let lbl = body.get(..sep_pos)?.trim();
        let rest = body.get(sep_pos..)?.trim_start();
        (lbl, rest)
    };

    let value = tail
        .strip_prefix('：')
        .or_else(|| tail.strip_prefix(':'))?
        .trim();

    Some((label, value))
}

/// Strip matching outer italics markers (`*...*` or `_..._`).
fn strip_outer_italics(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(inner) = trimmed.strip_prefix('*').and_then(|s| s.strip_suffix('*')) {
        if !inner.starts_with('*') && !inner.ends_with('*') {
            return inner.trim().to_string();
        }
    }
    if let Some(inner) = trimmed.strip_prefix('_').and_then(|s| s.strip_suffix('_')) {
        if !inner.starts_with('_') && !inner.ends_with('_') {
            return inner.trim().to_string();
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_100_group_handbook_accurately() {
        let raw = include_str!("../../../resources/ielts_sentence_patterns.md");
        let parsed = match parse_sentence_patterns_md(raw) {
            Ok(p) => p,
            Err(err) => panic!("expected real handbook to parse cleanly: {err}"),
        };

        assert_eq!(parsed.items.len(), 100, "expected 100 patterns");
        assert!(
            parsed.warnings.is_empty(),
            "expected zero warnings, got {:?}",
            parsed.warnings
        );

        let listening = parsed.items.iter().filter(|i| i.category == "听力").count();
        let speaking = parsed.items.iter().filter(|i| i.category == "口语").count();
        let writing = parsed.items.iter().filter(|i| i.category == "作文").count();
        assert_eq!(listening, 25);
        assert_eq!(speaking, 35);
        assert_eq!(writing, 40);

        let first = parsed.items.first();
        assert_eq!(first.map(|i| i.seq_no), Some(1));
        assert_eq!(
            first.map(|i| i.sub_category.as_str()),
            Some("Part 1–2：生活场景、预订、修正与提示")
        );
        assert!(
            first.is_some_and(|i| !i.example_en.starts_with('*') && !i.example_en.ends_with('*'))
        );

        let last = parsed.items.last();
        assert_eq!(last.map(|i| i.seq_no), Some(100));
        assert_eq!(
            last.map(|i| i.sub_category.as_str()),
            Some("小作文图表、占比、对比与流程")
        );
        assert!(last.is_some_and(|i| !i.answer_en.is_empty()));
    }

    #[test]
    fn handles_mixed_colons_missing_fields_and_empty_md() {
        let empty = parse_sentence_patterns_md("# Only a title\n\nSome prose.");
        assert_eq!(
            empty.err().map(|e| e.code()),
            Some("ASSET_PATTERN_MD_EMPTY")
        );

        let mixed = r#"
## 二、雅思口语（001–002）
### 2.1 日常交流（001–002）
#### 001. `I like + N.`（我喜欢……）
* **例句**: *I like green tea.*
- **练习**: 我喜欢在清晨散步。
* **答案**：I like walking in the morning.

#### 002. `Missing answer.`（缺答案测试）
- **练习**：这一条缺少答案应该跳过。
"#;
        let parsed = match parse_sentence_patterns_md(mixed) {
            Ok(p) => p,
            Err(err) => panic!("expected valid partial parse: {err}"),
        };
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(
            parsed.items.first().map(|i| i.example_en.as_str()),
            Some("I like green tea.")
        );
    }

    #[test]
    fn handles_utf8_punctuation_safely() {
        let md = r#"
## 雅思作文（001–001）
### 教育与成长
#### 001. `Not only + V, but S + also + V.`（不仅……而且……；句首倒装）
- **例句**：*Not only does reading broaden minds, but it also builds empathy.*
- **练习**：阅读不仅能开阔眼界，还能培养同理心。
- **答案**：Not only does reading broaden our horizons, but it also cultivates empathy.
"#;
        let parsed = match parse_sentence_patterns_md(md) {
            Ok(p) => p,
            Err(err) => panic!("unexpected parse error: {err}"),
        };
        assert_eq!(parsed.items.len(), 1);
        assert!(parsed
            .items
            .first()
            .is_some_and(|i| i.pattern_zh.contains("句首倒装")));
    }
}
