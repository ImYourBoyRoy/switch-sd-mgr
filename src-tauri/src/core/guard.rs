// ./src-tauri/src/core/guard.rs
//! The one switch behind "the main card is never written" (owner decision 1 of docs/DESIGN_SD_CARE.md section 21).
//! Operational Notes: the switch is OFF since 2026-12-03 (the owner lifted it: the card labelled `SWITCH SD` is
//! maintained like any other card, with the same plan, identity check, old-bytes check, saved copies and undo
//! file). While it was on, nothing wrote to that card. Every write path asks THIS module (`main_card_write_allowed`, and the helpers built on it) instead of comparing
//! labels itself: the delta apply gates (`platform::select_card_target`), the card side installer (`sdinstall`),
//! the API's target and delta checks, the clone destination, the setup report's `writable` flag and the older
//! install paths that write into a mounted card folder. The lock is a testing lock, not a design rule: putting it
//! back is the one constant below (set it to `true`; a test fails until the change is deliberate), and a lifted lock
//! still leaves every other gate (plan, identity check, old-bytes check, undo file) in force.
//! Nothing here writes, opens a device or needs a network.
use std::path::Path;

/// Label of the owner's main card, whatever its letter case.
pub const MAIN_CARD_LABEL: &str = "SWITCH SD";

/// The testing lock. `true` refuses every write to the main card; the owner lifted it (`false`) on 2026-12-03.
const MAIN_CARD_WRITES_LOCKED_WHILE_TESTING: bool = false;

#[cfg(test)]
thread_local! {
    /// Lets one test run with the lock on (the refusal paths stay tested) whatever the shipped constant says.
    static TEST_LOCK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test only: the operation lock and the cancel flag (`api::OperationGuard`) are process-wide, so every test that takes them, directly or through an `api` call,
/// holds this one lock for its whole run. One lock for all test modules; separate ones would not keep one module's tests out of another's way.
#[cfg(test)]
pub fn test_serial() -> std::sync::MutexGuard<'static, ()> {
    static TEST_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Test only: puts the lock on for the current test until the returned value is dropped, so the tests of the
/// refusal itself keep proving it works although the shipped switch is off.
#[cfg(test)]
pub fn lock_on_for_test() -> impl Drop {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LOCK.with(|c| c.set(None));
        }
    }
    TEST_LOCK.with(|c| c.set(Some(true)));
    Reset
}

fn locked() -> bool {
    #[cfg(test)]
    if let Some(forced) = TEST_LOCK.with(std::cell::Cell::get) {
        return forced;
    }
    MAIN_CARD_WRITES_LOCKED_WHILE_TESTING
}

/// Whether the main card may be written at all. The only place the answer is decided.
pub fn main_card_write_allowed() -> bool {
    !locked()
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
/// refuse then (the label-based gates of the card writer still do). Follows the lock: refuses only while it is on.
pub fn refuse_folder_on_main_card(folder: &Path) -> anyhow::Result<()> {
    if main_card_write_allowed() {
        return Ok(());
    }
    refuse_folder_when_on_main_card(folder)
}

/// The same refusal for the older code paths whose errors are plain strings.
pub fn refuse_folder_on_main_card_text(folder: &Path) -> Result<(), String> {
    refuse_folder_on_main_card(folder).map_err(|e| e.to_string())
}

/// For the lab tools (fixtures, generated cards, lab emuMMC files): they deliberately damage or fill a card to
/// prove a behaviour, so they never touch the main card, whatever the lock says. Not tied to the lock.
pub fn refuse_folder_on_main_card_for_labs(folder: &Path) -> anyhow::Result<()> {
    refuse_folder_when_on_main_card(folder)
}

/// The lab refusal for the code paths whose errors are plain strings.
pub fn refuse_folder_on_main_card_for_labs_text(folder: &Path) -> Result<(), String> {
    refuse_folder_on_main_card_for_labs(folder).map_err(|e| e.to_string())
}

fn refuse_folder_when_on_main_card(folder: &Path) -> anyhow::Result<()> {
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
                        "{} is on the main card ({mount}); the lab tools and a locked main card never change it",
                        folder.display()
                    );
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_testing_lock_is_lifted_and_putting_it_back_is_a_deliberate_edit() {
        // The owner lifted the lock on 2026-12-03. If this fails, someone changed the constant: that is the
        // owner's decision to make, not a side effect.
        assert!(main_card_write_allowed());
        assert!(!refuses_write(true));
        assert_eq!(write_refusal_code(true), None);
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
        let _lock = lock_on_for_test();
        assert!(!main_card_write_allowed());
        assert!(refuses_write(true));
        assert!(!refuses_write(false));
        assert!(refuses_label("Switch Sd", MAIN_CARD_LABEL));
        assert!(!refuses_label("SWITCHTEST", MAIN_CARD_LABEL));
        assert_eq!(write_refusal_code(true), Some("main_card"));
        assert_eq!(write_refusal_code(false), None);
    }

    #[test]
    fn with_the_lock_lifted_nothing_is_refused_for_being_the_main_card() {
        assert!(!refuses_write(true));
        assert!(!refuses_label("Switch Sd", MAIN_CARD_LABEL));
        assert_eq!(write_refusal_code(true), None);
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
