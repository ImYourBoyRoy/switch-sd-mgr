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
use super::carestage::{self, Decision, Facts, ItemFile};
use super::carewrite;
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
            },
        );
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

    #[test]
    fn keys_ignore_case_and_a_leading_v() {
        assert_eq!(key("Pad_Macro", "v2.0.1"), key("pad_macro", "2.0.1"));
        assert_ne!(key("a", "1.0"), key("a", "1.1"));
        let mut cache = PackageCache::default();
        cache.put("a", "v1.0", vec![], vec![]);
        assert!(cache.get("A", "1.0").is_some());
    }
}
