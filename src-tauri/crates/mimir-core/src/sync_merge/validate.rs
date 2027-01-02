//! Pure validation for local and remote WebDAV sync snapshots.

use super::{SyncMergeError, SyncSnapshot, LOCAL_SCHEMA_VERSION, MAX_SNAPSHOT_ITEMS};

const MAX_DEVICE_ID_CHARS: usize = 200;
const MAX_ID_CHARS: usize = 200;
const MAX_MODULE_TYPE_CHARS: usize = 64;
const MAX_WORD_CHARS: usize = 200;
const MAX_ERROR_TYPE_CHARS: usize = 64;
const MAX_TITLE_CHARS: usize = 500;
const MAX_CONTENT_CHARS: usize = 50_000;
const MAX_USER_INPUT_CHARS: usize = 50_000;
const MAX_TOTAL_SENTENCES: i64 = 10_000_000;

fn err_for(is_remote: bool, message: String) -> SyncMergeError {
    if is_remote {
        SyncMergeError::RemoteInvalid(message)
    } else {
        SyncMergeError::LocalInvalid(message)
    }
}

pub fn validate_snapshot(snapshot: &SyncSnapshot, is_remote: bool) -> Result<(), SyncMergeError> {
    let origin = if is_remote {
        "远端同步快照"
    } else {
        "本地同步快照"
    };

    if snapshot.schema_version > LOCAL_SCHEMA_VERSION {
        if is_remote {
            return Err(SyncMergeError::RemoteVersionTooNew {
                remote_version: snapshot.schema_version,
                local_version: LOCAL_SCHEMA_VERSION,
            });
        }
        return Err(SyncMergeError::LocalInvalid(format!(
            "{origin}的 schemaVersion 为 {}，高于当前支持版本 {LOCAL_SCHEMA_VERSION}",
            snapshot.schema_version
        )));
    }
    if snapshot.schema_version == 0 {
        return Err(err_for(
            is_remote,
            format!("{origin}的 schemaVersion 不能为 0"),
        ));
    }

    let device_len = snapshot.device_id.chars().count();
    if device_len > MAX_DEVICE_ID_CHARS {
        return Err(err_for(
            is_remote,
            format!("{origin}的 deviceId 过长（{device_len} 个字符，上限 {MAX_DEVICE_ID_CHARS}）"),
        ));
    }

    let counts = [
        ("materials", snapshot.materials.len()),
        ("sentences", snapshot.sentences.len()),
        ("dictationLogs", snapshot.dictation_logs.len()),
        ("fsrsCards", snapshot.fsrs_cards.len()),
        ("reviewLogs", snapshot.review_logs.len()),
        ("vocabPassages", snapshot.vocab_passages.len()),
        ("vocabPassageTargets", snapshot.vocab_passage_targets.len()),
    ];
    for (name, len) in counts {
        if len > MAX_SNAPSHOT_ITEMS {
            return Err(err_for(
                is_remote,
                format!("{origin}的 {name} 条目数过多（{len}，上限 {MAX_SNAPSHOT_ITEMS}）"),
            ));
        }
    }

    for (index, material) in snapshot.materials.iter().enumerate() {
        let at = format!("{origin} materials[{index}]");
        check_text(is_remote, &at, "id", &material.id, MAX_ID_CHARS, false)?;
        check_text(
            is_remote,
            &at,
            "moduleType",
            &material.module_type,
            MAX_MODULE_TYPE_CHARS,
            false,
        )?;
        check_text(
            is_remote,
            &at,
            "title",
            &material.title,
            MAX_TITLE_CHARS,
            false,
        )?;
        if !(0..=MAX_TOTAL_SENTENCES).contains(&material.total_sentences) {
            return Err(err_for(
                is_remote,
                format!(
                    "{at} 的 totalSentences 超出合理范围（{}）",
                    material.total_sentences
                ),
            ));
        }
    }

    for (index, sentence) in snapshot.sentences.iter().enumerate() {
        let at = format!("{origin} sentences[{index}]");
        check_text(is_remote, &at, "id", &sentence.id, MAX_ID_CHARS, false)?;
        check_text(
            is_remote,
            &at,
            "materialId",
            &sentence.material_id,
            MAX_ID_CHARS,
            false,
        )?;
        check_non_negative(is_remote, &at, "seqIndex", sentence.seq_index)?;
        check_non_negative(is_remote, &at, "startMs", sentence.start_ms)?;
        check_non_negative(is_remote, &at, "endMs", sentence.end_ms)?;
        check_text(
            is_remote,
            &at,
            "content",
            &sentence.content,
            MAX_CONTENT_CHARS,
            true,
        )?;
    }

    for (index, log) in snapshot.dictation_logs.iter().enumerate() {
        let at = format!("{origin} dictationLogs[{index}]");
        check_text(is_remote, &at, "id", &log.id, MAX_ID_CHARS, false)?;
        check_text(
            is_remote,
            &at,
            "sentenceId",
            &log.sentence_id,
            MAX_ID_CHARS,
            false,
        )?;
        check_text(
            is_remote,
            &at,
            "userInput",
            &log.user_input,
            MAX_USER_INPUT_CHARS,
            true,
        )?;
        if !log.accuracy.is_finite() || !(0.0..=100.0).contains(&log.accuracy) {
            return Err(err_for(
                is_remote,
                format!(
                    "{at} 的 accuracy 必须是 0~100 之间的有限数（{}）",
                    log.accuracy
                ),
            ));
        }
    }

    for (index, card) in snapshot.fsrs_cards.iter().enumerate() {
        let at = format!("{origin} fsrsCards[{index}]");
        check_text(is_remote, &at, "id", &card.id, MAX_ID_CHARS, false)?;
        check_text(
            is_remote,
            &at,
            "moduleType",
            &card.module_type,
            MAX_MODULE_TYPE_CHARS,
            false,
        )?;
        check_text(is_remote, &at, "word", &card.word, MAX_WORD_CHARS, false)?;
        if let Some(context) = &card.context_sentence_id {
            check_text(
                is_remote,
                &at,
                "contextSentenceId",
                context,
                MAX_ID_CHARS,
                false,
            )?;
        }
        if let Some(error_type) = &card.error_type {
            check_text(
                is_remote,
                &at,
                "errorType",
                error_type,
                MAX_ERROR_TYPE_CHARS,
                true,
            )?;
        }
        check_non_negative_float(is_remote, &at, "stability", card.stability)?;
        check_non_negative_float(is_remote, &at, "difficulty", card.difficulty)?;
        check_non_negative(is_remote, &at, "elapsedDays", card.elapsed_days)?;
        check_non_negative(is_remote, &at, "scheduledDays", card.scheduled_days)?;
        check_non_negative(is_remote, &at, "reps", card.reps)?;
        check_non_negative(is_remote, &at, "lapses", card.lapses)?;
        if !(0..=3).contains(&card.state) {
            return Err(err_for(
                is_remote,
                format!("{at} 的 state 非法（{}，允许 0~3）", card.state),
            ));
        }
    }

    for (index, log) in snapshot.review_logs.iter().enumerate() {
        let at = format!("{origin} reviewLogs[{index}]");
        check_text(is_remote, &at, "id", &log.id, MAX_ID_CHARS, false)?;
        check_text(is_remote, &at, "cardId", &log.card_id, MAX_ID_CHARS, false)?;
        if !(1..=4).contains(&log.rating) {
            return Err(err_for(
                is_remote,
                format!("{at} 的 rating 非法（{}，允许 1~4）", log.rating),
            ));
        }
        check_non_negative(is_remote, &at, "scheduledDays", log.scheduled_days)?;
    }

    for (index, passage) in snapshot.vocab_passages.iter().enumerate() {
        let at = format!("{origin} vocabPassages[{index}]");
        if passage.id <= 0 {
            return Err(err_for(
                is_remote,
                format!("{at} 的 id 必须为正整数（{}）", passage.id),
            ));
        }
        check_text(
            is_remote,
            &at,
            "title",
            &passage.title,
            MAX_TITLE_CHARS,
            false,
        )?;
        check_text(
            is_remote,
            &at,
            "chapter",
            &passage.chapter,
            MAX_TITLE_CHARS,
            true,
        )?;
        check_text(
            is_remote,
            &at,
            "highlightMode",
            &passage.highlight_mode,
            MAX_MODULE_TYPE_CHARS,
            false,
        )?;
        check_text(is_remote, &at, "rawMd", &passage.raw_md, 500_000, false)?;
        check_non_negative(is_remote, &at, "targetCount", passage.target_count)?;
    }

    for (index, target) in snapshot.vocab_passage_targets.iter().enumerate() {
        let at = format!("{origin} vocabPassageTargets[{index}]");
        if target.passage_id <= 0 {
            return Err(err_for(
                is_remote,
                format!("{at} 的 passageId 必须为正整数（{}）", target.passage_id),
            ));
        }
        check_text(
            is_remote,
            &at,
            "targetKey",
            &target.target_key,
            MAX_WORD_CHARS,
            false,
        )?;
        check_text(
            is_remote,
            &at,
            "surface",
            &target.surface,
            MAX_WORD_CHARS,
            false,
        )?;
        check_text(
            is_remote,
            &at,
            "contextSentence",
            &target.context_sentence,
            MAX_CONTENT_CHARS,
            true,
        )?;
        check_text(
            is_remote,
            &at,
            "clozeSentence",
            &target.cloze_sentence,
            MAX_CONTENT_CHARS,
            true,
        )?;
        check_non_negative(is_remote, &at, "occurrenceCount", target.occurrence_count)?;
        check_non_negative(is_remote, &at, "sortOrder", target.sort_order)?;
        if !(0..=1).contains(&target.is_mastered) {
            return Err(err_for(
                is_remote,
                format!(
                    "{at} 的 isMastered 非法（{}，允许 0 或 1）",
                    target.is_mastered
                ),
            ));
        }
    }

    Ok(())
}

fn check_text(
    is_remote: bool,
    at: &str,
    field: &str,
    value: &str,
    max_chars: usize,
    allow_empty: bool,
) -> Result<(), SyncMergeError> {
    if !allow_empty && value.trim().is_empty() {
        return Err(err_for(is_remote, format!("{at} 的 {field} 不能为空")));
    }
    let count = value.chars().count();
    if count > max_chars {
        return Err(err_for(
            is_remote,
            format!("{at} 的 {field} 过长（{count} 个字符，上限 {max_chars}）"),
        ));
    }
    Ok(())
}

fn check_non_negative(
    is_remote: bool,
    at: &str,
    field: &str,
    value: i64,
) -> Result<(), SyncMergeError> {
    if value < 0 {
        return Err(err_for(
            is_remote,
            format!("{at} 的 {field} 不能为负数（{value}）"),
        ));
    }
    Ok(())
}

fn check_non_negative_float(
    is_remote: bool,
    at: &str,
    field: &str,
    value: f64,
) -> Result<(), SyncMergeError> {
    if !value.is_finite() || value < 0.0 {
        return Err(err_for(
            is_remote,
            format!("{at} 的 {field} 必须是有限的非负数（{value}）"),
        ));
    }
    Ok(())
}
