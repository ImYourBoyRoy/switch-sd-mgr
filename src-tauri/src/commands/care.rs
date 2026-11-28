// ./src-tauri/src/commands/care.rs
//! Tauri commands of card care (read-only): every card classified, the truth about one card, the newest versions, app icons and the app catalogue.
//! Operational Notes: thin wrappers over `core::api` (`care_cards`, `care_status`, `firmware_latest`), the same JSON as the MCP
//! tools of those names and `switch-sd-mgr games care-cards`, `care-status` and `firmware-latest`. Nothing here writes a card or a
//! device: the commands read files and, only when the request says `refresh`, ask the online sources (conditional requests,
//! cached; offline the last answers are used and the result says so). Each command runs on a blocking thread and rejects with an
//! `ApiError` object (`{ code, message, hint }`). `cmd_care_status` emits the usual `games://progress` events. The front end
//! never sends a keys path: for the deeper read the commands find the keys file themselves.
use crate::core::api::{
    self, ApiError, ApiResult, CareStatusRequest, CatalogListRequest, CatalogListView, ErrorCode,
    FirmwareLatestRequest, FnProgress, IconRequest, IconView, ProgressEvent,
};
use crate::core::care::{CareCardsView, CareStatusView, FirmwareLatestView};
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

/// Every attached card, classified by what is on it: `{ looked_at, write_lock, cards: [{ id, label, device, kind, evidence,
/// writable, writable_reason, facts, ... }] }`. The main card is listed and marked `writable: false`.
#[tauri::command]
pub async fn cmd_care_cards() -> ApiResult<CareCardsView> {
    blocking(|| api::care_cards(api::MAIN_CARD_LABEL)).await
}

/// The truth about one card (`request.card`, `card:LABEL`) or every card: versions read from the card's own files, the
/// system software verdict, themes, install records and `issues` (what is missing or out of date, in three plain parts).
/// `request.refresh` asks the online sources; without it the network is not used.
#[tauri::command]
pub async fn cmd_care_status(
    state: tauri::State<'_, crate::AppState>,
    app: tauri::AppHandle,
    request: CareStatusRequest,
) -> ApiResult<CareStatusView> {
    let (workspace, sd) = {
        let cm = state.config_mgr.lock().unwrap_or_else(|e| e.into_inner());
        (cm.workspace_root.clone(), cm.sd_root.clone())
    };
    blocking(move || {
        let mut request = request;
        if request.deep && request.keys.is_none() {
            let mounts = api::plugged_card_mounts();
            if let Some((path, _)) =
                crate::core::keyfile::locate_with(&workspace, Some(&sd), &mounts)
            {
                request.keys = Some(path.display().to_string());
            }
        }
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_status(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// The newest official system software, what the latest Atmosphere and Hekate support, the most a current card can use and the
/// newest verified copy the firmware source offers. `request.refresh` asks the online sources; without it the cache is used.
#[tauri::command]
pub async fn cmd_firmware_latest(request: FirmwareLatestRequest) -> ApiResult<FirmwareLatestView> {
    blocking(move || api::firmware_latest(&request)).await
}

/// One app icon as a data URL: `request.kind` `nro` (the picture inside an app file on `request.card`, at `request.path`) or `catalog`
/// (the store's picture for `request.name`; downloaded only with `request.network`). `found: false` with a reason is not an error.
#[tauri::command]
pub async fn cmd_icon_get(request: IconRequest) -> ApiResult<IconView> {
    blocking(move || api::icon_get(&request, api::MAIN_CARD_LABEL)).await
}

/// The app catalogue as one list: the starter apps merged with the Homebrew App Store catalogue, searched, filtered and paged by the
/// engine. `request.refresh` asks the store (one conditional request); without it the last copy is shown with its age.
#[tauri::command]
pub async fn cmd_catalog_list(request: CatalogListRequest) -> ApiResult<CatalogListView> {
    blocking(move || api::catalog_list(&request)).await
}
