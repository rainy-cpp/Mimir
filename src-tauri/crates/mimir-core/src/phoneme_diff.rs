//! Phoneme-level pronunciation diff for the Speaking & Pronunciation module.
//!
//! Pure, deterministic and panic-free: no I/O, no clocks, no randomness.
//!
//! # Pipeline
//!
//! 1. **Tokenisation** ([`tokenize_ipa`]): an IPA string such as `/ˈθɪŋk/` is
//!    normalised and split into phoneme tokens. Slashes, brackets, stress marks,
//!    spaces and punctuation are dropped; ASCII look-alikes are normalised
//!    (`g` → `ɡ`, `ɹ` → `r`, `ɫ` → `l`); multi-symbol phonemes are matched
//!    greedily (longest first): affricates `tʃ dʒ`, diphthongs
//!    `eɪ aɪ ɔɪ aʊ əʊ oʊ ɪə eə ʊə`, long vowels `iː uː ɑː ɜː ɔː` (plus other
//!    vowel + `ː`), and rhotic vowels `ɜr ər ɑr ɔr ɪr aɪr aʊr oʊr` (plus
//!    `ɑːr ɔːr ɜːr iːr uːr ɪər eər ʊər ɛr ær ʊr`). Everything else that is a
//!    known IPA symbol becomes a one-symbol token; unknown characters are
//!    skipped.
//!
//! 2. **Alignment** ([`diff_phonemes`] / [`diff_word_phonemes`]): a
//!    deterministic Levenshtein dynamic program over phoneme tokens with
//!    match = 0, substitution = 1, deletion = 1, insertion = 1. Traceback
//!    priority is **substitution → deletion → insertion**, so a substitution
//!    is always preferred over a delete + insert pair when both cost the same.
//!    Tokens are produced in reading order:
//!    - match: `expected == actual`, status [`PhonemeStatus::Match`], `actual` echoes the expected token;
//!    - substitution: both tokens, status [`PhonemeStatus::Substitution`];
//!    - deletion: expected token, `actual == ""`, status [`PhonemeStatus::Deletion`];
//!    - insertion: `expected == ""`, actual token, status [`PhonemeStatus::Insertion`].
//!
//! 3. **Feedback** (Chinese hints + stable error tags):
//!    - `θ → s` / `θ → f` (and the reverse) → `th_s_confusion`
//!      (咬舌音：舌尖轻触上下齿发 /θ/，不要发成 /s/。)
//!    - `ð → z` / `ð → d` (and the reverse) → `th_z_confusion`
//!    - `iː ↔ ɪ`, `uː ↔ ʊ`, `ɑː ↔ ʌ`, `ɔː ↔ ɒ` → `vowel_length_confusion`
//!    - other vowel ↔ vowel → `vowel_confusion`;
//!      other consonant ↔ consonant → `consonant_confusion`;
//!      a mixed vowel/consonant pair is classified by the expected sound.
//!    - deleted word-final consonant → `missing_final_consonant` (吞尾音) when
//!      the token is one of `t d k p s z f v θ ð ʃ ʒ tʃ dʒ n ŋ l r` **and**
//!      sits at a word end. [`diff_phonemes`] only knows the end of the flat
//!      sequence; [`diff_word_phonemes`] uses the real word ends passed by the
//!      caller. Other deletions → `consonant_deletion` / `vowel_deletion`;
//!      insertions → `extra_sound`.
//!
//!    `error_tags` keeps the first-occurrence order of distinct tags (repeated
//!    errors of the same kind are reported once). Matches carry no hint;
//!    every error token carries a short Chinese hint.
//!
//! 4. **Score**: `matched / max(expected.len(), actual.len()) * 100`, rounded
//!    to one decimal. Empty input on both sides yields `score == 0.0`, no
//!    tokens and no tags (there is nothing to pronounce); identical non-empty
//!    sequences yield `100.0` and all-match tokens. The score is always finite
//!    and within `0.0..=100.0`.

use serde::{Deserialize, Serialize};

/// Alignment status for one phoneme token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhonemeStatus {
    Match,
    Substitution,
    Deletion,
    Insertion,
}

/// One token of the standard-vs-actual IPA alignment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhonemeDiffToken {
    pub expected: String,
    pub actual: String,
    pub status: PhonemeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Result of comparing an expected IPA phoneme sequence with what was actually
/// recognised / pronounced.
#[derive(Debug, Clone, PartialEq)]
pub struct PhonemeDiffResult {
    /// Alignment tokens in reading order (see module docs for the contract).
    pub tokens: Vec<PhonemeDiffToken>,
    /// `matched / max(expected.len(), actual.len()) * 100`, one decimal,
    /// `0.0` when both sequences are empty.
    pub score: f32,
    /// Distinct error tags in first-occurrence order (matches contribute none).
    pub error_tags: Vec<String>,
}

/// Multi-symbol IPA phonemes, ordered longest-first so the first match at a
/// position is the greedy longest match. Tokens use canonical symbols
/// (`r`, `l`, not `ɹ`, `ɫ`).
const MULTI_CHAR_TOKENS: &[&str] = &[
    // Three-symbol tokens: rhotic diphthongs and long vowel + r.
    "aɪr", "aʊr", "oʊr", "ɪər", "eər", "ʊər", "ɑːr", "ɔːr", "ɜːr", "iːr", "uːr",
    // Affricates.
    "tʃ", "dʒ", // Diphthongs (non-rhotic).
    "eɪ", "aɪ", "ɔɪ", "aʊ", "əʊ", "oʊ", "ɪə", "eə", "ʊə",
    // Long vowels and the remaining vowel + length-mark combinations.
    "iː", "uː", "ɑː", "ɜː", "ɔː", "eː", "oː", "aː", "æː", "ɒː", "ʌː", "ɪː", "ʊː", "yː", "ɨː", "ʉː",
    "ɯː", "ʏː", "øː", "ɘː", "ɵː", "ɤː", "əː", "ɛː", "œː", "ɞː", "ɐː", "ɶː",
    // Rhotic vowels.
    "ɜr", "ər", "ɑr", "ɔr", "ɪr", "ɛr", "ær", "ʊr",
];

/// Non-ASCII IPA symbols accepted as single-character tokens. ASCII letters are
/// accepted too (checked separately); `g`, `ɹ` and `ɫ` are normalised before
/// matching. Everything not listed here (stress marks, `ː` standing alone,
/// digits, punctuation, arrows, ...) is skipped by [`tokenize_ipa`].
const IPA_SINGLE_SYMBOLS: &str = "ɑɒɔəɜɛɐɚɝɪʊʌæɘɵɞɨʉɯɤøœɶʏ\
ɡʃʒθðŋɾɻɽʔʍɥʜʢʡɕʑɺɬɮɓɗʄɠʛɣχʁħʕʋɱɳɲɴʂʐɖʈɟɢʙʀʟɰɦʎɭɸβçʝɧʘ";

/// Consonants whose omission at the end of a word is tagged as 吞尾音
/// (`missing_final_consonant`).
const FINAL_CONSONANTS: &[&str] = &[
    "t", "d", "k", "p", "s", "z", "f", "v", "θ", "ð", "ʃ", "ʒ", "tʃ", "dʒ", "n", "ŋ", "l", "r",
];

/// Normalise + split an IPA string (e.g. `"/ˈθɪŋk/"`) into phoneme tokens.
///
/// Accepts IPA with or without `/.../` or `[...]` wrappers, stress marks,
/// syllable dots, commas and spaces; they are all stripped. ASCII look-alikes
/// are normalised (`g` → `ɡ`, `ɹ` → `r`, `ɫ` → `l`). Diphthongs, affricates,
/// long vowels and rhotic vowels are single tokens; other known IPA symbols
/// become one-symbol tokens; unknown characters are skipped.
pub fn tokenize_ipa(ipa: &str) -> Vec<String> {
    let normalized: Vec<char> = ipa
        .chars()
        .map(|c| match c {
            'g' => 'ɡ',
            'ɹ' => 'r',
            'ɫ' => 'l',
            _ => c,
        })
        .collect();

    let mut tokens = Vec::new();
    let mut i = 0;
    while i < normalized.len() {
        // Table is ordered longest-first, so the first match is the longest one.
        if let Some(token) = MULTI_CHAR_TOKENS
            .iter()
            .copied()
            .find(|candidate| matches_at(&normalized, i, candidate))
        {
            tokens.push(token.to_string());
            i += token.chars().count();
            continue;
        }
        if let Some(&c) = normalized.get(i) {
            if is_single_ipa_symbol(c) {
                tokens.push(c.to_string());
            }
        }
        i += 1;
    }
    tokens
}

/// Convenience helper: split an IPA phrase into words on whitespace and
/// tokenise each word separately, so the result can be passed straight to
/// [`diff_word_phonemes`].
///
/// Example: `"/ˈθɪŋk ɪz/ /fʌn/"` → `[["θ","ɪ","ŋ","k"], ["ɪ","z"], ["f","ʌ","n"]]`.
/// Empty/whitespace-only input (or words with no IPA symbols) yields no words.
pub fn tokenize_ipa_words(ipa: &str) -> Vec<Vec<String>> {
    ipa.split_whitespace()
        .map(tokenize_ipa)
        .filter(|word| !word.is_empty())
        .collect()
}

/// Alignment of flat phoneme sequences.
///
/// The end of `expected` is treated as a word end for deletion tagging; use
/// [`diff_word_phonemes`] when real word boundaries are available. See the
/// module docs for the full token / score / tag contract.
pub fn diff_phonemes(expected: &[String], actual: &[String]) -> PhonemeDiffResult {
    let mut expected_word_ends = vec![false; expected.len()];
    if let Some(last) = expected_word_ends.last_mut() {
        *last = true;
    }
    diff_core(expected, actual, &expected_word_ends)
}

/// Word-aware alignment: passes word ends so deleted final consonants get the
/// right tag.
///
/// Both sides are flattened to phoneme sequences and aligned with the same
/// Levenshtein DP as [`diff_phonemes`]. The word boundaries of `expected_words`
/// are remembered: a deleted expected token is `missing_final_consonant` only
/// when it is the last token of one of the expected words (and is in the
/// final-consonant set). A token that is not at a word end is never tagged as
/// a swallowed ending, even if it is a consonant.
///
/// The caller is responsible for tokenising each word (for example with
/// [`tokenize_ipa`] or [`tokenize_ipa_words`]); empty words are ignored.
pub fn diff_word_phonemes(
    expected_words: &[Vec<String>],
    actual_words: &[Vec<String>],
) -> PhonemeDiffResult {
    let (expected, expected_word_ends) = flatten_words(expected_words);
    let (actual, _) = flatten_words(actual_words);
    diff_core(&expected, &actual, &expected_word_ends)
}

// ---------------------------------------------------------------------------
// Tokenisation helpers
// ---------------------------------------------------------------------------

fn matches_at(haystack: &[char], pos: usize, needle: &str) -> bool {
    needle
        .chars()
        .enumerate()
        .all(|(offset, ch)| haystack.get(pos + offset) == Some(&ch))
}

fn is_single_ipa_symbol(c: char) -> bool {
    c.is_ascii_alphabetic() || IPA_SINGLE_SYMBOLS.contains(c)
}

fn is_vowel_token(token: &str) -> bool {
    const VOWEL_STARTS: &str = "aeiouyɑɒɔəɜɛɐɚɝɪʊʌæɘɵɞɨʉɯɤøœɶʏ";
    token
        .chars()
        .next()
        .is_some_and(|first| VOWEL_STARTS.contains(first))
}

fn is_final_consonant(token: &str) -> bool {
    FINAL_CONSONANTS.contains(&token)
}

// ---------------------------------------------------------------------------
// Alignment
// ---------------------------------------------------------------------------

fn flatten_words(words: &[Vec<String>]) -> (Vec<String>, Vec<bool>) {
    let mut flat = Vec::new();
    let mut word_ends = Vec::new();
    for word in words {
        let start = flat.len();
        for token in word {
            flat.push(token.clone());
            word_ends.push(false);
        }
        if flat.len() > start {
            if let Some(last) = word_ends.last_mut() {
                *last = true;
            }
        }
    }
    (flat, word_ends)
}

fn diff_core(
    expected: &[String],
    actual: &[String],
    expected_word_ends: &[bool],
) -> PhonemeDiffResult {
    let n = expected.len();
    let m = actual.len();

    if n == 0 && m == 0 {
        return PhonemeDiffResult {
            tokens: Vec::new(),
            score: 0.0,
            error_tags: Vec::new(),
        };
    }

    // dp[i][j] = minimum edit cost to align expected[i..] with actual[j..].
    let stride = m + 1;
    let mut dp = vec![0u32; (n + 1) * stride];
    let dp_get = |table: &[u32], row: usize, col: usize| -> u32 {
        table.get(row * stride + col).copied().unwrap_or(0)
    };
    let dp_set = |table: &mut [u32], row: usize, col: usize, val: u32| {
        if let Some(cell) = table.get_mut(row * stride + col) {
            *cell = val;
        }
    };

    for i in (0..=n).rev() {
        for j in (0..=m).rev() {
            if i == n && j == m {
                continue;
            }
            if i == n {
                dp_set(&mut dp, i, j, (m - j) as u32);
                continue;
            }
            if j == m {
                dp_set(&mut dp, i, j, (n - i) as u32);
                continue;
            }
            let val = if expected.get(i) == actual.get(j) {
                dp_get(&dp, i + 1, j + 1)
            } else {
                let substitute = 1 + dp_get(&dp, i + 1, j + 1);
                let delete = 1 + dp_get(&dp, i + 1, j);
                let insert = 1 + dp_get(&dp, i, j + 1);
                substitute.min(delete).min(insert)
            };
            dp_set(&mut dp, i, j, val);
        }
    }

    let mut tokens = Vec::with_capacity(n.max(m));
    let mut error_tags: Vec<String> = Vec::new();
    let mut matched: usize = 0;
    let mut i = 0usize;
    let mut j = 0usize;

    while i < n || j < m {
        let token = match (expected.get(i), actual.get(j)) {
            (Some(exp_tok), Some(act_tok)) if exp_tok == act_tok => {
                matched += 1;
                let token = PhonemeDiffToken {
                    expected: exp_tok.clone(),
                    actual: exp_tok.clone(),
                    status: PhonemeStatus::Match,
                    hint: None,
                };
                i += 1;
                j += 1;
                token
            }
            (Some(exp_tok), Some(act_tok)) => {
                let best = dp_get(&dp, i, j);
                let substitute_cost = 1 + dp_get(&dp, i + 1, j + 1);
                let delete_cost = 1 + dp_get(&dp, i + 1, j);
                if substitute_cost == best {
                    let (tag, hint) = substitution_feedback(exp_tok, act_tok);
                    record_tag(&mut error_tags, tag);
                    let token = PhonemeDiffToken {
                        expected: exp_tok.clone(),
                        actual: act_tok.clone(),
                        status: PhonemeStatus::Substitution,
                        hint: Some(hint),
                    };
                    i += 1;
                    j += 1;
                    token
                } else if delete_cost == best {
                    let token = deletion_token(
                        exp_tok,
                        expected_word_ends.get(i).copied().unwrap_or(false),
                        &mut error_tags,
                    );
                    i += 1;
                    token
                } else {
                    let token = insertion_token(act_tok, &mut error_tags);
                    j += 1;
                    token
                }
            }
            (Some(exp_tok), None) => {
                let token = deletion_token(
                    exp_tok,
                    expected_word_ends.get(i).copied().unwrap_or(false),
                    &mut error_tags,
                );
                i += 1;
                token
            }
            (None, Some(act_tok)) => {
                let token = insertion_token(act_tok, &mut error_tags);
                j += 1;
                token
            }
            (None, None) => break,
        };
        tokens.push(token);
    }

    let denominator = n.max(m);
    let raw_score = if denominator == 0 {
        0.0
    } else {
        matched as f64 / denominator as f64 * 100.0
    };
    let score = round_to_one_decimal(raw_score);

    PhonemeDiffResult {
        tokens,
        score,
        error_tags,
    }
}

fn round_to_one_decimal(value: f64) -> f32 {
    ((value * 10.0).round() / 10.0) as f32
}

fn record_tag(tags: &mut Vec<String>, tag: &str) {
    if !tags.iter().any(|existing| existing == tag) {
        tags.push(tag.to_string());
    }
}

fn deletion_token(
    expected: &str,
    at_word_end: bool,
    error_tags: &mut Vec<String>,
) -> PhonemeDiffToken {
    let (tag, hint) = deletion_feedback(expected, at_word_end);
    record_tag(error_tags, tag);
    PhonemeDiffToken {
        expected: expected.to_string(),
        actual: String::new(),
        status: PhonemeStatus::Deletion,
        hint: Some(hint),
    }
}

fn insertion_token(actual: &str, error_tags: &mut Vec<String>) -> PhonemeDiffToken {
    record_tag(error_tags, "extra_sound");
    PhonemeDiffToken {
        expected: String::new(),
        actual: actual.to_string(),
        status: PhonemeStatus::Insertion,
        hint: Some(format!(
            "多发了 /{actual}/：注意不要添加多余的音，把每个音都读得干净利落。"
        )),
    }
}

// ---------------------------------------------------------------------------
// Feedback: tags + Chinese hints
// ---------------------------------------------------------------------------

/// Vowel-length pairs that are confused when a learner ignores duration:
/// `iː ↔ ɪ`, `uː ↔ ʊ`, `ɑː ↔ ʌ`, `ɔː ↔ ɒ` (ASCII length-less stand-ins
/// `i u ɑ ɔ` are accepted as the same pair).
fn is_vowel_length_pair(expected: &str, actual: &str) -> bool {
    matches!(
        (expected, actual),
        ("iː", "ɪ")
            | ("iː", "i")
            | ("ɪ", "iː")
            | ("i", "iː")
            | ("uː", "ʊ")
            | ("uː", "u")
            | ("ʊ", "uː")
            | ("u", "uː")
            | ("ɑː", "ʌ")
            | ("ɑː", "ɑ")
            | ("ʌ", "ɑː")
            | ("ɑ", "ɑː")
            | ("ɔː", "ɒ")
            | ("ɔː", "ɔ")
            | ("ɒ", "ɔː")
            | ("ɔ", "ɔː")
    )
}

fn substitution_feedback(expected: &str, actual: &str) -> (&'static str, String) {
    // Interdental (th) confusions are the highest-value feedback for Chinese
    // learners, so they are matched before the generic vowel/consonant split.
    match (expected, actual) {
        ("θ", "s") => {
            return (
                "th_s_confusion",
                "咬舌音：舌尖轻触上下齿发 /θ/，不要发成 /s/。".to_string(),
            );
        }
        ("θ", "f") => {
            return (
                "th_s_confusion",
                "咬舌音：舌尖轻触上下齿发 /θ/，不要发成 /f/。".to_string(),
            );
        }
        ("s", "θ") => {
            return (
                "th_s_confusion",
                "不要把 /s/ 发成咬舌音 /θ/：/s/ 是齿龈音，舌尖靠近上齿龈即可，不要咬舌。"
                    .to_string(),
            );
        }
        ("f", "θ") => {
            return (
                "th_s_confusion",
                "不要把 /f/ 发成咬舌音 /θ/：/f/ 是唇齿音，上齿轻触下唇即可，不要咬舌。".to_string(),
            );
        }
        ("ð", "z") => {
            return (
                "th_z_confusion",
                "咬舌浊音：舌尖轻触上下齿，声带振动发 /ð/，不要发成 /z/。".to_string(),
            );
        }
        ("ð", "d") => {
            return (
                "th_z_confusion",
                "咬舌浊音：舌尖轻触上下齿，声带振动发 /ð/，不要发成 /d/。".to_string(),
            );
        }
        ("z", "ð") => {
            return (
                "th_z_confusion",
                "不要把 /z/ 发成咬舌音 /ð/：/z/ 是齿龈浊音，舌尖靠近上齿龈，不要咬舌。".to_string(),
            );
        }
        ("d", "ð") => {
            return (
                "th_z_confusion",
                "不要把 /d/ 发成咬舌音 /ð/：/d/ 是齿龈塞音，舌尖抵住上齿龈，不要咬舌。".to_string(),
            );
        }
        _ => {}
    }

    let expected_is_vowel = is_vowel_token(expected);
    let actual_is_vowel = is_vowel_token(actual);

    if is_vowel_length_pair(expected, actual) {
        return (
            "vowel_length_confusion",
            format!("长短元音混淆：/{expected}/ 与 /{actual}/ 的区别在时长和口型，长元音要读足。"),
        );
    }
    if expected_is_vowel && actual_is_vowel {
        return (
            "vowel_confusion",
            format!("元音混淆：注意区分 /{expected}/ 与 /{actual}/ 的舌位和口型。"),
        );
    }
    if !expected_is_vowel && !actual_is_vowel {
        return (
            "consonant_confusion",
            format!("辅音混淆：注意区分 /{expected}/ 与 /{actual}/ 的发音部位和发音方式。"),
        );
    }
    // Mixed vowel/consonant substitution: describe it by the expected sound.
    if expected_is_vowel {
        (
            "vowel_confusion",
            format!("元音混淆：目标音是元音 /{expected}/，实际却发成了辅音 /{actual}/。"),
        )
    } else {
        (
            "consonant_confusion",
            format!("辅音混淆：目标音是辅音 /{expected}/，实际却发成了元音 /{actual}/。"),
        )
    }
}

fn deletion_feedback(token: &str, at_word_end: bool) -> (&'static str, String) {
    if at_word_end && is_final_consonant(token) {
        return (
            "missing_final_consonant",
            format!("吞尾音：词尾的 /{token}/ 没有发出来，注意把结尾辅音读清楚，不要吞掉。"),
        );
    }
    if is_vowel_token(token) {
        (
            "vowel_deletion",
            format!("漏发元音 /{token}/：注意把元音读完整，不要一带而过。"),
        )
    } else {
        (
            "consonant_deletion",
            format!("漏发辅音 /{token}/：注意不要漏掉这个词中间的辅音。"),
        )
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
