//! 离线发音评估服务：ASR 转写文本 + 目标句 → 音素级对比报告。
//!
//! 数据流（docs/07.md 口语模块）：
//! 1. 从目标句与识别文本中抽取英文单词（小写、去标点、保留词内 `'`/`-`）；
//! 2. 查本地 ECDICT-lite 取得音标（美音优先、英音兜底），规范化后经
//!    [`tokenize_ipa`] 切成音素 token；
//!    - 词典未收录的单词按“缩写/所有格回退”尝试拆分（`hasn't → has + not`、
//!      `student's → student`、`she'll → she + will`、`well-known → well + known`）；
//!      仍无法拆分时整词跳过（不参与对比，也不会让评估失败）；
//! 3. [`diff_word_phonemes`] 做词感知的音素编辑距离对齐，得到 tokens / score /
//!    error_tags；
//! 4. 用 [`decode_wav_mono_16k`] 解码录音并调用 [`extract_pitch_curve`] 提取用户
//!    音高曲线（归一化 0–1、≤120 点）；WAV 解码失败只降级为空曲线，不影响文本评分；
//! 5. 组装 [`PronunciationReport`]，**不写数据库**（由 `speaking_service` 负责持久化）。
//!
//! 关于 ECDICT-lite 音标：真实词库大量使用西里尔字母 `ә`（U+04D9）表示 /ə/、
//! `є` 表示 /e/，并用 ASCII `:` 表示长音。这些字符不在音素 tokenizer 的 IPA 字母表
//! 里，所以本模块在切分前先做等价规范化（`ә→ə`、`є→e`、`ε→ɛ`、`:`→`ː`），并取
//! 逗号/分号分隔的第一个读音变体，避免多读音互相污染。
//!
//! 本模块完全同步、无网络、不持久化；调用方（`speaking_service`）应把它放进
//! `tokio::task::spawn_blocking`。

use crate::core::phoneme_diff::{diff_word_phonemes, tokenize_ipa};
use crate::core::pitch_analyzer::extract_pitch_curve;
use crate::error::{AppError, AppResult};
use crate::models::PronunciationReport;
use crate::services::asr::{decode_wav_mono_16k, TARGET_SAMPLE_RATE};
use crate::services::dict_service::{lemma_candidates, DictService, WordEntry};

/// 目标句允许的最大字符数（`trim` 后按 Unicode 字符计）。
pub const MAX_TARGET_CHARS: usize = 500;

/// 用已识别的转写文本生成完整发音报告（纯离线，同步，不写数据库）。
///
/// 分数由 [`diff_word_phonemes`] 给出（`matched / max(expected, actual) * 100`，
/// 保留 1 位小数，范围 `0.0..=100.0`）；本函数不修改分数、tokens 或 error_tags。
///
/// 参数：
/// - `target_text`：用户要朗读的目标句；`trim` 后必须非空且不超过 500 字符；
/// - `transcript`：离线 ASR（或测试）得到的识别文本；允许带首尾空白；
/// - `wav_bytes`：本次录音的 WAV 字节（用于音高曲线；解码失败只降级为空曲线）；
/// - `dict`：本地 ECDICT-lite 词典服务（只读查询）。
///
/// 错误：
/// - `VALIDATION_ERROR: 练习文本不能为空…` / `练习文本过长…`：目标句非法；
/// - `VALIDATION_ERROR: 目标句中没有可评估的英文单词…`：目标句里没有任何能在
///   词典中解析出音素的英文单词；
/// - `ASR_EMPTY: 没有识别到清晰的英语语音…`：转写为空，或其中的英文单词都无法
///   在词典中解析出音素。
///
/// 说明：
/// - `expected_ipa` / `actual_ipa` 为可读 IPA 字符串（每个可评估单词一组、组间
///   以空格分隔，如 `θɪŋk ðɪs`）；缩写回退拆分后的各段各算一组；
/// - `user_pitch_curve` 由 YIN 提取，已由 `pitch_analyzer` 归一化并降到 ≤120 点；
///   `ref_pitch_curve` 恒为 `None`（当前不提供参考音高）；
/// - `recognized_text` 为 `transcript.trim()` 原样文本；`target_text` 为
///   `target_text.trim()` 原样文本。
pub fn build_report_from_transcript(
    target_text: &str,
    transcript: &str,
    wav_bytes: &[u8],
    dict: &DictService,
) -> AppResult<PronunciationReport> {
    let target = target_text.trim();
    if target.is_empty() {
        return Err(AppError::validation(
            "练习文本不能为空，请先输入或选择要练习的英文句子",
        ));
    }
    let target_chars = target.chars().count();
    if target_chars > MAX_TARGET_CHARS {
        return Err(AppError::validation(format!(
            "练习文本过长（最多 {MAX_TARGET_CHARS} 个字符），请缩短后重试"
        )));
    }

    let recognized_text = transcript.trim();

    // 1) 目标句：抽取英文单词 → 查词典/规范化 → 音素向量。
    let target_words = extract_english_words(target);
    let expected_words = resolve_words(&target_words, dict);
    if expected_words.is_empty() {
        return Err(AppError::validation(
            "目标句中没有可评估的英文单词，请确认练习文本包含词典收录的英文单词",
        ));
    }

    // 2) 识别文本：同样的抽取与解析规则；空转写或全部无法解析 → ASR_EMPTY。
    let recognized_words = extract_english_words(recognized_text);
    let actual_words = resolve_words(&recognized_words, dict);
    if actual_words.is_empty() {
        return Err(AppError::coded(
            "ASR_EMPTY",
            "没有识别到清晰的英语语音，请靠近麦克风并重新朗读一遍目标句",
        ));
    }

    // 3) 词感知音素对齐（tokens / score / error_tags 均由 core 纯函数给出）。
    let diff = diff_word_phonemes(&expected_words, &actual_words);

    // 4) 可读 IPA 串：每个词内音素直接拼接，词间/回退拆分出的各段之间用空格分隔。
    let expected_ipa = join_phonemes(&expected_words);
    let actual_ipa = join_phonemes(&actual_words);

    // 5) 音高曲线：解码失败或音频过短/静音时降级为空曲线，绝不让整个评估失败。
    let user_pitch_curve = extract_user_pitch_curve(wav_bytes);

    Ok(PronunciationReport {
        target_text: target.to_string(),
        score: diff.score,
        tokens: diff.tokens,
        error_tags: diff.error_tags,
        user_pitch_curve,
        ref_pitch_curve: None,
        recognized_text: recognized_text.to_string(),
        expected_ipa,
        actual_ipa,
    })
}

// ---------------------------------------------------------------------------
// Pitch curve
// ---------------------------------------------------------------------------

/// 解码 WAV（16 kHz 单声道）并提取用户音高曲线；任何 WAV 解码错误都降级为空曲线。
fn extract_user_pitch_curve(wav_bytes: &[u8]) -> Vec<f32> {
    match decode_wav_mono_16k(wav_bytes) {
        Ok(samples) => extract_pitch_curve(&samples, TARGET_SAMPLE_RATE),
        Err(_) => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Word extraction (pure text → lowercase English words)
// ---------------------------------------------------------------------------

/// 从任意文本中抽取英文单词：
/// - 仅 ASCII 字母构成单词，统一转小写；数字、标点、中文等一律作为分隔符；
/// - 词内撇号（含弯撇号 `’`）与连字符保留：`don't`、`student's`、`well-known`；
/// - 词首/词尾的撇号与连字符被去掉：`'hello'` → `hello`、`students'` → `students`；
/// - 不做词典过滤（由 [`resolve_words`] 负责）。
fn extract_english_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        let mapped = normalize_apostrophe(ch);
        if mapped.is_ascii_alphabetic() {
            current.push(mapped.to_ascii_lowercase());
        } else if mapped == '\'' || mapped == '-' {
            current.push(mapped);
        } else {
            flush_word(&mut current, &mut words);
        }
    }
    flush_word(&mut current, &mut words);
    words
}

fn normalize_apostrophe(ch: char) -> char {
    match ch {
        '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{02BC}' | '\u{FF07}' | '\u{2032}' => '\'',
        other => other,
    }
}

fn flush_word(current: &mut String, out: &mut Vec<String>) {
    if current.is_empty() {
        return;
    }
    let trimmed = current.trim_matches(|ch| ch == '\'' || ch == '-');
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    current.clear();
}

// ---------------------------------------------------------------------------
// Dictionary lookup + phonetic normalisation
// ---------------------------------------------------------------------------

/// 把一个查询词解析成一组（或按缩写/连字符拆分出的多组）音素向量。
///
/// 顺序：
/// 1. 整词查词典（`DictService::lookup` 自带安全词形还原，含 `'s` 去尾等）；
/// 2. 连字符复合词逐段查词（`well-known → well + known`），全部命中才采用；
/// 3. 缩写/所有格展开（`hasn't → has + not`、`she'll → she + will`、
///    `you'd → you + would` …），全部展开段命中才采用；
/// 4. 其他含撇号的词按撇号拆段查词（`y'all → y + all`），全部命中才采用；
/// 5. 仍无法解析 → 空（整词跳过，不参与音素对比）。
fn resolve_word(word: &str, dict: &DictService) -> Vec<Vec<String>> {
    // 1) 整词优先（ECDICT 收录了大量缩写：don't / I'm / it's / o'clock …）。
    if let Some(tokens) = lookup_direct(word, dict) {
        return vec![tokens];
    }

    let lower = word.to_ascii_lowercase();

    // 2) 连字符复合词：逐段查词。
    if lower.contains('-') {
        if let Some(parts) = resolve_parts(lower.split('-'), dict) {
            return parts;
        }
    }

    // 3) 缩写 / 所有格回退：展开后每段都必须能在词典中解析出音素。
    if let Some(candidates) = contraction_parts(&lower) {
        if let Some(parts) = resolve_parts(candidates.iter().map(String::as_str), dict) {
            return parts;
        }
    }

    // 4) 其他含撇号的词（如 y'all、rock'n'roll）：按撇号拆段，全部命中才采用。
    if lower.contains('\'') {
        if let Some(parts) = resolve_parts(lower.split('\''), dict) {
            return parts;
        }
    }

    // 5) 无法解析：整词跳过。
    Vec::new()
}

fn resolve_words(words: &[String], dict: &DictService) -> Vec<Vec<String>> {
    let mut resolved = Vec::new();
    for word in words {
        resolved.extend(resolve_word(word, dict));
    }
    resolved
}

/// 逐段直接查词；任何一段无法解析出音素则整体返回 `None`（避免只保留半个词）。
fn resolve_parts<'a>(
    parts: impl Iterator<Item = &'a str>,
    dict: &DictService,
) -> Option<Vec<Vec<String>>> {
    let mut resolved = Vec::new();
    for part in parts {
        let part = part.trim_matches(|ch| ch == '\'' || ch == '-');
        if part.is_empty() {
            continue;
        }
        let tokens = lookup_direct(part, dict)?;
        resolved.push(tokens);
    }
    if resolved.is_empty() {
        None
    } else {
        Some(resolved)
    }
}

/// 缩写 → 展开词序列（均为小写、不含撇号）；不是可识别的缩写时返回 `None`。
///
/// - `n't` → `[base, "not"]`（`hasn't → has + not` 等；词典已收录的 `don't` 等
///   在整词查询阶段就会命中，不会走到这里）；
/// - `'s` → `[base]`（所有格 / is / has 的轻读附着，不额外加 /ɛs/ 音节）；
/// - `'re` → `[base, "are"]`、`'ve` → `[base, "have"]`、`'ll` → `[base, "will"]`、
///   `'d` → `[base, "would"]`；
/// - 其余含撇号的词 → 按撇号拆分的非空段（至少两段）。
fn contraction_parts(lower: &str) -> Option<Vec<String>> {
    if let Some(base) = lower.strip_suffix("n't") {
        if !base.is_empty() {
            return Some(vec![base.to_string(), "not".to_string()]);
        }
    }
    for suffix in ["'s", "'re", "'ve", "'ll", "'d"] {
        if let Some(base) = lower.strip_suffix(suffix) {
            if base.is_empty() {
                continue;
            }
            let mut parts = vec![base.to_string()];
            let expansions: &[&str] = match suffix {
                "'s" => &[],
                "'re" => &["are"],
                "'ve" => &["have"],
                "'ll" => &["will"],
                "'d" => &["would"],
                _ => &[],
            };
            parts.extend(expansions.iter().map(|extra| (*extra).to_string()));
            return Some(parts);
        }
    }
    if lower.contains('\'') {
        let parts: Vec<String> = lower
            .split('\'')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect();
        if parts.len() >= 2 {
            return Some(parts);
        }
    }
    None
}

/// 直接查词并把音标转成音素 token；查不到、音标为空或无法切出任何音素时返回 `None`。
///
/// 真实 ECDICT-lite 中少数词条（如 `books`、`he's`）存在但音标为空；此时复用
/// `dict_service::lemma_candidates` 的安全词形还原（`books → book` 等）再查一次，
/// 避免把本可评估的常见词误跳过。
fn lookup_direct(word: &str, dict: &DictService) -> Option<Vec<String>> {
    let candidate = word
        .trim()
        .trim_matches(|ch| ch == '\'' || ch == '-')
        .to_ascii_lowercase();
    if candidate.is_empty() {
        return None;
    }
    if let Ok(entry) = dict.lookup(&candidate) {
        if let Some(tokens) = entry_tokens(&entry) {
            return Some(tokens);
        }
    }
    for lemma in lemma_candidates(&candidate) {
        if let Ok(entry) = dict.lookup(&lemma) {
            if let Some(tokens) = entry_tokens(&entry) {
                return Some(tokens);
            }
        }
    }
    None
}

/// 把词典词条的音标（美音优先、英音兜底）规范化为音素 token。
fn entry_tokens(entry: &WordEntry) -> Option<Vec<String>> {
    let ipa = [entry.phonetic_us.as_str(), entry.phonetic_uk.as_str()]
        .into_iter()
        .find_map(normalize_ipa)?;
    let tokens = tokenize_ipa(&ipa);
    if tokens.is_empty() {
        None
    } else {
        Some(tokens)
    }
}

/// 把 ECDICT-lite 音标规范化为 `tokenize_ipa` 可识别的 IPA：
/// - 去掉外层 `/.../`、`[...]` 与首尾空白；
/// - 多读音只取第一个（按 `,` / `;` 分隔）；
/// - 西里尔 `ә` → `ə`、`є` → `e`；希腊 `ε` → `ɛ`；ASCII `:` → 长音符 `ː`。
///
/// 返回 `None` 表示没有可用音标。`tokenize_ipa` 会忽略剩余的重音符号、`.`、`^`
/// 等非音素字符。
fn normalize_ipa(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let first_variant = trimmed
        .split([',', ';'])
        .map(str::trim)
        .find(|variant| !variant.is_empty())?;
    let cleaned = strip_ipa_wrappers(first_variant);
    if cleaned.is_empty() {
        return None;
    }

    let mut out = String::with_capacity(cleaned.len() + 4);
    for ch in cleaned.chars() {
        match ch {
            // ECDICT-lite（源自旧版 ECDICT）用西里尔字母表示部分音素。
            '\u{04D9}' | '\u{04D8}' => out.push('\u{0259}'), // ә → ə
            '\u{0454}' | '\u{0404}' => out.push('e'),        // є → e（there /ðєә/ → /ðeə/）
            '\u{03B5}' | '\u{0395}' => out.push('\u{025B}'), // ε → ɛ
            ':' => out.push('\u{02D0}'),                     // ASCII 冒号 → 长音符 ː
            other => out.push(other),
        }
    }
    let normalized = strip_ipa_wrappers(&out);
    if normalized.is_empty() {
        return None;
    }
    Some(normalized)
}

fn strip_ipa_wrappers(text: &str) -> String {
    text.trim()
        .trim_matches(|ch| matches!(ch, '/' | '[' | ']'))
        .trim()
        .to_string()
}

/// 可读 IPA 串：词内音素直接拼接，词间（含缩写/复合词拆分出的段）以空格分隔。
fn join_phonemes(words: &[Vec<String>]) -> String {
    words
        .iter()
        .map(|tokens| tokens.concat())
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
