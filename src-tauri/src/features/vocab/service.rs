//! Vocabulary notebook & dual-mode study service (Context Reading + Anki Dictation).
//!
//! Strict one-way dependency: never accesses `repo_fsrs` directly; all FSRS queue
//! and review writes delegate to `crate::features::review::service`.

use std::fs;
use std::path::{Path, PathBuf};

use mimir_core::vocab_passage_parser::{
    build_cloze_sentence, grade_dictation, normalize_target_key, parse_vocab_passage,
    select_dictation_batch, DictationCandidateMeta, DictationOutcome, HighlightSyntax,
    ParsedVocabPassage, PassageSegment, VocabParseError,
};
use rand::seq::SliceRandom;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::repo_settings::{get_setting, set_setting, KEY_IELTS_VOCAB_22_SEEDED};
use crate::db::repo_voice::{find_default_profile, list_profiles};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::features::review::service as review_slice;
use crate::infra::tasks::TaskRegistry;
use crate::models::{AccentType, TtsProviderType, VoiceProfile};
use crate::services::dict_service::DictService;
use crate::services::tts::TtsManager;

use super::repo::{
    count_vocab_passages, delete_vocab_passage, delete_vocab_word, find_target_by_key,
    get_passage_target_with_chapter, get_vocab_passage, list_passage_targets, list_vocab_passages,
    list_vocab_words, set_passage_target_mastered, update_target_after_dictation,
    upsert_vocab_passage_and_targets, upsert_vocab_word, NewPassageTarget, VocabPassageSummary,
    VocabPassageTarget, VocabWord,
};

// ---------------------------------------------------------------------------
// Existing Vocab Notebook Service
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveVocabInput {
    pub word: String,
    #[serde(default)]
    pub phonetic: String,
    #[serde(default)]
    pub meaning_snapshot: String,
    #[serde(default)]
    pub context_sentence: Option<String>,
    #[serde(default)]
    pub source_module: Option<String>,
    #[serde(default)]
    pub source_ref_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_true")]
    pub enqueue_fsrs: bool,
}

fn default_true() -> bool {
    true
}

fn default_due_limit() -> usize {
    40
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveVocabResult {
    pub vocab_id: String,
    pub fsrs_card_id: Option<String>,
}

pub fn save_vocab_word(
    db: &Database,
    input: SaveVocabInput,
    now_ms: i64,
) -> AppResult<SaveVocabResult> {
    let word = review_slice::normalize_card_word(&input.word)?;
    let source_module = input
        .source_module
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("global")
        .to_string();
    let record = VocabWord {
        id: format!("voc_{}", Uuid::new_v4().simple()),
        word: word.clone(),
        phonetic: input.phonetic.trim().to_string(),
        meaning_snapshot: input.meaning_snapshot.trim().to_string(),
        context_sentence: input
            .context_sentence
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        source_module: source_module.clone(),
        source_ref_id: input
            .source_ref_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        tags: input.tags,
        created_at: now_ms,
        updated_at: now_ms,
    };

    let vocab_id = db.transaction(|tx| {
        let id = upsert_vocab_word(tx, &record)?;
        tx.execute(
            "INSERT INTO telemetry_events
                (id, event_type, module, topic_or_key, payload_json, duration_ms, is_correct, created_at)
             VALUES (?1, 'word_lookup', ?2, ?3, '{}', 0, NULL, ?4)",
            params![format!("tel_{}", Uuid::new_v4().simple()), source_module, word, now_ms],
        )?;
        Ok(id)
    })?;

    let fsrs_card_id = if input.enqueue_fsrs {
        let card_id = review_slice::add_review_item(
            db,
            "word",
            &record.word,
            if record.meaning_snapshot.is_empty() {
                None
            } else {
                Some(record.meaning_snapshot.as_str())
            },
            None,
            record.context_sentence.as_deref(),
            None,
            now_ms,
        )?;
        Some(card_id)
    } else {
        None
    };

    Ok(SaveVocabResult {
        vocab_id,
        fsrs_card_id,
    })
}

pub fn list_vocab(
    db: &Database,
    query: Option<&str>,
    source_module: Option<&str>,
    limit: usize,
) -> AppResult<Vec<VocabWord>> {
    db.with_read(|conn| list_vocab_words(conn, query, source_module, limit as i64))
}

pub fn delete_vocab(db: &Database, id: &str) -> AppResult<bool> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("生词 ID 不能为空"));
    }
    db.with_write(|conn| delete_vocab_word(conn, trimmed))
}

// ---------------------------------------------------------------------------
// Dual-Mode Vocabulary Passages & Anki Dictation Service
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPassageItemReport {
    pub path: String,
    pub passage_id: i64,
    pub title: String,
    pub chapter: String,
    pub target_count: usize,
    pub dict_miss_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub imported_count: usize,
    pub total_targets: usize,
    pub dict_miss_count: usize,
    pub warnings: Vec<String>,
    pub passages: Vec<ImportPassageItemReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabPassageDetail {
    pub passage: VocabPassageSummary,
    pub segments: Vec<PassageSegment>,
    pub targets: Vec<VocabPassageTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DictationSource {
    Passage {
        #[serde(rename = "passageId")]
        passage_id: i64,
        #[serde(rename = "excludeMastered", default = "default_true")]
        exclude_mastered: bool,
        #[serde(default)]
        shuffle: bool,
        #[serde(rename = "groupSize", default)]
        group_size: Option<usize>,
        #[serde(rename = "newRatioPct", default)]
        new_ratio_pct: Option<u8>,
        #[serde(rename = "excludeKeys", default)]
        exclude_keys: Vec<String>,
    },
    FsrsDue {
        #[serde(default = "default_due_limit")]
        limit: usize,
        #[serde(default)]
        chapter: Option<String>,
        #[serde(rename = "groupSize", default)]
        group_size: Option<usize>,
        #[serde(rename = "newRatioPct", default)]
        new_ratio_pct: Option<u8>,
        #[serde(rename = "excludeKeys", default)]
        exclude_keys: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationCard {
    pub card_key: String,
    pub target_id: Option<i64>,
    pub passage_id: Option<i64>,
    pub chapter: String,
    pub fsrs_card_id: Option<String>,
    pub target_key: String,
    pub surface: String,
    pub lemma: Option<String>,
    pub context_sentence: String,
    pub cloze_sentence: String,
    pub phonetic: String,
    pub meaning_snapshot: String,
    pub is_mastered: bool,
    pub last_grade: Option<String>,
    #[serde(default)]
    pub queue_tag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitDictationPayload {
    #[serde(default)]
    pub target_id: Option<i64>,
    #[serde(default)]
    pub fsrs_card_id: Option<String>,
    pub expected_surface: String,
    #[serde(default)]
    pub lemma: Option<String>,
    pub user_input: String,
    #[serde(default)]
    pub hints_used: u8,
    /// Optional explicit user rating (1..=4) chosen on card back; when omitted,
    /// `outcome.suggested_rating` is applied.
    #[serde(default)]
    pub rating_override: Option<u8>,
    /// When `false`, evaluates grade & diff without writing FSRS logs yet
    /// (used by UI card-front `Enter` before user confirms 1~4 on card back).
    /// Defaults to `true` for one-shot grading + FSRS persistence.
    #[serde(default = "default_true")]
    pub commit_fsrs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationSubmitResult {
    pub outcome: DictationOutcome,
    pub applied_rating: u8,
    pub vocab_word_id: Option<String>,
    pub fsrs_card_id: Option<String>,
    pub next_due_at: Option<i64>,
}

/// Expand input paths: any directory path expands to all `.md` files inside it
/// in sorted filename order (`01_自然地理.md` .. `22_时间日期.md`).
fn expand_markdown_paths(paths: &[String]) -> AppResult<Vec<PathBuf>> {
    let mut expanded: Vec<PathBuf> = Vec::new();
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        if path.is_dir() {
            let entries = fs::read_dir(&path).map_err(|err| {
                AppError::asset(
                    "ASSET_MD_READ_FAILED",
                    format!("读取短文目录 `{}` 失败：{err}", path.display()),
                    "请检查目录路径与读取权限后重试",
                )
            })?;
            let mut dir_files: Vec<PathBuf> = Vec::new();
            for entry in entries {
                let entry = entry.map_err(|err| {
                    AppError::asset(
                        "ASSET_MD_READ_FAILED",
                        format!("遍历短文目录 `{}` 失败：{err}", path.display()),
                        "请检查目录权限后重试",
                    )
                })?;
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
                {
                    dir_files.push(p);
                }
            }
            dir_files.sort();
            expanded.extend(dir_files);
        } else {
            expanded.push(path);
        }
    }
    if expanded.is_empty() {
        return Err(AppError::asset(
            "ASSET_MD_READ_FAILED",
            "未选择或未在目录中找到任何 .md 短文文件",
            "请选择一个或多个带高亮词标记的 Markdown 文件，或选择包含 22 章短文的文件夹",
        ));
    }
    Ok(expanded)
}

fn format_combined_phonetic(uk: &str, us: &str) -> String {
    let uk_t = uk.trim();
    let us_t = us.trim();
    match (uk_t.is_empty(), us_t.is_empty()) {
        (true, true) => String::new(),
        (false, true) => uk_t.to_string(),
        (true, false) => us_t.to_string(),
        (false, false) => {
            if uk_t == us_t {
                uk_t.to_string()
            } else {
                format!("UK {uk_t} · US {us_t}")
            }
        }
    }
}

struct PreparedPassageImport {
    path_display: String,
    raw_md: String,
    parsed: ParsedVocabPassage,
    targets: Vec<NewPassageTarget>,
    dict_miss_count: usize,
    missed_samples: Vec<String>,
}

/// Batch validate, parse, enrich from local `ECDICT-lite`, and atomically write
/// all Markdown vocabulary passages in one SQLite transaction.
/// Any file read error or empty-highlights file aborts the whole batch before
/// touching SQLite (zero dirty rows).
pub fn import_vocab_passages(
    db: &Database,
    dict: &DictService,
    paths: &[String],
    syntax: HighlightSyntax,
    now_ms: i64,
) -> AppResult<ImportReport> {
    let md_paths = expand_markdown_paths(paths)?;

    // Phase 1: Read & parse every file in memory before opening any write transaction.
    let mut raw_parsed: Vec<(String, String, ParsedVocabPassage)> =
        Vec::with_capacity(md_paths.len());
    let mut all_lookup_keys: Vec<String> = Vec::new();

    for path in &md_paths {
        let display = path.display().to_string();
        let bytes = fs::read(path).map_err(|err| {
            AppError::asset(
                "ASSET_MD_READ_FAILED",
                format!("读取 Markdown 文件 `{display}` 失败：{err}"),
                "请确认文件存在且具有读取权限",
            )
        })?;
        let raw_md = String::from_utf8(bytes).map_err(|err| {
            AppError::asset(
                "ASSET_MD_READ_FAILED",
                format!("Markdown 文件 `{display}` 不是合法的 UTF-8 编码：{err}"),
                "请将文件另存为 UTF-8 编码后重新导入",
            )
        })?;
        let stem = path.file_stem().and_then(|s| s.to_str());
        let parsed = parse_vocab_passage(&raw_md, syntax, stem).map_err(|err| match err {
            VocabParseError::NoHighlights => AppError::asset(
                "ASSET_MD_NO_HIGHLIGHTS",
                format!(
                    "文件 `{display}` 中未检测到任何高亮目标词（当前模式：{}）",
                    syntax.as_str()
                ),
                "请检查短文中的 `==高亮==` 标记，或切换为 `**加粗**` / `自动检测` 模式重新导入",
            ),
        })?;

        for t in &parsed.targets {
            all_lookup_keys.push(t.target_key.clone());
        }
        raw_parsed.push((display, raw_md, parsed));
    }

    // Phase 2: Batch look up ECDICT-lite (single lock, fast cached queries).
    let dict_map = dict.batch_lookup_with_lemma(&all_lookup_keys);

    let mut prepared: Vec<PreparedPassageImport> = Vec::with_capacity(raw_parsed.len());
    let mut total_targets = 0usize;
    let mut total_dict_misses = 0usize;
    let mut warnings: Vec<String> = Vec::new();

    for (path_display, raw_md, parsed) in raw_parsed {
        let mut targets: Vec<NewPassageTarget> = Vec::with_capacity(parsed.targets.len());
        let mut miss_count = 0usize;
        let mut missed_samples: Vec<String> = Vec::new();

        for extracted in &parsed.targets {
            let lookup_key =
                crate::services::dict_service::normalize_query_phrase(&extracted.target_key);
            let (phonetic, meaning_snapshot, lemma) = match dict_map.get(&lookup_key) {
                Some(found) => (
                    format_combined_phonetic(&found.entry.phonetic_uk, &found.entry.phonetic_us),
                    found.entry.translation.clone(),
                    found.lemma.clone(),
                ),
                None => {
                    miss_count += 1;
                    if missed_samples.len() < 5 {
                        missed_samples.push(extracted.surface.clone());
                    }
                    (String::new(), String::new(), None)
                }
            };
            targets.push(NewPassageTarget {
                target_key: extracted.target_key.clone(),
                surface: extracted.surface.clone(),
                lemma,
                context_sentence: extracted.context_sentence.clone(),
                cloze_sentence: extracted.cloze_sentence.clone(),
                phonetic,
                meaning_snapshot,
                occurrence_count: i64::from(extracted.occurrence_count),
                sort_order: i64::from(extracted.sort_order),
            });
        }

        total_targets += targets.len();
        total_dict_misses += miss_count;
        if miss_count > 0 {
            warnings.push(format!(
                "ASSET_DICT_MISS: 《{}》有 {} 个词条未命中本地词典（如：{}），可在学习时手动补充释义",
                parsed.title,
                miss_count,
                missed_samples.join("、")
            ));
        }

        prepared.push(PreparedPassageImport {
            path_display,
            raw_md,
            parsed,
            targets,
            dict_miss_count: miss_count,
            missed_samples,
        });
    }

    // Phase 3: Commit the entire batch inside ONE SQLite transaction.
    let item_reports = db.transaction(|tx| {
        let mut reports: Vec<ImportPassageItemReport> = Vec::with_capacity(prepared.len());
        for (idx, item) in prepared.iter().enumerate() {
            let ts = now_ms.saturating_add(idx as i64);
            let passage_id = upsert_vocab_passage_and_targets(
                tx,
                &item.parsed.title,
                &item.parsed.chapter,
                item.parsed.highlight_mode.as_str(),
                &item.raw_md,
                &item.targets,
                ts,
            )?;
            let _ = &item.missed_samples;
            reports.push(ImportPassageItemReport {
                path: item.path_display.clone(),
                passage_id,
                title: item.parsed.title.clone(),
                chapter: item.parsed.chapter.clone(),
                target_count: item.targets.len(),
                dict_miss_count: item.dict_miss_count,
            });
        }
        Ok(reports)
    })?;

    Ok(ImportReport {
        imported_count: item_reports.len(),
        total_targets,
        dict_miss_count: total_dict_misses,
        warnings,
        passages: item_reports,
    })
}

/// Seed or force-import the bundled 22 IELTS vocabulary book chapters from
/// `<resources_dir>/ielts_vocab_chapters/`.
pub fn seed_builtin_ielts_vocab_passages(
    db: &Database,
    dict: &DictService,
    resources_dir: &Path,
    now_ms: i64,
    force: bool,
) -> AppResult<ImportReport> {
    if !force {
        if db
            .with_read(|conn| get_setting(conn, KEY_IELTS_VOCAB_22_SEEDED))?
            .as_deref()
            == Some("1")
        {
            return Ok(ImportReport {
                imported_count: 0,
                total_targets: 0,
                dict_miss_count: 0,
                warnings: Vec::new(),
                passages: Vec::new(),
            });
        }
        if db.with_read(count_vocab_passages)? > 0 {
            db.with_write(|conn| set_setting(conn, KEY_IELTS_VOCAB_22_SEEDED, "1"))?;
            return Ok(ImportReport {
                imported_count: 0,
                total_targets: 0,
                dict_miss_count: 0,
                warnings: Vec::new(),
                passages: Vec::new(),
            });
        }
    }

    let chapters_dir = resources_dir.join("ielts_vocab_chapters");
    if !chapters_dir.is_dir() {
        if force {
            return Err(AppError::asset(
                "ASSET_MD_READ_FAILED",
                format!("未找到内置雅思 22 章短文目录 `{}`", chapters_dir.display()),
                "可使用「导入文件夹」手动选择本地短文目录",
            ));
        }
        return Ok(ImportReport {
            imported_count: 0,
            total_targets: 0,
            dict_miss_count: 0,
            warnings: Vec::new(),
            passages: Vec::new(),
        });
    }

    let dir_str = chapters_dir.to_string_lossy().to_string();
    let report = import_vocab_passages(
        db,
        dict,
        &[dir_str],
        HighlightSyntax::DoubleAsterisk,
        now_ms,
    )?;
    db.with_write(|conn| set_setting(conn, KEY_IELTS_VOCAB_22_SEEDED, "1"))?;
    Ok(report)
}

pub fn list_passages(db: &Database, chapter: Option<&str>) -> AppResult<Vec<VocabPassageSummary>> {
    db.with_read(|conn| list_vocab_passages(conn, chapter))
}

pub fn get_passage_detail(db: &Database, passage_id: i64) -> AppResult<VocabPassageDetail> {
    let (row, targets) = db.with_read(|conn| {
        let Some(row) = get_vocab_passage(conn, passage_id)? else {
            return Err(AppError::not_found(format!(
                "背单词短文 `{passage_id}` 不存在"
            )));
        };
        let targets = list_passage_targets(conn, passage_id)?;
        Ok((row, targets))
    })?;

    let syntax = HighlightSyntax::parse_stored(&row.summary.highlight_mode);
    let segments = match parse_vocab_passage(&row.raw_md, syntax, Some(&row.summary.title)) {
        Ok(parsed) => parsed.segments,
        Err(_) => vec![PassageSegment::Text {
            content: row.raw_md,
        }],
    };

    Ok(VocabPassageDetail {
        passage: row.summary,
        segments,
        targets,
    })
}

pub fn toggle_target_mastered(db: &Database, target_id: i64, mastered: bool) -> AppResult<()> {
    let updated = db.with_write(|conn| set_passage_target_mastered(conn, target_id, mastered))?;
    if !updated {
        return Err(AppError::not_found(format!("目标词 `{target_id}` 不存在")));
    }
    Ok(())
}

pub fn delete_passage(db: &Database, passage_id: i64) -> AppResult<bool> {
    db.with_write(|conn| delete_vocab_passage(conn, passage_id))
}

fn grade_error_priority(last_grade: Option<&str>) -> u8 {
    match last_grade.map(|g| g.trim().to_ascii_lowercase()).as_deref() {
        Some("wrong") => 3,
        Some("lemma_only") => 2,
        Some("minor_typo") => 1,
        _ => 0,
    }
}

fn queue_tag_for(is_new: bool, is_wrong: bool) -> String {
    if is_wrong {
        "review_wrong".to_string()
    } else if is_new {
        "new".to_string()
    } else {
        "review".to_string()
    }
}

pub fn build_dictation_queue(
    db: &Database,
    source: DictationSource,
    now_ms: i64,
) -> AppResult<Vec<DictationCard>> {
    match source {
        DictationSource::Passage {
            passage_id,
            exclude_mastered,
            shuffle,
            group_size,
            new_ratio_pct,
            exclude_keys,
        } => {
            let (chapter, targets) = db.with_read(|conn| {
                let Some(row) = get_vocab_passage(conn, passage_id)? else {
                    return Err(AppError::not_found(format!(
                        "背单词短文 `{passage_id}` 不存在"
                    )));
                };
                let targets = list_passage_targets(conn, passage_id)?;
                Ok((row.summary.chapter, targets))
            })?;

            let excluded: std::collections::HashSet<String> = exclude_keys.into_iter().collect();

            let mut cards: Vec<DictationCard> = targets
                .into_iter()
                .filter(|t| !exclude_mastered || !t.is_mastered)
                .map(|t| {
                    let prio = grade_error_priority(t.last_grade.as_deref());
                    let is_wrong = prio > 0;
                    let is_new = t.last_grade.is_none();
                    DictationCard {
                        card_key: format!("target_{}", t.id),
                        target_id: Some(t.id),
                        passage_id: Some(t.passage_id),
                        chapter: chapter.clone(),
                        fsrs_card_id: None,
                        target_key: t.target_key,
                        surface: t.surface,
                        lemma: t.lemma,
                        context_sentence: t.context_sentence,
                        cloze_sentence: t.cloze_sentence,
                        phonetic: t.phonetic,
                        meaning_snapshot: t.meaning_snapshot,
                        is_mastered: t.is_mastered,
                        last_grade: t.last_grade,
                        queue_tag: queue_tag_for(is_new, is_wrong),
                    }
                })
                .filter(|c| !excluded.contains(&c.card_key))
                .collect();

            if let Some(size) = group_size.filter(|&s| s > 0) {
                let ratio = new_ratio_pct.unwrap_or(70).min(100);
                let metas: Vec<DictationCandidateMeta> = cards
                    .iter()
                    .enumerate()
                    .map(|(idx, c)| {
                        let prio = grade_error_priority(c.last_grade.as_deref());
                        DictationCandidateMeta {
                            is_new: c.last_grade.is_none(),
                            is_wrong: prio > 0,
                            error_priority: prio,
                            sort_order: idx,
                        }
                    })
                    .collect();
                let batch = select_dictation_batch(&metas, size, ratio);
                let mut picked = Vec::with_capacity(batch.indices.len());
                for idx in batch.indices {
                    if let Some(card) = cards.get(idx) {
                        picked.push(card.clone());
                    }
                }
                cards = picked;
            } else if shuffle && cards.len() > 1 {
                let mut rng = rand::thread_rng();
                cards.shuffle(&mut rng);
            }
            Ok(cards)
        }
        DictationSource::FsrsDue {
            limit,
            chapter,
            group_size,
            new_ratio_pct,
            exclude_keys,
        } => {
            let fetch_limit = group_size
                .map(|s| s.max(limit).max(100))
                .unwrap_or(limit)
                .clamp(1, 500);
            let due_cards = review_slice::list_due_vocab_word_cards(
                db,
                chapter.as_deref(),
                now_ms,
                fetch_limit,
            )?;
            let excluded: std::collections::HashSet<String> = exclude_keys.into_iter().collect();
            let mut result: Vec<DictationCard> = Vec::with_capacity(due_cards.len());
            for card in due_cards {
                let card_key = format!("fsrs_{}", card.card_id);
                if excluded.contains(&card_key) {
                    continue;
                }
                let norm_key = normalize_target_key(&card.word);
                let matched_target = db.with_read(|conn| {
                    find_target_by_key(conn, &norm_key, card.chapter.as_deref())
                })?;

                if let Some((target, target_chapter)) = matched_target {
                    let fallback_sentence = card.sentence_text.unwrap_or_default();
                    let context_sentence = if target.context_sentence.is_empty() {
                        fallback_sentence
                    } else {
                        target.context_sentence
                    };
                    let cloze_sentence = if target.cloze_sentence.is_empty() {
                        build_cloze_sentence(&context_sentence, &card.word)
                    } else {
                        target.cloze_sentence
                    };
                    let prio = grade_error_priority(target.last_grade.as_deref());
                    let is_wrong = prio > 0 || card.reps > 0;
                    let is_new = target.last_grade.is_none() && card.reps == 0;
                    result.push(DictationCard {
                        card_key,
                        target_id: Some(target.id),
                        passage_id: Some(target.passage_id),
                        chapter: target_chapter,
                        fsrs_card_id: Some(card.card_id),
                        target_key: target.target_key,
                        surface: target.surface,
                        lemma: target.lemma,
                        context_sentence,
                        cloze_sentence,
                        phonetic: target.phonetic,
                        meaning_snapshot: if target.meaning_snapshot.is_empty() {
                            card.translation.unwrap_or_default()
                        } else {
                            target.meaning_snapshot
                        },
                        is_mastered: target.is_mastered,
                        last_grade: target.last_grade,
                        queue_tag: queue_tag_for(is_new, is_wrong),
                    });
                } else {
                    let context = card.sentence_text.unwrap_or_default();
                    let cloze = build_cloze_sentence(&context, &card.word);
                    let is_wrong = card.reps > 0;
                    let is_new = card.reps == 0;
                    result.push(DictationCard {
                        card_key,
                        target_id: None,
                        passage_id: None,
                        chapter: card.chapter.unwrap_or_default(),
                        fsrs_card_id: Some(card.card_id),
                        target_key: norm_key,
                        surface: card.word,
                        lemma: None,
                        context_sentence: context,
                        cloze_sentence: cloze,
                        phonetic: String::new(),
                        meaning_snapshot: card.translation.unwrap_or_default(),
                        is_mastered: false,
                        last_grade: None,
                        queue_tag: queue_tag_for(is_new, is_wrong),
                    });
                }
            }

            if let Some(size) = group_size.filter(|&s| s > 0) {
                let ratio = new_ratio_pct.unwrap_or(70).min(100);
                let metas: Vec<DictationCandidateMeta> = result
                    .iter()
                    .enumerate()
                    .map(|(idx, c)| {
                        let prio = grade_error_priority(c.last_grade.as_deref())
                            .max(if c.queue_tag == "review_wrong" { 2 } else { 0 });
                        DictationCandidateMeta {
                            is_new: c.queue_tag == "new",
                            is_wrong: c.queue_tag == "review_wrong",
                            error_priority: prio,
                            sort_order: idx,
                        }
                    })
                    .collect();
                let batch = select_dictation_batch(&metas, size, ratio);
                let mut picked = Vec::with_capacity(batch.indices.len());
                for idx in batch.indices {
                    if let Some(card) = result.get(idx) {
                        picked.push(card.clone());
                    }
                }
                result = picked;
            } else {
                result.truncate(limit.clamp(1, 500));
            }
            Ok(result)
        }
    }
}

pub fn submit_dictation(
    db: &Database,
    payload: SubmitDictationPayload,
    now_ms: i64,
) -> AppResult<DictationSubmitResult> {
    let target_ctx = if let Some(tid) = payload.target_id {
        db.with_read(|conn| get_passage_target_with_chapter(conn, tid))?
    } else {
        None
    };

    let expected_surface = target_ctx
        .as_ref()
        .map(|(t, _)| t.surface.as_str())
        .unwrap_or(payload.expected_surface.as_str());
    let effective_lemma = payload
        .lemma
        .as_deref()
        .or_else(|| target_ctx.as_ref().and_then(|(t, _)| t.lemma.as_deref()));

    let outcome = grade_dictation(
        expected_surface,
        effective_lemma,
        &payload.user_input,
        payload.hints_used,
    );

    let applied_rating = match payload.rating_override {
        Some(r) if (1..=4).contains(&r) => r,
        Some(invalid) => {
            return Err(AppError::validation(format!(
                "FSRS 评分 `{invalid}` 非法（仅允许 1~4）"
            )));
        }
        None => outcome.suggested_rating,
    };

    if !payload.commit_fsrs {
        return Ok(DictationSubmitResult {
            outcome,
            applied_rating,
            vocab_word_id: target_ctx
                .as_ref()
                .and_then(|(t, _)| t.vocab_word_id.clone()),
            fsrs_card_id: payload.fsrs_card_id,
            next_due_at: None,
        });
    }

    let mut synced_vocab_word_id: Option<String> = None;
    let mut word_for_fsrs = expected_surface.to_string();
    let mut translation_for_fsrs: Option<String> = None;
    let mut note_for_fsrs: Option<String> = None;
    let mut context_for_fsrs: Option<String> = None;
    let mut chapter_for_fsrs: Option<String> = None;

    if let Some((target, chapter)) = &target_ctx {
        word_for_fsrs = target.surface.clone();
        if !target.meaning_snapshot.trim().is_empty() {
            translation_for_fsrs = Some(target.meaning_snapshot.clone());
        }
        if let Some(lem) = &target.lemma {
            note_for_fsrs = Some(format!("原形：{lem}"));
        }
        if !target.context_sentence.trim().is_empty() {
            context_for_fsrs = Some(target.context_sentence.clone());
        }
        if !chapter.trim().is_empty() {
            chapter_for_fsrs = Some(chapter.clone());
        }

        let normalized_word = review_slice::normalize_card_word(&target.surface)?;
        let tags = if chapter.trim().is_empty() {
            vec!["短文背词".to_string()]
        } else {
            vec!["短文背词".to_string(), chapter.clone()]
        };
        let vocab_record = VocabWord {
            id: format!("voc_{}", Uuid::new_v4().simple()),
            word: normalized_word,
            phonetic: target.phonetic.clone(),
            meaning_snapshot: target.meaning_snapshot.clone(),
            context_sentence: context_for_fsrs.clone(),
            source_module: "vocab".to_string(),
            source_ref_id: Some(format!("passage_{}", target.passage_id)),
            tags,
            created_at: now_ms,
            updated_at: now_ms,
        };
        let grade_str = outcome.grade.as_str();
        let target_id = target.id;
        let passage_id = target.passage_id;
        let vid = db.transaction(|tx| {
            let vid = upsert_vocab_word(tx, &vocab_record)?;
            update_target_after_dictation(
                tx,
                target_id,
                passage_id,
                Some(&vid),
                grade_str,
                now_ms,
            )?;
            Ok(vid)
        })?;
        synced_vocab_word_id = Some(vid);
    }

    // Delegate FSRS card creation/update & review_logs persistence strictly through
    // `features/review/service` (never directly accessing `repo_fsrs`).
    let (fsrs_card_id, next_due_at) = if let Some(existing_card_id) = payload
        .fsrs_card_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match review_slice::submit_rating(db, existing_card_id, applied_rating, now_ms) {
            Ok(due) => (existing_card_id.to_string(), due),
            Err(_) => review_slice::record_vocab_dictation_review(
                db,
                &word_for_fsrs,
                translation_for_fsrs.as_deref(),
                note_for_fsrs.as_deref(),
                context_for_fsrs.as_deref(),
                chapter_for_fsrs.as_deref(),
                applied_rating,
                now_ms,
            )?,
        }
    } else {
        review_slice::record_vocab_dictation_review(
            db,
            &word_for_fsrs,
            translation_for_fsrs.as_deref(),
            note_for_fsrs.as_deref(),
            context_for_fsrs.as_deref(),
            chapter_for_fsrs.as_deref(),
            applied_rating,
            now_ms,
        )?
    };

    Ok(DictationSubmitResult {
        outcome,
        applied_rating,
        vocab_word_id: synced_vocab_word_id,
        fsrs_card_id: Some(fsrs_card_id),
        next_due_at: Some(next_due_at),
    })
}

fn parse_requested_accent(raw: Option<&str>) -> Option<AccentType> {
    let s = raw?.trim().to_ascii_lowercase();
    match s.as_str() {
        "en-gb" | "gb" | "uk" | "british" => Some(AccentType::EnGb),
        "en-us" | "us" | "american" => Some(AccentType::EnUs),
        "en-au" | "au" | "australian" => Some(AccentType::EnAu),
        "en-in" | "in" | "indian" => Some(AccentType::EnIn),
        _ => None,
    }
}

fn select_voice_profiles(
    db: &Database,
    accent: Option<&str>,
) -> AppResult<(VoiceProfile, Option<VoiceProfile>)> {
    let profiles = db.with_read(list_profiles)?;
    let default_profile = db.with_read(find_default_profile)?;
    let desired_accent = parse_requested_accent(accent);

    let primary = desired_accent
        .and_then(|acc| profiles.iter().find(|p| p.accent == acc).cloned())
        .or(default_profile)
        .or_else(|| profiles.first().cloned())
        .ok_or_else(|| {
            AppError::cfg(
                "CFG_TTS_NO_PROFILE",
                "还没有可用的语音音色配置，无法朗读单词",
                "请先在「设置 -> 音色选择」中恢复默认音色",
            )
        })?;

    let offline_fallback = profiles.into_iter().find(|p| {
        p.id != primary.id
            && matches!(
                p.provider_type,
                TtsProviderType::System | TtsProviderType::LocalOnnx
            )
    });

    Ok((primary, offline_fallback))
}

/// Synthesize (or fetch from `TtsCache`) local audio for a word or sentence,
/// bound to `tasks: &TaskRegistry` via `CancellationToken` + RAII `TaskGuard`.
pub async fn get_word_tts_audio_with_cancel(
    db: &Database,
    tts: &TtsManager,
    tasks: &TaskRegistry,
    word: &str,
    accent: Option<&str>,
    task_id: Option<&str>,
) -> AppResult<String> {
    let cleaned = word.trim();
    if cleaned.is_empty() {
        return Err(AppError::validation("朗读内容不能为空"));
    }

    let resolved_task_id = task_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("vocab_word_tts")
        .to_string();
    let task_guard = tasks.register(resolved_task_id);
    let token = task_guard.token();

    let (primary, offline_fallback) = select_voice_profiles(db, accent)?;

    let primary_res = tokio::select! {
        _ = token.cancelled() => {
            return Err(AppError::coded("TASK_CANCELLED", "单词朗读任务已取消"));
        }
        res = tts.synthesize(cleaned, &primary, 1.0) => res,
    };

    match primary_res {
        Ok(synth) => Ok(synth.audio_local_path),
        Err(primary_err) => {
            if token.is_cancelled() {
                return Err(AppError::coded("TASK_CANCELLED", "单词朗读任务已取消"));
            }
            if let Some(fallback) = offline_fallback {
                let fb_res = tokio::select! {
                    _ = token.cancelled() => {
                        return Err(AppError::coded("TASK_CANCELLED", "单词朗读任务已取消"));
                    }
                    res = tts.synthesize(cleaned, &fallback, 1.0) => res,
                };
                if let Ok(synth) = fb_res {
                    return Ok(synth.audio_local_path);
                }
            }
            Err(AppError::ext(
                "EXT_TTS_SYNTHESIS_FAILED",
                format!("单词发音合成失败：{primary_err}"),
                "请检查网络连接或在「设置 -> 音色选择」切换离线系统语音",
            ))
        }
    }
}
