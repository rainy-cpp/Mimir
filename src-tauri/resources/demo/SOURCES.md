# Demo Audio Sources / 内置演示音频来源与生成说明

本目录下有三套精听演示材料（`renting.*`、`campus.*`、`garden.*`），用于 IELTS-Lite 离线体验、精听/Diff 验收及右侧边栏多材料自由选择：

- `renting`（租房咨询，8 句对话）与 `campus`（校园图书馆，8 句独白）：v1.0/v1.1 起内置的 8 句材料，`catalogVersion = 1`。
- `garden`（屋顶社区花园 · Rooftop Community Garden，15 句原创短文）：**v1.2 新增的本地语料**，用于“本地语料库导入一个十几句的短文试试”与材料列表扩展，`catalogVersion = 2`。

## 1. 来源与权利说明

- **文本**：三套合计 31 句（8 + 8 + 15）均为本项目原创的英语听力风格示例文本，不是剑桥雅思或任何已出版试题的原文，也不包含第三方版权文本。文本与 `scripts/data/generate_demo_audio.py` 中的 `DATASETS` 常量逐字一致。
- **音频**：100% 合成语音，不含真人录音、音乐或环境音效。使用 Microsoft Edge 在线神经语音（通过开源客户端 `edge-tts` 调用），英语英音（en-GB）音色：`en-GB-SoniaNeural`（女声）、`en-GB-RyanNeural`（男声）。
- **使用范围**：合成语音仅作为本项目的离线演示资产随包提供；Microsoft Edge-TTS 的语音输出受 Microsoft 适用条款约束，不等同于 ECDICT 的 MIT 许可。若将来用于商业再分发，请自行评估/替换为自建 TTS。
- **生成方式**：`scripts/data/generate_demo_audio.py`（本目录所有 MP3 / SRT / manifest / 本文件均可由该脚本重建；`--only KEY` 可只重建指定材料而不改写其它材料）。
- **稳定材料 ID**：`manifest.json` 每条记录带固定 `id`：renting `mat_4356474dbdaf637ab358f4d6`、campus `mat_ffe7830d12b2921f6ff3f5fe`、garden `mat_7a4e9c2b1d6f8035a1c4e9b7`。它们是固定引用，**不是**音频/SRT 内容哈希：重新合成后文件哈希改变仍沿用同一 ID，用于既有用户数据升级与跨设备同步、保留用户听写/复习历史并与旧版本兼容（数据迁移由后端处理）。
- **catalogVersion 与顺序**：`catalogVersion` 标识材料目录代际——`renting`/`campus` 为 `1`（初始内置材料），`garden` 为 `2`（v1.2 新增语料）；它不是音频内容版本号，用于后端判断目录版本/旧库升级。manifest 顺序固定为 **renting → campus → garden**，每条字段为 `id`、`catalogVersion`、`title`、`audioFile`、`srtFile`。

## 2. 文件清单

| 文件 | 大小 (bytes) | 时长 (s) | 格式 | 说明 |
| :--- | ---: | ---: | :--- | :--- |
| `renting.mp3` | 539,863 | 33.698 | MP3, 44.1 kHz mono, 128 kbps CBR, ID3v2.3 | 租房咨询 · Renting a Flat（8 句，2 种音色，catalogVersion 1） |
| `renting.srt` | 791 | — | UTF-8 (无 BOM), LF | 8 条字幕，起止见下表 |
| `campus.mp3` | 621,367 | 38.792 | MP3, 44.1 kHz mono, 128 kbps CBR, ID3v2.3 | 校园图书馆 · Campus Library（8 句，1 种音色，catalogVersion 1） |
| `campus.srt` | 825 | — | UTF-8 (无 BOM), LF | 8 条字幕，起止见下表 |
| `garden.mp3` | 1,286,780 | 80.379 | MP3, 44.1 kHz mono, 128 kbps CBR, ID3v2.3 | 屋顶社区花园 · Rooftop Community Garden（15 句，1 种音色，catalogVersion 2） |
| `garden.srt` | 1,925 | — | UTF-8 (无 BOM), LF | 15 条字幕，起止见下表 |
| `manifest.json` | 570 | — | UTF-8 JSON 数组 | 稳定 `id` + `catalogVersion` + 标题/顺序（`id` / `catalogVersion` / `title` / `audioFile` / `srtFile`） |
| `SOURCES.md` | — | — | Markdown | 本来源说明 |

`manifest.json` 原样内容：

```json
[
  {
    "id": "mat_4356474dbdaf637ab358f4d6",
    "catalogVersion": 1,
    "title": "租房咨询 · Renting a Flat",
    "audioFile": "renting.mp3",
    "srtFile": "renting.srt"
  },
  {
    "id": "mat_ffe7830d12b2921f6ff3f5fe",
    "catalogVersion": 1,
    "title": "校园图书馆 · Campus Library",
    "audioFile": "campus.mp3",
    "srtFile": "campus.srt"
  },
  {
    "id": "mat_7a4e9c2b1d6f8035a1c4e9b7",
    "catalogVersion": 2,
    "title": "屋顶社区花园 · Rooftop Community Garden",
    "audioFile": "garden.mp3",
    "srtFile": "garden.srt"
  }
]
```

## 3. 语音与生成参数

| 材料 | 音色分配（按句） | 语速 (Edge-TTS rate) | 语音引擎 | 编码 |
| :--- | :--- | :--- | :--- | :--- |
| 租房咨询 `renting` | 单数句 `en-GB-SoniaNeural`（女声）/ 双数句 `en-GB-RyanNeural`（男声），男女交替 | `0%`（Edge-TTS 线上参数 `+0%`，默认/自然听力语速） | Edge-TTS（`edge-tts` 7.4.3） | ffmpeg/libmp3lame, 44.1 kHz mono, 128 kbps CBR, ID3v2.3, Xing/LAME 无缝头 |
| 校园图书馆 `campus` | 全部 8 句 `en-GB-SoniaNeural`（女声） | `0%`（Edge-TTS 线上参数 `+0%`，默认/自然听力语速） | Edge-TTS（`edge-tts` 7.4.3） | ffmpeg/libmp3lame, 44.1 kHz mono, 128 kbps CBR, ID3v2.3, Xing/LAME 无缝头 |
| 屋顶社区花园 `garden` | 全部 15 句 `en-GB-RyanNeural`（男声，同一人） | `0%`（Edge-TTS 线上参数 `+0%`，默认/自然听力语速） | Edge-TTS（`edge-tts` 7.4.3） | ffmpeg/libmp3lame, 44.1 kHz mono, 128 kbps CBR, ID3v2.3, Xing/LAME 无缝头 |

- 工具链：`ffmpeg version 9.0.2-essentials_build-www.gyan.dev Copyright (c) 2000-2026 the FFmpeg developers`；`mutagen` 1.48.1（仅用于校验）；Python 3.12。
- **语速定位**：三套材料均按 Edge-TTS 默认语速合成（逻辑值 `0%`，Edge-TTS 7.4.3 线上参数 `+0%`——该库要求显式正负号，默认值即 `+0%`）——**1.0× 即自然英语听力语速**，不再为凑时长预先减速。IELTS-Lite 播放器支持 0.75×–2.0× 变速，需要更慢或更快时由播放器变速，本文件的 SRT 时间轴对应 1.0× 原速。旧版 55–100 s 总时长约束已按用户反馈取消，改为每套自然语速窗口（renting/campus 20–70 s；15 句短文 garden 40–120 s）+ 实测语速守卫（150–280 词/分钟），防止回归到刻意放慢的合成参数；`--rate` 覆盖也不允许低于 -10%。
- 实测语速（SRT 句跨度口径：词数 ÷ 各条 SRT 起止跨度之和）：`renting` 208.1 词/分钟（93 词）；`campus` 186.2 词/分钟（99 词）；`garden` 216.7 词/分钟（249 词）。实际时长完全由合成结果逐句测量，不用字数估算。

## 4. 时间轴与 SRT 对齐方法

- 逐句合成 → ffmpeg 解码为 44.1 kHz 单声道 PCM → 仅裁掉首尾近静音（阈值 300/32768，约 -40 dBFS；保留 25 ms 保护边距，并加 6 ms 淡入淡出，不裁掉语音）。
- 在 PCM 采样域拼成整段：开头静音 800 ms → 第 1 句 → 句间静音 650 ms → 第 2 句 → … → 第 N 句 → 结尾静音 1500 ms（三套分别 N=8、8、15；三套的 lead/gap/tail 常量完全一致）。
- SRT 的每条 `start_ms/end_ms` 直接由该句在 PCM 时间轴上的起止采样点换算（四舍五入到 ms，误差 < 0.5 ms）；因此每套内部相邻 SRT 句间空隙精确为 650 ms，落在 0.5–0.7 s 内。
- SRT 由脚本按固定模板生成：UTF-8（无 BOM）、LF；序号从 1 连续（8 / 8 / 15 条）；时间格式 `HH:MM:SS,mmm`；正文与该句原文逐字相等（无说话人标签、无增删词、无标点改动）。
- 最终 MP3 经 ffmpeg 重新解码为 PCM，再用 10 ms 窗峰值阈值独立检测语音段，并与 SRT 起止比较；同时用 mutagen 解析 MP3 帧计算时长。下表为实测值：
- **句内停顿 vs 条目间隙**：Edge-TTS 会在逗号、句号处自然停顿。本次 0% 语速合成中检测到 ≥250 ms 的句内停顿：`renting` 第 8 句内部约 0.97 s；`garden` 第 5 句内部约 0.26 s、第 10 句内部约 0.27 s。这些属于同一条 SRT 字幕（例如 `renting` 第 8 句本身包含两个句号），不是条目之间的空隙；相邻 SRT 条目之间严格只有 650 ms 静音。机器报告中 `active_regions_per_entry` 与 `detected_segments_ms` 记录了这些句内停顿的实测位置。

| 材料 | catalogVersion | SRT 条数 | 首句开始 | 末句结束 | 音频总时长 (mutagen) | 实测语速 | 最大起始偏差 | 最大结束偏差 | 文件头 |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| `renting` | 1 | 8 | 00:00:00,800 | 00:00:32,161 | 33.698 s | 208.1 WPM | 24 ms | 32 ms | ID3 (`49443303`) |
| `campus` | 1 | 8 | 00:00:00,800 | 00:00:37,251 | 38.792 s | 186.2 WPM | 23 ms | 25 ms | ID3 (`49443303`) |
| `garden` | 2 | 15 | 00:00:00,800 | 00:01:18,843 | 80.379 s | 216.7 WPM | 26 ms | 26 ms | ID3 (`49443303`) |

逐句时间轴（单位 ms，SRT 原文见对应 `.srt`）：

### 租房咨询 · Renting a Flat（`renting`，`id=mat_4356474dbdaf637ab358f4d6`，`catalogVersion=1`）

| # | 音色 | 语音时长 (开始→结束 ms) | SRT 起始 | SRT 结束 | 与下句空隙 (ms) |
| ---: | :--- | ---: | ---: | ---: | ---: |
| 1 | `en-GB-SoniaNeural` | 3860.4 ms（800 → 4660） | 00:00:00,800 | 00:00:04,660 | 650 |
| 2 | `en-GB-RyanNeural` | 3937.6 ms（5310 → 9248） | 00:00:05,310 | 00:00:09,248 | 650 |
| 3 | `en-GB-SoniaNeural` | 3149.9 ms（9898 → 13048） | 00:00:09,898 | 00:00:13,048 | 650 |
| 4 | `en-GB-RyanNeural` | 2316.8 ms（13698 → 16015） | 00:00:13,698 | 00:00:16,015 | 650 |
| 5 | `en-GB-SoniaNeural` | 2446.6 ms（16665 → 19111） | 00:00:16,665 | 00:00:19,111 | 650 |
| 6 | `en-GB-RyanNeural` | 3180.9 ms（19761 → 22942） | 00:00:19,761 | 00:00:22,942 | 650 |
| 7 | `en-GB-SoniaNeural` | 3704.2 ms（23592 → 27296） | 00:00:23,592 | 00:00:27,296 | 650 |
| 8 | `en-GB-RyanNeural` | 4214.8 ms（27946 → 32161） | 00:00:27,946 | 00:00:32,161 | — |

### 校园图书馆 · Campus Library（`campus`，`id=mat_ffe7830d12b2921f6ff3f5fe`，`catalogVersion=1`）

| # | 音色 | 语音时长 (开始→结束 ms) | SRT 起始 | SRT 结束 | 与下句空隙 (ms) |
| ---: | :--- | ---: | ---: | ---: | ---: |
| 1 | `en-GB-SoniaNeural` | 5074.9 ms（800 → 5875） | 00:00:00,800 | 00:00:05,875 | 650 |
| 2 | `en-GB-SoniaNeural` | 4244.2 ms（6525 → 10769） | 00:00:06,525 | 00:00:10,769 | 650 |
| 3 | `en-GB-SoniaNeural` | 3253.0 ms（11419 → 14672） | 00:00:11,419 | 00:00:14,672 | 650 |
| 4 | `en-GB-SoniaNeural` | 3575.7 ms（15322 → 18898） | 00:00:15,322 | 00:00:18,898 | 650 |
| 5 | `en-GB-SoniaNeural` | 3626.9 ms（19548 → 23175） | 00:00:19,548 | 00:00:23,175 | 650 |
| 6 | `en-GB-SoniaNeural` | 3812.4 ms（23825 → 27637） | 00:00:23,825 | 00:00:27,637 | 650 |
| 7 | `en-GB-SoniaNeural` | 4373.7 ms（28287 → 32661） | 00:00:28,287 | 00:00:32,661 | 650 |
| 8 | `en-GB-SoniaNeural` | 3940.7 ms（33311 → 37251） | 00:00:33,311 | 00:00:37,251 | — |

### 屋顶社区花园 · Rooftop Community Garden（`garden`，`id=mat_7a4e9c2b1d6f8035a1c4e9b7`，`catalogVersion=2`）

| # | 音色 | 语音时长 (开始→结束 ms) | SRT 起始 | SRT 结束 | 与下句空隙 (ms) |
| ---: | :--- | ---: | ---: | ---: | ---: |
| 1 | `en-GB-RyanNeural` | 3308.2 ms（800 → 4108） | 00:00:00,800 | 00:00:04,108 | 650 |
| 2 | `en-GB-RyanNeural` | 5216.3 ms（4758 → 9975） | 00:00:04,758 | 00:00:09,975 | 650 |
| 3 | `en-GB-RyanNeural` | 5923.9 ms（10625 → 16548） | 00:00:10,625 | 00:00:16,548 | 650 |
| 4 | `en-GB-RyanNeural` | 5357.2 ms（17198 → 22556） | 00:00:17,198 | 00:00:22,556 | 650 |
| 5 | `en-GB-RyanNeural` | 4885.5 ms（23206 → 28091） | 00:00:23,206 | 00:00:28,091 | 650 |
| 6 | `en-GB-RyanNeural` | 3914.6 ms（28741 → 32656） | 00:00:28,741 | 00:00:32,656 | 650 |
| 7 | `en-GB-RyanNeural` | 4818.4 ms（33306 → 38124） | 00:00:33,306 | 00:00:38,124 | 650 |
| 8 | `en-GB-RyanNeural` | 4547.9 ms（38774 → 43322） | 00:00:38,774 | 00:00:43,322 | 650 |
| 9 | `en-GB-RyanNeural` | 4879.1 ms（43972 → 48851） | 00:00:43,972 | 00:00:48,851 | 650 |
| 10 | `en-GB-RyanNeural` | 4614.2 ms（49501 → 54115） | 00:00:49,501 | 00:00:54,115 | 650 |
| 11 | `en-GB-RyanNeural` | 5046.1 ms（54765 → 59811） | 00:00:54,765 | 00:00:59,811 | 650 |
| 12 | `en-GB-RyanNeural` | 3614.9 ms（60461 → 64076） | 00:01:00,461 | 00:01:04,076 | 650 |
| 13 | `en-GB-RyanNeural` | 4859.6 ms（64726 → 69586） | 00:01:04,726 | 00:01:09,586 | 650 |
| 14 | `en-GB-RyanNeural` | 4007.8 ms（70236 → 74244） | 00:01:10,236 | 00:01:14,244 | 650 |
| 15 | `en-GB-RyanNeural` | 3949.7 ms（74894 → 78843） | 00:01:14,894 | 00:01:18,843 | — |

## 5. 复现命令

```powershell
# 1) 安装生成/校验依赖（本机可装到便携目录，脚本会自动加入 sys.path）
python -m pip install --target D:\Tools\ielts-toolchain\pydeps edge-tts imageio-ffmpeg mutagen

# 2) v1.2 只新增第 3 套 garden：仅合成/编码 garden；--only 不会重写 renting/campus 的 MP3/SRT
python scripts\data\generate_demo_audio.py --only garden --work-dir D:\Tools\ielts-toolchain\tts-work\ielts-demo-garden-120 --force-synth --report scripts\data\demo_verification.json

# 3) 全量重新生成三套（会重新合成/编码所有材料；仅当确实要重建全部时使用）
python scripts\data\generate_demo_audio.py --work-dir D:\Tools\ielts-toolchain\tts-work\ielts-demo-all-fresh --force-synth --report scripts\data\demo_verification.json

# 4) 只做校验（不联网、不重编码；校验三套 MP3/SRT + manifest + catalogVersion）
python scripts\data\generate_demo_audio.py --verify-only
```

- 脚本自动依次识别代理：`--proxy` 参数 → `HTTPS_PROXY/HTTP_PROXY` 环境变量 → 探测本机 `127.0.0.1:7897`（本工作站系统代理）→ 直连；也可显式 `--no-proxy`。
- 本次生成记录：仅重合成/编码 `garden`（work-dir `ielts-demo-garden-120`，`--force-synth` 强制忽略缓存重新联网调用 Edge-TTS；Edge-TTS 在线合成，未使用离线 atempo 加速）；`renting`、`campus` 的 MP3/SRT 未被重写或重合成，生成前后 SHA-256 快照一致（4 个文件），其逐句 timing 复用既有 `demo_verification.json`。 网络路径：代理 `http://127.0.0.1:7897`（本机默认代理自动探测）。
- `--only` 行为：只对选中材料合成/编码并写其 MP3/SRT；未选材料只读校验，且对其 MP3/SRT 做生成前后 SHA-256 快照比对（必须一致），其逐句 timing 复用既有 `demo_verification.json`（并校验 SRT 时间戳一致）；manifest / SOURCES.md / demo_verification.json 始终按三套完整重写。不提供 `--work-dir` 时逐句 raw 放系统临时目录并自动清理；逐句 raw 文件名含数据集、句序、音色与 rate（本次 garden 为 `garden_01_en-GB-RyanNeural_p0pct.mp3` 等，`p0pct` = 0% 自然语速）。
- Edge-TTS 为在线服务，重新合成时口音/音色不变但具体语流可能略有变化，因此脚本每次都会重新测量并重写该套时间轴；若只需完全一致地复现已提交版本，保留/复用同批原始逐句 MP3 即可。

## 6. 自检结论

- 31/31 条 SRT 文本与原文逐字相等（8 + 8 + 15）；各套序号从 1 连续递增，时间为标准 `HH:MM:SS,mmm`，严格递增，首尾均在音频时长内。
- 三套材料均为真实可解析的 MP3（ID3 头 + 有效 MPEG 帧，mutagen 可读出时长；ffmpeg 可完整解码），均为 Edge-TTS 自然语速（逻辑 `0%`，线上 `+0%`）重合成；时长均在各自自然语速窗口内（renting/campus 20–70 s，garden 40–120 s），体积均 > 100 KB。
- 语速守卫：`renting` 实测 208.1 WPM、`campus` 实测 186.2 WPM、`garden` 实测 216.7 WPM，均在 150–280 WPM 内；合成逻辑 rate 均为 `0%`（线上 `+0%`，1.0× = 自然听力语速，播放器可再变速 0.75×–2.0×）。
- 各套相邻 SRT 句间空隙均为 650 ms；最终 MP3 解码后的语音段与 SRT 最大偏差见上表（要求 ≤ 120 ms），条目间隙内解码峰值均为静音级。
- `manifest.json` 3 条均含后端约定的稳定 `id` 与 `catalogVersion`（renting 1 → campus 1 → garden 2，顺序固定）；`SOURCES.md`、`demo_verification.json` 与当前三套 MP3/SRT 一一对应。
- **v1.2 旧材料保护**：renting/campus 的 MP3/SRT 为既有文件，本次未重新合成/编码，字节与 SHA-256 与 task-6 交付完全一致（renting.mp3 `38c39e3e…`、campus.mp3 `3f122109…`）；仅新增 garden.* 并更新 manifest/SOURCES/校验。可用 `verify_assets_independent.py` 与 `demo_verification.json` 中的 `audio.sha256` / `srt.sha256` 复核。
- 详细机器可读证据见 `scripts/data/demo_verification.json`（本次生成报告）与脚本 `--verify-only` 的重跑结果。
