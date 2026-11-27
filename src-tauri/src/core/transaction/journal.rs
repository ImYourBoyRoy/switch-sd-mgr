// ./src-tauri/src/core/transaction/journal.rs
//! Durable install recovery metadata. Used internally by FileTransaction.
//! Journal paths are revalidated against active trusted roots before recovery;
//! no journal or backup is removed until rollback or completion is durable.
use crate::core::utils;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Journal {
    pub pending: bool,
    pub backups: Vec<(PathBuf, String)>,
    pub installed: Vec<PathBuf>,
}

impl Journal {
    pub fn save(&self, directory: &Path) -> Result<()> {
        utils::atomic_write(&directory.join("journal.json"), &serde_json::to_vec(self)?)
    }

    pub fn load(directory: &Path, roots: &[&Path]) -> Result<Self> {
        let file = utils::safe_join(directory, Path::new("journal.json"))?;
        if fs::metadata(&file)?.len() > 32 * 1024 * 1024 {
            return Err(anyhow!("Recovery journal exceeds safety limit"));
        }
        let journal: Self = serde_json::from_slice(&fs::read(file)?)?;
        for path in journal
            .installed
            .iter()
            .chain(journal.backups.iter().map(|(path, _)| path))
        {
            let allowed = roots.iter().any(|root| {
                let Ok(root) = root.canonicalize() else {
                    return false;
                };
                let Ok(relative) = path.strip_prefix(&root) else {
                    return false;
                };
                !relative.as_os_str().is_empty()
                    && !utils::is_protected_sd_path(relative)
                    && utils::safe_join(&root, relative).is_ok_and(|safe| safe == *path)
            });
            if !allowed {
                return Err(anyhow!(
                    "Recovery path is outside approved roots: {}",
                    path.display()
                ));
            }
        }
        for (_, backup) in &journal.backups {
            utils::safe_join(directory, Path::new(&utils::safe_file_name(backup)?))?;
        }
        Ok(journal)
    }
}
