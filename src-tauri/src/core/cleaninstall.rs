// ./src-tauri/src/core/cleaninstall.rs
//! Clean-install helpers: purge exactly the files a package owns before its new version lands,
//! after saving them to a `.bak` folder. Operational Notes: a package declares `clean_paths`
//! (SD-relative files or folders it owns). Everything else stays: sysmodules in
//! `atmosphere/contents`, `atmosphere/config`, hosts, kips, patches, backups, `Nintendo` and
//! `emuMMC` can never be named as a clean path. The purge itself is performed by the install
//! transaction (as obsolete files), so a failed install restores everything.
use super::utils;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};

/// Folders and files that must never be purged, even when a catalog entry lists them.
const PROTECTED_PREFIXES: [&str; 17] = [
    "nintendo",
    "emummc",
    "backup",
    "switch",
    "config",
    "atmosphere/contents",
    "atmosphere/config",
    "atmosphere/hosts",
    "atmosphere/kips",
    "atmosphere/exefs_patches",
    "atmosphere/kip_patches",
    "atmosphere/automatic_backups",
    "atmosphere/crash_reports",
    "atmosphere/flags",
    "atmosphere/binlogs",
    "bootloader/ini",
    "bootloader/res",
];

fn check_allowed(relative: &str) -> Result<()> {
    let lower = relative.replace('\\', "/").trim_matches('/').to_lowercase();
    if lower.is_empty() || lower == "atmosphere" || lower == "bootloader" {
        bail!("Refusing to purge the whole {relative:?} folder; list the files the package owns");
    }
    for protected in PROTECTED_PREFIXES {
        if lower == protected || lower.starts_with(&format!("{protected}/")) {
            bail!("{relative:?} is user data and cannot be a clean path");
        }
    }
    Ok(())
}

/// Validates `clean_paths` entries without touching the card (used when loading a catalog).
pub fn validate_clean_paths(paths: &[String]) -> Result<()> {
    if paths.len() > 32 {
        bail!("Too many clean paths");
    }
    for path in paths {
        utils::safe_relative_path(path).with_context(|| format!("Invalid clean path {path:?}"))?;
        check_allowed(path)?;
    }
    Ok(())
}

/// Every regular file under the listed paths that currently exists on the card.
pub fn expand_clean_paths(sd_root: &Path, paths: &[String]) -> Result<Vec<PathBuf>> {
    validate_clean_paths(paths)?;
    let mut files = Vec::new();
    for path in paths {
        let relative = utils::safe_relative_path(path)?;
        let full = utils::safe_join(sd_root, &relative)?;
        let Ok(metadata) = fs::symlink_metadata(&full) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            bail!(
                "{} is a symbolic link; refusing to purge it",
                full.display()
            );
        }
        if metadata.is_file() {
            files.push(full);
        } else if metadata.is_dir() {
            for entry in walkdir::WalkDir::new(&full).follow_links(false) {
                let entry = entry?;
                if entry.file_type().is_file() {
                    files.push(entry.into_path());
                }
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// Copies `files` into `<sd_root>/<label>.bak-<stamp>/` keeping their relative paths, then keeps
/// only the newest two such folders for that label. Returns the folder, or None for no files.
pub fn snapshot_files(
    sd_root: &Path,
    files: &[PathBuf],
    label: &str,
    stamp: &str,
) -> Result<Option<PathBuf>> {
    if files.is_empty() {
        return Ok(None);
    }
    if label.is_empty()
        || !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("Invalid snapshot label {label:?}");
    }
    let target = sd_root.join(format!("{label}.bak-{stamp}"));
    for file in files {
        let relative = file.strip_prefix(sd_root)?;
        let destination = target.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(file, &destination)
            .with_context(|| format!("Unable to back up {}", file.display()))?;
    }
    prune_snapshots(sd_root, label, 2)?;
    Ok(Some(target))
}

fn prune_snapshots(sd_root: &Path, label: &str, keep: usize) -> Result<()> {
    let prefix = format!("{label}.bak-");
    let mut folders: Vec<PathBuf> = fs::read_dir(sd_root)?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_ok_and(|t| t.is_dir())
                && entry.file_name().to_string_lossy().starts_with(&prefix)
        })
        .map(|entry| entry.path())
        .collect();
    folders.sort();
    if folders.len() > keep {
        for old in &folders[..folders.len() - keep] {
            let _ = fs::remove_dir_all(old);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-clean-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, data) in [
            ("atmosphere/package3", "pkg"),
            ("atmosphere/stratosphere.romfs", "romfs"),
            ("atmosphere/config_templates/exosphere.ini", "tpl"),
            ("atmosphere/config_templates/system_settings.ini", "tpl"),
            (
                "atmosphere/contents/420000000000000B/exefs.nsp",
                "sys-patch",
            ),
            ("atmosphere/config/system_settings.ini", "user"),
            ("atmosphere/hosts/default.txt", "hosts"),
            (
                "atmosphere/automatic_backups/X_PRODINFO.bin",
                "irreplaceable",
            ),
        ] {
            let full = root.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, data).unwrap();
        }
        root
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn owned_files_and_folders_expand_and_missing_ones_are_skipped() {
        let sd = card("expand");
        let files = expand_clean_paths(
            &sd,
            &strings(&[
                "atmosphere/config_templates",
                "atmosphere/package3",
                "sept",
                "atmosphere/fusee-primary.bin",
            ]),
        )
        .unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| {
                f.strip_prefix(&sd)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        let _ = fs::remove_dir_all(&sd);
        assert_eq!(
            names,
            vec![
                "atmosphere/config_templates/exosphere.ini",
                "atmosphere/config_templates/system_settings.ini",
                "atmosphere/package3"
            ]
        );
    }

    #[test]
    fn user_data_and_whole_folders_can_never_be_purged() {
        for bad in [
            "atmosphere",
            "atmosphere/contents",
            "atmosphere/contents/420000000000000B",
            "atmosphere/config/system_settings.ini",
            "atmosphere/hosts",
            "atmosphere/automatic_backups",
            "emuMMC",
            "Nintendo/Contents",
            "switch/prod.keys",
            "bootloader",
            "",
            "../outside",
        ] {
            assert!(
                validate_clean_paths(&strings(&[bad])).is_err(),
                "{bad:?} must be refused"
            );
        }
        assert!(
            validate_clean_paths(&strings(&["atmosphere/package3", "bootloader/sys", "sept"]))
                .is_ok()
        );
    }

    #[test]
    fn snapshots_keep_relative_paths_and_only_the_newest_two() {
        let sd = card("snapshot");
        let files = expand_clean_paths(
            &sd,
            &strings(&["atmosphere/config_templates", "atmosphere/package3"]),
        )
        .unwrap();
        for stamp in ["20260101-000001", "20260101-000002", "20260101-000003"] {
            snapshot_files(&sd, &files, "atmosphere", stamp)
                .unwrap()
                .unwrap();
        }
        let remaining: Vec<String> = fs::read_dir(&sd)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("atmosphere.bak-"))
            .collect();
        let newest = sd.join("atmosphere.bak-20260101-000003/atmosphere/package3");
        let saved = fs::read_to_string(&newest).unwrap();
        let _ = fs::remove_dir_all(&sd);
        assert_eq!(remaining.len(), 2);
        assert!(!remaining.contains(&"atmosphere.bak-20260101-000001".to_string()));
        assert_eq!(saved, "pkg");
    }

    #[test]
    fn protected_user_data_survives_a_purge_plan() {
        let sd = card("survive");
        let files = expand_clean_paths(
            &sd,
            &strings(&[
                "atmosphere/config_templates",
                "atmosphere/stratosphere.romfs",
                "atmosphere/package3",
            ]),
        )
        .unwrap();
        let _ = fs::remove_dir_all(&sd);
        assert!(files.iter().all(|f| {
            let p = f.to_string_lossy();
            !p.contains("contents")
                && !p.contains("/config/")
                && !p.contains("hosts")
                && !p.contains("automatic_backups")
        }));
    }
}
