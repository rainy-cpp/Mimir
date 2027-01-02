//! AI study-coach analytics + slash-command routing (v1.3, docs/06_ai.md §3.5).
//!
//! Two responsibilities:
//! 1. **Local aggregation** — [`build_snapshot`] reads the local SQLite tables
//!    (`dictation_logs`, `fsrs_cards`, `writing_submissions`,
//!    `writing_weaknesses`) with read-only SELECTs and produces a compact
//!    [`LearningSnapshot`]. [`snapshot_json`] bounds the serialized snapshot
//!    (≤ 6000 characters) so an entire database is never sent to the LLM.
//! 2. **Coach command routing** — [`query_coach`] parses `/weakness`,
//!    `/summary [Nd]`, `/plan`, `/drill <topic>`, `/help`, unknown slash
//!    commands and free-form chat. With a default LLM profile it injects the
//!    snapshot into the coach prompt; without one it answers deterministically
//!    from the snapshot (or lists bundled drills for `/drill`) so the AI CLI
//!    stays useful offline.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::repo_llm::find_default_profile;
use crate::db::repo_writing::list_materials;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{
    CoachQueryRequest, CoachQueryResponse, LlmProfile, LlmUsageStats, WritingMaterial,
};
use crate::services::llm::{
    build_coach_messages_with_options, chat_completion_with_usage, ChatCompletionOutput,
};
use crate::services::writing_service::generate_drills;

/// Maximum serialized snapshot size (characters / bytes budget) injected into
/// the coach system prompt.
pub const MAX_SNAPSHOT_CHARS: usize = 6000;
/// Window used when the request omits `daysWindow`.
pub const DEFAULT_WINDOW_DAYS: u32 = 14;
/// Upper bound for `daysWindow`.
pub const MAX_WINDOW_DAYS: u32 = 365;
/// Number of drills requested for `/drill <topic>`.
pub const DRILL_COUNT: usize = 3;

const MS_PER_DAY: i64 = 86_400_000;
const COACH_TEMPERATURE: f32 = 0.3;
const WEAKNESS_DIMENSIONS: [&str; 4] = ["TR/TA", "CC", "LR", "GRA"];
const DIMENSION_KEYS: [&str; 4] = ["tr_ta", "cc", "lr", "gra"];

// ---------------------------------------------------------------------------
// Snapshot data model (snake_case JSON; 500-token-friendly)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorTypeCount {
    pub error_type: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ListeningSnapshot {
    /// `dictation_logs` rows inside the window.
    pub practice_count: i64,
    /// Mean `accuracy` inside the window (0.0 when there are no rows).
    pub average_accuracy: f64,
    /// Historical high-frequency listening mistake words (not window-filtered:
    /// `fsrs_cards` has no creation timestamp); ordered by lapses, reps, word.
    pub top_wrong_words: Vec<String>,
    /// Listening `fsrs_cards.error_type` distribution (blank/NULL → `unknown`).
    pub error_type_counts: Vec<ErrorTypeCount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WritingSnapshot {
    /// `writing_submissions` rows inside the window.
    pub graded_count: i64,
    /// Mean `overall_band` inside the window (`None` when no row has a band).
    pub average_band: Option<f64>,
    /// Weakest of the four essay dimensions from `ai_feedback_json.scores`,
    /// mapped to `"TR/TA"` / `"CC"` / `"LR"` / `"GRA"`.
    pub weakest_dimension: Option<String>,
    /// Top-5 aggregated `pattern` weakness labels in the window.
    pub top_weak_patterns: Vec<String>,
    /// Top-5 aggregated `word` weakness labels in the window.
    pub top_weak_words: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReviewSnapshot {
    /// All `fsrs_cards` (any module) with `due_at <= now`.
    pub due_count: i64,
}

/// Compact local learning snapshot. Field names are snake_case on purpose so
/// the LLM sees the same names as the SQL aggregates and tests can assert on
/// them directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LearningSnapshot {
    pub window_days: u32,
    pub generated_at: i64,
    pub listening: ListeningSnapshot,
    pub writing: WritingSnapshot,
    pub review: ReviewSnapshot,
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        text.to_string()
    } else {
        text.chars().take(limit).collect()
    }
}

fn round2(value: f64) -> f64 {
    if value.is_finite() {
        (value * 100.0).round() / 100.0
    } else {
        0.0
    }
}

fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let text = format!("{value:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn format_band(value: Option<f64>) -> String {
    match value {
        Some(band) => format_number(band),
        None => "暂无".to_string(),
    }
}

/// Parse the four dimension bands from a stored `ai_feedback_json` string.
/// Returns `None` for malformed/partial feedback instead of failing the whole
/// snapshot.
fn extract_dimension_bands(raw: &str) -> Option<[f64; 4]> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let scores = value.get("scores")?;
    let mut bands = [0.0_f64; 4];
    for (slot, key) in bands.iter_mut().zip(DIMENSION_KEYS.iter()) {
        let band = scores.get(*key)?.get("band")?.as_f64()?;
        if !band.is_finite() {
            return None;
        }
        *slot = band;
    }
    Some(bands)
}

/// Build the local learning snapshot for the last `days` days (clamped to
/// `1..=365`). All queries are read-only SELECTs; malformed stored feedback
/// JSON is skipped defensively.
///
/// - Listening: `dictation_logs` count/AVG(accuracy) inside the window;
///   `fsrs_cards` (`module_type='listening'`) top 10 wrong words by
///   `lapses DESC, reps DESC, word ASC` (historical, not window-filtered
///   because `fsrs_cards` has no creation timestamp); error-type distribution.
/// - Writing: `writing_submissions` count/AVG(overall_band) inside the window;
///   dimension averages parsed from `ai_feedback_json.scores` → weakest
///   dimension; `writing_weaknesses` top 5 labels per category inside the
///   window.
/// - Review: count of `fsrs_cards` with `due_at <= now_ms` (all modules).
pub fn build_snapshot(db: &Database, days: u32, now_ms: i64) -> AppResult<LearningSnapshot> {
    let window_days = days.clamp(1, MAX_WINDOW_DAYS);
    let span = window_days as i64 * MS_PER_DAY;
    let since_ms = now_ms.saturating_sub(span);

    db.with_read(|conn| {
        // --- Listening practice in window -----------------------------------
        let (practice_count, average_accuracy): (i64, f64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(AVG(accuracy), 0.0)
               FROM dictation_logs
              WHERE created_at >= ?1 AND created_at <= ?2",
            params![since_ms, now_ms],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let average_accuracy = round2(average_accuracy);

        // --- Historical listening mistake words (all-time, no created_at) ---
        let mut stmt = conn.prepare(
            "SELECT word
               FROM fsrs_cards
              WHERE module_type = 'listening' AND TRIM(word) <> ''
              ORDER BY lapses DESC, reps DESC, word ASC
              LIMIT 10",
        )?;
        let top_wrong_words = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        // --- Listening error-type distribution ------------------------------
        let mut stmt = conn.prepare(
            "SELECT COALESCE(NULLIF(TRIM(error_type), ''), 'unknown') AS error_key,
                    COUNT(*) AS count
               FROM fsrs_cards
              WHERE module_type = 'listening'
              GROUP BY COALESCE(NULLIF(TRIM(error_type), ''), 'unknown')
              ORDER BY count DESC, error_key ASC",
        )?;
        let error_type_counts = stmt
            .query_map([], |row| {
                Ok(ErrorTypeCount {
                    error_type: row.get(0)?,
                    count: row.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        // --- Writing submissions in window ----------------------------------
        let (graded_count, average_band): (i64, Option<f64>) = conn.query_row(
            "SELECT COUNT(*), AVG(overall_band)
               FROM writing_submissions
              WHERE created_at >= ?1 AND created_at <= ?2",
            params![since_ms, now_ms],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let average_band = average_band.map(round2);

        // --- Weakest dimension from stored AI feedback ----------------------
        let mut stmt = conn.prepare(
            "SELECT ai_feedback_json
               FROM writing_submissions
              WHERE created_at >= ?1 AND created_at <= ?2
                AND ai_feedback_json IS NOT NULL
              ORDER BY created_at ASC, id ASC",
        )?;
        let feedback_rows = stmt
            .query_map(params![since_ms, now_ms], |row| {
                row.get::<_, Option<String>>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut dimension_sums = [0.0_f64; 4];
        let mut dimension_count = 0_usize;
        for raw in feedback_rows.into_iter().flatten() {
            if let Some(bands) = extract_dimension_bands(&raw) {
                for (sum, band) in dimension_sums.iter_mut().zip(bands.iter()) {
                    *sum += *band;
                }
                dimension_count += 1;
            }
        }
        let weakest_dimension = if dimension_count > 0 {
            let mut weakest_index = 0_usize;
            let mut weakest_average = f64::INFINITY;
            for (index, sum) in dimension_sums.iter().enumerate() {
                let average = sum / dimension_count as f64;
                if average < weakest_average {
                    weakest_average = average;
                    weakest_index = index;
                }
            }
            WEAKNESS_DIMENSIONS
                .get(weakest_index)
                .map(|dim| (*dim).to_string())
        } else {
            None
        };

        // --- Aggregated weakness labels in window ---------------------------
        let fetch_weakness_labels = |category: &str| -> AppResult<Vec<String>> {
            let mut stmt = conn.prepare(
                "SELECT label, COUNT(*) AS n
                   FROM writing_weaknesses
                  WHERE category = ?1
                    AND created_at >= ?2 AND created_at <= ?3
                  GROUP BY label
                  ORDER BY n DESC, label ASC
                  LIMIT 5",
            )?;
            let rows = stmt
                .query_map(params![category, since_ms, now_ms], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        };
        let top_weak_patterns = fetch_weakness_labels("pattern")?;
        let top_weak_words = fetch_weakness_labels("word")?;

        // --- Review load ----------------------------------------------------
        let due_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM fsrs_cards WHERE due_at <= ?1",
            params![now_ms],
            |row| row.get(0),
        )?;

        Ok(LearningSnapshot {
            window_days,
            generated_at: now_ms,
            listening: ListeningSnapshot {
                practice_count,
                average_accuracy,
                top_wrong_words,
                error_type_counts,
            },
            writing: WritingSnapshot {
                graded_count,
                average_band,
                weakest_dimension,
                top_weak_patterns,
                top_weak_words,
            },
            review: ReviewSnapshot { due_count },
        })
    })
}

/// Serialize the snapshot under a hard budget (`MAX_SNAPSHOT_CHARS`).
///
/// Lists and long labels are truncated first (top words 10×60 chars, error
/// types 10×40 chars, weak patterns 5×60 chars, weak words 5×40 chars,
/// averages rounded to 2 decimals). If the JSON is still over budget, list
/// tails are dropped deterministically until it fits, so an oversized local
/// database can never bloat the prompt.
pub fn snapshot_json(snapshot: &LearningSnapshot) -> String {
    let mut compact = snapshot.clone();
    compact.listening.top_wrong_words = compact
        .listening
        .top_wrong_words
        .iter()
        .take(10)
        .map(|word| truncate_chars(word, 60))
        .collect();
    compact.listening.error_type_counts.truncate(10);
    for item in &mut compact.listening.error_type_counts {
        item.error_type = truncate_chars(&item.error_type, 40);
    }
    compact.writing.top_weak_patterns = compact
        .writing
        .top_weak_patterns
        .iter()
        .take(5)
        .map(|pattern| truncate_chars(pattern, 60))
        .collect();
    compact.writing.top_weak_words = compact
        .writing
        .top_weak_words
        .iter()
        .take(5)
        .map(|word| truncate_chars(word, 40))
        .collect();
    compact.listening.average_accuracy = round2(compact.listening.average_accuracy);
    compact.writing.average_band = compact.writing.average_band.map(round2);

    let mut text = serde_json::to_string(&compact).unwrap_or_else(|_| "{}".to_string());
    let mut guard = 0_usize;
    while text.len() > MAX_SNAPSHOT_CHARS && guard < 128 {
        guard += 1;
        let changed = compact.writing.top_weak_words.pop().is_some()
            || compact.writing.top_weak_patterns.pop().is_some()
            || compact.listening.error_type_counts.pop().is_some()
            || compact.listening.top_wrong_words.pop().is_some();
        if !changed {
            break;
        }
        text = serde_json::to_string(&compact).unwrap_or_else(|_| "{}".to_string());
    }
    if text.len() > MAX_SNAPSHOT_CHARS {
        // Defensive last resort (the caps above already keep real snapshots far
        // below the budget): cut on a char boundary.
        let mut cut = String::new();
        for ch in text.chars() {
            if cut.len() + ch.len_utf8() > MAX_SNAPSHOT_CHARS {
                break;
            }
            cut.push(ch);
        }
        text = cut;
    }
    text
}

// ---------------------------------------------------------------------------
// Slash command parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum CoachCommand {
    Weakness,
    Summary { requested_days: Option<u32> },
    Plan,
    Drill { topic: String },
    Help,
    Unknown { raw: String },
    Chat,
}

fn parse_summary_days(raw: &str) -> Option<u32> {
    let token = raw.split_whitespace().next()?.trim();
    if token.is_empty() {
        return None;
    }
    let numeric = token.trim_end_matches(['d', 'D', '天', '日']);
    if numeric.is_empty() || !numeric.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    numeric.parse::<u32>().ok()
}

fn parse_coach_command(input: &str) -> CoachCommand {
    let input = input.trim();
    if !input.starts_with('/') {
        return CoachCommand::Chat;
    }
    let mut parts = input.split_whitespace();
    let Some(head) = parts.next() else {
        return CoachCommand::Chat;
    };
    let rest = input[head.len()..].trim();
    match head.to_ascii_lowercase().as_str() {
        "/weakness" => CoachCommand::Weakness,
        "/summary" => CoachCommand::Summary {
            requested_days: parse_summary_days(rest),
        },
        "/plan" => CoachCommand::Plan,
        "/drill" => CoachCommand::Drill {
            topic: rest.to_string(),
        },
        "/help" => CoachCommand::Help,
        _ => CoachCommand::Unknown {
            raw: head.to_string(),
        },
    }
}

// ---------------------------------------------------------------------------
// Deterministic local Markdown replies (used whenever no LLM is configured)
// ---------------------------------------------------------------------------

fn backticked(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        empty.to_string()
    } else {
        items
            .iter()
            .map(|item| format!("`{}`", truncate_chars(item, 80)))
            .collect::<Vec<_>>()
            .join("、")
    }
}

fn local_help_markdown(unknown: Option<&str>, profile_configured: bool) -> String {
    let mut out = String::new();
    if let Some(name) = unknown {
        out.push_str(&format!("未识别指令 `{name}`，已为你显示可用指令。\n\n"));
    }
    out.push_str("## AI 教练指令\n\n");
    out.push_str("- `/weakness`：跨听力与写作的高频错词 + 句式诊断\n");
    out.push_str("- `/summary [Nd]`：近 N 天学习趋势复盘（默认 14 天，如 `/summary 7d`）\n");
    out.push_str("- `/plan`：结合今日到期量与薄弱项生成 30 分钟可执行学习计划\n");
    out.push_str("- `/drill <topic>`：按题材生成 3 道单句仿写加练题（如 `/drill education`）\n");
    out.push_str("- `/help`：查看本指令说明\n\n");
    out.push_str("也可以直接输入自然语言问题，例如「帮我安排今晚 30 分钟的练习」。\n\n");
    if profile_configured {
        out.push_str("> 已配置 AI 教练：斜杠指令与自然语言都会由模型基于本地学情快照来回答。\n");
    } else {
        out.push_str("> 当前未配置 LLM：`/weakness`、`/summary`、`/plan`、`/help` 与 `/drill` 离线选题仍可用；自然语言对话、AI 扩题与 AI 点评需到「设置 → AI 教练」配置 OpenAI 兼容模型。\n");
    }
    out
}

fn local_weakness_markdown(snapshot: &LearningSnapshot) -> String {
    let listening = &snapshot.listening;
    let writing = &snapshot.writing;
    let error_breakdown = if listening.error_type_counts.is_empty() {
        "暂无听力错词记录".to_string()
    } else {
        listening
            .error_type_counts
            .iter()
            .map(|item| format!("`{}` × {}", item.error_type, item.count))
            .collect::<Vec<_>>()
            .join("、")
    };

    let mut out = String::new();
    out.push_str(&format!(
        "## 跨模块薄弱项诊断（近 {} 天）\n\n",
        snapshot.window_days
    ));
    out.push_str("### 听力维度\n");
    out.push_str(&format!(
        "- 句子听写 {} 次，平均准确率 {}%\n",
        listening.practice_count,
        format_number(listening.average_accuracy)
    ));
    out.push_str(&format!(
        "- 高频错词：{}\n",
        backticked(&listening.top_wrong_words, "暂无听力错词记录")
    ));
    out.push_str(&format!("- 错误类型分布：{error_breakdown}\n\n"));

    out.push_str("### 写作维度\n");
    out.push_str(&format!(
        "- AI 批改 {} 篇，平均分 {}\n",
        writing.graded_count,
        format_band(writing.average_band)
    ));
    out.push_str(&format!(
        "- 最弱维度：{}\n",
        writing
            .weakest_dimension
            .as_deref()
            .unwrap_or("暂无足够批改数据")
    ));
    out.push_str(&format!(
        "- 高频易错词：{}\n",
        backticked(&writing.top_weak_words, "暂无")
    ));
    out.push_str(&format!(
        "- 高频易错句式：{}\n\n",
        backticked(&writing.top_weak_patterns, "暂无")
    ));

    out.push_str("### 今日复习\n");
    out.push_str(&format!(
        "- 到期未复习卡片：{} 张\n\n",
        snapshot.review.due_count
    ));

    out.push_str("### 优先行动\n");
    match listening.top_wrong_words.first() {
        Some(word) => out.push_str(&format!(
            "1. 把 `{word}` 放回听写/拼写练习，并确认已加入今日复习。\n"
        )),
        None => out.push_str("1. 今天完成 1 段精听，并把错词加入错词本。\n"),
    }
    match writing.top_weak_patterns.first() {
        Some(pattern) => out.push_str(&format!(
            "2. 用「{}」写 2 个新句子，提交 AI 单句点评。\n",
            truncate_chars(pattern, 40)
        )),
        None => {
            out.push_str("2. 在写作·单句仿写完成 2 句练习，积累可复用句型。\n");
        }
    }
    out.push_str(&format!(
        "3. 清掉 {} 张到期卡片，避免复习堆积。\n",
        snapshot.review.due_count
    ));
    out
}

fn local_summary_markdown(snapshot: &LearningSnapshot) -> String {
    let listening = &snapshot.listening;
    let writing = &snapshot.writing;
    let mut out = String::new();
    out.push_str(&format!(
        "## 近 {} 天学习趋势复盘\n\n",
        snapshot.window_days
    ));
    out.push_str("### 概览\n");
    out.push_str(&format!(
        "- 听力：完成 {} 次句子练习，平均准确率 {}%\n",
        listening.practice_count,
        format_number(listening.average_accuracy)
    ));
    out.push_str(&format!(
        "- 写作：AI 批改 {} 篇，平均分 {}\n",
        writing.graded_count,
        format_band(writing.average_band)
    ));
    out.push_str(&format!(
        "- 最弱维度：{}\n",
        writing
            .weakest_dimension
            .as_deref()
            .unwrap_or("暂无足够批改数据")
    ));
    out.push_str(&format!(
        "- 今日到期卡片：{} 张\n\n",
        snapshot.review.due_count
    ));

    out.push_str("### 薄弱项聚焦\n");
    out.push_str(&format!(
        "- 听力高频错词：{}\n",
        backticked(&listening.top_wrong_words, "暂无")
    ));
    out.push_str(&format!(
        "- 写作高频错词：{}\n",
        backticked(&writing.top_weak_words, "暂无")
    ));
    out.push_str(&format!(
        "- 写作易错句式：{}\n\n",
        backticked(&writing.top_weak_patterns, "暂无")
    ));

    out.push_str("### 下阶段建议\n");
    if let Some(word) = listening.top_wrong_words.first() {
        out.push_str(&format!(
            "- 每天用 5 分钟专练 `{word}` 等高频错词：先听原声拼写，再放入新句复述。\n"
        ));
    } else {
        out.push_str("- 先完成 2–3 次听写，让系统积累足够的错词画像。\n");
    }
    if let Some(pattern) = writing.top_weak_patterns.first() {
        out.push_str(&format!(
            "- 针对「{}」做 2 次仿写，并对照 AI 单句点评修正。\n",
            truncate_chars(pattern, 40)
        ));
    } else if writing.graded_count == 0 {
        out.push_str("- 完成 1 篇短文 AI 批改，建立写作四维基线。\n");
    }
    out.push_str(&format!(
        "- 今日优先清掉 {} 张到期卡片，保持复习节奏。\n",
        snapshot.review.due_count
    ));
    out
}

fn local_plan_markdown(snapshot: &LearningSnapshot) -> String {
    let listening = &snapshot.listening;
    let writing = &snapshot.writing;
    let due = snapshot.review.due_count;
    let first_review = if due > 0 {
        format!("先清 {due} 张到期卡片：听原声 → 回忆拼写/词义 → 立即评分，避免积压。")
    } else {
        "当前没有到期卡片：快速回看 2 个高频错词，为今天的精听热身。".to_string()
    };
    let listening_task = match listening.top_wrong_words.first() {
        Some(word) => format!(
            "选 1 段精听材料做 2–3 句听写，重点盯 `{word}` 等高频错词；对照原文后把错词加入错词本。"
        ),
        None => "选 1 段精听材料做 2–3 句听写，记录新出现的错词或拼写偏差。".to_string(),
    };
    let writing_task = match writing.top_weak_patterns.first() {
        Some(pattern) => format!(
            "用「{}」仿写 2 个新句子，再选 1 句提交 AI 单句点评。",
            truncate_chars(pattern, 40)
        ),
        None => {
            "做 2 句单句仿写（或用「小作文引导」写完一封书信），并用本地 GEC 预检 + AI 单句点评。"
                .to_string()
        }
    };

    let mut out = String::new();
    out.push_str("## 今日 30 分钟学习计划\n\n");
    out.push_str(&format!(
        "> 依据：今日到期 {} 张卡片；近 {} 天听力平均准确率 {}%；写作平均分 {}；最弱维度 {}。\n\n",
        due,
        snapshot.window_days,
        format_number(listening.average_accuracy),
        format_band(writing.average_band),
        writing.weakest_dimension.as_deref().unwrap_or("暂无")
    ));
    out.push_str(&format!("1. **0–6 分钟 · 清到期卡片**：{first_review}\n"));
    out.push_str(&format!("2. **6–16 分钟 · 听力精听**：{listening_task}\n"));
    out.push_str(&format!("3. **16–26 分钟 · 写作单句**：{writing_task}\n"));
    out.push_str(
        "4. **26–30 分钟 · 复盘**：回到 AI CLI 运行 `/summary 7d`，记录明天的一个小目标。\n",
    );
    out
}

fn offline_chat_markdown() -> String {
    "## 先配置 AI 教练，开启自然语言对话\n\n\
当前还没有可用的 LLM 配置，所以我暂时无法用自然语言回答。请到 **设置 → AI 教练** 添加一个 OpenAI 兼容配置（Base URL / 模型名称 / API Key）。\n\n\
在此之前，这些离线指令已经可以使用（基于本地学情快照）：\n\
- `/weakness`：跨听力与写作的高频错词 + 句式诊断\n\
- `/summary 7d`：近 N 天学习趋势复盘\n\
- `/plan`：30 分钟可执行学习计划\n\
- `/drill education`：离线选题做单句仿写加练（配置 AI 后可生成新题）\n\
- `/help`：查看全部指令\n\n\
配置完成后，自然语言提问与斜杠指令都会由模型结合本地学情快照回答。"
        .to_string()
}

fn drill_markdown(topic: &str, materials: &[WritingMaterial], offline: bool) -> String {
    let topic_display = match topic.trim() {
        "" => "general",
        value => value.trim(),
    };
    let mut out = String::new();
    if offline {
        out.push_str(&format!("## 离线选题 · `{topic_display}`\n\n"));
        out.push_str("> 离线选题（配置 AI 后可生成新题），来自本地素材库。\n\n");
        if materials.is_empty() {
            out.push_str(&format!(
                "单句仿写素材库中暂时没有 `{topic_display}` 题材的题目。请到「设置 → AI 教练」配置模型后用 `/drill {topic_display}` 生成新题，或先在「写作 · 单句仿写」里完成内置素材。\n"
            ));
            return out;
        }
    } else {
        out.push_str(&format!("## 今日练笔 · `{topic_display}`\n\n"));
        out.push_str(&format!(
            "已生成 {} 道单句仿写加练，已加入素材库（写作 · 单句仿写）：\n\n",
            materials.len()
        ));
    }
    for (index, material) in materials.iter().enumerate() {
        out.push_str(&format!(
            "{}. **{}**\n",
            index + 1,
            material.prompt_cn.trim()
        ));
        if !material.key_vocab.is_empty() {
            out.push_str(&format!(
                "   - 关键词提示：{}\n",
                backticked(&material.key_vocab, "")
            ));
        }
    }
    out.push_str(
        "\n完成后可在「写作 · 单句仿写」中作答，每道题都能用「提示」先看句式、再看关键句。\n",
    );
    out
}

// ---------------------------------------------------------------------------
// Coach routing
// ---------------------------------------------------------------------------

async fn ask_coach_llm(
    profile: &LlmProfile,
    snapshot_text: Option<&str>,
    req: &CoachQueryRequest,
    input: &str,
) -> AppResult<ChatCompletionOutput> {
    let messages = build_coach_messages_with_options(
        snapshot_text,
        input,
        req.system_prompt.as_deref(),
        req.memory_context.as_deref(),
        &req.history,
    );
    let temp = req
        .temperature
        .filter(|t| t.is_finite())
        .map(|t| t.clamp(0.0, 2.0))
        .unwrap_or(COACH_TEMPERATURE);
    let mut output = chat_completion_with_usage(profile, &messages, temp).await?;
    output.content = output.content.trim().to_string();
    if output.content.is_empty() {
        return Err(AppError::coded(
            "LLM_BAD_RESPONSE",
            "AI 教练返回了空回复，请稍后重试",
        ));
    }
    Ok(output)
}

fn slash_response(
    markdown: String,
    snapshot_used: bool,
    usage: Option<LlmUsageStats>,
    model_name: Option<String>,
) -> CoachQueryResponse {
    CoachQueryResponse {
        command_type: "slash_command".to_string(),
        markdown_reply: markdown,
        snapshot_used,
        usage,
        model_name,
    }
}

fn chat_response(
    markdown: String,
    snapshot_used: bool,
    usage: Option<LlmUsageStats>,
    model_name: Option<String>,
) -> CoachQueryResponse {
    CoachQueryResponse {
        command_type: "chat".to_string(),
        markdown_reply: markdown,
        snapshot_used,
        usage,
        model_name,
    }
}

/// Handle one AI CLI request: slash-command routing + optional LLM chat, always
/// grounded in a compact local `LearningSnapshot`.
///
/// Recognised commands: `/weakness`, `/summary [Nd]`, `/plan`,
/// `/drill [topic]`, `/help`. Unknown `/xxx` commands return the Markdown help
/// (never an error). Empty/whitespace input → `VALIDATION_ERROR`.
///
/// With a default LLM profile:
/// - `/weakness`, `/summary`, `/plan`, `/help` and free-form chat call the
///   model with the snapshot injected into the system prompt;
/// - `/drill [topic]` calls [`generate_drills`] for 3 new **single-sentence
///   imitation** drills (v1.4.0; the old 题材进阶 tab was replaced) and renders
///   them (prompt + key-vocab hints only; reference answers are not revealed).
///
/// Without a profile:
/// - `/weakness`, `/summary`, `/plan`, `/help` return deterministic local
///   Markdown built from the snapshot;
/// - `/drill [topic]` picks up to 3 bundled `imitation` materials (marked as
///   offline selection);
/// - natural chat explains how to configure the coach.
///
/// `daysWindow` (default 14, clamped 1..=365) controls the aggregation window;
/// `/summary Nd` overrides it (invalid/absent suffix falls back to the window).
/// `snapshotUsed` is `true` for every recognised slash command and for LLM
/// chat; `false` for unknown slash commands and offline chat.
pub async fn query_coach(
    db: &Database,
    req: &CoachQueryRequest,
    now_ms: i64,
) -> AppResult<CoachQueryResponse> {
    let started_at = std::time::Instant::now();
    let input = req.input.trim();
    if input.is_empty() {
        return Err(AppError::validation(
            "请输入你想问 AI 教练的内容或斜杠指令（如 /weakness）",
        ));
    }
    let command = parse_coach_command(input);
    let default_days = req
        .days_window
        .unwrap_or(DEFAULT_WINDOW_DAYS)
        .clamp(1, MAX_WINDOW_DAYS);

    // Unknown slash commands are answered locally with the command list; no
    // snapshot or LLM call is needed.
    if let CoachCommand::Unknown { raw } = &command {
        return Ok(slash_response(
            local_help_markdown(Some(raw), false),
            false,
            None,
            None,
        ));
    }

    let effective_days = match &command {
        CoachCommand::Summary { requested_days } => requested_days
            .map(|days| days.clamp(1, MAX_WINDOW_DAYS))
            .unwrap_or(default_days),
        _ => default_days,
    };
    let include_snapshot = req.include_snapshot.unwrap_or(true);
    let snapshot = build_snapshot(db, effective_days, now_ms)?;
    // The LLM prompt is grounded in the compact 600–1000 token
    // LearnerProfileSnapshot (Phase 3.8), never the full raw telemetry logs.
    let compact = crate::features::ai_coach::service::get_compact_copilot_context(
        db,
        effective_days,
        now_ms,
    )?;
    let compact_text = compact.compact_json;
    let snapshot_for_llm = if include_snapshot {
        Some(compact_text.as_str())
    } else {
        None
    };
    let profile = db.with_read(find_default_profile)?;
    let profile_configured = profile.is_some();

    let response = match command {
        CoachCommand::Unknown { raw } => {
            return Ok(slash_response(
                local_help_markdown(Some(&raw), false),
                false,
                None,
                None,
            ));
        }
        CoachCommand::Weakness => match &profile {
            Some(profile) => {
                let out = ask_coach_llm(profile, Some(&compact_text), req, input).await?;
                slash_response(
                    out.content,
                    true,
                    Some(out.usage),
                    Some(profile.model_name.clone()),
                )
            }
            None => slash_response(local_weakness_markdown(&snapshot), true, None, None),
        },
        CoachCommand::Summary { .. } => match &profile {
            Some(profile) => {
                let out = ask_coach_llm(profile, Some(&compact_text), req, input).await?;
                slash_response(
                    out.content,
                    true,
                    Some(out.usage),
                    Some(profile.model_name.clone()),
                )
            }
            None => slash_response(local_summary_markdown(&snapshot), true, None, None),
        },
        CoachCommand::Plan => match &profile {
            Some(profile) => {
                let out = ask_coach_llm(profile, Some(&compact_text), req, input).await?;
                slash_response(
                    out.content,
                    true,
                    Some(out.usage),
                    Some(profile.model_name.clone()),
                )
            }
            None => slash_response(local_plan_markdown(&snapshot), true, None, None),
        },
        CoachCommand::Help => match &profile {
            Some(profile) => {
                let out = ask_coach_llm(profile, Some(&compact_text), req, input).await?;
                slash_response(
                    out.content,
                    true,
                    Some(out.usage),
                    Some(profile.model_name.clone()),
                )
            }
            None => slash_response(local_help_markdown(None, false), true, None, None),
        },
        CoachCommand::Drill { topic } => {
            let markdown = match &profile {
                Some(_) => {
                    let materials = generate_drills(db, &topic, DRILL_COUNT, now_ms).await?;
                    drill_markdown(&topic, &materials, false)
                }
                None => {
                    let raw_topic = topic.trim();
                    let filter = if raw_topic.is_empty() || raw_topic.eq_ignore_ascii_case("all") {
                        None
                    } else {
                        Some(raw_topic)
                    };
                    let materials =
                        db.with_read(|conn| list_materials(conn, Some("imitation"), filter))?;
                    let selected: Vec<WritingMaterial> =
                        materials.into_iter().take(DRILL_COUNT).collect();
                    drill_markdown(raw_topic, &selected, true)
                }
            };
            slash_response(markdown, true, None, None)
        }
        CoachCommand::Chat => match &profile {
            Some(profile) => {
                let out = ask_coach_llm(profile, snapshot_for_llm, req, input).await?;
                chat_response(
                    out.content,
                    include_snapshot,
                    Some(out.usage),
                    Some(profile.model_name.clone()),
                )
            }
            None => chat_response(offline_chat_markdown(), profile_configured, None, None),
        },
    };
    // Local-only telemetry: record the asked topic (truncated/sanitized by the
    // caller convention) so future snapshots can surface recurring questions.
    let topic: String = input.chars().take(80).collect();
    let payload = serde_json::json!({
        "commandType": response.command_type.as_str(),
        "daysWindow": effective_days,
    })
    .to_string();
    let duration_ms = started_at.elapsed().as_millis().min(i64::MAX as u128) as i64;
    if let Err(err) = crate::features::ai_coach::service::record_telemetry_event(
        db,
        "ai_topic",
        "ai_coach",
        &topic,
        Some(&payload),
        duration_ms,
        None,
        now_ms,
    ) {
        log::warn!("记录 ai_topic 遥测失败（不影响对话回复）：{err}");
    }
    Ok(response)
}
