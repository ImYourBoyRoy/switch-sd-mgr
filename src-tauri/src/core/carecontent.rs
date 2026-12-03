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
use super::carestage::{self, Decision, Facts, ItemFile, NroIdentity, StageMove};
use super::carewrite;
use super::nro_scanner;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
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
            .unwrap_or(Self {
                version: 1,
                packages: BTreeMap::new(),
            })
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
    /// lists it), `unreadable`.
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

/// Compares a package's files with the card, with no network: the rule is `carestage::decide`. `facts` says what is known about the whole
/// package (Atmosphere or Hekate, a version that proves the card's older, an update or a fresh install).
pub fn verdict(
    root: &Path,
    id: &str,
    files: &[ManifestFile],
    record: &FullRecord,
    facts: &Facts,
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
            recorded.as_deref(),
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

/// Puts the content proof into a card's status: an app whose files are identical to the newest package is current (its own label may say
/// anything), an installed app whose version cannot be ordered and whose files differ is behind, and a file that belongs to an installed package
/// is not shown a second time as an app added by hand. Counts and the summary follow. Reads the card; nothing else.
pub fn refine_apps(status: &mut CardStatus, root: &Path, cache: &PackageCache) {
    if status.apps.state != "ok" {
        return;
    }
    let record = cardrecord::read_full_record(root);
    let mut claimed: HashSet<String> = HashSet::new();
    for app in status.apps.items.iter_mut() {
        let Some(version) = app.latest.as_ref().map(|l| l.version.clone()) else {
            continue;
        };
        let Some(package) = cache.get(&app.id, &version) else {
            continue;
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
        let found = verdict(root, &app.id, &package.files, &record, &facts);
        let on_card = found.overlap > 0;
        if present || found.identical() {
            claimed.extend(package.files.iter().map(|f| f.path.to_ascii_lowercase()));
        }
        if !present {
            continue;
        }
        // None of its files on the card means it lives somewhere else: nothing here can call it current.
        let same = found.identical() && on_card;
        let other_build = same && !found.kept_builds.is_empty();
        match (app.status, same) {
            ("behind" | "different" | "version_unknown", true) if other_build => {
                app.status = "different";
                app.reason = super::careapps::AppReason {
                    code: "different_build",
                    message: format!(
                        "Your card has a different build of {} than the newest package, so it is kept as it is.",
                        app.name
                    ),
                };
            }
            ("behind" | "different" | "version_unknown", true) => {
                app.status = "current";
                app.reason = super::careapps::AppReason {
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
                app.reason = super::careapps::AppReason {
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
    status.apps.items.retain(|a| {
        !(a.status == "by_hand"
            && a.installed
                .as_ref()
                .and_then(|i| i.path.as_ref())
                .is_some_and(|p| claimed.contains(&p.to_ascii_lowercase())))
    });
    let n = |states: &[&str]| {
        status
            .apps
            .items
            .iter()
            .filter(|i| states.contains(&i.status))
            .count()
    };
    status.apps.counts = super::careapps::AppCounts {
        current: n(&["current"]),
        behind: status
            .apps
            .items
            .iter()
            .filter(|i| i.status == "behind" && !i.left_alone)
            .count(),
        not_installed: n(&["not_installed"]),
        unknown: n(&["different", "version_unknown", "latest_unknown"]),
        ahead: n(&["ahead"]),
        by_hand: n(&["by_hand"]),
        left_alone: status
            .apps
            .items
            .iter()
            .filter(|i| i.status == "behind" && i.left_alone)
            .count(),
    };
    status.summary = care::summarise(&status.card, &status.issues, &status.apps);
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

    #[test]
    fn keys_ignore_case_and_a_leading_v() {
        assert_eq!(key("Pad_Macro", "v2.0.1"), key("pad_macro", "2.0.1"));
        assert_ne!(key("a", "1.0"), key("a", "1.1"));
        let mut cache = PackageCache::default();
        cache.put("a", "v1.0", vec![], vec![]);
        assert!(cache.get("A", "1.0").is_some());
    }
}
