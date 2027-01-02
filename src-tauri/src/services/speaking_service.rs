//! Compatibility facade re-exporting [`crate::features::speaking`].

pub use crate::features::speaking::{
    add_speaking_mistake, add_speaking_mistake_to_db, build_chat_messages, build_history_messages,
    conversation_system_prompt, evaluate_pronunciation, send_free_talk_stream,
    send_free_talk_stream_with_sink, transcribe_audio, SpeakingStreamState, StreamAction,
    StreamEvent, MAX_AUDIO_BYTES,
};
