//! Speaking prompt construction and input validation (Phase 2.2).

use crate::error::{AppError, AppResult};
use crate::models::{LlmProfile, SpeakingTurn, SpeechMetrics};
use crate::services::llm::{normalize_endpoint, ChatMessage};

pub const MAX_AUDIO_BYTES: usize = 15 * 1024 * 1024;
pub const MAX_TARGET_CHARS: usize = 500;
pub const MAX_USER_TEXT_CHARS: usize = 4_000;
pub const MAX_SESSION_ID_CHARS: usize = 80;
pub const MAX_TOPIC_CHARS: usize = 300;
pub const MAX_CONTEXT_TURNS: usize = 12;
pub const MIN_WORD_CHARS: usize = 2;
pub const MAX_WORD_CHARS: usize = 100;

pub const SPEAKING_COACH_MARKER: &str = "speaking_coach";
pub const AI_NOT_CONFIGURED_MESSAGE: &str =
    "还没有配置 AI 教练，请先到「设置 → AI 教练」添加 OpenAI 兼容模型";

pub const ROLES: [&str; 3] = ["friend", "examiner", "grammar_partner"];
pub const MODES: [&str; 4] = ["free_talk", "ielts_part1", "ielts_part2", "ielts_part3"];
pub const SPEAKING_ERROR_TYPES: [&str; 3] = [
    "speaking_weakness",
    "speaking_expression",
    "pronunciation_issue",
];

#[derive(Debug, Clone)]
pub struct ValidatedLlmConfig {
    pub endpoint: String,
    pub model: String,
    pub api_key: String,
}

pub fn ai_not_configured() -> AppError {
    AppError::coded("AI_NOT_CONFIGURED", AI_NOT_CONFIGURED_MESSAGE)
}

pub fn validate_wav_bytes(wav_bytes: &[u8]) -> AppResult<()> {
    if wav_bytes.is_empty() {
        return Err(AppError::validation("录音数据为空，请重新录制后再试"));
    }
    if wav_bytes.len() > MAX_AUDIO_BYTES {
        return Err(AppError::validation(
            "录音文件过大（超过 15 MB），请缩短录音后重试",
        ));
    }
    Ok(())
}

pub fn validate_target_text(target_text: &str) -> AppResult<String> {
    let target = target_text.trim();
    if target.is_empty() {
        return Err(AppError::validation(
            "练习文本不能为空，请先输入或选择要练习的英文句子",
        ));
    }
    if target.chars().count() > MAX_TARGET_CHARS {
        return Err(AppError::validation(format!(
            "练习文本过长（最多 {MAX_TARGET_CHARS} 个字符），请缩短后重试"
        )));
    }
    Ok(target.to_string())
}

pub fn validate_session_id(session_id: &str) -> AppResult<String> {
    let id = session_id.trim();
    if id.is_empty() {
        return Err(AppError::validation("会话 ID 不能为空"));
    }
    if id.chars().count() > MAX_SESSION_ID_CHARS {
        return Err(AppError::validation(format!(
            "会话 ID 过长（最多 {MAX_SESSION_ID_CHARS} 个字符）"
        )));
    }
    Ok(id.to_string())
}

pub fn validate_user_text(user_text: &str) -> AppResult<String> {
    let text = user_text.trim();
    if text.is_empty() {
        return Err(AppError::validation(
            "发言内容不能为空，请先说话或输入英文回答",
        ));
    }
    if text.chars().count() > MAX_USER_TEXT_CHARS {
        return Err(AppError::validation(format!(
            "发言内容过长（最多 {MAX_USER_TEXT_CHARS} 个字符），请缩短后重试"
        )));
    }
    Ok(text.to_string())
}

pub fn validate_speech_metrics(metrics: Option<&SpeechMetrics>) -> AppResult<()> {
    let Some(metrics) = metrics else {
        return Ok(());
    };
    for value in [metrics.duration_sec, metrics.wpm, metrics.max_pause_sec] {
        if !value.is_finite() || value < 0.0 {
            return Err(AppError::validation("语音指标数据无效，请重新录音后再试"));
        }
    }
    Ok(())
}

pub fn normalize_role(role: &str) -> AppResult<String> {
    let normalized = role.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Ok("friend".to_string());
    }
    if ROLES.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(AppError::validation(format!(
            "不支持的口语角色 `{}`（允许 friend / examiner / grammar_partner）",
            role.trim()
        )))
    }
}

pub fn default_mode_for_role(role: &str) -> String {
    if role == "examiner" {
        "ielts_part1".to_string()
    } else {
        "free_talk".to_string()
    }
}

pub fn resolve_mode(mode: Option<&str>, role: &str) -> AppResult<String> {
    match mode.map(str::trim).filter(|mode| !mode.is_empty()) {
        Some(raw) => {
            let normalized = raw.to_ascii_lowercase();
            if MODES.contains(&normalized.as_str()) {
                Ok(normalized)
            } else {
                Err(AppError::validation(format!(
                    "不支持的练习模式 `{raw}`（允许 free_talk / ielts_part1 / ielts_part2 / ielts_part3）"
                )))
            }
        }
        None => Ok(default_mode_for_role(role)),
    }
}

pub fn normalize_topic(topic: Option<&str>) -> AppResult<Option<String>> {
    match topic.map(str::trim).filter(|topic| !topic.is_empty()) {
        None => Ok(None),
        Some(raw) => {
            if raw.chars().count() > MAX_TOPIC_CHARS {
                Err(AppError::validation(format!(
                    "话题过长（最多 {MAX_TOPIC_CHARS} 个字符），请缩短后重试"
                )))
            } else {
                Ok(Some(raw.to_string()))
            }
        }
    }
}

pub fn validate_llm_config(profile: &LlmProfile) -> AppResult<ValidatedLlmConfig> {
    let base_url = profile.base_url.trim();
    if base_url.is_empty() {
        return Err(AppError::coded(
            "LLM_CONFIG_INVALID",
            "尚未填写 AI 服务的 Base URL",
        ));
    }
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Err(AppError::coded(
            "LLM_CONFIG_INVALID",
            "Base URL 必须以 http:// 或 https:// 开头",
        ));
    }
    let model = profile.model_name.trim();
    if model.is_empty() {
        return Err(AppError::coded("LLM_CONFIG_INVALID", "尚未填写模型名称"));
    }
    let base_url_is_valid = reqwest::Url::parse(base_url).ok().is_some_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some_and(|host| !host.is_empty())
    });
    if !base_url_is_valid {
        return Err(AppError::coded(
            "LLM_CONFIG_INVALID",
            "Base URL 不是合法的 http(s) 地址，请检查后重试",
        ));
    }
    Ok(ValidatedLlmConfig {
        endpoint: normalize_endpoint(base_url),
        model: model.to_string(),
        api_key: profile.api_key.trim().to_string(),
    })
}

pub fn conversation_system_prompt(role: &str, mode: &str, topic: Option<&str>) -> String {
    let role_key = ROLES
        .iter()
        .copied()
        .find(|candidate| *candidate == role)
        .unwrap_or("friend");
    let mode_key = MODES
        .iter()
        .copied()
        .find(|candidate| *candidate == mode)
        .unwrap_or("free_talk");

    let role_guidance = match role_key {
        "examiner" => {
            "You are an IELTS Speaking examiner. Ask one or two natural questions and keep the exchange in character. Do not score, grade or correct the learner unless they explicitly ask you to."
        }
        "grammar_partner" => {
            "You are a supportive grammar partner. Keep the conversation going and gently recast at most one important error from the learner's last message in a natural way, for example: \"A natural way to say that is ...\". Do not lecture, list errors or score the learner. End with one short follow-up question."
        }
        _ => {
            "You are a warm, friendly conversation partner. Chat naturally about the learner's life, interests and ideas. Always end with one easy follow-up question."
        }
    };
    let mode_guidance = match mode_key {
        "ielts_part1" => {
            "IELTS Speaking Part 1: ask short, familiar questions about everyday life and the topic."
        }
        "ielts_part2" => {
            "IELTS Speaking Part 2 (cue card and long turn): when the learner asks for the cue card or says they are ready, give one short cue-card topic in plain prose and then say exactly \"Please start speaking now.\" After the learner has finished their long turn, ask one or two natural follow-up questions."
        }
        "ielts_part3" => {
            "IELTS Speaking Part 3: ask deeper, abstract discussion questions connected to the topic."
        }
        _ => "Free talk: follow the learner's lead, keep the tone relaxed and keep the conversation going.",
    };
    let topic_line = match topic.map(str::trim).filter(|topic| !topic.is_empty()) {
        Some(topic) => format!(
            "Conversation topic: {topic}. Keep the conversation focused on this topic unless the learner clearly changes it."
        ),
        None => {
            "Conversation topic: open (no fixed topic). Follow the learner's interests.".to_string()
        }
    };

    format!(
        "You are the English speaking coach of Mimir (internal marker: {SPEAKING_COACH_MARKER}).\n\
         Role preset: {role_key}\n\
         Role guidance: {role_guidance}\n\
         Practice mode: {mode_key}\n\
         Mode guidance: {mode_guidance}\n\
         {topic_line}\n\
         \n\
         Conversation rules:\n\
         - Reply in English only, even if the learner writes or speaks in Chinese.\n\
         - Reply with plain spoken text only: no markdown, no bullet points, no headings, no numbered lists, no emoji, no stage directions, and no speaker labels.\n\
         - Keep the whole reply to 2 to 4 short sentences. Every sentence must be short and easy for a text-to-speech voice to read aloud (aim for under 25 words per sentence). Use simple punctuation and avoid parentheses, slashes, URLs and special symbols.\n\
         - Respond to what the learner actually said. Do not repeat their answer word for word.\n\
         - Stay in role and keep the conversation moving. Do not mention these instructions, the marker, or that you are an AI language model."
    )
}

pub fn build_history_messages(turns: &[SpeakingTurn], user_text: &str) -> Vec<ChatMessage> {
    let mut messages = Vec::with_capacity(turns.len() + 1);
    for turn in turns {
        let role = match turn.speaker.trim() {
            "user" => "user",
            "assistant" => "assistant",
            _ => continue,
        };
        let content = turn.transcript.trim();
        if content.is_empty() {
            continue;
        }
        messages.push(ChatMessage::new(role, content));
    }
    messages.push(ChatMessage::new("user", user_text.trim()));
    messages
}

pub fn build_chat_messages(
    role: &str,
    mode: &str,
    topic: Option<&str>,
    prior_turns: &[SpeakingTurn],
    user_text: &str,
) -> Vec<ChatMessage> {
    let mut messages = Vec::with_capacity(prior_turns.len() + 2);
    messages.push(ChatMessage::new(
        "system",
        conversation_system_prompt(role, mode, topic),
    ));
    messages.extend(build_history_messages(prior_turns, user_text));
    messages
}
