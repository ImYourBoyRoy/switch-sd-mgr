// ./src-tauri/src/commands/care.rs
//! Tauri commands of card care: every card classified, the truth about one card, the newest versions, app icons, the app catalogue and, since
//! phase 3, "make this card current" (`cmd_care_plan`, `cmd_care_build`, `cmd_care_apply`, `cmd_care_verify`, `cmd_care_undo`, `cmd_care_runs`).
//! Operational Notes: thin wrappers over `core::api` (`care_cards`, `care_status`, `firmware_latest`, `care_plan`, ...), the same JSON as
//! the MCP tools of those names and `switch-sd-mgr games care-cards`, `care-status`, `care-plan`, ... The reading commands read files and,
//! only when the request says `refresh`, ask the online sources (conditional requests, cached; offline the last answers are used and the
//! result says so). `cmd_care_build` writes only on this computer; `cmd_care_apply` and `cmd_care_undo` write the card's files through the
//! journaled writer, behind the one main-card gate in `core::api`, and need the plan hash (or the run id) as `confirm`. Each command runs on a blocking thread and rejects with an
//! `ApiError` object (`{ code, message, hint }`). `cmd_care_status` emits the usual `games://progress` events. The front end
//! never sends a keys path: for the deeper read the commands find the keys file themselves.
use crate::core::api::{
    self, ApiError, ApiResult, BootMenuApplyView, BootMenuPlanRequest, BootMenuPlanView,
    BootMenuStatusRequest, BootMenuStatusView, BootMenuUndoView, CareApplyView, CareBuildView,
    CareConfirmRequest, CareLeaveAloneRequest, CareLeaveAloneView, CarePlanRequest,
    CareRunsRequest, CareRunsView, CareStatusRequest, CareUndoView, CareVerifyRequest,
    CareVerifyView, CatalogListRequest, CatalogListView, EmummcBackupImageRequest,
    EmummcBackupPlanRequest, EmummcBackupPlanView, EmummcBackupRecordView, EmummcBackupRequest,
    EmummcBackupVerifyView, EmummcBackupView, EmummcBackupsRequest, EmummcBackupsView,
    EmummcFirmwareRequest, EmummcFirmwareView, EmummcRestoreRequest, EmummcRestoreView, ErrorCode,
    FirmwareFetchRequest, FirmwareFetchView, FirmwareLatestRequest, FirmwarePlaceRequest,
    FirmwarePlaceView, FnProgress, IconRequest, IconView, OwnFilesApplyView, OwnFilesRequest,
    OwnFilesSaveRequest, OwnFilesSaveView, OwnFilesView, ProgressEvent,
};
use crate::core::care::{CareCardsView, CareStatusView, FirmwareLatestView};
use crate::core::carecurrent::CarePlan;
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
/// firmware verdict, themes, install records and `issues` (what is missing or out of date, in three plain parts).
/// `request.refresh` asks the online sources; without it the network is not used.
#[tauri::command]
pub async fn cmd_care_status(
    app: tauri::AppHandle,
    request: CareStatusRequest,
) -> ApiResult<CareStatusView> {
    blocking(move || {
        // The deeper read finds the keys by itself, card by card: each card with its OWN `switch/prod.keys` first (`keyfile::resolve_for_card`).
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_status(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// The newest official firmware, what the latest Atmosphere and Hekate support, the most a current card can use and the
/// newest verified copy the firmware source offers. `request.refresh` asks the online sources; without it the cache is used.
#[tauri::command]
pub async fn cmd_firmware_latest(request: FirmwareLatestRequest) -> ApiResult<FirmwareLatestView> {
    blocking(move || api::firmware_latest(&request)).await
}

/// Downloads a system update from the firmware source (or reuses the proven copy on this computer) and proves it: the SHA-256 GitHub published, the
/// whole zip, its contents (only system update files, no key file, each file's own hash) and the room on `request.card`. Writes only the downloads
/// folder on this computer, never a card. `request.confirm` is the version. Progress on `games://progress` (`operation: "firmware_fetch"`, stages
/// `download` and `prove`, with `found.bytes` and `found.bytes_total`).
#[tauri::command]
pub async fn cmd_firmware_fetch(
    app: tauri::AppHandle,
    request: FirmwareFetchRequest,
) -> ApiResult<FirmwareFetchView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::firmware_fetch(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Puts the newest firmware that Atmosphere and Hekate support in the card's firmware folder (Daybreak's folder) as ONE call: finds the
/// version, plans, downloads and proves it, builds, applies through the journaled writer and re-reads the card. `request.dry_run` only says
/// what would happen (and `needs_approval` when the folder is not empty); `request.overwrite` approves emptying a folder that holds something
/// (every file saved first, Undo restores them). Never the main card. Progress on `games://progress` (`operation`: `firmware_place`,
/// `care_build`, `care_apply`).
#[tauri::command]
pub async fn cmd_firmware_place(
    app: tauri::AppHandle,
    request: FirmwarePlaceRequest,
) -> ApiResult<FirmwarePlaceView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::firmware_place(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Updates the card's emuMMC to the newest firmware that Atmosphere and Hekate support, offline, through the delta writer: the install is
/// prepared on this computer (the card is only read), applied by the one card writer with an undo file saved first, and read back. The boot
/// packages are discovered from the emuMMC and refused when not proven. `request.dry_run` writes nothing; a real run needs `request.confirm` (the
/// version). Never the main card. Progress on `games://progress` (`operation`: `emummc_firmware`, `apply_delta`).
#[tauri::command]
pub async fn cmd_emummc_firmware(
    app: tauri::AppHandle,
    request: EmummcFirmwareRequest,
) -> ApiResult<EmummcFirmwareView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::emummc_firmware(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Puts the card's emuMMC back from a backup image of its partition, as a delta through the one card writer: the card and the image are compared in
/// full (read-only), only the areas that differ are written (the original bytes saved to an undo file first), then read back and compared with the
/// image. `request.dry_run` writes nothing; a real run needs `request.confirm` (the plan's `plan_hash`). Never the main card. Progress on
/// `games://progress` (`operation`: `emummc_restore`, `apply_delta`).
#[tauri::command]
pub async fn cmd_emummc_restore(
    app: tauri::AppHandle,
    request: EmummcRestoreRequest,
) -> ApiResult<EmummcRestoreView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::emummc_restore(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Lists the backup images (`.img`) of an emuMMC that `cmd_emummc_restore` can choose from, newest first, with their size, date, whether a
/// `.sha256` file sits next to them and (with `request.card`) whether each has the size of that card's emuMMC partition. Read-only: nothing is
/// read from the images, so a person never has to type a path.
#[tauri::command]
pub async fn cmd_emummc_backups(request: EmummcBackupsRequest) -> ApiResult<EmummcBackupsView> {
    blocking(move || api::emummc_backups(&request, api::MAIN_CARD_LABEL)).await
}

/// What a backup of the card's emuMMC would be (read-only): which emuMMC, the image's size, where it would go, whether it fits with 15 GiB left
/// free, how long it may take, and the plan hash `cmd_emummc_backup` needs. The card is only read.
#[tauri::command]
pub async fn cmd_emummc_backup_plan(
    request: EmummcBackupPlanRequest,
) -> ApiResult<EmummcBackupPlanView> {
    blocking(move || api::emummc_backup_plan(&request, api::MAIN_CARD_LABEL)).await
}

/// Backs up the card's emuMMC to the backups folder on this computer (never writes a card): copied read-only, hashed in the same pass, written with
/// its checksum and record, then read back and compared. `request.confirm` is the plan's hash. Stoppable (`games://progress`, `operation`:
/// `emummc_backup`, stages `backup_copy` and `backup_verify` with bytes); a stop deletes what was made.
#[tauri::command]
pub async fn cmd_emummc_backup(
    app: tauri::AppHandle,
    request: EmummcBackupRequest,
) -> ApiResult<EmummcBackupView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::emummc_backup(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Reads a backup image again and compares it with its record; writes only the record's check date. `games://progress`: `emummc_backup_verify`.
#[tauri::command]
pub async fn cmd_emummc_backup_verify(
    app: tauri::AppHandle,
    request: EmummcBackupImageRequest,
) -> ApiResult<EmummcBackupVerifyView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::emummc_backup_verify(&request, &progress)
    })
    .await
}

/// Makes the record of a backup image that has none (hashes it, reads its firmware when the keys allow). `games://progress`: `emummc_backup_record`.
#[tauri::command]
pub async fn cmd_emummc_backup_record(
    app: tauri::AppHandle,
    request: EmummcBackupImageRequest,
) -> ApiResult<EmummcBackupRecordView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::emummc_backup_record(&request, &progress)
    })
    .await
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

/// Plans making one card current (read-only): the exact steps, sizes, origins, the themes switched off first, what was left out and why,
/// and the `plan_hash` the next steps need. `request.refresh` asks the online sources. Progress on `games://progress`.
#[tauri::command]
pub async fn cmd_care_plan(app: tauri::AppHandle, request: CarePlanRequest) -> ApiResult<CarePlan> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_plan(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Prepares the plan's files on this computer (downloads proven, unpacked, listed with their final hashes). Writes nothing to the card.
/// `request.confirm` is the plan hash. Progress on `games://progress` (`operation: "care_build"`).
#[tauri::command]
pub async fn cmd_care_build(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<CareBuildView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_build(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Makes the card current: applies the prepared files through the journal on the card, writes the card's record and re-reads the card.
/// Never the main card. `request.confirm` is the plan hash. Progress on `games://progress` (`operation: "care_apply"`).
#[tauri::command]
pub async fn cmd_care_apply(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<CareApplyView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_apply(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Re-reads the card and compares it with a run (read-only).
#[tauri::command]
pub async fn cmd_care_verify(
    app: tauri::AppHandle,
    request: CareVerifyRequest,
) -> ApiResult<CareVerifyView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_verify(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Puts a run back exactly (the card's files). `request.confirm` is the run id. Never the main card.
#[tauri::command]
pub async fn cmd_care_undo(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<CareUndoView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_undo(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// The care runs of one card on this computer and any run still journaled on the card (read-only).
#[tauri::command]
pub async fn cmd_care_runs(request: CareRunsRequest) -> ApiResult<CareRunsView> {
    blocking(move || api::care_runs(&request, api::MAIN_CARD_LABEL)).await
}

/// The boot menu of one card in plain words (read-only): every Hekate entry with what it starts, whether it starts by itself, whether the
/// files it points to are there, the waiting time, the card's pictures and the three entries that can be added.
#[tauri::command]
pub async fn cmd_boot_menu_status(request: BootMenuStatusRequest) -> ApiResult<BootMenuStatusView> {
    blocking(move || api::boot_menu_status(&request, api::MAIN_CARD_LABEL)).await
}

/// Plans one change to the boot menu (read-only for the card): the sentence, what changes, what stays, warnings, refusals and the plan hash.
#[tauri::command]
pub async fn cmd_boot_menu_plan(request: BootMenuPlanRequest) -> ApiResult<BootMenuPlanView> {
    blocking(move || api::boot_menu_plan(&request, api::MAIN_CARD_LABEL)).await
}

/// Writes the planned menu file through the journaled writer and reads it back. `request.confirm` is the plan hash. Never the main card.
/// Progress on `games://progress` (`operation: "boot_menu_apply"`).
#[tauri::command]
pub async fn cmd_boot_menu_apply(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<BootMenuApplyView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::boot_menu_apply(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Remembers (or, with `request.stop`, forgets) "leave this one alone" for one thing on a card, in the card's install record, through the
/// journaled writer (the old record is saved first; `cmd_care_undo` puts it back). Never the main card. Progress on `games://progress`
/// (`operation: "care_leave_alone"`).
#[tauri::command]
pub async fn cmd_care_leave_alone(
    app: tauri::AppHandle,
    request: CareLeaveAloneRequest,
) -> ApiResult<CareLeaveAloneView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::care_leave_alone(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Puts a boot menu change back exactly. `request.confirm` is the run id. Never the main card.
#[tauri::command]
pub async fn cmd_boot_menu_undo(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<BootMenuUndoView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::boot_menu_undo(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Your own folder compared with one card (read-only): which files are on the card, which are missing, which differ, and which are left out
/// and why. Nothing is written and no plan is kept.
#[tauri::command]
pub async fn cmd_own_files_status(request: OwnFilesRequest) -> ApiResult<OwnFilesView> {
    blocking(move || api::own_files_status(&request, api::MAIN_CARD_LABEL)).await
}

/// Plans putting your own files on a card (read-only for the card): the sentence, every file, what is left out and the plan hash.
#[tauri::command]
pub async fn cmd_own_files_plan(request: OwnFilesRequest) -> ApiResult<OwnFilesView> {
    blocking(move || api::own_files_plan(&request, api::MAIN_CARD_LABEL)).await
}

/// Puts the planned files on the card through the journaled writer and reads each back. `request.confirm` is the plan hash. Progress on
/// `games://progress` (`operation: "own_files_apply"`).
#[tauri::command]
pub async fn cmd_own_files_apply(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<OwnFilesApplyView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::own_files_apply(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Puts a run of your own files back exactly. `request.confirm` is the run id.
#[tauri::command]
pub async fn cmd_own_files_undo(
    app: tauri::AppHandle,
    request: CareConfirmRequest,
) -> ApiResult<CareUndoView> {
    blocking(move || {
        let progress = FnProgress(move |event: &ProgressEvent| {
            let _ = app.emit(PROGRESS_EVENT, event);
        });
        api::own_files_undo(&request, api::MAIN_CARD_LABEL, &progress)
    })
    .await
}

/// Which of the things you put on a card yourself your folder does not have yet (read-only).
#[tauri::command]
pub async fn cmd_own_files_save_plan(request: OwnFilesSaveRequest) -> ApiResult<OwnFilesSaveView> {
    blocking(move || api::own_files_save_plan(&request, api::MAIN_CARD_LABEL)).await
}

/// Copies those files from the card into your folder (`request.confirm` is the plan hash). The card is only read.
#[tauri::command]
pub async fn cmd_own_files_save(request: OwnFilesSaveRequest) -> ApiResult<OwnFilesSaveView> {
    blocking(move || api::own_files_save(&request, api::MAIN_CARD_LABEL)).await
}
