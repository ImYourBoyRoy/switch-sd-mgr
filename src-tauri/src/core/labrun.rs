// ./src-tauri/src/core/labrun.rs
//! The scenario runner: a whole hardware lab, end to end, with every step asserted.
//! Operational Notes: a lab used to be a list of hand-typed commands and a person comparing hash listings. A scenario is the same lab as code:
//! capture the card, plan, build, apply, verify, compare the card's files with what the plan promised, undo, and compare with the baseline,
//! each as a numbered step that is PASS or FAIL in plain words. The scenarios run on a generated lab card with the fake sources (no network, no
//! hardware, the same result everywhere: `run_fake`) or on a real test card with the real sources (`run_real`, which only the person asks for).
//! * `care-install`: install an app the card lacks; exactly the planned files appear; undo returns the exact baseline.
//! * `care-replace`: an older build is placed by the fixture; the plan says "update"; the apply replaces the file; undo returns the fixture state exactly.
//! * `care-refuse-changed`: a program file that no longer matches the card's record is kept (`different_build`), never replaced.
//! * `care-nothing-to-do`: after an install the next plan says there is nothing to change.
//! * `care-set-up`: a blank card (nothing on it but the operating system's own folder) is set up: Atmosphere and Hekate are planned as installs, the card shows exactly the planned files, the next
//!   plan has nothing left to add, and the undo returns the blank baseline (generated card only).
//! * `care-firmware`: the verified firmware is put in the card's `firmware/` folder; the card shows exactly the planned files, a second plan says it is
//!   already there, a changed file makes the undo refuse, and the undo returns the baseline. On a real card it runs only when named (it downloads the real release).
//! * `care-firmware-force`: the firmware into a firmware folder that holds files: refused without approval, with approval every file is saved
//!   first and replaced, and the undo puts each one back exactly (generated card only).
//! * `care-themes`: Home Menu themes are switched off by a move (nothing deleted) and switched back on by the undo (generated card only).
//! * `boot-menu`: the boot menu (Hekate's entries) read in plain words and changed one plan at a time through the one gate: refusals, the default that follows its entry,
//!   byte-exact read-back with only the menu file differing, a stale plan and an out-of-order undo refused, and the undo of every change returning the baseline (generated card only).
//! * `care-interrupt`: the apply is stopped at every boundary; it then resumes to the same card as an uninterrupted run, or rolls back to the
//!   exact baseline (generated card only: a crash is simulated in code).
//! * `emummc-files`: a generated file-based emuMMC (BOOT0, BOOT1 and numbered parts on the card's FAT, a valid encrypted NAND inside; `core::labemummc`): discovery,
//!   the readers through the files, a gap and a wrong-size part refused, a delta built on the files and applied by the file writer, read back, undone byte for
//!   byte, and a restore from a backup image onto a copy (generated files only: it makes its own, in the folder given).
//!
//! Every scenario ends by putting the lab's changes back (the lab journal on this computer) and checking the card's manifest equals the baseline,
//! also after a failed step. Nothing here opens a card for writing: the engine does, through the one gate (`labengine`, `api::lab_apply`).
use super::bootmenu;
use super::carefirmware;
use super::carewrite::{self, Boundary, Hooks, RECORD_REL};
use super::labemummc;
use super::labengine::{EngineError, FakeEngine, LabEngine, RealEngine};
use super::labfake::{self, CardAge};
use super::labfiles::{self, Manifest};
use super::labfixture;
use serde::Serialize;
use std::cell::Cell;
use std::path::Path;

/// One checked step of a scenario.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StepReport {
    pub n: usize,
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// The line a person reads for one step.
pub fn format_step(step: &StepReport) -> String {
    format!(
        "{}  {:>2}. {}{}",
        if step.passed { "PASS" } else { "FAIL" },
        step.n,
        step.name,
        if step.detail.is_empty() {
            String::new()
        } else {
            format!(" - {}", step.detail)
        }
    )
}

/// The result of one scenario.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Report {
    pub scenario: String,
    pub about: String,
    /// `fake` (generated card, fake sources) or `real` (a test card, the real sources).
    pub mode: String,
    pub target: String,
    pub item: String,
    pub passed: bool,
    pub steps: Vec<StepReport>,
    pub started_at: String,
    pub finished_at: String,
    pub tool: String,
}

impl Report {
    /// `PASS` or `FAIL` with the counts, in one line.
    pub fn summary(&self) -> String {
        let failed = self.steps.iter().filter(|s| !s.passed).count();
        if self.passed {
            format!(
                "RESULT: PASS - {} ({} steps, {} mode)",
                self.scenario,
                self.steps.len(),
                self.mode
            )
        } else {
            format!(
                "RESULT: FAIL - {} ({failed} of {} steps failed, {} mode)",
                self.scenario,
                self.steps.len(),
                self.mode
            )
        }
    }
}

/// The scenario stopped after a failed step (the step is already recorded).
pub struct Stop;

/// Records the steps of one scenario and tells a sink about each as it happens.
pub struct Rec<'a> {
    steps: Vec<StepReport>,
    sink: &'a mut dyn FnMut(&StepReport),
}

impl<'a> Rec<'a> {
    pub fn new(sink: &'a mut dyn FnMut(&StepReport)) -> Self {
        Self {
            steps: Vec::new(),
            sink,
        }
    }

    fn add(&mut self, name: &str, passed: bool, detail: String) {
        let step = StepReport {
            n: self.steps.len() + 1,
            name: name.to_string(),
            passed,
            detail,
        };
        (self.sink)(&step);
        self.steps.push(step);
    }

    /// A step that produced a value: `Ok((value, detail))` is a PASS, `Err(detail)` a FAIL that stops the scenario.
    pub fn run<T>(&mut self, name: &str, result: Result<(T, String), String>) -> Result<T, Stop> {
        match result {
            Ok((value, detail)) => {
                self.add(name, true, detail);
                Ok(value)
            }
            Err(detail) => {
                self.add(name, false, detail);
                Err(Stop)
            }
        }
    }

    /// A step with no value.
    pub fn check(&mut self, name: &str, result: Result<String, String>) -> Result<(), Stop> {
        self.run(name, result.map(|detail| ((), detail)))
    }
}

fn eng(error: EngineError) -> String {
    error.message
}

fn tidy(text: &str) -> String {
    text.trim().replace('\n', "; ")
}

// ---------------------------------------------------------------------------------------------
// Comparisons used by the scenarios

/// The card now equals `expected` (every file, every hash, every folder).
fn same_as(engine: &dyn LabEngine, expected: &Manifest, what: &str) -> Result<String, String> {
    let now = labfixture::snapshot(engine).map_err(eng)?;
    let diff = labfiles::diff(expected, &now);
    if diff.identical {
        Ok(format!(
            "{what}: identical ({} files, every hash equal)",
            now.files.len()
        ))
    } else {
        Err(format!(
            "{what} differs: {}",
            tidy(&labfiles::render_text(&diff))
        ))
    }
}

/// `after` differs from `before` by exactly what the build listed: the created, replaced and removed files, and the theme folders moved
/// intact (the same bytes under `contents_quarantine`).
fn expect_changes(
    before: &Manifest,
    after: &Manifest,
    build: &super::labengine::BuildView,
) -> Result<String, String> {
    let mut added = build.paths("create");
    let mut removed = build.paths("remove");
    let replaced = build.paths("replace");
    let mut moved = 0usize;
    for id in build.paths("switch_off") {
        let id = id.to_ascii_uppercase();
        let live = format!("atmosphere/contents/{id}/");
        let parked = format!("atmosphere/contents_quarantine/{id}/");
        for file in before.files.iter().filter(|f| f.path.starts_with(&live)) {
            let new_path = format!("{parked}{}", &file.path[live.len()..]);
            match after.files.iter().find(|a| a.path == new_path) {
                Some(a) if a.sha256 == file.sha256 && a.size == file.size => {}
                _ => {
                    return Err(format!(
                        "{} was not moved intact to {new_path} (a theme is switched off by moving it, never by deleting it)",
                        file.path
                    ));
                }
            }
            removed.push(file.path.clone());
            added.push(new_path);
            moved += 1;
        }
    }
    added.sort();
    removed.sort();
    let diff = labfiles::diff(before, after);
    let (got_added, got_removed, got_changed) = diff.paths();
    let mut problems = Vec::new();
    for (what, wanted, got) in [
        ("added", &added, &got_added),
        ("removed", &removed, &got_removed),
        ("changed", &replaced, &got_changed),
    ] {
        if wanted != got {
            problems.push(format!(
                "the card shows {what} files {got:?} but the plan promised {wanted:?}"
            ));
        }
    }
    if problems.is_empty() {
        Ok(format!(
            "exactly the planned files changed: {} added, {} replaced, {} removed{}",
            added.len() - moved,
            replaced.len(),
            removed.len() - moved,
            if moved > 0 {
                format!(", {moved} theme files moved intact")
            } else {
                String::new()
            }
        ))
    } else {
        Err(problems.join("; "))
    }
}

/// What a scenario works with.
pub struct Ctx<'a> {
    pub engine: &'a mut dyn LabEngine,
    pub item: String,
    pub base: Manifest,
}

type ScenarioFn = fn(&mut Ctx, &mut Rec) -> Result<(), Stop>;

// ---------------------------------------------------------------------------------------------
// Shared steps

/// Plan the install of the item and check it is one executable install step. Returns the plan.
fn plan_install(c: &mut Ctx, rec: &mut Rec) -> Result<super::labengine::PlanView, Stop> {
    let item = c.item.clone();
    let result = (|| {
        let plan = c.engine.plan(std::slice::from_ref(&item)).map_err(eng)?;
        match plan.step(&item) {
            Some(step) if step.action == "install" && plan.executable => {
                let detail = format!(
                    "the plan says: install {item} {} ({} files)",
                    step.to.clone().unwrap_or_default(),
                    step.changes.len()
                );
                Ok((plan.clone(), detail))
            }
            Some(step) => Err(format!(
                "the plan for {item} is \"{}\" (executable: {}); this scenario needs a card that does not have {item} yet",
                step.action, plan.executable
            )),
            None => Err(format!(
                "the plan has no step for {item}: {}",
                plan.left_out_code(&item).map_or_else(
                    || plan.sentence.clone(),
                    |l| format!("{} ({})", l.what_happened, l.code)
                )
            )),
        }
    })();
    rec.run(&format!("Plan the install of {item}"), result)
}

/// Build the plan's files on this computer and check the card was not touched by planning and building.
fn build_untouched(
    c: &mut Ctx,
    rec: &mut Rec,
    plan_hash: &str,
    expected: &Manifest,
) -> Result<super::labengine::BuildView, Stop> {
    let result = (|| {
        let build = c.engine.build(plan_hash).map_err(eng)?;
        if build.ops.is_empty() {
            return Err("the build staged nothing".to_string());
        }
        let detail = format!(
            "staged {} files on this computer: {} to create, {} to replace, {} to remove",
            build.ops.len(),
            build.paths("create").len(),
            build.paths("replace").len(),
            build.paths("remove").len()
        );
        Ok((build, detail))
    })();
    let build = rec.run(
        "Build the files on this computer (download, prove, unpack)",
        result,
    )?;
    rec.check(
        "Planning and building changed nothing on the card",
        same_as(&*c.engine, expected, "the card"),
    )?;
    Ok(build)
}

/// Apply the plan, remember the run in the lab journal, and check the writer did what the build listed.
fn apply_checked(
    c: &mut Ctx,
    rec: &mut Rec,
    plan_hash: &str,
    build: &super::labengine::BuildView,
) -> Result<String, Stop> {
    let item = c.item.clone();
    let result = (|| {
        let applied = c.engine.apply(plan_hash).map_err(eng)?;
        labfixture::note_run(
            &*c.engine,
            "apply",
            &applied.run,
            &item,
            None,
            "the plan was applied",
        )
        .map_err(eng)?;
        let wanted = build.paths("create").len() + build.paths("replace").len();
        if applied.files_written != wanted || applied.files_removed != build.paths("remove").len() {
            return Err(format!(
                "the writer reports {} files written and {} removed, but the build listed {} and {}",
                applied.files_written,
                applied.files_removed,
                wanted,
                build.paths("remove").len()
            ));
        }
        let detail = format!(
            "run {}: {} files written, {} removed, {} themes switched off",
            applied.run, applied.files_written, applied.files_removed, applied.themes_switched_off
        );
        Ok((applied.run.clone(), detail))
    })();
    rec.run(
        "Apply the plan to the card (journal first, every replaced file saved first)",
        result,
    )
}

/// Verify a run: every file is as the run made it.
fn verify_checked(c: &mut Ctx, rec: &mut Rec, run: &str) -> Result<(), Stop> {
    let result = (|| {
        let view = c.engine.verify(run).map_err(eng)?;
        if !view.mismatches.is_empty() {
            return Err(format!(
                "not as the update made them: {}",
                view.mismatches.join(", ")
            ));
        }
        if view.now_current == Some(false) {
            return Err(
                "every file is right, but the card's status does not show the item current"
                    .to_string(),
            );
        }
        Ok(format!(
            "{} of {} checks ok{}",
            view.ok,
            view.checked,
            match view.now_current {
                Some(true) => ", and the card's status shows it current",
                _ => "",
            }
        ))
    })();
    rec.check(
        "Verify the card against the run (every file's hash)",
        result,
    )
}

/// Undo a run and remember it in the lab journal.
fn undo_checked(c: &mut Ctx, rec: &mut Rec, run: &str, what: &str) -> Result<(), Stop> {
    let result = (|| {
        let undone = c.engine.undo(run).map_err(eng)?;
        labfixture::note_undone(&*c.engine, run).map_err(eng)?;
        if undone.state != "undone" {
            return Err(format!(
                "the undo ended as \"{}\", not \"undone\"",
                undone.state
            ));
        }
        Ok(format!(
            "{} files restored, {} added files removed, {} themes switched back on",
            undone.files_restored, undone.files_removed, undone.themes_switched_on
        ))
    })();
    rec.check(what, result)
}

fn snapshot_of(c: &Ctx) -> Result<Manifest, String> {
    labfixture::snapshot(&*c.engine).map_err(eng)
}

// ---------------------------------------------------------------------------------------------
// The scenarios

fn care_install(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let before = c.base.clone();
    let plan = plan_install(c, rec)?;
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    rec.check(
        "The build only creates files (and the card's record)",
        if build.paths("remove").is_empty()
            && build.paths("replace").iter().all(|p| p == RECORD_REL)
        {
            Ok(format!("{} files to create", build.paths("create").len()))
        } else {
            Err(format!(
                "an install must not replace or remove files, but the build lists replace {:?} and remove {:?}",
                build.paths("replace"),
                build.paths("remove")
            ))
        },
    )?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "The card shows exactly the planned files and nothing else",
        expect_changes(&before, &after, &build),
    )?;
    undo_checked(
        c,
        rec,
        &run,
        "Undo the apply (every added file removed, folders pruned)",
    )?;
    rec.check(
        "After the undo the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

fn care_replace(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let item = c.item.clone();
    let fixture = rec.run(
        &format!("Place an older build of {item} (the lab fixture)"),
        labfixture::older(&mut *c.engine, &item)
            .map_err(eng)
            .map(|f| {
                let detail = f.detail.clone();
                (f, detail)
            }),
    )?;
    let state = rec.run(
        "Look at the card with the older build on it",
        snapshot_of(c).and_then(|m| {
            let diff = labfiles::diff(&c.base, &m);
            if diff.added.is_empty() || !diff.removed.is_empty() || !diff.changed.is_empty() {
                Err(format!(
                    "the fixture should only add files: {}",
                    tidy(&labfiles::render_text(&diff))
                ))
            } else {
                let detail = format!("the fixture added {} files", diff.added.len());
                Ok((m, detail))
            }
        }),
    )?;
    let plan = {
        let result = (|| {
            let plan = c.engine.plan(std::slice::from_ref(&item)).map_err(eng)?;
            let step = plan
                .step(&item)
                .ok_or_else(|| format!("the plan has no step for {item}: {}", plan.sentence))?;
            if step.action != "update" || !plan.executable {
                return Err(format!(
                    "the plan says \"{}\" (executable: {}), not an update",
                    step.action, plan.executable
                ));
            }
            if step.from != fixture.recorded_version {
                return Err(format!(
                    "the plan updates from {:?}, but the card's record says {:?}",
                    step.from, fixture.recorded_version
                ));
            }
            if !step
                .changes
                .iter()
                .any(|(path, action)| *path == fixture.path && action == "replace")
            {
                return Err(format!(
                    "the plan does not replace {} (it lists {:?})",
                    fixture.path, step.changes
                ));
            }
            let detail = format!(
                "the plan says: update {item} {} to {} (replaces {})",
                step.from.clone().unwrap_or_default(),
                step.to.clone().unwrap_or_default(),
                fixture.path
            );
            Ok((plan.clone(), detail))
        })();
        rec.run(&format!("Plan again: it must say update {item}"), result)?
    };
    let build = build_untouched(c, rec, &plan.plan_hash, &state)?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "The card shows exactly the planned changes (the program file replaced, the record updated)",
        expect_changes(&state, &after, &build),
    )?;
    undo_checked(c, rec, &run, "Undo the update")?;
    rec.check(
        "After the undo the card equals the older-build state exactly",
        same_as(&*c.engine, &state, "the card"),
    )
}

fn care_refuse_changed(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let item = c.item.clone();
    rec.check(
        &format!("Place an older build of {item} (the lab fixture)"),
        labfixture::older(&mut *c.engine, &item)
            .map_err(eng)
            .map(|f| f.detail),
    )?;
    let modified = rec.run(
        "Change the program file by one byte, so it no longer matches the card's record",
        labfixture::modified(&mut *c.engine, &item)
            .map_err(eng)
            .map(|f| {
                let detail = f.detail.clone();
                (f, detail)
            }),
    )?;
    let state = rec.run(
        "Look at the card with the changed file on it",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    let result = (|| {
        let plan = c.engine.plan(std::slice::from_ref(&item)).map_err(eng)?;
        if plan.executable || plan.step(&item).is_some() {
            return Err(format!(
                "the plan would change {item} although {} was changed by someone (steps: {:?})",
                modified.path, plan.steps
            ));
        }
        match plan.left_out_code(&item) {
            Some(left) if left.code == "different_build" => Ok((
                (),
                format!(
                    "left out as \"different_build\": {}",
                    tidy(&left.what_happened)
                ),
            )),
            Some(left) => Err(format!(
                "{item} was left out, but as \"{}\" and not as a different build: {}",
                left.code,
                tidy(&left.what_happened)
            )),
            None => Err(format!(
                "{item} is neither planned nor explained: {}",
                plan.sentence
            )),
        }
    })();
    rec.run(
        "Plan: the changed file must be kept, with the reason (different_build)",
        result,
    )?;
    rec.check(
        "Planning changed nothing on the card",
        same_as(&*c.engine, &state, "the card"),
    )
}

fn care_nothing_to_do(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let item = c.item.clone();
    let before = c.base.clone();
    let plan = plan_install(c, rec)?;
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let installed = rec.run(
        "Look at the card with the item installed",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    let result = (|| {
        let again = c.engine.plan(std::slice::from_ref(&item)).map_err(eng)?;
        if again.executable || !again.steps.is_empty() {
            return Err(format!(
                "the second plan still wants to change something: {:?}",
                again.steps
            ));
        }
        if again.sentence != "Nothing to change: everything checks out." {
            return Err(format!("the second plan says \"{}\"", again.sentence));
        }
        let why = again
            .left_out_code(&item)
            .map_or_else(|| "no reason listed".to_string(), |l| l.code.clone());
        Ok(((), format!("\"{}\" (reason: {why})", again.sentence)))
    })();
    rec.run("Plan again: there must be nothing to change", result)?;
    rec.check(
        "The second plan changed nothing on the card",
        same_as(&*c.engine, &installed, "the card"),
    )?;
    undo_checked(c, rec, &run, "Undo the install")?;
    rec.check(
        "After the undo the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

fn care_set_up(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let before = c.base.clone();
    rec.check(
        "The card is blank: nothing on it but the lab marker and the operating system's own folder",
        if before
            .files
            .iter()
            .all(|f| f.path == labfake::MARKER || f.path.starts_with("System Volume Information"))
        {
            Ok(format!("{} files", before.files.len()))
        } else {
            Err("the generated card is not blank".to_string())
        },
    )?;
    let plan = {
        let result = (|| {
            let plan = c.engine.plan(&[]).map_err(eng)?;
            let ids: Vec<&str> = plan.steps.iter().map(|s| s.id.as_str()).collect();
            let installs = plan.steps.iter().all(|s| s.action == "install");
            if !plan.executable || ids != ["atmosphere", "hekate"] || !installs {
                return Err(format!(
                    "expected Atmosphere and Hekate as installs and nothing else; the plan has steps {ids:?} (executable: {})",
                    plan.executable
                ));
            }
            Ok((plan.clone(), format!("steps {ids:?}, both installs")))
        })();
        rec.run("Plan: a blank card gets Atmosphere and Hekate", result)?
    };
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    rec.check(
        "The build only creates files (and the card's record)",
        if build.paths("remove").is_empty()
            && build.paths("switch_off").is_empty()
            && build.paths("replace").iter().all(|p| p == RECORD_REL)
            && build.paths("create").iter().any(|p| p == "atmosphere/package3")
            && build.paths("create").iter().any(|p| p == "bootloader/update.bin")
        {
            Ok(format!("{} files to create", build.paths("create").len()))
        } else {
            Err(format!(
                "a set-up only creates files, with Atmosphere's and Hekate's start-up files among them; the build lists replace {:?}, remove {:?}",
                build.paths("replace"),
                build.paths("remove")
            ))
        },
    )?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "The card shows exactly the planned files and nothing else",
        expect_changes(&before, &after, &build),
    )?;
    rec.check(
        "The next plan has nothing left to add for the start-up files",
        c.engine.plan(&[]).map_err(eng).and_then(|next| {
            let ids: Vec<&str> = next.steps.iter().map(|s| s.id.as_str()).collect();
            if ids.contains(&"atmosphere") || ids.contains(&"hekate") {
                Err(format!("the next plan still has steps {ids:?}"))
            } else {
                Ok(format!("steps {ids:?}"))
            }
        }),
    )?;
    undo_checked(
        c,
        rec,
        &run,
        "Undo the set-up (every added file removed, folders pruned)",
    )?;
    rec.check(
        "After the undo the card is blank again and equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

fn care_tidy(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let before = c.base.clone();
    let signature_files = [
        "atmosphere/exefs_patches/es_patches/x.ips",
        "atmosphere/exefs_patches/nfim_ctest/y.ips",
        "atmosphere/kip_patches/fs_patches/z.ips",
    ];
    let own = "atmosphere/exefs_patches/bluetooth_patches/keep.ips";
    let registered = labfake::TIDY_REGISTERED;
    let kept_folder = format!("{registered}/{}", labfake::TIDY_KEPT_FOLDER);
    let empty: Vec<String> = (0..labfake::TIDY_EMPTY_FOLDERS)
        .map(|n| format!("{registered}/{:08X}", 0x10 + n))
        .collect();
    rec.check(
        "The card has sys-patch, old signature patches next to the person's own patch, and empty hash folders next to one that holds a game file",
        {
            let has_file = |p: &str| before.files.iter().any(|f| f.path == p);
            let has_dir = |p: &str| before.dirs.iter().any(|d| d == p);
            if signature_files.iter().all(|p| has_file(p))
                && has_file(own)
                && has_file("atmosphere/contents/420000000000000B/exefs.nsp")
                && empty.iter().all(|p| has_dir(p))
                && has_dir(&kept_folder)
            {
                Ok(format!(
                    "{} signature files, 1 own patch, {} empty folders",
                    signature_files.len(),
                    empty.len()
                ))
            } else {
                Err("the generated card is not the tidy-up card".to_string())
            }
        },
    )?;
    rec.check(
        "An unknown tidy-up is refused in three parts before anything is planned",
        match c.engine.plan_tidy(&["everything".to_string()]) {
            Err(e) if e.code == "tidy_unknown" && e.message.contains("Nothing was changed") => {
                Ok(e.message.clone())
            }
            Err(e) => Err(format!(
                "refused with the wrong code or words: {} {}",
                e.code, e.message
            )),
            Ok(_) => Err("an unknown tidy-up was planned".to_string()),
        },
    )?;
    let plan = {
        let result = (|| {
            let plan = c
                .engine
                .plan_tidy(&["static_patches".to_string(), "empty_folders".to_string()])
                .map_err(eng)?;
            let ids: Vec<&str> = plan.steps.iter().map(|s| s.id.as_str()).collect();
            if !plan.executable
                || ids != ["static_patches", "empty_folders"]
                || !plan.steps.iter().all(|s| s.action == "remove")
            {
                return Err(format!(
                    "expected the two tidy-ups as removals and nothing else; the plan has steps {ids:?} (executable: {}) and left out {:?}",
                    plan.executable,
                    plan.left_out
                        .iter()
                        .map(|l| l.code.as_str())
                        .collect::<Vec<_>>()
                ));
            }
            let statics = plan.step("static_patches").expect("checked");
            let files: Vec<&str> = statics
                .changes
                .iter()
                .filter(|(p, _)| !p.ends_with('/'))
                .map(|(p, _)| p.as_str())
                .collect();
            let mut want = signature_files.to_vec();
            want.sort_unstable();
            let mut got = files.clone();
            got.sort_unstable();
            if got != want {
                return Err(format!(
                    "the old signature patches step lists files {got:?}, expected exactly {want:?} (the person's own patch must never be listed)"
                ));
            }
            let folders: Vec<&str> = statics
                .changes
                .iter()
                .filter(|(p, _)| p.ends_with('/'))
                .map(|(p, _)| p.as_str())
                .collect();
            if folders.contains(&"atmosphere/exefs_patches/")
                || !folders.contains(&"atmosphere/kip_patches/")
                || !folders.contains(&"atmosphere/exefs_patches/es_patches/")
            {
                return Err(format!(
                    "the folders listed are {folders:?}: the signature folders and the emptied kip_patches must go, exefs_patches (it holds the person's own patch) must stay"
                ));
            }
            let empties = plan.step("empty_folders").expect("checked");
            let mut listed: Vec<String> = empties
                .changes
                .iter()
                .map(|(p, _)| p.trim_end_matches('/').to_string())
                .collect();
            listed.sort();
            if listed != empty {
                return Err(format!(
                    "the empty folders step lists {listed:?}, expected {empty:?} (the folder with a game file must stay)"
                ));
            }
            Ok((
                plan.clone(),
                format!(
                    "steps {ids:?}: {} files, {} folders",
                    files.len(),
                    folders.len() + listed.len()
                ),
            ))
        })();
        rec.run(
            "Plan the tidy-up of both (old signature patches, empty folders)",
            result,
        )?
    };
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    rec.check(
        "The build only removes the three signature files and the emptied folders",
        {
            let folders = build.paths("remove_folder");
            let ok = build.paths("remove") == {
                let mut w: Vec<String> = signature_files.iter().map(|s| s.to_string()).collect();
                w.sort();
                w
            } && build.paths("create").is_empty()
                && build.paths("replace").is_empty()
                && folders.len() == 4 + empty.len()
                && !folders.iter().any(|f| f.contains("bluetooth"));
            if ok {
                Ok(format!(
                    "{} files and {} folders to remove",
                    build.paths("remove").len(),
                    folders.len()
                ))
            } else {
                Err(format!(
                    "unexpected operations: remove {:?}, folders {folders:?}, create {:?}",
                    build.paths("remove"),
                    build.paths("create")
                ))
            }
        },
    )?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files, {} folders", m.files.len(), m.dirs.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "Exactly the planned files are gone and nothing else changed",
        expect_changes(&before, &after, &build),
    )?;
    rec.check(
        "The signature folders and the empty folders are gone, the person's own patch, its folder, the folder that holds a game file and the folder with the person's patches stay",
        {
            let diff = labfiles::diff(&before, &after);
            let mut gone: Vec<String> = diff.dirs_removed.clone();
            gone.sort();
            let mut want: Vec<String> = vec![
                "atmosphere/exefs_patches/es_patches".to_string(),
                "atmosphere/exefs_patches/nfim_ctest".to_string(),
                "atmosphere/kip_patches".to_string(),
                "atmosphere/kip_patches/fs_patches".to_string(),
            ];
            want.extend(empty.iter().cloned());
            want.sort();
            let own_same = |m: &Manifest| m.files.iter().find(|f| f.path == own).map(|f| f.sha256.clone());
            let nca_kept = after.files.iter().any(|f| f.path.starts_with(&format!("{kept_folder}/")));
            if gone != want {
                Err(format!("the folders that went are {gone:?}, expected {want:?}"))
            } else if !diff.dirs_added.is_empty() {
                Err(format!("folders appeared: {:?}", diff.dirs_added))
            } else if own_same(&before) != own_same(&after) || own_same(&after).is_none() {
                Err("the person's own patch changed or is gone".to_string())
            } else if !after.dirs.iter().any(|d| d == "atmosphere/exefs_patches" ) || !nca_kept {
                Err("exefs_patches or the folder with the game file is gone".to_string())
            } else {
                Ok(format!("{} folders removed, own patch intact", gone.len()))
            }
        },
    )?;
    rec.check(
        "The next tidy plan has nothing left to remove (both are left out in three parts)",
        c.engine
            .plan_tidy(&["static_patches".to_string(), "empty_folders".to_string()])
            .map_err(eng)
            .and_then(|next| {
                let codes: Vec<&str> = next.left_out.iter().map(|l| l.code.as_str()).collect();
                if next.steps.is_empty()
                    && !next.executable
                    && codes == ["tidy_nothing", "tidy_nothing"]
                {
                    Ok(format!("left out: {codes:?}"))
                } else {
                    Err(format!(
                        "steps {:?}, left out {codes:?}",
                        next.steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>()
                    ))
                }
            }),
    )?;
    undo_checked(
        c,
        rec,
        &run,
        "Undo the tidy-up (every removed file back from its saved copy, every folder made again)",
    )?;
    rec.check(
        "After the undo the card equals the baseline, folders included",
        same_as(&*c.engine, &before, "the card"),
    )
}

fn care_themes(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let before = c.base.clone();
    rec.check(
        "The card has a Home Menu theme",
        if before.files.iter().any(|f| {
            f.path
                .starts_with(&format!("atmosphere/contents/{}/", labfake::THEME_ID))
        }) {
            Ok(format!("theme {} is on the card", labfake::THEME_ID))
        } else {
            Err("the card has no theme folder to switch off".to_string())
        },
    )?;
    let plan = {
        let result = (|| {
            let plan = c.engine.plan(&[]).map_err(eng)?;
            let ids: Vec<&str> = plan.steps.iter().map(|s| s.id.as_str()).collect();
            if !plan.executable
                || ids.first() != Some(&"themes")
                || !ids.contains(&"atmosphere")
                || !ids.contains(&"hekate")
                || plan.themes != 1
            {
                return Err(format!(
                    "expected themes first, then Atmosphere and Hekate, with one theme switched off; the plan has steps {ids:?} and {} themes (executable: {})",
                    plan.themes, plan.executable
                ));
            }
            Ok((
                plan.clone(),
                format!("steps {ids:?}; {} theme is switched off first", plan.themes),
            ))
        })();
        rec.run(
            "Plan: the theme is switched off first, then Atmosphere and Hekate are updated",
            result,
        )?
    };
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    rec.check(
        "The build lists the theme as switched off",
        if build.paths("switch_off") == vec![labfake::THEME_ID.to_string()] {
            Ok(format!("{} files in all", build.ops.len()))
        } else {
            Err(format!(
                "the build's theme operations are {:?}",
                build.paths("switch_off")
            ))
        },
    )?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "The theme was moved to contents_quarantine intact (nothing deleted) and the update changed what was planned",
        expect_changes(&before, &after, &build),
    )?;
    undo_checked(c, rec, &run, "Undo: the theme is switched back on")?;
    rec.check(
        "After the undo the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

/// Plans one boot menu change on the card, stages it and applies it through the engine (the one gate). Checks that the plan could be made, that the
/// card reads back exactly as the plan promised, and that the card's files differ from before by exactly the menu file. Returns the run and the plan.
fn boot_apply(
    c: &mut Ctx,
    rec: &mut Rec,
    name: &str,
    change: &bootmenu::BootChange,
) -> Result<(String, bootmenu::PlanCore), Stop> {
    let before = snapshot_of(c).map_err(|detail| {
        rec.add(name, false, detail);
        Stop
    })?;
    let result = (|| {
        let root = c.engine.root().map_err(eng)?;
        let identity = c.engine.identity().map_err(eng)?;
        let plan = bootmenu::plan_change(&bootmenu::CardInfo::from_folder(&root), change);
        if !plan.executable() {
            return Err(format!(
                "the plan cannot be made: {}",
                plan.refusals
                    .first()
                    .map_or_else(|| plan.sentence.clone(), |n| n.what_happened.clone())
            ));
        }
        let hash = bootmenu::plan_hash(&identity, change, &plan.files);
        let stage = c.engine.stage(&hash);
        bootmenu::build_stage(
            &stage,
            &identity,
            &hash,
            &plan.files,
            &crate::core::clock::now_rfc3339(),
        )?;
        let applied = c.engine.apply_stage(&stage, &Hooks::none()).map_err(eng)?;
        labfixture::note_run(
            &*c.engine,
            "apply",
            &applied.run,
            bootmenu::ITEM_ID,
            None,
            &plan.sentence,
        )
        .map_err(eng)?;
        let verified = bootmenu::verify_files(&root, &plan.files);
        if !verified.ok || !verified.unknown_content_preserved {
            return Err(format!(
                "the menu file read back from the card is not what the plan promised (hash equal: {}, untouched lines intact: {})",
                verified.ok, verified.unknown_content_preserved
            ));
        }
        let after = snapshot_of(c)?;
        let diff = labfiles::diff(&before, &after);
        let (added, removed, changed) = diff.paths();
        if !added.is_empty()
            || !removed.is_empty()
            || changed != vec![bootmenu::MAIN_INI.to_string()]
        {
            return Err(format!(
                "the card differs from before by {added:?} added, {removed:?} removed, {changed:?} changed, not by the menu file alone"
            ));
        }
        let detail = format!(
            "{} ({} lines kept, {} changed; read back equal; only {} differs)",
            plan.sentence,
            verified.lines_kept,
            verified.lines_changed,
            bootmenu::MAIN_INI
        );
        Ok(((applied.run, plan), detail))
    })();
    rec.run(name, result)
}

/// The boot menu on a generated card: the menu is read in plain words, an emuMMC entry is refused on a card with no emuMMC (nothing written),
/// a SysNAND entry is added as the default, a stock entry is added with its warning and moved (the default follows its entry), one entry is renamed,
/// removed and the waiting time changed, each change applied through the one gate and read back byte for byte with only the menu file differing;
/// a stale plan is refused, an undo of an older change is refused while a later one is on the card, and undoing every change in reverse
/// order returns the baseline exactly.
fn boot_menu(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    use super::bootmenu::{BootChange, CardInfo};
    let before = c.base.clone();
    let root = c.engine.root().map_err(|e| {
        rec.add("Find the card's folder", false, e.message);
        Stop
    })?;
    let first = bootmenu::status(&CardInfo::from_folder(&root));
    rec.check(
        "Read the boot menu: Hekate is there and its menu file has no entries yet",
        if first.state == "no_entries" && first.files.len() == 1 && first.entries.is_empty() {
            Ok(format!(
                "{} ({} bytes, {} line endings)",
                first.summary, first.files[0].bytes, first.files[0].line_endings
            ))
        } else {
            Err(format!(
                "expected a menu file with no entries, got state {} with {} entries",
                first.state,
                first.entries.len()
            ))
        },
    )?;
    rec.check(
        "An emuMMC entry is refused on a card with no emuMMC, and nothing is written",
        {
            let plan = bootmenu::plan_change(
                &CardInfo::from_folder(&root),
                &BootChange::Add {
                    template: "emummc".into(),
                    name: None,
                    caption: None,
                    icon: None,
                    make_default: false,
                },
            );
            match plan.refusals.first() {
                Some(n) if n.code == "no_emummc" && plan.files.is_empty() => {
                    same_as(&*c.engine, &before, "the card")
                }
                other => Err(format!(
                    "expected the refusal no_emummc, got {:?}",
                    other.map(|n| n.code.clone())
                )),
            }
        },
    )?;
    let (run1, _) = boot_apply(
        c,
        rec,
        "Add a SysNAND entry that starts by itself",
        &BootChange::Add {
            template: "sysnand".into(),
            name: None,
            caption: Some("Lab: update the console".into()),
            icon: None,
            make_default: true,
        },
    )?;
    let second = bootmenu::status(&CardInfo::from_folder(&root));
    rec.check(
        "The menu now has the SysNAND entry, and it starts by itself",
        match (second.entries.first(), &second.default) {
            (Some(e), Some(d))
                if second.entries.len() == 1
                    && e.kind == "sysnand_cfw"
                    && d.name == e.name
                    && second.autoboot == 1 =>
            {
                Ok(format!(
                    "\"{}\" ({}) is number {} and the default",
                    e.name, e.kind_words, e.position
                ))
            }
            _ => Err(format!(
                "unexpected menu: {} entries, default {:?}",
                second.entries.len(),
                second.default.as_ref().map(|d| d.name.clone())
            )),
        },
    )?;
    let (run2, plan2) = boot_apply(
        c,
        rec,
        "Add the original firmware entry (it carries the fuse warning and is never the default)",
        &BootChange::Add {
            template: "stock".into(),
            name: None,
            caption: None,
            icon: None,
            make_default: false,
        },
    )?;
    rec.check(
        "The plan for the original firmware entry carried the fuse warning",
        if plan2.warnings.iter().any(|w| w.code == "stock_fuses") {
            Ok("stock_fuses".to_string())
        } else {
            Err("no fuse warning".to_string())
        },
    )?;
    let stock_id = bootmenu::status(&CardInfo::from_folder(&root))
        .entries
        .iter()
        .find(|e| e.kind == "stock")
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let refused = bootmenu::plan_change(
        &CardInfo::from_folder(&root),
        &BootChange::SetDefault {
            entry: stock_id.clone(),
        },
    );
    rec.check(
        "The original firmware entry cannot be made the default",
        match refused.refusals.first() {
            Some(n) if n.code == "stock_not_default" => Ok(n.what_happened.clone()),
            _ => Err("it was not refused".to_string()),
        },
    )?;
    let (run3, _) = boot_apply(
        c,
        rec,
        "Move the original firmware entry up: the default follows its own entry",
        &BootChange::MoveUp { entry: stock_id },
    )?;
    rec.check(
        "After the move the default is still the SysNAND entry (its number is now 2)",
        {
            let s = bootmenu::status(&CardInfo::from_folder(&root));
            match &s.default {
                Some(d)
                    if d.position == 2
                        && s.autoboot == 2
                        && s.entries[d.position - 1].kind == "sysnand_cfw" =>
                {
                    Ok(format!("autoboot={} points at \"{}\"", s.autoboot, d.name))
                }
                other => Err(format!(
                    "the default is {:?} with autoboot={}",
                    other.as_ref().map(|d| d.name.clone()),
                    s.autoboot
                )),
            }
        },
    )?;
    let sysnand_id = bootmenu::status(&CardInfo::from_folder(&root))
        .entries
        .iter()
        .find(|e| e.kind == "sysnand_cfw")
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let (run4, _) = boot_apply(
        c,
        rec,
        "Rename the SysNAND entry",
        &BootChange::Rename {
            entry: sysnand_id,
            name: "Update my console".into(),
        },
    )?;
    let (run5, _) = boot_apply(
        c,
        rec,
        "Make the menu wait 5 seconds",
        &BootChange::Wait { seconds: 5 },
    )?;
    let stock_id = bootmenu::status(&CardInfo::from_folder(&root))
        .entries
        .iter()
        .find(|e| e.kind == "stock")
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let (run6, _) = boot_apply(
        c,
        rec,
        "Remove the original firmware entry: the default follows its own entry again",
        &BootChange::Remove { entry: stock_id },
    )?;
    rec.check(
        "The menu has one entry again, still the default, and the waiting time is 5 seconds",
        {
            let s = bootmenu::status(&CardInfo::from_folder(&root));
            if s.entries.len() == 1
                && s.entries[0].is_default
                && s.autoboot == 1
                && s.wait_seconds == 5
                && s.entries[0].name == "Update my console"
            {
                Ok(s.summary.clone())
            } else {
                Err(format!("unexpected menu: {}", s.summary))
            }
        },
    )?;
    let last = bootmenu::status(&CardInfo::from_folder(&root)).entries[0]
        .id
        .clone();
    rec.check(
        "The last entry cannot be removed",
        match bootmenu::plan_change(
            &CardInfo::from_folder(&root),
            &BootChange::Remove { entry: last },
        )
        .refusals
        .first()
        {
            Some(n) if n.code == "last_entry" => Ok(n.what_happened.clone()),
            _ => Err("it was not refused".to_string()),
        },
    )?;
    // A plan made earlier is refused once the card moved on: stage a change, apply another, then try the first.
    let stale = rec.run(
        "A plan made before another change is refused (the card is not as the plan saw it) and writes nothing",
        (|| {
            let identity = c.engine.identity().map_err(eng)?;
            let change = BootChange::Wait { seconds: 7 };
            let plan = bootmenu::plan_change(&CardInfo::from_folder(&root), &change);
            let hash = bootmenu::plan_hash(&identity, &change, &plan.files);
            let stage = c.engine.stage(&hash);
            bootmenu::build_stage(&stage, &identity, &hash, &plan.files, &crate::core::clock::now_rfc3339())?;
            Ok((stage, "staged a wait of 7 seconds".to_string()))
        })(),
    )?;
    let (run7, _) = boot_apply(
        c,
        rec,
        "Another change goes on first: wait 6 seconds",
        &BootChange::Wait { seconds: 6 },
    )?;
    let now = snapshot_of(c).map_err(|d| {
        rec.add("Look at the card", false, d);
        Stop
    })?;
    rec.check(
        "The stale plan is refused",
        match c.engine.apply_stage(&stale, &Hooks::none()) {
            Err(e) if e.code == "card_changed" => {
                same_as(&*c.engine, &now, "the card after the refusal")
            }
            Err(e) => Err(format!(
                "refused with {} instead of card_changed: {}",
                e.code, e.message
            )),
            Ok(_) => Err("the stale plan was applied".to_string()),
        },
    )?;
    rec.check(
        "Undoing the first change while later ones are on the card is refused and writes nothing",
        match c.engine.undo(&run1) {
            Err(_) => same_as(&*c.engine, &now, "the card after the refusal"),
            Ok(_) => Err(
                "the undo of an older change was accepted although later changes are on the card"
                    .to_string(),
            ),
        },
    )?;
    for (n, run) in [&run7, &run6, &run5, &run4, &run3, &run2, &run1]
        .into_iter()
        .enumerate()
    {
        undo_checked(
            c,
            rec,
            run,
            &format!("Undo change {} of 7 (newest first)", 7 - n),
        )?;
    }
    rec.check(
        "After the undos the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

/// Firmware: the verified firmware is put in the card's `firmware/` folder through the care pipeline (the fake source serves a small,
/// valid system update), the card shows exactly the planned files, a second plan says it is already there, a file changed afterwards makes the
/// undo refuse, and the undo returns the baseline. The real-card run downloads and places the real release, so it runs only when named.
fn care_firmware(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let id = carefirmware::ITEM_ID.to_string();
    let before = c.base.clone();
    let plan = rec.run(
        "Plan: put the firmware in the card's firmware folder",
        (|| {
            let plan = c.engine.plan(std::slice::from_ref(&id)).map_err(eng)?;
            match plan.step(&id) {
                Some(step) if step.kind == "system" && step.action == "place" && plan.executable => {
                    let detail = format!(
                        "the plan says: place firmware {} in firmware/ ({} Home Menu themes are switched off first)",
                        step.to.clone().unwrap_or_default(),
                        plan.themes
                    );
                    Ok((plan.clone(), detail))
                }
                Some(step) => Err(format!(
                    "the plan for the firmware is \"{}\" (executable: {})",
                    step.action, plan.executable
                )),
                None => Err(format!(
                    "the plan has no firmware step: {}",
                    plan.left_out_code(&id).map_or_else(
                        || plan.sentence.clone(),
                        |l| format!("{} ({})", l.what_happened, l.code)
                    )
                )),
            }
        })(),
    )?;
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    rec.check(
        "The build touches only the firmware folder, the card's record and the themes",
        {
            let odd: Vec<String> = build
                .ops
                .iter()
                .filter(|o| {
                    let lower = o.path.to_ascii_lowercase();
                    !(o.item == id && lower.starts_with("firmware/") && lower.ends_with(".nca"))
                        && o.path != RECORD_REL
                        && o.action != "switch_off"
                })
                .map(|o| format!("{} {}", o.action, o.path))
                .collect();
            if odd.is_empty() {
                Ok(format!(
                    "{} firmware files: {} to create, {} to replace, {} older ones to remove",
                    build.ops.iter().filter(|o| o.item == id).count(),
                    build
                        .ops
                        .iter()
                        .filter(|o| o.item == id && o.action == "create")
                        .count(),
                    build
                        .ops
                        .iter()
                        .filter(|o| o.item == id && o.action == "replace")
                        .count(),
                    build.paths("remove").len()
                ))
            } else {
                Err(format!("unexpected operations: {odd:?}"))
            }
        },
    )?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "The card shows exactly the planned firmware files (and the record and themes), nothing else",
        expect_changes(&before, &after, &build),
    )?;
    let again = (|| {
        let again = c.engine.plan(std::slice::from_ref(&id)).map_err(eng)?;
        match again.left_out_code(&id) {
            Some(left) if !again.executable && left.code == "already_placed" => Ok((
                (),
                format!("\"{}\" (reason: {})", again.sentence, left.code),
            )),
            Some(left) => Err(format!(
                "the second plan left the firmware out as \"{}\", not as already placed: {}",
                left.code,
                tidy(&left.what_happened)
            )),
            None => Err(format!(
                "the second plan did not say the firmware is already there: {:?}",
                again.steps
            )),
        }
    })();
    rec.run("Plan again: the files are already in place", again)?;
    rec.check(
        "The second plan changed nothing on the card",
        same_as(&*c.engine, &after, "the card"),
    )?;
    let tampered = rec.run(
        "Change one placed firmware file by a byte, as if someone edited the card",
        labfixture::modified(&mut *c.engine, &id)
            .map_err(eng)
            .map(|f| {
                let detail = f.detail.clone();
                (f, detail)
            }),
    )?;
    let refusal = match c.engine.undo(&run) {
        Err(e) if e.code == "card_changed" || e.code == "confirmation_required" => {
            Ok(format!("refused ({}): {}", e.code, tidy(&e.message)))
        }
        Err(e) => Err(format!(
            "the undo was refused, but for another reason ({}): {}",
            e.code,
            tidy(&e.message)
        )),
        Ok(_) => Err(format!(
            "the undo went ahead although {} was changed after the update",
            tampered.path
        )),
    };
    rec.check(
        "Undo refuses while a placed file was changed (the card moved on)",
        refusal,
    )?;
    undo_checked(c, rec, &tampered.run, "Undo the one-byte change")?;
    undo_checked(
        c,
        rec,
        &run,
        "Undo the firmware placement (every file removed again, the folder pruned, the themes back on)",
    )?;
    rec.check(
        "After the undo the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

/// Firmware into a folder that is not empty: the plan refuses without the person's approval (nothing is written), the approved plan
/// removes and replaces every file in `firmware/` (each saved first), the card shows exactly the planned changes, and the undo puts every old
/// file back so the card equals the baseline. Generated card only (the real card's folder is never emptied by a lab).
fn care_firmware_force(c: &mut Ctx, rec: &mut Rec) -> Result<(), Stop> {
    let id = carefirmware::ITEM_ID.to_string();
    let before = c.base.clone();
    rec.run(
        "Plan without approval: a firmware folder that holds files is refused, in three parts",
        (|| {
            let plan = c.engine.plan(std::slice::from_ref(&id)).map_err(eng)?;
            match plan.left_out_code(&id) {
                Some(left) if !plan.executable && left.code == "firmware_folder_not_empty" => {
                    Ok(((), format!("refused: {}", tidy(&left.what_happened))))
                }
                Some(left) => Err(format!(
                    "the plan was left out as \"{}\", not as a folder that is not empty",
                    left.code
                )),
                None => Err("the plan did not refuse the folder that holds files".to_string()),
            }
        })(),
    )?;
    rec.check(
        "The refusal wrote nothing: the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )?;
    let plan = rec.run(
        "Plan with approval to empty the folder",
        (|| {
            let plan = c
                .engine
                .plan_with(std::slice::from_ref(&id), true)
                .map_err(eng)?;
            match plan.step(&id) {
                Some(step) if step.action == "place" && plan.executable => Ok((
                    plan.clone(),
                    "the plan empties firmware/ and places the new set".to_string(),
                )),
                _ => Err(format!(
                    "the approved plan is not executable: {}",
                    plan.sentence
                )),
            }
        })(),
    )?;
    let build = build_untouched(c, rec, &plan.plan_hash, &before)?;
    rec.check(
        "Every file that was in the folder is removed (nothing else outside firmware/ is touched)",
        {
            let removed = build.paths("remove");
            let all_in_folder = removed.iter().all(|p| p.starts_with("firmware/"));
            let names_note = removed.iter().any(|p| p == "firmware/notes.txt");
            let names_deep = removed.iter().any(|p| p == "firmware/old/keep.bin");
            if all_in_folder && names_note && names_deep && removed.len() >= 27 {
                Ok(format!(
                    "{} files saved and removed, including the note and the file in the sub-folder",
                    removed.len()
                ))
            } else {
                Err(format!("unexpected removals: {removed:?}"))
            }
        },
    )?;
    let run = apply_checked(c, rec, &plan.plan_hash, &build)?;
    verify_checked(c, rec, &run)?;
    let after = rec.run(
        "Look at the card again",
        snapshot_of(c).map(|m| {
            let detail = format!("{} files", m.files.len());
            (m, detail)
        }),
    )?;
    rec.check(
        "The card shows exactly the planned changes",
        expect_changes(&before, &after, &build),
    )?;
    undo_checked(
        c,
        rec,
        &run,
        "Undo: every removed file is put back exactly and the new set is gone",
    )?;
    rec.check(
        "After the undo the card equals the baseline",
        same_as(&*c.engine, &before, "the card"),
    )
}

/// A fresh generated card with a prepared (planned and built) default plan, in its own folders below `base`.
fn prepared(base: &Path, tag: &str) -> Result<(FakeEngine, String), String> {
    let root = base.join(format!("{tag}-card"));
    labfake::build_card(&root, CardAge::Behind)?;
    let mut engine = FakeEngine::new(&root, &base.join(format!("{tag}-work"))).map_err(eng)?;
    let plan = engine.plan(&[]).map_err(eng)?;
    if !plan.executable {
        return Err(format!("the plan is not executable: {}", plan.sentence));
    }
    engine.build(&plan.plan_hash).map_err(eng)?;
    Ok((engine, plan.plan_hash))
}

fn stopping_at(counter: &Cell<usize>, k: usize) -> impl Fn(Boundary) -> bool + '_ {
    move |_boundary| {
        let n = counter.get();
        counter.set(n + 1);
        n == k
    }
}

fn interrupt_steps(rec: &mut Rec) -> Result<(), Stop> {
    let base = rec.run(
        "Make a work folder for the generated cards",
        labfake::work_dir("interrupt").map(|dir| {
            let detail = "a new folder below the system's temporary folder".to_string();
            (dir, detail)
        }),
    )?;
    let outcome = interrupt_body(rec, &base);
    let _ = labfake::remove_generated(&base);
    outcome
}

fn interrupt_body(rec: &mut Rec, base: &Path) -> Result<(), Stop> {
    // The uninterrupted run: how many places a run can be stopped at, and what the card looks like when it finishes.
    let (boundaries, finished, baseline) = rec.run(
        "Run the apply without a stop and count the places it can be stopped at",
        (|| {
            let (mut engine, hash) = prepared(base, "reference")?;
            let baseline = labfixture::snapshot(&engine).map_err(eng)?;
            let counter = Cell::new(0usize);
            let counting = |_b: Boundary| {
                counter.set(counter.get() + 1);
                false
            };
            let stage = engine.stage(&hash);
            engine
                .apply_stage(
                    &stage,
                    &Hooks {
                        stop_at: Some(&counting),
                    },
                )
                .map_err(eng)?;
            let finished = labfixture::snapshot(&engine).map_err(eng)?;
            if counter.get() < 10 {
                return Err(format!("only {} stop points were counted", counter.get()));
            }
            Ok((
                (counter.get(), finished, baseline),
                format!("{} stop points", counter.get()),
            ))
        })(),
    )?;
    // Stopped at every point, then run again: it finishes to the same card, verifies and can still be undone exactly.
    rec.check(
        "Stop at every point, then run the same plan again: the card ends exactly as an uninterrupted run, verifies, and undoes to the baseline",
        (|| {
            for k in 0..boundaries {
                let tag = format!("resume-{k}");
                let (mut engine, hash) = prepared(base, &tag)?;
                let stage = engine.stage(&hash);
                let counter = Cell::new(0usize);
                let stop = stopping_at(&counter, k);
                match engine.apply_stage(&stage, &Hooks { stop_at: Some(&stop) }) {
                    Err(e) if e.code == "interrupted" => {}
                    other => return Err(format!("stop point {k}: expected a stop, got {other:?}")),
                }
                let root = engine.root().map_err(eng)?;
                if carewrite::unfinished_runs(&root).len() != 1 {
                    return Err(format!("stop point {k}: the card's journal does not name the stopped run"));
                }
                let resumed = engine
                    .apply_stage(&stage, &Hooks::none())
                    .map_err(|e| format!("stop point {k}: running again failed: {e}"))?;
                if !resumed.resumed {
                    return Err(format!("stop point {k}: the second run did not resume the first"));
                }
                same_as(&engine, &finished, &format!("stop point {k}: the resumed card"))?;
                let view = engine.verify(&resumed.run).map_err(eng)?;
                if !view.mismatches.is_empty() {
                    return Err(format!("stop point {k}: after resuming, {}", view.mismatches.join(", ")));
                }
                if !carewrite::unfinished_runs(&root).is_empty() {
                    return Err(format!("stop point {k}: a journal is left on the card"));
                }
                engine.undo(&resumed.run).map_err(eng)?;
                same_as(&engine, &baseline, &format!("stop point {k}: the card after undoing the resumed run"))?;
                labfake::remove_generated(&base.join(format!("{tag}-card")))?;
                labfake::remove_generated(&base.join(format!("{tag}-work")))?;
            }
            Ok(format!("{boundaries} of {boundaries} stop points resume and undo exactly"))
        })(),
    )?;
    // Stopped at every point, then put back: the card is exactly the baseline.
    rec.check(
        "Stop at every point, then put the card back: the card equals the baseline",
        (|| {
            for k in 0..boundaries {
                let tag = format!("rollback-{k}");
                let (mut engine, hash) = prepared(base, &tag)?;
                let stage = engine.stage(&hash);
                let counter = Cell::new(0usize);
                let stop = stopping_at(&counter, k);
                match engine.apply_stage(
                    &stage,
                    &Hooks {
                        stop_at: Some(&stop),
                    },
                ) {
                    Err(e) if e.code == "interrupted" => {}
                    other => return Err(format!("stop point {k}: expected a stop, got {other:?}")),
                }
                let root = engine.root().map_err(eng)?;
                let run = carewrite::unfinished_runs(&root)
                    .first()
                    .map(|u| u.run.clone())
                    .ok_or_else(|| {
                        format!("stop point {k}: no stopped run is named on the card")
                    })?;
                let undone = engine.undo(&run).map_err(eng)?;
                if undone.state != "rolled_back" {
                    return Err(format!(
                        "stop point {k}: the put-back ended as \"{}\"",
                        undone.state
                    ));
                }
                same_as(
                    &engine,
                    &baseline,
                    &format!("stop point {k}: the card after the put-back"),
                )?;
                if !carewrite::unfinished_runs(&root).is_empty() {
                    return Err(format!("stop point {k}: a journal is left on the card"));
                }
                labfake::remove_generated(&base.join(format!("{tag}-card")))?;
                labfake::remove_generated(&base.join(format!("{tag}-work")))?;
            }
            Ok(format!(
                "{boundaries} of {boundaries} stop points roll back exactly"
            ))
        })(),
    )
}

// ---------------------------------------------------------------------------------------------
// The list, and running

/// One scenario.
pub struct Scenario {
    pub name: &'static str,
    pub about: &'static str,
    /// May run on a real card (the others need the generated card).
    pub real_ok: bool,
    /// The age of the generated card it needs.
    age: CardAge,
    /// Always works on this item, whatever `--item` says (the firmware has one id).
    fixed_item: Option<&'static str>,
    /// Big and slow on a real card (it downloads and writes hundreds of megabytes): run on a real card only when named, never as part of `all`.
    heavy: bool,
    /// None for the scenario that makes its own cards (`care-interrupt`).
    run: Option<ScenarioFn>,
}

pub const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "care-install",
        about: "Install an app the card lacks: the card shows exactly the planned files, and the undo returns the baseline.",
        real_ok: true,
        age: CardAge::Current,
        fixed_item: None,
        heavy: false,
        run: Some(care_install),
    },
    Scenario {
        name: "care-replace",
        about: "Update an older build: the fixture places it, the plan says update, the apply replaces the file, the undo returns the older state exactly.",
        real_ok: true,
        age: CardAge::Current,
        fixed_item: None,
        heavy: false,
        run: Some(care_replace),
    },
    Scenario {
        name: "care-refuse-changed",
        about: "A program file changed after its install is kept, never replaced (different_build).",
        real_ok: true,
        age: CardAge::Current,
        fixed_item: None,
        heavy: false,
        run: Some(care_refuse_changed),
    },
    Scenario {
        name: "care-nothing-to-do",
        about: "After an install the next plan says there is nothing to change.",
        real_ok: true,
        age: CardAge::Current,
        fixed_item: None,
        heavy: false,
        run: Some(care_nothing_to_do),
    },
    Scenario {
        name: "care-set-up",
        about: "A blank card is set up: Atmosphere and Hekate are installed as planned, the card shows exactly the planned files, and the undo returns the blank baseline. Generated card only.",
        real_ok: false,
        age: CardAge::Blank,
        fixed_item: None,
        heavy: false,
        run: Some(care_set_up),
    },
    Scenario {
        name: "care-themes",
        about: "Home Menu themes are switched off by a move (nothing deleted) and back on by the undo. Generated card only.",
        real_ok: false,
        age: CardAge::Behind,
        fixed_item: None,
        heavy: false,
        run: Some(care_themes),
    },
    Scenario {
        name: "care-tidy",
        about: "Card tidy-up: the old signature patch folders (es_patches, nfim_ctest, fs_patches) and the empty hash folders of the emuMMC's Nintendo folder are removed as planned, the person's own patch and the folder with a game file stay, the next plan has nothing left, and the undo returns the baseline with every folder made again. Generated card only.",
        real_ok: false,
        age: CardAge::Tidy,
        fixed_item: None,
        heavy: false,
        run: Some(care_tidy),
    },
    Scenario {
        name: "boot-menu",
        about: "The boot menu: an emuMMC entry refused on a card with no emuMMC, a SysNAND entry added as the default, the original firmware entry added with its fuse warning and never the default, a move that keeps the default on its entry, a rename, a removal, the waiting time; each change read back byte for byte with only the menu file differing, a stale plan and an undo out of order refused, and the undo of every change returning the baseline. Generated card only.",
        real_ok: false,
        age: CardAge::Current,
        fixed_item: None,
        heavy: false,
        run: Some(boot_menu),
    },
    Scenario {
        name: "care-firmware",
        about: "Put the verified firmware in the card's firmware folder: exactly the planned files appear, a second plan says it is already there, a changed file makes the undo refuse, and the undo returns the baseline. On a real card only when named (it downloads the real release).",
        real_ok: true,
        age: CardAge::Current,
        fixed_item: Some(carefirmware::ITEM_ID),
        heavy: true,
        run: Some(care_firmware),
    },
    Scenario {
        name: "care-firmware-force",
        about: "Firmware into a firmware folder that holds files: refused without approval (nothing written), with approval every file is saved first and replaced, and the undo puts each one back exactly. Generated card only.",
        real_ok: false,
        age: CardAge::FirmwareFolder,
        fixed_item: Some(carefirmware::ITEM_ID),
        heavy: false,
        run: Some(care_firmware_force),
    },
    Scenario {
        name: "care-interrupt",
        about: "The apply is stopped at every step, then resumes to the same card or rolls back to the baseline. Generated card only.",
        real_ok: false,
        age: CardAge::Behind,
        fixed_item: None,
        heavy: false,
        run: None,
    },
    Scenario {
        name: "emummc-files",
        about: "An emuMMC kept as files on the card (BOOT0, BOOT1 and numbered parts, a generated valid NAND inside): found from emummc.ini and the marker, read exactly like one image, a gap or a wrong-size part refused, a delta applied by the file writer and undone byte for byte, a restore from a backup image onto a copy. Generated files only.",
        real_ok: false,
        age: CardAge::Current,
        fixed_item: None,
        heavy: false,
        run: None,
    },
];

pub fn find(name: &str) -> Option<&'static Scenario> {
    SCENARIOS.iter().find(|s| s.name == name)
}

fn names() -> String {
    SCENARIOS
        .iter()
        .map(|s| s.name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn unknown(name: &str) -> String {
    format!(
        "\"{name}\" is not a scenario. The scenarios are: {names} (or `all`).",
        names = names()
    )
}

fn tool() -> String {
    format!("switch-sd-mgr {}", env!("CARGO_PKG_VERSION"))
}

/// Puts back what the lab left and checks the card equals the baseline. Returns whether it did.
fn finish(engine: &mut dyn LabEngine, rec: &mut Rec, earlier_ok: bool) -> bool {
    let name = if earlier_ok {
        "Remove what the lab left and check the card equals the baseline"
    } else {
        "After the failure: put the card back and check it equals the baseline"
    };
    match labfixture::clean(engine) {
        Ok(clean) if clean.equals_baseline == Some(true) => {
            rec.add(
                name,
                true,
                format!(
                    "{} run(s) put back; the card equals the baseline and the lab journal is removed",
                    clean.undone.len()
                ),
            );
            true
        }
        Ok(clean) if !clean.had_journal => {
            rec.add(name, true, "there was nothing to put back".to_string());
            true
        }
        Ok(clean) => {
            let difference = clean
                .difference
                .as_ref()
                .map(|d| tidy(&labfiles::render_text(d)))
                .unwrap_or_default();
            rec.add(
                name,
                false,
                format!("the card still differs from the baseline: {difference} (the lab journal is kept; run lab-fixture-clean)"),
            );
            false
        }
        Err(e) => {
            rec.add(name, false, e.message);
            false
        }
    }
}

fn execute(
    engine: &mut dyn LabEngine,
    scenario: &Scenario,
    item: &str,
    mode: &str,
    sink: &mut dyn FnMut(&StepReport),
) -> Report {
    let started_at = crate::core::clock::now_rfc3339();
    let mut rec = Rec::new(sink);
    let target = engine.describe();
    let passed = (|| {
        // Step 1: nothing may be left over from an earlier lab; the baseline is taken before anything is changed.
        let base = {
            let result = (|| {
                if super::labfixture::Journal::load(&engine.journal_path())?.is_some() {
                    return Err("an earlier lab left its journal for this card; put it back first with lab-fixture-clean".to_string());
                }
                labfixture::open_journal(&*engine).map_err(eng)?;
                let base = labfixture::snapshot(&*engine).map_err(eng)?;
                let detail = format!(
                    "{} files, {} folders, {} bytes (Nintendo/ is left out)",
                    base.files_total,
                    base.dirs.len(),
                    base.bytes_total
                );
                Ok((base, detail))
            })();
            match rec.run(
                "Look at the card and remember every file on it (the baseline)",
                result,
            ) {
                Ok(base) => base,
                Err(Stop) => return false,
            }
        };
        let Some(run) = scenario.run else {
            return false;
        };
        let outcome = run(
            &mut Ctx {
                engine: &mut *engine,
                item: item.to_string(),
                base,
            },
            &mut rec,
        );
        let finished = finish(engine, &mut rec, outcome.is_ok());
        outcome.is_ok() && finished
    })();
    Report {
        scenario: scenario.name.to_string(),
        about: scenario.about.to_string(),
        mode: mode.to_string(),
        target,
        item: item.to_string(),
        passed,
        steps: rec.steps,
        started_at,
        finished_at: crate::core::clock::now_rfc3339(),
        tool: tool(),
    }
}

/// The steps of `emummc-files`, on files it generates in `dir` (everything the lab made is removed at the end of a passing run).
fn emummc_files_steps(dir: &Path, rec: &mut Rec<'_>) -> Result<(), Stop> {
    let mut lab = rec.run(
        "Generate a small valid NAND and cut it into BOOT0, BOOT1 and part files on a card",
        labemummc::Lab::generate(dir),
    )?;
    rec.run(
        "Find the emuMMC from emummc.ini and the file_based marker",
        lab.discover().map(|d| ((), d)),
    )?;
    rec.run(
        "Read the NAND through the files exactly as from one image",
        lab.read_like_one_image().map(|d| ((), d)),
    )?;
    rec.run(
        "Refuse a gap, a wrong-size part and a missing boot region",
        lab.refuse_broken_sets().map(|d| ((), d)),
    )?;
    rec.run(
        "Build a delta on an overlay over the files (the card is only read)",
        lab.build_delta().map(|d| ((), d)),
    )?;
    rec.run(
        "The card gates refuse before a byte is written; a dry run writes nothing",
        lab.refuse_before_writing().map(|d| ((), d)),
    )?;
    rec.run(
        "Apply the delta through the file writer",
        lab.apply().map(|d| ((), d)),
    )?;
    rec.run(
        "Read it back: the delta, the encrypted file systems and the boot region",
        lab.read_back().map(|d| ((), d)),
    )?;
    rec.run(
        "Undo it: every byte of every file is back",
        lab.undo().map(|d| ((), d)),
    )?;
    rec.run(
        "Restore from a backup image onto a copy of the files, then undo that",
        lab.restore_onto_a_copy().map(|d| ((), d)),
    )?;
    rec.run(
        "Refuse to write a part file as a plain image",
        lab.refuse_plain_image_writes().map(|d| ((), d)),
    )?;
    rec.run(
        "Remove what the lab generated",
        lab.remove().map(|d| ((), d)),
    )?;
    Ok(())
}

fn emummc_files_report(dir: &Path, sink: &mut dyn FnMut(&StepReport)) -> Report {
    let started_at = crate::core::clock::now_rfc3339();
    let mut rec = Rec::new(sink);
    let passed = emummc_files_steps(dir, &mut rec).is_ok();
    let scenario = find("emummc-files").expect("the scenario is listed");
    Report {
        scenario: scenario.name.to_string(),
        about: scenario.about.to_string(),
        mode: "fake".to_string(),
        target: format!("generated emuMMC files in {}", dir.display()),
        item: String::new(),
        passed,
        steps: rec.steps,
        started_at,
        finished_at: crate::core::clock::now_rfc3339(),
        tool: tool(),
    }
}

fn interrupt_report(sink: &mut dyn FnMut(&StepReport)) -> Report {
    let started_at = crate::core::clock::now_rfc3339();
    let mut rec = Rec::new(sink);
    let passed = interrupt_steps(&mut rec).is_ok();
    let scenario = find("care-interrupt").expect("the scenario is listed");
    Report {
        scenario: scenario.name.to_string(),
        about: scenario.about.to_string(),
        mode: "fake".to_string(),
        target: "generated cards in a temporary folder".to_string(),
        item: String::new(),
        passed,
        steps: rec.steps,
        started_at,
        finished_at: crate::core::clock::now_rfc3339(),
        tool: tool(),
    }
}

/// Runs one scenario on a generated lab card in `dir` with the fake sources. A missing or empty `dir` gets a new generated card; a folder that
/// already holds a generated card is used as it is; any other folder is refused.
pub fn run_fake(
    name: &str,
    dir: &Path,
    sink: &mut dyn FnMut(&StepReport),
) -> Result<Report, String> {
    let scenario = find(name).ok_or_else(|| unknown(name))?;
    if scenario.run.is_none() {
        return Ok(match scenario.name {
            "emummc-files" => emummc_files_report(dir, sink),
            _ => interrupt_report(sink),
        });
    }
    let empty = match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    };
    if empty {
        labfake::build_card(dir, scenario.age)?;
    }
    let work = labfake::work_dir("run")?;
    let result = (|| {
        let mut engine = FakeEngine::new(dir, &work).map_err(eng)?;
        Ok(execute(
            &mut engine,
            scenario,
            scenario.fixed_item.unwrap_or(labfake::ITEM_ID),
            "fake",
            sink,
        ))
    })();
    let _ = labfake::remove_generated(&work);
    result
}

/// Runs one scenario on a real test card (by label) with the real sources. `item` is the app the lab installs and updates.
pub fn run_real(
    name: &str,
    label: &str,
    item: &str,
    verbose: bool,
    sink: &mut dyn FnMut(&StepReport),
) -> Result<Report, String> {
    let scenario = find(name).ok_or_else(|| unknown(name))?;
    if !scenario.real_ok {
        return Err(format!(
            "{name} runs only on a generated lab card (use --dir with the fake sources): it simulates a crash or changes the Home Menu themes, which no real card is put through."
        ));
    }
    let item = scenario.fixed_item.unwrap_or(item.trim());
    if item.is_empty() {
        return Err(
            "a real run needs --item, the app to install and update (its id as My SD shows it)."
                .to_string(),
        );
    }
    let mut engine = RealEngine::new(label, verbose).map_err(eng)?;
    Ok(execute(&mut engine, scenario, item, "real", sink))
}

/// Runs every scenario on generated cards: each in its own folder below `base`.
pub fn run_all_fake(base: &Path, sink: &mut dyn FnMut(&StepReport)) -> Result<Vec<Report>, String> {
    SCENARIOS
        .iter()
        .map(|s| run_fake(s.name, &base.join(s.name), sink))
        .collect()
}

/// Runs every scenario a real card may be put through, one after another.
pub fn run_all_real(
    label: &str,
    item: &str,
    verbose: bool,
    sink: &mut dyn FnMut(&StepReport),
) -> Result<Vec<Report>, String> {
    SCENARIOS
        .iter()
        .filter(|s| s.real_ok && !s.heavy)
        .map(|s| run_real(s.name, label, item, verbose, sink))
        .collect()
}

/// What `lab-run` will write on a real card, in words (shown before `--yes` is asked for).
pub fn real_plan_text(name: &str, label: &str, item: &str) -> String {
    let which: Vec<&str> = if name == "all" {
        SCENARIOS
            .iter()
            .filter(|s| s.real_ok && !s.heavy)
            .map(|s| s.name)
            .collect()
    } else {
        vec![name]
    };
    if name == "care-firmware" {
        return format!(
            "This will run care-firmware on card:{label}: it downloads the newest firmware that the latest Atmosphere and Hekate support from the firmware source (hundreds of megabytes, checked: the SHA-256 GitHub published, the whole zip, only system update files, every file's own hash), puts it in the card's firmware/ folder through the journaled writer (an empty or absent folder runs straight through; a folder that holds anything makes the lab stop with a refusal and writes nothing), switches off Home Menu themes first (moved, never deleted), and writes the card's record (switch/switch-sd-mgr/installed.json). \
             It then changes one placed file by a byte to prove the undo refuses, and puts everything back: the lab checks that every file on the card equals what it was before (Nintendo/ is not looked at). Nothing on the console changes. The main card is refused, and a failed step still puts the card back."
        );
    }
    format!(
        "This will run {} on card:{label}, installing and updating \"{item}\" from the real online sources.\n\
         It writes to the card: the files of that app and the card's record (switch/switch-sd-mgr/installed.json), through the journaled writer, \
         and for care-replace a stand-in older build of the app's main file. Every change is saved first and put back by the end of each scenario; \
         the lab then checks that every file on the card equals what it was before (Nintendo/ is not looked at). Nothing outside the app's own files is touched, \
         the main card is refused, and a failed step still puts the card back.",
        which.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str) -> Report {
        let base = labfake::work_dir(&format!("scenario-{name}")).unwrap();
        let mut lines = Vec::new();
        let report = run_fake(name, &base.join("card"), &mut |s| {
            lines.push(format_step(s))
        })
        .unwrap();
        let _ = labfake::remove_generated(&base);
        assert!(report.passed, "{name} failed:\n{}", lines.join("\n"));
        assert!(report.steps.len() >= 4, "{name}: {lines:?}");
        assert!(report.steps.iter().all(|s| s.passed));
        report
    }

    #[test]
    fn care_install_passes_on_a_generated_card() {
        let report = run("care-install");
        assert_eq!(report.mode, "fake");
        assert!(report.summary().starts_with("RESULT: PASS"));
    }

    #[test]
    fn care_replace_passes_on_a_generated_card() {
        run("care-replace");
    }

    #[test]
    fn care_refuse_changed_passes_on_a_generated_card() {
        run("care-refuse-changed");
    }

    #[test]
    fn care_nothing_to_do_passes_on_a_generated_card() {
        run("care-nothing-to-do");
    }

    #[test]
    fn care_set_up_passes_on_a_generated_blank_card() {
        let report = run("care-set-up");
        assert!(report.steps.iter().any(|s| {
            s.name
                .starts_with("Plan: a blank card gets Atmosphere and Hekate")
        }));
    }

    #[test]
    fn care_tidy_passes_on_a_generated_card() {
        let report = run("care-tidy");
        assert!(report.steps.iter().any(|s| {
            s.name
                .starts_with("Undo the tidy-up (every removed file back from its saved copy")
        }));
    }

    #[test]
    fn care_themes_passes_on_a_generated_card() {
        run("care-themes");
    }

    #[test]
    fn care_firmware_passes_on_a_generated_card() {
        let report = run("care-firmware");
        assert!(report.steps.iter().any(|s| {
            s.name
                .starts_with("Undo refuses while a placed file was changed")
        }));
    }

    #[test]
    fn care_firmware_force_passes_on_a_generated_card() {
        let report = run("care-firmware-force");
        assert!(report.steps.iter().any(|s| {
            s.name
                .starts_with("Plan without approval: a firmware folder that holds files is refused")
        }));
    }

    #[test]
    fn care_interrupt_passes_at_every_stop_point() {
        let report = run("care-interrupt");
        assert!(
            report
                .steps
                .iter()
                .any(|s| s.detail.contains("stop points"))
        );
    }

    #[test]
    fn emummc_files_passes_on_generated_files() {
        let report = run("emummc-files");
        assert_eq!(report.steps.len(), 12);
        assert!(
            report
                .steps
                .iter()
                .any(|s| s.name.starts_with("Undo it: every byte"))
        );
        assert!(
            report
                .steps
                .iter()
                .any(|s| s.name.starts_with("Restore from a backup image"))
        );
    }

    #[test]
    fn a_failed_step_is_reported_and_the_card_is_put_back() {
        // A card that already has the item makes care-install fail at its second step; the finish step still runs and the card equals the baseline.
        let base = labfake::work_dir("scenario-fail").unwrap();
        let card = base.join("card");
        let mut lines = Vec::new();
        run_fake("care-install", &card, &mut |s| lines.push(format_step(s))).unwrap();
        // The generated card is clean again after a passing run; install the item by hand through the same scenario with the item named wrongly.
        let work = labfake::work_dir("scenario-fail-work").unwrap();
        let mut engine = FakeEngine::new(&card, &work).unwrap();
        let report = execute(
            &mut engine,
            find("care-install").unwrap(),
            "no-such-item",
            "fake",
            &mut |_| {},
        );
        assert!(!report.passed);
        assert!(
            report
                .steps
                .iter()
                .any(|s| !s.passed && s.name.starts_with("Plan the install"))
        );
        let last = report.steps.last().unwrap();
        assert!(
            last.passed && last.name.starts_with("After the failure"),
            "{last:?}"
        );
        assert!(report.summary().starts_with("RESULT: FAIL"));
        let _ = labfake::remove_generated(&work);
        let _ = labfake::remove_generated(&base);
    }

    #[test]
    fn an_unknown_scenario_a_real_run_of_a_fake_only_scenario_and_a_missing_item_are_refused_in_words()
     {
        let base = labfake::work_dir("scenario-refuse").unwrap();
        assert!(
            run_fake("nope", &base.join("c"), &mut |_| {})
                .unwrap_err()
                .contains("care-install")
        );
        assert!(
            run_real("care-themes", "SWITCHTEST", "x", false, &mut |_| {})
                .unwrap_err()
                .contains("generated lab card")
        );
        assert!(
            run_real("care-install", "SWITCHTEST", " ", false, &mut |_| {})
                .unwrap_err()
                .contains("--item")
        );
        // A folder that is not a generated card is never used for the fake sources.
        let other = base.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("file"), b"x").unwrap();
        let error = run_fake("care-install", &other, &mut |_| {}).unwrap_err();
        assert!(error.contains("generated lab card"), "{error}");
        let _ = labfake::remove_generated(&base);
    }

    #[test]
    fn the_main_card_is_refused_before_anything_is_planned() {
        let _lock = crate::core::guard::lock_on_for_test();
        // Whether the computer shows no such card at all or shows the main card, the lab refuses it with words and plans nothing.
        let error = match RealEngine::new(crate::core::api::MAIN_CARD_LABEL, false) {
            Err(e) => e.message,
            Ok(_) => panic!("the main card must be refused"),
        };
        assert!(!error.is_empty());
    }
}
