//! Pure ADT state machine for speaking SSE streaming (Phase 2.2).
//!
//! Zero async, zero network, zero DB. Models every stream input as a
//! [`StreamEvent`] and yields explicit side-effect commands ([`StreamAction`])
//! so sentence splitting, empty-reply detection, and mid-stream rollback
//! decisions can be exhaustively unit-tested without mocking HTTP or Tauri.

use serde_json::Value;

use crate::services::llm::client::extract_message_content;
use crate::services::llm::stream::{extract_sse_delta, SentenceSplitter};

/// Input event fed into [`SpeakingStreamState::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Delta(String),
    EndOfStream,
    Cancelled,
    TransportError(String),
}

/// Side-effect action emitted by the pure state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamAction {
    EmitChunk(String),
    EnqueueTts {
        seq: u32,
        text: String,
    },
    CommitAssistantTurn {
        full_text: String,
    },
    AbortStream {
        reason: String,
        rollback_assistant: bool,
    },
}

/// Pure deterministic state machine for one assistant reply stream.
#[derive(Debug, Default)]
pub struct SpeakingStreamState {
    splitter: SentenceSplitter,
    full_text: String,
    next_seq: u32,
    terminal: bool,
}

impl SpeakingStreamState {
    pub fn new() -> Self {
        Self {
            splitter: SentenceSplitter::new(),
            full_text: String::new(),
            next_seq: 1,
            terminal: false,
        }
    }

    pub fn full_text(&self) -> &str {
        &self.full_text
    }

    pub fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// Advance the state machine by one [`StreamEvent`] and return the ordered
    /// list of [`StreamAction`]s for the outer async pipeline to execute.
    pub fn step(&mut self, event: StreamEvent) -> Vec<StreamAction> {
        if self.terminal {
            return Vec::new();
        }
        match event {
            StreamEvent::Delta(delta) => {
                if delta.is_empty() {
                    return Vec::new();
                }
                self.full_text.push_str(&delta);
                let mut actions = vec![StreamAction::EmitChunk(delta.clone())];
                for raw in self.splitter.push(&delta) {
                    let text = raw.trim().to_string();
                    if !text.is_empty() {
                        let seq = self.next_seq;
                        self.next_seq = self.next_seq.saturating_add(1);
                        actions.push(StreamAction::EnqueueTts { seq, text });
                    }
                }
                actions
            }
            StreamEvent::EndOfStream => {
                self.terminal = true;
                let mut actions = Vec::new();
                if let Some(tail) = self.splitter.flush() {
                    let text = tail.trim().to_string();
                    if !text.is_empty() {
                        let seq = self.next_seq;
                        self.next_seq = self.next_seq.saturating_add(1);
                        actions.push(StreamAction::EnqueueTts { seq, text });
                    }
                }
                let trimmed = self.full_text.trim().to_string();
                if trimmed.is_empty() {
                    actions.push(StreamAction::AbortStream {
                        reason: "AI 教练没有返回可用的英文回复，请稍后重试".to_string(),
                        rollback_assistant: true,
                    });
                } else {
                    actions.push(StreamAction::CommitAssistantTurn { full_text: trimmed });
                }
                actions
            }
            StreamEvent::Cancelled => {
                self.terminal = true;
                vec![StreamAction::AbortStream {
                    reason: "口语对话流已被用户取消".to_string(),
                    rollback_assistant: true,
                }]
            }
            StreamEvent::TransportError(reason) => {
                self.terminal = true;
                vec![StreamAction::AbortStream {
                    reason,
                    rollback_assistant: true,
                }]
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SSE & JSON line parsing (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseLine {
    Done,
    Delta(String),
    Ignore,
}

#[derive(Debug, Default)]
pub struct SseLineBuffer {
    pending: Vec<u8>,
}

impl SseLineBuffer {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(position) = self.pending.iter().position(|byte| *byte == b'\n') {
            let raw: Vec<u8> = self.pending.drain(..=position).collect();
            let text = String::from_utf8_lossy(&raw);
            lines.push(text.trim_end_matches(['\r', '\n']).to_string());
        }
        lines
    }

    pub fn finish(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            return None;
        }
        let raw = std::mem::take(&mut self.pending);
        let text = String::from_utf8_lossy(&raw);
        let line = text.trim_end_matches(['\r', '\n']).to_string();
        if line.is_empty() {
            None
        } else {
            Some(line)
        }
    }
}

pub fn parse_sse_data_line(line: &str) -> SseLine {
    let trimmed = line.trim_start().trim_start_matches('\u{feff}');
    let Some(rest) = trimmed.strip_prefix("data:") else {
        return SseLine::Ignore;
    };
    let payload = rest.trim();
    if payload.is_empty() {
        return SseLine::Ignore;
    }
    if payload == "[DONE]" {
        return SseLine::Done;
    }
    if let Some(delta) = extract_sse_delta(payload) {
        if !delta.is_empty() {
            return SseLine::Delta(delta);
        }
    }
    if let Ok(value) = serde_json::from_str::<Value>(payload) {
        if let Some(content) = extract_message_content(&value) {
            if !content.is_empty() {
                return SseLine::Delta(content);
            }
        }
    }
    SseLine::Ignore
}

pub fn extract_json_reply(body: &str) -> Option<String> {
    let trimmed = body.trim().trim_start_matches('\u{feff}');
    let value: Value = serde_json::from_str(trimmed).ok()?;
    extract_message_content(&value)
}
