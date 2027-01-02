//! Local plugin discovery, validation, installation, toggle and uninstall service.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::repo_settings::{get_setting, set_setting};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::infra::combinators::{atomic_write, stream_copy_and_hash};

pub const KEY_PLUGINS_ENABLED: &str = "plugins_enabled_map_json";
const MAX_PLUGIN_ASSET_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub styles: Option<String>,
    #[serde(default)]
    pub main: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub enabled: bool,
    pub has_css: bool,
    pub has_script: bool,
    pub css_content: Option<String>,
    pub script_content: Option<String>,
    pub dir_path: String,
}

fn validate_plugin_id(raw: &str) -> AppResult<String> {
    let id = raw.trim();
    if id.is_empty() || id.len() > 64 {
        return Err(AppError::validation(
            "插件 id 不能为空且长度不能超过 64 个字符",
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::validation(
            "插件 id 只能包含英文字母、数字、连字符 `-` 或下划线 `_`",
        ));
    }
    Ok(id.to_string())
}

fn safe_plugin_rel_path(dir: &Path, rel: &str) -> AppResult<PathBuf> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.contains("..") {
        return Err(AppError::asset(
            "ASSET_PLUGIN_INVALID",
            format!("插件资源路径非法：`{trimmed}`"),
            "styles/main 必须为插件目录内的相对路径且不能包含 `..`",
        ));
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute() {
        return Err(AppError::asset(
            "ASSET_PLUGIN_INVALID",
            format!("插件资源路径不能是绝对路径：`{trimmed}`"),
            "请使用相对路径，如 `styles.css` 或 `main.js`",
        ));
    }
    Ok(dir.join(rel_path))
}

fn read_text_bounded(path: &Path) -> AppResult<String> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(AppError::asset(
            "ASSET_PLUGIN_INVALID",
            format!("插件文件不存在：{}", path.display()),
            "请确认 manifest.json 引用的文件在插件目录内",
        ));
    }
    if meta.len() > MAX_PLUGIN_ASSET_BYTES {
        return Err(AppError::asset(
            "ASSET_PLUGIN_INVALID",
            format!("插件文件过大（超过 1 MB）：{}", path.display()),
            "单个插件样式或脚本文件不得超过 1 MB",
        ));
    }
    Ok(fs::read_to_string(path)?)
}

fn load_enabled_map(db: &Database) -> AppResult<BTreeMap<String, bool>> {
    let raw = db.with_read(|conn| get_setting(conn, KEY_PLUGINS_ENABLED))?;
    Ok(raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<BTreeMap<String, bool>>(s).ok())
        .unwrap_or_default())
}

fn save_enabled_map(db: &Database, map: &BTreeMap<String, bool>) -> AppResult<()> {
    let serialized = serde_json::to_string(map)?;
    db.with_write(|conn| set_setting(conn, KEY_PLUGINS_ENABLED, &serialized))
}

fn parse_manifest_from_dir(dir: &Path) -> AppResult<PluginManifest> {
    let manifest_path = dir.join("manifest.json");
    let raw = read_text_bounded(&manifest_path).map_err(|_| {
        AppError::asset(
            "ASSET_PLUGIN_INVALID",
            format!("插件目录缺少 manifest.json：{}", dir.display()),
            "请在插件根目录创建包含 id、name、version 的 manifest.json",
        )
    })?;
    let mut manifest: PluginManifest = serde_json::from_str(&raw).map_err(|err| {
        AppError::asset(
            "ASSET_PLUGIN_INVALID",
            format!("manifest.json 解析失败：{err}"),
            "请检查 JSON 格式及必填字段 id / name / version",
        )
    })?;
    manifest.id = validate_plugin_id(&manifest.id)?;
    manifest.name = manifest.name.trim().to_string();
    manifest.version = manifest.version.trim().to_string();
    if manifest.name.is_empty() || manifest.version.is_empty() {
        return Err(AppError::asset(
            "ASSET_PLUGIN_INVALID",
            "manifest.json 的 name 和 version 不能为空",
            "请补全插件名称与版本号后重试",
        ));
    }
    Ok(manifest)
}

fn resolve_plugin_entry<'a>(
    dir: &Path,
    configured: Option<&'a str>,
    default_file: &'a str,
) -> Option<&'a str> {
    configured
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if dir.join(default_file).is_file() {
                Some(default_file)
            } else {
                None
            }
        })
}

fn read_optional_asset(dir: &Path, rel: Option<&str>) -> AppResult<Option<String>> {
    let Some(rel) = rel else {
        return Ok(None);
    };
    let path = safe_plugin_rel_path(dir, rel)?;
    if path.is_file() {
        Ok(Some(read_text_bounded(&path)?))
    } else {
        Ok(None)
    }
}

fn copy_optional_asset(src_dir: &Path, target_dir: &Path, rel: Option<&str>) -> AppResult<()> {
    let Some(rel) = rel else {
        return Ok(());
    };
    let src = safe_plugin_rel_path(src_dir, rel)?;
    let _ = read_text_bounded(&src)?;
    let dst = safe_plugin_rel_path(target_dir, rel)?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    stream_copy_and_hash(&src, &dst)?;
    Ok(())
}

fn read_installed_from_dir(
    dir: &Path,
    enabled_map: &BTreeMap<String, bool>,
) -> AppResult<InstalledPlugin> {
    let manifest = parse_manifest_from_dir(dir)?;

    let css_rel = resolve_plugin_entry(dir, manifest.styles.as_deref(), "styles.css");
    let css_content = read_optional_asset(dir, css_rel)?;

    let main_rel = resolve_plugin_entry(dir, manifest.main.as_deref(), "main.js");
    let script_content = read_optional_asset(dir, main_rel)?;

    let enabled = enabled_map.get(&manifest.id).copied().unwrap_or(false);
    Ok(InstalledPlugin {
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        author: manifest.author.trim().to_string(),
        description: manifest.description.trim().to_string(),
        enabled,
        has_css: css_content.is_some(),
        has_script: script_content.is_some(),
        css_content,
        script_content,
        dir_path: dir.to_string_lossy().into_owned(),
    })
}

pub fn ensure_plugins_dir(plugins_root: &Path) -> AppResult<String> {
    fs::create_dir_all(plugins_root)?;
    Ok(plugins_root.to_string_lossy().into_owned())
}

pub fn list_plugins(db: &Database, plugins_root: &Path) -> AppResult<Vec<InstalledPlugin>> {
    fs::create_dir_all(plugins_root)?;
    let enabled_map = load_enabled_map(db)?;
    let mut dirs: Vec<PathBuf> = fs::read_dir(plugins_root)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    let mut out = Vec::new();
    for dir in dirs {
        match read_installed_from_dir(&dir, &enabled_map) {
            Ok(plugin) => out.push(plugin),
            Err(err) => {
                log::warn!("跳过无效插件目录（{}）：{err}", dir.display());
            }
        }
    }
    Ok(out)
}

pub fn install_plugin_from_folder(
    db: &Database,
    plugins_root: &Path,
    src_folder: &Path,
) -> AppResult<InstalledPlugin> {
    if !src_folder.is_dir() {
        return Err(AppError::validation("请选择有效的插件文件夹"));
    }
    let manifest = parse_manifest_from_dir(src_folder)?;
    let target_dir = plugins_root.join(&manifest.id);
    fs::create_dir_all(&target_dir)?;

    stream_copy_and_hash(
        &src_folder.join("manifest.json"),
        &target_dir.join("manifest.json"),
    )?;

    let css_rel = resolve_plugin_entry(src_folder, manifest.styles.as_deref(), "styles.css");
    copy_optional_asset(src_folder, &target_dir, css_rel)?;

    let main_rel = resolve_plugin_entry(src_folder, manifest.main.as_deref(), "main.js");
    copy_optional_asset(src_folder, &target_dir, main_rel)?;

    let mut enabled_map = load_enabled_map(db)?;
    enabled_map.insert(manifest.id.clone(), true);
    save_enabled_map(db, &enabled_map)?;

    read_installed_from_dir(&target_dir, &enabled_map)
}

pub fn set_plugin_enabled(
    db: &Database,
    plugins_root: &Path,
    plugin_id: &str,
    enabled: bool,
) -> AppResult<InstalledPlugin> {
    let id = validate_plugin_id(plugin_id)?;
    let target_dir = plugins_root.join(&id);
    if !target_dir.is_dir() {
        return Err(AppError::not_found(format!("插件 `{id}` 不存在")));
    }
    let mut enabled_map = load_enabled_map(db)?;
    enabled_map.insert(id, enabled);
    save_enabled_map(db, &enabled_map)?;
    read_installed_from_dir(&target_dir, &enabled_map)
}

pub fn uninstall_plugin(db: &Database, plugins_root: &Path, plugin_id: &str) -> AppResult<bool> {
    let id = validate_plugin_id(plugin_id)?;
    let target_dir = plugins_root.join(&id);
    let existed = target_dir.is_dir();
    if existed {
        fs::remove_dir_all(&target_dir)?;
    }
    let mut enabled_map = load_enabled_map(db)?;
    enabled_map.remove(&id);
    save_enabled_map(db, &enabled_map)?;
    Ok(existed)
}

/// Generate a ready-to-edit starter DIY plugin under `<AppData>/plugins/mimir-starter-diy/`.
pub fn create_starter_plugin(db: &Database, plugins_root: &Path) -> AppResult<InstalledPlugin> {
    let id = "mimir-starter-diy";
    let dir = plugins_root.join(id);
    fs::create_dir_all(&dir)?;

    let manifest = r#"{
  "id": "mimir-starter-diy",
  "name": "示例 DIY 护眼书房插件",
  "version": "1.0.0",
  "author": "Mimir DIY",
  "description": "示范如何通过 styles.css 与 main.js 自由扩展 Mimir 界面与快捷命令。",
  "styles": "styles.css",
  "main": "main.js"
}
"#;
    let css = r#"/* Mimir DIY 样式插件示例：开启后可自定义任意 CSS 变量或组件外观 */
:root:not(.dark) {
  --bg-canvas: #faf7f0;
  --bg-sidebar: #f3ede0;
  --bg-surface: #fffdf8;
}
"#;
    let script = r#"// Mimir DIY 脚本插件示例（关闭安全模式后生效）
// 可用 api: api.toast(kind, msg), api.navigate(route), api.injectCss(css), api.onUnload(fn)
api.toast('info', '示例 DIY 插件已加载！可在插件目录编辑 styles.css 或 main.js')
"#;

    atomic_write(&dir.join("manifest.json"), manifest.as_bytes())?;
    atomic_write(&dir.join("styles.css"), css.as_bytes())?;
    atomic_write(&dir.join("main.js"), script.as_bytes())?;

    let mut enabled_map = load_enabled_map(db)?;
    enabled_map.entry(id.to_string()).or_insert(false);
    save_enabled_map(db, &enabled_map)?;

    read_installed_from_dir(&dir, &enabled_map)
}
