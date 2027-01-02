//! Pure LWW + soft-delete merge rules for LAN sync entities:
//! - `scratchpad_notes` (LWW by `max(updated_at, deleted_at)`)
//! - `vocab_words` (LWW by `max(updated_at, deleted_at)`)
//! - `reading_annotations` (LWW by `max(updated_at, deleted_at)`)
//! - `analyzed_sentences` (dedupe by `sentence_hash`, preserve earliest `sync_id`, LWW note/chunks/tombstone)

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{merge_records, MergeResolution};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncScratchpadNote {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub content_md: String,
    #[serde(default)]
    pub scope_type: String,
    #[serde(default)]
    pub scope_ref_id: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncVocabWord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub word: String,
    #[serde(default)]
    pub phonetic: String,
    #[serde(default)]
    pub meaning_snapshot: String,
    #[serde(default)]
    pub context_sentence: Option<String>,
    #[serde(default)]
    pub source_module: String,
    #[serde(default)]
    pub source_ref_id: Option<String>,
    #[serde(default)]
    pub tags_json: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReadingAnnotation {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub passage_id: String,
    #[serde(default)]
    pub paragraph_key: String,
    #[serde(default)]
    pub start_offset: i64,
    #[serde(default)]
    pub end_offset: i64,
    #[serde(default)]
    pub highlight_color: String,
    #[serde(default)]
    pub note_md: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAnalyzedSentence {
    #[serde(default)]
    pub sync_id: String,
    #[serde(default)]
    pub sentence_hash: String,
    #[serde(default)]
    pub sentence_en: String,
    #[serde(default)]
    pub source_label: String,
    #[serde(default)]
    pub source_material_id: Option<i64>,
    #[serde(default)]
    pub engine_kind: String,
    #[serde(default)]
    pub chunks_json: String,
    #[serde(default)]
    pub translation_zh: String,
    #[serde(default)]
    pub note_zh: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

pub struct LanEntitiesMergeResult {
    pub scratchpad_notes: Vec<SyncScratchpadNote>,
    pub scratchpad_merged: i64,
    pub vocab_words: Vec<SyncVocabWord>,
    pub vocab_words_merged: i64,
    pub reading_annotations: Vec<SyncReadingAnnotation>,
    pub annotations_merged: i64,
    pub analyzed_sentences: Vec<SyncAnalyzedSentence>,
    pub analyzed_sentences_merged: i64,
}

fn effective_ts(updated_at: i64, deleted_at: Option<i64>) -> i64 {
    updated_at.max(deleted_at.unwrap_or(0))
}

/// LWW resolver that prevents soft-deleted records from resurrecting unless
/// the opposing peer edited the record strictly AFTER `deleted_at`.
fn resolve_lww<T: Clone>(
    local: &T,
    remote: &T,
    ts_of: impl Fn(&T) -> (i64, Option<i64>),
) -> MergeResolution<T> {
    let (l_upd, l_del) = ts_of(local);
    let (r_upd, r_del) = ts_of(remote);
    let l_eff = effective_ts(l_upd, l_del);
    let r_eff = effective_ts(r_upd, r_del);

    if r_eff > l_eff {
        MergeResolution::TakeRemote(remote.clone())
    } else if l_eff > r_eff {
        MergeResolution::KeepLocal(local.clone())
    } else {
        // Same timestamp tie-break: tombstone wins over live row so deletes stay sticky.
        match (l_del.is_some(), r_del.is_some()) {
            (false, true) => MergeResolution::TakeRemote(remote.clone()),
            _ => MergeResolution::KeepLocal(local.clone()),
        }
    }
}

pub fn merge_lan_entities(
    local: &super::SyncSnapshot,
    remote: &super::SyncSnapshot,
) -> LanEntitiesMergeResult {
    let (scratchpad_notes, note_delta) = merge_records(
        &local.scratchpad_notes,
        &remote.scratchpad_notes,
        |n| n.id.clone(),
        |l, r| resolve_lww(l, r, |x| (x.updated_at, x.deleted_at)),
    );

    let (vocab_words, vocab_delta) = merge_records(
        &local.vocab_words,
        &remote.vocab_words,
        |w| w.word.to_ascii_lowercase(),
        |l, r| {
            let mut res = resolve_lww(l, r, |x| (x.updated_at, x.deleted_at));
            // Keep the earlier canonical ID so foreign references stay stable.
            let keep_id = if l.created_at <= r.created_at {
                l.id.clone()
            } else {
                r.id.clone()
            };
            if let MergeResolution::TakeRemote(ref mut item) = res {
                item.id = keep_id;
            }
            res
        },
    );

    let (reading_annotations, ann_delta) = merge_records(
        &local.reading_annotations,
        &remote.reading_annotations,
        |a| a.id.clone(),
        |l, r| resolve_lww(l, r, |x| (x.updated_at, x.deleted_at)),
    );

    let (analyzed_sentences, syn_merged) =
        merge_analyzed_by_hash(&local.analyzed_sentences, &remote.analyzed_sentences);

    LanEntitiesMergeResult {
        scratchpad_notes,
        scratchpad_merged: note_delta.added + note_delta.updated,
        vocab_words,
        vocab_words_merged: vocab_delta.added + vocab_delta.updated,
        reading_annotations,
        annotations_merged: ann_delta.added + ann_delta.updated,
        analyzed_sentences,
        analyzed_sentences_merged: syn_merged,
    }
}

/// Deduplicate analyzed sentences by `sentence_hash`. When two devices added
/// the same sentence offline with different `sync_id`, preserve the earliest
/// `sync_id` (tie-break lexicographically) and apply LWW to content & tombstone.
fn merge_analyzed_by_hash(
    local: &[SyncAnalyzedSentence],
    remote: &[SyncAnalyzedSentence],
) -> (Vec<SyncAnalyzedSentence>, i64) {
    let mut map: BTreeMap<String, SyncAnalyzedSentence> = BTreeMap::new();
    for item in local {
        if !item.sentence_hash.trim().is_empty() {
            map.insert(item.sentence_hash.clone(), item.clone());
        }
    }
    let mut changed = 0_i64;
    for r in remote {
        if r.sentence_hash.trim().is_empty() {
            continue;
        }
        match map.get(&r.sentence_hash) {
            None => {
                map.insert(r.sentence_hash.clone(), r.clone());
                changed += 1;
            }
            Some(l) => {
                let earliest_sync_id = if l.created_at < r.created_at
                    || (l.created_at == r.created_at && l.sync_id <= r.sync_id)
                {
                    l.sync_id.clone()
                } else {
                    r.sync_id.clone()
                };
                let earliest_created = l.created_at.min(r.created_at);
                match resolve_lww(l, r, |x| (x.updated_at, x.deleted_at)) {
                    MergeResolution::TakeRemote(mut updated) => {
                        updated.sync_id = earliest_sync_id;
                        updated.created_at = earliest_created;
                        if updated.translation_zh.trim().is_empty()
                            && !l.translation_zh.trim().is_empty()
                        {
                            updated.translation_zh = l.translation_zh.clone();
                        }
                        if updated.note_zh.trim().is_empty() && !l.note_zh.trim().is_empty() {
                            updated.note_zh = l.note_zh.clone();
                        }
                        map.insert(r.sentence_hash.clone(), updated);
                        changed += 1;
                    }
                    MergeResolution::KeepLocal(mut kept) => {
                        kept.sync_id = earliest_sync_id;
                        kept.created_at = earliest_created;
                        if kept.translation_zh.trim().is_empty()
                            && !r.translation_zh.trim().is_empty()
                        {
                            kept.translation_zh = r.translation_zh.clone();
                            changed += 1;
                        }
                        if kept.note_zh.trim().is_empty() && !r.note_zh.trim().is_empty() {
                            kept.note_zh = r.note_zh.clone();
                            changed += 1;
                        }
                        map.insert(r.sentence_hash.clone(), kept);
                    }
                }
            }
        }
    }
    (map.into_values().collect(), changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_delete_prevents_resurrection_unless_edited_later() {
        let deleted_a = SyncScratchpadNote {
            id: "n1".into(),
            title: "Draft".into(),
            content_md: "old".into(),
            scope_type: "global".into(),
            scope_ref_id: None,
            updated_at: 100,
            deleted_at: Some(200),
        };
        let old_live_b = SyncScratchpadNote {
            id: "n1".into(),
            title: "Draft".into(),
            content_md: "old".into(),
            scope_type: "global".into(),
            scope_ref_id: None,
            updated_at: 150,
            deleted_at: None,
        };
        let local = super::super::SyncSnapshot {
            scratchpad_notes: vec![deleted_a],
            ..Default::default()
        };
        let remote1 = super::super::SyncSnapshot {
            scratchpad_notes: vec![old_live_b],
            ..Default::default()
        };
        let res1 = merge_lan_entities(&local, &remote1);
        assert_eq!(
            res1.scratchpad_notes.first().and_then(|n| n.deleted_at),
            Some(200)
        );

        // B edited strictly AFTER A deleted -> B's edit wins and resurrects cleanly.
        let newer_live_b = SyncScratchpadNote {
            id: "n1".into(),
            title: "Draft v2".into(),
            content_md: "new edit".into(),
            scope_type: "global".into(),
            scope_ref_id: None,
            updated_at: 300,
            deleted_at: None,
        };
        let remote2 = super::super::SyncSnapshot {
            scratchpad_notes: vec![newer_live_b],
            ..Default::default()
        };
        let res2 = merge_lan_entities(&local, &remote2);
        let note = res2.scratchpad_notes.first();
        assert_eq!(note.and_then(|n| n.deleted_at), None);
        assert_eq!(note.map(|n| n.content_md.as_str()), Some("new edit"));
    }

    #[test]
    fn analyzed_sentences_dedupe_by_hash_keeps_earliest_sync_id() {
        let a = SyncAnalyzedSentence {
            sync_id: "syn_early".into(),
            sentence_hash: "h_abc".into(),
            sentence_en: "Knowledge matters.".into(),
            note_zh: String::new(),
            created_at: 100,
            updated_at: 100,
            ..Default::default()
        };
        let b = SyncAnalyzedSentence {
            sync_id: "syn_late".into(),
            sentence_hash: "h_abc".into(),
            sentence_en: "Knowledge matters.".into(),
            note_zh: "主谓结构".into(),
            created_at: 200,
            updated_at: 250,
            ..Default::default()
        };
        let local = super::super::SyncSnapshot {
            analyzed_sentences: vec![a],
            ..Default::default()
        };
        let remote = super::super::SyncSnapshot {
            analyzed_sentences: vec![b],
            ..Default::default()
        };
        let res = merge_lan_entities(&local, &remote);
        assert_eq!(res.analyzed_sentences.len(), 1);
        let merged = res.analyzed_sentences.first();
        assert_eq!(merged.map(|s| s.sync_id.as_str()), Some("syn_early"));
        assert_eq!(merged.map(|s| s.note_zh.as_str()), Some("主谓结构"));
    }
}
