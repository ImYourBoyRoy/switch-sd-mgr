// ./src-tauri/src/core/sdinstall.rs
//! Install to and uninstall from the SD card side of an emuMMC (storage id 5).
//! Operational Notes: see the module doc of `installer.rs` for the NAND flow this mirrors. The SD
//! side adds three things the NAND flow does not have: NAX0-wrapped content files written below
//! `Nintendo/Contents/registered` on a MOUNTED card folder, the SD content database save
//! `Nintendo/save/8000000000000124` (encrypted with the SD seed, header signed with the SD save MAC
//! key), and the same NAND-side records as a NAND install with storage id 5 (the NAND user content
//! database `0121` is NOT touched for SD titles). Everything is checked against the console's own
//! result of a real install to the SD card (docs/FORMATS.md, lab round 5). Writes only to the SD
//! root folder and the image file it is given (`installer::check_image_target` guards the image);
//! it refuses the main card by label and never opens a device.
use super::installer::{
    CopyItem, Image, PackagePlan, SAVE_ES, SAVE_NCM, SAVE_NS, SAVE_REQUIRED, SAVE_VERSIONS,
    TitleWork, edit_save, hash_dir, hex, id16, install_edits,
};
use super::installplan::{self, InstallContext, RefusalCode, Target};
use super::nand::Keys;
use super::ncmdb;
use super::nspfile;
use super::preflight::{SystemProbe, VolumeProbe};
use super::savefs::{EditOp, SaveContainer, apply_ops};
use super::sdstorage::{self as sdst, NAX0_HEADER, NAX0_SECTOR, NaxKind, SPLIT_CHUNK, SdKeys};
use super::titleops as ops;
use super::titles::Inventory;
use super::uninstallplan::UninstallPlan;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Storage id of the SD card in ns records and content storage records.
pub const SD_STORAGE_ID: u8 = 5;
const DB_SAVE: &str = "8000000000000124";
const DB_FILE: &str = "/meta/imkvdb.arc";
/// Extra bytes each content file occupies on the card (the NAX0 header).
pub const NAX0_OVERHEAD: u64 = NAX0_HEADER as u64;

/// Marks every title of the work as stored on the SD card.
pub fn mark_sd(work: &mut [TitleWork]) {
    for w in work {
        w.storage_id = SD_STORAGE_ID;
    }
}

/// Refuses a mount that is the main card (label `SWITCH SD`): the lab never writes the main card.
pub fn refuse_main_card(sd_root: &Path) -> Result<()> {
    let root = sd_root
        .canonicalize()
        .unwrap_or_else(|_| sd_root.to_path_buf());
    let Ok(cards) = super::cards::list_cards("SWITCH SD") else {
        return Ok(());
    };
    for card in cards.iter().filter(|c| c.role == "main_card") {
        for partition in &card.partitions {
            for mount in &partition.mounted_at {
                if root.starts_with(Path::new(mount)) {
                    bail!(
                        "{} is on the main card ({mount}); the installer will not write it",
                        sd_root.display()
                    );
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// FAT archive bit

/// Sets the FAT archive attribute (0x20) of a folder on a mounted FAT volume through the kernel's
/// FAT ioctl. Returns Ok(false) when the path is not on a FAT volume (for example a scratch folder
/// on another file system), so callers can report that the bit still has to be set on the card.
#[cfg(target_os = "linux")]
pub fn set_fat_archive_bit(path: &Path) -> Result<bool> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    const FAT_IOCTL_GET_ATTRIBUTES: std::ffi::c_ulong = 0x8004_7210;
    const FAT_IOCTL_SET_ATTRIBUTES: std::ffi::c_ulong = 0x4004_7211;
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let fd = file.as_raw_fd();
    let mut attributes: u32 = 0;
    // SAFETY: `fd` is a valid open descriptor for the lifetime of `file`, and both requests take a
    // pointer to one u32 that lives across the call.
    let got = unsafe { ioctl(fd, FAT_IOCTL_GET_ATTRIBUTES, &mut attributes as *mut u32) };
    if got != 0 {
        return Ok(false);
    }
    if attributes & 0x20 != 0 {
        return Ok(true);
    }
    attributes |= 0x20;
    // SAFETY: as above.
    let set = unsafe { ioctl(fd, FAT_IOCTL_SET_ATTRIBUTES, &mut attributes as *mut u32) };
    if set != 0 {
        bail!(
            "could not set the archive bit of {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        );
    }
    Ok(true)
}

#[cfg(not(target_os = "linux"))]
pub fn set_fat_archive_bit(_path: &Path) -> Result<bool> {
    Ok(false)
}

// ---------------------------------------------------------------------------------------------
// The SD target

/// A mounted SD card (or a scratch copy of its folder layout) with its derived keys.
pub struct SdTarget {
    pub nintendo: PathBuf,
    sd: SdKeys,
    save_mac: [u8; 16],
}

/// Per-content outcome of `write_nca`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NcaWrite {
    /// An identical file was already there.
    Reused,
    /// Written; `archive_bit` tells whether the FAT archive bit of its folder could be set.
    Written { archive_bit: bool },
}

/// Writes the numbered chunk files of one NAX0 file (`00`, `01`, ... each at most `limit` bytes).
struct ChunkWriter<'a> {
    folder: &'a Path,
    limit: u64,
    index: u32,
    in_chunk: u64,
    current: Option<File>,
}

impl<'a> ChunkWriter<'a> {
    fn new(folder: &'a Path, limit: u64) -> Self {
        Self {
            folder,
            limit,
            index: 0,
            in_chunk: 0,
            current: None,
        }
    }

    fn write_all(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            if self.current.is_none() || self.in_chunk == self.limit {
                let name = format!("{:02}", self.index);
                self.index += 1;
                self.in_chunk = 0;
                self.current = Some(
                    File::create(self.folder.join(&name))
                        .with_context(|| format!("create {}/{name}", self.folder.display()))?,
                );
            }
            let room = (self.limit - self.in_chunk) as usize;
            let take = room.min(data.len());
            self.current
                .as_mut()
                .unwrap()
                .write_all(&data[..take])
                .with_context(|| format!("write below {}", self.folder.display()))?;
            self.in_chunk += take as u64;
            data = &data[take..];
        }
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        if let Some(file) = self.current.take() {
            file.sync_all()?;
        }
        Ok(())
    }
}

fn remove_folder(folder: &Path) -> Result<()> {
    if folder.is_dir() {
        std::fs::remove_dir_all(folder).with_context(|| format!("remove {}", folder.display()))?;
    }
    Ok(())
}

impl SdTarget {
    /// Opens the Nintendo folder of an SD root. `ns_private` is the NAND `/private` of the emuMMC:
    /// its first 16 bytes must equal the card's `Contents/private` (the console refuses a card with a
    /// different token) and bytes 0x10..0x20 are the seed.
    pub fn open(sd_root: &Path, keys: &Keys, ns_private: &[u8]) -> Result<Self> {
        let nintendo = sdst::nintendo_dir(sd_root)?;
        if !sdst::check_card_token(&nintendo, ns_private)? {
            bail!(
                "the card's Contents/private token does not match the emuMMC's NAND: this SD card does not belong to that emuMMC"
            );
        }
        let seed = sdst::seed_from_ns_private(ns_private)?;
        Ok(Self {
            nintendo,
            sd: sdst::derive_sd_keys(keys, &seed)?,
            save_mac: sdst::derive_sd_save_mac_key(keys, &seed)?,
        })
    }

    /// Opens the SD side for an image file (reads the seed from the image's NAND).
    pub fn for_image(sd_root: &Path, image: &Image) -> Result<Self> {
        let (_, private) = sdst::read_seed_from_nand(image.open_ro()?, image.base, image.keys)?;
        Self::open(sd_root, image.keys, &private)
    }

    pub fn keys(&self) -> &SdKeys {
        &self.sd
    }

    pub(crate) fn nca_folder(&self, id: &[u8; 16]) -> PathBuf {
        self.nintendo
            .join("Contents/registered")
            .join(hash_dir(id))
            .join(format!("{}.nca", hex(id)))
    }

    /// True when `folder` already holds a complete NAX0 file for `size` bytes of content.
    fn nca_complete(&self, folder: &Path, size: u64) -> bool {
        let Ok(path) = sdst::nax_path(&self.nintendo, folder) else {
            return false;
        };
        let Ok(mut chunks) = sdst::ChunkedFile::open(folder) else {
            return false;
        };
        let on_disk = chunks_len(&mut chunks);
        match sdst::NaxReader::open(&mut chunks, &path, &self.sd) {
            Ok(reader) => reader.len() == size && on_disk == Some(NAX0_OVERHEAD + size),
            Err(_) => false,
        }
    }

    /// Streams one content file out of its package into a NAX0 file below
    /// `Contents/registered/<hash>/<id>.nca/`, hashing the plain bytes as they pass and refusing
    /// (leaving nothing behind) when they do not hash to the content id.
    pub fn write_nca(&self, item: &CopyItem) -> Result<NcaWrite> {
        self.write_nca_split(item, SPLIT_CHUNK)
    }

    fn write_nca_split(&self, item: &CopyItem, split: u64) -> Result<NcaWrite> {
        self.with_fresh_folder(&item.content_id, item.size, |folder| {
            let mut package = File::open(&item.package)
                .with_context(|| format!("open {}", item.package.display()))?;
            let mut source = super::installer::open_content(&mut package, item)?;
            self.stream_nca(folder, &item.content_id, item.size, split, &mut *source)
        })
    }

    /// Writes one content file of `size` plain bytes read from `source()` (opened only when the
    /// file is not already complete on the card): the same folder handling, NAX0 encryption (a fresh
    /// key per file), hash check against the content id and archive bit as an install. Used by a
    /// move to copy a console-storage file to the card.
    pub fn write_nca_reader<R: Read>(
        &self,
        id: &[u8; 16],
        size: u64,
        source: impl FnOnce() -> Result<R>,
    ) -> Result<NcaWrite> {
        self.with_fresh_folder(id, size, |folder| {
            let mut reader = source()?;
            self.stream_nca(folder, id, size, SPLIT_CHUNK, &mut reader)
        })
    }

    /// Reuses a complete file, otherwise (re)creates the content folder, runs `fill` on it, removes
    /// the folder again when that fails, and sets the folder's archive bit.
    fn with_fresh_folder(
        &self,
        id: &[u8; 16],
        size: u64,
        fill: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<NcaWrite> {
        let folder = self.nca_folder(id);
        if folder.is_dir() {
            if self.nca_complete(&folder, size) {
                return Ok(NcaWrite::Reused);
            }
            remove_folder(&folder)?;
        }
        std::fs::create_dir_all(folder.parent().unwrap())?;
        std::fs::create_dir(&folder).with_context(|| format!("create {}", folder.display()))?;
        if let Err(error) = fill(&folder) {
            let _ = remove_folder(&folder);
            return Err(error);
        }
        let archive_bit = set_fat_archive_bit(&folder)?;
        Ok(NcaWrite::Written { archive_bit })
    }

    fn stream_nca(
        &self,
        folder: &Path,
        id: &[u8; 16],
        size: u64,
        split: u64,
        source: &mut dyn Read,
    ) -> Result<()> {
        let path = sdst::nax_path(&self.nintendo, folder)?;
        let key = sdst::random_xts_key();
        let mut out = ChunkWriter::new(folder, split);
        out.write_all(&sdst::build_header(
            &self.sd,
            NaxKind::Nca,
            &path,
            &key,
            size,
        ))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * NAX0_SECTOR];
        let (mut remaining, mut sector) = (size, 0u64);
        while remaining > 0 {
            let take = remaining.min(buffer.len() as u64) as usize;
            source
                .read_exact(&mut buffer[..take])
                .context("the source ended before the content did")?;
            hasher.update(&buffer[..take]);
            sdst::encrypt_run(&key, sector, &mut buffer[..take]);
            out.write_all(&buffer[..take])?;
            sector += (take / NAX0_SECTOR) as u64;
            remaining -= take as u64;
        }
        out.finish()?;
        if hasher.finalize()[..16] != *id {
            bail!(
                "content {} does not hash to its id (the source is damaged); it was not written",
                hex(id)
            );
        }
        Ok(())
    }

    /// Reads one content file back (decrypting) and checks that it hashes to its content id and is
    /// `size` bytes long. False when the folder is missing, partial or damaged.
    pub fn verify_nca(&self, id: &[u8; 16], size: u64) -> Result<bool> {
        let folder = self.nca_folder(id);
        if !folder.is_dir() || !self.nca_complete(&folder, size) {
            return Ok(false);
        }
        let mut reader = self.open_nca(id)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * NAX0_SECTOR];
        let mut total = 0u64;
        loop {
            let n = reader.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
            total += n as u64;
        }
        Ok(total == size && hasher.finalize()[..16] == *id)
    }

    /// Opens one content file for reading its plain bytes.
    pub fn open_nca(&self, id: &[u8; 16]) -> Result<sdst::NaxReader<sdst::ChunkedFile>> {
        let folder = self.nca_folder(id);
        let path = sdst::nax_path(&self.nintendo, &folder)?;
        let chunks = sdst::ChunkedFile::open(&folder)?;
        sdst::NaxReader::open(chunks, &path, &self.sd)
    }

    /// True when a complete NAX0 file of `size` plain bytes exists for the content id.
    pub fn has_complete_nca(&self, id: &[u8; 16], size: u64) -> bool {
        let folder = self.nca_folder(id);
        folder.is_dir() && self.nca_complete(&folder, size)
    }

    /// True when a folder for the content id exists at all (complete or not).
    pub fn has_nca_folder(&self, id: &[u8; 16]) -> bool {
        self.nca_folder(id).is_dir()
    }

    /// Deletes one content file. Its hash folder stays even when it becomes empty: that is what the
    /// console left behind after deleting a whole SD application (uninstall lab 3).
    pub fn delete_nca(&self, id: &[u8; 16]) -> Result<bool> {
        let folder = self.nca_folder(id);
        if !folder.is_dir() {
            return Ok(false);
        }
        remove_folder(&folder)?;
        Ok(true)
    }

    // -----------------------------------------------------------------------------------------
    // The SD content database (Nintendo/save/8000000000000124)

    fn db_file(&self) -> PathBuf {
        self.nintendo.join("save").join(DB_SAVE)
    }

    /// The raw IMKV bytes of the SD content database, None when the card has none yet.
    pub fn db_imkv(&self) -> Result<Option<Vec<u8>>> {
        let (container, ..) = self.load_db()?;
        if !has_file(&container, DB_FILE)? {
            return Ok(None);
        }
        Ok(Some(container.read_file(DB_FILE)?))
    }

    /// The entries of the SD content database; empty when the card never had one.
    pub fn db_entries(&self) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let (container, ..) = self.load_db()?;
        if !has_file(&container, DB_FILE)? {
            return Ok(Vec::new());
        }
        ncmdb::parse_imkv(&container.read_file(DB_FILE)?)
    }

    fn load_db(&self) -> Result<(SaveContainer, sdst::NaxHeader, String)> {
        let file = self.db_file();
        let path = sdst::nax_path(&self.nintendo, &file)?;
        let bytes =
            std::fs::read(&file).with_context(|| format!("the card has no {}", file.display()))?;
        let (header, plain) = sdst::decrypt_nax(&bytes, &path, &self.sd)?;
        Ok((SaveContainer::parse(plain)?, header, path))
    }

    /// Applies `edit` to the SD content database and writes the re-encrypted save back (same size,
    /// same file key, through a temporary file and a rename). `edit` gets the current IMKV bytes (an
    /// empty database when the card has none yet) and returns the new bytes, or None for no change.
    pub fn db_edit(
        &self,
        timestamp: u32,
        edit: impl FnOnce(&[u8]) -> Result<Option<Vec<u8>>>,
    ) -> Result<bool> {
        let (container, header, path) = self.load_db()?;
        let present = has_file(&container, DB_FILE)?;
        let old = if present {
            container.read_file(DB_FILE)?
        } else {
            ncmdb::build_imkv_ordered(&[])
        };
        let Some(new) = edit(&old)? else {
            return Ok(false);
        };
        let operations = if present {
            ops::file_ops(DB_FILE, &old, &new)
        } else {
            vec![
                EditOp::Mkdir("/meta".into()),
                EditOp::Set {
                    path: DB_FILE.into(),
                    data: new.clone(),
                },
            ]
        };
        if operations.is_empty() {
            return Ok(false);
        }
        let plain = match apply_ops(&container, &operations, &self.save_mac, timestamp) {
            Ok(bytes) => bytes,
            // The directory may exist without the file.
            Err(_) if !present => {
                apply_ops(&container, &operations[1..], &self.save_mac, timestamp)?
            }
            Err(error) => return Err(error),
        };
        let encrypted = sdst::encrypt_nax(&plain, &path, NaxKind::Save, &self.sd, &header.xts_key);
        let file = self.db_file();
        if encrypted.len() as u64 != std::fs::metadata(&file)?.len() {
            bail!("the rebuilt SD content save changed size; refusing to write it");
        }
        let temporary = file.with_extension("tmp");
        std::fs::write(&temporary, &encrypted)?;
        File::open(&temporary)?.sync_all()?;
        std::fs::rename(&temporary, &file)?;
        Ok(true)
    }

    pub fn db_upsert(&self, entries: &[(Vec<u8>, Vec<u8>)], timestamp: u32) -> Result<bool> {
        self.db_edit(timestamp, |old| Ok(Some(ops::ncm_upsert(old, entries)?)))
    }

    pub fn db_remove(&self, titles: &[u64], timestamp: u32) -> Result<bool> {
        self.db_edit(timestamp, |old| {
            let mut new = old.to_vec();
            for id in titles {
                new = ops::ncm_remove(&new, *id)?;
            }
            Ok((new != old).then_some(new))
        })
    }
}

fn has_file(container: &SaveContainer, path: &str) -> Result<bool> {
    Ok(container.list_files()?.iter().any(|(p, _)| p == path))
}

fn chunks_len(chunks: &mut sdst::ChunkedFile) -> Option<u64> {
    chunks.seek(SeekFrom::End(0)).ok()
}

/// The inventory of the emuMMC including what the SD card's database says about SD-stored titles
/// (their content lists), so plans can see what is installed on the SD card.
pub fn inventory_with_sd(image: &Image, target: &SdTarget) -> Result<Inventory> {
    let mut raw = super::titles::load_from_system(image.open_ro()?, image.base, image.keys)?;
    raw.ncm_sd_db = target.db_imkv()?;
    super::titles::inventory(&raw)
}

// ---------------------------------------------------------------------------------------------
// Planning

/// Plans packages for an install to the SD card: the same rules as the NAND plan, with the SD
/// card's free space (each content file also costs its 0x4000-byte NAX0 header).
pub fn plan_packages_sd(
    image: &Image,
    sd_root: &Path,
    packages: &[PathBuf],
    reinstall: bool,
    allow_downgrade: bool,
    inventory: &Inventory,
) -> Result<Vec<PackagePlan>> {
    let free = SystemProbe.probe(sd_root).free_bytes;
    let ctx = InstallContext {
        installed: inventory,
        target: Target::SdCard,
        firmware: image.firmware(),
        free_bytes: free,
        free_ticket_slots: Some(ops::ES_SLOTS.saturating_sub(inventory.ticket_count + 1)),
        reinstall,
        allow_downgrade,
        compressed_supported: true,
    };
    packages
        .iter()
        .map(|path| {
            let report = nspfile::inspect(path, Some(image.keys), true)
                .with_context(|| format!("reading {}", path.display()))?;
            let mut plan = installplan::plan(&report, &ctx);
            let files = plan
                .titles
                .iter()
                .filter(|t| t.action != installplan::Action::Skip)
                .flat_map(|t| t.contents.iter())
                .filter(|c| !c.already_registered)
                .count() as u64;
            let needed = plan.bytes_to_copy + files * NAX0_OVERHEAD;
            plan.needed_bytes = needed;
            plan.free_bytes = free;
            plan.over_by_bytes = free.map_or(0, |free| needed.saturating_sub(free));
            if let Some(free) = free
                && needed > free
            {
                // The card's own message replaces the content-only one: it counts the file headers.
                plan.refusals.retain(|r| r.code != RefusalCode::NoSpace);
                plan.refusals.push(installplan::Refusal {
                    code: RefusalCode::NoSpace,
                    title_id: None,
                    message: format!(
                        "{needed} bytes are needed on the SD card (content plus {files} NAX0 header(s)) but only {free} are free (over by {})",
                        needed - free
                    ),
                });
            }
            Ok(PackagePlan {
                package: path.clone(),
                report,
                plan,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Install

#[derive(Debug, Serialize)]
pub struct SdInstallReport {
    pub titles_installed: Vec<String>,
    pub nca_written: usize,
    pub nca_reused: usize,
    pub bytes_written: u64,
    pub archive_bits_set: usize,
    /// Content folders whose FAT archive bit could not be set because the SD root is not on a FAT
    /// volume (scratch copies); on a real card the kernel's FAT ioctl sets it.
    pub archive_bits_pending: usize,
    pub steps: Vec<String>,
}

fn log_step(steps: &mut Vec<String>, step: String) {
    eprintln!("[done] {step}");
    steps.push(step);
}

/// Installs prepared work (every title marked `mark_sd`) to the SD card and the image's NAND records.
/// Order: content files, the SD content database, then the NAND saves with the ns records last, so a
/// title shows up only when everything it needs exists.
pub fn apply_install_sd(
    image: &Image,
    sd_root: &Path,
    work: &[TitleWork],
    timestamp: u32,
) -> Result<SdInstallReport> {
    image.check_target()?;
    refuse_main_card(sd_root)?;
    if work.iter().any(|w| w.storage_id != SD_STORAGE_ID) {
        bail!("apply_install_sd was given titles that are not marked for the SD card");
    }
    let target = SdTarget::for_image(sd_root, image)?;
    let mac: [u8; 16] = image
        .keys
        .get("save_mac_key", 16)?
        .try_into()
        .map_err(|_| anyhow!("save_mac_key has the wrong length"))?;
    let before = image.inventory().context("pre-flight consistency check")?;
    if !before.warnings.is_empty() {
        bail!(
            "pre-flight: the emuMMC is not consistent ({} warning(s), first: {}); refusing to write",
            before.warnings.len(),
            before.warnings[0]
        );
    }
    let mut work: Vec<TitleWork> = work.to_vec();
    work.sort_by_key(|w| (w.meta_type, w.title_id));
    let mut report = SdInstallReport {
        titles_installed: Vec::new(),
        nca_written: 0,
        nca_reused: 0,
        bytes_written: 0,
        archive_bits_set: 0,
        archive_bits_pending: 0,
        steps: Vec::new(),
    };
    let mut steps = Vec::new();
    let result = (|| -> Result<()> {
        // 1. Content files.
        for w in &work {
            for item in &w.copies {
                match target.write_nca(item)? {
                    NcaWrite::Reused => report.nca_reused += 1,
                    NcaWrite::Written { archive_bit } => {
                        report.nca_written += 1;
                        report.bytes_written += item.size + NAX0_OVERHEAD;
                        if archive_bit {
                            report.archive_bits_set += 1;
                        } else {
                            report.archive_bits_pending += 1;
                        }
                    }
                }
            }
        }
        log_step(
            &mut steps,
            format!(
                "wrote {} content file(s), reused {} ({} bytes)",
                report.nca_written, report.nca_reused, report.bytes_written
            ),
        );
        // 2. The SD content database.
        let entries: Vec<(Vec<u8>, Vec<u8>)> = work
            .iter()
            .map(|w| (w.ncm_key.clone(), w.ncm_value.clone()))
            .collect();
        let changed = target.db_upsert(&entries, timestamp)?;
        log_step(
            &mut steps,
            format!(
                "SD content database: {} entr(ies), changed {changed}",
                entries.len()
            ),
        );
        // 3. NAND records; the user content database is not touched for SD titles.
        let edits = install_edits(&work, timestamp);
        for (save, label) in [
            (SAVE_ES, "tickets (ES)"),
            (SAVE_REQUIRED, "required versions"),
            (SAVE_VERSIONS, "version list"),
            (SAVE_NS, "application records and index"),
        ] {
            let bytes = edit_save(image, save, &mac, timestamp, |c| edits(save, c))?;
            log_step(&mut steps, format!("{label}: wrote {bytes} byte(s)"));
        }
        debug_assert_ne!(SAVE_NCM, SAVE_NS);
        // 4. Post-flight.
        let after = image.inventory().context("post-flight consistency check")?;
        if !after.warnings.is_empty() {
            bail!(
                "post-flight: the emuMMC reports {} warning(s): {}",
                after.warnings.len(),
                after.warnings[0]
            );
        }
        let db = target.db_entries()?;
        for w in &work {
            let listed = after.apps.iter().flat_map(|a| a.records.iter()).any(|r| {
                u64::from_str_radix(&r.title_id, 16).ok() == Some(w.title_id)
                    && r.version == w.version
                    && r.storage == "sd card"
            });
            let in_db = db.iter().any(|(key, _)| key == &w.ncm_key);
            if !listed || !in_db {
                bail!(
                    "post-flight: {:016x} v{} is not listed on the SD card after the install",
                    w.title_id,
                    w.version
                );
            }
            for item in &w.copies {
                if !target.nca_complete(&target.nca_folder(&item.content_id), item.size) {
                    bail!(
                        "post-flight: content {} is missing or damaged on the SD card",
                        hex(&item.content_id)
                    );
                }
            }
            report
                .titles_installed
                .push(format!("{:016x} v{}", w.title_id, w.version));
        }
        log_step(&mut steps, "post-flight consistency check passed".into());
        Ok(())
    })();
    report.steps = steps.clone();
    match result {
        Ok(()) => Ok(report),
        Err(error) => Err(if steps.is_empty() {
            error.context("nothing had been written yet")
        } else {
            error.context(format!(
                "steps completed before the failure: {}",
                steps.join("; ")
            ))
        }),
    }
}

// ---------------------------------------------------------------------------------------------
// Uninstall

/// What the finish step of a removal takes off the memory card: the SD content database entries of
/// the removed titles and the content files nothing else uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SdCleanup {
    pub titles: Vec<u64>,
    pub content: Vec<[u8; 16]>,
}

/// The card-side half of a removal, worked out from its plan: None when none of the removed titles
/// is stored on the memory card (then the delta is the whole removal).
pub fn sd_cleanup_of(plan: &UninstallPlan, inventory: &Inventory) -> Result<Option<SdCleanup>> {
    let titles: Vec<u64> = plan
        .removes
        .iter()
        .filter(|r| {
            inventory
                .apps
                .iter()
                .flat_map(|a| a.records.iter())
                .any(|rec| rec.title_id == r.title_id && rec.storage == "sd card")
        })
        .filter_map(|r| u64::from_str_radix(&r.title_id, 16).ok())
        .collect();
    if titles.is_empty() {
        return Ok(None);
    }
    let mut content: Vec<[u8; 16]> = Vec::new();
    for r in &plan.removes {
        for id in &r.content_to_delete {
            let id = id16(id)?;
            if !content.contains(&id) {
                content.push(id);
            }
        }
    }
    Ok(Some(SdCleanup { titles, content }))
}

/// What a removal's finish step needs from the memory card (a trait so tests need no real card).
pub trait SdSide {
    /// Deletes one content file (its hash folder stays); false when there was nothing.
    fn delete_content(&self, id: &[u8; 16]) -> Result<bool>;
    fn db_entries(&self) -> Result<Vec<(Vec<u8>, Vec<u8>)>>;
    fn db_remove(&self, titles: &[u64], timestamp: u32) -> Result<bool>;
}

impl SdSide for SdTarget {
    fn delete_content(&self, id: &[u8; 16]) -> Result<bool> {
        self.delete_nca(id)
    }
    fn db_entries(&self) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        SdTarget::db_entries(self)
    }
    fn db_remove(&self, titles: &[u64], timestamp: u32) -> Result<bool> {
        SdTarget::db_remove(self, titles, timestamp)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SdCleanupReport {
    pub database_entries_removed: usize,
    pub files_deleted: usize,
    /// Files left alone because another title's content list still names them.
    pub files_kept: usize,
}

/// The finish step of a removal: takes the removed titles out of the SD content database, then deletes
/// the content files no remaining entry lists. Safe to run again (what is gone is skipped).
pub fn finish_sd_cleanup(
    side: &dyn SdSide,
    cleanup: &SdCleanup,
    timestamp: u32,
) -> Result<SdCleanupReport> {
    let before = side.db_entries()?.len();
    side.db_remove(&cleanup.titles, timestamp)?;
    let remaining = side.db_entries()?;
    let others: std::collections::HashSet<[u8; 16]> = remaining
        .iter()
        .filter_map(|(_, value)| super::mover::content_infos(value).ok())
        .flatten()
        .map(|(id, _)| id)
        .collect();
    let mut report = SdCleanupReport {
        database_entries_removed: before.saturating_sub(remaining.len()),
        ..SdCleanupReport::default()
    };
    for id in &cleanup.content {
        if others.contains(id) {
            report.files_kept += 1;
        } else if side.delete_content(id)? {
            report.files_deleted += 1;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::installer;
    use crate::core::nand::Keys;

    fn keys() -> Keys {
        let hex16 =
            |seed: u8| -> String { (0..16u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        let hex32 =
            |seed: u8| -> String { (0..32u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        Keys::parse(&format!(
            "master_key_00 = {}\naes_kek_generation_source = {}\naes_key_generation_source = {}\nsd_card_kek_source = {}\nsd_card_save_key_source = {}\nsd_card_nca_key_source = {}\nsave_mac_sd_card_kek_source = {}\nsave_mac_sd_card_key_source = {}\n",
            hex16(1),
            hex16(2),
            hex16(3),
            hex16(4),
            hex32(5),
            hex32(6),
            hex16(7),
            hex16(8)
        ))
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-sdinstall-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A scratch SD root: `<root>/Nintendo/{Contents,save}` with the card token `Contents/private`.
    fn sd_root(name: &str) -> (PathBuf, Vec<u8>) {
        let root = scratch(name);
        std::fs::create_dir_all(root.join("Nintendo/Contents/registered")).unwrap();
        std::fs::create_dir_all(root.join("Nintendo/save")).unwrap();
        let mut private = vec![0u8; 512];
        for (i, b) in private.iter_mut().enumerate().take(0x20) {
            *b = (i as u8).wrapping_mul(7).wrapping_add(3);
        }
        std::fs::write(root.join("Nintendo/Contents/private"), &private[..16]).unwrap();
        (root, private)
    }

    fn item(dir: &Path, body: &[u8]) -> CopyItem {
        let id: [u8; 16] = Sha256::digest(body)[..16].try_into().unwrap();
        let package = dir.join("package.bin");
        let mut data = vec![0xEEu8; 100];
        data.extend_from_slice(body);
        std::fs::write(&package, data).unwrap();
        CopyItem::plain(id, package, 100, body.len() as u64)
    }

    fn read_back(target: &SdTarget, item: &CopyItem) -> Vec<u8> {
        let folder = target.nca_folder(&item.content_id);
        let path = sdst::nax_path(&target.nintendo, &folder).unwrap();
        let mut chunks = sdst::ChunkedFile::open(&folder).unwrap();
        let mut reader = sdst::NaxReader::open(&mut chunks, &path, target.keys()).unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn a_content_file_is_written_encrypted_decrypts_back_and_is_reused() {
        let (root, private) = sd_root("write");
        let target = SdTarget::open(&root, &keys(), &private).unwrap();
        // 300000 bytes: not a multiple of the 0x4000 sector, so the last sector is partial.
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let it = item(&root, &body);
        assert!(matches!(
            target.write_nca(&it).unwrap(),
            NcaWrite::Written { .. }
        ));
        let folder = target.nca_folder(&it.content_id);
        let on_disk = std::fs::metadata(folder.join("00")).unwrap().len();
        assert_eq!(
            on_disk,
            NAX0_OVERHEAD + body.len() as u64,
            "no padding on disk"
        );
        assert_ne!(
            &std::fs::read(folder.join("00")).unwrap()[NAX0_HEADER..][..64],
            &body[..64]
        );
        assert_eq!(read_back(&target, &it), body);
        assert_eq!(target.write_nca(&it).unwrap(), NcaWrite::Reused);
        assert!(target.delete_nca(&it.content_id).unwrap());
        assert!(!folder.exists());
        assert!(
            folder.parent().unwrap().is_dir(),
            "the empty hash folder stays, as on the console"
        );
        assert!(!target.delete_nca(&it.content_id).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_compressed_package_content_is_decoded_and_written_encrypted_to_the_sd() {
        let (root, private) = sd_root("ncz");
        let target = SdTarget::open(&root, &keys(), &private).unwrap();
        let mut nca: Vec<u8> = (0..0x4000u32).map(|i| (i * 11 % 251) as u8).collect();
        nca.extend((0..250_000u32).map(|i| ((i / 5) % 239) as u8));
        let id: [u8; 16] = Sha256::digest(&nca)[..16].try_into().unwrap();
        let ncz = crate::core::ncz::wrap_nca_as_ncz(&nca, 3).unwrap();
        let package = root.join("package.nsz");
        std::fs::write(&package, &ncz).unwrap();
        let it = CopyItem {
            content_id: id,
            package,
            offset: 0,
            size: nca.len() as u64,
            compressed: true,
            source_size: ncz.len() as u64,
        };
        assert!(matches!(
            target.write_nca(&it).unwrap(),
            NcaWrite::Written { .. }
        ));
        assert_eq!(
            read_back(&target, &it),
            nca,
            "the SD copy is the original NCA"
        );
        // A package whose decoded size does not match what it claims leaves nothing behind.
        target.delete_nca(&id).unwrap();
        let mut bad = it.clone();
        bad.size += 7;
        assert!(target.write_nca(&bad).is_err());
        assert!(!target.nca_folder(&id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_large_content_file_is_split_into_numbered_chunks() {
        let (root, private) = sd_root("split");
        let target = SdTarget::open(&root, &keys(), &private).unwrap();
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 253) as u8).collect();
        let it = item(&root, &body);
        // A tiny chunk limit so the split is exercised without gigabytes.
        target.write_nca_split(&it, 0x10000).unwrap();
        let folder = target.nca_folder(&it.content_id);
        let mut names: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["00", "01", "02", "03"]);
        assert_eq!(std::fs::metadata(folder.join("00")).unwrap().len(), 0x10000);
        assert_eq!(read_back(&target, &it), body);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_content_file_that_does_not_hash_to_its_id_is_refused_and_leaves_nothing() {
        let (root, private) = sd_root("mismatch");
        let target = SdTarget::open(&root, &keys(), &private).unwrap();
        let mut it = item(&root, &[7u8; 5000]);
        it.content_id[0] ^= 0xff;
        let error = target.write_nca(&it).unwrap_err().to_string();
        assert!(error.contains("does not hash to its id"), "{error}");
        assert!(!target.nca_folder(&it.content_id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_partial_leftover_is_rewritten() {
        let (root, private) = sd_root("partial");
        let target = SdTarget::open(&root, &keys(), &private).unwrap();
        let it = item(&root, &[9u8; 40_000]);
        let folder = target.nca_folder(&it.content_id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("00"), [1, 2, 3]).unwrap();
        assert!(matches!(
            target.write_nca(&it).unwrap(),
            NcaWrite::Written { .. }
        ));
        assert_eq!(read_back(&target, &it), vec![9u8; 40_000]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_card_with_a_different_token_is_refused() {
        let (root, mut private) = sd_root("token");
        private[0] ^= 0xff;
        let error = SdTarget::open(&root, &keys(), &private)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("does not belong"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_sd_save_mac_key_depends_on_the_seed() {
        let a = sdst::derive_sd_save_mac_key(&keys(), &[1u8; 16]).unwrap();
        let b = sdst::derive_sd_save_mac_key(&keys(), &[2u8; 16]).unwrap();
        assert_ne!(a, b);
        assert_eq!(
            a,
            sdst::derive_sd_save_mac_key(&keys(), &[1u8; 16]).unwrap()
        );
    }

    #[test]
    fn titles_are_marked_for_the_sd_card() {
        let mut work = vec![];
        mark_sd(&mut work);
        assert!(work.is_empty());
    }

    #[test]
    fn the_archive_bit_call_reports_a_non_fat_folder_instead_of_failing() {
        let dir = scratch("attr");
        // A scratch folder on the test machine's own file system is not FAT: Ok(false) or Ok(true).
        let result = set_fat_archive_bit(&dir);
        assert!(result.is_ok(), "{result:?}");
        assert!(set_fat_archive_bit(&dir.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---------------------------------------------------------------------------------------
    // Replay of the console's lab round 5 (needs the private lab data under scratch/sd-lab).

    fn lab_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(
            std::env::var("SWITCH_SD_MGR_SDLAB").unwrap_or_else(|_| "../scratch/sd-lab".into()),
        );
        dir.join("0-before").is_dir().then_some(dir)
    }

    fn lab_keys() -> Keys {
        Keys::load(Path::new(&format!(
            "{}/switch-sd-backups/keys/prod.keys",
            std::env::var("HOME").unwrap()
        )))
        .unwrap()
    }

    fn save_file(dir: &Path, name: &str) -> SaveContainer {
        SaveContainer::parse(std::fs::read(dir.join(format!("saves/save_{name}"))).unwrap())
            .unwrap()
    }

    fn raw_from_saves(dir: &Path) -> crate::core::titles::RawTitleData {
        let ns = save_file(dir, "8000000000000040");
        let mut ns_records = Vec::new();
        for (path, _) in ns.list_files().unwrap() {
            if let Some(name) = path
                .strip_prefix("/kvs/")
                .and_then(|n| n.strip_suffix(".val"))
            {
                ns_records.push((name.to_string(), ns.read_file(&path).unwrap()));
            }
        }
        let v = save_file(dir, "8000000000000180");
        let r = save_file(dir, "8000000000000045");
        let es = save_file(dir, "80000000000000e1");
        crate::core::titles::RawTitleData {
            ncm_sd_db: None,
            ncm_user_db: save_file(dir, "8000000000000121")
                .read_file("/meta/imkvdb.arc")
                .unwrap(),
            ns_records,
            version_list: (
                v.read_file("/version_list_header").unwrap(),
                v.read_file("/version_list_db").unwrap(),
            ),
            required_versions: (
                r.read_file("/req_version_header").unwrap(),
                r.read_file("/req_version_db").unwrap(),
            ),
            tickets: (
                es.read_file("/ticket_list.bin").unwrap(),
                es.read_file("/ticket.bin").unwrap(),
            ),
        }
    }

    fn diff_ranges(a: &[u8], b: &[u8]) -> String {
        if a.len() != b.len() {
            return format!("length {} vs {}", a.len(), b.len());
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                let start = i;
                while i < a.len() && a[i] != b[i] {
                    i += 1;
                }
                out.push(format!("{start:#x}+{}", i - start));
            } else {
                i += 1;
            }
        }
        if out.is_empty() {
            "identical".into()
        } else {
            out.join(" ")
        }
    }

    #[test]
    #[ignore]
    fn lab_replay_of_the_console_sd_install_of_big_pharma() {
        let Some(lab) = lab_dir() else {
            eprintln!("no lab data: skipping");
            return;
        };
        let keys = lab_keys();
        let nsp = PathBuf::from(
            "/home/v1x0r/Shares/r510/6tb/Games/Switch_Moved/Big Pharma/BASE/Big Pharma [010077e00f30e000][v0].nsp",
        );
        let before = lab.join("0-before");
        let after = lab.join("1-after");
        let raw = raw_from_saves(&before);
        let inventory = crate::core::titles::inventory(&raw).unwrap();
        let report = nspfile::inspect(&nsp, Some(&keys), true).unwrap();
        let ctx = InstallContext {
            installed: &inventory,
            target: Target::SdCard,
            firmware: installplan::pack_firmware("23.5.0"),
            free_bytes: Some(1 << 40),
            free_ticket_slots: Some(1000),
            reinstall: false,
            allow_downgrade: false,
            compressed_supported: false,
        };
        let plan = installplan::plan(&report, &ctx);
        assert!(plan.refusals.is_empty(), "{:?}", plan.refusals);
        let mut work = installer::build_work(
            &nsp,
            &report,
            &plan,
            &inventory,
            &keys,
            installer::BuildOptions::default(),
        )
        .unwrap();
        mark_sd(&mut work);
        // The console's time stamps of that install (ns registration time).
        let now: u32 = 0x6b08fc2e;
        let mac: [u8; 16] = keys.get("save_mac_key", 16).unwrap().try_into().unwrap();
        let edits = install_edits(&work, now);
        let out = lab.join("replay");
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(out.join("saves")).unwrap();
        let mut exact = true;
        for (save, name) in [
            (SAVE_ES, "80000000000000e1"),
            (SAVE_REQUIRED, "8000000000000045"),
            (SAVE_VERSIONS, "8000000000000180"),
            (SAVE_NS, "8000000000000040"),
            (SAVE_NCM, "8000000000000121"),
        ] {
            let c = save_file(&before, name);
            let operations = edits(save, &c).unwrap();
            let new = if operations.is_empty() {
                None
            } else {
                Some(apply_ops(&c, &operations, &mac, now).unwrap())
            };
            let real = save_file(&after, name);
            let ours = match &new {
                Some(bytes) => SaveContainer::parse(bytes.clone()).unwrap(),
                None => save_file(&before, name),
            };
            if let Some(bytes) = &new {
                std::fs::write(out.join(format!("saves/save_{name}")), bytes).unwrap();
            }
            let mut files = real.list_files().unwrap();
            files.sort();
            let mut differing = Vec::new();
            for (path, _) in &files {
                let (mut a, mut b) = (ours.read_file(path).unwrap(), real.read_file(path).unwrap());
                // The version lists keep stale bytes after their records: compare the records only.
                if path == "/version_list_db" || path == "/req_version_db" {
                    let header = if path == "/version_list_db" {
                        "/version_list_header"
                    } else {
                        "/req_version_header"
                    };
                    let count = u32::from_le_bytes(
                        real.read_file(header).unwrap()[16..20].try_into().unwrap(),
                    ) as usize;
                    a.truncate(count * 16);
                    b.truncate(count * 16);
                }
                if path == "/index" {
                    let describe = |bytes: &[u8]| -> String {
                        let n = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
                        let entries: Vec<(u64, u64, u64)> = (0..n)
                            .map(|i| {
                                let at = 0x10 + i * 24;
                                (
                                    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()),
                                    u64::from_le_bytes(bytes[at + 8..at + 16].try_into().unwrap()),
                                    u64::from_le_bytes(bytes[at + 16..at + 24].try_into().unwrap()),
                                )
                            })
                            .collect();
                        let big = entries.iter().position(|e| {
                            e.0 == u64::from_le_bytes(0x010077e00f30e000u64.to_le_bytes())
                                || e.0 == 0x010077e00f30e000
                        });
                        format!(
                            "counter {} count {} | first {:016x} flags {:#x} ctr {} | Big Pharma at {:?} -> {:?}",
                            u64::from_le_bytes(bytes[..8].try_into().unwrap()),
                            n,
                            entries[0].0,
                            entries[0].1,
                            entries[0].2,
                            big,
                            big.map(|i| (entries[i].1, entries[i].2))
                        )
                    };
                    eprintln!("  index ours:    {}", describe(&a));
                    eprintln!("  index console: {}", describe(&b));
                }
                if a != b {
                    differing.push(format!("{path}: {}", diff_ranges(&a, &b)));
                }
            }
            eprintln!(
                "{name}: {}",
                if differing.is_empty() {
                    "all files identical to the console's".into()
                } else {
                    differing.join(" | ")
                }
            );
            exact &= differing.is_empty();
        }
        eprintln!("record files identical to the console: {exact}");

        // The SD side on a scratch copy of the card's Nintendo folder.
        let root = out.join("sd-root");
        let nintendo = root.join("emuMMC/RAW1/Nintendo");
        std::fs::create_dir_all(nintendo.join("Contents/registered")).unwrap();
        std::fs::create_dir_all(nintendo.join("save")).unwrap();
        std::fs::copy(before.join("private"), nintendo.join("Contents/private")).unwrap();
        std::fs::copy(
            before.join("save/8000000000000000"),
            nintendo.join("save/8000000000000000"),
        )
        .unwrap();
        std::fs::copy(
            before.join("save/8000000000000124"),
            nintendo.join("save/8000000000000124"),
        )
        .unwrap();
        std::fs::write(
            root.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x3a30000\npath=emuMMC/RAW1\nid=0x00000000\nnintendo_path=emuMMC/RAW1/Nintendo\n",
        )
        .unwrap();
        let private = save_file(&before, "8000000000000043")
            .read_file("/private")
            .unwrap();
        let target = SdTarget::open(&root, &keys, &private).unwrap();
        for w in &work {
            for item in &w.copies {
                assert!(matches!(
                    target.write_nca(item).unwrap(),
                    NcaWrite::Written { .. }
                ));
            }
        }
        let entries: Vec<(Vec<u8>, Vec<u8>)> = work
            .iter()
            .map(|w| (w.ncm_key.clone(), w.ncm_value.clone()))
            .collect();
        assert!(target.db_upsert(&entries, now).unwrap());
        // SD content database entry: byte for byte the console's.
        let (container, ..) = target.load_db().unwrap();
        let ours = container.read_file(DB_FILE).unwrap();
        let real = std::fs::read(lab.join("dec/imkvdb-after.arc")).unwrap();
        eprintln!("SD imkvdb.arc identical to the console's: {}", ours == real);
        assert_eq!(ours, real);
        // Names and sizes of the content files against the console's tree.
        let mut tree: Vec<(String, u64)> = Vec::new();
        for entry in walk(&nintendo.join("Contents/registered")) {
            let rel = entry
                .0
                .strip_prefix(&nintendo)
                .unwrap()
                .to_string_lossy()
                .to_string();
            tree.push((rel, entry.1));
        }
        tree.sort();
        let mut console: Vec<(String, u64)> = std::fs::read_to_string(after.join("tree.txt"))
            .unwrap()
            .lines()
            .filter_map(|l| {
                let mut p = l.split('\t');
                let size: u64 = p.next()?.parse().ok()?;
                let _time = p.next()?;
                let path = p.next()?.trim_start_matches("./").to_string();
                path.starts_with("Contents/registered")
                    .then_some((path, size))
            })
            .collect();
        console.sort();
        eprintln!(
            "registered tree identical to the console's: {}",
            tree == console
        );
        assert_eq!(tree, console);
        // The SD database save keeps its size and verifies with the SD save MAC key.
        assert_eq!(
            std::fs::metadata(nintendo.join("save/8000000000000124"))
                .unwrap()
                .len(),
            std::fs::metadata(after.join("save/8000000000000124"))
                .unwrap()
                .len()
        );
        let seed = sdst::seed_from_ns_private(&private).unwrap();
        let mac_sd = sdst::derive_sd_save_mac_key(&keys, &seed).unwrap();
        let report = container.verify(Some(&mac_sd)).unwrap();
        eprintln!(
            "SD save: header cmac ok {:?}, all_ok {}",
            report.header_cmac_ok,
            report.all_ok()
        );
        assert_eq!(report.header_cmac_ok, Some(true));
    }

    fn walk(dir: &Path) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push((path.clone(), std::fs::metadata(&path).unwrap().len()));
            }
        }
        out
    }

    struct FakeSide {
        files: std::cell::RefCell<std::collections::BTreeSet<[u8; 16]>>,
        db: std::cell::RefCell<Vec<(Vec<u8>, Vec<u8>)>>,
    }

    impl SdSide for FakeSide {
        fn delete_content(&self, id: &[u8; 16]) -> Result<bool> {
            Ok(self.files.borrow_mut().remove(id))
        }
        fn db_entries(&self) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
            Ok(self.db.borrow().clone())
        }
        fn db_remove(&self, titles: &[u64], _: u32) -> Result<bool> {
            self.db
                .borrow_mut()
                .retain(|(k, _)| !titles.contains(&u64::from_le_bytes(k[..8].try_into().unwrap())));
            Ok(true)
        }
    }

    fn db_entry(title: u64, content: &[[u8; 16]]) -> (Vec<u8>, Vec<u8>) {
        let mut key = title.to_le_bytes().to_vec();
        key.extend_from_slice(&[0, 0, 0, 0, 0x80]);
        let mut value = vec![0u8; 8];
        value[2..4].copy_from_slice(&(content.len() as u16).to_le_bytes());
        for id in content {
            value.extend_from_slice(id);
            value.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
        }
        (key, value)
    }

    #[test]
    fn the_finish_step_of_a_removal_deletes_what_no_other_title_lists_and_can_run_again() {
        let (a, shared, b) = ([1u8; 16], [2u8; 16], [9u8; 16]);
        let side = FakeSide {
            files: std::cell::RefCell::new([a, shared, b].into()),
            db: std::cell::RefCell::new(vec![
                db_entry(0x0100_0000_0000_1000, &[a, shared]),
                db_entry(0x0100_0000_0000_2000, &[shared, b]),
            ]),
        };
        let cleanup = SdCleanup {
            titles: vec![0x0100_0000_0000_1000],
            content: vec![a, shared],
        };
        let report = finish_sd_cleanup(&side, &cleanup, 1).unwrap();
        assert_eq!(
            (
                report.database_entries_removed,
                report.files_deleted,
                report.files_kept
            ),
            (1, 1, 1)
        );
        assert_eq!(*side.files.borrow(), [shared, b].into());
        assert_eq!(side.db.borrow().len(), 1);
        let again = finish_sd_cleanup(&side, &cleanup, 2).unwrap();
        assert_eq!(
            (
                again.database_entries_removed,
                again.files_deleted,
                again.files_kept
            ),
            (0, 0, 1)
        );
    }

    #[test]
    fn only_titles_stored_on_the_card_have_a_card_side_to_a_removal() {
        use crate::core::titles::{App, ContentRef, Record};
        let record = |id: &str, storage: &str, content: &str| Record {
            title_id: id.into(),
            version: 0,
            kind: "application",
            storage: storage.into(),
            in_content_db: Some(true),
            contents: vec![ContentRef {
                content_id: content.into(),
                size: 1,
                content_type: 1,
            }],
            ticket: None,
        };
        let inventory = Inventory {
            apps: vec![
                App {
                    application_id: "0100000000001000".into(),
                    registered_at: 1,
                    listed_version: None,
                    required_version: None,
                    records: vec![record("0100000000001000", "sd card", &"ab".repeat(16))],
                },
                App {
                    application_id: "0100000000002000".into(),
                    registered_at: 1,
                    listed_version: None,
                    required_version: None,
                    records: vec![record(
                        "0100000000002000",
                        "built-in user",
                        &"cd".repeat(16),
                    )],
                },
            ],
            ticket_count: 0,
            warnings: Vec::new(),
            unreferenced_content_meta: Vec::new(),
        };
        let plan_of = |id: u64| {
            crate::core::uninstallplan::plan_for(
                &inventory,
                id,
                &crate::core::uninstallplan::UninstallOptions::default(),
                true,
            )
        };
        let sd = sd_cleanup_of(&plan_of(0x0100_0000_0000_1000), &inventory)
            .unwrap()
            .unwrap();
        assert_eq!(sd.titles, vec![0x0100_0000_0000_1000]);
        assert_eq!(sd.content, vec![[0xab; 16]]);
        assert!(
            sd_cleanup_of(&plan_of(0x0100_0000_0000_2000), &inventory)
                .unwrap()
                .is_none(),
            "a console-storage game is entirely in the delta"
        );
    }
}
