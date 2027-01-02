//! Pure functional WebDAV snapshot validation and merge (Phase 2.1 + Phase 0.3).
//!
//! Zero I/O, zero DB, zero logging side effects, zero system clock.
//! Provides the high-order generic [`merge_records`] combinator used by each
//! domain submodule (`materials`, `fsrs`).

pub mod fsrs;
pub mod lan_entities;
pub mod materials;
pub mod validate;
pub mod vocab;

pub use lan_entities::{
    SyncAnalyzedSentence, SyncReadingAnnotation, SyncScratchpadNote, SyncVocabWord,
};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::planner_engine::StudyPreferences;

/// Highest snapshot schema version supported by this build.
pub const LOCAL_SCHEMA_VERSION: u32 = 1;
pub const SNAPSHOT_SCHEMA_VERSION: u32 = LOCAL_SCHEMA_VERSION;
pub const MAX_SNAPSHOT_ITEMS: usize = 200_000;

fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMaterial {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub module_type: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub total_sentences: i64,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSentence {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub material_id: String,
    #[serde(default)]
    pub seq_index: i64,
    #[serde(default)]
    pub start_ms: i64,
    #[serde(default)]
    pub end_ms: i64,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncDictationLog {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sentence_id: String,
    #[serde(default)]
    pub user_input: String,
    #[serde(default)]
    pub accuracy: f64,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFsrsCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub module_type: String,
    #[serde(default)]
    pub word: String,
    #[serde(default)]
    pub context_sentence_id: Option<String>,
    #[serde(default)]
    pub error_type: Option<String>,
    #[serde(default)]
    pub stability: f64,
    #[serde(default)]
    pub difficulty: f64,
    #[serde(default)]
    pub elapsed_days: i64,
    #[serde(default)]
    pub scheduled_days: i64,
    #[serde(default)]
    pub reps: i64,
    #[serde(default)]
    pub lapses: i64,
    #[serde(default)]
    pub state: i64,
    #[serde(default)]
    pub due_at: i64,
    #[serde(default)]
    pub last_review_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReviewLog {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub card_id: String,
    #[serde(default)]
    pub rating: i64,
    #[serde(default)]
    pub reviewed_at: i64,
    #[serde(default)]
    pub scheduled_days: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncVocabPassage {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub chapter: String,
    #[serde(default)]
    pub highlight_mode: String,
    #[serde(default)]
    pub raw_md: String,
    #[serde(default)]
    pub target_count: i64,
    #[serde(default)]
    pub last_studied_at: Option<i64>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncVocabPassageTarget {
    #[serde(default)]
    pub passage_id: i64,
    #[serde(default)]
    pub vocab_word_id: Option<String>,
    #[serde(default)]
    pub target_key: String,
    #[serde(default)]
    pub surface: String,
    #[serde(default)]
    pub lemma: Option<String>,
    #[serde(default)]
    pub context_sentence: String,
    #[serde(default)]
    pub cloze_sentence: String,
    #[serde(default)]
    pub phonetic: String,
    #[serde(default)]
    pub meaning_snapshot: String,
    #[serde(default)]
    pub occurrence_count: i64,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub is_mastered: i64,
    #[serde(default)]
    pub last_grade: Option<String>,
}

/// Portable bidirectional sync snapshot.
///
/// NOTE: High-frequency local `telemetry_events` and local `TtsCache` audio
/// files are intentionally excluded from this DTO so WebDAV payloads remain compact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshot {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub exported_at: i64,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub materials: Vec<SyncMaterial>,
    #[serde(default)]
    pub sentences: Vec<SyncSentence>,
    #[serde(default)]
    pub dictation_logs: Vec<SyncDictationLog>,
    #[serde(default)]
    pub fsrs_cards: Vec<SyncFsrsCard>,
    #[serde(default)]
    pub review_logs: Vec<SyncReviewLog>,
    #[serde(default)]
    pub vocab_passages: Vec<SyncVocabPassage>,
    #[serde(default)]
    pub vocab_passage_targets: Vec<SyncVocabPassageTarget>,
    #[serde(default)]
    pub scratchpad_notes: Vec<SyncScratchpadNote>,
    #[serde(default)]
    pub vocab_words: Vec<SyncVocabWord>,
    #[serde(default)]
    pub reading_annotations: Vec<SyncReadingAnnotation>,
    #[serde(default)]
    pub analyzed_sentences: Vec<SyncAnalyzedSentence>,
    #[serde(default)]
    pub study_preferences: Option<StudyPreferences>,
}

impl Default for SyncSnapshot {
    fn default() -> Self {
        Self {
            schema_version: LOCAL_SCHEMA_VERSION,
            exported_at: 0,
            device_id: String::new(),
            materials: Vec::new(),
            sentences: Vec::new(),
            dictation_logs: Vec::new(),
            fsrs_cards: Vec::new(),
            review_logs: Vec::new(),
            vocab_passages: Vec::new(),
            vocab_passage_targets: Vec::new(),
            scratchpad_notes: Vec::new(),
            vocab_words: Vec::new(),
            reading_annotations: Vec::new(),
            analyzed_sentences: Vec::new(),
            study_preferences: None,
        }
    }
}

/// Typed pure merge error (no dependency on app error types).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SyncMergeError {
    #[error("远端同步快照版本（v{remote_version}）高于当前客户端支持版本（v{local_version}），已中止合并以防旧端覆写新端数据，请先升级 Mimir")]
    RemoteVersionTooNew {
        remote_version: u32,
        local_version: u32,
    },
    #[error("{0}")]
    RemoteInvalid(String),
    #[error("{0}")]
    LocalInvalid(String),
}

/// Resolution outcome for one key conflict inside [`merge_records`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeResolution<T> {
    KeepLocal(T),
    TakeRemote(T),
}

/// Statistics produced by a single [`merge_records`] invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MergeDelta {
    pub added: i64,
    pub updated: i64,
}

/// What a full snapshot merge added / changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MergeStats {
    pub materials_added: i64,
    pub sentences_added: i64,
    pub dictation_logs_added: i64,
    pub cards_added: i64,
    pub cards_updated: i64,
    pub review_logs_added: i64,
    pub scratchpad_merged: i64,
    pub vocab_words_merged: i64,
    pub annotations_merged: i64,
    pub analyzed_sentences_merged: i64,
}

/// Pure merge result plus diagnostic warning strings (caller decides how to log).
#[derive(Debug, Clone, PartialEq)]
pub struct MergeOutcome {
    pub snapshot: SyncSnapshot,
    pub stats: MergeStats,
    pub warnings: Vec<String>,
}

/// Deduplicate a slice by key (last occurrence wins) in deterministic key order.
pub fn dedupe_last_by<T: Clone, K: Ord>(items: &[T], key_of: impl Fn(&T) -> K) -> Vec<T> {
    let mut map: BTreeMap<K, T> = BTreeMap::new();
    for item in items {
        map.insert(key_of(item), item.clone());
    }
    map.into_values().collect()
}

/// High-order generic pure record merger (Phase 2.1).
///
/// - Deduplicates both `local` and `remote` by `key_of` (last occurrence wins).
/// - Remote-only records are inserted and counted in `delta.added`.
/// - Conflicting keys are passed to `resolve(local_item, remote_item)` which
///   decides LWW / keep-local / soft-delete semantics; `TakeRemote` counts in
///   `delta.updated`.
/// - Output is deterministically sorted by `K`.
pub fn merge_records<T, K, FKey, FResolve>(
    local: &[T],
    remote: &[T],
    key_of: FKey,
    resolve: FResolve,
) -> (Vec<T>, MergeDelta)
where
    T: Clone,
    K: Ord,
    FKey: Fn(&T) -> K,
    FResolve: Fn(&T, &T) -> MergeResolution<T>,
{
    let mut merged: BTreeMap<K, T> = BTreeMap::new();
    for item in local {
        merged.insert(key_of(item), item.clone());
    }

    let deduped_remote = dedupe_last_by(remote, &key_of);
    let mut delta = MergeDelta::default();
    for remote_item in deduped_remote {
        let key = key_of(&remote_item);
        match merged.get(&key) {
            Some(local_item) => match resolve(local_item, &remote_item) {
                MergeResolution::KeepLocal(kept) => {
                    merged.insert(key, kept);
                }
                MergeResolution::TakeRemote(updated) => {
                    merged.insert(key, updated);
                    delta.updated += 1;
                }
            },
            None => {
                merged.insert(key, remote_item);
                delta.added += 1;
            }
        }
    }

    (merged.into_values().collect(), delta)
}

/// Validate a remote snapshot without mutating anything.
pub fn validate_remote_snapshot(snapshot: &SyncSnapshot) -> Result<(), SyncMergeError> {
    validate::validate_snapshot(snapshot, true)
}

/// Pure, deterministic, idempotent two-way snapshot merge.
pub fn merge_snapshots(
    local: &SyncSnapshot,
    remote: &SyncSnapshot,
) -> Result<MergeOutcome, SyncMergeError> {
    validate::validate_snapshot(local, false)?;
    validate::validate_snapshot(remote, true)?;

    let mut warnings = Vec::new();
    let mat_res = materials::merge_material_domain(local, remote, &mut warnings);
    let fsrs_res = fsrs::merge_fsrs_domain(
        &local.fsrs_cards,
        &remote.fsrs_cards,
        &local.review_logs,
        &remote.review_logs,
        &mat_res.sentence_ids,
        &mut warnings,
    )?;
    let vocab_res = vocab::merge_vocab_passage_domain(local, remote, &mut warnings);
    let lan_res = lan_entities::merge_lan_entities(local, remote);

    let merged_preferences = if remote.exported_at > local.exported_at {
        remote
            .study_preferences
            .clone()
            .or_else(|| local.study_preferences.clone())
    } else {
        local
            .study_preferences
            .clone()
            .or_else(|| remote.study_preferences.clone())
    };

    let snapshot = SyncSnapshot {
        schema_version: LOCAL_SCHEMA_VERSION,
        exported_at: local.exported_at.max(remote.exported_at),
        device_id: local.device_id.clone(),
        materials: mat_res.materials,
        sentences: mat_res.sentences,
        dictation_logs: mat_res.dictation_logs,
        fsrs_cards: fsrs_res.cards,
        review_logs: fsrs_res.review_logs,
        vocab_passages: vocab_res.vocab_passages,
        vocab_passage_targets: vocab_res.vocab_passage_targets,
        scratchpad_notes: lan_res.scratchpad_notes,
        vocab_words: lan_res.vocab_words,
        reading_annotations: lan_res.reading_annotations,
        analyzed_sentences: lan_res.analyzed_sentences,
        study_preferences: merged_preferences,
    };

    Ok(MergeOutcome {
        snapshot,
        stats: MergeStats {
            materials_added: mat_res.materials_added,
            sentences_added: mat_res.sentences_added,
            dictation_logs_added: mat_res.dictation_logs_added,
            cards_added: fsrs_res.cards_added,
            cards_updated: fsrs_res.cards_updated,
            review_logs_added: fsrs_res.review_logs_added,
            scratchpad_merged: lan_res.scratchpad_merged,
            vocab_words_merged: lan_res.vocab_words_merged,
            annotations_merged: lan_res.annotations_merged,
            analyzed_sentences_merged: lan_res.analyzed_sentences_merged,
        },
        warnings,
    })
}
