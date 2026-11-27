// ./src-tauri/src/core/utils.rs
//! Shared retry, atomic-write, path-containment, and safe-delete primitives.
//! Operational Notes: all callers should use these helpers before touching user-controlled paths.
use anyhow::{Result, anyhow};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::Duration;
use tracing::warn;

/// Retries an Operation that might fail due to file locks (Windows)
pub fn retry_op<F, T, E>(mut op: F, retries: u32, delay: Duration) -> Result<T, E>
where
    F: FnMut() -> Result<T, E>,
    E: std::fmt::Display,
{
    let mut last_err = None;
    for i in 0..retries {
        match op() {
            Ok(val) => return Ok(val),
            Err(e) => {
                warn!(
                    "   [WAIT] Operation failed, retrying ({}/{}): {}",
                    i + 1,
                    retries,
                    e
                );
                last_err = Some(e);
                if i < retries - 1 {
                    thread::sleep(delay);
                }
            }
        }
    }
    Err(last_err.expect("Retry failed without error"))
}

pub fn safe_delete<P: AsRef<Path>>(path: P) -> std::io::Result<()> {
    let path = path.as_ref();
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };

    retry_op(
        || {
            if metadata.file_type().is_symlink() {
                fs::remove_file(path)
            } else if metadata.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            }
        },
        5,
        Duration::from_millis(1500),
    )
}

/// Replace a file while retaining the previous version until the new file has
/// been moved into place. This keeps configuration and generated binary assets
/// from being truncated when a write or rename fails on Windows.
pub fn atomic_replace_file(temp: &Path, destination: &Path) -> Result<()> {
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("Destination has no valid filename"))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| anyhow!("Unable to create replacement ID: {error}"))?
        .as_nanos();
    let backup = destination.with_file_name(format!(".{file_name}.previous-{nonce}"));
    let had_previous = destination.exists();

    if had_previous {
        fs::rename(destination, &backup)?;
    }
    if let Err(error) = fs::rename(temp, destination) {
        let restore_error = if had_previous {
            fs::rename(&backup, destination).err()
        } else {
            None
        };
        return Err(match restore_error {
            Some(restore_error) => anyhow!(
                "Unable to replace {}: {error}; restoring the previous file also failed: {restore_error}",
                destination.display()
            ),
            None => anyhow!("Unable to replace {}: {error}", destination.display()),
        });
    }
    if had_previous && let Err(error) = fs::remove_file(&backup) {
        warn!(path = %backup.display(), %error, "Replacement committed; retaining previous file after cleanup failure");
    }
    Ok(())
}

/// Write bytes to a sibling temporary file and replace the destination only
/// after the complete payload has been flushed and synchronized.
pub fn atomic_write(destination: &Path, content: &[u8]) -> Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("Destination has no valid filename"))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| anyhow!("Unable to create write transaction ID: {error}"))?
        .as_nanos();
    let temporary = destination.with_file_name(format!(".{file_name}.tmp-{nonce}"));
    let result = (|| -> Result<()> {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(content)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        atomic_replace_file(&temporary, destination)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn clean_version(version: &str) -> String {
    let v = version.trim().trim_matches('"');
    if v.to_lowercase().starts_with('v') {
        v[1..].to_string()
    } else {
        v.to_string()
    }
}

/// Compare release versions using semver first and a deterministic numeric
/// component fallback for firmware tags that contain vendor text.
pub fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    fn numeric_fallback(version: &str) -> Vec<u64> {
        let mut values = Vec::new();
        let mut current = String::new();
        for character in version.trim().trim_start_matches(['v', 'V']).chars() {
            if character.is_ascii_digit() {
                current.push(character);
            } else if !current.is_empty() {
                values.push(current.parse::<u64>().unwrap_or(u64::MAX));
                current.clear();
            }
        }
        if !current.is_empty() {
            values.push(current.parse::<u64>().unwrap_or(u64::MAX));
        }
        if values.is_empty() {
            values.push(0);
        }
        values
    }

    let normalize = |version: &str| {
        version
            .trim()
            .trim_start_matches(['v', 'V'])
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    };
    match (
        semver::Version::parse(&normalize(left)),
        semver::Version::parse(&normalize(right)),
    ) {
        (Ok(left), Ok(right)) => left.cmp(&right),
        _ => numeric_fallback(left).cmp(&numeric_fallback(right)),
    }
}

/// Parse an archive or manifest path as a safe relative path.
///
/// ZIP entries always use `/`, while user-authored manifests may contain
/// Windows separators. Both are normalized before validation. Absolute paths,
/// drive-qualified paths, and traversal components are rejected rather than
/// silently normalized.
pub fn safe_relative_path(raw: &str) -> Result<PathBuf> {
    let normalized = raw.replace('\\', "/");
    if normalized.is_empty() || normalized.contains('\0') {
        return Err(anyhow!("Path is empty or contains a NUL byte"));
    }

    let mut result = PathBuf::new();
    for (index, component) in Path::new(&normalized).components().enumerate() {
        match component {
            Component::Normal(value) => {
                let value = value.to_string_lossy();
                if index == 0 && value.len() == 2 && value.ends_with(':') {
                    return Err(anyhow!("Drive-qualified path is not allowed: {raw}"));
                }
                // Use the same portable filename policy on every host. Windows
                // aliases, device names and alternate data streams must not pass
                // validation just because an archive is inspected on Linux.
                let stem = value
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_uppercase();
                if value.ends_with(['.', ' '])
                    || value.chars().any(|c| {
                        c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*')
                    })
                    || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                    || ["COM", "LPT"].iter().any(|prefix| {
                        stem.strip_prefix(prefix).is_some_and(|suffix| {
                            matches!(
                                suffix,
                                "1" | "2"
                                    | "3"
                                    | "4"
                                    | "5"
                                    | "6"
                                    | "7"
                                    | "8"
                                    | "9"
                                    | "¹"
                                    | "²"
                                    | "³"
                            )
                        })
                    })
                {
                    return Err(anyhow!("Non-portable path component: {value}"));
                }
                result.push(value.as_ref());
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                return Err(anyhow!("Unsafe path is not allowed: {raw}"));
            }
        }
    }

    if result.as_os_str().is_empty() {
        return Err(anyhow!("Path does not contain a file or directory: {raw}"));
    }
    Ok(result)
}

pub fn safe_file_name(raw: &str) -> Result<String> {
    let path = safe_relative_path(raw)?;
    if path.components().count() != 1 {
        return Err(anyhow!("Filename must not contain directories: {raw}"));
    }
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| anyhow!("Filename is empty: {raw}"))
}

/// Return a path below an existing trusted root; reject every descendant link,
/// including dangling symlinks. Callers must revalidate before mutation. This
/// does not claim protection against a hostile concurrent filesystem writer.
pub fn safe_join(root: &Path, relative: &Path) -> Result<PathBuf> {
    let root = root
        .canonicalize()
        .map_err(|e| anyhow!("Cannot resolve destination root {}: {e}", root.display()))?;
    let mut current = root.clone();

    for component in relative.components() {
        let Component::Normal(value) = component else {
            return Err(anyhow!("Only safe relative paths may be joined"));
        };
        current.push(value);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(anyhow!(
                    "Symbolic links are not allowed beneath destination root: {}",
                    current.display()
                ));
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        if current.exists() {
            current = current.canonicalize().map_err(|e| {
                anyhow!("Cannot resolve destination path {}: {e}", current.display())
            })?;
            if !current.starts_with(&root) {
                return Err(anyhow!("Resolved path escapes destination root"));
            }
        }
    }

    if !current.starts_with(&root) {
        return Err(anyhow!("Resolved path escapes destination root"));
    }
    Ok(current)
}

/// CFW maintenance must never modify console-managed game/save or emuMMC data.
pub fn is_protected_sd_path(relative: &Path) -> bool {
    relative.components().next().is_some_and(|component| {
        matches!(
            component
                .as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .as_str(),
            "nintendo" | "emummc" | "emu-mmc"
        )
    })
}

/// Resolve a manifest entry beneath the active SD root.
pub fn resolve_manifest_path(f: &str, sd_root: &Path, rcm_root: Option<&Path>) -> Result<PathBuf> {
    let resolved = resolve_manifest_path_inner(f, sd_root, rcm_root)?;
    for root in std::iter::once(sd_root).chain(rcm_root) {
        let root = root.canonicalize()?;
        if let Ok(relative) = resolved.strip_prefix(&root) {
            if relative.as_os_str().is_empty() || is_protected_sd_path(relative) {
                return Err(anyhow!(
                    "Manifest targets a root or protected console data: {f}"
                ));
            }
            return Ok(resolved);
        }
    }
    Err(anyhow!("Manifest path is outside active targets: {f}"))
}

fn resolve_manifest_path_inner(
    f: &str,
    sd_root: &Path,
    rcm_root: Option<&Path>,
) -> Result<PathBuf> {
    let normalized = f.trim().replace('\\', "/");
    let path = PathBuf::from(&normalized);

    // If it's already a relative path, let's see if we should strip "sd" or "sd/"
    if path.is_relative() {
        let mut components = path.components();
        if let Some(first) = components.next() {
            let first_str = first.as_os_str().to_string_lossy().to_lowercase();
            if first_str == "sd" {
                let rest = components.as_path().to_string_lossy();
                if rest.is_empty() {
                    return Ok(sd_root.to_path_buf());
                }
                let relative = safe_relative_path(&rest)?;
                return safe_join(sd_root, &relative);
            }
            if matches!(first_str.as_str(), "rcmloader" | "bootbin") {
                let root = rcm_root.ok_or_else(|| anyhow!("RCM Loader root is not configured"))?;
                let rest = components.as_path().to_string_lossy();
                if rest.is_empty() {
                    return Ok(root.to_path_buf());
                }
                let relative = safe_relative_path(&rest)?;
                return safe_join(root, &relative);
            }
        }
        let relative = safe_relative_path(&normalized)?;
        return safe_join(sd_root, &relative);
    }

    // Absolute entries are accepted only when they already belong to the active
    // configured root. We intentionally do not guess from folder names such as
    // `atmosphere`; doing so would let a crafted manifest redirect operations to
    // an unrelated directory that merely contains a standard CFW folder name.
    if let Ok(relative) = path.strip_prefix(sd_root) {
        let relative = safe_relative_path(&relative.to_string_lossy())?;
        return safe_join(sd_root, &relative);
    }
    if let Some(rcm_root) = rcm_root
        && let Ok(relative) = path.strip_prefix(rcm_root)
    {
        let relative = safe_relative_path(&relative.to_string_lossy())?;
        return safe_join(rcm_root, &relative);
    }

    Err(anyhow!("Manifest path is outside the active SD root: {f}"))
}

#[cfg(test)]
mod tests {
    use super::{resolve_manifest_path, safe_relative_path};
    use std::fs;

    #[test]
    fn safe_relative_path_accepts_nested_forward_and_backslash_paths() {
        assert_eq!(
            safe_relative_path("atmosphere/contents/app/config.ini").unwrap(),
            std::path::PathBuf::from("atmosphere/contents/app/config.ini")
        );
        assert_eq!(
            safe_relative_path(r"atmosphere\contents\app\config.ini").unwrap(),
            std::path::PathBuf::from("atmosphere/contents/app/config.ini")
        );
    }

    #[test]
    fn safe_relative_path_rejects_absolute_drive_and_traversal_paths() {
        assert!(safe_relative_path("../outside.txt").is_err());
        assert!(safe_relative_path(r"..\outside.txt").is_err());
        assert!(safe_relative_path("/outside.txt").is_err());
        assert!(safe_relative_path("C:/outside.txt").is_err());
    }

    #[test]
    fn manifest_resolution_rejects_unknown_absolute_paths() {
        let root = std::env::temp_dir().join(format!("switch-sd-mgr-utils-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        assert!(resolve_manifest_path("C:/Users/Public/outside.txt", &root, None).is_err());
        let _ = fs::remove_dir_all(root);
    }
}

/// `atmosphere/contents/<16 hex digits>/exefs.nsp` is a sysmodule's program, not a game NSP.
/// Works on a lower- or mixed-case entry name that may carry a wrapper folder prefix.
pub fn is_sysmodule_binary(name: &str) -> bool {
    let normalized = name.replace('\\', "/").to_lowercase();
    let parts: Vec<&str> = normalized.split('/').collect();
    let n = parts.len();
    n >= 4
        && parts[n - 1] == "exefs.nsp"
        && parts[n - 3] == "contents"
        && parts[n - 4] == "atmosphere"
        && parts[n - 2].len() == 16
        && parts[n - 2].chars().all(|c| c.is_ascii_hexdigit())
}

/// Files of the Atmosphere tree (`atmosphere/...`, including `hbl.nsp` and every sysmodule's
/// `exefs.nsp`) and of SaltyNX (`SaltySD/...`, including its required `.elf` files) are runtime
/// components. The global blacklist, which exists to keep game NSPs and debug files out of
/// packages, must never apply to them. A single wrapper folder in front is tolerated.
pub fn is_install_critical_path(name: &str) -> bool {
    let normalized = name.replace('\\', "/").to_lowercase();
    let parts: Vec<&str> = normalized.split('/').collect();
    let critical = |part: &&str| *part == "atmosphere" || *part == "saltysd";
    // A first folder that is itself a normal SD folder cannot be a wrapper around the tree.
    const SD_TOPS: [&str; 4] = ["switch", "config", "bootloader", ".overlays"];
    match parts.first() {
        Some(first) if critical(first) => true,
        Some(first) if SD_TOPS.contains(first) => false,
        _ => parts.len() > 2 && parts.get(1).is_some_and(critical),
    }
}

/// A homebrew app (`switch/.../*.nro`). When a package no longer ships one it was installed
/// earlier, the app is kept and reported rather than deleted: apps are things people use.
pub fn is_homebrew_app(path: &std::path::Path) -> bool {
    let normalized = path.to_string_lossy().replace('\\', "/").to_lowercase();
    normalized.ends_with(".nro")
        && (normalized.contains("/switch/") || normalized.starts_with("switch/"))
}

/// True when an update would remove more than half of a package's previously installed files,
/// which usually means a different (smaller) release asset was chosen.
pub fn suspicious_shrink(previous_files: usize, new_files: usize) -> bool {
    previous_files >= 8 && new_files * 2 < previous_files
}

/// Sysmodule programs an install would delete without putting a new one in their place.
/// Removing one silently breaks the sysmodule (for example sys-patch), so callers abort instead.
pub fn lost_sysmodule_binaries(
    obsolete: &[std::path::PathBuf],
    destinations: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    obsolete
        .iter()
        .filter(|path| is_sysmodule_binary(&path.to_string_lossy()))
        .filter(|path| !destinations.contains(path))
        .cloned()
        .collect()
}

#[cfg(test)]
mod sysmodule_guard_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn only_contents_exefs_nsp_counts_as_a_sysmodule_binary() {
        assert!(is_sysmodule_binary(
            "atmosphere/contents/420000000000000B/exefs.nsp"
        ));
        assert!(is_sysmodule_binary(
            "Pack-1.0/atmosphere/contents/420000000000000b/EXEFS.NSP"
        ));
        assert!(is_sysmodule_binary(
            "sd\\atmosphere\\contents\\0100000000C0FFEE\\exefs.nsp"
        ));
        assert!(!is_sysmodule_binary("switch/game.nsp"));
        assert!(!is_sysmodule_binary(
            "atmosphere/contents/420000000000000B/other.nsp"
        ));
        assert!(!is_sysmodule_binary("atmosphere/contents/short/exefs.nsp"));
        assert!(!is_sysmodule_binary("exefs.nsp"));
    }

    #[test]
    fn runtime_trees_are_exempt_from_the_global_blacklist() {
        assert!(is_install_critical_path("atmosphere/hbl.nsp"));
        assert!(is_install_critical_path(
            "atmosphere/contents/420000000000000B/exefs.nsp"
        ));
        assert!(is_install_critical_path("SaltySD/saltysd_core.elf"));
        assert!(is_install_critical_path(
            "Pack-1.0/SaltySD/saltysd_core.elf"
        ));
        assert!(!is_install_critical_path("switch/game.nsp"));
        assert!(!is_install_critical_path("switch/atmosphere/x.nsp"));
        assert!(!is_install_critical_path("hbl.nsp"));
    }

    #[test]
    fn homebrew_apps_are_recognised_by_folder_and_extension() {
        assert!(is_homebrew_app(std::path::Path::new(
            "/run/media/x/SD/switch/Lockpick.nro"
        )));
        assert!(is_homebrew_app(std::path::Path::new("switch/app/App.NRO")));
        assert!(!is_homebrew_app(std::path::Path::new(
            "/sd/switch/.overlays/x.ovl"
        )));
        assert!(!is_homebrew_app(std::path::Path::new(
            "/sd/config/tool.nro.txt"
        )));
        assert!(!is_homebrew_app(std::path::Path::new(
            "/sd/bootloader/payloads/x.bin"
        )));
    }

    #[test]
    fn shrinking_a_package_by_more_than_half_is_suspicious() {
        assert!(suspicious_shrink(40, 1));
        assert!(suspicious_shrink(10, 4));
        assert!(!suspicious_shrink(10, 5));
        assert!(!suspicious_shrink(4, 0), "small packages are never flagged");
    }

    #[test]
    fn losing_a_sysmodule_program_is_detected_but_replacing_it_is_fine() {
        let old = vec![
            PathBuf::from("/sd/atmosphere/contents/420000000000000B/exefs.nsp"),
            PathBuf::from("/sd/atmosphere/contents/4200000000000010/exefs.nsp"),
            PathBuf::from("/sd/switch/app.nro"),
        ];
        let new = vec![PathBuf::from(
            "/sd/atmosphere/contents/4200000000000010/exefs.nsp",
        )];
        assert_eq!(
            lost_sysmodule_binaries(&old, &new),
            vec![PathBuf::from(
                "/sd/atmosphere/contents/420000000000000B/exefs.nsp"
            )]
        );
        assert!(lost_sysmodule_binaries(&old, &old).is_empty());
    }
}

/// Name of a zip entry as an owned string. `zip` 9 returns a `Result` because an entry name may not be
/// valid UTF-8; such an entry gets a marker name that every path check in this project rejects
/// (it is absolute-looking and escapes the directory), so it can never be extracted or matched.
pub fn entry_name<R: std::io::Read + ?Sized>(entry: &zip::read::ZipFile<'_, R>) -> String {
    entry
        .name()
        .map(|name| name.into_owned())
        .unwrap_or_else(|_| "/../invalid-entry-name".to_string())
}

/// AES-128 cipher from a 16-byte key (every caller slices a fixed 16-byte key).
pub fn aes128(key: &[u8]) -> aes::Aes128 {
    use aes::cipher::KeyInit;
    aes::Aes128::new_from_slice(key).expect("an AES-128 key is 16 bytes")
}

/// View of a 16-byte slice as one AES block (every caller passes exactly 16 bytes).
pub fn aes_block(bytes: &mut [u8]) -> &mut aes::cipher::Array<u8, aes::cipher::consts::U16> {
    aes::cipher::Array::slice_as_mut_array(bytes).expect("an AES block is 16 bytes")
}

/// XTS tweak with the sector number big-endian, as the Switch's storage encryption uses.
pub fn be_tweak(sector: u128) -> aes::cipher::Array<u8, aes::cipher::consts::U16> {
    aes::cipher::Array(sector.to_be_bytes())
}
