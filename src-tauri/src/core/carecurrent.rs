// ./src-tauri/src/core/carecurrent.rs
//! "Make this card current": the plan (read-only) and the build (stages files on this computer), for ONE card.
//! Operational Notes: phase 3 of docs/DESIGN_SD_CARE.md (sections 7.2 to 7.5). The plan starts from the care status of the card (what is on
//! it, what is behind, what is missing, the Home Menu themes) and decides, for each thing the person asked for (or, by default, each thing
//! that is on the card and behind), where its newest version comes from (the app's own recorded origin, else the origin the version was
//! compared with: a GitHub release, or the Homebrew App Store), what that download proves itself with, how big it is, and which Home Menu themes
//! are switched off first (owner decision 7 of section 21: the person is told in advance, in the plan's sentence). Things that cannot be
//! proven or found are LEFT OUT with the three plain parts, never guessed. The plan is saved under its hash (`plans/<hash>.json`) so the build
//! and the apply work from exactly what was shown; the hash covers the card's identity, every step, and a digest of the card's own bytes
//! that the plan relied on (the install record, the files it names, the version-carrying files, the theme folders), so a change on the card
//! after the plan makes the build refuse. Games are a separate part of the product (the library and queue), named as one line.
//! The card is only read here; `build_plan` takes a `&WritableCard` so a card that may not be written is refused before anything is staged.
use super::cardfacts::ContentsFacts;
use super::cardrecord::{self, FullRecord, Origin};
use super::care::{CardStatus, CareCard};
use super::carecontent::{self, PackageCache};
use super::carefirmware;
use super::careonline::OnlineState;
use super::carestage::{
    self, BuildInput, BuildReport, DownloadSpec, ItemReport, Proof, ReleaseQuery, SourceError,
    Sources, StageError, StageItem, ThemeStep,
};
use super::carewrite::{self, CardIdentity, CareDirs, StageManifest, WritableCard};
use super::catalog::{self, CatalogPackage, Catalogue, VersionOrder};
use super::downloader::{self, Source};
use super::firmware::FirmwareRelease;
use super::guard;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const START_UP: [&str; 2] = ["atmosphere", "hekate"];
const PLAN_VERSION: u32 = 1;

/// What the person (or the caller) chose.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanOptions {
    /// Only these things (ids as My SD shows them: `atmosphere`, `hekate`, an app's id). Left out: everything on the card that is behind.
    #[serde(default)]
    pub items: Option<Vec<String>>,
    /// With no `items`: also add Atmosphere and Hekate when they are not on the card. A blank card always does (it is set up).
    #[serde(default)]
    pub include_missing_startup: bool,
    /// With no `items`: also add the recommended apps that are not on the card. A blank card always does (it is set up).
    #[serde(default)]
    pub include_recommended: bool,
    /// Things to leave alone this time.
    #[serde(default)]
    pub leave_alone: Vec<String>,
    /// Firmware: `folder` always takes the Daybreak route (the files go in `firmware/`); left out, the route is discovered from the card
    /// (an emuMMC partition takes the offline emuMMC route).
    #[serde(default)]
    pub system_route: Option<String>,
    /// Home Menu themes: None switches them off when Atmosphere is updated, `true` always, `false` never.
    #[serde(default)]
    pub switch_off_themes: Option<bool>,
    /// Accept a download that has no published checksum (it is still read to the end, but nothing proves it is the real file).
    #[serde(default)]
    pub allow_unproven: bool,
    /// Firmware: the person approved emptying the card's `firmware/` folder first. Without it a folder that holds anything makes the
    /// plan leave the firmware out (`firmware_folder_not_empty`, in three parts); with it every file in the folder is saved and removed.
    #[serde(default)]
    pub replace_firmware_folder: bool,
}

/// A refusal of the whole plan, in the three plain parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRefusal {
    pub code: &'static str,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

fn refusal(code: &'static str, what: impl Into<String>, safe: &str, todo: &str) -> PlanRefusal {
    PlanRefusal {
        code,
        what_happened: what.into(),
        still_safe: safe.to_string(),
        what_to_do: todo.to_string(),
    }
}

/// A finding in the plan, in the three plain parts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanNote {
    pub code: String,
    /// The thing it is about (an app's id, `themes`, `card`).
    pub item: Option<String>,
    pub name: Option<String>,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

fn note(
    code: &str,
    item: Option<&str>,
    name: Option<&str>,
    what: impl Into<String>,
    safe: &str,
    todo: &str,
) -> PlanNote {
    PlanNote {
        code: code.to_string(),
        item: item.map(str::to_string),
        name: name.map(str::to_string),
        what_happened: what.into(),
        still_safe: safe.to_string(),
        what_to_do: todo.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// The plan's JSON

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StepOrigin {
    /// `builtin` (the reviewed starter list's GitHub release), `appstore`, `github`.
    pub kind: String,
    pub repo: Option<String>,
    pub name: Option<String>,
    /// The host the file comes from (`github.com`).
    pub host: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanTheme {
    pub title_id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanStep {
    pub order: usize,
    pub id: String,
    pub name: String,
    /// `startup`, `app`, `system`, `cleanup`.
    pub kind: &'static str,
    /// `update`, `install`, `place` (firmware put in the card's firmware folder), `quarantine`, `none`.
    pub action: &'static str,
    pub from: Option<String>,
    pub to: Option<String>,
    /// The download's size (what the host reports; the card needs about this much more after unpacking).
    pub bytes: Option<u64>,
    pub origin: Option<StepOrigin>,
    /// What the download proves itself with: `sha256`, `md5` or `none`.
    pub proof: Option<&'static str>,
    pub asset: Option<String>,
    pub note: Option<String>,
    /// For the clean-up step: the themes that are switched off.
    pub themes: Vec<PlanTheme>,
    /// For an update: the files the install record names for it, which an update may replace or remove once the new list is known.
    pub recorded_files: usize,
    /// The files this step adds or replaces on the card (the exact net list, at most 80; empty when the package could not be compared yet).
    pub changes: Vec<PlanChange>,
    /// How many files the step changes (`changes` may be shorter).
    pub changes_total: usize,
    /// The layout move of an app update, when the app lives somewhere else than its newest package puts it (empty otherwise).
    pub moves: Vec<PlanMove>,
    /// The ids of the things that need this step (empty: it is a choice of its own). The Home Menu themes follow `atmosphere` (or
    /// `system_software` when only the firmware changes); Atmosphere and Hekate follow `system_software` when the firmware
    /// cannot start without them.
    pub required_by: Vec<String>,
    /// Why, in plain words, when `required_by` is not empty.
    pub why: Option<String>,
}

/// A layout move in the plan: the newest package keeps the app somewhere else than where the card has it, so its files go to the new place and
/// the one old program file is removed (saved first; Undo puts it back).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanMove {
    /// The app's id and name.
    pub item: String,
    pub name: String,
    /// The old program file (removed after the new files are written and read back).
    pub from: String,
    /// The package's program file at its new place.
    pub to: String,
    /// The folder the app now lives in (`switch/Checkpoint/`).
    pub folder: String,
    /// How the old file was proven to be this app: `record` or `nacp`.
    pub proof: String,
    /// The proof in plain words.
    pub why: String,
    /// The whole move in one plain sentence ("Checkpoint 3.10.1 -> 5.3.0: moves to switch/Checkpoint/ and removes switch/Checkpoint.nro").
    pub text: String,
}

/// One thing the review lets the person tick or untick: what is on the card and behind (or was asked for), with whether it is in this plan and
/// why it cannot be unticked. Cleanup steps (the Home Menu themes) are never a choice: they follow the step named in their `required_by`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanChoice {
    /// `atmosphere`, `hekate`, an app's id or `system_software`.
    pub id: String,
    pub name: String,
    /// `startup`, `app` or `system`.
    pub kind: &'static str,
    pub from: Option<String>,
    pub to: Option<String>,
    /// It is asked for in this plan (ticked). A thing that is left alone is never ticked.
    pub selected: bool,
    /// It will not be planned: this time (`leave_alone`) or because the card's record says "leave this one alone".
    pub left_alone: bool,
    /// The card's record says "leave this one alone" (it stays that way until the person says otherwise); `left_alone` without this is for this plan only.
    pub left_alone_saved: bool,
    /// It cannot be unticked while the things in `required_by` are in the plan.
    pub locked: bool,
    pub required_by: Vec<String>,
    pub why: Option<String>,
    /// The order of the card's version and the newest one cannot be proven (or the card's cannot be read): "update everything" never ticks it; it goes on the card
    /// when it is asked for by name, as the person's own choice (the download is proven like any other).
    pub unordered: bool,
    /// False when the engine tried to plan it and could not (`skipped` says why): it is not offered as a tick, it is shown once as "not updated".
    pub applicable: bool,
    /// Why it was not planned, in the three plain parts (None when it can be ticked).
    pub skipped: Option<PlanNote>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanDownload {
    pub item: String,
    pub name: String,
    pub host: String,
    pub bytes: Option<u64>,
    pub proof: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanSpace {
    /// A guess made before anything is downloaded: the downloads' sizes plus a margin (the build measures the real need).
    pub needed_bytes: u64,
    pub free_bytes: Option<u64>,
    pub over_by_bytes: u64,
    /// False only when even the downloads' sizes do not fit.
    pub fits: bool,
    pub estimate: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Sentence {
    pub updates: usize,
    pub adds: usize,
    /// How many of the updates move an app into the folder its newest package uses.
    pub moves: usize,
    pub bytes: u64,
    pub themes_switched_off: usize,
    /// The firmware version the plan puts in the card's firmware folder (None: not part of this plan).
    pub system: Option<String>,
    /// Why the themes are switched off: `atmosphere` or `system_software`.
    pub themes_because: &'static str,
    /// The same sentence in English, for the command line and agents (the app writes its own from the numbers).
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GamesLine {
    /// Games are looked after by the game library and the waiting list, not by this plan.
    pub separate: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UndoNote {
    /// Where the old files are kept (`this computer`).
    pub kept_on: &'static str,
    pub until: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Kept {
    /// Things the person said to leave alone.
    pub left_alone: usize,
    /// Things already current.
    pub current: usize,
}

/// How the firmware reaches the console for a card: `Emummc` (installed offline into the card's own emuMMC, so the card only has to go back
/// in the console) or `Folder` (the files go in the card's `firmware/` folder and Daybreak installs them on the console).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Emummc,
    Folder,
}

/// The route for a card, DISCOVERED from the card: an emuMMC that `emuMMC/emummc.ini` does not switch off, on its own partition (type 0xE0) or kept as
/// files whose parts add up (`core::nandstore`), takes the emuMMC route; everything else (no emuMMC, an emuMMC that cannot be used, a card that could not be read) takes the folder route. `forced`
/// `Some("folder")` (the person asked for the files only) always takes the folder route.
pub fn firmware_route(card: &CareCard, forced: Option<&str>) -> Route {
    if forced == Some("folder") {
        return Route::Folder;
    }
    let emummc = card.facts.as_ref().map(|f| &f.emummc);
    if emummc.is_some_and(|e| {
        e.enabled != Some(false)
            && (e.kind == Some("partition")
                || (e.kind == Some("files") && e.can.contains(&"update_system")))
    }) {
        Route::Emummc
    } else {
        Route::Folder
    }
}

/// What the plan says about the firmware it will put in the card's firmware folder (present only when it is part of the plan).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FirmwarePlan {
    pub version: String,
    pub asset: String,
    /// The archive's size as the host reports it (what it unpacks to is about the same).
    pub bytes: Option<u64>,
    pub host: String,
    /// The release feed it comes from (`owner/name`).
    pub repo: String,
    /// `emummc` (installed into the card's emuMMC offline: the card only has to go back in the console) or `folder` (the files go in the card's
    /// `firmware/` folder and Daybreak installs them on the console).
    pub route: &'static str,
    /// The folder below the card root (`firmware`), or `emuMMC` for the emuMMC route.
    pub folder: String,
    /// `.nca` files already in that folder: replaced by the new set (each is saved first, and Undo puts it back).
    pub replaces_files: usize,
    /// The person approved emptying the folder: every file in it (`replaces_files`) is saved first and removed.
    #[serde(default)]
    pub empties_folder: bool,
    /// Files and folders in it that are not system update files: never touched (none when the folder is emptied).
    pub left_alone: usize,
    /// The checks every download passes before a file reaches the card, in order.
    pub checks: Vec<&'static str>,
    /// Nothing on the console changes when this plan is applied: only the card's files do.
    pub console_changes: bool,
    /// The plain steps to finish on the console.
    pub daybreak: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CarePlan {
    pub plan_hash: String,
    /// `card:LABEL`.
    pub card: String,
    pub executable: bool,
    pub sentence: Sentence,
    pub steps: Vec<PlanStep>,
    /// Everything the person can tick or untick for this card (see `PlanChoice`), whatever this plan includes: plan again with `items` set to
    /// the ids that stay ticked.
    pub choices: Vec<PlanChoice>,
    /// Every layout move of this plan (also on the step of its app).
    pub moves: Vec<PlanMove>,
    pub downloads: Vec<PlanDownload>,
    pub themes: Vec<PlanTheme>,
    pub space: PlanSpace,
    /// Things that were asked for (or are behind) and could not be planned, each with the three plain parts.
    pub left_out: Vec<PlanNote>,
    pub kept: Kept,
    pub refusals: Vec<PlanNote>,
    pub warnings: Vec<PlanNote>,
    /// Present when the plan puts firmware in the card's firmware folder.
    pub firmware: Option<FirmwarePlan>,
    pub games: GamesLine,
    pub undo: UndoNote,
    pub card_identity: CardIdentity,
    pub online: OnlineState,
    pub looked_at: String,
}

/// What the build and the apply work from: exactly what the plan showed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedPlan {
    pub version: u32,
    pub plan_hash: String,
    pub card: CardIdentity,
    pub items: Vec<StageItem>,
    pub themes: Vec<ThemeStep>,
    pub steps: Vec<serde_json::Value>,
    pub allow_unproven: bool,
    /// The digest of the card's own bytes the plan relied on.
    pub digest: String,
    pub created_at: String,
}

impl SavedPlan {
    fn path(dirs: &CareDirs, plan_hash: &str) -> Result<std::path::PathBuf, String> {
        if plan_hash.len() != 16 || !plan_hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("{plan_hash:?} is not a plan hash"));
        }
        Ok(dirs.plans_root.join(format!("{plan_hash}.json")))
    }

    pub fn save(&self, dirs: &CareDirs) -> Result<(), String> {
        let path = Self::path(dirs, &self.plan_hash)?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        super::utils::atomic_write(&path, text.as_bytes())
            .map_err(|e| format!("the plan could not be saved: {e}"))
    }

    pub fn load(dirs: &CareDirs, plan_hash: &str) -> Result<Self, String> {
        let path = Self::path(dirs, plan_hash)?;
        let text = std::fs::read_to_string(&path)
            .map_err(|_| "There is no saved plan with that hash on this computer. Plan again and use the new plan_hash.".to_string())?;
        let saved: SavedPlan = serde_json::from_str(&text)
            .map_err(|e| format!("the saved plan is not readable: {e}"))?;
        if saved.version != PLAN_VERSION || saved.plan_hash != plan_hash {
            return Err("the saved plan is not for this hash".to_string());
        }
        Ok(saved)
    }
}

// ---------------------------------------------------------------------------------------------
// Where an item comes from

/// What a starter source says about getting one item (the reviewed list's repository, patterns and folders).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceDef {
    pub repo: String,
    pub alt_repo: Option<String>,
    pub kind: String,
    pub alt_kind: Option<String>,
    pub prerelease: bool,
    pub blacklist: Vec<String>,
    pub asset_pattern: Vec<String>,
    pub extra_assets: Vec<String>,
    pub install_dir: Option<String>,
}

/// The definition of `id` in the starter list, else the built-in one for Atmosphere and Hekate.
pub fn source_def(id: &str, starters: &[Source]) -> Option<SourceDef> {
    if let Some(source) = starters.iter().find(|s| s.id == id) {
        let descriptor = source.source.as_ref();
        let repo = descriptor
            .and_then(|d| d.repo.clone())
            .or_else(|| source.github_repo.clone())?;
        let alt = source.alt_source.as_ref();
        return Some(SourceDef {
            repo,
            alt_repo: alt
                .and_then(|d| d.repo.clone())
                .or_else(|| source.alt_github_repo.clone()),
            kind: descriptor.map_or_else(|| "github_release".to_string(), |d| d.kind.clone()),
            alt_kind: alt.map(|d| d.kind.clone()),
            prerelease: source
                .prerelease
                .or(descriptor.and_then(|d| d.prerelease))
                .unwrap_or(false),
            blacklist: source
                .blacklist
                .clone()
                .or_else(|| descriptor.and_then(|d| d.blacklist.clone()))
                .unwrap_or_default(),
            asset_pattern: source.asset_pattern.clone().unwrap_or_default(),
            extra_assets: source.extra_assets.clone().unwrap_or_default(),
            install_dir: source.install_dir.clone(),
        });
    }
    let strings = |list: &[&str]| list.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    match id {
        "atmosphere" => Some(SourceDef {
            repo: super::careonline::ATMOSPHERE_REPO.to_string(),
            alt_repo: None,
            kind: "github_release".to_string(),
            alt_kind: None,
            prerelease: false,
            blacklist: Vec::new(),
            asset_pattern: Vec::new(),
            extra_assets: strings(&["fusee.bin"]),
            install_dir: None,
        }),
        "hekate" => Some(SourceDef {
            repo: super::careonline::HEKATE_REPO.to_string(),
            alt_repo: None,
            kind: "github_release".to_string(),
            alt_kind: None,
            prerelease: false,
            blacklist: strings(&["joiner_scripts*", "nyx_usb_max_rate*", "hekate*-installer*"]),
            asset_pattern: strings(&["hekate_ctcaer_*_nyx_*.zip"]),
            install_dir: None,
            extra_assets: Vec::new(),
        }),
        _ => None,
    }
}

fn digest_proof(asset: &downloader::Asset) -> Proof {
    match asset.sha256.as_deref().map(str::trim) {
        Some(v) if v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit()) => Proof::Sha256 {
            value: v.to_ascii_lowercase(),
        },
        _ => Proof::None,
    }
}

fn spec_of(asset: &downloader::Asset) -> DownloadSpec {
    DownloadSpec {
        name: asset.name.clone(),
        url: asset.browser_download_url.clone(),
        bytes: asset.size,
        size_hint: asset.size,
        proof: digest_proof(asset),
    }
}

/// What one thing to change is, before its download is found.
struct Want {
    id: String,
    name: String,
    kind: &'static str,
    /// The version on the card (None: not on the card, or its version cannot be read).
    from: Option<String>,
    /// It is on the card (an update), as opposed to not there (an install).
    present: bool,
    /// `github` or `appstore`: where the version it was compared with came from.
    prefer: &'static str,
    /// The card's version is proven older (a start-up item that is behind).
    proven_older: bool,
    /// Asked for by name where the order of the versions cannot be proven.
    force: bool,
}

/// The firmware the firmware source offers for this card: the newest version that Atmosphere and Hekate both support and that has a
/// published SHA-256 (the care status's `recommended`), with the release it is downloaded from.
#[derive(Debug, Clone)]
pub struct FirmwareOffer {
    pub release: FirmwareRelease,
    /// The release feed (`owner/name`).
    pub repo: String,
}

/// Everything the plan reads, besides the card's own folder.
pub struct PlanContext<'a> {
    pub status: &'a CardStatus,
    /// The firmware that can be put on the card (None: the source has no verified copy that fits, or it was not looked up).
    pub firmware: Option<&'a FirmwareOffer>,
    /// The reviewed starter apps (for the merge with the catalogue).
    pub starters: &'a [catalog::Starter],
    /// The same list with every source's definition (patterns, folders, repositories).
    pub source_defs: &'a [Source],
    pub catalogue: Option<&'a Catalogue>,
    pub sources: &'a dyn Sources,
    pub online: OnlineState,
    /// The card's folder (read-only).
    pub root: &'a Path,
    pub now: &'a str,
    /// Where proven downloads are kept: the plan stages each candidate package here to compare its files with the card.
    pub dirs: &'a CareDirs,
    /// The remembered file lists of packages (None: only for this plan).
    pub packages_path: Option<&'a Path>,
    /// The console keys file was found (its path is never kept here). The offline emuMMC route needs it: a plan that would download 340 MB and
    /// then fail on a missing key file is refused up front, in three parts.
    pub keys_found: bool,
}

/// The most a package may weigh for the plan to fetch it just to compare its files (a bigger one is compared only when it is already here).
const PROBE_LIMIT_BYTES: u64 = 64 * 1024 * 1024;
/// A new install is staged while planning only when the host says it is small (an install may be many apps at once).
const INSTALL_PROBE_LIMIT_BYTES: u64 = 20 * 1024 * 1024;
/// The most changed files listed per step in the plan (the count is always exact).
const CHANGES_SHOWN: usize = 80;

/// One file a step would add or replace.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanChange {
    pub path: String,
    /// `create` or `replace`.
    pub action: &'static str,
}

/// Up to three of the kept files, in words.
fn kept_builds_text(paths: &[String]) -> String {
    let shown: Vec<&str> = paths.iter().take(3).map(String::as_str).collect();
    let more = paths.len().saturating_sub(shown.len());
    if more > 0 {
        format!("{} and {more} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// "A different build is on your card": the card's program file differs from the package's and nothing proves it is older.
/// The person asked for exactly this version where the app cannot tell which version is newer (or cannot read the installed one): said before, in three parts.
fn asked_by_name_note(item: &StageItem) -> PlanNote {
    note(
        "asked_by_name",
        Some(item.id.as_str()),
        Some(item.name.as_str()),
        format!(
            "You asked for {} {} where this app cannot tell which version is newer, so its program files are replaced with that version's (your own settings are kept).",
            item.name, item.to
        ),
        "Every file that is replaced is saved first, and Undo puts each one back exactly.",
        "Nothing to do. If you would rather keep what is on the card, untick it.",
    )
}

fn different_build_note(item: &StageItem, files: &str) -> PlanNote {
    note(
        "different_build",
        Some(item.id.as_str()),
        Some(item.name.as_str()),
        format!(
            "Your card has a different build of {} ({files}) than the newest package, and nothing proves yours is older, so it is kept: a build made for something else could stop it working.",
            item.name
        ),
        "Nothing was changed, and what you have keeps working.",
        "Leave it as it is. To use the store's build instead, remove yours by hand first and install it.",
    )
}

fn plan_error(code: &str, want: &Want, what: String, safe: &str, todo: &str) -> Box<PlanNote> {
    Box::new(note(
        code,
        Some(want.id.as_str()),
        Some(want.name.as_str()),
        what,
        safe,
        todo,
    ))
}

fn source_note(want: &Want, error: SourceError) -> Box<PlanNote> {
    match error.code {
        "not_looked_up" => plan_error(
            "needs_online",
            want,
            format!(
                "{} has not been looked up online yet, so its download is not known.",
                want.name
            ),
            "Nothing was changed.",
            "Look again while this computer is online, then make a plan again.",
        ),
        _ => plan_error(
            "download_not_found",
            want,
            format!(
                "The newest {} could not be found: {}",
                want.name, error.message
            ),
            "Nothing was changed.",
            "Look again in a little while, or leave this one out.",
        ),
    }
}

fn resolve_github(
    want: &Want,
    def: &SourceDef,
    sources: &dyn Sources,
    options: &PlanOptions,
    from_cache: &mut bool,
) -> Result<StageItem, Box<PlanNote>> {
    let info = sources
        .release(&ReleaseQuery {
            repo: def.repo.clone(),
            alt_repo: def.alt_repo.clone(),
            kind: def.kind.clone(),
            alt_kind: def.alt_kind.clone(),
            prerelease: def.prerelease,
        })
        .map_err(|e| source_note(want, e))?;
    *from_cache |= info.from_cache;
    let main = downloader::select_asset(&info.assets, &def.blacklist, &def.asset_pattern)
        .ok_or_else(|| {
            plan_error(
                "no_download",
                want,
                format!(
                    "The release {} of {} has no file this app can install.",
                    info.tag, want.name
                ),
                "Nothing was changed.",
                "Leave this one out and install it another way.",
            )
        })?;
    if let Some(from) = &want.from
        && !want.force
        && matches!(
            catalog::compare_versions(from, &info.tag),
            VersionOrder::Same | VersionOrder::Newer
        )
    {
        return Err(plan_error(
            "not_newer",
            want,
            format!(
                "{} {from} is not older than the release {}.",
                want.name, info.tag
            ),
            "Nothing was changed.",
            "Nothing to do.",
        ));
    }
    let spec = spec_of(main);
    if spec.proof == Proof::None && !options.allow_unproven {
        return Err(plan_error(
            "unproven",
            want,
            format!(
                "The download for {} {} has no published checksum, so it cannot be proven to be the real file.",
                want.name, info.tag
            ),
            "Nothing was changed, and nothing was downloaded.",
            "Leave it out, or accept downloads without a checksum for this plan if you trust the source.",
        ));
    }
    let mut extras = Vec::new();
    for asset in downloader::select_extra_assets(&info.assets, &def.extra_assets, main) {
        let extra = spec_of(asset);
        if extra.proof == Proof::None && !options.allow_unproven {
            return Err(plan_error(
                "unproven",
                want,
                format!(
                    "The extra file {} for {} has no published checksum, so it cannot be proven to be the real file.",
                    extra.name, want.name
                ),
                "Nothing was changed, and nothing was downloaded.",
                "Leave it out, or accept downloads without a checksum for this plan if you trust the source.",
            ));
        }
        extras.push(extra);
    }
    Ok(StageItem {
        id: want.id.clone(),
        name: want.name.clone(),
        kind: want.kind.to_string(),
        action: if want.present { "update" } else { "install" }.to_string(),
        from: want.from.clone(),
        to: info.tag.clone(),
        origin: Origin {
            kind: "github".to_string(),
            repo: Some(info.repo.clone()),
            name: None,
        },
        main: spec,
        extras,
        blacklist: def.blacklist.clone(),
        install_dir: def.install_dir.clone(),
        replace_folder: false,
        route: String::new(),
        proven_older: want.proven_older,
        force: want.force,
        moves: Vec::new(),
    })
}

fn resolve_store(want: &Want, package: &CatalogPackage) -> Result<StageItem, Box<PlanNote>> {
    if let Some(from) = &want.from
        && !want.force
        && matches!(
            catalog::compare_versions(from, &package.version),
            VersionOrder::Same | VersionOrder::Newer
        )
    {
        return Err(plan_error(
            "not_newer",
            want,
            format!(
                "{} {from} is not provably older than the store's {}.",
                want.name, package.version
            ),
            "Nothing was changed.",
            "Nothing to do.",
        ));
    }
    let url = catalog::zip_url(&package.name).ok_or_else(|| {
        plan_error(
            "no_download",
            want,
            format!(
                "The store's name for {} is not a safe name, so it was not used.",
                want.name
            ),
            "Nothing was changed.",
            "Leave this one out.",
        )
    })?;
    let proof = match package.md5.as_deref().map(str::trim) {
        Some(v) if v.len() == 32 && v.chars().all(|c| c.is_ascii_hexdigit()) => Proof::Md5 {
            value: v.to_ascii_lowercase(),
        },
        _ => Proof::None,
    };
    Ok(StageItem {
        id: want.id.clone(),
        name: want.name.clone(),
        kind: want.kind.to_string(),
        action: if want.present { "update" } else { "install" }.to_string(),
        from: want.from.clone(),
        to: package.version.clone(),
        origin: Origin {
            kind: "appstore".to_string(),
            repo: Some("https://switch.cdn.fortheusers.org".to_string()),
            name: Some(package.name.clone()),
        },
        main: DownloadSpec {
            name: format!("{}.zip", package.name),
            url,
            // The store's size is shown but not enforced (it is not documented as the zip's size); the MD5 is the proof.
            bytes: None,
            size_hint: package.bytes,
            proof,
        },
        extras: Vec::new(),
        blacklist: Vec::new(),
        install_dir: None,
        replace_folder: false,
        route: String::new(),
        proven_older: want.proven_older,
        force: want.force,
        moves: Vec::new(),
    })
}

// ---------------------------------------------------------------------------------------------
// The digest of what the plan relied on

fn blob_hash(root: &Path, rel: &str) -> serde_json::Value {
    match carewrite::file_state(root, rel) {
        Ok(Some(b)) => serde_json::json!(b.sha256),
        Ok(None) => serde_json::Value::Null,
        Err(_) => serde_json::json!("unreadable"),
    }
}

/// One digest of the card's own bytes the plan relied on: the install record, every file the record names for the chosen items, the files
/// that carry the versions, and the theme folders' listings.
pub fn card_digest(
    root: &Path,
    record: &FullRecord,
    item_ids: &[String],
    themes: &[ThemeStep],
) -> String {
    let mut parts: Vec<serde_json::Value> = Vec::new();
    parts.push(serde_json::json!([
        "record",
        record.state,
        blob_hash(root, carewrite::RECORD_REL)
    ]));
    let mut ids: Vec<&String> = item_ids.iter().collect();
    ids.sort();
    for id in ids {
        // The firmware's files are hashed by the build and the apply; the plan relies on a fingerprint of the folder (names and sizes).
        if id == carefirmware::ITEM_ID {
            parts.push(serde_json::json!([
                "firmware",
                carefirmware::folder_tree_listing(root)
            ]));
            continue;
        }
        let files: Vec<serde_json::Value> = record
            .record
            .as_ref()
            .and_then(|r| r.items.get(id))
            .map(|item| {
                item.files
                    .iter()
                    .map(|f| serde_json::json!([f.path, blob_hash(root, &f.path)]))
                    .collect()
            })
            .unwrap_or_default();
        parts.push(serde_json::json!(["item", id, files]));
    }
    parts.push(serde_json::json!([
        "package3",
        blob_hash(root, "atmosphere/package3")
    ]));
    parts.push(serde_json::json!([
        "hekate",
        blob_hash(root, "bootloader/update.bin")
    ]));
    for theme in themes {
        parts.push(serde_json::json!(["theme", theme.title_id, theme.tree]));
    }
    hash16(&serde_json::Value::Array(parts))
}

fn hash16(value: &serde_json::Value) -> String {
    carewrite::sha256_bytes(value.to_string().as_bytes())[..16].to_string()
}

// ---------------------------------------------------------------------------------------------
// Making the plan

fn host_of(spec: &DownloadSpec) -> String {
    spec.host()
}

#[allow(clippy::too_many_arguments)]
fn sentence_text(
    updates: usize,
    adds: usize,
    moves: usize,
    system: Option<(&str, bool)>,
    bytes: u64,
    themes: usize,
    themes_because: &str,
    left_out: usize,
) -> String {
    let mut parts = Vec::new();
    let thing = |n: usize| if n == 1 { "thing" } else { "things" };
    if updates > 0 {
        parts.push(if moves > 0 {
            format!(
                "updates {updates} {} ({moves} moved into {} own folder{})",
                thing(updates),
                if moves == 1 { "its" } else { "their" },
                if moves == 1 { "" } else { "s" }
            )
        } else {
            format!("updates {updates} {}", thing(updates))
        });
    }
    if adds > 0 {
        parts.push(format!("adds {adds}"));
    }
    if let Some((version, to_emummc)) = system {
        parts.push(if to_emummc {
            format!("updates this card's emuMMC to firmware {version}, offline")
        } else {
            format!("puts firmware {version} in the card's firmware folder")
        });
    }
    if parts.is_empty() {
        return if left_out > 0 {
            format!(
                "Nothing to update. {left_out} thing{} could not be updated (see why below), and nothing was changed.",
                if left_out == 1 { "" } else { "s" }
            )
        } else {
            "Nothing to change: everything checks out.".to_string()
        };
    }
    let mut text = format!("This {} ({}).", parts.join(" and "), human_bytes(bytes));
    match system {
        Some((_, true)) => text.push_str(
            " Put the card back in your console and start it afterwards. The firmware goes in last, and every change can be undone.",
        ),
        Some((_, false)) => text.push_str(
            " Nothing on your console changes until you run Daybreak on it; this only gets the files ready on the card.",
        ),
        None => {}
    }
    if themes > 0 {
        text.push_str(&format!(
            " It switches off {themes} Home Menu theme{} first, because {themes_because} changes; they are kept on the card and can be switched back on.",
            if themes == 1 { "" } else { "s" }
        ));
    }
    if left_out > 0 {
        text.push_str(&format!(
            " {left_out} thing{} left out (see why below).",
            if left_out == 1 { " was" } else { "s were" }
        ));
    }
    text.push_str(
        " Nothing else changes, and every file that is replaced is saved first so you can undo it.",
    );
    text
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn contents_of(status: &CardStatus) -> Option<&ContentsFacts> {
    // `CardStatus.contents` is the engine's own read of the themes and modules.
    status.contents.as_ref()
}

/// The firmware as one item to stage: the offered release, or the plain reason there is none to put on the card.
fn system_item(
    ctx: &PlanContext<'_>,
    status: &CardStatus,
    options: &PlanOptions,
) -> Result<StageItem, Box<PlanNote>> {
    let id = carefirmware::ITEM_ID;
    let name = carefirmware::ITEM_NAME;
    let left = |code: &str, what: String, safe: &str, todo: &str| {
        Box::new(note(code, Some(id), Some(name), what, safe, todo))
    };
    let Some(offer) = ctx.firmware else {
        return Err(left(
            "system_software_unavailable",
            "There is no verified copy of the firmware that Atmosphere and Hekate both support to put on the card right now: it was not looked up yet, or the firmware source does not have it with a published checksum.".to_string(),
            "Nothing was changed.",
            "Look again while this computer is online, then make a plan again.",
        ));
    };
    let version = offer.release.version.clone();
    let spec = carefirmware::spec_of(&offer.release).map_err(|problem| {
        left(
            "system_software_unproven",
            format!("Firmware {version} cannot be offered: {}.", problem.message),
            "Nothing was changed.",
            "Leave it out. A download with no published checksum is never used for firmware.",
        )
    })?;
    if status.firmware.installed.map(|v| v.to_string()).as_deref() == Some(version.as_str()) {
        return Err(left(
            "already_current",
            format!("Firmware {version} is already installed on this card's emuMMC."),
            "Nothing was changed.",
            "Nothing to do.",
        ));
    }
    if firmware_route(&status.card, options.system_route.as_deref()) == Route::Emummc {
        // The offline install needs the person's own console keys (to read the emuMMC's encrypted storage). Found before anything is
        // downloaded, so a missing file is said now, in words, and not after 340 MB.
        if !ctx.keys_found {
            return Err(left(
                "keys_missing",
                format!(
                    "To put firmware {version} into this card's emuMMC offline, the app needs your console's key file (prod.keys), and it could not find it."
                ),
                "Nothing was changed, and nothing was downloaded. The key file is never shown, copied or sent anywhere.",
                "Put your prod.keys in the keys folder next to the app (or in the switch folder on the card, or in ~/.switch). The app finds it by itself; then plan again. To get the files only, choose the firmware folder route instead.",
            ));
        }
        // The card has an emuMMC: the firmware is installed into it offline (the download is proven in the build; the emuMMC itself is read
        // and the change prepared by `api::care_build`). Nothing goes in the card's firmware folder, so its contents do not matter here.
        return Ok(StageItem {
            id: id.to_string(),
            name: name.to_string(),
            kind: carefirmware::KIND.to_string(),
            action: "update".to_string(),
            from: status.firmware.installed.map(|v| v.to_string()),
            to: version,
            origin: Origin {
                kind: "github".to_string(),
                repo: Some(offer.repo.clone()),
                name: Some(offer.release.asset_name.clone()),
            },
            main: spec,
            extras: Vec::new(),
            blacklist: Vec::new(),
            install_dir: None,
            replace_folder: false,
            route: carefirmware::ROUTE_EMUMMC.to_string(),
            proven_older: false,
            force: false,
            moves: Vec::new(),
        });
    }
    let record = cardrecord::read_full_record(ctx.root);
    if let Some(entry) = record
        .record
        .as_ref()
        .and_then(|r| r.items.get(carefirmware::ITEM_ID))
        && carefirmware::is_placed(ctx.root, entry, &version)
    {
        return Err(left(
            "already_placed",
            format!("Firmware {version} is already in the card's firmware folder, file for file."),
            "Nothing was changed.",
            "Nothing to do: open Daybreak on your console to install it.",
        ));
    }
    let folder = carefirmware::folder_facts(ctx.root);
    if !folder.is_empty() && !options.replace_firmware_folder {
        return Err(left(
            "firmware_folder_not_empty",
            format!(
                "The card's firmware folder is not empty: it holds {} file{} ({}), and putting firmware {version} there means emptying it first.",
                folder.all_files,
                if folder.all_files == 1 { "" } else { "s" },
                human_bytes(folder.all_bytes)
            ),
            "Nothing was changed, and nothing in that folder was touched.",
            "Approve emptying the folder to go on: every file in it is saved first and Undo puts each one back exactly (--force on the command line, overwrite in the MCP tool, the confirm button in the app). Or empty it yourself.",
        ));
    }
    let from = status
        .firmware
        .installed
        .or(status.firmware.folder_version)
        .map(|v| v.to_string());
    Ok(StageItem {
        id: id.to_string(),
        name: name.to_string(),
        kind: carefirmware::KIND.to_string(),
        action: if folder.nca_files > 0 {
            "update"
        } else {
            "install"
        }
        .to_string(),
        from,
        to: version,
        origin: Origin {
            kind: "github".to_string(),
            repo: Some(offer.repo.clone()),
            name: Some(offer.release.asset_name.clone()),
        },
        main: spec,
        extras: Vec::new(),
        blacklist: Vec::new(),
        install_dir: None,
        replace_folder: options.replace_firmware_folder,
        route: String::new(),
        proven_older: false,
        force: false,
        moves: Vec::new(),
    })
}

/// Makes the plan for one card. Read-only: the card, the catalogue and the release answers are only read.
pub fn make_plan(
    ctx: &PlanContext<'_>,
    options: &PlanOptions,
) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
    let card: &CareCard = &ctx.status.card;
    let label = card.label.clone().unwrap_or_else(|| card.device.clone());
    // Refusals of the whole plan.
    if let Some(code) = guard::write_refusal_code(card.is_main) {
        return Err(refusal(
            code,
            format!(
                "{label} is the main card, and this app does not change it while it is being tested."
            ),
            "Nothing was changed, and your main card is exactly as it was.",
            "Choose a test card, or use the main card's look-only page to see what is out of date.",
        ));
    }
    // A Switch card is made current; a blank card (nothing on it but the operating system's own folders) is set up: the same plan with nothing
    // installed yet. Every other kind is refused.
    if card.kind != "switch_card" && card.kind != "blank" {
        return Err(refusal(
            "not_a_switch_card",
            format!(
                "{label} is not a Switch card this app makes current (it is {}).",
                card.kind.replace('_', " ")
            ),
            "Nothing was changed.",
            "Choose a Switch card or an empty card.",
        ));
    }
    let set_up = card.kind == "blank";
    if !card.readable {
        return Err(refusal(
            "unreadable",
            format!("The files of {label} could not be read."),
            "Nothing was changed.",
            "Plug the card in again and look again.",
        ));
    }
    if card.mount.is_none() {
        return Err(refusal(
            "not_mounted",
            format!("{label} is not open on this computer."),
            "Nothing was changed.",
            "Open the card in your file manager, then look again.",
        ));
    }
    if ctx.status.record.state == "newer_format" {
        return Err(refusal(
            "record_newer",
            format!("The record on {label} was written by a newer version of this app."),
            "Nothing was changed.",
            "Update this app, then make the card current.",
        ));
    }
    let unfinished = carewrite::unfinished_runs(ctx.root);
    if let Some(run) = unfinished.first() {
        return Err(refusal(
            "unfinished_run",
            format!(
                "An earlier update of {label} (run {}) was stopped before it finished.",
                run.run
            ),
            "Nothing was changed by looking. The card holds the work that was done, and it can be finished or put back.",
            &format!(
                "Finish it with the same plan ({}), or put the card back with undo for run {}.",
                run.plan_hash, run.run
            ),
        ));
    }

    let status = ctx.status;
    let mut left_out: Vec<PlanNote> = Vec::new();
    let mut warnings: Vec<PlanNote> = Vec::new();
    let mut wants: Vec<Want> = Vec::new();
    let mut kept = Kept {
        left_alone: 0,
        current: 0,
    };
    let chosen: Option<Vec<String>> = options
        .items
        .as_ref()
        .map(|list| list.iter().map(|s| s.trim().to_ascii_lowercase()).collect());
    let record_item = |id: &str| {
        status
            .record
            .items
            .iter()
            .find(|r| r.id.eq_ignore_ascii_case(id))
    };
    let saved_left_alone = |id: &str| record_item(id).is_some_and(|r| r.left_alone);
    let is_left_alone = |id: &str| {
        options
            .leave_alone
            .iter()
            .any(|l| l.eq_ignore_ascii_case(id))
            || saved_left_alone(id)
    };
    let skip = |id: &str, kept: &mut Kept| -> bool {
        if is_left_alone(id) {
            kept.left_alone += 1;
            return true;
        }
        false
    };
    // What the review lets the person tick: everything on the card that is behind (or asked for), in this order.
    let mut choices: Vec<PlanChoice> = Vec::new();
    let wanted = |id: &str| {
        chosen
            .as_ref()
            .is_none_or(|c| c.iter().any(|w| w == &id.to_ascii_lowercase()))
    };
    let explicit = chosen.is_some();
    // Setting up a blank card adds every start-up file and every recommended app that is missing (the review lets the person untick any of them).
    let include_missing_startup = options.include_missing_startup || set_up;
    let include_recommended = options.include_recommended || set_up;

    // Start-up files.
    for (id, name, item) in [
        ("atmosphere", "Atmosphere", &status.start_up.atmosphere),
        ("hekate", "Hekate", &status.start_up.hekate),
    ] {
        let is_wanted = wanted(id);
        let needs = match item.status {
            "behind" | "unknown_version" => true,
            "not_on_card" => explicit || include_missing_startup,
            _ => false,
        };
        let listed = matches!(item.status, "behind" | "unknown_version")
            || (item.status == "not_on_card" && include_missing_startup);
        if listed || (is_wanted && needs) {
            choices.push(PlanChoice {
                id: id.to_string(),
                name: name.to_string(),
                kind: "startup",
                from: item.installed.map(|v| v.to_string()),
                to: item.latest.map(|v| v.to_string()),
                selected: is_wanted && needs && !is_left_alone(id),
                left_alone: is_left_alone(id),
                left_alone_saved: saved_left_alone(id),
                locked: false,
                required_by: Vec::new(),
                why: None,
                unordered: false,
                applicable: true,
                skipped: None,
            });
        }
        if !is_wanted {
            continue;
        }
        if item.status == "current" {
            kept.current += 1;
        }
        if !needs {
            if explicit && item.status == "current" {
                left_out.push(note(
                    "already_current",
                    Some(id),
                    Some(name),
                    format!("{name} is already current."),
                    "Nothing was changed.",
                    "Nothing to do.",
                ));
            }
            continue;
        }
        if skip(id, &mut kept) {
            continue;
        }
        wants.push(Want {
            id: id.to_string(),
            name: name.to_string(),
            kind: "startup",
            from: item.installed.map(|v| v.to_string()),
            present: item.status != "not_on_card",
            prefer: "github",
            proven_older: item.status == "behind",
            force: false,
        });
    }
    // Apps.
    let entries = catalog::merge(ctx.starters, ctx.catalogue);
    for app in &status.apps.items {
        let is_wanted = wanted(&app.id);
        let needs = match app.status {
            "behind" => true,
            "not_installed" => (explicit && is_wanted) || (include_recommended && app.recommended),
            // An order that cannot be proven is the person's call: it is planned only when asked for by name.
            "different" | "version_unknown" => explicit && is_wanted,
            _ => false,
        };
        let listed = matches!(app.status, "behind" | "different" | "version_unknown")
            || (app.status == "not_installed" && include_recommended && app.recommended);
        if listed || (is_wanted && needs) {
            choices.push(PlanChoice {
                id: app.id.clone(),
                name: app.name.clone(),
                kind: "app",
                from: app.installed.as_ref().and_then(|i| i.version.clone()),
                to: app.latest.as_ref().map(|l| l.version.clone()),
                selected: is_wanted && needs && !is_left_alone(&app.id),
                left_alone: is_left_alone(&app.id),
                left_alone_saved: saved_left_alone(&app.id),
                locked: false,
                required_by: Vec::new(),
                why: None,
                unordered: matches!(app.status, "different" | "version_unknown"),
                applicable: true,
                skipped: None,
            });
        }
        if !is_wanted {
            continue;
        }
        if app.status == "current" {
            kept.current += 1;
        }
        if !needs {
            if explicit {
                left_out.push(note(
                    "nothing_to_do",
                    Some(app.id.as_str()),
                    Some(app.name.as_str()),
                    format!(
                        "{} is {}.",
                        app.name,
                        app.reason.message.trim_end_matches('.')
                    ),
                    "Nothing was changed.",
                    "Nothing to do.",
                ));
            }
            continue;
        }
        if skip(&app.id, &mut kept) {
            continue;
        }
        let prefer = match record_item(&app.id).map(|r| r.origin.kind.as_str()) {
            Some("appstore") => "appstore",
            Some("github") | Some("builtin") => "github",
            _ => match app.latest.as_ref().map(|l| l.from) {
                Some("appstore") => "appstore",
                _ => "github",
            },
        };
        wants.push(Want {
            id: app.id.clone(),
            name: app.name.clone(),
            kind: "app",
            from: app.installed.as_ref().and_then(|i| i.version.clone()),
            present: app.installed.is_some(),
            prefer,
            proven_older: false,
            force: explicit && is_wanted && matches!(app.status, "different" | "version_unknown"),
        });
    }
    if let Some(chosen) = &chosen {
        for id in chosen {
            let known = id == "atmosphere"
                || id == "hekate"
                || id == carefirmware::ITEM_ID
                || status
                    .apps
                    .items
                    .iter()
                    .any(|a| a.id.eq_ignore_ascii_case(id));
            if !known {
                left_out.push(note(
                    "unknown_item",
                    Some(id.as_str()),
                    None,
                    format!("\"{id}\" is not something this app knows how to put on the card."),
                    "Nothing was changed.",
                    "Pick it from the list on the My SD page.",
                ));
            }
        }
    }

    // The firmware: only when it is asked for by name (it is a download of hundreds of megabytes, so it is never a surprise).
    // On a card with an emuMMC, "make this card current" includes the firmware when it is behind and the card says it can take it (the
    // emuMMC route: nothing is left for the person to do on the console); on any other card it stays something the person asks for by name.
    let asked_by_name = chosen
        .as_ref()
        .is_some_and(|c| c.iter().any(|w| w == carefirmware::ITEM_ID));
    let asked_by_route = chosen.is_none()
        && firmware_route(&status.card, options.system_route.as_deref()) == Route::Emummc
        && status.firmware.verdict.code == "update_ready";
    let asked_system = asked_by_name || asked_by_route;
    // Inside "make this card current" on a card with an emuMMC, without the key file the firmware cannot even be read, so it is neither checked
    // nor updated: said, so the person knows why only the files were updated.
    if chosen.is_none()
        && !ctx.keys_found
        && firmware_route(&status.card, options.system_route.as_deref()) == Route::Emummc
    {
        left_out.push(note(
            "keys_missing",
            Some(carefirmware::ITEM_ID),
            Some(carefirmware::ITEM_NAME),
            "This card has an emuMMC, but the app needs your console's key file (prod.keys) to read its firmware, and it could not find it, so the firmware was not checked or updated.",
            "Nothing was changed, and the rest of this update goes ahead. The key file is never shown, copied or sent anywhere.",
            "Put your prod.keys in the keys folder next to the app (or in the switch folder on the card, or in ~/.switch). The app finds it by itself; then plan again.",
        ));
    }
    let mut system_stage: Option<StageItem> = None;
    let mut key_refusal: Option<PlanNote> = None;
    if asked_system && !skip(carefirmware::ITEM_ID, &mut kept) {
        match system_item(ctx, status, options) {
            Ok(item) => system_stage = Some(item),
            // Asked for by name, a missing key file is a refusal (the button was pressed for exactly this); inside "make this card current" it
            // is only left out, and the homebrew still goes ahead.
            Err(n) if n.code == "keys_missing" && asked_by_name => key_refusal = Some(*n),
            Err(n) => left_out.push(*n),
        }
    }
    // The firmware is a choice too: on a card with an emuMMC when the key file is found and it is behind, or whenever it was named.
    let system_route = firmware_route(&status.card, options.system_route.as_deref());
    if status.firmware.verdict.code == "update_ready"
        && ((system_route == Route::Emummc && ctx.keys_found) || asked_by_name)
    {
        choices.push(PlanChoice {
            id: carefirmware::ITEM_ID.to_string(),
            name: carefirmware::ITEM_NAME.to_string(),
            kind: "system",
            from: status.firmware.installed.map(|v| v.to_string()),
            to: status
                .firmware
                .verdict
                .recommended
                .or(status.firmware.verdict.wanted)
                .map(|v| v.to_string()),
            selected: asked_system && !is_left_alone(carefirmware::ITEM_ID),
            left_alone: is_left_alone(carefirmware::ITEM_ID),
            left_alone_saved: saved_left_alone(carefirmware::ITEM_ID),
            locked: false,
            required_by: Vec::new(),
            why: None,
            unordered: false,
            applicable: true,
            skipped: None,
        });
    }
    // THE DEPENDENCY RULE of the firmware. Into the card's emuMMC the firmware is written by this app, so a card whose Atmosphere
    // or Hekate cannot start it afterwards is never left that way: the start-up files that are too old for it go in first, in the same plan,
    // and the plan says so. (The Daybreak route only gets files ready on the card, so it keeps its warning.) A start-up file that is left
    // alone, or cannot be planned, leaves the plan refused further down (`update_startup_first`), in three parts.
    let mut pulled_in: Vec<&'static str> = Vec::new();
    if system_stage
        .as_ref()
        .is_some_and(|i| i.route == carefirmware::ROUTE_EMUMMC)
        && status.firmware.verdict.start_up_update_first
        && let Some(target) = status.firmware.verdict.wanted
    {
        for (id, name, item) in [
            ("atmosphere", "Atmosphere", &status.start_up.atmosphere),
            ("hekate", "Hekate", &status.start_up.hekate),
        ] {
            let too_old = item
                .supports_up_to
                .is_some_and(|supports| supports < target);
            let behind = matches!(item.status, "behind" | "unknown_version");
            if !too_old || !behind || is_left_alone(id) {
                continue;
            }
            // Already in the plan (ticked, or the default): it is only locked to the firmware. Not in it: it is added, and said.
            if wants.iter().any(|w| w.id == id) {
                pulled_in.push(id);
                continue;
            }
            wants.push(Want {
                id: id.to_string(),
                name: name.to_string(),
                kind: "startup",
                from: item.installed.map(|v| v.to_string()),
                present: true,
                prefer: "github",
                proven_older: true,
                force: false,
            });
            pulled_in.push(id);
            warnings.push(note(
                "startup_first",
                Some(id),
                Some(name),
                format!(
                    "{name} goes in first, because the {name} on this card is too old to start firmware {target} and the firmware step needs it."
                ),
                "Nothing was changed. If the firmware step stops, the card still starts on the old firmware with the new start-up files.",
                &format!("Nothing to do. To keep this version of {name}, leave the firmware out of this update too."),
            ));
        }
    }

    // Find each download.
    let mut items: Vec<StageItem> = Vec::new();
    let mut from_cache = false;
    for want in wants {
        let entry = entries.iter().find(|e| e.id.eq_ignore_ascii_case(&want.id));
        let def = source_def(&want.id, ctx.source_defs);
        let package = entry.and_then(|e| e.package.as_ref());
        let resolved = match (want.prefer, package, def.as_ref()) {
            ("appstore", Some(package), _) => resolve_store(&want, package),
            (_, _, Some(def)) => resolve_github(&want, def, ctx.sources, options, &mut from_cache),
            (_, Some(package), None) => resolve_store(&want, package),
            _ => Err(plan_error(
                "no_source",
                &want,
                format!("This app does not know where to get {} from.", want.name),
                "Nothing was changed.",
                "Leave it out, or add where it comes from in the catalogue sources.",
            )),
        };
        match resolved {
            Ok(item) => items.push(item),
            Err(n) => left_out.push(*n),
        }
    }
    items.sort_by_key(|i| {
        (
            START_UP
                .iter()
                .position(|s| *s == i.id)
                .unwrap_or(START_UP.len()),
            i.id.clone(),
        )
    });
    // Content proof: only what will really change stays in the plan. Each candidate package is staged on this computer (its download is proven
    // and kept for the build) and its files are compared with the card by hash; identical means "already current", whatever the version labels say.
    let identity = CardIdentity {
        label: label.clone(),
        size_bytes: card.size_bytes,
        model: card.model.clone(),
    };
    let mut cache = ctx
        .packages_path
        .map(PackageCache::load)
        .unwrap_or_default();
    let record_for_content = cardrecord::read_full_record(ctx.root);
    let mut changes_of: BTreeMap<String, Vec<PlanChange>> = BTreeMap::new();
    let mut sizes_of: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut moves_of: BTreeMap<String, Vec<PlanMove>> = BTreeMap::new();
    let mut cache_changed = false;
    let mut kept_items: Vec<StageItem> = Vec::new();
    for mut item in std::mem::take(&mut items) {
        let present = item.action == "update";
        let mut files = cache
            .get(&item.id, &item.to)
            .filter(|p| !p.download_sizes.is_empty())
            .map(|p| (p.files.clone(), p.download_sizes.clone()));
        // The names inside the package's program files (the proof of a layout move), from the remembered list or from this look.
        let mut identities: BTreeMap<String, carestage::NroIdentity> = cache
            .get(&item.id, &item.to)
            .map(|p| p.identities.clone())
            .unwrap_or_default();
        let mut probed_now = false;
        let mut trouble: Option<String> = None;
        let limit = if present {
            PROBE_LIMIT_BYTES
        } else {
            INSTALL_PROBE_LIMIT_BYTES
        };
        if files.is_none() && item.main.shown_bytes().is_none_or(|b| b <= limit) {
            match carestage::probe_item(
                &item,
                &identity,
                ctx.root,
                ctx.sources,
                ctx.dirs,
                options.allow_unproven,
            ) {
                Ok(report) => {
                    let found = carecontent::files_of(&report.files);
                    cache.put(
                        &item.id,
                        &item.to,
                        found.clone(),
                        report.download_sizes.clone(),
                    );
                    cache.put_identities(&item.id, &item.to, report.identities.clone());
                    identities = report.identities.clone();
                    probed_now = true;
                    cache_changed = true;
                    files = Some((found, report.download_sizes));
                }
                Err(e) if e.code == "not_downloaded" => {}
                Err(e) => trouble = Some(e.message),
            }
        }
        if let Some((found, sizes)) = files {
            let mut facts =
                carestage::facts_of(&item.kind, item.from.as_deref(), &item.to, present);
            facts.older_proven |= item.proven_older;
            facts.forced = item.force;
            let mut verdict =
                carecontent::verdict(ctx.root, &item.id, &found, &record_for_content, &facts);
            if present && verdict.overlap == 0 {
                // None of the package's files is on the card: the installed app lives somewhere else (an older release kept it loose in
                // `switch/`, the newest keeps it in a folder of its own). When its one program file is provably this app the update MOVES it;
                // otherwise it is left out, because an update would only add a second copy.
                if identities.is_empty() && !probed_now && item.kind == "app" {
                    // A package list remembered before the names inside program files were kept: read the (already proven and kept) download again.
                    if let Ok(report) = carestage::probe_item(
                        &item,
                        &identity,
                        ctx.root,
                        ctx.sources,
                        ctx.dirs,
                        options.allow_unproven,
                    ) {
                        cache.put_identities(&item.id, &item.to, report.identities.clone());
                        identities = report.identities;
                        cache_changed = true;
                    }
                }
                let installed_path = status
                    .apps
                    .items
                    .iter()
                    .find(|a| a.id.eq_ignore_ascii_case(&item.id))
                    .and_then(|a| a.installed.as_ref())
                    .and_then(|i| i.path.clone());
                let package = carecontent::PackageFiles {
                    files: found.clone(),
                    download_sizes: sizes.clone(),
                    identities: identities.clone(),
                };
                let proved = if item.kind == "app" {
                    carecontent::plan_move(
                        ctx.root,
                        &item.id,
                        installed_path.as_deref(),
                        &package,
                        &record_for_content,
                    )
                } else {
                    Err(carecontent::MoveRefusal {
                        code: "no_file",
                        detail: "start-up files are never moved".to_string(),
                    })
                };
                match proved {
                    Ok(mv) => {
                        // The package goes in at its new places like a fresh install (the card has none of its files), and the old file goes.
                        facts.update = false;
                        verdict = carecontent::verdict(
                            ctx.root,
                            &item.id,
                            &found,
                            &record_for_content,
                            &facts,
                        );
                        let folder = mv
                            .to
                            .rsplit_once('/')
                            .map_or(String::new(), |(dir, _)| format!("{dir}/"));
                        moves_of.entry(item.id.clone()).or_default().push(PlanMove {
                            item: item.id.clone(),
                            name: item.name.clone(),
                            from: mv.from.clone(),
                            to: mv.to.clone(),
                            folder: folder.clone(),
                            proof: mv.proof.clone(),
                            why: mv.why.clone(),
                            text: format!(
                                "{} {} -> {}: moves to {} and removes {}",
                                item.name,
                                item.from.clone().unwrap_or_else(|| "(unknown)".to_string()),
                                item.to,
                                folder,
                                mv.from
                            ),
                        });
                        item.moves = vec![mv];
                    }
                    Err(why) => {
                        left_out.push(note(
                            "files_elsewhere",
                            Some(item.id.as_str()),
                            Some(item.name.as_str()),
                            format!(
                                "{} is on the card, but the newest version keeps its files somewhere else, and this app could not prove the old file is the same app ({}).",
                                item.name, why.detail
                            ),
                            "Nothing was changed, and your copy of the app still works as it did.",
                            "Leave it as it is, or remove it by hand and install the newest version.",
                        ));
                        continue;
                    }
                }
            }
            let others = kept_builds_text(&verdict.kept_builds);
            if verdict.identical() {
                if verdict.kept_builds.is_empty() {
                    left_out.push(note(
                        "files_identical",
                        Some(item.id.as_str()),
                        Some(item.name.as_str()),
                        format!(
                            "{} is already current: its files are identical to the newest version.",
                            item.name
                        ),
                        "Nothing was changed.",
                        "Nothing to do.",
                    ));
                } else {
                    left_out.push(different_build_note(&item, &others));
                }
                continue;
            }
            if !verdict.kept_builds.is_empty() {
                let mut kept_note = different_build_note(&item, &others);
                kept_note.what_to_do =
                    "The rest of the update goes ahead; those files stay as they are.".to_string();
                warnings.push(kept_note);
            }
            if !sizes.is_empty() {
                sizes_of.insert(item.id.clone(), sizes.clone());
                // The real size of the download, measured here, replaces the store's hint.
                if item.main.bytes.is_none() {
                    item.main.size_hint = sizes.first().copied();
                }
                for (extra, size) in item.extras.iter_mut().zip(sizes.iter().skip(1)) {
                    if extra.bytes.is_none() {
                        extra.size_hint = Some(*size);
                    }
                }
            }
            changes_of.insert(
                item.id.clone(),
                verdict
                    .changes
                    .iter()
                    .map(|(path, action)| PlanChange {
                        path: path.clone(),
                        action,
                    })
                    .collect(),
            );
            if item.force {
                warnings.push(asked_by_name_note(&item));
            }
            kept_items.push(item);
            continue;
        }
        // The files could not be compared (not downloaded yet, too big, or the download failed): the numbers must prove it.
        let proven = !present
            || item.kind == "startup"
            || item.force
            || item
                .from
                .as_deref()
                .is_some_and(|f| catalog::compare_versions(f, &item.to) == VersionOrder::Older);
        if proven {
            if let Some(message) = trouble {
                warnings.push(note(
                    "files_not_compared",
                    Some(item.id.as_str()),
                    Some(item.name.as_str()),
                    format!("{}'s files could not be compared with the card: {message}", item.name),
                    "Nothing was changed.",
                    "The update still goes ahead only if you confirm it; it is checked file by file when it is prepared.",
                ));
            }
            if item.force {
                warnings.push(asked_by_name_note(&item));
            }
            kept_items.push(item);
        } else {
            left_out.push(note(
                "different",
                Some(item.id.as_str()),
                Some(item.name.as_str()),
                format!(
                    "{} is {} on the card and {} is the newest, but the version numbers do not match, and its files could not be compared.",
                    item.name,
                    item.from.clone().unwrap_or_else(|| "of unknown version".to_string()),
                    item.to
                ),
                "Nothing was changed.",
                "Look again while online, so the files can be compared and the files decide.",
            ));
        }
    }
    if let Some(system) = system_stage.take() {
        kept_items.push(system);
    }
    items = kept_items;
    let unmeasured: Vec<&str> = items
        .iter()
        .filter(|i| i.kind != carefirmware::KIND && !sizes_of.contains_key(&i.id))
        .map(|i| i.name.as_str())
        .collect();
    if !unmeasured.is_empty() {
        warnings.push(note(
            "size_not_measured",
            None,
            None,
            format!(
                "The size of {} was not measured before downloading, so the room needed is a first guess from what the host says.",
                unmeasured.join(", ")
            ),
            "Nothing was changed. The room is measured exactly before anything is written to the card.",
            "Nothing to do.",
        ));
    }
    if cache_changed && let Some(path) = ctx.packages_path {
        cache.save(path);
    }
    if from_cache {
        warnings.push(note(
            "release_from_cache",
            None,
            None,
            "Some download addresses come from an earlier look, not from just now.",
            "Nothing was changed. Every download is checked before it is used.",
            "Look again while online if you want the very newest.",
        ));
    }

    // Home Menu themes: switched off first when Atmosphere changes (or when asked), saved and reversible.
    let atmosphere_changes = items
        .iter()
        .any(|i| i.id == "atmosphere" && i.action == "update");
    // The firmware changes what the console runs once Daybreak has installed it, so the themes go off first for it too.
    let system_in_plan = items.iter().any(|i| i.kind == carefirmware::KIND);
    let want_themes = options
        .switch_off_themes
        .unwrap_or(atmosphere_changes || system_in_plan);
    let mut theme_steps: Vec<ThemeStep> = Vec::new();
    let mut refusals: Vec<PlanNote> = key_refusal.into_iter().collect();
    let themes_wanted =
        (want_themes && !items.is_empty()) || options.switch_off_themes == Some(true);
    let contents = if themes_wanted {
        contents_of(status)
    } else {
        None
    };
    if let Some(contents) = contents {
        for theme in &contents.themes {
            let live = ctx.root.join("atmosphere/contents").join(&theme.title_id);
            let moved = ctx
                .root
                .join("atmosphere/contents_quarantine")
                .join(&theme.title_id);
            if moved.exists() {
                refusals.push(note(
                        "theme_copy_exists",
                        Some("themes"),
                        theme.name.as_deref(),
                        format!("The Home Menu theme {} already has a saved copy on the card, so it cannot be switched off again.", theme.name.clone().unwrap_or_else(|| theme.title_id.clone())),
                        "Nothing was changed.",
                        "Look at the saved copy on the card (in atmosphere/contents_quarantine), then switch the theme back on or remove the saved copy, and plan again.",
                    ));
                continue;
            }
            theme_steps.push(ThemeStep {
                title_id: theme.title_id.clone(),
                name: theme.name.clone(),
                tree: carewrite::tree_hash(&live),
            });
        }
        if contents.theme_guard && !theme_steps.is_empty() {
            warnings.push(note(
                    "theme_guard_on",
                    Some("themes"),
                    None,
                    "The theme guard module is installed, which switches themes off by itself when the firmware changes.",
                    "Your themes are saved, not deleted.",
                    "Nothing to do: this app switches them off now so the Home Menu is safe either way.",
                ));
        }
    }
    let is_pulled = |id: &str| pulled_in.contains(&id);
    // Said, not silent: Atmosphere was left out of this plan while the card has themes that an Atmosphere update would have switched off.
    if explicit
        && !atmosphere_changes
        && !system_in_plan
        && options.switch_off_themes != Some(true)
        && status.start_up.atmosphere.status == "behind"
        && !wanted("atmosphere")
        && contents_of(status).is_some_and(|c| !c.themes.is_empty())
    {
        warnings.push(note(
            "themes_stay_on",
            Some("themes"),
            None,
            "Your Home Menu themes stay on, because Atmosphere is not part of this update. They are switched off first only when Atmosphere or the firmware changes.",
            "Nothing was changed.",
            "Tick Atmosphere again if you want it updated: its themes are then switched off first and kept on the card.",
        ));
    }
    let mut steps: Vec<PlanStep> = Vec::new();
    for item in items.iter().filter(|i| i.kind != carefirmware::KIND) {
        let recorded_files = record_item(&item.id).map_or(0, |r| r.files);
        steps.push(PlanStep {
            order: 0,
            id: item.id.clone(),
            name: item.name.clone(),
            kind: if item.kind == "startup" {
                "startup"
            } else {
                "app"
            },
            action: if item.action == "update" {
                "update"
            } else {
                "install"
            },
            from: item.from.clone(),
            to: Some(item.to.clone()),
            bytes: item.main.shown_bytes().map(|b| {
                b + item
                    .extras
                    .iter()
                    .filter_map(DownloadSpec::shown_bytes)
                    .sum::<u64>()
            }),
            origin: Some(StepOrigin {
                kind: if item.origin.kind == "github"
                    && ctx.source_defs.iter().any(|s| s.id == item.id)
                {
                    "builtin".to_string()
                } else {
                    item.origin.kind.clone()
                },
                repo: item.origin.repo.clone(),
                name: item.origin.name.clone(),
                host: host_of(&item.main),
            }),
            proof: Some(item.main.proof.word()),
            asset: Some(item.main.name.clone()),
            note: None,
            themes: Vec::new(),
            recorded_files,
            changes_total: changes_of.get(&item.id).map_or(0, Vec::len),
            moves: moves_of.get(&item.id).cloned().unwrap_or_default(),
            changes: changes_of
                .get(&item.id)
                .map(|c| c.iter().take(CHANGES_SHOWN).cloned().collect())
                .unwrap_or_default(),
            required_by: if is_pulled(&item.id) {
                vec![carefirmware::ITEM_ID.to_string()]
            } else {
                Vec::new()
            },
            why: is_pulled(&item.id).then(|| {
                format!(
                    "It goes in first because the firmware in this update needs a newer {} than the one on the card.",
                    item.name
                )
            }),
        });
    }
    let mut firmware_plan: Option<FirmwarePlan> = None;
    if let Some(item) = items.iter().find(|i| i.kind == carefirmware::KIND) {
        let to_emummc = item.route == carefirmware::ROUTE_EMUMMC;
        let folder = if to_emummc {
            carefirmware::FolderFacts::default()
        } else {
            carefirmware::folder_facts(ctx.root)
        };
        let recorded_files = record_item(&item.id).map_or(0, |r| r.files);
        let bytes = item.main.shown_bytes();
        let host = host_of(&item.main);
        steps.push(PlanStep {
            order: 0,
            id: item.id.clone(),
            name: item.name.clone(),
            kind: "system",
            action: if to_emummc { "emummc_update" } else { "place" },
            from: item.from.clone(),
            to: Some(item.to.clone()),
            bytes,
            origin: Some(StepOrigin {
                kind: item.origin.kind.clone(),
                repo: item.origin.repo.clone(),
                name: item.origin.name.clone(),
                host: host.clone(),
            }),
            proof: Some(item.main.proof.word()),
            asset: Some(item.main.name.clone()),
            note: Some(if to_emummc {
                format!(
                    "Updates this card's emuMMC to firmware {} offline (about {} to download and check here). It runs after the start-up files and apps are in place, and the original bytes of every area it changes are saved first so it can be undone. Nothing on the console's own storage changes: put the card back in the console and start it.",
                    item.to,
                    bytes.map_or_else(|| "its size is not known yet".to_string(), human_bytes)
                )
            } else {
                format!(
                    "Puts firmware {} in the card's firmware folder (about {}). Nothing on your console changes until you run Daybreak: it installs from that folder.",
                    item.to,
                    bytes.map_or_else(|| "its size is not known yet".to_string(), human_bytes)
                )
            }),
            themes: Vec::new(),
            recorded_files,
            changes: Vec::new(),
            changes_total: 0,
            moves: Vec::new(),
            required_by: Vec::new(),
            why: None,
        });
        if to_emummc {
            warnings.push(note(
                "emummc_update_order",
                Some(item.id.as_str()),
                Some(item.name.as_str()),
                format!(
                    "Firmware {} is installed into this card's emuMMC after everything else in this update. If it stops, the card still starts on the old firmware with the new start-up files.",
                    item.to
                ),
                "The emuMMC's original bytes are saved before anything is written, and applying that undo file puts the emuMMC back exactly. The console's own system storage is never touched.",
                "Nothing to do. Keep your own backup image of the emuMMC as well.",
            ));
        }
        if options.replace_firmware_folder && !folder.is_empty() && !to_emummc {
            warnings.push(note(
                "firmware_emptied",
                Some(item.id.as_str()),
                Some(item.name.as_str()),
                format!(
                    "You approved emptying the card's firmware folder: its {} file{} ({}) will be removed and replaced by the new set.",
                    folder.all_files,
                    if folder.all_files == 1 { "" } else { "s" },
                    human_bytes(folder.all_bytes)
                ),
                "Every one of those files is saved first, and Undo puts each one back exactly.",
                "Nothing to do.",
            ));
        } else if folder.nca_files > 0 && !to_emummc {
            warnings.push(note(
                "firmware_replaces",
                Some(item.id.as_str()),
                Some(item.name.as_str()),
                format!(
                    "The card's firmware folder already holds {} system update file{}. They are replaced by the new set: each is saved first, so Undo puts them back.",
                    folder.nca_files,
                    if folder.nca_files == 1 { "" } else { "s" }
                ),
                "Nothing is deleted without a saved copy, and anything in that folder that is not a system update file is never touched.",
                "Nothing to do.",
            ));
        }
        if status.firmware.verdict.start_up_update_first
            && !items
                .iter()
                .any(|i| i.kind == "startup" && i.action == "update")
        {
            let finding = note(
                "update_startup_first",
                Some(item.id.as_str()),
                Some(item.name.as_str()),
                format!(
                    "The Atmosphere and Hekate on this card do not support firmware {} yet.",
                    item.to
                ),
                if to_emummc {
                    "Nothing was changed: the emuMMC stays on its old firmware."
                } else {
                    "Putting the files on the card changes nothing on the console."
                },
                if to_emummc {
                    "Include Atmosphere and Hekate in this update (they go in first), then the firmware."
                } else {
                    "Update Atmosphere and Hekate (Make this card current) before you run Daybreak, or the card may not start Atmosphere afterwards."
                },
            );
            // Into the emuMMC the firmware is written by this app, so a card that could not start it afterwards is refused, not warned about.
            if to_emummc {
                refusals.push(finding);
            } else {
                warnings.push(finding);
            }
        }
        firmware_plan = Some(FirmwarePlan {
            version: item.to.clone(),
            asset: item.main.name.clone(),
            bytes,
            host,
            repo: item.origin.repo.clone().unwrap_or_default(),
            route: if to_emummc { "emummc" } else { "folder" },
            folder: if to_emummc {
                "emuMMC".to_string()
            } else {
                carefirmware::FOLDER.to_string()
            },
            replaces_files: if options.replace_firmware_folder {
                folder.all_files
            } else {
                folder.nca_files
            },
            empties_folder: options.replace_firmware_folder && !folder.is_empty(),
            left_alone: if options.replace_firmware_folder {
                0
            } else {
                folder.other_files + folder.folders
            },
            checks: vec!["checksum", "archive", "contents", "space"],
            console_changes: false,
            daybreak: if to_emummc {
                Vec::new()
            } else {
                carefirmware::DAYBREAK_STEPS.to_vec()
            },
        });
    } else if status.firmware.verdict.code == "update_ready"
        && !asked_system
        && chosen.is_none()
        && !is_left_alone(carefirmware::ITEM_ID)
    {
        steps.push(PlanStep {
            order: 0,
            id: "system_software".to_string(),
            name: "Firmware".to_string(),
            kind: "system",
            action: "none",
            from: status.firmware.installed.map(|v| v.to_string()),
            to: status.firmware.verdict.wanted.map(|v| v.to_string()),
            bytes: None,
            origin: None,
            proof: None,
            asset: None,
            note: Some("Not part of this update. Ask for \"firmware\" on its own to put the verified files in the card's firmware folder; the console is updated with Daybreak.".to_string()),
            themes: Vec::new(),
            recorded_files: 0,
            changes: Vec::new(),
            changes_total: 0,
            moves: Vec::new(),
            required_by: Vec::new(),
            why: None,
        });
    }

    if !theme_steps.is_empty() {
        steps.push(PlanStep {
            order: 0,
            id: "themes".to_string(),
            name: "Home Menu themes".to_string(),
            kind: "cleanup",
            action: "quarantine",
            from: None,
            to: None,
            bytes: None,
            origin: None,
            proof: None,
            asset: None,
            note: Some("Switched off first and kept on the card, so the Home Menu cannot be broken by a change of version.".to_string()),
            themes: theme_steps.iter().map(|t| PlanTheme { title_id: t.title_id.clone(), name: t.name.clone() }).collect(),
            recorded_files: 0,
            changes: Vec::new(),
            changes_total: 0,
            moves: Vec::new(),
            // Never a choice of its own: it follows Atmosphere (or, when only the firmware changes, the firmware).
            required_by: if options.switch_off_themes == Some(true) && !atmosphere_changes && !system_in_plan {
                Vec::new()
            } else if atmosphere_changes {
                vec!["atmosphere".to_string()]
            } else {
                vec![carefirmware::ITEM_ID.to_string()]
            },
            why: Some(if options.switch_off_themes == Some(true) && !atmosphere_changes && !system_in_plan {
                "You asked for the themes to be switched off.".to_string()
            } else if atmosphere_changes {
                "It is not a choice of its own: the themes are switched off first whenever Atmosphere is updated, and kept on the card.".to_string()
            } else {
                "It is not a choice of its own: the themes are switched off first whenever the firmware changes, and kept on the card.".to_string()
            }),
        });
    }
    // Order: themes go first (before anything that changes the version), then the rest in order.
    // The firmware that goes into the card's emuMMC is applied LAST (after every file of the card, so a card whose Atmosphere must be
    // updated first never gets the new firmware without it), and the list says so; the one placed in the firmware folder is a file like the others.
    steps.sort_by_key(|s| match (s.kind, s.action) {
        ("cleanup", _) => 0,
        ("startup", _) => 1,
        ("system", "emummc_update") => 4,
        ("system", _) => 2,
        _ => 3,
    });
    for (index, step) in steps.iter_mut().enumerate() {
        step.order = index + 1;
    }

    let downloads: Vec<PlanDownload> = items
        .iter()
        .flat_map(|i| {
            std::iter::once(&i.main)
                .chain(i.extras.iter())
                .map(move |d| (i, d))
        })
        .map(|(i, d)| PlanDownload {
            item: i.id.clone(),
            name: d.name.clone(),
            host: d.host(),
            bytes: d.shown_bytes(),
            proof: d.proof.word(),
        })
        .collect();
    let download_bytes: u64 = downloads.iter().filter_map(|d| d.bytes).sum();
    let needed = download_bytes + carewrite::SPACE_MARGIN_BYTES;
    let free = card.free_bytes;
    let fits = free.is_none_or(|f| f >= needed);
    if !fits {
        refusals.push(note(
            "no_space",
            Some("card"),
            None,
            format!(
                "There is not enough space on the card: it has {} free and the downloads alone are {}.",
                human_bytes(free.unwrap_or(0)),
                human_bytes(download_bytes)
            ),
            "Nothing was changed.",
            "Make room on the card (remove something you do not use), or leave some things out.",
        ));
    }
    let app_items: Vec<&StageItem> = items
        .iter()
        .filter(|i| i.kind != carefirmware::KIND)
        .collect();
    let updates = app_items.iter().filter(|i| i.action == "update").count();
    let adds = app_items.len() - updates;
    let system_version = items
        .iter()
        .find(|i| i.kind == carefirmware::KIND)
        .map(|i| i.to.clone());
    let system_to_emummc = items
        .iter()
        .any(|i| i.kind == carefirmware::KIND && i.route == carefirmware::ROUTE_EMUMMC);
    let themes_because = if atmosphere_changes {
        "atmosphere"
    } else {
        "system_software"
    };
    let move_count = app_items.iter().filter(|i| !i.moves.is_empty()).count();
    let sentence = Sentence {
        updates,
        adds,
        moves: move_count,
        bytes: download_bytes,
        themes_switched_off: theme_steps.len(),
        system: system_version.clone(),
        themes_because,
        text: sentence_text(
            updates,
            adds,
            move_count,
            system_version.as_deref().map(|v| (v, system_to_emummc)),
            download_bytes,
            theme_steps.len(),
            if atmosphere_changes {
                "Atmosphere"
            } else {
                "the firmware"
            },
            left_out
                .iter()
                .filter(|n| {
                    !matches!(
                        n.code.as_str(),
                        "not_newer"
                            | "nothing_to_do"
                            | "already_current"
                            | "files_identical"
                            | "already_placed"
                    )
                })
                .count(),
        ),
    };

    // The hash and the digest.
    let record_full = cardrecord::read_full_record(ctx.root);
    let item_ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
    let digest = card_digest(ctx.root, &record_full, &item_ids, &theme_steps);
    let step_values: Vec<serde_json::Value> = steps
        .iter()
        .map(|s| serde_json::json!({"id": s.id, "action": s.action, "from": s.from, "to": s.to, "bytes": s.bytes, "origin": s.origin.as_ref().map(|o| (&o.kind, &o.repo, &o.name)), "proof": s.proof, "asset": s.asset, "changes": s.changes.iter().map(|c| (&c.path, c.action)).collect::<Vec<_>>()}))
        .collect();
    let download_values: Vec<serde_json::Value> = items
        .iter()
        .map(|i| {
            serde_json::json!([
                i.id,
                i.main.name,
                i.main.url,
                i.main.proof,
                i.extras
                    .iter()
                    .map(|e| (&e.name, &e.url, &e.proof))
                    .collect::<Vec<_>>()
            ])
        })
        .collect();
    let move_values: Vec<serde_json::Value> = items
        .iter()
        .flat_map(|i| i.moves.iter().map(move |m| (i, m)))
        .map(|(i, m)| serde_json::json!([i.id, m.from, m.to, m.proof, m.old_sha256]))
        .collect();
    let mut hashed = serde_json::json!({
        "kind": "care", "card": identity, "steps": step_values, "downloads": download_values,
        "themes": theme_steps.iter().map(|t| (&t.title_id, &t.tree)).collect::<Vec<_>>(),
        "digest": digest, "allow_unproven": options.allow_unproven,
        "replace_firmware_folder": options.replace_firmware_folder,
    });
    // A layout move is part of what the plan promises: the file it removes, by checksum (left out when there is none, so other plans keep their hash).
    if !move_values.is_empty() {
        hashed["moves"] = serde_json::Value::Array(move_values);
    }
    let plan_hash = hash16(&hashed);
    let executable = !steps.iter().all(|s| s.action == "none")
        && refusals.is_empty()
        && (!items.is_empty() || !theme_steps.is_empty());
    // What is behind but was not planned: a thing the files prove current is not a choice at all; a thing that could not be planned is shown once,
    // as "not updated" with its reason, and is not ticked.
    const QUIET_CODES: [&str; 5] = [
        "not_newer",
        "nothing_to_do",
        "already_current",
        "files_identical",
        "already_placed",
    ];
    choices.retain(|c| {
        items.iter().any(|i| i.id == c.id)
            || !left_out.iter().any(|n| {
                n.item.as_deref() == Some(c.id.as_str()) && QUIET_CODES.contains(&n.code.as_str())
            })
    });
    for choice in choices.iter_mut() {
        if items.iter().any(|i| i.id == choice.id) {
            continue;
        }
        let wanted_but_not_planned = choice.selected;
        if wanted_but_not_planned {
            choice.selected = false;
        }
        if let Some(why) = left_out.iter().find(|n| {
            n.item.as_deref() == Some(choice.id.as_str()) && !QUIET_CODES.contains(&n.code.as_str())
        }) && !choice.left_alone
        {
            choice.applicable = false;
            choice.skipped = Some(why.clone());
        }
    }
    // The start-up files that go in first for the firmware are ticked and locked while it is in the plan.
    for choice in choices.iter_mut() {
        if is_pulled(&choice.id) && items.iter().any(|i| i.id == choice.id) {
            choice.selected = true;
            choice.locked = true;
            choice.required_by = vec![carefirmware::ITEM_ID.to_string()];
            choice.why = Some(format!(
                "It goes in first because the firmware needs a newer {} than the one on this card.",
                choice.name
            ));
        }
    }
    let plan = CarePlan {
        plan_hash: plan_hash.clone(),
        card: format!("card:{label}"),
        executable,
        sentence,
        moves: steps.iter().flat_map(|s| s.moves.iter().cloned()).collect(),
        steps,
        choices,
        downloads,
        themes: theme_steps.iter().map(|t| PlanTheme { title_id: t.title_id.clone(), name: t.name.clone() }).collect(),
        space: PlanSpace {
            needed_bytes: needed,
            free_bytes: free,
            over_by_bytes: free.map_or(0, |f| needed.saturating_sub(f)),
            fits,
            estimate: items
                .iter()
                .any(|i| i.kind != carefirmware::KIND && !sizes_of.contains_key(&i.id)),
        },
        left_out,
        kept,
        refusals,
        warnings,
        firmware: firmware_plan,
        games: GamesLine {
            separate: true,
            note: "Game updates and extra content are handled by your game library and the waiting list, not by this plan.".to_string(),
        },
        undo: UndoNote {
            kept_on: "this computer",
            until: "the console uses the card",
        },
        card_identity: identity.clone(),
        online: ctx.online.clone(),
        looked_at: ctx.now.to_string(),
    };
    let saved = SavedPlan {
        version: PLAN_VERSION,
        plan_hash,
        card: identity,
        items,
        themes: theme_steps,
        steps: plan
            .steps
            .iter()
            .map(|s| serde_json::to_value(s).unwrap_or_default())
            .collect(),
        allow_unproven: options.allow_unproven,
        digest,
        created_at: ctx.now.to_string(),
    };
    Ok((plan, saved))
}

// ---------------------------------------------------------------------------------------------
// The build

/// Why a build did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildFailure {
    Refused { code: &'static str, message: String },
    Stage(StageError),
}

/// Stages the saved plan's files (downloads proven, unpacked, listed with their final hashes). Writes only on this computer.
/// Takes the writable card so a card that may not be written is refused before anything is fetched.
pub fn build_plan(
    wc: &WritableCard,
    saved: &SavedPlan,
    dirs: &CareDirs,
    sources: &dyn Sources,
    now: &str,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(carestage::Event),
) -> Result<(StageManifest, BuildReport), BuildFailure> {
    if saved.card != wc.identity {
        return Err(BuildFailure::Refused {
            code: "different_card",
            message: format!(
                "This plan was made for {}, and this card is not that one.",
                saved.card.label
            ),
        });
    }
    if let Some(run) = carewrite::unfinished_runs(wc.root()).first() {
        return Err(BuildFailure::Refused {
            code: "unfinished_run",
            message: format!(
                "An earlier update of this card (run {}) was stopped before it finished.",
                run.run
            ),
        });
    }
    let record = cardrecord::read_full_record(wc.root());
    let ids: Vec<String> = saved.items.iter().map(|i| i.id.clone()).collect();
    if card_digest(wc.root(), &record, &ids, &saved.themes) != saved.digest {
        return Err(BuildFailure::Refused {
            code: "card_changed",
            message:
                "The card changed after the plan was made (a file the plan relied on is different)."
                    .to_string(),
        });
    }
    let tool = format!("switch-sd-mgr {}", env!("CARGO_PKG_VERSION"));
    carestage::build_stage(
        &BuildInput {
            plan_hash: &saved.plan_hash,
            card: &saved.card,
            card_root: wc.root(),
            free_bytes: wc.free_bytes(),
            items: &saved.items,
            themes: &saved.themes,
            steps: saved.steps.clone(),
            allow_unproven: saved.allow_unproven,
            tool: &tool,
            now,
            cancel,
        },
        sources,
        dirs,
        progress,
    )
    .map_err(BuildFailure::Stage)
}

/// A small report line per item for the result of a build (re-exported for the API).
pub type BuiltItem = ItemReport;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::cards::{Card, CardPartition};
    use crate::core::care::{AppsRead, DeepRead};
    use crate::core::careonline::{AtmosphereLatest, HekateLatest, Latest};
    use crate::core::carestage::ReleaseInfo;
    use crate::core::carestage::testkit::*;
    use crate::core::downloader::Asset;
    use crate::core::firmware::FirmwareRelease;
    use crate::core::fwverdict::Hos;
    use crate::core::labfake;
    use std::fs;
    use std::path::PathBuf;

    fn package3(release: u32, supports: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x40];
        bytes[0..4].copy_from_slice(b"PK31");
        bytes[0x34..0x38].copy_from_slice(&supports.to_le_bytes());
        bytes[0x38..0x3c].copy_from_slice(&release.to_le_bytes());
        bytes
    }

    fn hekate_payload(major: u8, minor: u8, fix: u8) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[0x118..0x11c].copy_from_slice(b"ICTC");
        bytes[0x11c] = b'0' + major;
        bytes[0x11d] = b'0' + minor;
        bytes[0x11e] = b'0' + fix;
        bytes
    }

    /// A fake card folder shaped like a Switch card: Atmosphere 1.12.1, Hekate 6.5.4, one theme.
    /// Every file and folder under a root with its size: what a card holds, for "nothing was written".
    fn snapshot(root: &Path) -> Vec<(String, u64)> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, u64)>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                let rel = path.strip_prefix(root).unwrap().display().to_string();
                if path.is_dir() {
                    out.push((format!("{rel}/"), 0));
                    walk(&path, root, out);
                } else {
                    out.push((rel, entry.metadata().map(|m| m.len()).unwrap_or(0)));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    fn fake_card(base: &Path) -> PathBuf {
        let root = base.join("card");
        put(
            &root,
            "atmosphere/package3",
            &package3(0x010c0100, 0x17000000),
        );
        put(&root, "bootloader/update.bin", &hekate_payload(6, 5, 4));
        put(&root, "bootloader/sys/nyx.bin", b"nyx");
        put(&root, "hbmenu.nro", b"hbmenu");
        put(&root, "Nintendo/Contents/registered/x", b"console data");
        put(
            &root,
            "atmosphere/contents/0100000000001000/romfs/theme.bin",
            b"theme",
        );
        root
    }

    fn card_of(root: &Path, label: &str, main: bool) -> Card {
        Card {
            device: "/dev/sdz".into(),
            size_bytes: 58_000_000_000,
            model: Some("Reader".into()),
            role: if main { "main_card" } else { "test_card" },
            partitions: vec![CardPartition {
                device: "/dev/sdz1".into(),
                label: Some(label.into()),
                fstype: Some("vfat".into()),
                size_bytes: 58_000_000_000,
                mounted_at: vec![root.display().to_string()],
                emummc_partition: false,
                total_bytes: Some(58_000_000_000),
                free_bytes: Some(40_000_000_000),
            }],
            total_bytes: Some(58_000_000_000),
            free_bytes: Some(40_000_000_000),
        }
    }

    fn latest(ams: (u32, u32, u32), hekate: (u32, u32, u32)) -> Latest {
        let mut latest = Latest {
            official: None,
            atmosphere: Some(AtmosphereLatest {
                release: Hos(ams.0, ams.1, ams.2),
                published: None,
                supports_up_to: Hos(23, 5, 0),
                read_from: "test".into(),
                headers_disagree: false,
            }),
            hekate: Some(HekateLatest {
                release: Hos(hekate.0, hekate.1, hekate.2),
                published: None,
                nyx: None,
                supports_up_to: Some(Hos(23, 5, 0)),
                read_from: "test",
            }),
            hekate_releases: Vec::new(),
            catalog: None,
            firmware_repo: String::new(),
            online: crate::core::careonline::OnlineState {
                state: "checked",
                checked_at: None,
                age_seconds: Some(1),
                requests: 0,
                failed: 0,
                notes: vec![],
                message: String::new(),
                limited_until: None,
                limited_host: None,
            },
            catalogue: None,
            catalogue_from: None,
            app_releases: Default::default(),
        };
        latest
            .hekate_releases
            .push((Hos(hekate.0, hekate.1, hekate.2), Some(Hos(23, 5, 0))));
        latest
    }

    fn status_of(card: &Card, latest: &Latest) -> CardStatus {
        crate::core::care::card_status_with_apps(
            card,
            "2026-11-28T10:00:00Z",
            latest,
            &DeepRead::default(),
            &AppsRead::none(),
        )
    }

    fn sources_with_releases(ams_zip: &[u8], hekate_zip: &[u8]) -> FakeSources {
        let sources = FakeSources::default();
        let asset = |name: &str, bytes: &[u8]| Asset {
            name: name.to_string(),
            browser_download_url: format!("https://github.com/x/{name}"),
            sha256: Some(sha256_hex(bytes)),
            size: Some(bytes.len() as u64),
        };
        sources.releases.borrow_mut().insert(
            "atmosphere-nx/atmosphere".into(),
            ReleaseInfo {
                tag: "1.12.2".into(),
                published: None,
                repo: "Atmosphere-NX/Atmosphere".into(),
                assets: vec![
                    asset("atmosphere-1.12.2.zip", ams_zip),
                    asset("fusee.bin", b"fusee"),
                ],
                from_cache: false,
            },
        );
        sources.releases.borrow_mut().insert(
            "ctcaer/hekate".into(),
            ReleaseInfo {
                tag: "6.5.5".into(),
                published: None,
                repo: "CTCaer/hekate".into(),
                assets: vec![asset("hekate_ctcaer_6.5.5_Nyx_1.9.5.zip", hekate_zip)],
                from_cache: false,
            },
        );
        for (name, bytes) in [
            ("atmosphere-1.12.2.zip", ams_zip.to_vec()),
            ("fusee.bin", b"fusee".to_vec()),
            ("hekate_ctcaer_6.5.5_Nyx_1.9.5.zip", hekate_zip.to_vec()),
        ] {
            sources
                .files
                .borrow_mut()
                .insert(format!("https://github.com/x/{name}"), bytes);
        }
        sources
    }

    fn ams_zip() -> Vec<u8> {
        zip_of(&[
            ("atmosphere/package3", &package3(0x010c0200, 0x17050000)),
            ("atmosphere/stratosphere.romfs", b"romfs"),
            ("hbmenu.nro", b"hbmenu 2"),
        ])
    }

    fn hekate_zip() -> Vec<u8> {
        let new = hekate_payload(6, 5, 5);
        zip_of(&[
            ("hekate_ctcaer_6.5.5.bin", &new),
            ("bootloader/update.bin", &new),
            ("bootloader/sys/nyx.bin", b"nyx 2"),
        ])
    }

    fn plan_for(
        root: &Path,
        card: &Card,
        sources: &FakeSources,
        options: &PlanOptions,
    ) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
        let latest = latest((1, 12, 2), (6, 5, 5));
        let status = status_of(card, &latest);
        let dirs = dirs_in(root.parent().unwrap());
        make_plan(
            &PlanContext {
                status: &status,
                firmware: None,
                starters: &[],
                source_defs: &[],
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-11-28T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            options,
        )
    }

    #[test]
    fn the_plan_updates_what_is_behind_names_the_themes_in_advance_and_is_deterministic() {
        let base = temp("plan-ok");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let (plan, saved) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        assert!(plan.executable, "{:?}", plan.refusals);
        assert_eq!(plan.sentence.updates, 2);
        assert_eq!(plan.sentence.themes_switched_off, 1);
        assert!(
            plan.sentence
                .text
                .contains("switches off 1 Home Menu theme")
        );
        assert_eq!(plan.steps[0].id, "themes", "themes are switched off first");
        assert_eq!(plan.steps[1].id, "atmosphere");
        assert_eq!(plan.steps[2].id, "hekate");
        assert_eq!(plan.steps[1].from.as_deref(), Some("1.12.1"));
        assert_eq!(plan.steps[1].to.as_deref(), Some("1.12.2"));
        assert_eq!(plan.steps[1].proof, Some("sha256"));
        assert_eq!(
            plan.downloads
                .iter()
                .filter(|d| d.host == "github.com")
                .count(),
            3
        );
        assert_eq!(plan.plan_hash.len(), 16);
        let (again, _) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        assert_eq!(
            plan.plan_hash, again.plan_hash,
            "the same card and answers give the same hash"
        );
        // A different choice or a changed file on the card gives a different hash.
        let only = PlanOptions {
            items: Some(vec!["hekate".into()]),
            ..Default::default()
        };
        let (one, _) = plan_for(&root, &card, &sources, &only).unwrap();
        assert_ne!(plan.plan_hash, one.plan_hash);
        assert_eq!(
            one.sentence.themes_switched_off, 0,
            "Hekate alone does not change the firmware support"
        );
        put(&root, "bootloader/update.bin", &hekate_payload(6, 5, 3));
        let (changed, _) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        assert_ne!(plan.plan_hash, changed.plan_hash);
        // Saved and loaded again.
        let dirs = dirs_in(&base);
        saved.save(&dirs).unwrap();
        assert_eq!(SavedPlan::load(&dirs, &plan.plan_hash).unwrap(), saved);
        assert!(SavedPlan::load(&dirs, "../../etc/passwd").is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_main_card_a_non_switch_card_and_an_unfinished_run_are_refused() {
        let _lock = crate::core::guard::lock_on_for_test();
        let base = temp("plan-refuse");
        let root = fake_card(&base);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let main = card_of(&root, "SWITCH SD", true);
        assert_eq!(
            plan_for(&root, &main, &sources, &PlanOptions::default())
                .unwrap_err()
                .code,
            "main_card"
        );
        // A card that holds somebody's own files is not a Switch card and is not blank: it is left alone.
        let data_root = base.join("data");
        put(&data_root, "Photos/holiday.jpg", b"not a game");
        let data = card_of(&data_root, "PHOTOS", false);
        assert_eq!(
            plan_for(&data_root, &data, &sources, &PlanOptions::default())
                .unwrap_err()
                .code,
            "not_a_switch_card"
        );
        let card = card_of(&root, "SWITCHTEST", false);
        put(&root, "switch/switch-sd-mgr/journal/20260101-000000-abcd1234.jsonl", b"{\"t\":\"start\",\"run\":\"20260101-000000-abcd1234\",\"plan_hash\":\"abcd1234abcd1234\"}\n");
        assert_eq!(
            plan_for(&root, &card, &sources, &PlanOptions::default())
                .unwrap_err()
                .code,
            "unfinished_run"
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_blank_card_is_set_up_with_the_start_up_files_and_nothing_is_written_by_planning() {
        let _lock = crate::core::guard::lock_on_for_test();
        let base = temp("plan-set-up");
        let blank_root = base.join("blank");
        fs::create_dir_all(blank_root.join("System Volume Information")).unwrap();
        let blank = card_of(&blank_root, "EMPTY", false);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let before = snapshot(&blank_root);
        let (plan, _) = plan_for(&blank_root, &blank, &sources, &PlanOptions::default()).unwrap();
        assert!(plan.executable, "{:?}", plan.refusals);
        let ids: Vec<&str> = plan.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            ["atmosphere", "hekate"],
            "a blank card gets both start-up files and no theme clean-up"
        );
        for step in &plan.steps {
            assert_eq!(step.action, "install", "{}", step.id);
            assert_eq!(step.from, None, "{}", step.id);
            assert_eq!(step.proof, Some("sha256"), "{}", step.id);
        }
        assert!(
            plan.choices.iter().all(|c| c.selected),
            "everything is ticked, and the review lets the person untick"
        );
        assert_eq!(
            snapshot(&blank_root),
            before,
            "planning writes nothing to the card"
        );
        // Choosing only one thing plans only that thing.
        let only = PlanOptions {
            items: Some(vec!["hekate".to_string()]),
            ..PlanOptions::default()
        };
        let (plan, _) = plan_for(&blank_root, &blank, &sources, &only).unwrap();
        assert_eq!(
            plan.steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["hekate"]
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_download_with_no_checksum_is_left_out_unless_the_person_accepts_it() {
        let base = temp("plan-unproven");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        for info in sources.releases.borrow_mut().values_mut() {
            for asset in &mut info.assets {
                asset.sha256 = None;
            }
        }
        let (plan, _) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        assert!(!plan.executable);
        assert_eq!(
            plan.left_out
                .iter()
                .filter(|n| n.code == "unproven")
                .count(),
            2
        );
        assert!(plan.left_out[0].still_safe.len() > 5 && plan.left_out[0].what_to_do.len() > 5);
        let accept = PlanOptions {
            allow_unproven: true,
            ..Default::default()
        };
        let (plan, _) = plan_for(&root, &card, &sources, &accept).unwrap();
        assert!(plan.executable);
        assert_eq!(
            plan.steps
                .iter()
                .find(|s| s.id == "atmosphere")
                .unwrap()
                .proof,
            Some("none")
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_build_checks_the_card_has_not_changed_and_stages_the_exact_files() {
        let _lock = crate::core::guard::lock_on_for_test();
        let base = temp("plan-build");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let (plan, saved) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        let dirs = dirs_in(&base);
        let handle = carewrite::CardHandle {
            identity: saved.card.clone(),
            mount: root.clone(),
            is_main: false,
            kind: "switch_card".into(),
            free_bytes: Some(40_000_000_000),
        };
        let wc = WritableCard::open(&handle).unwrap();
        // The card changes after the plan: the build refuses.
        put(
            &root,
            "atmosphere/package3",
            &package3(0x010c0101, 0x17000000),
        );
        assert!(matches!(
            build_plan(
                &wc,
                &saved,
                &dirs,
                &sources,
                "2026-11-28T10:00:00Z",
                &|| false,
                &mut |_| {}
            ),
            Err(BuildFailure::Refused {
                code: "card_changed",
                ..
            })
        ));
        put(
            &root,
            "atmosphere/package3",
            &package3(0x010c0100, 0x17000000),
        );
        let (manifest, report) = build_plan(
            &wc,
            &saved,
            &dirs,
            &sources,
            "2026-11-28T10:00:00Z",
            &|| false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(manifest.plan_hash, plan.plan_hash);
        assert!(manifest.ops.iter().any(|o| matches!(o, carewrite::Op::Quarantine { title_id, .. } if title_id == "0100000000001000")));
        assert!(manifest.ops.iter().any(
            |o| matches!(o, carewrite::Op::Put { path, .. } if path == "atmosphere/package3")
        ));
        assert!(manifest.ops.iter().any(|o| matches!(o, carewrite::Op::Put { path, .. } if path == "bootloader/payloads/fusee.bin")));
        assert_eq!(report.themes, 1);
        // The main card never gets as far as a build.
        let main_handle = carewrite::CardHandle {
            is_main: true,
            ..handle
        };
        assert_eq!(
            WritableCard::open(&main_handle).unwrap_err().code,
            "main_card"
        );
        let _ = fs::remove_dir_all(base);
    }

    // ---- Hekate as one set (SWITCH2, 2026-12-02) ----

    /// A Nyx file with its version stamp (`major minor hotfix release` as ASCII at 0x9C).
    fn nyx_file(stamp: &[u8; 4], tail: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[0x9c..0xa0].copy_from_slice(stamp);
        bytes.extend_from_slice(tail);
        bytes
    }

    /// The release zip of Hekate 6.5.5 with Nyx 1.9.5 as it is laid out upstream: the payload in the main folder and a `bootloader/` folder
    /// (`update.bin`, `sys/*`, the two icons in `res/`). It has no `hekate_ipl.ini`, no `nyx.ini` and no `ini/` folder.
    fn real_shaped_hekate_zip() -> Vec<u8> {
        let payload = hekate_payload(6, 5, 5);
        zip_of(&[
            ("hekate_ctcaer_6.5.5.bin", &payload),
            ("bootloader/update.bin", &payload),
            ("bootloader/sys/nyx.bin", &nyx_file(b"1950", b"nyx 1.9.5")),
            ("bootloader/sys/libsys_lp0.bso", b"lp0 6.5.5"),
            ("bootloader/sys/libsys_minerva.bso", b"minerva 6.5.5"),
            ("bootloader/sys/res.pak", b"res.pak 6.5.5"),
            ("bootloader/sys/emummc.kipm", b"emummc 6.5.5"),
            ("bootloader/sys/thk.bin", b"thk"),
            ("bootloader/res/icon_switch.bmp", b"release icon"),
        ])
    }

    /// SWITCH2 as read on 2026-12-02: Hekate's own copies (`bootloader/update.bin` and `atmosphere/reboot_payload.bin`) say 6.5.5 (Hekate saved
    /// itself there; the bytes are not the release's), the `bootloader/` folder and the main folder's payload are the 6.3.1 release, the person's
    /// menu settings, picture and a payload of their own are in place.
    fn switch2_hekate_card(base: &Path) -> PathBuf {
        let root = base.join("card");
        put(
            &root,
            "atmosphere/package3",
            &package3(0x010c0200, 0x17050000),
        );
        let mut saved = hekate_payload(6, 5, 5);
        saved.extend_from_slice(b"the image Hekate saved when it started over RCM");
        put(&root, "bootloader/update.bin", &saved);
        put(&root, "atmosphere/reboot_payload.bin", &saved);
        put(&root, "hekate_ctcaer_6.3.1.bin", &hekate_payload(6, 3, 1));
        put(
            &root,
            "bootloader/sys/nyx.bin",
            &nyx_file(b"1700", b"nyx 1.7.0"),
        );
        put(&root, "bootloader/sys/libsys_lp0.bso", b"lp0 6.3.1");
        put(&root, "bootloader/sys/libsys_minerva.bso", b"minerva 6.3.1");
        put(&root, "bootloader/sys/res.pak", b"res.pak 6.3.1");
        put(&root, "bootloader/sys/emummc.kipm", b"emummc 6.3.1");
        put(&root, "bootloader/sys/thk.bin", b"thk");
        put(&root, "bootloader/res/icon_switch.bmp", b"my own icon");
        put(
            &root,
            "bootloader/hekate_ipl.ini",
            b"[config]\nautoboot=1\n[CFW]\nemummc_force_disable=0\n",
        );
        put(&root, "bootloader/nyx.ini", b"[config]\nthemecolor=300\n");
        put(&root, "bootloader/payloads/Lockpick_RCM.bin", b"my payload");
        put(&root, "hbmenu.nro", b"hbmenu");
        root
    }

    fn latest_with_nyx() -> Latest {
        let mut l = latest((1, 12, 2), (6, 5, 5));
        l.hekate.as_mut().unwrap().nyx = Some(Hos(1, 9, 5));
        l
    }

    fn plan_with(
        root: &Path,
        card: &Card,
        sources: &FakeSources,
        latest: &Latest,
        options: &PlanOptions,
    ) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
        let status = status_of(card, latest);
        let dirs = dirs_in(root.parent().unwrap());
        make_plan(
            &PlanContext {
                status: &status,
                firmware: None,
                starters: &[],
                source_defs: &[],
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-11-28T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            options,
        )
    }

    #[test]
    fn the_mixed_hekate_set_of_switch2_is_planned_as_one_consistent_replacement_that_keeps_the_persons_own_files()
     {
        let base = temp("plan-hekate-set");
        let root = switch2_hekate_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let l = latest_with_nyx();
        let status = status_of(&card, &l);
        // The truth first: the payload Hekate starts from is current, the set is not.
        assert_eq!(status.start_up.atmosphere.status, "current");
        assert_eq!(status.start_up.hekate.status, "behind");
        assert_eq!(status.start_up.hekate.installed, Some(Hos(6, 3, 1)));
        let zip = real_shaped_hekate_zip();
        let sources = sources_with_releases(&ams_zip(), &zip);
        let (plan, saved) = plan_with(&root, &card, &sources, &l, &PlanOptions::default()).unwrap();
        assert!(plan.executable, "{:?}", plan.refusals);
        assert_eq!(
            plan.steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["hekate"],
            "the behind Hekate is the whole plan; a current Atmosphere is not touched"
        );
        assert_eq!(plan.steps[0].from.as_deref(), Some("6.3.1"));
        let dirs = dirs_in(&base);
        let handle = carewrite::CardHandle {
            identity: saved.card.clone(),
            mount: root.clone(),
            is_main: false,
            kind: "switch_card".into(),
            free_bytes: Some(40_000_000_000),
        };
        let wc = WritableCard::open(&handle).unwrap();
        let (manifest, report) = build_plan(
            &wc,
            &saved,
            &dirs,
            &sources,
            "2026-11-28T10:00:00Z",
            &|| false,
            &mut |_| {},
        )
        .unwrap();
        let mut puts: Vec<String> = manifest
            .ops
            .iter()
            .filter_map(|o| match o {
                carewrite::Op::Put { path, .. }
                    if path != "switch/switch-sd-mgr/installed.json" =>
                {
                    Some(path.clone())
                }
                _ => None,
            })
            .collect();
        puts.sort();
        assert_eq!(
            puts,
            vec![
                "atmosphere/reboot_payload.bin",
                "bootloader/sys/emummc.kipm",
                "bootloader/sys/libsys_lp0.bso",
                "bootloader/sys/libsys_minerva.bso",
                "bootloader/sys/nyx.bin",
                "bootloader/sys/res.pak",
                "bootloader/update.bin",
                "hekate_ctcaer_6.5.5.bin",
            ],
            "the payload copies Hekate and Atmosphere use and the changed files of bootloader/; thk.bin is already the release's"
        );
        let removes: Vec<String> = manifest
            .ops
            .iter()
            .filter_map(|o| match o {
                carewrite::Op::Remove { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            removes,
            vec!["hekate_ctcaer_6.3.1.bin"],
            "the stale root copy is tidied through the same plan (and saved first)"
        );
        // The person's own files are never in the plan: their menu settings, Nyx settings, picture, own payload.
        for mine in [
            "bootloader/hekate_ipl.ini",
            "bootloader/nyx.ini",
            "bootloader/res/icon_switch.bmp",
            "bootloader/payloads/Lockpick_RCM.bin",
        ] {
            assert!(
                !manifest.ops.iter().any(|o| match o {
                    carewrite::Op::Put { path, .. } | carewrite::Op::Remove { path, .. } =>
                        path == mine,
                    _ => false,
                }),
                "{mine} must be left alone"
            );
        }
        // The restart copy gets exactly the release's payload.
        let payload_sha = sha256_hex(&hekate_payload(6, 5, 5));
        assert!(manifest.ops.iter().any(|o| matches!(o, carewrite::Op::Put { path, new, .. } if path == "atmosphere/reboot_payload.bin" && new.sha256 == payload_sha)));
        assert_eq!(report.items.len(), 1);
        // After the apply (the same bytes put on the card by hand here) every copy agrees and the row is current, by the files too.
        let mut cache = carecontent::PackageCache::default();
        let files: Vec<carecontent::ManifestFile> = [
            ("hekate_ctcaer_6.5.5.bin", hekate_payload(6, 5, 5)),
            ("bootloader/update.bin", hekate_payload(6, 5, 5)),
            ("bootloader/sys/nyx.bin", nyx_file(b"1950", b"nyx 1.9.5")),
            ("bootloader/sys/libsys_lp0.bso", b"lp0 6.5.5".to_vec()),
            (
                "bootloader/sys/libsys_minerva.bso",
                b"minerva 6.5.5".to_vec(),
            ),
            ("bootloader/sys/res.pak", b"res.pak 6.5.5".to_vec()),
            ("bootloader/sys/emummc.kipm", b"emummc 6.5.5".to_vec()),
            ("bootloader/sys/thk.bin", b"thk".to_vec()),
        ]
        .iter()
        .map(|(path, bytes)| carecontent::ManifestFile {
            path: (*path).to_string(),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
            mode: "U".to_string(),
        })
        .collect();
        cache.put("hekate", "6.5.5", files.clone(), vec![]);
        let with_proof = |status_card: &Card| {
            crate::core::care::card_status_with_apps(
                status_card,
                "now",
                &l,
                &DeepRead::default(),
                &AppsRead {
                    starters: &[],
                    nros: Default::default(),
                    packages: Some(&cache),
                },
            )
        };
        // Before: by the release's own file list the old support files are named too.
        let before = with_proof(&card);
        let set = before.start_up.hekate.set.as_ref().unwrap();
        assert_eq!(set.proof, "files");
        assert!(
            set.old
                .iter()
                .any(|o| o.path == "bootloader/sys/libsys_lp0.bso" && o.how == "files")
        );
        for (path, bytes) in [
            ("hekate_ctcaer_6.5.5.bin", hekate_payload(6, 5, 5)),
            ("bootloader/update.bin", hekate_payload(6, 5, 5)),
            ("atmosphere/reboot_payload.bin", hekate_payload(6, 5, 5)),
            ("bootloader/sys/nyx.bin", nyx_file(b"1950", b"nyx 1.9.5")),
            ("bootloader/sys/libsys_lp0.bso", b"lp0 6.5.5".to_vec()),
            (
                "bootloader/sys/libsys_minerva.bso",
                b"minerva 6.5.5".to_vec(),
            ),
            ("bootloader/sys/res.pak", b"res.pak 6.5.5".to_vec()),
            ("bootloader/sys/emummc.kipm", b"emummc 6.5.5".to_vec()),
        ] {
            put(&root, path, &bytes);
        }
        fs::remove_file(root.join("hekate_ctcaer_6.3.1.bin")).unwrap();
        let after = with_proof(&card);
        assert_eq!(
            after.start_up.hekate.status, "current",
            "{:?}",
            after.start_up.hekate.set
        );
        assert_eq!(after.start_up.hekate.set.as_ref().unwrap().proof, "files");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn atmospheres_own_update_leaves_a_hekate_restart_copy_alone_and_a_plan_with_no_hekate_copy_there_adds_none()
     {
        let base = temp("plan-restart-copy");
        let root = switch2_hekate_card(&base);
        // Atmosphere is behind; Hekate is left out of the plan.
        put(
            &root,
            "atmosphere/package3",
            &package3(0x010c0100, 0x17000000),
        );
        let card = card_of(&root, "SWITCHTEST", false);
        let ams = zip_of(&[
            ("atmosphere/package3", &package3(0x010c0200, 0x17050000)),
            (
                "atmosphere/reboot_payload.bin",
                b"atmospheres own restart payload",
            ),
            ("hbmenu.nro", b"hbmenu 2"),
        ]);
        let zip = real_shaped_hekate_zip();
        let sources = sources_with_releases(&ams, &zip);
        let l = latest_with_nyx();
        let only_ams = PlanOptions {
            items: Some(vec!["atmosphere".into()]),
            ..Default::default()
        };
        let (_, saved) = plan_with(&root, &card, &sources, &l, &only_ams).unwrap();
        let dirs = dirs_in(&base);
        let handle = carewrite::CardHandle {
            identity: saved.card.clone(),
            mount: root.clone(),
            is_main: false,
            kind: "switch_card".into(),
            free_bytes: Some(40_000_000_000),
        };
        let wc = WritableCard::open(&handle).unwrap();
        let (manifest, _) = build_plan(
            &wc,
            &saved,
            &dirs,
            &sources,
            "2026-11-28T10:00:00Z",
            &|| false,
            &mut |_| {},
        )
        .unwrap();
        assert!(
            !manifest.ops.iter().any(|o| matches!(o, carewrite::Op::Put { path, .. } if path == "atmosphere/reboot_payload.bin")),
            "the person restarts into Hekate from Atmosphere: Atmosphere's update does not replace it"
        );
        // A card whose restart payload is not Hekate's keeps the old rule: Hekate's update does not put Hekate there.
        put(
            &root,
            "atmosphere/reboot_payload.bin",
            b"another payload the person chose",
        );
        let only_hekate = PlanOptions {
            items: Some(vec!["hekate".into()]),
            ..Default::default()
        };
        let (_, saved) = plan_with(&root, &card, &sources, &l, &only_hekate).unwrap();
        let (manifest, _) = build_plan(
            &wc,
            &saved,
            &dirs,
            &sources,
            "2026-11-28T10:00:00Z",
            &|| false,
            &mut |_| {},
        )
        .unwrap();
        assert!(!manifest.ops.iter().any(|o| matches!(o, carewrite::Op::Put { path, .. } if path == "atmosphere/reboot_payload.bin")));
        let _ = fs::remove_dir_all(base);
    }

    // ---- content proof: the plan lists only what will really change ----

    fn fake_app(
        id: &str,
        name: &str,
        state: &'static str,
        have: &str,
        newest: &str,
    ) -> crate::core::careapps::AppItem {
        use crate::core::careapps::*;
        AppItem {
            id: id.to_string(),
            name: name.to_string(),
            summary: None,
            category: None,
            author: None,
            license: None,
            project_url: None,
            kind: "overlay",
            status: state,
            installed: Some(InstalledApp {
                version: Some(have.to_string()),
                read_from: "nro",
                path: Some("switch/.overlays/x.ovl".to_string()),
            }),
            latest: Some(LatestApp {
                version: newest.to_string(),
                from: "github",
                updated: None,
            }),
            origins: Vec::new(),
            tracked_by: None,
            recommended: true,
            left_alone: false,
            icon: AppIcon {
                kind: "monogram",
                path: None,
                name: None,
                letter: "X".to_string(),
            },
            reason: AppReason {
                code: "update_ready",
                message: String::new(),
            },
        }
    }

    fn source_of(id: &str, repo: &str) -> crate::core::downloader::Source {
        serde_json::from_value(serde_json::json!({"id": id, "name": id, "source": {"type": "github_release", "repo": repo}})).unwrap()
    }

    fn app_plan_saved(
        root: &Path,
        card: &Card,
        sources: &FakeSources,
        apps: Vec<crate::core::careapps::AppItem>,
        ids: &[&str],
    ) -> (CarePlan, SavedPlan) {
        let latest = latest((1, 12, 2), (6, 5, 5));
        let mut status = status_of(card, &latest);
        status.apps.items = apps;
        let defs = vec![
            source_of("padmacro", "o/padmacro"),
            source_of("ezremote", "o/ezremote"),
        ];
        let dirs = dirs_in(root.parent().unwrap());
        let (plan, saved) = make_plan(
            &PlanContext {
                status: &status,
                firmware: None,
                starters: &[],
                source_defs: &defs,
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-11-28T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            &PlanOptions {
                items: Some(ids.iter().map(|s| s.to_string()).collect()),
                ..Default::default()
            },
        )
        .unwrap();
        (plan, saved)
    }

    fn app_plan(
        root: &Path,
        card: &Card,
        sources: &FakeSources,
        apps: Vec<crate::core::careapps::AppItem>,
        ids: &[&str],
    ) -> CarePlan {
        app_plan_saved(root, card, sources, apps, ids).0
    }

    fn release_of(sources: &FakeSources, repo: &str, tag: &str, name: &str, zip: &[u8]) {
        sources.releases.borrow_mut().insert(
            repo.to_string(),
            ReleaseInfo {
                tag: tag.into(),
                published: None,
                repo: repo.into(),
                assets: vec![Asset {
                    name: name.into(),
                    browser_download_url: format!("https://github.com/x/{name}"),
                    sha256: Some(sha256_hex(zip)),
                    size: Some(zip.len() as u64),
                }],
                from_cache: false,
            },
        );
        sources
            .files
            .borrow_mut()
            .insert(format!("https://github.com/x/{name}"), zip.to_vec());
    }

    #[test]
    fn an_app_whose_files_are_identical_is_already_current_and_the_plan_says_nothing_changes() {
        let base = temp("plan-identical");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        // pad-macro on the real card: the label inside the file says 2.0.0, the package is 2.0.1, the program files are byte for byte the same.
        put(&root, "switch/.overlays/pad-macro.ovl", b"overlay");
        put(
            &root,
            "atmosphere/contents/0100000000C0FFEE/exefs.nsp",
            b"module",
        );
        put(
            &root,
            "config/pad-macro/config.ini",
            b"the persons settings",
        );
        let zip = zip_of(&[
            ("switch/.overlays/pad-macro.ovl", b"overlay"),
            ("atmosphere/contents/0100000000C0FFEE/exefs.nsp", b"module"),
            ("config/pad-macro/config.ini", b"package settings"),
        ]);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "2.0.1", "padmacro.zip", &zip);
        let apps = vec![fake_app(
            "padmacro",
            "pad-macro",
            "behind",
            "2.0.0",
            "2.0.1",
        )];
        let plan = app_plan(&root, &card, &sources, apps, &["padmacro"]);
        assert!(!plan.executable);
        assert!(plan.steps.is_empty(), "{:?}", plan.steps);
        assert_eq!((plan.sentence.updates, plan.sentence.adds), (0, 0));
        assert_eq!(
            plan.sentence.text,
            "Nothing to change: everything checks out."
        );
        assert!(
            plan.left_out
                .iter()
                .any(|n| n.code == "files_identical" && n.item.as_deref() == Some("padmacro"))
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_package_whose_files_really_differ_is_listed_with_its_exact_net_changes_and_keeps_the_persons_settings()
     {
        let base = temp("plan-differs");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        put(&root, "switch/.overlays/pad-macro.ovl", b"overlay old");
        put(
            &root,
            "config/pad-macro/config.ini",
            b"the persons settings",
        );
        let zip = zip_of(&[
            ("switch/.overlays/pad-macro.ovl", b"overlay new"),
            ("config/pad-macro/config.ini", b"package settings"),
            ("switch/.overlays/lang/pad-macro/en.properties", b"words"),
        ]);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "2.0.1", "padmacro.zip", &zip);
        let apps = vec![fake_app(
            "padmacro",
            "pad-macro",
            "behind",
            "2.0.0",
            "2.0.1",
        )];
        let plan = app_plan(&root, &card, &sources, apps, &["padmacro"]);
        assert!(plan.executable);
        let step = plan.steps.iter().find(|s| s.id == "padmacro").unwrap();
        let changes: Vec<(&str, &str)> = step
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.action))
            .collect();
        // An update never re-creates a file the card lacks (a sample or optional file): nothing says the package newly introduced it.
        assert_eq!(changes, vec![("switch/.overlays/pad-macro.ovl", "replace")]);
        assert_eq!(step.changes_total, 1);
        assert_eq!(plan.sentence.updates, 1);
        let _ = fs::remove_dir_all(base);
    }

    /// A bulk plan: nothing named, so every default choice is made.
    fn bulk_plan(
        root: &Path,
        card: &Card,
        sources: &FakeSources,
        apps: Vec<crate::core::careapps::AppItem>,
    ) -> CarePlan {
        let latest = latest((1, 12, 2), (6, 5, 5));
        let mut status = status_of(card, &latest);
        status.apps.items = apps;
        let defs = vec![source_of("ezremote", "o/ezremote")];
        let dirs = dirs_in(root.parent().unwrap());
        make_plan(
            &PlanContext {
                status: &status,
                firmware: None,
                starters: &[],
                source_defs: &defs,
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-11-28T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            &PlanOptions::default(),
        )
        .unwrap()
        .0
    }

    #[test]
    fn an_order_that_cannot_be_proven_is_the_persons_choice_unticked_in_a_bulk_update_and_put_on_the_card_when_asked_for_by_name()
     {
        let base = temp("plan-unordered");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let zip = zip_of(&[
            ("switch/ezremote-client.nro", b"program 2"),
            (
                "atmosphere/contents/0100000000C0FFEE/exefs.nsp",
                b"module 2",
            ),
            ("config/ezremote/config.ini", b"package settings"),
        ]);
        let online = FakeSources::default();
        release_of(&online, "o/ezremote", "1.14", "ezremote.zip", &zip);
        let unordered = || {
            vec![fake_app(
                "ezremote",
                "ezRemote Client",
                "different",
                "1.0.14",
                "1.14",
            )]
        };
        // "Update everything" never ticks it, but the choice is there with the flag the screens read.
        let bulk = bulk_plan(&root, &card, &online, unordered());
        assert!(bulk.steps.is_empty(), "{:?}", bulk.steps);
        let choice = bulk
            .choices
            .iter()
            .find(|c| c.id == "ezremote")
            .expect("listed");
        assert!(!choice.selected && choice.unordered);
        assert!(
            !bulk
                .choices
                .iter()
                .any(|c| c.id != "ezremote" && c.unordered),
            "only the apps whose order is unknown are flagged"
        );
        // Asked for by name with nothing to compare against (offline): it still goes in the plan, as the person's own choice, and is checked
        // file by file when it is prepared.
        let offline = FakeSources {
            offline: true,
            ..Default::default()
        };
        release_of(&offline, "o/ezremote", "1.14", "ezremote.zip", &zip);
        let plan = app_plan(&root, &card, &offline, unordered(), &["ezremote"]);
        assert!(
            plan.steps.iter().any(|s| s.id == "ezremote"),
            "{:?}",
            plan.left_out
        );
        // Online and named: the program files and the module that differ are replaced (even a boot module: the person asked for exactly this
        // version), and the person's own settings are not.
        put(&root, "switch/ezremote-client.nro", b"program 1");
        put(
            &root,
            "atmosphere/contents/0100000000C0FFEE/exefs.nsp",
            b"module 1",
        );
        put(&root, "config/ezremote/config.ini", b"the persons settings");
        let plan = app_plan(&root, &card, &online, unordered(), &["ezremote"]);
        let step = plan
            .steps
            .iter()
            .find(|s| s.id == "ezremote")
            .expect("planned");
        let mut changes: Vec<(&str, &str)> = step
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.action))
            .collect();
        changes.sort();
        assert_eq!(
            changes,
            vec![
                ("atmosphere/contents/0100000000C0FFEE/exefs.nsp", "replace"),
                ("switch/ezremote-client.nro", "replace"),
            ]
        );
        // The same card with the package's files already in place: current by the files, nothing to do.
        put(&root, "switch/ezremote-client.nro", b"program 2");
        put(
            &root,
            "atmosphere/contents/0100000000C0FFEE/exefs.nsp",
            b"module 2",
        );
        let plan = app_plan(&root, &card, &online, unordered(), &["ezremote"]);
        assert!(plan.left_out.iter().any(|n| n.code == "files_identical"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_status_follows_the_files_one_row_per_package_and_the_counts_and_summary_agree() {
        let base = temp("refine");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        put(&root, "switch/.overlays/ovlmenu.ovl", b"overlay");
        put(
            &root,
            "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
            b"launcher",
        );
        let latest = latest((1, 12, 2), (6, 5, 5));
        let mut status = status_of(&card, &latest);
        let mut ultra = fake_app("ultrahand_overlay", "Ultrahand", "behind", "1.0.1", "2.5.4");
        ultra.installed.as_mut().unwrap().path = Some("switch/.overlays/ovlmenu.ovl".to_string());
        let mut twin = fake_app("by-hand-ultra", "Ultrahand", "by_hand", "1.0.1", "1.0.1");
        twin.latest = None;
        twin.installed.as_mut().unwrap().path =
            Some("switch/Ultrahand-Reload/Ultrahand-Reload.nro".to_string());
        status.apps.items = vec![ultra, twin];
        let mut cache = carecontent::PackageCache::default();
        let file = |path: &str, bytes: &[u8]| carecontent::ManifestFile {
            path: path.to_string(),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
            mode: "U".to_string(),
        };
        cache.put(
            "ultrahand_overlay",
            "2.5.4",
            vec![
                file("switch/.overlays/ovlmenu.ovl", b"overlay"),
                file("switch/Ultrahand-Reload/Ultrahand-Reload.nro", b"launcher"),
            ],
            vec![],
        );
        carecontent::refine_apps(&mut status, &root, &cache);
        assert_eq!(
            status.apps.items.len(),
            1,
            "the package file is not a second app"
        );
        assert_eq!(status.apps.items[0].status, "current");
        assert_eq!(status.apps.items[0].reason.code, "files_identical");
        assert_eq!(
            (
                status.apps.counts.current,
                status.apps.counts.behind,
                status.apps.counts.by_hand
            ),
            (1, 0, 0)
        );
        // A different program file makes it behind again, from the files and not from the numbers.
        put(&root, "switch/.overlays/ovlmenu.ovl", b"older overlay");
        let mut status = status_of(&card, &latest);
        let mut ultra = fake_app(
            "ultrahand_overlay",
            "Ultrahand",
            "different",
            "1.0.1",
            "2.5.4",
        );
        ultra.installed.as_mut().unwrap().path = Some("switch/.overlays/ovlmenu.ovl".to_string());
        status.apps.items = vec![ultra];
        carecontent::refine_apps(&mut status, &root, &cache);
        assert_eq!(status.apps.items[0].status, "behind");
        assert_eq!(status.apps.counts.behind, 1);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn an_installed_app_whose_package_files_are_all_somewhere_else_is_not_updated_into_a_second_copy()
     {
        let base = temp("plan-elsewhere");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        // The card has the installer in its own folder; the package would put it in another one.
        put(&root, "switch/ThemeInjector/installer.nro", b"installer");
        let zip = zip_of(&[("switch/Switch_themes_Installer/installer.nro", b"installer")]);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "nxt-3.0.2", "padmacro.zip", &zip);
        let apps = vec![fake_app(
            "padmacro",
            "Theme Injector",
            "different",
            "3.0.2",
            "nxt-3.0.2",
        )];
        let plan = app_plan(&root, &card, &sources, apps, &["padmacro"]);
        assert!(plan.steps.is_empty(), "{:?}", plan.steps);
        assert!(plan.left_out.iter().any(|n| n.code == "files_elsewhere"));
        let _ = fs::remove_dir_all(base);
    }

    fn old_flat_card(base: &Path, title: &str) -> (PathBuf, Vec<u8>) {
        use crate::core::careapps::tests::nro_bytes;
        let root = fake_card(base);
        // The old release kept the program loose in `switch/`; the person's saves and settings live in the app's own folder.
        let old = nro_bytes(title, "Bernardo Giordano, FlagBrew", "3.10.1");
        put(&root, "switch/Checkpoint.nro", &old);
        put(&root, "switch/Checkpoint/saves/game.sav", b"my save");
        put(&root, "switch/Checkpoint/config.json", b"{\"mine\":true}");
        (root, old)
    }

    fn move_zip() -> Vec<u8> {
        use crate::core::careapps::tests::nro_bytes;
        zip_of(&[(
            "switch/Checkpoint/Checkpoint.nro",
            &nro_bytes("Checkpoint", "FlagBrew", "5.3.0"),
        )])
    }

    fn flat_app(state: &'static str, path: &str, have: &str) -> crate::core::careapps::AppItem {
        let mut app = fake_app("padmacro", "Checkpoint", state, have, "5.3.0");
        app.installed.as_mut().unwrap().path = Some(path.to_string());
        app
    }

    #[test]
    fn an_app_kept_loose_in_the_old_layout_moves_into_its_folder_and_undo_puts_the_old_file_back_exactly()
     {
        let base = temp("plan-move");
        let (root, old) = old_flat_card(&base, "Checkpoint");
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "5.3.0", "padmacro.zip", &move_zip());
        let before = carewrite::tree_hash(&root);
        let (plan, saved) = app_plan_saved(
            &root,
            &card,
            &sources,
            vec![flat_app("behind", "switch/Checkpoint.nro", "3.10.1")],
            &["padmacro"],
        );
        // The plan says it plainly, on the step, on the plan and in the sentence; the card is untouched.
        assert!(plan.executable, "{:?}", plan.left_out);
        assert_eq!(plan.steps.len(), 1);
        let mv = &plan.steps[0].moves[0];
        assert_eq!(mv.from, "switch/Checkpoint.nro");
        assert_eq!(mv.to, "switch/Checkpoint/Checkpoint.nro");
        assert_eq!(mv.folder, "switch/Checkpoint/");
        assert_eq!(mv.proof, "nacp");
        assert_eq!(
            mv.text,
            "Checkpoint 3.10.1 -> 5.3.0: moves to switch/Checkpoint/ and removes switch/Checkpoint.nro"
        );
        assert_eq!(plan.moves, plan.steps[0].moves);
        assert_eq!(plan.sentence.moves, 1);
        assert!(
            plan.sentence.text.contains("moved into its own folder"),
            "{}",
            plan.sentence.text
        );
        assert!(plan.left_out.is_empty(), "{:?}", plan.left_out);
        assert_eq!(
            plan.steps[0].changes,
            vec![PlanChange {
                path: "switch/Checkpoint/Checkpoint.nro".to_string(),
                action: "create"
            }]
        );
        let choice = plan.choices.iter().find(|c| c.id == "padmacro").unwrap();
        assert!(choice.selected && choice.applicable && choice.skipped.is_none());
        assert_eq!(
            carewrite::tree_hash(&root),
            before,
            "planning writes nothing"
        );
        // Build: the new file is put first, the old one is removed after it (saved by the writer), the record follows.
        let (manifest, report) = fw_build(&root, &saved, &sources, Some(40_000_000_000)).unwrap();
        let order: Vec<(&str, String)> = manifest
            .ops
            .iter()
            .map(|o| match o {
                carewrite::Op::Put { path, .. } => ("put", path.clone()),
                carewrite::Op::Remove { path, .. } => ("remove", path.clone()),
                carewrite::Op::Quarantine { .. } => ("quarantine", String::new()),
            })
            .collect();
        assert_eq!(
            order,
            vec![
                ("put", "switch/Checkpoint/Checkpoint.nro".to_string()),
                ("remove", "switch/Checkpoint.nro".to_string()),
                ("put", carewrite::RECORD_REL.to_string()),
            ]
        );
        assert_eq!(report.items[0].files_removed, 1);
        assert_eq!(
            carewrite::tree_hash(&root),
            before,
            "building writes nothing"
        );
        let dirs = dirs_in(&base);
        let wc = writable(&root, &saved, Some(40_000_000_000));
        let stage = carewrite::StageDir::new(dirs.stage_dir(&saved.plan_hash));
        let outcome =
            carewrite::apply(&wc, &stage, &dirs, &carewrite::Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(outcome.files_removed, 1);
        assert!(!root.join("switch/Checkpoint.nro").exists());
        assert!(root.join("switch/Checkpoint/Checkpoint.nro").is_file());
        // The person's saves and settings are exactly as they were.
        assert_eq!(
            fs::read(root.join("switch/Checkpoint/saves/game.sav")).unwrap(),
            b"my save"
        );
        assert_eq!(
            fs::read(root.join("switch/Checkpoint/config.json")).unwrap(),
            b"{\"mine\":true}"
        );
        // The card's record knows the app at its new place and does not list the old file.
        let record = cardrecord::read_full_record(&root).record.unwrap();
        let entry = record.items.get("padmacro").unwrap();
        assert_eq!(entry.version.as_deref(), Some("5.3.0"));
        assert!(
            entry
                .files
                .iter()
                .all(|f| f.path != "switch/Checkpoint.nro")
        );
        assert!(
            entry
                .files
                .iter()
                .any(|f| f.path == "switch/Checkpoint/Checkpoint.nro")
        );
        // Afterwards the same app, found at its new path, plans as already current: nothing to move or update.
        let (again, _) = app_plan_saved(
            &root,
            &card,
            &sources,
            vec![flat_app(
                "different",
                "switch/Checkpoint/Checkpoint.nro",
                "5.3.0",
            )],
            &["padmacro"],
        );
        assert!(!again.executable);
        assert!(again.moves.is_empty() && again.steps.is_empty());
        assert!(again.left_out.iter().any(|n| n.code == "files_identical"));
        // Undo returns every file exactly, the old program included, and removes the new one.
        carewrite::undo_run(
            &wc,
            &dirs,
            &outcome.run,
            &carewrite::Hooks::none(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(fs::read(root.join("switch/Checkpoint.nro")).unwrap(), old);
        assert!(!root.join("switch/Checkpoint/Checkpoint.nro").exists());
        assert_eq!(carewrite::tree_hash(&root), before);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_file_with_the_same_name_that_is_not_this_app_is_never_removed_and_the_plan_says_why() {
        let base = temp("plan-move-other");
        // The same file name, another program inside: its own name does not match the package's.
        let (root, other) = old_flat_card(&base, "Totally Different Tool");
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "5.3.0", "padmacro.zip", &move_zip());
        let before = carewrite::tree_hash(&root);
        let (plan, _) = app_plan_saved(
            &root,
            &card,
            &sources,
            vec![flat_app("behind", "switch/Checkpoint.nro", "3.10.1")],
            &["padmacro"],
        );
        assert!(!plan.executable);
        assert!(plan.steps.is_empty() && plan.moves.is_empty());
        let skipped = plan
            .left_out
            .iter()
            .find(|n| n.code == "files_elsewhere")
            .unwrap();
        assert!(
            skipped.what_happened.contains("could not prove"),
            "{}",
            skipped.what_happened
        );
        assert!(
            skipped.still_safe.contains("still works"),
            "{}",
            skipped.still_safe
        );
        let choice = plan.choices.iter().find(|c| c.id == "padmacro").unwrap();
        assert!(!choice.applicable && !choice.selected);
        assert_eq!(choice.skipped.as_ref().unwrap().code, "files_elsewhere");
        assert_eq!(fs::read(root.join("switch/Checkpoint.nro")).unwrap(), other);
        assert_eq!(carewrite::tree_hash(&root), before);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_file_that_changed_between_the_plan_and_the_build_is_not_moved() {
        use crate::core::careapps::tests::nro_bytes;
        let base = temp("plan-move-changed");
        let (root, _) = old_flat_card(&base, "Checkpoint");
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "5.3.0", "padmacro.zip", &move_zip());
        let (_, saved) = app_plan_saved(
            &root,
            &card,
            &sources,
            vec![flat_app("behind", "switch/Checkpoint.nro", "3.10.1")],
            &["padmacro"],
        );
        put(
            &root,
            "switch/Checkpoint.nro",
            &nro_bytes("Checkpoint", "FlagBrew", "3.10.2"),
        );
        // The plan relied on the old file's checksum: a different file there is refused by the build, before anything is written.
        let built = fw_build(&root, &saved, &sources, Some(40_000_000_000));
        assert!(built.is_err(), "{built:?}");
        assert!(root.join("switch/Checkpoint.nro").is_file());
        assert!(!root.join("switch/Checkpoint/Checkpoint.nro").exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn another_build_of_a_boot_module_with_the_same_title_id_is_kept_in_a_bulk_update_and_replaced_only_when_the_person_asks_for_it_by_name()
     {
        let base = temp("plan-other-build");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        // The card runs ppkantorski's nx-ovlloader+ (same title id folder); the store's Overlay Loader is WerWolv's stock build.
        put(
            &root,
            "atmosphere/contents/420000000007E51A/exefs.nsp",
            b"nx-ovlloader+ by ppkantorski",
        );
        put(
            &root,
            "atmosphere/contents/420000000007E51A/flags/boot2.flag",
            b"",
        );
        let zip = zip_of(&[
            (
                "atmosphere/contents/420000000007E51A/exefs.nsp",
                b"nx-ovlloader 1.0.7 stock",
            ),
            ("atmosphere/contents/420000000007E51A/flags/boot2.flag", b""),
            ("switch/.overlays/example.ovl", b"sample overlay"),
        ]);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "1.0.7", "padmacro.zip", &zip);
        let overlay_loader = || {
            let mut app = fake_app("padmacro", "Overlay Loader", "version_unknown", "", "1.0.7");
            app.installed.as_mut().unwrap().version = None;
            app.installed.as_mut().unwrap().read_from = "title_id";
            vec![app]
        };
        // A bulk update never touches it (nothing proves the card's build is older): it is a choice, unticked.
        let latest = latest((1, 12, 2), (6, 5, 5));
        let mut status = status_of(&card, &latest);
        status.apps.items = overlay_loader();
        let dirs = dirs_in(root.parent().unwrap());
        let (bulk, _) = make_plan(
            &PlanContext {
                status: &status,
                firmware: None,
                starters: &[],
                source_defs: &[source_of("padmacro", "o/padmacro")],
                catalogue: None,
                sources: &sources,
                online: latest.online.clone(),
                root: &root,
                now: "2026-11-28T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            &PlanOptions::default(),
        )
        .unwrap();
        assert!(bulk.steps.is_empty(), "{:?}", bulk.steps);
        assert!(!bulk.executable);
        let choice = bulk
            .choices
            .iter()
            .find(|c| c.id == "padmacro")
            .expect("listed");
        assert!(!choice.selected && choice.unordered);
        // Asked for by name ("Reinstall the current version"): the owner's choice. The boot module's program file is replaced with the list's
        // build, the person's flag file and anything the card lacks are not touched, and the plan says before what it does.
        let plan = app_plan(&root, &card, &sources, overlay_loader(), &["padmacro"]);
        assert!(plan.executable, "{:?}", plan.left_out);
        let step = plan
            .steps
            .iter()
            .find(|s| s.id == "padmacro")
            .expect("planned");
        let changes: Vec<(&str, &str)> = step
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.action))
            .collect();
        assert_eq!(
            changes,
            vec![("atmosphere/contents/420000000007E51A/exefs.nsp", "replace")]
        );
        let warning = plan
            .warnings
            .iter()
            .find(|n| n.code == "asked_by_name")
            .expect("said before, in three parts");
        assert!(
            warning
                .what_happened
                .contains("You asked for Overlay Loader 1.0.7")
        );
        assert!(warning.still_safe.contains("Undo puts each one back"));
        assert!(!plan.left_out.iter().any(|n| n.code == "different_build"));
        // Nothing was written by planning: the card's own file is untouched and no sample file was added.
        assert_eq!(
            fs::read(root.join("atmosphere/contents/420000000007E51A/exefs.nsp")).unwrap(),
            b"nx-ovlloader+ by ppkantorski"
        );
        assert!(!root.join("switch/.overlays/example.ovl").exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_size_and_the_estimate_come_from_the_staged_package_not_the_stores_hint() {
        let base = temp("plan-sizes");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        put(&root, "switch/.overlays/pad-macro.ovl", b"overlay old");
        let big = vec![7u8; 5000];
        let zip = zip_of(&[("switch/.overlays/pad-macro.ovl", &big)]);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "2.0.1", "padmacro.zip", &zip);
        // The host reports no size at all (or a wrong one): the staged download's real size is what is shown.
        for release in sources.releases.borrow_mut().values_mut() {
            for asset in &mut release.assets {
                asset.size = None;
            }
        }
        let apps = vec![fake_app(
            "padmacro",
            "pad-macro",
            "behind",
            "2.0.0",
            "2.0.1",
        )];
        let plan = app_plan(&root, &card, &sources, apps, &["padmacro"]);
        let step = plan.steps.iter().find(|s| s.id == "padmacro").unwrap();
        assert_eq!(step.bytes, Some(zip.len() as u64));
        assert_eq!(plan.sentence.bytes, zip.len() as u64);
        assert!(
            !plan.space.estimate,
            "every item was staged, so the size is exact"
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn an_app_whose_package_files_are_all_elsewhere_is_never_called_current_or_behind() {
        let base = temp("refine-elsewhere");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        put(&root, "switch/ThemeInjector/installer.nro", b"installer");
        let latest = latest((1, 12, 2), (6, 5, 5));
        let mut status = status_of(&card, &latest);
        status.apps.items = vec![fake_app(
            "theme",
            "Theme Injector",
            "different",
            "3.0.2",
            "nxt-3.0.2",
        )];
        let mut cache = carecontent::PackageCache::default();
        cache.put(
            "theme",
            "nxt-3.0.2",
            vec![carecontent::ManifestFile {
                path: "switch/Switch_themes_Installer/installer.nro".to_string(),
                sha256: sha256_hex(b"installer"),
                size: 9,
                mode: "U".to_string(),
            }],
            vec![1],
        );
        carecontent::refine_apps(&mut status, &root, &cache);
        assert_eq!(status.apps.items[0].status, "different");
        let _ = fs::remove_dir_all(base);
    }

    fn not_installed(id: &str, name: &str, newest: &str) -> crate::core::careapps::AppItem {
        let mut app = fake_app(id, name, "not_installed", "", newest);
        app.installed = None;
        app
    }

    fn build_on(
        root: &Path,
        card: &Card,
        saved: &SavedPlan,
        sources: &FakeSources,
    ) -> Result<(carewrite::StageManifest, carestage::BuildReport), BuildFailure> {
        let handle = carewrite::CardHandle {
            identity: saved.card.clone(),
            mount: root.to_path_buf(),
            is_main: false,
            kind: "switch_card".into(),
            free_bytes: card.free_bytes,
        };
        let wc = WritableCard::open(&handle).unwrap();
        build_plan(
            &wc,
            saved,
            &dirs_in(root.parent().unwrap()),
            sources,
            "2026-11-28T10:00:00Z",
            &|| false,
            &mut |_| {},
        )
    }

    #[test]
    fn a_fresh_install_is_staged_while_planning_so_it_lists_its_files_and_the_real_size() {
        let base = temp("plan-install");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let zip = zip_of(&[
            ("switch/TegraExplorer.nro", b"explorer"),
            ("switch/TegraExplorer/scripts/readme.te", b"script"),
        ]);
        let sources = FakeSources::default();
        release_of(&sources, "o/padmacro", "5.1.1", "padmacro.zip", &zip);
        for release in sources.releases.borrow_mut().values_mut() {
            for asset in &mut release.assets {
                // The host reports no size (or a wrong one): only the staged download can tell.
                asset.size = None;
            }
        }
        let apps = vec![not_installed("padmacro", "TegraExplorer", "5.1.1")];
        let (plan, saved) = app_plan_saved(&root, &card, &sources, apps, &["padmacro"]);
        assert!(plan.executable);
        let step = plan.steps.iter().find(|s| s.id == "padmacro").unwrap();
        assert_eq!(step.action, "install");
        let changes: Vec<(&str, &str)> = step
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.action))
            .collect();
        assert_eq!(
            changes,
            vec![
                ("switch/TegraExplorer.nro", "create"),
                ("switch/TegraExplorer/scripts/readme.te", "create")
            ]
        );
        assert_eq!(
            step.bytes,
            Some(zip.len() as u64),
            "the staged zip's real size, not the hint"
        );
        assert!(!plan.space.estimate);
        assert!(!plan.warnings.iter().any(|n| n.code == "size_not_measured"));
        // The build uses what the plan staged: it works with no network at all.
        let offline = FakeSources {
            offline: true,
            ..Default::default()
        };
        let (manifest, _) = build_on(&root, &card, &saved, &offline).unwrap();
        let created: Vec<&str> = manifest
            .ops
            .iter()
            .filter_map(|o| match o {
                carewrite::Op::Put {
                    path, old: None, ..
                } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            created.contains(&"switch/TegraExplorer.nro")
                && created.contains(&"switch/switch-sd-mgr/installed.json")
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_plan_that_did_not_stage_an_install_still_builds_because_the_build_downloads_what_the_plan_names()
     {
        let base = temp("plan-install-unstaged");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let zip = zip_of(&[("switch/TegraExplorer.nro", b"explorer")]);
        // The plan was made without downloading anything (the files were not on this computer, and nothing could be fetched then).
        let planning = FakeSources {
            offline: true,
            ..Default::default()
        };
        release_of(&planning, "o/padmacro", "5.1.1", "padmacro.zip", &zip);
        let apps = vec![not_installed("padmacro", "TegraExplorer", "5.1.1")];
        let (plan, saved) = app_plan_saved(&root, &card, &planning, apps, &["padmacro"]);
        assert!(plan.executable, "{:?}", plan.refusals);
        assert!(plan.space.estimate && plan.warnings.iter().any(|n| n.code == "size_not_measured"));
        assert!(
            plan.steps[0].changes.is_empty(),
            "nothing was staged, so no file list yet"
        );
        // Offline, the build says plainly that the file is not here.
        let error = build_on(&root, &card, &saved, &planning).unwrap_err();
        assert!(
            matches!(&error, BuildFailure::Stage(e) if e.code == "not_downloaded"),
            "{error:?}"
        );
        // Online (the default), it downloads, proves and stages it and produces the create operations.
        let online = FakeSources::default();
        online
            .files
            .borrow_mut()
            .insert("https://github.com/x/padmacro.zip".into(), zip.clone());
        let (manifest, report) = build_on(&root, &card, &saved, &online).unwrap();
        assert_eq!(online.downloads.borrow().len(), 1);
        assert!(manifest.ops.iter().any(|o| matches!(o, carewrite::Op::Put { path, old: None, .. } if path == "switch/TegraExplorer.nro")));
        assert_eq!(report.items[0].files_new, 1);
        // A download that does not match the plan's proof is refused.
        let tampered = FakeSources::default();
        tampered.files.borrow_mut().insert(
            "https://github.com/x/padmacro.zip".into(),
            zip_of(&[("switch/Evil.nro", b"evil")]),
        );
        let _ = fs::remove_dir_all(base.join("downloads"));
        let error = build_on(&root, &card, &saved, &tampered).unwrap_err();
        assert!(matches!(&error, BuildFailure::Stage(_)), "{error:?}");
        let _ = fs::remove_dir_all(base);
    }

    // ---- firmware (phase 6): the plan, the refusals of the build, the exact placement and its undo ----

    const FW_URL: &str = "https://github.com/lab/Firmware.23.5.0.zip";

    fn fw_offer(zip: &[u8], digest: Option<String>) -> FirmwareOffer {
        FirmwareOffer {
            release: FirmwareRelease {
                version: "23.5.0".into(),
                asset_name: "Firmware.23.5.0.zip".into(),
                url: FW_URL.into(),
                sha256: digest,
                size: Some(zip.len() as u64),
                published: None,
            },
            repo: "lab/firmware".into(),
        }
    }

    fn fw_plan(
        root: &Path,
        card: &Card,
        sources: &FakeSources,
        offer: Option<&FirmwareOffer>,
        options: &PlanOptions,
    ) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
        let latest = latest((1, 12, 2), (6, 5, 5));
        let status = status_of(card, &latest);
        let dirs = dirs_in(root.parent().unwrap());
        make_plan(
            &PlanContext {
                status: &status,
                firmware: offer,
                starters: &[],
                source_defs: &[],
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-11-30T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            options,
        )
    }

    fn only_firmware() -> PlanOptions {
        PlanOptions {
            items: Some(vec![carefirmware::ITEM_ID.to_string()]),
            ..Default::default()
        }
    }

    /// The person approved emptying the firmware folder.
    fn replace_firmware() -> PlanOptions {
        PlanOptions {
            replace_firmware_folder: true,
            ..only_firmware()
        }
    }

    fn writable(root: &Path, saved: &SavedPlan, free: Option<u64>) -> WritableCard {
        WritableCard::open(&carewrite::CardHandle {
            identity: saved.card.clone(),
            mount: root.to_path_buf(),
            is_main: false,
            kind: "switch_card".into(),
            free_bytes: free,
        })
        .unwrap()
    }

    fn fw_build(
        root: &Path,
        saved: &SavedPlan,
        sources: &FakeSources,
        free: Option<u64>,
    ) -> Result<(carewrite::StageManifest, carestage::BuildReport), BuildFailure> {
        build_plan(
            &writable(root, saved, free),
            saved,
            &dirs_in(root.parent().unwrap()),
            sources,
            "2026-11-30T10:00:00Z",
            &|| false,
            &mut |_| {},
        )
    }

    #[test]
    fn system_software_is_planned_only_when_it_is_named_and_the_plan_says_where_it_goes_and_what_happens_next()
     {
        let base = temp("fw-plan");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let zip = labfake::firmware_zip(&labfake::firmware_files(30, 1));
        let offer = fw_offer(&zip, Some(sha256_hex(&zip)));
        let sources = FakeSources::default();
        // Not named: it is not part of the plan, whatever is on offer.
        let (plain, _) = fw_plan(
            &root,
            &card,
            &sources,
            Some(&offer),
            &PlanOptions::default(),
        )
        .unwrap();
        assert!(
            plain.firmware.is_none()
                && plain
                    .steps
                    .iter()
                    .all(|s| s.kind != "system" || s.action == "none")
        );
        assert_eq!(plain.sentence.system, None);
        // Named: one step, the folder, the checks, the console steps, the themes first and the sentence.
        put(
            &root,
            "firmware/00000000000000000000000000000001.nca",
            b"old",
        );
        put(
            &root,
            "firmware/00000000000000000000000000000002.cnmt.nca",
            b"old",
        );
        put(&root, "firmware/notes.txt", b"mine");
        // A folder that holds anything is refused unless the person approved emptying it, in three parts.
        let (refused, _) = fw_plan(&root, &card, &sources, Some(&offer), &only_firmware()).unwrap();
        assert!(refused.firmware.is_none() && !refused.executable);
        let note = refused
            .left_out
            .iter()
            .find(|n| n.code == "firmware_folder_not_empty")
            .expect("the plan says the folder is not empty");
        assert!(
            note.what_happened.contains("3 files")
                && note.still_safe.contains("Nothing was changed")
                && note.what_to_do.contains("--force")
                && note.what_to_do.contains("overwrite")
        );
        let (plan, saved) =
            fw_plan(&root, &card, &sources, Some(&offer), &replace_firmware()).unwrap();
        assert!(plan.executable, "{plan:#?}");
        let ids: Vec<&str> = plan.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["themes", "system_software"]);
        let step = plan
            .steps
            .iter()
            .find(|s| s.id == "system_software")
            .unwrap();
        assert_eq!((step.kind, step.action), ("system", "place"));
        assert_eq!(step.to.as_deref(), Some("23.5.0"));
        assert_eq!(step.bytes, Some(zip.len() as u64));
        assert_eq!(step.proof, Some("sha256"));
        let firmware = plan.firmware.as_ref().unwrap();
        assert_eq!(
            (
                firmware.folder.as_str(),
                firmware.replaces_files,
                firmware.left_alone
            ),
            ("firmware", 3, 0)
        );
        assert!(firmware.empties_folder && !firmware.console_changes);
        assert_eq!(
            firmware.checks,
            vec!["checksum", "archive", "contents", "space"]
        );
        assert!(
            firmware
                .daybreak
                .iter()
                .any(|s| s.contains("Preserve settings"))
        );
        assert_eq!(plan.sentence.system.as_deref(), Some("23.5.0"));
        assert_eq!(plan.sentence.themes_because, "system_software");
        assert_eq!(plan.themes.len(), 1);
        assert!(
            plan.sentence.text.contains("firmware folder")
                && plan.sentence.text.contains("Daybreak")
        );
        assert!(plan.sentence.text.contains("because the firmware changes"));
        assert!(plan.warnings.iter().any(|n| n.code == "firmware_emptied"));
        assert_eq!(plan.downloads.len(), 1);
        assert!(plan.space.fits);
        // The plan is deterministic and covers the folder: a changed folder changes the hash.
        let (again, _) =
            fw_plan(&root, &card, &sources, Some(&offer), &replace_firmware()).unwrap();
        assert_eq!(again.plan_hash, plan.plan_hash);
        put(&root, "firmware/another.txt", b"x");
        let (changed, _) =
            fw_plan(&root, &card, &sources, Some(&offer), &replace_firmware()).unwrap();
        assert_ne!(changed.plan_hash, plan.plan_hash);
        // A change deep inside a sub-folder is part of the fingerprint too.
        put(&root, "firmware/sub/deep.bin", b"x");
        let (deeper, _) =
            fw_plan(&root, &card, &sources, Some(&offer), &replace_firmware()).unwrap();
        assert_ne!(deeper.plan_hash, changed.plan_hash);
        // An empty folder runs straight through without approval.
        let empty_root = fake_card(&base.join("empty"));
        let (ok, _) = fw_plan(
            &empty_root,
            &card_of(&empty_root, "SWITCHTEST", false),
            &sources,
            Some(&offer),
            &only_firmware(),
        )
        .unwrap();
        assert!(ok.executable && ok.firmware.as_ref().is_some_and(|f| !f.empties_folder));
        assert_eq!(saved.items.last().map(|i| i.kind.as_str()), Some("system"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn without_a_verified_copy_the_plan_leaves_the_system_software_out_in_three_parts() {
        let base = temp("fw-plan-none");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let zip = labfake::firmware_zip(&labfake::firmware_files(30, 1));
        let sources = FakeSources::default();
        let (plan, _) = fw_plan(&root, &card, &sources, None, &only_firmware()).unwrap();
        assert!(!plan.executable && plan.firmware.is_none());
        let note = plan
            .left_out
            .iter()
            .find(|n| n.code == "system_software_unavailable")
            .unwrap();
        assert!(
            !note.what_happened.is_empty()
                && !note.still_safe.is_empty()
                && !note.what_to_do.is_empty()
        );
        // A release with no published digest is never offered.
        let unproven = fw_offer(&zip, None);
        let (plan, _) = fw_plan(&root, &card, &sources, Some(&unproven), &only_firmware()).unwrap();
        assert!(!plan.executable);
        assert!(
            plan.left_out
                .iter()
                .any(|n| n.code == "system_software_unproven")
        );
        // Too little room is a refusal of the plan.
        let mut small = card_of(&root, "SWITCHTEST", false);
        small.free_bytes = Some(1000);
        let offer = fw_offer(&zip, Some(sha256_hex(&zip)));
        let (plan, _) = fw_plan(&root, &small, &sources, Some(&offer), &only_firmware()).unwrap();
        assert!(!plan.executable && plan.refusals.iter().any(|n| n.code == "no_space"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_build_refuses_a_key_file_a_wrong_digest_a_damaged_zip_and_no_room_and_stages_nothing() {
        let base = temp("fw-refuse");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let good_files = labfake::firmware_files(30, 1);
        let attempt = |zip: Vec<u8>, digest: Option<String>, free: Option<u64>| {
            let sources = FakeSources::default();
            sources
                .files
                .borrow_mut()
                .insert(FW_URL.into(), zip.clone());
            let offer = fw_offer(&zip, digest.or_else(|| Some(sha256_hex(&zip))));
            let (_, saved) =
                fw_plan(&root, &card, &sources, Some(&offer), &only_firmware()).unwrap();
            let _ = fs::remove_dir_all(dirs_in(&base).downloads_root);
            let result = fw_build(&root, &saved, &sources, free);
            (saved, result)
        };
        let code = |result: &Result<_, BuildFailure>| match result {
            Err(BuildFailure::Stage(e)) => e.code,
            Err(BuildFailure::Refused { code, .. }) => *code,
            Ok(_) => "built",
        };
        // A key file inside the archive, whatever else it holds.
        let mut with_key = good_files.clone();
        with_key.push(("prod.keys".to_string(), b"secret".to_vec()));
        let (saved, result) = attempt(labfake::firmware_zip(&with_key), None, Some(40_000_000_000));
        assert_eq!(code(&result), "key_file");
        // The wrong digest (the host's published one is not the file's): thrown away.
        let good = labfake::firmware_zip(&good_files);
        let (_, result) = attempt(good.clone(), Some("0".repeat(64)), Some(40_000_000_000));
        assert_eq!(code(&result), "checksum_mismatch");
        // A damaged zip whose digest matches what was sent (a truncated archive).
        let damaged = good[..good.len() / 2].to_vec();
        let (_, result) = attempt(damaged, None, Some(40_000_000_000));
        assert_eq!(code(&result), "archive_damaged");
        // A file that does not match its own name.
        let mut tampered = good_files.clone();
        tampered[3].1[5] ^= 0xff;
        let (_, result) = attempt(labfake::firmware_zip(&tampered), None, Some(40_000_000_000));
        assert!(
            matches!(code(&result), "content_mismatch" | "archive_damaged"),
            "{}",
            code(&result)
        );
        // Not enough room on the card: refused before anything is unpacked.
        let (saved_ok, result) = attempt(good.clone(), None, Some(10_000));
        assert_eq!(code(&result), "no_space");
        let stage = carewrite::StageDir::new(dirs_in(&base).stage_dir(&saved_ok.plan_hash));
        assert!(
            !stage.manifest_path().is_file(),
            "nothing was staged for a refused build"
        );
        assert!(!stage.files_root().join("firmware").exists());
        // The card was never touched by any of it.
        assert!(!root.join("firmware").exists());
        let _ = saved;
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn an_approved_emptying_removes_every_file_saved_first_and_the_undo_puts_everything_back_exactly()
     {
        let base = temp("fw-apply");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let old_files = labfake::firmware_files(25, 100);
        for (name, bytes) in &old_files {
            put(&root, &format!("firmware/{name}"), bytes);
        }
        put(&root, "firmware/notes.txt", b"mine");
        put(&root, "firmware/sub/keep.bin", b"mine");
        let new_files = labfake::firmware_files(30, 1);
        let zip = labfake::firmware_zip(&new_files);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert(FW_URL.into(), zip.clone());
        let offer = fw_offer(&zip, Some(sha256_hex(&zip)));
        let before = carewrite::tree_hash(&root);
        let (plan, saved) =
            fw_plan(&root, &card, &sources, Some(&offer), &replace_firmware()).unwrap();
        let (manifest, report) = fw_build(&root, &saved, &sources, Some(40_000_000_000)).unwrap();
        assert_eq!(manifest.plan_hash, plan.plan_hash);
        assert_eq!(
            carewrite::tree_hash(&root),
            before,
            "planning and building write nothing to the card"
        );
        let item = report
            .items
            .iter()
            .find(|i| i.id == "system_software")
            .unwrap();
        assert_eq!(
            (item.files_new, item.files_removed, item.files_same),
            (30, 27, 0)
        );
        // Operations: the 25 older .nca files and the two other files are removed first (each saved by the writer), 30 put, the theme moved,
        // the record written.
        let removes = manifest
            .ops
            .iter()
            .filter(|o| matches!(o, carewrite::Op::Remove { .. }))
            .count();
        let puts = manifest
            .ops
            .iter()
            .filter(
                |o| matches!(o, carewrite::Op::Put { path, .. } if path.starts_with("firmware/")),
            )
            .count();
        assert_eq!((removes, puts), (27, 30));
        assert!(manifest.ops.iter().all(|o| match o {
            carewrite::Op::Remove { path, .. } => path.starts_with("firmware/"),
            _ => true,
        }));
        let dirs = dirs_in(&base);
        let wc = writable(&root, &saved, Some(40_000_000_000));
        let stage = carewrite::StageDir::new(dirs.stage_dir(&saved.plan_hash));
        let outcome =
            carewrite::apply(&wc, &stage, &dirs, &carewrite::Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(outcome.files_removed, 27);
        // The folder now holds exactly the new set; the emptied sub-folder is left as an empty folder.
        let mut names: Vec<String> = fs::read_dir(root.join("firmware"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        let mut expected: Vec<String> = new_files.iter().map(|(n, _)| n.clone()).collect();
        expected.extend(["sub".to_string()]);
        expected.sort();
        assert_eq!(names, expected);
        assert!(!root.join("firmware/notes.txt").exists());
        for (name, bytes) in &new_files {
            assert_eq!(
                &fs::read(root.join(format!("firmware/{name}"))).unwrap(),
                bytes
            );
        }
        // The card remembers it, and the same release is now "already placed".
        let record = cardrecord::read_full_record(&root).record.unwrap();
        let entry = record.items.get("system_software").unwrap();
        assert_eq!(entry.version.as_deref(), Some("23.5.0"));
        assert_eq!(entry.files.len(), 30);
        let (again, _) = fw_plan(&root, &card, &sources, Some(&offer), &only_firmware()).unwrap();
        assert!(!again.executable);
        assert!(again.left_out.iter().any(|n| n.code == "already_placed"));
        // A placed file changed afterwards makes the undo refuse; put back, the undo returns the card exactly.
        let (placed_name, _) = &new_files[7];
        let path = root.join(format!("firmware/{placed_name}"));
        let original = fs::read(&path).unwrap();
        fs::write(&path, b"changed by someone").unwrap();
        let refused = carewrite::undo_run(
            &wc,
            &dirs,
            &outcome.run,
            &carewrite::Hooks::none(),
            &mut |_| {},
        );
        assert!(
            matches!(refused, Err(carewrite::ApplyError::CardChanged { .. })),
            "{refused:?}"
        );
        fs::write(&path, &original).unwrap();
        carewrite::undo_run(
            &wc,
            &dirs,
            &outcome.run,
            &carewrite::Hooks::none(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(carewrite::tree_hash(&root), before);
        for (name, bytes) in &old_files {
            assert_eq!(
                &fs::read(root.join(format!("firmware/{name}"))).unwrap(),
                bytes
            );
        }
        assert_eq!(fs::read(root.join("firmware/notes.txt")).unwrap(), b"mine");
        assert_eq!(
            fs::read(root.join("firmware/sub/keep.bin")).unwrap(),
            b"mine"
        );
        let _ = fs::remove_dir_all(base);
    }
    // ---- the offline emuMMC route: the key file is checked before anything is downloaded ----

    /// A card with an emuMMC partition (so the route is discovered as `emummc`), planned with or without the key file found.
    fn emummc_card(root: &Path) -> Card {
        let mut card = card_of(root, "SWITCHTEST", false);
        card.partitions.push(CardPartition {
            device: "/dev/sdz2".into(),
            label: None,
            fstype: None,
            size_bytes: 31_000_000_000,
            mounted_at: Vec::new(),
            emummc_partition: true,
            total_bytes: None,
            free_bytes: None,
        });
        card
    }

    fn emummc_plan(
        root: &Path,
        card: &Card,
        offer: &FirmwareOffer,
        keys_found: bool,
    ) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
        emummc_plan_of(
            root,
            card,
            offer,
            keys_found,
            &FakeSources::default(),
            &only_firmware(),
        )
    }

    fn emummc_plan_of(
        root: &Path,
        card: &Card,
        offer: &FirmwareOffer,
        keys_found: bool,
        sources: &FakeSources,
        options: &PlanOptions,
    ) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
        let latest = latest((1, 12, 2), (6, 5, 5));
        let status = status_of(card, &latest);
        let dirs = dirs_in(root.parent().unwrap());
        make_plan(
            &PlanContext {
                status: &status,
                firmware: Some(offer),
                starters: &[],
                source_defs: &[],
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-12-01T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found,
            },
            options,
        )
    }

    #[test]
    fn the_emummc_route_without_the_key_file_is_refused_in_three_parts_before_any_download() {
        let base = temp("emm-keys");
        let root = fake_card(&base);
        let card = emummc_card(&root);
        let zip = labfake::firmware_zip(&labfake::firmware_files(30, 1));
        let offer = fw_offer(&zip, Some(sha256_hex(&zip)));
        let (plan, _) = emummc_plan(&root, &card, &offer, false).unwrap();
        // Asked for by name (the Firmware button): a refusal, nothing to confirm, nothing staged.
        assert!(!plan.executable && plan.firmware.is_none() && plan.downloads.is_empty());
        let note = plan
            .refusals
            .iter()
            .find(|n| n.code == "keys_missing")
            .expect("the plan says the key file is missing");
        assert!(note.what_happened.contains("prod.keys"));
        assert!(note.still_safe.contains("nothing was downloaded"));
        assert!(
            note.what_to_do.contains("finds it by itself"),
            "{}",
            note.what_to_do
        );
        // Never a key, a path or a hash in the words.
        assert!(!note.what_to_do.contains(&root.display().to_string()));
        // With the key file found the same request plans the offline install, to the emuMMC, with no firmware folder involved.
        let (found, saved) = emummc_plan(&root, &card, &offer, true).unwrap();
        assert!(found.refusals.iter().all(|n| n.code != "keys_missing"));
        let firmware = found.firmware.as_ref().expect("the emuMMC step is planned");
        assert_eq!(
            (firmware.route, firmware.folder.as_str()),
            ("emummc", "emuMMC")
        );
        let step = found
            .steps
            .iter()
            .find(|s| s.id == "system_software")
            .unwrap();
        assert_eq!((step.kind, step.action), ("system", "emummc_update"));
        assert!(
            found
                .warnings
                .iter()
                .any(|n| n.code == "emummc_update_order"),
            "the plan says what happens if the firmware step stops"
        );
        assert_eq!(
            saved.items.last().map(|i| i.route.as_str()),
            Some(carefirmware::ROUTE_EMUMMC)
        );
        let _ = fs::remove_dir_all(base);
    }
    #[test]
    fn the_system_software_for_the_emummc_is_the_last_step_after_every_file_of_the_card() {
        let base = temp("emm-order");
        let root = fake_card(&base);
        let card = emummc_card(&root);
        let zip = labfake::firmware_zip(&labfake::firmware_files(30, 1));
        let offer = fw_offer(&zip, Some(sha256_hex(&zip)));
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let options = PlanOptions {
            items: Some(vec![
                carefirmware::ITEM_ID.to_string(),
                "atmosphere".to_string(),
                "hekate".to_string(),
            ]),
            ..Default::default()
        };
        let (plan, saved) = emummc_plan_of(&root, &card, &offer, true, &sources, &options).unwrap();
        let ids: Vec<&str> = plan.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.last(), Some(&"system_software"), "{ids:?}");
        let system = plan.steps.last().unwrap();
        assert_eq!((system.kind, system.action), ("system", "emummc_update"));
        assert!(plan.steps.iter().any(|s| s.id == "atmosphere"), "{ids:?}");
        assert!(plan.refusals.is_empty(), "{:#?}", plan.refusals);
        assert!(plan.executable);
        // What is saved for the build keeps the files and the firmware as separate items, so the apply can put the files on first.
        assert!(saved.items.iter().any(|i| i.kind == "startup"));
        let _ = fs::remove_dir_all(base);
    }

    // ---- the selection: tick and untick, what follows what, and leave this one alone ----

    fn choice<'a>(plan: &'a CarePlan, id: &str) -> &'a PlanChoice {
        plan.choices
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("{id} is not a choice: {:?}", plan.choices))
    }

    fn step_ids(plan: &CarePlan) -> Vec<&str> {
        plan.steps.iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn every_thing_that_is_behind_is_a_choice_and_unticking_one_plans_the_rest_with_the_same_proof()
    {
        let base = temp("choices");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let (all, _) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        let ids: Vec<&str> = all.choices.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["atmosphere", "hekate"]);
        assert!(
            all.choices
                .iter()
                .all(|c| c.selected && !c.locked && !c.left_alone)
        );
        assert_eq!(choice(&all, "atmosphere").from.as_deref(), Some("1.12.1"));
        // The Home Menu themes are not a choice of their own: they follow Atmosphere, and the step says so.
        let themes = all.steps.iter().find(|s| s.id == "themes").unwrap();
        assert_eq!(themes.required_by, vec!["atmosphere".to_string()]);
        assert!(
            themes
                .why
                .as_deref()
                .is_some_and(|w| w.contains("not a choice of its own"))
        );
        assert!(all.choices.iter().all(|c| c.id != "themes"));
        // Asking for exactly what is ticked is the same plan, byte for byte: the hash the person confirms is the one that was shown.
        let both = PlanOptions {
            items: Some(vec!["atmosphere".into(), "hekate".into()]),
            ..Default::default()
        };
        let (same, _) = plan_for(&root, &card, &sources, &both).unwrap();
        assert_eq!(all.plan_hash, same.plan_hash);
        // Unticking Atmosphere: no Atmosphere step, no themes step, a note that the themes stay on, and every number follows.
        let only_hekate = PlanOptions {
            items: Some(vec!["hekate".into()]),
            ..Default::default()
        };
        let (one, _) = plan_for(&root, &card, &sources, &only_hekate).unwrap();
        assert_eq!(step_ids(&one), vec!["hekate"]);
        assert!(!choice(&one, "atmosphere").selected && choice(&one, "hekate").selected);
        assert_eq!(
            (one.sentence.updates, one.sentence.themes_switched_off),
            (1, 0)
        );
        assert!(one.sentence.bytes < all.sentence.bytes);
        assert!(one.warnings.iter().any(|n| n.code == "themes_stay_on"));
        assert_ne!(all.plan_hash, one.plan_hash);
        // Nothing ticked: a plan that does nothing and cannot be confirmed, with every choice still listed (unticked).
        let nothing = PlanOptions {
            items: Some(Vec::new()),
            ..Default::default()
        };
        let (none, _) = plan_for(&root, &card, &sources, &nothing).unwrap();
        assert!(!none.executable && none.steps.is_empty() && none.refusals.is_empty());
        assert_eq!(none.choices.len(), 2);
        assert!(none.choices.iter().all(|c| !c.selected));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_thing_the_card_says_to_leave_alone_is_not_behind_is_never_planned_and_a_one_time_choice_is_not_the_same()
     {
        let base = temp("left-alone");
        let root = fake_card(&base);
        let card = card_of(&root, "SWITCHTEST", false);
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        let before = status_of(&card, &latest((1, 12, 2), (6, 5, 5)));
        assert!(before.issues.iter().any(|i| i.code == "hekate_behind"));
        put(
            &root,
            "switch/switch-sd-mgr/installed.json",
            br#"{"version":1,"tool":"t","items":{"hekate":{"left_alone":true}}}"#,
        );
        // My SD's own status stops counting it: no "behind" finding, and the item says why.
        let status = status_of(&card, &latest((1, 12, 2), (6, 5, 5)));
        assert!(status.start_up.hekate.left_alone && !status.start_up.atmosphere.left_alone);
        assert!(status.issues.iter().all(|i| i.code != "hekate_behind"));
        assert!(status.issues.iter().any(|i| i.code == "atmosphere_behind"));
        assert_eq!(status.summary.out_of_date + 1, before.summary.out_of_date);
        // The plan skips it, says it is left alone, and lists it as a choice that is not ticked and can be stopped.
        let (plan, _) = plan_for(&root, &card, &sources, &PlanOptions::default()).unwrap();
        assert_eq!(step_ids(&plan), vec!["themes", "atmosphere"]);
        let hekate = choice(&plan, "hekate");
        assert!(hekate.left_alone && hekate.left_alone_saved && !hekate.selected);
        assert_eq!(plan.kept.left_alone, 1);
        // Asking for it by name does not override what the card remembers.
        let named = PlanOptions {
            items: Some(vec!["hekate".into()]),
            ..Default::default()
        };
        let (still, _) = plan_for(&root, &card, &sources, &named).unwrap();
        assert!(still.steps.is_empty() && !still.executable);
        // Leaving something out of ONE plan is not remembered: it is left alone for this plan only.
        fs::remove_file(root.join("switch/switch-sd-mgr/installed.json")).unwrap();
        let once = PlanOptions {
            leave_alone: vec!["atmosphere".into()],
            ..Default::default()
        };
        let (plan, _) = plan_for(&root, &card, &sources, &once).unwrap();
        let atmosphere = choice(&plan, "atmosphere");
        assert!(atmosphere.left_alone && !atmosphere.left_alone_saved && !atmosphere.selected);
        assert_eq!(step_ids(&plan), vec!["hekate"]);
        let status = status_of(&card, &latest((1, 12, 2), (6, 5, 5)));
        assert!(
            !status.start_up.atmosphere.left_alone,
            "a one-time choice is never written to the card"
        );
        let _ = fs::remove_dir_all(base);
    }

    fn official_latest() -> Latest {
        let mut latest = latest((1, 12, 2), (6, 5, 5));
        latest.official = Some(crate::core::careonline::OfficialFirmware {
            version: Hos(23, 5, 0),
            published: None,
            source: "test",
        });
        latest
    }

    fn emummc_plan_with(
        root: &Path,
        card: &Card,
        offer: &FirmwareOffer,
        sources: &FakeSources,
        options: &PlanOptions,
    ) -> Result<(CarePlan, SavedPlan), PlanRefusal> {
        let latest = official_latest();
        let status = crate::core::care::card_status_with_apps(
            card,
            "2026-12-02T10:00:00Z",
            &latest,
            &DeepRead {
                installed: Some(Hos(23, 3, 0)),
                installed_note: None,
                folder_version: None,
            },
            &AppsRead::none(),
        );
        let dirs = dirs_in(root.parent().unwrap());
        make_plan(
            &PlanContext {
                status: &status,
                firmware: Some(offer),
                starters: &[],
                source_defs: &[],
                catalogue: None,
                sources,
                online: latest.online.clone(),
                root,
                now: "2026-12-02T10:00:00Z",
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            options,
        )
    }

    #[test]
    fn the_system_software_pulls_in_the_start_up_files_it_needs_and_a_plan_that_cannot_is_refused_in_three_parts()
     {
        let base = temp("pull-in");
        let root = fake_card(&base);
        let card = emummc_card(&root);
        let zip = labfake::firmware_zip(&labfake::firmware_files(30, 1));
        let offer = fw_offer(&zip, Some(sha256_hex(&zip)));
        let sources = sources_with_releases(&ams_zip(), &hekate_zip());
        // The default plan has all three ticked: Atmosphere is locked to the firmware, Hekate is a choice of its own.
        let (plan, _) =
            emummc_plan_with(&root, &card, &offer, &sources, &PlanOptions::default()).unwrap();
        assert!(plan.refusals.is_empty(), "{:#?}", plan.refusals);
        assert!(plan.choices.iter().all(|c| c.selected));
        let atmosphere = choice(&plan, "atmosphere");
        assert!(atmosphere.locked && atmosphere.required_by == vec!["system_software".to_string()]);
        assert!(!choice(&plan, "hekate").locked);
        assert!(!choice(&plan, "system_software").locked);
        assert_eq!(step_ids(&plan).last(), Some(&"system_software"));
        // Only the firmware asked for: Atmosphere goes in FIRST with it, said in words, not silently.
        let named = PlanOptions {
            items: Some(vec![carefirmware::ITEM_ID.to_string()]),
            ..Default::default()
        };
        let (pulled, saved) = emummc_plan_with(&root, &card, &offer, &sources, &named).unwrap();
        assert!(pulled.refusals.is_empty(), "{:#?}", pulled.refusals);
        assert_eq!(
            step_ids(&pulled),
            vec!["themes", "atmosphere", "system_software"]
        );
        let step = pulled.steps.iter().find(|s| s.id == "atmosphere").unwrap();
        assert_eq!(step.required_by, vec!["system_software".to_string()]);
        assert!(
            step.why
                .as_deref()
                .is_some_and(|w| w.contains("goes in first"))
        );
        let first = choice(&pulled, "atmosphere");
        assert!(first.selected && first.locked);
        assert!(pulled.warnings.iter().any(|n| n.code == "startup_first"));
        assert!(!choice(&pulled, "hekate").selected);
        assert!(saved.items.iter().any(|i| i.id == "atmosphere"));
        // Atmosphere left alone: the combination is unsafe, so the plan is refused (never a blank screen, never half a plan).
        let blocked = PlanOptions {
            leave_alone: vec!["atmosphere".into()],
            ..named.clone()
        };
        let (refused, _) = emummc_plan_with(&root, &card, &offer, &sources, &blocked).unwrap();
        assert!(!refused.executable);
        let note = refused
            .refusals
            .iter()
            .find(|n| n.code == "update_startup_first")
            .expect("the refusal is surfaced");
        assert!(
            note.what_happened.contains("do not support")
                && !note.still_safe.is_empty()
                && !note.what_to_do.is_empty()
        );
        assert!(choice(&refused, "atmosphere").left_alone);
        // The firmware unticked: Atmosphere is free again.
        let free = PlanOptions {
            items: Some(vec!["atmosphere".into()]),
            ..Default::default()
        };
        let (plan, _) = emummc_plan_with(&root, &card, &offer, &sources, &free).unwrap();
        assert!(!choice(&plan, "atmosphere").locked);
        assert!(!choice(&plan, "system_software").selected);
        let _ = fs::remove_dir_all(base);
    }
}
