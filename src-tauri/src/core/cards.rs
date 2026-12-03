// ./src-tauri/src/core/cards.rs
//! Read-only listing of the USB cards attached to the computer, by label and role.
//! Operational Notes: device letters (`/dev/sdc`) change whenever a card is replugged, so nothing
//! should address a card by letter from memory. This lists what is attached right now (Linux, through
//! `lsblk`), classifies each disk (main card, test card, RCM loader, other) and shows whether it
//! carries an emuMMC partition (MBR type 0xe0) and where it is mounted. It never opens a device.
use super::nandstore;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CardPartition {
    pub device: String,
    pub label: Option<String>,
    pub fstype: Option<String>,
    pub size_bytes: u64,
    pub mounted_at: Vec<String>,
    pub emummc_partition: bool,
    /// Size of the file system on a mounted partition (None when it is not mounted or unreadable).
    pub total_bytes: Option<u64>,
    /// Free bytes of the file system on a mounted partition (None when it is not mounted or unreadable).
    pub free_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub device: String,
    pub size_bytes: u64,
    pub model: Option<String>,
    /// main_card, test_card, rcm_loader, switch_card or other.
    pub role: &'static str,
    pub partitions: Vec<CardPartition>,
    /// File system size of the card's mounted partitions added up (None when none is mounted).
    pub total_bytes: Option<u64>,
    /// Free bytes of the card's mounted partitions added up (None when none is mounted).
    pub free_bytes: Option<u64>,
}

/// The card as JSON on every face (GUI, CLI, MCP): the fields above plus `app_may_write`, the answer of the one
/// main-card switch (`core/guard.rs`) for this card: false only for the main card while that switch is on. It is
/// not the whole story (a card must also be a mounted Switch card); the care commands say the rest.
impl Serialize for Card {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("Card", 8)?;
        out.serialize_field("device", &self.device)?;
        out.serialize_field("size_bytes", &self.size_bytes)?;
        out.serialize_field("model", &self.model)?;
        out.serialize_field("role", &self.role)?;
        out.serialize_field("partitions", &self.partitions)?;
        out.serialize_field("total_bytes", &self.total_bytes)?;
        out.serialize_field("free_bytes", &self.free_bytes)?;
        out.serialize_field(
            "app_may_write",
            &super::guard::write_refusal_code(self.role == "main_card").is_none(),
        )?;
        out.end()
    }
}

const TEST_LABELS: [&str; 2] = ["SWITCHTEST", "TESTSD"];
const RCM_LOADER_MAX_BYTES: u64 = 64 * 1024 * 1024;

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn number(value: &Value, key: &str) -> u64 {
    match value.get(key) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn mounts(value: &Value) -> Vec<String> {
    if let Some(list) = value.get("mountpoints").and_then(Value::as_array) {
        return list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    text(value, "mountpoint").into_iter().collect()
}

/// Parses `lsblk -J -b -o NAME,PATH,SIZE,TYPE,TRAN,LABEL,FSTYPE,PARTTYPE,MOUNTPOINTS,MODEL` output.
pub fn parse_lsblk(json: &str, main_label: &str) -> Result<Vec<Card>> {
    let root: Value = serde_json::from_str(json).context("lsblk did not return JSON")?;
    let disks = root
        .get("blockdevices")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("lsblk output has no blockdevices"))?;
    let mut cards = Vec::new();
    for disk in disks {
        if text(disk, "tran").as_deref() != Some("usb")
            || text(disk, "type").as_deref() != Some("disk")
        {
            continue;
        }
        let device = text(disk, "path").or_else(|| text(disk, "name").map(|n| format!("/dev/{n}")));
        let Some(device) = device else { continue };
        let size_bytes = number(disk, "size");
        let mut partitions: Vec<CardPartition> = disk
            .get("children")
            .and_then(Value::as_array)
            .map(|children| {
                children
                    .iter()
                    .map(|part| CardPartition {
                        device: text(part, "path")
                            .or_else(|| text(part, "name").map(|n| format!("/dev/{n}")))
                            .unwrap_or_default(),
                        label: text(part, "label"),
                        fstype: text(part, "fstype"),
                        size_bytes: number(part, "size"),
                        mounted_at: mounts(part),
                        emummc_partition: text(part, "parttype")
                            .is_some_and(|t| t.eq_ignore_ascii_case("0xe0")),
                        total_bytes: None,
                        free_bytes: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if partitions.is_empty()
            && (text(disk, "fstype").is_some() || text(disk, "label").is_some())
        {
            // A card formatted without a partition table.
            partitions.push(CardPartition {
                device: device.clone(),
                label: text(disk, "label"),
                fstype: text(disk, "fstype"),
                size_bytes,
                mounted_at: mounts(disk),
                emummc_partition: false,
                total_bytes: None,
                free_bytes: None,
            });
        }
        let role = role_of(&partitions, size_bytes, main_label);
        cards.push(Card {
            device,
            size_bytes,
            model: text(disk, "model"),
            role,
            partitions,
            total_bytes: None,
            free_bytes: None,
        });
    }
    Ok(cards)
}

/// Classifies a card from its label, size and partitions (shared by every platform backend).
fn role_of(partitions: &[CardPartition], size_bytes: u64, main_label: &str) -> &'static str {
    let has_label = |wanted: &dyn Fn(&str) -> bool| {
        partitions
            .iter()
            .any(|p| p.label.as_deref().is_some_and(wanted))
    };
    if has_label(&|l| l == main_label) {
        "main_card"
    } else if has_label(&|l| TEST_LABELS.contains(&l)) {
        "test_card"
    } else if size_bytes <= RCM_LOADER_MAX_BYTES {
        "rcm_loader"
    } else if partitions.iter().any(|p| p.emummc_partition) {
        "switch_card"
    } else {
        "other"
    }
}

/// Maps the platform layer's disks to cards: USB disks only, with their role.
pub fn cards_from_disks(disks: &[crate::platform::DiskInfo], main_label: &str) -> Vec<Card> {
    disks
        .iter()
        .filter(|d| d.usb)
        .map(|disk| {
            let partitions: Vec<CardPartition> = disk
                .partitions
                .iter()
                .map(|p| CardPartition {
                    device: p.path.clone(),
                    label: p.label.clone(),
                    fstype: p.fstype.clone(),
                    size_bytes: p.size_bytes,
                    mounted_at: p.mounted_at.clone(),
                    emummc_partition: p.is_emummc(),
                    total_bytes: None,
                    free_bytes: None,
                })
                .collect();
            Card {
                device: disk.path.clone(),
                size_bytes: disk.size_bytes,
                model: disk.model.clone(),
                role: role_of(&partitions, disk.size_bytes, main_label),
                partitions,
                total_bytes: None,
                free_bytes: None,
            }
        })
        .collect()
}

/// Lists the USB cards attached right now, on Linux, Windows and macOS, without external tools
/// (Linux reads sysfs, udev and the mount table; macOS parses `diskutil`; Windows uses the Win32
/// disk APIs). Only a Linux system without a udev database falls back to `lsblk`.
pub fn list_cards(main_label: &str) -> Result<Vec<Card>> {
    match crate::platform::enumerate_disks() {
        Ok(disks) => Ok(cards_from_disks(&disks, main_label)),
        Err(error)
            if error.kind() == std::io::ErrorKind::Unsupported && cfg!(target_os = "linux") =>
        {
            list_cards_with_lsblk(main_label)
        }
        Err(error) => Err(anyhow!("cannot list the attached cards: {error}")),
    }
}

fn add(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x + y),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Fills in the file system size and free space of every mounted partition, and the card's totals
/// (the mounted partitions added up). A partition that is not mounted, or whose numbers the platform
/// cannot report, stays `None`: unknown is never shown as zero.
pub fn fill_space(cards: &mut [Card], probe: &dyn super::preflight::VolumeProbe) {
    for card in cards {
        let (mut total, mut free) = (None::<u64>, None::<u64>);
        for partition in &mut card.partitions {
            let Some(mount) = partition.mounted_at.first() else {
                continue;
            };
            let info = probe.probe(std::path::Path::new(mount));
            partition.total_bytes = info.total_bytes;
            partition.free_bytes = info.free_bytes;
            total = add(total, info.total_bytes);
            free = add(free, info.free_bytes);
        }
        card.total_bytes = total;
        card.free_bytes = free;
    }
}

/// The old Linux path, kept as the fallback for systems with no udev database.
fn list_cards_with_lsblk(main_label: &str) -> Result<Vec<Card>> {
    let output = std::process::Command::new("lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,PATH,SIZE,TYPE,TRAN,LABEL,FSTYPE,PARTTYPE,MOUNTPOINTS,MODEL",
        ])
        .output()
        .context("Unable to run lsblk")?;
    if !output.status.success() {
        bail!("lsblk failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    parse_lsblk(&String::from_utf8_lossy(&output.stdout), main_label)
}

/// Prefix that makes a `--image` argument mean "the emuMMC on the card with this label".
pub const CARD_REF_PREFIX: &str = "card:";

/// A card's emuMMC located by label: read the whole device at `base_offset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmummcLocation {
    pub device: String,
    pub sector: u64,
    pub base_offset: u64,
}

/// The label in a `card:LABEL` argument, or None when the argument is an ordinary path.
pub fn card_ref(argument: &str) -> Option<&str> {
    argument
        .strip_prefix(CARD_REF_PREFIX)
        .filter(|l| !l.is_empty())
}

/// Start sector of the emuMMC, from the text of `emuMMC/emummc.ini` (`sector = 0x...`).
pub fn emummc_sector_from_ini(text: &str) -> Option<u64> {
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_section = name.eq_ignore_ascii_case("emummc");
        } else if in_section
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("sector")
        {
            let digits = value
                .trim()
                .trim_start_matches("0x")
                .trim_start_matches("0X");
            return u64::from_str_radix(digits, 16).ok();
        }
    }
    None
}

/// Finds the card whose FAT partition carries `label` and locates its partition-based emuMMC.
/// `read_ini` returns the text of `emuMMC/emummc.ini` below a mount point. Pure, so it is testable.
pub fn locate_emummc(
    cards: &[Card],
    label: &str,
    read_ini: impl Fn(&str) -> Option<String>,
) -> Result<EmummcLocation> {
    let card = cards
        .iter()
        .find(|c| {
            c.partitions.iter().any(|p| {
                p.label
                    .as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case(label))
            })
        })
        .ok_or_else(|| {
            anyhow!("No attached USB card has a partition labelled \"{label}\" (see `cards`)")
        })?;
    if !card.partitions.iter().any(|p| p.emummc_partition) {
        bail!("The card labelled \"{label}\" has no emuMMC partition");
    }
    let mount = card
        .partitions
        .iter()
        .filter(|p| p.label.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(label)))
        .find_map(|p| p.mounted_at.first())
        .ok_or_else(|| anyhow!("The card labelled \"{label}\" is not mounted, so emummc.ini cannot be read; mount it first"))?;
    let text =
        read_ini(mount).ok_or_else(|| anyhow!("Unable to read emuMMC/emummc.ini on {mount}"))?;
    let sector = emummc_sector_from_ini(&text)
        .ok_or_else(|| anyhow!("emuMMC/emummc.ini on {mount} has no valid sector"))?;
    Ok(EmummcLocation {
        device: card.device.clone(),
        sector,
        base_offset: super::nand::emummc_gpp_offset(sector),
    })
}

// ---------------------------------------------------------------------------------------------
// Finding a card's emuMMC of either kind

/// Where a card's emuMMC is, whichever way the card keeps it.
#[derive(Debug, Clone)]
pub struct NandLocation {
    /// `RawPartition` (a type 0xE0 partition) or `SplitFiles` (files on the FAT partition).
    pub kind: nandstore::NandKind,
    /// The path that names the storage to the rest of the engine: the card's device for a partition, the first part file (`.../eMMC/00`) for files.
    pub device: String,
    /// Where the GPP starts in what `device` names: `emummc_gpp_offset(sector)` for a partition, `GPP_OFFSET` for files.
    pub base_offset: u64,
    /// The card's whole disk (the device of the card, whichever layout).
    pub disk: String,
    /// The root of the card's FAT partition.
    pub mount: String,
    pub found: nandstore::Found,
}

/// Why a card's emuMMC could not be located.
#[derive(Debug, Clone)]
pub enum LocateFailure {
    /// No attached USB card has a partition with this label.
    NoSuchCard(String),
    /// The card's FAT partition is not mounted, so `emummc.ini` cannot be read.
    NotMounted(String),
    /// The card has no emuMMC of either kind.
    NoEmummc(String),
    /// The card has one, but it cannot be used (the reason is exact).
    Unusable(String, nandstore::LayoutError),
}

impl std::fmt::Display for LocateFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchCard(label) => write!(
                f,
                "No attached USB card has a partition labelled \"{label}\" (see `cards`)"
            ),
            Self::NotMounted(label) => write!(
                f,
                "The card labelled \"{label}\" is not mounted, so emummc.ini cannot be read; mount it first"
            ),
            Self::NoEmummc(label) => write!(
                f,
                "The card labelled \"{label}\" has no emuMMC (no emuMMC partition and no emuMMC files)"
            ),
            Self::Unusable(label, error) => write!(
                f,
                "The card labelled \"{label}\" has an emuMMC that cannot be used: {error}"
            ),
        }
    }
}

impl std::error::Error for LocateFailure {}

fn partition_labelled<'a>(card: &'a Card, label: &str) -> Option<&'a CardPartition> {
    card.partitions.iter().find(|p| {
        p.label
            .as_deref()
            .is_some_and(|l| l.trim().eq_ignore_ascii_case(label.trim()))
    })
}

/// Finds the card whose FAT partition carries `label` and locates its emuMMC, partition-based or file-based, from `emuMMC/emummc.ini` and the
/// markers in the folder it names. Reads the card's mounted files (never the device).
pub fn locate_nand(cards: &[Card], label: &str) -> Result<NandLocation, LocateFailure> {
    let card = cards
        .iter()
        .find(|c| partition_labelled(c, label).is_some())
        .ok_or_else(|| LocateFailure::NoSuchCard(label.to_string()))?;
    let data = partition_labelled(card, label).expect("the card was chosen by this label");
    let mount = data
        .mounted_at
        .first()
        .ok_or_else(|| LocateFailure::NotMounted(label.to_string()))?;
    let has_partition = card.partitions.iter().any(|p| p.emummc_partition);
    match nandstore::discover(Path::new(mount), has_partition) {
        nandstore::Discovery::Absent => Err(LocateFailure::NoEmummc(label.to_string())),
        nandstore::Discovery::Broken(error) => {
            Err(LocateFailure::Unusable(label.to_string(), error))
        }
        nandstore::Discovery::Found(found) => {
            let (device, base_offset) = match (&found.kind, &found.split, found.sector) {
                (nandstore::NandKind::SplitFiles, Some(split), _) => (
                    split.first_part().display().to_string(),
                    nandstore::GPP_OFFSET,
                ),
                (_, _, Some(sector)) => {
                    (card.device.clone(), super::nand::emummc_gpp_offset(sector))
                }
                _ => return Err(LocateFailure::NoEmummc(label.to_string())),
            };
            Ok(NandLocation {
                kind: found.kind,
                device,
                base_offset,
                disk: card.device.clone(),
                mount: mount.clone(),
                found: *found,
            })
        }
    }
}

/// A card that carries Switch files but no emuMMC partition (a file-based emuMMC, or only the start-up files) is still a Switch card: this raises
/// the role of such a card from `other` to `switch_card`, from what is on its mounted FAT partition. Cards with another role are left alone.
pub fn fill_roles(cards: &mut [Card]) {
    for card in cards.iter_mut().filter(|c| c.role == "other") {
        let has_partition = card.partitions.iter().any(|p| p.emummc_partition);
        let looks_like_switch = card
            .partitions
            .iter()
            .filter(|p| !p.emummc_partition)
            .filter_map(|p| p.mounted_at.first())
            .any(|mount| {
                let root = Path::new(mount);
                !matches!(
                    nandstore::discover(root, has_partition),
                    nandstore::Discovery::Absent
                ) || root.join("atmosphere").is_dir()
                    || root.join("bootloader").is_dir()
            });
        if looks_like_switch {
            card.role = "switch_card";
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"blockdevices":[
      {"name":"sda","path":"/dev/sda","size":1024000000000,"type":"disk","tran":"sata","children":[{"name":"sda1","path":"/dev/sda1","size":1073741824,"fstype":"vfat","mountpoints":["/boot/efi"]}]},
      {"name":"sdc","path":"/dev/sdc","size":2097152,"type":"disk","tran":"usb","fstype":"vfat","label":"B25C-47E5","mountpoints":["/run/media/u/B25C-47E5"]},
      {"name":"sdd","path":"/dev/sdd","size":512000000000,"type":"disk","tran":"usb","model":"Card Reader","children":[
        {"name":"sdd1","path":"/dev/sdd1","size":481000000000,"label":"SWITCH SD","fstype":"vfat","parttype":"0xc","mountpoints":["/run/media/u/SWITCH SD"]},
        {"name":"sdd2","path":"/dev/sdd2","size":31300000000,"parttype":"0xe0","mountpoints":[null]}]},
      {"name":"sde","path":"/dev/sde","size":62534975488,"type":"disk","tran":"usb","children":[
        {"name":"sde1","path":"/dev/sde1","size":31200000000,"label":"SWITCHTEST","fstype":"vfat","parttype":"0xc"},
        {"name":"sde2","path":"/dev/sde2","size":31300000000,"parttype":"0xe0"}]}
    ]}"#;

    #[test]
    fn usb_cards_are_listed_with_their_roles_and_internal_disks_are_ignored() {
        let cards = parse_lsblk(SAMPLE, "SWITCH SD").unwrap();
        let roles: Vec<(&str, &str)> = cards.iter().map(|c| (c.device.as_str(), c.role)).collect();
        assert_eq!(
            roles,
            vec![
                ("/dev/sdc", "rcm_loader"),
                ("/dev/sdd", "main_card"),
                ("/dev/sde", "test_card"),
            ]
        );
    }

    #[test]
    fn emummc_partitions_and_mounts_are_reported() {
        let cards = parse_lsblk(SAMPLE, "SWITCH SD").unwrap();
        let main = &cards[1];
        assert!(main.partitions[1].emummc_partition && !main.partitions[0].emummc_partition);
        assert_eq!(
            main.partitions[0].mounted_at,
            vec!["/run/media/u/SWITCH SD"]
        );
        assert!(main.partitions[1].mounted_at.is_empty());
        assert_eq!(cards[0].partitions[0].label.as_deref(), Some("B25C-47E5"));
    }

    #[test]
    fn a_differently_named_main_card_is_found_by_its_configured_label() {
        let cards = parse_lsblk(SAMPLE, "OTHER").unwrap();
        assert_eq!(cards[1].role, "switch_card");
        assert!(parse_lsblk("not json", "x").is_err());
    }

    #[test]
    fn the_listing_says_whether_the_app_may_write_each_card() {
        let cards = parse_lsblk(SAMPLE, "SWITCH SD").unwrap();
        let main = cards.iter().find(|c| c.role == "main_card").unwrap();
        // Lifted (the shipped state): the main card is a card like any other for this question.
        assert_eq!(serde_json::to_value(main).unwrap()["app_may_write"], true);
        {
            let _lock = super::super::guard::lock_on_for_test();
            assert_eq!(serde_json::to_value(main).unwrap()["app_may_write"], false);
            let other = cards.iter().find(|c| c.role != "main_card").unwrap();
            assert_eq!(serde_json::to_value(other).unwrap()["app_may_write"], true);
        }
    }

    #[test]
    fn card_refs_are_recognised() {
        assert_eq!(card_ref("card:SWITCHTEST"), Some("SWITCHTEST"));
        assert_eq!(card_ref("card:"), None);
        assert_eq!(card_ref("/dev/sde"), None);
    }

    #[test]
    fn the_sector_is_read_from_the_emummc_section_only() {
        let ini =
            "[other]\nsector=0x1\n[emummc]\nenabled=1\nsector = 0x3a30000\npath=emuMMC/RAW1\n";
        assert_eq!(emummc_sector_from_ini(ini), Some(0x3a30000));
        assert_eq!(emummc_sector_from_ini("[emummc]\nenabled=1\n"), None);
        assert_eq!(emummc_sector_from_ini("[other]\nsector=0x1\n"), None);
    }

    #[test]
    fn a_label_locates_the_card_device_and_the_gpp_offset() {
        let cards = parse_lsblk(SAMPLE, "SWITCH SD").unwrap();
        let ini = |_: &str| Some("[emummc]\nsector=0x3a30000\n".to_string());
        // SWITCHTEST is not mounted in the sample, so it cannot be read.
        assert!(locate_emummc(&cards, "SWITCHTEST", ini).is_err());
        let found = locate_emummc(&cards, "switch sd", ini).unwrap();
        assert_eq!(found.device, "/dev/sdd");
        assert_eq!(found.base_offset, (0x3a30000 + 0x4000) * 512);
        assert!(locate_emummc(&cards, "NOPE", ini).is_err());
        // A card without an emuMMC partition is refused.
        assert!(locate_emummc(&cards, "B25C-47E5", ini).is_err());
    }

    /// A card with one FAT partition mounted at `mount` (and a type 0xE0 partition when `partition` is set).
    fn fake_card(label: &str, mount: &Path, partition: bool, role: &'static str) -> Card {
        let mut partitions = vec![CardPartition {
            device: "/dev/fake1".into(),
            label: Some(label.into()),
            fstype: Some("vfat".into()),
            size_bytes: 1 << 30,
            mounted_at: vec![mount.display().to_string()],
            emummc_partition: false,
            total_bytes: None,
            free_bytes: None,
        }];
        if partition {
            partitions.push(CardPartition {
                device: "/dev/fake2".into(),
                label: None,
                fstype: None,
                size_bytes: 1 << 30,
                mounted_at: vec![],
                emummc_partition: true,
                total_bytes: None,
                free_bytes: None,
            });
        }
        Card {
            device: "/dev/fake".into(),
            size_bytes: 2 << 30,
            model: None,
            role,
            partitions,
            total_bytes: None,
            free_bytes: None,
        }
    }

    fn temp_card(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-cards-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("emuMMC/SD00/eMMC")).unwrap();
        dir
    }

    fn write_files_emummc(dir: &Path, parts: &[usize]) {
        std::fs::write(
            dir.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nnintendo_path=emuMMC/SD00/Nintendo\n",
        )
        .unwrap();
        std::fs::write(dir.join("emuMMC/SD00/file_based"), b"").unwrap();
        let emmc = dir.join("emuMMC/SD00/eMMC");
        std::fs::write(emmc.join("BOOT0"), vec![0u8; 4 << 20]).unwrap();
        std::fs::write(emmc.join("BOOT1"), vec![0u8; 4 << 20]).unwrap();
        for (i, len) in parts.iter().enumerate() {
            std::fs::write(emmc.join(format!("{i:02}")), vec![0u8; *len]).unwrap();
        }
    }

    #[test]
    fn a_card_with_files_is_located_by_its_first_part_and_the_fixed_gpp_offset() {
        let dir = temp_card("files");
        write_files_emummc(&dir, &[4096 * 4, 4096 * 2]);
        let cards = [fake_card("SWITCH2", &dir, false, "other")];
        let found = locate_nand(&cards, "switch2").unwrap();
        assert_eq!(found.kind, nandstore::NandKind::SplitFiles);
        assert!(found.device.ends_with("eMMC/00"), "{}", found.device);
        assert_eq!(found.base_offset, nandstore::GPP_OFFSET);
        assert_eq!(found.base_offset, super::super::nand::emummc_gpp_offset(0));
        assert_eq!(found.disk, "/dev/fake");
    }

    #[test]
    fn a_card_with_a_partition_is_still_located_by_its_device_and_sector() {
        let dir = temp_card("raw");
        std::fs::write(
            dir.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x3a30000\npath=emuMMC/RAW1\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("emuMMC/RAW1")).unwrap();
        std::fs::write(dir.join("emuMMC/RAW1/raw_based"), b"RAW1").unwrap();
        let cards = [fake_card("SWITCHTEST", &dir, true, "test_card")];
        let found = locate_nand(&cards, "SWITCHTEST").unwrap();
        assert_eq!(found.kind, nandstore::NandKind::RawPartition);
        assert_eq!(found.device, "/dev/fake");
        assert_eq!(found.base_offset, (0x3a30000 + 0x4000) * 512);
    }

    #[test]
    fn a_missing_a_broken_and_an_absent_emummc_are_told_apart_in_plain_words() {
        let none = temp_card("none");
        std::fs::remove_dir_all(none.join("emuMMC")).unwrap();
        let cards = [fake_card("SWITCH2", &none, false, "other")];
        assert!(matches!(
            locate_nand(&cards, "SWITCH2"),
            Err(LocateFailure::NoEmummc(_))
        ));
        let text = locate_nand(&cards, "SWITCH2").unwrap_err().to_string();
        assert!(text.contains("has no emuMMC"), "{text}");
        assert!(matches!(
            locate_nand(&cards, "NOPE"),
            Err(LocateFailure::NoSuchCard(_))
        ));
        // Files with a gap: the card has an emuMMC, but it cannot be used, and the reason is exact.
        let broken = temp_card("broken");
        write_files_emummc(&broken, &[4096 * 4]);
        std::fs::rename(
            broken.join("emuMMC/SD00/eMMC/00"),
            broken.join("emuMMC/SD00/eMMC/02"),
        )
        .unwrap();
        let cards = [fake_card("SWITCH2", &broken, false, "other")];
        let error = locate_nand(&cards, "SWITCH2").unwrap_err();
        assert!(matches!(&error, LocateFailure::Unusable(_, e) if e.code == "gap"));
        assert!(
            error
                .to_string()
                .contains("has an emuMMC that cannot be used")
        );
        // Not mounted.
        let mut unmounted = fake_card("SWITCH2", &none, false, "other");
        unmounted.partitions[0].mounted_at.clear();
        assert!(matches!(
            locate_nand(&[unmounted], "SWITCH2"),
            Err(LocateFailure::NotMounted(_))
        ));
    }

    #[test]
    fn a_card_with_switch_files_but_no_partition_becomes_a_switch_card() {
        let files = temp_card("role-files");
        write_files_emummc(&files, &[4096 * 4]);
        let startup = temp_card("role-startup");
        std::fs::remove_dir_all(startup.join("emuMMC")).unwrap();
        std::fs::create_dir_all(startup.join("atmosphere")).unwrap();
        let plain = temp_card("role-plain");
        std::fs::remove_dir_all(plain.join("emuMMC")).unwrap();
        let mut cards = [
            fake_card("A", &files, false, "other"),
            fake_card("B", &startup, false, "other"),
            fake_card("C", &plain, false, "other"),
            fake_card("D", &files, false, "test_card"),
        ];
        fill_roles(&mut cards);
        let roles: Vec<&str> = cards.iter().map(|c| c.role).collect();
        assert_eq!(roles, ["switch_card", "switch_card", "other", "test_card"]);
    }
    #[test]
    fn free_space_is_filled_for_mounted_partitions_and_summed_per_card() {
        use crate::core::preflight::{VolumeInfo, VolumeProbe};
        struct Fake;
        impl VolumeProbe for Fake {
            fn probe(&self, root: &std::path::Path) -> VolumeInfo {
                match root.to_str() {
                    Some("/run/media/u/SWITCH SD") => VolumeInfo {
                        total_bytes: Some(480),
                        free_bytes: Some(100),
                        ..Default::default()
                    },
                    // The reader answers but cannot tell the free space.
                    Some("/run/media/u/B25C-47E5") => VolumeInfo {
                        total_bytes: Some(2),
                        free_bytes: None,
                        ..Default::default()
                    },
                    _ => VolumeInfo::default(),
                }
            }
        }
        let mut cards = parse_lsblk(SAMPLE, "SWITCH SD").unwrap();
        fill_space(&mut cards, &Fake);
        let by_device = |d: &str| cards.iter().find(|c| c.device == d).unwrap();
        let main = by_device("/dev/sdd");
        assert_eq!((main.total_bytes, main.free_bytes), (Some(480), Some(100)));
        assert_eq!(main.partitions[0].free_bytes, Some(100));
        assert_eq!(
            main.partitions[1].free_bytes, None,
            "an unmounted partition is unknown"
        );
        let reader = by_device("/dev/sdc");
        assert_eq!((reader.total_bytes, reader.free_bytes), (Some(2), None));
        let unmounted = by_device("/dev/sde");
        assert_eq!((unmounted.total_bytes, unmounted.free_bytes), (None, None));
        let json = serde_json::to_value(unmounted).unwrap();
        assert!(json["free_bytes"].is_null() && json["total_bytes"].is_null());
    }
}
