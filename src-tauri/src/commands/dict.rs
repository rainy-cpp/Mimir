//! Dictionary lookup (local cache + ECDICT first, Youdao online fallback only on
//! local miss) and sentence translation IPC commands.

use std::time::Duration;

use tauri::State;

use crate::clock::now_ms;
use crate::db::repo_voice::find_default_profile;
use crate::error::IntoCommandResult;
use crate::models::YoudaoConfig;
use crate::services::dict_service::{
    load_youdao_config, save_youdao_config as persist_youdao_config, WordEntry,
};
use crate::state::AppState;

/// Look up a word or short phrase using the 3-tier pipeline:
/// 0. Local SQLite `dict_cache` (instant hit)
/// 1-2. Youdao official API (if configured) or zero-config lightweight dict + cached UK/US MP3
/// 3. Bundled offline ECDICT-lite database (plus optional default TTS pronunciation fallback)
#[tauri::command]
pub async fn lookup_word(state: State<'_, AppState>, word: String) -> Result<WordEntry, String> {
    crate::features::mock::service::ensure_assistance_allowed(&state.db, "划词查词").cmd()?;
    let started_at = std::time::Instant::now();
    let mut entry = state
        .dict
        .lookup_tiered(&state.db, &state.tts_cache_dir, &word, now_ms())
        .await?;

    // If neither UK nor US audio was cached (e.g. offline ECDICT fallback), try default TTS
    if entry.audio_local_path.is_none()
        && entry.uk_audio_path.is_none()
        && entry.us_audio_path.is_none()
    {
        let profile = state.db.with_read(find_default_profile).ok().flatten();
        if let Some(profile) = profile {
            match tokio::time::timeout(
                Duration::from_millis(3_500),
                state
                    .dict
                    .lookup_with_audio(&entry.word, &state.tts, &profile, 1.0),
            )
            .await
            {
                Ok(Ok(mut enriched)) => {
                    if enriched.audio_local_path.is_some() {
                        entry.audio_local_path = enriched.audio_local_path.take();
                    }
                }
                Ok(Err(err)) => {
                    log::warn!("lookup_word 发音准备失败，返回离线词条：{err}");
                }
                Err(_) => {
                    log::warn!("lookup_word 发音准备超时，返回离线词条");
                }
            }
        }
    }
    let duration_ms = started_at.elapsed().as_millis().min(i64::MAX as u128) as i64;
    let payload = serde_json::json!({
        "source": entry.source.as_deref(),
        "queryLength": word.trim().chars().count(),
    })
    .to_string();
    if let Err(err) = crate::features::ai_coach::service::record_telemetry_event(
        &state.db,
        "word_lookup",
        "dict",
        &entry.word,
        Some(&payload),
        duration_ms,
        None,
        now_ms(),
    ) {
        log::warn!("记录 word_lookup 遥测失败（不影响查词结果）：{err}");
    }
    Ok(entry)
}

#[tauri::command]
pub fn get_youdao_config(state: State<'_, AppState>) -> Result<YoudaoConfig, String> {
    load_youdao_config(&state.db).cmd()
}

#[tauri::command]
pub fn save_youdao_config(
    state: State<'_, AppState>,
    config: YoudaoConfig,
) -> Result<YoudaoConfig, String> {
    persist_youdao_config(&state.db, &config).cmd()
}
