// ./src-tauri/src/core/cardcompare.rs
//! Read-only comparison of a release archive (or single file) against what is already on a card.
//! Operational Notes: with no install manifest a card cannot say what version it holds, so this
//! module answers it from the files themselves. A zip entry's stored CRC-32 and size are compared
//! with the file at the same card path; single files are compared by SHA-256. Nothing is written.
use anyhow::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub struct ArchiveRules<'a> {
    pub valid_tops: &'a [String],
    pub blacklist: &'a [String],
    pub global_blacklist: &'a [String],
    pub allowed_root_exts: &'a [String],
    pub skip_root_stems: &'a [String],
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ZipComparison {
    pub files: usize,
    pub identical: usize,
    pub different: Vec<String>,
    pub missing: usize,
    pub ignored_by_install_rules: usize,
    /// Config `.ini` files that differ because they hold the user's own settings. An update
    /// merges them instead of replacing them, so they are not pending changes.
    pub user_config_files: usize,
}

impl ZipComparison {
    /// "not_installed", "current" or "changes" for the whole archive.
    pub fn status(&self) -> &'static str {
        if self.files == 0
            || self.identical == 0 && self.different.is_empty() && self.user_config_files == 0
        {
            "not_installed"
        } else if self.missing == 0 && self.different.is_empty() {
            "current"
        } else {
            "changes"
        }
    }
}

pub fn crc32_of(path: &Path) -> std::io::Result<u32> {
    let mut file = File::open(path)?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hasher.finalize());
        }
        hasher.update(&buffer[..read]);
    }
}

pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

fn matches_any(patterns: &[String], name: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| wildmatch::WildMatch::new(&pattern.to_lowercase()).matches(name))
}

/// The wrapper folder the installer would strip: every entry shares a first folder that is not
/// one of the SD's normal top-level folders.
pub fn wrapper_prefix(names: &[String], valid_tops: &[String]) -> Option<String> {
    let first = names.first()?.split('/').next()?.to_string();
    if !names.first()?.contains('/') || valid_tops.contains(&first) {
        return None;
    }
    let prefix = format!("{first}/");
    names
        .iter()
        .all(|name| name.starts_with(&prefix))
        .then_some(first)
}

/// Compares every installable entry of a zip with the file at the same path under `root`.
pub fn compare_zip(
    zip_path: &Path,
    root: &Path,
    rules: &ArchiveRules<'_>,
) -> Result<ZipComparison> {
    let mut archive = ZipArchive::new(File::open(zip_path)?)?;
    let mut names = Vec::new();
    for index in 0..archive.len().min(20_000) {
        let entry = archive.by_index(index)?;
        if !entry.is_dir() {
            names.push(
                crate::core::utils::entry_name(&entry)
                    .as_str()
                    .replace('\\', "/"),
            );
        }
    }
    let wrapper = wrapper_prefix(&names, rules.valid_tops);
    let mut result = ZipComparison::default();
    for index in 0..archive.len().min(20_000) {
        let entry = archive.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let name = crate::core::utils::entry_name(&entry)
            .as_str()
            .replace('\\', "/");
        let lower = name.to_lowercase();
        if name.starts_with("__MACOSX")
            || matches_any(rules.blacklist, &lower)
            || (!super::utils::is_install_critical_path(&lower)
                && matches_any(rules.global_blacklist, &lower))
        {
            result.ignored_by_install_rules += 1;
            continue;
        }
        let relative = match &wrapper {
            Some(prefix) => name[prefix.len() + 1..].to_string(),
            None => name.clone(),
        };
        if relative.is_empty() {
            continue;
        }
        if !relative.contains('/') {
            let path = Path::new(&relative);
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{}", e.to_lowercase()))
                .unwrap_or_default();
            let ext_ok = rules.allowed_root_exts.is_empty()
                || rules
                    .allowed_root_exts
                    .iter()
                    .any(|e| e.to_lowercase() == ext);
            if rules
                .skip_root_stems
                .iter()
                .any(|s| s.to_lowercase() == stem)
                || !ext_ok
            {
                result.ignored_by_install_rules += 1;
                continue;
            }
        }
        result.files += 1;
        let local = root.join(&relative);
        let Ok(metadata) = local.metadata() else {
            result.missing += 1;
            continue;
        };
        let user_config = super::inimerge::is_mergeable(&relative);
        if !metadata.is_file() || metadata.len() != entry.size() {
            if user_config {
                result.user_config_files += 1;
            } else {
                result.different.push(relative);
            }
            continue;
        }
        let (size, crc) = (entry.size(), entry.crc32());
        let _ = size;
        match crc32_of(&local) {
            Ok(local_crc) if local_crc == crc => result.identical += 1,
            _ if user_config => result.user_config_files += 1,
            _ => result.different.push(relative),
        }
    }
    result.different.sort();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-cardcompare-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    fn rules<'a>(tops: &'a [String], none: &'a [String]) -> ArchiveRules<'a> {
        ArchiveRules {
            valid_tops: tops,
            blacklist: none,
            global_blacklist: none,
            allowed_root_exts: none,
            skip_root_stems: none,
        }
    }

    #[test]
    fn identical_changed_and_missing_files_are_told_apart() {
        let dir = scratch("compare");
        let zip = dir.join("pack.zip");
        write_zip(
            &zip,
            &[
                ("switch/app/app.nro", b"new build"),
                ("atmosphere/config/a.ini", b"same"),
                ("atmosphere/contents/x/exefs.nsp", b"missing on card"),
            ],
        );
        let card = dir.join("card");
        std::fs::create_dir_all(card.join("switch/app")).unwrap();
        std::fs::create_dir_all(card.join("atmosphere/config")).unwrap();
        std::fs::write(card.join("switch/app/app.nro"), b"old build!").unwrap();
        std::fs::write(card.join("atmosphere/config/a.ini"), b"same").unwrap();
        let tops = vec!["switch".to_string(), "atmosphere".to_string()];
        let none: Vec<String> = Vec::new();
        let result = compare_zip(&zip, &card, &rules(&tops, &none)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result.files, 3);
        assert_eq!(result.identical, 1);
        assert_eq!(result.different, vec!["switch/app/app.nro"]);
        assert_eq!(result.missing, 1);
        assert_eq!(result.status(), "changes");
    }

    #[test]
    fn a_users_merged_config_is_not_a_pending_change() {
        let dir = scratch("userconfig");
        let zip = dir.join("pack.zip");
        write_zip(
            &zip,
            &[
                ("switch/app.nro", b"data"),
                ("config/app/config.ini", b"[a]\nport=21\n"),
            ],
        );
        let card = dir.join("card");
        std::fs::create_dir_all(card.join("switch")).unwrap();
        std::fs::create_dir_all(card.join("config/app")).unwrap();
        std::fs::write(card.join("switch/app.nro"), b"data").unwrap();
        std::fs::write(card.join("config/app/config.ini"), b"[a]\nport=5000\n").unwrap();
        let tops = vec!["switch".to_string(), "config".to_string()];
        let none: Vec<String> = Vec::new();
        let result = compare_zip(&zip, &card, &rules(&tops, &none)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result.status(), "current");
        assert_eq!(result.user_config_files, 1);
        assert!(result.different.is_empty());
    }

    #[test]
    fn untouched_install_is_current_and_empty_card_is_not_installed() {
        let dir = scratch("status");
        let zip = dir.join("pack.zip");
        write_zip(&zip, &[("switch/app.nro", b"data")]);
        let card = dir.join("card");
        std::fs::create_dir_all(card.join("switch")).unwrap();
        let tops = vec!["switch".to_string()];
        let none: Vec<String> = Vec::new();
        let empty = compare_zip(&zip, &card, &rules(&tops, &none)).unwrap();
        std::fs::write(card.join("switch/app.nro"), b"data").unwrap();
        let installed = compare_zip(&zip, &card, &rules(&tops, &none)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(empty.status(), "not_installed");
        assert_eq!(installed.status(), "current");
    }

    #[test]
    fn wrapper_folders_blacklists_and_root_rules_follow_the_installer() {
        let dir = scratch("rules");
        let zip = dir.join("pack.zip");
        write_zip(
            &zip,
            &[
                ("Pack-1.0/switch/app.nro", b"app"),
                ("Pack-1.0/readme.md", b"docs"),
                ("Pack-1.0/switch/skip.dat", b"x"),
            ],
        );
        let card = dir.join("card");
        std::fs::create_dir_all(card.join("switch")).unwrap();
        std::fs::write(card.join("switch/app.nro"), b"app").unwrap();
        let tops = vec!["switch".to_string()];
        let blacklist = vec!["*skip.dat".to_string()];
        let allowed = vec![".nro".to_string()];
        let none: Vec<String> = Vec::new();
        let result = compare_zip(
            &zip,
            &card,
            &ArchiveRules {
                valid_tops: &tops,
                blacklist: &blacklist,
                global_blacklist: &none,
                allowed_root_exts: &allowed,
                skip_root_stems: &none,
            },
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            result.files, 1,
            "wrapper stripped, readme and blacklisted file ignored"
        );
        assert_eq!(result.ignored_by_install_rules, 2);
        assert_eq!(result.status(), "current");
    }

    #[test]
    fn hashes_match_known_values() {
        let dir = scratch("hash");
        let file = dir.join("f");
        std::fs::write(&file, b"abc").unwrap();
        let crc = crc32_of(&file).unwrap();
        let sha = sha256_of(&file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(crc, 0x352441c2);
        assert_eq!(
            sha,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
