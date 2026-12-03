// ./src-tauri/src/core/appstorage.rs
//! What the app keeps on this computer, how big it is, and a safe way to free it.
//! Operational Notes: the app has caches (downloads, staged plans, icons, the game names list), saved copies of what it changed (undo files, the
//! saved old files of a care change) and a folder of emuMMC backups. This module lists them with their sizes (`status`), says exactly what freeing
//! one would remove before anything is removed (`plan`: every path, its size and why) and removes exactly that (`apply`, which plans again and
//! refuses unless the plan hash it was given is the plan it just made). It also holds the retention settings (`storage.json`) and the once-a-day
//! automatic run, which only ever touches the downloads cache and the staged plans.
//!
//! The rules are the safety of the module, in the order they are enforced:
//! * it only ever deletes DIRECT CHILDREN of the app's own folders (a name that came from reading that folder; never a joined user path, never `..`),
//!   or one of a fixed list of the app's own cache files; it never follows a link, and a link (or a folder that holds one) is left alone;
//! * it never touches a card, the keys, the backups folder (`*.img`, their records and the repository are listed with sizes and never removed), the
//!   finish journal, `names-db.json`, `care-packages.json` or any settings file;
//! * nothing changed in the last hour is removed (something may be working on it right now);
//! * a staged plan that a pending plan or an unfinished run still names is kept; an undo file that an unfinished finish-journal entry names is kept,
//!   a saved run that is not finished (applying, undoing, rollback failed) is kept, and the newest copy of every card is always kept whatever the
//!   retention says (the least that is kept is 1);
//! * a file that cannot be read as what it should be is kept (never guessed at).
use super::finishjournal;
use super::overlay;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Nothing changed within this many seconds is removed: a download or a build may be writing it right now.
pub const RECENT_SECS: i64 = 3600;
/// A saved plan that was never run is "pending" for this long; its staged files are kept meanwhile.
pub const PENDING_PLAN_SECS: i64 = 7 * 86_400;
/// The automatic run happens at most once in this many seconds.
pub const AUTO_EVERY_SECS: i64 = 86_400;
/// The most entries one walk visits, so a huge folder never freezes the screen (the size is then marked partial).
const WALK_LIMIT: u64 = 400_000;
const SETTINGS_VERSION: u32 = 1;

// ---------------------------------------------------------------------------------------------
// Where things are

/// The folders and files the app keeps, handed in by the caller (the API builds this from the real locations; tests use temporary folders).
#[derive(Debug, Clone)]
pub struct Paths {
    /// Downloads that were checked once (`<cache>/care/downloads`).
    pub downloads: PathBuf,
    /// One folder per plan (`<cache>/care/stage`).
    pub stage: PathBuf,
    /// Saved plans, `<plan hash>.json` (`<cache>/care/plans`).
    pub plans: PathBuf,
    /// One folder per run: the saved old files and `run.json` (`~/switch-sd-backups/care`).
    pub runs: PathBuf,
    /// The undo files (`~/switch-sd-backups/deltas`).
    pub deltas: PathBuf,
    /// The repository of emuMMC backups (`~/switch-sd-backups`): shown with sizes, never removed.
    pub backups: PathBuf,
    /// The finish journal (`~/switch-sd-backups/finish-journal.json`): read to know which undo files are still needed; never written.
    pub finish_journal: PathBuf,
    /// Cache folders and files that are rebuilt on demand (icons, controls, the library index, online answers).
    pub cache_dirs: Vec<PathBuf>,
    pub cache_files: Vec<PathBuf>,
    /// The game names list (`title-names.json`).
    pub names_list: PathBuf,
    /// The retention settings (`storage.json` in the config folder).
    pub settings: PathBuf,
}

// ---------------------------------------------------------------------------------------------
// Settings

/// The retention settings. The defaults are the safe ones: the automatic run is on, downloads older than 30 days go, and the newest 5 saved copies of
/// every card stay.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    #[serde(default = "default_version")]
    pub version: u32,
    /// Once a day at start, free the downloads cache (older than `downloads_days`) and the staged plans nothing needs. Nothing else is ever automatic.
    #[serde(default = "yes")]
    pub auto_free: bool,
    #[serde(default = "default_days")]
    pub downloads_days: u32,
    /// How many saved copies per card "free up" keeps (at least 1).
    #[serde(default = "default_keep")]
    pub keep_per_card: u32,
    /// When the automatic run last ran (seconds since 1970), so it never runs twice in a day.
    #[serde(default)]
    pub last_auto_run: Option<i64>,
}

fn default_version() -> u32 {
    SETTINGS_VERSION
}
fn yes() -> bool {
    true
}
fn default_days() -> u32 {
    30
}
fn default_keep() -> u32 {
    5
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            auto_free: true,
            downloads_days: default_days(),
            keep_per_card: default_keep(),
            last_auto_run: None,
        }
    }
}

/// What a change to the settings may say (every field optional; what is left out stays as it is).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsChange {
    #[serde(default)]
    pub auto_free: Option<bool>,
    #[serde(default)]
    pub downloads_days: Option<u32>,
    #[serde(default)]
    pub keep_per_card: Option<u32>,
}

/// A refusal or a failure in the three parts a person reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError {
    /// `invalid`, `stale` (the plan is not the plan the folder gives now), `io` or `refused`.
    pub kind: &'static str,
    pub what: String,
    pub safe: String,
    pub next: String,
}

impl StorageError {
    fn new(
        kind: &'static str,
        what: impl Into<String>,
        safe: impl Into<String>,
        next: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            what: what.into(),
            safe: safe.into(),
            next: next.into(),
        }
    }
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.what, self.safe, self.next)
    }
}

pub fn load_settings(paths: &Paths) -> Settings {
    fs::read_to_string(&paths.settings)
        .ok()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .map(|mut s| {
            s.downloads_days = s.downloads_days.clamp(1, 365);
            s.keep_per_card = s.keep_per_card.clamp(1, 50);
            s
        })
        .unwrap_or_default()
}

fn save_settings(paths: &Paths, settings: &Settings) -> Result<(), StorageError> {
    let io = |e: std::io::Error| {
        StorageError::new(
            "io",
            format!("The storage settings could not be saved: {e}."),
            "Nothing on a card was changed.",
            "Check that the app's settings folder can be written, then try again.",
        )
    };
    if let Some(parent) = paths.settings.parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    let tmp = paths.settings.with_extension("json.tmp");
    let text = serde_json::to_vec_pretty(settings).map_err(|e| {
        StorageError::new(
            "io",
            format!("The storage settings could not be saved: {e}."),
            "Nothing on a card was changed.",
            "Try again.",
        )
    })?;
    fs::write(&tmp, text).map_err(io)?;
    fs::rename(&tmp, &paths.settings).map_err(io)
}

/// Applies a change to the settings and saves them. A number out of range is refused, not clamped, so the screen never shows a value it did not keep.
pub fn change_settings(paths: &Paths, change: &SettingsChange) -> Result<Settings, StorageError> {
    let mut settings = load_settings(paths);
    if let Some(days) = change.downloads_days {
        if !(1..=365).contains(&days) {
            return Err(StorageError::new(
                "invalid",
                format!("{days} days is not a number of days the downloads are kept for."),
                "Nothing was changed.",
                "Pick a number from 1 to 365.",
            ));
        }
        settings.downloads_days = days;
    }
    if let Some(keep) = change.keep_per_card {
        if !(1..=50).contains(&keep) {
            return Err(StorageError::new(
                "invalid",
                format!("{keep} saved copies per card is not a number that can be kept."),
                "Nothing was changed.",
                "Pick a number from 1 to 50. The newest copy of a card is always kept.",
            ));
        }
        settings.keep_per_card = keep;
    }
    if let Some(auto) = change.auto_free {
        settings.auto_free = auto;
    }
    save_settings(paths, &settings)?;
    Ok(settings)
}

// ---------------------------------------------------------------------------------------------
// The items

/// The things the app keeps, by the id every face uses.
pub const ITEMS: [&str; 7] = [
    "downloads",
    "stage",
    "app_caches",
    "names_db",
    "undo_files",
    "saved_runs",
    "backups",
];

fn title_of(id: &str) -> &'static str {
    match id {
        "downloads" => "Downloads",
        "stage" => "Prepared changes",
        "app_caches" => "Pictures and other caches",
        "names_db" => "Game names database",
        "undo_files" => "Undo files",
        "saved_runs" => "Saved old files",
        "backups" => "Backups",
        _ => "",
    }
}

fn what_of(id: &str) -> &'static str {
    match id {
        "downloads" => "Files the app downloaded and checked. They are fetched again when needed.",
        "stage" => {
            "Files prepared for a change that was planned. A plan that is still waiting keeps its files."
        }
        "app_caches" => {
            "Game pictures, what the cards said about their games, the library index and online answers. They are rebuilt when needed."
        }
        "names_db" => "The public list of game names. It is fetched again when needed.",
        "undo_files" => {
            "One file for each change to a card, so the change can be put back. The newest of every card is always kept."
        }
        "saved_runs" => {
            "The old files a care change replaced, so the change can be put back. The newest of every card is always kept."
        }
        "backups" => "Your emuMMC backups. The app never removes them.",
        _ => "",
    }
}

/// Whether an item can be freed at all (the backups never can).
pub fn freeable(id: &str) -> bool {
    ITEMS.contains(&id) && id != "backups"
}

/// One saved copy in a list (an undo file or a saved run) and whether freeing keeps it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    /// The file name (an undo file) or the run id (a saved run).
    pub id: String,
    /// The card it belongs to (`None` for an image file or something that could not be read).
    pub card: Option<String>,
    pub bytes: u64,
    /// Seconds since 1970.
    pub created: Option<i64>,
    pub keep: bool,
    /// Why it stays, in plain words (`None` when freeing would remove it).
    pub why_kept: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ItemView {
    pub id: String,
    pub title: String,
    pub what: String,
    /// The folder or file it lives in (shown so a person can look).
    pub folder: String,
    pub bytes: u64,
    pub files: u64,
    /// Seconds since 1970 of the newest thing in it.
    pub newest: Option<i64>,
    pub freeable: bool,
    /// What freeing it with the usual rules would free, in bytes.
    pub would_free: u64,
    /// The size counting stopped at the limit (a huge folder).
    pub partial: bool,
    pub entries: Vec<Entry>,
    /// The few biggest things in it (the backups), by name, for a person to see what takes the room.
    pub biggest: Vec<Biggest>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Biggest {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StatusView {
    pub items: Vec<ItemView>,
    pub total_bytes: u64,
    pub settings: Settings,
    pub message: String,
}

// ---------------------------------------------------------------------------------------------
// Walking without following links

#[derive(Debug, Default, Clone)]
struct Walked {
    bytes: u64,
    files: u64,
    newest: Option<i64>,
    /// A link was found inside: the whole thing is left alone.
    has_link: bool,
    partial: bool,
}

fn secs(time: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    let time = time.ok()?;
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(_) => None,
    }
}

fn mtime(meta: &fs::Metadata) -> Option<i64> {
    secs(meta.modified())
}

/// Sizes a file or a folder without following a link. A link anywhere inside sets `has_link`.
fn walk(path: &Path) -> Walked {
    let mut out = Walked::default();
    let mut stack = vec![path.to_path_buf()];
    let mut visited = 0u64;
    while let Some(next) = stack.pop() {
        visited += 1;
        if visited > WALK_LIMIT {
            out.partial = true;
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&next) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            out.has_link = true;
            continue;
        }
        let m = mtime(&meta);
        out.newest = out.newest.max(m);
        if meta.is_dir() {
            if let Ok(read) = fs::read_dir(&next) {
                for e in read.flatten() {
                    stack.push(e.path());
                }
            }
        } else {
            out.bytes += meta.len();
            out.files += 1;
        }
    }
    out
}

/// The direct children of a folder as (name, path); a missing or unreadable folder has none. The folder itself must not be a link.
fn children(dir: &Path) -> Vec<(String, PathBuf)> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        _ => return Vec::new(),
    }
    let mut found: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .map(|read| {
            read.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    (!name.contains(['/', '\\']) && name != ".." && name != ".")
                        .then(|| (name, e.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

// ---------------------------------------------------------------------------------------------
// The plan

/// What may be asked of `plan` and `apply`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Request {
    pub item: String,
    /// Downloads only: remove only what is older than this many days (left out: everything that is not recent).
    #[serde(default)]
    pub older_than_days: Option<u32>,
    /// The saved copies (`undo_files`, `saved_runs`): keep the newest this many of every card (left out: the setting).
    #[serde(default)]
    pub keep: Option<u32>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Planned {
    pub path: String,
    pub bytes: u64,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Plan {
    pub item: String,
    pub title: String,
    /// What `apply` needs as `confirm`: it names this exact list, so a folder that changed since is refused.
    pub plan_hash: String,
    pub older_than_days: Option<u32>,
    pub keep: Option<u32>,
    pub remove: Vec<Planned>,
    pub kept: Vec<Kept>,
    pub bytes: u64,
    pub files: u64,
    /// Nothing to remove.
    pub nothing_to_do: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Failed {
    pub path: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Outcome {
    pub item: String,
    pub removed: u64,
    pub freed_bytes: u64,
    pub failed: Vec<Failed>,
    pub message: String,
}

fn name_error(item: &str) -> StorageError {
    StorageError::new(
        "invalid",
        format!("\"{item}\" is not something the app keeps."),
        "Nothing was changed.",
        format!("Use one of: {}.", ITEMS.join(", ")),
    )
}

fn plain_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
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

/// A saved run's record, read just enough to group it and to know whether it is finished.
#[derive(Debug, Deserialize)]
struct RunMini {
    #[serde(default)]
    run: String,
    #[serde(default)]
    plan_hash: String,
    #[serde(default)]
    stage_hash: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    started_at: String,
    card: RunCard,
}

#[derive(Debug, Deserialize)]
struct RunCard {
    #[serde(default)]
    label: String,
}

fn read_run(dir: &Path) -> Option<RunMini> {
    let text = fs::read_to_string(dir.join("run.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn unfinished_state(state: &str) -> bool {
    matches!(state, "applying" | "undoing" | "rollback_failed")
}

fn started_secs(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|d| d.timestamp())
}

/// The plan hash names the item, the rules and every path with its size and time, so any change in the folder changes the hash.
fn hash_of(
    item: &str,
    older: Option<u32>,
    keep: Option<u32>,
    remove: &[Planned],
    stamps: &[i64],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("storage|{item}|{older:?}|{keep:?}|").as_bytes());
    for (row, stamp) in remove.iter().zip(stamps) {
        hasher.update(format!("{}|{}|{}\n", row.path, row.bytes, stamp).as_bytes());
    }
    let digest = hasher.finalize();
    format!(
        "storage-{}",
        digest[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

struct Candidate {
    path: PathBuf,
    card: Option<String>,
    bytes: u64,
    files: u64,
    stamp: i64,
    why: String,
}

struct Draft {
    remove: Vec<Candidate>,
    kept: Vec<Kept>,
}

fn show(path: &Path) -> String {
    path.display().to_string()
}

fn recent(newest: Option<i64>, now: i64) -> bool {
    newest.is_some_and(|n| now - n < RECENT_SECS)
}

fn draft_downloads(paths: &Paths, older: Option<u32>, now: i64) -> Draft {
    let mut draft = Draft {
        remove: Vec::new(),
        kept: Vec::new(),
    };
    for (_, path) in children(&paths.downloads) {
        let w = walk(&path);
        if w.has_link {
            draft.kept.push(Kept {
                path: show(&path),
                why: "It holds a link, so it is left alone.".into(),
            });
        } else if recent(w.newest, now) {
            draft.kept.push(Kept {
                path: show(&path),
                why: "It was changed in the last hour, so it may be in use.".into(),
            });
        } else if let Some(days) = older
            && w.newest.is_some_and(|n| now - n < i64::from(days) * 86_400)
        {
            draft.kept.push(Kept {
                path: show(&path),
                why: format!("It is newer than {days} days."),
            });
        } else {
            let why = match older {
                Some(days) => {
                    format!("A download older than {days} days; it is fetched again when needed.")
                }
                None => "A download; it is fetched again when needed.".into(),
            };
            draft.remove.push(Candidate {
                path,
                card: None,
                bytes: w.bytes,
                files: w.files,
                stamp: w.newest.unwrap_or(0),
                why,
            });
        }
    }
    draft
}

/// The plan hashes that something still needs: a run that is not finished, a saved plan that was never run and is not old.
fn stage_in_use(paths: &Paths, now: i64) -> BTreeMap<String, String> {
    let mut used: BTreeMap<String, String> = BTreeMap::new();
    let mut run_hashes: Vec<String> = Vec::new();
    for (_, dir) in children(&paths.runs) {
        let Some(run) = read_run(&dir) else { continue };
        run_hashes.push(run.plan_hash.clone());
        run_hashes.push(run.stage_hash.clone());
        if unfinished_state(&run.state) {
            let why = format!(
                "A change on {} was stopped before it finished and still needs it.",
                if run.card.label.is_empty() {
                    "a card"
                } else {
                    &run.card.label
                }
            );
            used.insert(run.plan_hash.clone(), why.clone());
            used.insert(run.stage_hash.clone(), why);
        }
    }
    for (name, path) in children(&paths.plans) {
        let Some(hash) = name.strip_suffix(".json") else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let young = mtime(&meta).is_some_and(|m| now - m < PENDING_PLAN_SECS);
        if young && !run_hashes.iter().any(|h| h == hash) {
            used.entry(hash.to_string())
                .or_insert_with(|| "A plan that is waiting to be applied still needs it.".into());
        }
    }
    used.remove("");
    used
}

fn draft_stage(paths: &Paths, now: i64) -> Draft {
    let used = stage_in_use(paths, now);
    let mut draft = Draft {
        remove: Vec::new(),
        kept: Vec::new(),
    };
    for (name, path) in children(&paths.stage) {
        let w = walk(&path);
        if let Some(why) = used.get(&name) {
            draft.kept.push(Kept {
                path: show(&path),
                why: why.clone(),
            });
        } else if w.has_link {
            draft.kept.push(Kept {
                path: show(&path),
                why: "It holds a link, so it is left alone.".into(),
            });
        } else if recent(w.newest, now) {
            draft.kept.push(Kept {
                path: show(&path),
                why: "It was changed in the last hour, so it may be in use.".into(),
            });
        } else {
            draft.remove.push(Candidate {
                path,
                card: None,
                bytes: w.bytes,
                files: w.files,
                stamp: w.newest.unwrap_or(0),
                why: "Prepared files of a plan nothing waits for.".into(),
            });
        }
    }
    draft
}

/// The cache folders and files that are rebuilt on demand: all of them that exist. Only the listed paths, never a search.
fn draft_listed(dirs: &[PathBuf], files: &[PathBuf], why: &str) -> Draft {
    let mut draft = Draft {
        remove: Vec::new(),
        kept: Vec::new(),
    };
    for path in dirs.iter().chain(files.iter()) {
        let Ok(meta) = fs::symlink_metadata(path) else {
            continue;
        };
        let w = walk(path);
        if meta.file_type().is_symlink() || w.has_link {
            draft.kept.push(Kept {
                path: show(path),
                why: "It is or holds a link, so it is left alone.".into(),
            });
        } else {
            draft.remove.push(Candidate {
                path: path.clone(),
                card: None,
                bytes: w.bytes,
                files: w.files,
                stamp: w.newest.unwrap_or(0),
                why: why.into(),
            });
        }
    }
    draft
}

/// The ids of the undo files an unfinished finish-journal entry still names (by file name).
fn needed_by_journal(paths: &Paths) -> Result<Vec<String>, StorageError> {
    let journal = finishjournal::Journal::load(&paths.finish_journal).map_err(|message| {
        StorageError::new(
            "refused",
            format!("The record of unfinished changes could not be read: {message}"),
            "Nothing was removed.",
            "Move the damaged record aside (see the message), then try again.",
        )
    })?;
    Ok(journal
        .entries
        .iter()
        .filter(|e| e.finished_at.is_none())
        .filter_map(|e| e.delta_path.as_deref())
        .filter_map(|p| {
            Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .collect())
}

/// One saved copy with what the grouping needs.
struct Copy {
    id: String,
    path: PathBuf,
    card: Option<String>,
    group: String,
    bytes: u64,
    files: u64,
    created: Option<i64>,
    newest: Option<i64>,
    /// Never removed, whatever the retention says, and why.
    protected: Option<String>,
}

fn undo_copies(paths: &Paths) -> Result<Vec<Copy>, StorageError> {
    let needed = needed_by_journal(paths)?;
    let mut copies = Vec::new();
    for (name, path) in children(&paths.deltas) {
        if !name.ends_with(".delta") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let parsed = overlay::read_manifest(&path).ok().map(|(m, _)| m);
        let (card, group, created) = match &parsed {
            Some(m) => (
                m.target.label.clone(),
                m.target
                    .label
                    .clone()
                    .map_or_else(|| "(an image file)".to_string(), |l| l.to_lowercase()),
                i64::try_from(m.created).ok(),
            ),
            None => (None, "(unreadable)".to_string(), None),
        };
        let protected = if parsed.is_none() {
            Some("It could not be read as an undo file, so it is left alone.".to_string())
        } else if needed.contains(&name) {
            Some("A move or removal that is not finished still needs it.".to_string())
        } else {
            None
        };
        copies.push(Copy {
            id: name,
            path,
            card,
            group,
            bytes: meta.len(),
            files: 1,
            created,
            newest: mtime(&meta),
            protected,
        });
    }
    Ok(copies)
}

fn run_copies(paths: &Paths) -> Vec<Copy> {
    let mut copies = Vec::new();
    for (name, path) in children(&paths.runs) {
        let w = walk(&path);
        if w.has_link {
            continue;
        }
        match read_run(&path) {
            Some(run) => {
                let protected = unfinished_state(&run.state).then(|| "The change was stopped before it finished; the old files are how it is put back.".to_string());
                let card = (!run.card.label.is_empty()).then(|| run.card.label.clone());
                let group = card
                    .clone()
                    .map_or_else(|| "(a card)".to_string(), |l| l.to_lowercase());
                let id = if run.run.is_empty() {
                    name
                } else {
                    run.run.clone()
                };
                copies.push(Copy {
                    id,
                    path,
                    card,
                    group,
                    bytes: w.bytes,
                    files: w.files,
                    created: started_secs(&run.started_at).or(w.newest),
                    newest: w.newest,
                    protected,
                });
            }
            None => copies.push(Copy {
                id: name,
                path,
                card: None,
                group: "(unreadable)".into(),
                bytes: w.bytes,
                files: w.files,
                created: w.newest,
                newest: w.newest,
                protected: Some(
                    "It is not a saved run the app can read, so it is left alone.".into(),
                ),
            }),
        }
    }
    copies
}

/// Decides which saved copies stay: per card, the newest `keep` (at least 1), every protected one, and whatever changed in the last hour.
fn decide_copies(copies: Vec<Copy>, keep: u32, now: i64) -> (Vec<Candidate>, Vec<(Copy, String)>) {
    let keep = keep.max(1) as usize;
    let mut groups: BTreeMap<String, Vec<Copy>> = BTreeMap::new();
    for c in copies {
        groups.entry(c.group.clone()).or_default().push(c);
    }
    let mut remove = Vec::new();
    let mut kept = Vec::new();
    for (_, mut list) in groups {
        list.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
        for (index, copy) in list.into_iter().enumerate() {
            if let Some(why) = copy.protected.clone() {
                kept.push((copy, why));
            } else if recent(copy.newest, now) {
                kept.push((
                    copy,
                    "It was made in the last hour, so it may be in use.".into(),
                ));
            } else if index < keep {
                let why = if index == 0 {
                    "The newest copy of this card is always kept.".to_string()
                } else {
                    format!("One of the newest {keep} copies of this card.")
                };
                kept.push((copy, why));
            } else {
                let why = format!(
                    "An older copy of {}: more than the newest {keep}.",
                    copy.card.clone().unwrap_or_else(|| "an image file".into())
                );
                remove.push(Candidate {
                    path: copy.path.clone(),
                    card: copy.card.clone(),
                    bytes: copy.bytes,
                    files: copy.files,
                    stamp: copy.created.unwrap_or(0),
                    why,
                });
            }
        }
    }
    (remove, kept)
}

fn draft_copies(paths: &Paths, id: &str, keep: u32, now: i64) -> Result<Draft, StorageError> {
    let copies = if id == "undo_files" {
        undo_copies(paths)?
    } else {
        run_copies(paths)
    };
    let (remove, kept) = decide_copies(copies, keep, now);
    Ok(Draft {
        remove,
        kept: kept
            .into_iter()
            .map(|(c, why)| Kept {
                path: show(&c.path),
                why,
            })
            .collect(),
    })
}

fn draft(
    paths: &Paths,
    request: &Request,
    settings: &Settings,
    now: i64,
) -> Result<Draft, StorageError> {
    match request.item.as_str() {
        "downloads" => Ok(draft_downloads(paths, request.older_than_days, now)),
        "stage" => Ok(draft_stage(paths, now)),
        "app_caches" => Ok(draft_listed(
            &paths.cache_dirs,
            &paths.cache_files,
            "A cache; it is rebuilt when needed.",
        )),
        "names_db" => Ok(draft_listed(
            &[],
            std::slice::from_ref(&paths.names_list),
            "The list of game names; it is fetched again when needed.",
        )),
        "undo_files" | "saved_runs" => draft_copies(
            paths,
            &request.item,
            request.keep.unwrap_or(settings.keep_per_card),
            now,
        ),
        "backups" => Err(StorageError::new(
            "refused",
            "Backups are never removed by the app.",
            "Your backups were not touched.",
            "Open the folder and remove one yourself if you are sure.",
        )),
        other => Err(name_error(other)),
    }
}

fn check_request(request: &Request) -> Result<(), StorageError> {
    if !ITEMS.contains(&request.item.as_str()) {
        return Err(name_error(&request.item));
    }
    if let Some(days) = request.older_than_days
        && !(1..=3650).contains(&days)
    {
        return Err(StorageError::new(
            "invalid",
            format!("{days} days is not a number of days."),
            "Nothing was changed.",
            "Pick a number from 1 to 3650.",
        ));
    }
    if let Some(keep) = request.keep
        && !(1..=1000).contains(&keep)
    {
        return Err(StorageError::new(
            "invalid",
            format!("{keep} copies per card is not a number that can be kept."),
            "Nothing was changed.",
            "Pick a number from 1 up. The newest copy of a card is always kept.",
        ));
    }
    Ok(())
}

/// Says exactly what freeing an item would remove: every path with its size and why, what stays and why, and the hash `apply` needs. Writes nothing.
pub fn plan(paths: &Paths, request: &Request, now: i64) -> Result<Plan, StorageError> {
    check_request(request)?;
    let settings = load_settings(paths);
    let drafted = draft(paths, request, &settings, now)?;
    let mut candidates = drafted.remove;
    candidates.sort_by(|a, b| a.path.cmp(&b.path));
    let remove: Vec<Planned> = candidates
        .iter()
        .map(|c| Planned {
            path: show(&c.path),
            bytes: c.bytes,
            why: c.why.clone(),
        })
        .collect();
    let stamps: Vec<i64> = candidates.iter().map(|c| c.stamp).collect();
    let bytes = candidates.iter().map(|c| c.bytes).sum();
    let files = candidates.iter().map(|c| c.files).sum();
    let keep = matches!(request.item.as_str(), "undo_files" | "saved_runs")
        .then(|| request.keep.unwrap_or(settings.keep_per_card));
    let older = (request.item == "downloads")
        .then_some(request.older_than_days)
        .flatten();
    let nothing = remove.is_empty();
    let title = title_of(&request.item).to_string();
    let summary = if nothing {
        format!("Nothing to free in {}.", title.to_lowercase())
    } else {
        format!(
            "Free {} by removing {} {} from {}.",
            plain_bytes(bytes),
            remove.len(),
            if remove.len() == 1 { "item" } else { "items" },
            title.to_lowercase()
        )
    };
    Ok(Plan {
        item: request.item.clone(),
        title,
        plan_hash: hash_of(&request.item, older, keep, &remove, &stamps),
        older_than_days: older,
        keep,
        remove,
        kept: drafted.kept,
        bytes,
        files,
        nothing_to_do: nothing,
        summary,
    })
}

// ---------------------------------------------------------------------------------------------
// Removing

/// The folder an item's candidates must sit directly inside, or the exact list of paths for the cache items.
fn allowed(paths: &Paths, item: &str, path: &Path) -> bool {
    let parent_is = |root: &Path| {
        path.parent().is_some_and(|p| p == root)
            && path.file_name().is_some_and(|n| n != ".." && n != ".")
    };
    match item {
        "downloads" => parent_is(&paths.downloads),
        "stage" => parent_is(&paths.stage),
        "undo_files" => parent_is(&paths.deltas) && path.extension().is_some_and(|e| e == "delta"),
        "saved_runs" => parent_is(&paths.runs),
        "app_caches" => paths
            .cache_dirs
            .iter()
            .chain(paths.cache_files.iter())
            .any(|p| p == path),
        "names_db" => path == paths.names_list,
        _ => false,
    }
}

/// Removes exactly what `plan` lists, after planning again and checking the hash. A path outside the item's own folder, a link, or a folder that holds
/// a link is refused. A removal that fails is reported and does not stop the rest.
pub fn apply(
    paths: &Paths,
    request: &Request,
    confirm: &str,
    now: i64,
) -> Result<Outcome, StorageError> {
    let fresh = plan(paths, request, now)?;
    if confirm.is_empty() || confirm != fresh.plan_hash {
        return Err(StorageError::new(
            "stale",
            "The folder is not as it was when the list was made, or the confirmation is not that list's.",
            "Nothing was removed.",
            "Look at the list again, then confirm that one.",
        ));
    }
    let mut removed = 0u64;
    let mut freed = 0u64;
    let mut failed = Vec::new();
    for row in &fresh.remove {
        let path = PathBuf::from(&row.path);
        if !allowed(paths, &request.item, &path) {
            failed.push(Failed {
                path: row.path.clone(),
                why: "It is outside the folder the app keeps for this, so it was not touched."
                    .into(),
            });
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue; // already gone
        };
        if meta.file_type().is_symlink() || walk(&path).has_link {
            failed.push(Failed {
                path: row.path.clone(),
                why: "It is or holds a link, so it was not touched.".into(),
            });
            continue;
        }
        let result = if meta.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        match result {
            Ok(()) => {
                removed += 1;
                freed += row.bytes;
            }
            Err(e) => failed.push(Failed {
                path: row.path.clone(),
                why: format!("It could not be removed: {e}"),
            }),
        }
    }
    let message = if failed.is_empty() {
        format!(
            "Freed {}: {} {} removed.",
            plain_bytes(freed),
            removed,
            if removed == 1 { "item" } else { "items" }
        )
    } else {
        format!(
            "Freed {}: {} removed, {} could not be.",
            plain_bytes(freed),
            removed,
            failed.len()
        )
    };
    Ok(Outcome {
        item: request.item.clone(),
        removed,
        freed_bytes: freed,
        failed,
        message,
    })
}

// ---------------------------------------------------------------------------------------------
// Status

fn view_of(paths: &Paths, id: &str, settings: &Settings, now: i64) -> ItemView {
    let mut view = ItemView {
        id: id.into(),
        title: title_of(id).into(),
        what: what_of(id).into(),
        folder: String::new(),
        bytes: 0,
        files: 0,
        newest: None,
        freeable: freeable(id),
        would_free: 0,
        partial: false,
        entries: Vec::new(),
        biggest: Vec::new(),
    };
    fn add(view: &mut ItemView, path: &Path) {
        let w = walk(path);
        view.bytes += w.bytes;
        view.files += w.files;
        view.newest = view.newest.max(w.newest);
        view.partial |= w.partial;
    }
    match id {
        "downloads" => {
            view.folder = show(&paths.downloads);
            add(&mut view, &paths.downloads);
        }
        "stage" => {
            view.folder = show(&paths.stage);
            add(&mut view, &paths.stage);
        }
        "app_caches" => {
            view.folder = paths
                .cache_dirs
                .first()
                .and_then(|p| p.parent())
                .map(show)
                .unwrap_or_default();
            for p in paths.cache_dirs.iter().chain(paths.cache_files.iter()) {
                add(&mut view, p);
            }
        }
        "names_db" => {
            view.folder = show(&paths.names_list);
            add(&mut view, &paths.names_list);
        }
        "undo_files" => {
            view.folder = show(&paths.deltas);
            add(&mut view, &paths.deltas);
        }
        "saved_runs" => {
            view.folder = show(&paths.runs);
            add(&mut view, &paths.runs);
        }
        "backups" => {
            view.folder = show(&paths.backups);
            // The repository without the two folders counted on their own rows.
            for (name, path) in children(&paths.backups) {
                if path == paths.deltas || path == paths.runs || name == "finish-journal.json" {
                    continue;
                }
                let w = walk(&path);
                view.bytes += w.bytes;
                view.files += w.files;
                view.newest = view.newest.max(w.newest);
                view.partial |= w.partial;
                if w.bytes > 0 {
                    view.biggest.push(Biggest {
                        name,
                        bytes: w.bytes,
                    });
                }
            }
            view.biggest
                .sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
            view.biggest.truncate(8);
        }
        _ => {}
    }
    if freeable(id) {
        let request = Request {
            item: id.into(),
            older_than_days: None,
            keep: None,
        };
        if let Ok(d) = draft(paths, &request, settings, now) {
            view.would_free = d.remove.iter().map(|c| c.bytes).sum();
        }
    }
    if id == "undo_files" || id == "saved_runs" {
        let copies = if id == "undo_files" {
            undo_copies(paths).unwrap_or_default()
        } else {
            run_copies(paths)
        };
        let (remove, kept) = decide_copies(copies, settings.keep_per_card, now);
        let mut entries: Vec<Entry> = remove
            .iter()
            .map(|c| Entry {
                id: c
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                card: c.card.clone(),
                bytes: c.bytes,
                created: Some(c.stamp),
                keep: false,
                why_kept: None,
            })
            .collect();
        for (copy, why) in kept {
            entries.push(Entry {
                id: copy.id,
                card: copy.card,
                bytes: copy.bytes,
                created: copy.created,
                keep: true,
                why_kept: Some(why),
            });
        }
        entries.sort_by(|a, b| b.created.cmp(&a.created).then(a.id.cmp(&b.id)));
        entries.truncate(200);
        view.entries = entries;
    }
    view
}

/// Everything the app keeps with its size, what freeing it would give, and the settings. Reads only.
pub fn status(paths: &Paths, now: i64) -> StatusView {
    let settings = load_settings(paths);
    let items: Vec<ItemView> = ITEMS
        .iter()
        .map(|id| view_of(paths, id, &settings, now))
        .collect();
    let total_bytes = items.iter().map(|i| i.bytes).sum();
    let freeing: u64 = items.iter().map(|i| i.would_free).sum();
    let message = format!(
        "The app keeps {} on this computer; freeing what is safe to free would give back {}.",
        plain_bytes(total_bytes),
        plain_bytes(freeing)
    );
    StatusView {
        items,
        total_bytes,
        settings,
        message,
    }
}

// ---------------------------------------------------------------------------------------------
// The automatic run

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AutoOutcome {
    /// `ran`, `off` (the switch is off) or `not_due` (it ran in the last day).
    pub result: &'static str,
    pub removed: u64,
    pub freed_bytes: u64,
}

/// Once a day, when the switch is on: frees the downloads cache (older than the setting) and the staged plans nothing needs. Nothing else is ever
/// automatic. The time is saved before anything is removed, so a failure never makes it run again at once. Silent: it returns what it did.
pub fn auto_run(paths: &Paths, now: i64) -> AutoOutcome {
    let settings = load_settings(paths);
    if !settings.auto_free {
        return AutoOutcome {
            result: "off",
            removed: 0,
            freed_bytes: 0,
        };
    }
    if settings
        .last_auto_run
        .is_some_and(|last| now - last < AUTO_EVERY_SECS)
    {
        return AutoOutcome {
            result: "not_due",
            removed: 0,
            freed_bytes: 0,
        };
    }
    let mut next = settings.clone();
    next.last_auto_run = Some(now);
    let _ = save_settings(paths, &next);
    let mut out = AutoOutcome {
        result: "ran",
        removed: 0,
        freed_bytes: 0,
    };
    for request in [
        Request {
            item: "downloads".into(),
            older_than_days: Some(settings.downloads_days),
            keep: None,
        },
        Request {
            item: "stage".into(),
            older_than_days: None,
            keep: None,
        },
    ] {
        if let Ok(p) = plan(paths, &request, now)
            && !p.nothing_to_do
            && let Ok(done) = apply(paths, &request, &p.plan_hash, now)
        {
            out.removed += done.removed;
            out.freed_bytes += done.freed_bytes;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// The clock of the tests: the real time (a folder made a moment ago must look recent), so nothing depends on the date the tests run.
    fn now() -> i64 {
        i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        )
        .unwrap()
    }

    struct Rig {
        root: PathBuf,
        paths: Paths,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("ssm-appstorage-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            let paths = Paths {
                downloads: root.join("cache/care/downloads"),
                stage: root.join("cache/care/stage"),
                plans: root.join("cache/care/plans"),
                runs: root.join("backups/care"),
                deltas: root.join("backups/deltas"),
                backups: root.join("backups"),
                finish_journal: root.join("backups/finish-journal.json"),
                cache_dirs: vec![root.join("cache/icons"), root.join("cache/controls")],
                cache_files: vec![
                    root.join("cache/library-index.json"),
                    root.join("cache/care-online.json"),
                ],
                names_list: root.join("cache/title-names.json"),
                settings: root.join("config/storage.json"),
            };
            for dir in [
                &paths.downloads,
                &paths.stage,
                &paths.plans,
                &paths.runs,
                &paths.deltas,
            ] {
                fs::create_dir_all(dir).unwrap();
            }
            Self { root, paths }
        }

        /// A file of `size` bytes whose modified time is `age_secs` before now().
        fn file(&self, path: &Path, size: usize, age_secs: i64) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut f = fs::File::create(path).unwrap();
            f.write_all(&vec![7u8; size]).unwrap();
            self.age(path, age_secs);
        }

        fn age(&self, path: &Path, age_secs: i64) {
            let wanted = std::time::UNIX_EPOCH
                + std::time::Duration::from_secs(u64::try_from(now() - age_secs).unwrap());
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(wanted)
                .unwrap();
        }

        fn dir_file(&self, dir: &Path, name: &str, size: usize, age_secs: i64) {
            self.file(&dir.join(name), size, age_secs);
            // The folder's own time follows its newest file.
            let wanted = std::time::UNIX_EPOCH
                + std::time::Duration::from_secs(u64::try_from(now() - age_secs).unwrap());
            let handle = fs::File::open(dir).unwrap();
            let _ = handle.set_modified(wanted);
        }

        fn run(&self, run: &str, card: &str, state: &str, plan_hash: &str, age_days: i64) {
            let dir = self.paths.runs.join(run);
            let started = chrono::DateTime::from_timestamp(now() - age_days * 86_400, 0)
                .unwrap()
                .to_rfc3339();
            let json = serde_json::json!({"version": 1, "run": run, "plan_hash": plan_hash, "stage_hash": plan_hash, "card": {"label": card, "size_bytes": 1}, "state": state, "started_at": started, "ops": []});
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("run.json"), json.to_string()).unwrap();
            fs::write(dir.join("old.bin"), vec![1u8; 1000]).unwrap();
            for name in ["run.json", "old.bin"] {
                self.age(&dir.join(name), age_days * 86_400);
            }
            let wanted = std::time::UNIX_EPOCH
                + std::time::Duration::from_secs(u64::try_from(now() - age_days * 86_400).unwrap());
            let _ = fs::File::open(&dir).unwrap().set_modified(wanted);
        }

        /// A delta file with a real header for `card` (`None`: an image file), `age_days` old, padded to `pad` bytes of data.
        fn delta(&self, name: &str, card: Option<&str>, age_days: i64) -> PathBuf {
            let path = self.paths.deltas.join(name);
            let created = u64::try_from(now() - age_days * 86_400).unwrap();
            let manifest = serde_json::json!({
                "format": 1, "kind": "install", "created": created, "tool": "test", "description": "test",
                "target": {"label": card, "source": "block_device", "device_size": 1, "mbr_signature": "00000000", "first_sector_sha256": "00", "base_offset": 0},
                "window": [0, 4096], "partitions": [], "ranges": [], "total_bytes": 0
            });
            let json = manifest.to_string();
            let mut bytes = Vec::new();
            bytes.extend_from_slice(b"SSMDELT1");
            bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
            bytes.extend_from_slice(json.as_bytes());
            // The data region starts at the next page boundary and has no ranges: the file ends there.
            let aligned = (bytes.len() as u64).div_ceil(4096) * 4096;
            bytes.resize(aligned as usize, 0);
            fs::write(&path, &bytes).unwrap();
            self.age(&path, age_days * 86_400);
            path
        }

        fn gone(&self, path: &Path) -> bool {
            fs::symlink_metadata(path).is_err()
        }

        fn free(&self, request: &Request) -> Outcome {
            let p = plan(&self.paths, request, now()).unwrap();
            apply(&self.paths, request, &p.plan_hash, now()).unwrap()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn req(item: &str) -> Request {
        Request {
            item: item.into(),
            older_than_days: None,
            keep: None,
        }
    }

    #[test]
    fn the_defaults_are_the_safe_ones_and_the_settings_survive_a_save() {
        let rig = Rig::new("settings");
        let s = load_settings(&rig.paths);
        assert_eq!(
            (
                s.auto_free,
                s.downloads_days,
                s.keep_per_card,
                s.last_auto_run
            ),
            (true, 30, 5, None)
        );
        let changed = change_settings(
            &rig.paths,
            &SettingsChange {
                auto_free: Some(false),
                downloads_days: Some(10),
                keep_per_card: Some(3),
            },
        )
        .unwrap();
        assert_eq!(
            (
                changed.auto_free,
                changed.downloads_days,
                changed.keep_per_card
            ),
            (false, 10, 3)
        );
        assert_eq!(load_settings(&rig.paths), changed);
        // Out of range is refused with three parts, and nothing changes.
        let err = change_settings(
            &rig.paths,
            &SettingsChange {
                keep_per_card: Some(0),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.kind, "invalid");
        assert!(!err.what.is_empty() && !err.safe.is_empty() && !err.next.is_empty());
        assert!(
            change_settings(
                &rig.paths,
                &SettingsChange {
                    downloads_days: Some(0),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(load_settings(&rig.paths).keep_per_card, 3);
    }

    #[test]
    fn downloads_older_than_the_days_go_and_the_new_and_the_in_use_stay() {
        let rig = Rig::new("downloads");
        rig.dir_file(&rig.paths.downloads.join("old"), "a.zip", 1000, 40 * 86_400);
        rig.dir_file(&rig.paths.downloads.join("fresh"), "b.zip", 500, 2 * 86_400);
        rig.dir_file(&rig.paths.downloads.join("busy"), "c.part", 300, 60);
        let request = Request {
            item: "downloads".into(),
            older_than_days: Some(30),
            keep: None,
        };
        let p = plan(&rig.paths, &request, now()).unwrap();
        assert_eq!(p.remove.len(), 1);
        assert!(p.remove[0].path.ends_with("old"));
        assert_eq!(p.bytes, 1000);
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("busy") && k.why.contains("last hour"))
        );
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("fresh") && k.why.contains("30 days"))
        );
        let done = apply(&rig.paths, &request, &p.plan_hash, now()).unwrap();
        assert_eq!((done.removed, done.freed_bytes), (1, 1000));
        assert!(rig.gone(&rig.paths.downloads.join("old")));
        assert!(
            !rig.gone(&rig.paths.downloads.join("fresh"))
                && !rig.gone(&rig.paths.downloads.join("busy"))
        );
        // Without an age, everything that is not recent goes (a manual "free up").
        let all = rig.free(&req("downloads"));
        assert_eq!(all.removed, 1);
        assert!(!rig.gone(&rig.paths.downloads.join("busy")));
    }

    #[test]
    fn a_staged_plan_is_kept_while_a_pending_plan_or_an_unfinished_run_names_it() {
        let rig = Rig::new("stage");
        for name in ["pending", "stopped", "done", "orphan"] {
            rig.dir_file(&rig.paths.stage.join(name), "f.bin", 100, 3 * 86_400);
        }
        // A saved plan that was never run, and a run that was stopped half way, both name their stage; a finished run does not.
        rig.file(&rig.paths.plans.join("pending.json"), 10, 86_400);
        rig.file(&rig.paths.plans.join("done.json"), 10, 86_400);
        rig.run("run-stopped", "SWITCHTEST", "applying", "stopped", 3);
        rig.run("run-done", "SWITCHTEST", "applied", "done", 3);
        let p = plan(&rig.paths, &req("stage"), now()).unwrap();
        let names: Vec<&str> = p
            .remove
            .iter()
            .map(|r| r.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(names, vec!["done", "orphan"], "{p:?}");
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("pending") && k.why.contains("waiting"))
        );
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("stopped") && k.why.contains("stopped"))
        );
        rig.free(&req("stage"));
        assert!(
            rig.gone(&rig.paths.stage.join("done")) && rig.gone(&rig.paths.stage.join("orphan"))
        );
        assert!(
            !rig.gone(&rig.paths.stage.join("pending"))
                && !rig.gone(&rig.paths.stage.join("stopped"))
        );
        // An old plan nobody ran no longer holds its files.
        rig.file(&rig.paths.plans.join("pending.json"), 10, 9 * 86_400);
        assert_eq!(
            plan(&rig.paths, &req("stage"), now()).unwrap().remove.len(),
            1
        );
    }

    #[test]
    fn saved_copies_keep_the_newest_n_of_every_card_and_never_the_newest_one() {
        let rig = Rig::new("deltas");
        for day in 1..=7 {
            rig.delta(&format!("a{day}.delta"), Some("SWITCHTEST"), day * 3);
        }
        rig.delta("b1.delta", Some("OTHER"), 40);
        rig.delta("img.delta", None, 50);
        let p = plan(
            &rig.paths,
            &Request {
                item: "undo_files".into(),
                older_than_days: None,
                keep: Some(3),
            },
            now(),
        )
        .unwrap();
        let names: Vec<&str> = p
            .remove
            .iter()
            .map(|r| r.path.rsplit('/').next().unwrap())
            .collect();
        // SWITCHTEST: the newest 3 (a1..a3) stay, a4..a7 go. The one copy of OTHER and the one image copy are the newest of their group and stay.
        assert_eq!(names, vec!["a4.delta", "a5.delta", "a6.delta", "a7.delta"]);
        assert_eq!(p.keep, Some(3));
        // Even keep = 1 leaves the newest of each card.
        let one = plan(
            &rig.paths,
            &Request {
                item: "undo_files".into(),
                older_than_days: None,
                keep: Some(1),
            },
            now(),
        )
        .unwrap();
        assert_eq!(one.remove.len(), 6);
        assert!(
            one.kept
                .iter()
                .any(|k| k.path.ends_with("a1.delta") && k.why.contains("newest copy"))
        );
        assert!(one.kept.iter().any(|k| k.path.ends_with("b1.delta")));
        assert!(one.kept.iter().any(|k| k.path.ends_with("img.delta")));
        let status = status(&rig.paths, now());
        let item = status.items.iter().find(|i| i.id == "undo_files").unwrap();
        assert_eq!(item.entries.len(), 9);
        assert_eq!(
            item.entries.iter().filter(|e| e.keep).count(),
            7,
            "the setting (5) keeps 5 of SWITCHTEST, the other two groups keep their one"
        );
    }

    #[test]
    fn an_undo_file_an_unfinished_move_still_needs_and_an_unreadable_one_are_kept() {
        let rig = Rig::new("journal");
        for day in 1..=3 {
            rig.delta(&format!("c{day}.delta"), Some("SWITCHTEST"), day * 3);
        }
        rig.file(&rig.paths.deltas.join("junk.delta"), 5000, 90 * 86_400);
        rig.file(&rig.paths.deltas.join("notes.txt"), 10, 90 * 86_400);
        let journal = serde_json::json!({"version": 1, "entries": [{"id": "e1", "kind": "move", "label": "SWITCHTEST", "application_id": "0100000000000000", "built_at": 1,
            "delta_path": rig.paths.deltas.join("c3.delta").display().to_string()}]});
        fs::write(&rig.paths.finish_journal, journal.to_string()).unwrap();
        let p = plan(
            &rig.paths,
            &Request {
                item: "undo_files".into(),
                older_than_days: None,
                keep: Some(1),
            },
            now(),
        )
        .unwrap();
        let names: Vec<&str> = p
            .remove
            .iter()
            .map(|r| r.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(
            names,
            vec!["c2.delta"],
            "c3 is needed, c1 is the newest, junk and notes are not undo files it can read"
        );
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("c3.delta") && k.why.contains("not finished"))
        );
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("junk.delta") && k.why.contains("could not be read"))
        );
        // A damaged journal is a refusal, never a guess.
        fs::write(&rig.paths.finish_journal, "{not json").unwrap();
        assert_eq!(
            plan(&rig.paths, &req("undo_files"), now())
                .unwrap_err()
                .kind,
            "refused"
        );
        assert!(!rig.gone(&rig.paths.deltas.join("c2.delta")));
    }

    #[test]
    fn saved_runs_keep_the_newest_per_card_and_every_unfinished_one() {
        let rig = Rig::new("runs");
        for day in 1..=5 {
            rig.run(
                &format!("r{day}"),
                "SWITCHTEST",
                "applied",
                &format!("h{day}"),
                day * 2,
            );
        }
        rig.run("old-stopped", "SWITCHTEST", "undoing", "hx", 50);
        rig.run("lone", "SWITCH2", "applied", "hy", 60);
        fs::create_dir_all(rig.paths.runs.join("mystery")).unwrap();
        fs::write(rig.paths.runs.join("mystery/x"), "?").unwrap();
        let p = plan(
            &rig.paths,
            &Request {
                item: "saved_runs".into(),
                older_than_days: None,
                keep: Some(2),
            },
            now(),
        )
        .unwrap();
        let names: Vec<&str> = p
            .remove
            .iter()
            .map(|r| r.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(names, vec!["r3", "r4", "r5"]);
        assert!(p.kept.iter().any(
            |k| k.path.ends_with("old-stopped") && k.why.contains("stopped before it finished")
        ));
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("mystery") && k.why.contains("not a saved run"))
        );
        assert!(
            p.kept
                .iter()
                .any(|k| k.path.ends_with("lone") && k.why.contains("newest copy"))
        );
    }

    #[test]
    fn caches_and_the_names_list_free_only_their_own_listed_paths() {
        let rig = Rig::new("caches");
        rig.dir_file(&rig.root.join("cache/icons"), "a.jpg", 100, 5 * 86_400);
        rig.dir_file(
            &rig.root.join("cache/controls/ABCD"),
            "b.json",
            100,
            5 * 86_400,
        );
        rig.file(&rig.root.join("cache/library-index.json"), 50, 86_400);
        rig.file(&rig.root.join("cache/title-names.json"), 400, 86_400);
        // Files the app must keep sit next to them and are never listed.
        rig.file(&rig.root.join("cache/care-packages.json"), 40, 86_400);
        rig.file(&rig.root.join("config/names-db.json"), 20, 86_400);
        let done = rig.free(&req("app_caches"));
        assert_eq!(done.freed_bytes, 250);
        assert!(
            rig.gone(&rig.root.join("cache/icons"))
                && rig.gone(&rig.root.join("cache/library-index.json"))
        );
        assert!(
            !rig.gone(&rig.root.join("cache/care-packages.json"))
                && !rig.gone(&rig.root.join("cache/title-names.json"))
        );
        assert_eq!(rig.free(&req("names_db")).freed_bytes, 400);
        assert!(!rig.gone(&rig.root.join("config/names-db.json")));
    }

    #[test]
    fn the_backups_are_shown_with_sizes_and_never_removed() {
        let rig = Rig::new("backups");
        rig.file(
            &rig.paths.backups.join("emummc-card-BEFORE-firmware.img"),
            3000,
            40 * 86_400,
        );
        rig.file(
            &rig.paths
                .backups
                .join("emummc-card-BEFORE-firmware.img.sha256"),
            70,
            40 * 86_400,
        );
        rig.file(
            &rig.paths.backups.join("rehearsal/lab.img"),
            2000,
            40 * 86_400,
        );
        rig.delta("x.delta", Some("S"), 1);
        let status = status(&rig.paths, now());
        let backups = status.items.iter().find(|i| i.id == "backups").unwrap();
        assert!(!backups.freeable);
        assert_eq!(
            backups.bytes, 5070,
            "the deltas and the care runs are counted on their own rows"
        );
        assert_eq!(backups.biggest[0].name, "emummc-card-BEFORE-firmware.img");
        let err = plan(&rig.paths, &req("backups"), now()).unwrap_err();
        assert_eq!(err.kind, "refused");
        assert!(apply(&rig.paths, &req("backups"), "storage-x", now()).is_err());
        assert!(!rig.gone(&rig.paths.backups.join("emummc-card-BEFORE-firmware.img")));
        assert!(plan(&rig.paths, &req("keys"), now()).is_err_and(|e| e.kind == "invalid"));
    }

    #[test]
    fn apply_needs_the_hash_of_the_plan_it_would_make_now() {
        let rig = Rig::new("hash");
        rig.dir_file(&rig.paths.downloads.join("one"), "a", 100, 5 * 86_400);
        let p = plan(&rig.paths, &req("downloads"), now()).unwrap();
        for wrong in ["", "storage-0000", "x"] {
            assert_eq!(
                apply(&rig.paths, &req("downloads"), wrong, now())
                    .unwrap_err()
                    .kind,
                "stale"
            );
        }
        // A folder that changed after the plan changes the hash, so the old confirmation is refused and nothing is removed.
        rig.dir_file(&rig.paths.downloads.join("two"), "b", 100, 5 * 86_400);
        assert_eq!(
            apply(&rig.paths, &req("downloads"), &p.plan_hash, now())
                .unwrap_err()
                .kind,
            "stale"
        );
        assert!(
            !rig.gone(&rig.paths.downloads.join("one"))
                && !rig.gone(&rig.paths.downloads.join("two"))
        );
        // The same plan twice has the same hash.
        assert_eq!(
            plan(&rig.paths, &req("downloads"), now())
                .unwrap()
                .plan_hash,
            plan(&rig.paths, &req("downloads"), now())
                .unwrap()
                .plan_hash
        );
        // A plan for another item or other rules is another hash.
        assert_ne!(
            plan(
                &rig.paths,
                &Request {
                    item: "downloads".into(),
                    older_than_days: Some(2),
                    keep: None
                },
                now()
            )
            .unwrap()
            .plan_hash,
            p.plan_hash
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_and_anything_outside_the_app_s_folders_is_never_followed_or_removed() {
        use std::os::unix::fs::symlink;
        let rig = Rig::new("links");
        let outside = rig.root.join("outside");
        rig.dir_file(&outside, "precious.txt", 100, 90 * 86_400);
        // A link as a child of the downloads folder, a folder holding a link, and a link as the cache folder itself.
        symlink(&outside, rig.paths.downloads.join("link")).unwrap();
        rig.dir_file(&rig.paths.downloads.join("holds"), "x", 10, 90 * 86_400);
        symlink(&outside, rig.paths.downloads.join("holds/inner")).unwrap();
        rig.dir_file(&rig.paths.downloads.join("plain"), "y", 10, 90 * 86_400);
        let p = plan(&rig.paths, &req("downloads"), now()).unwrap();
        let removed: Vec<&str> = p
            .remove
            .iter()
            .map(|r| r.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(removed, vec!["plain"]);
        assert!(p.kept.iter().filter(|k| k.why.contains("link")).count() >= 2);
        rig.free(&req("downloads"));
        assert!(
            !rig.gone(&outside.join("precious.txt")),
            "the target of a link is never touched"
        );
        assert!(
            !rig.gone(&rig.paths.downloads.join("link"))
                && !rig.gone(&rig.paths.downloads.join("holds"))
        );
        // A downloads folder that is itself a link is treated as empty.
        let real = rig.root.join("real-downloads");
        rig.dir_file(&real.join("a"), "f", 10, 90 * 86_400);
        fs::remove_dir_all(&rig.paths.downloads).unwrap();
        symlink(&real, &rig.paths.downloads).unwrap();
        assert!(
            plan(&rig.paths, &req("downloads"), now())
                .unwrap()
                .nothing_to_do
        );
        assert!(!rig.gone(&real.join("a")));
    }

    #[test]
    fn apply_refuses_a_path_that_is_not_a_direct_child_of_the_items_folder() {
        let rig = Rig::new("outside");
        assert!(allowed(
            &rig.paths,
            "downloads",
            &rig.paths.downloads.join("x")
        ));
        assert!(
            !allowed(&rig.paths, "downloads", &rig.paths.downloads.join("x/y")),
            "a grandchild"
        );
        assert!(!allowed(
            &rig.paths,
            "downloads",
            &rig.root.join("elsewhere")
        ));
        assert!(!allowed(
            &rig.paths,
            "downloads",
            &rig.paths.downloads.join("..")
        ));
        assert!(
            !allowed(&rig.paths, "downloads", &rig.paths.stage.join("x")),
            "another item's folder"
        );
        assert!(
            !allowed(&rig.paths, "undo_files", &rig.paths.deltas.join("x.img")),
            "not a delta file"
        );
        assert!(!allowed(
            &rig.paths,
            "app_caches",
            &rig.root.join("cache/care-packages.json")
        ));
        assert!(!allowed(
            &rig.paths,
            "backups",
            &rig.paths.backups.join("a.img")
        ));
        assert!(!allowed(
            &rig.paths,
            "keys",
            &rig.root.join("keys/prod.keys")
        ));
    }

    #[test]
    fn the_automatic_run_touches_only_downloads_and_stage_once_a_day_and_not_when_off() {
        let rig = Rig::new("auto");
        rig.dir_file(&rig.paths.downloads.join("old"), "a", 1000, 40 * 86_400);
        rig.dir_file(&rig.paths.downloads.join("new"), "a", 1000, 5 * 86_400);
        rig.dir_file(&rig.paths.stage.join("orphan"), "a", 500, 3 * 86_400);
        rig.dir_file(&rig.root.join("cache/icons"), "i.jpg", 100, 40 * 86_400);
        for day in 1..=8 {
            rig.delta(&format!("d{day}.delta"), Some("SWITCHTEST"), 10 + day);
            rig.run(
                &format!("r{day}"),
                "SWITCHTEST",
                "applied",
                &format!("h{day}"),
                10 + day,
            );
        }
        let out = auto_run(&rig.paths, now());
        assert_eq!((out.result, out.removed, out.freed_bytes), ("ran", 2, 1500));
        assert!(
            rig.gone(&rig.paths.downloads.join("old")) && rig.gone(&rig.paths.stage.join("orphan"))
        );
        // Nothing else was touched: the recent download, the caches, every undo file and every saved run.
        assert!(
            !rig.gone(&rig.paths.downloads.join("new")) && !rig.gone(&rig.root.join("cache/icons"))
        );
        assert_eq!(fs::read_dir(&rig.paths.deltas).unwrap().count(), 8);
        assert_eq!(fs::read_dir(&rig.paths.runs).unwrap().count(), 8);
        // Once a day.
        rig.dir_file(&rig.paths.downloads.join("old2"), "a", 10, 40 * 86_400);
        assert_eq!(auto_run(&rig.paths, now() + 3600).result, "not_due");
        assert!(!rig.gone(&rig.paths.downloads.join("old2")));
        assert_eq!(auto_run(&rig.paths, now() + 86_401).result, "ran");
        // Off means off.
        change_settings(
            &rig.paths,
            &SettingsChange {
                auto_free: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        rig.dir_file(&rig.paths.downloads.join("old3"), "a", 10, 400 * 86_400);
        assert_eq!(auto_run(&rig.paths, now() + 10 * 86_400).result, "off");
        assert!(!rig.gone(&rig.paths.downloads.join("old3")));
    }

    #[test]
    fn status_adds_up_what_the_app_keeps_and_what_freeing_would_give() {
        let rig = Rig::new("status");
        rig.dir_file(&rig.paths.downloads.join("a"), "f", 1000, 40 * 86_400);
        rig.dir_file(&rig.paths.stage.join("s"), "f", 500, 3 * 86_400);
        rig.file(&rig.root.join("cache/title-names.json"), 200, 1000);
        let s = status(&rig.paths, now());
        assert_eq!(
            s.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ITEMS.to_vec()
        );
        let by = |id: &str| s.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(
            (by("downloads").bytes, by("downloads").would_free),
            (1000, 1000)
        );
        assert_eq!((by("stage").bytes, by("stage").would_free), (500, 500));
        assert_eq!(
            (by("names_db").bytes, by("names_db").would_free),
            (200, 200)
        );
        assert!(by("downloads").freeable && !by("backups").freeable);
        assert_eq!(s.total_bytes, 1700);
        assert!(s.message.contains("1.7 KB"), "{}", s.message);
        assert!(s.settings.auto_free);
    }
}
