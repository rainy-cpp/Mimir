//! 离线词典服务（docs/02_DATA_CONTRACTS.md `lookup_word` / docs/03 Task 2.2）。
//!
//! - 只读打开 ECDICT-lite SQLite（`words(word PK, phonetic_uk, phonetic_us, translation,
//!   definition, tag, frequency)`），毫秒级返回音标与中文释义；
//! - 查询规范化：trim → 转小写 → 弯撇号转直撇号 → 去外层标点；精确命中优先，未命中时做
//!   少量安全的词形还原（复数 / 过去式 / 现在分词 / 常见不规则变化），全部通过参数化查询完成；
//! - 发音：`lookup_with_audio` 复用 [`TtsManager`] 的内容哈希缓存；TTS 失败只记录 `warn` 并
//!   降级返回 `audio_local_path = None` 的词条，不阻塞查词（断网可用）。

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::{repo_settings, Database};
use crate::error::AppResult;
use crate::infra::http::shared_client;
use crate::models::{VoiceProfile, YoudaoConfig};
use crate::services::tts::TtsManager;

/// 词典查询结果（IPC 契约：camelCase；`audioLocalPath` 为可选字段，无音频时省略）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordEntry {
    /// 规范化后的查询词（小写、去外层标点；词形还原命中时仍返回查询词本身，便于朗读原词）
    pub word: String,
    /// 英式音标（原样来自词典，去首尾空白）
    pub phonetic_uk: String,
    /// 美式音标（原样来自词典，去首尾空白）
    pub phonetic_us: String,
    /// 中文释义（原样来自词典，去首尾空白）
    pub translation: String,
    /// 本地缓存的发音音频绝对路径；合成失败 / 未请求时为 `None`（JSON 中省略）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_local_path: Option<String>,
    /// 本地缓存的英式发音音频绝对路径（有道 type=1）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uk_audio_path: Option<String>,
    /// 本地缓存的美式发音音频绝对路径（有道 type=2）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub us_audio_path: Option<String>,
    /// 词条来源：`cache` | `youdao_api` | `youdao_web` | `ecdict`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Result of looking up a word in `ECDICT-lite` along with its inferred base lemma
/// (when the query hit via suffix/irregular lemmatization or an inflected entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictLookupMatch {
    pub entry: WordEntry,
    pub lemma: Option<String>,
}

/// 离线词典服务：持有一个只读 SQLite 连接（`Mutex` 串行化查询，保证 `Send + Sync`）。
pub struct DictService {
    conn: Mutex<Connection>,
}

impl DictService {
    /// 只读打开 ECDICT-lite 数据库并校验 `words` 表结构。
    ///
    /// 任何打开/结构错误都返回明确中文 `Err`（`DICT_DB_OPEN_FAILED` / `DICT_SCHEMA_INVALID`），
    /// 绝不 panic。
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, String> {
        let path = db_path.as_ref();
        if !path.exists() {
            return Err(format!(
                "DICT_DB_OPEN_FAILED: 找不到本地词典数据库 `{}`，请确认 ECDICT-lite 资源已正确安装",
                path.display()
            ));
        }
        if !path.is_file() {
            return Err(format!(
                "DICT_DB_OPEN_FAILED: 本地词典路径 `{}` 不是有效的数据库文件",
                path.display()
            ));
        }

        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|err| {
            format!(
                "DICT_DB_OPEN_FAILED: 无法只读打开本地词典数据库 `{}`：{err}",
                path.display()
            )
        })?;
        // 只读连接 + 短暂等待，避免启动瞬间遇到其他进程写锁时立刻失败。
        let _ = conn.busy_timeout(Duration::from_secs(2));
        validate_schema(&conn, path)?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 查询单词，返回规范化后的词条、音标与中文释义（不含发音）。
    ///
    /// - 精确命中优先（小写精确，其次 ASCII 大小写不敏感，兼容 `China`/`Monday` 等专有名词）；
    /// - 未命中时尝试常见词形还原（`students → student`、`studies → study`、`walked → walk`、
    ///   `making → make`、`went → go` 等）；
    /// - 仍未找到返回 `DICT_NOT_FOUND: 本地词典暂未收录 `word`...`。
    pub fn lookup(&self, word: &str) -> Result<WordEntry, String> {
        let key = normalize_word(word);
        if key.is_empty() {
            return Err(format!(
                "DICT_NOT_FOUND: 本地词典暂未收录 `{}`（查询词为空或仅含标点符号）",
                word.trim()
            ));
        }

        let conn = self
            .conn
            .lock()
            .map_err(|_| "DICT_DB_ERROR: 本地词典连接锁已失效，请重新打开词典服务".to_string())?;
        match query_with_fallback(&conn, &key)? {
            Some((row, _matched_lemma)) => Ok(build_entry(&key, row)),
            None => Err(format!(
                "DICT_NOT_FOUND: 本地词典暂未收录 `{key}`（已尝试常见词形还原，请检查拼写或确认该词是否在精简词库中）"
            )),
        }
    }

    /// Look up one word/phrase in local `ECDICT-lite`, returning both the entry
    /// and an optional base `lemma` (for dictation inflection tolerance).
    pub fn lookup_with_lemma(&self, word: &str) -> Result<DictLookupMatch, String> {
        let key = normalize_query_phrase(word);
        if key.is_empty() {
            return Err(format!(
                "ASSET_DICT_MISS: 本地词典暂未收录 `{}`",
                word.trim()
            ));
        }
        let conn = self
            .conn
            .lock()
            .map_err(|_| "DICT_DB_ERROR: 本地词典连接锁已失效，请重新打开词典服务".to_string())?;
        lookup_single_with_lemma(&conn, &key)?
            .ok_or_else(|| format!("ASSET_DICT_MISS: 本地词典暂未收录 `{key}`"))
    }

    /// Batch look up normalized words/phrases under a single lock acquisition
    /// (fast path for importing 22 IELTS chapters with thousands of targets).
    pub fn batch_lookup_with_lemma(&self, words: &[String]) -> HashMap<String, DictLookupMatch> {
        let mut results: HashMap<String, DictLookupMatch> = HashMap::with_capacity(words.len());
        let Ok(conn) = self.conn.lock() else {
            return results;
        };
        for raw in words {
            let key = normalize_query_phrase(raw);
            if key.is_empty() || results.contains_key(&key) {
                continue;
            }
            if let Ok(Some(found)) = lookup_single_with_lemma(&conn, &key) {
                results.insert(key, found);
            }
        }
        results
    }

    /// 查询单词并尝试生成 / 复用本地发音缓存。
    ///
    /// - 查词失败（未收录 / DB 错误）仍返回 `Err`；
    /// - 查词成功后调用 `manager.synthesize(&entry.word, profile, speed)`：
    ///   - 成功（含缓存命中）→ `audio_local_path = Some(绝对路径)`；
    ///   - 失败（断网、配置错误、引擎不可用等）→ 仅 `log::warn!`，返回 `audio_local_path = None`
    ///     的词条，**不向调用方报错**，保证离线查词可用。
    pub async fn lookup_with_audio(
        &self,
        word: &str,
        manager: &TtsManager,
        profile: &VoiceProfile,
        speed: f32,
    ) -> Result<WordEntry, String> {
        let mut entry = self.lookup(word)?;
        match manager.synthesize(&entry.word, profile, speed).await {
            Ok(result) => {
                entry.audio_local_path = Some(result.audio_local_path);
            }
            Err(err) => {
                log::warn!(
                    "词典发音合成失败（word={}，profile={}，speed={:.2}），已降级为无音频词条：{}",
                    entry.word,
                    profile.id,
                    speed,
                    err
                );
                entry.audio_local_path = None;
            }
        }
        Ok(entry)
    }

    /// 本地优先的三级查词（可注入在线抓取器，便于离线 / 缓存命中单测）：
    /// 0. 本地 SQLite `dict_cache` 毫秒级命中；
    /// 1. 本地 ECDICT-lite 词库命中即返回，不发起任何网络请求；
    /// 2. 仅当本地词库未收录时，才请求在线有道（官方 API 或零配置轻量接口 + 音频缓存）。
    pub async fn lookup_tiered_with_fetcher<F, Fut>(
        &self,
        db: &Database,
        word: &str,
        now_ms: i64,
        online_fetcher: F,
    ) -> Result<WordEntry, String>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<WordEntry, String>>,
    {
        let key = normalize_query_phrase(word);
        if key.is_empty() {
            return Err(format!(
                "DICT_NOT_FOUND: 词典暂未收录 `{}`（查询词为空或仅含标点符号）",
                word.trim()
            ));
        }

        // 0) SQLite 缓存命中：毫秒级返回，不触发网络或 ECDICT 查询
        if let Ok(Some(cached)) = db.with_read(|conn| lookup_dict_cache(conn, &key)) {
            return Ok(cached);
        }

        // 1) 本地 ECDICT-lite 优先：本地命中直接返回，绝不触发网络。
        let local_miss_error = match self.lookup(&key) {
            Ok(mut local) => {
                local.source = Some("ecdict".to_string());
                return Ok(local);
            }
            Err(err) => err,
        };

        // 2) 仅本地未收录时，在线有道查词（官方 API -> 轻量公开接口），成功即写入本地缓存
        match online_fetcher(key.clone()).await {
            Ok(mut entry) if !entry.translation.trim().is_empty() => {
                entry.word = key;
                if entry.audio_local_path.is_none() {
                    entry.audio_local_path = entry
                        .uk_audio_path
                        .clone()
                        .or_else(|| entry.us_audio_path.clone());
                }
                let _ = db.with_conn(|conn| upsert_dict_cache(conn, &entry, now_ms));
                return Ok(entry);
            }
            Ok(_) => {
                log::debug!("在线词典返回空释义，降级至本地 ECDICT：word={key}");
            }
            Err(err) => {
                log::warn!("在线查词失败或超时（word={key}），降级至本地 ECDICT：{err}");
            }
        }
        Err(local_miss_error)
    }

    /// 生产环境三级降级查词入口：自动读取本地 Youdao 配置、缓存目录与 ECDICT。
    pub async fn lookup_tiered(
        &self,
        db: &Database,
        audio_cache_dir: &Path,
        word: &str,
        now_ms: i64,
    ) -> Result<WordEntry, String> {
        let config = load_youdao_config(db).unwrap_or_default();
        let cache_dir = audio_cache_dir.join("youdao");
        self.lookup_tiered_with_fetcher(db, word, now_ms, move |query| async move {
            fetch_youdao_word(&query, &config, &cache_dir).await
        })
        .await
    }
}

impl std::fmt::Debug for DictService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DictService").finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Schema validation & row querying
// ---------------------------------------------------------------------------

/// `words` 表中查询实际使用的列（顺序与 [`query_one`] 的读取下标一致）。
const REQUIRED_COLUMNS: [&str; 4] = ["word", "phonetic_uk", "phonetic_us", "translation"];

const EXACT_SQL: &str =
    "SELECT COALESCE(phonetic_uk, ''), COALESCE(phonetic_us, ''), COALESCE(translation, '') \
     FROM words WHERE word = ?1 LIMIT 1";
const NOCASE_SQL: &str =
    "SELECT COALESCE(phonetic_uk, ''), COALESCE(phonetic_us, ''), COALESCE(translation, '') \
     FROM words WHERE word = ?1 COLLATE NOCASE LIMIT 1";

#[derive(Debug, Clone, PartialEq, Eq)]
struct WordRow {
    phonetic_uk: String,
    phonetic_us: String,
    translation: String,
}

fn validate_schema(conn: &Connection, path: &Path) -> Result<(), String> {
    let mut stmt = conn.prepare("PRAGMA table_info(words)").map_err(|err| {
        format!(
            "DICT_SCHEMA_INVALID: 无法读取本地词典表结构（`{}` 可能不是有效的 ECDICT-lite 数据库）：{err}",
            path.display()
        )
    })?;
    let columns: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|err| {
            format!(
                "DICT_SCHEMA_INVALID: 读取本地词典表结构失败（`{}`）：{err}",
                path.display()
            )
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| {
            format!(
                "DICT_SCHEMA_INVALID: 读取本地词典表结构失败（`{}`）：{err}",
                path.display()
            )
        })?;

    if columns.is_empty() {
        return Err(format!(
            "DICT_SCHEMA_INVALID: 本地词典数据库 `{}` 缺少 words 表，无法查询词条",
            path.display()
        ));
    }
    let missing: Vec<&str> = REQUIRED_COLUMNS
        .iter()
        .filter(|required| {
            !columns
                .iter()
                .any(|column| column.eq_ignore_ascii_case(required))
        })
        .copied()
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "DICT_SCHEMA_INVALID: 本地词典 words 表结构不完整，缺少列：{}（需要 word / phonetic_uk / phonetic_us / translation）",
            missing.join("、")
        ));
    }
    Ok(())
}

fn query_one(conn: &Connection, sql: &str, key: &str) -> Result<Option<WordRow>, String> {
    let mut stmt = conn
        .prepare_cached(sql)
        .map_err(|err| format!("DICT_DB_ERROR: 准备本地词典查询失败：{err}"))?;
    let mut rows = stmt
        .query(params![key])
        .map_err(|err| format!("DICT_DB_ERROR: 执行本地词典查询失败：{err}"))?;
    match rows
        .next()
        .map_err(|err| format!("DICT_DB_ERROR: 读取本地词典查询结果失败：{err}"))?
    {
        Some(row) => {
            let phonetic_uk = row
                .get::<_, String>(0)
                .map_err(|err| format!("DICT_DB_ERROR: 读取英式音标字段失败：{err}"))?;
            let phonetic_us = row
                .get::<_, String>(1)
                .map_err(|err| format!("DICT_DB_ERROR: 读取美式音标字段失败：{err}"))?;
            let translation = row
                .get::<_, String>(2)
                .map_err(|err| format!("DICT_DB_ERROR: 读取释义字段失败：{err}"))?;
            Ok(Some(WordRow {
                phonetic_uk,
                phonetic_us,
                translation,
            }))
        }
        None => Ok(None),
    }
}

/// 查询顺序：小写精确 → 大小写不敏感精确 → 词形还原候选（先精确，再大小写不敏感）。
/// 返回命中的行以及是否通过词形还原命中（`Some(lemma)`）。
fn query_with_fallback(
    conn: &Connection,
    key: &str,
) -> Result<Option<(WordRow, Option<String>)>, String> {
    if let Some(row) = query_one(conn, EXACT_SQL, key)? {
        return Ok(Some((row, None)));
    }
    if let Some(row) = query_one(conn, NOCASE_SQL, key)? {
        return Ok(Some((row, None)));
    }
    let candidates = lemma_candidates(key);
    for candidate in &candidates {
        if let Some(row) = query_one(conn, EXACT_SQL, candidate)? {
            return Ok(Some((row, Some(candidate.clone()))));
        }
    }
    for candidate in &candidates {
        if let Some(row) = query_one(conn, NOCASE_SQL, candidate)? {
            return Ok(Some((row, Some(candidate.clone()))));
        }
    }
    Ok(None)
}

fn looks_like_inflection_translation(translation: &str) -> bool {
    const MARKERS: &[&str] = &[
        "的过去式",
        "的过去分词",
        "的现在分词",
        "的复数",
        "的第三人称单数",
        "的比较级",
        "的最高级",
        "过去式",
        "过去分词",
        "复数形式",
    ];
    MARKERS.iter().any(|m| translation.contains(m))
}

fn lookup_single_with_lemma(
    conn: &Connection,
    key: &str,
) -> Result<Option<DictLookupMatch>, String> {
    let Some((row, fallback_lemma)) = query_with_fallback(conn, key)? else {
        return Ok(None);
    };
    let mut lemma = fallback_lemma;
    if lemma.is_none() && !key.contains(' ') && looks_like_inflection_translation(&row.translation)
    {
        for candidate in lemma_candidates(key) {
            if query_one(conn, EXACT_SQL, &candidate)?.is_some()
                || query_one(conn, NOCASE_SQL, &candidate)?.is_some()
            {
                lemma = Some(candidate);
                break;
            }
        }
    }
    Ok(Some(DictLookupMatch {
        entry: build_entry(key, row),
        lemma,
    }))
}

fn build_entry(word: &str, row: WordRow) -> WordEntry {
    WordEntry {
        word: word.to_string(),
        phonetic_uk: row.phonetic_uk.trim().to_string(),
        phonetic_us: row.phonetic_us.trim().to_string(),
        translation: row.translation.trim().to_string(),
        audio_local_path: None,
        uk_audio_path: None,
        us_audio_path: None,
        source: None,
    }
}

// ---------------------------------------------------------------------------
// Youdao 三级查词、本地缓存与整句翻译（Doc 09 §5.1）
// ---------------------------------------------------------------------------

const YOUDAO_HTTP_TIMEOUT_MS: u64 = 3_500;
const YOUDAO_AUDIO_TIMEOUT_MS: u64 = 3_000;

/// 规范化词或短语（保留词间单空格，支持 1~3 词短语查询与缓存）。
pub fn normalize_query_phrase(input: &str) -> String {
    let parts: Vec<String> = input
        .split_whitespace()
        .map(normalize_word)
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(" ")
}

fn format_phonetic(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if (trimmed.starts_with('/') && trimmed.ends_with('/'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        trimmed.to_string()
    } else {
        format!("/{trimmed}/")
    }
}

pub fn load_youdao_config(db: &Database) -> AppResult<YoudaoConfig> {
    db.with_read(|conn| {
        let raw = repo_settings::get_setting(conn, repo_settings::KEY_YOUDAO_CONFIG)?;
        match raw {
            Some(json) if !json.trim().is_empty() => {
                Ok(serde_json::from_str::<YoudaoConfig>(&json).unwrap_or_default())
            }
            _ => Ok(YoudaoConfig::default()),
        }
    })
}

pub fn save_youdao_config(db: &Database, config: &YoudaoConfig) -> AppResult<YoudaoConfig> {
    let clean = YoudaoConfig {
        app_key: config.app_key.trim().to_string(),
        app_secret: config.app_secret.trim().to_string(),
    };
    let serialized = serde_json::to_string(&clean).unwrap_or_else(|_| "{}".to_string());
    db.with_conn(|conn| {
        repo_settings::set_setting(conn, repo_settings::KEY_YOUDAO_CONFIG, &serialized)
    })?;
    Ok(clean)
}

fn existing_file(path: Option<String>) -> Option<String> {
    path.filter(|p| !p.trim().is_empty() && Path::new(p).is_file())
}

pub fn lookup_dict_cache(conn: &Connection, key: &str) -> AppResult<Option<WordEntry>> {
    let row = conn
        .query_row(
            "SELECT word, phonetic_uk, phonetic_us, translation, uk_audio_path, us_audio_path
               FROM dict_cache
              WHERE word = ?1",
            params![key],
            |row| {
                let uk_audio: Option<String> = row.get(4)?;
                let us_audio: Option<String> = row.get(5)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    uk_audio,
                    us_audio,
                ))
            },
        )
        .optional()?;

    Ok(row.map(
        |(word, phonetic_uk, phonetic_us, translation, uk_raw, us_raw)| {
            let uk_audio_path = existing_file(uk_raw);
            let us_audio_path = existing_file(us_raw);
            let audio_local_path = uk_audio_path.clone().or_else(|| us_audio_path.clone());
            WordEntry {
                word,
                phonetic_uk,
                phonetic_us,
                translation,
                audio_local_path,
                uk_audio_path,
                us_audio_path,
                source: Some("cache".to_string()),
            }
        },
    ))
}

pub fn upsert_dict_cache(conn: &Connection, entry: &WordEntry, now_ms: i64) -> AppResult<()> {
    let source = entry.source.as_deref().unwrap_or("youdao_web");
    conn.execute(
        "INSERT INTO dict_cache
            (word, phonetic_uk, phonetic_us, translation, uk_audio_path, us_audio_path, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(word) DO UPDATE SET
            phonetic_uk = excluded.phonetic_uk,
            phonetic_us = excluded.phonetic_us,
            translation = excluded.translation,
            uk_audio_path = COALESCE(excluded.uk_audio_path, dict_cache.uk_audio_path),
            us_audio_path = COALESCE(excluded.us_audio_path, dict_cache.us_audio_path),
            source = excluded.source,
            updated_at = excluded.updated_at",
        params![
            entry.word,
            entry.phonetic_uk,
            entry.phonetic_us,
            entry.translation,
            entry.uk_audio_path,
            entry.us_audio_path,
            source,
            now_ms
        ],
    )?;
    Ok(())
}

fn youdao_v3_truncate(q: &str) -> String {
    let chars: Vec<char> = q.chars().collect();
    if chars.len() <= 20 {
        q.to_string()
    } else {
        let head: String = chars.iter().take(10).collect();
        let tail: String = chars.iter().skip(chars.len().saturating_sub(10)).collect();
        format!("{head}{}{tail}", chars.len())
    }
}

fn youdao_v3_sign(app_key: &str, app_secret: &str, q: &str, salt: &str, curtime: &str) -> String {
    let input = youdao_v3_truncate(q);
    let mut hasher = Sha256::new();
    hasher.update(app_key.as_bytes());
    hasher.update(input.as_bytes());
    hasher.update(salt.as_bytes());
    hasher.update(curtime.as_bytes());
    hasher.update(app_secret.as_bytes());
    hex::encode(hasher.finalize())
}

fn get_dict_http_client() -> Result<reqwest::Client, String> {
    shared_client(false).map_err(|err| format!("DICT_HTTP_INIT_FAILED: {err}"))
}

fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len() * 2);
    for &byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                if let (Some(&hi), Some(&lo)) = (
                    HEX.get((byte >> 4) as usize),
                    HEX.get((byte & 0x0F) as usize),
                ) {
                    out.push(hi as char);
                    out.push(lo as char);
                }
            }
        }
    }
    out
}

fn encode_form_pairs(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

async fn request_youdao_openapi(text: &str, config: &YoudaoConfig) -> Result<Value, String> {
    let app_key = config.app_key.trim();
    let app_secret = config.app_secret.trim();
    if app_key.is_empty() || app_secret.is_empty() {
        return Err("YOUDAO_NOT_CONFIGURED".to_string());
    }
    let client = get_dict_http_client()?;
    let salt = Uuid::new_v4().simple().to_string();
    let curtime = chrono::Utc::now().timestamp().to_string();
    let sign = youdao_v3_sign(app_key, app_secret, text, &salt, &curtime);

    let body = encode_form_pairs(&[
        ("q", text),
        ("from", "en"),
        ("to", "zh-CHS"),
        ("appKey", app_key),
        ("salt", salt.as_str()),
        ("sign", sign.as_str()),
        ("signType", "v3"),
        ("curtime", curtime.as_str()),
    ]);
    let resp = client
        .post("https://openapi.youdao.com/api")
        .header(reqwest::header::USER_AGENT, "Mimir/1.6")
        .timeout(Duration::from_millis(YOUDAO_HTTP_TIMEOUT_MS))
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .await
        .map_err(|err| format!("YOUDAO_API_REQUEST_FAILED: {err}"))?;
    if !resp.status().is_success() {
        return Err(format!("YOUDAO_API_HTTP_{}", resp.status().as_u16()));
    }
    let json: Value = resp
        .json()
        .await
        .map_err(|err| format!("YOUDAO_API_PARSE_FAILED: {err}"))?;
    let error_code = json
        .get("errorCode")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if error_code != "0" {
        return Err(format!("YOUDAO_API_ERROR_{error_code}"));
    }
    Ok(json)
}

fn parse_youdao_openapi_word(word: &str, json: &Value) -> Option<WordEntry> {
    let basic = json.get("basic");
    let phonetic_uk = basic
        .and_then(|b| b.get("uk-phonetic").or_else(|| b.get("phonetic")))
        .and_then(Value::as_str)
        .map(format_phonetic)
        .unwrap_or_default();
    let phonetic_us = basic
        .and_then(|b| b.get("us-phonetic").or_else(|| b.get("phonetic")))
        .and_then(Value::as_str)
        .map(format_phonetic)
        .unwrap_or_default();
    let explains = basic
        .and_then(|b| b.get("explains"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|s| !s.is_empty());
    let fallback_tran = json
        .get("translation")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("；")
        })
        .filter(|s| !s.is_empty());

    let translation = explains.or(fallback_tran)?;
    Some(WordEntry {
        word: word.to_string(),
        phonetic_uk,
        phonetic_us,
        translation,
        audio_local_path: None,
        uk_audio_path: None,
        us_audio_path: None,
        source: Some("youdao_api".to_string()),
    })
}

async fn fetch_youdao_web_json(query: &str) -> Result<Value, String> {
    let client = get_dict_http_client()?;
    let url = format!(
        "https://dict.youdao.com/jsonapi?q={}",
        percent_encode(query)
    );
    let resp = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, "Mimir/1.6")
        .timeout(Duration::from_millis(YOUDAO_HTTP_TIMEOUT_MS))
        .send()
        .await
        .map_err(|err| format!("YOUDAO_WEB_REQUEST_FAILED: {err}"))?;
    if !resp.status().is_success() {
        return Err(format!("YOUDAO_WEB_HTTP_{}", resp.status().as_u16()));
    }
    resp.json::<Value>()
        .await
        .map_err(|err| format!("YOUDAO_WEB_PARSE_FAILED: {err}"))
}

fn parse_youdao_web_word(word: &str, json: &Value) -> Option<WordEntry> {
    let ec_word = json.pointer("/ec/word/0").and_then(Value::as_object);

    let mut phonetic_uk = String::new();
    let mut phonetic_us = String::new();
    let mut lines: Vec<String> = Vec::new();

    if let Some(obj) = ec_word {
        if let Some(uk) = obj.get("ukphone").and_then(Value::as_str) {
            phonetic_uk = format_phonetic(uk);
        }
        if let Some(us) = obj.get("usphone").and_then(Value::as_str) {
            phonetic_us = format_phonetic(us);
        }
        if let Some(trs) = obj.get("trs").and_then(Value::as_array) {
            for item in trs {
                if let Some(inner) = item.pointer("/tr/0/l/i").and_then(Value::as_array) {
                    let line = inner
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !line.is_empty() {
                        lines.push(line);
                    }
                }
            }
        }
    }

    let translation = if !lines.is_empty() {
        lines.join("\n")
    } else if let Some(fanyi) = json.pointer("/fanyi/tran").and_then(Value::as_str) {
        fanyi.trim().to_string()
    } else {
        let web_arr = json
            .pointer("/web_trans/web-translation/0/trans")
            .and_then(Value::as_array)?;
        web_arr
            .iter()
            .filter_map(|v| v.get("value").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(3)
            .collect::<Vec<_>>()
            .join("；")
    };

    if translation.is_empty() {
        return None;
    }

    Some(WordEntry {
        word: word.to_string(),
        phonetic_uk,
        phonetic_us,
        translation,
        audio_local_path: None,
        uk_audio_path: None,
        us_audio_path: None,
        source: Some("youdao_web".to_string()),
    })
}

fn youdao_audio_file_path(cache_dir: &Path, word: &str, accent_tag: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(word.as_bytes());
    let digest = hex::encode(hasher.finalize());
    cache_dir.join(format!("{}_{}.mp3", &digest[..16], accent_tag))
}

async fn download_youdao_audio(
    word: &str,
    accent_type: u8,
    accent_tag: &str,
    cache_dir: &Path,
) -> Option<String> {
    let target = youdao_audio_file_path(cache_dir, word, accent_tag);
    if target.is_file() {
        return Some(target.to_string_lossy().to_string());
    }
    let client = get_dict_http_client().ok()?;
    let url = format!(
        "https://dict.youdao.com/dictvoice?audio={}&type={accent_type}",
        percent_encode(word)
    );
    let resp = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, "Mimir/1.6")
        .timeout(Duration::from_millis(YOUDAO_AUDIO_TIMEOUT_MS))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let is_html = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("text/html"))
        .unwrap_or(false);
    if is_html {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() < 256 {
        return None;
    }
    if tokio::fs::create_dir_all(cache_dir).await.is_err() {
        return None;
    }
    if tokio::fs::write(&target, &bytes).await.is_err() {
        return None;
    }
    Some(target.to_string_lossy().to_string())
}

async fn fetch_youdao_word(
    word: &str,
    config: &YoudaoConfig,
    cache_dir: &Path,
) -> Result<WordEntry, String> {
    // Tier 1: Official Youdao OpenAPI (when AppKey/AppSecret configured)
    let mut entry = if !config.app_key.trim().is_empty() && !config.app_secret.trim().is_empty() {
        match request_youdao_openapi(word, config).await {
            Ok(json) => parse_youdao_openapi_word(word, &json),
            Err(err) => {
                log::warn!("有道官方 API 查词失败（word={word}），尝试轻量接口：{err}");
                None
            }
        }
    } else {
        None
    };

    // Tier 2: Zero-config Youdao lightweight JSON dict
    if entry.is_none() {
        let json = fetch_youdao_web_json(word).await?;
        entry = parse_youdao_web_word(word, &json);
    }

    let mut entry = entry.ok_or_else(|| format!("YOUDAO_EMPTY_RESULT: 未查到 `{word}`"))?;

    // Download UK (type=1) and US (type=2) pronunciation audio in parallel & cache locally
    let (uk_path, us_path) = tokio::join!(
        download_youdao_audio(word, 1, "uk", cache_dir),
        download_youdao_audio(word, 2, "us", cache_dir),
    );
    entry.uk_audio_path = uk_path;
    entry.us_audio_path = us_path;
    entry.audio_local_path = entry
        .uk_audio_path
        .clone()
        .or_else(|| entry.us_audio_path.clone());
    Ok(entry)
}

// ---------------------------------------------------------------------------
// 查询规范化与安全词形还原（纯函数，无 DB 依赖）
// ---------------------------------------------------------------------------

/// 规范化查询词：trim → 小写 → 弯撇号/弯引号转 ASCII → 去外层标点。
///
/// - 保留词内撇号与连字符：`don’t → don't`、`e-mail → e-mail`、`mother-in-law`；
/// - 去外层标点：`“Accommodation,” → accommodation`、`(students') → students`；
/// - 保留 `C++` / `C#` 末尾的 `+` / `#`。
pub fn normalize_word(input: &str) -> String {
    let mut lowered = String::with_capacity(input.len());
    for ch in input.trim().chars() {
        let mapped = match ch {
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{02BC}' | '\u{FF07}' | '\u{2032}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{2033}' | '\u{FF02}' => '"',
            other => other,
        };
        for lower in mapped.to_lowercase() {
            lowered.push(lower);
        }
    }

    let chars: Vec<char> = lowered.chars().collect();
    let mut start = 0usize;
    let mut end = chars.len();
    // 左侧：去掉所有前导非字母数字字符（引号、括号、撇号、连字符等）。
    while start < end && chars.get(start).is_some_and(|c| !c.is_alphanumeric()) {
        start += 1;
    }
    // 右侧：去掉尾部标点，但保留 C++ / C# 这类词尾符号。
    while end > start
        && chars
            .get(end - 1)
            .is_some_and(|c| !(c.is_alphanumeric() || *c == '+' || *c == '#'))
    {
        end -= 1;
    }
    chars.get(start..end).unwrap_or(&[]).iter().collect()
}

/// 不规则动词变化 → 原形（精确映射，仅在精确查询未命中时使用）。
fn irregular_verb_base(word: &str) -> Option<&'static str> {
    let base = match word {
        "am" | "is" | "are" | "was" | "were" | "been" => "be",
        "has" | "had" => "have",
        "does" | "did" | "done" => "do",
        "went" | "gone" => "go",
        "said" => "say",
        "made" => "make",
        "took" | "taken" => "take",
        "came" => "come",
        "saw" | "seen" => "see",
        "knew" | "known" => "know",
        "got" | "gotten" => "get",
        "gave" | "given" => "give",
        "found" => "find",
        "thought" => "think",
        "told" => "tell",
        "became" => "become",
        "left" => "leave",
        "felt" => "feel",
        "brought" => "bring",
        "began" | "begun" => "begin",
        "kept" => "keep",
        "held" => "hold",
        "wrote" | "written" => "write",
        "stood" => "stand",
        "heard" => "hear",
        "meant" => "mean",
        "met" => "meet",
        "ran" => "run",
        "paid" => "pay",
        "sat" => "sit",
        "spoke" | "spoken" => "speak",
        "led" => "lead",
        "grew" | "grown" => "grow",
        "lost" => "lose",
        "fell" | "fallen" => "fall",
        "sent" => "send",
        "built" => "build",
        "understood" => "understand",
        "drew" | "drawn" => "draw",
        "broke" | "broken" => "break",
        "spent" => "spend",
        "rose" | "risen" => "rise",
        "drove" | "driven" => "drive",
        "bought" => "buy",
        "wore" | "worn" => "wear",
        "chose" | "chosen" => "choose",
        "sought" => "seek",
        "threw" | "thrown" => "throw",
        "caught" => "catch",
        "dealt" => "deal",
        "won" => "win",
        "forgot" | "forgotten" => "forget",
        "sold" => "sell",
        "fought" => "fight",
        "taught" => "teach",
        "ate" | "eaten" => "eat",
        "drank" | "drunk" => "drink",
        "sang" | "sung" => "sing",
        "swam" | "swum" => "swim",
        "rang" | "rung" => "ring",
        "flew" | "flown" => "fly",
        "slept" => "sleep",
        "woke" | "woken" => "wake",
        "hid" | "hidden" => "hide",
        "rode" | "ridden" => "ride",
        "blew" | "blown" => "blow",
        "shook" | "shaken" => "shake",
        "stole" | "stolen" => "steal",
        "froze" | "frozen" => "freeze",
        "fed" => "feed",
        "fled" => "flee",
        _ => return None,
    };
    Some(base)
}

/// 不规则复数 / 比较级 → 原形（精确映射，放在规则还原之后作为兜底）。
fn irregular_noun_or_comparative_base(word: &str) -> Option<&'static str> {
    let base = match word {
        "children" => "child",
        "men" => "man",
        "women" => "woman",
        "feet" => "foot",
        "teeth" => "tooth",
        "mice" => "mouse",
        "geese" => "goose",
        "oxen" => "ox",
        "people" => "person",
        "wolves" => "wolf",
        "knives" => "knife",
        "wives" => "wife",
        "halves" => "half",
        "shelves" => "shelf",
        "thieves" => "thief",
        "loaves" => "loaf",
        "calves" => "calf",
        "scarves" => "scarf",
        "better" | "best" => "good",
        "worse" | "worst" => "bad",
        _ => return None,
    };
    Some(base)
}

fn push_candidate(out: &mut Vec<String>, source: &str, candidate: impl Into<String>) {
    let candidate = candidate.into();
    if candidate.is_empty() || candidate == source {
        return;
    }
    if !out.contains(&candidate) {
        out.push(candidate);
    }
}

fn is_single_consonant(ch: char) -> bool {
    ch.is_ascii_lowercase() && !matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

fn ends_with_consonant(stem: &str) -> bool {
    stem.chars()
        .last()
        .map(is_single_consonant)
        .unwrap_or(false)
}

/// `-ed` / `-ing` 双写辅音去重：`stopp → stop`、`runn → run`、`travell → travel`。
/// 仅处理常见双写辅音，且调用方总是先尝试未去重的原词干（如 `add → add` 优先于 `ad`）。
fn dedupe_double_consonant(stem: &str) -> Option<String> {
    let mut chars: Vec<char> = stem.chars().collect();
    if chars.len() < 3 {
        return None;
    }
    let last = *chars.last()?;
    let previous = *chars.get(chars.len() - 2)?;
    if last != previous {
        return None;
    }
    // s/f/z 双写去重容易得到无意义或误命中词（pas/staf），交给原词干兜底。
    if !matches!(
        last,
        'b' | 'c' | 'd' | 'g' | 'k' | 'l' | 'm' | 'n' | 'p' | 'r' | 't' | 'v'
    ) {
        return None;
    }
    chars.pop();
    Some(chars.into_iter().collect())
}

/// 生成安全的词形还原候选（按可信度排序，去重，不含原词）。
///
/// 覆盖：所有格 `'s`、规则复数 `-s/-ies/-es`、过去式 `-ed/-ied`、现在分词 `-ing`
/// （含去 `e`、双写辅音、`y → ie`）、常见不规则动词与不规则复数 / 比较级。
/// 仅返回候选字符串，是否命中由调用方按顺序查库决定；不做任何可能 panic 的字符串切片。
pub fn lemma_candidates(normalized: &str) -> Vec<String> {
    let w = normalized;
    let mut out: Vec<String> = Vec::new();

    // 1) 所有格：student's → student；it's → it；students' 已在规范化阶段去掉尾部撇号。
    if let Some(stem) = w.strip_suffix("'s") {
        if stem.chars().count() >= 2 {
            push_candidate(&mut out, w, stem);
        }
    }

    // 2) 不规则动词（先于规则，避免 does → doe 之类误拆）。
    if let Some(base) = irregular_verb_base(w) {
        push_candidate(&mut out, w, base);
    }

    // 3) 规则复数：先 -s，再 -ies → -y，再 -es（去掉 e 的复数如 uses → use 由 -s 优先命中）。
    if let Some(stem) = w.strip_suffix('s') {
        if !w.ends_with("ss") && stem.chars().count() >= 3 {
            push_candidate(&mut out, w, stem);
        }
    }
    if let Some(stem) = w.strip_suffix("ies") {
        if stem.chars().count() >= 2 {
            push_candidate(&mut out, w, format!("{stem}y"));
        }
    }
    if let Some(stem) = w.strip_suffix("es") {
        if stem.chars().count() >= 2 {
            push_candidate(&mut out, w, stem);
        }
    }

    // 4) 规则过去式：studied → study；walked → walk；liked → like；stopped → stop。
    if let Some(stem) = w.strip_suffix("ied") {
        if stem.chars().count() >= 2 {
            push_candidate(&mut out, w, format!("{stem}y"));
        }
    }
    if let Some(stem) = w.strip_suffix("ed") {
        if stem.chars().count() >= 2 {
            push_stem_with_optional_e(&mut out, w, stem);
            if let Some(single) = dedupe_double_consonant(stem) {
                push_candidate(&mut out, w, single);
            }
        }
    }

    // 5) 规则现在分词：making → make；walking → walk；running → run；lying → lie；studying → study。
    if let Some(stem) = w.strip_suffix("ing") {
        if stem.chars().count() >= 2 {
            if let Some(base) = stem.strip_suffix('y') {
                push_candidate(&mut out, w, format!("{base}ie"));
                push_candidate(&mut out, w, stem);
            } else {
                push_stem_with_optional_e(&mut out, w, stem);
            }
            if let Some(single) = dedupe_double_consonant(stem) {
                push_candidate(&mut out, w, single);
            }
        }
    }

    // 6) 不规则复数与比较级：children → child；wolves → wolf；better → good。
    if let Some(base) = irregular_noun_or_comparative_base(w) {
        push_candidate(&mut out, w, base);
    }

    out
}

fn push_stem_with_optional_e(out: &mut Vec<String>, original: &str, stem: &str) {
    if ends_with_consonant(stem) {
        // 如 liked → like / making → make 优先于 lik / mak；walked → walk。
        push_candidate(out, original, format!("{stem}e"));
        push_candidate(out, original, stem);
    } else {
        push_candidate(out, original, stem);
        push_candidate(out, original, format!("{stem}e"));
    }
}
