// ./src-tauri/src/core/carecontent.rs
//! Content-proven currency of the apps on a card: is an app current because its files are byte-identical to the newest package, whatever its own version label says?
//! Operational Notes: version labels inside app files are not trustworthy (a program's NACP may never be bumped, the store and the file may count
//! in different schemes: `1.0.14` against `1.14`, or `2.0.0` inside a `2.0.1` package). The files decide. When the plan stages a package it records
//! the list of the package's files with their SHA-256 in `care-packages.json` (key `id@version`, in the cache folder). Later, with no download at all,
//! this module compares that list with the card: every program file must be there and equal, every settings file must exist (a settings file that
//! differs is the person's and counts as fine: it is kept, see `carestage::decide`). The same list says which files belong to which package, so a file
//! that is part of an installed package is never shown as a second, unknown app. Reads the card; writes only the cache file.
use super::cardrecord::{self, FullRecord};
use super::care::{self, CardStatus};
use super::careapps::{AppCounts, AppItem, AppReason, is_payload_path};
use super::carestage::{self, Decision, Facts, ItemFile, NroIdentity, StageMove};
use super::carewrite;
use super::catalog::VersionOrder;
use super::nro_scanner;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const MAX_PACKAGES: usize = 400;

/// One file of a package.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub mode: String,
}

/// What is known about the files of one package version.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageFiles {
    pub files: Vec<ManifestFile>,
    /// The real sizes of the downloads that hold these files (the main file, then each extra); empty when not known.
    #[serde(default)]
    pub download_sizes: Vec<u64>,
    /// The name and author inside each `.nro` and `.ovl` of the package, by lower case path: the proof that an old program file at another
    /// place is the same app (`plan_move`). Empty for a list remembered before this was kept.
    #[serde(default)]
    pub identities: BTreeMap<String, NroIdentity>,
}

/// The remembered package file lists.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PackageCache {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub packages: BTreeMap<String, PackageFiles>,
}

/// `id@version` in lower case, without a leading `v`.
pub fn key(id: &str, version: &str) -> String {
    let v = version.trim();
    let v = v
        .strip_prefix(['v', 'V'])
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(v);
    format!("{}@{}", id.to_ascii_lowercase(), v.to_ascii_lowercase())
}

impl PackageCache {
    /// A missing or damaged file is an empty cache.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Self>(&t).ok())
            .filter(|c| c.version == 1)
            .map(|mut cache| {
                cache.move_payloads_home();
                cache
            })
            .unwrap_or(Self {
                version: 1,
                packages: BTreeMap::new(),
            })
    }

    /// A list remembered before an app's loose `.bin` was put in `bootloader/payloads/` (see `carestage::app_payload_home`) names it at the card's
    /// top level: the same file is listed at the place it is put now, so the lists and the plan agree. Atmosphere, Hekate and the firmware keep
    /// their own layouts.
    fn move_payloads_home(&mut self) {
        for (key, package) in self.packages.iter_mut() {
            let id = key.split('@').next().unwrap_or_default();
            if matches!(id, "atmosphere" | "hekate") || id == super::carefirmware::ITEM_ID {
                continue;
            }
            if !carestage::is_payload_package(package.files.iter().map(|f| f.path.as_str())) {
                continue;
            }
            for file in &mut package.files {
                if let Some(home) = carestage::app_payload_home(&file.path) {
                    file.path = home;
                }
            }
        }
    }

    pub fn save(&self, path: &Path) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = super::utils::atomic_write(path, text.as_bytes());
        }
    }

    pub fn get(&self, id: &str, version: &str) -> Option<&PackageFiles> {
        self.packages.get(&key(id, version))
    }

    pub fn put(
        &mut self,
        id: &str,
        version: &str,
        files: Vec<ManifestFile>,
        download_sizes: Vec<u64>,
    ) {
        while self.packages.len() >= MAX_PACKAGES {
            let Some(first) = self.packages.keys().next().cloned() else {
                break;
            };
            self.packages.remove(&first);
        }
        self.version = 1;
        self.packages.insert(
            key(id, version),
            PackageFiles {
                files,
                download_sizes,
                identities: BTreeMap::new(),
            },
        );
    }

    /// Remembers the names inside the package's program files (the package must be remembered already).
    pub fn put_identities(
        &mut self,
        id: &str,
        version: &str,
        identities: BTreeMap<String, NroIdentity>,
    ) {
        if let Some(package) = self.packages.get_mut(&key(id, version)) {
            package.identities = identities;
        }
    }
}

/// The package's files out of a staged item's report (everything but the removals).
pub fn files_of(report_files: &[ItemFile]) -> Vec<ManifestFile> {
    report_files
        .iter()
        .filter(|f| f.action != "remove")
        .map(|f| ManifestFile {
            path: f.path.clone(),
            sha256: f.sha256.clone(),
            size: f.size,
            mode: f.mode.clone(),
        })
        .collect()
}

/// What a package would change on a card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Every file that would be added or replaced, in order: `(path, "create" | "replace")`.
    pub changes: Vec<(String, &'static str)>,
    /// How many of the package's files are on the card at all (same, kept or different). Zero means the package is not what is installed:
    /// the app lives somewhere else, and "updating" it would only add a second copy.
    pub overlap: usize,
    /// Program files the card has in a different build that nothing proves older: kept as they are.
    pub kept_builds: Vec<String>,
}

impl Verdict {
    /// The card already has everything this package would put there.
    pub fn identical(&self) -> bool {
        self.changes.is_empty()
    }
}

/// The install record's checksum for `path` of item `id` (what this app put there before), if any.
pub fn recorded_sha(record: &FullRecord, id: &str, path: &str) -> Option<String> {
    record
        .record
        .as_ref()
        .and_then(|r| r.items.get(id))
        .and_then(|e| e.files.iter().find(|f| f.path.eq_ignore_ascii_case(path)))
        .and_then(|f| f.sha256.clone())
}

/// Whether the record lists files for item `id`, and whether `path` is one of them.
fn record_listing(record: &FullRecord, id: &str, path: &str) -> (bool, bool) {
    let entry = record.record.as_ref().and_then(|r| r.items.get(id));
    match entry {
        Some(e) if !e.files.is_empty() => (
            true,
            e.files.iter().any(|f| f.path.eq_ignore_ascii_case(path)),
        ),
        _ => (false, false),
    }
}

/// Why an app that lives somewhere else than its newest package puts it cannot be moved: the three plain parts are made from this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveRefusal {
    /// `no_file` (nothing on the card is the app's program file), `not_a_program` (the file is not an NRO or an overlay), `no_match` (the package
    /// has no program file with that name), `unproven` (the file's own name does not prove it is this app), `shared` (another app's record
    /// lists it), `unreadable`, `kip_swap` (a chosen replacement would put a Hekate `.kip` in an Atmosphere module's place).
    pub code: &'static str,
    /// What was found, in plain words.
    pub detail: String,
}

fn refusal(code: &'static str, detail: impl Into<String>) -> MoveRefusal {
    MoveRefusal {
        code,
        detail: detail.into(),
    }
}

/// Why a Homebrew App Store package cannot stand for a catalogue entry that is a background module (it has `title_ids`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreMisfit {
    /// The package starts the module a different way: a `.kip` that Hekate loads from its boot list, not an Atmosphere module.
    pub kip: bool,
    /// The files the package puts in `atmosphere/contents/` (their folders), empty when it puts none.
    pub other_modules: Vec<String>,
    /// What was found, in plain words.
    pub detail: String,
}

fn under_module_folder(path: &str, title_id: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with(&format!(
        "atmosphere/contents/{}/",
        title_id.to_ascii_lowercase()
    ))
}

/// The identity test of a store package for a catalogue entry: an entry with `title_ids` is a background module that Atmosphere starts from
/// `atmosphere/contents/<title id>/`, so a store package may only stand for it when it ships files there for one of those ids. A package
/// that ships its module another way (a Hekate `.kip`, or no module folder at all) is a different packaging of something else, never the
/// newest version of this one. An entry with no `title_ids` has nothing to test and always fits.
pub fn store_package_fit(title_ids: &[String], files: &[ManifestFile]) -> Result<(), StoreMisfit> {
    if title_ids.is_empty() || files.is_empty() {
        return Ok(());
    }
    if title_ids
        .iter()
        .any(|tid| files.iter().any(|f| under_module_folder(&f.path, tid)))
    {
        return Ok(());
    }
    let kip = files
        .iter()
        .any(|f| f.path.to_ascii_lowercase().ends_with(".kip"));
    let mut other_modules: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let lower = f.path.to_ascii_lowercase();
            let rest = lower.strip_prefix("atmosphere/contents/")?;
            rest.split('/').next().map(str::to_string)
        })
        .collect();
    other_modules.sort();
    other_modules.dedup();
    let wanted = title_ids.join(", ");
    Err(StoreMisfit {
        kip,
        detail: if kip {
            format!(
                "the package is a .kip that Hekate loads from its boot list, and it puts nothing in atmosphere/contents/ for {wanted}"
            )
        } else {
            format!("the package puts no file in atmosphere/contents/ for {wanted}")
        },
        other_modules,
    })
}

/// A `.kip` package would replace an Atmosphere module: the old files are in `atmosphere/contents/<title id>/` and the package starts its program
/// from a Hekate `.kip` without shipping that module folder. It installs a different way that only runs when that Hekate entry is booted, so it is
/// never put in the module's place, whatever the person chose.
fn is_kip_swap(package: &PackageFiles, old_files: &[String]) -> bool {
    let has_kip = package
        .files
        .iter()
        .any(|f| f.path.to_ascii_lowercase().ends_with(".kip"));
    has_kip
        && old_files.iter().any(|old| {
            let lower = old.to_ascii_lowercase();
            lower
                .strip_prefix("atmosphere/contents/")
                .and_then(|rest| rest.split('/').next())
                .is_some_and(|tid| {
                    !package
                        .files
                        .iter()
                        .any(|f| under_module_folder(&f.path, tid))
                })
        })
}

fn name_tokens(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|t| t.len() >= 3)
        .collect()
}

/// Whether two NACPs name the same app: the same title (letters and digits only, any case), and authors that share a name when both say one.
fn same_app(old: &NroIdentity, new: &NroIdentity) -> bool {
    let (Some(a), Some(b)) = (&old.title, &new.title) else {
        return false;
    };
    if super::catalog::squash(a) != super::catalog::squash(b)
        || super::catalog::squash(a).is_empty()
    {
        return false;
    }
    match (&old.author, &new.author) {
        (Some(x), Some(y)) => !name_tokens(x).is_disjoint(&name_tokens(y)),
        _ => true,
    }
}

fn file_name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// An installed app whose newest package puts its files somewhere else (none of them is on the card): is the app's one program file on the
/// card provably the same app, so the update can MOVE it (install the package where it belongs, then remove that one old file)?
/// `installed_path` is the file the card scan detected the app from. The rule, all of it required:
/// 1. it is an `.nro` or `.ovl` below `switch/`, a plain file, outside the app's own folders and the places this app never removes from;
/// 2. the package has exactly one program file of the same kind with the same file name (case does not matter);
/// 3. no other app's record lists it;
/// 4. it is proven to be this app: the install record names it with the checksum the card has now, or the name and author inside the file (its
///    NACP) match the package's own program file.
///
/// Reads the card only. Nothing but this one file is ever named for removal.
pub fn plan_move(
    root: &Path,
    id: &str,
    installed_path: Option<&str>,
    package: &PackageFiles,
    record: &FullRecord,
) -> Result<StageMove, MoveRefusal> {
    let Some(path) = installed_path else {
        return Err(refusal(
            "no_file",
            "this app was found by its record or a background module, not by a program file that could be moved",
        ));
    };
    let lower = path.to_ascii_lowercase();
    let kind = if lower.ends_with(".nro") {
        ".nro"
    } else if lower.ends_with(".ovl") {
        ".ovl"
    } else if super::careapps::is_payload_path(path) {
        return Err(refusal(
            "not_a_program",
            format!("{path} is a boot payload, which has no name inside it to compare"),
        ));
    } else {
        return Err(refusal(
            "not_a_program",
            format!("{path} is not an app file (.nro) or an overlay (.ovl)"),
        ));
    };
    if !lower.starts_with("switch/") || carestage::clean_up_protected(&lower) {
        return Err(refusal(
            "not_a_program",
            format!("{path} is not in a place where this app moves files"),
        ));
    }
    let wanted = file_name_of(&lower).to_string();
    let same_name: Vec<&ManifestFile> = package
        .files
        .iter()
        .filter(|f| {
            let name = file_name_of(&f.path).to_ascii_lowercase();
            name == wanted
                && name.ends_with(kind)
                && f.path.to_ascii_lowercase().starts_with("switch/")
        })
        .collect();
    let target = match same_name.as_slice() {
        [one] => *one,
        [] => {
            return Err(refusal(
                "no_match",
                format!(
                    "the newest package has no program file named {}",
                    file_name_of(path)
                ),
            ));
        }
        _ => {
            return Err(refusal(
                "no_match",
                format!(
                    "the newest package has more than one file named {}",
                    file_name_of(path)
                ),
            ));
        }
    };
    let blob = match carewrite::file_state(root, path) {
        Ok(Some(blob)) => blob,
        Ok(None) => {
            return Err(refusal(
                "unreadable",
                format!("{path} is no longer on the card"),
            ));
        }
        Err(e) => return Err(refusal("unreadable", e)),
    };
    if let Some(items) = record.record.as_ref().map(|r| &r.items)
        && items.iter().any(|(other, entry)| {
            other != id
                && entry
                    .files
                    .iter()
                    .any(|f| f.path.eq_ignore_ascii_case(path))
        })
    {
        return Err(refusal(
            "shared",
            format!("another app's record lists {path} as its own"),
        ));
    }
    let recorded = recorded_sha(record, id, path);
    if recorded
        .as_deref()
        .is_some_and(|r| r.eq_ignore_ascii_case(&blob.sha256))
    {
        return Ok(StageMove {
            from: path.to_string(),
            to: target.path.clone(),
            proof: "record".to_string(),
            why: "This app's own record of the card says it put exactly this file there."
                .to_string(),
            old_sha256: blob.sha256,
            old_size: blob.size,
        });
    }
    let old = nro_scanner::read_nro(&root.join(path), false).map_err(|_| {
        refusal(
            "unproven",
            format!(
                "the name inside {path} could not be read, so it cannot be shown to be this app"
            ),
        )
    })?;
    let old = NroIdentity {
        title: old.title,
        author: old.author,
    };
    let new = package
        .identities
        .get(&target.path.to_ascii_lowercase())
        .cloned()
        .unwrap_or_default();
    if !same_app(&old, &new) {
        return Err(refusal(
            "unproven",
            format!(
                "the name inside {path} ({}) is not the name inside the newest {} ({})",
                old.title.as_deref().unwrap_or("none"),
                file_name_of(&target.path),
                new.title.as_deref().unwrap_or("not known")
            ),
        ));
    }
    let title = old.title.clone().unwrap_or_default();
    Ok(StageMove {
        from: path.to_string(),
        to: target.path.clone(),
        proof: "nacp".to_string(),
        why: match &old.author {
            Some(author) => format!(
                "The name inside the old file ({title}, by {author}) is the name inside the new one."
            ),
            None => {
                format!("The name inside the old file ({title}) is the name inside the new one.")
            }
        },
        old_sha256: blob.sha256,
        old_size: blob.size,
    })
}

/// The most files of one module folder a chosen replacement names.
const MAX_CHOSEN_FILES: usize = 64;

/// An installed app whose newest package keeps its files somewhere else, where nothing proves the old file is this app (`plan_move` refused),
/// and the person CHOSE to use the newest build: the old files this app knows belong to the app are replaced, each saved first. They are the
/// program file the card scan found the app by (`installed_path`: an `.nro`, an `.ovl` or a boot payload) and the plain files of its background
/// module's own folder (`module_dirs`: `atmosphere/contents/<title id>`, only a title id that no other app of the list shares). Never a
/// settings or configuration file (`carestage::is_config_like`), never a place a clean-up protects, never a file another app's record lists
/// (then nothing is replaced at all), and a file that is not a plain readable file is a refusal. Reads the card only; every move carries the
/// old file's checksum and size, which the build checks again before anything is removed.
///
/// The error is `MoveRefusal` with `no_file` when the app has no file of its own to replace.
pub fn plan_chosen_replace(
    root: &Path,
    id: &str,
    installed_path: Option<&str>,
    module_dirs: &[String],
    package: &PackageFiles,
    record: &FullRecord,
) -> Result<Vec<StageMove>, MoveRefusal> {
    let mut candidates: Vec<String> = Vec::new();
    let spelled = |path: &str| match carewrite::resolve_existing(root, path) {
        carewrite::Resolved::Path(p) => Some(p),
        carewrite::Resolved::Ambiguous(_) => None,
    };
    if let Some(path) = installed_path.and_then(spelled) {
        candidates.push(path);
    }
    for dir in module_dirs {
        let Some(dir) = spelled(dir.as_str()) else {
            continue;
        };
        let walker = walkdir::WalkDir::new(root.join(&dir))
            .max_depth(4)
            .follow_links(false)
            .sort_by_file_name();
        for entry in walker.into_iter().filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(relative) = entry.path().strip_prefix(root) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if candidates.len() >= MAX_CHOSEN_FILES {
                break;
            }
            candidates.push(relative);
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    candidates.retain(|c| {
        let lower = c.to_ascii_lowercase();
        !carestage::clean_up_protected(&lower)
            && !carestage::is_config_like(&lower)
            && seen.insert(lower)
    });
    if candidates.is_empty() {
        return Err(refusal(
            "no_file",
            "no file on the card is one this app can show belongs to it (no program file and no module folder of its own)",
        ));
    }
    // Never an Atmosphere module for a Hekate `.kip` package: it starts a different way (only when that Hekate entry is booted), so whatever the
    // person chose, it is not "the newest build" of the module.
    if is_kip_swap(package, &candidates) {
        return Err(refusal(
            "kip_swap",
            "the newest package starts this a different way (a Hekate .kip) that does not start by itself, so it cannot take the place of the module Atmosphere starts",
        ));
    }
    // The package's own program file is what the old ones are replaced by (the first file that is not a setting, when it has no program file).
    let program = |f: &&ManifestFile| {
        let lower = f.path.to_ascii_lowercase();
        [".nro", ".ovl", ".kip", ".bin", ".nsp"]
            .iter()
            .any(|e| lower.ends_with(e))
    };
    let Some(target) = package
        .files
        .iter()
        .find(program)
        .or_else(|| package.files.first())
    else {
        return Err(refusal("no_match", "the newest package has no files"));
    };
    let mut moves = Vec::new();
    for path in candidates {
        if let Some(items) = record.record.as_ref().map(|r| &r.items)
            && items.iter().any(|(other, entry)| {
                other != id
                    && entry
                        .files
                        .iter()
                        .any(|f| f.path.eq_ignore_ascii_case(&path))
            })
        {
            return Err(refusal(
                "shared",
                format!("another app's record lists {path} as its own"),
            ));
        }
        let blob = match carewrite::file_state(root, &path) {
            Ok(Some(blob)) => blob,
            Ok(None) => continue,
            Err(e) => return Err(refusal("unreadable", e)),
        };
        moves.push(StageMove {
            why: format!(
                "You chose to use the newest build, so {path} is replaced: it is saved first and Undo puts it back."
            ),
            from: path,
            to: target.path.clone(),
            proof: "chosen".to_string(),
            old_sha256: blob.sha256,
            old_size: blob.size,
        });
    }
    if moves.is_empty() {
        return Err(refusal(
            "no_file",
            "the app's own files are no longer on the card",
        ));
    }
    Ok(moves)
}

/// Compares a package's files with the card, with no network: the rule is `carestage::decide`. `facts` says what is known about the whole
/// package (Atmosphere or Hekate, a version that proves the card's older, an update or a fresh install).
pub fn verdict(
    root: &Path,
    id: &str,
    files: &[ManifestFile],
    record: &FullRecord,
    facts: &Facts,
) -> Verdict {
    verdict_with(root, id, files, record, facts, &BTreeMap::new())
}

/// [`verdict`] with the files the card has byte for byte as an older version of the same app shipped them (`older_build_files`): each counts like
/// a file the install record proves untouched.
pub fn verdict_with(
    root: &Path,
    id: &str,
    files: &[ManifestFile],
    record: &FullRecord,
    facts: &Facts,
    proven_files: &BTreeMap<String, String>,
) -> Verdict {
    let mut changes = Vec::new();
    let mut kept_builds = Vec::new();
    let mut overlap = 0;
    for file in files {
        let path = match carewrite::resolve_existing(root, &file.path) {
            carewrite::Resolved::Path(p) => p,
            carewrite::Resolved::Ambiguous(_) => file.path.clone(),
        };
        let old = carewrite::file_state(root, &path).ok().flatten();
        let lower = path.to_ascii_lowercase();
        if old.is_some() {
            overlap += 1;
        }
        let recorded = recorded_sha(record, id, &path);
        let (record_has_item, in_record) = record_listing(record, id, &path);
        let facts = Facts {
            record_has_item,
            in_record,
            ..*facts
        };
        match carestage::decide(
            &lower,
            &file.mode,
            &file.sha256,
            old.as_ref().map(|o| o.sha256.as_str()),
            carestage::proof_sha(
                recorded.as_deref(),
                proven_files,
                &lower,
                old.as_ref().map(|o| o.sha256.as_str()),
            ),
            &facts,
        ) {
            Decision::Create => changes.push((file.path.clone(), "create")),
            Decision::Replace => changes.push((file.path.clone(), "replace")),
            Decision::KeepBuild => kept_builds.push(file.path.clone()),
            Decision::Same | Decision::Keep | Decision::Absent => {}
        }
    }
    Verdict {
        changes,
        overlap,
        kept_builds,
    }
}

/// What the card has at a package's paths, looked at once per path (hashing is the cost): the card's own spelling of the path is used, so a FAT
/// card's case-insensitive names match.
struct CardFiles<'a> {
    root: &'a Path,
    seen: HashMap<String, Option<carewrite::Blob>>,
}

impl<'a> CardFiles<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            seen: HashMap::new(),
        }
    }

    /// The plain file at `path`: None when it is not there, is not a plain readable file, or the card has two spellings of it.
    fn blob(&mut self, path: &str) -> Option<&carewrite::Blob> {
        let root = self.root;
        self.seen
            .entry(path.to_ascii_lowercase())
            .or_insert_with(|| {
                let rel = match carewrite::resolve_existing(root, path) {
                    carewrite::Resolved::Path(p) => p,
                    carewrite::Resolved::Ambiguous(_) => return None,
                };
                carewrite::file_state(root, &rel).ok().flatten()
            })
            .as_ref()
    }

    /// The card has this file, byte for byte.
    fn same(&mut self, file: &ManifestFile) -> bool {
        self.blob(&file.path)
            .is_some_and(|b| b.sha256.eq_ignore_ascii_case(&file.sha256))
    }
}

impl PackageCache {
    /// Every remembered version of one app's package: `(version, files)`, the version as written in the key (lower case).
    pub fn versions_of(&self, id: &str) -> Vec<(&str, &PackageFiles)> {
        let prefix = format!("{}@", id.to_ascii_lowercase());
        self.packages
            .iter()
            .filter_map(|(key, files)| Some((key.strip_prefix(&prefix)?, files)))
            .collect()
    }
}

/// The files of the package for `to` that the card has byte for byte as an OLDER remembered version of the same app shipped them: by lower case
/// path, the card's checksum. The same bytes are what an older release put there, so the card's copy is that release's own (the content proves the
/// version, whatever label the app carries), and they count like a file the install record proves untouched. Only program files that differ from
/// the package's copy and that the store does not say to keep (`G`); settings files are never listed.
pub fn older_build_files(
    root: &Path,
    id: &str,
    to: &str,
    files: &[ManifestFile],
    cache: &PackageCache,
) -> BTreeMap<String, String> {
    let older: Vec<&PackageFiles> = cache
        .versions_of(id)
        .into_iter()
        .filter(|(version, _)| super::catalog::compare_versions(version, to) == VersionOrder::Older)
        .map(|(_, package)| package)
        .collect();
    let mut proven = BTreeMap::new();
    if older.is_empty() {
        return proven;
    }
    let mut card = CardFiles::new(root);
    for file in files {
        let lower = file.path.to_ascii_lowercase();
        if file.mode == "G" || carestage::is_config_like(&lower) {
            continue;
        }
        let Some(have) = card.blob(&file.path).map(|b| b.sha256.clone()) else {
            continue;
        };
        if have.eq_ignore_ascii_case(&file.sha256) {
            continue;
        }
        let shipped_before = older.iter().any(|package| {
            package.files.iter().any(|f| {
                f.path.eq_ignore_ascii_case(&file.path) && f.sha256.eq_ignore_ascii_case(&have)
            })
        });
        if shipped_before {
            proven.insert(lower, have);
        }
    }
    proven
}

/// The status a bundled module gets when the card has the copy an older owner shipped and the owner's newest package ships a different one. Not
/// `behind`: the plan updates every `behind` app from the app's own package by default, which would put the stand-alone build of the module (for
/// the Overlay Loader, the stand-alone `nx-ovlloader`) over the copy the owner ships. `different` is only ever planned when the person asks for it.
const BUNDLED_OLDER_STATUS: &str = "different";

/// The version text to show for a remembered version: the app's own spelling when it is the newest one (keys are lower case).
fn shown_version(app: &AppItem, version: &str) -> String {
    match &app.latest {
        Some(latest) if key("", &latest.version) == key("", version) => latest.version.clone(),
        _ => version.to_string(),
    }
}

/// The sentence start that says how the app was found when its version is not readable.
fn unreadable_because(app: &AppItem) -> &'static str {
    if app
        .installed
        .as_ref()
        .is_some_and(|i| i.read_from == "title_id")
    {
        "is on the card as a background module, which has no version label to read"
    } else if app
        .installed
        .as_ref()
        .and_then(|i| i.path.as_deref())
        .is_some_and(is_payload_path)
    {
        "is on the card as a boot payload, which has no version label to read"
    } else {
        "is on the card, but its file does not say which version it is"
    }
}

/// The newest package this app has remembered for `app`: the one for the newest version the lists name when remembered, else the highest remembered.
fn newest_remembered<'c>(app: &AppItem, cache: &'c PackageCache) -> Option<&'c PackageFiles> {
    if let Some(latest) = &app.latest
        && let Some(package) = cache.get(&app.id, &latest.version)
    {
        return Some(package);
    }
    let mut best: Option<(&str, &PackageFiles)> = None;
    for (version, package) in cache.versions_of(&app.id) {
        best = match best {
            Some((b, _)) if super::catalog::compare_versions(version, b) != VersionOrder::Newer => {
                best
            }
            _ => Some((version, package)),
        };
    }
    best.map(|(_, package)| package)
}

/// The existing rule: the app's files against the newest package, when that one is remembered. An app whose files are all the newest package's is
/// current (its own label may say anything); one whose version cannot be ordered and whose files differ is behind.
fn judge_by_newest_package(
    app: &mut AppItem,
    root: &Path,
    cache: &PackageCache,
    record: &FullRecord,
    claimed: &mut HashSet<String>,
) {
    let Some(version) = app.latest.as_ref().map(|l| l.version.clone()) else {
        return;
    };
    let Some(package) = cache.get(&app.id, &version) else {
        return;
    };
    let present = app.installed.is_some();
    let have = app
        .installed
        .as_ref()
        .and_then(|i| i.version.clone())
        .unwrap_or_default();
    let facts = carestage::facts_of(
        "app",
        (!have.is_empty()).then_some(have.as_str()),
        &version,
        present,
    );
    let facts = Facts {
        trusted_version: app
            .installed
            .as_ref()
            .is_some_and(|i| carestage::trusted_version_source(i.read_from)),
        ..facts
    };
    let proven_files = if present {
        older_build_files(root, &app.id, &version, &package.files, cache)
    } else {
        BTreeMap::new()
    };
    let found = verdict_with(root, &app.id, &package.files, record, &facts, &proven_files);
    let on_card = found.overlap > 0;
    if present || found.identical() {
        claimed.extend(package.files.iter().map(|f| f.path.to_ascii_lowercase()));
    }
    if !present {
        return;
    }
    // None of its files on the card means it lives somewhere else: nothing here can call it current.
    let same = found.identical() && on_card;
    let other_build = same && !found.kept_builds.is_empty();
    match (app.status, same) {
        ("behind" | "different" | "version_unknown", true) if other_build => {
            app.status = "different";
            app.reason = AppReason {
                code: "different_build",
                message: format!(
                    "Your card has a different build of {} than the newest package, so it is kept as it is.",
                    app.name
                ),
            };
        }
        ("behind" | "different" | "version_unknown", true) => {
            // A boot payload has no label: its bytes are the newest package's, so the version is the newest one, read from its files.
            let payload = app.installed.as_ref().is_some_and(|i| {
                i.version.is_none() && i.path.as_deref().is_some_and(is_payload_path)
            });
            if payload && let Some(installed) = app.installed.as_mut() {
                installed.version = Some(version.clone());
                installed.read_from = "files";
            }
            app.status = "current";
            app.reason = AppReason {
                code: "files_identical",
                message: format!(
                    "{} matches the newest files exactly, so it is current{}.",
                    app.name,
                    if have.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " (the label inside its file says {have}, which is not the package's number)"
                        )
                    }
                ),
            };
        }
        ("different" | "version_unknown", false) if on_card && !found.identical() => {
            app.status = "behind";
            app.reason = AppReason {
                code: "files_differ",
                message: format!(
                    "{} differs from the newest files ({} would change), so an update is ready.",
                    app.name,
                    found.changes.len()
                ),
            };
        }
        _ => {}
    }
}

/// The package's one `.bin` is the file with this checksum (a boot payload app: every other file of the package is a script or a note).
fn package_payload_is(package: &PackageFiles, sha256: &str) -> bool {
    let mut bins = package
        .files
        .iter()
        .filter(|f| f.path.to_ascii_lowercase().ends_with(".bin"));
    matches!((bins.next(), bins.next()), (Some(only), None) if only.sha256.eq_ignore_ascii_case(sha256))
}

/// An installed app whose version label is unreadable, cannot be ordered, or is the only reason it looks behind: when every file of one remembered
/// package version is on the card byte for byte, that is the version it is (the highest, when several remembered versions are identical), and the
/// app is judged again against the newest. A version the card's own records state (`record`, `libget`) is never replaced, and a partial match proves
/// nothing.
fn adopt_version_by_content(app: &mut AppItem, cache: &PackageCache, card: &mut CardFiles) {
    let Some(installed) = app.installed.as_ref() else {
        return;
    };
    if !matches!(app.status, "version_unknown" | "different" | "behind")
        || !matches!(
            installed.read_from,
            "nro" | "title_id" | "file_name" | "toolbox"
        )
    {
        return;
    }
    // A boot payload is one `.bin` file: it is a package's when the card's copy is that package's `.bin` byte for byte, whatever the card calls it.
    let payload_sha = installed
        .path
        .as_deref()
        .filter(|p| is_payload_path(p))
        .and_then(|p| card.blob(p).map(|b| b.sha256.clone()));
    let mut best: Option<&str> = None;
    for (version, package) in cache.versions_of(&app.id) {
        let is_payload = payload_sha
            .as_deref()
            .is_some_and(|sha| package_payload_is(package, sha));
        if package.files.is_empty() || !(is_payload || package.files.iter().all(|f| card.same(f))) {
            continue;
        }
        best = match best {
            Some(b) if super::catalog::compare_versions(version, b) != VersionOrder::Newer => {
                Some(b)
            }
            _ => Some(version),
        };
    }
    let Some(version) = best.map(|v| shown_version(app, v)) else {
        return;
    };
    let label = installed.version.clone();
    // The file already says that version: nothing new was learned.
    if label
        .as_deref()
        .is_some_and(|l| super::catalog::compare_versions(l, &version) == VersionOrder::Same)
    {
        return;
    }
    if let Some(installed) = app.installed.as_mut() {
        installed.version = Some(version.clone());
        installed.read_from = "files";
    }
    let (status, mut reason) =
        super::careapps::judge(&app.name, app.installed.as_ref(), app.latest.as_ref());
    reason.message = format!(
        "{} The version comes from its files: every file matches version {version} exactly{}.",
        reason.message,
        label
            .map(|l| format!(" (the label inside its file says {l})"))
            .unwrap_or_default()
    );
    app.status = status;
    app.reason = reason;
}

/// A module that is part of another installed app: every file of its own newest package that the card has in another build is, byte for byte, a
/// file some remembered version of one other installed app ships (Ultrahand ships its own overlay loader at title id `420000000007E51A`). It
/// follows that app: `current` when that app's newest package ships the same files, [`BUNDLED_OLDER_STATUS`] when it ships a different copy. Returns
/// the changes `(index, status, reason)` to apply.
fn bundled_modules(
    items: &[AppItem],
    cache: &PackageCache,
    card: &mut CardFiles,
) -> Vec<(usize, &'static str, AppReason)> {
    let mut changes = Vec::new();
    for (i, app) in items.iter().enumerate() {
        if app.installed.is_none()
            || !matches!(app.status, "version_unknown" | "different" | "behind")
        {
            continue;
        }
        let Some(package) = app
            .latest
            .as_ref()
            .and_then(|l| cache.get(&app.id, &l.version))
        else {
            continue;
        };
        let mut own: Vec<(&ManifestFile, String)> = Vec::new();
        for file in &package.files {
            if let Some(blob) = card.blob(&file.path)
                && !blob.sha256.eq_ignore_ascii_case(&file.sha256)
            {
                own.push((file, blob.sha256.clone()));
            }
        }
        if own.is_empty() {
            continue;
        }
        let owner = items.iter().enumerate().find(|(j, other)| {
            *j != i
                && other.installed.is_some()
                && !matches!(other.status, "not_installed" | "by_hand")
                && {
                    let versions = cache.versions_of(&other.id);
                    own.iter().all(|(file, sha)| {
                        versions.iter().any(|(_, shipped)| {
                            shipped.files.iter().any(|f| {
                                f.path.eq_ignore_ascii_case(&file.path)
                                    && f.sha256.eq_ignore_ascii_case(sha)
                            })
                        })
                    })
                }
        });
        let Some((_, owner)) = owner else {
            continue;
        };
        let older = newest_remembered(owner, cache).is_some_and(|newest| {
            own.iter().any(|(file, sha)| {
                newest.files.iter().any(|f| {
                    f.path.eq_ignore_ascii_case(&file.path) && !f.sha256.eq_ignore_ascii_case(sha)
                })
            })
        });
        if older {
            changes.push((
                i,
                BUNDLED_OLDER_STATUS,
                AppReason {
                    code: "comes_with",
                    message: format!(
                        "{} comes with {} (the card has the copy an older {} shipped); updating {} updates it.",
                        app.name, owner.name, owner.name, owner.name
                    ),
                },
            ));
        } else {
            changes.push((
                i,
                "current",
                AppReason {
                    code: "comes_with",
                    message: format!(
                        "{} comes with {} (the same file{}), so it follows that app.",
                        app.name,
                        owner.name,
                        if own.len() == 1 { "" } else { "s" }
                    ),
                },
            ));
        }
    }
    changes
}

/// Says why a version that is still unreadable cannot be told, from what the remembered package lists and the card have.
fn explain_unreadable(app: &mut AppItem, cache: &PackageCache, card: &mut CardFiles) {
    if app.status != "version_unknown" || app.reason.code != "version_unreadable" {
        return;
    }
    let versions = cache.versions_of(&app.id);
    let mut any_on_card = false;
    for (_, package) in &versions {
        for file in &package.files {
            any_on_card |= card.blob(&file.path).is_some();
        }
    }
    let because = unreadable_because(app);
    let then = if versions.is_empty() {
        "and this app has no remembered list of the package's files to compare with yet"
    } else if any_on_card {
        "and its files match no single version of the package exactly (some were changed, added or taken away)"
    } else {
        "and none of the package's files are on the card to compare with"
    };
    app.reason.message = format!(
        "{} {because}, {then}, so its version cannot be told.",
        app.name
    );
}

/// The counts of a list of apps.
fn counts_of(items: &[AppItem]) -> AppCounts {
    let n = |states: &[&str]| items.iter().filter(|i| states.contains(&i.status)).count();
    AppCounts {
        current: n(&["current"]),
        behind: items
            .iter()
            .filter(|i| i.status == "behind" && !i.left_alone)
            .count(),
        not_installed: n(&["not_installed"]),
        unknown: n(&["different", "version_unknown", "latest_unknown"]),
        ahead: n(&["ahead"]),
        by_hand: n(&["by_hand"]),
        left_alone: items
            .iter()
            .filter(|i| i.status == "behind" && i.left_alone)
            .count(),
    }
}

/// Puts the content proof into a card's status: an app whose files are identical to the newest package is current (its own label may say
/// anything), an installed app whose version cannot be ordered and whose files differ is behind, an app whose version cannot be read but whose
/// files are all one remembered version's has that version, a module that is part of another app follows it, and a file that belongs to an
/// installed package (any remembered version) is not shown a second time as an app added by hand. Counts and the summary follow. Reads the card;
/// nothing else.
pub fn refine_apps(status: &mut CardStatus, root: &Path, cache: &PackageCache) {
    if status.apps.state != "ok" {
        return;
    }
    let record = cardrecord::read_full_record(root);
    refine_items(&mut status.apps.items, root, cache, &record);
    status.apps.counts = counts_of(&status.apps.items);
    status.summary = care::summarise(&status.card, &status.issues, &status.apps);
}

/// [`refine_apps`] for the list of apps alone.
fn refine_items(items: &mut Vec<AppItem>, root: &Path, cache: &PackageCache, record: &FullRecord) {
    let mut card = CardFiles::new(root);
    let mut claimed: HashSet<String> = HashSet::new();
    for app in items.iter_mut() {
        // Every remembered version of an installed app's package says which files are the app's, whichever version the card has.
        if app.installed.is_some() {
            for (_, package) in cache.versions_of(&app.id) {
                claimed.extend(package.files.iter().map(|f| f.path.to_ascii_lowercase()));
            }
        }
        judge_by_newest_package(app, root, cache, record, &mut claimed);
    }
    for app in items.iter_mut() {
        adopt_version_by_content(app, cache, &mut card);
    }
    for (i, status, reason) in bundled_modules(items, cache, &mut card) {
        items[i].status = status;
        items[i].reason = reason;
    }
    for app in items.iter_mut() {
        explain_unreadable(app, cache, &mut card);
    }
    items.retain(|a| {
        !(a.status == "by_hand"
            && a.installed
                .as_ref()
                .and_then(|i| i.path.as_ref())
                .is_some_and(|p| claimed.contains(&p.to_ascii_lowercase())))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, bytes: &[u8], mode: &str) -> ManifestFile {
        ManifestFile {
            path: path.to_string(),
            sha256: carewrite::sha256_bytes(bytes),
            size: bytes.len() as u64,
            mode: mode.to_string(),
        }
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-content-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn identical_program_files_make_a_package_current_whatever_a_settings_file_says() {
        let root = temp("verdict");
        put(&root, "switch/.overlays/ovlmenu.ovl", b"overlay 2.5.4");
        put(
            &root,
            "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
            b"launcher",
        );
        // The person's own theme differs from the package's: kept, so it is not a change.
        put(&root, "config/ultrahand/themes/ultra.ini", b"my colours");
        let files = vec![
            file("switch/.overlays/ovlmenu.ovl", b"overlay 2.5.4", "U"),
            file(
                "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
                b"launcher",
                "U",
            ),
            file("config/ultrahand/themes/ultra.ini", b"package colours", "U"),
        ];
        let none = FullRecord {
            state: "none",
            record: None,
        };
        let update = Facts {
            update: true,
            older_proven: true,
            ..Default::default()
        };
        assert!(verdict(&root, "ultrahand_overlay", &files, &none, &update).identical());
        // An update adds nothing the card lacks (no record says the package newly introduced it); a program file proven older is replaced.
        std::fs::remove_file(root.join("config/ultrahand/themes/ultra.ini")).unwrap();
        put(&root, "switch/.overlays/ovlmenu.ovl", b"overlay 2.5.3");
        let found = verdict(&root, "ultrahand_overlay", &files, &none, &update);
        assert_eq!(
            found.changes,
            vec![("switch/.overlays/ovlmenu.ovl".to_string(), "replace")]
        );
        // The same card with nothing proving the version older: the other build stays.
        let unproven = Facts {
            older_proven: false,
            ..update
        };
        let found = verdict(&root, "ultrahand_overlay", &files, &none, &unproven);
        assert!(found.changes.is_empty());
        assert_eq!(
            found.kept_builds,
            vec!["switch/.overlays/ovlmenu.ovl".to_string()]
        );
        // A fresh install adds everything.
        let fresh = Facts::default();
        let found = verdict(&root, "ultrahand_overlay", &files, &none, &fresh);
        assert_eq!(
            found.changes,
            vec![("config/ultrahand/themes/ultra.ini".to_string(), "create")]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    fn package_of(
        files: Vec<ManifestFile>,
        program: &str,
        title: &str,
        author: &str,
    ) -> PackageFiles {
        let mut identities = BTreeMap::new();
        identities.insert(
            program.to_ascii_lowercase(),
            NroIdentity {
                title: Some(title.to_string()),
                author: Some(author.to_string()),
            },
        );
        PackageFiles {
            files,
            download_sizes: vec![1],
            identities,
        }
    }

    fn none_record() -> FullRecord {
        FullRecord {
            state: "none",
            record: None,
        }
    }

    #[test]
    fn a_move_needs_the_same_file_name_a_program_in_switch_and_a_proof_it_is_the_same_app() {
        use crate::core::careapps::tests::nro_bytes;
        let root = temp("move-rules");
        put(
            &root,
            "switch/Tool.nro",
            &nro_bytes("Tool", "Some Author, Team", "1.0"),
        );
        put(&root, "switch/Tool/keep.cfg", b"mine");
        let new = nro_bytes("Tool", "Team", "2.0");
        let package = package_of(
            vec![file("switch/Tool/Tool.nro", &new, "U")],
            "switch/Tool/Tool.nro",
            "Tool",
            "Team",
        );
        // Same file name (any case), a program, same title and a shared author name: proven by the names inside.
        let mv = plan_move(
            &root,
            "tool",
            Some("switch/Tool.nro"),
            &package,
            &none_record(),
        )
        .unwrap();
        assert_eq!(
            (mv.from.as_str(), mv.to.as_str(), mv.proof.as_str()),
            ("switch/Tool.nro", "switch/Tool/Tool.nro", "nacp")
        );
        assert_eq!(
            mv.old_size,
            nro_bytes("Tool", "Some Author, Team", "1.0").len() as u64
        );
        // No file the scan found it by: nothing is moved.
        assert_eq!(
            plan_move(&root, "tool", None, &package, &none_record())
                .unwrap_err()
                .code,
            "no_file"
        );
        // A file that is not a program, or is outside `switch/`, is never a move.
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool/keep.cfg"),
                &package,
                &none_record()
            )
            .unwrap_err()
            .code,
            "not_a_program"
        );
        assert_eq!(
            plan_move(&root, "tool", Some("hbmenu.nro"), &package, &none_record())
                .unwrap_err()
                .code,
            "not_a_program"
        );
        // Another name: the package has no program by that name.
        put(&root, "switch/Other.nro", &nro_bytes("Tool", "Team", "1.0"));
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Other.nro"),
                &package,
                &none_record()
            )
            .unwrap_err()
            .code,
            "no_match"
        );
        // A different name or author inside: not proven.
        put(
            &root,
            "switch/Tool.nro",
            &nro_bytes("Another Program", "Team", "1.0"),
        );
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &package,
                &none_record()
            )
            .unwrap_err()
            .code,
            "unproven"
        );
        put(
            &root,
            "switch/Tool.nro",
            &nro_bytes("Tool", "Nobody Alike", "1.0"),
        );
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &package,
                &none_record()
            )
            .unwrap_err()
            .code,
            "unproven"
        );
        // A file that cannot be read as an NRO is not proven either.
        put(&root, "switch/Tool.nro", b"not a program");
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &package,
                &none_record()
            )
            .unwrap_err()
            .code,
            "unproven"
        );
        // A package that lists the name twice, or lists it only outside `switch/`, has no one place to move to.
        put(&root, "switch/Tool.nro", &nro_bytes("Tool", "Team", "1.0"));
        let twice = package_of(
            vec![
                file("switch/A/Tool.nro", &new, "U"),
                file("switch/B/Tool.nro", &new, "U"),
            ],
            "switch/A/Tool.nro",
            "Tool",
            "Team",
        );
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &twice,
                &none_record()
            )
            .unwrap_err()
            .code,
            "no_match"
        );
        let outside = package_of(
            vec![file("Tool.nro", &new, "U")],
            "tool.nro",
            "Tool",
            "Team",
        );
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &outside,
                &none_record()
            )
            .unwrap_err()
            .code,
            "no_match"
        );
        // A package from before the names were remembered cannot prove it by name.
        let blank = PackageFiles {
            identities: BTreeMap::new(),
            ..package.clone()
        };
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &blank,
                &none_record()
            )
            .unwrap_err()
            .code,
            "unproven"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_install_record_proves_a_move_by_checksum_and_another_apps_record_forbids_it() {
        use crate::core::cardrecord::{Origin, RecordFile, RecordItem};
        let root = temp("move-record");
        put(&root, "switch/Tool.nro", b"program the app installed");
        let package = package_of(
            vec![file("switch/Tool/Tool.nro", b"new", "U")],
            "switch/Tool/Tool.nro",
            "Whatever",
            "Nobody",
        );
        let sha = carewrite::sha256_bytes(b"program the app installed");
        let item = |id: &str, sha: &str| {
            let mut items = std::collections::BTreeMap::new();
            items.insert(
                id.to_string(),
                RecordItem {
                    origin: Origin {
                        kind: "github".to_string(),
                        repo: None,
                        name: None,
                    },
                    version: Some("1.0".to_string()),
                    installed_at: None,
                    asset: None,
                    files: vec![RecordFile {
                        path: "switch/Tool.nro".to_string(),
                        sha256: Some(sha.to_string()),
                        mode: Some("U".to_string()),
                    }],
                    left_alone: false,
                },
            );
            FullRecord {
                state: "ok",
                record: Some(cardrecord::InstalledRecord {
                    items,
                    ..Default::default()
                }),
            }
        };
        // The app's own record names the file with the checksum the card has now: proven with no need to read the file's name.
        let mv = plan_move(
            &root,
            "tool",
            Some("switch/Tool.nro"),
            &package,
            &item("tool", &sha),
        )
        .unwrap();
        assert_eq!(mv.proof, "record");
        // The record names it but the file has changed since: not that proof, and the names do not match: refused.
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &package,
                &item("tool", &carewrite::sha256_bytes(b"other"))
            )
            .unwrap_err()
            .code,
            "unproven"
        );
        // Another app's record lists the file: it is not this app's to move.
        assert_eq!(
            plan_move(
                &root,
                "tool",
                Some("switch/Tool.nro"),
                &package,
                &item("someone_else", &sha)
            )
            .unwrap_err()
            .code,
            "shared"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    // ---- the content proof for the Homebrew screen: versions by content, bundled modules, every remembered version claims its files ----

    fn app_item(
        id: &str,
        name: &str,
        status: &'static str,
        have: Option<&str>,
        read_from: &'static str,
        latest: Option<&str>,
    ) -> AppItem {
        use crate::core::careapps::{AppIcon, InstalledApp, LatestApp};
        AppItem {
            id: id.to_string(),
            name: name.to_string(),
            summary: None,
            category: None,
            author: None,
            license: None,
            project_url: None,
            kind: "app",
            status,
            installed: (status != "not_installed").then(|| InstalledApp {
                version: have.map(str::to_string),
                read_from,
                path: None,
            }),
            latest: latest.map(|v| LatestApp {
                version: v.to_string(),
                from: "appstore",
                updated: None,
            }),
            origins: Vec::new(),
            tracked_by: None,
            recommended: false,
            left_alone: false,
            icon: AppIcon {
                kind: "monogram",
                path: None,
                name: None,
                letter: "X".to_string(),
            },
            reason: AppReason {
                code: "version_unreadable",
                message: String::new(),
            },
        }
    }

    fn by_hand(path: &str) -> AppItem {
        let mut item = app_item(&format!("file:{path}"), path, "by_hand", None, "nro", None);
        item.installed.as_mut().unwrap().path = Some(path.to_string());
        item
    }

    fn ids(items: &[AppItem]) -> Vec<&str> {
        items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn every_remembered_version_of_an_installed_app_claims_its_files_not_only_the_newest() {
        let root = temp("claim-all");
        for path in [
            "switch/tool/a.nro",
            "switch/tool/b.nro",
            "switch/tool/c.nro",
            "switch/tool/d.nro",
            "switch/other/x.nro",
        ] {
            put(&root, path, path.as_bytes());
        }
        let mut cache = PackageCache::default();
        cache.put(
            "tool",
            "1.0",
            vec![
                file("switch/Tool/A.nro", b"a", "U"),
                file("switch/tool/b.nro", b"b", "U"),
            ],
            vec![],
        );
        cache.put(
            "tool",
            "2.0",
            vec![
                file("switch/tool/a.nro", b"a", "U"),
                file("switch/tool/c.nro", b"c", "U"),
            ],
            vec![],
        );
        // Another app's list never claims for an app that is not on the card, and `tool` is a different id than `tool2`.
        cache.put(
            "other",
            "1.0",
            vec![file("switch/other/x.nro", b"x", "U")],
            vec![],
        );
        cache.put(
            "tool2",
            "1.0",
            vec![file("switch/tool/d.nro", b"d", "U")],
            vec![],
        );
        let mut items = vec![
            app_item("tool", "Tool", "current", Some("1.5"), "nro", Some("3.0")),
            app_item("other", "Other", "not_installed", None, "nro", Some("2.0")),
            by_hand("switch/tool/a.nro"),
            by_hand("switch/tool/b.nro"),
            by_hand("switch/tool/c.nro"),
            by_hand("switch/tool/d.nro"),
            by_hand("switch/other/x.nro"),
        ];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(
            ids(&items),
            vec![
                "tool",
                "other",
                "file:switch/tool/d.nro",
                "file:switch/other/x.nro"
            ]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    const LOADER_NSP: &str = "atmosphere/contents/420000000007e51a/exefs.nsp";

    #[test]
    fn a_boot_file_is_a_change_for_a_trusted_older_version_and_kept_for_an_untrusted_one() {
        let root = temp("verdict-trusted");
        put(&root, LOADER_NSP, b"loader 2.0.3");
        let files = vec![file(LOADER_NSP, b"loader 2.0.4", "U")];
        let older = Facts {
            update: true,
            older_proven: true,
            ..Default::default()
        };
        // A version read from a file's own label: the boot file is kept as another build.
        let found = verdict(&root, "nx_ovlloader", &files, &none_record(), &older);
        assert!(found.identical() && found.kept_builds == vec![LOADER_NSP.to_string()]);
        // The module's own toolbox.json (or the record, the store's records, the package's files): it is a change.
        let trusted = Facts {
            trusted_version: true,
            ..older
        };
        let found = verdict(&root, "nx_ovlloader", &files, &none_record(), &trusted);
        assert_eq!(found.changes, vec![(LOADER_NSP.to_string(), "replace")]);
        assert!(found.kept_builds.is_empty());
        // The same bytes as an older build of the app: the proof for that one file.
        let proven = BTreeMap::from([(
            LOADER_NSP.to_string(),
            carewrite::sha256_bytes(b"loader 2.0.3"),
        )]);
        let found = verdict_with(
            &root,
            "nx_ovlloader",
            &files,
            &none_record(),
            &older,
            &proven,
        );
        assert_eq!(found.changes, vec![(LOADER_NSP.to_string(), "replace")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_bytes_of_an_older_remembered_build_are_found_for_program_files_only() {
        let root = temp("older-build-files");
        put(&root, LOADER_NSP, b"loader 2.0.3");
        put(&root, "switch/.overlays/ovl.ovl", b"overlay 2.0.5");
        put(&root, "switch/tool/tool.nro", b"tool mine");
        put(&root, "config/tool/tool.ini", b"settings 2.0.3");
        put(&root, "switch/tool/kept.nro", b"kept 2.0.3");
        put(&root, "switch/tool/same.nro", b"same");
        let mut cache = PackageCache::default();
        let package = |loader: &[u8], overlay: &[u8], tool: &[u8], ini: &[u8], kept: &[u8]| {
            vec![
                file(LOADER_NSP, loader, "U"),
                file("switch/.overlays/ovl.ovl", overlay, "U"),
                file("switch/tool/tool.nro", tool, "U"),
                file("config/tool/tool.ini", ini, "U"),
                file("switch/tool/kept.nro", kept, "G"),
                file("switch/tool/same.nro", b"same", "U"),
            ]
        };
        cache.put(
            "tool",
            "2.0.3",
            package(
                b"loader 2.0.3",
                b"overlay 2.0.3",
                b"tool 2.0.3",
                b"settings 2.0.3",
                b"kept 2.0.3",
            ),
            vec![],
        );
        // A NEWER remembered version (2.0.5) shipped the overlay the card has: that proves nothing about the card being older.
        cache.put(
            "tool",
            "2.0.5",
            package(
                b"loader 2.0.5",
                b"overlay 2.0.5",
                b"tool 2.0.5",
                b"settings 2.0.5",
                b"kept 2.0.5",
            ),
            vec![],
        );
        let newest = package(
            b"loader 2.0.4",
            b"overlay 2.0.4",
            b"tool 2.0.4",
            b"settings 2.0.4",
            b"kept 2.0.4",
        );
        let proven = older_build_files(&root, "tool", "2.0.4", &newest, &cache);
        // Only the boot module: the overlay is a newer build's, the tool is the person's own, the settings and the keep-once file are never listed,
        // and the file that already matches the newest is not a change.
        assert_eq!(
            proven,
            BTreeMap::from([(
                LOADER_NSP.to_string(),
                carewrite::sha256_bytes(b"loader 2.0.3")
            )])
        );
        // No older version remembered, or none shipped that file there: nothing.
        assert!(older_build_files(&root, "tool", "2.0.3", &newest, &cache).is_empty());
        assert!(older_build_files(&root, "other_app", "2.0.4", &newest, &cache).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_status_agrees_with_the_plan_for_a_boot_file_of_an_app_with_a_trusted_or_proven_older_version()
     {
        let root = temp("status-trusted-boot");
        put(&root, LOADER_NSP, b"loader 2.0.3");
        let mut cache = PackageCache::default();
        cache.put(
            "nx_ovlloader",
            "2.0.4",
            vec![file(LOADER_NSP, b"loader 2.0.4", "U")],
            vec![],
        );
        let item = |read_from: &'static str| {
            app_item(
                "nx_ovlloader",
                "Overlay Loader",
                "behind",
                Some("2.0.3"),
                read_from,
                Some("2.0.4"),
            )
        };
        // The module's own toolbox.json says 2.0.3: it is behind, and the plan replaces the boot module (the verdict has the change).
        let mut items = vec![item("toolbox")];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(items[0].status, "behind");
        // The same number read from a file's own label is no proof for a boot file: kept as another build, so the status says so too.
        let mut items = vec![item("nro")];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(items[0].status, "different");
        assert_eq!(items[0].reason.code, "different_build");
        // ... unless the card's bytes are exactly what the app's own older package shipped (2.0.3 also ships a file this card lacks, so the
        // files are not "all of one version" and the version is not adopted: the one file's bytes are the proof).
        cache.put(
            "nx_ovlloader",
            "2.0.3",
            vec![
                file(LOADER_NSP, b"loader 2.0.3", "U"),
                file("switch/nx-ovlloader/extra.nro", b"extra", "U"),
            ],
            vec![],
        );
        let mut items = vec![item("nro")];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(items[0].status, "behind", "{:?}", items[0].reason);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreadable_version_is_the_remembered_version_whose_files_are_all_on_the_card() {
        // Mission Control on the real card: a background module with no label, its 96 files identical to 0.16.1, the newest (0.16.2) not remembered.
        let root = temp("by-content");
        put(
            &root,
            "atmosphere/contents/010000000000bd00/exefs.nsp",
            b"module 0.16.1",
        );
        put(&root, "switch/.overlays/mc.ovl", b"overlay 0.16.1");
        let mut cache = PackageCache::default();
        let v1 = |tag: &[u8]| {
            vec![
                file(
                    "atmosphere/contents/010000000000bd00/exefs.nsp",
                    b"module 0.16.1",
                    "U",
                ),
                file("switch/.overlays/mc.ovl", tag, "U"),
            ]
        };
        cache.put("mission_control", "0.16.1", v1(b"overlay 0.16.1"), vec![]);
        // An older version with a different overlay, and a newer one that is not what the card has.
        cache.put("mission_control", "0.16.0", v1(b"overlay 0.16.0"), vec![]);
        cache.put("mission_control", "0.16.3", v1(b"overlay 0.16.3"), vec![]);
        let mut items = vec![app_item(
            "mission_control",
            "Bluetooth Controller Support",
            "version_unknown",
            None,
            "title_id",
            Some("0.16.2"),
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        let mc = &items[0];
        assert_eq!(mc.status, "behind", "{:?}", mc.reason);
        assert_eq!(mc.reason.code, "update_ready");
        let installed = mc.installed.as_ref().unwrap();
        assert_eq!(installed.version.as_deref(), Some("0.16.1"));
        assert_eq!(installed.read_from, "files");
        assert!(mc.reason.message.contains("0.16.1") && mc.reason.message.contains("0.16.2"));
        assert!(mc.reason.message.contains("every file matches"));
        assert_eq!(counts_of(&items).behind, 1);
        // Several remembered versions identical to the card: the highest is what it is.
        cache.put("mission_control", "0.15.0", v1(b"overlay 0.16.1"), vec![]);
        let mut items = vec![app_item(
            "mission_control",
            "Bluetooth Controller Support",
            "version_unknown",
            None,
            "title_id",
            Some("0.16.2"),
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(
            items[0].installed.as_ref().unwrap().version.as_deref(),
            Some("0.16.1")
        );
        // One file changed: a partial match proves nothing, the version stays unreadable and the message says why.
        put(&root, "switch/.overlays/mc.ovl", b"my own build");
        let mut items = vec![app_item(
            "mission_control",
            "Bluetooth Controller Support",
            "version_unknown",
            None,
            "title_id",
            Some("0.16.2"),
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(items[0].status, "version_unknown");
        assert!(items[0].installed.as_ref().unwrap().version.is_none());
        assert!(
            items[0].reason.message.contains("match no single version"),
            "{}",
            items[0].reason.message
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_version_the_cards_own_records_state_is_never_replaced_and_a_label_that_agrees_is_left_alone()
     {
        let root = temp("by-content-guard");
        put(&root, "switch/App/app.nro", b"program 1.5");
        let mut cache = PackageCache::default();
        cache.put(
            "app",
            "1.5",
            vec![file("switch/App/app.nro", b"program 1.5", "U")],
            vec![],
        );
        // The record says 1.0: the files are 1.5's, but the record is what the card itself states.
        for read_from in ["record", "libget"] {
            let mut items = vec![app_item(
                "app",
                "App",
                "behind",
                Some("1.0"),
                read_from,
                Some("2.0"),
            )];
            refine_items(&mut items, &root, &cache, &none_record());
            let installed = items[0].installed.as_ref().unwrap();
            assert_eq!(
                (
                    installed.version.as_deref(),
                    installed.read_from,
                    items[0].status
                ),
                (Some("1.0"), read_from, "behind")
            );
        }
        // The file's label already says the version its files prove: nothing changes, not even where it was read from.
        let mut items = vec![app_item(
            "app",
            "App",
            "behind",
            Some("v1.5"),
            "nro",
            Some("2.0"),
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        let installed = items[0].installed.as_ref().unwrap();
        assert_eq!(
            (installed.version.as_deref(), installed.read_from),
            (Some("v1.5"), "nro")
        );
        // A label that cannot be ordered gives way to the files: now it is provably behind the newest.
        let mut items = vec![app_item(
            "app",
            "App",
            "different",
            Some("rolling"),
            "nro",
            Some("2.0"),
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(items[0].status, "behind");
        let installed = items[0].installed.as_ref().unwrap();
        assert_eq!(
            (installed.version.as_deref(), installed.read_from),
            (Some("1.5"), "files")
        );
        assert!(
            items[0]
                .reason
                .message
                .contains("label inside its file says rolling")
        );
        // Files identical to the newest remembered package are still current by the existing rule, with its own reason.
        cache.put(
            "app",
            "2.0",
            vec![file("switch/App/app.nro", b"program 1.5", "U")],
            vec![],
        );
        let mut items = vec![app_item(
            "app",
            "App",
            "behind",
            Some("0.1"),
            "nro",
            Some("2.0"),
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(
            (items[0].status, items[0].reason.code),
            ("current", "files_identical")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    fn loader_cache(owner_newest: &[u8]) -> PackageCache {
        // The loader's files: Ultrahand ships its own copy at the same paths as the stand-alone nx-ovlloader.
        let path = "atmosphere/contents/420000000007E51A/exefs.nsp";
        let toolbox = "atmosphere/contents/420000000007E51A/toolbox.json";
        let mut cache = PackageCache::default();
        cache.put(
            "ultrahand_overlay",
            "2.5.4",
            vec![
                file(path, b"loader A", "U"),
                file(toolbox, b"toolbox A", "U"),
                file("switch/.overlays/ovlmenu.ovl", b"ultra 2.5.4", "U"),
            ],
            vec![],
        );
        cache.put(
            "ultrahand_overlay",
            "2.6.5",
            vec![
                file(path, owner_newest, "U"),
                file(toolbox, b"toolbox A", "U"),
                file("switch/.overlays/ovlmenu.ovl", b"ultra 2.6.5", "U"),
            ],
            vec![],
        );
        cache.put(
            "nx_ovlloader",
            "1.0.7",
            vec![
                file(path, b"stand-alone loader", "U"),
                file(toolbox, b"stand-alone toolbox", "U"),
                file(
                    "atmosphere/contents/420000000007E51A/flags/boot2.flag",
                    b"",
                    "U",
                ),
            ],
            vec![],
        );
        cache
    }

    fn loader_items() -> Vec<AppItem> {
        vec![
            app_item(
                "ultrahand_overlay",
                "Ultrahand Overlay",
                "current",
                Some("2.6.5"),
                "record",
                Some("2.6.5"),
            ),
            app_item(
                "nx_ovlloader",
                "Overlay Loader",
                "version_unknown",
                None,
                "title_id",
                Some("1.0.7"),
            ),
        ]
    }

    fn loader_card(name: &str, loader: &[u8]) -> std::path::PathBuf {
        let root = temp(name);
        put(
            &root,
            "atmosphere/contents/420000000007E51A/exefs.nsp",
            loader,
        );
        put(
            &root,
            "atmosphere/contents/420000000007E51A/toolbox.json",
            b"toolbox A",
        );
        put(
            &root,
            "atmosphere/contents/420000000007E51A/flags/boot2.flag",
            b"",
        );
        put(&root, "switch/.overlays/ovlmenu.ovl", b"ultra 2.6.5");
        root
    }

    #[test]
    fn a_module_that_is_a_copy_of_the_one_another_installed_app_ships_follows_that_app() {
        // The owner's newest package ships the same loader file: the module is current, as part of the owner.
        let root = loader_card("bundled-current", b"loader A");
        let mut items = loader_items();
        refine_items(
            &mut items,
            &root,
            &loader_cache(b"loader A"),
            &none_record(),
        );
        let loader = &items[1];
        assert_eq!(
            (loader.status, loader.reason.code),
            ("current", "comes_with"),
            "{:?}",
            loader.reason
        );
        assert_eq!(
            loader.reason.message,
            "Overlay Loader comes with Ultrahand Overlay (the same files), so it follows that app."
        );
        assert_eq!(items[0].status, "current");
        let _ = std::fs::remove_dir_all(root);

        // The owner's newest package ships a different copy: the card has the copy an older owner shipped. It is never put in the plan by default
        // (that would install the stand-alone loader over the owner's), so it is not `behind`; the message names the owner's update as the way.
        let root = loader_card("bundled-older", b"loader A");
        let mut items = loader_items();
        refine_items(
            &mut items,
            &root,
            &loader_cache(b"loader B"),
            &none_record(),
        );
        let loader = &items[1];
        assert_eq!(
            (loader.status, loader.reason.code),
            (BUNDLED_OLDER_STATUS, "comes_with")
        );
        assert!(
            loader
                .reason
                .message
                .contains("comes with Ultrahand Overlay")
                && loader
                    .reason
                    .message
                    .contains("updating Ultrahand Overlay updates it"),
            "{}",
            loader.reason.message
        );
        assert_eq!(counts_of(&items).behind, 0);
        // The owner is not installed: it is nobody's module, and the old rule's answer stands.
        let mut items = loader_items();
        items[0] = app_item(
            "ultrahand_overlay",
            "Ultrahand Overlay",
            "not_installed",
            None,
            "nro",
            Some("2.6.5"),
        );
        refine_items(
            &mut items,
            &root,
            &loader_cache(b"loader B"),
            &none_record(),
        );
        assert_ne!(items[1].reason.code, "comes_with");
        let _ = std::fs::remove_dir_all(root);

        // A differing file that no remembered version of any other app ships: nothing proves it is anybody's.
        let root = loader_card("bundled-unknown", b"a loader nobody ships");
        let mut items = loader_items();
        refine_items(
            &mut items,
            &root,
            &loader_cache(b"loader B"),
            &none_record(),
        );
        assert_ne!(items[1].reason.code, "comes_with");
        let _ = std::fs::remove_dir_all(root);

        // The module's own newest package on the card is identical: it is the stand-alone one, current by the old rule, never "comes with".
        let root = loader_card("bundled-own", b"stand-alone loader");
        put(
            &root,
            "atmosphere/contents/420000000007E51A/toolbox.json",
            b"stand-alone toolbox",
        );
        let mut items = loader_items();
        refine_items(
            &mut items,
            &root,
            &loader_cache(b"loader B"),
            &none_record(),
        );
        assert_eq!(
            (items[1].status, items[1].reason.code),
            ("current", "files_identical")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_module_whose_version_cannot_be_told_says_why_in_plain_words() {
        let root = temp("unreadable-why");
        let new = || {
            vec![app_item(
                "sys_ftpd",
                "FTP Server",
                "version_unknown",
                None,
                "title_id",
                Some("not listed"),
            )]
        };
        // Nothing remembered about the package yet.
        let mut items = new();
        refine_items(&mut items, &root, &PackageCache::default(), &none_record());
        assert_eq!(items[0].status, "version_unknown");
        assert_eq!(items[0].reason.code, "version_unreadable");
        assert!(
            items[0].reason.message.contains("no remembered list"),
            "{}",
            items[0].reason.message
        );
        // The package is remembered, none of its files are on the card.
        let mut cache = PackageCache::default();
        cache.put(
            "sys_ftpd",
            "not listed",
            vec![file(
                "atmosphere/contents/420000000000011b/exefs.nsp",
                b"ftpd",
                "U",
            )],
            vec![],
        );
        let mut items = new();
        refine_items(&mut items, &root, &cache, &none_record());
        assert!(
            items[0]
                .reason
                .message
                .contains("none of the package's files are on the card"),
            "{}",
            items[0].reason.message
        );
        assert!(
            items[0]
                .reason
                .message
                .starts_with("FTP Server is on the card as a background module")
        );
        assert!(
            items[0]
                .reason
                .message
                .ends_with("so its version cannot be told.")
        );
        assert_eq!(items[0].status, "version_unknown");
        // A program file (not a module) says the file itself does not tell.
        let mut items = vec![app_item(
            "tool",
            "Tool",
            "version_unknown",
            None,
            "nro",
            None,
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        assert!(
            items[0]
                .reason
                .message
                .starts_with("Tool is on the card, but its file does not say which version it is")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn keys_ignore_case_and_a_leading_v() {
        assert_eq!(key("Pad_Macro", "v2.0.1"), key("pad_macro", "2.0.1"));
        assert_ne!(key("a", "1.0"), key("a", "1.1"));
        let mut cache = PackageCache::default();
        cache.put("a", "v1.0", vec![], vec![]);
        assert!(cache.get("A", "1.0").is_some());
    }

    // ---- boot payloads ----

    fn payload_app(id: &str, path: &str, latest: &str) -> AppItem {
        let mut app = app_item(id, id, "version_unknown", None, "file_name", Some(latest));
        app.installed.as_mut().unwrap().path = Some(path.to_string());
        app
    }

    #[test]
    fn a_payload_that_is_byte_for_byte_a_remembered_package_file_is_that_version_even_under_another_name()
     {
        let root = temp("payload-identical");
        put(
            &root,
            "bootloader/payloads/LockSmith-RCM.bin",
            b"locksmith 1.2",
        );
        put(
            &root,
            "bootloader/payloads/Lockpick_RCM_Pro.bin",
            b"lockpick 1.6",
        );
        let mut cache = PackageCache::default();
        cache.put(
            "LockSmith-RCM",
            "1.2",
            vec![file(
                "bootloader/payloads/LockSmith-RCM.bin",
                b"locksmith 1.2",
                "U",
            )],
            vec![],
        );
        // The store's build is named Lockpick_RCM.bin: the card's copy under another name is the same bytes as 1.6, and 1.7 is newer.
        cache.put(
            "lockpick_rcm",
            "1.6",
            vec![file(
                "bootloader/payloads/Lockpick_RCM.bin",
                b"lockpick 1.6",
                "U",
            )],
            vec![],
        );
        cache.put(
            "lockpick_rcm",
            "1.7",
            vec![file(
                "bootloader/payloads/Lockpick_RCM.bin",
                b"lockpick 1.7",
                "U",
            )],
            vec![],
        );
        let mut items = vec![
            payload_app(
                "LockSmith-RCM",
                "bootloader/payloads/LockSmith-RCM.bin",
                "1.2",
            ),
            payload_app(
                "lockpick_rcm",
                "bootloader/payloads/Lockpick_RCM_Pro.bin",
                "1.7",
            ),
        ];
        refine_items(&mut items, &root, &cache, &none_record());
        // Same name, same bytes: current, and the version comes from the files.
        let locksmith = &items[0];
        assert_eq!(locksmith.status, "current", "{:?}", locksmith.reason);
        assert_eq!(locksmith.reason.code, "files_identical");
        let installed = locksmith.installed.as_ref().unwrap();
        assert_eq!(
            (installed.version.as_deref(), installed.read_from),
            (Some("1.2"), "files")
        );
        // Another name, the bytes of an older remembered version: that version, behind the newest.
        let lockpick = &items[1];
        assert_eq!(lockpick.status, "behind", "{:?}", lockpick.reason);
        let installed = lockpick.installed.as_ref().unwrap();
        assert_eq!(
            (installed.version.as_deref(), installed.read_from),
            (Some("1.6"), "files")
        );
        assert!(
            lockpick
                .reason
                .message
                .contains("every file matches version 1.6")
        );
        assert_eq!(counts_of(&items).behind, 1);
        // The card's copy is the newest remembered bytes under another name: current.
        put(
            &root,
            "bootloader/payloads/Lockpick_RCM_Pro.bin",
            b"lockpick 1.7",
        );
        let mut items = vec![payload_app(
            "lockpick_rcm",
            "bootloader/payloads/Lockpick_RCM_Pro.bin",
            "1.7",
        )];
        refine_items(&mut items, &root, &cache, &none_record());
        assert_eq!(items[0].status, "current", "{:?}", items[0].reason);
        assert_eq!(items[0].installed.as_ref().unwrap().read_from, "files");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_payload_that_matches_no_remembered_file_keeps_an_unreadable_version_with_a_plain_reason_and_a_different_build_is_kept()
     {
        let root = temp("payload-differs");
        put(
            &root,
            "bootloader/payloads/TegraExplorer-Ext.bin",
            b"ext build",
        );
        put(&root, "bootloader/payloads/FuseCheck.bin", b"my own build");
        let mut cache = PackageCache::default();
        cache.put(
            "tegra_explorer",
            "4.2.0",
            vec![file(
                "bootloader/payloads/TegraExplorer.bin",
                b"stock build",
                "U",
            )],
            vec![],
        );
        cache.put(
            "FuseCheck",
            "2.0",
            vec![file(
                "bootloader/payloads/FuseCheck.bin",
                b"stock fusecheck",
                "U",
            )],
            vec![],
        );
        let mut items = vec![
            payload_app(
                "tegra_explorer",
                "bootloader/payloads/TegraExplorer-Ext.bin",
                "4.2.0",
            ),
            payload_app("FuseCheck", "bootloader/payloads/FuseCheck.bin", "2.0"),
        ];
        refine_items(&mut items, &root, &cache, &none_record());
        // A different name and different bytes: nothing proves anything, and it is still on the card.
        let tegra = &items[0];
        assert_eq!(tegra.status, "version_unknown");
        assert!(tegra.installed.as_ref().unwrap().version.is_none());
        assert!(
            tegra.reason.message.contains("boot payload")
                && tegra
                    .reason
                    .message
                    .contains("none of the package's files are on the card"),
            "{}",
            tegra.reason.message
        );
        // The same name with other bytes is a different build, which nothing proves older: kept, not "behind".
        let fuse = &items[1];
        assert_eq!(fuse.status, "different", "{:?}", fuse.reason);
        assert_eq!(fuse.reason.code, "different_build");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_list_remembered_with_a_loose_bin_at_the_top_level_names_it_where_the_app_puts_it_now() {
        let root = temp("payload-cache");
        let mut cache = PackageCache::default();
        cache.put(
            "tegra_explorer",
            "4.2.0",
            vec![file("TegraExplorer.bin", b"tegra", "U")],
            vec![],
        );
        cache.put(
            "hekate",
            "6.5.5",
            vec![file("hekate_ctcaer_6.5.5.bin", b"hekate", "U")],
            vec![],
        );
        let path = root.join("care-packages.json");
        cache.save(&path);
        let loaded = PackageCache::load(&path);
        assert_eq!(
            loaded.get("tegra_explorer", "4.2.0").unwrap().files[0].path,
            "bootloader/payloads/TegraExplorer.bin"
        );
        assert_eq!(
            loaded.get("hekate", "6.5.5").unwrap().files[0].path,
            "hekate_ctcaer_6.5.5.bin",
            "Hekate's own release keeps its layout"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_chosen_replacement_names_the_files_the_app_knows_are_its_own_and_never_a_setting_or_another_apps_file()
     {
        let root = temp("chosen");
        put(
            &root,
            "atmosphere/contents/420000000000000E/exefs.nsp",
            b"module",
        );
        put(
            &root,
            "atmosphere/contents/420000000000000E/flags/boot2.flag",
            b"",
        );
        put(
            &root,
            "atmosphere/contents/420000000000000E/toolbox.json",
            b"{}",
        );
        put(
            &root,
            "bootloader/payloads/Lockpick_RCM_Pro.bin",
            b"payload",
        );
        let package = package_of(
            vec![
                file("bootloader/ini/FTP_Server.ini", b"ini", "G"),
                file("modules/sysftpd/sys-ftpd.kip", b"kip", "U"),
            ],
            "modules/sysftpd/sys-ftpd.kip",
            "x",
            "y",
        );
        let module = vec!["atmosphere/contents/420000000000000E".to_string()];
        // A Hekate `.kip` package never takes an Atmosphere module's place, chosen or not.
        assert_eq!(
            plan_chosen_replace(&root, "sys_ftpd", None, &module, &package, &none_record())
                .unwrap_err()
                .code,
            "kip_swap"
        );
        // The same module against a package that is not a `.kip`: the module's own files are the ones replaced.
        let package = package_of(
            vec![
                file("bootloader/ini/FTP_Server.ini", b"ini", "G"),
                file("switch/sys-ftpd/sys-ftpd.nro", b"nro", "U"),
            ],
            "switch/sys-ftpd/sys-ftpd.nro",
            "x",
            "y",
        );
        let moves = plan_chosen_replace(&root, "sys_ftpd", None, &module, &package, &none_record())
            .unwrap();
        let from: Vec<&str> = moves.iter().map(|m| m.from.as_str()).collect();
        assert_eq!(
            from,
            vec![
                "atmosphere/contents/420000000000000E/exefs.nsp",
                "atmosphere/contents/420000000000000E/flags/boot2.flag"
            ],
            "the settings file stays"
        );
        assert!(
            moves
                .iter()
                .all(|m| m.proof == "chosen" && m.to == "switch/sys-ftpd/sys-ftpd.nro")
        );
        assert_eq!(moves[0].old_sha256, carewrite::sha256_bytes(b"module"));
        assert_eq!(moves[0].old_size, 6);
        // A program file the card scan found the app by is named too, once.
        let moves = plan_chosen_replace(
            &root,
            "lockpick_rcm",
            Some("bootloader/payloads/Lockpick_RCM_Pro.bin"),
            &[],
            &package,
            &none_record(),
        )
        .unwrap();
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].from, "bootloader/payloads/Lockpick_RCM_Pro.bin");
        // Nothing of its own: refused, so nothing is offered.
        assert_eq!(
            plan_chosen_replace(&root, "x", None, &[], &package, &none_record())
                .unwrap_err()
                .code,
            "no_file"
        );
        // Another app's record lists one of the files: nothing at all is replaced.
        use crate::core::cardrecord::{Origin, RecordFile, RecordItem};
        let mut items = std::collections::BTreeMap::new();
        items.insert(
            "other".to_string(),
            RecordItem {
                origin: Origin {
                    kind: "github".to_string(),
                    repo: None,
                    name: None,
                },
                version: Some("1".to_string()),
                installed_at: None,
                asset: None,
                files: vec![RecordFile {
                    path: "atmosphere/contents/420000000000000E/exefs.nsp".to_string(),
                    sha256: None,
                    mode: None,
                }],
                left_alone: false,
            },
        );
        let shared = FullRecord {
            state: "ok",
            record: Some(cardrecord::InstalledRecord {
                items,
                ..Default::default()
            }),
        };
        assert_eq!(
            plan_chosen_replace(&root, "sys_ftpd", None, &module, &package, &shared)
                .unwrap_err()
                .code,
            "shared"
        );
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn a_store_package_stands_for_a_module_entry_only_when_it_ships_the_modules_own_folder() {
        let tids = vec!["420000000000000E".to_string()];
        // The Hekate `.kip` packaging of FTP Server (the store's `sys-ftpd`): a different packaging, not the newest version of the module.
        let kip = vec![
            file("bootloader/ini/FTP_Server.ini", b"ini", "G"),
            file("ftpd/connect.mp3", b"mp3", "U"),
            file("modules/sysftpd/sys-ftpd.kip", b"kip", "U"),
        ];
        let misfit = store_package_fit(&tids, &kip).unwrap_err();
        assert!(misfit.kip && misfit.other_modules.is_empty(), "{misfit:?}");
        assert!(misfit.detail.contains("Hekate"), "{}", misfit.detail);
        // The module's own layout (any letter case of the folder) fits.
        let nsp = vec![
            file(
                "atmosphere/contents/420000000000000e/exefs.nsp",
                b"nsp",
                "U",
            ),
            file("config/sys-ftpd/config.ini", b"ini", "U"),
        ];
        assert!(store_package_fit(&tids, &nsp).is_ok());
        // One of several ids is enough; another module's folder alone is not (and is named).
        let two = vec![
            "420000000007E51A".to_string(),
            "420000000007E51B".to_string(),
        ];
        let other = vec![file(
            "atmosphere/contents/420000000007E51B/exefs.nsp",
            b"nsp",
            "U",
        )];
        assert!(store_package_fit(&two, &other).is_ok());
        let misfit = store_package_fit(&tids, &other).unwrap_err();
        assert!(!misfit.kip);
        assert_eq!(misfit.other_modules, vec!["420000000007e51b".to_string()]);
        // An entry with no title ids (an ordinary app) has nothing to test; a package with no list has nothing to test either.
        assert!(store_package_fit(&[], &kip).is_ok());
        assert!(store_package_fit(&tids, &[]).is_ok());
    }
}
