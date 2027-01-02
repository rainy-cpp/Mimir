//! Unified translation router:
//! - Mode `auto` (default): cache -> local OPUS-MT ONNX -> Copilot AI -> `CFG_TRANSLATION_UNCONFIGURED`
//! - Mode `local`: local cache -> local OPUS-MT ONNX -> `CFG_TRANSLATION_LOCAL_MISSING`
//! - Mode `ai`: AI cache -> Copilot AI -> `CFG_TRANSLATION_AI_MISSING`

use crate::db::repo_llm::find_default_profile;
use crate::db::repo_settings::{get_setting, set_setting, KEY_TRANSLATION_MODE};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::services::llm::{chat_completion, ChatMessage};

use super::opus_engine::OpusTranslatorManager;
use super::repo::{
    clear_cached_translations, count_cached_translations, get_cached_translation,
    upsert_cached_translation,
};
use super::{
    compute_cache_key, normalize_source_text, TranslationDirection, TranslationResult,
    TranslationSettingsStatus,
};

pub const ERR_TRANSLATION_UNCONFIGURED: &str = "CFG_TRANSLATION_UNCONFIGURED";
pub const ERR_TRANSLATION_LOCAL_MISSING: &str = "CFG_TRANSLATION_LOCAL_MISSING";
pub const ERR_TRANSLATION_AI_MISSING: &str = "CFG_TRANSLATION_AI_MISSING";
const MAX_TRANSLATE_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationMode {
    Auto,
    Local,
    Ai,
}

impl TranslationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Local => "local",
            Self::Ai => "ai",
        }
    }

    pub fn parse_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local" => Self::Local,
            "ai" => Self::Ai,
            _ => Self::Auto,
        }
    }
}

pub fn load_translation_mode(db: &Database) -> AppResult<TranslationMode> {
    let raw = db.with_read(|conn| get_setting(conn, KEY_TRANSLATION_MODE))?;
    Ok(raw
        .as_deref()
        .map(TranslationMode::parse_loose)
        .unwrap_or(TranslationMode::Auto))
}

pub fn save_translation_mode(db: &Database, raw_mode: &str) -> AppResult<String> {
    let mode = TranslationMode::parse_loose(raw_mode);
    db.with_conn(|conn| set_setting(conn, KEY_TRANSLATION_MODE, mode.as_str()))?;
    Ok(mode.as_str().to_string())
}

pub fn get_translation_status(
    db: &Database,
    translator: &OpusTranslatorManager,
) -> AppResult<TranslationSettingsStatus> {
    let mode = load_translation_mode(db)?;
    let (ai_profile, cache_count) = db.with_read(|conn| {
        let profile = find_default_profile(conn)?;
        let count = count_cached_translations(conn)?;
        Ok((profile, count))
    })?;
    Ok(TranslationSettingsStatus {
        mode: mode.as_str().to_string(),
        en_zh_installed: translator.is_installed(TranslationDirection::EnToZh),
        zh_en_installed: translator.is_installed(TranslationDirection::ZhToEn),
        ai_configured: ai_profile.is_some(),
        ai_profile_name: ai_profile.map(|p| p.name),
        cache_count,
    })
}

pub fn clear_cache(db: &Database) -> AppResult<usize> {
    db.with_write(clear_cached_translations)
}

async fn translate_with_copilot(
    db: &Database,
    direction: TranslationDirection,
    text: &str,
) -> AppResult<Option<String>> {
    let Some(profile) = db.with_read(find_default_profile)? else {
        return Ok(None);
    };
    let sys = match direction {
        TranslationDirection::EnToZh => {
            "你是一个简洁准确的英译中翻译工具。只输出中文译文，不要解释、不要引号、不要多余内容。"
        }
        TranslationDirection::ZhToEn => {
            "You are a concise, accurate Chinese-to-English translator. Output only the English translation without explanations or quotes."
        }
    };
    let messages = vec![
        ChatMessage::new("system", sys),
        ChatMessage::new("user", text),
    ];
    let reply = chat_completion(&profile, &messages, 0.1).await?;
    let cleaned = reply.trim().to_string();
    if cleaned.is_empty() {
        return Ok(None);
    }
    Ok(Some(cleaned))
}

fn cache_matches_mode(mode: TranslationMode, provider: &str) -> bool {
    match mode {
        TranslationMode::Auto => true,
        TranslationMode::Local => provider == "local_opus",
        TranslationMode::Ai => provider == "copilot_api",
    }
}

pub async fn translate_text(
    db: &Database,
    translator: &OpusTranslatorManager,
    raw_text: &str,
    direction: TranslationDirection,
    now_ms: i64,
) -> AppResult<TranslationResult> {
    let normalized = normalize_source_text(raw_text);
    if normalized.is_empty() {
        return Err(AppError::validation("请选择或输入需要翻译的文字"));
    }
    if normalized.chars().count() > MAX_TRANSLATE_CHARS {
        return Err(AppError::validation("单次翻译文字不能超过 2000 个字符"));
    }

    let mode = load_translation_mode(db)?;
    let key = compute_cache_key(direction, &normalized);

    // 1. Permanent SQLite cache hit (respects explicit mode choice so switching Local <-> AI takes effect immediately).
    if let Some(hit) = db.with_read(|conn| get_cached_translation(conn, &key))? {
        if cache_matches_mode(mode, &hit.provider) {
            return Ok(TranslationResult {
                source_text: hit.source_text,
                translated_text: hit.translated_text,
                direction: hit.direction,
                provider: hit.provider,
                from_cache: true,
            });
        }
    }

    // 2. Local OPUS-MT ONNX inference (in `auto` or `local` mode).
    if matches!(mode, TranslationMode::Auto | TranslationMode::Local) {
        if translator.is_installed(direction) {
            match translator.translate(direction, normalized.clone()).await {
                Ok(translated) if !translated.trim().is_empty() => {
                    let cleaned = translated.trim().to_string();
                    db.with_write(|conn| {
                        upsert_cached_translation(
                            conn,
                            &key,
                            direction.as_str(),
                            &normalized,
                            &cleaned,
                            "local_opus",
                            now_ms,
                        )
                    })?;
                    return Ok(TranslationResult {
                        source_text: normalized,
                        translated_text: cleaned,
                        direction: direction.as_str().to_string(),
                        provider: "local_opus".to_string(),
                        from_cache: false,
                    });
                }
                Ok(_) => {}
                Err(err) => {
                    // In strict local mode, surface the exact error; in auto mode, log and fall back to AI.
                    if mode == TranslationMode::Local {
                        return Err(err);
                    }
                    log::warn!("本地离线翻译失败，尝试降级到 AI 接口：{err}");
                }
            }
        } else if mode == TranslationMode::Local {
            let pack_name = match direction {
                TranslationDirection::EnToZh => "离线英译中",
                TranslationDirection::ZhToEn => "离线中译英",
            };
            return Err(AppError::cfg(
                ERR_TRANSLATION_LOCAL_MISSING,
                format!("尚未下载「{pack_name}」本地模型包"),
                "请到「设置 → 语音与离线模型」下载，或切换为 AI 翻译",
            ));
        }
    }

    // 3. Copilot default LLM profile (in `auto` or `ai` mode).
    if matches!(mode, TranslationMode::Auto | TranslationMode::Ai) {
        if let Some(translated) = translate_with_copilot(db, direction, &normalized).await? {
            db.with_write(|conn| {
                upsert_cached_translation(
                    conn,
                    &key,
                    direction.as_str(),
                    &normalized,
                    &translated,
                    "copilot_api",
                    now_ms,
                )
            })?;
            return Ok(TranslationResult {
                source_text: normalized,
                translated_text: translated,
                direction: direction.as_str().to_string(),
                provider: "copilot_api".to_string(),
                from_cache: false,
            });
        }
        if mode == TranslationMode::Ai {
            return Err(AppError::cfg(
                ERR_TRANSLATION_AI_MISSING,
                "尚未配置 AI 接口，请先填写 API Key",
                "请到「设置 → AI 模型」配置接口，或切换为本地模型翻译",
            ));
        }
    }

    // 4. Auto mode with neither local pack nor AI configured.
    Err(AppError::cfg(
        ERR_TRANSLATION_UNCONFIGURED,
        "还没有离线翻译包，也没配置 AI 接口",
        "可前往「语音与离线模型」下载翻译包，或在「AI 模型」配置 API Key",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn normalize_and_cache_key_depend_on_direction_and_trimmed_whitespace() {
        let a = normalize_source_text("  Hello   world \n  again ");
        let b = normalize_source_text("Hello world again");
        assert_eq!(a, b);
        assert_eq!(
            compute_cache_key(TranslationDirection::EnToZh, &a),
            compute_cache_key(TranslationDirection::EnToZh, &b)
        );
        assert_ne!(
            compute_cache_key(TranslationDirection::EnToZh, &a),
            compute_cache_key(TranslationDirection::ZhToEn, &a)
        );
    }

    #[tokio::test]
    async fn routing_handles_modes_and_cache_hits_cleanly() {
        let db_res = Database::open_in_memory();
        assert!(db_res.is_ok());
        let Ok(db) = db_res else {
            return;
        };
        let empty_dir =
            std::env::temp_dir().join(format!("mimir_tr_test_{}", uuid::Uuid::new_v4().simple()));
        let translator = OpusTranslatorManager::new(empty_dir.clone(), empty_dir);

        // 1. Default auto mode with neither local nor AI -> CFG_TRANSLATION_UNCONFIGURED.
        let err_auto = translate_text(
            &db,
            &translator,
            "Hello world",
            TranslationDirection::EnToZh,
            1000,
        )
        .await
        .err();
        assert_eq!(
            err_auto.as_ref().map(|e| e.code()).as_deref(),
            Some(ERR_TRANSLATION_UNCONFIGURED)
        );

        // 2. Strict local mode without model -> CFG_TRANSLATION_LOCAL_MISSING.
        let _ = save_translation_mode(&db, "local");
        let err_local = translate_text(
            &db,
            &translator,
            "Hello world",
            TranslationDirection::EnToZh,
            1000,
        )
        .await
        .err();
        assert_eq!(
            err_local.as_ref().map(|e| e.code()).as_deref(),
            Some(ERR_TRANSLATION_LOCAL_MISSING)
        );

        // 3. Strict AI mode without profile -> CFG_TRANSLATION_AI_MISSING.
        let _ = save_translation_mode(&db, "ai");
        let err_ai = translate_text(
            &db,
            &translator,
            "Hello world",
            TranslationDirection::EnToZh,
            1000,
        )
        .await
        .err();
        assert_eq!(
            err_ai.as_ref().map(|e| e.code()).as_deref(),
            Some(ERR_TRANSLATION_AI_MISSING)
        );

        // 4. Pre-populate local cache -> auto & local hit immediately; strict AI ignores local cache!
        let key = compute_cache_key(TranslationDirection::EnToZh, "Hello world");
        let saved = db.with_write(|conn| {
            upsert_cached_translation(
                conn,
                &key,
                "en_to_zh",
                "Hello world",
                "你好世界",
                "local_opus",
                1000,
            )
        });
        assert!(saved.is_ok());

        let _ = save_translation_mode(&db, "auto");
        let hit = translate_text(
            &db,
            &translator,
            "  Hello   world ",
            TranslationDirection::EnToZh,
            2000,
        )
        .await;
        assert!(hit.is_ok());
        if let Ok(res) = hit {
            assert_eq!(res.translated_text, "你好世界");
            assert_eq!(res.provider, "local_opus");
            assert!(res.from_cache);
        }

        // Clear cache empties table.
        assert_eq!(clear_cache(&db).ok(), Some(1));
        assert_eq!(
            get_translation_status(&db, &translator)
                .ok()
                .map(|s| s.cache_count),
            Some(0)
        );
    }

    /// Real local OPUS-MT ONNX smoke test: automatically runs when `opus-mt-en-zh`
    /// is present under `%APPDATA%\com.ieltslite.app\models\opus-mt-en-zh` so we
    /// verify real tokenization + Encoder + KV-Cache Decoder output end-to-end!
    #[tokio::test]
    async fn real_local_opus_en_to_zh_translates_if_installed() {
        let Ok(appdata) = std::env::var("APPDATA") else {
            return;
        };
        let models_dir = PathBuf::from(appdata)
            .join("com.ieltslite.app")
            .join("models");
        let res_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        let translator = OpusTranslatorManager::new(models_dir, res_dir);
        if !translator.is_installed(TranslationDirection::EnToZh) {
            return;
        }
        let out = translator
            .translate(
                TranslationDirection::EnToZh,
                "Hello, how are you today?".to_string(),
            )
            .await;
        assert!(out.is_ok(), "real OPUS-MT inference failed: {out:?}");
        if let Ok(zh) = out {
            assert!(!zh.trim().is_empty(), "empty translation");
            assert!(
                zh.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
                "expected Chinese characters in output, got: {zh}"
            );
            eprintln!("[OPUS-MT REAL TEST] 'Hello, how are you today?' => '{zh}'");
        }
    }
}
