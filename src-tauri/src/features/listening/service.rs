//! Listening 2.0 service: coarse-to-intensive queue with -1200ms reaction delay
//! compensation, smart FSRS sentence card promotion, objective grading, and
//! multi-speaker TTS transcript sliding-window prefetch (Phase 3.2).

use std::collections::HashMap;
use std::sync::Arc;

use mimir_core::book_md_parser::{ParsedQuestion, TranscriptTurn};
use mimir_core::exam_grader::{grade_exam, ExamGradeResult, GradeSubmissionItem};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::repo_materials::get_sentences;
use crate::db::repo_voice::list_profiles;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{SynthesizeResult, TtsProviderType, VoiceProfile};
use crate::services::review_service;
use crate::state::AppState;

use super::repo::{
    enqueue_intensive_sentence, find_intensive_item, get_material_book_fields,
    get_material_json_fields, list_intensive_queue, set_intensive_status, IntensiveQueueItem,
};

/// Reaction-delay compensation when marking a sentence during coarse listening.
pub const REACTION_DELAY_MS: i64 = 1_200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteIntensiveResult {
    pub completed: bool,
    pub fsrs_card_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsTranscriptPlaybackResult {
    pub sentence_index: usize,
    pub speaker: String,
    pub text: String,
    pub pause_after_ms: u32,
    pub audio: SynthesizeResult,
    pub prefetched_indices: Vec<usize>,
}

/// Match a sentence during coarse listening using `current_time_ms - 1200ms`
/// compensation (with optional `index_nudge`, e.g. `-1` for previous sentence)
/// and enqueue it into `intensive_queue`.
pub fn mark_sentence_for_intensive(
    db: &Database,
    material_id: &str,
    current_time_ms: i64,
    index_nudge: i32,
    now_ms: i64,
) -> AppResult<IntensiveQueueItem> {
    let sentences = db.with_read(|conn| get_sentences(conn, material_id))?;
    if sentences.is_empty() {
        return Err(AppError::not_found(format!(
            "材料 `{material_id}` 没有可标记的句子"
        )));
    }
    let target_ms = current_time_ms.saturating_sub(REACTION_DELAY_MS).max(0);

    let base_idx = sentences
        .iter()
        .position(|s| target_ms >= s.start_ms && target_ms <= s.end_ms)
        .or_else(|| sentences.iter().rposition(|s| s.start_ms <= target_ms))
        .unwrap_or(0);

    let final_idx = (base_idx as isize + index_nudge as isize)
        .clamp(0, (sentences.len() - 1) as isize) as usize;
    let chosen = sentences.get(final_idx).ok_or_else(|| {
        AppError::bug(
            "BUG_INDEX_OUT_OF_RANGE",
            "计算待精听句子下标越界",
            "请重试标记操作",
        )
    })?;

    let queue_id = format!("iq_{}", Uuid::new_v4().simple());
    let actual_id = db.with_write(|conn| {
        enqueue_intensive_sentence(conn, &queue_id, material_id, &chosen.id, now_ms)
    })?;

    Ok(IntensiveQueueItem {
        id: actual_id,
        material_id: material_id.to_string(),
        sentence_id: chosen.id.clone(),
        seq_index: chosen.seq_index,
        start_ms: chosen.start_ms,
        end_ms: chosen.end_ms,
        content: chosen.content.clone(),
        status: "pending".to_string(),
        created_at: now_ms,
    })
}

pub fn get_intensive_queue(db: &Database, material_id: &str) -> AppResult<Vec<IntensiveQueueItem>> {
    db.with_read(|conn| list_intensive_queue(conn, material_id))
}

/// Complete an intensive dictation item.
///
/// Smart FSRS promotion rule (Phase 3.2):
/// - If `auto_enqueue_fsrs` is true AND (`revealed_answer` OR `attempts >= 3`),
///   automatically promote the sentence into the shared FSRS queue as a
///   blind-listening `sentence` card (via `review_service::add_review_item`).
/// - Easy sentences nailed in 1–2 attempts without revealing the answer are NOT
///   auto-enqueued (learners can still star them manually).
pub fn complete_intensive_item(
    db: &Database,
    queue_id: &str,
    attempts: u32,
    revealed_answer: bool,
    auto_enqueue_fsrs: bool,
    now_ms: i64,
) -> AppResult<CompleteIntensiveResult> {
    let Some((sentence_id, content, material_id, audio_path)) =
        db.with_read(|conn| find_intensive_item(conn, queue_id))?
    else {
        return Err(AppError::not_found(format!(
            "待精听条目 `{queue_id}` 不存在"
        )));
    };

    db.with_write(|conn| set_intensive_status(conn, queue_id, "completed"))?;

    let should_promote = auto_enqueue_fsrs && (revealed_answer || attempts >= 3);
    let fsrs_card_id = if should_promote {
        let (book_id, unit_label) =
            db.with_read(|conn| get_material_book_fields(conn, &material_id))?;
        let note = if revealed_answer {
            "精听查看答案后自动加入盲听复习"
        } else {
            "精听多轮纠错后自动加入盲听复习"
        };
        let card_id = review_service::add_review_item_with_meta(
            db,
            "sentence",
            &content,
            None,
            Some(note),
            Some(&content),
            audio_path.as_deref(),
            Some(&sentence_id),
            book_id.as_deref(),
            unit_label.as_deref(),
            now_ms,
        )?;
        Some(card_id)
    } else {
        None
    };

    Ok(CompleteIntensiveResult {
        completed: true,
        fsrs_card_id,
    })
}

/// Grade objective listening questions stored in `materials.questions_json`
/// using the shared `mimir_core::exam_grader`.
pub fn grade_listening_questions(
    db: &Database,
    material_id: &str,
    user_answers: &HashMap<String, Vec<String>>,
) -> AppResult<ExamGradeResult> {
    let Some((_audio_source, _transcript, questions_json)) =
        db.with_read(|conn| get_material_json_fields(conn, material_id))?
    else {
        return Err(AppError::not_found(format!(
            "听力材料 `{material_id}` 不存在"
        )));
    };
    let Some(raw_q) = questions_json else {
        return Err(AppError::validation("该听力材料未配置粗听题目"));
    };
    let questions: Vec<ParsedQuestion> = serde_json::from_str(&raw_q)?;

    let submissions: Vec<GradeSubmissionItem> = questions
        .iter()
        .map(|q| {
            let key = format!("q{}", q.seq_index + 1);
            let ans = user_answers.get(&key).cloned().unwrap_or_default();
            GradeSubmissionItem {
                question_key: key,
                question_type: q.question_type,
                expected_answers: q.answers.clone(),
                user_answers: ans,
            }
        })
        .collect();

    Ok(grade_exam(&submissions))
}

/// Assign distinct voice profiles (rotating UK / AU / US accents) to speakers.
pub fn assign_speaker_profiles(
    turns: &[TranscriptTurn],
    profiles: &[VoiceProfile],
) -> HashMap<String, VoiceProfile> {
    let mut map: HashMap<String, VoiceProfile> = HashMap::new();
    if profiles.is_empty() {
        return map;
    }
    let mut next_idx = 0usize;
    for turn in turns {
        if !map.contains_key(&turn.speaker) {
            if let Some(profile) = profiles.get(next_idx % profiles.len()) {
                map.insert(turn.speaker.clone(), profile.clone());
                next_idx += 1;
            }
        }
    }
    map
}

/// Synthesize sentence `index` for a `tts_transcript` material and spawn a
/// cancellable background sliding-window prefetch for `index + 1` and `index + 2`.
pub async fn synthesize_tts_transcript_sentence(
    state: &AppState,
    material_id: &str,
    sentence_index: usize,
    speed: f32,
) -> AppResult<TtsTranscriptPlaybackResult> {
    let Some((_source, transcript_json, _q)) = state
        .db
        .with_read(|conn| get_material_json_fields(conn, material_id))?
    else {
        return Err(AppError::not_found(format!(
            "听力材料 `{material_id}` 不存在"
        )));
    };
    let Some(raw_transcript) = transcript_json else {
        return Err(AppError::validation("该材料未包含 TTS 原文脚本"));
    };
    let turns: Vec<TranscriptTurn> = serde_json::from_str(&raw_transcript)?;
    let current = turns.get(sentence_index).ok_or_else(|| {
        AppError::validation(format!(
            "句子下标 {sentence_index} 超出范围（共 {} 句）",
            turns.len()
        ))
    })?;

    let profiles = state.db.with_read(list_profiles)?;
    if profiles.is_empty() {
        return Err(AppError::cfg(
            "CFG_TTS_NO_PROFILE",
            "没有可用的 TTS 音色配置",
            "请先在「语音音色」中添加或恢复默认音色",
        ));
    }

    let speaker_map = assign_speaker_profiles(&turns, &profiles);
    let fallback_offline = profiles
        .iter()
        .find(|p| {
            matches!(
                p.provider_type,
                TtsProviderType::LocalOnnx | TtsProviderType::System
            )
        })
        .cloned();
    let profile = speaker_map
        .get(&current.speaker)
        .or_else(|| profiles.first())
        .ok_or_else(|| AppError::cfg("CFG_TTS_NO_PROFILE", "没有可用音色", "请配置默认语音音色"))?;

    let audio = match state.tts.synthesize(&current.text, profile, speed).await {
        Ok(res) => res,
        Err(primary_err) => {
            if let Some(offline) = &fallback_offline {
                state
                    .tts
                    .synthesize(&current.text, offline, speed)
                    .await
                    .map_err(AppError::Message)?
            } else {
                return Err(AppError::Message(primary_err));
            }
        }
    };

    // Spawn cancellable sliding-window prefetch for `i+1` and `i+2`.
    let mut prefetch_items: Vec<(String, VoiceProfile, f32)> = Vec::new();
    let mut prefetched_indices: Vec<usize> = Vec::new();
    for offset in [1usize, 2usize] {
        let next_idx = sentence_index + offset;
        if let Some(next_turn) = turns.get(next_idx) {
            if let Some(p) = speaker_map
                .get(&next_turn.speaker)
                .or_else(|| profiles.first())
            {
                prefetch_items.push((next_turn.text.clone(), p.clone(), speed));
                prefetched_indices.push(next_idx);
            }
        }
    }

    if !prefetch_items.is_empty() {
        let task_guard = state.tasks.register(format!("tts_prefetch:{material_id}"));
        let tts = Arc::clone(&state.tts);
        tokio::spawn(async move {
            let _guard = task_guard;
            let token = _guard.token();
            let _ = tts
                .prefetch_window(prefetch_items, fallback_offline, token)
                .await;
        });
    }

    Ok(TtsTranscriptPlaybackResult {
        sentence_index,
        speaker: current.speaker.clone(),
        text: current.text.clone(),
        pause_after_ms: current.pause_after_ms,
        audio,
        prefetched_indices,
    })
}
