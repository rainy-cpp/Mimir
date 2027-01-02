//! Pure iterator-chain learning analytics and compact AI Copilot profile
//! snapshot builder (Phase 3.8).
//!
//! Produces the four core diagnostic datasets and compresses them into a
//! 600–1000 token `LearnerProfileSnapshot` JSON payload for AI Copilot.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Input sample for objective question performance (listening / reading / mock).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionStatInput {
    pub module: String,
    pub question_type: String,
    pub is_correct: bool,
    pub elapsed_sec: f64,
}

/// Input sample for strict mock exam band trend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrictMockInput {
    pub session_id: String,
    pub title: String,
    pub started_at_ms: i64,
    pub estimated_band: f64,
}

/// Input sample for repeated word lookup / telemetry events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordLookupInput {
    pub word: String,
    pub created_at_ms: i64,
}

/// 1. Question-type weakness radar/ranking entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionTypeWeakness {
    pub question_type: String,
    pub total: usize,
    pub wrong: usize,
    pub accuracy_percent: f64,
    pub avg_elapsed_sec: f64,
}

/// 2. Speed vs. Accuracy quadrant point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedAccuracyPoint {
    pub label: String,
    pub module: String,
    pub avg_elapsed_sec: f64,
    pub accuracy_percent: f64,
    pub sample_count: usize,
}

/// 3. High-frequency repeated lookup ("stubborn word") entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StubbornWordStat {
    pub word: String,
    pub lookup_count: usize,
    pub last_seen_ms: i64,
}

/// 4. Strict mock exam band trajectory point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockBandPoint {
    pub session_id: String,
    pub title: String,
    pub started_at_ms: i64,
    pub estimated_band: f64,
}

/// Complete four-chart analytics dashboard payload.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningDiagnostics {
    pub weakness_radar: Vec<QuestionTypeWeakness>,
    pub speed_accuracy_quadrant: Vec<SpeedAccuracyPoint>,
    pub stubborn_words: Vec<StubbornWordStat>,
    pub strict_mock_trend: Vec<MockBandPoint>,
}

/// Compact 600–1000 token learner profile snapshot fed into AI Copilot.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnerProfileSnapshot {
    pub window_days: u32,
    pub due_review_count: i64,
    pub top_weak_question_types: Vec<QuestionTypeWeakness>,
    pub top_stubborn_words: Vec<StubbornWordStat>,
    pub recent_strict_mock_bands: Vec<MockBandPoint>,
    pub top_ai_topics: Vec<String>,
}

fn round1(value: f64) -> f64 {
    if value.is_finite() {
        (value * 10.0).round() / 10.0
    } else {
        0.0
    }
}

/// Build the four core diagnostic charts purely via iterator chains.
pub fn compute_learning_diagnostics(
    questions: &[QuestionStatInput],
    lookups: &[WordLookupInput],
    strict_mocks: &[StrictMockInput],
) -> LearningDiagnostics {
    // 1. Weakness radar grouped by question_type
    let mut by_qtype: BTreeMap<String, (usize, usize, f64)> = BTreeMap::new();
    for q in questions {
        let key = q.question_type.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let entry = by_qtype.entry(key).or_insert((0, 0, 0.0));
        entry.0 += 1;
        if !q.is_correct {
            entry.1 += 1;
        }
        if q.elapsed_sec.is_finite() && q.elapsed_sec >= 0.0 {
            entry.2 += q.elapsed_sec;
        }
    }

    let mut weakness_radar: Vec<QuestionTypeWeakness> = by_qtype
        .into_iter()
        .map(|(question_type, (total, wrong, elapsed_sum))| {
            let correct = total.saturating_sub(wrong);
            let accuracy = if total == 0 {
                0.0
            } else {
                round1(correct as f64 / total as f64 * 100.0)
            };
            let avg_elapsed = if total == 0 {
                0.0
            } else {
                round1(elapsed_sum / total as f64)
            };
            QuestionTypeWeakness {
                question_type,
                total,
                wrong,
                accuracy_percent: accuracy,
                avg_elapsed_sec: avg_elapsed,
            }
        })
        .collect();
    weakness_radar.sort_by(|a, b| {
        a.accuracy_percent
            .total_cmp(&b.accuracy_percent)
            .then_with(|| b.wrong.cmp(&a.wrong))
            .then_with(|| a.question_type.cmp(&b.question_type))
    });

    // 2. Speed vs. Accuracy quadrant grouped by (module, question_type)
    let mut by_mod_qtype: BTreeMap<(String, String), (usize, usize, f64)> = BTreeMap::new();
    for q in questions {
        let module = q.module.trim().to_ascii_lowercase();
        let qtype = q.question_type.trim().to_ascii_lowercase();
        if module.is_empty() || qtype.is_empty() {
            continue;
        }
        let entry = by_mod_qtype.entry((module, qtype)).or_insert((0, 0, 0.0));
        entry.0 += 1;
        if q.is_correct {
            entry.1 += 1;
        }
        if q.elapsed_sec.is_finite() && q.elapsed_sec >= 0.0 {
            entry.2 += q.elapsed_sec;
        }
    }
    let speed_accuracy_quadrant: Vec<SpeedAccuracyPoint> = by_mod_qtype
        .into_iter()
        .map(
            |((module, qtype), (total, correct, elapsed_sum))| SpeedAccuracyPoint {
                label: format!("{module}:{qtype}"),
                module,
                avg_elapsed_sec: round1(elapsed_sum / total.max(1) as f64),
                accuracy_percent: round1(correct as f64 / total.max(1) as f64 * 100.0),
                sample_count: total,
            },
        )
        .collect();

    // 3. Stubborn words (repeated lookups ranked by frequency desc)
    let mut by_word: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    for item in lookups {
        let w = item.word.trim().to_ascii_lowercase();
        if w.is_empty() {
            continue;
        }
        let entry = by_word.entry(w).or_insert((0, i64::MIN));
        entry.0 += 1;
        entry.1 = entry.1.max(item.created_at_ms);
    }
    let mut stubborn_words: Vec<StubbornWordStat> = by_word
        .into_iter()
        .map(|(word, (lookup_count, last_seen_ms))| StubbornWordStat {
            word,
            lookup_count,
            last_seen_ms,
        })
        .collect();
    stubborn_words.sort_by(|a, b| {
        b.lookup_count
            .cmp(&a.lookup_count)
            .then_with(|| b.last_seen_ms.cmp(&a.last_seen_ms))
            .then_with(|| a.word.cmp(&b.word))
    });
    stubborn_words.truncate(30);

    // 4. Strict mock exam trend sorted chronologically
    let mut strict_mock_trend: Vec<MockBandPoint> = strict_mocks
        .iter()
        .filter(|m| m.estimated_band.is_finite())
        .map(|m| MockBandPoint {
            session_id: m.session_id.clone(),
            title: m.title.clone(),
            started_at_ms: m.started_at_ms,
            estimated_band: round1(m.estimated_band),
        })
        .collect();
    strict_mock_trend.sort_by_key(|m| m.started_at_ms);

    LearningDiagnostics {
        weakness_radar,
        speed_accuracy_quadrant,
        stubborn_words,
        strict_mock_trend,
    }
}

/// Compress full diagnostics into a compact 600–1000 token [`LearnerProfileSnapshot`].
pub fn build_learner_profile_snapshot(
    window_days: u32,
    due_review_count: i64,
    diagnostics: &LearningDiagnostics,
    ai_topics: &[String],
) -> LearnerProfileSnapshot {
    let mut topic_counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in ai_topics {
        let key = t.trim().to_string();
        if !key.is_empty() {
            *topic_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut ranked_topics: Vec<(String, usize)> = topic_counts.into_iter().collect();
    ranked_topics.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let recent_start = diagnostics.strict_mock_trend.len().saturating_sub(8);
    LearnerProfileSnapshot {
        window_days,
        due_review_count,
        top_weak_question_types: diagnostics.weakness_radar.iter().take(6).cloned().collect(),
        top_stubborn_words: diagnostics
            .stubborn_words
            .iter()
            .take(10)
            .cloned()
            .collect(),
        recent_strict_mock_bands: diagnostics
            .strict_mock_trend
            .get(recent_start..)
            .unwrap_or(&[])
            .to_vec(),
        top_ai_topics: ranked_topics.into_iter().take(6).map(|(t, _)| t).collect(),
    }
}

/// Serialize a [`LearnerProfileSnapshot`] to compact JSON bounded to `max_chars`
/// (~2500–3500 chars ≈ 600–1000 tokens).
pub fn serialize_compact_profile(snapshot: &LearnerProfileSnapshot, max_chars: usize) -> String {
    let raw = serde_json::to_string(snapshot).unwrap_or_else(|_| "{}".to_string());
    if raw.chars().count() <= max_chars {
        raw
    } else {
        raw.chars().take(max_chars).collect()
    }
}
