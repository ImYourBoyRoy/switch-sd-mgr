// ./src-tauri/src/core/labfiles.rs
//! The file-level lab tools: a deterministic manifest of a card folder and the comparison of two manifests.
//! Operational Notes: this is what the first hardware labs did by hand with `find | sha256sum | diff`. A manifest lists every file below a
//! folder (relative path with `/`, size, SHA-256) and every sub-folder, sorted by path, with no time, no host and no source name in it, so the
//! same card state always gives the same bytes. `Nintendo/` (console data, huge and changed by the console) and the junk an operating system
//! adds to a mounted card (`System Volume Information`, recycle bins, `.DS_Store`) are left out by default. A file that looks like a key file
//! (`*.keys` and the like) is listed with its size but is NEVER READ: its hash is `null` and the manifest says it was skipped. A link is not
//! followed; it is listed under `skipped`. `diff` compares two manifests and reports what was added, removed or changed (with both hashes) and
//! which folders appeared or vanished; the command exits 1 when they differ. Nothing here ever writes to the folder it reads.
use super::carewrite::sha256_file;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const MANIFEST_VERSION: u32 = 1;

/// One file of a manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    /// Below the folder, with `/`.
    pub path: String,
    pub size: u64,
    /// Lower-case hex SHA-256; `None` for a file that was deliberately not read (a key file).
    pub sha256: Option<String>,
}

/// Something that was seen and not listed as a file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Skipped {
    pub path: String,
    /// `link` (not followed) or `unreadable`.
    pub reason: String,
}

/// The whole manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub version: u32,
    /// What was left out on purpose (top-level names, as written here).
    pub excluded: Vec<String>,
    pub files: Vec<Entry>,
    pub dirs: Vec<String>,
    #[serde(default)]
    pub skipped: Vec<Skipped>,
    pub files_total: usize,
    pub bytes_total: u64,
}

/// What to leave out.
#[derive(Debug, Clone, Copy, Default)]
pub struct CaptureOptions {
    /// List `Nintendo/` too (off by default: console data).
    pub include_nintendo: bool,
}

/// Top-level names an operating system adds to a mounted card; never part of a lab's state.
fn is_os_junk(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "system volume information"
            | "$recycle.bin"
            | ".fseventsd"
            | ".spotlight-v100"
            | ".trashes"
            | "lost+found"
    ) || name_lower.starts_with(".trash-")
}

/// A file that must never be read: it may hold console keys.
pub fn is_key_file(name_lower: &str) -> bool {
    name_lower.ends_with(".keys")
        || name_lower.ends_with(".key")
        || matches!(name_lower, "keys.txt" | "key_retail.bin" | "prod.keys")
}

/// Reads the folder (read-only) and builds the manifest.
pub fn capture(root: &Path, options: &CaptureOptions) -> Result<Manifest, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder.", root.display()));
    }
    let mut excluded: Vec<String> = vec![
        "System Volume Information".into(),
        "$RECYCLE.BIN".into(),
        ".DS_Store".into(),
    ];
    if !options.include_nintendo {
        excluded.insert(0, "Nintendo".into());
    }
    let mut files: BTreeMap<String, Entry> = BTreeMap::new();
    let mut dirs: Vec<String> = Vec::new();
    let mut skipped: Vec<Skipped> = Vec::new();
    let mut walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter();
    while let Some(next) = walker.next() {
        let entry = match next {
            Ok(entry) => entry,
            Err(error) => {
                skipped.push(Skipped {
                    path: error
                        .path()
                        .and_then(|p| p.strip_prefix(root).ok())
                        .map_or_else(String::new, |p| p.to_string_lossy().replace('\\', "/")),
                    reason: "unreadable".into(),
                });
                continue;
            }
        };
        let rel = entry
            .path()
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let top_level = entry.depth() == 1;
        if top_level
            && entry.file_type().is_dir()
            && (is_os_junk(&name_lower) || (name_lower == "nintendo" && !options.include_nintendo))
        {
            walker.skip_current_dir();
            continue;
        }
        if name_lower == ".ds_store" {
            continue;
        }
        let kind = entry.file_type();
        if kind.is_symlink() {
            skipped.push(Skipped {
                path: rel,
                reason: "link".into(),
            });
        } else if kind.is_dir() {
            dirs.push(rel);
        } else if kind.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let sha256 = if is_key_file(&name_lower) {
                None
            } else {
                match sha256_file(entry.path()) {
                    Ok(blob) => Some(blob.sha256),
                    Err(_) => {
                        skipped.push(Skipped {
                            path: rel,
                            reason: "unreadable".into(),
                        });
                        continue;
                    }
                }
            };
            files.insert(
                rel.clone(),
                Entry {
                    path: rel,
                    size,
                    sha256,
                },
            );
        }
    }
    dirs.sort();
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    let files: Vec<Entry> = files.into_values().collect();
    Ok(Manifest {
        version: MANIFEST_VERSION,
        excluded,
        files_total: files.len(),
        bytes_total: files.iter().map(|f| f.size).sum(),
        files,
        dirs,
        skipped,
    })
}

/// The manifest as the text that is saved (pretty, with a closing newline): the same state always gives the same text.
pub fn to_text(manifest: &Manifest) -> String {
    let mut text = serde_json::to_string_pretty(manifest).unwrap_or_default();
    text.push('\n');
    text
}

/// Saves a manifest to a NEW file (an existing file is never overwritten).
pub fn save(manifest: &Manifest, out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!(
            "{} already exists, and a manifest is never overwritten.",
            out.display()
        ));
    }
    super::utils::atomic_write(out, to_text(manifest).as_bytes())
        .map_err(|e| format!("{} could not be written: {e}", out.display()))
}

pub fn load(path: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    let manifest: Manifest = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a lab manifest: {e}", path.display()))?;
    if manifest.version != MANIFEST_VERSION {
        return Err(format!(
            "{} was made by another version of this tool.",
            path.display()
        ));
    }
    Ok(manifest)
}

/// How one file looks on one side of a comparison.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileRef {
    pub size: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    pub before: FileRef,
    pub after: FileRef,
}

/// What differs between two manifests.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FilesDiff {
    pub identical: bool,
    pub added: Vec<Entry>,
    pub removed: Vec<Entry>,
    pub changed: Vec<Changed>,
    pub dirs_added: Vec<String>,
    pub dirs_removed: Vec<String>,
    pub files_before: usize,
    pub files_after: usize,
}

impl FilesDiff {
    /// The paths that were added, removed or changed, sorted (handy for asserting an exact result).
    pub fn paths(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        (
            self.added.iter().map(|e| e.path.clone()).collect(),
            self.removed.iter().map(|e| e.path.clone()).collect(),
            self.changed.iter().map(|c| c.path.clone()).collect(),
        )
    }
}

pub fn diff(before: &Manifest, after: &Manifest) -> FilesDiff {
    let old: BTreeMap<&str, &Entry> = before.files.iter().map(|e| (e.path.as_str(), e)).collect();
    let new: BTreeMap<&str, &Entry> = after.files.iter().map(|e| (e.path.as_str(), e)).collect();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (path, entry) in &new {
        match old.get(path) {
            None => added.push((*entry).clone()),
            Some(was) if was.size != entry.size || was.sha256 != entry.sha256 => {
                changed.push(Changed {
                    path: (*path).to_string(),
                    before: FileRef {
                        size: was.size,
                        sha256: was.sha256.clone(),
                    },
                    after: FileRef {
                        size: entry.size,
                        sha256: entry.sha256.clone(),
                    },
                })
            }
            Some(_) => {}
        }
    }
    for (path, entry) in &old {
        if !new.contains_key(path) {
            removed.push((*entry).clone());
        }
    }
    let dirs_added: Vec<String> = after
        .dirs
        .iter()
        .filter(|d| !before.dirs.contains(d))
        .cloned()
        .collect();
    let dirs_removed: Vec<String> = before
        .dirs
        .iter()
        .filter(|d| !after.dirs.contains(d))
        .cloned()
        .collect();
    FilesDiff {
        identical: added.is_empty()
            && removed.is_empty()
            && changed.is_empty()
            && dirs_added.is_empty()
            && dirs_removed.is_empty(),
        added,
        removed,
        changed,
        dirs_added,
        dirs_removed,
        files_before: before.files.len(),
        files_after: after.files.len(),
    }
}

fn short(sha: &Option<String>) -> String {
    sha.as_deref()
        .map_or_else(|| "not read".to_string(), |s| s.chars().take(12).collect())
}

/// The comparison in plain words, one line per difference.
pub fn render_text(diff: &FilesDiff) -> String {
    if diff.identical {
        return format!(
            "Identical: {} files, and no folder appeared or vanished.\n",
            diff.files_after
        );
    }
    let mut out = format!(
        "Different: {} files before, {} after.\n",
        diff.files_before, diff.files_after
    );
    if !diff.added.is_empty() {
        out.push_str(&format!("Added ({}):\n", diff.added.len()));
        for e in &diff.added {
            out.push_str(&format!(
                "  + {}  {} bytes  {}\n",
                e.path,
                e.size,
                short(&e.sha256)
            ));
        }
    }
    if !diff.removed.is_empty() {
        out.push_str(&format!("Removed ({}):\n", diff.removed.len()));
        for e in &diff.removed {
            out.push_str(&format!(
                "  - {}  {} bytes  {}\n",
                e.path,
                e.size,
                short(&e.sha256)
            ));
        }
    }
    if !diff.changed.is_empty() {
        out.push_str(&format!("Changed ({}):\n", diff.changed.len()));
        for c in &diff.changed {
            out.push_str(&format!(
                "  ~ {}  {} -> {} bytes  {} -> {}\n",
                c.path,
                c.before.size,
                c.after.size,
                short(&c.before.sha256),
                short(&c.after.sha256)
            ));
        }
    }
    for (title, list) in [
        ("Folders added", &diff.dirs_added),
        ("Folders removed", &diff.dirs_removed),
    ] {
        if !list.is_empty() {
            out.push_str(&format!("{title} ({}):\n", list.len()));
            for d in list {
                out.push_str(&format!("  {d}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(name: &str) -> std::path::PathBuf {
        crate::core::labfake::work_dir(name).unwrap()
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_manifest_is_sorted_leaves_out_console_data_and_never_reads_a_key_file() {
        let base = folder("manifest");
        put(&base, "switch/b.nro", b"b");
        put(&base, "switch/a.nro", b"a");
        put(&base, "atmosphere/package3", b"p3");
        put(&base, "Nintendo/Contents/registered/x", b"console");
        put(&base, "System Volume Information/junk", b"junk");
        put(&base, ".DS_Store", b"junk");
        put(&base, "switch/prod.keys", b"master_key_00 = secret");
        fs::create_dir_all(base.join("empty")).unwrap();
        let manifest = capture(&base, &CaptureOptions::default()).unwrap();
        let paths: Vec<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "atmosphere/package3",
                "switch/a.nro",
                "switch/b.nro",
                "switch/prod.keys"
            ]
        );
        assert_eq!(manifest.dirs, vec!["atmosphere", "empty", "switch"]);
        // The key file is listed by size and never read.
        let keys = manifest.files.last().unwrap();
        assert_eq!((keys.size, keys.sha256.clone()), (22, None));
        assert!(!to_text(&manifest).contains("secret"));
        // The same state gives the same text; Nintendo is listed only on request.
        assert_eq!(
            to_text(&manifest),
            to_text(&capture(&base, &CaptureOptions::default()).unwrap())
        );
        let with = capture(
            &base,
            &CaptureOptions {
                include_nintendo: true,
            },
        )
        .unwrap();
        assert!(
            with.files
                .iter()
                .any(|f| f.path == "Nintendo/Contents/registered/x")
        );
        assert!(
            with.files
                .iter()
                .all(|f| !f.path.starts_with("System Volume Information"))
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_diff_names_added_removed_and_changed_files_and_folders_and_equals_itself() {
        let base = folder("diff");
        put(&base, "keep.bin", b"keep");
        put(&base, "change.bin", b"before");
        put(&base, "gone.bin", b"gone");
        let before = capture(&base, &CaptureOptions::default()).unwrap();
        assert!(diff(&before, &before).identical);
        put(&base, "change.bin", b"after!");
        put(&base, "new/dir/new.bin", b"new");
        fs::remove_file(base.join("gone.bin")).unwrap();
        let after = capture(&base, &CaptureOptions::default()).unwrap();
        let d = diff(&before, &after);
        assert!(!d.identical);
        assert_eq!(
            d.paths(),
            (
                vec!["new/dir/new.bin".to_string()],
                vec!["gone.bin".to_string()],
                vec!["change.bin".to_string()]
            )
        );
        assert_eq!(d.dirs_added, vec!["new", "new/dir"]);
        assert!(d.dirs_removed.is_empty());
        assert_ne!(
            d.changed[0].before.sha256, d.changed[0].after.sha256,
            "both hashes are shown"
        );
        let text = render_text(&d);
        assert!(text.contains("+ new/dir/new.bin") && text.contains("- gone.bin"));
        assert!(text.contains("~ change.bin"));
        // A leftover empty folder alone is a difference too.
        let _ = fs::remove_file(base.join("new/dir/new.bin"));
        let leftover = capture(&base, &CaptureOptions::default()).unwrap();
        let d2 = diff(&before, &leftover);
        assert!(!d2.identical && d2.dirs_added == vec!["new", "new/dir"]);
        // Saved, loaded and never overwritten.
        let file = base.join("manifest.json");
        let outside = folder("diff-out");
        let saved = outside.join("m.json");
        save(&before, &saved).unwrap();
        assert!(save(&before, &saved).is_err());
        assert_eq!(load(&saved).unwrap(), before);
        let _ = fs::remove_file(file);
        let _ = fs::remove_dir_all(base);
        let _ = fs::remove_dir_all(outside);
    }
}
