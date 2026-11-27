// ./src-tauri/src/core/manifest.rs
//! Persistent package manifest with durable writes and rollback-friendly updates.
//! Operational Notes: Manifest paths are logical `sd/` or `rcmloader/` paths when written by
//! the installer; older absolute entries remain readable through path resolution.
use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use super::utils::compare_versions;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ManifestEntry {
    pub version: String,
    pub updated_at: String,
    pub hash: Option<String>,
    pub files: Vec<String>,
    /// Repository the installed release came from; lets a later check notice that the selected
    /// source changed even when the version number did not (a fork's rebuild of the same tag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_repo: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Manifest {
    #[serde(flatten)]
    pub entries: HashMap<String, ManifestEntry>,
}

pub struct ManifestManager {
    path: PathBuf,
    pub data: Manifest,
}

impl ManifestManager {
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
    pub fn new(path: PathBuf) -> Result<Self> {
        let data = if path.exists() {
            let content = fs::read_to_string(&path)
                .with_context(|| format!("Unable to read manifest {}", path.display()))?;
            serde_json::from_str(&content)
                .with_context(|| format!("Unable to parse manifest {}", path.display()))?
        } else {
            Manifest {
                entries: HashMap::new(),
            }
        };

        Ok(Self { path, data })
    }

    pub fn save(&self) -> Result<()> {
        let content = serde_json::to_vec_pretty(&self.data)?;
        super::utils::atomic_write(&self.path, &content)
    }

    pub fn should_update(&self, id: &str, remote_version: &str, remote_hash: Option<&str>) -> bool {
        let entry = match self.data.entries.get(id) {
            Some(e) => e,
            None => return true,
        };

        if let Some(h) = remote_hash
            && entry.hash.as_deref() != Some(h)
        {
            return true;
        }

        let local_ver =
            urlencoding::decode(&entry.version).unwrap_or(entry.version.as_str().into());
        let remote_ver_decoded =
            urlencoding::decode(remote_version).unwrap_or(remote_version.into());

        compare_versions(&remote_ver_decoded, &local_ver) == std::cmp::Ordering::Greater
    }

    pub fn update_entry(
        &mut self,
        id: String,
        version: String,
        files: Vec<PathBuf>,
        hash: Option<String>,
        source_repo: Option<String>,
    ) -> Result<()> {
        let entry = ManifestEntry {
            version,
            updated_at: Utc::now().to_rfc3339(),
            hash,
            source_repo,
            files: files
                .into_iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect(),
        };
        let previous = self.data.entries.insert(id.clone(), entry);
        if let Err(error) = self.save() {
            match previous {
                Some(previous) => {
                    self.data.entries.insert(id, previous);
                }
                None => {
                    self.data.entries.remove(&id);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn entry(&self, id: &str) -> Option<ManifestEntry> {
        self.data.entries.get(id).cloned()
    }

    pub fn restore_entry(&mut self, id: &str, previous: Option<ManifestEntry>) -> Result<()> {
        match previous {
            Some(entry) => {
                self.data.entries.insert(id.to_string(), entry);
            }
            None => {
                self.data.entries.remove(id);
            }
        }
        self.save()
    }

    pub fn get_files(&self, id: &str) -> Vec<PathBuf> {
        self.data
            .entries
            .get(id)
            .map(|e| e.files.iter().map(PathBuf::from).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{ManifestEntry, ManifestManager};
    use std::collections::HashMap;

    fn manager_with_version(version: &str) -> ManifestManager {
        let mut entries = HashMap::new();
        entries.insert(
            "atmosphere".to_string(),
            ManifestEntry {
                version: version.to_string(),
                updated_at: String::new(),
                hash: None,
                files: Vec::new(),
                source_repo: None,
            },
        );
        ManifestManager {
            path: std::path::PathBuf::from("manifest.lock"),
            data: super::Manifest { entries },
        }
    }

    #[test]
    fn only_a_newer_remote_release_is_an_update() {
        assert!(manager_with_version("1.9.0").should_update("atmosphere", "1.10.0", None));
        assert!(!manager_with_version("1.10.0").should_update("atmosphere", "1.9.0", None));
        assert!(!manager_with_version("1.10.0").should_update("atmosphere", "1.10.0", None));
    }

    #[test]
    fn legacy_entries_without_a_source_repo_still_load_and_new_ones_round_trip() {
        let legacy: ManifestEntry =
            serde_json::from_str(r#"{"version":"1.0","updated_at":"","hash":null,"files":[]}"#)
                .unwrap();
        assert_eq!(legacy.source_repo, None);
        let mut with_repo = legacy;
        with_repo.source_repo = Some("owner/repo".to_string());
        let text = serde_json::to_string(&with_repo).unwrap();
        let back: ManifestEntry = serde_json::from_str(&text).unwrap();
        assert_eq!(back.source_repo.as_deref(), Some("owner/repo"));
        let none_text = serde_json::to_string(&ManifestEntry {
            source_repo: None,
            ..back
        })
        .unwrap();
        assert!(!none_text.contains("source_repo"));
    }
}
