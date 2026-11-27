// ./src-tauri/src/core/archive.rs
//! Safe archive extraction, single-file installation, and surgical wipe helpers.
//! Operational Notes: every archive entry and destination is validated before filesystem writes.
use super::utils;
use anyhow::Result;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

pub struct ArchiveHandler {
    valid_tops: Vec<String>,
    global_blacklist: Vec<String>,
    allowed_root_exts: Vec<String>,
    skip_root_stems: Vec<String>,
}

impl ArchiveHandler {
    pub fn new(
        valid_tops: Vec<String>,
        global_blacklist: Vec<String>,
        allowed_root_exts: Vec<String>,
        skip_root_stems: Vec<String>,
    ) -> Self {
        Self {
            valid_tops,
            global_blacklist,
            allowed_root_exts,
            skip_root_stems,
        }
    }

    pub fn extract_zip(
        &self,
        zip_path: &Path,
        dest_dir: &Path,
        blacklist: &[String],
    ) -> Result<Vec<PathBuf>> {
        fs::create_dir_all(dest_dir)?;
        let file = File::open(zip_path)?;
        let mut archive = ZipArchive::new(file)?;
        let mut written_files = Vec::new();
        const MAX_ARCHIVE_ENTRIES: usize = 50_000;
        const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
        if archive.len() > MAX_ARCHIVE_ENTRIES {
            return Err(anyhow::anyhow!(
                "Archive contains too many entries (maximum {MAX_ARCHIVE_ENTRIES})"
            ));
        }

        // Validate raw archive names before wrapper-folder detection. Otherwise
        // a malicious `../file` entry could be mistaken for the wrapper itself
        // and have its traversal prefix stripped before validation.
        let mut uncompressed_bytes = 0u64;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            if !utils::entry_name(&entry).is_empty() {
                let relative = utils::safe_relative_path(&utils::entry_name(&entry))?;
                if utils::is_protected_sd_path(&relative) {
                    return Err(anyhow::anyhow!(
                        "Archive targets protected console data: {}",
                        utils::entry_name(&entry)
                    ));
                }
            }
            if entry.is_symlink() {
                return Err(anyhow::anyhow!(
                    "Archive contains a symbolic link: {}",
                    utils::entry_name(&entry)
                ));
            }
            uncompressed_bytes = uncompressed_bytes
                .checked_add(entry.size())
                .ok_or_else(|| anyhow::anyhow!("Archive size overflow"))?;
            if uncompressed_bytes > MAX_ARCHIVE_UNCOMPRESSED_BYTES {
                return Err(anyhow::anyhow!(
                    "Archive exceeds the 4 GiB uncompressed limit"
                ));
            }
        }

        // 1. Detect Wrapper Folder
        let mut wrapper_folder: Option<String> = None;
        let mut all_in_wrapper = true;

        // Peek first entry to see if it's a candidate
        if !archive.is_empty() {
            let first = archive.by_index(0)?;
            let first_name = utils::entry_name(&first);
            let parts: Vec<&str> = first_name.split('/').collect();
            if parts.len() > 1 {
                let candidate = parts[0].to_string();
                if !self.valid_tops.contains(&candidate) {
                    wrapper_folder = Some(candidate);
                }
            }
        }

        if let Some(prefix) = &wrapper_folder {
            for i in 0..archive.len() {
                let entry = archive.by_index(i)?;
                if !utils::entry_name(&entry)
                    .as_str()
                    .starts_with(&(prefix.to_owned() + "/"))
                {
                    all_in_wrapper = false;
                    break;
                }
            }
        } else {
            all_in_wrapper = false;
        }

        // A flattened package must have a unique destination for every file.
        // Reject collisions before the first write rather than letting the last
        // archive entry silently replace an earlier one.
        let mut destination_names = HashSet::new();
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            if entry.is_dir() || utils::entry_name(&entry).starts_with("__MACOSX") {
                continue;
            }
            let lower_name = utils::entry_name(&entry).to_lowercase();
            // The global list keeps game NSPs out of packages, but a sysmodule's own program is
            // also called exefs.nsp and must always be installed.
            let is_blacklisted = blacklist
                .iter()
                .any(|b| wildmatch::WildMatch::new(&b.to_lowercase()).matches(&lower_name))
                || (!utils::is_install_critical_path(&lower_name)
                    && self.global_blacklist.iter().any(|b| {
                        wildmatch::WildMatch::new(&b.to_lowercase()).matches(&lower_name)
                    }));
            if is_blacklisted {
                continue;
            }
            let entry_full_name = utils::entry_name(&entry);
            let relative_name = if all_in_wrapper {
                &entry_full_name[wrapper_folder.as_ref().unwrap().len() + 1..]
            } else {
                entry_full_name.as_str()
            };
            if relative_name.is_empty() {
                continue;
            }
            let relative = utils::safe_relative_path(relative_name)?;
            if utils::is_protected_sd_path(&relative) {
                return Err(anyhow::anyhow!(
                    "Archive targets protected console data: {relative_name}"
                ));
            }
            let key = relative.to_string_lossy().replace('\\', "/").to_lowercase();
            if !destination_names.insert(key.clone()) {
                return Err(anyhow::anyhow!(
                    "Archive contains duplicate destination path: {key}"
                ));
            }
        }

        // 2. Extract
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            if file.is_dir() {
                continue;
            }

            let name = utils::entry_name(&file);
            let lower_name = name.to_lowercase();

            // Filter logic (MacOS crap + Source Blacklist + Global Blacklist)
            if name.starts_with("__MACOSX") {
                continue;
            }

            // The global list keeps game NSPs out of packages, but a sysmodule's own program is
            // also called exefs.nsp and must always be installed.
            let is_blacklisted = blacklist
                .iter()
                .any(|b| wildmatch::WildMatch::new(&b.to_lowercase()).matches(&lower_name))
                || (!utils::is_install_critical_path(&lower_name)
                    && self.global_blacklist.iter().any(|b| {
                        wildmatch::WildMatch::new(&b.to_lowercase()).matches(&lower_name)
                    }));

            if is_blacklisted {
                continue;
            }

            let rel_path = if all_in_wrapper {
                &name[wrapper_folder.as_ref().unwrap().len() + 1..]
            } else {
                name.as_str()
            };

            if rel_path.is_empty() {
                continue;
            }

            // Normalize and validate before applying any filtering or writing.
            // A malformed archive is rejected rather than partially installed.
            let rel_path_buf = utils::safe_relative_path(rel_path)?;
            let is_root = rel_path_buf
                .parent()
                .map(|p| p.as_os_str().is_empty())
                .unwrap_or(true);

            if is_root {
                let stem = rel_path_buf
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let ext = rel_path_buf
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e))
                    .unwrap_or_default()
                    .to_lowercase();

                // 1. Skip stems (e.g., readme, license)
                if self
                    .skip_root_stems
                    .iter()
                    .any(|s| s.to_lowercase() == stem)
                {
                    continue;
                }

                // 2. Enforce allowed extensions (if list is non-empty)
                if !self.allowed_root_exts.is_empty()
                    && !self
                        .allowed_root_exts
                        .iter()
                        .any(|e| e.to_lowercase() == ext)
                {
                    continue;
                }
            }

            let outpath = utils::safe_join(dest_dir, &rel_path_buf)?;

            if let Some(p) = outpath.parent() {
                fs::create_dir_all(p)?;
            }

            let mut outfile = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&outpath)?;
            io::copy(&mut file, &mut outfile)?;
            written_files.push(outpath);
        }

        Ok(written_files)
    }

    pub fn install_single_file(
        &self,
        src: &Path,
        dest_dir: &Path,
        new_name: Option<&str>,
    ) -> Result<PathBuf> {
        fs::create_dir_all(dest_dir)?;
        let file_name = new_name
            .map(str::to_owned)
            .or_else(|| {
                src.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .ok_or_else(|| anyhow::anyhow!("Source file has no valid filename"))?;
        let safe_name = utils::safe_file_name(&file_name)?;
        let safe_name = Path::new(&safe_name);
        let final_path = utils::safe_join(dest_dir, safe_name)?;

        utils::retry_op(
            || fs::copy(src, &final_path),
            5,
            std::time::Duration::from_millis(1000),
        )?;

        Ok(final_path)
    }

    pub fn surgical_wipe(&self, files: Vec<PathBuf>) -> anyhow::Result<()> {
        let mut failures = Vec::new();
        for f in files {
            // Do not ascend and delete parents: this helper has no trusted
            // root boundary and an empty configured target must remain intact.
            if f.exists()
                && f.is_file()
                && let Err(error) = utils::safe_delete(&f)
            {
                failures.push(format!("{}: {error}", f.display()));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(anyhow::anyhow!(
                "Failed to delete {} tracked file(s): {}",
                failures.len(),
                failures.join("; ")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ArchiveHandler;
    use std::fs::{self, File};
    use std::io::Write;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    fn test_root(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "switch-sd-mgr-archive-{label}-{}",
            std::process::id()
        ))
    }

    #[test]
    fn rejects_zip_slip_entries_before_writing() {
        let root = test_root("zip-slip");
        let destination = root.join("sd");
        let archive_path = root.join("malicious.zip");
        fs::create_dir_all(&destination).unwrap();

        let mut archive = ZipWriter::new(File::create(&archive_path).unwrap());
        archive
            .start_file("../outside.txt", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"must not be written").unwrap();
        archive.finish().unwrap();

        let handler = ArchiveHandler::new(vec![], vec![], vec![], vec![]);
        assert!(
            handler
                .extract_zip(&archive_path, &destination, &[])
                .is_err()
        );
        assert!(!root.join("outside.txt").exists());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_nested_windows_and_mixed_separator_traversal() {
        for (index, name) in [
            ("nested", "folder/../../outside.txt"),
            ("windows-absolute", "C:/outside.txt"),
            ("mixed", r"folder\..\outside.txt"),
        ] {
            let root = test_root(index);
            let destination = root.join("sd");
            let archive_path = root.join("malicious.zip");
            fs::create_dir_all(&destination).unwrap();

            let mut archive = ZipWriter::new(File::create(&archive_path).unwrap());
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(b"must not be written").unwrap();
            archive.finish().unwrap();

            let handler = ArchiveHandler::new(vec![], vec![], vec![], vec![]);
            assert!(
                handler
                    .extract_zip(&archive_path, &destination, &[])
                    .is_err()
            );
            assert!(!root.join("outside.txt").exists());
            let _ = fs::remove_dir_all(root);
        }
    }

    #[test]
    fn rejects_directory_components_in_single_file_name() {
        let root = test_root("single-file");
        let destination = root.join("sd");
        let source = root.join("payload.bin");
        fs::create_dir_all(&destination).unwrap();
        fs::write(&source, b"payload").unwrap();

        let handler = ArchiveHandler::new(vec![], vec![], vec![], vec![]);
        assert!(
            handler
                .install_single_file(&source, &destination, Some("../outside.bin"))
                .is_err()
        );
        assert!(!root.join("outside.bin").exists());

        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod sysmodule_install_tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn global_nsp_blacklist_blocks_game_nsps_but_never_a_sysmodule_program() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-sysmod-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("pack.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        for (name, data) in [
            (
                "atmosphere/contents/420000000000000B/exefs.nsp",
                b"program".as_slice(),
            ),
            ("atmosphere/contents/420000000000000B/flags/boot2.flag", b""),
            ("atmosphere/hbl.nsp", b"homebrew loader"),
            ("SaltySD/saltysd_core.elf", b"required runtime"),
            ("switch/game.nsp", b"a game"),
            ("switch/app.elf", b"debug"),
        ] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
        let handler = ArchiveHandler::new(
            vec!["switch".into(), "atmosphere".into()],
            vec!["*.nsp".into(), "*.elf".into()],
            Vec::new(),
            Vec::new(),
        );
        let out = dir.join("out");
        let written = handler.extract_zip(&zip_path, &out, &[]).unwrap();
        let names: Vec<String> = written
            .iter()
            .map(|p| {
                p.strip_prefix(&out)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            names.contains(&"atmosphere/contents/420000000000000B/exefs.nsp".to_string()),
            "{names:?}"
        );
        assert!(
            names.contains(&"atmosphere/hbl.nsp".to_string()),
            "{names:?}"
        );
        assert!(
            names.contains(&"SaltySD/saltysd_core.elf".to_string()),
            "{names:?}"
        );
        assert!(!names.contains(&"switch/game.nsp".to_string()));
        assert!(!names.contains(&"switch/app.elf".to_string()));
    }
}
