// ./src-tauri/src/core/keyfile.rs
//! Finds the console keys file (`prod.keys`) and reports what it holds, without ever exposing a key.
//! Operational Notes: the keys are the user's own, dumped from their console. They are looked up in a
//! fixed order so no command needs a path typed in: the `SWITCH_SD_MGR_KEYS` environment variable, then
//! `<workspace>/keys/prod.keys` (a folder the repository ignores and the build server never receives), then
//! `<sd>/switch/prod.keys` (the chosen card, then every plugged-in card, read in place), then
//! `~/.switch/prod.keys` (the usual homebrew location). `status` returns only facts (found, where, readable, private permissions, which key families are present); key values are
//! never returned, logged or serialized.
//!
//! One card, one set of keys (`resolve_for_card`): a card that carries its own `switch/prod.keys` is read with THOSE keys (they are its console's);
//! only a card without one falls back to the app's keys folder, and the answer always says which it was (`KeySource`), so one console's keys are
//! never applied to another card silently. `console_fingerprint` is a code (64 bits, four groups of four hex digits) made from a hash of device-unique key material, so a person can
//! tell two consoles apart without a key ever being shown.
use super::nand::Keys;
use serde::Serialize;
use sha2::{Digest, Sha256};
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

impl KeySource {
    /// The word the card facts carry: `card_file` (the card's own `switch/prod.keys`), `workspace` (the app's keys folder), `environment` or
    /// `home_folder`.
    pub fn card_word(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Workspace => "workspace",
            Self::SdCard => "card_file",
            Self::HomeFolder => "home_folder",
        }
    }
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
    /// The code of the console these keys belong to (`B855-E5CA-1234-ABCD`, 64 bits), never a key; `None` when the file holds no device-unique key.
    pub console_fingerprint: Option<String>,
    /// The newest key generation the file has master keys for (`master_key_12` is generation 0x12; 18). `None` when it holds none. Games and
    /// system files made for a newer generation cannot be opened with it.
    pub newest_key_generation: Option<u8>,
}

static WORKSPACE_HINT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The app's own workspace folder, remembered for the whole process (the desktop app sets it once at start). The engine commands look for
/// `<workspace>/keys/prod.keys` there instead of in the folder the program happened to be started from, so the plan, the build, the apply and
/// the restore find the same key file that Settings reports. The command line never sets it and keeps using its working folder.
pub fn set_workspace_hint(workspace: PathBuf) {
    *WORKSPACE_HINT.lock().unwrap_or_else(|e| e.into_inner()) = Some(workspace);
}

/// The workspace folder the app set, if any.
pub fn workspace_hint() -> Option<PathBuf> {
    WORKSPACE_HINT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// The places a keys file is looked for, in order.
pub fn candidates(workspace: &Path, sd_root: Option<&Path>) -> Vec<(PathBuf, KeySource)> {
    candidates_with(workspace, sd_root, &[])
}

/// Like [`candidates`], also looking on the cards that are plugged in (`card_mounts`: where each is
/// mounted), after the chosen card and before the home folder. A card's keys are read in place, never
/// copied.
pub fn candidates_with(
    workspace: &Path,
    sd_root: Option<&Path>,
    card_mounts: &[PathBuf],
) -> Vec<(PathBuf, KeySource)> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let env_keys = std::env::var_os("SWITCH_SD_MGR_KEYS").filter(|p| !p.is_empty());
    candidates_from(
        workspace,
        sd_root,
        card_mounts,
        home.map(PathBuf::from).as_deref(),
        env_keys.map(PathBuf::from),
    )
}

/// The candidate list from explicit inputs (no environment is read), in the documented order.
pub fn candidates_from(
    workspace: &Path,
    sd_root: Option<&Path>,
    card_mounts: &[PathBuf],
    home: Option<&Path>,
    env_keys: Option<PathBuf>,
) -> Vec<(PathBuf, KeySource)> {
    let mut out = Vec::new();
    if let Some(path) = env_keys {
        out.push((path, KeySource::Environment));
    }
    out.push((
        workspace.join("keys").join("prod.keys"),
        KeySource::Workspace,
    ));
    let mut cards: Vec<&Path> = Vec::new();
    cards.extend(sd_root);
    cards.extend(card_mounts.iter().map(PathBuf::as_path));
    for sd in cards {
        let path = sd.join("switch").join("prod.keys");
        if !out.iter().any(|(p, _)| *p == path) {
            out.push((path, KeySource::SdCard));
        }
    }
    if let Some(home) = home {
        out.push((
            home.join(".switch").join("prod.keys"),
            KeySource::HomeFolder,
        ));
    }
    out
}

/// The first existing keys file.
pub fn locate(workspace: &Path, sd_root: Option<&Path>) -> Option<(PathBuf, KeySource)> {
    locate_with(workspace, sd_root, &[])
}

/// The first existing keys file, also looking on the plugged-in cards.
pub fn locate_with(
    workspace: &Path,
    sd_root: Option<&Path>,
    card_mounts: &[PathBuf],
) -> Option<(PathBuf, KeySource)> {
    candidates_with(workspace, sd_root, card_mounts)
        .into_iter()
        .find(|(path, _)| path.is_file())
}

/// Counts the entries of a `title.keys` file (lines of `rights id = title key`) without returning one.
pub fn count_title_keys(path: &Path) -> Option<usize> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter(|line| {
                let line = line.trim();
                !line.starts_with(';') && !line.starts_with('#') && line.contains('=')
            })
            .count(),
    )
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
    status_with(workspace, sd_root, &[])
}

/// Looks for the keys file (also on the plugged-in cards) and reports what it holds.
pub fn status_with(workspace: &Path, sd_root: Option<&Path>, card_mounts: &[PathBuf]) -> KeyStatus {
    match locate_with(workspace, sd_root, card_mounts) {
        Some((path, source)) => status_of(path, source),
        None => not_found(),
    }
}

fn not_found() -> KeyStatus {
    KeyStatus {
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
        console_fingerprint: None,
        newest_key_generation: None,
    }
}

/// The facts about one keys file (its key values are never returned).
pub fn status_of(path: PathBuf, source: KeySource) -> KeyStatus {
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
    let console_fingerprint = text
        .as_deref()
        .and_then(|text| console_fingerprint(&Keys::parse(text)));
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
        console_fingerprint,
        newest_key_generation: (master > 0).then(|| (master - 1).min(255) as u8),
    }
}

// ---------------------------------------------------------------------------------------------
// The keys of one card

/// The keys file chosen for one card, and where it came from. The path is for the engine; nothing here carries a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardKeys {
    pub path: PathBuf,
    pub source: KeySource,
}

/// The candidate keys files for ONE card, in order: the environment variable (the person said so), the card's own `switch/prod.keys`, the app's keys
/// folder, the home folder. Other cards are never candidates (their keys belong to their consoles). Without a card root (an image file) the card
/// step is skipped.
pub fn candidates_for_card(
    workspace: &Path,
    card_root: Option<&Path>,
    home: Option<&Path>,
    env_keys: Option<PathBuf>,
) -> Vec<(PathBuf, KeySource)> {
    let mut out = Vec::new();
    if let Some(path) = env_keys {
        out.push((path, KeySource::Environment));
    }
    if let Some(root) = card_root {
        out.push((root.join("switch").join("prod.keys"), KeySource::SdCard));
    }
    out.push((
        workspace.join("keys").join("prod.keys"),
        KeySource::Workspace,
    ));
    if let Some(home) = home {
        out.push((
            home.join(".switch").join("prod.keys"),
            KeySource::HomeFolder,
        ));
    }
    out
}

/// A file that holds at least one key line the app can read (an empty or garbled file does not count as a card's own keys).
fn holds_keys(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| {
        let keys = Keys::parse(&text);
        keys.get("master_key_00", 16).is_ok() || keys.get("device_key", 16).is_ok()
    })
}

/// The one place that decides which keys file a card is read with (the engine, the desktop app, the command line and the MCP server all call it).
pub fn resolve_for_card(workspace: &Path, card_root: Option<&Path>) -> Option<CardKeys> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let env_keys = std::env::var_os("SWITCH_SD_MGR_KEYS").filter(|p| !p.is_empty());
    resolve_from(
        candidates_for_card(
            workspace,
            card_root,
            home.map(PathBuf::from).as_deref(),
            env_keys.map(PathBuf::from),
        ),
        |path| path.is_file(),
    )
}

fn resolve_from(
    candidates: Vec<(PathBuf, KeySource)>,
    exists: impl Fn(&Path) -> bool,
) -> Option<CardKeys> {
    candidates
        .into_iter()
        .filter(|(path, source)| exists(path) && (*source != KeySource::SdCard || holds_keys(path)))
        .map(|(path, source)| CardKeys { path, source })
        .next()
}

/// All-zero or missing key material says nothing about a console.
fn usable(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().any(|b| *b != 0)
}

/// A short, stable code for the console these keys belong to: a SHA-256 over device-unique key material (`device_key`, else the BIS keys), the first
/// 64 bits shown as four groups of four hex digits (for example `7F3A-9C21-04D8-B3E6`), so three consoles are never mixed up. Never the key, and not
/// reversible. `None` when the file holds neither. (Until 2026-12-02 it was 32 bits, `7F3A-9C21`: the new code starts with the old one.)
pub fn console_fingerprint(keys: &Keys) -> Option<String> {
    let mut material: Vec<u8> = Vec::new();
    if let Ok(device) = keys.get("device_key", 16)
        && usable(device)
    {
        material.extend_from_slice(device);
    } else {
        for index in 0..=3 {
            if let Ok(bis) = keys.get(&format!("bis_key_{index:02}"), 32)
                && usable(bis)
            {
                material.extend_from_slice(bis);
            }
        }
    }
    if material.is_empty() {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(b"switch-sd-mgr console fingerprint v1");
    hash.update(&material);
    let digest = hash.finalize();
    Some(format!(
        "{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    ))
}

/// What the card facts say about the keys of a card: where they came from and which console they belong to. No key value is ever included.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CardKeyFacts {
    /// `card_file`, `workspace`, `environment` or `home_folder`; `None` when no keys file was found.
    pub keys_source: Option<&'static str>,
    pub console_fingerprint: Option<String>,
}

/// Reads the keys facts of a card (a small text file; nothing is changed).
pub fn card_key_facts(workspace: &Path, card_root: &Path) -> CardKeyFacts {
    let Some(found) = resolve_for_card(workspace, Some(card_root)) else {
        return CardKeyFacts::default();
    };
    CardKeyFacts {
        keys_source: Some(found.source.card_word()),
        console_fingerprint: Keys::load(&found.path)
            .ok()
            .and_then(|keys| console_fingerprint(&keys)),
    }
}

/// The workspace to look in when the caller has none: the folder the desktop app set, else the folder the command was started from.
pub fn workspace_or_cwd() -> PathBuf {
    workspace_hint()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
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
    fn a_card_reads_with_its_own_keys_before_the_workspace_and_never_with_another_cards() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-cardkeys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("ws");
        let card_a = root.join("a");
        let card_b = root.join("b");
        for dir in [
            workspace.join("keys"),
            card_a.join("switch"),
            card_b.join("switch"),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(workspace.join("keys/prod.keys"), fake_keys()).unwrap();
        std::fs::write(card_a.join("switch/prod.keys"), fake_keys()).unwrap();
        // The card with its own file: the card's file, even though the workspace has one too.
        let found = candidates_for_card(&workspace, Some(&card_a), None, None);
        let chosen = resolve_from(found, |p| p.is_file()).unwrap();
        assert_eq!(chosen.source, KeySource::SdCard);
        assert_eq!(chosen.path, card_a.join("switch/prod.keys"));
        // A card without one falls back to the workspace, and says so; card A's keys are never offered for card B.
        let found = candidates_for_card(&workspace, Some(&card_b), None, None);
        assert!(found.iter().all(|(p, _)| !p.starts_with(&card_a)));
        let chosen = resolve_from(found, |p| p.is_file()).unwrap();
        assert_eq!(chosen.source, KeySource::Workspace);
        assert_eq!(KeySource::SdCard.card_word(), "card_file");
        assert_eq!(KeySource::Workspace.card_word(), "workspace");
        // An empty or garbled file on the card is not the card's keys.
        std::fs::write(card_b.join("switch/prod.keys"), "nothing useful here\n").unwrap();
        let found = candidates_for_card(&workspace, Some(&card_b), None, None);
        assert_eq!(
            resolve_from(found, |p| p.is_file()).unwrap().source,
            KeySource::Workspace
        );
        // No card root (an image file): workspace first.
        let found = candidates_for_card(&workspace, None, None, None);
        assert_eq!(
            resolve_from(found, |p| p.is_file()).unwrap().source,
            KeySource::Workspace
        );
        // The environment variable is the person's own choice and wins.
        let env = root.join("env.keys");
        std::fs::write(&env, fake_keys()).unwrap();
        let found = candidates_for_card(&workspace, Some(&card_a), None, Some(env));
        assert_eq!(
            resolve_from(found, |p| p.is_file()).unwrap().source,
            KeySource::Environment
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_console_fingerprint_is_short_stable_per_console_and_never_the_key() {
        let one = Keys::parse(&format!("device_key = {}\n", "ab".repeat(16)));
        let other = Keys::parse(&format!("device_key = {}\n", "cd".repeat(16)));
        let a = console_fingerprint(&one).unwrap();
        assert_eq!(a, console_fingerprint(&one).unwrap(), "stable");
        assert_ne!(a, console_fingerprint(&other).unwrap(), "one per console");
        assert_eq!(a.len(), 19);
        assert_eq!(a.matches('-').count(), 3);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
        assert!(
            !a.to_ascii_lowercase().contains("abab"),
            "never the key itself"
        );
        // The BIS keys do when there is no device key; a zero key is ignored; nothing at all is no fingerprint.
        let bis = Keys::parse(&format!(
            "bis_key_00 = {}\nbis_key_01 = {}\n",
            "00".repeat(32),
            "ee".repeat(32)
        ));
        assert!(console_fingerprint(&bis).is_some());
        let zero = Keys::parse(&format!("device_key = {}\n", "00".repeat(16)));
        assert_eq!(console_fingerprint(&zero), None);
        assert_eq!(
            console_fingerprint(&Keys::parse("master_key_00 = 00\n")),
            None
        );
        // The same files give the same code whichever file they are read from.
        let text = format!("device_key = {}\n", "12".repeat(16));
        assert_eq!(
            console_fingerprint(&Keys::parse(&text)),
            console_fingerprint(&Keys::parse(
                &text.to_uppercase().replace("DEVICE_KEY", "device_key")
            ))
        );
    }

    #[test]
    fn the_card_key_facts_say_where_the_keys_came_from_and_carry_no_key() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-keyfacts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let card = root.join("card");
        std::fs::create_dir_all(card.join("switch")).unwrap();
        std::fs::write(
            card.join("switch/prod.keys"),
            format!(
                "master_key_00 = {}\ndevice_key = {}\n",
                "11".repeat(16),
                "9a".repeat(16)
            ),
        )
        .unwrap();
        let facts = card_key_facts(&root.join("no-workspace"), &card);
        assert_eq!(facts.keys_source, Some("card_file"));
        let code = facts.console_fingerprint.clone().unwrap();
        let json = serde_json::to_string(&facts).unwrap();
        assert!(json.contains(&code) && !json.contains("9a9a") && !json.contains("1111"));
        let _ = std::fs::remove_dir_all(&root);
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

    #[test]
    fn the_candidates_cover_every_plugged_in_card_in_order_without_repeats() {
        let ws = Path::new("/w");
        let chosen = PathBuf::from("/media/a");
        let cards = [PathBuf::from("/media/a"), PathBuf::from("/media/b")];
        let list = candidates_from(
            ws,
            Some(&chosen),
            &cards,
            Some(Path::new("/home/kid")),
            Some(PathBuf::from("/k/prod.keys")),
        );
        let sources: Vec<KeySource> = list.iter().map(|(_, s)| *s).collect();
        assert_eq!(
            sources,
            [
                KeySource::Environment,
                KeySource::Workspace,
                KeySource::SdCard,
                KeySource::SdCard,
                KeySource::HomeFolder
            ]
        );
        assert_eq!(list[3].0, PathBuf::from("/media/b/switch/prod.keys"));
    }

    #[test]
    fn keys_on_a_plugged_in_card_are_read_in_place_and_title_keys_are_only_counted() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-keycard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let card = root.join("card");
        std::fs::create_dir_all(card.join("switch")).unwrap();
        std::fs::write(card.join("switch/prod.keys"), fake_keys()).unwrap();
        std::fs::write(
            card.join("switch/title.keys"),
            format!(
                "; comment\n{} = {}\n{} = {}\n",
                "aa".repeat(16),
                "bb".repeat(16),
                "cc".repeat(16),
                "dd".repeat(16)
            ),
        )
        .unwrap();
        let list = candidates_from(
            &root.join("ws"),
            None,
            std::slice::from_ref(&card),
            None,
            None,
        );
        let (path, source) = list.iter().find(|(p, _)| p.is_file()).unwrap().clone();
        assert_eq!(source, KeySource::SdCard);
        let report = status_of(path, source);
        assert!(report.complete_for_games);
        assert_eq!(count_title_keys(&card.join("switch/title.keys")), Some(2));
        assert_eq!(count_title_keys(&card.join("switch/none.keys")), None);
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("aaaa") && !json.contains("1111"));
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
