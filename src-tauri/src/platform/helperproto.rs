// ./src-tauri/src/platform/helperproto.rs
//! The protocol number of the passwordless card-write helper (Linux) and the one rule that decides
//! whether the installed copy is still good enough for this program.
//! Operational Notes: the root-owned copy that `helper-install` makes is a copy of the program, so it
//! reports its own protocol through the read-only command `helper-protocol` (no rights needed: the copy
//! is world-executable and root-owned). The program asks the copy and compares: a build, a changed file
//! or a newer modification time never makes the helper "stale". Only a real difference in what the
//! helper can do does, and then the program refuses to hand the card write to it.
//!
//! When to change the numbers (the only maintenance this module needs):
//! - `PROTOCOL_VERSION`: raise it by one whenever the elevated verbs (today `elevated-apply`) change in a
//!   way another build could notice: an argument added or removed, a result file or exit code that means
//!   something else, a new verb, a gate that moved.
//! - `MIN_HELPER_PROTOCOL`: the oldest helper protocol this program can still drive. Raise it to
//!   `PROTOCOL_VERSION` when this program needs the newer behaviour; leave it alone for a change an older
//!   helper can still serve (a helper that is only older is then still `current`).
//! - `OLDEST_CLIENT_PROTOCOL`: the oldest program protocol this helper still serves, so a helper that was
//!   made by a newer program can refuse a program that is too old for it.
//! - `VERBS`: the exact entry points this build offers; `REQUIRED_VERBS` are the ones this program calls.
//!
//! Windows and macOS have no helper (the operating system asks each time), so nothing here applies there;
//! the module still compiles on every platform because `helper-protocol` is a plain command.
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

/// The protocol this program speaks (and, in an installed copy, the one that copy offers).
pub const PROTOCOL_VERSION: u32 = 1;
/// The oldest helper protocol this program can drive.
pub const MIN_HELPER_PROTOCOL: u32 = 1;
/// The oldest program protocol this build, acting as a helper, still serves.
pub const OLDEST_CLIENT_PROTOCOL: u32 = 1;
/// The entry points this build offers when it runs as the helper.
pub const VERBS: &[&str] = &["elevated-apply"];
/// The entry points this program calls through the helper.
pub const REQUIRED_VERBS: &[&str] = &["elevated-apply"];
/// How long the program waits for the helper to answer before it calls the helper unusable.
const ASK_TIMEOUT: Duration = Duration::from_secs(5);
/// The most the helper may print (a real answer is under 200 bytes).
const ASK_LIMIT: u64 = 16 * 1024;

// The numbers can never contradict each other: checked when the program is built, not when a test runs.
const _: () = assert!(MIN_HELPER_PROTOCOL <= PROTOCOL_VERSION);
const _: () = assert!(OLDEST_CLIENT_PROTOCOL <= PROTOCOL_VERSION);

/// What a copy of this program reports about itself: the whole interface of the helper.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HelperProtocol {
    /// The protocol this copy speaks.
    pub protocol: u32,
    /// The oldest program protocol this copy still serves.
    pub oldest_client_protocol: u32,
    /// The exact entry points this copy offers.
    pub verbs: Vec<String>,
    /// The program version of the copy (shown to a person; never part of the decision).
    #[serde(default)]
    pub program_version: String,
}

impl HelperProtocol {
    /// What this build reports when it is asked (`helper-protocol`).
    pub fn ours() -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            oldest_client_protocol: OLDEST_CLIENT_PROTOCOL,
            verbs: VERBS.iter().map(|v| v.to_string()).collect(),
            program_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// Why the installed copy could not tell its protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskError {
    /// The copy could not be started or did not answer in time.
    CouldNotRun(String),
    /// The copy ran but did not report a protocol (a copy made before protocol numbers existed, or garbage).
    NotReported,
}

/// Whether the installed copy may be handed the card write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compat {
    /// Protocol and entry points are what this program needs.
    Current,
    /// It must be installed again; the reason is in plain words.
    NeedsReinstall(String),
}

impl Compat {
    pub fn is_current(&self) -> bool {
        matches!(self, Compat::Current)
    }
    /// The plain reason when a reinstall is needed.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Compat::Current => None,
            Compat::NeedsReinstall(reason) => Some(reason),
        }
    }
}

/// The rule, in one place. `answer` is what the installed copy said about itself; `needed_protocol` and
/// `app_protocol` are what this program needs and speaks; `required_verbs` are the entry points it calls.
/// The copy is `Current` unless it speaks an older protocol than this program needs, no longer serves a
/// program as old as this one, lacks an entry point this program calls, or cannot say what it is.
pub fn judge(
    answer: &Result<HelperProtocol, AskError>,
    needed_protocol: u32,
    app_protocol: u32,
    required_verbs: &[&str],
) -> Compat {
    let reported = match answer {
        Ok(reported) => reported,
        Err(AskError::NotReported) => {
            return Compat::NeedsReinstall(
                "the installed copy was made by an older version of this program and cannot say which protocol it speaks"
                    .to_string(),
            );
        }
        Err(AskError::CouldNotRun(why)) => {
            return Compat::NeedsReinstall(format!(
                "the installed copy could not be asked what it supports ({why})"
            ));
        }
    };
    if reported.protocol < needed_protocol {
        return Compat::NeedsReinstall(format!(
            "the installed copy speaks card helper protocol {}, and this program needs protocol {needed_protocol} or newer",
            reported.protocol
        ));
    }
    if reported.oldest_client_protocol > app_protocol {
        return Compat::NeedsReinstall(format!(
            "the installed copy was made by a newer program and no longer serves this one (it serves protocol {} and newer, this program speaks {app_protocol})",
            reported.oldest_client_protocol
        ));
    }
    let missing: Vec<&str> = required_verbs
        .iter()
        .copied()
        .filter(|verb| !reported.verbs.iter().any(|have| have == verb))
        .collect();
    if !missing.is_empty() {
        return Compat::NeedsReinstall(format!(
            "the installed copy does not offer what this program calls ({})",
            missing.join(", ")
        ));
    }
    Compat::Current
}

/// `judge` with this build's own numbers.
pub fn judge_for_this_build(answer: &Result<HelperProtocol, AskError>) -> Compat {
    judge(
        answer,
        MIN_HELPER_PROTOCOL,
        PROTOCOL_VERSION,
        REQUIRED_VERBS,
    )
}

/// Reads what the program's `helper-protocol --json` printed.
pub fn parse_answer(stdout: &str) -> Result<HelperProtocol, AskError> {
    serde_json::from_str::<HelperProtocol>(stdout.trim()).map_err(|_| AskError::NotReported)
}

/// Runs `binary helper-protocol --json` as the current user (no rights are needed or used) and reads the
/// answer. A copy that does not answer within a few seconds is reported as not runnable.
pub fn ask(binary: &Path) -> Result<HelperProtocol, AskError> {
    let mut child = std::process::Command::new(binary)
        .args(["--json", "helper-protocol"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| AskError::CouldNotRun(e.to_string()))?;
    let deadline = Instant::now() + ASK_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(15)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AskError::CouldNotRun(
                    "it did not answer within 5 seconds".to_string(),
                ));
            }
            Err(e) => return Err(AskError::CouldNotRun(e.to_string())),
        }
    };
    let mut text = String::new();
    if let Some(out) = child.stdout.take() {
        let _ = out.take(ASK_LIMIT).read_to_string(&mut text);
    }
    if !status.success() {
        return Err(AskError::NotReported);
    }
    parse_answer(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reported(protocol: u32, oldest: u32, verbs: &[&str]) -> Result<HelperProtocol, AskError> {
        Ok(HelperProtocol {
            protocol,
            oldest_client_protocol: oldest,
            verbs: verbs.iter().map(|v| v.to_string()).collect(),
            program_version: "x".into(),
        })
    }

    #[test]
    fn a_helper_with_the_needed_protocol_and_entry_points_is_current_whatever_the_build() {
        assert_eq!(
            judge(
                &reported(3, 1, &["elevated-apply"]),
                3,
                3,
                &["elevated-apply"]
            ),
            Compat::Current
        );
        // A different program build or version string changes nothing.
        let mut other_build = reported(3, 1, &["elevated-apply"]).unwrap();
        other_build.program_version = "99.0.0-another-build".into();
        assert!(judge(&Ok(other_build), 3, 3, &["elevated-apply"]).is_current());
    }

    #[test]
    fn a_newer_helper_that_still_serves_this_program_is_current() {
        assert!(
            judge(
                &reported(5, 2, &["elevated-apply", "more"]),
                3,
                4,
                &["elevated-apply"]
            )
            .is_current()
        );
    }

    #[test]
    fn a_helper_older_than_the_protocol_the_program_needs_must_be_reinstalled() {
        let verdict = judge(
            &reported(2, 1, &["elevated-apply"]),
            3,
            3,
            &["elevated-apply"],
        );
        let reason = verdict.reason().expect("needs a reinstall").to_string();
        assert!(
            reason.contains("protocol 2") && reason.contains("needs protocol 3"),
            "{reason}"
        );
    }

    #[test]
    fn a_helper_older_than_the_program_but_still_enough_is_current() {
        // The program is at protocol 4 but only needs 3: an installed protocol 3 is fine (no churn).
        assert!(
            judge(
                &reported(3, 1, &["elevated-apply"]),
                3,
                4,
                &["elevated-apply"]
            )
            .is_current()
        );
    }

    #[test]
    fn a_helper_made_by_a_newer_program_that_no_longer_serves_this_one_must_be_reinstalled() {
        let verdict = judge(
            &reported(6, 5, &["elevated-apply"]),
            3,
            4,
            &["elevated-apply"],
        );
        let reason = verdict.reason().expect("needs a reinstall").to_string();
        assert!(
            reason.contains("newer program") && reason.contains("speaks 4"),
            "{reason}"
        );
    }

    #[test]
    fn a_missing_entry_point_is_refused_by_name() {
        let verdict = judge(
            &reported(3, 1, &["something-else"]),
            3,
            3,
            &["elevated-apply"],
        );
        assert!(verdict.reason().unwrap().contains("elevated-apply"));
        // No verbs at all is the same.
        assert!(!judge(&reported(3, 1, &[]), 3, 3, &["elevated-apply"]).is_current());
    }

    #[test]
    fn a_copy_that_cannot_say_what_it_is_is_never_trusted() {
        assert!(!judge(&Err(AskError::NotReported), 1, 1, &[]).is_current());
        let reason = judge(&Err(AskError::NotReported), 1, 1, &[])
            .reason()
            .unwrap()
            .to_string();
        assert!(reason.contains("older version"), "{reason}");
        let verdict = judge(
            &Err(AskError::CouldNotRun("no such file".into())),
            1,
            1,
            &[],
        );
        assert!(verdict.reason().unwrap().contains("no such file"));
    }

    #[test]
    fn this_build_reports_what_it_calls_and_is_current_against_itself() {
        let ours = HelperProtocol::ours();
        assert_eq!(ours.protocol, PROTOCOL_VERSION);
        assert!(judge_for_this_build(&Ok(ours)).is_current());
        // Every verb the program calls is one it offers, and the sudo rule names exactly the entry point.
        for verb in REQUIRED_VERBS {
            assert!(VERBS.contains(verb), "{verb}");
        }
        assert!(VERBS.contains(&super::super::helper::ENTRY_POINT));
    }

    #[test]
    fn the_printed_answer_round_trips_and_garbage_is_not_an_answer() {
        let json = serde_json::to_string(&HelperProtocol::ours()).unwrap();
        assert_eq!(parse_answer(&json).unwrap(), HelperProtocol::ours());
        assert_eq!(
            parse_answer("usage: switch-sd-mgr ..."),
            Err(AskError::NotReported)
        );
        assert_eq!(parse_answer(""), Err(AskError::NotReported));
        assert_eq!(parse_answer("{\"protocol\":1}"), Err(AskError::NotReported));
    }

    #[cfg(unix)]
    mod running {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn script(name: &str, body: &str) -> std::path::PathBuf {
            let dir = std::env::temp_dir().join(format!("ssm-proto-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("fake-helper");
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        /// A freshly written script can be briefly "busy" while another test's fork holds its file open.
        fn ask_patiently(path: &Path) -> Result<HelperProtocol, AskError> {
            for _ in 0..40 {
                match ask(path) {
                    Err(AskError::CouldNotRun(why)) if why.to_lowercase().contains("busy") => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    other => return other,
                }
            }
            ask(path)
        }

        #[test]
        fn asking_a_copy_that_answers_gives_its_protocol() {
            let path = script(
                "ok",
                "echo '{\"protocol\":7,\"oldest_client_protocol\":2,\"verbs\":[\"elevated-apply\"]}'",
            );
            let got = ask_patiently(&path).unwrap();
            assert_eq!((got.protocol, got.oldest_client_protocol), (7, 2));
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }

        #[test]
        fn a_copy_that_does_not_know_the_command_is_reported_as_not_reporting() {
            let path = script("old", "echo 'error: unrecognized subcommand' >&2; exit 2");
            assert_eq!(ask_patiently(&path), Err(AskError::NotReported));
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }

        #[test]
        fn a_missing_copy_could_not_be_run() {
            let result = ask(Path::new("/nonexistent/switch-sd-mgr"));
            assert!(
                matches!(result, Err(AskError::CouldNotRun(_))),
                "{result:?}"
            );
        }
    }
}
