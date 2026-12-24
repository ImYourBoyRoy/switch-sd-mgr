// ./src-tauri/src/core/cardhealth.rs
//! Read-only card health check, space map and "what can I free" advisor.
//! Operational Notes: reads the emuMMC's console storage (the USER partition, through the BIS-encrypted
//! FAT) and, when the card root is given, the memory card's Nintendo folder, then cross-checks them with
//! the records the console keeps (core/titles.rs): content nothing uses (leftovers), games whose files
//! are missing, files whose bytes do not match their id, empty folders, copies on both storages, folders
//! without the archive bit, tickets without a game, version-list disagreements and free space.
//! Every finding is written the "kid friendly, mother approved" way (docs/PRODUCT_DESIGN.md): what
//! happened in one plain sentence, what is still safe, and what to do next; the technical text sits
//! under `details`. Nothing here writes. The only fixes offered are SAFE ones (set archive bits, remove
//! empty hash folders) and they are built as a plan, never applied by themselves.
use super::installer::Image;
use super::nand::{self, Keys};
use super::preflight::{SystemProbe, VolumeProbe};
use super::sdinstall::{self, SdTarget};
use super::sdstorage as sdst;
use super::titles::{self, Inventory, RawTitleData, Record};
use anyhow::{Context, Result, anyhow};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, Write};
use std::path::Path;

// ---------------------------------------------------------------------------------------------
// Results

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Everything about this check is fine.
    Good,
    /// Worth knowing, nothing to do.
    Info,
    /// Space or tidiness advice.
    Advice,
    /// Something may not work as expected.
    Warning,
    /// A game or the card will misbehave until this is fixed.
    Problem,
}

/// A check that could not run, in the three plain parts. Never a problem: nothing is wrong, the app just does not know.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Unchecked {
    /// Stable code for the GUI, CLI and MCP (for example `card_pairing`).
    pub code: &'static str,
    /// A short heading a child can read ("Whether the card belongs to this emuMMC").
    pub title: String,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

impl Unchecked {
    pub fn new(
        code: &'static str,
        title: impl Into<String>,
        what_happened: impl Into<String>,
        what_to_do: impl Into<String>,
    ) -> Self {
        Self {
            code,
            title: title.into(),
            what_happened: what_happened.into(),
            still_safe: "Nothing was changed, and nothing is known to be wrong.".into(),
            what_to_do: what_to_do.into(),
        }
    }

    /// The one-line text older callers show (the command line, the older JSON field `not_checked`).
    pub fn line(&self) -> String {
        format!("{} {}", self.what_happened, self.what_to_do)
    }
}

/// The one word and headline for a set of findings: the worst finding decides; a check that could not run never makes it worse.
pub fn overall_for(findings: &[Finding], unchecked: &[Unchecked]) -> (&'static str, String) {
    let worst = findings
        .iter()
        .map(|f| f.severity)
        .max()
        .unwrap_or(Severity::Good);
    match worst {
        Severity::Problem => (
            "problem",
            "Something needs fixing. Your games are safe as they are.".to_string(),
        ),
        Severity::Warning => (
            "needs_attention",
            "Mostly fine. A few things deserve a look.".to_string(),
        ),
        _ if !unchecked.is_empty() => (
            "good",
            "Everything the app could check is fine.".to_string(),
        ),
        _ => ("good", "Your card looks healthy.".to_string()),
    }
}

/// The card's own care checks (signature patches, themes, firmware limits, start-up files) as health findings, so Card health says everything that
/// My SD says about the card and the two never disagree. Only what needs a look: out-of-date and missing things are My SD's updates, not health.
pub fn care_findings(
    issues: &[super::care::Issue],
    sigpatches: Option<&super::cardfacts::Sigpatches>,
) -> Vec<Finding> {
    issues
        .iter()
        .filter(|i| i.category == "attention" || i.severity == "problem" || i.severity == "warning")
        .map(|i| {
            // The old signature patches next to sys-patch can be removed by the care plan's `static_patches` tidy-up (only the known signature
            // folders; the person's own patches stay). The count is what that tidy-up removes: the signature folders and `bootloader/patches.ini`.
            let tidy = (i.code == "sigpatches_both")
                .then_some(sigpatches)
                .flatten()
                .filter(|s| s.static_patches && s.sys_patch);
            Finding {
                code: i.code,
                severity: match i.severity {
                    "problem" => Severity::Problem,
                    "warning" => Severity::Warning,
                    "advice" => Severity::Advice,
                    _ => Severity::Info,
                },
                title: care_title(i.item).to_string(),
                what_happened: i.what_happened.clone(),
                still_safe: i.still_safe.clone(),
                what_to_do: i.what_to_do.clone(),
                details: tidy.map_or_else(Vec::new, |s| s.paths.clone()),
                bytes: None,
                safe_fix: false,
                count: None,
                fix_count: tidy.map(|s| s.paths.len()),
                fix_kind: tidy.map(|_| "static_patches"),
                fix_ids: Vec::new(),
            }
        })
        .collect()
}

fn care_title(item: &str) -> &'static str {
    match item {
        "atmosphere" => "Atmosphere",
        "hekate" => "Hekate",
        "system_software" => "Firmware",
        "sigpatches" => "Signature patches",
        "themes" => "Home Menu themes",
        "record" => "The card's install records",
        "card" => "The card",
        _ => "Worth a look",
    }
}

/// Adds findings (and, when the card's own checks could not run, that fact) to a report, and works out the overall word and headline again.
pub fn add_findings(report: &mut HealthReport, extra: Vec<Finding>, not_run: Option<Unchecked>) {
    report.findings.extend(extra);
    if let Some(item) = not_run {
        report.not_checked.push(item.line());
        report.unchecked.push(item);
    }
    let (overall, headline) = overall_for(&report.findings, &report.unchecked);
    report.overall = overall;
    report.headline = headline;
}

impl Finding {
    /// A check that ran and found nothing wrong ("Checks passed" counts these).
    fn passed(
        code: &'static str,
        title: impl Into<String>,
        what_happened: impl Into<String>,
    ) -> Self {
        Self {
            code,
            severity: Severity::Good,
            title: title.into(),
            what_happened: what_happened.into(),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Nothing to do.".into(),
            details: Vec::new(),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// Stable code for the GUI, CLI and MCP (for example `leftover_files`).
    pub code: &'static str,
    pub severity: Severity,
    /// A short heading a child can read.
    pub title: String,
    /// What happened, in one plain sentence.
    pub what_happened: String,
    /// What is still safe ("Your games were not changed.").
    pub still_safe: String,
    /// What to do next, as a button label or a sentence.
    pub what_to_do: String,
    /// Technical text (ids, names), capped; for "Details" and the log.
    pub details: Vec<String>,
    pub bytes: Option<u64>,
    /// A safe, automatic fix exists (see `SafeFixPlan`).
    pub safe_fix: bool,
    /// How many things there are in all, when `details` is only a sample of them (capped at 20); None when `details` is the whole list.
    /// Every screen shows this number, never the length of `details`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// How many of them the safe clean-up removes (`empty_folders` only: the console storage; the memory card's are found and left alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix_count: Option<usize>,
    /// Which fix this finding carries, when the engine can do it: `console_tidy` (the safe clean-up of the console storage), `card_tidy` (the empty
    /// folders on the memory card), `static_patches` (the old signature patches, with sys-patch kept) or `archived_entries` (the console's leftover
    /// entries for archived games, removed through the game removal flow). Left out when there is no fix, so a report without any stays as it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix_kind: Option<&'static str>,
    /// `archived_entries` only: the application ids (16 hex digits) the fix removes, at most `MAX_FIX_IDS`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fix_ids: Vec<String>,
}

/// The most application ids a finding carries in `fix_ids`.
pub const MAX_FIX_IDS: usize = 500;

#[derive(Debug, Clone, Serialize)]
pub struct StorageSpace {
    /// `console storage` or `memory card`.
    pub storage: &'static str,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// Bytes used by installed games' content, as the records say.
    pub games_bytes: u64,
}

/// One application's footprint.
#[derive(Debug, Clone, Serialize)]
pub struct SpaceEntry {
    pub application_id: String,
    /// `console storage`, `memory card` or `both`.
    pub storage: String,
    pub base_bytes: u64,
    pub update_bytes: u64,
    pub extra_content_bytes: u64,
    pub total_bytes: u64,
    pub updates: usize,
    pub extra_content: usize,
    pub launched: bool,
    /// Unix time of the last launch (0 when never or unknown).
    pub last_played: u32,
    pub launch_count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    /// `leftover_files`, `duplicate_content`, `never_played_with_copy`, `never_played`, `large_old`.
    pub kind: &'static str,
    pub title: String,
    pub why: String,
    pub bytes_freed: u64,
    /// `safe` (nothing is lost), `low` (can be added again from your library), `careful`.
    pub risk: &'static str,
    pub application_id: Option<String>,
    /// Titles to remove (the uninstall plan cascades from the base game).
    pub title_ids: Vec<String>,
    pub next_step: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SafeFixPlan {
    /// Content folders (`<hash>/<id>.nca`) that lack the archive bit; the console may not see them.
    pub archive_bits: Vec<String>,
    /// Hash folders under Contents/registered with nothing in them.
    pub empty_hash_folders: Vec<String>,
}

impl SafeFixPlan {
    pub fn is_empty(&self) -> bool {
        self.archive_bits.is_empty() && self.empty_hash_folders.is_empty()
    }
}

/// How to repair a half-moved game.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RepairDirection {
    /// Put everything back on the storage the game came from.
    RollBack,
    /// Finish the move to the storage the move was heading for.
    RollForward,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepairStep {
    pub description: String,
    /// Mirrors something observed in a console lab (finishing a move does; the undo is this tool's
    /// own inverse of those steps).
    pub lab_verified: bool,
}

/// A plan to repair one half-moved game. Built from the card's current state; never applied here.
#[derive(Debug, Clone, Serialize)]
pub struct RepairPlan {
    pub application_id: String,
    pub direction: RepairDirection,
    /// The plain name of this choice, named by the outcome: `keep-on-console`, `finish-move-to-card`,
    /// `keep-on-card` or `finish-move-to-console` (see `HalfMove::choice_name`). Apps and commands take
    /// this name; `direction` is the older technical word for the same thing.
    pub choice: String,
    /// `console storage` or `memory card`: where the game lives once this choice is done.
    pub ends_on: &'static str,
    /// One plain sentence saying what this choice does.
    pub summary: String,
    /// `console storage` or `memory card`: where the game came from and where it was going.
    pub from: &'static str,
    pub to: &'static str,
    pub steps: Vec<RepairStep>,
    /// Nothing is deleted that is not an exact duplicate of something that stays.
    pub safe: bool,
    pub bytes_involved: u64,
    pub notes: Vec<String>,
}

/// One half-moved application: the evidence and the two ways out.
#[derive(Debug, Clone, Serialize)]
pub struct HalfMove {
    pub application_id: String,
    pub evidence: Vec<String>,
    pub from: &'static str,
    pub to: &'static str,
}

/// `console` or `card`, the word used in the choice names.
fn short_storage(name: &str) -> &'static str {
    if name == "memory card" {
        "card"
    } else {
        "console"
    }
}

/// Both words are also used in plain sentences ("the console storage", "the memory card").
fn other_storage(name: &str) -> &'static str {
    if name == "memory card" {
        "console storage"
    } else {
        "memory card"
    }
}

/// Every name `parse_repair_choice` accepts that is not a technical alias (all four are documented).
pub const REPAIR_CHOICES: [&str; 4] = [
    "keep-on-console",
    "finish-move-to-card",
    "keep-on-card",
    "finish-move-to-console",
];

impl HalfMove {
    /// Where the game lives once `direction` is done.
    pub fn ends_on(&self, direction: RepairDirection) -> &'static str {
        match direction {
            RepairDirection::RollForward => self.to,
            RepairDirection::RollBack => self.from,
        }
    }

    /// The plain name of a way out, named by the outcome. The records are the best guess of where the
    /// game is meant to be (`to`), so leaving it there is `keep-on-X` and the other way is
    /// `finish-move-to-Y`: for a game recorded on the console with copies on the card the two choices are
    /// `keep-on-console` and `finish-move-to-card`; for the opposite state `keep-on-card` and
    /// `finish-move-to-console`.
    pub fn choice_name(&self, direction: RepairDirection) -> String {
        let place = short_storage(self.ends_on(direction));
        match direction {
            RepairDirection::RollForward => format!("keep-on-{place}"),
            RepairDirection::RollBack => format!("finish-move-to-{place}"),
        }
    }

    /// What a choice does, in one plain sentence.
    pub fn choice_summary(&self, direction: RepairDirection) -> String {
        let end = self.ends_on(direction);
        let other = other_storage(end);
        match direction {
            RepairDirection::RollForward => format!(
                "Keep the game on the {end}: anything missing there is copied over, then the leftover copy on the {other} is deleted once the {end}'s copy is checked."
            ),
            RepairDirection::RollBack => format!(
                "Finish moving the game to the {end}: anything missing there is copied over, the game is pointed at the {end}, then the copy on the {other} is deleted once the {end}'s copy is checked."
            ),
        }
    }
}

/// Reads a choice the person made. Accepts the plain names for THIS game (see `HalfMove::choice_name`)
/// and, for compatibility, the older `forward` (= the first choice, `keep-on-...`) and `back` (= the
/// second, `finish-move-to-...`). A plain name that is right for the opposite state is refused with the
/// two names that fit this game.
pub fn parse_repair_choice(half: &HalfMove, text: &str) -> Result<RepairDirection, String> {
    let wanted = text.trim().to_ascii_lowercase();
    let forward = half.choice_name(RepairDirection::RollForward);
    let back = half.choice_name(RepairDirection::RollBack);
    if wanted == forward || wanted == "forward" {
        return Ok(RepairDirection::RollForward);
    }
    if wanted == back || wanted == "back" {
        return Ok(RepairDirection::RollBack);
    }
    let fits = format!("The choices for this game are {forward} and {back}.");
    if REPAIR_CHOICES.contains(&wanted.as_str()) {
        Err(format!(
            "\"{text}\" does not fit this game: it is recorded on the {}. {fits}",
            half.to
        ))
    } else {
        Err(format!("\"{text}\" is not one of the choices. {fits}"))
    }
}

/// What the check found to tidy and what the safe clean-up would change, counted once for every screen.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct TidyCounts {
    /// Empty folders found, on every storage that was read.
    pub empty_folders_found: usize,
    /// ... of which the safe clean-up removes (the console storage only; the memory card's are found and left alone).
    pub empty_folders_removable: usize,
    /// ... of which the memory card's own tidy-up removes: the empty hash folders of an emuMMC-paired card whose games this app may change (0 for
    /// every other card; their folders belong to the console's own storage).
    pub empty_folders_removable_on_card: usize,
    /// Folders that miss the archive marker the console looks for; the safe clean-up sets it.
    pub archive_markers: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthReport {
    /// `good`, `needs_attention` or `problem`: the one word for the top of the screen.
    pub overall: &'static str,
    pub headline: String,
    pub findings: Vec<Finding>,
    pub storage: Vec<StorageSpace>,
    pub space_map: Vec<SpaceEntry>,
    pub suggestions: Vec<Suggestion>,
    pub safe_fixes: SafeFixPlan,
    /// The one set of tidy-up numbers every screen shows (Make room, Card health, the clean-up plan).
    pub tidy: TidyCounts,
    /// Games stuck half way through a move between storages, with plans to finish or undo the move
    /// (plans only: nothing here is applied automatically).
    pub repairs: Vec<RepairPlan>,
    /// What could not be checked (no SD root given, keys missing...), one line each, in plain words (the older field; `unchecked` has the three parts).
    pub not_checked: Vec<String>,
    /// The checks that could not run, each in three plain parts. Listed apart from the findings: a check that could not run is never a problem.
    pub unchecked: Vec<Unchecked>,
    /// Where the card's games live and what the app may do with them (so Make room and the other screens read one truth); None for an image file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub games: Option<super::cardgames::GamesFacts>,
}

// ---------------------------------------------------------------------------------------------
// What the scan reads

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    Console,
    Card,
}

/// One content file found on a storage.
#[derive(Debug, Clone)]
pub struct ContentFile {
    /// Lower-case content id (the file's name without `.nca`).
    pub id: String,
    /// The `%08X` folder it is in.
    pub folder: String,
    /// Size of the NCA (for the card: the plain size from the NAX0 header).
    pub bytes: u64,
    /// FAT archive attribute of the `.nca` folder (None when it cannot be read here).
    pub archive_bit: Option<bool>,
    /// The file could be opened and its header read.
    pub readable: bool,
}

/// Everything found below `Contents/registered` of one storage.
#[derive(Debug, Clone, Default)]
pub struct ContentScan {
    pub files: Vec<ContentFile>,
    pub empty_folders: Vec<String>,
    /// Placeholder FILES left below `Contents/placehld` (unfinished installs). Empty directories
    /// there are not counted: the console leaves them behind after a finished move or install.
    pub placeholders: usize,
}

/// Plays and launches of an application, from the header of its ns record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayStats {
    pub launched: bool,
    pub last_played: u32,
    pub launch_count: u64,
}

/// Reads the play statistics out of the ns record headers (zero until a game has been started).
pub fn play_stats(raw: &RawTitleData) -> BTreeMap<u64, PlayStats> {
    raw.ns_records
        .iter()
        .filter_map(|(name, value)| {
            let app = titles::app_id_from_kvs_name(name)?;
            let header = value.get(..titles::NS_RECORD_HEADER)?;
            let launched = header[0x10..0x48].iter().any(|b| *b != 0);
            let le32 = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
            let le64 = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap());
            Some((
                app,
                PlayStats {
                    launched,
                    last_played: le32(0x30),
                    launch_count: le64(0x38),
                },
            ))
        })
        .collect()
}

/// Application and title ids that a library index (any JSON written by `library-scan`) offers.
/// Tolerant by design: it collects every string under a key named `title_id` or `application_id`.
pub fn library_titles(index: &serde_json::Value) -> BTreeSet<u64> {
    fn walk(value: &serde_json::Value, out: &mut BTreeSet<u64>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, v) in map {
                    if matches!(key.as_str(), "title_id" | "application_id")
                        && let Some(id) = v
                            .as_str()
                            .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
                    {
                        out.insert(id);
                    }
                    walk(v, out);
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(index, &mut out);
    out
}

/// Everything the analysis needs, gathered by the (read-only) scanners or built by hand in tests.
#[derive(Default)]
pub struct HealthInputs {
    pub inventory: Inventory,
    pub console_scan: Option<ContentScan>,
    pub card_scan: Option<ContentScan>,
    pub play: BTreeMap<u64, PlayStats>,
    pub console_free: Option<(u64, u64)>,
    pub card_free: Option<(u64, u64)>,
    /// Content files whose bytes were hashed and did NOT match their id.
    pub corrupt: Vec<String>,
    /// How many files were hashed (0 when verification was not requested).
    pub verified: usize,
    /// The card's `Contents/private` token matched the emuMMC's (None when not checked).
    pub card_token_ok: Option<bool>,
    pub library: Option<BTreeSet<u64>>,
    /// Menu index flags per application (`/index` of the ns save), when it was read.
    pub index_flags: BTreeMap<u64, u64>,
    pub not_checked: Vec<String>,
    /// Checks that could not run, with their three parts.
    pub unchecked: Vec<Unchecked>,
}

// ---------------------------------------------------------------------------------------------
// Reading the storages (read-only)

fn hex_id(name: &str) -> Option<String> {
    let stem = name
        .strip_suffix(".nca")
        .or_else(|| name.strip_suffix(".NCA"))?;
    (stem.len() == 32 && stem.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| stem.to_ascii_lowercase())
}

/// Counts the regular files below a `placehld` directory (a few levels deep: hash folder, `<id>.nca`
/// folder, part file). Directories, even non-empty ones, only count through the files inside.
fn count_placeholder_files<T: Read + Write + Seek>(dir: &fatfs::Dir<'_, T>, depth: usize) -> usize {
    dir.iter()
        .flatten()
        .filter(|e| e.file_name() != "." && e.file_name() != "..")
        .map(|e| {
            if !e.is_dir() {
                1
            } else if depth < 4 {
                count_placeholder_files(&e.to_dir(), depth + 1)
            } else {
                0
            }
        })
        .sum()
}

/// Counts the regular files below a directory of the memory card (same rule as the FAT scan).
fn count_files_below(dir: &Path, depth: usize) -> usize {
    std::fs::read_dir(dir)
        .map(|read| {
            read.flatten()
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() && depth < 4 => count_files_below(&e.path(), depth + 1),
                    Ok(t) if t.is_dir() => 0,
                    _ => 1,
                })
                .sum()
        })
        .unwrap_or(0)
}

/// Walks `Contents/registered` of a FAT volume (the console's USER partition, or any FAT image).
pub fn scan_registered<T: Read + Write + Seek>(fs: &fatfs::FileSystem<T>) -> Result<ContentScan> {
    let mut scan = ContentScan::default();
    let contents = match fs.root_dir().open_dir("Contents") {
        Ok(dir) => dir,
        Err(_) => return Ok(scan),
    };
    if let Ok(placeholders) = contents.open_dir("placehld") {
        scan.placeholders = count_placeholder_files(&placeholders, 0);
    }
    let Ok(registered) = contents.open_dir("registered") else {
        return Ok(scan);
    };
    for hash in registered.iter().flatten() {
        let folder_name = hash.file_name();
        if folder_name == "." || folder_name == ".." || !hash.is_dir() {
            continue;
        }
        let folder = hash.to_dir();
        let mut any = false;
        for entry in folder.iter().flatten() {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            any = true;
            let Some(id) = hex_id(&name) else {
                continue;
            };
            let archive = entry.attributes().contains(fatfs::FileAttributes::ARCHIVE);
            let (bytes, readable) = if entry.is_dir() {
                let mut total = 0u64;
                let mut readable = true;
                for part in entry.to_dir().iter() {
                    match part {
                        Ok(p) if p.file_name() != "." && p.file_name() != ".." => total += p.len(),
                        Err(_) => readable = false,
                        _ => {}
                    }
                }
                // A content folder with nothing inside is an empty remnant, not content.
                (total, readable && total > 0)
            } else {
                (entry.len(), true)
            };
            scan.files.push(ContentFile {
                id,
                folder: folder_name.clone(),
                bytes,
                archive_bit: Some(archive),
                readable,
            });
        }
        if !any {
            scan.empty_folders.push(folder_name);
        }
    }
    Ok(scan)
}

/// Hashes up to `limit` smallest content files of a FAT volume against their ids; returns the ids
/// that did NOT match and how many were checked.
pub fn verify_registered<T: Read + Write + Seek>(
    fs: &fatfs::FileSystem<T>,
    scan: &ContentScan,
    limit: usize,
) -> Result<(Vec<String>, usize)> {
    let mut files: Vec<&ContentFile> = scan.files.iter().filter(|f| f.readable).collect();
    files.sort_by_key(|f| f.bytes);
    let mut bad = Vec::new();
    let mut checked = 0;
    for file in files.into_iter().take(limit) {
        let dir = fs
            .root_dir()
            .open_dir(&format!(
                "Contents/registered/{}/{}.nca",
                file.folder, file.id
            ))
            .map_err(|e| anyhow!("open {}: {e:?}", file.id))?;
        let mut parts: Vec<String> = dir
            .iter()
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| n != "." && n != "..")
            .collect();
        parts.sort();
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 1 << 20];
        for part in parts {
            let mut handle = dir
                .open_file(&part)
                .map_err(|e| anyhow!("open {}/{part}: {e:?}", file.id))?;
            loop {
                let n = handle.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buffer[..n]);
            }
        }
        checked += 1;
        let digest = hasher.finalize();
        let got: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        if got != file.id {
            bad.push(file.id.clone());
        }
    }
    Ok((bad, checked))
}

/// The empty hash folders directly below a Nintendo folder's `Contents/registered`: a folder with nothing in it at all. The ONE definition of an
/// empty folder on the memory card: Card health counts with it and the card tidy-up (`caretidy`) removes exactly these. Read-only.
pub fn empty_registered_folders(nintendo: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    if let Ok(read) = std::fs::read_dir(nintendo.join("Contents/registered")) {
        for folder in read.flatten() {
            if !folder.path().is_dir() {
                continue;
            }
            let any = std::fs::read_dir(folder.path())?.flatten().next().is_some();
            if !any {
                found.push(folder.file_name().to_string_lossy().to_string());
            }
        }
    }
    Ok(found)
}

/// Reads the memory card's content list (names, plain sizes from the NAX0 headers), read-only.
pub fn scan_card(nintendo: &Path, sd: &sdst::SdKeys) -> Result<ContentScan> {
    let mut scan = ContentScan {
        empty_folders: empty_registered_folders(nintendo)?,
        ..Default::default()
    };
    for content in sdst::list_registered(nintendo, sd)? {
        scan.files.push(ContentFile {
            id: content.content_id.to_ascii_lowercase(),
            folder: content
                .path
                .trim_start_matches('/')
                .split('/')
                .nth(1)
                .unwrap_or("")
                .to_string(),
            bytes: content.content_size.unwrap_or(content.size_on_disk),
            archive_bit: None,
            readable: content.header_valid,
        });
    }
    scan.placeholders = count_files_below(&nintendo.join("Contents/placehld"), 0);
    Ok(scan)
}

/// Options of a health check.
#[derive(Debug, Clone, Default)]
pub struct HealthOptions {
    /// Hash this many of the smallest content files against their ids (0 = none, usize::MAX = all).
    pub verify: usize,
    /// A library index JSON (from `library-scan`), to tell which games could be added again.
    pub library_index: Option<serde_json::Value>,
}

/// Why the memory card could not be paired with the emuMMC's storage.
enum PairingError {
    /// Both were read and the card's token is another console storage's: a real problem.
    DoesNotBelong,
    /// Something to compare was missing (no Nintendo folder yet, no token, a key): nothing is known to be wrong.
    Unchecked(Unchecked),
}

/// Opens the SD side for the emuMMC. A card that cannot be compared (the emuMMC's own Nintendo folder is not there, it holds no token) is never
/// "the wrong card": only two tokens that were both read and differ are.
fn pair_card(root: &Path, image: &Image) -> std::result::Result<SdTarget, PairingError> {
    let nintendo = sdst::nintendo_dir(root).ok();
    let shown = nintendo
        .as_ref()
        .and_then(|n| n.strip_prefix(root).ok())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "Nintendo".to_string());
    if !nintendo
        .as_ref()
        .is_some_and(|n| n.join("Contents/private").is_file())
    {
        let missing = nintendo.as_ref().is_none_or(|n| !n.is_dir());
        return Err(PairingError::Unchecked(Unchecked::new(
            "card_pairing",
            "The games the emuMMC keeps on the memory card",
            if missing {
                format!(
                    "The emuMMC's own game folder ({shown}) is not on the card, so the games it keeps on the card could not be compared with its list."
                )
            } else {
                format!(
                    "The emuMMC's game folder ({shown}) has no card number file yet, so the games it keeps on the card could not be compared with its list."
                )
            },
            "Nothing to do if you keep your games in the console's own storage. If you use this emuMMC for games, install one so the folder is made.",
        )));
    }
    match SdTarget::for_image(root, image) {
        Ok(target) => Ok(target),
        Err(error) => {
            let text = format!("{error:#}");
            if text.contains("does not belong") {
                Err(PairingError::DoesNotBelong)
            } else {
                Err(PairingError::Unchecked(Unchecked::new(
                    "card_pairing",
                    "Whether the card belongs to this emuMMC",
                    "The memory card could not be matched to this emuMMC's storage, so the games it keeps on the card were not checked.",
                    "Check that the key file on the card belongs to this console, then check again.",
                )))
            }
        }
    }
}

/// Gathers the inputs from an emuMMC image/card and, optionally, its memory card root. Read-only.
pub fn gather(
    image: &Image,
    sd_root: Option<&Path>,
    options: &HealthOptions,
) -> Result<HealthInputs> {
    let keys: &Keys = image.keys;
    let mut inputs = HealthInputs::default();
    let raw = titles::load_from_system(image.open_ro()?, image.base, keys)
        .context("the emuMMC's records could not be read")?;
    inputs.play = play_stats(&raw);
    // The menu index: its flag word per application (a move in progress shows here).
    match nand::extract_system_files(
        image.open_ro()?,
        image.base,
        keys,
        &["/save/8000000000000040".to_string()],
    )
    .and_then(|files| {
        let save = super::savefs::SaveContainer::parse(files.into_iter().next().unwrap().1)?;
        super::titleops::NsIndex::parse(&save.read_file("/index")?)
    }) {
        Ok(index) => {
            inputs.index_flags = index
                .entries
                .iter()
                .map(|(id, flags, _)| (*id, *flags))
                .collect();
        }
        Err(error) => inputs.unchecked.push(Unchecked::new(
            "menu_order",
            "The order of the games on the Home screen",
            format!("The order of the games on the Home screen could not be read ({error})."),
            "Nothing to do; this only matters for finding a game that was moved half way.",
        )),
    }

    // The memory card, when its root is known.
    let mut sd_target: Option<SdTarget> = None;
    match sd_root {
        Some(root) => match pair_card(root, image) {
            Ok(target) => sd_target = Some(target),
            Err(PairingError::DoesNotBelong) => inputs.card_token_ok = Some(false),
            Err(PairingError::Unchecked(note)) => inputs.unchecked.push(note),
        },
        None => inputs.unchecked.push(Unchecked::new(
            "card_not_given",
            "The games stored on the memory card",
            "The memory card was not given, so the games stored on it were not checked.",
            "Plug the card in and check again.",
        )),
    }
    inputs.inventory = match &sd_target {
        Some(target) => sdinstall::inventory_with_sd(image, target)?,
        None => titles::inventory(&raw)?,
    };
    if let Some(target) = &sd_target {
        inputs.card_token_ok = Some(true);
        inputs.card_scan = Some(scan_card(&target.nintendo, target.keys())?);
        if let Some(root) = sd_root {
            let info = SystemProbe.probe(root);
            if let (Some(total), Some(free)) = (info.total_bytes, info.free_bytes) {
                inputs.card_free = Some((total, free));
            }
        }
    }

    // Console storage: the USER partition's FAT.
    let volume = nand::open_partition_rw(image.open_ro()?, image.base, keys, "USER")?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("the console storage is not a readable FAT volume: {e:?}"))?;
    let scan = scan_registered(&fs)?;
    if options.verify > 0 {
        let (bad, checked) = verify_registered(&fs, &scan, options.verify)?;
        inputs.corrupt.extend(bad);
        inputs.verified += checked;
    }
    if let Ok(stats) = fs.stats() {
        let cluster = u64::from(stats.cluster_size());
        inputs.console_free = Some((
            u64::from(stats.total_clusters()) * cluster,
            u64::from(stats.free_clusters()) * cluster,
        ));
    }
    inputs.console_scan = Some(scan);
    if let Some(index) = &options.library_index {
        inputs.library = Some(library_titles(index));
    }
    Ok(inputs)
}

// ---------------------------------------------------------------------------------------------
// Analysis (pure: easy to test, the same for the GUI, CLI and MCP)

fn gib(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / f64::from(1u32 << 30))
    } else {
        format!("{:.0} MB", bytes as f64 / f64::from(1u32 << 20))
    }
}

fn capped(mut list: Vec<String>) -> Vec<String> {
    let extra = list.len().saturating_sub(20);
    list.truncate(20);
    if extra > 0 {
        list.push(format!("... and {extra} more"));
    }
    list
}

/// A recorded content size above this (1 TiB) is impossible for a game file: some tools write odd
/// database entries. It is counted as 0 in sums and mentioned once.
const SANE_CONTENT_BYTES: u64 = 1 << 40;

fn sane(size: u64) -> u64 {
    if size > SANE_CONTENT_BYTES { 0 } else { size }
}

/// Builds the report from gathered inputs.
pub fn analyze(inputs: &HealthInputs) -> HealthReport {
    let inv = &inputs.inventory;
    let mut findings: Vec<Finding> = Vec::new();
    let mut unchecked = inputs.unchecked.clone();
    for line in &inputs.not_checked {
        unchecked.push(Unchecked::new(
            "note",
            "Something else the check could not read",
            line.clone(),
            "Nothing to do.",
        ));
    }

    // Content the records reference, per storage.
    let mut referenced: BTreeMap<Storage, BTreeSet<String>> = BTreeMap::new();
    let mut record_bytes: BTreeMap<Storage, u64> = BTreeMap::new();
    for app in &inv.apps {
        for record in &app.records {
            let storage = if record.storage == "sd card" {
                Storage::Card
            } else {
                Storage::Console
            };
            for content in &record.contents {
                referenced
                    .entry(storage)
                    .or_default()
                    .insert(content.content_id.to_ascii_lowercase());
                *record_bytes.entry(storage).or_default() += sane(content.size);
            }
        }
    }
    let scans: [(Storage, &Option<ContentScan>, &str); 2] = [
        (Storage::Console, &inputs.console_scan, "console storage"),
        (Storage::Card, &inputs.card_scan, "memory card"),
    ];

    // Games stuck half way through a move are reported as such, not as leftovers or duplicates.
    let moves = detect_half_moves(inputs);
    let half_ids: BTreeSet<String> = inv
        .apps
        .iter()
        .filter(|a| moves.iter().any(|m| m.application_id == a.application_id))
        .flat_map(|a| a.records.iter())
        .flat_map(|r| r.contents.iter().map(|c| c.content_id.to_ascii_lowercase()))
        .collect();
    // Game parts recorded on "a memory card" whose files this card does not have: they live on
    // another card (for example a clone of a card that stays in the console).
    let present_on_card = ids_of(inputs.card_scan.as_ref());
    // Archived games (the console keeps an entry but no files) are neither "on another card" nor
    // "missing from the content list": they are reported once, as archived (below).
    let archived_apps: Vec<&crate::core::titles::App> =
        inv.apps.iter().filter(|a| a.is_archived()).collect();
    // A hollow update or add-on of a game that still has content is an archived part: the game runs and
    // the console would download that part again. Also not a problem (a game missing files still is).
    let archived_parts: Vec<String> = inv
        .apps
        .iter()
        .filter(|a| !a.is_archived())
        .flat_map(|a| a.records.iter())
        .filter(|r| r.is_hollow())
        .map(|r| format!("{} ({})", r.title_id, r.kind))
        .collect();
    let elsewhere: BTreeSet<String> = if inputs.card_scan.is_some() {
        inv.apps
            .iter()
            .filter(|a| !a.is_archived())
            .flat_map(|a| a.records.iter())
            .filter(|r| {
                !r.is_hollow()
                    && record_storage(r) == Storage::Card
                    && r.in_content_db == Some(false)
                    && !r.contents.iter().any(|c| {
                        present_on_card.contains(c.content_id.to_ascii_lowercase().as_str())
                    })
            })
            .map(|r| r.title_id.clone())
            .collect()
    } else {
        BTreeSet::new()
    };
    // 1. Leftover files: on a storage, used by no record.
    let mut leftovers: Vec<(Storage, &ContentFile)> = Vec::new();
    for (storage, scan, _) in &scans {
        let Some(scan) = scan else { continue };
        let used = referenced.get(storage);
        for file in &scan.files {
            // Empty folders are not content, and a half-moved game's files belong to its repair.
            if file.readable
                && file.bytes > 0
                && !half_ids.contains(&file.id)
                && !used.is_some_and(|u| u.contains(&file.id))
            {
                leftovers.push((*storage, file));
            }
        }
    }
    // Card records are only comparable when the card's database was read (card scan present).
    if !leftovers.is_empty() {
        let bytes: u64 = leftovers.iter().map(|(_, f)| f.bytes).sum();
        findings.push(Finding {
            code: "leftover_files",
            severity: Severity::Advice,
            title: "Leftover game files".into(),
            what_happened: format!(
                "{} game file(s) use {} but no installed game needs them.",
                leftovers.len(),
                gib(bytes)
            ),
            still_safe: "Your games and saves were not changed.".into(),
            what_to_do: "Review the list and remove the leftovers to free the space.".into(),
            details: capped(
                leftovers
                    .iter()
                    .map(|(s, f)| format!("{:?} {} ({})", s, f.id, gib(f.bytes)))
                    .collect(),
            ),
            bytes: Some(bytes),
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 2. Broken games: a record whose files are missing.
    let mut broken: Vec<String> = Vec::new();
    for app in &inv.apps {
        for record in &app.records {
            if elsewhere.contains(&record.title_id) {
                continue; // lives on another card, not broken here
            }
            let storage = if record.storage == "sd card" {
                Storage::Card
            } else {
                Storage::Console
            };
            let Some(scan) = scans
                .iter()
                .find(|(s, ..)| *s == storage)
                .and_then(|(_, scan, _)| scan.as_ref())
            else {
                continue;
            };
            let present: BTreeSet<&str> = scan.files.iter().map(|f| f.id.as_str()).collect();
            let missing: Vec<&str> = record
                .contents
                .iter()
                .map(|c| c.content_id.as_str())
                .filter(|id| !present.contains(id.to_ascii_lowercase().as_str()))
                .collect();
            if !missing.is_empty() {
                broken.push(format!(
                    "{} ({}) is missing {} of {} file(s)",
                    record.title_id,
                    record.kind,
                    missing.len(),
                    record.contents.len()
                ));
            }
        }
    }
    if !broken.is_empty() {
        findings.push(Finding {
            code: "broken_games",
            severity: Severity::Problem,
            title: "Some games are missing files".into(),
            what_happened: format!(
                "{} game part(s) are listed as installed but their files are not on the card, so they will not start.",
                broken.len()
            ),
            still_safe: "Your save data was not touched.".into(),
            what_to_do: "Add the game again from your library, or remove it to clean up.".into(),
            details: capped(broken),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 3. Records the content database does not list.
    let unlisted: Vec<String> = inv
        .apps
        .iter()
        .filter(|a| !a.is_archived())
        .flat_map(|a| a.records.iter())
        .filter(|r| {
            r.in_content_db == Some(false) && !r.is_hollow() && !elsewhere.contains(&r.title_id)
        })
        .map(|r| format!("{} ({})", r.title_id, r.kind))
        .collect();
    if !archived_apps.is_empty() {
        findings.push(Finding {
            code: "archived_games",
            severity: Severity::Info,
            title: "Archived games".into(),
            what_happened: format!(
                "{} game(s) are archived: the console remembers them (they show on the Home screen with a download icon) but their files are gone.",
                archived_apps.len()
            ),
            still_safe: "Nothing is wrong and nothing was changed. Your saved progress is kept.".into(),
            what_to_do: "Nothing to do. You can install a game again whenever you like, or remove the leftover entries in My Games.".into(),
            details: capped(
                archived_apps
                    .iter()
                    .map(|a| a.application_id.clone())
                    .collect(),
            ),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: Some(archived_apps.len()),
            // The leftover entries are removed through the existing game removal flow (`uninstall_plan` plans an archived game as one leftover entry);
            // the API drops this when the card's games are ones this app cannot change.
            fix_kind: Some("archived_entries"),
            fix_ids: archived_apps
                .iter()
                .take(MAX_FIX_IDS)
                .map(|a| a.application_id.clone())
                .collect(),
        });
    }
    if !archived_parts.is_empty() {
        findings.push(Finding {
            code: "archived_parts",
            severity: Severity::Info,
            title: "Archived updates and extra content".into(),
            what_happened: format!(
                "{} update or extra content entr(ies) are archived: the console remembers them but their files are gone, so it would download them again. The games themselves are fine.",
                archived_parts.len()
            ),
            still_safe: "Nothing is wrong and nothing was changed. Your saved progress is kept.".into(),
            what_to_do: "Nothing to do. You can install the update again from a file you own, or remove the leftover entry.".into(),
            details: capped(archived_parts),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }
    if !elsewhere.is_empty() {
        findings.push(Finding {
            code: "games_on_other_card",
            severity: Severity::Info,
            title: "Games that live on another memory card".into(),
            what_happened: format!(
                "{} game part(s) are recorded as stored on a memory card, but the card in the computer does not have them. They are probably on another card.",
                elsewhere.len()
            ),
            still_safe: "Nothing was changed; those games are only listed.".into(),
            what_to_do: "Plug in the card those games were installed to to check or manage them.".into(),
            details: Vec::new(),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }
    if !unlisted.is_empty() {
        findings.push(Finding {
            code: "unlisted_games",
            severity: Severity::Problem,
            title: "Games the console cannot find".into(),
            what_happened: format!(
                "{} game part(s) have a record but are missing from the console's content list.",
                unlisted.len()
            ),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Remove them and add them again so the console learns about them.".into(),
            details: capped(unlisted),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 3b. Entries with an impossible recorded size (written oddly by some installers).
    let odd: Vec<String> = inv
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .flat_map(|r| {
            r.contents
                .iter()
                .filter(|c| c.size > SANE_CONTENT_BYTES)
                .map(move |c| format!("{} lists a file of {} bytes", r.title_id, c.size))
        })
        .collect();
    if !odd.is_empty() {
        findings.push(Finding {
            code: "odd_sizes",
            severity: Severity::Info,
            title: "Some size information looks wrong".into(),
            what_happened: format!(
                "{} entry(ies) in the console's content list claim an impossible size. They are left out of the space totals.",
                odd.len()
            ),
            still_safe: "Nothing was changed; the games themselves are not affected by this.".into(),
            what_to_do: "Nothing to do; it was probably written oddly by the tool that installed the game.".into(),
            details: capped(odd),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 3c. Game files that cannot be read (a header that does not open, or a damaged chunk).
    let unreadable: Vec<String> = scans
        .iter()
        .filter_map(|(storage, scan, _)| scan.as_ref().map(|s| (storage, s)))
        .flat_map(|(storage, scan)| {
            scan.files
                .iter()
                .filter(|f| !f.readable && f.bytes > 0 && !half_ids.contains(&f.id))
                .map(move |f| format!("{storage:?} {}", f.id))
        })
        .collect();
    if !unreadable.is_empty() {
        findings.push(Finding {
            code: "unreadable_files",
            severity: Severity::Warning,
            title: "Some game files cannot be opened".into(),
            what_happened: format!(
                "{} game file(s) are there but cannot be read, so the games they belong to may not start.",
                unreadable.len()
            ),
            still_safe: "Nothing was changed; the files are only listed.".into(),
            what_to_do: "Add the affected games again from a good copy.".into(),
            details: capped(unreadable),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 4. Files whose bytes do not match their id.
    if !inputs.corrupt.is_empty() {
        findings.push(Finding {
            code: "damaged_files",
            severity: Severity::Problem,
            title: "Damaged game files".into(),
            what_happened: format!(
                "{} game file(s) do not match what they should be (they may be damaged).",
                inputs.corrupt.len()
            ),
            still_safe: "Nothing was changed; the damaged files are only listed.".into(),
            what_to_do: "Add the affected games again from a good copy.".into(),
            details: capped(inputs.corrupt.clone()),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    } else if inputs.verified > 0 {
        findings.push(Finding {
            code: "files_verified",
            severity: Severity::Good,
            title: "Checked game files are intact".into(),
            what_happened: format!(
                "{} game file(s) were read and match what they should be.",
                inputs.verified
            ),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Nothing to do.".into(),
            details: Vec::new(),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    } else {
        unchecked.push(Unchecked::new(
            "not_hashed",
            "Whether a game file is damaged",
            "The contents of the game files were not read, so a damaged file would not show here.",
            "Press Check my games on the Games screen, or run `games check`, to read every file.",
        ));
    }

    // 5. Empty folders and unfinished installs.
    let mut safe = SafeFixPlan::default();
    for (storage, scan, name) in &scans {
        let Some(scan) = scan else { continue };
        if !scan.empty_folders.is_empty() {
            // The console itself leaves these behind after deleting games: harmless.
            findings.push(Finding {
                code: "empty_folders",
                severity: Severity::Info,
                title: format!("Empty folders on the {name}"),
                what_happened: format!(
                    "{} empty folder(s) are left over from removed games.",
                    scan.empty_folders.len()
                ),
                still_safe: "They are harmless; the console leaves some behind itself.".into(),
                what_to_do: "You can tidy them up (a safe clean-up).".into(),
                details: capped(scan.empty_folders.clone()),
                bytes: None,
                safe_fix: *storage == Storage::Console,
                count: Some(scan.empty_folders.len()),
                fix_count: Some(if *storage == Storage::Console {
                    scan.empty_folders.len()
                } else {
                    0
                }),
                // The console storage's folders have the safe clean-up (`fix_plan`); the memory card's get theirs from the API, which knows whether the
                // card's games are ones this app may change (`card_tidy`).
                fix_kind: (*storage == Storage::Console).then_some("console_tidy"),
                fix_ids: Vec::new(),
            });
            if *storage == Storage::Console {
                safe.empty_hash_folders.extend(scan.empty_folders.clone());
            }
        }
        if scan.placeholders > 0 {
            findings.push(Finding {
                code: "unfinished_installs",
                severity: Severity::Warning,
                title: format!("Unfinished installs on the {name}"),
                what_happened: format!(
                    "{} unfinished download(s) were left behind, probably after an install was interrupted.",
                    scan.placeholders
                ),
                still_safe: "Your finished games are not affected.".into(),
                what_to_do: "Run the install again; leftovers are replaced automatically.".into(),
                details: Vec::new(),
                bytes: None,
                safe_fix: false,
                count: None,
                fix_count: None,
                fix_kind: None,
                fix_ids: Vec::new(),
            });
        }
    }

    // 6. The same file on both storages.
    let console_ids: BTreeMap<&str, &ContentFile> = inputs
        .console_scan
        .iter()
        .flat_map(|s| s.files.iter())
        .map(|f| (f.id.as_str(), f))
        .collect();
    let duplicates: Vec<(&str, u64)> = inputs
        .card_scan
        .iter()
        .flat_map(|s| s.files.iter())
        .filter(|f| f.readable && f.bytes > 0 && !half_ids.contains(&f.id))
        .filter_map(|f| {
            console_ids
                .get(f.id.as_str())
                .filter(|c| c.readable && c.bytes > 0)
                .map(|c| (c.id.as_str(), c.bytes))
        })
        .collect();
    if !duplicates.is_empty() {
        let bytes: u64 = duplicates.iter().map(|(_, b)| *b).sum();
        findings.push(Finding {
            code: "duplicate_content",
            severity: Severity::Advice,
            title: "The same game file is stored twice".into(),
            what_happened: format!(
                "{} game file(s) are on both the console storage and the memory card, wasting {}.",
                duplicates.len(),
                gib(bytes)
            ),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Keep each game in one place to free the space.".into(),
            details: capped(
                duplicates
                    .iter()
                    .map(|(id, b)| format!("{id} ({})", gib(*b)))
                    .collect(),
            ),
            bytes: Some(bytes),
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 6b. Games stuck half way through a move between storages.
    let mut repairs: Vec<RepairPlan> = Vec::new();
    for half in &moves {
        for direction in [RepairDirection::RollBack, RepairDirection::RollForward] {
            if let Some(plan) = repair_plan(inputs, half, direction) {
                repairs.push(plan);
            }
        }
    }
    if !moves.is_empty() {
        findings.push(Finding {
            code: "half_moved_game",
            severity: Severity::Problem,
            title: "A game move was left half done".into(),
            what_happened: format!(
                "{} game(s) are stored in two places at once, probably because a move between console storage and the memory card was interrupted or failed. They may show an error when started.",
                moves.len()
            ),
            still_safe: "Your save data and the game files that are still in their original place were not touched.".into(),
            what_to_do: "Card health cannot tell which way the move was heading, so it does not choose for you. Pick where the game should end up: 'keep it' where the console's records already put it (the extra copy is deleted), or 'finish moving it' to the other place (the missing files are copied there first). Either way nothing is deleted until the copy that stays has been checked; the choices for each game are listed below.".into(),
            details: capped(
                moves
                    .iter()
                    .flat_map(|m| {
                        let choices = format!(
                            "{}: choices are {} ({}) or {} ({})",
                            m.application_id,
                            m.choice_name(RepairDirection::RollForward),
                            m.choice_summary(RepairDirection::RollForward),
                            m.choice_name(RepairDirection::RollBack),
                            m.choice_summary(RepairDirection::RollBack),
                        );
                        std::iter::once(choices)
                            .chain(
                                m.evidence
                                    .iter()
                                    .map(|e| format!("{}: {e}", m.application_id)),
                            )
                            .collect::<Vec<_>>()
                    })
                    .collect(),
            ),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 7. Folders without the archive bit (the console ignores them).
    let no_archive: Vec<String> = inputs
        .console_scan
        .iter()
        .flat_map(|s| s.files.iter())
        .filter(|f| f.archive_bit == Some(false))
        .map(|f| format!("{}/{}.nca", f.folder, f.id))
        .collect();
    if !no_archive.is_empty() {
        findings.push(Finding {
            code: "missing_archive_bits",
            severity: Severity::Problem,
            title: "The console may not see some games".into(),
            what_happened: format!(
                "{} game folder(s) are missing a marker the console looks for, so those games can show as 'needs download'.",
                no_archive.len()
            ),
            still_safe: "No game data is changed by the fix; only the marker is added.".into(),
            what_to_do: "Run the safe fix to add the marker.".into(),
            details: capped(no_archive.clone()),
            bytes: None,
            safe_fix: true,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
        safe.archive_bits = no_archive;
    }

    // 8. Tickets and version lists.
    let installed_titles: BTreeSet<String> = inv
        .apps
        .iter()
        .flat_map(|a| a.records.iter().map(|r| r.title_id.clone()))
        .collect();
    let unused_tickets = inv
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .filter(|r| r.ticket.is_some())
        .count();
    let _ = (unused_tickets, &installed_titles);
    // The console's list of known update numbers (the version list) is filled by the console itself when it learns of an update; games put on the card
    // by other tools (or by an older firmware) keep the number 0 there while the update is installed and runs. That is the list being behind, not a
    // contradiction in anything the console uses to start a game, so it is not a finding.
    let disagreements: Vec<String> = inv
        .warnings
        .iter()
        .filter(|w| !elsewhere.iter().any(|t| w.contains(t.as_str())))
        .filter(|w| !w.contains("but the version list says"))
        .cloned()
        .collect();
    if !disagreements.is_empty() {
        findings.push(Finding {
            code: "records_disagree",
            severity: Severity::Warning,
            title: "The console's lists do not agree".into(),
            what_happened: format!(
                "{} entry(ies) in the console's own lists contradict each other (for example an update number).",
                disagreements.len()
            ),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Usually harmless; the console fixes most of these itself.".into(),
            details: capped(disagreements.clone()),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        });
    }

    // 9. The card belongs to this console storage.
    match inputs.card_token_ok {
        Some(false) => findings.push(Finding {
            code: "wrong_card",
            severity: Severity::Problem,
            title: "This memory card does not belong to this console storage".into(),
            what_happened:
                "The card carries a different identity than the console storage it is paired with, so the console would refuse it.".into(),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Use the card that was used with this console storage, or start a new pairing.".into(),
            details: Vec::new(),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        }),
        Some(true) => findings.push(Finding {
            code: "card_matches",
            severity: Severity::Good,
            title: "The memory card matches this console storage".into(),
            what_happened: "The card's identity matches, so the console will accept it.".into(),
            still_safe: "Nothing was changed.".into(),
            what_to_do: "Nothing to do.".into(),
            details: Vec::new(),
            bytes: None,
            safe_fix: false,
            count: None,
            fix_count: None,
            fix_kind: None,
            fix_ids: Vec::new(),
        }),
        None => {}
    }

    // 10. Free space.
    let mut storage = Vec::new();
    for (which, free, name) in [
        (Storage::Console, inputs.console_free, "console storage"),
        (Storage::Card, inputs.card_free, "memory card"),
    ] {
        let used = record_bytes.get(&which).copied().unwrap_or(0);
        if free.is_none() && used == 0 && which == Storage::Card && inputs.card_scan.is_none() {
            continue;
        }
        storage.push(StorageSpace {
            storage: name,
            total_bytes: free.map(|f| f.0),
            free_bytes: free.map(|f| f.1),
            games_bytes: used,
        });
        if let Some((total, free_bytes)) = free {
            let pct = (free_bytes * 100).checked_div(total).unwrap_or(100);
            if pct < 5 {
                findings.push(Finding {
                    code: "low_space",
                    severity: Severity::Warning,
                    title: format!("The {name} is almost full"),
                    what_happened: format!("Only {} is free ({pct}%).", gib(free_bytes)),
                    still_safe: "Nothing was changed.".into(),
                    what_to_do: "Open 'Make room' to see what you can remove.".into(),
                    details: Vec::new(),
                    bytes: Some(free_bytes),
                    safe_fix: false,
                    count: None,
                    fix_count: None,
                    fix_kind: None,
                    fix_ids: Vec::new(),
                });
            }
        }
    }

    // Space map and advisor.
    let mut space_map: Vec<SpaceEntry> = Vec::new();
    for app in inv.apps.iter().filter(|a| !a.is_archived()) {
        let app_id = u64::from_str_radix(&app.application_id, 16).unwrap_or(0);
        let (mut base, mut update, mut extra) = (0u64, 0u64, 0u64);
        let (mut updates, mut extras) = (0usize, 0usize);
        let mut storages: BTreeSet<Storage> = BTreeSet::new();
        for record in &app.records {
            let bytes: u64 = record.contents.iter().map(|c| sane(c.size)).sum();
            storages.insert(if record.storage == "sd card" {
                Storage::Card
            } else {
                Storage::Console
            });
            match record.kind {
                "application" => base += bytes,
                "patch" => {
                    update += bytes;
                    updates += 1;
                }
                _ => {
                    extra += bytes;
                    extras += 1;
                }
            }
        }
        let play = inputs.play.get(&app_id).copied().unwrap_or_default();
        space_map.push(SpaceEntry {
            application_id: app.application_id.clone(),
            storage: match (
                storages.contains(&Storage::Console),
                storages.contains(&Storage::Card),
            ) {
                (true, true) => "both",
                (false, true) => "memory card",
                _ => "console storage",
            }
            .into(),
            base_bytes: base,
            update_bytes: update,
            extra_content_bytes: extra,
            total_bytes: base + update + extra,
            updates,
            extra_content: extras,
            launched: play.launched,
            last_played: play.last_played,
            launch_count: play.launch_count,
        });
    }
    space_map.sort_by_key(|e| std::cmp::Reverse(e.total_bytes));

    let mut suggestions: Vec<Suggestion> = Vec::new();
    if !leftovers.is_empty() {
        let bytes: u64 = leftovers.iter().map(|(_, f)| f.bytes).sum();
        suggestions.push(Suggestion {
            kind: "leftover_files",
            title: "Remove leftover game files".into(),
            why: "No installed game uses these files.".into(),
            bytes_freed: bytes,
            risk: "safe",
            application_id: None,
            title_ids: Vec::new(),
            next_step:
                "card-health --details lists them; they can be removed without losing any game"
                    .into(),
        });
    }
    if !duplicates.is_empty() {
        let bytes: u64 = duplicates.iter().map(|(_, b)| *b).sum();
        suggestions.push(Suggestion {
            kind: "duplicate_content",
            title: "Keep each game file in one place".into(),
            why: "The same files are stored on both the console storage and the memory card."
                .into(),
            bytes_freed: bytes,
            risk: "safe",
            application_id: None,
            title_ids: Vec::new(),
            next_step: "remove the copy on the storage you use less".into(),
        });
    }
    for entry in &space_map {
        let app = u64::from_str_radix(&entry.application_id, 16).unwrap_or(0);
        let title_ids: Vec<String> = inv
            .apps
            .iter()
            .filter(|a| a.application_id == entry.application_id)
            .flat_map(|a| a.records.iter().map(|r| r.title_id.clone()))
            .collect();
        let available = inputs.library.as_ref().is_some_and(|l| l.contains(&app));
        if entry.total_bytes == 0 {
            continue;
        }
        if !entry.launched && available {
            suggestions.push(Suggestion {
                kind: "never_played_with_copy",
                title: "A game you have not played, with a copy in your library".into(),
                why: "It was never started and your library can add it again at any time.".into(),
                bytes_freed: entry.total_bytes,
                risk: "low",
                application_id: Some(entry.application_id.clone()),
                title_ids,
                next_step: format!("uninstall-plan --title {}", entry.application_id),
            });
        } else if !entry.launched {
            suggestions.push(Suggestion {
                kind: "never_played",
                title: "A game you have not played".into(),
                why: "It was never started. There is no copy in your library to add it again."
                    .into(),
                bytes_freed: entry.total_bytes,
                risk: "careful",
                application_id: Some(entry.application_id.clone()),
                title_ids,
                next_step: format!("uninstall-plan --title {}", entry.application_id),
            });
        }
    }
    // The biggest played games last, only when space is tight.
    suggestions.sort_by_key(|s| {
        (
            match s.risk {
                "safe" => 0,
                "low" => 1,
                _ => 2,
            },
            std::cmp::Reverse(s.bytes_freed),
        )
    });

    // The checks that ran and found nothing: "Checks passed" lists them, so a card that is mostly fine does not read "0 passed".
    {
        let has = |findings: &[Finding], code: &str| findings.iter().any(|f| f.code == code);
        let any_scan = inputs.console_scan.is_some() || inputs.card_scan.is_some();
        let mut passed: Vec<Finding> = Vec::new();
        if any_scan && !has(&findings, "broken_games") && !has(&findings, "unlisted_games") {
            passed.push(Finding::passed(
                "games_complete",
                "Every game has its files",
                "Every game the console lists has all its files where they should be.",
            ));
        }
        if any_scan && !has(&findings, "leftover_files") {
            passed.push(Finding::passed(
                "no_leftovers",
                "No leftover game files",
                "Every game file belongs to a game the console lists.",
            ));
        }
        if inputs.console_scan.is_some()
            && inputs.card_scan.is_some()
            && !has(&findings, "duplicate_content")
        {
            passed.push(Finding::passed(
                "no_duplicates",
                "No game file is stored twice",
                "No game file is on both the console storage and the memory card.",
            ));
        }
        if any_scan
            && !has(&findings, "half_moved_game")
            && !has(&findings, "missing_archive_bits")
            && !has(&findings, "unfinished_installs")
        {
            passed.push(Finding::passed(
                "no_half_done",
                "No game was left half done",
                "No move or install was left unfinished.",
            ));
        }
        if !inputs.inventory.apps.is_empty()
            && !has(&findings, "odd_sizes")
            && !has(&findings, "records_disagree")
        {
            passed.push(Finding::passed(
                "lists_agree",
                "The console's lists make sense",
                "The console's own lists of games, updates and extras fit together.",
            ));
        }
        if !storage.is_empty()
            && storage.iter().all(|s| s.total_bytes.is_some())
            && !has(&findings, "low_space")
        {
            passed.push(Finding::passed(
                "enough_space",
                "There is room left",
                "Every storage that was measured has more than a twentieth of its space free.",
            ));
        }
        findings.extend(passed);
    }

    // The overall word and headline.
    let (overall, headline) = overall_for(&findings, &unchecked);
    safe.empty_hash_folders.sort();
    safe.empty_hash_folders.dedup();
    // A capped list ends with "... and N more": the real count is what was kept plus N.
    for finding in findings.iter_mut() {
        if finding.count.is_none()
            && let Some(more) = finding
                .details
                .last()
                .and_then(|l| l.strip_prefix("... and "))
                .and_then(|l| l.strip_suffix(" more"))
                .and_then(|n| n.parse::<usize>().ok())
        {
            finding.count = Some(finding.details.len() - 1 + more);
        }
    }
    let tidy = TidyCounts {
        empty_folders_found: scans
            .iter()
            .filter_map(|(_, scan, _)| scan.as_ref())
            .map(|scan| scan.empty_folders.len())
            .sum(),
        empty_folders_removable: safe.empty_hash_folders.len(),
        empty_folders_removable_on_card: 0,
        archive_markers: safe.archive_bits.len(),
    };
    HealthReport {
        tidy,
        overall,
        headline,
        findings,
        storage,
        space_map,
        suggestions,
        safe_fixes: safe,
        repairs,
        not_checked: unchecked.iter().map(Unchecked::line).collect(),
        unchecked,
        games: None,
    }
}

fn storage_name(storage: Storage) -> &'static str {
    match storage {
        Storage::Console => "console storage",
        Storage::Card => "memory card",
    }
}

fn record_storage(record: &Record) -> Storage {
    if record.storage == "sd card" {
        Storage::Card
    } else {
        Storage::Console
    }
}

fn scan_of(inputs: &HealthInputs, storage: Storage) -> Option<&ContentScan> {
    match storage {
        Storage::Console => inputs.console_scan.as_ref(),
        Storage::Card => inputs.card_scan.as_ref(),
    }
}

/// Content ids that are really there: readable and not empty.
fn ids_of(scan: Option<&ContentScan>) -> BTreeSet<&str> {
    scan.map(|s| {
        s.files
            .iter()
            .filter(|f| f.readable && f.bytes > 0)
            .map(|f| f.id.as_str())
            .collect()
    })
    .unwrap_or_default()
}

/// Finds applications whose records, content database entries and content files disagree about
/// where the game lives: the state a failed or interrupted console move leaves behind (docs/FORMATS.md
/// 'Lab round 7'). Files that exist only as empty folders count as missing.
pub fn detect_half_moves(inputs: &HealthInputs) -> Vec<HalfMove> {
    let inv = &inputs.inventory;
    let console = ids_of(inputs.console_scan.as_ref());
    let card = ids_of(inputs.card_scan.as_ref());
    let empty_on_console: BTreeSet<&str> = inputs
        .console_scan
        .iter()
        .flat_map(|s| s.files.iter())
        .filter(|f| f.bytes == 0 || !f.readable)
        .map(|f| f.id.as_str())
        .collect();
    let mut found = Vec::new();
    for app in &inv.apps {
        let mut evidence: Vec<String> = Vec::new();
        let mut console_listed_card_record = false;
        for record in &app.records {
            let storage = record_storage(record);
            let on = |set: &BTreeSet<&str>| {
                !record.contents.is_empty()
                    && record
                        .contents
                        .iter()
                        .all(|c| set.contains(c.content_id.to_ascii_lowercase().as_str()))
            };
            if storage == Storage::Card
                && inv
                    .unreferenced_content_meta
                    .iter()
                    .any(|u| u.starts_with(&record.title_id))
            {
                console_listed_card_record = true;
                evidence.push(format!(
                    "{} ({}) is recorded on the memory card but the console storage's content list still has it",
                    record.title_id, record.kind
                ));
            }
            match storage {
                Storage::Card if on(&console) => evidence.push(format!(
                    "{} ({}) is recorded on the memory card but its files are also on the console storage",
                    record.title_id, record.kind
                )),
                Storage::Console if on(&card) => evidence.push(format!(
                    "{} ({}) is recorded on the console storage but a copy of its files is on the memory card",
                    record.title_id, record.kind
                )),
                _ => {}
            }
            if storage == Storage::Card {
                let emptied = record
                    .contents
                    .iter()
                    .filter(|c| {
                        empty_on_console.contains(c.content_id.to_ascii_lowercase().as_str())
                    })
                    .count();
                if emptied > 0 {
                    evidence.push(format!(
                        "{} ({}) left {emptied} empty folder(s) on the console storage where its files were",
                        record.title_id, record.kind
                    ));
                }
            }
        }
        if evidence.is_empty() {
            continue;
        }
        let storages: BTreeSet<Storage> = app.records.iter().map(record_storage).collect();
        let mixed = storages.len() > 1;
        if mixed {
            evidence.push(
                "the parts of this game (game, update, extra content) are recorded in different places"
                    .into(),
            );
        }
        if let Ok(id) = u64::from_str_radix(&app.application_id, 16)
            && let Some(flags) = inputs.index_flags.get(&id)
            && flags & 0xf == 0xc
        {
            // 0xc is also seen on healthy, launched games, so it only supports the other evidence.
            evidence.push(format!(
                "its menu entry carries the flag word {flags:#x} (a move that did not finish left 0xc; healthy games also show it)"
            ));
        }
        // Which way was it moving? The storage whose records were flipped.
        let to = if console_listed_card_record {
            Storage::Card
        } else if mixed {
            let on_card = app
                .records
                .iter()
                .filter(|r| record_storage(r) == Storage::Card)
                .count();
            if on_card * 2 <= app.records.len() {
                Storage::Card
            } else {
                Storage::Console
            }
        } else if storages.contains(&Storage::Console) {
            Storage::Console
        } else {
            Storage::Card
        };
        let from = if to == Storage::Card {
            Storage::Console
        } else {
            Storage::Card
        };
        found.push(HalfMove {
            application_id: app.application_id.clone(),
            evidence,
            from: storage_name(from),
            to: storage_name(to),
        });
    }
    found
}

/// Builds the plan to undo (`RollBack`) or finish (`RollForward`) a half-moved application, or
/// None when some of its files exist nowhere (then no repair is possible from this card).
/// Works file by file: what is missing from the target storage is copied from the other one.
pub fn repair_plan(
    inputs: &HealthInputs,
    half: &HalfMove,
    direction: RepairDirection,
) -> Option<RepairPlan> {
    let app = inputs
        .inventory
        .apps
        .iter()
        .find(|a| a.application_id == half.application_id)?;
    let from = if half.from == "memory card" {
        Storage::Card
    } else {
        Storage::Console
    };
    let to = if from == Storage::Card {
        Storage::Console
    } else {
        Storage::Card
    };
    let (from_ids, to_ids) = (ids_of(scan_of(inputs, from)), ids_of(scan_of(inputs, to)));
    let all_ids: BTreeSet<String> = app
        .records
        .iter()
        .flat_map(|r| r.contents.iter().map(|c| c.content_id.to_ascii_lowercase()))
        .collect();
    // Every file must exist on at least one storage, or nothing can restore it.
    if !all_ids
        .iter()
        .all(|id| from_ids.contains(id.as_str()) || to_ids.contains(id.as_str()))
    {
        return None;
    }
    let size_in = |ids: &BTreeSet<String>, scan: Option<&ContentScan>| -> u64 {
        scan.map(|s| {
            s.files
                .iter()
                .filter(|f| ids.contains(&f.id) && f.readable)
                .map(|f| f.bytes)
                .sum()
        })
        .unwrap_or(0)
    };
    let (from_name, to_name) = (storage_name(from), storage_name(to));
    let step = |text: String, verified: bool| RepairStep {
        description: text,
        lab_verified: verified,
    };
    let mut steps = Vec::new();
    let mut notes = Vec::new();
    let flipped = app
        .records
        .iter()
        .filter(|r| record_storage(r) == to)
        .count();
    let bytes = match direction {
        RepairDirection::RollBack => {
            // Everything ends on `from`: restore what is missing there from the `to` copy.
            let restore: BTreeSet<String> = all_ids
                .iter()
                .filter(|id| !from_ids.contains(id.as_str()))
                .cloned()
                .collect();
            let remove: BTreeSet<String> = all_ids
                .iter()
                .filter(|id| to_ids.contains(id.as_str()))
                .cloned()
                .collect();
            if !restore.is_empty() {
                steps.push(step(
                    format!(
                        "copy {} game file(s) that are missing from the {from_name} back from the {to_name} copy",
                        restore.len()
                    ),
                    false,
                ));
            }
            steps.push(step(
                format!("make sure the {from_name}'s content list has every part of the game"),
                false,
            ));
            if flipped > 0 {
                steps.push(step(
                    format!(
                        "point {flipped} game part(s) back at the {from_name} in the console's records"
                    ),
                    false,
                ));
            }
            if !remove.is_empty() {
                steps.push(step(
                    format!(
                        "after checking the {from_name} copies, delete the {} duplicate game file(s) from the {to_name} and their content list entries",
                        remove.len()
                    ),
                    false,
                ));
            }
            steps.push(step(
                "restore the update information in the game's record header and its menu flags"
                    .into(),
                false,
            ));
            notes.push(
                "Files are only deleted after an identical copy is confirmed on the storage that keeps them; saves are never touched."
                    .into(),
            );
            size_in(&restore, scan_of(inputs, to))
        }
        RepairDirection::RollForward => {
            let copy: BTreeSet<String> = all_ids
                .iter()
                .filter(|id| !to_ids.contains(id.as_str()))
                .cloned()
                .collect();
            // Finishing a move runs the console's own steps (observed in every direction).
            let verified = true;
            if !copy.is_empty() {
                steps.push(step(
                    format!("copy {} missing game file(s) to the {to_name}", copy.len()),
                    verified,
                ));
            }
            steps.push(step(
                format!("add every game part to the {to_name}'s content list"),
                verified,
            ));
            steps.push(step(
                "point every game part at the new storage in the console's records".into(),
                verified,
            ));
            steps.push(step(
                format!("delete what is left of the game on the {from_name} and remove its content list entries"),
                verified,
            ));
            steps.push(step(
                "clear the update information in the game's record header and set the menu flag to finished (0xf)".into(),
                verified,
            ));
            size_in(&copy, scan_of(inputs, from))
        }
    };
    Some(RepairPlan {
        application_id: half.application_id.clone(),
        direction,
        choice: half.choice_name(direction),
        ends_on: half.ends_on(direction),
        summary: half.choice_summary(direction),
        from: from_name,
        to: to_name,
        steps,
        // Deletions only ever follow a confirmed copy, so both directions are safe by construction.
        safe: true,
        bytes_involved: bytes,
        notes,
    })
}

/// Reads, analyses and returns the report in one call. Read-only.
pub fn check(
    image: &Image,
    sd_root: Option<&Path>,
    options: &HealthOptions,
) -> Result<HealthReport> {
    Ok(analyze(&gather(image, sd_root, options)?))
}

// ---------------------------------------------------------------------------------------------
// Safe fixes (built on an overlay or an image file by the caller; never applied by `check`)

/// Applies the SAFE cleanups of `plan` through `image` (an overlay or an image file; never a card
/// directly): sets archive bits on the listed content folders and removes the empty hash folders.
/// Returns how many of each were done.
pub fn apply_safe_fixes(image: &Image, plan: &SafeFixPlan) -> Result<(usize, usize)> {
    image.check_target()?;
    let mut volume = nand::open_partition_rw(image.open_rw_pub()?, image.base, image.keys, "USER")?;
    let mut bits = 0;
    let hashes: BTreeSet<&str> = plan
        .archive_bits
        .iter()
        .filter_map(|p| p.split('/').next())
        .collect();
    for hash in hashes {
        bits +=
            super::fatraw::set_archive_on_nca_dirs(&mut volume, &["Contents", "registered", hash])?;
    }
    volume.flush()?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("the console storage is not a readable FAT volume: {e:?}"))?;
    let registered = fs
        .root_dir()
        .open_dir("Contents/registered")
        .map_err(|e| anyhow!("Contents/registered: {e:?}"))?;
    let mut removed = 0;
    for hash in &plan.empty_hash_folders {
        // Re-check at the last moment: only a folder that is still empty goes.
        let empty = registered
            .open_dir(hash)
            .map(|d| {
                d.iter()
                    .flatten()
                    .all(|e| e.file_name() == "." || e.file_name() == "..")
            })
            .unwrap_or(false);
        if empty && registered.remove(hash).is_ok() {
            removed += 1;
        }
    }
    drop(registered);
    fs.unmount().map_err(|e| anyhow!("unmount: {e:?}"))?;
    Ok((bits, removed))
}

/// Rewrites every `*.nca` content folder on the console storage the way the console writes them
/// (no long-name entries, archive-bit part files; see `fatraw::normalize_nca_dirs`), through `image`
/// (an overlay or an image file; never a card directly). Returns how many folders were rewritten.
pub fn repair_content_folders(image: &Image) -> Result<usize> {
    image.check_target()?;
    let mut volume = nand::open_partition_rw(image.open_rw_pub()?, image.base, image.keys, "USER")?;
    let hashes: Vec<String> =
        super::fatraw::list_attributes(&mut volume, &["Contents", "registered"])?
            .into_iter()
            .filter(|(name, attribute)| attribute & 0x10 != 0 && name != "." && name != "..")
            .map(|(name, _)| name)
            .collect();
    let mut changed = 0;
    for hash in &hashes {
        changed +=
            super::fatraw::normalize_nca_dirs(&mut volume, &["Contents", "registered", hash])?;
    }
    volume.flush()?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::titles::{App, ContentRef, Record, Ticket};
    use std::io::Cursor;

    fn care_issue(
        code: &'static str,
        category: &'static str,
        severity: &'static str,
        item: &'static str,
    ) -> crate::core::care::Issue {
        crate::core::care::Issue {
            code,
            category,
            severity,
            item,
            what_happened: format!("{code} happened."),
            still_safe: "Nothing on the card was changed.".to_string(),
            what_to_do: "Do the thing.".to_string(),
        }
    }

    #[test]
    fn the_cards_own_checks_join_the_health_report_so_the_two_screens_agree() {
        let issues = vec![
            care_issue("sigpatches_both", "attention", "warning", "sigpatches"),
            // An update waiting is My SD's business, not a health finding.
            care_issue("atmosphere_behind", "out_of_date", "info", "atmosphere"),
            care_issue(
                "firmware_folder_missing",
                "missing",
                "info",
                "system_software",
            ),
            care_issue("firmware_too_new", "attention", "problem", "atmosphere"),
        ];
        let found = care_findings(&issues, None);
        let codes: Vec<&str> = found.iter().map(|f| f.code).collect();
        assert_eq!(codes, vec!["sigpatches_both", "firmware_too_new"]);
        assert_eq!(found[0].severity, Severity::Warning);
        assert_eq!(found[0].title, "Signature patches");
        assert_eq!(found[0].what_happened, "sigpatches_both happened.");
        assert_eq!(found[0].what_to_do, "Do the thing.");
        assert_eq!(found[1].severity, Severity::Problem);
        assert!(
            !found[0].safe_fix,
            "a care finding never offers the games clean-up"
        );
    }

    #[test]
    fn the_sigpatches_both_finding_carries_the_static_patches_fix_and_nothing_else_does() {
        let sig = super::super::cardfacts::Sigpatches {
            static_patches: true,
            sys_patch: true,
            kind: "both",
            folders: vec!["es_patches".into(), "nfim_ctest".into()],
            paths: vec![
                "atmosphere/exefs_patches/es_patches".into(),
                "atmosphere/exefs_patches/nfim_ctest".into(),
            ],
        };
        let issues = vec![
            care_issue("sigpatches_both", "attention", "warning", "sigpatches"),
            care_issue("firmware_too_new", "attention", "problem", "atmosphere"),
        ];
        let found = care_findings(&issues, Some(&sig));
        assert_eq!(
            (found[0].fix_kind, found[0].fix_count),
            (Some("static_patches"), Some(2))
        );
        assert_eq!((found[1].fix_kind, found[1].fix_count), (None, None));
        // Without the card's facts there is no fix, and the JSON omits the new fields (old snapshots stay the same).
        let bare = care_findings(&issues, None);
        let json = serde_json::to_value(&bare[0]).unwrap();
        assert!(json.get("fix_kind").is_none() && json.get("fix_ids").is_none());
        let json = serde_json::to_value(&found[0]).unwrap();
        assert_eq!(json["fix_kind"], "static_patches");
    }

    #[test]
    fn a_care_warning_moves_the_overall_word_and_a_check_that_did_not_run_never_does() {
        let none: Vec<Finding> = Vec::new();
        assert_eq!(overall_for(&none, &[]).0, "good");
        let warning = care_findings(
            &[care_issue(
                "sigpatches_both",
                "attention",
                "warning",
                "sigpatches",
            )],
            None,
        );
        assert_eq!(overall_for(&warning, &[]).0, "needs_attention");
        let problem = care_findings(&[care_issue("x", "attention", "problem", "card")], None);
        assert_eq!(overall_for(&problem, &[]).0, "problem");
        let unchecked = vec![Unchecked::new("care_checks", "t", "what", "do")];
        let (word, line) = overall_for(&none, &unchecked);
        assert_eq!(word, "good");
        assert_eq!(line, "Everything the app could check is fine.");
    }

    fn record(id: &str, kind: &'static str, storage: &str, contents: &[(&str, u64)]) -> Record {
        Record {
            title_id: id.into(),
            version: 0,
            kind,
            storage: storage.into(),
            in_content_db: Some(true),
            contents: contents
                .iter()
                .map(|(c, s)| ContentRef {
                    content_id: (*c).into(),
                    size: *s,
                    content_type: 1,
                })
                .collect(),
            ticket: None::<Ticket>,
        }
    }

    fn inventory() -> Inventory {
        Inventory {
            apps: vec![
                App {
                    application_id: "0100000000001000".into(),
                    registered_at: 1,
                    listed_version: None,
                    required_version: None,
                    records: vec![
                        record(
                            "0100000000001000",
                            "application",
                            "built-in user",
                            &[("a1", 1000), ("a2", 500)],
                        ),
                        record("0100000000001800", "patch", "built-in user", &[("b1", 300)]),
                        record("0100000000002001", "add-on", "built-in user", &[("c1", 50)]),
                    ],
                },
                App {
                    application_id: "0100000000003000".into(),
                    registered_at: 1,
                    listed_version: None,
                    required_version: None,
                    records: vec![record(
                        "0100000000003000",
                        "application",
                        "sd card",
                        &[("d1", 4000)],
                    )],
                },
            ],
            ..Inventory::default()
        }
    }

    fn file(id: &str, folder: &str, bytes: u64) -> ContentFile {
        ContentFile {
            id: id.into(),
            folder: folder.into(),
            bytes,
            archive_bit: Some(true),
            readable: true,
        }
    }

    fn healthy_inputs() -> HealthInputs {
        HealthInputs {
            inventory: inventory(),
            console_scan: Some(ContentScan {
                files: vec![
                    file("a1", "0000000A", 1000),
                    file("a2", "0000000B", 500),
                    file("b1", "0000000C", 300),
                    file("c1", "0000000D", 50),
                ],
                ..Default::default()
            }),
            card_scan: Some(ContentScan {
                files: vec![file("d1", "0000000E", 4000)],
                ..Default::default()
            }),
            card_token_ok: Some(true),
            console_free: Some((10_000_000, 5_000_000)),
            card_free: Some((64_000_000, 30_000_000)),
            ..Default::default()
        }
    }

    fn codes(report: &HealthReport) -> Vec<&'static str> {
        report.findings.iter().map(|f| f.code).collect()
    }

    #[test]
    fn a_healthy_card_reads_good_and_says_what_was_not_checked() {
        let mut inputs = healthy_inputs();
        inputs.not_checked.push("a thing".into());
        let report = analyze(&inputs);
        assert_eq!(report.overall, "good", "{:?}", codes(&report));
        assert!(report.findings.iter().all(|f| f.severity <= Severity::Good));
        assert!(codes(&report).contains(&"card_matches"));
        assert!(report.not_checked.iter().any(|n| n.contains("a thing")));
        assert!(report.not_checked.iter().any(|n| n.contains("not read")));
        assert!(report.unchecked.iter().any(|u| u.code == "not_hashed"));
        // The checks that ran and found nothing are listed, so a healthy card is not "0 passed".
        for code in [
            "games_complete",
            "no_leftovers",
            "no_duplicates",
            "enough_space",
        ] {
            assert!(
                codes(&report).contains(&code),
                "{code}: {:?}",
                codes(&report)
            );
        }
        assert_eq!(report.storage.len(), 2);
        assert!(
            report.suggestions.is_empty() || report.suggestions.iter().all(|s| s.risk != "safe")
        );
    }

    #[test]
    fn every_finding_has_the_three_parts_in_plain_words() {
        let mut inputs = healthy_inputs();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("zz", "0000000F", 9_000_000));
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .retain(|f| f.id != "a2");
        inputs.corrupt = vec!["b1".into()];
        inputs.verified = 4;
        inputs.card_token_ok = Some(false);
        let report = analyze(&inputs);
        assert_eq!(report.overall, "problem");
        for finding in &report.findings {
            assert!(!finding.title.is_empty());
            assert!(finding.what_happened.ends_with('.'), "{}", finding.code);
            assert!(!finding.still_safe.is_empty(), "{}", finding.code);
            assert!(!finding.what_to_do.is_empty(), "{}", finding.code);
            // No technical words on the main text.
            for text in [
                &finding.title,
                &finding.what_happened,
                &finding.still_safe,
                &finding.what_to_do,
            ] {
                let lower = text.to_lowercase();
                for jargon in ["nca", "cnmt", "emummc", "hex", "ticket id", "rights id"] {
                    assert!(
                        !lower.contains(jargon),
                        "{}: '{text}' has jargon {jargon}",
                        finding.code
                    );
                }
            }
        }
    }

    #[test]
    fn leftovers_broken_games_and_damaged_files_are_found() {
        let mut inputs = healthy_inputs();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .retain(|f| f.id != "a2"); // a game file is gone
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("zz", "0000000F", 2_000_000)); // nobody uses it
        inputs.corrupt = vec!["b1".into()];
        let report = analyze(&inputs);
        let found = codes(&report);
        for code in ["leftover_files", "broken_games", "damaged_files"] {
            assert!(found.contains(&code), "{code} in {found:?}");
        }
        let leftover = report
            .findings
            .iter()
            .find(|f| f.code == "leftover_files")
            .unwrap();
        assert_eq!(leftover.bytes, Some(2_000_000));
        let broken = report
            .findings
            .iter()
            .find(|f| f.code == "broken_games")
            .unwrap();
        assert!(broken.details[0].contains("0100000000001000"));
        assert!(
            report
                .suggestions
                .iter()
                .any(|s| s.kind == "leftover_files" && s.risk == "safe")
        );
    }

    #[test]
    fn duplicates_on_both_storages_empty_folders_and_missing_archive_bits_are_reported_with_safe_fixes()
     {
        let mut inputs = healthy_inputs();
        inputs
            .card_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("a1", "0000000A", 1000)); // also on the card
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .empty_folders
            .push("00000099".into());
        inputs.console_scan.as_mut().unwrap().files[2].archive_bit = Some(false);
        let report = analyze(&inputs);
        let found = codes(&report);
        for code in ["duplicate_content", "empty_folders", "missing_archive_bits"] {
            assert!(found.contains(&code), "{code} in {found:?}");
        }
        assert_eq!(report.safe_fixes.empty_hash_folders, vec!["00000099"]);
        assert_eq!(report.safe_fixes.archive_bits, vec!["0000000C/b1.nca"]);
        assert!(!report.safe_fixes.is_empty());
        let duplicate = report
            .suggestions
            .iter()
            .find(|s| s.kind == "duplicate_content")
            .unwrap();
        assert_eq!(duplicate.bytes_freed, 1000);
    }

    /// The owner's card (2026-12-02): Make room said 218, its Leftovers row 21 (the length of the capped detail list), Card health "218" in
    /// the text and 21 on its button. One truthful set of numbers now comes from the engine: the real count of every finding, and the
    /// tidy counts for every screen, with the memory card's empty folders found but left alone.
    #[test]
    fn the_empty_folder_numbers_are_counted_once_the_real_count_not_the_length_of_the_sample() {
        let mut inputs = healthy_inputs();
        let console = inputs.console_scan.as_mut().unwrap();
        console.empty_folders = (0..218).map(|n| format!("{n:08X}")).collect();
        let card = inputs.card_scan.as_mut().unwrap();
        card.empty_folders = (0..12).map(|n| format!("C{n:07X}")).collect();
        let report = analyze(&inputs);
        let findings: Vec<&Finding> = report
            .findings
            .iter()
            .filter(|f| f.code == "empty_folders")
            .collect();
        assert_eq!(findings.len(), 2, "one per storage");
        let console_finding = findings
            .iter()
            .find(|f| f.title.contains("console"))
            .unwrap();
        assert_eq!(
            console_finding.details.len(),
            21,
            "the sample is capped (20 and a line)"
        );
        assert_eq!(
            console_finding.count,
            Some(218),
            "the real count is not the sample's length"
        );
        assert_eq!(console_finding.fix_count, Some(218));
        assert_eq!(console_finding.fix_kind, Some("console_tidy"));
        assert!(console_finding.safe_fix);
        let card_finding = findings
            .iter()
            .find(|f| f.title.contains("memory card"))
            .unwrap();
        assert_eq!(
            (card_finding.count, card_finding.fix_count),
            (Some(12), Some(0))
        );
        assert!(
            !card_finding.safe_fix,
            "the memory card's folders are found and left alone"
        );
        assert_eq!(
            card_finding.fix_kind, None,
            "the card tidy-up is offered by the API, which knows whether the games are ones this app may change"
        );
        assert_eq!(
            report.tidy,
            TidyCounts {
                empty_folders_found: 230,
                empty_folders_removable: 218,
                empty_folders_removable_on_card: 0,
                archive_markers: 0,
            }
        );
        assert_eq!(report.safe_fixes.empty_hash_folders.len(), 218);
        // The JSON says it too (the same JSON for the app, the command line and the MCP server).
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["tidy"]["empty_folders_found"], 230);
        assert_eq!(json["tidy"]["empty_folders_removable"], 218);
        // Every other capped list carries its real count as well.
        let mut many = healthy_inputs();
        many.console_scan
            .as_mut()
            .unwrap()
            .empty_folders
            .push("00000001".into());
        let few = analyze(&many);
        let one = few
            .findings
            .iter()
            .find(|f| f.code == "empty_folders")
            .unwrap();
        assert_eq!((one.details.len(), one.count), (1, Some(1)));
    }

    #[test]
    fn the_space_map_splits_base_update_and_extra_content_per_game_and_sorts_by_size() {
        let mut inputs = healthy_inputs();
        inputs.play.insert(
            0x0100000000001000,
            PlayStats {
                launched: true,
                last_played: 99,
                launch_count: 3,
            },
        );
        let report = analyze(&inputs);
        let big = &report.space_map[0];
        assert_eq!(big.application_id, "0100000000003000");
        assert_eq!(
            (big.base_bytes, big.storage.as_str()),
            (4000, "memory card")
        );
        let first = report
            .space_map
            .iter()
            .find(|e| e.application_id == "0100000000001000")
            .unwrap();
        assert_eq!(
            (
                first.base_bytes,
                first.update_bytes,
                first.extra_content_bytes
            ),
            (1500, 300, 50)
        );
        assert_eq!(
            (first.updates, first.extra_content, first.total_bytes),
            (1, 1, 1850)
        );
        assert!(first.launched && first.last_played == 99 && first.launch_count == 3);
    }

    #[test]
    fn the_advisor_ranks_safe_before_low_risk_before_careful_and_uses_the_library() {
        let mut inputs = healthy_inputs();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("zz", "0000000F", 700)); // leftover (safe)
        inputs.library = Some(BTreeSet::from([0x0100000000003000u64]));
        let report = analyze(&inputs);
        let kinds: Vec<&str> = report.suggestions.iter().map(|s| s.kind).collect();
        assert_eq!(kinds[0], "leftover_files");
        assert_eq!(report.suggestions[1].kind, "never_played_with_copy");
        assert_eq!(report.suggestions[1].risk, "low");
        assert_eq!(report.suggestions[2].kind, "never_played");
        assert_eq!(report.suggestions[2].risk, "careful");
        assert_eq!(report.suggestions[1].bytes_freed, 4000);
        assert!(
            report.suggestions[2].title_ids.len() == 3,
            "the base, update and extra content"
        );
    }

    #[test]
    fn a_low_space_card_and_a_wrong_card_are_called_out() {
        let mut inputs = healthy_inputs();
        inputs.card_free = Some((64_000_000, 1_000_000));
        let report = analyze(&inputs);
        assert!(codes(&report).contains(&"low_space"));
        assert_eq!(report.overall, "needs_attention");
    }

    #[test]
    fn library_titles_are_found_in_any_index_shape() {
        let index = serde_json::json!({
            "packages": [{"titles": [{"title_id": "0100000000003000", "version": 0}]}],
            "apps": {"x": {"application_id": "0x0100000000001000"}},
            "note": {"title_id": "not hex"}
        });
        let found = library_titles(&index);
        assert_eq!(
            found,
            BTreeSet::from([0x0100000000001000u64, 0x0100000000003000])
        );
    }

    #[test]
    fn play_statistics_come_from_the_ns_record_header() {
        let mut quiet = vec![0u8; titles::NS_RECORD_HEADER];
        quiet[..4].copy_from_slice(&1u32.to_le_bytes());
        let mut played = quiet.clone();
        played[0x10..0x18].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        played[0x30..0x34].copy_from_slice(&1234u32.to_le_bytes());
        played[0x38..0x40].copy_from_slice(&7u64.to_le_bytes());
        let raw = RawTitleData {
            ns_records: vec![
                (titles::kvs_name(0x0100000000001000), quiet),
                (titles::kvs_name(0x0100000000003000), played),
                ("nonsense".into(), vec![0; 4]),
            ],
            ..Default::default()
        };
        let stats = play_stats(&raw);
        assert!(!stats[&0x0100000000001000].launched);
        let played = stats[&0x0100000000003000];
        assert!(played.launched && played.last_played == 1234 && played.launch_count == 7);
    }

    fn fat() -> fatfs::FileSystem<Cursor<Vec<u8>>> {
        let mut disk = Cursor::new(vec![0u8; 16 * 1024 * 1024]);
        fatfs::format_volume(&mut disk, fatfs::FormatVolumeOptions::new()).unwrap();
        fatfs::FileSystem::new(disk, fatfs::FsOptions::new()).unwrap()
    }

    #[test]
    fn the_fat_scan_lists_content_sizes_archive_bits_empty_folders_and_placeholders() {
        let fs = fat();
        let body: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let id: String = Sha256::digest(&body)[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        {
            let contents = fs.root_dir().create_dir("Contents").unwrap();
            let placeholders = contents.create_dir("placehld").unwrap();
            placeholders.create_file("pending").unwrap();
            // Empty directories (what the console leaves after a move) are harmless and not counted.
            let hash = placeholders.create_dir("0000001A").unwrap();
            hash.create_dir("00112233445566778899aabbccddeeff.nca")
                .unwrap();
            placeholders.create_dir("0000002B").unwrap();
            let registered = contents.create_dir("registered").unwrap();
            registered.create_dir("000000AA").unwrap();
            let folder = registered.create_dir("000000BB").unwrap();
            let nca = folder.create_dir(&format!("{id}.nca")).unwrap();
            nca.create_file("00")
                .unwrap()
                .write_all(&body[..50_000])
                .unwrap();
            nca.create_file("01")
                .unwrap()
                .write_all(&body[50_000..])
                .unwrap();
        }
        let scan = scan_registered(&fs).unwrap();
        assert_eq!(scan.files.len(), 1);
        assert_eq!(scan.files[0].bytes, 70_000);
        assert_eq!(scan.files[0].id, id);
        assert_eq!(
            scan.files[0].archive_bit,
            Some(false),
            "a fresh folder has no archive bit"
        );
        assert_eq!(scan.empty_folders, vec!["000000AA"]);
        assert_eq!(scan.placeholders, 1);
        // Verification hashes the chunks in order and accepts the matching file.
        let (bad, checked) = verify_registered(&fs, &scan, 10).unwrap();
        assert_eq!((bad.len(), checked), (0, 1));
        // A flipped byte is caught.
        {
            let nca = fs
                .root_dir()
                .open_dir(&format!("Contents/registered/000000BB/{id}.nca"))
                .unwrap();
            let mut part = nca.open_file("01").unwrap();
            part.write_all(&[0xAB]).unwrap();
        }
        let (bad, _) = verify_registered(&fs, &scan, 10).unwrap();
        assert_eq!(bad, vec![id]);
    }

    /// The state the failed console move of Pokemon Quest left behind (lab round 7): the base is
    /// recorded on the card and copied there, but the console list still has it and the update and
    /// extra content never moved.
    fn half_moved_inputs() -> HealthInputs {
        let mut inventory = inventory();
        inventory.apps[0].records[0].storage = "sd card".into();
        inventory.unreferenced_content_meta = vec!["0100000000001000 v0 (application)".into()];
        HealthInputs {
            inventory,
            console_scan: Some(ContentScan {
                files: vec![
                    file("a1", "0000000A", 1000),
                    file("a2", "0000000B", 500),
                    file("b1", "0000000C", 300),
                    file("c1", "0000000D", 50),
                ],
                ..Default::default()
            }),
            card_scan: Some(ContentScan {
                files: vec![
                    file("a1", "0000000A", 1000),
                    file("a2", "0000000B", 500),
                    file("d1", "0000000E", 4000),
                ],
                ..Default::default()
            }),
            index_flags: BTreeMap::from([(0x0100000000001000u64, 0xc)]),
            card_token_ok: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn a_half_moved_game_is_detected_with_its_evidence_and_two_repair_plans() {
        let inputs = half_moved_inputs();
        let halves = detect_half_moves(&inputs);
        assert_eq!(halves.len(), 1, "only the moved game: {halves:?}");
        let half = &halves[0];
        assert_eq!(half.application_id, "0100000000001000");
        assert_eq!((half.from, half.to), ("console storage", "memory card"));
        let text = half.evidence.join(" | ");
        assert!(text.contains("content list still has it"), "{text}");
        assert!(text.contains("also on the console storage"), "{text}");
        assert!(text.contains("different places"), "{text}");
        assert!(text.contains("0xc"), "{text}");
        let report = analyze(&inputs);
        assert!(codes(&report).contains(&"half_moved_game"));
        assert_eq!(report.overall, "problem");
        assert_eq!(report.repairs.len(), 2);
        let back = report
            .repairs
            .iter()
            .find(|r| r.direction == RepairDirection::RollBack)
            .unwrap();
        assert!(back.safe, "only exact duplicates are deleted");
        assert_eq!((back.from, back.to), ("console storage", "memory card"));
        let steps: Vec<&str> = back.steps.iter().map(|s| s.description.as_str()).collect();
        assert!(
            steps
                .iter()
                .any(|s| s.contains("delete the 2 duplicate game file(s) from the memory card")),
            "{steps:?}"
        );
        assert!(
            steps
                .iter()
                .any(|s| s.contains("point 1 game part(s) back at the console storage"))
        );
        assert_eq!(
            back.bytes_involved, 0,
            "the console storage already holds every file: nothing to restore"
        );
        assert!(
            back.steps.iter().all(|s| !s.lab_verified),
            "no rollback step is lab-verified"
        );
        let forward = report
            .repairs
            .iter()
            .find(|r| r.direction == RepairDirection::RollForward)
            .unwrap();
        assert!(
            forward.steps.iter().all(|s| s.lab_verified),
            "finishing a move runs the console's own, observed steps"
        );
        assert!(forward.notes.is_empty());
        // The finding itself obeys the plain-language rule (also checked for every other finding).
        let finding = report
            .findings
            .iter()
            .find(|f| f.code == "half_moved_game")
            .unwrap();
        assert!(finding.still_safe.contains("save data"));
    }

    #[test]
    fn healthy_and_completed_moves_are_not_flagged() {
        // A normal card: nothing half moved.
        assert!(detect_half_moves(&healthy_inputs()).is_empty());
        // A finished card -> console move of a base-only game (Big Pharma): recorded on the console,
        // files on the console only, SD copy gone.
        let mut inputs = healthy_inputs();
        inputs.inventory.apps[1].records[0].storage = "built-in user".into();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("d1", "0000000E", 4000));
        inputs.card_scan.as_mut().unwrap().files.clear();
        inputs.index_flags.insert(0x0100000000003000, 0xf);
        assert!(detect_half_moves(&inputs).is_empty());
        // The 0xc flag alone (healthy, launched games show it too) proves nothing.
        let mut inputs = healthy_inputs();
        inputs.index_flags.insert(0x0100000000001000, 0xc);
        assert!(detect_half_moves(&inputs).is_empty());
    }

    #[test]
    fn a_move_that_flipped_the_record_but_left_both_copies_rolls_forward_with_the_console_steps() {
        let mut inputs = healthy_inputs();
        // Big Pharma stuck after the record flip: recorded on the console, files on both.
        inputs.inventory.apps[1].records[0].storage = "built-in user".into();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("d1", "0000000E", 4000));
        let halves = detect_half_moves(&inputs);
        assert_eq!(halves.len(), 1);
        assert_eq!(
            (halves[0].from, halves[0].to),
            ("memory card", "console storage")
        );
        let forward = repair_plan(&inputs, &halves[0], RepairDirection::RollForward).unwrap();
        assert!(
            forward.steps.iter().all(|s| s.lab_verified),
            "finishing a move uses the console's own steps"
        );
        let back = repair_plan(&inputs, &halves[0], RepairDirection::RollBack).unwrap();
        assert!(
            back.steps.iter().any(|s| s
                .description
                .contains("delete the 1 duplicate game file(s) from the console storage")),
            "{:?}",
            back.steps
        );
    }

    #[test]
    fn the_two_ways_out_of_a_half_move_are_named_by_where_the_game_ends_up() {
        let mut inputs = healthy_inputs();
        inputs.inventory.apps[1].records[0].storage = "built-in user".into();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .push(file("d1", "0000000E", 4000));
        let halves = detect_half_moves(&inputs);
        let half = &halves[0];
        // Recorded on the console, a copy still on the card.
        assert_eq!(
            half.choice_name(RepairDirection::RollForward),
            "keep-on-console"
        );
        assert_eq!(
            half.choice_name(RepairDirection::RollBack),
            "finish-move-to-card"
        );
        assert_eq!(
            parse_repair_choice(half, "keep-on-console"),
            Ok(RepairDirection::RollForward)
        );
        assert_eq!(
            parse_repair_choice(half, " Finish-Move-To-Card "),
            Ok(RepairDirection::RollBack)
        );
        // The old technical words still work.
        assert_eq!(
            parse_repair_choice(half, "forward"),
            Ok(RepairDirection::RollForward)
        );
        assert_eq!(
            parse_repair_choice(half, "back"),
            Ok(RepairDirection::RollBack)
        );
        // A plain name for the opposite state is refused and the two that fit are named.
        for wrong in ["keep-on-card", "finish-move-to-console"] {
            let message = parse_repair_choice(half, wrong).unwrap_err();
            assert!(
                message.contains("keep-on-console") && message.contains("finish-move-to-card"),
                "{message}"
            );
        }
        assert!(
            parse_repair_choice(half, "roll-back")
                .unwrap_err()
                .contains("not one of the choices")
        );

        // The plans carry the name, the outcome and a sentence the person can read.
        let forward = repair_plan(&inputs, half, RepairDirection::RollForward).unwrap();
        assert_eq!(forward.choice, "keep-on-console");
        assert_eq!(forward.ends_on, "console storage");
        assert!(
            forward
                .summary
                .starts_with("Keep the game on the console storage")
        );
        let back = repair_plan(&inputs, half, RepairDirection::RollBack).unwrap();
        assert_eq!(back.choice, "finish-move-to-card");
        assert_eq!(back.ends_on, "memory card");
        assert!(
            back.summary
                .contains("Finish moving the game to the memory card")
        );

        // The health check says it cannot know which way the move was heading and offers both.
        let report = analyze(&inputs);
        let finding = report
            .findings
            .iter()
            .find(|f| f.code == "half_moved_game")
            .unwrap();
        assert!(
            finding
                .what_to_do
                .contains("cannot tell which way the move was heading")
        );
        assert!(!finding.what_to_do.contains("Put it back"));
        let listed = finding.details.join("\n");
        assert!(listed.contains("keep-on-console") && listed.contains("finish-move-to-card"));
    }

    #[test]
    fn the_opposite_state_gets_the_opposite_names() {
        let half = HalfMove {
            application_id: "0100000000002000".into(),
            evidence: Vec::new(),
            from: "console storage",
            to: "memory card",
        };
        assert_eq!(
            half.choice_name(RepairDirection::RollForward),
            "keep-on-card"
        );
        assert_eq!(
            half.choice_name(RepairDirection::RollBack),
            "finish-move-to-console"
        );
        assert_eq!(
            parse_repair_choice(&half, "finish-move-to-console"),
            Ok(RepairDirection::RollBack)
        );
        assert!(parse_repair_choice(&half, "keep-on-console").is_err());
    }

    #[test]
    fn nothing_is_offered_when_the_source_no_longer_holds_the_whole_game() {
        let mut inputs = half_moved_inputs();
        inputs
            .console_scan
            .as_mut()
            .unwrap()
            .files
            .retain(|f| f.id != "b1"); // the update is gone too
        inputs
            .card_scan
            .as_mut()
            .unwrap()
            .files
            .retain(|f| f.id != "a1"); // and the base copy is partial
        let halves = detect_half_moves(&inputs);
        assert_eq!(halves.len(), 1);
        assert!(repair_plan(&inputs, &halves[0], RepairDirection::RollBack).is_none());
        assert!(repair_plan(&inputs, &halves[0], RepairDirection::RollForward).is_none());
    }

    /// What the failed console move of Pokemon Quest really left (read off the card): the base's NCAs
    /// are on the memory card; on the console storage one of them is only an EMPTY folder and one is
    /// still whole; the update and the extra content never moved.
    fn quest_failure_inputs() -> HealthInputs {
        let mut inputs = half_moved_inputs();
        let console = inputs.console_scan.as_mut().unwrap();
        let emptied = console.files.iter_mut().find(|f| f.id == "a2").unwrap();
        emptied.bytes = 0;
        emptied.readable = false;
        inputs
    }

    #[test]
    fn empty_folders_left_by_a_failed_move_count_as_missing_and_the_repair_restores_them_from_the_other_copy()
     {
        let inputs = quest_failure_inputs();
        let halves = detect_half_moves(&inputs);
        assert_eq!(halves.len(), 1);
        let text = halves[0].evidence.join(" | ");
        assert!(
            text.contains("empty folder(s) on the console storage"),
            "{text}"
        );
        assert_eq!(
            (halves[0].from, halves[0].to),
            ("console storage", "memory card")
        );
        // Put it back: the one emptied file is restored from the card copy, then the card copies go.
        let back = repair_plan(&inputs, &halves[0], RepairDirection::RollBack).unwrap();
        let text: Vec<&str> = back.steps.iter().map(|s| s.description.as_str()).collect();
        assert!(
            text[0].contains("copy 1 game file(s) that are missing from the console storage back from the memory card copy"),
            "{text:?}"
        );
        assert!(
            text.iter()
                .any(|s| s.contains("delete the 2 duplicate game file(s) from the memory card"))
        );
        assert_eq!(
            back.bytes_involved, 500,
            "only the emptied file is restored"
        );
        // Finish it: the update and the extra content are copied to the card.
        let forward = repair_plan(&inputs, &halves[0], RepairDirection::RollForward).unwrap();
        assert!(
            forward.steps[0]
                .description
                .contains("copy 2 missing game file(s) to the memory card")
        );
        assert_eq!(forward.bytes_involved, 350);
        assert!(
            forward.steps.iter().all(|s| s.lab_verified),
            "finishing a move runs the console's own steps"
        );
        // If the emptied file exists nowhere else, nothing can be repaired from this card.
        let mut lost = quest_failure_inputs();
        lost.card_scan
            .as_mut()
            .unwrap()
            .files
            .retain(|f| f.id != "a2");
        let halves = detect_half_moves(&lost);
        assert!(repair_plan(&lost, &halves[0], RepairDirection::RollBack).is_none());
        // The emptied folder makes the game count as broken (its files are not really there).
        let report = analyze(&inputs);
        let found = codes(&report);
        assert!(found.contains(&"half_moved_game"), "{found:?}");
        assert!(
            !found.contains(&"leftover_files") && !found.contains(&"duplicate_content"),
            "a half-moved game is reported once, as such: {found:?}"
        );
    }

    #[test]
    fn archived_games_are_one_info_note_and_never_a_problem() {
        // Two archived games recorded on the memory card: no content, not in the card's database.
        let mut inputs = healthy_inputs();
        for (id, version) in [("0100000000005000", 0), ("0100000000006000", 0)] {
            let mut hollow = record(id, "application", "sd card", &[]);
            hollow.in_content_db = Some(false);
            hollow.version = version;
            inputs.inventory.apps.push(App {
                application_id: id.into(),
                registered_at: 1,
                listed_version: None,
                required_version: None,
                records: vec![hollow],
            });
        }
        let report = analyze(&inputs);
        let found = codes(&report);
        assert!(found.contains(&"archived_games"), "{found:?}");
        assert!(
            !found.contains(&"unlisted_games")
                && !found.contains(&"games_on_other_card")
                && !found.contains(&"broken_games"),
            "{found:?}"
        );
        assert_eq!(report.overall, "good", "{found:?}");
        let finding = report
            .findings
            .iter()
            .find(|f| f.code == "archived_games")
            .unwrap();
        assert_eq!(finding.severity, Severity::Info);
        assert!(finding.what_happened.starts_with("2 game(s) are archived"));
        // The finding carries its fix: the leftover entries' application ids, 16 hex digits each.
        assert_eq!(
            (finding.fix_kind, finding.fix_count),
            (Some("archived_entries"), Some(2))
        );
        assert_eq!(finding.fix_ids.len(), 2);
        assert!(
            finding
                .fix_ids
                .iter()
                .all(|id| id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()))
        );
        // They take no room and are not offered for removal advice.
        assert!(
            report
                .space_map
                .iter()
                .all(|e| e.application_id != "0100000000005000")
        );
    }

    #[test]
    fn an_archived_update_of_an_installed_game_is_one_info_note_but_missing_files_still_are_a_problem()
     {
        let mut inputs = healthy_inputs();
        // The memory-card game lost only its update: recorded, hollow.
        let mut update = record("0100000000003800", "patch", "sd card", &[]);
        update.in_content_db = Some(false);
        inputs.inventory.apps[1].records.push(update);
        let report = analyze(&inputs);
        let found = codes(&report);
        assert!(found.contains(&"archived_parts"), "{found:?}");
        assert!(
            !found.contains(&"unlisted_games")
                && !found.contains(&"games_on_other_card")
                && !found.contains(&"broken_games"),
            "{found:?}"
        );
        assert_eq!(report.overall, "good", "{found:?}");
        // A game whose listed files are missing from the card is still a problem.
        let mut broken = healthy_inputs();
        broken.card_scan.as_mut().unwrap().files.clear();
        let found = codes(&analyze(&broken));
        assert!(found.contains(&"broken_games"), "{found:?}");
    }

    #[test]
    fn games_recorded_on_a_card_this_card_does_not_have_are_info_not_a_problem() {
        // A clone: the records say "memory card" but this card's database and files lack them.
        let mut inputs = healthy_inputs();
        inputs.card_scan.as_mut().unwrap().files.clear();
        inputs.inventory.apps[1].records[0].in_content_db = Some(false);
        inputs.inventory.warnings = vec![
            "0100000000003000 v0 (application) is recorded for application 0100000000003000 but missing from the sd card content database".into(),
        ];
        let report = analyze(&inputs);
        let found = codes(&report);
        assert!(found.contains(&"games_on_other_card"), "{found:?}");
        assert!(
            !found.contains(&"unlisted_games") && !found.contains(&"records_disagree"),
            "{found:?}"
        );
        assert_eq!(report.overall, "good");
        // But a card that HAS the files while its database lacks the game is still a problem.
        let mut real = healthy_inputs();
        real.inventory.apps[1].records[0].in_content_db = Some(false);
        assert!(codes(&analyze(&real)).contains(&"unlisted_games"));
    }

    #[test]
    fn impossible_sizes_are_left_out_of_totals_and_unreadable_files_are_reported() {
        let mut inputs = healthy_inputs();
        inputs.inventory.apps[1].records[0].contents[0].size = 54_975_581_392_384;
        inputs.card_scan.as_mut().unwrap().files.push(ContentFile {
            id: "ee".into(),
            folder: "000000EE".into(),
            bytes: 4096,
            archive_bit: None,
            readable: false,
        });
        let report = analyze(&inputs);
        let found = codes(&report);
        assert!(
            found.contains(&"odd_sizes") && found.contains(&"unreadable_files"),
            "{found:?}"
        );
        let card = report
            .storage
            .iter()
            .find(|s| s.storage == "memory card")
            .unwrap();
        assert_eq!(card.games_bytes, 0, "the impossible size is not summed");
        assert!(report.space_map.iter().all(|e| e.total_bytes < (1 << 40)));
    }

    #[test]
    fn only_placeholder_files_count_not_empty_directories_on_the_card() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-placehld-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("0000001A/00112233.nca")).unwrap();
        std::fs::create_dir_all(root.join("0000002B")).unwrap();
        assert_eq!(count_files_below(&root, 0), 0, "empty directories only");
        std::fs::write(root.join("0000001A/00112233.nca/00"), b"half").unwrap();
        assert_eq!(count_files_below(&root, 0), 1, "an unfinished file counts");
        assert_eq!(count_files_below(&root.join("missing"), 0), 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}
