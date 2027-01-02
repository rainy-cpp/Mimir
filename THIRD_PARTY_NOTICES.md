# 第三方组件与数据声明

IELTS-Lite 本体遵循 [MIT License](./LICENSE)。以下组件/数据由第三方提供，分别遵循其自身许可；本文件为交付时的合规提示，不构成法律意见。

## 1. 内置词典数据 ECDICT

- 来源：[skywind3000/ECDICT](https://github.com/skywind3000/ECDICT)，release `1.0.28` / master 快照 `39cfb967…`。
- 许可：**MIT**。完整原文见 [`docs/legal/ECDICT_LICENSE.txt`](./docs/legal/ECDICT_LICENSE.txt)，来源/修改说明见 [`docs/legal/ECDICT_NOTICE.md`](./docs/legal/ECDICT_NOTICE.md)。
- 本项目的修改：抽取 IELTS/TOEFL/CET/考研/高频等约 2 万词条，生成精简只读库 `src-tauri/resources/ecdict_lite.db`（**20,655 词条，4.60 MB**）；其中 22 个为花园语料新增词形（20 条上游词条 + 本项目本地编写的 `month's` / `five-minute` 派生词条，详见 `docs/legal/ECDICT_NOTICE.md`）。脚本 `scripts/data/build_ecdict_lite.py` 可复现。词典数据原文由上游提供，项目不保证释义/音标准确完整；`viewing` 等少量词条释义有上游局限（见 `docs/legal/ECDICT_NOTICE.md`）。
- `phonetic_uk` / `phonetic_us` 当前同源于 ECDICT 单一 `phonetic` 字段，已在数据与界面注明；后续可替换为多音标词典。

## 2. 内置演示音频与文本

- **31 句**演示文本（`src-tauri/resources/demo/*.srt`：8 + 8 + 15 句）为本项目原创示例，随项目 MIT 许可发布；其中 `garden.srt` 的 15 句「屋顶社区花园」短文为 v1.2 新增。
- 演示音频 `renting.mp3` / `campus.mp3` / `garden.mp3` 使用微软 Edge 在线“大声朗读”（Read Aloud）神经语音经 `edge-tts` 合成（en-GB-SoniaNeural / en-GB-RyanNeural），仅作为离线功能演示；详细参数、时间轴与复现方式见 `src-tauri/resources/demo/SOURCES.md` 与 `scripts/data/README.md`。
- **注意**：Edge Read Aloud 属微软在线服务，不是正式授权的离线语音模型；若将本应用用于商业发布/再分发，请自行评估微软服务条款，或替换为拥有明确再分发许可的语音（系统本地语音 / 自备 Piper / 自购 OpenAI 兼容服务），并重新生成演示音频。代码中的 Edge provider 依赖第三方 crate `msedge-tts`（MIT OR Apache-2.0），同样不附带微软服务可用性/授权担保。

## 2.1 写作素材与样例（v1.3）

- `src-tauri/resources/writing_seed.json`（16 条）与 `scripts/data/writing/` 下的示例短文、导入样例、LLM mock fixtures 均为本项目原创示例文本，随项目 MIT 许可发布；用于演示与测试，不代表官方雅思题目或评分。
- 应用内写作素材库可继续导入用户自己的 JSON/CSV 素材；用户导入内容与其使用责任归用户所有。
- 本地语法预检使用 `harper-core`（Apache-2.0，Automattic/Harper）；其规则/词典随依赖分发，详见 `Cargo.lock` 与 crate 内 LICENSE。Harper 规则是通用英文写作检查，不等同于雅思官方评分或人工批改。
- 批改/教练功能连接用户自行配置的 OpenAI 兼容服务；本仓库不包含任何真实 LLM API Key，也不捆绑收费模型。`scripts/e2e/llm-mock.mjs` 仅本地 QA 使用、不随应用分发。

## 2.2 口语与离线读音纠正（v1.5.0）

- **sherpa-onnx 2.0.4**（Rust crate `sherpa-onnx` + `sherpa-onnx-sys`；上游 k2-fsa/sherpa-onnx）：Apache-2.0。应用随 Windows 包分发其官方预编译动态库 `sherpa-onnx-c-api.dll`（`src-tauri/resources/native/win-x64/`，许可原文见同目录 `LICENSE-sherpa-onnx.txt`）。
- **ONNX Runtime**（微软）：MIT。随 sherpa-onnx 预编译包分发 `onnxruntime.dll` 与 `onnxruntime_providers_shared.dll`；许可原文见 `src-tauri/resources/native/win-x64/LICENSE-onnxruntime.txt`。所有模型推理均在本机进行；未使用云端语音识别。
- **外置模型不入安装包**：Whisper tiny.en ONNX 模型（OpenAI Whisper 权重，MIT，经 k2-fsa/sherpa-onnx 发布的 `sherpa-onnx-whisper-tiny.en` 格式；约 118 MB 压缩包/模型文件约 100–215 MB）默认从 k2-fsa/sherpa-onnx GitHub Releases 按需下载到用户本机 `%APPDATA%\com.ieltslite.app\models\`，或由用户从本地文件夹导入。模型不随 IELTS-Lite 安装包/便携版分发；其许可与后续更新以上游发布为准。
- **发音评估**：本版使用离线 ASR 识别文本 + 内置 ECDICT 音标（见 §1）转写 IPA + 音素 Diff（`core/phoneme_diff.rs`）+ 纯 Rust YIN 语调曲线（`core/pitch_analyzer.rs`），不是 wav2vec2 音素模型或人工/官方评分；结果仅作练习参考。
- **边缘情况**：下载/导入的模型文件由用户自行提供；应用仅做文件名/大小/校验与本地加载，不保证任意第三方 ONNX 模型兼容。Android 构建/真实手机验证未在本机完成（见 `docs/09` §15）。

## 3. 主要开源依赖

| 组件                                                                                                                                                                                                                                                                                                    | 用途                  | 许可（以上游为准）                                                                                                                                            |
| :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | :-------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Tauri 2 / tauri-build / plugins (dialog, log)                                                                                                                                                                                                                                                           | 跨平台桌面壳与 IPC    | Apache-2.0 OR MIT                                                                                                                                             |
| Rust crates: serde / serde_json / thiserror / tokio / reqwest / rusqlite / sha2 / hex / uuid / chrono / rand / async-trait / base64 / log / winreg / msedge-tts / tempfile / **harper-core** / **zip** / **quick-xml** / **csv** / **sherpa-onnx** / **hound** / **bzip2** / **tar** / **futures-util** | 后端、本地 GEC 与语音 | 分别 MIT / Apache-2.0 / BSD-3-Clause 等；`harper-core`、`sherpa-onnx` 为 Apache-2.0；`onnxruntime` 为 MIT；完整列表与许可见 `src-tauri/Cargo.lock` 及各 crate |
| Vue 3 / Pinia / Vite / TypeScript / Tailwind CSS / Vitest / Vue Test Utils / ESLint / Prettier / lucide-vue-next / Playwright Core (dev)                                                                                                                                                                | 前端与测试            | MIT / Apache-2.0 / ISC / BSD 等；见 `package-lock.json`                                                                                                       |
| Manrope Variable、Fraunces Variable（@fontsource-variable）                                                                                                                                                                                                                                             | 本地打包字体          | SIL Open Font License 1.1                                                                                                                                     |
| ECDICT                                                                                                                                                                                                                                                                                                  | 离线词典              | MIT                                                                                                                                                           |
| NSIS（通过 Tauri bundler 使用）                                                                                                                                                                                                                                                                         | Windows 安装包        | zlib/libpng 等（NSIS 许可）                                                                                                                                   |

- `src-tauri/Cargo.lock` 与 `package-lock.json` 锁定交付时解析到的完整依赖；逐个依赖的版权与许可文本可通过 `cargo metadata` / `node_modules` 包内 LICENSE 获取。项目未修改第三方源码。
- 本应用未包含任何真实的 OpenAI API Key、WebDAV 账号或用户个人数据。
- 应用内「OpenAI 兼容 API」「WebDAV」「Edge TTS」「Piper」功能连接的是用户自行配置的第三方服务/本地模型；其可用性、费用、隐私与合规由使用者与相应服务提供方约定。
