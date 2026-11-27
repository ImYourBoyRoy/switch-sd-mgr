// ./src-tauri/src/platform/linux.rs
//! Linux disk enumeration without `lsblk`: topology from sysfs, labels / filesystem / partition type
//! from the udev database, mount points from the mount table.
//! Operational Notes: `lsblk` itself is only a reader of these three sources, so reading them directly
//! gives the same answer with no external program. All roots are parameters so the logic is tested
//! against a fake tree; `enumerate()` passes the real ones. When the udev database is absent (a
//! minimal container) `enumerate()` reports `Unsupported` and `core::cards` falls back to `lsblk`.
//! Everything here is read-only and needs no privileges.
use super::{DiskInfo, PartInfo, SECTOR};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Where to read from. `Roots::real()` is the live system.
#[derive(Debug, Clone)]
pub struct Roots {
    pub sys_block: PathBuf,
    pub udev_data: PathBuf,
    pub dev: PathBuf,
    pub mounts: PathBuf,
}

impl Roots {
    pub fn real() -> Self {
        Self {
            sys_block: "/sys/block".into(),
            udev_data: "/run/udev/data".into(),
            dev: "/dev".into(),
            mounts: "/proc/self/mounts".into(),
        }
    }
}

/// Block devices that are never cards.
fn is_virtual(name: &str) -> bool {
    ["loop", "ram", "zram", "dm-", "md", "sr", "nbd", "fd"]
        .iter()
        .any(|p| name.starts_with(p))
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trimmed(path)?.parse().ok()
}

/// Decodes udev's `\xNN` escapes (`ID_FS_LABEL_ENC`).
pub fn decode_udev_escapes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && bytes.get(i + 1) == Some(&b'x')
            && let Some(hex) = text.get(i + 2..i + 4)
            && let Ok(value) = u8::from_str_radix(hex, 16)
        {
            out.push(value);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `E:KEY=VALUE` properties of one udev database entry.
pub fn parse_udev_entry(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.strip_prefix("E:"))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Label, filesystem type and MBR partition type of a udev entry.
fn udev_facts(props: &BTreeMap<String, String>) -> (Option<String>, Option<String>, Option<u8>) {
    let label = props
        .get("ID_FS_LABEL_ENC")
        .map(|v| decode_udev_escapes(v))
        .or_else(|| props.get("ID_FS_LABEL").cloned())
        .filter(|s| !s.is_empty());
    let fstype = props.get("ID_FS_TYPE").cloned().filter(|s| !s.is_empty());
    let kind = props
        .get("ID_PART_ENTRY_TYPE")
        .and_then(|t| t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")))
        .and_then(|h| u8::from_str_radix(h, 16).ok());
    (label, fstype, kind)
}

fn udev_entry(roots: &Roots, block_dir: &Path) -> BTreeMap<String, String> {
    let Some(dev) = read_trimmed(&block_dir.join("dev")) else {
        return BTreeMap::new();
    };
    std::fs::read_to_string(roots.udev_data.join(format!("b{dev}")))
        .map(|t| parse_udev_entry(&t))
        .unwrap_or_default()
}

/// Mount table: device node -> mount points (octal escapes decoded).
pub fn parse_mounts(text: &str) -> BTreeMap<String, Vec<String>> {
    fn unescape(field: &str) -> String {
        let b = field.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\\'
                && let Some(oct) = field.get(i + 1..i + 4)
                && let Ok(v) = u8::from_str_radix(oct, 8)
            {
                out.push(v);
                i += 4;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split(' ');
        if let (Some(dev), Some(mount)) = (fields.next(), fields.next())
            && dev.starts_with('/')
        {
            map.entry(unescape(dev)).or_default().push(unescape(mount));
        }
    }
    map
}

/// Lists every non-virtual disk with its partitions. `usb` tells whether the disk hangs off a USB
/// controller (its sysfs device path passes through a `usb` bus node).
pub fn enumerate_with(roots: &Roots) -> io::Result<Vec<DiskInfo>> {
    if !roots.udev_data.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the udev database is not available",
        ));
    }
    let mounts = std::fs::read_to_string(&roots.mounts)
        .map(|t| parse_mounts(&t))
        .unwrap_or_default();
    let mut names: Vec<String> = std::fs::read_dir(&roots.sys_block)?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !is_virtual(n))
        .collect();
    names.sort();
    let mut disks = Vec::new();
    for name in names {
        let dir = roots.sys_block.join(&name);
        let Some(sectors) = read_u64(&dir.join("size")) else {
            continue;
        };
        let size_bytes = sectors * SECTOR;
        let usb = std::fs::canonicalize(dir.join("device"))
            .map(|p| {
                p.components()
                    .any(|c| c.as_os_str().to_string_lossy().starts_with("usb"))
            })
            .unwrap_or(false);
        let removable = read_u64(&dir.join("removable")) == Some(1);
        // sysfs pads vendor strings with spaces: collapse them, as lsblk shows them.
        let model = read_trimmed(&dir.join("device").join("model"))
            .map(|m| m.split_whitespace().collect::<Vec<_>>().join(" "));
        let disk_path = roots.dev.join(&name).display().to_string();
        let mut partitions = Vec::new();
        let mut children: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("partition").is_file())
            .collect();
        children.sort_by_key(|p| read_u64(&p.join("partition")).unwrap_or(0));
        for child in children {
            let cname = child
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let path = roots.dev.join(&cname).display().to_string();
            let props = udev_entry(roots, &child);
            let (label, fstype, mbr_type) = udev_facts(&props);
            partitions.push(PartInfo {
                index: read_u64(&child.join("partition")).unwrap_or(0) as u32,
                start_bytes: read_u64(&child.join("start")).unwrap_or(0) * SECTOR,
                size_bytes: read_u64(&child.join("size")).unwrap_or(0) * SECTOR,
                mounted_at: mounts.get(&path).cloned().unwrap_or_default(),
                path,
                label,
                fstype,
                mbr_type,
            });
        }
        if partitions.is_empty() {
            // A card formatted without a partition table: the disk itself holds the filesystem.
            let props = udev_entry(roots, &dir);
            let (label, fstype, _) = udev_facts(&props);
            if label.is_some() || fstype.is_some() {
                partitions.push(PartInfo {
                    index: 0,
                    start_bytes: 0,
                    size_bytes,
                    mounted_at: mounts.get(&disk_path).cloned().unwrap_or_default(),
                    path: disk_path.clone(),
                    label,
                    fstype,
                    mbr_type: None,
                });
            }
        }
        disks.push(DiskInfo {
            path: disk_path,
            size_bytes,
            model,
            usb,
            removable,
            partitions,
        });
    }
    Ok(disks)
}

/// The live system.
pub fn enumerate() -> io::Result<Vec<DiskInfo>> {
    enumerate_with(&Roots::real())
}

/// Re-reads the mount state of one partition node right before a write (a card could have been
/// mounted since the first check).
pub fn is_mounted(partition_path: &str) -> bool {
    std::fs::read_to_string("/proc/self/mounts")
        .map(|t| parse_mounts(&t).contains_key(partition_path))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A fake system: an internal SATA disk, an RCM loader (2 MB, no partition table), the main card
    /// (FAT + emuMMC) with a space in its label, and a test card, all in a temp directory.
    fn fake_system(name: &str) -> Roots {
        let root = std::env::temp_dir().join(format!("ssm-linux-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let sys = root.join("sys/block");
        let udev = root.join("run/udev/data");
        let usb_dir = root.join("sys/devices/pci0000:00/usb1/1-1/host0/target0:0:0/0:0:0:0");
        let sata_dir = root.join("sys/devices/pci0000:00/ata1/host0/target0:0:0/0:0:0:0");
        fs::create_dir_all(&usb_dir).unwrap();
        fs::create_dir_all(&sata_dir).unwrap();
        let disk = |name: &str, sectors: u64, removable: u8, model: &str, link: &Path| {
            let d = sys.join(name);
            write(&d.join("size"), &format!("{sectors}\n"));
            write(&d.join("removable"), &format!("{removable}\n"));
            fs::create_dir_all(&d).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(link, d.join("device")).unwrap();
            write(&link.join("model"), &format!("{model}   \n"));
            d
        };
        let part = |d: &Path, name: &str, idx: u32, start: u64, size: u64, major_minor: &str| {
            let p = d.join(name);
            write(&p.join("partition"), &format!("{idx}\n"));
            write(&p.join("start"), &format!("{start}\n"));
            write(&p.join("size"), &format!("{size}\n"));
            write(&p.join("dev"), &format!("{major_minor}\n"));
        };
        // Internal disk: not USB.
        let sda = disk("sda", 2_000_000, 0, "Samsung SSD", &sata_dir);
        part(&sda, "sda1", 1, 2048, 1_000_000, "8:1");
        // RCM loader: USB, 2 MB, filesystem on the whole disk.
        let sdb = disk("sdb", 4096, 1, "RCMLoader One", &usb_dir);
        write(&sdb.join("dev"), "8:16\n");
        write(
            &udev.join("b8:16"),
            "E:ID_FS_TYPE=vfat\nE:ID_FS_LABEL_ENC=RCMLOADER\n",
        );
        // Main card with a space in its label and an emuMMC partition.
        let usb2 = root.join("sys/devices/pci0000:00/usb1/1-2/host1/target1:0:0/1:0:0:0");
        fs::create_dir_all(&usb2).unwrap();
        let sdd = disk("sdd", 1_001_000_000, 1, "Storage Device", &usb2);
        part(&sdd, "sdd1", 1, 8192, 940_000_000, "8:49");
        part(&sdd, "sdd2", 2, 940_008_192, 61_000_000, "8:50");
        write(
            &udev.join("b8:49"),
            "E:ID_FS_TYPE=vfat\nE:ID_FS_LABEL=SWITCH_SD\nE:ID_FS_LABEL_ENC=SWITCH\\x20SD\nE:ID_PART_ENTRY_TYPE=0xc\n",
        );
        write(&udev.join("b8:50"), "E:ID_PART_ENTRY_TYPE=0xe0\n");
        // Test card.
        let usb3 = root.join("sys/devices/pci0000:00/usb1/1-3/host2/target2:0:0/2:0:0:0");
        fs::create_dir_all(&usb3).unwrap();
        let sde = disk("sde", 122_138_624, 1, "Card Reader", &usb3);
        part(&sde, "sde1", 1, 8192, 60_000_000, "8:65");
        part(&sde, "sde2", 2, 60_008_192, 61_000_000, "8:66");
        write(
            &udev.join("b8:65"),
            "E:ID_FS_TYPE=vfat\nE:ID_FS_LABEL_ENC=SWITCHTEST\nE:ID_PART_ENTRY_TYPE=0xc\n",
        );
        write(&udev.join("b8:66"), "E:ID_PART_ENTRY_TYPE=0xe0\n");
        // Loop devices are ignored.
        fs::create_dir_all(sys.join("loop3")).unwrap();
        let mounts = root.join("mounts");
        write(
            &mounts,
            "/dev/sda1 / ext4 rw 0 0\n/dev/sdd1 /run/media/u/SWITCH\\040SD vfat rw 0 0\n/dev/sdb /run/media/u/RCMLOADER vfat rw 0 0\nproc /proc proc rw 0 0\n",
        );
        Roots {
            sys_block: sys,
            udev_data: udev,
            dev: PathBuf::from("/dev"),
            mounts,
        }
    }

    #[test]
    fn disks_partitions_labels_types_and_mounts_are_read_from_sysfs_udev_and_the_mount_table() {
        let disks = enumerate_with(&fake_system("main")).unwrap();
        let names: Vec<&str> = disks.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(
            names,
            vec!["/dev/sda", "/dev/sdb", "/dev/sdd", "/dev/sde"],
            "loop devices are ignored"
        );
        let sda = &disks[0];
        assert!(!sda.usb, "an internal disk is not USB");
        let sdb = &disks[1];
        assert!(sdb.usb && sdb.removable);
        assert_eq!(sdb.model.as_deref(), Some("RCMLoader One"));
        assert_eq!(sdb.partitions.len(), 1);
        assert_eq!(sdb.partitions[0].label.as_deref(), Some("RCMLOADER"));
        assert_eq!(sdb.partitions[0].mounted_at, vec!["/run/media/u/RCMLOADER"]);
        let main = &disks[2];
        assert_eq!(main.size_bytes, 1_001_000_000 * 512);
        assert_eq!(
            main.partitions[0].label.as_deref(),
            Some("SWITCH SD"),
            "udev escapes are decoded"
        );
        assert_eq!(
            main.partitions[0].mounted_at,
            vec!["/run/media/u/SWITCH SD"],
            "mount escapes are decoded"
        );
        assert_eq!(main.partitions[0].fstype.as_deref(), Some("vfat"));
        assert!(main.partitions[1].is_emummc());
        assert_eq!(main.partitions[1].start_bytes, 940_008_192 * 512);
        assert!(main.partitions[1].mounted_at.is_empty());
        let test = &disks[3];
        assert!(test.has_label("SWITCHTEST") && test.partitions[1].is_emummc());
    }

    #[test]
    fn a_system_without_a_udev_database_reports_unsupported_so_callers_can_fall_back() {
        let mut roots = fake_system("noudev");
        roots.udev_data = roots.udev_data.join("missing");
        let error = enumerate_with(&roots).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn udev_escapes_and_mount_escapes_decode() {
        assert_eq!(decode_udev_escapes("A\\x20B\\x2fC"), "A B/C");
        assert_eq!(decode_udev_escapes("plain"), "plain");
        assert_eq!(decode_udev_escapes("bad\\xZZ"), "bad\\xZZ");
        let map = parse_mounts("/dev/sdb1 /mnt/a\\040b vfat rw 0 0\ntmpfs /tmp tmpfs rw 0 0\n");
        assert_eq!(map["/dev/sdb1"], vec!["/mnt/a b"]);
        assert!(!map.contains_key("tmpfs"));
        let facts = udev_facts(&parse_udev_entry(
            "E:ID_FS_LABEL=X_Y\nE:ID_FS_LABEL_ENC=X\\x20Y\nE:ID_PART_ENTRY_TYPE=0xe0\nE:ID_FS_TYPE=vfat\n",
        ));
        assert_eq!(facts, (Some("X Y".into()), Some("vfat".into()), Some(0xe0)));
        // A GPT partition type guid is not an MBR type.
        let gpt = udev_facts(&parse_udev_entry(
            "E:ID_PART_ENTRY_TYPE=c12a7328-f81f-11d2-ba4b-00a0c93ec93b\n",
        ));
        assert_eq!(gpt.2, None);
    }
}
