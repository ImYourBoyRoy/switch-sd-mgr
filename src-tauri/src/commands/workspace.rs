// ./src-tauri/src/commands/workspace.rs
//! Domain-specific controller for Switch environment manager commands related to workspace.
//! Operational Notes: Included as a sub-module of the tauri command router.
use crate::*;
use std::path::{Path, PathBuf};

fn safe_target(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = crate::core::utils::safe_relative_path(relative).map_err(|e| e.to_string())?;
    crate::core::utils::safe_join(root, &relative).map_err(|e| e.to_string())
}

fn delete_if_present(path: &Path, failures: &mut Vec<String>) {
    if path.exists()
        && let Err(error) = crate::core::utils::safe_delete(path)
    {
        failures.push(format!("{}: {error}", path.display()));
    }
}

#[tauri::command]
pub async fn cmd_validate_workspace(
    state: tauri::State<'_, AppState>,
) -> Result<crate::core::config::WorkspaceValidation, String> {
    let config_mgr = state.config_mgr.lock().unwrap();
    let app_config = state.app_config.lock().unwrap();
    let manifest_path = config_mgr.resolve_data_file(
        app_config.paths.get("manifest_lock").map(|s| s.as_str()),
        "manifest.lock",
    );
    config_mgr
        .validate_portable_workspace(&manifest_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cmd_reset_manifest(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let config_mgr = state.config_mgr.lock().unwrap();
    let app_config = state.app_config.lock().unwrap();
    let manifest_path = config_mgr.resolve_data_file(
        app_config.paths.get("manifest_lock").map(|s| s.as_str()),
        "manifest.lock",
    );
    let mut manifest =
        crate::core::manifest::ManifestManager::new(manifest_path).map_err(|e| e.to_string())?;
    manifest.data.entries.clear();
    invalidate_updates_cache(&state);
    manifest.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cmd_wipe_sd(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let config_mgr = state.config_mgr.lock().unwrap();
    crate::core::guard::refuse_folder_on_main_card_text(&config_mgr.sd_root)?;
    std::fs::create_dir_all(&config_mgr.sd_root).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&config_mgr.rcm_root).map_err(|e| e.to_string())?;
    let app_config = state.app_config.lock().unwrap();
    let manifest_path = config_mgr.resolve_data_file(
        app_config.paths.get("manifest_lock").map(|s| s.as_str()),
        "manifest.lock",
    );

    // 1. Surgical wipe of all files tracked in the manifest
    let manifest_mgr = crate::core::manifest::ManifestManager::new(manifest_path.clone())
        .map_err(|e| e.to_string())?;
    let mut all_tracked_files = Vec::new();
    for id in manifest_mgr.data.entries.keys() {
        for file in manifest_mgr.get_files(id) {
            all_tracked_files.push(
                crate::core::utils::resolve_manifest_path(
                    &file.to_string_lossy(),
                    &config_mgr.sd_root,
                    Some(&config_mgr.rcm_root),
                )
                .map_err(|e| e.to_string())?,
            );
        }
    }

    let archive_handler = crate::core::archive::ArchiveHandler::new(vec![], vec![], vec![], vec![]);
    archive_handler
        .surgical_wipe(all_tracked_files)
        .map_err(|e| e.to_string())?;

    // 2. Perform targeted cleanup of CFW system directories (atmosphere & bootloader) on SD
    let mut failures = Vec::new();
    let atmosphere_dir = safe_target(&config_mgr.sd_root, "atmosphere")?;
    delete_if_present(&atmosphere_dir, &mut failures);
    let bootloader_dir = safe_target(&config_mgr.sd_root, "bootloader")?;
    delete_if_present(&bootloader_dir, &mut failures);

    // 3. Delete standard root boot/loader files on SD
    let root_boot_files = [
        "hbmenu.nro",
        "boot.dat",
        "payload.bin",
        "subloader.bin",
        "exosphere.ini",
        "default.txt",
        "loader.ini",
    ];
    for file in &root_boot_files {
        let file_path = safe_target(&config_mgr.sd_root, file)?;
        delete_if_present(&file_path, &mut failures);
    }

    // Scan for and delete hekate_ctcaer_*.bin in SD root
    if let Ok(entries) = std::fs::read_dir(&config_mgr.sd_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(filename) = path.file_name().and_then(|f| f.to_str())
            {
                let lower = filename.to_lowercase();
                if lower.starts_with("hekate_ctcaer_") && lower.ends_with(".bin") {
                    let safe_path = safe_target(&config_mgr.sd_root, filename)?;
                    delete_if_present(&safe_path, &mut failures);
                }
            }
        }
    }

    // 4. Perform targeted cleanup of Boot Bin (rcm_root)
    let rcm_dirs = [
        "ATMOSPHERE_HEKATE",
        "REINX",
        "SXOS",
        "USER1",
        "USER2",
        "IAP",
    ];
    for dir in &rcm_dirs {
        let dir_path = safe_target(&config_mgr.rcm_root, dir)?;
        delete_if_present(&dir_path, &mut failures);
    }
    let rcm_payload = safe_target(&config_mgr.rcm_root, "payload.bin")?;
    delete_if_present(&rcm_payload, &mut failures);

    if !failures.is_empty() {
        return Err(format!(
            "Wipe could not remove {} target(s): {}",
            failures.len(),
            failures.join("; ")
        ));
    }

    // Ensure target root folders are recreated if they didn't exist or were deleted
    // 5. Invalidate the manifest and cached updates
    let mut manifest_mgr =
        crate::core::manifest::ManifestManager::new(manifest_path).map_err(|e| e.to_string())?;
    manifest_mgr.data.entries.clear();
    manifest_mgr.save().map_err(|e| e.to_string())?;

    invalidate_updates_cache(&state);

    Ok(())
}
