// ./src-tauri/src/commands/setup.rs
//! Tauri commands of the first-run setup: the read-only report of what is already set up, and the empty private keys folder.
//! Operational Notes: thin wrappers over `core::api` (`setup_status`, `setup_keys_folder`), the same JSON as the MCP tools
//! of those names and `switch-sd-mgr games setup-status`. The choices themselves are applied through the commands that
//! already exist (`cmd_set_paths`, `cmd_restore_default_sources`, `cmd_import_sources_file`, `cmd_set_ui_settings`).
//! The report counts keys and never returns one; errors are `ApiError` objects.
use crate::core::api::{self, ApiError, ApiResult, ErrorCode};
use crate::core::setup::{KeysFolder, SetupRoots, SetupStatus};
use std::path::PathBuf;

/// The folders of the running app, captured before the work moves to a worker thread.
fn roots_of(state: &tauri::State<'_, crate::AppState>) -> SetupRoots {
    let (cm_paths, sources_file) = {
        let cm = state.config_mgr.lock().unwrap_or_else(|e| e.into_inner());
        let app_config = state.app_config.lock().unwrap_or_else(|e| e.into_inner());
        let (sources_file, _) = crate::source_paths(&cm, &app_config);
        (cm.workspace_paths(), sources_file)
    };
    let layout = crate::core::userdata::Layout::current();
    SetupRoots {
        mode: layout.mode,
        settings_path: state.portable_settings_path.clone(),
        workspace: cm_paths.workspace_root,
        data: cm_paths.data_root,
        sd: cm_paths.sd_root,
        custom: cm_paths.custom_stuff_root,
        sources_file,
    }
}

/// What is already set up: cards, keys (counts only), folders, sources and which steps are satisfied.
#[tauri::command]
pub async fn cmd_setup_status(state: tauri::State<'_, crate::AppState>) -> ApiResult<SetupStatus> {
    let roots = roots_of(&state);
    tauri::async_runtime::spawn_blocking(move || api::setup_status(&roots))
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("the task failed: {e}")))
}

/// Makes the private keys folder (empty, owner-only) in the workspace: `{ path, created }`.
#[tauri::command]
pub async fn cmd_setup_keys_folder(
    state: tauri::State<'_, crate::AppState>,
) -> ApiResult<KeysFolder> {
    let workspace: PathBuf = state
        .config_mgr
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .workspace_root
        .clone();
    api::setup_keys_folder(&workspace)
}
