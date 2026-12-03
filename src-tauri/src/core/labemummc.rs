// ./src-tauri/src/core/labemummc.rs
//! A generated file-based emuMMC, and the steps of the lab scenario `emummc-files` that run on it.
//! Operational Notes: nothing in CI could build an emuMMC, so the file-based layout (BOOT0, BOOT1 and numbered part files on the card's FAT partition)
//! was only ever proven by reading a real card. This module makes a small but valid one from nothing: a GPT with PRODINFO, SAFE, SYSTEM and USER, SYSTEM
//! and USER as BIS-encrypted FAT32 volumes (formatted and filled through the same encrypted view the installer uses, with generated keys that open
//! nothing real), cut into BOOT0, BOOT1 and 4 MiB parts with a Hekate-style `emummc.ini`, a `file_based` marker and a `Nintendo` folder. The steps then
//! run the engine against it: discovery, the readers of `nand.rs` through the files compared with the same NAND as one image, the refusal of a set with
//! a gap or a wrong-size part, a delta built on an overlay over the files (a write into BOOT0 and BOOT1 and new files in both encrypted file systems
//! that cross part boundaries), the card gates, the apply through the file writer, the read-back, the undo that must give back every byte, and a
//! restore from a backup image onto a copy of the files. Everything happens in the folder it is given; it never touches a card (the folder is refused
//! when it lies on the main card).
use super::deltaapply::{self, ApplyStatus, DeviceReader, FileDevice};
use super::nandstore::{self, BOOT_REGION_BYTES, GPP_OFFSET};
use super::{
    api, cardfacts, cards, emmcrestore, filebased, guard, installer as inst, nand, overlay as ov,
};
use crate::platform::{DiskInfo, GateCode, PartInfo};
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};

/// The label of the generated card.
pub const LABEL: &str = "LABFILES";
/// The length of every part but the last (the lab states it; the engine learns it from part `00`).
pub const SEGMENT: u64 = 4 << 20;

/// (name, first sector, sectors) of the generated GPP: 4 MiB, 4 MiB, 40 MiB and 40 MiB, from 1 MiB in.
const PARTITIONS: [(&str, u64, u64); 4] = [
    ("PRODINFO", 0x800, 0x2000),
    ("SAFE", 0x2800, 0x2000),
    ("SYSTEM", 0x4800, 0x14000),
    ("USER", 0x18800, 0x14000),
];
const TOTAL_SECTORS: u64 = 0x2c800;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Bytes that tell every offset apart (not secret, not random).
fn pattern(len: usize, salt: u64) -> Vec<u8> {
    (0..len as u64)
        .map(|i| {
            ((i.wrapping_mul(2654435761)
                .wrapping_add(salt.wrapping_mul(40503)))
                >> 7) as u8
        })
        .collect()
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(text)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// The clock the file system sees: a fixed moment, so writing the same files twice gives the same bytes (the directory entries carry the time).
#[derive(Debug)]
struct FixedTime;

static FIXED_TIME: FixedTime = FixedTime;

fn fixed_date() -> fatfs::Date {
    fatfs::Date {
        year: 2026,
        month: 12,
        day: 1,
    }
}

impl fatfs::TimeProvider for FixedTime {
    fn get_current_date(&self) -> fatfs::Date {
        fixed_date()
    }

    fn get_current_date_time(&self) -> fatfs::DateTime {
        fatfs::DateTime {
            date: fixed_date(),
            time: fatfs::Time {
                hour: 12,
                min: 0,
                sec: 0,
                millis: 0,
            },
        }
    }
}

/// One file the lab writes into an encrypted file system: the partition, the folder (and an inner folder), the file name, its length and the pattern it holds.
struct FatJob {
    partition: &'static str,
    folder: &'static str,
    inner: Option<&'static str>,
    file_name: &'static str,
    len: usize,
    salt: u64,
}

/// Writes into the SYSTEM and USER file systems of the NAND behind `dev` (its GPP at `base`): a 3 MiB file in `save` and, in USER, a 6 MiB content
/// file in the folder layout the console uses. The same code runs on the overlay over the files and on the plain copy of the stream that says what
/// the result must be.
fn fat_ops<D: Read + Write + Seek>(mut dev: D, base: u64, keys: &nand::Keys) -> Result<(), String> {
    let jobs = [
        FatJob {
            partition: "SYSTEM",
            folder: "save",
            inner: None,
            file_name: "8000000000000121",
            len: 3 << 20,
            salt: 41,
        },
        FatJob {
            partition: "USER",
            folder: "Contents/registered/ABCD1234",
            inner: Some("0123456789abcdef0123456789abcdef.nca"),
            file_name: "00",
            len: 6 << 20,
            salt: 42,
        },
    ];
    for FatJob {
        partition,
        folder,
        inner,
        file_name,
        len,
        salt,
    } in jobs
    {
        let mut volume = nand::open_partition_rw(&mut dev, base, keys, partition).map_err(text)?;
        {
            let fs = fatfs::FileSystem::new(
                &mut volume,
                fatfs::FsOptions::new().time_provider(&FIXED_TIME),
            )
            .map_err(|e| format!("{partition} is not a readable FAT volume: {e:?}"))?;
            // The directory and the file borrow the file system: they end before it is unmounted.
            {
                let mut dir = fs.root_dir();
                for part in folder.split('/') {
                    dir = match dir.open_dir(part) {
                        Ok(found) => found,
                        Err(_) => dir.create_dir(part).map_err(|e| format!("{e:?}"))?,
                    };
                }
                if let Some(inner) = inner {
                    dir = dir.create_dir(inner).map_err(|e| format!("{e:?}"))?;
                }
                let mut file = dir.create_file(file_name).map_err(|e| format!("{e:?}"))?;
                file.write_all(&pattern(len, salt)).map_err(text)?;
                file.flush().map_err(text)?;
            }
            fs.unmount().map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(())
}

/// The bytes the delta puts into BOOT0 and BOOT1 (a firmware install writes the boot packages there).
fn boot_patches() -> [(u64, Vec<u8>); 2] {
    [
        (0x1000, pattern(4096, 77)),
        (BOOT_REGION_BYTES + 0x2000, pattern(8192, 78)),
    ]
}

/// The generated card and what the steps remember between them.
pub struct Lab {
    dir: PathBuf,
    root: PathBuf,
    work: PathBuf,
    keys: nand::Keys,
    /// BOOT0, BOOT1 and the GPP as generated: the logical storage the files hold.
    stream: Vec<u8>,
    /// The same storage after the delta, made by writing the NAND directly (not through the delta).
    expected: Vec<u8>,
    /// The SHA-256 of every generated file, by name.
    original: Vec<(String, String)>,
    delta: PathBuf,
    undo: Option<PathBuf>,
}

impl Lab {
    /// Generates the card in `dir` (it must not exist or must be empty). Returns the lab and what was made, in a sentence.
    pub fn generate(dir: &Path) -> Result<(Lab, String), String> {
        guard::refuse_folder_on_main_card_for_labs(dir).map_err(text)?;
        if std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()) {
            return Err(format!(
                "{} is not empty: the lab generates its card in a new folder",
                dir.display()
            ));
        }
        let root = dir.join("card");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).map_err(text)?;
        // Keys that open only what this lab makes: a counting pattern, never a real console's.
        let key_hex: String = (0..32u8)
            .map(|i| format!("{:02x}", i.wrapping_mul(7).wrapping_add(3)))
            .collect();
        let keys_text = format!("bis_key_02 = {key_hex}\n");
        let keys = nand::Keys::parse(&keys_text);
        // The GPP: the partition table, two partitions of plain bytes and two encrypted FAT volumes.
        let mut gpp = vec![0u8; (TOTAL_SECTORS * 512) as usize];
        let entries: Vec<(String, u64, u64)> = PARTITIONS
            .iter()
            .map(|(name, first, sectors)| (name.to_string(), *first, first + sectors - 1))
            .collect();
        let head = nandstore::gpt_head(&entries, TOTAL_SECTORS);
        gpp[..head.len()].copy_from_slice(&head);
        for (name, first, sectors) in &PARTITIONS[..2] {
            let start = (first * 512) as usize;
            let len = (sectors * 512) as usize;
            gpp[start..start + len].copy_from_slice(&pattern(len, name.len() as u64));
        }
        {
            let mut cursor = Cursor::new(&mut gpp);
            for name in ["SYSTEM", "USER"] {
                let mut volume =
                    nand::open_partition_rw(&mut cursor, 0, &keys, name).map_err(text)?;
                fatfs::format_volume(
                    &mut volume,
                    fatfs::FormatVolumeOptions::new()
                        .fat_type(fatfs::FatType::Fat32)
                        .volume_label(*b"LABFILES   "),
                )
                .map_err(text)?;
                let fs = fatfs::FileSystem::new(
                    &mut volume,
                    fatfs::FsOptions::new().time_provider(&FIXED_TIME),
                )
                .map_err(|e| format!("{e:?}"))?;
                for folder in ["Contents", "save"] {
                    fs.root_dir()
                        .create_dir(folder)
                        .map_err(|e| format!("{e:?}"))?;
                }
                fs.root_dir()
                    .open_dir("Contents")
                    .and_then(|d| d.create_dir("registered"))
                    .map_err(|e| format!("{e:?}"))?;
                let mut file = fs
                    .root_dir()
                    .create_file("save/8000000000000000")
                    .map_err(|e| format!("{e:?}"))?;
                file.write_all(&pattern(8192, 9)).map_err(text)?;
                drop(file);
                fs.unmount().map_err(|e| format!("{e:?}"))?;
            }
        }
        // The card: Hekate's emummc.ini, the file_based marker, BOOT0, BOOT1 and the parts.
        let emmc = root.join("emuMMC/SD00/eMMC");
        std::fs::create_dir_all(&emmc).map_err(text)?;
        std::fs::create_dir_all(root.join("emuMMC/SD00/Nintendo")).map_err(text)?;
        std::fs::write(
            root.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nid=0x30304453\nnintendo_path=emuMMC/SD00/Nintendo\n",
        )
        .map_err(text)?;
        std::fs::write(root.join("emuMMC/SD00/file_based"), b"").map_err(text)?;
        let mut stream = pattern(BOOT_REGION_BYTES as usize, 21);
        stream.extend(pattern(BOOT_REGION_BYTES as usize, 22));
        stream.extend_from_slice(&gpp);
        drop(gpp);
        std::fs::write(emmc.join("BOOT0"), &stream[..BOOT_REGION_BYTES as usize]).map_err(text)?;
        std::fs::write(
            emmc.join("BOOT1"),
            &stream[BOOT_REGION_BYTES as usize..GPP_OFFSET as usize],
        )
        .map_err(text)?;
        let mut parts = 0;
        for (i, chunk) in stream[GPP_OFFSET as usize..]
            .chunks(SEGMENT as usize)
            .enumerate()
        {
            std::fs::write(emmc.join(format!("{i:02}")), chunk).map_err(text)?;
            parts += 1;
        }
        let mut lab = Lab {
            dir: dir.to_path_buf(),
            root,
            work,
            keys,
            stream,
            expected: Vec::new(),
            original: Vec::new(),
            delta: PathBuf::new(),
            undo: None,
        };
        lab.original = lab.file_hashes()?;
        let detail = format!(
            "BOOT0, BOOT1 and {parts} parts of {} MiB (the last {} MiB), {} MiB of NAND with PRODINFO, SAFE, SYSTEM and USER; SYSTEM and USER are encrypted FAT32 volumes",
            SEGMENT >> 20,
            (lab.stream.len() as u64 - GPP_OFFSET - (parts - 1) * SEGMENT) >> 20,
            lab.stream.len() >> 20
        );
        Ok((lab, detail))
    }

    fn emmc(&self) -> PathBuf {
        self.root.join("emuMMC/SD00/eMMC")
    }

    fn part00(&self) -> PathBuf {
        self.emmc().join("00")
    }

    /// The name and SHA-256 of every file of the emuMMC folder, in name order.
    fn file_hashes(&self) -> Result<Vec<(String, String)>, String> {
        let mut names: Vec<String> = std::fs::read_dir(self.emmc())
            .map_err(text)?
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|name| hash_file(&self.emmc().join(&name)).map(|h| (name, h)))
            .collect()
    }

    /// SHA-256 of the logical storage the files hold: BOOT0, BOOT1, then the parts in order.
    fn logical_hash(&self) -> Result<String, String> {
        let mut hasher = Sha256::new();
        let layout = nandstore::SplitLayout::discover(&self.emmc()).map_err(text)?;
        for path in [layout.boot0.path.clone(), layout.boot1.path.clone()]
            .into_iter()
            .chain(layout.parts.iter().map(|p| p.path.clone()))
        {
            hasher.update(std::fs::read(path).map_err(text)?);
        }
        Ok(hex(&hasher.finalize()))
    }

    fn disks(&self, label: &str, usb: bool, mounted: bool) -> Vec<DiskInfo> {
        vec![DiskInfo {
            path: "/dev/lab".into(),
            size_bytes: 256 << 30,
            model: Some("Lab Reader".into()),
            usb,
            removable: usb,
            partitions: vec![PartInfo {
                path: "/dev/lab1".into(),
                index: 1,
                label: Some(label.into()),
                fstype: Some("vfat".into()),
                start_bytes: 1 << 20,
                size_bytes: 255 << 30,
                mbr_type: Some(0x0c),
                mounted_at: if mounted {
                    vec![self.root.display().to_string()]
                } else {
                    vec![]
                },
            }],
        }]
    }

    fn apply_file(
        &self,
        delta: &Path,
        undo: &Path,
        disks: Vec<DiskInfo>,
        label: &str,
        dry_run: bool,
    ) -> Result<deltaapply::ApplyReport, crate::platform::GateError> {
        let mut request =
            super::cardapply::request(delta, label, Some(undo.to_path_buf()), dry_run);
        request.main_label = guard::MAIN_CARD_LABEL.to_string();
        let disks_fn = move || Ok(disks.clone());
        filebased::apply(
            &request,
            &filebased::FileDeps { disks: &disks_fn },
            None,
            None,
        )
    }

    // -----------------------------------------------------------------------------------------
    // The steps

    /// Discovery from `emummc.ini` and the marker, by the cards layer and the care facts.
    pub fn discover(&self) -> Result<String, String> {
        let nandstore::Discovery::Found(found) = nandstore::discover(&self.root, false) else {
            return Err("the card's emuMMC was not found".into());
        };
        let split = found.split.as_ref().ok_or("no part files were read")?;
        let want_parts = (self.stream.len() as u64 - GPP_OFFSET).div_ceil(SEGMENT) as usize;
        if found.kind != nandstore::NandKind::SplitFiles
            || split.segment != SEGMENT
            || split.parts.len() != want_parts
            || split.gpp_bytes != self.stream.len() as u64 - GPP_OFFSET
            || !found.nintendo_present
            || found.ini.path.as_deref() != Some("emuMMC/SD00")
        {
            return Err(format!("the layout was read wrongly: {found:?}"));
        }
        let card = cards::Card {
            device: "/dev/lab".into(),
            size_bytes: 256 << 30,
            model: None,
            role: "other",
            partitions: vec![cards::CardPartition {
                device: "/dev/lab1".into(),
                label: Some(LABEL.into()),
                fstype: Some("vfat".into()),
                size_bytes: 255 << 30,
                mounted_at: vec![self.root.display().to_string()],
                emummc_partition: false,
                total_bytes: None,
                free_bytes: None,
            }],
            total_bytes: None,
            free_bytes: None,
        };
        let located = cards::locate_nand(std::slice::from_ref(&card), LABEL).map_err(text)?;
        if located.kind != nandstore::NandKind::SplitFiles
            || located.base_offset != GPP_OFFSET
            || !located.device.ends_with("eMMC/00")
        {
            return Err(format!("the card was located wrongly: {}", located.device));
        }
        let mut cards_list = [card];
        cards::fill_roles(&mut cards_list);
        if cards_list[0].role != "switch_card" {
            return Err(
                "a card with a file-based emuMMC was not recognised as a Switch card".into(),
            );
        }
        let facts = cardfacts::read_emummc(Some(&self.root), false);
        if facts.kind != Some("files")
            || !facts.can.contains(&"update_system")
            || facts.problem.is_some()
        {
            return Err(format!("the care facts are wrong: {facts:?}"));
        }
        Ok(format!(
            "stored as files: segment {} MiB read from part 00, {} parts, {} MiB of storage, paired with its own Nintendo folder; the card is recognised and the care facts say what can be done ({})",
            split.segment >> 20,
            split.parts.len(),
            split.gpp_bytes >> 20,
            facts.can.join(", ")
        ))
    }

    /// The readers of `nand.rs` through the files give exactly what they give for the same NAND as one image.
    pub fn read_like_one_image(&self) -> Result<String, String> {
        let part00 = self.part00();
        let gpp = &self.stream[GPP_OFFSET as usize..];
        let mut through_files = nand::SplitImage::open(&part00).map_err(text)?;
        let mut as_image = Cursor::new(gpp);
        let a = nand::read_partitions(&mut through_files, GPP_OFFSET).map_err(text)?;
        let b = nand::read_partitions(&mut as_image, 0).map_err(text)?;
        let names: Vec<&str> = a.iter().map(|p| p.name.as_str()).collect();
        if names != ["PRODINFO", "SAFE", "SYSTEM", "USER"]
            || a.iter()
                .zip(&b)
                .any(|(x, y)| (x.first_lba, x.last_lba) != (y.first_lba, y.last_lba))
        {
            return Err(format!(
                "the partition table reads differently: {a:?} against {b:?}"
            ));
        }
        let mut file_systems = 0;
        for name in ["SYSTEM", "USER"] {
            let one =
                nand::partition_file_map(Cursor::new(gpp), 0, &self.keys, name).map_err(text)?;
            let two = nand::partition_file_map(
                nand::SplitImage::open(&part00).map_err(text)?,
                GPP_OFFSET,
                &self.keys,
                name,
            )
            .map_err(text)?;
            if one != two || one.is_empty() {
                return Err(format!(
                    "the files of {name} read differently through the part files"
                ));
            }
            file_systems += one.len();
        }
        let report_files = nand::read_firmware(
            nand::SplitImage::open(&part00).map_err(text)?,
            GPP_OFFSET,
            &self.keys,
            "lab",
        )
        .map_err(text)?;
        let report_image =
            nand::read_firmware(Cursor::new(gpp), 0, &self.keys, "lab").map_err(text)?;
        if report_files.note != report_image.note
            || report_files.nca_files_scanned != report_image.nca_files_scanned
        {
            return Err("nand-info says something different through the part files".into());
        }
        let mut image_copy = Cursor::new(gpp);
        let mut files_again = nand::SplitImage::open(&part00).map_err(text)?;
        let diff = nand::diff_partitions(&mut files_again, GPP_OFFSET, &mut image_copy, 0)
            .map_err(text)?;
        if diff.iter().any(|d| d.blocks_changed != 0) {
            return Err(format!(
                "nand-diff finds differences between the files and the image: {diff:?}"
            ));
        }
        Ok(format!(
            "partition table, {file_systems} files of SYSTEM and USER, nand-info and nand-diff all read the part files exactly as the one image (the boot regions and all {} parts joined)",
            nandstore::SplitLayout::discover(&self.emmc())
                .map_err(text)?
                .parts
                .len()
        ))
    }

    /// A gap, a wrong-size part and a missing boot region are each refused with their reason, and putting the file back makes the card whole again.
    pub fn refuse_broken_sets(&self) -> Result<String, String> {
        let emmc = self.emmc();
        let expect = |what: &str, code: &str| -> Result<(), String> {
            match nandstore::discover(&self.root, false) {
                nandstore::Discovery::Broken(e) if e.code == code => Ok(()),
                other => Err(format!(
                    "{what}: expected the layout to be refused as {code}, got {other:?}"
                )),
            }
        };
        let whole = |what: &str| -> Result<(), String> {
            match nandstore::discover(&self.root, false) {
                nandstore::Discovery::Found(_) => Ok(()),
                other => Err(format!("{what}: the card is not whole again: {other:?}")),
            }
        };
        // A part is missing (a gap in the numbers).
        std::fs::rename(emmc.join("05"), emmc.join("05.moved")).map_err(text)?;
        expect("a gap", "gap")?;
        let message = cards::locate_nand(
            std::slice::from_ref(&cards::Card {
                device: "/dev/lab".into(),
                size_bytes: 1,
                model: None,
                role: "other",
                partitions: vec![cards::CardPartition {
                    device: "/dev/lab1".into(),
                    label: Some(LABEL.into()),
                    fstype: None,
                    size_bytes: 1,
                    mounted_at: vec![self.root.display().to_string()],
                    emummc_partition: false,
                    total_bytes: None,
                    free_bytes: None,
                }],
                total_bytes: None,
                free_bytes: None,
            }),
            LABEL,
        )
        .err()
        .map(|failure| api::locate_error(&failure).message)
        .unwrap_or_default();
        if !message.contains("has an emuMMC that cannot be used") || !message.contains("05") {
            return Err(format!("the refusal does not say what is wrong: {message}"));
        }
        std::fs::rename(emmc.join("05.moved"), emmc.join("05")).map_err(text)?;
        whole("after the gap")?;
        // A middle part of another length.
        let kept = std::fs::read(emmc.join("07")).map_err(text)?;
        std::fs::write(emmc.join("07"), &kept[..kept.len() - 512]).map_err(text)?;
        expect("a short middle part", "wrong_size")?;
        std::fs::write(emmc.join("07"), &kept).map_err(text)?;
        whole("after the short part")?;
        // A boot region that is not there.
        let boot = std::fs::read(emmc.join("BOOT1")).map_err(text)?;
        std::fs::remove_file(emmc.join("BOOT1")).map_err(text)?;
        expect("no BOOT1", "boot_missing")?;
        std::fs::write(emmc.join("BOOT1"), &boot).map_err(text)?;
        whole("after BOOT1")?;
        if self.file_hashes()? != self.original {
            return Err("a file is not as it was generated after the refusals".into());
        }
        Ok("a gap (part 05 missing), a short middle part and a missing BOOT1 are each refused with their exact reason, and the card is byte for byte as generated afterwards".into())
    }

    /// Builds the delta on an overlay over the files (the card is only read) and the same changes made directly on a copy of the NAND stream.
    pub fn build_delta(&mut self) -> Result<String, String> {
        let part00 = self.part00();
        let delta = self.work.join("lab.delta");
        let spill = self.work.join("lab.delta.spill");
        let partitions = ov::gpp_partitions(&part00, GPP_OFFSET).map_err(text)?;
        let end = partitions
            .iter()
            .map(|p| p.start + p.len)
            .max()
            .ok_or("no partitions")?;
        let device = ov::OverlayDevice::open(&part00, &spill, Some((0, end))).map_err(text)?;
        let shared = ov::OverlayShared::new(device);
        for (offset, data) in boot_patches() {
            shared.with(|d| d.write_at(offset, &data)).map_err(text)?;
        }
        fat_ops(shared.handle(), GPP_OFFSET, &self.keys)?;
        let meta = ov::DeltaMeta {
            target: ov::describe_target(&part00, Some(LABEL.to_string()), GPP_OFFSET)
                .map_err(text)?,
            partitions: ov::gpp_partitions(&part00, GPP_OFFSET).map_err(text)?,
            description:
                "lab: boot packages and new files in SYSTEM and USER of a file-based emuMMC".into(),
            created: 1,
        };
        let summary = shared
            .with(|d| d.export_delta(&delta, meta))
            .map_err(text)?;
        drop(shared);
        // What the NAND must hold afterwards, made by writing the stream directly.
        let mut expected = self.stream.clone();
        for (offset, data) in boot_patches() {
            expected[offset as usize..offset as usize + data.len()].copy_from_slice(&data);
        }
        fat_ops(Cursor::new(&mut expected), GPP_OFFSET, &self.keys)?;
        let (manifest, _) = ov::read_manifest(&delta).map_err(text)?;
        let across = manifest
            .ranges
            .iter()
            .filter(|r| {
                r.offset >= GPP_OFFSET
                    && (r.offset - GPP_OFFSET) / SEGMENT
                        != (r.offset + r.length - 1 - GPP_OFFSET) / SEGMENT
            })
            .count();
        let in_boot = manifest
            .ranges
            .iter()
            .filter(|r| r.offset < GPP_OFFSET)
            .count();
        if across == 0
            || in_boot == 0
            || manifest.target.source != "split_files"
            || manifest.target.layout.is_none()
        {
            return Err(format!(
                "the delta does not have the shape the lab needs ({across} ranges across parts, {in_boot} in the boot regions, source {})",
                manifest.target.source
            ));
        }
        if expected == self.stream {
            return Err("the changes did not change anything".into());
        }
        self.expected = expected;
        self.delta = delta;
        Ok(format!(
            "{} ranges, {} bytes; {across} range(s) span a part boundary and {in_boot} lie in BOOT0 or BOOT1; the delta is bound to this set of {} files",
            summary.ranges,
            summary.bytes,
            manifest
                .target
                .layout
                .as_ref()
                .map_or(0, |l| l.file_sizes.len())
        ))
    }

    /// The card gates refuse before a byte moves; a dry run passes them and writes nothing.
    pub fn refuse_before_writing(&self) -> Result<String, String> {
        let before = self.logical_hash()?;
        let undo = self.work.join("undo-never");
        let cases = [
            (
                "a disk that is not USB",
                self.disks(LABEL, false, true),
                LABEL,
                GateCode::NotUsb,
            ),
            (
                "a card that is not mounted",
                self.disks(LABEL, true, false),
                LABEL,
                GateCode::NotMounted,
            ),
            (
                "another card",
                self.disks("OTHER", true, true),
                LABEL,
                GateCode::NoSuchCard,
            ),
            (
                "the main card's name",
                self.disks(guard::MAIN_CARD_LABEL, true, true),
                guard::MAIN_CARD_LABEL,
                GateCode::LabelNotOnDisk,
            ),
        ];
        for (what, disks, label, code) in cases {
            match self.apply_file(&self.delta, &undo, disks, label, false) {
                Err(e) if e.code == code => {}
                other => return Err(format!("{what}: expected {code:?}, got {other:?}")),
            }
        }
        let dry = self
            .apply_file(
                &self.delta,
                &undo,
                self.disks(LABEL, true, true),
                LABEL,
                true,
            )
            .map_err(|e| e.message)?;
        if dry.status != ApplyStatus::DryRun || undo.exists() || self.logical_hash()? != before {
            return Err("a dry run wrote something or left an undo file".into());
        }
        Ok("a non-USB disk, an unmounted card, another card and the main card's name are each refused; a dry run passes every gate, writes nothing and leaves no undo file".into())
    }

    /// The apply through the file writer: the card then holds exactly the bytes written directly to the NAND, and no file grew.
    pub fn apply(&mut self) -> Result<String, String> {
        let undo = self.work.join("undo-1");
        let report = self
            .apply_file(
                &self.delta,
                &undo,
                self.disks(LABEL, true, true),
                LABEL,
                false,
            )
            .map_err(|e| e.message)?;
        if report.status != ApplyStatus::Applied || !report.verified || report.ranges == 0 {
            return Err(format!("the apply did not finish: {report:?}"));
        }
        if self.logical_hash()? != sha(&self.expected) {
            return Err("the files do not hold the bytes written directly to the NAND".into());
        }
        let after: Vec<String> = self.file_hashes()?.into_iter().map(|(n, _)| n).collect();
        let before: Vec<String> = self.original.iter().map(|(n, _)| n.clone()).collect();
        if after != before {
            return Err(format!("the folder changed: {after:?} against {before:?}"));
        }
        let layout = nandstore::SplitLayout::discover(&self.emmc()).map_err(text)?;
        if layout.sizes().iter().sum::<u64>() != self.stream.len() as u64 {
            return Err("a file changed size".into());
        }
        self.undo = Some(undo);
        Ok(format!(
            "{} ranges, {} bytes written and read back; the card equals the NAND written directly; no file changed size and no file was added",
            report.ranges, report.bytes
        ))
    }

    /// The read-back through the API, the readers and the encrypted file systems.
    pub fn read_back(&self) -> Result<String, String> {
        let part00 = self.part00();
        let view = api::delta_verify(
            &self.delta,
            &api::TargetSpec {
                image: part00.display().to_string(),
                ..Default::default()
            },
        )
        .map_err(|e| e.message)?;
        if !view.identity_matches || !view.already_applied {
            return Err("delta_verify does not say the card holds the delta's new bytes".into());
        }
        let user = nand::partition_file_map(
            nand::SplitImage::open(&part00).map_err(text)?,
            GPP_OFFSET,
            &self.keys,
            "USER",
        )
        .map_err(text)?;
        let system = nand::partition_file_map(
            nand::SplitImage::open(&part00).map_err(text)?,
            GPP_OFFSET,
            &self.keys,
            "SYSTEM",
        )
        .map_err(text)?;
        let find = |map: &std::collections::BTreeMap<String, (u64, String)>, suffix: &str| {
            map.iter()
                .find(|(k, _)| k.ends_with(suffix))
                .map(|(_, v)| v.clone())
        };
        let content = find(&user, "/0123456789abcdef0123456789abcdef.nca/00")
            .ok_or("the new content file is not in USER")?;
        let saved =
            find(&system, "/save/8000000000000121").ok_or("the new file is not in SYSTEM")?;
        if content != (6 << 20, sha(&pattern(6 << 20, 42)))
            || saved != (3 << 20, sha(&pattern(3 << 20, 41)))
        {
            return Err("a new file reads back with other bytes".into());
        }
        let store = nand::SplitImage::open(&part00).map_err(text)?;
        let mut store = store;
        let mut boot = vec![0u8; 4096];
        store.seek(io::SeekFrom::Start(0x1000)).map_err(text)?;
        store.read_exact(&mut boot).map_err(text)?;
        if boot != pattern(4096, 77) {
            return Err("BOOT0 reads back with other bytes".into());
        }
        Ok("delta_verify says the card holds the new bytes; the new 6 MiB content file in USER and the 3 MiB file in SYSTEM read back through the encrypted file systems with the right bytes; BOOT0 holds the written boot package".into())
    }

    /// The undo file gives back every byte, and the delta is ready to apply again.
    pub fn undo(&mut self) -> Result<String, String> {
        let undo = self.undo.take().ok_or("there is no undo file")?;
        let report = self
            .apply_file(
                &undo,
                &self.work.join("undo-2"),
                self.disks(LABEL, true, true),
                LABEL,
                false,
            )
            .map_err(|e| e.message)?;
        if report.status != ApplyStatus::Applied || !report.verified {
            return Err(format!("the undo did not finish: {report:?}"));
        }
        if self.file_hashes()? != self.original {
            return Err("a file differs from the generated card after the undo".into());
        }
        let view = api::delta_verify(
            &self.delta,
            &api::TargetSpec {
                image: self.part00().display().to_string(),
                ..Default::default()
            },
        )
        .map_err(|e| e.message)?;
        if !view.ready_to_apply {
            return Err("after the undo the delta is not ready to apply again".into());
        }
        Ok(format!(
            "{} ranges put back; every one of the {} files has the SHA-256 it had when generated; the delta is ready to apply again",
            report.ranges,
            self.original.len()
        ))
    }

    /// A restore from a backup image (16 MiB reserved, then the NAND) onto a COPY of the files: compared, built as a delta, applied through the set
    /// writer, read back against the image, and undone byte for byte.
    pub fn restore_onto_a_copy(&mut self) -> Result<String, String> {
        let copy = self.dir.join("copy/emuMMC/SD00/eMMC");
        std::fs::create_dir_all(&copy).map_err(text)?;
        for (name, _) in &self.original {
            std::fs::copy(self.emmc().join(name), copy.join(name)).map_err(text)?;
        }
        let part = copy.join("00");
        let image = self.work.join("backup.img");
        {
            let mut file = std::fs::File::create(&image).map_err(text)?;
            file.write_all(&vec![0u8; nandstore::IMAGE_RESERVED_BYTES as usize])
                .map_err(text)?;
            file.write_all(&self.expected).map_err(text)?;
        }
        let layout = nandstore::split_layout_of(&part)
            .map_err(text)?
            .ok_or("the copy is not a set")?;
        let total = layout.len();
        let open_card = || nandstore::open_device_reader(&part);
        let open_image = || -> io::Result<Box<dyn DeviceReader>> {
            let file = FileDevice::open_read(&image)?;
            Ok(Box::new(emmcrestore::ShiftedReader::new(
                Box::new(file),
                nandstore::IMAGE_RESERVED_BYTES,
            )))
        };
        let compared = emmcrestore::compare(
            &emmcrestore::CompareInput {
                open_card: &open_card,
                open_image: &open_image,
                window_start: 0,
                total,
                chunk: emmcrestore::CHUNK,
            },
            &mut |_, _| {},
            &|| false,
        )
        .map_err(|r| r.what_happened)?;
        if compared.ranges.is_empty() {
            return Err("the copy already equals the image: nothing to restore".into());
        }
        let delta = self.work.join("restore.delta");
        let built = emmcrestore::build_delta(
            &open_image,
            &compared.ranges,
            emmcrestore::DeltaMeta {
                target: ov::describe_target(&part, None, GPP_OFFSET).map_err(text)?,
                partitions: ov::gpp_partitions(&part, GPP_OFFSET).map_err(text)?,
                window: (0, total),
                description: "lab: restore the files of an emuMMC from a backup image".into(),
                created: 1,
            },
            &delta,
            &mut |_, _| {},
            &|| false,
        )
        .map_err(|r| r.what_happened)?;
        let undo = self.work.join("restore-undo");
        let report = deltaapply::apply_delta_to_file(&delta, &part, Some(&undo), false)
            .map_err(|e| e.message)?;
        if report.status != ApplyStatus::Applied || !report.verified {
            return Err(format!("the restore was not applied: {report:?}"));
        }
        let verified = emmcrestore::verify(
            &open_card,
            &open_image,
            0,
            &compared.ranges,
            &mut |_, _| {},
            &|| false,
        )
        .map_err(|r| r.what_happened)?;
        if !verified.ok {
            return Err("reading the restore back does not match the image".into());
        }
        let mut hasher = Sha256::new();
        for name in ["BOOT0", "BOOT1"]
            .into_iter()
            .map(String::from)
            .chain((0..layout.parts.len()).map(|i| format!("{i:02}")))
        {
            hasher.update(std::fs::read(copy.join(name)).map_err(text)?);
        }
        if hex(&hasher.finalize()) != sha(&self.expected) {
            return Err("the copy does not equal the image after the restore".into());
        }
        deltaapply::apply_delta_to_file(
            &undo,
            &part,
            Some(&self.work.join("restore-undo-2")),
            false,
        )
        .map_err(|e| e.message)?;
        for (name, hash) in &self.original {
            if &hash_file(&copy.join(name))? != hash {
                return Err(format!(
                    "{name} differs from the generated file after the restore's undo"
                ));
            }
        }
        // A delta for the card's set is refused on a set of other sizes, and a copy of the files is never written as a plain image.
        std::fs::write(copy.join("02"), b"short").map_err(text)?;
        let refused = deltaapply::apply_delta_to_file(
            &self.delta,
            &part,
            Some(&self.work.join("never")),
            false,
        );
        if refused.is_ok() {
            return Err(
                "a delta was applied to files that are not the set it was built for".into(),
            );
        }
        Ok(format!(
            "the image and the copy compared ({} areas, {} bytes differ), the restore delta of {} ranges was applied through the set writer and read back against the image, and its undo gave back all {} files exactly",
            compared.ranges.len(),
            compared.bytes_to_write(),
            built.ranges,
            self.original.len()
        ))
    }

    /// Nothing writes a part file as a plain image: the installer's checks refuse it in words.
    pub fn refuse_plain_image_writes(&self) -> Result<String, String> {
        let part00 = self.part00();
        let refusal = inst::check_image_target(&part00)
            .err()
            .map(text)
            .unwrap_or_default();
        if !refusal.contains("never written as a plain image file") {
            return Err(format!(
                "a part file was accepted as an image to write: {refusal:?}"
            ));
        }
        if inst::Image::file(&part00, GPP_OFFSET, &self.keys)
            .check_target()
            .is_ok()
        {
            return Err("the installer's image target accepted a part file".into());
        }
        let store = nandstore::SplitFiles::open(
            nandstore::SplitLayout::discover(&self.emmc()).map_err(text)?,
        )
        .map_err(text)?;
        if nandstore::NandStore::write_at(&store, 0, b"x").is_ok() {
            return Err("a read-only store accepted a write".into());
        }
        Ok("a part file is refused as an image to write, the installer's target refuses it, and a store opened for reading refuses every write".into())
    }

    /// Removes everything the lab generated (it is all inside the folder it was given).
    pub fn remove(self) -> Result<String, String> {
        guard::refuse_folder_on_main_card_for_labs(&self.dir).map_err(text)?;
        std::fs::remove_dir_all(&self.dir).map_err(text)?;
        Ok(format!("{} removed", self.dir.display()))
    }
}
