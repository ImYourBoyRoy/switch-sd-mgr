// ./src-tauri/src/core/api.rs
//! One service layer over the console-content features: cards, installed titles, install and
//! uninstall planning, delta building, the card write step, NSP export and the SD listing.
//! Operational Notes: the GUI (Tauri commands in `commands/games.rs`), the MCP server
//! (`core/mcp.rs`) and tests all call this module; the CLI in `main.rs` keeps its own printing
//! wrappers over the same core. Every mutating operation is split in three: PLAN (read-only, returns
//! a `plan_hash`), BUILD (needs that hash as `confirm`; writes a delta file, an image copy or the SD
//! files, never a block device) and APPLY (the only card write: delegates to the root-owned helper
//! through `sudo -n`, needs the delta's id as `confirm`, Linux only). Operations are serialized by a
//! global lock, report progress through `Progress`, check cancellation between stages and return
//! `ApiError` values with stable codes. Nothing here types, reads or stores a password.
use super::{
    cards, installer as inst, installplan, library, nand, nspfile, nspwrite, overlay as ov,
    sdinstall as sdi, sdstorage as sdx, titleinfo, titles, uninstallplan as up,
};
use anyhow::{Context, anyhow};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAIN_CARD_LABEL: &str = "SWITCH SD";
pub const HELPER_PATH: &str = "/usr/local/sbin/switch-sd-mgr-apply-delta";
pub const HELPER_SETUP_COMMAND: &str = "sudo bash tools/card/install-sudo-helpers.sh";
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
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
        }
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

#[derive(Debug, Clone, Serialize)]
pub struct ProgressEvent {
    pub operation: String,
    pub stage: String,
    pub message: String,
    pub done: Option<u64>,
    pub total: Option<u64>,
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
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(k) = &spec.keys {
        candidates.push(PathBuf::from(k));
    } else {
        if let Some(env) = std::env::var_os("SWITCH_SD_MGR_KEYS") {
            candidates.push(PathBuf::from(env));
        }
        if let Some(sd) = sd_root {
            candidates.push(sd.join("switch/prod.keys"));
        }
        if let Some(home) = user_home() {
            candidates.push(home.join(".switch/prod.keys"));
        }
    }
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        ApiError::new(ErrorCode::NotFound, "prod.keys was not found")
            .hint("pass the keys path, set SWITCH_SD_MGR_KEYS, or put prod.keys in ~/.switch/")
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
    let found = cards::locate_emummc(&list, label, |mount| {
        std::fs::read_to_string(Path::new(mount).join("emuMMC/emummc.ini")).ok()
    })
    .map_err(|e| ApiError::new(ErrorCode::NotFound, e.to_string()))?;
    Ok((PathBuf::from(found.device), found.base_offset, mount))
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
        Ok((
            image,
            spec.base_offset.unwrap_or(IMAGE_FILE_BASE_OFFSET),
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
    fn refuse_main(&self, main_label: &str) -> ApiResult<()> {
        if self
            .label
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case(main_label))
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

pub fn list_cards(main_label: &str) -> ApiResult<Vec<cards::Card>> {
    cards::list_cards(main_label).map_err(ApiError::from)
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
    pub problem: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct InstalledView {
    pub label: Option<String>,
    pub firmware: Option<String>,
    pub inventory: titles::Inventory,
    /// Application id (16 hex digits) -> display data.
    pub meta: BTreeMap<String, AppMeta>,
    pub notes: Vec<String>,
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

/// Where title icons (JPEG) are cached for the GUI.
pub fn default_icon_dir() -> PathBuf {
    user_dir("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache").join("icons")
}

fn app_metadata(target: &Target, keys: &nand::Keys) -> (BTreeMap<String, AppMeta>, Option<String>) {
    let icons = titleinfo::IconCache::new(default_icon_dir());
    let _ = std::fs::create_dir_all(default_icon_dir());
    let options = titleinfo::InstalledOptions {
        image: &target.image,
        base_offset: target.base_offset,
        keys,
        sd_root: target.sd_root.as_deref(),
        only: None,
        cache: Some(&icons),
    };
    match titleinfo::installed_titles_info(&options) {
        Ok(list) => (
            list.into_iter()
                .map(|t| {
                    let text = |s: &str| (!s.is_empty()).then(|| s.to_string());
                    (
                        t.application_id.clone(),
                        AppMeta {
                            name: text(&t.name),
                            publisher: text(&t.publisher),
                            display_version: text(&t.display_version),
                            icon_path: t.icon.as_ref().and_then(|i| i.path.clone()),
                            storage: text(&t.storage),
                            update_version: t.update_version,
                            dlc_count: t.dlc_count,
                            sizes: serde_json::to_value(&t.sizes).ok(),
                            problem: t.problem.clone(),
                            warnings: t.warnings.clone(),
                        },
                    )
                })
                .collect(),
            None,
        ),
        Err(error) => (
            BTreeMap::new(),
            Some(format!("names and icons could not be read: {error:#}")),
        ),
    }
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
    stage(
        progress,
        "installed_titles",
        "read",
        "reading the emuMMC system saves",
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
    let firmware = nand::read_firmware(target.source()?, target.base_offset, &keys, "api")
        .ok()
        .and_then(|r| r.version)
        .map(|v| v.as_triplet());
    let meta = if with_metadata {
        stage(
            progress,
            "installed_titles",
            "metadata",
            "reading names and icons",
        )?;
        let (meta, note) = app_metadata(target, &keys);
        notes.extend(note);
        meta
    } else {
        BTreeMap::new()
    };
    Ok(InstalledView {
        label: target.label.clone(),
        firmware,
        inventory,
        meta,
        notes,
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
    pub plan: installplan::InstallPlan,
}

#[derive(Debug, Serialize)]
pub struct InstallPlanView {
    pub packages: Vec<PackagePlanView>,
    pub installable: bool,
    pub bytes_to_copy: u64,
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
                    serde_json::json!([t.title_id, t.version, t.kind, t.action])).collect::<Vec<_>>(),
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
        let inventory = image.inventory()?;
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
            plan: p.plan.clone(),
        })
        .collect();
    let installable = !views.is_empty()
        && views.iter().all(|v| v.plan.refusals.is_empty())
        && views.iter().any(|v| v.plan.installable());
    let bytes = views.iter().map(|v| v.plan.bytes_to_copy).sum();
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
        let reasons: Vec<String> = view
            .packages
            .iter()
            .flat_map(|p| {
                p.plan
                    .refusals
                    .iter()
                    .map(|r| format!("{:?}: {}", r.code, r.message))
            })
            .collect();
        return Err(ApiError::refused(if reasons.is_empty() {
            "nothing to install".to_string()
        } else {
            reasons.join("; ")
        }));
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
            let inventory = image.inventory()?;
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
            return Err(ApiError::refused("nothing to install"));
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
// Uninstall

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallOptions {
    /// Keep tickets in ES (the console does; default true).
    #[serde(default = "yes")]
    pub keep_tickets: bool,
    /// Remove an application together with its update and add-ons (default true).
    #[serde(default = "yes")]
    pub cascade: bool,
    /// Run steps no console lab has confirmed yet.
    #[serde(default)]
    pub unverified_ok: bool,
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
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UninstallPlanView {
    pub plan: up::UninstallPlan,
    pub plan_hash: String,
}

fn uninstall_plan_inner(
    target: &Target,
    title: u64,
    options: &UninstallOptions,
    image: &inst::Image,
) -> ApiResult<(UninstallPlanView, titles::Inventory)> {
    let inventory = match &target.sd_root {
        Some(sd_root) if sdi::SdTarget::for_image(sd_root, image).is_ok() => {
            let sd = sdi::SdTarget::for_image(sd_root, image)?;
            sdi::inventory_with_sd(image, &sd)?
        }
        _ => image.inventory()?,
    };
    let plan = up::plan_for(
        &inventory,
        title,
        &up::UninstallOptions {
            keep_tickets: options.keep_tickets,
            cascade: options.cascade,
        },
        target.sd_root.is_some(),
    );
    let parts = vec![serde_json::json!({
        "title": format!("{title:016x}"),
        "removes": plan.removes.iter().map(|r| serde_json::json!([r.title_id, r.version, r.kind,
            r.content_to_delete.len(), r.ticket_rights_id])).collect::<Vec<_>>(),
        "refusals": plan.refusals.len(),
        "options": [options.keep_tickets, options.cascade, options.unverified_ok],
    })];
    let hash = plan_hash("uninstall", target.label.as_deref(), &parts);
    Ok((
        UninstallPlanView {
            plan,
            plan_hash: hash,
        },
        inventory,
    ))
}

pub fn uninstall_plan(
    target: &Target,
    title: &str,
    options: &UninstallOptions,
    progress: &dyn Progress,
) -> ApiResult<UninstallPlanView> {
    stage(progress, "uninstall_plan", "plan", "planning the removal")?;
    let id = parse_title_id(title)?;
    let keys = target.keys()?;
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    uninstall_plan_inner(target, id, options, &image).map(|(v, _)| v)
}

pub fn uninstall_build(
    target: &Target,
    title: &str,
    options: &UninstallOptions,
    out: &BuildOutput,
    confirm: &str,
    progress: &dyn Progress,
) -> ApiResult<BuildResult> {
    let _guard = OperationGuard::acquire("uninstall_build")?;
    target.refuse_main(MAIN_CARD_LABEL)?;
    let id = parse_title_id(title)?;
    stage(
        progress,
        "uninstall_build",
        "plan",
        "re-planning against the current card",
    )?;
    let keys = target.keys()?;
    let probe = inst::Image::file(&target.image, target.base_offset, &keys);
    let (view, _) = uninstall_plan_inner(target, id, options, &probe)?;
    check_confirm(&view.plan_hash, confirm, "uninstall plan")?;
    if !view.plan.executable() {
        return Err(ApiError::refused(
            view.plan
                .refusals
                .iter()
                .map(|(c, m)| format!("{c:?}: {m}"))
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    let timestamp = out.timestamp.unwrap_or_else(inst::unix_now);
    let description = format!("uninstall {title}");
    let (report, delta) = with_target(
        target,
        out,
        &format!("uninstall-{title}"),
        description,
        |image| {
            stage(
                progress,
                "uninstall_build",
                "write",
                "removing records and content",
            )?;
            let (plan_view, inventory) = uninstall_plan_inner(target, id, options, image)?;
            let any_sd = plan_view.plan.removes.iter().any(|r| {
                inventory
                    .apps
                    .iter()
                    .flat_map(|a| a.records.iter())
                    .any(|rec| rec.title_id == r.title_id && rec.storage == "sd card")
            });
            let report = match (&target.sd_root, any_sd) {
                (Some(sd_root), true) => serde_json::to_value(sdi::apply_uninstall_sd(
                    image,
                    sd_root,
                    &plan_view.plan,
                    &inventory,
                    options.unverified_ok,
                    timestamp,
                )?),
                _ => serde_json::to_value(inst::apply_uninstall(
                    image,
                    &plan_view.plan,
                    &inventory,
                    options.unverified_ok,
                    timestamp,
                )?),
            }
            .map_err(|e| anyhow!(e))?;
            Ok(report)
        },
    )?;
    Ok(BuildResult {
        plan_hash: view.plan_hash,
        delta,
        report,
        note: None,
    })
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
}

pub fn delta_info(path: &Path) -> ApiResult<DeltaInfo> {
    let (manifest, _) = ov::read_manifest(path)?;
    Ok(DeltaInfo {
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
        && now.first_sector_sha256 == t.first_sector_sha256;
    let mut device = std::fs::File::open(&image)?;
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

#[derive(Debug, Serialize)]
pub struct HelperStatus {
    pub platform_supported: bool,
    pub helper_installed: bool,
    /// Whether `sudo -n` may run the helper without a password (None when it could not be tested).
    pub passwordless: Option<bool>,
    pub helper_path: &'static str,
    pub setup_command: &'static str,
}

pub fn helper_status() -> HelperStatus {
    let platform = cfg!(target_os = "linux");
    let installed = platform && Path::new(HELPER_PATH).exists();
    let passwordless = if installed {
        std::process::Command::new("sudo")
            .args(["-n", "-l", HELPER_PATH])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()
            .map(|s| s.success())
    } else {
        None
    };
    HelperStatus {
        platform_supported: platform,
        helper_installed: installed,
        passwordless,
        helper_path: HELPER_PATH,
        setup_command: HELPER_SETUP_COMMAND,
    }
}

/// Runs the card-write helper. A trait so tests never run sudo.
pub trait HelperRunner {
    fn run(&self, args: &[String]) -> std::io::Result<std::process::Output>;
}

pub struct SudoHelper;

impl HelperRunner for SudoHelper {
    fn run(&self, args: &[String]) -> std::io::Result<std::process::Output> {
        std::process::Command::new("sudo")
            .arg("-n")
            .arg(HELPER_PATH)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
    }
}

#[derive(Debug, Serialize)]
pub struct ApplyResult {
    pub applied: bool,
    pub undo_file: Option<String>,
    pub output: String,
}

pub fn apply_delta(
    path: &Path,
    confirm: &str,
    undo_out: Option<&Path>,
    progress: &dyn Progress,
) -> ApiResult<ApplyResult> {
    apply_delta_with(path, confirm, undo_out, progress, &SudoHelper, true)
}

/// `check_card` is false only in tests, which have no card to read.
pub fn apply_delta_with(
    path: &Path,
    confirm: &str,
    undo_out: Option<&Path>,
    progress: &dyn Progress,
    runner: &dyn HelperRunner,
    check_card: bool,
) -> ApiResult<ApplyResult> {
    if !cfg!(target_os = "linux") {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "writing a card is supported on Linux only",
        )
        .hint("the delta file is complete: apply it on a Linux machine with tools/card/apply-delta.sh"));
    }
    let _guard = OperationGuard::acquire("apply_delta")?;
    let info = delta_info(path)?;
    check_confirm(&info.delta_id, confirm, "delta")?;
    let label = info.label.clone().ok_or_else(|| {
        ApiError::refused("the delta does not name a card label (it was built for an image file)")
    })?;
    if label.eq_ignore_ascii_case(MAIN_CARD_LABEL) {
        return Err(ApiError::refused("the delta targets the main card's label"));
    }
    if check_card {
        stage(
            progress,
            "apply_delta",
            "verify",
            "checking that the card still matches the delta",
        )?;
        let verify = delta_verify(
            path,
            &TargetSpec {
                image: format!("card:{label}"),
                ..Default::default()
            },
        )?;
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
    if !Path::new(HELPER_PATH).exists() && check_card {
        return Err(ApiError::new(
            ErrorCode::HelperMissing,
            "the card-write helper is not installed",
        )
        .hint(format!("run once: {HELPER_SETUP_COMMAND}")));
    }
    stage(
        progress,
        "apply_delta",
        "write",
        "writing the delta to the card",
    )?;
    let mut args = vec![
        label.clone(),
        path.display().to_string(),
        "--yes".to_string(),
    ];
    if let Some(undo) = undo_out {
        args.push("--undo-out".into());
        args.push(undo.display().to_string());
    }
    let output = runner.run(&args).map_err(|e| {
        ApiError::new(
            ErrorCode::HelperMissing,
            format!("could not run the helper: {e}"),
        )
        .hint(format!("run once: {HELPER_SETUP_COMMAND}"))
    })?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if !output.status.success() {
        let lower = text.to_lowercase();
        let error =
            if lower.contains("password is required") || lower.contains("a terminal is required") {
                ApiError::new(
                    ErrorCode::HelperMissing,
                    "sudo asked for a password: the passwordless helper is not set up",
                )
                .hint(format!("run once: {HELPER_SETUP_COMMAND}"))
            } else {
                ApiError::new(
                    ErrorCode::Io,
                    format!("the helper refused or failed: {}", tail(&text, 600)),
                )
            };
        return Err(error);
    }
    let undo_file = text
        .lines()
        .find_map(|l| l.strip_prefix("Undo file: "))
        .map(|s| s.trim().to_string());
    let verified = text.contains("VERIFIED");
    Ok(ApplyResult {
        applied: verified,
        undo_file,
        output: tail(&text, 1200),
    })
}

fn tail(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.len() <= max {
        t.to_string()
    } else {
        let mut start = t.len() - max;
        while !t.is_char_boundary(start) {
            start += 1;
        }
        t[start..].to_string()
    }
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
    config.save(&path).map_err(ApiError::from)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryScanRequest {
    /// Read every package again instead of reusing unchanged ones.
    #[serde(default)]
    pub rescan: bool,
    /// Stop after this many packages (quick look).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Scans the configured sources into the cached index (headers only; unchanged packages are reused).
pub fn library_scan(
    config: &library::LibraryConfig,
    keys_path: &Path,
    request: &LibraryScanRequest,
    progress: &dyn Progress,
) -> ApiResult<library::ScanReport> {
    let _guard = OperationGuard::acquire("library_scan")?;
    let keys = nand::Keys::load(keys_path)?;
    let index_path = library_index_path();
    if let Some(dir) = index_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let cancel = AtomicBool::new(false);
    let report_progress = |p: &library::ScanProgress| {
        progress.report(&ProgressEvent {
            operation: "library_scan".into(),
            stage: format!("{:?}", p.phase).to_lowercase(),
            message: p.current.clone().unwrap_or_default(),
            done: Some(p.done as u64),
            total: Some(p.total as u64),
        });
        if progress.is_cancelled() {
            cancel.store(true, Ordering::SeqCst);
        }
    };
    let (_, report) = library::scan(
        config,
        &index_path,
        &keys,
        &library::ScanOptions {
            rescan: request.rescan,
            limit: request.limit,
            flush_every: 100,
        },
        &library::ScanControl {
            cancel: Some(&cancel),
            progress: Some(&report_progress),
        },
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
}

/// What the library offers an emuMMC: installs, updates and DLC, ordered into an install queue.
/// Read-only; the queue's packages go to `install_plan` / `install_build` one by one.
pub fn library_plan(
    target: &Target,
    config: &library::LibraryConfig,
    request: &LibraryPlanRequest,
    progress: &dyn Progress,
) -> ApiResult<LibraryPlanView> {
    stage(
        progress,
        "library_plan",
        "plan",
        "planning against the cached library index",
    )?;
    let keys = target.keys()?;
    let index = library::LibraryIndex::load(&library_index_path())?;
    if index.packages.is_empty() {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "the library index is empty: scan the library first",
        ));
    }
    let view = library::aggregate(&index, &library::priorities(config));
    let image = inst::Image::file(&target.image, target.base_offset, &keys);
    let inventory = match &target.sd_root {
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
        deep: true,
        compressed_supported: false,
    };
    let env = library::PlanEnvironment {
        installed: &inventory,
        firmware: image.firmware(),
        free_nand: image.user_free_bytes().ok(),
        free_sd: None,
        free_ticket_slots: Some(
            super::titleops::ES_SLOTS.saturating_sub(inventory.ticket_count + 1),
        ),
        keys: Some(&keys),
    };
    let plan = library::plan(&view, &index, &env, &policy);
    let parts = vec![serde_json::json!({
        "queue": plan.queue.iter().map(|q| serde_json::json!([q.application_id, q.package.path, q.storage, q.title_ids])).collect::<Vec<_>>(),
        "bytes": [plan.totals.nand_bytes, plan.totals.sd_bytes],
    })];
    let hash = plan_hash("library", target.label.as_deref(), &parts);
    Ok(LibraryPlanView {
        plan,
        plan_hash: hash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Recording(Mutex<Vec<String>>);
    impl Progress for Recording {
        fn report(&self, event: &ProgressEvent) {
            self.0.lock().unwrap().push(event.stage.clone());
        }
    }

    // The operation lock and the cancel flag are process-wide: tests that use them run in turn.
    static SERIAL: Mutex<()> = Mutex::new(());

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
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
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
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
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

    struct Fake {
        calls: Mutex<Vec<Vec<String>>>,
        stdout: String,
        code: i32,
    }
    impl HelperRunner for Fake {
        fn run(&self, args: &[String]) -> std::io::Result<std::process::Output> {
            self.calls.lock().unwrap().push(args.to_vec());
            #[cfg(unix)]
            let status = std::os::unix::process::ExitStatusExt::from_raw(self.code << 8);
            #[cfg(not(unix))]
            let status = std::process::ExitStatus::default();
            Ok(std::process::Output {
                status,
                stdout: self.stdout.clone().into_bytes(),
                stderr: Vec::new(),
            })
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
    #[cfg(target_os = "linux")]
    fn applying_needs_the_right_confirmation_a_label_and_never_the_main_card() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fake = Fake {
            calls: Mutex::new(Vec::new()),
            stdout: "VERIFIED\nUndo file: /tmp/u\n".into(),
            code: 0,
        };
        let labelled = tiny_delta(Some("SWITCHTEST"));
        let id = delta_id(&labelled).unwrap();
        let wrong =
            apply_delta_with(&labelled, "nope", None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(wrong.code, ErrorCode::ConfirmationRequired);
        assert!(
            fake.calls.lock().unwrap().is_empty(),
            "the helper must not run without the confirmation"
        );
        let ok = apply_delta_with(&labelled, &id, None, &NoProgress, &fake, false).unwrap();
        assert!(ok.applied);
        assert_eq!(ok.undo_file.as_deref(), Some("/tmp/u"));
        let call = fake.calls.lock().unwrap()[0].clone();
        assert_eq!(call[0], "SWITCHTEST");
        assert!(call.contains(&"--yes".to_string()));
        let main = tiny_delta(Some(MAIN_CARD_LABEL));
        let main_id = delta_id(&main).unwrap();
        let refused =
            apply_delta_with(&main, &main_id, None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Refused);
        let image_delta = tiny_delta(None);
        let image_id = delta_id(&image_delta).unwrap();
        let no_label =
            apply_delta_with(&image_delta, &image_id, None, &NoProgress, &fake, false).unwrap_err();
        assert_eq!(no_label.code, ErrorCode::Refused);
        assert_eq!(
            fake.calls.lock().unwrap().len(),
            1,
            "only the valid call reached the helper"
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_password_prompt_becomes_a_helper_setup_hint() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        struct NeedsPassword;
        impl HelperRunner for NeedsPassword {
            fn run(&self, _args: &[String]) -> std::io::Result<std::process::Output> {
                Ok(std::process::Output {
                    status: std::os::unix::process::ExitStatusExt::from_raw(1 << 8),
                    stdout: Vec::new(),
                    stderr: b"sudo: a password is required".to_vec(),
                })
            }
        }
        let delta = tiny_delta(Some("SWITCHTEST"));
        let id = delta_id(&delta).unwrap();
        let e =
            apply_delta_with(&delta, &id, None, &NoProgress, &NeedsPassword, false).unwrap_err();
        assert_eq!(e.code, ErrorCode::HelperMissing);
        assert!(e.hint.unwrap().contains("install-sudo-helpers"));
    }

    #[test]
    fn helper_status_reports_the_platform_and_the_setup_command() {
        let status = helper_status();
        assert_eq!(status.setup_command, HELPER_SETUP_COMMAND);
        assert_eq!(status.platform_supported, cfg!(target_os = "linux"));
    }
}
