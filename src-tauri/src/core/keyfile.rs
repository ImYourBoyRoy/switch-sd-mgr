// ./src-tauri/src/core/keyfile.rs
//! Finds the console keys file (`prod.keys`) and reports what it holds, without ever exposing a key.
//! Operational Notes: the keys are the user's own, dumped from their console. They are looked up in a
//! fixed order so no command needs a path typed in: the `SWITCH_SD_MGR_KEYS` environment variable, then
//! `<workspace>/keys/prod.keys` (a folder the repository ignores and the build server never receives), then
//! `<sd>/switch/prod.keys`, then `~/.switch/prod.keys` (the usual homebrew location). `status` returns only
//! facts (found, where, readable, private permissions, which key families are present); key values are
//! never returned, logged or serialized.
use super::nand::Keys;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Where a keys file was found.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    Environment,
    Workspace,
    SdCard,
    HomeFolder,
}

/// Facts about a keys file; no key value is ever included.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KeyStatus {
    pub found: bool,
    pub path: Option<PathBuf>,
    pub source: Option<KeySource>,
    pub readable: bool,
    /// Unix only: the file is readable by its owner alone.
    pub private_permissions: Option<bool>,
    /// Number of master keys present (`master_key_00`, `master_key_01`, ...).
    pub master_keys: usize,
    pub header_key: bool,
    pub bis_keys: bool,
    pub title_keks: usize,
    /// The three SD card key sources needed to read and write SD-stored games.
    pub sd_card_sources: bool,
    /// Everything installing, moving and reading games needs is present.
    pub complete_for_games: bool,
}

/// The places a keys file is looked for, in order.
pub fn candidates(workspace: &Path, sd_root: Option<&Path>) -> Vec<(PathBuf, KeySource)> {
    let mut out = Vec::new();
    if let Some(path) = std::env::var_os("SWITCH_SD_MGR_KEYS").filter(|p| !p.is_empty()) {
        out.push((PathBuf::from(path), KeySource::Environment));
    }
    out.push((
        workspace.join("keys").join("prod.keys"),
        KeySource::Workspace,
    ));
    if let Some(sd) = sd_root {
        out.push((sd.join("switch").join("prod.keys"), KeySource::SdCard));
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        out.push((
            PathBuf::from(home).join(".switch").join("prod.keys"),
            KeySource::HomeFolder,
        ));
    }
    out
}

/// The first existing keys file.
pub fn locate(workspace: &Path, sd_root: Option<&Path>) -> Option<(PathBuf, KeySource)> {
    candidates(workspace, sd_root)
        .into_iter()
        .find(|(path, _)| path.is_file())
}

/// Reads `text` as a keys file and counts the key families it holds.
pub fn describe(text: &str) -> (usize, bool, bool, usize, bool) {
    let keys = Keys::parse(text);
    let master = (0u8..=0x1f)
        .take_while(|i| keys.get(&format!("master_key_{i:02x}"), 16).is_ok())
        .count();
    let header = keys.get("header_key", 32).is_ok();
    let bis = (0..=3).all(|i| keys.get(&format!("bis_key_{i:02}"), 32).is_ok());
    let kek = (0u8..=0x1f)
        .filter(|i| keys.get(&format!("titlekek_{i:02x}"), 16).is_ok())
        .count();
    let sd = keys.get("sd_card_kek_source", 16).is_ok()
        && keys.get("sd_card_nca_key_source", 32).is_ok()
        && keys.get("sd_card_save_key_source", 32).is_ok();
    (master, header, bis, kek, sd)
}

/// Looks for the keys file and reports what it holds.
pub fn status(workspace: &Path, sd_root: Option<&Path>) -> KeyStatus {
    let Some((path, source)) = locate(workspace, sd_root) else {
        return KeyStatus {
            found: false,
            path: None,
            source: None,
            readable: false,
            private_permissions: None,
            master_keys: 0,
            header_key: false,
            bis_keys: false,
            title_keks: 0,
            sd_card_sources: false,
            complete_for_games: false,
        };
    };
    #[cfg(unix)]
    let private_permissions = std::fs::metadata(&path).ok().map(|m| {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o077 == 0
    });
    #[cfg(not(unix))]
    let private_permissions = None;
    let text = std::fs::read_to_string(&path).ok();
    let readable = text.is_some();
    let (master, header, bis, kek, sd) = text.as_deref().map(describe).unwrap_or_default();
    KeyStatus {
        found: true,
        path: Some(path),
        source: Some(source),
        readable,
        private_permissions,
        master_keys: master,
        header_key: header,
        bis_keys: bis,
        title_keks: kek,
        sd_card_sources: sd,
        complete_for_games: readable && master > 0 && header && bis && kek > 0 && sd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_keys() -> String {
        let mut text = String::new();
        for i in 0..3 {
            text.push_str(&format!("master_key_{i:02x} = {}\n", "11".repeat(16)));
            text.push_str(&format!("titlekek_{i:02x} = {}\n", "22".repeat(16)));
        }
        text.push_str(&format!("header_key = {}\n", "33".repeat(32)));
        for i in 0..4 {
            text.push_str(&format!("bis_key_{i:02} = {}\n", "44".repeat(32)));
        }
        text.push_str(&format!("sd_card_kek_source = {}\n", "55".repeat(16)));
        text.push_str(&format!("sd_card_nca_key_source = {}\n", "66".repeat(32)));
        text.push_str(&format!("sd_card_save_key_source = {}\n", "77".repeat(32)));
        text
    }

    #[test]
    fn a_keys_text_is_described_by_family_without_values() {
        let (master, header, bis, kek, sd) = describe(&fake_keys());
        assert_eq!((master, header, bis, kek, sd), (3, true, true, 3, true));
        // A file missing the SD sources or the header key is not complete.
        let partial = fake_keys().replace("sd_card_kek_source", "x_kek");
        assert!(!describe(&partial).4);
        assert_eq!(
            describe("garbage\n# comment\n"),
            (0, false, false, 0, false)
        );
    }

    #[test]
    fn the_workspace_keys_folder_is_found_before_the_sd_and_home_copies() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-keyfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("ws");
        let sd = root.join("sd");
        std::fs::create_dir_all(workspace.join("keys")).unwrap();
        std::fs::create_dir_all(sd.join("switch")).unwrap();
        std::fs::write(workspace.join("keys/prod.keys"), fake_keys()).unwrap();
        std::fs::write(sd.join("switch/prod.keys"), "master_key_00 = 00\n").unwrap();
        let found = locate(&workspace, Some(&sd)).unwrap();
        assert_eq!(found.1, KeySource::Workspace);
        let report = status(&workspace, Some(&sd));
        assert!(report.found && report.readable && report.complete_for_games);
        assert_eq!(report.master_keys, 3);
        // The serialized status never carries key material.
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("1111") && !json.contains("3333"));
        // Without the workspace copy the SD copy is used.
        std::fs::remove_file(workspace.join("keys/prod.keys")).unwrap();
        assert_eq!(locate(&workspace, Some(&sd)).unwrap().1, KeySource::SdCard);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Real-data check of the project's own keys folder (`keys/prod.keys`); prints counts only.
    #[test]
    #[ignore = "needs the user's keys in <repository>/keys/prod.keys"]
    fn the_projects_own_keys_file_is_complete_for_games() {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let report = status(&workspace, None);
        assert!(report.found, "no keys file found");
        println!(
            "source {:?}, private permissions {:?}, master keys {}, header key {}, BIS keys {}, title keks {}, SD sources {}, complete {}",
            report.source,
            report.private_permissions,
            report.master_keys,
            report.header_key,
            report.bis_keys,
            report.title_keks,
            report.sd_card_sources,
            report.complete_for_games
        );
        assert!(report.complete_for_games);
    }
}
