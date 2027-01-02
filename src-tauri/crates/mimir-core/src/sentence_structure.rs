//! Pure functional sentence-structure representation for long-sentence breakdown
//! (「句式分析」: Subject / Predicate / Object / Attributive / Adverbial / Connector).
//!
//! Compile-time boundary guarantee:
//! - Zero filesystem I/O
//! - Zero SQLite / database access
//! - Zero Tauri runtime dependency
//! - Zero `unwrap()`, `expect()`, `panic!()`, or bare indexing/slicing

use serde::{Deserialize, Serialize};

/// Six syntactic roles highlighted with low-saturation flat colors in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkRole {
    /// 主语 (nsubj / csubj) — kept visible in backbone mode.
    Subject,
    /// 谓语 (ROOT verb + auxiliaries/negation) — kept visible in backbone mode.
    Predicate,
    /// 宾语 / 表语 (obj / iobj / xcomp / complement) — kept visible in backbone mode.
    Object,
    /// 定语 / 定语从句 (acl:relcl / participle / long post-modifier) — folded in backbone mode.
    Attributive,
    /// 状语 / 状语从句 (advcl / obl / prepositional phrase) — folded in backbone mode.
    Adverbial,
    /// 连接词 / 插入语 / 同位语 — lightweight connectors kept visible.
    Connector,
}

impl ChunkRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Subject => "subject",
            Self::Predicate => "predicate",
            Self::Object => "object",
            Self::Attributive => "attributive",
            Self::Adverbial => "adverbial",
            Self::Connector => "connector",
        }
    }

    pub fn zh_label(self) -> &'static str {
        match self {
            Self::Subject => "主语",
            Self::Predicate => "谓语",
            Self::Object => "宾语",
            Self::Attributive => "定语",
            Self::Adverbial => "状语",
            Self::Connector => "连接",
        }
    }

    /// Whether this chunk stays visible when「只看主干」is turned on.
    pub fn is_backbone(self) -> bool {
        matches!(self, Self::Subject | Self::Predicate | Self::Object)
    }

    /// Whether this chunk collapses to a compact pill (e.g. `[定语]`, `[状语]`) in backbone mode.
    pub fn collapsible_in_backbone(self) -> bool {
        matches!(self, Self::Attributive | Self::Adverbial)
    }

    /// Parse role strings coming from UD dependency models or LLM JSON outputs.
    pub fn parse_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "subject" | "subj" | "nsubj" | "csubj" | "主语" => Self::Subject,
            "predicate" | "pred" | "verb" | "root" | "谓语" => Self::Predicate,
            "object" | "obj" | "iobj" | "xcomp" | "complement" | "宾语" | "表语" => {
                Self::Object
            }
            "attributive" | "attr" | "acl" | "acl:relcl" | "relcl" | "amod" | "定语" | "定从" => {
                Self::Attributive
            }
            "adverbial" | "adv" | "advcl" | "obl" | "advmod" | "状语" | "状从" => {
                Self::Adverbial
            }
            "connector" | "conj" | "cc" | "mark" | "appos" | "连接" | "插入语" => {
                Self::Connector
            }
            _ => Self::Connector,
        }
    }
}

/// Ordered chunk rendered verbatim in sequence to reconstruct the original sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentenceChunk {
    pub text: String,
    pub role: ChunkRole,
    /// Short plain-Chinese note explaining what this chunk does (e.g. "定语从句 · 修饰 species").
    #[serde(default)]
    pub note: String,
    /// Optional fold override for long parentheticals / appositives.
    #[serde(default)]
    pub foldable: bool,
}

impl SentenceChunk {
    pub fn is_folded_in_backbone(&self) -> bool {
        self.role.collapsible_in_backbone() || (self.role == ChunkRole::Connector && self.foldable)
    }
}

/// View item emitted by [`project_backbone_view`] when「只看主干」is toggled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BackboneViewItem {
    Chunk {
        index: usize,
        chunk: SentenceChunk,
    },
    Collapsed {
        index: usize,
        label: String,
        role: ChunkRole,
        original_text: String,
    },
}

/// Normalize a sentence for deduplication and SHA-256 caching.
pub fn normalize_sentence_for_hash(input: &str) -> String {
    input
        .trim()
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Verify and normalize AI/UD chunks so concatenating them reconstructs the original
/// sentence without dropping words or punctuation. If gaps exist or the chunk list is
/// empty, gracefully repairs or falls back to [`split_sentence_rule_based`].
pub fn reconcile_chunks_with_sentence(
    sentence: &str,
    raw_chunks: Vec<SentenceChunk>,
) -> Vec<SentenceChunk> {
    let clean = sentence.trim();
    if clean.is_empty() {
        return Vec::new();
    }
    let filtered: Vec<SentenceChunk> = raw_chunks
        .into_iter()
        .filter(|c| !c.text.is_empty())
        .map(|mut c| {
            if (c.role == ChunkRole::Connector && c.text.split_whitespace().count() >= 5)
                || c.role.collapsible_in_backbone()
            {
                c.foldable = true;
            }
            c
        })
        .collect();

    if filtered.is_empty() {
        return split_sentence_rule_based(clean);
    }

    let joined_alpha: String = filtered
        .iter()
        .flat_map(|c| c.text.chars())
        .filter(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    let orig_alpha: String = clean
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();

    if joined_alpha == orig_alpha {
        // Re-align exact whitespace between chunks from the original sentence if needed.
        align_chunk_spacing(clean, filtered)
    } else {
        split_sentence_rule_based(clean)
    }
}

fn align_chunk_spacing(original: &str, mut chunks: Vec<SentenceChunk>) -> Vec<SentenceChunk> {
    let reconstructed: String = chunks.iter().map(|c| c.text.as_str()).collect();
    if reconstructed == original {
        return chunks;
    }
    // Check if adding a single space between adjacent word chunks fixes it.
    let mut cursor = 0usize;
    for chunk in &mut chunks {
        let trimmed = chunk.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = original.get(cursor..) {
            if let Some(rel) = rest.find(trimmed) {
                let prefix = rest.get(..rel).unwrap_or("");
                let new_text = format!("{prefix}{trimmed}");
                cursor = cursor.saturating_add(rel).saturating_add(trimmed.len());
                chunk.text = new_text;
            }
        }
    }
    if cursor < original.len() {
        if let (Some(tail), Some(last)) = (original.get(cursor..), chunks.last_mut()) {
            last.text.push_str(tail);
        }
    }
    chunks
}

/// Project chunks into backbone view items:
/// - Keeps `Subject`, `Predicate`, `Object`, and lightweight `Connector` visible;
/// - Collapses `Attributive`, `Adverbial`, and long parenthetical connectors.
pub fn project_backbone_view(chunks: &[SentenceChunk]) -> Vec<BackboneViewItem> {
    chunks
        .iter()
        .enumerate()
        .map(|(index, chunk)| {
            if chunk.is_folded_in_backbone() {
                BackboneViewItem::Collapsed {
                    index,
                    label: format!("[{}]", chunk.role.zh_label()),
                    role: chunk.role,
                    original_text: chunk.text.clone(),
                }
            } else {
                BackboneViewItem::Chunk {
                    index,
                    chunk: chunk.clone(),
                }
            }
        })
        .collect()
}

/// Deterministic zero-dependency heuristic splitter used by the offline UD/rule
/// fallback so every long sentence breaks down cleanly even before downloading
/// an ONNX model or configuring an LLM API key.
pub fn split_sentence_rule_based(sentence: &str) -> Vec<SentenceChunk> {
    let trimmed = sentence.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let raw_segments = split_by_clause_boundaries(trimmed);
    let mut chunks: Vec<SentenceChunk> = Vec::new();

    for seg in raw_segments {
        let lower = seg.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if is_adverbial_clause(&lower) {
            chunks.push(SentenceChunk {
                text: seg,
                role: ChunkRole::Adverbial,
                note: "状语部分 · 补充时间、条件、原因或范围".to_string(),
                foldable: true,
            });
        } else if is_attributive_clause(&lower) {
            chunks.push(SentenceChunk {
                text: seg,
                role: ChunkRole::Attributive,
                note: "定语从句 · 修饰前面的名词".to_string(),
                foldable: true,
            });
        } else if is_connector_segment(&lower) {
            let foldable = seg.split_whitespace().count() >= 5;
            chunks.push(SentenceChunk {
                text: seg,
                role: ChunkRole::Connector,
                note: "连接 / 插入成分".to_string(),
                foldable,
            });
        } else {
            chunks.extend(split_simple_svo(&seg));
        }
    }

    if chunks.is_empty() {
        vec![SentenceChunk {
            text: trimmed.to_string(),
            role: ChunkRole::Subject,
            note: "主干内容".to_string(),
            foldable: false,
        }]
    } else {
        chunks
    }
}

fn split_by_clause_boundaries(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;

    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0usize;
    while let Some(&(byte_idx, ch)) = chars.get(i) {
        if matches!(ch, ',' | ';' | '—' | '–') {
            let end = byte_idx + ch.len_utf8();
            if let Some(piece) = text.get(start..end) {
                parts.push(piece.to_string());
            }
            start = end;
        }
        i += 1;
    }
    if start < text.len() {
        if let Some(tail) = text.get(start..) {
            parts.push(tail.to_string());
        }
    }

    // Further split segments containing inline `which / who / that` relative markers.
    let mut refined: Vec<String> = Vec::new();
    for part in parts {
        let mut split_done = false;
        for marker in [" which ", " who ", " whose ", " where "] {
            let lower = part.to_ascii_lowercase();
            if let Some(pos) = lower.find(marker) {
                if pos >= 6 {
                    let left = part.get(..pos).unwrap_or("");
                    let right = part.get(pos..).unwrap_or("");
                    refined.push(left.to_string());
                    refined.push(right.to_string());
                    split_done = true;
                    break;
                }
            }
        }
        if !split_done {
            refined.push(part);
        }
    }
    refined
}

fn is_adverbial_clause(lower: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "although ",
        "though ",
        "while ",
        "whereas ",
        "because ",
        "since ",
        "unless ",
        "if ",
        "when ",
        "before ",
        "after ",
        "once ",
        "in order to ",
        "despite ",
        "in spite of ",
        "compared with ",
        "compared to ",
        "contrary to ",
        "as a result",
        "by ",
        "for ",
        "in ",
        "on ",
        "at ",
        "with ",
        "without ",
        "during ",
        "through ",
        "to put this",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn is_attributive_clause(lower: &str) -> bool {
    const PREFIXES: &[&str] = &["which ", "who ", "whom ", "whose ", "where "];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn is_connector_segment(lower: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "however",
        "moreover",
        "furthermore",
        "therefore",
        "thus",
        "and ",
        "but ",
        "yet ",
        "or ",
        "that is",
        "for example",
        "in contrast",
        "on the other hand",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

const VERB_MARKERS: &[&str] = &[
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "being",
    "has",
    "have",
    "had",
    "can",
    "could",
    "may",
    "might",
    "must",
    "shall",
    "should",
    "will",
    "would",
    "do",
    "does",
    "did",
    "lead",
    "leads",
    "led",
    "cause",
    "causes",
    "caused",
    "make",
    "makes",
    "made",
    "show",
    "shows",
    "showed",
    "suggest",
    "suggests",
    "require",
    "requires",
    "allow",
    "allows",
    "provide",
    "provides",
    "help",
    "helps",
    "play",
    "plays",
    "remain",
    "remains",
    "become",
    "becomes",
    "create",
    "creates",
    "increase",
    "increases",
    "reduce",
    "reduces",
    "improve",
    "improves",
    "pose",
    "poses",
    "drive",
    "drives",
    "foster",
    "fosters",
    "equip",
    "equips",
    "erode",
    "tend",
    "tends",
    "stand",
    "stands",
    "account",
    "accounts",
    "witness",
    "witnessed",
];

fn split_simple_svo(segment: &str) -> Vec<SentenceChunk> {
    // Preserve leading whitespace attached to the first chunk.
    let leading_len = segment.len().saturating_sub(segment.trim_start().len());
    let body = segment.get(leading_len..).unwrap_or(segment);
    let words: Vec<&str> = body.split_whitespace().collect();
    if words.len() < 3 {
        return vec![SentenceChunk {
            text: segment.to_string(),
            role: ChunkRole::Object,
            note: "补充短语".to_string(),
            foldable: false,
        }];
    }

    let mut verb_idx: Option<usize> = None;
    for (idx, word) in words.iter().enumerate() {
        let clean = word
            .trim_matches(|c: char| !c.is_alphabetic())
            .to_ascii_lowercase();
        if VERB_MARKERS.contains(&clean.as_str()) {
            verb_idx = Some(idx);
            break;
        }
    }

    let Some(v_start) = verb_idx else {
        return vec![SentenceChunk {
            text: segment.to_string(),
            role: ChunkRole::Subject,
            note: "主干短语".to_string(),
            foldable: false,
        }];
    };

    // Group auxiliary/modal + following verb token together as predicate.
    let mut v_end = (v_start + 1).min(words.len());
    while v_end < words.len() && v_end < v_start + 3 {
        let next_clean = words
            .get(v_end)
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphabetic())
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        if matches!(
            next_clean.as_str(),
            "not" | "never" | "also" | "been" | "be" | "being" | "largely" | "widely" | "often"
        ) || VERB_MARKERS.contains(&next_clean.as_str())
        {
            v_end += 1;
        } else {
            break;
        }
    }

    // Slice exact byte ranges from `segment` so original punctuation/whitespace stay intact.
    let mut word_spans: Vec<(usize, usize)> = Vec::with_capacity(words.len());
    let mut cursor = leading_len;
    for w in &words {
        if let Some(rest) = segment.get(cursor..) {
            if let Some(rel) = rest.find(w) {
                let s = cursor + rel;
                let e = s + w.len();
                word_spans.push((s, e));
                cursor = e;
            }
        }
    }

    let subj_end = word_spans
        .get(v_start)
        .map(|&(s, _)| s)
        .unwrap_or(segment.len());
    let pred_end = word_spans
        .get(v_end)
        .map(|&(s, _)| s)
        .unwrap_or(segment.len());

    let mut out = Vec::new();
    if let Some(subj_text) = segment.get(..subj_end) {
        if !subj_text.is_empty() {
            out.push(SentenceChunk {
                text: subj_text.to_string(),
                role: ChunkRole::Subject,
                note: "主语 · 动作发出者或陈述对象".to_string(),
                foldable: false,
            });
        }
    }
    if let Some(pred_text) = segment.get(subj_end..pred_end) {
        if !pred_text.is_empty() {
            out.push(SentenceChunk {
                text: pred_text.to_string(),
                role: ChunkRole::Predicate,
                note: "谓语 · 句子核心动作或状态".to_string(),
                foldable: false,
            });
        }
    }
    if pred_end < segment.len() {
        if let Some(obj_text) = segment.get(pred_end..) {
            if !obj_text.is_empty() {
                out.push(SentenceChunk {
                    text: obj_text.to_string(),
                    role: ChunkRole::Object,
                    note: "宾语 / 表语 · 动作承受者或补足信息".to_string(),
                    foldable: false,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_splitter_reconstructs_original_sentence_without_loss() {
        let sentence = "Although the city expanded rapidly, new parks, which absorb summer heat, remain vital for local residents.";
        let chunks = split_sentence_rule_based(sentence);
        let rebuilt: String = chunks.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(rebuilt, sentence);
        assert!(chunks.iter().any(|c| c.role == ChunkRole::Subject));
        assert!(chunks.iter().any(|c| c.role == ChunkRole::Predicate));
        assert!(chunks.iter().any(|c| c.role == ChunkRole::Attributive));
        assert!(chunks.iter().any(|c| c.role == ChunkRole::Adverbial));
    }

    #[test]
    fn backbone_mode_keeps_svo_and_folds_attributive_and_adverbial() {
        let chunks = vec![
            SentenceChunk {
                text: "While prices rose, ".into(),
                role: ChunkRole::Adverbial,
                note: "状语".into(),
                foldable: true,
            },
            SentenceChunk {
                text: "the policy ".into(),
                role: ChunkRole::Subject,
                note: "主语".into(),
                foldable: false,
            },
            SentenceChunk {
                text: "which took effect in 2024 ".into(),
                role: ChunkRole::Attributive,
                note: "定语".into(),
                foldable: true,
            },
            SentenceChunk {
                text: "improved ".into(),
                role: ChunkRole::Predicate,
                note: "谓语".into(),
                foldable: false,
            },
            SentenceChunk {
                text: "public health.".into(),
                role: ChunkRole::Object,
                note: "宾语".into(),
                foldable: false,
            },
        ];

        let view = project_backbone_view(&chunks);
        assert_eq!(view.len(), 5);
        assert!(matches!(
            view.first(),
            Some(BackboneViewItem::Collapsed {
                role: ChunkRole::Adverbial,
                ..
            })
        ));
        assert!(
            matches!(view.get(1), Some(BackboneViewItem::Chunk { chunk, .. }) if chunk.role == ChunkRole::Subject)
        );
        assert!(matches!(
            view.get(2),
            Some(BackboneViewItem::Collapsed {
                role: ChunkRole::Attributive,
                ..
            })
        ));
        assert!(
            matches!(view.get(3), Some(BackboneViewItem::Chunk { chunk, .. }) if chunk.role == ChunkRole::Predicate)
        );
        assert!(
            matches!(view.get(4), Some(BackboneViewItem::Chunk { chunk, .. }) if chunk.role == ChunkRole::Object)
        );
    }
}
