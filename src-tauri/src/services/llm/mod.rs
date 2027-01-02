//! OpenAI-compatible LLM service layer (v1.3 writing training + AI coach).
//!
//! - [`client`]: HTTP chat-completions call, endpoint normalisation, JSON
//!   cleaning and tolerant parsing into the writing feedback DTOs.
//! - [`prompts`]: built-in prompts and message builders for essay grading,
//!   single-sentence coaching, topic drills and the AI study coach.

pub mod client;
pub mod prompts;
pub mod stream;

pub use client::{
    chat_completion, chat_completion_with_usage, clean_json_array, clean_json_value,
    normalize_endpoint, parse_essay_feedback, parse_sentence_feedback, ChatCompletionOutput,
    ChatMessage,
};
pub use prompts::{
    build_coach_messages, build_coach_messages_with_options, build_drill_messages,
    build_essay_messages, build_guided_letter_messages, build_sentence_messages,
    effective_essay_prompt, effective_sentence_prompt, DEFAULT_COACH_SYSTEM_PROMPT,
    DEFAULT_DRILL_SYSTEM_PROMPT, DEFAULT_ESSAY_PROMPT, DEFAULT_GUIDED_LETTER_SYSTEM_PROMPT,
    DEFAULT_SENTENCE_PROMPT,
};
pub use stream::{extract_sse_delta, SentenceSplitter};
