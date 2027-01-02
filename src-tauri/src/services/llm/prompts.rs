//! Prompt templates and message builders for the v1.3 AI writing features.
//!
//! Built-in gorilla prompts live here so they can be tested independently of
//! the network layer. Users may override the two grading prompts through
//! `llm_profiles.essay_prompt` / `llm_profiles.sentence_prompt`; an empty or
//! whitespace-only override falls back to the built-in default.

use crate::models::{CoachHistoryTurn, LlmProfile, WritingMaterial};

use super::client::ChatMessage;

/// Built-in essay-grading prompt. Verbatim copy of the v1.3 contract
/// (docs/06_ai.md §3.4): IELTS four-dimension grading with strict JSON output.
pub const DEFAULT_ESSAY_PROMPT: &str = r#"你是一名拥有 10 年经验的雅思写作前考官，请严格按照雅思官方四维标准（TR/TA, CC, LR, GRA）批改用户提交的英文短文。
你必须且只能输出一个合法的 JSON 对象，严禁输出任何 JSON 以外的解释文本，结构必须严格符合：
{
  "overall_band": 6.0,
  "scores": {
    "tr_ta": { "band": 6.0, "comment": "中文点评" },
    "cc": { "band": 6.0, "comment": "中文点评" },
    "lr": { "band": 5.5, "comment": "中文点评" },
    "gra": { "band": 6.0, "comment": "中文点评" }
  },
  "sentence_revisions": [
    { "original": "原句", "revised": "7.0+分改写", "error_type": "grammar|chinglish|vocabulary|coherence", "explanation": "中文解析" }
  ],
  "recurring_weaknesses": {
    "words": ["错词原型"],
    "patterns": ["语法/句式弱点标签"]
  },
  "polished_essay": "整体润色后的 7.5 分范文",
  "actionable_advice": "2条立即可执行的改进建议"
}"#;

/// Built-in single-sentence coaching prompt. The model must return one JSON
/// object matching `SentenceAiFeedback` (snake_case keys, docs/06_ai.md §2.2).
pub const DEFAULT_SENTENCE_PROMPT: &str = r#"你是一名资深雅思写作教师，请针对用户的单句写作练习给出精准、鼓励性的中文点评。
你必须且只能输出一个合法的 JSON 对象，严禁输出任何 JSON 以外的解释文本，结构必须严格符合：
{
  "band": 6.5,
  "comment": "中文总评（1-2 句）",
  "revised": "7.0+ 分改写版本（完整英文句子）",
  "strengths": ["写得好的地方"],
  "improvements": ["可改进的具体问题"],
  "upgrades": [
    { "original": "原表达片段", "better": "更地道的表达", "reason": "中文理由" }
  ],
  "pattern_tip": "可复用的句型或语法提示"
}
要求：
- band 为 0-9 的数字（通常 4-9），保留一位小数；
- comment、improvements、pattern_tip 使用中文；revised 必须是完整、自然的英文句子；
- 只输出上述 JSON 对象，不要 Markdown 代码围栏、不要任何额外解释。"#;

/// System prompt for the AI study coach. The frozen local `LearningSnapshot`
/// JSON is appended by [`build_coach_messages`] so the model never sees raw DB
/// rows and is explicitly told not to invent missing statistics.
pub const DEFAULT_COACH_SYSTEM_PROMPT: &str = r#"你是 Mimir 的 AI 学习教练。你只能基于下面提供的本地学情快照（JSON）和用户的问题作答，严禁虚构快照中不存在的数据；如果某项统计为空或为 0，要如实说明数据不足。
回复要求：
- 使用 Markdown（标题、列表、加粗、短段落皆可），精炼、具体、可执行，适合在命令面板中快速阅读；
- 不要输出 JSON，不要用代码围栏包裹整段回复；
- 涉及错词或句式时直接引用快照里的条目；给出练习建议时优先复用快照中的高频错词与弱点；
- 用户输入是斜杠指令时，按对应语义回答：/weakness 跨听写与写作的错词 + 句式诊断；/summary 学习趋势复盘；/plan 结合今日到期量给出 30 分钟学习计划；/drill 说明练笔建议（题目由本地另行生成）；/help 介绍可用指令；
- 不要索要或复述 API Key 等敏感配置。"#;

/// System prompt for generating AI add-on **single-sentence imitation** drills
/// (used by AI CLI `/drill <topic>` and the legacy `generate_topic_drills` IPC).
///
/// Since v1.4.0 the old 题材进阶 tab is gone; generated drills are added to the
/// 单句仿写 library (`mode = imitation`), so each item must include an
/// `example_en` key sentence in addition to pattern/keywords/reference. The
/// routing keywords `prompt_cn` / `reference_en` are kept for text mocks.
pub const DEFAULT_DRILL_SYSTEM_PROMPT: &str = r#"你是一名雅思写作教练，请按指定题材生成“单句仿写”加练题，优先自然融入用户的高频错词（不要生硬堆砌）。
你必须且只能输出一个合法的 JSON 数组，严禁输出任何 JSON 以外的解释文本；数组长度必须等于用户要求的数量，每道题的结构严格为：
[
  {
    "prompt_cn": "中文句子题干（用户要写的目标句）",
    "example_en": "展示该句型的 7.0+ 英文示范关键句（与 reference_en 不同的表达）",
    "reference_en": "对应中文题干的地道英文参考译文",
    "key_vocab": ["关键词1", "关键词2"],
    "pattern_hint": "可复用的英文句型骨架（可含中文占位）",
    "difficulty": 2
  }
]
要求：
- prompt_cn 为自然、完整的中文句子；reference_en 为对应的 7.0+ 表达；
- example_en 用另一个例子演示该句型（与 reference_en 不完全相同，用来提示句式而不是直接给答案）；
- pattern_hint 为可复用的英文句型骨架（可含中文占位）且不能为空；key_vocab 为 2-4 个英文关键词或短语；
- difficulty 为 1、2 或 3 的整数；题目难度可分层；
- 只输出 JSON 数组，不要 Markdown 代码围栏或额外解释。"#;

/// System prompt for the guided short-letter generator (v1.4.0, "小作文引导").
///
/// The model receives the user's topic + letter type and must return one JSON
/// object containing 5–7 Chinese sentence prompts. Each sentence carries
/// **5–6 key words/phrases only** (the single hint level, per user feedback in
/// v1.4.1: hints must not reveal sentence patterns or full sentences) and a
/// reference English sentence shown after submission. The marker
/// `guided_letter` also lets text-based mocks route this request
/// unambiguously.
pub const DEFAULT_GUIDED_LETTER_SYSTEM_PROMPT: &str = r#"你是 Mimir 的雅思小作文（General Training Task 1 书信）逐句引导教练。用户会提供一个作文题目与书信类型；你要生成“用户需要写的内容”，把它拆成 5–7 句按书信逻辑排列的中文句子，供用户逐句写成英文。每句都配有英文关键词提示和英文参考句。你必须且只能输出一个合法的 JSON 对象，不要 Markdown 代码围栏或任何解释文字。结构严格为：
{
  "title": "简短英文标题（不超过 80 个字符）",
  "salutation": "英文称呼，如 Dear Tom,",
  "closing": "英文结束语，如 Yours sincerely,",
  "signature": "英文署名，如 Li Hua",
  "sentences": [
    {
      "prompt_cn": "第 1 句要写的中文内容（完整的一句话，不要编号，不要出现英文答案）",
      "key_vocab": ["关键词1", "关键词2", "关键词3", "关键词4", "关键词5"],
      "reference_en": "对应这句中文的地道英文参考句"
    }
  ],
  "reference_letter": "完整英文参考范文（含称呼、正文与落款）",
  "tips": ["针对本题的中文写作提醒 1", "针对本题的中文写作提醒 2"]
}
要求：
- 书信类型以用户消息中的【书信类型】为准；若题目明显指定了其他写信目的，也必须在保留题目要点的基础上自然调整；必须围绕题目中的身份、对象、目的与全部要点展开，不得偏题；
- sentences 恰好 5–7 句，按“开头说明目的 → 主体展开要点 → 结尾期待回复”的顺序；每句 prompt_cn 只描述该句要表达的中文内容，不要出现英文答案；
- key_vocab 每句必须给 5–6 个英文关键词或短语（如名词、动词、搭配、时间/地点表达），用来提示这一句要写到的内容；**不要给完整英文句子、不要给句型模板或半成品句子、不要加 pattern_hint 字段**——提示只给关键词，让用户自己组织成句；
- reference_en 是对应中文句子的 7.0+ 英文表达；reference_letter 把称呼、参考句、结束语、署名连成完整书信；
- tips 为 2–4 条针对本题的中文书信写作提醒；
- 所有字段必须存在且类型正确；不要输出额外字段。"#;

fn effective_prompt<'a>(custom: Option<&'a str>, default: &'a str) -> &'a str {
    custom
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default)
}

/// Essay-grading system prompt: user override when non-empty, else the
/// built-in [`DEFAULT_ESSAY_PROMPT`].
pub fn effective_essay_prompt(profile: &LlmProfile) -> &str {
    effective_prompt(profile.essay_prompt.as_deref(), DEFAULT_ESSAY_PROMPT)
}

/// Single-sentence coaching system prompt: user override when non-empty, else
/// the built-in [`DEFAULT_SENTENCE_PROMPT`].
pub fn effective_sentence_prompt(profile: &LlmProfile) -> &str {
    effective_prompt(profile.sentence_prompt.as_deref(), DEFAULT_SENTENCE_PROMPT)
}

/// Build `[system, user]` messages for essay grading. The system prompt is the
/// profile's custom prompt or the built-in one; the user message carries the
/// essay title and the full content.
pub fn build_essay_messages(profile: &LlmProfile, title: &str, content: &str) -> Vec<ChatMessage> {
    let title = match title.trim() {
        "" => "未命名短文",
        value => value,
    };
    vec![
        ChatMessage::new("system", effective_essay_prompt(profile)),
        ChatMessage::new(
            "user",
            format!(
                "请按雅思写作四维标准批改下面这篇英文短文，并严格按照系统要求只输出 JSON 对象（overall_band / scores / sentence_revisions / recurring_weaknesses / polished_essay / actionable_advice）。\n\n【标题】{title}\n\n【正文】\n{}",
                content.trim()
            ),
        ),
    ]
}

/// Build `[system, user]` messages for single-sentence coaching. The user
/// message includes the original material (mode/topic/difficulty/prompt,
/// example, pattern hint, key vocabulary and reference answer) plus the
/// student's own sentence.
pub fn build_sentence_messages(
    profile: &LlmProfile,
    material: &WritingMaterial,
    user_text: &str,
) -> Vec<ChatMessage> {
    let mut user = String::new();
    user.push_str("【原题材料】\n");
    let mode_label = match material.mode.as_str() {
        "imitation" => "单句仿写",
        "topic_drill" => "题材单句进阶",
        other => other,
    };
    user.push_str(&format!("- 练习模式：{mode_label}\n"));
    user.push_str(&format!("- 题材：{}\n", material.topic.trim()));
    user.push_str(&format!("- 难度：{} / 3\n", material.difficulty));
    user.push_str(&format!("- 中文题干：{}\n", material.prompt_cn.trim()));
    if let Some(example) = material
        .example_en
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        user.push_str(&format!("- 高分例句：{example}\n"));
    }
    if let Some(pattern) = material
        .pattern_hint
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        user.push_str(&format!("- 句型骨架：{pattern}\n"));
    }
    let vocab = material
        .key_vocab
        .iter()
        .map(|word| word.trim())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    if !vocab.is_empty() {
        user.push_str(&format!("- 建议关键词：{}\n", vocab.join(", ")));
    }
    user.push_str(&format!("- 参考表达：{}\n", material.reference_en.trim()));
    user.push_str("\n【学生作答】\n");
    user.push_str(user_text.trim());
    user.push_str(
        "\n\n请针对学生的单句作答给出中文点评、7.0+ 改写与可复用句型提示，并严格按系统要求只输出一个 JSON 对象（含 band / comment / revised / strengths / improvements / upgrades / pattern_tip 字段）。",
    );
    vec![
        ChatMessage::new("system", effective_sentence_prompt(profile)),
        ChatMessage::new("user", user),
    ]
}

/// Build `[system, user]` messages for the AI study coach, injecting the
/// already-aggregated local learning snapshot into the system prompt.
pub fn build_coach_messages(snapshot_json: &str, user_input: &str) -> Vec<ChatMessage> {
    build_coach_messages_with_options(Some(snapshot_json), user_input, None, None, &[])
}

/// Build coach messages with optional custom Agent system prompt, imported
/// user memory context, optional local snapshot, and multi-turn history.
pub fn build_coach_messages_with_options(
    snapshot_json: Option<&str>,
    user_input: &str,
    custom_system_prompt: Option<&str>,
    memory_context: Option<&str>,
    history: &[CoachHistoryTurn],
) -> Vec<ChatMessage> {
    let base_prompt = custom_system_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_COACH_SYSTEM_PROMPT);

    let mut system = base_prompt.to_string();

    if let Some(memory) = memory_context.map(str::trim).filter(|s| !s.is_empty()) {
        let capped: String = memory.chars().take(8000).collect();
        system.push_str("\n\n【用户长期记忆（已启用，回答时请自然结合）】\n");
        system.push_str(&capped);
    }

    if let Some(snap) = snapshot_json.map(str::trim).filter(|s| !s.is_empty()) {
        system.push_str("\n\n【本地学情快照 JSON（唯一数据来源）】\n");
        system.push_str(snap);
    }

    let mut messages = Vec::with_capacity(history.len().min(20) + 2);
    messages.push(ChatMessage::new("system", system));

    let keep_start = history.len().saturating_sub(20);
    for turn in history.get(keep_start..).unwrap_or_default() {
        let role = turn.role.trim();
        let content = turn.content.trim();
        if content.is_empty() || (role != "user" && role != "assistant") {
            continue;
        }
        let capped_turn: String = content.chars().take(4000).collect();
        messages.push(ChatMessage::new(role, capped_turn));
    }

    messages.push(ChatMessage::new("user", user_input.trim()));
    messages
}

/// Build messages asking the model for `count` topic-based translation drills,
/// optionally biased toward the user's high-frequency listening mistake words.
pub fn build_drill_messages(topic: &str, count: usize, weak_words: &[String]) -> Vec<ChatMessage> {
    let topic = match topic.trim() {
        "" => "general",
        value => value,
    };
    let weak = weak_words
        .iter()
        .map(|word| word.trim())
        .filter(|word| !word.is_empty())
        .take(12)
        .collect::<Vec<_>>();
    let weak_text = if weak.is_empty() {
        "暂无（无需刻意融入）".to_string()
    } else {
        weak.join(", ")
    };
    let user = format!(
        "请生成 {count} 道单句仿写加练题。\n- 题材：{topic}\n- 数量：{count}\n- 用户高频错词（优先自然融入）：{weak_text}\n\n每道题都必须包含 prompt_cn / example_en / reference_en / key_vocab / pattern_hint / difficulty。严格只输出长度为 {count} 的 JSON 数组，不要任何额外文字或代码围栏。"
    );
    vec![
        ChatMessage::new("system", DEFAULT_DRILL_SYSTEM_PROMPT),
        ChatMessage::new("user", user),
    ]
}

/// Build `[system, user]` messages for generating a guided short letter from a
/// user-supplied topic and letter type. The result is parsed as a
/// `GuidedLetter` JSON object (snake_case keys inside the JSON).
pub fn build_guided_letter_messages(topic: &str, letter_type_label: &str) -> Vec<ChatMessage> {
    let user = format!(
        "任务类型：guided_letter（小作文引导 · 书信类）\n【作文题目】\n{}\n\n【书信类型】{}\n\n请根据题目生成逐句引导内容，严格按系统要求只输出一个 JSON 对象（title / salutation / closing / signature / sentences / reference_letter / tips）。每句必须含 5–6 个英文关键词 key_vocab（只给关键词，不要句型或完整句子）、参考句 reference_en 与中文内容 prompt_cn；不要输出 pattern_hint。",
        topic.trim(),
        letter_type_label.trim(),
    );
    vec![
        ChatMessage::new("system", DEFAULT_GUIDED_LETTER_SYSTEM_PROMPT),
        ChatMessage::new("user", user),
    ]
}
