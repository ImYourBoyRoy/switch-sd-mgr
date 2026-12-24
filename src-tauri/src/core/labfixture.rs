// ./src-tauri/src/core/labfixture.rs
//! Lab fixtures: the states a hardware lab needs that a store cannot give (an OLDER build of an app, a file the person changed), made by the
//! utility itself instead of by hand, and the lab journal that lets everything be put back.
//! Operational Notes: the first care labs made their fixtures with `cp`, `dd` and a `jq` edit of `installed.json`. Here each fixture is an
//! ordinary care run (a staged change applied through the journaled writer, so it has the same backups and an exact undo), reached only through
//! the lab engine and so only through the guard (`api::lab_apply`): the main card is refused, and so is anything that is not a Switch card.
//! * `older`: plans and builds the install of one item, changes a few bytes of its main program file in the staged copy, and applies that
//!   with an install record that says an OLDER version of this app installed those exact bytes. That is the only state in which the engine
//!   may replace a program file, so a following plan says "update".
//! * `modified`: appends one byte to a file the record names, so it no longer matches the record. The engine must then keep it (`different_build`).
//! * `clean`: undoes, newest first, exactly the runs this lab made (the lab journal on this computer lists them), then checks that the card's
//!   file manifest equals the baseline taken before the first fixture, and removes the journal.
//!
//! The journal is `<lab data folder>/lab-journal/<label>.json` for a real card (beside it, `<label>.baseline.json`). Nothing else is written
//! by this module; the staged change lives in the care staging folder on this computer.
use super::carewrite::{self, Blob, Hooks, Op, RECORD_REL, StageManifest};
use super::labengine::{EResult, EngineError, LabEngine};
use super::labfiles::{self, FilesDiff, Manifest};
use super::{cardrecord, carestage, catalog};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const JOURNAL_VERSION: u32 = 1;

/// One change the lab made to the card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalEntry {
    /// `older`, `modified` or `apply`.
    pub kind: String,
    /// The care run that made it (its saved old files undo it).
    pub run: String,
    pub item: String,
    pub path: Option<String>,
    pub note: String,
    #[serde(default)]
    pub undone: bool,
}

/// What a lab has changed on one card, and the manifest taken before the first change.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Journal {
    pub version: u32,
    pub card: String,
    /// The baseline manifest file (beside the journal).
    pub baseline: Option<String>,
    pub entries: Vec<JournalEntry>,
}

impl Journal {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| format!("the lab journal {} is not readable: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!(
                "the lab journal {} could not be read: {e}",
                path.display()
            )),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        text.push('\n');
        super::utils::atomic_write(path, text.as_bytes())
            .map_err(|e| format!("the lab journal could not be saved: {e}"))
    }

    /// True when the lab left a change that is not put back yet.
    pub fn has_open_changes(&self) -> bool {
        self.entries.iter().any(|e| !e.undone)
    }
}

/// The baseline manifest of a journal lives beside it.
pub fn baseline_path(journal: &Path) -> PathBuf {
    journal.with_extension("baseline.json")
}

/// The card's file manifest as the labs compare it.
pub fn snapshot(engine: &dyn LabEngine) -> EResult<Manifest> {
    Ok(labfiles::capture(
        &engine.root()?,
        &labfiles::CaptureOptions::default(),
    )?)
}

/// Opens the lab's journal, or starts it: the baseline manifest is taken now (before anything is changed) and saved beside it.
pub fn open_journal(engine: &dyn LabEngine) -> EResult<Journal> {
    let path = engine.journal_path();
    if let Some(journal) = Journal::load(&path)? {
        return Ok(journal);
    }
    let baseline = snapshot(engine)?;
    let baseline_file = baseline_path(&path);
    if baseline_file.exists() {
        // A baseline without a journal is stale (an earlier lab was cleaned by hand): the card is what it is now.
        std::fs::remove_file(&baseline_file)
            .map_err(|e| format!("the old baseline could not be removed: {e}"))?;
    }
    labfiles::save(&baseline, &baseline_file)?;
    let journal = Journal {
        version: JOURNAL_VERSION,
        card: engine.describe(),
        baseline: Some(baseline_file.display().to_string()),
        entries: Vec::new(),
    };
    journal.save(&path)?;
    Ok(journal)
}

/// Remembers a change the lab made (saved at once, so a crash of the lab tool loses nothing).
pub fn note_run(
    engine: &dyn LabEngine,
    kind: &str,
    run: &str,
    item: &str,
    path: Option<&str>,
    note: &str,
) -> EResult<()> {
    let mut journal = open_journal(engine)?;
    journal.entries.push(JournalEntry {
        kind: kind.to_string(),
        run: run.to_string(),
        item: item.to_string(),
        path: path.map(str::to_string),
        note: note.to_string(),
        undone: false,
    });
    Ok(journal.save(&engine.journal_path())?)
}

/// Remembers that a run was put back by the lab itself.
pub fn note_undone(engine: &dyn LabEngine, run: &str) -> EResult<()> {
    let path = engine.journal_path();
    if let Some(mut journal) = Journal::load(&path)? {
        for entry in journal.entries.iter_mut().filter(|e| e.run == run) {
            entry.undone = true;
        }
        journal.save(&path)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Version helper

/// A version one step older than `newest` (the last non-zero number goes down by one: 4.2.0 becomes 4.1.0, 2.0.1 becomes 2.0.0). None when the
/// version is not plain numbers, because then no older one can be proven.
pub fn older_version(newest: &str) -> Option<String> {
    let trimmed = newest.trim();
    let (prefix, body) = match trimmed.strip_prefix(['v', 'V']) {
        Some(rest) => (&trimmed[..1], rest),
        None => ("", trimmed),
    };
    let mut parts: Vec<u64> = Vec::new();
    for part in body.split('.') {
        parts.push(part.parse().ok()?);
    }
    let index = parts.iter().rposition(|n| *n > 0)?;
    parts[index] -= 1;
    let numbers: Vec<String> = parts.iter().map(u64::to_string).collect();
    Some(format!("{prefix}{}", numbers.join(".")))
}

fn hash16(text: &str) -> String {
    carewrite::sha256_bytes(text.as_bytes())[..16].to_string()
}

fn looks_like_program(rel_lower: &str) -> bool {
    [".nro", ".ovl", ".bin", ".nsp"]
        .iter()
        .any(|ext| rel_lower.ends_with(ext))
}

/// The file of a package a fixture changes: a program file (not a settings file, not the record), big enough to change a few bytes of.
fn pick_program(manifest: &StageManifest, item: &str) -> Option<String> {
    let candidates: Vec<(&String, u64)> = manifest
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Put {
                path,
                item: of,
                new,
                ..
            } if of == item && path != RECORD_REL && new.size >= 4 => Some((path, new.size)),
            _ => None,
        })
        .filter(|(path, _)| !carestage::is_config_like(&path.to_ascii_lowercase()))
        .collect();
    // A program the engine protects (a boot-time payload) first: that is the file the "keep another build" rule is about.
    let lower = |path: &String| path.to_ascii_lowercase();
    candidates
        .iter()
        .find(|(path, _)| {
            looks_like_program(&lower(path)) && carestage::boot_critical(&lower(path))
        })
        .or_else(|| {
            candidates
                .iter()
                .find(|(path, _)| looks_like_program(&lower(path)))
        })
        .or_else(|| candidates.first())
        .map(|(path, _)| (*path).clone())
}

// ---------------------------------------------------------------------------------------------
// The fixtures

/// What a fixture did.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FixtureOutcome {
    /// `older` or `modified`.
    pub kind: String,
    pub run: String,
    pub item: String,
    /// The card file that was changed.
    pub path: String,
    /// In words.
    pub detail: String,
    /// `older` only: the version the record now says.
    pub recorded_version: Option<String>,
}

fn err(code: &str, message: impl Into<String>) -> EngineError {
    EngineError::new(code, message)
}

/// Places the "older build" state of `item` on the card (see the module notes). The card must not have the item yet.
pub fn older(engine: &mut dyn LabEngine, item: &str) -> EResult<FixtureOutcome> {
    open_journal(engine)?;
    let plan = engine.plan(&[item.to_string()])?;
    let step = match plan.step(item) {
        Some(step) if step.action == "install" && plan.executable => step.clone(),
        Some(step) => {
            return Err(err(
                "not_an_install",
                format!(
                    "The plan for {item} is \"{}\", not a fresh install, so an older build cannot be placed. The fixture needs a card that does not have {item} yet (put the lab's changes back with lab-fixture-clean, or choose another card).",
                    step.action
                ),
            ));
        }
        None => {
            let why = plan.left_out_code(item).map_or_else(
                || plan.sentence.clone(),
                |l| format!("{} ({})", l.what_happened, l.code),
            );
            return Err(err(
                "not_an_install",
                format!(
                    "The plan has no install step for {item}: {why} The fixture needs a card that does not have {item} yet."
                ),
            ));
        }
    };
    let newest = step.to.clone().ok_or_else(|| {
        err(
            "no_version",
            format!("The plan names no version for {item}."),
        )
    })?;
    let older = older_version(&newest).ok_or_else(|| {
        err(
            "no_older_version",
            format!(
                "{newest} is not a plain number, so no provably older version can be recorded."
            ),
        )
    })?;
    if catalog::compare_versions(&older, &newest) != catalog::VersionOrder::Older {
        return Err(err(
            "no_older_version",
            format!("{older} cannot be shown to be older than {newest}."),
        ));
    }
    engine.build(&plan.plan_hash)?;
    let source = engine.stage(&plan.plan_hash);
    let manifest = source.load()?;
    if manifest.ops.iter().any(|op| !matches!(op, Op::Put { .. })) {
        return Err(err(
            "unsupported",
            "The install also removes files or switches themes off; the fixture handles installs that only add files.",
        ));
    }
    let program = pick_program(&manifest, item).ok_or_else(|| {
        err(
            "no_program_file",
            format!("{item}'s package has no program file the fixture can change."),
        )
    })?;
    // The changed copy of the package's program file.
    let mut bytes = std::fs::read(
        source.file_path(
            manifest
                .ops
                .iter()
                .find_map(|op| match op {
                    Op::Put {
                        path, stage_file, ..
                    } if *path == program => Some(stage_file.as_str()),
                    _ => None,
                })
                .unwrap_or(&program),
        )?,
    )
    .map_err(|e| format!("{program} could not be read from the staged package: {e}"))?;
    let tail = bytes.len().saturating_sub(4);
    for byte in &mut bytes[tail..] {
        *byte ^= 0xFF;
    }
    let program_blob = Blob {
        sha256: carewrite::sha256_bytes(&bytes),
        size: bytes.len() as u64,
    };
    // A new staging folder (named by its own hash), so the plan's own stage stays what the plan built.
    let new_hash = hash16(&format!("lab-older:{}", manifest.plan_hash));
    let target = engine.stage(&new_hash);
    target.reset()?;
    let mut ops: Vec<Op> = Vec::new();
    for op in &manifest.ops {
        let Op::Put {
            path,
            item: of,
            stage_file,
            old,
            mode,
            ..
        } = op
        else {
            continue;
        };
        if *path == program {
            target.write_file(stage_file, &bytes)?;
            ops.push(Op::Put {
                path: path.clone(),
                item: of.clone(),
                stage_file: stage_file.clone(),
                new: program_blob.clone(),
                old: old.clone(),
                mode: mode.clone(),
            });
        } else if path == RECORD_REL {
            let text = std::fs::read_to_string(source.file_path(stage_file)?)
                .map_err(|e| format!("the staged record could not be read: {e}"))?;
            let mut record: cardrecord::InstalledRecord = serde_json::from_str(&text)
                .map_err(|e| format!("the staged record is not readable: {e}"))?;
            let entry = record.items.get_mut(item).ok_or_else(|| {
                err(
                    "no_record",
                    format!("The staged record has no entry for {item}."),
                )
            })?;
            entry.version = Some(older.clone());
            for file in entry.files.iter_mut().filter(|f| f.path == program) {
                file.sha256 = Some(program_blob.sha256.clone());
            }
            let text = cardrecord::record_text(&record);
            target.write_file(stage_file, text.as_bytes())?;
            ops.push(Op::Put {
                path: path.clone(),
                item: of.clone(),
                stage_file: stage_file.clone(),
                new: Blob {
                    sha256: carewrite::sha256_bytes(text.as_bytes()),
                    size: text.len() as u64,
                },
                old: old.clone(),
                mode: mode.clone(),
            });
        } else {
            let data = std::fs::read(source.file_path(stage_file)?)
                .map_err(|e| format!("{path} could not be read from the staged package: {e}"))?;
            target.write_file(stage_file, &data)?;
            ops.push(op.clone());
        }
    }
    let fixture = StageManifest {
        version: 1,
        plan_hash: new_hash,
        card: manifest.card.clone(),
        created_at: manifest.created_at.clone(),
        ops,
        bytes_new: 0,
        bytes_needed: 0,
        notes: vec![format!(
            "Lab fixture: an older build of {item}, made by changing a few bytes of the staged package file."
        )],
        steps: vec![serde_json::json!({"id": item, "name": item, "kind": "app", "to": older})],
        stage_hash: String::new(),
    }
    .seal();
    target.save_manifest(&fixture)?;
    let applied = engine.apply_stage(&target, &Hooks::none())?;
    note_run(
        engine,
        "older",
        &applied.run,
        item,
        Some(&program),
        &format!("an older build of {item} ({older}): {program} changed by a few bytes"),
    )?;
    Ok(FixtureOutcome {
        kind: "older".into(),
        run: applied.run,
        item: item.to_string(),
        detail: format!(
            "Placed an older build of {item}: {program} has a few bytes changed and the card's record says version {older} (the newest is {newest})."
        ),
        path: program,
        recorded_version: Some(older),
    })
}

/// Appends one byte to a file the record names for `item`, so the file no longer matches the record.
pub fn modified(engine: &mut dyn LabEngine, item: &str) -> EResult<FixtureOutcome> {
    let journal = open_journal(engine)?;
    let root = engine.root()?;
    let record = cardrecord::read_full_record(&root)
        .record
        .and_then(|r| r.items.get(item).cloned())
        .ok_or_else(|| {
            err(
                "not_recorded",
                format!("The card's record has no entry for {item}, so there is no file of it to change. Place an older build first (lab-fixture-older)."),
            )
        })?;
    let from_journal = journal
        .entries
        .iter()
        .rev()
        .find(|e| e.kind == "older" && e.item == item && !e.undone)
        .and_then(|e| e.path.clone());
    let path = from_journal
        .or_else(|| {
            record
                .files
                .iter()
                .map(|f| f.path.clone())
                .find(|p| looks_like_program(&p.to_ascii_lowercase()))
        })
        .or_else(|| record.files.first().map(|f| f.path.clone()))
        .ok_or_else(|| {
            err(
                "not_recorded",
                format!("The record names no file for {item}."),
            )
        })?;
    let old = carewrite::file_state(&root, &path)?.ok_or_else(|| {
        err(
            "missing_file",
            format!("{path} is not on the card, so it cannot be changed."),
        )
    })?;
    let mut bytes = std::fs::read(carewrite::card_path(&root, &path)?)
        .map_err(|e| format!("{path} could not be read: {e}"))?;
    bytes.push(0);
    let new = Blob {
        sha256: carewrite::sha256_bytes(&bytes),
        size: bytes.len() as u64,
    };
    let hash = hash16(&format!("lab-modified:{path}:{}", old.sha256));
    let target = engine.stage(&hash);
    target.reset()?;
    target.write_file(&path, &bytes)?;
    let manifest = StageManifest {
        version: 1,
        plan_hash: hash,
        card: engine.identity()?,
        created_at: crate::core::clock::now_rfc3339(),
        ops: vec![Op::Put {
            path: path.clone(),
            item: item.to_string(),
            stage_file: path.clone(),
            new,
            old: Some(old),
            mode: "U".to_string(),
        }],
        bytes_new: 0,
        bytes_needed: 0,
        notes: vec![format!(
            "Lab fixture: one byte appended to {path}, so it no longer matches the card's record."
        )],
        steps: vec![serde_json::json!({"id": item, "name": item, "kind": "app"})],
        stage_hash: String::new(),
    }
    .seal();
    target.save_manifest(&manifest)?;
    let applied = engine.apply_stage(&target, &Hooks::none())?;
    note_run(
        engine,
        "modified",
        &applied.run,
        item,
        Some(&path),
        &format!("one byte appended to {path}"),
    )?;
    Ok(FixtureOutcome {
        kind: "modified".into(),
        run: applied.run,
        item: item.to_string(),
        detail: format!("Appended one byte to {path}, so it no longer matches the card's record."),
        path,
        recorded_version: None,
    })
}

/// What `clean` did.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CleanOutcome {
    /// There was a lab journal for this card.
    pub had_journal: bool,
    /// The runs that were put back now (newest first).
    pub undone: Vec<String>,
    /// The card's file manifest equals the baseline (None when there was no journal to compare with).
    pub equals_baseline: Option<bool>,
    /// What differs from the baseline, when it does.
    pub difference: Option<FilesDiff>,
}

/// Puts back exactly what the lab made (newest first), checks the card against the baseline manifest and, when they are equal, removes the
/// journal and the baseline. A card that differs keeps its journal, so nothing is lost track of.
pub fn clean(engine: &mut dyn LabEngine) -> EResult<CleanOutcome> {
    let path = engine.journal_path();
    let Some(mut journal) = Journal::load(&path)? else {
        return Ok(CleanOutcome {
            had_journal: false,
            undone: Vec::new(),
            equals_baseline: None,
            difference: None,
        });
    };
    let mut undone = Vec::new();
    for index in (0..journal.entries.len()).rev() {
        if journal.entries[index].undone {
            continue;
        }
        let run = journal.entries[index].run.clone();
        match engine.undo(&run) {
            Ok(_) => undone.push(run),
            Err(e) if e.code == "already_undone" => {}
            Err(e) => {
                journal.save(&path)?;
                return Err(err(
                    &e.code,
                    format!(
                        "Run {run} could not be put back: {e} The lab journal is kept; the card is not clean."
                    ),
                ));
            }
        }
        journal.entries[index].undone = true;
        journal.save(&path)?;
    }
    let baseline_file = journal
        .baseline
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| baseline_path(&path));
    let baseline = labfiles::load(&baseline_file)?;
    let now = snapshot(engine)?;
    let difference = labfiles::diff(&baseline, &now);
    let equal = difference.identical;
    if equal {
        // The journal and the baseline are files on this computer; they are removed only when the card is proven clean.
        std::fs::remove_file(&path)
            .map_err(|e| format!("the lab journal could not be removed: {e}"))?;
        let _ = std::fs::remove_file(&baseline_file);
    }
    Ok(CleanOutcome {
        had_journal: true,
        undone,
        equals_baseline: Some(equal),
        difference: (!equal).then_some(difference),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_version_is_one_step_down_and_only_for_plain_numbers() {
        assert_eq!(older_version("4.2.0").as_deref(), Some("4.1.0"));
        assert_eq!(older_version("2.0.1").as_deref(), Some("2.0.0"));
        assert_eq!(older_version("v1.12.2").as_deref(), Some("v1.12.1"));
        assert_eq!(older_version("1.0.0").as_deref(), Some("0.0.0"));
        assert_eq!(older_version("0.0.0"), None);
        assert_eq!(older_version("nxt-3.0.2"), None);
        assert_eq!(older_version("2024-11-01"), None);
        for newest in ["4.2.0", "2.0.1", "10.0.0"] {
            let older = older_version(newest).unwrap();
            assert_eq!(
                catalog::compare_versions(&older, newest),
                catalog::VersionOrder::Older,
                "{older} < {newest}"
            );
        }
    }
}
