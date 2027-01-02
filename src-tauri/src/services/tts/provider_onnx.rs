//! 本地离线语音引擎（进阶扩展）：通过 Piper CLI 桥接本地 ONNX 语音模型。
//!
//! 本模块**不**链接 `onnxruntime`，也不把模型打包进安装包；它复用轻量、成熟的
//! [Piper](https://github.com/OHF-Voice/piper1-gpl) 可执行文件完成推理：
//! `piper --model <model_path> --output_file <temp.wav>`，文本经 stdin 传入，读取生成的 WAV。
//!
//! 配置格式（`config_json`）：
//! ```json
//! {
//!   "model_path": "C:/Users/me/AppData/Roaming/ielts-lite/models/en_GB-alba-medium.onnx",
//!   "speaker_id": 0,
//!   "piper_path": "C:/Tools/piper/piper.exe"
//! }
//! ```
//! - `model_path` 必填；`speaker_id` 可选（默认 0，仅 > 0 时传 `--speaker`）；
//! - `piper_path` 可选；省略时在 `PATH` 中查找 `piper` / `piper.exe`；
//! - 未安装 Piper、找不到模型或推理失败时返回明确的 `TTS_PROVIDER_UNAVAILABLE` /
//!   `TTS_SYNTHESIS_FAILED` 中文错误，并提示可切换 Edge-TTS 或系统语音；绝不 panic。

use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use super::provider_system::{ensure_wav, stderr_snippet};
use super::{validate_speed, validate_text, TtsProvider};

/// Piper 推理超时（CPU 推理通常 1~10 秒，长句/大模型更慢）。
pub(crate) const PIPER_TIMEOUT_SECS: u64 = 60;
const PIPER_TIMEOUT: Duration = Duration::from_secs(PIPER_TIMEOUT_SECS);

/// 校验并解析后的本地 ONNX（Piper）配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OnnxConfig {
    pub(crate) model_path: String,
    pub(crate) speaker_id: u32,
    pub(crate) piper_path: Option<String>,
}

/// 本地 ONNX / Piper 语音 Provider。
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalOnnxProvider;

impl LocalOnnxProvider {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl TtsProvider for LocalOnnxProvider {
    async fn synthesize(
        &self,
        text: &str,
        config_json: &str,
        speed: f32,
    ) -> Result<Vec<u8>, String> {
        let cfg = parse_onnx_config(config_json)?;
        let text = validate_text(text)?;
        validate_speed(speed)?;

        let piper = resolve_piper_executable(cfg.piper_path.as_deref()).ok_or_else(|| {
            match cfg.piper_path.as_deref() {
                Some(path) => format!(
                    "TTS_PROVIDER_UNAVAILABLE: 找不到 Piper 可执行文件 `{path}`；请安装 Piper 并修正 piper_path，或切换到 Edge-TTS / 系统语音引擎"
                ),
                None => "TTS_PROVIDER_UNAVAILABLE: 未找到 Piper 可执行文件（本地 ONNX 语音需要安装 Piper 并加入 PATH，或在音色配置中设置 piper_path）；也可以切换到 Edge-TTS / 系统语音引擎".to_string(),
            }
        })?;

        let model_path = PathBuf::from(&cfg.model_path);
        if !model_path.is_file() {
            return Err(format!(
                "TTS_PROVIDER_UNAVAILABLE: 找不到本地 ONNX 模型文件 `{}`；请确认模型已下载并修正 model_path，或切换到 Edge-TTS / 系统语音引擎",
                cfg.model_path
            ));
        }

        synthesize_with_piper(&piper, &model_path, cfg.speaker_id, text, speed).await
    }
}

/// 校验本地 ONNX 配置（供 `TtsManager::validate_config` / 音色保存前校验）。
pub(crate) fn validate_onnx_config(config_json: &str) -> Result<(), String> {
    parse_onnx_config(config_json).map(|_| ())
}

/// 解析并校验本地 ONNX（Piper）配置；任何非法输入都返回明确 `Err`，绝不 panic。
pub(crate) fn parse_onnx_config(config_json: &str) -> Result<OnnxConfig, String> {
    let value: Value = serde_json::from_str(config_json)
        .map_err(|err| format!("TTS_CONFIG_INVALID: local_onnx 配置不是合法 JSON：{err}"))?;
    let obj = value.as_object().ok_or_else(|| {
        "TTS_CONFIG_INVALID: local_onnx 配置必须是 JSON 对象，例如 {\"model_path\":\"models/en_GB-alba-medium.onnx\",\"speaker_id\":0}"
            .to_string()
    })?;

    let model_path = match obj.get("model_path") {
        Some(Value::String(raw)) => raw.trim().to_string(),
        Some(_) => {
            return Err(
                "TTS_CONFIG_INVALID: local_onnx 配置的 model_path 必须是字符串".to_string(),
            );
        }
        None => {
            return Err(
                "TTS_CONFIG_INVALID: local_onnx 配置缺少必填字段 model_path（本地 Piper ONNX 模型文件路径）"
                    .to_string(),
            );
        }
    };
    if model_path.is_empty() {
        return Err("TTS_CONFIG_INVALID: local_onnx 配置的 model_path 不能为空".to_string());
    }

    let speaker_id = match obj.get("speaker_id") {
        None | Some(Value::Null) => 0u32,
        Some(value) => {
            let id = value.as_u64().ok_or_else(|| {
                "TTS_CONFIG_INVALID: local_onnx 配置的 speaker_id 必须是非负整数".to_string()
            })?;
            u32::try_from(id).map_err(|_| {
                format!(
                    "TTS_CONFIG_INVALID: local_onnx 配置的 speaker_id 超出范围（0 ~ {}）",
                    u32::MAX
                )
            })?
        }
    };

    let piper_path = match obj.get("piper_path") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(_) => {
            return Err(
                "TTS_CONFIG_INVALID: local_onnx 配置的 piper_path 必须是字符串".to_string(),
            );
        }
    };

    Ok(OnnxConfig {
        model_path,
        speaker_id,
        piper_path,
    })
}

/// 语速（0.5 ~ 2.0）→ Piper `--length_scale`（语速越快，时长系数越小）：`1 / speed`，clamp 0.5..=2.0。
pub(crate) fn piper_length_scale(speed: f32) -> f32 {
    if !speed.is_finite() || speed <= 0.0 {
        return 1.0;
    }
    (1.0 / speed).clamp(0.5, 2.0)
}

/// Piper 在 Windows 下可能的可执行文件名；Unix 下仅 `piper`。
fn piper_candidates() -> &'static [&'static str] {
    if cfg!(windows) {
        &["piper.exe", "piper"]
    } else {
        &["piper"]
    }
}

/// 在给定目录列表中查找 Piper 可执行文件。
fn find_piper_in_dirs<I>(dirs: I) -> Option<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    let candidates = piper_candidates();
    for dir in dirs {
        for candidate in candidates {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// 解析 Piper 可执行文件：显式 `piper_path` 必须存在；否则在 `PATH` 中查找。
pub(crate) fn resolve_piper_executable(piper_path: Option<&str>) -> Option<PathBuf> {
    match piper_path {
        Some(raw) => {
            let path = PathBuf::from(raw.trim());
            if path.is_file() {
                Some(path)
            } else {
                None
            }
        }
        None => match std::env::var_os("PATH") {
            Some(path_var) => find_piper_in_dirs(std::env::split_paths(&path_var)),
            None => None,
        },
    }
}

/// 调用 Piper：`--model <model> --output_file <tmp.wav>`，文本经 stdin 传入并读取 WAV。
async fn synthesize_with_piper(
    piper: &Path,
    model_path: &Path,
    speaker_id: u32,
    text: &str,
    speed: f32,
) -> Result<Vec<u8>, String> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let workdir = TempWorkDir::new("ielts-lite-tts-piper")?;
    let out_path = workdir.join("output.wav");

    let mut cmd = tokio::process::Command::new(piper);
    cmd.arg("--model").arg(model_path);
    cmd.arg("--output_file").arg(&out_path);
    if speaker_id > 0 {
        cmd.arg("--speaker").arg(speaker_id.to_string());
    }
    // 默认语速只用最通用的 `--model/--output_file` 参数；仅在明确变速时追加 `--length_scale`。
    if (speed - 1.0).abs() > 0.001 {
        cmd.arg("--length_scale")
            .arg(format!("{:.4}", piper_length_scale(speed)));
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|err| {
        format!(
            "TTS_PROVIDER_UNAVAILABLE: 无法启动 Piper（`{}`）：{err}；请确认 piper_path 指向可执行文件，或切换到 Edge-TTS / 系统语音引擎",
            piper.display()
        )
    })?;

    // Piper 从 stdin 逐行读取文本；把换行折叠为空格，确保整段文本作为单个 utterance 合成。
    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(mut stdin) = child.stdin.take() {
        if let Err(err) = stdin.write_all(single_line.as_bytes()).await {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: 向 Piper 写入文本失败（{}）：{err}",
                piper.display()
            ));
        }
        if let Err(err) = stdin.write_all(b"\n").await {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: 向 Piper 写入文本终止符失败（{}）：{err}",
                piper.display()
            ));
        }
        // stdin 在此 drop，关闭管道触发 Piper 推理。
    }

    let output = match tokio::time::timeout(PIPER_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: 等待 Piper 进程失败（{}）：{err}",
                piper.display()
            ));
        }
        Err(_) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: Piper 本地语音合成超时（{PIPER_TIMEOUT_SECS} 秒），请检查模型是否过大或 CPU 是否繁忙"
            ));
        }
    };

    if !output.status.success() {
        let code = output
            .status
            .code()
            .map(|code| code.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        return Err(format!(
            "TTS_SYNTHESIS_FAILED: Piper 本地语音合成失败（退出码 {code}）：{}",
            stderr_snippet(&output.stderr, 400)
        ));
    }

    match tokio::fs::read(&out_path).await {
        Ok(bytes) if !bytes.is_empty() => ensure_wav(&bytes, "Piper 本地语音"),
        Ok(_) => Err(
            "TTS_SYNTHESIS_FAILED: Piper 生成了空的 WAV 文件，请检查模型与输入文本".to_string(),
        ),
        Err(err) => Err(format!(
            "TTS_SYNTHESIS_FAILED: Piper 未生成可读取的 WAV 文件（`{}`）：{err}；请确认 Piper 版本支持 --output_file，且模型文件完整",
            out_path.display()
        )),
    }
}

/// 一次性临时工作目录：离开作用域时尽力清理，避免残留输入/输出文件。
struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn new(prefix: &str) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&path).map_err(|err| {
            format!(
                "TTS_SYNTHESIS_FAILED: 无法创建 Piper 临时目录 `{}`：{err}",
                path.display()
            )
        })?;
        Ok(Self { path })
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
