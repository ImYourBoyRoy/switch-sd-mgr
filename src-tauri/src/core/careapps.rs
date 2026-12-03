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
use super::careonline::Latest;
use super::catalog::{self, AppEntry, VersionOrder};
use super::nro_scanner;
use serde::Serialize;
use std::path::Path;

/// The most files looked at below `switch/`.
const MAX_NRO_FILES: usize = 600;
/// Entries that are shown elsewhere (the start-up files group), never as apps.
const START_UP_IDS: [&str; 2] = ["atmosphere", "hekate"];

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
    /// More files than the limit were there; the rest were not looked at.
    pub truncated: bool,
}

/// Looks at every `.nro` and `.ovl` below `switch/` (to four levels) and reads the name and version each says it has.
/// Read-only: a listing and a few small reads per file. `on_file` is told after each file (for a progress line).
pub fn scan_nros(root: &Path, on_file: &mut dyn FnMut(usize)) -> NroScan {
    let base = root.join("switch");
    let mut scan = NroScan::default();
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
    /// (a background module found by its id: no version is readable) or `file_name` (an unreadable file found by its name).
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
    /// `latest_unknown`, `by_hand`.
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
    /// `app` (a program in the Homebrew Menu), `overlay` (a Tesla overlay), `module` (a background module).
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

/// The repositories whose latest release should be asked for: the installed apps the catalogue does not carry (the catalogue's
/// own version is used for the rest), in lower case, without repeats.
pub fn repos_to_check(
    entries: &[AppEntry],
    nros: &NroScan,
    contents: Option<&ContentsFacts>,
) -> Vec<String> {
    let mut repos = Vec::new();
    for entry in entries {
        if entry.package.is_some() || START_UP_IDS.contains(&entry.id.as_str()) {
            continue;
        }
        let Some(repo) = entry.repo() else { continue };
        if found_on_card(entry, nros, contents).is_some()
            && !repos.contains(&repo.to_ascii_lowercase())
        {
            repos.push(repo.to_ascii_lowercase());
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

fn kind_of(entry: &AppEntry, found: Option<&Found>) -> &'static str {
    match found {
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
    for entry in input.entries {
        if START_UP_IDS.contains(&entry.id.as_str()) {
            continue;
        }
        let found = if input.blank {
            None
        } else {
            found_on_card(entry, input.nros, input.contents)
        };
        if let Some(Found { nro: Some(nro), .. }) = &found {
            claimed.push(nro.path.to_ascii_lowercase());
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
            } else if nro.is_some() {
                (None, "nro")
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
        let latest = entry
            .package
            .as_ref()
            .filter(|_| input.latest.catalogue.is_some())
            .map(|p| LatestApp {
                version: p.version.clone(),
                from: "appstore",
                updated: p.updated.clone(),
            })
            .or_else(|| {
                let repo = entry.repo()?.to_ascii_lowercase();
                input.latest.app_releases.get(&repo).map(|r| LatestApp {
                    version: r.tag.clone(),
                    from: "github",
                    updated: r.published.clone(),
                })
            });
        let (status, reason) = judge(&entry.name, installed.as_ref(), latest.as_ref());
        let kind = kind_of(entry, found.as_ref());
        let icon = match (&installed, entry.package.as_ref()) {
            (Some(i), _) if i.path.is_some() && i.read_from != "title_id" => AppIcon {
                kind: "nro",
                path: i.path.clone(),
                name: entry.package.as_ref().map(|p| p.name.clone()),
                letter: catalog::monogram(&entry.name),
            },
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
fn judge(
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
                    format!(
                        "{name} is on the card, but its version cannot be read from its files."
                    ),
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
        VersionOrder::Newer => (
            "ahead",
            reason(
                "newer_than_list",
                format!(
                    "{name} {have} is newer than the newest version in the list ({}).",
                    newest.version
                ),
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
}
