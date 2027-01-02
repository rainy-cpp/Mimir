//! 离线兜底语音引擎：调用操作系统原生 TTS。
//!
//! - **Windows**：通过 `powershell.exe` 调用 `System.Speech.Synthesis.SpeechSynthesizer`，
//!   输出临时 WAV 后读取字节；使用 `-EncodedCommand`（UTF-16LE → Base64）传静态脚本，
//!   文本/输出路径/音色/语速全部通过环境变量与临时文件传递，**不做任何字符串拼接进命令**，
//!   避免命令注入；以 `CREATE_NO_WINDOW`（0x08000000）启动，不弹出控制台窗口。
//! - **macOS**：尽力调用 `say` 输出 WAV（未在本机验证，失败时返回明确 `Err`）。
//! - **Linux**：尽力调用 `espeak-ng`（回退 `espeak`），文本经 stdin 传入并输出 WAV。
//!
//! 配置格式（`config_json`）：
//! ```json
//! { "voice_name": "Microsoft Zira Desktop" }
//! ```
//! `voice_name` 可省略；为空时使用系统默认语音。

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::infra::http::collapse_and_truncate;

use super::{validate_speed, validate_text, TtsProvider};

/// 系统语音合成超时（PowerShell 冷启动 + 朗读通常 1~5 秒）。
pub(crate) const SYSTEM_TTS_TIMEOUT_SECS: u64 = 30;
const SYSTEM_TTS_TIMEOUT: Duration = Duration::from_secs(SYSTEM_TTS_TIMEOUT_SECS);
/// Windows `CREATE_NO_WINDOW` 进程创建标志。
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 校验并解析后的系统 TTS 配置。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SystemConfig {
    pub(crate) voice_name: Option<String>,
}

/// 系统原生 TTS Provider。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemTtsProvider;

impl SystemTtsProvider {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl TtsProvider for SystemTtsProvider {
    async fn synthesize(
        &self,
        text: &str,
        config_json: &str,
        speed: f32,
    ) -> Result<Vec<u8>, String> {
        let cfg = parse_system_config(config_json)?;
        let text = validate_text(text)?;
        validate_speed(speed)?;

        #[cfg(target_os = "windows")]
        {
            synthesize_windows(text, cfg.voice_name.as_deref(), speed).await
        }
        #[cfg(target_os = "macos")]
        {
            synthesize_macos(text, cfg.voice_name.as_deref(), speed).await
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            synthesize_linux(text, cfg.voice_name.as_deref(), speed).await
        }
        #[cfg(not(any(target_os = "windows", unix)))]
        {
            let _ = (text, cfg.voice_name, speed);
            Err("TTS_PROVIDER_UNAVAILABLE: 当前平台不支持系统原生语音合成，请切换到 Edge-TTS 或 OpenAI 兼容语音引擎".to_string())
        }
    }
}

/// 校验系统 TTS 配置（供 `TtsManager::validate_config` / 音色保存前校验）。
pub(crate) fn validate_system_config(config_json: &str) -> Result<(), String> {
    parse_system_config(config_json).map(|_| ())
}

/// 解析并校验系统 TTS 配置；`voice_name` 可省略/null/空字符串。
pub(crate) fn parse_system_config(config_json: &str) -> Result<SystemConfig, String> {
    let value: Value = serde_json::from_str(config_json)
        .map_err(|err| format!("TTS_CONFIG_INVALID: system 配置不是合法 JSON：{err}"))?;
    let obj = value.as_object().ok_or_else(|| {
        "TTS_CONFIG_INVALID: system 配置必须是 JSON 对象，例如 {\"voice_name\":\"Microsoft Zira Desktop\"}"
            .to_string()
    })?;
    let voice_name = match obj.get("voice_name") {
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
            return Err("TTS_CONFIG_INVALID: system 配置的 voice_name 必须是字符串".to_string());
        }
    };
    Ok(SystemConfig { voice_name })
}

/// 语速（0.5 ~ 2.0）→ Windows `SpeechSynthesizer.Rate`（-10 ~ 10）。
///
/// `System.Speech` 的 Rate 是近似对数的档位（每 +10 约 3 倍速），因此按 `10 * log2(speed)` 映射。
pub(crate) fn windows_rate_for_speed(speed: f32) -> i32 {
    if !speed.is_finite() || speed <= 0.0 {
        return 0;
    }
    ((10.0 * speed.log2()).round() as i32).clamp(-10, 10)
}

/// 语速（0.5 ~ 2.0）→ 英文单词/分钟（espeak / say 的 -s / -r 参数）。
#[cfg(unix)]
pub(crate) fn unix_words_per_minute(speed: f32, base_wpm: f32) -> u32 {
    if !speed.is_finite() || speed <= 0.0 {
        return base_wpm.round() as u32;
    }
    (base_wpm * speed).round().clamp(80.0, 450.0) as u32
}

/// 一次性临时工作目录：离开作用域时尽力清理，避免残留文本/音频临时文件。
struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn new(prefix: &str) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&path).map_err(|err| {
            format!(
                "TTS_SYNTHESIS_FAILED: 无法创建系统语音临时目录 `{}`：{err}",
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

/// 校验引擎输出确为 WAV（RIFF/WAVE 头），避免把错误页/空壳写入缓存。
pub(super) fn ensure_wav(bytes: &[u8], engine_label: &str) -> Result<Vec<u8>, String> {
    if bytes.get(0..4) == Some(b"RIFF".as_slice()) && bytes.get(8..12) == Some(b"WAVE".as_slice()) {
        Ok(bytes.to_vec())
    } else {
        Err(format!(
            "TTS_SYNTHESIS_FAILED: {engine_label} 返回的不是有效 WAV 音频（{} 字节）",
            bytes.len()
        ))
    }
}

pub(super) fn stderr_snippet(bytes: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let snippet = collapse_and_truncate(&text, max_chars);
    if snippet.is_empty() {
        "<无错误输出>".to_string()
    } else {
        snippet
    }
}

// ---------------------------------------------------------------------------
// Windows: PowerShell + System.Speech
// ---------------------------------------------------------------------------

/// 静态 PowerShell 脚本（不包含任何用户输入；所有参数经环境变量/临时文件传入）。
#[cfg(target_os = "windows")]
const WINDOWS_SPEECH_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
try {
  Add-Type -AssemblyName System.Speech
  $textPath = $env:IELTS_TTS_TEXT_FILE
  $outPath = $env:IELTS_TTS_OUT_FILE
  if (-not $textPath -or -not $outPath) { throw 'missing IELTS_TTS_TEXT_FILE / IELTS_TTS_OUT_FILE' }
  $text = [System.IO.File]::ReadAllText($textPath, [System.Text.Encoding]::UTF8)
  if ([string]::IsNullOrWhiteSpace($text)) { throw 'text is empty' }
  $synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
  try {
    $voice = $env:IELTS_TTS_VOICE
    if ($voice -and $voice.Trim().Length -gt 0) {
      try { $synth.SelectVoice($voice.Trim()) } catch { [Console]::Error.WriteLine('voice fallback: ' + $_.Exception.Message) }
    }
    $rate = 0
    [void][int]::TryParse($env:IELTS_TTS_RATE, [ref]$rate)
    if ($rate -lt -10) { $rate = -10 }
    if ($rate -gt 10) { $rate = 10 }
    $synth.Rate = $rate
    $synth.SetOutputToWaveFile($outPath)
    $synth.Speak($text)
  } finally {
    if ($synth) { $synth.Dispose() }
  }
  if (-not (Test-Path -LiteralPath $outPath)) { throw 'output wav was not created' }
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
}
"#;

/// 将脚本编码为 PowerShell `-EncodedCommand` 所需的 Base64（UTF-16LE）。
#[cfg(target_os = "windows")]
pub(crate) fn encode_powershell_command(script: &str) -> String {
    use base64::Engine as _;
    let utf16le: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(utf16le)
}

#[cfg(target_os = "windows")]
async fn synthesize_windows(
    text: &str,
    voice_name: Option<&str>,
    speed: f32,
) -> Result<Vec<u8>, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;

    let workdir = TempWorkDir::new("ielts-lite-tts-sys")?;
    let text_path = workdir.join("input.txt");
    let out_path = workdir.join("output.wav");
    tokio::fs::write(&text_path, text.as_bytes())
        .await
        .map_err(|err| format!("TTS_SYNTHESIS_FAILED: 写入系统语音临时文本失败：{err}"))?;

    let rate = windows_rate_for_speed(speed);
    let encoded_script = encode_powershell_command(WINDOWS_SPEECH_SCRIPT);

    // 先在 std::process::Command 上设置 CREATE_NO_WINDOW，再转成 tokio 异步进程句柄。
    let mut std_cmd = std::process::Command::new("powershell.exe");
    std_cmd
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-EncodedCommand")
        .arg(encoded_script);
    std_cmd.creation_flags(CREATE_NO_WINDOW);

    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.env("IELTS_TTS_TEXT_FILE", &text_path)
        .env("IELTS_TTS_OUT_FILE", &out_path)
        .env("IELTS_TTS_VOICE", voice_name.unwrap_or(""))
        .env("IELTS_TTS_RATE", rate.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|err| {
        format!(
            "TTS_PROVIDER_UNAVAILABLE: 无法启动 Windows PowerShell 以调用系统原生语音（powershell.exe）：{err}"
        )
    })?;

    let output = match tokio::time::timeout(SYSTEM_TTS_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: 等待 Windows 系统语音进程失败：{err}"
            ));
        }
        Err(_) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: Windows 系统语音合成超时（{SYSTEM_TTS_TIMEOUT_SECS} 秒），请稍后重试或切换到其他语音引擎"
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
            "TTS_SYNTHESIS_FAILED: Windows 系统语音合成失败（powershell 退出码 {code}）：{}",
            stderr_snippet(&output.stderr, 400)
        ));
    }

    let bytes = match tokio::fs::read(&out_path).await {
        Ok(bytes) => bytes,
        Err(err) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: Windows 系统语音未生成可读取的 WAV 文件：{err}"
            ));
        }
    };
    ensure_wav(&bytes, "Windows 系统语音")
}

// ---------------------------------------------------------------------------
// Linux: espeak-ng / espeak
// ---------------------------------------------------------------------------

#[cfg(all(unix, not(target_os = "macos")))]
async fn synthesize_linux(
    text: &str,
    voice_name: Option<&str>,
    speed: f32,
) -> Result<Vec<u8>, String> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let workdir = TempWorkDir::new("ielts-lite-tts-espeak")?;
    let out_path = workdir.join("output.wav");
    let wpm = unix_words_per_minute(speed, 175.0);
    let voice = voice_name.unwrap_or("en-gb");
    let mut missing: Vec<String> = Vec::new();

    for bin in ["espeak-ng", "espeak"] {
        let _ = tokio::fs::remove_file(&out_path).await;
        let mut cmd = tokio::process::Command::new(bin);
        cmd.arg("-v")
            .arg(voice)
            .arg("-s")
            .arg(wpm.to_string())
            .arg("-w")
            .arg(&out_path)
            .arg("--stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                missing.push(bin.to_string());
                continue;
            }
            Err(err) => {
                return Err(format!(
                    "TTS_SYNTHESIS_FAILED: 无法启动 Linux 系统语音引擎 {bin}：{err}"
                ));
            }
        };

        // 文本经 stdin 传入，不经过 shell 参数解析。
        if let Some(mut stdin) = child.stdin.take() {
            if let Err(err) = stdin.write_all(text.as_bytes()).await {
                return Err(format!(
                    "TTS_SYNTHESIS_FAILED: 向 Linux 系统语音引擎 {bin} 写入文本失败：{err}"
                ));
            }
            // stdin 在此 drop，关闭管道让 espeak 开始合成。
        }

        let output = match tokio::time::timeout(SYSTEM_TTS_TIMEOUT, child.wait_with_output()).await
        {
            Ok(Ok(output)) => output,
            Ok(Err(err)) => {
                return Err(format!(
                    "TTS_SYNTHESIS_FAILED: 等待 Linux 系统语音引擎 {bin} 失败：{err}"
                ));
            }
            Err(_) => {
                return Err(format!(
                    "TTS_SYNTHESIS_FAILED: Linux 系统语音引擎 {bin} 合成超时（{SYSTEM_TTS_TIMEOUT_SECS} 秒）"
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
                "TTS_SYNTHESIS_FAILED: Linux 系统语音引擎 {bin} 合成失败（退出码 {code}）：{}",
                stderr_snippet(&output.stderr, 400)
            ));
        }

        let bytes = tokio::fs::read(&out_path).await.map_err(|err| {
            format!("TTS_SYNTHESIS_FAILED: Linux 系统语音引擎 {bin} 未生成可读取的 WAV 文件：{err}")
        })?;
        return ensure_wav(&bytes, &format!("Linux 系统语音（{bin}）"));
    }

    Err(format!(
        "TTS_PROVIDER_UNAVAILABLE: 未找到 Linux 系统语音引擎（已尝试 espeak-ng / espeak，缺失：{}）；请安装 espeak-ng，或切换到 Edge-TTS / OpenAI 兼容语音引擎",
        if missing.is_empty() {
            "未知".to_string()
        } else {
            missing.join("、")
        }
    ))
}

// ---------------------------------------------------------------------------
// macOS: say
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
async fn synthesize_macos(
    text: &str,
    voice_name: Option<&str>,
    speed: f32,
) -> Result<Vec<u8>, String> {
    use std::process::Stdio;

    let workdir = TempWorkDir::new("ielts-lite-tts-say")?;
    let text_path = workdir.join("input.txt");
    let out_path = workdir.join("output.wav");
    tokio::fs::write(&text_path, text.as_bytes())
        .await
        .map_err(|err| format!("TTS_SYNTHESIS_FAILED: 写入 macOS 系统语音临时文本失败：{err}"))?;

    let wpm = unix_words_per_minute(speed, 180.0);
    let mut cmd = tokio::process::Command::new("say");
    cmd.arg("-r").arg(wpm.to_string());
    if let Some(voice) = voice_name.map(str::trim).filter(|voice| !voice.is_empty()) {
        cmd.arg("-v").arg(voice);
    }
    cmd.arg("-o")
        .arg(&out_path)
        .arg("--data-format=LEI16@22050")
        .arg("-f")
        .arg(&text_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            "TTS_PROVIDER_UNAVAILABLE: 未找到 macOS 系统语音命令 say；请切换到 Edge-TTS 或 OpenAI 兼容语音引擎".to_string()
        } else {
            format!("TTS_SYNTHESIS_FAILED: 无法启动 macOS 系统语音 say：{err}")
        }
    })?;

    let output = match tokio::time::timeout(SYSTEM_TTS_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: 等待 macOS 系统语音 say 失败：{err}"
            ));
        }
        Err(_) => {
            return Err(format!(
                "TTS_SYNTHESIS_FAILED: macOS 系统语音合成超时（{SYSTEM_TTS_TIMEOUT_SECS} 秒）"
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
            "TTS_SYNTHESIS_FAILED: macOS 系统语音合成失败（退出码 {code}）：{}",
            stderr_snippet(&output.stderr, 400)
        ));
    }

    let bytes = tokio::fs::read(&out_path).await.map_err(|err| {
        format!("TTS_SYNTHESIS_FAILED: macOS 系统语音未生成可读取的 WAV 文件：{err}")
    })?;
    ensure_wav(&bytes, "macOS 系统语音")
}
