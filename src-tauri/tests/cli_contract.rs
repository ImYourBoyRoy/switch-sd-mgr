// ./src-tauri/tests/cli_contract.rs
//! The command-line contract, checked on the real binary: exit codes (0 done, 1 a problem was found or the
//! command could not do it, 2 wrong arguments) and the three-part error (what happened, what is still safe,
//! what to do) on commands of every age, including the older ones.
//! Nothing here writes a card or installs anything: every case uses a path that does not exist, a throwaway
//! temporary folder or a read-only status command. `helper-install` is deliberately not run here (a test run
//! as root would install it for real).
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
        "setup_command",
        "note",
    ] {
        assert!(json.get(key).is_some(), "{key} in {json}");
    }
    let plain = run(&["helper-status"]);
    assert_eq!(plain.status.code(), Some(0));
    assert!(!text(&plain.stdout).trim().is_empty());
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
