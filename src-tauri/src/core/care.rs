// ./src-tauri/src/core/care.rs
//! Card care, read-only: every attached card classified, and for one card (or all) the truth about what is on it and what is missing or out of date.
//! Operational Notes: phase 1 of docs/DESIGN_SD_CARE.md ("Card truth"). This module composes the readers (`cardfacts`, `cardrecord`),
//! the online facts (`careonline`) and the firmware verdict (`fwverdict`) into the JSON of `care_cards`, `care_status` and
//! `firmware_latest`. It reads files and (only when asked to refresh) the network; it writes no card and no device. The card list
//! and the mounted folder of each card come from `cards`; a card is classified by what is on it, never by its label alone. The main card
//! (label `SWITCH SD`) is listed like any other and marked `writable: false` through the one switch in `guard`. Every finding has a
//! stable `code` and the three plain parts (what happened, what is still safe, what to do).
use super::cardfacts::{self, CardFacts, Classification, ClassifyInput, ContentsFacts};
use super::cardrecord::{self, LibgetRead, RecordRead};
use super::cards::{Card, CardPartition};
use super::careapps::{self, AppsInput, AppsStatus, CatalogueInfo, NroScan};
use super::carecontent::PackageCache;
use super::carehekate::{self, HekateSet};
use super::careonline::{
    AtmosphereLatest, FirmwareSourceView, HekateLatest, Latest, OfficialFirmware, OnlineState,
};
use super::catalog::{self, Starter};
use super::fwverdict::{self, FolderFacts, Hos, Limit, Verdict, VerdictInput};
use super::guard;
use serde::Serialize;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------------------------
// Cards

/// One attached card, classified.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CareCard {
    /// `card:LABEL` (the way every command names a card), or None when the card has no label.
    pub id: Option<String>,
    pub label: Option<String>,
    pub device: String,
    pub model: Option<String>,
    /// Where the card's file system is mounted.
    pub mount: Option<String>,
    pub size_bytes: u64,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// `main_card`, `test_card`, `rcm_loader`, `switch_card` or `other` (what the card listing says).
    pub role: String,
    /// `switch_card`, `blank`, `needs_format`, `data_card`, `rcm_loader` or `not_mounted`: what is ON the card.
    pub kind: &'static str,
    /// What decided the kind (see `cardfacts::Classification`).
    pub evidence: Vec<&'static str>,
    pub kind_reason: Option<&'static str>,
    pub file_system: Option<String>,
    pub is_main: bool,
    /// This app may change the card. False for the main card while the testing lock is on, and for a card that is not a Switch
    /// or blank card or is not mounted.
    pub writable: bool,
    /// Why not: `main_card`, `not_mounted`, `needs_format`, `not_a_switch_card`, `payload_dongle`.
    pub writable_reason: Option<&'static str>,
    pub readable: bool,
    /// What the card's own files say (None when nothing could be read).
    pub facts: Option<CardFacts>,
    pub looked_at: String,
}

/// The mount point of the card's data partition and the partition itself.
fn data_partition(card: &Card) -> Option<&CardPartition> {
    card.partitions
        .iter()
        .find(|p| !p.emummc_partition && !p.mounted_at.is_empty())
        .or_else(|| card.partitions.iter().find(|p| !p.emummc_partition))
}

/// The card's volume label (the label of its data partition).
pub fn card_label(card: &Card) -> Option<String> {
    data_partition(card)
        .and_then(|p| p.label.clone())
        .filter(|l| !l.trim().is_empty())
}

/// The folder the card's file system is open at (None when it is not mounted).
pub fn card_mount(card: &Card) -> Option<PathBuf> {
    mount_of(card)
}

/// The themes and background modules of a card that can be read (None otherwise).
pub fn card_contents(card: &Card) -> Option<ContentsFacts> {
    mount_of(card)
        .filter(|m| std::fs::read_dir(m).is_ok())
        .map(|m| cardfacts::read_contents(&m))
}

fn mount_of(card: &Card) -> Option<PathBuf> {
    card.partitions
        .iter()
        .filter(|p| !p.emummc_partition)
        .find_map(|p| p.mounted_at.first())
        .map(PathBuf::from)
}

fn writable_of(kind: &'static str, mounted: bool, is_main: bool) -> (bool, Option<&'static str>) {
    if let Some(code) = guard::write_refusal_code(is_main) {
        return (false, Some(code));
    }
    match kind {
        _ if !mounted => (false, Some("not_mounted")),
        "switch_card" | "blank" => (true, None),
        "needs_format" => (false, Some("needs_format")),
        "rcm_loader" => (false, Some("payload_dongle")),
        _ => (false, Some("not_a_switch_card")),
    }
}

/// Classifies one card and reads its cheap facts. Read-only.
pub fn care_card(card: &Card, looked_at: &str) -> CareCard {
    let mount = mount_of(card);
    let partition = data_partition(card);
    let has_emummc = card.partitions.iter().any(|p| p.emummc_partition);
    let class: Classification = cardfacts::classify(&ClassifyInput {
        role: card.role,
        fs_type: partition.and_then(|p| p.fstype.as_deref()),
        has_partitions: !card.partitions.is_empty(),
        has_emummc_partition: has_emummc,
        root: mount.as_deref(),
    });
    let is_main = card.role == "main_card";
    let (writable, writable_reason) = writable_of(class.kind, mount.is_some(), is_main);
    let readable = mount
        .as_deref()
        .is_some_and(|m| std::fs::read_dir(m).is_ok());
    let facts = mount
        .as_deref()
        .filter(|_| readable)
        .map(|m| cardfacts::gather(m, has_emummc));
    let label = card_label(card);
    CareCard {
        id: label.as_ref().map(|l| format!("card:{l}")),
        label,
        device: card.device.clone(),
        model: card.model.clone(),
        mount: mount.map(|m| m.display().to_string()),
        size_bytes: card.size_bytes,
        total_bytes: card.total_bytes,
        free_bytes: card.free_bytes,
        role: card.role.to_string(),
        kind: class.kind,
        evidence: class.evidence,
        kind_reason: class.reason,
        file_system: class.file_system,
        is_main,
        writable,
        writable_reason,
        readable,
        facts,
        looked_at: looked_at.to_string(),
    }
}

/// The note about the testing lock that every result carries, so no screen has to guess why a card is look-only.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WriteLock {
    /// Whether the main card may be written (false while the product is being tested).
    pub main_card_write_allowed: bool,
    pub main_card_label: &'static str,
    pub note: String,
}

pub fn write_lock() -> WriteLock {
    let allowed = guard::main_card_write_allowed();
    WriteLock {
        main_card_write_allowed: allowed,
        main_card_label: guard::MAIN_CARD_LABEL,
        note: if allowed {
            "The main card may be changed by this app, with the same plan, backup and undo as any card.".to_string()
        } else {
            "The main card is shown and read, never changed: this app does not write it while it is being tested.".to_string()
        },
    }
}

/// The result of `care_cards`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CareCardsView {
    pub looked_at: String,
    pub write_lock: WriteLock,
    pub cards: Vec<CareCard>,
}

/// Every attached card, classified (`cards` comes from the card listing with the space filled in).
pub fn care_cards(cards: &[Card], looked_at: &str) -> CareCardsView {
    CareCardsView {
        looked_at: looked_at.to_string(),
        write_lock: write_lock(),
        cards: cards.iter().map(|c| care_card(c, looked_at)).collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// Status

/// One finding about a card, in the engine's plain voice.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Issue {
    /// A stable word to branch on, for example `atmosphere_behind`.
    pub code: &'static str,
    /// `missing`, `out_of_date`, `attention`, `unknown` or `info`.
    pub category: &'static str,
    /// `info`, `advice`, `warning` or `problem`.
    pub severity: &'static str,
    /// The thing it is about: `atmosphere`, `hekate`, `system_software`, `sigpatches`, `themes`, `record`, `card`.
    pub item: &'static str,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

fn issue(
    code: &'static str,
    category: &'static str,
    severity: &'static str,
    item: &'static str,
    what_happened: String,
    still_safe: &str,
    what_to_do: &str,
) -> Issue {
    Issue {
        code,
        category,
        severity,
        item,
        what_happened,
        still_safe: still_safe.to_string(),
        what_to_do: what_to_do.to_string(),
    }
}

/// An item of the start-up files compared with the newest release.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StartUpItem {
    /// `current`, `behind`, `ahead`, `unknown_version` (on the card but its version cannot be read), `latest_unknown`
    /// (nothing to compare with: not checked online) or `not_on_card`.
    pub status: &'static str,
    pub installed: Option<Hos>,
    /// The newest release known (None until it was checked online).
    pub latest: Option<Hos>,
    /// The newest firmware the installed one supports (Atmosphere: from `package3`; Hekate: from its release notes when known).
    pub supports_up_to: Option<Hos>,
    /// The newest firmware the latest release supports.
    pub latest_supports_up_to: Option<Hos>,
    /// Hekate only: every file of Hekate judged against the newest release (see `carehekate`); absent for Atmosphere and when the card was not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<HekateSet>,
    /// The card's record says "leave this one alone": it is not counted as behind and "make this card current" skips it.
    pub left_alone: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StartUp {
    pub atmosphere: StartUpItem,
    pub hekate: StartUpItem,
}

fn compare(present: bool, installed: Option<Hos>, latest: Option<Hos>) -> &'static str {
    if !present {
        return "not_on_card";
    }
    match (installed, latest) {
        (None, _) => "unknown_version",
        (Some(_), None) => "latest_unknown",
        (Some(i), Some(l)) => match i.cmp(&l) {
            std::cmp::Ordering::Less => "behind",
            std::cmp::Ordering::Equal => "current",
            std::cmp::Ordering::Greater => "ahead",
        },
    }
}

/// The firmware of the card as far as the deeper read (needs the console keys) found it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeepRead {
    pub installed: Option<Hos>,
    /// Why there is no installed version: `not_asked`, `no_emummc`, `keys_missing`, `unreadable` (the card could not be read).
    pub installed_note: Option<&'static str>,
    pub folder_version: Option<Hos>,
}

/// What the firmware row says.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FirmwareStatus {
    /// The firmware of the card's emuMMC (read with the console keys, when asked and possible).
    pub installed: Option<Hos>,
    /// Why `installed` is empty: `not_asked`, `no_emummc`, `keys_missing`, `unreadable`.
    pub installed_note: Option<&'static str>,
    pub folder: cardfacts::FirmwareFolder,
    pub folder_version: Option<Hos>,
    pub verdict: Verdict,
    /// The card's record says "leave this one alone" (`system_software`): it is not counted as behind and "make this card current" skips it.
    pub left_alone: bool,
}

/// A count of what is wrong, and what the next step is.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StatusSummary {
    pub out_of_date: usize,
    pub missing: usize,
    pub unknown: usize,
    pub attention: usize,
    pub problems: usize,
    /// Apps on the card with a newer version proven (see `apps.items`).
    pub apps_behind: usize,
    /// Apps of the starter list that are not on the card.
    pub apps_not_installed: usize,
    /// `make_current` (things are behind or missing), `set_up` (a blank card), `needs_format`, `nothing` (all current) or `look_only` (not a Switch card).
    pub plan_hint: &'static str,
}

/// Everything known about one card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CardStatus {
    pub card: CareCard,
    pub start_up: StartUp,
    pub firmware: FirmwareStatus,
    /// Home Menu themes and background modules (None when the card was not read).
    pub contents: Option<ContentsFacts>,
    pub record: RecordRead,
    pub libget: LibgetRead,
    /// The apps: every starter app and every app file found on the card, each installed / not installed / out of date.
    pub apps: AppsStatus,
    pub issues: Vec<Issue>,
    pub summary: StatusSummary,
}

/// The online facts as shown once for the whole result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LatestView {
    pub official_firmware: Option<OfficialFirmware>,
    pub atmosphere: Option<AtmosphereLatest>,
    pub hekate: Option<HekateLatest>,
    pub firmware_source: FirmwareSourceView,
}

pub fn latest_view(latest: &Latest) -> LatestView {
    LatestView {
        official_firmware: latest.official.clone(),
        atmosphere: latest.atmosphere.clone(),
        hekate: latest.hekate.clone(),
        firmware_source: latest.firmware_source(),
    }
}

/// The result of `care_status`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CareStatusView {
    pub looked_at: String,
    pub write_lock: WriteLock,
    pub online: OnlineState,
    pub latest: LatestView,
    pub cards: Vec<CardStatus>,
}

/// Why a card could not be chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CareError {
    NoSuchCard(String),
    /// Two attached cards carry the same label.
    AmbiguousCard(String),
}

/// Finds the card named by `label` (case does not matter).
pub fn find_card<'a>(cards: &'a [Card], label: &str) -> Result<&'a Card, CareError> {
    let wanted = label.trim();
    let mut found = cards.iter().filter(|card| {
        card.partitions.iter().any(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| l.trim().eq_ignore_ascii_case(wanted))
        })
    });
    match (found.next(), found.next()) {
        (Some(card), None) => Ok(card),
        (Some(_), Some(_)) => Err(CareError::AmbiguousCard(wanted.to_string())),
        _ => Err(CareError::NoSuchCard(wanted.to_string())),
    }
}

fn card_name(card: &CareCard) -> String {
    card.label
        .clone()
        .unwrap_or_else(|| format!("the card at {}", card.device))
}

/// Builds the findings for one card.
fn issues_for(
    card: &CareCard,
    start_up: &StartUp,
    firmware: &FirmwareStatus,
    contents: Option<&ContentsFacts>,
    record: &RecordRead,
) -> Vec<Issue> {
    let name = card_name(card);
    let mut issues = Vec::new();
    match card.kind {
        "blank" => {
            issues.push(issue(
                "card_blank",
                "missing",
                "info",
                "card",
                format!(
                    "{name} is an empty card: it has no Atmosphere, no Hekate and no apps yet."
                ),
                "Nothing on the card was changed, and nothing is lost.",
                "Set it up as a Switch card to put the start-up files and the starter apps on it.",
            ));
            return issues;
        }
        "needs_format" => {
            issues.push(issue(
                "card_needs_format",
                "attention",
                "advice",
                "card",
                format!(
                    "{name} is not set up in a way the console can start from ({}).",
                    match card.kind_reason {
                        Some("not_fat32") => format!(
                            "it is formatted as {}",
                            card.file_system.as_deref().unwrap_or("another file system")
                        ),
                        _ => "it has no readable file system".to_string(),
                    }
                ),
                "Nothing on the card was changed.",
                "Format it as FAT32 with your computer's disk tool, then look again.",
            ));
            return issues;
        }
        "not_mounted" => {
            issues.push(issue(
                "card_not_mounted",
                "unknown",
                "info",
                "card",
                format!("{name} is plugged in, but its file system is not open on this computer, so its files were not read."),
                "Nothing on the card was changed.",
                "Open the card in your file manager (or mount it), then look again.",
            ));
            return issues;
        }
        "data_card" | "rcm_loader" => return issues,
        _ => {}
    }
    if !card.readable {
        issues.push(issue(
            "card_unreadable",
            "unknown",
            "warning",
            "card",
            format!("{name} looks like a Switch card, but its files could not be read."),
            "Nothing on the card was changed.",
            "Plug it in again and look again; if it keeps failing, run the card check.",
        ));
        return issues;
    }
    let Some(facts) = card.facts.as_ref() else {
        return issues;
    };
    let ams = &facts.atmosphere;
    let hek = &facts.hekate;

    // Atmosphere
    if !ams.folder {
        issues.push(issue(
            "atmosphere_missing",
            "missing",
            "info",
            "atmosphere",
            format!("Atmosphere is not on {name}."),
            "Nothing on the card was changed, and your games and saves are untouched.",
            "Install Atmosphere to start the console with custom firmware from this card, or leave it if this card is only for games.",
        ));
    } else if ams.version.is_none() {
        let problem = ams.read_from == "package3_missing";
        issues.push(issue(
            if problem { "atmosphere_package3_missing" } else { "atmosphere_version_unknown" },
            if problem { "attention" } else { "unknown" },
            if problem { "problem" } else { "advice" },
            "atmosphere",
            if problem {
                format!("Atmosphere is on {name}, but its main file (atmosphere/package3) is missing, so the console cannot start it from this card.")
            } else {
                format!("Atmosphere is on {name}, but its version could not be read from its main file.")
            },
            "Nothing on the card was changed.",
            "Install Atmosphere again to put its files back, then look again.",
        ));
    } else if start_up.atmosphere.status == "behind" && !start_up.atmosphere.left_alone {
        issues.push(issue(
            "atmosphere_behind",
            "out_of_date",
            "advice",
            "atmosphere",
            format!(
                "Atmosphere on {name} is {}; {} is the newest.",
                start_up
                    .atmosphere
                    .installed
                    .map_or(String::new(), |v| v.to_string()),
                start_up
                    .atmosphere
                    .latest
                    .map_or(String::new(), |v| v.to_string())
            ),
            "Everything on the card keeps working as it is.",
            "Update Atmosphere (and Hekate) before the console's firmware is updated.",
        ));
    } else if start_up.atmosphere.status == "ahead" {
        issues.push(issue(
            "atmosphere_ahead",
            "info",
            "info",
            "atmosphere",
            format!(
                "Atmosphere on {name} is newer than the newest release this app found ({}).",
                start_up
                    .atmosphere
                    .latest
                    .map_or(String::new(), |v| v.to_string())
            ),
            "Nothing on the card was changed.",
            "Nothing to do: it may be a test build, or the list is a little behind.",
        ));
    }

    // Hekate
    if !hek.present {
        issues.push(issue(
            "hekate_missing",
            "missing",
            "info",
            "hekate",
            format!("Hekate is not on {name}."),
            "Nothing on the card was changed.",
            "Install Hekate to get the boot menu and the emuMMC tools, or leave it if you do not use them.",
        ));
    } else {
        if hek.folder && (!hek.update_bin || !hek.nyx_bin) {
            let missing: Vec<&str> = [
                (!hek.update_bin).then_some("bootloader/update.bin"),
                (!hek.nyx_bin).then_some("bootloader/sys/nyx.bin"),
            ]
            .into_iter()
            .flatten()
            .collect();
            issues.push(issue(
                "hekate_files_incomplete",
                "attention",
                "warning",
                "hekate",
                format!(
                    "Hekate's files on {name} are incomplete: {} is missing.",
                    missing.join(" and ")
                ),
                "Nothing on the card was changed.",
                "Install Hekate again so its bootloader folder is complete.",
            ));
        }
        if hek.version.is_none() {
            issues.push(issue(
                "hekate_version_unknown",
                "unknown",
                "advice",
                "hekate",
                format!("Hekate is on {name}, but its version could not be read from its payload."),
                "Nothing on the card was changed.",
                "Install Hekate again, then look again.",
            ));
        } else if hek.read_from == "file_name" {
            issues.push(issue(
                "hekate_version_from_name",
                "unknown",
                "info",
                "hekate",
                format!("Hekate's version on {name} is only known from the name of its file, not from the payload itself."),
                "Nothing on the card was changed.",
                "Nothing to do now; updating Hekate replaces the file with one that can be read.",
            ));
        }
        let old_files = start_up
            .hekate
            .set
            .as_ref()
            .filter(|s| !s.old.is_empty())
            .map(carehekate::describe);
        if start_up.hekate.status == "behind" && !start_up.hekate.left_alone {
            let latest = start_up
                .hekate
                .latest
                .map_or(String::new(), |v| v.to_string());
            issues.push(issue(
                "hekate_behind",
                "out_of_date",
                "advice",
                "hekate",
                match &old_files {
                    // Some of its files are old: say which, in plain words (the payload Hekate starts from may already be the newest).
                    Some(files) => format!(
                        "Hekate on {name} is not fully up to date ({latest} is the newest): {files}."
                    ),
                    None => format!(
                        "Hekate on {name} is {}; {latest} is the newest.",
                        start_up
                            .hekate
                            .installed
                            .map_or(String::new(), |v| v.to_string())
                    ),
                },
                "Everything on the card keeps working as it is.",
                "Update Hekate (and Atmosphere) before the console's firmware is updated; the update replaces the whole set together, keeps your own menu settings and saves the old files first.",
            ));
        } else if hek.stale_payloads {
            issues.push(issue(
                "hekate_stale_payloads",
                "attention",
                "info",
                "hekate",
                format!("{name} holds more than one copy of Hekate: an earlier update left old ones behind."),
                "The copies do no harm; nothing was changed.",
                "Keep only the newest Hekate payload in the card's main folder.",
            ));
        }
    }

    // Firmware
    let v = &firmware.verdict;
    match v.code {
        "update_ready" if firmware.left_alone => {}
        "update_ready" => issues.push(issue(
            "firmware_update_ready",
            "out_of_date",
            "advice",
            "system_software",
            v.message.clone(),
            "Nothing was changed. The console's own storage is not touched by looking.",
            "Use the care plan to update, or install the firmware with Daybreak from the card's firmware folder.",
        )),
        "stay_on" => {}
        "ahead_of_support" => issues.push(issue(
            "firmware_ahead_of_support",
            "attention",
            "problem",
            "system_software",
            v.message.clone(),
            "Nothing on the card was changed; booting the console's own software does not use Atmosphere.",
            "Start the console without Atmosphere until a release supports this firmware, and keep this card as it is.",
        )),
        "unknown_latest" | "unknown_support" => issues.push(issue(
            "firmware_not_compared",
            "unknown",
            "info",
            "system_software",
            v.message.clone(),
            "Nothing was changed.",
            "Look again while this computer is online to compare with the newest versions.",
        )),
        _ => {}
    }
    if v.stay_on.is_some()
        && matches!(
            v.code,
            "up_to_date" | "update_ready" | "no_installed_version"
        )
    {
        issues.push(issue(
            "firmware_newer_not_supported",
            "attention",
            "advice",
            "system_software",
            format!(
                "A newer firmware ({}) is out, but {} does not support it yet. Stay on {} for now.",
                v.official_latest.map_or(String::new(), |o| o.to_string()),
                match v.limited_by {
                    Some(Limit::Hekate) => "Hekate",
                    _ => "Atmosphere",
                },
                v.stay_on.map_or(String::new(), |s| s.to_string())
            ),
            "Nothing was changed.",
            "Wait for a new Atmosphere release before updating the console's firmware past that version.",
        ));
    }
    if v.atmosphere_too_old_for_have {
        issues.push(issue(
            "atmosphere_too_old_for_firmware",
            "attention",
            "problem",
            "atmosphere",
            format!(
                "The firmware on {name} ({}) is newer than the newest one the Atmosphere on this card supports ({}).",
                v.have.map_or(String::new(), |h| h.to_string()),
                start_up.atmosphere.supports_up_to.map_or(String::new(), |h| h.to_string())
            ),
            "Nothing on the card was changed.",
            "Update Atmosphere before starting the console from this card.",
        ));
    }
    if v.folder_missing && matches!(v.code, "update_ready" | "no_installed_version") {
        issues.push(issue(
            "firmware_folder_missing",
            "missing",
            "info",
            "system_software",
            format!("{name} has no firmware folder."),
            "Nothing on the card was changed; the console keeps the firmware it has.",
            "You only need the folder to update the console's firmware with Daybreak: add it when you want to update.",
        ));
    }

    // Signature patches and themes
    let change_coming = start_up.atmosphere.status == "behind" || v.code == "update_ready";
    if facts.sigpatches.kind == "both" {
        let found = facts.sigpatches.describe();
        issues.push(issue(
            "sigpatches_both",
            "attention",
            "warning",
            "sigpatches",
            format!("{name} has both sys-patch and static signature patches ({found}), which can hide which one is working."),
            "Nothing on the card was changed. Your own patches in atmosphere/exefs_patches and atmosphere/kip_patches (Bluetooth, controllers, audio, SaltyNX and the like) are not signature patches and stay.",
            &format!("Keep sys-patch and remove only the old signature patches ({found}). Every removed file is saved first, so Undo puts it back."),
        ));
    } else if facts.sigpatches.kind == "static" && change_coming {
        let found = facts.sigpatches.describe();
        issues.push(issue(
            "sigpatches_static_will_break",
            "attention",
            "advice",
            "sigpatches",
            format!("{name} uses static signature patches ({found}), which must match the Atmosphere and firmware versions exactly after an update."),
            "Nothing on the card was changed. Your own patches in the same folders are not signature patches and are never touched.",
            "Replace them with sys-patch, which follows updates on its own, or get matching patches after updating.",
        ));
    }
    if let Some(contents) = contents {
        let themes = contents.themes.len();
        if themes > 0 && (change_coming || !contents.theme_guard) {
            let severity = if change_coming { "warning" } else { "info" };
            issues.push(issue(
                "themes_need_switching_off",
                "attention",
                severity,
                "themes",
                if change_coming {
                    format!("{themes} Home Menu theme folder(s) on {name} must be switched off before the firmware changes, or the Home Menu can fail to start.")
                } else {
                    format!("{themes} Home Menu theme folder(s) on {name} are on, and nothing removes them if the firmware changes.")
                },
                "Themes are only switched off (kept on the card), never deleted.",
                "Switch the themes off before a firmware update and back on once you know they work.",
            ));
        }
    }

    // The card's own record
    match record.state {
        "none" => issues.push(issue(
            "record_none",
            "unknown",
            "info",
            "record",
            format!("This app has not recorded anything it installed on {name}, so it cannot say where its apps came from."),
            "Nothing on the card was changed.",
            "Nothing to do now.",
        )),
        "unreadable" | "too_large" => issues.push(issue(
            "record_unreadable",
            "unknown",
            "advice",
            "record",
            format!("The install record on {name} could not be read."),
            "Nothing on the card was changed; the apps themselves are fine.",
            "Nothing to do now; the record is not used to decide anything yet.",
        )),
        "newer_format" => issues.push(issue(
            "record_newer_format",
            "unknown",
            "advice",
            "record",
            format!("The install record on {name} was written by a newer version of this app."),
            "Nothing on the card was changed.",
            "Update this app to read it.",
        )),
        _ => {}
    }
    issues
}

pub(crate) fn summarise(card: &CareCard, issues: &[Issue], apps: &AppsStatus) -> StatusSummary {
    let count = |category: &str| issues.iter().filter(|i| i.category == category).count();
    let out_of_date = count("out_of_date");
    let missing = count("missing");
    let plan_hint = match card.kind {
        "blank" => "set_up",
        "needs_format" => "needs_format",
        "switch_card" if out_of_date + missing + apps.counts.behind > 0 => "make_current",
        "switch_card" => "nothing",
        _ => "look_only",
    };
    StatusSummary {
        out_of_date,
        missing,
        unknown: count("unknown"),
        attention: count("attention"),
        problems: issues.iter().filter(|i| i.severity == "problem").count(),
        apps_behind: apps.counts.behind,
        apps_not_installed: apps.counts.not_installed,
        plan_hint,
    }
}

/// What the apps of a card are built from besides the online facts: the starter list and the app files found on the card.
pub struct AppsRead<'a> {
    pub starters: &'a [Starter],
    pub nros: NroScan,
    /// The remembered file lists of packages (`care-packages.json`): with the newest Hekate release's list in it, Hekate's files are compared byte for byte.
    pub packages: Option<&'a PackageCache>,
}

impl AppsRead<'static> {
    /// No starter list and no app files: the apps group is empty.
    pub fn none() -> Self {
        AppsRead {
            starters: &[],
            nros: NroScan::default(),
            packages: None,
        }
    }
}

/// Looks at the app files of a card (read-only; `on_file` is told after each). Empty for a card that is not mounted and readable.
pub fn scan_card_apps(card: &Card, on_file: &mut dyn FnMut(usize)) -> NroScan {
    match mount_of(card).filter(|m| std::fs::read_dir(m).is_ok()) {
        Some(root) => careapps::scan_nros(&root, on_file),
        None => NroScan::default(),
    }
}

/// The status of one card against the online facts. `deep` is the (optional) deeper read of the emuMMC and the firmware folder.
pub fn card_status(card: &Card, looked_at: &str, latest: &Latest, deep: &DeepRead) -> CardStatus {
    card_status_with_apps(card, looked_at, latest, deep, &AppsRead::none())
}

/// Like [`card_status`], with the apps group built from `apps_read`.
pub fn card_status_with_apps(
    card: &Card,
    looked_at: &str,
    latest: &Latest,
    deep: &DeepRead,
    apps_read: &AppsRead<'_>,
) -> CardStatus {
    let care = care_card(card, looked_at);
    let mount = care
        .mount
        .as_deref()
        .map(Path::new)
        .filter(|_| care.readable);
    let (record, libget) = match mount {
        Some(m) => (cardrecord::read_record(m), cardrecord::read_libget(m)),
        None => (RecordRead::not_read(), LibgetRead::absent()),
    };
    let contents = mount.map(cardfacts::read_contents);
    let (ams_present, ams_version, ams_supports) =
        care.facts.as_ref().map_or((false, None, None), |f| {
            (
                f.atmosphere.folder,
                f.atmosphere.version,
                f.atmosphere.supports_up_to,
            )
        });
    let ams_latest = latest.atmosphere.as_ref().map(|a| a.release);
    let hek_latest = latest.hekate.as_ref().map(|h| h.release);
    // Hekate is judged from ALL of its files (`carehekate`): what the card's Hekate really is, is its OLDEST payload copy, and the row is
    // behind when any copy that matters is old, whatever the payload Hekate itself starts from says.
    let hek_package = apps_read.packages.and_then(|cache| {
        latest
            .hekate
            .as_ref()
            .and_then(|h| cache.get("hekate", &h.release.to_string()))
    });
    let hek_set = care
        .facts
        .as_ref()
        .map(|f| carehekate::evaluate(mount, &f.hekate, latest.hekate.as_ref(), hek_package));
    let hek_present = care.facts.as_ref().is_some_and(|f| f.hekate.present);
    let hek_version = hek_set
        .as_ref()
        .and_then(|s| s.oldest)
        .or_else(|| care.facts.as_ref().and_then(|f| f.hekate.version));
    let hek_supports_card = hek_version.and_then(|v| latest.hekate_supports(v));
    let left_alone = |id: &str| {
        record
            .items
            .iter()
            .any(|r| r.left_alone && r.id.eq_ignore_ascii_case(id))
    };
    let start_up = StartUp {
        atmosphere: StartUpItem {
            status: compare(ams_present, ams_version, ams_latest),
            installed: ams_version,
            latest: ams_latest,
            supports_up_to: ams_supports,
            latest_supports_up_to: latest.atmosphere.as_ref().map(|a| a.supports_up_to),
            set: None,
            left_alone: left_alone("atmosphere"),
        },
        hekate: StartUpItem {
            status: match hek_set.as_ref() {
                Some(set) => carehekate::status_of(hek_present, hek_version, hek_latest, set),
                None => compare(hek_present, hek_version, hek_latest),
            },
            installed: hek_version,
            latest: hek_latest,
            supports_up_to: hek_supports_card,
            latest_supports_up_to: latest.hekate.as_ref().and_then(|h| h.supports_up_to),
            set: hek_set,
            left_alone: left_alone("hekate"),
        },
    };
    let folder = care
        .facts
        .as_ref()
        .map(|f| f.firmware_folder.clone())
        .unwrap_or_default();
    let verdict = fwverdict::verdict(&VerdictInput {
        installed: deep.installed,
        folder: FolderFacts {
            present: folder.present,
            files: folder.nca_files,
            version: deep.folder_version,
        },
        official_latest: latest.official.as_ref().map(|o| o.version),
        atmosphere_on_card: ams_present,
        atmosphere_card_supports: ams_supports,
        atmosphere_latest_supports: latest.atmosphere.as_ref().map(|a| a.supports_up_to),
        hekate_card_supports: hek_supports_card,
        hekate_latest_supports: latest.hekate.as_ref().and_then(|h| h.supports_up_to),
        catalog: latest.catalog_entries(),
    });
    let firmware = FirmwareStatus {
        installed: deep.installed,
        installed_note: if deep.installed.is_some() {
            None
        } else {
            Some(deep.installed_note.unwrap_or("not_asked"))
        },
        folder,
        folder_version: deep.folder_version,
        verdict,
        left_alone: left_alone("system_software"),
    };
    let issues = issues_for(&care, &start_up, &firmware, contents.as_ref(), &record);
    let apps = match (care.kind, mount) {
        ("switch_card" | "blank", Some(_)) => {
            let entries = catalog::merge(apps_read.starters, latest.catalogue.as_ref());
            careapps::apps_status(&AppsInput {
                entries: &entries,
                nros: &apps_read.nros,
                contents: contents.as_ref(),
                record: &record,
                libget: &libget,
                latest,
                blank: care.kind == "blank",
            })
        }
        _ => AppsStatus::not_read(CatalogueInfo::of(latest)),
    };
    let summary = summarise(&care, &issues, &apps);
    CardStatus {
        card: care,
        start_up,
        firmware,
        contents,
        record,
        libget,
        apps,
        issues,
        summary,
    }
}

// ---------------------------------------------------------------------------------------------
// The latest facts on their own

/// The result of `firmware_latest`: what the online sources say, without any card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FirmwareLatestView {
    pub looked_at: String,
    pub online: OnlineState,
    pub official: Option<OfficialFirmware>,
    pub atmosphere: Option<AtmosphereLatest>,
    pub hekate: Option<HekateLatest>,
    /// The lower of what the latest Atmosphere and Hekate support.
    pub supported_max: Option<Hos>,
    /// `min(official latest, supported_max)`: the most a current card can use.
    pub wanted: Option<Hos>,
    pub limited_by: Option<Limit>,
    /// The newest version the firmware source offers that is not above `wanted` and has a published SHA-256.
    pub recommended: Option<Hos>,
    pub source_behind: bool,
    pub firmware_source: FirmwareSourceView,
    pub message: String,
}

pub fn firmware_latest(latest: &Latest, looked_at: &str) -> FirmwareLatestView {
    let verdict = fwverdict::verdict(&VerdictInput {
        official_latest: latest.official.as_ref().map(|o| o.version),
        atmosphere_latest_supports: latest.atmosphere.as_ref().map(|a| a.supports_up_to),
        hekate_latest_supports: latest.hekate.as_ref().and_then(|h| h.supports_up_to),
        catalog: latest.catalog_entries(),
        ..Default::default()
    });
    let message = match (verdict.official_latest, verdict.wanted) {
        (Some(official), Some(wanted)) => {
            let mut text = if official > wanted {
                format!(
                    "The newest official firmware is {official}, but {} supports only up to {wanted} for now. Stay on {wanted} or lower.",
                    if verdict.limited_by == Some(Limit::Hekate) {
                        "Hekate"
                    } else {
                        "Atmosphere"
                    }
                )
            } else {
                format!(
                    "The newest official firmware is {official}, and the latest Atmosphere and Hekate support it."
                )
            };
            match verdict.recommended {
                Some(r) if r == wanted => text.push_str(&format!(" The firmware source has a verified copy of {r}.")),
                Some(r) => text.push_str(&format!(
                    " The firmware source's newest verified copy that fits is {r}; {wanted} is not available there yet."
                )),
                None if latest.catalog.is_some() => text.push_str(" The firmware source has no verified copy that fits."),
                None => text.push_str(" The firmware source was not checked."),
            }
            text
        }
        _ => verdict.message.clone(),
    };
    FirmwareLatestView {
        looked_at: looked_at.to_string(),
        online: latest.online.clone(),
        official: latest.official.clone(),
        atmosphere: latest.atmosphere.clone(),
        hekate: latest.hekate.clone(),
        supported_max: verdict.supported_max,
        wanted: verdict.wanted,
        limited_by: verdict.limited_by,
        recommended: verdict.recommended,
        source_behind: verdict.source_behind,
        firmware_source: latest.firmware_source(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::careonline::OnlineState;
    use crate::core::firmware::FirmwareRelease;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-care-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, path: &str, bytes: &[u8]) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }

    fn package3(release: u32, supports: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x40];
        bytes[0..4].copy_from_slice(b"PK31");
        bytes[0x34..0x38].copy_from_slice(&supports.to_le_bytes());
        bytes[0x38..0x3c].copy_from_slice(&release.to_le_bytes());
        bytes
    }

    fn hekate(major: u8, minor: u8, hotfix: u8) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[0x118..0x11c].copy_from_slice(b"ICTC");
        bytes[0x11c] = b'0' + major;
        bytes[0x11d] = b'0' + minor;
        bytes[0x11e] = b'0' + hotfix;
        bytes[0x11f] = b'1';
        bytes
    }

    /// A card folder with Atmosphere 1.12.1 (supports 23.0.1), Hekate 6.5.4 and some themes.
    fn old_card(root: &Path) {
        write(
            root,
            "atmosphere/package3",
            &package3(0x010c_0100, 0x1700_0100),
        );
        write(root, "bootloader/update.bin", &hekate(6, 5, 4));
        write(root, "bootloader/sys/nyx.bin", b"nyx");
        write(root, "hbmenu.nro", b"x");
        write(root, "atmosphere/contents/0100000000001000/romfs/x", b"t");
    }

    fn partition(label: Option<&str>, mount: Option<&Path>, emummc: bool) -> CardPartition {
        CardPartition {
            device: "/dev/fake1".into(),
            label: label.map(str::to_string),
            fstype: label.map(|_| "vfat".to_string()),
            size_bytes: 1 << 30,
            mounted_at: mount
                .map(|m| vec![m.display().to_string()])
                .unwrap_or_default(),
            emummc_partition: emummc,
            total_bytes: None,
            free_bytes: None,
        }
    }

    fn card(role: &'static str, label: Option<&str>, mount: Option<&Path>, emummc: bool) -> Card {
        let mut partitions = vec![partition(label, mount, false)];
        if emummc {
            partitions.push(partition(None, None, true));
        }
        Card {
            device: format!("/dev/fake-{}", label.unwrap_or("none")),
            size_bytes: 64 << 30,
            model: None,
            role,
            partitions,
            total_bytes: Some(60 << 30),
            free_bytes: Some(40 << 30),
        }
    }

    fn latest(
        ams: &str,
        ams_supports: &str,
        hekate: &str,
        hekate_supports: &str,
        official: &str,
    ) -> Latest {
        Latest {
            official: Some(OfficialFirmware {
                version: Hos::parse(official).unwrap(),
                published: Some("2026-11-10".into()),
                source: "ninupdates_feed",
            }),
            atmosphere: Some(AtmosphereLatest {
                release: Hos::parse(ams).unwrap(),
                published: None,
                supports_up_to: Hos::parse(ams_supports).unwrap(),
                read_from: "ams_api_version.h@test".into(),
                headers_disagree: false,
            }),
            hekate: Some(HekateLatest {
                release: Hos::parse(hekate).unwrap(),
                published: None,
                nyx: None,
                supports_up_to: Hos::parse(hekate_supports),
                read_from: "release_notes",
            }),
            hekate_releases: vec![
                (Hos::parse(hekate).unwrap(), Hos::parse(hekate_supports)),
                (Hos(6, 5, 4), Some(Hos(23, 0, 1))),
            ],
            catalog: Some(vec![
                FirmwareRelease {
                    version: "23.5.0".into(),
                    asset_name: "Firmware.23.5.0.zip".into(),
                    url: "https://github.com/x/y/a.zip".into(),
                    sha256: Some("ab".into()),
                    size: Some(340_474_472),
                    published: None,
                },
                FirmwareRelease {
                    version: "23.0.1".into(),
                    asset_name: "Firmware.23.0.1.zip".into(),
                    url: "https://github.com/x/y/b.zip".into(),
                    sha256: Some("cd".into()),
                    size: None,
                    published: None,
                },
            ]),
            firmware_repo: "THZoria/NX_Firmware".into(),
            online: OnlineState {
                state: "checked",
                checked_at: None,
                age_seconds: Some(0),
                requests: 6,
                failed: 0,
                notes: Vec::new(),
                message: "Checked online just now.".into(),
                limited_until: None,
                limited_host: None,
            },
            catalogue: None,
            catalogue_from: None,
            app_releases: Default::default(),
        }
    }

    fn codes(status: &CardStatus) -> Vec<&'static str> {
        status.issues.iter().map(|i| i.code).collect()
    }

    #[test]
    fn cards_are_classified_by_what_is_on_them_and_the_main_card_is_look_only() {
        let _lock = crate::core::guard::lock_on_for_test();
        let switch = temp("switch");
        old_card(&switch);
        let blank = temp("blank");
        let data = temp("data");
        write(&data, "Photos/a.jpg", b"x");
        let cards = [
            card("test_card", Some("SWITCHTEST"), Some(&switch), true),
            card("other", Some("NEWCARD"), Some(&blank), false),
            card("main_card", Some("SWITCH SD"), Some(&switch), false),
            card("other", Some("PHOTOS"), Some(&data), false),
            card("other", Some("GONE"), None, false),
        ];
        let view = care_cards(&cards, "2026-11-28T18:00:00Z");
        let by = |id: &str| {
            view.cards
                .iter()
                .find(|c| c.id.as_deref() == Some(id))
                .unwrap()
        };
        let test = by("card:SWITCHTEST");
        assert_eq!(
            (test.kind, test.writable, test.writable_reason),
            ("switch_card", true, None)
        );
        assert!(test.evidence.contains(&"emummc_partition"));
        let facts = test.facts.as_ref().unwrap();
        assert_eq!(facts.atmosphere.version, Some(Hos(1, 12, 1)));
        assert_eq!(facts.hekate.version, Some(Hos(6, 5, 4)));
        let new = by("card:NEWCARD");
        assert_eq!((new.kind, new.writable), ("blank", true));
        let main = by("card:SWITCH SD");
        assert_eq!(
            (main.kind, main.writable, main.writable_reason),
            ("switch_card", false, Some("main_card"))
        );
        assert!(main.is_main);
        let photos = by("card:PHOTOS");
        assert_eq!(
            (photos.kind, photos.writable_reason),
            ("data_card", Some("not_a_switch_card"))
        );
        let gone = by("card:GONE");
        assert_eq!(
            (gone.kind, gone.writable_reason, gone.readable),
            ("not_mounted", Some("not_mounted"), false)
        );
        assert!(gone.facts.is_none());
        assert!(!view.write_lock.main_card_write_allowed);
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["cards"][0]["facts"]["atmosphere"]["version"], "1.12.1");
        assert_eq!(json["write_lock"]["main_card_write_allowed"], false);
        for dir in [switch, blank, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_label_is_not_what_decides_the_kind() {
        let root = temp("named");
        write(&root, "Photos/a.jpg", b"x");
        // Named like a test card, but holds the person's own files.
        let cards = [card("test_card", Some("SWITCHTEST"), Some(&root), false)];
        let view = care_cards(&cards, "now");
        assert_eq!(view.cards[0].kind, "data_card");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_old_card_lists_what_is_out_of_date_with_plain_reasons() {
        let root = temp("old");
        old_card(&root);
        let cards = [card("test_card", Some("SWITCHTEST"), Some(&root), false)];
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let status = card_status(&cards[0], "now", &l, &DeepRead::default());
        assert_eq!(status.start_up.atmosphere.status, "behind");
        assert_eq!(status.start_up.hekate.status, "behind");
        assert_eq!(status.start_up.hekate.supports_up_to, Some(Hos(23, 0, 1)));
        let got = codes(&status);
        for wanted in [
            "atmosphere_behind",
            "hekate_behind",
            "firmware_folder_missing",
            "themes_need_switching_off",
            "record_none",
        ] {
            assert!(got.contains(&wanted), "{wanted} is missing from {got:?}");
        }
        let behind = status
            .issues
            .iter()
            .find(|i| i.code == "atmosphere_behind")
            .unwrap();
        assert_eq!(behind.category, "out_of_date");
        assert!(behind.what_happened.contains("1.12.1") && behind.what_happened.contains("1.12.2"));
        assert!(!behind.still_safe.is_empty() && !behind.what_to_do.is_empty());
        assert_eq!(status.summary.plan_hint, "make_current");
        assert!(status.summary.out_of_date >= 2);
        // The themes sentence names the consequence in advance (owner decision 7).
        let themes = status
            .issues
            .iter()
            .find(|i| i.code == "themes_need_switching_off")
            .unwrap();
        assert_eq!(themes.severity, "warning");
        assert!(themes.what_happened.contains("before the firmware changes"));
        assert!(status.contents.as_ref().unwrap().themes.len() == 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_current_card_has_nothing_to_do_and_a_newer_system_software_says_stay_on() {
        let root = temp("current");
        write(
            &root,
            "atmosphere/package3",
            &package3(0x010c_0200, 0x1705_0000),
        );
        write(&root, "bootloader/update.bin", &hekate(6, 5, 5));
        write(&root, "bootloader/sys/nyx.bin", b"nyx");
        write(&root, "firmware/a.nca", b"x");
        let c = card("test_card", Some("SWITCHTEST"), Some(&root), false);
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let deep = DeepRead {
            installed: Some(Hos(23, 5, 0)),
            ..Default::default()
        };
        let status = card_status(&c, "now", &l, &deep);
        assert_eq!(status.start_up.atmosphere.status, "current");
        assert_eq!(status.firmware.verdict.code, "up_to_date");
        assert_eq!(status.summary.plan_hint, "nothing");
        assert_eq!(status.summary.out_of_date + status.summary.missing, 0);
        // A newer official firmware that Atmosphere does not support yet.
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "24.0.0");
        let status = card_status(&c, "now", &l, &deep);
        let stay = status
            .issues
            .iter()
            .find(|i| i.code == "firmware_newer_not_supported")
            .unwrap();
        assert_eq!(
            stay.what_happened,
            "A newer firmware (24.0.0) is out, but Atmosphere does not support it yet. Stay on 23.5.0 for now."
        );
        assert_eq!(
            status.summary.plan_hint, "nothing",
            "staying put is not something to update"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_that_is_ahead_of_its_atmosphere_is_a_problem() {
        let root = temp("ahead");
        old_card(&root);
        let c = card("test_card", Some("SWITCHTEST"), Some(&root), false);
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let deep = DeepRead {
            installed: Some(Hos(23, 5, 0)),
            ..Default::default()
        };
        let status = card_status(&c, "now", &l, &deep);
        let got = codes(&status);
        assert!(got.contains(&"atmosphere_too_old_for_firmware"), "{got:?}");
        assert!(status.summary.problems >= 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn nothing_online_means_nothing_is_claimed_about_versions() {
        let root = temp("offline");
        old_card(&root);
        let c = card("test_card", Some("SWITCHTEST"), Some(&root), false);
        let mut l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        l.official = None;
        l.atmosphere = None;
        l.hekate = None;
        l.catalog = None;
        let status = card_status(&c, "now", &l, &DeepRead::default());
        assert_eq!(status.start_up.atmosphere.status, "latest_unknown");
        assert_eq!(status.start_up.hekate.status, "latest_unknown");
        let got = codes(&status);
        assert!(!got.contains(&"atmosphere_behind") && !got.contains(&"hekate_behind"));
        assert!(got.contains(&"firmware_not_compared"));
        assert_eq!(status.firmware.verdict.code, "unknown_latest");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_blank_card_is_offered_set_up_and_a_card_without_atmosphere_says_so_calmly() {
        let blank = temp("blank2");
        let c = card("other", Some("NEWCARD"), Some(&blank), false);
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let status = card_status(&c, "now", &l, &DeepRead::default());
        assert_eq!(codes(&status), vec!["card_blank"]);
        assert_eq!(status.summary.plan_hint, "set_up");
        // A Switch card with only an emuMMC and no Atmosphere or Hekate: neutral "not on this card", never a problem.
        let lab = temp("lab");
        write(&lab, "emuMMC/emummc.ini", b"[emummc]\nenabled=1\n");
        let c = card("test_card", Some("SWITCHTEST"), Some(&lab), true);
        let status = card_status(&c, "now", &l, &DeepRead::default());
        let got = codes(&status);
        assert!(got.contains(&"atmosphere_missing") && got.contains(&"hekate_missing"));
        assert_eq!(status.start_up.atmosphere.status, "not_on_card");
        assert!(status.issues.iter().all(|i| i.severity != "problem"));
        assert!(
            status
                .issues
                .iter()
                .find(|i| i.code == "atmosphere_missing")
                .unwrap()
                .what_happened
                .contains("SWITCHTEST")
        );
        for dir in [blank, lab] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_record_and_libget_are_read_into_the_status() {
        let root = temp("record");
        old_card(&root);
        write(
            &root,
            "switch/switch-sd-mgr/installed.json",
            br#"{"version":1,"tool":"t","items":{"atmosphere":{"origin":{"kind":"github","repo":"Atmosphere-NX/Atmosphere"},"version":"1.12.1","files":[{"path":"atmosphere/package3"}]}}}"#,
        );
        std::fs::create_dir_all(root.join("switch/.get/packages")).unwrap();
        let c = card("test_card", Some("SWITCHTEST"), Some(&root), false);
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let status = card_status(&c, "now", &l, &DeepRead::default());
        assert_eq!(status.record.state, "ok");
        assert_eq!(status.record.items[0].id, "atmosphere");
        assert!(status.libget.present);
        assert!(!codes(&status).contains(&"record_none"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Every file below `root` with its size and modification time, sorted.
    fn snapshot(root: &Path) -> Vec<(String, u64, Option<std::time::SystemTime>)> {
        let mut found: Vec<_> = walkdir::WalkDir::new(root)
            .into_iter()
            .filter_map(Result::ok)
            .map(|entry| {
                let meta = entry.metadata().unwrap();
                (
                    entry.path().display().to_string(),
                    meta.len(),
                    meta.modified().ok(),
                )
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }

    #[test]
    fn looking_at_a_card_changes_nothing_on_it() {
        let root = temp("readonly");
        old_card(&root);
        write(&root, "firmware/a.nca", b"x");
        write(
            &root,
            "switch/switch-sd-mgr/installed.json",
            br#"{"version":1,"items":{}}"#,
        );
        std::fs::create_dir_all(root.join("switch/.get/packages/App")).unwrap();
        let before = snapshot(&root);
        let cards = [card("test_card", Some("SWITCHTEST"), Some(&root), true)];
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let _ = care_cards(&cards, "now");
        let _ = card_status(&cards[0], "now", &l, &DeepRead::default());
        let _ = firmware_latest(&l, "now");
        assert_eq!(
            snapshot(&root),
            before,
            "a look must not create, change or remove anything"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_is_found_by_label_and_two_with_one_label_are_not_guessed() {
        let a = temp("find-a");
        let b = temp("find-b");
        let cards = [
            card("test_card", Some("SWITCHTEST"), Some(&a), false),
            card("other", Some("OTHER"), Some(&b), false),
        ];
        assert_eq!(
            find_card(&cards, "switchtest").unwrap().device,
            "/dev/fake-SWITCHTEST"
        );
        assert_eq!(
            find_card(&cards, "NOPE"),
            Err(CareError::NoSuchCard("NOPE".into()))
        );
        let twice = [cards[0].clone(), cards[0].clone()];
        assert_eq!(
            find_card(&twice, "SWITCHTEST"),
            Err(CareError::AmbiguousCard("SWITCHTEST".into()))
        );
        for dir in [a, b] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_latest_facts_alone_say_what_to_use_and_what_to_stay_on() {
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        let view = firmware_latest(&l, "now");
        assert_eq!(
            (view.wanted, view.recommended),
            (Some(Hos(23, 5, 0)), Some(Hos(23, 5, 0)))
        );
        assert!(view.message.contains("support it"), "{}", view.message);
        let l = latest("1.12.2", "23.5.0", "6.5.5", "23.0.1", "24.0.0");
        let view = firmware_latest(&l, "now");
        assert_eq!(view.wanted, Some(Hos(23, 0, 1)));
        assert_eq!(view.limited_by, Some(Limit::Hekate));
        assert_eq!(view.recommended, Some(Hos(23, 0, 1)));
        assert!(
            view.message.contains("Hekate supports only up to 23.0.1"),
            "{}",
            view.message
        );
        let mut none = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        none.official = None;
        assert!(
            firmware_latest(&none, "now")
                .message
                .contains("not known yet")
        );
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["wanted"], "23.0.1");
        assert_eq!(json["limited_by"], "hekate");
    }

    /// Homebrew lives on the memory card's own files: what a card says about its apps never depends on its emuMMC, whichever kind it keeps (or none), and a
    /// card with Switch files and no emuMMC partition is a Switch card the screens may work on.
    #[test]
    fn homebrew_is_read_from_the_cards_files_whatever_its_emummc_is() {
        let apps = [
            "switch/Checkpoint/Checkpoint.nro",
            "switch/Goldleaf/Goldleaf.nro",
            "switch/daybreak.nro",
        ];
        let mut seen = Vec::new();
        for (name, emummc_files) in [("none", false), ("files", true), ("broken", true)] {
            let root = temp(&format!("homebrew-{name}"));
            old_card(&root);
            for app in apps {
                write(&root, app, b"not a real app file");
            }
            if emummc_files {
                write(
                    &root,
                    "emuMMC/emummc.ini",
                    b"[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nnintendo_path=emuMMC/SD00/Nintendo\n",
                );
                write(&root, "emuMMC/SD00/file_based", b"");
                // The set of the "files" card is whole; the "broken" one has no parts at all.
                if name == "files" {
                    write(&root, "emuMMC/SD00/eMMC/BOOT0", &vec![0u8; 4 << 20]);
                    write(&root, "emuMMC/SD00/eMMC/BOOT1", &vec![0u8; 4 << 20]);
                    write(&root, "emuMMC/SD00/eMMC/00", &vec![0u8; 4096]);
                } else {
                    write(&root, "emuMMC/SD00/eMMC/readme", b"x");
                }
            }
            // The card listing sees no emuMMC partition on any of them (role `other`).
            let mut cards = [card("other", Some("SWITCH2"), Some(&root), false)];
            crate::core::cards::fill_roles(&mut cards);
            assert_eq!(cards[0].role, "switch_card", "{name}");
            let scan = scan_card_apps(&cards[0], &mut |_| {});
            let mut found: Vec<String> = scan.files.iter().map(|f| f.path.clone()).collect();
            found.sort();
            seen.push(found);
            let status = care_card(&cards[0], "now");
            assert_eq!(status.kind, "switch_card", "{name}");
            assert!(status.readable, "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
        assert_eq!(seen[0].len(), 3, "{seen:?}");
        assert!(
            seen.iter().all(|s| s == &seen[0]),
            "the apps found depend on the emuMMC: {seen:?}"
        );
    }

    /// SWITCH2 on 2026-12-02 (read-only): Hekate's own payload copies say 6.5.5 (Hekate saved itself there when it was started over RCM), but the
    /// `bootloader/` folder is the 6.3.1 release (Nyx 1.7.0) and an old `hekate_ctcaer_6.3.1.bin` sits in the main folder. The status must be
    /// behind, name the old files, agree with the issues, and become current only when every copy agrees.
    #[test]
    fn hekate_is_behind_when_any_copy_that_matters_is_old_even_if_its_own_payload_is_current() {
        let root = temp("hekate-mixed");
        write(
            &root,
            "atmosphere/package3",
            &package3(0x010c_0200, 0x1705_0000),
        );
        write(&root, "bootloader/update.bin", &hekate(6, 5, 5));
        write(&root, "atmosphere/reboot_payload.bin", &hekate(6, 5, 5));
        write(&root, "hekate_ctcaer_6.3.1.bin", &hekate(6, 3, 1));
        let mut nyx = vec![0u8; 0x200];
        nyx[0x9c..0xa0].copy_from_slice(b"1700");
        write(&root, "bootloader/sys/nyx.bin", &nyx);
        write(&root, "hbmenu.nro", b"x");
        let mut l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        l.hekate.as_mut().unwrap().nyx = Some(Hos(1, 9, 5));
        let c = card("other", Some("SWITCH2"), Some(&root), false);
        let status = card_status(&c, "now", &l, &DeepRead::default());
        let hek = &status.start_up.hekate;
        assert_eq!(hek.status, "behind");
        assert_eq!(
            hek.installed,
            Some(Hos(6, 3, 1)),
            "what the card's Hekate really is"
        );
        assert_eq!(hek.latest, Some(Hos(6, 5, 5)));
        let set = hek.set.as_ref().unwrap();
        assert_eq!(set.state, "behind");
        assert_eq!(
            set.old.iter().map(|o| o.path.as_str()).collect::<Vec<_>>(),
            vec!["bootloader/sys/nyx.bin", "hekate_ctcaer_6.3.1.bin"]
        );
        // The findings say the same thing, once, in plain words: no separate "more than one copy" finding on top.
        let behind = status
            .issues
            .iter()
            .find(|i| i.code == "hekate_behind")
            .expect("the finding");
        assert!(
            behind.what_happened.contains(
                "Nyx (its menu, bootloader/sys/nyx.bin) is 1.7.0 and 1.9.5 is the newest"
            )
        );
        assert!(
            behind
                .what_happened
                .contains("hekate_ctcaer_6.3.1.bin is an old copy of Hekate (6.3.1)")
        );
        assert!(!codes(&status).contains(&"hekate_stale_payloads"));
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["start_up"]["hekate"]["set"]["old"][0]["part"], "menu");
        assert_eq!(json["start_up"]["hekate"]["set"]["proof"], "versions");
        // The same card with every copy brought to the newest release is current, with no finding.
        write(&root, "bootloader/sys/nyx.bin", &{
            let mut n = vec![0u8; 0x200];
            n[0x9c..0xa0].copy_from_slice(b"1950");
            n
        });
        std::fs::remove_file(root.join("hekate_ctcaer_6.3.1.bin")).unwrap();
        write(&root, "hekate_ctcaer_6.5.5.bin", &hekate(6, 5, 5));
        let status = card_status(&c, "now", &l, &DeepRead::default());
        assert_eq!(status.start_up.hekate.status, "current");
        assert_eq!(status.start_up.hekate.installed, Some(Hos(6, 5, 5)));
        assert!(
            !codes(&status).contains(&"hekate_behind")
                && !codes(&status).contains(&"hekate_stale_payloads")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// The one thing the payload Hekate starts from cannot tell: Nyx alone is old while every payload says the newest version.
    #[test]
    fn an_old_nyx_alone_makes_hekate_behind_and_the_older_than_all_copy_defines_what_it_supports() {
        let root = temp("hekate-nyx");
        write(
            &root,
            "atmosphere/package3",
            &package3(0x010c_0200, 0x1705_0000),
        );
        write(&root, "bootloader/update.bin", &hekate(6, 5, 5));
        let mut nyx = vec![0u8; 0x200];
        nyx[0x9c..0xa0].copy_from_slice(b"1840");
        write(&root, "bootloader/sys/nyx.bin", &nyx);
        let mut l = latest("1.12.2", "23.5.0", "6.5.5", "23.5.0", "23.5.0");
        l.hekate.as_mut().unwrap().nyx = Some(Hos(1, 9, 5));
        let c = card("other", Some("SWITCH2"), Some(&root), false);
        let status = card_status(&c, "now", &l, &DeepRead::default());
        assert_eq!(status.start_up.hekate.status, "behind");
        assert_eq!(status.start_up.hekate.installed, Some(Hos(6, 5, 5)));
        let behind = status
            .issues
            .iter()
            .find(|i| i.code == "hekate_behind")
            .unwrap();
        assert!(
            behind.what_happened.contains("Nyx (its menu"),
            "{}",
            behind.what_happened
        );
        // Offline (no newest release): nothing is claimed, the row says it cannot compare.
        l.hekate = None;
        let status = card_status(&c, "now", &l, &DeepRead::default());
        assert_eq!(status.start_up.hekate.status, "latest_unknown");
        assert_eq!(
            status.start_up.hekate.set.as_ref().unwrap().state,
            "not_checked"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
