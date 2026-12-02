// ./src-tauri/src/core/api/backups.rs
//! The backups of an emuMMC and the guards of a restore, as the one engine behind the Backups screen, `games emummc-backup*` and the MCP tools.
//! Operational Notes: a child of `core::api` (it uses the card finding, the keys rule and the error mapping that live there). `emummc_backup_plan`
//! (read-only) says which emuMMC would be copied, how, where, whether it fits with the 15 GiB reserve and how long it may take; `emummc_backup`
//! (`confirm` = the plan hash) reads the emuMMC without ever writing a card, copies it to `<repository>/<name>.img.part`, hashes it in the same pass,
//! renames it, writes `<name>.img.sha256` and `<name>.img.manifest.json`, then reads the finished image back and compares it with the hash before the
//! record says it was checked; a stop deletes what was made. `emummc_backup_verify` reads an image again and compares it with its record;
//! `emummc_backup_record` makes the record of an image that has none (it hashes the image, reads the system software when the keys allow, claims no
//! card and no console). `emummc_backups` lists the repository with each backup's record, its checked state and, for a named card, whether the
//! backup is of that very emuMMC. `restore_guard` is what `emummc_restore` shows and enforces: who the backup came from, and what a write needs.
//! The pure decisions are in `core::emmcbackup`; this file finds the card, reads its identity (the disk signature and the volume serial, never a
//! key), and turns the engine's answers into the one JSON every face returns.
use super::*;
use crate::core::emmcbackup::{
    self as eb, BackupManifest, CardIdentity, ConsoleId, EmummcKind, ImageInfo, LayoutClass,
    Record, TargetFacts,
};

// ---------------------------------------------------------------------------------------------
// What a card is: its identity, its console, its emuMMC

/// FAT, FAT32 and exFAT partition types: the card's data partition, whose volume serial is part of the card's identity.
const DATA_PARTITION_TYPES: [u8; 7] = [0x01, 0x04, 0x06, 0x0b, 0x0c, 0x0e, 0x07];

fn read_identity(disk: &Path, is_card: bool, card: &mut CardIdentity) {
    let Ok(mut reader) = nandstore::open_device_reader(disk) else {
        return;
    };
    let mut sector0 = [0u8; 512];
    if reader.read_at(0, &mut sector0).is_err() {
        return;
    }
    if !is_card {
        // An image file copy has no partition table: its first bytes stand in for one, so a copy of an image is "the same card" as the image.
        card.mbr_signature = platform::mbr_signature_hex(&sector0);
        return;
    }
    let Some(parts) = platform::parse_mbr(&sector0) else {
        return;
    };
    card.mbr_signature = platform::mbr_signature_hex(&sector0);
    if let Some(part) = parts
        .iter()
        .find(|p| DATA_PARTITION_TYPES.contains(&p.mbr_type))
    {
        let mut boot = [0u8; 512];
        if reader.read_at(part.start_bytes, &mut boot).is_ok() {
            card.fat_serial = eb::fat_volume_serial(&boot);
        }
    }
}

/// The console the keys belong to: from the keys file given, else the rule every command uses (the environment, the card's own `switch/prod.keys`, the
/// app's keys folder, the home folder). Only a short code is returned, never a key; all-zero or missing key material gives no code.
fn console_of(keys: Option<&str>, sd_root: Option<&Path>) -> ConsoleId {
    let (path, source) = match keys.filter(|k| !k.trim().is_empty()) {
        Some(path) => (Some(PathBuf::from(path)), None),
        None => match keyfile::resolve_for_card(&keyfile::workspace_or_cwd(), sd_root) {
            Some(found) => (Some(found.path), Some(found.source.card_word().to_string())),
            None => (None, None),
        },
    };
    let fingerprint = path
        .and_then(|p| nand::Keys::load(&p).ok())
        .and_then(|k| keyfile::console_fingerprint(&k));
    ConsoleId {
        keys_source: fingerprint.as_ref().and(source),
        fingerprint,
    }
}

/// What a side is, for the guards and for a record (read-only: the first sectors of the card's disk, and the keys).
pub(super) fn target_facts(side: &RestoreSide, keys: Option<&str>) -> TargetFacts {
    let mut card = CardIdentity {
        label: side.label.clone(),
        size_bytes: side.card_bytes,
        ..Default::default()
    };
    if let Some(disk) = &side.disk {
        read_identity(disk, side.is_card, &mut card);
    }
    let bytes = side.kind.map(|_| side.window.1 - side.window.0);
    if side.kind == Some(EmummcKind::Partition) && side.is_card {
        card.partition_start = Some(side.window.0);
        card.partition_bytes = bytes;
    }
    TargetFacts {
        card,
        console: console_of(keys, side.sd_root.as_deref()),
        kind: side.kind,
        bytes,
    }
}

/// The system software version of the emuMMC at `base` of `path`, when the keys can be found and read it (best effort; never prints a key).
fn version_of(
    keys: Option<&str>,
    sd_root: Option<&Path>,
    path: &Path,
    base: u64,
) -> Option<String> {
    let spec = TargetSpec {
        image: String::new(),
        base_offset: None,
        keys: keys.map(str::to_string),
        sd_root: None,
    };
    let keys_path = find_keys(&spec, sd_root).ok()?;
    let keys = nand::Keys::load(&keys_path).ok()?;
    let file = nand::SplitImage::from_store(nandstore::open_single_or_set(path).ok()?);
    let report = nand::read_firmware(file, base, &keys, "emummc-backup").ok()?;
    report
        .version
        .map(|v| emmcfw::version_text((v.major, v.minor, v.micro)))
}

fn card_version(side: &RestoreSide, keys: Option<&str>) -> Option<String> {
    version_of(
        keys,
        side.sd_root.as_deref(),
        &side.device,
        side.window.0 + side.gpp_in_partition,
    )
}

// ---------------------------------------------------------------------------------------------
// The guard of a restore

/// Who a backup came from, as far as its record says.
#[derive(Debug, Clone, Serialize)]
pub struct GuardBackup {
    pub id: String,
    pub created: String,
    pub reason: String,
    pub card_label: Option<String>,
    pub console: Option<String>,
    pub firmware_version: Option<String>,
    pub verified_at: Option<String>,
}

/// The card a restore would write.
#[derive(Debug, Clone, Serialize)]
pub struct GuardTarget {
    pub label: Option<String>,
    pub console: Option<String>,
    pub keys_source: Option<String>,
}

/// What a restore says about who the backup came from and what a write needs because of it (the same words on every face).
#[derive(Debug, Clone, Serialize)]
pub struct RestoreGuard {
    /// `match`, `different_card`, `different_console` or `unknown`.
    pub identity: &'static str,
    /// `ok` in a plan: a layout that does not fit (`missing`, `size_differs`, `type_differs`) refuses before a plan exists.
    pub layout: &'static str,
    /// True for everything but `match`: a write needs `confirm_name` (the card's name, typed) and `acknowledge_replace`.
    pub strong_confirmation: bool,
    /// What must be typed.
    pub confirm_name: String,
    /// One plain sentence that names both consoles and both cards.
    pub sentence: String,
    /// Why the identity is what it is.
    pub reason: String,
    /// `present`, `absent` or `damaged`: the backup's record.
    pub record: &'static str,
    pub backup: Option<GuardBackup>,
    pub target: GuardTarget,
}

pub(super) fn restore_guard(
    record: &Record,
    target: &TargetFacts,
    side: &RestoreSide,
) -> RestoreGuard {
    let manifest = match record {
        Record::Present(m) => Some(m.as_ref()),
        _ => None,
    };
    let class = eb::classify_identity(manifest, target);
    let name = side.label.clone().unwrap_or_else(|| {
        side.device.file_name().map_or_else(
            || side.card_ref.clone(),
            |n| n.to_string_lossy().to_string(),
        )
    });
    RestoreGuard {
        identity: class.word(),
        layout: LayoutClass::Ok.word(),
        strong_confirmation: class.needs_strong_confirmation(),
        confirm_name: name.clone(),
        sentence: eb::identity_sentence(class, manifest, target, &name),
        reason: eb::identity_reason(class, manifest, target).to_string(),
        record: match record {
            Record::Present(_) => "present",
            Record::Absent => "absent",
            Record::Damaged(_) => "damaged",
        },
        backup: manifest.map(|m| GuardBackup {
            id: m.id.clone(),
            created: m.created.clone(),
            reason: m.reason.clone(),
            card_label: m.source.label.clone(),
            console: m.console.fingerprint.clone(),
            firmware_version: m.firmware_version.clone(),
            verified_at: m.verified_at.clone(),
        }),
        target: GuardTarget {
            label: side.label.clone(),
            console: target.console.fingerprint.clone(),
            keys_source: target.console.keys_source.clone(),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// The repository

/// The folder backups live in: the one asked for, else `~/switch-sd-backups`.
fn repository(folder: Option<&str>) -> ApiResult<PathBuf> {
    folder
        .filter(|f| !f.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| default_delta_dir().parent().map(Path::to_path_buf))
        .ok_or_else(|| {
            ApiError::invalid("there is no home folder to keep backups in: pass a folder")
        })
}

/// The nearest folder that exists (a backups folder that is not made yet is probed through its parent).
fn existing_ancestor(path: &Path) -> PathBuf {
    let mut here = path.to_path_buf();
    while !here.exists() {
        if !here.pop() {
            return PathBuf::from(".");
        }
    }
    here
}

/// A backup is written on this computer, never on a card: a folder on any Switch card's mount is refused.
fn check_repository(folder: &Path, side: Option<&RestoreSide>, main_label: &str) -> ApiResult<()> {
    guard::refuse_folder_on_main_card(folder).map_err(|e| {
        ApiError::refused(e.to_string())
            .hint("choose a folder on this computer for the backups")
            .safe("Nothing was read or written.")
    })?;
    let root = existing_ancestor(folder)
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    let mut mounts: Vec<PathBuf> = side.and_then(|s| s.sd_root.clone()).into_iter().collect();
    if let Ok(list) = cards::list_cards(main_label) {
        for card in list.iter().filter(|c| c.role != "other") {
            for partition in &card.partitions {
                mounts.extend(partition.mounted_at.iter().map(PathBuf::from));
            }
        }
    }
    for mount in mounts {
        let mount = mount.canonicalize().unwrap_or(mount);
        if root.starts_with(&mount) {
            return Err(ApiError::refused(format!(
                "The backups folder {} is on a memory card ({}). A backup is kept on this computer, never on a card.",
                folder.display(),
                mount.display()
            ))
            .hint("choose a folder on this computer for the backups")
            .safe("Nothing was read or written, and no card was changed."));
        }
    }
    Ok(())
}

fn refusal_error(refusal: emmcfw::Refusal) -> ApiError {
    if refusal.code == "cancelled" {
        ApiError::new(ErrorCode::Cancelled, refusal.what_happened)
            .hint(refusal.what_to_do)
            .safe(refusal.still_safe)
    } else {
        emmc_refusal(refusal)
    }
}

fn bytes_progress<'a>(
    progress: &'a dyn Progress,
    operation: &'static str,
    stage: &'static str,
    what: &'static str,
    step: u64,
) -> impl FnMut(u64, u64) + 'a {
    let mut last = 0u64;
    move |done, total| {
        if done == total || done.saturating_sub(last) >= step {
            last = done;
            progress.report(&ProgressEvent {
                operation: operation.into(),
                stage: stage.into(),
                message: format!("{what}: {} of {}", gib_text(done), gib_text(total)),
                done: Some(done),
                total: Some(total),
                ..Default::default()
            });
        }
    }
}

fn now_text() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

// ---------------------------------------------------------------------------------------------
// The list (`emummc_backups`)

/// What `emummc_backups` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmummcBackupsRequest {
    /// `card:LABEL`: say which backups are of that card's emuMMC (`guard`, `fits`) and whether the repository holds a checked backup of it (`for_card`).
    #[serde(default)]
    pub card: Option<String>,
    /// The folder to list instead of the backups folder under the home folder (`~/switch-sd-backups`).
    #[serde(default)]
    pub folder: Option<String>,
    /// prod.keys, only used to name the console of the card (found by itself when left out; never printed).
    #[serde(default)]
    pub keys: Option<String>,
}

/// One backup image found, with its record.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcBackupImage {
    /// The image's path (what `emummc_restore` takes as `image`; the app never asks a person to type one).
    pub path: String,
    pub file_name: String,
    pub bytes: u64,
    /// When the file was last written, RFC 3339 (UTC); null when the system does not say.
    pub modified: Option<String>,
    /// `file`: a `.sha256` file sits next to the image; `absent`: there is none.
    pub checksum: &'static str,
    /// The image has exactly the size this card's emuMMC needs; null when no card was named or it has no emuMMC.
    pub fits: Option<bool>,
    /// `present`, `absent` (no record yet) or `damaged` (a record file that cannot be read; the why is in `record_note`).
    pub record: &'static str,
    pub record_note: Option<String>,
    /// The record, when there is one.
    pub manifest: Option<BackupManifest>,
    /// `verified` (read back and matched), `not_checked`, `damaged` (a check found the image is not what was recorded) or `changed` (its size is not the recorded one).
    pub verified: &'static str,
    /// For the named card: `match`, `different_card`, `different_console` or `unknown`; null when no card was named.
    pub guard: Option<&'static str>,
    /// For the named card: `ok`, `missing`, `size_differs` or `type_differs`; null when no card was named.
    pub layout: Option<&'static str>,
}

/// Whether the repository holds a backup of the named card's emuMMC (the same card and the same console, the same kind and size).
#[derive(Debug, Clone, Serialize)]
pub struct ForCard {
    /// `none`, `unchecked` (there is one, never read back) or `verified`.
    pub state: &'static str,
    pub newest_id: Option<String>,
    pub newest_created: Option<String>,
    pub newest_verified_at: Option<String>,
}

/// The card the list was made for.
#[derive(Debug, Clone, Serialize)]
pub struct BackupsCard {
    pub label: Option<String>,
    /// `partition`, `files`, or null when the card has no emuMMC.
    pub kind: Option<&'static str>,
    pub emummc_bytes: Option<u64>,
    pub console: Option<String>,
    pub keys_source: Option<String>,
}

/// The result of `emummc_backups`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcBackupsView {
    /// The folder that was looked in.
    pub folder: String,
    pub images: Vec<EmummcBackupImage>,
    /// The size of the named card's emuMMC partition (null: no card named, none found, or kept as files).
    pub card_partition_bytes: Option<u64>,
    pub card: Option<BackupsCard>,
    pub for_card: Option<ForCard>,
    pub summary: String,
}

fn verified_word(manifest: &BackupManifest, actual_len: u64) -> &'static str {
    if manifest.image.bytes != actual_len {
        "changed"
    } else if manifest.check_failed_at.is_some() {
        "damaged"
    } else if manifest.verified_at.is_some() {
        "verified"
    } else {
        "not_checked"
    }
}

fn image_entry(path: &Path, target: Option<&TargetFacts>) -> Option<(String, EmummcBackupImage)> {
    let name = path.file_name()?.to_string_lossy().to_string();
    if !name.to_ascii_lowercase().ends_with(".img") {
        return None;
    }
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let modified = meta
        .modified()
        .ok()
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
    let record = eb::read_record(path);
    let (manifest, record_word, record_note) = match &record {
        Record::Present(m) => (Some(m.as_ref().clone()), "present", None),
        Record::Absent => (None, "absent", None),
        Record::Damaged(why) => (None, "damaged", Some(why.clone())),
    };
    let expected_len = |t: &TargetFacts| {
        t.bytes.map(|b| {
            b + if t.kind == Some(EmummcKind::Files) {
                eb::HEADER_BYTES
            } else {
                0
            }
        })
    };
    let sort_key = manifest
        .as_ref()
        .map(|m| m.created.clone())
        .or_else(|| modified.clone())
        .unwrap_or_default();
    Some((
        sort_key,
        EmummcBackupImage {
            path: path.display().to_string(),
            file_name: name,
            bytes: meta.len(),
            modified,
            checksum: if super::emmcrestore::sibling_checksum_path(path).is_file() {
                "file"
            } else {
                "absent"
            },
            fits: target.and_then(expected_len).map(|n| n == meta.len()),
            record: record_word,
            record_note,
            verified: manifest
                .as_ref()
                .map_or("not_checked", |m| verified_word(m, meta.len())),
            guard: target.map(|t| eb::classify_identity(manifest.as_ref(), t).word()),
            layout: target.map(|t| eb::classify_layout(manifest.as_ref(), t).word()),
            manifest,
        },
    ))
}

/// The images (`*.img`, directly in `folder`) newest first, each with its record, whether it was checked and, for a card, whether it is of that card.
fn list_repository(folder: &Path, target: Option<&TargetFacts>) -> Vec<EmummcBackupImage> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(String, EmummcBackupImage)> = entries
        .flatten()
        .filter_map(|entry| image_entry(&entry.path(), target))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.file_name.cmp(&b.1.file_name)));
    found.into_iter().map(|(_, image)| image).collect()
}

/// The newest backup of this very emuMMC (a verified one is preferred).
fn for_card_of(images: &[EmummcBackupImage]) -> ForCard {
    let mine = |i: &&EmummcBackupImage| {
        i.guard == Some("match")
            && i.layout == Some("ok")
            && i.manifest.is_some()
            && i.verified != "changed"
            && i.verified != "damaged"
    };
    let verified = images
        .iter()
        .filter(mine)
        .find(|i| i.verified == "verified");
    let newest = verified.or_else(|| images.iter().find(mine));
    match newest {
        None => ForCard {
            state: "none",
            newest_id: None,
            newest_created: None,
            newest_verified_at: None,
        },
        Some(image) => {
            let m = image.manifest.as_ref();
            ForCard {
                state: if image.verified == "verified" {
                    "verified"
                } else {
                    "unchecked"
                },
                newest_id: m.map(|m| m.id.clone()),
                newest_created: m.map(|m| m.created.clone()),
                newest_verified_at: m.and_then(|m| m.verified_at.clone()),
            }
        }
    }
}

/// The named card as the guards see it, or `None` when it cannot be found (the list is still made; it just cannot say which backups are the card's).
fn named_target(
    card: Option<&str>,
    main_label: &str,
    keys: Option<&str>,
) -> Option<(RestoreSide, TargetFacts)> {
    let card = card.filter(|c| !c.trim().is_empty())?;
    let side = emummc_side(card, main_label, None, false, true).ok()?;
    let facts = target_facts(&side, keys);
    Some((side, facts))
}

/// Lists the repository (read-only): every `*.img` in the backups folder, newest first, with its record, whether it was read back and matched, whether a
/// `.sha256` sits next to it and, when a card is named, whether it is a backup of that very emuMMC (`guard`, `layout`, `fits`) and whether the repository
/// holds a checked one (`for_card`). Nothing is read from the images.
pub fn emummc_backups(
    request: &EmummcBackupsRequest,
    main_label: &str,
) -> ApiResult<EmummcBackupsView> {
    let folder = repository(request.folder.as_deref())?;
    let named = named_target(request.card.as_deref(), main_label, request.keys.as_deref());
    let target = named.as_ref().map(|(_, t)| t);
    let images = list_repository(&folder, target);
    let partition_bytes = named.as_ref().and_then(|(side, t)| {
        (side.kind == Some(EmummcKind::Partition))
            .then_some(t.bytes)
            .flatten()
            .filter(|b| *b > 0)
    });
    let summary = match images.len() {
        0 => format!(
            "No backup images (.img) were found in {}.",
            folder.display()
        ),
        1 => format!("1 backup image was found in {}.", folder.display()),
        n => format!("{n} backup images were found in {}.", folder.display()),
    };
    Ok(EmummcBackupsView {
        folder: folder.display().to_string(),
        for_card: target.map(|_| for_card_of(&images)),
        card: named.as_ref().map(|(_, t)| BackupsCard {
            label: t.card.label.clone(),
            kind: t.kind.map(EmummcKind::word),
            emummc_bytes: t.bytes,
            console: t.console.fingerprint.clone(),
            keys_source: t.console.keys_source.clone(),
        }),
        card_partition_bytes: partition_bytes,
        images,
        summary,
    })
}

// ---------------------------------------------------------------------------------------------
// The plan of a backup (`emummc_backup_plan`)

/// What `emummc_backup_plan` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmummcBackupPlanRequest {
    /// `card:LABEL` of the card whose emuMMC is copied (any Switch card: it is only read), or the path of an emuMMC image file copy.
    pub card: String,
    /// The folder to keep the backup in instead of `~/switch-sd-backups` (never on a card).
    #[serde(default)]
    pub folder: Option<String>,
    /// prod.keys, only used to name the console and the system software (found by itself when left out; never printed).
    #[serde(default)]
    pub keys: Option<String>,
    /// Why: `manual` (default), `before firmware update` or `before restore`.
    #[serde(default)]
    pub reason: Option<String>,
}

/// The result of `emummc_backup_plan`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcBackupPlanView {
    pub card: String,
    /// `partition` or `files`.
    pub kind: &'static str,
    /// The emuMMC's own size, and the image's (an emuMMC kept as files is 16 MiB longer in the image).
    pub emummc_bytes: u64,
    pub image_bytes: u64,
    pub folder: String,
    pub free_bytes: Option<u64>,
    /// The space that must stay free after the copy.
    pub reserve_bytes: u64,
    pub enough_space: bool,
    /// How many more bytes would have to be free; null when it fits or the free space is not known.
    pub short_by_bytes: Option<u64>,
    /// A fair range in minutes for the copy and the read-back.
    pub minutes_low: u64,
    pub minutes_high: u64,
    pub card_identity: CardIdentity,
    pub console: ConsoleId,
    pub firmware_version: Option<String>,
    pub reason: String,
    /// Whether the repository already holds a backup of this very emuMMC.
    pub existing: ForCard,
    pub plan_hash: String,
    pub plan_line: String,
    pub summary: String,
    pub next: String,
}

fn plan_digest(t: &TargetFacts, folder: &Path, reason: &str) -> String {
    let c = &t.card;
    let mut hasher = Sha256::new();
    hasher.update(b"emummc-backup-plan-v1\n");
    hasher.update(
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}\n",
            c.label.as_deref().unwrap_or("-"),
            c.mbr_signature.as_deref().unwrap_or("-"),
            c.fat_serial.as_deref().unwrap_or("-"),
            c.size_bytes.unwrap_or(0),
            t.kind.map_or("-", EmummcKind::word),
            t.bytes.unwrap_or(0),
            c.partition_start.unwrap_or(0),
            t.console.fingerprint.as_deref().unwrap_or("-"),
            reason,
            folder.display()
        )
        .as_bytes(),
    );
    let digest = hasher.finalize();
    digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()[..16]
        .to_string()
}

fn reason_of(request: Option<&str>) -> ApiResult<String> {
    let reason = request
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or("manual");
    if eb::valid_reason(reason) {
        Ok(reason.to_string())
    } else {
        Err(ApiError::invalid(format!(
            "reason must be one of: {}",
            eb::REASONS.join(", ")
        )))
    }
}

struct BackupPlan {
    side: RestoreSide,
    target: TargetFacts,
    folder: PathBuf,
    image_bytes: u64,
    free_bytes: Option<u64>,
    version: Option<String>,
    reason: String,
    existing: ForCard,
    hash: String,
}

fn backup_plan(
    card: &str,
    folder: Option<&str>,
    keys: Option<&str>,
    reason: Option<&str>,
    main_label: &str,
    free: &dyn Fn(&Path) -> Option<u64>,
) -> ApiResult<BackupPlan> {
    if card.trim().is_empty() {
        return Err(ApiError::invalid(
            "card is empty: use card:LABEL or the path of an emuMMC image file copy",
        ));
    }
    let reason = reason_of(reason)?;
    let folder = repository(folder)?;
    let side = emummc_side(card, main_label, None, false, true)?;
    check_repository(&folder, Some(&side), main_label)?;
    let target = target_facts(&side, keys);
    let Some(kind) = target.kind else {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            format!(
                "{} has no emuMMC to back up, neither on its own partition nor as files.",
                side.card_ref
            ),
        )
        .hint("choose a card that has an emuMMC, or make one with Hekate on the console")
        .safe("Nothing was read or written, and no card was changed."));
    };
    if side.window.0 % ov::PAGE != 0 {
        return Err(ApiError::refused("The card's emuMMC partition does not start on a 4 KiB boundary, which the restore needs, so a backup of it is not made.")
            .hint("make the backup with Hekate on the console instead")
            .safe("Nothing was read or written."));
    }
    let emummc_bytes = side.window.1 - side.window.0;
    let image_bytes = emummc_bytes
        + if kind == EmummcKind::Files {
            eb::HEADER_BYTES
        } else {
            0
        };
    let version = card_version(&side, keys);
    let existing = for_card_of(&list_repository(&folder, Some(&target)));
    let hash = plan_digest(&target, &folder, &reason);
    Ok(BackupPlan {
        free_bytes: free(&existing_ancestor(&folder)),
        side,
        target,
        folder,
        image_bytes,
        version,
        reason,
        existing,
        hash,
    })
}

fn plan_view(plan: &BackupPlan) -> EmummcBackupPlanView {
    let space = eb::space_for(plan.free_bytes, plan.image_bytes);
    let (low, high) = eb::estimate_minutes(plan.image_bytes);
    let kind = plan.target.kind.map_or("partition", EmummcKind::word);
    let card = plan.side.card_ref.clone();
    let line = format!(
        "Back up the emuMMC of {card} ({}, kept {}) to {}: one image file of {}, copied read-only and checked afterwards. It may take about {low} to {high} minutes.",
        gib_text(plan.target.bytes.unwrap_or(0)),
        if kind == "files" {
            "as files"
        } else {
            "on its own partition"
        },
        plan.folder.display(),
        gib_text(plan.image_bytes)
    );
    let short = match space {
        eb::Space::Short(n) => Some(n),
        _ => None,
    };
    let next = match space {
        eb::Space::Enough => "Nothing was written. Run it again with confirm set to the plan_hash to make the backup.".to_string(),
        eb::Space::Short(n) => format!(
            "There is not enough free space on this computer: {} more would have to be free (the copy needs {} and {} must stay free). Free some space or choose another folder.",
            gib_text(n),
            gib_text(plan.image_bytes),
            gib_text(eb::RESERVE_BYTES)
        ),
        eb::Space::Unknown => "The free space of the backups folder could not be read, so no backup is started.".to_string(),
    };
    EmummcBackupPlanView {
        card,
        kind,
        emummc_bytes: plan.target.bytes.unwrap_or(0),
        image_bytes: plan.image_bytes,
        folder: plan.folder.display().to_string(),
        free_bytes: plan.free_bytes,
        reserve_bytes: eb::RESERVE_BYTES,
        enough_space: space == eb::Space::Enough,
        short_by_bytes: short,
        minutes_low: low,
        minutes_high: high,
        card_identity: plan.target.card.clone(),
        console: plan.target.console.clone(),
        firmware_version: plan.version.clone(),
        reason: plan.reason.clone(),
        existing: plan.existing.clone(),
        plan_hash: plan.hash.clone(),
        plan_line: line.clone(),
        summary: line,
        next,
    }
}

fn system_free(path: &Path) -> Option<u64> {
    use super::super::preflight::{SystemProbe, VolumeProbe};
    SystemProbe.probe(path).free_bytes
}

/// Read-only: which emuMMC would be backed up, how it is kept, the size of the image, where it would go, whether it fits with 15 GiB left free, and
/// how long it may take. Nothing is written and no card is touched beyond reading its first sectors.
pub fn emummc_backup_plan(
    request: &EmummcBackupPlanRequest,
    main_label: &str,
) -> ApiResult<EmummcBackupPlanView> {
    emummc_backup_plan_with(request, main_label, &system_free)
}

pub fn emummc_backup_plan_with(
    request: &EmummcBackupPlanRequest,
    main_label: &str,
    free: &dyn Fn(&Path) -> Option<u64>,
) -> ApiResult<EmummcBackupPlanView> {
    let plan = backup_plan(
        &request.card,
        request.folder.as_deref(),
        request.keys.as_deref(),
        request.reason.as_deref(),
        main_label,
        free,
    )?;
    Ok(plan_view(&plan))
}

// ---------------------------------------------------------------------------------------------
// The backup (`emummc_backup`)

/// What `emummc_backup` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmummcBackupRequest {
    pub card: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub keys: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    /// The `plan_hash` of the plan that was shown.
    #[serde(default)]
    pub confirm: String,
}

/// The result of `emummc_backup`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcBackupView {
    pub card: String,
    /// `backed_up`: the image was made and read back.
    pub outcome: &'static str,
    pub image: String,
    pub checksum_file: String,
    pub manifest_file: String,
    pub manifest: BackupManifest,
    /// The image was read back from the repository and matched what was copied.
    pub verified: bool,
    pub copy_seconds: u64,
    pub verify_seconds: u64,
    pub summary: String,
    pub next: String,
}

fn remove_backup_files(image: &Path) {
    let _ = std::fs::remove_file(eb::part_path(image));
    let _ = std::fs::remove_file(image);
    let _ = std::fs::remove_file(super::emmcrestore::sibling_checksum_path(image));
    let _ = std::fs::remove_file(eb::manifest_path(image));
}

/// Makes a backup of the emuMMC (never writes a card): the plan is made again and must have the `confirm` hash; the emuMMC is read, copied to
/// `<name>.img.part` and hashed in the same pass, renamed, its checksum and record written, and the finished image read back and compared with the
/// hash. A stop (or any failure) deletes what was made.
pub fn emummc_backup(
    request: &EmummcBackupRequest,
    main_label: &str,
    progress: &dyn Progress,
) -> ApiResult<EmummcBackupView> {
    emummc_backup_with(request, main_label, progress, &system_free)
}

pub fn emummc_backup_with(
    request: &EmummcBackupRequest,
    main_label: &str,
    progress: &dyn Progress,
    free: &dyn Fn(&Path) -> Option<u64>,
) -> ApiResult<EmummcBackupView> {
    let _guard = OperationGuard::acquire("emummc_backup")?;
    care_progress(
        progress,
        "emummc_backup",
        "plan",
        "Looking at the emuMMC and the backups folder (read-only)",
    );
    let plan = backup_plan(
        &request.card,
        request.folder.as_deref(),
        request.keys.as_deref(),
        request.reason.as_deref(),
        main_label,
        free,
    )?;
    let view = plan_view(&plan);
    if request.confirm.trim() != plan.hash {
        return Err(
            ApiError::new(ErrorCode::ConfirmationRequired, view.plan_line.clone())
                .hint(format!(
                    "run it again with confirm \"{}\" (the plan_hash) to make the backup",
                    plan.hash
                ))
                .safe("Nothing was written."),
        );
    }
    match eb::space_for(plan.free_bytes, plan.image_bytes) {
        eb::Space::Enough => {}
        eb::Space::Short(n) => {
            return Err(ApiError::new(
                ErrorCode::Io,
                format!(
                    "There is not enough free space on this computer for the backup: it needs {} and {} must stay free, so {} more would have to be free in {}.",
                    gib_text(plan.image_bytes),
                    gib_text(eb::RESERVE_BYTES),
                    gib_text(n),
                    plan.folder.display()
                ),
            )
            .hint("free some space on this computer or choose another folder, then run it again")
            .safe("Nothing was written, and no card was changed."));
        }
        eb::Space::Unknown => {
            return Err(ApiError::new(
                ErrorCode::Io,
                format!("The free space of {} could not be read, so no backup is started: it could fill the disk.", plan.folder.display()),
            )
            .hint("check that the folder is on a disk this computer can read, then run it again")
            .safe("Nothing was written, and no card was changed."));
        }
    }
    std::fs::create_dir_all(&plan.folder).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!(
                "The backups folder {} could not be made ({e}).",
                plan.folder.display()
            ),
        )
        .hint("choose a folder this computer can write to, then run it again")
        .safe("Nothing was written to any card.")
    })?;
    let created = chrono::Utc::now();
    let id_stem = eb::backup_id(plan.side.label.as_deref(), created);
    let image = eb::free_image_path(&plan.folder, &id_stem);
    let id = image
        .file_stem()
        .map_or(id_stem, |s| s.to_string_lossy().to_string());
    let part = eb::part_path(&image);
    let header = if plan.target.kind == Some(EmummcKind::Files) {
        eb::HEADER_BYTES
    } else {
        0
    };
    let device = plan.side.device.clone();
    let open_card: Box<
        dyn Fn() -> std::io::Result<Box<dyn super::super::deltaapply::DeviceReader>> + Sync,
    > = Box::new(move || nandstore::open_device_reader(&device));
    care_progress(
        progress,
        "emummc_backup",
        "backup_copy",
        "Copying the emuMMC to a backup file (the card is only read)",
    );
    let started = std::time::Instant::now();
    let copied = eb::copy_hash(
        &open_card,
        plan.side.window.0,
        plan.side.window.1 - plan.side.window.0,
        header,
        &part,
        &mut bytes_progress(
            progress,
            "emummc_backup",
            "backup_copy",
            "Copying the emuMMC",
            256 << 20,
        ),
        &|| progress.is_cancelled(),
    )
    .map_err(refusal_error)?;
    let copy_seconds = started.elapsed().as_secs();
    std::fs::rename(&part, &image).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        ApiError::new(
            ErrorCode::Io,
            format!("The finished copy could not be renamed ({e})."),
        )
        .safe("Nothing was written to any card; the unfinished copy was deleted.")
    })?;
    let file_name = image
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut manifest = BackupManifest {
        format: eb::FORMAT,
        id,
        created: created.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        reason: plan.reason.clone(),
        source: plan.target.card.clone(),
        console: plan.target.console.clone(),
        emummc: eb::EmummcInfo {
            kind: plan.target.kind,
            bytes: plan.target.bytes,
        },
        firmware_version: plan.version.clone(),
        image: ImageInfo {
            file: file_name,
            bytes: copied.bytes,
            sha256: copied.sha256.clone(),
        },
        verified_at: None,
        check_failed_at: None,
    };
    let saved = eb::write_checksum_file(&image, &copied.sha256)
        .and_then(|()| eb::write_record(&image, &manifest));
    if let Err(e) = saved {
        remove_backup_files(&image);
        return Err(ApiError::new(
            ErrorCode::Io,
            format!("The backup's checksum and record could not be written ({e})."),
        )
        .hint("check the free space and that the backups folder can be written, then try again")
        .safe("Nothing was written to any card; the unfinished backup was deleted."));
    }
    care_progress(
        progress,
        "emummc_backup",
        "backup_verify",
        "Reading the backup back and checking it",
    );
    let verify_started = std::time::Instant::now();
    let checked = eb::hash_file(
        &image,
        Some(copied.bytes),
        &mut bytes_progress(
            progress,
            "emummc_backup",
            "backup_verify",
            "Checking the backup",
            256 << 20,
        ),
        &|| progress.is_cancelled(),
    );
    let verify_seconds = verify_started.elapsed().as_secs();
    match checked {
        Ok((hash, _)) if hash == copied.sha256 => {}
        Ok(_) => {
            remove_backup_files(&image);
            return Err(ApiError::new(ErrorCode::Io, "The backup was copied, but reading it back from this computer's disk does not give the same bytes, so it was deleted: a backup that cannot be trusted is worse than none.")
                .hint("try again; if it keeps happening, check this computer's disk and the free space")
                .safe("Nothing was written to any card, and the emuMMC on the card is exactly as it was."));
        }
        Err(refusal) => {
            remove_backup_files(&image);
            return Err(refusal_error(refusal));
        }
    }
    manifest.verified_at = Some(now_text());
    eb::write_record(&image, &manifest).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!("The backup is made and checked, but its record could not be updated ({e})."),
        )
        .hint("run emummc_backup_verify on it to record the check")
        .safe("The backup image is intact.")
    })?;
    let summary = format!(
        "The emuMMC of {} is backed up to {} ({}), read back and checked: it matches what was copied.",
        plan.side.card_ref,
        image.display(),
        gib_text(copied.bytes)
    );
    Ok(EmummcBackupView {
        card: plan.side.card_ref.clone(),
        outcome: "backed_up",
        image: image.display().to_string(),
        checksum_file: super::emmcrestore::sibling_checksum_path(&image).display().to_string(),
        manifest_file: eb::manifest_path(&image).display().to_string(),
        manifest,
        verified: true,
        copy_seconds,
        verify_seconds,
        summary,
        next: "Keep the card as it is, or put it back in the console. To put this backup back later, use the Backups screen or emummc_restore.".to_string(),
    })
}

// ---------------------------------------------------------------------------------------------
// Verify (`emummc_backup_verify`) and add a record (`emummc_backup_record`)

/// What `emummc_backup_verify` and `emummc_backup_record` are asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmummcBackupImageRequest {
    /// The backup image in the repository.
    pub image: String,
    /// prod.keys, only used to read the system software of a backup that has no record (found by itself when left out; never printed).
    #[serde(default)]
    pub keys: Option<String>,
}

/// The result of `emummc_backup_verify`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcBackupVerifyView {
    pub image: String,
    /// `match` (the bytes are what was recorded), `mismatch` (they are not: do not restore from this image) or `unrecorded` (no record and no checksum file: the hash is shown but nothing proves it).
    pub outcome: &'static str,
    pub bytes: u64,
    pub sha256: String,
    /// What the record (else the `.sha256` file) says it should be.
    pub recorded_sha256: Option<String>,
    pub checksum: emmcrestore::ImageChecksum,
    pub verified_at: Option<String>,
    pub manifest: Option<BackupManifest>,
    pub seconds: u64,
    pub summary: String,
    pub next: String,
}

fn check_image(path: &str) -> ApiResult<PathBuf> {
    if path.trim().is_empty() {
        return Err(ApiError::invalid(
            "image is empty: give the path of the backup image",
        ));
    }
    let image = PathBuf::from(path);
    let meta = std::fs::metadata(&image).map_err(|_| {
        ApiError::new(
            ErrorCode::NotFound,
            format!("{} does not exist", image.display()),
        )
        .hint("give the path of a backup image (the Backups screen lists them)")
        .safe("Nothing was read or changed.")
    })?;
    if !meta.is_file() {
        return Err(
            ApiError::refused(format!("{} is not a file.", image.display()))
                .hint("give the path of the backup image file")
                .safe("Nothing was read or changed."),
        );
    }
    Ok(image)
}

/// Reads a backup image again and compares it with its record (else its `.sha256` file); a match is written into the record (`verified_at`), a
/// mismatch too (`check_failed_at`), so the repository never shows a damaged image as good. Writes only the record next to the image.
pub fn emummc_backup_verify(
    request: &EmummcBackupImageRequest,
    progress: &dyn Progress,
) -> ApiResult<EmummcBackupVerifyView> {
    let image = check_image(&request.image)?;
    let _guard = OperationGuard::acquire("emummc_backup_verify")?;
    care_progress(
        progress,
        "emummc_backup_verify",
        "backup_verify",
        "Reading the backup and checking it",
    );
    let record = eb::read_record(&image);
    let mut manifest = match record {
        Record::Present(m) => Some(*m),
        _ => None,
    };
    let started = std::time::Instant::now();
    let (sha, len) = eb::hash_file(
        &image,
        manifest.as_ref().map(|m| m.image.bytes),
        &mut bytes_progress(
            progress,
            "emummc_backup_verify",
            "backup_verify",
            "Checking the backup",
            256 << 20,
        ),
        &|| progress.is_cancelled(),
    )
    .or_else(|refusal| {
        // A wrong length is a failed check of a recorded image, not an error: say so and remember it.
        if refusal.code == "image_size_changed" && manifest.is_some() {
            Ok((String::new(), 0))
        } else {
            Err(refusal_error(refusal))
        }
    })?;
    let seconds = started.elapsed().as_secs();
    let sum_path = emmcrestore::sibling_checksum_path(&image);
    let sum_text = std::fs::read_to_string(&sum_path).ok();
    let checksum =
        emmcrestore::judge_checksum(sum_text.as_deref().map(|t| (sum_path.as_path(), t)), &sha);
    let recorded = manifest
        .as_ref()
        .map(|m| m.image.sha256.clone())
        .or_else(|| checksum.recorded.clone());
    let outcome = match &recorded {
        None => "unrecorded",
        Some(r) if !sha.is_empty() && *r == sha => "match",
        Some(_) => "mismatch",
    };
    let mut verified_at = manifest.as_ref().and_then(|m| m.verified_at.clone());
    if let Some(m) = manifest.as_mut() {
        match outcome {
            "match" => {
                m.verified_at = Some(now_text());
                m.check_failed_at = None;
            }
            "mismatch" => {
                m.verified_at = None;
                m.check_failed_at = Some(now_text());
            }
            _ => {}
        }
        verified_at = m.verified_at.clone();
        eb::write_record(&image, m).map_err(|e| {
            ApiError::new(
                ErrorCode::Io,
                format!(
                    "The check was made, but its result could not be written into the record ({e})."
                ),
            )
            .safe("The backup image was not changed.")
        })?;
    }
    let summary = match outcome {
        "match" => format!(
            "{} was read back and matches what was recorded: it is intact.",
            image.display()
        ),
        "mismatch" => format!(
            "{} does NOT match what was recorded, so it is damaged or is not the file that was backed up. Do not restore from it.",
            image.display()
        ),
        _ => format!(
            "{} has no record and no checksum file, so there is nothing to compare it with (its SHA-256 is {sha}).",
            image.display()
        ),
    };
    Ok(EmummcBackupVerifyView {
        image: image.display().to_string(),
        outcome,
        bytes: if len == 0 {
            std::fs::metadata(&image).map(|m| m.len()).unwrap_or(0)
        } else {
            len
        },
        sha256: sha,
        recorded_sha256: recorded,
        checksum,
        verified_at,
        manifest,
        seconds,
        summary,
        next: match outcome {
            "match" => "Nothing was changed except the record's check date.".to_string(),
            "mismatch" => {
                "Make a new backup, and keep this file only if you want to look at it.".to_string()
            }
            _ => "Add a record to this backup so its checksum is kept.".to_string(),
        },
    })
}

/// The result of `emummc_backup_record`.
#[derive(Debug, Clone, Serialize)]
pub struct EmummcBackupRecordView {
    pub image: String,
    pub outcome: &'static str,
    pub manifest: BackupManifest,
    /// A `.sha256` file sat next to the image and the image matched it (so the record counts as checked).
    pub matched_checksum_file: bool,
    pub seconds: u64,
    pub summary: String,
    pub next: String,
}

/// Makes the record of an image that has none: hashes the whole image (a `.sha256` file next to it is checked and a mismatch refuses), reads the
/// system software when the keys can, and writes `<image>.manifest.json` and, when it was missing, `<image>.sha256`. The record claims no card and no
/// console: a backup without one is `unknown` to every restore guard. Writes only files next to the image.
pub fn emummc_backup_record(
    request: &EmummcBackupImageRequest,
    progress: &dyn Progress,
) -> ApiResult<EmummcBackupRecordView> {
    let image = check_image(&request.image)?;
    let _guard = OperationGuard::acquire("emummc_backup_record")?;
    match eb::read_record(&image) {
        Record::Present(_) => {
            return Err(
                ApiError::refused(format!("{} already has a record.", image.display()))
                    .hint("use emummc_backup_verify to check it again")
                    .safe("Nothing was changed."),
            );
        }
        Record::Damaged(_) | Record::Absent => {}
    }
    care_progress(
        progress,
        "emummc_backup_record",
        "backup_record",
        "Reading the backup to record its checksum",
    );
    let started = std::time::Instant::now();
    let (sha, len) = eb::hash_file(
        &image,
        None,
        &mut bytes_progress(
            progress,
            "emummc_backup_record",
            "backup_record",
            "Reading the backup",
            256 << 20,
        ),
        &|| progress.is_cancelled(),
    )
    .map_err(refusal_error)?;
    let seconds = started.elapsed().as_secs();
    let sum_path = emmcrestore::sibling_checksum_path(&image);
    let sum_text = std::fs::read_to_string(&sum_path).ok();
    let checksum =
        emmcrestore::judge_checksum(sum_text.as_deref().map(|t| (sum_path.as_path(), t)), &sha);
    if let Some(refusal) = emmcrestore::checksum_refusal(&checksum) {
        return Err(emmc_refusal(refusal));
    }
    let matched = checksum.status == emmcrestore::ChecksumStatus::Match;
    if checksum.status == emmcrestore::ChecksumStatus::Absent {
        eb::write_checksum_file(&image, &sha).map_err(|e| {
            ApiError::new(
                ErrorCode::Io,
                format!("The checksum file could not be written ({e})."),
            )
            .safe("The backup image was not changed.")
        })?;
    }
    let modified = std::fs::metadata(&image)
        .and_then(|m| m.modified())
        .ok()
        .map(|t| {
            chrono::DateTime::<chrono::Utc>::from(t)
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
        .unwrap_or_else(now_text);
    let file_name = image
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let manifest = BackupManifest {
        format: eb::FORMAT,
        id: image
            .file_stem()
            .map_or_else(|| file_name.clone(), |s| s.to_string_lossy().to_string()),
        created: modified,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        reason: "manual".to_string(),
        source: CardIdentity::default(),
        console: ConsoleId::default(),
        emummc: eb::EmummcInfo::default(),
        firmware_version: version_of(
            request.keys.as_deref(),
            None,
            &image,
            IMAGE_FILE_BASE_OFFSET,
        ),
        image: ImageInfo {
            file: file_name,
            bytes: len,
            sha256: sha,
        },
        verified_at: matched.then(now_text),
        check_failed_at: None,
    };
    eb::write_record(&image, &manifest).map_err(|e| {
        ApiError::new(
            ErrorCode::Io,
            format!("The record could not be written ({e})."),
        )
        .hint("check that the backups folder can be written, then try again")
        .safe("The backup image was not changed.")
    })?;
    Ok(EmummcBackupRecordView {
        image: image.display().to_string(),
        outcome: "recorded",
        matched_checksum_file: matched,
        seconds,
        summary: format!(
            "A record was added for {}: its checksum is kept{}. It says nothing about which card or console the backup came from, so a restore of it always asks for the stronger confirmation.",
            image.display(),
            if manifest.firmware_version.is_some() {
                " and its system software was read"
            } else {
                ""
            }
        ),
        manifest,
        next: "Verify it from time to time to be sure the file is still intact.".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::emmcbackup::{EmummcKind, Record};

    const PAGE: usize = 4096;
    /// One test at a time: the operations share the one global busy lock.
    static LOCK: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-backups-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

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

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// A keys file that belongs to one "console" (`byte` picks which): only a device key, so only a fingerprint can come of it.
    fn keys(dir: &Path, name: &str, byte: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, format!("device_key = {}\n", byte.repeat(16))).unwrap();
        path.display().to_string()
    }

    const PLENTY: u64 = 500 << 30;

    fn plenty(_: &Path) -> Option<u64> {
        Some(PLENTY)
    }

    fn backup_of(
        card: &Path,
        repo: &Path,
        keys: &str,
        free: &dyn Fn(&Path) -> Option<u64>,
    ) -> ApiResult<EmummcBackupView> {
        let plan = emummc_backup_plan_with(
            &EmummcBackupPlanRequest {
                card: card.display().to_string(),
                folder: Some(repo.display().to_string()),
                keys: Some(keys.to_string()),
                reason: None,
            },
            MAIN_CARD_LABEL,
            free,
        )?;
        emummc_backup_with(
            &EmummcBackupRequest {
                card: card.display().to_string(),
                folder: Some(repo.display().to_string()),
                keys: Some(keys.to_string()),
                reason: None,
                confirm: plan.plan_hash,
            },
            MAIN_CARD_LABEL,
            &NoProgress,
            free,
        )
    }

    fn listed(card: &Path, repo: &Path, keys: &str) -> EmummcBackupsView {
        emummc_backups(
            &EmummcBackupsRequest {
                card: Some(card.display().to_string()),
                folder: Some(repo.display().to_string()),
                keys: Some(keys.to_string()),
            },
            MAIN_CARD_LABEL,
        )
        .unwrap()
    }

    #[test]
    fn a_backup_is_planned_made_read_back_recorded_listed_and_tied_to_the_card_and_the_console() {
        let _lock = serial();
        let dir = temp("make");
        let repo = dir.join("repo");
        let data = noise(1, 64 * PAGE);
        let card = dir.join("card.img");
        std::fs::write(&card, &data).unwrap();
        let (k1, k2) = (keys(&dir, "one.keys", "ab"), keys(&dir, "two.keys", "cd"));
        let request = EmummcBackupPlanRequest {
            card: card.display().to_string(),
            folder: Some(repo.display().to_string()),
            keys: Some(k1.clone()),
            reason: None,
        };
        // The plan: what, how big, where, whether it fits with the reserve, how long; nothing is written (not even the folder).
        let plan = emummc_backup_plan_with(&request, MAIN_CARD_LABEL, &plenty).unwrap();
        assert_eq!(
            (plan.kind, plan.emummc_bytes, plan.image_bytes),
            ("partition", data.len() as u64, data.len() as u64)
        );
        assert!(
            plan.enough_space
                && plan.short_by_bytes.is_none()
                && plan.minutes_low >= 1
                && plan.minutes_high >= plan.minutes_low
        );
        assert_eq!(plan.reserve_bytes, 15 << 30);
        assert_eq!(plan.plan_hash.len(), 16);
        assert_eq!(plan.reason, "manual");
        assert!(plan.console.fingerprint.is_some() && plan.card_identity.mbr_signature.is_some());
        assert_eq!(plan.existing.state, "none");
        assert!(!repo.exists(), "a plan writes nothing");
        assert_eq!(
            plan.plan_hash,
            emummc_backup_plan_with(&request, MAIN_CARD_LABEL, &plenty)
                .unwrap()
                .plan_hash
        );
        // The reserve rule: the image plus 15 GiB must fit.
        let tight = emummc_backup_plan_with(&request, MAIN_CARD_LABEL, &|_| Some((15 << 30) + 100))
            .unwrap();
        assert!(!tight.enough_space && tight.short_by_bytes == Some(data.len() as u64 - 100));
        let unknown = emummc_backup_plan_with(&request, MAIN_CARD_LABEL, &|_| None).unwrap();
        assert!(!unknown.enough_space && unknown.short_by_bytes.is_none());
        // No confirmation, or the wrong one, makes nothing.
        let ask = |confirm: &str| {
            emummc_backup_with(
                &EmummcBackupRequest {
                    card: request.card.clone(),
                    folder: request.folder.clone(),
                    keys: request.keys.clone(),
                    reason: None,
                    confirm: confirm.to_string(),
                },
                MAIN_CARD_LABEL,
                &NoProgress,
                &plenty,
            )
        };
        for confirm in ["", "0000000000000000"] {
            let error = ask(confirm).unwrap_err();
            assert_eq!(error.code, ErrorCode::ConfirmationRequired);
            assert!(
                error
                    .hint
                    .as_deref()
                    .unwrap_or("")
                    .contains(&plan.plan_hash)
            );
        }
        assert!(!repo.exists());
        // The backup: the image is the card's bytes, its checksum and record sit next to it, and nothing unfinished is left.
        let made = ask(&plan.plan_hash).unwrap();
        assert_eq!((made.outcome, made.verified), ("backed_up", true));
        let image = PathBuf::from(&made.image);
        assert_eq!(std::fs::read(&image).unwrap(), data, "a byte-exact copy");
        assert!(!eb::part_path(&image).exists());
        let sum = std::fs::read_to_string(&made.checksum_file).unwrap();
        assert_eq!(emmcrestore::parse_checksum_file(&sum), Some(sha(&data)));
        let Record::Present(m) = eb::read_record(&image) else {
            panic!("no record")
        };
        assert_eq!(
            (
                m.format,
                m.reason.as_str(),
                m.image.sha256.as_str(),
                m.image.bytes
            ),
            (1, "manual", sha(&data).as_str(), data.len() as u64)
        );
        assert!(m.verified_at.is_some() && m.check_failed_at.is_none());
        assert_eq!(
            (m.emummc.kind, m.emummc.bytes),
            (Some(EmummcKind::Partition), Some(data.len() as u64))
        );
        assert_eq!(m.console.fingerprint, plan.console.fingerprint);
        assert_eq!(m.source.mbr_signature, plan.card_identity.mbr_signature);
        assert!(
            !std::fs::read_to_string(eb::manifest_path(&image))
                .unwrap()
                .contains(&"ab".repeat(16)),
            "a key is never written"
        );
        // The list: the backup is of THIS emuMMC (same card, same console), checked, and the repository says so.
        let view = listed(&card, &repo, &k1);
        assert_eq!(view.images.len(), 1);
        let row = &view.images[0];
        assert_eq!(
            (row.record, row.verified, row.guard, row.layout, row.fits),
            ("present", "verified", Some("match"), Some("ok"), Some(true))
        );
        let found = view.for_card.as_ref().unwrap();
        assert_eq!(found.state, "verified");
        assert_eq!(found.newest_id.as_deref(), Some(m.id.as_str()));
        // Another console's keys: the same image is another console's backup, and the repository holds none for this emuMMC.
        let other = listed(&card, &repo, &k2);
        assert_eq!(other.images[0].guard, Some("different_console"));
        assert_eq!(other.for_card.as_ref().unwrap().state, "none");
        // A second backup in the same second gets its own name and never overwrites the first.
        let again = backup_of(&card, &repo, &k1, &plenty).unwrap();
        assert_ne!(again.image, made.image);
        assert_eq!(listed(&card, &repo, &k1).images.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stop_deletes_what_was_made_and_a_full_disk_starts_nothing_and_a_card_is_never_the_folder()
    {
        let _lock = serial();
        let dir = temp("stop");
        let repo = dir.join("repo");
        let card = dir.join("card.img");
        std::fs::write(&card, noise(2, 32 * PAGE)).unwrap();
        let k = keys(&dir, "k.keys", "11");
        // Not enough room: three plain parts, and nothing is created.
        let short = backup_of(&card, &repo, &k, &|_| Some(1 << 30)).unwrap_err();
        assert_eq!(short.code, ErrorCode::Io);
        assert!(
            short.message.contains("not enough free space")
                && short.hint.is_some()
                && short.still_safe.is_some()
        );
        assert!(!repo.exists());
        let unknown = backup_of(&card, &repo, &k, &|_| None).unwrap_err();
        assert!(unknown.message.contains("could not be read"));
        // A stop: everything made is deleted (no image, no part, no checksum, no record).
        struct Stopped;
        impl Progress for Stopped {
            fn report(&self, _: &ProgressEvent) {}
            fn is_cancelled(&self) -> bool {
                true
            }
        }
        let plan = emummc_backup_plan_with(
            &EmummcBackupPlanRequest {
                card: card.display().to_string(),
                folder: Some(repo.display().to_string()),
                keys: Some(k.clone()),
                reason: None,
            },
            MAIN_CARD_LABEL,
            &plenty,
        )
        .unwrap();
        let error = emummc_backup_with(
            &EmummcBackupRequest {
                card: card.display().to_string(),
                folder: Some(repo.display().to_string()),
                keys: Some(k.clone()),
                reason: None,
                confirm: plan.plan_hash,
            },
            MAIN_CARD_LABEL,
            &Stopped,
            &plenty,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled);
        assert!(
            error
                .still_safe
                .as_deref()
                .unwrap_or("")
                .contains("Nothing was written to any card")
        );
        assert_eq!(
            std::fs::read_dir(&repo).unwrap().count(),
            0,
            "a stopped backup leaves nothing behind"
        );
        // A reason must be one of the three.
        let bad = emummc_backup_plan_with(
            &EmummcBackupPlanRequest {
                card: card.display().to_string(),
                folder: Some(repo.display().to_string()),
                keys: None,
                reason: Some("because".into()),
            },
            MAIN_CARD_LABEL,
            &plenty,
        )
        .unwrap_err();
        assert_eq!(bad.code, ErrorCode::InvalidArgument);
        // A folder under the card's own folder is refused: a backup is never written on the card it reads.
        let side = emummc_side(
            &card.display().to_string(),
            MAIN_CARD_LABEL,
            None,
            false,
            true,
        )
        .unwrap();
        let mut on_card = side;
        on_card.sd_root = Some(dir.clone());
        let refused =
            check_repository(&dir.join("inside"), Some(&on_card), MAIN_CARD_LABEL).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Refused);
        assert!(refused.message.contains("on a memory card") && refused.still_safe.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn verify_checks_a_copy_against_its_record_and_a_damaged_one_never_shows_as_good() {
        let _lock = serial();
        let dir = temp("verify");
        let repo = dir.join("repo");
        let data = noise(3, 48 * PAGE);
        let card = dir.join("card.img");
        std::fs::write(&card, &data).unwrap();
        let k = keys(&dir, "k.keys", "22");
        let made = backup_of(&card, &repo, &k, &plenty).unwrap();
        let image = PathBuf::from(&made.image);
        let request = EmummcBackupImageRequest {
            image: made.image.clone(),
            keys: None,
        };
        let good = emummc_backup_verify(&request, &NoProgress).unwrap();
        assert_eq!(good.outcome, "match");
        assert!(good.verified_at.is_some());
        // One flipped byte: the check says so, the record remembers it, and the list shows it as damaged and not as a backup of this emuMMC.
        let mut bad = data.clone();
        bad[10 * PAGE] ^= 1;
        std::fs::write(&image, &bad).unwrap();
        let broken = emummc_backup_verify(&request, &NoProgress).unwrap();
        assert_eq!(broken.outcome, "mismatch");
        assert!(broken.verified_at.is_none());
        let Record::Present(m) = eb::read_record(&image) else {
            panic!()
        };
        assert!(m.check_failed_at.is_some() && m.verified_at.is_none());
        let view = listed(&card, &repo, &k);
        assert_eq!(view.images[0].verified, "damaged");
        assert_eq!(view.for_card.as_ref().unwrap().state, "none");
        // A copy of another length is a failed check too (it is not the file that was backed up).
        std::fs::write(&image, &bad[..40 * PAGE]).unwrap();
        assert_eq!(
            emummc_backup_verify(&request, &NoProgress).unwrap().outcome,
            "mismatch"
        );
        assert_eq!(listed(&card, &repo, &k).images[0].verified, "changed");
        // Put the bytes back: it matches again and the check mark returns.
        std::fs::write(&image, &data).unwrap();
        assert_eq!(
            emummc_backup_verify(&request, &NoProgress).unwrap().outcome,
            "match"
        );
        assert_eq!(
            listed(&card, &repo, &k).for_card.as_ref().unwrap().state,
            "verified"
        );
        let missing = emummc_backup_verify(
            &EmummcBackupImageRequest {
                image: dir.join("none.img").display().to_string(),
                keys: None,
            },
            &NoProgress,
        )
        .unwrap_err();
        assert_eq!(missing.code, ErrorCode::NotFound);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_image_with_no_record_gets_one_that_claims_no_card_and_no_console() {
        let _lock = serial();
        let dir = temp("record");
        let data = noise(4, 40 * PAGE);
        let image = dir.join("emummc-sdc2-BEFORE-firmware.img");
        std::fs::write(&image, &data).unwrap();
        let request = EmummcBackupImageRequest {
            image: image.display().to_string(),
            keys: None,
        };
        // Listed as "no record yet", with nothing claimed about where it came from.
        let view = emummc_backups(
            &EmummcBackupsRequest {
                card: None,
                folder: Some(dir.display().to_string()),
                keys: None,
            },
            MAIN_CARD_LABEL,
        )
        .unwrap();
        assert_eq!(
            (
                view.images[0].record,
                view.images[0].verified,
                view.images[0].guard
            ),
            ("absent", "not_checked", None)
        );
        // A checksum file that does not match refuses (the image is not what was backed up).
        std::fs::write(
            emmcrestore::sibling_checksum_path(&image),
            format!("{}  x.img\n", "0".repeat(64)),
        )
        .unwrap();
        let refused = emummc_backup_record(&request, &NoProgress).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Refused);
        assert!(refused.message.contains("checksum"));
        assert!(matches!(eb::read_record(&image), Record::Absent));
        // With a matching one the record counts as checked; without any, the checksum file is made too.
        std::fs::write(
            emmcrestore::sibling_checksum_path(&image),
            format!("{}  x.img\n", sha(&data)),
        )
        .unwrap();
        let done = emummc_backup_record(&request, &NoProgress).unwrap();
        assert!(done.matched_checksum_file && done.manifest.verified_at.is_some());
        assert_eq!(done.manifest.image.sha256, sha(&data));
        assert!(
            done.manifest.source.label.is_none()
                && done.manifest.console.fingerprint.is_none()
                && done.manifest.emummc.kind.is_none()
        );
        assert_eq!(
            emummc_backup_record(&request, &NoProgress)
                .unwrap_err()
                .code,
            ErrorCode::Refused,
            "a record is never replaced"
        );
        let bare = dir.join("bare.img");
        std::fs::write(&bare, &data).unwrap();
        let made = emummc_backup_record(
            &EmummcBackupImageRequest {
                image: bare.display().to_string(),
                keys: None,
            },
            &NoProgress,
        )
        .unwrap();
        assert!(!made.matched_checksum_file && made.manifest.verified_at.is_none());
        assert!(emmcrestore::sibling_checksum_path(&bare).is_file());
        assert_eq!(
            emummc_backup_verify(
                &EmummcBackupImageRequest {
                    image: bare.display().to_string(),
                    keys: None
                },
                &NoProgress
            )
            .unwrap()
            .outcome,
            "match"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A restore's plan on an image copy of "the card" (the same first page as the backup, later pages that differ), with the keys of one console.
    fn restore_plan(card: &Path, image: &Path, keys: &str) -> ApiResult<EmummcRestoreView> {
        emummc_restore_with(
            &EmummcRestoreRequest {
                card: card.display().to_string(),
                image: image.display().to_string(),
                keys: Some(keys.to_string()),
                dry_run: true,
                ..Default::default()
            },
            MAIN_CARD_LABEL,
            &NoProgress,
            &SystemWriter,
        )
    }

    fn edit_record(image: &Path, change: impl FnOnce(&mut BackupManifest)) {
        let Record::Present(mut m) = eb::read_record(image) else {
            panic!("no record")
        };
        change(&mut m);
        eb::write_record(image, &m).unwrap();
    }

    #[test]
    fn every_restore_guard_class_is_decided_before_anything_is_compared_and_a_write_asks_for_more_when_it_is_not_a_match()
     {
        let _lock = serial();
        let dir = temp("guards");
        let repo = dir.join("repo");
        let data = noise(5, 48 * PAGE);
        let source = dir.join("source.img");
        std::fs::write(&source, &data).unwrap();
        // The card now: the same first page (it identifies the card), other pages changed.
        let mut now = data.clone();
        now[20 * PAGE..21 * PAGE].copy_from_slice(&noise(9, PAGE));
        let target = dir.join("target.img");
        std::fs::write(&target, &now).unwrap();
        let (k1, k2, none) = (
            keys(&dir, "one.keys", "ab"),
            keys(&dir, "two.keys", "cd"),
            dir.join("nokeys.keys").display().to_string(),
        );
        let made = backup_of(&source, &repo, &k1, &plenty).unwrap();
        let image = PathBuf::from(&made.image);
        // match: the same card and the same console. No stronger confirmation.
        let plan = restore_plan(&target, &image, &k1).unwrap();
        assert_eq!(
            (
                plan.guard.identity,
                plan.guard.layout,
                plan.guard.strong_confirmation
            ),
            ("match", "ok", false)
        );
        assert_eq!(plan.outcome, "planned");
        assert!(
            plan.safety_copy
                .contains("saves the old bytes of every place")
        );
        assert!(
            plan.guard.sentence.contains("this card")
                && plan
                    .guard
                    .backup
                    .as_ref()
                    .is_some_and(|b| b.id == made.manifest.id)
        );
        // different_console: the console codes differ. The sentence names both; a write needs the name typed and the tick.
        let other = restore_plan(&target, &image, &k2).unwrap();
        assert_eq!(
            (other.guard.identity, other.guard.strong_confirmation),
            ("different_console", true)
        );
        let from = made.manifest.console.fingerprint.clone().unwrap();
        let to = other.guard.target.console.clone().unwrap();
        assert!(
            other.guard.sentence.contains(&from)
                && other.guard.sentence.contains(&to)
                && other.guard.sentence.contains("replace the emuMMC"),
            "{}",
            other.guard.sentence
        );
        let write = |name: &str, tick: bool| {
            emummc_restore_with(
                &EmummcRestoreRequest {
                    card: target.display().to_string(),
                    image: image.display().to_string(),
                    keys: Some(k2.clone()),
                    dry_run: false,
                    confirm: other.plan_hash.clone(),
                    confirm_name: name.to_string(),
                    acknowledge_replace: tick,
                },
                MAIN_CARD_LABEL,
                &NoProgress,
                &SystemWriter,
            )
        };
        for (name, tick) in [("", false), ("target.img", false), ("wrong.img", true)] {
            let refused = write(name, tick).unwrap_err();
            assert_eq!(
                refused.code,
                ErrorCode::ConfirmationRequired,
                "{name} {tick}"
            );
            assert_eq!(refused.still_safe.as_deref(), Some("Nothing was written."));
        }
        assert_eq!(std::fs::read(&target).unwrap(), now, "nothing was written");
        // unknown: no console code on the card's side, and no record at all.
        let unknown = restore_plan(&target, &image, &none).unwrap();
        assert_eq!(
            (unknown.guard.identity, unknown.guard.strong_confirmation),
            ("unknown", true)
        );
        assert!(unknown.guard.reason.contains("no console code"));
        // different_card: the same console, but the record's disk signature is another card's.
        edit_record(&image, |m| m.source.mbr_signature = Some("deadbeef".into()));
        let card = restore_plan(&target, &image, &k1).unwrap();
        assert_eq!(
            (card.guard.identity, card.guard.strong_confirmation),
            ("different_card", true)
        );
        // size_differs and type_differs refuse before a plan exists, in three parts.
        edit_record(&image, |m| m.emummc.bytes = Some(1 << 30));
        let size = restore_plan(&target, &image, &k1).unwrap_err();
        assert_eq!(size.code, ErrorCode::Refused);
        assert!(
            size.message.contains("does not fit exactly")
                && size.hint.is_some()
                && size.still_safe.is_some()
        );
        edit_record(&image, |m| {
            m.emummc.bytes = Some(data.len() as u64);
            m.emummc.kind = Some(EmummcKind::Files);
        });
        let kind = restore_plan(&target, &image, &k1).unwrap_err();
        assert!(
            kind.message
                .contains("keeps its emuMMC on its own partition")
                && kind.message.contains("kept as files"),
            "{}",
            kind.message
        );
        // No record: unknown, but still planned (the old way of working is not lost).
        std::fs::remove_file(eb::manifest_path(&image)).unwrap();
        let bare = restore_plan(&target, &image, &k1).unwrap();
        assert_eq!(
            (
                bare.guard.identity,
                bare.guard.record,
                bare.guard.strong_confirmation
            ),
            ("unknown", "absent", true)
        );
        assert!(
            bare.guard
                .sentence
                .starts_with("This backup has no record of where it came from;")
        );
        // A record that cannot be read is named too, and counts as no record.
        std::fs::write(eb::manifest_path(&image), "{ nope").unwrap();
        assert_eq!(
            restore_plan(&target, &image, &k1).unwrap().guard.record,
            "damaged"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_card_with_no_emummc_is_a_missing_partition_refusal_that_says_making_one_is_a_separate_job()
    {
        let facts = emmcbackup::TargetFacts::default();
        assert_eq!(
            emmcbackup::classify_layout(None, &facts),
            emmcbackup::LayoutClass::Missing
        );
        let refusal = emmcbackup::layout_refusal(
            emmcbackup::LayoutClass::Missing,
            None,
            &facts,
            "card:SWITCHTEST",
        )
        .unwrap();
        let error = emmc_refusal(refusal);
        assert_eq!(error.code, ErrorCode::Refused);
        assert!(
            error.message.contains("does not have an emuMMC")
                && error.message.contains("separate job that can erase")
        );
        assert!(
            error.hint.as_deref().unwrap_or("").contains("Hekate") && error.still_safe.is_some()
        );
    }
}
