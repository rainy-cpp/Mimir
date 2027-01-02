# 数据资产生成与校验 (Data Assets)

本目录包含 IELTS-Lite 离线数据资产的可复现生成脚本、独立校验脚本与本次生成的校验报告。

| 文件 | 作用 |
| :--- | :--- |
| [`build_ecdict_lite.py`](./build_ecdict_lite.py) | 从完整 ECDICT CSV 构建 `src-tauri/resources/ecdict_lite.db`（精简词典），VACUUM 并自检；task-12 起白名单覆盖三套 31 句全部词形（surface + 标点切分）+ 2 个本地派生词词条。 |
| [`verify_ecdict_lookup.py`](./verify_ecdict_lookup.py) | **真实 lookup 审计**：对三套 SRT 的全部 token 执行后端同款 `WHERE word = ?` 查询，显式验证 garden 问题词/旧词；可选 `--previous-db` 证明旧行 7 列逐字段保留；生成 `ecdict_verification.json`。 |
| [`ecdict_verification.json`](./ecdict_verification.json) | task-12 词典真实 lookup + 旧库回归报告（DB bytes/count/SHA、254 surface + 256 split token 覆盖、60 个显式 lookup、旧 20,633 行保留 + 新增 22、43 项 checks 全 PASS）。 |
| [`generate_demo_audio.py`](./generate_demo_audio.py) | 用 Edge-TTS 逐句合成三套演示语音（renting 8 句 / campus 8 句 / garden 15 句短文）、拼接时间轴、生成 MP3 / SRT / `manifest.json`（含 `id` + `catalogVersion`）/ `SOURCES.md` 并自检；支持 `--only KEY`（只重建指定材料、旧文件只读+SHA 守卫）与 `--verify-only`。 |
| [`verify_assets_independent.py`](./verify_assets_independent.py) | **不导入生成脚本**的独立审计：按任务原始文本逐字比对 31 条 SRT、用 mutagen/ffmpeg 解码验证 3 套 MP3、校验 manifest `id`/`catalogVersion` 与旧 4 文件冻结 SHA、检查报告/SOURCES 与 `ecdict_verification.json` 一致性，并从原始 CSV 独立重算 **20,655** 词词典词集与 DB 全量比对 + 三套 token 覆盖。 |
| [`demo_verification.json`](./demo_verification.json) | `generate_demo_audio.py --report` 产出的机器可读校验报告（3 套逐句时长、SRT 时间戳、解码后语音段检测、偏差、实测间隙静音峰值、MP3 标签、SHA-256、WPM、旧文件未改动快照等）。 |

交付物位于 `src-tauri/resources/` 与 `docs/legal/`；未改动 `src-tauri/src/**`、`src/**`、`package.json`、`Cargo.toml`，未运行 `cargo build`。

---

## 1. 离线词典 `ecdict_lite.db`

> **v1.2 / task-12 词典扩展（2026-12-26）**：为让三套内置演示文本（renting 8 句 + campus 8 句 + garden 15 句 = 31 句）**全部可查词**，扩展了 `build_ecdict_lite.py` 的白名单：三套文本的每一个 surface token（保留缩写/所有格，如 `i'd`、`you'll`、`month's`、`o'clock`）与标点切分子 token（如 `you`/`ll`、`two`/`bedroom`）全部纳入 `ESSENTIAL_WORDS`。同时补入此前被词频/标签规则漏掉的 garden 词形（`rooftops`、`neighbours`、`vegetables`、`tomatoes`、`beans`、`was`、`has` 等）。原有 **20,633 行逐字段完全保留**（0 删除、0 修改），新增 **22 词** → 新 DB **20,655 条 / 4,820,992 bytes（4.60 MiB）/ SHA-256 `0175ee9cf056840dee6b449af1de2358739d184197ee2c4904ed3ce985fb87bd`**。其中 20 个新增词来自 ECDICT 原词条（含 `ll`），`month's` 与 `five-minute` 上游无词条、为本地派生（见 §1.3/§1.4）。**旧数字需同步**：原 20,633 条 / 4,812,800 B / 旧哈希 `79f60c4d910776308498697d430216e75f53699f146df51766b72be806adb18d` 已作废（Rust 测试若写死大小/条数/哈希需更新；`docs/legal/ECDICT_NOTICE.md`、`docs/legal/README.md` 仍写旧数字，docs 不在本任务写入范围，需文档侧同步）。

### 1.1 构建命令与结果

```powershell
# 在工作区根目录 D:\Lestening Project 下；源 CSV 自动定位，也可显式 --csv
python scripts\data\build_ecdict_lite.py
# 显式指定：--csv D:\Tools\ielts-toolchain\datasets\ecdict-fast.csv --out src-tauri\resources\ecdict_lite.db
# 仅校验现有 DB（不重建）：
python scripts\data\build_ecdict_lite.py --verify-only
# 真实 lookup 审计 + 旧库回归（建议先备份旧 DB 再重建，--previous-db 指旧备份）：
python scripts\data\verify_ecdict_lookup.py --previous-db D:\backup\ecdict_lite_old.db
```

| 指标 | 结果（v1.2 / task-12 当前值） |
| :--- | :--- |
| 源 CSV | `D:\Tools\ielts-toolchain\datasets\ecdict-fast.csv`，66,009,548 bytes，SHA-256 `d1ecbdf9ee2b920afb6f430ca6b6bb9f559588cf0dff86e04bd255f9390843cc`，770,611 条数据行 |
| 输出 | `src-tauri/resources/ecdict_lite.db`，**4,820,992 bytes（4.60 MiB）**，SHA-256 `0175ee9cf056840dee6b449af1de2358739d184197ee2c4904ed3ce985fb87bd` |
| 词条数 | **20,655**（原 20,633 + 22；全部小写去重、无重复；目标 1.5 万–3 万、< 20 MB ✓） |
| 筛选过程 | 读取 770,611 行 → 排除无中文释义 1,579、未入选 748,379 → 上游入选 20,653 → 追加本地派生 2（`month's`、`five-minute`）→ 最终 **20,655**（其中 11,562 条 translation 含字面 `\n`/`\r\n` 转义并被清理） |
| 新增词（22） | 来自 ECDICT 原词条 20：`beans, began, changed, classes, guided, has, helped, ll, neighbours, noticed, older, plans, produces, rooftops, teaches, tomatoes, turned, vegetables, was, years`；本地派生 2：`month's`（= month 的所有格）、`five-minute`（复合词） |
| 回归（旧库 → 新库） | 旧 20,633 行 **全部保留且 7 列逐字段相同**；removed=0、modified=0、added=22；旧 20,633 = 4,812,800 B / `79f60c4d…` → 新 20,655 = 4,820,992 B / `0175ee9c…` |
| 覆盖（task-12 核心） | 三套 31 句：surface token 254 个唯一（renting 72 / campus 76 / garden 161）、split token 256 个唯一（73 / 76 / 163），**全部可查，missing=0**；`ESSENTIAL_WORDS` 267 个候选字符串 → 265 个来自上游 CSV + 2 个本地派生 = **267/267 在库**；旧 `required` 34 演示词 + 3 短语仍全部命中 |
| 多词短语 | 887 条（`LIKE '% %'`，未变） |
| 考试标签覆盖 | 含任考试标签 14,942 条（未变）；按标签计：ielts 5,040、toefl 6,974、gre 7,504、cet4 3,849、cet6 5,407、ky 4,801、gk 3,677、zk 1,603（与上游 CSV 各标签总数一致） |
| `frequency` 分布 | =0：2,164；1–8000：8,942；>8000：9,549（新增词中 `was` 41040、`ll` 39883、`turned` 25296、`helped` 22143、`guided` 8550 等按 bnc/frq 规则带入；白名单强制保留） |
| 完整性 | `PRAGMA integrity_check` = `ok`；`sqlite_master` 仅 `words` 表 + 主键自动索引 `sqlite_autoindex_words_1`；无 WAL/SHM 残留；同一源与参数重复构建内容一致（确定性） |
| 构建耗时 | 约 6.9 s（本机 Python 3.12） |

### 1.2 表结构（严格按 `docs/02_DATA_CONTRACTS.md` / task-2；未改 schema/lookup）

```sql
CREATE TABLE words (word TEXT PRIMARY KEY, phonetic_uk TEXT NOT NULL DEFAULT '', phonetic_us TEXT NOT NULL DEFAULT '', translation TEXT NOT NULL DEFAULT '', definition TEXT NOT NULL DEFAULT '', tag TEXT NOT NULL DEFAULT '', frequency INTEGER NOT NULL DEFAULT 0);
```

`PRAGMA table_info(words)` 验证为 7 列：`word TEXT PK`、`phonetic_uk TEXT NOT NULL DEFAULT ''`、`phonetic_us TEXT NOT NULL DEFAULT ''`、`translation TEXT NOT NULL DEFAULT ''`、`definition TEXT NOT NULL DEFAULT ''`、`tag TEXT NOT NULL DEFAULT ''`、`frequency INTEGER NOT NULL DEFAULT 0`。未新增表/列/索引；未改 Rust 查询方式（仍 `WHERE word = ?`）。

### 1.3 选词规则（`select_row`，task-12 扩展）

先要求：`clean_word(word)` 非空，且 `translation` 清理后含至少一个中文字符（CJK 统一表意文字）；满足以下任一条件即保留：

1. `word` 属于 `ESSENTIAL_WORDS`：
   - 原 task-2 要求的 34 个演示词 + 3 个短语（`look forward to`、`in advance`、`at least`）；
   - **三套演示文本（31 句）全部词形**：surface token（`[a-z]+(?:'[a-z]+)?`，保留缩写/所有格，如 `i'm`、`i'd`、`you'll`、`month's`、`o'clock`、`two-bedroom`、`five-minute`）+ 标点切分子 token（`[a-z]+`，如 `you`/`ll`、`two`/`bedroom`、`five`/`minute`、`i`/`m`、`o`/`clock`）+ 显式复合词 `maple`、`street`、`two-bedroom`、`five-minute`；
   - 去重后共 **267 个候选字符串**：265 个在 ECDICT CSV 中存在并全部入选；上游不存在的 2 个（`month's`、`five-minute`）由脚本本地派生（见下）。
2. `tag` 含任一 `ielts / toefl / gre / cet4 / cet6 / ky / gk / zk`；
3. `oxford == "1"`（ECDICT 的 Oxford 3000/5000 核心词标记；注意 `oxford` 是上游独立列，不是 `tag` 内的值）；
4. `collins` 为正整数星级（Collins COBUILD 常用词，上游独立列，1–5 星）；
5. `0 < bnc <= 8000`（BNC 词频排名前 8000，默认 `--top-bnc 8000`）；
6. `0 < frq <= 8000`（当代语料/COCA 词频排名前 8000，默认 `--top-frq 8000`）。

> **标签说明**：上游 CSV 的 `tag` 列实际只出现 8 种考试标签（gre/toefl/cet6/ielts/ky/cet4/gk/zk）；`oxford` 与 `collins` 是独立的列。

**本地派生条目（`DERIVED_ENTRIES`，仅 2 条，全部透明记录）**：上游 ECDICT 中没有 `month's`（所有格）与 `five-minute`（连字符复合词）两个词头；为确保「保留缩写/所有格的 tokenizer」与「保留连字符的 tokenizer」也能命中，构建时在 CSV 行处理完后追加：

| word | 来源 / 音标 | translation | definition | tag | frequency |
| :--- | :--- | :--- | :--- | :---: | ---: |
| `month's` | 基词 `month`（选中行）→ `phonetic_uk=phonetic_us=mʌnθ`，不另造 IPA | `n. 月（month 的所有格）` | `possessive form of month` | `""` | 0 |
| `five-minute` | 复合词 `five`+`minute`；上游无单一读音 → 音标留空（不编 IPA） | `adj. 五分钟的（five-minute 复合词）` | `compound adjective: lasting five minutes` | `""` | 0 |

其余 20 个新增词与全部旧词均为 ECDICT 原始数据（音标、释义、definition、tag、frequency 均按原规则清洗/派生，未人工改写）。

**v1.2 覆盖统计（`verify_ecdict_lookup.py` 实测）**：

| 材料 | SRT 句数 | 唯一 surface token | 缺 | 唯一 split token | 缺 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| renting | 8 | 72 | 0 | 73 | 0 |
| campus | 8 | 76 | 0 | 76 | 0 |
| garden | 15 | 161 | 0 | 163 | 0 |
| **并集（去重）** | **31** | **254** | **0** | **256** | **0** |

### 1.4 字段语义与诚实的已知局限

| 字段 | 处理方式 |
| :--- | :--- |
| `word` | `strip().lower()`。当前源数据小写后无碰撞；脚本仍实现确定性去重策略（标签更多/有词频/更高词频/更长释义优先）。派生词 `month's`、`five-minute` 直接小写。 |
| `phonetic_uk` / `phonetic_us` | **两者同源同值**：ECDICT 只有一个 `phonetic` 列，脚本去首尾空白并合并内部空白后同时写入两列。上游 README 注明该列“以英语英标为主”，但**不是**经过独立校对的英/美两套音标；后续接入独立音标源时应分别填充。部分词条上游音标为空（如 `in advance`、`at least`、`allowed`、`nearest`、`books`、`facilities`，以及新增的 `vegetables`、`tomatoes`、`beans` 等），保留空串，不造假；派生 `month's` 复制 `month` 音标，`five-minute` 音标留空。 |
| `translation` | 来自上游；将字面 `\r\n`/`\n`/`\r` 转义转为真实换行，逐行 `strip` 并丢弃空行；不含空行、无首尾空白、无字面 `\n` 残留。仅保留含中文的译文。**未改写或补充上游释义**；仅 2 条派生词译文为上表新写中文。 |
| `definition` | 来自上游英文释义，同样展开字面换行并清理空行（不要求含中文）；2 条派生词为英文说明。 |
| `tag` | 上游 `tag` 原样空白规范化（如 `gk cet4 cet6 ky ielts`、`ielts gre`、空串）；未新增、未重排；派生词为空串。 |
| `frequency` | **脚本派生字段，不是上游原列**：取 `bnc` 与 `frq` 中较小的正排名（越小越常用）；两者均无排名（0/空）则为 0。示例：`the`→1、`be`→2、`accommodation`→2048、`available`→334、`was`→41040、`guided`→8550；`look forward to` 等短语及派生词为 0。 |

**上游数据质量提示（保留原样，未擅自修正）**：

- `viewing` 的译文只有 `[计] 可见的`（计算机义项），缺少“看房/观看”这一雅思租房语境义；其 `definition` 中反而可见 `look at carefully` 等义。属上游数据局限。
- `look forward to` 的译文为 `期望, 盼望; 瞩望; 属望; 企`——末尾“企”疑似上游截断。
- `accommodation` 的译文含“贷款”等较偏义项；`rent` 含 `rend的过去式和过去分词` 等；均为上游原文。
- 新增 garden 词形多为上游的屈折/复数条目，译文也常是“xx 的复数/过去式”式说明（如 `was`→`be的过去式`、`has`→`have的第三人称单数现在式`、`tomatoes`→`蕃茄（tomato的复数形式）`、`produces`→`n. 过程管理, 产品（produce复数形式）`）；`guided` 是形容词义“有指导的；有向导的”。这些能命中有释义，但语义未必贴合短文语境。
- `ll` 上游词条是技术缩写义 `[计] 低电瓶逻辑`（不是 `will` 缩写）；它仅作为「把 `you'll` 拆成 `you`+`ll`」的防御性 token 被白名单带入；正常保留撇号的 `you'll` 查得 `abbr. (=you will; you shall)`。`m`/`d`/`s` 等单字母拆分形也早有上游技术义；若前端做撇号拆分，展示时可能不贴语境。
- 若需教学级释义/独立英美音标，建议后续引入人工校订层或第二词典源；本任务不修改上游释义，以保证来源可审计。

### 1.5 抽查词条（`--verify-only` 输出摘要）

**task-12 新增/问题词（真实 lookup 均命中）**：

| word | frequency | tag | phonetic_uk = phonetic_us | translation（`/` 表示换行） |
| :--- | ---: | :--- | :--- | :--- |
| rooftops | 0 | （空） | `ˈru:fˌtɔps` | n. 屋顶( rooftop的复数形式 ) |
| neighbours | 0 | （空） | `ˈneibəz` | n. 邻居( neighbour的名词复数 ); 邻近的人[物]; 邻国; 世人 |
| vegetables | 0 | （空） | （空） | n. 菜类；蔬菜（vegetable的复数形式） |
| tomatoes | 0 | （空） | （空） | n. 蕃茄（tomato的复数形式） |
| beans | 0 | （空） | （空） | n. 豆子；豆类；黄豆（bean的复数） |
| was | 41040 | （空） | `wɒz` | be的过去式 |
| has | 0 | （空） | `hæz` | have的第三人称单数现在式 |
| community | 296 | `cet4 cet6 ky toefl ielts` | `kә'mju:niti` | n. 社区, 公众, 共有, 共同体 / [经] 公众, 共有, 社会 |
| guided | 8550 | （空） | `'ɡaidid` | a. 有指导的；有向导的 |
| steep | 3793 | `gk cet4 cet6 ky toefl ielts gre` | `sti:p` | n. 浸渍, 悬崖 / a. 险峻的, 陡峭的, 急剧升降的, 夸大的 / v. 浸, 泡 |
| month's（派生） | 0 | （空） | `mʌnθ`（同 month） | n. 月（month 的所有格） |
| five-minute（派生） | 0 | （空） | （空） | adj. 五分钟的（five-minute 复合词） |
| ll | 39883 | （空） | （空） | [计] 低电瓶逻辑 |

**旧词抽查（值均未变）**：

| word | frequency | tag | phonetic_uk = phonetic_us | translation（`/` 表示换行） |
| :--- | ---: | :--- | :--- | :--- |
| accommodation | 2048 | `gk cet4 cet6 ky ielts` | `ә.kɒmә'deiʃәn` | n. 膳宿, 预订铺位, 适应性调节, 调和, 贷款 / [医] 调节(眼); 适应 |
| available | 334 | `zk gk cet4 cet6 ky toefl ielts gre` | `ә'veilәbl` | a. 可利用的, 可获得的, 有效的 / [医] 有效的, 可得的 |
| deposit | 2384 | `gk cet4 cet6 ky toefl ielts gre` | `di'pɒzit` | n. 存款, 定金, 堆积物 / vt. 存放, 堆积 / vi. 沉淀 |
| arrange | 1324 | `gk cet4 ky toefl` | `ә'reindʒ` | v. 安排, 排列, 达成协议 / [计] 重排 |
| viewing | 6826 | （空） | `'vju:iŋ` | [计] 可见的 |
| included | 19507 | （空） | `in'klu:did` | a. 包括在内 / [计] 包含的 |
| tenant | 2029 | `cet4 cet6 ky toefl gre` | `'tenәnt` | n. 承租人, 房客, 居住者 / vt. 租借 / [计] 占据者 |
| library | 967 | `zk gk ielts` | `'laibrәri` | n. 图书馆, 藏书, 库 / [计] 库 |
| look forward to | 0 | （空） | `luk ˈfɔ:wəd tu:` | 期望, 盼望; 瞩望; 属望; 企 |
| in advance | 0 | （空） | （空） | 预先 / [经] 预先 |
| at least | 0 | （空） | （空） | 至少 / [法] 至少 |
| allowed | 29268 | （空） | （空） | a. 允许, 容许的 |
| nearest | 5743 | （空） | （空） | a. 最近的（near的最高级） |
| pounds | 0 | `ielts` | `paundz` | n. 磅, 英镑；重击（pound复数形式） |
| books | 0 | `ielts` | （空） | n. 书评；书籍（book的复数） |
| facilities | 0 | `ielts gre` | （空） | n. 工具, 设施, 设备 |

### 1.6 SQL 验证示例

```sql
-- 词条总数 / 多词短语数
SELECT COUNT(*) FROM words;                                   -- 20655
SELECT COUNT(*) FROM words WHERE word LIKE '% %';             -- 887
-- task-12 问题词 + 派生词 + 旧词逐条命中（应全部返回）
SELECT word, phonetic_uk, tag, frequency, translation FROM words
WHERE word IN ('rooftops','neighbours','vegetables','tomatoes','beans','was','has',
  'community','guided','steep',"month's",'five-minute','ll',
  'accommodation','included','tenant','library','look forward to','in advance','at least')
ORDER BY word;
-- 三套 31 句全部词形可直接在 SQL 中递归校验（人工排查示例；自动化见 verify_ecdict_lookup.py）
SELECT COUNT(*) FROM words WHERE word IN ('rooftops','neighbours','vegetables','tomatoes','beans','was','has','community','guided','steep'); -- 10
-- 数据清洗断言（应全为 0）
SELECT COUNT(*) FROM words WHERE translation = '' OR translation <> trim(translation);      -- 0
SELECT COUNT(*) FROM words WHERE instr(translation, char(92) || 'n') > 0;                   -- 0（无字面 \n 转义残留）
SELECT COUNT(*) FROM words WHERE word <> lower(trim(word));                                 -- 0
SELECT COUNT(*) FROM words WHERE phonetic_uk <> phonetic_us;                                -- 0（两列逐行同值）
-- 高频词 / 派生词
SELECT word, frequency FROM words WHERE frequency > 0 ORDER BY frequency, word LIMIT 5;     -- the 1, be 2, and 3, of 3, a 5
SELECT word, translation FROM words WHERE word IN ("month's",'five-minute');
-- 旧行回归示例（旧库 20,633 行在 4 列上的抽样；完整 7 列回归见 ecdict_verification.json）
SELECT word, phonetic_uk, translation, frequency FROM words WHERE word IN ('accommodation','tenant','viewing','was');
```

（“译文必须含中文”由 Python 端逐条断言，全部 20,655 条通过；SQLite 内置 GLOB 的 `[一-龥]` 范围写法不可靠，故不把它当作校验依据。）

更严格的断言由以下三者执行：`build_ecdict_lite.py --verify-only`（契约 + 三套 token 覆盖 + 派生词）、`verify_ecdict_lookup.py`（真实 `WHERE word = ?` lookup + 旧库逐行回归 + JSON 报告）、`verify_assets_independent.py`（从原始 CSV 独立重算 **20,655** 个词、tag、派生词频与清理后的译文，逐条比对并检查三套 token 覆盖、派生词、报告交叉一致）。

### 1.7 真实 lookup 审计与旧库回归（`ecdict_verification.json`）

`python scripts/data/verify_ecdict_lookup.py --previous-db <旧库备份>` 全部通过（exit 0，**43 项 checks 全 PASS**；报告见 [`ecdict_verification.json`](./ecdict_verification.json)，36,415 B）：

- **DB 合约**：7 列 schema/精确 SQL、仅 `words`+PK 索引、`integrity_check=ok`、`journal_mode=delete`、20,655 唯一词、全部含中文译文、无字面 `\n`、无空行/未 trim、phonetic 两列同值、frequency 非负。
- **Lookup 覆盖**：逐条 `SELECT word, phonetic_uk, phonetic_us, translation, definition, tag, frequency FROM words WHERE word = ?`；三套 SRT 的 254 个唯一 surface token、256 个唯一 split token **missing 全 0**；renting 72+73、campus 76+76、garden 161+163。
- **60 个显式 lookup 全命中**（`required_lookups` 记录了返回的完整行）：task-12 指定的 `rooftops, neighbours, vegetables, tomatoes, beans, was, has, community, guided, steep`；其余原缺失 garden 词形（`began, changed, classes, helped, noticed, older, plans, produces, teaches, turned, years`）；防御性拆分/派生形（`month's, ll, five-minute`）；原形（`rooftop, neighbour, vegetable, tomato, bean`）；旧词 `accommodation, included, tenant, library, available, deposit, arrange, viewing, ...` 与原短语、缩写 `i'm, i'd, you'll, o'clock, two-bedroom`。
- **旧库回归**：旧库 20,633 行（4,812,800 B，`79f60c4d…`）逐行 7 列比对 → **removed=0、modified=0、added=22**，`20,633 + 22 = 20,655`；`old_rows_preserved=true`，新增词列表见 §1.1。
- **旧→新数字对照（需同步）**：`20,633 → 20,655` 条；`4,812,800 → 4,820,992` bytes（4.59 → 4.60 MiB）；哈希 `79f60c4d910776308498697d430216e75f53699f146df51766b72be806adb18d → 0175ee9cf056840dee6b449af1de2358739d184197ee2c4904ed3ce985fb87bd`。Rust 测试若写死旧大小/条数/哈希需按此更新；`docs/legal/ECDICT_NOTICE.md`、`docs/legal/README.md` 仍引用旧值（docs 不在本任务写入范围）。

---

## 2. 内置演示材料 `src-tauri/resources/demo/`

> **v1.2 增量（task-9，2026-12-26）**：新增第 3 套 15 句本地语料 **`屋顶社区花园 · Rooftop Community Garden`**（`garden.mp3` / `garden.srt` / `id=mat_7a4e9c2b1d6f8035a1c4e9b7` / `catalogVersion=2`）。**旧 `renting`、`campus` 的 MP3/SRT 逐字节未变**（未重新合成、未重编码、旧 SRT 未改）；仅新增 `garden.*` 并更新 `manifest.json`、`SOURCES.md`、`demo_verification.json`、本 README 与独立审计脚本。三套均为 **Edge-TTS 自然语速 0%（线上 `+0%`）**：1.0× 即正常英语听力速度，播放器可再变速 **0.75×–2.0×**；`renting`/`campus` 自然语速窗口 20–70 s、15 句短文 `garden` 40–120 s；WPM 守卫 150–280、650 ms 句间空隙、800 ms lead-in、1.5 s tail、体积/对齐校验全部保留。`manifest.json` 每条新增 `catalogVersion`（旧两条为 1，garden 为 2），顺序固定为 renting → campus → garden；旧 `id`/`title`/`audioFile`/`srtFile` 未动。`generate_demo_audio.py` 现统一为三套循环结构，并支持 `--only garden` 只生成指定材料（未选材料只读校验 + SHA-256 未改动守卫 + 复用既有 timing）。

### 2.1 最终交付文件（3 套真实 MP3；自然语速 0%）

| 文件 | 大小 (bytes) | 时长 | SHA-256 | 说明 |
| :--- | ---: | ---: | :--- | :--- |
| `renting.mp3` | 539,863 | **33.698 s**（mutagen；ffmpeg 解码 33.661 s） | `38c39e3ee0790350352c107049e91d41ae188f93e9a38b25c51db23c707abe62` | **未变**；MP3 44.1 kHz mono 128 kbps CBR，ID3v2.3，catalogVersion 1 |
| `renting.srt` | 791 | — | `fcaf76f826649dd9026b1fc3f2a62694c68fd94e2b6f389e0512fd05fc45277e` | **未变**；8 条，`00:00:00,800 → 00:00:32,161`，gap 650 ms |
| `campus.mp3` | 621,367 | **38.792 s**（mutagen；ffmpeg 解码 38.751 s） | `3f12210994440280697594fc601b13dac88ce317554b12020b4bb7968f52f668` | **未变**；同上规格，ID3v2.3，catalogVersion 1 |
| `campus.srt` | 825 | — | `650cc8882cc81f98416743cd39febf659af09ec1933551b89a4ea5b5089664b5` | **未变**；8 条，`00:00:00,800 → 00:00:37,251`，gap 650 ms |
| `garden.mp3` | 1,286,780 | **80.379 s**（mutagen；ffmpeg 解码 80.343 s） | `598d3a9ceefa968bf21bab1fecc40735a7b7947573fc6ccc0404d68d896613a5` | **新增**；MP3 44.1 kHz mono 128 kbps CBR，ID3v2.3，catalogVersion 2，全 15 句 `en-GB-RyanNeural` |
| `garden.srt` | 1,925 | — | `1127057160322ce8e1329a2b561c1ad0edeab8b7b1fb96811ef06a6a90fecf8e` | **新增**；15 条，`00:00:00,800 → 00:01:18,843`（78,843 ms），gap 650 ms |
| `manifest.json` | 570 | — | `7e38383338fffdf1204ade323d601d43c0eb9db91684c5714df7fd5307181b88` | 3 条；每条 `id` / `catalogVersion` / `title` / `audioFile` / `srtFile`；字段顺序固定 |
| `SOURCES.md` | 16,520 | — | `022758a24461a94ca454fd35b6f4b65c953903b367f61dfff386fb2fa2d67704` | 重写为 3 套：0% 语速、稳定 ID、catalogVersion、garden 15 句时间轴、`--only` 复现说明 |

`manifest.json` 最终内容（`catalogVersion`：旧两条 1，garden 2；顺序 renting → campus → garden）：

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

- 稳定 `id`：`renting` `mat_4356474dbdaf637ab358f4d6`、`campus` `mat_ffe7830d12b2921f6ff3f5fe`（均未变）、`garden` `mat_7a4e9c2b1d6f8035a1c4e9b7`（v1.2 新增，与后端迁移约定逐字符一致）。ID 是**固定引用**、不是内容哈希；重合成后文件哈希变化仍沿用，用于既有用户数据升级、跨设备同步、保留听写/复习历史。
- `catalogVersion` 是材料目录代际：`renting`/`campus` = `1`，`garden` = `2`；用于后端判断目录版本与旧库升级，不是音频内容版本。manifest 每条保留旧字段并新增 `catalogVersion`，不删除任何必须字段。

### 2.2 本次 garden 生成记录（只新增第 3 套；旧文件未触碰）

- **真实联网重合成，无离线降级**：使用**全新 work-dir** `D:\Tools\ielts-toolchain\tts-work\ielts-demo-garden-120` + `--only garden --force-synth`，代理 `http://127.0.0.1:7897` 自动探测；15 句全部由 Edge-TTS 重新合成成功（14 句 `attempt 1` 成功；第 11 句首次因服务端连接中断 `IncompleteAudio`（close 1006）失败 42.3 s，自动重试 `attempt 2` 成功；全部 15 句最终成功，未使用 atempo/WAV/SAPI 兜底）。音色全部 `en-GB-RyanNeural`（男声，同一人），rate 逻辑 `0%` / 线上 `+0%`。
- **`--only garden` 的旧材料保护**：脚本对未选材料只读 `verify_dataset`（不写 MP3/SRT），并在生成前后对 4 个既有文件做 SHA-256 快照比对；本次守卫输出 `--only guard OK: 4 existing file(s) byte-identical: campus.mp3, campus.srt, renting.mp3, renting.srt`。未选材料的逐句 timing 从既有 `demo_verification.json` 复用（校验 SRT 时间戳逐一相等），以重建三套 SOURCES 与报告。
- **音频/时间轴参数**：与原脚本一致——lead-in 800 ms、句间 gap 650 ms、tail 1500 ms；逐句合成 → 44.1 kHz mono PCM → 首尾近静音裁剪（阈值 300/32768，保留 25 ms 边距 + 6 ms fade）→ 采样域拼接 → `libmp3lame` 128 kbps CBR 44.1 kHz mono + ID3v2.3（ID3 标题 `屋顶社区花园 · Rooftop Community Garden`）。SRT 的 `start_ms/end_ms` 直接来自 PCM 采样位置（误差 <0.5 ms），15 句文本与任务给定逐字一致。
- **garden 句内停顿（≥250 ms）**：仅第 5 句内部约 **0.26 s**（检测片段 23,230–25,680 ms 与 25,940–28,070 ms 之间）、第 10 句内部约 **0.27 s**（49,520–52,140 ms 与 52,410–54,090 ms 之间）；均属同一条 SRT 字幕内的自然逗号停顿，不是条目间空隙（相邻条目恒为 650 ms 静音），未拆分条目，保持 15 条。其余 13 条内部无 ≥250 ms 停顿。`renting` 第 8 句原有的内部停顿 0.97 s 属旧文件，原样保留；`campus` 无 ≥250 ms 句内停顿。

### 2.3 校验结果（3 套全部通过）

**`generate_demo_audio.py --verify-only` 实测输出：**

```text
[verify] renting (mat_4356474dbdaf637ab358f4d6): OK — 33.698s, 539,863 bytes, 8 SRT entries, 208.1 WPM (0% rate), max deviations start/end 24/32 ms
[verify] campus (mat_ffe7830d12b2921f6ff3f5fe): OK — 38.792s, 621,367 bytes, 8 SRT entries, 186.2 WPM (0% rate), max deviations start/end 23/25 ms
[verify] garden (mat_7a4e9c2b1d6f8035a1c4e9b7): OK — 80.379s, 1,286,780 bytes, 15 SRT entries, 216.7 WPM (0% rate), max deviations start/end 26/26 ms
[verify] manifest.json: OK
```

| 项目 | renting（未变） | campus（未变） | garden（新增） |
| :--- | :--- | :--- | :--- |
| MP3 魔数/头 | `ID3` + MPEG（`49443303`） | 同左 | `ID3` + MPEG（`49443303`） |
| mutagen 解析 | 33.698 s，128,000 bps，44,100 Hz，1 ch | 38.792 s，128,000 bps，44,100 Hz，1 ch | **80.379 s**，128,000 bps，44,100 Hz，1 ch |
| ffmpeg 重解码 | 33.661 s（1,484,460 采样） | 38.751 s（1,708,941 采样） | **80.343 s（3,543,146 采样）** |
| 体积 / 时长窗口 | 539,863 B；33.698 s ∈ [20,70] | 621,367 B；38.792 s ∈ [20,70] | **1,286,780 B；80.379 s ∈ [40,120]** |
| 自然语速（词数 ÷ SRT 句跨度） | 208.1 WPM（93 词 / 26,811 ms） | 186.2 WPM（99 词 / 31,901 ms） | **216.7 WPM（249 词 / 68,943 ms）** |
| 合成 rate | 逻辑 `0%` / 线上 `+0%` | 同左 | 逻辑 `0%` / 线上 `+0%` |
| SRT 条数 / 文本逐字 | 8/8 | 8/8 | **15/15** |
| 序号/格式/递增 | 1–8；`HH:MM:SS,mmm` | 1–8；同左 | **1–15；`HH:MM:SS,mmm`** |
| 句间空隙（要求 500–700 ms） | 7×650 ms | 7×650 ms | **14×650 ms** |
| 首句开始 / 末句结束 | 800 / 32,161 ms | 800 / 37,251 ms | **800 / 78,843 ms**（< 音频 80,379 ms） |
| 活动语音区（10 ms 窗 >300，合并 <250 ms） | 9 区归属 8 条 `[1,1,1,1,1,1,1,2]` | 8 区归属 8 条全 1 | **17 区归属 15 条 `[1,1,1,1,2,1,1,1,1,2,1,1,1,1,1]`** |
| 起始偏差（检测 − SRT） | +15…+24 ms（max 24） | +15…+23 ms（max 23） | **+15…+26 ms（max 26）** |
| 结束偏差（检测 − SRT） | −32…−18 ms（max 32） | −25…−17 ms（max 25） | **−26…−16 ms（max 26）** |
| 条目间空隙内解码峰值 | 1–3 / 32768 | 0–4 / 32768 | **1–4 / 32768** |
| 音头 / 音尾静音 | ~825 ms / ~1.5 s | ~825 ms / ~1.5 s | **~825 ms / ~1.53 s** |
| 独立审计音频健康指标 | 峰值 20,650、RMS 2,985、削波 0 | 峰值 19,425、RMS 3,815、削波 0 | **峰值 23,596、RMS 2,478、削波 0** |

> 偏差说明：检测阈值与 SRT 起点固定相差约 15–25 ms，来自 SRT 起点保留的 25 ms 保护边距（首个 >300 样本之前），属设计内安全余量；所有偏差 ≤ 32 ms，远小于 120 ms 阈值。各套条目间空隙为真正的数字静音（MP3 编解码后峰值 ≤ 4/32768）。句中自然的逗号停顿只增加 `active_regions_per_entry`，不影响条目间隙与对齐。

**独立审计（`verify_assets_independent.py`，不导入生成脚本；全部 PASS）：** 预期文本/ID/catalogVersion 逐字复制自任务规格，覆盖：
- manifest 3 条：字段集合、字段顺序（`id`, `catalogVersion`, `title`, `audioFile`, `srtFile`）、`catalogVersion = [1,1,2]`、3 个稳定 ID 严格一致、旧 `title`/文件名/顺序未变。
- **旧文件冻结哈希**：显式断言 `renting.mp3/srt`、`campus.mp3/srt` 的 SHA-256 等于 task-6/task-9 冻结值（见 §2.1）；并断言 `demo_verification.json` 的 `existing_untouched_sha256` 等于这 4 个哈希、`only=["garden"]`、`force_synth=true`、`work_dir` 指向 `ielts-demo-garden-120`。
- garden 15 条 SRT 文本/时间/间隙/对齐/音量、独立 `mutagen` + `ffmpeg` 重解码、WPM；报告中的 `audio.sha256` / `srt.sha256` 与实际文件逐一相等；renting/campus 报告标记 `verified_only_not_rewritten`，garden 标记 `synthesized_and_encoded`。
- SOURCES 覆盖 garden、稳定 ID、catalogVersion、1.0×/0.75×–2.0×、0% 语速、31/31 句，且无旧慢速字样。
- **DB 独立审计（task-12 更新后）**：独立脚本从 CSV 重算 **20,655 词**全量一致（含 2 条派生词）；三套 31 句的 surface/split token 全部命中（72/73、76/76、161/163，missing=0）；`ecdict_verification.json` 与 DB 的 sha256/bytes/count、旧行回归（20,633 保留 + 22 新增）交叉一致——详见 §1.7。

### 2.4 复现命令

```powershell
# 工作区根目录 D:\Lestening Project；脚本仅在缺少依赖时需安装
# 依赖已安装到 D:\Tools\ielts-toolchain\pydeps（edge-tts 7.4.3、imageio-ffmpeg 0.8.2 自带 ffmpeg 9.0.2、mutagen 1.48.1）
python -m pip install --target D:\Tools\ielts-toolchain\pydeps edge-tts imageio-ffmpeg mutagen

# 只新增/重建 garden（全新 work-dir + --force-synth；不会重写 renting/campus 的 MP3/SRT）
python scripts\data\generate_demo_audio.py --only garden --work-dir D:\Tools\ielts-toolchain\tts-work\ielts-demo-garden-120 --force-synth --report scripts\data\demo_verification.json

# 全量重建三套（会重新合成/编码全部材料，一般只在确实要整体重建时使用）
python scripts\data\generate_demo_audio.py --work-dir D:\Tools\ielts-toolchain\tts-work\ielts-demo-all-fresh --force-synth --report scripts\data\demo_verification.json

# 仅校验三套 + manifest（无需网络，不重编码）
python scripts\data\generate_demo_audio.py --verify-only

# 独立审计（3 套 + manifest + 报告交叉检查 + DB + 法务文件）
$env:PYTHONPATH='D:\Tools\ielts-toolchain\pydeps'
python scripts\data\verify_assets_independent.py
```

- `--only KEY [KEY ...]`：只对选中材料合成/编码并写其 MP3/SRT；未选材料只读 `verify_dataset`、对 MP3/SRT 做生成前后 SHA-256 快照（不一致即报错），逐句 `timing` 从 `--previous-report`（默认 `scripts/data/demo_verification.json`）复用并校验 SRT 时间戳一致；`manifest.json` / `SOURCES.md` / `demo_verification.json` 始终按三套完整重写。若旧报告缺失（首次新增材料）需先全量构建。
- 依赖/代理/ffmpeg 自动发现逻辑同前：`--pydeps`/`IELTS_PYDEPS`/默认目录；`--proxy` → `HTTPS_PROXY/HTTP_PROXY/ALL_PROXY` → 探测 `127.0.0.1:7897` → 直连；`--no-proxy` 可禁用。
- 本次缓存目录 `D:\Tools\ielts-toolchain\tts-work\ielts-demo-garden-120`（仓库外，不随交付提交；包含 `garden_01..15_en-GB-RyanNeural_p0pct.mp3` 原始逐句 MP3 与 master WAV）。未使用 Pillow 或外部音频处理库；只依赖 `edge-tts`、`imageio-ffmpeg`、`mutagen`。
- 未调用 `cargo build`；未改动业务 Rust/前端代码、`docs/**`、configs、版本号（task-9 仅写 `scripts/data/**` 与 `src-tauri/resources/demo/**`）。

### 2.5 风险与待同步事项

1. **后端/Rust 需同步（lead 负责，本任务未改）**：
   - task-9：manifest 由 2 条变 3 条、每条新增 `catalogVersion`（1/1/2）；需要后端/安装包测试按新结构读取，并同步 `garden` 的时长预期（80.379 s；窗口 40–120 s）与 15 条 SRT。旧 55–100 s 约束已在 task-6 取消。
   - task-12：**`ecdict_lite.db` 由 20,633 条 / 4,812,800 B / `79f60c4d…` 变为 20,655 条 / 4,820,992 B / `0175ee9c…`**（旧 20,633 行逐字段未变，+22 词）；Rust/测试/打包清单若写死旧条数、大小或哈希需按 §1.7 更新。`lookup_word` 接口与 schema 未变。
2. **旧材料冻结**：`renting`/`campus` 的 MP3/SRT 字节未变（SHA-256 见 §2.1，独立审计显式冻结）；若后续有人用旧任务文档中的旧时间轴或旧哈希，请以本 README / `SOURCES.md` / `demo_verification.json` 的 task-6+task-9 版本为准。
3. **词典已随 garden 扩充（task-12 已完成）**：`ecdict_lite.db` 现为 20,655 词；三套 31 句全部 surface/split token 可查（含 `rooftops`、`neighbours`、`vegetables`、`tomatoes`、`beans`、`was`、`has`、`month's`、`five-minute` 等）。其中 `month's`、`five-minute` 为本地派生，`ll` 等拆分子 token 沿用上游技术义，详见 §1.3/§1.4；未改 schema/lookup。
4. **`docs/**` 仍写旧数字/旧数量（未同步，因写入范围不含 docs）**：`docs/legal/README.md` 仍写演示音频“两套”和 DB 20,633 条 / 4.59 MiB；`docs/legal/ECDICT_NOTICE.md` 仍写 20,633 条 / 4,812,800 B / 旧哈希 `79f60c4d…`，且未提及 2 条本地派生词。建议 lead/文档维护者同步为三套音频与 task-12 新值（20,655 条 / 4,820,992 B / `0175ee9c…`，派生说明见 §1.3）。不影响代码/构建。
5. **Edge-TTS 在线依赖与版权**：生成需联网；本次第 11 句出现一次服务端中断后自动重试成功。语音输出受 Microsoft 适用条款约束（详见 `demo/SOURCES.md`）；文本全部原创，无第三方文本。
6. **稳定 ID 与 catalogVersion 语义**：稳定 ID 固定引用、不随内容哈希变化；`catalogVersion` 是目录代际（1/1/2），二者均非音频内容版本。后续替换演示内容应遵循后端迁移方案，避免用户听写/复习历史脱钩。
7. **验证工具**：本机无 `ffprobe`，使用 `mutagen` + `ffmpeg` 全解码 + 字节头检查；ffmpeg 由 `imageio-ffmpeg` 提供 v9.0.2。

---

## 3. 相关文档

- 数据契约：[`docs/02_DATA_CONTRACTS.md`](../../docs/02_DATA_CONTRACTS.md)
- 法务索引：[`docs/legal/README.md`](../../docs/legal/README.md) · ECDICT 许可与声明：[`docs/legal/ECDICT_LICENSE.txt`](../../docs/legal/ECDICT_LICENSE.txt)、[`docs/legal/ECDICT_NOTICE.md`](../../docs/legal/ECDICT_NOTICE.md)
- 演示音频来源声明：[`src-tauri/resources/demo/SOURCES.md`](../../src-tauri/resources/demo/SOURCES.md)
