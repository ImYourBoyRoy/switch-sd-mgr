// ./src-tauri/src/core/uninstallplan.rs
//! Read-only uninstall planning: what removing a game, an update or DLC from an emuMMC touches.
//! Operational Notes: pure logic over the `Inventory` (core/titles.rs); nothing is written. The
//! plan names every record, ticket and content file to remove and every content file that must be
//! KEPT because another installed title still registers it. Steps whose exact on-console behaviour
//! is not yet confirmed by an uninstall lab are marked `lab_verified: false`; the write path must
//! not run them against a real card until the labs confirm them (docs/FORMATS.md).
use super::titles::{App, Inventory, Record};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum UninstallRefusal {
    /// No installed record has that title id.
    NotInstalled,
    /// The content lives on the SD card and the SD side is not available.
    SdStorage,
    /// The record is not a game, an update or add-on content.
    NotAGame,
}

#[derive(Debug, Clone, Serialize)]
pub struct UninstallStep {
    pub description: String,
    /// True when the step mirrors something observed on a real console; false when it is the
    /// planned inverse of an install that no lab has confirmed yet.
    pub lab_verified: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RemovedRecord {
    pub title_id: String,
    pub version: u32,
    pub kind: &'static str,
    pub ticket_rights_id: Option<String>,
    /// Content files this record owns that nothing else uses (deleted).
    pub content_to_delete: Vec<String>,
    /// Content files kept because another installed record still lists them.
    pub content_kept: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UninstallPlan {
    pub application_id: Option<String>,
    pub removes: Vec<RemovedRecord>,
    /// The whole application disappears (ns record file, index entry, version lists).
    pub removes_application: bool,
    /// The application is archived (the console keeps its entry but no content): the removal only
    /// takes the leftover entry away (ns record file and index entry). No content, no content
    /// database entry, no ticket and no save data is touched, and there is nothing to export.
    pub archived: bool,
    pub steps: Vec<UninstallStep>,
    pub refusals: Vec<(UninstallRefusal, String)>,
    pub warnings: Vec<String>,
}

impl UninstallPlan {
    pub fn executable(&self) -> bool {
        self.refusals.is_empty() && !self.removes.is_empty()
    }
}

pub struct UninstallOptions {
    /// Keep the tickets of the removed titles in ES. The console and DBI keep them when content is
    /// deleted (lab round 6), so this is the default; set false to also remove them.
    pub keep_tickets: bool,
    /// Removing a base game also removes its update and every add-on (otherwise a base with
    /// dependants is refused as a warning-only plan that leaves them orphaned).
    pub cascade: bool,
}

impl Default for UninstallOptions {
    fn default() -> Self {
        Self {
            keep_tickets: true,
            cascade: true,
        }
    }
}

fn find(inv: &Inventory, title_id: u64) -> Option<(&App, &Record)> {
    inv.apps.iter().find_map(|app| {
        app.records
            .iter()
            .find(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(title_id))
            .map(|r| (app, r))
    })
}

/// Plans the removal of one title. Removing an application removes the whole application
/// (its update and add-ons) when `cascade` is on.
pub fn plan(inv: &Inventory, title_id: u64, options: &UninstallOptions) -> UninstallPlan {
    plan_for(inv, title_id, options, false)
}

/// Like `plan`, but content stored on the SD card is planned (and not refused) when the SD card is
/// available to the caller (`sd_available`).
pub fn plan_for(
    inv: &Inventory,
    title_id: u64,
    options: &UninstallOptions,
    sd_available: bool,
) -> UninstallPlan {
    let mut plan = UninstallPlan::default();
    let Some((app, record)) = find(inv, title_id) else {
        plan.refusals.push((
            UninstallRefusal::NotInstalled,
            format!("{title_id:016x} is not installed"),
        ));
        return plan;
    };
    plan.application_id = Some(app.application_id.clone());
    if !matches!(record.kind, "application" | "patch" | "add-on") {
        plan.refusals.push((
            UninstallRefusal::NotAGame,
            format!("{} is not a game, update or add-on", record.title_id),
        ));
        return plan;
    }
    let removing: Vec<&Record> = if record.kind == "application" && options.cascade {
        app.records.iter().collect()
    } else {
        vec![record]
    };
    if removing
        .iter()
        .any(|r| r.storage != "built-in user" && !(sd_available && r.storage == "sd card"))
    {
        plan.refusals.push((
            UninstallRefusal::SdStorage,
            "some of this content is stored on the SD card, which this plan cannot reach yet"
                .into(),
        ));
    }
    let removing_ids: BTreeSet<&str> = removing.iter().map(|r| r.title_id.as_str()).collect();
    // Content still used by records that stay.
    let mut still_used: BTreeMap<&str, &str> = BTreeMap::new();
    for a in &inv.apps {
        for r in &a.records {
            if !removing_ids.contains(r.title_id.as_str()) {
                for c in &r.contents {
                    still_used.insert(c.content_id.as_str(), r.title_id.as_str());
                }
            }
        }
    }
    for r in &removing {
        let (kept, delete): (Vec<_>, Vec<_>) = r
            .contents
            .iter()
            .partition(|c| still_used.contains_key(c.content_id.as_str()));
        plan.removes.push(RemovedRecord {
            title_id: r.title_id.clone(),
            version: r.version,
            kind: r.kind,
            ticket_rights_id: if options.keep_tickets {
                None
            } else {
                r.ticket.as_ref().map(|t| t.rights_id.clone())
            },
            content_to_delete: delete.iter().map(|c| c.content_id.clone()).collect(),
            content_kept: kept.iter().map(|c| c.content_id.clone()).collect(),
        });
    }
    plan.removes_application =
        record.kind == "application" && options.cascade || app.records.len() == removing.len();
    if plan.removes_application && app.is_archived() {
        // One whole-entry removal, not the stepwise cascade: with no content there is nothing for
        // the steps to do, and a game with many add-ons would need hundreds of them.
        plan.archived = true;
        for removed in &mut plan.removes {
            removed.ticket_rights_id = None;
        }
        let step = |description: &str| UninstallStep {
            description: description.into(),
            lab_verified: true,
        };
        plan.steps.push(step(
            "delete the application's ns record file and its index entry (header counter +3), exactly the whole-application step of the uninstall labs; this game has no files and no content-database entry, so there is nothing else to delete",
        ));
        plan.steps.push(step(
            "leave the content databases, the version list (0180), the required versions (0045), the tickets and the save data untouched",
        ));
        plan.steps.push(step(
            "leave the application-view cache alone (it is keyed by application, version and language)",
        ));
        return plan;
    }
    if record.kind == "application" && !options.cascade && app.records.len() > 1 {
        plan.warnings.push(
            "the base game is removed but its update and add-ons stay: they will not show up without it"
                .into(),
        );
    }

    let step = |description: &str, verified: bool| UninstallStep {
        description: description.into(),
        lab_verified: verified,
    };
    // Confirmed by the uninstall labs: a DLC, an update and a base-only application stored on NAND
    // (labs 1, 2 and 4) and a base-only application on the SD card (lab 3). A cascade is applied as
    // the sequence of those steps (add-ons, updates, then the base), so it is confirmed when each
    // removed record is of a confirmed kind and storage. An add-on or update stored on the SD card
    // is not confirmed.
    let confirmed = |r: &&Record| {
        r.storage == "built-in user"
            || (r.storage == "sd card" && r.kind == "application" && plan.removes_application)
    };
    let all_sd = removing.iter().all(|r| r.storage == "sd card");
    let content_verified = removing.iter().all(confirmed);
    let database = if all_sd {
        "remove the title(s) from the SD card's content database"
    } else {
        "remove the title(s) from the content meta database"
    };
    plan.steps.push(step(database, content_verified));
    plan.steps.push(step(
        if all_sd {
            "delete the encrypted content files no other title uses from the SD card"
        } else {
            "delete the content files no other title uses from the USER partition"
        },
        content_verified,
    ));
    if plan.removes_application {
        plan.steps.push(step(
            if removing.len() > 1 {
                "remove the application step by step as the labs did it: each add-on, then each update (ns record, index entry moved to position 1 with event 3, required version lowered), then the base (record file and index entry deleted, header counter +3)"
            } else {
                "delete the application's ns record file and its index entry (header counter +3); required versions stay"
            },
            content_verified,
        ));
    } else {
        plan.steps.push(step(
            "remove the storage record(s) from the ns record (header and play statistics kept, time stamped, counter byte reset to 1), move the index entry behind the launched application with event 3, set the required version to the highest remaining update",
            true,
        ));
    }
    plan.steps.push(step(
        "leave the version list (0180) untouched (removals never change it)",
        true,
    ));
    if plan.removes.iter().any(|r| r.ticket_rights_id.is_some()) {
        plan.steps.push(step(
            "remove the tickets from ES (shift the later slots down and move the end marker)",
            false,
        ));
    } else {
        plan.steps.push(step(
            "keep the tickets in ES (the console keeps them when content is deleted)",
            true,
        ));
    }
    plan.steps.push(step(
        "leave the application-view cache alone (it is keyed by application, version and language)",
        true,
    ));
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::titles::{ContentRef, Ticket};

    fn record(
        id: &str,
        kind: &'static str,
        version: u32,
        contents: &[&str],
        ticket: bool,
    ) -> Record {
        Record {
            title_id: id.into(),
            version,
            kind,
            storage: "built-in user".into(),
            in_content_db: Some(true),
            contents: contents
                .iter()
                .map(|c| ContentRef {
                    content_id: (*c).into(),
                    size: 10,
                    content_type: 1,
                })
                .collect(),
            ticket: ticket.then(|| Ticket {
                slot: 1,
                rights_id: format!("{id}0000000000000004"),
                key_type: "common",
                master_key_revision: 4,
                issuer: String::new(),
                signature_type: 0x10004,
            }),
        }
    }

    fn inventory() -> Inventory {
        Inventory {
            apps: vec![App {
                application_id: "01005d100807a000".into(),
                registered_at: 1,
                listed_version: Some(65536),
                required_version: Some(65536),
                records: vec![
                    record(
                        "01005d100807a000",
                        "application",
                        0,
                        &["aa", "shared"],
                        true,
                    ),
                    record("01005d100807a800", "patch", 65536, &["bb", "shared"], true),
                    record("01005d100807b001", "add-on", 0, &["cc"], true),
                ],
            }],
            ..Inventory::default()
        }
    }

    #[test]
    fn removing_a_dlc_touches_only_its_own_content_and_keeps_the_ticket_by_default() {
        let plan = plan(
            &inventory(),
            0x01005d100807b001,
            &UninstallOptions::default(),
        );
        assert!(plan.executable());
        assert!(!plan.removes_application);
        assert_eq!(plan.removes.len(), 1);
        assert_eq!(plan.removes[0].content_to_delete, vec!["cc"]);
        assert!(
            plan.removes[0].ticket_rights_id.is_none(),
            "the console keeps tickets when content is deleted"
        );
        let with_tickets = super::plan(
            &inventory(),
            0x01005d100807b001,
            &UninstallOptions {
                keep_tickets: false,
                cascade: true,
            },
        );
        assert!(with_tickets.removes[0].ticket_rights_id.is_some());
    }

    #[test]
    fn removing_a_patch_keeps_content_the_base_still_uses() {
        let plan = plan(
            &inventory(),
            0x01005d100807a800,
            &UninstallOptions::default(),
        );
        assert_eq!(plan.removes[0].content_to_delete, vec!["bb"]);
        assert_eq!(plan.removes[0].content_kept, vec!["shared"]);
        assert!(!plan.removes_application);
    }

    #[test]
    fn removing_the_base_cascades_to_everything_and_frees_shared_content() {
        let plan = plan(
            &inventory(),
            0x01005d100807a000,
            &UninstallOptions::default(),
        );
        assert!(plan.removes_application);
        assert_eq!(plan.removes.len(), 3);
        let deleted: Vec<&String> = plan
            .removes
            .iter()
            .flat_map(|r| &r.content_to_delete)
            .collect();
        assert!(deleted.iter().any(|c| *c == "shared"));
        assert!(plan.removes.iter().all(|r| r.content_kept.is_empty()));
        // The cascade is applied as the sequence of steps the labs proved (add-on, update, base),
        // so on NAND every step is confirmed.
        assert!(
            plan.steps.iter().all(|s| s.lab_verified),
            "{:?}",
            plan.steps
        );
        assert!(
            plan.steps
                .iter()
                .any(|s| s.description.contains("step by step"))
        );
    }

    #[test]
    fn labs_one_and_two_confirm_removing_a_dlc_or_an_update_of_a_nand_game() {
        for title in [0x01005d100807b001, 0x01005d100807a800] {
            let plan = plan(&inventory(), title, &UninstallOptions::default());
            assert!(!plan.removes_application);
            assert!(
                plan.steps.iter().all(|s| s.lab_verified),
                "{:?}",
                plan.steps
                    .iter()
                    .filter(|s| !s.lab_verified)
                    .collect::<Vec<_>>()
            );
        }
        // Removing the tickets as well was never observed.
        let with_tickets = plan(
            &inventory(),
            0x01005d100807b001,
            &UninstallOptions {
                keep_tickets: false,
                cascade: true,
            },
        );
        assert!(with_tickets.steps.iter().any(|s| !s.lab_verified));
    }

    #[test]
    fn labs_three_and_four_confirm_deleting_a_base_only_application() {
        for storage in ["sd card", "built-in user"] {
            let mut inv = inventory();
            inv.apps[0].records.truncate(1);
            inv.apps[0].records[0].storage = storage.into();
            let plan = plan_for(&inv, 0x01005d100807a000, &UninstallOptions::default(), true);
            assert!(plan.removes_application);
            assert!(
                plan.steps.iter().all(|s| s.lab_verified),
                "{storage}: {:?}",
                plan.steps
            );
        }
        // A cascade on the SD card includes an update and an add-on stored on the SD card, and
        // those removals were never observed: it stays flagged, like an add-on on its own.
        let mut inv = inventory();
        for r in &mut inv.apps[0].records {
            r.storage = "sd card".into();
        }
        let whole = plan_for(&inv, 0x01005d100807a000, &UninstallOptions::default(), true);
        assert!(whole.steps.iter().any(|s| !s.lab_verified));
        let dlc = plan_for(&inv, 0x01005d100807b001, &UninstallOptions::default(), true);
        assert!(dlc.steps.iter().any(|s| !s.lab_verified));
    }

    #[test]
    fn without_cascade_the_base_alone_is_removed_with_a_warning() {
        let options = UninstallOptions {
            cascade: false,
            keep_tickets: true,
        };
        let plan = plan(&inventory(), 0x01005d100807a000, &options);
        assert_eq!(plan.removes.len(), 1);
        assert!(
            plan.removes[0].ticket_rights_id.is_none(),
            "tickets are kept"
        );
        assert_eq!(plan.removes[0].content_kept, vec!["shared"]);
        assert!(!plan.warnings.is_empty());
    }

    #[test]
    fn unknown_titles_and_sd_stored_content_are_refused() {
        let missing = plan(&inventory(), 0x1234, &UninstallOptions::default());
        assert_eq!(missing.refusals[0].0, UninstallRefusal::NotInstalled);
        assert!(!missing.executable());
        let mut inv = inventory();
        inv.apps[0].records[0].storage = "sd card".into();
        let sd = plan(&inv, 0x01005d100807a000, &UninstallOptions::default());
        assert_eq!(sd.refusals[0].0, UninstallRefusal::SdStorage);
    }

    #[test]
    fn sd_stored_content_is_planned_when_the_sd_card_is_available() {
        let mut inv = inventory();
        for r in &mut inv.apps[0].records {
            r.storage = "sd card".into();
        }
        let plan = plan_for(&inv, 0x01005d100807a000, &UninstallOptions::default(), true);
        assert!(plan.executable(), "{:?}", plan.refusals);
        assert_eq!(plan.removes.len(), 3);
        let refused = plan_for(
            &inv,
            0x01005d100807a000,
            &UninstallOptions::default(),
            false,
        );
        assert_eq!(refused.refusals[0].0, UninstallRefusal::SdStorage);
    }

    fn archived_inventory() -> Inventory {
        let mut inv = inventory();
        for r in &mut inv.apps[0].records {
            r.storage = "sd card".into();
            r.contents.clear();
            r.in_content_db = Some(false);
        }
        inv
    }

    #[test]
    fn an_archived_game_is_cleaned_up_as_one_leftover_entry() {
        let inv = archived_inventory();
        assert!(inv.apps[0].is_archived());
        let plan = plan_for(&inv, 0x01005d100807a000, &UninstallOptions::default(), true);
        assert!(plan.executable(), "{:?}", plan.refusals);
        assert!(plan.archived && plan.removes_application);
        // Every record goes with the entry, but nothing is deleted from storage and no ticket is touched.
        assert_eq!(plan.removes.len(), 3);
        assert!(plan.removes.iter().all(|r| r.content_to_delete.is_empty()
            && r.content_kept.is_empty()
            && r.ticket_rights_id.is_none()));
        // Tickets stay even when the caller asked to remove them: nothing proves that step.
        let asked = plan_for(
            &inv,
            0x01005d100807a000,
            &UninstallOptions {
                keep_tickets: false,
                cascade: true,
            },
            true,
        );
        assert!(asked.removes.iter().all(|r| r.ticket_rights_id.is_none()));
        assert!(plan.steps.iter().all(|s| s.lab_verified));
        assert!(
            plan.steps
                .iter()
                .any(|s| s.description.contains("save data"))
        );
        // It still needs the memory card, because the records say the game was stored there.
        let without_card = plan_for(
            &inv,
            0x01005d100807a000,
            &UninstallOptions::default(),
            false,
        );
        assert_eq!(without_card.refusals[0].0, UninstallRefusal::SdStorage);
    }

    #[test]
    fn a_game_that_only_lost_some_files_is_not_planned_as_archived() {
        let mut inv = archived_inventory();
        // The base is listed again (it has content): a real installation with a missing update.
        inv.apps[0].records[0].in_content_db = Some(true);
        inv.apps[0].records[0].contents = vec![ContentRef {
            content_id: "aa".into(),
            size: 10,
            content_type: 1,
        }];
        assert!(!inv.apps[0].is_archived());
        let plan = plan_for(&inv, 0x01005d100807a000, &UninstallOptions::default(), true);
        assert!(!plan.archived);
        // Removing only the hollow update is the normal partial removal, never the archived one.
        let update = plan_for(&inv, 0x01005d100807a800, &UninstallOptions::default(), true);
        assert!(!update.archived);
    }

    #[test]
    fn a_leftover_update_entry_is_planned_as_a_partial_removal_that_stays_unproven_on_the_memory_card()
     {
        // Base with content on the console, update recorded on the memory card with nothing behind it.
        let mut inv = inventory();
        inv.apps[0].records.truncate(2);
        let update = &mut inv.apps[0].records[1];
        update.storage = "sd card".into();
        update.contents.clear();
        update.in_content_db = Some(false);
        assert!(!inv.apps[0].is_archived());
        let plan = plan_for(&inv, 0x01005d100807a800, &UninstallOptions::default(), true);
        assert!(plan.executable(), "{:?}", plan.refusals);
        // Only that record goes: the game and its ticket stay, and it is not the archived whole-entry removal.
        assert!(!plan.archived && !plan.removes_application);
        assert_eq!(plan.removes.len(), 1);
        assert!(plan.removes[0].content_to_delete.is_empty());
        // No lab removed an update stored on the memory card, so the plan says it is unproven (the writer
        // refuses to run it until a lab confirms it).
        assert!(plan.steps.iter().any(|s| !s.lab_verified));
    }
}
