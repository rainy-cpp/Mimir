//! Shared data-transfer objects that cross the IPC boundary.
//!
//! All structs use `camelCase` on the wire to align with `src/types/*.ts`.
//! See docs/02_DATA_CONTRACTS.md and docs/06_IMPLEMENTATION_CONTRACTS.md.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Listening / material / learning overview (docs/06_IMPLEMENTATION_CONTRACTS.md)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentenceSegment {
    pub id: String,
    pub material_id: String,
    pub seq_index: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialSummary {
    pub id: String,
    pub title: String,
    pub module_type: String,
    pub audio_path: String,
    pub total_sentences: i64,
    pub duration_ms: i64,
    pub created_at: i64,
    pub practiced_sentences: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentenceProgress {
    pub seq_index: i64,
    pub attempts: i64,
    pub best_accuracy: f64,
    pub last_accuracy: f64,
    pub last_attempt_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningOverview {
    pub due_count: i64,
    pub total_cards: i64,
    pub total_materials: i64,
    pub total_sentences: i64,
    pub practiced_sentences: i64,
    pub today_dictations: i64,
    pub today_reviews: i64,
    pub streak_days: i64,
    pub average_accuracy: f64,
}

fn default_review_item_type() -> String {
    "word".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCardDTO {
    pub card_id: String,
    pub word: String,
    pub error_type: String,
    #[serde(default = "default_review_item_type")]
    pub item_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<i64>,
    pub due_at: i64,
    #[serde(default)]
    pub reps: i64,
    #[serde(default)]
    pub state: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YoudaoConfig {
    #[serde(default)]
    pub app_key: String,
    #[serde(default)]
    pub app_secret: String,
}

// ---------------------------------------------------------------------------
// TTS / voice profiles (docs/05_TTS_PLUGIN_DESIGN.md)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TtsProviderType {
    #[serde(rename = "edge")]
    Edge,
    #[serde(rename = "openai_api")]
    OpenAiApi,
    #[serde(rename = "local_onnx")]
    LocalOnnx,
    #[serde(rename = "system")]
    System,
}

impl TtsProviderType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edge => "edge",
            Self::OpenAiApi => "openai_api",
            Self::LocalOnnx => "local_onnx",
            Self::System => "system",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "edge" => Ok(Self::Edge),
            "openai_api" => Ok(Self::OpenAiApi),
            "local_onnx" => Ok(Self::LocalOnnx),
            "system" => Ok(Self::System),
            other => Err(format!(
                "TTS_PROVIDER_INVALID: 不支持的语音引擎类型 `{other}`"
            )),
        }
    }
}

impl std::fmt::Display for TtsProviderType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AccentType {
    #[serde(rename = "en-GB")]
    EnGb,
    #[serde(rename = "en-AU")]
    EnAu,
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "en-IN")]
    EnIn,
    #[serde(rename = "other")]
    Other,
}

impl AccentType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EnGb => "en-GB",
            Self::EnAu => "en-AU",
            Self::EnUs => "en-US",
            Self::EnIn => "en-IN",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "en-GB" => Ok(Self::EnGb),
            "en-AU" => Ok(Self::EnAu),
            "en-US" => Ok(Self::EnUs),
            "en-IN" => Ok(Self::EnIn),
            "other" => Ok(Self::Other),
            other => Err(format!("TTS_ACCENT_INVALID: 不支持的 accents 值 `{other}`")),
        }
    }
}

impl std::fmt::Display for AccentType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceProfile {
    pub id: String,
    pub name: String,
    pub provider_type: TtsProviderType,
    pub accent: AccentType,
    pub config_json: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SynthesizeResult {
    pub audio_local_path: String,
    pub from_cache: bool,
}

// ---------------------------------------------------------------------------
// Sync snapshot rows (used by LAN Sync). `audio_path` is device-local; optional
// asset files (.md / .mp3) are streamed separately by sha256.
// ---------------------------------------------------------------------------

pub use mimir_core::sync_merge::{
    SyncAnalyzedSentence, SyncDictationLog, SyncFsrsCard, SyncMaterial, SyncReadingAnnotation,
    SyncReviewLog, SyncScratchpadNote, SyncSentence, SyncSnapshot, SyncVocabPassage,
    SyncVocabPassageTarget, SyncVocabWord,
};

// ---------------------------------------------------------------------------
// Writing & AI Coach (v1.3, docs 06_ai.md §2.2)
// ---------------------------------------------------------------------------

/// Local grammar/spelling checker issue. Character indices are UTF-16 offsets
/// so the Vue layer can highlight the exact span without re-encoding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GecIssue {
    pub start_char: usize,
    pub end_char: usize,
    pub original_text: String,
    pub issue_type: String,
    pub message: String,
    #[serde(default)]
    pub suggestions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalGecResult {
    pub engine_name: String,
    pub word_count: usize,
    #[serde(default)]
    pub issues: Vec<GecIssue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingMaterial {
    pub id: String,
    pub mode: String,
    #[serde(default = "default_writing_topic")]
    pub topic: String,
    #[serde(default = "default_writing_difficulty")]
    pub difficulty: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example_en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern_hint: Option<String>,
    pub prompt_cn: String,
    #[serde(default)]
    pub key_vocab: Vec<String>,
    pub reference_en: String,
}

fn default_writing_topic() -> String {
    "general".to_string()
}

fn default_writing_difficulty() -> i64 {
    1
}

// Paper-grading JSON uses snake_case keys to match the LLM prompt in
// docs 06_ai.md §3.4 and `src/types/writing.ts` exactly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimensionScore {
    pub band: f64,
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentenceRevision {
    pub original: String,
    pub revised: String,
    pub error_type: String,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RecurringWeaknesses {
    #[serde(default)]
    pub words: Vec<String>,
    #[serde(default)]
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EssayScores {
    pub tr_ta: DimensionScore,
    pub cc: DimensionScore,
    pub lr: DimensionScore,
    pub gra: DimensionScore,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EssayAiFeedback {
    pub overall_band: f64,
    pub scores: EssayScores,
    #[serde(default)]
    pub sentence_revisions: Vec<SentenceRevision>,
    #[serde(default)]
    pub recurring_weaknesses: RecurringWeaknesses,
    #[serde(default)]
    pub polished_essay: String,
    #[serde(default)]
    pub actionable_advice: String,
}

/// Optional structured feedback for a single imitation / topic-drill sentence.
/// The shape is documented in `docs/06_ai.md` §9 and `src/types/writing.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentenceUpgrade {
    pub original: String,
    pub better: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentenceAiFeedback {
    #[serde(default)]
    pub band: f64,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub revised: String,
    #[serde(default)]
    pub strengths: Vec<String>,
    #[serde(default)]
    pub improvements: Vec<String>,
    #[serde(default)]
    pub upgrades: Vec<SentenceUpgrade>,
    #[serde(default)]
    pub pattern_tip: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfile {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    pub model_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub essay_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence_prompt: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LlmUsageStats {
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub uncached_input_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub elapsed_ms: u64,
    pub tokens_per_sec: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoachHistoryTurn {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CoachQueryRequest {
    pub input: String,
    #[serde(default)]
    pub days_window: Option<u32>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub memory_context: Option<String>,
    #[serde(default)]
    pub history: Vec<CoachHistoryTurn>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub include_snapshot: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoachQueryResponse {
    /// `slash_command` | `chat`
    pub command_type: String,
    pub markdown_reply: String,
    pub snapshot_used: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<LlmUsageStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
}

/// Persistence-facing record for `writing_submissions` (snake_case mirrors the
/// SQLite columns and is used only inside the backend / repository layer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WritingSubmissionRecord {
    pub id: String,
    pub submission_type: String,
    pub material_id: Option<String>,
    pub title: Option<String>,
    pub source_file_name: Option<String>,
    pub content: String,
    pub word_count: i64,
    pub local_gec_json: Option<String>,
    pub ai_feedback_json: Option<String>,
    pub overall_band: Option<f64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWritingWeakness {
    pub category: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritingWeaknessRecord {
    pub id: String,
    pub submission_id: String,
    pub category: String,
    pub label: String,
    pub created_at: i64,
}

/// One sentence step of an AI-generated guided short letter (`guided_letter`,
/// v1.4.0). Fields are camelCase over IPC to match `src/types/writing.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuidedSentence {
    pub id: String,
    pub prompt_cn: String,
    /// Single hint (v1.4.1): 5–6 English key words/phrases only. Hints must
    /// not contain sentence patterns or full sentences before submission.
    #[serde(default)]
    pub key_vocab: Vec<String>,
    /// Reference answer shown only after the user submits this sentence.
    pub reference_en: String,
}

/// AI-generated guided small-letter task (v1.4.0 MVP: letter writing).
/// Not persisted in SQLite; the frontend keeps the generated task and draft in
/// `localStorage` so the exercise can be resumed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuidedLetter {
    pub id: String,
    /// `letter` for now; leaves room for other guided small-essay types later.
    pub guide_type: String,
    /// `invitation` | `thanks` | `advice` | `application` | `apology` | `other`
    pub letter_type: String,
    pub topic: String,
    pub title: String,
    pub salutation: String,
    pub closing: String,
    pub signature: String,
    pub sentences: Vec<GuidedSentence>,
    pub reference_letter: String,
    #[serde(default)]
    pub tips: Vec<String>,
}

// ---------------------------------------------------------------------------
// Speaking & pronunciation (docs/07.md, v1.5.0)
// ---------------------------------------------------------------------------

// Speaking & pronunciation pure types live in `mimir-core` and are re-exported
// here so existing IPC signatures remain 100% compatible.
pub use mimir_core::{PhonemeDiffToken, PhonemeStatus, SpeechMetrics};

/// Offline ASR transcript + acoustic metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsrResult {
    pub transcript: String,
    pub metrics: SpeechMetrics,
}

/// Offline pronunciation evaluation report (phoneme diff + YIN pitch curve).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PronunciationReport {
    pub target_text: String,
    pub score: f32,
    pub tokens: Vec<PhonemeDiffToken>,
    pub error_tags: Vec<String>,
    /// Normalised YIN fundamental-frequency contour (0.0–1.0), ≤120 points.
    pub user_pitch_curve: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_pitch_curve: Option<Vec<f32>>,
    /// Recognised English text (ASR evidence), added for transparency in UI.
    #[serde(default)]
    pub recognized_text: String,
    #[serde(default)]
    pub expected_ipa: String,
    #[serde(default)]
    pub actual_ipa: String,
}

/// External model slot state surfaced to the model manager page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelStatus {
    pub id: String,
    pub category: String,
    pub display_name: String,
    pub is_installed: bool,
    pub is_loaded_in_memory: bool,
    pub size_mb: f64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub missing_files: Vec<String>,
    #[serde(default)]
    pub installed_at: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
}

/// A speaking practice session (free talk or IELTS mock exam).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingSession {
    pub id: String,
    /// `free_talk` | `ielts_part1` | `ielts_part2` | `ielts_part3`
    pub mode: String,
    /// `friend` | `examiner` | `grammar_partner`
    pub role_preset: String,
    pub topic: Option<String>,
    pub avg_wpm: Option<f64>,
    pub ai_review_json: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub turn_count: u32,
}

/// One utterance (user or assistant) inside a speaking session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingTurn {
    pub id: String,
    pub session_id: String,
    /// `user` | `assistant`
    pub speaker: String,
    pub transcript: String,
    pub audio_path: Option<String>,
    pub metrics: Option<SpeechMetrics>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingSessionDetail {
    pub session: SpeakingSession,
    pub turns: Vec<SpeakingTurn>,
}

/// Event payload for `speaking://sentence_ready`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingSentencePayload {
    pub session_id: String,
    pub seq: u32,
    pub text: String,
    pub audio_local_path: String,
}

/// Response of `send_free_talk_stream` after the full stream has ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingStreamReply {
    pub session_id: String,
    pub assistant_text: String,
    pub sentences: Vec<SpeakingSentencePayload>,
}

/// Progress event payload for `speaking://model_download_progress`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakingModelProgress {
    pub model_id: String,
    /// `downloading` | `extracting` | `importing` | `done` | `error`
    pub phase: String,
    /// 0.0–1.0 where known.
    pub progress: f64,
    pub message: String,
    /// Cancellation task id (also used as the request correlation id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// Session correlation id so concurrent progress streams never cross-talk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

// ---------------------------------------------------------------------------
// Study activity heatmap (v1.6.0)
// ---------------------------------------------------------------------------

/// One local calendar day of aggregated learning activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyActivityDay {
    /// Local calendar date, `YYYY-MM-DD`.
    pub date: String,
    /// Sum of the five breakdown counts.
    pub count: i64,
    pub dictation: i64,
    pub review: i64,
    pub writing: i64,
    pub speaking: i64,
    pub pronunciation: i64,
    /// `true` when this date was protected by user vacation/pause mode.
    #[serde(default)]
    pub is_vacation: bool,
}

/// GitHub-style learning-intensity heatmap: a zero-filled series of Monday-first
/// week columns ending on the local calendar day containing `now_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyHeatmap {
    /// Actual number of returned week columns (53 by default, clamped to 1..=53).
    /// The last column may be partial: it ends today rather than on Sunday.
    pub weeks: u32,
    /// Monday starting the first returned week, `YYYY-MM-DD`.
    pub start_date: String,
    /// Local today, `YYYY-MM-DD` (inclusive end of the series).
    pub end_date: String,
    pub total_activities: i64,
    pub active_days: i64,
    pub current_streak: i64,
    pub longest_streak: i64,
    pub max_day_count: i64,
    /// Ascending, exactly one entry per calendar day `start_date..=end_date`,
    /// zero-filled for days without activity.
    pub days: Vec<StudyActivityDay>,
}
