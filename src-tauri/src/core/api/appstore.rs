// ./src-tauri/src/core/api/appstore.rs
//! What the app keeps on this computer and how to free it, as the one engine behind the Storage panel in Settings, `games storage-*` and the MCP tools.
//! Operational Notes: a child of `core::api`. The decisions are in `core::appstorage` (listing, the plan, the removal and the retention rules); this file
//! says where the app's folders are (the same functions every other part of the engine uses), holds the plan-then-confirm step and turns the
//! engine's three-part refusals into the one error every face returns. It never touches a card or a key file.
use super::*;
use crate::core::appstorage as store;

fn now_secs() -> i64 {
    crate::core::clock::unix_seconds()
}

/// The app's own folders and files, from the same functions the rest of the engine uses, so what is listed is what is kept.
pub fn storage_paths() -> store::Paths {
    let care = care_dirs();
    let backups = default_delta_dir()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    store::Paths {
        downloads: care.downloads_root,
        stage: care.stage_root,
        plans: care.plans_root,
        runs: care.backup_root,
        deltas: default_delta_dir(),
        backups,
        finish_journal: finish_journal_path(),
        cache_dirs: vec![default_icon_dir(), controls_cache_dir()],
        cache_files: vec![
            library_index_path(),
            care_cache_path(),
            care_releases_path(),
        ],
        names_list: title_names_cache_path(),
        settings: user_dir("XDG_CONFIG_HOME", "APPDATA", ".config").join("storage.json"),
    }
}

fn to_error(error: store::StorageError) -> ApiError {
    let code = match error.kind {
        "invalid" => ErrorCode::InvalidArgument,
        "stale" => ErrorCode::ConfirmationRequired,
        "io" => ErrorCode::Io,
        _ => ErrorCode::Refused,
    };
    ApiError::new(code, error.what)
        .safe(error.safe)
        .hint(error.next)
}

/// Everything the app keeps with its size, what freeing it would give, and the retention settings. Reads only; nothing is removed.
pub fn storage_status() -> ApiResult<store::StatusView> {
    Ok(store::status(&storage_paths(), now_secs()))
}

/// What freeing one item would remove: every path with its size and why, what stays and why, and the `plan_hash` `storage_free` needs. Reads only.
pub fn storage_plan(request: &store::Request) -> ApiResult<store::Plan> {
    store::plan(&storage_paths(), request, now_secs()).map_err(to_error)
}

/// Removes exactly what `storage_plan` listed for the same request, once `confirm` is that plan's hash (the folder is planned again first, so a
/// folder that changed since is refused). Only the app's own cache and saved-copy folders; never a card, a key or a backup.
pub fn storage_free(request: &store::Request, confirm: &str) -> ApiResult<store::Outcome> {
    let _guard = OperationGuard::acquire("freeing space on this computer")?;
    store::apply(&storage_paths(), request, confirm, now_secs()).map_err(to_error)
}

/// Changes the retention settings that are given (the automatic run, the days downloads are kept, the saved copies kept per card) and returns them.
pub fn storage_settings(change: &store::SettingsChange) -> ApiResult<store::Settings> {
    store::change_settings(&storage_paths(), change).map_err(to_error)
}

/// The app's own once-a-day run at start: only the downloads cache and the staged plans nothing needs, only when the switch is on. Silent.
pub fn storage_auto() -> store::AutoOutcome {
    if OperationGuard::acquire("tidying the app's cache").is_err() {
        return store::AutoOutcome {
            result: "not_due",
            removed: 0,
            freed_bytes: 0,
        };
    }
    store::auto_run(&storage_paths(), now_secs())
}
