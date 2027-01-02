//! IELTS-specific word-level dictation diff engine (pure, deterministic, no I/O).
//!
//! `evaluate_dictation(expected, actual) -> DiffResult` compares the standard transcript
//! with the learner's typed dictation and returns display-ready tokens plus an accuracy
//! score and the deduplicated list of mistake words.
//!
//! # Pipeline
//! 1. **Tokenization** (applied identically to both sides):
//!    - Case-insensitive comparison; the original spelling/casing is kept for display.
//!    - Common punctuation is ignored (treated as a word separator): `, . ! ? ; : " ( ) [ ]
//!      - / & % $ # @ ...`, including typographic quotes and dashes. Hyphenated compounds
//!      such as `five-minute` become two words (`five`, `minute`), so `five minute` matches.
//!    - Apostrophes are preserved **inside** a word and normalized to ASCII `'`
//!      (`’ ‘ ʼ ′ ＇` -> `'`): `don’t` == `don't`. Leading/trailing apostrophes (quotes,
//!      plural possessive `students'`) are dropped, so `'hello'` == `hello` and
//!      `students'` == `students`. Dropping an internal apostrophe is a difference:
//!      `don't` vs `dont` is a `spelling_error` (the apostrophe is not ignored).
//!    - Digit-group punctuation is normalized: `1,000` == `1000`, `3.5` stays `3.5`.
//!    - Unicode letters/digits are word characters; other symbols/emoji are separators.
//! 2. **Word-level alignment** with a suffix LCS table (equivalent to Myers/LCS diff on
//!    word tokens). Matched words become `correct`; everything between two matches is a
//!    gap. Inside each gap, expected/actual words are paired positionally as substitutions
//!    (weighted against leaving them as missing + extra); any leftover expected words are
//!    `missing` and any leftover actual words are `extra`.
//! 3. **Substitution classification** (`grammar_form_error` vs `spelling_error`):
//!    - `grammar_form_error` is reserved for *morphological form* differences only:
//!      plural / 3rd-person `-s/-es/-ies`, past `-ed/-d/-ied`, participle `-ing` (including
//!      dropped `-e`, `ie -> y`, consonant doubling), comparative/superlative `-er/-est`,
//!      and common irregular forms (`go/went/gone`, `child/children`, `good/better/best`,
//!      `be/am/is/are/was/were/been`, `have/has/had`, irregular plurals and comparatives).
//!      Different inflections of one lemma (e.g. `walked` vs `walking`) are also grammar
//!      form errors.
//!    - Every other substitution is a `spelling_error`: confusable words (`quiet/quite`,
//!      `affect/effect`, `advice/advise`), missing/extra apostrophes (`don't/dont`),
//!      wrong word choice (`their/there`), letter swaps/omissions/doubling typos, etc.
//!    - Missing words (including omitted auxiliary `be`: `she is happy` vs `she happy`) are
//!      `missing`, never grammar/spelling substitutions.
//! 4. **Display contract**:
//!    - `correct`: `expected` = original expected word, `actual` = original typed word.
//!    - `spelling_error` / `grammar_form_error`: both original words.
//!    - `missing`: `expected` = original expected word, `actual` = `""`.
//!    - `extra`: `expected` = `""`, `actual` = original typed word.
//! 5. **Mistake words**: lowercased, normalized, de-duplicated (first occurrence order).
//!    - For `missing`, `spelling_error` and `grammar_form_error`: the **expected** word
//!      (the word the learner should study, e.g. `accommodation`, `students`, `a`).
//!    - For `extra`: the learner's **actual** extra word (there is no expected word).
//! 6. **Accuracy** (0.0..=100.0, never NaN / division by zero):
//!    `100 * correct_count / (expected_token_count + extra_token_count)`
//!    - Substitutions and missing words count as incorrect expected tokens.
//!    - Extra words add to the denominator only.
//!    - If both sides contain no word tokens (both empty / punctuation only) the accuracy
//!      is `100.0`. If the expected side is empty but the learner typed words, every typed
//!      word is `extra`, so the accuracy is `0.0`.
//!    - Empty actual input against a non-empty expected transcript yields all `missing`
//!      tokens and accuracy `0.0`.
//!
//! Known simplifications: alignment is word-level only (no sub-word / character diff), and
//! morphology is heuristic (suffix generation + an irregular-form lexicon), not a full
//! dictionary lemmatizer. Contraction expansion (`I'm` vs `I am`) is not performed.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Classification of one aligned token. Serialized as `snake_case`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenStatus {
    /// Word matches the expected transcript (after case/punctuation normalization).
    Correct,
    /// Letter-level misspelling / wrong word choice / apostrophe error.
    SpellingError,
    /// Morphological form error only (plural, tense, comparative, irregular form, ...).
    GrammarFormError,
    /// Expected word that the learner omitted.
    Missing,
    /// Word the learner typed that is not in the expected transcript.
    Extra,
}

/// One aligned token for the frontend `<DiffViewer>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffToken {
    /// Expected word in original form; empty for `extra` tokens.
    pub expected: String,
    /// Learner's word in original form; empty for `missing` tokens.
    pub actual: String,
    /// How this token should be colored / counted.
    pub status: TokenStatus,
}

/// Result of evaluating one dictation attempt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffResult {
    /// `100 * correct / (expected_tokens + extra_tokens)`, or 100.0 when both sides have
    /// no word tokens. Always finite and within 0.0..=100.0.
    pub accuracy: f64,
    /// Word-level aligned tokens in reading order.
    pub tokens: Vec<DiffToken>,
    /// Lowercased, de-duplicated mistake words in first-occurrence order.
    pub mistake_words: Vec<String>,
}

/// Evaluate a dictation attempt against the expected transcript.
///
/// Pure, deterministic and panic-free: any `&str` input (including empty, punctuation-only
/// or Unicode text) returns a well-formed [`DiffResult`].
pub fn evaluate_dictation(expected: &str, actual: &str) -> DiffResult {
    let expected_words = tokenize(expected);
    let actual_words = tokenize(actual);

    let n = expected_words.len();
    let m = actual_words.len();

    // Suffix LCS table: lcs[i][j] = LCS length of expected_words[i..] and actual_words[j..].
    let mut lcs: Vec<Vec<u32>> = vec![vec![0u32; m.saturating_add(1)]; n.saturating_add(1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let same = match (expected_words.get(i), actual_words.get(j)) {
                (Some(e), Some(a)) => e.norm == a.norm,
                _ => false,
            };
            let value = if same {
                lcs.get(i + 1)
                    .and_then(|row| row.get(j + 1))
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1)
            } else {
                let skip_expected = lcs
                    .get(i + 1)
                    .and_then(|row| row.get(j))
                    .copied()
                    .unwrap_or(0);
                let skip_actual = lcs
                    .get(i)
                    .and_then(|row| row.get(j + 1))
                    .copied()
                    .unwrap_or(0);
                skip_expected.max(skip_actual)
            };
            if let Some(cell) = lcs.get_mut(i).and_then(|row| row.get_mut(j)) {
                *cell = value;
            }
        }
    }

    // Traceback, grouping unmatched runs into gaps. Equal tokens are anchors; within a gap
    // expected/actual words are paired positionally as substitutions.
    let mut tokens: Vec<DiffToken> = Vec::with_capacity(n.saturating_add(m));
    let mut gap_expected: Vec<&Word> = Vec::new();
    let mut gap_actual: Vec<&Word> = Vec::new();
    let mut i = 0usize;
    let mut j = 0usize;

    while i < n || j < m {
        let both_available = i < n && j < m;
        let is_match = match (expected_words.get(i), actual_words.get(j)) {
            (Some(e), Some(a)) if both_available => e.norm == a.norm,
            _ => false,
        };
        if is_match {
            flush_gap(&mut tokens, &mut gap_expected, &mut gap_actual);
            if let (Some(e), Some(a)) = (expected_words.get(i), actual_words.get(j)) {
                tokens.push(DiffToken {
                    expected: e.display.clone(),
                    actual: a.display.clone(),
                    status: TokenStatus::Correct,
                });
            }
            i += 1;
            j += 1;
        } else if i < n
            && (j == m
                || lcs
                    .get(i + 1)
                    .and_then(|row| row.get(j))
                    .copied()
                    .unwrap_or(0)
                    >= lcs
                        .get(i)
                        .and_then(|row| row.get(j + 1))
                        .copied()
                        .unwrap_or(0))
        {
            // Skip an expected word (it will become a substitution or `missing`).
            if let Some(word) = expected_words.get(i) {
                gap_expected.push(word);
            }
            i += 1;
        } else if j < m {
            // Skip an actual word (it will become a substitution or `extra`).
            if let Some(word) = actual_words.get(j) {
                gap_actual.push(word);
            }
            j += 1;
        } else {
            // Unreachable while i < n || j < m, kept as a defensive guard against hangs.
            break;
        }
    }
    flush_gap(&mut tokens, &mut gap_expected, &mut gap_actual);

    // Accuracy + mistake words.
    let mut correct_count: usize = 0;
    let mut extra_count: usize = 0;
    let mut mistake_words: Vec<String> = Vec::new();
    let mut seen_mistakes: HashSet<String> = HashSet::new();

    for token in &tokens {
        match token.status {
            TokenStatus::Correct => correct_count = correct_count.saturating_add(1),
            TokenStatus::Extra => {
                extra_count = extra_count.saturating_add(1);
                push_mistake(&mut mistake_words, &mut seen_mistakes, &token.actual);
            }
            TokenStatus::SpellingError | TokenStatus::GrammarFormError | TokenStatus::Missing => {
                push_mistake(&mut mistake_words, &mut seen_mistakes, &token.expected);
            }
        }
    }

    let denominator = n.saturating_add(extra_count);
    let accuracy = if denominator == 0 {
        100.0
    } else {
        100.0 * (correct_count as f64) / (denominator as f64)
    };

    DiffResult {
        accuracy,
        tokens,
        mistake_words,
    }
}

/// Pair expected/actual words inside one LCS gap: positional substitutions first, then
/// leftover expected words as `missing`, then leftover actual words as `extra`.
fn flush_gap(
    tokens: &mut Vec<DiffToken>,
    gap_expected: &mut Vec<&Word>,
    gap_actual: &mut Vec<&Word>,
) {
    let paired = gap_expected.len().min(gap_actual.len());
    for index in 0..paired {
        let (expected_word, actual_word) = match (gap_expected.get(index), gap_actual.get(index)) {
            (Some(e), Some(a)) => (e, a),
            _ => continue,
        };
        let status = if expected_word.norm == actual_word.norm {
            TokenStatus::Correct
        } else {
            classify_substitution(&expected_word.norm, &actual_word.norm)
        };
        tokens.push(DiffToken {
            expected: expected_word.display.clone(),
            actual: actual_word.display.clone(),
            status,
        });
    }
    for word in gap_expected.iter().skip(paired) {
        tokens.push(DiffToken {
            expected: word.display.clone(),
            actual: String::new(),
            status: TokenStatus::Missing,
        });
    }
    for word in gap_actual.iter().skip(paired) {
        tokens.push(DiffToken {
            expected: String::new(),
            actual: word.display.clone(),
            status: TokenStatus::Extra,
        });
    }
    gap_expected.clear();
    gap_actual.clear();
}

fn push_mistake(mistakes: &mut Vec<String>, seen: &mut HashSet<String>, display_word: &str) {
    let key = mistake_key(display_word);
    if !key.is_empty() && seen.insert(key.clone()) {
        mistakes.push(key);
    }
}

/// Normalize a token's display spelling into the lowercase mistake-word key.
fn mistake_key(display_word: &str) -> String {
    match tokenize(display_word).into_iter().next() {
        Some(word) => word.norm,
        None => display_word.trim().to_lowercase(),
    }
}

// ---------------------------------------------------------------------------------------
// Tokenization
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Word {
    /// Original spelling as typed (curly apostrophes and digit separators preserved).
    display: String,
    /// Lowercased comparison key with apostrophes normalized to ASCII `'`.
    norm: String,
}

fn is_apostrophe(c: char) -> bool {
    matches!(
        c,
        '\'' | '\u{2019}' | '\u{2018}' | '\u{02BC}' | '\u{2032}' | '\u{FF07}'
    )
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

fn is_ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn flush_word(words: &mut Vec<Word>, display: &mut String, norm: &mut String) {
    if !norm.is_empty() {
        words.push(Word {
            display: std::mem::take(display),
            norm: std::mem::take(norm),
        });
    } else {
        display.clear();
    }
}

fn tokenize(input: &str) -> Vec<Word> {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut words: Vec<Word> = Vec::new();
    let mut display = String::new();
    let mut norm = String::new();
    let mut i = 0usize;

    while i < len {
        let c = match chars.get(i) {
            Some(&ch) => ch,
            None => break,
        };
        let next = chars.get(i + 1).copied();

        if is_apostrophe(c) {
            let previous_is_word = norm.chars().last().is_some_and(|p| p.is_alphanumeric());
            let next_is_word = next.is_some_and(is_word_char);
            if previous_is_word && next_is_word {
                // Internal apostrophe in a contraction / possessive: keep it.
                display.push(c);
                norm.push('\'');
            } else if previous_is_word {
                // Trailing apostrophe (closing quote or plural possessive): ends the word.
                flush_word(&mut words, &mut display, &mut norm);
            }
            // Leading / standalone apostrophes are ignored punctuation.
            i += 1;
            continue;
        }

        if is_word_char(c) {
            display.push(c);
            for lowered in c.to_lowercase() {
                norm.push(lowered);
            }
            i += 1;
            continue;
        }

        // Normalize digit-group punctuation: "1,000" -> "1000", "3.5" stays "3.5".
        if (c == ',' || c == '.')
            && is_ascii_digits(&norm)
            && next.is_some_and(|n| n.is_ascii_digit())
        {
            display.push(c);
            if c == '.' {
                norm.push('.');
            }
            i += 1;
            continue;
        }

        // Any other punctuation / whitespace / symbol is a word separator.
        flush_word(&mut words, &mut display, &mut norm);
        i += 1;
    }
    flush_word(&mut words, &mut display, &mut norm);
    words
}

// ---------------------------------------------------------------------------------------
// Morphology: grammar_form_error vs spelling_error
// ---------------------------------------------------------------------------------------

/// Decide whether replacing `expected_norm` with `actual_norm` is a pure morphological
/// form change (grammar) or anything else (spelling / wrong word).
fn classify_substitution(expected_norm: &str, actual_norm: &str) -> TokenStatus {
    if expected_norm == actual_norm {
        TokenStatus::Correct
    } else if is_inflection_variant(expected_norm, actual_norm) {
        TokenStatus::GrammarFormError
    } else {
        TokenStatus::SpellingError
    }
}

/// Whether two distinct lowercase words are forms of the same lemma.
///
/// 1. Both appear in one irregular-form group (`go/went/gone`, `child/children`,
///    `good/better/best`, `be/is/are/was/were`, ...).
/// 2. The shorter word is a regular inflection of the longer (`student` -> `students`,
///    `walk` -> `walked`, `happy` -> `happier`, `stop` -> `stopped`).
/// 3. Both are regular inflections of a shared base (`walked` vs `walking`,
///    `studied` vs `studying`), or both share an irregular group.
fn is_inflection_variant(a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    if in_same_irregular_group(a, b) {
        return true;
    }

    let a_len = a.chars().count();
    let b_len = b.chars().count();
    let (short, long) = if a_len <= b_len { (a, b) } else { (b, a) };
    if short.chars().count() < long.chars().count()
        && regular_inflections(short).iter().any(|form| form == long)
    {
        return true;
    }

    // Both words are inflected: they are forms of the same lemma when they carry different
    // inflectional endings and share a validated base (`walked` + `walking` -> `walk`).
    // Words with the same ending are compared only through direct generation above, so
    // doubling typos such as `stoped` / `stopped` or `begining` / `beginning` stay
    // spelling errors instead of being treated as different grammatical forms.
    if suffix_category(a) != suffix_category(b) {
        let stems_a = regular_stems(a);
        let stems_b = regular_stems(b);
        if stems_a
            .iter()
            .any(|stem| stems_b.iter().any(|other| stem == other))
        {
            return true;
        }
    }
    false
}

/// Coarse inflectional ending of a word: `-ing`, `-ed`, `-est`, `-er` or `-s`.
fn suffix_category(word: &str) -> Option<&'static str> {
    if word.ends_with("ing") {
        Some("ing")
    } else if word.ends_with("ed") {
        Some("ed")
    } else if word.ends_with("est") {
        Some("est")
    } else if word.ends_with("er") {
        Some("er")
    } else if word.ends_with('s') {
        Some("s")
    } else {
        None
    }
}

/// Generate the regular inflected forms of `base`: plural/3rd-person `-s/-es/-ies`,
/// past `-ed/-d/-ied`, participle `-ing`, comparative/superlative `-er/-est`.
fn regular_inflections(base: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = base.chars().collect();
    let len = chars.len();
    // Single-letter words (`a`, `I`) are function words and never take these endings
    // (otherwise `a` would generate `as` and turn `as` -> `a` into a fake "plural").
    if len < 2 {
        return out;
    }
    let last = match chars.last() {
        Some(&c) => c,
        None => return out,
    };
    let stem_without_last: String = chars.iter().take(len.saturating_sub(1)).collect();

    let second_last = len.checked_sub(2).and_then(|i| chars.get(i).copied());

    // 1) plural / third-person singular
    if base.ends_with('y') && second_last.is_some_and(is_consonant) {
        out.push(format!("{stem_without_last}ies"));
    } else {
        out.push(format!("{base}s"));
        if base.ends_with('s')
            || base.ends_with('x')
            || base.ends_with('z')
            || base.ends_with("ch")
            || base.ends_with("sh")
            || base.ends_with('o')
        {
            out.push(format!("{base}es"));
        }
    }

    // 2) past tense / past participle (-ed)
    if base.ends_with('e') {
        if !matches!(base, "be" | "see" | "fee") {
            out.push(format!("{base}d"));
        }
    } else if base.ends_with('y') && second_last.is_some_and(is_consonant) {
        out.push(format!("{stem_without_last}ied"));
    } else {
        push_doubling_variants(&mut out, base, last, "ed");
    }

    // 3) present participle / gerund (-ing)
    if base.ends_with("ie") && len >= 2 {
        let stem: String = chars.iter().take(len - 2).collect();
        out.push(format!("{stem}ying"));
    } else if base.ends_with('e')
        && !base.ends_with("ee")
        && !base.ends_with("oe")
        && !base.ends_with("ye")
        && base != "be"
    {
        out.push(format!("{stem_without_last}ing"));
    } else {
        push_doubling_variants(&mut out, base, last, "ing");
    }

    // 4) comparative / superlative (-er / -est)
    if base.ends_with('e') {
        out.push(format!("{base}r"));
        out.push(format!("{base}st"));
    } else if base.ends_with('y') && second_last.is_some_and(is_consonant) {
        out.push(format!("{stem_without_last}ier"));
        out.push(format!("{stem_without_last}iest"));
    } else {
        push_doubling_variants(&mut out, base, last, "er");
        push_doubling_variants(&mut out, base, last, "est");
    }

    out.sort();
    out.dedup();
    out
}

/// Add plain `base + suffix`, plus (or instead of) the doubled-final-consonant spelling
/// required by English orthography (`stop -> stopped`, `run -> running`, `big -> bigger`).
fn push_doubling_variants(out: &mut Vec<String>, base: &str, last: char, suffix: &str) {
    let plain = format!("{base}{suffix}");
    if !should_double_final_consonant(base) {
        out.push(plain);
        return;
    }
    let doubled = format!("{base}{last}{suffix}");
    // Monosyllables (and quit/equip handled by the CVC-qu rule) virtually always double;
    // multi-syllable words may or may not (begin -> beginning, visit -> visited), so both
    // spellings are treated as the same morphological family. Final "l" also accepts both
    // British and American doubling (travelled / traveled).
    if vowel_group_count(base) <= 1 && last != 'l' {
        out.push(doubled);
    } else {
        out.push(plain);
        out.push(doubled);
    }
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

fn is_consonant(c: char) -> bool {
    c.is_ascii_alphabetic() && !is_vowel(c)
}

/// Number of vowel groups (consecutive vowels count once) — a cheap syllable proxy.
fn vowel_group_count(word: &str) -> usize {
    let mut groups = 0usize;
    let mut in_vowel = false;
    for ch in word.chars() {
        if is_vowel(ch) {
            if !in_vowel {
                groups = groups.saturating_add(1);
            }
            in_vowel = true;
        } else {
            in_vowel = false;
        }
    }
    groups
}

/// Whether adding a vowel-initial suffix doubles the final consonant: consonant-vowel-
/// consonant endings (`stop`, `run`, `big`, `prefer`, `begin`), `qu` + vowel + consonant
/// (`quit`, `equip`), and final `l` after a vowel (`travel`, `dial`). Final `w`, `x`, `y`
/// never double (`play`, `fix`, `show`).
fn should_double_final_consonant(word: &str) -> bool {
    let chars: Vec<char> = word.chars().collect();
    let len = chars.len();
    if len < 2 {
        return false;
    }
    let last = match chars.last() {
        Some(&c) => c,
        None => return false,
    };
    if !is_consonant(last) || matches!(last, 'w'..='y') {
        return false;
    }
    let c1 = last;
    let c2 = chars.get(len - 2).copied().unwrap_or('\0');
    if c1 == 'l' && is_vowel(c2) {
        return true;
    }
    if let Some(&c3) = len.checked_sub(3).and_then(|i| chars.get(i)) {
        if is_consonant(c3) && is_vowel(c2) && is_consonant(c1) {
            return true;
        }
    }
    if let (Some(&c4), Some(&c3)) = (
        len.checked_sub(4).and_then(|i| chars.get(i)),
        len.checked_sub(3).and_then(|i| chars.get(i)),
    ) {
        if c4 == 'q' && c3 == 'u' && is_vowel(c2) && is_consonant(c1) {
            return true;
        }
    }
    false
}

/// Drop one of a trailing doubled consonant (`stopp` -> `stop`, `runn` -> `run`).
fn strip_one_doubled(stem: &str) -> Option<&str> {
    let bytes = stem.as_bytes();
    let len = bytes.len();
    if let (Some(&previous), Some(&last)) = (
        len.checked_sub(2).and_then(|i| bytes.get(i)),
        len.checked_sub(1).and_then(|i| bytes.get(i)),
    ) {
        if last == previous && last.is_ascii_alphabetic() {
            return stem.get(..len - 1);
        }
    }
    None
}

/// Candidate base forms for a regular inflected word. Every candidate is validated by
/// regenerating its inflections and checking that `word` is actually one of them, which
/// rejects accidental look-alikes (`runing` is not a valid form of `run`).
fn regular_stems(word: &str) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |candidate: String| {
        if !candidate.is_empty() && !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    };
    let strip = |suffix: &str| -> Option<&str> {
        if word.ends_with(suffix) {
            word.get(..word.len().saturating_sub(suffix.len()))
        } else {
            None
        }
    };

    // plural / 3rd-person singular
    if let Some(stem) = strip("ies") {
        push(format!("{stem}y"));
    }
    if let Some(stem) = strip("es") {
        push(stem.to_string());
    }
    if let Some(stem) = strip("s") {
        push(stem.to_string());
    }
    // past
    if let Some(stem) = strip("ied") {
        push(format!("{stem}y"));
    }
    if let Some(stem) = strip("ed") {
        push(stem.to_string());
        if let Some(short) = strip_one_doubled(stem) {
            push(short.to_string());
        }
    }
    if let Some(stem) = strip("d") {
        push(stem.to_string());
    }
    // participle
    if let Some(stem) = strip("ying") {
        push(format!("{stem}ie"));
    }
    if let Some(stem) = strip("ing") {
        push(stem.to_string());
        push(format!("{stem}e"));
        if let Some(short) = strip_one_doubled(stem) {
            push(short.to_string());
        }
    }
    // comparative
    if let Some(stem) = strip("ier") {
        push(format!("{stem}y"));
    }
    if let Some(stem) = strip("er") {
        push(stem.to_string());
        push(format!("{stem}e"));
        if let Some(short) = strip_one_doubled(stem) {
            push(short.to_string());
        }
    }
    // superlative
    if let Some(stem) = strip("iest") {
        push(format!("{stem}y"));
    }
    if let Some(stem) = strip("est") {
        push(stem.to_string());
        push(format!("{stem}e"));
        if let Some(short) = strip_one_doubled(stem) {
            push(short.to_string());
        }
    }

    candidates.retain(|candidate| {
        regular_inflections(candidate)
            .iter()
            .any(|form| form == word)
    });
    candidates
}

fn in_same_irregular_group(a: &str, b: &str) -> bool {
    IRREGULAR_GROUPS
        .iter()
        .any(|group| group.contains(&a) && group.contains(&b))
}

/// Irregular inflection families (verbs, nouns, comparatives, demonstratives, pronouns).
/// Only irregular relationships live here; regular `-s/-ed/-ing/-er/-est` forms are
/// produced algorithmically by [`regular_inflections`].
const IRREGULAR_GROUPS: &[&[&str]] = &[
    // --- be / have / do ---
    &["be", "am", "is", "are", "was", "were", "been", "being"],
    &["have", "has", "had", "having"],
    &["do", "does", "did", "done", "doing"],
    // --- high-frequency irregular verbs ---
    &["go", "goes", "went", "gone", "going"],
    &["say", "says", "said", "saying"],
    &["make", "makes", "made", "making"],
    &["know", "knows", "knew", "known", "knowing"],
    &["think", "thinks", "thought", "thinking"],
    &["take", "takes", "took", "taken", "taking"],
    &["see", "sees", "saw", "seen", "seeing"],
    &["come", "comes", "came", "coming"],
    &["get", "gets", "got", "gotten", "getting"],
    &["give", "gives", "gave", "given", "giving"],
    &["find", "finds", "found", "finding"],
    &["tell", "tells", "told", "telling"],
    &["become", "becomes", "became", "becoming"],
    &["leave", "leaves", "left", "leaving"],
    &["feel", "feels", "felt", "feeling"],
    &["bring", "brings", "brought", "bringing"],
    &["begin", "begins", "began", "begun", "beginning"],
    &["keep", "keeps", "kept", "keeping"],
    &["hold", "holds", "held", "holding"],
    &["write", "writes", "wrote", "written", "writing"],
    &["stand", "stands", "stood", "standing"],
    &["hear", "hears", "heard", "hearing"],
    &["let", "lets", "letting"],
    &["mean", "means", "meant", "meaning"],
    &["set", "sets", "setting"],
    &["meet", "meets", "met", "meeting"],
    &["run", "runs", "ran", "running"],
    &["pay", "pays", "paid", "paying"],
    &["sit", "sits", "sat", "sitting"],
    &["speak", "speaks", "spoke", "spoken", "speaking"],
    &["lie", "lies", "lay", "lain", "lying"],
    &["lead", "leads", "led", "leading"],
    &["read", "reads", "reading"],
    &["grow", "grows", "grew", "grown", "growing"],
    &["lose", "loses", "lost", "losing"],
    &["fall", "falls", "fell", "fallen", "falling"],
    &["send", "sends", "sent", "sending"],
    &["build", "builds", "built", "building"],
    &["understand", "understands", "understood", "understanding"],
    &["draw", "draws", "drew", "drawn", "drawing"],
    &["break", "breaks", "broke", "broken", "breaking"],
    &["spend", "spends", "spent", "spending"],
    &["cut", "cuts", "cutting"],
    &["rise", "rises", "rose", "risen", "rising"],
    &["drive", "drives", "drove", "driven", "driving"],
    &["buy", "buys", "bought", "buying"],
    &["wear", "wears", "wore", "worn", "wearing"],
    &["choose", "chooses", "chose", "chosen", "choosing"],
    &["eat", "eats", "ate", "eaten", "eating"],
    &["drink", "drinks", "drank", "drunk", "drinking"],
    &["sing", "sings", "sang", "sung", "singing"],
    &["swim", "swims", "swam", "swum", "swimming"],
    &["throw", "throws", "threw", "thrown", "throwing"],
    &["catch", "catches", "caught", "catching"],
    &["teach", "teaches", "taught", "teaching"],
    &["win", "wins", "won", "winning"],
    &["forget", "forgets", "forgot", "forgotten", "forgetting"],
    &["sleep", "sleeps", "slept", "sleeping"],
    &["cost", "costs", "costing"],
    &["put", "puts", "putting"],
    &["hit", "hits", "hitting"],
    &["hurt", "hurts", "hurting"],
    &["shut", "shuts", "shutting"],
    &["spread", "spreads", "spreading"],
    &["fly", "flies", "flew", "flown", "flying"],
    &["blow", "blows", "blew", "blown", "blowing"],
    &["freeze", "freezes", "froze", "frozen", "freezing"],
    &["hide", "hides", "hid", "hidden", "hiding"],
    &["ride", "rides", "rode", "ridden", "riding"],
    &["ring", "rings", "rang", "rung", "ringing"],
    &["shake", "shakes", "shook", "shaken", "shaking"],
    &["steal", "steals", "stole", "stolen", "stealing"],
    &["wake", "wakes", "woke", "woken", "waking"],
    &["bear", "bears", "bore", "born", "borne", "bearing"],
    &["beat", "beats", "beaten", "beating"],
    &["bend", "bends", "bent", "bending"],
    &["bet", "bets", "betting"],
    &["bind", "binds", "bound", "binding"],
    &["bite", "bites", "bit", "bitten", "biting"],
    &["bleed", "bleeds", "bled", "bleeding"],
    &["burn", "burns", "burnt", "burned", "burning"],
    &["deal", "deals", "dealt", "dealing"],
    &["dig", "digs", "dug", "digging"],
    &["dream", "dreams", "dreamt", "dreamed", "dreaming"],
    &["feed", "feeds", "fed", "feeding"],
    &["fight", "fights", "fought", "fighting"],
    &["fit", "fits", "fitted", "fitting"],
    &["forbid", "forbids", "forbade", "forbidden", "forbidding"],
    &["forgive", "forgives", "forgave", "forgiven", "forgiving"],
    &["hang", "hangs", "hung", "hanging"],
    &["lay", "lays", "laid", "laying"],
    &["lend", "lends", "lent", "lending"],
    &["light", "lights", "lit", "lighted", "lighting"],
    &["prove", "proves", "proved", "proven", "proving"],
    &["quit", "quits", "quitting"],
    &["seek", "seeks", "sought", "seeking"],
    &["sell", "sells", "sold", "selling"],
    &["shine", "shines", "shone", "shined", "shining"],
    &["shoot", "shoots", "shot", "shooting"],
    &["show", "shows", "showed", "shown", "showing"],
    &["sink", "sinks", "sank", "sunk", "sinking"],
    &["slide", "slides", "slid", "sliding"],
    &["smell", "smells", "smelt", "smelled", "smelling"],
    &["spell", "spells", "spelt", "spelled", "spelling"],
    &["spill", "spills", "spilt", "spilled", "spilling"],
    &["split", "splits", "splitting"],
    &["spoil", "spoils", "spoilt", "spoiled", "spoiling"],
    &["spring", "springs", "sprang", "sprung", "springing"],
    &["stick", "sticks", "stuck", "sticking"],
    &["strike", "strikes", "struck", "striking"],
    &["sweep", "sweeps", "swept", "sweeping"],
    &["swing", "swings", "swung", "swinging"],
    &["tear", "tears", "tore", "torn", "tearing"],
    &["weave", "weaves", "wove", "woven", "weaving"],
    &["weep", "weeps", "wept", "weeping"],
    &["wind", "winds", "wound", "winding"],
    &[
        "withdraw",
        "withdraws",
        "withdrew",
        "withdrawn",
        "withdrawing",
    ],
    &["learn", "learns", "learnt", "learned", "learning"],
    &["lean", "leans", "leant", "leaned", "leaning"],
    &["leap", "leaps", "leapt", "leaped", "leaping"],
    &["sew", "sews", "sewed", "sewn", "sewing"],
    &["mow", "mows", "mowed", "mown", "mowing"],
    &["sow", "sows", "sowed", "sown", "sowing"],
    &["swell", "swells", "swelled", "swollen", "swelling"],
    &["dive", "dives", "dived", "dove", "diving"],
    // --- irregular plurals ---
    &["child", "children"],
    &["man", "men"],
    &["woman", "women"],
    &["person", "people", "persons"],
    &["foot", "feet"],
    &["tooth", "teeth"],
    &["goose", "geese"],
    &["mouse", "mice"],
    &["louse", "lice"],
    &["ox", "oxen"],
    &["penny", "pence", "pennies"],
    &["die", "dice"],
    &["criterion", "criteria"],
    &["phenomenon", "phenomena"],
    &["datum", "data"],
    &["medium", "media"],
    &["bacterium", "bacteria"],
    &["curriculum", "curricula"],
    &["memorandum", "memoranda"],
    &["stratum", "strata"],
    &["analysis", "analyses"],
    &["basis", "bases"],
    &["crisis", "crises"],
    &["thesis", "theses"],
    &["hypothesis", "hypotheses"],
    &["diagnosis", "diagnoses"],
    &["synopsis", "synopses"],
    &["axis", "axes"],
    &["oasis", "oases"],
    &["index", "indices", "indexes"],
    &["appendix", "appendices", "appendixes"],
    &["matrix", "matrices"],
    &["vertex", "vertices"],
    &["formula", "formulae", "formulas"],
    &["cactus", "cacti", "cactuses"],
    &["focus", "foci", "focuses"],
    &["fungus", "fungi", "funguses"],
    &["nucleus", "nuclei", "nucleuses"],
    &["radius", "radii", "radiuses"],
    &["stimulus", "stimuli"],
    &["syllabus", "syllabi", "syllabuses"],
    &["alumnus", "alumni"],
    &["alumna", "alumnae"],
    &["larva", "larvae"],
    &["antenna", "antennae", "antennas"],
    &["quiz", "quizzes"],
    // f / fe -> ves
    &["knife", "knives"],
    &["wife", "wives"],
    &["life", "lives"],
    &["leaf", "leaves"],
    &["half", "halves"],
    &["shelf", "shelves"],
    &["wolf", "wolves"],
    &["thief", "thieves"],
    &["loaf", "loaves"],
    &["calf", "calves"],
    &["scarf", "scarves", "scarfs"],
    &["self", "selves"],
    &["elf", "elves"],
    &["sheaf", "sheaves"],
    &["hoof", "hooves", "hoofs"],
    &["dwarf", "dwarves", "dwarfs"],
    &["wharf", "wharves", "wharfs"],
    // o -> oes
    &["potato", "potatoes"],
    &["tomato", "tomatoes"],
    &["hero", "heroes"],
    &["echo", "echoes"],
    &["torpedo", "torpedoes"],
    &["veto", "vetoes"],
    &["volcano", "volcanoes", "volcanos"],
    &["mosquito", "mosquitoes", "mosquitos"],
    &["tornado", "tornadoes", "tornados"],
    // --- irregular comparatives / superlatives ---
    &["good", "better", "best"],
    &["well", "better", "best"],
    &["bad", "worse", "worst"],
    &["badly", "worse", "worst"],
    &["ill", "worse", "worst"],
    &["far", "farther", "further", "farthest", "furthest"],
    &["little", "less", "least"],
    &["many", "more", "most"],
    &["much", "more", "most"],
    &["old", "older", "elder", "oldest", "eldest"],
    // --- demonstratives & pronouns ---
    &["this", "these"],
    &["that", "those"],
    &["i", "me", "my", "mine", "myself"],
    &["he", "him", "his", "himself"],
    &["she", "her", "hers", "herself"],
    &["we", "us", "our", "ours", "ourselves"],
    &["they", "them", "their", "theirs", "themselves"],
    &["you", "your", "yours", "yourself", "yourselves"],
    &["it", "its", "itself"],
    &["who", "whom", "whose", "whoever", "whomever"],
];
