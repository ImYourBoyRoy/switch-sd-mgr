// ./src-tauri/src/core/careapps.rs
//! The apps of one card, read-only: what is installed (from the card's own files), what is the latest (the catalogue, else the app's
//! own release), and a plain state for each.
//! Operational Notes: phase 2 of docs/DESIGN_SD_CARE.md (the "Apps" group of My SD, sections 5.2, 9 and 10). The card is read, never
//! written, and the workspace manifest is never consulted. Evidence of an install, strongest first: this app's record of the card
//! (`switch/switch-sd-mgr/installed.json`), libget's records (`switch/.get`), an `.nro` or `.ovl` file at the catalogue's recorded
//! path or whose own name (the NACP inside it) is the app's, and the title id of a background module under `atmosphere/contents`.
//! The version comes from the same place (the record, libget, the NRO's NACP); a module with none says it cannot tell. The latest
//! version comes from the catalogue entry the starter was merged with, else from the app's own latest release (only fetched for the
//! apps found on a card). A state is `behind` only when the numbers prove it (`catalog::compare_versions`); anything different that
//! cannot be ordered is `different`, never "update ready". Files found under `switch/` that no entry claims are `by_hand`.
use super::cardfacts::ContentsFacts;
use super::cardrecord::{LibgetRead, RecordRead};
use super::careonline::{AppRelease, Latest};
use super::catalog::{self, AppEntry, VersionOrder};
use super::clock;
use super::nro_scanner;
use serde::Serialize;
use std::path::Path;

/// The most files looked at below `switch/`.
const MAX_NRO_FILES: usize = 600;
/// Entries that are shown elsewhere (the start-up files group), never as apps.
const START_UP_IDS: [&str; 2] = ["atmosphere", "hekate"];

/// Apps whose file on a card is not the one a list names, found by the file the project itself ships: the Ultrahand store entry points at its
/// companion `Ultrahand-Reload.nro`, not the `ovlmenu.ovl` overlay the version belongs to; the EdiZon overlay and `ftpd` ship under other names;
/// the ldn_mitm configuration *overlay* carries the module's version line (`1.22.x`), the configuration app has a number of its own; Breeze's
/// app is `Breeze.nro`, its background module has no version to read.
const KNOWN_FILES: [(&str, &str); 6] = [
    ("ultrahand_overlay", "switch/.overlays/ovlmenu.ovl"),
    ("edizon_overlay", "switch/.overlays/ovlEdiZon.ovl"),
    ("ldn_mitm", "switch/.overlays/ldnmitm_config.ovl"),
    ("ftpd_legacy", "switch/ftpd-classic.nro"),
    ("breeze_beta", "switch/breeze/Breeze.nro"),
    ("switch_nsp_forwarder", "switch/nsp-forwarder.nro"),
];

/// Files a known app ships next to its main one, which are not apps of their own: (path, id of the owning entry). A path ending in `/` is a folder
/// and everything below it. Claimed by the owner only when the owner is found on the card: Ultrahand's `Ultrahand-Reload.nro` is the store's name for
/// its companion app (the version belongs to the overlay), `ldnmitm_config.nro` is the configuration app of ldn_mitm, whose own version line is read
/// from its overlay (see [`KNOWN_FILES`]), and Breeze's package fills `switch/breeze/` (the Homebrew Menu, its helper programs and an older copy of
/// itself under `reeze/`) and ships `reboot_to_hekate.nro`. This is the fallback for a card with no remembered package file lists; with them,
/// `carecontent::refine_apps` claims the files of every remembered version of an installed app.
const COMPANIONS: [(&str, &str); 4] = [
    (
        "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
        "ultrahand_overlay",
    ),
    ("switch/ldnmitm_config/ldnmitm_config.nro", "ldn_mitm"),
    ("switch/breeze/", "breeze_beta"),
    ("switch/reboot_to_hekate.nro", "breeze_beta"),
];

/// The files (a path ending in `/` is a folder) a known app ships next to its main one: [`COMPANIONS`] for `id`. The removal of an app takes these
/// off with it, because they are not an app of their own (`careremove`).
pub(crate) fn companions_of(id: &str) -> Vec<&'static str> {
    COMPANIONS
        .iter()
        .filter(|(_, owner)| owner.eq_ignore_ascii_case(id))
        .map(|(path, _)| *path)
        .collect()
}

/// One `.nro` or `.ovl` found on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NroOnCard {
    /// Below the card root, with `/`.
    pub path: String,
    /// The name inside the file (NACP), else None.
    pub title: Option<String>,
    pub author: Option<String>,
    pub version: Option<String>,
}

/// What the scan of `switch/` found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NroScan {
    pub files: Vec<NroOnCard>,
    /// The boot payloads (`bootloader/payloads/*.bin`): a payload is a program the console's RCM mode starts, with no name or version label
    /// inside it to read, so only its file name says what it is (see [`found_payload`]).
    pub payloads: Vec<NroOnCard>,
    /// More files than the limit were there; the rest were not looked at.
    pub truncated: bool,
}

/// The most boot payloads looked at.
const MAX_PAYLOADS: usize = 200;

/// A boot payload: a `.bin` file in the Hekate boot menu's payload folder.
pub(crate) fn is_payload_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("bootloader/payloads/") && lower.ends_with(".bin")
}

/// Lists `bootloader/payloads/*.bin` (that folder only, by file name): nothing is read from inside the files.
fn scan_payloads(root: &Path) -> Vec<NroOnCard> {
    let Ok(entries) = std::fs::read_dir(root.join("bootloader").join("payloads")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.to_ascii_lowercase().ends_with(".bin"))
        .collect();
    names.sort();
    names.truncate(MAX_PAYLOADS);
    names
        .into_iter()
        .map(|name| NroOnCard {
            path: format!("bootloader/payloads/{name}"),
            title: None,
            author: None,
            version: None,
        })
        .collect()
}

/// Looks at every `.nro` and `.ovl` below `switch/` (to four levels) and reads the name and version each says it has.
/// Read-only: a listing and a few small reads per file. `on_file` is told after each file (for a progress line).
pub fn scan_nros(root: &Path, on_file: &mut dyn FnMut(usize)) -> NroScan {
    let base = root.join("switch");
    let mut scan = NroScan {
        payloads: scan_payloads(root),
        ..NroScan::default()
    };
    if !base.is_dir() {
        return scan;
    }
    let walker = walkdir::WalkDir::new(&base)
        .max_depth(4)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        // libget's own folder holds records, not apps.
        .filter_entry(|e| e.file_name() != ".get");
    for entry in walker.filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext != "nro" && ext != "ovl" {
            continue;
        }
        if scan.files.len() >= MAX_NRO_FILES {
            scan.truncated = true;
            break;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        // A file that is not a readable NRO still counts as an app file (by its name), with nothing read from inside.
        let info = nro_scanner::read_nro(path, false).unwrap_or_default();
        scan.files.push(NroOnCard {
            path: relative,
            title: info.title,
            author: info.author,
            version: info.version,
        });
        on_file(scan.files.len());
    }
    scan
}

// ---------------------------------------------------------------------------------------------
// The status

/// Where the version on the card was read.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InstalledApp {
    pub version: Option<String>,
    /// `record` (this app's record of the card), `libget` (the Homebrew App Store's), `nro` (the file's own NACP) or `title_id`
    /// (a background module found by its id: no version is readable) or `toolbox` (a background module whose `toolbox.json` states its version) or `file_name` (an unreadable file found by its name), or `files`
    /// (no label said, but every file of one remembered package version is on the card byte for byte: set by `carecontent::refine_apps`).
    pub read_from: &'static str,
    /// The main file below the card root.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LatestApp {
    pub version: String,
    /// `appstore` or `github`.
    pub from: &'static str,
    /// The store's date for it or the release's, when known.
    pub updated: Option<String>,
}

/// Where an item came from (a starter entry, the store, the card's own record).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppOrigin {
    /// `builtin` (the reviewed starter list), `appstore`, `github`, `file`.
    pub kind: &'static str,
    pub name: Option<String>,
}

/// The icon to ask for with `icon_get`: the app's own file first, then the catalogue's picture, then a letter.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppIcon {
    /// `nro` (read from the file on the card: `path`), `catalog` (the store's picture: `name`) or `monogram`.
    pub kind: &'static str,
    pub path: Option<String>,
    pub name: Option<String>,
    pub letter: String,
}

/// The plain reason a state is what it is.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppReason {
    /// A stable word: `up_to_date`, `update_ready`, `not_on_card`, `newer_than_list`, `version_differs`, `version_unreadable`,
    /// `latest_unknown`, `by_hand`; set later by the content proof (`carecontent::refine_apps`): `files_identical`, `files_differ`,
    /// `different_build`, `comes_with` (a bundled module that follows the app it ships with).
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppItem {
    pub id: String,
    pub name: String,
    pub summary: Option<String>,
    pub category: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub project_url: Option<String>,
    /// `app` (a program in the Homebrew Menu), `overlay` (a Tesla overlay), `module` (a background module), `payload` (a boot payload: a `.bin`
    /// the console's RCM mode starts, found in `bootloader/payloads/`).
    pub kind: &'static str,
    /// `current`, `behind`, `not_installed`, `different` (the versions differ and cannot be ordered), `version_unknown`
    /// (installed, its version cannot be read), `latest_unknown` (installed, nothing to compare with), `ahead` (newer than the
    /// list) or `by_hand` (found on the card, not in any list).
    pub status: &'static str,
    pub installed: Option<InstalledApp>,
    pub latest: Option<LatestApp>,
    /// Every origin this app can come from, preferred first.
    pub origins: Vec<AppOrigin>,
    /// `record` or `libget` when the card's own records know it, else None.
    pub tracked_by: Option<&'static str>,
    /// It is in the reviewed starter list (the owner's recommended apps).
    pub recommended: bool,
    /// The card's record says "leave this one alone": it is not counted as behind (`counts.left_alone`) and "make this card current" skips it.
    pub left_alone: bool,
    pub icon: AppIcon,
    pub reason: AppReason,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct AppCounts {
    pub current: usize,
    pub behind: usize,
    pub not_installed: usize,
    /// `different`, `version_unknown`, `latest_unknown`.
    pub unknown: usize,
    pub ahead: usize,
    pub by_hand: usize,
    /// Apps behind that the person said to leave alone (not counted in `behind`).
    pub left_alone: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CatalogueInfo {
    /// The catalogue was read (now, or from the last good copy).
    pub available: bool,
    /// `appstore` or `mirror`.
    pub from: Option<&'static str>,
    pub packages: usize,
}

/// The "Apps" group of a card's status.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppsStatus {
    /// `ok`, or `not_read` (the card's files could not be read: nothing is claimed).
    pub state: &'static str,
    pub catalogue: CatalogueInfo,
    pub counts: AppCounts,
    /// More app files than the limit were on the card.
    pub truncated: bool,
    pub items: Vec<AppItem>,
}

impl CatalogueInfo {
    pub fn of(latest: &Latest) -> Self {
        Self {
            available: latest.catalogue.is_some(),
            from: latest.catalogue_from,
            packages: latest.catalogue.as_ref().map_or(0, |c| c.packages.len()),
        }
    }
}

impl AppsStatus {
    pub fn not_read(catalogue: CatalogueInfo) -> Self {
        Self {
            state: "not_read",
            catalogue,
            counts: AppCounts::default(),
            truncated: false,
            items: Vec::new(),
        }
    }
}

/// What the status of the apps is built from.
pub struct AppsInput<'a> {
    pub entries: &'a [AppEntry],
    pub nros: &'a NroScan,
    pub contents: Option<&'a ContentsFacts>,
    pub record: &'a RecordRead,
    pub libget: &'a LibgetRead,
    pub latest: &'a Latest,
    /// Treat every entry as not installed (a blank card: the starter list is what it could get).
    pub blank: bool,
}

/// How many second opinions one look asks for at most (see [`repos_to_check`]); the cache answers repeats, and the rest wait for the next look.
const MAX_SECOND_OPINIONS: usize = 8;

/// The GitHub repository an entry's releases are read from, in lower case: the starter list's own, else the one its store page points at.
fn release_repo(entry: &AppEntry) -> Option<String> {
    entry.repo().map(str::to_ascii_lowercase).or_else(|| {
        entry
            .package
            .as_ref()
            .and_then(|p| p.url.as_deref())
            .and_then(catalog::github_repo_of)
    })
}

/// The repository of the app's maintained fork (its `alt_source`), in lower case: its releases are asked too, so the newest version named
/// here is the one the plan would install.
fn alt_release_repo(entry: &AppEntry) -> Option<String> {
    entry
        .starter
        .as_ref()
        .and_then(|s| s.alt_repo.as_deref())
        .map(str::to_ascii_lowercase)
}

/// The app's newest release across its own project and its fork, by the same rule the plan uses ([`crate::core::downloader::alt_release_wins`]).
fn newest_release<'a>(
    entry: &AppEntry,
    releases: &'a std::collections::BTreeMap<String, AppRelease>,
) -> Option<&'a AppRelease> {
    let primary = release_repo(entry).and_then(|repo| releases.get(&repo));
    let alt = alt_release_repo(entry).and_then(|repo| releases.get(&repo));
    match (primary, alt) {
        (Some(p), Some(a)) => {
            let date = |r: &AppRelease| r.published.as_deref().and_then(clock::parse_rfc3339);
            if crate::core::downloader::alt_release_wins(&p.tag, date(p), &a.tag, date(a)) {
                Some(a)
            } else {
                Some(p)
            }
        }
        (Some(p), None) => Some(p),
        (None, a) => a,
    }
}

/// The version a background module found by title id states in its own `toolbox.json` (most modules say none).
fn module_version(entry: &AppEntry, contents: Option<&ContentsFacts>) -> Option<String> {
    let ids = entry.starter.as_ref().map(|s| &s.title_ids)?;
    contents?
        .sysmodules
        .iter()
        .find(|m| ids.iter().any(|id| id.eq_ignore_ascii_case(&m.title_id)))
        .and_then(|m| m.version.clone())
}

/// The repositories whose latest release should be asked for, in lower case, without repeats: the installed apps the catalogue does not carry (the
/// catalogue's own version is used for the rest), and, as a second opinion, the installed apps whose file says a version *newer* than the store's list
/// (a store entry can be years behind its project: `1.5.3` on the card, `1.3.1` listed). Only the card's own `.nro`/`.ovl` version is known at
/// this point (it is asked before the status is built), so the apps whose version comes from another record are not second-guessed; at most
/// [`MAX_SECOND_OPINIONS`] such repositories are asked, never one for an app that is not ahead.
pub fn repos_to_check(
    entries: &[AppEntry],
    nros: &NroScan,
    contents: Option<&ContentsFacts>,
) -> Vec<String> {
    let mut repos = Vec::new();
    let mut second = Vec::new();
    for entry in entries {
        if START_UP_IDS.contains(&entry.id.as_str()) {
            continue;
        }
        let Some(repo) = release_repo(entry) else {
            continue;
        };
        let Some(found) = found_on_card(entry, nros, contents)
            .or_else(|| found_payload(entry, nros, &[], false))
            .or_else(|| found_payload(entry, nros, &[], true))
        else {
            continue;
        };
        match &entry.package {
            None => {
                if let Some(alt) = alt_release_repo(entry)
                    && !repos.contains(&alt)
                {
                    repos.push(alt);
                }
                if !repos.contains(&repo) {
                    repos.push(repo);
                }
            }
            Some(package) => {
                // The card's version: the file's own, or the one a background module states in its `toolbox.json`. A card ahead of the store asks the
                // starter's own repository, which is how a different build of the same module (the store lists another project's) gets its own newest version.
                let have = found.nro.and_then(|n| n.version.clone()).or_else(|| {
                    found
                        .module
                        .then(|| module_version(entry, contents))
                        .flatten()
                });
                let ahead = have.is_some_and(|have| {
                    catalog::compare_versions(&have, &package.version) == VersionOrder::Newer
                });
                // A module the store lists under another project's name (the store's `sys-ftpd` is not the starter's `cathery/sys-ftpd`) takes its
                // newest version from its own project whatever the card says, so that project is asked too.
                let ahead = ahead || entry.store_lists_another_project();
                if ahead && !second.contains(&repo) && second.len() < MAX_SECOND_OPINIONS {
                    if let Some(alt) = alt_release_repo(entry)
                        && !second.contains(&alt)
                    {
                        second.push(alt);
                    }
                    second.push(repo);
                }
            }
        }
    }
    for repo in second {
        if !repos.contains(&repo) {
            repos.push(repo);
        }
    }
    repos
}

fn is_overlay(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".ovl")
}

/// How an entry was found on the card.
struct Found<'a> {
    nro: Option<&'a NroOnCard>,
    module: bool,
}

/// The names an entry is known by, squashed, for matching an NRO's own name.
fn names_of(entry: &AppEntry) -> Vec<String> {
    let mut names = vec![catalog::squash(&entry.id), catalog::squash(&entry.name)];
    if let Some(package) = &entry.package {
        names.push(catalog::squash(&package.name));
        names.push(catalog::squash(&package.title));
    }
    if let Some(starter) = &entry.starter {
        for repo in [&starter.repo, &starter.alt_repo].into_iter().flatten() {
            if let Some((_, name)) = repo.split_once('/') {
                names.push(catalog::squash(name));
            }
        }
    }
    names.retain(|n| n.len() >= 3);
    names.sort();
    names.dedup();
    names
}

/// Whether a file's own name can be this app's: its NACP title or its file name equals or contains one of the app's names (or the reverse), or it has
/// no readable title. A file that names itself as something else is not this app, whatever a catalogue says about where the app's files go.
fn names_fit(names: &[String], nro: &NroOnCard) -> bool {
    let Some(title) = nro.title.as_deref().map(catalog::squash) else {
        return true;
    };
    let stem = Path::new(&nro.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(catalog::squash)
        .unwrap_or_default();
    let close = |a: &str, b: &str| a.len() >= 3 && b.len() >= 3 && (a.contains(b) || b.contains(a));
    names.iter().any(|n| close(n, &title) || close(n, &stem))
}

fn found_on_card<'a>(
    entry: &AppEntry,
    nros: &'a NroScan,
    contents: Option<&ContentsFacts>,
) -> Option<Found<'a>> {
    if let Some((_, path)) = KNOWN_FILES.iter().find(|(id, _)| *id == entry.id)
        && let Some(nro) = nros
            .files
            .iter()
            .find(|n| n.path.eq_ignore_ascii_case(path))
    {
        return Some(Found {
            nro: Some(nro),
            module: false,
        });
    }
    let names = names_of(entry);
    // The catalogue says where the main file goes: the strongest evidence a file belongs to this app, unless the file says it is another program
    // (a store package may list a bundled file as its binary: EdiZon-SE's is `switch/breeze/reeze/hbmenu.nro`, which is the Homebrew Menu).
    if let Some(binary) = entry.package.as_ref().and_then(|p| p.binary.as_deref())
        && let Some(nro) = nros
            .files
            .iter()
            .find(|n| n.path.eq_ignore_ascii_case(binary))
        && names_fit(&names, nro)
    {
        return Some(Found {
            nro: Some(nro),
            module: false,
        });
    }
    // An app and an overlay are different things: when the catalogue says the app's main file is an app (or an overlay), a file of the other kind with a
    // similar name is another program (EdiZon-SE is an app; `ovlEdiZon.ovl` is the separate EdiZon overlay).
    let wanted_ext = entry
        .package
        .as_ref()
        .and_then(|p| p.binary.as_deref())
        .and_then(|b| Path::new(b).extension())
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| e == "nro" || e == "ovl");
    let by_name = nros.files.iter().find(|n| {
        let same_kind = wanted_ext
            .as_deref()
            .is_none_or(|e| n.path.to_ascii_lowercase().ends_with(&format!(".{e}")));
        let stem = Path::new(&n.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(catalog::squash)
            .unwrap_or_default();
        same_kind
            && (n
                .title
                .as_deref()
                .map(catalog::squash)
                .is_some_and(|t| names.contains(&t))
                || names.contains(&stem))
    });
    if let Some(nro) = by_name {
        return Some(Found {
            nro: Some(nro),
            module: false,
        });
    }
    let ids = entry.starter.as_ref().map(|s| &s.title_ids)?;
    let module = contents.is_some_and(|c| {
        ids.iter().any(|id| {
            c.sysmodules
                .iter()
                .any(|m| m.title_id.eq_ignore_ascii_case(id))
        })
    });
    module.then_some(Found {
        nro: None,
        module: true,
    })
}

/// The second look, for an app no exact rule found: a file nobody else claimed whose own title or file name contains the app's name (or the
/// reverse), when both are long enough (seven letters) not to be a coincidence (`NSP Forwarder Generator` is `switch-nsp-forwarder`). An app and an
/// overlay stay apart, as in [`found_on_card`].
fn found_loosely<'a>(entry: &AppEntry, nros: &'a NroScan, claimed: &[String]) -> Option<Found<'a>> {
    let names = names_of(entry);
    let wanted_ext = entry
        .package
        .as_ref()
        .and_then(|p| p.binary.as_deref())
        .and_then(|b| Path::new(b).extension())
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| e == "nro" || e == "ovl");
    let close = |a: &str, b: &str| a.len() >= 7 && b.len() >= 7 && (a.contains(b) || b.contains(a));
    nros.files
        .iter()
        .find(|n| {
            let lower = n.path.to_ascii_lowercase();
            if claimed.contains(&lower)
                || wanted_ext
                    .as_deref()
                    .is_some_and(|e| !lower.ends_with(&format!(".{e}")))
            {
                return false;
            }
            let title = n.title.as_deref().map(catalog::squash).unwrap_or_default();
            let stem = Path::new(&n.path)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(catalog::squash)
                .unwrap_or_default();
            names
                .iter()
                .any(|name| close(name, &title) || close(name, &stem))
        })
        .map(|nro| Found {
            nro: Some(nro),
            module: false,
        })
}

/// File names in the payload folder that are never an app of the catalogue: Atmosphere's and Hekate's own payloads and the restart copy, and the
/// updater programs that ship next to an app (`ultrahand_updater.bin` is not the Ultrahand overlay).
const NOT_AN_APP_PAYLOAD: [&str; 4] = ["fusee", "payload", "update", "rebootpayload"];

/// An app that is a boot payload (a `.bin` the console's RCM mode starts, kept in `bootloader/payloads/`), found by its file name, because nothing
/// inside such a file names it. Only apps that can be one are looked at: not Atmosphere or Hekate, not an app whose main file the catalogue says is
/// an app or an overlay (or one this app knows by its file), and not a background module (it has title ids). `exact`: the file's name, letters
/// and digits only, is one of the app's names (`TegraExplorer-Ext` is the alternative build the starter list names). Otherwise (`loose`, run after
/// every exact rule, for a file nobody claimed) a name contains the other when both are long enough (seven letters) not to be a coincidence. A
/// file is never taken by two apps: `claimed` holds the paths already taken.
fn found_payload<'a>(
    entry: &AppEntry,
    nros: &'a NroScan,
    claimed: &[String],
    loose: bool,
) -> Option<Found<'a>> {
    if START_UP_IDS.contains(&entry.id.as_str())
        || KNOWN_FILES.iter().any(|(id, _)| *id == entry.id)
        || entry
            .starter
            .as_ref()
            .is_some_and(|s| !s.title_ids.is_empty())
    {
        return None;
    }
    let binary_ext = entry
        .package
        .as_ref()
        .and_then(|p| p.binary.as_deref())
        .and_then(|b| Path::new(b).extension())
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(binary_ext.as_deref(), Some("nro" | "ovl")) {
        return None;
    }
    let names = names_of(entry);
    let close = |a: &str, b: &str| a.len() >= 7 && b.len() >= 7 && (a.contains(b) || b.contains(a));
    nros.payloads
        .iter()
        .find(|n| {
            if claimed.contains(&n.path.to_ascii_lowercase()) {
                return false;
            }
            let stem = Path::new(&n.path)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(catalog::squash)
                .unwrap_or_default();
            if stem.is_empty()
                || NOT_AN_APP_PAYLOAD.contains(&stem.as_str())
                || stem.contains("updater")
            {
                return false;
            }
            if loose {
                names.iter().any(|name| close(name, &stem))
            } else {
                names.contains(&stem)
            }
        })
        .map(|nro| Found {
            nro: Some(nro),
            module: false,
        })
}

fn kind_of(entry: &AppEntry, found: Option<&Found>) -> &'static str {
    match found {
        Some(Found { nro: Some(nro), .. }) if is_payload_path(&nro.path) => "payload",
        Some(Found { nro: Some(nro), .. }) if is_overlay(&nro.path) => "overlay",
        Some(Found { nro: Some(_), .. }) => "app",
        Some(Found { module: true, .. }) => "module",
        _ => {
            let binary = entry
                .package
                .as_ref()
                .and_then(|p| p.binary.as_deref())
                .unwrap_or("");
            if is_overlay(binary) {
                "overlay"
            } else if entry
                .starter
                .as_ref()
                .is_some_and(|s| !s.title_ids.is_empty())
            {
                "module"
            } else {
                "app"
            }
        }
    }
}

fn rank(status: &str) -> u8 {
    match status {
        "different" | "version_unknown" => 0,
        "behind" => 1,
        "ahead" | "latest_unknown" => 2,
        "not_installed" => 3,
        "current" => 4,
        _ => 5,
    }
}

/// The status of every app of the list and every app file found on the card. Pure: files were read by [`scan_nros`] and the
/// readers of the card's records; nothing here touches the card or the network.
pub fn apps_status(input: &AppsInput<'_>) -> AppsStatus {
    let catalogue = CatalogueInfo::of(input.latest);
    let mut claimed: Vec<String> = Vec::new();
    let mut items = Vec::new();
    // Every exact rule runs first for every app, so a loose guess never takes a file another app is named for.
    let skip = |entry: &AppEntry| input.blank || START_UP_IDS.contains(&entry.id.as_str());
    let mut founds: Vec<Option<Found>> = input
        .entries
        .iter()
        .map(|entry| {
            (!skip(entry))
                .then(|| found_on_card(entry, input.nros, input.contents))
                .flatten()
        })
        .collect();
    for found in founds.iter().flatten() {
        if let Some(nro) = found.nro {
            claimed.push(nro.path.to_ascii_lowercase());
        }
    }
    // A companion file belongs to the app that ships it, once that app is on the card, so it is not listed again as an app of the owner's own.
    for nro in &input.nros.files {
        let lower = nro.path.to_ascii_lowercase();
        if claimed.contains(&lower) {
            continue;
        }
        let owned = COMPANIONS.iter().any(|(companion, owner)| {
            let companion = companion.to_ascii_lowercase();
            let hit = if companion.ends_with('/') {
                lower.starts_with(&companion)
            } else {
                lower == companion
            };
            hit && input
                .entries
                .iter()
                .zip(&founds)
                .any(|(entry, found)| entry.id == *owner && found.is_some())
        });
        if owned {
            claimed.push(lower);
        }
    }
    // A boot payload is named only by its file name: the exact names first, for every app, before any loose guess.
    for (entry, found) in input.entries.iter().zip(founds.iter_mut()) {
        if found.is_none() && !skip(entry) {
            *found = found_payload(entry, input.nros, &claimed, false);
            if let Some(nro) = found.as_ref().and_then(|f| f.nro) {
                claimed.push(nro.path.to_ascii_lowercase());
            }
        }
    }
    for (entry, found) in input.entries.iter().zip(founds.iter_mut()) {
        if found.is_none() && !skip(entry) {
            *found = found_loosely(entry, input.nros, &claimed)
                .or_else(|| found_payload(entry, input.nros, &claimed, true));
            if let Some(nro) = found.as_ref().and_then(|f| f.nro) {
                claimed.push(nro.path.to_ascii_lowercase());
            }
        }
    }
    for (entry, found) in input.entries.iter().zip(founds) {
        if START_UP_IDS.contains(&entry.id.as_str()) {
            continue;
        }
        let record_item = input
            .record
            .items
            .iter()
            .find(|r| r.id.eq_ignore_ascii_case(&entry.id));
        let libget_item = entry.package.as_ref().and_then(|p| {
            input
                .libget
                .packages
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(&p.name))
        });
        let installed_any =
            !input.blank && (found.is_some() || record_item.is_some() || libget_item.is_some());
        let tracked_by = if installed_any && record_item.is_some() {
            Some("record")
        } else if installed_any && libget_item.is_some() {
            Some("libget")
        } else {
            None
        };
        let installed = installed_any.then(|| {
            let nro = found.as_ref().and_then(|f| f.nro);
            let (version, read_from) = if let Some(v) = record_item.and_then(|r| r.version.clone())
            {
                (Some(v), "record")
            } else if let Some(v) = libget_item.and_then(|l| l.version.clone()) {
                (Some(v), "libget")
            } else if let Some(v) = nro.and_then(|n| n.version.clone()) {
                (Some(v), "nro")
            } else if let Some(v) = found
                .as_ref()
                .filter(|f| f.module)
                .and_then(|_| module_version(entry, input.contents))
            {
                (Some(v), "toolbox")
            } else if let Some(n) = nro {
                // A boot payload has no label at all: it was found by its file name.
                (
                    None,
                    if is_payload_path(&n.path) {
                        "file_name"
                    } else {
                        "nro"
                    },
                )
            } else {
                (None, "title_id")
            };
            InstalledApp {
                version,
                read_from,
                path: nro.map(|n| n.path.clone()),
            }
        });
        // The newest version: the store's entry, else the app's own latest release.
        let from_release = || {
            newest_release(entry, &input.latest.app_releases).map(|r| LatestApp {
                version: r.tag.clone(),
                from: "github",
                updated: r.published.clone(),
            })
        };
        let from_store = entry
            .package
            .as_ref()
            .filter(|_| input.latest.catalogue.is_some())
            .map(|p| LatestApp {
                version: p.version.clone(),
                from: "appstore",
                updated: p.updated.clone(),
            });
        // A second opinion, only when the card is ahead of the store's list: the app's own newest release, if that is newer than the store's.
        let card_ahead_of_store = |store: &LatestApp| {
            installed
                .as_ref()
                .and_then(|i| i.version.as_deref())
                .is_some_and(|have| {
                    catalog::compare_versions(have, &store.version) == VersionOrder::Newer
                })
        };
        let latest = match from_store {
            // The store lists another project's package under this module's name (see `AppEntry::store_lists_another_project`): its version
            // is not this module's, and its package can be a different packaging (a Hekate `.kip`). The module's own newest release is the
            // newest version whenever it is known; the plan then also checks the package's layout (`carecontent::store_package_fit`).
            Some(store) if entry.store_lists_another_project() => {
                Some(from_release().unwrap_or(store))
            }
            Some(store) if card_ahead_of_store(&store) => match from_release() {
                Some(release)
                    if catalog::compare_versions(&store.version, &release.version)
                        == VersionOrder::Older =>
                {
                    Some(release)
                }
                _ => Some(store),
            },
            Some(store) => Some(store),
            None => from_release(),
        };
        let (status, reason) = judge(&entry.name, installed.as_ref(), latest.as_ref());
        let kind = kind_of(entry, found.as_ref());
        let icon = match (&installed, entry.package.as_ref()) {
            (Some(i), _)
                if i.path.as_deref().is_some_and(|p| !is_payload_path(p))
                    && i.read_from != "title_id" =>
            {
                AppIcon {
                    kind: "nro",
                    path: i.path.clone(),
                    name: entry.package.as_ref().map(|p| p.name.clone()),
                    letter: catalog::monogram(&entry.name),
                }
            }
            (_, Some(package)) => AppIcon {
                kind: "catalog",
                path: None,
                name: Some(package.name.clone()),
                letter: catalog::monogram(&entry.name),
            },
            _ => AppIcon {
                kind: "monogram",
                path: None,
                name: None,
                letter: catalog::monogram(&entry.name),
            },
        };
        items.push(AppItem {
            id: entry.id.clone(),
            name: entry.name.clone(),
            summary: entry.summary.clone(),
            category: entry.category.clone(),
            author: entry.author.clone(),
            license: entry.license.clone(),
            project_url: entry.project_url.clone(),
            kind,
            status,
            installed,
            latest,
            origins: entry
                .origins()
                .into_iter()
                .map(|(kind, name)| AppOrigin { kind, name })
                .collect(),
            tracked_by,
            recommended: entry.starter.is_some(),
            left_alone: record_item.is_some_and(|r| r.left_alone),
            icon,
            reason,
        });
    }
    // Catalogue apps the starter list does not carry but whose main file is on the card.
    if !input.blank
        && let Some(catalogue) = &input.latest.catalogue
    {
        for package in &catalogue.packages {
            let Some(binary) = package.binary.as_deref() else {
                continue;
            };
            let Some(nro) = input
                .nros
                .files
                .iter()
                .find(|n| n.path.eq_ignore_ascii_case(binary))
            else {
                continue;
            };
            if claimed.contains(&nro.path.to_ascii_lowercase()) {
                continue;
            }
            // A file that names itself as another program is not this package's, whatever the store lists as its binary.
            if !names_fit(
                &[
                    catalog::squash(&package.name),
                    catalog::squash(&package.title),
                ],
                nro,
            ) {
                continue;
            }
            // The entry a package is on its own (no starter claimed it).
            if input.entries.iter().any(|e| {
                e.package
                    .as_ref()
                    .is_some_and(|p| p.name.eq_ignore_ascii_case(&package.name))
            }) {
                continue;
            }
            claimed.push(nro.path.to_ascii_lowercase());
            let name = catalog::clean_name(&package.title);
            let installed = InstalledApp {
                version: nro.version.clone(),
                read_from: "nro",
                path: Some(nro.path.clone()),
            };
            let latest = LatestApp {
                version: package.version.clone(),
                from: "appstore",
                updated: package.updated.clone(),
            };
            let (status, reason) = judge(&name, Some(&installed), Some(&latest));
            items.push(AppItem {
                id: catalog::package_id(&package.name),
                name: name.clone(),
                summary: package.summary.clone(),
                category: package.category.clone(),
                author: package.author.clone(),
                license: package.license.clone(),
                project_url: package.url.clone(),
                kind: if is_overlay(&nro.path) {
                    "overlay"
                } else {
                    "app"
                },
                status,
                installed: Some(installed),
                latest: Some(latest),
                origins: vec![AppOrigin {
                    kind: "appstore",
                    name: Some(package.name.clone()),
                }],
                tracked_by: input
                    .libget
                    .packages
                    .iter()
                    .any(|l| l.name.eq_ignore_ascii_case(&package.name))
                    .then_some("libget"),
                recommended: false,
                left_alone: false,
                icon: AppIcon {
                    kind: "nro",
                    path: Some(nro.path.clone()),
                    name: Some(package.name.clone()),
                    letter: catalog::monogram(&name),
                },
                reason,
            });
        }
    }
    // Whatever is left under `switch/` was put there by hand.
    if !input.blank {
        for nro in &input.nros.files {
            if claimed.contains(&nro.path.to_ascii_lowercase()) {
                continue;
            }
            let stem = Path::new(&nro.path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("app")
                .to_string();
            let name = nro
                .title
                .clone()
                .map(|t| catalog::clean_name(&t))
                .filter(|t| !t.is_empty())
                .unwrap_or(stem);
            items.push(AppItem {
                id: format!("file:{}", nro.path),
                name: name.clone(),
                summary: nro.author.clone().map(|a| format!("by {a}")),
                category: None,
                author: nro.author.clone(),
                license: None,
                project_url: None,
                kind: if is_overlay(&nro.path) { "overlay" } else { "app" },
                status: "by_hand",
                installed: Some(InstalledApp {
                    version: nro.version.clone(),
                    read_from: if nro.title.is_some() { "nro" } else { "file_name" },
                    path: Some(nro.path.clone()),
                }),
                latest: None,
                origins: vec![AppOrigin { kind: "file", name: None }],
                tracked_by: None,
                recommended: false,
                left_alone: false,
                icon: AppIcon {
                    kind: "nro",
                    path: Some(nro.path.clone()),
                    name: None,
                    letter: catalog::monogram(&name),
                },
                reason: AppReason {
                    code: "by_hand",
                    message: format!("{name} is on the card, but it is not in any list this app knows, so it cannot say if it is current."),
                },
            });
        }
    }
    items.sort_by_key(|i| rank(i.status));
    let mut counts = AppCounts::default();
    for item in &items {
        match item.status {
            "current" => counts.current += 1,
            "behind" if item.left_alone => counts.left_alone += 1,
            "behind" => counts.behind += 1,
            "not_installed" => counts.not_installed += 1,
            "ahead" => counts.ahead += 1,
            "by_hand" => counts.by_hand += 1,
            _ => counts.unknown += 1,
        }
    }
    AppsStatus {
        state: "ok",
        catalogue,
        counts,
        truncated: input.nros.truncated,
        items,
    }
}

/// The state of one app and the plain reason.
pub(crate) fn judge(
    name: &str,
    installed: Option<&InstalledApp>,
    latest: Option<&LatestApp>,
) -> (&'static str, AppReason) {
    let reason = |code: &'static str, message: String| AppReason { code, message };
    let Some(installed) = installed else {
        return (
            "not_installed",
            reason("not_on_card", format!("{name} is not on this card.")),
        );
    };
    let (Some(have), Some(newest)) = (installed.version.as_deref(), latest) else {
        return match (installed.version.as_deref(), latest) {
            (None, _) => (
                "version_unknown",
                reason(
                    "version_unreadable",
                    if installed.read_from == "title_id" {
                        format!(
                            "{name} is on the card as a background module. A module has no version label to read, so its version cannot be told from its files."
                        )
                    } else if installed.path.as_deref().is_some_and(is_payload_path) {
                        format!(
                            "{name} is on the card as a boot payload (a .bin file in the boot menu's payload folder). A payload has no version label to read, so its version cannot be told from its file."
                        )
                    } else {
                        format!(
                            "{name} is on the card, but its version cannot be read from its files."
                        )
                    },
                ),
            ),
            (Some(have), None) => (
                "latest_unknown",
                reason(
                    "latest_unknown",
                    format!(
                        "{name} {have} is on the card; the newest version was not checked, so it cannot be compared."
                    ),
                ),
            ),
            _ => unreachable!("both versions are known in the other arm"),
        };
    };
    match catalog::compare_versions(have, &newest.version) {
        VersionOrder::Same => (
            "current",
            reason(
                "up_to_date",
                format!("{name} {have} is the newest version."),
            ),
        ),
        VersionOrder::Older => (
            "behind",
            reason(
                "update_ready",
                format!(
                    "{name} is {have} on the card; {} is the newest.",
                    newest.version
                ),
            ),
        ),
        // A later build of the same version (`3.2.1-2` where the list says `3.2.1`) is that version: nothing newer exists to know about.
        VersionOrder::Newer if catalog::is_later_build_of(have, &newest.version) => (
            "current",
            reason(
                "up_to_date",
                format!(
                    "{name} {have} is the newest version: a later build of {}.",
                    newest.version
                ),
            ),
        ),
        VersionOrder::Newer => (
            "ahead",
            reason(
                "newer_than_list",
                // Say which list: the store's, or the releases the app's own project has published (a card can be ahead of both).
                if newest.from == "github" {
                    format!(
                        "{name} {have} is newer than the newest release its project has published ({}).",
                        newest.version
                    )
                } else {
                    format!(
                        "{name} {have} is newer than the newest version in the list ({}).",
                        newest.version
                    )
                },
            ),
        ),
        VersionOrder::Unknown => (
            "different",
            reason(
                "version_differs",
                format!(
                    "{name} is {have} on the card and {} in the list; they cannot be ordered, so this app does not claim either is newer.",
                    newest.version
                ),
            ),
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::cardfacts::SysmoduleFact;
    use crate::core::cardrecord::{LibgetPackage, Origin, RecordSummary};
    use crate::core::careonline::{AppRelease, OnlineState};
    use crate::core::catalog::{Catalogue, parse_repo, starters_from};
    use crate::core::downloader::Source;
    use std::collections::BTreeMap;

    /// An NRO with a NACP naming `title`, `author` and `version` (the layout `read_nro` reads: header, ASET, a 0x4000-byte NACP).
    pub(crate) fn nro_bytes(title: &str, author: &str, version: &str) -> Vec<u8> {
        let mut file = vec![0u8; 0x80];
        file[0x10..0x14].copy_from_slice(b"NRO0");
        file[0x18..0x1C].copy_from_slice(&0x80u32.to_le_bytes());
        let mut aset = vec![0u8; 0x38];
        aset[0..4].copy_from_slice(b"ASET");
        // No icon; the NACP follows the ASET header.
        aset[0x18..0x20].copy_from_slice(&0x38u64.to_le_bytes());
        aset[0x20..0x28].copy_from_slice(&0x4000u64.to_le_bytes());
        let mut nacp = vec![0u8; 0x4000];
        nacp[..title.len()].copy_from_slice(title.as_bytes());
        nacp[0x200..0x200 + author.len()].copy_from_slice(author.as_bytes());
        nacp[0x3060..0x3060 + version.len()].copy_from_slice(version.as_bytes());
        file.extend(aset);
        file.extend(nacp);
        file
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-careapps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(root: &Path, path: &str, bytes: &[u8]) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }

    const REPO: &str = r#"{"packages":[
      {"name":"Checkpoint","title":"Checkpoint","author":"FlagBrew","category":"tool","version":"3.9.0","license":"GPLv3","description":"Save Manager","url":"https://github.com/BernardoGiordano/Checkpoint","binary":"/switch/Checkpoint/Checkpoint.nro"},
      {"name":"ultrahand","title":"Ultrahand","author":"ppkantorski","category":"tool","version":"2.5.4","description":"Overlay menu","url":"https://github.com/ppkantorski/Ultrahand-Overlay","binary":"/switch/.overlays/ovlmenu.ovl"},
      {"name":"JKSV","title":"JKSV","version":"20240501","binary":"/switch/JKSV/JKSV.nro"},
      {"name":"storeonly","title":"Store Only","version":"1.0.0","binary":"/switch/StoreOnly/StoreOnly.nro"}
    ]}"#;

    fn starters() -> Vec<catalog::Starter> {
        let sources: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"atmosphere","name":"Atmosphere CFW","source":{"type":"github_release","repo":"Atmosphere-NX/Atmosphere"}},
          {"id":"checkpoint","name":"📦 Checkpoint","source":{"type":"github_release","repo":"BernardoGiordano/Checkpoint"}},
          {"id":"ultrahand_overlay","name":"Ultrahand Overlay","source":{"type":"github_release","repo":"ppkantorski/Ultrahand-Overlay"}},
          {"id":"jksv","name":"Save Manager","source":{"type":"github_release","repo":"J-D-K/JKSV"}},
          {"id":"sys_patch","name":"Sigpatch Module","source":{"type":"github_release","repo":"impeeza/sys-patch"},"title_ids":["420000000000000B"]},
          {"id":"sphaira","name":"sphaira - Alternative Menu","source":{"type":"github_release","repo":"NaGaa95/sphaira"}},
          {"id":"dbi","name":"DBI Installer","source":{"type":"github_release","repo":"rashevskyv/dbi"}},
          {"id":"edizon","name":"💾 EdiZon-SE - Save editor and cheat manager","source":{"type":"github_release","repo":"tomvita/EdiZon-SE"}}
        ]"#,
        )
        .unwrap();
        starters_from(&sources)
    }

    fn latest(catalogue: Option<Catalogue>, releases: &[(&str, &str)]) -> Latest {
        Latest {
            official: None,
            atmosphere: None,
            hekate: None,
            hekate_releases: Vec::new(),
            catalog: None,
            firmware_repo: "x/y".into(),
            online: OnlineState {
                state: "checked",
                checked_at: None,
                age_seconds: Some(0),
                requests: 0,
                failed: 0,
                notes: Vec::new(),
                message: String::new(),
                limited_until: None,
                limited_host: None,
            },
            catalogue_from: catalogue.as_ref().map(|_| "appstore"),
            catalogue,
            app_releases: releases
                .iter()
                .map(|(repo, tag)| {
                    (
                        repo.to_string(),
                        AppRelease {
                            tag: tag.to_string(),
                            published: None,
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn record(items: Vec<(&str, &str)>) -> RecordRead {
        let mut read = RecordRead::not_read();
        read.state = "ok";
        read.items = items
            .into_iter()
            .map(|(id, version)| RecordSummary {
                id: id.into(),
                origin: Origin {
                    kind: "github".into(),
                    repo: None,
                    name: None,
                },
                version: Some(version.into()),
                installed_at: None,
                files: 1,
                left_alone: false,
            })
            .collect();
        read
    }

    fn status_of(
        root: &Path,
        catalogue: Option<Catalogue>,
        releases: &[(&str, &str)],
        contents: Option<&ContentsFacts>,
        rec: &RecordRead,
        libget: &LibgetRead,
    ) -> AppsStatus {
        let list = starters();
        let entries = catalog::merge(&list, catalogue.as_ref());
        let nros = scan_nros(root, &mut |_| {});
        let latest = latest(catalogue, releases);
        apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents,
            record: rec,
            libget,
            latest: &latest,
            blank: false,
        })
    }

    fn item<'a>(status: &'a AppsStatus, id: &str) -> &'a AppItem {
        status
            .items
            .iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("no item {id}"))
    }

    #[test]
    fn a_card_with_apps_shows_each_installed_current_behind_or_not_on_the_card() {
        let root = temp_root("mixed");
        put(
            &root,
            "switch/Checkpoint/Checkpoint.nro",
            &nro_bytes("Checkpoint", "FlagBrew", "3.8.0"),
        );
        put(
            &root,
            "switch/.overlays/ovlmenu.ovl",
            &nro_bytes("Ultrahand", "ppkantorski", "2.5.4"),
        );
        put(
            &root,
            "switch/JKSV/JKSV.nro",
            &nro_bytes("JKSV", "J-D-K", "2023-01-01"),
        );
        put(
            &root,
            "switch/mytool/mytool.nro",
            &nro_bytes("My Tool", "me", "0.1"),
        );
        put(&root, "switch/notes.txt", b"not an app");
        put(&root, "hbmenu.nro", &nro_bytes("hbmenu", "x", "1"));
        let catalogue = parse_repo(REPO);
        let status = status_of(
            &root,
            catalogue,
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        assert_eq!(status.state, "ok");
        assert!(status.catalogue.available && status.catalogue.packages == 4);
        // Behind: the card's 3.8.0 against the store's 3.9.0, proven from the numbers.
        let checkpoint = item(&status, "checkpoint");
        assert_eq!(checkpoint.status, "behind");
        assert_eq!(
            checkpoint.installed.as_ref().unwrap().version.as_deref(),
            Some("3.8.0")
        );
        assert_eq!(checkpoint.installed.as_ref().unwrap().read_from, "nro");
        assert_eq!(checkpoint.latest.as_ref().unwrap().version, "3.9.0");
        assert_eq!(checkpoint.reason.code, "update_ready");
        assert_eq!(checkpoint.icon.kind, "nro");
        assert_eq!(
            checkpoint.icon.path.as_deref(),
            Some("switch/Checkpoint/Checkpoint.nro")
        );
        assert_eq!(checkpoint.name, "Checkpoint", "no emoji in the name");
        // Current: found at the catalogue's recorded path, an overlay.
        let ultrahand = item(&status, "ultrahand_overlay");
        assert_eq!(ultrahand.status, "current");
        assert_eq!(ultrahand.kind, "overlay");
        // A date against a date-looking text that cannot be ordered with the card's own date format: never "behind".
        let jksv = item(&status, "jksv");
        assert_eq!(jksv.status, "different", "{:?}", jksv.reason);
        assert!(jksv.reason.message.contains("cannot be ordered"));
        // Not on the card: the starter's own picture comes from the catalogue when it has one, else a letter.
        let sphaira = item(&status, "sphaira");
        assert_eq!(sphaira.status, "not_installed");
        assert_eq!(sphaira.icon.kind, "monogram");
        assert_eq!(sphaira.icon.letter, "S");
        assert!(sphaira.installed.is_none() && sphaira.latest.is_none());
        // Atmosphere and Hekate are the start-up files group's, never apps.
        assert!(
            status
                .items
                .iter()
                .all(|i| i.id != "atmosphere" && i.id != "hekate")
        );
        // A file nobody claims is "by hand", read from its own NACP; the Homebrew Menu in the root is not looked at.
        let mine = item(&status, "file:switch/mytool/mytool.nro");
        assert_eq!((mine.status, mine.name.as_str()), ("by_hand", "My Tool"));
        assert!(status.items.iter().all(|i| !i.id.contains("hbmenu")));
        // A catalogue app the starter list does not know, found by its recorded path: its own row with its origin.
        assert!(
            status.items.iter().all(|i| i.id != "storeonly"),
            "its file is not on the card"
        );
        // Counts and order: needs a look first, then updates, then not installed, then current, then by hand.
        assert_eq!(status.counts.behind, 1);
        assert_eq!(status.counts.current, 1);
        assert_eq!(status.counts.by_hand, 1);
        let order: Vec<&str> = status.items.iter().map(|i| i.status).collect();
        let mut sorted = order.clone();
        sorted.sort_by_key(|s| rank(s));
        assert_eq!(order, sorted);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_catalogue_app_that_is_on_the_card_but_not_in_the_starter_list_is_listed_with_its_origin() {
        let root = temp_root("extra");
        put(
            &root,
            "switch/StoreOnly/StoreOnly.nro",
            &nro_bytes("Store Only", "x", "0.9"),
        );
        let status = status_of(
            &root,
            parse_repo(REPO),
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        let extra = item(&status, "storeonly");
        assert_eq!(extra.status, "behind");
        assert!(!extra.recommended);
        assert_eq!(extra.origins[0].kind, "appstore");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_that_names_itself_as_another_program_is_not_the_app_a_catalogue_lists_it_for() {
        // The store lists EdiZon-SE's binary as a bundled Homebrew Menu (`reeze/hbmenu.nro`); that file says it is nx-hbmenu, so EdiZon-SE is not installed.
        let root = temp_root("bundled");
        put(
            &root,
            "switch/breeze/reeze/hbmenu.nro",
            &nro_bytes("nx-hbmenu", "switchbrew", "3.4.0"),
        );
        let repo = r#"{"packages":[
          {"name":"Edizon","title":"EdiZon-SE","version":"3.8.37","url":"https://github.com/tomvita/EdiZon-SE/releases","binary":"/switch/breeze/reeze/hbmenu.nro"}
        ]}"#;
        let status = status_of(
            &root,
            parse_repo(repo),
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        assert!(
            status
                .items
                .iter()
                .all(|i| !(i.id == "edizon" && i.installed.is_some())),
            "{:?}",
            status
                .items
                .iter()
                .map(|i| (&i.id, i.status))
                .collect::<Vec<_>>()
        );
        // The same name check keeps a file that fits: the program's own title, its file name, or no readable title at all.
        // The separate EdiZon overlay (an `.ovl`) is not the EdiZon-SE app (an `.nro`), whatever its name says.
        put(
            &root,
            "switch/.overlays/ovlEdiZon.ovl",
            &nro_bytes("EdiZon", "proferabg", "1.0.10"),
        );
        let status = status_of(
            &root,
            parse_repo(repo),
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        assert!(
            status
                .items
                .iter()
                .all(|i| !(i.id == "edizon" && i.installed.is_some()))
        );
        let names = vec!["edizon".to_string(), "edizonse".to_string()];
        let nro = |path: &str, title: Option<&str>| NroOnCard {
            path: path.to_string(),
            title: title.map(str::to_string),
            author: None,
            version: None,
        };
        assert!(names_fit(
            &names,
            &nro("switch/edizon/EdiZon.nro", Some("EdiZon SE"))
        ));
        assert!(names_fit(&names, &nro("switch/EdiZon.nro", None)));
        assert!(names_fit(
            &names,
            &nro("switch/edizon.nro", Some("Something else"))
        ));
        assert!(!names_fit(
            &names,
            &nro("switch/breeze/reeze/hbmenu.nro", Some("nx-hbmenu"))
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn without_a_catalogue_the_apps_are_still_found_and_say_the_newest_version_is_not_known() {
        let root = temp_root("nocatalogue");
        put(
            &root,
            "switch/Checkpoint/Checkpoint.nro",
            &nro_bytes("Checkpoint", "FlagBrew", "3.8.0"),
        );
        let status = status_of(
            &root,
            None,
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        assert!(!status.catalogue.available);
        let checkpoint = item(&status, "checkpoint");
        assert_eq!(checkpoint.status, "latest_unknown");
        assert_eq!(
            checkpoint.installed.as_ref().unwrap().version.as_deref(),
            Some("3.8.0")
        );
        assert!(checkpoint.latest.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_latest_release_of_an_app_the_catalogue_does_not_carry_comes_from_its_own_repository() {
        let root = temp_root("github");
        put(
            &root,
            "switch/sphaira/sphaira.nro",
            &nro_bytes("sphaira", "NaGaa95", "1.1.0"),
        );
        let list = starters();
        let entries = catalog::merge(&list, parse_repo(REPO).as_ref());
        let nros = scan_nros(&root, &mut |_| {});
        // Only the installed app whose repository is not covered by the catalogue is asked about.
        assert_eq!(
            repos_to_check(&entries, &nros, None),
            vec!["nagaa95/sphaira".to_string()]
        );
        let status = status_of(
            &root,
            parse_repo(REPO),
            &[("nagaa95/sphaira", "1.1.1")],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        let sphaira = item(&status, "sphaira");
        assert_eq!(sphaira.status, "behind");
        assert_eq!(sphaira.latest.as_ref().unwrap().from, "github");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_background_module_is_found_by_its_title_id_and_says_its_version_cannot_be_read() {
        let root = temp_root("module");
        let contents = ContentsFacts {
            sysmodules: vec![SysmoduleFact {
                version: None,
                title_id: "420000000000000B".into(),
                name: Some("sys-patch".into()),
                enabled: true,
                switched_off: false,
            }],
            ..Default::default()
        };
        let status = status_of(
            &root,
            None,
            &[],
            Some(&contents),
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        let patch = item(&status, "sys_patch");
        assert_eq!(patch.kind, "module");
        assert_eq!(patch.status, "version_unknown");
        assert_eq!(patch.installed.as_ref().unwrap().read_from, "title_id");
        assert_eq!(patch.icon.kind, "monogram");
        // With the card's own record naming a version, the module can be compared.
        let rec = record(vec![("sys_patch", "1.6.2")]);
        let with_record = status_of(
            &root,
            None,
            &[("impeeza/sys-patch", "1.6.3")],
            Some(&contents),
            &rec,
            &LibgetRead::absent(),
        );
        let patch = item(&with_record, "sys_patch");
        assert_eq!(patch.status, "behind");
        assert_eq!(patch.tracked_by, Some("record"));
        assert_eq!(patch.installed.as_ref().unwrap().read_from, "record");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn apps_shipped_under_other_names_are_found_once_and_not_listed_twice() {
        // What a real card holds: the overlay Ultrahand ships as `ovlmenu.ovl` (the store names its companion `Ultrahand-Reload.nro`), the EdiZon
        // overlay, `ftpd-classic.nro`, and an NSP forwarder whose file name is not the list's.
        let root = temp_root("shipped");
        put(
            &root,
            "switch/.overlays/ovlmenu.ovl",
            &nro_bytes("Ultrahand", "ppkantorski", "2.5.4"),
        );
        put(
            &root,
            "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
            &nro_bytes("Ultrahand Reload", "ppkantorski", "1.0.1"),
        );
        put(
            &root,
            "switch/.overlays/ovlEdiZon.ovl",
            &nro_bytes("EdiZon", "proferabg", "v1.0.15-a12ce33"),
        );
        put(
            &root,
            "switch/ftpd-classic.nro",
            &nro_bytes("ftpd classic", "Michael Theall", "3.2.1-2"),
        );
        put(
            &root,
            "switch/nsp-forwarder.nro",
            &nro_bytes("NSP Forwarder Generator", "Nathan Rajlich", "0.0.8"),
        );
        let list: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"ultrahand_overlay","name":"Ultrahand Overlay","source":{"type":"github_release","repo":"ppkantorski/Ultrahand-Overlay"}},
          {"id":"edizon_overlay","name":"edizon_overlay","source":{"type":"github_release","repo":"proferabg/EdiZon-Overlay"}},
          {"id":"ftpd_legacy","name":"Legacy FTP","source":{"type":"github_release","repo":"mtheall/ftpd"}},
          {"id":"switch_nsp_forwarder","name":"switch-nsp-forwarder","source":{"type":"github_release","repo":"TooTallNate/switch-nsp-forwarder"}}
        ]"#,
        )
        .unwrap();
        let repo = r#"{"packages":[
          {"name":"UltrahandOverlay","title":"Ultrahand Overlay","version":"2.6.5","url":"https://github.com/ppkantorski/Ultrahand-Overlay","binary":"/switch/Ultrahand-Reload/Ultrahand-Reload.nro"}
        ]}"#;
        let catalogue = parse_repo(repo);
        let entries = catalog::merge(&starters_from(&list), catalogue.as_ref());
        let nros = scan_nros(&root, &mut |_| {});
        let latest = latest(catalogue, &[]);
        let status = apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents: None,
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest: &latest,
            blank: false,
        });
        let ultrahand = item(&status, "ultrahand_overlay");
        assert_eq!(ultrahand.status, "behind");
        assert_eq!(
            ultrahand.installed.as_ref().unwrap().version.as_deref(),
            Some("2.5.4")
        );
        assert_eq!(
            ultrahand.installed.as_ref().unwrap().path.as_deref(),
            Some("switch/.overlays/ovlmenu.ovl")
        );
        for id in ["edizon_overlay", "ftpd_legacy", "switch_nsp_forwarder"] {
            assert_ne!(
                item(&status, id).status,
                "not_installed",
                "{id} is on the card"
            );
        }
        // The companion app is the overlay's own file (COMPANIONS), so nothing is left as an app of the owner's own.
        let by_hand: Vec<&str> = status
            .items
            .iter()
            .filter(|i| i.status == "by_hand")
            .map(|i| i.name.as_str())
            .collect();
        assert!(by_hand.is_empty(), "listed as by hand: {by_hand:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_companion_file_is_listed_alone_when_its_owner_is_not_on_the_card() {
        // Without the overlay, `Ultrahand-Reload.nro` is just a file somebody put there.
        let root = temp_root("companion-alone");
        put(
            &root,
            "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
            &nro_bytes("Ultrahand Reload", "ppkantorski", "1.0.1"),
        );
        let status = status_of(
            &root,
            None,
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        assert_eq!(item(&status, "ultrahand_overlay").status, "not_installed");
        let by_hand: Vec<&str> = status
            .items
            .iter()
            .filter(|i| i.status == "by_hand")
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(by_hand, vec!["Ultrahand Reload"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_ldn_mitm_configuration_app_belongs_to_the_module_whose_version_the_overlay_carries() {
        // The real card: the overlay says `1.22.2` (the module's version line), the configuration app has a number of its own (`2.2.1`).
        let root = temp_root("ldnmitm");
        put(
            &root,
            "switch/.overlays/ldnmitm_config.ovl",
            &nro_bytes("ldnmitm_config", "spacemeowx2", "1.22.2"),
        );
        put(
            &root,
            "switch/ldnmitm_config/ldnmitm_config.nro",
            &nro_bytes("ldnmitm_config", "spacemeowx2", "v2.2.1"),
        );
        let list: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"ldn_mitm","name":"ldn_mitm","source":{"type":"github_release","repo":"spacemeowx2/ldn_mitm"}}
        ]"#,
        )
        .unwrap();
        let repo = r#"{"packages":[
          {"name":"ldn_mitm","title":"ldn_mitm","version":"1.22.3","url":"https://github.com/DefenderOfHyrule/ldn_mitm/","binary":"/switch/ldnmitm_config/ldnmitm_config.nro"}
        ]}"#;
        let catalogue = parse_repo(repo);
        let entries = catalog::merge(&starters_from(&list), catalogue.as_ref());
        let nros = scan_nros(&root, &mut |_| {});
        let latest = latest(catalogue, &[]);
        let status = apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents: None,
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest: &latest,
            blank: false,
        });
        let module = item(&status, "ldn_mitm");
        assert_eq!(module.status, "behind");
        assert_eq!(
            module.installed.as_ref().unwrap().version.as_deref(),
            Some("1.22.2")
        );
        assert_eq!(
            module.installed.as_ref().unwrap().path.as_deref(),
            Some("switch/.overlays/ldnmitm_config.ovl")
        );
        assert!(
            !status.items.iter().any(|i| i.status == "by_hand"),
            "the configuration app is the module's own file"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// The overlay `Sysmodules Manager` as a real card holds it: `1.5.3` on the card, a store entry from 2023 that still lists `1.3.1`.
    fn sysmodules_case(
        name: &str,
        releases: &[(&str, &str)],
    ) -> (Vec<AppEntry>, NroScan, Latest, std::path::PathBuf) {
        let root = temp_root(name);
        put(
            &root,
            "switch/.overlays/ovlSysmodules.ovl",
            &nro_bytes("Sysmodules", "WerWolv", "1.5.3"),
        );
        let list: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"ovl_sysmodules","name":"Sysmodules Manager","source":{"type":"github_release","repo":"WerWolv/ovl-sysmodules"}}
        ]"#,
        )
        .unwrap();
        let repo = r#"{"packages":[
          {"name":"ovlSysmodule","title":"Sysmodules","version":"1.3.1","updated":"17/03/2023","url":"https://github.com/WerWolv/ovl-sysmodules/releases","binary":"/switch/.overlays/ovlSysmodules.ovl"}
        ]}"#;
        let catalogue = parse_repo(repo);
        let entries = catalog::merge(&starters_from(&list), catalogue.as_ref());
        let nros = scan_nros(&root, &mut |_| {});
        let latest = latest(catalogue, releases);
        (entries, nros, latest, root)
    }

    fn status_for(entries: &[AppEntry], nros: &NroScan, latest: &Latest) -> AppsStatus {
        apps_status(&AppsInput {
            entries,
            nros,
            contents: None,
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest,
            blank: false,
        })
    }

    #[test]
    fn an_app_newer_than_the_store_lists_asks_its_own_releases_before_saying_it_is_ahead() {
        let mut roots = Vec::new();
        let (entries, nros, _, root) = sysmodules_case("second-opinion", &[]);
        roots.push(root);
        // The card is ahead of the store's list, so the app's own repository is asked; an app that is not ahead costs no request.
        assert_eq!(
            repos_to_check(&entries, &nros, None),
            vec!["werwolv/ovl-sysmodules".to_string()]
        );
        // Its own newest release is the version on the card: current, not "newer than the list".
        let (entries, nros, latest, root) = sysmodules_case(
            "second-opinion-same",
            &[("werwolv/ovl-sysmodules", "v1.5.3")],
        );
        roots.push(root);
        let status = status_for(&entries, &nros, &latest);
        let sysmodules = item(&status, "ovl_sysmodules");
        assert_eq!(sysmodules.status, "current");
        assert_eq!(sysmodules.latest.as_ref().unwrap().from, "github");
        // A newer release than the card: the update is offered from the app's own releases.
        let (entries, nros, latest, root) = sysmodules_case(
            "second-opinion-behind",
            &[("werwolv/ovl-sysmodules", "1.6.0")],
        );
        roots.push(root);
        let status = status_for(&entries, &nros, &latest);
        assert_eq!(item(&status, "ovl_sysmodules").status, "behind");
        // Its release is older than the store's (or not asked): the store's answer stands and the card is ahead of the list.
        let (entries, nros, latest, root) = sysmodules_case(
            "second-opinion-older",
            &[("werwolv/ovl-sysmodules", "1.2.0")],
        );
        roots.push(root);
        let status = status_for(&entries, &nros, &latest);
        let sysmodules = item(&status, "ovl_sysmodules");
        assert_eq!(sysmodules.status, "ahead");
        assert_eq!(sysmodules.latest.as_ref().unwrap().from, "appstore");
        let (entries, nros, latest, root) = sysmodules_case("second-opinion-none", &[]);
        roots.push(root);
        assert_eq!(
            item(&status_for(&entries, &nros, &latest), "ovl_sysmodules").status,
            "ahead"
        );
        for root in roots {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn a_later_build_of_the_newest_version_is_current_not_newer_than_the_list() {
        let root = temp_root("later-build");
        put(
            &root,
            "switch/ftpd-classic.nro",
            &nro_bytes("ftpd classic", "Michael Theall", "3.2.1-2"),
        );
        let list: Vec<Source> = serde_json::from_str(
            r#"[{"id":"ftpd_legacy","name":"Legacy FTP","source":{"type":"github_release","repo":"mtheall/ftpd"}}]"#,
        )
        .unwrap();
        let entries = catalog::merge(&starters_from(&list), None);
        let nros = scan_nros(&root, &mut |_| {});
        let status = status_for(&entries, &nros, &latest(None, &[("mtheall/ftpd", "3.2.1")]));
        let legacy = item(&status, "ftpd_legacy");
        assert_eq!(legacy.status, "current");
        assert!(legacy.reason.message.contains("a later build of 3.2.1"));
        // A build of an older version is still behind; a genuinely newer version is still ahead.
        let status = status_for(&entries, &nros, &latest(None, &[("mtheall/ftpd", "3.3.0")]));
        assert_eq!(item(&status, "ftpd_legacy").status, "behind");
        let status = status_for(&entries, &nros, &latest(None, &[("mtheall/ftpd", "3.2.0")]));
        assert_eq!(item(&status, "ftpd_legacy").status, "ahead");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_app_with_a_maintained_fork_is_judged_against_the_newest_of_the_two_like_the_plan_does() {
        let root = temp_root("fork-newest");
        put(
            &root,
            "switch/ftpd-classic.nro",
            &nro_bytes("ftpd classic", "Michael Theall", "3.2.1"),
        );
        let list: Vec<Source> = serde_json::from_str(
            r#"[{"id":"ftpd_legacy","name":"Legacy FTP","source":{"type":"github_release","repo":"mtheall/ftpd"},"alt_source":{"type":"github_release","repo":"someone/ftpd-fork","use_if_newer_date":true}}]"#,
        )
        .unwrap();
        let entries = catalog::merge(&starters_from(&list), None);
        let nros = scan_nros(&root, &mut |_| {});
        // Both projects are asked, so the status cannot name an older newest version than the plan would install.
        assert_eq!(
            repos_to_check(&entries, &nros, None),
            vec!["someone/ftpd-fork".to_string(), "mtheall/ftpd".to_string()]
        );
        let status = status_for(
            &entries,
            &nros,
            &latest(
                None,
                &[("mtheall/ftpd", "3.2.1"), ("someone/ftpd-fork", "3.3.0")],
            ),
        );
        let legacy = item(&status, "ftpd_legacy");
        assert_eq!(legacy.status, "behind");
        assert_eq!(legacy.latest.as_ref().unwrap().version, "3.3.0");
        // The fork's older release does not stand in for the project's own.
        let status = status_for(
            &entries,
            &nros,
            &latest(
                None,
                &[("mtheall/ftpd", "3.2.1"), ("someone/ftpd-fork", "3.1.0")],
            ),
        );
        assert_eq!(item(&status, "ftpd_legacy").status, "current");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_app_that_is_not_ahead_of_the_store_costs_no_extra_request() {
        let root = temp_root("no-second-opinion");
        // Checkpoint 3.8.0 on the card, 3.9.0 in the store: behind, nothing to second-guess.
        put(
            &root,
            "switch/Checkpoint/Checkpoint.nro",
            &nro_bytes("Checkpoint", "FlagBrew", "3.8.0"),
        );
        let list = starters();
        let entries = catalog::merge(&list, parse_repo(REPO).as_ref());
        let nros = scan_nros(&root, &mut |_| {});
        assert!(repos_to_check(&entries, &nros, None).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_homebrew_app_stores_records_count_as_installed_and_give_a_version() {
        let root = temp_root("libget");
        let libget = LibgetRead {
            present: true,
            folder: Some("switch/.get".into()),
            repos: Vec::new(),
            packages: vec![LibgetPackage {
                name: "checkpoint".into(),
                title: None,
                version: Some("3.9.0".into()),
                category: None,
                files: Vec::new(),
            }],
            problems: Vec::new(),
        };
        let status = status_of(
            &root,
            parse_repo(REPO),
            &[],
            None,
            &RecordRead::not_read(),
            &libget,
        );
        let checkpoint = item(&status, "checkpoint");
        assert_eq!(checkpoint.status, "current");
        assert_eq!(checkpoint.tracked_by, Some("libget"));
        assert_eq!(checkpoint.installed.as_ref().unwrap().read_from, "libget");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_blank_card_offers_the_whole_starter_list_as_not_installed() {
        let list = starters();
        let entries = catalog::merge(&list, None);
        let nros = NroScan::default();
        let latest = latest(None, &[]);
        let status = apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents: None,
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest: &latest,
            blank: true,
        });
        assert_eq!(status.items.len(), 7, "everything but Atmosphere");
        assert!(status.items.iter().all(|i| i.status == "not_installed"));
        assert_eq!(status.counts.not_installed, 7);
    }

    #[test]
    fn damaged_and_unreadable_app_files_never_stop_the_scan() {
        let root = temp_root("damaged");
        put(
            &root,
            "switch/broken/broken.nro",
            b"this is not an nro at all",
        );
        put(&root, "switch/short/short.nro", &[0u8; 4]);
        put(
            &root,
            "switch/.get/packages/x/info.nro",
            b"records are not apps",
        );
        let scan = scan_nros(&root, &mut |_| {});
        let paths: Vec<&str> = scan.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["switch/broken/broken.nro", "switch/short/short.nro"]
        );
        assert!(scan.files.iter().all(|f| f.title.is_none()));
        // They are listed by file name, with nothing read from inside.
        let status = status_of(
            &root,
            None,
            &[],
            None,
            &RecordRead::not_read(),
            &LibgetRead::absent(),
        );
        let broken = item(&status, "file:switch/broken/broken.nro");
        assert_eq!(broken.installed.as_ref().unwrap().read_from, "file_name");
        assert_eq!(broken.name, "broken");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The Breeze card of the real test card: its package fills `switch/breeze/` and ships `reboot_to_hekate.nro`; the starter list has no entry
    /// for any of those files except Breeze itself.
    fn breeze_case(name: &str, with_breeze: bool) -> (AppsStatus, std::path::PathBuf) {
        let root = temp_root(name);
        if with_breeze {
            put(
                &root,
                "switch/breeze/Breeze.nro",
                &nro_bytes("Breeze", "Breeze Team", "beta108.4c"),
            );
        }
        for (path, title, version) in [
            ("switch/breeze/hbmenu.nro", "nx-hbmenu", "3.5.1-2c53af5"),
            ("switch/breeze/reeze/Breeze.nro", "Breeze", "Beta99t pr2"),
            (
                "switch/breeze/reeze/Breezehelper.nro",
                "Breezehelper",
                "1.0.0",
            ),
            ("switch/breeze/reeze/ftpexe.nro", "ftpsrv", "1.2.2"),
            ("switch/reboot_to_hekate.nro", "Reboot to Hekate", "1.0.0"),
            ("switch/daybreak.nro", "Daybreak", "1.0.0"),
        ] {
            put(&root, path, &nro_bytes(title, "someone", version));
        }
        let sources: Vec<Source> = serde_json::from_str(
            r#"[{"id":"breeze_beta","name":"Breeze-Beta","source":{"type":"github_release","repo":"example/breeze-beta"}}]"#,
        )
        .unwrap();
        let entries = catalog::merge(&starters_from(&sources), None);
        let nros = scan_nros(&root, &mut |_| {});
        let latest = latest(None, &[("example/breeze-beta", "beta129.09")]);
        (status_for(&entries, &nros, &latest), root)
    }

    #[test]
    fn the_breeze_folder_and_reboot_to_hekate_belong_to_breeze_when_it_is_on_the_card() {
        let (status, root) = breeze_case("breeze-owner", true);
        let by_hand: Vec<&str> = status
            .items
            .iter()
            .filter(|i| i.status == "by_hand")
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(by_hand, vec!["Daybreak"], "{by_hand:?}");
        // Breeze's own label orders against the newest by its numbers: behind, with the plain reason.
        let breeze = item(&status, "breeze_beta");
        assert_eq!(breeze.status, "behind", "{:?}", breeze.reason);
        assert_eq!(breeze.reason.code, "update_ready");
        assert_eq!(
            breeze.installed.as_ref().unwrap().version.as_deref(),
            Some("beta108.4c")
        );
        let _ = std::fs::remove_dir_all(root);
        // Without Breeze itself on the card, nobody owns those files: they stay listed as what somebody put there.
        let (status, root) = breeze_case("breeze-alone", false);
        assert_eq!(
            status
                .items
                .iter()
                .filter(|i| i.status == "by_hand")
                .count(),
            6
        );
        assert_eq!(item(&status, "breeze_beta").status, "not_installed");
        let _ = std::fs::remove_dir_all(root);
    }

    fn loader_case(
        version: Option<&str>,
    ) -> (
        Vec<AppEntry>,
        NroScan,
        Latest,
        ContentsFacts,
        std::path::PathBuf,
    ) {
        // The store lists another project's build of the Overlay Loader (1.0.7); the starter's own repository is the one the card's build comes from.
        let root = temp_root("loader");
        let sources: Vec<Source> = serde_json::from_str(
            r#"[{"id":"nx_ovlloader","name":"Overlay Loader","source":{"type":"github_release","repo":"example/nx-ovlloader"},"title_ids":["420000000007E51A"]}]"#,
        )
        .unwrap();
        let catalogue = parse_repo(
            r#"{"packages":[{"name":"nx-ovlloader","title":"Overlay Loader","version":"1.0.7","url":"https://github.com/someone-else/nx-ovlloader/releases"}]}"#,
        );
        let entries = catalog::merge(&starters_from(&sources), catalogue.as_ref());
        let nros = scan_nros(&root, &mut |_| {});
        let latest = latest(catalogue, &[("example/nx-ovlloader", "v2.0.4")]);
        let contents = ContentsFacts {
            sysmodules: vec![SysmoduleFact {
                title_id: "420000000007E51A".into(),
                name: Some("nx-ovlloader".into()),
                enabled: true,
                switched_off: false,
                version: version.map(str::to_string),
            }],
            ..Default::default()
        };
        (entries, nros, latest, contents, root)
    }

    #[test]
    fn a_module_that_states_its_version_in_its_toolbox_is_compared_with_its_own_projects_newest_release()
     {
        let (entries, nros, latest, contents, root) = loader_case(Some("2.0.3"));
        // The card is ahead of the store's other build, so the starter's own repository is asked.
        assert_eq!(
            repos_to_check(&entries, &nros, Some(&contents)),
            vec!["example/nx-ovlloader".to_string()]
        );
        let status = apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents: Some(&contents),
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest: &latest,
            blank: false,
        });
        let loader = item(&status, "nx_ovlloader");
        let installed = loader.installed.as_ref().unwrap();
        assert_eq!(
            (installed.version.as_deref(), installed.read_from),
            (Some("2.0.3"), "toolbox")
        );
        assert_eq!(loader.kind, "module");
        assert_eq!(loader.status, "behind", "{:?}", loader.reason);
        let newest = loader.latest.as_ref().unwrap();
        assert_eq!((newest.version.as_str(), newest.from), ("v2.0.4", "github"));
        // A module that states no version stays unreadable, and because the store lists another project's build under its name, its own
        // project is asked for the newest version (never the store's other project).
        let (entries, nros, latest, contents, root2) = loader_case(None);
        assert_eq!(
            repos_to_check(&entries, &nros, Some(&contents)),
            vec!["example/nx-ovlloader".to_string()]
        );
        let status = apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents: Some(&contents),
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest: &latest,
            blank: false,
        });
        let loader = item(&status, "nx_ovlloader");
        assert_eq!(loader.status, "version_unknown");
        assert_eq!(loader.installed.as_ref().unwrap().read_from, "title_id");
        assert!(loader.reason.message.contains("background module"));
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    /// FTP Server as the owner's card has it: an Atmosphere module found by its title id (no readable version), against the store's `sys-ftpd`, which
    /// is another project's Hekate `.kip` packaging (version "not listed"), and `ldn_mitm`, whose store page is the starter's alternative repository.
    fn ftpd_case(releases: &[(&str, &str)]) -> (Vec<AppEntry>, NroScan, Latest, ContentsFacts) {
        let root = temp_root("ftpd-store");
        let sources: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"sys_ftpd","name":"FTP Server","source":{"type":"github_release","repo":"cathery/sys-ftpd"},"alt_source":{"type":"github_release","repo":"JohnDeved/sys-ftpd"},"title_ids":["420000000000000E"]},
          {"id":"ldn_mitm","name":"ldn_mitm","source":{"type":"github_release","repo":"spacemeowx2/ldn_mitm"},"alt_source":{"type":"github_release","repo":"DefenderOfHyrule/ldn_mitm"},"title_ids":["4200000000000010"]}
        ]"#,
        )
        .unwrap();
        let catalogue = parse_repo(
            r#"{"packages":[
          {"name":"sys-ftpd","title":"sys-ftpd","version":"not listed","url":"https://github.com/jakibaki/sys-ftpd/releases"},
          {"name":"ldn_mitm","title":"ldn_mitm","version":"1.22.3","url":"https://github.com/DefenderOfHyrule/ldn_mitm/releases"}
        ]}"#,
        )
        .unwrap();
        let entries = catalog::merge(&starters_from(&sources), Some(&catalogue));
        let nros = scan_nros(&root, &mut |_| {});
        let latest = latest(Some(catalogue), releases);
        let module = |tid: &str, name: &str| SysmoduleFact {
            title_id: tid.into(),
            name: Some(name.into()),
            enabled: true,
            switched_off: false,
            version: None,
        };
        let contents = ContentsFacts {
            sysmodules: vec![
                module("420000000000000E", "sys-ftpd"),
                module("4200000000000010", "ldn_mitm"),
            ],
            ..Default::default()
        };
        let _ = std::fs::remove_dir_all(root);
        (entries, nros, latest, contents)
    }

    #[test]
    fn a_module_the_store_lists_as_another_project_takes_its_newest_version_from_its_own_release() {
        let status_for =
            |entries: &[AppEntry], nros: &NroScan, latest: &Latest, c: &ContentsFacts| {
                apps_status(&AppsInput {
                    entries,
                    nros,
                    contents: Some(c),
                    record: &RecordRead::not_read(),
                    libget: &LibgetRead::absent(),
                    latest,
                    blank: false,
                })
            };
        // Its own project and its maintained fork are asked (the plan picks between them the same way), and no other: ldn_mitm's store page is the starter's alternative repository (the same project).
        let (entries, nros, latest, contents) = ftpd_case(&[
            ("cathery/sys-ftpd", "v1.0.5"),
            ("spacemeowx2/ldn_mitm", "v1.99.0"),
        ]);
        assert_eq!(
            repos_to_check(&entries, &nros, Some(&contents)),
            vec![
                "johndeved/sys-ftpd".to_string(),
                "cathery/sys-ftpd".to_string()
            ]
        );
        let status = status_for(&entries, &nros, &latest, &contents);
        let ftpd = item(&status, "sys_ftpd");
        let newest = ftpd.latest.as_ref().unwrap();
        assert_eq!((newest.version.as_str(), newest.from), ("v1.0.5", "github"));
        // The card's version cannot be read: said so, with the reason, and never "behind" by guesswork.
        assert_eq!(ftpd.status, "version_unknown");
        assert_eq!(ftpd.reason.code, "version_unreadable");
        // The store's own project keeps being the store's answer.
        let ldn = item(&status, "ldn_mitm");
        assert_eq!(ldn.latest.as_ref().unwrap().from, "appstore");
        // Its release is not known (not looked up): nothing is assumed, the store's answer stands as before.
        let (entries, nros, latest, contents) = ftpd_case(&[]);
        let status = status_for(&entries, &nros, &latest, &contents);
        assert_eq!(
            item(&status, "sys_ftpd").latest.as_ref().unwrap().from,
            "appstore"
        );
    }

    // ---- boot payloads (bootloader/payloads/*.bin) ----

    fn starters_of(list: &[(&str, &str, &str)]) -> Vec<catalog::Starter> {
        let sources: Vec<Source> = list
            .iter()
            .map(|(id, name, repo)| {
                serde_json::from_value(serde_json::json!({"id": id, "name": name, "source": {"type": "github_release", "repo": repo}})).unwrap()
            })
            .collect();
        starters_from(&sources)
    }

    /// The starters of the card the owner looked at (the ids and names of `configs/sources.json`), the apps that are not payloads included.
    fn payload_starters() -> Vec<catalog::Starter> {
        let sources: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"atmosphere","name":"Atmosphere CFW","source":{"type":"github_release","repo":"Atmosphere-NX/Atmosphere"}},
          {"id":"hekate","name":"Hekate Bootloader","source":{"type":"github_release","repo":"CTCaer/hekate"}},
          {"id":"ultrahand_overlay","name":"Ultrahand Overlay","source":{"type":"github_release","repo":"ppkantorski/Ultrahand-Overlay"}},
          {"id":"tegra_explorer","name":"📁 Tegra Explorer","source":{"type":"github_release","repo":"suchmememanyskill/TegraExplorer"},"alt_source":{"type":"github_release","repo":"sthetix/TegraExplorer-Ext","use_if_newer_date":true},"payload_info":{"folder":"TEGRAEXPLORER","pattern":"TegraExplorer*.bin"}},
          {"id":"common_problem_resolver","name":"🔧 common_problem_resolver -Problem Fixer","source":{"type":"github_release","repo":"Team-Neptune/CommonProblemResolver"},"payload_info":{"folder":"CPR","pattern":"CommonProblemResolver.bin"}},
          {"id":"prodinfo_gen","name":"🏠 prodinfo_gen","source":{"type":"github_release","repo":"CaramelDunes/prodinfo_gen"}},
          {"id":"lockpick_rcm","name":"🔑 lockpick_rcm - Key Dumper","source":{"type":"github_release","repo":"sthetix/Lockpick_RCM_Pro"},"alt_source":{"type":"github_release","repo":"impeeza/Lockpick_RCMDecScots","use_if_newer_date":true},"payload_info":{"folder":"LOCKPICKRCM","pattern":"Lockpick_RCM*.bin"}},
          {"id":"LockSmith-RCM","name":"LockSmith-RCM","source":{"type":"github_release","repo":"shadow2560/LockSmith-RCM"}},
          {"id":"FuseCheck","name":"FuseCheck","source":{"type":"github_release","repo":"sthetix/FuseCheck"}},
          {"id":"edizon","name":"💾 EdiZon-SE - Save editor and cheat manager","source":{"type":"github_release","repo":"tomvita/EdiZon-SE"}},
          {"id":"emuiibo","name":"🎴 emuiibo (amiibo emulator)","source":{"type":"github_release","repo":"XorTroll/emuiibo"},"title_ids":["0100000000000352"]},
          {"id":"sys_con","name":"🎮 sys-con (controller drivers)","source":{"type":"github_release","repo":"o0Zz/sys-con"},"title_ids":["690000000000000D"]},
          {"id":"awoo_installer","name":"📦 Awoo Installer","source":{"type":"github_release","repo":"Huntereb/Awoo-Installer"}},
          {"id":"nx_activity_log","name":"📊 NX-Activity-Log","source":{"type":"github_release","repo":"zdm65477730/NX-Activity-Log"}}
        ]"#,
        )
        .unwrap();
        starters_from(&sources)
    }

    /// A card with the given files in its payload folder (their bytes are their own names).
    fn payload_card(name: &str, files: &[&str]) -> std::path::PathBuf {
        let root = temp_root(name);
        for file in files {
            put(
                &root,
                &format!("bootloader/payloads/{file}"),
                file.as_bytes(),
            );
        }
        root
    }

    /// The payload folder of the test card as read on 2026-12-20: six catalogue apps and four payloads that are no app of the list.
    const CARD_PAYLOADS: [&str; 10] = [
        "CommonProblemResolver.bin",
        "FuseCheck.bin",
        "fusee.bin",
        "hekate_ctcaer_6.5.5.bin",
        "Lockpick_RCM_Pro.bin",
        "LockSmith-RCM.bin",
        "prodinfo_gen.bin",
        "reboot_payload.bin",
        "TegraExplorer-Ext.bin",
        "ultrahand_updater.bin",
    ];

    fn payload_status(
        root: &Path,
        starters: &[catalog::Starter],
        catalogue: Option<Catalogue>,
    ) -> AppsStatus {
        let entries = catalog::merge(starters, catalogue.as_ref());
        let nros = scan_nros(root, &mut |_| {});
        let latest = latest(catalogue, &[]);
        apps_status(&AppsInput {
            entries: &entries,
            nros: &nros,
            contents: None,
            record: &RecordRead::not_read(),
            libget: &LibgetRead::absent(),
            latest: &latest,
            blank: false,
        })
    }

    #[test]
    fn six_apps_that_are_boot_payloads_are_found_in_the_payload_folder_by_their_file_names_and_say_their_version_cannot_be_read()
     {
        let root = payload_card("payloads", &CARD_PAYLOADS);
        let starters = payload_starters();
        // The store knows TegraExplorer (no main file: a payload) but not the other five; the status is the same with or without a catalogue.
        let store = r#"{"packages":[
          {"name":"TegraExplorer","title":"TegraExplorer","version":"4.2.0","binary":"none","category":"advanced","url":"https://github.com/suchmememanyskill/TegraExplorer/releases"}
        ]}"#;
        for catalogue in [None, parse_repo(store)] {
            let status = payload_status(&root, &starters, catalogue);
            for (id, file) in [
                ("tegra_explorer", "TegraExplorer-Ext.bin"),
                ("common_problem_resolver", "CommonProblemResolver.bin"),
                ("prodinfo_gen", "prodinfo_gen.bin"),
                ("lockpick_rcm", "Lockpick_RCM_Pro.bin"),
                ("LockSmith-RCM", "LockSmith-RCM.bin"),
                ("FuseCheck", "FuseCheck.bin"),
            ] {
                let app = item(&status, id);
                assert_eq!(app.kind, "payload", "{id}");
                assert_eq!(app.status, "version_unknown", "{id}: {:?}", app.reason);
                assert_eq!(app.reason.code, "version_unreadable", "{id}");
                assert!(
                    app.reason.message.contains("boot payload")
                        && app.reason.message.contains("cannot be told"),
                    "{id}: {}",
                    app.reason.message
                );
                let installed = app.installed.as_ref().unwrap();
                assert_eq!(
                    installed.path.as_deref(),
                    Some(format!("bootloader/payloads/{file}").as_str()),
                    "{id}"
                );
                assert_eq!(installed.read_from, "file_name", "{id}");
                assert!(installed.version.is_none(), "{id}");
                // A payload file has no picture inside it: the store's, else a letter.
                assert_ne!(app.icon.kind, "nro", "{id}");
            }
            // The five that really are not on the card stay not on the card.
            for id in [
                "edizon",
                "emuiibo",
                "sys_con",
                "awoo_installer",
                "nx_activity_log",
            ] {
                let app = item(&status, id);
                assert_eq!(app.status, "not_installed", "{id}");
                assert_eq!(app.reason.code, "not_on_card", "{id}");
                assert_ne!(app.kind, "payload", "{id}");
            }
            // The payloads of Atmosphere, Hekate and the updater of an app are no app of the list, and the overlay is not there.
            assert_eq!(item(&status, "ultrahand_overlay").status, "not_installed");
            let taken: Vec<&str> = status
                .items
                .iter()
                .filter_map(|i| i.installed.as_ref()?.path.as_deref())
                .collect();
            for other in [
                "fusee.bin",
                "hekate_ctcaer_6.5.5.bin",
                "reboot_payload.bin",
                "ultrahand_updater.bin",
            ] {
                assert!(
                    taken.iter().all(|p| !p.ends_with(other)),
                    "{other} is nobody's app: {taken:?}"
                );
            }
            assert_eq!(status.counts.unknown, 6);
            assert!(status.items.iter().all(|i| i.status != "by_hand"));
        }
        // The projects of the payload apps are asked for their newest release (the plan has something to compare with); the one the store already
        // carries and the apps that are not on the card are not.
        let entries = catalog::merge(&starters, None);
        let nros = scan_nros(&root, &mut |_| {});
        let repos = repos_to_check(&entries, &nros, None);
        for repo in [
            "suchmememanyskill/tegraexplorer",
            "sthetix/lockpick_rcm_pro",
            "sthetix/fusecheck",
            "shadow2560/locksmith-rcm",
            "carameldunes/prodinfo_gen",
            "team-neptune/commonproblemresolver",
        ] {
            assert!(repos.iter().any(|r| r == repo), "{repo} in {repos:?}");
        }
        assert!(!repos.iter().any(|r| r.contains("edizon")));
        let with_store = catalog::merge(&starters, parse_repo(store).as_ref());
        assert!(
            !repos_to_check(&with_store, &nros, None)
                .iter()
                .any(|r| r.contains("tegraexplorer")),
            "the store's list answers for it"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn two_apps_never_claim_one_payload_file_and_an_exact_name_wins_over_a_loose_one() {
        let root = payload_card("payload-claims", &["Super_Payload_Tool.bin"]);
        // Both names are contained in the file's name: the first in the list takes it, the other is not on the card.
        let mut list = vec![
            ("super_payload", "Super Payload", "o/SuperPayload"),
            ("payload_tool", "Payload Tool", "o/PayloadTool"),
        ];
        let status = payload_status(&root, &starters_of(&list), None);
        let first = item(&status, "super_payload");
        assert_eq!((first.kind, first.status), ("payload", "version_unknown"));
        assert_eq!(
            item(&status, "payload_tool").status,
            "not_installed",
            "one file, one app"
        );
        // An app named exactly like the file takes it, though it comes later in the list.
        list.push(("super_payload_tool", "Super Payload Tool", "o/Spt"));
        let status = payload_status(&root, &starters_of(&list), None);
        let exact = item(&status, "super_payload_tool");
        assert_eq!(exact.status, "version_unknown");
        assert_eq!(
            exact.installed.as_ref().unwrap().path.as_deref(),
            Some("bootloader/payloads/Super_Payload_Tool.bin")
        );
        assert_eq!(item(&status, "super_payload").status, "not_installed");
        assert_eq!(item(&status, "payload_tool").status, "not_installed");
        // A short name is never matched loosely: the seven-letter floor keeps `dbi` from taking every file that has it in its name.
        let root2 = payload_card("payload-short", &["mydbi_helper.bin"]);
        let status = payload_status(
            &root2,
            &starters_of(&[("dbi", "DBI", "rashevskyv/dbi")]),
            None,
        );
        assert_eq!(item(&status, "dbi").status, "not_installed");
        // The updater that ships next to an app is not the app, and the apps the card finds by their file are not looked at as payloads.
        let root3 = payload_card("payload-updater", &["ultrahand_updater.bin"]);
        let status = payload_status(&root3, &payload_starters(), None);
        assert_eq!(item(&status, "ultrahand_overlay").status, "not_installed");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
        let _ = std::fs::remove_dir_all(root3);
    }
}
