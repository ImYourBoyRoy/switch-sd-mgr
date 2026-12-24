// ./src-tauri/src/core/caretidy.rs
//! Card tidy-ups for the care plan (`PlanOptions::tidy`): the old signature patches that sys-patch makes unnecessary, and the empty folders the console leaves
//! under an emuMMC's `Contents/registered`. Read-only: this module decides WHAT goes; the build (`carestage`) turns each file into an `Op::Remove` and each folder
//! into an `Op::RemoveDir`, and the one writer (`carewrite`) saves every file first, checks the folders are still empty, removes them and writes the undo file.
//! Operational Notes: both tidy-ups are `StageRemoval`s (`tidy: true`) with the item ids `static_patches` and `empty_folders`, so the plan, the review, the apply,
//! the verify and the undo are the ones a removal already has.
//! * `static_patches`: only what `cardfacts::read_sigpatches` calls a static signature patch (the known folders of `cardfacts::SIGNATURE_PATCH_FOLDERS` that hold
//!   something, and `bootloader/patches.ini`), and only while sys-patch is installed (without it the card would have no signature patches at all). Every file in
//!   such a folder is removed (saved first), each folder left empty is removed deepest first, and the parent (`atmosphere/exefs_patches`, `atmosphere/kip_patches`)
//!   goes only if it ends up empty. The person's own patches in the same parents (Bluetooth, HID, audio volume, SaltyNX, game mods) are never listed, touched or reported.
//! * `empty_folders`: the empty hash folders directly below `Contents/registered` of the memory card's OWN Nintendo folder, the one the emuMMC's `nintendo_path`
//!   names, with `cardhealth::empty_registered_folders` as the one definition of "empty". Only for a card whose games are an emuMMC's (`core::cardgames`: the app
//!   changes games only where it can reach the console's registry); a card whose games live in the console's own storage is refused in three parts.
use super::cardfacts::{self, SIGNATURE_PATCH_FILE, SIGNATURE_PATCH_FOLDERS};
use super::cardgames::{self, GamesFacts, Home};
use super::cardhealth;
use super::careremove::{
    self, KeptEntry, MAX_FILES, RemoveFile, RemoveFolder, RemoveRefusal, StageRemoval,
};
use super::carewrite;
use super::sdstorage;
use std::path::Path;

/// The plan item id of the old signature patches tidy-up.
pub const STATIC_PATCHES: &str = "static_patches";
/// The plan item id of the memory card's empty folders tidy-up.
pub const EMPTY_FOLDERS: &str = "empty_folders";
/// Their plain names.
pub const STATIC_PATCHES_NAME: &str = "Old signature patch folders";
pub const EMPTY_FOLDERS_NAME: &str = "Empty folders left by removed games";
/// The most things listed as staying.
const MAX_KEPT: usize = 200;
const SAFE: &str = "Nothing was changed, and the card is exactly as it was.";

/// Is this plan item id a card tidy-up (and not an app)?
pub fn is_tidy_id(id: &str) -> bool {
    id == STATIC_PATCHES || id == EMPTY_FOLDERS
}

/// The tidy-ups asked for (`PlanOptions::tidy`: one entry may hold several values, comma separated), each once, in the order `static_patches`,
/// `empty_folders`. An unknown value is the error, so the plan is refused in three parts.
pub fn parse(values: &[String]) -> Result<Vec<&'static str>, String> {
    let mut wanted: Vec<&'static str> = Vec::new();
    for raw in values {
        for part in raw.split(',') {
            let value = part.trim();
            if value.is_empty() {
                continue;
            }
            let id = match value.to_ascii_lowercase().as_str() {
                STATIC_PATCHES => STATIC_PATCHES,
                EMPTY_FOLDERS => EMPTY_FOLDERS,
                _ => return Err(value.to_string()),
            };
            if !wanted.contains(&id) {
                wanted.push(id);
            }
        }
    }
    wanted.sort_by_key(|id| usize::from(*id == EMPTY_FOLDERS));
    Ok(wanted)
}

fn rel_of(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

/// What is below one signature folder: the files (with checksums) and every folder.
struct Below {
    files: Vec<RemoveFile>,
    dirs: Vec<String>,
}

fn look_below(root: &Path, folder: &str, card: &str) -> Result<Below, RemoveRefusal> {
    let odd = |what: String| {
        careremove::refused(
            "tidy_odd_entry",
            what,
            SAFE,
            "Look at that folder by hand; nothing is removed until it holds only plain files.",
        )
    };
    let mut below = Below {
        files: Vec::new(),
        dirs: Vec::new(),
    };
    for entry in walkdir::WalkDir::new(root.join(folder))
        .follow_links(false)
        .min_depth(1)
        .sort_by_file_name()
    {
        let entry =
            entry.map_err(|e| odd(format!("A folder of {card} could not be read ({e}).")))?;
        let Some(rel) = rel_of(root, entry.path()) else {
            continue;
        };
        let kind = entry.file_type();
        if kind.is_dir() {
            below.dirs.push(rel);
        } else if kind.is_file() {
            let blob = carewrite::sha256_file(entry.path())
                .map_err(|e| odd(format!("{rel} could not be read ({e}).")))?;
            below.files.push(RemoveFile {
                path: rel,
                sha256: blob.sha256,
                size: blob.size,
                proof: "signature".to_string(),
            });
        } else {
            return Err(odd(format!(
                "{rel} on {card} is a link or another kind of entry, which this app does not remove."
            )));
        }
    }
    Ok(below)
}

/// Everything below (and including) `path` among `paths`, for a folder's `holds`.
fn under(paths: &[String], path: &str) -> Vec<String> {
    let prefix = format!("{path}/");
    paths
        .iter()
        .filter(|p| p.starts_with(&prefix))
        .cloned()
        .collect()
}

/// The old signature patches: every file of each known signature folder (and `bootloader/patches.ini`), the folders left empty (deepest first), and the
/// parent folder only when nothing else is left in it. Refused in three parts when sys-patch is not installed, or when there is nothing to remove.
pub fn plan_static_patches(root: &Path, card: &str) -> Result<StageRemoval, RemoveRefusal> {
    let sig = cardfacts::read_sigpatches(root);
    if !sig.static_patches {
        return Err(careremove::refused(
            "tidy_nothing",
            format!("{card} has no old signature patch folders, so there is nothing to remove."),
            SAFE,
            "Nothing to do.",
        ));
    }
    if !sig.sys_patch {
        return Err(careremove::refused(
            "tidy_no_sys_patch",
            format!(
                "{card} does not have sys-patch, so its signature patches ({}) are the only ones it has: removing them would leave it with none.",
                sig.describe()
            ),
            "Nothing was changed, and the patches are kept.",
            "Install sys-patch first (from the Homebrew list), then tidy the old patches.",
        ));
    }
    let mut files: Vec<RemoveFile> = Vec::new();
    let mut folders: Vec<String> = Vec::new();
    let mut signature_dirs: Vec<String> = Vec::new();
    for path in &sig.paths {
        if path == SIGNATURE_PATCH_FILE {
            let blob = carewrite::sha256_file(&root.join(path)).map_err(|e| {
                careremove::refused(
                    "tidy_odd_entry",
                    format!("{path} could not be read ({e})."),
                    SAFE,
                    "Look at the card, then plan again.",
                )
            })?;
            files.push(RemoveFile {
                path: path.clone(),
                sha256: blob.sha256,
                size: blob.size,
                proof: "signature".to_string(),
            });
            continue;
        }
        let below = look_below(root, path, card)?;
        files.extend(below.files);
        folders.extend(below.dirs);
        signature_dirs.push(path.clone());
    }
    if files.len() > MAX_FILES {
        return Err(careremove::refused(
            "tidy_too_big",
            format!(
                "The old signature patches on {card} are {} files, more than this app removes in one go ({MAX_FILES}).",
                files.len()
            ),
            SAFE,
            "Remove them by hand, or leave them: they do no harm next to sys-patch.",
        ));
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    folders.sort();
    folders.dedup();
    // Everything that goes, for the `holds` of each folder.
    let mut going: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
    going.extend(folders.iter().cloned());
    going.extend(signature_dirs.iter().cloned());
    // Folders deepest first: sub-folders, then the signature folder itself.
    let mut order: Vec<String> = folders.clone();
    order.extend(signature_dirs.iter().cloned());
    order.sort_by_key(|p| std::cmp::Reverse(p.matches('/').count()));
    let mut dirs: Vec<RemoveFolder> = order
        .iter()
        .map(|path| RemoveFolder {
            path: path.clone(),
            holds: under(&going, path),
        })
        .collect();
    // A parent goes only if it ends up empty; what stays in it is listed, and verified after the apply.
    let mut kept: Vec<KeptEntry> = Vec::new();
    for (parent, _) in SIGNATURE_PATCH_FOLDERS {
        if !signature_dirs
            .iter()
            .any(|d| d.starts_with(&format!("{parent}/")))
        {
            continue;
        }
        let mut remaining = 0usize;
        if let Ok(entries) = std::fs::read_dir(root.join(parent)) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let rel = format!("{parent}/{name}");
                if signature_dirs.contains(&rel) {
                    continue;
                }
                remaining += 1;
                if kept.len() < MAX_KEPT {
                    kept.push(if entry.path().is_dir() {
                        KeptEntry {
                            path: format!("{rel}/"),
                            sha256: None,
                        }
                    } else {
                        KeptEntry {
                            sha256: carewrite::sha256_file(&entry.path()).ok().map(|b| b.sha256),
                            path: rel,
                        }
                    });
                }
            }
        }
        if remaining == 0 {
            dirs.push(RemoveFolder {
                path: parent.to_string(),
                holds: under(&going, parent),
            });
        }
    }
    kept.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(StageRemoval {
        id: STATIC_PATCHES.to_string(),
        name: STATIC_PATCHES_NAME.to_string(),
        version: None,
        files,
        kept,
        in_record: false,
        dirs,
        tidy: true,
    })
}

/// The refusal for a card whose games this app cannot change: the empty folders are the console's own, in three parts.
fn not_ours(games: &GamesFacts, card: &str) -> RemoveRefusal {
    match games.home {
        Home::Sysnand => careremove::refused(
            "tidy_console_storage",
            format!(
                "The empty folders on {card} belong to the console's own storage, and this app does not change games it cannot reach."
            ),
            "Nothing was changed, and your games are exactly as they were.",
            "The console tidies its own storage. Use its Manage Software to remove games.",
        ),
        _ => {
            let why = cardgames::why_not(games);
            careremove::refused(
                "tidy_games_unknown",
                why.as_ref().map_or_else(
                    || format!("This app cannot tell whose empty folders these are on {card}."),
                    |w| w.what_happened.clone(),
                ),
                "Nothing was changed, and your games are exactly as they were.",
                "Check the emuMMC with Hekate on the console, then look again.",
            )
        }
    }
}

/// The empty hash folders of the card's own emuMMC Nintendo folder, as paths below the card root, sorted. Refused in three parts for a card whose games
/// this app cannot change, or whose Nintendo folder is not inside the emuMMC's own folder. Empty list: nothing to tidy.
pub fn card_empty_folders(
    root: &Path,
    games: &GamesFacts,
    card: &str,
) -> Result<Vec<String>, RemoveRefusal> {
    if !(games.home == Home::Emummc && games.can_change) {
        return Err(not_ours(games, card));
    }
    let nintendo = sdstorage::nintendo_dir(root).map_err(|_| {
        careremove::refused(
            "tidy_nothing",
            format!(
                "{card} has no emuMMC Nintendo folder, so there are no empty folders to remove."
            ),
            SAFE,
            "Nothing to do.",
        )
    })?;
    let Some(rel) = rel_of(root, &nintendo) else {
        return Err(not_ours(games, card));
    };
    let mut names = cardhealth::empty_registered_folders(&nintendo).unwrap_or_default();
    names.sort();
    let paths: Vec<String> = names
        .iter()
        .map(|name| format!("{rel}/Contents/registered/{name}"))
        .collect();
    let allowed: Vec<String> = paths
        .iter()
        .filter(|p| carewrite::dir_removal_allowed(p).is_ok())
        .cloned()
        .collect();
    if allowed.is_empty() && !paths.is_empty() {
        return Err(careremove::refused(
            "tidy_unsupported_layout",
            format!(
                "The memory card's Nintendo folder on {card} ({rel}) is not laid out the way this app removes empty folders from."
            ),
            SAFE,
            "Leave them: the console leaves some empty folders behind itself, and they do no harm.",
        ));
    }
    Ok(allowed)
}

/// The empty folders left by removed games on the memory card of an emuMMC-paired card, each one a folder the writer removes after checking it is still empty.
pub fn plan_empty_folders(
    root: &Path,
    games: &GamesFacts,
    card: &str,
) -> Result<StageRemoval, RemoveRefusal> {
    let paths = card_empty_folders(root, games, card)?;
    if paths.is_empty() {
        return Err(careremove::refused(
            "tidy_nothing",
            format!(
                "{card} has no empty folders left by removed games, so there is nothing to remove."
            ),
            SAFE,
            "Nothing to do.",
        ));
    }
    Ok(StageRemoval {
        id: EMPTY_FOLDERS.to_string(),
        name: EMPTY_FOLDERS_NAME.to_string(),
        version: None,
        files: Vec::new(),
        kept: Vec::new(),
        in_record: false,
        dirs: paths
            .into_iter()
            .map(|path| RemoveFolder {
                path,
                holds: Vec::new(),
            })
            .collect(),
        tidy: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-caretidy-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn sys_patch(root: &Path) {
        std::fs::create_dir_all(root.join("atmosphere/contents/420000000000000B")).unwrap();
    }

    #[test]
    fn the_tidy_values_are_parsed_once_in_a_fixed_order_and_an_unknown_one_is_the_error() {
        let both = parse(&[
            "empty_folders, static_patches".to_string(),
            "Static_Patches".to_string(),
        ])
        .unwrap();
        assert_eq!(both, vec![STATIC_PATCHES, EMPTY_FOLDERS]);
        assert_eq!(parse(&[]).unwrap(), Vec::<&str>::new());
        assert_eq!(
            parse(&["everything".to_string()]).unwrap_err(),
            "everything"
        );
    }

    #[test]
    fn only_the_signature_folders_go_the_persons_own_patches_and_their_folder_stay() {
        let root = temp("sig");
        sys_patch(&root);
        write(&root, "atmosphere/exefs_patches/es_patches/x.ips", b"x");
        write(&root, "atmosphere/exefs_patches/nfim_ctest/y.ips", b"y");
        write(
            &root,
            "atmosphere/exefs_patches/nfim_ctest/deeper/z.ips",
            b"z",
        );
        write(
            &root,
            "atmosphere/exefs_patches/bluetooth_patches/keep.ips",
            b"keep",
        );
        write(&root, "atmosphere/kip_patches/fs_patches/z.ips", b"z");
        write(&root, "bootloader/patches.ini", b"[patches]");
        let removal = plan_static_patches(&root, "SWITCHTEST").unwrap();
        let files: Vec<&str> = removal.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            files,
            vec![
                "atmosphere/exefs_patches/es_patches/x.ips",
                "atmosphere/exefs_patches/nfim_ctest/deeper/z.ips",
                "atmosphere/exefs_patches/nfim_ctest/y.ips",
                "atmosphere/kip_patches/fs_patches/z.ips",
                "bootloader/patches.ini",
            ]
        );
        let dirs: Vec<&str> = removal.dirs.iter().map(|d| d.path.as_str()).collect();
        // Deepest first; exefs_patches stays (the person's bluetooth_patches is in it); kip_patches ends up empty and goes.
        assert_eq!(dirs[0], "atmosphere/exefs_patches/nfim_ctest/deeper");
        assert!(dirs.contains(&"atmosphere/exefs_patches/es_patches"));
        assert!(dirs.contains(&"atmosphere/exefs_patches/nfim_ctest"));
        assert!(dirs.contains(&"atmosphere/kip_patches/fs_patches"));
        assert_eq!(*dirs.last().unwrap(), "atmosphere/kip_patches");
        assert!(!dirs.contains(&"atmosphere/exefs_patches"));
        assert!(!dirs.iter().any(|d| d.contains("bluetooth")));
        let kept: Vec<&str> = removal.kept.iter().map(|k| k.path.as_str()).collect();
        assert_eq!(kept, vec!["atmosphere/exefs_patches/bluetooth_patches/"]);
        // Every folder is allowed by the writer, and the deeper one holds what is below it.
        assert!(
            removal
                .dirs
                .iter()
                .all(|d| carewrite::dir_removal_allowed(&d.path).is_ok())
        );
        assert_eq!(
            removal.dirs[0].holds,
            vec!["atmosphere/exefs_patches/nfim_ctest/deeper/z.ips".to_string()]
        );
        assert!(removal.tidy && !removal.in_record);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_parent_folder_goes_when_nothing_else_is_left_in_it() {
        let root = temp("parent");
        sys_patch(&root);
        write(&root, "atmosphere/exefs_patches/es_patches/x.ips", b"x");
        let removal = plan_static_patches(&root, "SWITCHTEST").unwrap();
        let dirs: Vec<&str> = removal.dirs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(
            dirs,
            vec![
                "atmosphere/exefs_patches/es_patches",
                "atmosphere/exefs_patches"
            ]
        );
        assert_eq!(removal.dirs[1].holds.len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn without_sys_patch_the_signature_patches_are_kept_in_three_parts_and_nothing_to_tidy_says_so()
    {
        let root = temp("nosys");
        write(&root, "atmosphere/exefs_patches/es_patches/x.ips", b"x");
        let why = plan_static_patches(&root, "SWITCHTEST").unwrap_err();
        assert_eq!(why.code, "tidy_no_sys_patch");
        assert!(why.what.contains("leave it with none"));
        assert!(why.safe.contains("kept"));
        assert!(why.todo.contains("Install sys-patch"));
        let only_own = temp("own");
        sys_patch(&only_own);
        write(
            &only_own,
            "atmosphere/exefs_patches/hid_patches/a.ips",
            b"a",
        );
        assert_eq!(
            plan_static_patches(&only_own, "SWITCHTEST")
                .unwrap_err()
                .code,
            "tidy_nothing"
        );
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(only_own);
    }

    fn emummc_card(name: &str) -> PathBuf {
        let root = temp(name);
        crate::core::nandstore::tests::real_card_layout(&root);
        root
    }

    #[test]
    fn the_empty_hash_folders_of_the_emummc_are_listed_and_a_folder_with_a_file_is_not() {
        let root = emummc_card("emummc");
        let registered = "emuMMC/SD00/Nintendo/Contents/registered";
        std::fs::create_dir_all(root.join(format!("{registered}/0000001A"))).unwrap();
        std::fs::create_dir_all(root.join(format!("{registered}/0000001B"))).unwrap();
        write(&root, &format!("{registered}/0000001C/a.nca"), b"game");
        // Content in the console's own root Nintendo folder is not this emuMMC's and is never listed.
        std::fs::create_dir_all(root.join("Nintendo/Contents/registered/000000FF")).unwrap();
        let games = cardgames::assess(&root, false);
        assert!(games.can_change);
        let removal = plan_empty_folders(&root, &games, "SWITCHTEST").unwrap();
        let dirs: Vec<&str> = removal.dirs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(
            dirs,
            vec![
                "emuMMC/SD00/Nintendo/Contents/registered/0000001A",
                "emuMMC/SD00/Nintendo/Contents/registered/0000001B"
            ]
        );
        assert!(removal.files.is_empty() && removal.dirs.iter().all(|d| d.holds.is_empty()));
        // The count is the same definition Card health uses.
        assert_eq!(
            cardhealth::empty_registered_folders(&root.join("emuMMC/SD00/Nintendo"))
                .unwrap()
                .len(),
            2
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_whose_games_live_in_the_console_storage_is_refused_and_so_is_one_with_no_games_place()
    {
        let root = temp("sysnand");
        write(
            &root,
            "Nintendo/Contents/registered/00000001/aa.nca",
            b"game",
        );
        std::fs::create_dir_all(root.join("Nintendo/Contents/registered/00000002")).unwrap();
        let games = cardgames::assess(&root, false);
        let why = plan_empty_folders(&root, &games, "SWITCH2").unwrap_err();
        assert_eq!(why.code, "tidy_console_storage");
        assert!(why.what.contains("console's own storage"));
        assert!(why.what.contains("does not change games it cannot reach"));
        let blank = temp("blank");
        let why = plan_empty_folders(&blank, &cardgames::assess(&blank, false), "X").unwrap_err();
        assert_eq!(why.code, "tidy_games_unknown");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(blank);
    }

    #[test]
    fn an_emummc_card_with_no_empty_folder_has_nothing_to_tidy() {
        let root = emummc_card("none");
        std::fs::create_dir_all(root.join("emuMMC/SD00/Nintendo/Contents/registered")).unwrap();
        let games = cardgames::assess(&root, false);
        assert_eq!(
            plan_empty_folders(&root, &games, "X").unwrap_err().code,
            "tidy_nothing"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
