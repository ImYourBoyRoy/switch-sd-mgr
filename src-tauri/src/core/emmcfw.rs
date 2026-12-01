// ./src-tauri/src/core/emmcfw.rs
//! Offline system software install into a card's emuMMC, through the delta writer.
//! Operational Notes: `firmware-install` (`core::fwinstall`) was proven on hardware on an IMAGE COPY: it writes the new NCAs, the rebuilt content
//! database save and the boot packages into a regular file. This module runs those very same writes (`fwinstall::apply_on`) on a copy-on-write
//! overlay over the card (`core::overlay`: the card is opened read-only and nothing reaches it), exports the pages that changed as a delta file,
//! and leaves the write to the one card writer (`delta-apply`, `core::deltaapply`: label and identity checks, the old bytes of every range, an undo
//! file first, read-back). So the card is written only by the writer that is already proven on the real card, and the install can be undone from
//! the saved original ranges. The steps:
//! * `plan` (read-only, any card or image): the installed version, the target version of the firmware folder, which boot image packages this
//!   emuMMC uses (DISCOVERED: `fwinstall::discover_boot_titles`, never asked), what would change; every refusal in three plain parts.
//! * `build_delta` (writes only a delta file and a spill file on this computer): the overlay window is the emuMMC's BOOT0 (8 MiB before the GPP)
//!   up to the end of the GPP, so package1 in BOOT0/BOOT1, the BCPKG2 boot packages, the content database and the NCAs are all ordinary ranges.
//! * `verify` (read-only): every range holds its new bytes, the installed version now equals the target, and the boot partitions hold the packages.
//!
//! The windows of the writer are its own (the card's emuMMC partition), so a range outside the emuMMC is refused there as well.
use super::bootimages::{BOOT0_BEHIND_GPP, BootTitles, PACKAGE2_OFFSET, check_partition};
use super::fwinstall::{self, Analysis, ApplyReport, BootDiscovery, PlanReport};
use super::nand::{self, Keys};
use super::overlay::{self as ov, DeltaMeta, DeltaSummary, OverlayDevice, OverlayShared};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The start of the sentence that says an emuMMC is already on the target version (the version follows, then a full stop).
const ALREADY_CURRENT_PREFIX: &str = "This emuMMC already runs system software ";

/// The version an `already_current` refusal names, so callers can report it as a success rather than an error.
pub fn already_current_version(refusal: &Refusal) -> Option<String> {
    if refusal.code != "already_current" {
        return None;
    }
    refusal
        .what_happened
        .strip_prefix(ALREADY_CURRENT_PREFIX)
        .map(|rest| rest.trim_end_matches('.').to_string())
}

/// A refusal in the three plain parts, with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal {
    pub code: &'static str,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

fn refuse(code: &'static str, what: impl Into<String>, todo: &str) -> Refusal {
    Refusal {
        code,
        what_happened: what.into(),
        still_safe: "Nothing was written to your card, and nothing on the console's own storage is ever changed by this.".to_string(),
        what_to_do: todo.to_string(),
    }
}

fn read_failure(error: impl std::fmt::Display) -> Refusal {
    let text = error.to_string();
    let permission = text.to_ascii_lowercase().contains("permission denied")
        || text.to_ascii_lowercase().contains("access is denied");
    refuse(
        "emummc_unreadable",
        format!("The card's emuMMC could not be read ({text})."),
        if permission {
            "This computer does not let you read the card directly yet. Run the one-time setup `helper-status` shows (on Linux: sudo switch-sd-mgr helper-install), unplug and plug the card in again, then try again."
        } else {
            "Check that the card is plugged in and that the keys file is the one of this console, then try again."
        },
    )
}

/// The emuMMC to work on.
pub struct EmummcTarget<'a> {
    /// The card's device (or an image file), opened read-only only.
    pub image: &'a Path,
    /// Byte offset of the GPP on it.
    pub base: u64,
    /// The card's label (`None` for an image file).
    pub label: Option<String>,
    pub keys: &'a Keys,
}

/// "23.5.0" from a version triple.
pub fn version_text(triplet: (u8, u8, u8)) -> String {
    format!("{}.{}.{}", triplet.0, triplet.1, triplet.2)
}

/// What the read-only plan found.
pub struct Plan {
    /// The version installed in the emuMMC now (`None` when it could not be read).
    pub installed: Option<(u8, u8, u8)>,
    /// The version of the firmware folder.
    pub target: (u8, u8, u8),
    pub boot: BootDiscovery,
    pub titles: BootTitles,
    pub analysis: Analysis,
    /// The bytes an install may change: BOOT0 (8 MiB before the GPP) to the end of the GPP.
    pub window: (u64, u64),
}

impl Plan {
    pub fn report(&self) -> PlanReport {
        self.analysis.report()
    }
}

fn open_overlay(
    target: &EmummcTarget<'_>,
    spill: &Path,
) -> Result<(OverlayShared, (u64, u64)), Refusal> {
    if target.base < BOOT0_BEHIND_GPP {
        return Err(refuse(
            "no_emummc",
            "The emuMMC's offset on this card is too small to hold its boot regions, so it is not an emuMMC this app can update.",
            "Do not use this card for the system software update; choose the card's own emuMMC again.",
        ));
    }
    let partitions = ov::gpp_partitions(target.image, target.base).map_err(read_failure)?;
    let end = partitions
        .iter()
        .map(|p| p.start + p.len)
        .max()
        .ok_or_else(|| read_failure("no partitions were found"))?;
    let window = (target.base - BOOT0_BEHIND_GPP, end);
    let device = OverlayDevice::open(target.image, spill, Some(window)).map_err(read_failure)?;
    Ok((OverlayShared::new(device), window))
}

/// Read-only: works out what installing the firmware folder `fw_dir` would change in the emuMMC. The card is opened read-only through an overlay
/// whose spill file is `spill` (it must not exist; it stays empty because nothing is written). Refuses, in three parts, when anything is not proven.
pub fn plan(target: &EmummcTarget<'_>, fw_dir: &Path, spill: &Path) -> Result<Plan, Refusal> {
    plan_inner(target, fw_dir, spill, true)
}

/// The same plan for checking a card AFTER the install: the version rules (already current, downgrade) and the safety verdict of the analysis do not
/// apply to a card that now holds the update, so they are skipped; what is returned (the packages, the target) is what the card should hold.
pub fn plan_for_verify(
    target: &EmummcTarget<'_>,
    fw_dir: &Path,
    spill: &Path,
) -> Result<Plan, Refusal> {
    plan_inner(target, fw_dir, spill, false)
}

/// Removes a spill file when it goes out of scope, whatever way the work ended.
struct SpillCleanup<'a>(&'a Path);

impl Drop for SpillCleanup<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

fn plan_inner(
    target: &EmummcTarget<'_>,
    fw_dir: &Path,
    spill: &Path,
    before_install: bool,
) -> Result<Plan, Refusal> {
    let (shared, window) = open_overlay(target, spill)?;
    let _cleanup = SpillCleanup(spill);
    let installed = nand::read_firmware(
        shared.handle_read_only(),
        target.base,
        target.keys,
        "emummc-firmware",
    )
    .map_err(read_failure)?
    .version
    .map(|v| (v.major, v.minor, v.micro));
    let folder = nand::read_firmware_from_folder(fw_dir, target.keys).map_err(|e| {
        refuse(
            "firmware_unreadable",
            format!("The system update could not be read ({e})."),
            "Use the verified copy this app downloaded, and check that the keys file is the one of this console.",
        )
    })?;
    let target_version = folder.version.map(|v| (v.major, v.minor, v.micro)).ok_or_else(|| {
        refuse(
            "firmware_unreadable",
            "The version of the system update could not be read from its own files (the keys may predate this firmware).",
            "Update the keys file from your console, then try again.",
        )
    })?;
    if let Some(have) = installed.filter(|_| before_install) {
        if have == target_version {
            return Err(refuse(
                "already_current",
                format!("{ALREADY_CURRENT_PREFIX}{}.", version_text(have)),
                "Nothing to do.",
            ));
        }
        if have > target_version {
            return Err(refuse(
                "downgrade",
                format!(
                    "This emuMMC runs system software {}, which is newer than {}: this app only moves an emuMMC forward.",
                    version_text(have),
                    version_text(target_version)
                ),
                "Leave it as it is.",
            ));
        }
    }
    let mut raw = shared.handle_read_only();
    let boot = fwinstall::discover_boot_titles(
        shared.handle_read_only(),
        &mut raw,
        target.base,
        target.keys,
    )
    .map_err(read_failure)?;
    let Some(titles) = boot.titles else {
        return Err(Refusal {
            code: "boot_unproven",
            what_happened: format!(
                "It could not be proven which boot image packages this emuMMC uses: {}",
                boot.notes.join(" ")
            ),
            still_safe:
                "Nothing was written to your card. A wrong choice could stop the emuMMC from starting, so nothing is guessed."
                    .to_string(),
            what_to_do:
                "Update this card's emuMMC with Daybreak on the console instead (put the files in the firmware folder with firmware-place)."
                    .to_string(),
        });
    };
    let analysis = fwinstall::analyze_device(
        shared.handle_read_only(),
        target.base,
        fw_dir,
        target.keys,
        titles,
    )
    .map_err(|e| {
        refuse(
            "analysis_failed",
            format!("What an install would change could not be worked out ({e})."),
            "Check the keys file and the verified system update, then try again.",
        )
    })?;
    if before_install && !analysis.ok_to_apply() {
        let mut why = Vec::new();
        if !analysis.missing_content.is_empty() {
            why.push(format!(
                "{} content files the update needs are missing",
                analysis.missing_content.len()
            ));
        }
        if !analysis.damaged_package.is_empty() {
            why.push(format!(
                "{} files of the update do not match their own names",
                analysis.damaged_package.len()
            ));
        }
        if analysis.new_db.len() > 0x4000 {
            why.push("the rebuilt content database would not fit".to_string());
        }
        return Err(refuse(
            "not_safe",
            format!("The update cannot be installed safely: {}.", why.join("; ")),
            "Use a fresh verified download of the system update.",
        ));
    }
    Ok(Plan {
        installed,
        target: target_version,
        boot,
        titles,
        analysis,
        window,
    })
}

/// What a build made.
#[derive(Debug, Clone, Serialize)]
pub struct Built {
    pub delta: String,
    pub ranges: usize,
    pub bytes: u64,
    pub pages_written: usize,
    pub apply: ApplyReport,
}

/// Builds the delta: the proven install writes (`fwinstall::apply_on`) run on a copy-on-write overlay over the card, and the pages that changed
/// are exported as `delta_out` (it must not exist; `spill` must not exist either and is removed afterwards). The card is never opened for writing.
pub fn build_delta(
    target: &EmummcTarget<'_>,
    plan: &Plan,
    delta_out: &Path,
    spill: &Path,
    timestamp: u32,
    description: String,
) -> Result<Built, Refusal> {
    let (shared, _window) = open_overlay(target, spill)?;
    let result = (|| -> Result<Built, Refusal> {
        let apply = fwinstall::apply_on(
            &|| Ok(shared.handle()),
            target.base,
            target.keys,
            &plan.analysis,
            timestamp,
        )
        .map_err(|e| {
            refuse(
                "build_failed",
                format!("The change could not be prepared ({e})."),
                "Nothing was written. Try again; if it keeps failing the emuMMC may be damaged, so leave it as it is.",
            )
        })?;
        let meta = DeltaMeta {
            target: ov::describe_target(target.image, target.label.clone(), target.base)
                .map_err(read_failure)?,
            partitions: ov::gpp_partitions(target.image, target.base).map_err(read_failure)?,
            description,
            created: u64::from(timestamp),
        };
        let summary: DeltaSummary =
            shared
                .with(|d| d.export_delta(delta_out, meta))
                .map_err(|e| {
                    refuse(
                        "build_failed",
                        format!("The delta file could not be written ({e})."),
                        "Check the free space on this computer, then try again.",
                    )
                })?;
        Ok(Built {
            delta: delta_out.display().to_string(),
            ranges: summary.ranges,
            bytes: summary.bytes,
            pages_written: summary.pages_written,
            apply,
        })
    })();
    drop(shared);
    let _ = std::fs::remove_file(spill);
    result
}

/// What a read-only check of the card after the write found.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Verified {
    /// Every range of the delta holds its new bytes.
    pub ranges_hold_new_bytes: bool,
    pub ranges: usize,
    pub installed: Option<String>,
    /// The installed version now equals the target.
    pub version_ok: bool,
    /// The four boot packages (normal and safe mode, main and sub) hold the update's package2 exactly.
    pub boot_packages_ok: bool,
    pub ok: bool,
}

/// Read-only: re-reads the card and checks it against the delta and the plan (the version, the boot packages).
pub fn verify(
    target: &EmummcTarget<'_>,
    plan: &Plan,
    delta: &Path,
    spill: &Path,
) -> Result<Verified, Refusal> {
    let (manifest, _) = ov::read_manifest(delta).map_err(read_failure)?;
    let (shared, _window) = open_overlay(target, spill)?;
    let result = (|| -> Result<Verified, Refusal> {
        let mut device = shared.handle_read_only();
        let check = ov::check_delta(&manifest, &mut device).map_err(read_failure)?;
        let installed = nand::read_firmware(
            shared.handle_read_only(),
            target.base,
            target.keys,
            "emummc-firmware-verify",
        )
        .map_err(read_failure)?
        .version
        .map(|v| (v.major, v.minor, v.micro));
        let mut boot_ok = true;
        for (name, package) in [
            ("BCPKG2-1-Normal-Main", &plan.analysis.normal_package2),
            ("BCPKG2-2-Normal-Sub", &plan.analysis.normal_package2),
            ("BCPKG2-3-SafeMode-Main", &plan.analysis.safe_package2),
            ("BCPKG2-4-SafeMode-Sub", &plan.analysis.safe_package2),
        ] {
            let (offset, length) =
                nand::partition_range(&mut device, target.base, name).map_err(read_failure)?;
            let want = (PACKAGE2_OFFSET + package.len()) as u64;
            let mut partition = vec![0u8; want.min(length) as usize];
            device.seek(SeekFrom::Start(offset)).map_err(read_failure)?;
            device.read_exact(&mut partition).map_err(read_failure)?;
            let found = check_partition(name, &partition, package);
            boot_ok &= found.package_matches && found.header_zero;
        }
        let version_ok = installed == Some(plan.target);
        let held = check.applied();
        Ok(Verified {
            ranges_hold_new_bytes: held,
            ranges: check.ranges,
            installed: installed.map(version_text),
            version_ok,
            boot_packages_ok: boot_ok,
            ok: held && version_ok && boot_ok,
        })
    })();
    drop(shared);
    let _ = std::fs::remove_file(spill);
    result
}

/// A fresh path for a spill file below `dir` (nothing is created).
pub fn spill_path(dir: &Path, tag: &str) -> PathBuf {
    dir.join(format!("emmcfw-{tag}.spill"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_like_the_console_shows_them() {
        assert_eq!(version_text((23, 5, 0)), "23.5.0");
        assert!(
            (21, 2, 0) < (23, 0, 1),
            "the plan compares versions as triplets"
        );
    }

    #[test]
    fn a_refusal_always_has_the_three_parts_and_says_nothing_was_written() {
        let r = refuse("x", "It broke.", "Try again.");
        assert!(!r.what_happened.is_empty() && !r.what_to_do.is_empty());
        assert!(r.still_safe.contains("Nothing was written"));
        assert!(r.still_safe.contains("console's own storage"));
    }

    #[test]
    fn an_emummc_too_close_to_the_start_of_the_device_is_refused_before_anything_is_opened() {
        let keys = Keys::parse("");
        let target = EmummcTarget {
            image: Path::new("/nonexistent"),
            base: 1024,
            label: None,
            keys: &keys,
        };
        let spill = std::env::temp_dir().join(format!("emmcfw-test-{}.spill", std::process::id()));
        let error = plan(&target, Path::new("/nonexistent"), &spill)
            .err()
            .unwrap();
        assert_eq!(error.code, "no_emummc");
        assert!(!spill.exists());
    }

    #[test]
    fn an_emummc_already_on_the_target_version_is_named_so_callers_can_report_success() {
        let same = refuse(
            "already_current",
            format!("{ALREADY_CURRENT_PREFIX}{}.", "23.5.0"),
            "Nothing to do.",
        );
        assert_eq!(already_current_version(&same).as_deref(), Some("23.5.0"));
        let other = refuse("downgrade", "x", "y");
        assert_eq!(already_current_version(&other), None);
    }
}
