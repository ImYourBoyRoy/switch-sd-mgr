// ./src-tauri/src/commands/games.rs
//! Tauri commands of the game manager: installed titles, install and uninstall (plan, build,
//! apply), deltas, NSP export and the SD listing. Thin wrappers over `core::api`.
//! Operational Notes: every command runs on a blocking thread, takes and returns the typed values
//! of `core::api` (errors are `ApiError` objects: `{ code, message, hint }`), and the long ones emit
//! `games://progress` events (`ProgressEvent`). Mutating commands are split in plan, build and
//! apply: the build commands need the `plan_hash` of the plan the user saw as `confirm`, the apply
//! command needs the delta's `delta_id`. `cmd_games_cancel` stops the running operation at its next
//! stage; only one heavy operation runs at a time (a second call fails with code `busy`).
use crate::core::api::{
    self, ApiError, ApiResult, BuildOutput, ErrorCode, ExportOptions, FnProgress, InstallOptions,
    NoProgress, TargetSpec, UninstallOptions,
};
use std::path::PathBuf;
use tauri::Emitter;

const PROGRESS_EVENT: &str = "games://progress";

async fn blocking<T, F>(work: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> ApiResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("the task failed: {e}")))?
}

fn emitter(app: tauri::AppHandle) -> FnProgress<impl Fn(&api::ProgressEvent) + Send + Sync> {
    FnProgress(move |event: &api::ProgressEvent| {
        let _ = app.emit(PROGRESS_EVENT, event);
    })
}

fn paths(items: Vec<String>) -> Vec<PathBuf> {
    items.into_iter().map(PathBuf::from).collect()
}

/// Attached USB cards by label and role.
#[tauri::command]
pub async fn cmd_games_cards() -> ApiResult<Vec<crate::core::cards::Card>> {
    blocking(|| api::list_cards(api::MAIN_CARD_LABEL)).await
}

/// `{ platform_supported, helper_installed, passwordless, helper_path, setup_command }`.
#[tauri::command]
pub async fn cmd_games_helper_status() -> ApiResult<api::HelperStatus> {
    blocking(|| Ok(api::helper_status())).await
}

/// The name of the running heavy operation, or null.
#[tauri::command]
pub async fn cmd_games_operation() -> Option<String> {
    api::current_operation()
}

/// Asks the running operation to stop at its next stage boundary.
#[tauri::command]
pub async fn cmd_games_cancel() {
    api::request_cancel();
}

/// Everything installed in an emuMMC: `{ label, firmware, inventory, meta, notes }` where
/// `inventory.apps[]` holds the application records (base, update, DLC), and `meta[appId]` the
/// display data (name, publisher, icon) once the title-info module fills it.
#[tauri::command]
pub async fn cmd_games_installed(
    app: tauri::AppHandle,
    target: TargetSpec,
) -> ApiResult<api::InstalledView> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::installed_titles(&target, &emitter(app))
    })
    .await
}

/// One application with its records and the plan for removing it.
#[tauri::command]
pub async fn cmd_games_title_detail(
    target: TargetSpec,
    title_id: String,
) -> ApiResult<api::TitleDetail> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::title_detail(&target, &title_id, &NoProgress)
    })
    .await
}

/// Read-only install plan: `{ packages[{package, shape, plan}], installable, bytes_to_copy, plan_hash }`.
#[tauri::command]
pub async fn cmd_games_install_plan(
    target: TargetSpec,
    packages: Vec<String>,
    options: InstallOptions,
) -> ApiResult<api::InstallPlanView> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::install_plan(&target, &paths(packages), &options, &NoProgress)
    })
    .await
}

/// Builds the install as a delta file (or writes an image file when `output.write_image_directly`).
/// `confirm` is the `plan_hash` of the plan the user approved. Returns
/// `{ plan_hash, delta: { path, ranges, bytes, delta_id } | null, report, note }`.
#[tauri::command]
pub async fn cmd_games_install_build(
    app: tauri::AppHandle,
    target: TargetSpec,
    packages: Vec<String>,
    options: InstallOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::install_build(
            &target,
            &paths(packages),
            &options,
            &output,
            &confirm,
            &emitter(app),
        )
    })
    .await
}

/// Read-only uninstall plan: `{ plan: { removes[], steps[], refusals[], warnings[] }, plan_hash }`.
#[tauri::command]
pub async fn cmd_games_uninstall_plan(
    target: TargetSpec,
    title_id: String,
    options: UninstallOptions,
) -> ApiResult<api::UninstallPlanView> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::uninstall_plan(&target, &title_id, &options, &NoProgress)
    })
    .await
}

/// Builds the uninstall as a delta file; same shape as the install build.
#[tauri::command]
pub async fn cmd_games_uninstall_build(
    app: tauri::AppHandle,
    target: TargetSpec,
    title_id: String,
    options: UninstallOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::uninstall_build(
            &target,
            &title_id,
            &options,
            &output,
            &confirm,
            &emitter(app),
        )
    })
    .await
}

/// `{ file, delta_id, kind, description, created, label, ranges, bytes, by_partition }`.
#[tauri::command]
pub async fn cmd_games_delta_info(path: String) -> ApiResult<api::DeltaInfo> {
    blocking(move || api::delta_info(std::path::Path::new(&path))).await
}

/// Whether the card still matches the delta: `{ identity_matches, ready_to_apply, already_applied, detail }`.
#[tauri::command]
pub async fn cmd_games_delta_verify(
    path: String,
    image: String,
) -> ApiResult<api::DeltaVerifyView> {
    blocking(move || {
        api::delta_verify(
            std::path::Path::new(&path),
            &TargetSpec {
                image,
                ..Default::default()
            },
        )
    })
    .await
}

/// Writes the delta to the card through the passwordless helper (Linux only). `confirm` is the
/// delta's `delta_id`. Returns `{ applied, undo_file, output }`; errors with code `helper_missing`
/// carry the one-time setup command in `hint`, `unsupported` on other platforms.
#[tauri::command]
pub async fn cmd_games_delta_apply(
    app: tauri::AppHandle,
    path: String,
    confirm: String,
    undo_out: Option<String>,
) -> ApiResult<api::ApplyResult> {
    blocking(move || {
        api::apply_delta(
            std::path::Path::new(&path),
            &confirm,
            undo_out.as_deref().map(std::path::Path::new),
            &emitter(app),
        )
    })
    .await
}

/// Rebuilds an installed game as NSP files in a new folder; returns `[{ path, bytes, hash_mismatches }]`.
#[tauri::command]
pub async fn cmd_games_export_nsp(
    app: tauri::AppHandle,
    target: TargetSpec,
    title_id: String,
    out_dir: String,
    options: ExportOptions,
) -> ApiResult<Vec<api::ExportedPackage>> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::export_nsp(
            &target,
            &title_id,
            std::path::Path::new(&out_dir),
            &options,
            &emitter(app),
        )
    })
    .await
}

/// A package's titles, versions, tickets and content from its header only.
#[tauri::command]
pub async fn cmd_games_package_inspect(
    path: String,
    keys: Option<String>,
    deep: Option<bool>,
) -> ApiResult<crate::core::nspfile::PackageReport> {
    blocking(move || {
        api::package_inspect(
            std::path::Path::new(&path),
            keys.as_deref().map(std::path::Path::new),
            deep.unwrap_or(false),
        )
    })
    .await
}

/// The SD side of a card: saves and content (headers validated), or a hash check of `verify` files.
#[tauri::command]
pub async fn cmd_games_sd_ls(
    target: TargetSpec,
    verify: Option<usize>,
) -> ApiResult<serde_json::Value> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        api::sd_ls(&target, verify)
    })
    .await
}

/// The configured library sources: `{ version, sources: [{ label, path, priority, enabled, include, exclude }] }`.
#[tauri::command]
pub async fn cmd_games_library_config() -> ApiResult<crate::core::library::LibraryConfig> {
    blocking(|| api::library_config(None)).await
}

/// Saves the library sources (validated) to the default `library.json`.
#[tauri::command]
pub async fn cmd_games_library_set_config(
    config: crate::core::library::LibraryConfig,
) -> ApiResult<()> {
    blocking(move || api::library_save_config(&config, None)).await
}

/// Scans the library sources into the cached index (headers only); emits `games://progress`
/// with `done`/`total` while it runs. Returns the scan report.
#[tauri::command]
pub async fn cmd_games_library_scan(
    app: tauri::AppHandle,
    keys: String,
    request: api::LibraryScanRequest,
) -> ApiResult<crate::core::library::ScanReport> {
    blocking(move || {
        let config = api::library_config(None)?;
        api::library_scan(
            &config,
            std::path::Path::new(&keys),
            &request,
            &emitter(app),
        )
    })
    .await
}

/// What the library offers an emuMMC: `{ plan: { actions[], queue[], blocked[], totals, warnings }, plan_hash }`.
/// Each queue step names a package and the storage; install it with the install commands.
#[tauri::command]
pub async fn cmd_games_library_plan(
    target: TargetSpec,
    request: api::LibraryPlanRequest,
) -> ApiResult<api::LibraryPlanView> {
    blocking(move || {
        let target = api::resolve_target(&target, api::MAIN_CARD_LABEL)?;
        let config = api::library_config(None)?;
        api::library_plan(&target, &config, &request, &NoProgress)
    })
    .await
}
