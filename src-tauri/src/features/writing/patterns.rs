//! Sentence-pattern handbook import, filtering, and practice recording.

use std::fs;
use std::path::Path;
use std::time::Duration;

use mimir_core::diff_engine::{evaluate_dictation, DiffResult};
use mimir_core::sentence_pattern_parser::{
    parse_sentence_patterns_md, PatternParseError, PatternParseWarning,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::State;

use crate::clock::now_ms;
use crate::core::local_gec::check_local_gec_text;
use crate::db::repo_settings::{get_setting, set_setting, KEY_IELTS_PATTERNS_100_SEEDED};
use crate::db::Database;
use crate::error::{AppError, AppResult, IntoCommandResult};
use crate::infra::combinators::run_blocking_timeout;
use crate::models::LocalGecResult;
use crate::state::AppState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentencePatternRecord {
    pub id: i64,
    pub sync_id: String,
    pub source_name: String,
    pub category: String,
    pub sub_category: String,
    pub seq_no: u32,
    pub pattern_en: String,
    pub pattern_zh: String,
    pub example_en: String,
    pub prompt_zh: String,
    pub answer_en: String,
    pub practice_cnt: i64,
    pub last_input: Option<String>,
    pub last_practiced_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternFilter {
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub sub_category: Option<String>,
    /// `"all" | "unpracticed" | "practiced"`
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCount {
    pub category: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternListResponse {
    pub items: Vec<SentencePatternRecord>,
    pub total_count: usize,
    pub category_counts: Vec<CategoryCount>,
    pub sub_categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternImportReport {
    pub source_name: String,
    pub imported_count: usize,
    pub updated_count: usize,
    pub warnings: Vec<PatternParseWarning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PracticeSubmitResult {
    pub id: i64,
    pub practice_cnt: i64,
    pub diff: DiffResult,
    pub gec: Option<LocalGecResult>,
    pub answer_en: String,
}

fn pattern_sync_id(category: &str, seq_no: u32, prompt_zh: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"sp|");
    hasher.update(category.trim().as_bytes());
    hasher.update(b"|");
    if seq_no > 0 {
        hasher.update(seq_no.to_string().as_bytes());
    } else {
        hasher.update(prompt_zh.trim().as_bytes());
    }
    let digest = hex::encode(hasher.finalize());
    let prefix = digest.get(..24).unwrap_or(&digest);
    format!("sp_{prefix}")
}

pub fn import_patterns_from_md_str(
    db: &Database,
    raw_md: &str,
    source_name: &str,
    now: i64,
) -> AppResult<PatternImportReport> {
    let parsed = parse_sentence_patterns_md(raw_md).map_err(|err| match err {
        PatternParseError::Empty => AppError::asset(
            "ASSET_PATTERN_MD_EMPTY",
            "文件中没有解析出有效的句式条目",
            "请确认包含 #### 001. `句式`（说明） 以及「练习」「答案」字段",
        ),
    })?;

    let src = source_name.trim().to_string();
    let (imported_count, updated_count) = db.transaction(|tx| {
        let mut inserted = 0usize;
        let mut updated = 0usize;
        for item in &parsed.items {
            let sync_id = pattern_sync_id(&item.category, item.seq_no, &item.prompt_zh);
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT id FROM sentence_patterns WHERE category = ?1 AND seq_no = ?2 AND seq_no > 0 AND deleted_at IS NULL LIMIT 1",
                    params![item.category, i64::from(item.seq_no)],
                    |r| r.get(0),
                )
                .optional()?;

            if let Some(existing_id) = existing {
                tx.execute(
                    "UPDATE sentence_patterns
                        SET source_name = ?2,
                            sub_category = ?3,
                            pattern_en = ?4,
                            pattern_zh = ?5,
                            example_en = ?6,
                            prompt_zh = ?7,
                            answer_en = ?8,
                            updated_at = ?9
                      WHERE id = ?1",
                    params![
                        existing_id,
                        src,
                        item.sub_category,
                        item.pattern_en,
                        item.pattern_zh,
                        item.example_en,
                        item.prompt_zh,
                        item.answer_en,
                        now
                    ],
                )?;
                updated += 1;
            } else {
                tx.execute(
                    "INSERT INTO sentence_patterns
                        (sync_id, source_name, category, sub_category, seq_no,
                         pattern_en, pattern_zh, example_en, prompt_zh, answer_en,
                         practice_cnt, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11, ?11)
                     ON CONFLICT(sync_id) DO UPDATE SET
                         source_name = excluded.source_name,
                         sub_category = excluded.sub_category,
                         pattern_en = excluded.pattern_en,
                         pattern_zh = excluded.pattern_zh,
                         example_en = excluded.example_en,
                         prompt_zh = excluded.prompt_zh,
                         answer_en = excluded.answer_en,
                         deleted_at = NULL,
                         updated_at = excluded.updated_at",
                    params![
                        sync_id,
                        src,
                        item.category,
                        item.sub_category,
                        i64::from(item.seq_no),
                        item.pattern_en,
                        item.pattern_zh,
                        item.example_en,
                        item.prompt_zh,
                        item.answer_en,
                        now
                    ],
                )?;
                inserted += 1;
            }
        }
        Ok((inserted, updated))
    })?;

    Ok(PatternImportReport {
        source_name: src,
        imported_count,
        updated_count,
        warnings: parsed.warnings,
    })
}

pub fn import_patterns_from_file(
    db: &Database,
    file_path: &str,
    now: i64,
) -> AppResult<PatternImportReport> {
    let path = Path::new(file_path);
    let raw_bytes = fs::read(path).map_err(|err| {
        AppError::asset(
            "ASSET_PATTERN_READ_FAILED",
            format!("读取句式文件失败：{err}"),
            "请确认文件存在且有读取权限",
        )
    })?;
    let raw_md = String::from_utf8(raw_bytes).map_err(|err| {
        AppError::asset(
            "ASSET_PATTERN_READ_FAILED",
            format!("文件不是合法的 UTF-8 文本：{err}"),
            "请将 Markdown 文件另存为 UTF-8 编码后重试",
        )
    })?;
    let source_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("ielts_sentence_patterns.md");
    import_patterns_from_md_str(db, &raw_md, source_name, now)
}

pub fn seed_builtin_sentence_patterns(
    db: &Database,
    resources_dir: &Path,
    now: i64,
    force: bool,
) -> AppResult<PatternImportReport> {
    if !force {
        if db
            .with_read(|conn| get_setting(conn, KEY_IELTS_PATTERNS_100_SEEDED))?
            .as_deref()
            == Some("1")
        {
            return Ok(PatternImportReport {
                source_name: String::new(),
                imported_count: 0,
                updated_count: 0,
                warnings: Vec::new(),
            });
        }
        let existing_count: i64 = db.with_read(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM sentence_patterns WHERE deleted_at IS NULL",
                [],
                |r| r.get(0),
            )?)
        })?;
        if existing_count > 0 {
            db.with_write(|conn| set_setting(conn, KEY_IELTS_PATTERNS_100_SEEDED, "1"))?;
            return Ok(PatternImportReport {
                source_name: String::new(),
                imported_count: 0,
                updated_count: 0,
                warnings: Vec::new(),
            });
        }
    }

    let path = resources_dir.join("ielts_sentence_patterns.md");
    if !path.is_file() {
        if force {
            return Err(AppError::asset(
                "ASSET_PATTERN_READ_FAILED",
                format!("未找到内置 100 组句式手册 `{}`", path.display()),
                "可点击「导入句式」手动选择本地 .md 文件",
            ));
        }
        return Ok(PatternImportReport {
            source_name: String::new(),
            imported_count: 0,
            updated_count: 0,
            warnings: Vec::new(),
        });
    }

    let path_str = path.to_string_lossy().to_string();
    let report = import_patterns_from_file(db, &path_str, now)?;
    db.with_write(|conn| set_setting(conn, KEY_IELTS_PATTERNS_100_SEEDED, "1"))?;
    Ok(report)
}

pub fn list_patterns(db: &Database, filter: &PatternFilter) -> AppResult<PatternListResponse> {
    let cat_filter = filter
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "全部");
    let sub_filter = filter
        .sub_category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "全部");
    let status_filter = filter
        .status
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_ascii_lowercase();
    let query_lower = filter
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());

    db.with_read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT id, sync_id, source_name, category, sub_category, seq_no,
                    pattern_en, pattern_zh, example_en, prompt_zh, answer_en,
                    practice_cnt, last_input, last_practiced_at
               FROM sentence_patterns
              WHERE deleted_at IS NULL
              ORDER BY seq_no ASC, id ASC",
        )?;
        let all_rows = stmt
            .query_map([], |r| {
                let seq_raw: i64 = r.get(5)?;
                Ok(SentencePatternRecord {
                    id: r.get(0)?,
                    sync_id: r.get(1)?,
                    source_name: r.get(2)?,
                    category: r.get(3)?,
                    sub_category: r.get(4)?,
                    seq_no: seq_raw.max(0) as u32,
                    pattern_en: r.get(6)?,
                    pattern_zh: r.get(7)?,
                    example_en: r.get(8)?,
                    prompt_zh: r.get(9)?,
                    answer_en: r.get(10)?,
                    practice_cnt: r.get(11)?,
                    last_input: r.get(12)?,
                    last_practiced_at: r.get(13)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let total_count = all_rows.len();
        let mut cat_counts_map: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for row in &all_rows {
            *cat_counts_map.entry(row.category.clone()).or_insert(0) += 1;
        }
        let mut category_counts: Vec<CategoryCount> = Vec::new();
        for preferred in ["听力", "口语", "作文"] {
            if let Some(count) = cat_counts_map.remove(preferred) {
                category_counts.push(CategoryCount {
                    category: preferred.to_string(),
                    count,
                });
            }
        }
        for (cat, count) in cat_counts_map {
            category_counts.push(CategoryCount {
                category: cat,
                count,
            });
        }

        // Sub-categories follow the selected category
        let mut sub_categories: Vec<String> = Vec::new();
        for row in &all_rows {
            if cat_filter.is_some_and(|c| row.category != c) {
                continue;
            }
            if !row.sub_category.is_empty() && !sub_categories.contains(&row.sub_category) {
                sub_categories.push(row.sub_category.clone());
            }
        }

        let items: Vec<SentencePatternRecord> = all_rows
            .into_iter()
            .filter(|row| {
                if let Some(c) = cat_filter {
                    if row.category != c {
                        return false;
                    }
                }
                if let Some(s) = sub_filter {
                    if row.sub_category != s {
                        return false;
                    }
                }
                match status_filter.as_str() {
                    "unpracticed" if row.practice_cnt > 0 => return false,
                    "practiced" if row.practice_cnt == 0 => return false,
                    _ => {}
                }
                if let Some(ref q) = query_lower {
                    let seq_text = format!("{:03}", row.seq_no);
                    let hay = format!(
                        "{} {} {} {} {} {}",
                        seq_text,
                        row.seq_no,
                        row.pattern_en.to_ascii_lowercase(),
                        row.pattern_zh.to_ascii_lowercase(),
                        row.prompt_zh.to_ascii_lowercase(),
                        row.sub_category.to_ascii_lowercase()
                    );
                    if !hay.contains(q) {
                        return false;
                    }
                }
                true
            })
            .collect();

        Ok(PatternListResponse {
            items,
            total_count,
            category_counts,
            sub_categories,
        })
    })
}

pub fn submit_practice(
    db: &Database,
    id: i64,
    user_input: &str,
    now: i64,
) -> AppResult<PracticeSubmitResult> {
    let trimmed_input = user_input.trim();
    if trimmed_input.is_empty() {
        return Err(AppError::validation("请先写下英文句子再检查"));
    }

    let (answer_en, new_count) = db.transaction(|tx| {
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT answer_en, practice_cnt FROM sentence_patterns WHERE id = ?1 AND deleted_at IS NULL",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((answer_en, prev_cnt)) = row else {
            return Err(AppError::not_found(format!("句式题目 `{id}` 不存在")));
        };
        let next_cnt = prev_cnt.saturating_add(1);
        tx.execute(
            "UPDATE sentence_patterns
                SET practice_cnt = ?2,
                    last_input = ?3,
                    last_practiced_at = ?4,
                    updated_at = ?4
              WHERE id = ?1",
            params![id, next_cnt, trimmed_input, now],
        )?;
        Ok((answer_en, next_cnt))
    })?;

    let diff = evaluate_dictation(&answer_en, trimmed_input);
    let gec = check_local_gec_text(trimmed_input).ok();

    Ok(PracticeSubmitResult {
        id,
        practice_cnt: new_count,
        diff,
        gec,
        answer_en,
    })
}

// ---------------------------------------------------------------------------
// Tauri IPC Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn import_sentence_patterns(
    state: State<'_, AppState>,
    path: String,
) -> Result<PatternImportReport, String> {
    let db = state.db.clone();
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(60),
        "import_sentence_patterns",
        move || import_patterns_from_file(&db, &path, now),
    )
    .await
    .cmd()
}

#[tauri::command]
pub async fn import_builtin_sentence_patterns(
    state: State<'_, AppState>,
) -> Result<PatternImportReport, String> {
    let db = state.db.clone();
    let resources_dir = state.resources_dir.clone();
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(60),
        "import_builtin_sentence_patterns",
        move || seed_builtin_sentence_patterns(&db, &resources_dir, now, true),
    )
    .await
    .cmd()
}

#[tauri::command]
pub fn list_sentence_patterns(
    state: State<'_, AppState>,
    filter: Option<PatternFilter>,
) -> Result<PatternListResponse, String> {
    list_patterns(&state.db, &filter.unwrap_or_default()).cmd()
}

#[tauri::command]
pub async fn submit_sentence_practice(
    state: State<'_, AppState>,
    id: i64,
    user_input: String,
) -> Result<PracticeSubmitResult, String> {
    let db = state.db.clone();
    let now = now_ms();
    run_blocking_timeout(
        Duration::from_secs(35),
        "submit_sentence_practice",
        move || submit_practice(&db, id, &user_input, now),
    )
    .await
    .cmd()
}
