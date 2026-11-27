// ./src-tauri/src/core/moveplan.rs
//! Read-only plan of a move between console storage and the memory card.
//! Operational Notes: this models, per record, the steps the console performs when it moves a game
//! (docs/FORMATS.md 'Lab round 7'): copy the content to the destination, add the destination's
//! content list entry, flip the storage id in the ns record, delete the source content, remove the
//! source's content list entry; then, for the application, clear the update-information field of the
//! record header and set the menu entry's flag word to 0xf. Only ONE case is lab-verified: a
//! base-only application moved from the memory card to the console storage. A console move of a game
//! with an update and extra content (installed by this tool) from the console storage to the card
//! FAILED on the console ("Corrupted data has been detected") and left a half-moved state that
//! `cardhealth` detects. The cause is unknown; two hypotheses are open and recorded in the docs:
//!   H1: something in this tool's NAND installs of the update or the extra content;
//!   H2: moves of applications with several records fail on this emuMMC regardless of who installed them.
//! A control experiment (a console-installed game with an update, moved the same way) will decide.
//! Nothing here writes; the apply step does not exist yet by design.
use super::cardhealth::Storage;
use super::titles::{Inventory, Record};
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MoveRefusal {
    NotInstalled,
    AlreadyThere,
    /// The move has not been confirmed on a console for this kind of game.
    Unverified,
    NoSpace,
}

#[derive(Debug, Clone, Serialize)]
pub struct MoveStep {
    /// The record (title id) the step is about; None for the application as a whole.
    pub record: Option<String>,
    /// `copy_content`, `destination_db_add`, `ns_storage_flip`, `source_delete`, `source_db_remove`,
    /// `header_field_clear`, `index_event`.
    pub kind: &'static str,
    pub description: String,
    pub lab_verified: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordMove {
    pub title_id: String,
    pub kind: &'static str,
    pub version: u32,
    pub from: &'static str,
    pub bytes: u64,
    pub files: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MovePlan {
    pub application_id: Option<String>,
    pub to: &'static str,
    pub records: Vec<RecordMove>,
    pub steps: Vec<MoveStep>,
    pub refusals: Vec<(MoveRefusal, String)>,
    pub warnings: Vec<String>,
    pub bytes_to_copy: u64,
    /// Every step mirrors a console lab (only a base-only card -> console move so far).
    pub lab_verified: bool,
    /// A note about the known failure, when this kind of move is the one that failed.
    pub known_issue: Option<String>,
}

impl MovePlan {
    /// True when nothing prevents the move.
    pub fn executable(&self) -> bool {
        self.refusals.is_empty() && !self.records.is_empty()
    }
}

fn storage_of(record: &Record) -> Storage {
    if record.storage == "sd card" {
        Storage::Card
    } else {
        Storage::Console
    }
}

fn name(storage: Storage) -> &'static str {
    match storage {
        Storage::Console => "console storage",
        Storage::Card => "memory card",
    }
}

pub const KNOWN_ISSUE: &str = "A console move of a game with an update and extra content (installed by this tool) from console storage to the memory card failed with 'Corrupted data has been detected' and left a half-moved state. Cause unknown: H1 something in this tool's installs of the update or extra content; H2 moves of games with several parts fail on this emuMMC for any installer. A control experiment is planned.";

/// Plans moving the application that owns `title_id` (its base, update or extra content) to `to`.
pub fn plan(
    inventory: &Inventory,
    title_id: u64,
    to: Storage,
    free_bytes: Option<u64>,
    unverified_ok: bool,
) -> MovePlan {
    let mut plan = MovePlan {
        application_id: None,
        to: name(to),
        records: Vec::new(),
        steps: Vec::new(),
        refusals: Vec::new(),
        warnings: Vec::new(),
        bytes_to_copy: 0,
        lab_verified: false,
        known_issue: None,
    };
    let Some(app) = inventory.apps.iter().find(|a| {
        a.records
            .iter()
            .any(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(title_id))
    }) else {
        plan.refusals.push((
            MoveRefusal::NotInstalled,
            format!("{title_id:016x} is not installed"),
        ));
        return plan;
    };
    plan.application_id = Some(app.application_id.clone());
    let moving: Vec<&Record> = app.records.iter().filter(|r| storage_of(r) != to).collect();
    if moving.is_empty() {
        plan.refusals.push((
            MoveRefusal::AlreadyThere,
            format!("this game is already on the {}", name(to)),
        ));
        return plan;
    }
    let from = storage_of(moving[0]);
    for record in &moving {
        let bytes: u64 = record.contents.iter().map(|c| c.size).sum();
        plan.bytes_to_copy += bytes;
        plan.records.push(RecordMove {
            title_id: record.title_id.clone(),
            kind: record.kind,
            version: record.version,
            from: name(storage_of(record)),
            bytes,
            files: record.contents.len(),
        });
    }
    // The only confirmed case: a base-only application, card -> console storage.
    let base_only = app.records.len() == 1 && app.records[0].kind == "application";
    plan.lab_verified = base_only && from == Storage::Card && to == Storage::Console;
    if !plan.lab_verified
        && app.records.len() > 1
        && from == Storage::Console
        && to == Storage::Card
    {
        plan.known_issue = Some(KNOWN_ISSUE.to_string());
    }
    let verified = plan.lab_verified;
    let step = |record: Option<&str>, kind: &'static str, text: String| MoveStep {
        record: record.map(str::to_string),
        kind,
        description: text,
        lab_verified: verified,
    };
    for record in &moving {
        let id = record.title_id.as_str();
        let (src, dst) = (name(storage_of(record)), name(to));
        plan.steps.push(step(
            Some(id),
            "copy_content",
            format!(
                "copy the {} game file(s) of {} {} to the {dst}{}",
                record.contents.len(),
                record.kind,
                id,
                if to == Storage::Card {
                    " (encrypted for the memory card)"
                } else {
                    ""
                }
            ),
        ));
        plan.steps.push(step(
            Some(id),
            "destination_db_add",
            format!("add {id} to the {dst}'s content list"),
        ));
        plan.steps.push(step(
            Some(id),
            "ns_storage_flip",
            format!("record {id} as stored on the {dst} in the console's application record"),
        ));
        plan.steps.push(step(
            Some(id),
            "source_delete",
            format!("delete the game file(s) of {id} from the {src}"),
        ));
        plan.steps.push(step(
            Some(id),
            "source_db_remove",
            format!("remove {id} from the {src}'s content list"),
        ));
    }
    plan.steps.push(step(
        None,
        "header_field_clear",
        "clear the update-information field in the application record header".into(),
    ));
    plan.steps.push(step(
        None,
        "index_event",
        "set the game's menu flag word to finished (0xf)".into(),
    ));
    if !verified && !unverified_ok {
        plan.refusals.push((
            MoveRefusal::Unverified,
            if plan.known_issue.is_some() {
                "a move like this failed on a console before; it is not offered until it is understood".into()
            } else {
                "this kind of move has not been confirmed on a console yet".into()
            },
        ));
    }
    if let Some(free) = free_bytes
        && plan.bytes_to_copy > free
    {
        plan.refusals.push((
            MoveRefusal::NoSpace,
            format!(
                "{} bytes are needed on the {} but only {free} are free",
                plan.bytes_to_copy,
                name(to)
            ),
        ));
    } else if free_bytes.is_none() {
        plan.warnings
            .push(format!("free space on the {} was not checked", name(to)));
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::titles::{App, ContentRef};

    fn record(id: &str, kind: &'static str, storage: &str, bytes: u64) -> Record {
        Record {
            title_id: id.into(),
            version: 0,
            kind,
            storage: storage.into(),
            in_content_db: Some(true),
            contents: vec![ContentRef {
                content_id: format!("c{id}"),
                size: bytes,
                content_type: 1,
            }],
            ticket: None,
        }
    }

    fn inventory(storage: &str, with_update: bool) -> Inventory {
        let mut records = vec![record("0100000000001000", "application", storage, 1000)];
        if with_update {
            records.push(record("0100000000001800", "patch", storage, 300));
            records.push(record("0100000000002001", "add-on", storage, 50));
        }
        Inventory {
            apps: vec![App {
                application_id: "0100000000001000".into(),
                registered_at: 1,
                listed_version: None,
                required_version: None,
                records,
            }],
            ..Inventory::default()
        }
    }

    #[test]
    fn a_base_only_game_moving_from_the_card_to_the_console_is_the_lab_verified_case() {
        let plan = plan(
            &inventory("sd card", false),
            0x0100000000001000,
            Storage::Console,
            Some(10_000),
            false,
        );
        assert!(plan.executable(), "{:?}", plan.refusals);
        assert!(plan.lab_verified && plan.known_issue.is_none());
        assert!(plan.steps.iter().all(|s| s.lab_verified));
        let kinds: Vec<&str> = plan.steps.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                "copy_content",
                "destination_db_add",
                "ns_storage_flip",
                "source_delete",
                "source_db_remove",
                "header_field_clear",
                "index_event"
            ]
        );
        assert_eq!(plan.bytes_to_copy, 1000);
        assert_eq!(plan.records[0].from, "memory card");
    }

    #[test]
    fn a_game_with_an_update_moving_to_the_card_is_unverified_refused_and_carries_the_known_issue()
    {
        let inv = inventory("built-in user", true);
        let blocked = plan(
            &inv,
            0x0100000000001800,
            Storage::Card,
            Some(1 << 30),
            false,
        );
        assert!(!blocked.executable());
        assert_eq!(blocked.refusals[0].0, MoveRefusal::Unverified);
        assert!(!blocked.lab_verified);
        assert!(blocked.known_issue.as_deref().unwrap().contains("H1"));
        assert!(blocked.known_issue.as_deref().unwrap().contains("H2"));
        assert_eq!(
            blocked.records.len(),
            3,
            "the DLC id found its application; all parts move"
        );
        assert!(blocked.steps.iter().all(|s| !s.lab_verified));
        // With the explicit override the plan is allowed (experiments only).
        let allowed = plan(&inv, 0x0100000000001000, Storage::Card, Some(1 << 30), true);
        assert!(allowed.executable());
        assert!(allowed.known_issue.is_some(), "the warning stays");
    }

    #[test]
    fn already_there_unknown_and_too_big_are_refused_with_reasons() {
        let inv = inventory("sd card", false);
        assert_eq!(
            plan(&inv, 0x0100000000001000, Storage::Card, None, true).refusals[0].0,
            MoveRefusal::AlreadyThere
        );
        assert_eq!(
            plan(&inv, 0x1234, Storage::Console, None, true).refusals[0].0,
            MoveRefusal::NotInstalled
        );
        let big = plan(&inv, 0x0100000000001000, Storage::Console, Some(10), false);
        assert_eq!(big.refusals[0].0, MoveRefusal::NoSpace);
        let unknown = plan(&inv, 0x0100000000001000, Storage::Console, None, false);
        assert!(unknown.executable());
        assert!(unknown.warnings[0].contains("not checked"));
    }

    #[test]
    fn a_game_already_part_way_over_moves_only_the_parts_that_are_left() {
        let mut inv = inventory("built-in user", true);
        inv.apps[0].records[0].storage = "sd card".into(); // the base already flipped
        let plan = plan(&inv, 0x0100000000001000, Storage::Card, None, true);
        let moved: Vec<&str> = plan.records.iter().map(|r| r.kind).collect();
        assert_eq!(moved, vec!["patch", "add-on"]);
        assert_eq!(plan.bytes_to_copy, 350);
    }
}
