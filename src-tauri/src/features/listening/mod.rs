//! Vertical feature slice for Listening 2.0 (Phase 3.2).

pub mod commands;
pub mod raw_audio;
pub mod repo;
pub mod service;

pub use raw_audio::{
    confirm_raw_audio_draft, transcribe_raw_audio_to_draft, RawAudioDraft, RawAudioDraftSegment,
    RawAudioProgress, SegmentTranscriber,
};
pub use repo::IntensiveQueueItem;
pub use service::{
    complete_intensive_item, get_intensive_queue, grade_listening_questions,
    mark_sentence_for_intensive, synthesize_tts_transcript_sentence, CompleteIntensiveResult,
    TtsTranscriptPlaybackResult, REACTION_DELAY_MS,
};
