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
    Ok(crate::core::keyfile::status(&workspace, Some(&sd_root)))
}
