//! Dual-engine syntax analysis router:
//! 1. Cache lookup by `sha256(normalized_sentence)` (0 ms, offline).
//! 2. Local UD ONNX model directory check (`<models_dir>/syntax-ud-en/`).
//! 3. Cloud LLM API (`DeepSeek / GLM` via existing default `LlmProfile`) with strict JSON
//!    chunk extraction and permanent SQLite caching (`engine_kind = "ai_cache"`).
//! 4. Pure-Rust rule splitter fallback (`mimir_core::sentence_structure::split_sentence_rule_based`)
//!    so breaking a sentence always works immediately even offline or before setting an API key.

use std::path::Path;

use mimir_core::sentence_structure::{
    normalize_sentence_for_hash, reconcile_chunks_with_sentence, split_sentence_rule_based,
    ChunkRole, SentenceChunk,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::repo_llm::find_default_profile;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::services::llm::{chat_completion, ChatMessage};

use super::onnx_engine::analyze_with_local_onnx;
use super::repo::{
    find_by_hash, find_by_id, list_analyzed, soft_delete_analyzed, upsert_analyzed_sentence,
    AnalyzedSentenceDTO,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddAnalyzeSentencePayload {
    pub sentence_en: String,
    #[serde(default)]
    pub source_label: Option<String>,
    #[serde(default)]
    pub source_material_id: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAnalyzedQuery {
    #[serde(default)]
    pub source_label: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntaxEngineStatus {
    pub local_model_installed: bool,
    pub ai_configured: bool,
}

#[derive(Debug, Deserialize)]
struct LlmChunkItem {
    text: String,
    role: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
struct LlmSyntaxJson {
    #[serde(default)]
    chunks: Vec<LlmChunkItem>,
    #[serde(default)]
    translation_zh: String,
    #[serde(default)]
    note_zh: String,
}

pub fn sentence_sha256(normalized: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(normalized.to_lowercase().as_bytes());
    hex::encode(hasher.finalize())
}

pub fn has_local_ud_model(models_dir: &Path) -> bool {
    let dir = models_dir.join("syntax-ud-en");
    if !dir.is_dir() {
        return false;
    }
    std::fs::read_dir(&dir)
        .ok()
        .map(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().and_then(|x| x.to_str()) == Some("onnx"))
        })
        .unwrap_or(false)
}

pub fn engine_status(db: &Database, models_dir: &Path) -> AppResult<SyntaxEngineStatus> {
    let ai_configured = db.with_read(|conn| Ok(find_default_profile(conn)?.is_some()))?;
    Ok(SyntaxEngineStatus {
        local_model_installed: has_local_ud_model(models_dir),
        ai_configured,
    })
}

async fn analyze_with_ai(
    db: &Database,
    sentence: &str,
) -> Option<(Vec<SentenceChunk>, String, String)> {
    let profile = db.with_read(find_default_profile).ok().flatten()?;
    let system_prompt = "你是一个简洁的英语句子结构拆解助手。请严格只输出一段 JSON（不要 Markdown 代码块、不要多余解释），字段如下：\
        {\"chunks\":[{\"text\":\"原句片段\",\"role\":\"subject|predicate|object|attributive|adverbial|connector\",\"note\":\"不超过18字的简短说明\"}],\"translation_zh\":\"自然中文翻译\",\"note_zh\":\"1-2句大白话说明主干和修饰关系\"}\
        。要求：所有 chunks 的 text 按顺序拼接必须 100% 还原原句（保留所有单词、空格和标点）。";
    let user_prompt = format!("请拆解下面这句英文：\n{sentence}");
    let messages = vec![
        ChatMessage::new("system", system_prompt),
        ChatMessage::new("user", user_prompt),
    ];

    let raw = chat_completion(&profile, &messages, 0.1).await.ok()?;
    let json_text = strip_json_fence(&raw);
    let parsed: LlmSyntaxJson = serde_json::from_str(json_text).ok()?;
    if parsed.chunks.is_empty() {
        return None;
    }

    let raw_chunks: Vec<SentenceChunk> = parsed
        .chunks
        .into_iter()
        .map(|item| {
            let role = ChunkRole::parse_loose(&item.role);
            SentenceChunk {
                text: item.text,
                role,
                note: item.note.trim().to_string(),
                foldable: role.collapsible_in_backbone(),
            }
        })
        .collect();

    let safe_chunks = reconcile_chunks_with_sentence(sentence, raw_chunks);
    Some((
        safe_chunks,
        parsed.translation_zh.trim().to_string(),
        parsed.note_zh.trim().to_string(),
    ))
}

fn strip_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
    {
        if let Some(end) = after_open.rfind("```") {
            return after_open.get(..end).unwrap_or(after_open).trim();
        }
    }
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if start < end {
            return trimmed.get(start..=end).unwrap_or(trimmed);
        }
    }
    trimmed
}

async fn run_engine(
    db: &Database,
    models_dir: &Path,
    resources_dir: &Path,
    sentence: &str,
    prefer_engine: Option<&str>,
) -> (&'static str, Vec<SentenceChunk>, String, String) {
    let local_ready = has_local_ud_model(models_dir);
    let prefer = prefer_engine.unwrap_or("auto").trim().to_ascii_lowercase();

    if prefer == "local" && local_ready {
        if let Some(chunks) = analyze_with_local_onnx(models_dir, resources_dir, sentence).await {
            return (
                "local_ud",
                chunks,
                String::new(),
                "已由本地 ONNX 句法模型拆分成分。".to_string(),
            );
        }
        let chunks = split_sentence_rule_based(sentence);
        return (
            "local_rule",
            chunks,
            String::new(),
            "本地 ONNX 推理未就绪，已回退为本地规则拆分。".to_string(),
        );
    }

    if prefer == "ai" {
        if let Some((chunks, trans, note)) = analyze_with_ai(db, sentence).await {
            return ("ai_cache", chunks, trans, note);
        }
    }

    if local_ready && prefer == "auto" {
        if let Some(chunks) = analyze_with_local_onnx(models_dir, resources_dir, sentence).await {
            return (
                "local_ud",
                chunks,
                String::new(),
                "已由本地 ONNX 句法模型拆分成分。".to_string(),
            );
        }
    }

    // Try cloud AI API with permanent SQLite cache when available.
    if let Some((chunks, trans, note)) = analyze_with_ai(db, sentence).await {
        return ("ai_cache", chunks, trans, note);
    }

    // Graceful offline / unconfigured fallback so users never hit a dead screen.
    let chunks = split_sentence_rule_based(sentence);
    (
        "local_rule",
        chunks,
        String::new(),
        "已按本地规则拆分成分。".to_string(),
    )
}

pub async fn add_and_analyze_sentence(
    db: &Database,
    models_dir: &Path,
    resources_dir: &Path,
    payload: AddAnalyzeSentencePayload,
    now_ms: i64,
) -> AppResult<AnalyzedSentenceDTO> {
    let normalized = normalize_sentence_for_hash(&payload.sentence_en);
    if normalized.len() < 4 {
        return Err(AppError::validation("句子太短，请输入完整英文句子"));
    }
    if normalized.chars().count() > 800 {
        return Err(AppError::validation("单句长度不能超过 800 个字符"));
    }

    let hash = sentence_sha256(&normalized);
    let source_label = payload
        .source_label
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_string();

    // 1. SQLite cache hit (0ms)
    if let Some(existing) = db.with_read(|conn| find_by_hash(conn, &hash))? {
        return Ok(existing);
    }

    // 2. Run preferred engine (local ONNX -> AI API + cache -> rule fallback)
    let (engine_kind, chunks, translation_zh, note_zh) =
        run_engine(db, models_dir, resources_dir, &normalized, None).await;
    let hash_prefix = hash.get(..24).unwrap_or(&hash);
    let sync_id = format!("syn_{hash_prefix}");

    let id = db.with_write(|conn| {
        upsert_analyzed_sentence(
            conn,
            &sync_id,
            &hash,
            &normalized,
            &source_label,
            payload.source_material_id,
            engine_kind,
            &chunks,
            &translation_zh,
            &note_zh,
            now_ms,
        )
    })?;

    db.with_read(|conn| {
        find_by_id(conn, id)?.ok_or_else(|| AppError::not_found("保存句式分析结果后未能读取记录"))
    })
}

pub async fn reanalyze_sentence(
    db: &Database,
    models_dir: &Path,
    resources_dir: &Path,
    id: i64,
    prefer_engine: Option<&str>,
    now_ms: i64,
) -> AppResult<AnalyzedSentenceDTO> {
    let existing = db
        .with_read(|conn| find_by_id(conn, id))?
        .ok_or_else(|| AppError::not_found(format!("句式分析记录 `{id}` 不存在")))?;

    let (engine_kind, chunks, translation_zh, note_zh) = run_engine(
        db,
        models_dir,
        resources_dir,
        &existing.sentence_en,
        prefer_engine,
    )
    .await;

    let final_trans = if translation_zh.is_empty() {
        existing.translation_zh.clone()
    } else {
        translation_zh
    };

    db.with_write(|conn| {
        upsert_analyzed_sentence(
            conn,
            &existing.sync_id,
            &existing.sentence_hash,
            &existing.sentence_en,
            &existing.source_label,
            existing.source_material_id,
            engine_kind,
            &chunks,
            &final_trans,
            &note_zh,
            now_ms,
        )
    })?;

    db.with_read(|conn| {
        find_by_id(conn, id)?.ok_or_else(|| AppError::not_found("更新句式分析结果后未能读取记录"))
    })
}

pub fn list_sentences(
    db: &Database,
    query: &ListAnalyzedQuery,
) -> AppResult<Vec<AnalyzedSentenceDTO>> {
    db.with_read(|conn| {
        list_analyzed(
            conn,
            query.source_label.as_deref(),
            query.query.as_deref(),
            query.limit.unwrap_or(100),
        )
    })
}

pub fn delete_sentence(db: &Database, id: i64, now_ms: i64) -> AppResult<bool> {
    db.with_write(|conn| soft_delete_analyzed(conn, id, now_ms))
}
