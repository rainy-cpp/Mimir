//! Vertical feature slice for Speaking & Pronunciation (Phase 2.2).

pub mod pipeline;
pub mod prompts;
pub mod pron;
pub mod session;
pub mod state_machine;

pub use prompts::{
    build_chat_messages, build_history_messages, conversation_system_prompt, MAX_AUDIO_BYTES,
};
pub use session::{
    add_speaking_mistake, add_speaking_mistake_to_db, evaluate_pronunciation,
    send_free_talk_stream, send_free_talk_stream_with_sink, transcribe_audio,
};
pub use state_machine::{SpeakingStreamState, StreamAction, StreamEvent};
