// ./src-tauri/src/commands/homebrew.rs
//! Domain-specific controller for Switch environment manager commands related to homebrew.
//! Operational Notes: Included as a sub-module of the tauri command router.
use crate::*;
use std::path::Path;

fn is_removable_homebrew_path(path: &Path) -> bool {
    let mut components = path.components();
    let Some(first) = components
        .next()
        .and_then(|component| component.as_os_str().to_str())
    else {
        return false;
    };
    matches!(first.to_ascii_lowercase().as_str(), "switch" | "atmosphere")
        && components.next().is_some()
        && (first.eq_ignore_ascii_case("switch")
            || path
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase()
                .starts_with("atmosphere/contents/"))
}

#[tauri::command]
pub async fn cmd_uninstall_homebrew(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let cm = state.config_mgr.lock().unwrap();
    let sd_root = cm.sd_root.clone();
    crate::core::guard::refuse_folder_on_main_card_text(&sd_root)?;

    let relative = crate::core::utils::safe_relative_path(&path).map_err(|e| e.to_string())?;
    if !is_removable_homebrew_path(&relative) {
        return Err(
            "Only homebrew files under switch/ or atmosphere/contents/ may be removed".to_string(),
        );
    }
    let full_path =
        crate::core::utils::safe_join(&sd_root, &relative).map_err(|e| e.to_string())?;

    if !full_path.exists() {
        return Err("File not found".to_string());
    }

    if full_path.is_file() {
        crate::core::utils::safe_delete(&full_path).map_err(|e| e.to_string())?;
        invalidate_updates_cache(&state);
        Ok(format!("Successfully deleted {}", path))
    } else {
        Err("Path is a directory, not a file".to_string())
    }
}

#[tauri::command]
pub async fn cmd_uninstall_homebrew_bulk(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
) -> Result<String, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let cm = state.config_mgr.lock().unwrap();
    let sd_root = cm.sd_root.clone();
    crate::core::guard::refuse_folder_on_main_card_text(&sd_root)?;
    let _ = std::fs::create_dir_all(&sd_root);
    let mut deleted = 0;

    for path in paths {
        let Ok(relative) = crate::core::utils::safe_relative_path(&path) else {
            continue;
        };
        if !is_removable_homebrew_path(&relative) {
            continue;
        }
        let Ok(full_path) = crate::core::utils::safe_join(&sd_root, &relative) else {
            continue;
        };
        if full_path.is_file() && crate::core::utils::safe_delete(&full_path).is_ok() {
            deleted += 1;
        }
    }
    invalidate_updates_cache(&state);
    Ok(format!("Deleted {} files", deleted))
}
