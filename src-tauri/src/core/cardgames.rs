// ./src-tauri/src/core/cardgames.rs
//! Where a card's games live, and what this app may do with them: one engine truth for every screen, the command line and the MCP server.
//! Operational Notes: a card keeps its games in one of two places. In an emuMMC the games are installed into (its own storage and the Nintendo folder
//! its `emummc.ini` names), where this app reads and changes the console's registry. Or in the console's OWN storage (SysNAND), installed by the
//! console itself into the card's root `Nintendo` folder: the registry (which titles exist, their updates and extras, their saves) lives in the
//! console's internal storage, which the app cannot reach from the card, and a file deleted from the card without updating that registry leaves the
//! console confused. So on such a card the app lists games (read only, from the card's own files, `core::sysnand`) and never installs, moves or
//! removes. The decision needs no key and no network: it reads the card's `emummc.ini`, the emuMMC's markers and part files, and whether the card's
//! own `Nintendo/Contents/registered` holds content.
//!
//! The rule for `home`: a usable emuMMC whose own Nintendo folder exists is `emummc`; a usable emuMMC whose Nintendo folder is missing while the card's
//! root `Nintendo` folder holds content is `sysnand` (the content belongs to the console, not to that emuMMC); a card with no usable emuMMC and
//! content in the root folder is `sysnand`; a usable emuMMC with no Nintendo content anywhere is `emummc` (a new one); anything else is `unknown`.
use super::nandstore::{self, Discovery};
use super::sysnand;
use serde::Serialize;
use std::path::Path;

/// Where the games on a card live.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Home {
    /// In the card's emuMMC (its Nintendo folder and its own storage).
    Emummc,
    /// In the console's own storage: the games are files in the card's root `Nintendo` folder.
    Sysnand,
    /// The card holds no games the app can place.
    Unknown,
}

/// The three plain parts the app always says: what happened, what is still safe, what to do.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Why {
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

/// The card's games capability (`facts.games` in every card status).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GamesFacts {
    /// `emummc`, `sysnand` or `unknown`.
    pub home: Home,
    /// The app can show the games on this card.
    pub can_list: bool,
    /// The app can move games, remove a game, its update or its extras, put a half done move right and tidy the console storage.
    pub can_change: bool,
    /// The app can add games and updates (through the card's usable emuMMC).
    pub can_install: bool,
    /// The card has an emuMMC the app can read and change.
    pub emummc_usable: bool,
    /// The emuMMC's own Nintendo folder exists (None when there is no usable emuMMC).
    pub emummc_nintendo_present: Option<bool>,
    /// Why an emuMMC that is there cannot be used (a layout code), when that is so.
    pub emummc_problem: Option<&'static str>,
    /// Game files in the card's own `Nintendo` folder (the console's own storage): how many content files and how many bytes.
    pub sysnand_files: usize,
    pub sysnand_bytes: u64,
    /// Set only when `can_change` is false: the one sentence the screen shows at the top of the games and the refusal every other face gives.
    pub why: Option<Why>,
}

/// Decides where the games of a mounted card live. `has_partition` says whether the card's disk has a type 0xE0 partition.
pub fn assess(root: &Path, has_partition: bool) -> GamesFacts {
    let survey = sysnand::survey(root);
    let (usable, nintendo_present, problem) = match nandstore::discover(root, has_partition) {
        Discovery::Found(found) => (true, Some(found.nintendo_present), None),
        Discovery::Broken(error) => (false, None, Some(error.code)),
        Discovery::Absent => (false, None, None),
    };
    let has_content = survey.files > 0;
    let home = match (usable, nintendo_present, has_content) {
        (true, Some(true), _) => Home::Emummc,
        (true, _, true) => Home::Sysnand,
        (true, _, false) => Home::Emummc,
        (false, _, true) => Home::Sysnand,
        (false, _, false) => Home::Unknown,
    };
    let can_change = home == Home::Emummc && usable;
    let mut facts = GamesFacts {
        home,
        can_list: usable || has_content,
        can_change,
        can_install: usable,
        emummc_usable: usable,
        emummc_nintendo_present: nintendo_present,
        emummc_problem: problem,
        sysnand_files: survey.files,
        sysnand_bytes: survey.bytes,
        why: None,
    };
    facts.why = why_not(&facts);
    facts
}

/// The reason the app cannot change the games of this card, in three plain parts (None when it can).
pub fn why_not(facts: &GamesFacts) -> Option<Why> {
    if facts.can_change {
        return None;
    }
    Some(match facts.home {
        Home::Sysnand => Why {
            what_happened: "These games live in your console's own storage.".into(),
            still_safe: "This app can show them but cannot change them, and nothing on the card was touched.".into(),
            what_to_do: if facts.emummc_usable {
                "Use the console's Manage Software to remove or update them. You can still add games to the emuMMC on this card.".into()
            } else {
                "Use the console's Manage Software to remove or update them.".into()
            },
        },
        _ => Why {
            what_happened: "The app could not tell where the games on this card live.".into(),
            still_safe: "Nothing was changed, and nothing on the card was touched.".into(),
            what_to_do: if facts.emummc_problem.is_some() {
                "Check the emuMMC with Hekate on the console, then look again.".into()
            } else {
                "Put the card in the console, install a game, then look again.".into()
            },
        },
    })
}

/// The refusal for an operation that changes games on a card whose games this app cannot change: the same three parts on every face.
pub fn refusal(facts: &GamesFacts, _card: &str) -> super::api::ApiError {
    let why = why_not(facts).unwrap_or_else(|| Why {
        what_happened: "The app cannot change the games on this card.".into(),
        still_safe: "Nothing was changed.".into(),
        what_to_do: "Use the console's Manage Software.".into(),
    });
    super::api::ApiError::refused(why.what_happened)
        .safe(why.still_safe)
        .hint(why.what_to_do)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-cardgames-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn content(root: &Path) {
        let folder = sysnand::registered_folder(root).join("00000001");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("aa.nca"), vec![0u8; 100]).unwrap();
    }

    #[test]
    fn a_card_with_no_emummc_and_game_files_in_its_own_nintendo_folder_is_sysnand_and_read_only() {
        let root = temp("sysnand-only");
        content(&root);
        let facts = assess(&root, false);
        assert_eq!(facts.home, Home::Sysnand);
        assert!(facts.can_list && !facts.can_change && !facts.can_install);
        assert_eq!((facts.sysnand_files, facts.sysnand_bytes), (1, 100));
        let why = facts.why.unwrap();
        assert!(why.what_happened.contains("console's own storage"));
        assert!(why.what_to_do.contains("Manage Software"));
    }

    #[test]
    fn a_card_with_nothing_is_unknown_and_changes_nothing() {
        let facts = assess(&temp("nothing"), false);
        assert_eq!(facts.home, Home::Unknown);
        assert!(!facts.can_list && !facts.can_change && !facts.can_install);
        assert!(facts.why.is_some());
    }

    #[test]
    fn the_real_switch2_shape_is_sysnand_even_though_its_emummc_reads() {
        // The owner's real card: a usable file-based emuMMC whose declared Nintendo folder is missing, and game files in the root Nintendo folder.
        let root = temp("switch2");
        super::nandstore::tests::real_card_layout(&root);
        content(&root);
        let facts = assess(&root, false);
        assert!(facts.emummc_usable);
        assert_eq!(facts.emummc_nintendo_present, Some(false));
        assert_eq!(facts.home, Home::Sysnand);
        assert!(!facts.can_change, "games on SysNAND are never changed");
        assert!(
            facts.can_install,
            "an emuMMC that works can still be added to"
        );
        assert!(facts.why.as_ref().unwrap().what_to_do.contains("emuMMC"));
    }

    #[test]
    fn an_emummc_with_its_own_nintendo_folder_is_the_home_and_can_be_changed() {
        let root = temp("emummc-home");
        super::nandstore::tests::real_card_layout(&root);
        std::fs::create_dir_all(root.join("emuMMC/SD00/Nintendo/Contents")).unwrap();
        // Content in the root Nintendo folder does not make the emuMMC's games SysNAND's.
        content(&root);
        let facts = assess(&root, false);
        assert_eq!(facts.home, Home::Emummc);
        assert!(facts.can_change && facts.can_install && facts.why.is_none());
    }

    #[test]
    fn a_new_emummc_with_no_game_files_anywhere_is_still_the_place_games_go() {
        let root = temp("emummc-new");
        super::nandstore::tests::real_card_layout(&root);
        let facts = assess(&root, false);
        assert_eq!(facts.home, Home::Emummc);
        assert!(facts.can_change);
    }

    #[test]
    fn the_refusal_has_the_three_parts() {
        let root = temp("refusal");
        content(&root);
        let error = refusal(&assess(&root, false), "card:SWITCH2");
        assert!(error.message.contains("console's own storage"));
        assert!(error.hint.unwrap().contains("Manage Software"));
        assert!(error.still_safe.unwrap().contains("cannot change them"));
    }
}
