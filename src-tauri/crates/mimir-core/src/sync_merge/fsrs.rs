//! FSRS cards (logical-key LWW resolution + ID aliasing) and review logs domain merge.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::{
    dedupe_last_by, merge_records, MergeResolution, SyncFsrsCard, SyncMergeError, SyncReviewLog,
};

pub struct FsrsDomainMerged {
    pub cards: Vec<SyncFsrsCard>,
    pub review_logs: Vec<SyncReviewLog>,
    pub cards_added: i64,
    pub cards_updated: i64,
    pub review_logs_added: i64,
}

fn outranks(a: &SyncFsrsCard, a_is_local: bool, b: &SyncFsrsCard, b_is_local: bool) -> bool {
    match a.last_review_at.cmp(&b.last_review_at) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match a.reps.cmp(&b.reps) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => a_is_local && !b_is_local,
        },
    }
}

fn pick_best(cards: &[SyncFsrsCard], is_local: bool) -> Option<&SyncFsrsCard> {
    cards.iter().fold(None, |best, candidate| match best {
        None => Some(candidate),
        Some(current) if outranks(candidate, is_local, current, is_local) => Some(candidate),
        Some(current) => Some(current),
    })
}

fn card_state_differs(a: &SyncFsrsCard, b: &SyncFsrsCard) -> bool {
    a.module_type != b.module_type
        || a.word != b.word
        || a.context_sentence_id != b.context_sentence_id
        || a.error_type != b.error_type
        || a.stability != b.stability
        || a.difficulty != b.difficulty
        || a.elapsed_days != b.elapsed_days
        || a.scheduled_days != b.scheduled_days
        || a.reps != b.reps
        || a.lapses != b.lapses
        || a.state != b.state
        || a.due_at != b.due_at
        || a.last_review_at != b.last_review_at
}

#[derive(Default)]
struct CardGroup {
    local: Vec<SyncFsrsCard>,
    remote: Vec<SyncFsrsCard>,
}

pub fn merge_fsrs_domain(
    local_cards_raw: &[SyncFsrsCard],
    remote_cards_raw: &[SyncFsrsCard],
    local_logs_raw: &[SyncReviewLog],
    remote_logs_raw: &[SyncReviewLog],
    valid_sentence_ids: &HashSet<String>,
    warnings: &mut Vec<String>,
) -> Result<FsrsDomainMerged, SyncMergeError> {
    let local_cards = dedupe_last_by(local_cards_raw, |c| c.id.clone());
    let remote_cards = dedupe_last_by(remote_cards_raw, |c| c.id.clone());

    let local_key_by_id: HashMap<&str, (&str, &str)> = local_cards
        .iter()
        .map(|card| {
            (
                card.id.as_str(),
                (card.module_type.as_str(), card.word.as_str()),
            )
        })
        .collect();
    for card in &remote_cards {
        if let Some((local_module, local_word)) = local_key_by_id.get(card.id.as_str()) {
            if *local_module != card.module_type.as_str() || *local_word != card.word.as_str() {
                return Err(SyncMergeError::RemoteInvalid(format!(
                    "远端错词卡 `{}` 的 ID 与本地卡片冲突（本地为 `{}`/`{}`，远端为 `{}`/`{}`），无法安全合并",
                    card.id, local_module, local_word, card.module_type, card.word
                )));
            }
        }
    }

    let mut groups: BTreeMap<(String, String), CardGroup> = BTreeMap::new();
    for card in local_cards {
        groups
            .entry((card.module_type.clone(), card.word.clone()))
            .or_default()
            .local
            .push(card);
    }
    for card in remote_cards {
        groups
            .entry((card.module_type.clone(), card.word.clone()))
            .or_default()
            .remote
            .push(card);
    }

    let mut card_alias: HashMap<String, String> = HashMap::new();
    let mut merged_cards: BTreeMap<String, SyncFsrsCard> = BTreeMap::new();
    let mut cards_added = 0_i64;
    let mut cards_updated = 0_i64;

    for ((module_type, word), group) in groups {
        let local_best = pick_best(&group.local, true);
        let remote_best = pick_best(&group.remote, false);
        let (winner, remote_wins) = match (local_best, remote_best) {
            (Some(l), Some(r)) => {
                if outranks(r, false, l, true) {
                    (r, true)
                } else {
                    (l, false)
                }
            }
            (Some(l), None) => (l, false),
            (None, Some(r)) => (r, true),
            (None, None) => continue,
        };
        let survivor_id = match (local_best, remote_best) {
            (Some(l), _) => l.id.clone(),
            (None, Some(r)) => r.id.clone(),
            (None, None) => continue,
        };

        let mut card = winner.clone();
        card.id = survivor_id.clone();

        if card.error_type.is_none() {
            card.error_type = group
                .local
                .iter()
                .chain(group.remote.iter())
                .find_map(|c| c.error_type.clone());
        }

        if let Some(context_id) = card.context_sentence_id.clone() {
            if !valid_sentence_ids.contains(&context_id) {
                warnings.push(format!(
                    "同步合并：错词卡 `{}`（{} / {}）的上下文句子 `{}` 不在合并后的句子中，已清空上下文",
                    card.id, module_type, word, context_id
                ));
                card.context_sentence_id = None;
            }
        }

        for duplicate in group.local.iter().chain(group.remote.iter()) {
            card_alias.insert(duplicate.id.clone(), survivor_id.clone());
        }

        match local_best {
            Some(local_canonical) => {
                if remote_wins && card_state_differs(local_canonical, &card) {
                    cards_updated += 1;
                }
            }
            None => cards_added += 1,
        }
        merged_cards.insert(survivor_id, card);
    }

    let remap_logs =
        |raw: &[SyncReviewLog], origin: &str, warns: &mut Vec<String>| -> Vec<SyncReviewLog> {
            dedupe_last_by(raw, |r| r.id.clone())
                .into_iter()
                .filter_map(|mut log| {
                    let mapped = card_alias
                        .get(&log.card_id)
                        .cloned()
                        .unwrap_or_else(|| log.card_id.clone());
                    if !merged_cards.contains_key(&mapped) {
                        warns.push(format!(
                            "同步合并：{origin}复习记录 `{}` 指向未知卡片 `{}`，已忽略",
                            log.id, log.card_id
                        ));
                        return None;
                    }
                    log.card_id = mapped;
                    Some(log)
                })
                .collect()
        };

    let local_logs = remap_logs(local_logs_raw, "本地", warnings);
    let remote_logs = remap_logs(remote_logs_raw, "远端", warnings);
    let (review_logs, log_delta) = merge_records(
        &local_logs,
        &remote_logs,
        |r| r.id.clone(),
        |local_row, _| MergeResolution::KeepLocal(local_row.clone()),
    );

    Ok(FsrsDomainMerged {
        cards: merged_cards.into_values().collect(),
        review_logs,
        cards_added,
        cards_updated,
        review_logs_added: log_delta.added,
    })
}
