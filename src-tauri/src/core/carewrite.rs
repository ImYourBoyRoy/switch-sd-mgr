// ./src-tauri/src/core/carewrite.rs
//! The one writer of "make this card current": a journaled, undoable file apply for ONE card folder.
//! Operational Notes: phase 3 of docs/DESIGN_SD_CARE.md (sections 7.1, 7.3 and 7.5). Everything here is a plain file operation on the
//! card's mounted folder, so the platform needs no elevation (the card is open for the person's own files, like the folder the card-side
//! installer writes). The module is a state machine over a staged, hash-checked list of operations (`StageManifest`): put a file, remove a
//! file the install record proved old, switch a Home Menu theme off, remove one EMPTY folder (`Op::RemoveDir`: the folders a removal leaves
//! behind and the empty hash folders the console leaves under an emuMMC's `Contents/registered`). Rules that make it safe:
//! * A card is written only through `WritableCard::open`, which asks `guard` (the one main-card switch) and refuses a card that is not a
//!   Switch card; every writing function here takes a `&WritableCard`, and a repository test fails if one does not.
//! * Nothing is written until every operation's OLD state matches what the plan saw (identity of the card, old bytes of every file, the
//!   theme folders), and until the space fits. A mismatch refuses with the list of files, writing nothing.
//! * Intent first: the run's record is saved on the computer (`<backups>/<run>/run.json`), then a journal on the card
//!   (`switch/switch-sd-mgr/journal/<run>.jsonl`, one fsynced line per event) names the run; then EVERY file that will be replaced or
//!   removed is copied (and hash-checked) to `<backups>/<run>/blobs/<n>`; only then does the first write happen.
//! * Each file is written under a temporary name in `switch/switch-sd-mgr/tmp/<run>/`, fsynced, hash-checked, then renamed into place
//!   (the rename replaces the old file in one step); the journal gets a `done` line per operation.
//! * The state of an operation is always read from the card by hash (never from the journal alone), so a re-run after a crash, a power cut
//!   or a stop is idempotent: finished operations are skipped, unfinished ones are done, and `undo_run` puts back exactly the old bytes of
//!   the ones that were done. Undo refuses (naming the files) when a file is neither the old nor the new bytes: the card moved on.
//! * A handled error (disk full, a staged file that does not match its hash) stops at the first failure and puts the card back from the
//!   backups at once; if even that fails the journal stays on the card and `undo_run` finishes the job.
//!
//! The `Hooks` value is a test seam: it lets a test stop the run at any boundary exactly as a kill would (no cleanup), then resume or undo.
use super::{contents, guard, utils};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The card's own record of what this app installed (below the card root).
pub const RECORD_REL: &str = super::cardrecord::RECORD_PATH;
/// Where the journal of a run lives on the card.
pub const JOURNAL_DIR: &str = "switch/switch-sd-mgr/journal";
/// Where files are written before they are renamed into place.
pub const TMP_DIR: &str = "switch/switch-sd-mgr/tmp";
const STAGE_VERSION: u32 = 1;
/// The newest run record this build reads. A run that removed a folder (`Op::RemoveDir`) is written as version 2, so an older build, which does
/// not know the step, says the record is not for it instead of undoing half of the run; every other run is still written as version 1.
const RUN_VERSION: u32 = 2;
/// Room left on the card beyond what the files need (FAT rounds every file up to a cluster).
pub const SPACE_MARGIN_BYTES: u64 = 4 * 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// Hashes and small file helpers

/// A file's SHA-256 (lower-case hex) and size.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Blob {
    pub sha256: String,
    pub size: u64,
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn sha256_file(path: &Path) -> io::Result<Blob> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok(Blob {
        sha256: hex::encode(hasher.finalize()),
        size,
    })
}

/// Copies `src` to `dst` (created or replaced), hashing what was written, and flushes it to the device.
fn copy_hashed(src: &Path, dst: &Path) -> io::Result<Blob> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut input = File::open(src)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(dst)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        size += read as u64;
    }
    output.flush()?;
    output.sync_all()?;
    Ok(Blob {
        sha256: hex::encode(hasher.finalize()),
        size,
    })
}

/// Best effort: asks the system to write a folder's entries to the device.
fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Ok(dir) = File::open(path) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// A path below the card root: validated as a safe relative path, never console data, no link on the way.
pub fn card_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = utils::safe_relative_path(relative).map_err(|e| e.to_string())?;
    if utils::is_protected_sd_path(&rel) {
        return Err(format!(
            "{relative} is console data, which this app never changes"
        ));
    }
    utils::safe_join(root, &rel).map_err(|e| e.to_string())
}

/// The hash of a folder's listing (every file's relative path and size, sorted): the identity of a theme folder.
pub fn tree_hash(dir: &Path) -> String {
    let mut lines: Vec<String> = Vec::new();
    for entry in walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let rel = entry
            .path()
            .strip_prefix(dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        lines.push(format!(
            "{rel}\t{}",
            entry.metadata().map_or(0, |m| m.len())
        ));
    }
    lines.sort();
    sha256_bytes(lines.join("\n").as_bytes())
}

fn now() -> String {
    crate::core::clock::now_rfc3339()
}

// ---------------------------------------------------------------------------------------------
// The card, and the one gate

/// Which card, in the words that must still match at apply time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardIdentity {
    pub label: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub model: Option<String>,
}

/// What the care status knows about a card, handed to the writer. Building it grants nothing: only `WritableCard::open` does.
#[derive(Debug, Clone)]
pub struct CardHandle {
    pub identity: CardIdentity,
    /// The folder the card's file system is open at.
    pub mount: PathBuf,
    pub is_main: bool,
    /// The card's kind from the care status (`switch_card`, `blank`, ...).
    pub kind: String,
    /// Free bytes of the card (None when the platform cannot tell: the space check then never blocks).
    pub free_bytes: Option<u64>,
}

/// Why a card may not be written, as a stable code and the words for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

/// A card that passed the gate. The only way to write one with this module.
#[derive(Debug, Clone)]
pub struct WritableCard {
    pub identity: CardIdentity,
    root: PathBuf,
    free_bytes: Option<u64>,
}

impl WritableCard {
    /// The gate. Asks `guard` (the main card is refused while the testing lock is on, by the card's role and by the folder), and
    /// refuses a card that is not a Switch card or a blank one (nothing on it but the operating system's own folders), or whose folder cannot be opened.
    pub fn open(handle: &CardHandle) -> Result<Self, Refusal> {
        if let Some(code) = guard::write_refusal_code(handle.is_main) {
            return Err(Refusal {
                code,
                message: format!(
                    "{} is the main card, and this app does not change it while it is being tested.",
                    handle.identity.label
                ),
            });
        }
        // A blank card (nothing on it but the operating system's own folders) is set up like a Switch card is made current.
        if handle.kind != "switch_card" && handle.kind != "blank" {
            return Err(Refusal {
                code: "not_a_switch_card",
                message: format!(
                    "{} is not a Switch card this app sets up changes for (it is {}).",
                    handle.identity.label,
                    handle.kind.replace('_', " ")
                ),
            });
        }
        guard::refuse_folder_on_main_card(&handle.mount).map_err(|error| Refusal {
            code: "main_card",
            message: error.to_string(),
        })?;
        let root = handle.mount.canonicalize().map_err(|error| Refusal {
            code: "not_mounted",
            message: format!(
                "The card's folder {} cannot be opened: {error}",
                handle.mount.display()
            ),
        })?;
        if !root.is_dir() {
            return Err(Refusal {
                code: "not_mounted",
                message: format!("{} is not a folder.", root.display()),
            });
        }
        Ok(Self {
            identity: handle.identity.clone(),
            root,
            free_bytes: handle.free_bytes,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn free_bytes(&self) -> Option<u64> {
        self.free_bytes
    }
}

// ---------------------------------------------------------------------------------------------
// Folders on this computer

/// Where the engine keeps its work on this computer.
#[derive(Debug, Clone)]
pub struct CareDirs {
    /// Saved plans, `<plan hash>.json`.
    pub plans_root: PathBuf,
    /// Downloads that were checked once (reused by name and checksum).
    pub downloads_root: PathBuf,
    /// One folder per plan: the staged files and `stage.json`.
    pub stage_root: PathBuf,
    /// One folder per run: the saved old files and `run.json` (the undo record).
    pub backup_root: PathBuf,
}

impl CareDirs {
    pub fn stage_dir(&self, plan_hash: &str) -> PathBuf {
        self.stage_root.join(plan_hash)
    }
    pub fn run_dir(&self, run: &str) -> PathBuf {
        self.backup_root.join(run)
    }
}

// ---------------------------------------------------------------------------------------------
// The staged operations

/// One thing to do to the card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Put a staged file at `path`. `old` is what the card had when the stage was built (None: nothing there).
    Put {
        path: String,
        item: String,
        stage_file: String,
        new: Blob,
        old: Option<Blob>,
        /// `U` replaced on every update, `G` written once and kept.
        mode: String,
    },
    /// Remove a file the install record proved to be an older version's.
    Remove {
        path: String,
        item: String,
        old: Blob,
        reason: String,
    },
    /// Switch a Home Menu theme off: its folder moves to `atmosphere/contents_quarantine` (nothing is deleted).
    Quarantine {
        title_id: String,
        name: Option<String>,
        /// The theme folder's listing hash when the plan was made.
        tree: String,
    },
    /// Remove ONE folder that is empty by the time it is removed. `holds` lists (below the card root) everything that may still be inside when
    /// the apply starts because an earlier operation of the same run removes it (files, and folders removed first); a folder that holds
    /// anything else, or that has gained content since the plan, refuses the whole apply before any write. Undo makes the (empty) folder again.
    /// Only the folders `dir_removal_allowed` names can be removed.
    RemoveDir {
        path: String,
        item: String,
        reason: String,
        #[serde(default)]
        holds: Vec<String>,
    },
}

impl Op {
    /// What a person or a log calls it.
    pub fn label(&self) -> String {
        match self {
            Op::Put { path, .. } | Op::Remove { path, .. } => path.clone(),
            Op::RemoveDir { path, .. } => format!("{path}/"),
            Op::Quarantine { title_id, name, .. } => name
                .clone()
                .map_or_else(|| format!("theme {title_id}"), |n| format!("theme {n}")),
        }
    }

    pub fn item(&self) -> &str {
        match self {
            Op::Put { item, .. } | Op::Remove { item, .. } | Op::RemoveDir { item, .. } => item,
            Op::Quarantine { .. } => "themes",
        }
    }

    fn put_size(&self) -> u64 {
        match self {
            Op::Put { new, .. } => new.size,
            _ => 0,
        }
    }
}

/// Everything `care_build` produced, written to `stage.json` next to the staged files.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageManifest {
    pub version: u32,
    pub plan_hash: String,
    pub card: CardIdentity,
    pub created_at: String,
    pub ops: Vec<Op>,
    pub bytes_new: u64,
    /// The most the card needs free (new files, minus what replaced files give back, plus the largest in flight and a margin).
    pub bytes_needed: u64,
    #[serde(default)]
    pub notes: Vec<String>,
    /// The plan's steps, kept for the run record and for showing the result.
    #[serde(default)]
    pub steps: Vec<serde_json::Value>,
    pub stage_hash: String,
}

impl StageManifest {
    /// The hash that proves the list was not changed after it was built.
    pub fn compute_hash(&self) -> String {
        let canonical = serde_json::json!({
            "version": self.version, "plan_hash": self.plan_hash, "card": self.card,
            "ops": self.ops, "bytes_new": self.bytes_new, "bytes_needed": self.bytes_needed,
        });
        sha256_bytes(canonical.to_string().as_bytes())
    }

    /// Fills in the totals and the hash of a manifest whose `ops` are final.
    pub fn seal(mut self) -> Self {
        self.version = STAGE_VERSION;
        self.bytes_new = self.ops.iter().map(Op::put_size).sum();
        self.bytes_needed = needed_bytes(&self.ops);
        self.stage_hash = self.compute_hash();
        self
    }
}

/// How much free space the operations need on the card.
pub fn needed_bytes(ops: &[Op]) -> u64 {
    let mut grow = 0u64;
    let mut largest = 0u64;
    for op in ops {
        if let Op::Put { new, old, .. } = op {
            let before = old.as_ref().map_or(0, |o| o.size);
            grow += new.size.saturating_sub(before);
            largest = largest.max(new.size);
        }
    }
    grow + largest + SPACE_MARGIN_BYTES
}

/// A staged folder on this computer: `stage.json` and `files/<card path>`.
#[derive(Debug, Clone)]
pub struct StageDir {
    pub root: PathBuf,
}

impl StageDir {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join("stage.json")
    }

    pub fn files_root(&self) -> PathBuf {
        self.root.join("files")
    }

    /// A staged file by its name in the manifest (a safe relative path: nothing outside `files/`).
    pub fn file_path(&self, stage_file: &str) -> Result<PathBuf, String> {
        let rel = utils::safe_relative_path(stage_file).map_err(|e| e.to_string())?;
        Ok(self.files_root().join(rel))
    }

    /// Starts the staging folder afresh (the old one of the same name is removed). The staging area is on this computer, never on a card.
    pub fn reset(&self) -> Result<(), String> {
        if self.root.exists() {
            fs::remove_dir_all(&self.root)
                .map_err(|e| format!("the old staging folder could not be removed: {e}"))?;
        }
        fs::create_dir_all(self.files_root())
            .map_err(|e| format!("the staging folder could not be made: {e}"))
    }

    /// Writes one staged file (its folders are made). Used by the lab fixtures, which stage a hand-made change; a build writes through
    /// the same layout.
    pub fn write_file(&self, stage_file: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.file_path(stage_file)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("the staging folder could not be made: {e}"))?;
        }
        fs::write(&path, bytes).map_err(|e| format!("{stage_file} could not be staged: {e}"))
    }

    /// Saves a sealed manifest as `stage.json`.
    pub fn save_manifest(&self, manifest: &StageManifest) -> Result<(), String> {
        let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
        utils::atomic_write(&self.manifest_path(), text.as_bytes())
            .map_err(|e| format!("the staged manifest could not be saved: {e}"))
    }

    /// Reads and checks the manifest: it parses, it is version 1, its hash matches and every staged file is there with its size.
    pub fn load(&self) -> Result<StageManifest, String> {
        let text = fs::read_to_string(self.manifest_path())
            .map_err(|e| format!("the staged update could not be read: {e}"))?;
        let manifest: StageManifest = serde_json::from_str(&text)
            .map_err(|e| format!("the staged update is not readable: {e}"))?;
        if manifest.version != STAGE_VERSION {
            return Err("the staged update was made by another version of this app".to_string());
        }
        if manifest.compute_hash() != manifest.stage_hash {
            return Err("the staged update does not match its own checksum".to_string());
        }
        for op in &manifest.ops {
            if let Op::RemoveDir { path, .. } = op {
                dir_removal_allowed(path)?;
            }
            if let Op::Put {
                path,
                stage_file,
                new,
                ..
            } = op
            {
                let file = self.file_path(stage_file)?;
                match fs::metadata(&file) {
                    Ok(meta) if meta.is_file() && meta.len() == new.size => {}
                    _ => {
                        return Err(format!(
                            "the staged file for {path} is missing or has the wrong size"
                        ));
                    }
                }
            }
        }
        Ok(manifest)
    }
}

// ---------------------------------------------------------------------------------------------
// The state of an operation, read from the card

/// Where one operation stands, from the card's own bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpState {
    /// The card is as it was before the operation.
    Old,
    /// The operation has been done.
    New,
    /// Neither: someone or something changed it. The text says what was found.
    Other(String),
}

/// The file at `rel` below the card folder: its hash and size, None when it is not there, an error when it is not a plain file.
pub fn file_state(root: &Path, rel: &str) -> Result<Option<Blob>, String> {
    let path = card_path(root, rel)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => sha256_file(&path)
            .map(Some)
            .map_err(|e| format!("{rel} could not be read: {e}")),
        Ok(_) => Err(format!("{rel} is not a plain file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{rel} could not be looked at: {e}")),
    }
}

/// The folders `Op::RemoveDir` may remove, and nothing else: an emuMMC's own `Nintendo*/Contents/registered/<8 hex digits>` folder (the
/// empty hash folders the console leaves behind; never the console's own root `Nintendo` folder, never `registered` itself) and the folders
/// at or below `atmosphere/exefs_patches` and `atmosphere/kip_patches` (the signature-patch folders and what is left of them). The card's
/// root, every top-level folder and every other system folder are refused here, whatever a plan says.
pub fn dir_removal_allowed(relative: &str) -> Result<(), String> {
    let path =
        utils::safe_relative_path(relative.trim_end_matches('/')).map_err(|e| e.to_string())?;
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let hash_folder = |name: &str| name.len() == 8 && name.chars().all(|c| c.is_ascii_hexdigit());
    let emummc_hash = parts.len() == 6
        && parts[0] == "emummc"
        && parts[2].starts_with("nintendo")
        && parts[3] == "contents"
        && parts[4] == "registered"
        && hash_folder(&parts[5]);
    let patch_folder = parts.len() >= 2
        && parts[0] == "atmosphere"
        && matches!(parts[1].as_str(), "exefs_patches" | "kip_patches");
    if emummc_hash || patch_folder {
        Ok(())
    } else {
        Err(format!("{relative} is not a folder this app removes"))
    }
}

/// The folder at `rel` below the card folder, for removing it: validated by `dir_removal_allowed` and never through a link.
fn dir_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    dir_removal_allowed(relative)?;
    let rel =
        utils::safe_relative_path(relative.trim_end_matches('/')).map_err(|e| e.to_string())?;
    utils::safe_join(root, &rel).map_err(|e| e.to_string())
}

/// Everything below a folder (files and folders, paths below the card root with `/`), without following links. Read-only.
fn entries_below(root: &Path, dir: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(dir)
        .follow_links(false)
        .min_depth(1)
        .into_iter()
    {
        let entry = entry.map_err(io::Error::other)?;
        if let Ok(rel) = entry.path().strip_prefix(root) {
            found.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(found)
}

/// What is inside the folder `relative` (files and folders, paths below the card root, sorted): the fingerprint a plan relies on for a folder it removes.
/// Empty when the folder is not there or is not one this app may remove. Read-only.
pub fn folder_listing(root: &Path, relative: &str) -> Vec<String> {
    let Ok(dir) = dir_path(root, relative) else {
        return Vec::new();
    };
    let mut found = entries_below(root, &dir).unwrap_or_default();
    found.sort();
    found
}

/// The state of a folder removal: `New` when the folder is gone, `Old` when it is there and holds nothing but what the run itself removes
/// first (`holds`), otherwise `Other` (it gained content, or it is not a folder).
fn dir_state(root: &Path, path: &str, holds: &[String]) -> Result<OpState, String> {
    let dir = dir_path(root, path)?;
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {
            let entries = entries_below(root, &dir)
                .map_err(|e| format!("{path} could not be looked at: {e}"))?;
            let extra: Vec<&String> = entries
                .iter()
                .filter(|e| !holds.iter().any(|h| h.eq_ignore_ascii_case(e)))
                .collect();
            Ok(if extra.is_empty() {
                OpState::Old
            } else {
                OpState::Other(format!(
                    "{path} has gained content ({} thing{}) since the update was prepared",
                    extra.len(),
                    if extra.len() == 1 { "" } else { "s" }
                ))
            })
        }
        Ok(_) => Ok(OpState::Other(format!("{path} is not a folder"))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(OpState::New),
        Err(e) => Err(format!("{path} could not be looked at: {e}")),
    }
}

fn theme_dirs(root: &Path, title_id: &str) -> (PathBuf, PathBuf) {
    let id = title_id.to_ascii_uppercase();
    (
        root.join("atmosphere/contents").join(&id),
        root.join("atmosphere/contents_quarantine").join(&id),
    )
}

/// The state of one operation on the card at `root`.
pub fn state_of(root: &Path, op: &Op) -> Result<OpState, String> {
    match op {
        Op::Put { path, new, old, .. } => {
            let now = file_state(root, path)?;
            Ok(match (&now, old) {
                (Some(b), _) if b.sha256 == new.sha256 => OpState::New,
                (None, None) => OpState::Old,
                (Some(b), Some(o)) if b.sha256 == o.sha256 => OpState::Old,
                (Some(_), None) => OpState::Other(format!(
                    "{path} exists, and it was not there when the update was prepared"
                )),
                (None, Some(_)) => OpState::Other(format!(
                    "{path} is gone, and it was there when the update was prepared"
                )),
                (Some(_), Some(_)) => {
                    OpState::Other(format!("{path} was changed after the update was prepared"))
                }
            })
        }
        Op::Remove { path, old, .. } => {
            let now = file_state(root, path)?;
            Ok(match now {
                None => OpState::New,
                Some(b) if b.sha256 == old.sha256 => OpState::Old,
                Some(_) => {
                    OpState::Other(format!("{path} was changed after the update was prepared"))
                }
            })
        }
        Op::RemoveDir { path, holds, .. } => dir_state(root, path, holds),
        Op::Quarantine { title_id, tree, .. } => {
            let (live, moved) = theme_dirs(root, title_id);
            Ok(match (live.is_dir(), moved.is_dir()) {
                (true, false) if tree_hash(&live) == *tree => OpState::Old,
                (false, true) if tree_hash(&moved) == *tree => OpState::New,
                (false, false) => {
                    OpState::Other(format!("the theme {title_id} is gone from the card"))
                }
                _ => OpState::Other(format!(
                    "the theme {title_id} was changed or moved after the update was prepared"
                )),
            })
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The run record (on this computer) and the journal (on the card)

/// One operation of a run, with the flag the old file had.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunOp {
    pub op: Op,
    /// The old file was marked read-only (the mark is put back by an undo).
    #[serde(default)]
    pub readonly: bool,
}

/// What one apply did, saved before the first write and finished after the last: the undo record.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunRecord {
    pub version: u32,
    pub run: String,
    pub plan_hash: String,
    pub card: CardIdentity,
    /// `applying`, `applied`, `rolled_back`, `rollback_failed`, `undoing` (an undo was stopped half way) or `undone`.
    pub state: String,
    pub started_at: String,
    #[serde(default)]
    pub finished_at: Option<String>,
    pub ops: Vec<RunOp>,
    #[serde(default)]
    pub new_dirs: Vec<String>,
    pub stage_hash: String,
    #[serde(default)]
    pub steps: Vec<serde_json::Value>,
}

impl RunRecord {
    fn path(dirs: &CareDirs, run: &str) -> PathBuf {
        dirs.run_dir(run).join("run.json")
    }

    pub fn load(dirs: &CareDirs, run: &str) -> Result<Self, String> {
        if run.is_empty() || run.contains(['/', '\\']) || run.contains("..") {
            return Err(format!("{run:?} is not a run id"));
        }
        let text = fs::read_to_string(Self::path(dirs, run))
            .map_err(|_| format!("there is no saved run {run} on this computer"))?;
        let record: Self = serde_json::from_str(&text)
            .map_err(|e| format!("the saved run {run} is not readable: {e}"))?;
        if record.version > RUN_VERSION {
            return Err(format!(
                "the saved run {run} was written by a newer version of this app"
            ));
        }
        Ok(record)
    }

    fn save(&self, dirs: &CareDirs) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        utils::atomic_write(&Self::path(dirs, &self.run), text.as_bytes())
            .map_err(|e| format!("the run record could not be saved: {e}"))
    }
}

/// What a run did to the card's emuMMC (the firmware, offline), saved beside the run's own record (`<backups>/<run>/emummc.json`).
/// The card's files and the emuMMC are two different writers, so this record is what lets ONE undo put both back, in the right order
/// (the emuMMC first: an older firmware with the new start-up files still starts, the reverse may not).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmummcRunRecord {
    /// `writing` (saved before the card writer starts: a stop here leaves the undo file, if the writer got that far), `applied` (written and
    /// read back), `not_changed` (the step failed before the writer wrote anything) or `undone` (put back).
    pub state: String,
    /// The firmware version the run put into the emuMMC.
    pub target: String,
    /// The delta file that was applied.
    pub delta: String,
    /// The saved original bytes of every area the delta changed; applying it puts the emuMMC back exactly.
    #[serde(default)]
    pub undo_file: Option<String>,
    /// The undo file's id (the `confirm` of the apply that puts it back).
    #[serde(default)]
    pub undo_confirm: Option<String>,
}

impl EmummcRunRecord {
    fn path(dirs: &CareDirs, run: &str) -> PathBuf {
        dirs.run_dir(run).join("emummc.json")
    }

    /// The emuMMC record of a run, when the run had an emuMMC step (read-only).
    pub fn load(dirs: &CareDirs, run: &str) -> Option<Self> {
        if run.is_empty() || run.contains(['/', '\\']) || run.contains("..") {
            return None;
        }
        serde_json::from_str(&fs::read_to_string(Self::path(dirs, run)).ok()?).ok()
    }

    pub fn save(&self, dirs: &CareDirs, run: &str) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        utils::atomic_write(&Self::path(dirs, run), text.as_bytes())
            .map_err(|e| format!("the emuMMC record of the run could not be saved: {e}"))
    }
}

/// A short line about a saved run, newest first in `list_runs`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RunSummary {
    pub run: String,
    pub plan_hash: String,
    pub card: String,
    pub state: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub files_changed: usize,
    pub themes_switched_off: usize,
    /// The run can be undone (it was applied or left half done, and not undone yet).
    pub can_undo: bool,
    /// The run also updated the card's emuMMC: its state (`writing`, `applied`, `not_changed`, `undone`), or null for a run of files only.
    pub system_software: Option<String>,
    /// The firmware version that run put into the emuMMC (null for a run of files only).
    pub system_software_target: Option<String>,
    pub steps: Vec<serde_json::Value>,
}

/// Every saved run for the card named `label` (case does not matter), newest first. Read-only.
pub fn list_runs(dirs: &CareDirs, label: &str) -> Vec<RunSummary> {
    let Ok(entries) = fs::read_dir(&dirs.backup_root) else {
        return Vec::new();
    };
    let mut runs: Vec<RunSummary> = entries
        .filter_map(Result::ok)
        .filter_map(|e| RunRecord::load(dirs, &e.file_name().to_string_lossy()).ok())
        .filter(|r| r.card.label.eq_ignore_ascii_case(label.trim()))
        .map(|r| {
            let emummc = EmummcRunRecord::load(dirs, &r.run);
            RunSummary {
                system_software: emummc.as_ref().map(|e| e.state.clone()),
                system_software_target: emummc.map(|e| e.target),
                can_undo: matches!(
                    r.state.as_str(),
                    "applied" | "applying" | "rollback_failed" | "undoing"
                ),
                files_changed: r
                    .ops
                    .iter()
                    .filter(|o| !matches!(o.op, Op::Quarantine { .. } | Op::RemoveDir { .. }))
                    .count(),
                themes_switched_off: r
                    .ops
                    .iter()
                    .filter(|o| matches!(o.op, Op::Quarantine { .. }))
                    .count(),
                run: r.run,
                plan_hash: r.plan_hash,
                card: r.card.label,
                state: r.state,
                started_at: r.started_at,
                finished_at: r.finished_at,
                steps: r.steps,
            }
        })
        .collect();
    runs.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(b.run.cmp(&a.run)));
    runs
}

/// A run whose journal is still on the card: it was stopped before it finished.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UnfinishedRun {
    pub run: String,
    pub plan_hash: String,
    pub started_at: Option<String>,
}

/// Looks for journals on the card (read-only).
pub fn unfinished_runs(root: &Path) -> Vec<UnfinishedRun> {
    let Ok(entries) = fs::read_dir(root.join(JOURNAL_DIR)) else {
        return Vec::new();
    };
    let mut found: Vec<UnfinishedRun> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .filter_map(|e| {
            let text = fs::read_to_string(e.path()).ok()?;
            let first = text.lines().next()?;
            let start: serde_json::Value = serde_json::from_str(first).ok()?;
            (start["t"] == "start").then(|| UnfinishedRun {
                run: start["run"].as_str().unwrap_or_default().to_string(),
                plan_hash: start["plan_hash"].as_str().unwrap_or_default().to_string(),
                started_at: start["at"].as_str().map(str::to_string),
            })
        })
        .filter(|u| !u.run.is_empty())
        .collect();
    found.sort_by(|a, b| a.run.cmp(&b.run));
    found
}

/// The journal on the card: one fsynced JSON line per event.
struct Journal {
    file: File,
}

impl Journal {
    fn open(root: &Path, run: &str, create: bool) -> Result<Self, String> {
        let dir = root.join(JOURNAL_DIR);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("the journal folder could not be made: {e}"))?;
        let path = dir.join(format!("{run}.jsonl"));
        let mut options = OpenOptions::new();
        options.append(true);
        if create {
            options.create(true);
        }
        let file = options
            .open(&path)
            .map_err(|e| format!("the journal could not be opened: {e}"))?;
        sync_dir(&dir);
        Ok(Self { file })
    }

    fn event(&mut self, value: serde_json::Value) -> Result<(), String> {
        writeln!(self.file, "{value}")
            .map_err(|e| format!("the journal could not be written: {e}"))?;
        self.file
            .sync_data()
            .map_err(|e| format!("the journal could not be saved: {e}"))
    }
}

fn remove_journal_and_tmp(root: &Path, run: &str) {
    let _ = fs::remove_file(root.join(JOURNAL_DIR).join(format!("{run}.jsonl")));
    let _ = fs::remove_dir_all(root.join(TMP_DIR).join(run));
    // Empty helper folders go too, so a finished run leaves only the record.
    for dir in [JOURNAL_DIR, TMP_DIR] {
        let _ = fs::remove_dir(root.join(dir));
    }
    // A run that wrote no record (a change to a menu file only) leaves this app's own folder empty: it goes too (a folder with the record in it stays).
    if let Some(own) = Path::new(RECORD_REL)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        let _ = fs::remove_dir(root.join(own));
    }
}

// ---------------------------------------------------------------------------------------------
// Test seam, progress and errors

/// A boundary of the apply where a test may stop the run exactly as a kill would (no cleanup, nothing more written).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    AfterStart,
    AfterBackup(usize),
    /// A staged file was written under its temporary name (nothing on the card has changed yet).
    AfterTemp(usize),
    /// The card was changed by operation `n` (renamed into place, removed or switched off) and the journal does not know yet.
    AfterChange(usize),
    /// The journal recorded operation `n` as done.
    AfterDone(usize),
    BeforeFinish,
    /// While undoing: after operation `n` was put back.
    AfterRevert(usize),
}

/// Production code passes `Hooks::none()`.
pub struct Hooks<'a> {
    pub stop_at: Option<&'a dyn Fn(Boundary) -> bool>,
}

impl Hooks<'_> {
    pub const fn none() -> Hooks<'static> {
        Hooks { stop_at: None }
    }
}

/// Why `revert_all` did not finish: a refusal (nothing changed) or a stop on the way.
enum Bad {
    Apply(ApplyError),
    Stop(Stop),
}

/// The internal reason to stop.
enum Stop {
    /// The test seam asked for a stop: leave everything exactly as it is.
    Interrupted,
    Fail(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Stop::Fail(message)
    }
}

fn tick(hooks: &Hooks, boundary: Boundary) -> Result<(), Stop> {
    match hooks.stop_at {
        Some(f) if f(boundary) => Err(Stop::Interrupted),
        _ => Ok(()),
    }
}

/// How far an apply (or an undo) has got, for a progress line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// `check`, `save`, `write`, `finish` (apply) or `restore` (undo).
    pub stage: &'static str,
    pub done: usize,
    pub total: usize,
    /// The thing this is about: the id of the item (an app, `atmosphere`, `themes`, `record`); the API turns it into a name.
    pub current: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// Refused before anything was written (a stable code and the words).
    Refused { code: &'static str, message: String },
    /// The card is not as the plan saw it: these files were changed (nothing was written).
    CardChanged { paths: Vec<String> },
    /// Stopped by an error after the run began. `rolled_back` says whether the card was put back as it was.
    Failed {
        run: String,
        message: String,
        rolled_back: bool,
    },
    /// The test seam stopped the run.
    Interrupted { run: String },
}

fn refused(code: &'static str, message: impl Into<String>) -> ApplyError {
    ApplyError::Refused {
        code,
        message: message.into(),
    }
}

impl From<Refusal> for ApplyError {
    fn from(r: Refusal) -> Self {
        ApplyError::Refused {
            code: r.code,
            message: r.message,
        }
    }
}

/// What a finished apply did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyOutcome {
    pub run: String,
    pub resumed: bool,
    pub files_written: usize,
    pub files_removed: usize,
    pub themes_switched_off: usize,
    pub bytes_written: u64,
    /// Empty folders removed (`Op::RemoveDir`).
    pub folders_removed: usize,
}

/// What a finished undo did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoOutcome {
    pub run: String,
    pub files_restored: usize,
    pub files_removed: usize,
    pub themes_switched_on: usize,
    /// Folders made again (`Op::RemoveDir` put back, empty).
    pub folders_restored: usize,
    /// `undone` (a finished run) or `rolled_back` (a run that was stopped before it finished).
    pub state: &'static str,
}

// ---------------------------------------------------------------------------------------------
// Apply

fn new_run_id(manifest: &StageManifest) -> String {
    format!(
        "{}-{}",
        crate::core::clock::stamp_now(),
        manifest.plan_hash.chars().take(8).collect::<String>()
    )
}

/// The directories the Put operations need that the card does not have yet, shallowest first.
fn directories_to_create(root: &Path, ops: &[Op]) -> Vec<String> {
    let mut wanted = BTreeSet::new();
    for op in ops {
        if let Op::Put { path, .. } = op {
            let mut parts: Vec<&str> = path.split('/').collect();
            parts.pop();
            for end in 1..=parts.len() {
                wanted.insert(parts[..end].join("/"));
            }
        }
    }
    if ops.iter().any(|op| matches!(op, Op::Quarantine { .. })) {
        wanted.insert("atmosphere/contents_quarantine".to_string());
    }
    let mut missing: Vec<String> = wanted
        .into_iter()
        .filter(|dir| !root.join(dir).exists())
        .collect();
    missing.sort_by_key(|d| d.matches('/').count());
    missing
}

fn is_readonly(root: &Path, op: &Op) -> bool {
    let path = match op {
        Op::Put {
            path, old: Some(_), ..
        }
        | Op::Remove { path, .. } => path,
        _ => return false,
    };
    card_path(root, path)
        .ok()
        .and_then(|p| fs::metadata(p).ok())
        .is_some_and(|m| m.permissions().readonly())
}

fn blob_path(dirs: &CareDirs, run: &str, index: usize) -> PathBuf {
    dirs.run_dir(run).join("blobs").join(index.to_string())
}

/// Saves the old bytes of operation `index` (once; a blob that is already right is kept).
fn save_old(root: &Path, dirs: &CareDirs, run: &str, index: usize, op: &Op) -> Result<(), String> {
    let (path, old) = match op {
        Op::Put {
            path,
            old: Some(old),
            ..
        } => (path, old),
        Op::Remove { path, old, .. } => (path, old),
        _ => return Ok(()),
    };
    let blob = blob_path(dirs, run, index);
    if let Ok(existing) = sha256_file(&blob)
        && existing == *old
    {
        return Ok(());
    }
    let source = card_path(root, path)?;
    let copy = copy_hashed(&source, &blob)
        .map_err(|e| format!("{path} could not be saved before it is replaced: {e}"))?;
    if copy != *old {
        let _ = fs::remove_file(&blob);
        return Err(format!("{path} changed while it was being saved"));
    }
    Ok(())
}

/// Makes a file writable again before it is replaced or removed (a read-only mark must not stop an update; the undo puts the mark back).
fn make_writable(path: &Path) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    let mut permissions = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(permissions.mode() | 0o200);
    }
    #[cfg(not(unix))]
    {
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
    }
    let _ = fs::set_permissions(path, permissions);
}

/// Puts a staged file in place: temporary name, flushed, checked, renamed over the old one.
#[allow(clippy::too_many_arguments)]
fn place_file(
    root: &Path,
    stage: &StageDir,
    run: &str,
    index: usize,
    path: &str,
    stage_file: &str,
    new: &Blob,
    readonly: bool,
    hooks: &Hooks,
) -> Result<(), Stop> {
    let source = stage.file_path(stage_file)?;
    let tmp = root.join(TMP_DIR).join(run).join(format!("{index}.part"));
    let written =
        copy_hashed(&source, &tmp).map_err(|e| format!("{path} could not be written: {e}"))?;
    if written != *new {
        let _ = fs::remove_file(&tmp);
        return Err(Stop::Fail(format!(
            "the staged file for {path} does not match its checksum, so it was not used"
        )));
    }
    // Read it back from the card by hash before it takes the real name (a write that did not reach the card as the bytes it was given is caught here,
    // not later): the file is hashed again from the card, never from what was just written from memory.
    let readback = sha256_file(&tmp)
        .map_err(|e| format!("{path} could not be read back from the card: {e}"))?;
    if readback != *new {
        let _ = fs::remove_file(&tmp);
        return Err(Stop::Fail(format!(
            "{path} was not on the card as the bytes it was given when it was read back, so it was not used"
        )));
    }
    tick(hooks, Boundary::AfterTemp(index))?;
    let dest = card_path(root, path)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("the folder for {path} could not be made: {e}"))?;
    }
    if readonly {
        make_writable(&dest);
    }
    fs::rename(&tmp, &dest).map_err(|e| format!("{path} could not be put in place: {e}"))?;
    if let Some(parent) = dest.parent() {
        sync_dir(parent);
    }
    tick(hooks, Boundary::AfterChange(index))?;
    Ok(())
}

fn do_op(
    root: &Path,
    stage: &StageDir,
    run: &str,
    index: usize,
    run_op: &RunOp,
    hooks: &Hooks,
) -> Result<(), Stop> {
    match &run_op.op {
        Op::Put {
            path,
            stage_file,
            new,
            ..
        } => place_file(
            root,
            stage,
            run,
            index,
            path,
            stage_file,
            new,
            run_op.readonly,
            hooks,
        ),
        Op::Remove { path, .. } => {
            let dest = card_path(root, path)?;
            if run_op.readonly {
                make_writable(&dest);
            }
            fs::remove_file(&dest)
                .map_err(|e| Stop::Fail(format!("{path} could not be removed: {e}")))?;
            if let Some(parent) = dest.parent() {
                sync_dir(parent);
            }
            tick(hooks, Boundary::AfterChange(index))
        }
        Op::RemoveDir { path, .. } => {
            // Right before the removal: the folder must be empty NOW (the check at the start allowed what this run removes itself).
            let dir = dir_path(root, path)?;
            let left = entries_below(root, &dir)
                .map_err(|e| Stop::Fail(format!("{path} could not be looked at: {e}")))?;
            if !left.is_empty() {
                return Err(Stop::Fail(format!(
                    "{path} is not empty any more ({} thing{} in it), so it was not removed",
                    left.len(),
                    if left.len() == 1 { "" } else { "s" }
                )));
            }
            fs::remove_dir(&dir)
                .map_err(|e| Stop::Fail(format!("{path} could not be removed: {e}")))?;
            if let Some(parent) = dir.parent() {
                sync_dir(parent);
            }
            tick(hooks, Boundary::AfterChange(index))
        }
        Op::Quarantine { title_id, .. } => {
            contents::quarantine(root, title_id).map_err(|e| {
                Stop::Fail(format!(
                    "the theme {title_id} could not be switched off: {e}"
                ))
            })?;
            tick(hooks, Boundary::AfterChange(index))
        }
    }
}

/// Puts one operation back. The caller has checked that the operation is in its NEW state.
fn revert_op(
    root: &Path,
    dirs: &CareDirs,
    run: &str,
    index: usize,
    run_op: &RunOp,
) -> Result<(), String> {
    let restore = |path: &str, old: &Blob| -> Result<(), String> {
        let blob = blob_path(dirs, run, index);
        let have = sha256_file(&blob).map_err(|_| {
            format!("the saved copy of {path} is missing, so it cannot be put back")
        })?;
        if have != *old {
            return Err(format!(
                "the saved copy of {path} is damaged, so it was not used"
            ));
        }
        let tmp = root.join(TMP_DIR).join(run).join(format!("{index}.back"));
        let copy =
            copy_hashed(&blob, &tmp).map_err(|e| format!("{path} could not be restored: {e}"))?;
        if copy != *old {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "{path} was not restored exactly, so it was left as it is"
            ));
        }
        let dest = card_path(root, path)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::rename(&tmp, &dest).map_err(|e| format!("{path} could not be restored: {e}"))?;
        if run_op.readonly
            && let Ok(meta) = fs::metadata(&dest)
        {
            let mut permissions = meta.permissions();
            permissions.set_readonly(true);
            let _ = fs::set_permissions(&dest, permissions);
        }
        if let Some(parent) = dest.parent() {
            sync_dir(parent);
        }
        Ok(())
    };
    match &run_op.op {
        Op::Put {
            path,
            old: Some(old),
            ..
        } => restore(path, old),
        Op::Put {
            path, old: None, ..
        } => {
            let dest = card_path(root, path)?;
            fs::remove_file(&dest).map_err(|e| format!("{path} could not be removed: {e}"))?;
            if let Some(parent) = dest.parent() {
                sync_dir(parent);
            }
            Ok(())
        }
        Op::Remove { path, old, .. } => restore(path, old),
        Op::RemoveDir { path, .. } => {
            let dir = dir_path(root, path)?;
            fs::create_dir_all(&dir).map_err(|e| format!("{path} could not be made again: {e}"))?;
            if let Some(parent) = dir.parent() {
                sync_dir(parent);
            }
            Ok(())
        }
        Op::Quarantine { title_id, .. } => contents::restore(root, title_id)
            .map(|_| ())
            .map_err(|e| format!("the theme {title_id} could not be switched back on: {e}")),
    }
}

/// Removes the directories a run created, when they are empty (deepest first).
fn prune_new_dirs(root: &Path, dirs: &[String]) {
    let mut deepest_first: Vec<&String> = dirs.iter().collect();
    deepest_first.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
    for dir in deepest_first {
        if let Ok(path) = card_path(root, dir) {
            let _ = fs::remove_dir(path);
        }
    }
}

/// Looks at every operation of a run and says where it stands, refusing (writing nothing) when the card is not as a put-back needs.
/// `strict` demands that every operation is in its NEW state (a finished run); otherwise an operation may also be in its OLD state.
fn scan_revert(
    root: &Path,
    dirs: &CareDirs,
    record: &RunRecord,
    strict: bool,
) -> Result<Vec<OpState>, Bad> {
    // 1. Look at everything first.
    let mut states = Vec::new();
    let mut changed = Vec::new();
    for run_op in &record.ops {
        // A removed folder only has to exist again for the put-back to be right: one that is already there (the console made it again, or the
        // run stopped before removing it) is left as it is, never a reason to refuse the rest of the undo.
        if let Op::RemoveDir { path, .. } = &run_op.op {
            let exists = dir_path(root, path)
                .map(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
                .map_err(|m| Bad::Apply(refused("unreadable", m)))?;
            states.push(if exists { OpState::Old } else { OpState::New });
            continue;
        }
        match state_of(root, &run_op.op) {
            Ok(state) => {
                if let OpState::Other(_) = state {
                    changed.push(run_op.op.label());
                } else if strict && state == OpState::Old {
                    changed.push(run_op.op.label());
                }
                states.push(state);
            }
            Err(message) => return Err(Bad::Apply(refused("unreadable", message))),
        }
    }
    if !changed.is_empty() {
        return Err(Bad::Apply(ApplyError::CardChanged { paths: changed }));
    }
    // 2. Every saved copy that will be needed must be there and right.
    for (index, (run_op, state)) in record.ops.iter().zip(&states).enumerate() {
        if *state != OpState::New {
            continue;
        }
        let (path, old) = match &run_op.op {
            Op::Put {
                path,
                old: Some(old),
                ..
            } => (path, old),
            Op::Remove { path, old, .. } => (path, old),
            _ => continue,
        };
        match sha256_file(&blob_path(dirs, &record.run, index)) {
            Ok(have) if have == *old => {}
            _ => {
                return Err(Bad::Apply(refused(
                    "backup_missing",
                    format!(
                        "the saved copy of {path} is missing or damaged, so this cannot be put back safely"
                    ),
                )));
            }
        }
    }
    Ok(states)
}

/// Puts back every operation that is in its NEW state, newest first.
fn run_revert(
    root: &Path,
    dirs: &CareDirs,
    record: &RunRecord,
    states: &[OpState],
    hooks: &Hooks,
    progress: &mut dyn FnMut(Step),
) -> Result<(usize, usize, usize, usize), Bad> {
    let (mut restored, mut removed, mut themes, mut folders) = (0usize, 0usize, 0usize, 0usize);
    let total = record.ops.len();
    for (index, (run_op, state)) in record.ops.iter().zip(states).enumerate().rev() {
        if *state != OpState::New {
            continue;
        }
        progress(Step {
            stage: "restore",
            done: total - index - 1,
            total,
            current: Some(run_op.op.item().to_string()),
        });
        revert_op(root, dirs, &record.run, index, run_op).map_err(|m| Bad::Stop(Stop::Fail(m)))?;
        match &run_op.op {
            Op::Put { old: Some(_), .. } | Op::Remove { .. } => restored += 1,
            Op::Put { old: None, .. } => removed += 1,
            Op::Quarantine { .. } => themes += 1,
            Op::RemoveDir { .. } => folders += 1,
        }
        tick(hooks, Boundary::AfterRevert(index)).map_err(Bad::Stop)?;
    }
    Ok((restored, removed, themes, folders))
}

/// Scan, then put back.
fn revert_all(
    root: &Path,
    dirs: &CareDirs,
    record: &RunRecord,
    strict: bool,
    hooks: &Hooks,
    progress: &mut dyn FnMut(Step),
) -> Result<(usize, usize, usize, usize), Bad> {
    let states = scan_revert(root, dirs, record, strict)?;
    run_revert(root, dirs, record, &states, hooks, progress)
}

fn run_failed(run: &str, message: String, rolled_back: bool) -> ApplyError {
    ApplyError::Failed {
        run: run.to_string(),
        message,
        rolled_back,
    }
}

/// Applies the staged operations to the card. Resumes a run of the same plan that was stopped before it finished.
/// Writes only below the card's folder, and the record and backups under `dirs.backup_root`.
pub fn apply(
    wc: &WritableCard,
    stage: &StageDir,
    dirs: &CareDirs,
    hooks: &Hooks,
    progress: &mut dyn FnMut(Step),
) -> Result<ApplyOutcome, ApplyError> {
    let root = wc.root();
    let manifest = stage.load().map_err(|m| refused("stage_unusable", m))?;
    if manifest.card != wc.identity {
        return Err(refused(
            "different_card",
            format!(
                "This update was prepared for {} ({} bytes), and this card is not that one.",
                manifest.card.label, manifest.card.size_bytes
            ),
        ));
    }
    // A run that was stopped earlier decides whether this is a resume.
    let unfinished = unfinished_runs(root);
    let (run, resumed) = match unfinished.as_slice() {
        [] => (new_run_id(&manifest), false),
        [one] if one.plan_hash == manifest.plan_hash => (one.run.clone(), true),
        [one] => {
            return Err(refused(
                "unfinished_run",
                format!(
                    "An earlier update of this card (run {}) was stopped before it finished. Finish it with the same plan ({}) or put the card back with undo for run {}.",
                    one.run, one.plan_hash, one.run
                ),
            ));
        }
        _ => {
            return Err(refused(
                "unfinished_run",
                "More than one earlier update of this card was stopped before it finished. Put the card back with undo, one run at a time.",
            ));
        }
    };
    let total = manifest.ops.len();
    progress(Step {
        stage: "check",
        done: 0,
        total,
        current: None,
    });

    // 1. The card must be as the plan saw it (a resume allows finished operations too).
    let mut changed = Vec::new();
    let mut ops: Vec<RunOp> = Vec::new();
    for op in &manifest.ops {
        match state_of(root, op) {
            Ok(OpState::Old) => {}
            Ok(OpState::New) if resumed => {}
            Ok(OpState::New) | Ok(OpState::Other(_)) => changed.push(op.label()),
            Err(message) => return Err(refused("unreadable", message)),
        }
        ops.push(RunOp {
            op: op.clone(),
            readonly: is_readonly(root, op),
        });
    }
    if !changed.is_empty() {
        return Err(ApplyError::CardChanged { paths: changed });
    }
    // 2. The space.
    if !resumed
        && let Some(free) = wc.free_bytes()
        && free < manifest.bytes_needed
    {
        return Err(refused(
            "no_space",
            format!(
                "There is not enough space on the card: it has {free} bytes free and this update needs {}.",
                manifest.bytes_needed
            ),
        ));
    }

    // 3. Intent first: the record on this computer, then the journal on the card.
    let run_dir = dirs.run_dir(&run);
    let mut record = if resumed {
        RunRecord::load(dirs, &run).map_err(|m| refused("run_record_missing", m))?
    } else {
        let record = RunRecord {
            version: if manifest
                .ops
                .iter()
                .any(|o| matches!(o, Op::RemoveDir { .. }))
            {
                RUN_VERSION
            } else {
                1
            },
            run: run.clone(),
            plan_hash: manifest.plan_hash.clone(),
            card: manifest.card.clone(),
            state: "applying".to_string(),
            started_at: now(),
            finished_at: None,
            ops,
            new_dirs: directories_to_create(root, &manifest.ops),
            stage_hash: manifest.stage_hash.clone(),
            steps: manifest.steps.clone(),
        };
        fs::create_dir_all(run_dir.join("blobs")).map_err(|e| {
            refused(
                "backup_folder",
                format!("The folder for the saved files could not be made: {e}"),
            )
        })?;
        record.save(dirs).map_err(|m| refused("backup_folder", m))?;
        record
    };
    if resumed && record.stage_hash != manifest.stage_hash {
        return Err(refused(
            "run_record_mismatch",
            "The saved record of the stopped run is not for this update.",
        ));
    }
    let outcome = run_apply(
        root,
        stage,
        dirs,
        &manifest,
        &mut record,
        resumed,
        hooks,
        progress,
    );
    match outcome {
        Ok(outcome) => Ok(outcome),
        Err(Stop::Interrupted) => Err(ApplyError::Interrupted { run }),
        Err(Stop::Fail(message)) => {
            // A handled error: put the card back as it was. If that fails too, the journal stays for an undo.
            let rolled = revert_all(root, dirs, &record, false, &Hooks::none(), &mut |_| {});
            match rolled {
                Ok(_) => {
                    record.state = "rolled_back".to_string();
                    record.finished_at = Some(now());
                    let _ = record.save(dirs);
                    remove_journal_and_tmp(root, &run);
                    prune_new_dirs(root, &record.new_dirs);
                    Err(run_failed(&run, message, true))
                }
                Err(_) => {
                    record.state = "rollback_failed".to_string();
                    let _ = record.save(dirs);
                    Err(run_failed(&run, message, false))
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_apply(
    root: &Path,
    stage: &StageDir,
    dirs: &CareDirs,
    manifest: &StageManifest,
    record: &mut RunRecord,
    resumed: bool,
    hooks: &Hooks,
    progress: &mut dyn FnMut(Step),
) -> Result<ApplyOutcome, Stop> {
    let run = record.run.clone();
    let total = record.ops.len();
    let mut journal = Journal::open(root, &run, !resumed)?;
    if resumed {
        journal.event(serde_json::json!({"t": "resume", "at": now()}))?;
    } else {
        journal.event(serde_json::json!({
            "t": "start", "run": run, "plan_hash": manifest.plan_hash, "at": now(),
            "stage_hash": manifest.stage_hash, "ops": total, "card": manifest.card.label,
            "new_dirs": record.new_dirs,
        }))?;
    }
    tick(hooks, Boundary::AfterStart)?;

    // Save the old bytes of everything that will be replaced or removed, before the first write.
    for (index, run_op) in record.ops.iter().enumerate() {
        progress(Step {
            stage: "save",
            done: index,
            total,
            current: Some(run_op.op.item().to_string()),
        });
        // A finished operation's old bytes were saved earlier (and are gone from the card).
        if resumed && state_of(root, &run_op.op)? == OpState::New {
            continue;
        }
        save_old(root, dirs, &run, index, &run_op.op)?;
        if let Op::Put {
            old: Some(old),
            path,
            ..
        }
        | Op::Remove { old, path, .. } = &run_op.op
        {
            journal.event(
                serde_json::json!({"t": "saved", "i": index, "path": path, "sha256": old.sha256}),
            )?;
        }
        tick(hooks, Boundary::AfterBackup(index))?;
    }
    journal.event(serde_json::json!({"t": "phase", "name": "writing"}))?;

    for dir in &record.new_dirs {
        let path = card_path(root, dir)?;
        fs::create_dir_all(&path)
            .map_err(|e| format!("the folder {dir} could not be made: {e}"))?;
    }
    let (mut written, mut removed, mut themes, mut bytes, mut folders) =
        (0usize, 0usize, 0usize, 0u64, 0usize);
    for (index, run_op) in record.ops.iter().enumerate() {
        progress(Step {
            stage: "write",
            done: index,
            total,
            current: Some(run_op.op.item().to_string()),
        });
        match state_of(root, &run_op.op)? {
            OpState::New => {
                // Done before a stop: counted, not repeated.
            }
            OpState::Old => {
                do_op(root, stage, &run, index, run_op, hooks)?;
                journal.event(serde_json::json!({"t": "done", "i": index}))?;
            }
            OpState::Other(why) => return Err(Stop::Fail(why)),
        }
        match &run_op.op {
            Op::Put { new, .. } => {
                written += 1;
                bytes += new.size;
            }
            Op::Remove { .. } => removed += 1,
            Op::Quarantine { .. } => themes += 1,
            Op::RemoveDir { .. } => folders += 1,
        }
        tick(hooks, Boundary::AfterDone(index))?;
    }
    progress(Step {
        stage: "finish",
        done: total,
        total,
        current: None,
    });
    tick(hooks, Boundary::BeforeFinish)?;
    journal.event(serde_json::json!({"t": "phase", "name": "applied", "at": now()}))?;
    // Keep a copy of the journal with the run on this computer, finish the record, then clear the card.
    let _ = fs::copy(
        root.join(JOURNAL_DIR).join(format!("{run}.jsonl")),
        dirs.run_dir(&run).join("journal.jsonl"),
    );
    record.state = "applied".to_string();
    record.finished_at = Some(now());
    record.save(dirs)?;
    remove_journal_and_tmp(root, &run);
    Ok(ApplyOutcome {
        run,
        resumed,
        files_written: written,
        files_removed: removed,
        themes_switched_off: themes,
        bytes_written: bytes,
        folders_removed: folders,
    })
}

// ---------------------------------------------------------------------------------------------
// Undo

/// Puts a run back exactly: a finished run (`applied`) or one stopped before it finished (`applying`, `rollback_failed`).
/// Refuses, naming the files, when the card changed since (a file that is neither the old nor the new bytes).
pub fn undo_run(
    wc: &WritableCard,
    dirs: &CareDirs,
    run: &str,
    hooks: &Hooks,
    progress: &mut dyn FnMut(Step),
) -> Result<UndoOutcome, ApplyError> {
    let root = wc.root();
    let mut record = RunRecord::load(dirs, run).map_err(|m| refused("no_such_run", m))?;
    if !record.card.label.eq_ignore_ascii_case(&wc.identity.label)
        || record.card.size_bytes != wc.identity.size_bytes
    {
        return Err(refused(
            "different_card",
            format!(
                "That run changed {} and this card is not that one.",
                record.card.label
            ),
        ));
    }
    let strict = match record.state.as_str() {
        "applied" => true,
        "applying" | "rollback_failed" | "undoing" => false,
        "undone" | "rolled_back" => {
            return Err(refused(
                "already_undone",
                "That update was already put back.",
            ));
        }
        other => {
            return Err(refused(
                "no_such_run",
                format!("That run is in an unknown state ({other})."),
            ));
        }
    };
    let states = match scan_revert(root, dirs, &record, strict) {
        Ok(states) => states,
        Err(Bad::Apply(error)) => return Err(error),
        Err(Bad::Stop(Stop::Interrupted)) => {
            return Err(ApplyError::Interrupted {
                run: run.to_string(),
            });
        }
        Err(Bad::Stop(Stop::Fail(message))) => return Err(run_failed(run, message, false)),
    };
    if strict {
        // From here a stop leaves a half put-back card: the record says so, and a second undo finishes the job.
        record.state = "undoing".to_string();
        record.save(dirs).map_err(|m| refused("backup_folder", m))?;
    }
    match run_revert(root, dirs, &record, &states, hooks, progress) {
        Ok((restored, removed, themes, folders)) => {
            record.state = if strict { "undone" } else { "rolled_back" }.to_string();
            record.finished_at = Some(now());
            record.save(dirs).map_err(|m| refused("backup_folder", m))?;
            remove_journal_and_tmp(root, run);
            prune_new_dirs(root, &record.new_dirs);
            Ok(UndoOutcome {
                run: run.to_string(),
                files_restored: restored,
                files_removed: removed,
                themes_switched_on: themes,
                folders_restored: folders,
                state: if strict { "undone" } else { "rolled_back" },
            })
        }
        Err(Bad::Apply(error)) => Err(error),
        Err(Bad::Stop(Stop::Interrupted)) => Err(ApplyError::Interrupted {
            run: run.to_string(),
        }),
        Err(Bad::Stop(Stop::Fail(message))) => Err(run_failed(run, message, false)),
    }
}

// ---------------------------------------------------------------------------------------------
// Verify (read-only)

/// One thing that is not as it should be after an apply.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Mismatch {
    pub path: String,
    /// `missing`, `different`, `still_there`, `not_switched_off`, `unreadable`.
    pub problem: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VerifyReport {
    pub checked: usize,
    pub ok: usize,
    pub mismatches: Vec<Mismatch>,
}

/// Re-reads the card and compares every operation with what it should have produced. Read-only.
pub fn verify_ops(root: &Path, ops: &[Op]) -> VerifyReport {
    let mut report = VerifyReport {
        checked: ops.len(),
        ok: 0,
        mismatches: Vec::new(),
    };
    for op in ops {
        let problem = match op {
            Op::Put { path, new, .. } => match file_state(root, path) {
                Ok(Some(b)) if b.sha256 == new.sha256 => None,
                Ok(Some(_)) => Some("different"),
                Ok(None) => Some("missing"),
                Err(_) => Some("unreadable"),
            },
            Op::Remove { path, .. } => match file_state(root, path) {
                Ok(None) => None,
                Ok(Some(_)) => Some("still_there"),
                Err(_) => Some("unreadable"),
            },
            Op::RemoveDir { path, .. } => match dir_path(root, path) {
                Ok(dir) => match fs::symlink_metadata(&dir) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    Err(_) => Some("unreadable"),
                    Ok(_) => Some("still_there"),
                },
                Err(_) => Some("unreadable"),
            },
            Op::Quarantine { title_id, .. } => {
                let (live, moved) = theme_dirs(root, title_id);
                if moved.is_dir() && !live.exists() {
                    None
                } else {
                    Some("not_switched_off")
                }
            }
        };
        match problem {
            None => report.ok += 1,
            Some(problem) => report.mismatches.push(Mismatch {
                path: op.label(),
                problem,
            }),
        }
    }
    report
}

// ---------------------------------------------------------------------------------------------
// Case-insensitive names (the card is FAT)

/// How a new card path meets what the card already has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// The path, using the card's own spelling for every part that exists (a new part keeps the new spelling).
    Path(String),
    /// More than one existing entry matches ignoring case: the card cannot be a FAT card, and the write could not be certain.
    Ambiguous(String),
}

/// Resolves `relative` (with `/`) against the card folder ignoring case, the way FAT does: `Switch/App.nro` and `switch/app.nro` are one file.
pub fn resolve_existing(root: &Path, relative: &str) -> Resolved {
    let mut current = root.to_path_buf();
    let mut parts_out: Vec<String> = Vec::new();
    let mut exists = true;
    for part in relative.split('/') {
        let mut chosen: Option<String> = None;
        if exists && let Ok(entries) = fs::read_dir(&current) {
            let names: Vec<String> = entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            if names.iter().any(|n| n == part) {
                chosen = Some(part.to_string());
            } else {
                let same: Vec<&String> = names
                    .iter()
                    .filter(|n| n.eq_ignore_ascii_case(part))
                    .collect();
                match same.as_slice() {
                    [] => {}
                    [one] => chosen = Some((*one).clone()),
                    _ => return Resolved::Ambiguous(format!("{} and {}", same[0], same[1])),
                }
            }
        }
        match chosen {
            Some(name) => {
                current.push(&name);
                parts_out.push(name);
            }
            None => {
                exists = false;
                current.push(part);
                parts_out.push(part.to_string());
            }
        }
    }
    Resolved::Path(parts_out.join("/"))
}

/// FAT limits one name to 255 characters (UTF-16 units).
pub fn name_too_long(relative: &str) -> Option<String> {
    relative
        .split('/')
        .find(|part| part.encode_utf16().count() > 255)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::carestage::testkit::{dirs_in, put, temp};
    use std::cell::Cell;
    use std::collections::BTreeMap;

    fn identity() -> CardIdentity {
        CardIdentity {
            label: "SWITCHTEST".to_string(),
            size_bytes: 1000,
            model: None,
        }
    }

    fn handle(root: &Path) -> CardHandle {
        CardHandle {
            identity: identity(),
            mount: root.to_path_buf(),
            is_main: false,
            kind: "switch_card".to_string(),
            free_bytes: Some(1 << 40),
        }
    }

    /// Every file (with its hash) and every folder of the card, to compare two states byte for byte.
    fn snapshot(root: &Path) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for entry in walkdir::WalkDir::new(root)
            .min_depth(1)
            .into_iter()
            .filter_map(Result::ok)
        {
            let rel = entry
                .path()
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if entry.file_type().is_dir() {
                map.insert(rel, "<folder>".to_string());
            } else {
                map.insert(rel, sha256_file(entry.path()).unwrap().sha256);
            }
        }
        map
    }

    struct Spec<'a> {
        puts: Vec<(&'a str, &'a [u8])>,
        removes: Vec<&'a str>,
        themes: Vec<&'a str>,
    }

    /// Stages the operations against the card as it is now (the way a build does) and seals the manifest.
    fn stage_of(
        base: &Path,
        root: &Path,
        spec: &Spec,
        plan_hash: &str,
    ) -> (StageDir, StageManifest) {
        let dirs = dirs_in(base);
        let stage = StageDir::new(dirs.stage_dir(plan_hash));
        fs::create_dir_all(stage.files_root()).unwrap();
        let mut ops = Vec::new();
        for (path, bytes) in &spec.puts {
            let staged = stage.file_path(path).unwrap();
            fs::create_dir_all(staged.parent().unwrap()).unwrap();
            fs::write(&staged, bytes).unwrap();
            ops.push(Op::Put {
                path: path.to_string(),
                item: "app".to_string(),
                stage_file: path.to_string(),
                new: Blob {
                    sha256: sha256_bytes(bytes),
                    size: bytes.len() as u64,
                },
                old: file_state(root, path).unwrap(),
                mode: "U".to_string(),
            });
        }
        for path in &spec.removes {
            ops.push(Op::Remove {
                path: path.to_string(),
                item: "app".to_string(),
                old: file_state(root, path).unwrap().unwrap(),
                reason: "test".to_string(),
            });
        }
        for tid in &spec.themes {
            ops.push(Op::Quarantine {
                title_id: tid.to_string(),
                name: Some("A theme".to_string()),
                tree: tree_hash(&root.join("atmosphere/contents").join(tid)),
            });
        }
        let manifest = StageManifest {
            version: 1,
            plan_hash: plan_hash.to_string(),
            card: identity(),
            created_at: "2026-11-28T10:00:00Z".to_string(),
            ops,
            bytes_new: 0,
            bytes_needed: 0,
            notes: Vec::new(),
            steps: vec![serde_json::json!({"id": "app"})],
            stage_hash: String::new(),
        }
        .seal();
        fs::write(
            stage.manifest_path(),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        (stage, manifest)
    }

    const THEME: &str = "0100000000001000";

    /// A fake card and the staged operations for the standard scenario: two files replaced, one new (in a new folder), one removed,
    /// one theme switched off, and the install record created.
    fn scenario(name: &str) -> (PathBuf, PathBuf, StageDir, CareDirs) {
        let base = temp(name);
        let root = base.join("card");
        put(&root, "atmosphere/package3", b"old package3");
        put(&root, "switch/App/App.nro", b"old app");
        put(&root, "switch/App/old.dat", b"old data");
        put(&root, "Nintendo/Contents/registered/x", b"console data");
        put(
            &root,
            &format!("atmosphere/contents/{THEME}/romfs/t.bin"),
            b"theme",
        );
        let spec = Spec {
            puts: vec![
                ("atmosphere/package3", b"new package3".as_slice()),
                ("switch/App/App.nro", b"new app"),
                ("switch/New/new.nro", b"brand new"),
                (RECORD_REL, b"{\"version\":1}\n"),
            ],
            removes: vec!["switch/App/old.dat"],
            themes: vec![THEME],
        };
        let (stage, _) = stage_of(&base, &root, &spec, "aaaaaaaaaaaaaaaa");
        let dirs = dirs_in(&base);
        (base, root, stage, dirs)
    }

    fn run_apply(
        root: &Path,
        stage: &StageDir,
        dirs: &CareDirs,
        hooks: &Hooks,
    ) -> Result<ApplyOutcome, ApplyError> {
        let wc = WritableCard::open(&handle(root)).unwrap();
        apply(&wc, stage, dirs, hooks, &mut |_| {})
    }

    #[test]
    fn apply_changes_exactly_what_was_staged_and_undo_puts_back_the_old_bytes() {
        let (base, root, stage, dirs) = scenario("apply-undo");
        let original = snapshot(&root);
        let outcome = run_apply(&root, &stage, &dirs, &Hooks::none()).unwrap();
        assert!(!outcome.resumed);
        assert_eq!(outcome.files_written, 4);
        assert_eq!(outcome.files_removed, 1);
        assert_eq!(outcome.themes_switched_off, 1);
        assert_eq!(
            fs::read(root.join("atmosphere/package3")).unwrap(),
            b"new package3"
        );
        assert_eq!(
            fs::read(root.join("switch/New/new.nro")).unwrap(),
            b"brand new"
        );
        assert!(!root.join("switch/App/old.dat").exists());
        assert!(
            root.join(format!(
                "atmosphere/contents_quarantine/{THEME}/romfs/t.bin"
            ))
            .is_file()
        );
        assert!(!root.join(format!("atmosphere/contents/{THEME}")).exists());
        // Console data and everything not staged are untouched; no journal or temporary file is left on the card.
        assert_eq!(
            fs::read(root.join("Nintendo/Contents/registered/x")).unwrap(),
            b"console data"
        );
        assert!(unfinished_runs(&root).is_empty());
        assert!(!root.join(TMP_DIR).exists() && !root.join(JOURNAL_DIR).exists());
        // The run is on this computer with its saved old files; it verifies.
        let record = RunRecord::load(&dirs, &outcome.run).unwrap();
        assert_eq!(record.state, "applied");
        let ops: Vec<Op> = record.ops.iter().map(|o| o.op.clone()).collect();
        assert_eq!(
            verify_ops(&root, &ops),
            VerifyReport {
                checked: 6,
                ok: 6,
                mismatches: vec![]
            }
        );
        assert_eq!(list_runs(&dirs, "switchtest")[0].run, outcome.run);
        assert!(list_runs(&dirs, "switchtest")[0].can_undo);
        // Undo restores the card exactly (every file, every folder), then cannot be run twice.
        let wc = WritableCard::open(&handle(&root)).unwrap();
        let undone = undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(undone.state, "undone");
        assert_eq!(snapshot(&root), original);
        assert_eq!(
            fs::read(root.join("atmosphere/package3")).unwrap(),
            b"old package3"
        );
        assert_eq!(
            undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}).unwrap_err(),
            refused("already_undone", "That update was already put back.")
        );
        assert!(!list_runs(&dirs, "SWITCHTEST")[0].can_undo);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_card_that_changed_after_the_plan_is_refused_before_any_write_and_undo_refuses_when_it_moved_on()
     {
        let (base, root, stage, dirs) = scenario("changed");
        let original = snapshot(&root);
        // Someone edited a file the update would replace.
        put(&root, "switch/App/App.nro", b"edited after the plan");
        let edited = snapshot(&root);
        match run_apply(&root, &stage, &dirs, &Hooks::none()) {
            Err(ApplyError::CardChanged { paths }) => {
                assert_eq!(paths, vec!["switch/App/App.nro".to_string()])
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(snapshot(&root), edited, "nothing was written");
        // A file that was not there is now there.
        put(&root, "switch/App/App.nro", b"old app");
        put(&root, "switch/New/new.nro", b"someone put this here");
        assert!(matches!(
            run_apply(&root, &stage, &dirs, &Hooks::none()),
            Err(ApplyError::CardChanged { .. })
        ));
        fs::remove_file(root.join("switch/New/new.nro")).unwrap();
        fs::remove_dir(root.join("switch/New")).unwrap();
        assert_eq!(snapshot(&root), original);
        let outcome = run_apply(&root, &stage, &dirs, &Hooks::none()).unwrap();
        // After the update a file is changed again: the undo refuses, names it and changes nothing.
        put(
            &root,
            "switch/App/App.nro",
            b"changed by the console or a person",
        );
        let after = snapshot(&root);
        let wc = WritableCard::open(&handle(&root)).unwrap();
        match undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}) {
            Err(ApplyError::CardChanged { paths }) => {
                assert_eq!(paths, vec!["switch/App/App.nro".to_string()])
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(snapshot(&root), after);
        let _ = fs::remove_dir_all(base);
    }

    /// Stops the run at the `k`-th boundary, as a kill would.
    fn stop_at(k: usize) -> impl Fn(Boundary) -> bool {
        let counter = std::rc::Rc::new(Cell::new(0usize));
        move |_boundary: Boundary| {
            let n = counter.get();
            counter.set(n + 1);
            n == k
        }
    }

    #[test]
    fn a_run_stopped_at_any_boundary_resumes_to_the_same_card_or_rolls_back_to_the_original() {
        // The uninterrupted result, and how many boundaries a run has.
        let (base, root, stage, dirs) = scenario("crash-reference");
        let count = Cell::new(0usize);
        let counting = |_b: Boundary| {
            count.set(count.get() + 1);
            false
        };
        run_apply(
            &root,
            &stage,
            &dirs,
            &Hooks {
                stop_at: Some(&counting),
            },
        )
        .unwrap();
        let finished = snapshot(&root);
        let boundaries = count.get();
        assert!(boundaries >= 18, "{boundaries}");
        let _ = fs::remove_dir_all(base);
        for k in 0..boundaries {
            // Stopped at boundary k, then run again: the update completes and the card is the same as an uninterrupted one.
            let (base, root, stage, dirs) = scenario(&format!("crash-resume-{k}"));
            let stop = stop_at(k);
            let result = run_apply(
                &root,
                &stage,
                &dirs,
                &Hooks {
                    stop_at: Some(&stop),
                },
            );
            assert!(
                matches!(result, Err(ApplyError::Interrupted { .. })),
                "boundary {k}: {result:?}"
            );
            assert_eq!(
                unfinished_runs(&root).len(),
                1,
                "boundary {k}: the journal names the stopped run"
            );
            let resumed = run_apply(&root, &stage, &dirs, &Hooks::none())
                .unwrap_or_else(|e| panic!("boundary {k}: {e:?}"));
            assert!(resumed.resumed, "boundary {k}");
            assert_eq!(
                snapshot(&root),
                finished,
                "boundary {k}: resumed result differs"
            );
            assert!(unfinished_runs(&root).is_empty());
            assert_eq!(
                RunRecord::load(&dirs, &resumed.run).unwrap().state,
                "applied"
            );
            // And the resumed run can still be undone exactly.
            let original_card = scenario(&format!("crash-original-{k}"));
            let wc = WritableCard::open(&handle(&root)).unwrap();
            undo_run(&wc, &dirs, &resumed.run, &Hooks::none(), &mut |_| {})
                .unwrap_or_else(|e| panic!("boundary {k}: undo {e:?}"));
            assert_eq!(
                snapshot(&root),
                snapshot(&original_card.1),
                "boundary {k}: undo after resume is not exact"
            );
            let _ = fs::remove_dir_all(original_card.0);
            let _ = fs::remove_dir_all(base);

            // Stopped at boundary k, then put back: the card is exactly the original.
            let (base, root, stage, dirs) = scenario(&format!("crash-rollback-{k}"));
            let original = snapshot(&root);
            let stop = stop_at(k);
            let result = run_apply(
                &root,
                &stage,
                &dirs,
                &Hooks {
                    stop_at: Some(&stop),
                },
            );
            assert!(
                matches!(result, Err(ApplyError::Interrupted { .. })),
                "boundary {k}"
            );
            let run = unfinished_runs(&root)[0].run.clone();
            let wc = WritableCard::open(&handle(&root)).unwrap();
            let undone = undo_run(&wc, &dirs, &run, &Hooks::none(), &mut |_| {})
                .unwrap_or_else(|e| panic!("boundary {k}: rollback {e:?}"));
            assert_eq!(undone.state, "rolled_back");
            assert_eq!(
                snapshot(&root),
                original,
                "boundary {k}: rollback is not exact"
            );
            assert!(unfinished_runs(&root).is_empty());
            let _ = fs::remove_dir_all(base);
        }
    }

    #[test]
    fn a_stop_while_undoing_is_finished_by_a_second_undo_to_the_exact_original() {
        let (base, root, stage, dirs) = scenario("undo-crash");
        let original = snapshot(&root);
        let outcome = run_apply(&root, &stage, &dirs, &Hooks::none()).unwrap();
        let wc = WritableCard::open(&handle(&root)).unwrap();
        let stop = stop_at(2);
        let result = undo_run(
            &wc,
            &dirs,
            &outcome.run,
            &Hooks {
                stop_at: Some(&stop),
            },
            &mut |_| {},
        );
        assert!(
            matches!(result, Err(ApplyError::Interrupted { .. })),
            "{result:?}"
        );
        // Half put back: the record says so, and a second undo finishes the job exactly.
        assert!(snapshot(&root) != original);
        assert_eq!(
            RunRecord::load(&dirs, &outcome.run).unwrap().state,
            "undoing"
        );
        assert!(list_runs(&dirs, "SWITCHTEST")[0].can_undo);
        let wc = WritableCard::open(&handle(&root)).unwrap();
        let finished = undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(finished.state, "rolled_back");
        assert_eq!(snapshot(&root), original);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_handled_error_stops_at_the_first_failure_and_puts_the_card_back_at_once() {
        let (base, root, stage, dirs) = scenario("handled");
        let original = snapshot(&root);
        // Damage one staged file without changing its size: the checksum catches it while the files go in.
        let victim = stage.file_path("switch/New/new.nro").unwrap();
        fs::write(&victim, b"brand NEW").unwrap();
        match run_apply(&root, &stage, &dirs, &Hooks::none()) {
            Err(ApplyError::Failed {
                run,
                rolled_back,
                message,
            }) => {
                assert!(rolled_back, "{message}");
                assert!(message.contains("checksum"), "{message}");
                assert_eq!(RunRecord::load(&dirs, &run).unwrap().state, "rolled_back");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(snapshot(&root), original, "the card is as it was");
        assert!(unfinished_runs(&root).is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_card_that_may_not_be_written_is_refused_by_the_gate_for_every_reason() {
        let _lock = crate::core::guard::lock_on_for_test();
        let base = temp("gate");
        let root = base.join("card");
        fs::create_dir_all(&root).unwrap();
        let main = CardHandle {
            is_main: true,
            ..handle(&root)
        };
        assert_eq!(WritableCard::open(&main).unwrap_err().code, "main_card");
        for kind in ["needs_format", "data_card", "rcm_loader", "not_mounted"] {
            let other = CardHandle {
                kind: kind.to_string(),
                ..handle(&root)
            };
            assert_eq!(
                WritableCard::open(&other).unwrap_err().code,
                "not_a_switch_card",
                "{kind}"
            );
        }
        let gone = CardHandle {
            mount: base.join("nowhere"),
            ..handle(&root)
        };
        assert_eq!(WritableCard::open(&gone).unwrap_err().code, "not_mounted");
        assert!(WritableCard::open(&handle(&root)).is_ok());
        // A blank card (nothing on it but the operating system's own folders) is set up like a Switch card is made current.
        let blank = CardHandle {
            kind: "blank".to_string(),
            ..handle(&root)
        };
        assert!(WritableCard::open(&blank).is_ok());
        // The main card stays refused whatever its kind says.
        let blank_main = CardHandle {
            is_main: true,
            kind: "blank".to_string(),
            ..handle(&root)
        };
        assert_eq!(
            WritableCard::open(&blank_main).unwrap_err().code,
            "main_card"
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_stage_for_another_card_or_with_too_little_space_is_refused_and_nothing_is_written() {
        let (base, root, stage, dirs) = scenario("identity");
        let original = snapshot(&root);
        let other = CardHandle {
            identity: CardIdentity {
                label: "ANOTHER".into(),
                ..identity()
            },
            ..handle(&root)
        };
        let wc = WritableCard::open(&other).unwrap();
        assert!(matches!(
            apply(&wc, &stage, &dirs, &Hooks::none(), &mut |_| {}),
            Err(ApplyError::Refused {
                code: "different_card",
                ..
            })
        ));
        let small = CardHandle {
            free_bytes: Some(10),
            ..handle(&root)
        };
        let wc = WritableCard::open(&small).unwrap();
        assert!(matches!(
            apply(&wc, &stage, &dirs, &Hooks::none(), &mut |_| {}),
            Err(ApplyError::Refused {
                code: "no_space",
                ..
            })
        ));
        assert_eq!(snapshot(&root), original);
        assert!(!dirs.backup_root.exists(), "nothing was saved either");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_stopped_run_of_another_plan_blocks_a_new_apply_until_it_is_finished_or_put_back() {
        let (base, root, stage, dirs) = scenario("blocked");
        let stop = stop_at(3);
        assert!(matches!(
            run_apply(
                &root,
                &stage,
                &dirs,
                &Hooks {
                    stop_at: Some(&stop)
                }
            ),
            Err(ApplyError::Interrupted { .. })
        ));
        let spec = Spec {
            puts: vec![("switch/Other/other.nro", b"other".as_slice())],
            removes: vec![],
            themes: vec![],
        };
        let (other_stage, _) = stage_of(&base, &root, &spec, "bbbbbbbbbbbbbbbb");
        match run_apply(&root, &other_stage, &dirs, &Hooks::none()) {
            Err(ApplyError::Refused { code, message }) => {
                assert_eq!(code, "unfinished_run");
                assert!(message.contains("aaaaaaaaaaaaaaaa"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        assert!(!root.join("switch/Other").exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_read_only_file_is_replaced_and_marked_read_only_again_by_the_undo() {
        let base = temp("readonly");
        let root = base.join("card");
        put(&root, "switch/App/App.nro", b"old");
        let path = root.join("switch/App/App.nro");
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let spec = Spec {
            puts: vec![("switch/App/App.nro", b"new".as_slice())],
            removes: vec![],
            themes: vec![],
        };
        let (stage, _) = stage_of(&base, &root, &spec, "cccccccccccccccc");
        let dirs = dirs_in(&base);
        let outcome = run_apply(&root, &stage, &dirs, &Hooks::none()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let wc = WritableCard::open(&handle(&root)).unwrap();
        undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert!(
            fs::metadata(&path).unwrap().permissions().readonly(),
            "the read-only mark came back"
        );
        make_writable(&path);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_manifest_path_that_leaves_the_card_or_names_console_data_writes_nothing() {
        for (n, bad) in [
            "../outside.txt",
            "/etc/outside.txt",
            "switch/../../outside.txt",
            "Nintendo/Contents/x",
            "C:/outside.txt",
        ]
        .iter()
        .enumerate()
        {
            let base = temp(&format!("traversal-{n}"));
            let root = base.join("card");
            put(&root, "switch/keep.nro", b"keep");
            let stage = StageDir::new(dirs_in(&base).stage_dir("dddddddddddddddd"));
            fs::create_dir_all(stage.files_root()).unwrap();
            fs::write(stage.files_root().join("x"), b"evil").unwrap();
            let manifest = StageManifest {
                version: 1,
                plan_hash: "dddddddddddddddd".into(),
                card: identity(),
                created_at: String::new(),
                ops: vec![Op::Put {
                    path: bad.to_string(),
                    item: "app".into(),
                    stage_file: "x".into(),
                    new: Blob {
                        sha256: sha256_bytes(b"evil"),
                        size: 4,
                    },
                    old: None,
                    mode: "U".into(),
                }],
                bytes_new: 0,
                bytes_needed: 0,
                notes: vec![],
                steps: vec![],
                stage_hash: String::new(),
            }
            .seal();
            fs::write(
                stage.manifest_path(),
                serde_json::to_string(&manifest).unwrap(),
            )
            .unwrap();
            let before = snapshot(&root);
            let result = run_apply(&root, &stage, &dirs_in(&base), &Hooks::none());
            assert!(result.is_err(), "{bad}: {result:?}");
            assert_eq!(snapshot(&root), before, "{bad}");
            assert!(!base.join("outside.txt").exists(), "{bad}");
            let _ = fs::remove_dir_all(base);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_on_the_card_never_lets_a_write_out_of_the_card_folder() {
        let base = temp("symlink");
        let root = base.join("card");
        let elsewhere = base.join("elsewhere");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("switch")).unwrap();
        let spec = Spec {
            puts: vec![("switch/evil.nro", b"evil".as_slice())],
            removes: vec![],
            themes: vec![],
        };
        let stage = StageDir::new(dirs_in(&base).stage_dir("eeeeeeeeeeeeeeee"));
        fs::create_dir_all(stage.files_root().join("switch")).unwrap();
        fs::write(stage.files_root().join("switch/evil.nro"), b"evil").unwrap();
        let ops = vec![Op::Put {
            path: spec.puts[0].0.to_string(),
            item: "app".into(),
            stage_file: "switch/evil.nro".into(),
            new: Blob {
                sha256: sha256_bytes(b"evil"),
                size: 4,
            },
            old: None,
            mode: "U".into(),
        }];
        let manifest = StageManifest {
            version: 1,
            plan_hash: "eeeeeeeeeeeeeeee".into(),
            card: identity(),
            created_at: String::new(),
            ops,
            bytes_new: 0,
            bytes_needed: 0,
            notes: vec![],
            steps: vec![],
            stage_hash: String::new(),
        }
        .seal();
        fs::write(
            stage.manifest_path(),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        assert!(run_apply(&root, &stage, &dirs_in(&base), &Hooks::none()).is_err());
        assert!(!elsewhere.join("evil.nro").exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_staged_update_that_was_tampered_with_is_not_used() {
        let (base, root, stage, dirs) = scenario("tamper");
        let text = fs::read_to_string(stage.manifest_path()).unwrap();
        fs::write(
            stage.manifest_path(),
            text.replace("brand new", "brand NEW"),
        )
        .unwrap();
        let _ = fs::write(stage.file_path("switch/New/new.nro").unwrap(), b"short");
        assert!(matches!(
            run_apply(&root, &stage, &dirs, &Hooks::none()),
            Err(ApplyError::Refused {
                code: "stage_unusable",
                ..
            })
        ));
        let (base2, root2, stage2, dirs2) = scenario("tamper-2");
        let mut manifest: StageManifest =
            serde_json::from_str(&fs::read_to_string(stage2.manifest_path()).unwrap()).unwrap();
        manifest.bytes_new += 1;
        fs::write(
            stage2.manifest_path(),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            run_apply(&root2, &stage2, &dirs2, &Hooks::none()),
            Err(ApplyError::Refused {
                code: "stage_unusable",
                ..
            })
        ));
        let _ = fs::remove_dir_all(base);
        let _ = fs::remove_dir_all(base2);
    }

    #[test]
    fn names_are_resolved_the_way_fat_does_and_long_names_are_found() {
        let base = temp("names");
        let root = base.join("card");
        put(&root, "Switch/App/APP.NRO", b"x");
        assert_eq!(
            resolve_existing(&root, "switch/app/app.nro"),
            Resolved::Path("Switch/App/APP.NRO".to_string())
        );
        assert_eq!(
            resolve_existing(&root, "switch/NEW/file.nro"),
            Resolved::Path("Switch/NEW/file.nro".to_string())
        );
        assert_eq!(
            resolve_existing(&root, "other/x"),
            Resolved::Path("other/x".to_string())
        );
        #[cfg(target_os = "linux")]
        {
            put(&root, "Dup/a", b"1");
            put(&root, "dup/b", b"2");
            assert!(matches!(
                resolve_existing(&root, "DUP/c"),
                Resolved::Ambiguous(_)
            ));
        }
        assert!(name_too_long(&format!("switch/{}", "x".repeat(256))).is_some());
        assert!(name_too_long(&format!("switch/{}", "x".repeat(255))).is_none());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn themes_are_switched_off_by_a_move_that_the_undo_reverses_and_the_folder_is_only_renamed() {
        let (base, root, _stage, dirs) = scenario("themes");
        let spec = Spec {
            puts: vec![],
            removes: vec![],
            themes: vec![THEME],
        };
        let (stage, manifest) = stage_of(&base, &root, &spec, "ffffffffffffffff");
        let theme_file = root.join(format!("atmosphere/contents/{THEME}/romfs/t.bin"));
        let outcome = run_apply(&root, &stage, &dirs, &Hooks::none()).unwrap();
        assert_eq!(outcome.themes_switched_off, 1);
        assert!(!theme_file.exists());
        assert_eq!(
            fs::read(root.join(format!(
                "atmosphere/contents_quarantine/{THEME}/romfs/t.bin"
            )))
            .unwrap(),
            b"theme"
        );
        let wc = WritableCard::open(&handle(&root)).unwrap();
        undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(fs::read(&theme_file).unwrap(), b"theme");
        assert!(!root.join("atmosphere/contents_quarantine").exists());
        assert_eq!(manifest.ops.len(), 1);
        let _ = fs::remove_dir_all(base);
    }

    // ---- removing empty folders (`Op::RemoveDir`) ----

    const HASH_DIR: &str = "emuMMC/RAW1/Nintendo/Contents/registered";

    /// A card with a signature folder and one of the person's own patch folders, two empty hash folders and one that holds a file; the staged
    /// operations remove the signature file, its folder (which holds that file until the run removes it) and the two empty hash folders.
    fn tidy_scenario(name: &str) -> (PathBuf, PathBuf, StageDir, CareDirs, Vec<Op>) {
        let base = temp(name);
        let root = base.join("card");
        // A real card always has its `switch` folder (the writer's journal lives below it and is cleaned up, the folder stays).
        fs::create_dir_all(root.join("switch")).unwrap();
        put(&root, "atmosphere/exefs_patches/es_patches/x.ips", b"x");
        put(
            &root,
            "atmosphere/exefs_patches/bluetooth_patches/keep.ips",
            b"keep",
        );
        put(&root, &format!("{HASH_DIR}/CCCCCCCC/a.nca"), b"game");
        fs::create_dir_all(root.join(format!("{HASH_DIR}/AAAAAAAA"))).unwrap();
        fs::create_dir_all(root.join(format!("{HASH_DIR}/BBBBBBBB"))).unwrap();
        let ops = vec![
            Op::Remove {
                path: "atmosphere/exefs_patches/es_patches/x.ips".to_string(),
                item: "static_patches".to_string(),
                old: file_state(&root, "atmosphere/exefs_patches/es_patches/x.ips")
                    .unwrap()
                    .unwrap(),
                reason: "test".to_string(),
            },
            Op::RemoveDir {
                path: "atmosphere/exefs_patches/es_patches".to_string(),
                item: "static_patches".to_string(),
                reason: "test".to_string(),
                holds: vec!["atmosphere/exefs_patches/es_patches/x.ips".to_string()],
            },
            Op::RemoveDir {
                path: format!("{HASH_DIR}/AAAAAAAA"),
                item: "empty_folders".to_string(),
                reason: "test".to_string(),
                holds: Vec::new(),
            },
            Op::RemoveDir {
                path: format!("{HASH_DIR}/BBBBBBBB"),
                item: "empty_folders".to_string(),
                reason: "test".to_string(),
                holds: Vec::new(),
            },
        ];
        let dirs = dirs_in(&base);
        let stage = StageDir::new(dirs.stage_dir("dddddddddddddddd"));
        fs::create_dir_all(stage.files_root()).unwrap();
        let manifest = StageManifest {
            version: 1,
            plan_hash: "dddddddddddddddd".to_string(),
            card: identity(),
            created_at: "2026-12-23T10:00:00Z".to_string(),
            ops: ops.clone(),
            bytes_new: 0,
            bytes_needed: 0,
            notes: Vec::new(),
            steps: vec![serde_json::json!({"id": "static_patches"})],
            stage_hash: String::new(),
        }
        .seal();
        stage.save_manifest(&manifest).unwrap();
        (base, root, stage, dirs, ops)
    }

    #[test]
    fn empty_folders_are_removed_the_folder_holding_a_removed_file_goes_after_it_and_undo_makes_everything_again()
     {
        let (base, root, stage, dirs, ops) = tidy_scenario("dirs-apply-undo");
        let original = snapshot(&root);
        let outcome = run_apply(&root, &stage, &dirs, &Hooks::none()).unwrap();
        assert_eq!(
            (
                outcome.files_written,
                outcome.files_removed,
                outcome.folders_removed
            ),
            (0, 1, 3)
        );
        assert!(!root.join("atmosphere/exefs_patches/es_patches").exists());
        assert!(!root.join(format!("{HASH_DIR}/AAAAAAAA")).exists());
        assert!(!root.join(format!("{HASH_DIR}/BBBBBBBB")).exists());
        // What is not on the list stays: the person's own patches, the parent that is not empty, the folder that holds a game file.
        assert!(
            root.join("atmosphere/exefs_patches/bluetooth_patches/keep.ips")
                .is_file()
        );
        assert!(root.join(format!("{HASH_DIR}/CCCCCCCC/a.nca")).is_file());
        assert_eq!(
            verify_ops(&root, &ops),
            VerifyReport {
                checked: 4,
                ok: 4,
                mismatches: vec![]
            }
        );
        assert_eq!(RunRecord::load(&dirs, &outcome.run).unwrap().version, 2);
        let wc = WritableCard::open(&handle(&root)).unwrap();
        let undone = undo_run(&wc, &dirs, &outcome.run, &Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!((undone.files_restored, undone.folders_restored), (1, 3));
        assert_eq!(
            snapshot(&root),
            original,
            "undo makes the folders and the file again, exactly"
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_folder_that_gained_content_after_the_plan_refuses_the_whole_apply_before_any_write() {
        let (base, root, stage, dirs, _ops) = tidy_scenario("dirs-gained");
        // The console put a file into a folder the plan found empty.
        put(&root, &format!("{HASH_DIR}/AAAAAAAA/new.nca"), b"fresh");
        let after = snapshot(&root);
        match run_apply(&root, &stage, &dirs, &Hooks::none()) {
            Err(ApplyError::CardChanged { paths }) => {
                assert_eq!(paths, vec![format!("{HASH_DIR}/AAAAAAAA/")])
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            snapshot(&root),
            after,
            "nothing was written, nothing was removed"
        );
        fs::remove_file(root.join(format!("{HASH_DIR}/AAAAAAAA/new.nca"))).unwrap();
        // The signature folder gained a file of the person's own: refused too.
        put(
            &root,
            "atmosphere/exefs_patches/es_patches/mine.ips",
            b"mine",
        );
        let after = snapshot(&root);
        assert!(matches!(
            run_apply(&root, &stage, &dirs, &Hooks::none()),
            Err(ApplyError::CardChanged { .. })
        ));
        assert_eq!(snapshot(&root), after);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_run_that_removes_folders_stopped_at_any_boundary_resumes_or_undoes_exactly() {
        let (base, root, stage, dirs, _ops) = tidy_scenario("dirs-reference");
        let count = Cell::new(0usize);
        let counting = |_b: Boundary| {
            count.set(count.get() + 1);
            false
        };
        run_apply(
            &root,
            &stage,
            &dirs,
            &Hooks {
                stop_at: Some(&counting),
            },
        )
        .unwrap();
        let finished = snapshot(&root);
        let boundaries = count.get();
        let _ = fs::remove_dir_all(base);
        for k in 0..boundaries {
            let (base, root, stage, dirs, _ops) = tidy_scenario(&format!("dirs-crash-{k}"));
            let original = snapshot(&root);
            let stop = stop_at(k);
            let result = run_apply(
                &root,
                &stage,
                &dirs,
                &Hooks {
                    stop_at: Some(&stop),
                },
            );
            assert!(
                matches!(result, Err(ApplyError::Interrupted { .. })),
                "boundary {k}: {result:?}"
            );
            // An undo of the stopped run puts the card back exactly (the folders made again, the file restored) ...
            let wc = WritableCard::open(&handle(&root)).unwrap();
            undo_run(
                &wc,
                &dirs,
                &RunRecordIds::first(&dirs),
                &Hooks::none(),
                &mut |_| {},
            )
            .unwrap_or_else(|e| panic!("boundary {k}: undo {e:?}"));
            assert_eq!(
                snapshot(&root),
                original,
                "boundary {k}: undo of a stopped run is not exact"
            );
            // ... and the stopped run, finished instead, gives the uninterrupted result.
            let (base2, root2, stage2, dirs2, _) = tidy_scenario(&format!("dirs-crash-b-{k}"));
            let stop = stop_at(k);
            let _ = run_apply(
                &root2,
                &stage2,
                &dirs2,
                &Hooks {
                    stop_at: Some(&stop),
                },
            );
            let resumed = run_apply(&root2, &stage2, &dirs2, &Hooks::none())
                .unwrap_or_else(|e| panic!("boundary {k}: {e:?}"));
            assert!(resumed.resumed);
            assert_eq!(
                snapshot(&root2),
                finished,
                "boundary {k}: resumed result differs"
            );
            let _ = fs::remove_dir_all(base2);
            let _ = fs::remove_dir_all(base);
        }
    }

    /// The id of the one saved run of a test.
    struct RunRecordIds;
    impl RunRecordIds {
        fn first(dirs: &CareDirs) -> String {
            fs::read_dir(&dirs.backup_root)
                .unwrap()
                .filter_map(Result::ok)
                .next()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .to_string()
        }
    }

    #[test]
    fn only_the_listed_empty_folders_can_be_removed_never_the_root_a_system_folder_or_the_registered_folder_itself()
     {
        for ok in [
            "atmosphere/exefs_patches/es_patches",
            "atmosphere/exefs_patches",
            "atmosphere/kip_patches/fs_patches/sub",
            "emuMMC/RAW1/Nintendo/Contents/registered/0000001A",
            "emuMMC/SD00/Nintendo_abcd/Contents/registered/ABCDEF01",
        ] {
            assert!(dir_removal_allowed(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            ".",
            "atmosphere",
            "switch",
            "bootloader",
            "switch/switch-sd-mgr/journal",
            "atmosphere/contents/420000000000000B",
            "atmosphere/contents_quarantine",
            "Nintendo/Contents/registered/AAAAAAAA",
            "emuMMC",
            "emuMMC/RAW1",
            "emuMMC/RAW1/Nintendo/Contents/registered",
            "emuMMC/RAW1/Nintendo/Contents/registered/AAAAAAAA/sub",
            "emuMMC/RAW1/Nintendo/Contents/registered/ZZZZZZZZ",
            "emuMMC/RAW1/Nintendo/Contents/placehld/AAAAAAAA",
            "atmosphere/exefs_patches/../contents",
            "/atmosphere/exefs_patches",
        ] {
            assert!(dir_removal_allowed(bad).is_err(), "{bad:?}");
        }
        // A staged manifest that names a folder outside the list is refused when it is read, before anything is applied.
        let (base, root, stage, dirs, _ops) = tidy_scenario("dirs-bad-stage");
        let mut manifest = stage.load().unwrap();
        manifest.ops.push(Op::RemoveDir {
            path: "switch".to_string(),
            item: "x".to_string(),
            reason: "x".to_string(),
            holds: Vec::new(),
        });
        stage.save_manifest(&manifest.seal()).unwrap();
        let before = snapshot(&root);
        assert!(matches!(
            run_apply(&root, &stage, &dirs, &Hooks::none()),
            Err(ApplyError::Refused {
                code: "stage_unusable",
                ..
            })
        ));
        assert_eq!(snapshot(&root), before);
        let _ = fs::remove_dir_all(base);
    }
}
