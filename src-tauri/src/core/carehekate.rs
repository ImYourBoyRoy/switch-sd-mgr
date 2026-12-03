// ./src-tauri/src/core/carehekate.rs
//! The truth about Hekate on one card, from ALL of its files (docs/DESIGN_SD_CARE.md section 33).
//! Operational Notes: Hekate is not one file. A card holds up to three Hekate payload copies (`bootloader/update.bin`, which Hekate starts itself
//! from; `atmosphere/reboot_payload.bin`, which Atmosphere restarts into, when the person put Hekate there; and `hekate_ctcaer_*.bin` in the
//! card's main folder), Nyx (`bootloader/sys/nyx.bin`, the menu program, which carries its own version) and the support files of the release
//! (`bootloader/sys/*.bso`, `res.pak`, `emummc.kipm`, `thk.bin`, `l4t/*`). Booting a newer payload over RCM makes Hekate copy ITSELF over
//! `bootloader/update.bin` and `atmosphere/reboot_payload.bin` but never touches the rest, so a card can say "6.5.5" in its payloads while the
//! menu and the support files are an older release (Hekate then prints "Old Nyx GUI found!"). So "up to date" needs every copy to agree:
//!
//! 1. every Hekate payload copy carries the newest release's version stamp (the block `ICTC` + digits at 0x118);
//! 2. Nyx carries the Nyx version the newest release ships (its stamp at 0x9C, known from the release's name), when both are known;
//! 3. when the newest release's file list is known (it is remembered the first time a plan was made), every file the release owns under
//!    `bootloader/` (the person's own `hekate_ipl.ini`, `ini/` and `res/` aside) is on the card and byte for byte the release's.
//!
//! The payload copies Hekate writes itself are NOT byte for byte the release's file (it saves its running image), so they are judged by their
//! version stamp only. Pure apart from the optional file comparison, which only reads the card.
use super::cardfacts::HekateFacts;
use super::carecontent::PackageFiles;
use super::careonline::HekateLatest;
use super::carewrite;
use super::fwverdict::Hos;
use serde::Serialize;
use std::path::Path;

/// One file of Hekate's set that is older than (or differs from) the newest release.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OldFile {
    /// Path below the card root.
    pub path: String,
    /// `start_up_copy`, `restart_copy`, `extra_copy`, `menu` (Nyx) or `support_file`.
    pub part: &'static str,
    /// The version the file carries (a payload's, or Nyx's), when it carries one.
    pub found: Option<String>,
    /// The version the newest release has for this part (the Hekate release, or the Nyx version for the menu).
    pub newest: Option<String>,
    /// `version` (its own stamp is lower), `files` (it differs from the release's file) or `missing` (the release has it, the card does not).
    pub how: &'static str,
}

/// Every copy that matters, judged against the newest release.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HekateSet {
    /// `current` (every copy that matters agrees), `behind` (at least one file is old) or `not_checked` (no newest release to compare with).
    pub state: &'static str,
    /// `files` (the release's file list was compared byte for byte) or `versions` (version stamps only).
    pub proof: &'static str,
    pub newest: Option<Hos>,
    pub newest_nyx: Option<Hos>,
    /// The Nyx version stamped in the card's `nyx.bin`.
    pub nyx: Option<Hos>,
    /// The lowest version among the card's Hekate payload copies (what the card's Hekate really is).
    pub oldest: Option<Hos>,
    /// How many Hekate payload copies carry a version stamp.
    pub copies: usize,
    /// Nyx could be compared with the release's (by version or by file).
    pub menu_checked: bool,
    pub old: Vec<OldFile>,
}

/// A file the release owns: everything under `bootloader/` except Hekate's start-up copy (judged by its stamp) and the person's own settings.
pub fn owned_by_release(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("bootloader/")
        && lower != "bootloader/update.bin"
        && lower != "bootloader/hekate_ipl.ini"
        && !lower.starts_with("bootloader/ini/")
        && !lower.starts_with("bootloader/res/")
        && !lower.starts_with("bootloader/payloads/")
}

fn part_of(role: &str) -> &'static str {
    match role {
        "start_up" => "start_up_copy",
        "restart" => "restart_copy",
        _ => "extra_copy",
    }
}

/// The lowest version among the card's Hekate payload copies.
pub fn oldest_copy(facts: &HekateFacts) -> Option<Hos> {
    facts.payloads.iter().filter_map(|p| p.version).min()
}

/// Judges every Hekate file of a card. `root` and `package` (the newest release's file list, from the care package cache) together give the
/// byte-for-byte proof; without them the version stamps decide.
pub fn evaluate(
    root: Option<&Path>,
    facts: &HekateFacts,
    latest: Option<&HekateLatest>,
    package: Option<&PackageFiles>,
) -> HekateSet {
    let newest = latest.map(|l| l.release);
    let newest_nyx = latest.and_then(|l| l.nyx);
    // With no newest release to compare with, the card's own newest copy is the yardstick (a copy lower than another is still old).
    let reference = newest.or_else(|| facts.payloads.iter().filter_map(|p| p.version).max());
    let mut old: Vec<OldFile> = Vec::new();
    for payload in &facts.payloads {
        if let (Some(found), Some(reference)) = (payload.version, reference)
            && found < reference
        {
            old.push(OldFile {
                path: payload.path.clone(),
                part: part_of(payload.role),
                found: Some(found.to_string()),
                newest: Some(reference.to_string()),
                how: "version",
            });
        }
    }
    let mut menu_checked = false;
    if let (Some(nyx), Some(newest_nyx)) = (facts.nyx_version, newest_nyx) {
        menu_checked = true;
        if nyx < newest_nyx {
            old.push(OldFile {
                path: "bootloader/sys/nyx.bin".to_string(),
                part: "menu",
                found: Some(nyx.to_string()),
                newest: Some(newest_nyx.to_string()),
                how: "version",
            });
        }
    }
    let mut proof = "versions";
    if let (Some(root), Some(package), Some(_)) = (root, package, newest) {
        proof = "files";
        for file in package.files.iter().filter(|f| owned_by_release(&f.path)) {
            let lower = file.path.to_ascii_lowercase();
            let on_card = carewrite::file_state(root, &file.path).ok().flatten();
            let is_nyx = lower == "bootloader/sys/nyx.bin";
            let how = match &on_card {
                None => "missing",
                Some(blob) if blob.sha256.eq_ignore_ascii_case(&file.sha256) => {
                    if is_nyx {
                        menu_checked = true;
                    }
                    continue;
                }
                Some(_) => "files",
            };
            if is_nyx {
                menu_checked = true;
            }
            // Nyx may already be listed by its version.
            if old.iter().any(|o| o.path.eq_ignore_ascii_case(&file.path)) {
                continue;
            }
            old.push(OldFile {
                path: file.path.clone(),
                part: if is_nyx { "menu" } else { "support_file" },
                found: if is_nyx {
                    facts.nyx_version.map(|v| v.to_string())
                } else {
                    None
                },
                newest: if is_nyx {
                    newest_nyx.map(|v| v.to_string())
                } else {
                    None
                },
                how,
            });
        }
    }
    old.sort_by(|a, b| a.path.cmp(&b.path));
    HekateSet {
        state: if newest.is_none() {
            "not_checked"
        } else if old.is_empty() {
            "current"
        } else {
            "behind"
        },
        proof,
        newest,
        newest_nyx,
        nyx: facts.nyx_version,
        oldest: oldest_copy(facts),
        copies: facts
            .payloads
            .iter()
            .filter(|p| p.version.is_some())
            .count(),
        menu_checked,
        old,
    }
}

/// One plain sentence naming the old files ("Nyx, its menu, is 1.7.0 and 1.9.5 is the newest; ..."), in the engine's voice for the findings.
pub fn describe(set: &HekateSet) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut support = 0usize;
    for file in &set.old {
        match file.part {
            "menu" => parts.push(match (&file.found, &file.newest) {
                (Some(found), Some(newest)) => format!(
                    "Nyx (its menu, {}) is {found} and {newest} is the newest",
                    file.path
                ),
                _ => format!("Nyx (its menu, {}) is not the newest", file.path),
            }),
            "start_up_copy" => parts.push(format!(
                "Hekate's own copy ({}) is {}",
                file.path,
                file.found.as_deref().unwrap_or("older")
            )),
            "restart_copy" => parts.push(format!(
                "the copy Atmosphere restarts into ({}) is {}",
                file.path,
                file.found.as_deref().unwrap_or("older")
            )),
            "extra_copy" => parts.push(format!(
                "{} is an old copy of Hekate ({})",
                file.path,
                file.found.as_deref().unwrap_or("older")
            )),
            _ => support += 1,
        }
    }
    if support > 0 {
        parts.push(format!(
            "{support} of Hekate's support files in bootloader/ {} from an older release",
            if support == 1 { "is" } else { "are" }
        ));
    }
    parts.join("; ")
}

/// The status word of the Hekate row, from the whole set: `not_on_card`, `unknown_version`, `latest_unknown`, `behind` (any file is old),
/// `ahead` (a copy is newer than the newest release and nothing is old) or `current`.
pub fn status_of(
    present: bool,
    version: Option<Hos>,
    latest: Option<Hos>,
    set: &HekateSet,
) -> &'static str {
    if !present {
        return "not_on_card";
    }
    let Some(version) = version else {
        return "unknown_version";
    };
    let Some(latest) = latest else {
        return "latest_unknown";
    };
    if !set.old.is_empty() {
        return "behind";
    }
    match version.cmp(&latest) {
        std::cmp::Ordering::Less => "behind",
        std::cmp::Ordering::Equal => "current",
        std::cmp::Ordering::Greater => "ahead",
    }
}

#[cfg(test)]
mod tests {
    use super::super::cardfacts::{self, HekateFacts, HekatePayload};
    use super::super::carecontent::ManifestFile;
    use super::*;
    use sha2::{Digest, Sha256};
    use std::path::PathBuf;

    fn payload(path: &str, role: &'static str, v: Option<Hos>) -> HekatePayload {
        HekatePayload {
            path: path.to_string(),
            size_bytes: 100,
            version: v,
            role,
        }
    }

    /// SWITCH2 as it was read on 2026-12-02: Hekate's own copies at 6.5.5, an old copy in the main folder, Nyx 1.7.0.
    fn switch2() -> HekateFacts {
        HekateFacts {
            folder: true,
            present: true,
            version: Some(Hos(6, 5, 5)),
            read_from: "payload_header",
            payload: Some("bootloader/update.bin".into()),
            payloads: vec![
                payload("bootloader/update.bin", "start_up", Some(Hos(6, 5, 5))),
                payload("hekate_ctcaer_6.3.1.bin", "extra", Some(Hos(6, 3, 1))),
                payload(
                    "atmosphere/reboot_payload.bin",
                    "restart",
                    Some(Hos(6, 5, 5)),
                ),
            ],
            update_bin: true,
            nyx_bin: true,
            nyx_version: Some(Hos(1, 7, 0)),
            stale_payloads: true,
        }
    }

    fn latest() -> HekateLatest {
        HekateLatest {
            release: Hos(6, 5, 5),
            published: None,
            nyx: Some(Hos(1, 9, 5)),
            supports_up_to: Some(Hos(23, 5, 0)),
            read_from: "release_notes",
        }
    }

    #[test]
    fn the_real_mixed_state_of_switch2_is_behind_and_names_every_old_file() {
        let set = evaluate(None, &switch2(), Some(&latest()), None);
        assert_eq!(set.state, "behind");
        assert_eq!(set.proof, "versions");
        assert_eq!(set.oldest, Some(Hos(6, 3, 1)));
        let paths: Vec<(&str, &str, &str)> = set
            .old
            .iter()
            .map(|o| (o.path.as_str(), o.part, o.how))
            .collect();
        assert_eq!(
            paths,
            vec![
                ("bootloader/sys/nyx.bin", "menu", "version"),
                ("hekate_ctcaer_6.3.1.bin", "extra_copy", "version"),
            ]
        );
        assert_eq!(set.old[0].found.as_deref(), Some("1.7.0"));
        assert_eq!(set.old[0].newest.as_deref(), Some("1.9.5"));
        assert_eq!(
            status_of(true, set.oldest, Some(Hos(6, 5, 5)), &set),
            "behind"
        );
        let text = describe(&set);
        assert!(
            text.contains(
                "Nyx (its menu, bootloader/sys/nyx.bin) is 1.7.0 and 1.9.5 is the newest"
            )
        );
        assert!(text.contains("hekate_ctcaer_6.3.1.bin is an old copy of Hekate (6.3.1)"));
    }

    #[test]
    fn every_copy_agreeing_with_the_newest_release_is_current_and_nothing_less() {
        let mut facts = switch2();
        facts.payloads.retain(|p| p.role != "extra");
        facts.nyx_version = Some(Hos(1, 9, 5));
        let set = evaluate(None, &facts, Some(&latest()), None);
        assert_eq!(set.state, "current");
        assert!(set.old.is_empty() && set.menu_checked);
        assert_eq!(
            status_of(true, set.oldest, Some(Hos(6, 5, 5)), &set),
            "current"
        );
        // One old payload copy is enough.
        facts.payloads[1].version = Some(Hos(6, 5, 4));
        let set = evaluate(None, &facts, Some(&latest()), None);
        assert_eq!(set.state, "behind");
        assert_eq!(set.old[0].part, "restart_copy");
        // Only Nyx old: the payloads say 6.5.5, the row is still behind.
        let mut facts = switch2();
        facts.payloads.retain(|p| p.role != "extra");
        let set = evaluate(None, &facts, Some(&latest()), None);
        assert_eq!(set.state, "behind");
        assert_eq!(set.oldest, Some(Hos(6, 5, 5)));
        assert_eq!(set.old.len(), 1);
    }

    #[test]
    fn what_cannot_be_compared_never_makes_a_card_old_and_never_claims_a_proof() {
        // No Nyx stamp on the card (an unreadable or unstamped file) and none known for the release.
        let mut facts = switch2();
        facts.payloads.retain(|p| p.role != "extra");
        facts.nyx_version = None;
        let set = evaluate(None, &facts, Some(&latest()), None);
        assert_eq!((set.state, set.menu_checked), ("current", false));
        // The release's Nyx is not known (the store was the only source).
        let mut unknown = latest();
        unknown.nyx = None;
        let mut facts = switch2();
        facts.payloads.retain(|p| p.role != "extra");
        let set = evaluate(None, &facts, Some(&unknown), None);
        assert_eq!((set.state, set.menu_checked), ("current", false));
        // No newest release at all: not checked, yet a copy lower than another copy is still named.
        let set = evaluate(None, &switch2(), None, None);
        assert_eq!(set.state, "not_checked");
        assert_eq!(set.old.len(), 1);
        assert_eq!(set.old[0].path, "hekate_ctcaer_6.3.1.bin");
        assert_eq!(status_of(true, set.oldest, None, &set), "latest_unknown");
        assert_eq!(
            status_of(false, None, Some(Hos(6, 5, 5)), &set),
            "not_on_card"
        );
        assert_eq!(
            status_of(true, None, Some(Hos(6, 5, 5)), &set),
            "unknown_version"
        );
    }

    #[test]
    fn a_copy_newer_than_the_release_is_ahead_not_behind() {
        let mut facts = switch2();
        facts.payloads = vec![payload(
            "bootloader/update.bin",
            "start_up",
            Some(Hos(6, 5, 6)),
        )];
        facts.nyx_version = Some(Hos(1, 9, 6));
        let set = evaluate(None, &facts, Some(&latest()), None);
        assert!(set.old.is_empty());
        assert_eq!(
            status_of(true, set.oldest, Some(Hos(6, 5, 5)), &set),
            "ahead"
        );
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "carehekate-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn file(path: &str, bytes: &[u8]) -> ManifestFile {
        ManifestFile {
            path: path.to_string(),
            sha256: hex::encode(Sha256::digest(bytes)),
            size: bytes.len() as u64,
            mode: "U".to_string(),
        }
    }

    #[test]
    fn the_release_file_list_proves_support_files_byte_for_byte_and_leaves_the_persons_own_alone() {
        let root = temp("proof");
        put(&root, "bootloader/sys/libsys_lp0.bso", b"old lp0");
        put(&root, "bootloader/sys/thk.bin", b"thk");
        put(
            &root,
            "bootloader/hekate_ipl.ini",
            b"[config]\nautoboot=1\n",
        );
        put(&root, "bootloader/res/icon_switch.bmp", b"my own icon");
        put(&root, "bootloader/update.bin", b"self-saved copy");
        let package = PackageFiles {
            files: vec![
                file("bootloader/sys/libsys_lp0.bso", b"new lp0"),
                file("bootloader/sys/thk.bin", b"thk"),
                file("bootloader/sys/libsys_minerva.bso", b"new minerva"),
                file("bootloader/hekate_ipl.ini", b"[config]\n"),
                file("bootloader/res/icon_switch.bmp", b"release icon"),
                file("bootloader/update.bin", b"release payload"),
                file("hekate_ctcaer_6.5.5.bin", b"release payload"),
            ],
            download_sizes: Vec::new(),
            identities: Default::default(),
        };
        let mut facts = switch2();
        facts.payloads.retain(|p| p.role != "extra");
        facts.nyx_version = Some(Hos(1, 9, 5));
        let set = evaluate(Some(&root), &facts, Some(&latest()), Some(&package));
        assert_eq!(set.proof, "files");
        let named: Vec<(&str, &str)> = set.old.iter().map(|o| (o.path.as_str(), o.how)).collect();
        assert_eq!(
            named,
            vec![
                ("bootloader/sys/libsys_lp0.bso", "files"),
                ("bootloader/sys/libsys_minerva.bso", "missing"),
            ],
            "the person's ini and icons, the self-saved start-up copy and the root copy are not judged by bytes"
        );
        assert_eq!(set.state, "behind");
        assert!(
            describe(&set)
                .contains("2 of Hekate's support files in bootloader/ are from an older release")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_stamps_of_a_real_nyx_header_are_read_from_0x9c() {
        let mut head = vec![0u8; 0x100];
        head[0x9c..0xa0].copy_from_slice(b"1950");
        assert_eq!(cardfacts::parse_nyx_version(&head), Some(Hos(1, 9, 5)));
        head[0x9c..0xa0].copy_from_slice(b"1700");
        assert_eq!(cardfacts::parse_nyx_version(&head), Some(Hos(1, 7, 0)));
        assert_eq!(cardfacts::parse_nyx_version(&head[..0x20]), None);
        head[0x9c..0xa0].copy_from_slice(&[0xff, 0xff, 0xff, 0]);
        assert_eq!(cardfacts::parse_nyx_version(&head), None);
    }
}
