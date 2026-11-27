// ./src-tauri/src/core/sysmodules.rs
//! Sysmodule installation and toggle helpers.
//! Operational Notes: title IDs are validated before they are joined to the
//! Atmosphere contents directory; file operations remain rooted in the active SD card.

use super::utils;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
pub struct SysmoduleMeta {
    pub title_id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub enabled: bool,
}

#[derive(Deserialize)]
struct ToolboxJson {
    name: Option<String>,
    author: Option<String>,
    description: Option<String>,
}

pub struct SysmoduleManager {
    sd_root: PathBuf,
}

impl SysmoduleManager {
    pub fn new(sd_root: PathBuf) -> Self {
        Self { sd_root }
    }

    pub fn list_sysmodules(&self) -> Result<Vec<SysmoduleMeta>> {
        let contents_candidate = self.sd_root.join("atmosphere").join("contents");
        if !contents_candidate.exists() {
            return Ok(Vec::new());
        }
        let contents_dir =
            utils::safe_join(&self.sd_root, std::path::Path::new("atmosphere/contents"))?;

        let mut sysmodules = Vec::new();
        let entries = fs::read_dir(&contents_dir)
            .map_err(|e| anyhow!("Failed to read contents directory: {}", e))?;

        for entry in entries.flatten() {
            let file_type = entry.file_type().map_err(|error| {
                anyhow!(
                    "Failed to inspect sysmodule entry {}: {error}",
                    entry.path().display()
                )
            })?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if !file_type.is_dir() {
                continue;
            }

            let dir_name = entry.file_name().to_string_lossy().into_owned();
            // Validate if it is a 16-character hexadecimal Title ID
            if dir_name.len() != 16 || !dir_name.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }

            let title_id = dir_name.to_uppercase();
            let boot2_flag_path = utils::safe_join(&path, std::path::Path::new("boot2.flag"))?;
            let enabled = boot2_flag_path.exists();

            // Load custom metadata
            let toolbox_json_path = utils::safe_join(&path, std::path::Path::new("toolbox.json"))?;
            let mut name = String::new();
            let mut author = String::new();
            let mut description = String::new();

            if let Ok(content) = fs::read_to_string(&toolbox_json_path) {
                let parsed_res = serde_json::from_str::<ToolboxJson>(&content);
                if let Ok(parsed) = parsed_res {
                    name = parsed.name.unwrap_or_default();
                    author = parsed.author.unwrap_or_default();
                    description = parsed.description.unwrap_or_default();
                }
            }

            // Fallback to static mapping of known sysmodules
            if name.is_empty() {
                let (k_name, k_auth, k_desc) = match title_id.as_str() {
                    "00FF00000000000A" => (
                        "sys-clk",
                        "RetroNX Team",
                        "Overclocking and underclocking system module for optimizing games.",
                    ),
                    "00FF00001000000A" => (
                        "sys-con",
                        "Cathery",
                        "Allows using third-party USB controllers (DualShock 4, Xbox One, etc.).",
                    ),
                    "0100000000000352" => (
                        "EdiZon Overlay",
                        "tomvita / WerWolv",
                        "In-game cheat management overlay using Tesla menu.",
                    ),
                    "0100000000000452" => (
                        "emuiibo",
                        "XorTroll",
                        "Amiibo emulation utility and virtual amiibo generator.",
                    ),
                    "0100000000000852" => (
                        "sys-ftpd-light",
                        "jakibaki",
                        "Wireless FTP server running continuously in the background.",
                    ),
                    "010000000000000D" => (
                        "ldn_mitm",
                        "spacemeowx2",
                        "Allows playing local wireless games online over networks.",
                    ),
                    "0100000000000008" => (
                        "sys-pip",
                        "Cathery",
                        "Allows capturing screenshots and video recordings on unsupported screens.",
                    ),
                    "4200000000000010" => (
                        "TriPlayer",
                        "XorTroll",
                        "Background audio player for listening to MP3/FLAC music during gameplay.",
                    ),
                    _ => ("", "", ""),
                };

                if !k_name.is_empty() {
                    name = k_name.to_string();
                    author = k_auth.to_string();
                    description = k_desc.to_string();
                } else {
                    name = format!("Sysmodule {}", title_id);
                    author = "Unknown".to_string();
                    description =
                        "No metadata or toolbox.json found for this sysmodule.".to_string();
                }
            }

            sysmodules.push(SysmoduleMeta {
                title_id,
                name,
                author,
                description,
                enabled,
            });
        }

        sysmodules.sort_by_key(|a| a.name.to_lowercase());
        Ok(sysmodules)
    }

    pub fn toggle_sysmodule(&self, title_id: &str, enabled: bool) -> Result<()> {
        let title_id = validate_title_id(title_id)?;
        let contents_dir =
            utils::safe_join(&self.sd_root, std::path::Path::new("atmosphere/contents"))?;
        let folder_path = utils::safe_join(&contents_dir, std::path::Path::new(&title_id))?;
        if !folder_path.exists() {
            return Err(anyhow!("Sysmodule folder {} does not exist", title_id));
        }

        let boot2_flag_path = utils::safe_join(&folder_path, std::path::Path::new("boot2.flag"))?;
        if enabled {
            fs::write(boot2_flag_path, "")
                .map_err(|e| anyhow!("Failed to write boot2.flag: {}", e))?;
        } else {
            if boot2_flag_path.exists() {
                fs::remove_file(boot2_flag_path)
                    .map_err(|e| anyhow!("Failed to delete boot2.flag: {}", e))?;
            }
        }

        Ok(())
    }
}

fn validate_title_id(raw: &str) -> Result<String> {
    let normalized = raw.trim();
    if normalized.len() != 16
        || !normalized
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(anyhow!("Invalid sysmodule title ID"));
    }
    Ok(normalized.to_ascii_uppercase())
}
