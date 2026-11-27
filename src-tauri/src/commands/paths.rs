// ./src-tauri/src/commands/paths.rs
//! Domain-specific controller for Switch environment manager commands related to paths.
//! Operational Notes: Included as a sub-module of the tauri command router.
use crate::core::storage::DetectedStorageTarget;
use crate::*;
use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;

fn is_protected_user_data_path(
    config_mgr: &crate::core::config::ConfigManager,
    path: &Path,
) -> bool {
    [&config_mgr.sd_root, &config_mgr.rcm_root]
        .into_iter()
        .any(|root| {
            root.canonicalize().is_ok_and(|root| {
                path.strip_prefix(root)
                    .is_ok_and(crate::core::utils::is_protected_sd_path)
            })
        })
}

#[tauri::command]
pub async fn cmd_detect_storage_targets() -> Result<Vec<DetectedStorageTarget>, String> {
    Ok(crate::core::storage::detect_storage_targets())
}

#[tauri::command]
pub async fn cmd_open_path_in_file_manager(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let allowed = {
        let cm = state.config_mgr.lock().unwrap();
        cm.validate_local_path(std::path::Path::new(&path)).is_ok()
    } || crate::core::storage::detect_storage_targets()
        .iter()
        .any(|target| target.path == path);
    if !allowed {
        return Err(
            "Path is outside the configured workspace or detected storage targets".to_string(),
        );
    }
    crate::core::storage::open_in_file_manager(&path)
}

#[tauri::command]
pub async fn cmd_eject_storage_target(path: String) -> Result<(), String> {
    let detected = crate::core::storage::detect_storage_targets();
    if !detected
        .iter()
        .any(|target| target.path == path && target.can_eject)
    {
        return Err("Only detected ejectable storage targets can be ejected".to_string());
    }
    crate::core::storage::eject_storage_target(&path)
}

#[tauri::command]
pub async fn cmd_open_external(url: String) -> Result<(), String> {
    open_external_url(&url)
}

#[tauri::command]
pub async fn cmd_get_paths(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let cm = state.config_mgr.lock().unwrap();
    let paths = cm.workspace_paths();
    Ok(serde_json::json!({
        "workspace_root": paths.workspace_root,
        "data_root": paths.data_root,
        "custom_stuff": paths.custom_stuff_root,
        "custom_stuff_root": paths.custom_stuff_root,
        "sd_root": paths.sd_root,
        "rcm_root": paths.rcm_root,
        "boot_bin_root": paths.rcm_root,
        "target_mode": active_target_mode(&paths),
    }))
}

#[tauri::command]
pub async fn cmd_set_paths(
    state: tauri::State<'_, AppState>,
    data_root: Option<String>,
    custom_root: Option<String>,
    sd_root: Option<String>,
    rcm_root: Option<String>,
) -> Result<(), String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let current = state.config_mgr.lock().unwrap().workspace_paths();
    let sd_normalized = sd_root
        .map(PathBuf::from)
        .map(crate::core::config::normalize_drive_path)
        .unwrap_or(current.sd_root.clone());
    let rcm_normalized = rcm_root
        .map(PathBuf::from)
        .map(crate::core::config::normalize_drive_path)
        .unwrap_or(current.rcm_root.clone());

    let updated = crate::core::config::WorkspacePaths {
        workspace_root: current.workspace_root.clone(),
        data_root: data_root
            .map(PathBuf::from)
            .unwrap_or(current.data_root.clone()),
        sd_root: sd_normalized,
        rcm_root: rcm_normalized,
        custom_stuff_root: custom_root
            .map(PathBuf::from)
            .unwrap_or(current.custom_stuff_root.clone()),
    };
    {
        let mut cm = state.config_mgr.lock().unwrap();
        cm.apply_workspace_paths(updated.clone());
    }
    if let Ok(new_cfg) = state.config_mgr.lock().unwrap().load_app_config() {
        let mut cfg = state.app_config.lock().unwrap();
        *cfg = new_cfg.clone();
        let mut dl = state.downloader.lock().unwrap();
        *dl = crate::core::downloader::Downloader::from_network_config(
            new_cfg.network.get("user_agent").and_then(|v| v.as_str()),
            &new_cfg.network,
        )
        .map_err(|e| e.to_string())?;
    }
    let mut p_settings = current_portable_settings(&state);
    p_settings.workspace_root = updated.workspace_root;
    p_settings.data_root = updated.data_root;
    p_settings.sd_root = updated.sd_root;
    p_settings.rcm_root = updated.rcm_root;
    p_settings.custom_stuff_root = updated.custom_stuff_root;
    write_portable_settings(&state.portable_settings_path, &p_settings)?;
    invalidate_updates_cache(&state);
    Ok(())
}

#[derive(serde::Serialize)]
pub struct LocalDirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[tauri::command]
pub async fn cmd_list_local_dir(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<LocalDirEntry>, String> {
    let config_mgr = state.config_mgr.lock().unwrap();
    let dir_path = config_mgr
        .validate_local_path(std::path::Path::new(&path))
        .map_err(|e| e.to_string())?;
    if !dir_path.exists() {
        return Err("Directory does not exist".to_string());
    }
    let entries = std::fs::read_dir(&dir_path).map_err(|e| e.to_string())?;
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        // Do not follow links while rendering a workspace directory. A link can
        // otherwise expose an external target through the file browser even when
        // the configured root itself is safe.
        if file_type.is_symlink() {
            continue;
        }
        let metadata = entry.metadata().map_err(|e| e.to_string())?;
        let is_dir = metadata.is_dir();
        let size = metadata.len();
        result.push(LocalDirEntry {
            name,
            path: p.to_string_lossy().into_owned(),
            is_dir,
            size,
        });
    }
    result.sort_by(|a, b| {
        if a.is_dir != b.is_dir {
            b.is_dir.cmp(&a.is_dir)
        } else {
            a.name.to_lowercase().cmp(&b.name.to_lowercase())
        }
    });
    Ok(result)
}

#[tauri::command]
pub async fn cmd_local_delete_item(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let path_obj = std::path::Path::new(&path);
    let config_mgr = state.config_mgr.lock().unwrap();
    let path_obj = config_mgr
        .validate_local_path(path_obj)
        .map_err(|e| e.to_string())?;
    if config_mgr.is_workspace_root(&path_obj) {
        return Err("Deleting a configured workspace root is not allowed".to_string());
    }
    if is_protected_user_data_path(&config_mgr, &path_obj) {
        return Err(
            "Deleting Nintendo or emuMMC data from the local browser is disabled for safety"
                .to_string(),
        );
    }
    let result = crate::core::utils::safe_delete(&path_obj).map_err(|e| e.to_string());
    if result.is_ok() {
        invalidate_updates_cache(&state);
    }
    result
}

#[tauri::command]
pub async fn cmd_local_create_directory(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let config_mgr = state.config_mgr.lock().unwrap();
    let path = config_mgr
        .validate_local_path(std::path::Path::new(&path))
        .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(path).map_err(|e| e.to_string())
}
