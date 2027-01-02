//! Snapshot export/apply for WebDAV sync (docs/06_IMPLEMENTATION_CONTRACTS.md §3.3).
//!
//! SQL for the sync domain lives here, like every other listening/review
//! repository. Both functions take `&Connection` so they can run inside the
//! caller-owned transaction opened by `sync_service::sync_now` (via
//! `Database::transaction`).
//!
//! ## Device-local data never leaves the device
//!
//! `audio_path` is device-local and is **not** part of the snapshot model.
//! `export_snapshot` therefore never includes it, and `apply_snapshot`:
//! - keeps the existing local `audio_path` (and `created_at`) when a material
//!   with the same ID already exists: only `module_type`, `title` and
//!   `total_sentences` are refreshed;
//! - inserts a remote-only material with `audio_path = ''`. The listening list
//!   hides materials without a local audio file; re-importing the same
//!   audio/SRT locally (deterministic material ID) repairs the path.
//!
//! ## Upsert and foreign keys
//!
//! All writes use `INSERT ... ON CONFLICT(id) DO ...`, never
//! `INSERT OR REPLACE` (which deletes and re-inserts the row, firing
//! `ON DELETE CASCADE` and wiping dependent review logs / dictation logs).
//! Materials, sentences and cards use `DO UPDATE`; append-only logs
//! (`dictation_logs`, `review_logs`) use `DO NOTHING` so an existing local log
//! is never rewritten on an ID collision. Rows are written in FK order:
//! materials -> sentences -> dictationLogs -> fsrsCards -> reviewLogs.
//!
//! `apply_snapshot` may receive a snapshot that has not been through
//! `sync_merge::merge_snapshots` (raw remote file, tests, future callers).
//! Before writing anything it therefore prepares and validates the data:
//!
//! - duplicate IDs inside the snapshot are collapsed (last occurrence wins,
//!   matching sequential upsert; output sorted by ID);
//! - sentences whose parent material is missing (neither local nor in the
//!   snapshot) are skipped with a warning;
//! - dictation logs whose sentence is missing are skipped with a warning;
//! - cards whose logical key `(module_type, word)` already exists locally
//!   under a different ID, duplicate logical keys inside the snapshot, or a
//!   card ID reused for a different logical key are rejected with
//!   `SYNC_REMOTE_INVALID` (so the caller's transaction rolls back cleanly).
//!   Such input must go through `merge_snapshots` first, which resolves the
//!   aliases for review logs;
//! - a card `state` outside `0..=3` is rejected with `SYNC_REMOTE_INVALID`;
//! - `context_sentence_id` absent from the surviving sentence set is written
//!   as `NULL`;
//! - review logs whose card is missing (neither a local card nor in the
//!   snapshot) are skipped with a warning.
//!
//! These guards mean the function is FK-safe and side-effect free on validation
//! errors even when called directly without a transaction.

use std::collections::{BTreeMap, HashMap, HashSet};

use mimir_core::planner_engine::StudyPreferences;
use rusqlite::{params, Connection};

use crate::db::repo_settings::{get_setting, set_setting, KEY_STUDY_PREFERENCES};
use crate::error::{AppError, AppResult};
use crate::models::{
    SyncAnalyzedSentence, SyncDictationLog, SyncFsrsCard, SyncMaterial, SyncReadingAnnotation,
    SyncReviewLog, SyncScratchpadNote, SyncSentence, SyncSnapshot, SyncVocabPassage,
    SyncVocabPassageTarget, SyncVocabWord,
};

/// Version written to (and expected from) snapshots. Only version 1 exists.
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;

const REMOTE_INVALID: &str = "SYNC_REMOTE_INVALID";

/// Read the local learning state as a portable snapshot. Rows are ordered by
/// ID so exports are stable and deterministic. `audio_path` is intentionally
/// absent from the snapshot model; timestamps and FSRS state are copied
/// verbatim (`state` is its integer code 0..=3).
pub fn export_snapshot(conn: &Connection, device_id: &str, now_ms: i64) -> AppResult<SyncSnapshot> {
    Ok(SyncSnapshot {
        schema_version: SNAPSHOT_SCHEMA_VERSION,
        exported_at: now_ms,
        device_id: device_id.to_string(),
        materials: export_materials(conn)?,
        sentences: export_sentences(conn)?,
        dictation_logs: export_dictation_logs(conn)?,
        fsrs_cards: export_cards(conn)?,
        review_logs: export_review_logs(conn)?,
        vocab_passages: export_vocab_passages(conn)?,
        vocab_passage_targets: export_vocab_passage_targets(conn)?,
        scratchpad_notes: export_scratchpad_notes(conn)?,
        vocab_words: export_vocab_words(conn)?,
        reading_annotations: export_reading_annotations(conn)?,
        analyzed_sentences: export_analyzed_sentences(conn)?,
        study_preferences: export_study_preferences(conn)?,
    })
}

fn export_scratchpad_notes(conn: &Connection) -> AppResult<Vec<SyncScratchpadNote>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, content_md, scope_type, scope_ref_id, updated_at, deleted_at
           FROM scratchpad_notes ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncScratchpadNote {
            id: row.get(0)?,
            title: row.get(1)?,
            content_md: row.get(2)?,
            scope_type: row.get(3)?,
            scope_ref_id: row.get(4)?,
            updated_at: row.get(5)?,
            deleted_at: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_vocab_words(conn: &Connection) -> AppResult<Vec<SyncVocabWord>> {
    let mut stmt = conn.prepare(
        "SELECT id, word, phonetic, meaning_snapshot, context_sentence, source_module,
                source_ref_id, tags_json, created_at, updated_at, deleted_at
           FROM vocab_words ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncVocabWord {
            id: row.get(0)?,
            word: row.get(1)?,
            phonetic: row.get(2)?,
            meaning_snapshot: row.get(3)?,
            context_sentence: row.get(4)?,
            source_module: row.get(5)?,
            source_ref_id: row.get(6)?,
            tags_json: row.get(7)?,
            created_at: row.get(8)?,
            updated_at: row.get(9)?,
            deleted_at: row.get(10)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_reading_annotations(conn: &Connection) -> AppResult<Vec<SyncReadingAnnotation>> {
    let mut stmt = conn.prepare(
        "SELECT id, passage_id, paragraph_key, start_offset, end_offset,
                highlight_color, note_md, updated_at, deleted_at
           FROM reading_annotations ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncReadingAnnotation {
            id: row.get(0)?,
            passage_id: row.get(1)?,
            paragraph_key: row.get(2)?,
            start_offset: row.get(3)?,
            end_offset: row.get(4)?,
            highlight_color: row.get(5)?,
            note_md: row.get(6)?,
            updated_at: row.get(7)?,
            deleted_at: row.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_analyzed_sentences(conn: &Connection) -> AppResult<Vec<SyncAnalyzedSentence>> {
    let mut stmt = conn.prepare(
        "SELECT sync_id, sentence_hash, sentence_en, source_label, source_material_id,
                engine_kind, chunks_json, translation_zh, note_zh, created_at, updated_at, deleted_at
           FROM analyzed_sentences ORDER BY sync_id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncAnalyzedSentence {
            sync_id: row.get(0)?,
            sentence_hash: row.get(1)?,
            sentence_en: row.get(2)?,
            source_label: row.get(3)?,
            source_material_id: row.get(4)?,
            engine_kind: row.get(5)?,
            chunks_json: row.get(6)?,
            translation_zh: row.get(7)?,
            note_zh: row.get(8)?,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
            deleted_at: row.get(11)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_study_preferences(conn: &Connection) -> AppResult<Option<StudyPreferences>> {
    let Some(raw) = get_setting(conn, KEY_STUDY_PREFERENCES)? else {
        return Ok(None);
    };
    Ok(serde_json::from_str::<StudyPreferences>(&raw).ok())
}

fn export_materials(conn: &Connection) -> AppResult<Vec<SyncMaterial>> {
    let mut stmt = conn.prepare(
        "SELECT id, module_type, title, total_sentences, created_at
           FROM materials ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncMaterial {
            id: row.get(0)?,
            module_type: row.get(1)?,
            title: row.get(2)?,
            total_sentences: row.get(3)?,
            created_at: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_sentences(conn: &Connection) -> AppResult<Vec<SyncSentence>> {
    let mut stmt = conn.prepare(
        "SELECT id, material_id, seq_index, start_ms, end_ms, content
           FROM sentences ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncSentence {
            id: row.get(0)?,
            material_id: row.get(1)?,
            seq_index: row.get(2)?,
            start_ms: row.get(3)?,
            end_ms: row.get(4)?,
            content: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_dictation_logs(conn: &Connection) -> AppResult<Vec<SyncDictationLog>> {
    let mut stmt = conn.prepare(
        "SELECT id, sentence_id, user_input, accuracy, created_at
           FROM dictation_logs ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncDictationLog {
            id: row.get(0)?,
            sentence_id: row.get(1)?,
            user_input: row.get(2)?,
            accuracy: row.get(3)?,
            created_at: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_cards(conn: &Connection) -> AppResult<Vec<SyncFsrsCard>> {
    let mut stmt = conn.prepare(
        "SELECT id, module_type, word, context_sentence_id, error_type,
                stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                state, due_at, last_review_at
           FROM fsrs_cards ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncFsrsCard {
            id: row.get(0)?,
            module_type: row.get(1)?,
            word: row.get(2)?,
            context_sentence_id: row.get(3)?,
            error_type: row.get(4)?,
            stability: row.get(5)?,
            difficulty: row.get(6)?,
            elapsed_days: row.get(7)?,
            scheduled_days: row.get(8)?,
            reps: row.get(9)?,
            lapses: row.get(10)?,
            state: row.get(11)?,
            due_at: row.get(12)?,
            last_review_at: row.get(13)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_review_logs(conn: &Connection) -> AppResult<Vec<SyncReviewLog>> {
    let mut stmt = conn.prepare(
        "SELECT id, card_id, rating, reviewed_at, scheduled_days
           FROM review_logs ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncReviewLog {
            id: row.get(0)?,
            card_id: row.get(1)?,
            rating: row.get(2)?,
            reviewed_at: row.get(3)?,
            scheduled_days: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_vocab_passages(conn: &Connection) -> AppResult<Vec<SyncVocabPassage>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, chapter, highlight_mode, raw_md, target_count,
                last_studied_at, created_at, updated_at
           FROM vocab_passages ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncVocabPassage {
            id: row.get(0)?,
            title: row.get(1)?,
            chapter: row.get(2)?,
            highlight_mode: row.get(3)?,
            raw_md: row.get(4)?,
            target_count: row.get(5)?,
            last_studied_at: row.get(6)?,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn export_vocab_passage_targets(conn: &Connection) -> AppResult<Vec<SyncVocabPassageTarget>> {
    let mut stmt = conn.prepare(
        "SELECT passage_id, vocab_word_id, target_key, surface, lemma,
                context_sentence, cloze_sentence, phonetic, meaning_snapshot,
                occurrence_count, sort_order, is_mastered, last_grade
           FROM vocab_passage_targets ORDER BY passage_id ASC, target_key ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncVocabPassageTarget {
            passage_id: row.get(0)?,
            vocab_word_id: row.get(1)?,
            target_key: row.get(2)?,
            surface: row.get(3)?,
            lemma: row.get(4)?,
            context_sentence: row.get(5)?,
            cloze_sentence: row.get(6)?,
            phonetic: row.get(7)?,
            meaning_snapshot: row.get(8)?,
            occurrence_count: row.get(9)?,
            sort_order: row.get(10)?,
            is_mastered: row.get(11)?,
            last_grade: row.get(12)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Apply a snapshot (normally the output of `sync_merge::merge_snapshots`) to
/// the local database. See the module docs for the exact upsert, filtering and
/// conflict rules. The caller is responsible for wrapping this in a
/// transaction (`Database::transaction`) so a failure rolls everything back.
pub fn apply_snapshot(conn: &Connection, snapshot: &SyncSnapshot) -> AppResult<()> {
    // ------------------------------------------------------------------
    // Phase 1: read local key sets and prepare/filter/validate every row
    // in memory. Nothing is written until all checks pass.
    // ------------------------------------------------------------------
    let existing_materials = existing_ids(conn, "materials")?;
    let existing_sentences = existing_ids(conn, "sentences")?;
    let existing_cards = existing_ids(conn, "fsrs_cards")?;
    let (local_cards_by_id, local_cards_by_key) = local_card_keys(conn)?;

    // Materials: last duplicate wins; existing local rows keep audio_path and
    // created_at (the upsert below only refreshes three descriptive columns).
    let materials = dedupe_last(&snapshot.materials, |m| m.id.as_str());
    let material_ids: HashSet<&str> = existing_materials
        .iter()
        .map(String::as_str)
        .chain(materials.iter().map(|m| m.id.as_str()))
        .collect();

    // Sentences: skip rows whose parent material is in neither the local DB
    // nor the incoming snapshot.
    let incoming_sentences = dedupe_last(&snapshot.sentences, |s| s.id.as_str());
    let mut sentences: Vec<&SyncSentence> = Vec::with_capacity(incoming_sentences.len());
    for sentence in &incoming_sentences {
        if material_ids.contains(sentence.material_id.as_str()) {
            sentences.push(sentence);
        } else {
            log::warn!(
                "同步应用：跳过指向未知材料 `{}` 的句子 `{}`",
                sentence.material_id,
                sentence.id
            );
        }
    }
    let sentence_ids: HashSet<&str> = existing_sentences
        .iter()
        .map(String::as_str)
        .chain(sentences.iter().map(|s| s.id.as_str()))
        .collect();

    // Dictation logs: skip rows whose sentence does not exist after this apply.
    let incoming_dictation = dedupe_last(&snapshot.dictation_logs, |d| d.id.as_str());
    let mut dictation_logs: Vec<&SyncDictationLog> = Vec::with_capacity(incoming_dictation.len());
    for log in &incoming_dictation {
        if sentence_ids.contains(log.sentence_id.as_str()) {
            dictation_logs.push(log);
        } else {
            log::warn!(
                "同步应用：跳过指向未知句子 `{}` 的听写记录 `{}`",
                log.sentence_id,
                log.id
            );
        }
    }

    // Cards: dedupe by ID, reject logical-key/ID conflicts and illegal states.
    let cards = dedupe_last(&snapshot.fsrs_cards, |c| c.id.as_str());
    let mut snapshot_key_owner: HashMap<(String, String), &str> = HashMap::new();
    for card in &cards {
        let key = (card.module_type.clone(), card.word.clone());
        if !(0..=3).contains(&card.state) {
            return Err(AppError::coded(
                REMOTE_INVALID,
                format!(
                    "快照中的错词卡 `{}` 状态非法（state={}，允许 0~3），已拒绝应用",
                    card.id, card.state
                ),
            ));
        }
        if let Some((local_module, local_word)) = local_cards_by_id.get(&card.id) {
            if local_module != &card.module_type || local_word != &card.word {
                return Err(AppError::coded(
                    REMOTE_INVALID,
                    format!(
                        "快照中的错词卡 `{}` 与本地同 ID 卡片的逻辑键不一致（本地 `{}`/`{}`，快照 `{}`/`{}`），请先通过双向合并同步",
                        card.id, local_module, local_word, card.module_type, card.word
                    ),
                ));
            }
        }
        if let Some(existing_id) = local_cards_by_key.get(&key) {
            if existing_id != &card.id {
                return Err(AppError::coded(
                    REMOTE_INVALID,
                    format!(
                        "快照中的错词卡 `{}`（{} / {}）与本地卡片 `{}` 逻辑键冲突，请先通过双向合并同步",
                        card.id, card.module_type, card.word, existing_id
                    ),
                ));
            }
        }
        if let Some(previous_id) = snapshot_key_owner.insert(key, card.id.as_str()) {
            if previous_id != card.id.as_str() {
                return Err(AppError::coded(
                    REMOTE_INVALID,
                    format!(
                        "快照包含多张相同逻辑键（{} / {}）的错词卡（`{}` 与 `{}`），请先通过双向合并同步",
                        card.module_type, card.word, previous_id, card.id
                    ),
                ));
            }
        }
    }
    let card_ids: HashSet<&str> = existing_cards
        .iter()
        .map(String::as_str)
        .chain(cards.iter().map(|c| c.id.as_str()))
        .collect();

    // Review logs: keep only those whose card exists locally or is part of this
    // snapshot. Existing local review logs are left untouched.
    let incoming_review = dedupe_last(&snapshot.review_logs, |r| r.id.as_str());
    let mut review_logs: Vec<&SyncReviewLog> = Vec::with_capacity(incoming_review.len());
    for log in &incoming_review {
        if card_ids.contains(log.card_id.as_str()) {
            review_logs.push(log);
        } else {
            log::warn!(
                "同步应用：跳过指向未知卡片 `{}` 的复习记录 `{}`",
                log.card_id,
                log.id
            );
        }
    }

    // ------------------------------------------------------------------
    // Phase 2: writes, in foreign-key order.
    // ------------------------------------------------------------------
    for material in &materials {
        // `audio_path = ''` is only used for INSERT (remote-only materials).
        // On conflict the local audio_path and created_at are preserved.
        conn.execute(
            "INSERT INTO materials (id, module_type, title, audio_path, total_sentences, created_at)
             VALUES (?1, ?2, ?3, '', ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 module_type = excluded.module_type,
                 title = excluded.title,
                 total_sentences = excluded.total_sentences",
            params![
                material.id,
                material.module_type,
                material.title,
                material.total_sentences,
                material.created_at
            ],
        )?;
    }

    for sentence in &sentences {
        conn.execute(
            "INSERT INTO sentences (id, material_id, seq_index, start_ms, end_ms, content)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                 material_id = excluded.material_id,
                 seq_index = excluded.seq_index,
                 start_ms = excluded.start_ms,
                 end_ms = excluded.end_ms,
                 content = excluded.content",
            params![
                sentence.id,
                sentence.material_id,
                sentence.seq_index,
                sentence.start_ms,
                sentence.end_ms,
                sentence.content
            ],
        )?;
    }

    for log in &dictation_logs {
        // Append-only: an existing local attempt with the same ID is never
        // overwritten, and `DO NOTHING` avoids any delete/re-insert cascade.
        conn.execute(
            "INSERT INTO dictation_logs (id, sentence_id, user_input, accuracy, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO NOTHING",
            params![
                log.id,
                log.sentence_id,
                log.user_input,
                log.accuracy,
                log.created_at
            ],
        )?;
    }

    for card in &cards {
        // Never let a stale context sentence break the FK.
        let context_sentence_id = card
            .context_sentence_id
            .as_deref()
            .filter(|sentence_id| sentence_ids.contains(sentence_id));
        conn.execute(
            "INSERT INTO fsrs_cards
                 (id, module_type, word, context_sentence_id, error_type,
                  stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                  state, due_at, last_review_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET
                 module_type = excluded.module_type,
                 word = excluded.word,
                 context_sentence_id = excluded.context_sentence_id,
                 error_type = excluded.error_type,
                 stability = excluded.stability,
                 difficulty = excluded.difficulty,
                 elapsed_days = excluded.elapsed_days,
                 scheduled_days = excluded.scheduled_days,
                 reps = excluded.reps,
                 lapses = excluded.lapses,
                 state = excluded.state,
                 due_at = excluded.due_at,
                 last_review_at = excluded.last_review_at",
            params![
                card.id,
                card.module_type,
                card.word,
                context_sentence_id,
                card.error_type,
                card.stability,
                card.difficulty,
                card.elapsed_days,
                card.scheduled_days,
                card.reps,
                card.lapses,
                card.state,
                card.due_at,
                card.last_review_at
            ],
        )?;
    }

    for log in &review_logs {
        // Append-only: local review history is never rewritten.
        conn.execute(
            "INSERT INTO review_logs (id, card_id, rating, reviewed_at, scheduled_days)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO NOTHING",
            params![
                log.id,
                log.card_id,
                log.rating,
                log.reviewed_at,
                log.scheduled_days
            ],
        )?;
    }

    // Vocab passages & targets (merged by `id` / `(passage_id, target_key)`).
    let existing_vocab_passages = existing_i64_ids(conn, "vocab_passages")?;
    let existing_vocab_words = existing_ids(conn, "vocab_words")?;
    let mut passage_map: BTreeMap<i64, &SyncVocabPassage> = BTreeMap::new();
    for passage in &snapshot.vocab_passages {
        if passage.id > 0 {
            passage_map.insert(passage.id, passage);
        }
    }
    let mut valid_passage_ids = existing_vocab_passages;
    for (&pid, passage) in &passage_map {
        conn.execute(
            "INSERT INTO vocab_passages
                (id, title, chapter, highlight_mode, raw_md, target_count,
                 last_studied_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 chapter = excluded.chapter,
                 highlight_mode = excluded.highlight_mode,
                 raw_md = excluded.raw_md,
                 target_count = excluded.target_count,
                 last_studied_at = COALESCE(
                     MAX(COALESCE(vocab_passages.last_studied_at, 0), COALESCE(excluded.last_studied_at, 0)),
                     excluded.last_studied_at
                 ),
                 updated_at = MAX(vocab_passages.updated_at, excluded.updated_at)",
            params![
                passage.id,
                passage.title,
                passage.chapter,
                passage.highlight_mode,
                passage.raw_md,
                passage.target_count,
                passage.last_studied_at,
                passage.created_at,
                passage.updated_at
            ],
        )?;
        valid_passage_ids.insert(pid);
    }

    let mut target_map: BTreeMap<(i64, String), &SyncVocabPassageTarget> = BTreeMap::new();
    for target in &snapshot.vocab_passage_targets {
        if valid_passage_ids.contains(&target.passage_id) {
            target_map.insert((target.passage_id, target.target_key.clone()), target);
        } else {
            log::warn!(
                "同步应用：跳过指向未知短文 `{}` 的目标词 `{}`",
                target.passage_id,
                target.target_key
            );
        }
    }
    for target in target_map.values() {
        let safe_vocab_word_id = target
            .vocab_word_id
            .as_deref()
            .filter(|wid| existing_vocab_words.contains(*wid));
        conn.execute(
            "INSERT INTO vocab_passage_targets
                (passage_id, vocab_word_id, target_key, surface, lemma,
                 context_sentence, cloze_sentence, phonetic, meaning_snapshot,
                 occurrence_count, sort_order, is_mastered, last_grade)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(passage_id, target_key) DO UPDATE SET
                 vocab_word_id = COALESCE(vocab_passage_targets.vocab_word_id, excluded.vocab_word_id),
                 surface = excluded.surface,
                 lemma = COALESCE(excluded.lemma, vocab_passage_targets.lemma),
                 context_sentence = excluded.context_sentence,
                 cloze_sentence = excluded.cloze_sentence,
                 phonetic = CASE WHEN excluded.phonetic <> '' THEN excluded.phonetic ELSE vocab_passage_targets.phonetic END,
                 meaning_snapshot = CASE WHEN excluded.meaning_snapshot <> '' THEN excluded.meaning_snapshot ELSE vocab_passage_targets.meaning_snapshot END,
                 occurrence_count = excluded.occurrence_count,
                 sort_order = excluded.sort_order,
                 is_mastered = MAX(vocab_passage_targets.is_mastered, excluded.is_mastered),
                 last_grade = COALESCE(excluded.last_grade, vocab_passage_targets.last_grade)",
            params![
                target.passage_id,
                safe_vocab_word_id,
                target.target_key,
                target.surface,
                target.lemma,
                target.context_sentence,
                target.cloze_sentence,
                target.phonetic,
                target.meaning_snapshot,
                target.occurrence_count,
                target.sort_order,
                target.is_mastered,
                target.last_grade
            ],
        )?;
    }

    if let Some(ref prefs) = snapshot.study_preferences {
        if let Ok(json) = serde_json::to_string(&prefs.sanitized()) {
            set_setting(conn, KEY_STUDY_PREFERENCES, &json)?;
        }
    }

    // Scratchpad notes (LWW + soft-delete tombstone)
    for note in &snapshot.scratchpad_notes {
        if note.id.trim().is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO scratchpad_notes
                (id, title, content_md, scope_type, scope_ref_id, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 content_md = excluded.content_md,
                 scope_type = excluded.scope_type,
                 scope_ref_id = excluded.scope_ref_id,
                 updated_at = excluded.updated_at,
                 deleted_at = excluded.deleted_at",
            params![
                note.id,
                note.title,
                note.content_md,
                note.scope_type,
                note.scope_ref_id,
                note.updated_at,
                note.deleted_at
            ],
        )?;
    }

    // Vocab notebook words (unique by `word`, LWW + soft-delete)
    for word in &snapshot.vocab_words {
        if word.id.trim().is_empty() || word.word.trim().is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO vocab_words
                (id, word, phonetic, meaning_snapshot, context_sentence, source_module,
                 source_ref_id, tags_json, created_at, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(word) DO UPDATE SET
                 phonetic = excluded.phonetic,
                 meaning_snapshot = excluded.meaning_snapshot,
                 context_sentence = excluded.context_sentence,
                 source_module = excluded.source_module,
                 source_ref_id = excluded.source_ref_id,
                 tags_json = excluded.tags_json,
                 updated_at = excluded.updated_at,
                 deleted_at = excluded.deleted_at",
            params![
                word.id,
                word.word,
                word.phonetic,
                word.meaning_snapshot,
                word.context_sentence,
                word.source_module,
                word.source_ref_id,
                word.tags_json,
                word.created_at,
                word.updated_at,
                word.deleted_at
            ],
        )?;
    }

    // Reading annotations (only when target passage exists locally)
    let existing_passages = existing_ids(conn, "reading_passages")?;
    for ann in &snapshot.reading_annotations {
        if ann.id.trim().is_empty() || !existing_passages.contains(&ann.passage_id) {
            continue;
        }
        conn.execute(
            "INSERT INTO reading_annotations
                (id, passage_id, paragraph_key, start_offset, end_offset,
                 highlight_color, note_md, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                 paragraph_key = excluded.paragraph_key,
                 start_offset = excluded.start_offset,
                 end_offset = excluded.end_offset,
                 highlight_color = excluded.highlight_color,
                 note_md = excluded.note_md,
                 updated_at = excluded.updated_at,
                 deleted_at = excluded.deleted_at",
            params![
                ann.id,
                ann.passage_id,
                ann.paragraph_key,
                ann.start_offset,
                ann.end_offset,
                ann.highlight_color,
                ann.note_md,
                ann.updated_at,
                ann.deleted_at
            ],
        )?;
    }

    // Analyzed long sentences (deduped by `sentence_hash`, LWW + soft-delete)
    for syn in &snapshot.analyzed_sentences {
        if syn.sync_id.trim().is_empty() || syn.sentence_hash.trim().is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO analyzed_sentences
                (sync_id, sentence_hash, sentence_en, source_label, source_material_id,
                 engine_kind, chunks_json, translation_zh, note_zh, created_at, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(sentence_hash) DO UPDATE SET
                 sentence_en = excluded.sentence_en,
                 source_label = excluded.source_label,
                 engine_kind = excluded.engine_kind,
                 chunks_json = excluded.chunks_json,
                 translation_zh = excluded.translation_zh,
                 note_zh = excluded.note_zh,
                 updated_at = excluded.updated_at,
                 deleted_at = excluded.deleted_at",
            params![
                syn.sync_id,
                syn.sentence_hash,
                syn.sentence_en,
                syn.source_label,
                syn.source_material_id,
                syn.engine_kind,
                syn.chunks_json,
                syn.translation_zh,
                syn.note_zh,
                syn.created_at,
                syn.updated_at,
                syn.deleted_at
            ],
        )?;
    }

    Ok(())
}

/// Internal: strictly whitelisted table names mapped to static SQL literals (Audit B4).
fn existing_ids(conn: &Connection, table: &str) -> AppResult<HashSet<String>> {
    let sql = match table {
        "materials" => "SELECT id FROM materials",
        "sentences" => "SELECT id FROM sentences",
        "fsrs_cards" => "SELECT id FROM fsrs_cards",
        "vocab_words" => "SELECT id FROM vocab_words",
        "reading_passages" => "SELECT id FROM reading_passages",
        other => {
            return Err(AppError::bug(
                "BUG_DB_SQL_ERROR",
                format!("同步仓储尝试查询未授权的表 `{other}`"),
                "请检查同步仓储表名白名单",
            ));
        }
    };
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<HashSet<_>, _>>()?)
}

fn existing_i64_ids(conn: &Connection, table: &str) -> AppResult<HashSet<i64>> {
    let sql = match table {
        "vocab_passages" => "SELECT id FROM vocab_passages",
        other => {
            return Err(AppError::bug(
                "BUG_DB_SQL_ERROR",
                format!("同步仓储尝试查询未授权的整型主键表 `{other}`"),
                "请检查同步仓储表名白名单",
            ));
        }
    };
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
    Ok(rows.collect::<Result<HashSet<_>, _>>()?)
}

type CardKey = (String, String);

/// Existing card ID -> logical key and logical key -> existing card ID.
fn local_card_keys(
    conn: &Connection,
) -> AppResult<(HashMap<String, CardKey>, HashMap<CardKey, String>)> {
    let mut stmt = conn.prepare("SELECT id, module_type, word FROM fsrs_cards")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut by_id: HashMap<String, CardKey> = HashMap::new();
    let mut by_key: HashMap<CardKey, String> = HashMap::new();
    for row in rows {
        let (id, module_type, word) = row?;
        by_id.insert(id.clone(), (module_type.clone(), word.clone()));
        by_key.insert((module_type, word), id);
    }
    Ok((by_id, by_key))
}

/// Deduplicate rows by ID (last occurrence wins) and sort by ID.
fn dedupe_last<T: Clone>(items: &[T], id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut map: BTreeMap<String, T> = BTreeMap::new();
    for item in items {
        map.insert(id(item).to_string(), item.clone());
    }
    map.into_values().collect()
}
