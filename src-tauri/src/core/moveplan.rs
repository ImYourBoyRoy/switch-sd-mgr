// ./src-tauri/src/core/moveplan.rs
//! Read-only plan of a move between console storage and the memory card.
//! Operational Notes: this models, per record, the steps the console performs when it moves a game
//! (docs/FORMATS.md 'Lab round 7' and the move sections after it): copy the content to the
//! destination, add the destination's content list entry, flip the storage id in the ns record,
//! delete the source content, remove the source's content list entry; then, for the application,
//! clear the update-information field of the record header and set the menu entry's flag word to
//! 0xf. `core/mover.rs` executes exactly these steps. They were observed on a console for a base-only
//! application (memory card -> console storage) and for applications with an update and extra
//! content (console storage -> memory card, installed by this tool after the two fixes of the
//! content list entries and the folder layout); the reverse move of an application with several
//! records uses the same steps. A game that is already part way over (an interrupted move) plans
//! only the parts that are left; leftovers of parts that already flipped are finished by `move`
//! itself or by `move-repair`. Nothing here writes.
use super::cardhealth::Storage;
use super::sdstorage::NAX0_HEADER;
use super::titles::{Inventory, Record};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MoveRefusal {
    NotInstalled,
    AlreadyThere,
    /// A part of the game is recorded somewhere else (a game card, system storage).
    UnsupportedStorage,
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
    /// Plain content bytes to write on the destination (a file shared by two records counts once).
    pub bytes_to_copy: u64,
    /// Every step mirrors what a console does (see the module notes).
    pub lab_verified: bool,
}

impl MovePlan {
    /// True when nothing prevents the move.
    pub fn executable(&self) -> bool {
        self.refusals.is_empty() && !self.records.is_empty()
    }
}

fn storage_of(record: &Record) -> Option<Storage> {
    match record.storage.as_str() {
        "sd card" => Some(Storage::Card),
        "built-in user" => Some(Storage::Console),
        _ => None,
    }
}

fn name(storage: Storage) -> &'static str {
    match storage {
        Storage::Console => "console storage",
        Storage::Card => "memory card",
    }
}

/// Plans moving the application that owns `title_id` (its base, update or extra content) to `to`.
/// `free_bytes` is the free space of the destination when known.
pub fn plan(
    inventory: &Inventory,
    title_id: u64,
    to: Storage,
    free_bytes: Option<u64>,
) -> MovePlan {
    let mut plan = MovePlan {
        application_id: None,
        to: name(to),
        records: Vec::new(),
        steps: Vec::new(),
        refusals: Vec::new(),
        warnings: Vec::new(),
        bytes_to_copy: 0,
        lab_verified: true,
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
    if app.is_archived() {
        plan.refusals.push((
            MoveRefusal::NotInstalled,
            format!(
                "{} is archived: the console keeps its entry but the game's files are gone, so there is nothing to move",
                app.application_id
            ),
        ));
        return plan;
    }
    if let Some(elsewhere) = app.records.iter().find(|r| storage_of(r).is_none()) {
        plan.refusals.push((
            MoveRefusal::UnsupportedStorage,
            format!(
                "{} is stored on '{}', which a move does not handle",
                elsewhere.title_id, elsewhere.storage
            ),
        ));
        return plan;
    }
    let moving: Vec<&Record> = app
        .records
        .iter()
        .filter(|r| storage_of(r) != Some(to))
        .collect();
    if moving.is_empty() {
        plan.refusals.push((
            MoveRefusal::AlreadyThere,
            format!("this game is already on the {}", name(to)),
        ));
        return plan;
    }
    let mut counted = HashSet::new();
    let mut new_files = 0u64;
    for record in &moving {
        let bytes: u64 = record.contents.iter().map(|c| c.size).sum();
        for c in &record.contents {
            if counted.insert(c.content_id.clone()) {
                plan.bytes_to_copy += c.size;
                new_files += 1;
            }
        }
        plan.records.push(RecordMove {
            title_id: record.title_id.clone(),
            kind: record.kind,
            version: record.version,
            from: name(storage_of(record).unwrap_or(Storage::Console)),
            bytes,
            files: record.contents.len(),
        });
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
        let (src, dst) = (
            name(storage_of(record).unwrap_or(Storage::Console)),
            name(to),
        );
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
    if let Some(free) = free_bytes {
        // Each file on the memory card also costs its encryption header.
        let needed = plan.bytes_to_copy
            + if to == Storage::Card {
                new_files * NAX0_HEADER as u64
            } else {
                0
            };
        if needed > free {
            plan.refusals.push((
                MoveRefusal::NoSpace,
                format!(
                    "{needed} bytes are needed on the {} but only {free} are free",
                    name(to)
                ),
            ));
        }
    } else {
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
    fn a_base_only_game_moving_from_the_card_to_the_console_plans_every_step() {
        let plan = plan(
            &inventory("sd card", false),
            0x0100000000001000,
            Storage::Console,
            Some(10_000),
        );
        assert!(plan.executable(), "{:?}", plan.refusals);
        assert!(plan.lab_verified);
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
    fn a_game_with_an_update_and_extra_content_moves_every_part_in_both_directions() {
        for (storage, to, from_name) in [
            ("built-in user", Storage::Card, "console storage"),
            ("sd card", Storage::Console, "memory card"),
        ] {
            let inv = inventory(storage, true);
            // The id of the extra content finds its application; all three parts move.
            let plan = plan(&inv, 0x0100000000002001, to, Some(1 << 30));
            assert!(plan.executable(), "{:?}", plan.refusals);
            assert!(plan.lab_verified && plan.steps.iter().all(|s| s.lab_verified));
            assert_eq!(plan.records.len(), 3);
            assert!(plan.records.iter().all(|r| r.from == from_name));
            assert_eq!(plan.steps.len(), 3 * 5 + 2);
            assert_eq!(plan.bytes_to_copy, 1350);
        }
    }

    #[test]
    fn already_there_unknown_elsewhere_and_too_big_are_refused_with_reasons() {
        let inv = inventory("sd card", false);
        assert_eq!(
            plan(&inv, 0x0100000000001000, Storage::Card, None).refusals[0].0,
            MoveRefusal::AlreadyThere
        );
        assert_eq!(
            plan(&inv, 0x1234, Storage::Console, None).refusals[0].0,
            MoveRefusal::NotInstalled
        );
        let big = plan(&inv, 0x0100000000001000, Storage::Console, Some(10));
        assert_eq!(big.refusals[0].0, MoveRefusal::NoSpace);
        let unknown = plan(&inv, 0x0100000000001000, Storage::Console, None);
        assert!(unknown.executable());
        assert!(unknown.warnings[0].contains("not checked"));
        let mut card = inventory("built-in user", true);
        card.apps[0].records[1].storage = "game card".into();
        let refused = plan(&card, 0x0100000000001000, Storage::Card, None);
        assert_eq!(refused.refusals[0].0, MoveRefusal::UnsupportedStorage);
        assert!(!refused.executable());
    }

    #[test]
    fn the_card_needs_room_for_each_files_encryption_header_too() {
        let inv = inventory("built-in user", false);
        // 1000 bytes of content plus one 0x4000-byte header.
        let tight = plan(&inv, 0x0100000000001000, Storage::Card, Some(1000));
        assert_eq!(tight.refusals[0].0, MoveRefusal::NoSpace);
        let enough = plan(&inv, 0x0100000000001000, Storage::Card, Some(1000 + 0x4000));
        assert!(enough.executable(), "{:?}", enough.refusals);
        // The console needs no header.
        let console = plan(
            &inventory("sd card", false),
            0x0100000000001000,
            Storage::Console,
            Some(1000),
        );
        assert!(console.executable());
    }

    #[test]
    fn a_game_already_part_way_over_moves_only_the_parts_that_are_left() {
        let mut inv = inventory("built-in user", true);
        inv.apps[0].records[0].storage = "sd card".into(); // the base already flipped
        let plan = plan(&inv, 0x0100000000001000, Storage::Card, None);
        let moved: Vec<&str> = plan.records.iter().map(|r| r.kind).collect();
        assert_eq!(moved, vec!["patch", "add-on"]);
        assert_eq!(plan.bytes_to_copy, 350);
    }

    #[test]
    fn a_file_two_parts_share_is_counted_once() {
        let mut inv = inventory("built-in user", true);
        inv.apps[0].records[2].contents[0].content_id = "c0100000000001800".into();
        let plan = plan(&inv, 0x0100000000001000, Storage::Card, None);
        assert_eq!(plan.bytes_to_copy, 1000 + 300);
    }
}
