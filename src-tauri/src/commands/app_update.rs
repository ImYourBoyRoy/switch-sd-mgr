// ./src-tauri/src/commands/app_update.rs
//! Tauri commands for updating this program from its GitHub releases. Thin wrappers over `core::selfupdate`.
//! Operational Notes: `cmd_app_update_check` only reads release information; `cmd_app_update_apply`
//! downloads, verifies and replaces the program file after the person confirmed the version, and never
//! starts what it downloaded (the app asks the person to restart it). Errors are `ApiError` objects
//! (`{ code, message, hint }`); progress arrives as the `app://update-progress` event.
use crate::core::api::{ApiError, ApiResult, ErrorCode, FnProgress, ProgressEvent};
use crate::core::selfupdate::{self, UpdateInfo, UpdateResult};
use tauri::Emitter;

const PROGRESS_EVENT: &str = "app://update-progress";

async fn blocking<T, F>(work: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> ApiResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("the task failed: {e}")))?
}

/// Looks for a newer release (release information only: nothing is downloaded). Returns
/// `{ current, latest, newer, notes, published_at, asset, asset_url, has_checksums, install, releases_url }`
/// where `install = { kind: "portable"|"package"|"read_only"|"unsupported_platform", can_update_itself,
/// reason, what_to_do, executable }`. Offline gives a plain `io` error.
#[tauri::command]
pub async fn cmd_app_update_check() -> ApiResult<UpdateInfo> {
    blocking(selfupdate::app_update_check).await
}

/// Installs the newer release. `confirm` must be the `latest` version the person was shown. Returns
/// `{ updated, from, to, asset, sha256, replaced, previous_kept_as, restart_required, verify_hint }`;
/// when `restart_required` is true the new version runs after the app is started again. Refused (with
/// what to do instead) for a package-managed or read-only install.
#[tauri::command]
pub async fn cmd_app_update_apply(
    app: tauri::AppHandle,
    confirm: String,
) -> ApiResult<UpdateResult> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        selfupdate::app_update_apply(&confirm, &progress)
    })
    .await
}
