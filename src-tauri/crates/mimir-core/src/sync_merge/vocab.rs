//! Dual-mode vocabulary passage & target domain merge built on [`merge_records`].

use std::collections::HashSet;

use super::{
    merge_records, MergeResolution, SyncSnapshot, SyncVocabPassage, SyncVocabPassageTarget,
};

pub struct VocabPassageDomainMerged {
    pub vocab_passages: Vec<SyncVocabPassage>,
    pub vocab_passage_targets: Vec<SyncVocabPassageTarget>,
    pub passages_added: i64,
    pub passages_updated: i64,
    pub targets_added: i64,
    pub targets_updated: i64,
}

pub fn merge_vocab_passage_domain(
    local: &SyncSnapshot,
    remote: &SyncSnapshot,
    warnings: &mut Vec<String>,
) -> VocabPassageDomainMerged {
    // 1. Passages: merge by `id` with LWW on `updated_at` and monotonic `last_studied_at`.
    let (vocab_passages, p_delta) = merge_records(
        &local.vocab_passages,
        &remote.vocab_passages,
        |p| p.id,
        |local_row, remote_row| {
            let max_studied = match (local_row.last_studied_at, remote_row.last_studied_at) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            if remote_row.updated_at > local_row.updated_at {
                let mut merged = remote_row.clone();
                merged.last_studied_at = max_studied;
                MergeResolution::TakeRemote(merged)
            } else {
                let mut merged = local_row.clone();
                merged.last_studied_at = max_studied;
                MergeResolution::KeepLocal(merged)
            }
        },
    );

    let passage_ids: HashSet<i64> = vocab_passages.iter().map(|p| p.id).collect();

    // 2. Targets: filter remote orphans referencing unknown passages, then merge by `(passage_id, target_key)`.
    let valid_remote_targets: Vec<SyncVocabPassageTarget> = remote
        .vocab_passage_targets
        .iter()
        .filter(|t| {
            if passage_ids.contains(&t.passage_id) {
                true
            } else {
                warnings.push(format!(
                    "同步合并：忽略指向未知短文 `{}` 的远端目标词 `{}`",
                    t.passage_id, t.target_key
                ));
                false
            }
        })
        .cloned()
        .collect();

    let (vocab_passage_targets, t_delta) = merge_records(
        &local.vocab_passage_targets,
        &valid_remote_targets,
        |t| (t.passage_id, t.target_key.clone()),
        |local_row, remote_row| {
            // Preserve mastered progress monotonically; backfill missing fields from remote.
            let mastered = local_row.is_mastered.max(remote_row.is_mastered);
            let mut merged = local_row.clone();
            let mut changed = false;
            if mastered != merged.is_mastered {
                merged.is_mastered = mastered;
                changed = true;
            }
            if merged.last_grade.is_none() && remote_row.last_grade.is_some() {
                merged.last_grade = remote_row.last_grade.clone();
                changed = true;
            }
            if merged.phonetic.is_empty() && !remote_row.phonetic.is_empty() {
                merged.phonetic = remote_row.phonetic.clone();
                changed = true;
            }
            if merged.meaning_snapshot.is_empty() && !remote_row.meaning_snapshot.is_empty() {
                merged.meaning_snapshot = remote_row.meaning_snapshot.clone();
                changed = true;
            }
            if merged.lemma.is_none() && remote_row.lemma.is_some() {
                merged.lemma = remote_row.lemma.clone();
                changed = true;
            }
            if merged.vocab_word_id.is_none() && remote_row.vocab_word_id.is_some() {
                merged.vocab_word_id = remote_row.vocab_word_id.clone();
                changed = true;
            }
            if changed {
                MergeResolution::TakeRemote(merged)
            } else {
                MergeResolution::KeepLocal(merged)
            }
        },
    );

    VocabPassageDomainMerged {
        vocab_passages,
        vocab_passage_targets,
        passages_added: p_delta.added,
        passages_updated: p_delta.updated,
        targets_added: t_delta.added,
        targets_updated: t_delta.updated,
    }
}
