# v1.3 / v1.4 写作数据资产（Writing & AI Coach data assets）

本目录是 v1.3「写作训练 + AI CLI」与 v1.4「小作文引导」迭代的数据样例；内置 16 条写作素材位于上级资源目录 [`src-tauri/resources/writing_seed.json`](../../../src-tauri/resources/writing_seed.json)，由 Rust 端 `include_str!` 编译进二进制并在首次启动时播种。v1.4.0 起 UI 展示 4 条 imitation 素材与 `/drill` 新生成的单句仿写加练；12 条旧 `topic_drill` 保留在库中用于兼容，不再在 UI 展示（seed 文件不改，旧库无需迁移）。

全部文本为本项目原创（IELTS Writing Task 2 风格），无外部版权内容。契约来源：`src/types/writing.ts`、`docs/06_IMPLEMENTATION_CONTRACTS.md` 与需求文档 `06_ai.md`（写作训练与 AI 教练）。

## 0. 文件清单

| 文件 | 大小 | 条数/内容 | 用途 |
| :--- | ---: | :--- | :--- |
| [`../../../src-tauri/resources/writing_seed.json`](../../../src-tauri/resources/writing_seed.json) | 7,996 B | **16** 条（4 imitation + 12 topic_drill） | 内置写作素材种子（camelCase，严格 `WritingMaterial`）；`include_str!` + 首启播种 |
| [`import_sample.json`](./import_sample.json) | 888 B | **2** 条 topic_drill | `import_writing_materials` 的 JSON 导入样例（camelCase；带固定 `id`） |
| [`import_sample.csv`](./import_sample.csv) | 633 B | 表头 + **2** 行 topic_drill | `import_writing_materials` 的 CSV 导入样例（snake_case 表头、`\|` 分隔 key_vocab） |
| [`sample_essay.txt`](./sample_essay.txt) | 1,262 B | 3 段 / **193** 词（英文议论文） | `parse_essay_file` / 自由短文写作 / GEC / 批改样例（含 2 处故意错误） |
| [`sample_essay.md`](./sample_essay.md) | 1,262 B | 与 txt 逐字节相同的 3 段正文 | `.md` 文件解析样例（纯段落；**刻意不加标题**以便与 txt/docx 抽取结果一致） |
| [`sample_essay.docx`](./sample_essay.docx) | 2,377 B | 真实 OOXML docx，**3 个 `<w:p>`** | `.docx` 文件解析样例（zip + `word/document.xml` 提取） |
| [`sample_essay_short.txt`](./sample_essay_short.txt) | 101 B | **2 句 / 15 词** | 格式/过短/空内容边界样例（字数不足、不可作为完整作文） |
| `README.md` | — | 本文件 | 数据说明、字段契约与使用方式 |

## 1. `writing_seed.json`（16 条内置写作素材）

- 顶层为 JSON 数组（16 项），**camelCase** 字段，与 `src/types/writing.ts` 的 `WritingMaterial` 完全一致（Rust `models::WritingMaterial` 亦为 `rename_all = "camelCase"`）：
  `id`, `mode`（`imitation` | `topic_drill`）, `topic`, `difficulty`（1|2|3）, `exampleEn?`, `patternHint?`, `promptCn`, `keyVocab: string[]`, `referenceEn`。
- 可选字段：`exampleEn`/`patternHint` 在不需要时**整个键省略**（不写 `null`、不写空串）。4 条 imitation 必须同时携带 `exampleEn` + `patternHint`；12 条 topic_drill 中 4 条带 `patternHint`，均无 `exampleEn`。
- `difficulty`：1=基础，2=进阶，3=高分；`topic`：`education` 教育 / `technology` 科技 / `environment` 环境 / `health` 健康 / `society` 社会 / `work` 工作（对应 `WRITING_TOPIC_LABELS`）。
- 所有 `promptCn` 为中文语义提示；`keyVocab` 每条 3 个（要求 2–3 个）；`referenceEn` 为 7.0+ 参考英文；`exampleEn` 与 `referenceEn` **不同**（同义改写/不同句式），且 imitation 的 example 与 reference 均围绕同一中文语义。
- 内容全部原创，无重复；ID 稳定、可用于幂等播种/更新。`referenceEn` 与 `exampleEn` 均为完整英文句子（首字母大写、以句号/问号/叹号结尾）。

### 1.1 16 条 ID / 题材 / 难度矩阵

| # | id | mode | topic | difficulty | patternHint | exampleEn | 主题 |
| ---: | :--- | :--- | :--- | :---: | :---: | :---: | :--- |
| 1 | `wmat_im_education_01` | imitation | education | 2 | ✓ | ✓ | 自主学习与批判性思维（Not only does… 倒装） |
| 2 | `wmat_im_technology_01` | imitation | technology | 3 | ✓ | ✓ | 科技发展的真正意义（What matters most is not…, but whether…） |
| 3 | `wmat_im_environment_01` | imitation | environment | 3 | ✓ | ✓ | 经济增长与环保平衡（Only by…, can we…） |
| 4 | `wmat_im_health_01` | imitation | health | 2 | ✓ | ✓ | 屏幕时间与健康（The more…, the more likely…） |
| 5 | `wmat_td_education_01` | topic_drill | education | 1 | — | — | 学校投入时间培养创造力 |
| 6 | `wmat_td_education_02` | topic_drill | education | 2 | ✓ | — | 项目式合作学习 vs 死记硬背 |
| 7 | `wmat_td_education_03` | topic_drill | education | 3 | — | — | 高等教育费用上涨与低收入家庭 |
| 8 | `wmat_td_technology_01` | topic_drill | technology | 1 | — | — | 手机应用学习新技能 vs 线下课程 |
| 9 | `wmat_td_technology_02` | topic_drill | technology | 3 | ✓ | — | 人工智能与效率 / 传统岗位 |
| 10 | `wmat_td_environment_01` | topic_drill | environment | 1 | — | — | 鼓励公共交通减少空气污染 |
| 11 | `wmat_td_environment_02` | topic_drill | environment | 3 | ✓ | — | 限塑措施与海洋生态 |
| 12 | `wmat_td_health_01` | topic_drill | health | 1 | — | — | 充足睡眠与青少年发育/情绪 |
| 13 | `wmat_td_health_02` | topic_drill | health | 2 | ✓ | — | 预防 vs 治疗：均衡饮食与规律运动 |
| 14 | `wmat_td_society_01` | topic_drill | society | 2 | — | — | 社区志愿活动与邻里信任 |
| 15 | `wmat_td_society_02` | topic_drill | society | 3 | — | — | 城市化与社区归属感 |
| 16 | `wmat_td_work_01` | topic_drill | work | 2 | — | — | 远程办公的灵活性与团队沟通 |

分布：imitation 4 / topic_drill 12；education 4、technology 3、environment 3、health 3、society 2、work 1；difficulty 1/2/3 = **4 / 6 / 6**；patternHint 共 8 条（4 imitation + 4 drills）。

### 1.2 用法

- Rust 端 `include_str!("../../resources/writing_seed.json")` → `serde_json::from_str::<Vec<WritingMaterial>>`；首启播种（仅当未 seed 或按迁移策略）写入 `writing_materials` 表，`key_vocab` 存 JSON 数组字符串。字段均为 camelCase，可选字段缺省为 `None`。
- 前端按 `mode` / `topic` 筛选：`listWritingMaterials('imitation')` 应得 4 条，`topic_drill` 应得 12 条；按 `education` 应得 4 条、`technology/environment/health` 各 3 条、`society` 2 条、`work` 1 条。**v1.4.0 起 UI 只用 imitation（4 条 + `/drill` 生成）；12 条 topic_drill 为历史数据保留、不再展示**；旧导入/扩题/删除后端 API 保留兼容但无 UI 入口；`/drill` 新生成的是 imitation（带 `exampleEn`）。
- 种子内容稳定（数量 16、ID 集合、难度与模式分布固定）。

## 2. 导入样例

### 2.1 `import_sample.json`

- 顶层数组 **2 条** `topic_drill`（camelCase，`WritingMaterial` 结构）：`wmat_import_json_01`（education / difficulty 2 / 带 `patternHint`）、`wmat_import_json_02`（technology / difficulty 3 / 无可选字段）。
- ID 不与 `writing_seed.json` 的 16 条冲突；导入后库中应新增 **2** 条（`import_writing_materials` 返回 2）。
- 覆盖场景：JSON 导入、带 `id` 的幂等 upsert、`patternHint` 可选缺省、中文 `promptCn` 与 `keyVocab` 数组解析。

### 2.2 `import_sample.csv`

- 编码 UTF-8 **无 BOM**、LF；首行表头严格为（snake_case）：

```text
mode,topic,difficulty,example_en,pattern_hint,prompt_cn,key_vocab,reference_en
```

- 共 **2 行数据**，均可被 Python `csv.reader` 读取为 8 列；`mode` 均为 `topic_drill`；`example_en` 为空串（表示无可选例句）；`key_vocab` 用 `|` 分隔（如 `invest|public transport|awareness`）。
- 逗号/引号转义：`pattern_hint` 与 `reference_en` 内含英文逗号时整格加双引号；第二行 `reference_en` 内含 ASCII 双引号 `"screen-free"`，按 CSV 标准写作 `""screen-free""`。原始文件内容：

```csv
mode,topic,difficulty,example_en,pattern_hint,prompt_cn,key_vocab,reference_en
topic_drill,environment,2,,"Not only..., but also...",政府不仅应当投资公共交通，还应当提高公众的环保意识。,invest|public transport|awareness,"Governments should not only invest in public transport, but also raise public awareness of environmental protection."
topic_drill,health,1,,It is + adj. + for sb. to do sth.,学校应当鼓励学生参加“无屏幕”活动，例如户外运动。,screen-free|outdoor sports|well-being,"Pupils should be encouraged to take part in ""screen-free"" activities, such as outdoor sports."
```

- CSV **没有 id 列**：导入时由后端生成稳定/唯一 ID（或按导入实现生成 `wmat_csv_*`）；解析映射为 camelCase：`example_en→exampleEn`、`pattern_hint→patternHint`、`prompt_cn→promptCn`、`key_vocab→keyVocab`（按 `|` 拆分、去空白）、`reference_en→referenceEn`、`difficulty→int`。空 `example_en`/`pattern_hint` 映射为 `None`/缺省，不写入空字符串 `Some("")`（具体以 Rust 导入实现为准；本数据保证空串只出现在可选列）。
- 预期：导入成功后新增 **2** 条（environment 1 条 difficulty 2，health 1 条 difficulty 1）；与 JSON 样例合计 +4 条（若库中尚未存在）。

## 3. 短文样例

### 3.1 `sample_essay.txt` / `.md` / `.docx`（同一篇 3 段英文议论文）

- 题目（示意）：*Some people think governments should spend more money on public transport, while others believe roads deserve greater investment. Discuss both views and give your own opinion.*
- 正文：**3 段**、**193 词**（按空白分词；字母词计数同为 193）、12 个句子、约 1.26 KB（txt/md 都是 1,262 B，**逐字节相同**）。
- `.md` 刻意不加 `#` 标题或 Markdown 标记——`.md` 解析为直接读文本，保证 `parse_essay_file` 对 `.txt`/`.md`/`.docx` 抽取出的三段正文一致。
- **故意保留的 2 处轻微语言错误（供 Local GEC 展示）+ 1 处中式表达（供 AI revision）**：
  1. 语法：`governments should spends more money on it` → 应为 `should spend`（第 2 段；情态动词后误加第三人称单数）。
  2. 拼写：`protect the enviroment` → 应为 `environment`（第 2 段末）。
  3. 中式模板句：`With the development of society, more and more people pay attention to the traffic problem.`（第 2 段开头）。
  其余拼写（英式 `prioritise` 等）与语法保持正确，整体可正常批改；全文共 12 句，足够做多问题展示。
- `sample_essay.docx`：**真实有效 OOXML 包**（2,377 B，zip 可读，`testzip() is None`），由 Python `zipfile` 生成，含 5 个部件：
  `[Content_Types].xml`、`_rels/.rels`、`word/document.xml`、`word/_rels/document.xml.rels`、`word/styles.xml`。
  `word/document.xml` 中恰好 **3 个 `<w:p>`、每个 1 个 `<w:r>`/`<w:t>`**（`xml:space="preserve"`），不含标题/表格/图片；按 `w:p` 抽取文本以 `\n\n` 连接后与 `sample_essay.txt` 完全相等。另已用 `python-docx 1.2.0` 实际打开验证：识别为 3 段，全文与 txt 一致。
- **QA 提示**：`parse_essay_file` 对三格式的抽取结果正文应一致（txt 与 md 完全相等；docx 去除尾随换行/统一换行后与 txt 相等）；`LocalGecResult.issues` 至少应覆盖 `should spends`（语法）与 `enviroment`（拼写）中的 1–2 项（具体取决于 harper-core 规则与 span 计算；`startChar/endChar` 须落在原文合法范围）。

### 3.2 `sample_essay_short.txt`

- 2 句、15 词：`Public transport is important for modern cities. Governments should invest more in buses and trains.`
- 用于边界/格式对照：解析器应正常读出纯文本，但批改/评分流程应把它识别为**过短/内容不足**（或按产品约定给出友好提示），不得崩溃。

## 4. 使用提示与边界

- **写作种子是 include_str 编译期资源**：修改 `writing_seed.json` 后需重新编译 Rust；16 条 ID 固定，不要随意改名（用户提交/弱点/幂等播种可能按 ID 关联）。`import_sample.json` 的 2 条、CSV 的 2 条是「导入样例」，**不包含在 seed 的 16 条中**，导入后库中会多于 16 条（预期 16 + 2 或 + 4，视导入哪种/是否去重）。
- **Common typo / 语法点**：`sample_essay` 中 `should spends` 与 `enviroment` 是**故意**保留的，供 GEC/批改演示；不要把它们「修正」进 `sample_essay.txt/md/docx`（否则 GEC 演示将无问题可标）。
- **英式拼写**：范文/参考句使用 en-GB 拼写（prioritise、memorisation、minimise、urbanisation、neighbour）与 IELTS 场景一致；`promptCn` 为自然中文，不含英文答案泄漏（`keyVocab` 为词汇提示，英文参考在 `referenceEn`，前端可按产品设计决定作答前是否隐藏）。
- **CSV 导入注意**：解析请用标准 CSV 解析器（UTF-8、无 BOM、支持引号内逗号与 `""` 转义），不要简单 `split(",")`；`example_en`/`pattern_hint` 允许空串（可选）。若后端要求 CSV 的 `difficulty`/`key_vocab` 等严格校验，本样例已符合（difficulty 为正整数、key_vocab 用 `|` 无首尾空格）。
- **docx 注意**：最小 OOXML 包含正文/样式/关系部件，正文仅有 3 段文本；解析应读 `word/document.xml`（可忽略 `word/styles.xml`）。若用 python-docx 打开也应识别为 3 段（依赖标准 OOXML 包结构）。本文档由 `zipfile` + XML 字符串直接生成，无外部 Office 依赖。
- **未改动范围**：本目录只提供上述写作数据样例与 README；未触碰 `src-tauri/resources/ecdict_lite.db`、`demo/**`、Rust、`src/**`、`docs/**`、configs 或版本号。
