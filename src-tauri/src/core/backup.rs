// ./src-tauri/src/core/backup.rs
//! Transactional core SD backup/restore with bounded, traversal-safe ZIP handling.
//! Operational Notes: backups intentionally exclude Nintendo/game data; restores are limited to
//! the same core CFW directories and top-level boot files emitted by this module.
use super::utils;
use anyhow::{Result, anyhow};
use serde::Serialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};
use tracing::warn;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Serialize, Clone)]
struct ProgressPayload {
    progress: u32,
    message: String,
}

pub struct BackupManager {
    sd_root: PathBuf,
}

const MAX_BACKUP_UNCOMPRESSED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_BACKUP_ENTRIES: usize = 50_000;
const CORE_DIRS: [&str; 4] = ["atmosphere", "bootloader", "switch", "retroarch"];
const CORE_FILES: [&str; 3] = ["exosphere.ini", "payload.bin", "boot.dat"];

#[derive(Debug, Serialize, Clone)]
pub struct BackupPreview {
    pub file_count: usize,
    pub uncompressed_bytes: u64,
    pub roots: Vec<String>,
    pub conflict_policy: String,
}

impl BackupManager {
    pub fn new(sd_root: PathBuf) -> Self {
        Self { sd_root }
    }

    pub fn backup_core(&self, zip_path: &Path, app: &AppHandle) -> Result<()> {
        if zip_path.exists() {
            return Err(anyhow!(
                "Backup destination already exists; choose a new filename to avoid overwriting it"
            ));
        }
        if let Some(parent) = zip_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let files_to_zip = self.collect_backup_files()?;
        if files_to_zip.is_empty() {
            return Err(anyhow!(
                "No files found to back up in SD root. Please check your path."
            ));
        }

        let file_name = zip_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow!("Backup destination has no valid filename"))?;
        let nonce = unique_nonce()?;
        let temp_path = zip_path.with_file_name(format!(".{file_name}.part-{nonce}"));
        let result = (|| -> Result<()> {
            let file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .map_err(|e| anyhow!("Failed to create backup file: {e}"))?;
            let mut zip = ZipWriter::new(file);
            let options = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o755);

            for (index, file_path) in files_to_zip.iter().enumerate() {
                let relative_path = file_path
                    .strip_prefix(&self.sd_root)
                    .map_err(|e| anyhow!("Failed to resolve relative path: {e}"))?;
                let relative = utils::safe_relative_path(&relative_path.to_string_lossy())?;
                let name_str = relative.to_string_lossy().replace('\\', "/");
                zip.start_file(name_str, options)
                    .map_err(|e| anyhow!("Failed to add file to zip: {e}"))?;

                let mut input = File::open(file_path)?;
                io::copy(&mut input, &mut zip)?;

                let progress = (((index + 1) * 100) / files_to_zip.len()) as u32;
                let _ = app.emit(
                    "sd-updater://progress",
                    ProgressPayload {
                        progress,
                        message: format!("Zipping: {}/{} files", index + 1, files_to_zip.len()),
                    },
                );
            }

            zip.finish()?.sync_all()?;
            fs::rename(&temp_path, zip_path)
                .map_err(|error| anyhow!("Failed to finalize backup file: {error}"))?;
            Ok(())
        })();

        if let Err(error) = result {
            if let Err(cleanup_error) = fs::remove_file(&temp_path)
                && cleanup_error.kind() != io::ErrorKind::NotFound
            {
                return Err(anyhow!(
                    "Backup failed: {error}; partial archive cleanup also failed: {cleanup_error}"
                ));
            }
            return Err(error);
        }
        Ok(())
    }

    fn collect_backup_files(&self) -> Result<Vec<PathBuf>> {
        let mut files_to_zip = Vec::new();
        for dir in CORE_DIRS {
            let dir_path = utils::safe_join(&self.sd_root, Path::new(dir))?;
            if !dir_path.exists() {
                continue;
            }
            for entry in WalkDir::new(&dir_path) {
                let entry = entry.map_err(|e| anyhow!("Unable to scan backup source: {e}"))?;
                if !entry.file_type().is_file() {
                    continue;
                }
                let relative = entry.path().strip_prefix(&self.sd_root)?;
                let lower = relative.to_string_lossy().replace('\\', "/").to_lowercase();
                if lower
                    .split('/')
                    .any(|part| part == "game_backups" || part == "nintendo")
                {
                    continue;
                }
                files_to_zip.push(entry.path().to_path_buf());
            }
        }
        for file_name in CORE_FILES {
            let file_path = utils::safe_join(&self.sd_root, Path::new(file_name))?;
            if file_path.is_file() {
                files_to_zip.push(file_path);
            }
        }
        Ok(files_to_zip)
    }

    pub fn restore_core(&self, zip_path: &Path, app: &AppHandle) -> Result<()> {
        let preview = self.preview_restore(zip_path)?;
        fs::create_dir_all(&self.sd_root)?;
        let file =
            File::open(zip_path).map_err(|e| anyhow!("Failed to open backup ZIP file: {e}"))?;
        let mut archive = ZipArchive::new(file)?;
        let total_files = archive.len();
        if total_files == 0 {
            return Err(anyhow!("Selected backup ZIP file is empty."));
        }

        let mut uncompressed_bytes = 0u64;
        let mut restore_roots = HashSet::new();
        let mut destination_paths = HashSet::new();
        if total_files > MAX_BACKUP_ENTRIES {
            return Err(anyhow!(
                "Backup ZIP contains too many entries (maximum is {MAX_BACKUP_ENTRIES})"
            ));
        }
        for index in 0..total_files {
            let entry = archive.by_index(index)?;
            let relative = validate_restore_entry(&entry)?;
            if !entry.is_dir() {
                let key = relative.to_string_lossy().replace('\\', "/").to_lowercase();
                if !destination_paths.insert(key.clone()) {
                    return Err(anyhow!(
                        "Backup ZIP contains duplicate destination path: {key}"
                    ));
                }
            }
            let top = relative
                .components()
                .next()
                .and_then(|component| component.as_os_str().to_str())
                .ok_or_else(|| anyhow!("Backup ZIP contains an empty path"))?;
            restore_roots.insert(top.to_string());
            uncompressed_bytes = uncompressed_bytes
                .checked_add(entry.size())
                .ok_or_else(|| anyhow!("Backup ZIP size overflow"))?;
            if uncompressed_bytes > MAX_BACKUP_UNCOMPRESSED_BYTES {
                return Err(anyhow!("Backup ZIP exceeds the 4 GiB uncompressed limit"));
            }
            utils::safe_join(&self.sd_root, &relative)?;
        }

        let nonce = unique_nonce()?;
        let mut renamed = Vec::new();
        let protect_result = (|| -> Result<()> {
            for root in &restore_roots {
                let target = utils::safe_join(&self.sd_root, Path::new(&root))?;
                if !target.exists() {
                    continue;
                }
                let backup = self.sd_root.join(format!(".{root}.restore-backup-{nonce}"));
                fs::rename(&target, &backup)
                    .map_err(|e| anyhow!("Unable to protect existing {root}: {e}"))?;
                renamed.push((target, backup));
            }
            Ok(())
        })();
        if let Err(error) = protect_result {
            let rollback_error = rollback_restore(&renamed, &HashSet::new(), &self.sd_root);
            return match rollback_error {
                Ok(()) => Err(error),
                Err(rollback_error) => Err(anyhow!(
                    "Unable to prepare SD restore: {error}; restoring the previous SD state also failed: {rollback_error}"
                )),
            };
        }

        let extraction = self.extract_archive(&mut archive, total_files, app);
        if let Err(error) = extraction {
            let rollback_error = rollback_restore(&renamed, &restore_roots, &self.sd_root);
            return match rollback_error {
                Ok(()) => Err(anyhow!(
                    "Restore failed; the previous SD state was restored: {error}"
                )),
                Err(rollback_error) => Err(anyhow!(
                    "Restore failed: {error}; restoring the previous SD state also failed: {rollback_error}"
                )),
            };
        }

        for (_, backup) in &renamed {
            if let Err(error) = fs::remove_dir_all(backup).or_else(|error| {
                if backup.is_file() {
                    fs::remove_file(backup)
                } else {
                    Err(error)
                }
            }) {
                warn!(path = %backup.display(), %error, "Restore succeeded but old backup cleanup failed");
                return Err(anyhow!(
                    "Restore completed, but old backup cleanup failed for {}: {error}",
                    backup.display()
                ));
            }
        }
        debug_assert_eq!(preview.file_count, total_files);
        Ok(())
    }

    /// Validate a backup archive without touching the SD card. The UI uses this
    /// before confirmation so the operator sees the exact roots, entry count,
    /// and overwrite policy that will be applied.
    pub fn preview_restore(&self, zip_path: &Path) -> Result<BackupPreview> {
        inspect_restore_archive(zip_path)
    }

    fn extract_archive(
        &self,
        archive: &mut ZipArchive<File>,
        total_files: usize,
        app: &AppHandle,
    ) -> Result<()> {
        for index in 0..total_files {
            let mut entry = archive.by_index(index)?;
            let relative = validate_restore_entry(&entry)?;
            let output = utils::safe_join(&self.sd_root, &relative)?;
            if entry.is_dir() {
                fs::create_dir_all(output)?;
            } else {
                if let Some(parent) = output.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut output_file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&output)?;
                io::copy(&mut entry, &mut output_file)?;
            }

            let progress = (((index + 1) * 100) / total_files) as u32;
            let _ = app.emit(
                "sd-updater://progress",
                ProgressPayload {
                    progress,
                    message: format!("Unzipping: {}/{} files", index + 1, total_files),
                },
            );
        }
        Ok(())
    }
}

fn inspect_restore_archive(zip_path: &Path) -> Result<BackupPreview> {
    let file = File::open(zip_path).map_err(|e| anyhow!("Failed to open backup ZIP file: {e}"))?;
    let mut archive = ZipArchive::new(file)?;
    let total_files = archive.len();
    if total_files == 0 {
        return Err(anyhow!("Selected backup ZIP file is empty."));
    }
    if total_files > MAX_BACKUP_ENTRIES {
        return Err(anyhow!(
            "Backup ZIP contains too many entries (maximum is {MAX_BACKUP_ENTRIES})"
        ));
    }

    let mut uncompressed_bytes = 0u64;
    let mut roots = HashSet::new();
    let mut destination_paths = HashSet::new();
    for index in 0..total_files {
        let entry = archive.by_index(index)?;
        let relative = validate_restore_entry(&entry)?;
        if !entry.is_dir() {
            let key = relative.to_string_lossy().replace('\\', "/").to_lowercase();
            if !destination_paths.insert(key.clone()) {
                return Err(anyhow!(
                    "Backup ZIP contains duplicate destination path: {key}"
                ));
            }
        }
        let top = relative
            .components()
            .next()
            .and_then(|component| component.as_os_str().to_str())
            .ok_or_else(|| anyhow!("Backup ZIP contains an empty path"))?;
        roots.insert(top.to_string());
        uncompressed_bytes = uncompressed_bytes
            .checked_add(entry.size())
            .ok_or_else(|| anyhow!("Backup ZIP size overflow"))?;
        if uncompressed_bytes > MAX_BACKUP_UNCOMPRESSED_BYTES {
            return Err(anyhow!("Backup ZIP exceeds the 4 GiB uncompressed limit"));
        }
    }

    let mut roots: Vec<String> = roots.into_iter().collect();
    roots.sort();
    Ok(BackupPreview {
        file_count: total_files,
        uncompressed_bytes,
        roots,
        conflict_policy: "Replace only the approved CFW roots transactionally; Nintendo and emuMMC are never included.".to_string(),
    })
}

fn validate_restore_entry<R: io::Read>(entry: &zip::read::ZipFile<'_, R>) -> Result<PathBuf> {
    if entry.is_symlink() {
        return Err(anyhow!("Backup ZIP contains a symbolic link"));
    }
    let relative = utils::safe_relative_path(&utils::entry_name(entry))?;
    let top = relative
        .components()
        .next()
        .and_then(|component| component.as_os_str().to_str())
        .unwrap_or_default();
    if !matches!(
        top,
        "atmosphere"
            | "bootloader"
            | "switch"
            | "retroarch"
            | "exosphere.ini"
            | "payload.bin"
            | "boot.dat"
    ) {
        return Err(anyhow!(
            "Backup ZIP contains unsupported top-level path: {}",
            utils::entry_name(entry)
        ));
    }
    Ok(relative)
}

fn rollback_restore(
    renamed: &[(PathBuf, PathBuf)],
    restore_roots: &HashSet<String>,
    sd_root: &Path,
) -> Result<()> {
    let mut failures = Vec::new();

    // Remove every destination root, including roots that did not exist before the
    // restore and therefore have no entry in `renamed`. This prevents a failed
    // extraction from leaving a partially restored CFW tree behind.
    for root in restore_roots {
        match utils::safe_join(sd_root, Path::new(root)) {
            Ok(target) if target.exists() => {
                if let Err(error) = utils::safe_delete(&target) {
                    failures.push(format!("delete {}: {error}", target.display()));
                }
            }
            Ok(_) => {}
            Err(error) => failures.push(format!("resolve restore root {root}: {error}")),
        }
    }

    for (target, backup) in renamed.iter().rev() {
        if backup.exists()
            && let Err(error) = fs::rename(backup, target)
        {
            failures.push(format!("restore {}: {error}", target.display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(anyhow!(
            "{} (restore root: {})",
            failures.join("; "),
            sd_root.display()
        ))
    }
}

fn unique_nonce() -> Result<u128> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| anyhow!("Unable to create backup transaction ID: {e}"))?
        .as_nanos())
}

#[cfg(test)]
mod tests {
    use super::BackupManager;
    use std::fs::{self, File};
    use std::io::Write;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    fn test_root(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "switch-sd-mgr-backup-{label}-{}",
            std::process::id()
        ))
    }

    #[test]
    fn preview_reports_transaction_scope_without_writing_sd() {
        let root = test_root("preview");
        fs::create_dir_all(&root).unwrap();
        let archive_path = root.join("backup.zip");
        let mut archive = ZipWriter::new(File::create(&archive_path).unwrap());
        archive
            .start_file("atmosphere/config/system.ini", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"config").unwrap();
        archive
            .start_file("bootloader/hekate_ipl.ini", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"boot").unwrap();
        archive.finish().unwrap();

        let sd_root = root.join("SD");
        let preview = BackupManager::new(sd_root.clone())
            .preview_restore(&archive_path)
            .unwrap();
        assert_eq!(preview.file_count, 2);
        assert_eq!(preview.uncompressed_bytes, 10);
        assert_eq!(preview.roots, ["atmosphere", "bootloader"]);
        assert!(!sd_root.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn preview_rejects_unsupported_top_level_entries() {
        let root = test_root("invalid-top");
        fs::create_dir_all(&root).unwrap();
        let archive_path = root.join("backup.zip");
        let mut archive = ZipWriter::new(File::create(&archive_path).unwrap());
        archive
            .start_file("Nintendo/user.dat", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"must not restore").unwrap();
        archive.finish().unwrap();

        let error = BackupManager::new(root.join("SD"))
            .preview_restore(&archive_path)
            .expect_err("Nintendo entries must never be restorable");
        assert!(error.to_string().contains("unsupported top-level path"));
        let _ = fs::remove_dir_all(root);
    }
}
