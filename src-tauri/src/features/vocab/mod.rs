//! Vertical feature slice for Vocab Notebook & Dual-Mode Study (Context Reading + Anki Dictation).

pub mod commands;
pub mod repo;
pub mod service;

pub use repo::{VocabPassageSummary, VocabPassageTarget, VocabWord};
pub use service::{
    build_dictation_queue, delete_passage, delete_vocab, get_passage_detail,
    get_word_tts_audio_with_cancel, import_vocab_passages, list_passages, list_vocab,
    save_vocab_word, seed_builtin_ielts_vocab_passages, submit_dictation, toggle_target_mastered,
    DictationCard, DictationSource, DictationSubmitResult, ImportPassageItemReport, ImportReport,
    SaveVocabInput, SaveVocabResult, SubmitDictationPayload, VocabPassageDetail,
};
