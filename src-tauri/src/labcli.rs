// ./src-tauri/src/labcli.rs
//! The command line face of the hardware-lab tools: `lab-files-capture`, `lab-files-diff`, `lab-fake-card`, `lab-fixture-*` and `lab-run`.
//! Operational Notes: the commands are thin: they resolve the target (a test card by label, or a generated lab card in a folder), call
//! `core::api` and the lab modules, print, and return an exit code. The engine is `core::labfiles` (manifests), `core::labfake` (the generated card
//! and the fake sources), `core::labfixture` (older build, changed file, clean) and `core::labrun` (scenarios). Output rules are the ones of every
//! command: results on standard output (`--json` for the same data), progress and the PASS or FAIL lines on standard error, errors in three parts
//! (what happened, what is still safe, what to do). Exit codes: 0 done (a scenario passed, two manifests are equal), 1 a problem was found or it
//! could not be done (a step failed, the manifests differ), 2 wrong arguments. These are developer tools: they have no MCP tool and no app screen
//! (docs/API_SURFACE.md, "Lab tools"). A command that writes a REAL card needs `--yes`; the main card is refused by the one guard.
use serde::Serialize;
use std::path::{Path, PathBuf};
use switch_sd_mgr_lib::core::api::{self, LabCard, MAIN_CARD_LABEL};
use switch_sd_mgr_lib::core::labengine::{FakeEngine, LabEngine, RealEngine};
use switch_sd_mgr_lib::core::{cards, labfake, labfiles, labfixture, labrun, utils};

fn print_json<T: Serialize>(value: &T) {
    println!(
        "{}",
        serde_json::to_string_pretty(value)
            .unwrap_or_else(|_| "{\"status\":\"serialization_error\"}".to_string())
    );
}

/// The error in three parts (what happened, what is still safe, what to do); `code` is the exit code.
fn fail(json: bool, code: i32, what: &str, safe: &str, todo: &str) -> i32 {
    if json {
        print_json(&serde_json::json!({
            "status": "error", "message": what, "still_safe": safe, "what_to_do": todo,
        }));
    } else {
        eprintln!("[ERROR] {what}");
        eprintln!("[SAFE] {safe}");
        eprintln!("[NEXT] {todo}");
    }
    code
}

/// An error that only has words: the kind decides the other two parts.
fn fail_text(json: bool, message: &str) -> i32 {
    let plain = api::plain_from_message(message);
    fail(json, 1, message, &plain.still_safe, &plain.what_to_do)
}

fn fail_api(json: bool, error: &api::ApiError) -> i32 {
    let plain = error.plain();
    fail(
        json,
        1,
        &plain.what_happened,
        &plain.still_safe,
        &plain.what_to_do,
    )
}

fn usage(json: bool, what: &str, todo: &str) -> i32 {
    fail(json, 2, what, "Nothing was read or changed.", todo)
}

/// A card or a folder, as the commands name them.
fn target_of(card: &Option<String>, dir: &Option<PathBuf>) -> Result<LabCard, String> {
    match (card, dir) {
        (Some(_), Some(_)) => Err("Name either --card or --dir, not both.".into()),
        (None, None) => Err(
            "Name the card with --card card:LABEL, or a generated lab card with --dir FOLDER."
                .into(),
        ),
        (Some(card), None) => cards::card_ref(card)
            .map(|label| LabCard::Label(label.to_string()))
            .ok_or_else(|| {
                format!(
                    "\"{card}\" is not a card name; write it as card:LABEL (never a device letter)."
                )
            }),
        (None, Some(dir)) => Ok(LabCard::Dir(dir.clone())),
    }
}

// ---------------------------------------------------------------------------------------------
// lab-files-capture and lab-files-diff

pub fn files_capture(
    card: Option<String>,
    dir: Option<PathBuf>,
    out: PathBuf,
    include_nintendo: bool,
    json: bool,
) -> i32 {
    let target = match target_of(&card, &dir) {
        Ok(t) => t,
        Err(e) => return usage(json, &e, "See lab-files-capture --help."),
    };
    if let Err(e) = switch_sd_mgr_lib::core::guard::refuse_folder_on_main_card_for_labs(
        out.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    ) {
        return fail_text(json, &e.to_string());
    }
    let root = match api::lab_read_root(&target, MAIN_CARD_LABEL) {
        Ok(root) => root,
        Err(e) => return fail_api(json, &e),
    };
    let manifest = match labfiles::capture(&root, &labfiles::CaptureOptions { include_nintendo }) {
        Ok(m) => m,
        Err(e) => return fail_text(json, &e),
    };
    if let Err(e) = labfiles::save(&manifest, &out) {
        return fail_text(json, &e);
    }
    let summary = serde_json::json!({
        "status": "ok", "out": out.display().to_string(), "files": manifest.files_total,
        "bytes": manifest.bytes_total, "folders": manifest.dirs.len(), "skipped": manifest.skipped.len(),
    });
    if json {
        print_json(&summary);
    } else {
        println!(
            "manifest written to {}: {} files, {} bytes, {} folders{}",
            out.display(),
            manifest.files_total,
            manifest.bytes_total,
            manifest.dirs.len(),
            if include_nintendo {
                ""
            } else {
                " (Nintendo/ left out)"
            }
        );
    }
    0
}

pub fn files_diff(before: PathBuf, after: PathBuf, json: bool) -> i32 {
    let (a, b) = match (labfiles::load(&before), labfiles::load(&after)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return fail_text(json, &e),
    };
    let diff = labfiles::diff(&a, &b);
    if json {
        print_json(&diff);
    } else {
        print!("{}", labfiles::render_text(&diff));
    }
    i32::from(!diff.identical)
}

// ---------------------------------------------------------------------------------------------
// lab-fake-card

pub fn fake_card(out: PathBuf, behind: bool, json: bool) -> i32 {
    let age = if behind {
        labfake::CardAge::Behind
    } else {
        labfake::CardAge::Current
    };
    match labfake::build_card(&out, age) {
        Ok(()) => {
            if json {
                print_json(
                    &serde_json::json!({"status": "ok", "out": out.display().to_string(),
                    "label": labfake::FAKE_LABEL, "age": if behind { "behind" } else { "current" }}),
                );
            } else {
                println!(
                    "generated lab card written to {} ({}; the fake item is \"{}\")",
                    out.display(),
                    if behind {
                        "Atmosphere and Hekate one release behind, with a Home Menu theme"
                    } else {
                        "Atmosphere and Hekate current"
                    },
                    labfake::ITEM_ID
                );
            }
            0
        }
        Err(e) => fail_text(json, &e),
    }
}

// ---------------------------------------------------------------------------------------------
// lab-fixture-older, lab-fixture-modified, lab-fixture-clean

/// Which fixture command.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fixture {
    Older,
    Modified,
    Clean,
}

/// Where a generated card keeps its plans, staged files and run records between commands: beside the card's folder.
fn work_beside(dir: &Path) -> PathBuf {
    let name = dir
        .file_name()
        .map_or_else(|| "card".to_string(), |n| n.to_string_lossy().to_string());
    dir.with_file_name(format!("{name}.lab-work"))
}

fn engine_for(target: &LabCard) -> Result<Box<dyn LabEngine>, String> {
    match target {
        LabCard::Label(label) => RealEngine::new(label, true)
            .map(|e| Box::new(e) as Box<dyn LabEngine>)
            .map_err(|e| e.message),
        LabCard::Dir(dir) => FakeEngine::new(dir, &work_beside(dir))
            .map(|e| Box::new(e) as Box<dyn LabEngine>)
            .map_err(|e| e.message),
    }
}

pub fn fixture(
    kind: Fixture,
    card: Option<String>,
    dir: Option<PathBuf>,
    item: Option<String>,
    yes: bool,
    json: bool,
) -> i32 {
    let target = match target_of(&card, &dir) {
        Ok(t) => t,
        Err(e) => return usage(json, &e, "See lab-fixture-older --help."),
    };
    let item = item.unwrap_or_default();
    if kind != Fixture::Clean && item.trim().is_empty() {
        return usage(
            json,
            "Name the app with --item ID.",
            "Use the id My SD shows for the app (the fake lab card's app is \"labpad\").",
        );
    }
    let is_real = matches!(target, LabCard::Label(_));
    if is_real && !yes {
        let what = match kind {
            Fixture::Older => format!(
                "This would install \"{item}\" on {} with a few bytes of its main file changed and a record that says an older version, through the journaled writer.",
                target.describe()
            ),
            Fixture::Modified => format!(
                "This would append one byte to a file of \"{item}\" on {}, through the journaled writer.",
                target.describe()
            ),
            Fixture::Clean => format!(
                "This would put back, newest first, every change the lab made to {} and check the card against the baseline.",
                target.describe()
            ),
        };
        return fail(
            json,
            1,
            &format!("{what} It writes a real card, so it needs --yes."),
            "Nothing was written.",
            "Run it again with --yes when you mean it.",
        );
    }
    let mut engine = match engine_for(&target) {
        Ok(e) => e,
        Err(message) => return fail_text(json, &message),
    };
    match kind {
        Fixture::Older | Fixture::Modified => {
            let outcome = if kind == Fixture::Older {
                labfixture::older(&mut *engine, item.trim())
            } else {
                labfixture::modified(&mut *engine, item.trim())
            };
            match outcome {
                Ok(done) => {
                    if json {
                        print_json(&done);
                    } else {
                        println!("{} (run {})", done.detail, done.run);
                        println!(
                            "Put it back with: switch-sd-mgr lab-fixture-clean {}",
                            if is_real {
                                format!("--card card:{} --yes", card_label(&target))
                            } else {
                                format!(
                                    "--dir {}",
                                    dir.as_deref().unwrap_or(Path::new(".")).display()
                                )
                            }
                        );
                    }
                    0
                }
                Err(e) => fail_text(json, &e.message),
            }
        }
        Fixture::Clean => match labfixture::clean(&mut *engine) {
            Ok(done) => {
                let equal = done.equals_baseline != Some(false);
                if json {
                    print_json(&done);
                } else if !done.had_journal {
                    println!(
                        "There is no lab journal for this card, so there is nothing to put back."
                    );
                } else {
                    println!(
                        "{} run(s) put back. {}",
                        done.undone.len(),
                        match (&done.difference, done.equals_baseline) {
                            (Some(d), _) => format!(
                                "The card still differs from the baseline:\n{}",
                                labfiles::render_text(d)
                            ),
                            (None, Some(true)) => {
                                "The card equals the baseline; the lab journal is removed."
                                    .to_string()
                            }
                            _ => String::new(),
                        }
                    );
                }
                i32::from(!equal)
            }
            Err(e) => fail_text(json, &e.message),
        },
    }
}

fn card_label(target: &LabCard) -> String {
    match target {
        LabCard::Label(label) => label.clone(),
        LabCard::Dir(dir) => dir.display().to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// lab-run

pub struct RunArgs {
    pub scenario: String,
    pub target: Option<String>,
    pub dir: Option<PathBuf>,
    pub item: Option<String>,
    pub fake_sources: bool,
    pub real: bool,
    pub report: Option<PathBuf>,
    pub yes: bool,
    pub verbose: bool,
}

#[derive(Serialize)]
struct RunReport<'a> {
    passed: bool,
    mode: &'a str,
    reports: &'a [labrun::Report],
}

fn report_path(args: &RunArgs, label: &str) -> PathBuf {
    args.report.clone().unwrap_or_else(|| {
        let safe: String = label
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        api::lab_reports_dir().join(format!(
            "{}-{}-{safe}.json",
            switch_sd_mgr_lib::core::clock::stamp_now(),
            args.scenario
        ))
    })
}

pub fn run(args: RunArgs, json: bool) -> i32 {
    if args.fake_sources && args.real {
        return usage(
            json,
            "--fake-sources and --real cannot be used together.",
            "Choose the fake sources on a generated lab card (--dir), or --real on a test card (--target card:LABEL).",
        );
    }
    let all = args.scenario == "all";
    if !all && labrun::find(&args.scenario).is_none() {
        return usage(
            json,
            &format!(
                "\"{}\" is not a scenario. The scenarios are: {}, or all.",
                args.scenario,
                labrun::SCENARIOS
                    .iter()
                    .map(|s| s.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "Pick one of them; each is described in docs/TESTING.md.",
        );
    }
    let mut sink = |step: &labrun::StepReport| eprintln!("{}", labrun::format_step(step));
    let (mode, label, result): (&str, String, Result<Vec<labrun::Report>, String>) = match (
        &args.target,
        &args.dir,
    ) {
        (Some(_), Some(_)) => {
            return usage(
                json,
                "Name either --target or --dir, not both.",
                "See lab-run --help.",
            );
        }
        (None, None) => {
            return usage(
                json,
                "Name where the scenario runs: --dir FOLDER (a generated card, fake sources) or --target card:LABEL --real.",
                "See lab-run --help.",
            );
        }
        (None, Some(dir)) => {
            if args.real {
                return fail(
                    json,
                    1,
                    "--real needs a real test card (--target card:LABEL); a folder is only used with the fake sources.",
                    "Nothing was read or changed.",
                    "Use --dir with --fake-sources, or --target card:LABEL with --real.",
                );
            }
            eprintln!(
                "Running {} on a generated lab card in {} with the fake sources (no network, no hardware).",
                args.scenario,
                dir.display()
            );
            let result = if all {
                labrun::run_all_fake(dir, &mut sink)
            } else {
                labrun::run_fake(&args.scenario, dir, &mut sink).map(|r| vec![r])
            };
            ("fake", "fake".to_string(), result)
        }
        (Some(target), None) => {
            let Some(card_name) = cards::card_ref(target) else {
                return usage(
                    json,
                    &format!(
                        "\"{target}\" is not a card name; write it as card:LABEL (never a device letter)."
                    ),
                    "See lab-run --help.",
                );
            };
            if args.fake_sources {
                return fail(
                    json,
                    1,
                    "The fake sources only run on a generated lab card, never on a real card.",
                    "Nothing was read or changed.",
                    "Use --dir FOLDER with --fake-sources, or drop --fake-sources and use --real.",
                );
            }
            if !args.real {
                return fail(
                    json,
                    1,
                    "A scenario on a real card uses the real online sources and writes the card, so it needs --real.",
                    "Nothing was read or changed.",
                    "Add --real (and --yes, and --item ID), or run it on a generated card with --dir.",
                );
            }
            let item = args.item.clone().unwrap_or_default();
            if let Err(e) = RealEngine::new(card_name, false) {
                return fail_text(json, &e.message);
            }
            eprintln!(
                "{}",
                labrun::real_plan_text(&args.scenario, card_name, &item)
            );
            if !args.yes {
                return fail(
                    json,
                    1,
                    "A real scenario writes the card, so it needs --yes.",
                    "Nothing was written.",
                    "Read what it will write above, then run it again with --yes.",
                );
            }
            let result = if all {
                labrun::run_all_real(card_name, &item, args.verbose, &mut sink)
            } else {
                labrun::run_real(&args.scenario, card_name, &item, args.verbose, &mut sink)
                    .map(|r| vec![r])
            };
            ("real", card_name.to_string(), result)
        }
    };
    let reports = match result {
        Ok(reports) => reports,
        Err(message) => return fail_text(json, &message),
    };
    for report in &reports {
        eprintln!("{}", report.summary());
    }
    let passed = reports.iter().all(|r| r.passed);
    let path = report_path(&args, &label);
    let container = RunReport {
        passed,
        mode,
        reports: &reports,
    };
    let mut text = serde_json::to_string_pretty(&container).unwrap_or_default();
    text.push('\n');
    if path.exists() {
        return fail(
            json,
            1,
            &format!(
                "{} already exists, and a report is never overwritten.",
                path.display()
            ),
            "The scenario ran; its steps are above.",
            "Choose another --report file.",
        );
    }
    let saved = utils::atomic_write(&path, text.as_bytes());
    if json {
        print_json(&container);
    } else {
        match &saved {
            Ok(()) => println!("report saved to {}", path.display()),
            Err(e) => eprintln!(
                "[NOTE] the report could not be saved to {}: {e}",
                path.display()
            ),
        }
    }
    i32::from(!passed)
}
