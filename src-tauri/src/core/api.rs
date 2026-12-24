// ./src-tauri/src/core/api.rs
//! One service layer over the console-content features: cards, installed titles, install and
//! uninstall planning, delta building, the card write step, NSP export and the SD listing.
//! Operational Notes: the GUI (Tauri commands in `commands/games.rs`), the MCP server
//! (`core/mcp.rs`) and tests all call this module; the CLI in `main.rs` keeps its own printing
//! wrappers over the same core. Every mutating operation is split in three: PLAN (read-only, returns
//! a `plan_hash`), BUILD (needs that hash as `confirm`; writes a delta file, an image copy or the SD
//! files, never a block device) and APPLY (the only card write: the Rust `delta-apply` engine in
//! `core::cardapply`, run elevated through the one-time passwordless helper (`helper-install`, Linux) or
//! the operating system prompt; needs the delta's id as `confirm`). Operations are serialized by a
//! global lock, report progress through `Progress`, check cancellation between stages and return
//! `ApiError` values with stable codes. Nothing here types, reads or stores a password.
use super::deltaapply::{ApplyReport, ApplyStatus};
use super::{
    bootmenu, cardapply, cardgames, cardhealth, cardrecord, cards, care, careapps, carecontent,
    carecurrent, carefirmware, careonline, carestage, caretidy, carewrite, catalog, emmcbackup,
    emmcfw, emmcrestore, finishjournal, fwinstall, gamelibrary, gamescheck, guard, healthfiles,
    installer as inst, installplan, keyfile, library, libraryfolders, moveplan, mover, namesdb,
    nand, nandstore, nspfile, nspwrite, overlay as ov, sdinstall as sdi, sdstorage as sdx, setup,
    sysnand, titleinfo, titlenames, titles, uninstallplan as up, userdata,
};
use crate::platform::{self, GateError};
use anyhow::{Context, anyhow};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAIN_CARD_LABEL: &str = guard::MAIN_CARD_LABEL;
/// The command that installs the passwordless card-write helper (Linux, once). `helper_status`
/// gives the exact form for the program a person is running.
pub const HELPER_SETUP_COMMAND: &str = crate::platform::helper::SETUP_COMMAND;
/// Default byte offset of the GPP inside a regular emuMMC partition image file.
pub const IMAGE_FILE_BASE_OFFSET: u64 = 25_165_824;

// ---------------------------------------------------------------------------------------------
// Errors

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidArgument,
    NotFound,
    /// A safety rule or a plan refusal stopped the operation.
    Refused,
    /// Another heavy operation is running.
    Busy,
    Cancelled,
    Io,
    Unsupported,
    /// The passwordless card-write helper is not installed or not allowed.
    HelperMissing,
    /// The confirmation token is missing or does not match the current plan or delta.
    ConfirmationRequired,
    PathNotAllowed,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    pub hint: Option<String>,
    /// What was not changed, when the default for the code does not fit (for example an update that
    /// could not be downloaded). Left out of the JSON when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_safe: Option<String>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            still_safe: None,
        }
    }
    /// Says what stays safe when the usual wording for the error code does not fit.
    pub fn safe(mut self, still_safe: impl Into<String>) -> Self {
        self.still_safe = Some(still_safe.into());
        self
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message)
    }
    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Refused, message)
    }
}

/// An error in the three parts every message to a person has: what happened, what is still safe,
/// what to do next (docs/PRODUCT_DESIGN.md section 2).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlainError {
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

/// The three-part plain message for an error that only has text (the older command-line commands report
/// plain `String` errors). The kind is recognised from the words of the message, so each kind gets its
/// own "what is still safe" and "what to do" instead of one text for everything.
pub fn plain_from_message(message: &str) -> PlainError {
    let m = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    let (safe, todo) = if has(&[
        "could not find a workspace",
        "workspace is not a directory",
        "unable to resolve workspace",
    ]) {
        (
            "Nothing was changed.",
            "Run the command from the program's own folder, or pass --workspace PATH (the folder that contains configs/).",
        )
    } else if has(&["prod.keys", "--keys", "keys file"])
        && has(&[
            "not found",
            "no such file",
            "missing",
            "cannot read",
            "unable to read",
            "could not read",
        ])
    {
        (
            "Nothing was changed. Your keys were not printed or sent anywhere.",
            "Pass --keys with the path of your console's prod.keys, or put the file in ~/.switch/ (it never leaves your computer).",
        )
    } else if has(&[
        "add --yes",
        "re-run with --yes",
        "needs --yes",
        "--apply needs",
        "--unverified-ok",
    ]) {
        (
            "Nothing was changed: this was only a plan.",
            "Look at the plan, then run the same command again with --yes (and --apply where it says so) to go ahead.",
        )
    } else if has(&["refus", "main card"]) {
        (
            "Nothing was changed, and the main card is never written.",
            "Read the reason, change the request (a test card, an image copy, a newer package) and try again.",
        )
    } else if has(&["mounted", "resource busy", "is busy", "in use by"]) {
        (
            "Nothing was changed.",
            "Eject or unmount the card (all its drives) and close any program using the file, then try again.",
        )
    } else if has(&[
        "no space left",
        "not enough free space",
        "not enough space",
        "disk full",
    ]) {
        (
            "Nothing was left half written: a step that ran out of room is undone or can be run again.",
            "Free some space (or pick a bigger drive) and run the command again.",
        )
    } else if has(&[
        "permission denied",
        "access is denied",
        "read-only file system",
        "operation not permitted",
        "not permitted",
    ]) {
        (
            "Nothing was changed.",
            "Check that you may read or write there (a locked card reader, a folder owned by another user). Reading a card without rights needs `sudo switch-sd-mgr helper-install` once.",
        )
    } else if has(&[
        "network",
        "dns",
        "timed out",
        "timeout",
        "connection",
        "tls",
        "rate limit",
        "error sending request",
        "offline",
    ]) {
        (
            "Nothing was installed or changed: a download that stops is thrown away.",
            "Check the internet connection and try again (for GitHub's rate limit, set GITHUB_TOKEN).",
        )
    } else if has(&[
        "no such file",
        "not found",
        "does not exist",
        "cannot find",
        "is not a directory",
        "no attached disk",
        "not an attached disk",
    ]) {
        (
            "Nothing was changed.",
            "Check the name or path. A card is named card:LABEL and must be plugged in; `switch-sd-mgr cards` lists what is attached.",
        )
    } else if has(&[
        "damaged",
        "corrupt",
        "mismatch",
        "does not match",
        "checksum",
    ]) {
        (
            "Nothing was changed; the damaged item was not used.",
            "Get a fresh copy of the file (or build the change again) and try again.",
        )
    } else if has(&["give at least", "no source ids", "requires", "missing"]) {
        (
            "Nothing was changed.",
            "Run the command with --help to see the exact arguments.",
        )
    } else {
        (
            "The step that failed changed nothing; steps that finished before it are as they were.",
            "Read the message above, fix what it names and run the command again (--help shows the flags).",
        )
    };
    PlainError {
        what_happened: message.to_string(),
        still_safe: safe.to_string(),
        what_to_do: todo.to_string(),
    }
}

impl ApiError {
    /// The three-part message for this error: `what_happened` is the message itself, `still_safe` says
    /// what was not changed (the plan, build and apply steps each change only what their step is for),
    /// and `what_to_do` is the hint when there is one, else the usual next step for the code.
    pub fn plain(&self) -> PlainError {
        let still_safe = match self.code {
            ErrorCode::InvalidArgument
            | ErrorCode::NotFound
            | ErrorCode::Refused
            | ErrorCode::Busy
            | ErrorCode::Unsupported
            | ErrorCode::HelperMissing
            | ErrorCode::ConfirmationRequired
            | ErrorCode::PathNotAllowed => "Nothing was changed.",
            ErrorCode::Cancelled => {
                "Nothing was changed after the last finished step. Running it again continues safely."
            }
            ErrorCode::Io | ErrorCode::Internal => {
                "Nothing was applied to the card's console storage. If a move or a removal was under way, run the card health check to see where things stand; finishing steps are safe to repeat."
            }
        };
        let default_todo = match self.code {
            ErrorCode::InvalidArgument => {
                "Check the command's help for the right arguments and try again."
            }
            ErrorCode::NotFound => {
                "Check the name or path, and that the card is plugged in (list the cards to see them)."
            }
            ErrorCode::Refused => "Read the reason, change the request and plan again.",
            ErrorCode::Busy => "Wait for the other operation to finish, then try again.",
            ErrorCode::Cancelled => "Run it again when you are ready.",
            ErrorCode::Io => {
                "Check that the card and the folder are plugged in and writable, then try again."
            }
            ErrorCode::Unsupported => {
                "Build the change here and apply it on a computer that supports it (Linux)."
            }
            ErrorCode::HelperMissing => {
                "Install the card helper once (see the helper status), then try again."
            }
            ErrorCode::ConfirmationRequired => {
                "Plan again and pass the new plan_hash (or the delta id) as the confirmation."
            }
            ErrorCode::PathNotAllowed => "Use a folder the server was started with (--allow-root).",
            ErrorCode::Internal => {
                "Try again. If it keeps happening, report it with the text above."
            }
        };
        PlainError {
            what_happened: self.message.clone(),
            still_safe: self
                .still_safe
                .clone()
                .unwrap_or_else(|| still_safe.to_string()),
            what_to_do: self
                .hint
                .clone()
                .unwrap_or_else(|| default_todo.to_string()),
        }
    }

    /// The error as JSON with the three plain parts next to `code`, `message` and `hint`.
    pub fn to_plain_json(&self) -> serde_json::Value {
        let plain = self.plain();
        serde_json::json!({
            "code": self.code,
            "message": self.message,
            "hint": self.hint,
            "still_safe": plain.still_safe,
            "what_to_do": plain.what_to_do,
        })
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        let message = format!("{error:#}");
        let lower = message.to_lowercase();
        let code = if lower.contains("is refused")
            || lower.contains("refus")
            || lower.contains("main card")
        {
            ErrorCode::Refused
        } else if lower.contains("no such file") || lower.contains("not found") {
            ErrorCode::NotFound
        } else if lower.contains("permission denied") || lower.contains("unable to") {
            ErrorCode::Io
        } else {
            ErrorCode::Internal
        };
        Self::new(code, message)
    }
}

impl From<std::io::Error> for ApiError {
    fn from(error: std::io::Error) -> Self {
        Self::new(ErrorCode::Io, error.to_string())
    }
}

// ---------------------------------------------------------------------------------------------
// Progress, cancellation and the operation lock

/// One progress event (the same JSON on every face: the `games://progress` event of the app, the MCP progress
/// notifications and the command line's standard error). `found` and `discovered` are optional extras that the
/// long reads fill in so a screen can show what the work is finding while it runs: `found` holds running counts
/// (absolute, newest wins: for a library scan `games`, `updates`, `extras`, `damaged`), `discovered` the things
/// found since the previous event (a short friendly label, never a path).
#[derive(Debug, Clone, Serialize, Default)]
pub struct ProgressEvent {
    pub operation: String,
    pub stage: String,
    pub message: String,
    pub done: Option<u64>,
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<BTreeMap<String, u64>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub discovered: Vec<Discovery>,
}

/// Something found while a read was running ("Garden Friends", kind `game`; "Atmosphere 1.12.2", kind `homebrew`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Discovery {
    /// Stable within one run, so a screen never shows the same thing twice.
    pub id: String,
    pub label: String,
    /// For a library: `game`, `update` or `extra`. Free for other reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// For update checks: `current`, `update` or `missing`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// A partial result a screen can draw at once (for the games read: the name, maker, version label and picture of one game).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

/// Receives progress and tells whether the caller asked to stop. Cancellation is checked between
/// stages and between packages; a single streaming copy is not interrupted halfway.
pub trait Progress: Send + Sync {
    fn report(&self, event: &ProgressEvent);
    fn is_cancelled(&self) -> bool {
        cancel_requested()
    }
}

pub struct NoProgress;

impl Progress for NoProgress {
    fn report(&self, _event: &ProgressEvent) {}
}

/// Forwards events to a closure (for example a Tauri event emitter).
pub struct FnProgress<F: Fn(&ProgressEvent) + Send + Sync>(pub F);

impl<F: Fn(&ProgressEvent) + Send + Sync> Progress for FnProgress<F> {
    fn report(&self, event: &ProgressEvent) {
        (self.0)(event)
    }
}

static CANCEL: AtomicBool = AtomicBool::new(false);

/// Asks the running operation to stop at its next stage boundary.
pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

pub fn cancel_requested() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

fn stage(progress: &dyn Progress, operation: &str, stage: &str, message: &str) -> ApiResult<()> {
    if progress.is_cancelled() {
        return Err(ApiError::new(
            ErrorCode::Cancelled,
            "cancelled by the caller",
        ));
    }
    progress.report(&ProgressEvent {
        operation: operation.into(),
        stage: stage.into(),
        message: message.into(),
        done: None,
        total: None,
        ..Default::default()
    });
    Ok(())
}

static BUSY: Mutex<Option<String>> = Mutex::new(None);

/// Held by the one heavy operation that is running; dropping it frees the lock.
pub struct OperationGuard(());

impl OperationGuard {
    pub fn acquire(name: &str) -> ApiResult<Self> {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(current) = busy.as_ref() {
            return Err(ApiError::new(
                ErrorCode::Busy,
                format!("another operation is running: {current}"),
            ));
        }
        *busy = Some(name.to_string());
        CANCEL.store(false, Ordering::SeqCst);
        Ok(Self(()))
    }
}

impl Drop for OperationGuard {
    fn drop(&mut self) {
        *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub fn current_operation() -> Option<String> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---------------------------------------------------------------------------------------------
// Path policy (used by the MCP server; the GUI may use it too)

#[derive(Debug, Clone, Default)]
pub struct PathPolicy {
    roots: Vec<PathBuf>,
}

impl PathPolicy {
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            roots: roots
                .into_iter()
                .filter_map(|r| std::fs::canonicalize(&r).ok().or(Some(r)))
                .collect(),
        }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Resolves `path` (an existing file or a not yet existing output below an existing folder)
    /// and requires it to lie inside one of the allowed roots. Symlinks are resolved first.
    pub fn check(&self, path: &Path) -> ApiResult<PathBuf> {
        let resolved = match std::fs::canonicalize(path) {
            Ok(p) => p,
            Err(_) => {
                let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
                let name = path.file_name().ok_or_else(|| {
                    ApiError::invalid(format!("{} is not a usable path", path.display()))
                })?;
                std::fs::canonicalize(parent.unwrap_or(Path::new(".")))
                    .map_err(|_| {
                        ApiError::new(
                            ErrorCode::NotFound,
                            format!("{} does not exist", path.display()),
                        )
                    })?
                    .join(name)
            }
        };
        if self.roots.iter().any(|root| resolved.starts_with(root)) {
            Ok(resolved)
        } else {
            Err(ApiError::new(
                ErrorCode::PathNotAllowed,
                format!("{} is outside the allowed folders", path.display()),
            )
            .hint("add the folder with --allow-root"))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Targets

/// How a caller names the emuMMC it works on.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TargetSpec {
    /// `card:LABEL` for an attached card, or the path of an emuMMC image file.
    pub image: String,
    /// Byte offset of the GPP; resolved from `emummc.ini` for a card, 25165824 for an image file.
    #[serde(default)]
    pub base_offset: Option<u64>,
    /// prod.keys; defaults to `$SWITCH_SD_MGR_KEYS`, `<sd>/switch/prod.keys`, `~/.switch/prod.keys`.
    #[serde(default)]
    pub keys: Option<String>,
    /// The card's mount point; for `card:LABEL` it is found automatically.
    #[serde(default)]
    pub sd_root: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub image: PathBuf,
    pub base_offset: u64,
    pub label: Option<String>,
    pub keys_path: PathBuf,
    pub sd_root: Option<PathBuf>,
    pub is_card: bool,
}

fn user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Where deltas and their undo files live by default (next to the card helper's undo files).
pub fn default_delta_dir() -> PathBuf {
    user_home()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("switch-sd-backups")
        .join("deltas")
}

fn find_keys(spec: &TargetSpec, sd_root: Option<&Path>) -> ApiResult<PathBuf> {
    // The one rule (`keyfile::resolve_for_card`): the environment, then the card's OWN `switch/prod.keys`, then the app's keys folder, then the home
    // folder. Another card's keys are never used, so one console's keys never open another console's card without being asked.
    let found = match &spec.keys {
        Some(path) => Some(PathBuf::from(path)).filter(|p| p.is_file()),
        None => keyfile::resolve_for_card(&keyfile::workspace_or_cwd(), sd_root).map(|k| k.path),
    };
    found.ok_or_else(|| {
        ApiError::new(ErrorCode::NotFound, "prod.keys was not found: this card has no key file of its own and the app's workspace has none either")
            .hint("run Lockpick_RCM on the console this card belongs to and put the prod.keys it saves in the switch folder of the card (each console has its own key file, and the app never uses one console's keys for another card). On the command line you can also pass the keys path or set SWITCH_SD_MGR_KEYS")
            .safe("Nothing was changed, and the key file is never shown, copied or sent anywhere.")
    })
}

/// Finds an attached card by label: (device, emuMMC offset, mount of the FAT partition).
fn locate_card(label: &str, main_label: &str) -> ApiResult<(PathBuf, u64, Option<PathBuf>)> {
    let list = cards::list_cards(main_label)?;
    let mount = list
        .iter()
        .flat_map(|c| c.partitions.iter())
        .find(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(label))
        })
        .and_then(|p| p.mounted_at.first())
        .map(PathBuf::from);
    let found = cards::locate_nand(&list, label).map_err(|e| locate_error(&e))?;
    Ok((PathBuf::from(found.device), found.base_offset, mount))
}

/// A card whose emuMMC could not be located, in three parts: what happened, what is still safe, what to do.
pub fn locate_error(failure: &cards::LocateFailure) -> ApiError {
    use cards::LocateFailure as F;
    match failure {
        F::NoSuchCard(_) => ApiError::new(ErrorCode::NotFound, failure.to_string())
            .hint("plug the card in with a USB card reader, then try again (see `cards`)")
            .safe("Nothing was read or changed."),
        F::NotMounted(_) => ApiError::new(ErrorCode::NotFound, failure.to_string())
            .hint("open the card in your file manager so it is mounted, then try again")
            .safe("Nothing was read or changed."),
        F::NoEmummc(_) => ApiError::new(ErrorCode::NotFound, failure.to_string())
            .hint("Homebrew and Firmware still work for this card; games need an emuMMC, which you make with Hekate on the console")
            .safe("Nothing on the card was changed, and its homebrew and firmware files are still there."),
        F::Unusable(_, error) => ApiError::refused(failure.to_string())
            .hint(match error.code {
                "gap" | "wrong_size" | "part_size" | "part_names" | "boot_missing" | "boot_size" | "no_parts" => {
                    "do not use this emuMMC as it is: copy it again with Hekate on the console, or put it back from a backup of it"
                }
                "partition_missing" | "no_ini" | "no_sector" | "folder_missing" | "both_markers" => {
                    "check emuMMC/emummc.ini and the emuMMC folder with Hekate on the console, then try again"
                }
                _ => "check that the card is plugged in and readable, then try again",
            })
            .safe("Nothing on the card was changed; its files and homebrew are still there."),
    }
}

/// (image, base offset, label, mount point, is_card) for a target spec.
type ResolvedDevice = (PathBuf, u64, Option<String>, Option<PathBuf>, bool);

/// The device or image a spec names, without needing keys: (image, base offset, label, mount, is_card).
fn resolve_device(spec: &TargetSpec, main_label: &str) -> ApiResult<ResolvedDevice> {
    if spec.image.trim().is_empty() {
        return Err(ApiError::invalid(
            "image is empty: use card:LABEL or an image file path",
        ));
    }
    if let Some(label) = cards::card_ref(&spec.image) {
        let (device, located, mount) = locate_card(label, main_label)?;
        Ok((
            device,
            spec.base_offset.filter(|o| *o != 0).unwrap_or(located),
            Some(label.to_string()),
            mount,
            true,
        ))
    } else {
        let image = PathBuf::from(&spec.image);
        if !image.exists() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("{} does not exist", image.display()),
            ));
        }
        // The files of a file-based emuMMC (a copy, by one of its part files or its folder) read as BOOT0, BOOT1, then the GPP at 8 MiB.
        let default_base = if nandstore::names_a_set(&image) {
            nandstore::GPP_OFFSET
        } else {
            IMAGE_FILE_BASE_OFFSET
        };
        Ok((
            image,
            spec.base_offset.unwrap_or(default_base),
            None,
            None,
            false,
        ))
    }
}

pub fn resolve_target(spec: &TargetSpec, main_label: &str) -> ApiResult<Target> {
    let (image, base_offset, label, mount, is_card) = resolve_device(spec, main_label)?;
    let explicit_sd = spec
        .sd_root
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "auto")
        .map(PathBuf::from);
    let sd_root = explicit_sd.or(mount);
    let keys_path = find_keys(spec, sd_root.as_deref())?;
    Ok(Target {
        image,
        base_offset,
        label,
        keys_path,
        sd_root,
        is_card,
    })
}

impl Target {
    fn keys(&self) -> ApiResult<nand::Keys> {
        nand::Keys::load(&self.keys_path).map_err(ApiError::from)
    }
    fn source(&self) -> ApiResult<nand::SplitImage> {
        nand::SplitImage::open(&self.image).map_err(ApiError::from)
    }
    /// The games capability of a card target (`None` for an image file or a folder: those are rehearsals and have no console behind them).
    pub fn games_facts(&self) -> Option<cardgames::GamesFacts> {
        if !self.is_card {
            return None;
        }
        let root = self.sd_root.as_deref()?;
        Some(cardgames::assess(
            root,
            !nandstore::names_a_set(&self.image),
        ))
    }
    /// Refuses, in three plain parts, an operation that changes games on a card whose games this app cannot change (they live in the console's own
    /// storage, or the card has no place for them). The same refusal on every face.
    pub fn require_can_change(&self) -> ApiResult<()> {
        match self.games_facts() {
            Some(facts) if !facts.can_change => Err(cardgames::refusal(
                &facts,
                &format!("card:{}", self.label.clone().unwrap_or_default()),
            )),
            _ => Ok(()),
        }
    }
    fn refuse_main(&self, main_label: &str) -> ApiResult<()> {
        if self
            .label
            .as_deref()
            .is_some_and(|l| guard::refuses_label(l, main_label))
        {
            return Err(ApiError::refused(format!(
                "{main_label} is the main card: the installer never writes it"
            )));
        }
        if let Some(sd) = &self.sd_root {
            sdi::refuse_main_card(sd).map_err(|e| ApiError::refused(e.to_string()))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Read-only views

/// The attached cards with the size and free space of each mounted partition (`total_bytes` and
/// `free_bytes` are null for a card that is not mounted: unknown, never zero).
pub fn list_cards(main_label: &str) -> ApiResult<Vec<cards::Card>> {
    let mut list = cards::list_cards(main_label).map_err(ApiError::from)?;
    cards::fill_space(&mut list, &super::preflight::SystemProbe);
    cards::fill_roles(&mut list);
    Ok(list)
}

/// Display data of one application, read from its control NCA (name, publisher, version, icon).
/// All fields stay empty for an application whose control data could not be read (`problem` says why).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppMeta {
    pub name: Option<String>,
    pub publisher: Option<String>,
    pub display_version: Option<String>,
    /// A JPEG file in the icon cache the GUI can show.
    pub icon_path: Option<String>,
    /// "built-in user", "sd card" or "mixed".
    pub storage: Option<String>,
    pub update_version: Option<u32>,
    pub dlc_count: usize,
    /// Sizes of the application's content by kind (see `titleinfo::SizeBreakdown`).
    pub sizes: Option<serde_json::Value>,
    /// The game is archived: uninstalled on the console, which still keeps its entry (every record is
    /// hollow, see `titles::App::is_archived`). Never a problem; `problem` stays empty for it.
    #[serde(default)]
    pub archived: bool,
    /// Where `name` came from: `control`, or `console_cache` for an archived game (what the console
    /// cached of it). None when no name is known.
    #[serde(default)]
    pub name_source: Option<String>,
    /// `known` when the game has a name, `not_known` when it has none (`name_reason` says why in plain words and points to the Game names database).
    #[serde(default)]
    pub name_state: Option<String>,
    #[serde(default)]
    pub name_reason: Option<String>,
    /// Where `icon_path` came from: `card` (the game's own Control content) or `database` (a picture fetched from the Game names database, only
    /// when the card had none and the person allowed it). None when there is no picture.
    #[serde(default)]
    pub icon_source: Option<String>,
    /// Games read from the card's own files only: whether the game's main part is readable. `present`, `needs_newer_key` (its Meta file needs a key
    /// the card's key file lacks) or `not_on_card` (the card holds only its update and extras). None everywhere else.
    #[serde(default)]
    pub base_state: Option<String>,
    /// The plain reason when `base_state` is not `present`, with what to do.
    #[serde(default)]
    pub base_reason: Option<String>,
    pub problem: Option<String>,
    pub warnings: Vec<String>,
}

/// Which sources could name the extras of an `installed_titles` result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NameSources {
    /// The optional online title list (`title_names` looks it up): its state is `off` unless the caller asked to use it.
    pub online: titlenames::OnlineState,
    /// Extras the library's file names can name (read from the library index; no network).
    pub library_titles_named: usize,
}

#[derive(Debug, Serialize)]
pub struct InstalledView {
    pub label: Option<String>,
    pub firmware: Option<String>,
    pub inventory: titles::Inventory,
    /// Application id (16 hex digits) -> display data.
    pub meta: BTreeMap<String, AppMeta>,
    /// Application id -> its parts: the base game, the update and one row per extra (number, title id, version, size,
    /// state and a name when one is known, with where the name came from). See `core::titlenames`.
    pub parts: BTreeMap<String, titlenames::AppParts>,
    /// Where the extras' names could come from this time.
    pub name_sources: NameSources,
    pub notes: Vec<String>,
    /// Where the games on this card live and what the app may do with them (None for an image file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub games: Option<cardgames::GamesFacts>,
    /// What reading the games straight from the card's own files found (only when they live in the console's own storage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sysnand: Option<SysnandView>,
}

/// One Meta file the card's key file cannot open.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KeyGapView {
    /// The game it belongs to (16 hex digits), when its header said.
    pub application_id: Option<String>,
    /// `game`, `update` or `extra`.
    pub part: Option<&'static str>,
    /// The key it needs, by name (for example `key_area_key_application_13`).
    pub needs_key: String,
    /// The key generation in that name (for example 19 for 0x13).
    pub key_generation: Option<u8>,
}

/// The games read from the card's own `Nintendo` folder (the console's own storage), without any registry: counts, and what could not be read.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SysnandView {
    /// The card's game files were opened (with the keys file's SD seed) and the games are listed.
    pub readable: bool,
    /// Game files on the card and the bytes they use (counted without any key).
    pub files: usize,
    pub bytes: u64,
    /// Games, updates and extras found.
    pub games: usize,
    pub updates: usize,
    pub extras: usize,
    /// Files whose wrapping did not open (damaged, or wrapped by another console).
    pub unreadable_files: usize,
    /// Meta files that need a newer key than the keys file holds: those games cannot be named.
    pub need_newer_keys: usize,
    /// Games whose main part (its Meta file) needs a key the card's key file lacks: they are listed by their update and extras.
    pub base_not_readable: Vec<String>,
    /// Games the card holds only an update or extras of, with no main part and no key gap to explain it.
    pub base_not_on_card: Vec<String>,
    /// Each Meta file that needs a newer key: which game, which part, which key (a name, never a value).
    pub key_gaps: Vec<KeyGapView>,
    /// The three plain parts for a key gap, with the Lockpick advice (None when there is none).
    pub key_gap_advice: Option<cardgames::Why>,
    /// Games with a part the card's own list names but the card lacks.
    pub damaged_games: Vec<String>,
    /// Files no game on the card names (said only when every game could be read).
    pub unreferenced_files: usize,
    /// Why the games could not be read, in three plain parts (None when they could).
    pub problem: Option<cardgames::Why>,
}

/// The sources of names for extras and for games the card cannot name: the Game names list already on this computer (when there is one: it is
/// always used, the card's own names still win) and the library's file names. Never asks the network.
fn name_book() -> (titlenames::Names, NameSources) {
    let now = crate::core::clock::now();
    let cache_path = title_names_cache_path();
    let list = titlenames::cached_online_names(&cache_path);
    let library = titlenames::library_names_from(&library_index_path());
    let sources = NameSources {
        online: titlenames::online_state_cached(&cache_path, now, true),
        library_titles_named: library.len(),
    };
    (titlenames::Names::new(list, library), sources)
}

/// What `title_names` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TitleNamesRequest {
    /// Title ids (16 hex digits) to name. Leave empty to only look at the online list.
    #[serde(default)]
    pub title_ids: Vec<String>,
    /// Look at the online list again (a list confirmed less than a day ago is left alone unless `force`).
    #[serde(default)]
    pub refresh: bool,
    /// With `refresh`: ask even when the list on this computer is recent.
    #[serde(default)]
    pub force: bool,
}

/// Names of extras (and any title) from the optional online list and the library's file names. Read-only: the network is
/// used only with `refresh`, one conditional request for one public file (nothing about a card or a person is sent).
pub fn title_names(request: &TitleNamesRequest) -> ApiResult<titlenames::TitleNamesView> {
    let now = crate::core::clock::now();
    let cache_path = title_names_cache_path();
    let online = if request.refresh {
        let http = careonline::HttpSource::for_large_list(titlenames::ONLINE_LIST_MAX_BYTES)
            .map_err(|message| {
                ApiError::new(
                    ErrorCode::Io,
                    format!("the online name list could not be asked for: {message}"),
                )
                .safe("Nothing was changed; names from your library and the card still show.")
                .hint("try again later, or turn the lookup off in Settings")
            })?;
        titlenames::refresh_online(&cache_path, &http, now, request.force)
    } else {
        titlenames::online_state_cached(&cache_path, now, true)
    };
    let names = titlenames::Names::new(
        titlenames::cached_online_names(&cache_path),
        titlenames::library_names_from(&library_index_path()),
    );
    Ok(titlenames::lookup(&request.title_ids, &names, online))
}

// ---------------------------------------------------------------------------------------------
// The Game names database (`core::namesdb`): the public list of game names and pictures, kept up to date

/// What `names_db_pictures` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NamesDbPicturesRequest {
    /// Title ids (16 hex digits) of games the card could not show a picture for.
    #[serde(default)]
    pub title_ids: Vec<String>,
}

/// How the Game names database stands on this computer, without asking anyone: what it is, how many titles, when it changed and was last checked,
/// and the two switches. Read-only.
pub fn names_db_status() -> ApiResult<namesdb::Status> {
    Ok(namesdb::status(
        &names_db_paths(),
        crate::core::clock::now(),
    ))
}

/// Looks at the Game names database now (`auto` false: one conditional request, a few hundred bytes when nothing changed, the whole list once when
/// it did) or as the app does when it starts (`auto` true: only when the switch is on and a look is due). Changes only the list on this computer.
pub fn names_db_update(request: &namesdb::UpdateRequest) -> ApiResult<namesdb::UpdateOutcome> {
    namesdb::update_online(&names_db_paths(), request).map_err(|message| {
        ApiError::new(
            ErrorCode::Io,
            format!("The Game names list could not be asked for: {message}"),
        )
        .safe("Nothing was changed; the list already on this computer, if any, is still used, and games the card can name still show their names.")
        .hint("Try again when you are online.")
    })
}

/// Changes the two switches that were given (`keep_up_to_date`, `fetch_pictures`) and returns the status afterwards.
pub fn names_db_settings(change: &namesdb::SettingsChange) -> ApiResult<namesdb::Status> {
    let paths = names_db_paths();
    namesdb::set_settings(&paths, change).map_err(|message| {
        ApiError::new(
            ErrorCode::Io,
            format!("The Game names settings could not be saved: {message}"),
        )
        .safe("Nothing else was changed.")
        .hint("Check that the app's settings folder can be written, then try again.")
    })?;
    names_db_status()
}

/// Fetches the pictures the Game names database lists for these games, when the person turned that on. Each is fetched once from one image host and
/// kept on this computer; nothing is changed on a card.
pub fn names_db_pictures(request: &NamesDbPicturesRequest) -> ApiResult<namesdb::PicturesOutcome> {
    namesdb::fetch_pictures(
        &names_db_paths(),
        &request.title_ids,
        &namesdb::HttpPictures,
    )
}

fn user_dir(env: &str, windows_env: &str, fallback_under_home: &str) -> PathBuf {
    std::env::var_os(env)
        .map(PathBuf::from)
        .or_else(|| {
            cfg!(windows)
                .then(|| std::env::var_os(windows_env).map(PathBuf::from))
                .flatten()
        })
        .or_else(|| user_home().map(|h| h.join(fallback_under_home)))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("switch-sd-mgr")
}

/// Where the library sources are configured (`library.json`).
pub fn library_config_path() -> PathBuf {
    user_dir("XDG_CONFIG_HOME", "APPDATA", ".config").join("library.json")
}

/// Where the scanned library index is cached.
pub fn library_index_path() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("library-index.json")
}

/// Where the optional online name list is cached (`title-names.json` in the cache folder).
pub fn title_names_cache_path() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("title-names.json")
}

/// Where title icons (JPEG) are cached for the GUI.
pub fn default_icon_dir() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("icons")
}

/// Where what each console's Control content said (name, publisher, version) is kept: one folder per console code, so one console's cache is never
/// read for another (`<cache>/controls/<console code>/`).
pub fn controls_cache_dir() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("controls")
}

/// The icon cache that also keeps (and reuses) the names read with these keys, so the next look at the same card needs no decryption.
fn card_icon_cache(keys: &nand::Keys) -> titleinfo::IconCache {
    titleinfo::IconCache::new(default_icon_dir()).with_names(controls_cache_dir(), keys)
}

/// Where the Game names database keeps its list, its settings and its pictures.
pub fn names_db_paths() -> namesdb::Paths {
    namesdb::Paths {
        list: title_names_cache_path(),
        settings: user_dir("XDG_CONFIG_HOME", "APPDATA", ".config").join("names-db.json"),
        icons: default_icon_dir(),
    }
}

/// Names (and, where one is cached, pictures) from the Game names database or the library for the games whose own name could not be read, and a cached
/// picture for any game the card has none for. A name the card itself gave is never replaced. Local caches only: it never asks the network.
fn fill_from_database(meta: &mut BTreeMap<String, AppMeta>, names: &titlenames::Names) {
    fill_known(meta, names, &default_icon_dir());
}

fn fill_known(meta: &mut BTreeMap<String, AppMeta>, names: &titlenames::Names, icon_dir: &Path) {
    for (id, entry) in meta.iter_mut() {
        if entry.name.is_none()
            && let Some(known) = titlenames::resolve_known_game(id, names, icon_dir)
        {
            entry.name = Some(known.name);
            entry.name_source = Some(known.source.to_string());
            entry.name_state = Some("known".to_string());
            entry.name_reason = None;
        }
        if entry.icon_path.is_none()
            && let Some(picture) = titlenames::known_picture(id, icon_dir)
        {
            entry.icon_path = Some(picture.display().to_string());
            entry.icon_source = Some("database".to_string());
        }
    }
}

/// The three plain parts for Meta files the card's key file cannot open, with the Lockpick advice.
fn key_gap_words(gaps: &[sysnand::KeyGap]) -> cardgames::Why {
    let key = gaps
        .iter()
        .map(|g| g.needs_key.as_str())
        .find(|k| !k.is_empty());
    cardgames::Why {
        what_happened: format!(
            "{} part{} of the games on this card {} made for a newer key than the card's key file has{}.",
            gaps.len(),
            if gaps.len() == 1 { "" } else { "s" },
            if gaps.len() == 1 { "is" } else { "are" },
            key.map(|k| format!(" ({k})")).unwrap_or_default()
        ),
        still_safe: "Nothing on the card was changed, and every game's other parts are listed.".to_string(),
        what_to_do: "Dump the keys again with Lockpick_RCM on the console (after its latest update) and put the new prod.keys in the switch folder of the card.".to_string(),
    }
}

/// The three parts as one line of text.
fn why_line(why: &cardgames::Why) -> String {
    format!(
        "{} {} {}",
        why.what_happened, why.still_safe, why.what_to_do
    )
}

/// Tells a screen about each game as its Control data is read (stage `metadata`, one `discovered` item per game with the name,
/// maker, version label and picture in `data`), and about the long read of the console's name cache (stage `remembered`).
fn report_title_event(
    progress: &dyn Progress,
    archived: &std::cell::Cell<u64>,
    event: titleinfo::TitleEvent<'_>,
) {
    let base = |stage: &str, message: &str| ProgressEvent {
        operation: "installed_titles".into(),
        stage: stage.into(),
        message: message.into(),
        ..Default::default()
    };
    match event {
        titleinfo::TitleEvent::Title { index, total, info } => progress.report(&ProgressEvent {
            done: Some(index as u64),
            total: Some(total as u64),
            discovered: vec![Discovery {
                id: info.application_id.clone(),
                label: if info.name.is_empty() {
                    info.application_id.clone()
                } else {
                    info.name.clone()
                },
                kind: Some("game".to_string()),
                result: None,
                data: Some(serde_json::json!({
                    "stage": "names",
                    "name": (!info.name.is_empty()).then(|| info.name.clone()),
                    "publisher": (!info.publisher.is_empty()).then(|| info.publisher.clone()),
                    "display_version": (!info.display_version.is_empty()).then(|| info.display_version.clone()),
                    "icon_path": info.icon.as_ref().and_then(|i| i.path.clone()),
                })),
            }],
            ..base("metadata", "Reading names and icons")
        }),
        titleinfo::TitleEvent::RememberedNames { archived: count } => {
            archived.set(count as u64);
            progress.report(&ProgressEvent {
                done: Some(0),
                total: Some(count as u64),
                ..base("remembered", "Reading remembered names")
            });
        }
        titleinfo::TitleEvent::RememberedDone => progress.report(&ProgressEvent {
            done: Some(archived.get()),
            total: Some(archived.get()),
            ..base("remembered", "Reading remembered names")
        }),
    }
}

/// The display data of one application from what its Control content gave. A name that could not be read is said as such, with the reason.
fn app_meta_of(t: &titleinfo::TitleInfo) -> AppMeta {
    let text = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let name = text(&t.name);
    let (name_state, name_reason) = if name.is_some() {
        (Some("known".to_string()), None)
    } else if t.archived {
        (None, None)
    } else {
        (
            Some("not_known".to_string()),
            Some(plain_name_reason(t.problem.as_deref())),
        )
    };
    AppMeta {
        name,
        publisher: text(&t.publisher),
        display_version: text(&t.display_version),
        icon_path: t.icon.as_ref().and_then(|i| i.path.clone()),
        storage: text(&t.storage),
        update_version: t.update_version,
        dlc_count: t.dlc_count,
        sizes: serde_json::to_value(&t.sizes).ok(),
        archived: t.archived,
        name_source: t.name_source.map(str::to_string),
        name_state,
        name_reason,
        icon_source: t
            .icon
            .as_ref()
            .and_then(|i| i.path.as_ref())
            .map(|_| "card".to_string()),
        base_state: None,
        base_reason: None,
        problem: t.problem.clone(),
        warnings: t.warnings.clone(),
    }
}

/// Why a game has no name, in plain words (the raw reason stays in `problem`). Every one points to the Game names database as the way to learn it.
fn plain_name_reason(problem: Option<&str>) -> String {
    let text = problem.unwrap_or_default();
    let why = if text.contains("is missing from the keys file") {
        "The name is stored in a part of the game that needs a newer key file than this card has."
    } else if text.contains("no Control content") {
        "The card does not hold the part of the game that has its name."
    } else if text.contains("NAX0")
        || text.contains("is not on the SD card")
        || text.contains("give the mounted card")
    {
        "The part of the game that holds its name could not be opened from the card."
    } else {
        "The game's name could not be read from the card."
    };
    format!("{why} The Game names database can name it by its game number.")
}

/// Display data of every application, or of one (`only`: much faster). With `events` the read reports each game as it is read.
fn app_metadata_for(
    target: &Target,
    keys: &nand::Keys,
    only: Option<u64>,
    events: Option<&dyn Progress>,
) -> (BTreeMap<String, AppMeta>, Option<String>) {
    let icons = card_icon_cache(keys);
    let _ = std::fs::create_dir_all(default_icon_dir());
    let archived = std::cell::Cell::new(0u64);
    let on_event = |event: titleinfo::TitleEvent<'_>| {
        if let Some(progress) = events {
            report_title_event(progress, &archived, event);
        }
    };
    let options = titleinfo::InstalledOptions {
        image: &target.image,
        base_offset: target.base_offset,
        keys,
        sd_root: target.sd_root.as_deref(),
        sd_access: None,
        only,
        cache: Some(&icons),
        on_event: events
            .is_some()
            .then_some(&on_event as &dyn Fn(titleinfo::TitleEvent<'_>)),
    };
    match titleinfo::installed_titles_info(&options) {
        Ok(list) => (
            list.into_iter()
                .map(|t| (t.application_id.clone(), app_meta_of(&t)))
                .collect(),
            None,
        ),
        Err(error) => (
            BTreeMap::new(),
            Some(format!("names and icons could not be read: {error:#}")),
        ),
    }
}

/// Stage one of the games read, as a partial result: every installed game the console lists, at once, with what the list itself
/// says (where it is stored, the update version, how many extras), so a screen can draw its rows before any name is read. The
/// `label` is the application id (a stand-in: the names come in stage two). Archived games are only counted.
fn report_console_list(progress: &dyn Progress, inventory: &titles::Inventory) {
    let mut counts = BTreeMap::from([
        ("games".to_string(), 0u64),
        ("archived".to_string(), 0u64),
        ("updates".to_string(), 0u64),
        ("extras".to_string(), 0u64),
    ]);
    let mut discovered = Vec::new();
    for app in &inventory.apps {
        if app.is_archived() {
            *counts.entry("archived".to_string()).or_default() += 1;
            continue;
        }
        *counts.entry("games".to_string()).or_default() += 1;
        let updates = app.records.iter().filter(|r| r.kind == "patch");
        let extras = app.records.iter().filter(|r| r.kind == "add-on").count();
        *counts.entry("updates".to_string()).or_default() += updates.clone().count() as u64;
        *counts.entry("extras".to_string()).or_default() += extras as u64;
        let on_card = app.records.iter().any(|r| r.storage == "sd card");
        let on_console = app.records.iter().any(|r| r.storage == "built-in user");
        let storage = match (on_card, on_console) {
            (true, true) => "both",
            (true, false) => "card",
            _ => "console",
        };
        discovered.push(Discovery {
            id: app.application_id.clone(),
            label: app.application_id.clone(),
            kind: Some("game".to_string()),
            result: None,
            data: Some(serde_json::json!({
                "stage": "list",
                "storage": storage,
                "update_version": updates.map(|r| r.version).max(),
                "extras": extras,
            })),
        });
    }
    progress.report(&ProgressEvent {
        operation: "installed_titles".into(),
        stage: "read".into(),
        message: "Reading the console's list".into(),
        found: Some(counts),
        discovered,
        ..Default::default()
    });
}

pub fn installed_titles(target: &Target, progress: &dyn Progress) -> ApiResult<InstalledView> {
    installed_titles_with(target, progress, true)
}

/// `with_metadata` false skips reading every game's control data (names and icons): much faster.
pub fn installed_titles_with(
    target: &Target,
    progress: &dyn Progress,
    with_metadata: bool,
) -> ApiResult<InstalledView> {
    installed_titles_full(target, progress, with_metadata, false)
}

/// Like `installed_titles_with`. `_online_names` is ignored: since 2026-12-02 the Game names list is always used when this computer has it (it
/// never asks the network: `names_db_update` does that), and a name the card itself holds always wins. Kept so older callers keep working.
pub fn installed_titles_full(
    target: &Target,
    progress: &dyn Progress,
    with_metadata: bool,
    _online_names: bool,
) -> ApiResult<InstalledView> {
    let games = target.games_facts();
    // A card whose games live in the console's own storage is read from its own files; the emuMMC (if any) holds no games to list.
    if let Some(facts) = games.clone()
        && facts.home == cardgames::Home::Sysnand
    {
        return installed_titles_sysnand(target, facts, progress, with_metadata);
    }
    let mut view = installed_titles_emummc(target, progress, with_metadata)?;
    view.games = games;
    Ok(view)
}

fn installed_titles_emummc(
    target: &Target,
    progress: &dyn Progress,
    with_metadata: bool,
) -> ApiResult<InstalledView> {
    stage(
        progress,
        "installed_titles",
        "read",
        "Reading the console's list",
    )?;
    let keys = target.keys()?;
    let mut raw = titles::load_from_system(target.source()?, target.base_offset, &keys)?;
    let mut notes = Vec::new();
    if let Some(sd) = &target.sd_root {
        let seed = sdx::read_seed_from_nand(target.source()?, target.base_offset, &keys)
            .map(|(seed, _)| seed);
        match seed.and_then(|seed| titles::read_sd_content_db(sd, &keys, &seed)) {
            Ok(db) => raw.ncm_sd_db = db,
            Err(error) => notes.push(format!("SD-stored titles were not cross-checked: {error}")),
        }
    }
    let inventory = titles::inventory(&raw)?;
    report_console_list(progress, &inventory);
    let firmware = nand::read_firmware(target.source()?, target.base_offset, &keys, "api")
        .ok()
        .and_then(|r| r.version)
        .map(|v| v.as_triplet());
    let meta = if with_metadata {
        stage(
            progress,
            "installed_titles",
            "metadata",
            "Reading names and icons",
        )?;
        let (meta, note) = app_metadata_for(target, &keys, None, Some(progress));
        notes.extend(note);
        meta
    } else {
        BTreeMap::new()
    };
    // What the read found, for the loading scene of My Games: running counts and the games by name (the screen keeps the newest few).
    {
        let games = inventory.apps.iter().filter(|a| !a.is_archived());
        let mut counts = BTreeMap::from([
            ("games".to_string(), 0u64),
            ("updates".to_string(), 0u64),
            ("extras".to_string(), 0u64),
        ]);
        let mut discovered = Vec::new();
        for app in games {
            *counts.entry("games".to_string()).or_default() += 1;
            for record in &app.records {
                match record.kind {
                    "patch" => *counts.entry("updates".to_string()).or_default() += 1,
                    "add-on" => *counts.entry("extras".to_string()).or_default() += 1,
                    _ => {}
                }
            }
            if let Some(name) = meta
                .get(&app.application_id)
                .and_then(|m| m.name.as_ref())
                .filter(|n| !n.is_empty())
            {
                discovered.push(Discovery {
                    id: app.application_id.clone(),
                    label: name.clone(),
                    kind: Some("game".to_string()),
                    result: None,
                    data: None,
                });
            }
        }
        progress.report(&ProgressEvent {
            operation: "installed_titles".into(),
            stage: "read".into(),
            message: "read the games on the card".into(),
            found: Some(counts),
            discovered,
            ..Default::default()
        });
    }
    let (names, name_sources) = name_book();
    let mut meta = meta;
    fill_from_database(&mut meta, &names);
    let parts = inventory
        .apps
        .iter()
        .map(|app| {
            let base_name = meta
                .get(&app.application_id)
                .and_then(|m| m.name.as_deref());
            (
                app.application_id.clone(),
                titlenames::describe(app, base_name, &names),
            )
        })
        .collect();
    Ok(InstalledView {
        label: target.label.clone(),
        firmware,
        inventory,
        meta,
        parts,
        name_sources,
        notes,
        games: None,
        sysnand: None,
    })
}

/// The games of a card whose games live in the console's own storage, read from the card's own `Nintendo` folder (`core::sysnand`). Nothing is
/// written and no registry is consulted: sizes are the real sizes of the files, the title ids, updates and extras come from the files' own
/// content lists, names and icons from the Control content, and a game whose name cannot be read says so and why.
fn installed_titles_sysnand(
    target: &Target,
    facts: cardgames::GamesFacts,
    progress: &dyn Progress,
    with_metadata: bool,
) -> ApiResult<InstalledView> {
    stage(
        progress,
        "installed_titles",
        "read",
        "Reading the games on the card",
    )?;
    let keys = target.keys()?;
    let root = target
        .sd_root
        .clone()
        .ok_or_else(|| ApiError::invalid("the target has no SD root"))?;
    let (names, name_sources) = name_book();
    let mut view = InstalledView {
        label: target.label.clone(),
        firmware: None,
        inventory: titles::Inventory::default(),
        meta: BTreeMap::new(),
        parts: BTreeMap::new(),
        name_sources,
        notes: Vec::new(),
        games: Some(facts.clone()),
        sysnand: Some(SysnandView {
            files: facts.sysnand_files,
            bytes: facts.sysnand_bytes,
            ..SysnandView::default()
        }),
    };
    let access = match sysnand::open(&root, &keys) {
        Ok(access) => access,
        Err(problem) => {
            let why = sysnand_problem_words(&problem);
            view.notes.push(why.what_happened.clone());
            if let Some(info) = view.sysnand.as_mut() {
                info.problem = Some(why);
            }
            return Ok(view);
        }
    };
    let mut last_report = 0usize;
    let scan = sysnand::scan(&access, &keys, &mut |done, total| {
        if done == total || done >= last_report + 40 {
            last_report = done;
            progress.report(&ProgressEvent {
                operation: "installed_titles".into(),
                stage: "read".into(),
                message: "Reading the games on the card".into(),
                done: Some(done as u64),
                total: Some(total as u64),
                ..Default::default()
            });
        }
    })
    .map_err(ApiError::from)?;
    let inventory = scan.inventory();
    report_console_list(progress, &inventory);
    let damaged = scan.damaged_games();
    if let Some(info) = view.sysnand.as_mut() {
        info.readable = true;
        info.games = inventory.apps.len();
        for app in &inventory.apps {
            info.updates += app.records.iter().filter(|r| r.kind == "patch").count();
            info.extras += app.records.iter().filter(|r| r.kind == "add-on").count();
        }
        info.unreadable_files = scan.unreadable.len();
        info.need_newer_keys = scan.need_newer_keys.len();
        info.key_gaps = scan
            .key_gaps
            .iter()
            .map(|gap| KeyGapView {
                application_id: gap.application_id.map(|id| format!("{id:016x}")),
                part: gap.meta_type.map(|t| match t {
                    0x80 => "game",
                    0x81 => "update",
                    _ => "extra",
                }),
                needs_key: gap.needs_key.clone(),
                key_generation: gap.key_generation,
            })
            .collect();
        info.base_not_readable = scan
            .key_gaps
            .iter()
            .filter(|gap| gap.meta_type == Some(0x80))
            .filter_map(|gap| gap.application_id.map(|id| format!("{id:016x}")))
            .collect();
        info.key_gap_advice = (!scan.key_gaps.is_empty()).then(|| key_gap_words(&scan.key_gaps));
        info.base_not_on_card = inventory
            .apps
            .iter()
            .filter(|app| !app.records.iter().any(|r| r.kind == "application"))
            .map(|app| app.application_id.clone())
            .filter(|id| !info.base_not_readable.contains(id))
            .collect();
        info.damaged_games = damaged.keys().map(|id| format!("{id:016x}")).collect();
        info.unreferenced_files = scan.unreferenced.len();
    }
    if with_metadata {
        stage(
            progress,
            "installed_titles",
            "metadata",
            "Reading names and icons",
        )?;
        let icons = card_icon_cache(&keys);
        let _ = std::fs::create_dir_all(default_icon_dir());
        let archived = std::cell::Cell::new(0u64);
        let on_event =
            |event: titleinfo::TitleEvent<'_>| report_title_event(progress, &archived, event);
        let options = titleinfo::InstalledOptions {
            image: Path::new(""),
            base_offset: 0,
            keys: &keys,
            sd_root: Some(&root),
            sd_access: Some((&access.sd, &access.nintendo)),
            only: None,
            cache: Some(&icons),
            on_event: Some(&on_event as &dyn Fn(titleinfo::TitleEvent<'_>)),
        };
        match titleinfo::infos_for_card_inventory(&inventory, &options) {
            Ok(list) => {
                for info in &list {
                    view.meta
                        .insert(info.application_id.clone(), app_meta_of(info));
                }
            }
            Err(error) => view
                .notes
                .push(format!("names and icons could not be read: {error:#}")),
        }
        fill_from_database(&mut view.meta, &names);
    }
    // Which games are whole: the main part is readable, needs a newer key, or is not on the card at all (only its update and extras are).
    if let Some(info) = view.sysnand.as_ref() {
        for (id, meta) in view.meta.iter_mut() {
            if info.base_not_readable.contains(id) {
                meta.base_state = Some("needs_newer_key".to_string());
                meta.base_reason = info.key_gap_advice.as_ref().map(why_line);
            } else if info.base_not_on_card.contains(id) {
                meta.base_state = Some("not_on_card".to_string());
                meta.base_reason = Some(
                    "The card holds this game's update and extras but not the game itself, so its size is only partly known. If the game is in the emuMMC on this card, it is listed in its own section."
                        .to_string(),
                );
            } else {
                meta.base_state = Some("present".to_string());
            }
        }
    }
    view.parts = inventory
        .apps
        .iter()
        .map(|app| {
            let base_name = view
                .meta
                .get(&app.application_id)
                .and_then(|m| m.name.as_deref());
            (
                app.application_id.clone(),
                titlenames::describe(app, base_name, &names),
            )
        })
        .collect();
    view.inventory = inventory;
    if !scan.need_newer_keys.is_empty() {
        view.notes.push(format!(
            "{} game part(s) need a newer key file than this card has, so those games cannot be named.",
            scan.need_newer_keys.len()
        ));
    }
    Ok(view)
}

/// Why the card's own game files could not be opened, in three plain parts.
pub fn sysnand_problem_words(problem: &sysnand::Problem) -> cardgames::Why {
    let (what, todo) = match problem {
        sysnand::Problem::NoFolder => (
            "The card has no game files of the console's own storage.".to_string(),
            "Nothing to do.".to_string(),
        ),
        sysnand::Problem::NoSeed => (
            "The games are there, but the app cannot open them: the key file on this card has no copy of the console's SD number.".to_string(),
            "Dump the keys again with Lockpick_RCM on the console and put the new prod.keys in the switch folder of the card.".to_string(),
        ),
        sysnand::Problem::SeedDoesNotOpen => (
            "The games are there, but the key file does not open them: its keys belong to another console.".to_string(),
            "Put the prod.keys of this card's console in the switch folder of the card.".to_string(),
        ),
        sysnand::Problem::KeyMissing(name) => (
            format!("The games are there, but the key file is missing {name}, which opening them needs."),
            "Dump the keys again with Lockpick_RCM on the console and put the new prod.keys in the switch folder of the card.".to_string(),
        ),
    };
    cardgames::Why {
        what_happened: what,
        still_safe: "Nothing on the card was changed, and the games are as they were.".to_string(),
        what_to_do: todo,
    }
}

/// The games in the emuMMC's OWN storage on a card whose games live in the console's own storage (SysNAND): read only, in their own section.
#[derive(Debug, Serialize)]
pub struct EmummcGamesView {
    /// True when this card's games are in the console's own storage and its emuMMC could be asked about: the section applies. False when the card's
    /// games already are the emuMMC's (the Games list shows them) or the card has no usable emuMMC.
    pub applicable: bool,
    /// The emuMMC's list was read.
    pub readable: bool,
    pub label: Option<String>,
    /// The firmware the emuMMC holds, when it could be read.
    pub firmware: Option<String>,
    /// The games with files in the emuMMC's own storage, in the same shape as `installed_titles` (`inventory`, `meta`, `parts`).
    pub inventory: titles::Inventory,
    pub meta: BTreeMap<String, AppMeta>,
    pub parts: BTreeMap<String, titlenames::AppParts>,
    /// Games the emuMMC's list records as stored on the memory card (their files are not in the emuMMC): not listed here.
    pub recorded_on_card: usize,
    /// Why the section is empty or missing, in three plain parts.
    pub why: Option<cardgames::Why>,
    /// One plain sentence: the console does not use these games unless it was started from the emuMMC entry.
    pub note: String,
}

/// The applications that have files in the emuMMC's own storage, and how many more the list records as stored on the memory card (those have no files
/// in the emuMMC: they are not the emuMMC's games). Archived applications (the console keeps an entry, the files are gone) are neither.
fn split_own_storage(apps: &[titles::App]) -> (Vec<titles::App>, usize) {
    let own = |app: &titles::App| {
        !app.is_archived()
            && app
                .records
                .iter()
                .any(|r| r.storage == "built-in user" && !r.contents.is_empty())
    };
    let on_card = apps.iter().filter(|a| !a.is_archived() && !own(a)).count();
    (apps.iter().filter(|a| own(a)).cloned().collect(), on_card)
}

/// Lists the games the card's emuMMC keeps in its own storage (never changed). Only for a card whose own games live in the console's own storage: on
/// any other card the games ARE the emuMMC's and `installed_titles` lists them.
pub fn emummc_games(target: &Target, progress: &dyn Progress) -> ApiResult<EmummcGamesView> {
    let note = "The console does not use these games unless it is started from the emuMMC entry. They are only shown here; nothing about them can be changed from the card.".to_string();
    let empty = |applicable: bool, why: Option<cardgames::Why>| EmummcGamesView {
        applicable,
        readable: false,
        label: target.label.clone(),
        firmware: None,
        inventory: titles::Inventory::default(),
        meta: BTreeMap::new(),
        parts: BTreeMap::new(),
        recorded_on_card: 0,
        why,
        note: note.clone(),
    };
    let facts = target.games_facts();
    let Some(facts) = facts.filter(|f| f.home == cardgames::Home::Sysnand && f.emummc_usable)
    else {
        return Ok(empty(
            false,
            Some(cardgames::Why {
                what_happened: "This card has no separate emuMMC games to show.".to_string(),
                still_safe: "Nothing was changed.".to_string(),
                what_to_do: "Its games are in the Games list.".to_string(),
            }),
        ));
    };
    let _ = facts;
    let view = match installed_titles_emummc(target, progress, true) {
        Ok(view) => view,
        Err(error) => {
            return Ok(empty(
                true,
                Some(cardgames::Why {
                    what_happened: format!(
                        "The emuMMC on this card could not be read: {}.",
                        error.message
                    ),
                    still_safe: "Nothing on the card was changed.".to_string(),
                    what_to_do:
                        "Check the card's emuMMC with Hekate on the console, then look again."
                            .to_string(),
                }),
            ));
        }
    };
    let (apps, recorded_on_card) = split_own_storage(&view.inventory.apps);
    let ids: BTreeSet<&str> = apps.iter().map(|a| a.application_id.as_str()).collect();
    let meta = view
        .meta
        .iter()
        .filter(|(id, _)| ids.contains(id.as_str()))
        .map(|(id, m)| (id.clone(), m.clone()))
        .collect();
    let parts = view
        .parts
        .iter()
        .filter(|(id, _)| ids.contains(id.as_str()))
        .map(|(id, p)| (id.clone(), p.clone()))
        .collect();
    let mut inventory = view.inventory.clone();
    inventory.apps = apps;
    Ok(EmummcGamesView {
        applicable: true,
        readable: true,
        label: view.label,
        firmware: view.firmware,
        inventory,
        meta,
        parts,
        recorded_on_card,
        why: None,
        note,
    })
}

#[derive(Debug, Serialize)]
pub struct TitleDetail {
    pub app: titles::App,
    pub meta: Option<AppMeta>,
    /// What removing the whole application would do (cascade, tickets kept).
    pub uninstall: up::UninstallPlan,
}

pub fn title_detail(
    target: &Target,
    title_id: &str,
    progress: &dyn Progress,
) -> ApiResult<TitleDetail> {
    let id = parse_title_id(title_id)?;
    let view = installed_titles(target, progress)?;
    let app = view
        .inventory
        .apps
        .iter()
        .find(|a| {
            a.records
                .iter()
                .any(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(id))
                || u64::from_str_radix(&a.application_id, 16).ok() == Some(id)
        })
        .cloned()
        .ok_or_else(|| {
            ApiError::new(ErrorCode::NotFound, format!("{title_id} is not installed"))
        })?;
    let app_id = u64::from_str_radix(&app.application_id, 16).unwrap_or(id);
    let uninstall = up::plan_for(
        &view.inventory,
        app_id,
        &up::UninstallOptions::default(),
        true,
    );
    let meta = view.meta.get(&app.application_id).cloned();
    Ok(TitleDetail {
        app,
        meta,
        uninstall,
    })
}

pub fn parse_title_id(text: &str) -> ApiResult<u64> {
    let digits = text.trim().trim_start_matches("0x");
    if digits.len() != 16 {
        return Err(ApiError::invalid(format!(
            "\"{text}\" is not a 16-digit hex title id"
        )));
    }
    u64::from_str_radix(digits, 16)
        .map_err(|_| ApiError::invalid(format!("\"{text}\" is not a 16-digit hex title id")))
}

pub fn package_inspect(
    path: &Path,
    keys: Option<&Path>,
    deep: bool,
) -> ApiResult<nspfile::PackageReport> {
    let keys = match keys {
        Some(p) => Some(nand::Keys::load(p)?),
        None => None,
    };
    nspfile::inspect(path, keys.as_ref(), deep).map_err(ApiError::from)
}

pub fn sd_ls(target: &Target, verify: Option<usize>) -> ApiResult<serde_json::Value> {
    let root = target
        .sd_root
        .as_ref()
        .ok_or_else(|| ApiError::invalid("the target has no SD root: pass sd_root"))?;
    let keys = target.keys()?;
    let nintendo = sdx::nintendo_dir(root)?;
    let (seed, private) = sdx::read_seed_from_nand(target.source()?, target.base_offset, &keys)?;
    let token_ok = sdx::check_card_token(&nintendo, &private)?;
    if let Some(limit) = verify {
        let report = sdx::verify(&nintendo, &keys, &seed, limit)?;
        return Ok(serde_json::json!({ "token_matches": token_ok, "verify": report }));
    }
    let sd = sdx::derive_sd_keys(&keys, &seed)?;
    Ok(serde_json::json!({
        "token_matches": token_ok,
        "nintendo": nintendo,
        "saves": sdx::list_saves(&nintendo, &sd)?,
        "content": sdx::list_registered(&nintendo, &sd)?,
    }))
}

// ---------------------------------------------------------------------------------------------
// Install planning

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstallOptions {
    #[serde(default)]
    pub reinstall: bool,
    #[serde(default)]
    pub allow_downgrade: bool,
    #[serde(default)]
    pub keep_required_system_version: bool,
    /// Install to the SD card instead of the emuMMC's own storage.
    #[serde(default)]
    pub to_sd: bool,
}

#[derive(Debug, Serialize)]
pub struct PackagePlanView {
    pub package: String,
    pub shape: String,
    /// Size of the package file.
    pub size_bytes: u64,
    /// What this package needs on the target storage (`plan.needed_bytes`, repeated here so a list of
    /// packages can be summed or sorted without opening each plan).
    pub needed_bytes: u64,
    pub plan: installplan::InstallPlan,
}

/// Space before and after an install, per storage: `nand` is the console storage, `sd` the memory
/// card. Only the storage the install goes to has `needed_bytes`; the other shows its free space.
#[derive(Debug, Serialize)]
pub struct SpaceBudgets {
    pub nand: installplan::StorageBudget,
    pub sd: installplan::StorageBudget,
}

#[derive(Debug, Serialize)]
pub struct InstallPlanView {
    pub packages: Vec<PackagePlanView>,
    pub installable: bool,
    pub bytes_to_copy: u64,
    /// All the packages together against the free space, per storage (each package alone can fit
    /// while the whole selection does not). Show it as a bar.
    pub space: SpaceBudgets,
    /// Refusals about the selection as a whole (`no_space` when the packages together do not fit).
    pub refusals: Vec<installplan::Refusal>,
    /// Packages to leave out so the rest fits: the biggest first, just enough of them. Empty when it fits.
    pub deselect_to_fit: Vec<String>,
    /// Pass this as `confirm` to the build step; it changes whenever the plan changes.
    pub plan_hash: String,
}

fn hash_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().fold(String::new(), |mut s, b| {
        s.push_str(&format!("{b:02x}"));
        s
    })
}

/// A short digest of what a plan would do: card, packages, titles, actions and sizes.
pub fn plan_hash(kind: &str, label: Option<&str>, parts: &[serde_json::Value]) -> String {
    let canonical = serde_json::json!({ "kind": kind, "label": label, "parts": parts });
    hash_hex(canonical.to_string().as_bytes())[..16].to_string()
}

fn install_hash_parts(
    packages: &[PackagePlanView],
    options: &InstallOptions,
) -> Vec<serde_json::Value> {
    let mut parts: Vec<serde_json::Value> = packages
        .iter()
        .map(|p| {
            serde_json::json!({
                "package": p.package,
                "titles": p.plan.titles.iter().map(|t|
                    serde_json::json!([t.title_id, t.version, t.kind, t.action, t.restores_archived])).collect::<Vec<_>>(),
                "bytes": p.plan.bytes_to_copy,
                "refusals": p.plan.refusals.len(),
            })
        })
        .collect();
    parts.push(serde_json::json!([
        options.reinstall,
        options.allow_downgrade,
        options.keep_required_system_version,
        options.to_sd
    ]));
    parts
}

/// The whole selection against the free space: the budget per storage, a refusal when the packages
/// together do not fit (each one alone may), and the packages to leave out so the rest fits (the
/// biggest first, just enough of them).
fn space_of(
    views: &[PackagePlanView],
    to_sd: bool,
    free_nand: Option<u64>,
    free_sd: Option<u64>,
) -> (SpaceBudgets, Vec<installplan::Refusal>, Vec<String>) {
    let needed: u64 = views.iter().map(|v| v.needed_bytes).sum();
    let space = if to_sd {
        SpaceBudgets {
            nand: installplan::StorageBudget::new(0, free_nand),
            sd: installplan::StorageBudget::new(needed, free_sd),
        }
    } else {
        SpaceBudgets {
            nand: installplan::StorageBudget::new(needed, free_nand),
            sd: installplan::StorageBudget::new(0, free_sd),
        }
    };
    let used = if to_sd { &space.sd } else { &space.nand };
    let mut refusals = Vec::new();
    let mut deselect = Vec::new();
    if !used.fits {
        let free = used.free_bytes.unwrap_or(0);
        let one_refused = views.iter().any(|v| {
            v.plan
                .refusals
                .iter()
                .any(|r| r.code == installplan::RefusalCode::NoSpace)
        });
        if !one_refused {
            refusals.push(installplan::Refusal {
                code: installplan::RefusalCode::NoSpace,
                title_id: None,
                message: format!(
                    "{} bytes are needed for the selected packages together but only {free} are free (over by {})",
                    used.needed_bytes, used.over_by_bytes
                ),
            });
        }
        let mut by_size: Vec<&PackagePlanView> =
            views.iter().filter(|v| v.needed_bytes > 0).collect();
        by_size.sort_by_key(|v| std::cmp::Reverse(v.needed_bytes));
        let mut freed = 0;
        for v in by_size {
            if freed >= used.over_by_bytes {
                break;
            }
            freed += v.needed_bytes;
            deselect.push(v.package.clone());
        }
    }
    (space, refusals, deselect)
}

/// The inventory an install onto the console storage plans against: with the memory card mounted it holds the
/// memory card's entries too, so an archived update or extra whose entry the console keeps on the memory card
/// (listed, files gone) is seen as archived, not as installed. Without the memory card's list those entries
/// cannot be told apart and the plan says so in a warning.
fn install_inventory(target: &Target, image: &inst::Image) -> ApiResult<titles::Inventory> {
    uninstall_inventory(target, image)
}

/// Why a plan with nothing to write cannot go ahead: every title in it is already on the card at this version.
/// Plain words with the way out, so a person is never left with an empty plan and no reason.
fn nothing_to_install(views: &[PackagePlanView]) -> installplan::Refusal {
    let mut parts: Vec<String> = Vec::new();
    let mut first = None;
    for title in views.iter().flat_map(|v| v.plan.titles.iter()) {
        if title.action != installplan::Action::Skip {
            continue;
        }
        first.get_or_insert_with(|| title.title_id.clone());
        let what = match title.kind {
            "application" => "the game",
            "patch" => "the update",
            _ => "the extra",
        };
        parts.push(format!(
            "{what} {} (version {}, release {}) is already on the card at this version",
            title.title_id,
            title.version,
            title.version >> 16
        ));
    }
    let message = if parts.is_empty() {
        "The selected packages hold nothing this card needs, so there is nothing to write."
            .to_string()
    } else {
        format!(
            "Nothing needs installing: {}. Its files are there already, so nothing would be written. To write it again anyway, ask for a reinstall.",
            parts.join("; ")
        )
    };
    installplan::Refusal {
        code: installplan::RefusalCode::NothingToInstall,
        title_id: if parts.len() == 1 { first } else { None },
        message,
    }
}

/// The error of a build that has nothing to build: the plan's own reasons in plain words, what is still safe and what to do.
fn install_refused(view: &InstallPlanView) -> ApiError {
    let reasons: Vec<String> = view
        .packages
        .iter()
        .flat_map(|p| p.plan.refusals.iter())
        .chain(view.refusals.iter())
        .map(|r| r.message.clone())
        .collect();
    let message = if reasons.is_empty() {
        "The install has nothing to write: the plan holds no title this card needs.".to_string()
    } else {
        reasons.join("; ")
    };
    ApiError::refused(message)
        .safe("Nothing was written to the card.")
        .hint("plan the install again and read why it cannot go ahead; reinstall writes an installed title again")
}

fn plan_install_inner(
    target: &Target,
    packages: &[PathBuf],
    options: &InstallOptions,
    image: &inst::Image,
) -> ApiResult<(InstallPlanView, Vec<inst::PackagePlan>, titles::Inventory)> {
    if packages.is_empty() {
        return Err(ApiError::invalid("no package was given"));
    }
    let (plans, inventory) = if options.to_sd {
        let sd_root = target
            .sd_root
            .as_ref()
            .ok_or_else(|| ApiError::invalid("installing to the SD needs the card's sd_root"))?;
        let sd = sdi::SdTarget::for_image(sd_root, image)?;
        let inventory = sdi::inventory_with_sd(image, &sd)?;
        let plans = sdi::plan_packages_sd(
            image,
            sd_root,
            packages,
            options.reinstall,
            options.allow_downgrade,
            &inventory,
        )?;
        (plans, inventory)
    } else {
        let inventory = install_inventory(target, image)?;
        let plans = inst::plan_packages(
            image,
            packages,
            options.reinstall,
            options.allow_downgrade,
            &inventory,
        )?;
        (plans, inventory)
    };
    let views: Vec<PackagePlanView> = plans
        .iter()
        .map(|p| PackagePlanView {
            package: p.package.display().to_string(),
            shape: p.report.shape.clone(),
            size_bytes: p.report.size_bytes,
            needed_bytes: p.plan.needed_bytes,
            plan: p.plan.clone(),
        })
        .collect();
    let bytes = views.iter().map(|v| v.plan.bytes_to_copy).sum();
    let free_nand = image.user_free_bytes().ok();
    let free_sd = target.sd_root.as_deref().and_then(|root| {
        use super::preflight::{SystemProbe, VolumeProbe};
        SystemProbe.probe(root).free_bytes
    });
    let (space, mut refusals, deselect_to_fit) =
        space_of(&views, options.to_sd, free_nand, free_sd);
    let installable = !views.is_empty()
        && refusals.is_empty()
        && views.iter().all(|v| v.plan.refusals.is_empty())
        && views.iter().any(|v| v.plan.installable());
    // A plan that cannot go ahead always says why: when no package was refused, every title in it is already
    // on the card, and that is spelled out instead of leaving an empty plan with no reason.
    if !installable && refusals.is_empty() && views.iter().all(|v| v.plan.refusals.is_empty()) {
        refusals.push(nothing_to_install(&views));
    }
    let hash = plan_hash(
        "install",
        target.label.as_deref(),
        &install_hash_parts(&views, options),
    );
    Ok((
        InstallPlanView {
            packages: views,
            installable,
            bytes_to_copy: bytes,
            space,
            refusals,
            deselect_to_fit,
            plan_hash: hash,
        },
        plans,
        inventory,
    ))
}

pub fn install_plan(
    target: &Target,
    packages: &[PathBuf],
    options: &InstallOptions,
    progress: &dyn Progress,
) -> ApiResult<InstallPlanView> {
    stage(progress, "install_plan", "plan", "planning the install")?;
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    plan_install_inner(target, packages, options, &image).map(|(view, _, _)| view)
}

// ---------------------------------------------------------------------------------------------
// Build: delta files (cards) or direct image writes (image files)

/// Where a build writes its result.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildOutput {
    /// The delta file to write; defaults to a new file in `default_delta_dir()`.
    #[serde(default)]
    pub delta_out: Option<String>,
    /// For an image file only: write the image itself instead of producing a delta.
    #[serde(default)]
    pub write_image_directly: bool,
    #[serde(default)]
    pub timestamp: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct DeltaBuilt {
    pub path: String,
    pub ranges: usize,
    pub bytes: u64,
    /// The token `apply_delta` needs as `confirm`.
    pub delta_id: String,
}

#[derive(Debug, Serialize)]
pub struct BuildResult {
    pub plan_hash: String,
    pub delta: Option<DeltaBuilt>,
    pub report: serde_json::Value,
    pub note: Option<String>,
}

pub fn check_confirm(expected: &str, given: &str, what: &str) -> ApiResult<()> {
    if given.is_empty() || given != expected {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            format!("the confirmation does not match the current {what}"),
        )
        .hint(if what == "delta" {
            "get the delta_id from delta_info (or the build result) and pass it as confirm".to_string()
        } else {
            format!("plan first, show the plan to the user, then pass the plan's hash as confirm (the {what} may have changed)")
        }));
    }
    Ok(())
}

fn new_delta_path(out: &BuildOutput, stem: &str) -> PathBuf {
    match &out.delta_out {
        Some(path) => PathBuf::from(path),
        None => {
            let name: String = stem
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .take(40)
                .collect();
            default_delta_dir().join(format!("{}-{name}.delta", inst::unix_now()))
        }
    }
}

fn open_overlay(target: &Target, delta_path: &Path) -> ApiResult<ov::OverlayShared> {
    if delta_path.exists() {
        return Err(ApiError::refused(format!(
            "{} already exists",
            delta_path.display()
        )));
    }
    if let Some(dir) = delta_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partitions = ov::gpp_partitions(&target.image, target.base_offset)?;
    let end = partitions
        .iter()
        .map(|p| p.start + p.len)
        .max()
        .ok_or_else(|| ApiError::refused("no partitions were found at the emuMMC offset"))?;
    let spill = PathBuf::from(format!("{}.spill", delta_path.display()));
    let device = ov::OverlayDevice::open(&target.image, &spill, Some((target.base_offset, end)))?;
    Ok(ov::OverlayShared::new(device))
}

fn finish_delta(
    shared: &ov::OverlayShared,
    target: &Target,
    delta_path: &Path,
    description: String,
) -> ApiResult<DeltaBuilt> {
    let meta = ov::DeltaMeta {
        target: ov::describe_target(&target.image, target.label.clone(), target.base_offset)?,
        partitions: ov::gpp_partitions(&target.image, target.base_offset)?,
        description,
        created: inst::unix_now().into(),
    };
    let summary = shared.with(|d| d.export_delta(delta_path, meta))?;
    let _ = std::fs::remove_file(format!("{}.spill", delta_path.display()));
    Ok(DeltaBuilt {
        path: delta_path.display().to_string(),
        ranges: summary.ranges,
        bytes: summary.bytes,
        delta_id: delta_id(delta_path)?,
    })
}

/// The confirmation token of a delta: a digest of its manifest (target, ranges and hashes).
pub fn delta_id(path: &Path) -> ApiResult<String> {
    let (manifest, _) = ov::read_manifest(path)?;
    let text = serde_json::to_vec(&manifest).map_err(|e| anyhow!(e))?;
    Ok(hash_hex(&text)[..16].to_string())
}

/// Runs `body` on an overlay over the card (a delta results) or directly on an image file.
fn with_target<T>(
    target: &Target,
    out: &BuildOutput,
    stem: &str,
    description: String,
    body: impl FnOnce(&inst::Image) -> ApiResult<T>,
) -> ApiResult<(T, Option<DeltaBuilt>)> {
    let keys = target.keys()?;
    if target.is_card || !out.write_image_directly {
        let path = new_delta_path(out, stem);
        let shared = open_overlay(target, &path)?;
        let image = inst::Image::overlaid(&target.image, target.base_offset, &keys, &shared);
        let result = body(&image);
        match result {
            Ok(value) => {
                let delta = finish_delta(&shared, target, &path, description)?;
                Ok((value, Some(delta)))
            }
            Err(error) => {
                let _ = std::fs::remove_file(format!("{}.spill", path.display()));
                Err(error)
            }
        }
    } else {
        inst::check_image_target(&target.image).map_err(|e| ApiError::refused(e.to_string()))?;
        let image = inst::Image::file(&target.image, target.base_offset, &keys);
        body(&image).map(|v| (v, None))
    }
}

pub fn install_build(
    target: &Target,
    packages: &[PathBuf],
    options: &InstallOptions,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    let _guard = OperationGuard::acquire("install_build")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    stage(
        progress,
        "install_build",
        "plan",
        "re-planning against the current card",
    )?;
    let keys = target.keys()?;
    let probe = inst::Image::file(&target.image, target.base_offset, &keys);
    let (view, _, _) = plan_install_inner(target, packages, options, &probe)?;
    check_confirm(&view.plan_hash, confirm, "install plan")?;
    if !view.installable {
        return Err(install_refused(&view));
    }
    let names: Vec<String> = packages
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    let stem = names.first().cloned().unwrap_or_else(|| "install".into());
    let description = format!(
        "install{} {}",
        if options.to_sd { " to the SD card" } else { "" },
        names.join(", ")
    );
    let timestamp = out.timestamp.unwrap_or_else(inst::unix_now);
    let (report, delta) = with_target(target, out, &stem, description, |image| {
        stage(progress, "install_build", "build", "building the install")?;
        let (plans, inventory, sd) = if options.to_sd {
            let sd_root = target
                .sd_root
                .as_ref()
                .ok_or_else(|| ApiError::invalid("installing to the SD needs sd_root"))?;
            let sd = sdi::SdTarget::for_image(sd_root, image)?;
            let inventory = sdi::inventory_with_sd(image, &sd)?;
            let plans = sdi::plan_packages_sd(
                image,
                sd_root,
                packages,
                options.reinstall,
                options.allow_downgrade,
                &inventory,
            )?;
            (plans, inventory, Some(sd_root.clone()))
        } else {
            let inventory = install_inventory(target, image)?;
            let plans = inst::plan_packages(
                image,
                packages,
                options.reinstall,
                options.allow_downgrade,
                &inventory,
            )?;
            (plans, inventory, None)
        };
        let mut work = Vec::new();
        for p in &plans {
            stage(
                progress,
                "install_build",
                "package",
                &p.package.display().to_string(),
            )?;
            work.extend(inst::build_work(
                &p.package,
                &p.report,
                &p.plan,
                &inventory,
                image.keys,
                inst::BuildOptions {
                    keep_required_system_version: options.keep_required_system_version,
                },
            )?);
        }
        if work.is_empty() {
            return Err(install_refused(&view));
        }
        stage(
            progress,
            "install_build",
            "write",
            "writing content and records",
        )?;
        let report = match sd {
            Some(sd_root) => {
                sdi::mark_sd(&mut work);
                serde_json::to_value(sdi::apply_install_sd(image, &sd_root, &work, timestamp)?)
            }
            None => serde_json::to_value(inst::apply_install(image, &work, timestamp)?),
        }
        .map_err(|e| anyhow!(e))?;
        Ok(report)
    })?;
    let note = options.to_sd.then(|| {
        "The SD files and the SD content database are already written to the card folder; the console records only exist once the delta is applied".to_string()
    });
    Ok(BuildResult {
        plan_hash: view.plan_hash,
        delta,
        report,
        note,
    })
}

// ---------------------------------------------------------------------------------------------
// Uninstall (one game or many), with an optional export first

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallOptions {
    /// Keep tickets in ES (the console does; default true).
    #[serde(default = "yes")]
    pub keep_tickets: bool,
    /// Remove an application together with its update and add-ons (default true). In a bulk request
    /// each item has its own flag and this one is only the default for items that leave it out.
    #[serde(default = "yes")]
    pub cascade: bool,
    /// Run steps no console lab has confirmed yet.
    #[serde(default)]
    pub unverified_ok: bool,
    /// Export every game to NSP files (into `export_dir`) and verify them before anything is removed;
    /// a failed export stops the removal.
    #[serde(default)]
    pub export_first: bool,
    /// The folder the exports go to (one sub-folder per game; required with `export_first`).
    #[serde(default)]
    pub export_dir: Option<String>,
}

fn yes() -> bool {
    true
}

impl Default for UninstallOptions {
    fn default() -> Self {
        Self {
            keep_tickets: true,
            cascade: true,
            unverified_ok: false,
            export_first: false,
            export_dir: None,
        }
    }
}

/// One title of a bulk removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallItem {
    /// 16 hex digits: an application, an update or an add-on.
    pub title_id: String,
    /// Remove an application together with its update and add-ons (default true).
    #[serde(default = "yes")]
    pub cascade: bool,
}

/// Sizes of one game's content by kind, in bytes.
#[derive(Debug, Clone, Default, Serialize)]
pub struct GameSizes {
    pub base: u64,
    pub update: u64,
    pub dlc: u64,
    pub other: u64,
    pub total: u64,
}

/// What a person needs to see to confirm removing one game.
#[derive(Debug, Clone, Serialize)]
pub struct UninstallGame {
    pub application_id: String,
    pub name: Option<String>,
    pub publisher: Option<String>,
    pub display_version: Option<String>,
    /// `built-in user`, `sd card` or `mixed`.
    pub storage: String,
    pub on_sd: bool,
    /// An archived game: the removal only takes the console's leftover entry away (no files, no
    /// tickets, no save data), so there is nothing to free and nothing to export.
    pub archived: bool,
    pub records: usize,
    pub has_update: bool,
    pub update_version: Option<u32>,
    pub dlc_count: usize,
    pub sizes: GameSizes,
    /// What this removal frees: the content nothing else uses.
    pub frees_bytes: u64,
    /// The game is exported to NSP first (only with `export_first`).
    pub export_planned: bool,
    pub export_path: Option<String>,
}

/// One game's export, as planned.
#[derive(Debug, Clone, Serialize)]
pub struct ExportJobView {
    pub application_id: String,
    pub name: Option<String>,
    /// What is exported: `all`, or a list such as `update,dlc:0100…`.
    pub records: String,
    pub path: String,
    /// The titles the removal takes out (the export must contain them).
    pub titles: Vec<String>,
    /// About how much space the NSP files take.
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExportPlan {
    pub planned: bool,
    pub dir: Option<String>,
    pub jobs: Vec<ExportJobView>,
    pub needed_bytes: u64,
    /// Free space where the exports go, when it could be read.
    pub free_bytes: Option<u64>,
    pub over_by_bytes: u64,
}

/// One title of the request, planned.
#[derive(Debug, Serialize)]
pub struct UninstallItemPlan {
    pub title_id: String,
    pub cascade: bool,
    pub plan: up::UninstallPlan,
    pub game: Option<UninstallGame>,
    /// Another item of the request already removes everything this one would: it is skipped.
    pub covered_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ItemRefusal {
    pub title_id: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Default, Serialize)]
pub struct UninstallTotals {
    pub games: usize,
    /// How many of those games are archived (leftover entries only).
    pub archived_games: usize,
    pub records: usize,
    /// Space freed on the console storage and the memory card together.
    pub frees_bytes: u64,
    /// Titles stored on the memory card: their files there are deleted by `uninstall_finish`.
    pub sd_card_titles: usize,
}

/// One plan for removing several titles: one `plan_hash`, one delta.
#[derive(Debug, Serialize)]
pub struct BulkUninstallPlanView {
    pub items: Vec<UninstallItemPlan>,
    /// Every item can be removed (and the export, if any, fits). Building is refused otherwise: take
    /// the refused titles out of the list.
    pub executable: bool,
    pub refusals: Vec<ItemRefusal>,
    pub export: ExportPlan,
    pub totals: UninstallTotals,
    /// Pass this as `confirm` to `uninstall_bulk_build`; it changes whenever the plan changes.
    pub plan_hash: String,
}

/// The single-title plan: the plan itself plus what a confirmation needs.
#[derive(Debug, Serialize)]
pub struct UninstallPlanView {
    pub plan: up::UninstallPlan,
    pub plan_hash: String,
    pub game: Option<UninstallGame>,
    pub export: ExportPlan,
}

/// The inventory an uninstall plans against: with the memory card's entries when it is mounted.
fn uninstall_inventory(target: &Target, image: &inst::Image) -> ApiResult<titles::Inventory> {
    Ok(match &target.sd_root {
        Some(sd_root) => match sdi::SdTarget::for_image(sd_root, image) {
            Ok(sd) => sdi::inventory_with_sd(image, &sd)?,
            Err(_) => image.inventory()?,
        },
        None => image.inventory()?,
    })
}

fn removal_rank(inventory: &titles::Inventory, title: u64) -> u8 {
    inventory
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .find(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(title))
        .map_or(2, |r| match r.kind {
            "add-on" => 0,
            "patch" => 1,
            _ => 2,
        })
}

fn game_sizes(app: &titles::App) -> GameSizes {
    let mut sizes = GameSizes::default();
    for record in &app.records {
        let bytes: u64 = record.contents.iter().map(|c| c.size).sum();
        match record.kind {
            "application" => sizes.base += bytes,
            "patch" => sizes.update += bytes,
            "add-on" => sizes.dlc += bytes,
            _ => sizes.other += bytes,
        }
        sizes.total += bytes;
    }
    sizes
}

/// A folder name for one game's export: its name when known, always with the application id.
fn export_folder_name(name: Option<&str>, application_id: &str) -> String {
    let clean: String = name
        .unwrap_or("")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_.()[]".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean: String = clean.trim().chars().take(80).collect();
    if clean.is_empty() {
        application_id.to_string()
    } else {
        format!("{clean} [{application_id}]")
    }
}

/// Free space at `dir` or its nearest existing parent.
fn free_bytes_near(dir: &Path) -> Option<u64> {
    use super::preflight::{SystemProbe, VolumeProbe};
    let mut at = Some(dir);
    while let Some(p) = at {
        if p.exists() {
            return SystemProbe.probe(p).free_bytes;
        }
        at = p.parent().filter(|q| !q.as_os_str().is_empty());
    }
    None
}

#[derive(Default)]
struct ExportWant {
    all: bool,
    base: bool,
    update: bool,
    dlc: BTreeSet<String>,
    titles: BTreeSet<String>,
    bytes: u64,
}

impl ExportWant {
    fn records(&self) -> String {
        if self.all {
            return "all".into();
        }
        let mut parts: Vec<String> = Vec::new();
        if self.base {
            parts.push("base".into());
        }
        if self.update {
            parts.push("update".into());
        }
        parts.extend(self.dlc.iter().map(|d| format!("dlc:{d}")));
        parts.join(",")
    }
}

/// One title of a bulk removal, planned against the card as it is now.
#[derive(Debug)]
struct PlannedItem {
    id: u64,
    cascade: bool,
    plan: up::UninstallPlan,
    covered_by: Option<String>,
}

/// Parses the items, drops repeats, orders them like a careful person would (add-ons, then updates,
/// then bases) and plans each against the same inventory. An item whose whole removal an earlier item
/// already covers is marked (`covered_by`) and skipped when building.
fn plan_uninstall_items(
    inventory: &titles::Inventory,
    items: &[UninstallItem],
    keep_tickets: bool,
    sd_available: bool,
) -> ApiResult<Vec<PlannedItem>> {
    let mut wanted: Vec<(u64, bool)> = Vec::new();
    for item in items {
        let id = parse_title_id(&item.title_id)?;
        if !wanted.iter().any(|(w, _)| *w == id) {
            wanted.push((id, item.cascade));
        }
    }
    wanted.sort_by_key(|(id, _)| removal_rank(inventory, *id));
    let mut planned: Vec<PlannedItem> = Vec::new();
    let mut removed_before: Vec<(String, BTreeSet<String>)> = Vec::new();
    for (id, cascade) in wanted {
        let plan = up::plan_for(
            inventory,
            id,
            &up::UninstallOptions {
                keep_tickets,
                cascade,
            },
            sd_available,
        );
        let removed: BTreeSet<String> = plan.removes.iter().map(|r| r.title_id.clone()).collect();
        let covered_by = if plan.executable() {
            removed_before
                .iter()
                .find(|(_, earlier)| removed.is_subset(earlier))
                .map(|(title, _)| title.clone())
        } else {
            None
        };
        if covered_by.is_none() && plan.executable() {
            removed_before.push((format!("{id:016x}"), removed));
        }
        planned.push(PlannedItem {
            id,
            cascade,
            plan,
            covered_by,
        });
    }
    Ok(planned)
}

/// Whether a bulk plan must look up game names (reading control data takes a moment). The plan the
/// person sees always has them. The re-plan a build does must have them whenever the plan hash covers
/// them: with `export_first` the export folder names come from the game names, so a build that
/// planned without names could never match the plan that was confirmed.
fn bulk_plan_with_names(options: &UninstallOptions, for_build: bool) -> bool {
    !for_build || options.export_first
}

fn uninstall_bulk_plan_inner(
    target: &Target,
    items: &[UninstallItem],
    options: &UninstallOptions,
    image: &inst::Image,
    details: bool,
) -> ApiResult<BulkUninstallPlanView> {
    if items.is_empty() {
        return Err(ApiError::invalid("no game was given"));
    }
    let inventory = uninstall_inventory(target, image)?;
    let meta = if details {
        let applications =
            removal_applications(&inventory, items, options, target.sd_root.is_some())?;
        if applications.is_empty() {
            BTreeMap::new()
        } else {
            let only = (applications.len() == 1)
                .then(|| applications.iter().next())
                .flatten()
                .and_then(|a| u64::from_str_radix(a, 16).ok());
            app_metadata_for(target, image.keys, only, None).0
        }
    } else {
        BTreeMap::new()
    };
    bulk_plan_from(
        target.label.as_deref(),
        target.sd_root.is_some(),
        &inventory,
        &meta,
        items,
        options,
    )
}

/// The applications the items would remove something of (their names are looked up for the plan).
fn removal_applications(
    inventory: &titles::Inventory,
    items: &[UninstallItem],
    options: &UninstallOptions,
    sd_available: bool,
) -> ApiResult<BTreeSet<String>> {
    let planned = plan_uninstall_items(inventory, items, options.keep_tickets, sd_available)?;
    Ok(planned
        .iter()
        .filter_map(|p| p.plan.application_id.clone())
        .collect())
}

/// The plan itself, from an inventory and the names already looked up: no card access, so it can be
/// tested with a made-up inventory.
fn bulk_plan_from(
    label: Option<&str>,
    sd_available: bool,
    inventory: &titles::Inventory,
    meta: &BTreeMap<String, AppMeta>,
    items: &[UninstallItem],
    options: &UninstallOptions,
) -> ApiResult<BulkUninstallPlanView> {
    let export_dir = options
        .export_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty());
    if options.export_first && export_dir.is_none() {
        return Err(ApiError::invalid(
            "export_first needs export_dir: the folder the NSP files go to",
        ));
    }
    let planned = plan_uninstall_items(inventory, items, options.keep_tickets, sd_available)?;

    // What each application needs exported (the union over the items that remove something of it).
    let sizes: BTreeMap<&str, u64> = inventory
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .flat_map(|r| r.contents.iter())
        .map(|c| (c.content_id.as_str(), c.size))
        .collect();
    let mut wants: BTreeMap<String, ExportWant> = BTreeMap::new();
    let mut refusals: Vec<ItemRefusal> = Vec::new();
    let mut frees = 0u64;
    let mut totals = UninstallTotals::default();
    let mut counted_apps: BTreeSet<String> = BTreeSet::new();
    for PlannedItem {
        id,
        plan,
        covered_by: covered,
        ..
    } in &planned
    {
        let title = format!("{id:016x}");
        for (code, message) in &plan.refusals {
            refusals.push(ItemRefusal {
                title_id: title.clone(),
                code: serde_json::to_value(code)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default(),
                message: message.clone(),
            });
        }
        if plan.removes.is_empty() && plan.refusals.is_empty() {
            refusals.push(ItemRefusal {
                title_id: title.clone(),
                code: "nothing_to_remove".into(),
                message: format!("{title} has nothing to remove"),
            });
        }
        if covered.is_some() || !plan.executable() {
            continue;
        }
        totals.records += plan.removes.len();
        for r in &plan.removes {
            frees += r
                .content_to_delete
                .iter()
                .map(|c| sizes.get(c.as_str()).copied().unwrap_or(0))
                .sum::<u64>();
        }
        let Some(app_id) = plan.application_id.clone() else {
            continue;
        };
        if counted_apps.insert(app_id.clone()) {
            totals.games += 1;
            if plan.archived {
                totals.archived_games += 1;
            }
        }
        // An archived game has no content: there is nothing to export.
        if plan.archived {
            continue;
        }
        let want = wants.entry(app_id.clone()).or_default();
        if plan.removes_application {
            want.all = true;
        }
        for r in &plan.removes {
            match r.kind {
                "application" => want.base = true,
                "patch" => want.update = true,
                _ => {
                    want.dlc.insert(r.title_id.clone());
                }
            }
            want.titles.insert(r.title_id.clone());
            let mut seen = BTreeSet::new();
            let record_contents = inventory
                .apps
                .iter()
                .flat_map(|a| a.records.iter())
                .find(|rec| rec.title_id == r.title_id)
                .map(|rec| rec.contents.as_slice())
                .unwrap_or(&[]);
            want.bytes += record_contents
                .iter()
                .filter(|c| seen.insert(c.content_id.as_str()))
                .map(|c| c.size)
                .sum::<u64>();
        }
    }
    totals.frees_bytes = frees;
    totals.sd_card_titles = planned
        .iter()
        .filter(|p| p.covered_by.is_none() && p.plan.executable() && !p.plan.archived)
        .flat_map(|p| p.plan.removes.iter())
        .filter(|r| {
            inventory
                .apps
                .iter()
                .flat_map(|a| a.records.iter())
                .any(|rec| rec.title_id == r.title_id && rec.storage == "sd card")
        })
        .count();

    // The export plan.
    let mut export = ExportPlan {
        planned: options.export_first,
        dir: export_dir.map(str::to_string),
        ..ExportPlan::default()
    };
    if let (true, Some(dir)) = (options.export_first, export_dir) {
        for (app_id, want) in &wants {
            let name = meta.get(app_id).and_then(|m| m.name.clone());
            let path = Path::new(dir).join(export_folder_name(name.as_deref(), app_id));
            if path.exists() {
                refusals.push(ItemRefusal {
                    title_id: app_id.clone(),
                    code: "export_exists".into(),
                    message: format!(
                        "the export folder {} already exists: choose another folder or remove it",
                        path.display()
                    ),
                });
            }
            export.needed_bytes += want.bytes;
            export.jobs.push(ExportJobView {
                application_id: app_id.clone(),
                name,
                records: want.records(),
                path: path.display().to_string(),
                titles: want.titles.iter().cloned().collect(),
                bytes: want.bytes,
            });
        }
        export.free_bytes = free_bytes_near(Path::new(dir));
        if let Some(free) = export.free_bytes {
            export.over_by_bytes = export.needed_bytes.saturating_sub(free);
            if export.over_by_bytes > 0 {
                refusals.push(ItemRefusal {
                    title_id: String::new(),
                    code: "no_space".into(),
                    message: format!(
                        "the exports need {} bytes but only {free} are free where they go (over by {})",
                        export.needed_bytes, export.over_by_bytes
                    ),
                });
            }
        }
    }

    let item_plans: Vec<UninstallItemPlan> = planned
        .into_iter()
        .map(
            |PlannedItem {
                 id,
                 cascade,
                 plan,
                 covered_by,
             }| {
                let game = plan.application_id.as_ref().and_then(|app_id| {
                    let app = inventory
                        .apps
                        .iter()
                        .find(|a| &a.application_id == app_id)?;
                    let m = meta.get(app_id);
                    let export_job = export.jobs.iter().find(|j| &j.application_id == app_id);
                    let storages: BTreeSet<&str> =
                        app.records.iter().map(|r| r.storage.as_str()).collect();
                    let update = app
                        .records
                        .iter()
                        .filter(|r| r.kind == "patch")
                        .max_by_key(|r| r.version);
                    Some(UninstallGame {
                        application_id: app_id.clone(),
                        name: m.and_then(|m| m.name.clone()),
                        publisher: m.and_then(|m| m.publisher.clone()),
                        display_version: m.and_then(|m| m.display_version.clone()),
                        storage: if storages.len() == 1 {
                            storages.iter().next().unwrap().to_string()
                        } else {
                            "mixed".into()
                        },
                        on_sd: storages.contains("sd card"),
                        archived: plan.archived,
                        records: app.records.len(),
                        has_update: update.is_some(),
                        update_version: update.map(|r| r.version),
                        dlc_count: app.records.iter().filter(|r| r.kind == "add-on").count(),
                        sizes: game_sizes(app),
                        frees_bytes: plan
                            .removes
                            .iter()
                            .flat_map(|r| r.content_to_delete.iter())
                            .map(|c| sizes.get(c.as_str()).copied().unwrap_or(0))
                            .sum(),
                        export_planned: export_job.is_some(),
                        export_path: export_job.map(|j| j.path.clone()),
                    })
                });
                UninstallItemPlan {
                    title_id: format!("{id:016x}"),
                    cascade,
                    plan,
                    game,
                    covered_by,
                }
            },
        )
        .collect();

    let executable = refusals.is_empty()
        && item_plans
            .iter()
            .all(|i| i.covered_by.is_some() || i.plan.executable());
    let parts = vec![serde_json::json!({
        "items": item_plans.iter().map(|i| serde_json::json!([
            i.title_id,
            i.cascade,
            i.plan.removes.iter().map(|r| serde_json::json!([r.title_id, r.version, r.kind,
                r.content_to_delete.len(), r.ticket_rights_id])).collect::<Vec<_>>(),
            i.plan.refusals.len(),
            i.covered_by,
            i.plan.archived,
        ])).collect::<Vec<_>>(),
        "options": [options.keep_tickets, options.unverified_ok, options.export_first, export_dir],
        "export": export.jobs.iter().map(|j| [&j.application_id, &j.records, &j.path]).collect::<Vec<_>>(),
    })];
    let hash = plan_hash("uninstall", label, &parts);
    Ok(BulkUninstallPlanView {
        items: item_plans,
        executable,
        refusals,
        export,
        totals,
        plan_hash: hash,
    })
}

/// Read-only plan of removing SEVERAL titles at once: one `plan_hash`, one delta. Each item is a title
/// id with its own cascade flag; overlapping items are noticed (`covered_by`). The plan carries what the
/// confirmation needs for every game: name, sizes, whether it has an update or add-ons, what it frees,
/// and whether (and where) it is exported first.
pub fn uninstall_bulk_plan(
    target: &Target,
    items: &[UninstallItem],
    options: &UninstallOptions,
    progress: &dyn Progress,
) -> ApiResult<BulkUninstallPlanView> {
    target.require_can_change()?;
    stage(
        progress,
        "uninstall_plan",
        "plan",
        "planning the removal of the selected games",
    )?;
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    uninstall_bulk_plan_inner(
        target,
        items,
        options,
        &image,
        bulk_plan_with_names(options, false),
    )
}

fn single(title: &str, options: &UninstallOptions) -> Vec<UninstallItem> {
    vec![UninstallItem {
        title_id: title.to_string(),
        cascade: options.cascade,
    }]
}

pub fn uninstall_plan(
    target: &Target,
    title: &str,
    options: &UninstallOptions,
    progress: &dyn Progress,
) -> ApiResult<UninstallPlanView> {
    target.require_can_change()?;
    let mut view = uninstall_bulk_plan(target, &single(title, options), options, progress)?;
    let item = view.items.remove(0);
    Ok(UninstallPlanView {
        plan: item.plan,
        plan_hash: view.plan_hash,
        game: item.game,
        export: view.export,
    })
}

#[derive(Debug, Serialize)]
pub struct MovePlanView {
    pub plan: super::moveplan::MovePlan,
    /// Hash of the plan, for a future confirmed move step.
    pub plan_hash: String,
}

/// Read-only plan of moving a game between the console storage (`to` = "nand") and the memory card
/// (`to` = "sd"). Needs the mounted card (`sd_root` of the target) to know what lives on it.
pub fn move_plan(
    target: &Target,
    title: &str,
    to: &str,
    progress: &dyn Progress,
) -> ApiResult<MovePlanView> {
    target.require_can_change()?;
    use super::cardhealth::Storage;
    stage(progress, "move_plan", "plan", "planning the move")?;
    let id = parse_title_id(title)?;
    let destination = match to {
        "nand" => Storage::Console,
        "sd" => Storage::Card,
        other => {
            return Err(ApiError::invalid(format!(
                "\"{other}\" is not a storage: use nand (console storage) or sd (memory card)"
            )));
        }
    };
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let (inventory, free) = match &target.sd_root {
        Some(sd_root) => {
            let sd = sdi::SdTarget::for_image(sd_root, &image)?;
            let free = match destination {
                Storage::Console => image.user_free_bytes().ok(),
                Storage::Card => {
                    use super::preflight::{SystemProbe, VolumeProbe};
                    SystemProbe.probe(sd_root).free_bytes
                }
            };
            (sdi::inventory_with_sd(&image, &sd)?, free)
        }
        None => (
            image.inventory()?,
            image
                .user_free_bytes()
                .ok()
                .filter(|_| destination == Storage::Console),
        ),
    };
    let plan = super::moveplan::plan(&inventory, id, destination, free);
    let parts = vec![serde_json::json!({
        "title": format!("{id:016x}"),
        "to": to,
        "records": plan.records.iter().map(|r| serde_json::json!([r.title_id, r.version, r.kind, r.files, r.bytes])).collect::<Vec<_>>(),
        "refusals": plan.refusals.len(),
    })];
    let plan_hash = plan_hash("move", target.label.as_deref(), &parts);
    Ok(MovePlanView { plan, plan_hash })
}

/// Exports every planned game to NSP and verifies what was written. Returns what was exported. The
/// first failure removes the folder that export created and stops: nothing is removed from the card.
fn export_before_uninstall(
    target: &Target,
    plan: &ExportPlan,
    progress: &dyn Progress,
) -> ApiResult<Vec<serde_json::Value>> {
    let keys = target.keys()?;
    let mut done = Vec::new();
    for job in &plan.jobs {
        stage(
            progress,
            "uninstall_build",
            "export",
            &format!(
                "exporting {} before removing it",
                job.name.as_deref().unwrap_or(&job.application_id)
            ),
        )?;
        let path = PathBuf::from(&job.path);
        let fail = |why: String| {
            let _ = std::fs::remove_dir_all(&path);
            ApiError::refused(format!(
                "The export of {} did not work ({why}), so nothing was removed from the card.",
                job.name.as_deref().unwrap_or(&job.application_id)
            ))
        };
        let packages = export_nsp_inner(
            target,
            &job.application_id,
            &path,
            &ExportOptions {
                records: Some(job.records.clone()),
                combine: false,
                allow_hash_mismatch: false,
            },
            progress,
        )
        .map_err(|e| fail(e.message.clone()))?;
        verify_export(&keys, &packages, &job.titles).map_err(&fail)?;
        done.push(serde_json::json!({
            "application_id": job.application_id,
            "name": job.name,
            "path": job.path,
            "files": packages.iter().map(|p| p.path.clone()).collect::<Vec<_>>(),
            "bytes": packages.iter().map(|p| p.bytes).sum::<u64>(),
        }));
    }
    Ok(done)
}

/// Re-reads the exported files: every package must parse without problems, match the size that was
/// written, have no hash mismatch, and together hold every title the removal takes out.
fn verify_export(
    keys: &nand::Keys,
    packages: &[ExportedPackage],
    titles: &[String],
) -> Result<(), String> {
    if packages.is_empty() {
        return Err("no package was written".into());
    }
    let mut found: BTreeSet<String> = BTreeSet::new();
    for package in packages {
        if !package.hash_mismatches.is_empty() {
            return Err(format!(
                "{} has content that does not match its content id",
                package.path
            ));
        }
        let size = std::fs::metadata(&package.path)
            .map_err(|e| format!("{} cannot be read back: {e}", package.path))?
            .len();
        if size == 0 || size != package.bytes {
            return Err(format!("{} has the wrong size on disk", package.path));
        }
        let report = nspfile::inspect(Path::new(&package.path), Some(keys), false)
            .map_err(|e| format!("{} does not read back as a package: {e:#}", package.path))?;
        if !report.problems.is_empty() {
            return Err(format!("{}: {}", package.path, report.problems.join("; ")));
        }
        found.extend(report.metas.iter().map(|m| m.title_id.to_lowercase()));
    }
    if let Some(missing) = titles.iter().find(|t| !found.contains(&t.to_lowercase())) {
        return Err(format!("the export does not contain {missing}"));
    }
    Ok(())
}

/// Removes SEVERAL titles in one go: re-plans against the card as it is now, requires `confirm` equal to
/// the plan's `plan_hash`, exports every game first when `export_first` is on (a failed or unverified
/// export stops everything), then writes ONE delta file with all the console-side changes. Games stored
/// on the memory card keep their files there until the delta has been applied and `uninstall_finish`
/// runs: nothing on the card is deleted by this step. `report` is
/// `{ items: [{ title_id, status: "removed"|"covered", report }], exports: [...], sd_cleanup }`.
pub fn uninstall_bulk_build(
    target: &Target,
    items: &[UninstallItem],
    options: &UninstallOptions,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    target.require_can_change()?;
    let _guard = OperationGuard::acquire("uninstall_build")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    stage(
        progress,
        "uninstall_build",
        "plan",
        "re-planning against the current card",
    )?;
    let keys = target.keys()?;
    let probe = inst::Image::file(&target.image, target.base_offset, &keys);
    // With an export the folder names come from the game names, and the plan hash covers those paths:
    // look the names up here too, or the re-plan can never match the plan the user confirmed.
    let view = uninstall_bulk_plan_inner(
        target,
        items,
        options,
        &probe,
        bulk_plan_with_names(options, true),
    )?;
    check_confirm(&view.plan_hash, confirm, "uninstall plan")?;
    if !view.executable {
        return Err(ApiError::refused(if view.refusals.is_empty() {
            "nothing can be removed".to_string()
        } else {
            view.refusals
                .iter()
                .map(|r| {
                    if r.title_id.is_empty() {
                        r.message.clone()
                    } else {
                        format!("{}: {}", r.title_id, r.message)
                    }
                })
                .collect::<Vec<_>>()
                .join("; ")
        }));
    }
    // A damaged journal is found before anything is exported or changed.
    let journal_path = finish_journal_path();
    open_journal(&journal_path)?;
    let exports = if options.export_first {
        export_before_uninstall(target, &view.export, progress)?
    } else {
        Vec::new()
    };
    let timestamp = out.timestamp.unwrap_or_else(inst::unix_now);
    let stem = view.items.first().map_or("uninstall".to_string(), |i| {
        format!("uninstall-{}", i.title_id)
    });
    let description = format!(
        "uninstall {}",
        view.items
            .iter()
            .map(|i| i.title_id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let ((item_reports, cleanup), delta) = with_target(target, out, &stem, description, |image| {
        stage(
            progress,
            "uninstall_build",
            "write",
            "removing records and content",
        )?;
        let mut reports: Vec<serde_json::Value> = Vec::new();
        let mut cleanup: Option<sdi::SdCleanup> = None;
        // Archived games change nothing until the one batch at the end, so they are all planned
        // against the same inventory (read again only after a normal removal has changed the card).
        let mut archived: Vec<(String, up::UninstallPlan)> = Vec::new();
        let mut inventory: Option<titles::Inventory> = None;
        for item in &view.items {
            if let Some(by) = &item.covered_by {
                reports.push(serde_json::json!({
                    "title_id": item.title_id, "status": "covered", "covered_by": by,
                }));
                continue;
            }
            // Planned again on the card as it is after the earlier items.
            let id = parse_title_id(&item.title_id)?;
            if inventory.is_none() {
                inventory = Some(uninstall_inventory(target, image)?);
            }
            let current = inventory.as_ref().expect("read just above");
            let plan = up::plan_for(
                current,
                id,
                &up::UninstallOptions {
                    keep_tickets: options.keep_tickets,
                    cascade: item.cascade,
                },
                target.sd_root.is_some(),
            );
            if !plan.executable() {
                return Err(ApiError::refused(format!(
                    "{}: {}",
                    item.title_id,
                    plan.refusals
                        .iter()
                        .map(|(_, m)| m.clone())
                        .collect::<Vec<_>>()
                        .join("; ")
                )));
            }
            if plan.archived {
                archived.push((item.title_id.clone(), plan));
                continue;
            }
            if let Some(part) = sdi::sd_cleanup_of(&plan, current)? {
                let all = cleanup.get_or_insert_with(sdi::SdCleanup::default);
                all.titles.extend(part.titles);
                for c in part.content {
                    if !all.content.contains(&c) {
                        all.content.push(c);
                    }
                }
            }
            let report =
                inst::apply_uninstall(image, &plan, current, options.unverified_ok, timestamp)?;
            inventory = None;
            reports.push(serde_json::json!({
                "title_id": item.title_id,
                "status": "removed",
                "report": serde_json::to_value(&report).map_err(|e| anyhow!(e))?,
            }));
        }
        if !archived.is_empty() {
            let plans: Vec<&up::UninstallPlan> = archived.iter().map(|(_, p)| p).collect();
            let report =
                serde_json::to_value(inst::apply_archived_cleanup(image, &plans, timestamp)?)
                    .map_err(|e| anyhow!(e))?;
            for (title, _) in &archived {
                reports.push(serde_json::json!({
                    "title_id": title,
                    "status": "removed",
                    "report": report.clone(),
                }));
            }
        }
        Ok((reports, cleanup))
    })?;

    let mut note = None;
    let mut sd_cleanup = serde_json::Value::Null;
    if let Some(cleanup) = cleanup {
        let titles: Vec<String> = cleanup.titles.iter().map(|t| format!("{t:016x}")).collect();
        let content: Vec<String> = cleanup.content.iter().map(|c| inst::hex(c)).collect();
        match (&delta, &target.sd_root) {
            (Some(delta), _) => {
                // The card's files stay where they are until the delta is on the card.
                let recorded = ov::read_manifest(Path::new(&delta.path))
                    .map_err(|e| e.to_string())
                    .and_then(|(manifest, _)| {
                        let mut journal = finishjournal::Journal::load(&journal_path)?;
                        let application = view
                            .items
                            .iter()
                            .find_map(|i| i.plan.application_id.clone())
                            .unwrap_or_default();
                        journal.record_uninstall(
                            target.label.as_deref(),
                            &application,
                            titles.clone(),
                            content.clone(),
                            Some((delta.path.as_str(), delta.delta_id.as_str(), &manifest)),
                            u64::from(timestamp),
                        );
                        journal.save(&journal_path)
                    });
                sd_cleanup = serde_json::json!({
                    "pending": true, "titles": titles, "files": content.len(),
                });
                note = Some(match recorded {
                    Ok(()) => "The game's files on the memory card are still there: nothing on the card was deleted. Apply the delta, then call uninstall_finish to delete them.".to_string(),
                    Err(message) => format!("The removal could not be written to the finish journal ({message}), so uninstall_finish will find nothing to do and the game's files stay on the card until you delete them by hand."),
                });
            }
            (None, Some(sd_root)) => {
                // An image file was written directly: the removal is already in effect.
                let image = inst::Image::file(&target.image, target.base_offset, &keys);
                let sd = sdi::SdTarget::for_image(sd_root, &image)?;
                let report = sdi::finish_sd_cleanup(&sd, &cleanup, timestamp)?;
                sd_cleanup = serde_json::json!({ "pending": false, "report": report });
            }
            (None, None) => {}
        }
    }
    let mut report = serde_json::json!({
        "items": item_reports,
        "exports": exports,
        "sd_cleanup": sd_cleanup,
    });
    // A single removal keeps the shape it always had: the removal's own report at the top.
    if item_reports_single(&report)
        && let Some(inner) = report["items"][0]["report"].as_object().cloned()
    {
        for (key, value) in inner {
            report[key] = value;
        }
    }
    Ok(BuildResult {
        plan_hash: view.plan_hash,
        delta,
        report,
        note,
    })
}

fn item_reports_single(report: &serde_json::Value) -> bool {
    report["items"].as_array().is_some_and(|a| a.len() == 1)
}

pub fn uninstall_build(
    target: &Target,
    title: &str,
    options: &UninstallOptions,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    target.require_can_change()?;
    uninstall_bulk_build(
        target,
        &single(title, options),
        options,
        out,
        confirm,
        progress,
    )
}

/// The second half of removing a game that was stored on the memory card, after the removal's delta
/// was applied: takes the game out of the SD content database and deletes its files there (the ones
/// no other game lists). Call it once with any title of the removal, bulk or not; repeating it is
/// harmless (`already_complete: true`). Refused while the console still lists the game.
/// `confirm` repeats the title id.
pub fn uninstall_finish(
    target: &Target,
    title: &str,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<serde_json::Value> {
    let _guard = OperationGuard::acquire("uninstall_finish")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    let id = parse_title_id(title)?;
    if parse_title_id(confirm).ok() != Some(id) {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            "confirm must repeat the title id",
        )
        .hint("pass the 16-digit title id as confirm"));
    }
    let journal_path = finish_journal_path();
    let journal = open_journal(&journal_path)?;
    let title_text = format!("{id:016x}");
    let Some(entry) = journal
        .pending_uninstall(target.label.as_deref(), &title_text)
        .cloned()
    else {
        return Ok(serde_json::json!({ "already_complete": true, "report": null }));
    };
    let sd_root = target.sd_root.clone().ok_or_else(|| {
        ApiError::invalid("finishing a removal needs the mounted memory card (sd_root)")
    })?;
    stage(
        progress,
        "uninstall_finish",
        "check",
        "checking that the removal is on the card",
    )?;
    let inventory = inventory_of(target)?;
    if let Some(still) = inventory
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .find(|r| entry.titles.contains(&r.title_id))
    {
        return Err(ApiError::refused(format!(
            "the console still lists {}: apply the removal's delta to the card first (the memory card's files are only deleted after that)",
            still.title_id
        )));
    }
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let sd = sdi::SdTarget::for_image(&sd_root, &image)?;
    let cleanup = sdi::SdCleanup {
        titles: entry
            .titles
            .iter()
            .filter_map(|t| u64::from_str_radix(t, 16).ok())
            .collect(),
        content: entry
            .content
            .iter()
            .map(|c| inst::id16(c))
            .collect::<anyhow::Result<_>>()?,
    };
    stage(
        progress,
        "uninstall_finish",
        "delete",
        "deleting the game's files from the memory card",
    )?;
    let report = sdi::finish_sd_cleanup(&sd, &cleanup, inst::unix_now())?;
    let mut value = serde_json::json!({
        "application": entry.application_id,
        "titles": entry.titles,
        "already_complete": false,
        "report": report,
    });
    let recorded = finishjournal::Journal::load(&journal_path).and_then(|mut journal| {
        journal.record_uninstall_finished(
            target.label.as_deref(),
            &entry.titles,
            u64::from(inst::unix_now()),
        );
        journal.save(&journal_path)
    });
    if let Err(message) = recorded {
        value["journal_warning"] = serde_json::json!(message);
    }
    Ok(value)
}

// ---------------------------------------------------------------------------------------------
// Deltas: info, verify, apply

#[derive(Debug, Serialize)]
pub struct DeltaInfo {
    pub file: String,
    pub delta_id: String,
    pub kind: String,
    pub description: String,
    pub created: u64,
    pub label: Option<String>,
    pub ranges: usize,
    pub bytes: u64,
    pub by_partition: BTreeMap<String, (usize, u64)>,
    /// What the change was, when it is one of the emuMMC changes this app makes: `emummc_system_software` (the offline firmware
    /// install) or `emummc_restore` (put back from a backup image). Null for any other change. An undo file keeps the purpose of its change.
    pub purpose: Option<&'static str>,
    /// The firmware version of an `emummc_system_software` change.
    pub version: Option<String>,
}

/// The purpose (and firmware version) of a change from its description, for the plain words in Backups and undo. The descriptions are
/// the ones this app writes (`emummc_firmware`, the care plan's emuMMC step, `emummc_restore`); an undo file's description starts "undo of: ".
pub fn delta_purpose(description: &str) -> (Option<&'static str>, Option<String>) {
    let text = description.strip_prefix("undo of: ").unwrap_or(description);
    if let Some(rest) = text.strip_prefix("system software ")
        && let Some((version, _)) = rest.split_once(" into the emuMMC of ")
    {
        return (Some("emummc_system_software"), Some(version.to_string()));
    }
    if text.starts_with("restore the emuMMC of ") {
        return (Some("emummc_restore"), None);
    }
    (None, None)
}

pub fn delta_info(path: &Path) -> ApiResult<DeltaInfo> {
    let (manifest, _) = ov::read_manifest(path)?;
    let (purpose, version) = delta_purpose(&manifest.description);
    Ok(DeltaInfo {
        purpose,
        version,
        file: path.display().to_string(),
        delta_id: delta_id(path)?,
        kind: manifest.kind.clone(),
        description: manifest.description.clone(),
        created: manifest.created,
        label: manifest.target.label.clone(),
        ranges: manifest.ranges.len(),
        bytes: manifest.total_bytes,
        by_partition: ov::classify(&manifest),
    })
}

#[derive(Debug, Serialize)]
pub struct DeltaVerifyView {
    pub identity_matches: bool,
    pub ready_to_apply: bool,
    pub already_applied: bool,
    pub detail: serde_json::Value,
}

/// Read-only: does the card still hold exactly the bytes the delta was computed from?
pub fn delta_verify(path: &Path, spec: &TargetSpec) -> ApiResult<DeltaVerifyView> {
    let (image, _, _, _, _) = resolve_device(spec, MAIN_CARD_LABEL)?;
    let (manifest, _) = ov::read_manifest(path)?;
    let now = ov::describe_target(&image, None, manifest.target.base_offset)?;
    let t = &manifest.target;
    let identity = now.device_size == t.device_size
        && now.mbr_signature == t.mbr_signature
        && now.first_sector_sha256 == t.first_sector_sha256
        && now.layout == t.layout;
    let mut device = nand::SplitImage::from_store(super::nandstore::open_single_or_set(&image)?);
    let check = if identity {
        Some(ov::check_delta(&manifest, &mut device)?)
    } else {
        None
    };
    Ok(DeltaVerifyView {
        identity_matches: identity,
        ready_to_apply: check.as_ref().is_some_and(|c| c.ready()),
        already_applied: check.as_ref().is_some_and(|c| c.applied()),
        detail: serde_json::json!({ "check": check }),
    })
}

/// How the card write will be authorised on this computer, in one word.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WriteMethod {
    /// Linux with the one-time helper installed: sudo runs the root-owned copy without a password.
    PasswordlessHelper,
    /// The operating system's own prompt (polkit, the macOS administrator dialog, Windows UAC).
    OsPrompt,
    /// No way to ask for rights here: run the command from an administrator shell.
    None,
    /// Linux with the helper installed, but the installed copy is too old (or cannot say what it supports) for this
    /// program: the write is refused until `helper-install` has been run again.
    HelperNeedsReinstall,
}

/// Where the passwordless helper stands for this program, in one word.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HelperProtocolState {
    /// Windows and macOS have no helper: the operating system asks each time.
    NotApplicable,
    NotInstalled,
    /// The installed copy speaks the protocol this program needs and offers the entry points it calls.
    Current,
    /// The installed copy is too old, too new for this program, lacks an entry point or cannot say: run the setup command again.
    NeedsReinstall,
}

#[derive(Debug, Serialize)]
pub struct HelperStatus {
    /// This computer can write a card with the Rust writer (Linux, Windows or macOS).
    pub platform_supported: bool,
    /// How the write is authorised right now.
    pub method: WriteMethod,
    /// The card write needs no further setup: the helper works without a password, or the operating
    /// system's prompt is available. A front end that blocks on a missing helper should use this.
    pub ready: bool,
    /// The root-owned passwordless helper is installed (Linux only; Windows and macOS have none).
    pub helper_installed: bool,
    /// Whether the installed copy is still good enough for this program, decided by the protocol the copy reports
    /// (never by comparing builds or file times): `not_applicable`, `not_installed`, `current` or `needs_reinstall`.
    pub helper_state: HelperProtocolState,
    /// The card helper protocol the installed copy reports (None: nothing installed, or it could not say).
    pub helper_protocol: Option<u32>,
    /// The entry points the installed copy reports (None: nothing installed, or it could not say).
    pub helper_verbs: Option<Vec<String>>,
    /// The oldest card helper protocol this program can use.
    pub protocol_needed: u32,
    /// In plain words, why the installed copy must be installed again (None unless `helper_state` is `needs_reinstall`).
    pub reinstall_reason: Option<String>,
    /// The read-only card reader access rule is installed (Linux).
    pub udev_rule_installed: bool,
    /// Whether `sudo -n` may run the helper without a password (None when it could not be tested).
    pub passwordless: Option<bool>,
    pub helper_path: String,
    /// The one command that sets the helper up (empty where there is nothing to set up).
    pub setup_command: String,
    /// A sentence for a person.
    pub note: String,
}

/// The command to give a person: `sudo switch-sd-mgr helper-install` when the program is reachable on
/// the PATH under that name, otherwise the full quoted path of the program they are running.
pub fn setup_command_for(exe: Option<&Path>, path_env: Option<&std::ffi::OsStr>) -> String {
    let short = platform::helper::SETUP_COMMAND.to_string();
    let Some(exe) = exe else {
        return short;
    };
    let on_path = path_env
        .is_some_and(|paths| std::env::split_paths(paths).any(|d| d.join("switch-sd-mgr") == exe));
    if on_path {
        short
    } else {
        format!(
            "sudo {} helper-install",
            platform::elevate::shell_quote(&exe.display().to_string())
        )
    }
}

/// The words and the method for one helper situation: a pure function of what was found, so every case is tested.
fn describe_helper(
    linux: bool,
    state: Option<&platform::helper::HelperState>,
    os_prompt: bool,
) -> (WriteMethod, HelperProtocolState, Option<String>, String) {
    use platform::helperproto::Compat;
    let installed = state.is_some_and(|s| s.installed);
    let passwordless = state.and_then(|s| s.passwordless);
    let reason = state
        .and_then(|s| s.compat.as_ref())
        .and_then(Compat::reason)
        .map(str::to_string);
    let word = if !linux {
        HelperProtocolState::NotApplicable
    } else if !installed {
        HelperProtocolState::NotInstalled
    } else if reason.is_some() {
        HelperProtocolState::NeedsReinstall
    } else {
        HelperProtocolState::Current
    };
    let helper_works = word == HelperProtocolState::Current && passwordless != Some(false);
    let method = if word == HelperProtocolState::NeedsReinstall {
        WriteMethod::HelperNeedsReinstall
    } else if helper_works {
        WriteMethod::PasswordlessHelper
    } else if os_prompt {
        WriteMethod::OsPrompt
    } else {
        WriteMethod::None
    };
    let note = match (method, linux) {
        (WriteMethod::HelperNeedsReinstall, _) => format!(
            "{}: {}. It is not asked to write to a card until you run the setup command again (once).",
            cardapply::HELPER_OUTDATED_PREFIX,
            reason.as_deref().unwrap_or("it cannot be used as it is")
        ),
        (WriteMethod::PasswordlessHelper, _) => {
            "The card helper is installed: changes are written without a password prompt.".to_string()
        }
        (WriteMethod::OsPrompt, true) => {
            "No card helper is installed: this computer will show its own administrator prompt for each write. Run the setup command once to skip the prompt."
                .to_string()
        }
        (WriteMethod::OsPrompt, false) => {
            "This computer shows its own administrator prompt for each card write; nothing needs to be set up."
                .to_string()
        }
        (WriteMethod::None, true) => {
            "There is no way to ask for administrator rights here. Run the setup command once from a terminal."
                .to_string()
        }
        (WriteMethod::None, false) => {
            "There is no way to ask for administrator rights here; run the command from an administrator shell."
                .to_string()
        }
    };
    (method, word, reason, note)
}

pub fn helper_status() -> HelperStatus {
    use platform::elevate::{Method, Os, choose_methods, detect_env};
    let os = platform::elevate::Os::current();
    let supported = cfg!(any(target_os = "linux", windows, target_os = "macos"));
    let linux = os == Os::Linux;
    let paths = platform::helper::Paths::system();
    let state = if linux {
        Some(platform::helper::state(
            &paths,
            &platform::helper::RealSystem,
        ))
    } else {
        None
    };
    let os_prompt = choose_methods(os, &detect_env(), None).iter().any(|m| {
        matches!(
            m,
            Method::Pkexec | Method::MacAdminPrompt | Method::WindowsUac
        )
    });
    let (method, helper_state, reinstall_reason, note) =
        describe_helper(linux, state.as_ref(), os_prompt);
    let exe_for_command = std::env::current_exe().ok();
    let setup_command = if linux {
        setup_command_for(
            exe_for_command.as_deref(),
            std::env::var_os("PATH").as_deref(),
        )
    } else {
        String::new()
    };
    HelperStatus {
        platform_supported: supported,
        method,
        ready: supported
            && !matches!(
                method,
                WriteMethod::None | WriteMethod::HelperNeedsReinstall
            ),
        helper_installed: state.as_ref().is_some_and(|s| s.installed),
        helper_state,
        helper_protocol: state
            .as_ref()
            .and_then(|s| s.protocol.as_ref())
            .map(|p| p.protocol),
        helper_verbs: state
            .as_ref()
            .and_then(|s| s.protocol.as_ref())
            .map(|p| p.verbs.clone()),
        protocol_needed: platform::helperproto::MIN_HELPER_PROTOCOL,
        reinstall_reason,
        udev_rule_installed: state.as_ref().is_some_and(|s| s.udev_rule_installed),
        passwordless: state.as_ref().and_then(|s| s.passwordless),
        helper_path: if linux {
            paths.binary().display().to_string()
        } else {
            String::new()
        },
        setup_command,
        note,
    }
}

/// The card write. A trait so tests never touch a card or ask for rights.
pub trait CardWriter {
    fn write(&self, request: &cardapply::ApplyRequest) -> Result<ApplyReport, GateError>;
}

/// The real writer: this program's own `delta-apply` engine, elevated through the passwordless helper
/// when it is installed and through the operating system's prompt otherwise. The api-level `confirm`
/// token already is the person's confirmation, so no second question is asked here.
pub struct SystemWriter;

impl CardWriter for SystemWriter {
    fn write(&self, request: &cardapply::ApplyRequest) -> Result<ApplyReport, GateError> {
        if let Some(parent) = request.undo_out.as_deref().and_then(Path::parent) {
            std::fs::create_dir_all(parent).map_err(|e| {
                GateError::new(
                    platform::GateCode::UndoPath,
                    format!("cannot create the undo folder {}: {e}", parent.display()),
                )
            })?;
        }
        let forced = std::env::var("SWITCH_SD_MGR_ELEVATE").ok();
        cardapply::delta_apply(request, &mut |_| true, forced.as_deref())
    }
}

#[derive(Debug, Serialize)]
pub struct ApplyResult {
    pub applied: bool,
    pub undo_file: Option<String>,
    pub output: String,
}

/// A refused or failed card write as the three-part plain error: what happened, what is still safe
/// and what to do, specific to the gate that stopped it.
pub fn gate_error(error: GateError, undo_file: Option<&Path>) -> ApiError {
    use platform::GateCode as G;
    let setup = helper_status().setup_command;
    let (code, hint, safe): (ErrorCode, String, Option<String>) = match error.code {
        G::NeedsAdministrator => (
            ErrorCode::HelperMissing,
            if setup.is_empty() {
                "approve the administrator prompt when it appears, or run the command from an administrator shell"
                    .to_string()
            } else {
                format!(
                    "run once: {setup}  (then changes are written without a prompt), or approve the administrator prompt when it appears"
                )
            },
            Some("Nothing was written to the card.".to_string()),
        ),
        G::HelperOutdated => (
            ErrorCode::HelperMissing,
            if setup.is_empty() {
                "install the card helper again from this program (helper-install, run once)".to_string()
            } else {
                format!("run once: {setup}  (it replaces the installed card helper with this program's own copy)")
            },
            Some("Nothing was written to the card, and the old helper was not asked to do anything.".to_string()),
        ),
        G::Cancelled => (ErrorCode::Cancelled, "run it again when you are ready".to_string(), None),
        G::DeltaHasNoLabel | G::DeltaTargetsMainCard | G::HoldsMainCard => (
            ErrorCode::Refused,
            "this app never writes the main card: use the test card the change was built for".to_string(),
            None,
        ),
        G::NoSuchCard | G::LabelNotOnDisk => (
            ErrorCode::NotFound,
            "plug in the same card the change was built for (by its card reader, not an internal slot) and try again"
                .to_string(),
            None,
        ),
        G::NotUsb => (
            ErrorCode::Refused,
            "plug the card in with a USB card reader and try again".to_string(),
            None,
        ),
        G::Mounted => (
            ErrorCode::Refused,
            "eject or unmount the card (all its drives), then try again".to_string(),
            None,
        ),
        G::NoEmummcPartition => (
            ErrorCode::Refused,
            "a card with an emuMMC partition is needed: this card has none (or more than one)".to_string(),
            None,
        ),
        G::SizeMismatch | G::SignatureMismatch | G::FirstSectorMismatch | G::PartitionTableMismatch => (
            ErrorCode::Refused,
            "this is not the same card (or it was repartitioned) since the change was built: build the change again for this card"
                .to_string(),
            None,
        ),
        G::CardChanged | G::PartialApply => (
            ErrorCode::Refused,
            "the card was used or changed since the change was built: build it again".to_string(),
            None,
        ),
        G::DeltaDamaged | G::OutsideWindow => (
            ErrorCode::Refused,
            "the change file is damaged: build it again".to_string(),
            None,
        ),
        G::UndoPath => (
            ErrorCode::Refused,
            "choose a new undo file name (an existing one is never overwritten)".to_string(),
            None,
        ),
        G::VerifyFailed => (
            ErrorCode::Io,
            match undo_file {
                Some(undo) => format!(
                    "put the card back with the undo file: switch-sd-mgr delta-undo \"{}\"",
                    undo.display()
                ),
                None => "put the card back with the undo file the writer saved first".to_string(),
            },
            Some(
                "An undo file was saved before the first byte was written, so the card can be put back exactly."
                    .to_string(),
            ),
        ),
        G::NotMounted => (
            ErrorCode::Refused,
            "open the card in your file manager so it is mounted (its emuMMC is kept as files on it), then try again".to_string(),
            Some("Nothing was written to the card.".to_string()),
        ),
        G::LayoutMismatch => (
            ErrorCode::Refused,
            "the emuMMC files on the card are not the ones this change was built for: build the change again for this card".to_string(),
            Some("Nothing was written to the card.".to_string()),
        ),
        G::NotBlockDevice => (
            ErrorCode::Refused,
            "the chosen target is not a card (a block device): pick the card by its label".to_string(),
            None,
        ),
        G::Io => (
            ErrorCode::Io,
            "check the card and the reader (unplug and plug in again), then try again; the card health check shows where things stand"
                .to_string(),
            None,
        ),
    };
    let mut api = ApiError::new(code, error.message).hint(hint);
    if let Some(safe) = safe {
        api = api.safe(safe);
    }
    api
}

pub fn apply_delta(
    path: &Path,
    confirm: &str,
    undo_out: Option<&Path>,
    progress: &dyn Progress,
) -> ApiResult<ApplyResult> {
    apply_delta_with(path, confirm, undo_out, progress, &SystemWriter, true)
}

fn looks_like_permission_problem(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    m.contains("permission denied") || m.contains("access is denied") || m.contains("not permitted")
}

/// `check_card` is false only in tests, which have no card to read.
pub fn apply_delta_with(
    path: &Path,
    confirm: &str,
    undo_out: Option<&Path>,
    progress: &dyn Progress,
    writer: &dyn CardWriter,
    check_card: bool,
) -> ApiResult<ApplyResult> {
    if !cfg!(any(target_os = "linux", windows, target_os = "macos")) {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "writing a card is supported on Linux, Windows and macOS only",
        )
        .hint("the delta file is complete: apply it on a computer that supports card writing"));
    }
    let _guard = OperationGuard::acquire("apply_delta")?;
    let info = delta_info(path)?;
    check_confirm(&info.delta_id, confirm, "delta")?;
    let label = info.label.clone().ok_or_else(|| {
        ApiError::refused("the delta does not name a card label (it was built for an image file)")
    })?;
    if guard::refuses_label(&label, MAIN_CARD_LABEL) {
        return Err(ApiError::refused("the delta targets the main card's label"));
    }
    // An undo file of a change whose finish step already ran (a finished move, or a finished removal
    // from the memory card) is refused here with a plain reason.
    undo_gate(path, &finish_journal_path())?;
    if check_card {
        stage(
            progress,
            "apply_delta",
            "verify",
            "checking that the card still matches the delta",
        )?;
        // A read-only look. Where the card cannot be read without rights (no udev read rule, Windows),
        // the elevated step makes the same check itself, so a permission problem here is not an error.
        match delta_verify(
            path,
            &TargetSpec {
                image: format!("card:{label}"),
                ..Default::default()
            },
        ) {
            Ok(verify) => {
                if verify.already_applied {
                    return Ok(ApplyResult {
                        applied: false,
                        undo_file: None,
                        output: "the card already holds this delta's new bytes".into(),
                    });
                }
                if !verify.ready_to_apply {
                    return Err(ApiError::refused(
                        "the card no longer matches the delta (it was used or changed since the delta was built): build it again",
                    ));
                }
            }
            Err(error) if looks_like_permission_problem(&error.message) => {}
            Err(error) => return Err(error),
        }
    }
    let undo = match undo_out {
        Some(undo) => undo.to_path_buf(),
        None => cardapply::default_undo_path(path).ok_or_else(|| {
            ApiError::invalid(
                "there is no home folder to save the undo file in: pass an undo file path",
            )
        })?,
    };
    stage(
        progress,
        "apply_delta",
        "write",
        "writing the delta to the card",
    )?;
    let request = cardapply::request(path, &label, Some(undo.clone()), false);
    let report = writer
        .write(&request)
        .map_err(|e| gate_error(e, Some(&undo)))?;
    let output = match report.status {
        ApplyStatus::Applied => format!(
            "VERIFIED: {} range(s), {} bytes written and read back.\nUndo file: {}",
            report.ranges,
            report.bytes,
            report.undo_file.as_deref().unwrap_or("-")
        ),
        ApplyStatus::AlreadyApplied => {
            "Already applied: every range holds the new bytes. Nothing to do.".to_string()
        }
        ApplyStatus::DryRun => "Dry run: nothing was written.".to_string(),
    };
    Ok(ApplyResult {
        applied: report.status == ApplyStatus::Applied && report.verified,
        undo_file: report.undo_file.clone(),
        output,
    })
}

// ---------------------------------------------------------------------------------------------
// Export

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportOptions {
    /// `all` (default), or a comma list of `base`, `update`, `dlc`, `dlc:ID`.
    #[serde(default)]
    pub records: Option<String>,
    #[serde(default)]
    pub combine: bool,
    #[serde(default)]
    pub allow_hash_mismatch: bool,
}

#[derive(Debug, Serialize)]
pub struct ExportedPackage {
    pub path: String,
    pub bytes: u64,
    pub hash_mismatches: Vec<String>,
}

pub fn export_nsp(
    target: &Target,
    app: &str,
    out_dir: &Path,
    options: &ExportOptions,
    progress: &dyn Progress,
) -> ApiResult<Vec<ExportedPackage>> {
    let _guard = OperationGuard::acquire("export_nsp")?;
    export_nsp_inner(target, app, out_dir, options, progress)
}

/// The export without the operation lock, for operations that hold it themselves (an uninstall that
/// exports first).
fn export_nsp_inner(
    target: &Target,
    app: &str,
    out_dir: &Path,
    options: &ExportOptions,
    progress: &dyn Progress,
) -> ApiResult<Vec<ExportedPackage>> {
    let wanted = parse_title_id(app)?;
    let keys = target.keys()?;
    let selection = nspwrite::Selection::parse(options.records.as_deref().unwrap_or("all"))?;
    stage(
        progress,
        "export_nsp",
        "read",
        "reading the installed titles",
    )?;
    let mut raw = titles::load_from_system(target.source()?, target.base_offset, &keys)?;
    let mut sd_files = None;
    if let Some(sd_root) = &target.sd_root
        && let Ok((seed, _)) = sdx::read_seed_from_nand(target.source()?, target.base_offset, &keys)
    {
        if let Ok(db) = titles::read_sd_content_db(sd_root, &keys, &seed) {
            raw.ncm_sd_db = db;
        }
        if let (Ok(nintendo), Ok(sd_keys)) = (
            sdx::nintendo_dir(sd_root),
            sdx::derive_sd_keys(&keys, &seed),
        ) {
            sd_files = Some(nspwrite::SdFiles::new(nintendo, sd_keys));
        }
    }
    let inventory = titles::inventory(&raw)?;
    let certs = nspwrite::load_certificates(target.source()?, target.base_offset, &keys)?;
    let packages = nspwrite::plan(
        &raw,
        &inventory,
        wanted,
        &selection,
        &certs,
        options.combine,
    )?;
    if out_dir.exists() {
        return Err(ApiError::refused(format!(
            "{} already exists",
            out_dir.display()
        )));
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(out_dir)?;
    let mut written = Vec::new();
    for package in &packages {
        stage(progress, "export_nsp", "package", &package.file_name)?;
        let result = nand::with_partition_files(
            target.source()?,
            target.base_offset,
            &keys,
            "USER",
            |files| {
                let mixed = nspwrite::MixedFiles {
                    nand: files,
                    sd: sd_files.as_ref(),
                };
                nspwrite::write_package(
                    out_dir,
                    package,
                    &mixed,
                    options.allow_hash_mismatch,
                    &mut |line| {
                        progress.report(&ProgressEvent {
                            operation: "export_nsp".into(),
                            stage: "write".into(),
                            message: line.to_string(),
                            done: None,
                            total: None,
                            ..Default::default()
                        })
                    },
                )
            },
        )
        .context("exporting a package")?;
        written.push(ExportedPackage {
            path: result.path.display().to_string(),
            bytes: result.bytes,
            hash_mismatches: result.hash_mismatches,
        });
    }
    Ok(written)
}

// ---------------------------------------------------------------------------------------------
// Library: multi-source scan and the plan against an emuMMC

pub fn library_available() -> bool {
    true
}

pub fn library_config(path: Option<&Path>) -> ApiResult<library::LibraryConfig> {
    let path = path
        .map(Path::to_path_buf)
        .unwrap_or_else(library_config_path);
    if !path.exists() {
        return Ok(library::LibraryConfig::default());
    }
    library::LibraryConfig::load(&path).map_err(ApiError::from)
}

pub fn library_save_config(config: &library::LibraryConfig, path: Option<&Path>) -> ApiResult<()> {
    config.validate()?;
    let path = path
        .map(Path::to_path_buf)
        .unwrap_or_else(library_config_path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    config.save(&path).map_err(ApiError::from)?;
    prune_library_index(config);
    Ok(())
}

/// A folder taken off the list takes its games out of the saved index too (the files themselves are never touched), so no
/// plan or list still offers them. Best effort: the index is only rewritten when something changed.
fn prune_library_index(config: &library::LibraryConfig) {
    let path = library_index_path();
    let Ok(mut index) = library::LibraryIndex::load(&path) else {
        return;
    };
    let before = index.packages.len();
    let labels: BTreeSet<&str> = config.sources.iter().map(|s| s.label.as_str()).collect();
    index
        .packages
        .retain(|_, p| labels.contains(p.source.as_str()));
    let kept: BTreeSet<String> = index.packages.keys().cloned().collect();
    index.controls.retain(|path, _| kept.contains(path));
    let marks = index.folder_marks.len();
    index
        .folder_marks
        .retain(|label, _| labels.contains(label.as_str()));
    if index.packages.len() != before || index.folder_marks.len() != marks {
        let _ = index.save(&path);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryScanRequest {
    /// Read every package again instead of reusing unchanged ones.
    #[serde(default)]
    pub rescan: bool,
    /// Stop after this many packages (quick look).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Look through only the games folder with this label (as `library_folders` lists it); the other folders are not walked and
    /// keep what the saved index holds for them. Leave it out (or null) to look through every folder that is switched on.
    #[serde(default)]
    pub folder: Option<String>,
}

/// Scans the configured sources into the cached index (headers only; unchanged packages are reused). With `request.folder` only
/// that games folder is looked through; a folder that is not in the list, is not for games, is paused or does not answer is
/// refused in three parts before anything is read.
pub fn library_scan(
    config: &library::LibraryConfig,
    keys_path: &Path,
    request: &LibraryScanRequest,
    progress: &dyn Progress,
) -> ApiResult<library::ScanReport> {
    if let Some(label) = request.folder.as_deref() {
        let source = libraryfolders::find_games_source(config, label)?;
        if !source.enabled {
            return Err(ApiError::new(
                ErrorCode::Refused,
                format!(
                    "The folder \u{201c}{label}\u{201d} is paused, so it was not looked through."
                ),
            )
            .safe("Nothing was changed. The games it held before are still in the saved list.")
            .hint("Use the folder again first, then look through it."));
        }
        let answers = libraryfolders::probe_sources(&[source]);
        if !answers.get(label).is_some_and(|probe| probe.reachable) {
            return Err(ApiError::new(
                ErrorCode::Io,
                format!(
                    "The folder \u{201c}{label}\u{201d} can't be reached right now, so it was not looked through."
                ),
            )
            .safe("Nothing was changed. What was saved about it is still shown.")
            .hint("Check that the drive is plugged in or the network share is connected, then try again."));
        }
    }
    let _guard = OperationGuard::acquire("library_scan")?;
    let keys = nand::Keys::load(keys_path)?;
    let index_path = library_index_path();
    if let Some(dir) = index_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let cancel = AtomicBool::new(false);
    let icons = titleinfo::IconCache::new(default_icon_dir());
    let report_progress = |p: &library::ScanProgress| {
        // `found` counts are absolute; `discovered` holds what was found since the previous event. The message is a short
        // friendly name (never a path); the stage is `library:<phase>` so a screen listens only to its own scan.
        let found = BTreeMap::from([
            ("games".to_string(), p.found.games as u64),
            ("updates".to_string(), p.found.updates as u64),
            ("extras".to_string(), p.found.extras as u64),
            ("damaged".to_string(), p.found.damaged as u64),
        ]);
        progress.report(&ProgressEvent {
            operation: "library_scan".into(),
            stage: format!("library:{:?}", p.phase).to_lowercase(),
            message: p.name.clone().unwrap_or_default(),
            done: Some(p.done as u64),
            total: (p.total > 0).then_some(p.total as u64),
            found: Some(found),
            discovered: p
                .discovered
                .iter()
                .map(|d| Discovery {
                    id: d.id.clone(),
                    label: d.label.clone(),
                    kind: Some(d.kind.to_string()),
                    result: None,
                    data: None,
                })
                .collect(),
        });
        if progress.is_cancelled() {
            cancel.store(true, Ordering::SeqCst);
        }
    };
    let (_, report) = library::scan_with(
        config,
        &index_path,
        &keys,
        &library::ScanOptions {
            rescan: request.rescan,
            limit: request.limit,
            flush_every: 25,
            only_source: request.folder.clone(),
        },
        &library::ScanControl {
            cancel: Some(&cancel),
            progress: Some(&report_progress),
        },
        Some(&library::NameReading {
            icons: Some(&icons),
        }),
    )?;
    Ok(report)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryPlanRequest {
    /// Only these applications (16 hex digits each); empty means all.
    #[serde(default)]
    pub only: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Application id -> update version to pin to instead of the newest.
    #[serde(default)]
    pub pin: BTreeMap<String, u32>,
    /// Include DLC the library has that is not installed.
    #[serde(default)]
    pub include_dlc: bool,
    /// Include base games the library has that are not installed.
    #[serde(default)]
    pub include_installs: bool,
    #[serde(default)]
    pub no_updates: bool,
    /// `nand`, `sd` or `auto` (default).
    #[serde(default)]
    pub storage: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LibraryPlanView {
    pub plan: library::LibraryPlan,
    pub plan_hash: String,
    /// Firmware version of the emuMMC (for example "23.5.0"), when it could be read.
    pub firmware: Option<String>,
    pub installed_applications: usize,
    pub library_applications: usize,
}

/// What the library offers an emuMMC: installs, updates and DLC, ordered into an install queue.
/// Read-only; the queue's packages go to `install_plan` / `install_build` one by one. Compressed
/// packages (NSZ, XCZ) are planned like plain ones: the installer streams them.
pub fn library_plan(
    target: &Target,
    config: &library::LibraryConfig,
    request: &LibraryPlanRequest,
    progress: &dyn Progress,
) -> ApiResult<LibraryPlanView> {
    target.require_can_change()?;
    stage(
        progress,
        "library_plan",
        "plan",
        "planning against the cached library index",
    )?;
    let keys = target.keys()?;
    let index = library::LibraryIndex::load(&library_index_path())?;
    let view = library_plan_with(
        &LibraryPlanInputs {
            image: &target.image,
            base_offset: target.base_offset,
            label: target.label.as_deref(),
            keys: &keys,
            sd_root: target.sd_root.as_deref(),
            deep: true,
        },
        &index,
        config,
        request,
    )?;
    // What the comparison found, for the "checking for newer versions" scene: games with an update ready, games the library
    // has that the card lacks, and the rest (up to date).
    let installed = view.installed_applications as u64;
    let updates = view.plan.totals.updates as u64;
    progress.report(&ProgressEvent {
        operation: "library_plan".into(),
        stage: "plan".into(),
        message: "compared the games on the card with your library".into(),
        done: Some(installed),
        total: Some(installed),
        found: Some(BTreeMap::from([
            ("updates".to_string(), updates),
            ("missing".to_string(), view.plan.totals.installs as u64),
            ("upToDate".to_string(), installed.saturating_sub(updates)),
        ])),
        ..Default::default()
    });
    Ok(view)
}

/// What `library_plan_with` needs to read the emuMMC.
pub struct LibraryPlanInputs<'a> {
    pub image: &'a Path,
    pub base_offset: u64,
    pub label: Option<&'a str>,
    pub keys: &'a nand::Keys,
    pub sd_root: Option<&'a Path>,
    /// Read the packages' NCA headers to catch missing keys and ticketless content.
    pub deep: bool,
}

/// The planning itself, shared by `library_plan` and the command line (one code path: the same
/// inventory, the same free-space numbers for both storages, the same policy).
pub fn library_plan_with(
    inputs: &LibraryPlanInputs<'_>,
    index: &library::LibraryIndex,
    config: &library::LibraryConfig,
    request: &LibraryPlanRequest,
) -> ApiResult<LibraryPlanView> {
    if index.packages.is_empty() {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "the library index is empty: scan the library first",
        ));
    }
    let keys = inputs.keys;
    let view = library::aggregate(index, &library::priorities(config));
    let image = inst::Image::file(inputs.image, inputs.base_offset, keys);
    let inventory = match inputs.sd_root {
        Some(sd_root) => match sdi::SdTarget::for_image(sd_root, &image) {
            Ok(sd) => sdi::inventory_with_sd(&image, &sd)?,
            Err(_) => image.inventory()?,
        },
        None => image.inventory()?,
    };
    let ids = |list: &[String]| -> ApiResult<std::collections::BTreeSet<u64>> {
        list.iter().map(|s| parse_title_id(s)).collect()
    };
    let policy = library::PlanPolicy {
        only: ids(&request.only)?,
        exclude: ids(&request.exclude)?,
        pin: request
            .pin
            .iter()
            .map(|(k, v)| parse_title_id(k).map(|id| (id, *v)))
            .collect::<ApiResult<_>>()?,
        include_dlc: request.include_dlc,
        include_installs: request.include_installs,
        no_updates: request.no_updates,
        storage: match request.storage.as_deref() {
            Some("nand") => library::StoragePolicy::Nand,
            Some("sd") => library::StoragePolicy::Sd,
            Some("auto") | None => library::StoragePolicy::Auto,
            Some(other) => {
                return Err(ApiError::invalid(format!(
                    "storage must be nand, sd or auto, not {other}"
                )));
            }
        },
        deep: inputs.deep,
        // The installer accepts NSZ and XCZ everywhere, so the plan must too.
        compressed_supported: true,
    };
    let firmware = image.firmware();
    let env = library::PlanEnvironment {
        installed: &inventory,
        firmware,
        free_nand: image.user_free_bytes().ok(),
        free_sd: inputs.sd_root.and_then(|root| {
            use super::preflight::{SystemProbe, VolumeProbe};
            SystemProbe.probe(root).free_bytes
        }),
        free_ticket_slots: Some(
            super::titleops::ES_SLOTS.saturating_sub(inventory.ticket_count + 1),
        ),
        keys: Some(keys),
    };
    let plan = library::plan(&view, index, &env, &policy);
    let parts = vec![serde_json::json!({
        "queue": plan.queue.iter().map(|q| serde_json::json!([q.application_id, q.package.path, q.storage, q.title_ids])).collect::<Vec<_>>(),
        "bytes": [plan.totals.nand_bytes, plan.totals.sd_bytes],
    })];
    let hash = plan_hash("library", inputs.label, &parts);
    Ok(LibraryPlanView {
        plan,
        plan_hash: hash,
        firmware: firmware.map(installplan::unpack_firmware),
        installed_applications: inventory.apps.iter().filter(|a| !a.is_archived()).count(),
        library_applications: view.apps.len(),
    })
}

// ---------------------------------------------------------------------------------------------
// Library: the folders, the game list, one game, and choosing what to add (core/gamelibrary.rs)

/// The library's folders with what the saved index holds for each (so the counts are right before any scan has run in this
/// session) and whether each answered just now.
#[derive(Debug, Serialize)]
pub struct LibraryFoldersView {
    pub folders: Vec<gamelibrary::FolderStatus>,
    /// Packages in the saved index, and when it was last brought up to date (unix seconds; null when there is no index).
    pub packages: usize,
    pub last_scan: Option<i64>,
}

type IndexSlot = Mutex<
    Option<(
        PathBuf,
        (std::time::SystemTime, u64),
        std::sync::Arc<library::LibraryIndex>,
    )>,
>;
static LIBRARY_INDEX: IndexSlot = Mutex::new(None);

/// The saved index, kept in memory until the file changes (a scan saves it through an atomic replace, so its size or time moves).
/// The folder screens ask for it often: a folder of thousands of files must not be parsed again for every page.
fn cached_index() -> ApiResult<std::sync::Arc<library::LibraryIndex>> {
    let path = library_index_path();
    let stamp = std::fs::metadata(&path)
        .ok()
        .map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
    if let Some(stamp) = stamp
        && let Ok(slot) = LIBRARY_INDEX.lock()
        && let Some((p, s, index)) = slot.as_ref()
        && *p == path
        && *s == stamp
    {
        return Ok(index.clone());
    }
    let index = std::sync::Arc::new(library::LibraryIndex::load(&path)?);
    if let Some(stamp) = stamp
        && let Ok(mut slot) = LIBRARY_INDEX.lock()
    {
        *slot = Some((path, stamp, index.clone()));
    }
    Ok(index)
}

/// Read-only: every library folder with its purpose, state in words (`ready`, `not_scanned`, `paused`, `unreachable`), the last
/// time it was looked through, the counts the saved index holds for it (files, games, updates, extras, damaged), what its files add
/// up to, the free space of its drive and `changed` (whether it looks different from when it was last looked through).
pub fn library_folders(config: &library::LibraryConfig) -> ApiResult<LibraryFoldersView> {
    let index = cached_index()?;
    let asked: Vec<&library::LibrarySource> =
        config.sources.iter().filter(|s| s.scans_games()).collect();
    let answers = libraryfolders::probe_sources(&asked);
    let folders = gamelibrary::folders_with(config, &index, &|source| {
        answers.get(&source.label).cloned().unwrap_or_default()
    });
    Ok(LibraryFoldersView {
        folders,
        packages: index.packages.len(),
        last_scan: (!index.packages.is_empty() && index.updated_at > 0).then_some(index.updated_at),
    })
}

/// What `library_folder_contents` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryFolderContentsRequest {
    /// The folder's label, as `library_folders` lists it.
    pub folder: String,
    /// `all` (default), `games`, `updates`, `extras` or `unrecognised`.
    #[serde(default)]
    pub filter: Option<String>,
    /// Words to find (every word must match) in the game's name, its ids, the file name and where the file lives.
    #[serde(default)]
    pub query: String,
    /// `name` (default), `size` or `version`: how the games are ordered (a game's rows always stay together).
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub offset: usize,
    /// Rows to send (0: 1,000; at most 20,000).
    #[serde(default)]
    pub limit: usize,
}

/// What is inside one games folder as the app understands it, from the SAVED index: no scan, no package read, no hashing. One row
/// per game, update or extra a file holds (named by its content, never its file name), one per file the scan could not identify
/// with a reason, grouped by game, filtered, searched, sorted and paged, with the folder's state, counts and total size. A folder
/// that does not answer right now still lists what was saved, and its state says so. Read-only.
pub fn library_folder_contents(
    config: &library::LibraryConfig,
    request: &LibraryFolderContentsRequest,
) -> ApiResult<libraryfolders::ContentsView> {
    let source = libraryfolders::find_games_source(config, &request.folder)?;
    let query = libraryfolders::ContentQuery {
        filter: libraryfolders::ContentFilter::parse(request.filter.as_deref())
            .map_err(ApiError::invalid)?,
        query: request.query.clone(),
        sort: libraryfolders::ContentSort::parse(request.sort.as_deref())
            .map_err(ApiError::invalid)?,
        offset: request.offset,
        limit: request.limit,
    };
    let index = cached_index()?;
    let answers = libraryfolders::probe_sources(&[source]);
    let one = library::LibraryConfig {
        version: config.version,
        sources: vec![source.clone()],
    };
    let status = gamelibrary::folders_with(&one, &index, &|s| {
        answers.get(&s.label).cloned().unwrap_or_default()
    })
    .remove(0);
    let (names, _) = name_book();
    Ok(libraryfolders::contents(
        source, status, &index, &names, &query,
    ))
}

/// Opens one of the library's folders in the computer's file manager. The folder is found by its label in the saved list (a path is
/// never taken from the caller), must answer within three seconds, and is started as one argument of `explorer`, `open` or
/// `xdg-open`. Changes no file.
pub fn library_folder_open(
    config: &library::LibraryConfig,
    folder: &str,
) -> ApiResult<libraryfolders::OpenedFolder> {
    library_folder_open_with(config, folder, &libraryfolders::open_in_file_manager)
}

/// `library_folder_open` with the program that opens the folder given (the tests record the path instead of starting a window).
pub fn library_folder_open_with(
    config: &library::LibraryConfig,
    folder: &str,
    opener: &dyn Fn(&Path) -> std::io::Result<()>,
) -> ApiResult<libraryfolders::OpenedFolder> {
    libraryfolders::open_registered(
        config,
        folder,
        &|source| {
            libraryfolders::probe_sources(&[source])
                .get(&source.label)
                .is_some_and(|probe| probe.reachable)
        },
        opener,
    )
}

/// What `library_folder_rename` did.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LibraryFolderRenamed {
    pub renamed: bool,
    pub from: String,
    pub label: String,
}

/// Gives a folder a new name in the app: the saved list, the saved index and the folder's look-through mark follow, so its games
/// stay listed. The folder on the computer is not touched. Refused while a scan is running, for a name that is empty, too long or
/// already another folder's (letter case aside).
pub fn library_folder_rename(
    config_path: Option<&Path>,
    folder: &str,
    new_label: &str,
) -> ApiResult<LibraryFolderRenamed> {
    let _guard = OperationGuard::acquire("library_folder_rename")?;
    let config_path = config_path
        .map(Path::to_path_buf)
        .unwrap_or_else(library_config_path);
    let mut config = library_config(Some(&config_path))?;
    libraryfolders::find_source(&config, folder)?;
    let index_path = library_index_path();
    let mut index = library::LibraryIndex::load(&index_path)?;
    let kept = libraryfolders::rename_source(&mut config, &mut index, folder, new_label).map_err(
        |problem| {
            use libraryfolders::RenameError;
            let (what, hint) = match problem {
                RenameError::Unknown => (
                    format!("\u{201c}{folder}\u{201d} is not one of your library folders."),
                    "Choose one of the folders in your list.".to_string(),
                ),
                RenameError::Empty => (
                    "A folder's name can't be empty.".to_string(),
                    "Type a short name, for example \u{201c}Games on my server\u{201d}."
                        .to_string(),
                ),
                RenameError::TooLong => (
                    "That name is too long (64 letters at most).".to_string(),
                    "Use a shorter name.".to_string(),
                ),
                RenameError::BadCharacter => (
                    "A folder's name can only hold letters, numbers, spaces and marks.".to_string(),
                    "Take out the line break or the odd character.".to_string(),
                ),
                RenameError::Taken(other) => (
                    format!("Another folder is already called \u{201c}{other}\u{201d}."),
                    "Choose a name that none of your folders has.".to_string(),
                ),
            };
            ApiError::invalid(what)
                .safe("Nothing was changed. The folder keeps its name and its games.")
                .hint(hint)
        },
    )?;
    if kept != folder {
        // The index first: a list that names a folder the index does not know only costs a look-through, while the other way
        // round would hide the folder's games until the next one.
        index.save(&index_path)?;
        config.save(&config_path).map_err(ApiError::from)?;
    }
    Ok(LibraryFolderRenamed {
        renamed: kept != folder,
        from: folder.to_string(),
        label: kept,
    })
}

type ModelSlot = Mutex<
    Option<(
        PathBuf,
        (std::time::SystemTime, u64),
        String,
        std::sync::Arc<gamelibrary::Library>,
    )>,
>;
static LIBRARY_MODEL: ModelSlot = Mutex::new(None);

/// The library as games, built from the saved index and kept in memory until the index file or the folder list changes (so
/// typing in a search box never reads or groups the index again).
fn library_model(
    config: &library::LibraryConfig,
) -> ApiResult<std::sync::Arc<gamelibrary::Library>> {
    let path = library_index_path();
    let stamp = std::fs::metadata(&path)
        .ok()
        .map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
    let key = serde_json::to_string(config).unwrap_or_default();
    if let Some(stamp) = stamp
        && let Ok(slot) = LIBRARY_MODEL.lock()
        && let Some((p, s, k, model)) = slot.as_ref()
        && *p == path
        && *s == stamp
        && *k == key
    {
        return Ok(model.clone());
    }
    let index = library::LibraryIndex::load(&path)?;
    let model = std::sync::Arc::new(gamelibrary::build(&index, config));
    if let Some(stamp) = stamp
        && let Ok(mut slot) = LIBRARY_MODEL.lock()
    {
        *slot = Some((path, stamp, key, model.clone()));
    }
    Ok(model)
}

type CardSlot = Mutex<
    Option<(
        String,
        std::time::Instant,
        std::sync::Arc<BTreeMap<String, gamelibrary::CardApp>>,
    )>,
>;
static LIBRARY_CARD: CardSlot = Mutex::new(None);
const LIBRARY_CARD_SECONDS: u64 = 30;

/// What a card holds of each game, read through the same inventory the planner uses and kept for 30 seconds (or until `fresh`).
fn library_card_apps(
    target: &Target,
    fresh: bool,
) -> ApiResult<std::sync::Arc<BTreeMap<String, gamelibrary::CardApp>>> {
    let key = format!(
        "{}|{}|{:?}",
        target.image.display(),
        target.base_offset,
        target.sd_root
    );
    if !fresh
        && let Ok(slot) = LIBRARY_CARD.lock()
        && let Some((k, at, apps)) = slot.as_ref()
        && *k == key
        && at.elapsed().as_secs() < LIBRARY_CARD_SECONDS
    {
        return Ok(apps.clone());
    }
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let inventory = match target.sd_root.as_deref() {
        Some(sd_root) => match sdi::SdTarget::for_image(sd_root, &image) {
            Ok(sd) => sdi::inventory_with_sd(&image, &sd)?,
            Err(_) => image.inventory()?,
        },
        None => image.inventory()?,
    };
    let apps = std::sync::Arc::new(gamelibrary::card_apps(&inventory));
    if let Ok(mut slot) = LIBRARY_CARD.lock() {
        *slot = Some((key, std::time::Instant::now(), apps.clone()));
    }
    Ok(apps)
}

fn card_label(target: &Target) -> String {
    target
        .label
        .clone()
        .unwrap_or_else(|| target.image.display().to_string())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryListRequest {
    /// Words to find in the name, maker, folder and ids (every word must match).
    #[serde(default)]
    pub query: String,
    /// Any of: complete, missing_update, missing_extras, damaged, duplicate, no_base, on_card, not_on_card, new_to_card,
    /// update_ready, extras_ready, ready, cant_add. A game matching any chosen filter is listed. The card ones need a card.
    #[serde(default)]
    pub filters: Vec<String>,
    /// Only games with a file in this folder (its label).
    #[serde(default)]
    pub folder: Option<String>,
    /// `name` (default), `newest` or `size`.
    #[serde(default)]
    pub sort: Option<String>,
    /// `none` (default), `letter`, `folder` or `status`: rows come ordered by group, each row says its group.
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub offset: usize,
    /// Rows to send (0: up to 5,000).
    #[serde(default)]
    pub limit: usize,
    /// Ignored since 2026-12-02: the Game names list is always used when this computer has it. Kept so older callers keep working.
    #[serde(default)]
    pub online_names: bool,
    /// Read the card again instead of using what was read in the last 30 seconds.
    #[serde(default)]
    pub fresh_card: bool,
}

/// One page of light rows: one per game, grouped, filtered and sorted by the engine. With a card, each row also says how the
/// card compares (new, update ready, extras to add, newer on the card than in the library). Read-only.
pub fn library_list(
    config: &library::LibraryConfig,
    request: &LibraryListRequest,
    target: Option<&Target>,
) -> ApiResult<gamelibrary::ListView> {
    for filter in &request.filters {
        if !gamelibrary::is_filter(filter) {
            return Err(ApiError::invalid(format!(
                "filter {filter:?} is not one of {}",
                gamelibrary::FILTERS.join(", ")
            )));
        }
    }
    let query = gamelibrary::ListQuery {
        query: request.query.clone(),
        filters: request.filters.clone(),
        folder: request.folder.clone(),
        sort: gamelibrary::SortBy::parse(request.sort.as_deref()).map_err(ApiError::invalid)?,
        group: gamelibrary::GroupBy::parse(request.group.as_deref()).map_err(ApiError::invalid)?,
        offset: request.offset,
        limit: request.limit,
    };
    let model = library_model(config)?;
    let (names, _) = name_book();
    let apps = target
        .map(|t| library_card_apps(t, request.fresh_card))
        .transpose()?;
    let card = match (target, apps.as_deref()) {
        (Some(t), Some(apps)) => Some(gamelibrary::CardView {
            label: card_label(t),
            apps,
        }),
        _ => None,
    };
    Ok(gamelibrary::list(&model, &names, card.as_ref(), &query))
}

/// One game, part by part: the game, its update and every extra as its own row (number, id, version, size, name or stand-in),
/// every file with its folder, and with a card what the card holds. Read-only.
pub fn library_game(
    config: &library::LibraryConfig,
    application_id: &str,
    _online_names: bool,
    target: Option<&Target>,
) -> ApiResult<gamelibrary::GameDetail> {
    let model = library_model(config)?;
    let (names, _) = name_book();
    let apps = target.map(|t| library_card_apps(t, false)).transpose()?;
    let card = match (target, apps.as_deref()) {
        (Some(t), Some(apps)) => Some(gamelibrary::CardView {
            label: card_label(t),
            apps,
        }),
        _ => None,
    };
    gamelibrary::detail(&model, application_id, &names, card.as_ref()).ok_or_else(|| {
        ApiError::new(
            ErrorCode::NotFound,
            format!("the library has no game {application_id}"),
        )
        .hint("scan the library, or check the id")
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibrarySelectRequest {
    /// The games to add. `title_ids` empty means the sensible default (what the card lacks or has older); otherwise only
    /// those parts (the game, its update, chosen extras).
    pub items: Vec<gamelibrary::SelectItem>,
    /// Ignored since 2026-12-02 (see `LibraryListRequest::online_names`).
    #[serde(default)]
    pub online_names: bool,
}

/// Turns "add these games or parts" into the packages the installer takes (`install_plan`'s `packages`), with the storage a
/// game already on the card uses, sizes, and a plain refusal per game that cannot be added. Read-only.
pub fn library_select(
    config: &library::LibraryConfig,
    request: &LibrarySelectRequest,
    target: Option<&Target>,
) -> ApiResult<gamelibrary::Selection> {
    if request.items.is_empty() {
        return Err(ApiError::invalid("choose at least one game"));
    }
    let model = library_model(config)?;
    let (names, _) = name_book();
    let apps = target.map(|t| library_card_apps(t, false)).transpose()?;
    let card = match (target, apps.as_deref()) {
        (Some(t), Some(apps)) => Some(gamelibrary::CardView {
            label: card_label(t),
            apps,
        }),
        _ => None,
    };
    Ok(gamelibrary::select(
        &model,
        &names,
        card.as_ref(),
        &request.items,
    ))
}

// ---------------------------------------------------------------------------------------------
// Keys status, card health, firmware, undo, move (build and finish), icons

/// Whether the keys file is set up and what it can do. No key value is ever returned.
/// `workspace` is the app's workspace folder (its `keys/prod.keys` is looked at first after the
/// `SWITCH_SD_MGR_KEYS` variable), `sd_root` the mounted card, when known.
pub fn keys_status(workspace: &Path, sd_root: Option<&Path>) -> keyfile::KeyStatus {
    keyfile::status(workspace, sd_root)
}

/// Where the cards that are plugged in right now are mounted (empty when they cannot be listed).
pub fn plugged_card_mounts() -> Vec<PathBuf> {
    cards::list_cards(MAIN_CARD_LABEL)
        .map(|list| setup::mounts_of(&list))
        .unwrap_or_default()
}

/// Like [`keys_status`], also looking on every plugged-in card (`<card>/switch/prod.keys`, read in place).
pub fn keys_status_everywhere(workspace: &Path, sd_root: Option<&Path>) -> keyfile::KeyStatus {
    keyfile::status_with(workspace, sd_root, &plugged_card_mounts())
}

/// The first-run setup report: cards, keys (counts only), folders, sources and which steps are already
/// satisfied. Read-only; no key value is ever returned.
pub fn setup_status(roots: &setup::SetupRoots) -> setup::SetupStatus {
    let (cards, error) = match list_cards(MAIN_CARD_LABEL) {
        Ok(list) => (list, None),
        Err(e) => (Vec::new(), Some(e.message)),
    };
    setup::status(
        roots,
        &setup::SetupEnv::from_environment(),
        &cards,
        error.as_deref(),
    )
}

/// The setup report for a program started with no settings of its own: the layout it would use.
pub fn setup_status_for_this_program() -> setup::SetupStatus {
    setup_status(&setup::SetupRoots::from_layout(&userdata::Layout::current()))
}

/// Makes the private keys folder `<workspace>/keys` (empty, owner-only); no key is copied into it.
pub fn setup_keys_folder(workspace: &Path) -> ApiResult<setup::KeysFolder> {
    setup::ensure_keys_folder(workspace).map_err(|message| {
        ApiError::new(ErrorCode::Io, message)
            .hint("check that the folder can be written, or pick another workspace in Settings")
    })
}

// ---------------------------------------------------------------------------------------------
// Card care (read-only): every card classified, the truth about one card, the newest versions

/// Where the online answers of the care status are cached (`care-online.json` in the cache folder).
pub fn care_cache_path() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("care-online.json")
}

/// Every attached card, classified by what is on it (Switch card, empty card, card to format, card with the
/// person's own files, payload dongle, card not open on this computer). Read-only: a listing and a few small
/// header reads per card. The main card is listed and marked `writable: false` (the testing lock in `guard`).
pub fn care_cards(main_label: &str) -> ApiResult<care::CareCardsView> {
    let list = list_cards(main_label)?;
    Ok(care::care_cards(&list, &crate::core::clock::now_rfc3339()))
}

/// The error for a card that could not be chosen by name.
fn care_card_error(error: care::CareError) -> ApiError {
    match error {
        care::CareError::NoSuchCard(label) => ApiError::new(
            ErrorCode::NotFound,
            format!("No attached card is named \"{label}\"."),
        )
        .hint("list the cards with care_cards and use card:LABEL")
        .safe("Nothing was read or changed."),
        care::CareError::AmbiguousCard(label) => ApiError::refused(format!(
            "More than one attached card is named \"{label}\", so this app cannot tell which one you mean."
        ))
        .hint("unplug one of them, or rename a card, then look again")
        .safe("Nothing was read or changed."),
    }
}

/// What `care_status` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CareStatusRequest {
    /// `card:LABEL` (or just the label) of one card; empty means every attached card.
    #[serde(default)]
    pub card: Option<String>,
    /// Look again: ask the online sources. Without it the network is never used and the last answers are shown with their age.
    #[serde(default)]
    pub refresh: bool,
    /// Also read the firmware of the card's emuMMC and its firmware folder (needs the console keys).
    #[serde(default)]
    pub deep: bool,
    /// prod.keys for `deep` (found automatically when empty).
    #[serde(default)]
    pub keys: Option<String>,
    /// The firmware source as `owner/name` (the project's earlier source when empty).
    #[serde(default)]
    pub firmware_repo: Option<String>,
}

/// What `firmware_latest` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FirmwareLatestRequest {
    #[serde(default)]
    pub refresh: bool,
    #[serde(default)]
    pub firmware_repo: Option<String>,
}

fn care_progress(progress: &dyn Progress, operation: &str, stage: &str, message: &str) {
    progress.report(&ProgressEvent {
        operation: operation.to_string(),
        stage: stage.to_string(),
        message: message.to_string(),
        done: None,
        total: None,
        ..Default::default()
    });
}

/// Asks (or, without `refresh`, reads the cache for) the online facts, the catalogue and the latest release of the asked apps.
/// `step` is told after every lookup.
fn care_latest_with(
    refresh: bool,
    firmware_repo: Option<&str>,
    wants: &careonline::Wants<'_>,
    step: &mut dyn FnMut(&careonline::Step),
) -> ApiResult<careonline::Latest> {
    let repo = firmware_repo
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or(super::firmware::DEFAULT_FIRMWARE_REPO);
    let path = care_cache_path();
    let now = crate::core::clock::now();
    Ok(if refresh {
        // The catalogue is a list of a couple of megabytes: asked for compressed, with room for it to grow.
        let http = careonline::HttpSource::for_large_list(12 * 1024 * 1024).map_err(|message| {
            ApiError::new(
                ErrorCode::Io,
                format!("the online check could not start: {message}"),
            )
            .safe("Nothing was changed; the card was only read.")
        })?;
        careonline::collect_with(
            &http,
            careonline::Mode::Refresh,
            Some(&path),
            now,
            repo,
            wants,
            step,
        )
    } else {
        careonline::collect_with(
            &careonline::NoNetwork,
            careonline::Mode::CacheOnly,
            Some(&path),
            now,
            repo,
            wants,
            step,
        )
    })
}

/// The online facts for the firmware only (no catalogue, no apps).
fn care_latest(refresh: bool, firmware_repo: Option<&str>) -> ApiResult<careonline::Latest> {
    care_latest_with(
        refresh,
        firmware_repo,
        &careonline::Wants::default(),
        &mut |_| {},
    )
}

/// The starter apps (the owner's recommended list): the data folder's `sources.defaults.json`, else the compiled-in one.
fn care_starters() -> Vec<catalog::Starter> {
    let layout = userdata::Layout::current();
    userdata::starter_sources(&layout.data_root, &layout.workspace_root)
        .map(|(sources, _)| catalog::starters_from(&sources))
        .unwrap_or_default()
}

/// The words a screen shows for one online lookup.
fn lookup_label(what: &str) -> String {
    match what {
        "official" => "Newest firmware".to_string(),
        "catalogue" => "App catalogue".to_string(),
        "atmosphere" => "Atmosphere".to_string(),
        "hekate" => "Hekate".to_string(),
        "firmware" => "Firmware sources".to_string(),
        other => other
            .strip_prefix("app:")
            .and_then(|repo| repo.split('/').next_back())
            .unwrap_or(other)
            .to_string(),
    }
}

/// The deeper read of one card: the firmware of its emuMMC and of its firmware folder. Needs the console
/// keys and read access to the card; each thing that cannot be read says why instead of failing the whole status.
fn care_deep_read(card: &cards::Card, keys: Option<&str>) -> care::DeepRead {
    use super::fwverdict::Hos;
    let mount = card
        .partitions
        .iter()
        .filter(|p| !p.emummc_partition)
        .find_map(|p| p.mounted_at.first())
        .map(PathBuf::from);
    let spec = TargetSpec {
        image: String::new(),
        base_offset: None,
        keys: keys.map(str::to_string),
        sd_root: None,
    };
    let Ok(keys_path) = find_keys(&spec, mount.as_deref()) else {
        return care::DeepRead {
            installed_note: Some("keys_missing"),
            ..Default::default()
        };
    };
    let Ok(loaded) = nand::Keys::load(&keys_path) else {
        return care::DeepRead {
            installed_note: Some("keys_missing"),
            ..Default::default()
        };
    };
    let hos =
        |v: &nand::SystemVersion| Hos(u32::from(v.major), u32::from(v.minor), u32::from(v.micro));
    let folder_version = mount
        .as_ref()
        .map(|m| m.join("firmware"))
        .filter(|d| d.is_dir())
        .and_then(|d| nand::read_firmware_from_folder(&d, &loaded).ok())
        .and_then(|report| report.version)
        .map(|v| hos(&v));
    // The emuMMC may be on its own partition or kept as files on the memory card: the card's own files say which.
    let has_partition = card.partitions.iter().any(|p| p.emummc_partition);
    let label = care::card_label(card);
    let located = label
        .as_deref()
        .map(|l| cards::locate_nand(std::slice::from_ref(card), l));
    if matches!(&located, Some(Err(cards::LocateFailure::NoEmummc(_))))
        || (label.is_none() && !has_partition)
    {
        return care::DeepRead {
            installed: None,
            installed_note: Some("no_emummc"),
            folder_version,
        };
    }
    let Some(label) = label.filter(|_| matches!(located, Some(Ok(_)))) else {
        return care::DeepRead {
            installed: None,
            installed_note: Some("unreadable"),
            folder_version,
        };
    };
    let target = resolve_target(
        &TargetSpec {
            image: format!("card:{label}"),
            base_offset: None,
            keys: Some(keys_path.display().to_string()),
            sd_root: None,
        },
        MAIN_CARD_LABEL,
    );
    let installed = target
        .and_then(|t| firmware_status(&t))
        .ok()
        .and_then(|status| status.installed)
        .and_then(|text| Hos::parse(&text));
    care::DeepRead {
        installed,
        installed_note: if installed.is_some() {
            None
        } else {
            Some("unreadable")
        },
        folder_version,
    }
}

/// The truth about one card (or every card): its kind, the versions of Atmosphere and Hekate read from its own files, the
/// firmware verdict against what the online sources say, the themes and background modules, the card's install
/// records, and the list of things that are missing or out of date, each with plain reasons. Read-only.
/// The network is used only with `refresh`; offline the last cached answers are used and the result says so.
pub fn care_status(
    request: &CareStatusRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<care::CareStatusView> {
    let all = list_cards(main_label)?;
    let wanted = request
        .card
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| cards::card_ref(c).unwrap_or(c));
    let selected: Vec<&cards::Card> = match wanted {
        Some(label) => vec![care::find_card(&all, label).map_err(care_card_error)?],
        None => all.iter().collect(),
    };
    let looked_at = crate::core::clock::now_rfc3339();
    let starters = care_starters();
    // Stage 1: read every card's own files (its apps): fast, no network.
    let total_cards = selected.len() as u64;
    let mut scans = Vec::new();
    let mut contents = Vec::new();
    let mut files_seen = 0u64;
    for (index, card) in selected.iter().enumerate() {
        if progress.is_cancelled() {
            return Err(ApiError::new(ErrorCode::Cancelled, "the look was stopped")
                .safe("Nothing was changed; the cards were only read."));
        }
        let name = care::card_label(card).unwrap_or_else(|| card.device.clone());
        progress.report(&ProgressEvent {
            operation: "care_status".to_string(),
            stage: "cards".to_string(),
            message: format!("Reading {name}"),
            done: (total_cards > 1).then_some(index as u64),
            total: (total_cards > 1).then_some(total_cards),
            found: Some(BTreeMap::from([
                ("cards".to_string(), index as u64),
                ("apps".to_string(), files_seen),
            ])),
            ..Default::default()
        });
        let before = files_seen;
        let mut last_report = std::time::Instant::now();
        let scan = care::scan_card_apps(card, &mut |n| {
            if last_report.elapsed() >= std::time::Duration::from_millis(150) {
                last_report = std::time::Instant::now();
                progress.report(&ProgressEvent {
                    operation: "care_status".to_string(),
                    stage: "cards".to_string(),
                    message: format!("Reading the apps on {name}"),
                    done: (total_cards > 1).then_some(index as u64),
                    total: (total_cards > 1).then_some(total_cards),
                    found: Some(BTreeMap::from([
                        ("cards".to_string(), index as u64),
                        ("apps".to_string(), before + n as u64),
                    ])),
                    ..Default::default()
                });
            }
        });
        files_seen += scan.files.len() as u64;
        contents.push(care::card_contents(card));
        scans.push(scan);
    }
    // Stage 2: the online facts (conditional, cached, polite), each lookup announced as it finishes.
    care_progress(
        progress,
        "care_status",
        "online",
        if request.refresh {
            "Checking for the newest versions online"
        } else {
            "Using the last answers from the online sources"
        },
    );
    let repos = |catalogue: Option<&catalog::Catalogue>| -> Vec<String> {
        let entries = catalog::merge(&starters, catalogue);
        let mut all: Vec<String> = Vec::new();
        for (scan, contents) in scans.iter().zip(&contents) {
            for repo in careapps::repos_to_check(&entries, scan, contents.as_ref()) {
                if !all.contains(&repo) {
                    all.push(repo);
                }
            }
        }
        all
    };
    let latest = care_latest_with(
        request.refresh,
        request.firmware_repo.as_deref(),
        &careonline::Wants {
            catalogue: true,
            app_repos: Some(&repos),
        },
        &mut |step| {
            progress.report(&ProgressEvent {
                operation: "care_status".to_string(),
                stage: "online".to_string(),
                message: if request.refresh {
                    "Checking for newer versions".to_string()
                } else {
                    "Using the last answers".to_string()
                },
                done: Some(step.done as u64),
                total: Some(step.total as u64),
                found: Some(BTreeMap::from([("checked".to_string(), step.done as u64)])),
                discovered: vec![Discovery {
                    id: step.what.clone(),
                    label: lookup_label(&step.what),
                    kind: Some("homebrew".to_string()),
                    result: None,
                    data: None,
                }],
            });
        },
    )?;
    // Stage 3: put it together, card by card.
    let package_cache = carecontent::PackageCache::load(&care_packages_path());
    let mut statuses = Vec::new();
    for (index, (card, scan)) in selected.iter().zip(scans).enumerate() {
        if progress.is_cancelled() {
            return Err(ApiError::new(ErrorCode::Cancelled, "the look was stopped")
                .safe("Nothing was changed; the cards were only read."));
        }
        progress.report(&ProgressEvent {
            operation: "care_status".to_string(),
            stage: "card".to_string(),
            message: format!(
                "Comparing {}",
                care::card_label(card).unwrap_or_else(|| card.device.clone())
            ),
            done: (total_cards > 1).then_some(index as u64),
            total: (total_cards > 1).then_some(total_cards),
            found: None,
            discovered: Vec::new(),
        });
        let deep = if request.deep {
            care_deep_read(card, request.keys.as_deref())
        } else {
            care::DeepRead::default()
        };
        let mut one = care::card_status_with_apps(
            card,
            &looked_at,
            &latest,
            &deep,
            &care::AppsRead {
                starters: &starters,
                nros: scan,
                packages: Some(&package_cache),
            },
        );
        // What the plan found out about each package's files (no download here): identical files make an app current, and a file that is part
        // of an installed package is not shown a second time as an unknown app.
        if let Some(mount) = one.card.mount.clone() {
            carecontent::refine_apps(&mut one, Path::new(&mount), &package_cache);
        }
        statuses.push(one);
    }
    Ok(care::CareStatusView {
        looked_at,
        write_lock: care::write_lock(),
        online: latest.online.clone(),
        latest: care::latest_view(&latest),
        cards: statuses,
    })
}

/// What the online sources say about firmware, with no card: the newest official version, what the latest
/// Atmosphere and Hekate support, the most a current card can use, and the newest verified copy the firmware source offers.
pub fn firmware_latest(request: &FirmwareLatestRequest) -> ApiResult<care::FirmwareLatestView> {
    let latest = care_latest(request.refresh, request.firmware_repo.as_deref())?;
    Ok(care::firmware_latest(
        &latest,
        &crate::core::clock::now_rfc3339(),
    ))
}

// ---------------------------------------------------------------------------------------------
// Icons and the app catalogue (read-only)

/// What `icon_get` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IconRequest {
    /// `nro` (the picture inside an app file on a card) or `catalog` (the Homebrew App Store's picture for a package).
    pub kind: String,
    /// For `nro`: `card:LABEL`.
    #[serde(default)]
    pub card: Option<String>,
    /// For `nro`: the file below the card root (`switch/Checkpoint/Checkpoint.nro`).
    #[serde(default)]
    pub path: Option<String>,
    /// For `catalog`: the package name (`Checkpoint`).
    #[serde(default)]
    pub name: Option<String>,
    /// For `catalog`: the picture may be downloaded when it is not cached yet (one small file from the store). Without it the
    /// network is never used and an uncached picture is `not_downloaded`.
    #[serde(default)]
    pub network: bool,
}

/// One icon.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct IconView {
    pub kind: String,
    /// What the picture is cached under (the same for the same file, so a screen can keep it in memory).
    pub key: Option<String>,
    pub found: bool,
    /// `data:image/png;base64,...` or `data:image/jpeg;base64,...`.
    pub data_url: Option<String>,
    /// `cache`, `card` or `catalog`.
    pub source: &'static str,
    /// Why there is no picture: `no_icon_in_file`, `not_downloaded`, `not_in_catalogue`, `unreadable`.
    pub reason: Option<&'static str>,
}

fn image_mime(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", "png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("image/jpeg", "jpg"))
    } else {
        None
    }
}

fn icon_cache_hit(dir: &Path, key: &str) -> Option<String> {
    ["png", "jpg"].iter().find_map(|ext| {
        let bytes = std::fs::read(dir.join(format!("{key}.{ext}"))).ok()?;
        let (mime, _) = image_mime(&bytes)?;
        Some(format!("data:{mime};base64,{}", base64_encode(&bytes)))
    })
}

fn icon_view(
    kind: &str,
    key: Option<String>,
    data_url: Option<String>,
    source: &'static str,
    reason: Option<&'static str>,
) -> IconView {
    IconView {
        kind: kind.to_string(),
        key,
        found: data_url.is_some(),
        data_url,
        source,
        reason,
    }
}

/// One icon, as a data URL: the picture inside an app's own file on a card (read-only, cached by the file's identity: path, size
/// and date), or the catalogue's picture for a package (cached; downloaded only when `network` is set). One cache, under the icon
/// folder (`apps/` and `catalog/`). Nothing is written to a card.
pub fn icon_get(request: &IconRequest, main_label: &str) -> ApiResult<IconView> {
    let base = default_icon_dir();
    match request.kind.as_str() {
        "nro" => {
            let label = request
                .card
                .as_deref()
                .map(str::trim)
                .map(|c| cards::card_ref(c).unwrap_or(c))
                .filter(|c| !c.is_empty())
                .ok_or_else(|| ApiError::invalid("an app icon needs the card (card:LABEL)"))?;
            let path = request
                .path
                .as_deref()
                .map(str::trim)
                .filter(|p| super::cardrecord::is_card_relative(p))
                .ok_or_else(|| {
                    ApiError::invalid("the app file must be a path below the card root")
                })?;
            let extension = Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if extension != "nro" && extension != "ovl" {
                return Err(ApiError::invalid(
                    "only .nro and .ovl files have an icon inside",
                ));
            }
            let all = list_cards(main_label)?;
            let card = care::find_card(&all, label).map_err(|e| match e {
                care::CareError::NoSuchCard(l) => ApiError::new(
                    ErrorCode::NotFound,
                    format!("No attached card is named \"{l}\"."),
                )
                .safe("Nothing was read or changed."),
                care::CareError::AmbiguousCard(l) => {
                    ApiError::refused(format!("More than one attached card is named \"{l}\"."))
                        .safe("Nothing was read or changed.")
                }
            })?;
            let mount = care::card_mount(card).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, "the card is not open on this computer")
                    .safe("Nothing was read or changed.")
            })?;
            let file = mount.join(path);
            let meta = std::fs::metadata(&file).map_err(|_| {
                ApiError::new(ErrorCode::NotFound, format!("{path} is not on the card"))
                    .safe("Nothing was read or changed.")
            })?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let digest =
                Sha256::digest(format!("nro|{label}|{path}|{}|{modified}", meta.len()).as_bytes());
            let key = format!("nro-{}", &hex::encode(digest)[..24]);
            let dir = base.join("apps");
            if let Some(url) = icon_cache_hit(&dir, &key) {
                return Ok(icon_view("nro", Some(key), Some(url), "cache", None));
            }
            let Some(bytes) = super::nro_scanner::read_nro(&file, true)
                .ok()
                .and_then(|i| i.icon)
            else {
                return Ok(icon_view(
                    "nro",
                    Some(key),
                    None,
                    "card",
                    Some("no_icon_in_file"),
                ));
            };
            let Some((mime, ext)) = image_mime(&bytes) else {
                return Ok(icon_view(
                    "nro",
                    Some(key),
                    None,
                    "card",
                    Some("unreadable"),
                ));
            };
            let _ = std::fs::create_dir_all(&dir);
            let _ = super::utils::atomic_write(&dir.join(format!("{key}.{ext}")), &bytes);
            Ok(icon_view(
                "nro",
                Some(key),
                Some(format!("data:{mime};base64,{}", base64_encode(&bytes))),
                "card",
                None,
            ))
        }
        "catalog" => {
            let name = request.name.as_deref().map(str::trim).unwrap_or_default();
            let url = catalog::icon_url(name)
                .ok_or_else(|| ApiError::invalid("that is not a package name"))?;
            let key = format!("catalog-{}", name.to_ascii_lowercase());
            let dir = base.join("catalog");
            if let Some(found) = icon_cache_hit(&dir, &key) {
                return Ok(icon_view("catalog", Some(key), Some(found), "cache", None));
            }
            if !request.network {
                return Ok(icon_view(
                    "catalog",
                    Some(key),
                    None,
                    "catalog",
                    Some("not_downloaded"),
                ));
            }
            let target = dir.join(format!("{key}.png"));
            match careonline::fetch_binary(&url, &target, 1024 * 1024) {
                Ok(()) => match std::fs::read(&target)
                    .ok()
                    .and_then(|b| image_mime(&b).map(|(mime, _)| (mime, b)))
                {
                    Some((mime, bytes)) => Ok(icon_view(
                        "catalog",
                        Some(key),
                        Some(format!("data:{mime};base64,{}", base64_encode(&bytes))),
                        "catalog",
                        None,
                    )),
                    None => {
                        let _ = std::fs::remove_file(&target);
                        Ok(icon_view(
                            "catalog",
                            Some(key),
                            None,
                            "catalog",
                            Some("unreadable"),
                        ))
                    }
                },
                Err(_) => Ok(icon_view(
                    "catalog",
                    Some(key),
                    None,
                    "catalog",
                    Some("not_in_catalogue"),
                )),
            }
        }
        "boot" => {
            // A picture of the card's own boot menu (a .bmp below bootloader/res): read-only, never cached, small files only.
            let label = request
                .card
                .as_deref()
                .map(str::trim)
                .map(|c| cards::card_ref(c).unwrap_or(c))
                .filter(|c| !c.is_empty())
                .ok_or_else(|| {
                    ApiError::invalid("a boot menu picture needs the card (card:LABEL)")
                })?;
            let path = request
                .path
                .as_deref()
                .map(str::trim)
                .filter(|p| super::cardrecord::is_card_relative(p))
                .filter(|p| {
                    let lower = p.to_ascii_lowercase();
                    lower.starts_with("bootloader/res/") && lower.ends_with(".bmp")
                })
                .ok_or_else(|| {
                    ApiError::invalid("the picture must be a .bmp below bootloader/res")
                })?;
            let all = list_cards(main_label)?;
            let card = care::find_card(&all, label).map_err(care_card_error)?;
            let mount = care::card_mount(card).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, "the card is not open on this computer")
                    .safe("Nothing was read or changed.")
            })?;
            let key = format!("boot-{label}-{path}");
            let bytes = match carewrite::resolve_existing(&mount, path) {
                carewrite::Resolved::Path(found) => std::fs::read(mount.join(found)).ok(),
                _ => None,
            };
            Ok(match bytes {
                Some(b) if b.len() <= 512 * 1024 && b.starts_with(b"BM") => icon_view(
                    "boot",
                    Some(key),
                    Some(format!("data:image/bmp;base64,{}", base64_encode(&b))),
                    "card",
                    None,
                ),
                Some(_) => icon_view("boot", Some(key), None, "card", Some("unreadable")),
                None => icon_view("boot", Some(key), None, "card", Some("no_icon_in_file")),
            })
        }
        other => Err(ApiError::invalid(format!(
            "icon kind \"{other}\" is not one of nro, catalog, boot"
        ))),
    }
}

/// What `catalog_list` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogListRequest {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    /// Only the reviewed starter list.
    #[serde(default)]
    pub recommended_only: bool,
    #[serde(default)]
    pub offset: usize,
    /// At most 200 (100 when left out).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Look again: ask the store (one conditional request, at most every two minutes). Without it the network is never used and the
    /// last copy is shown with its age.
    #[serde(default)]
    pub refresh: bool,
}

/// The result of `catalog_list`.
#[derive(Debug, Clone, Serialize)]
pub struct CatalogListView {
    pub looked_at: String,
    pub online: careonline::OnlineState,
    /// `appstore` or `mirror` (which address answered), None when no catalogue is known.
    pub source: Option<&'static str>,
    /// The catalogue was read (now, or from the last good copy).
    pub available: bool,
    /// Every app known: the starter list and the catalogue, merged.
    pub total: usize,
    pub matched: usize,
    pub offset: usize,
    pub items: Vec<catalog::CatalogRow>,
    /// Counts per category of the search (before the category filter).
    pub categories: Vec<catalog::CategoryCount>,
}

/// The app catalogue, read-only: the Homebrew App Store's public list merged with the starter list into one list (one row per
/// app, with its origins), searched, filtered and paged here. The network is used only with `refresh`.
pub fn catalog_list(request: &CatalogListRequest) -> ApiResult<CatalogListView> {
    let path = care_cache_path();
    let now = crate::core::clock::now();
    let fetched = if request.refresh {
        let http = careonline::HttpSource::for_large_list(12 * 1024 * 1024).map_err(|message| {
            ApiError::new(
                ErrorCode::Io,
                format!("the online check could not start: {message}"),
            )
            .safe("Nothing was changed.")
        })?;
        careonline::fetch_catalogue(&http, careonline::Mode::Refresh, Some(&path), now)
    } else {
        careonline::fetch_catalogue(
            &careonline::NoNetwork,
            careonline::Mode::CacheOnly,
            Some(&path),
            now,
        )
    };
    let starters = care_starters();
    let entries = catalog::merged_all(&starters, fetched.catalogue.as_ref());
    let page = catalog::list_rows(
        &entries,
        &catalog::ListQuery {
            query: request.query.clone(),
            category: request.category.clone(),
            recommended_only: request.recommended_only,
            offset: request.offset,
            limit: request.limit.unwrap_or(0),
        },
    );
    Ok(CatalogListView {
        looked_at: crate::core::clock::rfc3339(now),
        online: fetched.online,
        source: fetched.from,
        available: fetched.catalogue.is_some(),
        total: page.total,
        matched: page.matched,
        offset: request.offset,
        items: page.rows,
        categories: page.categories,
    })
}

// ---------------------------------------------------------------------------------------------
// Card care, writing: make this card current (plan, build, apply, verify, undo)
//
// The engine is `carecurrent` (plan, build), `carestage` (downloads and staging) and `carewrite` (the journaled writer). These functions
// are the thin layer all three faces share: they choose the card, take the one gate (`open_writable`, which asks `guard`), hold the
// operation lock, turn engine events into progress events and engine refusals into the three plain parts.

/// Where the engine keeps its work on this computer: saved plans, proven downloads and staged files in the cache folder, and the saved
/// old files of every run (the undo record) next to the delta undo files.
pub fn care_dirs() -> carewrite::CareDirs {
    let cache = user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("care");
    carewrite::CareDirs {
        plans_root: cache.join("plans"),
        downloads_root: cache.join("downloads"),
        stage_root: cache.join("stage"),
        backup_root: user_home()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("switch-sd-backups")
            .join("care"),
    }
}

/// Where the file lists of the packages the plan has staged are kept (`care-packages.json`): the proof that an app's files are current.
pub fn care_packages_path() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("care-packages.json")
}

/// Where the release answers (which file of which release) are kept between runs.
pub fn care_releases_path() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("care-releases.json")
}

/// The starter sources with their full definitions (patterns, folders, repositories).
fn care_source_defs() -> Vec<crate::core::downloader::Source> {
    let layout = userdata::Layout::current();
    userdata::starter_sources(&layout.data_root, &layout.workspace_root)
        .map(|(sources, _)| sources)
        .unwrap_or_default()
}

/// What `care_plan` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CarePlanRequest {
    /// `card:LABEL` of the card.
    pub card: String,
    /// Look again first: ask the online sources for the newest versions and the downloads. Without it the last answers are used.
    #[serde(default)]
    pub refresh: bool,
    #[serde(default, flatten)]
    pub options: carecurrent::PlanOptions,
}

/// What `care_build`, `care_apply` and `care_undo` are asked: the card and the confirmation (the plan hash, or for an undo the run id).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CareConfirmRequest {
    pub card: String,
    #[serde(default)]
    pub confirm: String,
    /// `care_build` only: do not use the network (every file must already be on this computer from an earlier look). Off by default:
    /// the build downloads what the plan names, from the approved hosts, and refuses anything that does not match the plan's proof.
    #[serde(default)]
    pub offline: bool,
}

/// What `care_verify` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CareVerifyRequest {
    pub card: String,
    /// The run to check; the card's newest run when left out.
    #[serde(default)]
    pub run: Option<String>,
}

/// What `care_runs` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CareRunsRequest {
    pub card: String,
}

fn care_not_mounted(label: &str) -> ApiError {
    ApiError::refused(format!(
        "{label} is not open on this computer, so its files cannot be changed."
    ))
    .hint("open the card in your file manager (or mount it), then try again")
    .safe("Nothing was changed.")
}

/// Finds the card named in `card` (`card:LABEL`), with its label.
fn care_find(main_label: &str, card_ref: &str) -> ApiResult<(cards::Card, String)> {
    let all = list_cards(main_label)?;
    let wanted = card_ref.trim();
    let label = cards::card_ref(wanted).unwrap_or(wanted).to_string();
    let card = care::find_card(&all, &label)
        .map_err(care_card_error)?
        .clone();
    Ok((card, label))
}

/// The card as the writer sees it (identity, folder, kind, free space). Building it grants nothing: `open_writable` does.
fn care_handle(card: &cards::Card, label: &str) -> ApiResult<carewrite::CardHandle> {
    let looked = care::care_card(card, &crate::core::clock::now_rfc3339());
    let mount = looked
        .mount
        .clone()
        .ok_or_else(|| care_not_mounted(label))?;
    Ok(carewrite::CardHandle {
        identity: carewrite::CardIdentity {
            label: looked.label.clone().unwrap_or_else(|| label.to_string()),
            size_bytes: looked.size_bytes,
            model: looked.model.clone(),
        },
        mount: PathBuf::from(mount),
        is_main: looked.is_main,
        kind: looked.kind.to_string(),
        free_bytes: looked.free_bytes,
    })
}

/// THE gate of every writing entry point of the care commands: the main card, a card that is not a Switch card and a card that is not
/// open are refused here, through `guard` (the one main-card switch).
fn open_writable(handle: &carewrite::CardHandle) -> ApiResult<carewrite::WritableCard> {
    carewrite::WritableCard::open(handle).map_err(|refusal| {
        let hint = match refusal.code {
            "main_card" => "choose a test card; the main card is shown look-only while the product is being tested",
            "not_a_switch_card" => "choose a Switch card",
            _ => "open the card in your file manager (or mount it), then try again",
        };
        ApiError::refused(refusal.message)
            .hint(hint)
            .safe("Nothing was changed.")
    })
}

fn care_plan_refusal(refusal: carecurrent::PlanRefusal) -> ApiError {
    ApiError::refused(refusal.what_happened)
        .hint(refusal.what_to_do)
        .safe(refusal.still_safe)
}

fn care_time() -> String {
    crate::core::clock::now_rfc3339()
}

/// The release of the firmware that the card's status recommends (the newest version that Atmosphere and Hekate both support and that
/// has a published SHA-256), found in the firmware source's catalogue. None when nothing is recommended or the catalogue lacks it.
fn firmware_offer(
    latest: &careonline::Latest,
    status: &care::CardStatus,
) -> Option<carecurrent::FirmwareOffer> {
    let wanted = status.firmware.verdict.recommended?;
    let release = latest
        .catalog
        .as_ref()?
        .iter()
        .find(|r| super::fwverdict::Hos::parse(&r.version) == Some(wanted) && r.sha256.is_some())?
        .clone();
    Some(carecurrent::FirmwareOffer {
        release,
        repo: latest.firmware_repo.clone(),
    })
}

/// Plans making one card current. Read-only: the card, the online answers (with `refresh`) and the catalogue are read; the plan is saved
/// on this computer under its hash. Returns the exact steps, sizes, where each download comes from, the Home Menu themes that are
/// switched off first, what could not be planned and why, and the `plan_hash` the build and apply need as `confirm`.
pub fn care_plan(
    request: &CarePlanRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<carecurrent::CarePlan> {
    care_plan_with(request, main_label, progress, &care_dirs())
}

/// For a card with an emuMMC partition: read the installed firmware too (it decides whether the firmware is behind, and with it
/// whether "make this card current" includes the offline emuMMC update) when the keys are found; the keys path is never printed.
fn care_deep_keys(card_ref: &str, main_label: &str) -> (bool, Option<String>) {
    let Ok((card, label)) = care_find(main_label, card_ref) else {
        return (false, None);
    };
    let looked = care::care_card(&card, &care_time());
    let partition = looked.facts.as_ref().is_some_and(|f| {
        f.emummc.kind == Some("partition")
            || (f.emummc.kind == Some("files") && f.emummc.can.contains(&"update_system"))
    });
    if !partition {
        return (false, None);
    }
    let spec = TargetSpec {
        image: format!("card:{label}"),
        ..Default::default()
    };
    match find_keys(&spec, looked.mount.as_deref().map(Path::new)) {
        Ok(path) => (true, Some(path.display().to_string())),
        Err(_) => (false, None),
    }
}

pub fn care_plan_with(
    request: &CarePlanRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<carecurrent::CarePlan> {
    let (deep, keys) = care_deep_keys(&request.card, main_label);
    let keys_found = keys.is_some();
    let view = care_status(
        &CareStatusRequest {
            card: Some(request.card.clone()),
            refresh: request.refresh,
            deep,
            keys,
            firmware_repo: None,
        },
        main_label,
        progress,
    )?;
    let status = view.cards.first().ok_or_else(|| {
        ApiError::new(
            ErrorCode::NotFound,
            "No attached card was found for that name.",
        )
        .safe("Nothing was read or changed.")
    })?;
    care_progress(progress, "care_plan", "plan", "Finding the downloads");
    let source_defs = care_source_defs();
    let starters = catalog::starters_from(&source_defs);
    let catalogue = careonline::fetch_catalogue(
        &careonline::NoNetwork,
        careonline::Mode::CacheOnly,
        Some(&care_cache_path()),
        crate::core::clock::now(),
    )
    .catalogue;
    let sources =
        carestage::NetSources::new(care_releases_path(), request.refresh).map_err(|message| {
            ApiError::new(
                ErrorCode::Io,
                format!("the online lookup could not start: {message}"),
            )
            .safe("Nothing was changed.")
        })?;
    let root = PathBuf::from(status.card.mount.clone().unwrap_or_default());
    let packages_path = care_packages_path();
    let now = care_time();
    // The firmware on offer: what the card's status recommends, from the catalogue the status just looked at (the saved answers).
    let offer = care_latest(false, None)
        .ok()
        .and_then(|latest| firmware_offer(&latest, status));
    let (plan, saved) = carecurrent::make_plan(
        &carecurrent::PlanContext {
            status,
            firmware: offer.as_ref(),
            starters: &starters,
            source_defs: &source_defs,
            catalogue: catalogue.as_ref(),
            sources: &sources,
            online: view.online.clone(),
            root: &root,
            now: &now,
            dirs,
            packages_path: Some(&packages_path),
            keys_found,
        },
        &request.options,
    )
    .map_err(care_plan_refusal)?;
    saved.save(dirs).map_err(|message| {
        ApiError::new(ErrorCode::Io, message).safe("Nothing was changed on the card.")
    })?;
    Ok(plan)
}

/// One staged operation as shown after a build.
#[derive(Debug, Clone, Serialize)]
pub struct CareStagedOp {
    /// `create`, `replace`, `remove`, `remove_folder` (an empty folder) or `switch_off`.
    pub action: &'static str,
    pub path: String,
    pub item: String,
    pub bytes: u64,
}

/// The result of `care_build`.
#[derive(Debug, Clone, Serialize)]
pub struct CareBuildView {
    pub plan_hash: String,
    /// The same as `plan_hash`: pass it as `confirm` to `care_apply`.
    pub stage_id: String,
    pub card: String,
    pub files: usize,
    pub files_replaced: usize,
    pub files_created: usize,
    pub files_removed: usize,
    /// Empty folders the update removes (`remove_folder` operations).
    pub folders_removed: usize,
    pub themes_switched_off: usize,
    pub bytes_new: u64,
    /// What the card needs free for this update.
    pub bytes_needed: u64,
    pub items: Vec<carestage::ItemReport>,
    pub ops: Vec<CareStagedOp>,
    /// How many of the downloads were already on this computer, proven.
    pub downloads_reused: usize,
    /// The emuMMC route of the firmware: the change prepared for the card's emuMMC (a delta file on this computer; nothing written to the card).
    pub emummc: Option<EmummcBuilt>,
}

/// What the build prepared for the card's emuMMC (the firmware, offline).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmummcBuilt {
    pub installed: Option<String>,
    pub target: String,
    pub boot_normal: String,
    pub boot_safe: String,
    pub plan_line: String,
    pub warning: String,
    pub delta: String,
    pub ranges: usize,
    pub bytes: u64,
}

fn care_build_event(event: &carestage::Event) -> ProgressEvent {
    care_stage_event("care_build", event)
}

/// An engine staging event as a progress event: the stage names the work (`download`, `verify`, `unpack`, `check`), and while bytes are moving the
/// running counts carry them (`bytes`, `bytes_total`) so a screen can draw one honest bar for a big download.
fn care_stage_event(operation: &str, event: &carestage::Event) -> ProgressEvent {
    let name = event.item.clone().unwrap_or_default();
    let message = match event.stage {
        "download" => format!("Downloading {name}"),
        "prove" => format!("Checking {name}"),
        "unpack" => format!("Unpacking {name}"),
        "check" => format!("Checked {name}"),
        _ => "Preparing the files".to_string(),
    };
    let mut found = BTreeMap::from([
        ("items".to_string(), event.items_done),
        ("files".to_string(), event.files),
    ]);
    if matches!(event.stage, "download" | "prove") {
        found.insert("bytes".to_string(), event.done);
        if let Some(total) = event.total {
            found.insert("bytes_total".to_string(), total);
        }
    }
    ProgressEvent {
        operation: operation.to_string(),
        stage: event.stage.to_string(),
        message,
        done: Some(event.done),
        total: event.total,
        found: Some(found),
        discovered: if event.stage == "check" {
            vec![Discovery {
                id: name.clone(),
                label: name,
                kind: Some("homebrew".to_string()),
                result: Some("current".to_string()),
                data: None,
            }]
        } else {
            Vec::new()
        },
    }
}

fn care_stage_error(error: carestage::StageError) -> ApiError {
    let (code, hint) = match error.code {
        "cancelled" => (ErrorCode::Cancelled, "start again when you are ready"),
        "no_space" => (
            ErrorCode::Refused,
            "make room on the card (remove something you do not use) and plan again",
        ),
        "network" | "not_looked_up" => {
            (ErrorCode::Io, "check the internet connection and try again")
        }
        "not_downloaded" => (
            ErrorCode::Io,
            "build again without offline, so the files can be downloaded and checked",
        ),
        "unproven" => (
            ErrorCode::Refused,
            "leave this one out, or plan again accepting downloads without a checksum if you trust the source",
        ),
        "checksum_mismatch" | "size_mismatch" | "archive_damaged" | "archive_refused" => (
            ErrorCode::Refused,
            "try again later; if it keeps happening the file at the source changed or is damaged, so leave it out",
        ),
        "key_file" | "unsafe_name" | "not_a_system_update" | "content_mismatch" => (
            ErrorCode::Refused,
            "do not use this download: it is not an unchanged system update, so nothing from it was kept; tell the source, or wait for a good release",
        ),
        "firmware_not_folder" | "name_clash" => (
            ErrorCode::Refused,
            "fix the firmware folder on the card by hand (it must be one folder named firmware), then plan again",
        ),
        _ => (
            ErrorCode::Refused,
            "plan again, and leave out what cannot be prepared",
        ),
    };
    ApiError::new(code, error.message)
        .hint(hint)
        .safe("Your card was not changed; the files prepared so far are only on this computer.")
}

/// Prepares the plan's files on this computer: downloads from the approved hosts, proves each one (size, SHA-256 or the store's MD5, the
/// whole archive), unpacks with the safe archive code, and lists every file with its final hash. Writes nothing to the card (the card
/// is only read, and must be one this app may change). Needs the plan's `plan_hash` as `confirm`.
pub fn care_build(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareBuildView> {
    care_build_with(request, main_label, progress, &care_dirs())
}

pub fn care_build_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareBuildView> {
    let saved = carecurrent::SavedPlan::load(dirs, request.confirm.trim()).map_err(|message| {
        ApiError::new(ErrorCode::ConfirmationRequired, message)
            .hint("plan first, show the plan to the user, then pass the plan's hash as confirm")
    })?;
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let wc = open_writable(&handle)?;
    let _guard = OperationGuard::acquire("care_build")?;
    // The files are fetched here when the plan did not already stage them (an install, or a package too big to stage while planning).
    // Only the card write is guarded by the confirmation; every download is checked against the proof saved in the plan.
    let sources = carestage::NetSources::new(care_releases_path(), false)
        .map(|s| s.allow_downloads(!request.offline))
        .map_err(|message| {
            ApiError::new(
                ErrorCode::Io,
                format!("the download could not start: {message}"),
            )
            .safe("Your card was not changed.")
        })?;
    let (manifest, report) = carecurrent::build_plan(
        &wc,
        &saved,
        dirs,
        &sources,
        &care_time(),
        &|| progress.is_cancelled(),
        &mut |event| progress.report(&care_build_event(&event)),
    )
    .map_err(|failure| match failure {
        carecurrent::BuildFailure::Refused { code, message } => {
            let hint = match code {
                "card_changed" => "plan again, and show the new plan",
                "different_card" => "use the card the plan was made for",
                _ => "finish or put back the earlier update first",
            };
            ApiError::new(ErrorCode::ConfirmationRequired, message)
                .hint(hint)
                .safe("Your card was not changed.")
        }
        carecurrent::BuildFailure::Stage(error) => care_stage_error(error),
    })?;
    let ops: Vec<CareStagedOp> = manifest
        .ops
        .iter()
        .map(|op| match op {
            carewrite::Op::Put {
                path,
                item,
                new,
                old,
                ..
            } => CareStagedOp {
                action: if old.is_some() { "replace" } else { "create" },
                path: path.clone(),
                item: item.clone(),
                bytes: new.size,
            },
            carewrite::Op::Remove {
                path, item, old, ..
            } => CareStagedOp {
                action: "remove",
                path: path.clone(),
                item: item.clone(),
                bytes: old.size,
            },
            carewrite::Op::RemoveDir { path, item, .. } => CareStagedOp {
                action: "remove_folder",
                path: path.clone(),
                item: item.clone(),
                bytes: 0,
            },
            carewrite::Op::Quarantine { title_id, .. } => CareStagedOp {
                action: "switch_off",
                path: title_id.clone(),
                item: "themes".to_string(),
                bytes: 0,
            },
        })
        .collect();
    // The emuMMC route of the firmware: the change is prepared here, after the proven download, so a card whose emuMMC cannot be proven
    // is refused before anything is applied.
    let emummc = match saved
        .items
        .iter()
        .find(|i| i.kind == carefirmware::KIND && i.route == carefirmware::ROUTE_EMUMMC)
    {
        Some(item) => Some(emummc_prepare(
            item,
            &label,
            &saved.plan_hash,
            &sources,
            main_label,
            progress,
            dirs,
        )?),
        None => None,
    };
    // A Stop that arrived during a step the engine cannot look for it in (the read of the emuMMC) is honoured here, before anything is applied: the
    // build only wrote on this computer, and the apply must not go ahead after the person asked to stop.
    if progress.is_cancelled() {
        return Err(ApiError::new(
            ErrorCode::Cancelled,
            "The update was stopped before anything was written to your card.",
        )
        .hint("run it again when you are ready")
        .safe("Your card was not changed."));
    }
    let count = |action: &str| ops.iter().filter(|o| o.action == action).count();
    Ok(CareBuildView {
        plan_hash: manifest.plan_hash.clone(),
        stage_id: manifest.plan_hash.clone(),
        card: format!("card:{}", handle.identity.label),
        files: ops
            .iter()
            .filter(|o| !matches!(o.action, "switch_off" | "remove_folder"))
            .count(),
        files_replaced: count("replace"),
        files_created: count("create"),
        files_removed: count("remove"),
        folders_removed: count("remove_folder"),
        themes_switched_off: count("switch_off"),
        bytes_new: manifest.bytes_new,
        bytes_needed: manifest.bytes_needed,
        downloads_reused: report.items.iter().filter(|i| i.download_reused).count(),
        items: report.items,
        ops,
        emummc,
    })
}

// ---------------------------------------------------------------------------------------------
// The emuMMC route inside "make this card current": prepared by the build, applied after the card's files

/// What the build saves next to the staged files for the apply: where the proven system update was unpacked and the delta that was built.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct EmummcSaved {
    label: String,
    firmware_dir: String,
    delta: String,
    target: String,
}

fn emummc_saved_path(dirs: &carewrite::CareDirs, plan_hash: &str) -> PathBuf {
    dirs.stage_dir(plan_hash).join("emummc.json")
}

/// The build's part for the emuMMC route: the proven system update is unpacked on this computer, the card's emuMMC is read (read-only), and the
/// change is prepared as a delta file. Nothing is written to the card. Refuses, in three parts, what cannot be proven.
fn emummc_prepare(
    item: &carestage::StageItem,
    label: &str,
    plan_hash: &str,
    sources: &dyn carestage::Sources,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<EmummcBuilt> {
    let target = resolve_target(
        &TargetSpec {
            image: format!("card:{label}"),
            ..Default::default()
        },
        main_label,
    )?;
    let keys = target.keys()?;
    let proven = carestage::fetch_verified(
        sources,
        &item.main,
        &dirs.downloads_root,
        &item.id,
        false,
        &mut |_| {},
    )
    .map_err(care_stage_error)?;
    let layout = carefirmware::read_layout(&proven.path)
        .map_err(|p| care_stage_error(p.into_stage(&item.id)))?;
    let stage = carewrite::StageDir::new(dirs.stage_dir(plan_hash).join("emmcfw"));
    stage
        .reset()
        .map_err(|e| ApiError::new(ErrorCode::Io, e).safe("Your card was not changed."))?;
    carefirmware::stage_files(
        &proven.path,
        &layout,
        &stage,
        &|| progress.is_cancelled(),
        &mut |_| {},
    )
    .map_err(|p| care_stage_error(p.into_stage(&item.id)))?;
    let fw_dir = stage.files_root().join(carefirmware::FOLDER);
    let work = std::env::temp_dir();
    let tag = format!(
        "{}-{}",
        std::process::id(),
        crate::core::clock::unix_seconds()
    );
    let emm_target = emmcfw::EmummcTarget {
        image: &target.image,
        base: target.base_offset,
        label: target.label.clone(),
        keys: &keys,
    };
    care_progress(
        progress,
        "care_build",
        "emummc_read",
        "Reading the card's emuMMC (read-only)",
    );
    let plan = emmcfw::plan(
        &emm_target,
        &fw_dir,
        &emmcfw::spill_path(&work, &format!("cplan-{tag}")),
    )
    .map_err(emmc_refusal)?;
    let installed = plan.installed.map(emmcfw::version_text);
    let target_text = emmcfw::version_text(plan.target);
    if target_text != item.to {
        return Err(ApiError::refused(format!(
            "The downloaded system update says it is {target_text}, not the {} the plan named.",
            item.to
        ))
        .hint("plan again")
        .safe("Your card was not changed."));
    }
    let report = plan.report();
    let delta_dir = default_delta_dir();
    std::fs::create_dir_all(&delta_dir).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!("the delta folder could not be made: {e}"),
        )
        .safe("Your card was not changed.")
    })?;
    let stamp = crate::core::clock::stamp_now();
    let delta = delta_dir.join(format!(
        "emummc-firmware-{label}-{target_text}-{stamp}.delta"
    ));
    let card_ref = format!("card:{label}");
    care_progress(
        progress,
        "care_build",
        "emummc_prepare",
        "Preparing the emuMMC change on this computer (the card is only read)",
    );
    let built = emmcfw::build_delta(
        &emm_target,
        &plan,
        &delta,
        &emmcfw::spill_path(&work, &format!("cbuild-{tag}")),
        crate::core::clock::unix_seconds() as u32,
        format!("system software {target_text} into the emuMMC of {card_ref}"),
    )
    .map_err(emmc_refusal)?;
    let saved = EmummcSaved {
        label: label.to_string(),
        firmware_dir: fw_dir.display().to_string(),
        delta: built.delta.clone(),
        target: target_text.clone(),
    };
    let text = serde_json::to_string_pretty(&saved)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
    super::utils::atomic_write(&emummc_saved_path(dirs, plan_hash), text.as_bytes()).map_err(
        |e| {
            ApiError::new(
                ErrorCode::Io,
                format!("the emuMMC change could not be saved: {e}"),
            )
            .safe("Your card was not changed.")
        },
    )?;
    Ok(EmummcBuilt {
        installed: installed.clone(),
        target: target_text.clone(),
        boot_normal: format!("{:016x}", plan.titles.normal),
        boot_safe: format!("{:016x}", plan.titles.safe),
        plan_line: format!(
            "Update the emuMMC of {card_ref} from {} to {target_text}, offline: {} system files added, {} replaced files removed, the content database and the boot packages rewritten.",
            installed.as_deref().unwrap_or("its current version"),
            report.nca_to_add,
            report.nca_to_remove
        ),
        warning: EMUMMC_WARNING.to_string(),
        delta: built.delta,
        ranges: built.ranges,
        bytes: built.bytes,
    })
}

/// The words every stopped combined update starts with: the card's files WERE updated, the firmware was not completed. The front end
/// recognises a partly finished update by them (`docs/DESIGN_SD_CARE.md` section 33), so they are one constant.
pub const FILES_UPDATED_PREFIX: &str = "The card's files were updated";

/// The emuMMC half of a combined run, behind a seam so that its ORDER and its failure handling are tested without a card or keys
/// (`care_apply_with` and `care_undo_with` use the real one, `SystemEmummc`).
trait EmummcStep {
    /// Writes the prepared firmware into the card's emuMMC (the one card writer) and reads it back.
    /// `undo_file` is where the writer saves the original bytes: named BEFORE the write, so a record saved first always knows it.
    fn apply(
        &self,
        saved: &EmummcSaved,
        undo_file: &Path,
        run: &str,
        main_label: &str,
        progress: &dyn Progress,
    ) -> ApiResult<EmummcApplied>;
    /// Puts the emuMMC back with the saved original bytes (applies the undo file).
    fn undo(&self, undo_file: &Path, main_label: &str, progress: &dyn Progress) -> ApiResult<()>;
}

/// The real emuMMC step: `emummc_apply_saved` and the undo file through the one card writer.
struct SystemEmummc;

impl EmummcStep for SystemEmummc {
    fn apply(
        &self,
        saved: &EmummcSaved,
        undo_file: &Path,
        run: &str,
        main_label: &str,
        progress: &dyn Progress,
    ) -> ApiResult<EmummcApplied> {
        emummc_apply_saved(saved, undo_file, run, main_label, progress)
    }

    fn undo(&self, undo_file: &Path, _main_label: &str, progress: &dyn Progress) -> ApiResult<()> {
        // An undo file applies like any delta: the card must still hold exactly what the update left (an emuMMC the console has used since
        // is refused, naming nothing it could break), and "already holds the old bytes" is a success.
        let id = delta_id(undo_file)?;
        apply_delta_with(undo_file, &id, None, progress, &SystemWriter, true).map(|_| ())
    }
}

/// The apply's part for the emuMMC route, run AFTER the card's files are in place: the delta the build prepared is applied by the one card
/// writer (identity, old bytes, undo file first, read-back), then the emuMMC is read back. A stop BEFORE the writer starts leaves the card's
/// files updated (and undoable with the run id) and the emuMMC exactly as it was; a stop AFTER it started says so, and the run's undo puts the
/// emuMMC back too.
fn emummc_apply_saved(
    saved: &EmummcSaved,
    undo_file: &Path,
    run: &str,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<EmummcApplied> {
    // Before the writer has begun: the emuMMC was not touched.
    let before = |error: ApiError| {
        let plain = error.plain();
        ApiError::new(
            error.code,
            format!(
                "{FILES_UPDATED_PREFIX} (run {run}), but the firmware could not be put into the emuMMC: {}",
                plain.what_happened
            ),
        )
        .hint(format!(
            "{} The card still starts on its old firmware with the new files. Plan again to try the firmware once more, or put the files back with Undo (care_undo for run {run}).",
            plain.what_to_do
        ))
        .safe(match error.still_safe {
            Some(safe) => safe,
            None => "The emuMMC is exactly as it was (the writer checks the old bytes of every area and saves them before it writes).".to_string(),
        })
    };
    // After the writer began: the emuMMC may hold the new firmware; the original bytes are in the undo file.
    let after = |error: ApiError| {
        let plain = error.plain();
        ApiError::new(
            error.code,
            format!(
                "{FILES_UPDATED_PREFIX} (run {run}) and the firmware was written into the emuMMC, but it could not be checked afterwards: {}",
                plain.what_happened
            ),
        )
        .hint(format!(
            "Do not start this emuMMC yet. Undo (care_undo for run {run}) puts the emuMMC and the files back exactly."
        ))
        .safe("The original bytes of every changed area were saved before anything was written, so Undo puts the emuMMC back exactly.")
    };
    let target = resolve_target(
        &TargetSpec {
            image: format!("card:{}", saved.label),
            ..Default::default()
        },
        main_label,
    )
    .map_err(before)?;
    let keys = target.keys().map_err(before)?;
    let work = std::env::temp_dir();
    let tag = format!(
        "{}-{}",
        std::process::id(),
        crate::core::clock::unix_seconds()
    );
    let emm_target = emmcfw::EmummcTarget {
        image: &target.image,
        base: target.base_offset,
        label: target.label.clone(),
        keys: &keys,
    };
    let delta = PathBuf::from(&saved.delta);
    care_progress(
        progress,
        "care_apply",
        "emummc_write",
        "Writing the firmware into the emuMMC (every changed area is saved first)",
    );
    let id = delta_id(&delta).map_err(before)?;
    let applied = apply_delta_with(&delta, &id, Some(undo_file), progress, &SystemWriter, true)
        .map_err(before)?;
    // From here on the emuMMC holds the new bytes.
    // The plan that matches the delta is made again from the unpacked update (read-only) to check the card against what it promised.
    let plan = {
        let _guard = OperationGuard::acquire("care_apply").map_err(after)?;
        emmcfw::plan_for_verify(
            &emm_target,
            Path::new(&saved.firmware_dir),
            &emmcfw::spill_path(&work, &format!("capply-{tag}")),
        )
        .map_err(emmc_refusal)
        .map_err(after)?
    };
    care_progress(
        progress,
        "care_apply",
        "emummc_verify",
        "Reading the emuMMC back to check it",
    );
    let verified = {
        let _guard = OperationGuard::acquire("care_apply").map_err(after)?;
        emmcfw::verify(
            &emm_target,
            &plan,
            &delta,
            &emmcfw::spill_path(&work, &format!("cverify-{tag}")),
        )
        .map_err(emmc_refusal)
        .map_err(after)?
    };
    let undo_confirm = match &applied.undo_file {
        Some(path) => Some(delta_id(Path::new(path)).map_err(after)?),
        None => None,
    };
    if !verified.ok {
        return Err(after(ApiError::new(
            ErrorCode::Io,
            format!(
                "reading it back does not show firmware {} everywhere",
                saved.target
            ),
        )));
    }
    Ok(EmummcApplied {
        target: saved.target.clone(),
        delta: saved.delta.clone(),
        undo_file: applied.undo_file.clone(),
        undo_confirm,
        summary: format!(
            "The emuMMC now runs firmware {} (checked: every changed area, the version and the boot packages).",
            saved.target
        ),
        verified,
    })
}

/// What a person is told when the emuMMC half of an Undo cannot be done: nothing was changed, the files are still the updated ones.
fn emummc_undo_refusal(what: &str, plain: PlainError) -> ApiError {
    ApiError::refused(format!(
        "The firmware in the emuMMC could not be put back: {what}{}",
        if plain.what_happened.is_empty() || what.contains(&plain.what_happened) {
            String::new()
        } else {
            format!(" ({})", plain.what_happened)
        }
    ))
    .hint(plain.what_to_do)
    .safe("Nothing was changed: the card's files and the emuMMC are both still as the update left them.")
}

/// The emuMMC half of a combined run, after the card's files are in place: reads what the build prepared (when the plan had an emuMMC step),
/// saves the run's emuMMC record BEFORE the card writer starts (so an Undo always knows what to put back, also after a crash), runs the step
/// and records the result. `None` for a plan without the emuMMC route.
fn emummc_after_files(
    dirs: &carewrite::CareDirs,
    plan_hash: &str,
    run: &str,
    main_label: &str,
    progress: &dyn Progress,
    step: &dyn EmummcStep,
) -> ApiResult<Option<EmummcApplied>> {
    let Ok(text) = std::fs::read_to_string(emummc_saved_path(dirs, plan_hash)) else {
        return Ok(None);
    };
    let saved: EmummcSaved = serde_json::from_str(&text).map_err(|e| {
        ApiError::new(
            ErrorCode::Internal,
            format!(
                "{FILES_UPDATED_PREFIX} (run {run}), but the prepared firmware change is not readable: {e}"
            ),
        )
        .hint(format!(
            "Plan again to try the firmware once more, or put the files back with Undo (care_undo for run {run})."
        ))
        .safe("The emuMMC was not changed.")
    })?;
    // Where the writer saves the original bytes, named here so the record saved BEFORE the write already knows it (a crash during the write
    // leaves the undo file, and an Undo finds it from the record).
    let undo_file = cardapply::default_undo_path(Path::new(&saved.delta)).ok_or_else(|| {
        ApiError::new(
            ErrorCode::Io,
            format!(
                "{FILES_UPDATED_PREFIX} (run {run}), but there is no home folder to save the emuMMC's undo file in."
            ),
        )
        .hint(format!(
            "Put the files back with Undo (care_undo for run {run}), then fix the home folder and plan again."
        ))
        .safe("The emuMMC was not changed.")
    })?;
    let mut record = carewrite::EmummcRunRecord {
        state: "writing".to_string(),
        target: saved.target.clone(),
        delta: saved.delta.clone(),
        undo_file: Some(undo_file.display().to_string()),
        undo_confirm: None,
    };
    record.save(dirs, run).map_err(|message| {
        ApiError::new(
            ErrorCode::Io,
            format!("{FILES_UPDATED_PREFIX} (run {run}), but the firmware step could not be started: {message}"),
        )
        .hint(format!(
            "Plan again to try the firmware once more, or put the files back with Undo (care_undo for run {run})."
        ))
        .safe("The emuMMC was not changed.")
    })?;
    let applied = match step.apply(&saved, &undo_file, run, main_label, progress) {
        Ok(applied) => applied,
        Err(error) => {
            // The writer saves its undo file before the first byte: none means the emuMMC was not touched, and the record says so.
            if !undo_file.is_file() {
                record.state = "not_changed".to_string();
                let _ = record.save(dirs, run);
            }
            return Err(error);
        }
    };
    record.state = "applied".to_string();
    record.undo_file = applied.undo_file.clone().or(record.undo_file);
    record.undo_confirm = applied.undo_confirm.clone();
    // The "writing" record already names the undo file, which is all an Undo needs, so a failure to rewrite it changes nothing.
    let _ = record.save(dirs, run);
    Ok(Some(applied))
}

/// Puts a run back in the right ORDER: the emuMMC first (an older firmware with the new start-up files still starts, the reverse may
/// not), then the card's files (`files`). A run of files only goes straight to `files`. If the emuMMC cannot be put back (the console used the
/// card since, the saved original bytes are gone) nothing is changed and the files stay as they are: a card with the OLD files and the NEW
/// firmware is the one state an Undo must never create. Returns whether the firmware was put back.
fn undo_in_order<T>(
    dirs: &carewrite::CareDirs,
    run: &str,
    main_label: &str,
    progress: &dyn Progress,
    step: &dyn EmummcStep,
    files: impl FnOnce() -> ApiResult<T>,
) -> ApiResult<(bool, T)> {
    let mut put_back = false;
    if let Some(mut record) = carewrite::EmummcRunRecord::load(dirs, run)
        && matches!(record.state.as_str(), "writing" | "applied")
    {
        let undo_file = record
            .undo_file
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_file());
        match (undo_file, record.state.as_str()) {
            (Some(path), _) => {
                care_progress(
                    progress,
                    "care_undo",
                    "restore",
                    "Putting the firmware in the emuMMC back first",
                );
                step.undo(&path, main_label, progress).map_err(|error| {
                    emummc_undo_refusal(
                        "the card was used or changed since the update, or the card writer stopped.",
                        error.plain(),
                    )
                })?;
                record.state = "undone".to_string();
                put_back = true;
                let _ = record.save(dirs, run);
            }
            // The record was saved before the writer began and the writer saves its undo file before the first byte: no file, nothing written.
            (None, "writing") => {
                record.state = "undone".to_string();
                let _ = record.save(dirs, run);
            }
            (None, _) => {
                return Err(ApiError::refused(
                    "The firmware in the emuMMC could not be put back: the file that holds its original bytes is gone from this computer.",
                )
                .hint("Restore the emuMMC from your own backup image (Put my emuMMC back from a backup), then put the files back.")
                .safe("Nothing was changed: the card's files and the emuMMC are both still as the update left them."));
            }
        }
    }
    let result = files().map_err(|error| {
        if !put_back {
            return error;
        }
        let plain = error.plain();
        ApiError::new(
            error.code,
            format!(
                "The firmware in the emuMMC is back on its older version, but the card's files could not be put back: {}",
                plain.what_happened
            ),
        )
        .hint(plain.what_to_do)
        .safe("The emuMMC is back as it was and still starts. The card's files are the updated ones, which an older firmware supports.")
    })?;
    Ok((put_back, result))
}

/// An item as it stands after an apply, checked against the card's own files.
#[derive(Debug, Clone, Serialize)]
pub struct CareVerifiedItem {
    pub id: String,
    pub name: String,
    /// The version the update put there.
    pub expected: Option<String>,
    /// The version the card now shows (read from its own files).
    pub found: Option<String>,
    /// `current`, `ahead` (newer than the last look at the newest version), `behind`, `unknown` or `missing`; for an app the run took off the card:
    /// `removed` (every file is gone) or `still_there` (a file of it is still on the card).
    pub state: &'static str,
}

/// The result of `care_verify`.
#[derive(Debug, Clone, Serialize)]
pub struct CareVerifyView {
    pub run: String,
    /// `applied`, `applying`, `undone`, `rolled_back`, ...
    pub state: String,
    pub card: String,
    /// Every file and theme folder compared with what the update should have produced.
    pub verify: carewrite::VerifyReport,
    pub items: Vec<CareVerifiedItem>,
    /// Nothing differs and every item shows its new version: "now current".
    pub now_current: bool,
    pub summary: String,
}

fn care_steps_of(
    record: &carewrite::RunRecord,
) -> Vec<(String, String, Option<String>, String, String)> {
    record
        .steps
        .iter()
        .filter(|s| {
            // The `cleanup` kind is the Home Menu themes step too: only a card tidy-up (a removal) is a thing the run changed.
            (matches!(
                s["kind"].as_str(),
                Some("startup") | Some("app") | Some("system")
            ) || (s["kind"].as_str() == Some("cleanup") && s["action"].as_str() == Some("remove")))
                && !matches!(s["action"].as_str(), Some("none") | Some("emummc_update"))
        })
        .map(|s| {
            (
                s["id"].as_str().unwrap_or_default().to_string(),
                s["name"].as_str().unwrap_or_default().to_string(),
                s["to"].as_str().map(str::to_string),
                s["kind"].as_str().unwrap_or_default().to_string(),
                s["action"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

/// For the apps a run took off the card: the settings and folders that had to stay, checked on the card (a file by its checksum, a folder by being
/// there). Each check is one more entry of the report; a setting that is gone or changed is a mismatch like any file that is not as the run left it.
fn care_check_kept(
    record: &carewrite::RunRecord,
    root: &Path,
    verify: &mut carewrite::VerifyReport,
) {
    for step in record
        .steps
        .iter()
        .filter(|s| s["action"].as_str() == Some("remove"))
    {
        let Some(list) = step["kept_check"].as_array() else {
            continue;
        };
        for entry in list {
            let Some(path) = entry[0].as_str() else {
                continue;
            };
            let problem: Option<&'static str> = match entry[1].as_str() {
                Some(sha) => match carewrite::file_state(root, path) {
                    Ok(Some(b)) if b.sha256.eq_ignore_ascii_case(sha) => None,
                    Ok(Some(_)) => Some("different"),
                    Ok(None) => Some("missing"),
                    Err(_) => Some("unreadable"),
                },
                None => (!root.join(path.trim_end_matches('/')).is_dir()).then_some("missing"),
            };
            verify.checked += 1;
            match problem {
                None => verify.ok += 1,
                Some(problem) => verify.mismatches.push(carewrite::Mismatch {
                    path: path.to_string(),
                    problem,
                }),
            }
        }
    }
}

/// Compares a run's operations with the card and re-reads the card's status (from the last online answers).
fn care_verify_run(
    record: &carewrite::RunRecord,
    card: &cards::Card,
    label: &str,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareVerifyView> {
    let looked = care::care_card(card, &care_time());
    let root = PathBuf::from(
        looked
            .mount
            .clone()
            .ok_or_else(|| care_not_mounted(label))?,
    );
    let ops: Vec<carewrite::Op> = record.ops.iter().map(|o| o.op.clone()).collect();
    let mut verify = carewrite::verify_ops(&root, &ops);
    // What the run took off the card, per app, is read from the plain operations (before the settings that stay are added to the report).
    let still_there = |id: &str| {
        record.ops.iter().any(|o| match &o.op {
            carewrite::Op::Remove { path, item, .. } if item == id => verify
                .mismatches
                .iter()
                .any(|m| m.problem == "still_there" && m.path == *path),
            // A folder a tidy-up removes is reported under its label (the path and a closing slash).
            carewrite::Op::RemoveDir { item, .. } if item == id => verify
                .mismatches
                .iter()
                .any(|m| m.problem == "still_there" && m.path == o.op.label()),
            _ => false,
        })
    };
    let removal_state: BTreeMap<String, &'static str> = care_steps_of(record)
        .into_iter()
        .filter(|(_, _, _, _, action)| action == "remove")
        .map(|(id, ..)| {
            let state = if still_there(&id) {
                "still_there"
            } else {
                "removed"
            };
            (id, state)
        })
        .collect();
    care_check_kept(record, &root, &mut verify);
    let status_view = care_status(
        &CareStatusRequest {
            card: Some(format!("card:{label}")),
            refresh: false,
            deep: false,
            keys: None,
            firmware_repo: None,
        },
        main_label,
        progress,
    )?;
    let status = status_view.cards.first();
    let mut items = Vec::new();
    for (id, name, expected, kind, action) in care_steps_of(record) {
        if action == "remove" {
            items.push(CareVerifiedItem {
                state: removal_state.get(&id).copied().unwrap_or("removed"),
                id,
                name,
                expected: None,
                found: None,
            });
            continue;
        }
        let (found, state) = match (status, kind.as_str(), id.as_str()) {
            // The firmware is a set of files in the firmware folder: it is right when every one of them is as the run made it.
            (_, "system", _) => {
                let bad = verify
                    .mismatches
                    .iter()
                    .any(|m| m.path.to_ascii_lowercase().starts_with("firmware/"));
                if bad {
                    (None, "behind")
                } else {
                    (expected.clone(), "current")
                }
            }
            (Some(s), "startup", "atmosphere") => (
                s.start_up.atmosphere.installed.map(|v| v.to_string()),
                s.start_up.atmosphere.status,
            ),
            (Some(s), "startup", _) => (
                s.start_up.hekate.installed.map(|v| v.to_string()),
                s.start_up.hekate.status,
            ),
            (Some(s), _, _) => match s.apps.items.iter().find(|a| a.id == id) {
                Some(app) => (
                    app.installed.as_ref().and_then(|i| i.version.clone()),
                    app.status,
                ),
                None => (None, "not_installed"),
            },
            (None, _, _) => (None, "version_unknown"),
        };
        items.push(CareVerifiedItem {
            id,
            name,
            expected,
            found,
            state: match state {
                "current" => "current",
                "ahead" => "ahead",
                "behind" => "behind",
                "not_installed" | "not_on_card" => "missing",
                _ => "unknown",
            },
        });
    }
    let now_current = verify.mismatches.is_empty()
        && items.iter().all(|i| {
            matches!(i.state, "current" | "ahead" | "removed")
                || (i.state == "unknown" && i.found.is_some() && i.found == i.expected)
        });
    let only_removals = !items.is_empty()
        && items
            .iter()
            .all(|i| matches!(i.state, "removed" | "still_there"));
    let only_tidy = only_removals
        && care_steps_of(record)
            .iter()
            .all(|(id, ..)| caretidy::is_tidy_id(id));
    let summary = if now_current && only_tidy {
        "The card is tidied: what was removed is gone, and your own patches, settings, saves and games are untouched.".to_string()
    } else if now_current && only_removals {
        "The apps are removed: every file of them is gone, and your settings and saves are untouched.".to_string()
    } else if now_current {
        "Your card is now current: every file is as the update made it.".to_string()
    } else if !verify.mismatches.is_empty() {
        format!(
            "{} file{} not as the update made them: {}.",
            verify.mismatches.len(),
            if verify.mismatches.len() == 1 {
                " is"
            } else {
                "s are"
            },
            verify
                .mismatches
                .iter()
                .take(5)
                .map(|m| m.path.clone())
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        "The files are as the update made them, but some things do not show their new version yet."
            .to_string()
    };
    Ok(CareVerifyView {
        run: record.run.clone(),
        state: record.state.clone(),
        card: format!("card:{label}"),
        verify,
        items,
        now_current,
        summary,
    })
}

/// Re-reads the card and compares it with a run (the newest of the card when `run` is left out): every file against the hash the update
/// wrote, every theme folder, and then the card's status. Read-only.
pub fn care_verify(
    request: &CareVerifyRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareVerifyView> {
    care_verify_with(request, main_label, progress, &care_dirs())
}

pub fn care_verify_with(
    request: &CareVerifyRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareVerifyView> {
    let (card, label) = care_find(main_label, &request.card)?;
    let run_id = match request
        .run
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        Some(run) => run.to_string(),
        None => carewrite::list_runs(dirs, &label)
            .into_iter()
            .find(|r| r.state == "applied")
            .map(|r| r.run)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!("There is no finished update of {label} on this computer to check."),
                )
                .hint("use care_runs to see the runs of this card")
                .safe("Nothing was read or changed.")
            })?,
    };
    let record = carewrite::RunRecord::load(dirs, &run_id).map_err(|message| {
        ApiError::new(ErrorCode::NotFound, message).safe("Nothing was read or changed.")
    })?;
    care_verify_run(&record, &card, &label, main_label, progress)
}

/// One run as shown by `care_runs`.
#[derive(Debug, Clone, Serialize)]
pub struct CareRunsView {
    pub card: String,
    /// The card's runs on this computer, newest first.
    pub runs: Vec<carewrite::RunSummary>,
    /// Runs whose journal is still on the card: they were stopped before they finished.
    pub unfinished: Vec<carewrite::UnfinishedRun>,
}

/// The care runs of one card (read-only): what was applied, whether it can still be undone, and a run that was stopped half way.
pub fn care_runs(request: &CareRunsRequest, main_label: &str) -> ApiResult<CareRunsView> {
    care_runs_with(request, main_label, &care_dirs())
}

pub fn care_runs_with(
    request: &CareRunsRequest,
    main_label: &str,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareRunsView> {
    let (card, label) = care_find(main_label, &request.card)?;
    let looked = care::care_card(&card, &care_time());
    let unfinished = looked
        .mount
        .as_deref()
        .map(|m| carewrite::unfinished_runs(Path::new(m)))
        .unwrap_or_default();
    Ok(CareRunsView {
        card: format!("card:{label}"),
        runs: carewrite::list_runs(dirs, &label),
        unfinished,
    })
}

/// The result of `care_apply`.
#[derive(Debug, Clone, Serialize)]
pub struct CareApplyView {
    pub plan_hash: String,
    pub card: String,
    /// The id to pass to `care_undo` as `confirm`.
    pub undo_id: String,
    pub run: String,
    /// The run finished a stopped earlier run of the same plan.
    pub resumed: bool,
    pub files_written: usize,
    pub files_removed: usize,
    /// Empty folders removed (a card tidy-up).
    pub folders_removed: usize,
    pub themes_switched_off: usize,
    pub bytes_written: u64,
    /// The card re-read after the apply: every file compared, and every item's version.
    pub verify: CareVerifyView,
    /// The emuMMC route of the firmware, applied after the files (present only when the plan had it).
    pub emummc: Option<EmummcApplied>,
    pub summary: String,
}

/// The firmware written into the card's emuMMC by the delta writer, and what was read back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmummcApplied {
    pub target: String,
    pub delta: String,
    /// The saved original bytes: `apply_delta` on this file, with `undo_confirm` as `confirm`, puts the emuMMC back exactly.
    pub undo_file: Option<String>,
    pub undo_confirm: Option<String>,
    pub verified: emmcfw::Verified,
    pub summary: String,
}

fn care_apply_error(error: carewrite::ApplyError) -> ApiError {
    use carewrite::ApplyError as E;
    match error {
        E::Refused { code, message } => {
            let hint = match code {
                "no_space" => "make room on the card (remove something you do not use), then plan again",
                "different_card" => "use the card the plan was made for",
                "unfinished_run" => "finish the stopped update with its own plan, or put the card back with care_undo",
                "stage_unusable" => "build the plan's files again",
                _ => "plan again and show the new plan",
            };
            ApiError::new(ErrorCode::Refused, message)
                .hint(hint)
                .safe("Nothing was written to your card.")
        }
        E::CardChanged { paths } => ApiError::new(
            ErrorCode::ConfirmationRequired,
            format!(
                "The card is not as it was when the plan was made: {} {} changed.",
                paths.iter().take(5).cloned().collect::<Vec<_>>().join(", "),
                if paths.len() == 1 { "was" } else { "were" }
            ),
        )
        .hint("plan again and show the new plan")
        .safe("Nothing was written to your card."),
        E::Failed { run, message, rolled_back } => ApiError::new(ErrorCode::Io, message)
            .hint(if rolled_back {
                "check that the card is plugged in and has room, then plan again".to_string()
            } else {
                format!("run care_apply again with the same plan to finish, or care_undo for run {run} to put the card back")
            })
            .safe(if rolled_back {
                "Your card was put back exactly as it was before this update began."
            } else {
                "Every file that was replaced was saved first, so nothing is lost. The card holds a half finished update."
            }),
        E::Interrupted { run } => ApiError::new(ErrorCode::Cancelled, format!("The update (run {run}) was stopped."))
            .hint(format!("run care_apply again with the same plan to finish, or care_undo for run {run} to put the card back"))
            .safe("Every file that was replaced was saved first, so nothing is lost."),
    }
}

fn care_step_names(saved: &carecurrent::SavedPlan) -> BTreeMap<String, String> {
    let mut names: BTreeMap<String, String> = saved
        .items
        .iter()
        .map(|i| (i.id.clone(), i.name.clone()))
        .collect();
    names.extend(
        saved
            .removals
            .iter()
            .map(|r| (r.id.clone(), r.name.clone())),
    );
    names.insert("themes".to_string(), "Home Menu themes".to_string());
    names.insert("record".to_string(), "the card's record".to_string());
    names
}

fn care_write_event(
    operation: &str,
    step: &carewrite::Step,
    names: &BTreeMap<String, String>,
) -> ProgressEvent {
    let name = step
        .current
        .as_ref()
        .map(|id| names.get(id).cloned().unwrap_or_else(|| id.clone()))
        .unwrap_or_default();
    let message = match step.stage {
        "check" => "Checking the card is as the plan saw it".to_string(),
        "save" => format!("Saving the old files first: {name}"),
        "write" => format!("Putting {name} on the card"),
        "restore" => format!("Putting back {name}"),
        _ => "Finishing and writing the card's record".to_string(),
    };
    ProgressEvent {
        operation: operation.to_string(),
        // The writer's own first step is named apart from the build's `check` (a download being checked, which can be stopped): the writer is
        // never interrupted, and a stage name that says so lets a screen stop offering a Stop button that would be ignored.
        stage: if step.stage == "check" {
            "apply_check".to_string()
        } else {
            step.stage.to_string()
        },
        message,
        done: Some(step.done as u64),
        total: Some(step.total as u64),
        found: Some(BTreeMap::from([
            ("files".to_string(), step.done as u64),
            ("files_total".to_string(), step.total as u64),
        ])),
        discovered: Vec::new(),
    }
}

/// THE writer of "make this card current": applies the staged files through the journal on the card (intent first, the old file saved
/// before each replacement, a temporary name then a rename, one fsynced journal line per file), writes the card's own record, and
/// re-reads the card. Refuses the main card (`guard`) and a card that is not as the plan saw it; a handled error puts the card back at once;
/// a run stopped by a crash is finished by running this again with the same plan, or put back with `care_undo`.
/// Needs the plan's `plan_hash` as `confirm`, and a `care_build` for it.
pub fn care_apply(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareApplyView> {
    care_apply_with(request, main_label, progress, &care_dirs())
}

pub fn care_apply_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareApplyView> {
    care_apply_steps(request, main_label, progress, dirs, &SystemEmummc)
}

fn care_apply_steps(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
    step: &dyn EmummcStep,
) -> ApiResult<CareApplyView> {
    let saved = carecurrent::SavedPlan::load(dirs, request.confirm.trim()).map_err(|message| {
        ApiError::new(ErrorCode::ConfirmationRequired, message)
            .hint("plan, build, then pass the plan's hash as confirm")
    })?;
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let wc = open_writable(&handle)?;
    let stage = carewrite::StageDir::new(dirs.stage_dir(&saved.plan_hash));
    if !stage.manifest_path().is_file() {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            "This plan's files have not been prepared yet.",
        )
        .hint("run care_build with the plan's hash first")
        .safe("Nothing was written to your card."));
    }
    let _guard = OperationGuard::acquire("care_apply")?;
    let names = care_step_names(&saved);
    let outcome = carewrite::apply(&wc, &stage, dirs, &carewrite::Hooks::none(), &mut |step| {
        progress.report(&care_write_event("care_apply", &step, &names))
    })
    .map_err(care_apply_error)?;
    care_progress(progress, "care_apply", "verify", "Checking the card");
    let record = carewrite::RunRecord::load(dirs, &outcome.run).map_err(|message| {
        ApiError::new(ErrorCode::Internal, message)
            .safe("The update was applied; check it with care_verify.")
    })?;
    let verify = care_verify_run(&record, &card, &label, main_label, progress)?;
    // The firmware for a card with an emuMMC goes in LAST, after the start-up files and apps, so a card whose Atmosphere must be updated
    // first never gets the new firmware without it.
    drop(_guard);
    let emummc = emummc_after_files(
        dirs,
        &saved.plan_hash,
        &outcome.run,
        main_label,
        progress,
        step,
    )?;
    let only_tidy = !saved.removals.is_empty()
        && saved.items.is_empty()
        && saved.themes.is_empty()
        && saved.removals.iter().all(|r| r.tidy);
    let summary_files = if only_tidy {
        format!(
            "Done. Tidied up: {} file{} and {} folder{} removed, and every removed file is saved so Undo puts it all back. {}",
            outcome.files_removed,
            if outcome.files_removed == 1 { "" } else { "s" },
            outcome.folders_removed,
            if outcome.folders_removed == 1 {
                ""
            } else {
                "s"
            },
            verify.summary
        )
    } else if !saved.removals.is_empty() && saved.items.is_empty() && saved.themes.is_empty() {
        format!(
            "Done. {} app{} removed ({} file{}), and every removed file is saved so Undo puts {} back. {}",
            saved.removals.len(),
            if saved.removals.len() == 1 { "" } else { "s" },
            outcome.files_removed,
            if outcome.files_removed == 1 { "" } else { "s" },
            if saved.removals.len() == 1 {
                "it"
            } else {
                "them"
            },
            verify.summary
        )
    } else {
        format!(
            "Done. {} file{} put on the card{}{}. {}",
            outcome.files_written,
            if outcome.files_written == 1 { "" } else { "s" },
            if outcome.files_removed > 0 {
                format!(
                    ", {} old file{} removed",
                    outcome.files_removed,
                    if outcome.files_removed == 1 { "" } else { "s" }
                )
            } else {
                String::new()
            },
            if outcome.themes_switched_off > 0 {
                format!(
                    ", {} Home Menu theme{} switched off",
                    outcome.themes_switched_off,
                    if outcome.themes_switched_off == 1 {
                        ""
                    } else {
                        "s"
                    }
                )
            } else {
                String::new()
            },
            verify.summary
        )
    };
    let summary = match &emummc {
        Some(e) => format!("{summary_files} {}", e.summary),
        None => summary_files,
    };
    Ok(CareApplyView {
        plan_hash: saved.plan_hash.clone(),
        card: format!("card:{label}"),
        undo_id: outcome.run.clone(),
        run: outcome.run,
        resumed: outcome.resumed,
        files_written: outcome.files_written,
        files_removed: outcome.files_removed,
        folders_removed: outcome.folders_removed,
        themes_switched_off: outcome.themes_switched_off,
        bytes_written: outcome.bytes_written,
        verify,
        emummc,
        summary,
    })
}

/// The result of `care_undo`.
#[derive(Debug, Clone, Serialize)]
pub struct CareUndoView {
    pub run: String,
    pub card: String,
    /// `undone` (a finished update) or `rolled_back` (one that was stopped before it finished).
    pub state: &'static str,
    pub files_restored: usize,
    pub files_removed: usize,
    /// Folders made again (the empty folders a card tidy-up had removed).
    pub folders_restored: usize,
    pub themes_switched_on: usize,
    /// The run had updated the card's emuMMC and that was put back first (the emuMMC is on its older firmware again).
    pub system_software_put_back: bool,
    pub summary: String,
}

/// Puts a run back exactly: every replaced or removed file from its saved copy (the old bytes are checked), every file the update added
/// removed again, every theme switched back on. Refuses, naming the files, when the card changed since the update. Works for a finished
/// run and for one stopped before it finished. Needs the run id (the `undo_id` of `care_apply`, or from `care_runs`) as `confirm`.
pub fn care_undo(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareUndoView> {
    care_undo_with(request, main_label, progress, &care_dirs())
}

pub fn care_undo_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareUndoView> {
    care_undo_steps(request, main_label, progress, dirs, &SystemEmummc)
}

fn care_undo_steps(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
    step: &dyn EmummcStep,
) -> ApiResult<CareUndoView> {
    let run = request.confirm.trim();
    if run.is_empty() {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            "The run to put back is not named.",
        )
        .hint("pass the undo_id of care_apply (or a run from care_runs) as confirm")
        .safe("Nothing was changed."));
    }
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let wc = open_writable(&handle)?;
    let mut names = BTreeMap::from([
        ("themes".to_string(), "Home Menu themes".to_string()),
        ("record".to_string(), "the card's record".to_string()),
    ]);
    if let Ok(record) = carewrite::RunRecord::load(dirs, run) {
        for step in &record.steps {
            if let (Some(id), Some(name)) = (step["id"].as_str(), step["name"].as_str()) {
                names.insert(id.to_string(), name.to_string());
            }
        }
    }
    // The emuMMC goes back FIRST (when the run changed it), then the card's files; the one operation lock is taken only for the files (the
    // emuMMC writer takes its own).
    let (system_put_back, outcome) = undo_in_order(dirs, run, main_label, progress, step, || {
        let _guard = OperationGuard::acquire("care_undo")?;
        carewrite::undo_run(&wc, dirs, run, &carewrite::Hooks::none(), &mut |step| {
            progress.report(&care_write_event("care_undo", &step, &names))
        })
        .map_err(care_apply_error)
    })?;
    let folders_text = if outcome.folders_restored > 0 {
        format!(
            " {} folder{} made again.",
            outcome.folders_restored,
            if outcome.folders_restored == 1 {
                ""
            } else {
                "s"
            }
        )
    } else {
        String::new()
    };
    let summary = format!(
        "Your card is back as it was: {} file{} restored, {} added file{} removed, {} theme{} switched back on.{}{}",
        outcome.files_restored,
        if outcome.files_restored == 1 { "" } else { "s" },
        outcome.files_removed,
        if outcome.files_removed == 1 { "" } else { "s" },
        outcome.themes_switched_on,
        if outcome.themes_switched_on == 1 {
            ""
        } else {
            "s"
        },
        folders_text,
        if system_put_back {
            " The firmware in the emuMMC is back on its older version."
        } else {
            ""
        },
    );
    Ok(CareUndoView {
        run: outcome.run,
        card: format!("card:{label}"),
        state: outcome.state,
        files_restored: outcome.files_restored,
        files_removed: outcome.files_removed,
        folders_restored: outcome.folders_restored,
        themes_switched_on: outcome.themes_switched_on,
        system_software_put_back: system_put_back,
        summary,
    })
}

// ---------------------------------------------------------------------------------------------
// "Leave this one alone": the card's record remembers it, so My SD stops counting the thing as behind and every plan skips it

/// What `care_leave_alone` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CareLeaveAloneRequest {
    /// `card:LABEL` of the card (never the main card while the product is being tested).
    pub card: String,
    /// `atmosphere`, `hekate`, `system_software` or an app's id as My SD shows it.
    pub item: String,
    /// Stop leaving it alone (the default is to start: leave it alone from now on).
    #[serde(default)]
    pub stop: bool,
    /// Say what would be written and write nothing.
    #[serde(default)]
    pub dry_run: bool,
}

/// The result of `care_leave_alone`.
#[derive(Debug, Clone, Serialize)]
pub struct CareLeaveAloneView {
    pub card: String,
    pub item: String,
    pub name: String,
    pub leave_alone: bool,
    /// False when it already was that way: nothing was written.
    pub changed: bool,
    pub dry_run: bool,
    /// The run id to hand to `care_undo` (None when nothing was written).
    pub undo_id: Option<String>,
    pub summary: String,
}

/// Remembers (or forgets) "leave this one alone" for one thing on a card, in the card's own install record, through the same journaled
/// writer as every other card change: the old record is saved first and `care_undo` puts it back byte for byte. The thing must be on the card
/// (an app that is not there has nothing to leave alone). Never the main card.
pub fn care_leave_alone(
    request: &CareLeaveAloneRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareLeaveAloneView> {
    care_leave_alone_with(request, main_label, progress, &care_dirs())
}

pub fn care_leave_alone_with(
    request: &CareLeaveAloneRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareLeaveAloneView> {
    let leave_alone = !request.stop;
    let wanted = request.item.trim().to_ascii_lowercase();
    if wanted.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Which thing to leave alone is not named.",
        )
        .hint("pass `item`: atmosphere, hekate, system_software or an app's id as My SD shows it")
        .safe("Nothing was changed."));
    }
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let wc = open_writable(&handle)?;
    // The thing must be on the card: the status is read (look only, no network) to name it and to know.
    let view = care_status(
        &CareStatusRequest {
            card: Some(request.card.clone()),
            refresh: false,
            deep: false,
            keys: None,
            firmware_repo: None,
        },
        main_label,
        progress,
    )?;
    let status = view.cards.first().ok_or_else(|| {
        ApiError::new(
            ErrorCode::NotFound,
            "No attached card was found for that name.",
        )
        .safe("Nothing was read or changed.")
    })?;
    let not_on_card = |name: &str| {
        ApiError::refused(format!(
            "{name} is not on this card, so there is nothing to leave alone."
        ))
        .hint("leave alone only what is on the card; install it first if you want it")
        .safe("Nothing was changed.")
    };
    let (id, name) = match wanted.as_str() {
        "atmosphere" | "hekate" => {
            let (item, name) = if wanted == "atmosphere" {
                (&status.start_up.atmosphere, "Atmosphere")
            } else {
                (&status.start_up.hekate, "Hekate")
            };
            if item.status == "not_on_card" {
                return Err(not_on_card(name));
            }
            (wanted.clone(), name.to_string())
        }
        id if id == carefirmware::ITEM_ID => (id.to_string(), carefirmware::ITEM_NAME.to_string()),
        _ => {
            let app = status
                .apps
                .items
                .iter()
                .find(|a| a.id.eq_ignore_ascii_case(&wanted))
                .ok_or_else(|| {
                    ApiError::new(
                        ErrorCode::NotFound,
                        format!("\"{}\" is not something this app knows on the card.", request.item.trim()),
                    )
                    .hint("pick it from the list on the My SD page (the `id` of an app in care_status)")
                    .safe("Nothing was changed.")
                })?;
            if app.installed.is_none() {
                return Err(not_on_card(&app.name));
            }
            (app.id.clone(), app.name.clone())
        }
    };
    let full = cardrecord::read_full_record(wc.root());
    if full.state == "newer_format" || full.state == "unreadable" || full.state == "too_large" {
        return Err(ApiError::refused(format!(
            "The record on {label} cannot be changed: it {}.",
            if full.state == "newer_format" {
                "was written by a newer version of this app"
            } else {
                "could not be read"
            }
        ))
        .hint("update this app, or look at the card's install record by hand, then try again")
        .safe("Nothing was changed."));
    }
    let record = full.record.clone().unwrap_or_default();
    let verb = if leave_alone {
        "leave alone"
    } else {
        "stop leaving alone"
    };
    let Some(next) = cardrecord::with_left_alone(&record, &id, leave_alone) else {
        return Ok(CareLeaveAloneView {
            card: format!("card:{label}"),
            item: id,
            name: name.clone(),
            leave_alone,
            changed: false,
            dry_run: request.dry_run,
            undo_id: None,
            summary: if leave_alone {
                format!("{name} is already being left alone. Nothing was changed.")
            } else {
                format!("{name} was not being left alone. Nothing was changed.")
            },
        });
    };
    if request.dry_run {
        return Ok(CareLeaveAloneView {
            card: format!("card:{label}"),
            item: id,
            name: name.clone(),
            leave_alone,
            changed: false,
            dry_run: true,
            undo_id: None,
            summary: format!(
                "Would {verb} {name}: only the card's install record would change (one small file, saved first so it can be put back). Nothing was written."
            ),
        });
    }
    let stage = carestage::stage_leave_alone(
        wc.root(),
        &handle.identity,
        dirs,
        &next,
        &carestage::LeaveAloneChange {
            item: &id,
            name: &name,
            leave_alone,
        },
        &care_time(),
    )
    .map_err(|m| ApiError::new(ErrorCode::Io, m).safe("Nothing was written to your card."))?;
    let _guard = OperationGuard::acquire("care_leave_alone")?;
    let names = BTreeMap::from([(id.clone(), name.clone())]);
    let outcome = carewrite::apply(&wc, &stage, dirs, &carewrite::Hooks::none(), &mut |step| {
        progress.report(&care_write_event("care_leave_alone", &step, &names))
    })
    .map_err(care_apply_error)?;
    Ok(CareLeaveAloneView {
        card: format!("card:{label}"),
        item: id,
        name: name.clone(),
        leave_alone,
        changed: true,
        dry_run: false,
        undo_id: Some(outcome.run),
        summary: if leave_alone {
            format!(
                "{name} will be left alone: it is not counted as behind and \"Make this card current\" skips it until you say otherwise. Undo puts the card's record back."
            )
        } else {
            format!(
                "{name} is no longer left alone: it is counted again and \"Make this card current\" includes it. Undo puts the card's record back."
            )
        },
    })
}

// ---------------------------------------------------------------------------------------------
// The boot menu: Hekate's entries in plain words, and one change at a time (plan, apply, undo)

/// What `boot_menu_status` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BootMenuStatusRequest {
    /// `card:LABEL` of the card.
    pub card: String,
}

/// What `boot_menu_plan` is asked: the card and ONE change (`action` and its arguments, flat).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootMenuPlanRequest {
    pub card: String,
    #[serde(flatten)]
    pub change: bootmenu::BootChange,
}

/// The result of `boot_menu_status`.
#[derive(Debug, Clone, Serialize)]
pub struct BootMenuStatusView {
    pub card: String,
    pub is_main: bool,
    /// This app may change the card (never the main card while the product is being tested).
    pub writable: bool,
    pub writable_reason: Option<&'static str>,
    #[serde(flatten)]
    pub status: bootmenu::BootStatus,
}

/// The card's folder and what the care status knows about its emuMMC and Atmosphere, in the shape the boot menu takes.
fn boot_card_info(
    card: &cards::Card,
    label: &str,
) -> ApiResult<(care::CareCard, bootmenu::CardInfo)> {
    let looked = care::care_card(card, &care_time());
    let mount = looked
        .mount
        .clone()
        .ok_or_else(|| care_not_mounted(label))?;
    let mut info = bootmenu::CardInfo {
        root: PathBuf::from(mount),
        ..Default::default()
    };
    if let Some(facts) = &looked.facts {
        info.emummc = facts.emummc.kind.map(str::to_string);
        info.emummc_usable = !facts.emummc.can.is_empty();
        info.emummc_enabled = facts.emummc.enabled;
        info.emummc_problem = facts.emummc.problem.map(str::to_string);
        info.package3 = facts.atmosphere.package3;
        info.atmosphere = facts.atmosphere.version.map(|v| v.to_string());
    }
    Ok((looked, info))
}

/// Reads a card's boot menu: every entry of `bootloader/hekate_ipl.ini` and `bootloader/ini/*.ini` in plain words (what it starts, whether it
/// starts by itself, whether the files it points to are there, whether the card has the emuMMC it asks for), the waiting time, the pictures the
/// card has and the three ways to add an entry. Read-only; a card with no Hekate is a calm explanation, not an error.
pub fn boot_menu_status(
    request: &BootMenuStatusRequest,
    main_label: &str,
) -> ApiResult<BootMenuStatusView> {
    let (card, label) = care_find(main_label, &request.card)?;
    let (looked, info) = boot_card_info(&card, &label)?;
    Ok(BootMenuStatusView {
        card: format!("card:{label}"),
        is_main: looked.is_main,
        writable: looked.writable,
        writable_reason: looked.writable_reason,
        status: bootmenu::status(&info),
    })
}

/// The result of `boot_menu_plan`.
#[derive(Debug, Clone, Serialize)]
pub struct BootMenuPlanView {
    pub card: String,
    /// What `boot_menu_apply` needs as `confirm` (empty when the change cannot be made or changes nothing).
    pub plan_hash: String,
    pub executable: bool,
    /// What Undo does, said before.
    pub undo: String,
    #[serde(flatten)]
    pub plan: bootmenu::PlanCore,
}

/// Plans ONE change to the boot menu (`action`: add, rename, caption, move_up, move_down, set_default, clear_default, wait, icon, remove).
/// Read-only: the files are read and the new text computed; the plan is kept on this computer under its hash. Says in plain words what will
/// change, what stays exactly as it is, the warnings (the original firmware entry can burn fuses) and the refusals in three parts.
pub fn boot_menu_plan(
    request: &BootMenuPlanRequest,
    main_label: &str,
) -> ApiResult<BootMenuPlanView> {
    boot_menu_plan_with(request, main_label, &care_dirs())
}

pub fn boot_menu_plan_with(
    request: &BootMenuPlanRequest,
    main_label: &str,
    dirs: &carewrite::CareDirs,
) -> ApiResult<BootMenuPlanView> {
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    // The main card and a card that is not a Switch card are refused here too: there is nothing to plan for a card this app may not change.
    open_writable(&handle)?;
    let (_, info) = boot_card_info(&card, &label)?;
    let plan = bootmenu::plan_change(&info, &request.change);
    let executable = plan.executable();
    let mut hash = String::new();
    if executable {
        hash = bootmenu::plan_hash(&handle.identity, &request.change, &plan.files);
        bootmenu::SavedBootPlan {
            version: 1,
            plan_hash: hash.clone(),
            card: handle.identity.clone(),
            change: request.change.clone(),
            created_at: care_time(),
            files: plan.files.iter().map(bootmenu::SavedFile::of).collect(),
        }
        .save(&dirs.plans_root)
        .map_err(|message| {
            ApiError::new(ErrorCode::Io, message).safe("Nothing was changed on your card.")
        })?;
    }
    Ok(BootMenuPlanView {
        card: format!("card:{label}"),
        plan_hash: hash,
        executable,
        undo: "Undo puts the menu file back exactly as it is now, byte for byte.".to_string(),
        plan,
    })
}

/// The result of `boot_menu_apply`.
#[derive(Debug, Clone, Serialize)]
pub struct BootMenuApplyView {
    pub plan_hash: String,
    pub card: String,
    /// The id to pass to `boot_menu_undo` as `confirm`.
    pub undo_id: String,
    pub run: String,
    pub resumed: bool,
    pub files_written: usize,
    pub bytes_written: u64,
    /// The files read back from the card: each one's hash against what the plan promised, and that every line the plan did not mean to
    /// change is byte for byte what it was.
    pub verified: bootmenu::BootVerify,
    /// The menu as it is now.
    pub status: bootmenu::BootStatus,
    pub summary: String,
}

fn boot_plan_error(note: &bootmenu::Note) -> ApiError {
    ApiError::refused(note.what_happened.clone())
        .hint(note.what_to_do.clone())
        .safe(note.still_safe.clone())
}

/// Writes the plan's files through the one card writer (the journal, the old file saved first, a temporary name then a rename, an undo record)
/// and reads them back. `confirm` is the plan's `plan_hash`. The plan is made again first and must give the same hash: a card that changed
/// since the plan (a file edited, the emuMMC gone) is refused and nothing is written. A run that was stopped is finished from its own plan.
/// Never the main card.
pub fn boot_menu_apply(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<BootMenuApplyView> {
    boot_menu_apply_with(request, main_label, progress, &care_dirs())
}

pub fn boot_menu_apply_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<BootMenuApplyView> {
    let saved = bootmenu::SavedBootPlan::load(&dirs.plans_root, request.confirm.trim()).map_err(
        |message| {
            ApiError::new(ErrorCode::ConfirmationRequired, message)
                .hint("plan the change first, then pass the plan's hash as confirm")
                .safe("Nothing was written to your card.")
        },
    )?;
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let wc = open_writable(&handle)?;
    let (_, info) = boot_card_info(&card, &label)?;
    let stopped = carewrite::unfinished_runs(wc.root())
        .iter()
        .any(|u| u.plan_hash == saved.plan_hash);
    let files: Vec<bootmenu::FileEdit> = if stopped {
        saved.files.iter().map(bootmenu::SavedFile::edit).collect()
    } else {
        let plan = bootmenu::plan_change(&info, &saved.change);
        if let Some(refusal) = plan.refusals.first() {
            return Err(boot_plan_error(refusal));
        }
        if bootmenu::plan_hash(&handle.identity, &saved.change, &plan.files) != saved.plan_hash {
            return Err(ApiError::new(
                ErrorCode::ConfirmationRequired,
                "The card's start-up menu is not as it was when the plan was made.",
            )
            .hint("plan the change again and show the new plan")
            .safe("Nothing was written to your card."));
        }
        plan.files
    };
    if files.is_empty() {
        return Err(ApiError::refused("This plan changes nothing.")
            .hint("pick a change that differs from what the menu has now")
            .safe("Nothing was written to your card."));
    }
    let stage = carewrite::StageDir::new(dirs.stage_dir(&saved.plan_hash));
    bootmenu::build_stage(
        &stage,
        &handle.identity,
        &saved.plan_hash,
        &files,
        &care_time(),
    )
    .map_err(|m| ApiError::new(ErrorCode::Io, m).safe("Nothing was written to your card."))?;
    let _guard = OperationGuard::acquire("boot_menu_apply")?;
    let names = BTreeMap::from([(bootmenu::ITEM_ID.to_string(), "the boot menu".to_string())]);
    let outcome = carewrite::apply(&wc, &stage, dirs, &carewrite::Hooks::none(), &mut |step| {
        progress.report(&care_write_event("boot_menu_apply", &step, &names))
    })
    .map_err(care_apply_error)?;
    care_progress(
        progress,
        "boot_menu_apply",
        "verify",
        "Reading the menu back",
    );
    let verified = bootmenu::verify_files(wc.root(), &files);
    let (_, after_info) = boot_card_info(&card, &label)?;
    let status = bootmenu::status(&after_info);
    let summary = if verified.ok && verified.unknown_content_preserved {
        format!(
            "Done. {} read back from the card exactly as planned; {} line{} you did not touch are exactly as they were.",
            if files.len() == 1 {
                "The menu file was".to_string()
            } else {
                format!("{} menu files were", files.len())
            },
            verified.lines_kept,
            if verified.lines_kept == 1 { "" } else { "s" },
        )
    } else {
        "The menu was written, but reading it back did not match the plan; use Undo to put it back exactly.".to_string()
    };
    Ok(BootMenuApplyView {
        plan_hash: saved.plan_hash,
        card: format!("card:{label}"),
        undo_id: outcome.run.clone(),
        run: outcome.run,
        resumed: outcome.resumed,
        files_written: outcome.files_written,
        bytes_written: outcome.bytes_written,
        verified,
        status,
        summary,
    })
}

/// The result of `boot_menu_undo`.
#[derive(Debug, Clone, Serialize)]
pub struct BootMenuUndoView {
    #[serde(flatten)]
    pub undone: CareUndoView,
    pub status: bootmenu::BootStatus,
}

/// Puts a boot menu change back exactly: the saved old file returns byte for byte (a file the change made is removed), refusing and naming the
/// file when the card changed after it. `confirm` is the run id (`undo_id`). Never the main card.
pub fn boot_menu_undo(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<BootMenuUndoView> {
    boot_menu_undo_with(request, main_label, progress, &care_dirs())
}

pub fn boot_menu_undo_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<BootMenuUndoView> {
    let run = request.confirm.trim();
    if let Ok(record) = carewrite::RunRecord::load(dirs, run)
        && !record.plan_hash.starts_with("boot-")
    {
        return Err(
            ApiError::refused("That run was not a change to the boot menu.")
                .hint("use care_undo for it")
                .safe("Nothing was changed."),
        );
    }
    let undone = care_undo_with(request, main_label, progress, dirs)?;
    let (card, label) = care_find(main_label, &request.card)?;
    let (_, info) = boot_card_info(&card, &label)?;
    Ok(BootMenuUndoView {
        undone,
        status: bootmenu::status(&info),
    })
}

// ---------------------------------------------------------------------------------------------
// Firmware, one command: `firmware_place`

/// What `firmware_place` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FirmwarePlaceRequest {
    /// `card:LABEL` of the card (never the main card while the product is being tested).
    pub card: String,
    /// Approve emptying the card's `firmware/` folder when it is not empty: every file in it is saved first and removed, and Undo puts each
    /// one back exactly. Without it a folder that holds anything is refused, in three parts, and nothing is written.
    #[serde(default)]
    pub overwrite: bool,
    /// Say what would happen and write nothing (no download of the system update either).
    #[serde(default)]
    pub dry_run: bool,
    /// Do not use the network: the newest versions come from the last saved answers and the proven download must already be on this computer.
    #[serde(default)]
    pub offline: bool,
}

/// The result of `firmware_place`.
#[derive(Debug, Clone, Serialize)]
pub struct FirmwarePlaceView {
    pub card: String,
    /// `placed` (the files are on the card, checked), `planned` (a dry run: nothing was written), `needs_approval` (a dry run that found a
    /// folder that is not empty: the plan is what would happen with `overwrite`) or `nothing_to_do` (the card already has it).
    pub outcome: &'static str,
    pub dry_run: bool,
    pub version: Option<String>,
    /// What this will do (or did), in one line, said before anything is written.
    pub plan_line: String,
    /// What the card's firmware folder held before.
    pub folder: carefirmware::FolderFacts,
    /// The folder held something and the person approved emptying it.
    pub emptied_existing: bool,
    /// `needs_approval` only: why, in the three plain parts.
    pub approval: Option<carecurrent::PlanNote>,
    /// Why there is nothing to do (`nothing_to_do` only).
    pub reason: Option<carecurrent::PlanNote>,
    /// The plan (always present except for `nothing_to_do`): the steps, sizes, themes, warnings and the Daybreak steps.
    pub plan: Option<carecurrent::CarePlan>,
    /// `placed` only: what the writer did, and the card re-read afterwards.
    pub applied: Option<CareApplyView>,
    /// The id that puts it all back (`care_undo`, `care-undo`).
    pub undo_id: Option<String>,
    pub summary: String,
    pub next: String,
}

fn plan_note_error(note: &carecurrent::PlanNote) -> ApiError {
    ApiError::refused(note.what_happened.clone())
        .hint(note.what_to_do.clone())
        .safe(note.still_safe.clone())
}

fn firmware_plan_line(
    plan: &carecurrent::CarePlan,
    card: &str,
    folder: &carefirmware::FolderFacts,
) -> String {
    let Some(firmware) = &plan.firmware else {
        return plan.sentence.text.clone();
    };
    let mut line = format!(
        "Put firmware {} (verified, about {}) in the firmware folder of {card}",
        firmware.version,
        firmware.bytes.map_or_else(
            || "its size is not known yet".to_string(),
            |b| format!("{:.0} MB", b as f64 / 1_000_000.0)
        ),
    );
    if firmware.empties_folder {
        line.push_str(&format!(
            ", after emptying it: its {} file{} ({:.0} MB) are saved first and removed, and Undo puts each back exactly",
            firmware.replaces_files,
            if firmware.replaces_files == 1 { "" } else { "s" },
            folder.all_bytes as f64 / 1_000_000.0
        ));
    }
    if !plan.themes.is_empty() {
        line.push_str(&format!(
            "; {} Home Menu theme{} are switched off first (kept, reversible)",
            plan.themes.len(),
            if plan.themes.len() == 1 { " is" } else { "s" }
        ));
    }
    line.push_str(". Nothing on the console changes until you run Daybreak.");
    line
}

/// Puts the newest firmware that the latest Atmosphere and Hekate both support in a card's `firmware/` folder (the folder Daybreak
/// installs from), as ONE command: it finds the version, plans, downloads and proves it, builds, applies through the journaled, undoable
/// writer and re-reads the card. An empty or absent folder runs straight through; a folder that holds anything is refused unless
/// `overwrite` approves emptying it (every file saved first, Undo restores them). `dry_run` only says what would happen. Never the main card.
pub fn firmware_place(
    request: &FirmwarePlaceRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<FirmwarePlaceView> {
    firmware_place_with(request, main_label, progress, &care_dirs())
}

pub fn firmware_place_with(
    request: &FirmwarePlaceRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<FirmwarePlaceView> {
    let plan_of = |replace: bool| {
        care_plan_with(
            &CarePlanRequest {
                card: request.card.clone(),
                refresh: !request.offline,
                options: carecurrent::PlanOptions {
                    items: Some(vec![carefirmware::ITEM_ID.to_string()]),
                    replace_firmware_folder: replace,
                    // This command IS the Daybreak route, whatever the card has besides (a card with an emuMMC takes `emummc_firmware`).
                    system_route: Some("folder".to_string()),
                    ..Default::default()
                },
            },
            main_label,
            progress,
            dirs,
        )
    };
    let mut plan = plan_of(request.overwrite)?;
    let (card, label) = care_find(main_label, &request.card)?;
    let root = care_handle(&card, &label)?.mount;
    let folder = carefirmware::folder_facts(&root);
    let card_ref = format!("card:{label}");
    let mut approval: Option<carecurrent::PlanNote> = None;
    if plan.firmware.is_none() {
        let note = plan
            .left_out
            .iter()
            .find(|n| n.item.as_deref() == Some(carefirmware::ITEM_ID))
            .cloned();
        match note {
            Some(n) if matches!(n.code.as_str(), "already_current" | "already_placed") => {
                let summary = format!("{} {}", n.what_happened, n.what_to_do);
                return Ok(FirmwarePlaceView {
                    card: card_ref,
                    outcome: "nothing_to_do",
                    dry_run: request.dry_run,
                    version: None,
                    plan_line: n.what_happened.clone(),
                    folder,
                    emptied_existing: false,
                    approval: None,
                    reason: Some(n),
                    plan: Some(plan),
                    applied: None,
                    undo_id: None,
                    summary,
                    next: "Nothing was changed.".to_string(),
                });
            }
            Some(n) if n.code == "firmware_folder_not_empty" => {
                if !request.dry_run {
                    return Err(plan_note_error(&n));
                }
                // A preview says what would happen with the person's approval, and that the approval is needed.
                plan = plan_of(true)?;
                approval = Some(n);
            }
            Some(n) => return Err(plan_note_error(&n)),
            None => {
                if let Some(refusal) = plan.refusals.first() {
                    return Err(plan_note_error(refusal));
                }
                return Err(ApiError::refused(
                    "There is no firmware to put on this card right now.",
                )
                .hint(
                    "look again while this computer is online (leave out offline), then try again",
                )
                .safe("Nothing was changed."));
            }
        }
    }
    if let Some(refusal) = plan.refusals.first() {
        return Err(plan_note_error(refusal));
    }
    let version = plan.firmware.as_ref().map(|f| f.version.clone());
    let emptied = plan.firmware.as_ref().is_some_and(|f| f.empties_folder);
    let plan_line = firmware_plan_line(&plan, &card_ref, &folder);
    care_progress(progress, "firmware_place", "plan", &plan_line);
    if request.dry_run {
        let (outcome, next) = if approval.is_some() {
            (
                "needs_approval",
                "The firmware folder is not empty. To go on, approve emptying it (--force, overwrite, or the confirm in the app); nothing was changed.",
            )
        } else {
            (
                "planned",
                "Nothing was changed. Run it again without the preview to do this.",
            )
        };
        return Ok(FirmwarePlaceView {
            card: card_ref,
            outcome,
            dry_run: true,
            version,
            summary: plan_line.clone(),
            plan_line,
            folder,
            emptied_existing: emptied,
            approval,
            reason: None,
            plan: Some(plan),
            applied: None,
            undo_id: None,
            next: next.to_string(),
        });
    }
    let confirm = CareConfirmRequest {
        card: request.card.clone(),
        confirm: plan.plan_hash.clone(),
        offline: request.offline,
    };
    care_build_with(&confirm, main_label, progress, dirs)?;
    let applied = care_apply_with(&confirm, main_label, progress, dirs)?;
    Ok(FirmwarePlaceView {
        card: card_ref,
        outcome: "placed",
        dry_run: false,
        version,
        plan_line,
        folder,
        emptied_existing: emptied,
        approval: None,
        reason: None,
        undo_id: Some(applied.undo_id.clone()),
        summary: applied.summary.clone(),
        plan: Some(plan),
        applied: Some(applied),
        next: "Put the card in the console, open Daybreak from the homebrew menu and choose Install; the plan lists the steps. Undo puts the card's folder back as it was.".to_string(),
    })
}

// ---------------------------------------------------------------------------------------------
// Firmware: fetch and prove (writes only on this computer)

/// What `firmware_fetch` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FirmwareFetchRequest {
    /// The version to fetch (`x.y.z`). Left out: the newest verified one that the latest Atmosphere and Hekate both support.
    #[serde(default)]
    pub version: Option<String>,
    /// A card (`card:LABEL`) to check the room against. It is only read: nothing is written to it.
    #[serde(default)]
    pub card: Option<String>,
    /// Look again first: ask the online sources for the newest versions and checksums.
    #[serde(default)]
    pub refresh: bool,
    /// The version being fetched, to confirm it (the download is hundreds of megabytes).
    #[serde(default)]
    pub confirm: String,
    /// Do not use the network (the file must already be on this computer, proven).
    #[serde(default)]
    pub offline: bool,
    /// The firmware source as `owner/name` (the project's earlier source when empty).
    #[serde(default)]
    pub firmware_repo: Option<String>,
}

/// The result of `firmware_fetch`: the download kept on this computer and the checks it passed.
#[derive(Debug, Clone, Serialize)]
pub struct FirmwareFetchView {
    pub version: String,
    pub asset: String,
    /// The release feed it came from (`owner/name`) and the host it was downloaded from.
    pub repo: String,
    pub host: String,
    /// The archive's size and SHA-256 (equal to what the host published).
    pub bytes: u64,
    pub sha256: String,
    /// Where the proven archive is kept on this computer.
    pub path: String,
    /// It was on this computer already, so nothing was downloaded again.
    pub reused: bool,
    pub files: usize,
    pub nca_files: usize,
    pub meta_files: usize,
    /// What it unpacks to.
    pub unpacked_bytes: u64,
    /// The four checks (`checksum`, `archive`, `contents`, `space`); a refusal is an error, never a failed check in a result.
    pub checks: Vec<carefirmware::Check>,
    pub card: Option<String>,
    pub free_bytes: Option<u64>,
    /// The most Atmosphere and Hekate support (what the version was held to).
    pub wanted: Option<String>,
    pub summary: String,
    /// What to do next, in words.
    pub next: String,
}

/// Downloads a system update from the firmware source (or reuses the proven copy already on this computer) and proves it: the SHA-256 GitHub
/// published, the whole zip, its contents (only system update files, no key or private console file, every file's own hash) and the room on a card
/// when one is named. A release that fails any check is refused and thrown away. Writes only in this computer's downloads folder; no card is
/// written. Putting it on a card is part of `care_plan` (`only: ["system_software"]`), `care_build` and `care_apply`.
pub fn firmware_fetch(
    request: &FirmwareFetchRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<FirmwareFetchView> {
    firmware_fetch_with(request, main_label, progress, &care_dirs())
}

pub fn firmware_fetch_with(
    request: &FirmwareFetchRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<FirmwareFetchView> {
    use super::fwverdict::Hos;
    let latest = care_latest(request.refresh, request.firmware_repo.as_deref())?;
    let verdict = care::firmware_latest(&latest, &care_time());
    let wanted_text = verdict.wanted.map(|v| v.to_string());
    // The version asked for: `version`, else the one `confirm` names, else the recommended one (which then still has to be confirmed).
    let asked = request
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| Some(request.confirm.trim()).filter(|c| Hos::parse(c).is_some()));
    let chosen: Hos = match asked {
        Some(text) => Hos::parse(text).ok_or_else(|| {
            ApiError::new(
                ErrorCode::InvalidArgument,
                format!("\"{text}\" is not a firmware version."),
            )
            .hint("use a version such as 23.5.0, or leave the version out for the newest one that fits")
            .safe("Nothing was downloaded.")
        })?,
        None => verdict.recommended.ok_or_else(|| {
            ApiError::refused(
                "There is no verified copy of the firmware that the latest Atmosphere and Hekate both support: it was not looked up yet, or the firmware source does not have it with a published checksum.",
            )
            .hint("run it again with refresh while this computer is online")
            .safe("Nothing was downloaded.")
        })?,
    };
    if let Some(wanted) = verdict.wanted
        && chosen > wanted
    {
        return Err(ApiError::refused(format!(
            "Firmware {chosen} is newer than the newest one Atmosphere and Hekate support ({wanted}), so it is not offered."
        ))
        .hint(format!("use {wanted} or an older version, or wait for Atmosphere and Hekate to support {chosen}"))
        .safe("Nothing was downloaded."));
    }
    let release = latest
        .catalog
        .as_ref()
        .and_then(|list| {
            list.iter()
                .find(|r| Hos::parse(&r.version) == Some(chosen))
                .cloned()
        })
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("The firmware source does not list firmware {chosen}."),
            )
            .hint("run it again with refresh while this computer is online, or choose another version")
            .safe("Nothing was downloaded.")
        })?;
    let spec = carefirmware::spec_of(&release).map_err(|problem| {
        ApiError::refused(format!(
            "Firmware {chosen} cannot be used: {}.",
            problem.message
        ))
        .hint("choose a version that has a published checksum")
        .safe("Nothing was downloaded.")
    })?;
    if request.confirm.trim() != chosen.to_string() {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            format!(
                "This would download firmware {chosen} ({}) from {} and keep it on this computer after checking it.",
                release
                    .size
                    .map_or_else(|| "size not published".to_string(), |b| format!("{:.1} MB", b as f64 / 1_000_000.0)),
                spec.host()
            ),
        )
        .hint(format!("run it again with confirm \"{chosen}\" to download and check it"))
        .safe("Nothing was downloaded or changed."));
    }
    let (card_ref, free_bytes) = match request
        .card
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        Some(reference) => {
            let (card, label) = care_find(main_label, reference)?;
            let looked = care::care_card(&card, &care_time());
            (Some(format!("card:{label}")), looked.free_bytes)
        }
        None => (None, None),
    };
    let _guard = OperationGuard::acquire("firmware_fetch")?;
    let sources = carestage::NetSources::new(care_releases_path(), false)
        .map(|s| s.allow_downloads(!request.offline))
        .map_err(|message| {
            ApiError::new(
                ErrorCode::Io,
                format!("the download could not start: {message}"),
            )
            .safe("Nothing was downloaded.")
        })?;
    let fetched = carefirmware::fetch_and_verify(
        &sources,
        &spec,
        &dirs.downloads_root,
        free_bytes,
        &|| progress.is_cancelled(),
        &mut |event| progress.report(&care_stage_event("firmware_fetch", &event)),
    )
    .map_err(care_stage_error)?;
    let layout = &fetched.layout;
    let summary = format!(
        "Firmware {chosen} is on this computer and passed every check: {} files ({} bytes) from {}.",
        layout.entries.len(),
        layout.total_bytes,
        spec.host()
    );
    Ok(FirmwareFetchView {
        version: chosen.to_string(),
        asset: spec.name.clone(),
        repo: latest.firmware_repo.clone(),
        host: spec.host(),
        bytes: fetched.proven.blob.size,
        sha256: fetched.proven.blob.sha256.clone(),
        path: fetched.proven.path.display().to_string(),
        reused: fetched.proven.reused,
        files: layout.entries.len(),
        nca_files: layout.nca_files,
        meta_files: layout.meta_files,
        unpacked_bytes: layout.total_bytes,
        checks: fetched.checks.clone(),
        card: card_ref,
        free_bytes,
        wanted: wanted_text,
        summary,
        next: "To put it on a card, plan it with care_plan (only: [\"system_software\"]), then care_build and care_apply with the plan_hash; the console is updated afterwards with Daybreak.".to_string(),
    })
}

// ---------------------------------------------------------------------------------------------
// Firmware into the card's emuMMC, offline, through the delta writer (`core::emmcfw`)

/// What `emummc_firmware` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmummcFirmwareRequest {
    /// `card:LABEL` of the card (never the main card while the product is being tested), or the path of a COPY of an emuMMC image file.
    pub card: String,
    /// prod.keys (found by itself when left out: the keys folder, the card, `~/.switch`).
    #[serde(default)]
    pub keys: Option<String>,
    /// Byte offset of the GPP (found from `emummc.ini` for a card; 25165824 for an image file).
    #[serde(default)]
    pub base_offset: Option<u64>,
    /// An unpacked system update folder (the `.nca` files) to use instead of the verified download (labs and tests).
    #[serde(default)]
    pub firmware_dir: Option<String>,
    /// Say what would happen and write nothing to the card.
    #[serde(default)]
    pub dry_run: bool,
    /// Do not use the network: the newest versions come from the last saved answers and the proven download must already be on this computer.
    #[serde(default)]
    pub offline: bool,
    /// The version being installed, said back after the plan showed it (needed to write).
    #[serde(default)]
    pub confirm: String,
}

/// The result of `emummc_firmware`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcFirmwareView {
    pub card: String,
    /// `applied` (written, checked), `planned` (a dry run: nothing was written) or `nothing_to_do` (the emuMMC already runs the target version: a success, nothing written).
    pub outcome: &'static str,
    pub dry_run: bool,
    pub installed: Option<String>,
    pub target: String,
    /// The boot image packages this emuMMC uses, found from the emuMMC itself (hex title ids), and how.
    pub boot_normal: String,
    pub boot_safe: String,
    pub boot_notes: Vec<String>,
    pub plan: fwinstall::PlanReport,
    /// What this will do, in one line, said before anything is written.
    pub plan_line: String,
    /// What to know before it is written.
    pub warning: String,
    pub delta: Option<String>,
    pub ranges: Option<usize>,
    pub bytes: Option<u64>,
    /// The saved original bytes; applying it (`apply_delta`, with `undo_confirm` as `confirm`) puts the emuMMC back exactly.
    pub undo_file: Option<String>,
    pub undo_confirm: Option<String>,
    pub verified: Option<emmcfw::Verified>,
    pub summary: String,
    pub next: String,
}

fn emmc_refusal(refusal: emmcfw::Refusal) -> ApiError {
    ApiError::refused(refusal.what_happened)
        .hint(refusal.what_to_do)
        .safe(refusal.still_safe)
}

const EMUMMC_WARNING: &str = "This changes the card's emuMMC (its own copy of the firmware), never the console's real system storage. Before anything is written, the original bytes of every area it changes are saved to an undo file, so a bad install can be put back exactly; applying that undo file restores the emuMMC. Keep your own backup image of the emuMMC as well.";

/// The unpacked, proven system update the install works from: the folder given, or the newest version that Atmosphere and Hekate both support,
/// downloaded and proven (the four checks) and unpacked on this computer. Returns (folder, the version asked for when it was looked up).
fn emmc_firmware_folder(
    request: &EmummcFirmwareRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<PathBuf> {
    if let Some(dir) = request.firmware_dir.as_deref().filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let latest = care_latest(!request.offline, None)?;
    let verdict = care::firmware_latest(&latest, &care_time());
    let version = verdict.recommended.ok_or_else(|| {
        ApiError::refused(
            "There is no verified copy of the firmware that the latest Atmosphere and Hekate both support: it was not looked up yet, or the firmware source does not have it with a published checksum.",
        )
        .hint("run it again while this computer is online")
        .safe("Nothing was downloaded or changed.")
    })?;
    care_progress(
        progress,
        "emummc_firmware",
        "plan",
        &format!("Getting firmware {version} ready (downloaded and checked on this computer)"),
    );
    let fetched = firmware_fetch_with(
        &FirmwareFetchRequest {
            version: Some(version.to_string()),
            card: None,
            refresh: false,
            confirm: version.to_string(),
            offline: request.offline,
            firmware_repo: None,
        },
        main_label,
        progress,
        dirs,
    )?;
    let zip = PathBuf::from(&fetched.path);
    let layout = carefirmware::read_layout(&zip)
        .map_err(|p| care_stage_error(p.into_stage(carefirmware::ITEM_ID)))?;
    let stage = carewrite::StageDir::new(dirs.stage_root.join(format!("emmcfw-{version}")));
    stage
        .reset()
        .map_err(|e| ApiError::new(ErrorCode::Io, e).safe("Nothing was written to your card."))?;
    carefirmware::stage_files(
        &zip,
        &layout,
        &stage,
        &|| progress.is_cancelled(),
        &mut |_| {},
    )
    .map_err(|p| care_stage_error(p.into_stage(carefirmware::ITEM_ID)))?;
    Ok(stage.files_root().join(carefirmware::FOLDER))
}

/// Installs the newest firmware that Atmosphere and Hekate both support into a card's emuMMC, offline, through the delta writer: the
/// proven install writes (`firmware-install`) run on a copy-on-write overlay over the card, the changed pages become a delta file, and the one card
/// writer (`delta-apply`: label and identity checks, every range's old bytes, an undo file first, read-back) applies it. The hardware generation is
/// discovered from the emuMMC itself and refused when it cannot be proven. `dry_run` only says what would happen. A real run needs `confirm` (the
/// version). Never the main card.
pub fn emummc_firmware(
    request: &EmummcFirmwareRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<EmummcFirmwareView> {
    emummc_firmware_with(request, main_label, progress, &care_dirs(), &SystemWriter)
}

pub fn emummc_firmware_with(
    request: &EmummcFirmwareRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
    writer: &dyn CardWriter,
) -> ApiResult<EmummcFirmwareView> {
    if !cfg!(any(target_os = "linux", windows, target_os = "macos")) {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "writing a card is supported on Linux, Windows and macOS only",
        ));
    }
    let target = resolve_target(
        &TargetSpec {
            image: request.card.clone(),
            base_offset: request.base_offset,
            keys: request.keys.clone(),
            sd_root: None,
        },
        main_label,
    )?;
    if !request.dry_run
        && let Some(label) = target.label.as_deref()
        && guard::refuses_label(label, main_label)
    {
        return Err(ApiError::refused(format!(
            "{label} is the main card, and this app does not change it while it is being tested."
        ))
        .hint("choose a test card; the main card is shown look-only")
        .safe("Nothing was changed, and your main card is exactly as it was."));
    }
    let keys = target.keys()?;
    let fw_dir = emmc_firmware_folder(request, main_label, progress, dirs)?;
    let work = std::env::temp_dir();
    let tag = format!(
        "{}-{}",
        std::process::id(),
        crate::core::clock::unix_seconds()
    );
    let emm_target = emmcfw::EmummcTarget {
        image: &target.image,
        base: target.base_offset,
        label: target.label.clone(),
        keys: &keys,
    };
    care_progress(
        progress,
        "emummc_firmware",
        "read",
        "Reading the card's emuMMC (read-only)",
    );
    let card_ref = target.label.as_ref().map_or_else(
        || target.image.display().to_string(),
        |l| format!("card:{l}"),
    );
    let planned = {
        let _guard = OperationGuard::acquire("emummc_firmware")?;
        emmcfw::plan(
            &emm_target,
            &fw_dir,
            &emmcfw::spill_path(&work, &format!("plan-{tag}")),
        )
    };
    let plan = match planned {
        Ok(plan) => plan,
        // Already on the target version is a success for an unattended run: nothing to do, nothing written, exit 0.
        Err(refusal) => {
            let Some(version) = emmcfw::already_current_version(&refusal) else {
                return Err(emmc_refusal(refusal));
            };
            let summary = format!("{} {}", refusal.what_happened, refusal.what_to_do);
            return Ok(EmummcFirmwareView {
                card: card_ref,
                outcome: "nothing_to_do",
                dry_run: request.dry_run,
                installed: Some(version.clone()),
                target: version,
                boot_normal: String::new(),
                boot_safe: String::new(),
                boot_notes: Vec::new(),
                plan: fwinstall::PlanReport {
                    nca_to_add: 0,
                    bytes_to_add: 0,
                    nca_to_remove: 0,
                    database_entries_before: 0,
                    database_entries_after: 0,
                    database_bytes_after: 0,
                    database_fits_one_block: true,
                    content_referenced_but_missing: Vec::new(),
                    damaged_package_files: Vec::new(),
                    corrupt_nca_in_image_to_replace: Vec::new(),
                    normal_package2_bytes: 0,
                    safe_package2_bytes: 0,
                    not_updated: Vec::new(),
                },
                plan_line: refusal.what_happened,
                warning: EMUMMC_WARNING.to_string(),
                delta: None,
                ranges: None,
                bytes: None,
                undo_file: None,
                undo_confirm: None,
                verified: None,
                summary,
                next: "Nothing was changed.".to_string(),
            });
        }
    };
    let installed = plan.installed.map(emmcfw::version_text);
    let target_text = emmcfw::version_text(plan.target);
    let report = plan.report();
    let plan_line = format!(
        "Update the emuMMC of {card_ref} from {} to {target_text}, offline: {} system files added, {} replaced files removed, the content database and the boot packages rewritten. Nothing on the console's own storage changes.",
        installed.as_deref().unwrap_or("its current version"),
        report.nca_to_add,
        report.nca_to_remove
    );
    care_progress(progress, "emummc_firmware", "plan", &plan_line);
    let mut view = EmummcFirmwareView {
        card: card_ref.clone(),
        outcome: "planned",
        dry_run: request.dry_run,
        installed: installed.clone(),
        target: target_text.clone(),
        boot_normal: format!("{:016x}", plan.titles.normal),
        boot_safe: format!("{:016x}", plan.titles.safe),
        boot_notes: plan.boot.notes.clone(),
        plan: report,
        plan_line: plan_line.clone(),
        warning: EMUMMC_WARNING.to_string(),
        delta: None,
        ranges: None,
        bytes: None,
        undo_file: None,
        undo_confirm: None,
        verified: None,
        summary: plan_line.clone(),
        next: "Nothing was written. Run it again with confirm set to the version to do it."
            .to_string(),
    };
    if request.dry_run {
        return Ok(view);
    }
    if request.confirm.trim() != target_text {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            format!("{plan_line} {EMUMMC_WARNING}"),
        )
        .hint(format!(
            "run it again with confirm \"{target_text}\" to write it"
        ))
        .safe("Nothing was written."));
    }
    // Build the delta (this computer only).
    let delta_dir = default_delta_dir();
    std::fs::create_dir_all(&delta_dir).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!("the delta folder could not be made: {e}"),
        )
        .safe("Nothing was written to your card.")
    })?;
    let stamp = crate::core::clock::stamp_now();
    let name = format!(
        "emummc-firmware-{}-{target_text}-{stamp}.delta",
        target.label.as_deref().unwrap_or("image")
    );
    let delta = delta_dir.join(&name);
    care_progress(
        progress,
        "emummc_firmware",
        "build",
        "Preparing the change on this computer (the card is only read)",
    );
    let built = {
        let _guard = OperationGuard::acquire("emummc_firmware")?;
        emmcfw::build_delta(
            &emm_target,
            &plan,
            &delta,
            &emmcfw::spill_path(&work, &format!("build-{tag}")),
            crate::core::clock::unix_seconds() as u32,
            format!("system software {target_text} into the emuMMC of {card_ref}"),
        )
        .map_err(emmc_refusal)?
    };
    view.delta = Some(built.delta.clone());
    view.ranges = Some(built.ranges);
    view.bytes = Some(built.bytes);
    // Apply with the one card writer, or onto the image copy.
    care_progress(
        progress,
        "emummc_firmware",
        "write",
        "Writing the card (every changed area is saved first)",
    );
    let undo_file = if target.is_card {
        let id = delta_id(&delta)?;
        let result = apply_delta_with(&delta, &id, None, progress, writer, true)?;
        result.undo_file
    } else {
        let undo = cardapply::default_undo_path(&delta)
            .ok_or_else(|| ApiError::invalid("there is no home folder to save the undo file in"))?;
        super::deltaapply::apply_delta_to_file(&delta, &target.image, Some(&undo), false)
            .map_err(|e| gate_error(e, Some(&undo)))?;
        Some(undo.display().to_string())
    };
    view.undo_file = undo_file.clone();
    view.undo_confirm = match &undo_file {
        Some(path) => Some(delta_id(Path::new(path))?),
        None => None,
    };
    care_progress(
        progress,
        "emummc_firmware",
        "verify",
        "Reading the emuMMC back to check it",
    );
    let verified = {
        let _guard = OperationGuard::acquire("emummc_firmware")?;
        emmcfw::verify(
            &emm_target,
            &plan,
            &delta,
            &emmcfw::spill_path(&work, &format!("verify-{tag}")),
        )
        .map_err(emmc_refusal)?
    };
    if !verified.ok {
        return Err(ApiError::new(
            ErrorCode::Io,
            format!(
                "The emuMMC was written, but reading it back does not show firmware {target_text} everywhere (ranges as expected: {}, version {}, boot packages {}).",
                verified.ranges_hold_new_bytes,
                verified.installed.as_deref().unwrap_or("unreadable"),
                verified.boot_packages_ok
            ),
        )
        .hint(match &view.undo_file {
            Some(path) => format!("do not start this emuMMC; put it back with apply_delta on {path} (confirm {})", view.undo_confirm.clone().unwrap_or_default()),
            None => "do not start this emuMMC; restore it from your backup".to_string(),
        })
        .safe("The original bytes of every changed area were saved first, so it can be put back exactly."));
    }
    view.outcome = "applied";
    view.summary = format!(
        "The emuMMC of {card_ref} now runs firmware {target_text} (checked: every changed area, the version and the boot packages). Put the card back in the console and start it through Hekate."
    );
    view.next = "Put the card back in the console and start Atmosphere through Hekate. Undo: apply the undo file (delta-undo).".to_string();
    view.verified = Some(verified);
    Ok(view)
}

mod appstore;
mod backups;
mod ownfiles;
pub use appstore::*;
pub use backups::*;
pub use ownfiles::*;

// ---------------------------------------------------------------------------------------------
// Put a card's emuMMC back from a backup image, through the delta writer (`core::emmcrestore`)

/// What `emummc_restore` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmummcRestoreRequest {
    /// `card:LABEL` of the card (never the main card while the product is being tested), or the path of a COPY of an emuMMC image file.
    pub card: String,
    /// The backup image: the raw copy of the card's emuMMC partition (exactly its size).
    pub image: String,
    /// prod.keys, used only to name the firmware version of the card and of the image (found by itself when left out; never required).
    #[serde(default)]
    pub keys: Option<String>,
    /// Say what would happen and write nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// The `plan_hash` of the plan that was shown (needed to write).
    #[serde(default)]
    pub confirm: String,
    /// The card's name, typed. Needed to write when the backup is not known to come from this card and this console (`guard.strong_confirmation`).
    #[serde(default)]
    pub confirm_name: String,
    /// "I know this replaces the emuMMC on this card." Needed to write when `guard.strong_confirmation` is true.
    #[serde(default)]
    pub acknowledge_replace: bool,
}

/// The result of `emummc_restore`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcRestoreView {
    pub card: String,
    pub image: String,
    /// `applied` (written and read back), `planned` (a dry run: nothing was written) or `nothing_to_do` (the card already holds the image: a success, nothing written).
    pub outcome: &'static str,
    pub dry_run: bool,
    /// The card's emuMMC partition on the disk, as `[start, end)` byte offsets.
    pub window: [u64; 2],
    pub image_bytes: u64,
    pub image_sha256: String,
    /// What the `.sha256` file next to the image said (match, mismatch, absent); a mismatch refuses.
    pub checksum: emmcrestore::ImageChecksum,
    /// How many bytes were compared and how long that took.
    pub bytes_compared: u64,
    pub compared_seconds: u64,
    /// The areas that differ: how many and how many bytes would be written.
    pub ranges_to_write: usize,
    pub bytes_to_write: u64,
    /// The firmware version of the card's emuMMC and of the image, when the keys were found (never required).
    pub card_version: Option<String>,
    pub image_version: Option<String>,
    pub versions_note: String,
    /// The confirmation: a digest of the card, the image and every area to write.
    pub plan_hash: String,
    /// What this will do, in one line, said before anything is written.
    pub plan_line: String,
    /// What to know before it is written.
    pub warning: String,
    pub delta: Option<String>,
    pub ranges: Option<usize>,
    pub bytes: Option<u64>,
    /// The saved original bytes; applying it puts the emuMMC back exactly as it was before the restore.
    pub undo_file: Option<String>,
    pub undo_confirm: Option<String>,
    /// The command that applies the undo file.
    pub undo_command: Option<String>,
    pub verified: Option<emmcrestore::Verified>,
    /// Whether this backup came from this card and this console, and what a write needs because of it.
    pub guard: backups::RestoreGuard,
    /// What the app does first to be able to put the card back (said before anything is written).
    pub safety_copy: String,
    pub summary: String,
    pub next: String,
}

const SAFETY_COPY_NOTE: &str = "Before the first byte is written, the app saves the old bytes of every place it will change to a safety copy on this computer, so the card can be put back exactly as it was.";

const RESTORE_WARNING: &str = "This puts the card's emuMMC back to exactly what the image holds: anything done in the emuMMC since the backup was made (saves, installed games, firmware updates) is replaced by the backup's. Only the areas that differ are written, and before the first byte the original bytes of every one of them are saved to an undo file, so the restore can be undone exactly. The console's own system storage is never touched.";

/// The card or the image file copy the restore works on.
struct RestoreSide {
    /// The disk device (a card) or the image file copy.
    device: PathBuf,
    /// The emuMMC partition on it, `[start, end)` as byte offsets (the whole file for an image copy).
    window: (u64, u64),
    label: Option<String>,
    card_ref: String,
    is_card: bool,
    /// Where the GPP begins inside the partition (24 MiB for a Hekate partition and for an image).
    gpp_in_partition: u64,
    /// How many bytes of the backup image come before the bytes the card's storage holds: 0 for a partition (the image IS the partition), and
    /// 16 MiB for a file-based emuMMC, whose files hold BOOT0, BOOT1 and the GPP but not the partition's reserved start.
    image_skip: u64,
    sd_root: Option<PathBuf>,
    /// How the emuMMC is kept (`None`: the card has none the app can use; only a side made with `allow_missing` can be like that).
    kind: Option<emmcbackup::EmummcKind>,
    /// The disk whose first sectors say which card it is (the card's whole disk, or the image file copy); `None` when there is nothing to read.
    disk: Option<PathBuf>,
    /// The size of the whole card (or of the image file copy).
    card_bytes: Option<u64>,
}

fn io_refusal(what: &str, error: &std::io::Error) -> ApiError {
    emmc_refusal(emmcrestore::read_refusal(what, error))
}

fn gib_text(bytes: u64) -> String {
    if bytes < (1u64 << 30) {
        format!("{} MiB", bytes.div_ceil(1 << 20))
    } else {
        format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
    }
}

/// Reports bytes done and total as a progress event, at most once per `step` bytes and always at the end (a range-by-range pass would
/// otherwise say the same thing hundreds of times).
fn throttled_bytes_progress<'a>(
    progress: &'a dyn Progress,
    stage: &'static str,
    what: &'static str,
    step: u64,
) -> impl FnMut(u64, u64) + 'a {
    let mut last = 0u64;
    move |done, total| {
        if done == total || done.saturating_sub(last) >= step {
            last = done;
            progress.report(&ProgressEvent {
                operation: "emummc_restore".into(),
                stage: stage.into(),
                message: format!("{what}: {} of {}", gib_text(done), gib_text(total)),
                done: Some(done),
                total: Some(total),
                ..Default::default()
            });
        }
    }
}

/// Finds the partition a restore writes: the one emuMMC partition of the named card, or the whole image file copy.
fn restore_side(card: &str, main_label: &str, image: &Path) -> ApiResult<RestoreSide> {
    emummc_side(card, main_label, Some(image), true, true)
}

/// Finds the emuMMC of the named card (or of an image file copy): the one place both the restore (`for_write`, which refuses the main card and a copy
/// that is the backup itself) and the backup (read-only, so the main card may be backed up) look. `allow_missing` returns a side with no kind and an
/// empty window for a card that has no emuMMC partition, so the caller can say so in its own words instead of failing here.
fn emummc_side(
    card: &str,
    main_label: &str,
    image: Option<&Path>,
    for_write: bool,
    allow_missing: bool,
) -> ApiResult<RestoreSide> {
    if card.trim().is_empty() {
        return Err(ApiError::invalid(
            "card is empty: use card:LABEL or the path of an emuMMC image file copy",
        ));
    }
    if let Some(label) = cards::card_ref(card) {
        if for_write && guard::refuses_label(label, main_label) {
            return Err(ApiError::refused(format!(
                "{label} is the main card, and this app does not change it while it is being tested."
            ))
            .hint("choose a test card; the main card is shown look-only")
            .safe("Nothing was changed, and your main card is exactly as it was."));
        }
        let list = cards::list_cards(main_label).map_err(ApiError::from)?;
        let found = list
            .iter()
            .find(|c| {
                c.partitions.iter().any(|p| {
                    p.label
                        .as_deref()
                        .is_some_and(|l| l.eq_ignore_ascii_case(label))
                })
            })
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!("No attached USB card has a partition labelled \"{label}\"."),
                )
                .hint("plug the card in with a USB card reader, then try again (see `cards`)")
                .safe("Nothing was read or changed.")
            })?;
        if for_write && guard::refuses_write(found.role == "main_card") {
            return Err(ApiError::refused(format!(
                "{label} is on the main card's disk, and this app does not change the main card while it is being tested."
            ))
            .hint("choose a test card")
            .safe("Nothing was changed, and your main card is exactly as it was."));
        }
        // An emuMMC kept as files is found from the card's own files and needs no read of the device.
        match cards::locate_nand(&list, label) {
            Ok(location) if location.kind == nandstore::NandKind::SplitFiles => {
                let device = PathBuf::from(&location.device);
                let size = nandstore::open_device_reader(&device)
                    .and_then(|mut reader| reader.size())
                    .map_err(|e| io_refusal("The card's emuMMC files", &e))?;
                return Ok(RestoreSide {
                    device,
                    window: (0, size),
                    label: Some(label.to_string()),
                    card_ref: format!("card:{label}"),
                    is_card: true,
                    gpp_in_partition: location.base_offset,
                    image_skip: nandstore::IMAGE_RESERVED_BYTES,
                    sd_root: Some(PathBuf::from(location.mount)),
                    kind: Some(emmcbackup::EmummcKind::Files),
                    disk: Some(PathBuf::from(&location.disk)),
                    card_bytes: Some(found.size_bytes),
                });
            }
            Err(failure @ cards::LocateFailure::Unusable(..)) => {
                return Err(locate_error(&failure));
            }
            _ => {}
        }
        let device = PathBuf::from(&found.device);
        let mut sector0 = [0u8; 512];
        platform::rawio::open_reader(&device)
            .and_then(|mut r| r.read_at(0, &mut sector0))
            .map_err(|e| io_refusal("The card's partition table", &e))?;
        let window = match emmcrestore::window_from_mbr(&sector0) {
            Ok(window) => window,
            Err(refusal) if allow_missing && refusal.code == "no_emummc" => {
                return Ok(RestoreSide {
                    device: device.clone(),
                    window: (0, 0),
                    label: Some(label.to_string()),
                    card_ref: format!("card:{label}"),
                    is_card: true,
                    gpp_in_partition: IMAGE_FILE_BASE_OFFSET,
                    image_skip: 0,
                    sd_root: cards::locate_nand(&list, label)
                        .ok()
                        .map(|l| PathBuf::from(l.mount))
                        .or_else(|| {
                            found
                                .partitions
                                .iter()
                                .flat_map(|p| p.mounted_at.first())
                                .next()
                                .map(PathBuf::from)
                        }),
                    kind: None,
                    disk: Some(device),
                    card_bytes: Some(found.size_bytes),
                });
            }
            Err(refusal) => return Err(emmc_refusal(refusal)),
        };
        // Where the GPP is: from the card's own emummc.ini when it can be read, else the layout Hekate makes.
        let located = locate_card(label, main_label).ok();
        let gpp_in_partition = located
            .as_ref()
            .and_then(|(_, base, _)| base.checked_sub(window.0))
            .filter(|offset| window.0 + offset < window.1)
            .unwrap_or(IMAGE_FILE_BASE_OFFSET);
        return Ok(RestoreSide {
            device,
            window,
            label: Some(label.to_string()),
            card_ref: format!("card:{label}"),
            is_card: true,
            gpp_in_partition,
            image_skip: 0,
            sd_root: located.and_then(|(_, _, mount)| mount),
            kind: Some(emmcbackup::EmummcKind::Partition),
            disk: Some(PathBuf::from(&found.device)),
            card_bytes: Some(found.size_bytes),
        });
    }
    let path = PathBuf::from(card);
    // A copy of a file-based emuMMC (a rehearsal or a test): its files, by one of its part files or its folder.
    if nandstore::names_a_set(&path) {
        if let Some(folder) = path.parent() {
            guard::refuse_folder_on_main_card(folder).map_err(|e| {
                ApiError::refused(e.to_string())
                    .hint("choose a copy of the emuMMC files that is not on the main card")
                    .safe("Nothing was read or changed.")
            })?;
        }
        let layout = nandstore::split_layout_of(&path)
            .map_err(|e| {
                locate_error(&cards::LocateFailure::Unusable(
                    path.display().to_string(),
                    e,
                ))
            })?
            .expect("a path that names a set has a layout");
        return Ok(RestoreSide {
            device: layout.first_part().to_path_buf(),
            window: (0, layout.len()),
            label: None,
            card_ref: path.display().to_string(),
            is_card: false,
            gpp_in_partition: nandstore::GPP_OFFSET,
            image_skip: nandstore::IMAGE_RESERVED_BYTES,
            sd_root: None,
            kind: Some(emmcbackup::EmummcKind::Files),
            disk: None,
            card_bytes: Some(layout.len()),
        });
    }
    let meta = std::fs::metadata(&path).map_err(|_| {
        ApiError::new(
            ErrorCode::NotFound,
            format!("{} does not exist", path.display()),
        )
        .hint("use card:LABEL, or the path of a copy of an emuMMC image file")
        .safe("Nothing was read or changed.")
    })?;
    if !meta.is_file() {
        return Err(ApiError::refused(format!(
            "{} is not a card (card:LABEL) and not an image file copy.",
            path.display()
        ))
        .hint("use card:LABEL, or the path of a copy of an emuMMC image file")
        .safe("Nothing was read or changed."));
    }
    let same = match (
        path.canonicalize(),
        image.and_then(|i| i.canonicalize().ok()),
    ) {
        (Ok(a), Some(b)) => a == b,
        _ => false,
    };
    if same {
        return Err(ApiError::refused(
            "The image file copy and the backup image are the same file: a backup is never restored onto itself.",
        )
        .hint("make a copy of the image first (image-copy) and restore onto the copy")
        .safe("Nothing was changed."));
    }
    Ok(RestoreSide {
        device: path.clone(),
        window: (0, meta.len()),
        label: None,
        card_ref: path.display().to_string(),
        is_card: false,
        gpp_in_partition: IMAGE_FILE_BASE_OFFSET,
        image_skip: 0,
        sd_root: None,
        kind: Some(emmcbackup::EmummcKind::Partition),
        disk: Some(path.clone()),
        card_bytes: Some(meta.len()),
    })
}

/// The firmware version of the card's emuMMC and of the image, when the keys can be found (best effort: a missing key file or an
/// unreadable system partition only means no version is shown). Never prints or keeps a key.
fn restore_versions(
    request_keys: Option<&str>,
    side: &RestoreSide,
    image: &Path,
) -> (Option<String>, Option<String>, String) {
    let spec = TargetSpec {
        image: String::new(),
        base_offset: None,
        keys: request_keys.map(str::to_string),
        sd_root: None,
    };
    let Ok(keys_path) = find_keys(&spec, side.sd_root.as_deref()) else {
        return (
            None,
            None,
            "The firmware versions are not shown: no keys file was found (they are not needed for the restore).".to_string(),
        );
    };
    let Ok(keys) = nand::Keys::load(&keys_path) else {
        return (
            None,
            None,
            "The firmware versions are not shown: the keys file could not be read (they are not needed for the restore).".to_string(),
        );
    };
    let read = |path: &Path, base: u64| -> Option<String> {
        let file = nand::SplitImage::from_store(nandstore::open_single_or_set(path).ok()?);
        let report = nand::read_firmware(file, base, &keys, "emummc-restore").ok()?;
        report
            .version
            .map(|v| emmcfw::version_text((v.major, v.minor, v.micro)))
    };
    let card_version = read(&side.device, side.window.0 + side.gpp_in_partition);
    let image_version = read(image, side.image_skip + side.gpp_in_partition);
    let note = match (&card_version, &image_version) {
        (Some(_), Some(_)) => String::new(),
        _ => "One of the firmware versions could not be read, so it is not shown (the restore does not need it).".to_string(),
    };
    (card_version, image_version, note)
}

struct RestorePlan {
    side: RestoreSide,
    image: PathBuf,
    image_bytes: u64,
    identity: ov::DeltaTarget,
    compared: emmcrestore::Compared,
    checksum: emmcrestore::ImageChecksum,
    compared_seconds: u64,
    card_version: Option<String>,
    image_version: Option<String>,
    versions_note: String,
    plan_hash: String,
    plan_line: String,
    guard: backups::RestoreGuard,
}

/// Something that opens a disk or an image for positioned reads (a reader thread opens its own).
type RestoreOpener =
    Box<dyn Fn() -> std::io::Result<Box<dyn super::deltaapply::DeviceReader>> + Sync>;

/// Opens the card's disk (or the image file copy) and the backup image for positioned reads.
fn restore_openers(side: &RestoreSide, image: &Path) -> (RestoreOpener, RestoreOpener) {
    let device = side.device.clone();
    let skip = side.image_skip;
    let image = image.to_path_buf();
    (
        Box::new(move || nandstore::open_device_reader(&device)),
        Box::new(move || {
            let file = super::deltaapply::FileDevice::open_read(&image)?;
            Ok(match skip {
                0 => Box::new(file) as Box<dyn super::deltaapply::DeviceReader>,
                skip => Box::new(emmcrestore::ShiftedReader::new(Box::new(file), skip)),
            })
        }),
    )
}

/// Read-only: finds the card or image copy, checks the image fits it, compares them and builds the plan. Refuses, in three parts, what is not proven.
fn restore_plan(
    request: &EmummcRestoreRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<RestorePlan> {
    if request.image.trim().is_empty() {
        return Err(ApiError::invalid(
            "image is empty: give the path of the backup image of the emuMMC partition",
        ));
    }
    let image = PathBuf::from(&request.image);
    let image_meta = std::fs::metadata(&image).map_err(|_| {
        ApiError::new(
            ErrorCode::NotFound,
            format!("{} does not exist", image.display()),
        )
        .hint("give the path of the backup image (the raw copy of the card's emuMMC partition)")
        .safe("Nothing was read or changed.")
    })?;
    if !image_meta.is_file() {
        return Err(
            ApiError::refused(format!("{} is not a file.", image.display()))
                .hint("give the path of the backup image file")
                .safe("Nothing was read or changed."),
        );
    }
    let side = restore_side(&request.card, main_label, &image)?;
    // The guards: the backup's record is read next to the image, the card is described the same way, and a layout that does not fit (no emuMMC to
    // put it on, another size, another kind) refuses before anything is compared. Who the backup came from decides what a write will need.
    let record = emmcbackup::read_record(&image);
    let manifest = match &record {
        emmcbackup::Record::Present(m) => Some(m.as_ref()),
        _ => None,
    };
    let target = backups::target_facts(&side, request.keys.as_deref());
    let layout = emmcbackup::classify_layout(manifest, &target);
    if let Some(refusal) = emmcbackup::layout_refusal(layout, manifest, &target, &side.card_ref) {
        return Err(emmc_refusal(refusal));
    }
    let guard_view = backups::restore_guard(&record, &target, &side);
    let window_bytes = side.window.1 - side.window.0;
    if side.window.0 % ov::PAGE != 0 {
        return Err(ApiError::refused(
            "The card's emuMMC partition does not start on a 4 KiB boundary, which the card writer needs.",
        )
        .hint("this layout is not supported yet; restore it with Hekate on the console")
        .safe("Nothing was read or changed."));
    }
    let expected_image = window_bytes + side.image_skip;
    if image_meta.len() != expected_image {
        return Err(ApiError::refused(format!(
            "The image is {} bytes ({}), but the emuMMC of {} needs an image of {expected_image} bytes ({}): it is not a copy of this partition, so it is not put on the card.",
            image_meta.len(),
            gib_text(image_meta.len()),
            side.card_ref,
            gib_text(expected_image)
        ))
        .hint("use the backup image of this card's own emuMMC partition (the raw copy, exactly its size)")
        .safe("Nothing was written to your card."));
    }
    let identity = ov::describe_target(
        &side.device,
        side.label.clone(),
        side.window.0 + side.gpp_in_partition,
    )
    .map_err(|e| io_refusal("The card", &std::io::Error::other(e.to_string())))?;
    care_progress(
        progress,
        "emummc_restore",
        "read",
        "Reading the firmware versions (read-only)",
    );
    let (card_version, image_version, versions_note) =
        restore_versions(request.keys.as_deref(), &side, &image);
    let (open_card, open_image) = restore_openers(&side, &image);
    let started = std::time::Instant::now();
    let compared = emmcrestore::compare(
        &emmcrestore::CompareInput {
            open_card: &open_card,
            open_image: &open_image,
            window_start: side.window.0,
            total: window_bytes,
            chunk: emmcrestore::CHUNK,
        },
        &mut throttled_bytes_progress(
            progress,
            "compare",
            "Comparing the card with the image",
            512 << 20,
        ),
        &|| progress.is_cancelled(),
    )
    .map_err(|refusal| {
        if refusal.code == "cancelled" {
            ApiError::new(ErrorCode::Cancelled, refusal.what_happened)
                .hint(refusal.what_to_do)
                .safe(refusal.still_safe)
        } else {
            emmc_refusal(refusal)
        }
    })?;
    let compared_seconds = started.elapsed().as_secs();
    let checksum_path = emmcrestore::sibling_checksum_path(&image);
    let checksum_text = std::fs::read_to_string(&checksum_path).ok();
    let checksum = emmcrestore::judge_checksum(
        checksum_text
            .as_deref()
            .map(|text| (checksum_path.as_path(), text)),
        &compared.image_sha256,
    );
    if let Some(refusal) = emmcrestore::checksum_refusal(&checksum) {
        return Err(emmc_refusal(refusal));
    }
    if !side.is_card && emmcrestore::changes_first_page(side.window.0, &compared.ranges) {
        return Err(ApiError::refused(
            "The first 4 KiB of this image file copy differ from the backup, and that start of a file is what identifies it to the card writer and to the undo, so this restore could not be undone exactly.",
        )
        .hint("restore onto a fresh copy of the same emuMMC (image-copy), or onto the card itself")
        .safe("Nothing was written."));
    }
    let hash = emmcrestore::plan_hash(
        &emmcrestore::PlanIdentity {
            label: side.label.as_deref(),
            device_size: identity.device_size,
            mbr_signature: &identity.mbr_signature,
            first_sector_sha256: &identity.first_sector_sha256,
            window: side.window,
            image_bytes: image_meta.len(),
            image_sha256: &compared.image_sha256,
        },
        &compared.ranges,
    );
    let image_name = image.file_name().map_or_else(
        || image.display().to_string(),
        |n| n.to_string_lossy().to_string(),
    );
    let versions = match (&card_version, &image_version) {
        (Some(card), Some(back)) if card != back => {
            format!(" (firmware {card} on the card, {back} in the image)")
        }
        (Some(card), Some(_)) => format!(" (both hold firmware {card})"),
        _ => String::new(),
    };
    let plan_line = if compared.ranges.is_empty() {
        format!(
            "The emuMMC of {} already matches {image_name} byte for byte{versions}: nothing to do.",
            side.card_ref
        )
    } else {
        format!(
            "Put the emuMMC of {} back from {image_name}{versions}: {} areas ({}) of the {} partition differ and would be written; everything else is already identical.",
            side.card_ref,
            compared.ranges.len(),
            gib_text(compared.bytes_to_write()),
            gib_text(window_bytes)
        )
    };
    Ok(RestorePlan {
        side,
        image,
        image_bytes: image_meta.len(),
        identity,
        compared,
        checksum,
        compared_seconds,
        card_version,
        image_version,
        versions_note,
        plan_hash: hash,
        plan_line,
        guard: guard_view,
    })
}

/// Puts a card's emuMMC back from a backup image of its partition, as a delta through the one card writer: the card's partition and the image are
/// compared in full (read-only), only the areas that differ are written (the original bytes of every one saved to an undo file first, read back
/// afterwards, and compared with the image). `dry_run` only plans. A real run needs `confirm` (the plan's `plan_hash`). Never the main card.
pub fn emummc_restore(
    request: &EmummcRestoreRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<EmummcRestoreView> {
    emummc_restore_with(request, main_label, progress, &SystemWriter)
}

pub fn emummc_restore_with(
    request: &EmummcRestoreRequest,
    main_label: &str,
    progress: &dyn Progress,
    writer: &dyn CardWriter,
) -> ApiResult<EmummcRestoreView> {
    if !cfg!(any(target_os = "linux", windows, target_os = "macos")) {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "writing a card is supported on Linux, Windows and macOS only",
        ));
    }
    care_progress(
        progress,
        "emummc_restore",
        "plan",
        "Comparing the card's emuMMC with the image (read-only)",
    );
    let plan = {
        let _guard = OperationGuard::acquire("emummc_restore")?;
        restore_plan(request, main_label, progress)?
    };
    let ranges_to_write = plan.compared.ranges.len();
    let bytes_to_write = plan.compared.bytes_to_write();
    let mut view = EmummcRestoreView {
        card: plan.side.card_ref.clone(),
        image: plan.image.display().to_string(),
        outcome: "planned",
        dry_run: request.dry_run,
        window: [plan.side.window.0, plan.side.window.1],
        image_bytes: plan.image_bytes,
        image_sha256: plan.compared.image_sha256.clone(),
        checksum: plan.checksum.clone(),
        bytes_compared: plan.compared.compared_bytes,
        compared_seconds: plan.compared_seconds,
        ranges_to_write,
        bytes_to_write,
        card_version: plan.card_version.clone(),
        image_version: plan.image_version.clone(),
        versions_note: plan.versions_note.clone(),
        plan_hash: plan.plan_hash.clone(),
        plan_line: plan.plan_line.clone(),
        warning: RESTORE_WARNING.to_string(),
        delta: None,
        ranges: None,
        bytes: None,
        undo_file: None,
        undo_confirm: None,
        undo_command: None,
        verified: None,
        guard: plan.guard.clone(),
        safety_copy: SAFETY_COPY_NOTE.to_string(),
        summary: plan.plan_line.clone(),
        next: "Nothing was written. Run it again with confirm set to the plan_hash to do it."
            .to_string(),
    };
    care_progress(progress, "emummc_restore", "plan", &plan.plan_line);
    if ranges_to_write == 0 {
        view.outcome = "nothing_to_do";
        view.next = "Nothing was changed.".to_string();
        return Ok(view);
    }
    if request.dry_run {
        return Ok(view);
    }
    if request.confirm.trim() != plan.plan_hash {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            format!("{} {RESTORE_WARNING}", plan.plan_line),
        )
        .hint(format!(
            "run it again with confirm \"{}\" (the plan_hash) to write it",
            plan.plan_hash
        ))
        .safe("Nothing was written."));
    }
    // A backup that is not known to come from this card and this console needs more than the plan's hash: the card's name typed, and the tick.
    if plan.guard.strong_confirmation {
        if !request.acknowledge_replace {
            return Err(ApiError::new(
                ErrorCode::ConfirmationRequired,
                format!("{} {}", plan.guard.sentence, plan.guard.reason),
            )
            .hint("run it again with acknowledge_replace set (the tick \"I know this replaces the emuMMC on this card\") and confirm_name set to the card's name")
            .safe("Nothing was written."));
        }
        if request.confirm_name.trim() != plan.guard.confirm_name {
            return Err(ApiError::new(
                ErrorCode::ConfirmationRequired,
                format!(
                    "The name typed does not match the card: it must be {}. {}",
                    plan.guard.confirm_name, plan.guard.sentence
                ),
            )
            .hint(format!(
                "run it again with confirm_name \"{}\"",
                plan.guard.confirm_name
            ))
            .safe("Nothing was written."));
        }
    }
    // Build the delta: the image's bytes of every area that differs (this computer only).
    let delta_dir = default_delta_dir();
    std::fs::create_dir_all(&delta_dir).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!("the delta folder could not be made: {e}"),
        )
        .safe("Nothing was written to your card.")
    })?;
    {
        use super::preflight::{SystemProbe, VolumeProbe};
        let needed = bytes_to_write.saturating_mul(2) + (512 << 20);
        if let Some(free) = SystemProbe.probe(&delta_dir).free_bytes
            && free < needed
        {
            return Err(ApiError::new(
                ErrorCode::Io,
                format!(
                    "There is not enough free space on this computer for the change file and the undo file: {} are needed in {}, {} are free.",
                    gib_text(needed),
                    delta_dir.display(),
                    gib_text(free)
                ),
            )
            .hint("free some space on this computer, then run it again")
            .safe("Nothing was written to your card."));
        }
    }
    let stamp = crate::core::clock::stamp_now();
    let delta = delta_dir.join(format!(
        "emummc-restore-{}-{}-{stamp}.delta",
        plan.side.label.as_deref().unwrap_or("image"),
        plan.plan_hash
    ));
    care_progress(
        progress,
        "emummc_restore",
        "build",
        "Preparing the change on this computer (the card is only read)",
    );
    let (open_card, open_image) = restore_openers(&plan.side, &plan.image);
    let built = {
        let _guard = OperationGuard::acquire("emummc_restore")?;
        let partitions = ov::gpp_partitions(
            &plan.side.device,
            plan.side.window.0 + plan.side.gpp_in_partition,
        )
        .unwrap_or_default();
        emmcrestore::build_delta(
            &open_image,
            &plan.compared.ranges,
            emmcrestore::DeltaMeta {
                target: plan.identity.clone(),
                partitions,
                window: plan.side.window,
                description: format!(
                    "restore the emuMMC of {} from a backup image ({})",
                    plan.side.card_ref,
                    &plan.compared.image_sha256[..16]
                ),
                created: crate::core::clock::unix_seconds() as u64,
            },
            &delta,
            &mut throttled_bytes_progress(progress, "build", "Preparing the change", 128 << 20),
            &|| progress.is_cancelled(),
        )
        .map_err(emmc_refusal)?
    };
    view.delta = Some(built.delta.clone());
    view.ranges = Some(built.ranges);
    view.bytes = Some(built.bytes);
    // Apply with the one card writer, or onto the image copy.
    care_progress(
        progress,
        "emummc_restore",
        "restore_write",
        "Writing the card (every changed area is saved first)",
    );
    let undo_file = if plan.side.is_card {
        let id = delta_id(&delta)?;
        apply_delta_with(&delta, &id, None, progress, writer, true)?.undo_file
    } else {
        let undo = cardapply::default_undo_path(&delta)
            .ok_or_else(|| ApiError::invalid("there is no home folder to save the undo file in"))?;
        super::deltaapply::apply_delta_to_file(&delta, &plan.side.device, Some(&undo), false)
            .map_err(|e| gate_error(e, Some(&undo)))?;
        Some(undo.display().to_string())
    };
    view.undo_file = undo_file.clone();
    view.undo_confirm = match &undo_file {
        Some(path) => Some(delta_id(Path::new(path))?),
        None => None,
    };
    view.undo_command = undo_file.as_ref().map(|path| match &plan.side.label {
        Some(label) => format!("switch-sd-mgr delta-undo \"{path}\" --card {label} --yes"),
        None => format!(
            "switch-sd-mgr delta-apply \"{path}\" --test-image \"{}\" --yes",
            plan.side.device.display()
        ),
    });
    care_progress(
        progress,
        "emummc_restore",
        "restore_verify",
        "Reading every written area back from the card and comparing it with the image",
    );
    let verified = {
        let _guard = OperationGuard::acquire("emummc_restore")?;
        emmcrestore::verify(
            &open_card,
            &open_image,
            plan.side.window.0,
            &plan.compared.ranges,
            &mut throttled_bytes_progress(
                progress,
                "restore_verify",
                "Checking what was written",
                128 << 20,
            ),
            &|| false,
        )
        .map_err(emmc_refusal)?
    };
    if !verified.ok {
        return Err(ApiError::new(
            ErrorCode::Io,
            format!(
                "The emuMMC was written, but reading it back does not match the image everywhere (first difference at byte {}).",
                verified.first_difference.unwrap_or_default()
            ),
        )
        .hint(match &view.undo_command {
            Some(command) => format!("do not start this emuMMC; put it back with: {command}"),
            None => "do not start this emuMMC; restore it again".to_string(),
        })
        .safe("The original bytes of every changed area were saved first, so it can be put back exactly."));
    }
    view.outcome = "applied";
    view.summary = format!(
        "The emuMMC of {} now holds the backup image (checked: every one of the {ranges_to_write} changed areas, {}, was read back from the card and compared with the image).{}",
        plan.side.card_ref,
        gib_text(verified.bytes_checked),
        match &view.image_version {
            Some(version) => format!(" It runs firmware {version}."),
            None => String::new(),
        }
    );
    let after = if plan.side.is_card {
        "Eject the card, put it back in the console and start it through Hekate."
    } else {
        "The image file copy now holds the backup image."
    };
    view.next = match &view.undo_command {
        Some(command) => format!("{after} To undo the restore: {command}"),
        None => after.to_string(),
    };
    view.verified = Some(verified);
    Ok(view)
}

// ---------------------------------------------------------------------------------------------
// Lab tooling (developer tools for the hardware labs: file manifests, fixtures, scenarios)
//
// The lab modules (`labfiles`, `labengine`, `labfixture`, `labrun`) never open the card gate themselves: a card is written only through
// `lab_apply` and `lab_undo` below, which open it through `open_writable` (the one gate, which asks `guard`), exactly as the care commands do.
// A lab works on a real test card (`LabCard::Label`, a card named by label) or on a generated lab card in a folder (`LabCard::Dir`, only a
// folder that carries the marker `labfake` writes, so a real card's folder is never taken for one).

/// Where a lab works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabCard {
    /// A real card, by label (`SWITCHTEST`).
    Label(String),
    /// A generated lab card in this folder.
    Dir(PathBuf),
}

impl LabCard {
    /// `card:LABEL` or the folder, in words.
    pub fn describe(&self) -> String {
        match self {
            LabCard::Label(label) => format!("card:{label}"),
            LabCard::Dir(dir) => format!("the lab card in {}", dir.display()),
        }
    }
}

/// The folder where the lab tools keep what they must remember between commands (the journal of a lab) and their reports.
pub fn lab_data_dir() -> PathBuf {
    userdata::per_user_dir().unwrap_or_else(|| PathBuf::from(".").join("switch-sd-mgr"))
}

/// Where `lab-run` saves its reports by default (not part of the repository).
pub fn lab_reports_dir() -> PathBuf {
    lab_data_dir().join("lab-reports")
}

/// Where the journal of a real card's lab and its baseline manifest are kept.
pub fn lab_journal_dir() -> PathBuf {
    lab_data_dir().join("lab-journal")
}

/// The folder a lab READS: the mounted folder of a test card (never the main card) or an existing folder.
pub fn lab_read_root(card: &LabCard, main_label: &str) -> ApiResult<PathBuf> {
    match card {
        LabCard::Dir(dir) => {
            if dir.is_dir() {
                Ok(dir.clone())
            } else {
                Err(ApiError::new(
                    ErrorCode::NotFound,
                    format!("{} is not a folder.", dir.display()),
                )
                .hint("pass an existing folder, or make a lab card with lab-fake-card")
                .safe("Nothing was read or changed."))
            }
        }
        LabCard::Label(label) => {
            let (found, label) = care_find(main_label, &format!("card:{label}"))?;
            let looked = care::care_card(&found, &care_time());
            if looked.is_main {
                return Err(ApiError::refused(format!(
                    "{label} is the main card; the lab tools work only on test cards."
                ))
                .hint("name the test card, for example card:SWITCHTEST")
                .safe("Nothing was read or changed."));
            }
            looked
                .mount
                .map(PathBuf::from)
                .ok_or_else(|| care_not_mounted(&label))
        }
    }
}

/// The card as the writer sees it, for a lab. A generated card must carry its marker; a real card is looked up by label.
fn lab_handle(card: &LabCard, main_label: &str) -> ApiResult<carewrite::CardHandle> {
    match card {
        LabCard::Label(label) => {
            let (found, label) = care_find(main_label, &format!("card:{label}"))?;
            care_handle(&found, &label)
        }
        LabCard::Dir(dir) => {
            if !super::labfake::is_fake_card(dir) {
                return Err(ApiError::refused(format!(
                    "{} is not a generated lab card (it has no {}), so no lab writes there.",
                    dir.display(),
                    super::labfake::MARKER
                ))
                .hint("make one with lab-fake-card --out FOLDER")
                .safe("Nothing was changed."));
            }
            care_handle(
                &super::labfake::card_of_dir(dir),
                super::labfake::FAKE_LABEL,
            )
        }
    }
}

/// Opens a lab's card for writing through the one gate (`open_writable`): the main card, a card that is not a Switch card and a card that
/// is not open are refused there.
pub fn lab_open(card: &LabCard, main_label: &str) -> ApiResult<carewrite::WritableCard> {
    open_writable(&lab_handle(card, main_label)?)
}

/// Why a lab write did not happen: the gate refused, or the writer stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabWriteError {
    Gate(ApiError),
    Writer(carewrite::ApplyError),
}

/// The one way a child module of the API reaches the journaled care writer (the repository policy lets only this file call it). The card is
/// already open through the guard (`open_writable`), which is what the `&WritableCard` proves.
fn care_write_run(
    wc: &carewrite::WritableCard,
    stage: &carewrite::StageDir,
    dirs: &carewrite::CareDirs,
    progress: &mut dyn FnMut(carewrite::Step),
) -> Result<carewrite::ApplyOutcome, carewrite::ApplyError> {
    carewrite::apply(wc, stage, dirs, &carewrite::Hooks::none(), progress)
}

/// Applies a staged change to a lab's card (the journaled care writer).
pub fn lab_apply(
    card: &LabCard,
    main_label: &str,
    stage: &carewrite::StageDir,
    dirs: &carewrite::CareDirs,
    hooks: &carewrite::Hooks,
    progress: &mut dyn FnMut(carewrite::Step),
) -> Result<carewrite::ApplyOutcome, LabWriteError> {
    let wc = lab_open(card, main_label).map_err(LabWriteError::Gate)?;
    carewrite::apply(&wc, stage, dirs, hooks, progress).map_err(LabWriteError::Writer)
}

/// Puts a run of a lab's card back exactly.
pub fn lab_undo(
    card: &LabCard,
    main_label: &str,
    dirs: &carewrite::CareDirs,
    run: &str,
    hooks: &carewrite::Hooks,
    progress: &mut dyn FnMut(carewrite::Step),
) -> Result<carewrite::UndoOutcome, LabWriteError> {
    let wc = lab_open(card, main_label).map_err(LabWriteError::Gate)?;
    carewrite::undo_run(&wc, dirs, run, hooks, progress).map_err(LabWriteError::Writer)
}

/// The writer's refusal or failure as one plain sentence (what happened, what is safe, what to do) for a lab report.
pub fn lab_write_error_text(error: &LabWriteError) -> String {
    match error {
        LabWriteError::Gate(e) => {
            let p = e.plain();
            format!("{} {} {}", p.what_happened, p.still_safe, p.what_to_do)
        }
        LabWriteError::Writer(e) => {
            let e = care_apply_error(e.clone());
            let p = e.plain();
            format!("{} {} {}", p.what_happened, p.still_safe, p.what_to_do)
        }
    }
}

/// Read-only health check of an emuMMC and its memory card: what is wrong, what is safe, what to do.
/// `verify` hashes that many of the smallest content files (0 = none). The report carries plain
/// sentences for people and the technical details under `details`.
pub fn card_health(
    target: &Target,
    verify: usize,
    progress: &dyn Progress,
) -> ApiResult<cardhealth::HealthReport> {
    let _guard = OperationGuard::acquire("card_health")?;
    stage(progress, "card_health", "check", "checking the card")?;
    let mut report = card_health_games(target, verify, progress)?;
    add_care_findings(target, &mut report);
    Ok(report)
}

/// The card's own care checks (signature patches, themes, firmware limits) join the health report, read offline from the same card, so Card health and My SD
/// never tell two stories. If they could not be read, the report says so as a check that did not run (never as a problem).
fn add_care_findings(target: &Target, report: &mut cardhealth::HealthReport) {
    let Some(label) = target.label.as_deref().filter(|_| target.is_card) else {
        return;
    };
    let request = CareStatusRequest {
        card: Some(format!("card:{label}")),
        ..Default::default()
    };
    match care_status(&request, MAIN_CARD_LABEL, &NoProgress) {
        Ok(view) => {
            let issues = view
                .cards
                .first()
                .map(|c| c.issues.as_slice())
                .unwrap_or(&[]);
            let facts = view.cards.first().and_then(|c| c.card.facts.as_ref());
            cardhealth::add_findings(
                report,
                cardhealth::care_findings(issues, facts.map(|f| &f.sigpatches)),
                None,
            );
            annotate_tidy_fixes(target, label, facts.map(|f| &f.games), report);
        }
        Err(_) => cardhealth::add_findings(
            report,
            Vec::new(),
            Some(cardhealth::Unchecked::new(
                "care_checks",
                "The card's start-up files and settings",
                "The app could not read the start-up files, signature patches and themes of this card this time.",
                "Open My SD and press Look again.",
            )),
        ),
    }
}

/// Which findings carry a fix the app can really run on THIS card, decided once here (the screens only read `fix_kind`): the memory card's empty
/// folders get `card_tidy` when the card is emuMMC-paired and its games are ones the app may change (`caretidy::card_empty_folders` is the one rule the
/// tidy plan uses too), and a card whose games the app cannot reach loses the fixes that would change those games (`console_tidy`, `archived_entries`).
fn annotate_tidy_fixes(
    target: &Target,
    label: &str,
    care_games: Option<&cardgames::GamesFacts>,
    report: &mut cardhealth::HealthReport,
) {
    let games = report.games.clone().or_else(|| care_games.cloned());
    let can_change = games.as_ref().is_some_and(|g| g.can_change);
    if games.is_some() && !can_change {
        for finding in &mut report.findings {
            if matches!(finding.fix_kind, Some("console_tidy" | "archived_entries")) {
                finding.fix_kind = None;
                finding.fix_ids.clear();
                if finding.code == "archived_games" {
                    finding.fix_count = None;
                }
            }
        }
    }
    let (Some(games), Some(root)) = (games, target.sd_root.as_deref()) else {
        return;
    };
    let Ok(folders) = caretidy::card_empty_folders(root, &games, label) else {
        return;
    };
    if folders.is_empty() {
        return;
    }
    for finding in &mut report.findings {
        if finding.code == "empty_folders" && finding.fix_kind.is_none() && !finding.safe_fix {
            finding.fix_kind = Some("card_tidy");
            finding.fix_count = Some(folders.len());
        }
    }
    report.tidy.empty_folders_removable_on_card = folders.len();
}

fn card_health_games(
    target: &Target,
    verify: usize,
    progress: &dyn Progress,
) -> ApiResult<cardhealth::HealthReport> {
    let keys = target.keys()?;
    let games = target.games_facts();
    // A card whose games live in the console's own storage is checked from its own files: there is no registry of ours to compare with.
    if let Some(facts) = games.clone()
        && facts.home == cardgames::Home::Sysnand
    {
        return card_health_sysnand(target, &keys, facts, progress);
    }
    let library_index = std::fs::read(library_index_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let mut report = cardhealth::check(
        &image,
        target.sd_root.as_deref(),
        &cardhealth::HealthOptions {
            verify,
            library_index,
        },
    )
    .map_err(ApiError::from)?;
    report.games = games;
    Ok(report)
}

fn card_health_sysnand(
    target: &Target,
    keys: &nand::Keys,
    facts: cardgames::GamesFacts,
    progress: &dyn Progress,
) -> ApiResult<cardhealth::HealthReport> {
    let root = target
        .sd_root
        .clone()
        .ok_or_else(|| ApiError::invalid("the target has no SD root"))?;
    let card_free = {
        let info = <super::preflight::SystemProbe as super::preflight::VolumeProbe>::probe(
            &super::preflight::SystemProbe,
            &root,
        );
        match (info.total_bytes, info.free_bytes) {
            (Some(total), Some(free)) => Some((total, free)),
            _ => None,
        }
    };
    let (names, _) = name_book();
    let mut known: BTreeMap<String, String> = BTreeMap::new();
    let access = sysnand::open(&root, keys);
    let result = match &access {
        Ok(access) => {
            stage(
                progress,
                "card_health",
                "check",
                "reading the games on the card",
            )?;
            let mut last = 0usize;
            let scan = sysnand::scan(access, keys, &mut |done, total| {
                if done == total || done >= last + 40 {
                    last = done;
                    progress.report(&ProgressEvent {
                        operation: "card_health".into(),
                        stage: "check".into(),
                        message: "reading the games on the card".into(),
                        done: Some(done as u64),
                        total: Some(total as u64),
                        ..Default::default()
                    });
                }
            })
            .map_err(ApiError::from)?;
            for app in &scan.inventory().apps {
                if let Some(known_game) =
                    titlenames::resolve_known_game(&app.application_id, &names, &default_icon_dir())
                {
                    known.insert(app.application_id.clone(), known_game.name);
                }
            }
            Ok(scan)
        }
        Err(problem) => Err(problem.clone()),
    };
    let report = match &result {
        Ok(scan) => healthfiles::analyze(&healthfiles::FilesHealthInputs {
            facts: &facts,
            scan: Ok(scan),
            card_free,
            names: &known,
        }),
        Err(problem) => healthfiles::analyze(&healthfiles::FilesHealthInputs {
            facts: &facts,
            scan: Err((problem, sysnand_problem_words(problem))),
            card_free,
            names: &known,
        }),
    };
    Ok(report)
}

/// The full integrity check of the games on a card ("Check my games"): every content file of every game is read from where it lives and compared with
/// its content id and with what the console's records state (`core::gamescheck`). Read-only; it reads every file, so it takes minutes (about one minute per
/// 5 GB on a typical card). `only` limits it to those application ids. Progress is in bytes (`games_check`, stage `check`). A check that cannot run
/// is `unchecked` or `not_checked` in the result, never a problem; a stopped check is the `Cancelled` error.
pub fn games_check(
    target: &Target,
    only: Option<&[String]>,
    progress: &dyn Progress,
) -> ApiResult<gamescheck::GamesCheck> {
    let only = only.map(gamescheck::parse_only).transpose()?;
    let _guard = OperationGuard::acquire("games_check")?;
    stage(
        progress,
        "games_check",
        "check",
        "Getting ready to check the games",
    )?;
    let card = target
        .label
        .clone()
        .or_else(|| {
            target
                .image
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        })
        .unwrap_or_default();
    let keys = match target.keys() {
        Ok(keys) => keys,
        Err(error) => {
            return Ok(gamescheck::cannot_run(
                &card,
                only.is_some(),
                cardhealth::Unchecked::new(
                    "keys",
                    "The console key file",
                    format!("The key file could not be opened ({}).", error.message),
                    "Put the prod.keys of this card's console in the switch folder of the card, then check again.",
                ),
            ));
        }
    };
    let games = target.games_facts();
    // A card whose games live in the console's own storage is listed, not read: the check cannot open those files yet.
    if let Some(facts) = games.clone()
        && facts.home == cardgames::Home::Sysnand
    {
        return games_check_sysnand(target, facts, &card, only);
    }
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let health = match cardhealth::gather(
        &image,
        target.sd_root.as_deref(),
        &cardhealth::HealthOptions::default(),
    ) {
        Ok(health) => health,
        Err(error) => {
            return Ok(gamescheck::cannot_run(
                &card,
                only.is_some(),
                cardhealth::Unchecked::new(
                    "games_list",
                    "The list of games on the console storage",
                    format!(
                        "The console's list of games could not be read from the emuMMC ({error:#})."
                    ),
                    "Check that the card is plugged in and that this is the emuMMC you use, then check again.",
                ),
            ));
        }
    };
    stage(
        progress,
        "games_check",
        "check",
        "Getting the names of the games",
    )?;
    // Names the way the other screens give them: the card's own, else the Game names list on this computer; none known stays null.
    let (names, _) = name_book();
    let one = only
        .as_ref()
        .filter(|o| o.len() == 1)
        .and_then(|o| o.iter().next())
        .and_then(|id| u64::from_str_radix(id, 16).ok());
    let (mut meta, _) = app_metadata_for(target, &keys, one, None);
    fill_from_database(&mut meta, &names);
    let labels: BTreeMap<String, gamescheck::GameLabel> = meta
        .into_iter()
        .map(|(id, m)| {
            (
                id,
                gamescheck::GameLabel {
                    name: m.name.filter(|n| !n.is_empty()),
                    version: m.display_version.filter(|v| !v.is_empty()),
                },
            )
        })
        .collect();
    stage(
        progress,
        "games_check",
        "check",
        "Getting ready to check the games",
    )?;
    // The memory card's side, opened only when the card was proven to belong to this emuMMC.
    let mut unchecked: Vec<cardhealth::Unchecked> = health
        .unchecked
        .iter()
        .filter(|u| matches!(u.code, "card_pairing" | "card_not_given"))
        .cloned()
        .collect();
    let mut card_unavailable = unchecked.first().cloned();
    let sd_target = match (health.card_token_ok, target.sd_root.as_deref()) {
        (Some(true), Some(root)) => match sdi::SdTarget::for_image(root, &image) {
            Ok(sd) => Some(sd),
            Err(_) => {
                let note = cardhealth::Unchecked::new(
                    "card_pairing",
                    "Whether the card belongs to this emuMMC",
                    "The memory card could not be opened with this console's keys, so the games it keeps on the card were not read.",
                    "Check that the key file on the card belongs to this console, then check again.",
                );
                card_unavailable = Some(note.clone());
                unchecked.push(note);
                None
            }
        },
        (Some(false), _) => {
            let note = cardhealth::Unchecked::new(
                "card_pairing",
                "Whether the card belongs to this emuMMC",
                "This memory card belongs to another emuMMC's storage, so the games it keeps were not read.",
                "Check the emuMMC that goes with this card, then check again.",
            );
            card_unavailable = Some(note.clone());
            unchecked.push(note);
            None
        }
        _ => None,
    };
    let volume = nand::open_partition_rw(image.open_ro()?, image.base, &keys, "USER")
        .map_err(ApiError::from)?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options()).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!("the console storage is not a readable FAT volume: {e:?}"),
        )
    })?;
    let console_store = gamescheck::FatStore { fs: &fs };
    let card_store = sd_target.as_ref().map(|sd| gamescheck::CardStore {
        nintendo: &sd.nintendo,
        keys: sd.keys(),
    });
    let inputs = gamescheck::Inputs {
        card,
        inventory: &health.inventory,
        console_scan: health.console_scan.as_ref(),
        card_scan: card_store.as_ref().and(health.card_scan.as_ref()),
        console_store: Some(&console_store),
        card_store: card_store
            .as_ref()
            .map(|store| store as &dyn gamescheck::ContentStore),
        card_unavailable,
        labels: &labels,
        only,
        unchecked,
    };
    gamescheck::check(&inputs, progress)
}

/// The games check of a card whose games live in the console's own storage: the games are listed by name and every one is `not_checked`, in three plain
/// parts (the full check cannot open those files yet).
fn games_check_sysnand(
    target: &Target,
    facts: cardgames::GamesFacts,
    card: &str,
    only: Option<BTreeSet<String>>,
) -> ApiResult<gamescheck::GamesCheck> {
    let view = installed_titles_sysnand(target, facts, &NoProgress, false)?;
    let (names, _) = name_book();
    let games: Vec<(String, gamescheck::GameLabel)> = view
        .inventory
        .apps
        .iter()
        .map(|app| {
            let name =
                titlenames::resolve_known_game(&app.application_id, &names, &default_icon_dir())
                    .map(|known| known.name);
            (
                app.application_id.clone(),
                gamescheck::GameLabel {
                    name,
                    version: None,
                },
            )
        })
        .collect();
    let mut unchecked = Vec::new();
    if let Some(why) = view.sysnand.as_ref().and_then(|s| s.problem.as_ref()) {
        let mut note = cardhealth::Unchecked::new(
            "sysnand_games",
            "The games in the console's own storage",
            why.what_happened.clone(),
            why.what_to_do.clone(),
        );
        note.still_safe = why.still_safe.clone();
        unchecked.push(note);
    }
    let why = gamescheck::Reason {
        what_happened: "This card's games are in the console's own storage, and the full check cannot read those files yet.".into(),
        still_safe: "Nothing was changed, and nothing is known to be wrong with these games.".into(),
        what_to_do: "Nothing to do for now: the games work as before. If one of them misbehaves, install it again from a copy you trust.".into(),
    };
    Ok(gamescheck::not_read(
        card,
        &games,
        only.as_ref(),
        &why,
        unchecked,
    ))
}

/// What the safe clean-ups of the card health check would do (console storage only).
#[derive(Debug, Serialize)]
pub struct FixPlanView {
    /// The exact work: folders that miss the archive marker and empty hash folders to tidy.
    pub safe_fixes: cardhealth::SafeFixPlan,
    /// The health findings that offer a safe fix, in plain words.
    pub findings: Vec<cardhealth::Finding>,
    pub archive_bits: usize,
    pub empty_folders: usize,
    /// False when the card has nothing to clean up safely (building is then refused).
    pub fixable: bool,
    /// Pass this as `confirm` to `fix_build`; it changes whenever the work changes.
    pub plan_hash: String,
}

fn fix_view(
    label: Option<&str>,
    mut fixes: cardhealth::SafeFixPlan,
    findings: Vec<cardhealth::Finding>,
) -> FixPlanView {
    fixes.archive_bits.sort();
    fixes.empty_hash_folders.sort();
    let parts = vec![serde_json::json!({
        "archive_bits": fixes.archive_bits,
        "empty_hash_folders": fixes.empty_hash_folders,
    })];
    FixPlanView {
        archive_bits: fixes.archive_bits.len(),
        empty_folders: fixes.empty_hash_folders.len(),
        fixable: !fixes.is_empty(),
        findings: findings.into_iter().filter(|f| f.safe_fix).collect(),
        plan_hash: plan_hash("fix", label, &parts),
        safe_fixes: fixes,
    }
}

fn fix_plan_inner(target: &Target, image: &inst::Image) -> ApiResult<FixPlanView> {
    // Only the console storage is fixed, so the memory card is not read: the plan stays the same
    // whether or not the card is mounted.
    let inputs = cardhealth::gather(image, None, &cardhealth::HealthOptions::default())?;
    let report = cardhealth::analyze(&inputs);
    Ok(fix_view(
        target.label.as_deref(),
        report.safe_fixes,
        report.findings,
    ))
}

/// Read-only plan of the card health check's SAFE clean-ups: adding the archive marker the console
/// looks for and removing empty hash folders on the console storage. Nothing else is ever offered
/// as a fix. Build it with `fix_build`, apply the delta with `apply_delta` (undo included).
pub fn fix_plan(target: &Target, progress: &dyn Progress) -> ApiResult<FixPlanView> {
    target.require_can_change()?;
    let _guard = OperationGuard::acquire("fix_plan")?;
    stage(progress, "fix_plan", "check", "looking for safe clean-ups")?;
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    fix_plan_inner(target, &image)
}

/// Builds the safe clean-ups as a delta file (never the card itself, never the main card).
/// `confirm` is the `plan_hash` of `fix_plan`. The result is the shape of every build: apply the
/// delta with `apply_delta`; undoing it is applying the undo file the apply step saves.
pub fn fix_build(
    target: &Target,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    target.require_can_change()?;
    let _guard = OperationGuard::acquire("fix_build")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    stage(
        progress,
        "fix_build",
        "plan",
        "re-checking the card before cleaning up",
    )?;
    let keys = target.keys()?;
    let probe = inst::Image::file(&target.image, target.base_offset, &keys);
    let view = fix_plan_inner(target, &probe)?;
    check_confirm(&view.plan_hash, confirm, "fix plan")?;
    if !view.fixable {
        return Err(ApiError::refused("there is nothing to clean up safely"));
    }
    let plan = view.safe_fixes.clone();
    let (report, delta) = with_target(
        target,
        out,
        "card-health-fix",
        "card health: safe clean-up".to_string(),
        |image| {
            stage(
                progress,
                "fix_build",
                "write",
                "adding markers and removing empty folders",
            )?;
            let (bits, removed) = cardhealth::apply_safe_fixes(image, &plan)?;
            Ok(serde_json::json!({
                "archive_bits_set": bits,
                "empty_folders_removed": removed,
            }))
        },
    )?;
    Ok(BuildResult {
        plan_hash: view.plan_hash,
        delta,
        report,
        note: Some(
            "Only markers and empty folders on the console storage change. Apply the delta to the card; the undo file puts it back.".to_string(),
        ),
    })
}

#[derive(Debug, Serialize)]
pub struct FirmwareStatus {
    /// Firmware version of the emuMMC (for example "23.5.0"), when it could be read.
    pub installed: Option<String>,
}

pub fn firmware_status(target: &Target) -> ApiResult<FirmwareStatus> {
    let keys = target.keys()?;
    let report = nand::read_firmware(target.source()?, target.base_offset, &keys, "api")?;
    Ok(FirmwareStatus {
        installed: report.version.map(|v| v.as_triplet()),
    })
}

/// Read-only plan of installing the firmware in `firmware_dir` (a folder of `.nca` files) into the
/// emuMMC: what is added and removed. Writing it is only supported on an image file for now (the
/// `firmware-install` command); a card is not written by this step.
pub fn firmware_plan(
    target: &Target,
    firmware_dir: &Path,
    hardware: &str,
) -> ApiResult<fwinstall::PlanReport> {
    let hardware = match hardware {
        "mariko" => super::bootimages::Hardware::Mariko,
        "erista" => super::bootimages::Hardware::Erista,
        other => {
            return Err(ApiError::invalid(format!(
                "hardware must be mariko or erista, not {other}"
            )));
        }
    };
    let keys = target.keys()?;
    let analysis = fwinstall::analyze_image(
        &target.image,
        target.base_offset,
        firmware_dir,
        &keys,
        hardware,
    )?;
    Ok(analysis.report())
}

#[derive(Debug, Serialize)]
pub struct UndoInfo {
    /// The undo file written by the apply step, when it was found.
    pub path: Option<String>,
    pub exists: bool,
    pub delta_id: Option<String>,
    pub info: Option<DeltaInfo>,
}

/// Undo files the apply step left in the default delta folder (`undo-*`), newest first.
pub fn undo_files() -> ApiResult<Vec<UndoInfo>> {
    let dir = default_delta_dir();
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("undo-"))
                .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                .collect()
        })
        .unwrap_or_default();
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    Ok(found
        .into_iter()
        .map(|(_, path)| {
            let info = delta_info(&path).ok();
            UndoInfo {
                path: Some(path.display().to_string()),
                exists: true,
                delta_id: info.as_ref().map(|i| i.delta_id.clone()),
                info,
            }
        })
        .collect())
}

/// Undoing an applied delta is applying its undo file (the same format with old and new swapped)
/// through the same guarded step: the card must still hold exactly the delta's result.
pub fn undo_delta(
    undo_file: &Path,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<ApplyResult> {
    apply_delta(undo_file, confirm, None, progress)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MoveRunOptions {
    /// Skip reading every copy back before deleting the source (faster, trusts the write).
    #[serde(default)]
    pub fast: bool,
}

fn move_destination(to: &str) -> ApiResult<cardhealth::Storage> {
    match to {
        "nand" => Ok(cardhealth::Storage::Console),
        "sd" => Ok(cardhealth::Storage::Card),
        other => Err(ApiError::invalid(format!(
            "\"{other}\" is not a storage: use nand (console storage) or sd (memory card)"
        ))),
    }
}

// ---------------------------------------------------------------------------------------------
// The finish journal and the undo gate

/// Where the finish journal lives: next to the delta folder (`~/switch-sd-backups/finish-journal.json`).
pub fn finish_journal_path() -> PathBuf {
    default_delta_dir()
        .parent()
        .map(|p| p.join("finish-journal.json"))
        .unwrap_or_else(|| PathBuf::from("finish-journal.json"))
}

fn open_journal(path: &Path) -> ApiResult<finishjournal::Journal> {
    finishjournal::Journal::load(path).map_err(|message| ApiError::new(ErrorCode::Io, message))
}

fn storage_name(side: &str) -> &'static str {
    if side == "sd" {
        "memory card"
    } else {
        "console storage"
    }
}

/// Refuses an undo file (the card writer's low-level safety net) whose application would leave a game
/// without its files: the undo file of a change whose FINISH step already ran, because the finish
/// deleted files from the memory card that no delta can bring back. Two cases, both recognised by the
/// bytes the undo file expects on the card, never by name:
/// * a move that was finished (the old storage's files are gone): the way back is moving the game
///   back, which is what "move back" does;
/// * the removal of a game stored on the memory card whose finish deleted its card files.
///
/// Anything else (an install, a firmware, a change that is not finished yet) passes untouched.
fn undo_gate(path: &Path, journal_path: &Path) -> ApiResult<()> {
    let (manifest, _) = ov::read_manifest(path)?;
    if manifest.kind != "undo" {
        return Ok(());
    }
    let journal = open_journal(journal_path)?;
    match journal.finished_entry_of_undo(&manifest) {
        Some(entry) if entry.kind == finishjournal::Kind::Move => Err(ApiError::refused(format!(
            "This undo file belongs to a move that was already finished: the game's files were removed from the {} afterwards, so putting the old records back would leave the game without its files. Move the game back instead: that is the way to undo a move.",
            storage_name(entry.from_storage())
        ))
        .hint("move_plan")),
        Some(_) => Err(ApiError::refused(
            "This undo file belongs to the removal of a game whose files on the memory card were deleted when the removal was finished, so putting the game's records back would leave it without its files. Add the game again from its package instead.",
        )),
        None => Ok(()),
    }
}

fn application_in(inventory: &titles::Inventory, title: u64) -> ApiResult<&titles::App> {
    inventory
        .apps
        .iter()
        .find(|a| {
            a.records
                .iter()
                .any(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(title))
        })
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("{title:016x} is not installed"),
            )
        })
}

/// The inventory of the card with the memory card's entries (needs the mounted card).
fn inventory_of(target: &Target) -> ApiResult<titles::Inventory> {
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let sd_root = target
        .sd_root
        .as_ref()
        .ok_or_else(|| ApiError::invalid("this needs the mounted memory card (sd_root)"))?;
    let sd = sdi::SdTarget::for_image(sd_root, &image)?;
    Ok(sdi::inventory_with_sd(&image, &sd)?)
}

// ---------------------------------------------------------------------------------------------
// Move: plan, build, finish

/// Runs the move engine on `image`. The memory card's files are written directly (on the mounted
/// card); the console storage is written into the image's overlay (a delta) or the image file.
/// `finishing` is the second half of a move: when everything is already where it should be that is
/// success (the same call can be repeated), not a refusal.
#[allow(clippy::too_many_arguments)]
fn move_body(
    image: &inst::Image,
    sd_root: &Path,
    title: u64,
    destination: cardhealth::Storage,
    nand_writable: bool,
    fast: bool,
    finishing: bool,
    timestamp: u32,
    progress: &dyn Progress,
) -> ApiResult<serde_json::Value> {
    use super::preflight::{SystemProbe, VolumeProbe};
    let sd = sdi::SdTarget::for_image(sd_root, image)?;
    let inventory = sdi::inventory_with_sd(image, &sd)?;
    let application = application_in(&inventory, title)?;
    let app_id = u64::from_str_radix(&application.application_id, 16)
        .map_err(|_| ApiError::new(ErrorCode::Internal, "bad application id"))?;
    let job = mover::MoveJob {
        image,
        target: &sd,
        sd_root,
        timestamp,
        nand_writable,
    };
    let free = match destination {
        cardhealth::Storage::Console => image.user_free_bytes().ok(),
        cardhealth::Storage::Card => SystemProbe.probe(sd_root).free_bytes,
    };
    let mut plan = moveplan::plan(&inventory, title, destination, free);
    let pending = mover::pending(&job, app_id, destination)?;
    if pending.is_empty() && finishing {
        return Ok(serde_json::json!({
            "application": application.application_id,
            "pending": pending,
            "report": null,
            "already_complete": true,
        }));
    }
    if !pending.is_empty() {
        plan.refusals
            .retain(|(code, _)| *code != moveplan::MoveRefusal::AlreadyThere);
    }
    if !plan.refusals.is_empty() {
        return Err(ApiError::refused(
            plan.refusals
                .iter()
                .map(|(c, m)| format!("{c:?}: {m}"))
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    if pending.is_empty() {
        return Err(ApiError::refused(format!(
            "nothing to do: the game is already completely on the {}",
            plan.to
        )));
    }
    stage(
        progress,
        "move",
        "copy",
        "moving the game's files and records",
    )?;
    let report = mover::apply(
        &job,
        app_id,
        destination,
        &mover::MoveOptions {
            verify_readback: !fast,
        },
    )?;
    Ok(
        serde_json::json!({ "application": application.application_id, "pending": pending, "report": report }),
    )
}

/// Builds a move: copies the game's files to the memory card (or back) and records the console-side
/// changes in a delta file. `confirm` is the `plan_hash` of `move_plan`. Apply the delta with
/// `apply_delta`, then call `move_finish` to remove what is left on the old storage. Undoing a move is
/// moving the game back: the same engine in the other direction, as many times as wanted.
pub fn move_build(
    target: &Target,
    title: &str,
    to: &str,
    options: &MoveRunOptions,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    target.require_can_change()?;
    let _guard = OperationGuard::acquire("move_build")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    move_destination(to)?;
    if target.sd_root.is_none() {
        return Err(ApiError::invalid(
            "a move needs the mounted memory card (sd_root)",
        ));
    }
    // A damaged journal is found before anything is copied, not after.
    open_journal(&finish_journal_path())?;
    stage(
        progress,
        "move_build",
        "plan",
        "re-planning against the current card",
    )?;
    let view = move_plan(target, title, to, progress)?;
    check_confirm(&view.plan_hash, confirm, "move plan")?;
    move_build_run(target, title, to, options, out, view.plan_hash, progress)
}

/// The part of a move build after the plan was confirmed (shared with `move_repair_build`).
fn move_build_run(
    target: &Target,
    title: &str,
    to: &str,
    options: &MoveRunOptions,
    out: &BuildOutput,
    plan_hash: String,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    let id = parse_title_id(title)?;
    let destination = move_destination(to)?;
    let sd_root = target
        .sd_root
        .clone()
        .ok_or_else(|| ApiError::invalid("a move needs the mounted memory card (sd_root)"))?;
    let journal_path = finish_journal_path();
    open_journal(&journal_path)?;
    let timestamp = out.timestamp.unwrap_or_else(inst::unix_now);
    let direct = !target.is_card && out.write_image_directly;
    let (report, delta) = with_target(
        target,
        out,
        &format!("move-{id:016x}-{to}"),
        format!("move {id:016x} to {to}"),
        |image| {
            move_body(
                image,
                &sd_root,
                id,
                destination,
                true,
                options.fast,
                false,
                timestamp,
                progress,
            )
        },
    )?;
    let mut note = if direct {
        "The image file was written directly.".to_string()
    } else {
        "The game's files are already on the card; the console records only exist once the delta is applied. Then call move_finish to clean up the old storage.".to_string()
    };
    if let Err(message) = record_built_move(
        &journal_path,
        target.label.as_deref(),
        &report,
        to,
        delta.as_ref(),
        direct,
    ) {
        note.push_str(&format!(
            " The move could not be written to the finish journal ({message}), so the undo file of this move will not be recognised as unsafe once the move is finished."
        ));
    }
    Ok(BuildResult {
        plan_hash,
        delta,
        report,
        note: Some(note),
    })
}

fn record_built_move(
    journal_path: &Path,
    label: Option<&str>,
    report: &serde_json::Value,
    to: &str,
    delta: Option<&DeltaBuilt>,
    finished: bool,
) -> Result<(), String> {
    let application = report["application"]
        .as_str()
        .ok_or("the move did not name its application")?;
    let manifest = match delta {
        Some(d) => Some(
            ov::read_manifest(Path::new(&d.path))
                .map_err(|e| e.to_string())?
                .0,
        ),
        None => None,
    };
    let now = u64::from(inst::unix_now());
    let mut journal = finishjournal::Journal::load(journal_path)?;
    journal.record_move(
        label,
        application,
        to,
        delta
            .zip(manifest.as_ref())
            .map(|(d, m)| (d.path.as_str(), d.delta_id.as_str(), m)),
        now,
    );
    if finished {
        journal.record_move_finished(label, application, to, now);
    }
    journal.save(journal_path)
}

/// The second half of a move after its delta was applied: removes the old storage's files and
/// list entries. Writes only the memory card's files (the console storage is opened read-only).
/// `confirm` repeats the title id. When everything is already in place the answer is a success with
/// `already_complete: true`, so the call can be repeated safely.
pub fn move_finish(
    target: &Target,
    title: &str,
    to: &str,
    options: &MoveRunOptions,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<serde_json::Value> {
    let _guard = OperationGuard::acquire("move_finish")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    let id = parse_title_id(title)?;
    if parse_title_id(confirm).ok() != Some(id) {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            "confirm must repeat the title id",
        )
        .hint("pass the 16-digit title id as confirm"));
    }
    let destination = move_destination(to)?;
    let sd_root = target
        .sd_root
        .clone()
        .ok_or_else(|| ApiError::invalid("a move needs the mounted memory card (sd_root)"))?;
    let journal_path = finish_journal_path();
    open_journal(&journal_path)?;
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let nand_writable = inst::check_image_target(&target.image).is_ok();
    let mut value = move_body(
        &image,
        &sd_root,
        id,
        destination,
        nand_writable,
        options.fast,
        true,
        inst::unix_now(),
        progress,
    )?;
    let application = value["application"].as_str().unwrap_or("").to_string();
    let recorded = finishjournal::Journal::load(&journal_path).and_then(|mut journal| {
        let found = journal.record_move_finished(
            target.label.as_deref(),
            &application,
            to,
            u64::from(inst::unix_now()),
        );
        if found.is_some() {
            journal.save(&journal_path)?;
        }
        Ok(())
    });
    if let Err(message) = recorded {
        value["journal_warning"] = serde_json::json!(message);
    }
    Ok(value)
}

// ---------------------------------------------------------------------------------------------
// The work queue (core::queue): add operations, then run it

/// The queue as a screen shows it: every item plus its plain-words state.
#[derive(Debug, Serialize)]
pub struct QueueView {
    pub path: String,
    pub queue: super::queue::Queue,
    /// Item id -> "waiting" | "in progress (...)" | "ready to apply" | "done" | "needs attention: ...".
    pub state_text: BTreeMap<u64, String>,
    /// Item id -> short name (package file name, "remove ID", "move ID to nand").
    pub labels: BTreeMap<u64, String>,
}

/// Lists the queue (`~/.switch-sd-mgr/queue.json`).
pub fn queue_view() -> ApiResult<QueueView> {
    let path = super::queue::default_path();
    let queue = super::queue::Queue::load(&path)?;
    let state_text = queue
        .items
        .iter()
        .map(|i| (i.id, super::queue::describe_state(i)))
        .collect();
    let labels = queue.items.iter().map(|i| (i.id, i.label())).collect();
    Ok(QueueView {
        path: path.display().to_string(),
        queue,
        state_text,
        labels,
    })
}

fn queue_edit(edit: impl FnOnce(&mut super::queue::Queue) -> ApiResult<u64>) -> ApiResult<u64> {
    let path = super::queue::default_path();
    let _lock = super::queue::QueueLock::acquire(&path)?;
    let mut queue = super::queue::Queue::load(&path)?;
    let id = edit(&mut queue)?;
    queue.save(&path)?;
    Ok(id)
}

/// Adds installing `package` to the queue; returns the new item id. Only the queue file changes.
pub fn queue_add_install(
    spec: TargetSpec,
    package: &Path,
    options: &InstallOptions,
) -> ApiResult<u64> {
    let keys = spec
        .keys
        .as_deref()
        .and_then(|k| nand::Keys::load(Path::new(k)).ok());
    queue_edit(|q| {
        q.add_install(
            package,
            spec,
            keys.as_ref(),
            options.to_sd,
            options.reinstall,
            options.allow_downgrade,
        )
    })
}

/// Adds removing a game (or update, or DLC) to the queue; returns the new item id.
pub fn queue_add_uninstall(
    spec: TargetSpec,
    title_id: &str,
    options: &UninstallOptions,
) -> ApiResult<u64> {
    queue_edit(|q| {
        q.add_uninstall(
            title_id,
            spec,
            options.keep_tickets,
            options.cascade,
            options.unverified_ok,
        )
    })
}

/// Adds a move to the queue (`to` = "nand" or "sd"); returns the new item id.
pub fn queue_add_move(spec: TargetSpec, title_id: &str, to: &str) -> ApiResult<u64> {
    queue_edit(|q| q.add_move(title_id, to, spec))
}

/// Removes finished items (or everything with `all`); returns how many were removed.
pub fn queue_clear(all: bool) -> ApiResult<usize> {
    let path = super::queue::default_path();
    let _lock = super::queue::QueueLock::acquire(&path)?;
    let mut queue = super::queue::Queue::load(&path)?;
    let removed = queue.clear(all);
    queue.save(&path)?;
    Ok(removed)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueueRunOptions {
    /// Plan only.
    #[serde(default)]
    pub dry_run: bool,
    /// Also write the prepared deltas to the card through the helper (needs `confirmed`).
    #[serde(default)]
    pub apply: bool,
    /// The person said yes to writing the card.
    #[serde(default)]
    pub confirmed: bool,
}

/// Runs the queue once (safe to call again after any stop). With `apply` the prepared deltas are
/// written to the card through the helper, and `confirmed` must be true.
pub fn queue_run(
    options: &QueueRunOptions,
    progress: &dyn Progress,
) -> ApiResult<super::queue::RunReport> {
    if options.apply && !options.dry_run && !options.confirmed {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            "applying writes to the card: pass confirmed = true after the person agreed",
        ));
    }
    let executor = super::queue::ApiExecutor::default();
    super::queue::run(
        &super::queue::default_path(),
        &executor,
        &super::queue::RunOptions {
            dry_run: options.dry_run,
            apply: options.apply && !options.dry_run,
            fault_at: None,
        },
        progress,
    )
}

// ---------------------------------------------------------------------------------------------
// Move repair: a game left half moved

/// One way out of a half-done move, named by where the game ends up.
#[derive(Debug, Serialize)]
pub struct MoveRepairChoiceView {
    /// `keep-on-console`, `finish-move-to-card`, `keep-on-card` or `finish-move-to-console`: what
    /// `move_repair_build` takes.
    pub choice: String,
    /// `console storage` or `memory card`: where the game lives afterwards.
    pub ends_on: &'static str,
    /// `nand` or `sd`: the `to` of `move_finish` once the delta of this choice was applied.
    pub to: &'static str,
    /// One plain sentence: what this choice does.
    pub summary: String,
    pub repair: cardhealth::RepairPlan,
    /// What `move_repair_build` needs as `confirm` for THIS choice.
    pub plan_hash: String,
}

/// A game stuck half way through a move, with both ways out. Card health cannot know which way the
/// move was heading, so it never picks one: the person chooses.
#[derive(Debug, Serialize)]
pub struct MoveRepairPlanView {
    pub application_id: String,
    /// Why the game counts as half moved, in plain words.
    pub evidence: Vec<String>,
    /// `console storage` or `memory card`: where the console's records point now.
    pub recorded_on: &'static str,
    pub choices: Vec<MoveRepairChoiceView>,
    pub note: String,
}

fn move_repair_inner(
    target: &Target,
    title: &str,
) -> ApiResult<(cardhealth::HalfMove, MoveRepairPlanView)> {
    let id = parse_title_id(title)?;
    let sd_root = target
        .sd_root
        .clone()
        .ok_or_else(|| ApiError::invalid("this needs the mounted memory card (sd_root)"))?;
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let inputs = cardhealth::gather(
        &image,
        Some(&sd_root),
        &cardhealth::HealthOptions::default(),
    )?;
    let application = application_in(&inputs.inventory, id)?
        .application_id
        .clone();
    let half = cardhealth::detect_half_moves(&inputs)
        .into_iter()
        .find(|h| h.application_id == application)
        .ok_or_else(|| {
            ApiError::refused(format!(
                "The card check finds nothing left half done for {application}. If you want to move a game, use a normal move."
            ))
            .hint("move_plan")
        })?;
    let mut choices = Vec::new();
    for direction in [
        cardhealth::RepairDirection::RollForward,
        cardhealth::RepairDirection::RollBack,
    ] {
        let Some(repair) = cardhealth::repair_plan(&inputs, &half, direction) else {
            continue;
        };
        let ends_on = half.ends_on(direction);
        let to = if ends_on == "memory card" {
            "sd"
        } else {
            "nand"
        };
        let choice = half.choice_name(direction);
        let parts = vec![serde_json::json!({
            "application": half.application_id,
            "choice": choice,
            "to": to,
            "evidence": half.evidence,
            "steps": repair.steps.iter().map(|s| s.description.as_str()).collect::<Vec<_>>(),
            "bytes": repair.bytes_involved,
        })];
        choices.push(MoveRepairChoiceView {
            plan_hash: plan_hash("move_repair", target.label.as_deref(), &parts),
            summary: half.choice_summary(direction),
            choice,
            ends_on,
            to,
            repair,
        });
    }
    if choices.is_empty() {
        return Err(ApiError::refused(
            "Some of this game's files exist on neither the console storage nor the memory card, so it cannot be repaired from this card. Nothing was changed.",
        )
        .hint("add the game again from its package"));
    }
    let view = MoveRepairPlanView {
        application_id: half.application_id.clone(),
        evidence: half.evidence.clone(),
        recorded_on: half.to,
        choices,
        note: "The card cannot tell which way the move was heading, so both ways out are offered. Nothing is deleted until the copy that stays has been checked; saves are never touched.".to_string(),
    };
    Ok((half, view))
}

/// Read-only: a game left half moved (a move that was interrupted or failed) and the two ways out,
/// each named by where the game ends up (`keep-on-console` / `finish-move-to-card` when the records
/// point at the console storage, `keep-on-card` / `finish-move-to-console` when they point at the card).
/// Refused when the game is not half moved. Needs the mounted card (`sd_root`).
pub fn move_repair_plan(
    target: &Target,
    title: &str,
    progress: &dyn Progress,
) -> ApiResult<MoveRepairPlanView> {
    target.require_can_change()?;
    let _guard = OperationGuard::acquire("move_repair_plan")?;
    stage(
        progress,
        "move_repair_plan",
        "check",
        "looking at the half done move",
    )?;
    Ok(move_repair_inner(target, title)?.1)
}

/// Builds the chosen way out of a half-done move: the same engine and the same result shape as
/// `move_build` (the game's files go to the chosen storage on the mounted card, the console-side
/// changes into a delta). `choice` is one of the plan's `choices[].choice` (the old `forward` and
/// `back` are still accepted); `confirm` is that choice's `plan_hash`. Apply the delta with
/// `apply_delta`, then call `move_finish` with the choice's `to`.
pub fn move_repair_build(
    target: &Target,
    title: &str,
    choice: &str,
    options: &MoveRunOptions,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    target.require_can_change()?;
    let _guard = OperationGuard::acquire("move_repair_build")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    open_journal(&finish_journal_path())?;
    stage(
        progress,
        "move_repair_build",
        "plan",
        "re-checking the half done move",
    )?;
    let (half, view) = move_repair_inner(target, title)?;
    let direction = cardhealth::parse_repair_choice(&half, choice).map_err(ApiError::invalid)?;
    let wanted = half.choice_name(direction);
    let chosen = view
        .choices
        .iter()
        .find(|c| c.choice == wanted)
        .ok_or_else(|| {
            ApiError::refused(format!(
                "\"{wanted}\" is not possible for this game: some of its files exist on neither storage. Nothing was changed."
            ))
        })?;
    check_confirm(&chosen.plan_hash, confirm, "move repair plan")?;
    move_build_run(
        target,
        title,
        chosen.to,
        options,
        out,
        chosen.plan_hash.clone(),
        progress,
    )
}

/// Reads an icon from the icon cache as a `data:image/jpeg;base64,...` URL for the GUI. Only files
/// inside the icon cache folder are served.
pub fn icon_data_url(path: &Path) -> ApiResult<String> {
    let dir = std::fs::canonicalize(default_icon_dir())
        .map_err(|_| ApiError::new(ErrorCode::NotFound, "there is no icon cache yet"))?;
    let file = std::fs::canonicalize(path).map_err(|_| {
        ApiError::new(
            ErrorCode::NotFound,
            format!("{} does not exist", path.display()),
        )
    })?;
    if !file.starts_with(&dir) {
        return Err(ApiError::new(
            ErrorCode::PathNotAllowed,
            "only files in the icon cache are served",
        ));
    }
    let bytes = std::fs::read(&file)?;
    Ok(format!("data:image/jpeg;base64,{}", base64_encode(&bytes)))
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Clone to a new SD card: the read-only plan (docs/PRODUCT_DESIGN.md section 9.2)

/// What the person asks `clone_plan` for. The same fields on every face (`games clone-plan` flags, the
/// MCP tool's arguments and the app's command).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClonePlanRequest {
    /// `card:LABEL` (an attached card, read only), a mounted folder (the FAT32 side only) or a disk image file.
    pub source: String,
    /// prod.keys, to name the games inside the emuMMC; found automatically when not given.
    #[serde(default)]
    pub keys: Option<String>,
    /// The categories to keep (ids, or lists of them separated by commas); the defaults when absent.
    #[serde(default)]
    pub keep: Option<Vec<String>>,
    /// Games on the memory card to leave out, by application id.
    #[serde(default)]
    pub skip_game: Vec<String>,
    /// Folders to leave out (paths from the card's root).
    #[serde(default)]
    pub skip_folder: Vec<String>,
    /// `A`, `B` or `C`, or `partition`, `file`, `files-only`.
    #[serde(default)]
    pub layout: Option<String>,
    /// The destination: `card:LABEL` or a disk image file (only its size is used).
    #[serde(default)]
    pub to: Option<String>,
    /// The destination as a plain size in bytes, for planning.
    #[serde(default)]
    pub to_size: Option<u64>,
    /// Free space to keep, as a percent of the card (default 3).
    #[serde(default)]
    pub margin_percent: Option<u64>,
    /// Cluster size of the new FAT32 volume in KiB: 4, 8, 16, 32 or 64 (default 64).
    #[serde(default)]
    pub cluster_kib: Option<u64>,
}

/// The wording of design section 9.2 for a clone that would write the main card.
fn refuse_main_destination(main_label: &str) -> ApiError {
    ApiError::refused(format!(
        "The main card ({main_label}) is never offered as a clone destination. It can be chosen only in a separate step that asks for the card's label and size and needs a verified saved copy of that card made in this session."
    ))
    .hint("choose another card, an image file, or a size in bytes")
    .safe("Nothing was read from or written to either card.")
}

fn refuse_same_card() -> ApiError {
    ApiError::refused(
        "The destination is the same card as the source: a clone copies from one card to another.",
    )
    .hint("choose a different card as the destination")
    .safe("Nothing was written; the source is only ever read.")
}

fn clone_destination(
    request: &ClonePlanRequest,
    main_label: &str,
) -> ApiResult<(super::cloneplan::Destination, Vec<String>, Option<String>)> {
    use super::cloneplan::{DestKind, Destination};
    if request.to.is_some() && request.to_size.is_some() {
        return Err(ApiError::invalid(
            "give the destination once: either `to` (a card or an image file) or `to_size`",
        ));
    }
    if let Some(size) = request.to_size {
        if size == 0 {
            return Err(ApiError::invalid("to_size must be more than zero bytes"));
        }
        return Ok((Destination::size(size), Vec::new(), None));
    }
    let Some(to) = request
        .to
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    else {
        return Ok((Destination::none(), Vec::new(), None));
    };
    if let Some(label) = cards::card_ref(to) {
        // Not the testing lock: a clone ERASES its destination, and the main card is the card people clone FROM.
        // The lifted lock does not make it a place to copy to.
        if guard::is_main_label(label, main_label) {
            return Err(refuse_main_destination(main_label));
        }
        let all = cards::list_cards(main_label)?;
        let card = all
            .iter()
            .find(|c| {
                c.partitions.iter().any(|p| {
                    p.label
                        .as_deref()
                        .is_some_and(|l| l.eq_ignore_ascii_case(label))
                })
            })
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!("No attached USB card has a partition labelled \"{label}\""),
                )
                .hint("only USB or removable cards are listed (see `cards`); an internal disk is never a destination")
            })?;
        if card.role == "main_card"
            || card.partitions.iter().any(|p| {
                p.label
                    .as_deref()
                    .is_some_and(|l| guard::is_main_label(l, main_label))
            })
        {
            return Err(refuse_main_destination(main_label));
        }
        let mounts: Vec<String> = card
            .partitions
            .iter()
            .flat_map(|p| p.mounted_at.iter().cloned())
            .collect();
        let dest = Destination {
            kind: DestKind::Card,
            label: card
                .partitions
                .iter()
                .filter_map(|p| p.label.clone())
                .find(|l| l.eq_ignore_ascii_case(label)),
            path: None,
            size_bytes: Some(card.size_bytes),
            model: card.model.clone(),
            partitions: card
                .partitions
                .iter()
                .map(|p| (p.label.clone(), p.fstype.clone(), p.size_bytes))
                .collect(),
        };
        return Ok((dest, mounts, Some(card.device.clone())));
    }
    let path = std::fs::canonicalize(to).map_err(|e| {
        ApiError::new(
            if e.kind() == std::io::ErrorKind::NotFound {
                ErrorCode::NotFound
            } else {
                ErrorCode::Io
            },
            format!("the destination {to} cannot be opened: {e}"),
        )
        .hint("use card:LABEL, an existing image file, or to_size for a plain size")
    })?;
    let meta = std::fs::metadata(&path)?;
    if !meta.is_file() {
        return Err(ApiError::refused(format!(
            "{} is not an image file: a destination is a card by label, an image file or a size, never a device or a folder",
            path.display()
        ))
        .safe("Nothing was read from or written to it."));
    }
    let dest = Destination {
        kind: DestKind::Image,
        label: None,
        path: Some(path.display().to_string()),
        size_bytes: Some(meta.len()),
        model: None,
        partitions: Vec::new(),
    };
    Ok((dest, Vec::new(), None))
}

/// Read-only plan of cloning a card: what is on the source grouped in plain categories, what is kept,
/// three destination layouts and whether the selection fits the destination. Reads the source (a card,
/// a folder or an image) and writes nothing anywhere; the destination is only looked at (a card's
/// identity and size, an image file's length, or a number). The main card may be the source and is
/// refused as a destination; the source and the destination must be different. The `plan_hash` in the
/// result covers the source, the selection, the layout and the destination (it will be the `confirm`
/// of the later build step).
pub fn clone_plan(
    request: &ClonePlanRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<serde_json::Value> {
    use super::{cloneplan, clonescan};
    // Everything that can be wrong in the request itself, before anything is read.
    let layout = match request
        .layout
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        Some(text) => Some(cloneplan::Layout::parse(text).ok_or_else(|| {
            ApiError::invalid(format!(
                "`{text}` is not a layout: use A, B or C (partition, file, files-only)"
            ))
        })?),
        None => None,
    };
    let plan_request = cloneplan::PlanRequest {
        keep: request.keep.clone(),
        skip_games: request.skip_game.clone(),
        skip_folders: request.skip_folder.clone(),
        layout,
        margin_percent: request
            .margin_percent
            .unwrap_or(cloneplan::DEFAULT_MARGIN_PERCENT),
        cluster_kib: request
            .cluster_kib
            .unwrap_or(cloneplan::DEFAULT_CLUSTER_KIB),
    };
    let watch = cloneplan::prepare_skip_folders(&request.skip_folder)?;
    let (destination, dest_mounts, dest_device) = clone_destination(request, main_label)?;
    let _guard = OperationGuard::acquire("clone_plan")?;
    stage(progress, "clone_plan", "open", "opening the source card")?;
    let opened = clonescan::open_source(&request.source, main_label)?;
    // The source and the destination must be different things.
    let same = match destination.kind {
        cloneplan::DestKind::Card => {
            let by_device = opened.device.is_some() && opened.device == dest_device;
            let by_label = opened.kind == clonescan::SourceKind::Card
                && match (opened.label.as_deref(), destination.label.as_deref()) {
                    (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                    _ => false,
                };
            let by_mount = opened.path.as_ref().is_some_and(|source| {
                dest_mounts
                    .iter()
                    .any(|mount| source.starts_with(std::path::Path::new(mount)))
            });
            by_device || by_label || by_mount
        }
        cloneplan::DestKind::Image => {
            let dest = destination.path.as_deref().map(std::path::Path::new);
            match (opened.path.as_deref(), dest) {
                (Some(source), Some(dest)) => dest == source || dest.starts_with(source),
                _ => false,
            }
        }
        _ => false,
    };
    if same {
        return Err(refuse_same_card());
    }
    let keys = {
        let spec = TargetSpec {
            keys: request.keys.clone(),
            ..TargetSpec::default()
        };
        find_keys(&spec, opened.sd_root.as_deref()).ok()
    };
    let options = clonescan::ScanOptions {
        source: request.source.clone(),
        main_label: main_label.to_string(),
        keys,
        watch,
    };
    let scan = clonescan::scan_opened(opened, &options, progress)?;
    stage(progress, "clone_plan", "plan", "working out what fits")?;
    cloneplan::build_plan(&scan, &destination, &plan_request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::guard::test_serial;

    struct Recording(Mutex<Vec<String>>);
    impl Progress for Recording {
        fn report(&self, event: &ProgressEvent) {
            self.0.lock().unwrap().push(event.stage.clone());
        }
    }

    // The operation lock and the cancel flag are process-wide: tests that use them hold `test_serial()` (one lock shared with the other test modules).

    #[test]
    fn errors_have_stable_codes_and_serialize() {
        let e = ApiError::refused("no").hint("do x");
        let json = serde_json::to_value(&e).unwrap();
        assert_eq!(json["code"], "refused");
        assert_eq!(json["hint"], "do x");
        let from_anyhow: ApiError = anyhow!("the main card is refused").into();
        assert_eq!(from_anyhow.code, ErrorCode::Refused);
        let io: ApiError = std::io::Error::other("disk").into();
        assert_eq!(io.code, ErrorCode::Io);
    }

    #[test]
    fn only_one_heavy_operation_runs_at_a_time() {
        let _serial = test_serial();
        let first = OperationGuard::acquire("install_build").unwrap();
        assert_eq!(current_operation().as_deref(), Some("install_build"));
        let second = OperationGuard::acquire("export_nsp");
        assert_eq!(second.err().map(|e| e.code), Some(ErrorCode::Busy));
        drop(first);
        assert!(current_operation().is_none());
        assert!(OperationGuard::acquire("export_nsp").is_ok());
    }

    #[test]
    fn cancellation_stops_at_the_next_stage_and_resets_for_the_next_operation() {
        let _serial = test_serial();
        let guard = OperationGuard::acquire("t").unwrap();
        let recording = Recording(Mutex::new(Vec::new()));
        assert!(stage(&recording, "t", "one", "m").is_ok());
        request_cancel();
        let cancelled = stage(&recording, "t", "two", "m");
        assert_eq!(cancelled.err().map(|e| e.code), Some(ErrorCode::Cancelled));
        assert_eq!(recording.0.lock().unwrap().as_slice(), ["one"]);
        drop(guard);
        let _again = OperationGuard::acquire("t2").unwrap();
        assert!(!cancel_requested());
    }

    #[test]
    fn title_ids_must_be_sixteen_hex_digits() {
        assert_eq!(
            parse_title_id("0x01005d100807a000").unwrap(),
            0x01005d100807a000
        );
        assert_eq!(
            parse_title_id("01005d100807a000").unwrap(),
            0x01005d100807a000
        );
        assert!(parse_title_id("1234").is_err());
        assert!(parse_title_id("zzzzzzzzzzzzzzzz").is_err());
    }

    #[test]
    fn plan_hashes_change_with_the_plan_and_the_card() {
        let a = plan_hash(
            "install",
            Some("SWITCHTEST"),
            &[serde_json::json!({"x": 1})],
        );
        assert_eq!(
            a,
            plan_hash(
                "install",
                Some("SWITCHTEST"),
                &[serde_json::json!({"x": 1})]
            )
        );
        assert_ne!(
            a,
            plan_hash(
                "install",
                Some("SWITCHTEST"),
                &[serde_json::json!({"x": 2})]
            )
        );
        assert_ne!(
            a,
            plan_hash("install", Some("OTHER"), &[serde_json::json!({"x": 1})])
        );
        assert_ne!(
            a,
            plan_hash(
                "uninstall",
                Some("SWITCHTEST"),
                &[serde_json::json!({"x": 1})]
            )
        );
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn a_missing_or_wrong_confirmation_is_refused_without_revealing_the_expected_value() {
        assert!(check_confirm("abc", "abc", "plan").is_ok());
        for given in ["", "abd"] {
            let e = check_confirm("abc", given, "plan").unwrap_err();
            assert_eq!(e.code, ErrorCode::ConfirmationRequired);
            assert!(!e.message.contains("abc") && !e.hint.clone().unwrap().contains("abc"));
        }
    }

    #[test]
    fn the_path_policy_allows_only_listed_roots_and_resolves_symlinks() {
        let base =
            std::env::temp_dir().join(format!("switch-sd-mgr-api-policy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let allowed = base.join("allowed");
        let other = base.join("other");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(allowed.join("a.nsp"), b"x").unwrap();
        std::fs::write(other.join("b.nsp"), b"x").unwrap();
        let policy = PathPolicy::new([allowed.clone()]);
        assert!(policy.check(&allowed.join("a.nsp")).is_ok());
        // A new output file below an allowed folder is fine; below another folder it is not.
        assert!(policy.check(&allowed.join("new.delta")).is_ok());
        assert_eq!(
            policy.check(&other.join("b.nsp")).unwrap_err().code,
            ErrorCode::PathNotAllowed
        );
        assert_eq!(
            policy
                .check(&allowed.join("..").join("other").join("b.nsp"))
                .unwrap_err()
                .code,
            ErrorCode::PathNotAllowed
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(other.join("b.nsp"), allowed.join("link.nsp")).unwrap();
            assert_eq!(
                policy.check(&allowed.join("link.nsp")).unwrap_err().code,
                ErrorCode::PathNotAllowed,
                "a symlink out of the allowed folder is refused"
            );
        }
        assert_eq!(
            policy.check(Path::new("/dev/sda")).unwrap_err().code,
            ErrorCode::PathNotAllowed
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn targets_need_an_image_and_keys() {
        assert_eq!(
            resolve_target(&TargetSpec::default(), MAIN_CARD_LABEL)
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
        let missing = TargetSpec {
            image: "/nonexistent/image.img".into(),
            ..Default::default()
        };
        assert_eq!(
            resolve_target(&missing, MAIN_CARD_LABEL).unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn an_image_target_defaults_to_the_partition_image_offset() {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-api-target-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("a.img");
        let keys = dir.join("prod.keys");
        std::fs::write(&image, b"x").unwrap();
        std::fs::write(&keys, b"master_key_00 = 00").unwrap();
        let target = resolve_target(
            &TargetSpec {
                image: image.display().to_string(),
                keys: Some(keys.display().to_string()),
                ..Default::default()
            },
            MAIN_CARD_LABEL,
        )
        .unwrap();
        assert_eq!(target.base_offset, IMAGE_FILE_BASE_OFFSET);
        assert!(!target.is_card && target.label.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A card writer that records what it was asked and answers with a canned result.
    struct Fake {
        calls: Mutex<Vec<cardapply::ApplyRequest>>,
        answer: Result<ApplyReport, GateError>,
    }

    fn report(status: ApplyStatus, undo: Option<&str>) -> ApplyReport {
        ApplyReport {
            status,
            ranges: 3,
            bytes: 12_288,
            holding_old: 3,
            holding_new: 0,
            undo_file: undo.map(str::to_string),
            verified: true,
            window: [0, 1],
            description: "test".into(),
            kind: "install".into(),
        }
    }

    impl Fake {
        fn ok() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                answer: Ok(report(ApplyStatus::Applied, Some("/tmp/u"))),
            }
        }
        fn failing(code: platform::GateCode, message: &str) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                answer: Err(GateError::new(code, message)),
            }
        }
    }

    impl CardWriter for Fake {
        fn write(&self, request: &cardapply::ApplyRequest) -> Result<ApplyReport, GateError> {
            self.calls.lock().unwrap().push(request.clone());
            self.answer.clone()
        }
    }

    fn tiny_delta(label: Option<&str>) -> PathBuf {
        // A delta with no ranges is enough to exercise the gating logic.
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-api-delta-{}-{}",
            std::process::id(),
            label.unwrap_or("none")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.delta");
        let image = dir.join("base.img");
        std::fs::write(&image, vec![0u8; 4096]).unwrap();
        let device = ov::OverlayDevice::open(&image, &dir.join("spill"), None).unwrap();
        let mut device = device;
        device.write_at(0, &[1u8; 512]).unwrap();
        let meta = ov::DeltaMeta {
            target: ov::describe_target(&image, label.map(str::to_string), 0).unwrap(),
            partitions: Vec::new(),
            description: "test".into(),
            created: 1,
        };
        device.export_delta(&path, meta).unwrap();
        path
    }

    #[test]
    fn applying_needs_the_right_confirmation_a_label_and_never_the_main_card() {
        let _lock = crate::core::guard::lock_on_for_test();
        let _serial = test_serial();
        let fake = Fake::ok();
        let labelled = tiny_delta(Some("SWITCHTEST"));
        let id = delta_id(&labelled).unwrap();
        let wrong =
            apply_delta_with(&labelled, "nope", None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(wrong.code, ErrorCode::ConfirmationRequired);
        assert!(
            fake.calls.lock().unwrap().is_empty(),
            "the writer must not run without the confirmation"
        );
        let undo = std::env::temp_dir().join(format!("ssm-api-undo-{}", std::process::id()));
        let ok = apply_delta_with(&labelled, &id, Some(&undo), &NoProgress, &fake, false).unwrap();
        assert!(ok.applied);
        assert_eq!(ok.undo_file.as_deref(), Some("/tmp/u"));
        assert!(ok.output.contains("VERIFIED"));
        let call = fake.calls.lock().unwrap()[0].clone();
        assert_eq!(call.card.0, "SWITCHTEST");
        assert!(!call.dry_run, "an apply is never a dry run");
        assert_eq!(call.undo_out.as_deref(), Some(undo.as_path()));
        assert_eq!(call.main_label, MAIN_CARD_LABEL);
        let main = tiny_delta(Some(MAIN_CARD_LABEL));
        let main_id = delta_id(&main).unwrap();
        let refused =
            apply_delta_with(&main, &main_id, None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Refused);
        let lower = tiny_delta(Some("switch sd"));
        let lower_id = delta_id(&lower).unwrap();
        assert_eq!(
            apply_delta_with(&lower, &lower_id, None, &NoProgress, &fake, false)
                .unwrap_err()
                .code,
            ErrorCode::Refused,
            "the main card label is matched whatever its letter case"
        );
        let image_delta = tiny_delta(None);
        let image_id = delta_id(&image_delta).unwrap();
        let no_label =
            apply_delta_with(&image_delta, &image_id, None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(no_label.code, ErrorCode::Refused);
        assert_eq!(
            fake.calls.lock().unwrap().len(),
            1,
            "only the valid call reached the writer"
        );
    }

    #[test]
    fn an_apply_without_an_undo_path_gets_a_default_undo_file_name() {
        let _serial = test_serial();
        let fake = Fake::ok();
        let delta = tiny_delta(Some("SWITCHTEST"));
        let id = delta_id(&delta).unwrap();
        apply_delta_with(&delta, &id, None, &NoProgress, &fake, false).unwrap();
        let call = fake.calls.lock().unwrap()[0].clone();
        let undo = call.undo_out.expect("the writer always gets an undo path");
        let name = undo.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("undo-") && name.ends_with("t.delta"),
            "{name}"
        );
        assert!(undo.to_string_lossy().contains("switch-sd-backups"));
    }

    #[test]
    fn a_delta_that_is_already_on_the_card_reports_not_applied() {
        let _serial = test_serial();
        let fake = Fake {
            calls: Mutex::new(Vec::new()),
            answer: Ok(report(ApplyStatus::AlreadyApplied, None)),
        };
        let delta = tiny_delta(Some("SWITCHTEST"));
        let id = delta_id(&delta).unwrap();
        let result = apply_delta_with(&delta, &id, None, &NoProgress, &fake, false).unwrap();
        assert!(!result.applied);
        assert!(result.output.contains("Already applied"));
    }

    #[test]
    fn every_refused_write_is_a_three_part_plain_error_specific_to_its_gate() {
        use platform::GateCode as G;
        // Each gate says what happened, what is still safe and the one thing to do, in its own words.
        let mut seen_hints = BTreeSet::new();
        for (code, expect_code, hint_has) in [
            (
                G::NeedsAdministrator,
                ErrorCode::HelperMissing,
                "helper-install",
            ),
            (G::NotUsb, ErrorCode::Refused, "USB"),
            (G::Mounted, ErrorCode::Refused, "unmount"),
            (G::NoSuchCard, ErrorCode::NotFound, "plug in"),
            (
                G::HoldsMainCard,
                ErrorCode::Refused,
                "never writes the main card",
            ),
            (G::CardChanged, ErrorCode::Refused, "build it again"),
            (
                G::SignatureMismatch,
                ErrorCode::Refused,
                "not the same card",
            ),
            (G::DeltaDamaged, ErrorCode::Refused, "damaged"),
            (G::UndoPath, ErrorCode::Refused, "undo file name"),
            (G::VerifyFailed, ErrorCode::Io, "delta-undo"),
            (G::Io, ErrorCode::Io, "unplug"),
            (
                G::HelperOutdated,
                ErrorCode::HelperMissing,
                "helper-install",
            ),
            (G::Cancelled, ErrorCode::Cancelled, "again"),
        ] {
            let error = gate_error(
                GateError::new(code, "the reason"),
                Some(Path::new("/tmp/undo-file")),
            );
            assert_eq!(error.code, expect_code, "{code:?}");
            let plain = error.plain();
            assert_eq!(plain.what_happened, "the reason");
            assert!(
                plain.what_to_do.contains(hint_has),
                "{code:?}: {}",
                plain.what_to_do
            );
            assert!(!plain.still_safe.is_empty());
            seen_hints.insert(plain.what_to_do);
        }
        assert!(
            seen_hints.len() >= 10,
            "the hints are specific, not one generic text"
        );
        let verify = gate_error(
            GateError::new(G::VerifyFailed, "x"),
            Some(Path::new("/tmp/undo-file")),
        );
        assert!(verify.plain().what_to_do.contains("/tmp/undo-file"));
        assert!(verify.plain().still_safe.contains("undo file was saved"));
    }

    #[test]
    fn a_refusal_from_the_writer_reaches_the_caller_with_its_code_and_nothing_is_reported_applied()
    {
        let _serial = test_serial();
        let fake = Fake::failing(platform::GateCode::NeedsAdministrator, "no rights");
        let delta = tiny_delta(Some("SWITCHTEST"));
        let id = delta_id(&delta).unwrap();
        let e = apply_delta_with(&delta, &id, None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(e.code, ErrorCode::HelperMissing);
        assert!(e.hint.unwrap().contains("helper-install"));
        assert_eq!(
            e.still_safe.as_deref(),
            Some("Nothing was written to the card.")
        );
    }

    #[test]
    fn text_only_errors_get_a_specific_what_is_safe_and_what_to_do_per_kind() {
        let cases = [
            (
                "Could not find a workspace; pass --workspace <PATH>",
                "--workspace",
            ),
            ("prod.keys not found at keys/prod.keys", "prod.keys"),
            ("--apply writes to the card: add --yes to confirm", "--yes"),
            (
                "Refusing: the card holds the main card label",
                "main card is never written",
            ),
            ("the emuMMC partition is mounted", "Eject"),
            ("No space left on device", "Free some space"),
            ("Permission denied (os error 13)", "helper-install"),
            ("error sending request for url", "internet"),
            ("No such file or directory (os error 2)", "card:LABEL"),
            ("the package does not match its checksum", "fresh copy"),
            ("Give at least one title id to quarantine", "--help"),
        ];
        let mut seen = BTreeSet::new();
        for (message, expect) in cases {
            let plain = plain_from_message(message);
            assert_eq!(plain.what_happened, message);
            assert!(
                plain.what_to_do.contains(expect) || plain.still_safe.contains(expect),
                "{message}: {plain:?}"
            );
            assert!(
                seen.insert(plain.what_to_do),
                "{message}: its advice is not specific"
            );
        }
        // Anything else still gets the honest generic text, never nothing.
        let other = plain_from_message("something odd");
        assert!(!other.still_safe.is_empty() && !other.what_to_do.is_empty());
    }

    #[test]
    fn the_setup_command_uses_the_short_name_only_when_it_is_on_the_path() {
        let exe = Path::new("/opt/ssm/switch-sd-mgr");
        let on = std::ffi::OsString::from("/usr/bin:/opt/ssm");
        let off = std::ffi::OsString::from("/usr/bin:/bin");
        assert_eq!(
            setup_command_for(Some(exe), Some(on.as_os_str())),
            "sudo switch-sd-mgr helper-install"
        );
        assert_eq!(
            setup_command_for(Some(exe), Some(off.as_os_str())),
            "sudo '/opt/ssm/switch-sd-mgr' helper-install"
        );
        // A path with a quote is quoted safely.
        let odd = Path::new("/home/it's me/switch-sd-mgr");
        assert!(setup_command_for(Some(odd), None).contains("'/home/it'\\''s me/switch-sd-mgr'"));
        assert_eq!(
            setup_command_for(None, None),
            "sudo switch-sd-mgr helper-install"
        );
    }

    #[test]
    fn helper_status_reports_the_platform_the_method_and_the_setup_command() {
        let status = helper_status();
        assert_eq!(
            status.platform_supported,
            cfg!(any(target_os = "linux", windows, target_os = "macos"))
        );
        if cfg!(target_os = "linux") {
            assert!(status.setup_command.contains("helper-install"));
            assert_eq!(status.helper_path, platform::helper::HELPER_BINARY);
        } else {
            assert!(
                status.setup_command.is_empty(),
                "nothing to set up where the OS asks"
            );
        }
        assert_eq!(
            status.ready,
            !matches!(
                status.method,
                WriteMethod::None | WriteMethod::HelperNeedsReinstall
            ) && status.platform_supported
        );
        assert!(!status.note.is_empty());
        // The JSON the GUI and MCP read keeps the fields they already know.
        let json = serde_json::to_value(&status).unwrap();
        for key in [
            "platform_supported",
            "helper_installed",
            "passwordless",
            "helper_path",
            "setup_command",
            "method",
            "ready",
            "helper_state",
            "helper_protocol",
            "helper_verbs",
            "protocol_needed",
            "reinstall_reason",
        ] {
            assert!(json.get(key).is_some(), "{key}");
        }
        assert!(
            json.get("helper_up_to_date").is_none(),
            "the byte comparison is gone: staleness is the protocol"
        );
        assert_eq!(
            json["protocol_needed"],
            platform::helperproto::MIN_HELPER_PROTOCOL
        );
    }

    fn helper_state_for_test(
        installed: bool,
        compat: Option<platform::helperproto::Compat>,
        passwordless: Option<bool>,
    ) -> platform::helper::HelperState {
        platform::helper::HelperState {
            binary: "/usr/local/lib/switch-sd-mgr/switch-sd-mgr".into(),
            installed,
            protocol: None,
            compat,
            udev_rule_installed: true,
            passwordless,
        }
    }

    #[test]
    fn the_helper_status_words_follow_the_protocol_and_only_the_protocol() {
        use platform::helperproto::Compat;
        let current = helper_state_for_test(true, Some(Compat::Current), Some(true));
        let (method, word, reason, note) = describe_helper(true, Some(&current), true);
        assert_eq!(method, WriteMethod::PasswordlessHelper);
        assert_eq!(word, HelperProtocolState::Current);
        assert_eq!(reason, None);
        assert!(note.contains("without a password"), "{note}");
        // An older protocol: refused, not ready, the reason in the note, the setup command asked for.
        let old = helper_state_for_test(
            true,
            Some(Compat::NeedsReinstall(
                "the installed copy speaks card helper protocol 0".into(),
            )),
            Some(true),
        );
        let (method, word, reason, note) = describe_helper(true, Some(&old), true);
        assert_eq!(method, WriteMethod::HelperNeedsReinstall);
        assert_eq!(word, HelperProtocolState::NeedsReinstall);
        assert_eq!(
            reason.as_deref(),
            Some("the installed copy speaks card helper protocol 0")
        );
        assert!(
            note.starts_with(cardapply::HELPER_OUTDATED_PREFIX),
            "{note}"
        );
        assert!(note.contains("setup command"), "{note}");
        // Nothing installed: the operating system's prompt, or nothing.
        let none = helper_state_for_test(false, None, None);
        let (method, word, _, _) = describe_helper(true, Some(&none), true);
        assert_eq!(
            (method, word),
            (WriteMethod::OsPrompt, HelperProtocolState::NotInstalled)
        );
        assert_eq!(
            describe_helper(true, Some(&none), false).0,
            WriteMethod::None
        );
        // A current copy that sudo will not run without a password falls back to the prompt.
        let no_sudo = helper_state_for_test(true, Some(Compat::Current), Some(false));
        assert_eq!(
            describe_helper(true, Some(&no_sudo), true).0,
            WriteMethod::OsPrompt
        );
        // Windows and macOS: no helper, the prompt, nothing to set up.
        let (method, word, _, note) = describe_helper(false, None, true);
        assert_eq!(
            (method, word),
            (WriteMethod::OsPrompt, HelperProtocolState::NotApplicable)
        );
        assert!(note.contains("nothing needs to be set up"), "{note}");
    }

    #[test]
    fn a_refused_helper_is_a_three_part_error_that_names_the_one_command() {
        let error = gate_error(
            GateError::new(
                platform::GateCode::HelperOutdated,
                format!(
                    "{}: the installed copy speaks protocol 0.",
                    cardapply::HELPER_OUTDATED_PREFIX
                ),
            ),
            None,
        );
        assert_eq!(error.code, ErrorCode::HelperMissing);
        let plain = error.plain();
        assert!(
            plain
                .what_happened
                .starts_with(cardapply::HELPER_OUTDATED_PREFIX)
        );
        assert!(
            plain.still_safe.contains("Nothing was written"),
            "{}",
            plain.still_safe
        );
        assert!(
            plain.what_to_do.contains("helper-install"),
            "{}",
            plain.what_to_do
        );
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn move_destinations_are_nand_or_sd() {
        assert!(move_destination("nand").is_ok() && move_destination("sd").is_ok());
        assert_eq!(
            move_destination("usb").unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }

    #[test]
    fn keys_status_reports_facts_and_never_a_key() {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-api-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(
            dir.join("keys/prod.keys"),
            "master_key_00 = 00112233445566778899aabbccddeeff\n",
        )
        .unwrap();
        let status = keys_status(&dir, None);
        let text = serde_json::to_string(&status).unwrap();
        assert!(!text.contains("00112233445566778899aabbccddeeff"));
        assert!(status.master_keys <= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn meta_with(name: Option<&str>, icon: Option<&str>) -> AppMeta {
        AppMeta {
            name: name.map(str::to_string),
            name_source: name.map(|_| "control".to_string()),
            name_state: Some(if name.is_some() { "known" } else { "not_known" }.to_string()),
            name_reason: name.is_none().then(|| "nothing could read it".to_string()),
            icon_path: icon.map(str::to_string),
            icon_source: icon.map(|_| "card".to_string()),
            ..AppMeta::default()
        }
    }

    #[test]
    fn the_cards_own_name_and_picture_win_and_the_database_only_fills_what_the_card_could_not() {
        let dir = std::env::temp_dir().join(format!("ssm-fill-known-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("known")).unwrap();
        // The database has a picture for all three games; it also knows a different name for the first.
        for id in ["0100000000001000", "0100000000002000", "0100000000003000"] {
            std::fs::write(dir.join(format!("known/{id}.jpg")), [0xff, 0xd8]).unwrap();
        }
        let online = std::sync::Arc::new(BTreeMap::from([
            ("0100000000001000".to_string(), "Database Name".to_string()),
            (
                "0100000000002000".to_string(),
                "Only The Database Knows".to_string(),
            ),
        ]));
        let names = titlenames::Names::new(Some(online), std::sync::Arc::new(BTreeMap::new()));
        let mut meta = BTreeMap::from([
            (
                "0100000000001000".to_string(),
                meta_with(Some("Card Name"), Some("/icons/card.jpg")),
            ),
            ("0100000000002000".to_string(), meta_with(None, None)),
            (
                "0100000000003000".to_string(),
                meta_with(Some("Named Without Picture"), None),
            ),
        ]);
        fill_known(&mut meta, &names, &dir);
        // The card's own name and picture are never replaced.
        let first = &meta["0100000000001000"];
        assert_eq!(first.name.as_deref(), Some("Card Name"));
        assert_eq!(first.name_source.as_deref(), Some("control"));
        assert_eq!(first.icon_path.as_deref(), Some("/icons/card.jpg"));
        assert_eq!(first.icon_source.as_deref(), Some("card"));
        // A game the card could not name gets the database's name, says so, and loses the "not known" reason.
        let second = &meta["0100000000002000"];
        assert_eq!(second.name.as_deref(), Some("Only The Database Knows"));
        assert_eq!(second.name_source.as_deref(), Some("online"));
        assert_eq!(second.name_state.as_deref(), Some("known"));
        assert!(second.name_reason.is_none());
        assert_eq!(second.icon_source.as_deref(), Some("database"));
        // A game with a card name but no card picture gets the kept picture, and keeps its own name.
        let third = &meta["0100000000003000"];
        assert_eq!(third.name.as_deref(), Some("Named Without Picture"));
        assert!(
            third
                .icon_path
                .as_deref()
                .unwrap()
                .ends_with("known/0100000000003000.jpg")
        );
        assert_eq!(third.icon_source.as_deref(), Some("database"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_gap_says_which_part_needs_which_key_and_points_to_lockpick() {
        let gap = |meta_type, key: &str| sysnand::KeyGap {
            content_id: "00".into(),
            title_id: Some(0x0100_f430_08c4_4000),
            application_id: Some(0x0100_f430_08c4_4000),
            meta_type: Some(meta_type),
            needs_key: key.into(),
            key_generation: Some(0x13),
        };
        let one = key_gap_words(&[gap(0x80, "key_area_key_application_13")]);
        assert!(
            one.what_happened.contains("1 part")
                && one.what_happened.contains("key_area_key_application_13")
        );
        assert!(one.still_safe.contains("Nothing on the card was changed"));
        assert!(
            one.what_to_do.contains("Lockpick_RCM") && one.what_to_do.contains("switch folder")
        );
        let two = key_gap_words(&[gap(0x80, "k13"), gap(0x81, "k13")]);
        assert!(two.what_happened.contains("2 parts") && two.what_happened.contains("are made"));
        assert!(why_line(&one).contains("Lockpick_RCM"));
    }

    #[test]
    fn only_applications_with_files_in_the_emummcs_own_storage_are_its_games() {
        let record = |storage: &str, files: usize, db: Option<bool>| titles::Record {
            title_id: "0100000000001000".to_string(),
            version: 0,
            kind: "application",
            storage: storage.to_string(),
            in_content_db: db,
            contents: (0..files)
                .map(|i| titles::ContentRef {
                    content_id: format!("{i:032x}"),
                    size: 10,
                    content_type: 5,
                })
                .collect(),
            ticket: None,
        };
        let app = |id: &str, records: Vec<titles::Record>| titles::App {
            application_id: id.to_string(),
            registered_at: 0,
            records,
            listed_version: None,
            required_version: None,
        };
        let apps = vec![
            // A game with files in the emuMMC's own storage.
            app(
                "0100000000001000",
                vec![record("built-in user", 2, Some(true))],
            ),
            // Recorded as stored on the memory card (the card's folder for it is not there): no files in the emuMMC.
            app("0100000000002000", vec![record("sd card", 0, Some(true))]),
            // An update with files on the memory card and a base with files in the emuMMC's storage.
            app(
                "0100000000003000",
                vec![
                    record("sd card", 0, Some(true)),
                    record("built-in user", 1, Some(true)),
                ],
            ),
            // Archived: the console keeps the entry, the files are gone: nobody's game.
            app(
                "0100000000004000",
                vec![record("built-in user", 0, Some(false))],
            ),
        ];
        let (own, on_card) = split_own_storage(&apps);
        assert_eq!(
            own.iter()
                .map(|a| a.application_id.as_str())
                .collect::<Vec<_>>(),
            vec!["0100000000001000", "0100000000003000"]
        );
        assert_eq!(on_card, 1, "the archived entry is counted nowhere");
    }

    #[test]
    fn the_keys_status_carries_the_console_code_in_groups_and_the_newest_generation_never_a_key() {
        let dir = std::env::temp_dir().join(format!("ssm-keys-code-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        let mut text = String::new();
        for i in 0..=0x12 {
            text.push_str(&format!("master_key_{i:02x} = {}\n", "11".repeat(16)));
        }
        text.push_str(&format!("device_key = {}\n", "ab".repeat(16)));
        std::fs::write(dir.join("keys/prod.keys"), text).unwrap();
        let status = keys_status(&dir, None);
        let code = status.console_fingerprint.clone().unwrap();
        assert_eq!(code.len(), 19, "64 bits as four groups of four");
        assert_eq!(code.matches('-').count(), 3);
        assert_eq!(status.newest_key_generation, Some(0x12));
        let json = serde_json::to_string(&status).unwrap();
        assert!(!json.contains(&"ab".repeat(16)) && !json.contains(&"11".repeat(16)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_icon_server_only_reads_the_icon_cache() {
        let outside =
            std::env::temp_dir().join(format!("switch-sd-mgr-api-icon-{}.jpg", std::process::id()));
        std::fs::write(&outside, b"x").unwrap();
        let e = icon_data_url(&outside).unwrap_err();
        assert!(matches!(
            e.code,
            ErrorCode::PathNotAllowed | ErrorCode::NotFound
        ));
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn firmware_plans_reject_unknown_hardware() {
        let target = Target {
            image: PathBuf::from("/nonexistent"),
            base_offset: 0,
            label: None,
            keys_path: PathBuf::from("/nonexistent"),
            sd_root: None,
            is_card: false,
        };
        let e = firmware_plan(&target, Path::new("/x"), "switch2").unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidArgument);
    }

    fn undo_file_for(delta: &Path) -> PathBuf {
        let (manifest, _) = ov::read_manifest(delta).unwrap();
        let undo = crate::core::deltaapply::undo_manifest(&manifest);
        let path = delta.with_file_name("undo-t.delta");
        let mut file = std::fs::File::create(&path).unwrap();
        ov::write_header(&mut file, &undo).unwrap();
        // The data region (its content does not matter here): the file must be as long as it says.
        std::io::Write::write_all(&mut file, &vec![0u8; undo.total_bytes as usize]).unwrap();
        path
    }

    fn built(delta: &Path) -> DeltaBuilt {
        DeltaBuilt {
            path: delta.display().to_string(),
            ranges: 1,
            bytes: 512,
            delta_id: delta_id(delta).unwrap(),
        }
    }

    #[test]
    fn the_undo_file_of_a_finished_move_is_refused_in_plain_words_and_everything_else_passes() {
        let delta = tiny_delta(Some("GATE1"));
        let undo = undo_file_for(&delta);
        let journal = delta.with_file_name("finish-journal.json");
        // A delta that is not an undo file never reads the journal, even a damaged one.
        std::fs::write(&journal, b"{bad").unwrap();
        assert!(undo_gate(&delta, &journal).is_ok());
        let damaged = undo_gate(&undo, &journal).unwrap_err();
        assert_eq!(damaged.code, ErrorCode::Io);
        assert!(damaged.message.contains("damaged"));
        std::fs::remove_file(&journal).unwrap();
        assert!(undo_gate(&undo, &journal).is_ok(), "no journal, no gate");
        // A move that was built (and applied) but not finished can still be undone by its undo file.
        let report = serde_json::json!({ "application": "0100000000001000" });
        record_built_move(
            &journal,
            Some("GATE1"),
            &report,
            "nand",
            Some(&built(&delta)),
            false,
        )
        .unwrap();
        assert!(undo_gate(&undo, &journal).is_ok());
        // Once the move is finished the old storage's files are gone: refuse.
        let mut file = finishjournal::Journal::load(&journal).unwrap();
        file.record_move_finished(Some("GATE1"), "0100000000001000", "nand", 9)
            .unwrap();
        file.save(&journal).unwrap();
        let refused = undo_gate(&undo, &journal).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Refused);
        assert!(
            refused.message.contains("already finished"),
            "{}",
            refused.message
        );
        assert!(
            refused.message.contains("memory card")
                && refused.message.contains("Move the game back")
        );
        assert_eq!(refused.hint.as_deref(), Some("move_plan"));
        // The undo file of some other change (expecting other bytes) is not touched by the gate.
        let (mut manifest, _) = ov::read_manifest(&undo).unwrap();
        manifest.ranges[0].old_sha256 = "ab".repeat(32);
        let other = delta.with_file_name("undo-other.delta");
        let mut file = std::fs::File::create(&other).unwrap();
        ov::write_header(&mut file, &manifest).unwrap();
        std::io::Write::write_all(&mut file, &vec![0u8; manifest.total_bytes as usize]).unwrap();
        assert!(undo_gate(&other, &journal).is_ok());
        // A move written straight into an image is finished at once.
        let image_delta = tiny_delta(Some("GATE4"));
        record_built_move(
            &journal,
            None,
            &report,
            "sd",
            Some(&built(&image_delta)),
            true,
        )
        .unwrap();
        let entries = finishjournal::Journal::load(&journal).unwrap();
        assert!(entries.entries.last().unwrap().finished_at.is_some());
    }

    #[test]
    fn the_undo_file_of_a_removal_is_refused_once_the_card_files_were_deleted() {
        let delta = tiny_delta(Some("GATE3"));
        let undo = undo_file_for(&delta);
        let journal = delta.with_file_name("finish-journal.json");
        let (manifest, _) = ov::read_manifest(&delta).unwrap();
        let titles = vec!["0100000000001000".to_string()];
        let mut file = finishjournal::Journal::default();
        file.record_uninstall(
            Some("GATE3"),
            "0100000000001000",
            titles.clone(),
            vec!["ab".repeat(16)],
            Some((delta.to_str().unwrap(), "id", &manifest)),
            5,
        );
        file.save(&journal).unwrap();
        // Built and applied, the card's files not deleted yet: nothing is lost, the safety net works.
        assert!(undo_gate(&undo, &journal).is_ok());
        let mut file = finishjournal::Journal::load(&journal).unwrap();
        file.record_uninstall_finished(Some("GATE3"), &titles, 6);
        file.save(&journal).unwrap();
        let refused = undo_gate(&undo, &journal).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Refused);
        assert!(
            refused.message.contains("removal of a game") && refused.message.contains("deleted"),
            "{}",
            refused.message
        );
        assert!(refused.hint.is_none());
    }

    fn view_of(package: &str, needed: u64) -> PackagePlanView {
        PackagePlanView {
            package: package.into(),
            shape: "nsp".into(),
            size_bytes: needed,
            needed_bytes: needed,
            plan: installplan::InstallPlan {
                needed_bytes: needed,
                bytes_to_copy: needed,
                ..Default::default()
            },
        }
    }

    #[test]
    fn a_selection_that_does_not_fit_says_by_how_much_and_what_to_leave_out() {
        let views = vec![
            view_of("small.nsp", 10),
            view_of("huge.nsp", 70),
            view_of("middle.nsp", 30),
        ];
        // Each package fits alone (free 100), together they need 110: over by 10.
        let (space, refusals, deselect) = space_of(&views, false, Some(100), Some(500));
        assert_eq!(space.nand.needed_bytes, 110);
        assert_eq!(
            (space.nand.free_bytes, space.nand.over_by_bytes),
            (Some(100), 10)
        );
        assert!(!space.nand.fits);
        assert_eq!(
            (space.sd.needed_bytes, space.sd.free_bytes, space.sd.fits),
            (0, Some(500), true),
            "the other storage only shows its free space"
        );
        assert_eq!(refusals.len(), 1);
        assert_eq!(refusals[0].code, installplan::RefusalCode::NoSpace);
        assert!(refusals[0].message.contains("110") && refusals[0].message.contains("over by 10"));
        assert_eq!(
            deselect,
            vec!["huge.nsp"],
            "the biggest first, just enough of them"
        );
        // It fits: no refusal, nothing to leave out.
        let (space, refusals, deselect) = space_of(&views, false, Some(110), None);
        assert!(space.nand.fits && space.nand.over_by_bytes == 0);
        assert!(refusals.is_empty() && deselect.is_empty());
        // For the memory card the numbers move to `sd`; an unknown free space never refuses.
        let (space, refusals, _) = space_of(&views, true, Some(1), None);
        assert_eq!(space.sd.needed_bytes, 110);
        assert!(space.sd.fits && space.sd.free_bytes.is_none() && refusals.is_empty());
        assert_eq!(space.nand.needed_bytes, 0);
        // A package that is too big alone already carries its own no_space refusal: no second one.
        let mut alone = view_of("one.nsp", 200);
        alone.plan.refusals.push(installplan::Refusal {
            code: installplan::RefusalCode::NoSpace,
            title_id: None,
            message: "x".into(),
        });
        let (space, refusals, deselect) = space_of(&[alone], false, Some(100), None);
        assert_eq!(space.nand.over_by_bytes, 100);
        assert!(refusals.is_empty());
        assert_eq!(deselect, vec!["one.nsp"]);
    }

    fn skipped_title(title: &str, kind: &'static str, version: u32) -> PackagePlanView {
        let mut view = view_of("update.nsp", 0);
        view.plan.titles.push(installplan::PlannedTitle {
            title_id: title.into(),
            version,
            kind,
            action: installplan::Action::Skip,
            contents: Vec::new(),
            ticket_rights_id: None,
            replaces_version: Some(version),
            restores_archived: false,
            entry_storage: Some("card"),
            steps: Vec::new(),
        });
        view
    }

    #[test]
    fn a_plan_with_nothing_to_write_says_which_titles_are_already_there() {
        // Release 77 of No Man's Sky's update (version 5046272) that the card already holds.
        let one = nothing_to_install(&[skipped_title("0100853015e86800", "patch", 5_046_272)]);
        assert_eq!(one.code, installplan::RefusalCode::NothingToInstall);
        assert_eq!(one.title_id.as_deref(), Some("0100853015e86800"));
        for part in [
            "the update 0100853015e86800",
            "version 5046272",
            "release 77",
            "already on the card",
            "reinstall",
        ] {
            assert!(one.message.contains(part), "{part} in {}", one.message);
        }
        // Several titles are all named, and no single title is blamed.
        let two = nothing_to_install(&[
            skipped_title("0100853015e86800", "patch", 5_046_272),
            skipped_title("0100853015e86000", "application", 0),
        ]);
        assert!(two.title_id.is_none());
        assert!(
            two.message.contains("the update 0100853015e86800")
                && two.message.contains("the game 0100853015e86000"),
            "{}",
            two.message
        );
        // Even when nothing names a title there is a reason, never an empty message.
        let none = nothing_to_install(&[view_of("empty.nsp", 0)]);
        assert_eq!(none.code, installplan::RefusalCode::NothingToInstall);
        assert!(
            none.message.contains("nothing to write"),
            "{}",
            none.message
        );
    }

    #[test]
    fn a_build_that_cannot_go_ahead_is_refused_with_the_reason_and_what_is_safe() {
        let skipped = skipped_title("0100853015e86800", "patch", 5_046_272);
        let reason = nothing_to_install(std::slice::from_ref(&skipped));
        let view = InstallPlanView {
            packages: vec![skipped],
            installable: false,
            bytes_to_copy: 0,
            space: SpaceBudgets {
                nand: installplan::StorageBudget::default(),
                sd: installplan::StorageBudget::default(),
            },
            refusals: vec![reason.clone()],
            deselect_to_fit: Vec::new(),
            plan_hash: "x".into(),
        };
        let error = install_refused(&view);
        assert_eq!(error.code, ErrorCode::Refused);
        assert_eq!(error.message, reason.message, "the reason, not a bare code");
        assert!(!error.message.contains("NothingToInstall"));
        assert_eq!(
            error.still_safe.as_deref(),
            Some("Nothing was written to the card.")
        );
        assert!(error.hint.is_some());
        // Without any reason in the plan the message still says what happened.
        let bare = InstallPlanView {
            refusals: Vec::new(),
            packages: Vec::new(),
            ..view
        };
        let error = install_refused(&bare);
        assert!(
            error.message.contains("nothing to write"),
            "{}",
            error.message
        );
        assert_ne!(error.message, "nothing to install");
    }

    fn game_inventory() -> titles::Inventory {
        use crate::core::titles::{App, ContentRef, Record};
        let record = |id: &str,
                      kind: &'static str,
                      storage: &str,
                      version: u32,
                      content: &str,
                      size: u64| Record {
            title_id: id.into(),
            version,
            kind,
            storage: storage.into(),
            in_content_db: Some(true),
            contents: vec![ContentRef {
                content_id: content.into(),
                size,
                content_type: 1,
            }],
            ticket: None,
        };
        let app = |id: &str, records: Vec<Record>| App {
            application_id: id.into(),
            registered_at: 1,
            listed_version: None,
            required_version: None,
            records,
        };
        titles::Inventory {
            apps: vec![
                app(
                    "0100000000001000",
                    vec![
                        record(
                            "0100000000001000",
                            "application",
                            "built-in user",
                            0,
                            &"01".repeat(16),
                            100,
                        ),
                        record(
                            "0100000000001800",
                            "patch",
                            "built-in user",
                            65536,
                            &"02".repeat(16),
                            20,
                        ),
                        record(
                            "0100000000001001",
                            "add-on",
                            "built-in user",
                            0,
                            &"03".repeat(16),
                            5,
                        ),
                    ],
                ),
                app(
                    "0100000000002000",
                    vec![record(
                        "0100000000002000",
                        "application",
                        "sd card",
                        0,
                        &"04".repeat(16),
                        300,
                    )],
                ),
            ],
            ticket_count: 0,
            warnings: Vec::new(),
            unreferenced_content_meta: Vec::new(),
        }
    }

    fn item(id: &str, cascade: bool) -> UninstallItem {
        UninstallItem {
            title_id: id.into(),
            cascade,
        }
    }

    #[test]
    fn a_bulk_removal_is_ordered_add_ons_then_updates_then_bases_without_repeats() {
        let inventory = game_inventory();
        let planned = plan_uninstall_items(
            &inventory,
            &[
                item("0100000000002000", true),
                item("0100000000001000", false),
                item("0x0100000000001800", true),
                item("0100000000001001", true),
                item("0100000000001001", true),
            ],
            true,
            true,
        )
        .unwrap();
        let order: Vec<String> = planned.iter().map(|p| format!("{:016x}", p.id)).collect();
        assert_eq!(
            order,
            [
                "0100000000001001",
                "0100000000001800",
                "0100000000002000",
                "0100000000001000"
            ],
            "add-on, update, then the bases in the order asked; the repeated title is dropped"
        );
        assert!(
            planned
                .iter()
                .all(|p| p.plan.executable() && p.covered_by.is_none())
        );
        // The base without cascade removes only itself; the SD game's plan is allowed with the card.
        assert_eq!(planned[3].plan.removes.len(), 1);
        // A title nobody installed is refused for that item only.
        let mixed = plan_uninstall_items(
            &inventory,
            &[
                item("0100000000009000", true),
                item("0100000000001001", true),
            ],
            true,
            true,
        )
        .unwrap();
        assert_eq!(mixed.iter().filter(|p| p.plan.executable()).count(), 1);
        assert!(
            !mixed
                .iter()
                .find(|p| p.id == 0x0100_0000_0000_9000)
                .unwrap()
                .plan
                .executable()
        );
        assert_eq!(
            plan_uninstall_items(&inventory, &[item("nope", true)], true, true)
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
        // A game whose card is not mounted is refused: the card's files could not be removed later.
        let without_card =
            plan_uninstall_items(&inventory, &[item("0100000000002000", true)], true, false)
                .unwrap();
        assert!(!without_card[0].plan.executable());
    }

    #[test]
    fn archived_games_plan_as_leftover_entries_with_nothing_to_free_or_export() {
        use crate::core::titles::{App, Record};
        let hollow = |id: &str, kind: &'static str| Record {
            title_id: id.into(),
            version: 0,
            kind,
            storage: "sd card".into(),
            in_content_db: Some(false),
            contents: Vec::new(),
            ticket: None,
        };
        let mut inventory = game_inventory();
        inventory.apps.push(App {
            application_id: "0100000000007000".into(),
            registered_at: 1,
            listed_version: None,
            required_version: None,
            records: vec![
                hollow("0100000000007000", "application"),
                hollow("0100000000007800", "patch"),
            ],
        });
        let base =
            std::env::temp_dir().join(format!("switch-sd-mgr-archived-{}", std::process::id()));
        let options = UninstallOptions {
            export_first: true,
            export_dir: Some(base.display().to_string()),
            ..UninstallOptions::default()
        };
        // An archived game together with a real one: only the real one is exported and frees space.
        let view = bulk_plan_from(
            Some("SWITCHTEST"),
            true,
            &inventory,
            &BTreeMap::new(),
            &[
                item("0100000000007000", true),
                item("0100000000001000", true),
            ],
            &options,
        )
        .unwrap();
        assert!(view.executable, "{:?}", view.refusals);
        assert_eq!(view.totals.games, 2);
        assert_eq!(view.totals.archived_games, 1);
        assert_eq!(view.totals.records, 5);
        assert_eq!(
            view.export.jobs.len(),
            1,
            "nothing to copy for an archived game"
        );
        assert_eq!(view.export.jobs[0].application_id, "0100000000001000");
        let archived = view
            .items
            .iter()
            .find(|i| i.title_id == "0100000000007000")
            .unwrap();
        assert!(archived.plan.archived);
        assert!(archived.game.as_ref().unwrap().archived);
        assert_eq!(archived.game.as_ref().unwrap().frees_bytes, 0);
        // It never counts as a game with files on the memory card (no files there are deleted).
        assert_eq!(view.totals.sd_card_titles, 0);
        // The plan hash covers it: the same request against a card where the game is installed differs.
        let mut installed = inventory.clone();
        installed.apps.pop();
        let again = bulk_plan_from(
            Some("SWITCHTEST"),
            true,
            &installed,
            &BTreeMap::new(),
            &[item("0100000000001000", true)],
            &options,
        )
        .unwrap();
        assert_ne!(view.plan_hash, again.plan_hash);
        // Alone, with the copy option on, the plan is still executable and exports nothing.
        let alone = bulk_plan_from(
            Some("SWITCHTEST"),
            true,
            &inventory,
            &BTreeMap::new(),
            &[item("0100000000007000", true)],
            &options,
        )
        .unwrap();
        assert!(alone.executable && alone.export.jobs.is_empty());
        // Without the memory card the plan is refused like any card-side removal.
        let no_card = bulk_plan_from(
            Some("SWITCHTEST"),
            false,
            &inventory,
            &BTreeMap::new(),
            &[item("0100000000007000", true)],
            &UninstallOptions::default(),
        )
        .unwrap();
        assert!(!no_card.executable);
    }

    /// Names for the made-up inventory, as the control data would give them.
    fn game_names() -> BTreeMap<String, AppMeta> {
        BTreeMap::from([(
            "0100000000001000".to_string(),
            AppMeta {
                name: Some("Fake Game".into()),
                ..AppMeta::default()
            },
        )])
    }

    /// The plan a person confirms, and the plan the build computes again before it writes anything.
    /// Both go through `bulk_plan_with_names`, exactly as `uninstall_bulk_plan` and
    /// `uninstall_bulk_build` do.
    fn confirmed_and_rebuilt(
        options: &UninstallOptions,
    ) -> (BulkUninstallPlanView, BulkUninstallPlanView) {
        let inventory = game_inventory();
        let names = game_names();
        let items = [item("0100000000001000", true)];
        let plan_for = |for_build: bool| {
            let known = if bulk_plan_with_names(options, for_build) {
                names.clone()
            } else {
                BTreeMap::new()
            };
            bulk_plan_from(
                Some("SWITCHTEST"),
                false,
                &inventory,
                &known,
                &items,
                options,
            )
            .unwrap()
        };
        (plan_for(false), plan_for(true))
    }

    #[test]
    fn the_build_replans_to_the_hash_the_person_confirmed_with_and_without_export_first() {
        let base =
            std::env::temp_dir().join(format!("switch-sd-mgr-export-hash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // Export first: the export folder is named after the game, and the hash covers it.
        let with_export = UninstallOptions {
            export_first: true,
            export_dir: Some(base.display().to_string()),
            ..UninstallOptions::default()
        };
        let (confirmed, rebuilt) = confirmed_and_rebuilt(&with_export);
        assert!(confirmed.executable, "{:?}", confirmed.refusals);
        assert!(
            confirmed.export.jobs[0].path.contains("Fake Game"),
            "the plan names the export folder after the game"
        );
        assert_eq!(
            confirmed.plan_hash, rebuilt.plan_hash,
            "a build that re-plans must see the same export folders as the plan the person confirmed"
        );
        assert!(check_confirm(&rebuilt.plan_hash, &confirmed.plan_hash, "uninstall plan").is_ok());

        // This is what the bug did: a re-plan without the names has other folder names, so another hash.
        let inventory = game_inventory();
        let items = [item("0100000000001000", true)];
        let nameless = bulk_plan_from(
            Some("SWITCHTEST"),
            false,
            &inventory,
            &BTreeMap::new(),
            &items,
            &with_export,
        )
        .unwrap();
        assert_ne!(nameless.plan_hash, confirmed.plan_hash);

        // Without an export the names are not part of the hash, so skipping the lookup is fine.
        let plain = UninstallOptions::default();
        let (confirmed, rebuilt) = confirmed_and_rebuilt(&plain);
        assert_eq!(confirmed.plan_hash, rebuilt.plan_hash);
        assert!(!bulk_plan_with_names(&plain, true));
        assert!(bulk_plan_with_names(&plain, false));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn export_folders_are_safe_names_and_the_selection_is_spelled_out() {
        assert_eq!(
            export_folder_name(Some("Zelda: Breath/of*the Wild"), "0100000000001000"),
            "Zelda_ Breath_of_the Wild [0100000000001000]"
        );
        assert_eq!(
            export_folder_name(None, "0100000000001000"),
            "0100000000001000"
        );
        assert_eq!(
            export_folder_name(Some("  "), "0100000000001000"),
            "0100000000001000"
        );
        assert!(export_folder_name(Some(&"x".repeat(300)), "01").len() < 100);
        assert_eq!(
            export_folder_name(Some("../../etc"), "01"),
            ".._.._etc [01]"
        );
        let mut want = ExportWant::default();
        assert_eq!(want.records(), "");
        want.update = true;
        want.dlc.insert("0100000000001001".into());
        assert_eq!(want.records(), "update,dlc:0100000000001001");
        want.all = true;
        assert_eq!(want.records(), "all");
        // The selector the export engine parses is the one spelled here.
        assert!(nspwrite::Selection::parse("update,dlc:0100000000001001").is_ok());
        assert!(nspwrite::Selection::parse("base,update").is_ok());
    }

    #[test]
    fn an_export_that_does_not_verify_is_refused_with_the_reason() {
        let keys = nand::Keys::parse("master_key_00 = 00112233445566778899aabbccddeeff\n");
        assert!(
            verify_export(&keys, &[], &[])
                .unwrap_err()
                .contains("no package")
        );
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-api-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.nsp");
        std::fs::write(&file, b"hello").unwrap();
        let package = |bytes: u64, mismatches: Vec<String>| ExportedPackage {
            path: file.display().to_string(),
            bytes,
            hash_mismatches: mismatches,
        };
        assert!(
            verify_export(&keys, &[package(5, vec!["abc".into()])], &[])
                .unwrap_err()
                .contains("does not match")
        );
        assert!(
            verify_export(&keys, &[package(6, Vec::new())], &[])
                .unwrap_err()
                .contains("wrong size")
        );
        // Right size, but five bytes are not a package.
        assert!(
            verify_export(&keys, &[package(5, Vec::new())], &[])
                .unwrap_err()
                .contains("does not read back as a package")
        );
        let missing = ExportedPackage {
            path: dir.join("gone.nsp").display().to_string(),
            bytes: 1,
            hash_mismatches: Vec::new(),
        };
        assert!(
            verify_export(&keys, &[missing], &[])
                .unwrap_err()
                .contains("cannot be read back")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_safe_fix_plan_is_the_same_whatever_the_order_and_changes_with_the_work() {
        let plan = |bits: &[&str], folders: &[&str]| cardhealth::SafeFixPlan {
            archive_bits: bits.iter().map(|s| s.to_string()).collect(),
            empty_hash_folders: folders.iter().map(|s| s.to_string()).collect(),
        };
        let a = fix_view(
            Some("SWITCHTEST"),
            plan(&["0000000C/b1.nca", "0000000D/c.nca"], &["00000099"]),
            Vec::new(),
        );
        let b = fix_view(
            Some("SWITCHTEST"),
            plan(&["0000000D/c.nca", "0000000C/b1.nca"], &["00000099"]),
            Vec::new(),
        );
        assert_eq!(a.plan_hash, b.plan_hash);
        assert!(a.fixable && a.archive_bits == 2 && a.empty_folders == 1);
        let more = fix_view(
            Some("SWITCHTEST"),
            plan(&["0000000C/b1.nca"], &["00000099", "0000009A"]),
            Vec::new(),
        );
        assert_ne!(a.plan_hash, more.plan_hash);
        assert_ne!(
            a.plan_hash,
            fix_view(
                Some("OTHER"),
                plan(&["0000000C/b1.nca", "0000000D/c.nca"], &["00000099"]),
                Vec::new()
            )
            .plan_hash
        );
        let none = fix_view(Some("SWITCHTEST"), plan(&[], &[]), Vec::new());
        assert!(!none.fixable);
    }

    #[test]
    fn nothing_here_writes_the_main_card_and_every_confirmation_is_checked() {
        let _lock = crate::core::guard::lock_on_for_test();
        let _serial = test_serial();
        let main = Target {
            image: PathBuf::from("/nonexistent"),
            base_offset: 0,
            label: Some(MAIN_CARD_LABEL.to_string()),
            keys_path: PathBuf::from("/nonexistent"),
            sd_root: None,
            is_card: true,
        };
        let out = BuildOutput::default();
        let options = MoveRunOptions::default();
        let items = [item("0100000000001000", true)];
        for result in [
            fix_build(&main, &out, "x", &NoProgress).map(|_| ()),
            uninstall_bulk_build(
                &main,
                &items,
                &UninstallOptions::default(),
                &out,
                "x",
                &NoProgress,
            )
            .map(|_| ()),
            uninstall_finish(&main, "0100000000001000", "0100000000001000", &NoProgress)
                .map(|_| ()),
            move_finish(
                &main,
                "0100000000001000",
                "sd",
                &options,
                "0100000000001000",
                &NoProgress,
            )
            .map(|_| ()),
            // The rest of the write paths: every build refuses the main card before reading anything.
            install_build(
                &main,
                &[PathBuf::from("/nonexistent.nsp")],
                &InstallOptions::default(),
                &out,
                "x",
                &NoProgress,
            )
            .map(|_| ()),
            uninstall_build(
                &main,
                "0100000000001000",
                &UninstallOptions::default(),
                &out,
                "x",
                &NoProgress,
            )
            .map(|_| ()),
            move_build(
                &main,
                "0100000000001000",
                "sd",
                &options,
                &out,
                "x",
                &NoProgress,
            )
            .map(|_| ()),
            move_repair_build(
                &main,
                "0100000000001000",
                "keep-on-card",
                &options,
                &out,
                "x",
                &NoProgress,
            )
            .map(|_| ()),
        ] {
            assert_eq!(result.unwrap_err().code, ErrorCode::Refused);
        }
        // A finish that does not repeat the title id is stopped before the card is read.
        let test_card = Target {
            label: Some("SWITCHTEST".into()),
            ..main
        };
        assert_eq!(
            uninstall_finish(&test_card, "0100000000001000", "nope", &NoProgress)
                .unwrap_err()
                .code,
            ErrorCode::ConfirmationRequired
        );
    }

    #[test]
    fn every_error_code_has_the_three_plain_parts() {
        for code in [
            ErrorCode::InvalidArgument,
            ErrorCode::NotFound,
            ErrorCode::Refused,
            ErrorCode::Busy,
            ErrorCode::Cancelled,
            ErrorCode::Io,
            ErrorCode::Unsupported,
            ErrorCode::HelperMissing,
            ErrorCode::ConfirmationRequired,
            ErrorCode::PathNotAllowed,
            ErrorCode::Internal,
        ] {
            let plain = ApiError::new(code, "Something went wrong.").plain();
            assert_eq!(plain.what_happened, "Something went wrong.");
            assert!(plain.still_safe.len() > 12, "{code:?}");
            assert!(plain.what_to_do.len() > 12, "{code:?}");
        }
        // A hint becomes the next step; a specific still-safe sentence wins over the default.
        let plain = ApiError::refused("no")
            .hint("do x")
            .safe("Your games were not changed.")
            .plain();
        assert_eq!(plain.what_to_do, "do x");
        assert_eq!(plain.still_safe, "Your games were not changed.");
        let json = ApiError::refused("no").to_plain_json();
        for key in ["code", "message", "still_safe", "what_to_do"] {
            assert!(json.get(key).is_some(), "{key}");
        }
        // The plain parts do not appear in the error's own serialization (the app's contract is unchanged).
        let wire = serde_json::to_value(ApiError::refused("no")).unwrap();
        assert!(wire.get("still_safe").is_none());
    }

    #[test]
    fn a_move_repair_needs_the_mounted_card_and_a_known_game() {
        let _serial = test_serial();
        let target = Target {
            image: PathBuf::from("/nonexistent"),
            base_offset: 0,
            label: Some("SWITCHTEST".into()),
            keys_path: PathBuf::from("/nonexistent"),
            sd_root: None,
            is_card: true,
        };
        let error = move_repair_plan(&target, "0100000000001000", &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(error.message.contains("memory card"));
        assert_eq!(
            move_repair_plan(&target, "zzz", &NoProgress)
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }

    #[test]
    fn the_main_card_listing_carries_free_space_fields() {
        let json = serde_json::to_value(cards::Card {
            device: "/dev/sdx".into(),
            size_bytes: 1,
            model: None,
            role: "test_card",
            partitions: Vec::new(),
            total_bytes: Some(2),
            free_bytes: None,
        })
        .unwrap();
        assert_eq!(json["total_bytes"], 2);
        assert!(json["free_bytes"].is_null());
    }

    fn clone_card(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-api-clone-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        for (rel, size) in [
            ("atmosphere/package3", 3_000_000u64),
            ("switch/tool/tool.nro", 900_000),
            ("roms/a.gba", 8_000_000),
        ] {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::File::create(path).unwrap().set_len(size).unwrap();
        }
        root
    }

    #[test]
    fn a_clone_plan_reads_a_folder_and_one_runs_at_a_time() {
        let _serial = test_serial();
        let root = clone_card("plan");
        let request = ClonePlanRequest {
            source: root.display().to_string(),
            to_size: Some(64_000_000_000),
            layout: Some("files-only".into()),
            ..Default::default()
        };
        let plan = clone_plan(&request, MAIN_CARD_LABEL, &NoProgress).unwrap();
        assert_eq!(plan["executable"], true, "{:#}", plan["refusals"]);
        assert_eq!(plan["selection"]["layout"], "C");
        // Another heavy operation running: the plan waits its turn as an error, never in parallel.
        let held = OperationGuard::acquire("install_build").unwrap();
        let busy = clone_plan(&request, MAIN_CARD_LABEL, &NoProgress).unwrap_err();
        assert_eq!(busy.code, ErrorCode::Busy);
        drop(held);
        // The scan saw a stop request.
        struct Stop;
        impl Progress for Stop {
            fn report(&self, _event: &ProgressEvent) {}
            fn is_cancelled(&self) -> bool {
                true
            }
        }
        let cancelled = clone_plan(&request, MAIN_CARD_LABEL, &Stop).unwrap_err();
        assert_eq!(cancelled.code, ErrorCode::Cancelled);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_clone_plan_refuses_the_main_card_the_source_itself_and_contradictory_arguments() {
        let root = clone_card("refuse");
        let base = ClonePlanRequest {
            source: root.display().to_string(),
            ..Default::default()
        };
        // The main card is never a destination, in any letter case, before anything is read.
        for label in ["card:SWITCH SD", "card:Switch Sd"] {
            let request = ClonePlanRequest {
                to: Some(label.into()),
                ..base.clone()
            };
            let error = clone_plan(&request, MAIN_CARD_LABEL, &NoProgress).unwrap_err();
            assert_eq!(error.code, ErrorCode::Refused);
            assert!(
                error
                    .message
                    .contains("never offered as a clone destination")
            );
        }
        // A destination image inside the source folder would change the source: refused.
        let inside = root.join("copy.img");
        std::fs::write(&inside, vec![0u8; 4096]).unwrap();
        let request = ClonePlanRequest {
            to: Some(inside.display().to_string()),
            ..base.clone()
        };
        let _serial = test_serial();
        let error = clone_plan(&request, MAIN_CARD_LABEL, &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::Refused);
        assert!(error.message.contains("same card as the source"));
        // A device is not an image file.
        if cfg!(unix) {
            let request = ClonePlanRequest {
                to: Some("/dev/null".into()),
                ..base.clone()
            };
            assert_eq!(
                clone_plan(&request, MAIN_CARD_LABEL, &NoProgress)
                    .unwrap_err()
                    .code,
                ErrorCode::Refused
            );
        }
        // Contradictions and nonsense are argument errors.
        for request in [
            ClonePlanRequest {
                to: Some("card:X".into()),
                to_size: Some(5),
                ..base.clone()
            },
            ClonePlanRequest {
                to_size: Some(0),
                ..base.clone()
            },
            ClonePlanRequest {
                layout: Some("Z".into()),
                ..base.clone()
            },
            ClonePlanRequest {
                source: String::new(),
                to_size: Some(5),
                ..base.clone()
            },
        ] {
            let error = clone_plan(&request, MAIN_CARD_LABEL, &NoProgress).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidArgument, "{error:?}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_care_gate_refuses_the_main_card_and_a_card_that_is_not_a_switch_card_in_three_parts() {
        let _lock = crate::core::guard::lock_on_for_test();
        let handle = |is_main: bool, kind: &str| carewrite::CardHandle {
            identity: carewrite::CardIdentity {
                label: "X".into(),
                size_bytes: 1,
                model: None,
            },
            mount: std::env::temp_dir(),
            is_main,
            kind: kind.into(),
            free_bytes: None,
        };
        let main = open_writable(&handle(true, "switch_card")).unwrap_err();
        assert_eq!(main.code, ErrorCode::Refused);
        let plain = main.plain();
        assert!(plain.what_happened.contains("main card"), "{plain:?}");
        assert_eq!(plain.still_safe, "Nothing was changed.");
        assert!(plain.what_to_do.contains("test card"), "{plain:?}");
        let data = open_writable(&handle(false, "data_card")).unwrap_err();
        assert_eq!(data.plain().what_to_do, "choose a Switch card");
        // An empty card is set up, not refused (the gate looks at the folder, which exists).
        assert!(open_writable(&handle(false, "blank")).is_ok());
    }

    #[test]
    fn care_errors_say_what_happened_what_is_safe_and_what_to_do() {
        use carewrite::ApplyError as E;
        let changed = care_apply_error(E::CardChanged {
            paths: vec!["atmosphere/package3".into()],
        });
        assert_eq!(changed.code, ErrorCode::ConfirmationRequired);
        assert!(changed.message.contains("atmosphere/package3"));
        assert_eq!(
            changed.plain().still_safe,
            "Nothing was written to your card."
        );
        let rolled = care_apply_error(E::Failed {
            run: "r".into(),
            message: "disk full".into(),
            rolled_back: true,
        });
        assert!(rolled.plain().still_safe.contains("put back exactly"));
        let half = care_apply_error(E::Failed {
            run: "r1".into(),
            message: "x".into(),
            rolled_back: false,
        });
        assert!(half.plain().what_to_do.contains("care_undo for run r1"));
        let stage = care_stage_error(carestage::StageError {
            code: "checksum_mismatch",
            item: None,
            message: "bad".into(),
        });
        assert_eq!(stage.code, ErrorCode::Refused);
        assert!(stage.plain().still_safe.contains("not changed"));
    }

    #[test]
    fn the_care_work_is_kept_on_this_computer_and_progress_never_shows_a_path() {
        let dirs = care_dirs();
        assert!(
            dirs.backup_root.ends_with("switch-sd-backups/care")
                || dirs.backup_root.ends_with("switch-sd-backups\\care")
        );
        assert!(dirs.stage_root.to_string_lossy().contains("care"));
        let names = BTreeMap::from([("atmosphere".to_string(), "Atmosphere".to_string())]);
        let event = care_write_event(
            "care_apply",
            &carewrite::Step {
                stage: "write",
                done: 2,
                total: 9,
                current: Some("atmosphere".into()),
            },
            &names,
        );
        assert_eq!(event.message, "Putting Atmosphere on the card");
        assert_eq!((event.done, event.total), (Some(2), Some(9)));
        // The writer's first step is named apart from the build's own `check`, so a screen never offers a Stop that the writer would ignore.
        let first = care_write_event(
            "care_apply",
            &carewrite::Step {
                stage: "check",
                done: 0,
                total: 9,
                current: None,
            },
            &names,
        );
        assert_eq!(first.stage, "apply_check");
        assert_eq!(first.message, "Checking the card is as the plan saw it");
        let built = care_build_event(&carestage::Event {
            stage: "download",
            item: Some("Hekate".into()),
            done: 10,
            total: Some(20),
            items_done: 1,
            files: 40,
        });
        assert_eq!(built.message, "Downloading Hekate");
        assert_eq!(built.found.as_ref().unwrap()["files"], 40);
    }
    // ---- one run, two writers: the emuMMC half of a combined update --------------------------------

    fn temp_folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-api-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dirs_in(base: &Path) -> carewrite::CareDirs {
        carewrite::CareDirs {
            plans_root: base.join("plans"),
            downloads_root: base.join("downloads"),
            stage_root: base.join("stage"),
            backup_root: base.join("runs"),
        }
    }

    /// An emuMMC step that records what it was asked, in the order it was asked, together with the card's files.
    struct FakeEmummc<'a> {
        log: &'a Mutex<Vec<String>>,
        fail_apply: bool,
        fail_undo: bool,
        undo_file: PathBuf,
    }

    impl EmummcStep for FakeEmummc<'_> {
        fn apply(
            &self,
            saved: &EmummcSaved,
            undo_file: &Path,
            _run: &str,
            _main_label: &str,
            _progress: &dyn Progress,
        ) -> ApiResult<EmummcApplied> {
            self.log.lock().unwrap().push("emummc apply".to_string());
            if self.fail_apply {
                return Err(ApiError::refused("the card was used since the plan")
                    .hint("plan again")
                    .safe("The emuMMC is exactly as it was."));
            }
            // The real writer saves the undo file where it was told to, before the first byte.
            assert!(undo_file.to_string_lossy().contains("undo-"));
            Ok(EmummcApplied {
                target: saved.target.clone(),
                delta: saved.delta.clone(),
                undo_file: Some(self.undo_file.display().to_string()),
                undo_confirm: Some("0123456789abcdef".to_string()),
                verified: emmcfw::Verified {
                    ranges_hold_new_bytes: true,
                    ranges: 1,
                    installed: Some(saved.target.clone()),
                    version_ok: true,
                    boot_packages_ok: true,
                    ok: true,
                },
                summary: "The emuMMC now runs the new firmware.".to_string(),
            })
        }

        fn undo(
            &self,
            undo_file: &Path,
            _main_label: &str,
            _progress: &dyn Progress,
        ) -> ApiResult<()> {
            self.log.lock().unwrap().push(format!(
                "emummc undo {}",
                undo_file.file_name().unwrap().to_string_lossy()
            ));
            if self.fail_undo {
                return Err(ApiError::refused(
                    "the card no longer matches the delta (it was used or changed since the delta was built)",
                )
                .hint("build it again"));
            }
            Ok(())
        }
    }

    fn save_prepared(dirs: &carewrite::CareDirs, plan_hash: &str) {
        let saved = EmummcSaved {
            label: "SWITCHTEST".to_string(),
            firmware_dir: "unused".to_string(),
            delta: "emummc-firmware-test.delta".to_string(),
            target: "23.5.0".to_string(),
        };
        let path = emummc_saved_path(dirs, plan_hash);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_string(&saved).unwrap()).unwrap();
    }

    fn save_record(dirs: &carewrite::CareDirs, run: &str, state: &str, undo_file: Option<&Path>) {
        std::fs::create_dir_all(dirs.run_dir(run)).unwrap();
        carewrite::EmummcRunRecord {
            state: state.to_string(),
            target: "23.5.0".to_string(),
            delta: "emummc-firmware-test.delta".to_string(),
            undo_file: undo_file.map(|p| p.display().to_string()),
            undo_confirm: None,
        }
        .save(dirs, run)
        .unwrap();
    }

    #[test]
    fn the_emummc_goes_in_after_the_files_and_the_record_is_saved_before_the_writer_starts() {
        let base = temp_folder("emm-apply");
        let dirs = dirs_in(&base);
        let log = Mutex::new(Vec::new());
        let undo = base.join("undo-test.delta");
        let step = FakeEmummc {
            log: &log,
            fail_apply: false,
            fail_undo: false,
            undo_file: undo.clone(),
        };
        // A plan without the emuMMC route has nothing to do here and leaves no record.
        let none = emummc_after_files(
            &dirs,
            "nohash",
            "run-0",
            "SWITCH SD",
            &Recording(Mutex::new(vec![])),
            &step,
        )
        .unwrap();
        assert!(none.is_none() && carewrite::EmummcRunRecord::load(&dirs, "run-0").is_none());
        // A plan with it: applied, recorded with the undo file the writer reported.
        save_prepared(&dirs, "hash1");
        let applied = emummc_after_files(
            &dirs,
            "hash1",
            "run-1",
            "SWITCH SD",
            &Recording(Mutex::new(vec![])),
            &step,
        )
        .unwrap()
        .expect("the emuMMC step ran");
        assert_eq!(applied.target, "23.5.0");
        let record = carewrite::EmummcRunRecord::load(&dirs, "run-1").unwrap();
        assert_eq!(
            (record.state.as_str(), record.target.as_str()),
            ("applied", "23.5.0")
        );
        assert_eq!(record.undo_file.as_deref(), Some(undo.to_str().unwrap()));
        assert_eq!(record.undo_confirm.as_deref(), Some("0123456789abcdef"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_system_software_step_that_stops_says_the_files_were_updated_and_what_is_still_safe() {
        let base = temp_folder("emm-stop");
        let dirs = dirs_in(&base);
        let log = Mutex::new(Vec::new());
        let step = FakeEmummc {
            log: &log,
            fail_apply: true,
            fail_undo: false,
            undo_file: base.join("undo-never.delta"),
        };
        save_prepared(&dirs, "hash2");
        let error = emummc_after_files(
            &dirs,
            "hash2",
            "run-2",
            "SWITCH SD",
            &Recording(Mutex::new(vec![])),
            &step,
        )
        .unwrap_err();
        // The record says the emuMMC was not touched (the writer never made its undo file), so an Undo only has files to put back.
        let record = carewrite::EmummcRunRecord::load(&dirs, "run-2").unwrap();
        assert_eq!(record.state, "not_changed");
        assert_eq!(error.code, ErrorCode::Refused);
        assert_eq!(*log.lock().unwrap(), vec!["emummc apply".to_string()]);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn undo_puts_the_emummc_back_before_the_files_and_never_the_files_alone() {
        let base = temp_folder("emm-undo");
        let dirs = dirs_in(&base);
        let log = Mutex::new(Vec::new());
        let undo = base.join("undo-emummc.delta");
        std::fs::write(&undo, b"saved original bytes").unwrap();
        save_record(&dirs, "run-a", "applied", Some(&undo));
        let step = FakeEmummc {
            log: &log,
            fail_apply: false,
            fail_undo: false,
            undo_file: undo.clone(),
        };
        let files = || {
            log.lock().unwrap().push("files".to_string());
            ApiResult::Ok(7)
        };
        let progress = Recording(Mutex::new(vec![]));
        let (put_back, value) =
            undo_in_order(&dirs, "run-a", "SWITCH SD", &progress, &step, files).unwrap();
        assert!(put_back && value == 7);
        assert_eq!(
            *log.lock().unwrap(),
            vec![
                "emummc undo undo-emummc.delta".to_string(),
                "files".to_string()
            ]
        );
        assert_eq!(
            carewrite::EmummcRunRecord::load(&dirs, "run-a")
                .unwrap()
                .state,
            "undone"
        );
        // Asking again does not touch the emuMMC a second time.
        log.lock().unwrap().clear();
        let (again, _) = undo_in_order(&dirs, "run-a", "SWITCH SD", &progress, &step, || {
            log.lock().unwrap().push("files".to_string());
            ApiResult::Ok(())
        })
        .unwrap();
        assert!(!again);
        assert_eq!(*log.lock().unwrap(), vec!["files".to_string()]);
        // A run of files only goes straight to the files.
        log.lock().unwrap().clear();
        let (plain, _) = undo_in_order(&dirs, "run-none", "SWITCH SD", &progress, &step, || {
            log.lock().unwrap().push("files".to_string());
            ApiResult::Ok(())
        })
        .unwrap();
        assert!(!plain);
        assert_eq!(*log.lock().unwrap(), vec!["files".to_string()]);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn an_emummc_that_cannot_be_put_back_leaves_the_files_alone_and_says_so_in_three_parts() {
        let base = temp_folder("emm-undo-refused");
        let dirs = dirs_in(&base);
        let log = Mutex::new(Vec::new());
        let undo = base.join("undo-emummc.delta");
        std::fs::write(&undo, b"saved").unwrap();
        save_record(&dirs, "run-b", "applied", Some(&undo));
        let step = FakeEmummc {
            log: &log,
            fail_apply: false,
            fail_undo: true,
            undo_file: undo.clone(),
        };
        let progress = Recording(Mutex::new(vec![]));
        let error = undo_in_order(&dirs, "run-b", "SWITCH SD", &progress, &step, || {
            log.lock().unwrap().push("files".to_string());
            ApiResult::Ok(())
        })
        .unwrap_err();
        assert!(
            !log.lock().unwrap().contains(&"files".to_string()),
            "the files must not be put back alone"
        );
        let plain = error.plain();
        assert!(plain.what_happened.contains("could not be put back"));
        assert!(plain.still_safe.contains("still as the update left them"));
        assert_eq!(plain.what_to_do, "build it again");
        assert_eq!(
            carewrite::EmummcRunRecord::load(&dirs, "run-b")
                .unwrap()
                .state,
            "applied"
        );
        // The saved original bytes are gone: refused too, in words, files untouched.
        std::fs::remove_file(&undo).unwrap();
        let gone = undo_in_order(&dirs, "run-b", "SWITCH SD", &progress, &step, || {
            ApiResult::Ok(())
        })
        .unwrap_err();
        assert!(
            gone.plain()
                .what_happened
                .contains("original bytes is gone")
        );
        assert!(
            gone.plain()
                .still_safe
                .contains("still as the update left them")
        );
        // A stop before the writer made its undo file means nothing was written: only the files are put back.
        save_record(&dirs, "run-c", "writing", Some(&undo));
        let (put_back, _) = undo_in_order(&dirs, "run-c", "SWITCH SD", &progress, &step, || {
            ApiResult::Ok(())
        })
        .unwrap();
        assert!(!put_back);
        assert_eq!(
            carewrite::EmummcRunRecord::load(&dirs, "run-c")
                .unwrap()
                .state,
            "undone"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn files_that_cannot_be_put_back_after_the_emummc_was_say_the_card_still_starts() {
        let base = temp_folder("emm-undo-files");
        let dirs = dirs_in(&base);
        let log = Mutex::new(Vec::new());
        let undo = base.join("undo-emummc.delta");
        std::fs::write(&undo, b"saved").unwrap();
        save_record(&dirs, "run-d", "applied", Some(&undo));
        let step = FakeEmummc {
            log: &log,
            fail_apply: false,
            fail_undo: false,
            undo_file: undo.clone(),
        };
        let progress = Recording(Mutex::new(vec![]));
        let error = undo_in_order::<()>(&dirs, "run-d", "SWITCH SD", &progress, &step, || {
            Err(ApiError::refused("hbmenu.nro was changed since the update")
                .hint("put it back by hand"))
        })
        .unwrap_err();
        let plain = error.plain();
        assert!(
            plain.what_happened.contains("back on its older version")
                && plain.what_happened.contains("hbmenu.nro")
        );
        assert!(plain.still_safe.contains("still starts"));
        assert_eq!(plain.what_to_do, "put it back by hand");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn runs_say_whether_they_also_updated_the_emummc() {
        let base = temp_folder("emm-runs");
        let dirs = dirs_in(&base);
        std::fs::create_dir_all(dirs.run_dir("run-e")).unwrap();
        let record = carewrite::RunRecord {
            version: 1,
            run: "run-e".to_string(),
            plan_hash: "h".to_string(),
            card: carewrite::CardIdentity {
                label: "SWITCHTEST".to_string(),
                size_bytes: 1,
                model: None,
            },
            state: "applied".to_string(),
            started_at: "2026-12-01T10:00:00Z".to_string(),
            finished_at: Some("2026-12-01T10:01:00Z".to_string()),
            ops: Vec::new(),
            new_dirs: Vec::new(),
            stage_hash: "s".to_string(),
            steps: Vec::new(),
        };
        std::fs::write(
            dirs.run_dir("run-e").join("run.json"),
            serde_json::to_string(&record).unwrap(),
        )
        .unwrap();
        let plain = carewrite::list_runs(&dirs, "SWITCHTEST");
        assert_eq!(plain[0].system_software, None);
        save_record(&dirs, "run-e", "applied", None);
        let with = carewrite::list_runs(&dirs, "SWITCHTEST");
        assert_eq!(with[0].system_software.as_deref(), Some("applied"));
        assert_eq!(with[0].system_software_target.as_deref(), Some("23.5.0"));
        // A run id that is a path is never read.
        assert!(carewrite::EmummcRunRecord::load(&dirs, "../run-e").is_none());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn changes_to_the_emummc_are_named_by_what_they_are_for_the_undo_list() {
        assert_eq!(
            delta_purpose("system software 23.5.0 into the emuMMC of card:SWITCHTEST"),
            (Some("emummc_system_software"), Some("23.5.0".to_string()))
        );
        assert_eq!(
            delta_purpose("undo of: system software 22.1.0 into the emuMMC of card:SWITCHTEST"),
            (Some("emummc_system_software"), Some("22.1.0".to_string()))
        );
        assert_eq!(
            delta_purpose(
                "undo of: restore the emuMMC of card:SWITCHTEST from a backup image (5b7bcd91aa7099cd)"
            ),
            (Some("emummc_restore"), None)
        );
        assert_eq!(delta_purpose("install ASTRONEER"), (None, None));
    }

    /// A card whose games live in the console's own storage: every operation that changes a game is refused with the same three plain parts, and
    /// the games can still be read; an image file (a rehearsal) is never refused.
    #[test]
    fn a_card_whose_games_live_in_the_consoles_own_storage_refuses_every_change_in_three_parts() {
        let _serial = test_serial();
        let root = std::env::temp_dir().join(format!("ssm-api-sysnand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = sysnand::registered_folder(&root).join("00000001");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("aa.nca"), vec![0u8; 64]).unwrap();
        let target = Target {
            image: PathBuf::from("/dev/null"),
            base_offset: 0,
            label: Some("SWITCH2".into()),
            keys_path: PathBuf::from("/no/keys"),
            sd_root: Some(root.clone()),
            is_card: true,
        };
        let facts = target.games_facts().unwrap();
        assert_eq!(facts.home, cardgames::Home::Sysnand);
        assert!(facts.can_list && !facts.can_change);
        let options = UninstallOptions::default();
        let refusals = [
            uninstall_plan(&target, "0100000000001000", &options, &NoProgress).err(),
            move_plan(&target, "0100000000001000", "nand", &NoProgress).err(),
            move_repair_plan(&target, "0100000000001000", &NoProgress).err(),
            fix_plan(&target, &NoProgress).err(),
        ];
        for error in refusals {
            let error = error.expect("refused");
            assert_eq!(error.code, ErrorCode::Refused);
            assert!(
                error.message.contains("console's own storage"),
                "{}",
                error.message
            );
            assert!(
                error
                    .hint
                    .as_deref()
                    .is_some_and(|h| h.contains("Manage Software"))
            );
            assert!(
                error
                    .still_safe
                    .as_deref()
                    .is_some_and(|s| s.contains("cannot change"))
            );
        }
        // An image file is a rehearsal: no capability applies.
        let image = Target {
            is_card: false,
            ..target
        };
        assert!(image.games_facts().is_none() && image.require_can_change().is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn folder_config(root: &Path) -> library::LibraryConfig {
        let source =
            |label: &str, dir: &str, enabled: bool, purpose: &str| library::LibrarySource {
                label: label.into(),
                path: root.join(dir),
                priority: 1,
                enabled,
                include: vec![],
                exclude: vec![],
                purpose: purpose.into(),
            };
        library::LibraryConfig {
            version: 1,
            sources: vec![
                source("Games", "games", true, "games"),
                source("Paused", "paused", false, "games"),
                source("Firmware", "firmware", true, "firmware"),
                source("Gone", "no-such-share", true, "games"),
            ],
        }
    }

    #[test]
    fn looking_through_one_folder_is_refused_in_three_parts_before_anything_is_read() {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-api-{}-folder-scan",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["games", "paused", "firmware"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let config = folder_config(&root);
        let ask = |folder: &str| {
            library_scan(
                &config,
                &root.join("no-keys-needed"),
                &LibraryScanRequest {
                    folder: Some(folder.into()),
                    ..LibraryScanRequest::default()
                },
                &NoProgress,
            )
            .unwrap_err()
        };
        for (folder, code, words) in [
            (
                "Nope",
                ErrorCode::NotFound,
                "not one of your library folders",
            ),
            ("Firmware", ErrorCode::Refused, "not for games"),
            ("Paused", ErrorCode::Refused, "is paused"),
            ("Gone", ErrorCode::Io, "can't be reached right now"),
        ] {
            let error = ask(folder);
            assert_eq!(error.code, code, "{folder}: {error:?}");
            assert!(error.message.contains(words), "{folder}: {}", error.message);
            assert!(
                error.still_safe.is_some() && error.hint.is_some(),
                "{folder}"
            );
        }
        // The request still reads the old JSON: no folder means every folder, and the field is optional.
        let old: LibraryScanRequest = serde_json::from_str(r#"{"rescan":true}"#).unwrap();
        assert!(old.rescan && old.folder.is_none() && old.limit.is_none());
        let scoped: LibraryScanRequest = serde_json::from_str(r#"{"folder":"Games"}"#).unwrap();
        assert_eq!(scoped.folder.as_deref(), Some("Games"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn opening_a_library_folder_goes_through_its_label_and_a_recording_opener() {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-api-{}-folder-open",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("games")).unwrap();
        let config = folder_config(&root);
        let seen = Mutex::new(Vec::<PathBuf>::new());
        let opener = |path: &Path| -> std::io::Result<()> {
            seen.lock().unwrap().push(path.to_path_buf());
            Ok(())
        };
        let done = library_folder_open_with(&config, "Games", &opener).unwrap();
        assert!(done.opened);
        assert_eq!(done.folder, "Games");
        let opened = seen.lock().unwrap().clone();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0], root.join("games").canonicalize().unwrap());
        // A path is never opened, a folder that does not answer is refused, and nothing more was started.
        let root_path = root.display().to_string();
        for bad in [root_path.as_str(), "/", "games"] {
            let error = library_folder_open_with(&config, bad, &opener).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotFound, "{bad}");
        }
        let error = library_folder_open_with(&config, "Gone", &opener).unwrap_err();
        assert_eq!(error.code, ErrorCode::Io);
        assert_eq!(seen.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_contents_request_reads_filters_and_sorts_from_plain_words() {
        let request: LibraryFolderContentsRequest =
            serde_json::from_str(r#"{"folder":"Games","filter":"updates","query":"zelda","sort":"size","offset":10,"limit":50}"#).unwrap();
        assert_eq!(request.folder, "Games");
        assert_eq!((request.offset, request.limit), (10, 50));
        let minimal: LibraryFolderContentsRequest =
            serde_json::from_str(r#"{"folder":"Games"}"#).unwrap();
        assert!(minimal.filter.is_none() && minimal.query.is_empty() && minimal.limit == 0);
        let config = folder_config(&std::env::temp_dir());
        for (filter, sort) in [(Some("moon"), None), (None, Some("moon"))] {
            let error = library_folder_contents(
                &config,
                &LibraryFolderContentsRequest {
                    folder: "Games".into(),
                    filter: filter.map(str::to_string),
                    sort: sort.map(str::to_string),
                    ..LibraryFolderContentsRequest::default()
                },
            )
            .unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidArgument);
        }
        let error = library_folder_contents(
            &config,
            &LibraryFolderContentsRequest {
                folder: "Firmware".into(),
                ..LibraryFolderContentsRequest::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::Refused);
    }
}
