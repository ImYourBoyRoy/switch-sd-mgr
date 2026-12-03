// ./src-tauri/src/platform/mod.rs
//! The one platform boundary of the project: finding cards and writing to them, on Linux, Windows and
//! macOS, in Rust, without external scripts.
//!
//! Operational Notes: everything above this module (the installer, the planners, the delta format, the
//! GUI, the CLI and the MCP server) is identical on every platform. This module owns the four things
//! that are not: (1) enumerating removable disks and their partitions (`devices`), (2) opening a device
//! for reading and for the single guarded write (`rawio`), (3) asking the operating system for
//! administrator rights for that write (`elevate`), and (4) the safety gates that decide whether a card
//! may be written at all (`select_card_target`, pure and shared). The gates run twice: once in the
//! unprivileged program, and again, from scratch, in the elevated process, which never trusts what it
//! was told.
//!
//! Layout: `linux` reads sysfs, the udev database and /proc/mounts (no `lsblk`); `macos` parses
//! `diskutil -plist` output; `windows` calls the Win32 disk APIs. The parsing and quoting logic of every
//! platform compiles and is unit-tested on every host; only the thin system calls are cfg-gated.
use crate::core::deltaapply::DeviceWriter;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;

pub mod elevate;
pub mod helper;
pub mod helperproto;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod linux;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod macos;
pub mod rawio;
#[cfg(windows)]
pub mod windows;

/// Lists the attached disks with their partitions on this platform (read-only, no administrator
/// rights needed; on Windows the emuMMC flag needs them, see `windows.rs`).
pub fn enumerate_disks() -> io::Result<Vec<DiskInfo>> {
    #[cfg(target_os = "linux")]
    {
        linux::enumerate()
    }
    #[cfg(target_os = "macos")]
    {
        macos::enumerate()
    }
    #[cfg(windows)]
    {
        windows::enumerate()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "card access is not implemented for this platform",
        ))
    }
}

/// Opens the emuMMC partition of `target` for the single guarded write (administrator rights needed).
pub fn open_card_writer(target: &CardTarget) -> io::Result<Box<dyn DeviceWriter>> {
    #[cfg(target_os = "linux")]
    {
        if target.partition.path.is_empty() {
            return Err(io::Error::other("the emuMMC partition has no device node"));
        }
        rawio::open_partition_writer(
            &target.partition.path,
            target.partition.start_bytes,
            target.partition.size_bytes,
        )
    }
    #[cfg(target_os = "macos")]
    {
        // Unmount the card's volumes first (best effort): macOS refuses raw writes to a busy disk.
        let _ = macos::prepare_for_write(&target.disk.path);
        rawio::open_partition_writer(
            &target.partition.path,
            target.partition.start_bytes,
            target.partition.size_bytes,
        )
    }
    #[cfg(windows)]
    {
        windows::open_physical_writer(&target.disk.path)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = target;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "card access is not implemented for this platform",
        ))
    }
}

/// Right before the write: re-checks that nothing mounted or opened the emuMMC window since the disks
/// were listed (the partition node's exclusive open and, on Windows, the volume overlap check).
pub fn recheck_not_in_use(target: &CardTarget) -> Result<(), GateError> {
    #[cfg(target_os = "linux")]
    {
        if linux::is_mounted(&target.partition.path) {
            return Err(GateError::new(
                GateCode::Mounted,
                format!("{} became mounted: unmount it first", target.partition.path),
            ));
        }
    }
    #[cfg(windows)]
    {
        if let Some(n) = windows::drive_number(&target.disk.path) {
            let busy = windows::volumes_overlapping(n, target.window);
            if let Some(v) = busy.first() {
                return Err(GateError::new(
                    GateCode::Mounted,
                    format!(
                        "a mounted volume ({}) overlaps the emuMMC partition",
                        v.guid_path
                    ),
                ));
            }
        }
    }
    let _ = target;
    Ok(())
}

/// Sector size assumed by partition tables.
pub const SECTOR: u64 = 512;
/// MBR partition type of an emuMMC partition.
pub const EMUMMC_MBR_TYPE: u8 = 0xe0;
/// Label of the main card: never written, never targeted.
pub const MAIN_CARD_LABEL: &str = crate::core::guard::MAIN_CARD_LABEL;

/// One partition of a disk, with offsets in bytes from the start of the DISK.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PartInfo {
    /// The partition's own device node or volume path (empty when the OS has none, as for an
    /// unmounted type-0xe0 partition on Windows).
    pub path: String,
    pub index: u32,
    pub label: Option<String>,
    pub fstype: Option<String>,
    pub start_bytes: u64,
    pub size_bytes: u64,
    /// MBR partition type when known (0xe0 = emuMMC).
    pub mbr_type: Option<u8>,
    pub mounted_at: Vec<String>,
}

impl PartInfo {
    pub fn is_emummc(&self) -> bool {
        self.mbr_type == Some(EMUMMC_MBR_TYPE)
    }

    pub fn end_bytes(&self) -> u64 {
        self.start_bytes + self.size_bytes
    }
}

/// One whole disk.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DiskInfo {
    /// `/dev/sda`, `/dev/rdisk4` or `\\.\PhysicalDrive2`.
    pub path: String,
    pub size_bytes: u64,
    pub model: Option<String>,
    /// Attached over USB.
    pub usb: bool,
    pub removable: bool,
    pub partitions: Vec<PartInfo>,
}

impl DiskInfo {
    pub fn has_label(&self, label: &str) -> bool {
        self.partitions
            .iter()
            .any(|p| p.label.as_deref() == Some(label))
    }
}

/// Everything the gates and the apply step need to know about a disk's identity, read from the bytes.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MbrPartition {
    pub index: u32,
    pub mbr_type: u8,
    pub start_bytes: u64,
    pub size_bytes: u64,
}

/// Parses the four primary partition entries of an MBR sector. Returns None when the 0x55aa boot
/// signature is missing. Entries of type 0 or with no sectors are skipped.
pub fn parse_mbr(sector0: &[u8]) -> Option<Vec<MbrPartition>> {
    if sector0.len() < 512 || sector0[510] != 0x55 || sector0[511] != 0xaa {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..4usize {
        let e = &sector0[0x1be + i * 16..0x1be + (i + 1) * 16];
        let kind = e[4];
        let start = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as u64;
        let count = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as u64;
        if kind != 0 && count != 0 {
            out.push(MbrPartition {
                index: i as u32 + 1,
                mbr_type: kind,
                start_bytes: start * SECTOR,
                size_bytes: count * SECTOR,
            });
        }
    }
    Some(out)
}

/// The disk signature (MBR bytes 0x1b8..0x1bc) as lowercase hex.
pub fn mbr_signature_hex(sector0: &[u8]) -> Option<String> {
    sector0
        .get(0x1b8..0x1bc)
        .map(|b| b.iter().map(|x| format!("{x:02x}")).collect())
}

// ---------------------------------------------------------------------------------------------
// The gates

/// Machine-readable reason a card write was refused. Stable: the GUI and MCP layers key on it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum GateCode {
    /// The delta names no card label (it was built for an image file).
    DeltaHasNoLabel,
    /// The delta's target label is the main card's.
    DeltaTargetsMainCard,
    /// No attached disk matches the requested card.
    NoSuchCard,
    /// The disk is not attached over USB / is not removable.
    NotUsb,
    /// The disk has no partition with the delta's label (a different card).
    LabelNotOnDisk,
    /// The disk holds the main card's label.
    HoldsMainCard,
    /// The disk has no emuMMC (type 0xe0) partition, or more than one.
    NoEmummcPartition,
    /// The emuMMC partition is mounted or in use.
    Mounted,
    /// The device is not a block device (and the test flag was not given).
    NotBlockDevice,
    /// Size differs from the delta's target.
    SizeMismatch,
    /// Disk signature differs: another card.
    SignatureMismatch,
    /// First sector differs: the card was repartitioned.
    FirstSectorMismatch,
    /// The partition table read from the bytes disagrees with the operating system's view.
    PartitionTableMismatch,
    /// A range of the delta lies outside the permitted window.
    OutsideWindow,
    /// The delta file is damaged or malformed.
    DeltaDamaged,
    /// Some ranges hold neither the old nor the new bytes: the card changed since the delta was built.
    CardChanged,
    /// Only part of the delta is applied.
    PartialApply,
    /// The undo file already exists / could not be created safely.
    UndoPath,
    /// The card keeps its emuMMC as files, but its memory-card partition is not mounted, so the files cannot be reached.
    NotMounted,
    /// The emuMMC files on the card are not the ones the delta was built for (another set, or its parts changed size).
    LayoutMismatch,
    /// The apply needs administrator rights.
    NeedsAdministrator,
    /// The installed passwordless helper is not one this program may hand the write to (an older protocol, a
    /// missing entry point, or it cannot say): refused before anything is asked of it.
    HelperOutdated,
    /// A read, write or verify step failed.
    Io,
    /// The apply was cancelled before the first write.
    Cancelled,
    /// A range read back differently from what was written.
    VerifyFailed,
}

impl GateCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeltaHasNoLabel => "delta_has_no_label",
            Self::DeltaTargetsMainCard => "delta_targets_main_card",
            Self::NoSuchCard => "no_such_card",
            Self::NotUsb => "not_usb",
            Self::LabelNotOnDisk => "label_not_on_disk",
            Self::HoldsMainCard => "holds_main_card",
            Self::NoEmummcPartition => "no_emummc_partition",
            Self::Mounted => "mounted",
            Self::NotBlockDevice => "not_block_device",
            Self::SizeMismatch => "size_mismatch",
            Self::SignatureMismatch => "signature_mismatch",
            Self::FirstSectorMismatch => "first_sector_mismatch",
            Self::PartitionTableMismatch => "partition_table_mismatch",
            Self::OutsideWindow => "outside_window",
            Self::DeltaDamaged => "delta_damaged",
            Self::CardChanged => "card_changed",
            Self::PartialApply => "partial_apply",
            Self::UndoPath => "undo_path",
            Self::NotMounted => "not_mounted",
            Self::LayoutMismatch => "layout_mismatch",
            Self::NeedsAdministrator => "needs_administrator",
            Self::HelperOutdated => "helper_outdated",
            Self::Io => "io",
            Self::Cancelled => "cancelled",
            Self::VerifyFailed => "verify_failed",
        }
    }
}

/// A refused card operation: a stable code plus a sentence a person can read.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GateError {
    pub code: GateCode,
    pub message: String,
}

impl GateError {
    pub fn new(code: GateCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for GateError {}

/// How the caller named the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardSelector<'a> {
    /// The label of the card's FAT partition (for example SWITCHTEST).
    Label(&'a str),
    /// A whole-disk device path (`/dev/sdb`, `\\.\PhysicalDrive2`, `/dev/rdisk4`).
    Disk(&'a str),
}

/// The card, partition and byte window a write may touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardTarget {
    pub disk: DiskInfo,
    pub partition: PartInfo,
    /// Absolute byte range on the disk: the emuMMC partition.
    pub window: (u64, u64),
}

/// The pure card gates (the order the removed shell tool used, kept for continuity):
/// the delta must name a label other than the main card's; the card must be attached over USB; it must
/// carry a partition with exactly that label and no partition with the main card's label; it must have
/// exactly one emuMMC (type 0xe0) partition; that partition must not be mounted. The identity checks
/// that need the bytes (size, disk signature, first sector, partition table) are done by the apply step.
pub fn select_card_target(
    disks: &[DiskInfo],
    selector: CardSelector<'_>,
    delta_label: Option<&str>,
    main_label: &str,
) -> Result<CardTarget, GateError> {
    let want = match delta_label {
        None | Some("") => {
            return Err(GateError::new(
                GateCode::DeltaHasNoLabel,
                "the delta does not name a card label (it was built for an image file)",
            ));
        }
        Some(label) => label,
    };
    if crate::core::guard::refuses_label(want, main_label) {
        return Err(GateError::new(
            GateCode::DeltaTargetsMainCard,
            "the delta targets the main card's label",
        ));
    }
    let disk = match selector {
        CardSelector::Label(label) => disks.iter().find(|d| d.has_label(label)),
        CardSelector::Disk(path) => disks.iter().find(|d| d.path == path),
    }
    .ok_or_else(|| {
        GateError::new(
            GateCode::NoSuchCard,
            match selector {
                CardSelector::Label(l) => format!("no attached disk has a partition labelled {l}"),
                CardSelector::Disk(p) => format!("{p} is not an attached disk"),
            },
        )
    })?;
    if !disk.usb {
        return Err(GateError::new(
            GateCode::NotUsb,
            format!("{} is not a USB disk", disk.path),
        ));
    }
    if !disk.has_label(want) {
        return Err(GateError::new(
            GateCode::LabelNotOnDisk,
            format!(
                "no partition labelled {want} on {} (the delta was built for that card)",
                disk.path
            ),
        ));
    }
    if crate::core::guard::refuses_write(disk.partitions.iter().any(|p| {
        p.label
            .as_deref()
            .is_some_and(|l| crate::core::guard::is_main_label(l, main_label))
    })) {
        return Err(GateError::new(
            GateCode::HoldsMainCard,
            format!("{} holds a partition labelled {main_label}", disk.path),
        ));
    }
    let mut emummc = disk.partitions.iter().filter(|p| p.is_emummc());
    let partition = match (emummc.next(), emummc.next()) {
        (Some(p), None) => p.clone(),
        _ => {
            return Err(GateError::new(
                GateCode::NoEmummcPartition,
                format!(
                    "{} does not have exactly one emuMMC partition (type 0xe0)",
                    disk.path
                ),
            ));
        }
    };
    if !partition.mounted_at.is_empty() {
        return Err(GateError::new(
            GateCode::Mounted,
            format!(
                "the emuMMC partition {} is mounted ({}): unmount or eject it first",
                if partition.path.is_empty() {
                    "of this card"
                } else {
                    &partition.path
                },
                partition.mounted_at.join(", ")
            ),
        ));
    }
    let window = (partition.start_bytes, partition.end_bytes());
    Ok(CardTarget {
        disk: disk.clone(),
        partition,
        window,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(index: u32, label: Option<&str>, mbr_type: u8, mounts: &[&str]) -> PartInfo {
        PartInfo {
            path: format!("/dev/fakedisk{index}"),
            index,
            label: label.map(str::to_string),
            fstype: label.map(|_| "vfat".to_string()),
            start_bytes: 1_048_576 * index as u64,
            size_bytes: 1_048_576,
            mbr_type: Some(mbr_type),
            mounted_at: mounts.iter().map(|m| m.to_string()).collect(),
        }
    }

    fn disk(usb: bool, labels: &[&str]) -> DiskInfo {
        let mut partitions: Vec<PartInfo> = labels
            .iter()
            .enumerate()
            .map(|(i, l)| part(i as u32 + 1, Some(l), 0x0c, &[]))
            .collect();
        partitions.push(part(labels.len() as u32 + 1, None, 0xe0, &[]));
        DiskInfo {
            path: "/dev/fakedisk".into(),
            size_bytes: 62_534_975_488,
            model: None,
            usb,
            removable: usb,
            partitions,
        }
    }

    fn select(disks: &[DiskInfo], delta: Option<&str>) -> Result<CardTarget, GateError> {
        select_card_target(
            disks,
            CardSelector::Label("SWITCHTEST"),
            delta,
            MAIN_CARD_LABEL,
        )
    }

    #[test]
    fn a_usb_card_with_the_right_label_and_an_unmounted_emummc_partition_passes() {
        let target = select(&[disk(true, &["SWITCHTEST"])], Some("SWITCHTEST")).unwrap();
        assert_eq!(target.partition.mbr_type, Some(0xe0));
        assert_eq!(target.window, (2 * 1_048_576, 3 * 1_048_576));
    }

    #[test]
    fn a_non_usb_disk_the_main_card_and_the_wrong_card_are_refused() {
        let _lock = crate::core::guard::lock_on_for_test();
        let code = |r: Result<CardTarget, GateError>| r.unwrap_err().code;
        assert_eq!(
            code(select(&[disk(false, &["SWITCHTEST"])], Some("SWITCHTEST"))),
            GateCode::NotUsb
        );
        assert_eq!(
            code(select(
                &[disk(true, &["SWITCHTEST", "SWITCH SD"])],
                Some("SWITCHTEST")
            )),
            GateCode::HoldsMainCard
        );
        // The delta was built for another card than the one that carries the requested label.
        assert_eq!(
            code(select(&[disk(true, &["SWITCHTEST"])], Some("OTHERCARD"))),
            GateCode::LabelNotOnDisk
        );
        assert_eq!(
            code(select(&[disk(true, &["OTHERCARD"])], Some("SWITCHTEST"))),
            GateCode::NoSuchCard
        );
        let message = select(&[disk(true, &["SWITCHTEST"])], Some("OTHERCARD"))
            .unwrap_err()
            .message;
        assert!(
            message.contains("no partition labelled OTHERCARD"),
            "{message}"
        );
    }

    #[test]
    fn the_main_card_label_is_matched_whatever_its_letter_case_or_padding() {
        let _lock = crate::core::guard::lock_on_for_test();
        // A FAT label is case-insensitive in practice: `switch sd` is the main card too.
        let by_disk = select(
            &[disk(true, &["SWITCHTEST", "switch sd"])],
            Some("SWITCHTEST"),
        );
        assert_eq!(by_disk.unwrap_err().code, GateCode::HoldsMainCard);
        let by_delta = select_card_target(
            &[disk(true, &["Switch Sd"])],
            CardSelector::Label("Switch Sd"),
            Some("Switch Sd"),
            MAIN_CARD_LABEL,
        );
        assert_eq!(by_delta.unwrap_err().code, GateCode::DeltaTargetsMainCard);
    }

    #[test]
    fn a_delta_that_names_no_label_or_the_main_label_is_refused() {
        let _lock = crate::core::guard::lock_on_for_test();
        assert_eq!(
            select(&[disk(true, &["SWITCHTEST"])], None)
                .unwrap_err()
                .code,
            GateCode::DeltaHasNoLabel
        );
        assert_eq!(
            select(&[disk(true, &["SWITCHTEST"])], Some(""))
                .unwrap_err()
                .code,
            GateCode::DeltaHasNoLabel
        );
        let main = select_card_target(
            &[disk(true, &["SWITCH SD"])],
            CardSelector::Label("SWITCH SD"),
            Some("SWITCH SD"),
            MAIN_CARD_LABEL,
        )
        .unwrap_err();
        assert_eq!(main.code, GateCode::DeltaTargetsMainCard);
        assert!(main.message.contains("main card"));
    }

    #[test]
    fn the_partition_must_be_an_unmounted_emummc_partition() {
        let mut d = disk(true, &["SWITCHTEST"]);
        d.partitions[1].mbr_type = Some(0x0c);
        assert_eq!(
            select(&[d], Some("SWITCHTEST")).unwrap_err().code,
            GateCode::NoEmummcPartition
        );
        let mut two = disk(true, &["SWITCHTEST"]);
        two.partitions.push(part(9, None, 0xe0, &[]));
        assert_eq!(
            select(&[two], Some("SWITCHTEST")).unwrap_err().code,
            GateCode::NoEmummcPartition
        );
        let mut mounted = disk(true, &["SWITCHTEST"]);
        mounted.partitions[1].mounted_at = vec!["/mnt/emummc".into()];
        let e = select(&[mounted], Some("SWITCHTEST")).unwrap_err();
        assert_eq!(e.code, GateCode::Mounted);
    }

    #[test]
    fn a_disk_can_be_addressed_by_path_but_still_has_to_carry_the_delta_label() {
        let _lock = crate::core::guard::lock_on_for_test();
        let d = disk(true, &["SWITCHTEST"]);
        let ok = select_card_target(
            std::slice::from_ref(&d),
            CardSelector::Disk("/dev/fakedisk"),
            Some("SWITCHTEST"),
            MAIN_CARD_LABEL,
        );
        assert!(ok.is_ok());
        let bad = select_card_target(
            std::slice::from_ref(&d),
            CardSelector::Disk("/dev/fakedisk"),
            Some("ELSE"),
            MAIN_CARD_LABEL,
        );
        assert_eq!(bad.unwrap_err().code, GateCode::LabelNotOnDisk);
        let none = select_card_target(
            std::slice::from_ref(&d),
            CardSelector::Disk("/dev/other"),
            Some("SWITCHTEST"),
            MAIN_CARD_LABEL,
        );
        assert_eq!(none.unwrap_err().code, GateCode::NoSuchCard);
    }

    #[test]
    fn the_mbr_is_parsed_into_partitions_and_a_signature() {
        let mut sector = vec![0u8; 512];
        sector[0x1b8..0x1bc].copy_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd]);
        sector[510] = 0x55;
        sector[511] = 0xaa;
        // Partition 1: FAT32 LBA at sector 2048, 4096 sectors; partition 2: emuMMC.
        let set = |sector: &mut [u8], i: usize, kind: u8, start: u32, count: u32| {
            let e = 0x1be + i * 16;
            sector[e + 4] = kind;
            sector[e + 8..e + 12].copy_from_slice(&start.to_le_bytes());
            sector[e + 12..e + 16].copy_from_slice(&count.to_le_bytes());
        };
        set(&mut sector, 0, 0x0c, 2048, 4096);
        set(&mut sector, 1, 0xe0, 8192, 61_000_000);
        set(&mut sector, 2, 0x00, 0, 0);
        let parts = parse_mbr(&sector).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1].mbr_type, 0xe0);
        assert_eq!(parts[1].start_bytes, 8192 * 512);
        assert_eq!(parts[1].size_bytes, 61_000_000 * 512);
        assert_eq!(mbr_signature_hex(&sector).as_deref(), Some("aabbccdd"));
        sector[511] = 0;
        assert!(parse_mbr(&sector).is_none());
        assert!(parse_mbr(&[0u8; 10]).is_none());
    }

    /// The production part of a source file: everything before its `#[cfg(test)]` module.
    fn production(source: &str) -> &str {
        source.split("#[cfg(test)]").next().unwrap_or(source)
    }

    const CARD_SOURCES: [(&str, &str); 8] = [
        ("platform/mod.rs", include_str!("mod.rs")),
        ("platform/elevate.rs", include_str!("elevate.rs")),
        ("platform/helper.rs", include_str!("helper.rs")),
        ("platform/rawio.rs", include_str!("rawio.rs")),
        ("platform/linux.rs", include_str!("linux.rs")),
        ("platform/macos.rs", include_str!("macos.rs")),
        ("core/deltaapply.rs", include_str!("../core/deltaapply.rs")),
        ("core/cardapply.rs", include_str!("../core/cardapply.rs")),
    ];

    #[test]
    fn the_card_layer_never_handles_a_password_or_hard_codes_a_device_letter() {
        for (name, source) in CARD_SOURCES {
            let code = production(source);
            for forbidden in [
                "SUDO_PW",
                "sudo -S",
                "\"-S\"",
                "--stdin",
                "iflag=direct",
                "/dev/sda",
                "/dev/sdb",
                "/dev/sdc",
                "/dev/sdd",
            ] {
                // Doc and line comments may mention what is forbidden; code and strings may not.
                let hit = code
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .any(|l| l.contains(forbidden));
                assert!(!hit, "{name} contains `{forbidden}`");
            }
        }
    }

    #[test]
    fn only_the_guarded_modules_open_files_for_writing_on_a_device_path() {
        // Raw devices are opened for writing only in rawio (unix partition node), windows (physical
        // drive) and the regular-file test device in deltaapply; the CLI and the GUI layers never do.
        let main = include_str!("../main.rs");
        assert!(!main.contains("open_physical_writer"));
        assert!(!main.contains("open_partition_writer"));
        let cardapply = production(include_str!("../core/cardapply.rs"));
        assert!(
            cardapply.contains("platform::open_card_writer"),
            "the real writer comes from the platform layer"
        );
    }

    #[test]
    fn gate_codes_have_stable_names() {
        assert_eq!(GateCode::HoldsMainCard.as_str(), "holds_main_card");
        let json = serde_json::to_string(&GateCode::NeedsAdministrator).unwrap();
        assert_eq!(json, "\"needs_administrator\"");
        assert_eq!(GateCode::HelperOutdated.as_str(), "helper_outdated");
        assert_eq!(
            serde_json::to_string(&GateCode::HelperOutdated).unwrap(),
            "\"helper_outdated\""
        );
    }
}
