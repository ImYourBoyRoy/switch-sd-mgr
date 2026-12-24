// ./src-tauri/src/core/carefirmware.rs
//! Firmware ("firmware") for "make this card current": proving a downloaded system update and placing it in the card's `firmware/` folder.
//! Operational Notes: phase 6 of docs/DESIGN_SD_CARE.md (8.4 and 9.4). The firmware source is the stable GitHub releases of `THZoria/NX_Firmware`
//! (`firmware::DEFAULT_FIRMWARE_REPO`); each release has one `Firmware.<version>.zip` and GitHub's own `sha256:` digest for it. Nothing here
//! touches a card except `place`, which only READS the card to decide the operations (the one writer is `carewrite`, behind `WritableCard`).
//! A release is accepted only when every one of these holds ("byte exact or refuse"):
//! 1. `checksum`: the archive's SHA-256 equals the digest the host published, and its size is the size the host reported (`carestage::fetch_verified`);
//! 2. `archive`: the zip is structurally sound and every entry reads to its end with a good CRC;
//! 3. `contents`: it looks like a system update and nothing else: only `<32 hex>.nca` and `<32 hex>.cnmt.nca` files at the top, a plausible count,
//!    at least one content meta, no key-like name anywhere (`firmware::is_key_file_name`), no path that leaves the folder, no link or folder entry;
//!    and every NCA's own SHA-256 starts with its file name (an NCA is named by the first 16 bytes of its hash), which proves each file is unchanged;
//! 4. `space`: what it unpacks to fits in the card's free space.
//!
//! The placement puts the files in `firmware/` (the folder Daybreak installs from): `.nca` files already there that the new set does not have are
//! removed (saved first, so the undo puts them back); every other file or folder in `firmware/` is never touched. The files are streamed (never the
//! whole archive in memory), staged on this computer, written to the card under a temporary name and read back by hash by the writer, and the
//! card's own record gets the item `system_software` with every file's hash. Nothing on the console changes until the person runs Daybreak.
use super::cardrecord::{RecordFile, RecordItem};
use super::carestage::{
    DownloadSpec, Event, ItemFile, Proof, Proven, Sources, StageError, StageItem,
};
use super::carewrite::{self, Blob, CareDirs, Op, StageDir};
use super::firmware::{self, FirmwareRelease};
use super::utils;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

/// The route of a firmware item that is installed into the card's emuMMC offline (`api::emummc_firmware`); any other route puts the files in
/// the card's `firmware/` folder for Daybreak.
pub const ROUTE_EMUMMC: &str = "emummc";
/// The item id of the firmware in a plan, a step and the card's record.
pub const ITEM_ID: &str = "system_software";
/// The words a plan uses for it.
pub const ITEM_NAME: &str = "Firmware";
/// The `kind` of a staged item that is placed by this module.
pub const KIND: &str = "system";
/// The folder Daybreak installs from, below the card root.
pub const FOLDER: &str = "firmware";
/// How few and how many files a system update may plausibly have (a real one has a few hundred).
pub const MIN_FILES: usize = 20;
pub const MAX_FILES: usize = 2000;
/// The most a system update may unpack to (the downloader's own safety limit for one file is the same).
pub const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const CHUNK: usize = 256 * 1024;

/// What went wrong with a release, as a stable code and plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub code: &'static str,
    pub message: String,
}

fn problem(code: &'static str, message: impl Into<String>) -> Problem {
    Problem {
        code,
        message: message.into(),
    }
}

impl Problem {
    /// The same finding as a staging error for the build.
    pub fn into_stage(self, item: &str) -> StageError {
        StageError {
            code: self.code,
            item: Some(item.to_string()),
            message: self.message,
        }
    }
}

/// The plain steps to finish on the console (the app shows them in its own words; the command line and agents get these).
pub const DAYBREAK_STEPS: [&str; 6] = [
    "Put the card in the console and start Atmosphere (through Hekate).",
    "Open the homebrew menu (hold R while opening a game, or use the album) and start Daybreak.",
    "Choose \"Install\" and pick the \"firmware\" folder on the card.",
    "Turn on \"Preserve settings\" so your saves and settings are kept.",
    "Choose \"Install (FAT32 + exFAT)\" when the card is formatted FAT32 or exFAT; if you are not sure, read what Daybreak offers and keep the default.",
    "Let it finish and restart. Do not turn the console off while it installs.",
];

// ---------------------------------------------------------------------------------------------
// The archive's layout (from its central directory, nothing is unpacked)

/// One file of a system update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// The name the file gets on the card (lower case: `<32 hex>.nca` or `<32 hex>.cnmt.nca`).
    pub name: String,
    /// Position in the archive.
    pub index: usize,
    pub size: u64,
    /// The 32 hex characters of the name: the start of the NCA's own SHA-256.
    pub id: String,
    /// A content meta (`.cnmt.nca`).
    pub meta: bool,
}

/// What the archive holds, in the order of its entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub entries: Vec<Entry>,
    pub total_bytes: u64,
    pub nca_files: usize,
    pub meta_files: usize,
}

/// `<32 hex>.nca` or `<32 hex>.cnmt.nca`, in any case: the id (lower case) and whether it is a content meta.
fn parse_name(name: &str) -> Option<(String, bool)> {
    let lower = name.to_ascii_lowercase();
    let (stem, meta) = match lower.strip_suffix(".cnmt.nca") {
        Some(stem) => (stem, true),
        None => (lower.strip_suffix(".nca")?, false),
    };
    (stem.len() == 32 && stem.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| (stem.to_string(), meta))
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<File>, Problem> {
    let file = File::open(path).map_err(|e| {
        problem(
            "archive_damaged",
            format!("the downloaded file could not be opened ({e})"),
        )
    })?;
    zip::ZipArchive::new(file).map_err(|e| {
        problem(
            "archive_damaged",
            format!("it is not a complete zip file ({e})"),
        )
    })
}

/// Reads the archive's central directory and applies the rules of check 3 to every entry name. Reads no file content.
pub fn read_layout(path: &Path) -> Result<Layout, Problem> {
    let mut archive = open_zip(path)?;
    if archive.len() > MAX_FILES {
        return Err(problem(
            "not_a_system_update",
            format!(
                "it holds {} entries, far more than a system update ever has (at most {MAX_FILES})",
                archive.len()
            ),
        ));
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|e| problem("archive_damaged", format!("an entry cannot be read ({e})")))?;
        let name = utils::entry_name(&entry);
        // A key file, a console dump or a certificate is never kept, whatever else the archive looks like.
        if firmware::is_key_file_name(&name) {
            return Err(problem(
                "key_file",
                format!(
                    "it contains {name:?}, which looks like a console key or private console data"
                ),
            ));
        }
        let leaves = name.starts_with('/')
            || name.starts_with('\\')
            || name.contains(':')
            || name.contains('\0')
            || name.split(['/', '\\']).any(|part| part == "..");
        if leaves {
            return Err(problem(
                "unsafe_name",
                format!(
                    "it contains {name:?}, a path that could leave the folder it is unpacked into"
                ),
            ));
        }
        let mode_type = entry.unix_mode().map_or(0, |mode| mode & 0o170000);
        if entry.is_dir() || name.contains('/') || name.contains('\\') {
            return Err(problem(
                "not_a_system_update",
                format!(
                    "it contains {name:?}, a folder or a file inside a folder; a system update is only loose .nca files"
                ),
            ));
        }
        if mode_type != 0 && mode_type != 0o100000 {
            return Err(problem(
                "not_a_system_update",
                format!("{name:?} is a link or a special file, not a plain file"),
            ));
        }
        if entry.encrypted() {
            return Err(problem(
                "not_a_system_update",
                format!("{name:?} is password protected, which a system update never is"),
            ));
        }
        let Some((id, meta)) = parse_name(&name) else {
            return Err(problem(
                "not_a_system_update",
                format!(
                    "it contains {name:?}, which is not a system update file (those are named by 32 hex characters and end in .nca or .cnmt.nca)"
                ),
            ));
        };
        let size = entry.size();
        if size == 0 {
            return Err(problem("not_a_system_update", format!("{name:?} is empty")));
        }
        let card_name = if meta {
            format!("{id}.cnmt.nca")
        } else {
            format!("{id}.nca")
        };
        if !seen.insert(card_name.clone()) {
            return Err(problem(
                "not_a_system_update",
                format!(
                    "{card_name} appears twice (names that differ only by case are the same file on the card)"
                ),
            ));
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err(problem(
                "not_a_system_update",
                "it unpacks to more than 2 GB, far more than a system update",
            ));
        }
        entries.push(Entry {
            name: card_name,
            index,
            size,
            id,
            meta,
        });
    }
    let meta_files = entries.iter().filter(|e| e.meta).count();
    if entries.len() < MIN_FILES || meta_files == 0 {
        return Err(problem(
            "not_a_system_update",
            format!(
                "it holds {} files ({meta_files} content metas), too few for a system update (at least {MIN_FILES} files and one content meta)",
                entries.len()
            ),
        ));
    }
    // Stage and place in a stable order.
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Layout {
        total_bytes: total,
        nca_files: entries.len() - meta_files,
        meta_files,
        entries,
    })
}

// ---------------------------------------------------------------------------------------------
// Reading and unpacking, streaming

/// Reads one entry to its end, hashing as it goes (and writing to `out` when given): the CRC is checked by the zip reader at the end, the size must be
/// the size the directory gave, and the SHA-256 must start with the file's own name.
fn stream_entry(
    archive: &mut zip::ZipArchive<File>,
    entry: &Entry,
    mut out: Option<&mut File>,
    cancel: &dyn Fn() -> bool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Blob, Problem> {
    let mut reader = archive.by_index(entry.index).map_err(|e| {
        problem(
            "archive_damaged",
            format!("{} cannot be read ({e})", entry.name),
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        if cancel() {
            return Err(problem("cancelled", "The preparation was stopped."));
        }
        let read = reader.read(&mut buffer).map_err(|e| {
            problem(
                "archive_damaged",
                format!("{} is damaged inside the archive ({e})", entry.name),
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        if let Some(file) = out.as_deref_mut() {
            file.write_all(&buffer[..read]).map_err(|e| {
                problem(
                    "io",
                    format!("{} could not be written on this computer ({e})", entry.name),
                )
            })?;
        }
        size += read as u64;
        if size > entry.size {
            return Err(problem(
                "archive_damaged",
                format!(
                    "{} is larger inside the archive than its directory says",
                    entry.name
                ),
            ));
        }
        on_bytes(read as u64);
    }
    if size != entry.size {
        return Err(problem(
            "archive_damaged",
            format!(
                "{} is shorter inside the archive than its directory says",
                entry.name
            ),
        ));
    }
    let sha256 = hex::encode(hasher.finalize());
    if !sha256.starts_with(&entry.id) {
        return Err(problem(
            "content_mismatch",
            format!(
                "{} does not match its own name (a system update file is named by the start of its own SHA-256), so it is not the unchanged file",
                entry.name
            ),
        ));
    }
    Ok(Blob { sha256, size })
}

/// Reads every entry to its end (CRC and content id) and writes nothing. Used by `firmware_fetch`.
pub fn read_through(
    path: &Path,
    layout: &Layout,
    cancel: &dyn Fn() -> bool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<(), Problem> {
    let mut archive = open_zip(path)?;
    for entry in &layout.entries {
        stream_entry(&mut archive, entry, None, cancel, on_bytes)?;
    }
    Ok(())
}

/// One unpacked file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub name: String,
    pub blob: Blob,
}

/// Unpacks every entry into the staging folder (`files/firmware/<name>`), streaming, checking each file as it goes.
pub fn stage_files(
    path: &Path,
    layout: &Layout,
    stage: &StageDir,
    cancel: &dyn Fn() -> bool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Vec<Staged>, Problem> {
    let mut archive = open_zip(path)?;
    let mut staged = Vec::with_capacity(layout.entries.len());
    for entry in &layout.entries {
        let stage_file = format!("{FOLDER}/{}", entry.name);
        let target = stage
            .file_path(&stage_file)
            .map_err(|e| problem("unsafe_name", e))?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                problem(
                    "io",
                    format!("The staging folder could not be made on this computer ({e})"),
                )
            })?;
        }
        let mut file = File::create(&target).map_err(|e| {
            problem(
                "io",
                format!("{} could not be staged on this computer ({e})", entry.name),
            )
        })?;
        let blob = stream_entry(&mut archive, entry, Some(&mut file), cancel, on_bytes)?;
        file.flush().map_err(|e| {
            problem(
                "io",
                format!("{} could not be staged on this computer ({e})", entry.name),
            )
        })?;
        staged.push(Staged {
            name: entry.name.clone(),
            blob,
        });
    }
    Ok(staged)
}

// ---------------------------------------------------------------------------------------------
// The card's firmware folder (read-only)

/// What the card's `firmware/` folder holds (counts only; nothing is opened).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FolderFacts {
    pub present: bool,
    /// `.nca` files at the top of the folder (what a new set replaces).
    pub nca_files: usize,
    pub nca_bytes: u64,
    /// Other files at the top (kept unless the person approved emptying the folder).
    pub other_files: usize,
    /// Folders and links inside it (kept unless the person approved emptying the folder).
    pub folders: usize,
    /// Every regular file in the folder, at any depth (what an approved emptying removes, each saved first).
    pub all_files: usize,
    pub all_bytes: u64,
}

impl FolderFacts {
    /// True when the folder holds nothing at all (an absent folder is empty).
    pub fn is_empty(&self) -> bool {
        self.nca_files + self.other_files + self.folders == 0
    }
}

/// The kind of one thing in the folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Dir,
    Other,
}

/// The most files an approved emptying of the folder will save and remove (a system update is a few hundred).
pub const MAX_EMPTY_FILES: usize = 20_000;
/// The deepest folder inside `firmware/` an approved emptying will walk.
const MAX_DEPTH: usize = 12;

/// Every regular file below `dir` (path relative to the card root, size), sorted by path. A link or other special entry makes the whole walk fail
/// with its path, because it cannot be saved and put back exactly.
fn walk_files(
    root: &Path,
    rel_dir: &str,
    depth: usize,
    out: &mut Vec<(String, u64)>,
) -> Result<(), Problem> {
    if depth > MAX_DEPTH || out.len() > MAX_EMPTY_FILES {
        return Err(problem(
            "firmware_too_big",
            format!(
                "The firmware folder holds more than {MAX_EMPTY_FILES} files or folders nested deeper than {MAX_DEPTH} levels, so it cannot be emptied safely."
            ),
        ));
    }
    let entries = fs::read_dir(root.join(rel_dir)).map_err(|e| {
        problem(
            "card_unreadable",
            format!("{rel_dir} on the card could not be read ({e})"),
        )
    })?;
    let mut names: Vec<(String, fs::Metadata)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| {
            problem(
                "card_unreadable",
                format!("{rel_dir} on the card could not be read ({e})"),
            )
        })?;
        let name = entry.file_name().to_string_lossy().to_string();
        let meta = fs::symlink_metadata(entry.path()).map_err(|e| {
            problem(
                "card_unreadable",
                format!("{rel_dir}/{name} on the card could not be read ({e})"),
            )
        })?;
        names.push((name, meta));
    }
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, meta) in names {
        let rel = format!("{rel_dir}/{name}");
        if meta.is_dir() {
            walk_files(root, &rel, depth + 1, out)?;
        } else if meta.is_file() {
            out.push((rel, meta.len()));
        } else {
            return Err(problem(
                "firmware_unsafe_entry",
                format!(
                    "{rel} on the card is a link or a special entry, which cannot be saved and put back exactly, so the firmware folder cannot be emptied safely."
                ),
            ));
        }
    }
    Ok(())
}

struct Listing {
    /// The folder's own spelling on the card.
    dir: String,
    /// Lower-case name to (the card's spelling, kind, size).
    things: BTreeMap<String, (String, Kind, u64)>,
}

fn list_folder(root: &Path) -> Result<Listing, Problem> {
    let dir = match carewrite::resolve_existing(root, FOLDER) {
        carewrite::Resolved::Path(path) => path,
        carewrite::Resolved::Ambiguous(both) => {
            return Err(problem(
                "name_clash",
                format!(
                    "The card has two entries that differ only by upper and lower case ({both}), so the firmware folder cannot be used safely."
                ),
            ));
        }
    };
    let path = root.join(&dir);
    let mut things = BTreeMap::new();
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(problem(
                "firmware_not_folder",
                format!(
                    "{dir} on the card is a file, not a folder, so the system update cannot be put there."
                ),
            ));
        }
        Err(_) => return Ok(Listing { dir, things }),
    }
    let entries = fs::read_dir(&path).map_err(|e| {
        problem(
            "card_unreadable",
            format!("The firmware folder could not be read ({e})"),
        )
    })?;
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let kind = if meta.is_file() {
            Kind::File
        } else if meta.is_dir() {
            Kind::Dir
        } else {
            Kind::Other
        };
        things.insert(name.to_ascii_lowercase(), (name, kind, meta.len()));
    }
    Ok(Listing { dir, things })
}

fn is_nca(lower: &str) -> bool {
    lower.ends_with(".nca")
}

/// Counts of the card's firmware folder (a folder that cannot be read counts as absent).
pub fn folder_facts(root: &Path) -> FolderFacts {
    let Ok(listing) = list_folder(root) else {
        return FolderFacts::default();
    };
    let mut facts = FolderFacts {
        present: !listing.things.is_empty() || root.join(&listing.dir).is_dir(),
        ..Default::default()
    };
    for (lower, (_, kind, size)) in &listing.things {
        match kind {
            Kind::File if is_nca(lower) => {
                facts.nca_files += 1;
                facts.nca_bytes += size;
            }
            Kind::File => facts.other_files += 1,
            Kind::Dir | Kind::Other => facts.folders += 1,
        }
    }
    let mut all = Vec::new();
    if walk_files(root, &listing.dir, 0, &mut all).is_ok() {
        facts.all_files = all.len();
        facts.all_bytes = all.iter().map(|(_, size)| size).sum();
    } else {
        // Too many entries or a link: count what is known from the top level; the plan's own check refuses the emptying with the reason.
        facts.all_files = facts.nca_files + facts.other_files;
        facts.all_bytes = facts.nca_bytes;
    }
    facts
}

/// The folder's top-level files with their sizes, sorted: a cheap fingerprint of the folder for the plan's hash (the build and the apply compare bytes).
pub fn folder_listing(root: &Path) -> Vec<(String, u64)> {
    let Ok(listing) = list_folder(root) else {
        return Vec::new();
    };
    listing
        .things
        .into_iter()
        .filter(|(_, (_, kind, _))| *kind == Kind::File)
        .map(|(lower, (_, _, size))| (lower, size))
        .collect()
}

/// Every file in the folder at any depth with its size, sorted (names in lower case, relative to the folder): the plan's fingerprint when the
/// folder may be emptied, so a change inside a sub-folder makes the plan stale. A folder that cannot be walked gives what the top level shows.
pub fn folder_tree_listing(root: &Path) -> Vec<(String, u64)> {
    let Ok(listing) = list_folder(root) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    if walk_files(root, &listing.dir, 0, &mut all).is_err() {
        return folder_listing(root);
    }
    let strip = listing.dir.len() + 1;
    let mut out: Vec<(String, u64)> = all
        .into_iter()
        .map(|(rel, size)| (rel[strip..].to_ascii_lowercase(), size))
        .collect();
    out.sort();
    out
}

/// True when the card already holds exactly the files of this record entry (same version, every file there with the recorded hash) and no other
/// `.nca` file is in the folder: placing the same release again would change nothing. Reads and hashes the recorded files.
pub fn is_placed(root: &Path, entry: &RecordItem, version: &str) -> bool {
    if entry.version.as_deref() != Some(version) || entry.files.is_empty() {
        return false;
    }
    let Ok(listing) = list_folder(root) else {
        return false;
    };
    let recorded: BTreeSet<String> = entry
        .files
        .iter()
        .filter_map(|f| f.path.rsplit('/').next().map(str::to_ascii_lowercase))
        .collect();
    let extra = listing.things.iter().any(|(lower, (_, kind, _))| {
        *kind == Kind::File && is_nca(lower) && !recorded.contains(lower)
    });
    if extra {
        return false;
    }
    entry.files.iter().all(|file| {
        let Some(expected) = file.sha256.as_deref() else {
            return false;
        };
        matches!(
            carewrite::file_state(root, &file.path),
            Ok(Some(blob)) if blob.sha256.eq_ignore_ascii_case(expected)
        )
    })
}

// ---------------------------------------------------------------------------------------------
// Deciding the operations (reads the card, writes nothing)

/// What placing a staged system update does to the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// Removals first (older `.nca` files, each saved before it goes), then the files put in place.
    pub ops: Vec<Op>,
    pub files: Vec<ItemFile>,
    pub record_files: Vec<RecordFile>,
    pub created: usize,
    pub replaced: usize,
    pub same: usize,
    pub removed: usize,
    /// Bytes that will be written.
    pub bytes: u64,
    /// Things in the folder that are not system update files (named, never touched).
    pub left_alone: Vec<String>,
}

impl Placement {
    /// A placement that changes nothing on the card (the emuMMC route: the system update only has to be downloaded and proven here).
    pub fn none() -> Self {
        Placement {
            ops: Vec::new(),
            files: Vec::new(),
            record_files: Vec::new(),
            created: 0,
            replaced: 0,
            same: 0,
            removed: 0,
            bytes: 0,
            left_alone: Vec::new(),
        }
    }
}

/// Decides, from the card's own folder, what to put and what to remove. Without `replace_all`, a `.nca` file the new set does not have is removed
/// (its old bytes are saved by the writer); a file with the same name and other bytes is replaced; identical files are left; everything else in the
/// folder is never touched. With `replace_all` (the person approved emptying the folder) EVERY file in it, at any depth, that is not an identical
/// file of the new set is removed too, each saved first by the writer so Undo puts it back exactly; empty sub-folders are kept as they are.
pub fn place(root: &Path, staged: &[Staged], replace_all: bool) -> Result<Placement, Problem> {
    let listing = list_folder(root)?;
    let new_names: BTreeSet<&str> = staged.iter().map(|s| s.name.as_str()).collect();
    let mut placement = Placement {
        ops: Vec::new(),
        files: Vec::new(),
        record_files: Vec::new(),
        created: 0,
        replaced: 0,
        same: 0,
        removed: 0,
        bytes: 0,
        left_alone: Vec::new(),
    };
    let mut removals: Vec<Op> = Vec::new();
    let mut remove_rel =
        |placement: &mut Placement, rel: String, reason: &str| -> Result<(), Problem> {
            let old =
                carewrite::file_state(root, &rel).map_err(|e| problem("card_unreadable", e))?;
            if let Some(old) = old {
                placement.removed += 1;
                placement.files.push(ItemFile {
                    path: rel.clone(),
                    sha256: old.sha256.clone(),
                    size: old.size,
                    mode: "U".to_string(),
                    action: "remove".to_string(),
                });
                removals.push(Op::Remove {
                    path: rel,
                    item: ITEM_ID.to_string(),
                    old,
                    reason: reason.to_string(),
                });
            }
            Ok(())
        };
    for (lower, (real, kind, _)) in &listing.things {
        let rel = format!("{}/{real}", listing.dir);
        match kind {
            Kind::File if !new_names.contains(lower.as_str()) && (replace_all || is_nca(lower)) => {
                let reason = if replace_all {
                    "a file in the firmware folder that the person approved removing, saved first"
                } else {
                    "a file of an older system update, replaced by the new one"
                };
                remove_rel(&mut placement, rel, reason)?;
            }
            Kind::File if is_nca(lower) => {}
            Kind::File => placement.left_alone.push(real.clone()),
            Kind::Dir if replace_all => {
                let mut all = Vec::new();
                walk_files(root, &rel, 1, &mut all)?;
                for (path, _) in all {
                    remove_rel(
                        &mut placement,
                        path,
                        "a file in the firmware folder that the person approved removing, saved first",
                    )?;
                }
            }
            Kind::Dir | Kind::Other if replace_all => {
                return Err(problem(
                    "firmware_unsafe_entry",
                    format!(
                        "{rel} on the card is a link or a special entry, which cannot be saved and put back exactly, so the firmware folder cannot be emptied safely."
                    ),
                ));
            }
            Kind::Dir | Kind::Other => placement.left_alone.push(format!("{real}/")),
        }
    }
    if placement.removed > MAX_EMPTY_FILES {
        return Err(problem(
            "firmware_too_big",
            format!(
                "The firmware folder holds more than {MAX_EMPTY_FILES} files, so it cannot be emptied safely."
            ),
        ));
    }
    let mut puts: Vec<Op> = Vec::new();
    for file in staged {
        let real = listing
            .things
            .get(&file.name)
            .map_or(file.name.as_str(), |(real, _, _)| real.as_str());
        let rel = format!("{}/{real}", listing.dir);
        let old = carewrite::file_state(root, &rel).map_err(|e| problem("card_unreadable", e))?;
        placement.record_files.push(RecordFile {
            path: rel.clone(),
            sha256: Some(file.blob.sha256.clone()),
            mode: Some("U".to_string()),
        });
        let action = match &old {
            Some(o) if o.sha256 == file.blob.sha256 => {
                placement.same += 1;
                "same"
            }
            Some(_) => {
                placement.replaced += 1;
                "replace"
            }
            None => {
                placement.created += 1;
                "create"
            }
        };
        placement.files.push(ItemFile {
            path: rel.clone(),
            sha256: file.blob.sha256.clone(),
            size: file.blob.size,
            mode: "U".to_string(),
            action: action.to_string(),
        });
        if action == "same" {
            continue;
        }
        placement.bytes += file.blob.size;
        puts.push(Op::Put {
            path: rel,
            item: ITEM_ID.to_string(),
            stage_file: format!("{FOLDER}/{}", file.name),
            new: file.blob.clone(),
            old,
            mode: "U".to_string(),
        });
    }
    placement.ops.extend(removals);
    placement.ops.extend(puts);
    Ok(placement)
}

// ---------------------------------------------------------------------------------------------
// Fetching and proving

/// How one check came out.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Check {
    /// `checksum`, `archive`, `contents` or `space`.
    pub id: &'static str,
    /// `passed`, `failed` or `not_checked`.
    pub state: &'static str,
    pub detail: String,
}

/// A downloaded system update that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub proven: Proven,
    pub layout: Layout,
    pub checks: Vec<Check>,
}

/// The download of a catalogue entry: it must carry GitHub's SHA-256, and its name must be a plain zip name that is not a key file.
pub fn spec_of(release: &FirmwareRelease) -> Result<DownloadSpec, Problem> {
    let name = utils::safe_file_name(&release.asset_name).map_err(|e| {
        problem(
            "bad_name",
            format!("{} is not a safe file name ({e})", release.asset_name),
        )
    })?;
    if firmware::is_key_file_name(&name) || !name.to_ascii_lowercase().ends_with(".zip") {
        return Err(problem(
            "key_file",
            format!("{name} is not a system update archive, so it is never downloaded"),
        ));
    }
    let sha = release.sha256.as_deref().map(str::trim).unwrap_or_default();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(problem(
            "unproven",
            format!("{name} has no published SHA-256, so it cannot be proven to be the real file"),
        ));
    }
    Ok(DownloadSpec {
        name,
        url: release.url.clone(),
        bytes: release.size,
        size_hint: release.size,
        proof: Proof::Sha256 {
            value: sha.to_ascii_lowercase(),
        },
    })
}

fn event(stage: &'static str, done: u64, total: Option<u64>) -> Event {
    Event {
        stage,
        item: Some(ITEM_NAME.to_string()),
        done,
        total,
        items_done: 0,
        files: 0,
    }
}

/// Downloads (or reuses, when the copy in the downloads folder still matches the digest) and proves a system update with every check: the checksum
/// and size, the whole archive, its contents (every file's own hash) and, when `free_bytes` is known, the room. Writes only in `downloads_root`.
pub fn fetch_and_verify(
    sources: &dyn Sources,
    spec: &DownloadSpec,
    downloads_root: &Path,
    free_bytes: Option<u64>,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Event),
) -> Result<Fetched, StageError> {
    progress(event("download", 0, spec.shown_bytes()));
    let proven = super::carestage::fetch_verified(
        sources,
        spec,
        downloads_root,
        ITEM_ID,
        false,
        &mut |bytes| progress(event("download", bytes, spec.shown_bytes())),
    )?;
    let digest = match &spec.proof {
        Proof::Sha256 { value } => value.clone(),
        _ => String::new(),
    };
    let layout = read_layout(&proven.path).map_err(|p| p.into_stage(ITEM_ID))?;
    let total = layout.total_bytes;
    let mut done = 0u64;
    progress(event("prove", 0, Some(total)));
    read_through(&proven.path, &layout, cancel, &mut |bytes| {
        done += bytes;
        progress(event("prove", done, Some(total)));
    })
    .map_err(|p| p.into_stage(ITEM_ID))?;
    let mut checks = vec![
        Check {
            id: "checksum",
            state: "passed",
            detail: format!(
                "The file's SHA-256 ({}...) is the one GitHub published for it, and its size ({} bytes) is the size GitHub reported.",
                &digest[..digest.len().min(12)],
                proven.blob.size
            ),
        },
        Check {
            id: "archive",
            state: "passed",
            detail: format!(
                "The zip file is complete and every one of its {} files reads to the end with a good checksum.",
                layout.entries.len()
            ),
        },
        Check {
            id: "contents",
            state: "passed",
            detail: format!(
                "It holds only system update files ({} files and {} content metas), no key or private console file, and every file's own SHA-256 matches its name.",
                layout.nca_files, layout.meta_files
            ),
        },
    ];
    let needed = layout.total_bytes + carewrite::SPACE_MARGIN_BYTES;
    match free_bytes {
        Some(free) if free < needed => {
            return Err(StageError {
                code: "no_space",
                item: Some(ITEM_ID.to_string()),
                message: format!(
                    "There is not enough space on the card: it has {free} bytes free and the system update unpacks to {} bytes (and needs a little room besides).",
                    layout.total_bytes
                ),
            });
        }
        Some(free) => checks.push(Check {
            id: "space",
            state: "passed",
            detail: format!(
                "It unpacks to {} bytes and the card has {free} bytes free.",
                layout.total_bytes
            ),
        }),
        None => checks.push(Check {
            id: "space",
            state: "not_checked",
            detail: format!(
                "It unpacks to {} bytes. No card was named, so the room on a card was not checked.",
                layout.total_bytes
            ),
        }),
    }
    Ok(Fetched {
        proven,
        layout,
        checks,
    })
}

/// What the build gets back for one system update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// The archive's own hash and size (the record's proof).
    pub proof: Blob,
    pub reused: bool,
    pub download_size: u64,
    pub placement: Placement,
}

/// The build's part for the firmware: fetch and prove (checksum, archive), read the layout (contents), check the room before unpacking,
/// unpack into the staging folder checking every file's own hash, and decide the operations from the card's folder.
#[allow(clippy::too_many_arguments)]
pub fn build_item(
    item: &StageItem,
    items_done: u64,
    card_root: &Path,
    free_bytes: Option<u64>,
    sources: &dyn Sources,
    dirs: &CareDirs,
    stage: &StageDir,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Event),
) -> Result<Built, StageError> {
    // The firmware is never accepted without the host's published SHA-256, whatever `allow_unproven` says.
    if !matches!(item.main.proof, Proof::Sha256 { .. }) {
        return Err(StageError {
            code: "unproven",
            item: Some(item.id.clone()),
            message: format!(
                "{} has no published SHA-256, so it cannot be proven to be the real file.",
                item.main.name
            ),
        });
    }
    if firmware::is_key_file_name(&item.main.name) {
        return Err(problem(
            "key_file",
            format!("{} is not a system update archive", item.main.name),
        )
        .into_stage(&item.id));
    }
    let name = item.name.clone();
    let mut tell = |stage_name: &'static str, done: u64, total: Option<u64>, files: u64| {
        progress(Event {
            stage: stage_name,
            item: Some(name.clone()),
            done,
            total,
            items_done,
            files,
        })
    };
    tell("download", 0, item.main.shown_bytes(), 0);
    let proven = super::carestage::fetch_verified(
        sources,
        &item.main,
        &dirs.downloads_root,
        &item.id,
        false,
        &mut |bytes| tell("download", bytes, item.main.shown_bytes(), 0),
    )?;
    let layout = read_layout(&proven.path).map_err(|p| p.into_stage(&item.id))?;
    if item.route == ROUTE_EMUMMC {
        // The emuMMC route puts nothing on the card's files: the update is downloaded, proven (checksum, archive, contents) and read through once
        // here; `api::care_build` unpacks and prepares the emuMMC delta from the proven copy.
        let total = layout.total_bytes;
        let mut done = 0u64;
        tell("prove", 0, Some(total), 0);
        read_through(&proven.path, &layout, cancel, &mut |bytes| {
            done += bytes;
            tell("prove", done, Some(total), 0);
        })
        .map_err(|p| p.into_stage(&item.id))?;
        return Ok(Built {
            proof: proven.blob.clone(),
            reused: proven.reused,
            download_size: fs::metadata(&proven.path).map_or(0, |m| m.len()),
            placement: Placement::none(),
        });
    }
    // The room is checked before 340 MB are unpacked: everything the archive holds has to fit (what the card already has of it is checked exactly
    // by the writer's own space rule when the stage is sealed).
    if let Some(free) = free_bytes
        && free
            < layout
                .total_bytes
                .saturating_add(carewrite::SPACE_MARGIN_BYTES)
        && !fits_after_replacing(card_root, &layout, free)
    {
        return Err(StageError {
            code: "no_space",
            item: Some(item.id.clone()),
            message: format!(
                "There is not enough space on the card: it has {free} bytes free and the system update unpacks to {} bytes.",
                layout.total_bytes
            ),
        });
    }
    let total = layout.total_bytes;
    let mut done = 0u64;
    tell("prove", 0, Some(total), 0);
    let staged = stage_files(&proven.path, &layout, stage, cancel, &mut |bytes| {
        done += bytes;
        tell("prove", done, Some(total), 0);
    })
    .map_err(|p| p.into_stage(&item.id))?;
    let placement =
        place(card_root, &staged, item.replace_folder).map_err(|p| p.into_stage(&item.id))?;
    Ok(Built {
        proof: proven.blob.clone(),
        reused: proven.reused,
        download_size: fs::metadata(&proven.path).map_or(0, |m| m.len()),
        placement,
    })
}

/// True when the room is enough once the files that are already on the card (same name and bytes unknown here, so counted by name and size) are
/// not written again. Used only to avoid refusing a card that already holds most of the release.
fn fits_after_replacing(card_root: &Path, layout: &Layout, free: u64) -> bool {
    let present: BTreeMap<String, u64> = folder_listing(card_root).into_iter().collect();
    let already: u64 = layout
        .entries
        .iter()
        .filter(|e| present.get(&e.name) == Some(&e.size))
        .map(|e| e.size)
        .sum();
    free >= layout
        .total_bytes
        .saturating_sub(already)
        .saturating_add(carewrite::SPACE_MARGIN_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::carestage::testkit::{put, temp};
    use crate::core::labfake::{
        FakeSources, firmware_files as files, firmware_nca as nca, firmware_zip as zip, sha256_hex,
    };
    use std::path::PathBuf;

    fn write_zip(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn release_for(bytes: &[u8], url: &str) -> FirmwareRelease {
        FirmwareRelease {
            version: "23.5.0".into(),
            asset_name: "Firmware.23.5.0.zip".into(),
            url: url.into(),
            sha256: Some(sha256_hex(bytes)),
            size: Some(bytes.len() as u64),
            published: None,
        }
    }

    #[test]
    fn a_valid_fake_update_has_a_layout_and_passes_the_deep_read() {
        let dir = temp("fw-layout");
        let bytes = zip(&files(30, 1));
        let path = write_zip(&dir, "fw.zip", &bytes);
        let layout = read_layout(&path).unwrap();
        assert_eq!(layout.entries.len(), 30);
        assert_eq!(layout.meta_files, 6);
        assert_eq!(layout.nca_files, 24);
        assert!(layout.entries.windows(2).all(|w| w[0].name < w[1].name));
        let mut read = 0u64;
        read_through(&path, &layout, &|| false, &mut |b| read += b).unwrap();
        assert_eq!(read, layout.total_bytes);
    }

    #[test]
    fn a_key_file_or_a_private_name_inside_the_zip_is_refused_before_anything_is_read() {
        let dir = temp("fw-keys");
        for bad in ["prod.keys", "PRODINFO.bin", "certificat.pem", "title.keys"] {
            let mut list = files(30, 1);
            list.push((bad.to_string(), b"secret".to_vec()));
            let path = write_zip(&dir, "k.zip", &zip(&list));
            let error = read_layout(&path).unwrap_err();
            assert_eq!(error.code, "key_file", "{bad}: {}", error.message);
        }
    }

    #[test]
    fn paths_that_leave_the_folder_folders_links_and_strange_names_are_refused() {
        let dir = temp("fw-names");
        for (bad, code) in [
            ("../evil.nca", "unsafe_name"),
            ("/abs.nca", "unsafe_name"),
            ("C:evil.nca", "unsafe_name"),
            (
                "sub/0123456789abcdef0123456789abcdef.nca",
                "not_a_system_update",
            ),
            ("readme.txt", "not_a_system_update"),
            ("0123456789abcdef.nca", "not_a_system_update"),
        ] {
            let mut list = files(30, 1);
            list.push((bad.to_string(), b"x".to_vec()));
            let path = write_zip(&dir, "n.zip", &zip(&list));
            let error = read_layout(&path).unwrap_err();
            assert_eq!(error.code, code, "{bad}: {}", error.message);
        }
    }

    #[test]
    fn too_few_files_no_content_meta_and_names_that_differ_only_by_case_are_refused() {
        let dir = temp("fw-count");
        let few = write_zip(&dir, "few.zip", &zip(&files(5, 1)));
        assert_eq!(read_layout(&few).unwrap_err().code, "not_a_system_update");
        let no_meta: Vec<(String, Vec<u8>)> = (0..30).map(|i| nca(i as u8 + 1, false)).collect();
        let path = write_zip(&dir, "nometa.zip", &zip(&no_meta));
        assert_eq!(read_layout(&path).unwrap_err().code, "not_a_system_update");
        let mut twice = files(30, 1);
        let (name, bytes) = twice[3].clone();
        twice.push((name.to_ascii_uppercase().replace(".NCA", ".nca"), bytes));
        let path = write_zip(&dir, "dup.zip", &zip(&twice));
        assert_eq!(read_layout(&path).unwrap_err().code, "not_a_system_update");
    }

    #[test]
    fn a_file_that_does_not_match_its_own_name_is_refused_when_it_is_read() {
        let dir = temp("fw-content");
        let mut list = files(30, 1);
        list[7].1[10] ^= 0xff;
        let path = write_zip(&dir, "c.zip", &zip(&list));
        let layout = read_layout(&path).unwrap();
        let error = read_through(&path, &layout, &|| false, &mut |_| {}).unwrap_err();
        assert_eq!(error.code, "content_mismatch");
        let stage = StageDir::new(dir.join("stage"));
        stage.reset().unwrap();
        let error = stage_files(&path, &layout, &stage, &|| false, &mut |_| {}).unwrap_err();
        assert_eq!(error.code, "content_mismatch");
    }

    #[test]
    fn a_damaged_zip_is_refused_when_it_is_opened_or_read() {
        let dir = temp("fw-damaged");
        let bytes = zip(&files(30, 1));
        let path = write_zip(&dir, "cut.zip", &bytes[..bytes.len() / 2]);
        assert_eq!(read_layout(&path).unwrap_err().code, "archive_damaged");
        // A flipped byte inside an entry's data breaks that entry's CRC (and its content id).
        let mut flipped = bytes.clone();
        flipped[200] ^= 0xff;
        let path = write_zip(&dir, "flip.zip", &flipped);
        let layout = read_layout(&path).unwrap();
        assert!(read_through(&path, &layout, &|| false, &mut |_| {}).is_err());
    }

    #[test]
    fn the_release_must_carry_a_published_digest_and_a_plain_zip_name() {
        let bytes = zip(&files(30, 1));
        let mut release = release_for(&bytes, "https://github.com/x/fw.zip");
        assert!(spec_of(&release).is_ok());
        release.sha256 = None;
        assert_eq!(spec_of(&release).unwrap_err().code, "unproven");
        release.sha256 = Some("zz".into());
        assert_eq!(spec_of(&release).unwrap_err().code, "unproven");
        let mut key = release_for(&bytes, "https://github.com/x/prod.keys.zip");
        key.asset_name = "prod.keys.zip".into();
        assert_eq!(spec_of(&key).unwrap_err().code, "key_file");
        let mut odd = release_for(&bytes, "https://github.com/x/a");
        odd.asset_name = "../x.zip".into();
        assert_eq!(spec_of(&odd).unwrap_err().code, "bad_name");
    }

    #[test]
    fn fetch_and_verify_reports_every_check_and_refuses_a_wrong_digest_and_no_space() {
        let base = temp("fw-fetch");
        let bytes = zip(&files(30, 1));
        let url = "https://github.com/x/Firmware.23.5.0.zip";
        let sources = FakeSources::default();
        sources.files.borrow_mut().insert(url.into(), bytes.clone());
        let release = release_for(&bytes, url);
        let spec = spec_of(&release).unwrap();
        let downloads = base.join("downloads");
        let mut stages = Vec::new();
        let fetched = fetch_and_verify(
            &sources,
            &spec,
            &downloads,
            Some(1_000_000_000),
            &|| false,
            &mut |e| stages.push(e.stage),
        )
        .unwrap();
        assert_eq!(
            fetched
                .checks
                .iter()
                .map(|c| (c.id, c.state))
                .collect::<Vec<_>>(),
            vec![
                ("checksum", "passed"),
                ("archive", "passed"),
                ("contents", "passed"),
                ("space", "passed")
            ]
        );
        assert!(stages.contains(&"download") && stages.contains(&"prove"));
        assert!(!fetched.proven.reused);
        // The second time the proven copy is reused: nothing is downloaded again.
        let again =
            fetch_and_verify(&sources, &spec, &downloads, None, &|| false, &mut |_| {}).unwrap();
        assert!(again.proven.reused);
        assert_eq!(sources.downloads.borrow().len(), 1);
        assert_eq!(again.checks[3].state, "not_checked");
        // Not enough room.
        let error = fetch_and_verify(
            &sources,
            &spec,
            &downloads,
            Some(1000),
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.code, "no_space");
        // A wrong digest: thrown away, never used.
        let mut wrong = release_for(&bytes, "https://github.com/x/Other.zip");
        wrong.sha256 = Some("0".repeat(64));
        sources
            .files
            .borrow_mut()
            .insert("https://github.com/x/Other.zip".into(), bytes);
        let error = fetch_and_verify(
            &sources,
            &spec_of(&wrong).unwrap(),
            &downloads,
            None,
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.code, "checksum_mismatch");
    }

    #[test]
    fn placing_creates_replaces_and_removes_only_nca_files_and_leaves_everything_else() {
        let base = temp("fw-place");
        let root = base.join("card");
        let old = files(25, 100);
        for (name, bytes) in &old {
            put(&root, &format!("firmware/{name}"), bytes);
        }
        put(&root, "firmware/notes.txt", b"mine");
        put(&root, "firmware/sub/keep.bin", b"mine");
        let new_files = files(30, 1);
        let zip_path = write_zip(&base, "fw.zip", &zip(&new_files));
        let layout = read_layout(&zip_path).unwrap();
        let stage = StageDir::new(base.join("stage"));
        stage.reset().unwrap();
        let staged = stage_files(&zip_path, &layout, &stage, &|| false, &mut |_| {}).unwrap();
        assert_eq!(staged.len(), 30);
        let placement = place(&root, &staged, false).unwrap();
        assert_eq!(placement.created, 30);
        assert_eq!(placement.removed, 25);
        assert_eq!(placement.same, 0);
        assert_eq!(placement.record_files.len(), 30);
        assert!(placement.left_alone.contains(&"notes.txt".to_string()));
        assert!(placement.left_alone.contains(&"sub/".to_string()));
        // Removals come first, and nothing outside firmware/ nor any non-nca file is named by an operation.
        let kinds: Vec<&str> = placement
            .ops
            .iter()
            .map(|op| match op {
                Op::Remove { .. } => "remove",
                Op::Put { .. } => "put",
                Op::Quarantine { .. } => "q",
                Op::RemoveDir { .. } => "remove_dir",
            })
            .collect();
        assert!(
            kinds[..25].iter().all(|k| *k == "remove") && kinds[25..].iter().all(|k| *k == "put")
        );
        assert!(placement.ops.iter().all(|op| match op {
            Op::Put { path, .. } | Op::Remove { path, .. } =>
                path.starts_with("firmware/") && path.ends_with(".nca"),
            Op::Quarantine { .. } | Op::RemoveDir { .. } => false,
        }));
        // Running it again on a card that already has the set changes nothing.
        for (name, bytes) in &new_files {
            put(&root, &format!("firmware/{name}"), bytes);
        }
        for (name, _) in &old {
            fs::remove_file(root.join(format!("firmware/{name}"))).unwrap();
        }
        let again = place(&root, &staged, false).unwrap();
        assert_eq!(
            (again.same, again.created, again.removed, again.ops.len()),
            (30, 0, 0, 0)
        );
    }

    #[test]
    fn the_card_spelling_of_the_folder_and_a_file_in_the_way_are_respected() {
        let base = temp("fw-spell");
        let root = base.join("card");
        put(&root, "Firmware/readme.txt", b"x");
        let new_files = files(30, 1);
        let zip_path = write_zip(&base, "fw.zip", &zip(&new_files));
        let layout = read_layout(&zip_path).unwrap();
        let stage = StageDir::new(base.join("stage"));
        stage.reset().unwrap();
        let staged = stage_files(&zip_path, &layout, &stage, &|| false, &mut |_| {}).unwrap();
        let placement = place(&root, &staged, false).unwrap();
        assert!(
            placement
                .ops
                .iter()
                .all(|op| matches!(op, Op::Put { path, .. } if path.starts_with("Firmware/")))
        );
        // `firmware` as a file is refused.
        let other = base.join("card2");
        put(&other, "firmware", b"a file");
        assert_eq!(
            place(&other, &staged, false).unwrap_err().code,
            "firmware_not_folder"
        );
    }

    #[test]
    fn a_recorded_release_is_recognised_as_already_placed_only_when_every_file_matches() {
        let base = temp("fw-placed");
        let root = base.join("card");
        let list = files(30, 1);
        let mut record_files = Vec::new();
        for (name, bytes) in &list {
            put(&root, &format!("firmware/{name}"), bytes);
            record_files.push(RecordFile {
                path: format!("firmware/{name}"),
                sha256: Some(sha256_hex(bytes)),
                mode: Some("U".into()),
            });
        }
        let entry = RecordItem {
            version: Some("23.5.0".into()),
            files: record_files,
            ..Default::default()
        };
        assert!(is_placed(&root, &entry, "23.5.0"));
        assert!(
            !is_placed(&root, &entry, "23.0.1"),
            "another version is not placed"
        );
        put(
            &root,
            "firmware/ffffffffffffffffffffffffffffffff.nca",
            b"extra",
        );
        assert!(
            !is_placed(&root, &entry, "23.5.0"),
            "an extra nca means another set is there too"
        );
        fs::remove_file(root.join("firmware/ffffffffffffffffffffffffffffffff.nca")).unwrap();
        let (name, _) = &list[2];
        fs::write(root.join(format!("firmware/{name}")), b"changed").unwrap();
        assert!(
            !is_placed(&root, &entry, "23.5.0"),
            "a changed file is not the release"
        );
    }

    #[test]
    fn folder_facts_count_without_opening_files() {
        let base = temp("fw-facts");
        let root = base.join("card");
        assert_eq!(folder_facts(&root), FolderFacts::default());
        put(&root, "firmware/a.nca", b"12345");
        put(&root, "firmware/b.cnmt.nca", b"123");
        put(&root, "firmware/readme.txt", b"1");
        put(&root, "firmware/sub/x", b"1");
        let facts = folder_facts(&root);
        assert_eq!(
            (
                facts.present,
                facts.nca_files,
                facts.nca_bytes,
                facts.other_files,
                facts.folders
            ),
            (true, 2, 8, 1, 1)
        );
        assert_eq!(folder_listing(&root).len(), 3);
    }

    #[test]
    fn an_approved_emptying_removes_every_file_at_any_depth_and_counts_them() {
        let base = temp("fw-empty");
        let root = base.join("card");
        let old = files(25, 100);
        for (name, bytes) in &old {
            put(&root, &format!("firmware/{name}"), bytes);
        }
        put(&root, "firmware/notes.txt", b"mine");
        put(&root, "firmware/sub/keep.bin", b"mine");
        put(&root, "firmware/sub/deeper/also.bin", b"mine too");
        let facts = folder_facts(&root);
        assert_eq!(
            (facts.all_files, facts.all_bytes),
            (28, facts.nca_bytes + 4 + 4 + 8)
        );
        assert!(!facts.is_empty());
        assert!(folder_facts(&base.join("nothing")).is_empty());
        let tree: Vec<String> = folder_tree_listing(&root)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert!(
            tree.contains(&"sub/deeper/also.bin".to_string())
                && tree.contains(&"notes.txt".to_string())
        );
        let new_files = files(30, 1);
        let zip_path = write_zip(&base, "fw.zip", &zip(&new_files));
        let layout = read_layout(&zip_path).unwrap();
        let stage = StageDir::new(base.join("stage"));
        stage.reset().unwrap();
        let staged = stage_files(&zip_path, &layout, &stage, &|| false, &mut |_| {}).unwrap();
        // Without approval only older .nca files go; with it every file does, saved first by the writer.
        let kept = place(&root, &staged, false).unwrap();
        assert_eq!(kept.removed, 25);
        let all = place(&root, &staged, true).unwrap();
        assert_eq!((all.removed, all.created), (28, 30));
        let removed: Vec<&str> = all
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Remove { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        assert!(removed.contains(&"firmware/notes.txt"));
        assert!(removed.contains(&"firmware/sub/keep.bin"));
        assert!(removed.contains(&"firmware/sub/deeper/also.bin"));
        assert!(all.left_alone.is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_firmware_folder_makes_an_approved_emptying_refuse() {
        let base = temp("fw-link");
        let root = base.join("card");
        put(&root, "firmware/a.bin", b"x");
        std::os::unix::fs::symlink("a.bin", root.join("firmware/link")).unwrap();
        let new_files = files(30, 1);
        let zip_path = write_zip(&base, "fw.zip", &zip(&new_files));
        let layout = read_layout(&zip_path).unwrap();
        let stage = StageDir::new(base.join("stage"));
        stage.reset().unwrap();
        let staged = stage_files(&zip_path, &layout, &stage, &|| false, &mut |_| {}).unwrap();
        assert_eq!(
            place(&root, &staged, true).unwrap_err().code,
            "firmware_unsafe_entry"
        );
        let _ = fs::remove_dir_all(base);
    }
}
