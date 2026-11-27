// ./src-tauri/src/core/sdbackup.rs
//! Verified folder backup of a Switch SD card. Operational Notes: the card is only read. The
//! backup is a plain mirror in a destination folder with a SHA-256 manifest, so it can be
//! checked later with `verify_backup` or any `sha256sum -c`. Installed games
//! (`emuMMC/*/Nintendo`) and files above a size cap are skipped by default; both are listed in
//! the report so nothing is silently left out. The raw emuMMC partition is outside any folder
//! and is not covered. Backups can contain console keys, so they are created owner-only.
use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

/// A backup needs at least this multiple of its own size free on the destination.
pub const FREE_SPACE_FACTOR: u64 = 3;
pub const DEFAULT_MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const MANIFEST_NAME: &str = "SHA256SUMS";
const INFO_NAME: &str = "BACKUP-INFO.json";
const IGNORED_TOP_LEVEL: [&str; 6] = [
    "system volume information",
    "$recycle.bin",
    ".trashes",
    ".fseventsd",
    ".spotlight-v100",
    "found.000",
];

#[derive(Debug, Clone)]
pub struct BackupOptions {
    pub max_file_bytes: u64,
    /// Back up installed games under emuMMC/*/Nintendo (usually hundreds of GB).
    pub include_games: bool,
}

impl Default for BackupOptions {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            include_games: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedFile {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkippedItem {
    pub path: String,
    pub bytes: u64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupPlan {
    pub source: String,
    pub files: Vec<PlannedFile>,
    pub total_bytes: u64,
    pub skipped: Vec<SkippedItem>,
    pub skipped_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupReport {
    pub destination: String,
    pub files: usize,
    pub bytes: u64,
    pub skipped: Vec<SkippedItem>,
    pub verified: bool,
    pub mismatches: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub checked: usize,
    pub mismatches: Vec<String>,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
}

impl VerifyReport {
    pub fn is_clean(&self) -> bool {
        self.mismatches.is_empty() && self.missing.is_empty()
    }
}

fn relative_slash(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Lists what would be copied, with sizes and the reason for every skipped item.
pub fn plan_backup(source: &Path, options: &BackupOptions) -> Result<BackupPlan> {
    if !source.is_dir() {
        bail!("{} is not a readable folder", source.display());
    }
    let mut files = Vec::new();
    let mut skipped: Vec<SkippedItem> = Vec::new();
    let mut walker = walkdir::WalkDir::new(source)
        .follow_links(false)
        .into_iter();
    while let Some(entry) = walker.next() {
        let entry = entry?;
        let relative = entry.path().strip_prefix(source)?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let path = relative_slash(relative);
        let lower = path.to_lowercase();
        let parts: Vec<&str> = lower.split('/').collect();
        if parts.len() == 1 && IGNORED_TOP_LEVEL.contains(&parts[0]) {
            if entry.file_type().is_dir() {
                walker.skip_current_dir();
            }
            continue;
        }
        let is_games = parts.len() == 3 && parts[0] == "emummc" && parts[2] == "nintendo";
        if is_games && entry.file_type().is_dir() {
            walker.skip_current_dir();
            if !options.include_games {
                let bytes = walkdir::WalkDir::new(entry.path())
                    .into_iter()
                    .filter_map(Result::ok)
                    .filter(|e| e.file_type().is_file())
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum();
                skipped.push(SkippedItem {
                    path,
                    bytes,
                    reason: "installed games and saves of the emuMMC (use --include-games to copy)"
                        .to_string(),
                });
                continue;
            }
            // Included: re-walk it ourselves because we skipped the directory above.
            for inner in walkdir::WalkDir::new(entry.path()).follow_links(false) {
                let inner = inner?;
                if inner.file_type().is_file() {
                    let bytes = inner.metadata()?.len();
                    let inner_path = relative_slash(inner.path().strip_prefix(source)?);
                    if bytes > options.max_file_bytes {
                        skipped.push(SkippedItem {
                            path: inner_path,
                            bytes,
                            reason: "larger than the per-file size cap".to_string(),
                        });
                    } else {
                        files.push(PlannedFile {
                            path: inner_path,
                            bytes,
                        });
                    }
                }
            }
            continue;
        }
        if entry.file_type().is_file() {
            let bytes = entry.metadata()?.len();
            if bytes > options.max_file_bytes {
                skipped.push(SkippedItem {
                    path,
                    bytes,
                    reason: "larger than the per-file size cap".to_string(),
                });
            } else {
                files.push(PlannedFile { path, bytes });
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let total_bytes = files.iter().map(|f| f.bytes).sum();
    let skipped_bytes = skipped.iter().map(|s| s.bytes).sum();
    Ok(BackupPlan {
        source: source.display().to_string(),
        files,
        total_bytes,
        skipped,
        skipped_bytes,
    })
}

/// Refuses a destination that is inside the source or lacks the free space a backup needs.
pub fn check_destination(
    source: &Path,
    destination: &Path,
    plan: &BackupPlan,
    free_bytes: Option<u64>,
    force: bool,
) -> Result<()> {
    let source = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let mut probe = destination.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            break;
        }
    }
    let probe = probe.canonicalize().unwrap_or(probe);
    if probe.starts_with(&source) {
        bail!("The destination is inside the card being backed up");
    }
    if destination.exists() && fs::read_dir(destination)?.next().is_some() {
        bail!(
            "{} already exists and is not empty; choose a new folder",
            destination.display()
        );
    }
    match free_bytes {
        Some(free) if free < plan.total_bytes.saturating_mul(FREE_SPACE_FACTOR) && !force => bail!(
            "Not enough free space: the backup needs {} bytes and {} are free (need {}x headroom; --force overrides)",
            plan.total_bytes,
            free,
            FREE_SPACE_FACTOR
        ),
        Some(free) if free < plan.total_bytes => {
            bail!("Not enough free space even with --force: {free} bytes free")
        }
        _ => Ok(()),
    }
}

fn hash_copy(from: &Path, to: &Path) -> Result<String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut input =
        File::open(from).with_context(|| format!("Unable to read {}", from.display()))?;
    let mut output =
        File::create(to).with_context(|| format!("Unable to write {}", to.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
    }
    output.sync_all()?;
    if let Ok(modified) = fs::metadata(from).and_then(|m| m.modified()) {
        let _ = output.set_modified(modified);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn hash_file(path: &Path) -> Result<String> {
    let mut input = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(unix)]
fn restrict_permissions(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
    {
        let mode = if entry.file_type().is_dir() {
            0o700
        } else {
            0o600
        };
        let _ = fs::set_permissions(entry.path(), fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn restrict_permissions(_root: &Path) {}

/// Copies the planned files, writes the manifest, re-reads the destination and confirms every
/// hash. The card is never written to.
pub fn run_backup(source: &Path, destination: &Path, plan: &BackupPlan) -> Result<BackupReport> {
    fs::create_dir_all(destination)?;
    let mut sums: BTreeMap<String, String> = BTreeMap::new();
    for file in &plan.files {
        let from = source.join(&file.path);
        let to = destination.join(&file.path);
        sums.insert(file.path.clone(), hash_copy(&from, &to)?);
    }
    let mut manifest = String::new();
    for (path, hash) in &sums {
        manifest.push_str(&format!("{hash}  ./{path}\n"));
    }
    fs::write(destination.join(MANIFEST_NAME), manifest)?;
    fs::write(
        destination.join(INFO_NAME),
        serde_json::to_string_pretty(&serde_json::json!({
            "tool": "switch-sd-mgr",
            "source": plan.source,
            "files": plan.files.len(),
            "bytes": plan.total_bytes,
            "skipped": plan.skipped,
            "note": "Mirror of the card's folders. The raw emuMMC partition is not included. Contains console keys; keep private.",
        }))?,
    )?;
    let verify = verify_backup(destination)?;
    restrict_permissions(destination);
    Ok(BackupReport {
        destination: destination.display().to_string(),
        files: plan.files.len(),
        bytes: plan.total_bytes,
        skipped: plan.skipped.clone(),
        verified: verify.is_clean(),
        mismatches: verify.mismatches,
    })
}

/// Re-hashes every file listed in a backup's manifest.
pub fn verify_backup(destination: &Path) -> Result<VerifyReport> {
    let text = fs::read_to_string(destination.join(MANIFEST_NAME))
        .with_context(|| format!("{} has no {MANIFEST_NAME}", destination.display()))?;
    let mut listed = BTreeMap::new();
    for line in text.lines() {
        let Some((hash, path)) = line.split_once("  ") else {
            continue;
        };
        listed.insert(path.trim_start_matches("./").to_string(), hash.to_string());
    }
    let mut report = VerifyReport {
        checked: 0,
        mismatches: Vec::new(),
        missing: Vec::new(),
        extra: Vec::new(),
    };
    for (path, expected) in &listed {
        let full = destination.join(path);
        if !full.is_file() {
            report.missing.push(path.clone());
            continue;
        }
        report.checked += 1;
        if hash_file(&full)? != *expected {
            report.mismatches.push(path.clone());
        }
    }
    for entry in walkdir::WalkDir::new(destination)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = relative_slash(entry.path().strip_prefix(destination)?);
        if relative != MANIFEST_NAME && relative != INFO_NAME && !listed.contains_key(&relative) {
            report.extra.push(relative);
        }
    }
    Ok(report)
}

pub fn default_backup_root() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("switch-sd-backups")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "switch-sd-mgr-sdbackup-{}-{name}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn file(&self, path: &str, content: &[u8]) {
            let full = self.0.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fake_card(name: &str) -> Scratch {
        let sd = Scratch::new(name);
        sd.file("atmosphere/package3", b"pkg");
        sd.file("bootloader/hekate_ipl.ini", b"[config]\n");
        sd.file("switch/prod.keys", b"secret");
        sd.file("emuMMC/emummc.ini", b"[emummc]\nenabled=1\n");
        sd.file("emuMMC/RAW1/raw_based", b"RAW1");
        sd.file("emuMMC/RAW1/Nintendo/Contents/game.nca", &[7u8; 5000]);
        sd.file("System Volume Information/junk", b"x");
        sd.file("backup/ABC/rawnand.bin.00", &vec![1u8; 4096]);
        sd
    }

    #[test]
    fn plan_skips_games_junk_and_oversized_files_and_says_why() {
        let sd = fake_card("plan");
        let plan = plan_backup(
            &sd.0,
            &BackupOptions {
                max_file_bytes: 2048,
                include_games: false,
            },
        )
        .unwrap();
        let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&"atmosphere/package3"));
        assert!(paths.contains(&"emuMMC/emummc.ini"));
        assert!(
            !paths
                .iter()
                .any(|p| p.contains("Nintendo") || p.contains("System Volume"))
        );
        let reasons: Vec<&str> = plan.skipped.iter().map(|s| s.reason.as_str()).collect();
        assert!(reasons.iter().any(|r| r.contains("games")));
        assert!(reasons.iter().any(|r| r.contains("size cap")));
        assert_eq!(
            plan.skipped
                .iter()
                .find(|s| s.path.ends_with("Nintendo"))
                .unwrap()
                .bytes,
            5000
        );
    }

    #[test]
    fn games_are_included_only_on_request() {
        let sd = fake_card("games");
        let plan = plan_backup(
            &sd.0,
            &BackupOptions {
                include_games: true,
                ..BackupOptions::default()
            },
        )
        .unwrap();
        assert!(
            plan.files
                .iter()
                .any(|f| f.path == "emuMMC/RAW1/Nintendo/Contents/game.nca")
        );
    }

    #[test]
    fn backup_copies_verifies_and_detects_later_corruption() {
        let sd = fake_card("run");
        let out = Scratch::new("run-out");
        let destination = out.0.join("backup");
        let plan = plan_backup(&sd.0, &BackupOptions::default()).unwrap();
        check_destination(&sd.0, &destination, &plan, Some(u64::MAX), false).unwrap();
        let report = run_backup(&sd.0, &destination, &plan).unwrap();
        assert!(report.verified);
        assert_eq!(
            fs::read(destination.join("switch/prod.keys")).unwrap(),
            b"secret"
        );
        assert!(verify_backup(&destination).unwrap().is_clean());

        fs::write(destination.join("atmosphere/package3"), b"tampered").unwrap();
        fs::remove_file(destination.join("bootloader/hekate_ipl.ini")).unwrap();
        fs::write(destination.join("stray.txt"), b"x").unwrap();
        let broken = verify_backup(&destination).unwrap();
        assert_eq!(broken.mismatches, vec!["atmosphere/package3"]);
        assert_eq!(broken.missing, vec!["bootloader/hekate_ipl.ini"]);
        assert_eq!(broken.extra, vec!["stray.txt"]);
        assert!(!broken.is_clean());
        // The card itself was never touched.
        assert_eq!(fs::read(sd.0.join("atmosphere/package3")).unwrap(), b"pkg");
    }

    #[test]
    fn destination_checks_refuse_unsafe_targets() {
        let sd = fake_card("dest");
        let plan = plan_backup(&sd.0, &BackupOptions::default()).unwrap();
        assert!(
            check_destination(&sd.0, &sd.0.join("inside"), &plan, Some(u64::MAX), false).is_err()
        );
        let out = Scratch::new("dest-out");
        out.file("existing/file", b"x");
        assert!(
            check_destination(&sd.0, &out.0.join("existing"), &plan, Some(u64::MAX), false)
                .is_err()
        );
        let fresh = out.0.join("fresh");
        assert!(check_destination(&sd.0, &fresh, &plan, Some(plan.total_bytes), false).is_err());
        assert!(check_destination(&sd.0, &fresh, &plan, Some(plan.total_bytes), true).is_ok());
        assert!(check_destination(&sd.0, &fresh, &plan, Some(plan.total_bytes - 1), true).is_err());
        assert!(check_destination(&sd.0, &fresh, &plan, Some(plan.total_bytes * 3), false).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn backups_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let sd = fake_card("perm");
        let out = Scratch::new("perm-out");
        let destination = out.0.join("backup");
        let plan = plan_backup(&sd.0, &BackupOptions::default()).unwrap();
        run_backup(&sd.0, &destination, &plan).unwrap();
        let mode = fs::metadata(destination.join("switch/prod.keys"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "group/other must have no access");
    }
}
