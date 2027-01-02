<div align="center">

# Mimir

**本地优先的雅思桌面学习工作台（Vue 3 + TypeScript / Rust + Tauri 2 + SQLite）**

[![Release](https://img.shields.io/github/v/release/rainy-cpp/Mimir?display_name=tag&sort=semver)](https://github.com/rainy-cpp/Mimir/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D4)](https://github.com/rainy-cpp/Mimir/releases/latest)
[![License](https://img.shields.io/github/license/rainy-cpp/Mimir)](LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/rainy-cpp/Mimir/ci.yml?branch=main&label=CI)](https://github.com/rainy-cpp/Mimir/actions/workflows/ci.yml)

[English](README.md) · **简体中文**

</div>

---

**Mimir** 是一款基于 **Vue 3 + TypeScript** 与 **Rust + Tauri 2 + SQLite** 构建的本地优先雅思桌面学习应用。软件整合了逐句精听与听写、阅读题库练习、写作诊断与语法检查、口语计时与本地录音、离线词典以及 FSRS 间隔复习，所有学习记录默认仅保存在本机。

## 核心功能

- **听力与精听训练**：支持逐句切分播放、挖空听写、跟读模式、波形跳转以及原始音频导入。
- **阅读练习与同义替换库**：支持划词即时中英互查（`EN → ZH` / `ZH → EN`）、题型练习，并可将阅读中的同义替换结构化沉淀至替换库，在写作界面直接检索复用。
- **写作训练工作台**：提供引导写作与自由写作编辑器，支持实时离线词汇与可读性诊断、本地语法检查（`harper-core`）及可选的 OpenAI 兼容接口批改。
- **口语练习与 Part 2 计时器**：内置雅思口语 Part 2 标准计时流程（1 分钟准备 + 2 分钟陈述）、本地录音，并支持按需下载端侧语音识别与合成模型（`sherpa-onnx` + 可插拔音色）。
- **词汇本与 FSRS 复习**：内置离线词典（`ecdict_lite.db`）与 22 章雅思主题词书，提供双轨 FSRS 间隔复习调度与学习热力图统计。
- **本地备份与局域网同步**：支持单文件 `.mimir-backup` 导出/恢复，以及基于 HMAC-SHA256 挑战认证的局域网设备同步与音频资产自动回链。
- **规范 Windows 安装与卸载**：采用 NSIS 安装包，支持当前用户（免管理员权限）与所有用户两种安装模式，缺失时自动引导安装 WebView2，并提供完整卸载与可选应用数据清理。

## 系统架构

Mimir 在前端界面与 Rust 后端之间采用严格的单向分层边界：所有前端请求均经由 `src/api/*.ts` 的类型化网关通过 Tauri 2 IPC 转发，纯领域算法独立沉淀在零 IO 的 `mimir-core` 库中，本地模型推理与音视频解码均通过 `spawn_blocking` 隔离执行。

<p align="center">
  <a href="docs/assets/architecture-zh.svg">
    <img src="docs/assets/architecture-zh.svg" alt="Mimir 前后端系统架构图" width="100%" />
  </a>
</p>

## 下载与安装（Windows）

前往 [**GitHub Releases**](https://github.com/rainy-cpp/Mimir/releases/latest) 页面下载最新 Windows 安装包：

1. 下载 **`Mimir_2.0.0_x64-setup.exe`**（可选：使用 `SHA256SUMS.txt` 校验文件完整性）。
2. 双击运行安装程序，按需选择安装模式：
   - **仅为当前用户安装**（无需管理员权限，默认安装到 `%LOCALAPPDATA%\Mimir`）；或
   - **为所有用户安装**（默认安装到 `C:\Program Files\Mimir`）。
3. 若系统未安装 Microsoft Edge WebView2 Runtime，安装程序会自动联网补全。
4. 首次启动后可按内置引导依次设置目标考试、可选在线 AI 接口或离线模型，以及导入个人学习资料。

### 卸载说明

安装包自带标准 Windows NSIS 卸载程序（`uninstall.exe`），并已注册至 Windows 系统应用列表：

- 打开 **Windows 设置 → 应用 → 已安装的应用**，找到 **Mimir** 并点击 **卸载**；或
- 直接运行安装目录中的 `uninstall.exe`。

卸载确认页面提供可选的 **「删除应用数据（Delete app data）」** 复选框，可自由选择彻底清除本地数据库与缓存（`%APPDATA%\com.ieltslite.app` 与 `%LOCALAPPDATA%\com.ieltslite.app`）或予以保留供重装复用；同时支持静默卸载参数 `uninstall.exe /S /DELETEAPPDATA`。

## 用户数据导入指南

安装包已随附离线词典、示例精听音频及 22 章词汇文本。如需导入个人雅思听力套题、阅读题库或词表，请查阅 [`docs/USER_DATA_IMPORT_GUIDE.md`](docs/USER_DATA_IMPORT_GUIDE.md)（软件内 **设置 → 使用说明** 亦可直接查看并一键复制目录模板）。

## 本地开发与源码构建

### 环境要求

- Windows 10 / 11 x64
- Node.js >= 22
- Rust stable 工具链（`rustup`，Edition 2021，MSRV `1.92`）
- Microsoft Edge WebView2 Runtime

### 常用命令

```powershell
git clone https://github.com/rainy-cpp/Mimir.git
cd Mimir
npm ci

# 启动桌面端开发模式
npm run tauri:dev

# 运行前端与 Rust 校验门禁
npm run check
npm run format:check
npm run check:rust

# 打包 Windows NSIS 安装包（输出目录：src-tauri/target/release/bundle/nsis/）
npm run tauri:build
```

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。第三方运行时组件许可声明详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
