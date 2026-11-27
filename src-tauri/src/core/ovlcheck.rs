// ./src-tauri/src/core/ovlcheck.rs
//! Read-only check of Switch overlays (`.ovl`) and homebrew (`.nro`) for Atmosphere 1.10+ support.
//! Operational Notes: Ultrahand marks an overlay "Incompatible on AMS v1.10+" when its NRO has no
//! `LNY2` extension in the `MOD0` block (written by newer libnx builds). This module reads the same
//! marker so the toolkit can say which installed overlays Ultrahand will flag, and which release
//! build is fixed, before anything is installed. The rule was read from Ultrahand's open source;
//! this is an independent implementation. It never writes.
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OverlayCheck {
    pub file: String,
    pub size_bytes: u64,
    /// None when the file is not an NRO at all.
    pub ams110_ready: Option<bool>,
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Whether an NRO carries the `LNY2` marker (version >= 1) in its `MOD0` block.
/// Returns None when `data` is not an NRO.
pub fn supports_ams110(data: &[u8]) -> Option<bool> {
    if data.get(0x10..0x14)? != b"NRO0" {
        return None;
    }
    let mod0_relative = le32(data, 0x4)? as usize;
    let text_offset = le32(data, 0x20)? as usize;
    let mod0 = text_offset.checked_add(mod0_relative)?;
    let block = data.get(mod0..mod0.checked_add(60)?);
    Some(match block {
        Some(block) if &block[..4] == b"MOD0" && &block[52..56] == b"LNY2" => {
            u32::from_le_bytes(block[56..60].try_into().ok()?) >= 1
        }
        _ => false,
    })
}

/// Checks one file, or every `.ovl`/`.nro` directly inside a folder.
pub fn check_path(path: &Path) -> std::io::Result<Vec<OverlayCheck>> {
    let files: Vec<PathBuf> = if path.is_dir() {
        let mut found: Vec<PathBuf> = std::fs::read_dir(path)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|p| {
                p.is_file()
                    && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        e.eq_ignore_ascii_case("ovl") || e.eq_ignore_ascii_case("nro")
                    })
            })
            .collect();
        found.sort();
        found
    } else {
        vec![path.to_path_buf()]
    };
    files
        .into_iter()
        .map(|file| {
            let data = std::fs::read(&file)?;
            Ok(OverlayCheck {
                file: file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_string(),
                size_bytes: data.len() as u64,
                ams110_ready: supports_ams110(&data),
            })
        })
        .collect()
}

/// True for archive/file names that Ultrahand lists as overlays.
pub fn is_overlay_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".ovl")
}

/// Names (file name only) of the overlays among `(name, bytes)` pairs that Ultrahand would flag
/// "Incompatible on AMS v1.10+". Non-overlay names and files that are not NROs are ignored.
pub fn flagged_overlays<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Vec<String> {
    let mut flagged: Vec<String> = files
        .into_iter()
        .filter(|(name, _)| is_overlay_name(name))
        .filter(|(_, data)| supports_ams110(data) == Some(false))
        .map(|(name, _)| name.rsplit('/').next().unwrap_or(name).to_string())
        .collect();
    flagged.sort();
    flagged.dedup();
    flagged
}

/// Overlays under `<sd>/switch/.overlays` that Ultrahand flags as incompatible with AMS 1.10+.
pub fn flagged_in_sd(root: &Path) -> Vec<String> {
    let dir = root.join("switch").join(".overlays");
    let Ok(rows) = check_path(&dir) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter(|r| is_overlay_name(&r.file) && r.ams110_ready == Some(false))
        .map(|r| r.file)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal NRO: header at 0x10, text segment at 0x80, MOD0 block 0x40 after it.
    fn nro(marker: Option<(&[u8; 4], u32)>) -> Vec<u8> {
        let mut data = vec![0u8; 0x200];
        data[0x10..0x14].copy_from_slice(b"NRO0");
        data[0x4..0x8].copy_from_slice(&0x40u32.to_le_bytes()); // MOD0 offset inside the text segment
        data[0x20..0x24].copy_from_slice(&0x80u32.to_le_bytes()); // text segment file offset
        let at = 0x80 + 0x40;
        data[at..at + 4].copy_from_slice(b"MOD0");
        if let Some((tag, version)) = marker {
            data[at + 52..at + 56].copy_from_slice(tag);
            data[at + 56..at + 60].copy_from_slice(&version.to_le_bytes());
        }
        data
    }

    #[test]
    fn an_lny2_marker_means_ready_and_its_absence_means_flagged() {
        assert_eq!(supports_ams110(&nro(Some((b"LNY2", 1)))), Some(true));
        assert_eq!(supports_ams110(&nro(Some((b"LNY2", 3)))), Some(true));
        assert_eq!(supports_ams110(&nro(Some((b"LNY2", 0)))), Some(false));
        assert_eq!(supports_ams110(&nro(None)), Some(false));
        assert_eq!(supports_ams110(&nro(Some((b"ABCD", 1)))), Some(false));
    }

    #[test]
    fn non_nro_and_truncated_files_are_handled() {
        assert_eq!(supports_ams110(&[0u8; 0x200]), None);
        assert_eq!(supports_ams110(b"short"), None);
        let mut cut = nro(Some((b"LNY2", 1)));
        cut.truncate(0x90); // MOD0 block lies beyond the end of the file
        assert_eq!(supports_ams110(&cut), Some(false));
    }

    #[test]
    fn a_folder_is_scanned_for_overlays_and_homebrew() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-ovl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("good.ovl"), nro(Some((b"LNY2", 1)))).unwrap();
        std::fs::write(dir.join("old.ovl"), nro(None)).unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let rows = check_path(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let summary: Vec<(&str, Option<bool>)> = rows
            .iter()
            .map(|r| (r.file.as_str(), r.ams110_ready))
            .collect();
        assert_eq!(
            summary,
            vec![("good.ovl", Some(true)), ("old.ovl", Some(false))]
        );
    }

    #[test]
    fn flagged_overlays_picks_only_old_overlays() {
        let good = nro(Some((b"LNY2", 1)));
        let old = nro(None);
        let flagged = flagged_overlays([
            ("switch/.overlays/good.ovl", good.as_slice()),
            ("switch/.overlays/Old.OVL", old.as_slice()),
            ("switch/tool.nro", old.as_slice()),
            ("switch/.overlays/readme.txt", b"hello".as_slice()),
            ("switch/.overlays/junk.ovl", b"not an nro".as_slice()),
        ]);
        assert_eq!(flagged, vec!["Old.OVL".to_string()]);
    }

    #[test]
    fn a_card_with_one_old_overlay_reports_it() {
        let root = std::env::temp_dir().join(format!("switch-sd-mgr-ovlsd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("switch").join(".overlays");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("good.ovl"), nro(Some((b"LNY2", 1)))).unwrap();
        std::fs::write(dir.join("pad-macro.ovl"), nro(None)).unwrap();
        let flagged = flagged_in_sd(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(flagged, vec!["pad-macro.ovl".to_string()]);
    }
}
