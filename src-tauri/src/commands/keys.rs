// ./src-tauri/src/commands/keys.rs
//! Reports whether the console keys file is set up, without ever returning a key.
//! Operational Notes: the app finds `prod.keys` itself (see core/keyfile.rs); the front end only needs to
//! know whether it is there and which games it can handle.
use crate::*;

#[tauri::command]
pub async fn cmd_keys_status(
    state: tauri::State<'_, AppState>,
) -> Result<crate::core::keyfile::KeyStatus, String> {
    let (workspace, sd_root) = {
        let cm = state.config_mgr.lock().unwrap();
        (cm.workspace_root.clone(), cm.sd_root.clone())
    };
    // Also looks on every plugged-in card (`<card>/switch/prod.keys`, read in place), so a card's keys are used
    // without choosing that card first.
    tauri::async_runtime::spawn_blocking(move || {
        crate::core::api::keys_status_everywhere(&workspace, Some(&sd_root))
    })
    .await
    .map_err(|e| e.to_string())
}
