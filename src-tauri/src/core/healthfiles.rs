// ./src-tauri/src/core/healthfiles.rs
//! The health check of a card whose games live in the console's own storage (SysNAND): what can honestly be said from the card's own files.
//! Operational Notes: the console's registry of installed games is in its internal storage, which the app cannot read from the card, so this check
//! never compares files with "the console's list". It reads what the card itself proves (`core::sysnand`): every game file opens, every part a game's own
//! content list names is on the card, nothing on the card is named by no game, and there is room left. What cannot be known is listed as "could
//! not check" with what a person can do, never as a problem; only a part that is really missing or a file that really does not open says so.
//! Nothing here offers a fix: the app never changes games in the console's own storage (`core::cardgames`).
use super::cardgames::{GamesFacts, Why};
use super::cardhealth::{
    Finding, HealthReport, Severity, SpaceEntry, StorageSpace, TidyCounts, Unchecked,
};
use super::sysnand::{Problem, Scan};
use std::collections::BTreeMap;

fn gib(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / f64::from(1u32 << 30))
    } else {
        format!("{:.0} MB", bytes as f64 / f64::from(1u32 << 20))
    }
}

fn capped(mut list: Vec<String>) -> Vec<String> {
    let extra = list.len().saturating_sub(20);
    list.truncate(20);
    if extra > 0 {
        list.push(format!("... and {extra} more"));
    }
    list
}

/// What the check is given.
pub struct FilesHealthInputs<'a> {
    pub facts: &'a GamesFacts,
    /// The card's game files as read, or why they could not be.
    pub scan: Result<&'a Scan, (&'a Problem, Why)>,
    /// Total and free bytes of the card's memory-card partition, when measured.
    pub card_free: Option<(u64, u64)>,
    /// Application id -> name, for the lists (a game without a name is shown by its number).
    pub names: &'a BTreeMap<String, String>,
}

fn finding(
    code: &'static str,
    severity: Severity,
    title: impl Into<String>,
    what: impl Into<String>,
    safe: impl Into<String>,
    todo: impl Into<String>,
) -> Finding {
    Finding {
        code,
        severity,
        title: title.into(),
        what_happened: what.into(),
        still_safe: safe.into(),
        what_to_do: todo.into(),
        details: Vec::new(),
        bytes: None,
        safe_fix: false,
        count: None,
        fix_count: None,
        fix_kind: None,
        fix_ids: Vec::new(),
    }
}

fn passed(code: &'static str, title: &str, what: String) -> Finding {
    finding(
        code,
        Severity::Good,
        title,
        what,
        "Nothing was changed.",
        "Nothing to do.",
    )
}

/// Builds the report. Pure: the same for the GUI, the command line and the MCP server.
pub fn analyze(inputs: &FilesHealthInputs) -> HealthReport {
    let mut findings: Vec<Finding> = Vec::new();
    let mut unchecked: Vec<Unchecked> = Vec::new();
    let mut space_map: Vec<SpaceEntry> = Vec::new();
    let label_of = |id: &str| {
        inputs
            .names
            .get(id)
            .cloned()
            .unwrap_or_else(|| format!("game {id}"))
    };
    let mut games_bytes = inputs.facts.sysnand_bytes;

    match &inputs.scan {
        Err((_, why)) => {
            unchecked.push(Unchecked {
                code: "games_unreadable",
                title: "The games on the card".into(),
                what_happened: why.what_happened.clone(),
                still_safe: why.still_safe.clone(),
                what_to_do: why.what_to_do.clone(),
            });
        }
        Ok(scan) => {
            games_bytes = scan.total_bytes;
            let inventory = scan.inventory();
            // Parts the games' own content lists name that the card does not have: the game will not start.
            let damaged = scan.damaged_games();
            if !damaged.is_empty() {
                let mut f = finding(
                    "broken_games",
                    Severity::Problem,
                    "Some games are missing files",
                    format!(
                        "{} game(s) list a part that is not on the card, so they will not start.",
                        damaged.len()
                    ),
                    "Your saves live in the console and were not touched, and the files that are there were not changed.",
                    "Install the game again with the console's own installer from a copy you own.",
                );
                f.details = capped(
                    damaged
                        .iter()
                        .map(|(id, parts)| {
                            format!(
                                "{} is missing {} part(s)",
                                label_of(&format!("{id:016x}")),
                                parts.len()
                            )
                        })
                        .collect(),
                );
                f.count = Some(damaged.len());
                findings.push(f);
            } else {
                findings.push(passed(
                    "games_complete",
                    "Every game has its files",
                    if scan.need_newer_keys.is_empty() {
                        format!(
                            "All {} game(s) have every part their own list names.",
                            inventory.apps.len()
                        )
                    } else {
                        format!(
                            "All {} game(s) the app could read have every part their own list names.",
                            inventory.apps.len()
                        )
                    },
                ));
            }
            // Files that open but that nothing on the card names.
            if !scan.unreadable.is_empty() {
                let mut f = finding(
                    "unreadable_files",
                    Severity::Warning,
                    "Some game files could not be opened",
                    format!(
                        "{} game file(s) on the card could not be opened with this card's keys. They are damaged, or another console wrote them.",
                        scan.unreadable.len()
                    ),
                    "Nothing was changed, and the files that open are fine.",
                    "If a game will not start, install it again with the console's own installer.",
                );
                f.count = Some(scan.unreadable.len());
                findings.push(f);
            } else {
                findings.push(passed(
                    "files_open",
                    "Every game file opens",
                    format!(
                        "All {} game files on the card could be opened with this card's keys.",
                        scan.files.len()
                    ),
                ));
            }
            if !scan.unreferenced.is_empty() {
                let bytes: u64 = scan.unreferenced.iter().map(|(_, b)| *b).sum();
                let mut f = finding(
                    "unnamed_files",
                    Severity::Info,
                    "Files no game on the card names",
                    format!(
                        "{} file(s) using {} are not named by any game's own list on the card.",
                        scan.unreferenced.len(),
                        gib(bytes)
                    ),
                    "Nothing was changed. The console may still use them; its own list of games is in its storage, which this app cannot read.",
                    "Nothing to do. The console's Manage Software can tidy up what it does not need.",
                );
                f.bytes = Some(bytes);
                f.count = Some(scan.unreferenced.len());
                findings.push(f);
            } else if scan.need_newer_keys.is_empty() && scan.unreadable.is_empty() {
                findings.push(passed(
                    "no_unnamed_files",
                    "No stray game files",
                    "Every game file on the card belongs to a game.".into(),
                ));
            }
            if !scan.superseded.is_empty() {
                findings.push(finding(
                    "older_versions",
                    Severity::Info,
                    "Older versions are kept",
                    format!(
                        "The card also holds {} older version(s) of an update or extra.",
                        scan.superseded.len()
                    ),
                    "Nothing was changed.",
                    "Nothing to do. The console uses the newest version.",
                ));
            }
            if !scan.need_newer_keys.is_empty() {
                unchecked.push(Unchecked::new(
                    "games_need_newer_keys",
                    "Games whose list needs a newer key file",
                    format!(
                        "{} game list(s) on the card need a newer key file than this card has, so those games could not be named or checked.",
                        scan.need_newer_keys.len()
                    ),
                    "Dump the keys again with Lockpick_RCM on the console (after its latest update) and put the new prod.keys in the switch folder of the card.",
                ));
            }
            let without_game = scan.parts_without_game();
            if !without_game.is_empty() && scan.need_newer_keys.is_empty() {
                let mut f = finding(
                    "updates_without_game",
                    Severity::Warning,
                    "Updates and extras without their game",
                    format!(
                        "{} game(s) have an update or extra on the card but no game files.",
                        without_game.len()
                    ),
                    "Nothing was changed.",
                    "Install the game again with the console's own installer, or remove the extras in the console's Manage Software.",
                );
                f.count = Some(without_game.len());
                findings.push(f);
            }
            for app in &inventory.apps {
                let bytes: u64 = app
                    .records
                    .iter()
                    .flat_map(|r| r.contents.iter())
                    .map(|c| c.size)
                    .sum();
                let part = |kind: &str| {
                    app.records
                        .iter()
                        .filter(|r| r.kind == kind)
                        .flat_map(|r| r.contents.iter())
                        .map(|c| c.size)
                        .sum::<u64>()
                };
                space_map.push(SpaceEntry {
                    application_id: app.application_id.clone(),
                    storage: "memory card".into(),
                    base_bytes: part("application"),
                    update_bytes: part("patch"),
                    extra_content_bytes: part("add-on"),
                    total_bytes: bytes,
                    updates: app.records.iter().filter(|r| r.kind == "patch").count(),
                    extra_content: app.records.iter().filter(|r| r.kind == "add-on").count(),
                    launched: false,
                    last_played: 0,
                    launch_count: 0,
                });
            }
            space_map.sort_by_key(|e| std::cmp::Reverse(e.total_bytes));
        }
    }

    // What this check can never know from the card.
    unchecked.push(Unchecked::new(
        "console_list",
        "Whether the console still lists each game",
        "The console keeps its list of installed games in its own storage, which this app cannot read from the card, so the files were not compared with that list.",
        "Nothing to do. The console's Manage Software shows that list.",
    ));

    // The emuMMC next to the games, said once and only when it has nothing to do with them.
    if inputs.facts.emummc_usable && inputs.facts.emummc_nintendo_present == Some(false) {
        findings.push(finding(
            "emummc_unused",
            Severity::Info,
            "The emuMMC has no game folder on this card",
            "This card has an emuMMC, but the folder it would keep games in on the card is not there, so none of the games on the card belong to it. They belong to the console's own storage.",
            "Nothing was changed, and both the emuMMC and the games are as they were.",
            "Nothing to do if you only use the console's own storage.",
        ));
    }

    // Room left on the card.
    let mut storage = Vec::new();
    if let Some((total, free)) = inputs.card_free {
        storage.push(StorageSpace {
            storage: "memory card",
            total_bytes: Some(total),
            free_bytes: Some(free),
            games_bytes,
        });
        let pct = (free * 100).checked_div(total).unwrap_or(100);
        if pct < 5 {
            let mut f = finding(
                "low_space",
                Severity::Warning,
                "The memory card is almost full",
                format!("Only {} is free ({pct}%).", gib(free)),
                "Nothing was changed.",
                "Remove games you do not play in the console's Manage Software.",
            );
            f.bytes = Some(free);
            findings.push(f);
        } else {
            findings.push(passed(
                "enough_space",
                "There is room left",
                format!("{} of the memory card is free ({pct}%).", gib(free)),
            ));
        }
    }

    let worst = findings
        .iter()
        .map(|f| f.severity)
        .max()
        .unwrap_or(Severity::Good);
    let any_passed = findings.iter().any(|f| f.severity == Severity::Good);
    let (overall, headline) = match worst {
        Severity::Problem => (
            "problem",
            "Something needs a look. Your games are safe as they are.".to_string(),
        ),
        Severity::Warning => (
            "needs_attention",
            "Mostly fine. A few things deserve a look.".to_string(),
        ),
        _ if !any_passed => (
            "not_checked",
            "The app could not check the games on this card.".to_string(),
        ),
        _ => (
            "good",
            "Everything the app could check is fine.".to_string(),
        ),
    };
    HealthReport {
        overall,
        headline,
        findings,
        storage,
        space_map,
        suggestions: Vec::new(),
        safe_fixes: Default::default(),
        tidy: TidyCounts::default(),
        repairs: Vec::new(),
        not_checked: unchecked.iter().map(Unchecked::line).collect(),
        unchecked,
        games: Some(inputs.facts.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::cardgames::{Home, why_not};
    use crate::core::sysnand::{Listed, Part};

    fn facts() -> GamesFacts {
        let mut f = GamesFacts {
            home: Home::Sysnand,
            can_list: true,
            can_change: false,
            can_install: true,
            emummc_usable: true,
            emummc_nintendo_present: Some(false),
            emummc_problem: None,
            sysnand_files: 3,
            sysnand_bytes: 9000,
            why: None,
        };
        f.why = why_not(&f);
        f
    }

    fn scan() -> Scan {
        let mut scan = Scan::default();
        for (id, bytes) in [("a1", 5000u64), ("b1", 700), ("c1", 300)] {
            scan.files.insert(id.to_string(), bytes);
        }
        scan.total_bytes = 9000;
        scan.parts = vec![Part {
            title_id: 0x0100_0000_0000_a000,
            version: 0,
            meta_type: 0x80,
            application_id: 0x0100_0000_0000_a000,
            meta_id: "m1".into(),
            meta_bytes: 16384,
            contents: vec![
                Listed {
                    content_id: "a1".into(),
                    content_type: 1,
                    size: 5000,
                    present: true,
                },
                Listed {
                    content_id: "b1".into(),
                    content_type: 3,
                    size: 700,
                    present: true,
                },
            ],
        }];
        scan
    }

    #[test]
    fn a_card_that_reads_fine_passes_its_checks_and_lists_what_it_could_not_know() {
        let facts = facts();
        let mut scan = scan();
        scan.files.remove("c1");
        let names = BTreeMap::new();
        let report = analyze(&FilesHealthInputs {
            facts: &facts,
            scan: Ok(&scan),
            card_free: Some((1000, 500)),
            names: &names,
        });
        assert_eq!(
            report.overall,
            "good",
            "{:?}",
            report.findings.iter().map(|f| f.code).collect::<Vec<_>>()
        );
        let good: Vec<&str> = report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Good)
            .map(|f| f.code)
            .collect();
        assert!(
            good.contains(&"games_complete")
                && good.contains(&"files_open")
                && good.contains(&"enough_space"),
            "{good:?}"
        );
        assert!(
            report
                .findings
                .iter()
                .all(|f| f.severity < Severity::Problem)
        );
        assert!(report.unchecked.iter().any(|u| u.code == "console_list"));
        assert!(report.findings.iter().any(|f| f.code == "emummc_unused"));
        assert!(
            report.safe_fixes.is_empty()
                && report.suggestions.is_empty()
                && report.repairs.is_empty()
        );
        assert_eq!(report.space_map.len(), 1);
        assert_eq!(report.games.as_ref().unwrap().home, Home::Sysnand);
    }

    #[test]
    fn a_missing_part_is_a_problem_and_an_unopenable_list_is_never() {
        let facts = facts();
        let mut broken = scan();
        broken.parts[0].contents.push(Listed {
            content_id: "gone".into(),
            content_type: 2,
            size: 10,
            present: false,
        });
        let names = BTreeMap::new();
        let report = analyze(&FilesHealthInputs {
            facts: &facts,
            scan: Ok(&broken),
            card_free: None,
            names: &names,
        });
        assert_eq!(report.overall, "problem");
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "broken_games" && f.severity == Severity::Problem)
        );
        // The keys do not open the files: nothing is known to be wrong, so nothing is a problem.
        let problem = Problem::SeedDoesNotOpen;
        let why = crate::core::api::sysnand_problem_words(&problem);
        let report = analyze(&FilesHealthInputs {
            facts: &facts,
            scan: Err((&problem, why)),
            card_free: Some((1000, 500)),
            names: &names,
        });
        assert_ne!(report.overall, "problem");
        assert!(
            report
                .findings
                .iter()
                .all(|f| f.severity <= Severity::Info || f.severity == Severity::Good)
        );
        let unchecked: Vec<&str> = report.unchecked.iter().map(|u| u.code).collect();
        assert!(unchecked.contains(&"games_unreadable"), "{unchecked:?}");
    }

    #[test]
    fn a_list_that_needs_a_newer_key_is_could_not_check_not_a_problem() {
        let facts = facts();
        let mut s = scan();
        s.need_newer_keys.push("meta1".into());
        let names = BTreeMap::new();
        let report = analyze(&FilesHealthInputs {
            facts: &facts,
            scan: Ok(&s),
            card_free: None,
            names: &names,
        });
        assert_ne!(report.overall, "problem");
        assert!(
            report
                .unchecked
                .iter()
                .any(|u| u.code == "games_need_newer_keys")
        );
        // What could be read is still checked and passes; what could not is said once, apart.
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "games_complete" && f.what_happened.contains("could read"))
        );
    }
}
