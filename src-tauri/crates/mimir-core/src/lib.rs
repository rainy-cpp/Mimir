//! Pure functional algorithmic core for Mimir 2.0.
//!
//! Compile-time boundary guarantee:
//! - Zero filesystem I/O
//! - Zero SQLite / database access
//! - Zero Tauri runtime dependency
//! - Zero system clock calls (`now_ms` is always passed as an explicit parameter)

pub mod analytics;
pub mod analytics_models;
pub mod audio_dsp;
pub mod book_md_parser;
pub mod diff_engine;
pub mod exam_grader;
pub mod export_md;
pub mod file_parser;
pub mod fsrs_engine;
pub mod phoneme_diff;
pub mod pitch_analyzer;
pub mod planner_engine;
pub mod sentence_pattern_parser;
pub mod sentence_structure;
pub mod speech_metrics;
pub mod subtitle_parser;
pub mod sync_merge;
pub mod vocab_passage_parser;

pub use diff_engine::{evaluate_dictation, DiffResult, DiffToken, TokenStatus};
pub use file_parser::{
    count_words, extract_wordprocessing_text, parse_docx_bytes, parse_essay_bytes,
    parse_plain_text_bytes, FileParseError, MAX_DOCUMENT_XML_BYTES, MAX_ESSAY_FILE_BYTES,
};
pub use fsrs_engine::{
    forgetting_curve, init_difficulty, init_stability, next_difficulty, next_forget_stability,
    next_interval, next_recall_stability, replay_review_logs, review, FsrsCard, FsrsError,
    FsrsRating, FsrsState, ReviewLogEvent, AGAIN_DELAY_MS, DAY_MS, DEFAULT_WEIGHTS, HARD_DELAY_MS,
    MAX_DIFFICULTY, MAX_INTERVAL_DAYS, MAX_STABILITY, MINUTE_MS, MIN_DIFFICULTY, MIN_STABILITY,
};
pub use phoneme_diff::{
    diff_phonemes, diff_word_phonemes, tokenize_ipa, PhonemeDiffResult, PhonemeDiffToken,
    PhonemeStatus,
};
pub use pitch_analyzer::{extract_pitch_curve, MAX_CURVE_POINTS};
pub use speech_metrics::{
    analyze_speech, compute_speech_metrics, count_fillers, count_words as count_speech_words,
    detect_pause_secs, SpeechMetrics, MIN_PAUSE_SECS, PAUSE_FRAME_SECS, SILENCE_ABS_FLOOR,
    SILENCE_PEAK_RATIO,
};
pub use subtitle_parser::{parse_srt, ParseError, RawSegment};
