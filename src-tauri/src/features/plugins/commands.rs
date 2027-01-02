//! Local DIY plugin IPC commands.

use std::path::PathBuf;
use std::time::Duration;

use tauri::State;

use crate::error::IntoCommandResult;
use crate::infra::combinators::run_blocking_timeout;
use crate::state::AppState;

use super::service::{
    create_starter_plugin, ensure_plugins_dir, install_plugin_from_folder, list_plugins,
    set_plugin_enabled, uninstall_plugin, InstalledPlugin,
};

#[tauri::command]
pub fn get_plugins_dir(state: State<'_, AppState>) -> Result<String, String> {
    ensure_plugins_dir(&state.plugins_dir()).cmd()
}

#[tauri::command]
pub fn list_installed_plugins(state: State<'_, AppState>) -> Result<Vec<InstalledPlugin>, String> {
    list_plugins(&state.db, &state.plugins_dir()).cmd()
}

#[tauri::command]
pub async fn install_plugin_folder(
    state: State<'_, AppState>,
    folder_path: String,
) -> Result<InstalledPlugin, String> {
    let db = state.db.clone();
    let plugins_dir = state.plugins_dir();
    let src = PathBuf::from(folder_path);
    run_blocking_timeout(
        Duration::from_secs(30),
        "install_plugin_folder",
        move || install_plugin_from_folder(&db, &plugins_dir, &src),
    )
    .await
    .cmd()
}

#[tauri::command]
pub fn toggle_plugin(
    state: State<'_, AppState>,
    plugin_id: String,
    enabled: bool,
) -> Result<InstalledPlugin, String> {
    set_plugin_enabled(&state.db, &state.plugins_dir(), &plugin_id, enabled).cmd()
}

#[tauri::command]
pub fn uninstall_plugin_cmd(state: State<'_, AppState>, plugin_id: String) -> Result<bool, String> {
    uninstall_plugin(&state.db, &state.plugins_dir(), &plugin_id).cmd()
}

#[tauri::command]
pub fn create_sample_plugin(state: State<'_, AppState>) -> Result<InstalledPlugin, String> {
    create_starter_plugin(&state.db, &state.plugins_dir()).cmd()
}
