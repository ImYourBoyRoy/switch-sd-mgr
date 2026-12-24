// ./src-tauri/src/core/labengine.rs
//! The one interface the lab fixtures and scenarios use to make a card current: plan, build, apply, verify, undo.
//! Operational Notes: there are two engines behind the same `LabEngine` trait, so a scenario is written once and runs on both.
//! * `FakeEngine` works on a generated lab card (`labfake`) with the in-process fake sources: no network, no hardware, deterministic. It calls the
//!   care engine (`carecurrent::make_plan` and `build_plan`, the journaled writer) directly, with the fake status, so the whole of "make this
//!   card current" runs on every build, in CI and on the build server.
//! * `RealEngine` works on a real test card by label and calls the same API functions the app, the command line and the MCP server call
//!   (`api::care_plan_with`, `care_build_with`, `care_apply_with`, `care_verify_with`, `care_undo_with`), with the real online sources.
//!
//! The writer is reached only through `api::lab_apply` and `api::lab_undo` (the one gate, which asks `guard`); this module never opens a card
//! for writing itself, and a repository test fails if it ever does.
use super::api::{self, LabCard, LabWriteError, MAIN_CARD_LABEL};
use super::carewrite::{self, CardIdentity, CareDirs, Hooks, StageDir};
use super::{carecurrent, labfake};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// A fixed time for the fake world, so a fake run is the same every time.
const FAKE_NOW: &str = "2026-11-29T10:00:00Z";

/// What went wrong, in plain words, with a stable code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineError {
    pub code: String,
    pub message: String,
}

impl EngineError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl From<String> for EngineError {
    fn from(message: String) -> Self {
        Self::new("error", message)
    }
}

pub type EResult<T> = Result<T, EngineError>;

fn api_error(error: &api::ApiError) -> EngineError {
    let plain = error.plain();
    let code = serde_json::to_value(error.code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "error".to_string());
    EngineError::new(
        code,
        format!(
            "{} {} {}",
            plain.what_happened, plain.still_safe, plain.what_to_do
        ),
    )
}

fn write_error(error: &LabWriteError) -> EngineError {
    let code = match error {
        LabWriteError::Gate(e) => {
            return api_error(e);
        }
        LabWriteError::Writer(carewrite::ApplyError::Refused { code, .. }) => (*code).to_string(),
        LabWriteError::Writer(carewrite::ApplyError::CardChanged { .. }) => {
            "card_changed".to_string()
        }
        LabWriteError::Writer(carewrite::ApplyError::Failed { .. }) => "failed".to_string(),
        LabWriteError::Writer(carewrite::ApplyError::Interrupted { .. }) => {
            "interrupted".to_string()
        }
    };
    EngineError::new(code, api::lab_write_error_text(error))
}

// ---------------------------------------------------------------------------------------------
// What the engines report (the same words for both)

/// A step of a plan.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StepView {
    pub id: String,
    /// `startup`, `app`, `system`, `cleanup`.
    pub kind: String,
    /// `update`, `install`, `quarantine`, `none`.
    pub action: String,
    pub from: Option<String>,
    pub to: Option<String>,
    /// The files the step adds or replaces: (path, `create` or `replace`).
    pub changes: Vec<(String, String)>,
}

/// Something left out of a plan, and why.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LeftOutView {
    pub code: String,
    pub item: String,
    pub what_happened: String,
}

/// The plan, as far as a lab needs it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanView {
    pub plan_hash: String,
    pub executable: bool,
    pub sentence: String,
    pub steps: Vec<StepView>,
    pub left_out: Vec<LeftOutView>,
    pub themes: usize,
}

impl PlanView {
    pub fn step(&self, id: &str) -> Option<&StepView> {
        self.steps.iter().find(|s| s.id == id)
    }
    pub fn left_out_code(&self, id: &str) -> Option<&LeftOutView> {
        self.left_out.iter().find(|l| l.item == id)
    }
}

pub fn plan_view(plan: &carecurrent::CarePlan) -> PlanView {
    PlanView {
        plan_hash: plan.plan_hash.clone(),
        executable: plan.executable,
        sentence: plan.sentence.text.clone(),
        steps: plan
            .steps
            .iter()
            .map(|s| StepView {
                id: s.id.clone(),
                kind: s.kind.to_string(),
                action: s.action.to_string(),
                from: s.from.clone(),
                to: s.to.clone(),
                changes: s
                    .changes
                    .iter()
                    .map(|c| (c.path.clone(), c.action.to_string()))
                    .collect(),
            })
            .collect(),
        left_out: plan
            .left_out
            .iter()
            .map(|n| LeftOutView {
                code: n.code.clone(),
                item: n.item.clone().unwrap_or_default(),
                what_happened: n.what_happened.clone(),
            })
            .collect(),
        themes: plan.themes.len(),
    }
}

/// One staged operation.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OpView {
    /// `create`, `replace`, `remove` or `switch_off`.
    pub action: String,
    pub path: String,
    pub item: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BuildView {
    pub plan_hash: String,
    pub ops: Vec<OpView>,
}

impl BuildView {
    /// The paths of the operations with this action, sorted.
    pub fn paths(&self, action: &str) -> Vec<String> {
        let mut paths: Vec<String> = self
            .ops
            .iter()
            .filter(|o| o.action == action)
            .map(|o| o.path.clone())
            .collect();
        paths.sort();
        paths
    }
}

fn op_views(ops: &[carewrite::Op]) -> Vec<OpView> {
    ops.iter()
        .map(|op| match op {
            carewrite::Op::Put {
                path, item, old, ..
            } => OpView {
                action: if old.is_some() { "replace" } else { "create" }.to_string(),
                path: path.clone(),
                item: item.clone(),
            },
            carewrite::Op::Remove { path, item, .. } => OpView {
                action: "remove".to_string(),
                path: path.clone(),
                item: item.clone(),
            },
            carewrite::Op::RemoveDir { path, item, .. } => OpView {
                action: "remove_folder".to_string(),
                path: path.clone(),
                item: item.clone(),
            },
            carewrite::Op::Quarantine { title_id, .. } => OpView {
                action: "switch_off".to_string(),
                path: title_id.clone(),
                item: "themes".to_string(),
            },
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApplyView {
    pub run: String,
    pub resumed: bool,
    pub files_written: usize,
    pub files_removed: usize,
    pub themes_switched_off: usize,
    /// Empty folders removed.
    pub folders_removed: usize,
}

impl From<&carewrite::ApplyOutcome> for ApplyView {
    fn from(o: &carewrite::ApplyOutcome) -> Self {
        Self {
            run: o.run.clone(),
            resumed: o.resumed,
            files_written: o.files_written,
            files_removed: o.files_removed,
            themes_switched_off: o.themes_switched_off,
            folders_removed: o.folders_removed,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VerifyView {
    pub checked: usize,
    pub ok: usize,
    /// `path: problem` for each thing that is not as the run made it.
    pub mismatches: Vec<String>,
    /// The card's status says every item is current (known only where the status is read: the real engine).
    pub now_current: Option<bool>,
}

fn verify_view(report: &carewrite::VerifyReport, now_current: Option<bool>) -> VerifyView {
    VerifyView {
        checked: report.checked,
        ok: report.ok,
        mismatches: report
            .mismatches
            .iter()
            .map(|m| format!("{}: {}", m.path, m.problem))
            .collect(),
        now_current,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UndoView {
    pub run: String,
    /// `undone` or `rolled_back`.
    pub state: String,
    pub files_restored: usize,
    pub files_removed: usize,
    pub themes_switched_on: usize,
    /// Folders made again.
    pub folders_restored: usize,
}

impl From<&carewrite::UndoOutcome> for UndoView {
    fn from(o: &carewrite::UndoOutcome) -> Self {
        Self {
            run: o.run.clone(),
            state: o.state.to_string(),
            files_restored: o.files_restored,
            files_removed: o.files_removed,
            themes_switched_on: o.themes_switched_on,
            folders_restored: o.folders_restored,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The interface

/// A lab's way to make a card current. All writes go through `api::lab_apply` and `api::lab_undo`.
pub trait LabEngine {
    /// `card:LABEL` or the generated card's folder, in words.
    fn describe(&self) -> String;
    /// True for a generated lab card with the fake sources.
    fn is_fake(&self) -> bool;
    /// The folder the card's files are in (read-only use).
    fn root(&self) -> EResult<PathBuf>;
    /// Where plans, staged files and the saved old files of runs are kept on this computer.
    fn dirs(&self) -> CareDirs;
    /// The lab journal of this card on this computer.
    fn journal_path(&self) -> PathBuf;
    /// The card's identity as the writer sees it (the gate is opened to read it, so a refused card fails here).
    fn identity(&self) -> EResult<CardIdentity>;
    fn plan(&mut self, items: &[String]) -> EResult<PlanView> {
        self.plan_with(items, false)
    }
    /// The plan, with the person's approval to empty the card's `firmware/` folder first (`replace_firmware_folder`).
    fn plan_with(&mut self, items: &[String], replace_firmware_folder: bool) -> EResult<PlanView>;
    /// The plan of a card tidy-up (`PlanOptions::tidy`: `static_patches`, `empty_folders`), which plans only the tidy-up.
    fn plan_tidy(&mut self, tidy: &[String]) -> EResult<PlanView>;
    fn build(&mut self, plan_hash: &str) -> EResult<BuildView>;
    /// Applies the built plan (the engine's own path: the API for a real card).
    fn apply(&mut self, plan_hash: &str) -> EResult<ApplyView>;
    /// Applies any staged change, with a test seam (a stop at a boundary is an `interrupted` error carrying the run in `message`).
    fn apply_stage(&mut self, stage: &StageDir, hooks: &Hooks) -> EResult<ApplyView>;
    fn verify(&mut self, run: &str) -> EResult<VerifyView>;
    fn undo(&mut self, run: &str) -> EResult<UndoView>;

    /// The staging folder of a plan (or of a hand-made stage named by its own hash).
    fn stage(&self, plan_hash: &str) -> StageDir {
        StageDir::new(self.dirs().stage_dir(plan_hash))
    }
}

// ---------------------------------------------------------------------------------------------
// The fake engine

/// A generated lab card, the fake sources and a work folder on this computer.
pub struct FakeEngine {
    card: LabCard,
    dir: PathBuf,
    work: PathBuf,
    world: labfake::FakeWorld,
}

impl FakeEngine {
    /// `dir` must be a generated lab card (it carries the marker); `work` is where plans, stages and run records go.
    pub fn new(dir: &Path, work: &Path) -> EResult<Self> {
        if !labfake::is_fake_card(dir) {
            return Err(EngineError::new(
                "not_a_lab_card",
                format!(
                    "{} is not a generated lab card (it has no {}), so the fake sources are not used on it. Make one with lab-fake-card, or choose --real with a test card.",
                    dir.display(),
                    labfake::MARKER
                ),
            ));
        }
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("{} cannot be opened: {e}", dir.display()))?;
        Ok(Self {
            card: LabCard::Dir(dir.clone()),
            dir,
            work: work.to_path_buf(),
            world: labfake::FakeWorld::new(),
        })
    }

    pub fn work(&self) -> &Path {
        &self.work
    }

    fn plan_options(
        &mut self,
        items: &[String],
        replace_firmware_folder: bool,
        tidy: &[String],
    ) -> EResult<PlanView> {
        let status = self.world.status(&self.dir, FAKE_NOW);
        let dirs = self.dirs();
        let options = carecurrent::PlanOptions {
            items: (!items.is_empty()).then(|| items.to_vec()),
            replace_firmware_folder,
            // The labs prove the card's files: the firmware goes in the firmware folder, whatever the real card has besides.
            system_route: Some("folder".to_string()),
            tidy: tidy.to_vec(),
            ..Default::default()
        };
        let (plan, saved) = carecurrent::make_plan(
            &carecurrent::PlanContext {
                status: &status,
                firmware: Some(&self.world.firmware),
                starters: &[],
                source_defs: &self.world.source_defs,
                catalogue: None,
                sources: &self.world.sources,
                online: self.world.latest.online.clone(),
                root: &self.dir,
                now: FAKE_NOW,
                dirs: &dirs,
                packages_path: None,
                keys_found: true,
            },
            &options,
        )
        .map_err(|r| {
            EngineError::new(
                r.code,
                format!("{} {} {}", r.what_happened, r.still_safe, r.what_to_do),
            )
        })?;
        saved.save(&dirs)?;
        Ok(plan_view(&plan))
    }
}

impl LabEngine for FakeEngine {
    fn describe(&self) -> String {
        self.card.describe()
    }

    fn is_fake(&self) -> bool {
        true
    }

    fn root(&self) -> EResult<PathBuf> {
        Ok(self.dir.clone())
    }

    fn dirs(&self) -> CareDirs {
        CareDirs {
            plans_root: self.work.join("plans"),
            downloads_root: self.work.join("downloads"),
            stage_root: self.work.join("stage"),
            backup_root: self.work.join("backups"),
        }
    }

    fn journal_path(&self) -> PathBuf {
        self.work.join("journal.json")
    }

    fn identity(&self) -> EResult<CardIdentity> {
        let wc = api::lab_open(&self.card, MAIN_CARD_LABEL).map_err(|e| api_error(&e))?;
        Ok(wc.identity.clone())
    }

    fn plan_with(&mut self, items: &[String], replace_firmware_folder: bool) -> EResult<PlanView> {
        self.plan_options(items, replace_firmware_folder, &[])
    }

    fn plan_tidy(&mut self, tidy: &[String]) -> EResult<PlanView> {
        self.plan_options(&[], false, tidy)
    }

    fn build(&mut self, plan_hash: &str) -> EResult<BuildView> {
        let dirs = self.dirs();
        let saved = carecurrent::SavedPlan::load(&dirs, plan_hash)?;
        let wc = api::lab_open(&self.card, MAIN_CARD_LABEL).map_err(|e| api_error(&e))?;
        let (manifest, _report) = carecurrent::build_plan(
            &wc,
            &saved,
            &dirs,
            &self.world.sources,
            FAKE_NOW,
            &|| false,
            &mut |_| {},
        )
        .map_err(|failure| match failure {
            carecurrent::BuildFailure::Refused { code, message } => EngineError::new(code, message),
            carecurrent::BuildFailure::Stage(e) => EngineError::new(e.code, e.message),
        })?;
        Ok(BuildView {
            plan_hash: manifest.plan_hash.clone(),
            ops: op_views(&manifest.ops),
        })
    }

    fn apply(&mut self, plan_hash: &str) -> EResult<ApplyView> {
        let stage = self.stage(plan_hash);
        if !stage.manifest_path().is_file() {
            return Err(EngineError::new(
                "not_built",
                "This plan's files have not been prepared yet.",
            ));
        }
        self.apply_stage(&stage, &Hooks::none())
    }

    fn apply_stage(&mut self, stage: &StageDir, hooks: &Hooks) -> EResult<ApplyView> {
        api::lab_apply(
            &self.card,
            MAIN_CARD_LABEL,
            stage,
            &self.dirs(),
            hooks,
            &mut |_| {},
        )
        .map(|o| ApplyView::from(&o))
        .map_err(|e| write_error(&e))
    }

    fn verify(&mut self, run: &str) -> EResult<VerifyView> {
        let record = carewrite::RunRecord::load(&self.dirs(), run)?;
        let ops: Vec<carewrite::Op> = record.ops.iter().map(|o| o.op.clone()).collect();
        Ok(verify_view(&carewrite::verify_ops(&self.dir, &ops), None))
    }

    fn undo(&mut self, run: &str) -> EResult<UndoView> {
        api::lab_undo(
            &self.card,
            MAIN_CARD_LABEL,
            &self.dirs(),
            run,
            &Hooks::none(),
            &mut |_| {},
        )
        .map(|o| UndoView::from(&o))
        .map_err(|e| write_error(&e))
    }
}

// ---------------------------------------------------------------------------------------------
// The real engine

/// Prints what the engine is doing, one line per change of message, to standard error.
pub struct LabProgress {
    pub verbose: bool,
    last: std::sync::Mutex<String>,
}

impl LabProgress {
    pub fn new(verbose: bool) -> Self {
        Self {
            verbose,
            last: std::sync::Mutex::new(String::new()),
        }
    }
}

impl api::Progress for LabProgress {
    fn report(&self, event: &api::ProgressEvent) {
        if !self.verbose {
            return;
        }
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if *last != event.message {
            eprintln!("      ... {}", event.message);
            *last = event.message.clone();
        }
    }
}

/// A real test card by label, with the real online sources.
pub struct RealEngine {
    card: LabCard,
    label: String,
    progress: LabProgress,
}

impl RealEngine {
    pub fn new(label: &str, verbose: bool) -> EResult<Self> {
        let label = label.trim().to_string();
        if label.is_empty() {
            return Err(EngineError::new("no_card", "No card was named."));
        }
        let card = LabCard::Label(label.clone());
        // Looks the card up (refusing the main card) so a mistake shows before anything is planned.
        api::lab_read_root(&card, MAIN_CARD_LABEL).map_err(|e| api_error(&e))?;
        Ok(Self {
            card,
            label,
            progress: LabProgress::new(verbose),
        })
    }

    fn card_ref(&self) -> String {
        format!("card:{}", self.label)
    }

    fn plan_options(
        &mut self,
        items: &[String],
        replace_firmware_folder: bool,
        tidy: &[String],
    ) -> EResult<PlanView> {
        let request = api::CarePlanRequest {
            card: self.card_ref(),
            refresh: true,
            options: carecurrent::PlanOptions {
                items: (!items.is_empty()).then(|| items.to_vec()),
                replace_firmware_folder,
                system_route: Some("folder".to_string()),
                tidy: tidy.to_vec(),
                ..Default::default()
            },
        };
        api::care_plan_with(&request, MAIN_CARD_LABEL, &self.progress, &self.dirs())
            .map(|plan| plan_view(&plan))
            .map_err(|e| api_error(&e))
    }
}

impl LabEngine for RealEngine {
    fn describe(&self) -> String {
        self.card.describe()
    }

    fn is_fake(&self) -> bool {
        false
    }

    fn root(&self) -> EResult<PathBuf> {
        api::lab_read_root(&self.card, MAIN_CARD_LABEL).map_err(|e| api_error(&e))
    }

    fn dirs(&self) -> CareDirs {
        api::care_dirs()
    }

    fn journal_path(&self) -> PathBuf {
        let safe: String = self
            .label
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        api::lab_journal_dir().join(format!("{safe}.json"))
    }

    fn identity(&self) -> EResult<CardIdentity> {
        let wc = api::lab_open(&self.card, MAIN_CARD_LABEL).map_err(|e| api_error(&e))?;
        Ok(wc.identity.clone())
    }

    fn plan_with(&mut self, items: &[String], replace_firmware_folder: bool) -> EResult<PlanView> {
        self.plan_options(items, replace_firmware_folder, &[])
    }

    fn plan_tidy(&mut self, tidy: &[String]) -> EResult<PlanView> {
        self.plan_options(&[], false, tidy)
    }

    fn build(&mut self, plan_hash: &str) -> EResult<BuildView> {
        let request = api::CareConfirmRequest {
            card: self.card_ref(),
            confirm: plan_hash.to_string(),
            offline: false,
        };
        let view = api::care_build_with(&request, MAIN_CARD_LABEL, &self.progress, &self.dirs())
            .map_err(|e| api_error(&e))?;
        Ok(BuildView {
            plan_hash: view.plan_hash,
            ops: view
                .ops
                .iter()
                .map(|o| OpView {
                    action: o.action.to_string(),
                    path: o.path.clone(),
                    item: o.item.clone(),
                })
                .collect(),
        })
    }

    fn apply(&mut self, plan_hash: &str) -> EResult<ApplyView> {
        let request = api::CareConfirmRequest {
            card: self.card_ref(),
            confirm: plan_hash.to_string(),
            offline: false,
        };
        let view = api::care_apply_with(&request, MAIN_CARD_LABEL, &self.progress, &self.dirs())
            .map_err(|e| api_error(&e))?;
        Ok(ApplyView {
            run: view.run,
            resumed: view.resumed,
            files_written: view.files_written,
            files_removed: view.files_removed,
            folders_removed: view.folders_removed,
            themes_switched_off: view.themes_switched_off,
        })
    }

    fn apply_stage(&mut self, stage: &StageDir, hooks: &Hooks) -> EResult<ApplyView> {
        api::lab_apply(
            &self.card,
            MAIN_CARD_LABEL,
            stage,
            &self.dirs(),
            hooks,
            &mut |_| {},
        )
        .map(|o| ApplyView::from(&o))
        .map_err(|e| write_error(&e))
    }

    fn verify(&mut self, run: &str) -> EResult<VerifyView> {
        let request = api::CareVerifyRequest {
            card: self.card_ref(),
            run: Some(run.to_string()),
        };
        let view = api::care_verify_with(&request, MAIN_CARD_LABEL, &self.progress, &self.dirs())
            .map_err(|e| api_error(&e))?;
        Ok(verify_view(&view.verify, Some(view.now_current)))
    }

    fn undo(&mut self, run: &str) -> EResult<UndoView> {
        let request = api::CareConfirmRequest {
            card: self.card_ref(),
            confirm: run.to_string(),
            offline: false,
        };
        let view = api::care_undo_with(&request, MAIN_CARD_LABEL, &self.progress, &self.dirs())
            .map_err(|e| api_error(&e))?;
        Ok(UndoView {
            run: view.run,
            state: view.state.to_string(),
            files_restored: view.files_restored,
            files_removed: view.files_removed,
            folders_restored: view.folders_restored,
            themes_switched_on: view.themes_switched_on,
        })
    }
}
