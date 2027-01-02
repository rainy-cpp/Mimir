//! Writing-training orchestration (v1.3): AI essay/sentence grading, material
//! import (JSON/CSV), AI topic-drill generation and the writing mistake notebook.
//!
//! Flow: `commands -> this service -> llm client/prompts + local GEC + repos`.
//! All LLM calls go through [`crate::services::llm`] so transport errors,
//! JSON cleaning and API-key redaction live in one place. Persistence is
//! delegated to `db::repo_writing` / `db::repo_llm` / `db::repo_fsrs`.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use rusqlite::params;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::core::file_parser::count_words;
use crate::core::local_gec::check_local_gec_text;
use crate::db::repo_fsrs::find_card_by_word;
use crate::db::repo_llm::find_default_profile;
use crate::db::repo_writing::{get_material, insert_submission_atomic, upsert_material};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{
    EssayAiFeedback, LlmProfile, LocalGecResult, NewWritingWeakness, SentenceAiFeedback,
    WritingMaterial, WritingSubmissionRecord,
};
use crate::services::llm::{
    build_drill_messages, build_essay_messages, build_sentence_messages, chat_completion,
    clean_json_array, parse_essay_feedback, parse_sentence_feedback, ChatMessage,
};
use crate::services::review_service::normalize_card_word;

/// Maximum accepted essay length (characters) at the service boundary.
pub const MAX_ESSAY_CHARS: usize = 20_000;
/// Error code/message used everywhere an LLM call is attempted without a
/// configured default profile.
pub const AI_NOT_CONFIGURED_CODE: &str = "AI_NOT_CONFIGURED";
/// Stable user-facing guidance when no default LLM profile exists.
pub const AI_NOT_CONFIGURED_MESSAGE: &str =
    "还没有配置 AI 教练，请到 设置 → AI 教练 添加 OpenAI 兼容配置";
/// Default title for an untitled essay submission.
pub const DEFAULT_ESSAY_TITLE: &str = "未命名短文";

const LLM_TEMPERATURE: f32 = 0.3;
const MAX_WEAKNESS_LABEL_CHARS: usize = 120;
const MAX_WEAKNESSES_PER_SUBMISSION: usize = 100;
const MAX_SUBMISSION_TITLE_CHARS: usize = 300;
const MAX_SOURCE_FILE_NAME_CHARS: usize = 255;
const MAX_MATERIAL_ID_CHARS: usize = 128;
const MAX_TOPIC_CHARS: usize = 64;
const MAX_PROMPT_CN_CHARS: usize = 4_000;
const MAX_REFERENCE_EN_CHARS: usize = 8_000;
const MAX_EXAMPLE_PATTERN_CHARS: usize = 4_000;
const MAX_KEY_VOCAB_ITEMS: usize = 32;
const MAX_KEY_VOCAB_ITEM_CHARS: usize = 100;
const MAX_SENTENCE_TITLE_PROMPT_CHARS: usize = 30;
const MAX_IMPORT_FILE_BYTES: u64 = 10 * 1024 * 1024;

const ALLOWED_WRITING_ERROR_TYPES: [&str; 5] = [
    "writing_weakness",
    "spelling_error",
    "grammar_form_error",
    "missing",
    "extra",
];

fn ai_not_configured() -> AppError {
    AppError::coded(AI_NOT_CONFIGURED_CODE, AI_NOT_CONFIGURED_MESSAGE)
}

fn require_default_profile(db: &Database) -> AppResult<LlmProfile> {
    db.with_read(find_default_profile)?
        .ok_or_else(ai_not_configured)
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        // Caller decides how to mark truncation; here we simply drop the tail.
        while out.ends_with(char::is_whitespace) {
            out.pop();
        }
    }
    out
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Run the local (offline) GEC pre-check. A failure is logged and degraded to
/// an empty issue list with a clear engine name so it never blocks grading.
fn run_local_gec(text: &str) -> LocalGecResult {
    match check_local_gec_text(text) {
        Ok(result) => result,
        Err(err) => {
            log::warn!("本地 GEC 预检失败，已降级为空结果（不阻塞 AI 批改）：{err}");
            LocalGecResult {
                engine_name: "local-gec-unavailable".to_string(),
                word_count: count_words(text),
                issues: Vec::new(),
            }
        }
    }
}

fn local_gec_json(result: &LocalGecResult) -> String {
    serde_json::to_string(result).unwrap_or_else(|err| {
        log::warn!("本地 GEC 结果序列化失败，已降级为空对象：{err}");
        "{}".to_string()
    })
}

/// Collect weakness tags deterministically: trim, collapse whitespace, cap at
/// 120 chars, drop empties and de-duplicate per (category, label).
fn push_weakness(
    out: &mut Vec<NewWritingWeakness>,
    seen: &mut HashSet<(String, String)>,
    category: &str,
    label: &str,
) {
    if out.len() >= MAX_WEAKNESSES_PER_SUBMISSION {
        return;
    }
    let cleaned = truncate_chars(&collapse_whitespace(label), MAX_WEAKNESS_LABEL_CHARS);
    if cleaned.is_empty() {
        return;
    }
    let key = (category.to_string(), cleaned.clone());
    if seen.insert(key) {
        out.push(NewWritingWeakness {
            category: category.to_string(),
            label: cleaned,
        });
    }
}

fn normalize_optional_name(raw: Option<&str>, max_chars: usize) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| truncate_chars(value, max_chars))
}

fn default_essay_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        DEFAULT_ESSAY_TITLE.to_string()
    } else {
        truncate_chars(trimmed, MAX_SUBMISSION_TITLE_CHARS)
    }
}

/// AI-grade a free essay: local GEC pre-check → LLM four-dimension grading →
/// tolerant JSON parse → atomic persistence of submission + weakness tags.
///
/// - Validates non-empty content up to [`MAX_ESSAY_CHARS`] characters; an empty
///   title falls back to [`DEFAULT_ESSAY_TITLE`]; `source_file` (optional) is
///   stored as `source_file_name` (trimmed/capped at 255 chars).
/// - Requires a default LLM profile; otherwise `AI_NOT_CONFIGURED`.
/// - Weaknesses persisted: `recurring_weaknesses.words` (category `word`),
///   `recurring_weaknesses.patterns` (category `pattern`) and local-GEC
///   `spelling` issues' `originalText` (category `word`), de-duplicated,
///   trimmed and ≤120 chars each.
/// - The submission and all weakness tags are written atomically by
///   `insert_submission_atomic` (single transaction). On any LLM/parse error
///   nothing is persisted.
pub async fn grade_essay(
    db: &Database,
    title: &str,
    content: &str,
    source_file: Option<&str>,
    now_ms: i64,
) -> AppResult<EssayAiFeedback> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::validation("短文正文不能为空"));
    }
    if content.chars().count() > MAX_ESSAY_CHARS {
        return Err(AppError::validation(format!(
            "短文正文过长（最多 {MAX_ESSAY_CHARS} 个字符）"
        )));
    }
    let profile = require_default_profile(db)?;
    let title = default_essay_title(title);
    let source_file_name = normalize_optional_name(source_file, MAX_SOURCE_FILE_NAME_CHARS);

    let gec = run_local_gec(content);
    let gec_json = local_gec_json(&gec);

    let messages: Vec<ChatMessage> = build_essay_messages(&profile, &title, content);
    let raw = chat_completion(&profile, &messages, LLM_TEMPERATURE).await?;
    let feedback = parse_essay_feedback(&raw)?;

    let mut weaknesses: Vec<NewWritingWeakness> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for word in &feedback.recurring_weaknesses.words {
        push_weakness(&mut weaknesses, &mut seen, "word", word);
    }
    for pattern in &feedback.recurring_weaknesses.patterns {
        push_weakness(&mut weaknesses, &mut seen, "pattern", pattern);
    }
    for issue in &gec.issues {
        if issue.issue_type.eq_ignore_ascii_case("spelling") {
            push_weakness(&mut weaknesses, &mut seen, "word", &issue.original_text);
        }
    }

    let feedback_json = serde_json::to_string(&feedback)?;
    let record = WritingSubmissionRecord {
        id: format!("wsub_{}", Uuid::new_v4().simple()),
        submission_type: "essay".to_string(),
        material_id: None,
        title: Some(title),
        source_file_name,
        content: content.to_string(),
        word_count: count_words(content) as i64,
        local_gec_json: Some(gec_json),
        ai_feedback_json: Some(feedback_json),
        overall_band: Some(feedback.overall_band),
        created_at: now_ms,
    };
    let submission_id = record.id.clone();
    let weakness_count = weaknesses.len();
    db.with_conn(|conn| insert_submission_atomic(conn, &record, &weaknesses))?;
    log::info!(
        "短文 AI 批改已落库：submission={submission_id} band={} weaknesses={weakness_count} words={}",
        feedback.overall_band,
        record.word_count
    );
    Ok(feedback)
}

/// AI-coach one practice sentence: load material → local GEC → LLM sentence
/// review → tolerant parse → atomic persistence of submission + weaknesses.
///
/// Weaknesses persisted: local-GEC spelling issues as `word`, local-GEC
/// grammar issues as `pattern` (label = originalText or message), and a
/// non-empty `pattern_tip` as `pattern`; all trimmed/de-duplicated/≤120 chars.
pub async fn grade_sentence(
    db: &Database,
    material_id: &str,
    user_text: &str,
    now_ms: i64,
) -> AppResult<SentenceAiFeedback> {
    let material = db
        .with_read(|conn| get_material(conn, material_id))?
        .ok_or_else(|| AppError::not_found(format!("写作素材 `{}` 不存在", material_id.trim())))?;
    let user_text = user_text.trim();
    if user_text.is_empty() {
        return Err(AppError::validation("请先写下你的英文句子"));
    }
    let profile = require_default_profile(db)?;

    let gec = run_local_gec(user_text);
    let gec_json = local_gec_json(&gec);
    let messages = build_sentence_messages(&profile, &material, user_text);
    let raw = chat_completion(&profile, &messages, LLM_TEMPERATURE).await?;
    let feedback = parse_sentence_feedback(&raw)?;

    let mut weaknesses: Vec<NewWritingWeakness> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for issue in &gec.issues {
        let issue_type = issue.issue_type.trim().to_ascii_lowercase();
        if issue_type == "spelling" {
            push_weakness(&mut weaknesses, &mut seen, "word", &issue.original_text);
        } else if issue_type == "grammar" {
            let label = if issue.original_text.trim().is_empty() {
                issue.message.as_str()
            } else {
                issue.original_text.as_str()
            };
            push_weakness(&mut weaknesses, &mut seen, "pattern", label);
        }
    }
    if !feedback.pattern_tip.trim().is_empty() {
        push_weakness(&mut weaknesses, &mut seen, "pattern", &feedback.pattern_tip);
    }

    let prompt_excerpt = truncate_chars(
        &collapse_whitespace(&material.prompt_cn),
        MAX_SENTENCE_TITLE_PROMPT_CHARS,
    );
    let feedback_json = serde_json::to_string(&feedback)?;
    let record = WritingSubmissionRecord {
        id: format!("wsub_{}", Uuid::new_v4().simple()),
        submission_type: "sentence".to_string(),
        material_id: Some(material.id.clone()),
        title: Some(format!("单句练习 · {prompt_excerpt}")),
        source_file_name: None,
        content: user_text.to_string(),
        word_count: count_words(user_text) as i64,
        local_gec_json: Some(gec_json),
        ai_feedback_json: Some(feedback_json),
        overall_band: Some(feedback.band),
        created_at: now_ms,
    };
    let submission_id = record.id.clone();
    let weakness_count = weaknesses.len();
    db.with_conn(|conn| insert_submission_atomic(conn, &record, &weaknesses))?;
    log::info!(
        "单句 AI 点评已落库：submission={submission_id} band={} weaknesses={weakness_count} material={}",
        feedback.band,
        material.id
    );
    Ok(feedback)
}

// ---------------------------------------------------------------------------
// Material parsing (import + AI drills)
// ---------------------------------------------------------------------------

fn first_string<'a>(map: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(value) = map.get(*key) {
            if let Some(text) = value.as_str() {
                return Some(text);
            }
        }
    }
    None
}

fn first_optional_string(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    first_string(map, keys)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn parse_difficulty(map: &Map<String, Value>, default: i64) -> Result<i64, String> {
    let Some(value) = map.get("difficulty") else {
        return Ok(default);
    };
    let parsed: Option<f64> = match value {
        Value::Null => return Ok(default),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(default);
            }
            trimmed.parse::<f64>().ok()
        }
        _ => None,
    };
    let Some(value) = parsed.filter(|value| value.is_finite()) else {
        return Err("difficulty 必须是 1-3 的数字".to_string());
    };
    Ok((value.round() as i64).clamp(1, 3))
}

fn parse_key_vocab_string(raw: &str) -> Result<Vec<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let raw_items: Vec<String> = if trimmed.starts_with('[') {
        let parsed: Value = serde_json::from_str(trimmed)
            .map_err(|_| "keyVocab 字符串不是合法的 JSON 数组".to_string())?;
        let Some(items) = parsed.as_array() else {
            return Err("keyVocab 字符串不是合法的 JSON 数组".to_string());
        };
        let mut out = Vec::new();
        for item in items {
            match item {
                Value::String(text) => out.push(text.trim().to_string()),
                Value::Number(number) => out.push(number.to_string()),
                _ => return Err("keyVocab 数组只能包含字符串".to_string()),
            }
        }
        out
    } else {
        trimmed
            .split(['|', ';', ','])
            .map(|item| item.trim().to_string())
            .collect()
    };
    Ok(raw_items
        .into_iter()
        .filter(|item| !item.is_empty())
        .collect())
}

fn parse_key_vocab_field(value: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            out.push(trimmed.to_string());
                        }
                    }
                    Value::Number(number) => out.push(number.to_string()),
                    _ => return Err("keyVocab 数组只能包含字符串".to_string()),
                }
            }
            Ok(out)
        }
        Value::String(text) => parse_key_vocab_string(text),
        _ => Err("keyVocab 必须是字符串数组或 `|`/`;` 分隔的字符串".to_string()),
    }
}

struct MaterialBuildOptions<'a> {
    fallback_id: String,
    allow_given_id: bool,
    fixed_mode: Option<&'a str>,
    default_difficulty: i64,
    default_topic: &'a str,
    fixed_topic: Option<&'a str>,
}

/// Build one `WritingMaterial` from a JSON object. Field names accept both the
/// camelCase TS contract (`promptCn`, `referenceEn`, `exampleEn`, `patternHint`,
/// `keyVocab`) and snake_case aliases (`prompt_cn`, `reference_en`, …).
/// Missing/blank ids use `options.fallback_id`.
fn build_material(
    map: &Map<String, Value>,
    options: &MaterialBuildOptions<'_>,
) -> Result<WritingMaterial, String> {
    let mut id = options.fallback_id.clone();
    if options.allow_given_id {
        if let Some(raw_id) = first_string(map, &["id"]) {
            let trimmed = raw_id.trim();
            if !trimmed.is_empty() {
                if trimmed.chars().count() > MAX_MATERIAL_ID_CHARS {
                    return Err(format!(
                        "素材 id 过长（最多 {MAX_MATERIAL_ID_CHARS} 个字符）"
                    ));
                }
                id = trimmed.to_string();
            }
        }
    }

    let mode = match options.fixed_mode {
        Some(mode) => mode.to_string(),
        None => {
            let raw = first_string(map, &["mode"])
                .map(str::trim)
                .unwrap_or_default();
            match raw.to_ascii_lowercase().as_str() {
                "imitation" => "imitation".to_string(),
                "topic_drill" => "topic_drill".to_string(),
                "" => return Err("缺少 mode（必须是 imitation 或 topic_drill）".to_string()),
                other => {
                    return Err(format!(
                        "mode `{other}` 非法（仅支持 imitation / topic_drill）"
                    ))
                }
            }
        }
    };

    let topic = match options.fixed_topic {
        Some(topic) => topic.to_string(),
        None => {
            let raw = first_string(map, &["topic"])
                .map(str::trim)
                .unwrap_or_default();
            if raw.is_empty() {
                options.default_topic.to_string()
            } else {
                raw.to_string()
            }
        }
    };
    if topic.chars().count() > MAX_TOPIC_CHARS {
        return Err(format!("题材 topic 过长（最多 {MAX_TOPIC_CHARS} 个字符）"));
    }

    let difficulty = parse_difficulty(map, options.default_difficulty)?;
    let prompt_cn = first_string(map, &["prompt_cn", "promptCn"])
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "缺少 promptCn（中文题干不能为空）".to_string())?
        .to_string();
    let reference_en = first_string(map, &["reference_en", "referenceEn"])
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "缺少 referenceEn（参考英文不能为空）".to_string())?
        .to_string();
    let example_en = first_optional_string(map, &["example_en", "exampleEn"]);
    let pattern_hint = first_optional_string(map, &["pattern_hint", "patternHint"]);
    let key_vocab = parse_key_vocab_field(map.get("key_vocab").or_else(|| map.get("keyVocab")))?;

    Ok(WritingMaterial {
        id,
        mode,
        topic,
        difficulty,
        example_en,
        pattern_hint,
        prompt_cn,
        key_vocab,
        reference_en,
    })
}

/// Trim generated material text into repository limits so a verbose model can
/// never make the whole generation fail validation.
fn clamp_generated_material(material: &mut WritingMaterial) {
    material.prompt_cn = truncate_chars(material.prompt_cn.trim(), MAX_PROMPT_CN_CHARS);
    material.reference_en = truncate_chars(material.reference_en.trim(), MAX_REFERENCE_EN_CHARS);
    material.example_en = material
        .example_en
        .take()
        .map(|value| truncate_chars(value.trim(), MAX_EXAMPLE_PATTERN_CHARS))
        .filter(|value| !value.is_empty());
    material.pattern_hint = material
        .pattern_hint
        .take()
        .map(|value| truncate_chars(value.trim(), MAX_EXAMPLE_PATTERN_CHARS))
        .filter(|value| !value.is_empty());
    let mut seen = HashSet::new();
    material.key_vocab = material
        .key_vocab
        .iter()
        .map(|word| truncate_chars(word.trim(), MAX_KEY_VOCAB_ITEM_CHARS))
        .filter(|word| !word.is_empty() && seen.insert(word.clone()))
        .take(MAX_KEY_VOCAB_ITEMS)
        .collect();
    material.topic = truncate_chars(material.topic.trim(), MAX_TOPIC_CHARS);
    material.difficulty = material.difficulty.clamp(1, 3);
    material.id = truncate_chars(material.id.trim(), MAX_MATERIAL_ID_CHARS);
}

// ---------------------------------------------------------------------------
// AI topic drills
// ---------------------------------------------------------------------------

fn load_listening_weak_words(db: &Database) -> AppResult<Vec<String>> {
    db.with_read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT word FROM fsrs_cards
              WHERE module_type = 'listening' AND TRIM(word) <> ''
              ORDER BY lapses DESC, reps DESC, word ASC
              LIMIT 8",
        )?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Ask the configured LLM for `count` single-sentence imitation add-on drills
/// and import them into the material library as `mode = imitation` (v1.4.0:
/// the old 题材进阶 tab was replaced by guided letters; `/drill` now enriches
/// the 单句仿写 pool so generated drills remain reachable in the UI).
///
/// - `topic` is trimmed; blank falls back to `general`; max 64 chars.
/// - `count` is clamped into `1..=5`. The model is asked for exactly `count`
///   items; extra items are ignored and fewer items are accepted as long as at
///   least one valid drill is returned.
/// - Listening weak words (from `fsrs_cards`, top 8 by lapses/reps) are injected
///   into the prompt to personalise the drills.
/// - Every item is parsed (snake_case or camelCase keys; see
///   `build_drill_messages`), validated `prompt_cn`/`example_en`/
///   `reference_en`/`pattern_hint`/`key_vocab` non-empty, clamped to repository
///   limits and written atomically. Any malformed item fails the whole
///   generation without writing partial rows.
/// - Requires a default LLM profile (`AI_NOT_CONFIGURED` otherwise).
pub async fn generate_drills(
    db: &Database,
    topic: &str,
    count: usize,
    now_ms: i64,
) -> AppResult<Vec<WritingMaterial>> {
    let topic = match topic.trim() {
        "" => "general",
        value => value,
    };
    if topic.chars().count() > MAX_TOPIC_CHARS {
        return Err(AppError::validation(format!(
            "题材 topic 过长（最多 {MAX_TOPIC_CHARS} 个字符）"
        )));
    }
    let count = count.clamp(1, 5);
    let profile = require_default_profile(db)?;
    let weak_words = load_listening_weak_words(db)?;
    let messages = build_drill_messages(topic, count, &weak_words);
    let raw = chat_completion(&profile, &messages, LLM_TEMPERATURE).await?;
    let items = clean_json_array(&raw)?;
    if items.is_empty() {
        return Err(AppError::coded(
            "LLM_BAD_JSON",
            "AI 没有返回任何练笔题（JSON 数组为空）",
        ));
    }

    let mut materials: Vec<WritingMaterial> = Vec::new();
    for (index, item) in items.iter().take(count).enumerate() {
        let Some(map) = item.as_object() else {
            return Err(AppError::coded(
                "LLM_BAD_JSON",
                format!(
                    "AI 生成的练笔题格式不正确：第 {} 题不是 JSON 对象",
                    index + 1
                ),
            ));
        };
        let options = MaterialBuildOptions {
            fallback_id: format!("wmat_gen_{}", Uuid::new_v4().simple()),
            allow_given_id: false,
            fixed_mode: Some("imitation"),
            default_difficulty: 2,
            default_topic: topic,
            fixed_topic: Some(topic),
        };
        let mut material = build_material(map, &options).map_err(|message| {
            AppError::coded(
                "LLM_BAD_JSON",
                format!(
                    "AI 生成的练笔题格式不正确（第 {} 题）：{message}",
                    index + 1
                ),
            )
        })?;
        clamp_generated_material(&mut material);
        if material.example_en.is_none() {
            return Err(AppError::coded(
                "LLM_BAD_JSON",
                format!(
                    "AI 生成的单句仿写题缺少关键句 example_en（第 {} 题）",
                    index + 1
                ),
            ));
        }
        if material.pattern_hint.is_none() {
            return Err(AppError::coded(
                "LLM_BAD_JSON",
                format!(
                    "AI 生成的单句仿写题缺少句型提示 pattern_hint（第 {} 题）",
                    index + 1
                ),
            ));
        }
        if material.key_vocab.is_empty() {
            return Err(AppError::coded(
                "LLM_BAD_JSON",
                format!(
                    "AI 生成的单句仿写题缺少关键词 key_vocab（第 {} 题）",
                    index + 1
                ),
            ));
        }
        materials.push(material);
    }
    if materials.is_empty() {
        return Err(AppError::coded("LLM_BAD_JSON", "AI 返回的练笔题数量为 0"));
    }

    let count_written = materials.len();
    db.transaction(|tx| {
        for material in &materials {
            upsert_material(tx, material, now_ms)?;
        }
        Ok(())
    })?;
    log::info!(
        "AI 单句仿写加练已落库：topic={topic} requested={count} imported={count_written} weak_words={}",
        weak_words.len()
    );
    Ok(materials)
}

// ---------------------------------------------------------------------------
// Material import (JSON / CSV)
// ---------------------------------------------------------------------------

struct ImportedRow {
    location: String,
    material: WritingMaterial,
}

fn import_material_from_value(value: &Value) -> Result<WritingMaterial, String> {
    let Some(map) = value.as_object() else {
        return Err("每条素材必须是 JSON 对象".to_string());
    };
    let options = MaterialBuildOptions {
        fallback_id: format!("wmat_imp_{}", Uuid::new_v4().simple()),
        allow_given_id: true,
        fixed_mode: None,
        default_difficulty: 1,
        default_topic: "general",
        fixed_topic: None,
    };
    build_material(map, &options)
}

fn parse_import_json(text: &str) -> AppResult<Vec<ImportedRow>> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| AppError::validation(format!("素材 JSON 解析失败：{err}")))?;
    let Some(items) = value.as_array() else {
        return Err(AppError::validation(
            "素材 JSON 必须是数组（例如 [{\"mode\":\"topic_drill\", …}]）",
        ));
    };
    if items.is_empty() {
        return Err(AppError::validation("素材文件为空，没有可导入的素材"));
    }
    let mut rows = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let material = import_material_from_value(item).map_err(|message| {
            AppError::validation(format!("第 {} 条素材无效：{message}", index + 1))
        })?;
        rows.push(ImportedRow {
            location: format!("第 {} 条素材", index + 1),
            material,
        });
    }
    Ok(rows)
}

fn normalize_csv_header(raw: &str) -> String {
    raw.trim_start_matches('\u{feff}')
        .trim()
        .chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' ' | '\t'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn canonical_csv_field(header: &str) -> Option<&'static str> {
    match normalize_csv_header(header).as_str() {
        "id" => Some("id"),
        "mode" => Some("mode"),
        "topic" => Some("topic"),
        "difficulty" => Some("difficulty"),
        "exampleen" | "example" => Some("example_en"),
        "patternhint" | "pattern" => Some("pattern_hint"),
        "promptcn" | "prompt" => Some("prompt_cn"),
        "keyvocab" | "vocab" => Some("key_vocab"),
        "referenceen" | "reference" => Some("reference_en"),
        _ => None,
    }
}

fn parse_import_csv(text: &str) -> AppResult<Vec<ImportedRow>> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|err| AppError::validation(format!("素材 CSV 表头解析失败：{err}")))?
        .clone();
    if headers.is_empty() {
        return Err(AppError::validation("素材 CSV 文件为空，缺少表头"));
    }
    let columns: Vec<Option<&'static str>> = headers.iter().map(canonical_csv_field).collect();
    let has_column = |field: &str| columns.iter().flatten().any(|value| *value == field);
    let mut missing = Vec::new();
    for required in ["mode", "prompt_cn", "reference_en"] {
        if !has_column(required) {
            missing.push(required);
        }
    }
    if !missing.is_empty() {
        return Err(AppError::validation(format!(
            "素材 CSV 表头缺少必要列：{}（表头应为 mode,topic,difficulty,example_en,pattern_hint,prompt_cn,key_vocab,reference_en，id 可选）",
            missing.join(", ")
        )));
    }

    let mut rows = Vec::new();
    for (record_index, record) in reader.records().enumerate() {
        let record = record.map_err(|err| {
            let line = err
                .position()
                .map(|position| position.line())
                .unwrap_or((record_index + 2) as u64);
            AppError::validation(format!("CSV 第 {line} 行格式错误：{err}"))
        })?;
        let line = record
            .position()
            .map(|position| position.line())
            .unwrap_or((record_index + 2) as u64);
        let mut map = Map::new();
        for (column_index, field) in columns.iter().enumerate() {
            let Some(field) = field else { continue };
            let value = record.get(column_index).unwrap_or("").trim();
            if !value.is_empty() {
                map.insert((*field).to_string(), Value::String(value.to_string()));
            }
        }
        if map.is_empty() {
            continue; // blank line
        }
        let material = build_material(
            &map,
            &MaterialBuildOptions {
                fallback_id: format!("wmat_imp_{}", Uuid::new_v4().simple()),
                allow_given_id: true,
                fixed_mode: None,
                default_difficulty: 1,
                default_topic: "general",
                fixed_topic: None,
            },
        )
        .map_err(|message| AppError::validation(format!("CSV 第 {line} 行素材无效：{message}")))?;
        rows.push(ImportedRow {
            location: format!("CSV 第 {line} 行"),
            material,
        });
    }
    if rows.is_empty() {
        return Err(AppError::validation("素材文件为空，没有可导入的素材"));
    }
    Ok(rows)
}

/// Import writing materials from a `.json` or `.csv` file and return the number
/// of rows imported.
///
/// - JSON: top-level array; each object accepts camelCase or snake_case keys
///   (`promptCn`/`prompt_cn`, `referenceEn`/`reference_en`, `exampleEn`/
///   `example_en`, `patternHint`/`pattern_hint`, `keyVocab`/`key_vocab`).
///   `mode` is required (`imitation` or `topic_drill`); `topic` defaults to
///   `general`; `difficulty` defaults to 1 (clamped 1..=3); `id` is optional
///   (blank → `wmat_imp_<uuid>`); `keyVocab` may be an array or a `|`/`;`/
///   `,`-separated string.
/// - CSV: UTF-8 with a header row (camelCase headers are tolerated); expected
///   columns `mode,topic,difficulty,example_en,pattern_hint,prompt_cn,key_vocab,
///   reference_en` (plus optional `id`); `key_vocab` accepts `|`/`;` separated
///   values or a JSON array string; empty lines are skipped; errors name the
///   line number.
/// - All valid rows are upserted in one transaction; any invalid row rejects
///   the whole file (nothing imported) with a row-numbered `VALIDATION_ERROR`.
///   Missing/unreadable files surface `IO_ERROR`; unsupported extensions,
///   empty files and malformed formats are `VALIDATION_ERROR`.
pub fn import_writing_materials(db: &Database, file_path: &str, now_ms: i64) -> AppResult<usize> {
    let trimmed_path = file_path.trim();
    if trimmed_path.is_empty() {
        return Err(AppError::validation("请选择要导入的素材文件"));
    }
    let path = Path::new(trimmed_path);
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(extension.as_str(), "json" | "csv") {
        return Err(AppError::validation(format!(
            "不支持的素材文件格式 `{}`（仅支持 .json / .csv）",
            if extension.is_empty() {
                "无扩展名"
            } else {
                extension.as_str()
            }
        )));
    }
    if let Ok(metadata) = fs::metadata(path) {
        if metadata.is_dir() {
            return Err(AppError::validation(format!(
                "请选择素材文件而不是文件夹：{}",
                path.display()
            )));
        }
        if metadata.len() > MAX_IMPORT_FILE_BYTES {
            return Err(AppError::validation(format!(
                "素材文件过大（最多 {} MB）",
                MAX_IMPORT_FILE_BYTES / (1024 * 1024)
            )));
        }
    }
    let raw = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::InvalidData => {
            return Err(AppError::validation(
                "素材文件不是有效的 UTF-8 文本，请另存为 UTF-8 后重试",
            ));
        }
        Err(err) => return Err(AppError::Io(err)),
    };
    let text = raw.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err(AppError::validation("素材文件为空，没有可导入的素材"));
    }
    let rows = if extension == "json" {
        parse_import_json(text)?
    } else {
        parse_import_csv(text)?
    };
    let imported = rows.len();
    db.transaction(|tx| {
        for row in &rows {
            upsert_material(tx, &row.material, now_ms).map_err(|err| match err {
                AppError::Validation(message) => {
                    AppError::validation(format!("{}：{message}", row.location))
                }
                other => other,
            })?;
        }
        Ok(())
    })?;
    log::info!(
        "写作素材导入完成：file={} format={} imported={imported}",
        path.display(),
        extension
    );
    Ok(imported)
}

// ---------------------------------------------------------------------------
// Writing mistake notebook
// ---------------------------------------------------------------------------

/// Normalize and add a writing mistake (word/pattern) to the shared FSRS queue
/// under `module_type = 'writing'` (no sentence context). Returns the card id.
///
/// - Word normalization matches the listening notebook: trim, lowercase,
///   straighten curly apostrophes, strip surrounding punctuation while keeping
///   internal apostrophes; empty / >100 chars → `VALIDATION_ERROR`.
/// - `error_type` blank defaults to `writing_weakness`; allowed values are
///   `writing_weakness`, `spelling_error`, `grammar_form_error`, `missing`,
///   `extra`.
/// - Deterministic id `card_w_` + first 24 hex chars of
///   `sha256("writing|" + normalized_word)`.
/// - Idempotent: if a `writing` card with the same normalized word already
///   exists (whatever its id), the existing card — and its scheduling state,
///   context and error type — is preserved and its id is returned. Listening
///   cards are never touched (same word may exist in both modules).
/// - New cards are inserted directly into `fsrs_cards` with `due_at = now_ms`
///   (immediately due, New state) and no context sentence.
pub fn add_writing_mistake(
    db: &Database,
    word: &str,
    error_type: &str,
    now_ms: i64,
) -> AppResult<String> {
    let word = normalize_card_word(word)?;
    let raw_error_type = error_type.trim();
    let error_type = if raw_error_type.is_empty() {
        "writing_weakness"
    } else {
        raw_error_type
    };
    if !ALLOWED_WRITING_ERROR_TYPES.contains(&error_type) {
        return Err(AppError::validation(format!(
            "不支持的写作错词类型 `{error_type}`（允许 {}）",
            ALLOWED_WRITING_ERROR_TYPES.join(" / ")
        )));
    }

    let mut hasher = Sha256::new();
    hasher.update(b"writing|");
    hasher.update(word.as_bytes());
    let digest = hex::encode(hasher.finalize());
    let card_id = format!("card_w_{}", &digest[..24]);

    db.transaction(|tx| {
        if let Some(existing) = find_card_by_word(tx, "writing", &word)? {
            return Ok(existing.id);
        }
        let affected = tx.execute(
            "INSERT INTO fsrs_cards
                (id, module_type, word, context_sentence_id, error_type,
                 stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                 state, due_at, last_review_at)
             VALUES (?1, 'writing', ?2, NULL, ?3, 0, 0, 0, 0, 0, 0, 0, ?4, NULL)",
            params![card_id, word, error_type, now_ms],
        )?;
        if affected == 0 {
            return Err(AppError::coded("FSRS_ERROR", "写作错词卡写入失败，请重试"));
        }
        Ok(card_id)
    })
}
