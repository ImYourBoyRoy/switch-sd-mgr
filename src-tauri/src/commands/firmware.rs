// ./src-tauri/src/commands/firmware.rs
//! Domain-specific controller for Switch environment manager commands related to firmware.
//! Operational Notes: Included as a sub-module of the tauri command router.
use crate::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

struct TemporaryFile(PathBuf);

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.0.display(), %error, "Failed to clean up temporary firmware archive");
        }
    }
}

fn cleanup_extracted_files(paths: &[PathBuf]) -> Option<String> {
    let failures: Vec<String> = paths
        .iter()
        .filter_map(|path| {
            crate::core::utils::safe_delete(path)
                .err()
                .map(|error| format!("{}: {error}", path.display()))
        })
        .collect();
    (!failures.is_empty()).then(|| failures.join("; "))
}

#[tauri::command]
pub async fn cmd_get_atmosphere_version(
    state: tauri::State<'_, AppState>,
) -> Result<Option<String>, String> {
    let cm = state.config_mgr.lock().unwrap();
    let app_config = state.app_config.lock().unwrap();
    let (_, manifest_path) = source_paths(&cm, &app_config);
    let manifest =
        crate::core::manifest::ManifestManager::new(manifest_path).map_err(|e| e.to_string())?;
    if let Some(entry) = manifest.data.entries.get("atmosphere") {
        Ok(Some(entry.version.clone()))
    } else {
        let sd_root = &cm.sd_root;
        let atmosphere_dir = sd_root.join("atmosphere");
        if atmosphere_dir.exists() {
            Ok(Some("detected".to_string()))
        } else {
            Ok(None)
        }
    }
}

#[tauri::command]
pub async fn cmd_get_hekate_version(
    state: tauri::State<'_, AppState>,
) -> Result<Option<String>, String> {
    let cm = state.config_mgr.lock().unwrap();
    let app_config = state.app_config.lock().unwrap();
    let (_, manifest_path) = source_paths(&cm, &app_config);
    let manifest =
        crate::core::manifest::ManifestManager::new(manifest_path).map_err(|e| e.to_string())?;
    if let Some(entry) = manifest.data.entries.get("hekate") {
        Ok(Some(entry.version.clone()))
    } else {
        let sd_root = &cm.sd_root;
        let hekate_bin = sd_root.join("bootloader/update.bin");
        if hekate_bin.exists() {
            Ok(Some("detected".to_string()))
        } else {
            Ok(None)
        }
    }
}

#[tauri::command]
pub async fn cmd_download_firmware(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    version: String,
    url: String,
) -> Result<String, String> {
    download_firmware_logic(&state, Some(&app), version, url, None).await
}

/// Downloads a firmware ZIP, validates it completely, then replaces the contents of `SD/firmware`.
/// `expected_sha256` (the digest GitHub computed for the asset) is checked before anything on
/// the card is touched. Shared by the GUI command and the CLI.
pub async fn download_firmware_logic(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    version: String,
    url: String,
    expected_sha256: Option<&str>,
) -> Result<String, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Another workspace operation is running".to_string())?;
    use crate::core::downloader::Downloader;
    use std::fs::File;
    use zip::ZipArchive;

    emit_progress(
        app,
        "firmware",
        format!("Initializing Firmware v{} download...", version),
        None,
        Some(1),
        Some(3),
    );

    let (sd_root, temp_dir, user_agent, network) = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        let temp_dir =
            cm.resolve_data_file(app_config.paths.get("temp_dir").map(|s| s.as_str()), "temp");
        let user_agent = app_config
            .network
            .get("user_agent")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        (
            cm.sd_root.clone(),
            temp_dir,
            user_agent,
            app_config.network.clone(),
        )
    };

    crate::core::guard::refuse_folder_on_main_card_text(&sd_root)?;
    std::fs::create_dir_all(&sd_root).map_err(|e| e.to_string())?;
    let firmware_dir = crate::core::utils::safe_join(&sd_root, Path::new("firmware"))
        .map_err(|e| e.to_string())?;

    // 1. Download ZIP
    let version_name = crate::core::utils::safe_file_name(&version).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| format!("Unable to create firmware transaction ID: {error}"))?
        .as_nanos();
    let tmp_zip = crate::core::utils::safe_join(
        &temp_dir,
        &crate::core::utils::safe_relative_path(&format!(".firmware-{version_name}-{nonce}.zip"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let _temporary_zip = TemporaryFile(tmp_zip.clone());
    let downloader = Downloader::from_network_config(user_agent.as_deref(), &network)
        .map_err(|e| e.to_string())?;

    emit_progress(
        app,
        "firmware",
        format!("Downloading Firmware v{} zip...", version),
        None,
        Some(2),
        Some(3),
    );
    let hash = downloader
        .download_file(&url, &tmp_zip)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(expected) = expected_sha256
        && !expected.eq_ignore_ascii_case(&hash)
    {
        return Err(format!(
            "SHA-256 mismatch for firmware {version}: expected {expected}, downloaded {hash}. Nothing on the card was changed."
        ));
    }

    // 2. Flat unpack ZIP into /SD/firmware/
    emit_progress(
        app,
        "firmware",
        "Extracting firmware files...",
        None,
        Some(3),
        Some(3),
    );

    let file = File::open(&tmp_zip)
        .map_err(|e| format!("Failed to open downloaded firmware zip: {}", e))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Failed to parse zip archive: {}", e))?;
    const MAX_FIRMWARE_ENTRIES: usize = 50_000;
    const MAX_FIRMWARE_UNCOMPRESSED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
    if archive.len() > MAX_FIRMWARE_ENTRIES {
        return Err(format!(
            "Firmware archive contains too many entries (maximum {})",
            MAX_FIRMWARE_ENTRIES
        ));
    }

    // Validate the complete archive before writing any new firmware files. The
    // accepted wipe-before-extract behavior remains unchanged, but malformed archives
    // cannot leave a partially extracted replacement behind.
    let mut validated_names = HashSet::new();
    let mut validated_bytes = 0u64;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed to validate zip entry: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        if entry.is_symlink() {
            return Err(format!(
                "Firmware archive contains a symbolic link: {}",
                crate::core::utils::entry_name(&entry)
            ));
        }
        let relative =
            crate::core::utils::safe_relative_path(&crate::core::utils::entry_name(&entry))
                .map_err(|e| {
                    format!(
                        "Unsafe firmware archive entry {}: {e}",
                        crate::core::utils::entry_name(&entry)
                    )
                })?;
        let filename = relative
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| {
                format!(
                    "Firmware archive entry has no filename: {}",
                    crate::core::utils::entry_name(&entry)
                )
            })?;
        let filename = crate::core::utils::safe_file_name(filename).map_err(|e| {
            format!(
                "Invalid firmware filename {}: {e}",
                crate::core::utils::entry_name(&entry)
            )
        })?;
        if !validated_names.insert(filename.to_ascii_lowercase()) {
            return Err(format!(
                "Firmware archive contains duplicate flattened filename: {filename}"
            ));
        }
        validated_bytes = validated_bytes
            .checked_add(entry.size())
            .ok_or_else(|| "Firmware archive size overflow".to_string())?;
        if validated_bytes > MAX_FIRMWARE_UNCOMPRESSED_BYTES {
            return Err("Firmware archive exceeds the 4 GiB uncompressed limit".to_string());
        }
    }

    // Surgical wipe of the existing /firmware directory contents to prevent mixed files and avoid pending-delete directory races.
    // This runs only after the new archive has downloaded and fully validated, so a failed
    // download or a malformed zip can no longer leave the card without any firmware.
    if firmware_dir.exists() {
        emit_progress(
            app,
            "firmware",
            "Clearing prior firmware directories...",
            None,
            Some(3),
            Some(3),
        );

        let mut clear_failed = false;
        if let Ok(entries) = std::fs::read_dir(&firmware_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Err(e) = crate::core::utils::safe_delete(&path) {
                    tracing::warn!("Failed to delete firmware entry {:?}: {}", path, e);
                    clear_failed = true;
                    break;
                }
            }
        } else {
            clear_failed = true;
        }

        if clear_failed {
            // Fallback: try safe-deleting the entire folder and recreating it
            crate::core::utils::safe_delete(&firmware_dir)
                .map_err(|e| format!("Failed to clear existing /firmware folder: {}", e))?;
            std::fs::create_dir_all(&firmware_dir)
                .map_err(|e| format!("Failed to create /firmware folder: {}", e))?;
        }
    } else {
        std::fs::create_dir_all(&firmware_dir)
            .map_err(|e| format!("Failed to create /firmware folder: {}", e))?;
    }

    let mut extracted_count = 0;
    let mut extracted_paths = Vec::new();
    let mut extracted_bytes = 0u64;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("Failed to read zip entry: {}", e))?;
        if file.is_dir() {
            continue;
        }
        let name = crate::core::utils::entry_name(&file);
        let relative = crate::core::utils::safe_relative_path(&name)
            .map_err(|e| format!("Unsafe firmware archive entry {name}: {e}"))?;
        let filename = relative
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| format!("Firmware archive entry has no filename: {name}"))?;
        let filename = crate::core::utils::safe_file_name(filename)
            .map_err(|e| format!("Invalid firmware filename {name}: {e}"))?;
        extracted_bytes = extracted_bytes
            .checked_add(file.size())
            .ok_or_else(|| "Firmware archive size overflow".to_string())?;
        if extracted_bytes > MAX_FIRMWARE_UNCOMPRESSED_BYTES {
            return Err("Firmware archive exceeds the 4 GiB uncompressed limit".to_string());
        }
        let destination = crate::core::utils::safe_join(&firmware_dir, Path::new(&filename))
            .map_err(|e| e.to_string())?;
        let temporary = crate::core::utils::safe_join(
            &firmware_dir,
            &crate::core::utils::safe_relative_path(&format!(".{filename}.part-{i}"))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let extract_result = (|| -> Result<(), String> {
            let mut outfile = File::create(&temporary)
                .map_err(|e| format!("Failed to create destination file: {e}"))?;
            std::io::copy(&mut file, &mut outfile)
                .map_err(|e| format!("Failed to extract file {name}: {e}"))?;
            outfile
                .sync_all()
                .map_err(|e| format!("Failed to flush extracted file {name}: {e}"))?;
            Ok(())
        })();
        if let Err(error) = extract_result {
            let cleanup_error = std::fs::remove_file(&temporary)
                .err()
                .filter(|error| error.kind() != std::io::ErrorKind::NotFound)
                .map(|error| format!("temporary file: {error}"));
            let error = match cleanup_error {
                Some(cleanup_error) => {
                    format!("{error}; extracted-file cleanup failed: {cleanup_error}")
                }
                None => error,
            };
            return Err(match cleanup_extracted_files(&extracted_paths) {
                Some(cleanup_error) => {
                    format!("{error}; extracted-file cleanup failed: {cleanup_error}")
                }
                None => error,
            });
        }
        if let Err(error) = crate::core::utils::atomic_replace_file(&temporary, &destination) {
            let cleanup_error = std::fs::remove_file(&temporary)
                .err()
                .filter(|error| error.kind() != std::io::ErrorKind::NotFound)
                .map(|error| format!("temporary file: {error}"));
            let error = format!("Failed to finalize extracted file {name}: {error}");
            let error = cleanup_error
                .map(|cleanup_error| {
                    format!("{error}; extracted-file cleanup failed: {cleanup_error}")
                })
                .unwrap_or(error);
            return Err(match cleanup_extracted_files(&extracted_paths) {
                Some(cleanup_error) => {
                    format!("{error}; extracted-file cleanup failed: {cleanup_error}")
                }
                None => error,
            });
        }
        extracted_paths.push(destination);
        extracted_count += 1;
    }

    emit_progress(
        app,
        "firmware",
        format!(
            "Successfully downloaded and extracted {} firmware files to /firmware!",
            extracted_count
        ),
        None,
        Some(3),
        Some(3),
    );

    Ok(format!(
        "Successfully extracted {} files to SD/firmware",
        extracted_count
    ))
}
