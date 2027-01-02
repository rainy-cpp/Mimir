<div align="center">

# Mimir

**Local-First Desktop IELTS Learning Studio (Vue 3 + TypeScript / Rust + Tauri 2 + SQLite)**

[![Release](https://img.shields.io/github/v/release/rainy-cpp/Mimir?display_name=tag&sort=semver)](https://github.com/rainy-cpp/Mimir/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D4)](https://github.com/rainy-cpp/Mimir/releases/latest)
[![License](https://img.shields.io/github/license/rainy-cpp/Mimir)](LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/rainy-cpp/Mimir/ci.yml?branch=main&label=CI)](https://github.com/rainy-cpp/Mimir/actions/workflows/ci.yml)

**English** · [简体中文](README.zh-CN.md)

</div>

---

**Mimir** is a local-first desktop IELTS study workspace built with **Vue 3 + TypeScript** and **Rust + Tauri 2 + SQLite**. It brings together sentence-level listening dictation, reading practice, writing diagnostics, speaking rehearsal, vocabulary review, and FSRS spaced repetition while keeping all personal study records on your own device by default.

## Key Features

- **Listening & Dictation**: Sentence-segmented playback, cloze drills, shadowing mode, waveform navigation, and raw audio import.
- **Reading & Paraphrase Vault**: Passage reader with instant selection lookup (`EN → ZH` / `ZH → EN`), question drills, and a structured paraphrase vault linked directly to writing practice.
- **Writing Studio**: Guided and free essay editors with real-time offline lexical/readability diagnostics, local grammar checking (`harper-core`), and optional OpenAI-compatible AI feedback.
- **Speaking Studio**: Cue-card rehearsal with an IELTS Part 2 timer (1-minute preparation + 2-minute speaking), local audio recording, and optional on-device ASR/TTS (`sherpa-onnx` + pluggable voices).
- **Vocabulary & FSRS Review**: Embedded offline dictionary (`ecdict_lite.db`), 22 bundled IELTS vocabulary chapters, dual-track FSRS spaced repetition, and study plan heatmaps.
- **Local-First Backup & LAN Sync**: Single-file `.mimir-backup` export/import and HMAC-SHA256 authenticated LAN sync with automatic audio asset linking.
- **Standard Windows Packaging**: NSIS installer supporting both current-user (non-admin) and all-users installation, automatic WebView2 bootstrap, and full uninstallation with optional app-data cleanup.

## System Architecture

Mimir enforces a strict unidirectional boundary between the Vue 3 interface and the Rust backend: all frontend calls pass through typed gateways in `src/api/*.ts` over Tauri 2 IPC commands, pure algorithms live in the zero-IO `mimir-core` crate, and heavy inference or media decoding runs off the main thread via `spawn_blocking`.

<p align="center">
  <a href="docs/assets/architecture.svg">
    <img src="docs/assets/architecture.svg" alt="Mimir Full-Stack System Architecture" width="100%" />
  </a>
</p>

## Download & Installation (Windows)

Download the latest Windows installer from the [**GitHub Releases**](https://github.com/rainy-cpp/Mimir/releases/latest) page:

1. Download **`Mimir_2.0.0_x64-setup.exe`** (optionally verify its checksum against `SHA256SUMS.txt`).
2. Run the installer and choose either:
   - **Current user only** (no administrator privileges required; installs to `%LOCALAPPDATA%\Mimir`), or
   - **All users** (installs to `C:\Program Files\Mimir`).
3. If Microsoft Edge WebView2 Runtime is not present, the installer downloads and installs it automatically.
4. On first launch, complete the onboarding dialog to configure your target exam, optional AI API or local models, and study material imports.

### Uninstallation

Mimir includes a standard Windows NSIS uninstaller (`uninstall.exe`) registered in Windows Apps & Features:

- Open **Windows Settings → Apps → Installed apps**, locate **Mimir**, and select **Uninstall**; or
- Run `uninstall.exe` directly inside the installation directory.

During uninstallation, an optional **"Delete app data"** checkbox lets you choose whether to remove local databases and caches (`%APPDATA%\com.ieltslite.app` and `%LOCALAPPDATA%\com.ieltslite.app`) or keep them for a future reinstall. Silent cleanup is also supported via `uninstall.exe /S /DELETEAPPDATA`.

## User Data Import

Mimir ships with an embedded offline dictionary, demo listening tracks, and 22 vocabulary chapters. To import your own IELTS audio packs, reading banks, or vocabulary lists, see [`docs/USER_DATA_IMPORT_GUIDE.md`](docs/USER_DATA_IMPORT_GUIDE.md) (also available in-app under **Settings → Guide**).

## Development & Build from Source

### Prerequisites

- Windows 10 / 11 x64
- Node.js >= 22
- Rust stable toolchain (`rustup`, Edition 2021, MSRV `1.92`)
- Microsoft Edge WebView2 Runtime

### Commands

```powershell
git clone https://github.com/rainy-cpp/Mimir.git
cd Mimir
npm ci

# Start desktop app in development mode
npm run tauri:dev

# Run frontend and Rust verification gates
npm run check
npm run format:check
npm run check:rust

# Build Windows NSIS installer (output: src-tauri/target/release/bundle/nsis/)
npm run tauri:build
```

## License

Licensed under the [MIT License](LICENSE). Third-party runtime notices are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
