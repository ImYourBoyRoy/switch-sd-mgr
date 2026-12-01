// ./src-tauri/src/core/bootimages.rs
//! Boot image packages (BCPKG2 partitions) implied by a firmware package.
//! Operational Notes: read-only. A firmware ships four boot image packages (normal and safe mode,
//! for the two hardware generations); each holds `nx/package2`. A real install writes that file at
//! offset 0x4000 of the normal and safe-mode partitions (main and sub) and leaves everything
//! else in the partition as it was, so bytes after the new package may be stale leftovers.
use super::nand::{Keys, extract_romfs, read_cnmt};
use super::ncmdb::parse_cnmt;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::path::Path;

/// Where the package2 file starts inside a BCPKG2 partition.
pub const PACKAGE2_OFFSET: usize = 0x4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Hardware {
    Erista,
    Mariko,
}

impl Hardware {
    /// Title ids of the (normal, safe mode) boot image packages for this hardware.
    pub fn title_ids(self) -> (u64, u64) {
        match self {
            Hardware::Erista => (0x0100_0000_0000_0819, 0x0100_0000_0000_081a),
            Hardware::Mariko => (0x0100_0000_0000_081b, 0x0100_0000_0000_081c),
        }
    }
}

/// The title ids of the boot image packages (normal, safe mode) an emuMMC uses. Either taken from a hardware generation (`Hardware`, an explicit
/// choice) or, for the product's own route, DISCOVERED from the emuMMC itself (`fwinstall::discover_boot_titles`: the package2 bytes in its
/// boot partitions equal the `nx/package2` of exactly one registered boot image package), which never needs a hardware name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BootTitles {
    pub normal: u64,
    pub safe: u64,
}

impl From<Hardware> for BootTitles {
    fn from(hardware: Hardware) -> Self {
        let (normal, safe) = hardware.title_ids();
        Self { normal, safe }
    }
}

impl BootTitles {
    /// The boot image packages a firmware ships for normal start-up.
    pub const NORMAL_CANDIDATES: [u64; 2] = [0x0100_0000_0000_0819, 0x0100_0000_0000_081b];
    /// The boot image packages a firmware ships for safe mode.
    pub const SAFE_CANDIDATES: [u64; 2] = [0x0100_0000_0000_081a, 0x0100_0000_0000_081c];
}

/// What the discovery of one boot image package concluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootChoice {
    /// Exactly one candidate's installed package2 equals what the boot partition holds.
    Found(u64),
    /// None of them does (or none could be read): nothing is proven.
    NoMatch,
    /// More than one does (the candidates cannot be told apart): nothing is proven.
    Ambiguous(Vec<u64>),
}

/// The pure decision of the discovery: `(title id, its installed package2 equals the partition's)` for every candidate that could be read.
pub fn choose_unique(candidates: &[(u64, bool)]) -> BootChoice {
    let matching: Vec<u64> = candidates
        .iter()
        .filter(|(_, equal)| *equal)
        .map(|(id, _)| *id)
        .collect();
    match matching.as_slice() {
        [] => BootChoice::NoMatch,
        [one] => BootChoice::Found(*one),
        _ => BootChoice::Ambiguous(matching),
    }
}

/// Reads `nx/package2` of the boot image package with `title_id` from an unpacked firmware folder.
pub fn package2_from_folder(dir: &Path, keys: &Keys, title_id: u64) -> Result<Vec<u8>> {
    boot_file_from_folder(dir, keys, title_id, "nx/package2")
}

/// Reads `nx/package1` of the boot image package with `title_id`.
pub fn package1_from_folder(dir: &Path, keys: &Keys, title_id: u64) -> Result<Vec<u8>> {
    boot_file_from_folder(dir, keys, title_id, "nx/package1")
}

fn boot_file_from_folder(dir: &Path, keys: &Keys, title_id: u64, wanted: &str) -> Result<Vec<u8>> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !name.ends_with(".cnmt.nca") {
            continue;
        }
        let mut file = std::fs::File::open(&path)?;
        let Some(raw) = read_cnmt(&mut file, keys)? else {
            continue;
        };
        let cnmt = parse_cnmt(&raw)?;
        if cnmt.title_id != title_id {
            continue;
        }
        let data = cnmt
            .contents
            .iter()
            .find(|record| record.content_type == 2)
            .ok_or_else(|| anyhow!("boot image package {title_id:016x} has no data content"))?;
        let nca_path = dir.join(format!("{}.nca", hex::encode(data.id)));
        let mut nca = std::fs::File::open(&nca_path)?;
        let mut files = extract_romfs(&mut nca, keys, 64 * 1024 * 1024)?;
        return files
            .remove(wanted)
            .ok_or_else(|| anyhow!("boot image package {title_id:016x} holds no {wanted}"));
    }
    bail!("boot image package {title_id:016x} is not in the firmware folder")
}

/// BOOT0 and BOOT1 of a partition-based emuMMC sit 8 MiB and 4 MiB before the GPP image.
pub const BOOT0_BEHIND_GPP: u64 = 0x80_0000;
pub const BOOT1_BEHIND_GPP: u64 = 0x40_0000;
/// Where a real install puts package1: the normal one twice in BOOT0, the safe-mode one twice in
/// BOOT1. Hekate reads the emuMMC's own BOOT0 package1 to pick keys for the package2 it loads,
/// so a package2 from a newer firmware with an older package1 fails with "pkg1/pkg2 mismatch".
pub const NORMAL_PACKAGE1_IN_BOOT0: [u64; 2] = [0x10_0000, 0x14_0000];
pub const SAFE_PACKAGE1_IN_BOOT1: [u64; 2] = [0x0, 0x4_0000];

/// (absolute file offset, bytes) for every package1 copy, given the GPP image's offset in the file.
pub fn package1_writes<'a>(
    gpp_base: u64,
    normal: &'a [u8],
    safe: &'a [u8],
) -> Result<Vec<(u64, &'a [u8])>> {
    if gpp_base < BOOT0_BEHIND_GPP {
        bail!("the image is too small to hold BOOT0 before the GPP");
    }
    let boot0 = gpp_base - BOOT0_BEHIND_GPP;
    let boot1 = gpp_base - BOOT1_BEHIND_GPP;
    let mut out = Vec::new();
    out.extend(NORMAL_PACKAGE1_IN_BOOT0.iter().map(|o| (boot0 + o, normal)));
    out.extend(SAFE_PACKAGE1_IN_BOOT1.iter().map(|o| (boot1 + o, safe)));
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct PartitionCheck {
    pub partition: String,
    /// The package2 sits at 0x4000 exactly as in the firmware.
    pub package_matches: bool,
    /// Bytes before the package are all zero.
    pub header_zero: bool,
    /// Non-zero bytes after the package (stale leftovers a real install leaves in place).
    pub leftover_bytes_after: usize,
}

/// Compares one raw BCPKG2 partition with the package2 it should hold.
pub fn check_partition(name: &str, partition: &[u8], package2: &[u8]) -> PartitionCheck {
    let end = PACKAGE2_OFFSET + package2.len();
    PartitionCheck {
        partition: name.to_string(),
        package_matches: partition.get(PACKAGE2_OFFSET..end) == Some(package2),
        header_zero: partition
            .get(..PACKAGE2_OFFSET)
            .is_some_and(|head| head.iter().all(|b| *b == 0)),
        leftover_bytes_after: partition
            .get(end..)
            .map_or(0, |tail| tail.iter().filter(|b| **b != 0).count()),
    }
}

/// The bytes a partition should hold after installing `package2`: the new package at 0x4000 and
/// everything else exactly as `current` had it (matching what a real install leaves behind).
pub fn apply_package2(current: &[u8], package2: &[u8]) -> Result<Vec<u8>> {
    let end = PACKAGE2_OFFSET + package2.len();
    if end > current.len() {
        bail!("package2 does not fit the partition");
    }
    let mut out = current.to_vec();
    out[PACKAGE2_OFFSET..end].copy_from_slice(package2);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_placed_at_0x4000_and_the_rest_is_kept() {
        let mut current = vec![0u8; 0x10000];
        current[0x8000] = 7; // stale byte after the new package
        let package = vec![5u8; 0x1000];
        let out = apply_package2(&current, &package).unwrap();
        let check = check_partition("BCPKG2-1-Normal-Main", &out, &package);
        assert!(check.package_matches && check.header_zero);
        assert_eq!(check.leftover_bytes_after, 1);
        assert!(apply_package2(&current, &vec![1u8; 0x20000]).is_err());
    }

    #[test]
    fn package1_copies_land_where_a_real_install_puts_them() {
        let gpp = 25_165_824u64; // 24 MiB: reserved 16 MiB + BOOT0 + BOOT1 before the GPP
        let writes = package1_writes(gpp, &[1u8; 4], &[2u8; 4]).unwrap();
        let offsets: Vec<u64> = writes.iter().map(|(o, _)| *o).collect();
        assert_eq!(
            offsets,
            vec![
                16 * 1024 * 1024 + 0x10_0000,
                16 * 1024 * 1024 + 0x14_0000,
                20 * 1024 * 1024,
                20 * 1024 * 1024 + 0x4_0000
            ]
        );
        assert_eq!(writes[0].1, &[1u8; 4]);
        assert_eq!(writes[2].1, &[2u8; 4]);
        assert!(package1_writes(1024, &[], &[]).is_err());
    }

    #[test]
    fn the_discovery_accepts_exactly_one_matching_package_and_refuses_none_or_several() {
        let (a, b) = (
            BootTitles::NORMAL_CANDIDATES[0],
            BootTitles::NORMAL_CANDIDATES[1],
        );
        assert_eq!(
            choose_unique(&[(a, false), (b, true)]),
            BootChoice::Found(b)
        );
        assert_eq!(
            choose_unique(&[(a, false), (b, false)]),
            BootChoice::NoMatch
        );
        assert_eq!(choose_unique(&[]), BootChoice::NoMatch);
        assert_eq!(
            choose_unique(&[(a, true), (b, true)]),
            BootChoice::Ambiguous(vec![a, b])
        );
        assert_eq!(
            BootTitles::from(Hardware::Mariko).safe,
            BootTitles::SAFE_CANDIDATES[1]
        );
    }

    #[test]
    fn hardware_selects_the_boot_image_titles() {
        assert_eq!(Hardware::Mariko.title_ids().0, 0x0100_0000_0000_081b);
        assert_eq!(Hardware::Erista.title_ids().1, 0x0100_0000_0000_081a);
    }
}
