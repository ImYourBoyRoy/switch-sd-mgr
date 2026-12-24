// ./src-tauri/src/commands/games.rs
//! Tauri commands of the game manager: installed titles, install, uninstall, move and card health
//! fixes and bulk uninstall (plan, build, apply, finish), deltas, NSP export and the SD listing. Thin wrappers over `core::api`.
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
use std::path::{Path, PathBuf};
use tauri::Emitter;

/// The app's workspace and card folders, captured before a command moves to a worker thread.
#[derive(Clone)]
struct Workspace {
    root: PathBuf,
}

fn workspace_of(state: &tauri::State<'_, crate::AppState>) -> Workspace {
    let cm = state.config_mgr.lock().unwrap_or_else(|e| e.into_inner());
    Workspace {
        root: cm.workspace_root.clone(),
    }
}

/// Fills in the keys file the app found itself (`core::keyfile`): the front end never sends a path. A card (`card:LABEL`) is left to the engine, which
/// reads it with its OWN `switch/prod.keys` first (`keyfile::resolve_for_card`); an image file or folder uses the app's keys folder, never another
/// card's keys.
fn keyed(ws: &Workspace, mut spec: TargetSpec) -> TargetSpec {
    if spec.keys.is_none() && crate::core::cards::card_ref(&spec.image).is_none() {
        let sd = spec
            .sd_root
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "auto")
            .map(PathBuf::from);
        if let Some(found) = crate::core::keyfile::resolve_for_card(&ws.root, sd.as_deref()) {
            spec.keys = Some(found.path.display().to_string());
        }
    }
    spec
}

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

/// How a card write is authorised here: `{ platform_supported, method, ready, helper_installed, helper_up_to_date, udev_rule_installed, passwordless, helper_path, setup_command, note }`.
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
    state: tauri::State<'_, crate::AppState>,
    app: tauri::AppHandle,
    target: TargetSpec,
    online_names: Option<bool>,
) -> ApiResult<api::InstalledView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::installed_titles_full(&target, &emitter(app), true, online_names.unwrap_or(false))
    })
    .await
}

/// Names for title ids (extras especially) from the optional online title list and the library's file names:
/// `{ names: { id: { name, name_source } }, missing: [id], online: { state, fetched_at, age_seconds, titles_known, ... },
/// library_titles_named }`. The network is used only with `request.refresh` (one conditional request for one public file;
/// nothing about a card or a person is sent); otherwise the copy on this computer is used.
#[tauri::command]
pub async fn cmd_games_title_names(
    request: api::TitleNamesRequest,
) -> ApiResult<crate::core::titlenames::TitleNamesView> {
    blocking(move || api::title_names(&request)).await
}

/// The Game names database (a public list of game names and pictures): `{ description, source, state, entries, pictures_listed, pictures_cached,
/// updated_at, checked_at, age_seconds, download_size_hint_bytes, keep_up_to_date, fetch_pictures, auto_check_due, last_attempt_at, last_attempt_ok,
/// message }`. Asks nobody.
#[tauri::command]
pub async fn cmd_names_db_status() -> ApiResult<crate::core::namesdb::Status> {
    blocking(api::names_db_status).await
}

/// Looks at the Game names database: `{ auto: true }` is the app's own look at start (only when the switch is on and a look is due), otherwise now.
/// One conditional request; the whole list only when it changed. `{ result, requests, titles_changed_by, note, status }`.
#[tauri::command]
pub async fn cmd_names_db_update(
    request: crate::core::namesdb::UpdateRequest,
) -> ApiResult<crate::core::namesdb::UpdateOutcome> {
    blocking(move || api::names_db_update(&request)).await
}

/// Changes the two Game names switches that are given (`keep_up_to_date`, `fetch_pictures`); returns the status afterwards.
#[tauri::command]
pub async fn cmd_names_db_settings(
    change: crate::core::namesdb::SettingsChange,
) -> ApiResult<crate::core::namesdb::Status> {
    blocking(move || api::names_db_settings(&change)).await
}

/// Fetches the pictures the list has for games the card cannot show (only with the picture switch on).
#[tauri::command]
pub async fn cmd_names_db_pictures(
    request: api::NamesDbPicturesRequest,
) -> ApiResult<crate::core::namesdb::PicturesOutcome> {
    blocking(move || api::names_db_pictures(&request)).await
}

/// What the app keeps on this computer with its sizes and the retention settings: `{ items[{ id, title, what, folder, bytes, files, newest, freeable,
/// would_free, partial, entries, biggest }], total_bytes, settings, message }`. Reads only.
#[tauri::command]
pub async fn cmd_storage_status() -> ApiResult<crate::core::appstorage::StatusView> {
    blocking(api::storage_status).await
}

/// What freeing one item would remove (every path, its size and why, and what stays): `{ item, plan_hash, remove, kept, bytes, files, ... }`. Reads only.
#[tauri::command]
pub async fn cmd_storage_plan(
    request: crate::core::appstorage::Request,
) -> ApiResult<crate::core::appstorage::Plan> {
    blocking(move || api::storage_plan(&request)).await
}

/// Removes exactly the planned list when `confirm` is its `plan_hash`; only the app's own cache and saved-copy folders.
#[tauri::command]
pub async fn cmd_storage_free(
    request: crate::core::appstorage::Request,
    confirm: String,
) -> ApiResult<crate::core::appstorage::Outcome> {
    blocking(move || api::storage_free(&request, &confirm)).await
}

/// Changes the retention settings that are given (`auto_free`, `downloads_days`, `keep_per_card`); returns them.
#[tauri::command]
pub async fn cmd_storage_settings(
    change: crate::core::appstorage::SettingsChange,
) -> ApiResult<crate::core::appstorage::Settings> {
    blocking(move || api::storage_settings(&change)).await
}

/// The games the card's emuMMC keeps in its own storage, for a card whose own games live in the console's own storage (read only).
#[tauri::command]
pub async fn cmd_games_emummc_games(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
) -> ApiResult<api::EmummcGamesView> {
    let ws = workspace_of(&state);
    // No progress events: the screen listens to the card's own games read on that channel, and this section is read apart, after it.
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::emummc_games(&target, &NoProgress)
    })
    .await
}

/// One application with its records and the plan for removing it.
#[tauri::command]
pub async fn cmd_games_title_detail(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
) -> ApiResult<api::TitleDetail> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::title_detail(&target, &title_id, &NoProgress)
    })
    .await
}

/// Read-only install plan: `{ packages[{package, shape, plan}], installable, bytes_to_copy, plan_hash }`.
#[tauri::command]
pub async fn cmd_games_install_plan(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    packages: Vec<String>,
    options: InstallOptions,
) -> ApiResult<api::InstallPlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::install_plan(&target, &paths(packages), &options, &NoProgress)
    })
    .await
}

/// Builds the install as a delta file (or writes an image file when `output.write_image_directly`).
/// `confirm` is the `plan_hash` of the plan the user approved. Returns
/// `{ plan_hash, delta: { path, ranges, bytes, delta_id } | null, report, note }`.
#[tauri::command]
pub async fn cmd_games_install_build(
    state: tauri::State<'_, crate::AppState>,
    app: tauri::AppHandle,
    target: TargetSpec,
    packages: Vec<String>,
    options: InstallOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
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

/// Read-only uninstall plan: `{ plan: { removes[], steps[], refusals[], warnings[] }, plan_hash, game,
/// export }`. `game` is what a confirmation shows (name, sizes, update/DLC, what it frees, whether it is
/// exported first); with `options.export_first` and `options.export_dir` the export is planned.
#[tauri::command]
pub async fn cmd_games_uninstall_plan(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    options: UninstallOptions,
) -> ApiResult<api::UninstallPlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::uninstall_plan(&target, &title_id, &options, &NoProgress)
    })
    .await
}

/// Builds the uninstall as a delta file; same shape as the install build. With `options.export_first`
/// the game is exported to NSP and verified first. A game stored on the memory card keeps its files
/// there until `cmd_games_uninstall_finish` (after the delta was applied).
#[tauri::command]
pub async fn cmd_games_uninstall_build(
    state: tauri::State<'_, crate::AppState>,
    app: tauri::AppHandle,
    target: TargetSpec,
    title_id: String,
    options: UninstallOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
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

/// Writes the delta to the card with the Rust writer (the passwordless helper on Linux, else the OS prompt). `confirm` is the
/// delta's `delta_id`. Returns `{ applied, undo_file, output }`; errors with code `helper_missing`
/// carry the one-time setup command in `hint`.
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
    state: tauri::State<'_, crate::AppState>,
    app: tauri::AppHandle,
    target: TargetSpec,
    title_id: String,
    out_dir: String,
    options: ExportOptions,
) -> ApiResult<Vec<api::ExportedPackage>> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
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
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    verify: Option<usize>,
) -> ApiResult<serde_json::Value> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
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
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    request: api::LibraryPlanRequest,
) -> ApiResult<api::LibraryPlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        let config = api::library_config(None)?;
        api::library_plan(&target, &config, &request, &NoProgress)
    })
    .await
}

/// The library's folders with what the saved index holds for each: `{ folders: [{ label, path, purpose, enabled, priority,
/// state, reachable, last_scan, counts: { files, games, updates, extras, damaged } }], packages, last_scan }`. A folder that does
/// not answer within three seconds counts as unreachable. Nothing is scanned.
#[tauri::command]
pub async fn cmd_games_library_folders() -> ApiResult<api::LibraryFoldersView> {
    blocking(|| {
        let config = api::library_config(None)?;
        api::library_folders(&config)
    })
    .await
}

/// What is inside one games folder as the app understands it, from the saved index (no scan, no package read): `{ folder: { label,
/// path, state, last_scan, changed, free_bytes, ... }, counts: { rows, files, games, updates, extras, unrecognised, damaged },
/// size_bytes, matched, matched_bytes, offset, limit, rows: [{ path, relative, file, dir, kind (base, update, extra,
/// unrecognised), application_id, title_id, version, version_label, name, label, part_name, size_bytes, file_size_bytes,
/// titles_in_file, compressed, damaged, reason (damaged, needs_keys, not_a_game), problem }] }`. Request: `{ folder, filter, query,
/// sort, offset, limit }`.
#[tauri::command]
pub async fn cmd_games_library_folder_contents(
    request: api::LibraryFolderContentsRequest,
) -> ApiResult<crate::core::libraryfolders::ContentsView> {
    blocking(move || {
        let config = api::library_config(None)?;
        api::library_folder_contents(&config, &request)
    })
    .await
}

/// Opens one of the library's folders in the computer's file manager: `{ opened, folder, path }`. The folder is found by its
/// label in the saved list, never by a path from the caller. Changes no file.
#[tauri::command]
pub async fn cmd_games_library_folder_open(
    folder: String,
) -> ApiResult<crate::core::libraryfolders::OpenedFolder> {
    blocking(move || {
        let config = api::library_config(None)?;
        api::library_folder_open(&config, &folder)
    })
    .await
}

/// Renames a library folder in the app (the list, the saved index and its mark follow; the folder on the computer is not touched):
/// `{ renamed, from, label }`.
#[tauri::command]
pub async fn cmd_games_library_folder_rename(
    folder: String,
    new_label: String,
) -> ApiResult<api::LibraryFolderRenamed> {
    blocking(move || api::library_folder_rename(None, &folder, &new_label)).await
}

/// The library as light rows, one per GAME: `{ total, matched, offset, limit, rows: [{ id, name, name_source, label, publisher,
/// icon, base, update, extras: { have, known }, size_bytes, folders, files, tags, group, card? }], counts, groups, folders,
/// packages, names_pending, card }`. Search, filters, sort, grouping and paging run in the engine. `target` (optional) compares
/// the games with that card.
#[tauri::command]
pub async fn cmd_games_library_list(
    state: tauri::State<'_, crate::AppState>,
    target: Option<TargetSpec>,
    request: api::LibraryListRequest,
) -> ApiResult<crate::core::gamelibrary::ListView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = target
            .map(|spec| api::resolve_target(&keyed(&ws, spec), api::MAIN_CARD_LABEL))
            .transpose()?;
        let config = api::library_config(None)?;
        api::library_list(&config, &request, target.as_ref())
    })
    .await
}

/// One game, part by part: `{ game (the row), base, update, extras: [{ title_id, kind, number, short_id, version, release,
/// size_bytes, name, name_source, label, in_library, folder, file, compressed, damaged, on_card, card_version, addable,
/// selected_by_default }], extras_summary, files: [{ path, folder, file, size_bytes, kinds, damaged, problem, compressed }] }`.
#[tauri::command]
pub async fn cmd_games_library_game(
    state: tauri::State<'_, crate::AppState>,
    target: Option<TargetSpec>,
    application_id: String,
    online_names: Option<bool>,
) -> ApiResult<crate::core::gamelibrary::GameDetail> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = target
            .map(|spec| api::resolve_target(&keyed(&ws, spec), api::MAIN_CARD_LABEL))
            .transpose()?;
        let config = api::library_config(None)?;
        api::library_game(
            &config,
            &application_id,
            online_names.unwrap_or(false),
            target.as_ref(),
        )
    })
    .await
}

/// Turns "add these games or parts" into the packages to install: `{ packages: [{ path, folder, application_id, title_ids,
/// storage, size_bytes, whole_file }], games: [{ application_id, label, parts }], refused: [{ application_id, label, code }],
/// size_bytes }`. Give the packages to `cmd_games_install_plan`.
#[tauri::command]
pub async fn cmd_games_library_select(
    state: tauri::State<'_, crate::AppState>,
    target: Option<TargetSpec>,
    request: api::LibrarySelectRequest,
) -> ApiResult<crate::core::gamelibrary::Selection> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = target
            .map(|spec| api::resolve_target(&keyed(&ws, spec), api::MAIN_CARD_LABEL))
            .transpose()?;
        let config = api::library_config(None)?;
        api::library_select(&config, &request, target.as_ref())
    })
    .await
}

/// A game's icon as a `data:image/jpeg;base64,...` URL; `path` is `meta[appId].icon_path` from
/// `cmd_games_installed`. Only files in the icon cache are served.
#[tauri::command]
pub async fn cmd_games_icon(path: String) -> ApiResult<String> {
    blocking(move || api::icon_data_url(Path::new(&path))).await
}

/// Read-only plan of moving a game between storages (`to` = "nand" | "sd"):
/// `{ plan: { to, records[], refusals[], ... }, plan_hash }`. Needs the target's `sd_root`.
#[tauri::command]
pub async fn cmd_games_move_plan(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    to: String,
) -> ApiResult<api::MovePlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::move_plan(&target, &title_id, &to, &NoProgress)
    })
    .await
}

/// Builds a move: the game's files go to the other storage, the console-side changes into a delta
/// file. `confirm` is the move plan's `plan_hash`. Same result shape as the install build. Undoing a
/// move is moving the game back (the other direction, the same commands).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cmd_games_move_build(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    to: String,
    options: api::MoveRunOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::move_build(
            &target,
            &title_id,
            &to,
            &options,
            &output,
            &confirm,
            &emitter(app),
        )
    })
    .await
}

/// After the move's delta was applied: removes what is left on the old storage. `confirm` repeats
/// the title id. Returns `{ application, pending[], report, already_complete? }`; when everything is
/// already in place it succeeds with `already_complete: true` (safe to repeat).
#[tauri::command]
pub async fn cmd_games_move_finish(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    to: String,
    options: api::MoveRunOptions,
    confirm: String,
) -> ApiResult<serde_json::Value> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::move_finish(&target, &title_id, &to, &options, &confirm, &emitter(app))
    })
    .await
}

/// A game left half moved and the ways out, each named by where the game ends up
/// (`keep-on-console` / `finish-move-to-card`, or `keep-on-card` / `finish-move-to-console`), with
/// what it does and its own `plan_hash`. Card health cannot know which way the move was heading, so the
/// person chooses. `refused` when the game is not half moved.
#[tauri::command]
pub async fn cmd_games_move_repair_plan(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
) -> ApiResult<api::MoveRepairPlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::move_repair_plan(&target, &title_id, &emitter(app))
    })
    .await
}

/// Builds the chosen way out: same shape and same next steps as `cmd_games_move_build` (apply the
/// delta, then `cmd_games_move_finish` with the choice's `to`). `confirm` is that choice's `plan_hash`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cmd_games_move_repair_build(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    choice: String,
    options: api::MoveRunOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::move_repair_build(
            &target,
            &title_id,
            &choice,
            &options,
            &output,
            &confirm,
            &emitter(app),
        )
    })
    .await
}

/// Read-only card health report: `{ findings[], space, suggestions[], safe_fixes[], ... }` (see
/// `cardhealth::HealthReport`); `verify` hashes that many of the smallest content files.
#[tauri::command]
pub async fn cmd_games_card_health(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    verify: Option<usize>,
) -> ApiResult<crate::core::cardhealth::HealthReport> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::card_health(&target, verify.unwrap_or(0), &emitter(app))
    })
    .await
}

/// Read-only integrity check of the installed games ("Check my games"): reads every content file of every game (or only the application ids in
/// `only`) and compares it with its content id: `{ card, checked_at, scope, overall, headline, games[], totals, unchecked[] }` (see
/// `gamescheck::GamesCheck`). It takes minutes; progress arrives as `games://progress` with `operation: "games_check"`, `done` and `total` in
/// bytes. A stopped check (`cmd_games_cancel`) is the `cancelled` error: nothing was changed.
#[tauri::command]
pub async fn cmd_games_check(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    only: Option<Vec<String>>,
) -> ApiResult<crate::core::gamescheck::GamesCheck> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::games_check(&target, only.as_deref(), &emitter(app))
    })
    .await
}

/// Read-only plan of cloning a card to a new SD card: the source grouped in plain categories with sizes
/// (homebrew and system files, settings, the emuMMC, games on the memory card, saves and backups,
/// screenshots and videos, files of the console's own storage, everything else), three destination
/// layouts (A partition, B file, C files only) with what each carries and whether the selection fits,
/// what to leave out to make it fit, and a `plan_hash`. `request` is `ClonePlanRequest`
/// (`{ source, keep?, skip_game?, skip_folder?, layout?, to?, to_size?, margin_percent?, cluster_kib? }`);
/// the keys are found by the app. Nothing is written to any card; the main card is refused as a
/// destination. Progress arrives as `games://progress`.
#[tauri::command]
pub async fn cmd_games_clone_plan(
    app: tauri::AppHandle,
    request: api::ClonePlanRequest,
) -> ApiResult<serde_json::Value> {
    blocking(move || {
        // The clone plan names the source card; the engine reads that card with its own keys when `keys` is left out.
        api::clone_plan(&request, api::MAIN_CARD_LABEL, &emitter(app))
    })
    .await
}

/// `{ installed: "23.5.0" | null }`.
#[tauri::command]
pub async fn cmd_games_firmware_status(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
) -> ApiResult<api::FirmwareStatus> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::firmware_status(&target)
    })
    .await
}

/// Read-only plan of installing a firmware folder (`hardware` = "mariko" | "erista"):
/// `{ nca_to_add, bytes_to_add, nca_to_remove, ... }`.
#[tauri::command]
pub async fn cmd_games_firmware_plan(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    firmware_dir: String,
    hardware: String,
) -> ApiResult<crate::core::fwinstall::PlanReport> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::firmware_plan(&target, Path::new(&firmware_dir), &hardware)
    })
    .await
}

/// Undo files the apply step saved, newest first: `[{ path, exists, delta_id, info }]`.
#[tauri::command]
pub async fn cmd_games_undo_files() -> ApiResult<Vec<api::UndoInfo>> {
    blocking(api::undo_files).await
}

/// Puts the card back as it was before a delta: applies the undo file. `confirm` is the undo
/// file's `delta_id`. Same result and errors as `cmd_games_delta_apply`.
#[tauri::command]
pub async fn cmd_games_undo(
    app: tauri::AppHandle,
    undo_file: String,
    confirm: String,
) -> ApiResult<api::ApplyResult> {
    blocking(move || api::undo_delta(Path::new(&undo_file), &confirm, &emitter(app))).await
}

/// Read-only plan of the card health check's SAFE clean-ups (console storage only):
/// `{ safe_fixes: { archive_bits[], empty_hash_folders[] }, findings[], archive_bits, empty_folders,
/// fixable, plan_hash }`.
#[tauri::command]
pub async fn cmd_games_fix_plan(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
) -> ApiResult<api::FixPlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::fix_plan(&target, &NoProgress)
    })
    .await
}

/// Builds the safe clean-ups as a delta file (never the card, never the main card). `confirm` is
/// `cmd_games_fix_plan`'s `plan_hash`. Same result as every build; apply the delta with
/// `cmd_games_delta_apply` (its undo file puts the card back). `report` is
/// `{ archive_bits_set, empty_folders_removed }`.
#[tauri::command]
pub async fn cmd_games_fix_build(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::fix_build(&target, &output, &confirm, &emitter(app))
    })
    .await
}

/// Read-only plan of removing SEVERAL titles at once: `items` is `[{ title_id, cascade }]`. Returns
/// `{ items[{ title_id, cascade, plan, game, covered_by }], executable, refusals[{ title_id, code,
/// message }], export, totals, plan_hash }`. With `options.export_first` and `options.export_dir` every
/// game is planned to be exported to NSP first (`export.jobs`).
#[tauri::command]
pub async fn cmd_games_uninstall_bulk_plan(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    items: Vec<api::UninstallItem>,
    options: UninstallOptions,
) -> ApiResult<api::BulkUninstallPlanView> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::uninstall_bulk_plan(&target, &items, &options, &NoProgress)
    })
    .await
}

/// Builds the removal of several titles as ONE delta file (and, with `options.export_first`, exports
/// and verifies every game to NSP first: a failed export stops everything before anything is removed).
/// `confirm` is the bulk plan's `plan_hash`. Same result shape as every build; `report` is
/// `{ items[{ title_id, status: "removed"|"covered" }], exports[], sd_cleanup }`. Games stored on the
/// memory card keep their files there until the delta is applied and `cmd_games_uninstall_finish` ran.
#[tauri::command]
pub async fn cmd_games_uninstall_bulk_build(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    items: Vec<api::UninstallItem>,
    options: UninstallOptions,
    output: BuildOutput,
    confirm: String,
) -> ApiResult<api::BuildResult> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::uninstall_bulk_build(&target, &items, &options, &output, &confirm, &emitter(app))
    })
    .await
}

/// After a removal's delta was applied: deletes the removed games' files from the memory card and takes
/// them out of the SD content database. Call it once with any title of the removal (bulk or not);
/// repeating it is harmless (`already_complete: true`). `confirm` repeats the title id. Returns
/// `{ application, titles[], already_complete, report: { database_entries_removed, files_deleted,
/// files_kept } }`.
#[tauri::command]
pub async fn cmd_games_uninstall_finish(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    confirm: String,
) -> ApiResult<serde_json::Value> {
    let ws = workspace_of(&state);
    blocking(move || {
        let target = api::resolve_target(&keyed(&ws, target), api::MAIN_CARD_LABEL)?;
        api::uninstall_finish(&target, &title_id, &confirm, &emitter(app))
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// The work queue (core::queue): add operations, then run it; progress arrives as `games://progress`.

/// The queue as the screen shows it: `{ path, queue, state_text, labels }` (see `api::QueueView`).
#[tauri::command]
pub async fn cmd_queue_list() -> ApiResult<api::QueueView> {
    blocking(api::queue_view).await
}

/// Adds installing `package` to the queue; returns the new item id.
#[tauri::command]
pub async fn cmd_queue_add_install(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    package: String,
    options: InstallOptions,
) -> ApiResult<u64> {
    let ws = workspace_of(&state);
    blocking(move || api::queue_add_install(keyed(&ws, target), Path::new(&package), &options))
        .await
}

/// Adds removing a game (or update, or DLC) to the queue; returns the new item id.
#[tauri::command]
pub async fn cmd_queue_add_uninstall(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    options: UninstallOptions,
) -> ApiResult<u64> {
    let ws = workspace_of(&state);
    blocking(move || api::queue_add_uninstall(keyed(&ws, target), &title_id, &options)).await
}

/// Adds a move to the queue. Running it builds the move, (with `apply`) applies its delta and then
/// tidies up the old storage; the item shows `state: "finishing"` until that worked.
#[tauri::command]
pub async fn cmd_queue_add_move(
    state: tauri::State<'_, crate::AppState>,
    target: TargetSpec,
    title_id: String,
    to: String,
) -> ApiResult<u64> {
    let ws = workspace_of(&state);
    blocking(move || api::queue_add_move(keyed(&ws, target), &title_id, &to)).await
}

/// Removes finished items (or everything with `all`); returns how many were removed.
#[tauri::command]
pub async fn cmd_queue_clear(all: Option<bool>) -> ApiResult<usize> {
    blocking(move || api::queue_clear(all.unwrap_or(false))).await
}

/// Runs the queue once (safe to call again after any stop). `dry_run` plans only. With `apply`
/// the prepared deltas are written to the card through the helper, and `confirmed` must be true
/// (the user said yes to writing the card). Returns the run report
/// `{ dry_run, batches[], waiting_for_apply[], failed[], cancelled, finished }`.
#[tauri::command]
pub async fn cmd_queue_run(
    app: tauri::AppHandle,
    dry_run: Option<bool>,
    apply: Option<bool>,
    confirmed: Option<bool>,
) -> ApiResult<crate::core::queue::RunReport> {
    let options = api::QueueRunOptions {
        dry_run: dry_run.unwrap_or(false),
        apply: apply.unwrap_or(false),
        confirmed: confirmed == Some(true),
    };
    blocking(move || api::queue_run(&options, &emitter(app))).await
}
