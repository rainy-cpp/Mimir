//! Speaking session orchestration: offline ASR, pronunciation evaluation,
//! cancellable SSE free-talk stream, and speaking mistakes -> FSRS.

use std::sync::Arc;
use std::time::Instant;

use rusqlite::params;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::clock::now_ms;
use crate::db::repo_fsrs::find_card_by_word;
use crate::db::repo_llm::find_default_profile as find_default_llm_profile;
use crate::db::repo_speaking::{
    create_speaking_session, get_speaking_session, insert_pronunciation_log, insert_speaking_turn,
    list_speaking_turns, update_speaking_session_meta, PronunciationLogRecord,
};
use crate::db::repo_voice::find_default_profile as find_default_voice_profile;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{
    AsrResult, PronunciationReport, SpeakingSentencePayload, SpeakingSession, SpeakingStreamReply,
    SpeakingTurn, SpeechMetrics, VoiceProfile,
};
use crate::services::asr::AsrEngine;
use crate::services::model_manager::EngineKind;
use crate::services::pron_service::build_report_from_transcript;
use crate::state::AppState;

use super::pipeline::{run_stream_pipeline, send_chat_stream_request, ChunkSink, SentenceSink};
use super::prompts::{
    ai_not_configured, build_chat_messages, default_mode_for_role, normalize_role, normalize_topic,
    resolve_mode, validate_llm_config, validate_session_id, validate_speech_metrics,
    validate_target_text, validate_user_text, validate_wav_bytes, MAX_CONTEXT_TURNS,
    MAX_WORD_CHARS, MIN_WORD_CHARS, MODES, SPEAKING_ERROR_TYPES,
};

const EVENT_SENTENCE_READY: &str = "speaking://sentence_ready";
const EVENT_ASSISTANT_CHUNK: &str = "speaking://assistant_chunk";

async fn run_asr_blocking(engine: Arc<AsrEngine>, wav_bytes: Arc<[u8]>) -> AppResult<AsrResult> {
    tokio::task::spawn_blocking(move || engine.transcribe(&wav_bytes))
        .await
        .unwrap_or_else(|err| {
            log::error!("离线语音识别任务异常终止：{err}");
            Err(AppError::coded("ASR_FAILED", "离线语音识别失败，请重试"))
        })
}

pub async fn transcribe_audio(state: &AppState, wav_bytes: Vec<u8>) -> AppResult<AsrResult> {
    validate_wav_bytes(&wav_bytes)?;
    let started = Instant::now();
    let (engine, _in_flight) = state
        .models
        .ensure_asr_engine_async(&state.db, EngineKind::Dialogue)
        .await?;
    let result = run_asr_blocking(engine, Arc::from(wav_bytes)).await?;
    log::info!(
        "离线语音识别完成：chars={} elapsed_ms={}",
        result.transcript.chars().count(),
        started.elapsed().as_millis()
    );
    Ok(result)
}

pub async fn evaluate_pronunciation(
    state: &AppState,
    target_text: &str,
    wav_bytes: Vec<u8>,
) -> AppResult<PronunciationReport> {
    let target = validate_target_text(target_text)?;
    validate_wav_bytes(&wav_bytes)?;
    let started = Instant::now();
    let wav_shared: Arc<[u8]> = Arc::from(wav_bytes);

    let (engine, _in_flight) = state
        .models
        .ensure_asr_engine_async(&state.db, EngineKind::Pronunciation)
        .await?;
    let asr = run_asr_blocking(engine, Arc::clone(&wav_shared)).await?;
    let transcript = asr.transcript.trim().to_string();
    if transcript.is_empty() {
        return Err(AppError::coded(
            "ASR_EMPTY",
            "没有识别到清晰的英语语音，请靠近麦克风再试一次",
        ));
    }

    let dict = Arc::clone(&state.dict);
    let report_target = target.clone();
    let joined = tokio::task::spawn_blocking(move || {
        build_report_from_transcript(&report_target, &transcript, &wav_shared, &dict)
    })
    .await
    .map_err(|err| {
        log::error!("发音评估任务异常终止：{err}");
        AppError::coded("PRONUNCIATION_FAILED", "发音评估失败，请稍后重试")
    })?;
    let report = joined?;

    let record = PronunciationLogRecord {
        id: format!("pron_{}", Uuid::new_v4()),
        target_text: target,
        expected_ipa: report.expected_ipa.clone(),
        actual_ipa: report.actual_ipa.clone(),
        score: f64::from(report.score),
        error_tags: report.error_tags.clone(),
        created_at: now_ms(),
    };
    state
        .db
        .with_write(|conn| insert_pronunciation_log(conn, &record))?;

    log::info!(
        "发音评估完成：score={:.1} tokens={} error_tags={} elapsed_ms={}",
        report.score,
        report.tokens.len(),
        report.error_tags.len(),
        started.elapsed().as_millis()
    );
    Ok(report)
}

fn load_default_voice_profile(state: &AppState) -> Option<VoiceProfile> {
    state
        .db
        .with_read(find_default_voice_profile)
        .unwrap_or_else(|err| {
            log::warn!("读取默认 TTS 音色失败，口语回复将仅发送文本：{err}");
            None
        })
}

#[allow(clippy::too_many_arguments)]
pub async fn send_free_talk_stream(
    app: &AppHandle,
    state: &AppState,
    session_id: &str,
    user_text: &str,
    role: &str,
    mode: Option<&str>,
    topic: Option<&str>,
    metrics: Option<SpeechMetrics>,
    audio_path: Option<&str>,
) -> AppResult<SpeakingStreamReply> {
    let sink = |payload: &SpeakingSentencePayload| {
        if let Err(err) = app.emit(EVENT_SENTENCE_READY, payload) {
            log::warn!(
                "发送 {EVENT_SENTENCE_READY} 事件失败（seq={}）：{err}",
                payload.seq
            );
        }
    };
    let chunk_sink = |delta: &str| {
        let payload = serde_json::json!({
            "sessionId": session_id,
            "delta": delta,
        });
        if let Err(err) = app.emit(EVENT_ASSISTANT_CHUNK, payload) {
            log::warn!("发送 {EVENT_ASSISTANT_CHUNK} 事件失败：{err}");
        }
    };
    let task_guard = state.tasks.register(format!("speaking:{session_id}"));
    send_free_talk_stream_with_sinks(
        &sink,
        Some(&chunk_sink),
        state,
        session_id,
        user_text,
        role,
        mode,
        topic,
        metrics,
        audio_path,
        task_guard.token(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn send_free_talk_stream_with_sink(
    sink: SentenceSink<'_>,
    state: &AppState,
    session_id: &str,
    user_text: &str,
    role: &str,
    mode: Option<&str>,
    topic: Option<&str>,
    metrics: Option<SpeechMetrics>,
    audio_path: Option<&str>,
    cancel: CancellationToken,
) -> AppResult<SpeakingStreamReply> {
    send_free_talk_stream_with_sinks(
        sink, None, state, session_id, user_text, role, mode, topic, metrics, audio_path, cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn send_free_talk_stream_with_sinks(
    sink: SentenceSink<'_>,
    chunk_sink: Option<ChunkSink<'_>>,
    state: &AppState,
    session_id: &str,
    user_text: &str,
    role: &str,
    mode: Option<&str>,
    topic: Option<&str>,
    metrics: Option<SpeechMetrics>,
    audio_path: Option<&str>,
    cancel: CancellationToken,
) -> AppResult<SpeakingStreamReply> {
    let session_id = validate_session_id(session_id)?;
    let user_text = validate_user_text(user_text)?;
    let role = normalize_role(role)?;
    let requested_mode = match mode.map(str::trim).filter(|m| !m.is_empty()) {
        Some(raw) => Some(resolve_mode(Some(raw), &role)?),
        None => None,
    };
    let requested_topic = normalize_topic(topic)?;
    validate_speech_metrics(metrics.as_ref())?;
    let audio_path = audio_path
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string);

    let profile = state
        .db
        .with_read(find_default_llm_profile)?
        .ok_or_else(ai_not_configured)?;
    let llm = validate_llm_config(&profile)?;

    let now = now_ms();
    let existing_session = state
        .db
        .with_read(|conn| get_speaking_session(conn, &session_id))?;
    let existing_session = match existing_session {
        Some(session) => Some(session),
        None => {
            let new_session = SpeakingSession {
                id: session_id.clone(),
                mode: requested_mode
                    .clone()
                    .unwrap_or_else(|| default_mode_for_role(&role)),
                role_preset: role.clone(),
                topic: requested_topic.clone(),
                avg_wpm: None,
                ai_review_json: None,
                created_at: now,
                turn_count: 0,
            };
            match state
                .db
                .with_write(|conn| create_speaking_session(conn, &new_session))
            {
                Ok(()) => None,
                Err(create_err) => {
                    match state
                        .db
                        .with_read(|conn| get_speaking_session(conn, &session_id))?
                    {
                        Some(session) => Some(session),
                        None => return Err(create_err),
                    }
                }
            }
        }
    };

    let effective_mode = requested_mode
        .or_else(|| {
            existing_session
                .as_ref()
                .map(|s| s.mode.clone())
                .filter(|stored| MODES.contains(&stored.as_str()))
        })
        .unwrap_or_else(|| default_mode_for_role(&role));
    let effective_topic =
        requested_topic.or_else(|| existing_session.as_ref().and_then(|s| s.topic.clone()));

    let prior_turns = state
        .db
        .with_read(|conn| list_speaking_turns(conn, &session_id))?;
    let context_start = prior_turns.len().saturating_sub(MAX_CONTEXT_TURNS);
    let context_turns = prior_turns.get(context_start..).unwrap_or(&[]);
    let messages = build_chat_messages(
        &role,
        &effective_mode,
        effective_topic.as_deref(),
        context_turns,
        &user_text,
    );

    let user_created_at = match prior_turns.last() {
        Some(last) => now.max(last.created_at.saturating_add(1)),
        None => now,
    };
    let user_turn = SpeakingTurn {
        id: format!("turn_u_{}", Uuid::new_v4()),
        session_id: session_id.clone(),
        speaker: "user".to_string(),
        transcript: user_text,
        audio_path,
        metrics: metrics.clone(),
        created_at: user_created_at,
    };
    state
        .db
        .with_write(|conn| insert_speaking_turn(conn, &user_turn))?;
    if let Some(speech_metrics) = &metrics {
        state.db.with_write(|conn| {
            update_speaking_session_meta(conn, &session_id, Some(speech_metrics.wpm), None)
        })?;
    }

    let voice_profile = load_default_voice_profile(state);
    let started = Instant::now();
    let response = send_chat_stream_request(&llm, &messages, &cancel).await?;
    let outcome = run_stream_pipeline(
        sink,
        chunk_sink,
        Arc::clone(&state.tts),
        voice_profile,
        &session_id,
        &llm,
        response,
        started,
        cancel,
    )
    .await?;

    let assistant_text = outcome.full_text.trim().to_string();
    let assistant_turn = SpeakingTurn {
        id: format!("turn_a_{}", Uuid::new_v4()),
        session_id: session_id.clone(),
        speaker: "assistant".to_string(),
        transcript: assistant_text.clone(),
        audio_path: None,
        metrics: None,
        created_at: now_ms().max(user_created_at.saturating_add(1)),
    };
    state
        .db
        .with_write(|conn| insert_speaking_turn(conn, &assistant_turn))?;

    Ok(SpeakingStreamReply {
        session_id,
        assistant_text,
        sentences: outcome.sentences,
    })
}

fn normalize_speaking_word(word: &str) -> AppResult<String> {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("口语错词不能为空"));
    }
    let length = trimmed.chars().count();
    if !(MIN_WORD_CHARS..=MAX_WORD_CHARS).contains(&length) {
        return Err(AppError::validation(format!(
            "口语错词长度需为 {MIN_WORD_CHARS}–{MAX_WORD_CHARS} 个字符（当前 {length} 个）"
        )));
    }
    Ok(trimmed.to_string())
}

fn normalize_speaking_error_type(error_type: Option<&str>) -> AppResult<String> {
    let normalized = error_type
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "speaking_weakness".to_string());
    if SPEAKING_ERROR_TYPES.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(AppError::validation(format!(
            "不支持的口语错词类型 `{normalized}`（允许 {}）",
            SPEAKING_ERROR_TYPES.join(" / ")
        )))
    }
}

pub fn add_speaking_mistake_to_db(
    db: &Database,
    word: &str,
    error_type: Option<&str>,
    now: i64,
) -> AppResult<String> {
    let word = normalize_speaking_word(word)?;
    let error_type = normalize_speaking_error_type(error_type)?;

    let mut hasher = Sha256::new();
    hasher.update(b"speaking|");
    hasher.update(word.as_bytes());
    let digest = hex::encode(hasher.finalize());
    let card_id = format!("card_sp_{}", &digest[..24]);

    db.transaction(|tx| {
        if let Some(existing) = find_card_by_word(tx, "speaking", &word)? {
            return Ok(existing.id);
        }
        let affected = tx.execute(
            "INSERT INTO fsrs_cards
                (id, module_type, word, context_sentence_id, error_type,
                 stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                 state, due_at, last_review_at)
             VALUES (?1, 'speaking', ?2, NULL, ?3, 0, 0, 0, 0, 0, 0, 0, ?4, NULL)",
            params![card_id, word, error_type, now],
        )?;
        if affected == 0 {
            return Err(AppError::coded("FSRS_ERROR", "口语错词卡写入失败，请重试"));
        }
        Ok(card_id)
    })
}

pub fn add_speaking_mistake(
    state: &AppState,
    word: &str,
    error_type: Option<&str>,
) -> AppResult<String> {
    add_speaking_mistake_to_db(&state.db, word, error_type, now_ms())
}
