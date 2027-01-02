//! Lazy local ONNX syntax parser (`syntax-ud-en` / BERT-mini WordPiece + `ort`).
//!
//! Shares the dynamically loaded `onnxruntime.dll` from `opus_engine::ensure_ort_initialized`.
//! Never loads at startup; auto-evicts on idle; gracefully returns `None` when the model
//! package is missing or incompatible so the caller can fall back to AI or pure-Rust rules.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mimir_core::sentence_structure::{reconcile_chunks_with_sentence, ChunkRole, SentenceChunk};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::TensorRef;
use serde_json::Value;

use crate::features::translation::opus_engine::ensure_ort_initialized;

const MAX_SEQ_LEN: usize = 256;
const SYNTAX_IDLE_TTL: Duration = Duration::from_secs(300);

static SYNTAX_SLOT: OnceLock<Mutex<Option<LoadedSyntaxModel>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<LoadedSyntaxModel>> {
    SYNTAX_SLOT.get_or_init(|| Mutex::new(None))
}

type EncodedSpans = (Vec<i64>, Vec<Option<usize>>, Vec<(usize, usize)>);

struct WordPieceVocab {
    token_to_id: HashMap<String, i64>,
    cls_id: i64,
    sep_id: i64,
    unk_id: i64,
}

impl WordPieceVocab {
    fn from_file(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("打开 vocab.txt 失败：{e}"))?;
        let reader = BufReader::new(file);
        let mut token_to_id = HashMap::new();
        for (idx, line) in reader.lines().enumerate() {
            let token = line.map_err(|e| format!("读取 vocab.txt 失败：{e}"))?;
            let trimmed = token.trim_end_matches(['\r', '\n']);
            if !trimmed.is_empty() {
                token_to_id.insert(trimmed.to_string(), idx as i64);
            }
        }
        let cls_id = token_to_id.get("[CLS]").copied().unwrap_or(101);
        let sep_id = token_to_id.get("[SEP]").copied().unwrap_or(102);
        let unk_id = token_to_id.get("[UNK]").copied().unwrap_or(100);
        if token_to_id.is_empty() {
            return Err("vocab.txt 为空".to_string());
        }
        Ok(Self {
            token_to_id,
            cls_id,
            sep_id,
            unk_id,
        })
    }

    /// Encode whitespace/punctuation-delimited word spans into WordPiece IDs,
    /// returning `(input_ids, word_index_per_token, word_spans)`.
    fn encode_with_spans(&self, sentence: &str) -> EncodedSpans {
        let spans = split_word_spans(sentence);
        let mut ids: Vec<i64> = Vec::with_capacity(spans.len().saturating_mul(2).min(MAX_SEQ_LEN));
        let mut token_to_word: Vec<Option<usize>> = Vec::with_capacity(ids.capacity());

        ids.push(self.cls_id);
        token_to_word.push(None);

        for (w_idx, &(start, end)) in spans.iter().enumerate() {
            let Some(raw_word) = sentence.get(start..end) else {
                continue;
            };
            let lower = raw_word.to_lowercase();
            let pieces = self.tokenize_word(&lower);
            for pid in pieces {
                if ids.len() + 1 >= MAX_SEQ_LEN {
                    break;
                }
                ids.push(pid);
                token_to_word.push(Some(w_idx));
            }
            if ids.len() + 1 >= MAX_SEQ_LEN {
                break;
            }
        }

        ids.push(self.sep_id);
        token_to_word.push(None);
        (ids, token_to_word, spans)
    }

    fn tokenize_word(&self, word: &str) -> Vec<i64> {
        if word.is_empty() {
            return Vec::new();
        }
        if let Some(&id) = self.token_to_id.get(word) {
            return vec![id];
        }
        let chars: Vec<char> = word.chars().collect();
        let mut out = Vec::new();
        let mut start = 0usize;
        while start < chars.len() {
            let mut end = chars.len();
            let mut matched: Option<i64> = None;
            while start < end {
                let Some(slice) = chars.get(start..end) else {
                    break;
                };
                let mut piece = String::with_capacity(slice.len() + 2);
                if start > 0 {
                    piece.push_str("##");
                }
                for &c in slice {
                    piece.push(c);
                }
                if let Some(&id) = self.token_to_id.get(&piece) {
                    matched = Some(id);
                    break;
                }
                end -= 1;
            }
            if let Some(id) = matched {
                out.push(id);
                start = end;
            } else {
                return vec![self.unk_id];
            }
        }
        out
    }
}

fn split_word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut cur_start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let is_word_char = ch.is_alphanumeric() || ch == '\'' || ch == '-';
        if is_word_char {
            if cur_start.is_none() {
                cur_start = Some(idx);
            }
        } else {
            if let Some(s) = cur_start.take() {
                spans.push((s, idx));
            }
            if !ch.is_whitespace() {
                spans.push((idx, idx + ch.len_utf8()));
            }
        }
    }
    if let Some(s) = cur_start {
        spans.push((s, text.len()));
    }
    spans
}

fn parse_label_map(path: &Path) -> HashMap<usize, String> {
    let mut map = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return map;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return map;
    };
    if let Some(arr) = val.as_array() {
        for (i, item) in arr.iter().enumerate() {
            if let Some(s) = item.as_str() {
                map.insert(i, s.to_string());
            }
        }
        return map;
    }
    if let Some(obj) = val.as_object() {
        let candidate = obj
            .get("id2label")
            .or_else(|| obj.get("labels"))
            .or_else(|| obj.get("deprel"))
            .or_else(|| obj.get("roles"))
            .unwrap_or(&val);
        if let Some(arr) = candidate.as_array() {
            for (i, item) in arr.iter().enumerate() {
                if let Some(s) = item.as_str() {
                    map.insert(i, s.to_string());
                }
            }
        } else if let Some(inner) = candidate.as_object() {
            for (k, v) in inner {
                if let (Ok(id), Some(lbl)) = (k.parse::<usize>(), v.as_str()) {
                    map.insert(id, lbl.to_string());
                } else if let Some(id) = v.as_u64() {
                    map.insert(id as usize, k.clone());
                }
            }
        }
    }
    map
}

fn map_label_to_role(label: &str) -> ChunkRole {
    let lower = label.trim().to_ascii_lowercase();
    let base = lower
        .strip_prefix("b-")
        .or_else(|| lower.strip_prefix("i-"))
        .unwrap_or(lower.as_str());
    let head = base.split(':').next().unwrap_or(base);
    match head {
        "nsubj" | "csubj" | "expl" | "subject" | "subj" => ChunkRole::Subject,
        "root" | "cop" | "aux" | "predicate" | "verb" | "xcomp" | "ccomp" => ChunkRole::Predicate,
        "obj" | "iobj" | "dobj" | "object" => ChunkRole::Object,
        "advmod" | "advcl" | "obl" | "adverbial" | "parataxis" => ChunkRole::Adverbial,
        "cc" | "mark" | "case" | "connector" | "conj" => ChunkRole::Connector,
        "amod" | "acl" | "nmod" | "det" | "nummod" | "compound" | "appos" | "attributive" => {
            ChunkRole::Attributive
        }
        _ => ChunkRole::parse_loose(base),
    }
}

fn role_brief_note(role: ChunkRole) -> &'static str {
    match role {
        ChunkRole::Subject => "主语",
        ChunkRole::Predicate => "谓语核心",
        ChunkRole::Object => "宾语 / 补语",
        ChunkRole::Attributive => "定语修饰",
        ChunkRole::Adverbial => "状语 / 从句",
        ChunkRole::Connector => "连接词 / 引导词",
    }
}

struct LoadedSyntaxModel {
    model_dir: PathBuf,
    vocab: WordPieceVocab,
    labels: HashMap<usize, String>,
    session: Session,
    has_token_type_ids: bool,
    last_used_at: Instant,
}

impl LoadedSyntaxModel {
    fn load(model_dir: &Path, resources_dir: &Path) -> Result<Self, String> {
        ensure_ort_initialized(resources_dir).map_err(|e| e.to_string())?;
        let onnx_path =
            find_onnx_file(model_dir).ok_or_else(|| "未找到 .onnx 模型文件".to_string())?;
        let vocab_path = [
            model_dir.join("tokenizer").join("vocab.txt"),
            model_dir.join("vocab.txt"),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "未找到 tokenizer/vocab.txt".to_string())?;

        let vocab = WordPieceVocab::from_file(&vocab_path)?;
        let labels = parse_label_map(&model_dir.join("labels.json"));
        let session = Session::builder()
            .map_err(|e| format!("创建句法 ONNX SessionBuilder 失败：{e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("配置句法 ONNX 优化级别失败：{e}"))?
            .with_intra_threads(2)
            .map_err(|e| format!("配置句法 ONNX 线程数失败：{e}"))?
            .commit_from_file(&onnx_path)
            .map_err(|e| format!("加载句法 ONNX 模型失败：{e}"))?;

        let has_token_type_ids = session
            .inputs
            .iter()
            .any(|inp| inp.name == "token_type_ids");

        Ok(Self {
            model_dir: model_dir.to_path_buf(),
            vocab,
            labels,
            session,
            has_token_type_ids,
            last_used_at: Instant::now(),
        })
    }

    fn infer_chunks(&mut self, sentence: &str) -> Result<Vec<SentenceChunk>, String> {
        self.last_used_at = Instant::now();
        let (input_ids, token_to_word, spans) = self.vocab.encode_with_spans(sentence);
        let seq_len = input_ids.len();
        if seq_len < 3 || spans.is_empty() {
            return Err("句子词元不足".to_string());
        }

        let attention_mask = vec![1i64; seq_len];
        let token_type_ids = vec![0i64; seq_len];

        let mut inputs: Vec<(&str, SessionInputValue<'_>)> = Vec::with_capacity(3);
        inputs.push((
            "input_ids",
            TensorRef::from_array_view(([1usize, seq_len], input_ids.as_slice()))
                .map_err(|e| format!("构造 input_ids 失败：{e}"))?
                .into(),
        ));
        inputs.push((
            "attention_mask",
            TensorRef::from_array_view(([1usize, seq_len], attention_mask.as_slice()))
                .map_err(|e| format!("构造 attention_mask 失败：{e}"))?
                .into(),
        ));
        if self.has_token_type_ids {
            inputs.push((
                "token_type_ids",
                TensorRef::from_array_view(([1usize, seq_len], token_type_ids.as_slice()))
                    .map_err(|e| format!("构造 token_type_ids 失败：{e}"))?
                    .into(),
            ));
        }

        let outputs = self
            .session
            .run(inputs)
            .map_err(|e| format!("句法 ONNX 推理失败：{e}"))?;

        // Pick first 3-D float tensor `[1, seq_len, num_labels]` (token logits / deprel logits).
        let mut word_roles: Vec<Option<ChunkRole>> = vec![None; spans.len()];
        let mut decoded_any = false;
        for (_, out_val) in outputs.iter() {
            let Ok((shape, data)) = out_val.try_extract_tensor::<f32>() else {
                continue;
            };
            if shape.len() != 3 {
                continue;
            }
            let out_seq = shape
                .get(1)
                .and_then(|&d| usize::try_from(d).ok())
                .unwrap_or(0);
            let num_classes = shape
                .get(2)
                .and_then(|&d| usize::try_from(d).ok())
                .unwrap_or(0);
            if out_seq < seq_len || num_classes < 2 {
                continue;
            }
            for (tok_idx, maybe_w) in token_to_word.iter().enumerate() {
                let Some(w_idx) = *maybe_w else {
                    continue;
                };
                if word_roles.get(w_idx).is_some_and(Option::is_some) {
                    continue;
                }
                let offset = tok_idx.saturating_mul(num_classes);
                let Some(logits) = data.get(offset..offset.saturating_add(num_classes)) else {
                    continue;
                };
                let mut best_id = 0usize;
                let mut best_score = f32::NEG_INFINITY;
                for (cid, &score) in logits.iter().enumerate() {
                    if score > best_score {
                        best_score = score;
                        best_id = cid;
                    }
                }
                if let Some(label) = self.labels.get(&best_id) {
                    if let Some(slot) = word_roles.get_mut(w_idx) {
                        *slot = Some(map_label_to_role(label));
                        decoded_any = true;
                    }
                }
            }
            if decoded_any {
                break;
            }
        }
        drop(outputs);

        if !decoded_any {
            return Err("句法 ONNX 输出未匹配已知标签映射".to_string());
        }

        let chunks = merge_word_roles_to_chunks(sentence, &spans, &word_roles);
        if chunks.is_empty() {
            return Err("句法 ONNX 未产生有效成分分块".to_string());
        }
        Ok(reconcile_chunks_with_sentence(sentence, chunks))
    }
}

fn merge_word_roles_to_chunks(
    sentence: &str,
    spans: &[(usize, usize)],
    roles: &[Option<ChunkRole>],
) -> Vec<SentenceChunk> {
    let mut chunks: Vec<SentenceChunk> = Vec::new();
    let mut cur_role: Option<ChunkRole> = None;
    let mut cur_start = 0usize;
    let mut cur_end = 0usize;

    for (idx, &(s, e)) in spans.iter().enumerate() {
        let role = roles
            .get(idx)
            .and_then(|r| *r)
            .unwrap_or_else(|| cur_role.unwrap_or(ChunkRole::Attributive));
        match cur_role {
            Some(prev) if prev == role => {
                cur_end = e;
            }
            Some(prev) => {
                if let Some(text) = sentence.get(cur_start..cur_end) {
                    chunks.push(SentenceChunk {
                        text: text.to_string(),
                        role: prev,
                        note: role_brief_note(prev).to_string(),
                        foldable: prev.collapsible_in_backbone(),
                    });
                }
                cur_role = Some(role);
                cur_start = cur_end;
                cur_end = e;
            }
            None => {
                cur_role = Some(role);
                cur_start = s;
                cur_end = e;
            }
        }
    }

    if let Some(last_role) = cur_role {
        if let Some(text) = sentence.get(cur_start..sentence.len()) {
            chunks.push(SentenceChunk {
                text: text.to_string(),
                role: last_role,
                note: role_brief_note(last_role).to_string(),
                foldable: last_role.collapsible_in_backbone(),
            });
        }
    }

    chunks
}

fn find_onnx_file(dir: &Path) -> Option<PathBuf> {
    let preferred = dir.join("model_int8.onnx");
    if preferred.is_file() {
        return Some(preferred);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_file() && p.extension().and_then(|x| x.to_str()) == Some("onnx"))
}

/// Attempt local ONNX inference inside a blocking worker thread.
/// Returns `None` cleanly on any missing file or runtime incompatibility so caller falls back.
pub async fn analyze_with_local_onnx(
    models_dir: &Path,
    resources_dir: &Path,
    sentence: &str,
) -> Option<Vec<SentenceChunk>> {
    let model_dir = models_dir.join("syntax-ud-en");
    find_onnx_file(&model_dir)?;
    let res_dir = resources_dir.to_path_buf();
    let sentence_owned = sentence.to_string();

    tokio::task::spawn_blocking(move || {
        let mut guard = slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let needs_load = match guard.as_ref() {
            Some(loaded) => loaded.model_dir != model_dir,
            None => true,
        };
        if needs_load {
            match LoadedSyntaxModel::load(&model_dir, &res_dir) {
                Ok(loaded) => *guard = Some(loaded),
                Err(err) => {
                    log::warn!("本地句法 ONNX 模型加载失败，将自动回退：{err}");
                    return None;
                }
            }
        }
        let model = guard.as_mut()?;
        match model.infer_chunks(&sentence_owned) {
            Ok(chunks) => Some(chunks),
            Err(err) => {
                log::warn!("本地句法 ONNX 推理失败，将自动回退：{err}");
                None
            }
        }
    })
    .await
    .ok()
    .flatten()
}

/// Evict resident syntax ONNX session after idle TTL (or explicitly on shutdown).
pub fn evict_syntax_if_idle() -> bool {
    if let Ok(mut guard) = slot().try_lock() {
        let expired = guard
            .as_ref()
            .is_some_and(|m| m.last_used_at.elapsed() >= SYNTAX_IDLE_TTL);
        if expired {
            *guard = None;
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_spans_and_label_mapping_reconstruct_sentence() {
        let s = "Although urbanization accelerates growth, rural communities face pressure.";
        let spans = split_word_spans(s);
        assert!(spans.len() >= 10);
        assert_eq!(map_label_to_role("nsubj"), ChunkRole::Subject);
        assert_eq!(map_label_to_role("B-ROOT"), ChunkRole::Predicate);
        assert_eq!(map_label_to_role("advcl:when"), ChunkRole::Adverbial);

        let roles = vec![Some(ChunkRole::Connector); spans.len()];
        let chunks = merge_word_roles_to_chunks(s, &spans, &roles);
        let merged = reconcile_chunks_with_sentence(s, chunks);
        let rebuilt: String = merged.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(rebuilt, s);
    }
}
