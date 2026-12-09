// ./src-tauri/src/core/api/ownfiles.rs
//! "Your own files" as the one engine behind the My SD tile, `games own-files-*` and the MCP tools: the person's own folder compared with a card,
//! planned, put on the card through the journaled writer, read back and undone; and the other way round, saved from a card into the folder.
//! Operational Notes: a child of `core::api` (it uses the card finding, the one writing gate and the error mapping that live there). The decisions
//! are in `core::ownfiles`; this file finds the card and the folder, keeps the plan on this computer under its hash, takes the one operation lock,
//! turns the writer's progress into events and its refusals into the three plain parts. `own_files_status` only reads. `own_files_plan` reads
//! and keeps the plan. `own_files_apply` (`confirm` = the plan hash) writes the card through `carewrite` and is refused for a card this app
//! may not change. `own_files_undo` puts a run back exactly (it only accepts a run of this kind). `own_files_save_plan` and `own_files_save`
//! read a card (any card, the main card too) and write only the folder on this computer, adding files the folder does not have.
use super::*;
use crate::core::ownfiles as own;

/// What `own_files_status` and `own_files_plan` are asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OwnFilesRequest {
    /// `card:LABEL` of the card.
    pub card: String,
    /// The folder of your own files; this computer's own folder (Settings) when left out.
    #[serde(default)]
    pub folder: Option<String>,
    /// Also put the files the card has with other bytes (each is saved first). Off: they are shown and kept.
    #[serde(default)]
    pub replace_different: bool,
}

/// What `own_files_save_plan` and `own_files_save` are asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OwnFilesSaveRequest {
    pub card: String,
    #[serde(default)]
    pub folder: Option<String>,
    /// `own_files_save` only: the plan's `plan_hash`.
    #[serde(default)]
    pub confirm: String,
}

fn own_folder(folder: &Option<String>) -> PathBuf {
    match folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => userdata::Layout::current().custom_stuff_root,
    }
}

/// One folder file set against the card, for a screen's list.
#[derive(Debug, Clone, Serialize)]
pub struct OwnFileRow {
    /// Where it is (or goes) on the card.
    pub path: String,
    /// Its path in the folder.
    pub rel: String,
    pub kind: own::Kind,
    pub size: u64,
    pub state: own::State,
    /// This plan puts it on the card.
    pub will_put: bool,
}

/// How many files of one kind are where.
#[derive(Debug, Clone, Serialize)]
pub struct OwnGroup {
    pub kind: own::Kind,
    pub total: usize,
    pub same: usize,
    pub missing: usize,
    pub different: usize,
}

/// The result of `own_files_status` and `own_files_plan`.
#[derive(Debug, Clone, Serialize)]
pub struct OwnFilesView {
    pub card: String,
    pub is_main: bool,
    /// This app may change the card.
    pub writable: bool,
    pub writable_reason: Option<&'static str>,
    pub folder: String,
    pub folder_exists: bool,
    /// What `own_files_apply` needs as `confirm` (empty for a status, and when there is nothing to put).
    pub plan_hash: String,
    pub executable: bool,
    pub replace_different: bool,
    /// One plain sentence, said before anything is written.
    pub sentence: String,
    /// What Undo does, said before.
    pub undo: String,
    pub counts: own::Counts,
    pub groups: Vec<OwnGroup>,
    pub files: Vec<OwnFileRow>,
    pub left_out: Vec<own::LeftOut>,
    pub bytes_new: u64,
}

fn own_groups(entries: &[own::Entry]) -> Vec<OwnGroup> {
    let mut groups: Vec<OwnGroup> = Vec::new();
    for e in entries {
        let at = match groups.iter().position(|g| g.kind == e.kind) {
            Some(at) => at,
            None => {
                groups.push(OwnGroup {
                    kind: e.kind,
                    total: 0,
                    same: 0,
                    missing: 0,
                    different: 0,
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[at];
        g.total += 1;
        match e.state {
            own::State::Same => g.same += 1,
            own::State::Missing => g.missing += 1,
            own::State::Different => g.different += 1,
        }
    }
    groups.sort_by_key(|g| g.kind);
    groups
}

fn own_not_a_card_to_read(label: &str) -> ApiError {
    care_not_mounted(label)
}

/// The folder compared with the card. `dirs` is given for a plan (it is kept under its hash, and the card must be one this app may change).
fn own_files_view(
    request: &OwnFilesRequest,
    main_label: &str,
    dirs: Option<&carewrite::CareDirs>,
) -> ApiResult<OwnFilesView> {
    let (card, label) = care_find(main_label, &request.card)?;
    let looked = care::care_card(&card, &care_time());
    let mount = looked
        .mount
        .clone()
        .ok_or_else(|| own_not_a_card_to_read(&label))?;
    let folder = own_folder(&request.folder);
    let options = own::Options {
        replace_different: request.replace_different,
    };
    let library = own::scan(&folder);
    let plan = own::make_plan(&library, Path::new(&mount), options);
    let mut plan_hash = String::new();
    if let Some(dirs) = dirs {
        let handle = care_handle(&card, &label)?;
        // The main card (while it is locked) and a card that is not a Switch card are refused here: there is nothing to plan for them.
        open_writable(&handle)?;
        if plan.executable() {
            plan_hash = own::plan_hash(&handle.identity, options, &plan.puts);
            own::SavedPlan {
                version: 1,
                plan_hash: plan_hash.clone(),
                card: handle.identity.clone(),
                folder: folder.to_string_lossy().to_string(),
                options,
                created_at: care_time(),
                puts: plan.puts.clone(),
            }
            .save(&dirs.plans_root)
            .map_err(|message| {
                ApiError::new(ErrorCode::Io, message).safe("Nothing was changed on your card.")
            })?;
        }
    }
    let put: BTreeSet<&str> = plan.puts.iter().map(|p| p.rel.as_str()).collect();
    let sentence = if library.exists {
        own::sentence(&plan.counts, options)
    } else {
        "There is no folder of your own files yet. Make one, put your themes, scripts and boot pictures in it, then look again.".to_string()
    };
    Ok(OwnFilesView {
        card: format!("card:{label}"),
        is_main: looked.is_main,
        writable: looked.writable,
        writable_reason: looked.writable_reason,
        folder: folder.to_string_lossy().to_string(),
        folder_exists: library.exists,
        executable: plan.executable() && !plan_hash.is_empty(),
        plan_hash,
        replace_different: options.replace_different,
        sentence,
        undo: "Undo puts every replaced file back exactly as it was and removes every file this added.".to_string(),
        groups: own_groups(&plan.entries),
        files: plan
            .entries
            .iter()
            .map(|e| OwnFileRow {
                path: e.path.clone(),
                rel: e.rel.clone(),
                kind: e.kind,
                size: e.size,
                state: e.state,
                will_put: put.contains(e.rel.as_str()),
            })
            .collect(),
        counts: plan.counts,
        left_out: plan.left_out,
        bytes_new: plan.bytes_new,
    })
}

/// Reads your folder and one card and says, in plain words, which of your files are on the card, which are missing and which differ. Read-only:
/// nothing is written and no plan is kept. Works for any card that is open on this computer (the main card too).
pub fn own_files_status(request: &OwnFilesRequest, main_label: &str) -> ApiResult<OwnFilesView> {
    own_files_view(request, main_label, None)
}

/// Plans putting your files on one card: the files that are missing (and, with `replace_different`, the ones that differ, each saved first).
/// Read-only for the card; the plan is kept on this computer under its hash. Never the main card while it is locked.
pub fn own_files_plan(request: &OwnFilesRequest, main_label: &str) -> ApiResult<OwnFilesView> {
    own_files_plan_with(request, main_label, &care_dirs())
}

pub fn own_files_plan_with(
    request: &OwnFilesRequest,
    main_label: &str,
    dirs: &carewrite::CareDirs,
) -> ApiResult<OwnFilesView> {
    own_files_view(request, main_label, Some(dirs))
}

/// The result of `own_files_apply`.
#[derive(Debug, Clone, Serialize)]
pub struct OwnFilesApplyView {
    pub plan_hash: String,
    pub card: String,
    /// The id to pass to `own_files_undo` (or `care_undo`) as `confirm`.
    pub undo_id: String,
    pub run: String,
    pub resumed: bool,
    pub files_written: usize,
    pub bytes_written: u64,
    /// Every file read back from the card: its hash against what the plan promised.
    pub verified: own::Verify,
    pub summary: String,
}

/// Puts the plan's files on the card through the one card writer (a journal on the card, every replaced file copied to this computer and
/// hash-checked first, a temporary name then a rename, an undo record) and reads each one back. `confirm` is the plan's `plan_hash`. The plan is
/// made again first and must give the same hash: a card or a file in your folder that changed since the plan is refused and nothing is written.
/// A run that was stopped is finished from its own plan.
pub fn own_files_apply(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<OwnFilesApplyView> {
    own_files_apply_with(request, main_label, progress, &care_dirs())
}

pub fn own_files_apply_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<OwnFilesApplyView> {
    let saved =
        own::SavedPlan::load(&dirs.plans_root, request.confirm.trim()).map_err(|message| {
            ApiError::new(ErrorCode::ConfirmationRequired, message)
                .hint("plan first, then pass the plan's hash as confirm")
                .safe("Nothing was written to your card.")
        })?;
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let wc = open_writable(&handle)?;
    let folder = PathBuf::from(&saved.folder);
    let stopped = carewrite::unfinished_runs(wc.root())
        .iter()
        .any(|u| u.plan_hash == saved.plan_hash);
    let puts = if stopped {
        saved.puts.clone()
    } else {
        let plan = own::make_plan(&own::scan(&folder), wc.root(), saved.options);
        if own::plan_hash(&handle.identity, saved.options, &plan.puts) != saved.plan_hash {
            return Err(ApiError::new(
                ErrorCode::ConfirmationRequired,
                "Your folder or the card is not as it was when the plan was made.",
            )
            .hint("plan again and show the new plan")
            .safe("Nothing was written to your card."));
        }
        plan.puts
    };
    if puts.is_empty() {
        return Err(ApiError::refused("This plan puts nothing on the card.")
            .hint("everything of yours is already there")
            .safe("Nothing was written to your card."));
    }
    let stage = carewrite::StageDir::new(dirs.stage_dir(&saved.plan_hash));
    own::build_stage(
        &stage,
        &folder,
        &handle.identity,
        &saved.plan_hash,
        &puts,
        &care_time(),
    )
    .map_err(|m| {
        ApiError::new(ErrorCode::Io, m)
            .hint("plan again, then apply")
            .safe("Nothing was written to your card.")
    })?;
    let _guard = OperationGuard::acquire("own_files_apply")?;
    let names = BTreeMap::from([(own::ITEM_ID.to_string(), "your own files".to_string())]);
    let outcome = care_write_run(&wc, &stage, dirs, &mut |step| {
        progress.report(&care_write_event("own_files_apply", &step, &names))
    })
    .map_err(care_apply_error)?;
    care_progress(
        progress,
        "own_files_apply",
        "verify",
        "Reading your files back from the card",
    );
    let verified = own::verify(wc.root(), &puts);
    let count = puts.len();
    let summary = if verified.ok {
        format!(
            "Done. {} put on the card and read back exactly as planned.",
            if count == 1 {
                "1 file was".to_string()
            } else {
                format!("{count} files were")
            }
        )
    } else {
        "Your files were written, but reading them back did not match the plan; use Undo to put the card back exactly.".to_string()
    };
    Ok(OwnFilesApplyView {
        plan_hash: saved.plan_hash,
        card: format!("card:{label}"),
        undo_id: outcome.run.clone(),
        run: outcome.run,
        resumed: outcome.resumed,
        files_written: outcome.files_written,
        bytes_written: outcome.bytes_written,
        verified,
        summary,
    })
}

/// Puts a run of your own files back exactly: every replaced file returns from its saved copy, every file it added is removed, refusing (and
/// naming the files) when the card changed after it. `confirm` is the run id (`undo_id`). Only a run of this kind is accepted here.
pub fn own_files_undo(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<CareUndoView> {
    own_files_undo_with(request, main_label, progress, &care_dirs())
}

pub fn own_files_undo_with(
    request: &CareConfirmRequest,
    main_label: &str,
    progress: &dyn Progress,
    dirs: &carewrite::CareDirs,
) -> ApiResult<CareUndoView> {
    let run = request.confirm.trim();
    if let Ok(record) = carewrite::RunRecord::load(dirs, run)
        && !record.plan_hash.starts_with(own::PLAN_PREFIX)
    {
        return Err(
            ApiError::refused("That run did not put your own files on the card.")
                .hint("use care_undo for it")
                .safe("Nothing was changed."),
        );
    }
    care_undo_with(request, main_label, progress, dirs)
}

// ---------------------------------------------------------------------------------------------
// The other way: save what is on a card into your folder

/// One card file set against your folder, for a screen's list.
#[derive(Debug, Clone, Serialize)]
pub struct OwnSaveRow {
    /// Path on the card.
    pub path: String,
    /// Where it goes in your folder.
    pub rel: String,
    pub kind: own::Kind,
    pub size: u64,
    /// `missing` (your folder does not have it: it is added), `same` (it already has it) or `different` (it has it with other bytes: kept).
    pub state: own::State,
}

/// The result of `own_files_save_plan` and `own_files_save`.
#[derive(Debug, Clone, Serialize)]
pub struct OwnFilesSaveView {
    pub card: String,
    pub folder: String,
    /// What `own_files_save` needs as `confirm` (empty when there is nothing to add).
    pub plan_hash: String,
    pub executable: bool,
    pub sentence: String,
    pub new: usize,
    pub same: usize,
    pub different: usize,
    pub files: Vec<OwnSaveRow>,
    /// `own_files_save` only: the card paths that were added to your folder.
    pub added: Vec<String>,
}

fn own_save_view(
    request: &OwnFilesSaveRequest,
    main_label: &str,
) -> ApiResult<(OwnFilesSaveView, Vec<own::SaveEntry>, PathBuf, PathBuf)> {
    let (card, label) = care_find(main_label, &request.card)?;
    let handle = care_handle(&card, &label)?;
    let folder = own_folder(&request.folder);
    let entries = own::save_compare(&handle.mount, &folder);
    let count = |state| entries.iter().filter(|e| e.state == state).count();
    let (new, same, different) = (
        count(own::State::Missing),
        count(own::State::Same),
        count(own::State::Different),
    );
    let plan_hash = if new > 0 {
        own::save_hash(&handle.identity, &entries)
    } else {
        String::new()
    };
    let files = |n: usize| {
        if n == 1 {
            "1 file".to_string()
        } else {
            format!("{n} files")
        }
    };
    let sentence = if entries.is_empty() {
        format!("{label} has no themes, scripts or boot pictures of its own to save.")
    } else if new == 0 {
        "Everything of yours on this card is already in your folder.".to_string()
    } else {
        let mut text = format!("This adds {} from the card to your folder.", files(new));
        if same > 0 {
            text.push_str(&format!(" {} already there.", files(same)));
        }
        if different > 0 {
            text.push_str(&format!(
                " {} differ from your folder's and are not replaced.",
                files(different)
            ));
        }
        text.push_str(" Nothing on the card changes, and nothing in your folder is replaced.");
        text
    };
    let view = OwnFilesSaveView {
        card: format!("card:{label}"),
        folder: folder.to_string_lossy().to_string(),
        executable: new > 0,
        plan_hash,
        sentence,
        new,
        same,
        different,
        files: entries
            .iter()
            .map(|e| OwnSaveRow {
                path: e.path.clone(),
                rel: e.rel.clone(),
                kind: e.kind,
                size: e.size,
                state: e.state,
            })
            .collect(),
        added: Vec::new(),
    };
    Ok((view, entries, handle.mount.clone(), folder))
}

/// Says which of the things you put on a card yourself (themes, scripts, the boot picture) your folder does not have yet. Read-only.
pub fn own_files_save_plan(
    request: &OwnFilesSaveRequest,
    main_label: &str,
) -> ApiResult<OwnFilesSaveView> {
    Ok(own_save_view(request, main_label)?.0)
}

/// Copies those files into your folder (`confirm` = the plan's `plan_hash`). The card is only read; a file your folder already has is never
/// replaced; every copy is hash-checked.
pub fn own_files_save(
    request: &OwnFilesSaveRequest,
    main_label: &str,
) -> ApiResult<OwnFilesSaveView> {
    let (mut view, entries, mount, folder) = own_save_view(request, main_label)?;
    if request.confirm.trim().is_empty()
        || view.plan_hash.is_empty()
        || request.confirm.trim() != view.plan_hash
    {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            "The card or your folder is not as it was when the plan was made, or there is nothing to add.",
        )
        .hint("plan again with own_files_save_plan, then pass its plan_hash as confirm")
        .safe("Nothing was changed on the card or in your folder."));
    }
    let _guard = OperationGuard::acquire("own_files_save")?;
    let added = own::save_apply(&mount, &folder, &entries).map_err(|m| {
        ApiError::new(ErrorCode::Io, m)
            .hint("check there is room on this computer, then plan again")
            .safe("The card was not changed, and no file of yours was replaced.")
    })?;
    view.sentence = format!(
        "Done. {} added to your folder.",
        if added.len() == 1 {
            "1 file was".to_string()
        } else {
            format!("{} files were", added.len())
        }
    );
    view.added = added;
    Ok(view)
}
