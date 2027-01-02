//! Pluggable TTS voice-profile and synthesis IPC commands.

use tauri::State;

use crate::clock::now_ms;
use crate::db::repo_voice::{
    delete_profile, find_default_profile, get_profile, list_profiles, upsert_profile,
};
use crate::error::{AppError, IntoCommandResult};
use crate::models::{SynthesizeResult, VoiceProfile};
use crate::services::tts::TtsManager;
use crate::state::AppState;

fn validate_voice_profile(profile: &VoiceProfile) -> Result<(), String> {
    let id = profile.id.trim();
    if id.is_empty() {
        return Err("VALIDATION_ERROR: 音色 ID 不能为空".to_string());
    }
    if id.len() > 80
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        return Err("VALIDATION_ERROR: 音色 ID 只能包含字母、数字、连字符、下划线或点".to_string());
    }
    if profile.id != id {
        return Err("VALIDATION_ERROR: 音色 ID 不能包含首尾空白".to_string());
    }
    TtsManager::validate_profile(profile)
}

#[tauri::command]
pub fn list_voice_profiles(state: State<'_, AppState>) -> Result<Vec<VoiceProfile>, String> {
    state.db.with_read(list_profiles).cmd()
}

#[tauri::command]
pub fn save_voice_profile(
    state: State<'_, AppState>,
    profile: VoiceProfile,
) -> Result<String, String> {
    validate_voice_profile(&profile)?;
    let now = now_ms();
    state
        .db
        .with_conn(|conn| upsert_profile(conn, &profile, now))
        .cmd()?;
    Ok(profile.id)
}

#[tauri::command]
pub fn delete_voice_profile(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let deleted = state.db.with_conn(|conn| delete_profile(conn, &id)).cmd()?;
    if !deleted {
        return Err(format!("NOT_FOUND: 音色 `{id}` 不存在"));
    }
    Ok(())
}

#[tauri::command]
pub async fn synthesize_speech(
    state: State<'_, AppState>,
    text: String,
    profile_id: Option<String>,
    speed: f32,
) -> Result<SynthesizeResult, String> {
    let profile = state
        .db
        .with_read(|conn| match profile_id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => get_profile(conn, id),
            _ => find_default_profile(conn),
        })
        .cmd()?;
    let Some(profile) = profile else {
        return Err(match profile_id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => format!("NOT_FOUND: 音色 `{id}` 不存在"),
            _ => {
                "TTS_NO_PROFILE: 还没有可用音色，请先在「语音音色」中新增或恢复默认音色".to_string()
            }
        });
    };
    state
        .tts
        .synthesize(&text, &profile, speed)
        .await
        .map_err(AppError::Message)
        .map_err(AppError::into_user_message)
}

#[tauri::command]
pub async fn synthesize_random_accent(
    state: State<'_, AppState>,
    text: String,
    speed: f32,
) -> Result<SynthesizeResult, String> {
    let profiles = state.db.with_conn(list_profiles).cmd()?;
    if profiles.is_empty() {
        return Err("TTS_NO_PROFILE: 还没有可用音色，随机口音盲听需要至少一个音色".to_string());
    }
    state
        .tts
        .synthesize_random_accent(&text, &profiles, speed)
        .await
        .map_err(AppError::Message)
        .map_err(AppError::into_user_message)
}
