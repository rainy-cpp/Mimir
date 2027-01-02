//! Bounded-channel SSE → sentence split → TTS synthesis → ordered emit pipeline
//! with cooperative [`CancellationToken`] support at every stage (Phase 2.2).

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::{AppError, AppResult};
use crate::infra::dev_trace::mask_secret;
use crate::infra::http::{collapse_and_truncate, shared_client_for_endpoint};
use crate::models::{SpeakingSentencePayload, VoiceProfile};
use crate::services::llm::ChatMessage;
use crate::services::tts::TtsManager;

use super::prompts::ValidatedLlmConfig;
use super::state_machine::{
    extract_json_reply, parse_sse_data_line, SpeakingStreamState, SseLine, SseLineBuffer,
    StreamAction, StreamEvent,
};

const REQUEST_TIMEOUT_SECS: u64 = 90;
const SPEAKING_TEMPERATURE: f32 = 0.7;
const ERROR_BODY_LIMIT_CHARS: usize = 300;
const ERROR_TEXT_LIMIT_CHARS: usize = 240;
const MAX_COLLECTED_RAW_BODY_BYTES: usize = 2 * 1024 * 1024;
/// Bounded backpressure channel capacity between SSE splitter and TTS worker.
pub const TTS_PIPELINE_CAPACITY: usize = 16;

pub type SentenceSink<'a> = &'a (dyn Fn(&SpeakingSentencePayload) + Send + Sync);
/// Receives throttled partial assistant text (30–50 ms batching window).
pub type ChunkSink<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// Maximum cadence for partial-text emits from the SSE producer.
pub const CHUNK_FLUSH_INTERVAL: Duration = Duration::from_millis(40);

struct ChunkBatcher<'a> {
    sink: Option<ChunkSink<'a>>,
    pending: String,
    last_flush: Instant,
}

impl<'a> ChunkBatcher<'a> {
    fn new(sink: Option<ChunkSink<'a>>) -> Self {
        Self {
            sink,
            pending: String::new(),
            last_flush: Instant::now() - CHUNK_FLUSH_INTERVAL,
        }
    }

    fn push(&mut self, text: &str) {
        if self.sink.is_some() {
            self.pending.push_str(text);
        }
    }

    fn flush(&mut self) {
        if let Some(sink) = self.sink {
            if !self.pending.is_empty() {
                sink(&self.pending);
            }
        }
        self.pending.clear();
        self.last_flush = Instant::now();
    }

    fn maybe_flush(&mut self) {
        if !self.pending.is_empty() && self.last_flush.elapsed() >= CHUNK_FLUSH_INTERVAL {
            self.flush();
        }
    }
}

#[derive(Debug)]
pub struct PipelineOutcome {
    pub full_text: String,
    pub sentences: Vec<SpeakingSentencePayload>,
}

fn reqwest_error_summary(err: &reqwest::Error) -> String {
    crate::infra::http::reqwest_error_summary(err, ERROR_TEXT_LIMIT_CHARS)
}

fn llm_timeout_error() -> AppError {
    AppError::coded(
        "LLM_TIMEOUT",
        format!("AI 请求超时（{REQUEST_TIMEOUT_SECS} 秒），请检查网络或稍后重试"),
    )
}

fn cancelled_error() -> AppError {
    AppError::coded("TASK_CANCELLED", "口语对话流已取消")
}

pub async fn send_chat_stream_request(
    llm: &ValidatedLlmConfig,
    messages: &[ChatMessage],
    cancel: &CancellationToken,
) -> AppResult<reqwest::Response> {
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    let client = shared_client_for_endpoint(&llm.endpoint).map_err(|err| {
        AppError::coded(
            "LLM_REQUEST_FAILED",
            format!(
                "初始化 AI 网络客户端失败：{}",
                mask_secret(
                    &collapse_and_truncate(&err, ERROR_TEXT_LIMIT_CHARS),
                    &llm.api_key
                )
            ),
        )
    })?;

    let payload = json!({
        "model": llm.model,
        "messages": messages,
        "temperature": SPEAKING_TEMPERATURE,
        "stream": true,
    });
    let mut request = client
        .post(&llm.endpoint)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .json(&payload);
    if !llm.api_key.is_empty() {
        request = request.bearer_auth(&llm.api_key);
    }

    let started = Instant::now();
    let send_res = tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled_error()),
        res = request.send() => res,
    };

    let response = match send_res {
        Ok(response) => response,
        Err(err) => {
            let elapsed_ms = started.elapsed().as_millis();
            if err.is_timeout() {
                log::warn!(
                    "口语 AI 流式请求超时：model={} elapsed_ms={elapsed_ms}",
                    llm.model
                );
                return Err(llm_timeout_error());
            }
            log::warn!(
                "口语 AI 流式请求失败：model={} elapsed_ms={elapsed_ms}",
                llm.model
            );
            return Err(AppError::coded(
                "LLM_REQUEST_FAILED",
                format!(
                    "无法连接 AI 服务（model={}）：{}。请检查 Base URL、网络或代理设置",
                    llm.model,
                    mask_secret(&reqwest_error_summary(&err), &llm.api_key)
                ),
            ));
        }
    };

    let status = response.status();
    if !status.is_success() {
        let body_text = response.text().await.unwrap_or_default();
        let detail = mask_secret(
            &collapse_and_truncate(&body_text, ERROR_BODY_LIMIT_CHARS),
            &llm.api_key,
        );
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!("：{detail}")
        };
        let code = status.as_u16();
        let model = &llm.model;
        let message = match code {
            401 | 403 => format!(
                "AI 服务鉴权失败（HTTP {code}，model={model}），请检查 API Key 或模型权限{suffix}"
            ),
            404 => format!(
                "AI 服务接口不存在（HTTP 404，model={model}），请检查 Base URL 是否包含正确路径（如 /v1）{suffix}"
            ),
            429 => format!("AI 服务请求过于频繁或额度不足（HTTP 429，model={model}）{suffix}"),
            _ => format!("AI 服务调用失败（HTTP {code}，model={model}）{suffix}"),
        };
        return Err(AppError::coded("LLM_HTTP_ERROR", message));
    }

    Ok(response)
}

/// Execute the bounded `SSE → SentenceSplitter → mpsc(16) → TTS → ordered emit`
/// pipeline. Guarantees no assistant turn commit when cancelled or errored.
#[allow(clippy::too_many_arguments)]
pub async fn run_stream_pipeline(
    sink: SentenceSink<'_>,
    chunk_sink: Option<ChunkSink<'_>>,
    tts: Arc<TtsManager>,
    voice_profile: Option<VoiceProfile>,
    session_id: &str,
    llm: &ValidatedLlmConfig,
    response: reqwest::Response,
    started: Instant,
    cancel: CancellationToken,
) -> AppResult<PipelineOutcome> {
    let is_sse = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"));

    let (tx, mut rx) = mpsc::channel::<(u32, String)>(TTS_PIPELINE_CAPACITY);
    let consumer_tts = Arc::clone(&tts);
    let consumer_voice = voice_profile;
    let consumer_session = session_id.to_string();
    let consumer_cancel = cancel.clone();

    // Consumer future runs concurrently via `tokio::join!` so it can borrow `sink`
    // cleanly without requiring `'static`.
    let consumer_fut = async move {
        let mut delivered: Vec<SpeakingSentencePayload> = Vec::new();
        loop {
            let next_item = tokio::select! {
                biased;
                _ = consumer_cancel.cancelled() => break,
                item = rx.recv() => item,
            };
            let Some((seq, text)) = next_item else {
                break;
            };
            let mut audio_local_path = String::new();
            if let Some(profile) = &consumer_voice {
                let synth_res = tokio::select! {
                    biased;
                    _ = consumer_cancel.cancelled() => break,
                    res = consumer_tts.synthesize(&text, profile, 1.0) => res,
                };
                match synth_res {
                    Ok(result) => audio_local_path = result.audio_local_path,
                    Err(err) => {
                        log::warn!(
                            "口语回复句子 TTS 合成失败（seq={seq}），仅发送文本：{}",
                            collapse_and_truncate(&err, ERROR_TEXT_LIMIT_CHARS)
                        );
                    }
                }
            }
            if consumer_cancel.is_cancelled() {
                break;
            }
            let payload = SpeakingSentencePayload {
                session_id: consumer_session.clone(),
                seq,
                text,
                audio_local_path,
            };
            sink(&payload);
            delivered.push(payload);
        }
        delivered
    };

    let producer_fut = async move {
        let mut machine = SpeakingStreamState::new();
        let mut batcher = ChunkBatcher::new(chunk_sink);
        if is_sse {
            drive_sse_producer(
                &mut machine,
                &tx,
                llm,
                response,
                started,
                &cancel,
                &mut batcher,
            )
            .await?;
        } else {
            drive_json_producer(
                &mut machine,
                &tx,
                llm,
                response,
                started,
                &cancel,
                &mut batcher,
            )
            .await?;
        }

        let end_actions = machine.step(if cancel.is_cancelled() {
            StreamEvent::Cancelled
        } else {
            StreamEvent::EndOfStream
        });

        let mut committed_text: Option<String> = None;
        for action in end_actions {
            match action {
                StreamAction::EnqueueTts { seq, text } => {
                    batcher.flush();
                    if tx.send((seq, text)).await.is_err() {
                        break;
                    }
                }
                StreamAction::CommitAssistantTurn { full_text } => {
                    committed_text = Some(full_text);
                }
                StreamAction::AbortStream { reason, .. } => {
                    batcher.flush();
                    drop(tx);
                    if cancel.is_cancelled() {
                        return Err(cancelled_error());
                    }
                    return Err(AppError::coded("LLM_BAD_RESPONSE", reason));
                }
                StreamAction::EmitChunk(chunk) => batcher.push(&chunk),
            }
        }
        batcher.flush();
        drop(tx);
        committed_text.ok_or_else(|| {
            AppError::coded(
                "LLM_BAD_RESPONSE",
                "AI 教练没有返回可用的英文回复，请稍后重试",
            )
        })
    };

    let (producer_res, sentences) = tokio::join!(producer_fut, consumer_fut);
    let full_text = producer_res?;
    Ok(PipelineOutcome {
        full_text,
        sentences,
    })
}

async fn dispatch_actions(
    actions: Vec<StreamAction>,
    tx: &mpsc::Sender<(u32, String)>,
    cancel: &CancellationToken,
    batcher: &mut ChunkBatcher<'_>,
) -> AppResult<()> {
    for action in actions {
        match action {
            StreamAction::EmitChunk(chunk) => batcher.push(&chunk),
            StreamAction::EnqueueTts { seq, text } => {
                // Flush buffered text before a sentence boundary so ordering is
                // preserved: partial chunks arrive before the sentence event.
                batcher.flush();
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(cancelled_error()),
                    sent = tx.send((seq, text)) => {
                        if sent.is_err() {
                            return Err(cancelled_error());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

async fn drive_sse_producer(
    machine: &mut SpeakingStreamState,
    tx: &mpsc::Sender<(u32, String)>,
    llm: &ValidatedLlmConfig,
    response: reqwest::Response,
    started: Instant,
    cancel: &CancellationToken,
    batcher: &mut ChunkBatcher<'_>,
) -> AppResult<()> {
    let mut line_buffer = SseLineBuffer::default();
    let mut raw_body = String::new();
    let mut stream = response.bytes_stream();
    let mut done = false;
    let mut flush_timer = tokio::time::interval(CHUNK_FLUSH_INTERVAL);
    flush_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    flush_timer.tick().await;

    loop {
        let next_item = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(cancelled_error()),
            _ = flush_timer.tick() => {
                batcher.flush();
                continue;
            }
            next = stream.next() => next,
        };
        let Some(item) = next_item else {
            break;
        };
        let chunk = match item {
            Ok(chunk) => chunk,
            Err(err) => {
                let elapsed_ms = started.elapsed().as_millis();
                if err.is_timeout() {
                    log::warn!(
                        "口语 AI 流式响应超时：model={} elapsed_ms={elapsed_ms}",
                        llm.model
                    );
                    return Err(llm_timeout_error());
                }
                return Err(AppError::coded(
                    "LLM_REQUEST_FAILED",
                    format!(
                        "读取 AI 流式响应失败（model={}）：{}",
                        llm.model,
                        mask_secret(&reqwest_error_summary(&err), &llm.api_key)
                    ),
                ));
            }
        };

        if raw_body.len() < MAX_COLLECTED_RAW_BODY_BYTES {
            raw_body.push_str(&String::from_utf8_lossy(&chunk));
        }

        for line in line_buffer.feed(&chunk) {
            match parse_sse_data_line(&line) {
                SseLine::Done => {
                    done = true;
                    break;
                }
                SseLine::Delta(delta) => {
                    let actions = machine.step(StreamEvent::Delta(delta));
                    dispatch_actions(actions, tx, cancel, batcher).await?;
                }
                SseLine::Ignore => {}
            }
        }
        batcher.maybe_flush();
        if done {
            break;
        }
    }

    if !done {
        if let Some(line) = line_buffer.finish() {
            if let SseLine::Delta(delta) = parse_sse_data_line(&line) {
                let actions = machine.step(StreamEvent::Delta(delta));
                dispatch_actions(actions, tx, cancel, batcher).await?;
            }
        }
    }
    batcher.flush();

    // Tolerant fallback: SSE content type but plain chat-completions JSON body.
    if machine.full_text().trim().is_empty() {
        if let Some(content) = extract_json_reply(&raw_body).filter(|t| !t.trim().is_empty()) {
            let actions = machine.step(StreamEvent::Delta(content));
            dispatch_actions(actions, tx, cancel, batcher).await?;
            batcher.flush();
        }
    }

    Ok(())
}

async fn drive_json_producer(
    machine: &mut SpeakingStreamState,
    tx: &mpsc::Sender<(u32, String)>,
    llm: &ValidatedLlmConfig,
    response: reqwest::Response,
    started: Instant,
    cancel: &CancellationToken,
    batcher: &mut ChunkBatcher<'_>,
) -> AppResult<()> {
    let body = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(cancelled_error()),
        res = response.text() => res,
    }
    .map_err(|err| {
        let elapsed_ms = started.elapsed().as_millis();
        if err.is_timeout() {
            log::warn!(
                "读取口语 AI 响应超时：model={} elapsed_ms={elapsed_ms}",
                llm.model
            );
            return llm_timeout_error();
        }
        AppError::coded(
            "LLM_REQUEST_FAILED",
            format!(
                "读取 AI 响应失败（model={}）：{}",
                llm.model,
                mask_secret(&reqwest_error_summary(&err), &llm.api_key)
            ),
        )
    })?;

    match extract_json_reply(&body) {
        Some(content) if !content.trim().is_empty() => {
            let actions = machine.step(StreamEvent::Delta(content));
            dispatch_actions(actions, tx, cancel, batcher).await?;
        }
        _ => {
            for line in body.lines() {
                match parse_sse_data_line(line) {
                    SseLine::Done => break,
                    SseLine::Delta(delta) => {
                        let actions = machine.step(StreamEvent::Delta(delta));
                        dispatch_actions(actions, tx, cancel, batcher).await?;
                    }
                    SseLine::Ignore => {}
                }
            }
        }
    }
    batcher.flush();
    Ok(())
}
