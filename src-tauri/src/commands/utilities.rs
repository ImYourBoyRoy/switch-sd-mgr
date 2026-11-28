// ./src-tauri/src/commands/utilities.rs
//! Domain-specific controller for Switch environment manager utility commands.
//! Operational Notes: Included as a sub-module of the tauri command router.
use crate::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;

#[derive(Serialize)]
pub struct DnsStatus {
    pub static_default_blocked: bool,
    pub static_emummc_blocked: bool,
    pub live_pc_blocked: bool,
    pub static_default_status: String,
    pub static_emummc_status: String,
    pub live_pc_status: String,
    pub checked_domains: Vec<String>,
}

#[derive(Serialize)]
pub struct BenchmarkResult {
    pub write_speed_mbs: f64,
    pub read_speed_mbs: f64,
    pub integrity_passed: bool,
    pub test_file_path: String,
    pub measurement: String,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct BiosStatus {
    pub name: String,
    pub console: String,
    pub found: bool,
    pub hash_valid: bool,
    pub expected_hash: String,
    pub actual_hash: String,
    pub catalog_version: String,
    pub catalog_source: String,
}

const BIOS_CATALOG_VERSION: &str = "2026-09-03";
const BIOS_CATALOG_SOURCE: &str = "https://docs.libretro.com/library/bios/";
const MAX_BIOS_FILE_BYTES: u64 = 64 * 1024 * 1024;

struct BiosDefinition {
    name: &'static str,
    console: &'static str,
    expected_md5: &'static str,
}

const BIOS_DATABASE: [BiosDefinition; 3] = [
    BiosDefinition {
        name: "gba_bios.bin",
        console: "Game Boy Advance (mGBA)",
        expected_md5: "a860e8c0b6d573d191e4ec7db1b1e4f6",
    },
    BiosDefinition {
        name: "scph5501.bin",
        console: "PlayStation 1 (PCSX ReARMed, US)",
        expected_md5: "490f666e1afb15b7362b406ed1cea246",
    },
    BiosDefinition {
        name: "dc_boot.bin",
        console: "Sega Dreamcast (Flycast)",
        expected_md5: "e10c53c2f8b90bab96ead2d368858623",
    },
];

fn bios_status(
    definition: &BiosDefinition,
    found: bool,
    hash_valid: bool,
    actual_hash: impl Into<String>,
) -> BiosStatus {
    BiosStatus {
        name: definition.name.to_string(),
        console: definition.console.to_string(),
        found,
        hash_valid,
        expected_hash: definition.expected_md5.to_string(),
        actual_hash: actual_hash.into(),
        catalog_version: BIOS_CATALOG_VERSION.to_string(),
        catalog_source: BIOS_CATALOG_SOURCE.to_string(),
    }
}

#[tauri::command]
pub async fn cmd_write_bootlogo(
    state: tauri::State<'_, AppState>,
    pixels_rgba: Vec<u8>,
) -> Result<String, String> {
    if pixels_rgba.len() != 720 * 1280 * 4 {
        return Err(format!(
            "Incorrect pixel buffer length. Expected {}, got {}",
            720 * 1280 * 4,
            pixels_rgba.len()
        ));
    }

    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    tauri::async_runtime::spawn_blocking(move || write_bootlogo_sync(sd_root, pixels_rgba))
        .await
        .map_err(|error| format!("Bootlogo worker failed: {error}"))?
}

fn write_bootlogo_sync(sd_root: PathBuf, pixels_rgba: Vec<u8>) -> Result<String, String> {
    crate::core::guard::refuse_folder_on_main_card_text(&sd_root)?;
    std::fs::create_dir_all(&sd_root).map_err(|e| format!("Failed to create SD target: {e}"))?;
    let bootloader_dir = child_path(&sd_root, "bootloader")?;

    std::fs::create_dir_all(&bootloader_dir)
        .map_err(|e| format!("Failed to create bootloader folder: {}", e))?;

    let bmp_path = child_path(&bootloader_dir, "bootlogo.bmp")?;

    // 1. Build the 54-byte BMP Header for 720x1280 32-bit uncompressed BGRA
    let pixel_data_size = 720 * 1280 * 4;
    let file_size = 54 + pixel_data_size;
    let mut header = [0u8; 54];

    // File Header (14 bytes)
    header[0] = b'B';
    header[1] = b'M';
    header[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    header[10..14].copy_from_slice(&54u32.to_le_bytes());

    // DIB Header (40 bytes - BITMAPINFOHEADER)
    header[14..18].copy_from_slice(&40u32.to_le_bytes());
    header[18..22].copy_from_slice(&720i32.to_le_bytes());
    header[22..26].copy_from_slice(&1280i32.to_le_bytes());
    header[26..28].copy_from_slice(&1u16.to_le_bytes());
    header[28..30].copy_from_slice(&32u16.to_le_bytes());
    header[30..34].copy_from_slice(&0u32.to_le_bytes()); // BI_RGB (uncompressed)
    header[34..38].copy_from_slice(&(pixel_data_size as u32).to_le_bytes());
    header[38..42].copy_from_slice(&2835i32.to_le_bytes()); // 72 DPI
    header[42..46].copy_from_slice(&2835i32.to_le_bytes()); // 72 DPI

    // 2. Convert RGBA to BGRA and flip bottom-to-top as required by standard BMP files
    let mut bmp_pixels = vec![0u8; pixel_data_size];
    for y in 0..1280 {
        let src_y = 1279 - y; // Flip vertical
        for x in 0..720 {
            let src_idx = (src_y * 720 + x) * 4;
            let dest_idx = (y * 720 + x) * 4;

            bmp_pixels[dest_idx] = pixels_rgba[src_idx + 2]; // B
            bmp_pixels[dest_idx + 1] = pixels_rgba[src_idx + 1]; // G
            bmp_pixels[dest_idx + 2] = pixels_rgba[src_idx]; // R
            bmp_pixels[dest_idx + 3] = pixels_rgba[src_idx + 3]; // A
        }
    }

    // 3. Write and atomically replace the file so a failed conversion cannot
    // destroy the previous working bootlogo.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("Failed to create bootlogo transaction ID: {e}"))?
        .as_nanos();
    let temporary = crate::core::utils::safe_join(
        &bootloader_dir,
        &crate::core::utils::safe_relative_path(&format!(".bootlogo.bmp.part-{nonce}"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let write_result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| format!("Failed to create temporary BMP file: {e}"))?;
        file.write_all(&header)
            .map_err(|e| format!("Failed to write BMP header: {e}"))?;
        file.write_all(&bmp_pixels)
            .map_err(|e| format!("Failed to write BMP pixels: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Failed to flush BMP file: {e}"))?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = crate::core::utils::atomic_replace_file(&temporary, &bmp_path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Failed to finalize BMP file: {error}"));
    }

    Ok(format!(
        "Successfully converted and saved custom bootlogo to {}",
        bmp_path.to_string_lossy()
    ))
}

#[tauri::command]
pub async fn cmd_test_telemetry_blocks(
    state: tauri::State<'_, AppState>,
) -> Result<DnsStatus, String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let domains_to_check = vec![
            "conntest.nintendowifi.net".to_string(),
            "receive-lp1.dg.srv.nintendo.net".to_string(),
            "receive-lp1.erpt.srv.nintendo.net".to_string(),
        ];

        let default_hosts_path = child_path(&sd_root, "atmosphere/hosts/default.txt")?;
        let emummc_hosts_path = child_path(&sd_root, "atmosphere/hosts/emummc.txt")?;
        let static_default_status = check_hosts_file_status(&default_hosts_path, &domains_to_check);
        let static_emummc_status = check_hosts_file_status(&emummc_hosts_path, &domains_to_check);
        let live_pc_status = check_live_dns_status(&domains_to_check);

        Ok(DnsStatus {
            static_default_blocked: static_default_status == "blocked",
            static_emummc_blocked: static_emummc_status == "blocked",
            live_pc_blocked: live_pc_status == "blocked",
            static_default_status,
            static_emummc_status,
            live_pc_status,
            checked_domains: domains_to_check,
        })
    })
    .await
    .map_err(|error| format!("Telemetry diagnostic worker failed: {error}"))?
}

/// Read-only scan of the configured SD target. Never writes to the card.
#[tauri::command]
pub async fn cmd_preflight_scan(
    state: tauri::State<'_, AppState>,
) -> Result<crate::core::preflight::PreflightReport, String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::core::preflight::run_preflight(&sd_root, &crate::core::preflight::SystemProbe)
    })
    .await
    .map_err(|error| format!("Preflight worker failed: {error}"))
}

#[tauri::command]
pub async fn cmd_benchmark_storage(
    state: tauri::State<'_, AppState>,
) -> Result<BenchmarkResult, String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    tauri::async_runtime::spawn_blocking(move || benchmark_storage_sync(sd_root))
        .await
        .map_err(|error| format!("Storage benchmark worker failed: {error}"))?
}

fn benchmark_storage_sync(sd_root: PathBuf) -> Result<BenchmarkResult, String> {
    if !sd_root.exists() {
        return Err("SD Card directory is not connected or missing.".to_string());
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("Unable to create benchmark transaction ID: {e}"))?
        .as_nanos();
    let test_file_path = crate::core::utils::safe_join(
        &sd_root,
        &crate::core::utils::safe_relative_path(&format!(".sd-speedtest-{nonce}.tmp"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let test_size_bytes = 20 * 1024 * 1024; // 20 MB test is quick and diagnostic

    // Generate random mock data
    let mut write_data = vec![0u8; test_size_bytes];
    for (i, byte) in write_data.iter_mut().enumerate() {
        *byte = (i % 256) as u8;
    }

    // Hash original data for integrity check
    let original_hash = hash_bytes(&write_data);

    // 1. Benchmark Write
    let start_write = std::time::Instant::now();
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&test_file_path)
    {
        Ok(f) => f,
        Err(e) => {
            return Ok(BenchmarkResult {
                write_speed_mbs: 0.0,
                read_speed_mbs: 0.0,
                integrity_passed: false,
                test_file_path: test_file_path.to_string_lossy().to_string(),
                measurement:
                    "filesystem throughput only; not a proof of physical card authenticity"
                        .to_string(),
                error: Some(format!("Failed to create test file: {}", e)),
            });
        }
    };

    if let Err(e) = file.write_all(&write_data) {
        let _ = std::fs::remove_file(&test_file_path);
        return Ok(BenchmarkResult {
            write_speed_mbs: 0.0,
            read_speed_mbs: 0.0,
            integrity_passed: false,
            test_file_path: test_file_path.to_string_lossy().to_string(),
            measurement: "filesystem throughput only; not a proof of physical card authenticity"
                .to_string(),
            error: Some(format!("Failed to write benchmark blocks: {}", e)),
        });
    }

    let write_duration = start_write.elapsed().as_secs_f64();
    let write_speed_mbs = (test_size_bytes as f64 / (1024.0 * 1024.0)) / write_duration;

    // Flush cache to force disk write read
    drop(file);

    // 2. Benchmark Read
    let mut read_data = vec![0u8; test_size_bytes];
    let start_read = std::time::Instant::now();

    let mut file = match File::open(&test_file_path) {
        Ok(f) => f,
        Err(e) => {
            let _ = std::fs::remove_file(&test_file_path);
            return Ok(BenchmarkResult {
                write_speed_mbs,
                read_speed_mbs: 0.0,
                integrity_passed: false,
                test_file_path: test_file_path.to_string_lossy().to_string(),
                measurement:
                    "filesystem throughput only; not a proof of physical card authenticity"
                        .to_string(),
                error: Some(format!("Failed to open test file for reading: {}", e)),
            });
        }
    };

    if let Err(e) = file.read_exact(&mut read_data) {
        let _ = std::fs::remove_file(&test_file_path);
        return Ok(BenchmarkResult {
            write_speed_mbs,
            read_speed_mbs: 0.0,
            integrity_passed: false,
            test_file_path: test_file_path.to_string_lossy().to_string(),
            measurement: "filesystem throughput only; not a proof of physical card authenticity"
                .to_string(),
            error: Some(format!("Failed to read benchmark blocks: {}", e)),
        });
    }

    let read_duration = start_read.elapsed().as_secs_f64();
    let read_speed_mbs = (test_size_bytes as f64 / (1024.0 * 1024.0)) / read_duration;

    // Cleanup file. A cleanup failure is surfaced because the test file is
    // intentionally unique and should never be left behind silently.
    drop(file);
    let cleanup_error = std::fs::remove_file(&test_file_path)
        .err()
        .filter(|error| error.kind() != std::io::ErrorKind::NotFound)
        .map(|error| format!("Benchmark cleanup failed: {error}"));

    // 3. Verify integrity
    let read_hash = hash_bytes(&read_data);
    let integrity_passed = original_hash == read_hash;

    Ok(BenchmarkResult {
        write_speed_mbs,
        read_speed_mbs,
        integrity_passed,
        test_file_path: test_file_path.to_string_lossy().to_string(),
        measurement: "filesystem throughput only; integrity verifies round-trip data, not physical card authenticity".to_string(),
        error: cleanup_error,
    })
}

#[tauri::command]
pub async fn cmd_validate_retroarch_bios(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BiosStatus>, String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    tauri::async_runtime::spawn_blocking(move || validate_retroarch_bios_sync(sd_root))
        .await
        .map_err(|error| format!("BIOS validation worker failed: {error}"))?
}

fn validate_retroarch_bios_sync(sd_root: PathBuf) -> Result<Vec<BiosStatus>, String> {
    let retro_dir = child_path(&sd_root, "retroarch/cores/system")?;

    let mut results = Vec::new();

    for definition in &BIOS_DATABASE {
        let bios_path =
            crate::core::utils::safe_join(&retro_dir, std::path::Path::new(definition.name))
                .map_err(|error| error.to_string())?;
        if !bios_path.exists() {
            results.push(bios_status(definition, false, false, ""));
            continue;
        }

        let file_size = std::fs::metadata(&bios_path)
            .map_err(|error| format!("Failed to inspect {}: {error}", definition.name))?
            .len();
        if file_size > MAX_BIOS_FILE_BYTES {
            results.push(bios_status(
                definition,
                true,
                false,
                format!(
                    "File exceeds {} MiB safety limit",
                    MAX_BIOS_FILE_BYTES / (1024 * 1024)
                ),
            ));
            continue;
        }

        let mut file = match File::open(&bios_path) {
            Ok(f) => f,
            Err(_) => {
                results.push(bios_status(definition, true, false, "Error reading file"));
                continue;
            }
        };

        let mut buffer = Vec::new();
        if file.read_to_end(&mut buffer).is_err() {
            results.push(bios_status(definition, true, false, "Error reading file"));
            continue;
        }

        let actual_md5 = format!("{:x}", md5::compute(&buffer));
        let hash_valid = actual_md5 == definition.expected_md5;
        results.push(bios_status(definition, true, hash_valid, actual_md5));
    }

    Ok(results)
}

// --- Helper Functions ---

fn hash_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect()
}

fn child_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let safe_relative =
        crate::core::utils::safe_relative_path(relative).map_err(|e| e.to_string())?;
    if root.exists() {
        crate::core::utils::safe_join(root, &safe_relative).map_err(|e| e.to_string())
    } else {
        Ok(root.join(safe_relative))
    }
}

/// Reads an Atmosphere hosts file and reports whether every checked domain is
/// covered. Atmosphere matches entries top to bottom (first match wins) and
/// supports `*`/`?` wildcards, so `127.0.0.1 *nintendo*` covers every Nintendo host.
/// Any matching entry keeps the console away from the real server: loopback and
/// unspecified addresses are plain blocks, and other addresses (for example the
/// documented conntest sinkhole) are redirects, which also protect the console.
fn check_hosts_file_status(path: &PathBuf, domains: &[String]) -> String {
    match std::fs::read_to_string(path) {
        Ok(content) => crate::core::hosts::hosts_content_status(&content, domains),
        Err(_) => "inconclusive".to_string(),
    }
}

fn check_live_dns_status(domains: &[String]) -> String {
    // Attempt DNS lookup on checked domains using std::net::ToSocketAddrs
    // Since DNS-MITM / 90DNS blocks resolution, a blocked query will either fail to resolve,
    // or resolve directly to loopback IP addresses.
    // If it resolves successfully to a real external Nintendo IP, it is NOT blocked.
    use std::net::ToSocketAddrs;

    let mut blocked_count = 0;
    let mut reachable_count = 0;
    let mut dns_failure_count = 0;
    for domain in domains {
        // Query domain with default port 80
        let query = format!("{}:80", domain);
        match query.to_socket_addrs() {
            Ok(mut addrs) => {
                // If it resolves, check if it resolves to loopback IP
                if let Some(addr) = addrs.next() {
                    let ip = addr.ip();
                    if ip.is_loopback() || ip.is_unspecified() {
                        blocked_count += 1;
                    } else {
                        reachable_count += 1;
                    }
                }
            }
            Err(_) => {
                dns_failure_count += 1;
            }
        }
    }

    if blocked_count == domains.len() {
        "blocked".to_string()
    } else if reachable_count > 0 {
        "reachable".to_string()
    } else if dns_failure_count == domains.len() {
        "dns_failure".to_string()
    } else {
        "inconclusive".to_string()
    }
}

#[tauri::command]
pub async fn cmd_backup_sd(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    zip_path: String,
) -> Result<(), String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mgr = crate::core::backup::BackupManager::new(sd_root);
        mgr.backup_core(std::path::Path::new(&zip_path), &app)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|error| format!("Backup worker failed: {error}"))?
}

#[tauri::command]
pub async fn cmd_restore_sd(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    zip_path: String,
) -> Result<(), String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    crate::core::guard::refuse_folder_on_main_card_text(&sd_root)?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mgr = crate::core::backup::BackupManager::new(sd_root);
        mgr.restore_core(std::path::Path::new(&zip_path), &app)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|error| format!("Restore worker failed: {error}"))?;
    if result.is_ok() {
        invalidate_updates_cache(&state);
    }
    result
}

#[tauri::command]
pub async fn cmd_preview_sd_restore(
    state: tauri::State<'_, AppState>,
    zip_path: String,
) -> Result<crate::core::backup::BackupPreview, String> {
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mgr = crate::core::backup::BackupManager::new(sd_root);
        mgr.preview_restore(std::path::Path::new(&zip_path))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|error| format!("Restore preview worker failed: {error}"))?
}
