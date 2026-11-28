// ./src-tauri/src/commands/sysmodules.rs
//! Tauri command boundary for sysmodule operations.
//! Operational Notes: inputs are validated by the core sysmodule service before any
//! filesystem mutation is attempted.

use crate::core::sysmodules::{SysmoduleManager, SysmoduleMeta};
use crate::{AppState, invalidate_updates_cache};

#[tauri::command]
pub async fn cmd_list_sysmodules(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SysmoduleMeta>, String> {
    let cm = state.config_mgr.lock().unwrap();
    let paths = cm.workspace_paths();
    let mgr = SysmoduleManager::new(paths.sd_root.clone());
    mgr.list_sysmodules().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cmd_toggle_sysmodule(
    state: tauri::State<'_, AppState>,
    title_id: String,
    enabled: bool,
) -> Result<(), String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    let cm = state.config_mgr.lock().unwrap();
    let paths = cm.workspace_paths();
    crate::core::guard::refuse_folder_on_main_card_text(&paths.sd_root)?;
    let mgr = SysmoduleManager::new(paths.sd_root.clone());
    let result = mgr
        .toggle_sysmodule(&title_id, enabled)
        .map_err(|e| e.to_string());
    if result.is_ok() {
        invalidate_updates_cache(&state);
    }
    result
}
