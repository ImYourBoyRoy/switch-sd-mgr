// ./src-tauri/src/core/guard.rs
//! The one switch behind "the main card is never written" (owner decision 1 of docs/DESIGN_SD_CARE.md section 21).
//! Operational Notes: while the product is being tested, nothing writes to the card labelled `SWITCH SD`. Every
//! write path asks THIS module (`main_card_write_allowed`, and the helpers built on it) instead of comparing
//! labels itself: the delta apply gates (`platform::select_card_target`), the card side installer (`sdinstall`),
//! the API's target and delta checks, the clone destination, the setup report's `writable` flag and the older
//! install paths that write into a mounted card folder. The lock is a testing lock, not a design rule: the owner
//! lifts it deliberately later by changing the one constant below (a test fails until it is changed on purpose),
//! and a lifted lock still leaves every other gate (plan, identity check, old-bytes check, undo file) in force.
//! Nothing here writes, opens a device or needs a network.
use std::path::Path;

/// Label of the owner's main card, whatever its letter case.
pub const MAIN_CARD_LABEL: &str = "SWITCH SD";

/// The testing lock. `true` while the product is being tested; the owner flips it when the testing phase is over.
const MAIN_CARD_WRITES_LOCKED_WHILE_TESTING: bool = true;

/// Whether the main card may be written at all. The only place the answer is decided.
pub fn main_card_write_allowed() -> bool {
    !MAIN_CARD_WRITES_LOCKED_WHILE_TESTING
}

/// True when `label` is the main card's label (case and padding do not matter on a FAT label).
pub fn is_main_label(label: &str, main_label: &str) -> bool {
    label.trim().eq_ignore_ascii_case(main_label.trim())
}

/// True when a write to a card that is (`is_main`) or is not the main card must be refused.
pub fn refuses_write(is_main: bool) -> bool {
    is_main && !main_card_write_allowed()
}

/// True when a write that names `label` must be refused: the label is the main card's and the lock is on.
pub fn refuses_label(label: &str, main_label: &str) -> bool {
    refuses_write(is_main_label(label, main_label))
}

/// Why a card cannot be written, as a stable code (None when it may be): `main_card` while the lock is on.
pub fn write_refusal_code(is_main: bool) -> Option<&'static str> {
    refuses_write(is_main).then_some("main_card")
}

/// Refuses a mounted folder that lies on the main card (a path-based write): the folder is on a mount of
/// a card whose role is the main card. A computer that cannot list its cards cannot say, so this does not
/// refuse then (the label-based gates of the card writer still do).
pub fn refuse_folder_on_main_card(folder: &Path) -> anyhow::Result<()> {
    if main_card_write_allowed() {
        return Ok(());
    }
    let root = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    let Ok(cards) = super::cards::list_cards(MAIN_CARD_LABEL) else {
        return Ok(());
    };
    for card in cards.iter().filter(|c| c.role == "main_card") {
        for partition in &card.partitions {
            for mount in &partition.mounted_at {
                if root.starts_with(Path::new(mount)) {
                    anyhow::bail!(
                        "{} is on the main card ({mount}); this app does not change the main card while it is being tested",
                        folder.display()
                    );
                }
            }
        }
    }
    Ok(())
}

/// The same refusal for the older code paths whose errors are plain strings.
pub fn refuse_folder_on_main_card_text(folder: &Path) -> Result<(), String> {
    refuse_folder_on_main_card(folder).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_testing_lock_is_on_and_lifting_it_is_a_deliberate_edit() {
        // If this fails, someone changed the constant: that is the owner's decision to make, not a side effect.
        assert!(!main_card_write_allowed());
    }

    #[test]
    fn the_main_label_matches_whatever_its_case_or_padding() {
        assert!(is_main_label("switch sd", "SWITCH SD"));
        assert!(is_main_label("  SWITCH SD ", "SWITCH SD"));
        assert!(!is_main_label("SWITCHTEST", "SWITCH SD"));
        assert!(!is_main_label("", "SWITCH SD"));
    }

    #[test]
    fn every_write_question_gives_the_same_answer_while_the_lock_is_on() {
        assert!(refuses_write(true));
        assert!(!refuses_write(false));
        assert!(refuses_label("Switch Sd", MAIN_CARD_LABEL));
        assert!(!refuses_label("SWITCHTEST", MAIN_CARD_LABEL));
        assert_eq!(write_refusal_code(true), Some("main_card"));
        assert_eq!(write_refusal_code(false), None);
    }

    #[test]
    fn a_folder_that_is_on_no_main_card_is_not_refused() {
        let dir = std::env::temp_dir().join(format!("ssm-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(refuse_folder_on_main_card(&dir).is_ok());
        assert!(refuse_folder_on_main_card_text(&dir).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
