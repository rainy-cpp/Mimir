//! Pure IELTS objective question grader and band-score estimator (Phase 3.2/3.3/3.6).
//!
//! Shared by Listening (coarse-listening questions), Reading, and Mock Exam.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::book_md_parser::QuestionType;

/// One objective question + user answer submitted for grading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradeSubmissionItem {
    pub question_key: String,
    pub question_type: QuestionType,
    /// Accepted equivalent answers (or required multi-choice set for `MultiChoice`).
    pub expected_answers: Vec<String>,
    /// User's answer(s): 1 string for single-value questions, or multiple for `MultiChoice`.
    pub user_answers: Vec<String>,
}

/// Graded result for one objective question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionGradeItem {
    pub question_key: String,
    pub question_type: QuestionType,
    pub is_correct: bool,
    pub expected_display: String,
    pub user_display: String,
}

/// Aggregated objective grading outcome + IELTS band estimate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamGradeResult {
    pub total_count: usize,
    pub correct_count: usize,
    pub score_percent: f64,
    pub estimated_band: f64,
    pub items: Vec<QuestionGradeItem>,
}

/// Normalize a single free-text answer: trim, straighten apostrophes, collapse
/// whitespace, strip trailing punctuation, and lowercase.
pub fn normalize_answer(raw: &str) -> String {
    let straightened = raw.trim().replace(['\u{2019}', '\u{2018}'], "'");
    let collapsed = straightened
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    collapsed
        .trim_matches(|ch: char| matches!(ch, '.' | ',' | ';' | ':' | '!' | '?'))
        .trim()
        .to_string()
}

fn canonical_tfng(raw: &str) -> String {
    match normalize_answer(raw).as_str() {
        "t" | "true" => "true".to_string(),
        "f" | "false" => "false".to_string(),
        "ng" | "not given" | "not_given" | "notgiven" => "not given".to_string(),
        other => other.to_string(),
    }
}

fn canonical_ynng(raw: &str) -> String {
    match normalize_answer(raw).as_str() {
        "y" | "yes" => "yes".to_string(),
        "n" | "no" => "no".to_string(),
        "ng" | "not given" | "not_given" | "notgiven" => "not given".to_string(),
        other => other.to_string(),
    }
}

/// Extract a leading option key (e.g. `"B. Karen Russell"` -> `"b"`, `"iv. Heading"` -> `"iv"`).
fn canonical_option_key(raw: &str) -> String {
    let norm = normalize_answer(raw);
    if let Some((prefix, _rest)) = norm.split_once(". ").or_else(|| norm.split_once(") ")) {
        let p = prefix.trim();
        if !p.is_empty() && p.len() <= 5 && p.chars().all(|c| c.is_ascii_alphanumeric()) {
            return p.to_string();
        }
    }
    norm
}

/// Expand equivalent answer variants written with `|` (e.g. `"colour|color"`).
fn expand_equivalents(expected: &[String]) -> Vec<String> {
    expected
        .iter()
        .flat_map(|item| item.split('|'))
        .map(normalize_answer)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Grade a single question deterministically.
pub fn grade_single_question(
    qtype: QuestionType,
    expected_answers: &[String],
    user_answers: &[String],
) -> bool {
    if expected_answers.is_empty() {
        return false;
    }

    match qtype {
        QuestionType::MultiChoice => {
            let expected_set: BTreeSet<String> = expected_answers
                .iter()
                .flat_map(|item| item.split([',', ';', '/']))
                .map(canonical_option_key)
                .filter(|s| !s.is_empty())
                .collect();
            let user_set: BTreeSet<String> = user_answers
                .iter()
                .flat_map(|item| item.split([',', ';', '/']))
                .map(canonical_option_key)
                .filter(|s| !s.is_empty())
                .collect();
            !expected_set.is_empty() && expected_set == user_set
        }
        QuestionType::Tfng => {
            let user = user_answers
                .first()
                .map(|s| canonical_tfng(s))
                .unwrap_or_default();
            !user.is_empty()
                && expected_answers
                    .iter()
                    .any(|exp| canonical_tfng(exp) == user)
        }
        QuestionType::Ynng => {
            let user = user_answers
                .first()
                .map(|s| canonical_ynng(s))
                .unwrap_or_default();
            !user.is_empty()
                && expected_answers
                    .iter()
                    .any(|exp| canonical_ynng(exp) == user)
        }
        QuestionType::SingleChoice | QuestionType::Matching | QuestionType::MapLabel => {
            let user_raw = user_answers.first().map(String::as_str).unwrap_or("");
            let user_norm = normalize_answer(user_raw);
            if user_norm.is_empty() {
                return false;
            }
            let user_key = canonical_option_key(user_raw);
            let equivalents = expand_equivalents(expected_answers);
            equivalents
                .iter()
                .any(|exp| exp == &user_norm || canonical_option_key(exp) == user_key)
        }
        QuestionType::FillBlank | QuestionType::ShortAnswer => {
            let user = user_answers
                .first()
                .map(|s| normalize_answer(s))
                .unwrap_or_default();
            if user.is_empty() {
                return false;
            }
            let equivalents = expand_equivalents(expected_answers);
            equivalents.iter().any(|exp| exp == &user)
        }
    }
}

/// Official IELTS Academic Reading / Listening 40-question band conversion
/// (scales proportionally when `total != 40`).
pub fn estimate_ielts_band(correct: usize, total: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let scaled = ((correct as f64 / total as f64) * 40.0).round() as usize;
    match scaled {
        39..=40 => 9.0,
        37..=38 => 8.5,
        35..=36 => 8.0,
        32..=34 => 7.5,
        30..=31 => 7.0,
        26..=29 => 6.5,
        23..=25 => 6.0,
        18..=22 => 5.5,
        16..=17 => 5.0,
        13..=15 => 4.5,
        10..=12 => 4.0,
        8..=9 => 3.5,
        6..=7 => 3.0,
        4..=5 => 2.5,
        1..=3 => 2.0,
        _ => 0.0,
    }
}

/// Grade a full exam / passage submission in one pure pass.
pub fn grade_exam(submissions: &[GradeSubmissionItem]) -> ExamGradeResult {
    let mut items = Vec::with_capacity(submissions.len());
    let mut correct_count = 0usize;

    for sub in submissions {
        let is_correct =
            grade_single_question(sub.question_type, &sub.expected_answers, &sub.user_answers);
        if is_correct {
            correct_count += 1;
        }
        items.push(QuestionGradeItem {
            question_key: sub.question_key.clone(),
            question_type: sub.question_type,
            is_correct,
            expected_display: sub.expected_answers.join(" / "),
            user_display: sub.user_answers.join(", "),
        });
    }

    let total_count = submissions.len();
    let score_percent = if total_count == 0 {
        0.0
    } else {
        ((correct_count as f64 / total_count as f64) * 1000.0).round() / 10.0
    };
    let estimated_band = estimate_ielts_band(correct_count, total_count);

    ExamGradeResult {
        total_count,
        correct_count,
        score_percent,
        estimated_band,
        items,
    }
}
