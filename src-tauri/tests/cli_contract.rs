// ./src-tauri/tests/cli_contract.rs
//! The command-line contract, checked on the real binary: exit codes (0 done, 1 a problem was found or the
//! command could not do it, 2 wrong arguments) and the three-part error (what happened, what is still safe,
//! what to do) on commands of every age, including the older ones.
//! Nothing here writes a card or installs anything: every case uses a path that does not exist, a throwaway
//! temporary folder or a read-only status command. `helper-install` is deliberately not run here (a test run
//! as root would install it for real).
#![allow(clippy::pedantic)]
use std::path::PathBuf;
use std::process::{Command, Output};

fn program() -> Command {
    Command::new(env!("CARGO_BIN_EXE_switch-sd-mgr"))
}

fn run(args: &[&str]) -> Output {
    program().args(args).output().expect("the program starts")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ssm-cli-contract-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

fn assert_three_parts(output: &Output) -> String {
    let stderr = text(&output.stderr);
    for part in ["[ERROR] ", "[SAFE] ", "[NEXT] "] {
        assert!(stderr.contains(part), "missing {part:?} in: {stderr}");
    }
    stderr
}

#[test]
fn done_is_0_and_the_version_line_names_the_program() {
    let out = run(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out.stdout).starts_with("switch-sd-manager "));
}

#[test]
fn wrong_arguments_exit_2_for_old_and_new_commands_alike() {
    for args in [
        vec!["no-such-command"],
        vec!["delta-info"],
        vec!["nand-info", "--no-such-flag"],
        vec!["image-verify", "only-the-image"],
        vec!["helper-status", "--no-such-flag"],
    ] {
        let out = run(&args);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
}

#[test]
fn a_problem_in_an_older_command_exits_1_with_a_specific_three_part_error() {
    let dir = scratch("old");
    let missing = dir.join("missing.delta");
    let out = run(&["delta-info", &missing.display().to_string()]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = assert_three_parts(&out);
    // Not the generic text: it is the "file or card not found" advice.
    assert!(stderr.contains("card:LABEL"), "{stderr}");
    assert!(
        !stderr.contains("The step that failed changed nothing"),
        "{stderr}"
    );

    let out = run(&["device-hash", &dir.join("nothing").display().to_string()]);
    assert_eq!(out.status.code(), Some(1));
    assert_three_parts(&out);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_card_commands_work_from_any_folder_and_refuse_with_three_parts_and_json() {
    let dir = scratch("card");
    let missing = dir.join("missing.delta").display().to_string();
    // delta-apply needs no workspace; with a delta that does not exist it refuses before anything else.
    let out = program()
        .current_dir(&dir)
        .args(["delta-apply", &missing, "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_three_parts(&out);
    let out = program()
        .current_dir(&dir)
        .args(["--json", "delta-apply", &missing, "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON on stdout");
    assert_eq!(json["status"], "error");
    for key in ["code", "message", "still_safe", "what_to_do"] {
        assert!(json.get(key).is_some(), "{key} in {json}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_elevated_entry_point_refuses_without_the_confirmation_and_with_a_missing_delta() {
    let dir = scratch("elevated");
    let missing = dir.join("missing.delta").display().to_string();
    // Without --confirmed (or --dry-run) it is an internal step used wrongly: usage error.
    let out = run(&[
        "elevated-apply",
        "--delta",
        &missing,
        "--card",
        "SWITCHTEST",
    ]);
    assert_eq!(out.status.code(), Some(2));
    // Confirmed but with nothing to apply: it ran its gates and refused. The exit code is not 1,
    // which sudo itself uses when it needs a password, so the caller can tell the two apart.
    let out = run(&[
        "elevated-apply",
        "--delta",
        &missing,
        "--card",
        "SWITCHTEST",
        "--confirmed",
    ]);
    assert_eq!(out.status.code(), Some(10), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("REFUSED"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn helper_status_needs_no_rights_and_says_how_a_write_will_be_authorised() {
    let out = run(&["helper-status", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON on stdout");
    for key in [
        "platform_supported",
        "method",
        "ready",
        "helper_installed",
        "helper_state",
        "helper_protocol",
        "helper_verbs",
        "protocol_needed",
        "reinstall_reason",
        "setup_command",
        "note",
    ] {
        assert!(json.get(key).is_some(), "{key} in {json}");
    }
    // The staleness rule is the protocol: there is no byte or build comparison any more.
    assert!(json.get("helper_up_to_date").is_none(), "{json}");
    assert!(
        [
            "not_applicable",
            "not_installed",
            "current",
            "needs_reinstall"
        ]
        .contains(&json["helper_state"].as_str().unwrap_or("")),
        "{json}"
    );
    assert!(json["protocol_needed"].as_u64().unwrap_or(0) >= 1, "{json}");
    // `needs_reinstall` always carries its reason in plain words, and nothing else does.
    assert_eq!(
        json["helper_state"] == "needs_reinstall",
        json["reinstall_reason"].is_string(),
        "{json}"
    );
    let plain = run(&["helper-status"]);
    assert_eq!(plain.status.code(), Some(0));
    assert!(!text(&plain.stdout).trim().is_empty());
}

#[test]
fn helper_protocol_reports_the_number_and_the_exact_entry_points_without_rights() {
    let out = run(&["helper-protocol", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON on stdout");
    assert!(json["protocol"].as_u64().unwrap_or(0) >= 1, "{json}");
    assert!(
        json["oldest_client_protocol"].as_u64().unwrap_or(0) >= 1
            && json["oldest_client_protocol"].as_u64() <= json["protocol"].as_u64(),
        "{json}"
    );
    let verbs: Vec<&str> = json["verbs"]
        .as_array()
        .expect("verbs")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(
        verbs,
        ["elevated-apply"],
        "the one entry point the sudo rule names"
    );
    assert!(json["program_version"].is_string(), "{json}");
    // The same words for a person.
    let plain = run(&["helper-protocol"]);
    assert_eq!(plain.status.code(), Some(0));
    let words = text(&plain.stdout);
    assert!(
        words.contains("card helper protocol") && words.contains("elevated-apply"),
        "{words}"
    );
}

#[test]
fn image_copy_makes_a_proven_copy_and_never_overwrites() {
    let dir = scratch("copy");
    let source = dir.join("a.img");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&source, &data).unwrap();
    let copy = dir.join("b.img");
    let (s, c) = (source.display().to_string(), copy.display().to_string());
    let out = run(&["image-copy", &s, &c]);
    // A temporary folder may have too little free space for the 2 GiB headroom: that is a clean refusal.
    if out.status.code() == Some(0) {
        assert!(text(&out.stdout).contains("COPY VERIFIED"));
        assert_eq!(std::fs::read(&copy).unwrap(), data);
        let again = run(&["image-copy", &s, &c]);
        assert_eq!(again.status.code(), Some(1));
        let stderr = assert_three_parts(&again);
        assert!(stderr.contains("never overwrites"), "{stderr}");
        assert_eq!(
            std::fs::read(&copy).unwrap(),
            data,
            "the first copy is untouched"
        );
    } else {
        assert_eq!(out.status.code(), Some(1));
        let stderr = assert_three_parts(&out);
        assert!(stderr.contains("free space"), "{stderr}");
        assert!(!copy.exists(), "no half copy is left behind");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_verify_of_an_unknown_card_is_a_problem_not_a_crash() {
    let dir = scratch("verify");
    let image = dir.join("a.img");
    std::fs::write(&image, vec![1u8; 4096]).unwrap();
    let out = run(&[
        "image-verify",
        &image.display().to_string(),
        "--card",
        "NO_SUCH_CARD_LABEL",
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_three_parts(&out);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_command_describes_itself_in_one_line_in_the_top_level_help() {
    let out = run(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let help = text(&out.stdout);
    for command in [
        "delta-apply",
        "helper-install",
        "helper-status",
        "helper-protocol",
        "image-copy",
        "image-verify",
    ] {
        let line = help
            .lines()
            .find(|l| l.trim_start().starts_with(command))
            .unwrap_or_else(|| panic!("{command} is not in the command list:\n{help}"));
        assert!(line.trim().len() > command.len() + 10, "{line}");
    }
}

fn fake_card(dir: &std::path::Path) -> PathBuf {
    let card = dir.join("card");
    for (rel, size) in [
        ("atmosphere/package3", 3_000_000u64),
        ("atmosphere/config/system_settings.ini", 1_000),
        ("bootloader/hekate_ipl.ini", 700),
        ("switch/tool/tool.nro", 900_000),
        ("JKSV/Game/save.bin", 600_000),
        ("roms/gba/game.gba", 8_000_000),
    ] {
        let path = card.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path).unwrap().set_len(size).unwrap();
    }
    card
}

fn clone_json(args: &[&str]) -> (Option<i32>, serde_json::Value) {
    let out = run(args);
    let json = serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    (out.status.code(), json)
}

#[test]
fn clone_plan_reads_a_folder_plans_against_a_size_and_writes_nothing() {
    let dir = scratch("clone-plan");
    let card = fake_card(&dir);
    let source = card.display().to_string();
    let listing = |root: &std::path::Path| -> Vec<String> { walkdir_names(root) };
    let before = listing(&card);
    let (code, plan) = clone_json(&[
        "clone-plan",
        "--source",
        &source,
        "--to-size",
        "64000000000",
        "--layout",
        "C",
    ]);
    assert_eq!(code, Some(0), "{plan:#}");
    assert_eq!(plan["executable"], true, "{:#}", plan["refusals"]);
    assert_eq!(plan["selection"]["layout"], "C");
    let ids: Vec<&str> = plan["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"homebrew_system") && ids.contains(&"saves_backups"));
    let by_id = |id: &str| {
        plan["categories"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by_id("homebrew_system")["bytes"], 3_000_000 + 900_000);
    assert_eq!(by_id("saves_backups")["bytes"], 600_000);
    assert_eq!(by_id("other")["bytes"], 8_000_000);
    assert_eq!(plan["layouts"].as_array().unwrap().len(), 3);

    // `games clone-plan` is the same command with the same JSON (the time the scan took aside).
    let (code, via_games) = clone_json(&[
        "games",
        "clone-plan",
        "--source",
        &source,
        "--to-size",
        "64000000000",
        "--layout",
        "C",
    ]);
    assert_eq!(code, Some(0));
    let strip = |mut v: serde_json::Value| {
        v["source"]["scan_ms"] = serde_json::Value::Null;
        v
    };
    assert_eq!(strip(plan.clone()), strip(via_games));

    // Too small a destination: the plan says by how much and the exit code is 1.
    let (code, small) = clone_json(&[
        "clone-plan",
        "--source",
        &source,
        "--to-size",
        "10000000",
        "--layout",
        "C",
    ]);
    assert_eq!(code, Some(1));
    assert_eq!(small["executable"], false);
    let fit = &small["layouts"][2]["fit"];
    assert_eq!(fit["fits"], false);
    assert!(fit["over_by_bytes"].as_u64().unwrap() > 0 || fit["reason"].is_string());
    assert!(!small["deselect_to_fit"].as_array().unwrap().is_empty() || fit["reason"].is_string());

    // Looking without a destination is not a problem.
    let (code, look) = clone_json(&["clone-plan", "--source", &source]);
    assert_eq!(code, Some(0));
    assert_eq!(look["executable"], false);
    assert_eq!(look["destination"]["kind"], "none");

    assert_eq!(before, listing(&card), "the source card was changed");
    let _ = std::fs::remove_dir_all(dir);
}

fn walkdir_names(root: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let meta = entry.metadata().unwrap();
            out.push(format!("{}:{}", entry.path().display(), meta.len()));
            if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn clone_plan_refuses_the_main_card_as_a_destination_and_a_missing_source() {
    let dir = scratch("clone-refuse");
    let card = fake_card(&dir);
    let source = card.display().to_string();
    // The main card is refused before any card is looked at, whatever its letter case.
    for label in ["card:SWITCH SD", "card:switch sd"] {
        let out = run(&["--json", "clone-plan", "--source", &source, "--to", label]);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON on stdout");
        assert_eq!(json["error"]["code"], "refused");
        assert!(
            json["error"]["message"]
                .as_str()
                .unwrap()
                .contains("never offered as a clone destination")
        );
    }
    // A source that does not exist is a plain not-found with the three parts.
    let missing = dir.join("nothing").display().to_string();
    let out = run(&[
        "clone-plan",
        "--source",
        &missing,
        "--to-size",
        "1000000000",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    for part in ["What happened:", "What is still safe:", "What to do:"] {
        assert!(stderr.contains(part), "missing {part:?} in: {stderr}");
    }
    // Wrong arguments are a usage error.
    let out = run(&["clone-plan", "--source", &source, "--layout", "Z"]);
    assert_eq!(out.status.code(), Some(2));
    let out = run(&["clone-plan"]);
    assert_eq!(out.status.code(), Some(2));
    // Both a destination card and a size: refused as an argument problem.
    let out = run(&[
        "clone-plan",
        "--source",
        &source,
        "--to",
        "card:X",
        "--to-size",
        "5",
    ]);
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

/// Runs `games <args>` with the user's cache and home pointed at a throwaway folder, so the care commands never read or
/// write the real online cache. No `--refresh` is passed anywhere, so no network is used.
fn care(dir: &std::path::Path, args: &[&str]) -> Output {
    program()
        .env("XDG_CACHE_HOME", dir)
        .env("HOME", dir)
        .env_remove("GITHUB_TOKEN")
        .arg("games")
        .args(args)
        .output()
        .expect("the program starts")
}

/// Every file below a folder (recursively), as paths.
fn files_below(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

#[test]
fn the_care_commands_are_read_only_work_offline_and_say_what_is_not_known() {
    let dir = scratch("care");
    // Every attached card, classified. On a computer that cannot list its cards this is a plain error, never a crash.
    let out = care(&dir, &["care-cards"]);
    match out.status.code() {
        Some(0) => {
            let json: serde_json::Value =
                serde_json::from_slice(&out.stdout).expect("JSON on standard output");
            assert!(json["cards"].is_array(), "{json}");
            // The owner lifted the testing lock on the main card (2026-12-03): it is a card like any other here.
            assert_eq!(json["write_lock"]["main_card_write_allowed"], true);
            for card in json["cards"].as_array().unwrap() {
                if card["is_main"] == true {
                    assert_ne!(card["writable_reason"], "main_card", "{card}");
                }
                assert!(
                    [
                        "switch_card",
                        "blank",
                        "needs_format",
                        "data_card",
                        "rcm_loader",
                        "not_mounted"
                    ]
                    .contains(&card["kind"].as_str().unwrap_or("")),
                    "{card}"
                );
            }
        }
        Some(1) => {
            let stderr = text(&out.stderr);
            for part in ["What happened:", "What is still safe:", "What to do:"] {
                assert!(stderr.contains(part), "missing {part:?} in: {stderr}");
            }
        }
        other => panic!("care-cards exited {other:?}: {}", text(&out.stderr)),
    }

    // The newest versions without a refresh: nothing is asked, nothing is known, and it says so.
    let out = care(&dir, &["firmware-latest"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(json["online"]["state"], "not_checked");
    assert_eq!(json["online"]["requests"], 0);
    assert!(json["official"].is_null() && json["wanted"].is_null());
    assert!(
        json["message"].as_str().unwrap_or("").contains("not known"),
        "{json}"
    );
    // Looking without a refresh writes nothing, not even the online cache.
    assert!(
        !files_below(&dir)
            .iter()
            .any(|f| f.ends_with("care-online.json")),
        "no cache file may be written without a refresh"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn care_status_names_a_missing_card_in_three_parts_and_wrong_arguments_exit_2() {
    let dir = scratch("care-missing");
    let out = care(&dir, &["care-status", "--card", "card:NO-SUCH-CARD-ZZ9"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    for part in ["What happened:", "What is still safe:", "What to do:"] {
        assert!(stderr.contains(part), "missing {part:?} in: {stderr}");
    }
    assert!(
        text(&out.stdout).trim().is_empty(),
        "an error prints no result"
    );
    let out = care(
        &dir,
        &["--json", "care-status", "--card", "card:NO-SUCH-CARD-ZZ9"],
    );
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON error");
    for key in ["code", "message", "still_safe", "what_to_do"] {
        assert!(json["error"].get(key).is_some(), "{key} in {json}");
    }
    let out = care(&dir, &["care-status", "--no-such-flag"]);
    assert_eq!(out.status.code(), Some(2));
    let out = care(&dir, &["firmware-latest", "--firmware-repo"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "a flag with no value is a usage error"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_care_writing_commands_refuse_in_three_parts_and_write_nothing_without_a_saved_plan_or_a_card()
 {
    let dir = scratch("care-write");
    // A card that is not there is named in three parts, for the plan and for every writing step.
    for args in [
        vec!["care-plan", "--card", "card:NO-SUCH-CARD-ZZ9"],
        vec!["care-runs", "--card", "card:NO-SUCH-CARD-ZZ9"],
        vec!["care-verify", "--card", "card:NO-SUCH-CARD-ZZ9"],
        vec![
            "care-build",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--confirm",
            "0123456789abcdef",
        ],
        vec![
            "care-apply",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--confirm",
            "0123456789abcdef",
        ],
        vec![
            "care-undo",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--confirm",
            "20261128-180000-abcdef12",
        ],
        // The selection of a plan (ids to include with --only, ids to leave out with --leave-alone) is accepted and a missing card is still
        // said in three parts; leaving one thing alone for good is a writing command and says the same.
        vec![
            "care-plan",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--only",
            "atmosphere",
            "--only",
            "hekate",
            "--leave-alone",
            "checkpoint",
        ],
        // The person's choice to use the newest build of an app (repeatable) is accepted the same way.
        vec![
            "care-plan",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--replace",
            "mission_control",
            "--replace",
            "nx_ovlloader",
        ],
        // Taking apps off a card (repeatable) is accepted the same way: a card that is not there is said in three parts before anything is looked at.
        vec![
            "care-plan",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--remove",
            "sys_ftpd",
            "--remove",
            "ftpd_legacy",
        ],
        // Tidying the card (repeatable, or comma separated) is accepted the same way.
        vec![
            "care-plan",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--tidy",
            "static_patches,empty_folders",
        ],
        vec![
            "care-leave-alone",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--item",
            "checkpoint",
        ],
        vec![
            "care-leave-alone",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--item",
            "checkpoint",
            "--stop",
            "--dry-run",
        ],
    ] {
        let out = care(&dir, &args);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{args:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        for part in ["What happened:", "What is still safe:", "What to do:"] {
            assert!(
                stderr.contains(part),
                "{args:?}: missing {part:?} in: {stderr}"
            );
        }
        assert!(
            text(&out.stdout).trim().is_empty(),
            "{args:?}: an error prints no result"
        );
    }
    // A confirmation that is not a saved plan is refused before anything else (nothing was prepared, nothing is written).
    let out = care(
        &dir,
        &[
            "--json",
            "care-build",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--confirm",
            "nope",
        ],
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON error");
    assert_eq!(json["error"]["code"], "confirmation_required", "{json}");
    // The build downloads by default and takes `--offline` (a flag the engine knows, not a usage error); apply and undo have no such flag.
    let out = care(
        &dir,
        &[
            "--json",
            "care-build",
            "--card",
            "card:NO-SUCH-CARD-ZZ9",
            "--confirm",
            "nope",
            "--offline",
        ],
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON error");
    assert_eq!(json["error"]["code"], "confirmation_required", "{json}");
    let help = care(&dir, &["care-build", "--help"]);
    assert!(
        text(&help.stdout).contains("--offline"),
        "{}",
        text(&help.stdout)
    );
    assert_eq!(
        care(
            &dir,
            &[
                "care-apply",
                "--card",
                "card:X",
                "--confirm",
                "x",
                "--offline"
            ]
        )
        .status
        .code(),
        Some(2)
    );
    // Wrong arguments are usage errors, and the confirmation is required.
    assert_eq!(
        care(&dir, &["care-apply", "--card", "card:X"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(care(&dir, &["care-plan"]).status.code(), Some(2));
    // `--remove` takes an app id: without one it is a usage error, and nothing is looked at.
    assert_eq!(
        care(&dir, &["care-plan", "--card", "card:X", "--remove"])
            .status
            .code(),
        Some(2)
    );
    // `--tidy` takes a name too.
    assert_eq!(
        care(&dir, &["care-plan", "--card", "card:X", "--tidy"])
            .status
            .code(),
        Some(2)
    );
    // Leaving something alone names the card and the thing; either missing is a usage error, and the help says how to stop.
    assert_eq!(
        care(&dir, &["care-leave-alone", "--card", "card:X"])
            .status
            .code(),
        Some(2)
    );
    let plan_help = text(&care(&dir, &["care-plan", "--help"]).stdout);
    assert!(
        plan_help.contains("--replace")
            && plan_help.contains("--leave-alone")
            && plan_help.contains("--remove")
            && plan_help.contains("--tidy"),
        "{plan_help}"
    );
    let help = care(&dir, &["care-leave-alone", "--help"]);
    let words = text(&help.stdout);
    assert!(
        words.contains("--stop") && words.contains("--item") && words.contains("--dry-run"),
        "{words}"
    );
    assert_eq!(
        care(
            &dir,
            &["care-plan", "--card", "card:X", "--themes", "sometimes"]
        )
        .status
        .code(),
        Some(2)
    );
    // Nothing was written below the scratch folder by any of it.
    assert!(files_below(&dir).is_empty(), "{:?}", files_below(&dir));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn title_names_works_offline_names_from_the_cached_list_and_never_asks_the_network_without_refresh()
{
    let dir = scratch("title-names");
    // Nothing cached: nothing is named, the ids are listed as missing and the state says so.
    let out = care(
        &dir,
        &[
            "title-names",
            "--title-ids",
            "01005D100807B001",
            "--title-ids",
            "01005d100807b002",
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(json["names"], serde_json::json!({}), "{json}");
    assert_eq!(
        json["missing"],
        serde_json::json!(["01005d100807b001", "01005d100807b002"])
    );
    assert_eq!(json["online"]["state"], "not_checked");
    assert_eq!(json["online"]["requests"], 0);
    assert!(
        !files_below(&dir)
            .iter()
            .any(|f| f.ends_with("title-names.json")),
        "no cache file may be written without a refresh"
    );
    // A cached list names the title and says where the name came from.
    let cache_dir = dir.join("switch-sd-mgr");
    std::fs::create_dir_all(&cache_dir).unwrap();
    let cache = serde_json::json!({
        "version": 1,
        "source": "https://raw.githubusercontent.com/blawar/titledb/master/US.en.json",
        "fetched_at": switch_sd_mgr_lib::core::clock::now_rfc3339(),
        "names": { "01005d100807b001": "Expansion Pass" }
    });
    std::fs::write(cache_dir.join("title-names.json"), cache.to_string()).unwrap();
    let out = care(&dir, &["title-names", "--title-ids", "01005D100807B001"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(
        json["names"]["01005d100807b001"],
        serde_json::json!({ "name": "Expansion Pass", "name_source": "online" })
    );
    assert_eq!(json["online"]["state"], "cached");
    assert_eq!(json["online"]["titles_known"], 1);
    // Wrong arguments are usage errors.
    let out = care(&dir, &["title-names", "--no-such-flag"]);
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

/// `games <args>` with the user's config and cache folders pointed at a throwaway folder (the library commands read
/// `library.json` and the saved index from them), so the real library is never touched.
fn library(dir: &std::path::Path, args: &[&str]) -> Output {
    program()
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("HOME", dir)
        .arg("games")
        .args(args)
        .output()
        .expect("the program starts")
}

#[test]
fn the_library_commands_report_folders_and_an_empty_library_read_only_and_refuse_in_three_parts() {
    let dir = scratch("library-faces");
    let games = dir.join("games");
    let firmware = dir.join("firmware");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::create_dir_all(&firmware).unwrap();
    std::fs::create_dir_all(dir.join("config/switch-sd-mgr")).unwrap();
    let config = serde_json::json!({
        "version": 1,
        "sources": [
            { "label": "Games", "path": games, "priority": 2, "enabled": true },
            { "label": "Firmware", "path": firmware, "priority": 1, "enabled": true, "purpose": "firmware" },
            { "label": "Gone", "path": dir.join("no-such-share"), "priority": 0, "enabled": true }
        ]
    });
    std::fs::write(
        dir.join("config/switch-sd-mgr/library.json"),
        serde_json::to_vec_pretty(&config).unwrap(),
    )
    .unwrap();

    let out = library(&dir, &["library-folders"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let folders = json["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 3);
    let state = |label: &str| {
        folders
            .iter()
            .find(|f| f["label"] == label)
            .map(|f| f["state"].as_str().unwrap_or("").to_string())
            .unwrap()
    };
    assert_eq!(state("Games"), "not_scanned");
    assert_eq!(state("Firmware"), "not_scanned_here");
    assert_eq!(state("Gone"), "unreachable");
    assert_eq!(folders[0]["counts"]["files"], 0);
    assert_eq!(json["packages"], 0);

    // An empty library lists nothing, with the counts and groups in place.
    let out = library(&dir, &["library-list", "--group", "letter"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(json["total"], 0);
    assert_eq!(json["matched"], 0);
    assert!(json["rows"].as_array().unwrap().is_empty());
    assert_eq!(json["counts"]["all"], 0);

    // A filter that does not exist, and a game the library does not hold, are refused in three parts.
    let out = library(&dir, &["library-list", "--filters", "moon"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    for part in ["What happened:", "What is still safe:", "What to do:"] {
        assert!(text(&out.stderr).contains(part), "{}", text(&out.stderr));
    }
    let out = library(
        &dir,
        &["library-game", "--application-id", "0100000000001000"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("What happened:"));
    let out = library(
        &dir,
        &["library-select", "--application-ids", "0100000000001000"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(json["refused"][0]["code"], "unknown_game");
    assert!(json["packages"].as_array().unwrap().is_empty());
    // Looking never writes a file of its own: the index and caches are not created by a read.
    assert!(
        !files_below(&dir.join("cache"))
            .iter()
            .any(|f| f.ends_with("library-index.json"))
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_folder_manager_commands_read_one_folder_open_by_label_rename_it_and_refuse_in_three_parts() {
    let dir = scratch("library-folder-manager");
    let games = dir.join("games");
    let firmware = dir.join("firmware");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::create_dir_all(&firmware).unwrap();
    std::fs::create_dir_all(dir.join("config/switch-sd-mgr")).unwrap();
    let config = serde_json::json!({
        "version": 1,
        "sources": [
            { "label": "Games", "path": games, "priority": 2, "enabled": true },
            { "label": "Firmware", "path": firmware, "priority": 1, "enabled": true, "purpose": "firmware" },
            { "label": "Gone", "path": dir.join("no-such-share"), "priority": 0, "enabled": true }
        ]
    });
    let config_file = dir.join("config/switch-sd-mgr/library.json");
    std::fs::write(&config_file, serde_json::to_vec_pretty(&config).unwrap()).unwrap();
    let three_parts = |out: &Output| {
        for part in ["What happened:", "What is still safe:", "What to do:"] {
            assert!(text(&out.stderr).contains(part), "{}", text(&out.stderr));
        }
    };

    // A folder never looked through holds nothing yet, and says so; the folder row carries the new facts.
    let out = library(&dir, &["library-folder-contents", "--folder", "Games"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(json["folder"]["label"], "Games");
    assert_eq!(json["folder"]["state"], "not_scanned");
    assert_eq!(json["counts"]["rows"], 0);
    assert_eq!(json["matched"], 0);
    assert!(json["rows"].as_array().unwrap().is_empty());
    assert!(json["folder"]["size_bytes"].is_u64());
    // A word the screens do not offer is a usage error; a folder that is not on the list, or is not for games, is refused.
    let out = library(
        &dir,
        &[
            "library-folder-contents",
            "--folder",
            "Games",
            "--filter",
            "moon",
        ],
    );
    // Like every wrong argument of this tool, it exits 2 with the command line's own message naming the values that exist.
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("invalid value 'moon'")
            && text(&out.stderr).contains("unrecognised"),
        "{}",
        text(&out.stderr)
    );
    for folder in ["Nowhere", "Firmware"] {
        let out = library(&dir, &["library-folder-contents", "--folder", folder]);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{folder}: {}",
            text(&out.stderr)
        );
        three_parts(&out);
    }
    // Opening takes a label, never a path: an unknown label (and a path in its place) is refused, a folder that does not answer is refused.
    for folder in ["Nowhere", "/etc"] {
        let out = library(&dir, &["library-folder-open", "--folder", folder]);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{folder}: {}",
            text(&out.stderr)
        );
        three_parts(&out);
    }
    let out = library(&dir, &["library-folder-open", "--folder", "Gone"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    three_parts(&out);

    // Renaming changes the app's own list only and the folder keeps its place; a bad name is refused and changes nothing.
    for bad in ["", "Firmware", "gone"] {
        let out = library(
            &dir,
            &[
                "library-folder-rename",
                "--folder",
                "Games",
                "--new-label",
                bad,
            ],
        );
        assert_eq!(out.status.code(), Some(2), "{bad:?}: {}", text(&out.stderr));
        three_parts(&out);
    }
    let out = library(
        &dir,
        &[
            "library-folder-rename",
            "--folder",
            "Nowhere",
            "--new-label",
            "Other",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let out = library(
        &dir,
        &[
            "library-folder-rename",
            "--folder",
            "Games",
            "--new-label",
            "Server games",
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(
        json,
        serde_json::json!({ "renamed": true, "from": "Games", "label": "Server games" })
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config_file).unwrap()).unwrap();
    let labels: Vec<&str> = saved["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["label"].as_str().unwrap())
        .collect();
    let mut labels = labels;
    labels.sort_unstable();
    assert_eq!(labels, ["Firmware", "Gone", "Server games"]);
    let out = library(
        &dir,
        &["library-folder-contents", "--folder", "Server games"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    // The folder on the computer was not touched.
    assert!(games.is_dir());
    let _ = std::fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------
// The hardware-lab commands (docs/TESTING.md): they run on generated lab cards here, never on a card.

/// Runs a command with the user's data, cache and home pointed at a throwaway folder, so a lab never reads or writes the real ones.
fn lab(dir: &std::path::Path, args: &[&str]) -> Output {
    program()
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("HOME", dir)
        .env_remove("GITHUB_TOKEN")
        .args(args)
        .output()
        .expect("the program starts")
}

fn path_arg(path: &std::path::Path) -> String {
    path.display().to_string()
}

#[test]
fn every_lab_scenario_passes_on_generated_cards_from_the_command_line() {
    let dir = scratch("lab-run");
    let report = dir.join("report.json");
    let cards = dir.join("cards");
    let out = lab(
        &dir,
        &[
            "lab-run",
            "all",
            "--dir",
            &path_arg(&cards),
            "--fake-sources",
            "--report",
            &path_arg(&report),
        ],
    );
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("PASS") && !stderr.contains("FAIL"),
        "{stderr}"
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(json["passed"], true);
    assert_eq!(json["mode"], "fake");
    let names: Vec<&str> = json["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["scenario"].as_str().unwrap())
        .collect();
    for scenario in [
        "care-install",
        "care-replace",
        "care-refuse-changed",
        "care-nothing-to-do",
        "care-themes",
        "care-set-up",
        "care-tidy",
        "boot-menu",
        "care-firmware",
        "care-firmware-force",
        "care-interrupt",
        "emummc-files",
    ] {
        assert!(
            names.contains(&scenario),
            "{scenario} is missing: {names:?}"
        );
    }
    // A report is never overwritten, and the run printed one RESULT line per scenario.
    assert_eq!(stderr.matches("RESULT: PASS").count(), 12, "{stderr}");
    let again = lab(
        &dir,
        &[
            "lab-run",
            "care-install",
            "--dir",
            &path_arg(&dir.join("again")),
            "--report",
            &path_arg(&report),
        ],
    );
    assert_eq!(again.status.code(), Some(1));
    assert_three_parts(&again);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn lab_run_refuses_what_could_touch_a_real_card_in_three_parts_and_wrong_arguments_exit_2() {
    let dir = scratch("lab-run-refuse");
    let card = path_arg(&dir.join("card"));
    // A real card needs --real, --yes and an item; the fake sources never run on a card; a folder is never a real card.
    for (args, code) in [
        (
            vec!["lab-run", "care-install", "--target", "card:SWITCHTEST"],
            1,
        ),
        (
            vec![
                "lab-run",
                "care-install",
                "--target",
                "card:SWITCHTEST",
                "--fake-sources",
            ],
            1,
        ),
        (
            vec![
                "lab-run",
                "care-install",
                "--target",
                "card:SWITCHTEST",
                "--real",
            ],
            1,
        ),
        (
            vec!["lab-run", "care-install", "--dir", card.as_str(), "--real"],
            1,
        ),
        (
            vec![
                "lab-run",
                "care-install",
                "--dir",
                card.as_str(),
                "--real",
                "--fake-sources",
            ],
            2,
        ),
        (
            vec!["lab-run", "no-such-scenario", "--dir", card.as_str()],
            2,
        ),
        (vec!["lab-run", "care-install"], 2),
        (
            vec![
                "lab-run",
                "care-install",
                "--target",
                "SWITCHTEST",
                "--real",
            ],
            2,
        ),
    ] {
        let out = lab(&dir, &args);
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert_three_parts(&out);
    }
    // Nothing was made by any of them.
    assert!(!dir.join("card").exists());
    // A fixture on a real card needs --yes and writes nothing without it.
    let out = lab(
        &dir,
        &[
            "lab-fixture-older",
            "--card",
            "card:SWITCHTEST",
            "--item",
            "x",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(assert_three_parts(&out).contains("--yes"));
    let out = lab(&dir, &["lab-fixture-older", "--dir", card.as_str()]);
    assert_eq!(out.status.code(), Some(2), "an item is needed");
    // A folder that is not a generated lab card is never written.
    let plain = dir.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let out = lab(
        &dir,
        &[
            "lab-fixture-older",
            "--dir",
            &path_arg(&plain),
            "--item",
            "labpad",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(assert_three_parts(&out).contains("generated lab card"));
    assert!(files_below(&plain).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn manifests_and_fixtures_make_the_hand_made_lab_steps_a_command_each() {
    let dir = scratch("lab-fixtures");
    let card = dir.join("card");
    let card_arg = path_arg(&card);
    let ok = |args: &[&str]| {
        let out = lab(&dir, args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
        out
    };
    ok(&["lab-fake-card", "--out", &card_arg]);
    // A second card in the same place is refused.
    let again = lab(&dir, &["lab-fake-card", "--out", &card_arg]);
    assert_eq!(again.status.code(), Some(1));
    assert_three_parts(&again);
    let before = path_arg(&dir.join("before.json"));
    let after = path_arg(&dir.join("after.json"));
    ok(&["lab-files-capture", "--dir", &card_arg, "--out", &before]);
    // The same card gives the same bytes, and a manifest is never overwritten.
    let twin = path_arg(&dir.join("twin.json"));
    ok(&["lab-files-capture", "--dir", &card_arg, "--out", &twin]);
    assert_eq!(
        std::fs::read(&before).unwrap(),
        std::fs::read(&twin).unwrap()
    );
    let refused = lab(
        &dir,
        &["lab-files-capture", "--dir", &card_arg, "--out", &before],
    );
    assert_eq!(refused.status.code(), Some(1));
    assert_three_parts(&refused);
    // Console data is left out: nothing under Nintendo/ is in the manifest.
    assert!(
        !std::fs::read_to_string(&before)
            .unwrap()
            .contains("Nintendo/")
    );
    ok(&["lab-files-diff", &before, &twin]);
    // The older-build fixture adds files; the diff says which and exits 1; clean puts the card back exactly.
    let fixture = ok(&["lab-fixture-older", "--dir", &card_arg, "--item", "labpad"]);
    assert!(text(&fixture.stdout).contains("older build"));
    ok(&["lab-files-capture", "--dir", &card_arg, "--out", &after]);
    let diff = lab(&dir, &["lab-files-diff", &before, &after]);
    assert_eq!(diff.status.code(), Some(1));
    let said = text(&diff.stdout);
    assert!(
        said.contains("+ LabPad.bin") && said.contains("+ switch/switch-sd-mgr/installed.json"),
        "{said}"
    );
    let json = lab(&dir, &["lab-files-diff", &before, &after, "--json"]);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(value["identical"], false);
    assert!(value["added"].as_array().unwrap().len() >= 3);
    ok(&[
        "lab-fixture-modified",
        "--dir",
        &card_arg,
        "--item",
        "labpad",
    ]);
    let cleaned = ok(&["lab-fixture-clean", "--dir", &card_arg]);
    assert!(text(&cleaned.stdout).contains("equals the baseline"));
    let restored = path_arg(&dir.join("restored.json"));
    ok(&["lab-files-capture", "--dir", &card_arg, "--out", &restored]);
    ok(&["lab-files-diff", &before, &restored]);
    // With nothing left to put back, clean says so.
    let nothing = ok(&["lab-fixture-clean", "--dir", &card_arg]);
    assert!(text(&nothing.stdout).contains("nothing to put back"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The MCP server over standard input and output, driven the way a client does: one JSON message per line. This is the product's own
/// replacement for a hand-written one-shot driver script (`initialize`, then `tools/call`): a flow that needs the MCP surface is
/// tested with these few lines, and any single call from a shell is `switch-sd-mgr games <tool>`.
#[test]
fn the_mcp_server_answers_over_stdio_to_initialize_list_and_a_read_only_call() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let dir = scratch("mcp-stdio");
    let mut child = program()
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("HOME", &dir)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the server starts");
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = |message: serde_json::Value| -> serde_json::Value {
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
        // A notification (no id) gets no answer.
        if message.get("id").is_none() {
            return serde_json::Value::Null;
        }
        serde_json::from_str(&lines.next().expect("an answer").unwrap()).unwrap()
    };
    let init = ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "contract-test", "version": "1"}}}),
    );
    assert!(init["result"]["serverInfo"]["name"].is_string(), "{init}");
    ask(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let list = ask(serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"care_plan") && names.contains(&"helper_status"));
    assert!(
        !names.contains(&"care_apply"),
        "a server started without --allow-write offers no write tool"
    );
    let call = ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "helper_status", "arguments": {}}}),
    );
    assert_eq!(call["result"]["isError"], false, "{call}");
    drop(stdin);
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(dir);
}

/// Deterministic pseudo-random bytes (a fixed generator, so a failure repeats).
fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed;
    (0..len)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as u8
        })
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn the_three_parts_of_a_games_error(output: &Output) -> String {
    let stderr = text(&output.stderr);
    for part in ["What happened:", "What is still safe:", "What to do:"] {
        assert!(stderr.contains(part), "missing {part:?} in: {stderr}");
    }
    stderr
}

#[test]
fn emummc_restore_puts_an_image_copy_back_from_a_backup_checks_it_and_the_undo_file_restores_it_exactly()
 {
    const PAGE: usize = 4096;
    let dir = scratch("restore");
    // The backup is the emuMMC partition as it was (64 pages); the copy is what the card holds now: the same, except for three changed pages
    // (two of them next to each other) far from each other, and a changed run at the very end.
    let backup_bytes = noise(77, 64 * PAGE);
    let mut copy_bytes = backup_bytes.clone();
    for page in [10usize, 40, 41, 63] {
        copy_bytes[page * PAGE..(page + 1) * PAGE].copy_from_slice(&noise(page as u64, PAGE));
    }
    let backup = dir.join("backup.img");
    let copy = dir.join("copy.img");
    std::fs::write(&backup, &backup_bytes).unwrap();
    std::fs::write(&copy, &copy_bytes).unwrap();
    std::fs::write(
        dir.join("backup.img.sha256"),
        format!("{}  backup.img\n", sha256_hex(&backup_bytes)),
    )
    .unwrap();
    let (b, c) = (path_arg(&backup), path_arg(&copy));

    // 1. The plan writes nothing: three areas (pages 10, 40+41 and 63), a match with the checksum file, a plan_hash.
    let out = care(
        &dir,
        &["emummc-restore", "--card", &c, "--image", &b, "--plan-only"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["outcome"], "planned");
    assert_eq!(plan["ranges_to_write"], 3, "{plan}");
    assert_eq!(plan["bytes_to_write"], 4 * PAGE as u64);
    assert_eq!(plan["bytes_compared"], 64 * PAGE as u64);
    assert_eq!(plan["image_sha256"], sha256_hex(&backup_bytes));
    assert_eq!(plan["checksum"]["status"], "match");
    let plan_hash = plan["plan_hash"].as_str().unwrap().to_string();
    assert_eq!(plan_hash.len(), 16);
    assert!(plan["plan_line"].as_str().unwrap().contains("backup.img"));
    assert!(plan["warning"].as_str().unwrap().contains("undo"));
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        copy_bytes,
        "a plan writes nothing"
    );

    // 2. No confirmation, or the wrong one, writes nothing and says what to do.
    for args in [
        vec!["emummc-restore", "--card", &c, "--image", &b],
        vec![
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &b,
            "--confirm",
            "0000000000000000",
        ],
    ] {
        let out = care(&dir, &args);
        assert_eq!(out.status.code(), Some(1));
        let stderr = the_three_parts_of_a_games_error(&out);
        assert!(stderr.contains(&plan_hash), "{stderr}");
        assert_eq!(std::fs::read(&copy).unwrap(), copy_bytes);
    }

    // 3. A backup with no record of where it came from is `unknown`: the plan_hash alone is not enough, it needs the card's name and the tick.
    assert_eq!(plan["guard"]["identity"], "unknown", "{plan}");
    assert_eq!(plan["guard"]["strong_confirmation"], true);
    assert_eq!(plan["guard"]["confirm_name"], "copy.img");
    assert!(
        plan["safety_copy"]
            .as_str()
            .unwrap()
            .contains("old bytes of every place")
    );
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &b,
            "--confirm",
            &plan_hash,
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(the_three_parts_of_a_games_error(&out).contains("no record of where it came from"),);
    assert_eq!(std::fs::read(&copy).unwrap(), copy_bytes);
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &b,
            "--confirm",
            &plan_hash,
            "--confirm-name",
            "copy.img",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "the tick is needed as well");
    assert_eq!(std::fs::read(&copy).unwrap(), copy_bytes);
    // With the plan_hash, the name and the tick it is written, read back and compared with the image; the undo file is named.
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &b,
            "--confirm",
            &plan_hash,
            "--confirm-name",
            "copy.img",
            "--acknowledge-replace",
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let done: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(done["outcome"], "applied");
    assert_eq!(done["verified"]["ok"], true);
    assert_eq!(done["verified"]["ranges_checked"], 3);
    assert_eq!(done["ranges"], 3);
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        backup_bytes,
        "the copy is the backup now"
    );
    let undo = done["undo_file"].as_str().unwrap().to_string();
    assert!(std::path::Path::new(&undo).is_file());
    assert!(
        done["undo_command"]
            .as_str()
            .unwrap()
            .contains("delta-apply")
    );
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        backup_bytes,
        "the backup is never written"
    );

    // 4. Already the same: a success that writes nothing and needs no confirmation.
    for extra in [vec!["--plan-only"], vec![]] {
        let mut args = vec![
            "emummc-restore",
            "--card",
            c.as_str(),
            "--image",
            b.as_str(),
        ];
        args.extend(extra);
        let out = care(&dir, &args);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let same: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(same["outcome"], "nothing_to_do");
        assert_eq!(same["ranges_to_write"], 0);
    }

    // 5. The undo file puts the copy back exactly as it was before the restore (the card writer's own command).
    let out = lab(&dir, &["delta-apply", &undo, "--test-image", &c, "--yes"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        copy_bytes,
        "undone to the exact original bytes"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn emummc_backups_lists_the_images_in_the_backups_folder_read_only_and_names_the_checksum_files() {
    let dir = scratch("backups");
    let folder = dir.join("switch-sd-backups");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("older.img"), vec![1u8; 4096]).unwrap();
    std::fs::write(folder.join("older.img.sha256"), b"x  older.img\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(folder.join("newer.img"), vec![2u8; 8192]).unwrap();
    std::fs::write(folder.join("notes.txt"), b"not a backup").unwrap();
    let before = files_below(&dir);
    // No path is typed: the backups folder under the home folder is the default, and the newest image comes first.
    let out = care(&dir, &["emummc-backups"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let view: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let names: Vec<&str> = view["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["file_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["newer.img", "older.img"], "{view}");
    assert_eq!(view["images"][0]["checksum"], "absent");
    assert_eq!(view["images"][1]["checksum"], "file");
    assert_eq!(view["images"][1]["bytes"], 4096);
    // Without a card named (or one that is not there) the fit is not guessed, and an image with no record says so.
    assert!(view["images"][0]["fits"].is_null());
    assert_eq!(view["images"][0]["record"], "absent");
    assert_eq!(view["images"][0]["verified"], "not_checked");
    assert!(view["images"][0]["manifest"].is_null());
    assert!(view["for_card"].is_null());
    assert!(text(&out.stderr).contains("2 backup images"));
    // Read-only: nothing was created or changed.
    assert_eq!(before, files_below(&dir));
    // An empty or missing folder is not an error.
    let empty = scratch("backups-empty");
    let out = care(&empty, &["emummc-backups"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let none: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(none["images"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(empty);
}

#[test]
fn emummc_restore_refuses_in_three_parts_and_writes_nothing() {
    const PAGE: usize = 4096;
    let dir = scratch("restore-refuse");
    let backup_bytes = noise(5, 32 * PAGE);
    let mut copy_bytes = backup_bytes.clone();
    copy_bytes[5 * PAGE] ^= 1;
    let (backup, copy) = (dir.join("backup.img"), dir.join("copy.img"));
    std::fs::write(&backup, &backup_bytes).unwrap();
    std::fs::write(&copy, &copy_bytes).unwrap();
    let (b, c) = (path_arg(&backup), path_arg(&copy));
    let unchanged = |what: &str| {
        assert_eq!(
            std::fs::read(&copy).unwrap(),
            copy_bytes,
            "{what}: the copy is untouched"
        );
        assert_eq!(
            std::fs::read(&backup).unwrap(),
            backup_bytes,
            "{what}: the backup is untouched"
        );
    };

    // An image that is not exactly the size of the partition.
    let short = dir.join("short.img");
    std::fs::write(&short, &backup_bytes[..16 * PAGE]).unwrap();
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &path_arg(&short),
            "--plan-only",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = the_three_parts_of_a_games_error(&out);
    assert!(stderr.contains("not a copy of this partition"), "{stderr}");
    unchanged("size mismatch");

    // A checksum file that does not match (the plan refuses, the write is never reached).
    std::fs::write(
        dir.join("backup.img.sha256"),
        format!("{}  backup.img\n", "0".repeat(64)),
    )
    .unwrap();
    for extra in [vec!["--plan-only"], vec!["--confirm", "0123456789abcdef"]] {
        let mut args = vec![
            "emummc-restore",
            "--card",
            c.as_str(),
            "--image",
            b.as_str(),
        ];
        args.extend(extra);
        let out = care(&dir, &args);
        assert_eq!(out.status.code(), Some(1));
        let stderr = the_three_parts_of_a_games_error(&out);
        assert!(stderr.contains("checksum"), "{stderr}");
    }
    unchanged("checksum mismatch");
    std::fs::remove_file(dir.join("backup.img.sha256")).unwrap();

    // The backup is never restored onto itself, and a missing file is a plain not-found.
    let out = care(
        &dir,
        &["emummc-restore", "--card", &b, "--image", &b, "--plan-only"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(the_three_parts_of_a_games_error(&out).contains("same file"));
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &path_arg(&dir.join("none.img")),
            "--plan-only",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    the_three_parts_of_a_games_error(&out);

    // A change in the first page of an image file copy could not be undone exactly (its start is its identity): refused.
    let mut first_page = backup_bytes.clone();
    first_page[7] ^= 1;
    let odd = dir.join("odd.img");
    std::fs::write(&odd, &first_page).unwrap();
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &path_arg(&odd),
            "--image",
            &b,
            "--plan-only",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(the_three_parts_of_a_games_error(&out).contains("first 4 KiB"));
    assert_eq!(std::fs::read(&odd).unwrap(), first_page);
    unchanged("the other refusals");

    // Wrong arguments exit 2.
    let out = care(&dir, &["emummc-restore", "--card", &c]);
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

/// A keys file that belongs to one "console" (only a device key: enough for a console code, nothing a console could boot from).
fn fake_keys(dir: &std::path::Path, name: &str, byte: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("device_key = {}\n", byte.repeat(16))).unwrap();
    path_arg(&path)
}

/// The record of a backup, as the engine writes it, for a backup made by hand in a test (`console` is a code from `emummc-backup-plan`).
fn write_record(image: &std::path::Path, bytes: &[u8], console: Option<&str>, signature: &str) {
    let name = image.file_name().unwrap().to_string_lossy().to_string();
    let record = serde_json::json!({
        "format": 1,
        "id": name.trim_end_matches(".img"),
        "created": "2026-12-02T10:15:00Z",
        "app_version": "0.0.0",
        "reason": "manual",
        "source": { "label": "SWITCH2", "mbr_signature": signature, "fat_serial": null, "size_bytes": bytes.len(), "partition_start": null, "partition_bytes": null },
        "console": { "fingerprint": console, "keys_source": "card_file" },
        "emummc": { "kind": "partition", "bytes": bytes.len() },
        "firmware_version": "23.5.0",
        "image": { "file": name, "bytes": bytes.len(), "sha256": sha256_hex(bytes) },
        "verified_at": null
    });
    let mut path = image.as_os_str().to_os_string();
    path.push(".manifest.json");
    std::fs::write(path, serde_json::to_string_pretty(&record).unwrap()).unwrap();
}

#[test]
fn emummc_backup_plans_read_only_then_makes_a_checked_copy_with_a_record_and_verify_and_record_work()
 {
    const PAGE: usize = 4096;
    let dir = scratch("backup");
    let data = noise(21, 96 * PAGE);
    let card = dir.join("card.img");
    std::fs::write(&card, &data).unwrap();
    let c = path_arg(&card);
    let keys = fake_keys(&dir, "a.keys", "ab");
    let repo = dir.join("switch-sd-backups");

    // 1. The plan: read-only, JSON on standard output; the folder is not even made, and no key is in the answer.
    let before = files_below(&dir);
    let out = care(&dir, &["emummc-backup-plan", "--card", &c, "--keys", &keys]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["kind"], "partition");
    assert_eq!(plan["image_bytes"], data.len());
    assert_eq!(plan["reserve_bytes"], 15u64 << 30);
    assert_eq!(plan["reason"], "manual");
    assert_eq!(plan["plan_hash"].as_str().unwrap().len(), 16);
    let code = plan["console"]["fingerprint"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 19, "{code}");
    assert!(
        !text(&out.stdout).to_lowercase().contains(&"ab".repeat(8)),
        "never a key"
    );
    assert_eq!(before, files_below(&dir), "a plan writes nothing");

    // 2. No confirmation: nothing is made, the three plain parts name the plan hash.
    let out = care(
        &dir,
        &[
            "emummc-backup",
            "--card",
            &c,
            "--keys",
            &keys,
            "--confirm",
            "0000000000000000",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = the_three_parts_of_a_games_error(&out);
    assert!(
        stderr.contains(plan["plan_hash"].as_str().unwrap()),
        "{stderr}"
    );
    // (The folder may exist: the write tools make the deltas folder next to it.) No backup file of any kind was made.
    let made_anything = |repo: &std::path::Path| {
        files_below(repo).into_iter().any(|f| {
            f.ends_with(".img")
                || f.ends_with(".part")
                || f.ends_with(".sha256")
                || f.ends_with(".manifest.json")
        })
    };
    assert!(!made_anything(&repo));

    // 3. The run: copied, hashed, recorded and read back; or, on a computer that does not have 15 GiB to spare, refused before anything is made.
    let hash = plan["plan_hash"].as_str().unwrap().to_string();
    let out = care(
        &dir,
        &[
            "emummc-backup",
            "--card",
            &c,
            "--keys",
            &keys,
            "--confirm",
            &hash,
        ],
    );
    if plan["enough_space"] == true {
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let made: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            (made["outcome"].as_str(), made["verified"].as_bool()),
            (Some("backed_up"), Some(true))
        );
        let image = std::path::PathBuf::from(made["image"].as_str().unwrap());
        assert!(image.starts_with(&repo));
        assert_eq!(std::fs::read(&image).unwrap(), data, "a byte-exact copy");
        assert_eq!(made["manifest"]["image"]["sha256"], sha256_hex(&data));
        assert_eq!(made["manifest"]["console"]["fingerprint"], code);
        assert_eq!(made["manifest"]["emummc"]["kind"], "partition");
        assert!(made["manifest"]["verified_at"].is_string());
        let leftovers: Vec<String> = files_below(&repo)
            .into_iter()
            .filter(|f| f.ends_with(".part"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        // The list: record, checked, and (with the card named) a backup of this very emuMMC.
        let out = care(&dir, &["emummc-backups", "--card", &c, "--keys", &keys]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(list["images"][0]["guard"], "match", "{list}");
        assert_eq!(list["images"][0]["verified"], "verified");
        assert_eq!(list["for_card"]["state"], "verified");
        // Verify again: it matches. A flipped byte: it does not, and the repository shows it as damaged.
        let verify = |dir: &std::path::Path, image: &std::path::Path| {
            care(dir, &["emummc-backup-verify", "--image", &path_arg(image)])
        };
        let ok = verify(&dir, &image);
        assert_eq!(ok.status.code(), Some(0), "{}", text(&ok.stderr));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&ok.stdout).unwrap()["outcome"],
            "match"
        );
        let mut damaged = data.clone();
        damaged[PAGE] ^= 1;
        std::fs::write(&image, &damaged).unwrap();
        let bad = verify(&dir, &image);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bad.stdout).unwrap()["outcome"],
            "mismatch"
        );
        let out = care(&dir, &["emummc-backups", "--card", &c, "--keys", &keys]);
        let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(list["images"][0]["verified"], "damaged");
        assert_eq!(list["for_card"]["state"], "none");
    } else {
        assert_eq!(out.status.code(), Some(1));
        assert!(the_three_parts_of_a_games_error(&out).contains("not enough free space"));
        assert!(!made_anything(&repo));
    }

    // 4. A backup made without a record gets one: it keeps the checksum and claims no card and no console.
    let bare_dir = dir.join("bare");
    std::fs::create_dir_all(&bare_dir).unwrap();
    let bare = bare_dir.join("emummc-sdc2-BEFORE-firmware.img");
    std::fs::write(&bare, &data).unwrap();
    let out = care(&dir, &["emummc-backup-record", "--image", &path_arg(&bare)]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let record: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(record["manifest"]["image"]["sha256"], sha256_hex(&data));
    assert!(record["manifest"]["console"]["fingerprint"].is_null());
    assert!(record["manifest"]["source"]["label"].is_null());
    let again = care(&dir, &["emummc-backup-record", "--image", &path_arg(&bare)]);
    assert_eq!(again.status.code(), Some(1), "a record is never replaced");
    the_three_parts_of_a_games_error(&again);
    // Wrong arguments exit 2; a missing image is a plain not-found.
    assert_eq!(
        care(&dir, &["emummc-backup", "--card", &c]).status.code(),
        Some(2)
    );
    let missing = care(
        &dir,
        &[
            "emummc-backup-verify",
            "--image",
            &path_arg(&dir.join("none.img")),
        ],
    );
    assert_eq!(missing.status.code(), Some(1));
    the_three_parts_of_a_games_error(&missing);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn emummc_restore_names_who_the_backup_came_from_and_asks_for_more_unless_it_is_this_card_and_console()
 {
    const PAGE: usize = 4096;
    let dir = scratch("restore-guard");
    let backup_bytes = noise(33, 64 * PAGE);
    let mut card_bytes = backup_bytes.clone();
    card_bytes[30 * PAGE..31 * PAGE].copy_from_slice(&noise(4, PAGE));
    let (repo, copy) = (dir.join("switch-sd-backups"), dir.join("target.img"));
    std::fs::create_dir_all(&repo).unwrap();
    let backup = repo.join("emummc-SWITCH2-20261202-101500.img");
    std::fs::write(&backup, &backup_bytes).unwrap();
    std::fs::write(&copy, &card_bytes).unwrap();
    let (b, c) = (path_arg(&backup), path_arg(&copy));
    let (k1, k2) = (
        fake_keys(&dir, "one.keys", "ab"),
        fake_keys(&dir, "two.keys", "cd"),
    );
    let nokeys = path_arg(&dir.join("none.keys"));
    // The console codes of the two key files, from the plan (the same code the record would hold).
    let code_of = |keys: &str| -> String {
        let out = care(&dir, &["emummc-backup-plan", "--card", &c, "--keys", keys]);
        let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        plan["console"]["fingerprint"].as_str().unwrap().to_string()
    };
    let (code1, code2) = (code_of(&k1), code_of(&k2));
    assert_ne!(code1, code2);
    // The card's disk signature is the first sector's own bytes for an image copy, so a copy of the same image is "the same card".
    let signature: String = backup_bytes[0x1b8..0x1bc]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    write_record(&backup, &backup_bytes, Some(&code1), &signature);
    let plan_with = |keys: &str| -> serde_json::Value {
        let out = care(
            &dir,
            &[
                "emummc-restore",
                "--card",
                &c,
                "--image",
                &b,
                "--keys",
                keys,
                "--plan-only",
            ],
        );
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    // match: the same console and the same card: no stronger confirmation.
    let matched = plan_with(&k1);
    assert_eq!(matched["guard"]["identity"], "match", "{matched}");
    assert_eq!(matched["guard"]["strong_confirmation"], false);
    assert_eq!(matched["guard"]["layout"], "ok");
    // different_console: the sentence names both consoles and both cards.
    let other = plan_with(&k2);
    assert_eq!(other["guard"]["identity"], "different_console");
    assert_eq!(other["guard"]["strong_confirmation"], true);
    let sentence = other["guard"]["sentence"].as_str().unwrap();
    for part in [
        code1.as_str(),
        code2.as_str(),
        "SWITCH2",
        "target.img",
        "replace the emuMMC",
    ] {
        assert!(sentence.contains(part), "{part} is not in: {sentence}");
    }
    // unknown: the card has no console code (no usable keys).
    assert_eq!(plan_with(&nokeys)["guard"]["identity"], "unknown");
    // A write on a different console needs the name and the tick: neither, one, or the wrong name changes nothing.
    let hash = other["plan_hash"].as_str().unwrap().to_string();
    let write = |extra: &[&str]| {
        let mut args = vec![
            "emummc-restore",
            "--card",
            c.as_str(),
            "--image",
            b.as_str(),
            "--keys",
            k2.as_str(),
            "--confirm",
            hash.as_str(),
        ];
        args.extend_from_slice(extra);
        care(&dir, &args)
    };
    for extra in [
        vec![],
        vec!["--acknowledge-replace"],
        vec!["--confirm-name", "target.img"],
        vec!["--confirm-name", "other.img", "--acknowledge-replace"],
    ] {
        let out = write(&extra);
        assert_eq!(out.status.code(), Some(1), "{extra:?}");
        let stderr = the_three_parts_of_a_games_error(&out);
        assert!(
            stderr.contains(&code1) || stderr.contains("must be target.img"),
            "{stderr}"
        );
        assert_eq!(
            std::fs::read(&copy).unwrap(),
            card_bytes,
            "{extra:?}: nothing was written"
        );
    }
    let done = write(&["--confirm-name", "target.img", "--acknowledge-replace"]);
    assert_eq!(done.status.code(), Some(0), "{}", text(&done.stderr));
    let applied: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(applied["outcome"], "applied");
    assert_eq!(applied["guard"]["identity"], "different_console");
    assert!(applied["undo_file"].is_string(), "the safety copy is kept");
    assert_eq!(std::fs::read(&copy).unwrap(), backup_bytes);
    // A layout that does not fit is refused in three parts before anything is compared: another size, another kind.
    std::fs::write(&copy, &card_bytes).unwrap();
    let mut wrong = backup_bytes.clone();
    wrong.truncate(32 * PAGE);
    write_record(&backup, &wrong, Some(&code1), &signature);
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &b,
            "--keys",
            &k1,
            "--plan-only",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(the_three_parts_of_a_games_error(&out).contains("does not fit exactly"));
    write_record(&backup, &backup_bytes, Some(&code1), &signature);
    let record_path = format!("{b}.manifest.json");
    let as_files = std::fs::read_to_string(&record_path)
        .unwrap()
        .replace("\"partition\"", "\"files\"");
    std::fs::write(&record_path, as_files).unwrap();
    let out = care(
        &dir,
        &[
            "emummc-restore",
            "--card",
            &c,
            "--image",
            &b,
            "--keys",
            &k1,
            "--plan-only",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(the_three_parts_of_a_games_error(&out).contains("kept as files"));
    assert_eq!(std::fs::read(&copy).unwrap(), card_bytes);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn games_check_is_typed_as_check_says_it_only_reads_and_names_a_missing_card_in_three_parts() {
    let help = run(&["games", "check", "--help"]);
    assert_eq!(help.status.code(), Some(0));
    let help = text(&help.stdout);
    for word in [
        "Read-only",
        "--keys",
        "Example:",
        "switch-sd-mgr games check --image card:SWITCHTEST",
    ] {
        assert!(help.contains(word), "{word:?} is missing from: {help}");
    }
    // The generated name works too, and the command shows in the list of `games` commands.
    assert_eq!(
        run(&["games", "games-check", "--help"]).status.code(),
        Some(0)
    );
    assert!(text(&run(&["games", "--help"]).stdout).contains("Check that the installed games"));
    // A card that is not plugged in is a plain refusal (exit 1) with the three parts, and prints no result.
    let out = run(&["games", "check", "--image", "card:NO-SUCH-CARD-ZZ9"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    the_three_parts_of_a_games_error(&out);
    assert!(text(&out.stdout).trim().is_empty());
    // Leaving out the card is a usage error (exit 2).
    let out = run(&["games", "check"]);
    assert_eq!(out.status.code(), Some(2));
}
