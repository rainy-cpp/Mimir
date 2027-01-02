//! Pure-Rust SentencePiece Unigram (Viterbi) tokenizer & Metaspace detokenizer
//! reading Hugging Face `tokenizer.json` (used by `Xenova/opus-mt-en-zh` and `zh-en`).
//!
//! Zero C dependencies, zero `unwrap()` / `expect()` / `panic!()`, UTF-8 safe.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use serde::Deserialize;

use crate::error::{AppError, AppResult};

const METASPACE: char = '\u{2581}'; // ▁
const UNK_FALLBACK_SCORE: f64 = -25.0;

#[derive(Debug, Deserialize)]
struct HfTokenizerJson {
    #[serde(default)]
    added_tokens: Vec<HfAddedToken>,
    model: HfUnigramModel,
}

#[derive(Debug, Deserialize)]
struct HfAddedToken {
    id: u32,
    content: String,
}

#[derive(Debug, Deserialize)]
struct HfUnigramModel {
    vocab: Vec<(String, f64)>,
}

/// Loaded MarianMT Unigram vocabulary with longest-piece bound for fast Viterbi DP.
pub struct MarianTokenizer {
    id_to_piece: Vec<String>,
    piece_to_entry: HashMap<String, (u32, f64)>,
    max_piece_bytes: usize,
    pub eos_id: u32,
    pub unk_id: u32,
    pub pad_id: u32,
}

impl MarianTokenizer {
    pub fn from_file(path: &Path) -> AppResult<Self> {
        let file = File::open(path).map_err(|err| {
            AppError::asset(
                "ASSET_OPUS_TOKENIZER_MISSING",
                format!("无法打开翻译分词文件（{}）：{err}", path.display()),
                "请在模型管理页重新下载该离线翻译包",
            )
        })?;
        let reader = BufReader::new(file);
        let parsed: HfTokenizerJson = serde_json::from_reader(reader).map_err(|err| {
            AppError::asset(
                "ASSET_OPUS_TOKENIZER_INVALID",
                format!("解析翻译词表失败：{err}"),
                "请在模型管理页删除后重新下载该离线翻译包",
            )
        })?;

        let vocab_len = parsed.model.vocab.len();
        if vocab_len == 0 {
            return Err(AppError::asset(
                "ASSET_OPUS_TOKENIZER_INVALID",
                "翻译词表为空",
                "请重新下载该离线翻译包",
            ));
        }

        let mut id_to_piece = Vec::with_capacity(vocab_len);
        let mut piece_to_entry = HashMap::with_capacity(vocab_len);
        let mut max_piece_bytes = 1usize;

        for (idx, (piece, score)) in parsed.model.vocab.into_iter().enumerate() {
            let id = idx as u32;
            max_piece_bytes = max_piece_bytes.max(piece.len());
            // Keep first occurrence if any duplicate piece string exists.
            piece_to_entry.entry(piece.clone()).or_insert((id, score));
            id_to_piece.push(piece);
        }

        let mut eos_id = 0u32;
        let mut unk_id = 1u32;
        let mut pad_id = vocab_len.saturating_sub(1) as u32;

        for tok in &parsed.added_tokens {
            match tok.content.as_str() {
                "</s>" => eos_id = tok.id,
                "<unk>" => unk_id = tok.id,
                "<pad>" => pad_id = tok.id,
                _ => {}
            }
        }
        if let Some((id, _)) = piece_to_entry.get("</s>") {
            eos_id = *id;
        }
        if let Some((id, _)) = piece_to_entry.get("<unk>") {
            unk_id = *id;
        }
        if let Some((id, _)) = piece_to_entry.get("<pad>") {
            pad_id = *id;
        }

        Ok(Self {
            id_to_piece,
            piece_to_entry,
            max_piece_bytes,
            eos_id,
            unk_id,
            pad_id,
        })
    }

    /// Encode text into MarianMT token IDs with trailing `eos_id` (`</s>`),
    /// capped at `max_len` tokens (including EOS).
    pub fn encode(&self, text: &str, max_len: usize) -> Vec<i64> {
        let mut ids: Vec<i64> = Vec::new();
        let limit = max_len.saturating_sub(1).max(1);

        // Mirrors Hugging Face pre_tokenizer: WhitespaceSplit + Metaspace('▁', add_prefix_space=true).
        for word in text.split_whitespace() {
            let mut chunk = String::with_capacity(word.len() + METASPACE.len_utf8());
            chunk.push(METASPACE);
            chunk.push_str(word);
            self.viterbi_segment(&chunk, &mut ids, limit);
            if ids.len() >= limit {
                break;
            }
        }

        ids.truncate(limit);
        ids.push(i64::from(self.eos_id));
        ids
    }

    /// Exact Viterbi Unigram DP over UTF-8 character boundaries of `input`.
    fn viterbi_segment(&self, input: &str, out: &mut Vec<i64>, limit: usize) {
        let char_starts: Vec<usize> = input
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(input.len()))
            .collect();
        let n = char_starts.len().saturating_sub(1);
        if n == 0 {
            return;
        }

        let mut best_score = vec![f64::NEG_INFINITY; n + 1];
        let mut best_prev: Vec<usize> = vec![0; n + 1];
        let mut best_tok: Vec<u32> = vec![self.unk_id; n + 1];
        if let Some(first) = best_score.first_mut() {
            *first = 0.0;
        }

        for i in 0..n {
            let base = best_score.get(i).copied().unwrap_or(f64::NEG_INFINITY);
            if !base.is_finite() {
                continue;
            }
            let byte_start = char_starts.get(i).copied().unwrap_or(0);
            let mut matched_any = false;

            for j in (i + 1)..=n {
                let byte_end = char_starts.get(j).copied().unwrap_or(input.len());
                if byte_end.saturating_sub(byte_start) > self.max_piece_bytes {
                    break;
                }
                let Some(sub) = input.get(byte_start..byte_end) else {
                    break;
                };
                if let Some(&(tok_id, score)) = self.piece_to_entry.get(sub) {
                    matched_any = true;
                    let cand = base + score;
                    if cand > best_score.get(j).copied().unwrap_or(f64::NEG_INFINITY) {
                        if let Some(slot) = best_score.get_mut(j) {
                            *slot = cand;
                        }
                        if let Some(slot) = best_prev.get_mut(j) {
                            *slot = i;
                        }
                        if let Some(slot) = best_tok.get_mut(j) {
                            *slot = tok_id;
                        }
                    }
                }
            }

            // Single-char UNK fallback guarantees progress even for unseen code points.
            if !matched_any {
                let cand = base + UNK_FALLBACK_SCORE;
                if cand > best_score.get(i + 1).copied().unwrap_or(f64::NEG_INFINITY) {
                    if let Some(slot) = best_score.get_mut(i + 1) {
                        *slot = cand;
                    }
                    if let Some(slot) = best_prev.get_mut(i + 1) {
                        *slot = i;
                    }
                    if let Some(slot) = best_tok.get_mut(i + 1) {
                        *slot = self.unk_id;
                    }
                }
            }
        }

        // Backtrack token IDs from `n` -> `0`.
        let mut reversed: Vec<i64> = Vec::new();
        let mut cur = n;
        while cur > 0 {
            let tok = best_tok.get(cur).copied().unwrap_or(self.unk_id);
            let prev = best_prev.get(cur).copied().unwrap_or(0);
            reversed.push(i64::from(tok));
            if prev >= cur {
                break;
            }
            cur = prev;
        }
        reversed.reverse();

        for id in reversed {
            if out.len() >= limit {
                break;
            }
            out.push(id);
        }
    }

    /// Decode generated token IDs back into clean text (`Metaspace` -> spaces).
    pub fn decode(&self, token_ids: &[i64], is_chinese_target: bool) -> String {
        let mut raw = String::new();
        for &id in token_ids {
            if id < 0 {
                continue;
            }
            let uid = id as u32;
            if uid == self.eos_id {
                break;
            }
            if uid == self.pad_id {
                continue;
            }
            if let Some(piece) = self.id_to_piece.get(uid as usize) {
                if piece == "<pad>" || piece == "</s>" || piece == "<unk>" {
                    continue;
                }
                raw.push_str(piece);
            }
        }

        let replaced = raw.replace(METASPACE, " ");
        let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
        if is_chinese_target {
            clean_cjk_spacing(&collapsed)
        } else {
            clean_english_punctuation(&collapsed)
        }
    }
}

/// Remove stray spaces between CJK characters / CJK punctuation while keeping
/// spaces between Latin words intact.
fn clean_cjk_spacing(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    for (i, &ch) in chars.iter().enumerate() {
        if ch == ' ' {
            let prev = i.checked_sub(1).and_then(|idx| chars.get(idx)).copied();
            let next = chars.get(i + 1).copied();
            let adjacent_cjk =
                prev.is_some_and(is_cjk_or_punct) || next.is_some_and(is_cjk_or_punct);
            if adjacent_cjk {
                continue;
            }
        }
        out.push(ch);
    }
    out.trim().to_string()
}

fn is_cjk_or_punct(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x303F | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF | 0x3400..=0x4DBF
    )
}

fn clean_english_punctuation(input: &str) -> String {
    let mut out = input.to_string();
    for pat in [" .", " ,", " !", " ?", " ;", " :"] {
        if let Some(punct) = pat.strip_prefix(' ') {
            out = out.replace(pat, punct);
        }
    }
    out.trim().to_string()
}
