//! Pure YAML Frontmatter + Markdown book-pack parser (Phase 3.1 + 3.2).
//!
//! Zero filesystem I/O: callers supply relative file paths and UTF-8 file
//! contents (plus an optional media-path existence predicate during dry-run).
//! Any syntax error, missing required field, invalid question-type enum or
//! missing relative media reference returns a structured [`MdParseError`]
//! naming the exact file and field.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Structured validation error for a Markdown book file.
#[derive(Debug, Error, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[error("MD 解析失败（文件 `{file}`，字段 `{field}`）：{message}")]
#[serde(rename_all = "camelCase")]
pub struct MdParseError {
    pub file: String,
    pub field: String,
    pub message: String,
}

impl MdParseError {
    pub fn new(
        file: impl Into<String>,
        field: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            field: field.into(),
            message: message.into(),
        }
    }
}

/// Supported IELTS objective question types (shared by Reading and Listening).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionType {
    Tfng,
    Ynng,
    SingleChoice,
    MultiChoice,
    FillBlank,
    ShortAnswer,
    Matching,
    MapLabel,
}

impl QuestionType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tfng => "tfng",
            Self::Ynng => "ynng",
            Self::SingleChoice => "single_choice",
            Self::MultiChoice => "multi_choice",
            Self::FillBlank => "fill_blank",
            Self::ShortAnswer => "short_answer",
            Self::Matching => "matching",
            Self::MapLabel => "map_label",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tfng" | "true_false_not_given" => Some(Self::Tfng),
            "ynng" | "yes_no_not_given" => Some(Self::Ynng),
            "single_choice" | "mcq" | "multiple_choice_single" => Some(Self::SingleChoice),
            "multi_choice" | "multiple_choice" | "multiple_choice_multi" => Some(Self::MultiChoice),
            "fill_blank" | "gap_fill" | "completion" => Some(Self::FillBlank),
            "short_answer" => Some(Self::ShortAnswer),
            "matching" | "heading_matching" => Some(Self::Matching),
            "map_label" | "diagram_label" => Some(Self::MapLabel),
            _ => None,
        }
    }
}

/// One parsed objective question from a `## Questions` YAML block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedQuestion {
    pub seq_index: usize,
    #[serde(default)]
    pub question_number: Option<i64>,
    pub question_type: QuestionType,
    #[serde(default)]
    pub instruction_md: Option<String>,
    pub prompt_md: String,
    #[serde(default)]
    pub options: Vec<String>,
    /// Accepted equivalent answers (single answer -> 1+ items including alternatives; multi-choice -> required set).
    pub answers: Vec<String>,
    #[serde(default)]
    pub evidence_paragraph: Option<String>,
    #[serde(default)]
    pub explanation_md: Option<String>,
    #[serde(default)]
    pub image_rel_path: Option<String>,
}

/// One utterance in a `## Transcript` block (`[Speaker] text` + optional `[pause: ms]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTurn {
    pub seq_index: usize,
    pub speaker: String,
    pub text: String,
    pub pause_after_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookManifest {
    pub id: Option<String>,
    pub title: String,
    pub description: String,
    pub cover_rel_path: Option<String>,
    #[serde(default)]
    pub source_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningMdSpec {
    pub source_file: String,
    pub unit_label: String,
    pub title: String,
    /// `local_audio_srt` | `tts_transcript` | `raw_audio_auto_asr`
    pub audio_source: String,
    pub audio_rel_path: Option<String>,
    pub srt_rel_path: Option<String>,
    pub transcript: Vec<TranscriptTurn>,
    pub questions: Vec<ParsedQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingMdSpec {
    pub source_file: String,
    pub unit_label: String,
    pub title: String,
    pub time_limit_sec: i64,
    pub content_md: String,
    pub questions: Vec<ParsedQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingMdSpec {
    pub source_file: String,
    pub unit_label: String,
    pub mode: String,
    #[serde(default)]
    pub title: Option<String>,
    pub topic: String,
    pub difficulty: i64,
    pub prompt_cn: String,
    pub reference_en: String,
    #[serde(default)]
    pub notes_md: Option<String>,
    #[serde(default)]
    pub image_rel_path: Option<String>,
    pub example_en: Option<String>,
    pub pattern_hint: Option<String>,
    pub key_vocab: Vec<String>,
}

impl WritingMdSpec {
    pub fn is_exam_task(&self) -> bool {
        matches!(
            self.mode.as_str(),
            "academic_task1" | "general_task1" | "task2"
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingMdSpec {
    pub source_file: String,
    pub unit_label: String,
    pub part: String,
    pub topic: String,
    pub cue_card: Option<String>,
    pub questions: Vec<String>,
    #[serde(default)]
    pub part1_questions: Vec<String>,
    #[serde(default)]
    pub part3_questions: Vec<String>,
}

/// Split a Markdown file into `(yaml_frontmatter, markdown_body)`.
pub fn split_frontmatter<'a>(file: &str, raw: &'a str) -> Result<(&'a str, &'a str), MdParseError> {
    let trimmed = raw.trim_start_matches('\u{feff}');
    let rest = trimmed
        .strip_prefix("---\r\n")
        .or_else(|| trimmed.strip_prefix("---\n"))
        .ok_or_else(|| {
            MdParseError::new(
                file,
                "frontmatter",
                "缺少以 `---` 开头的 YAML Frontmatter 头部",
            )
        })?;

    if let Some(pos) = rest.find("\n---") {
        let yaml = &rest[..pos];
        let after_marker = &rest[pos + 4..];
        let body = after_marker
            .strip_prefix("\r\n")
            .or_else(|| after_marker.strip_prefix('\n'))
            .unwrap_or(after_marker);
        Ok((yaml, body.trim()))
    } else {
        Err(MdParseError::new(
            file,
            "frontmatter",
            "YAML Frontmatter 缺少闭合的 `---` 分隔线",
        ))
    }
}

fn parse_yaml<T: for<'de> Deserialize<'de>>(
    file: &str,
    field: &str,
    yaml: &str,
) -> Result<T, MdParseError> {
    serde_yaml_ng::from_str(yaml)
        .map_err(|err| MdParseError::new(file, field, format!("YAML 语法错误：{err}")))
}

fn require_non_empty(file: &str, field: &str, val: &str) -> Result<String, MdParseError> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(MdParseError::new(file, field, "必填字段不能为空"));
    }
    Ok(trimmed.to_string())
}

/// Parse `book.md`.
pub fn parse_book_manifest(
    file: &str,
    raw: &str,
    asset_exists: impl Fn(&str) -> bool,
) -> Result<BookManifest, MdParseError> {
    #[derive(Deserialize)]
    struct BookFront {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        cover: Option<String>,
        #[serde(default)]
        source_type: Option<String>,
    }

    let (yaml, body) = split_frontmatter(file, raw)?;
    let fm: BookFront = parse_yaml(file, "frontmatter", yaml)?;
    let title = require_non_empty(file, "title", &fm.title)?;
    let description = if fm.description.trim().is_empty() {
        body.to_string()
    } else {
        fm.description.trim().to_string()
    };
    let cover_rel_path = fm
        .cover
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());
    if let Some(cover) = &cover_rel_path {
        if !asset_exists(cover) {
            return Err(MdParseError::new(
                file,
                "cover",
                format!("找不到封面图片相对路径 `{cover}`"),
            ));
        }
    }
    Ok(BookManifest {
        id: fm
            .id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        title,
        description,
        cover_rel_path,
        source_type: fm
            .source_type
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    })
}

/// Extract the body of a `## <Heading>` section from Markdown text.
pub fn extract_h2_section<'a>(body: &'a str, heading: &str) -> Option<&'a str> {
    let target = heading.trim().to_ascii_lowercase();
    let mut start_byte: Option<usize> = None;
    let mut cursor = 0usize;

    for line in body.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("## ") {
            if let Some(s) = start_byte {
                return Some(body[s..cursor].trim());
            }
            if rest.trim().to_ascii_lowercase() == target {
                start_byte = Some(cursor + line.len());
            }
        }
        cursor += line.len();
    }
    start_byte.map(|s| body[s..].trim())
}

fn strip_yaml_fence(block: &str) -> &str {
    let trimmed = block.trim();
    if let Some(after) = trimmed
        .strip_prefix("```yaml")
        .or_else(|| trimmed.strip_prefix("```yml"))
        .or_else(|| trimmed.strip_prefix("```"))
    {
        if let Some(end) = after.rfind("```") {
            return after[..end].trim();
        }
    }
    trimmed
}

#[derive(Deserialize)]
#[serde(untagged)]
enum AnswerField {
    Single(String),
    List(Vec<String>),
}

#[derive(Deserialize)]
struct RawQuestionYaml {
    #[serde(default)]
    id: Option<i64>,
    #[serde(rename = "type", default)]
    question_type: String,
    #[serde(default)]
    instruction: Option<String>,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    options: Vec<String>,
    answer: Option<AnswerField>,
    #[serde(default)]
    answers: Option<Vec<String>>,
    #[serde(default)]
    alternatives: Vec<String>,
    #[serde(default)]
    evidence_paragraph: Option<String>,
    #[serde(default)]
    explanation: Option<String>,
    #[serde(default)]
    image: Option<String>,
}

/// Parse a `## Questions` YAML block into validated [`ParsedQuestion`] items.
pub fn parse_questions_yaml(
    file: &str,
    yaml_block: &str,
    asset_exists: &dyn Fn(&str) -> bool,
) -> Result<Vec<ParsedQuestion>, MdParseError> {
    let cleaned = strip_yaml_fence(yaml_block);
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let raw_items: Vec<RawQuestionYaml> = parse_yaml(file, "questions", cleaned)?;
    let mut out = Vec::with_capacity(raw_items.len());
    for (idx, item) in raw_items.into_iter().enumerate() {
        let field_prefix = format!("questions[{idx}]");
        let Some(qtype) = QuestionType::parse(&item.question_type) else {
            return Err(MdParseError::new(
                file,
                format!("{field_prefix}.type"),
                format!("非法题型枚举 `{}`", item.question_type),
            ));
        };
        let prompt_md = require_non_empty(file, &format!("{field_prefix}.prompt"), &item.prompt)?;
        let mut answers: Vec<String> = match (item.answers, item.answer) {
            (Some(list), _) => list,
            (None, Some(AnswerField::List(list))) => list,
            (None, Some(AnswerField::Single(single))) => vec![single],
            (None, None) => Vec::new(),
        }
        .into_iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
        if qtype != QuestionType::MultiChoice {
            for alt in item.alternatives {
                let trimmed = alt.trim().to_string();
                if !trimmed.is_empty() && !answers.iter().any(|a| a.eq_ignore_ascii_case(&trimmed))
                {
                    answers.push(trimmed);
                }
            }
        }
        if answers.is_empty() {
            return Err(MdParseError::new(
                file,
                format!("{field_prefix}.answer"),
                "题目缺少标准答案",
            ));
        }
        let image_rel_path = item
            .image
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
        if let Some(img) = &image_rel_path {
            if !asset_exists(img) {
                return Err(MdParseError::new(
                    file,
                    format!("{field_prefix}.image"),
                    format!("找不到题目配图相对路径 `{img}`"),
                ));
            }
        }
        out.push(ParsedQuestion {
            seq_index: idx,
            question_number: item.id,
            question_type: qtype,
            instruction_md: item
                .instruction
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            prompt_md,
            options: item.options,
            answers,
            evidence_paragraph: item
                .evidence_paragraph
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            explanation_md: item
                .explanation
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            image_rel_path,
        });
    }
    Ok(out)
}

/// Parse a `## Transcript` section supporting `[Speaker]` prefixes and
/// `[pause: 800]` (milliseconds) directives.
pub fn parse_transcript_turns(section: &str) -> Vec<TranscriptTurn> {
    let mut turns: Vec<TranscriptTurn> = Vec::new();
    let mut current_speaker = "Narrator".to_string();

    for raw_line in section.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut pause_after_ms = 400u32;

        // Extract optional leading `[Speaker]` (excluding `[pause: ...]`).
        if let Some(rest) = line.strip_prefix('[') {
            if let Some(close) = rest.find(']') {
                let tag = rest[..close].trim();
                let lower = tag.to_ascii_lowercase();
                if !lower.starts_with("pause:") && !tag.is_empty() {
                    current_speaker = tag.to_string();
                    line = rest[close + 1..].trim();
                    if let Some(after_colon) = line.strip_prefix(':') {
                        line = after_colon.trim();
                    }
                }
            }
        }

        // Extract optional `[pause: <ms>]` tag (standalone or trailing).
        if let Some(pos) = line.to_ascii_lowercase().find("[pause:") {
            let after = &line[pos + 7..];
            if let Some(close) = after.find(']') {
                let num_str = after[..close].trim().trim_end_matches("ms").trim();
                if let Ok(ms) = num_str.parse::<u32>() {
                    pause_after_ms = ms.min(10_000);
                }
                let before = line[..pos].trim();
                let tail = after[close + 1..].trim();
                if before.is_empty() && tail.is_empty() {
                    if let Some(last) = turns.last_mut() {
                        last.pause_after_ms = pause_after_ms;
                    }
                    continue;
                }
                let merged = if tail.is_empty() {
                    before.to_string()
                } else {
                    format!("{before} {tail}").trim().to_string()
                };
                if !merged.is_empty() {
                    let seq_index = turns.len();
                    turns.push(TranscriptTurn {
                        seq_index,
                        speaker: current_speaker.clone(),
                        text: merged,
                        pause_after_ms,
                    });
                }
                continue;
            }
        }

        if !line.is_empty() {
            let seq_index = turns.len();
            turns.push(TranscriptTurn {
                seq_index,
                speaker: current_speaker.clone(),
                text: line.to_string(),
                pause_after_ms,
            });
        }
    }

    turns
}

/// Parse one `listening/*.md` file.
pub fn parse_listening_md(
    file: &str,
    raw: &str,
    asset_exists: impl Fn(&str) -> bool,
) -> Result<ListeningMdSpec, MdParseError> {
    #[derive(Deserialize)]
    struct ListeningFront {
        #[serde(default)]
        unit: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        audio_source: Option<String>,
        #[serde(default)]
        audio: Option<String>,
        #[serde(default, alias = "subtitle")]
        srt: Option<String>,
    }

    let (yaml, body) = split_frontmatter(file, raw)?;
    let fm: ListeningFront = parse_yaml(file, "frontmatter", yaml)?;
    let title = require_non_empty(file, "title", &fm.title)?;
    let unit_label = if fm.unit.trim().is_empty() {
        "Unit 1".to_string()
    } else {
        fm.unit.trim().to_string()
    };

    let audio_rel_path = fm
        .audio
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let srt_rel_path = fm
        .srt
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let transcript = extract_h2_section(body, "Transcript")
        .map(parse_transcript_turns)
        .unwrap_or_default();
    let questions = match extract_h2_section(body, "Questions") {
        Some(section) => parse_questions_yaml(file, section, &asset_exists)?,
        None => Vec::new(),
    };

    let audio_source = fm
        .audio_source
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if audio_rel_path.is_some() && srt_rel_path.is_some() {
                "local_audio_srt".to_string()
            } else if !transcript.is_empty() {
                "tts_transcript".to_string()
            } else {
                "raw_audio_auto_asr".to_string()
            }
        });

    match audio_source.as_str() {
        "local_audio_srt" => {
            let audio = audio_rel_path.as_deref().ok_or_else(|| {
                MdParseError::new(file, "audio", "local_audio_srt 模式必须提供 audio 相对路径")
            })?;
            let srt = srt_rel_path.as_deref().ok_or_else(|| {
                MdParseError::new(file, "srt", "local_audio_srt 模式必须提供 srt 相对路径")
            })?;
            if !asset_exists(audio) {
                return Err(MdParseError::new(
                    file,
                    "audio",
                    format!("找不到音频相对路径 `{audio}`"),
                ));
            }
            if !asset_exists(srt) {
                return Err(MdParseError::new(
                    file,
                    "srt",
                    format!("找不到字幕相对路径 `{srt}`"),
                ));
            }
        }
        "tts_transcript" => {
            if transcript.is_empty() {
                return Err(MdParseError::new(
                    file,
                    "Transcript",
                    "tts_transcript 模式必须提供非空的 `## Transcript` 原文段落",
                ));
            }
        }
        "raw_audio_auto_asr" => {
            let audio = audio_rel_path.as_deref().ok_or_else(|| {
                MdParseError::new(
                    file,
                    "audio",
                    "raw_audio_auto_asr 模式必须提供 audio 相对路径",
                )
            })?;
            if !asset_exists(audio) {
                return Err(MdParseError::new(
                    file,
                    "audio",
                    format!("找不到音频相对路径 `{audio}`"),
                ));
            }
        }
        other => {
            return Err(MdParseError::new(
                file,
                "audio_source",
                format!("不支持的 audio_source `{other}`"),
            ));
        }
    }

    Ok(ListeningMdSpec {
        source_file: file.to_string(),
        unit_label,
        title,
        audio_source,
        audio_rel_path,
        srt_rel_path,
        transcript,
        questions,
    })
}

/// Parse one `reading/*.md` file.
pub fn parse_reading_md(
    file: &str,
    raw: &str,
    asset_exists: impl Fn(&str) -> bool,
) -> Result<ReadingMdSpec, MdParseError> {
    #[derive(Deserialize)]
    struct ReadingFront {
        #[serde(default)]
        unit: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        time_limit_sec: Option<i64>,
    }

    let (yaml, body) = split_frontmatter(file, raw)?;
    let fm: ReadingFront = parse_yaml(file, "frontmatter", yaml)?;
    let title = require_non_empty(file, "title", &fm.title)?;
    let unit_label = if fm.unit.trim().is_empty() {
        "Passage 1".to_string()
    } else {
        fm.unit.trim().to_string()
    };

    let content_md = extract_h2_section(body, "Passage")
        .or_else(|| {
            // If there is no `## Passage`, take everything before `## Questions`.
            body.find("## Questions")
                .map(|idx| body[..idx].trim())
                .or(Some(body.trim()))
        })
        .unwrap_or("")
        .to_string();
    if content_md.trim().is_empty() {
        return Err(MdParseError::new(file, "Passage", "阅读文章正文不能为空"));
    }

    let questions = match extract_h2_section(body, "Questions") {
        Some(section) => parse_questions_yaml(file, section, &asset_exists)?,
        None => Vec::new(),
    };

    Ok(ReadingMdSpec {
        source_file: file.to_string(),
        unit_label,
        title,
        time_limit_sec: fm.time_limit_sec.unwrap_or(1200).clamp(60, 7200),
        content_md,
        questions,
    })
}

fn extract_first_md_image(md: &str) -> Option<String> {
    let mut rest = md;
    while let Some(idx) = rest.find("![") {
        let after_bang = &rest[idx + 2..];
        if let Some(close_bracket) = after_bang.find("](") {
            let after_paren = &after_bang[close_bracket + 2..];
            if let Some(close_paren) = after_paren.find(')') {
                let raw = after_paren[..close_paren].trim();
                let clean = raw
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches(['<', '>']);
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
        rest = after_bang;
    }
    None
}

/// Parse one `writing/*.md` file without checking external asset paths.
pub fn parse_writing_md(file: &str, raw: &str) -> Result<WritingMdSpec, MdParseError> {
    parse_writing_md_with_assets(file, raw, |_| true)
}

/// Parse one `writing/*.md` file (supports both sentence drills and IELTS exam tasks).
pub fn parse_writing_md_with_assets(
    file: &str,
    raw: &str,
    asset_exists: impl Fn(&str) -> bool,
) -> Result<WritingMdSpec, MdParseError> {
    #[derive(Deserialize)]
    struct WritingFront {
        #[serde(default)]
        unit: String,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        task_type: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        topic: String,
        #[serde(default)]
        difficulty: Option<i64>,
        #[serde(default)]
        prompt_cn: String,
        #[serde(default)]
        reference_en: String,
        #[serde(default)]
        example_en: Option<String>,
        #[serde(default)]
        pattern_hint: Option<String>,
        #[serde(default)]
        image: Option<String>,
        #[serde(default)]
        key_vocab: Vec<String>,
    }

    let (yaml, body) = split_frontmatter(file, raw)?;
    let fm: WritingFront = parse_yaml(file, "frontmatter", yaml)?;

    let raw_mode = fm
        .task_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fm.mode.trim());
    let mode = match raw_mode.to_ascii_lowercase().as_str() {
        "" | "imitation" => "imitation".to_string(),
        "topic_drill" => "topic_drill".to_string(),
        "academic_task1" | "task1" | "task_1" => "academic_task1".to_string(),
        "general_task1" => "general_task1".to_string(),
        "task2" | "task_2" | "academic_task2" => "task2".to_string(),
        other => {
            return Err(MdParseError::new(
                file,
                "mode",
                format!(
                    "不支持的写作模式 `{other}`（仅允许 imitation / topic_drill / academic_task1 / general_task1 / task2）"
                ),
            ));
        }
    };
    let is_exam_task = matches!(mode.as_str(), "academic_task1" | "general_task1" | "task2");

    let prompt_cn = if !fm.prompt_cn.trim().is_empty() {
        fm.prompt_cn.trim().to_string()
    } else if let Some(p) = extract_h2_section(body, "Prompt").filter(|s| !s.is_empty()) {
        p.to_string()
    } else {
        return Err(MdParseError::new(
            file,
            "prompt_cn",
            "缺少写作题目 Prompt / prompt_cn",
        ));
    };

    let reference_en = if !fm.reference_en.trim().is_empty() {
        fm.reference_en.trim().to_string()
    } else if let Some(r) = extract_h2_section(body, "Reference").filter(|s| !s.is_empty()) {
        r.to_string()
    } else if let Some(s) = extract_h2_section(body, "Sample").filter(|s| !s.is_empty()) {
        s.to_string()
    } else if is_exam_task {
        String::new()
    } else {
        return Err(MdParseError::new(
            file,
            "reference_en",
            "缺少英文参考范句 reference_en",
        ));
    };

    let notes_md = extract_h2_section(body, "Notes")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let image_rel_path = fm
        .image
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| extract_first_md_image(&prompt_cn));
    if let Some(img) = &image_rel_path {
        if !asset_exists(img) {
            return Err(MdParseError::new(
                file,
                "image",
                format!("找不到写作图表相对路径 `{img}`"),
            ));
        }
    }

    let title = fm
        .title
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(WritingMdSpec {
        source_file: file.to_string(),
        unit_label: if fm.unit.trim().is_empty() {
            "Task 1".to_string()
        } else {
            fm.unit.trim().to_string()
        },
        mode,
        title: title.clone(),
        topic: if !fm.topic.trim().is_empty() {
            fm.topic.trim().to_string()
        } else if let Some(t) = title {
            t
        } else {
            "general".to_string()
        },
        difficulty: fm.difficulty.unwrap_or(2).clamp(1, 3),
        prompt_cn,
        reference_en,
        notes_md,
        image_rel_path,
        example_en: fm.example_en.filter(|s| !s.trim().is_empty()),
        pattern_hint: fm.pattern_hint.filter(|s| !s.trim().is_empty()),
        key_vocab: fm.key_vocab,
    })
}

fn parse_bullet_lines(section: &str) -> Vec<String> {
    section
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches(['-', '*', ' '])
                .trim()
                .to_string()
        })
        .filter(|l| !l.is_empty())
        .collect()
}

/// Parse one `speaking/*.md` file (supports both single-part and full Test Part 1/2/3 files).
pub fn parse_speaking_md(file: &str, raw: &str) -> Result<SpeakingMdSpec, MdParseError> {
    #[derive(Deserialize)]
    struct SpeakingFront {
        #[serde(default)]
        unit: String,
        #[serde(default)]
        part: String,
        #[serde(default, alias = "title")]
        topic: String,
        #[serde(default)]
        cue_card: Option<String>,
        #[serde(default)]
        questions: Vec<String>,
    }

    let (yaml, body) = split_frontmatter(file, raw)?;
    let fm: SpeakingFront = parse_yaml(file, "frontmatter", yaml)?;
    let topic = require_non_empty(file, "topic", &fm.topic)?;

    let part1_questions = extract_h2_section(body, "Part 1")
        .map(parse_bullet_lines)
        .unwrap_or_default();
    let part2_body = extract_h2_section(body, "Part 2")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let part3_questions = extract_h2_section(body, "Part 3")
        .map(parse_bullet_lines)
        .unwrap_or_default();
    let has_multi_part =
        !part1_questions.is_empty() || part2_body.is_some() || !part3_questions.is_empty();

    let part = match fm.part.trim().to_ascii_lowercase().as_str() {
        "" if has_multi_part => "full_test".to_string(),
        "" | "part1" | "ielts_part1" => "ielts_part1".to_string(),
        "part2" | "ielts_part2" => "ielts_part2".to_string(),
        "part3" | "ielts_part3" => "ielts_part3".to_string(),
        "free_talk" => "free_talk".to_string(),
        "full_test" => "full_test".to_string(),
        other => {
            return Err(MdParseError::new(
                file,
                "part",
                format!("不支持的口语 Part `{other}`"),
            ));
        }
    };
    let cue_card = fm
        .cue_card
        .filter(|s| !s.trim().is_empty())
        .or_else(|| extract_h2_section(body, "Cue Card").map(str::to_string))
        .or(part2_body);

    let questions = if !fm.questions.is_empty() {
        fm.questions
    } else if let Some(sec) = extract_h2_section(body, "Questions") {
        parse_bullet_lines(sec)
    } else {
        let mut combined = part1_questions.clone();
        combined.extend(part3_questions.iter().cloned());
        combined
    };

    Ok(SpeakingMdSpec {
        source_file: file.to_string(),
        unit_label: if fm.unit.trim().is_empty() {
            "Part 1".to_string()
        } else {
            fm.unit.trim().to_string()
        },
        part,
        topic,
        cue_card,
        questions,
        part1_questions,
        part3_questions,
    })
}
