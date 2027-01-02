//! Mistake-notebook ingestion and FSRS review orchestration.

use mimir_core::fsrs_engine::{review_with_max_interval, FsrsCard, FsrsRating, FsrsState, DAY_MS};
use mimir_core::planner_engine::StudyPreferences;
use rusqlite::params;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::repo_fsrs::{
    delete_review_card, due_review_cards, enrich_card_context_meta, find_card_by_id,
    find_card_by_word, insert_new_card, insert_review_item_with_context, insert_review_log,
    list_review_cards, set_context_if_missing, update_card_state,
};
use crate::db::repo_materials::sentence_exists;
use crate::db::repo_settings::{get_setting, KEY_STUDY_PREFERENCES};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::ReviewCardDTO;

pub const ALLOWED_ERROR_TYPES: &[&str] =
    &["spelling_error", "grammar_form_error", "missing", "extra"];

/// Normalize a notebook word: trim, lowercase, straighten curly apostrophes,
/// strip surrounding punctuation while preserving internal apostrophes.
pub fn normalize_card_word(input: &str) -> AppResult<String> {
    let lowered = input
        .trim()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .to_lowercase();
    let cleaned = lowered
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        return Err(AppError::validation("错词不能为空"));
    }
    if cleaned.chars().count() > 100 {
        return Err(AppError::validation("错词长度不能超过 100 个字符"));
    }
    Ok(cleaned)
}

pub fn validate_error_type(error_type: &str) -> AppResult<&'static str> {
    for allowed in ALLOWED_ERROR_TYPES {
        if *allowed == error_type {
            return Ok(allowed);
        }
    }
    Err(AppError::validation(format!(
        "不支持的错词类型 `{error_type}`（允许 spelling_error / grammar_form_error / missing / extra）"
    )))
}

/// Deterministic card ID: one listening card per normalized word.
pub fn card_id_for_word(word: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"listening|");
    hasher.update(word.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("card_{}", &digest[..24])
}

/// Deterministic card ID for a saved sentence card.
pub fn card_id_for_sentence(sentence: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"sentence|");
    hasher.update(sentence.to_lowercase().as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("card_sent_{}", &digest[..20])
}

fn normalize_sentence_text(input: &str) -> AppResult<String> {
    let cleaned = input
        .trim()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        return Err(AppError::validation("句子内容不能为空"));
    }
    if cleaned.chars().count() > 600 {
        return Err(AppError::validation("句子长度不能超过 600 个字符"));
    }
    Ok(cleaned)
}

fn clean_opt(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Add a word or sentence directly to the dual-track FSRS review queue
/// (e.g. from the global selection popover or manual collection).
#[allow(clippy::too_many_arguments)]
pub fn add_review_item(
    db: &Database,
    item_type: &str,
    text: &str,
    translation: Option<&str>,
    note: Option<&str>,
    context_sentence_text: Option<&str>,
    source_audio_path: Option<&str>,
    now_ms: i64,
) -> AppResult<String> {
    add_review_item_with_meta(
        db,
        item_type,
        text,
        translation,
        note,
        context_sentence_text,
        source_audio_path,
        None,
        None,
        None,
        now_ms,
    )
}

/// Add a sentence/word card with optional source ownership metadata. Used by
/// blind-listening sentence promotion so the card carries the original audio
/// slice (`context_sentence_id`) and `book_id/unit_label` for scoped review.
#[allow(clippy::too_many_arguments)]
pub fn add_review_item_with_meta(
    db: &Database,
    item_type: &str,
    text: &str,
    translation: Option<&str>,
    note: Option<&str>,
    context_sentence_text: Option<&str>,
    source_audio_path: Option<&str>,
    context_sentence_id: Option<&str>,
    book_id: Option<&str>,
    unit_label: Option<&str>,
    now_ms: i64,
) -> AppResult<String> {
    let normalized_type = match item_type.trim() {
        "word" => "word",
        "sentence" => "sentence",
        other => {
            return Err(AppError::validation(format!(
                "不支持的复习卡片类型 `{other}`（仅允许 word 或 sentence）"
            )))
        }
    };
    let (module_type, normalized_text, card_id) = if normalized_type == "sentence" {
        let sentence = normalize_sentence_text(text)?;
        let id = card_id_for_sentence(&sentence);
        ("sentence", sentence, id)
    } else {
        let word = normalize_card_word(text)?;
        let id = card_id_for_word(&word);
        ("listening", word, id)
    };

    let translation_clean = clean_opt(translation);
    let note_clean = clean_opt(note);
    let context_clean = clean_opt(context_sentence_text);
    let audio_clean = clean_opt(source_audio_path);
    let sentence_id_clean = clean_opt(context_sentence_id);
    let book_id_clean = clean_opt(book_id);
    let unit_label_clean = clean_opt(unit_label);

    db.transaction(|tx| {
        if let Some(existing) = find_card_by_word(tx, module_type, &normalized_text)? {
            enrich_card_context_meta(
                tx,
                &existing.id,
                context_clean.as_deref(),
                translation_clean.as_deref(),
                note_clean.as_deref(),
                audio_clean.as_deref(),
                sentence_id_clean.as_deref(),
                book_id_clean.as_deref(),
                unit_label_clean.as_deref(),
            )?;
            return Ok(existing.id);
        }
        if insert_review_item_with_context(
            tx,
            &card_id,
            module_type,
            normalized_type,
            &normalized_text,
            context_clean.as_deref(),
            translation_clean.as_deref(),
            note_clean.as_deref(),
            audio_clean.as_deref(),
            Some("collection"),
            sentence_id_clean.as_deref(),
            book_id_clean.as_deref(),
            unit_label_clean.as_deref(),
            now_ms,
        )? {
            return Ok(card_id);
        }
        find_card_by_word(tx, module_type, &normalized_text)?
            .map(|card| card.id)
            .ok_or_else(|| AppError::coded("FSRS_ERROR", "复习卡片写入失败，请重试"))
    })
}

pub fn list_cards(
    db: &Database,
    item_type: Option<&str>,
    due_only: bool,
    query: Option<&str>,
    limit: usize,
    now_ms: i64,
) -> AppResult<Vec<ReviewCardDTO>> {
    if let Some(kind) = item_type.map(str::trim).filter(|s| !s.is_empty()) {
        if kind != "word" && kind != "sentence" {
            return Err(AppError::validation(format!(
                "不支持的复习卡片筛选类型 `{kind}`"
            )));
        }
    }
    db.with_read(|conn| list_review_cards(conn, item_type, due_only, query, now_ms, limit as i64))
}

pub fn delete_card(db: &Database, card_id: &str) -> AppResult<bool> {
    let trimmed = card_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("卡片 ID 不能为空"));
    }
    db.with_conn(|conn| delete_review_card(conn, trimmed))
}

/// Add a mistake to the FSRS notebook. Idempotent per normalized word:
/// existing scheduling state is preserved and its card ID is returned.
pub fn add_mistake(
    db: &Database,
    word: &str,
    sentence_id: &str,
    error_type: &str,
    now_ms: i64,
) -> AppResult<String> {
    let word = normalize_card_word(word)?;
    let error_type = validate_error_type(error_type)?;
    if sentence_id.trim().is_empty() {
        return Err(AppError::validation("缺少原句上下文，无法加入错词本"));
    }
    db.transaction(|tx| {
        if !sentence_exists(tx, sentence_id)? {
            return Err(AppError::not_found(format!(
                "原句 `{sentence_id}` 不存在，无法加入错词本"
            )));
        }
        if let Some(existing) = find_card_by_word(tx, "listening", &word)? {
            if existing.context_sentence_id.is_none() {
                set_context_if_missing(tx, &existing.id, sentence_id, Some(error_type))?;
            }
            return Ok(existing.id);
        }
        let card_id = card_id_for_word(&word);
        if insert_new_card(tx, &card_id, &word, sentence_id, Some(error_type), now_ms)? {
            return Ok(card_id);
        }
        // Defensive fallback for a unique-index race or legacy card ID.
        find_card_by_word(tx, "listening", &word)?
            .map(|card| card.id)
            .or_else(|| {
                find_card_by_id(tx, &card_id)
                    .ok()
                    .flatten()
                    .map(|card| card.id)
            })
            .ok_or_else(|| AppError::coded("FSRS_ERROR", "错词卡写入失败，请重试"))
    })
}

pub fn get_due_cards(db: &Database, limit: usize, now_ms: i64) -> AppResult<Vec<ReviewCardDTO>> {
    db.with_read(|conn| due_review_cards(conn, now_ms, limit as i64))
}

/// Apply a user rating to a card and record a review log atomically.
/// Honors optional `max_interval_days` from persisted `StudyPreferences`
/// (e.g. `<= 14` days in `Intensive` preset). Returns the next due timestamp (ms).
pub fn submit_rating(db: &Database, card_id: &str, rating: u8, now_ms: i64) -> AppResult<i64> {
    let rating = FsrsRating::from_u8(rating)
        .map_err(|err| AppError::coded("FSRS_ERROR", err.to_string()))?;
    db.transaction(|tx| {
        let record = find_card_by_id(tx, card_id)?
            .ok_or_else(|| AppError::not_found(format!("复习卡片 `{card_id}` 不存在")))?;
        let max_interval_days = get_setting(tx, KEY_STUDY_PREFERENCES)?
            .and_then(|raw| serde_json::from_str::<StudyPreferences>(&raw).ok())
            .and_then(|prefs| {
                prefs
                    .custom_max_interval_days
                    .or_else(|| prefs.intensity.default_max_interval_days())
            });
        let updated =
            review_with_max_interval(&record.fsrs_card(), rating, now_ms, max_interval_days)
                .map_err(|err| AppError::coded("FSRS_ERROR", err.to_string()))?;
        update_card_state(tx, card_id, &updated)?;
        let log_id = format!("review_{}", Uuid::new_v4().simple());
        insert_review_log(
            tx,
            &log_id,
            card_id,
            rating.as_u8(),
            now_ms,
            updated.scheduled_days,
        )?;
        Ok(updated.due_at)
    })
}

/// Mark a trivial word as known/skipped (`标熟 / 跳过`): advances the card out of
/// today's queue with an effortless long-interval review (`Easy` under the hood)
/// so the learner never has to agonize between Good and Easy on simple words.
pub fn mark_card_known(db: &Database, card_id: &str, now_ms: i64) -> AppResult<i64> {
    submit_rating(db, card_id, FsrsRating::Easy.as_u8(), now_ms)
}

/// Move explicitly confirmed dead cards (`R < 0.25` under `CatchupStrategy::RescueOnly`)
/// back to the waiting pool spread smoothly across future days by `daily_new_cap`.
/// Never called automatically during pause or normal review (Time Honesty).
pub fn reset_cards_to_waiting_pool(
    db: &Database,
    card_ids: &[String],
    daily_new_cap: u16,
    now_ms: i64,
) -> AppResult<usize> {
    if card_ids.is_empty() {
        return Ok(0);
    }
    let per_day = usize::from(daily_new_cap.max(5));
    db.transaction(|tx| {
        let mut reset_count = 0usize;
        for (idx, card_id) in card_ids.iter().enumerate() {
            let day_offset = (idx / per_day) as i64 + 1;
            let future_due = now_ms.saturating_add(day_offset.saturating_mul(DAY_MS));
            let fresh = FsrsCard {
                stability: 0.0,
                difficulty: 0.0,
                elapsed_days: 0,
                scheduled_days: 0,
                reps: 0,
                lapses: 0,
                state: FsrsState::New,
                due_at: future_due,
                last_review_at: None,
            };
            let affected = tx.execute(
                "UPDATE fsrs_cards
                    SET stability = ?2, difficulty = ?3, elapsed_days = ?4,
                        scheduled_days = ?5, reps = ?6, lapses = ?7, state = ?8,
                        due_at = ?9, last_review_at = ?10
                  WHERE id = ?1",
                params![
                    card_id,
                    fresh.stability,
                    fresh.difficulty,
                    fresh.elapsed_days,
                    fresh.scheduled_days,
                    fresh.reps,
                    fresh.lapses,
                    fresh.state.as_i64(),
                    fresh.due_at,
                    fresh.last_review_at
                ],
            )?;
            if affected > 0 {
                reset_count += 1;
            }
        }
        Ok(reset_count)
    })
}
