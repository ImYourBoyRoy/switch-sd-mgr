// ./src-tauri/src/core/transaction.rs
//! Durable, reversible file replacement for CFW installs and custom overrides.
//! Call commit/commit_with_snapshots, then finish only after config and manifest
//! succeed. Drop rolls back unfinished work; failed recovery retains its journal.
//! Run cargo test --manifest-path src-tauri/Cargo.toml to exercise fault handling.
mod journal;
use super::utils;
use anyhow::{Result, anyhow};
use journal::Journal;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct FileTransaction {
    backup_dir: PathBuf,
    journal: Journal,
}

impl Drop for FileTransaction {
    fn drop(&mut self) {
        if self.journal.pending
            && let Err(error) = self.rollback()
        {
            tracing::error!(path = %self.backup_dir.display(), %error, "Recovery failed; backups retained");
            return;
        }
        if let Err(error) = fs::remove_dir_all(&self.backup_dir) {
            tracing::warn!(path = %self.backup_dir.display(), %error, "Transaction cleanup deferred");
        }
    }
}

impl FileTransaction {
    pub fn new(work_dir: &Path) -> Result<Self> {
        fs::create_dir_all(work_dir)?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let backup_dir = utils::safe_join(
            work_dir,
            Path::new(&format!(".switch-sd-mgr-transaction-{nonce}")),
        )?;
        fs::create_dir(&backup_dir)?;
        let transaction = Self {
            backup_dir,
            journal: Journal::default(),
        };
        transaction.journal.save(&transaction.backup_dir)?;
        Ok(transaction)
    }

    pub fn commit(&mut self, staged: &[(PathBuf, PathBuf)], obsolete: &[PathBuf]) -> Result<()> {
        self.commit_with_snapshots(staged, obsolete, &[])
    }

    /// Include config/manifest files in the same durable rollback as installed files.
    /// Callers validate all paths against approved roots before this low-level operation.
    pub fn commit_with_snapshots(
        &mut self,
        staged: &[(PathBuf, PathBuf)],
        obsolete: &[PathBuf],
        snapshots: &[PathBuf],
    ) -> Result<()> {
        if self.journal.pending || !self.journal.backups.is_empty() {
            return Err(anyhow!("Transaction already used"));
        }
        if staged.is_empty() {
            return Err(anyhow!("Update produced no files"));
        }
        let destinations: HashSet<PathBuf> = staged
            .iter()
            .map(|(_, destination)| destination.clone())
            .collect();
        if destinations.len() != staged.len() {
            return Err(anyhow!("Duplicate install destination"));
        }
        for (source, _) in staged {
            let metadata = fs::symlink_metadata(source)?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(anyhow!(
                    "Staged update is not a regular file: {}",
                    source.display()
                ));
            }
        }
        let paths: HashSet<PathBuf> = destinations
            .iter()
            .chain(obsolete)
            .chain(snapshots)
            .cloned()
            .collect();
        for path in &paths {
            match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                    return Err(anyhow!(
                        "Destination is not a regular file: {}",
                        path.display()
                    ));
                }
                Ok(_) => {
                    let backup_name = self.journal.backups.len().to_string();
                    copy_synced(path, &self.backup_dir.join(&backup_name))?;
                    self.journal.backups.push((path.clone(), backup_name));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        // Durable write-ahead record: every possibly modified path is recorded
        // BEFORE the first live write, including config files absent at start.
        self.journal.installed = paths.into_iter().collect();
        self.journal.pending = true;
        if let Err(error) = self.journal.save(&self.backup_dir) {
            self.journal.pending = false;
            return Err(error);
        }
        let result = (|| -> Result<()> {
            for (source, destination) in staged {
                replace_from(source, destination)?;
            }
            for path in obsolete {
                if !destinations.contains(path) {
                    utils::safe_delete(path)?;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            return match self.rollback() {
                Ok(()) => Err(error),
                Err(rollback) => Err(anyhow!(
                    "{error}; rollback failed: {rollback}; backups retained at {}",
                    self.backup_dir.display()
                )),
            };
        }
        Ok(())
    }

    pub fn rollback(&mut self) -> Result<()> {
        if !self.journal.pending {
            return Ok(());
        }
        let mut failures = Vec::new();
        let originals: HashSet<&PathBuf> =
            self.journal.backups.iter().map(|(path, _)| path).collect();
        // Preserve new/live data until its previous version is ready to replace it.
        for path in &self.journal.installed {
            if !originals.contains(path)
                && let Err(error) = remove_file_if_present(path)
            {
                failures.push(format!("remove {}: {error}", path.display()));
            }
        }
        for (original, backup) in &self.journal.backups {
            if let Err(error) = replace_from(&self.backup_dir.join(backup), original) {
                failures.push(format!("restore {}: {error}", original.display()));
            }
        }
        if !failures.is_empty() {
            return Err(anyhow!(
                "{}; recovery directory: {}",
                failures.join("; "),
                self.backup_dir.display()
            ));
        }
        self.mark_complete()
    }

    fn mark_complete(&mut self) -> Result<()> {
        self.journal.pending = false;
        if let Err(error) = self.journal.save(&self.backup_dir) {
            self.journal.pending = true;
            return Err(error);
        }
        Ok(())
    }

    /// The durable complete marker is the commit point. Cleanup failure after
    /// this point is a warning, never a reason to retry or roll back an install.
    pub fn finish(mut self) -> Result<()> {
        self.mark_complete()
    }

    /// Recover a previous interrupted install before loading its manifest. Only
    /// journals whose paths belong to the current trusted roots may be replayed.
    pub fn recover_pending(work_dir: &Path, roots: &[&Path]) -> Result<usize> {
        if !work_dir.exists() {
            return Ok(0);
        }
        let mut recovered = 0;
        for entry in fs::read_dir(work_dir)? {
            let entry = entry?;
            if !entry
                .file_name()
                .to_string_lossy()
                .starts_with(".switch-sd-mgr-transaction-")
            {
                continue;
            }
            if entry.file_type()?.is_symlink() {
                return Err(anyhow!("Recovery directory is a symbolic link"));
            }
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let directory = entry.path();
            let journal = Journal::load(&directory, roots)?;
            let mut transaction = Self {
                backup_dir: directory,
                journal,
            };
            if transaction.journal.pending {
                transaction.rollback()?;
                recovered += 1;
            }
        }
        Ok(recovered)
    }
}

fn remove_file_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn copy_synced(source: &Path, destination: &Path) -> Result<()> {
    use std::io;
    let mut input = fs::File::open(source)?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(())
}

fn replace_from(source: &Path, destination: &Path) -> Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| anyhow!("Destination has no parent"))?;
    fs::create_dir_all(parent)?;
    if let Ok(metadata) = fs::symlink_metadata(destination)
        && (metadata.file_type().is_symlink() || !metadata.is_file())
    {
        return Err(anyhow!(
            "Replacement destination is not a regular file: {}",
            destination.display()
        ));
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let temporary = parent.join(format!(".switch-sd-mgr-copy-{nonce}"));
    let result = (|| {
        copy_synced(source, &temporary)?;
        utils::atomic_replace_file(&temporary, destination)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::FileTransaction;
    use std::fs;

    #[test]
    fn rollback_restores_existing_file() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-transaction-{}", std::process::id()));
        let live = root.join("live.txt");
        let staged = root.join("staged.txt");
        fs::create_dir_all(&root).unwrap();
        fs::write(&live, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();

        let mut transaction = FileTransaction::new(&root).unwrap();
        transaction.commit(&[(staged, live.clone())], &[]).unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "new");
        transaction.rollback().unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "old");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_restores_obsolete_files_and_removes_new_files() {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-transaction-obsolete-{}",
            std::process::id()
        ));
        let live = root.join("live.txt");
        let obsolete = root.join("obsolete.txt");
        let staged = root.join("staged.txt");
        fs::create_dir_all(&root).unwrap();
        fs::write(&live, b"old live").unwrap();
        fs::write(&obsolete, b"old obsolete").unwrap();
        fs::write(&staged, b"new live").unwrap();

        let mut transaction = FileTransaction::new(&root).unwrap();
        transaction
            .commit(&[(staged, live.clone())], std::slice::from_ref(&obsolete))
            .unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "new live");
        assert!(!obsolete.exists());

        transaction.rollback().unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "old live");
        assert_eq!(fs::read_to_string(&obsolete).unwrap(), "old obsolete");
        let _ = fs::remove_dir_all(root);
    }
}
