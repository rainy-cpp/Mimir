# Mimir

[![Release](https://img.shields.io/github/v/release/rainy-cpp/Mimir?display_name=tag&sort=semver)](https://github.com/rainy-cpp/Mimir/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D4)](https://github.com/rainy-cpp/Mimir/releases/latest)
[![License](https://img.shields.io/github/license/rainy-cpp/Mimir)](LICENSE)
[![CI](https://github.com/rainy-cpp/Mimir/actions/workflows/ci.yml/badge.svg)](https://github.com/rainy-cpp/Mimir/actions/workflows/ci.yml)

**Mimir** is a local-first desktop IELTS study studio built with **Vue 3 + TypeScript** and **Rust + Tauri 2 + SQLite**. It unifies sentence-level listening dictation, reading practice, writing diagnostics, speaking rehearsal, vocabulary management, and FSRS spaced repetition — keeping all user study data on your device by default.

## Key Features

- **Listening & Dictation**: Sentence-segmented audio playback, cloze drills, shadowing mode, waveform scrubbing, and raw audio import.
- **Reading & Paraphrase Vault**: Passage reader with instant selection lookup (`EN -> ZH` / `ZH -> EN`), question drills, and a structured synonym/paraphrase vault linked to writing practice.
- **Writing Studio**: Guided and free essay editors with real-time offline readability/lexical diagnostics (`harper-core` local grammar checking) and optional OpenAI-compatible AI feedback.
- **Speaking Studio**: Cue-card rehearsal with IELTS Part 2 timer (1-min prep + 2-min speaking), local audio recording, and optional on-device ASR/TTS (`sherpa-onnx` + pluggable TTS).
- **Vocabulary & FSRS Review**: Embedded offline dictionary (`ecdict_lite.db`), dual-track FSRS spaced repetition scheduling, and study plan heatmaps.
- **Local-First Backup & LAN Sync**: Single-file `.mimir-backup` export/import and HMAC-SHA256 authenticated LAN sync across devices.
- **Clean Windows Packaging**: Standard NSIS installer supporting per-user or per-machine installation, automatic WebView2 bootstrap, and full uninstallation with optional app-data cleanup.

## Architecture

Mimir enforces a strict unidirectional boundary between the Vue 3 UI and the Rust backend: all frontend-to-backend communication passes through `src/api/*.ts` over Tauri 2 IPC commands, while pure domain algorithms live in the standalone `mimir-core` crate.

```mermaid
flowchart TB
    subgraph FE["Frontend — Vue 3 + TypeScript + Pinia (WebView2)"]
        direction TB
        UI["Feature Views & Modals<br/>Listening · Reading · Writing · Speaking<br/>Vocab · Review · AI Coach · Onboarding · Settings"]
        STATE["State & Composables<br/>Pinia Stores · useAudioClip · useOnboarding · useTheme<br/>Offline Writing Diagnostics"]
        API["Typed IPC Gateway (src/api/*.ts)<br/>Single invoke() & event listener entry point"]
        UI --> STATE --> API
    end

    IPC{{"Tauri 2 Bridge<br/>#[tauri::command] JSON IPC · Asset Protocol · Native Dialogs"}}
    API <==> IPC

    subgraph BE["Backend — Rust + Tauri 2 (src-tauri)"]
        direction TB
        CMD["Command & Feature Layer (src/features/*)<br/>listening · reading · writing · speaking · vocab · review<br/>paraphrase · ai_coach · syntax · translation · sync · dev"]
        CORE["Pure Domain Crate (crates/mimir-core)<br/>FSRS Scheduler · Diff & Scoring · Sync Merge · Parsers"]
        RUNTIME["Local AI & Media Engines<br/>ort (ONNX Runtime) · sherpa-onnx (ASR/TTS)<br/>harper-core (GEC) · symphonia (Audio) · msedge-tts"]
        INFRA["Storage & Network Infrastructure (src/infra/*)<br/>SQLite WAL + Migrations · .mimir-backup Archive<br/>HMAC-SHA256 LAN Sync · Optional LLM HTTP Client"]

        CMD --> CORE
        CMD --> RUNTIME
        CMD --> INFRA
    end

    IPC <==> CMD

    subgraph LOCAL["Local Device Storage & Optional Peers"]
        direction LR
        DB[("SQLite Database<br/>%APPDATA%/com.ieltslite.app")]
        RES[("Bundled Resources<br/>ecdict_lite.db · Vocab Chapters · Demo Pack")]
        LAN["LAN Peer /<br/>OpenAI-Compatible API (Optional)"]
    end

    INFRA <--> DB
    RUNTIME --> RES
    INFRA <-.-> LAN
```

## Download & Installation (Windows)

Download the latest Windows installer from the [**GitHub Releases**](https://github.com/rainy-cpp/Mimir/releases/latest) page:

1. Download **`Mimir_2.0.0_x64-setup.exe`** (and optionally verify its checksum against `SHA256SUMS.txt`).
2. Run the installer and choose either:
   - **Current user only** (no administrator privileges required, installs to `%LOCALAPPDATA%\Mimir`), or
   - **All users** (installs to `C:\Program Files\Mimir`).
3. If Microsoft Edge WebView2 Runtime is missing, the installer downloads and installs it automatically.
4. On first launch, follow the built-in onboarding dialog to set your target exam, optional AI API or offline models, and import study materials.

### Uninstallation

Mimir ships with a standard Windows NSIS uninstaller (`uninstall.exe`) registered in Windows Apps & Features:

- Open **Windows Settings → Apps → Installed apps**, find **Mimir**, and click **Uninstall**; or
- Run `uninstall.exe` directly inside the installation directory.

During uninstallation, an optional **"Delete app data"** checkbox lets you decide whether to remove local databases and caches (`%APPDATA%\com.ieltslite.app` and `%LOCALAPPDATA%\com.ieltslite.app`) or keep them for a future reinstall. Silent cleanup is also supported via `uninstall.exe /S /DELETEAPPDATA`.

## User Data Import

Mimir ships with a built-in dictionary, demo listening tracks, and vocabulary chapters. To import your own IELTS audio packs, reading banks, or vocabulary lists, see [`docs/USER_DATA_IMPORT_GUIDE.md`](docs/USER_DATA_IMPORT_GUIDE.md) (also accessible in-app under **Settings → Guide**).

## Development & Build from Source

### Prerequisites

- Windows 10/11 x64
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

This project is licensed under the [MIT License](LICENSE). Third-party runtime notices are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
