// ./src-tauri/src/core/cardrecord.rs
//! Readers for what a card says it has installed: this app's own record and the Homebrew App Store's (libget) records.
//! Operational Notes: this module only READS. The card's record is WRITTEN by the care apply (`carecurrent` builds the new text, `carewrite`
//! puts it on the card as one more journaled file, so an undo puts the old record back too; docs/DESIGN_SD_CARE.md section 10).
//! The card carries its own record so it describes itself on any computer: `switch/switch-sd-mgr/installed.json`
//! (format in docs/FORMATS.md "The card's install record"). libget keeps its records in the folder `switch/.get`
//! (`repos.json`, `packages/<name>/info.json` and `manifest.install`); the folder was seen on a real card, the record
//! layout inside `packages/` follows libget's public documentation and is unverified against a card that has installs.
//! Both readers are lenient about fields they do not know (a newer tool may add some), strict about size (a file
//! larger than 4 MiB is refused) and never follow a path out of the card: a recorded path that is absolute or climbs
//! out with `..` is dropped and counted in `problems`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// The card's record of this app: below the card root, with `/`.
pub const RECORD_PATH: &str = "switch/switch-sd-mgr/installed.json";
/// Where libget keeps its data below the card root. (Also looked for at the card root: unverified.)
pub const LIBGET_DIRS: [&str; 2] = ["switch/.get", ".get"];
/// The newest record version this reader understands.
pub const RECORD_VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ITEMS: usize = 5000;

/// Where something came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Origin {
    /// `builtin`, `appstore`, `github`, `file` (other words are kept as they are).
    #[serde(default)]
    pub kind: String,
    /// A repository (`owner/repo`) or a catalogue address.
    #[serde(default)]
    pub repo: Option<String>,
    /// The name the origin uses for it.
    #[serde(default)]
    pub name: Option<String>,
}

/// The archive an item came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Asset {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub md5: Option<String>,
}

/// One file of an item, with what is needed to remove or verify it later.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordFile {
    /// Below the card root, with `/`.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub sha256: Option<String>,
    /// `U` replaced on every update, `G` written once and kept (the person's own settings).
    #[serde(default)]
    pub mode: Option<String>,
}

/// One installed item (Atmosphere, Hekate, an app, a module).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordItem {
    #[serde(default)]
    pub origin: Origin,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub installed_at: Option<String>,
    #[serde(default)]
    pub asset: Option<Asset>,
    #[serde(default)]
    pub files: Vec<RecordFile>,
    /// The person said "leave this one alone": it never appears in a plan.
    #[serde(default)]
    pub left_alone: bool,
}

/// The whole record file.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledRecord {
    #[serde(default)]
    pub version: u32,
    /// The program and version that wrote it (`switch-sd-mgr 7.1.0`).
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub items: BTreeMap<String, RecordItem>,
}

/// What reading the record found.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RecordRead {
    /// `none` (no file), `ok`, `unreadable` (could not be read or is not JSON), `newer_format` (written by a newer program) or `too_large`.
    pub state: &'static str,
    /// Below the card root.
    pub path: &'static str,
    pub tool: Option<String>,
    pub version: Option<u32>,
    pub items: Vec<RecordSummary>,
    /// Things that were wrong inside an otherwise readable record (a dropped path, too many items).
    pub problems: Vec<String>,
}

/// One item as shown by the care status.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RecordSummary {
    pub id: String,
    pub origin: Origin,
    pub version: Option<String>,
    pub installed_at: Option<String>,
    pub files: usize,
    pub left_alone: bool,
}

impl RecordRead {
    /// The result for a card that was not read (no mounted file system): no record.
    pub fn not_read() -> Self {
        Self::empty("none")
    }

    fn empty(state: &'static str) -> Self {
        Self {
            state,
            path: RECORD_PATH,
            tool: None,
            version: None,
            items: Vec::new(),
            problems: Vec::new(),
        }
    }
}

/// True for a path that stays inside the card: relative, no `..`, no drive, no empty parts.
pub fn is_card_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Reads and checks a record's text. Pure, so it is tested with plain strings.
pub fn parse_record(text: &str) -> RecordRead {
    let record: InstalledRecord = match serde_json::from_str(text) {
        Ok(record) => record,
        Err(_) => return RecordRead::empty("unreadable"),
    };
    if record.version == 0 || record.version > RECORD_VERSION {
        let mut read = RecordRead::empty(if record.version == 0 {
            "unreadable"
        } else {
            "newer_format"
        });
        read.version = Some(record.version);
        read.tool = record.tool;
        return read;
    }
    let mut read = RecordRead::empty("ok");
    read.version = Some(record.version);
    read.tool = record.tool;
    for (index, (id, item)) in record.items.into_iter().enumerate() {
        if index >= MAX_ITEMS {
            read.problems
                .push(format!("only the first {MAX_ITEMS} items were read"));
            break;
        }
        let total = item.files.len();
        let kept = item
            .files
            .iter()
            .filter(|f| is_card_relative(&f.path))
            .count();
        if kept < total {
            read.problems.push(format!(
                "{id}: {} recorded file path(s) were dropped because they leave the card",
                total - kept
            ));
        }
        read.items.push(RecordSummary {
            id,
            origin: item.origin,
            version: item.version,
            installed_at: item.installed_at,
            files: kept,
            left_alone: item.left_alone,
        });
    }
    read
}

/// The whole record, for the care plan (which needs each item's files). `state` says why there is none when `record` is None.
#[derive(Debug, Clone)]
pub struct FullRecord {
    /// `none`, `ok`, `unreadable`, `newer_format` or `too_large`.
    pub state: &'static str,
    pub record: Option<InstalledRecord>,
}

/// Reads and checks the card's record with every item's files. A recorded path that leaves the card is dropped.
pub fn read_full_record(root: &Path) -> FullRecord {
    match read_small(&root.join(RECORD_PATH)) {
        Ok(None) => FullRecord {
            state: "none",
            record: None,
        },
        Err(state) => FullRecord {
            state,
            record: None,
        },
        Ok(Some(text)) => match serde_json::from_str::<InstalledRecord>(&text) {
            Err(_) => FullRecord {
                state: "unreadable",
                record: None,
            },
            Ok(record) if record.version == 0 => FullRecord {
                state: "unreadable",
                record: None,
            },
            Ok(record) if record.version > RECORD_VERSION => FullRecord {
                state: "newer_format",
                record: None,
            },
            Ok(mut record) => {
                for item in record.items.values_mut() {
                    item.files.retain(|f| is_card_relative(&f.path));
                }
                FullRecord {
                    state: "ok",
                    record: Some(record),
                }
            }
        },
    }
}

/// The record with "leave this one alone" set (or cleared) for one item, or None when it already is that way. An item the record does not know
/// gets an entry that holds nothing but the flag (no version, no files), and clearing the flag removes an entry that holds nothing else, so the
/// record never claims to know something it does not. Pure: the caller writes the text.
pub fn with_left_alone(
    record: &InstalledRecord,
    id: &str,
    left_alone: bool,
) -> Option<InstalledRecord> {
    let key = record
        .items
        .keys()
        .find(|k| k.eq_ignore_ascii_case(id))
        .cloned();
    let mut next = record.clone();
    match (key, left_alone) {
        (Some(key), true) => {
            let entry = next.items.get_mut(&key)?;
            if entry.left_alone {
                return None;
            }
            entry.left_alone = true;
        }
        (None, true) => {
            next.items.insert(
                id.to_ascii_lowercase(),
                RecordItem {
                    left_alone: true,
                    ..RecordItem::default()
                },
            );
        }
        (Some(key), false) => {
            let entry = next.items.get_mut(&key)?;
            if !entry.left_alone {
                return None;
            }
            entry.left_alone = false;
            let bare = RecordItem::default();
            if *entry == bare {
                next.items.remove(&key);
            }
        }
        (None, false) => return None,
    }
    Some(next)
}

/// The record as the text that goes on the card (pretty, with a closing newline).
pub fn record_text(record: &InstalledRecord) -> String {
    let mut text = serde_json::to_string_pretty(record).unwrap_or_default();
    text.push('\n');
    text
}

fn read_small(path: &Path) -> Result<Option<String>, &'static str> {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("unreadable"),
        Ok(meta) if !meta.is_file() => Ok(None),
        Ok(meta) if meta.len() > MAX_FILE_BYTES => Err("too_large"),
        Ok(_) => std::fs::read_to_string(path)
            .map(Some)
            .map_err(|_| "unreadable"),
    }
}

/// Reads this app's record from a mounted card.
pub fn read_record(root: &Path) -> RecordRead {
    match read_small(&root.join(RECORD_PATH)) {
        Ok(None) => RecordRead::empty("none"),
        Ok(Some(text)) => parse_record(&text),
        Err(state) => RecordRead::empty(state),
    }
}

// ---------------------------------------------------------------------------------------------
// libget (the Homebrew App Store)

/// A repository libget knows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibgetRepo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub enabled: bool,
}

/// One file line of libget's `manifest.install`: `U: path` (replaced on update) or `G: path` (kept).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LibgetFile {
    pub mode: String,
    pub path: String,
}

/// One package libget has recorded as installed.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LibgetPackage {
    /// The package name (the folder name under `packages/`).
    pub name: String,
    pub title: Option<String>,
    pub version: Option<String>,
    pub category: Option<String>,
    pub files: Vec<LibgetFile>,
}

/// What libget's folder holds.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LibgetRead {
    /// The folder was found.
    pub present: bool,
    /// Below the card root (None when not present).
    pub folder: Option<String>,
    pub repos: Vec<LibgetRepo>,
    pub packages: Vec<LibgetPackage>,
    pub problems: Vec<String>,
}

impl LibgetRead {
    /// The result for a card with no libget folder (or none that could be read).
    pub fn absent() -> Self {
        Self {
            present: false,
            folder: None,
            repos: Vec::new(),
            packages: Vec::new(),
            problems: Vec::new(),
        }
    }
}

/// Parses `manifest.install`: one `<letter>: <path>` per line; blank lines are skipped, anything else is dropped.
pub fn parse_manifest_install(text: &str) -> Vec<LibgetFile> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (mode, path) = line.split_once(':')?;
            let mode = mode.trim();
            let path = path.trim().trim_start_matches('/');
            (mode.len() == 1
                && mode.chars().all(|c| c.is_ascii_alphabetic())
                && is_card_relative(path))
            .then(|| LibgetFile {
                mode: mode.to_ascii_uppercase(),
                path: path.to_string(),
            })
        })
        .collect()
}

/// Reads the package record of one package folder.
fn read_package(dir: &Path, name: &str, problems: &mut Vec<String>) -> LibgetPackage {
    let info: serde_json::Value = match read_small(&dir.join("info.json")) {
        Ok(Some(text)) => serde_json::from_str(&text).unwrap_or_else(|_| {
            problems.push(format!("{name}: info.json is not readable"));
            serde_json::Value::Null
        }),
        Ok(None) => serde_json::Value::Null,
        Err(_) => {
            problems.push(format!("{name}: info.json could not be read"));
            serde_json::Value::Null
        }
    };
    let text = |key: &str| {
        info.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let files = match read_small(&dir.join("manifest.install")) {
        Ok(Some(text)) => parse_manifest_install(&text),
        _ => Vec::new(),
    };
    LibgetPackage {
        name: name.to_string(),
        title: text("title"),
        version: text("version"),
        category: text("category"),
        files,
    }
}

/// Reads libget's records from a mounted card. Absent folder: `present: false`, nothing else.
pub fn read_libget(root: &Path) -> LibgetRead {
    let found = LIBGET_DIRS
        .iter()
        .find(|dir| root.join(dir).is_dir())
        .copied();
    let Some(folder) = found else {
        return LibgetRead::absent();
    };
    let base = root.join(folder);
    let mut problems = Vec::new();
    let repos = match read_small(&base.join("repos.json")) {
        Ok(Some(text)) => serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("repos")
                    .and_then(|r| serde_json::from_value::<Vec<LibgetRepo>>(r.clone()).ok())
            })
            .unwrap_or_else(|| {
                problems.push("repos.json is not readable".to_string());
                Vec::new()
            }),
        _ => Vec::new(),
    };
    let mut packages = Vec::new();
    if let Ok(entries) = std::fs::read_dir(base.join("packages")) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        if names.len() > MAX_ITEMS {
            problems.push(format!("only the first {MAX_ITEMS} packages were read"));
            names.truncate(MAX_ITEMS);
        }
        for name in names {
            packages.push(read_package(
                &base.join("packages").join(&name),
                &name,
                &mut problems,
            ));
        }
    }
    LibgetRead {
        present: true,
        folder: Some(folder.to_string()),
        repos,
        packages,
        problems,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = r#"{ "version": 1, "tool": "switch-sd-mgr 7.1.0",
      "items": {
        "atmosphere": { "origin": { "kind": "github", "repo": "Atmosphere-NX/Atmosphere" },
          "version": "1.12.2", "installed_at": "2026-11-28T18:02:11Z",
          "asset": { "name": "atmosphere.zip", "sha256": "aa" },
          "files": [ { "path": "atmosphere/package3", "sha256": "bb", "mode": "U" } ],
          "left_alone": false },
        "checkpoint": { "origin": { "kind": "appstore", "repo": "https://switch.cdn.fortheusers.org", "name": "Checkpoint" },
          "version": "3.8.0", "installed_at": "2026-11-28T18:03:00Z", "asset": { "name": "Checkpoint.zip", "md5": "cc" },
          "files": [ { "path": "switch/Checkpoint/Checkpoint.nro", "sha256": "dd", "mode": "U" },
                     { "path": "../outside.txt" }, { "path": "/etc/passwd" } ],
          "future_field": 1 } } }"#;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-cardrecord-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_record_is_read_with_origins_versions_and_counted_files() {
        let read = parse_record(RECORD);
        assert_eq!(read.state, "ok");
        assert_eq!(read.tool.as_deref(), Some("switch-sd-mgr 7.1.0"));
        let ids: Vec<&str> = read.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["atmosphere", "checkpoint"]);
        let atmosphere = &read.items[0];
        assert_eq!(atmosphere.origin.kind, "github");
        assert_eq!(
            atmosphere.origin.repo.as_deref(),
            Some("Atmosphere-NX/Atmosphere")
        );
        assert_eq!(atmosphere.version.as_deref(), Some("1.12.2"));
        assert_eq!(atmosphere.files, 1);
        assert!(!atmosphere.left_alone);
    }

    #[test]
    fn leave_this_one_alone_is_set_and_cleared_without_inventing_what_the_record_does_not_know() {
        let mut record = InstalledRecord {
            version: 1,
            ..Default::default()
        };
        record.items.insert(
            "atmosphere".into(),
            RecordItem {
                version: Some("1.12.1".into()),
                files: vec![RecordFile {
                    path: "atmosphere/package3".into(),
                    sha256: None,
                    mode: None,
                }],
                ..Default::default()
            },
        );
        // A known item keeps everything it had and gains the flag.
        let left = with_left_alone(&record, "Atmosphere", true).unwrap();
        assert!(left.items["atmosphere"].left_alone);
        assert_eq!(left.items["atmosphere"].version.as_deref(), Some("1.12.1"));
        assert_eq!(left.items["atmosphere"].files.len(), 1);
        // Already so: nothing to write.
        assert!(with_left_alone(&left, "atmosphere", true).is_none());
        assert!(with_left_alone(&record, "atmosphere", false).is_none());
        assert!(with_left_alone(&record, "nothing-here", false).is_none());
        // Clearing it keeps what the item knew.
        let back = with_left_alone(&left, "atmosphere", false).unwrap();
        assert!(!back.items["atmosphere"].left_alone);
        assert_eq!(back, record);
        // An item the record does not know gets a bare entry, and clearing the flag removes it again.
        let hekate = with_left_alone(&record, "hekate", true).unwrap();
        assert_eq!(
            hekate.items["hekate"],
            RecordItem {
                left_alone: true,
                ..Default::default()
            }
        );
        let gone = with_left_alone(&hekate, "hekate", false).unwrap();
        assert!(!gone.items.contains_key("hekate"));
        assert_eq!(gone, record);
        // The text round-trips through the reader as a left-alone item.
        let read = parse_record(&record_text(&hekate));
        assert!(read.items.iter().any(|i| i.id == "hekate" && i.left_alone));
    }

    #[test]
    fn paths_that_leave_the_card_are_dropped_and_counted() {
        let read = parse_record(RECORD);
        let checkpoint = &read.items[1];
        assert_eq!(checkpoint.files, 1, "only the path inside the card is kept");
        assert!(
            read.problems
                .iter()
                .any(|p| p.contains("checkpoint") && p.contains("2"))
        );
        for bad in ["", "/a", "a/../b", "a//b", "C:/x", "a\\b", "./a", ".."] {
            assert!(!is_card_relative(bad), "{bad:?}");
        }
        assert!(is_card_relative("switch/app/app.nro"));
    }

    #[test]
    fn junk_a_newer_format_and_a_missing_version_are_named_not_guessed() {
        assert_eq!(parse_record("not json").state, "unreadable");
        assert_eq!(parse_record("{}").state, "unreadable");
        assert_eq!(
            parse_record(r#"{"version": 0, "items": {}}"#).state,
            "unreadable"
        );
        let newer = parse_record(r#"{"version": 2, "tool": "later", "items": {"x": {}}}"#);
        assert_eq!(newer.state, "newer_format");
        assert!(newer.items.is_empty(), "a newer format is not interpreted");
        assert_eq!(newer.version, Some(2));
        let empty = parse_record(r#"{"version": 1}"#);
        assert_eq!((empty.state, empty.items.len()), ("ok", 0));
    }

    #[test]
    fn the_record_is_found_on_the_card_and_a_missing_one_says_none() {
        let root = temp("record");
        assert_eq!(read_record(&root).state, "none");
        let path = root.join(RECORD_PATH);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, RECORD).unwrap();
        let read = read_record(&root);
        assert_eq!(
            (read.state, read.items.len(), read.path),
            ("ok", 2, RECORD_PATH)
        );
        std::fs::write(&path, vec![b' '; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        assert_eq!(read_record(&root).state, "too_large");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn manifest_install_lines_keep_their_mode_and_drop_unsafe_paths() {
        let files = parse_manifest_install(
            "U: switch/Checkpoint/Checkpoint.nro\nG: config/checkpoint/config.json\n\nbad line\nU: ../x\nUU: a/b\n",
        );
        assert_eq!(
            files,
            vec![
                LibgetFile {
                    mode: "U".into(),
                    path: "switch/Checkpoint/Checkpoint.nro".into()
                },
                LibgetFile {
                    mode: "G".into(),
                    path: "config/checkpoint/config.json".into()
                },
            ]
        );
    }

    #[test]
    fn libget_records_are_read_from_its_folder() {
        let root = temp("libget");
        assert!(!read_libget(&root).present);
        let base = root.join("switch/.get");
        std::fs::create_dir_all(base.join("packages/Checkpoint")).unwrap();
        std::fs::create_dir_all(base.join("packages/Empty")).unwrap();
        std::fs::write(
            base.join("repos.json"),
            r#"{"repos":[{"name":"Default Repo","url":"https://switch.cdn.fortheusers.org","type":"get","enabled":true}]}"#,
        )
        .unwrap();
        std::fs::write(
            base.join("packages/Checkpoint/info.json"),
            r#"{"title":"Checkpoint","version":"5.3.0","category":"tool","license":"GPLv3"}"#,
        )
        .unwrap();
        std::fs::write(
            base.join("packages/Checkpoint/manifest.install"),
            "U: switch/Checkpoint/Checkpoint.nro\n",
        )
        .unwrap();
        let read = read_libget(&root);
        assert!(read.present);
        assert_eq!(read.folder.as_deref(), Some("switch/.get"));
        assert_eq!(read.repos.len(), 1);
        assert_eq!(read.repos[0].url, "https://switch.cdn.fortheusers.org");
        assert!(read.repos[0].enabled);
        let names: Vec<&str> = read.packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["Checkpoint", "Empty"]);
        assert_eq!(read.packages[0].version.as_deref(), Some("5.3.0"));
        assert_eq!(read.packages[0].files.len(), 1);
        assert_eq!(
            read.packages[1].version, None,
            "a package with no record says nothing"
        );
        assert!(read.problems.is_empty());
        // The folder the real card has: present, with no packages yet.
        let _ = std::fs::remove_file(base.join("packages/Checkpoint/info.json"));
        std::fs::write(base.join("packages/Empty/info.json"), "not json").unwrap();
        let again = read_libget(&root);
        assert!(again.problems.iter().any(|p| p.starts_with("Empty")));
        let _ = std::fs::remove_dir_all(root);
    }
}
