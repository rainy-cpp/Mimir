//! 可插拔语音合成引擎（docs/05_TTS_PLUGIN_DESIGN.md）。
//!
//! 模块由策略模式组织：
//! - [`TtsProvider`]：统一异步 trait，输入文本 / `config_json` / 语速，输出音频字节；
//! - [`TtsManager`]：按 `VoiceProfile.provider_type` 路由到对应 provider，并在调用前统一处理
//!   内容哈希缓存（[`cache`]）、参数校验与错误隔离；
//! - 内置实现：[`provider_edge`]（默认在线 Edge-TTS）、[`provider_openai`]（自定义 OpenAI
//!   兼容 API）、[`provider_system`]（离线系统原生 TTS 兜底）、[`provider_onnx`]（本地 Piper
//!   ONNX 桥接）。
//!
//! 缓存约定（与设计文档一致）：
//! `key = SHA-256(format!("{}:{}:{:.2}", text.trim(), profile_id, speed))`（小写 hex）；
//! 音频存为 `{tts_cache_dir}/{key}.mp3`，WAV 引擎（系统 TTS / Piper）返回 `RIFF....WAVE` 时
//! 存为 `{key}.wav`，[`TtsManager::find_cached`] 同时兼容两种扩展名。
//!
//! 后端（命令层 / `dict_service.rs`）只需调用 [`TtsManager::synthesize`] /
//! [`TtsManager::synthesize_random_accent`]；增删语音引擎仅需在本目录新增 provider 并注册，
//! 不会影响听写、Diff 或 FSRS 代码。

pub mod cache;
pub mod provider_edge;
pub mod provider_onnx;
pub mod provider_openai;
pub mod provider_system;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use rand::Rng;

use crate::models::{SynthesizeResult, TtsProviderType, VoiceProfile};

pub use provider_edge::EdgeTtsProvider;
pub use provider_onnx::LocalOnnxProvider;
pub use provider_openai::OpenAiProvider;
pub use provider_system::SystemTtsProvider;

/// 允许的最小语速（0.5x）。
pub(crate) const MIN_SPEED: f32 = 0.5;
/// 允许的最大语速（2.0x）。
pub(crate) const MAX_SPEED: f32 = 2.0;

/// 统一语音引擎接口：实现者必须线程安全（可在 `Arc<dyn TtsProvider>` 中跨 await 共享）。
#[async_trait]
pub trait TtsProvider: Send + Sync {
    /// 合成语音并返回音频字节（MP3 或 WAV）。
    ///
    /// - `text`：待合成文本（调用方已 trim）；
    /// - `config_json`：该 provider 的私有配置 JSON；
    /// - `speed`：语速倍率（0.5 ~ 2.0）。
    async fn synthesize(
        &self,
        text: &str,
        config_json: &str,
        speed: f32,
    ) -> Result<Vec<u8>, String>;
}

/// TTS 调度器：provider 路由 + 参数/配置校验 + 内容哈希缓存。
pub struct TtsManager {
    cache_dir: PathBuf,
    providers: HashMap<TtsProviderType, Arc<dyn TtsProvider>>,
}

impl TtsManager {
    /// 创建调度器并注册 4 个内置真实 provider（Edge / OpenAI 兼容 / 系统原生 / 本地 ONNX）。
    ///
    /// `tts_cache_dir` 是**最终缓存目录**（调用方传入 `app_cache_dir/tts`）；本类型不会再次
    /// 追加 `tts` 子目录。相对路径会基于当前工作目录绝对化，保证返回的音频路径为绝对路径。
    pub fn new(tts_cache_dir: PathBuf) -> Self {
        let mut providers: HashMap<TtsProviderType, Arc<dyn TtsProvider>> = HashMap::new();
        providers.insert(TtsProviderType::Edge, Arc::new(EdgeTtsProvider::new()));
        providers.insert(TtsProviderType::OpenAiApi, Arc::new(OpenAiProvider::new()));
        providers.insert(TtsProviderType::System, Arc::new(SystemTtsProvider::new()));
        providers.insert(
            TtsProviderType::LocalOnnx,
            Arc::new(LocalOnnxProvider::new()),
        );
        Self::with_providers(tts_cache_dir, providers)
    }

    /// 使用自定义 provider 映射构造（测试 / 注入 Mock 或第三方引擎）。
    pub fn with_providers(
        tts_cache_dir: PathBuf,
        providers: HashMap<TtsProviderType, Arc<dyn TtsProvider>>,
    ) -> Self {
        Self {
            cache_dir: absolutize_dir(tts_cache_dir),
            providers,
        }
    }

    /// 注册（或替换）某个引擎类型的 provider。
    pub fn register_provider(&mut self, kind: TtsProviderType, provider: Arc<dyn TtsProvider>) {
        self.providers.insert(kind, provider);
    }

    /// 当前使用的缓存目录（绝对路径）。
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// 文档约定的缓存键：`SHA-256(format!("{}:{}:{:.2}", text.trim(), profile_id, speed))` 小写 hex。
    pub fn cache_key(text: &str, profile_id: &str, speed: f32) -> String {
        cache::cache_key(text, profile_id, speed)
    }

    /// 查询是否已存在非空缓存文件（`.mp3` 优先，`.wav` 兜底）；空文本 / 非法语速视为未命中。
    pub fn find_cached(&self, text: &str, profile_id: &str, speed: f32) -> Option<PathBuf> {
        if text.trim().is_empty() || validate_speed(speed).is_err() {
            return None;
        }
        let key = Self::cache_key(text, profile_id, speed);
        cache::find_cached(&self.cache_dir, &key)
    }

    /// 合成语音（带内容哈希缓存）。
    ///
    /// 1. 校验文本、语速、音色配置；
    /// 2. 命中缓存直接返回本地绝对路径（`from_cache = true`，不调用任何 provider）；
    /// 3. 未命中 → 调用对应 provider → 非空校验 → 原子写入缓存 → 返回绝对路径（`from_cache = false`）。
    pub async fn synthesize(
        &self,
        text: &str,
        profile: &VoiceProfile,
        speed: f32,
    ) -> Result<SynthesizeResult, String> {
        let trimmed = validate_text(text)?;
        validate_speed(speed)?;
        Self::validate_profile(profile)?;

        let key = Self::cache_key(trimmed, &profile.id, speed);
        if let Some(path) = cache::find_cached(&self.cache_dir, &key) {
            let path = path_to_string(&path)?;
            log::info!(
                "TTS 缓存命中：profile={} speed={:.2} key={}… path={}",
                profile.id,
                speed,
                &key[..12],
                path
            );
            return Ok(SynthesizeResult {
                audio_local_path: path,
                from_cache: true,
            });
        }

        let provider = self.providers.get(&profile.provider_type).ok_or_else(|| {
            format!(
                "TTS_PROVIDER_NOT_REGISTERED: 未注册语音引擎 `{}`，无法为音色 `{}` 合成语音",
                profile.provider_type, profile.id
            )
        })?;

        let bytes = provider
            .synthesize(trimmed, &profile.config_json, speed)
            .await?;
        if bytes.is_empty() {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: 语音引擎 `{}` 返回了空音频，未写入缓存",
                profile.provider_type
            ));
        }

        let path = cache::store_audio(&self.cache_dir, &key, &bytes).await?;
        let path = path_to_string(&path)?;
        log::info!(
            "TTS 合成完成并写入缓存：provider={} profile={} speed={:.2} bytes={} path={}",
            profile.provider_type,
            profile.id,
            speed,
            bytes.len(),
            path
        );
        Ok(SynthesizeResult {
            audio_local_path: path,
            from_cache: false,
        })
    }

    /// 雅思专属：从 `profiles` 中随机抽取一个音色合成（用于 FSRS 复习的随机口音盲听）。
    ///
    /// - `profiles` 为空 → 明确 `Err`；
    /// - 随机顺序遍历所有音色，某个音色失败（配置错误 / 网络失败 / 空音频）时自动尝试下一个；
    /// - 全部失败时返回汇总了各音色失败原因的 `Err`；任一成功即返回。
    pub async fn synthesize_random_accent(
        &self,
        text: &str,
        profiles: &[VoiceProfile],
        speed: f32,
    ) -> Result<SynthesizeResult, String> {
        if profiles.is_empty() {
            return Err(
                "TTS_NO_VOICE_PROFILE: 没有可用的音色配置，无法随机抽取口音合成".to_string(),
            );
        }
        validate_text(text)?;
        validate_speed(speed)?;
        let first = rand::thread_rng().gen_range(0..profiles.len());
        self.synthesize_random_from(text, profiles, speed, first)
            .await
    }

    /// 从指定起始下标按环形顺序尝试全部音色；拆出 `first` 便于单测确定性验证回退逻辑。
    async fn synthesize_random_from(
        &self,
        text: &str,
        profiles: &[VoiceProfile],
        speed: f32,
        first: usize,
    ) -> Result<SynthesizeResult, String> {
        let count = profiles.len();
        if count == 0 {
            return Err(
                "TTS_NO_VOICE_PROFILE: 没有可用的音色配置，无法随机抽取口音合成".to_string(),
            );
        }
        let start = first % count;
        let mut failures: Vec<String> = Vec::with_capacity(count);
        for offset in 0..count {
            let Some(profile) = profiles.get((start + offset) % count) else {
                continue;
            };
            match self.synthesize(text, profile, speed).await {
                Ok(result) => {
                    log::info!(
                        "随机口音合成成功：选中音色 `{}`（{} / {}），from_cache={}",
                        profile.id,
                        profile.provider_type,
                        profile.accent,
                        result.from_cache
                    );
                    return Ok(result);
                }
                Err(err) => {
                    log::warn!(
                        "随机口音合成：音色 `{}`（{} / {}）失败，尝试其余音色：{}",
                        profile.id,
                        profile.provider_type,
                        profile.accent,
                        err
                    );
                    failures.push(format!(
                        "{}[{}]：{}",
                        profile.id, profile.provider_type, err
                    ));
                }
            }
        }
        Err(format!(
            "TTS_SYNTHESIS_FAILED: 随机口音合成失败，已尝试全部 {count} 个音色：{}",
            failures.join("；")
        ))
    }

    /// 滑动窗口预取（Phase 3.2）：当用户播放第 `i` 句时，后台并发预合成后续
    /// `items`（通常为第 `i+1`、`i+2` 句）写入 `TtsCache`；监听 `cancel_token`，
    /// 一旦切篇或停止播放立刻中止；在线失败时自动尝试 `offline_fallback`（如 Piper/系统语音）。
    pub async fn prefetch_window(
        self: &Arc<Self>,
        items: Vec<(String, VoiceProfile, f32)>,
        offline_fallback: Option<VoiceProfile>,
        cancel_token: tokio_util::sync::CancellationToken,
    ) -> usize {
        let mut completed = 0usize;
        for (text, profile, speed) in items {
            if cancel_token.is_cancelled() {
                break;
            }
            let synth_fut = self.synthesize(&text, &profile, speed);
            let outcome = tokio::select! {
                _ = cancel_token.cancelled() => break,
                res = synth_fut => res,
            };
            match outcome {
                Ok(_) => completed += 1,
                Err(err) => {
                    log::warn!(
                        "TTS 滑动窗口预取失败（{}），尝试离线降级：{err}",
                        profile.id
                    );
                    if let Some(fallback) = &offline_fallback {
                        if cancel_token.is_cancelled() {
                            break;
                        }
                        let fb_fut = self.synthesize(&text, fallback, speed);
                        let fb_res = tokio::select! {
                            _ = cancel_token.cancelled() => break,
                            res = fb_fut => res,
                        };
                        if fb_res.is_ok() {
                            completed += 1;
                        }
                    }
                }
            }
        }
        completed
    }

    /// 校验音色配置（保存音色 / 合成前调用）：id 非空 + provider 配置合法。
    pub fn validate_profile(profile: &VoiceProfile) -> Result<(), String> {
        if profile.id.trim().is_empty() {
            return Err(
                "TTS_PROFILE_INVALID: 音色 id 不能为空（id 用于路由与生成缓存键）".to_string(),
            );
        }
        Self::validate_config(profile.provider_type, &profile.config_json)
    }

    /// 校验某引擎类型的 `config_json`。委托给各 provider 的纯校验函数，绝不 panic。
    pub fn validate_config(
        provider_type: TtsProviderType,
        config_json: &str,
    ) -> Result<(), String> {
        match provider_type {
            TtsProviderType::Edge => provider_edge::validate_edge_config(config_json),
            TtsProviderType::OpenAiApi => provider_openai::validate_openai_config(config_json),
            TtsProviderType::LocalOnnx => provider_onnx::validate_onnx_config(config_json),
            TtsProviderType::System => provider_system::validate_system_config(config_json),
        }
    }
}

/// 校验音色配置（供命令层 / 仓储层直接调用的自由函数形式）。
///
/// 等价于 [`TtsManager::validate_profile`]：id 非空 + 对应引擎配置合法。
pub fn validate_profile(profile: &VoiceProfile) -> Result<(), String> {
    TtsManager::validate_profile(profile)
}

/// 校验某引擎类型的 `config_json`（自由函数形式，等价于 [`TtsManager::validate_config`]）。
pub fn validate_config(provider_type: TtsProviderType, config_json: &str) -> Result<(), String> {
    TtsManager::validate_config(provider_type, config_json)
}

impl std::fmt::Debug for TtsManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TtsManager")
            .field("cache_dir", &self.cache_dir)
            .field(
                "providers",
                &self
                    .providers
                    .keys()
                    .map(|kind| kind.as_str())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// 校验待合成文本：trim 后不得为空；返回 trim 后的借用。
pub(crate) fn validate_text(text: &str) -> Result<&str, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Err("TTS_TEXT_EMPTY: 待合成文本不能为空".to_string())
    } else {
        Ok(trimmed)
    }
}

/// 校验语速：必须为有限数值且落在 0.5..=2.0（含边界）。
pub(crate) fn validate_speed(speed: f32) -> Result<(), String> {
    if speed.is_finite() && (MIN_SPEED..=MAX_SPEED).contains(&speed) {
        Ok(())
    } else {
        Err(format!(
            "TTS_SPEED_INVALID: 语速必须在 {MIN_SPEED} ~ {MAX_SPEED} 之间（当前 {speed}）"
        ))
    }
}

/// 把缓存目录绝对化：相对路径基于当前工作目录拼接；已绝对则原样保留。
fn absolutize_dir(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        return path;
    }
    match std::env::current_dir() {
        Ok(cwd) => cwd.join(path),
        Err(err) => {
            log::warn!(
                "无法获取当前工作目录，TTS 缓存目录将保持相对路径 `{}`：{err}",
                path.display()
            );
            path
        }
    }
}

fn path_to_string(path: &Path) -> Result<String, String> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        format!(
            "TTS_CACHE_WRITE_FAILED: TTS 缓存路径 `{}` 不是合法 UTF-8，无法返回给前端",
            path.display()
        )
    })
}
