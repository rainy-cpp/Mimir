//! Pure Obsidian-compatible Markdown note renderer (Phase 3.3).
//!
//! Renders a read-only reading passage together with independent highlight
//! annotations (`==highlight==`), wrong-answer review callouts, scratchpad
//! notes, and collected vocabulary into a clean Obsidian Markdown file with
//! YAML Properties.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportAnnotation {
    pub paragraph_key: String,
    /// Character offsets (0-based Unicode scalar indices) within that paragraph.
    pub start_offset: usize,
    pub end_offset: usize,
    pub highlight_color: String,
    pub note_md: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportWrongQuestion {
    pub question_label: String,
    pub question_type: String,
    pub prompt_md: String,
    pub user_answer: String,
    pub expected_answer: String,
    pub explanation_md: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportVocabItem {
    pub word: String,
    pub phonetic: String,
    pub meaning: String,
    pub context_sentence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianReadingExportInput {
    pub title: String,
    pub book_title: Option<String>,
    pub unit_label: Option<String>,
    pub date_iso: String,
    pub score_percent: Option<f64>,
    pub estimated_band: Option<f64>,
    pub content_md: String,
    pub annotations: Vec<ExportAnnotation>,
    pub wrong_questions: Vec<ExportWrongQuestion>,
    pub scratchpad_md: Option<String>,
    pub vocab_items: Vec<ExportVocabItem>,
}

fn escape_yaml_str(raw: &str) -> String {
    let cleaned = raw.replace('"', "\\\"").replace(['\r', '\n'], " ");
    format!("\"{cleaned}\"")
}

/// Apply character-offset `==highlight==` markers to a single paragraph safely
/// (merges/clamps out-of-range or overlapping spans so indices never drift).
pub fn apply_paragraph_highlights(paragraph: &str, spans: &[(usize, usize)]) -> String {
    if spans.is_empty() || paragraph.is_empty() {
        return paragraph.to_string();
    }
    let chars: Vec<char> = paragraph.chars().collect();
    let len = chars.len();
    let mut normalized: Vec<(usize, usize)> = spans
        .iter()
        .filter_map(|&(s, e)| {
            let start = s.min(len);
            let end = e.min(len);
            if end > start {
                Some((start, end))
            } else {
                None
            }
        })
        .collect();
    if normalized.is_empty() {
        return paragraph.to_string();
    }
    normalized.sort_by_key(|&(s, e)| (s, e));

    // Merge overlapping intervals so `==` markers never nest awkwardly.
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(normalized.len());
    for (s, e) in normalized {
        match merged.last_mut() {
            Some(prev) if s <= prev.1 => prev.1 = prev.1.max(e),
            _ => merged.push((s, e)),
        }
    }

    let mut out = String::with_capacity(paragraph.len() + merged.len() * 4);
    let mut cursor = 0usize;
    for (s, e) in merged {
        if let Some(before) = chars.get(cursor..s) {
            out.extend(before);
        }
        out.push_str("==");
        if let Some(mid) = chars.get(s..e) {
            out.extend(mid);
        }
        out.push_str("==");
        cursor = e;
    }
    if let Some(tail) = chars.get(cursor..) {
        out.extend(tail);
    }
    out
}

/// Render a complete Obsidian-ready Markdown note.
pub fn render_obsidian_reading_note(input: &ObsidianReadingExportInput) -> String {
    let mut out = String::new();

    // 1. YAML Properties
    out.push_str("---\n");
    out.push_str(&format!("title: {}\n", escape_yaml_str(&input.title)));
    if let Some(book) = &input.book_title {
        out.push_str(&format!("book: {}\n", escape_yaml_str(book)));
    }
    if let Some(unit) = &input.unit_label {
        out.push_str(&format!("unit: {}\n", escape_yaml_str(unit)));
    }
    out.push_str(&format!("date: {}\n", input.date_iso.trim()));
    if let Some(score) = input.score_percent {
        out.push_str(&format!("score_percent: {score:.1}\n"));
    }
    if let Some(band) = input.estimated_band {
        out.push_str(&format!("estimated_band: {band:.1}\n"));
    }
    out.push_str("tags:\n  - ielts\n  - reading\n  - mimir\n---\n\n");
    out.push_str(&format!("# {}\n\n", input.title.trim()));

    // 2. Passage body with independent annotations projected as `==highlight==`.
    out.push_str("## 原文精读\n\n");
    let paragraphs: Vec<&str> = input
        .content_md
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();

    for (idx, para) in paragraphs.iter().enumerate() {
        let p_key = format!("p{idx}");
        let alt_key = format!("P{}", idx + 1);
        let spans: Vec<(usize, usize)> = input
            .annotations
            .iter()
            .filter(|a| a.paragraph_key == p_key || a.paragraph_key.eq_ignore_ascii_case(&alt_key))
            .map(|a| (a.start_offset, a.end_offset))
            .collect();
        let highlighted = apply_paragraph_highlights(para, &spans);
        out.push_str(&highlighted);
        out.push_str("\n\n");
    }

    // 3. Annotation notes callout
    let noted: Vec<&ExportAnnotation> = input
        .annotations
        .iter()
        .filter(|a| !a.note_md.trim().is_empty())
        .collect();
    if !noted.is_empty() {
        out.push_str("> [!note]- 原文批注\n");
        for ann in noted {
            let line = ann.note_md.trim().replace('\n', "\n>   ");
            out.push_str(&format!(
                "> - **{}** (`{}`): {line}\n",
                ann.paragraph_key, ann.highlight_color
            ));
        }
        out.push('\n');
    }

    // 4. Wrong questions review callout
    if !input.wrong_questions.is_empty() {
        out.push_str("> [!failure]- 错题复盘\n");
        for wq in &input.wrong_questions {
            out.push_str(&format!(
                "> - **{}** (`{}`): {}\n",
                wq.question_label,
                wq.question_type,
                wq.prompt_md.trim()
            ));
            out.push_str(&format!(
                ">   - 你的作答：`{}` ｜ 标准答案：`{}`\n",
                wq.user_answer.trim(),
                wq.expected_answer.trim()
            ));
            if let Some(exp) = &wq.explanation_md {
                if !exp.trim().is_empty() {
                    out.push_str(&format!(">   - 解析：{}\n", exp.trim()));
                }
            }
        }
        out.push('\n');
    }

    // 5. Scratchpad notes callout
    if let Some(scratch) = &input.scratchpad_md {
        let trimmed = scratch.trim();
        if !trimmed.is_empty() {
            out.push_str("> [!tip]- 草稿纸笔记\n");
            for line in trimmed.lines() {
                out.push_str(&format!("> {line}\n"));
            }
            out.push('\n');
        }
    }

    // 6. Vocabulary callout
    if !input.vocab_items.is_empty() {
        out.push_str("> [!quote]- 本场生词\n");
        for v in &input.vocab_items {
            let phonetic = if v.phonetic.trim().is_empty() {
                String::new()
            } else {
                format!(" `{}`", v.phonetic.trim())
            };
            out.push_str(&format!(
                "> - **{}**{} — {}\n",
                v.word.trim(),
                phonetic,
                v.meaning.trim()
            ));
            if let Some(ctx) = &v.context_sentence {
                if !ctx.trim().is_empty() {
                    out.push_str(&format!(">   - 例句：{}\n", ctx.trim()));
                }
            }
        }
        out.push('\n');
    }

    out
}

/// Sanitize a title into a safe filename stem for Obsidian Vault export.
pub fn sanitize_export_filename(title: &str) -> String {
    let cleaned: String = title
        .trim()
        .chars()
        .map(|ch| {
            if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['_', '.', ' ']);
    if trimmed.is_empty() {
        "mimir-reading-note".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}
