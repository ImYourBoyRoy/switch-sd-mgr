// ./src-tauri/src/core/careremove.rs
//! Taking an app off a card: which files are PROVEN to be the app's, which settings stay, and what would stop working. Read-only.
//! Operational Notes: the removal is one more kind of step of the care plan (`carecurrent`, `PlanOptions::remove`): this module decides WHAT goes, the
//! build (`carestage`) turns each file into the same `Op::Remove` an update's old files use, and the one writer (`carewrite`) saves every file first,
//! checks its bytes, removes it, and writes the undo file. A file is the app's only with evidence, in this order: the card's install record
//! (`switch/switch-sd-mgr/installed.json`, with the checksum the card must still have), the Homebrew App Store's `manifest.install` (libget) for the
//! app, the file lists of its remembered packages (the card's bytes must be byte for byte one of the files that package shipped), the program file
//! the card scan found the app by (an `.nro`, an `.ovl`, a boot payload), the background module's own files under `atmosphere/contents/<title id>/`
//! (`exefs.nsp`, `flags/boot2.flag`, `toolbox.json`; only a title id the app owns), and the companion files the app is known to ship
//! (`careapps::COMPANIONS`). Everything else stays: settings (`G` files, configuration files, `config/<app>/`), saves, another app's files,
//! Atmosphere, Hekate, the system software, themes, boot-menu entries and games. A file that is not provably the app's is never listed; an app with
//! no provable file is refused in three parts. Empty folders are left (a removal never removes a folder; only the card tidy-up, `caretidy`, does), and a folder that still holds anything after the
//! removal is listed as kept. Reads the card; writes nothing.
use super::cardrecord::{FullRecord, LibgetPackage, LibgetRead};
use super::careapps::{self, AppItem};
use super::carecontent::PackageCache;
use super::carestage;
use super::carewrite::{self, Resolved};
use super::catalog::{self, AppEntry};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The most files one removal lists (a longer list is not something this app can prove one by one).
pub const MAX_FILES: usize = 1500;
/// The most settings and folders listed as staying.
const MAX_KEPT: usize = 200;
/// The title id of the Overlay Loader (`nx-ovlloader`): every Tesla overlay starts through it.
const OVERLAY_LOADER_TID: &str = "420000000007E51A";
/// Where the overlay menu program lives (Tesla Menu and Ultrahand both use it): the overlays are opened from it.
const OVERLAY_MENU: &str = "switch/.overlays/ovlmenu.ovl";

/// One file a removal takes off the card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoveFile {
    /// Below the card root, in the card's own spelling.
    pub path: String,
    /// The card's bytes when the plan was made: the build and the writer refuse a card whose file is different.
    pub sha256: String,
    pub size: u64,
    /// What proves the file is the app's: `record`, `libget`, `package`, `found`, `module`, `companion` or `libget_record` (the store's own
    /// bookkeeping for the app: without it the store would still list the app as installed).
    pub proof: String,
}

/// Something that stays: a settings file (`sha256` set) or a folder (the path ends in `/`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeptEntry {
    pub path: String,
    pub sha256: Option<String>,
}

/// One folder a card tidy-up removes (`caretidy`): after the files listed before it, and only when it is empty by then. `holds` is everything inside it
/// at plan time (files and folders, below the card root) that the same run removes first; empty for a folder that is empty already.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoveFolder {
    pub path: String,
    pub holds: Vec<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One app to take off, exactly as the plan showed it: what the build and the apply work from. A card tidy-up (`tidy`, `caretidy`) uses the same
/// shape: its `files` are the old signature patch files and its `dirs` the folders that are left empty.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageRemoval {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub files: Vec<RemoveFile>,
    pub kept: Vec<KeptEntry>,
    /// The card's install record has an entry for the app: the build takes it out of the record.
    pub in_record: bool,
    /// Folders removed after the files (a card tidy-up only), deepest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dirs: Vec<RemoveFolder>,
    /// This is a card tidy-up (`static_patches`, `empty_folders`), not an app: the build checks its files against the signature-patch list, not
    /// the app rules.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tidy: bool,
}

impl StageRemoval {
    /// The bytes the removal frees.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Why an app is not removed, in the three plain parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveRefusal {
    pub code: &'static str,
    pub what: String,
    pub safe: String,
    pub todo: String,
}

pub(crate) fn refused(code: &'static str, what: String, safe: &str, todo: &str) -> RemoveRefusal {
    RemoveRefusal {
        code,
        what,
        safe: safe.to_string(),
        todo: todo.to_string(),
    }
}

/// The things a removal never touches, asked for by id: Atmosphere, Hekate, the system software, the Home Menu themes and games (a title id).
/// None for an id that may be an app.
pub fn not_allowed(id: &str) -> Option<RemoveRefusal> {
    let lower = id.trim().to_ascii_lowercase();
    let safe = "Nothing was changed, and it is exactly as it was.";
    let (what, todo) = match lower.as_str() {
        "atmosphere" | "hekate" => (
            format!(
                "{} starts your Switch, so this app never removes it.",
                if lower == "atmosphere" {
                    "Atmosphere"
                } else {
                    "Hekate"
                }
            ),
            "To change it, update it from the list. To start over, set the card up again.",
        ),
        "system_software" | "firmware" => (
            "The system software is not an app on the card, so it cannot be removed.".to_string(),
            "To change it, use the Firmware page.",
        ),
        "themes" | "boot_menu" | "boot-menu" => (
            "The Home Menu themes and the boot menu are not apps, so they are not removed here."
                .to_string(),
            "Switch themes on or off, or change the boot menu, from their own pages.",
        ),
        _ if lower.len() == 16 && lower.chars().all(|c| c.is_ascii_hexdigit()) => (
            format!("\"{id}\" is a game, and games are not removed here."),
            "Remove a game from the Games page.",
        ),
        _ => return None,
    };
    Some(refused("remove_not_allowed", what, safe, todo))
}

/// What the removal of one app is worked out from.
pub struct RemoveContext<'a> {
    pub root: &'a Path,
    /// The merged app list (starters and catalogue): title ids and store package names.
    pub entries: &'a [AppEntry],
    /// Every app of the card's status.
    pub apps: &'a [AppItem],
    pub record: &'a FullRecord,
    pub libget: &'a LibgetRead,
    /// The remembered file lists of packages.
    pub cache: &'a PackageCache,
    /// The ids of every app removed in this plan, lower case (a file two of them share is the first one's to take).
    pub removing: &'a [String],
}

fn lower(text: &str) -> String {
    text.to_ascii_lowercase()
}

fn spelled(root: &Path, path: &str) -> Option<String> {
    match carewrite::resolve_existing(root, path) {
        Resolved::Path(p) => Some(p),
        Resolved::Ambiguous(_) => None,
    }
}

/// The title id of `atmosphere/contents/<title id>/...` (lower case), if the path is in a module's folder.
fn tid_of(rel_lower: &str) -> Option<String> {
    let rest = rel_lower.strip_prefix("atmosphere/contents/")?;
    let (tid, _) = rest.split_once('/')?;
    (!tid.is_empty()).then(|| tid.to_string())
}

/// The files of a background module that are the module's own whatever their kind: they are removed with it (the module is its program, its start
/// flag and its description), even though `toolbox.json` looks like a settings file.
fn module_file(rel_lower: &str) -> bool {
    let Some(rest) = rel_lower.strip_prefix("atmosphere/contents/") else {
        return false;
    };
    let Some((_, name)) = rest.split_once('/') else {
        return false;
    };
    matches!(
        name,
        "exefs.nsp" | "toolbox.json" | "flags/boot2.flag" | "flags/boot2.flag.disabled"
    )
}

/// A settings file: kept by default. A `G` file of a manifest, a configuration or data file, whatever the app.
fn is_setting(rel_lower: &str, mode: Option<&str>) -> bool {
    !module_file(rel_lower)
        && (mode.is_some_and(|m| m.eq_ignore_ascii_case("G"))
            || carestage::is_config_like(rel_lower))
}

/// Files no removal ever takes, whatever a list says: the start-up files and the boot chain, the firmware folder, console data, this app's own
/// folder, the Home Menu and system applets' folders, the boot payloads' other files, the restart payload, and the root files that start the card.
pub(crate) fn never_remove(rel_lower: &str) -> bool {
    const PREFIXES: [&str; 8] = [
        "sept/",
        "firmware/",
        "nintendo/",
        "emummc/",
        "backup/",
        "switch/switch-sd-mgr/",
        "atmosphere/contents_quarantine/",
        "atmosphere/automatic_backups/",
    ];
    const EXACT: [&str; 7] = [
        "atmosphere/package3",
        "atmosphere/stratosphere.romfs",
        "atmosphere/reboot_payload.bin",
        "atmosphere/fusee.bin",
        "hbmenu.nro",
        "boot.ini",
        "bootloader/update.bin",
    ];
    if PREFIXES.iter().any(|p| rel_lower.starts_with(p)) || EXACT.contains(&rel_lower) {
        return true;
    }
    // The boot menu keeps its settings, pictures and Nyx in `bootloader/`; only a payload `.bin` in `bootloader/payloads/` can be an app of its own.
    if rel_lower.starts_with("bootloader/") {
        let payload = rel_lower
            .strip_prefix("bootloader/payloads/")
            .is_some_and(|name| !name.contains('/') && name.ends_with(".bin"));
        let name = rel_lower.rsplit('/').next().unwrap_or_default();
        return !payload || name.starts_with("hekate_ctcaer") || name.starts_with("fusee");
    }
    // A `.bin` at the card's top level is a start-up payload (Hekate's own copies, `payload.bin`).
    if !rel_lower.contains('/') && rel_lower.ends_with(".bin") {
        return true;
    }
    // The system's own titles (the Home Menu, the settings applet and their themes) are never an app's module.
    tid_of(rel_lower).is_some_and(|tid| tid.starts_with("0100"))
}

/// The folders no removal ever calls "the app's own": too shared. Whatever else holds files after a removal is listed as staying.
fn shared_folder(dir_lower: &str) -> bool {
    !dir_lower.contains('/')
        || matches!(
            dir_lower,
            "atmosphere/contents"
                | "atmosphere/config"
                | "atmosphere/exefs_patches"
                | "atmosphere/kips"
                | "atmosphere/hosts"
                | "switch/.overlays"
                | "switch/.get"
                | "switch/.get/packages"
                | "bootloader/payloads"
                | "bootloader/ini"
                | "bootloader/res"
        )
}

/// What a proof says, in plain words (the reason shown for a file in the undo list and the build).
pub(crate) fn proof_words(proof: &str) -> &'static str {
    match proof {
        "record" => "the card's install record lists it and its bytes are what was installed",
        "libget" => "the Homebrew App Store's list for this app names it",
        "package" => "it is byte for byte a file of this app's package",
        "found" => "it is the app's own program file",
        "module" => "it is the module's own file in its own folder",
        "companion" => "it is a file this app is known to ship",
        "libget_record" => "it is the store's own record of this app",
        "signature" => "it is a signature patch, now provided by sys-patch",
        _ => "it belongs to the app",
    }
}

struct Cand {
    path: String,
    proof: &'static str,
    sha: Option<String>,
}

const PROOFS: [&str; 7] = [
    "record",
    "libget",
    "package",
    "found",
    "module",
    "companion",
    "libget_record",
];

fn proof_rank(proof: &str) -> usize {
    PROOFS
        .iter()
        .position(|p| *p == proof)
        .unwrap_or(PROOFS.len())
}

/// The libget package that is this app's, by the store package's name (or the id the same name makes).
fn libget_package<'a>(
    libget: &'a LibgetRead,
    app: &AppItem,
    entry: Option<&AppEntry>,
) -> Option<&'a LibgetPackage> {
    let wanted = entry
        .and_then(|e| e.package.as_ref())
        .map(|p| p.name.as_str());
    libget.packages.iter().find(|l| {
        wanted.is_some_and(|w| w.eq_ignore_ascii_case(&l.name))
            || catalog::package_id(&l.name) == lower(&app.id)
            || catalog::squash(&l.name) == catalog::squash(&app.id)
    })
}

/// Every path another app that STAYS has a claim on (its record, its store manifest, its remembered packages, Atmosphere's and Hekate's packages):
/// a file in this set is shared, so it is never removed with this app.
fn claimed_by_others(ctx: &RemoveContext<'_>, app: &AppItem) -> BTreeSet<String> {
    let mut claimed = BTreeSet::new();
    let removing = |id: &str| ctx.removing.iter().any(|r| r.eq_ignore_ascii_case(id));
    if let Some(record) = &ctx.record.record {
        for (id, entry) in &record.items {
            if id.eq_ignore_ascii_case(&app.id) || removing(id) {
                continue;
            }
            claimed.extend(entry.files.iter().map(|f| lower(&f.path)));
        }
    }
    // The store packages of the apps being removed are theirs; every other one is somebody else's.
    let own_names: BTreeSet<String> = ctx
        .apps
        .iter()
        .filter(|a| removing(&a.id))
        .filter_map(|a| {
            let entry = ctx
                .entries
                .iter()
                .find(|e| e.id.eq_ignore_ascii_case(&a.id));
            libget_package(ctx.libget, a, entry).map(|l| l.name.clone())
        })
        .collect();
    for package in &ctx.libget.packages {
        if own_names.contains(&package.name) {
            continue;
        }
        claimed.extend(package.files.iter().map(|f| lower(&f.path)));
    }
    let installed: BTreeSet<String> = ctx
        .apps
        .iter()
        .filter(|a| a.installed.is_some())
        .map(|a| lower(&a.id))
        .collect();
    for (key, package) in &ctx.cache.packages {
        let other = key.split('@').next().unwrap_or_default();
        if removing(other) {
            continue;
        }
        if installed.contains(other) || other == "atmosphere" || other == "hekate" {
            claimed.extend(package.files.iter().map(|f| lower(&f.path)));
        }
    }
    claimed
}

/// The plain files below a card folder, to a depth, as card paths (a folder that is not there gives none).
fn files_below(root: &Path, dir: &str, depth: usize, cap: usize) -> Vec<String> {
    let Some(rel) = spelled(root, dir.trim_end_matches('/')) else {
        return Vec::new();
    };
    walkdir::WalkDir::new(root.join(&rel))
        .max_depth(depth)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            e.path()
                .strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        })
        .take(cap)
        .collect()
}

/// Whether a folder still holds a file after the removal (a file that is not one of the removed ones).
fn has_survivor(root: &Path, dir: &str, removed: &BTreeSet<String>) -> bool {
    files_below(root, dir, 8, 5000)
        .iter()
        .any(|f| !removed.contains(&lower(f)))
}

/// Works out the removal of one app. The error is the plain reason nothing is removed.
pub fn plan_removal(ctx: &RemoveContext<'_>, app: &AppItem) -> Result<StageRemoval, RemoveRefusal> {
    let name = app.name.as_str();
    if app.installed.is_none() {
        return Err(refused(
            "remove_not_installed",
            format!("{name} is not on this card, so there is nothing to remove."),
            "Nothing was changed.",
            "Nothing to do.",
        ));
    }
    let entry = ctx
        .entries
        .iter()
        .find(|e| e.id.eq_ignore_ascii_case(&app.id));
    let root = ctx.root;
    // The title ids of the modules that are this app's own (one that another app of the list names too is not).
    let other_tids: BTreeSet<String> = ctx
        .entries
        .iter()
        .filter(|o| !o.id.eq_ignore_ascii_case(&app.id))
        .flat_map(|o| o.title_ids().iter().map(|t| lower(t)))
        .collect();
    let own_tids: Vec<String> = entry
        .map(|e| {
            e.title_ids()
                .iter()
                .map(|t| lower(t))
                .filter(|t| !other_tids.contains(t))
                .collect()
        })
        .unwrap_or_default();

    let mut cands: Vec<Cand> = Vec::new();
    let mut settings: BTreeSet<String> = BTreeSet::new();
    let mut package_shas: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    // 1. The card's own install record.
    let record_entry = ctx.record.record.as_ref().and_then(|r| {
        r.items
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(&app.id))
            .map(|(_, item)| item)
    });
    for file in record_entry.map_or(&[][..], |e| e.files.as_slice()) {
        if is_setting(&lower(&file.path), file.mode.as_deref()) {
            settings.insert(file.path.clone());
        } else {
            cands.push(Cand {
                path: file.path.clone(),
                proof: "record",
                sha: file.sha256.clone(),
            });
        }
    }
    // 2. The Homebrew App Store's manifest, and its record folder for the package.
    if let Some(package) = libget_package(ctx.libget, app, entry) {
        for file in &package.files {
            if is_setting(&lower(&file.path), Some(file.mode.as_str())) {
                settings.insert(file.path.clone());
            } else {
                cands.push(Cand {
                    path: file.path.clone(),
                    proof: "libget",
                    sha: None,
                });
            }
        }
        if let Some(folder) = &ctx.libget.folder {
            let record_dir = format!("{folder}/packages/{}", package.name);
            for path in files_below(root, &record_dir, 2, 16) {
                cands.push(Cand {
                    path,
                    proof: "libget_record",
                    sha: None,
                });
            }
        }
    }
    // 3. The file lists of the app's remembered packages (every version): a file the card has byte for byte as one of them shipped it.
    for (_, package) in ctx.cache.versions_of(&app.id) {
        for file in &package.files {
            let path_lower = lower(&file.path);
            if is_setting(&path_lower, Some(file.mode.as_str())) {
                settings.insert(file.path.clone());
                continue;
            }
            package_shas
                .entry(path_lower)
                .or_default()
                .insert(file.sha256.clone());
            cands.push(Cand {
                path: file.path.clone(),
                proof: "package",
                sha: Some(file.sha256.clone()),
            });
        }
    }
    // 4. The program file the scan of the card found the app by.
    if let Some(path) = app.installed.as_ref().and_then(|i| i.path.clone()) {
        cands.push(Cand {
            path,
            proof: "found",
            sha: None,
        });
    }
    // 5. The module's own files, for a title id the app owns.
    for tid in &own_tids {
        for name in [
            "exefs.nsp",
            "flags/boot2.flag",
            "flags/boot2.flag.disabled",
            "toolbox.json",
        ] {
            cands.push(Cand {
                path: format!("atmosphere/contents/{tid}/{name}"),
                proof: "module",
                sha: None,
            });
        }
    }
    // 6. The files the app is known to ship next to its main one.
    for companion in careapps::companions_of(&app.id) {
        if companion.ends_with('/') {
            for path in files_below(root, companion, 4, 400) {
                if !is_setting(&lower(&path), None) {
                    cands.push(Cand {
                        path,
                        proof: "companion",
                        sha: None,
                    });
                }
            }
        } else {
            cands.push(Cand {
                path: companion.to_string(),
                proof: "companion",
                sha: None,
            });
        }
    }

    // Decide every path once: it must exist as a plain file, be nothing a removal never takes, be nobody else's, and pass the proof's own check.
    let claimed = claimed_by_others(ctx, app);
    let mut groups: BTreeMap<String, Vec<&Cand>> = BTreeMap::new();
    for cand in &cands {
        groups.entry(lower(&cand.path)).or_default().push(cand);
    }
    let mut files: Vec<RemoveFile> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    for (path_lower, mut group) in groups {
        group.sort_by_key(|c| proof_rank(c.proof));
        let Some(rel) = spelled(root, &group[0].path) else {
            continue;
        };
        let rel_lower = lower(&rel);
        if never_remove(&rel_lower)
            || carestage::clean_up_protected(&rel_lower)
            || claimed.contains(&rel_lower)
        {
            continue;
        }
        // The store's bookkeeping files are the store's, and only the app's own record folder is named for removal.
        let store_folder = rel_lower.starts_with("switch/.get/") || rel_lower.starts_with(".get/");
        if store_folder && !group.iter().any(|c| c.proof == "libget_record") {
            continue;
        }
        if let Some(tid) = tid_of(&rel_lower) {
            // A module's folder: the module's own title id, or a file the install of THIS app recorded in a folder no other app names.
            let owned = own_tids.contains(&tid)
                || (group.iter().any(|c| matches!(c.proof, "record" | "libget"))
                    && !other_tids.contains(&tid));
            if !owned {
                continue;
            }
        }
        let Ok(Some(blob)) = carewrite::file_state(root, &rel) else {
            continue;
        };
        let mut proof: Option<&'static str> = None;
        let mut differs = false;
        for cand in &group {
            let ok = match cand.proof {
                "record" => cand
                    .sha
                    .as_deref()
                    .is_none_or(|recorded| recorded.eq_ignore_ascii_case(&blob.sha256)),
                "package" => package_shas
                    .get(&path_lower)
                    .is_some_and(|shas| shas.iter().any(|s| s.eq_ignore_ascii_case(&blob.sha256))),
                _ => true,
            };
            if ok {
                proof = Some(cand.proof);
                break;
            }
            differs = true;
        }
        match proof {
            Some(proof) => files.push(RemoveFile {
                path: rel,
                sha256: blob.sha256,
                size: blob.size,
                proof: proof.to_string(),
            }),
            // The card's bytes are not what the app put there: the person changed it, so it stays.
            None if differs => changed.push(rel),
            None => {}
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if files.is_empty() {
        return Err(refused(
            "remove_unprovable",
            format!("I cannot tell which files belong to {name}, so nothing was removed."),
            "Nothing was changed, and every file on the card is exactly as it was.",
            "Remove it by hand from the card, or install it again with this app so its files are recorded, then plan the removal again.",
        ));
    }
    if files.len() > MAX_FILES {
        return Err(refused(
            "remove_unprovable",
            format!(
                "{name} lists {} files, more than this app proves one by one ({MAX_FILES}), so nothing was removed.",
                files.len()
            ),
            "Nothing was changed, and every file on the card is exactly as it was.",
            "Remove it by hand from the card.",
        ));
    }

    // What stays: the settings the lists name, the files the person changed, the app's own folder under `config/`, and any folder of the app that
    // still holds something (saves, its own data).
    let removed: BTreeSet<String> = files.iter().map(|f| lower(&f.path)).collect();
    let mut kept: BTreeMap<String, KeptEntry> = BTreeMap::new();
    for path in settings.iter().chain(changed.iter()) {
        let Some(rel) = spelled(root, path) else {
            continue;
        };
        if removed.contains(&lower(&rel)) {
            continue;
        }
        if let Ok(Some(blob)) = carewrite::file_state(root, &rel) {
            kept.insert(
                lower(&rel),
                KeptEntry {
                    path: rel,
                    sha256: Some(blob.sha256),
                },
            );
        }
    }
    let main_file = app.installed.as_ref().and_then(|i| i.path.as_deref());
    let mut names: BTreeSet<String> = BTreeSet::new();
    names.insert(catalog::squash(&app.id));
    names.insert(catalog::squash(&app.name));
    if let Some(package) = entry.and_then(|e| e.package.as_ref()) {
        names.insert(catalog::squash(&package.name));
        names.insert(catalog::squash(&package.title));
    }
    if let Some(main) = main_file {
        let parts: Vec<&str> = main.split('/').collect();
        if let Some(stem) = parts
            .last()
            .and_then(|f| f.rsplit_once('.').map(|(s, _)| s))
        {
            names.insert(catalog::squash(stem));
        }
        if parts.len() >= 3 && parts[0].eq_ignore_ascii_case("switch") && !parts[1].starts_with('.')
        {
            names.insert(catalog::squash(parts[1]));
        }
    }
    names.retain(|n| n.len() >= 3);
    if let Ok(dir) = std::fs::read_dir(
        root.join(spelled(root, "config").unwrap_or_else(|| "config".to_string())),
    ) {
        for item in dir.filter_map(Result::ok) {
            let folder = item.file_name().to_string_lossy().to_string();
            if item.path().is_dir() && names.contains(&catalog::squash(&folder)) {
                let path = format!("config/{folder}/");
                kept.insert(lower(&path), KeptEntry { path, sha256: None });
            }
        }
    }
    let mut looked_at: BTreeSet<String> = BTreeSet::new();
    for file in &files {
        let mut dir = file.path.rsplit_once('/').map(|(d, _)| d.to_string());
        while let Some(current) = dir {
            if shared_folder(&lower(&current)) {
                break;
            }
            // A folder is looked at once, however many removed files it held.
            if !looked_at.insert(lower(&current)) {
                break;
            }
            if has_survivor(root, &current, &removed) {
                let path = format!("{current}/");
                kept.insert(lower(&path), KeptEntry { path, sha256: None });
                break;
            }
            dir = current.rsplit_once('/').map(|(d, _)| d.to_string());
        }
    }
    let folders: Vec<String> = kept
        .values()
        .filter(|k| k.path.ends_with('/'))
        .map(|k| lower(&k.path))
        .collect();
    let mut kept: Vec<KeptEntry> = kept
        .into_values()
        .filter(|k| {
            k.path.ends_with('/')
                || !folders
                    .iter()
                    .any(|f| lower(&k.path).starts_with(f.as_str()))
        })
        .collect();
    kept.sort_by(|a, b| a.path.cmp(&b.path));
    kept.truncate(MAX_KEPT);
    Ok(StageRemoval {
        id: app.id.clone(),
        name: app.name.clone(),
        version: app.installed.as_ref().and_then(|i| i.version.clone()),
        files,
        kept,
        in_record: record_entry.is_some(),
        dirs: Vec::new(),
        tidy: false,
    })
}

/// What would stop working if `app` went and the others stayed: the apps and the plain reason, or None. The Overlay Loader starts every overlay,
/// and the overlay menu is where they are opened from.
pub fn dependants(
    app: &AppItem,
    entry: Option<&AppEntry>,
    apps: &[AppItem],
    removing: &[String],
) -> Option<(Vec<String>, String)> {
    let is_loader = app.id.eq_ignore_ascii_case("nx_ovlloader")
        || entry.is_some_and(|e| {
            e.title_ids()
                .iter()
                .any(|t| t.eq_ignore_ascii_case(OVERLAY_LOADER_TID))
        });
    let is_menu = app
        .installed
        .as_ref()
        .and_then(|i| i.path.as_deref())
        .is_some_and(|p| p.eq_ignore_ascii_case(OVERLAY_MENU));
    if !is_loader && !is_menu {
        return None;
    }
    let names: Vec<String> = apps
        .iter()
        .filter(|a| {
            a.kind == "overlay"
                && a.installed.is_some()
                && !a.id.eq_ignore_ascii_case(&app.id)
                && !removing.iter().any(|r| r.eq_ignore_ascii_case(&a.id))
                // Another overlay menu is not opened from this one.
                && (is_loader
                    || a.installed
                        .as_ref()
                        .and_then(|i| i.path.as_deref())
                        .is_none_or(|p| !p.eq_ignore_ascii_case(OVERLAY_MENU)))
        })
        .map(|a| a.name.clone())
        .collect();
    if names.is_empty() {
        return None;
    }
    let list = if names.len() > 3 {
        format!("{} and {} more", names[..3].join(", "), names.len() - 3)
    } else {
        names.join(", ")
    };
    let why = if is_loader {
        format!(
            "{list} would not open without {}, which every overlay starts through.",
            app.name
        )
    } else {
        format!(
            "{list} would not open without {}, the menu overlays are opened from.",
            app.name
        )
    };
    Some((names, why))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::cardrecord::{InstalledRecord, LibgetFile, RecordFile, RecordItem};
    use crate::core::careapps::{AppIcon, AppReason, InstalledApp};
    use crate::core::carecontent::ManifestFile;
    use std::fs;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-careremove-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn sha(bytes: &[u8]) -> String {
        carewrite::sha256_bytes(bytes)
    }

    fn app(id: &str, name: &str, kind: &'static str, path: Option<&str>) -> AppItem {
        AppItem {
            id: id.to_string(),
            name: name.to_string(),
            summary: None,
            category: None,
            author: None,
            license: None,
            project_url: None,
            kind,
            status: "current",
            installed: Some(InstalledApp {
                version: Some("1.0.0".to_string()),
                read_from: "nro",
                path: path.map(str::to_string),
            }),
            latest: None,
            origins: Vec::new(),
            tracked_by: None,
            recommended: false,
            left_alone: false,
            icon: AppIcon {
                kind: "monogram",
                path: None,
                name: None,
                letter: "X".to_string(),
            },
            reason: AppReason {
                code: "up_to_date",
                message: String::new(),
            },
        }
    }

    fn entry(id: &str, title_ids: &[&str]) -> AppEntry {
        let starter = catalog::Starter {
            id: id.to_string(),
            name: id.to_string(),
            note: None,
            repo: None,
            alt_repo: None,
            title_ids: title_ids.iter().map(|t| t.to_string()).collect(),
        };
        catalog::merge(&[starter], None).remove(0)
    }

    fn record_of(id: &str, files: Vec<RecordFile>) -> FullRecord {
        let mut record = InstalledRecord {
            version: 1,
            ..Default::default()
        };
        record.items.insert(
            id.to_string(),
            RecordItem {
                version: Some("1.0.0".into()),
                files,
                ..Default::default()
            },
        );
        FullRecord {
            state: "ok",
            record: Some(record),
        }
    }

    fn rec_file(path: &str, bytes: &[u8], mode: &str) -> RecordFile {
        RecordFile {
            path: path.to_string(),
            sha256: Some(sha(bytes)),
            mode: Some(mode.to_string()),
        }
    }

    struct World {
        entries: Vec<AppEntry>,
        apps: Vec<AppItem>,
        record: FullRecord,
        libget: LibgetRead,
        cache: PackageCache,
    }

    impl World {
        fn new() -> Self {
            Self {
                entries: Vec::new(),
                apps: Vec::new(),
                record: FullRecord {
                    state: "none",
                    record: None,
                },
                libget: LibgetRead::absent(),
                cache: PackageCache::default(),
            }
        }

        fn plan(&self, root: &Path, id: &str) -> Result<StageRemoval, RemoveRefusal> {
            let removing = vec![id.to_ascii_lowercase()];
            let ctx = RemoveContext {
                root,
                entries: &self.entries,
                apps: &self.apps,
                record: &self.record,
                libget: &self.libget,
                cache: &self.cache,
                removing: &removing,
            };
            let app = self.apps.iter().find(|a| a.id == id).unwrap();
            plan_removal(&ctx, app)
        }
    }

    fn paths(removal: &StageRemoval) -> Vec<&str> {
        removal.files.iter().map(|f| f.path.as_str()).collect()
    }

    #[test]
    fn a_program_app_goes_by_its_record_and_its_settings_and_saves_stay() {
        let root = temp("nro");
        put(&root, "switch/Checkpoint/Checkpoint.nro", b"program");
        put(&root, "switch/Checkpoint/res/icon.jpg", b"icon");
        put(&root, "switch/Checkpoint/saves/slot1.bin", b"a save");
        put(&root, "config/checkpoint/config.json", b"settings");
        let mut world = World::new();
        world.apps = vec![app(
            "checkpoint",
            "Checkpoint",
            "app",
            Some("switch/Checkpoint/Checkpoint.nro"),
        )];
        world.record = record_of(
            "checkpoint",
            vec![
                rec_file("switch/Checkpoint/Checkpoint.nro", b"program", "U"),
                rec_file("switch/Checkpoint/res/icon.jpg", b"icon", "U"),
                rec_file("config/checkpoint/config.json", b"settings", "G"),
            ],
        );
        let removal = world.plan(&root, "checkpoint").unwrap();
        assert_eq!(
            paths(&removal),
            [
                "switch/Checkpoint/Checkpoint.nro",
                "switch/Checkpoint/res/icon.jpg"
            ]
        );
        assert!(removal.in_record);
        assert_eq!(removal.files[0].proof, "record");
        let kept: Vec<&str> = removal.kept.iter().map(|k| k.path.as_str()).collect();
        assert!(kept.contains(&"config/checkpoint/"), "{kept:?}");
        assert!(
            kept.contains(&"switch/Checkpoint/"),
            "the saves folder stays: {kept:?}"
        );
        assert!(
            !kept.contains(&"config/checkpoint/config.json"),
            "a file inside a kept folder is not listed twice: {kept:?}"
        );
        assert_eq!(
            fs::read(root.join("config/checkpoint/config.json")).unwrap(),
            b"settings"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_background_module_goes_by_its_own_title_id_folder_and_never_by_another_apps() {
        let root = temp("module");
        put(
            &root,
            "atmosphere/contents/420000000000000E/exefs.nsp",
            b"module",
        );
        put(
            &root,
            "atmosphere/contents/420000000000000E/flags/boot2.flag",
            b"",
        );
        put(
            &root,
            "atmosphere/contents/420000000000000E/toolbox.json",
            b"{}",
        );
        put(
            &root,
            "atmosphere/contents/420000000000000E/romfs/data.bin",
            b"data",
        );
        put(
            &root,
            "atmosphere/contents/4200000000000099/exefs.nsp",
            b"another module",
        );
        put(&root, "config/sys-ftpd/config.ini", b"port=21");
        let mut world = World::new();
        world.entries = vec![
            entry("sys_ftpd", &["420000000000000E"]),
            entry("other", &["4200000000000099"]),
        ];
        world.apps = vec![app("sys_ftpd", "sys-ftpd", "module", None)];
        let removal = world.plan(&root, "sys_ftpd").unwrap();
        assert_eq!(
            paths(&removal),
            [
                "atmosphere/contents/420000000000000E/exefs.nsp",
                "atmosphere/contents/420000000000000E/flags/boot2.flag",
                "atmosphere/contents/420000000000000E/toolbox.json"
            ]
        );
        assert!(removal.files.iter().all(|f| f.proof == "module"));
        let kept: Vec<&str> = removal.kept.iter().map(|k| k.path.as_str()).collect();
        assert!(kept.contains(&"config/sys-ftpd/"), "{kept:?}");
        assert!(
            kept.contains(&"atmosphere/contents/420000000000000E/"),
            "its romfs data stays: {kept:?}"
        );
        assert!(
            root.join("atmosphere/contents/4200000000000099/exefs.nsp")
                .exists()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_record_that_names_another_modules_folder_or_a_system_title_is_not_followed() {
        let root = temp("foreign");
        put(&root, "switch/App/App.nro", b"program");
        put(
            &root,
            "atmosphere/contents/4200000000000099/exefs.nsp",
            b"another module",
        );
        put(
            &root,
            "atmosphere/contents/0100000000001000/romfs/theme.bin",
            b"a theme",
        );
        put(&root, "atmosphere/package3", b"package3");
        put(&root, "bootloader/hekate_ipl.ini", b"menu");
        put(&root, "hbmenu.nro", b"menu program");
        let mut world = World::new();
        world.entries = vec![entry("app", &[]), entry("other", &["4200000000000099"])];
        world.apps = vec![app("app", "App", "app", Some("switch/App/App.nro"))];
        world.record = record_of(
            "app",
            vec![
                rec_file("switch/App/App.nro", b"program", "U"),
                rec_file(
                    "atmosphere/contents/4200000000000099/exefs.nsp",
                    b"another module",
                    "U",
                ),
                rec_file(
                    "atmosphere/contents/0100000000001000/romfs/theme.bin",
                    b"a theme",
                    "U",
                ),
                rec_file("atmosphere/package3", b"package3", "U"),
                rec_file("bootloader/hekate_ipl.ini", b"menu", "U"),
                rec_file("hbmenu.nro", b"menu program", "U"),
            ],
        );
        let removal = world.plan(&root, "app").unwrap();
        assert_eq!(paths(&removal), ["switch/App/App.nro"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_the_person_changed_a_shared_file_and_a_file_not_in_any_list_stay() {
        let root = temp("shared");
        put(&root, "switch/App/App.nro", b"program");
        put(&root, "switch/App/lib.nro", b"edited by the person");
        put(&root, "switch/Shared/helper.nro", b"helper");
        put(&root, "switch/App/notes-i-made.bin", b"mine");
        let mut world = World::new();
        world.apps = vec![
            app("app", "App", "app", Some("switch/App/App.nro")),
            app("friend", "Friend", "app", Some("switch/Friend/Friend.nro")),
        ];
        world.record = record_of(
            "app",
            vec![
                rec_file("switch/App/App.nro", b"program", "U"),
                rec_file("switch/App/lib.nro", b"what the installer wrote", "U"),
                rec_file("switch/Shared/helper.nro", b"helper", "U"),
            ],
        );
        // The friend, which stays, also lists the helper.
        world.record.record.as_mut().unwrap().items.insert(
            "friend".into(),
            RecordItem {
                files: vec![rec_file("switch/Shared/helper.nro", b"helper", "U")],
                ..Default::default()
            },
        );
        let removal = world.plan(&root, "app").unwrap();
        assert_eq!(paths(&removal), ["switch/App/App.nro"]);
        let kept: Vec<&str> = removal.kept.iter().map(|k| k.path.as_str()).collect();
        assert!(
            kept.contains(&"switch/App/"),
            "the folder with the changed file and the person's own file stays: {kept:?}"
        );
        assert_eq!(
            fs::read(root.join("switch/App/lib.nro")).unwrap(),
            b"edited by the person"
        );
        assert!(root.join("switch/Shared/helper.nro").exists());
        assert!(root.join("switch/App/notes-i-made.bin").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_store_manifest_the_remembered_packages_and_the_companions_prove_files_too() {
        let root = temp("proofs");
        put(&root, "switch/.overlays/ovlmenu.ovl", b"menu");
        put(
            &root,
            "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
            b"companion",
        );
        put(&root, "switch/.overlays/lang/ultrahand/en.json", b"words");
        put(
            &root,
            "switch/.get/packages/ultrahand-overlay/info.json",
            b"{}",
        );
        put(
            &root,
            "switch/.get/packages/ultrahand-overlay/manifest.install",
            b"U: switch/.overlays/ovlmenu.ovl\n",
        );
        put(&root, "switch/.get/packages/other/info.json", b"{}");
        let mut world = World::new();
        world.apps = vec![app(
            "ultrahand_overlay",
            "Ultrahand",
            "overlay",
            Some("switch/.overlays/ovlmenu.ovl"),
        )];
        world.libget = LibgetRead {
            present: true,
            folder: Some("switch/.get".to_string()),
            repos: Vec::new(),
            packages: vec![LibgetPackage {
                name: "ultrahand-overlay".into(),
                title: None,
                version: None,
                category: None,
                files: vec![LibgetFile {
                    mode: "U".into(),
                    path: "switch/.overlays/ovlmenu.ovl".into(),
                }],
            }],
            problems: Vec::new(),
        };
        world.cache.put(
            "ultrahand_overlay",
            "1.0.0",
            vec![ManifestFile {
                path: "switch/.overlays/lang/ultrahand/en.json".into(),
                sha256: sha(b"words"),
                size: 5,
                mode: "U".into(),
            }],
            vec![],
        );
        let removal = world.plan(&root, "ultrahand_overlay").unwrap();
        let by_proof = |proof: &str| -> Vec<&str> {
            removal
                .files
                .iter()
                .filter(|f| f.proof == proof)
                .map(|f| f.path.as_str())
                .collect()
        };
        assert_eq!(by_proof("libget"), ["switch/.overlays/ovlmenu.ovl"]);
        assert_eq!(
            by_proof("companion"),
            ["switch/Ultrahand-Reload/Ultrahand-Reload.nro"]
        );
        assert_eq!(
            by_proof("libget_record"),
            [
                "switch/.get/packages/ultrahand-overlay/info.json",
                "switch/.get/packages/ultrahand-overlay/manifest.install"
            ]
        );
        // A config-like file of the package is settings: kept, even though a package lists it.
        assert!(
            root.join("switch/.overlays/lang/ultrahand/en.json")
                .exists()
        );
        assert!(root.join("switch/.get/packages/other/info.json").exists());
        assert!(!removal.files.iter().any(|f| f.path.contains("/other/")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_remembered_package_proves_a_file_only_when_the_cards_bytes_are_the_packages() {
        let root = temp("package");
        put(&root, "switch/Tool/Tool.nro", b"found program");
        put(&root, "switch/Tool/extra.nro", b"extra as shipped");
        put(&root, "switch/Tool/mine.nro", b"changed by the person");
        let mut world = World::new();
        world.apps = vec![app("tool", "Tool", "app", Some("switch/Tool/Tool.nro"))];
        let file = |path: &str, bytes: &[u8]| ManifestFile {
            path: path.into(),
            sha256: sha(bytes),
            size: bytes.len() as u64,
            mode: "U".into(),
        };
        world.cache.put(
            "tool",
            "1.0.0",
            vec![
                file("switch/Tool/Tool.nro", b"found program"),
                file("switch/Tool/extra.nro", b"extra as shipped"),
                file("switch/Tool/mine.nro", b"what the package shipped"),
            ],
            vec![],
        );
        let removal = world.plan(&root, "tool").unwrap();
        assert_eq!(
            paths(&removal),
            ["switch/Tool/Tool.nro", "switch/Tool/extra.nro"]
        );
        let kept: Vec<&str> = removal.kept.iter().map(|k| k.path.as_str()).collect();
        assert!(
            kept.contains(&"switch/Tool/"),
            "the folder with the changed file stays: {kept:?}"
        );
        assert!(root.join("switch/Tool/mine.nro").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_app_with_no_provable_file_and_an_app_that_is_not_there_are_refused_in_words() {
        let root = temp("refuse");
        let mut world = World::new();
        // Installed by the record, but not a single listed file is on the card.
        world.apps = vec![app("ghost", "Ghost", "app", None)];
        world.record = record_of("ghost", vec![rec_file("switch/Ghost/Ghost.nro", b"x", "U")]);
        let refusal = world.plan(&root, "ghost").unwrap_err();
        assert_eq!(refusal.code, "remove_unprovable");
        assert_eq!(
            refusal.what,
            "I cannot tell which files belong to Ghost, so nothing was removed."
        );
        assert!(!refusal.safe.is_empty() && !refusal.todo.is_empty());
        world.apps[0].installed = None;
        assert_eq!(
            world.plan(&root, "ghost").unwrap_err().code,
            "remove_not_installed"
        );
        for id in [
            "atmosphere",
            "Hekate",
            "system_software",
            "themes",
            "0100000000010000",
        ] {
            let refusal = not_allowed(id).unwrap_or_else(|| panic!("{id} is refused"));
            assert_eq!(refusal.code, "remove_not_allowed");
            assert!(
                !refusal.what.is_empty() && !refusal.safe.is_empty() && !refusal.todo.is_empty()
            );
        }
        assert!(not_allowed("checkpoint").is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_overlay_loader_and_the_overlay_menu_name_the_overlays_that_would_stop() {
        let loader = app("nx_ovlloader", "Overlay Loader", "module", None);
        let menu = app(
            "ultrahand_overlay",
            "Ultrahand",
            "overlay",
            Some(OVERLAY_MENU),
        );
        let sysclk = app(
            "sys_clk",
            "sys-clk",
            "overlay",
            Some("switch/.overlays/sys-clk-overlay.ovl"),
        );
        let apps = vec![loader.clone(), menu.clone(), sysclk.clone()];
        let (names, why) = dependants(&loader, None, &apps, &[]).unwrap();
        assert!(names.contains(&"sys-clk".to_string()) && names.contains(&"Ultrahand".to_string()));
        assert!(
            why.contains("sys-clk") && why.contains("Overlay Loader"),
            "{why}"
        );
        let (names, why) = dependants(&menu, None, &apps, &[]).unwrap();
        assert_eq!(names, vec!["sys-clk".to_string()]);
        assert!(why.contains("without Ultrahand"), "{why}");
        // Removed together, or not an overlay program: nothing is named.
        assert!(
            dependants(
                &loader,
                None,
                &apps,
                &["sys_clk".to_string(), "ultrahand_overlay".to_string()]
            )
            .is_none()
        );
        assert!(dependants(&sysclk, None, &apps, &[]).is_none());
    }
}
