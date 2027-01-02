//! Materials, sentences and dictation-logs domain merge built on [`merge_records`].

use std::collections::HashSet;

use super::{
    merge_records, MergeResolution, SyncDictationLog, SyncMaterial, SyncSentence, SyncSnapshot,
};

pub struct MaterialDomainMerged {
    pub materials: Vec<SyncMaterial>,
    pub sentences: Vec<SyncSentence>,
    pub dictation_logs: Vec<SyncDictationLog>,
    pub sentence_ids: HashSet<String>,
    pub materials_added: i64,
    pub sentences_added: i64,
    pub dictation_logs_added: i64,
}

pub fn merge_material_domain(
    local: &SyncSnapshot,
    remote: &SyncSnapshot,
    warnings: &mut Vec<String>,
) -> MaterialDomainMerged {
    // 1. Materials: union by ID, local wins on collision.
    let (materials, mat_delta) = merge_records(
        &local.materials,
        &remote.materials,
        |m| m.id.clone(),
        |local_row, _| MergeResolution::KeepLocal(local_row.clone()),
    );
    let material_ids: HashSet<String> = materials.iter().map(|m| m.id.clone()).collect();

    // 2. Sentences: filter remote orphans referencing unknown materials before merge.
    let valid_remote_sentences: Vec<SyncSentence> = remote
        .sentences
        .iter()
        .filter(|s| {
            if material_ids.contains(&s.material_id) {
                true
            } else {
                warnings.push(format!(
                    "同步合并：忽略指向未知材料 `{}` 的远端句子 `{}`",
                    s.material_id, s.id
                ));
                false
            }
        })
        .cloned()
        .collect();

    let (sentences, sent_delta) = merge_records(
        &local.sentences,
        &valid_remote_sentences,
        |s| s.id.clone(),
        |local_row, _| MergeResolution::KeepLocal(local_row.clone()),
    );
    let sentence_ids: HashSet<String> = sentences.iter().map(|s| s.id.clone()).collect();

    // 3. Dictation logs: append-only union by ID; filter remote orphans referencing unknown sentences.
    let valid_remote_logs: Vec<SyncDictationLog> = remote
        .dictation_logs
        .iter()
        .filter(|d| {
            if sentence_ids.contains(&d.sentence_id) {
                true
            } else {
                warnings.push(format!(
                    "同步合并：忽略指向未知句子 `{}` 的远端听写记录 `{}`",
                    d.sentence_id, d.id
                ));
                false
            }
        })
        .cloned()
        .collect();

    let (dictation_logs, log_delta) = merge_records(
        &local.dictation_logs,
        &valid_remote_logs,
        |d| d.id.clone(),
        |local_row, _| MergeResolution::KeepLocal(local_row.clone()),
    );

    MaterialDomainMerged {
        materials,
        sentences,
        dictation_logs,
        sentence_ids,
        materials_added: mat_delta.added,
        sentences_added: sent_delta.added,
        dictation_logs_added: log_delta.added,
    }
}
