// ./src-tauri/src/core/preflight.rs
//! Read-only Switch SD card preflight: tells a blank card from a working CFW card and reports
//! what is missing, risky or stale. Operational Notes: nothing in this module writes to the
//! scanned root (only metadata, directory listings and small INI reads), and volume facts come
//! from an injected `VolumeProbe`, so tests run against throwaway fake disks and never touch a
//! real card. A fake disk can also be flagged for the GUI/CLI with a `.fake-sd.json` marker.
use super::hosts::hosts_content_status;
use super::ini_parser::SwitchIni;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;
const FAKE_MARKER: &str = ".fake-sd.json";

/// Entries every OS drops on removable media that do not make a card "used".
const IGNORED_ROOT_ENTRIES: [&str; 14] = [
    "system volume information",
    "$recycle.bin",
    ".trashes",
    ".fseventsd",
    ".spotlight-v100",
    ".temporaryitems",
    ".documentrevisions-v100",
    "lost+found",
    "found.000",
    "desktop.ini",
    ".ds_store",
    "thumbs.db",
    FAKE_MARKER,
    // The marker of a generated lab card (`labfake::MARKER`, lower case): a lab card with nothing else on it is a blank card.
    "lab-fake-card.txt",
];

/// True for a root entry every operating system or file system checker drops on a card, which does not make a
/// card "used" (`name_lower` is the entry's name in lower case).
pub fn is_ignored_root_entry(name_lower: &str) -> bool {
    IGNORED_ROOT_ENTRIES.contains(&name_lower)
        || name_lower.starts_with(".trash")
        || (name_lower.starts_with("fsck") && name_lower.ends_with(".rec"))
}

const HOST_DOMAINS: [&str; 3] = [
    "conntest.nintendowifi.net",
    "receive-lp1.dg.srv.nintendo.net",
    "receive-lp1.erpt.srv.nintendo.net",
];

#[derive(Debug, Clone, Default, Serialize)]
pub struct VolumeInfo {
    pub fs_type: Option<String>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// FAT allocation unit (cluster) size when the platform can report it.
    pub cluster_bytes: Option<u64>,
    /// True when the numbers come from a `.fake-sd.json` marker instead of the OS.
    pub simulated: bool,
}

pub trait VolumeProbe {
    fn probe(&self, root: &Path) -> VolumeInfo;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Pass,
    Info,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    Unreadable,
    Virgin,
    NonSwitchContent,
    SwitchSetup,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub id: String,
    pub category: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub pass: usize,
    pub info: usize,
    pub warn: usize,
    pub fail: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreflightReport {
    pub root: String,
    /// Always true: the scan never modifies the card.
    pub read_only: bool,
    pub state: CardState,
    pub volume: VolumeInfo,
    pub hekate_version: Option<String>,
    pub summary: Summary,
    pub findings: Vec<Finding>,
    pub next_steps: Vec<String>,
}

#[derive(Default)]
struct Collector {
    findings: Vec<Finding>,
}

impl Collector {
    fn add(
        &mut self,
        id: &str,
        category: &str,
        severity: Severity,
        title: &str,
        detail: impl Into<String>,
        fix: Option<&str>,
    ) {
        self.findings.push(Finding {
            id: id.to_string(),
            category: category.to_string(),
            severity,
            title: title.to_string(),
            detail: detail.into(),
            fix: fix.map(str::to_string),
        });
    }
}

pub fn run_preflight(root: &Path, probe: &dyn VolumeProbe) -> PreflightReport {
    let mut out = Collector::default();
    let volume = probe.probe(root);

    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect::<Vec<_>>(),
        Err(error) => {
            out.add(
                "root.unreadable",
                "card",
                Severity::Fail,
                "SD card folder cannot be read",
                format!("{}: {error}", root.display()),
                Some("Reinsert the card, check the SD Target path in Settings, then scan again."),
            );
            return finish(root, CardState::Unreadable, volume, None, out, Vec::new());
        }
    };

    check_volume(&mut out, &volume);

    let lowered: Vec<String> = entries.iter().map(|name| name.to_lowercase()).collect();
    let meaningful: Vec<&String> = lowered
        .iter()
        .filter(|name| !is_ignored_root_entry(name))
        .collect();
    let switch_markers = [
        "atmosphere",
        "bootloader",
        "switch",
        "nintendo",
        "emummc",
        "sxos",
        "boot.dat",
        "hbmenu.nro",
    ];
    let is_switch = meaningful
        .iter()
        .any(|name| switch_markers.contains(&name.as_str()));

    let state = if is_switch {
        CardState::SwitchSetup
    } else if meaningful.is_empty() {
        CardState::Virgin
    } else {
        CardState::NonSwitchContent
    };

    let mut hekate_version = None;
    let mut next_steps = Vec::new();
    match state {
        CardState::Virgin => {
            out.add(
                "card.virgin",
                "card",
                Severity::Info,
                "Blank card: ready to be prepared",
                "No Switch files were found. A fresh card needs the CFW stack installed before first use.",
                None,
            );
            next_steps = virgin_steps();
        }
        CardState::NonSwitchContent => {
            out.add(
                "card.other_content",
                "card",
                Severity::Warn,
                "Card holds files but no Switch setup",
                format!("{} unrelated item(s) in the card root.", meaningful.len()),
                Some("Move personal files elsewhere, or use a dedicated card, before installing Atmosphere and Hekate."),
            );
            next_steps = virgin_steps();
        }
        CardState::SwitchSetup => {
            hekate_version = check_hekate(&mut out, root, &entries);
            check_atmosphere(&mut out, root);
            check_boot_entries(&mut out, root);
            check_exosphere(&mut out, root);
            check_hosts(&mut out, root);
            check_stale(&mut out, root, &lowered);
            check_patching(&mut out, root);
            check_themes(&mut out, root);
            check_overlays(&mut out, root);
            check_emummc(&mut out, root);
            check_backups_and_keys(&mut out, root);
            out.add(
                "card.archive_bit",
                "card",
                Severity::Info,
                "Archive-bit problems are not checked here",
                "Copying Switch folders from a PC can set the FAT archive bit, which makes saves or emuMMC unreadable.",
                Some("If content vanishes after copying files, use Hekate > Tools > Archive Bit > Fix Archive Bit."),
            );
            next_steps = maintenance_steps(&out.findings);
        }
        CardState::Unreadable => {}
    }

    finish(root, state, volume, hekate_version, out, next_steps)
}

fn finish(
    root: &Path,
    state: CardState,
    volume: VolumeInfo,
    hekate_version: Option<String>,
    out: Collector,
    next_steps: Vec<String>,
) -> PreflightReport {
    let mut findings = out.findings;
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
    let mut summary = Summary::default();
    for finding in &findings {
        match finding.severity {
            Severity::Pass => summary.pass += 1,
            Severity::Info => summary.info += 1,
            Severity::Warn => summary.warn += 1,
            Severity::Fail => summary.fail += 1,
        }
    }
    PreflightReport {
        root: root.display().to_string(),
        read_only: true,
        state,
        volume,
        hekate_version,
        summary,
        findings,
        next_steps,
    }
}

fn virgin_steps() -> Vec<String> {
    [
        "Format the card as FAT32 (safest, required for some older firmware) with 32 KB clusters; exFAT only works if your console has the exFAT driver.",
        "Run Updates > Install All to place Atmosphere, Hekate and the recommended homebrew on the card.",
        "Boot Hekate through your RCM loader, then use Tools > Backup eMMC (BOOT0/BOOT1 and RAW GPP) before the first CFW boot.",
        "Create an emuMMC from Hekate so day-to-day CFW use never touches sysMMC.",
        "Run Lockpick_RCM to dump prod.keys; keep that file private.",
        "Copy exosphere.ini to the SD root and review hosts files (Configs tab), then run this preflight again.",
    ]
    .map(str::to_string)
    .to_vec()
}

fn maintenance_steps(findings: &[Finding]) -> Vec<String> {
    let mut steps: Vec<String> = findings
        .iter()
        .filter(|finding| finding.severity >= Severity::Warn)
        .filter_map(|finding| finding.fix.clone())
        .collect();
    let mut seen = std::collections::HashSet::new();
    steps.retain(|step| seen.insert(step.clone()));
    if steps.is_empty() {
        steps.push(
            "Nothing to fix. Re-run this preflight after every update or card change.".to_string(),
        );
    }
    steps
}

fn check_volume(out: &mut Collector, volume: &VolumeInfo) {
    if volume.simulated {
        out.add(
            "volume.simulated",
            "volume",
            Severity::Info,
            "Simulated volume",
            "Volume details come from a .fake-sd.json marker, so this is a test disk, not a real card.",
            None,
        );
    }
    match volume.fs_type.as_deref().map(str::to_lowercase).as_deref() {
        Some("fat32" | "vfat" | "msdos" | "fat") => out.add(
            "volume.fs",
            "volume",
            Severity::Pass,
            "FAT32 filesystem",
            "FAT32 is the most compatible format for Atmosphere, Hekate and older firmware.",
            None,
        ),
        Some("exfat") => out.add(
            "volume.fs",
            "volume",
            Severity::Warn,
            "exFAT filesystem",
            "exFAT works only when the console's firmware ships its exFAT driver; on older firmware the card can show as unformatted.",
            Some("Prefer FAT32 (32 KB clusters) unless you need single files over 4 GiB and your firmware supports exFAT."),
        ),
        Some("fat16") => out.add(
            "volume.fs",
            "volume",
            Severity::Fail,
            "FAT16 filesystem",
            "FAT16 cannot hold a modern Switch setup.",
            Some("Back up the card, then reformat it as FAT32."),
        ),
        Some(other) => out.add(
            "volume.fs",
            "volume",
            Severity::Fail,
            "Filesystem the Switch cannot read",
            format!("Detected '{other}'. The console reads only FAT32 and exFAT."),
            Some("Back up the card, then reformat it as FAT32."),
        ),
        None => out.add(
            "volume.fs",
            "volume",
            Severity::Info,
            "Filesystem could not be detected",
            "The OS did not report a filesystem for this path.",
            Some("Confirm in your OS disk tool that the card is FAT32 (or exFAT)."),
        ),
    }

    match volume.free_bytes {
        Some(free) if free < 256 * MIB => out.add(
            "volume.space",
            "volume",
            Severity::Fail,
            "Almost no free space",
            format!("{} free.", format_size(free)),
            Some("Free up space before installing or updating anything."),
        ),
        Some(free) if free < GIB => out.add(
            "volume.space",
            "volume",
            Severity::Warn,
            "Low free space",
            format!(
                "{} free; an Atmosphere update alone can need several hundred MiB while staging.",
                format_size(free)
            ),
            Some("Free up at least 1 GiB before updating."),
        ),
        Some(free) => out.add(
            "volume.space",
            "volume",
            Severity::Pass,
            "Enough free space",
            format!("{} free.", format_size(free)),
            None,
        ),
        None => {}
    }

    if let (Some(total), Some(free)) = (volume.total_bytes, volume.free_bytes)
        && total > 0
        && free < total / 10
    {
        out.add(
            "volume.fill",
            "volume",
            Severity::Warn,
            "Card is more than 90% full",
            format!(
                "{} free of {}. FAT volumes slow down and fragment as they fill, and updates need staging room.",
                format_size(free),
                format_size(total)
            ),
            Some("Free about 10% of the card (archive or move games and old dumps) before large updates."),
        );
    }
    match volume.cluster_bytes {
        Some(bytes) if (16 * 1024..=32 * 1024).contains(&bytes) => out.add(
            "volume.cluster",
            "volume",
            Severity::Pass,
            "Cluster size suits the Switch",
            format!("{} KiB clusters (Hekate's own formatter uses 32 KiB).", bytes / 1024),
            None,
        ),
        Some(bytes) if bytes > 32 * 1024 => out.add(
            "volume.cluster",
            "volume",
            Severity::Info,
            "Larger than usual clusters",
            format!(
                "{} KiB clusters work, but many small files (configs, themes, saves) waste space; Hekate formats with 32 KiB.",
                bytes / 1024
            ),
            None,
        ),
        Some(bytes) => out.add(
            "volume.cluster",
            "volume",
            Severity::Warn,
            "Small clusters slow large game files",
            format!("{} KiB clusters; 32 KiB is the usual choice for Switch cards.", bytes / 1024),
            Some("When you next reformat, use a 32 KiB cluster size (Hekate's partition manager does this)."),
        ),
        None => {}
    }

    if let Some(total) = volume.total_bytes {
        let severity = if total < 8 * GIB {
            Severity::Warn
        } else {
            Severity::Pass
        };
        out.add(
            "volume.capacity",
            "volume",
            severity,
            "Card capacity",
            format!(
                "{} reported. A preflight cannot prove the card is genuine; use a full-capacity write test (h2testw or f3) on new cards.",
                format_size(total)
            ),
            None,
        );
    }
}

fn check_hekate(out: &mut Collector, root: &Path, entries: &[String]) -> Option<String> {
    let mut payloads: Vec<String> = entries
        .iter()
        .filter(|name| {
            let lower = name.to_lowercase();
            lower.starts_with("hekate_ctcaer_") && lower.ends_with(".bin")
        })
        .cloned()
        .collect();
    payloads.sort();
    let version = payloads.last().map(|name| {
        name.trim_start_matches("hekate_ctcaer_")
            .trim_end_matches(".bin")
            .to_string()
    });
    if payloads.len() > 1 {
        out.add(
            "hekate.stale_payloads",
            "hekate",
            Severity::Warn,
            "Several Hekate payloads in the card root",
            format!(
                "Found: {}. Old copies are left over from earlier updates.",
                payloads.join(", ")
            ),
            Some("Keep only the newest hekate_ctcaer_*.bin in the card root."),
        );
    }

    if root.join("bootloader").is_dir() {
        let missing: Vec<&str> = ["bootloader/update.bin", "bootloader/sys/nyx.bin"]
            .into_iter()
            .filter(|path| !root.join(path).is_file())
            .collect();
        if missing.is_empty() {
            out.add(
                "hekate.files",
                "hekate",
                Severity::Pass,
                "Hekate core files present",
                version.as_deref().map_or_else(
                    || "Version unknown.".to_string(),
                    |v| format!("Version {v} (from the root payload name)."),
                ),
                None,
            );
        } else {
            out.add(
                "hekate.files",
                "hekate",
                Severity::Warn,
                "Hekate files are incomplete",
                format!("Missing: {}.", missing.join(", ")),
                Some("Reinstall Hekate from Updates so the bootloader folder is complete."),
            );
        }
    }
    version
}

fn check_atmosphere(out: &mut Collector, root: &Path) {
    if !root.join("atmosphere").is_dir() {
        return;
    }
    if root.join("atmosphere/package3").is_file() {
        out.add(
            "atmosphere.package3",
            "atmosphere",
            Severity::Pass,
            "Atmosphere package3 present",
            "The installed Atmosphere version cannot be read from the card; compare it with the Updates tab.",
            None,
        );
    } else {
        out.add(
            "atmosphere.package3",
            "atmosphere",
            Severity::Fail,
            "Atmosphere is installed without package3",
            "Hekate and Fusee cannot launch CFW without atmosphere/package3.",
            Some("Reinstall Atmosphere from Updates."),
        );
    }
}

/// Reads one INI value if the key is set (not commented out).
fn ini_value(ini: &SwitchIni, section: &str, key: &str) -> Option<String> {
    ini.get_value(section, key)
        .filter(|entry| entry.enabled)
        .map(|entry| entry.value.trim().to_string())
}

fn check_boot_entries(out: &mut Collector, root: &Path) {
    let ipl = root.join("bootloader/hekate_ipl.ini");
    if !root.join("bootloader").is_dir() {
        return;
    }
    if !ipl.is_file() {
        out.add(
            "hekate.ipl_missing",
            "hekate",
            Severity::Warn,
            "No hekate_ipl.ini",
            "Hekate will show an empty Launch menu until boot entries exist.",
            Some("Create hekate_ipl.ini from Configs > Hekate Boot Config."),
        );
        return;
    }
    let Ok(ini) = SwitchIni::parse(&ipl) else {
        out.add(
            "hekate.ipl_unreadable",
            "hekate",
            Severity::Warn,
            "hekate_ipl.ini could not be read",
            "The file is not valid text.",
            Some("Open it in Configs > Raw editor and repair or recreate it."),
        );
        return;
    };

    let mut entries = 0usize;
    let mut broken = Vec::new();
    let mut deprecated: Vec<String> = Vec::new();
    for section in &ini.sections_order {
        if section.eq_ignore_ascii_case("config") {
            continue;
        }
        entries += 1;
        for key in ["pkg3", "fss0", "payload"] {
            if key == "fss0"
                && ini_value(&ini, section, key).is_some()
                && ini_value(&ini, section, "pkg3").is_none()
            {
                deprecated.push(section.clone());
            }
            if let Some(path) = ini_value(&ini, section, key) {
                let relative = path.replace('\\', "/");
                if !root.join(relative.trim_start_matches('/')).is_file() {
                    broken.push(format!("[{section}] {key} -> {path}"));
                }
            }
        }
    }
    if !deprecated.is_empty() {
        out.add(
            "hekate.fss0_deprecated",
            "hekate",
            Severity::Warn,
            "Boot entries still use the deprecated fss0 key",
            format!(
                "Hekate now calls this key pkg3; fss0 is marked deprecated. Entries: {}.",
                deprecated.join(", ")
            ),
            Some("Rename fss0 to pkg3 in those entries (the Configs tab's Enforce defaults, or any update, does it for you)."),
        );
    }
    if entries == 0 {
        out.add(
            "hekate.no_entries",
            "hekate",
            Severity::Warn,
            "hekate_ipl.ini has no boot entries",
            "Only the [config] block was found.",
            Some("Add a CFW entry (Configs > Hekate Boot Config > Enforce defaults)."),
        );
    } else if broken.is_empty() {
        out.add(
            "hekate.entries",
            "hekate",
            Severity::Pass,
            "Boot entries point to existing files",
            format!(
                "{entries} boot entr{} checked.",
                if entries == 1 { "y" } else { "ies" }
            ),
            None,
        );
    } else {
        out.add(
            "hekate.entries",
            "hekate",
            Severity::Fail,
            "Boot entries point to missing files",
            broken.join("; "),
            Some("Reinstall Atmosphere/Hekate or correct the paths in hekate_ipl.ini."),
        );
    }
}

fn check_exosphere(out: &mut Collector, root: &Path) {
    if !root.join("atmosphere").is_dir() {
        return;
    }
    let root_ini = root.join("exosphere.ini");
    let misplaced = root.join("atmosphere/exosphere.ini");
    if misplaced.is_file() {
        out.add(
            "exosphere.misplaced",
            "atmosphere",
            Severity::Warn,
            "exosphere.ini is in the wrong folder",
            "Atmosphere only reads exosphere.ini from the card root, so atmosphere/exosphere.ini is ignored.",
            Some("Move atmosphere/exosphere.ini to the SD root (merge it with any existing one)."),
        );
    }
    if let Ok(ini) = SwitchIni::parse(&root_ini) {
        if ini_value(&ini, "exosphere", "blank_prodinfo_sysmmc").as_deref() == Some("1") {
            out.add(
                "exosphere.blank_sysmmc",
                "atmosphere",
                Severity::Info,
                "PRODINFO blanking is on for sysMMC",
                "The console presents dummy identity data, so Nintendo online services will not work on sysMMC.",
                None,
            );
        } else {
            out.add(
                "exosphere.present",
                "atmosphere",
                Severity::Pass,
                "exosphere.ini found in the card root",
                "",
                None,
            );
        }
    } else if !misplaced.is_file() {
        out.add(
            "exosphere.absent",
            "atmosphere",
            Severity::Info,
            "No exosphere.ini",
            "Atmosphere runs with built-in defaults. Create one only if you want to change debug or PRODINFO behaviour.",
            None,
        );
    }
}

fn check_hosts(out: &mut Collector, root: &Path) {
    if !root.join("atmosphere").is_dir() {
        return;
    }
    let domains: Vec<String> = HOST_DOMAINS.iter().map(ToString::to_string).collect();
    let defaults_enabled = dns_defaults_enabled(root);
    for (label, file) in [("sysMMC/default", "default.txt"), ("emuMMC", "emummc.txt")] {
        let path = root.join("atmosphere/hosts").join(file);
        match std::fs::read_to_string(&path) {
            Ok(content) if hosts_content_status(&content, &domains) == "blocked" => out.add(
                &format!("hosts.{file}"),
                "network",
                Severity::Pass,
                &format!("{label} hosts file blocks Nintendo servers"),
                "",
                None,
            ),
            Ok(_) => out.add(
                &format!("hosts.{file}"),
                "network",
                Severity::Warn,
                &format!("{label} hosts file does not cover Nintendo hosts"),
                "The checked Nintendo telemetry hosts are not matched by any entry.",
                Some("Replace it with the managed rules from Configs > DNS Hosts."),
            ),
            Err(_) if defaults_enabled => out.add(
                &format!("hosts.{file}"),
                "network",
                Severity::Info,
                &format!("No {label} hosts file"),
                "Atmosphere's built-in default blocklist still applies.",
                None,
            ),
            Err(_) => out.add(
                &format!("hosts.{file}"),
                "network",
                Severity::Warn,
                &format!("No {label} hosts file and defaults are off"),
                "DNS-MITM defaults are disabled in system_settings.ini, so nothing blocks Nintendo servers.",
                Some("Create the hosts file from Configs > DNS Hosts or re-enable add_defaults_to_dns_hosts."),
            ),
        }
    }
}

/// True unless system_settings.ini explicitly turns DNS-MITM or its default list off.
fn dns_defaults_enabled(root: &Path) -> bool {
    let Ok(ini) = SwitchIni::parse(root.join("atmosphere/config/system_settings.ini")) else {
        return true;
    };
    let off = |key: &str| {
        ini_value(&ini, "atmosphere", key)
            .is_some_and(|value| matches!(value.as_str(), "0" | "0x0" | "0x00"))
    };
    !(off("enable_dns_mitm") || off("add_defaults_to_dns_hosts"))
}

fn check_stale(out: &mut Collector, root: &Path, lowered_root: &[String]) {
    let mut legacy = Vec::new();
    for path in [
        "sept",
        "atmosphere/fusee-secondary.bin",
        "atmosphere/fusee-primary.bin",
    ] {
        if root.join(path).exists() {
            legacy.push(path);
        }
    }
    if !legacy.is_empty() {
        out.add(
            "stale.legacy_atmosphere",
            "stale",
            Severity::Warn,
            "Files from Atmosphere before 1.0",
            format!(
                "Found: {}. Modern releases do not use them.",
                legacy.join(", ")
            ),
            Some("Delete the legacy Atmosphere files listed in this finding."),
        );
    }

    let sx_boot = lowered_root.iter().any(|name| name == "boot.dat");
    let sx_dir = lowered_root.iter().any(|name| name == "sxos");
    if sx_boot || sx_dir {
        out.add(
            "stale.sxos",
            "stale",
            Severity::Info,
            "SX OS leftovers",
            "boot.dat or an sxos folder is present. They are harmless for Atmosphere, but boot.dat is what SX loaders launch.",
            None,
        );
    }

    let contents = root.join("atmosphere/contents");
    let mut broken = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&contents) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().to_string();
            let is_title_id = name.len() == 16 && name.chars().all(|c| c.is_ascii_hexdigit());
            let path = entry.path();
            if is_title_id
                && path.join("flags/boot2.flag").is_file()
                && !path.join("exefs.nsp").is_file()
            {
                broken.push(name);
            }
        }
    }
    broken.sort();
    if !broken.is_empty() {
        out.add(
            "stale.broken_sysmodule",
            "stale",
            Severity::Warn,
            "Sysmodule folders without a program",
            format!(
                "{} set to auto-start but have no exefs.nsp (an interrupted or partial uninstall): {}.",
                broken.len(),
                broken.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            ),
            Some("Reinstall the sysmodule or delete its folder from atmosphere/contents."),
        );
    }
}

fn check_patching(out: &mut Collector, root: &Path) {
    if !root.join("atmosphere").is_dir() {
        return;
    }
    let sys_patch = root
        .join("atmosphere/contents")
        .join("420000000000000B")
        .is_dir();
    // The one reading of "static signature patches": only the known signature folders and bootloader/patches.ini (`cardfacts`); the person's
    // own patches in the same parents (Bluetooth, HID, SaltyNX, ...) are not signature patches.
    let found = super::cardfacts::read_sigpatches(root);
    let static_patches = found.static_patches;
    let fix = format!(
        "Keep sys-patch (it adapts on its own) and remove only the old signature patches ({}). Your own patches in the same folders stay.",
        found.describe()
    );
    match (sys_patch, static_patches) {
        (true, true) => out.add(
            "patching.double",
            "patching",
            Severity::Warn,
            "sys-patch and static sigpatches are both installed",
            "Two patching methods can conflict or hide which one is active after a firmware or Atmosphere update.",
            Some(fix.as_str()),
        ),
        (true, false) => out.add(
            "patching.sys_patch",
            "patching",
            Severity::Pass,
            "sys-patch is installed",
            "Signature patches are applied at boot, so they follow firmware updates.",
            None,
        ),
        (false, true) => out.add(
            "patching.static",
            "patching",
            Severity::Info,
            "Static sigpatches installed",
            "Static patches must match both your Atmosphere and firmware versions after every update.",
            Some("Consider sys-patch from the Catalog instead of hand-matched sigpatches."),
        ),
        (false, false) => out.add(
            "patching.none",
            "patching",
            Severity::Info,
            "No signature patching found",
            "Installed NSPs will not launch. Legitimate cartridges and homebrew are unaffected.",
            Some("Only if you install NSPs: add sys-patch from the Catalog."),
        ),
    }
}

/// Reads `emuMMC/emummc.ini` and checks that what it points at exists.
fn check_emummc_config(out: &mut Collector, root: &Path) {
    let Ok(ini) = SwitchIni::parse(root.join("emuMMC/emummc.ini")) else {
        return;
    };
    if ini_value(&ini, "emummc", "enabled").as_deref() != Some("1") {
        out.add(
            "emummc.disabled",
            "emummc",
            Severity::Info,
            "emuMMC is configured but disabled",
            "emummc.ini has enabled=0, so entries that force emuMMC cannot boot it.",
            None,
        );
        return;
    }
    let folder = ini_value(&ini, "emummc", "path")
        .unwrap_or_default()
        .replace('\\', "/");
    let partition_based = !folder.is_empty() && root.join(&folder).join("raw_based").is_file();
    let file_based = !folder.is_empty() && root.join(&folder).join("eMMC").is_dir();
    if folder.is_empty() || !root.join(&folder).is_dir() {
        out.add(
            "emummc.config",
            "emummc",
            Severity::Fail,
            "emummc.ini points at a folder that does not exist",
            format!("path={folder:?} is missing from the card."),
            Some("Recreate the emuMMC from Hekate or correct emummc.ini."),
        );
    } else if !partition_based && !file_based {
        out.add(
            "emummc.config",
            "emummc",
            Severity::Fail,
            "emuMMC folder has neither raw_based nor eMMC data",
            format!("{folder} cannot be told apart from an empty folder."),
            Some("Recreate the emuMMC from Hekate."),
        );
    } else {
        let sector = ini_value(&ini, "emummc", "sector").unwrap_or_default();
        out.add(
            "emummc.config",
            "emummc",
            Severity::Pass,
            if partition_based {
                "Partition-based emuMMC is active"
            } else {
                "File-based emuMMC is active"
            },
            if partition_based {
                format!(
                    "{folder} at sector {sector}. The system itself is on a raw partition after the FAT volume, so copying folders does not back it up."
                )
            } else {
                format!("{folder}. The system is stored as files and is included in a full card copy.")
            },
            None,
        );
    }
    if let Some(nintendo) = ini_value(&ini, "emummc", "nintendo_path")
        && !root.join(nintendo.replace('\\', "/")).is_dir()
    {
        out.add(
            "emummc.nintendo_path",
            "emummc",
            Severity::Warn,
            "emuMMC Nintendo folder is missing",
            format!("nintendo_path={nintendo} does not exist, so installed games and saves of the emuMMC are not visible."),
            Some("Restore the folder or fix nintendo_path in emummc.ini."),
        );
    }
}

/// Overlays that Ultrahand lists as "Incompatible on AMS v1.10+" (built before the libnx change).
fn check_overlays(out: &mut Collector, root: &Path) {
    let flagged = super::ovlcheck::flagged_in_sd(root);
    if flagged.is_empty() {
        return;
    }
    out.add(
        "overlays.ams110",
        "overlays",
        Severity::Warn,
        "Overlays Ultrahand marks incompatible with Atmosphere 1.10+",
        format!(
            "{} overlay(s) lack the AMS 1.10 marker and are listed as incompatible: {}.",
            flagged.len(),
            flagged.join(", ")
        ),
        Some("Update them (the catalog's alternate source often has a fixed build), or enable Ultrahand's Force AMS110+ Support if you accept the risk."),
    );
}

/// Home Menu themes break after a firmware update unless something removes or rebuilds them.
fn check_themes(out: &mut Collector, root: &Path) {
    let Ok(entries) = super::contents::inventory(root) else {
        return;
    };
    let themes = entries
        .iter()
        .filter(|e| e.kind == super::contents::ContentKind::AppletMod && !e.quarantined)
        .count();
    if themes == 0 {
        return;
    }
    if super::contents::theme_guard_active(&entries) {
        out.add(
            "themes.guard",
            "themes",
            Severity::Pass,
            "Themes are protected by update detection",
            format!("{themes} Home Menu mod folder(s). The NxThemes update-detection sysmodule removes themes at the first boot after a firmware change."),
            None,
        );
    } else {
        out.add(
            "themes.guard",
            "themes",
            Severity::Warn,
            "Themes installed without update detection",
            format!("{themes} Home Menu mod folder(s). A theme built for an older firmware can crash the Home Menu after a firmware update."),
            Some("Enable the update detection in NX Themes Installer's settings (3.0.x), or quarantine the themes before updating firmware."),
        );
    }
}

fn check_emummc(out: &mut Collector, root: &Path) {
    check_emummc_config(out, root);
    let emummc = root.join("emuMMC");
    let Ok(entries) = std::fs::read_dir(&emummc) else {
        if root.join("atmosphere").is_dir() {
            out.add(
                "emummc.none",
                "emummc",
                Severity::Info,
                "No emuMMC",
                "CFW boots on sysMMC. An emuMMC keeps CFW use separate from the console's stock system.",
                None,
            );
        }
        return;
    };
    let mut names = Vec::new();
    let mut incomplete = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let emmc = path.join("eMMC");
        if emmc.is_dir() {
            let has = |file: &str| {
                std::fs::read_dir(&emmc).is_ok_and(|files| {
                    files
                        .filter_map(Result::ok)
                        .any(|f| f.file_name().to_string_lossy().eq_ignore_ascii_case(file))
                })
            };
            if !(has("boot0") && has("boot1") && has("00")) {
                incomplete.push(name.clone());
            }
        }
        names.push(name);
    }
    names.sort();
    if names.is_empty() {
        out.add(
            "emummc.empty",
            "emummc",
            Severity::Warn,
            "emuMMC folder is empty",
            "A folder named emuMMC exists but holds no emuMMC.",
            Some("Create an emuMMC in Hekate or remove the empty folder."),
        );
    } else if incomplete.is_empty() {
        out.add(
            "emummc.present",
            "emummc",
            Severity::Pass,
            "emuMMC found",
            format!(
                "Entries: {}. The app never modifies or deletes emuMMC data.",
                names.join(", ")
            ),
            None,
        );
    } else {
        out.add(
            "emummc.incomplete",
            "emummc",
            Severity::Fail,
            "File-based emuMMC is incomplete",
            format!(
                "{} is missing boot0, boot1 or the first data part.",
                incomplete.join(", ")
            ),
            Some("Recreate the emuMMC from Hekate; do not boot it as it is."),
        );
    }
}

fn find_named_file(root: &Path, needles: &[&str], depth: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if path.is_file() && needles.iter().any(|needle| name.contains(needle)) {
            return true;
        }
        if depth > 0 && path.is_dir() && find_named_file(&path, needles, depth - 1) {
            return true;
        }
    }
    false
}

fn check_backups_and_keys(out: &mut Collector, root: &Path) {
    let nand = find_named_file(
        &root.join("backup"),
        &["boot0", "boot1", "rawnand", "gpp"],
        2,
    );
    if nand {
        out.add(
            "backup.nand",
            "backup",
            Severity::Pass,
            "NAND backup found",
            "A BOOT0/BOOT1/RAW NAND backup exists under backup/. Copy it off the card as well.",
            None,
        );
    } else {
        out.add(
            "backup.nand",
            "backup",
            Severity::Warn,
            "No NAND backup on the card",
            "Without BOOT0/BOOT1 and a NAND backup, a failed update or corrupted sysMMC may be unrecoverable.",
            Some("In Hekate: Tools > Backup eMMC > BOOT0 & BOOT1 and RAW GPP, then copy backup/ to your PC."),
        );
    }

    let prodinfo = find_named_file(
        &root.join("atmosphere/automatic_backups"),
        &["prodinfo", "cal0"],
        1,
    ) || find_named_file(&root.join("backup"), &["prodinfo", "cal0"], 2);
    if prodinfo {
        out.add(
            "backup.prodinfo",
            "backup",
            Severity::Pass,
            "PRODINFO (calibration) backup found",
            "This is your console's unique calibration data; keep a copy off the card.",
            None,
        );
    } else {
        out.add(
            "backup.prodinfo",
            "backup",
            Severity::Warn,
            "No PRODINFO backup found",
            "PRODINFO holds console-unique calibration and cannot be recreated if lost.",
            Some("Boot Atmosphere once so it writes atmosphere/automatic_backups, or back up PRODINFO from Hekate, then store a copy off the card."),
        );
    }

    if root.join("switch/prod.keys").is_file() {
        out.add(
            "keys.prod",
            "backup",
            Severity::Info,
            "prod.keys is on the card",
            "These keys are console-unique. Do not upload, share or zip the card with them.",
            None,
        );
    } else {
        out.add(
            "keys.prod",
            "backup",
            Severity::Info,
            "No prod.keys",
            "Dump keys with Lockpick_RCM if you use NAND or title-management tools.",
            None,
        );
    }
}

fn format_size(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.1} GiB", bytes as f64 / GIB as f64)
    } else {
        format!("{} MiB", bytes / MIB)
    }
}

/// The real probe. A `.fake-sd.json` marker in the root short-circuits it for test disks.
pub struct SystemProbe;

impl VolumeProbe for SystemProbe {
    fn probe(&self, root: &Path) -> VolumeInfo {
        if let Some(fake) = read_fake_marker(root) {
            return fake;
        }
        platform_probe(root)
    }
}

fn read_fake_marker(root: &Path) -> Option<VolumeInfo> {
    let text = std::fs::read_to_string(root.join(FAKE_MARKER)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let gib = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .map(|v| (v * GIB as f64) as u64)
    };
    Some(VolumeInfo {
        fs_type: value
            .get("fs_type")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        total_bytes: gib("total_gb"),
        free_bytes: gib("free_gb"),
        cluster_bytes: value
            .get("cluster_kb")
            .and_then(serde_json::Value::as_u64)
            .map(|kb| kb * 1024),
        simulated: true,
    })
}

#[cfg(unix)]
fn platform_probe(root: &Path) -> VolumeInfo {
    let mut info = VolumeInfo::default();
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    if let Ok(output) = Command::new("df").arg("-Pk").arg(&canonical).output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(line) = text.lines().nth(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 4 {
                info.total_bytes = fields[1].parse::<u64>().ok().map(|k| k * 1024);
                info.free_bytes = fields[3].parse::<u64>().ok().map(|k| k * 1024);
            }
        }
    }
    info.fs_type = unix_fs_type(&canonical);
    info.cluster_bytes = Command::new("stat")
        .args(["-f", "-c", "%S"])
        .arg(&canonical)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8_lossy(&output.stdout).trim().parse().ok());
    info
}

/// Finds the filesystem type of the longest mount point that contains `path`.
#[cfg(unix)]
fn unix_fs_type(path: &Path) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    let mut consider = |mount: &str, fs: &str| {
        let mount = PathBuf::from(mount);
        if path.starts_with(&mount) {
            let depth = mount.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth >= *d) {
                best = Some((depth, fs.to_string()));
            }
        }
    };
    if let Ok(text) = std::fs::read_to_string("/proc/self/mountinfo") {
        for line in text.lines() {
            let Some((left, right)) = line.split_once(" - ") else {
                continue;
            };
            let mount = left.split_whitespace().nth(4).map(unescape_mount);
            let fs = right.split_whitespace().next();
            if let (Some(mount), Some(fs)) = (mount, fs) {
                consider(&mount, fs);
            }
        }
    } else if let Ok(output) = Command::new("mount").output() {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            // macOS: /dev/disk4s1 on /Volumes/SWITCH SD (msdos, local, nodev, ...)
            if let (Some((_, rest)), Some(open)) = (line.split_once(" on "), line.rfind(" (")) {
                let mount = rest.rsplit_once(" (").map_or(rest, |(m, _)| m);
                let fs = line[open + 2..].split([',', ')']).next().unwrap_or("");
                consider(mount, fs);
            }
        }
    }
    best.map(|(_, fs)| fs)
}

#[cfg(unix)]
fn unescape_mount(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\134", "\\")
}

#[cfg(windows)]
fn platform_probe(root: &Path) -> VolumeInfo {
    use std::os::windows::process::CommandExt;
    let mut info = VolumeInfo::default();
    let text = root.to_string_lossy();
    let Some(letter) = text.chars().next().filter(char::is_ascii_alphabetic) else {
        return info;
    };
    let script = format!(
        "Get-Volume -DriveLetter {letter} | Select-Object FileSystem,Size,SizeRemaining | ConvertTo-Json -Compress"
    );
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    command.creation_flags(0x0800_0000);
    if let Ok(output) = command.output()
        && output.status.success()
        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output.stdout)
    {
        info.fs_type = value
            .get("FileSystem")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        info.total_bytes = value.get("Size").and_then(serde_json::Value::as_u64);
        info.free_bytes = value
            .get("SizeRemaining")
            .and_then(serde_json::Value::as_u64);
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct FakeProbe(VolumeInfo);

    impl VolumeProbe for FakeProbe {
        fn probe(&self, _root: &Path) -> VolumeInfo {
            self.0.clone()
        }
    }

    fn volume(fs: &str, total_gb: u64, free_gb: u64) -> FakeProbe {
        FakeProbe(VolumeInfo {
            fs_type: Some(fs.to_string()),
            total_bytes: Some(total_gb * GIB),
            free_bytes: Some(free_gb * GIB),
            cluster_bytes: Some(32 * 1024),
            simulated: false,
        })
    }

    /// A throwaway fake disk in the OS temp folder; removed on drop.
    struct FakeSd(PathBuf);

    impl FakeSd {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "switch-sd-mgr-preflight-{}-{name}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn file(&self, path: &str, content: &str) -> &Self {
            let full = self.0.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
            self
        }
        fn dir(&self, path: &str) -> &Self {
            fs::create_dir_all(self.0.join(path)).unwrap();
            self
        }
        fn healthy(&self) -> &Self {
            let hosts = serde_json::from_str::<serde_json::Value>(include_str!(
                "../../../configs/hosts_config.json"
            ))
            .unwrap();
            self.file("atmosphere/package3", "x")
                .file("hekate_ctcaer_6.5.5.bin", "x")
                .file("bootloader/update.bin", "x")
                .file("bootloader/sys/nyx.bin", "x")
                .file(
                    "bootloader/hekate_ipl.ini",
                    "[config]\nautoboot=0\n\n[CFW]\npkg3=atmosphere/package3\nemummcforce=1\n",
                )
                .file("exosphere.ini", "[exosphere]\ndebugmode=1\n")
                .file(
                    "atmosphere/hosts/default.txt",
                    hosts["hosts_default"]["overrides"]["content"]
                        .as_str()
                        .unwrap(),
                )
                .file(
                    "atmosphere/hosts/emummc.txt",
                    hosts["hosts_emummc"]["overrides"]["content"]
                        .as_str()
                        .unwrap(),
                )
                .file("backup/ABC123/BOOT0", "x")
                .file("atmosphere/automatic_backups/X_PRODINFO.bin", "x")
                .file("atmosphere/contents/420000000000000B/exefs.nsp", "x")
                .file("emuMMC/SD00/eMMC/boot0", "x")
                .file("emuMMC/SD00/eMMC/boot1", "x")
                .file("emuMMC/SD00/eMMC/00", "x")
        }
    }

    impl Drop for FakeSd {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn find<'a>(report: &'a PreflightReport, id: &str) -> &'a Finding {
        report
            .findings
            .iter()
            .find(|finding| finding.id == id)
            .unwrap_or_else(|| panic!("no finding {id}: {:#?}", report.findings))
    }

    #[test]
    fn blank_card_is_virgin_even_with_os_junk_and_gets_setup_steps() {
        let sd = FakeSd::new("virgin");
        sd.dir("System Volume Information").dir(".Trashes");
        let report = run_preflight(&sd.0, &volume("vfat", 64, 63));
        assert_eq!(report.state, CardState::Virgin);
        assert_eq!(report.summary.fail, 0);
        assert!(report.next_steps.len() >= 5);
        assert_eq!(find(&report, "volume.fs").severity, Severity::Pass);
        assert!(report.read_only);
    }

    #[test]
    fn card_with_only_personal_files_is_not_treated_as_blank() {
        let sd = FakeSd::new("photos");
        sd.file("DCIM/photo.jpg", "x");
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(report.state, CardState::NonSwitchContent);
        assert_eq!(find(&report, "card.other_content").severity, Severity::Warn);
    }

    #[test]
    fn healthy_card_has_no_failures_or_warnings() {
        let sd = FakeSd::new("healthy");
        sd.healthy();
        let report = run_preflight(&sd.0, &volume("vfat", 128, 100));
        assert_eq!(report.state, CardState::SwitchSetup);
        assert_eq!(report.hekate_version.as_deref(), Some("6.5.5"));
        let bad: Vec<_> = report
            .findings
            .iter()
            .filter(|finding| finding.severity >= Severity::Warn)
            .collect();
        assert!(bad.is_empty(), "{bad:#?}");
        assert_eq!(find(&report, "patching.sys_patch").severity, Severity::Pass);
        assert_eq!(find(&report, "backup.nand").severity, Severity::Pass);
    }

    #[test]
    fn the_persons_own_exefs_patches_are_not_signature_patches() {
        let sd = FakeSd::new("own-patches");
        sd.healthy();
        sd.file("atmosphere/exefs_patches/bluetooth_patches/a.ips", "x")
            .file("atmosphere/exefs_patches/hid_patches/b.ips", "x")
            .file("atmosphere/exefs_patches/SaltyNX_Fixes/c.ips", "x");
        let report = run_preflight(&sd.0, &volume("vfat", 128, 100));
        assert_eq!(find(&report, "patching.sys_patch").severity, Severity::Pass);
        assert!(report.findings.iter().all(|f| f.id != "patching.double"));
    }

    #[test]
    fn messy_card_reports_each_problem() {
        let sd = FakeSd::new("messy");
        sd.healthy();
        sd.file("hekate_ctcaer_6.4.0.bin", "x")
            .file(
                "bootloader/hekate_ipl.ini",
                "[config]\n\n[Broken]\npkg3=atmosphere/missing_package3\n",
            )
            .file("atmosphere/exosphere.ini", "[exosphere]\n")
            .dir("sept")
            .file("boot.dat", "x")
            .file("atmosphere/contents/0100000000000999/flags/boot2.flag", "")
            .file("atmosphere/exefs_patches/es_patches/x.ips", "x")
            .file("emuMMC/SD01/eMMC/boot0", "x");
        fs::remove_dir_all(sd.0.join("backup")).unwrap();
        fs::remove_dir_all(sd.0.join("atmosphere/automatic_backups")).unwrap();
        let report = run_preflight(&sd.0, &volume("ntfs", 64, 0));

        assert_eq!(find(&report, "volume.fs").severity, Severity::Fail);
        assert_eq!(find(&report, "volume.space").severity, Severity::Fail);
        assert_eq!(
            find(&report, "hekate.stale_payloads").severity,
            Severity::Warn
        );
        assert_eq!(find(&report, "hekate.entries").severity, Severity::Fail);
        assert_eq!(
            find(&report, "exosphere.misplaced").severity,
            Severity::Warn
        );
        assert_eq!(
            find(&report, "stale.legacy_atmosphere").severity,
            Severity::Warn
        );
        assert_eq!(
            find(&report, "stale.broken_sysmodule").severity,
            Severity::Warn
        );
        assert_eq!(find(&report, "patching.double").severity, Severity::Warn);
        assert_eq!(find(&report, "emummc.incomplete").severity, Severity::Fail);
        assert_eq!(find(&report, "backup.nand").severity, Severity::Warn);
        assert_eq!(find(&report, "backup.prodinfo").severity, Severity::Warn);
        assert!(report.summary.fail >= 4);
        assert!(
            report.findings[0].severity == Severity::Fail,
            "worst findings come first"
        );
    }

    #[test]
    fn deprecated_fss0_entries_are_flagged_but_pkg3_entries_are_not() {
        let sd = FakeSd::new("fss0");
        sd.healthy().file(
            "bootloader/hekate_ipl.ini",
            "[config]\n\n[Old]\nfss0=atmosphere/package3\n\n[New]\npkg3=atmosphere/package3\n",
        );
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        let finding = find(&report, "hekate.fss0_deprecated");
        assert_eq!(finding.severity, Severity::Warn);
        assert!(finding.detail.contains("Old") && !finding.detail.contains("New"));
        assert_eq!(find(&report, "hekate.entries").severity, Severity::Pass);
    }

    #[test]
    fn full_card_and_unusual_clusters_are_reported() {
        let sd = FakeSd::new("full");
        sd.healthy();
        let probe = FakeProbe(VolumeInfo {
            fs_type: Some("vfat".to_string()),
            total_bytes: Some(448 * GIB),
            free_bytes: Some(38 * GIB),
            cluster_bytes: Some(64 * 1024),
            simulated: false,
        });
        let report = run_preflight(&sd.0, &probe);
        assert_eq!(find(&report, "volume.fill").severity, Severity::Warn);
        assert_eq!(find(&report, "volume.cluster").severity, Severity::Info);
    }

    #[test]
    fn partition_based_emummc_is_recognised_from_emummc_ini() {
        let sd = FakeSd::new("rawemu");
        sd.healthy()
            .file(
                "emuMMC/emummc.ini",
                "[emummc]\nenabled=1\nsector=0x380b8000\npath=emuMMC/RAW1\nnintendo_path=emuMMC/RAW1/Nintendo\n",
            )
            .file("emuMMC/RAW1/raw_based", "RAW1")
            .dir("emuMMC/RAW1/Nintendo");
        let report = run_preflight(&sd.0, &volume("vfat", 448, 100));
        let finding = find(&report, "emummc.config");
        assert_eq!(finding.severity, Severity::Pass);
        assert!(finding.title.starts_with("Partition-based"));
        assert!(finding.detail.contains("does not back it up"));
    }

    #[test]
    fn emummc_ini_pointing_at_nothing_fails() {
        let sd = FakeSd::new("brokenemu");
        sd.healthy().file(
            "emuMMC/emummc.ini",
            "[emummc]\nenabled=1\npath=emuMMC/GONE\nnintendo_path=emuMMC/GONE/Nintendo\n",
        );
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(find(&report, "emummc.config").severity, Severity::Fail);
        assert_eq!(
            find(&report, "emummc.nintendo_path").severity,
            Severity::Warn
        );
    }

    #[test]
    fn themes_need_update_detection_and_are_fine_with_it() {
        let sd = FakeSd::new("themes");
        sd.healthy().file(
            "atmosphere/contents/0100000000001007/romfs/lyt/x.szs",
            "theme",
        );
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(find(&report, "themes.guard").severity, Severity::Warn);
        sd.file("atmosphere/contents/00FF007468656D65/exefs.nsp", "guard")
            .file("atmosphere/contents/00FF007468656D65/flags/boot2.flag", "");
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(find(&report, "themes.guard").severity, Severity::Pass);
    }

    #[test]
    fn exfat_is_flagged_for_older_firmware() {
        let sd = FakeSd::new("exfat");
        let report = run_preflight(&sd.0, &volume("exfat", 256, 200));
        assert_eq!(find(&report, "volume.fs").severity, Severity::Warn);
    }

    #[test]
    fn missing_hosts_are_only_a_warning_when_dns_defaults_are_disabled() {
        let sd = FakeSd::new("dns");
        sd.healthy();
        fs::remove_file(sd.0.join("atmosphere/hosts/default.txt")).unwrap();
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(find(&report, "hosts.default.txt").severity, Severity::Info);

        sd.file(
            "atmosphere/config/system_settings.ini",
            "[atmosphere]\nadd_defaults_to_dns_hosts = u8!0x0\n",
        );
        let report = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(find(&report, "hosts.default.txt").severity, Severity::Warn);
    }

    #[test]
    fn unreadable_root_fails_cleanly() {
        let missing = std::env::temp_dir().join("switch-sd-mgr-preflight-does-not-exist");
        let report = run_preflight(&missing, &volume("vfat", 8, 8));
        assert_eq!(report.state, CardState::Unreadable);
        assert_eq!(report.summary.fail, 1);
    }

    #[test]
    fn fake_marker_supplies_volume_details_for_test_disks() {
        let sd = FakeSd::new("marker");
        sd.file(
            FAKE_MARKER,
            r#"{"fs_type":"fat32","total_gb":32,"free_gb":20}"#,
        );
        let report = run_preflight(&sd.0, &SystemProbe);
        assert!(report.volume.simulated);
        assert_eq!(find(&report, "volume.fs").severity, Severity::Pass);
        assert_eq!(report.volume.total_bytes, Some(32 * GIB));
        assert_eq!(find(&report, "volume.simulated").severity, Severity::Info);
        assert_eq!(
            report.state,
            CardState::Virgin,
            "the marker itself must not count as content"
        );
    }

    #[test]
    fn scanning_never_modifies_the_card() {
        fn snapshot(root: &Path) -> Vec<(String, u64, std::time::SystemTime)> {
            let mut all = Vec::new();
            for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
                let entry = entry.unwrap();
                let meta = entry.metadata().unwrap();
                all.push((
                    entry.path().display().to_string(),
                    meta.len(),
                    meta.modified().unwrap(),
                ));
            }
            all
        }
        let sd = FakeSd::new("readonly");
        sd.healthy().file("atmosphere/exosphere.ini", "x");
        let before = snapshot(&sd.0);
        let _ = run_preflight(&sd.0, &volume("vfat", 64, 40));
        assert_eq!(before, snapshot(&sd.0));
    }

    #[test]
    fn overlays_flagged_for_ams110_are_a_warning() {
        let card = FakeSd::new("overlays-ams110");
        let mut old = vec![0u8; 0x200];
        old[0x10..0x14].copy_from_slice(b"NRO0");
        old[0x20..0x24].copy_from_slice(&0x80u32.to_le_bytes());
        let dir = card.0.join("switch/.overlays");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("pad-macro.ovl"), &old).unwrap();
        let mut out = Collector::default();
        check_overlays(&mut out, &card.0);
        let found = out
            .findings
            .iter()
            .find(|i| i.id == "overlays.ams110")
            .unwrap();
        assert!(matches!(found.severity, Severity::Warn));
        assert!(found.detail.contains("pad-macro.ovl"));
        let clean = FakeSd::new("overlays-none");
        let mut out = Collector::default();
        check_overlays(&mut out, &clean.0);
        assert!(out.findings.is_empty());
    }
}
