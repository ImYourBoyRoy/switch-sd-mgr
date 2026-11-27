// ./src-tauri/src/core/contents.rs
//! Inventory, compatibility audit and reversible quarantine of `atmosphere/contents`.
//! Operational Notes: that folder mixes sysmodules (programs with `exefs.nsp` that may start at
//! boot), per-game mods (cheats, romfs, exefs patches) and unknown entries, and many tools write
//! into it when they update. The inventory only reads. Quarantine never deletes anything: it
//! renames a sysmodule's `flags/boot2.flag` to `boot2.flag.disabled` so it stops starting at
//! boot, and restore renames it back. A sysmodule built for an older firmware can crash at boot
//! after a firmware or Atmosphere update, which is what quarantine is for.
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    /// A program (`exefs.nsp`) that Atmosphere can run as a sysmodule.
    Sysmodule,
    /// Cheats, romfs or exefs replacements for one game.
    GameMod,
    /// Theme, layout or patch for a system applet such as the Home Menu. Tied to the firmware
    /// version it was built for.
    AppletMod,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContentEntry {
    pub title_id: String,
    pub kind: ContentKind,
    /// Name from the entry's own `toolbox.json`, when it has one.
    pub name: Option<String>,
    pub boot2_enabled: bool,
    pub quarantined: bool,
    pub files: usize,
    pub bytes: u64,
}

/// Names for well-known sysmodules that ship without a `toolbox.json`.
const KNOWN_NAMES: [(&str, &str); 5] = [
    ("00FF0000636C6BFF", "sys-clk"),
    ("0100000000000352", "emuiibo"),
    ("690000000000000D", "sys-con"),
    ("420000000000000B", "sys-patch"),
    ("4200000000000010", "ldn_mitm"),
];

/// Title id of the NX Themes Installer's update-detection sysmodule. It runs once at boot and
/// removes themes when the firmware version changed (and can back them up and restore them when
/// switching between emuMMC and sysMMC), which is what keeps themes from crashing the Home Menu.
pub const THEME_GUARD_TITLE_ID: &str = "00FF007468656D65";

/// True when the theme update-detection sysmodule is installed and set to start at boot.
pub fn theme_guard_active(entries: &[ContentEntry]) -> bool {
    entries.iter().any(|entry| {
        entry.title_id.eq_ignore_ascii_case(THEME_GUARD_TITLE_ID)
            && entry.kind == ContentKind::Sysmodule
            && entry.boot2_enabled
    })
}

/// System applets (Home Menu and friends) live in the 0100000000000000-0100000000001FFF range.
fn is_applet_id(title_id: &str) -> bool {
    u64::from_str_radix(title_id, 16)
        .is_ok_and(|id| (0x0100_0000_0000_0000..=0x0100_0000_0000_1FFF).contains(&id))
}

fn is_title_id(name: &str) -> bool {
    name.len() == 16 && name.chars().all(|c| c.is_ascii_hexdigit())
}

fn entry_dir(sd_root: &Path, title_id: &str) -> Result<PathBuf> {
    if !is_title_id(title_id) {
        bail!("{title_id:?} is not a 16-digit title id");
    }
    let dir = sd_root.join("atmosphere/contents").join(title_id);
    if !dir.is_dir() {
        bail!("No contents folder for {title_id}");
    }
    Ok(dir)
}

/// Reads every title folder under `atmosphere/contents`. Nothing is modified.
pub fn inventory(sd_root: &Path) -> Result<Vec<ContentEntry>> {
    let root = sd_root.join("atmosphere/contents");
    let mut entries = Vec::new();
    let Ok(read) = std::fs::read_dir(&root) else {
        return Ok(entries);
    };
    for item in read.filter_map(Result::ok) {
        let title_id = item.file_name().to_string_lossy().to_string();
        let path = item.path();
        if !is_title_id(&title_id) || !path.is_dir() {
            continue;
        }
        let has_exefs_nsp = path.join("exefs.nsp").is_file();
        let has_mod_dirs = ["cheats", "romfs", "exefs"]
            .iter()
            .any(|dir| path.join(dir).is_dir());
        let kind = if has_exefs_nsp {
            ContentKind::Sysmodule
        } else if has_mod_dirs && is_applet_id(&title_id) {
            ContentKind::AppletMod
        } else if has_mod_dirs {
            ContentKind::GameMod
        } else {
            ContentKind::Unknown
        };
        let name = std::fs::read_to_string(path.join("toolbox.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|json| json["name"].as_str().map(str::to_string))
            .or_else(|| {
                KNOWN_NAMES
                    .iter()
                    .find(|(id, _)| id.eq_ignore_ascii_case(&title_id))
                    .map(|(_, name)| (*name).to_string())
            });
        let (mut files, mut bytes) = (0usize, 0u64);
        for file in walkdir::WalkDir::new(&path)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            files += 1;
            bytes += file.metadata().map(|m| m.len()).unwrap_or(0);
        }
        entries.push(ContentEntry {
            title_id: title_id.to_uppercase(),
            kind,
            name,
            boot2_enabled: path.join("flags/boot2.flag").is_file(),
            quarantined: path.join("flags/boot2.flag.disabled").is_file()
                && !path.join("flags/boot2.flag").is_file(),
            files,
            bytes,
        });
    }
    if let Ok(read) = std::fs::read_dir(sd_root.join(QUARANTINE_FOLDER)) {
        for item in read.filter_map(Result::ok) {
            let title_id = item.file_name().to_string_lossy().to_string();
            if is_title_id(&title_id) && item.path().is_dir() {
                entries.push(ContentEntry {
                    title_id: title_id.to_uppercase(),
                    kind: ContentKind::AppletMod,
                    name: None,
                    boot2_enabled: false,
                    quarantined: true,
                    files: walkdir::WalkDir::new(item.path())
                        .into_iter()
                        .filter_map(Result::ok)
                        .filter(|e| e.file_type().is_file())
                        .count(),
                    bytes: 0,
                });
            }
        }
    }
    entries.sort_by(|a, b| a.title_id.cmp(&b.title_id));
    Ok(entries)
}

const QUARANTINE_FOLDER: &str = "atmosphere/contents_quarantine";

/// Switches an entry off without deleting anything. A sysmodule with an autostart flag has the
/// flag renamed; a system-applet mod (theme, layout) has its folder moved to
/// `atmosphere/contents_quarantine/`, which Atmosphere ignores. Returns false when there was
/// nothing to do.
pub fn quarantine(sd_root: &Path, title_id: &str) -> Result<bool> {
    let dir = entry_dir(sd_root, title_id)?;
    if dir.join("exefs.nsp").is_file() {
        let flag = dir.join("flags/boot2.flag");
        if !flag.is_file() {
            return Ok(false);
        }
        std::fs::rename(&flag, dir.join("flags/boot2.flag.disabled"))?;
        return Ok(true);
    }
    if is_applet_id(&title_id.to_uppercase()) {
        let target = sd_root
            .join(QUARANTINE_FOLDER)
            .join(title_id.to_uppercase());
        if target.exists() {
            bail!(
                "{} already exists; restore or remove it first",
                target.display()
            );
        }
        std::fs::create_dir_all(target.parent().expect("has a parent"))?;
        std::fs::rename(&dir, &target)?;
        return Ok(true);
    }
    bail!("{title_id} is neither a sysmodule nor a system-applet mod; nothing to quarantine")
}

/// Undoes `quarantine`. Returns false when the entry was not quarantined.
pub fn restore(sd_root: &Path, title_id: &str) -> Result<bool> {
    if !is_title_id(title_id) {
        bail!("{title_id:?} is not a 16-digit title id");
    }
    let moved = sd_root
        .join(QUARANTINE_FOLDER)
        .join(title_id.to_uppercase());
    let original = sd_root.join("atmosphere/contents").join(title_id);
    if moved.is_dir() {
        if original.exists() {
            bail!(
                "{} exists again; refusing to overwrite it",
                original.display()
            );
        }
        std::fs::rename(&moved, &original)?;
        return Ok(true);
    }
    let dir = entry_dir(sd_root, title_id)?;
    let disabled = dir.join("flags/boot2.flag.disabled");
    if !disabled.is_file() {
        return Ok(false);
    }
    if dir.join("flags/boot2.flag").is_file() {
        std::fs::remove_file(&disabled)?;
        return Ok(true);
    }
    std::fs::rename(&disabled, dir.join("flags/boot2.flag"))?;
    Ok(true)
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Finds the catalog source that ships a title id, using the ids learned from the packages.
pub fn owner_by_title_id<'a>(
    title_id: &str,
    owners: &'a [(String, Vec<String>)],
) -> Option<&'a String> {
    owners
        .iter()
        .find(|(_, ids)| ids.iter().any(|id| id.eq_ignore_ascii_case(title_id)))
        .map(|(source, _)| source)
}

/// Finds the catalog source a sysmodule belongs to by comparing its own name with catalog ids.
pub fn match_catalog<'a>(name: &str, catalog_ids: &'a [String]) -> Option<&'a String> {
    let wanted = normalize(name);
    if wanted.len() < 3 {
        return None;
    }
    catalog_ids
        .iter()
        .find(|id| normalize(id) == wanted)
        .or_else(|| {
            catalog_ids.iter().find(|id| {
                let candidate = normalize(id);
                candidate.len() >= 5
                    && wanted.len() >= 5
                    && (candidate.starts_with(&wanted) || wanted.starts_with(&candidate))
            })
        })
}

/// Facts gathered about a matched sysmodule; all optional because the network may be offline.
#[derive(Debug, Clone, Default)]
pub struct AuditInput {
    pub catalog_id: Option<String>,
    /// "current" or "changes" from comparing the card with the latest release.
    pub card_status: Option<String>,
    /// states_support, released_after_firmware or predates_firmware.
    pub readiness: Option<String>,
    pub months_since_release: Option<i64>,
    /// The theme update-detection sysmodule is installed and enabled on this card.
    pub theme_guard: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Recommendation {
    pub action: &'static str,
    pub reason: String,
}

/// Turns what is known about one entry into a plain recommendation.
pub fn recommend(entry: &ContentEntry, info: &AuditInput) -> Recommendation {
    let rec = |action: &'static str, reason: &str| Recommendation {
        action,
        reason: reason.to_string(),
    };
    match entry.kind {
        ContentKind::GameMod => {
            return rec(
                "per_game",
                "Cheats or mods for one game; they can only affect that game.",
            );
        }
        ContentKind::Unknown => {
            return rec(
                "review",
                "No program and no cheat/mod folders; likely a leftover.",
            );
        }
        ContentKind::AppletMod if entry.quarantined => {
            return rec(
                "quarantined",
                "Moved out of contents; restore it once it is rebuilt for this firmware.",
            );
        }
        ContentKind::AppletMod if info.theme_guard => {
            return rec(
                "guarded",
                "Home Menu theme/layout. The NxThemes update-detection sysmodule is installed and enabled, so it removes themes automatically at the first boot after a firmware change; no manual quarantine is needed. Reinstall themes built for the new firmware afterwards.",
            );
        }
        ContentKind::AppletMod => {
            return rec(
                "firmware_sensitive",
                "Home Menu or system-applet theme/layout with no update detection installed. One built for an older firmware can crash the Home Menu after an update: enable the update detection in NX Themes Installer's settings, rebuild the theme for the target firmware, or quarantine it until you do.",
            );
        }
        ContentKind::Sysmodule => {}
    }
    if entry.quarantined {
        return rec(
            "quarantined",
            "Autostart is switched off; restore it once the sysmodule is verified.",
        );
    }
    let Some(id) = &info.catalog_id else {
        return rec(
            "unmanaged",
            "Not in the catalog, so its compatibility cannot be checked. Keep a copy, and if the console shows an error at boot after the update, quarantine it.",
        );
    };
    let stale_unverified = info.readiness.as_deref() == Some("predates_firmware")
        && info.months_since_release.is_some_and(|months| months > 12);
    if stale_unverified && entry.boot2_enabled {
        let months = info.months_since_release.unwrap_or(0);
        return Recommendation {
            action: "disable_until_verified",
            reason: format!(
                "Its latest release is {months} months old and nothing states support for the target firmware, so updating it will not help and it may crash at boot. Quarantine it for the first boot and restore after checking."
            ),
        };
    }
    if info.card_status.as_deref() == Some("changes") {
        return Recommendation {
            action: "update",
            reason: format!("A different build of {id} is available; update it with the rest."),
        };
    }
    if !entry.boot2_enabled {
        return rec(
            "verify",
            "Starts only on demand, so it cannot stop the console booting; check it works when you use it.",
        );
    }
    match info.readiness.as_deref() {
        Some("states_support" | "released_after_firmware") => rec(
            "ok",
            "Current, and its latest release is for this firmware or newer.",
        ),
        _ => rec(
            "verify",
            "Nothing states support for the target firmware; verify on the console after the update.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn card(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-contents-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        for (path, data) in [
            ("atmosphere/contents/420000000000000B/exefs.nsp", "x"),
            ("atmosphere/contents/420000000000000B/flags/boot2.flag", ""),
            (
                "atmosphere/contents/420000000000000B/toolbox.json",
                r#"{"name":"sys-patch","tid":"420000000000000b"}"#,
            ),
            ("atmosphere/contents/00FF0000636C6BFF/exefs.nsp", "x"),
            ("atmosphere/contents/00FF0000636C6BFF/flags/boot2.flag", ""),
            ("atmosphere/contents/420000000000012B/exefs.nsp", "x"),
            (
                "atmosphere/contents/0100ABCD00000000/cheats/ABCD.txt",
                "[cheat]",
            ),
            ("atmosphere/contents/0100000000001000/readme.txt", "?"),
            (
                "atmosphere/contents/0100000000001007/romfs/lyt/x.szs",
                "theme",
            ),
            ("atmosphere/contents/not-a-title/file", "x"),
        ] {
            let full = root.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, data).unwrap();
        }
        root
    }

    #[test]
    fn inventory_classifies_sysmodules_game_mods_applet_mods_and_unknowns() {
        let sd = card("inventory");
        let entries = inventory(&sd).unwrap();
        let _ = fs::remove_dir_all(&sd);
        let by_id = |id: &str| entries.iter().find(|e| e.title_id == id).unwrap();
        assert_eq!(entries.len(), 6, "a non-title folder is ignored");
        assert_eq!(by_id("420000000000000B").kind, ContentKind::Sysmodule);
        assert_eq!(by_id("420000000000000B").name.as_deref(), Some("sys-patch"));
        assert!(by_id("420000000000000B").boot2_enabled);
        assert_eq!(by_id("420000000000012B").name, None);
        assert!(!by_id("420000000000012B").boot2_enabled);
        assert_eq!(by_id("00FF0000636C6BFF").name.as_deref(), Some("sys-clk"));
        assert_eq!(by_id("0100ABCD00000000").kind, ContentKind::GameMod);
        assert_eq!(by_id("0100000000001000").kind, ContentKind::Unknown);
        assert_eq!(by_id("0100000000001007").kind, ContentKind::AppletMod);
    }

    #[test]
    fn quarantine_is_reversible_and_never_deletes_anything() {
        let sd = card("quarantine");
        assert!(quarantine(&sd, "420000000000000B").unwrap());
        let dir = sd.join("atmosphere/contents/420000000000000B");
        assert!(dir.join("exefs.nsp").is_file());
        assert!(!dir.join("flags/boot2.flag").exists());
        assert!(dir.join("flags/boot2.flag.disabled").is_file());
        assert!(
            inventory(&sd)
                .unwrap()
                .iter()
                .any(|e| e.title_id == "420000000000000B" && e.quarantined)
        );
        assert!(
            !quarantine(&sd, "420000000000000B").unwrap(),
            "second call is a no-op"
        );
        assert!(restore(&sd, "420000000000000B").unwrap());
        assert!(dir.join("flags/boot2.flag").is_file());
        assert!(!restore(&sd, "420000000000000B").unwrap());
        assert!(
            quarantine(&sd, "0100ABCD00000000").is_err(),
            "game mods are not switched off this way"
        );
        assert!(quarantine(&sd, "../etc").is_err());
        assert!(
            !quarantine(&sd, "420000000000012B").unwrap(),
            "on-demand modules have no autostart flag"
        );

        // A Home Menu theme is moved out of contents and moved back, never deleted.
        assert!(quarantine(&sd, "0100000000001007").unwrap());
        assert!(!sd.join("atmosphere/contents/0100000000001007").exists());
        assert!(
            sd.join("atmosphere/contents_quarantine/0100000000001007/romfs/lyt/x.szs")
                .is_file()
        );
        assert!(
            inventory(&sd)
                .unwrap()
                .iter()
                .any(|e| e.title_id == "0100000000001007" && e.quarantined)
        );
        assert!(restore(&sd, "0100000000001007").unwrap());
        assert!(
            sd.join("atmosphere/contents/0100000000001007/romfs/lyt/x.szs")
                .is_file()
        );
        let _ = fs::remove_dir_all(&sd);
    }

    #[test]
    fn catalog_matching_uses_the_sysmodules_own_name() {
        let ids: Vec<String> = [
            "sys_patch",
            "sys_clk",
            "ldn_mitm",
            "sys_ftpd",
            "mission_control",
            "nx_ovlloader",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            match_catalog("sys-patch", &ids).map(String::as_str),
            Some("sys_patch")
        );
        assert_eq!(
            match_catalog("sys-clk", &ids).map(String::as_str),
            Some("sys_clk")
        );
        assert_eq!(
            match_catalog("MissionControl", &ids).map(String::as_str),
            Some("mission_control")
        );
        assert_eq!(
            match_catalog("sys-ftpd-light", &ids).map(String::as_str),
            Some("sys_ftpd")
        );
        assert_eq!(
            match_catalog("nx-ovlloader", &ids).map(String::as_str),
            Some("nx_ovlloader")
        );
        assert_eq!(match_catalog("mystery", &ids), None);
        assert_eq!(match_catalog("ab", &ids), None);
    }

    #[test]
    fn the_theme_guard_is_recognised_only_when_installed_and_enabled() {
        let guard = |boot2: bool| ContentEntry {
            title_id: THEME_GUARD_TITLE_ID.to_string(),
            kind: ContentKind::Sysmodule,
            name: Some("NxThemes update detection".into()),
            boot2_enabled: boot2,
            quarantined: false,
            files: 3,
            bytes: 1,
        };
        assert!(theme_guard_active(&[guard(true)]));
        assert!(!theme_guard_active(&[guard(false)]));
        assert!(!theme_guard_active(&[]));
    }

    #[test]
    fn owners_are_found_from_the_title_ids_a_package_ships() {
        let owners = vec![
            (
                "breeze_beta".to_string(),
                vec!["420000000000012B".to_string()],
            ),
            (
                "sys_ftpd".to_string(),
                vec![
                    "420000000000000E".to_string(),
                    "420000000000000D".to_string(),
                ],
            ),
        ];
        assert_eq!(
            owner_by_title_id("420000000000012b", &owners).map(String::as_str),
            Some("breeze_beta")
        );
        assert_eq!(
            owner_by_title_id("420000000000000D", &owners).map(String::as_str),
            Some("sys_ftpd")
        );
        assert_eq!(owner_by_title_id("0100000000000001", &owners), None);
    }

    #[test]
    fn recommendations_follow_what_is_known() {
        let entry = |kind: ContentKind, quarantined: bool| ContentEntry {
            title_id: "420000000000000B".into(),
            kind,
            name: Some("x".into()),
            boot2_enabled: !quarantined,
            quarantined,
            files: 1,
            bytes: 1,
        };
        let sys = entry(ContentKind::Sysmodule, false);
        let info = |status: &str, readiness: &str, months: i64| AuditInput {
            catalog_id: Some("sys_clk".into()),
            card_status: Some(status.into()),
            readiness: Some(readiness.into()),
            months_since_release: Some(months),
            theme_guard: false,
        };
        assert_eq!(
            recommend(&sys, &info("changes", "predates_firmware", 30)).action,
            "disable_until_verified",
            "updating cannot help a stale tool"
        );
        assert_eq!(
            recommend(&sys, &info("changes", "predates_firmware", 3)).action,
            "update"
        );
        assert_eq!(
            recommend(&sys, &info("current", "states_support", 1)).action,
            "ok"
        );
        assert_eq!(
            recommend(&sys, &info("current", "released_after_firmware", 0)).action,
            "ok"
        );
        assert_eq!(
            recommend(&sys, &info("current", "predates_firmware", 25)).action,
            "disable_until_verified"
        );
        assert_eq!(
            recommend(&sys, &info("current", "predates_firmware", 2)).action,
            "verify"
        );
        assert_eq!(recommend(&sys, &AuditInput::default()).action, "unmanaged");
        assert_eq!(
            recommend(&entry(ContentKind::Sysmodule, true), &AuditInput::default()).action,
            "quarantined"
        );
        assert_eq!(
            recommend(&entry(ContentKind::GameMod, false), &AuditInput::default()).action,
            "per_game"
        );
        assert_eq!(
            recommend(
                &entry(ContentKind::AppletMod, false),
                &AuditInput::default()
            )
            .action,
            "firmware_sensitive"
        );
        let guarded = AuditInput {
            theme_guard: true,
            ..AuditInput::default()
        };
        assert_eq!(
            recommend(&entry(ContentKind::AppletMod, false), &guarded).action,
            "guarded"
        );
        assert_eq!(
            recommend(&entry(ContentKind::Unknown, false), &AuditInput::default()).action,
            "review"
        );
        let mut on_demand = entry(ContentKind::Sysmodule, false);
        on_demand.boot2_enabled = false;
        assert_eq!(
            recommend(&on_demand, &info("current", "predates_firmware", 30)).action,
            "verify",
            "no autostart, no boot risk"
        );
    }
}
