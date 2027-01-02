//! Real local offline Helsinki-NLP OPUS-MT ONNX INT8 engine powered by `ort`
//! (dynamically loading the existing `onnxruntime.dll` — zero duplicate DLLs).
//!
//! Features:
//! - Strict lazy loading (never runs on startup; cold loads inside `spawn_blocking`)
//! - Single active direction slot (switching `en_to_zh` <-> `zh_to_en` immediately drops the other)
//! - Automatic 5-minute idle eviction (`evict_if_idle`)
//! - Merged Decoder with KV-Cache (`use_cache_branch` false -> true)
//! - Greedy search with `max_new_tokens` cap + repetition loop guard
//! - Zero `unwrap()` / `expect()` / `panic!()`

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, TensorRef};
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::services::model_manager::{OPUS_EN_ZH_MODEL_ID, OPUS_ZH_EN_MODEL_ID};

use super::tokenizer::MarianTokenizer;
use super::TranslationDirection;

/// Idle eviction timeout (5 minutes).
pub const OPUS_IDLE_TTL: Duration = Duration::from_secs(300);
const MAX_ENCODER_TOKENS: usize = 512;

static ORT_INIT_RESULT: OnceLock<Result<(), String>> = OnceLock::new();

#[derive(Debug, Deserialize)]
struct MarianConfig {
    #[serde(default = "default_decoder_layers")]
    decoder_layers: usize,
    #[serde(default = "default_decoder_heads")]
    decoder_attention_heads: usize,
    #[serde(default = "default_d_model")]
    d_model: usize,
    #[serde(default = "default_pad_id")]
    decoder_start_token_id: i64,
    #[serde(default)]
    eos_token_id: i64,
    #[serde(default = "default_pad_id")]
    pad_token_id: i64,
    #[serde(default)]
    bad_words_ids: Vec<Vec<i64>>,
}

fn default_decoder_layers() -> usize {
    6
}
fn default_decoder_heads() -> usize {
    8
}
fn default_d_model() -> usize {
    512
}
fn default_pad_id() -> i64 {
    65_000
}

/// Locate the bundled `onnxruntime.dll` (next to exe, resources dir, or repo dev native folder).
fn find_onnxruntime_dll(resources_dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("onnxruntime.dll"));
            candidates.push(
                dir.join("resources")
                    .join("native")
                    .join("win-x64")
                    .join("onnxruntime.dll"),
            );
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("onnxruntime.dll"));
            }
        }
    }
    candidates.push(resources_dir.join("onnxruntime.dll"));
    candidates.push(
        resources_dir
            .join("native")
            .join("win-x64")
            .join("onnxruntime.dll"),
    );
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("native")
            .join("win-x64")
            .join("onnxruntime.dll"),
    );
    candidates.into_iter().find(|p| p.is_file())
}

pub(crate) fn ensure_ort_initialized(resources_dir: &Path) -> AppResult<()> {
    let res = ORT_INIT_RESULT.get_or_init(|| {
        let Some(dll_path) = find_onnxruntime_dll(resources_dir) else {
            return Err("未找到内置 onnxruntime.dll，无法初始化本地推理引擎".to_string());
        };
        ort::init_from(dll_path.to_string_lossy())
            .commit()
            .map_err(|err| format!("加载 onnxruntime.dll 失败（{}）：{err}", dll_path.display()))?;
        log::info!("已动态加载 ONNX Runtime：{}", dll_path.display());
        Ok(())
    });
    match res {
        Ok(()) => Ok(()),
        Err(msg) => Err(AppError::asset(
            "ASSET_ORT_INIT_FAILED",
            msg.clone(),
            "请确认应用安装包完整（包含 onnxruntime.dll）",
        )),
    }
}

struct LoadedOpusModel {
    direction: TranslationDirection,
    config: MarianConfig,
    tokenizer: MarianTokenizer,
    encoder: Session,
    decoder: Session,
    last_used_at: Instant,
}

impl LoadedOpusModel {
    fn load(
        model_dir: &Path,
        resources_dir: &Path,
        direction: TranslationDirection,
    ) -> AppResult<Self> {
        ensure_ort_initialized(resources_dir)?;

        let cfg_path = model_dir.join("config.json");
        let cfg_file = File::open(&cfg_path).map_err(|err| {
            AppError::asset(
                "ASSET_OPUS_CONFIG_MISSING",
                format!("读取翻译模型配置失败（{}）：{err}", cfg_path.display()),
                "请在模型管理页重新下载该离线翻译包",
            )
        })?;
        let config: MarianConfig =
            serde_json::from_reader(BufReader::new(cfg_file)).map_err(|err| {
                AppError::asset(
                    "ASSET_OPUS_CONFIG_INVALID",
                    format!("解析翻译模型配置失败：{err}"),
                    "请重新下载该离线翻译包",
                )
            })?;

        let tokenizer = MarianTokenizer::from_file(&model_dir.join("tokenizer.json"))?;

        let encoder_path = model_dir.join("encoder_model_quantized.onnx");
        let decoder_path = model_dir.join("decoder_model_merged_quantized.onnx");

        let encoder = build_session(&encoder_path)?;
        let decoder = build_session(&decoder_path)?;

        Ok(Self {
            direction,
            config,
            tokenizer,
            encoder,
            decoder,
            last_used_at: Instant::now(),
        })
    }

    /// Translate one normalized text string using Encoder + Merged Decoder KV-Cache greedy search.
    fn translate(&mut self, text: &str) -> AppResult<String> {
        self.last_used_at = Instant::now();

        let input_ids = self.tokenizer.encode(text, MAX_ENCODER_TOKENS);
        let seq_len = input_ids.len();
        if seq_len == 0 {
            return Ok(String::new());
        }
        let attention_mask: Vec<i64> = vec![1; seq_len];

        let enc_ids_tensor = TensorRef::from_array_view(([1usize, seq_len], input_ids.as_slice()))
            .map_err(|e| ort_err("构造 Encoder input_ids 张量失败", e))?;
        let enc_mask_tensor =
            TensorRef::from_array_view(([1usize, seq_len], attention_mask.as_slice()))
                .map_err(|e| ort_err("构造 Encoder attention_mask 张量失败", e))?;

        let enc_outputs = self
            .encoder
            .run(ort::inputs![
                "input_ids" => enc_ids_tensor,
                "attention_mask" => enc_mask_tensor,
            ])
            .map_err(|e| ort_err("Encoder 推理失败", e))?;

        let hidden_val = enc_outputs.get("last_hidden_state").ok_or_else(|| {
            AppError::bug(
                "BUG_OPUS_NO_HIDDEN",
                "Encoder 输出缺少 last_hidden_state",
                "请重新下载模型",
            )
        })?;
        let (hidden_shape, hidden_slice) = hidden_val
            .try_extract_tensor::<f32>()
            .map_err(|e| ort_err("提取 Encoder 隐状态失败", e))?;
        let hidden_dims: Vec<usize> = hidden_shape
            .iter()
            .map(|&d| usize::try_from(d).unwrap_or(0))
            .collect();
        let hidden_data: Vec<f32> = hidden_slice.to_vec();
        drop(enc_outputs);

        let num_layers = self.config.decoder_layers;
        let num_heads = self.config.decoder_attention_heads;
        let head_dim = self.config.d_model / num_heads.max(1);

        let max_new_tokens = ((seq_len as f64 * 2.5).ceil() as usize).clamp(16, 256);
        let mut generated: Vec<i64> = Vec::with_capacity(max_new_tokens.min(64));
        let mut next_input_id = self.config.decoder_start_token_id;

        // Per-layer cached (shape, data) for decoder & encoder KV tensors.
        // Step 0 (`use_cache_branch = false`) ignores past KV inputs in the merged graph,
        // and ONNX Runtime requires non-zero dimensions, so seed dummy `[1, H, 1, D]` zeros.
        let dummy_kv_len = num_heads * head_dim;
        let mut past_dec_k: Vec<(Vec<usize>, Vec<f32>)> =
            vec![(vec![1, num_heads, 1, head_dim], vec![0.0f32; dummy_kv_len]); num_layers];
        let mut past_dec_v: Vec<(Vec<usize>, Vec<f32>)> =
            vec![(vec![1, num_heads, 1, head_dim], vec![0.0f32; dummy_kv_len]); num_layers];
        let mut past_enc_k: Vec<(Vec<usize>, Vec<f32>)> =
            vec![(vec![1, num_heads, 1, head_dim], vec![0.0f32; dummy_kv_len]); num_layers];
        let mut past_enc_v: Vec<(Vec<usize>, Vec<f32>)> =
            vec![(vec![1, num_heads, 1, head_dim], vec![0.0f32; dummy_kv_len]); num_layers];

        // Precompute KV tensor names once so the decoding loop performs zero string formatting.
        let past_names: Vec<[String; 4]> = (0..num_layers)
            .map(|i| {
                [
                    format!("past_key_values.{i}.decoder.key"),
                    format!("past_key_values.{i}.decoder.value"),
                    format!("past_key_values.{i}.encoder.key"),
                    format!("past_key_values.{i}.encoder.value"),
                ]
            })
            .collect();
        let present_names: Vec<[String; 4]> = (0..num_layers)
            .map(|i| {
                [
                    format!("present.{i}.decoder.key"),
                    format!("present.{i}.decoder.value"),
                    format!("present.{i}.encoder.key"),
                    format!("present.{i}.encoder.value"),
                ]
            })
            .collect();

        let bad_single_ids: Vec<i64> = self
            .config
            .bad_words_ids
            .iter()
            .filter_map(|seq| {
                if seq.len() == 1 {
                    seq.first().copied()
                } else {
                    None
                }
            })
            .collect();

        for step in 0..max_new_tokens {
            let use_cache = step > 0;
            let step_input_id = [next_input_id];
            let step_use_cache = [use_cache];

            // Borrow all persistent tensors with `TensorRef::from_array_view` — zero heap clones per step.
            let (next_tok, dec_k_updates, dec_v_updates, enc_k_updates, enc_v_updates) = {
                let mut inputs: Vec<(&str, SessionInputValue<'_>)> =
                    Vec::with_capacity(4 + num_layers * 4);

                inputs.push((
                    "input_ids",
                    TensorRef::from_array_view(([1usize, 1usize], step_input_id.as_slice()))
                        .map_err(|e| ort_err("构造 Decoder input_ids 失败", e))?
                        .into(),
                ));
                inputs.push((
                    "encoder_attention_mask",
                    TensorRef::from_array_view(([1usize, seq_len], attention_mask.as_slice()))
                        .map_err(|e| ort_err("构造 encoder_attention_mask 失败", e))?
                        .into(),
                ));
                inputs.push((
                    "encoder_hidden_states",
                    TensorRef::from_array_view((hidden_dims.as_slice(), hidden_data.as_slice()))
                        .map_err(|e| ort_err("构造 encoder_hidden_states 失败", e))?
                        .into(),
                ));
                inputs.push((
                    "use_cache_branch",
                    TensorRef::from_array_view(([1usize], step_use_cache.as_slice()))
                        .map_err(|e| ort_err("构造 use_cache_branch 失败", e))?
                        .into(),
                ));

                for i in 0..num_layers {
                    let [dk_name, dv_name, ek_name, ev_name] = past_names
                        .get(i)
                        .ok_or_else(|| ort_shape_err("past_names"))?;
                    let (dk_s, dk_d) = past_dec_k
                        .get(i)
                        .ok_or_else(|| ort_shape_err("decoder.key"))?;
                    let (dv_s, dv_d) = past_dec_v
                        .get(i)
                        .ok_or_else(|| ort_shape_err("decoder.value"))?;
                    let (ek_s, ek_d) = past_enc_k
                        .get(i)
                        .ok_or_else(|| ort_shape_err("encoder.key"))?;
                    let (ev_s, ev_d) = past_enc_v
                        .get(i)
                        .ok_or_else(|| ort_shape_err("encoder.value"))?;

                    inputs.push((
                        dk_name.as_str(),
                        TensorRef::from_array_view((dk_s.as_slice(), dk_d.as_slice()))
                            .map_err(|e| ort_err("构造 past decoder.key 失败", e))?
                            .into(),
                    ));
                    inputs.push((
                        dv_name.as_str(),
                        TensorRef::from_array_view((dv_s.as_slice(), dv_d.as_slice()))
                            .map_err(|e| ort_err("构造 past decoder.value 失败", e))?
                            .into(),
                    ));
                    inputs.push((
                        ek_name.as_str(),
                        TensorRef::from_array_view((ek_s.as_slice(), ek_d.as_slice()))
                            .map_err(|e| ort_err("构造 past encoder.key 失败", e))?
                            .into(),
                    ));
                    inputs.push((
                        ev_name.as_str(),
                        TensorRef::from_array_view((ev_s.as_slice(), ev_d.as_slice()))
                            .map_err(|e| ort_err("构造 past encoder.value 失败", e))?
                            .into(),
                    ));
                }

                let dec_outputs = self
                    .decoder
                    .run(inputs)
                    .map_err(|e| ort_err("Decoder 推理失败", e))?;

                let logits_val = dec_outputs.get("logits").ok_or_else(|| {
                    AppError::bug(
                        "BUG_OPUS_NO_LOGITS",
                        "Decoder 输出缺少 logits",
                        "请重新下载模型",
                    )
                })?;
                let (logits_shape, logits_slice) = logits_val
                    .try_extract_tensor::<f32>()
                    .map_err(|e| ort_err("提取 logits 失败", e))?;
                let vocab_size = logits_shape
                    .last()
                    .and_then(|&d| usize::try_from(d).ok())
                    .unwrap_or(0);
                if vocab_size == 0 || logits_slice.len() < vocab_size {
                    return Err(AppError::bug(
                        "BUG_OPUS_BAD_LOGITS",
                        "Decoder logits 维度异常",
                        "请重新下载该离线翻译包",
                    ));
                }
                let last_offset = logits_slice.len().saturating_sub(vocab_size);
                let step_logits = logits_slice.get(last_offset..).unwrap_or_default();

                let next_tok =
                    argmax_masked(step_logits, &bad_single_ids, self.config.pad_token_id);

                let mut dk_next: Vec<Option<(Vec<usize>, Vec<f32>)>> =
                    Vec::with_capacity(num_layers);
                let mut dv_next: Vec<Option<(Vec<usize>, Vec<f32>)>> =
                    Vec::with_capacity(num_layers);
                let mut ek_next: Vec<Option<(Vec<usize>, Vec<f32>)>> =
                    Vec::with_capacity(if use_cache { 0 } else { num_layers });
                let mut ev_next: Vec<Option<(Vec<usize>, Vec<f32>)>> =
                    Vec::with_capacity(if use_cache { 0 } else { num_layers });

                for i in 0..num_layers {
                    let [p_dk, p_dv, p_ek, p_ev] = present_names
                        .get(i)
                        .ok_or_else(|| ort_shape_err("present_names"))?;
                    dk_next.push(match dec_outputs.get(p_dk.as_str()) {
                        Some(v) => Some(extract_f32_tensor(v, "present.decoder.key")?),
                        None => None,
                    });
                    dv_next.push(match dec_outputs.get(p_dv.as_str()) {
                        Some(v) => Some(extract_f32_tensor(v, "present.decoder.value")?),
                        None => None,
                    });
                    if !use_cache {
                        ek_next.push(match dec_outputs.get(p_ek.as_str()) {
                            Some(v) => Some(extract_f32_tensor(v, "present.encoder.key")?),
                            None => None,
                        });
                        ev_next.push(match dec_outputs.get(p_ev.as_str()) {
                            Some(v) => Some(extract_f32_tensor(v, "present.encoder.value")?),
                            None => None,
                        });
                    }
                }
                (next_tok, dk_next, dv_next, ek_next, ev_next)
            };

            // Apply updated KV caches after `inputs` borrows are released.
            apply_kv_updates(&mut past_dec_k, dec_k_updates);
            apply_kv_updates(&mut past_dec_v, dec_v_updates);
            if !use_cache {
                apply_kv_updates(&mut past_enc_k, enc_k_updates);
                apply_kv_updates(&mut past_enc_v, enc_v_updates);
            }

            if next_tok == self.config.eos_token_id {
                break;
            }
            generated.push(next_tok);
            next_input_id = next_tok;

            if has_repetition_loop(&generated) {
                break;
            }
        }

        let is_zh = self.direction == TranslationDirection::EnToZh;
        Ok(self.tokenizer.decode(&generated, is_zh))
    }
}

fn build_session(model_path: &Path) -> AppResult<Session> {
    if !model_path.is_file() {
        return Err(AppError::asset(
            "ASSET_OPUS_MODEL_MISSING",
            format!("缺少离线翻译模型文件：{}", model_path.display()),
            "请在模型管理页重新下载该离线翻译包",
        ));
    }
    Session::builder()
        .map_err(|e| ort_err("创建 ONNX SessionBuilder 失败", e))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| ort_err("配置 ONNX 图优化失败", e))?
        .with_intra_threads(2)
        .map_err(|e| ort_err("配置 ONNX 线程数失败", e))?
        .commit_from_file(model_path)
        .map_err(|e| ort_err("加载离线翻译模型失败", e))
}

fn apply_kv_updates(
    slots: &mut [(Vec<usize>, Vec<f32>)],
    updates: Vec<Option<(Vec<usize>, Vec<f32>)>>,
) {
    for (i, item) in updates.into_iter().enumerate() {
        if let (Some(val), Some(slot)) = (item, slots.get_mut(i)) {
            *slot = val;
        }
    }
}

fn extract_f32_tensor(val: &DynValue, name: &str) -> AppResult<(Vec<usize>, Vec<f32>)> {
    let (shape, slice) = val
        .try_extract_tensor::<f32>()
        .map_err(|e| ort_err(&format!("提取 {name} 张量失败"), e))?;
    let dims: Vec<usize> = shape
        .iter()
        .map(|&d| usize::try_from(d).unwrap_or(0))
        .collect();
    Ok((dims, slice.to_vec()))
}

fn argmax_masked(logits: &[f32], bad_ids: &[i64], pad_id: i64) -> i64 {
    let mut best_idx = 0usize;
    let mut best_val = f32::NEG_INFINITY;
    for (idx, &val) in logits.iter().enumerate() {
        let id = idx as i64;
        if id == pad_id || bad_ids.contains(&id) {
            continue;
        }
        if val > best_val {
            best_val = val;
            best_idx = idx;
        }
    }
    best_idx as i64
}

/// Detect degenerate greedy repetition loops (same token 6x in a row or 3-gram 3x).
fn has_repetition_loop(tokens: &[i64]) -> bool {
    let len = tokens.len();
    if len >= 6 {
        if let Some(tail) = tokens.get(len - 6..) {
            if let Some(&first) = tail.first() {
                if tail.iter().all(|&t| t == first) {
                    return true;
                }
            }
        }
    }
    if len >= 9 {
        let a = tokens.get(len - 9..len - 6);
        let b = tokens.get(len - 6..len - 3);
        let c = tokens.get(len - 3..);
        if a.is_some() && a == b && b == c {
            return true;
        }
    }
    false
}

fn ort_err(action: &str, err: ort::Error) -> AppError {
    AppError::bug(
        "BUG_OPUS_INFERENCE",
        format!("{action}：{err}"),
        "请重试或在模型管理页重新下载该离线翻译包",
    )
}

fn ort_shape_err(name: &str) -> AppError {
    AppError::bug(
        "BUG_OPUS_KV_CACHE",
        format!("KV-Cache 槽位越界：{name}"),
        "请重试翻译",
    )
}

/// Single-slot lazy manager for local OPUS-MT translation models.
/// Never loads at startup; drops unused direction immediately on switch;
/// auto-evicts after 5 minutes idle.
pub struct OpusTranslatorManager {
    models_dir: PathBuf,
    resources_dir: PathBuf,
    slot: Arc<Mutex<Option<LoadedOpusModel>>>,
}

impl OpusTranslatorManager {
    pub fn new(models_dir: PathBuf, resources_dir: PathBuf) -> Self {
        Self {
            models_dir,
            resources_dir,
            slot: Arc::new(Mutex::new(None)),
        }
    }

    pub fn model_dir(&self, direction: TranslationDirection) -> PathBuf {
        let id = match direction {
            TranslationDirection::EnToZh => OPUS_EN_ZH_MODEL_ID,
            TranslationDirection::ZhToEn => OPUS_ZH_EN_MODEL_ID,
        };
        self.models_dir.join(id)
    }

    pub fn is_installed(&self, direction: TranslationDirection) -> bool {
        let dir = self.model_dir(direction);
        dir.join("encoder_model_quantized.onnx").is_file()
            && dir.join("decoder_model_merged_quantized.onnx").is_file()
            && dir.join("tokenizer.json").is_file()
    }

    /// Translate on a blocking worker thread so the Tauri async runtime never stalls.
    pub async fn translate(
        &self,
        direction: TranslationDirection,
        text: String,
    ) -> AppResult<String> {
        let model_dir = self.model_dir(direction);
        let resources_dir = self.resources_dir.clone();
        let slot = Arc::clone(&self.slot);

        tokio::task::spawn_blocking(move || {
            let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let need_load = match guard.as_ref() {
                Some(loaded) => loaded.direction != direction,
                None => true,
            };
            if need_load {
                // Explicitly drop previous direction first to free RAM before loading the new one.
                *guard = None;
                let loaded = LoadedOpusModel::load(&model_dir, &resources_dir, direction)?;
                *guard = Some(loaded);
            }
            let Some(model) = guard.as_mut() else {
                return Err(AppError::bug(
                    "BUG_OPUS_SLOT_EMPTY",
                    "离线翻译模型槽位未就绪",
                    "请重试翻译",
                ));
            };
            model.translate(&text)
        })
        .await
        .map_err(|err| {
            AppError::bug(
                "BUG_OPUS_JOIN",
                format!("离线翻译任务异常中断：{err}"),
                "请重试翻译",
            )
        })?
    }

    /// Unload any resident OPUS-MT session immediately (e.g. before deleting files or on exit).
    pub fn unload(&self) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = None;
        }
    }

    /// Drop the resident session when idle for at least `ttl`.
    pub fn evict_if_idle(&self, ttl: Duration) -> bool {
        if let Ok(mut guard) = self.slot.try_lock() {
            let expired = guard
                .as_ref()
                .is_some_and(|loaded| loaded.last_used_at.elapsed() >= ttl);
            if expired {
                *guard = None;
                log::info!(
                    "离线翻译模型空闲超时（{} 秒），已自动释放内存",
                    ttl.as_secs()
                );
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repetition_guard_catches_runaway_tokens() {
        assert!(!has_repetition_loop(&[10, 20, 30, 40, 50, 60]));
        assert!(has_repetition_loop(&[10, 5, 5, 5, 5, 5, 5]));
        assert!(has_repetition_loop(&[1, 2, 3, 1, 2, 3, 1, 2, 3]));
    }

    #[test]
    fn apply_kv_updates_replaces_only_present_slots() {
        let mut slots = vec![
            (vec![1, 1, 1, 2], vec![0.0, 0.0]),
            (vec![1, 1, 1, 2], vec![1.0, 1.0]),
        ];
        apply_kv_updates(
            &mut slots,
            vec![
                Some((vec![1, 1, 2, 2], vec![2.0, 3.0, 4.0, 5.0])),
                None,
                Some((vec![1], vec![9.0])),
            ],
        );
        assert_eq!(
            slots.first(),
            Some(&(vec![1, 1, 2, 2], vec![2.0, 3.0, 4.0, 5.0]))
        );
        assert_eq!(slots.get(1), Some(&(vec![1, 1, 1, 2], vec![1.0, 1.0])));
    }
}
