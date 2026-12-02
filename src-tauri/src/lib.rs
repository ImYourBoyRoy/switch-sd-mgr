// ./src-tauri/src/lib.rs
//! Tauri application state, update orchestration, and shared command services.
//! Operational Notes: the desktop entry point resolves a portable workspace beside the
//! executable while CLI callers construct the same state from an explicit workspace path.
#![allow(clippy::pedantic)]
pub mod commands;
pub mod core;
pub mod platform;

use crate::core::downloader::Source;
use crate::core::ssh::SshManager;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Emitter;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PortableSettings {
    pub workspace_root: PathBuf,
    pub data_root: PathBuf,
    pub sd_root: PathBuf,
    pub rcm_root: PathBuf,
    pub custom_stuff_root: PathBuf,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default = "default_true")]
    pub payload_output_enabled: bool,
    #[serde(default = "default_payload_naming_template")]
    pub payload_naming_template: String,
    #[serde(default)]
    pub walkthrough_completed: Option<bool>,
    #[serde(default)]
    pub backup_before_config_apply: bool,
    /// Look for a newer version of this program when the app starts (release information only:
    /// nothing is downloaded or installed without a click). On by default.
    #[serde(default = "default_true")]
    pub update_check: bool,
    /// Look up game and extra names online (a public title list, fetched as one whole file, cached; nothing about the card
    /// or the person is sent). Off by default; names from the card and the library work without it.
    #[serde(default)]
    pub online_names: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct ProgressPayload {
    stage: String,
    message: String,
    source_id: Option<String>,
    current: Option<usize>,
    total: Option<usize>,
}

pub struct AppState {
    pub operation: tokio::sync::Mutex<()>,
    pub ssh_session: Mutex<Option<SshManager>>,
    pub downloader: Mutex<crate::core::downloader::Downloader>,
    pub config_mgr: Mutex<crate::core::config::ConfigManager>,
    pub app_config: Mutex<crate::core::config::AppConfig>,
    pub portable_settings_path: PathBuf,
    pub cached_updates: Mutex<Option<Vec<Value>>>,
}

/// Invalidate all derived update/install-plan state after any workspace,
/// source, manifest, or target mutation.
pub fn invalidate_updates_cache(state: &AppState) {
    if let Ok(mut cache) = state.cached_updates.lock() {
        *cache = None;
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct UiSettings {
    pub theme: String,
    pub walkthrough_completed: bool,
    pub payload_output_enabled: bool,
    pub payload_naming_template: String,
    pub backup_before_config_apply: bool,
    /// The one setting for "check for updates automatically at start" (default true).
    pub update_check: bool,
    /// "Look up game and extra names online" (default false).
    pub online_names: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct UiSettingsUpdate {
    pub theme: Option<String>,
    pub walkthrough_completed: Option<bool>,
    pub payload_output_enabled: Option<bool>,
    pub payload_naming_template: Option<String>,
    pub backup_before_config_apply: Option<bool>,
    pub update_check: Option<bool>,
    pub online_names: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InstallPlanEntry {
    pub id: String,
    pub name: String,
    pub status: String,
    pub phase: String,
    pub phase_label: String,
    pub priority: i32,
    pub installed: bool,
    pub has_update: bool,
    pub local_version: String,
    pub remote_version: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InstallPlanPhaseSummary {
    pub phase: String,
    pub label: String,
    pub count: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InstallPlanResponse {
    pub mode: String,
    pub total_count: usize,
    pub entries: Vec<InstallPlanEntry>,
    pub phase_summary: Vec<InstallPlanPhaseSummary>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PostInstallSummary {
    pub defaults_enforced: usize,
    pub override_files_applied: usize,
    pub applied_files: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ConfigCreationOptions {
    pub path: String,
    pub template_available: bool,
    pub managed_content_available: bool,
    pub managed_content_label: Option<String>,
    pub recommended_mode: String,
    pub recommended_label: String,
    pub helper_text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RawConfigPayload {
    pub found: bool,
    pub path: String,
    pub content: String,
    pub creation: ConfigCreationOptions,
}

fn default_true() -> bool {
    true
}

fn default_payload_naming_template() -> String {
    "{folder}/payload.bin".to_string()
}

fn active_target_mode(paths: &crate::core::config::WorkspacePaths) -> &'static str {
    if paths.sd_root.starts_with(&paths.workspace_root)
        && paths.rcm_root.starts_with(&paths.workspace_root)
    {
        "portable"
    } else {
        "mounted"
    }
}

fn install_phase_for_source(source: &Source) -> String {
    source
        .install_phase
        .clone()
        .unwrap_or_else(|| match source.id.as_str() {
            "atmosphere" => "core_cfw".to_string(),
            "hekate" => "bootloader".to_string(),
            _ => "standard".to_string(),
        })
}

fn install_priority_for_source(source: &Source) -> i32 {
    source.install_priority.unwrap_or(match source.id.as_str() {
        "atmosphere" => 0,
        "hekate" => 10,
        _ => 1000,
    })
}

fn install_phase_rank(phase: &str) -> i32 {
    match phase {
        "core_cfw" => 0,
        "bootloader" => 1,
        "standard" => 2,
        _ => 3,
    }
}

fn install_phase_label(phase: &str) -> &'static str {
    match phase {
        "core_cfw" => "Core CFW",
        "bootloader" => "Bootloader",
        "standard" => "Standard",
        _ => "Custom",
    }
}

fn emit_progress(
    app: Option<&tauri::AppHandle>,
    stage: &str,
    message: impl Into<String>,
    source_id: Option<String>,
    current: Option<usize>,
    total: Option<usize>,
) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "sd-updater://progress",
            ProgressPayload {
                stage: stage.to_string(),
                message: message.into(),
                source_id,
                current,
                total,
            },
        );
    }
}

fn update_cache_on_success(state: &AppState, id: &str, tag_name: &str) {
    if let Ok(mut cache_lock) = state.cached_updates.lock()
        && let Some(ref mut results) = *cache_lock
        && let Some(item) = results
            .iter_mut()
            .find(|val| val["id"].as_str() == Some(id))
        && let Some(obj) = item.as_object_mut()
    {
        obj.insert(
            "local_version".to_string(),
            serde_json::Value::String(tag_name.to_string()),
        );
        obj.insert("installed".to_string(), serde_json::Value::Bool(true));
        obj.insert(
            "status".to_string(),
            serde_json::Value::String("up_to_date".to_string()),
        );
        obj.insert("has_update".to_string(), serde_json::Value::Bool(false));
    }
}

fn logical_manifest_paths(
    files: &[PathBuf],
    sd_root: &Path,
    rcm_root: &Path,
) -> Result<Vec<PathBuf>, String> {
    files
        .iter()
        .map(|file| {
            let (prefix, relative) = if let Ok(relative) = file.strip_prefix(sd_root) {
                ("sd", relative)
            } else if let Ok(relative) = file.strip_prefix(rcm_root) {
                ("rcmloader", relative)
            } else {
                return Err(format!(
                    "Installed file is outside configured targets: {}",
                    file.display()
                ));
            };
            let relative = crate::core::utils::safe_relative_path(&relative.to_string_lossy())
                .map_err(|e| e.to_string())?;
            Ok(PathBuf::from(prefix).join(relative))
        })
        .collect()
}

struct ExtraAssetContext<'a> {
    temp_dir: &'a Path,
    nonce: u128,
    smart_paths: &'a HashMap<String, String>,
    sd_root: &'a Path,
    stage_sd_root: &'a Path,
    archive_handler: &'a crate::core::archive::ArchiveHandler,
}

/// Downloads each extra release asset (for example Atmosphere's fusee.bin), verifies it
/// and places it in the staging tree by file extension, exactly like a single-file source.
async fn stage_extra_assets(
    state: &AppState,
    downloader: &crate::core::downloader::Downloader,
    extras: Vec<&crate::core::downloader::Asset>,
    context: ExtraAssetContext<'_>,
    app: Option<&tauri::AppHandle>,
) -> Result<Vec<PathBuf>, String> {
    let mut staged = Vec::new();
    for extra in extras {
        let name = crate::core::utils::safe_file_name(&extra.name).map_err(|e| e.to_string())?;
        let extension = format!(".{}", name.rsplit('.').next().unwrap_or(""));
        let install_to = match context.smart_paths.get(&extension) {
            Some(path) => state
                .config_mgr
                .lock()
                .unwrap()
                .resolve_target_path_checked(path)
                .map_err(|e| e.to_string())?,
            None => context.sd_root.to_path_buf(),
        };
        let relative_dir = install_to
            .strip_prefix(context.sd_root)
            .map_err(|_| format!("Install path for {name} is outside the SD target"))?;
        let destination_dir = if relative_dir.as_os_str().is_empty() {
            context.stage_sd_root.to_path_buf()
        } else {
            let relative = crate::core::utils::safe_relative_path(&relative_dir.to_string_lossy())
                .map_err(|e| e.to_string())?;
            crate::core::utils::safe_join(context.stage_sd_root, &relative)
                .map_err(|e| e.to_string())?
        };
        let download_path = crate::core::utils::safe_join(
            context.temp_dir,
            &crate::core::utils::safe_relative_path(&format!(
                ".switch-sd-mgr-download-{}-extra-{name}",
                context.nonce
            ))
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        emit_progress(
            app,
            "update",
            format!("Downloading {name}"),
            None,
            None,
            None,
        );
        let hash = downloader
            .download_file(&extra.browser_download_url, &download_path)
            .await
            .map_err(|e| e.to_string())?;
        let result = verify_asset_hash(extra, &hash, &download_path).and_then(|()| {
            context
                .archive_handler
                .install_single_file(&download_path, &destination_dir, Some(&name))
                .map_err(|e| e.to_string())
        });
        let _ = std::fs::remove_file(&download_path);
        staged.push(result?);
    }
    Ok(staged)
}

fn verify_asset_hash(
    asset: &crate::core::downloader::Asset,
    actual_hash: &str,
    downloaded_path: &Path,
) -> Result<(), String> {
    let Some(expected) = asset.sha256.as_deref() else {
        return Ok(());
    };
    let expected = expected
        .trim()
        .strip_prefix("sha256:")
        .unwrap_or(expected)
        .to_ascii_lowercase();
    if expected.len() != 64
        || !expected
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(format!(
            "Release provided an invalid SHA-256 digest for {}",
            asset.name
        ));
    }
    if expected != actual_hash.to_ascii_lowercase() {
        let _ = std::fs::remove_file(downloaded_path);
        return Err(format!(
            "SHA-256 verification failed for {} (expected {}, received {})",
            asset.name, expected, actual_hash
        ));
    }
    Ok(())
}

fn clean_source_id(name: &str) -> String {
    name.trim()
        .trim_matches('/')
        .split('/')
        .next_back()
        .unwrap_or(name)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

fn source_paths(
    cm: &crate::core::config::ConfigManager,
    app_config: &crate::core::config::AppConfig,
) -> (PathBuf, PathBuf) {
    let sources_path = cm.resolve_data_file(
        app_config.paths.get("sources_json").map(|s| s.as_str()),
        "sources.json",
    );
    let manifest_path = cm.resolve_data_file(
        app_config.paths.get("manifest_lock").map(|s| s.as_str()),
        "manifest.lock",
    );
    (sources_path, manifest_path)
}

fn hosts_defaults_path(cm: &crate::core::config::ConfigManager) -> PathBuf {
    let packaged_defaults = cm.data_root.join("hosts_config.json");
    if packaged_defaults.exists() {
        return packaged_defaults;
    }
    cm.workspace_root
        .join("build")
        .join("configs")
        .join("hosts_config.json")
}

fn load_sources_file(path: &Path) -> Result<Vec<Source>, String> {
    const MAX_SOURCE_FILE_BYTES: u64 = 4 * 1024 * 1024;
    // No list yet (a first start) is an empty list, not an error.
    if !path.exists() {
        return Ok(Vec::new());
    }
    let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err(format!(
            "Sources path is not a regular file: {}",
            path.display()
        ));
    }
    if metadata.len() > MAX_SOURCE_FILE_BYTES {
        return Err(format!(
            "Sources file exceeds the {} MiB safety limit",
            MAX_SOURCE_FILE_BYTES / (1024 * 1024)
        ));
    }
    let sources_json = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let sources: Vec<Source> = serde_json::from_str(&sources_json).map_err(|e| e.to_string())?;
    crate::core::downloader::validate_sources(&sources)?;
    Ok(sources)
}

fn save_sources_file(path: &Path, sources: &[Source]) -> Result<(), String> {
    let content = serde_json::to_string_pretty(sources).map_err(|e| e.to_string())?;
    crate::core::utils::atomic_write(path, content.as_bytes()).map_err(|e| e.to_string())
}

fn managed_text_content_for_config(
    cm: &crate::core::config::ConfigManager,
    id: &str,
) -> Option<String> {
    let defaults_path = hosts_defaults_path(cm);
    let content = std::fs::read_to_string(defaults_path).ok()?;
    let parsed: HashMap<String, Value> = serde_json::from_str(&content).ok()?;
    parsed
        .get(id)?
        .get("overrides")?
        .get("content")?
        .as_str()
        .map(|value| value.to_string())
}

fn config_creation_options(
    cm: &crate::core::config::ConfigManager,
    id: &str,
    schema: &crate::core::config::ConfigSchema,
) -> ConfigCreationOptions {
    let path = cm
        .resolve_target_path_checked(&schema.destination)
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|_| "[invalid target path]".to_string());
    let template_available = schema
        .template_path
        .as_ref()
        .and_then(|template| cm.resolve_target_path_checked(template).ok())
        .map(|template| template.exists())
        .unwrap_or(false);
    let managed_text_content = managed_text_content_for_config(cm, id);
    let managed_content_available = managed_text_content.is_some()
        || schema
            .settings
            .as_ref()
            .map(|settings| !settings.is_empty())
            .unwrap_or(false)
        || schema
            .sections
            .as_ref()
            .map(|sections| !sections.is_empty())
            .unwrap_or(false);

    let (recommended_mode, recommended_label, helper_text, managed_content_label) =
        if template_available {
            (
                "template".to_string(),
                "Create from template".to_string(),
                "Use the packaged template, then fine-tune values in the editor.".to_string(),
                Some(
                    "Managed defaults remain available after the template is created.".to_string(),
                ),
            )
        } else if let Some(content) = managed_text_content {
            let line_count = content
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count();
            (
                "managed".to_string(),
                "Create with managed rules".to_string(),
                "Create the file with the built-in managed rules so you can review and tweak them immediately."
                    .to_string(),
                Some(format!("Managed starter content ready ({} populated line(s)).", line_count)),
            )
        } else if managed_content_available {
            (
                "managed".to_string(),
                "Create with managed defaults".to_string(),
                "Create the file and prefill it with the known defaults for this config target."
                    .to_string(),
                Some("Recommended for first-time setup and safe baseline values.".to_string()),
            )
        } else {
            (
                "empty".to_string(),
                "Create empty file".to_string(),
                "Start with a blank file if you want to author every entry manually.".to_string(),
                None,
            )
        };

    ConfigCreationOptions {
        path,
        template_available,
        managed_content_available,
        managed_content_label,
        recommended_mode,
        recommended_label,
        helper_text,
    }
}

fn parse_source_url_impl(url: &str) -> Option<Value> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    let parts: Vec<&str> = parsed.path().split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let owner = parts[0];
    let repo = parts[1].trim_end_matches(".git");
    let source_type = match host.as_str() {
        "github.com" | "www.github.com" => "github_release",
        "codeberg.org" | "www.codeberg.org" => "codeberg_release",
        _ => return None,
    };
    Some(
        serde_json::json!({ "id": clean_source_id(repo), "name": repo, "repo": format!("{}/{}", owner, repo), "type": source_type }),
    )
}

/// Event the start-up check emits when a newer version exists: the payload is `selfupdate::UpdateInfo`.
pub const UPDATE_AVAILABLE_EVENT: &str = "app://update-available";

/// At start: sweeps the parked old program an earlier update left, then (only when the `update_check`
/// setting is on) looks for a newer release a few seconds later, off the UI thread. It reads release
/// information only; nothing is downloaded or installed, and a failure (offline) is silent.
fn start_update_check(app: tauri::AppHandle, settings_path: PathBuf) {
    std::thread::spawn(move || {
        crate::core::selfupdate::cleanup_after_update();
        let enabled = std::fs::read_to_string(&settings_path)
            .map(|text| update_check_enabled(&text))
            .unwrap_or(true);
        if !enabled {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(8));
        if let Ok(info) = crate::core::selfupdate::app_update_check()
            && info.newer
        {
            let _ = app.emit(UPDATE_AVAILABLE_EVENT, info);
        }
    });
}

fn current_portable_settings(state: &AppState) -> PortableSettings {
    let paths = state.config_mgr.lock().unwrap().workspace_paths();
    let stored = std::fs::read_to_string(&state.portable_settings_path)
        .ok()
        .and_then(|content| serde_json::from_str::<PortableSettings>(&content).ok());
    PortableSettings {
        workspace_root: paths.workspace_root,
        data_root: paths.data_root,
        sd_root: paths.sd_root,
        rcm_root: paths.rcm_root,
        custom_stuff_root: paths.custom_stuff_root,
        theme: stored.as_ref().and_then(|settings| settings.theme.clone()),
        payload_output_enabled: stored
            .as_ref()
            .map(|settings| settings.payload_output_enabled)
            .unwrap_or_else(default_true),
        payload_naming_template: stored
            .as_ref()
            .map(|settings| settings.payload_naming_template.clone())
            .unwrap_or_else(default_payload_naming_template),
        walkthrough_completed: stored
            .as_ref()
            .and_then(|settings| settings.walkthrough_completed),
        backup_before_config_apply: stored
            .as_ref()
            .map(|settings| settings.backup_before_config_apply)
            .unwrap_or(false),
        update_check: stored
            .as_ref()
            .map(|settings| settings.update_check)
            .unwrap_or_else(default_true),
        online_names: stored
            .as_ref()
            .map(|settings| settings.online_names)
            .unwrap_or(false),
    }
}

/// Whether the start-up check for a newer version is switched on in the settings file's text. On when
/// the key (or the whole file) is missing or unreadable: the check only reads release information and is
/// disclosed in Settings and the README; turning it off is one switch.
pub fn update_check_enabled(settings_json: &str) -> bool {
    #[derive(Deserialize)]
    struct Only {
        #[serde(default = "default_true")]
        update_check: bool,
    }
    serde_json::from_str::<Only>(settings_json)
        .map(|only| only.update_check)
        .unwrap_or(true)
}

fn write_portable_settings(path: &Path, settings: &PortableSettings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    crate::core::utils::atomic_write(path, json.as_bytes()).map_err(|e| e.to_string())
}

fn has_meaningful_setup(state: &AppState) -> bool {
    let cm = state.config_mgr.lock().unwrap();
    if let Ok(entries) = std::fs::read_dir(&cm.sd_root)
        && entries.filter_map(|entry| entry.ok()).next().is_some()
    {
        return true;
    }
    if let Ok(entries) = std::fs::read_dir(&cm.custom_dir)
        && entries.filter_map(|entry| entry.ok()).next().is_some()
    {
        return true;
    }
    let app_config = state.app_config.lock().unwrap();
    let (_, manifest_path) = source_paths(&cm, &app_config);
    crate::core::manifest::ManifestManager::new(manifest_path)
        .map(|manifest| !manifest.data.entries.is_empty())
        .unwrap_or(false)
}

fn source_repo_url(source: &Source) -> Option<String> {
    let descriptor = source.source.as_ref()?;
    let repo = descriptor.repo.as_ref()?;
    let base = match descriptor.kind.as_str() {
        "codeberg_release" => "https://codeberg.org",
        "github_release" => "https://github.com",
        _ => return None,
    };
    Some(format!("{}/{}", base, repo.trim_matches('/')))
}

#[cfg(target_os = "windows")]
fn hide_windows_command(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    command.creation_flags(CREATE_NO_WINDOW);
}

fn sort_sources_for_install(sources: &mut [Source]) {
    sources.sort_by(|a, b| {
        let phase_cmp = install_phase_rank(&install_phase_for_source(a))
            .cmp(&install_phase_rank(&install_phase_for_source(b)));
        if phase_cmp != std::cmp::Ordering::Equal {
            return phase_cmp;
        }
        let priority_cmp = install_priority_for_source(a).cmp(&install_priority_for_source(b));
        if priority_cmp != std::cmp::Ordering::Equal {
            return priority_cmp;
        }
        a.name.to_lowercase().cmp(&b.name.to_lowercase())
    });
}

async fn install_plan_for_mode(
    state: &AppState,
    mode: &str,
) -> Result<InstallPlanResponse, String> {
    let cached_updates = {
        let cache = state.cached_updates.lock().unwrap();
        cache.as_ref().cloned()
    };
    let updates = match cached_updates {
        Some(cached) => cached,
        None => check_updates_logic(state).await?,
    };
    let (sources_path, _) = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        source_paths(&cm, &app_config)
    };
    let mut sources = load_sources_file(&sources_path)?;
    sort_sources_for_install(&mut sources);

    let status_map: HashMap<String, Value> = updates
        .into_iter()
        .filter_map(|value| {
            let id = value["id"].as_str()?.to_string();
            Some((id, value))
        })
        .collect();

    let entries: Vec<InstallPlanEntry> = sources
        .into_iter()
        .filter_map(|source| {
            let update = status_map.get(&source.id)?;
            let status = update["status"].as_str().unwrap_or("unknown").to_string();
            let include = match mode {
                "updates" => status == "update_available",
                "all" => status == "update_available" || status == "not_installed",
                _ => false,
            };
            if !include {
                return None;
            }
            let phase = install_phase_for_source(&source);
            let priority = install_priority_for_source(&source);
            Some(InstallPlanEntry {
                id: source.id.clone(),
                name: source.name.clone(),
                status,
                phase: phase.clone(),
                phase_label: install_phase_label(&phase).to_string(),
                priority,
                installed: update["installed"].as_bool().unwrap_or(false),
                has_update: update["has_update"].as_bool().unwrap_or(false),
                local_version: update["local_version"].as_str().unwrap_or("").to_string(),
                remote_version: update["remote_version"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect();

    let phase_summary = ["core_cfw", "bootloader", "standard"]
        .into_iter()
        .filter_map(|phase| {
            let count = entries.iter().filter(|entry| entry.phase == phase).count();
            if count == 0 {
                None
            } else {
                Some(InstallPlanPhaseSummary {
                    phase: phase.to_string(),
                    label: install_phase_label(phase).to_string(),
                    count,
                })
            }
        })
        .collect::<Vec<_>>();

    Ok(InstallPlanResponse {
        mode: mode.to_string(),
        total_count: entries.len(),
        entries,
        phase_summary,
    })
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url.trim()).map_err(|e| format!("Invalid external URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("Only absolute HTTP(S) URLs may be opened".to_string());
    }
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut cmd = std::process::Command::new("explorer");
        cmd.arg(url);
        hide_windows_command(&mut cmd);
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut cmd = std::process::Command::new("open");
        cmd.arg(url);
        cmd
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(url);
        cmd
    };

    command
        .spawn()
        .map_err(|e| format!("Failed to open {}: {}", url, e))?;
    Ok(())
}

pub async fn check_updates_logic(state: &AppState) -> Result<Vec<Value>, String> {
    check_updates_logic_with_progress(state, None).await
}

/// Scan exactly one configured source for headless automation and diagnostics.
/// A filtered scan deliberately does not replace the full update cache.
pub async fn check_updates_logic_for_source(
    state: &AppState,
    source_id: &str,
) -> Result<Vec<Value>, String> {
    check_updates_logic_with_filter(state, None, Some(source_id)).await
}

/// Config files a user is likely to have customised; a release archive that ships one of
/// them would replace it on install, so the plan calls them out.
const USER_EDITED_PATHS: [&str; 7] = [
    "bootloader/hekate_ipl.ini",
    "bootloader/nyx.ini",
    "exosphere.ini",
    "atmosphere/config/system_settings.ini",
    "atmosphere/hosts/default.txt",
    "atmosphere/hosts/emummc.txt",
    "atmosphere/hosts/sysmmc.txt",
];

/// Dry run for `ids`: resolves each release, applies the same asset selection as a real
/// update and, for archives, downloads them into the temp folder only to list their
/// contents. Nothing is written to the SD or RCM roots and the manifest is not touched.
/// Install status of a single-file asset: compares the file on the card with the release digest.
fn single_file_status(path: &Path, expected_sha256: Option<&str>) -> &'static str {
    if !path.is_file() {
        return "not_installed";
    }
    let Some(expected) = expected_sha256 else {
        return "installed_version_unknown";
    };
    let expected = expected.trim_start_matches("sha256:");
    match crate::core::cardcompare::sha256_of(path) {
        Ok(actual) if actual.eq_ignore_ascii_case(expected) => "current",
        _ => "changes",
    }
}

pub async fn plan_updates_logic(state: &AppState, ids: Vec<String>) -> Result<Vec<Value>, String> {
    let (
        sources_path,
        user_agent,
        network,
        temp_dir,
        sd_root,
        rcm_root,
        archive_rules,
        smart_paths,
    ) = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        let (sources_path, _) = source_paths(&cm, &app_config);
        let user_agent = app_config
            .network
            .get("user_agent")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let temp_dir =
            cm.resolve_data_file(app_config.paths.get("temp_dir").map(|s| s.as_str()), "temp");
        (
            sources_path,
            user_agent,
            app_config.network.clone(),
            temp_dir,
            cm.sd_root.clone(),
            cm.rcm_root.clone(),
            app_config.archive_rules.clone(),
            app_config.smart_paths.clone(),
        )
    };
    let sources = load_sources_file(&sources_path)?;
    let downloader =
        crate::core::downloader::Downloader::from_network_config(user_agent.as_deref(), &network)
            .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let single_file_dir = |install_dir: Option<&str>, file_name: &str| -> PathBuf {
        let cm = state.config_mgr.lock().unwrap();
        let extension = format!(".{}", file_name.rsplit('.').next().unwrap_or(""));
        let target = install_dir
            .map(str::to_string)
            .or_else(|| smart_paths.get(&extension).cloned());
        match target.and_then(|dir| cm.resolve_target_path_checked(&dir).ok()) {
            Some(dir) => dir,
            None => sd_root.clone(),
        }
    };

    let mut report = Vec::new();
    for id in ids {
        let source = sources
            .iter()
            .find(|source| source.id == id)
            .ok_or_else(|| format!("Source {id} not found"))?;
        let repo = source
            .github_repo
            .as_ref()
            .or(source.source.as_ref().and_then(|d| d.repo.as_ref()))
            .ok_or_else(|| format!("No repo for {id}"))?;
        let alt = source
            .alt_github_repo
            .as_ref()
            .or(source.alt_source.as_ref().and_then(|d| d.repo.as_ref()))
            .map(String::as_str);
        let s_type = source
            .source
            .as_ref()
            .map_or("github_release", |d| d.kind.as_str());
        let a_type = source.alt_source.as_ref().map(|d| d.kind.as_str());
        let prerelease = source
            .prerelease
            .or(source.source.as_ref().and_then(|d| d.prerelease))
            .unwrap_or(false);
        let blacklist = source
            .blacklist
            .clone()
            .or_else(|| source.source.as_ref().and_then(|d| d.blacklist.clone()))
            .unwrap_or_default();
        let meta = downloader
            .get_release_metadata(repo, alt, s_type, a_type, prerelease)
            .await
            .map_err(|e| e.to_string())?;
        let preferred = source.asset_pattern.clone().unwrap_or_default();
        let main = crate::core::downloader::select_asset(&meta.assets, &blacklist, &preferred)
            .ok_or_else(|| format!("No valid asset found for {id}"))?;
        let extras = source
            .extra_assets
            .as_deref()
            .map(|patterns| {
                crate::core::downloader::select_extra_assets(&meta.assets, patterns, main)
            })
            .unwrap_or_default();
        let mut entry = serde_json::json!({
            "id": id,
            "release": meta.tag_name,
            "main_asset": main.name,
            "extra_assets": extras.iter().map(|asset| asset.name.clone()).collect::<Vec<_>>(),
            "rcm_payload_slot": source.payload_info.as_ref().map(|info| info.folder.clone()),
        });
        if main.name.to_lowercase().ends_with(".zip") {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            let file_name = crate::core::utils::safe_file_name(&format!(".plan-{nonce}-{id}.zip"))
                .map_err(|e| e.to_string())?;
            let path = temp_dir.join(file_name);
            downloader
                .download_file(&main.browser_download_url, &path)
                .await
                .map_err(|e| e.to_string())?;
            let listing = (|| -> Result<Value, String> {
                let mut archive =
                    zip::ZipArchive::new(std::fs::File::open(&path).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                let mut files = Vec::new();
                for index in 0..archive.len().min(20_000) {
                    let item = archive.by_index(index).map_err(|e| e.to_string())?;
                    if !item.is_dir() {
                        files.push(
                            crate::core::utils::entry_name(&item)
                                .as_str()
                                .replace('\\', "/"),
                        );
                    }
                }
                let root_files: Vec<&String> =
                    files.iter().filter(|name| !name.contains('/')).collect();
                let mut top_dirs: Vec<String> = files
                    .iter()
                    .filter_map(|name| name.split_once('/').map(|(top, _)| top.to_string()))
                    .collect();
                top_dirs.sort();
                top_dirs.dedup();
                let payload_pattern = source
                    .payload_info
                    .as_ref()
                    .map(|info| wildmatch::WildMatch::new(&info.pattern.to_lowercase()));
                let payloads: Vec<&String> = files
                    .iter()
                    .filter(|name| {
                        payload_pattern.as_ref().is_some_and(|pattern| {
                            pattern.matches(&name.rsplit('/').next().unwrap_or("").to_lowercase())
                        })
                    })
                    .collect();
                let user_files: Vec<&String> = files
                    .iter()
                    .filter(|name| USER_EDITED_PATHS.contains(&name.to_lowercase().as_str()))
                    .collect();
                let wrapper =
                    crate::core::cardcompare::wrapper_prefix(&files, &archive_rules.valid_tops);
                let shipped: std::collections::HashSet<String> = files
                    .iter()
                    .map(|name| match &wrapper {
                        Some(prefix) => name[prefix.len() + 1..].to_string(),
                        None => name.clone(),
                    })
                    .collect();
                let purge = match &source.clean_paths {
                    Some(paths) => {
                        let owned = crate::core::cleaninstall::expand_clean_paths(&sd_root, paths)
                            .map_err(|e| e.to_string())?;
                        let relative: Vec<String> = owned
                            .iter()
                            .filter_map(|file| file.strip_prefix(&sd_root).ok())
                            .map(|path| path.to_string_lossy().replace('\\', "/"))
                            .collect();
                        let stale: Vec<&String> = relative
                            .iter()
                            .filter(|path| !shipped.contains(*path))
                            .collect();
                        Some(serde_json::json!({
                            "backup_folder": format!("{}.bak-<timestamp>", source.id),
                            "owned_files_on_card": relative.len(),
                            "replaced_by_new_release": relative.len() - stale.len(),
                            "stale_removed": stale,
                        }))
                    }
                    None => None,
                };
                let content_title_ids: Vec<String> = {
                    let mut ids: Vec<String> = files
                        .iter()
                        .filter_map(|name| {
                            let relative = match &wrapper {
                                Some(prefix) => &name[prefix.len() + 1..],
                                None => name.as_str(),
                            };
                            let rest = relative.strip_prefix("atmosphere/contents/")?;
                            let id = rest.split('/').next()?;
                            (id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()))
                                .then(|| id.to_uppercase())
                        })
                        .collect();
                    ids.sort();
                    ids.dedup();
                    ids
                };
                Ok(serde_json::json!({
                    "files": files.len(),
                    "top_level_dirs": top_dirs,
                    "root_files": root_files,
                    "rcm_payload_candidates": payloads,
                    "replaces_user_editable_files": user_files,
                    "content_title_ids": content_title_ids,
                    "purge": purge,
                }))
            })();
            let source_blacklist = source
                .blacklist
                .clone()
                .or_else(|| source.source.as_ref().and_then(|d| d.blacklist.clone()))
                .unwrap_or_default();
            let comparison = crate::core::cardcompare::compare_zip(
                &path,
                &sd_root,
                &crate::core::cardcompare::ArchiveRules {
                    valid_tops: &archive_rules.valid_tops,
                    blacklist: &source_blacklist,
                    global_blacklist: &archive_rules.global_blacklist,
                    allowed_root_exts: &archive_rules.allowed_root_exts,
                    skip_root_stems: &archive_rules.skip_root_stems,
                },
            );
            // RCM loader slot: compare the payload inside the zip with <slot>/payload.bin.
            let rcm_status = source.payload_info.as_ref().map(|info| {
                let pattern = wildmatch::WildMatch::new(&info.pattern.to_lowercase());
                let slot = rcm_root.join(&info.folder).join("payload.bin");
                let archive = std::fs::File::open(&path)
                    .ok()
                    .and_then(|file| zip::ZipArchive::new(file).ok());
                let wanted = archive.and_then(|mut archive| {
                    (0..archive.len()).find_map(|index| {
                        let item = archive.by_index(index).ok()?;
                        let name = crate::core::utils::entry_name(&item)
                            .as_str()
                            .rsplit('/')
                            .next()
                            .unwrap_or("")
                            .to_lowercase();
                        (!item.is_dir() && pattern.matches(&name))
                            .then(|| (item.size(), item.crc32()))
                    })
                });
                match (slot.metadata(), wanted) {
                    (Err(_), _) => "not_installed",
                    (Ok(_), None) => "no_payload_in_archive",
                    (Ok(meta), Some((size, crc))) => {
                        if meta.len() == size
                            && crate::core::cardcompare::crc32_of(&slot).ok() == Some(crc)
                        {
                            "current"
                        } else {
                            "changes"
                        }
                    }
                }
            });
            // Overlays Ultrahand would flag "Incompatible on AMS v1.10+" once this release is installed.
            let flagged_overlays: Vec<String> = std::fs::File::open(&path)
                .ok()
                .and_then(|file| zip::ZipArchive::new(file).ok())
                .map(|mut archive| {
                    let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();
                    for index in 0..archive.len() {
                        let Ok(mut item) = archive.by_index(index) else {
                            continue;
                        };
                        if item.is_dir()
                            || !crate::core::ovlcheck::is_overlay_name(
                                &crate::core::utils::entry_name(&item),
                            )
                            || item.size() > 8 * 1024 * 1024
                        {
                            continue;
                        }
                        let mut data = Vec::new();
                        if std::io::Read::read_to_end(&mut item, &mut data).is_ok() {
                            blobs.push((crate::core::utils::entry_name(&item).to_string(), data));
                        }
                    }
                    crate::core::ovlcheck::flagged_overlays(
                        blobs.iter().map(|(n, d)| (n.as_str(), d.as_slice())),
                    )
                })
                .unwrap_or_default();
            let _ = std::fs::remove_file(&path);
            if !flagged_overlays.is_empty() {
                entry["overlay_warnings"] = serde_json::json!(flagged_overlays);
            }
            entry["archive"] = listing?;
            if let Ok(comparison) = comparison {
                entry["card"] = serde_json::json!({
                    "status": comparison.status(),
                    "files": comparison.files,
                    "identical": comparison.identical,
                    "different_count": comparison.different.len(),
                    "different": comparison.different.iter().take(12).collect::<Vec<_>>(),
                    "missing": comparison.missing,
                    "ignored_by_install_rules": comparison.ignored_by_install_rules,
                    "user_config_files": comparison.user_config_files,
                });
            }
            if let Some(status) = rcm_status {
                entry["rcm_slot_status"] = serde_json::json!(status);
            }
        } else {
            let dir = single_file_dir(source.install_dir.as_deref(), &main.name);
            // Releases without a published digest are downloaded to the temp folder and hashed,
            // so "installed version unknown" only remains when that download fails.
            let mut digest = main.sha256.clone();
            let is_overlay = crate::core::ovlcheck::is_overlay_name(&main.name);
            if digest.is_none() || is_overlay {
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_nanos();
                let tmp = temp_dir.join(
                    crate::core::utils::safe_file_name(&format!(".plan-{nonce}-{id}.single"))
                        .map_err(|e| e.to_string())?,
                );
                if downloader
                    .download_file(&main.browser_download_url, &tmp)
                    .await
                    .is_ok()
                {
                    if digest.is_none() {
                        digest = crate::core::cardcompare::sha256_of(&tmp).ok();
                        entry["sha256_computed_locally"] = serde_json::json!(true);
                    }
                    if is_overlay
                        && std::fs::read(&tmp).is_ok_and(|data| {
                            crate::core::ovlcheck::supports_ams110(&data) == Some(false)
                        })
                    {
                        entry["overlay_warnings"] = serde_json::json!([main.name.clone()]);
                    }
                }
                let _ = std::fs::remove_file(&tmp);
            }
            entry["card"] = serde_json::json!({
                "status": single_file_status(&dir.join(&main.name), digest.as_deref()),
                "path": dir.join(&main.name),
            });
            if let Some(info) = &source.payload_info
                && wildmatch::WildMatch::new(&info.pattern.to_lowercase())
                    .matches(&main.name.to_lowercase())
            {
                entry["rcm_slot_status"] = serde_json::json!(single_file_status(
                    &rcm_root.join(&info.folder).join("payload.bin"),
                    digest.as_deref()
                ));
            }
        }
        if !extras.is_empty() {
            let statuses: Vec<Value> = extras
                .iter()
                .map(|asset| {
                    let dir = single_file_dir(None, &asset.name);
                    let mut status = serde_json::json!({
                        "name": asset.name,
                        "card": single_file_status(&dir.join(&asset.name), asset.sha256.as_deref()),
                    });
                    if let Some(info) = &source.payload_info {
                        status["rcm_slot"] = serde_json::json!(single_file_status(
                            &rcm_root.join(&info.folder).join("payload.bin"),
                            asset.sha256.as_deref()
                        ));
                    }
                    status
                })
                .collect();
            entry["extra_assets_status"] = Value::Array(statuses);
        }
        report.push(entry);
    }
    Ok(report)
}

pub async fn get_cached_updates_logic(state: &AppState) -> Result<Vec<Value>, String> {
    let cached_updates = {
        let cache = state.cached_updates.lock().unwrap();
        cache.clone()
    };
    if let Some(c) = cached_updates {
        Ok(c)
    } else {
        check_updates_logic_with_progress(state, None).await
    }
}

pub async fn check_updates_logic_with_progress(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
) -> Result<Vec<Value>, String> {
    check_updates_logic_with_filter(state, app, None).await
}

async fn check_updates_logic_with_filter(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    source_filter: Option<&str>,
) -> Result<Vec<Value>, String> {
    use crate::core::manifest::ManifestManager;
    use crate::core::utils::{clean_version, compare_versions};

    let (sources_path, manifest_path, user_agent, network, sd_root, rcm_root) = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        let (sources_path, manifest_path) = source_paths(&cm, &app_config);
        let user_agent = app_config
            .network
            .get("user_agent")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        (
            sources_path,
            manifest_path,
            user_agent,
            app_config.network.clone(),
            cm.sd_root.clone(),
            cm.rcm_root.clone(),
        )
    };
    let sources = load_sources_file(&sources_path)?;
    let selected_sources: Vec<&Source> = sources
        .iter()
        .filter(|source| source_filter.is_none_or(|wanted| source.id == wanted))
        .collect();
    if source_filter.is_some() && selected_sources.is_empty() {
        return Err(format!(
            "Requested source ID was not found: {}",
            source_filter.unwrap_or_default()
        ));
    }
    let manifest_mgr = ManifestManager::new(manifest_path).map_err(|e| e.to_string())?;
    let total = selected_sources.len();

    let mut results = Vec::new();
    for (index, source) in selected_sources.iter().enumerate() {
        emit_progress(
            app,
            "scan",
            format!("Scanning source {}/{}: {}", index + 1, total, source.name),
            Some(source.id.clone()),
            Some(index + 1),
            Some(total),
        );
        let downloader = crate::core::downloader::Downloader::from_network_config(
            user_agent.as_deref(),
            &network,
        )
        .map_err(|e| e.to_string())?;
        let manifest_entry = manifest_mgr.data.entries.get(&source.id).cloned();
        let mut status = "up_to_date".to_string();
        let mut remote_ver = "unknown".to_string();
        let mut remote_repo: Option<String> = None;
        let mut source_changed = false;
        let mut local_ver = manifest_entry
            .as_ref()
            .map(|e| clean_version(&e.version))
            .unwrap_or_default();
        let tracked_exists = manifest_entry
            .as_ref()
            .map(|entry| {
                entry.files.iter().any(|f| {
                    crate::core::utils::resolve_manifest_path(f, &sd_root, Some(&rcm_root))
                        .map(|resolved| resolved.exists())
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        let installed = manifest_entry.is_some() && tracked_exists;
        let prerelease = source
            .prerelease
            .or(source.source.as_ref().and_then(|sd| sd.prerelease))
            .unwrap_or(false);
        let repo = source
            .github_repo
            .as_ref()
            .or(source.source.as_ref().and_then(|sd| sd.repo.as_ref()))
            .map(|s| s.as_str());
        if let Some(r) = repo {
            let alt = source
                .alt_github_repo
                .as_ref()
                .or(source.alt_source.as_ref().and_then(|sd| sd.repo.as_ref()))
                .map(|s| s.as_str());
            let s_type = source
                .source
                .as_ref()
                .map(|sd| sd.kind.as_str())
                .unwrap_or("github_release");
            let a_type = source.alt_source.as_ref().map(|sd| sd.kind.as_str());
            if let Ok(meta) = downloader
                .get_release_metadata(r, alt, s_type, a_type, prerelease)
                .await
            {
                remote_ver = clean_version(&meta.tag_name);
                remote_repo = meta.repo.clone();
                emit_progress(
                    app,
                    "scan",
                    format!("Resolved release metadata for {}", source.name),
                    Some(source.id.clone()),
                    Some(index + 1),
                    Some(total),
                );
            } else {
                status = "error".to_string();
            }
        }
        if !installed {
            local_ver.clear();
            if status != "error" {
                status = "not_installed".to_string();
            }
        } else if status != "error" && !remote_ver.is_empty() && remote_ver != "unknown" {
            status = match compare_versions(&remote_ver, &local_ver) {
                std::cmp::Ordering::Greater => "update_available",
                std::cmp::Ordering::Less => "ahead_of_remote",
                std::cmp::Ordering::Equal => "up_to_date",
            }
            .to_string();
            // Same version, different source: the installed files came from another repository
            // than the one the catalog now selects (for example a fork's rebuild of the same tag).
            let installed_from = manifest_entry
                .as_ref()
                .and_then(|e| e.source_repo.as_deref());
            if status == "up_to_date"
                && matches!((installed_from, remote_repo.as_deref()), (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b))
            {
                status = "update_available".to_string();
                source_changed = true;
            }
        }
        let phase = install_phase_for_source(source);
        results.push(serde_json::json!({
            "id": source.id,
            "name": source.name,
            "local_version": local_ver,
            "remote_version": remote_ver,
            "status": status,
            "has_update": status == "update_available",
            "source_changed": source_changed,
            "installed": installed,
            "install_phase": phase,
            "install_priority": install_priority_for_source(source),
            "phase_label": install_phase_label(&install_phase_for_source(source)),
        }));
    }
    results.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .cmp(b["name"].as_str().unwrap_or(""))
    });
    if source_filter.is_none() {
        let mut cache = state.cached_updates.lock().unwrap();
        *cache = Some(results.clone());
    }
    Ok(results)
}

pub async fn run_update_logic(state: &AppState, ids: Vec<String>) -> Result<String, String> {
    run_update_logic_with_progress(state, ids, None).await
}

#[allow(clippy::too_many_arguments)]
async fn install_single_source(
    state: &AppState,
    source: &Source,
    index: usize,
    total: usize,
    user_agent: Option<&str>,
    network: &HashMap<String, Value>,
    temp_dir: &std::path::Path,
    sd_root: &std::path::Path,
    smart_paths: &HashMap<String, String>,
    archive_handler: &crate::core::archive::ArchiveHandler,
    payload_mgr: &crate::core::payload::PayloadManager,
    manifest_mgr: &mut crate::core::manifest::ManifestManager,
    app: Option<&tauri::AppHandle>,
) -> Result<(), String> {
    crate::core::guard::refuse_folder_on_main_card_text(sd_root)?;
    std::fs::create_dir_all(sd_root).map_err(|e| e.to_string())?;
    let sd_root = sd_root.canonicalize().map_err(|e| e.to_string())?;
    let id = source.id.clone();
    let downloader = crate::core::downloader::Downloader::from_network_config(user_agent, network)
        .map_err(|e| e.to_string())?;
    emit_progress(
        app,
        "update",
        format!(
            "Resolving release for {}/{}: {}",
            index + 1,
            total,
            source.name
        ),
        Some(id.clone()),
        Some(index + 1),
        Some(total),
    );
    let prerelease = source
        .prerelease
        .or(source.source.as_ref().and_then(|sd| sd.prerelease))
        .unwrap_or(false);
    let blacklist = source
        .blacklist
        .clone()
        .or_else(|| source.source.as_ref().and_then(|sd| sd.blacklist.clone()))
        .unwrap_or_default();

    let repo = source
        .github_repo
        .as_ref()
        .or(source.source.as_ref().and_then(|sd| sd.repo.as_ref()))
        .ok_or_else(|| format!("No repo for {}", id))?;
    let alt = source
        .alt_github_repo
        .as_ref()
        .or(source.alt_source.as_ref().and_then(|sd| sd.repo.as_ref()))
        .map(|s| s.as_str());
    let s_type = source
        .source
        .as_ref()
        .map(|sd| sd.kind.as_str())
        .unwrap_or("github_release");
    let a_type = source.alt_source.as_ref().map(|sd| sd.kind.as_str());
    let mut meta = downloader
        .get_release_metadata(repo, alt, s_type, a_type, prerelease)
        .await
        .map_err(|e: anyhow::Error| e.to_string())?;

    // Try finding matching asset first (explicit asset_pattern globs win over list order)
    let preferred_assets = source.asset_pattern.clone().unwrap_or_default();
    let mut asset_opt =
        crate::core::downloader::select_asset(&meta.assets, &blacklist, &preferred_assets).cloned();

    // Alternate Repository Fallback: if no suffix asset found, and an alt repo is specified, query it directly
    if let (true, Some(alt)) = (
        asset_opt.is_none(),
        source
            .alt_github_repo
            .as_ref()
            .or(source.alt_source.as_ref().and_then(|sd| sd.repo.as_ref())),
    ) {
        let a_type = source
            .alt_source
            .as_ref()
            .map(|sd| sd.kind.as_str())
            .unwrap_or("github_release");
        if let Ok(alt_meta) = downloader.fetch_source(alt, a_type, prerelease).await {
            let alt_asset = crate::core::downloader::select_asset(
                &alt_meta.assets,
                &blacklist,
                &preferred_assets,
            )
            .cloned();
            if alt_asset.is_some() {
                meta = alt_meta;
                asset_opt = alt_asset;
            }
        }
    }

    // Suffix Fallback: if still no asset matches our extensions, but assets is not empty, use the first one
    let asset = match asset_opt {
        Some(a) => a,
        None => {
            if let Some(first) = meta.assets.first() {
                first.clone()
            } else {
                return Err(format!("No valid asset found for {}", id));
            }
        }
    };

    let asset_name = crate::core::utils::safe_file_name(&asset.name).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(temp_dir).map_err(|e| e.to_string())?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| format!("Unable to create install transaction ID: {error}"))?
        .as_nanos();
    let tmp_path = crate::core::utils::safe_join(
        temp_dir,
        &crate::core::utils::safe_relative_path(&format!(
            ".switch-sd-mgr-download-{nonce}-{asset_name}"
        ))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    emit_progress(
        app,
        "update",
        format!("Downloading {}", asset.name),
        Some(id.clone()),
        Some(index + 1),
        Some(total),
    );

    let hash_res = downloader
        .download_file(&asset.browser_download_url, &tmp_path)
        .await;
    let hash = match hash_res {
        Ok(hash) => hash,
        Err(error) => {
            if tmp_path.exists()
                && let Err(cleanup_error) = std::fs::remove_file(&tmp_path)
            {
                return Err(format!(
                    "{error}; temporary download cleanup also failed: {cleanup_error}"
                ));
            }
            return Err(error.to_string());
        }
    };
    verify_asset_hash(&asset, &hash, &tmp_path)?;

    let rcm_root = state.config_mgr.lock().unwrap().rcm_root.clone();
    std::fs::create_dir_all(&rcm_root).map_err(|e| e.to_string())?;
    let rcm_root = rcm_root.canonicalize().map_err(|e| e.to_string())?;
    let mut old_files: Vec<std::path::PathBuf> = manifest_mgr
        .get_files(&id)
        .into_iter()
        .map(|p| {
            crate::core::utils::resolve_manifest_path(
                &p.to_string_lossy(),
                &sd_root,
                Some(&rcm_root),
            )
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    // A file that another installed package also tracks is shared: updating this package must
    // never delete it as obsolete.
    let shared: std::collections::HashSet<std::path::PathBuf> = manifest_mgr
        .data
        .entries
        .iter()
        .filter(|(other, _)| other.as_str() != id.as_str())
        .flat_map(|(_, entry)| entry.files.iter())
        .filter_map(|file| {
            crate::core::utils::resolve_manifest_path(file, &sd_root, Some(&rcm_root)).ok()
        })
        .collect();
    old_files.retain(|file| !shared.contains(file));
    // Files the package owns that the new release may no longer ship: purged by the install
    // transaction, after a copy is saved to `<id>.bak-<timestamp>` on the card.
    let clean_files = match &source.clean_paths {
        Some(paths) => crate::core::cleaninstall::expand_clean_paths(&sd_root, paths)
            .map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    for file in &clean_files {
        if !old_files.contains(file) {
            old_files.push(file.clone());
        }
    }

    let stage_root = crate::core::utils::safe_join(
        temp_dir,
        &crate::core::utils::safe_relative_path(&format!(
            ".switch-sd-mgr-install-stage-{index}-{nonce}"
        ))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if stage_root.exists() {
        std::fs::remove_dir_all(&stage_root).map_err(|e| e.to_string())?;
    }
    let stage_sd_root = stage_root.join("sd");
    let stage_rcm_root = stage_root.join("rcmloader");
    std::fs::create_dir_all(&stage_sd_root).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&stage_rcm_root).map_err(|e| e.to_string())?;
    let stage_sd_root = stage_sd_root.canonicalize().map_err(|e| e.to_string())?;
    let stage_rcm_root = stage_rcm_root.canonicalize().map_err(|e| e.to_string())?;

    let mut tracked_files = Vec::new();
    let name_lower = asset.name.to_lowercase();

    let extract_res = if name_lower.ends_with(".zip") {
        emit_progress(
            app,
            "update",
            format!("Extracting {} to SD", asset.name),
            Some(id.clone()),
            Some(index + 1),
            Some(total),
        );
        archive_handler.extract_zip(&tmp_path, &stage_sd_root, &blacklist)
    } else {
        let install_to = if let Some(dir) = &source.install_dir {
            state
                .config_mgr
                .lock()
                .unwrap()
                .resolve_target_path_checked(dir)
                .map_err(|e| e.to_string())?
        } else {
            let ext = format!(".{}", asset.name.split('.').next_back().unwrap_or(""));
            smart_paths
                .get(&ext)
                .cloned()
                .map(|p| {
                    state
                        .config_mgr
                        .lock()
                        .unwrap()
                        .resolve_target_path_checked(&p)
                        .map_err(|e| e.to_string())
                })
                .transpose()?
                .unwrap_or_else(|| sd_root.to_path_buf())
        };
        let relative_dir = install_to
            .strip_prefix(&sd_root)
            .map_err(|_| format!("Install path for {} is outside the SD target", source.name))?;
        let destination_dir = if relative_dir.as_os_str().is_empty() {
            stage_sd_root.clone()
        } else {
            let relative = crate::core::utils::safe_relative_path(&relative_dir.to_string_lossy())
                .map_err(|e| e.to_string())?;
            crate::core::utils::safe_join(&stage_sd_root, &relative).map_err(|e| e.to_string())?
        };
        emit_progress(
            app,
            "update",
            format!("Installing {} to {}", asset.name, install_to.display()),
            Some(id.clone()),
            Some(index + 1),
            Some(total),
        );
        archive_handler
            .install_single_file(&tmp_path, &destination_dir, Some(&asset_name))
            .map(|p| vec![p])
    };

    let extracted_files = match extract_res {
        Ok(files) => files,
        Err(error) => {
            if tmp_path.exists()
                && let Err(cleanup_error) = std::fs::remove_file(&tmp_path)
            {
                return Err(format!(
                    "{error}; temporary download cleanup also failed: {cleanup_error}"
                ));
            }
            return Err(error.to_string());
        }
    };
    tracked_files.extend(extracted_files);

    if let Some(patterns) = &source.extra_assets {
        let extras = stage_extra_assets(
            state,
            &downloader,
            crate::core::downloader::select_extra_assets(&meta.assets, patterns, &asset),
            ExtraAssetContext {
                temp_dir,
                nonce,
                smart_paths,
                sd_root: &sd_root,
                stage_sd_root: &stage_sd_root,
                archive_handler,
            },
            app,
        )
        .await;
        match extras {
            Ok(files) => tracked_files.extend(files),
            Err(error) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(error);
            }
        }
    }

    let stage_payload_mgr = payload_mgr.with_roots(stage_sd_root.clone(), stage_rcm_root.clone());
    let mut mirrored_files = Vec::new();
    for f in &tracked_files {
        let extra = stage_payload_mgr
            .process_file(f, source.payload_info.as_ref())
            .map_err(|e| e.to_string())?;
        if !extra.is_empty() {
            emit_progress(
                app,
                "update",
                format!("Mirroring boot bins for {}", source.name),
                Some(id.clone()),
                Some(index + 1),
                Some(total),
            );
        }
        mirrored_files.extend(extra);
    }
    tracked_files.extend(mirrored_files);
    tracked_files.sort();
    tracked_files.dedup();

    // Keep the user's settings in config files the release also ships (new options still arrive).
    let merge_notes =
        crate::core::inimerge::merge_staged_files(&tracked_files, &stage_sd_root, &sd_root)
            .map_err(|e| e.to_string())?;
    for note in &merge_notes {
        emit_progress(
            app,
            "update",
            format!("Config merged: {note}"),
            Some(id.clone()),
            Some(index + 1),
            Some(total),
        );
    }

    state
        .config_mgr
        .lock()
        .unwrap()
        .apply_custom_overrides_to_staged(&tracked_files, &stage_sd_root)
        .map_err(|e| e.to_string())?;

    let mut staged_to_live = Vec::new();
    for staged_file in &tracked_files {
        let (stage_root_for_file, live_root) = if staged_file.starts_with(&stage_sd_root) {
            (&stage_sd_root, sd_root.as_path())
        } else if staged_file.starts_with(&stage_rcm_root) {
            (&stage_rcm_root, rcm_root.as_path())
        } else {
            return Err(format!(
                "Staged file is outside both staging roots: {}",
                staged_file.display()
            ));
        };
        let relative = staged_file
            .strip_prefix(stage_root_for_file)
            .map_err(|e| e.to_string())?;
        let relative = crate::core::utils::safe_relative_path(&relative.to_string_lossy())
            .map_err(|e| e.to_string())?;
        let destination =
            crate::core::utils::safe_join(live_root, &relative).map_err(|e| e.to_string())?;
        staged_to_live.push((staged_file.clone(), destination));
    }

    let live_files: Vec<std::path::PathBuf> = staged_to_live
        .iter()
        .map(|(_, destination)| destination.clone())
        .collect();
    let manifest_files = logical_manifest_paths(&live_files, &sd_root, &rcm_root)?;
    let config_paths = state
        .config_mgr
        .lock()
        .unwrap()
        .config_paths_for_package(&id)
        .map_err(|e| e.to_string())?;
    let upstream_notes = std::sync::Mutex::new(Vec::<String>::new());
    // A package that previously installed a sysmodule program must install one again; deleting
    // it as "obsolete" would silently break the sysmodule (for example sys-patch).
    let lost = crate::core::utils::lost_sysmodule_binaries(&old_files, &live_files);
    if !lost.is_empty() {
        return Err(format!(
            "Refusing to install {}: it would delete sysmodule program(s) without replacing them: {}",
            source.name,
            lost.iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if crate::core::utils::suspicious_shrink(old_files.len(), live_files.len()) {
        return Err(format!(
            "Refusing to install {}: it would remove {} of its {} previously installed files while installing only {}. A different release asset was probably chosen; set asset_pattern for this source.",
            source.name,
            old_files.iter().filter(|f| !live_files.contains(f)).count(),
            old_files.len(),
            live_files.len()
        ));
    }
    // Apps a package installed earlier but no longer ships are kept (and reported), not deleted.
    let kept_apps: Vec<std::path::PathBuf> = old_files
        .iter()
        .filter(|file| {
            !live_files.contains(file)
                && file.is_file()
                && crate::core::utils::is_homebrew_app(file)
        })
        .cloned()
        .collect();
    if !kept_apps.is_empty() {
        old_files.retain(|file| !kept_apps.contains(file));
        emit_progress(
            app,
            "update",
            format!(
                "Kept {} app(s) that {} no longer ships: {}",
                kept_apps.len(),
                source.name,
                kept_apps
                    .iter()
                    .filter_map(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Some(id.clone()),
            Some(index + 1),
            Some(total),
        );
    }
    // Everything this update removes (obsolete files and clean paths) is saved first, so nothing
    // an update deletes is unrecoverable.
    let removed: Vec<std::path::PathBuf> = old_files
        .iter()
        .filter(|file| !live_files.contains(file) && file.is_file() && file.starts_with(&sd_root))
        .cloned()
        .collect();
    if !removed.is_empty() {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        if let Some(folder) =
            crate::core::cleaninstall::snapshot_files(&sd_root, &removed, &id, &stamp)
                .map_err(|e| e.to_string())?
        {
            emit_progress(
                app,
                "update",
                format!(
                    "Saved {} file(s) that this update of {} removes to {}",
                    removed.len(),
                    source.name,
                    folder.display()
                ),
                Some(id.clone()),
                Some(index + 1),
                Some(total),
            );
        }
    }
    crate::core::install::commit_install(
        crate::core::install::InstallCommit {
            staged_files: &staged_to_live,
            obsolete_files: &old_files,
            config_paths: &config_paths,
            work_dir: temp_dir,
            id: id.clone(),
            version: meta.tag_name.clone(),
            manifest_files,
            hash: Some(hash),
            source_repo: meta.repo.clone(),
        },
        manifest_mgr,
        || {
            let notes = state
                .config_mgr
                .lock()
                .unwrap()
                .enforce_config_defaults_for_package(&id)?;
            *upstream_notes.lock().unwrap() = notes;
            Ok(())
        },
    )
    .map_err(|error| error.to_string())?;
    for note in upstream_notes.into_inner().unwrap_or_default() {
        emit_progress(
            app,
            "update",
            note,
            Some(id.clone()),
            Some(index + 1),
            Some(total),
        );
    }
    if let Err(error) = std::fs::remove_dir_all(&stage_root) {
        emit_progress(
            app,
            "update_warning",
            format!(
                "Installation succeeded, but staging cleanup failed for {}: {error}",
                source.name
            ),
            Some(id.clone()),
            Some(index + 1),
            Some(total),
        );
    }
    if let Err(error) = std::fs::remove_file(&tmp_path) {
        emit_progress(
            app,
            "update_warning",
            format!(
                "Installation succeeded, but temporary download cleanup failed for {}: {error}",
                source.name
            ),
            Some(id),
            Some(index + 1),
            Some(total),
        );
    }

    Ok(())
}

pub async fn run_update_logic_with_progress(
    state: &AppState,
    ids: Vec<String>,
    app: Option<&tauri::AppHandle>,
) -> Result<String, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    use crate::core::archive::ArchiveHandler;
    use crate::core::manifest::ManifestManager;
    use crate::core::payload::PayloadManager;

    let portable_settings = current_portable_settings(state);
    let (
        sources_path,
        manifest_path,
        temp_dir,
        smart_paths,
        archive_rules,
        user_agent,
        network,
        sd_root,
        rcm_root,
        payload_settings,
    ) = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        let (sources_path, manifest_path) = source_paths(&cm, &app_config);
        let temp_dir =
            cm.resolve_data_file(app_config.paths.get("temp_dir").map(|s| s.as_str()), "temp");
        let smart_paths = app_config.smart_paths.clone();
        let archive_rules = app_config.archive_rules.clone();
        let user_agent = app_config
            .network
            .get("user_agent")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        (
            sources_path,
            manifest_path,
            temp_dir,
            smart_paths,
            archive_rules,
            user_agent,
            app_config.network.clone(),
            cm.sd_root.clone(),
            cm.rcm_root.clone(),
            crate::core::payload::PayloadOutputSettings {
                enabled: portable_settings.payload_output_enabled,
                naming_template: portable_settings.payload_naming_template.clone(),
            },
        )
    };
    {
        let cm = state.config_mgr.lock().unwrap();
        for root in [&cm.sd_root, &cm.rcm_root, &cm.data_root] {
            std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        }
        crate::core::transaction::FileTransaction::recover_pending(
            &temp_dir,
            &[&cm.sd_root, &cm.rcm_root, &cm.data_root],
        )
        .map_err(|e| format!("Pending install recovery failed: {e}"))?;
    }
    let sources = load_sources_file(&sources_path)?;
    let source_map: HashMap<String, Source> =
        sources.into_iter().map(|s| (s.id.clone(), s)).collect();
    let mut manifest_mgr = ManifestManager::new(manifest_path).map_err(|e| e.to_string())?;
    let archive_handler = ArchiveHandler::new(
        archive_rules.valid_tops,
        archive_rules.global_blacklist,
        archive_rules.allowed_root_exts,
        archive_rules.skip_root_stems,
    );
    let payload_mgr = PayloadManager::new(sd_root.clone(), rcm_root.clone(), payload_settings);
    let mut planned_sources = Vec::new();
    for id in ids {
        let source = source_map
            .get(&id)
            .ok_or(format!("Source {} not found", id))?
            .clone();
        planned_sources.push(source);
    }
    sort_sources_for_install(&mut planned_sources);
    let total = planned_sources.len();

    let mut failed_installs = Vec::new();
    let mut successful_installs = 0usize;

    for (index, source) in planned_sources.into_iter().enumerate() {
        let id = source.id.clone();
        if let Err(e) = install_single_source(
            state,
            &source,
            index,
            total,
            user_agent.as_deref(),
            &network,
            &temp_dir,
            &sd_root,
            &smart_paths,
            &archive_handler,
            &payload_mgr,
            &mut manifest_mgr,
            app,
        )
        .await
        {
            let error_msg = format!("Failed to install {}: {}", source.name, e);
            emit_progress(
                app,
                "update_error",
                &error_msg,
                Some(id.clone()),
                Some(index + 1),
                Some(total),
            );
            let requires_recovery = e.contains("recovery required");
            failed_installs.push(error_msg);
            if requires_recovery {
                break;
            }
        } else {
            successful_installs += 1;
            emit_progress(
                app,
                "update_success",
                format!("Successfully installed {}", source.name),
                Some(id.clone()),
                Some(index + 1),
                Some(total),
            );
            let tag_name = manifest_mgr
                .data
                .entries
                .get(&id)
                .map(|e| e.version.clone())
                .unwrap_or_default();
            update_cache_on_success(state, &id, &tag_name);
        }
    }
    // Custom overrides for each installed package are applied in staging.
    // A separate, explicit sync action applies unrelated overrides; never mutate
    // a failed package after its rollback by performing an unconditional sync.

    if !failed_installs.is_empty() {
        return Err(format!(
            "Completed {}/{} updates. Failed: {}",
            successful_installs,
            total,
            failed_installs.join("; ")
        ));
    }

    let flagged = crate::core::ovlcheck::flagged_in_sd(&sd_root);
    if flagged.is_empty() {
        Ok("Batch Update Complete".into())
    } else {
        Ok(format!(
            "Batch Update Complete. Warning: Ultrahand will list these overlays as incompatible with Atmosphere 1.10+: {}",
            flagged.join(", ")
        ))
    }
}

pub async fn run_remote_update_logic_with_progress(
    state: &AppState,
    ids: Vec<String>,
    remote_root: String,
    app: Option<&tauri::AppHandle>,
) -> Result<String, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    use crate::core::archive::ArchiveHandler;

    let (sources_path, temp_dir, smart_paths, archive_rules, user_agent, network, sd_root) = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        let (sources_path, _) = source_paths(&cm, &app_config);
        let temp_dir =
            cm.resolve_data_file(app_config.paths.get("temp_dir").map(|s| s.as_str()), "temp");
        let smart_paths = app_config.smart_paths.clone();
        let archive_rules = app_config.archive_rules.clone();
        let user_agent = app_config
            .network
            .get("user_agent")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        (
            sources_path,
            temp_dir,
            smart_paths,
            archive_rules,
            user_agent,
            app_config.network.clone(),
            cm.sd_root.clone(),
        )
    };

    let sources = load_sources_file(&sources_path)?;
    let source_map: HashMap<String, Source> = sources
        .into_iter()
        .map(|source| (source.id.clone(), source))
        .collect();
    let archive_handler = ArchiveHandler::new(
        archive_rules.valid_tops,
        archive_rules.global_blacklist,
        archive_rules.allowed_root_exts,
        archive_rules.skip_root_stems,
    );

    let mut planned_sources = Vec::new();
    for id in ids {
        planned_sources.push(
            source_map
                .get(&id)
                .ok_or_else(|| format!("Source {} not found", id))?
                .clone(),
        );
    }
    sort_sources_for_install(&mut planned_sources);
    let total = planned_sources.len();
    let remote_root = if remote_root.trim().is_empty() {
        "/".to_string()
    } else {
        let normalized = remote_root.replace('\\', "/");
        if normalized.starts_with('/') {
            normalized
        } else {
            format!("/{}", normalized.trim_start_matches('/'))
        }
    };

    for (index, source) in planned_sources.into_iter().enumerate() {
        let downloader = crate::core::downloader::Downloader::from_network_config(
            user_agent.as_deref(),
            &network,
        )
        .map_err(|e| e.to_string())?;
        let source_id = source.id.clone();
        let prerelease = source
            .prerelease
            .or(source
                .source
                .as_ref()
                .and_then(|descriptor| descriptor.prerelease))
            .unwrap_or(false);
        let blacklist = source
            .blacklist
            .clone()
            .or_else(|| {
                source
                    .source
                    .as_ref()
                    .and_then(|descriptor| descriptor.blacklist.clone())
            })
            .unwrap_or_default();
        emit_progress(
            app,
            "ssh",
            format!(
                "Preparing SSH transfer for {}/{}: {}",
                index + 1,
                total,
                source.name
            ),
            Some(source_id.clone()),
            Some(index + 1),
            Some(total),
        );

        let repo = source
            .github_repo
            .as_ref()
            .or(source
                .source
                .as_ref()
                .and_then(|descriptor| descriptor.repo.as_ref()))
            .ok_or_else(|| format!("No repo configured for {}", source_id))?;
        let alt_repo = source
            .alt_github_repo
            .as_ref()
            .or(source
                .alt_source
                .as_ref()
                .and_then(|descriptor| descriptor.repo.as_ref()))
            .map(|value| value.as_str());
        let source_type = source
            .source
            .as_ref()
            .map(|descriptor| descriptor.kind.as_str())
            .unwrap_or("github_release");
        let alt_type = source
            .alt_source
            .as_ref()
            .map(|descriptor| descriptor.kind.as_str());
        let metadata = downloader
            .get_release_metadata(repo, alt_repo, source_type, alt_type, prerelease)
            .await
            .map_err(|e: anyhow::Error| e.to_string())?;

        let preferred_assets = source.asset_pattern.clone().unwrap_or_default();
        let asset =
            crate::core::downloader::select_asset(&metadata.assets, &blacklist, &preferred_assets)
                .ok_or_else(|| format!("No valid asset found for {}", source_id))?;

        let asset_name =
            crate::core::utils::safe_file_name(&asset.name).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
        let downloads_root = crate::core::utils::safe_join(
            &temp_dir,
            &crate::core::utils::safe_relative_path("ssh_downloads").map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let stage_base = crate::core::utils::safe_join(
            &temp_dir,
            &crate::core::utils::safe_relative_path("ssh_stage").map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&downloads_root).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&stage_base).map_err(|e| e.to_string())?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| format!("Unable to create SSH transfer ID: {error}"))?
            .as_nanos();
        let tmp_path = crate::core::utils::safe_join(
            &downloads_root,
            &crate::core::utils::safe_relative_path(&asset_name).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let stage_root = crate::core::utils::safe_join(
            &stage_base,
            &crate::core::utils::safe_relative_path(&format!("{source_id}-{nonce}"))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&stage_root).map_err(|e| e.to_string())?;

        emit_progress(
            app,
            "ssh",
            format!("Downloading {} for remote transfer", asset.name),
            Some(source_id.clone()),
            Some(index + 1),
            Some(total),
        );
        let hash = downloader
            .download_file(&asset.browser_download_url, &tmp_path)
            .await
            .map_err(|e| e.to_string())?;
        verify_asset_hash(asset, &hash, &tmp_path)?;

        if asset.name.to_lowercase().ends_with(".zip") {
            archive_handler
                .extract_zip(&tmp_path, &stage_root, &blacklist)
                .map_err(|e| e.to_string())?;
        } else {
            let install_to = if let Some(dir) = &source.install_dir {
                state
                    .config_mgr
                    .lock()
                    .unwrap()
                    .resolve_target_path_checked(dir)
                    .map_err(|e| e.to_string())?
            } else {
                let extension = format!(".{}", asset.name.split('.').next_back().unwrap_or(""));
                smart_paths
                    .get(&extension)
                    .map(|path| {
                        state
                            .config_mgr
                            .lock()
                            .unwrap()
                            .resolve_target_path_checked(path)
                            .map_err(|e| e.to_string())
                    })
                    .transpose()?
                    .unwrap_or_else(|| sd_root.clone())
            };
            let relative_dir = install_to.strip_prefix(&sd_root).map_err(|_| {
                format!("Install path for {} is outside the SD target", source.name)
            })?;
            let relative_dir =
                crate::core::utils::safe_relative_path(&relative_dir.to_string_lossy())
                    .map_err(|e| e.to_string())?;
            let destination_dir = crate::core::utils::safe_join(&stage_root, &relative_dir)
                .map_err(|e| e.to_string())?;
            archive_handler
                .install_single_file(&tmp_path, &destination_dir, Some(&asset.name))
                .map_err(|e| e.to_string())?;
        }

        emit_progress(
            app,
            "ssh",
            format!("Uploading {} to {}", source.name, remote_root),
            Some(source_id.clone()),
            Some(index + 1),
            Some(total),
        );
        let uploaded_count = {
            let session = state.ssh_session.lock().unwrap();
            let manager = session.as_ref().ok_or("Not connected")?;
            manager
                .upload_tree(&stage_root, &remote_root)
                .map_err(|e: anyhow::Error| e.to_string())?
                .len()
        };
        emit_progress(
            app,
            "ssh",
            format!("Transferred {} file(s) for {}", uploaded_count, source.name),
            Some(source_id.clone()),
            Some(index + 1),
            Some(total),
        );

        if let Err(error) = std::fs::remove_file(&tmp_path) {
            emit_progress(
                app,
                "ssh_warning",
                format!(
                    "Remote transfer completed, but temporary download cleanup failed for {}: {error}",
                    source.name
                ),
                Some(source_id.clone()),
                Some(index + 1),
                Some(total),
            );
        }
        if let Err(error) = std::fs::remove_dir_all(&stage_root) {
            emit_progress(
                app,
                "ssh_warning",
                format!(
                    "Remote transfer completed, but staging cleanup failed for {}: {error}",
                    source.name
                ),
                Some(source_id),
                Some(index + 1),
                Some(total),
            );
        }
    }

    Ok("Remote transfer complete. Local manifest was not modified.".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    use crate::core::config::{AppConfig, ArchiveRules, ConfigManager, normalize_drive_path};
    use crate::core::downloader::Downloader;
    use std::env;

    let exe_dir = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    // A portable package keeps its files beside the program; a development run or an installed app (whose
    // folder may be read-only) keeps them in the per-user app-data folder (core::userdata).
    let layout = crate::core::userdata::Layout::resolve(
        &exe_dir,
        crate::core::userdata::per_user_dir().as_deref(),
    );
    let legacy_settings_path = layout
        .base
        .join(crate::core::userdata::LEGACY_SETTINGS_FILE);
    let p_settings_path = layout.settings_path.clone();
    let mut workspace_root = layout.workspace_root.clone();
    let mut data_root = layout.data_root.clone();
    let mut sd_root = layout.sd_root.clone();
    let mut rcm_root = layout.rcm_root.clone();
    let mut custom_stuff_root = layout.custom_stuff_root.clone();

    let settings_to_read = if p_settings_path.exists() {
        Some(p_settings_path.clone())
    } else if legacy_settings_path.exists() {
        Some(legacy_settings_path.clone())
    } else {
        None
    };

    if let Some(settings_path) = settings_to_read
        && let Ok(content) = std::fs::read_to_string(&settings_path)
        && let Ok(settings) = serde_json::from_str::<PortableSettings>(&content)
    {
        workspace_root = settings.workspace_root;
        data_root = settings.data_root;
        sd_root = normalize_drive_path(settings.sd_root);
        rcm_root = normalize_drive_path(settings.rcm_root);
        custom_stuff_root = settings.custom_stuff_root;
        let _ = write_portable_settings(
            &p_settings_path,
            &PortableSettings {
                workspace_root: workspace_root.clone(),
                data_root: data_root.clone(),
                sd_root: sd_root.clone(),
                rcm_root: rcm_root.clone(),
                custom_stuff_root: custom_stuff_root.clone(),
                theme: settings.theme.clone(),
                payload_output_enabled: settings.payload_output_enabled,
                payload_naming_template: settings.payload_naming_template.clone(),
                walkthrough_completed: settings.walkthrough_completed,
                backup_before_config_apply: settings.backup_before_config_apply,
                update_check: settings.update_check,
                online_names: settings.online_names,
            },
        );
    }

    // A data folder that is missing its reviewed public configs gets them from the copies compiled into the
    // program (never overwriting a file). Best effort: the app still starts when the folder cannot be written.
    if let Err(error) = crate::core::userdata::seed_data_dir(&data_root) {
        eprintln!("Could not prepare the data folder: {error}");
    }
    // The engine finds the key file in the app's own workspace (`<workspace>/keys/prod.keys`), whatever folder the app was started from.
    crate::core::keyfile::set_workspace_hint(workspace_root.clone());
    let config_mgr = ConfigManager::new(
        workspace_root,
        Some(data_root),
        Some(sd_root),
        Some(rcm_root),
        Some(custom_stuff_root),
    );
    let app_config = config_mgr.load_app_config().unwrap_or_else(|_| AppConfig {
        paths: HashMap::new(),
        network: HashMap::new(),
        smart_paths: HashMap::new(),
        archive_rules: ArchiveRules {
            valid_tops: vec![],
            global_blacklist: vec![],
            allowed_root_exts: vec![],
            skip_root_stems: vec![],
        },
    });
    let downloader = match Downloader::from_network_config(
        app_config
            .network
            .get("user_agent")
            .and_then(|v| v.as_str()),
        &app_config.network,
    ) {
        Ok(downloader) => downloader,
        Err(error) => {
            eprintln!("Unable to initialize the network client: {error}");
            return;
        }
    };

    let startup_settings_path = p_settings_path.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            // Our own code logs at info; every other crate (the FAT library logs every cluster read at
            // trace level) only at warn, so the log stays readable.
            tauri_plugin_log::Builder::default()
                .level(tauri_plugin_log::log::LevelFilter::Warn)
                .level_for(
                    "switch_sd_mgr_lib",
                    tauri_plugin_log::log::LevelFilter::Info,
                )
                .level_for("switch_sd_mgr", tauri_plugin_log::log::LevelFilter::Info)
                .build(),
        )
        .manage(AppState {
            operation: tokio::sync::Mutex::new(()),
            ssh_session: Mutex::new(None),
            downloader: Mutex::new(downloader),
            config_mgr: Mutex::new(config_mgr),
            app_config: Mutex::new(app_config),
            portable_settings_path: p_settings_path,
            cached_updates: Mutex::new(None),
        })
        .setup(move |app| {
            start_update_check(app.handle().clone(), startup_settings_path);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::paths::cmd_get_paths,
            commands::keys::cmd_keys_status,
            commands::setup::cmd_setup_status,
            commands::care::cmd_care_cards,
            commands::care::cmd_care_status,
            commands::care::cmd_care_plan,
            commands::care::cmd_care_build,
            commands::care::cmd_care_apply,
            commands::care::cmd_care_verify,
            commands::care::cmd_care_undo,
            commands::care::cmd_care_runs,
            commands::care::cmd_boot_menu_status,
            commands::care::cmd_boot_menu_plan,
            commands::care::cmd_boot_menu_apply,
            commands::care::cmd_boot_menu_undo,
            commands::care::cmd_firmware_latest,
            commands::care::cmd_firmware_fetch,
            commands::care::cmd_firmware_place,
            commands::care::cmd_emummc_firmware,
            commands::care::cmd_emummc_restore,
            commands::care::cmd_emummc_backups,
            commands::care::cmd_icon_get,
            commands::care::cmd_catalog_list,
            commands::setup::cmd_setup_keys_folder,
            commands::paths::cmd_set_paths,
            commands::paths::cmd_list_local_dir,
            commands::paths::cmd_local_delete_item,
            commands::paths::cmd_local_create_directory,
            commands::ui::cmd_get_ui_settings,
            commands::ui::cmd_set_ui_settings,
            commands::app_update::cmd_app_update_check,
            commands::app_update::cmd_app_update_apply,
            commands::blacklist::cmd_get_global_blacklist,
            commands::blacklist::cmd_set_global_blacklist,
            commands::updates::cmd_check_updates,
            commands::updates::cmd_get_cached_updates,
            commands::updates::cmd_get_install_plan,
            commands::updates::cmd_run_update,
            commands::updates::cmd_run_remote_update,
            commands::updates::cmd_sync_custom_stuff,
            commands::updates::cmd_run_post_install_actions,
            commands::configs::cmd_backup_config_file,
            commands::configs::cmd_list_configs,
            commands::configs::cmd_get_config,
            commands::configs::cmd_update_config,
            commands::configs::cmd_get_raw_config,
            commands::configs::cmd_save_raw_config,
            commands::configs::cmd_enforce_defaults,
            commands::games::cmd_games_cards,
            commands::games::cmd_games_helper_status,
            commands::games::cmd_games_operation,
            commands::games::cmd_games_cancel,
            commands::games::cmd_games_installed,
            commands::games::cmd_games_title_names,
            commands::games::cmd_games_title_detail,
            commands::games::cmd_games_install_plan,
            commands::games::cmd_games_install_build,
            commands::games::cmd_games_uninstall_plan,
            commands::games::cmd_games_uninstall_build,
            commands::games::cmd_games_delta_info,
            commands::games::cmd_games_delta_verify,
            commands::games::cmd_games_delta_apply,
            commands::games::cmd_games_export_nsp,
            commands::games::cmd_games_package_inspect,
            commands::games::cmd_games_sd_ls,
            commands::games::cmd_games_library_config,
            commands::games::cmd_games_library_set_config,
            commands::games::cmd_games_library_scan,
            commands::games::cmd_games_library_folders,
            commands::games::cmd_games_library_list,
            commands::games::cmd_games_library_game,
            commands::games::cmd_games_library_select,
            commands::games::cmd_games_library_plan,
            commands::games::cmd_games_icon,
            commands::games::cmd_games_move_plan,
            commands::games::cmd_games_move_build,
            commands::games::cmd_games_move_finish,
            commands::games::cmd_games_move_repair_plan,
            commands::games::cmd_games_move_repair_build,
            commands::games::cmd_games_card_health,
            commands::games::cmd_games_firmware_status,
            commands::games::cmd_games_firmware_plan,
            commands::games::cmd_games_undo_files,
            commands::games::cmd_games_undo,
            commands::games::cmd_games_fix_plan,
            commands::games::cmd_games_clone_plan,
            commands::games::cmd_games_fix_build,
            commands::games::cmd_games_uninstall_bulk_plan,
            commands::games::cmd_games_uninstall_bulk_build,
            commands::games::cmd_games_uninstall_finish,
            commands::games::cmd_queue_list,
            commands::games::cmd_queue_add_install,
            commands::games::cmd_queue_add_uninstall,
            commands::games::cmd_queue_add_move,
            commands::games::cmd_queue_clear,
            commands::games::cmd_queue_run,
            commands::homebrew::cmd_get_installed_homebrew,
            commands::homebrew::cmd_get_icon,
            commands::homebrew::cmd_check_integrity,
            commands::homebrew::cmd_uninstall_homebrew,
            commands::homebrew::cmd_uninstall_homebrew_bulk,
            commands::workspace::cmd_validate_workspace,
            commands::workspace::cmd_reset_manifest,
            commands::workspace::cmd_wipe_sd,
            commands::sources::cmd_list_sources,
            commands::sources::cmd_get_sources_raw,
            commands::sources::cmd_save_sources_raw,
            commands::sources::cmd_add_source,
            commands::sources::cmd_update_source,
            commands::sources::cmd_delete_source,
            commands::sources::cmd_bulk_delete_sources,
            commands::sources::cmd_reorder_sources,
            commands::sources::cmd_parse_source_url,
            commands::paths::cmd_detect_storage_targets,
            commands::paths::cmd_open_path_in_file_manager,
            commands::paths::cmd_eject_storage_target,
            commands::paths::cmd_open_external,
            commands::sources::cmd_restore_default_sources,
            commands::sources::cmd_import_sources_file,
            commands::ssh::ssh_connect,
            commands::ssh::ssh_read_config,
            commands::ssh::ssh_write_config,
            commands::ssh::ssh_list_dir,
            commands::ssh::ssh_delete_item,
            commands::ssh::ssh_create_directory,
            commands::ssh::ssh_upload_file,
            commands::ssh::ssh_download_file,
            commands::configs::cmd_get_raw_config_payload,
            commands::configs::cmd_create_config_file,
            commands::utilities::cmd_write_bootlogo,
            commands::utilities::cmd_test_telemetry_blocks,
            commands::utilities::cmd_benchmark_storage,
            commands::utilities::cmd_validate_retroarch_bios,
            commands::utilities::cmd_preflight_scan,
            commands::sysmodules::cmd_list_sysmodules,
            commands::sysmodules::cmd_toggle_sysmodule,
            commands::utilities::cmd_backup_sd,
            commands::utilities::cmd_restore_sd,
            commands::utilities::cmd_preview_sd_restore
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|error| eprintln!("Error while running Tauri application: {error}"));
}

#[cfg(test)]
mod update_check_tests {
    use super::*;

    #[test]
    fn the_start_up_update_check_is_on_unless_the_setting_says_no() {
        // Missing key, empty or unreadable settings: on (it only reads release information).
        assert!(update_check_enabled("{}"));
        assert!(update_check_enabled(""));
        assert!(update_check_enabled("not json"));
        assert!(update_check_enabled(r#"{"update_check": true}"#));
        assert!(!update_check_enabled(r#"{"update_check": false}"#));
        // The whole settings file keeps working, and old files without the key read as on.
        let full = r#"{"workspace_root":"/w","data_root":"/d","sd_root":"/s","rcm_root":"/r","custom_stuff_root":"/c"}"#;
        let parsed: PortableSettings = serde_json::from_str(full).unwrap();
        assert!(parsed.update_check);
        assert!(update_check_enabled(full));
        let off = full.replace('}', r#","update_check":false}"#);
        assert!(!update_check_enabled(&off));
        assert!(
            !serde_json::from_str::<PortableSettings>(&off)
                .unwrap()
                .update_check
        );
    }
    #[test]
    fn looking_names_up_online_is_off_unless_the_setting_says_yes() {
        let full = r#"{"workspace_root":"/w","data_root":"/d","sd_root":"/s","rcm_root":"/r","custom_stuff_root":"/c"}"#;
        let parsed: PortableSettings = serde_json::from_str(full).unwrap();
        assert!(
            !parsed.online_names,
            "an old settings file never turns a network lookup on"
        );
        let on = full.replace('}', r#","online_names":true}"#);
        assert!(
            serde_json::from_str::<PortableSettings>(&on)
                .unwrap()
                .online_names
        );
        assert!(!UiSettingsUpdate::default().online_names.unwrap_or(false));
    }
}
