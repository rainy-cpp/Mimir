//! Compatibility facade re-exporting pure algorithms from `mimir-core` plus
//! the thin disk-backed `file_parser` and `local_gec` bridge.

pub mod file_parser;
pub mod local_gec;

pub use mimir_core::{
    diff_engine, fsrs_engine, phoneme_diff, pitch_analyzer, speech_metrics, subtitle_parser,
};

pub use diff_engine::{evaluate_dictation, DiffResult, DiffToken, TokenStatus};
pub use file_parser::{count_words, parse_essay_file};
pub use fsrs_engine::{
    forgetting_curve, init_difficulty, init_stability, next_difficulty, next_forget_stability,
    next_interval, next_recall_stability, replay_review_logs, review, FsrsCard, FsrsError,
    FsrsRating, FsrsState, ReviewLogEvent, AGAIN_DELAY_MS, DAY_MS, DEFAULT_WEIGHTS, HARD_DELAY_MS,
    MAX_DIFFICULTY, MAX_INTERVAL_DAYS, MAX_STABILITY, MINUTE_MS, MIN_DIFFICULTY, MIN_STABILITY,
};
pub use local_gec::{
    char_span_to_utf16, check_local_gec_text, check_with, warm_up_local_gec, GecIssue,
    HarperGecProvider, LocalGecProvider, LocalGecResult, OnnxGecProvider,
};
pub use subtitle_parser::{parse_srt, ParseError, RawSegment};
