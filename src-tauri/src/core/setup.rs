// ./src-tauri/src/core/setup.rs
//! The read-only report behind the app's first-run setup, and the one thing setup creates (a private keys folder).
//! Operational Notes: `status` looks at what is already true (which cards are plugged in and which one is in use,
//! where console keys were found and how many of each kind, the folders, how many sources) and says which of the
//! four setup steps are already satisfied, so the app skips them. It reads and counts only: no key value is ever
//! returned, nothing is written, and the main card (label `SWITCH SD`) is listed as read-only (`writable: false`).
//! Choices are applied through the commands that already existed (`cmd_set_paths`, `cmd_restore_default_sources`,
//! `cmd_import_sources_file`, `cmd_set_ui_settings`); the only new write is `ensure_keys_folder`, an empty owner-only
//! folder. Cards are found by label; a card's own keys are read in place and never copied.
use super::cards::Card;
use super::keyfile::{self, KeySource};
use super::userdata::{self, Mode, StarterOrigin};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The folders and files setup looks at. Built from the running app's state (desktop) or from the layout of
/// the program (command line and MCP).
#[derive(Debug, Clone)]
pub struct SetupRoots {
    pub mode: Mode,
    pub settings_path: PathBuf,
    pub workspace: PathBuf,
    pub data: PathBuf,
    /// The card folder in use (a mounted card, or a local folder for prepared files).
    pub sd: PathBuf,
    pub custom: PathBuf,
    /// The active sources list (`sources.json`).
    pub sources_file: PathBuf,
}

impl SetupRoots {
    /// From the layout of the program (what the app would use at start).
    pub fn from_layout(layout: &userdata::Layout) -> Self {
        Self {
            mode: layout.mode,
            settings_path: layout.settings_path.clone(),
            workspace: layout.workspace_root.clone(),
            data: layout.data_root.clone(),
            sd: layout.sd_root.clone(),
            custom: layout.custom_stuff_root.clone(),
            sources_file: layout.data_root.join("sources.json"),
        }
    }
}

/// What is read from the computer around the roots (a parameter, so tests use fake folders only).
#[derive(Debug, Clone, Default)]
pub struct SetupEnv {
    pub home: Option<PathBuf>,
    pub env_keys: Option<PathBuf>,
}

impl SetupEnv {
    pub fn from_environment() -> Self {
        Self {
            home: std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from),
            env_keys: std::env::var_os("SWITCH_SD_MGR_KEYS")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FolderInfo {
    pub path: PathBuf,
    pub exists: bool,
    pub writable: bool,
}

fn folder(path: &Path) -> FolderInfo {
    FolderInfo {
        path: path.to_path_buf(),
        exists: path.is_dir(),
        writable: userdata::is_writable_dir(path),
    }
}

/// One mounted card (or card partition) the person can choose to work with.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CardChoice {
    pub label: Option<String>,
    pub device: String,
    /// Where it is mounted: the value to use as the card folder.
    pub mount: PathBuf,
    pub size_bytes: u64,
    pub free_bytes: Option<u64>,
    /// main_card, test_card, rcm_loader, switch_card or other.
    pub role: String,
    pub is_main: bool,
    /// False for the main card: nothing is ever written to it.
    pub writable: bool,
    /// "reading" for the main card, "writing" for a test card, none for the rest.
    pub recommended_for: Option<&'static str>,
    /// This is the card folder in use now.
    pub selected: bool,
    /// `switch/prod.keys` is on this card.
    pub has_keys: bool,
}

/// Where a keys file was found and what it holds (counts and flags only).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KeyLocation {
    pub source: KeySource,
    pub path: PathBuf,
    pub readable: bool,
    pub master_keys: usize,
    pub complete_for_games: bool,
    pub private_permissions: Option<bool>,
    /// How many entries a `title.keys` file beside it holds (None: there is none). This app does not need it.
    pub title_keys: Option<usize>,
    /// This is the file the app reads.
    pub in_use: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KeysReport {
    pub found: bool,
    /// Every keys file that exists, the one in use first.
    pub locations: Vec<KeyLocation>,
    /// The private folder `<workspace>/keys` (made owner-only on request; nothing is copied into it).
    pub private_folder: FolderInfo,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SourcesReport {
    pub file: PathBuf,
    pub exists: bool,
    /// How many sources the active list holds (0 when there is no list yet).
    pub count: usize,
    /// How many sources the starter set holds, and where it comes from.
    pub starter_count: usize,
    pub starter_origin: Option<StarterOrigin>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FoldersReport {
    pub workspace: FolderInfo,
    pub data: FolderInfo,
    pub card: FolderInfo,
    pub custom: FolderInfo,
    /// Where backups and undo files go by default (`~/switch-sd-backups`); the commands take `--out` for another.
    pub backups: FolderInfo,
}

/// Which setup steps need nothing more from the person.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Satisfied {
    pub card: bool,
    pub keys: bool,
    pub folders: bool,
    pub sources: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SetupStatus {
    pub mode: Mode,
    pub settings_path: PathBuf,
    pub cards: Vec<CardChoice>,
    pub keys: KeysReport,
    pub folders: FoldersReport,
    pub sources: SourcesReport,
    pub satisfied: Satisfied,
    /// Plain notes about what could not be looked at (for example `cards_unavailable`).
    pub notes: Vec<String>,
}

/// Where each plugged-in card's file system is mounted (the emuMMC partition has no mount).
pub fn mounts_of(cards: &[Card]) -> Vec<PathBuf> {
    cards
        .iter()
        .filter_map(|card| {
            card.partitions
                .iter()
                .find(|p| !p.emummc_partition && !p.mounted_at.is_empty())
                .map(|p| PathBuf::from(&p.mounted_at[0]))
        })
        .collect()
}

fn card_choices(cards: &[Card], sd: &Path) -> Vec<CardChoice> {
    cards
        .iter()
        .filter_map(|card| {
            let part = card
                .partitions
                .iter()
                .find(|p| !p.emummc_partition && !p.mounted_at.is_empty())?;
            let mount = PathBuf::from(&part.mounted_at[0]);
            let is_main = card.role == "main_card";
            Some(CardChoice {
                label: part.label.clone(),
                device: part.device.clone(),
                size_bytes: card.size_bytes,
                free_bytes: part.free_bytes,
                role: card.role.to_string(),
                is_main,
                writable: !super::guard::refuses_write(is_main),
                recommended_for: match card.role {
                    "main_card" if super::guard::main_card_write_allowed() => Some("writing"),
                    "main_card" => Some("reading"),
                    "test_card" => Some("writing"),
                    _ => None,
                },
                selected: mount == sd,
                has_keys: mount.join("switch").join("prod.keys").is_file(),
                mount,
            })
        })
        .collect()
}

fn key_locations(roots: &SetupRoots, env: &SetupEnv, card_mounts: &[PathBuf]) -> Vec<KeyLocation> {
    let mut found: Vec<KeyLocation> = keyfile::candidates_from(
        &roots.workspace,
        Some(&roots.sd),
        card_mounts,
        env.home.as_deref(),
        env.env_keys.clone(),
    )
    .into_iter()
    .filter(|(path, _)| path.is_file())
    .enumerate()
    .map(|(index, (path, source))| {
        let title_keys = path
            .parent()
            .map(|dir| dir.join("title.keys"))
            .filter(|p| p.is_file())
            .and_then(|p| keyfile::count_title_keys(&p));
        let status = keyfile::status_of(path.clone(), source);
        KeyLocation {
            source,
            path,
            readable: status.readable,
            master_keys: status.master_keys,
            complete_for_games: status.complete_for_games,
            private_permissions: status.private_permissions,
            title_keys,
            in_use: index == 0,
        }
    })
    .collect();
    // Prefer a file that works over an earlier one that is damaged or empty.
    if let Some(best) = found.iter().position(|k| k.complete_for_games)
        && best != 0
    {
        found[0].in_use = false;
        found[best].in_use = true;
        let chosen = found.remove(best);
        found.insert(0, chosen);
    }
    found
}

/// Reports what is already set up. Read-only.
pub fn status(
    roots: &SetupRoots,
    env: &SetupEnv,
    cards: &[Card],
    cards_error: Option<&str>,
) -> SetupStatus {
    let choices = card_choices(cards, &roots.sd);
    let mounts: Vec<PathBuf> = choices.iter().map(|c| c.mount.clone()).collect();
    let locations = key_locations(roots, env, &mounts);
    let keys = KeysReport {
        found: !locations.is_empty(),
        locations,
        private_folder: folder(&roots.workspace.join("keys")),
    };
    let (starter_count, starter_origin) =
        match userdata::starter_sources(&roots.data, &roots.workspace) {
            Ok((list, origin)) => (list.len(), Some(origin)),
            Err(_) => (0, None),
        };
    let count = std::fs::read_to_string(&roots.sources_file)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<serde_json::Value>>(&text).ok())
        .map_or(0, |list| list.len());
    let sources = SourcesReport {
        file: roots.sources_file.clone(),
        exists: roots.sources_file.is_file(),
        count,
        starter_count,
        starter_origin,
    };
    let backups = env.home.as_ref().map_or_else(
        || PathBuf::from("switch-sd-backups"),
        |home| home.join("switch-sd-backups"),
    );
    let folders = FoldersReport {
        workspace: folder(&roots.workspace),
        data: folder(&roots.data),
        card: folder(&roots.sd),
        custom: folder(&roots.custom),
        backups: folder(&backups),
    };
    let default_card_folder = roots.workspace.join("SD");
    let satisfied = Satisfied {
        card: choices.iter().any(|c| c.selected)
            || (folders.card.exists && roots.sd != default_card_folder),
        keys: keys.locations.iter().any(|k| k.readable),
        folders: folders.workspace.writable && folders.data.writable,
        sources: sources.count > 0,
    };
    let mut notes = Vec::new();
    if let Some(error) = cards_error {
        notes.push(format!("cards_unavailable: {error}"));
    }
    SetupStatus {
        mode: roots.mode,
        settings_path: roots.settings_path.clone(),
        cards: choices,
        keys,
        folders,
        sources,
        satisfied,
        notes,
    }
}

/// What `ensure_keys_folder` did.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KeysFolder {
    pub path: PathBuf,
    /// False when the folder was already there.
    pub created: bool,
}

/// Makes the private keys folder `<workspace>/keys` (owner-only where the system has permissions) when it
/// is not there. It stays empty: no key is copied into it, and one that is there is left as it is.
pub fn ensure_keys_folder(workspace: &Path) -> Result<KeysFolder, String> {
    let path = workspace.join("keys");
    let created = !path.is_dir();
    std::fs::create_dir_all(&path).map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    #[cfg(unix)]
    if created {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("Cannot make {} private: {e}", path.display()))?;
    }
    Ok(KeysFolder { path, created })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::cards::CardPartition;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_keys() -> String {
        let mut text = String::new();
        text.push_str(&format!("master_key_00 = {}\n", "11".repeat(16)));
        text.push_str(&format!("titlekek_00 = {}\n", "22".repeat(16)));
        text.push_str(&format!("header_key = {}\n", "33".repeat(32)));
        for i in 0..4 {
            text.push_str(&format!("bis_key_{i:02} = {}\n", "44".repeat(32)));
        }
        text.push_str(&format!("sd_card_kek_source = {}\n", "55".repeat(16)));
        text.push_str(&format!("sd_card_nca_key_source = {}\n", "66".repeat(32)));
        text.push_str(&format!("sd_card_save_key_source = {}\n", "77".repeat(32)));
        text
    }

    fn card(label: &str, role: &'static str, mount: &Path) -> Card {
        Card {
            device: "/dev/fake".into(),
            size_bytes: 64_000_000_000,
            model: None,
            role,
            partitions: vec![CardPartition {
                device: "/dev/fake1".into(),
                label: Some(label.into()),
                fstype: Some("vfat".into()),
                size_bytes: 64_000_000_000,
                mounted_at: vec![mount.display().to_string()],
                emummc_partition: false,
                total_bytes: Some(64_000_000_000),
                free_bytes: Some(10_000_000_000),
            }],
            total_bytes: None,
            free_bytes: None,
        }
    }

    fn roots(ws: &Path) -> SetupRoots {
        SetupRoots {
            mode: Mode::PerUser,
            settings_path: ws.join("settings.json"),
            workspace: ws.to_path_buf(),
            data: ws.join("configs"),
            sd: ws.join("SD"),
            custom: ws.join("Custom_stuff"),
            sources_file: ws.join("configs").join("sources.json"),
        }
    }

    #[test]
    fn a_fresh_start_has_nothing_satisfied_but_the_starter_set_is_known() {
        let ws = temp("fresh");
        let home = temp("fresh-home");
        let env = SetupEnv {
            home: Some(home.clone()),
            env_keys: None,
        };
        let report = status(&roots(&ws), &env, &[], None);
        assert!(report.cards.is_empty());
        assert!(!report.keys.found);
        assert!(!report.satisfied.card && !report.satisfied.keys && !report.satisfied.sources);
        assert_eq!(report.sources.count, 0);
        assert!(report.sources.starter_count > 10);
        assert_eq!(report.sources.starter_origin, Some(StarterOrigin::BuiltIn));
        assert_eq!(report.folders.backups.path, home.join("switch-sd-backups"));
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn cards_are_listed_by_label_with_the_main_card_read_only_and_the_test_card_for_writing() {
        let _lock = crate::core::guard::lock_on_for_test();
        let ws = temp("cards");
        let main = temp("cards-main");
        let test = temp("cards-test");
        let mut r = roots(&ws);
        r.sd = test.clone();
        let cards = [
            card("SWITCH SD", "main_card", &main),
            card("SWITCHTEST", "test_card", &test),
        ];
        let report = status(&r, &SetupEnv::default(), &cards, None);
        assert_eq!(report.cards.len(), 2);
        let main_card = &report.cards[0];
        assert!(main_card.is_main && !main_card.writable);
        assert_eq!(main_card.recommended_for, Some("reading"));
        let test_card = &report.cards[1];
        assert!(!test_card.is_main && test_card.writable && test_card.selected);
        assert_eq!(test_card.recommended_for, Some("writing"));
        assert!(report.satisfied.card);
        for dir in [&ws, &main, &test] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn keys_on_a_plugged_in_card_are_found_counted_and_never_shown() {
        let ws = temp("keys");
        let card_dir = temp("keys-card");
        std::fs::create_dir_all(card_dir.join("switch")).unwrap();
        std::fs::write(card_dir.join("switch/prod.keys"), fake_keys()).unwrap();
        std::fs::write(
            card_dir.join("switch/title.keys"),
            format!("{} = {}\n", "aa".repeat(16), "bb".repeat(16)),
        )
        .unwrap();
        // The card is plugged in but is not the chosen card folder: its keys are still found.
        let cards = [card("SWITCHTEST", "test_card", &card_dir)];
        let report = status(&roots(&ws), &SetupEnv::default(), &cards, None);
        assert!(report.keys.found && report.satisfied.keys);
        let location = &report.keys.locations[0];
        assert_eq!(location.source, KeySource::SdCard);
        assert!(location.in_use && location.complete_for_games);
        assert_eq!(location.master_keys, 1);
        assert_eq!(location.title_keys, Some(1));
        assert!(report.cards[0].has_keys);
        let json = serde_json::to_string(&report).unwrap();
        // Long runs, not four characters: the report holds temp paths with the process id, and a pid such as 12222 must not look like a leaked key.
        for secret in
            ["1111", "2222", "3333", "4444", "5555", "aaaa", "bbbb"].map(|four| four.repeat(4))
        {
            assert!(!json.contains(&secret), "key material leaked: {secret}");
        }
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&card_dir);
    }

    #[test]
    fn a_working_keys_file_is_preferred_over_an_earlier_damaged_one() {
        let ws = temp("keys-order");
        std::fs::create_dir_all(ws.join("keys")).unwrap();
        std::fs::write(ws.join("keys/prod.keys"), "master_key_00 = 00\n").unwrap();
        let card_dir = temp("keys-order-card");
        std::fs::create_dir_all(card_dir.join("switch")).unwrap();
        std::fs::write(card_dir.join("switch/prod.keys"), fake_keys()).unwrap();
        let cards = [card("SWITCHTEST", "test_card", &card_dir)];
        let report = status(&roots(&ws), &SetupEnv::default(), &cards, None);
        assert_eq!(report.keys.locations.len(), 2);
        assert_eq!(report.keys.locations[0].source, KeySource::SdCard);
        assert!(report.keys.locations[0].in_use && !report.keys.locations[1].in_use);
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&card_dir);
    }

    #[test]
    fn the_sources_count_and_folders_come_from_the_files() {
        let ws = temp("sources");
        std::fs::create_dir_all(ws.join("configs")).unwrap();
        std::fs::write(
            ws.join("configs/sources.json"),
            r#"[{"id":"a"},{"id":"b"}]"#,
        )
        .unwrap();
        let report = status(&roots(&ws), &SetupEnv::default(), &[], Some("no udev"));
        assert_eq!(report.sources.count, 2);
        assert!(report.satisfied.sources && report.satisfied.folders);
        assert!(report.notes[0].starts_with("cards_unavailable"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn the_private_keys_folder_is_made_empty_owner_only_and_left_alone_when_it_exists() {
        let ws = temp("keysfolder");
        let made = ensure_keys_folder(&ws).unwrap();
        assert!(made.created && made.path.is_dir());
        assert_eq!(std::fs::read_dir(&made.path).unwrap().count(), 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&made.path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
        std::fs::write(made.path.join("prod.keys"), "x").unwrap();
        let again = ensure_keys_folder(&ws).unwrap();
        assert!(!again.created);
        assert!(made.path.join("prod.keys").is_file());
        let _ = std::fs::remove_dir_all(&ws);
    }
}
