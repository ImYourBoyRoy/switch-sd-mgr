// ./src-tauri/src/core/libraryfolders.rs
//! The folder manager's engine: what is inside one library folder as the app understands it, opening a folder in the computer's
//! file manager, renaming a folder, and asking folders how they are right now.
//! Operational Notes: `contents` reads only the SAVED index (no scan, no package read, no hashing): one row per title a package
//! holds (a game, an update or an extra, identified by the content meta, never by the file name), plus one row for every file the
//! scan could not identify, with a plain reason code (`damaged`, `needs_keys`, `not_a_game`). Rows are grouped by game, filtered,
//! searched, sorted and paged here, so a folder with thousands of files costs the screen one page. `open_registered` resolves a
//! folder by its LABEL in the saved list (never a path the caller supplies) and starts the platform's file manager with the path as
//! one argument (never a shell string). `probe_sources` asks each folder, on its own thread with a time limit, whether it answers,
//! what it looks like now (`library::folder_fingerprint`) and how much room its drive has. Nothing here writes a card or a game file;
//! `rename_source` changes the app's own settings and index only.
use super::api::{ApiError, ApiResult, ErrorCode};
use super::gamelibrary::{self, FolderProbe, FolderStatus};
use super::library::{
    IndexedTitle, LibraryConfig, LibraryIndex, LibrarySource, PURPOSE_GAMES, folder_fingerprint,
};
use super::preflight::{SystemProbe, VolumeProbe};
use super::titlenames::NameBook;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Rows sent when the caller does not say (0), and the most one call sends.
pub const DEFAULT_PAGE: usize = 1000;
pub const MAX_PAGE: usize = 20_000;
/// How long a folder gets to answer a directory read before it counts as not reachable.
pub const PROBE_SECONDS: u64 = 3;

pub const FILTERS: [&str; 5] = ["all", "games", "updates", "extras", "unrecognised"];
pub const SORTS: [&str; 3] = ["name", "size", "version"];

// ---------------------------------------------------------------------------------------------
// Asking the folders

/// Asks every given folder, each on its own thread (a dead network share can hang much longer than a person will wait): does it
/// answer a directory read within `wait`, what does it look like now, and how much room does its drive have. A folder that does
/// not answer in time is simply missing from the answer (the caller treats that as not reachable).
pub fn probe_sources_within(
    sources: &[&LibrarySource],
    wait: Duration,
) -> BTreeMap<String, FolderProbe> {
    let (tx, rx) = std::sync::mpsc::channel();
    for source in sources {
        let tx = tx.clone();
        let label = source.label.clone();
        let path = source.path.clone();
        std::thread::spawn(move || {
            let reachable = std::fs::read_dir(&path).is_ok();
            let mut probe = FolderProbe {
                reachable,
                ..FolderProbe::default()
            };
            if reachable {
                probe.fingerprint = folder_fingerprint(&path);
                let volume = SystemProbe.probe(&path);
                probe.free_bytes = volume.free_bytes;
                probe.total_bytes = volume.total_bytes;
            }
            let _ = tx.send((label, probe));
        });
    }
    drop(tx);
    let deadline = std::time::Instant::now() + wait;
    let mut answers = BTreeMap::new();
    while answers.len() < sources.len() {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok((label, probe)) => {
                answers.insert(label, probe);
            }
            Err(_) => break,
        }
    }
    answers
}

/// `probe_sources_within` with the usual three seconds.
pub fn probe_sources(sources: &[&LibrarySource]) -> BTreeMap<String, FolderProbe> {
    probe_sources_within(sources, Duration::from_secs(PROBE_SECONDS))
}

// ---------------------------------------------------------------------------------------------
// What is inside one folder

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContentFilter {
    #[default]
    All,
    Games,
    Updates,
    Extras,
    Unrecognised,
}

impl ContentFilter {
    pub fn parse(text: Option<&str>) -> Result<Self, String> {
        match text.map(str::trim).filter(|t| !t.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("games") => Ok(Self::Games),
            Some("updates") => Ok(Self::Updates),
            Some("extras") => Ok(Self::Extras),
            Some("unrecognised") => Ok(Self::Unrecognised),
            Some(other) => Err(format!(
                "filter must be one of {}, not {other}",
                FILTERS.join(", ")
            )),
        }
    }

    fn keeps(self, kind: &str) -> bool {
        match self {
            Self::All => true,
            Self::Games => kind == "base",
            Self::Updates => kind == "update",
            Self::Extras => kind == "extra",
            Self::Unrecognised => kind == "unrecognised",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContentSort {
    #[default]
    Name,
    Size,
    Version,
}

impl ContentSort {
    pub fn parse(text: Option<&str>) -> Result<Self, String> {
        match text.map(str::trim).filter(|t| !t.is_empty()) {
            None | Some("name") => Ok(Self::Name),
            Some("size") => Ok(Self::Size),
            Some("version") => Ok(Self::Version),
            Some(other) => Err(format!(
                "sort must be one of {}, not {other}",
                SORTS.join(", ")
            )),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ContentQuery {
    pub filter: ContentFilter,
    /// Words to find (every word must match) in the game's name, its ids, the file name and where it lives.
    pub query: String,
    pub sort: ContentSort,
    pub offset: usize,
    /// Rows to send (0: 1,000; at most 20,000).
    pub limit: usize,
}

/// One row: a title a package holds (a game, its update or an extra), or a file the scan could not identify.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContentRow {
    /// The file's full path (for copying and for opening its folder).
    pub path: String,
    /// Where it lives inside the library folder, with `/` between folders.
    pub relative: String,
    pub file: String,
    /// The folders between the library folder and the file (empty when it sits at the top).
    pub dir: String,
    /// `base`, `update`, `extra` or `unrecognised`.
    pub kind: &'static str,
    pub application_id: Option<String>,
    pub title_id: Option<String>,
    pub version: Option<u32>,
    /// The version the game shows ("1.0.4") when the package's own Control content says it for this very title.
    pub version_label: Option<String>,
    /// The game's own name (from its Control content, else the optional online list); null when nothing can name it.
    pub name: Option<String>,
    /// The game's name, else a stand-in built from its id; for a file that is not recognised, the file name.
    pub label: String,
    /// An extra's own name when the optional online list knows it.
    pub part_name: Option<String>,
    /// What this title's own contents add up to; for an unrecognised file, the size of the file.
    pub size_bytes: u64,
    pub file_size_bytes: u64,
    /// How many titles share this file (a cartridge image holds a game with its update and extras).
    pub titles_in_file: usize,
    pub compressed: bool,
    pub damaged: bool,
    /// Why this file is damaged or not recognised: `damaged`, `needs_keys` or `not_a_game`.
    pub reason: Option<&'static str>,
    /// The technical text behind the reason, for **Details** (never the main line).
    pub problem: Option<String>,
}

/// What the whole folder holds, whatever filter is on.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct ContentCounts {
    /// Every row (a file with three titles is three rows).
    pub rows: usize,
    /// Package files.
    pub files: usize,
    pub games: usize,
    pub updates: usize,
    pub extras: usize,
    /// Files the scan could not identify.
    pub unrecognised: usize,
    /// Package files that are damaged (identified or not).
    pub damaged: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContentsView {
    /// The folder as the manager row shows it (state, when it was looked through, changed, free space).
    pub folder: FolderStatus,
    pub counts: ContentCounts,
    /// What the files add up to (each file once), whatever filter is on.
    pub size_bytes: u64,
    /// Rows that match the filter and the search, and what their files add up to.
    pub matched: usize,
    pub matched_bytes: u64,
    pub offset: usize,
    pub limit: usize,
    /// Ordered so every game's rows sit together (base, update, then extras), games by the chosen sort, unrecognised files last.
    pub rows: Vec<ContentRow>,
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "base" => 0,
        "update" => 1,
        "extra" => 2,
        _ => 3,
    }
}

fn relative_of(root: &Path, path: &str) -> String {
    let full = Path::new(path);
    full.strip_prefix(root)
        .unwrap_or(full)
        .to_string_lossy()
        .replace('\\', "/")
}

fn reason_of(error: &str) -> &'static str {
    if error.to_lowercase().contains("key") {
        "needs_keys"
    } else {
        "damaged"
    }
}

/// The name each game goes by, from the Control content of any package in the index (the newest version's wins), so a game's
/// extras are named like the game even when their own package carries no Control content.
fn game_names(index: &LibraryIndex) -> BTreeMap<&str, (u32, &str)> {
    let mut found: BTreeMap<&str, (u32, &str)> = BTreeMap::new();
    for package in index.packages.values() {
        let Some(controls) = index.controls_of(package) else {
            continue;
        };
        for app in controls.apps.iter().filter(|a| !a.name.is_empty()) {
            let version = app.control_version.unwrap_or(0);
            let entry = found
                .entry(app.application_id.as_str())
                .or_insert((version, app.name.as_str()));
            if version > entry.0 {
                *entry = (version, app.name.as_str());
            }
        }
    }
    found
}

/// Every row the saved index holds for one folder, in no particular order.
fn rows_of(source: &LibrarySource, index: &LibraryIndex, names: &dyn NameBook) -> Vec<ContentRow> {
    let mut rows = Vec::new();
    let game_names = game_names(index);
    for package in index.packages.values().filter(|p| p.source == source.label) {
        let relative = relative_of(&source.path, &package.path);
        let (dir, file) = match relative.rsplit_once('/') {
            Some((dir, file)) => (dir.to_string(), file.to_string()),
            None => (String::new(), relative.clone()),
        };
        let controls = index.controls_of(package);
        let damaged = package.damaged();
        let problem = package
            .error
            .clone()
            .or_else(|| package.problems.first().filter(|_| damaged).cloned());
        let titles: Vec<&IndexedTitle> = package
            .titles
            .iter()
            .filter(|t| matches!(t.meta_type, 0x80..=0x82))
            .collect();
        let shared = ContentRow {
            path: package.path.clone(),
            relative: relative.clone(),
            file: file.clone(),
            dir,
            kind: "unrecognised",
            application_id: None,
            title_id: None,
            version: None,
            version_label: None,
            name: None,
            label: file.clone(),
            part_name: None,
            size_bytes: package.size_bytes,
            file_size_bytes: package.size_bytes,
            titles_in_file: package.titles.len(),
            compressed: package.compressed,
            damaged,
            reason: None,
            problem: problem.clone(),
        };
        if titles.is_empty() {
            rows.push(ContentRow {
                reason: Some(match package.error.as_deref() {
                    Some(error) => reason_of(error),
                    None if damaged => "damaged",
                    None => "not_a_game",
                }),
                ..shared
            });
            continue;
        }
        for title in titles {
            let control = controls.and_then(|c| {
                c.apps
                    .iter()
                    .find(|a| a.application_id == title.application_id && !a.name.is_empty())
            });
            let name = game_names
                .get(title.application_id.as_str())
                .map(|(_, name)| name.to_string())
                .or_else(|| names.name_of(&title.application_id).map(|(name, _)| name));
            let label = name
                .clone()
                .unwrap_or_else(|| gamelibrary::standin(&title.application_id));
            let kind = match title.meta_type {
                0x80 => "base",
                0x81 => "update",
                _ => "extra",
            };
            let version_label = control
                .filter(|a| !a.display_version.is_empty())
                .filter(|a| match title.meta_type {
                    0x80 => a.from == "application",
                    0x81 => a.from == "patch" && a.control_version == Some(title.version),
                    _ => false,
                })
                .map(|a| a.display_version.clone());
            rows.push(ContentRow {
                kind,
                application_id: Some(title.application_id.clone()),
                title_id: Some(title.title_id.clone()),
                version: Some(title.version),
                version_label,
                part_name: (kind == "extra")
                    .then(|| names.name_of(&title.title_id).map(|(name, _)| name))
                    .flatten(),
                name,
                label,
                size_bytes: gamelibrary::title_size(title),
                reason: damaged.then_some("damaged"),
                ..shared.clone()
            });
        }
    }
    rows
}

fn matches_words(row: &ContentRow, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let hay = [
        Some(row.label.as_str()),
        row.part_name.as_deref(),
        row.application_id.as_deref(),
        row.title_id.as_deref(),
        row.version_label.as_deref(),
        Some(row.relative.as_str()),
        Some(row.kind),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
    .to_lowercase();
    words.iter().all(|w| hay.contains(w))
}

/// One folder's contents from the saved index, filtered, searched, sorted and paged. `status` is the folder as `folders_with`
/// reports it. Reads no package and no folder.
pub fn contents(
    source: &LibrarySource,
    status: FolderStatus,
    index: &LibraryIndex,
    names: &dyn NameBook,
    query: &ContentQuery,
) -> ContentsView {
    let all = rows_of(source, index, names);
    let mut counts = ContentCounts {
        rows: all.len(),
        ..ContentCounts::default()
    };
    let mut files: BTreeMap<String, (u64, bool)> = BTreeMap::new();
    for row in &all {
        match row.kind {
            "base" => counts.games += 1,
            "update" => counts.updates += 1,
            "extra" => counts.extras += 1,
            _ => counts.unrecognised += 1,
        }
        files.insert(row.path.clone(), (row.file_size_bytes, row.damaged));
    }
    counts.files = files.len();
    counts.damaged = files.values().filter(|(_, damaged)| *damaged).count();
    let size_bytes: u64 = files.values().map(|(size, _)| size).sum();

    let words: Vec<String> = query
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let mut matched: Vec<ContentRow> = all
        .into_iter()
        .filter(|row| query.filter.keeps(row.kind) && matches_words(row, &words))
        .collect();
    let mut group_size: BTreeMap<String, u64> = BTreeMap::new();
    let mut group_version: BTreeMap<String, u32> = BTreeMap::new();
    for row in &matched {
        if let Some(app) = &row.application_id {
            *group_size.entry(app.clone()).or_default() += row.size_bytes;
            let newest = group_version.entry(app.clone()).or_default();
            *newest = (*newest).max(row.version.unwrap_or(0));
        }
    }
    let size_of = |row: &ContentRow| {
        row.application_id
            .as_ref()
            .and_then(|a| group_size.get(a).copied())
            .unwrap_or(row.size_bytes)
    };
    let version_of = |row: &ContentRow| {
        row.application_id
            .as_ref()
            .and_then(|a| group_version.get(a).copied())
            .unwrap_or(0)
    };
    matched.sort_by(|a, b| {
        a.application_id
            .is_none()
            .cmp(&b.application_id.is_none())
            .then_with(|| match query.sort {
                ContentSort::Name => std::cmp::Ordering::Equal,
                ContentSort::Size => size_of(b).cmp(&size_of(a)),
                ContentSort::Version => version_of(b).cmp(&version_of(a)),
            })
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then_with(|| a.application_id.cmp(&b.application_id))
            .then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind)))
            .then_with(|| b.version.cmp(&a.version))
            .then_with(|| a.title_id.cmp(&b.title_id))
            .then_with(|| a.relative.cmp(&b.relative))
    });
    let matched_files: BTreeSet<&str> = matched.iter().map(|r| r.path.as_str()).collect();
    let matched_bytes: u64 = matched_files
        .iter()
        .filter_map(|p| files.get(*p).map(|(size, _)| *size))
        .sum();
    let limit = match query.limit {
        0 => DEFAULT_PAGE,
        n => n.min(MAX_PAGE),
    };
    let total = matched.len();
    let rows = matched.into_iter().skip(query.offset).take(limit).collect();
    ContentsView {
        folder: status,
        counts,
        size_bytes,
        matched: total,
        matched_bytes,
        offset: query.offset,
        limit,
        rows,
    }
}

// ---------------------------------------------------------------------------------------------
// Opening a folder in the computer's file manager

/// Starts the platform's file manager on `path`: `explorer` (Windows), `open` (macOS) or `xdg-open` (Linux), the path as ONE
/// argument, never a shell string. Where the program reports a failure at once the failure is returned; otherwise it is left to run.
pub fn open_in_file_manager(path: &Path) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");
    command
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = command.spawn()?;
    // `explorer` reports 1 even when it worked, so only the other platforms are asked how it went; a program that is still
    // running after a moment is the file manager itself.
    #[cfg(not(target_os = "windows"))]
    for _ in 0..12 {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(std::io::Error::other(format!(
                    "the file manager helper stopped with {status}"
                )));
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Wait for it in the background so no finished helper is left behind.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The folder that was opened.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OpenedFolder {
    pub opened: bool,
    pub folder: String,
    pub path: String,
}

/// Opens a REGISTERED library folder, found by its label in the saved list: a path the caller supplies is never opened. A folder
/// that does not answer (`reachable` says so) is refused in three parts, not left to hang the file manager.
pub fn open_registered(
    config: &LibraryConfig,
    label: &str,
    reachable: &dyn Fn(&LibrarySource) -> bool,
    opener: &dyn Fn(&Path) -> std::io::Result<()>,
) -> ApiResult<OpenedFolder> {
    let source = find_source(config, label)?;
    if !reachable(source) {
        return Err(ApiError::new(
            ErrorCode::Io,
            format!(
                "The folder \u{201c}{}\u{201d} can't be reached right now, so it was not opened.",
                source.label
            ),
        )
        .safe("Nothing was changed. Your files are untouched.")
        .hint(
            "Check that the drive is plugged in or the network share is connected, then try again.",
        ));
    }
    // A path that starts with a dash must never be read as an option by the helper.
    let shown = match source.path.canonicalize() {
        Ok(path) if cfg!(unix) => path,
        _ => source.path.clone(),
    };
    let shown = if shown.is_relative() {
        PathBuf::from(".").join(shown)
    } else {
        shown
    };
    opener(&shown).map_err(|error| {
        ApiError::new(
            ErrorCode::Io,
            format!(
                "The folder \u{201c}{}\u{201d} could not be opened in your file manager ({error}).",
                source.label
            ),
        )
        .safe("Nothing was changed. Your files are untouched.")
        .hint("Open the folder yourself from your file manager: click its path to copy it.")
    })?;
    Ok(OpenedFolder {
        opened: true,
        folder: source.label.clone(),
        path: source.path.display().to_string(),
    })
}

/// The folder with this label in the saved list, or a plain refusal that says what the list holds.
pub fn find_source<'a>(config: &'a LibraryConfig, label: &str) -> ApiResult<&'a LibrarySource> {
    config
        .sources
        .iter()
        .find(|s| s.label == label)
        .ok_or_else(|| {
            let known: Vec<&str> = config.sources.iter().map(|s| s.label.as_str()).collect();
            ApiError::new(
                ErrorCode::NotFound,
                format!("\u{201c}{label}\u{201d} is not one of your library folders."),
            )
            .safe("Nothing was changed. Only folders in your list can be opened, looked through or renamed.")
            .hint(if known.is_empty() {
                "Add a folder first.".to_string()
            } else {
                format!("Your folders are: {}.", known.join(", "))
            })
        })
}

/// A games folder by label, for what only games folders can do.
pub fn find_games_source<'a>(
    config: &'a LibraryConfig,
    label: &str,
) -> ApiResult<&'a LibrarySource> {
    let source = find_source(config, label)?;
    if source.purpose != PURPOSE_GAMES {
        return Err(ApiError::new(
            ErrorCode::Refused,
            format!(
                "\u{201c}{}\u{201d} is kept for {}, not for games, so it has no games to show.",
                source.label, source.purpose
            ),
        )
        .safe("Nothing was changed.")
        .hint("Choose one of your game folders."));
    }
    Ok(source)
}

// ---------------------------------------------------------------------------------------------
// Renaming a folder

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameError {
    Unknown,
    Empty,
    TooLong,
    BadCharacter,
    Taken(String),
}

/// Gives a folder a new label everywhere the app keeps it: the list, the saved index (each package says which folder it was found
/// through) and the folder's look-through mark. The folder on disk is never touched. Returns the label as kept (trimmed).
pub fn rename_source(
    config: &mut LibraryConfig,
    index: &mut LibraryIndex,
    label: &str,
    new_label: &str,
) -> Result<String, RenameError> {
    let new = new_label.trim();
    if new.is_empty() {
        return Err(RenameError::Empty);
    }
    if new.chars().count() > 64 {
        return Err(RenameError::TooLong);
    }
    if new.chars().any(char::is_control) {
        return Err(RenameError::BadCharacter);
    }
    let position = config
        .sources
        .iter()
        .position(|s| s.label == label)
        .ok_or(RenameError::Unknown)?;
    if let Some(other) = config
        .sources
        .iter()
        .enumerate()
        .find(|(i, s)| *i != position && s.label.to_lowercase() == new.to_lowercase())
        .map(|(_, s)| s.label.clone())
    {
        return Err(RenameError::Taken(other));
    }
    if new == label {
        return Ok(new.to_string());
    }
    config.sources[position].label = new.to_string();
    for package in index.packages.values_mut().filter(|p| p.source == label) {
        package.source = new.to_string();
    }
    if let Some(mark) = index.folder_marks.remove(label) {
        index.folder_marks.insert(new.to_string(), mark);
    }
    Ok(new.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::library::{
        FolderMark, IndexedContent, IndexedControl, IndexedPackage, PackageControls,
    };
    use crate::core::titlenames::NoNames;

    const APP: &str = "0100aaaa00000000";
    const APP2: &str = "0100bbbb00000000";

    fn title(id: &str, version: u32, meta_type: u8, app: &str, size: u64) -> IndexedTitle {
        IndexedTitle {
            title_id: id.into(),
            version,
            meta_type,
            kind: match meta_type {
                0x80 => "application",
                0x81 => "patch",
                _ => "add-on",
            }
            .into(),
            application_id: app.into(),
            application_id_from_meta: true,
            meta_nca: String::new(),
            attributes: 0,
            related_id: None,
            required_system_version: None,
            required_application_version: None,
            extended_header_len: 0,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: vec![IndexedContent {
                id: "aa".into(),
                size,
                content_type: "Program".into(),
                present: true,
            }],
        }
    }

    fn package(path: &str, source: &str, size: u64, titles: Vec<IndexedTitle>) -> IndexedPackage {
        IndexedPackage {
            path: path.into(),
            source: source.into(),
            size_bytes: size,
            mtime_secs: 5,
            mtime_nanos: 0,
            extension: "nsp".into(),
            container: "nsp".into(),
            compressed: false,
            entries: 1,
            nca_files: 1,
            meta_ncas: 1,
            compressed_files: 0,
            ticket_files: 0,
            certificate_files: 0,
            problems: vec![],
            error: None,
            titles,
            tickets: vec![],
            display_hint: "A name that must never be used".into(),
            scanned_at: 1,
        }
    }

    fn source(label: &str, path: &str) -> LibrarySource {
        LibrarySource {
            label: label.into(),
            path: path.into(),
            priority: 1,
            enabled: true,
            include: vec![],
            exclude: vec![],
            purpose: PURPOSE_GAMES.into(),
        }
    }

    fn status(source: &LibrarySource, index: &LibraryIndex) -> FolderStatus {
        let config = LibraryConfig {
            version: 1,
            sources: vec![source.clone()],
        };
        gamelibrary::folders(&config, index, &|_| true).remove(0)
    }

    /// A folder with two games (one named, one not), an xci with a game and its update, a damaged update, a file that holds
    /// no game, a file that could not be read and a file of another folder.
    fn fixture() -> (LibrarySource, LibraryIndex) {
        let one = source("One", "/games/one");
        let mut index = LibraryIndex::default();
        let mut add = |p: IndexedPackage| {
            index.packages.insert(p.path.clone(), p);
        };
        add(package(
            "/games/one/Zeta/base.nsp",
            "One",
            5000,
            vec![title(APP, 0, 0x80, APP, 4800)],
        ));
        add(package(
            "/games/one/Zeta/update.nsp",
            "One",
            700,
            vec![title("0100aaaa00000800", 131072, 0x81, APP, 650)],
        ));
        add(package(
            "/games/one/dlc.nsp",
            "One",
            300,
            vec![title("0100aaaa00001001", 0, 0x82, APP, 250)],
        ));
        add(package(
            "/games/one/cart.xci",
            "One",
            9000,
            vec![
                title(APP2, 0, 0x80, APP2, 600),
                title("0100bbbb00000800", 65536, 0x81, APP2, 100),
            ],
        ));
        let mut damaged = package(
            "/games/one/broken-update.nsp",
            "One",
            800,
            vec![title("0100bbbb00000800", 65536, 0x81, APP2, 70)],
        );
        damaged.problems = vec!["entry cnmt.nca extends beyond the end of the file".into()];
        add(damaged);
        add(package("/games/one/readme-only.nsp", "One", 40, vec![]));
        let mut unreadable = package("/games/one/Zeta/bad.nsp", "One", 123, vec![]);
        unreadable.error = Some("not a PFS0 container".into());
        add(unreadable);
        let mut keyless = package("/games/one/locked.nsz", "One", 77, vec![]);
        keyless.error = Some("the header key is missing from prod.keys".into());
        add(keyless);
        add(package(
            "/games/two/other.nsp",
            "Two",
            1,
            vec![title("0100cccc00000000", 0, 0x80, "0100cccc00000000", 1)],
        ));
        index.controls.insert(
            "/games/one/Zeta/base.nsp".into(),
            PackageControls {
                size_bytes: 5000,
                mtime_secs: 5,
                mtime_nanos: 0,
                apps: vec![IndexedControl {
                    application_id: APP.into(),
                    name: "Zeta Quest".into(),
                    publisher: "Zed".into(),
                    display_version: "1.0.0".into(),
                    from: "application".into(),
                    control_version: Some(0),
                    icon: None,
                    problem: None,
                }],
                error: None,
            },
        );
        (one, index)
    }

    fn query(filter: ContentFilter, text: &str, sort: ContentSort) -> ContentQuery {
        ContentQuery {
            filter,
            query: text.into(),
            sort,
            offset: 0,
            limit: 0,
        }
    }

    #[test]
    fn the_contents_count_every_row_of_the_folder_and_nothing_of_another_folder() {
        let (one, index) = fixture();
        let view = contents(
            &one,
            status(&one, &index),
            &index,
            &NoNames,
            &query(ContentFilter::All, "", ContentSort::Name),
        );
        assert_eq!(view.counts.files, 8, "the other folder's file is not here");
        assert_eq!(
            (view.counts.games, view.counts.updates, view.counts.extras),
            (2, 3, 1)
        );
        assert_eq!(view.counts.unrecognised, 3);
        assert_eq!(view.counts.rows, 9, "the xci is two rows");
        assert_eq!(
            view.counts.damaged, 3,
            "the damaged update and the two files that could not be read"
        );
        assert_eq!(
            view.size_bytes,
            5000 + 700 + 300 + 9000 + 800 + 40 + 123 + 77
        );
        assert_eq!(view.matched, 9);
        assert!(view.rows.iter().all(|r| !r.path.contains("/two/")));
    }

    #[test]
    fn rows_are_grouped_by_game_named_from_the_content_never_from_the_file_name_and_say_where_they_live()
     {
        let (one, index) = fixture();
        let view = contents(
            &one,
            status(&one, &index),
            &index,
            &NoNames,
            &query(ContentFilter::All, "", ContentSort::Name),
        );
        let order: Vec<(&str, &str, &str)> = view
            .rows
            .iter()
            .map(|r| (r.label.as_str(), r.kind, r.file.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("Game 0100bbbb00000000", "base", "cart.xci"),
                ("Game 0100bbbb00000000", "update", "broken-update.nsp"),
                ("Game 0100bbbb00000000", "update", "cart.xci"),
                ("Zeta Quest", "base", "base.nsp"),
                ("Zeta Quest", "update", "update.nsp"),
                ("Zeta Quest", "extra", "dlc.nsp"),
                ("bad.nsp", "unrecognised", "bad.nsp"),
                ("locked.nsz", "unrecognised", "locked.nsz"),
                ("readme-only.nsp", "unrecognised", "readme-only.nsp"),
            ],
            "the extra joined the game's name even though its own package carries no Control content"
        );
        let base = &view.rows[3];
        assert_eq!(base.name.as_deref(), Some("Zeta Quest"));
        assert_eq!(base.version_label.as_deref(), Some("1.0.0"));
        assert_eq!(
            (base.dir.as_str(), base.relative.as_str()),
            ("Zeta", "Zeta/base.nsp")
        );
        assert_eq!(base.title_id.as_deref(), Some(APP));
        assert_eq!((base.size_bytes, base.file_size_bytes), (4800, 5000));
        let top = &view.rows[5];
        assert_eq!((top.dir.as_str(), top.relative.as_str()), ("", "dlc.nsp"));
        // The cartridge image holds two titles: each row says its own size and that the file is shared.
        let cart = &view.rows[2];
        assert_eq!(
            (cart.size_bytes, cart.file_size_bytes, cart.titles_in_file),
            (100, 9000, 2)
        );
        // The file name never names a game.
        assert!(view.rows.iter().all(|r| !r.label.contains("never be used")));
    }

    #[test]
    fn files_the_scan_could_not_identify_say_why_in_a_code_a_screen_can_put_in_words() {
        let (one, index) = fixture();
        let view = contents(
            &one,
            status(&one, &index),
            &index,
            &NoNames,
            &query(ContentFilter::Unrecognised, "", ContentSort::Name),
        );
        let reasons: Vec<(&str, Option<&str>)> = view
            .rows
            .iter()
            .map(|r| (r.file.as_str(), r.reason))
            .collect();
        assert_eq!(
            reasons,
            vec![
                ("bad.nsp", Some("damaged")),
                ("locked.nsz", Some("needs_keys")),
                ("readme-only.nsp", Some("not_a_game")),
            ]
        );
        assert_eq!(view.matched, 3);
        assert_eq!(view.counts.rows, 9, "the counts ignore the filter");
        let bad = &view.rows[0];
        assert_eq!(bad.problem.as_deref(), Some("not a PFS0 container"));
        assert!(bad.damaged && bad.application_id.is_none() && bad.version.is_none());
        // A damaged file that WAS identified stays with its game and says so.
        let all = contents(
            &one,
            status(&one, &index),
            &index,
            &NoNames,
            &query(ContentFilter::Updates, "broken", ContentSort::Name),
        );
        assert_eq!(all.rows.len(), 1);
        assert!(all.rows[0].damaged && all.rows[0].reason == Some("damaged"));
        assert_eq!(all.rows[0].kind, "update");
    }

    #[test]
    fn filters_and_search_narrow_the_rows_and_the_totals_follow() {
        let (one, index) = fixture();
        let run = |filter, text: &str| {
            contents(
                &one,
                status(&one, &index),
                &index,
                &NoNames,
                &query(filter, text, ContentSort::Name),
            )
        };
        assert_eq!(run(ContentFilter::Games, "").matched, 2);
        assert_eq!(run(ContentFilter::Updates, "").matched, 3);
        assert_eq!(run(ContentFilter::Extras, "").matched, 1);
        // The search reads the name, the ids and where the file lives, every word must match.
        assert_eq!(run(ContentFilter::All, "zeta quest").matched, 3);
        assert_eq!(run(ContentFilter::All, "zeta extra").matched, 1);
        assert_eq!(run(ContentFilter::All, "0100BBBB").matched, 3);
        assert_eq!(
            run(ContentFilter::All, "zeta/").matched,
            3,
            "two titles of Zeta plus bad.nsp, all in the Zeta folder"
        );
        assert_eq!(run(ContentFilter::All, "nothing like this").matched, 0);
        // The bytes are the matching files, each once: the cartridge image counts once although two rows match.
        let cart = run(ContentFilter::All, "cart.xci");
        assert_eq!(cart.matched, 2);
        assert_eq!(cart.matched_bytes, 9000);
        assert_eq!(
            cart.size_bytes, 16040,
            "the folder's total ignores the filter"
        );
        assert!(ContentFilter::parse(Some("moon")).is_err());
        assert!(ContentSort::parse(Some("moon")).is_err());
        assert_eq!(
            ContentFilter::parse(Some("unrecognised")),
            Ok(ContentFilter::Unrecognised)
        );
    }

    #[test]
    fn sorting_orders_the_games_and_keeps_each_games_rows_together() {
        let (one, index) = fixture();
        let games = |sort| -> Vec<String> {
            let view = contents(
                &one,
                status(&one, &index),
                &index,
                &NoNames,
                &query(ContentFilter::All, "", sort),
            );
            let mut seen: Vec<String> = Vec::new();
            for row in view.rows.iter().filter(|r| r.application_id.is_some()) {
                if seen.last() != Some(&row.label) {
                    assert!(!seen.contains(&row.label), "{} is split", row.label);
                    seen.push(row.label.clone());
                }
            }
            seen
        };
        assert_eq!(
            games(ContentSort::Name),
            ["Game 0100bbbb00000000", "Zeta Quest"]
        );
        // The biggest game first, and the one with the newest version first.
        assert_eq!(
            games(ContentSort::Size),
            ["Zeta Quest", "Game 0100bbbb00000000"]
        );
        assert_eq!(
            games(ContentSort::Version),
            ["Zeta Quest", "Game 0100bbbb00000000"]
        );
    }

    #[test]
    fn a_folder_of_thousands_is_paged_and_stays_cheap() {
        let one = source("One", "/big");
        let mut index = LibraryIndex::default();
        for n in 0..6000u64 {
            let app = format!("0100{n:012x}");
            let path = format!("/big/{}/g{n}.nsp", n % 50);
            index.packages.insert(
                path.clone(),
                package(&path, "One", 100 + n, vec![title(&app, 0, 0x80, &app, 90)]),
            );
        }
        let started = std::time::Instant::now();
        let page = |offset: usize, limit: usize| {
            contents(
                &one,
                status(&one, &index),
                &index,
                &NoNames,
                &ContentQuery {
                    offset,
                    limit,
                    ..ContentQuery::default()
                },
            )
        };
        let first = page(0, 0);
        assert_eq!(
            (first.rows.len(), first.matched, first.limit),
            (1000, 6000, 1000)
        );
        let last = page(5950, 100);
        assert_eq!(
            (last.rows.len(), last.matched, last.offset),
            (50, 6000, 5950)
        );
        assert_eq!(page(0, 1_000_000).rows.len(), MAX_PAGE.min(6000));
        assert_eq!(first.counts.files, 6000);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "four pages of 6,000 files took {:?}",
            started.elapsed()
        );
        // Pages follow one another without gaps or repeats.
        let a = page(0, 500);
        let b = page(500, 500);
        assert_ne!(a.rows.last().unwrap().path, b.rows[0].path);
        assert_eq!(a.rows.len() + b.rows.len(), 1000);
    }

    #[test]
    fn contents_come_from_the_saved_index_alone() {
        // The folder does not exist on this computer, and the contents still list what the index holds.
        let (one, index) = fixture();
        assert!(!Path::new(&one.path).exists());
        let view = contents(
            &one,
            status(&one, &index),
            &index,
            &NoNames,
            &ContentQuery::default(),
        );
        assert_eq!(view.rows.len(), 9);
    }

    fn two_sources() -> LibraryConfig {
        LibraryConfig {
            version: 1,
            sources: vec![
                source("Games", "/games/one"),
                source("Old downloads", "/games/two"),
            ],
        }
    }

    #[test]
    fn opening_resolves_the_folder_by_its_label_and_never_takes_a_path() {
        let config = two_sources();
        let opened = std::cell::RefCell::new(Vec::new());
        let opener = |path: &Path| -> std::io::Result<()> {
            opened.borrow_mut().push(path.to_path_buf());
            Ok(())
        };
        let done = open_registered(&config, "Old downloads", &|_| true, &opener).unwrap();
        assert_eq!(
            (done.opened, done.folder.as_str(), done.path.as_str()),
            (true, "Old downloads", "/games/two")
        );
        assert_eq!(opened.borrow().as_slice(), [PathBuf::from("/games/two")]);
        // A path, a label that is not in the list and the wrong case are all refused, in three parts, and nothing was started.
        for bad in ["/etc", "../games/one", "games", "Nope", ""] {
            let error = open_registered(&config, bad, &|_| true, &opener).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotFound, "{bad}");
            assert!(
                error.still_safe.is_some() && error.hint.is_some(),
                "{bad}: {error:?}"
            );
            assert!(error.message.contains("not one of your library folders"));
        }
        assert_eq!(opened.borrow().len(), 1, "nothing else was started");
    }

    #[test]
    fn opening_a_folder_that_does_not_answer_is_refused_and_a_helper_that_fails_is_told_plainly() {
        let config = two_sources();
        let started = std::cell::Cell::new(false);
        let opener = |_: &Path| -> std::io::Result<()> {
            started.set(true);
            Ok(())
        };
        let error = open_registered(&config, "Games", &|_| false, &opener).unwrap_err();
        assert_eq!(error.code, ErrorCode::Io);
        assert!(error.message.contains("can't be reached right now"));
        assert!(error.still_safe.is_some() && error.hint.as_deref().unwrap().contains("try again"));
        assert!(!started.get());
        let failing = |_: &Path| -> std::io::Result<()> { Err(std::io::Error::other("no helper")) };
        let error = open_registered(&config, "Games", &|_| true, &failing).unwrap_err();
        assert!(error.message.contains("could not be opened"), "{error:?}");
        assert!(error.message.contains("no helper"));
    }

    #[test]
    fn only_games_folders_have_contents() {
        let mut config = two_sources();
        config.sources[1].purpose = "firmware".into();
        assert!(find_games_source(&config, "Games").is_ok());
        let error = find_games_source(&config, "Old downloads").unwrap_err();
        assert_eq!(error.code, ErrorCode::Refused);
        assert!(error.message.contains("firmware"));
    }

    #[test]
    fn renaming_moves_the_label_everywhere_the_app_keeps_it_and_refuses_what_would_confuse_it() {
        let (_, mut index) = fixture();
        let mut config = LibraryConfig {
            version: 1,
            sources: vec![source("One", "/games/one"), source("Two", "/games/two")],
        };
        index.folder_marks.insert(
            "One".into(),
            FolderMark {
                looked_at: 7,
                fingerprint: "ab".into(),
            },
        );
        let kept = rename_source(&mut config, &mut index, "One", "  Switch games ").unwrap();
        assert_eq!(kept, "Switch games");
        assert_eq!(config.sources[0].label, "Switch games");
        assert_eq!(
            config.sources[0].path,
            PathBuf::from("/games/one"),
            "the folder itself is the same"
        );
        assert!(index.packages.values().all(|p| p.source != "One"));
        assert_eq!(
            index
                .packages
                .values()
                .filter(|p| p.source == "Switch games")
                .count(),
            8
        );
        assert_eq!(
            index
                .packages
                .values()
                .filter(|p| p.source == "Two")
                .count(),
            1
        );
        assert!(!index.folder_marks.contains_key("One"));
        assert_eq!(index.folder_marks["Switch games"].looked_at, 7);
        config.validate().unwrap();
        // Refusals leave everything as it was.
        let before = (config.clone(), index.packages.len());
        for (label, new, expected) in [
            (
                "Two",
                "switch GAMES",
                RenameError::Taken("Switch games".into()),
            ),
            ("Two", "   ", RenameError::Empty),
            ("Two", &"x".repeat(65), RenameError::TooLong),
            ("Two", "bad\nname", RenameError::BadCharacter),
            ("Nope", "Fine", RenameError::Unknown),
        ] {
            assert_eq!(
                rename_source(&mut config, &mut index, label, new),
                Err(expected),
                "{label} -> {new:?}"
            );
        }
        assert_eq!((config.clone(), index.packages.len()), before);
        // The same name again, or only another case of its own name, is fine.
        assert_eq!(
            rename_source(&mut config, &mut index, "Two", "Two").unwrap(),
            "Two"
        );
        assert_eq!(
            rename_source(&mut config, &mut index, "Two", "TWO").unwrap(),
            "TWO"
        );
        assert!(index.packages.values().any(|p| p.source == "TWO"));
    }

    #[test]
    fn asking_folders_finds_what_answers_and_what_it_looks_like() {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-lf-{}-probe", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.nsp"), b"x").unwrap();
        let here = source("Here", dir.to_str().unwrap());
        let gone = source("Gone", dir.join("missing").to_str().unwrap());
        let answers = probe_sources_within(&[&here, &gone], Duration::from_secs(5));
        assert!(answers["Here"].reachable);
        assert_eq!(answers["Here"].fingerprint, folder_fingerprint(&dir));
        assert!(!answers["Gone"].reachable);
        assert!(answers["Gone"].fingerprint.is_none());
        // `changed` is the manager's cheap hint: the saved mark against what the folder looks like now.
        let mut index = LibraryIndex::default();
        index.folder_marks.insert(
            "Here".into(),
            FolderMark {
                looked_at: 9,
                fingerprint: answers["Here"].fingerprint.clone().unwrap(),
            },
        );
        let config = LibraryConfig {
            version: 1,
            sources: vec![here.clone()],
        };
        let steady = gamelibrary::folders_with(&config, &index, &|_| answers["Here"].clone());
        assert_eq!(steady[0].changed, Some(false));
        assert_eq!(steady[0].last_scan, Some(9));
        assert_eq!(
            steady[0].state, "ready",
            "looked through and empty is not 'never looked through'"
        );
        std::fs::write(dir.join("b.nsp"), b"y").unwrap();
        let now = probe_sources_within(&[&here], Duration::from_secs(5));
        let moved = gamelibrary::folders_with(&config, &index, &|_| now["Here"].clone());
        assert_eq!(moved[0].changed, Some(true));
        // Never looked through, or not reachable: no hint at all.
        let none =
            gamelibrary::folders_with(&config, &LibraryIndex::default(), &|_| now["Here"].clone());
        assert_eq!(
            (none[0].changed, none[0].state, none[0].last_scan),
            (None, "not_scanned", None)
        );
        let away = gamelibrary::folders_with(&config, &index, &|_| FolderProbe::default());
        assert_eq!((away[0].changed, away[0].state), (None, "unreachable"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
