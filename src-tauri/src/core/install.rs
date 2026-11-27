// ./src-tauri/src/core/install.rs
//! Shared commit boundary for staged installs, config defaults, and manifests.
//! Used by local update orchestration; cargo integration tests inject config and
//! manifest failures without network, a Tauri window, or a physical SD card.
use super::{manifest::ManifestManager, transaction::FileTransaction};
use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};

pub struct InstallCommit<'a> {
    pub staged_files: &'a [(PathBuf, PathBuf)],
    pub obsolete_files: &'a [PathBuf],
    pub config_paths: &'a [PathBuf],
    pub work_dir: &'a Path,
    pub id: String,
    pub version: String,
    pub manifest_files: Vec<PathBuf>,
    pub hash: Option<String>,
    pub source_repo: Option<String>,
}

pub fn commit_install(
    plan: InstallCommit<'_>,
    manifest: &mut ManifestManager,
    apply_config: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut snapshots = plan.config_paths.to_vec();
    snapshots.push(manifest.path().to_path_buf());
    let mut transaction = FileTransaction::new(plan.work_dir)?;
    transaction.commit_with_snapshots(plan.staged_files, plan.obsolete_files, &snapshots)?;
    let result = (|| {
        apply_config()?;
        manifest.update_entry(
            plan.id,
            plan.version,
            plan.manifest_files,
            plan.hash,
            plan.source_repo,
        )
    })();
    if let Err(error) = result {
        if let Err(rollback) = transaction.rollback() {
            return Err(anyhow!(
                "Install failed: {error}; recovery required: {rollback}"
            ));
        }
        *manifest = ManifestManager::new(manifest.path().to_path_buf())?;
        return Err(error);
    }
    transaction.finish()?;
    Ok(())
}
