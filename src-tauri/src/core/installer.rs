// ./src-tauri/src/core/installer.rs
//! Offline install and uninstall of games in the NAND USER partition of an emuMMC image file.
//! Operational Notes: this is the only module that writes titles. It writes to a regular image
//! FILE only (never a card or block device, never the read-only base image) and only after the
//! planners (`installplan`, `uninstallplan`) have accepted the request. Install order mirrors the
//! hardware-proven firmware install: content NCAs first (hashed while streaming, refused on a
//! mismatch), then the system saves (tickets, required versions, version list, ns records, and the
//! content meta database last), each written back as a byte-range patch of the save file, then
//! archive bits. A consistency check of the whole emuMMC (`installed-titles`) runs before and after.
//! Record edits come from `titleops`; the save writer is `savefs::apply_ops`.
use super::installplan::{self, Action, InstallContext, InstallPlan, Target};
use super::nand::{self, Keys};
use super::ncmdb::{self, ContentRecord};
use super::ncz;
use super::nspfile::{self, EntryKind, PackageReport, Window};
use super::overlay::{Device, OverlayShared};
use super::savefs::{EditOp, SaveContainer, apply_ops};
use super::titleops as ops;
use super::titles::{self, Inventory, StorageRecord};
use super::uninstallplan::UninstallPlan;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Largest size of one chunk file of an NCA (Horizon splits larger NCAs into `00`, `01`, ...).
pub const NCA_CHUNK: u64 = 0xFFFF_0000;

/// Refuses anything but a writable regular image file that is not a protected base image.
pub fn check_image_target(path: &Path) -> Result<()> {
    let text = path.to_string_lossy();
    if super::nandstore::names_a_set(path) {
        bail!(
            "{text} is part of an emuMMC kept as files on a card (or a backup set): it is never written as a plain image file. Build a change file (a delta) and apply it, which checks the card and keeps an undo file"
        );
    }
    if text.starts_with("card:") || text.starts_with("/dev/") {
        bail!(
            "{text} is not an image file: the installer writes image copies only, never cards or devices"
        );
    }
    let meta = std::fs::symlink_metadata(path)
        .with_context(|| format!("Unable to read {}", path.display()))?;
    if !meta.file_type().is_file() {
        bail!(
            "{} is not a regular file (symbolic links and devices are refused)",
            path.display()
        );
    }
    if meta.permissions().readonly() {
        bail!(
            "{} is read-only (the protected base image is read-only): refusing",
            path.display()
        );
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if name.contains("RIGHT-BEFORE") || name.contains("BEFORE-firmware") {
        bail!("{name} looks like a protected backup image: refusing");
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("{} cannot be opened for writing", path.display()))?;
    Ok(())
}

pub fn unix_now() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn id16(text: &str) -> Result<[u8; 16]> {
    if text.len() != 32 {
        bail!("{text} is not a 32-digit id");
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)
            .map_err(|_| anyhow!("{text} is not hex"))?;
    }
    Ok(out)
}

pub(crate) fn hash_dir(content_id: &[u8; 16]) -> String {
    format!("{:08X}", Sha256::digest(content_id)[0])
}

// ---------------------------------------------------------------------------------------------
// Image access

/// Everything needed to reach one emuMMC image.
pub struct Image<'a> {
    pub path: &'a Path,
    pub base: u64,
    pub keys: &'a Keys,
    /// When set, every read and write goes through this copy-on-write overlay over `path`, which is
    /// only ever opened read-only (so `path` may be a card): the result is exported as a delta file.
    pub overlay: Option<&'a OverlayShared>,
}

impl<'a> Image<'a> {
    /// An image file that is read and written directly.
    pub fn file(path: &'a Path, base: u64, keys: &'a Keys) -> Self {
        Self {
            path,
            base,
            keys,
            overlay: None,
        }
    }

    /// An overlay over `path` (a device or an image opened read-only by the overlay itself).
    pub fn overlaid(path: &'a Path, base: u64, keys: &'a Keys, overlay: &'a OverlayShared) -> Self {
        Self {
            path,
            base,
            keys,
            overlay: Some(overlay),
        }
    }

    /// Refuses everything but a writable regular image file, unless the image is an overlay (which
    /// can only write into its own spill file, never into `path`).
    pub fn check_target(&self) -> Result<()> {
        match self.overlay {
            Some(_) => Ok(()),
            None => check_image_target(self.path),
        }
    }

    fn open_rw(&self) -> Result<Device<'a>> {
        match self.overlay {
            Some(overlay) => Ok(Device::Overlay(overlay.handle())),
            None if super::nandstore::names_a_set(self.path) => bail!(
                "{} is part of an emuMMC kept as files: it is never written directly",
                self.path.display()
            ),
            None => OpenOptions::new()
                .read(true)
                .write(true)
                .open(self.path)
                .map(Device::File)
                .with_context(|| format!("Unable to open {} for writing", self.path.display())),
        }
    }

    /// A writable handle for the safe card-health fixes (an overlay or an image file only: the
    /// caller has run `check_target`).
    pub(crate) fn open_rw_pub(&self) -> Result<Device<'a>> {
        self.open_rw()
    }

    pub(crate) fn open_ro(&self) -> Result<Device<'a>> {
        match self.overlay {
            Some(overlay) => Ok(Device::Overlay(overlay.handle_read_only())),
            None => match super::nandstore::open_special(self.path, false)? {
                Some(store) => Ok(Device::Split(nand::SplitImage::from_store(store))),
                None => Ok(Device::File(File::open(self.path)?)),
            },
        }
    }

    pub fn inventory(&self) -> Result<Inventory> {
        let raw = titles::load_from_system(self.open_ro()?, self.base, self.keys)?;
        titles::inventory(&raw)
    }

    /// Free bytes in the USER partition (read-only look at the FAT).
    pub fn user_free_bytes(&self) -> Result<u64> {
        let volume = nand::open_partition_rw(self.open_ro()?, self.base, self.keys, "USER")?;
        let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
            .map_err(|e| anyhow!("USER is not a readable FAT volume: {e:?}"))?;
        let stats = fs.stats().map_err(|e| anyhow!("USER statistics: {e:?}"))?;
        Ok(u64::from(stats.free_clusters()) * u64::from(stats.cluster_size()))
    }

    pub fn firmware(&self) -> Option<u32> {
        let report =
            nand::read_firmware(self.open_ro().ok()?, self.base, self.keys, "image").ok()?;
        installplan::pack_firmware(&report.version?.as_triplet())
    }
}

/// Reports every step that finished, also when a later step failed.
#[derive(Debug, Default, Serialize)]
pub struct StepLog {
    pub completed: Vec<String>,
}

impl StepLog {
    fn done(&mut self, step: impl Into<String>) {
        let step = step.into();
        eprintln!("[done] {step}");
        self.completed.push(step);
    }

    fn fail(&self, error: anyhow::Error) -> anyhow::Error {
        if self.completed.is_empty() {
            error.context("nothing had been written yet")
        } else {
            error.context(format!(
                "steps completed before the failure: {}",
                self.completed.join("; ")
            ))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Preparing an install

/// One content file to copy out of a package.
#[derive(Debug, Clone)]
pub struct CopyItem {
    pub content_id: [u8; 16],
    pub package: PathBuf,
    /// Offset of the file inside the package.
    pub offset: u64,
    /// Size of the ORIGINAL NCA (what is hashed, checked against the content id and installed).
    pub size: u64,
    /// The package stores this content as an NCZ (zstd-compressed, decrypted body): it is
    /// streamed back to the original NCA bytes while it is copied.
    pub compressed: bool,
    /// Size of the file inside the package (the NCZ's size when compressed, else `size`).
    pub source_size: u64,
}

impl CopyItem {
    /// A plain NCA stored as it is.
    pub fn plain(content_id: [u8; 16], package: PathBuf, offset: u64, size: u64) -> Self {
        Self {
            content_id,
            package,
            offset,
            size,
            compressed: false,
            source_size: size,
        }
    }
}

/// Opens the original NCA bytes of a content file: a window of the package for a plain NCA, or the
/// streaming NCZ decoder for a compressed one. Nothing is written or buffered beyond the decoder's
/// own buffers, so a 14 GB package never needs a temporary file.
pub fn open_content<'a>(file: &'a mut File, item: &CopyItem) -> Result<Box<dyn Read + 'a>> {
    if item.compressed {
        let reader = ncz::NczReader::open(Window::new(file, item.offset, item.source_size))
            .with_context(|| {
                format!(
                    "content {} is not a readable compressed (NCZ) file",
                    hex(&item.content_id)
                )
            })?;
        if reader.nca_size() != item.size {
            bail!(
                "content {} decompresses to {} bytes but its package lists {}: the package is damaged",
                hex(&item.content_id),
                reader.nca_size(),
                item.size
            );
        }
        Ok(Box::new(reader))
    } else {
        file.seek(SeekFrom::Start(item.offset))?;
        Ok(Box::new(file.take(item.size)))
    }
}

/// Everything one title needs, resolved from its package.
#[derive(Debug, Clone)]
pub struct TitleWork {
    pub title_id: u64,
    pub version: u32,
    pub meta_type: u8,
    pub application_id: u64,
    pub action: Action,
    pub copies: Vec<CopyItem>,
    pub ncm_key: Vec<u8>,
    pub ncm_value: Vec<u8>,
    /// `(rights id, normalized ticket bytes)`.
    pub ticket: Option<([u8; 16], Vec<u8>)>,
    /// Content ids of the version this title replaces (upgrade or reinstall), for cleanup.
    pub replaced_content: Vec<String>,
    /// Storage the title is installed to: 4 = NAND user (the default), 5 = SD card.
    pub storage_id: u8,
}

fn stem_id(name: &str) -> Option<[u8; 16]> {
    let file = name.rsplit('/').next().unwrap_or(name);
    id16(file.split('.').next()?).ok()
}

/// Resolves a planned package into per-title work: content offsets, the database entry computed
/// from the package's own CNMT, and the normalized ticket.
/// How the database entry of a title is derived from its CNMT.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    /// Keep the package's required system version in the database entry. By default it is zeroed,
    /// exactly as the entries of the hardware-proven installs on a real emuMMC are (the firmware
    /// check is then left to `install-plan`'s warning).
    pub keep_required_system_version: bool,
}

/// Makes a CNMT extended header the way the console's database stores it: the required system
/// version is zeroed (unless kept; native console installs have 0 there). A patch's extended-data
/// size is KEPT and the extended data follows the content infos in the value: native patch entries
/// carry it (37 of 44 on a real card), while homebrew-written update entries (DBI, this tool's
/// earlier versions) had it zeroed and cannot be moved between storages by the console.
pub fn sanitize_extended_header(
    meta_type: u8,
    extended_header: &mut [u8],
    keep_system_version: bool,
) {
    if matches!(meta_type, 0x80 | 0x81) && !keep_system_version && extended_header.len() >= 12 {
        extended_header[8..12].fill(0);
    }
}

pub fn build_work(
    package: &Path,
    report: &PackageReport,
    plan: &InstallPlan,
    inventory: &Inventory,
    keys: &Keys,
    options: BuildOptions,
) -> Result<Vec<TitleWork>> {
    let mut file = File::open(package)?;
    let len = file.metadata()?.len();
    let (_, listing, _) = nspfile::list_package(&mut file, len)?;
    // An XCI also carries the console's `update` firmware and a `logo`: only the game's own
    // partition (`secure`, or `normal` on very old dumps) is installable.
    let game_partition = if listing
        .entries
        .iter()
        .any(|e| e.name.starts_with("secure/"))
    {
        Some("secure/")
    } else if listing
        .entries
        .iter()
        .any(|e| e.name.starts_with("normal/"))
    {
        Some("normal/")
    } else {
        None
    };
    let by_name: BTreeMap<String, &nspfile::Entry> = listing
        .entries
        .iter()
        .filter(|e| game_partition.is_none_or(|p| e.name.starts_with(p)))
        .map(|e| {
            (
                e.name
                    .rsplit('/')
                    .next()
                    .unwrap_or(&e.name)
                    .to_ascii_lowercase(),
                e,
            )
        })
        .collect();
    let mut out = Vec::new();
    for planned in plan.titles.iter().filter(|t| t.action != Action::Skip) {
        let meta = report
            .metas
            .iter()
            .find(|m| m.title_id == planned.title_id)
            .ok_or_else(|| anyhow!("{} is planned but not in the package", planned.title_id))?;
        let title_id = u64::from_str_radix(&meta.title_id, 16)?;
        // An XCI names its files `secure/<id>...`; the lookup table is keyed by the bare file name.
        let meta_name = meta
            .meta_nca
            .rsplit('/')
            .next()
            .unwrap_or(&meta.meta_nca)
            .to_ascii_lowercase();
        let meta_entry = by_name
            .get(&meta_name)
            .ok_or_else(|| anyhow!("meta NCA {} not found in the package", meta.meta_nca))?;
        let mut meta_bytes = vec![0u8; meta_entry.size as usize];
        {
            let mut window = Window::new(&mut file, meta_entry.offset, meta_entry.size);
            window.read_exact(&mut meta_bytes)?;
        }
        let meta_id =
            stem_id(&meta.meta_nca).ok_or_else(|| anyhow!("meta NCA name is not an id"))?;
        let cnmt_bytes = nand::read_cnmt(&mut Cursor::new(&meta_bytes), keys)?
            .ok_or_else(|| anyhow!("no CNMT could be read from {}", meta.meta_nca))?;
        let mut cnmt = ncmdb::parse_cnmt(&cnmt_bytes)?;
        // The console registers the meta NCA and every content except delta fragments.
        cnmt.contents.retain(|c| c.content_type != 6);
        sanitize_extended_header(
            cnmt.meta_type,
            &mut cnmt.extended_header,
            options.keep_required_system_version,
        );
        let meta_record = ContentRecord {
            id: meta_id,
            size: meta_entry.size,
            content_type: 0,
            id_offset: 0,
        };
        let ncm_key = ncmdb::db_key(&cnmt);
        let ncm_value = ncmdb::db_value(&cnmt, &meta_record);

        let mut copies = vec![CopyItem::plain(
            meta_id,
            package.to_path_buf(),
            meta_entry.offset,
            meta_entry.size,
        )];
        for content in &planned.contents {
            if content.already_registered {
                continue;
            }
            let id = id16(&content.content_id)?;
            if id == meta_id {
                continue;
            }
            if let Some(entry) = by_name.get(&format!("{}.nca", content.content_id)) {
                copies.push(CopyItem::plain(
                    id,
                    package.to_path_buf(),
                    entry.offset,
                    entry.size,
                ));
            } else if let Some(entry) = by_name.get(&format!("{}.ncz", content.content_id)) {
                // Compressed source (NSZ/XCZ): the cnmt lists the size of the original NCA.
                copies.push(CopyItem {
                    content_id: id,
                    package: package.to_path_buf(),
                    offset: entry.offset,
                    size: content.size,
                    compressed: true,
                    source_size: entry.size,
                });
            } else {
                bail!("content {} is not in the package", content.content_id);
            }
        }
        let ticket = match &planned.ticket_rights_id {
            Some(rights) => {
                let info = report
                    .tickets
                    .iter()
                    .find(|t| &t.rights_id == rights)
                    .ok_or_else(|| anyhow!("ticket {rights} not described by the package"))?;
                let entry = listing
                    .entries
                    .iter()
                    .find(|e| {
                        classify_ticket(&e.name)
                            && e.name
                                .rsplit('/')
                                .next()
                                .unwrap_or(&e.name)
                                .eq_ignore_ascii_case(&info.name)
                    })
                    .ok_or_else(|| anyhow!("ticket file {} not found", info.name))?;
                let mut bytes = vec![0u8; entry.size as usize];
                Window::new(&mut file, entry.offset, entry.size).read_exact(&mut bytes)?;
                titles::normalize_ticket(&mut bytes);
                Some((id16(rights)?, bytes))
            }
            None => None,
        };
        let application_id = match meta.meta_type {
            0x80 => title_id,
            _ => meta
                .related_id
                .as_deref()
                .and_then(|r| u64::from_str_radix(r, 16).ok())
                .ok_or_else(|| anyhow!("{} has no related application id", meta.title_id))?,
        };
        // Content of the replaced version that the new version does not use.
        let new_ids: BTreeSet<String> = planned
            .contents
            .iter()
            .map(|c| c.content_id.clone())
            .collect();
        let replaced_content = inventory
            .apps
            .iter()
            .flat_map(|a| a.records.iter())
            .filter(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(title_id))
            .flat_map(|r| r.contents.iter().map(|c| c.content_id.clone()))
            .filter(|c| !new_ids.contains(c) && *c != hex(&meta_id))
            .collect();
        out.push(TitleWork {
            title_id,
            version: meta.version,
            meta_type: meta.meta_type,
            application_id,
            action: planned.action,
            copies,
            ncm_key,
            ncm_value,
            ticket,
            replaced_content,
            storage_id: 4,
        });
    }
    Ok(out)
}

fn classify_ticket(name: &str) -> bool {
    nspfile::classify(name) == EntryKind::Ticket
}

// ---------------------------------------------------------------------------------------------
// Writing NCAs

fn copy_nca<T: Read + Write + Seek>(
    registered: &fatfs::Dir<'_, T>,
    item: &CopyItem,
) -> Result<bool> {
    let mut package = File::open(&item.package)?;
    let mut source = open_content(&mut package, item)?;
    copy_nca_from(registered, &item.content_id, item.size, &mut *source)
}

/// Writes one content file of `size` original bytes read from `source` below `registered` (the
/// folder layout the console writes), hashing while it streams: nothing is left behind when the
/// bytes do not hash to the content id. False when an identical copy was already there.
pub(crate) fn copy_nca_from<T: Read + Write + Seek>(
    registered: &fatfs::Dir<'_, T>,
    content_id: &[u8; 16],
    size: u64,
    source: &mut dyn Read,
) -> Result<bool> {
    let hash = hash_dir(content_id);
    let name = format!("{}.nca", hex(content_id));
    let hash_dir_handle = match registered.open_dir(&hash) {
        Ok(dir) => dir,
        Err(_) => registered
            .create_dir(&hash)
            .map_err(|e| anyhow!("create {hash}: {e:?}"))?,
    };
    if let Ok(existing) = hash_dir_handle.open_dir(&name) {
        let mut total = 0u64;
        for entry in existing.iter().flatten() {
            if entry.file_name() != "." && entry.file_name() != ".." {
                total += entry.len();
            }
        }
        if total == size {
            return Ok(false);
        }
        // A partial or different copy: remove it and write it again.
        let parts: Vec<String> = existing
            .iter()
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| n != "." && n != "..")
            .collect();
        for part in parts {
            existing
                .remove(&part)
                .map_err(|e| anyhow!("remove {name}/{part}: {e:?}"))?;
        }
        hash_dir_handle
            .remove(&name)
            .map_err(|e| anyhow!("remove {name}: {e:?}"))?;
    }
    let dir = hash_dir_handle
        .create_dir(&name)
        .map_err(|e| anyhow!("create {name}: {e:?}"))?;
    let mut hasher = Sha256::new();
    let mut remaining = size;
    let mut chunk_index = 0u32;
    let mut buffer = vec![0u8; 1 << 20];
    while remaining > 0 {
        let chunk = remaining.min(NCA_CHUNK);
        let mut part = dir
            .create_file(&format!("{chunk_index:02}"))
            .map_err(|e| anyhow!("create {name}/{chunk_index:02}: {e:?}"))?;
        part.truncate().map_err(|e| anyhow!("truncate: {e:?}"))?;
        let mut left = chunk;
        while left > 0 {
            let want = (left as usize).min(buffer.len());
            source.read_exact(&mut buffer[..want])?;
            hasher.update(&buffer[..want]);
            part.write_all(&buffer[..want])
                .map_err(|e| anyhow!("writing {name}: {e:?}"))?;
            left -= want as u64;
        }
        part.flush().map_err(|e| anyhow!("flush: {e:?}"))?;
        remaining -= chunk;
        chunk_index += 1;
    }
    let digest = hasher.finalize();
    if digest[..16] != *content_id {
        // Never leave a corrupt NCA behind.
        let parts: Vec<String> = dir
            .iter()
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| n != "." && n != "..")
            .collect();
        for part in parts {
            let _ = dir.remove(&part);
        }
        let _ = hash_dir_handle.remove(&name);
        bail!(
            "content {} does not hash to its id (the package is damaged); it was not installed",
            hex(content_id)
        );
    }
    Ok(true)
}

pub(crate) fn delete_nca<T: Read + Write + Seek>(
    registered: &fatfs::Dir<'_, T>,
    id: &[u8; 16],
) -> Result<bool> {
    let hash = hash_dir(id);
    let name = format!("{}.nca", hex(id));
    let Ok(hash_handle) = registered.open_dir(&hash) else {
        return Ok(false);
    };
    let Ok(dir) = hash_handle.open_dir(&name) else {
        return Ok(false);
    };
    let parts: Vec<String> = dir
        .iter()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n != "." && n != "..")
        .collect();
    for part in parts {
        dir.remove(&part)
            .map_err(|e| anyhow!("remove {name}/{part}: {e:?}"))?;
    }
    hash_handle
        .remove(&name)
        .map_err(|e| anyhow!("remove {name}: {e:?}"))?;
    Ok(true)
}

pub(crate) fn set_archive_bits(image: &Image, hashes: &BTreeSet<String>) -> Result<usize> {
    let mut volume = nand::open_partition_rw(image.open_rw()?, image.base, image.keys, "USER")?;
    let mut changed = 0;
    for hash in hashes {
        changed +=
            super::fatraw::set_archive_on_nca_dirs(&mut volume, &["Contents", "registered", hash])?;
    }
    volume.flush()?;
    Ok(changed)
}

// ---------------------------------------------------------------------------------------------
// Saves

pub(crate) const SAVE_NS: &str = "/save/8000000000000040";
pub(crate) const SAVE_VERSIONS: &str = "/save/8000000000000180";
pub(crate) const SAVE_REQUIRED: &str = "/save/8000000000000045";
pub(crate) const SAVE_ES: &str = "/save/80000000000000e1";
pub(crate) const SAVE_NCM: &str = "/save/8000000000000121";

/// Applies `edit` to one system save and writes only the changed byte ranges back into the SYSTEM
/// partition. `edit` receives the parsed container and returns the file operations.
pub(crate) fn edit_save(
    image: &Image,
    save_path: &str,
    mac: &[u8; 16],
    timestamp: u32,
    edit: impl FnOnce(&SaveContainer) -> Result<Vec<EditOp>>,
) -> Result<usize> {
    let volume = nand::open_partition_rw(image.open_rw()?, image.base, image.keys, "SYSTEM")?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;
    let mut file = fs
        .root_dir()
        .open_file(save_path.trim_start_matches('/'))
        .map_err(|e| anyhow!("{save_path}: {e:?}"))?;
    let mut old = Vec::new();
    file.read_to_end(&mut old)?;
    let container = SaveContainer::parse(old.clone())?;
    let operations = edit(&container)?;
    if operations.is_empty() {
        return Ok(0);
    }
    let new = apply_ops(&container, &operations, mac, timestamp)?;
    if new.len() != old.len() {
        bail!("{save_path}: the rebuilt save changed size; refusing to write it");
    }
    let mut written = 0;
    const STEP: usize = 4096;
    let mut at = 0;
    while at < old.len() {
        let end = (at + STEP).min(old.len());
        if old[at..end] != new[at..end] {
            let mut stop = end;
            while stop < old.len()
                && old[stop..(stop + STEP).min(old.len())]
                    != new[stop..(stop + STEP).min(old.len())]
            {
                stop = (stop + STEP).min(old.len());
            }
            file.seek(SeekFrom::Start(at as u64))?;
            file.write_all(&new[at..stop])
                .map_err(|e| anyhow!("{save_path}: write failed: {e:?}"))?;
            written += stop - at;
            at = stop;
        } else {
            at = end;
        }
    }
    file.flush().map_err(|e| anyhow!("flush: {e:?}"))?;
    drop(file);
    fs.unmount().map_err(|e| anyhow!("unmount: {e:?}"))?;
    Ok(written)
}

/// Reads one system save (read-only, through the overlay when there is one) and parses it.
pub(crate) fn read_save(image: &Image, save_path: &str) -> Result<SaveContainer> {
    let volume = nand::open_partition_rw(image.open_ro()?, image.base, image.keys, "SYSTEM")?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;
    let mut file = fs
        .root_dir()
        .open_file(save_path.trim_start_matches('/'))
        .map_err(|e| anyhow!("{save_path}: {e:?}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    SaveContainer::parse(bytes)
}

pub(crate) fn kvs_path(app: u64) -> String {
    format!("/kvs/{}.val", titles::kvs_name(app))
}

/// Edits for the five saves of an install batch. Returns, per save path, the operations.
pub(crate) fn install_edits(
    work: &[TitleWork],
    now: u32,
) -> impl Fn(&str, &SaveContainer) -> Result<Vec<EditOp>> + '_ {
    move |save: &str, c: &SaveContainer| -> Result<Vec<EditOp>> {
        let mut result = Vec::new();
        match save {
            SAVE_NCM => {
                // Titles on the SD card are listed in the SD card's own database, not here.
                let entries: Vec<(Vec<u8>, Vec<u8>)> = work
                    .iter()
                    .filter(|w| w.storage_id == 4)
                    .map(|w| (w.ncm_key.clone(), w.ncm_value.clone()))
                    .collect();
                if !entries.is_empty() {
                    let old = c.read_file("/meta/imkvdb.arc")?;
                    result.extend(ops::file_ops(
                        "/meta/imkvdb.arc",
                        &old,
                        &ops::ncm_upsert(&old, &entries)?,
                    ));
                }
            }
            SAVE_NS => {
                let old_index = c.read_file("/index")?;
                let mut index = ops::NsIndex::parse(&old_index)?;
                let mut values: BTreeMap<u64, (Option<Vec<u8>>, ops::NsValue)> = BTreeMap::new();
                for w in work {
                    let entry = match values.remove(&w.application_id) {
                        Some(v) => v,
                        None => match c.read_file(&kvs_path(w.application_id)) {
                            Ok(bytes) => (Some(bytes.clone()), ops::NsValue::parse(&bytes)?),
                            Err(_) => (None, ops::NsValue::new(now)),
                        },
                    };
                    let (old, mut value) = entry;
                    let was_empty = value.records.is_empty();
                    value.upsert(StorageRecord {
                        title_id: w.title_id,
                        version: w.version,
                        meta_type: w.meta_type,
                        install_type: 0,
                        storage_id: w.storage_id,
                    });
                    match w.meta_type {
                        0x80 if was_empty => value.set_revision(1),
                        0x81 => {
                            // Every update install counts once; installing the same update again does not.
                            let current = value.revision().max(1);
                            value.set_revision(if w.action == Action::Reinstall {
                                current
                            } else {
                                current.saturating_add(1)
                            });
                        }
                        _ => {}
                    }
                    index.touch(w.application_id)?;
                    values.insert(w.application_id, (old, value));
                }
                for (app, (old, value)) in values {
                    let path = kvs_path(app);
                    let new = value.to_bytes();
                    match old {
                        Some(old) => result.extend(ops::file_ops(&path, &old, &new)),
                        None => result.push(EditOp::Set { path, data: new }),
                    }
                }
                result.extend(ops::file_ops("/index", &old_index, &index.to_bytes()));
            }
            SAVE_VERSIONS => {
                let old_header = c.read_file("/version_list_header")?;
                let old_db = c.read_file("/version_list_db")?;
                let (mut header, mut db) = (old_header.clone(), old_db.clone());
                for w in work {
                    match w.meta_type {
                        0x80 => {
                            let present = (0..u32::from_le_bytes(header[16..20].try_into()?)
                                as usize)
                                .any(|i| {
                                    u64::from_le_bytes(
                                        db[i * 16..i * 16 + 8].try_into().unwrap_or_default(),
                                    ) == w.application_id
                                });
                            if present {
                                header = ops::vlist_stamp(&header, now)?;
                            } else {
                                (header, db) =
                                    ops::vlist_set(&header, &db, w.application_id, 0, now)?;
                            }
                        }
                        0x81 => {
                            (header, db) =
                                ops::vlist_set(&header, &db, w.application_id, w.version, now)?
                        }
                        _ => header = ops::vlist_stamp(&header, now)?,
                    }
                }
                result.extend(ops::file_ops("/version_list_header", &old_header, &header));
                result.extend(ops::file_ops("/version_list_db", &old_db, &db));
            }
            SAVE_REQUIRED => {
                let old_header = c.read_file("/req_version_header")?;
                let old_db = c.read_file("/req_version_db")?;
                let (mut header, mut db) = (old_header.clone(), old_db.clone());
                let count = |h: &[u8]| {
                    u32::from_le_bytes(h[16..20].try_into().unwrap_or_default()) as usize
                };
                for w in work {
                    let present = (0..count(&header)).any(|i| {
                        u64::from_le_bytes(db[i * 16..i * 16 + 8].try_into().unwrap_or_default())
                            == w.application_id
                    });
                    match w.meta_type {
                        0x81 => {
                            (header, db) = ops::req_set(&header, &db, w.application_id, w.version)?
                        }
                        0x80 if !present => {
                            (header, db) = ops::req_set(&header, &db, w.application_id, 0)?
                        }
                        _ => {}
                    }
                }
                result.extend(ops::file_ops("/req_version_header", &old_header, &header));
                result.extend(ops::file_ops("/req_version_db", &old_db, &db));
            }
            SAVE_ES => {
                let old_list = c.read_file("/ticket_list.bin")?;
                let old_bin = c.read_file("/ticket.bin")?;
                let (mut list, mut bin) = (old_list.clone(), old_bin.clone());
                for w in work {
                    if let Some((rights, ticket)) = &w.ticket {
                        (list, bin, _) = ops::es_install(&list, &bin, rights, ticket)?;
                    }
                }
                result.extend(ops::file_ops("/ticket_list.bin", &old_list, &list));
                result.extend(ops::file_ops("/ticket.bin", &old_bin, &bin));
            }
            other => bail!("unexpected save {other}"),
        }
        Ok(result)
    }
}

// ---------------------------------------------------------------------------------------------
// Install

#[derive(Debug, Serialize)]
pub struct InstallReport {
    pub titles_installed: Vec<String>,
    pub nca_copied: usize,
    pub nca_reused: usize,
    pub nca_removed: usize,
    pub bytes_copied: u64,
    pub archive_bits_set: usize,
    pub steps: Vec<String>,
    pub warnings_before: usize,
    pub warnings_after: usize,
}

/// Installs the prepared work into the image. Call `check_image_target` first.
pub fn apply_install(image: &Image, work: &[TitleWork], timestamp: u32) -> Result<InstallReport> {
    image.check_target()?;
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
    let mut log = StepLog::default();
    let mut report = InstallReport {
        titles_installed: Vec::new(),
        nca_copied: 0,
        nca_reused: 0,
        nca_removed: 0,
        bytes_copied: 0,
        archive_bits_set: 0,
        steps: Vec::new(),
        warnings_before: 0,
        warnings_after: 0,
    };
    let result = (|| -> Result<()> {
        // 1. Content files.
        {
            let volume = nand::open_partition_rw(image.open_rw()?, image.base, image.keys, "USER")?;
            let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
                .map_err(|e| anyhow!("USER is not a readable FAT volume: {e:?}"))?;
            let registered = fs
                .root_dir()
                .open_dir("Contents/registered")
                .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;
            let mut touched = BTreeSet::new();
            for w in &work {
                for item in &w.copies {
                    if copy_nca(&registered, item)? {
                        report.nca_copied += 1;
                        report.bytes_copied += item.size;
                    } else {
                        report.nca_reused += 1;
                    }
                    touched.insert(hash_dir(&item.content_id));
                }
            }
            drop(registered);
            fs.unmount().map_err(|e| anyhow!("unmount USER: {e:?}"))?;
            log.done(format!(
                "copied {} content file(s), reused {} ({} bytes)",
                report.nca_copied, report.nca_reused, report.bytes_copied
            ));
            report.archive_bits_set = set_archive_bits(image, &touched)?;
            log.done(format!(
                "set the archive bit on {} content folder(s)",
                report.archive_bits_set
            ));
        }
        // 2. Saves; the content database last, so a title appears only once everything else exists.
        let edits = install_edits(&work, timestamp);
        for (save, label) in [
            (SAVE_ES, "tickets (ES)"),
            (SAVE_REQUIRED, "required versions"),
            (SAVE_VERSIONS, "version list"),
            (SAVE_NS, "application records and index"),
            (SAVE_NCM, "content meta database"),
        ] {
            let bytes = edit_save(image, save, &mac, timestamp, |c| edits(save, c))?;
            log.done(format!("{label}: wrote {bytes} byte(s)"));
        }
        // 3. Cleanup of replaced content.
        let keep: BTreeSet<String> = work
            .iter()
            .flat_map(|w| w.copies.iter().map(|c| hex(&c.content_id)))
            .collect();
        let stale: Vec<[u8; 16]> = work
            .iter()
            .flat_map(|w| w.replaced_content.iter())
            .filter(|c| !keep.contains(*c))
            .filter_map(|c| id16(c).ok())
            .collect();
        if !stale.is_empty() {
            let still_used = image.inventory()?;
            let used: BTreeSet<&str> = still_used
                .apps
                .iter()
                .flat_map(|a| a.records.iter())
                .flat_map(|r| r.contents.iter().map(|c| c.content_id.as_str()))
                .collect();
            let volume = nand::open_partition_rw(image.open_rw()?, image.base, image.keys, "USER")?;
            let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
                .map_err(|e| anyhow!("USER is not a readable FAT volume: {e:?}"))?;
            let registered = fs
                .root_dir()
                .open_dir("Contents/registered")
                .map_err(|e| anyhow!("{e:?}"))?;
            for id in stale.iter().filter(|id| !used.contains(hex(*id).as_str())) {
                if delete_nca(&registered, id)? {
                    report.nca_removed += 1;
                }
            }
            drop(registered);
            fs.unmount().map_err(|e| anyhow!("unmount USER: {e:?}"))?;
            log.done(format!(
                "removed {} replaced content file(s)",
                report.nca_removed
            ));
        }
        // 4. Post-flight.
        let after = image.inventory().context("post-flight consistency check")?;
        report.warnings_after = after.warnings.len();
        for w in &work {
            let found = after.apps.iter().flat_map(|a| a.records.iter()).any(|r| {
                u64::from_str_radix(&r.title_id, 16).ok() == Some(w.title_id)
                    && r.version == w.version
                    && r.in_content_db == Some(true)
            });
            if !found {
                bail!(
                    "post-flight: {:016x} v{} is not listed after the install",
                    w.title_id,
                    w.version
                );
            }
            report
                .titles_installed
                .push(format!("{:016x} v{}", w.title_id, w.version));
        }
        if !after.warnings.is_empty() {
            bail!(
                "post-flight: the emuMMC reports {} warning(s): {}",
                after.warnings.len(),
                after.warnings[0]
            );
        }
        log.done("post-flight consistency check passed");
        Ok(())
    })();
    report.steps = log.completed.clone();
    match result {
        Ok(()) => Ok(report),
        Err(error) => Err(log.fail(error)),
    }
}

/// One removed title: (title id, meta type, ticket rights id to remove).
pub(crate) type RemovedTitle = (u64, u8, Option<[u8; 16]>);

/// Edits for the saves of an uninstall, per save path (the mirror of `install_edits`).
/// `highest_patch` is the newest update version that stays installed (0 when none). The rules come
/// from the uninstall labs (docs/FORMATS.md "Lab round 6") and the Sphaira flow they match:
///  * content database: the removed titles' entries go (NAND `0121`; SD titles are handled by the
///    SD uninstall on top of this);
///  * ns record: the removed storage records go, the header (play statistics) is kept, the time at
///    0x68 becomes the removal time and the counter byte at 0x72 resets to 1; a whole application's
///    record file is deleted and its index entry removed with the header counter + 3 (lab 3, a
///    whole application on the SD card; a whole NAND application is still UNVERIFIED: lab 4);
///  * `/index`: a partial removal moves the entry behind the launched application, event 1 -> 3,
///    counter + 5 (`NsIndex::note_removal`);
///  * required versions: a partial removal sets the application's entry to the highest installed
///    patch version, 0 when none is left (it can go down); deleting a whole application leaves the
///    list alone (lab 3: the entry stays);
///  * version list `0180`: never touched by removals;
///  * ES: tickets are kept unless the plan names rights ids to remove (UNVERIFIED: never observed).
pub(crate) fn uninstall_edits(
    removed: &[RemovedTitle],
    app_id: u64,
    whole: bool,
    highest_patch: u32,
    now: u32,
) -> impl Fn(&str, &SaveContainer) -> Result<Vec<EditOp>> + '_ {
    move |save: &str, c: &SaveContainer| -> Result<Vec<EditOp>> {
        let mut result = Vec::new();
        let kvs = kvs_path(app_id);
        match save {
            SAVE_NCM => {
                let old = c.read_file("/meta/imkvdb.arc")?;
                let mut new = old.clone();
                for (id, _, _) in removed {
                    new = ops::ncm_remove(&new, *id)?;
                }
                result.extend(ops::file_ops("/meta/imkvdb.arc", &old, &new));
            }
            SAVE_NS => {
                let old_index = c.read_file("/index")?;
                let mut index = ops::NsIndex::parse(&old_index)?;
                if whole {
                    result.push(EditOp::Delete(kvs.clone()));
                    index.note_deletion(app_id);
                } else {
                    let old = c.read_file(&kvs)?;
                    let mut value = ops::NsValue::parse(&old)?;
                    for (id, _, _) in removed {
                        value.remove(*id);
                    }
                    value.note_removal(now);
                    result.extend(ops::file_ops(&kvs, &old, &value.to_bytes()));
                    index.note_removal(app_id);
                }
                result.extend(ops::file_ops("/index", &old_index, &index.to_bytes()));
            }
            SAVE_VERSIONS => {
                // Removals never touch the version list.
            }
            SAVE_REQUIRED if whole => {
                // Deleting a whole application leaves the list alone (lab 3: its entry stays).
            }
            SAVE_REQUIRED => {
                // A partial removal sets the application's entry to the highest update that is
                // still installed (0 when none is left); it can go down.
                let (oh, od) = (
                    c.read_file("/req_version_header")?,
                    c.read_file("/req_version_db")?,
                );
                let listed = (0..u32::from_le_bytes(oh[16..20].try_into()?) as usize).any(|i| {
                    u64::from_le_bytes(od[i * 16..i * 16 + 8].try_into().unwrap_or_default())
                        == app_id
                });
                if listed {
                    let (h, d) = ops::req_set(&oh, &od, app_id, highest_patch)?;
                    result.extend(ops::file_ops("/req_version_header", &oh, &h));
                    result.extend(ops::file_ops("/req_version_db", &od, &d));
                }
            }
            SAVE_ES => {
                let (ol, ob) = (
                    c.read_file("/ticket_list.bin")?,
                    c.read_file("/ticket.bin")?,
                );
                let (mut l, mut b) = (ol.clone(), ob.clone());
                for (_, _, rights) in removed {
                    if let Some(rights) = rights {
                        (l, b) = ops::es_remove(&l, &b, rights)?;
                    }
                }
                result.extend(ops::file_ops("/ticket_list.bin", &ol, &l));
                result.extend(ops::file_ops("/ticket.bin", &ob, &b));
            }
            other => bail!("unexpected save {other}"),
        }
        Ok(result)
    }
}

/// One proven removal step: the titles removed together, whether it deletes the whole application
/// and the highest update version that stays installed afterwards.
#[derive(Debug, Clone)]
pub(crate) struct RemovalStep {
    pub removed: Vec<RemovedTitle>,
    pub whole: bool,
    pub highest_patch: u32,
}

/// Splits a removal into the steps the uninstall labs proved. A removal of one title (a DLC, an
/// update or a base-only application) is a single step. Removing an application together with its
/// update and add-ons (the cascade, never observed as one operation) becomes the sequence a user
/// does by hand and the labs captured: every add-on on its own, then every update, then the base
/// as the whole-application removal. Each step uses the proven rules, so the required version is
/// lowered stepwise, tickets stay, the version list is untouched and the index entry moves or
/// goes exactly as in the captures.
pub(crate) fn removal_steps(
    removed: &[RemovedTitle],
    whole: bool,
    patch_versions: &BTreeMap<u64, u32>,
) -> Vec<RemovalStep> {
    let highest_after = |gone: &[RemovedTitle]| -> u32 {
        patch_versions
            .iter()
            .filter(|(id, _)| !gone.iter().any(|g| g.0 == **id))
            .map(|(_, v)| *v)
            .max()
            .unwrap_or(0)
    };
    if !whole || removed.len() <= 1 {
        return vec![RemovalStep {
            removed: removed.to_vec(),
            whole,
            highest_patch: if whole { 0 } else { highest_after(removed) },
        }];
    }
    let mut ordered = removed.to_vec();
    ordered.sort_by_key(|r| {
        (
            match r.1 {
                0x82 => 0,
                0x81 => 1,
                _ => 2,
            },
            r.0,
        )
    });
    let last = ordered.len() - 1;
    let mut gone: Vec<RemovedTitle> = Vec::new();
    ordered
        .iter()
        .enumerate()
        .map(|(i, r)| {
            gone.push(*r);
            RemovalStep {
                removed: vec![*r],
                whole: i == last,
                highest_patch: if i == last { 0 } else { highest_after(&gone) },
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Uninstall

#[derive(Debug, Serialize)]
pub struct UninstallReport {
    pub removed_titles: Vec<String>,
    pub nca_removed: usize,
    pub tickets_removed: usize,
    pub steps: Vec<String>,
    pub unverified_steps: Vec<String>,
}

/// Removes the titles of an `UninstallPlan` from the image. Steps the plan marks unverified run
/// only when `unverified_ok` is set (they are listed in the report).
pub fn apply_uninstall(
    image: &Image,
    plan: &UninstallPlan,
    inventory: &Inventory,
    unverified_ok: bool,
    timestamp: u32,
) -> Result<UninstallReport> {
    image.check_target()?;
    if !plan.executable() {
        bail!("the uninstall plan has refusals or removes nothing");
    }
    if plan.archived {
        return apply_archived_cleanup(image, &[plan], timestamp);
    }
    let unverified: Vec<String> = plan
        .steps
        .iter()
        .filter(|s| !s.lab_verified)
        .map(|s| s.description.clone())
        .collect();
    if !unverified.is_empty() && !unverified_ok {
        bail!(
            "{} step(s) have not been confirmed by an uninstall lab on a real console; pass --unverified-ok to run them on an image copy:\n  {}",
            unverified.len(),
            unverified.join("\n  ")
        );
    }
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
    let mut log = StepLog::default();
    let app_id = plan
        .application_id
        .as_deref()
        .and_then(|a| u64::from_str_radix(a, 16).ok())
        .ok_or_else(|| anyhow!("the plan names no application"))?;
    let removed: Vec<RemovedTitle> = plan
        .removes
        .iter()
        .map(|r| {
            Ok((
                u64::from_str_radix(&r.title_id, 16)?,
                match r.kind {
                    "application" => 0x80,
                    "patch" => 0x81,
                    _ => 0x82,
                },
                r.ticket_rights_id.as_deref().map(id16).transpose()?,
            ))
        })
        .collect::<Result<_>>()?;
    let result = (|| -> Result<(usize, usize)> {
        let whole = plan.removes_application;
        // The update versions of the application, to lower the required version step by step.
        let patch_versions: BTreeMap<u64, u32> = before
            .apps
            .iter()
            .filter(|a| u64::from_str_radix(&a.application_id, 16).ok() == Some(app_id))
            .flat_map(|a| a.records.iter())
            .filter(|r| r.kind == "patch")
            .filter_map(|r| Some((u64::from_str_radix(&r.title_id, 16).ok()?, r.version)))
            .collect();
        // Saves first (the title disappears), then the content files. A cascade is applied as the
        // sequence of steps the uninstall labs proved, one commit per step and save.
        let steps = removal_steps(&removed, whole, &patch_versions);
        for (n, step) in steps.iter().enumerate() {
            let edits = uninstall_edits(
                &step.removed,
                app_id,
                step.whole,
                step.highest_patch,
                timestamp,
            );
            for (save, label) in [
                (SAVE_NCM, "content meta database"),
                (SAVE_NS, "application records and index"),
                (SAVE_VERSIONS, "version list"),
                (SAVE_REQUIRED, "required versions"),
                (SAVE_ES, "tickets (ES)"),
            ] {
                let bytes = edit_save(image, save, &mac, timestamp, |c| edits(save, c))?;
                if steps.len() > 1 {
                    log.done(format!(
                        "step {}/{} ({:016x}): {label}: wrote {bytes} byte(s)",
                        n + 1,
                        steps.len(),
                        step.removed[0].0
                    ));
                } else {
                    log.done(format!("{label}: wrote {bytes} byte(s)"));
                }
            }
        }
        let mut removed_files = 0;
        let volume = nand::open_partition_rw(image.open_rw()?, image.base, image.keys, "USER")?;
        let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
            .map_err(|e| anyhow!("USER is not a readable FAT volume: {e:?}"))?;
        let registered = fs
            .root_dir()
            .open_dir("Contents/registered")
            .map_err(|e| anyhow!("{e:?}"))?;
        for r in &plan.removes {
            for id in &r.content_to_delete {
                if delete_nca(&registered, &id16(id)?)? {
                    removed_files += 1;
                }
            }
        }
        drop(registered);
        fs.unmount().map_err(|e| anyhow!("unmount USER: {e:?}"))?;
        log.done(format!("deleted {removed_files} content file(s)"));
        let after = image.inventory().context("post-flight consistency check")?;
        if !after.warnings.is_empty() {
            bail!(
                "post-flight: the emuMMC reports {} warning(s): {}",
                after.warnings.len(),
                after.warnings[0]
            );
        }
        let still = after.apps.iter().flat_map(|a| a.records.iter()).any(|r| {
            removed
                .iter()
                .any(|(id, _, _)| u64::from_str_radix(&r.title_id, 16).ok() == Some(*id))
        });
        if still {
            bail!("post-flight: a removed title is still listed");
        }
        log.done("post-flight consistency check passed");
        let tickets = plan
            .removes
            .iter()
            .filter(|r| r.ticket_rights_id.is_some())
            .count();
        Ok((removed_files, tickets))
    })();
    let _ = inventory;
    match result {
        Ok((files, tickets)) => Ok(UninstallReport {
            removed_titles: plan
                .removes
                .iter()
                .map(|r| format!("{} v{}", r.title_id, r.version))
                .collect(),
            nca_removed: files,
            tickets_removed: tickets,
            steps: log.completed,
            unverified_steps: unverified,
        }),
        Err(error) => Err(log.fail(error)),
    }
}

/// The ns save edits that take the leftover entries of archived applications away: for each
/// application its record file is deleted and its index entry removed (header counter +3 each), the
/// whole-application step the uninstall labs captured. `read_kvs` reads a record file of the save;
/// `apps` pairs each application with the titles its plan removes. Refuses (before anything is
/// written) when a record file is missing or no longer lists exactly those titles.
pub(crate) fn archived_cleanup_ns_ops(
    index_bytes: &[u8],
    read_kvs: &mut dyn FnMut(&str) -> Result<Vec<u8>>,
    apps: &[(u64, BTreeSet<String>)],
) -> Result<Vec<EditOp>> {
    let mut index = ops::NsIndex::parse(index_bytes)?;
    let mut result = Vec::new();
    for (app, titles) in apps {
        let kvs = kvs_path(*app);
        let value = ops::NsValue::parse(
            &read_kvs(&kvs)
                .with_context(|| format!("the record of {app:016x} is not on the card"))?,
        )?;
        let listed: BTreeSet<String> = value
            .records
            .iter()
            .map(|r| format!("{:016x}", r.title_id))
            .collect();
        if listed != *titles {
            bail!(
                "the console's record of {app:016x} changed since the plan was made (it lists {} title(s), the plan expected {}); plan again",
                listed.len(),
                titles.len()
            );
        }
        result.push(EditOp::Delete(kvs));
        index.note_deletion(*app);
    }
    result.extend(ops::file_ops("/index", index_bytes, &index.to_bytes()));
    Ok(result)
}

/// Removes the leftover entries of archived games (the console keeps an entry but no content): the
/// ns record file and the index entry of each, in one edit of the ns save. Nothing else is written:
/// there is no content to delete and no content database entry, and the tickets, the version list,
/// the required versions and every save stay as they are. Pre-flight and post-flight consistency
/// checks as for any removal. The plans must be `archived` (planned against the memory card's
/// database too, which this image-only look cannot see); a record of the console's own storage that
/// has content stops the run.
pub fn apply_archived_cleanup(
    image: &Image,
    plans: &[&UninstallPlan],
    timestamp: u32,
) -> Result<UninstallReport> {
    image.check_target()?;
    if plans.is_empty() || plans.iter().any(|p| !p.archived || !p.executable()) {
        bail!("only archived games with an executable plan can be cleaned up this way");
    }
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
    let mut apps: Vec<(u64, BTreeSet<String>)> = Vec::new();
    for plan in plans {
        let app_id = plan
            .application_id
            .as_deref()
            .and_then(|a| u64::from_str_radix(a, 16).ok())
            .ok_or_else(|| anyhow!("the plan names no application"))?;
        // Content on the console's own storage can be looked at here: a game with any is not archived.
        if before
            .apps
            .iter()
            .filter(|a| u64::from_str_radix(&a.application_id, 16).ok() == Some(app_id))
            .flat_map(|a| a.records.iter())
            .any(|r| r.storage == "built-in user" && !r.is_hollow())
        {
            bail!("{app_id:016x} has content on the console's storage, so it is not archived");
        }
        if !apps.iter().any(|(a, _)| *a == app_id) {
            apps.push((
                app_id,
                plan.removes.iter().map(|r| r.title_id.clone()).collect(),
            ));
        }
    }
    let mut log = StepLog::default();
    let result = (|| -> Result<()> {
        let bytes = edit_save(image, SAVE_NS, &mac, timestamp, |c| {
            archived_cleanup_ns_ops(
                &c.read_file("/index")?,
                &mut |path| c.read_file(path),
                &apps,
            )
        })?;
        log.done(format!(
            "application records and index: removed {} leftover entr(ies), wrote {bytes} byte(s)",
            apps.len()
        ));
        let after = image.inventory().context("post-flight consistency check")?;
        if !after.warnings.is_empty() {
            bail!(
                "post-flight: the emuMMC reports {} warning(s): {}",
                after.warnings.len(),
                after.warnings[0]
            );
        }
        if after.apps.iter().any(|a| {
            apps.iter()
                .any(|(id, _)| u64::from_str_radix(&a.application_id, 16).ok() == Some(*id))
        }) {
            bail!("post-flight: a removed entry is still listed");
        }
        log.done("post-flight consistency check passed");
        Ok(())
    })();
    match result {
        Ok(()) => Ok(UninstallReport {
            removed_titles: plans
                .iter()
                .flat_map(|p| p.removes.iter())
                .map(|r| format!("{} v{}", r.title_id, r.version))
                .collect(),
            nca_removed: 0,
            tickets_removed: 0,
            steps: log.completed,
            unverified_steps: Vec::new(),
        }),
        Err(error) => Err(log.fail(error)),
    }
}

// ---------------------------------------------------------------------------------------------
// High level: plan packages against an image

/// Plans every package against the image's current state.
pub struct PackagePlan {
    pub package: PathBuf,
    pub report: PackageReport,
    pub plan: InstallPlan,
}

pub fn plan_packages(
    image: &Image,
    packages: &[PathBuf],
    reinstall: bool,
    allow_downgrade: bool,
    inventory: &Inventory,
) -> Result<Vec<PackagePlan>> {
    let free = image.user_free_bytes()?;
    let ctx = InstallContext {
        installed: inventory,
        target: Target::NandUser,
        firmware: image.firmware(),
        free_bytes: Some(free),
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
            let plan = installplan::plan(&report, &ctx);
            Ok(PackagePlan {
                package: path.clone(),
                report,
                plan,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn fat() -> fatfs::FileSystem<Cursor<Vec<u8>>> {
        let mut disk = Cursor::new(vec![0u8; 16 * 1024 * 1024]);
        fatfs::format_volume(&mut disk, fatfs::FormatVolumeOptions::new()).unwrap();
        let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new()).unwrap();
        {
            let contents = fs.root_dir().create_dir("Contents").unwrap();
            contents.create_dir("registered").unwrap();
        }
        fs
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-installer-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A synthetic "NCA": its content id is the first 16 bytes of the SHA-256 of its bytes.
    fn nca(dir: &Path, body: &[u8]) -> CopyItem {
        let digest = Sha256::digest(body);
        let id: [u8; 16] = digest[..16].try_into().unwrap();
        let package = dir.join("package.bin");
        let mut data = vec![0xEEu8; 100];
        data.extend_from_slice(body);
        std::fs::write(&package, data).unwrap();
        CopyItem::plain(id, package, 100, body.len() as u64)
    }

    #[test]
    fn a_content_file_is_copied_hashed_reused_and_deleted() {
        let dir = temp("copy");
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let item = nca(&dir, &body);
        let fs = fat();
        let registered = fs.root_dir().open_dir("Contents/registered").unwrap();
        assert!(copy_nca(&registered, &item).unwrap(), "first copy writes");
        let path = format!(
            "{}/{}.nca/00",
            hash_dir(&item.content_id),
            hex(&item.content_id)
        );
        let mut stored = Vec::new();
        registered
            .open_file(&path)
            .unwrap()
            .read_to_end(&mut stored)
            .unwrap();
        assert_eq!(stored, body);
        assert!(
            !copy_nca(&registered, &item).unwrap(),
            "an identical copy is reused"
        );
        assert!(delete_nca(&registered, &item.content_id).unwrap());
        assert!(
            !delete_nca(&registered, &item.content_id).unwrap(),
            "already gone"
        );
        assert!(registered.open_file(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_content_file_that_does_not_hash_to_its_id_is_refused_and_leaves_nothing() {
        let dir = temp("mismatch");
        let mut item = nca(&dir, &[7u8; 5000]);
        item.content_id[0] ^= 0xff;
        let fs = fat();
        let registered = fs.root_dir().open_dir("Contents/registered").unwrap();
        let error = copy_nca(&registered, &item).unwrap_err().to_string();
        assert!(error.contains("does not hash to its id"), "{error}");
        let folder = registered.open_dir(&hash_dir(&item.content_id)).unwrap();
        let name = format!("{}.nca", hex(&item.content_id));
        assert!(
            folder.open_dir(&name).is_err(),
            "the corrupt copy was removed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_partial_copy_of_the_wrong_size_is_rewritten() {
        let dir = temp("partial");
        let item = nca(&dir, &[9u8; 40_000]);
        let fs = fat();
        let registered = fs.root_dir().open_dir("Contents/registered").unwrap();
        let folder = registered.create_dir(&hash_dir(&item.content_id)).unwrap();
        let stale = folder
            .create_dir(&format!("{}.nca", hex(&item.content_id)))
            .unwrap();
        stale
            .create_file("00")
            .unwrap()
            .write_all(&[1, 2, 3])
            .unwrap();
        assert!(copy_nca(&registered, &item).unwrap());
        let path = format!(
            "{}/{}.nca/00",
            hash_dir(&item.content_id),
            hex(&item.content_id)
        );
        let mut stored = Vec::new();
        registered
            .open_file(&path)
            .unwrap()
            .read_to_end(&mut stored)
            .unwrap();
        assert_eq!(stored.len(), 40_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_writable_regular_image_files_are_accepted() {
        let dir = temp("target");
        let image = dir.join("work.img");
        std::fs::write(&image, b"x").unwrap();
        assert!(check_image_target(&image).is_ok());
        for refused in ["card:SWITCHTEST", "/dev/sde"] {
            assert!(check_image_target(Path::new(refused)).is_err(), "{refused}");
        }
        assert!(check_image_target(&dir).is_err(), "a directory");
        assert!(check_image_target(&dir.join("missing.img")).is_err());
        let link = dir.join("link.img");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&image, &link).unwrap();
            assert!(check_image_target(&link).is_err(), "a symbolic link");
        }
        let backup = dir.join("emummc-sdd2-RIGHT-BEFORE-daybreak.img");
        std::fs::write(&backup, b"x").unwrap();
        assert!(
            check_image_target(&backup).is_err(),
            "a protected backup name"
        );
        let readonly = dir.join("ro.img");
        std::fs::write(&readonly, b"x").unwrap();
        let mut perms = std::fs::metadata(&readonly).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&readonly, perms).unwrap();
        assert!(check_image_target(&readonly).is_err(), "a read-only file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ns_index(entries: &[(u64, u64, u64)], counter: u64) -> Vec<u8> {
        let mut raw = vec![0u8; ops::NS_INDEX_SIZE];
        raw[..8].copy_from_slice(&counter.to_le_bytes());
        raw[8..16].copy_from_slice(&(entries.len() as u64).to_le_bytes());
        let mut index = ops::NsIndex::parse(&raw).unwrap();
        index.entries = entries.to_vec();
        index.to_bytes()
    }

    fn ns_record(titles: &[(u64, u32, u8)]) -> Vec<u8> {
        let mut value = ops::NsValue::new(1);
        for (id, version, meta_type) in titles {
            value.upsert(StorageRecord {
                title_id: *id,
                version: *version,
                meta_type: *meta_type,
                install_type: 0,
                storage_id: 5,
            });
        }
        value.to_bytes()
    }

    #[test]
    fn cleaning_up_archived_entries_deletes_each_record_file_and_index_entry() {
        let (a, b, keep) = (
            0x0100_0000_0000_1000u64,
            0x0100_0000_0000_2000u64,
            0x0100_0000_0000_3000u64,
        );
        let index = ns_index(&[(a, 3, 9), (keep, 1, 8), (b, 1, 7)], 100);
        let files = BTreeMap::from([
            (
                kvs_path(a),
                ns_record(&[(a, 0, 0x80), (a + 0x800, 65536, 0x81)]),
            ),
            (kvs_path(b), ns_record(&[(b, 0, 0x80)])),
        ]);
        let titles = |ids: &[u64]| {
            ids.iter()
                .map(|i| format!("{i:016x}"))
                .collect::<BTreeSet<_>>()
        };
        let apps = vec![(a, titles(&[a, a + 0x800])), (b, titles(&[b]))];
        let mut read = |path: &str| -> Result<Vec<u8>> {
            files.get(path).cloned().ok_or_else(|| anyhow!("no {path}"))
        };
        let edits = archived_cleanup_ns_ops(&index, &mut read, &apps).unwrap();
        // Both record files go, and nothing but the index changes besides.
        let deleted: Vec<&str> = edits
            .iter()
            .filter_map(|e| match e {
                EditOp::Delete(p) => Some(p.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deleted, vec![kvs_path(a), kvs_path(b)]);
        assert!(edits.iter().all(|e| match e {
            EditOp::Delete(_) => true,
            EditOp::Patch { path, .. } | EditOp::Set { path, .. } => path == "/index",
            _ => false,
        }));
        // The index lost both entries, the other game keeps its entry, the counter rose by 3 each.
        let mut after = index.clone();
        for edit in &edits {
            match edit {
                EditOp::Set { data, .. } => after = data.clone(),
                EditOp::Patch { offset, bytes, .. } => {
                    after[*offset as usize..*offset as usize + bytes.len()].copy_from_slice(bytes)
                }
                _ => {}
            }
        }
        let parsed = ops::NsIndex::parse(&after).unwrap();
        assert_eq!(parsed.entries, vec![(keep, 1, 8)]);
        assert_eq!(parsed.counter, 106);
    }

    #[test]
    fn a_changed_or_missing_record_stops_the_cleanup_before_anything_is_written() {
        let a = 0x0100_0000_0000_1000u64;
        let index = ns_index(&[(a, 3, 9)], 100);
        let titles = BTreeSet::from([format!("{a:016x}"), format!("{:016x}", a + 0x800)]);
        // The record now lists only the base: the plan was made for a different state.
        let mut changed = |_: &str| -> Result<Vec<u8>> { Ok(ns_record(&[(a, 0, 0x80)])) };
        let error =
            archived_cleanup_ns_ops(&index, &mut changed, &[(a, titles.clone())]).unwrap_err();
        assert!(format!("{error:#}").contains("changed since the plan"));
        let mut missing = |_: &str| -> Result<Vec<u8>> { Err(anyhow!("gone")) };
        let error = archived_cleanup_ns_ops(&index, &mut missing, &[(a, titles)]).unwrap_err();
        assert!(format!("{error:#}").contains("not on the card"));
    }

    #[test]
    fn ids_and_hash_folders_follow_the_console_layout() {
        assert_eq!(id16("00112233445566778899aabbccddeeff").unwrap()[15], 0xff);
        assert!(id16("short").is_err());
        assert!(id16("zz112233445566778899aabbccddeeff").is_err());
        // %08X of the first byte of sha256(content id), as seen on a real USER partition.
        assert_eq!(hash_dir(&[0u8; 16]).len(), 8);
    }

    #[test]
    fn extended_headers_are_sanitized_like_the_consoles_database() {
        // Application: patch id, required system version, required application version.
        let mut app = [0u8; 16];
        app[..8].copy_from_slice(&[1; 8]);
        app[8..12].copy_from_slice(&0x14020000u32.to_le_bytes());
        app[12..16].copy_from_slice(&7u32.to_le_bytes());
        let mut kept = app;
        sanitize_extended_header(0x80, &mut app, false);
        assert_eq!(&app[8..12], &[0; 4]);
        assert_eq!(
            &app[12..16],
            &7u32.to_le_bytes(),
            "the required application version stays"
        );
        assert_eq!(&app[..8], &[1; 8]);
        sanitize_extended_header(0x80, &mut kept, true);
        assert_eq!(&kept[8..12], &0x14020000u32.to_le_bytes());
        // Patch: application id, required system version, extended data size, reserved.
        let mut patch = [0u8; 24];
        patch[8..12].copy_from_slice(&0x14100000u32.to_le_bytes());
        patch[12..16].copy_from_slice(&180u32.to_le_bytes());
        let mut keep = patch;
        sanitize_extended_header(0x81, &mut patch, false);
        assert_eq!(
            &patch[8..12],
            &[0; 4],
            "the required system version is zeroed"
        );
        assert_eq!(
            &patch[12..16],
            &180u32.to_le_bytes(),
            "the extended-data size stays: the data is stored after the content infos"
        );
        sanitize_extended_header(0x81, &mut keep, true);
        assert_eq!(&keep[8..12], &0x14100000u32.to_le_bytes());
        assert_eq!(&keep[12..16], &180u32.to_le_bytes());
        // Add-on content has no system version and is untouched.
        let mut dlc = [5u8; 16];
        sanitize_extended_header(0x82, &mut dlc, false);
        assert_eq!(dlc, [5u8; 16]);
    }

    #[test]
    fn a_cascade_is_split_into_the_proven_steps_in_the_order_the_labs_used() {
        let base = (0x01005d100807a000u64, 0x80u8, None);
        let patch = (0x01005d100807a800u64, 0x81u8, None);
        let dlc1 = (0x01005d100807b001u64, 0x82u8, None);
        let dlc2 = (0x01005d100807b002u64, 0x82u8, None);
        let versions: BTreeMap<u64, u32> = [(patch.0, 65536)].into();
        // Listed base first on purpose: the order comes from the kinds, not from the list.
        let steps = removal_steps(&[base, patch, dlc2, dlc1], true, &versions);
        let order: Vec<u64> = steps.iter().map(|s| s.removed[0].0).collect();
        assert_eq!(order, vec![dlc1.0, dlc2.0, patch.0, base.0]);
        assert!(steps.iter().all(|s| s.removed.len() == 1));
        let whole: Vec<bool> = steps.iter().map(|s| s.whole).collect();
        assert_eq!(whole, vec![false, false, false, true]);
        // The required version stays at the update's version until the update itself goes.
        let highest: Vec<u32> = steps.iter().map(|s| s.highest_patch).collect();
        assert_eq!(highest, vec![65536, 65536, 0, 0]);
        // A single title (a DLC, an update, a base-only application) is a single step.
        let one = removal_steps(&[dlc1], false, &versions);
        assert_eq!(
            (one.len(), one[0].whole, one[0].highest_patch),
            (1, false, 65536)
        );
        let lone = removal_steps(&[base], true, &BTreeMap::new());
        assert_eq!((lone.len(), lone[0].whole), (1, true));
        // Removing the update alone lowers the required version to 0.
        let update = removal_steps(&[patch], false, &versions);
        assert_eq!(update[0].highest_patch, 0);
    }

    // ---------------------------------------------------------------------------------------
    // Replay of the console's uninstall labs (needs the private lab captures under scratch/sd-lab).

    mod lab {
        use super::super::*;
        use crate::core::savefs::apply_ops;
        use crate::core::sdinstall::SdTarget;
        use crate::core::uninstallplan;
        use std::collections::BTreeSet;

        fn lab_dir() -> Option<PathBuf> {
            let dir = PathBuf::from(
                std::env::var("SWITCH_SD_MGR_SDLAB").unwrap_or_else(|_| "../scratch/sd-lab".into()),
            );
            (dir.join("u0-before/saves").is_dir()
                && dir.join("u1-dlc-removed/saves").is_dir()
                && dir.join("u2-update-removed/saves").is_dir()
                && dir.join("u3-bigpharma-removed/saves").is_dir())
            .then_some(dir)
        }

        fn keys() -> Keys {
            Keys::load(Path::new(&format!(
                "{}/switch-sd-backups/keys/prod.keys",
                std::env::var("HOME").unwrap()
            )))
            .unwrap()
        }

        fn save(dir: &Path, name: &str) -> SaveContainer {
            SaveContainer::parse(std::fs::read(dir.join(format!("saves/save_{name}"))).unwrap())
                .unwrap()
        }

        fn raw(dir: &Path, sd_db: Option<Vec<u8>>) -> crate::core::titles::RawTitleData {
            let ns = save(dir, "8000000000000040");
            let mut ns_records = Vec::new();
            for (path, _) in ns.list_files().unwrap() {
                if let Some(name) = path
                    .strip_prefix("/kvs/")
                    .and_then(|n| n.strip_suffix(".val"))
                {
                    ns_records.push((name.to_string(), ns.read_file(&path).unwrap()));
                }
            }
            let (v, r, es) = (
                save(dir, "8000000000000180"),
                save(dir, "8000000000000045"),
                save(dir, "80000000000000e1"),
            );
            crate::core::titles::RawTitleData {
                ncm_sd_db: sd_db,
                ncm_user_db: save(dir, "8000000000000121")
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

        fn removed_of(plan: &UninstallPlan) -> Vec<RemovedTitle> {
            plan.removes
                .iter()
                .map(|r| {
                    (
                        u64::from_str_radix(&r.title_id, 16).unwrap(),
                        match r.kind {
                            "application" => 0x80,
                            "patch" => 0x81,
                            _ => 0x82,
                        },
                        r.ticket_rights_id.as_deref().map(|t| id16(t).unwrap()),
                    )
                })
                .collect()
        }

        type State = BTreeMap<&'static str, SaveContainer>;

        const SAVES: [(&str, &str); 5] = [
            (SAVE_NCM, "8000000000000121"),
            (SAVE_NS, "8000000000000040"),
            (SAVE_VERSIONS, "8000000000000180"),
            (SAVE_REQUIRED, "8000000000000045"),
            (SAVE_ES, "80000000000000e1"),
        ];

        fn load_state(dir: &Path) -> State {
            SAVES
                .iter()
                .map(|(_, name)| (*name, save(dir, name)))
                .collect()
        }

        /// Applies the removal steps of `plan` (a cascade becomes its sequence of proven steps) to the
        /// saves in `state`, one commit per step and save, and returns the new state.
        fn apply_plan(
            mut state: State,
            plan: &UninstallPlan,
            inv: &Inventory,
            now: u32,
            keys: &Keys,
        ) -> State {
            let app = u64::from_str_radix(plan.application_id.as_deref().unwrap(), 16).unwrap();
            let removed = removed_of(plan);
            let patch_versions: BTreeMap<u64, u32> = inv
                .apps
                .iter()
                .filter(|a| u64::from_str_radix(&a.application_id, 16).unwrap() == app)
                .flat_map(|a| a.records.iter())
                .filter(|r| r.kind == "patch")
                .map(|r| (u64::from_str_radix(&r.title_id, 16).unwrap(), r.version))
                .collect();
            let mac: [u8; 16] = keys.get("save_mac_key", 16).unwrap().try_into().unwrap();
            for step in removal_steps(&removed, plan.removes_application, &patch_versions) {
                let edits =
                    uninstall_edits(&step.removed, app, step.whole, step.highest_patch, now);
                for (path, name) in SAVES {
                    let c = state.remove(name).unwrap();
                    let operations = edits(path, &c).unwrap();
                    let new = if operations.is_empty() {
                        c
                    } else {
                        SaveContainer::parse(apply_ops(&c, &operations, &mac, now).unwrap())
                            .unwrap()
                    };
                    state.insert(name, new);
                }
            }
            state
        }

        /// Applies the uninstall of `plan` to the `before` saves.
        fn replay(
            before: &Path,
            plan: &UninstallPlan,
            inv: &Inventory,
            now: u32,
            keys: &Keys,
        ) -> State {
            apply_plan(load_state(before), plan, inv, now, keys)
        }

        /// A scratch SD root rebuilt from a capture: the encrypted saves, the card token and one
        /// placeholder file per SD content file of the tree listing.
        fn build_sd_root(root: &Path, capture: &Path, name: &str) -> PathBuf {
            let dir = root.join(name);
            let nintendo = dir.join("emuMMC/RAW1/Nintendo");
            std::fs::create_dir_all(nintendo.join("Contents/registered")).unwrap();
            std::fs::create_dir_all(nintendo.join("save")).unwrap();
            std::fs::copy(
                capture.join("sd/private"),
                nintendo.join("Contents/private"),
            )
            .unwrap();
            for f in std::fs::read_dir(capture.join("sd/save")).unwrap() {
                let f = f.unwrap();
                std::fs::copy(f.path(), nintendo.join("save").join(f.file_name())).unwrap();
            }
            std::fs::write(
                dir.join("emuMMC/emummc.ini"),
                "[emummc]\nenabled=1\nsector=0x3a30000\npath=emuMMC/RAW1\nid=0x00000000\nnintendo_path=emuMMC/RAW1/Nintendo\n",
            )
            .unwrap();
            for line in std::fs::read_to_string(capture.join("sd/tree.txt"))
                .unwrap()
                .lines()
            {
                if let Some((_, rel)) = line.split_once('\t')
                    && rel.contains("Contents/registered/")
                {
                    let path = nintendo.join(rel.trim_start_matches("./"));
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(path, b"placeholder").unwrap();
                }
            }
            dir
        }

        fn files_of(c: &SaveContainer) -> BTreeMap<String, Vec<u8>> {
            c.list_files()
                .unwrap()
                .into_iter()
                .map(|(p, _)| {
                    let data = c.read_file(&p).unwrap();
                    (p, data)
                })
                .collect()
        }

        /// File-by-file comparison; the version lists keep stale bytes after their records, so only
        /// the records are compared there. Returns the paths that differ.
        fn differing(ours: &SaveContainer, real: &SaveContainer) -> Vec<String> {
            let (a, b) = (files_of(ours), files_of(real));
            let mut out: Vec<String> = a
                .keys()
                .chain(b.keys())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter(|p| {
                    let (x, y) = (a.get(*p), b.get(*p));
                    match (x, y) {
                        (Some(x), Some(y)) if p.ends_with("_db") => {
                            let header = format!("{}_header", p.trim_end_matches("_db"));
                            let count = b
                                .get(&header)
                                .map(|h| u32::from_le_bytes(h[16..20].try_into().unwrap()) as usize)
                                .unwrap_or(0);
                            x.get(..count * 16) != y.get(..count * 16)
                        }
                        _ => x != y,
                    }
                })
                .cloned()
                .collect();
            out.sort();
            out
        }

        fn registered(dir: &Path) -> BTreeSet<String> {
            std::fs::read_to_string(dir.join("user-registered.txt"))
                .unwrap()
                .split_whitespace()
                .map(str::to_string)
                .collect()
        }

        fn names_of(plan: &UninstallPlan) -> BTreeSet<String> {
            plan.removes
                .iter()
                .flat_map(|r| &r.content_to_delete)
                .map(|id| format!("{}/{}.nca", hash_dir(&id16(id).unwrap()), id))
                .collect()
        }

        fn index_of(c: &SaveContainer) -> ops::NsIndex {
            ops::NsIndex::parse(&c.read_file("/index").unwrap()).unwrap()
        }

        #[test]
        #[ignore]
        fn lab_replay_of_the_console_uninstall_of_a_dlc_and_an_update() {
            let Some(lab) = lab_dir() else {
                eprintln!("no lab data: skipping");
                return;
            };
            let keys = keys();
            let app = 0x01005d100807a000u64;
            for (step, from, to, title, now, expect_flags, expect_header) in [
                (
                    1,
                    "u0-before",
                    "u1-dlc-removed",
                    0x01005d100807b001u64,
                    1795753442u32,
                    3u64,
                    8655u64,
                ),
                (
                    2,
                    "u1-dlc-removed",
                    "u2-update-removed",
                    0x01005d100807a800u64,
                    1795754609u32,
                    3u64,
                    8662u64,
                ),
            ] {
                let (before, after) = (lab.join(from), lab.join(to));
                let inv = crate::core::titles::inventory(&raw(&before, None)).unwrap();
                let plan =
                    uninstallplan::plan(&inv, title, &uninstallplan::UninstallOptions::default());
                assert!(plan.executable(), "{:?}", plan.refusals);
                assert!(plan.steps.iter().all(|s| s.lab_verified), "step {step}");
                let ours = replay(&before, &plan, &inv, now, &keys);
                eprintln!("--- lab step {step}: remove {title:016x} ({from} -> {to})");
                // Content database, version list, required versions and tickets: identical records.
                for name in [
                    "8000000000000121",
                    "8000000000000180",
                    "8000000000000045",
                    "80000000000000e1",
                ] {
                    let d = differing(&ours[name], &save(&after, name));
                    eprintln!(
                        "{name}: {}",
                        if d.is_empty() {
                            "identical to the console's".into()
                        } else {
                            format!("DIFFERS {d:?}")
                        }
                    );
                    assert!(d.is_empty(), "step {step} {name}: {d:?}");
                }
                // The application's ns record is byte-identical (same time stamp, counter byte 1).
                let (ns_ours, ns_real) =
                    (&ours["8000000000000040"], save(&after, "8000000000000040"));
                let kvs = kvs_path(app);
                assert_eq!(
                    ns_ours.read_file(&kvs).unwrap(),
                    ns_real.read_file(&kvs).unwrap(),
                    "step {step} ns record"
                );
                eprintln!("ns record {kvs}: identical to the console's");
                // /index: the application's entry (flags, position) matches; counters differ by the
                // console's own activity (it touches the launched entry and raises the header).
                let (io, ir) = (index_of(ns_ours), index_of(&ns_real));
                let position =
                    |i: &ops::NsIndex| i.entries.iter().position(|e| e.0 == app).unwrap();
                assert_eq!(position(&io), position(&ir), "step {step} index position");
                assert_eq!(io.entries[position(&io)].1, ir.entries[position(&ir)].1);
                assert_eq!(io.entries[position(&io)].1, expect_flags);
                assert_eq!(io.entries.len(), ir.entries.len());
                for (a, b) in io.entries.iter().zip(&ir.entries) {
                    assert_eq!((a.0, a.1), (b.0, b.1), "step {step}: entry order and flags");
                }
                eprintln!(
                    "index: entry at position {}, flags {:#x} (console too); app counter ours {} vs console {}; header ours {} vs console {} (expected ours {expect_header})",
                    position(&io),
                    io.entries[position(&io)].1,
                    io.entries[position(&io)].2,
                    ir.entries[position(&ir)].2,
                    io.counter,
                    ir.counter
                );
                assert_eq!(io.counter, expect_header);
                // The USER content files the console deleted are the ones the plan names.
                let gone: BTreeSet<String> = registered(&before)
                    .difference(&registered(&after))
                    .cloned()
                    .collect();
                assert_eq!(gone, names_of(&plan), "step {step} removed USER files");
                eprintln!(
                    "USER content removed: {} file(s), same set as the console's",
                    gone.len()
                );
            }
        }

        #[test]
        #[ignore]
        fn lab_replay_of_the_console_uninstall_of_a_whole_application_on_the_nand() {
            let Some(lab) = lab_dir() else {
                eprintln!("no lab data: skipping");
                return;
            };
            let (before, after) = (
                lab.join("u3-bigpharma-removed"),
                lab.join("u4-quest-base-removed"),
            );
            if !after.join("saves").is_dir() {
                eprintln!("no u4 capture: skipping");
                return;
            }
            let keys = keys();
            let app = 0x01005d100807a000u64;
            let inv = crate::core::titles::inventory(&raw(&before, None)).unwrap();
            let plan = uninstallplan::plan(&inv, app, &uninstallplan::UninstallOptions::default());
            assert!(plan.executable(), "{:?}", plan.refusals);
            assert!(plan.removes_application && plan.removes.len() == 1);
            assert!(
                plan.steps.iter().all(|s| s.lab_verified),
                "lab 4 confirms every step"
            );
            let ours = replay(&before, &plan, &inv, 1795756000, &keys);
            eprintln!("--- lab step 4: delete the NAND application {app:016x} (u3 -> u4)");
            for name in [
                "8000000000000121",
                "8000000000000180",
                "8000000000000045",
                "80000000000000e1",
            ] {
                let d = differing(&ours[name], &save(&after, name));
                eprintln!(
                    "{name}: {}",
                    if d.is_empty() {
                        "identical to the console's".into()
                    } else {
                        format!("DIFFERS {d:?}")
                    }
                );
                assert!(d.is_empty(), "{name}: {d:?}");
            }
            let ns = &ours["8000000000000040"];
            assert!(
                !files_of(ns).contains_key(&kvs_path(app)),
                "the ns record file is deleted"
            );
            let real_ns = save(&after, "8000000000000040");
            assert!(!files_of(&real_ns).contains_key(&kvs_path(app)));
            // The index: same entries and flags; counters equal except the launched entry at position
            // 0 (the console touches it while running) and the header (console activity in between).
            let (io, ir) = (index_of(ns), index_of(&real_ns));
            assert_eq!(io.entries.len(), ir.entries.len());
            for (i, (a, b)) in io.entries.iter().zip(&ir.entries).enumerate() {
                assert_eq!((a.0, a.1), (b.0, b.1), "entry {i}: id and flags");
                if i > 0 {
                    assert_eq!(a.2, b.2, "entry {i} counter");
                }
            }
            eprintln!(
                "ns: record file gone, {} index entries equal (launched entry counter ours {} vs console {}); header counter ours {} vs console {}",
                io.entries.len(),
                io.entries[0].2,
                ir.entries[0].2,
                io.counter,
                ir.counter
            );
            let gone: BTreeSet<String> = registered(&before)
                .difference(&registered(&after))
                .cloned()
                .collect();
            assert_eq!(gone, names_of(&plan), "removed USER files");
            eprintln!(
                "USER content removed: {} file(s), same set as the console's",
                gone.len()
            );
        }

        #[test]
        #[ignore]
        fn lab_replay_of_a_cascade_removal_of_pokemon_quest_matches_the_labs() {
            let Some(lab) = lab_dir() else {
                eprintln!("no lab data: skipping");
                return;
            };
            let (before, after) = (lab.join("u0-before"), lab.join("u4-quest-base-removed"));
            if !after.join("saves").is_dir() {
                eprintln!("no u4 capture: skipping");
                return;
            }
            let keys = keys();
            let (quest, pharma) = (0x01005d100807a000u64, 0x010077e00f30e000u64);
            let root = std::env::temp_dir()
                .join(format!("switch-sd-mgr-cascade-lab-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let sd_before = build_sd_root(&root, &before, "before");
            let sd_after = build_sd_root(&root, &after, "after");
            let private = save(&before, "8000000000000043")
                .read_file("/private")
                .unwrap();
            let target = SdTarget::open(&sd_before, &keys, &private).unwrap();
            let inv =
                crate::core::titles::inventory(&raw(&before, target.db_imkv().unwrap())).unwrap();
            // Quest is removed with its update and DLC in one cascade; Big Pharma (still on the SD in
            // u0) is a separate removal.
            let opts = uninstallplan::UninstallOptions::default();
            let quest_plan = uninstallplan::plan(&inv, quest, &opts);
            let pharma_plan = uninstallplan::plan_for(&inv, pharma, &opts, true);
            assert!(quest_plan.executable() && pharma_plan.executable());
            assert!(quest_plan.removes_application && quest_plan.removes.len() == 3);
            assert!(
                quest_plan.steps.iter().all(|s| s.lab_verified),
                "{:?}",
                quest_plan.steps
            );
            assert!(pharma_plan.steps.iter().all(|s| s.lab_verified));
            let state = apply_plan(load_state(&before), &quest_plan, &inv, 1795756000, &keys);
            let state = apply_plan(state, &pharma_plan, &inv, 1795756100, &keys);
            eprintln!(
                "--- cascade: Quest (DLC, update, base) + Big Pharma from u0 compared with u4"
            );
            for name in [
                "8000000000000121",
                "8000000000000180",
                "8000000000000045",
                "80000000000000e1",
            ] {
                let d = differing(&state[name], &save(&after, name));
                eprintln!(
                    "{name}: {}",
                    if d.is_empty() {
                        "identical to the console's".into()
                    } else {
                        format!("DIFFERS {d:?}")
                    }
                );
                assert!(d.is_empty(), "{name}: {d:?}");
            }
            let ns = &state["8000000000000040"];
            let real_ns = save(&after, "8000000000000040");
            let (ours_files, real_files) = (files_of(ns), files_of(&real_ns));
            assert!(
                !ours_files.contains_key(&kvs_path(quest))
                    && !ours_files.contains_key(&kvs_path(pharma))
            );
            assert_eq!(
                ours_files.keys().collect::<Vec<_>>(),
                real_files.keys().collect::<Vec<_>>()
            );
            // Every other application's ns record is unchanged by us; the console changes the launched
            // one's play statistics, so compare all but that application.
            let launched = index_of(&save(&before, "8000000000000040")).entries[0].0;
            let launched_path = kvs_path(launched);
            for (path, data) in &ours_files {
                if path.starts_with("/kvs/") && *path != launched_path {
                    assert_eq!(Some(data), real_files.get(path), "ns record {path}");
                }
            }
            let (io, ir) = (index_of(ns), index_of(&real_ns));
            assert_eq!(io.entries.len(), ir.entries.len());
            for (i, (a, b)) in io.entries.iter().zip(&ir.entries).enumerate() {
                assert_eq!((a.0, a.1), (b.0, b.1), "entry {i}: id and flags");
                if i > 0 {
                    assert_eq!(a.2, b.2, "entry {i} counter");
                }
            }
            eprintln!(
                "ns: both record files gone, other records identical, {} index entries equal (launched entry counter ours {} vs console {}); header ours {} vs console {}",
                io.entries.len(),
                io.entries[0].2,
                ir.entries[0].2,
                io.counter,
                ir.counter
            );
            // USER files: the union of the Quest cascade's content is what the console deleted.
            let gone: BTreeSet<String> = registered(&before)
                .difference(&registered(&after))
                .cloned()
                .collect();
            assert_eq!(gone, names_of(&quest_plan), "removed USER files");
            eprintln!(
                "USER content removed: {} file(s), same set as the console's",
                gone.len()
            );
            // The SD side: Big Pharma's database entry and files.
            let removed_sd: Vec<u64> = pharma_plan
                .removes
                .iter()
                .map(|r| u64::from_str_radix(&r.title_id, 16).unwrap())
                .collect();
            target.db_remove(&removed_sd, 1795756100).unwrap();
            for r in &pharma_plan.removes {
                for id in &r.content_to_delete {
                    target.delete_nca(&id16(id).unwrap()).unwrap();
                }
            }
            let target_after = SdTarget::open(&sd_after, &keys, &private).unwrap();
            assert_eq!(
                target.db_imkv().unwrap(),
                target_after.db_imkv().unwrap(),
                "the SD database"
            );
            let listing = |sd: &Path| -> BTreeSet<String> {
                fn walk(dir: &Path, out: &mut BTreeSet<String>, base: &Path) {
                    for e in std::fs::read_dir(dir).unwrap().flatten() {
                        let p = e.path();
                        if p.is_dir() {
                            walk(&p, out, base);
                        } else {
                            out.insert(p.strip_prefix(base).unwrap().display().to_string());
                        }
                    }
                }
                let base = sd.join("emuMMC/RAW1/Nintendo/Contents");
                let mut out = BTreeSet::new();
                walk(&base, &mut out, &base);
                out
            };
            assert_eq!(listing(&sd_before), listing(&sd_after), "SD content files");
            eprintln!("SD: database and content files equal the console's");
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        #[ignore]
        fn lab_replay_of_the_console_uninstall_of_a_whole_application_on_the_sd_card() {
            let Some(lab) = lab_dir() else {
                eprintln!("no lab data: skipping");
                return;
            };
            let keys = keys();
            let (before, after) = (
                lab.join("u2-update-removed"),
                lab.join("u3-bigpharma-removed"),
            );
            let app = 0x010077e00f30e000u64;
            // A scratch SD root rebuilt from the capture: the encrypted saves, the token and one
            // placeholder file per SD content file of the tree listing.
            let root = std::env::temp_dir().join(format!(
                "switch-sd-mgr-uninstall-lab-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let build = |capture: &Path, name: &str| build_sd_root(&root, capture, name);
            let sd_before = build(&before, "before");
            let sd_after = build(&after, "after");
            let private = save(&before, "8000000000000043")
                .read_file("/private")
                .unwrap();
            let target = SdTarget::open(&sd_before, &keys, &private).unwrap();
            let sd_db = target.db_imkv().unwrap();
            let inv = crate::core::titles::inventory(&raw(&before, sd_db)).unwrap();
            let plan = uninstallplan::plan_for(
                &inv,
                app,
                &uninstallplan::UninstallOptions::default(),
                true,
            );
            assert!(plan.executable(), "{:?}", plan.refusals);
            assert!(plan.removes_application);
            assert!(
                plan.steps.iter().all(|s| s.lab_verified),
                "lab 3 confirms every step"
            );
            let ours = replay(&before, &plan, &inv, 1795755000, &keys);
            eprintln!("--- lab step 3: delete the SD application {app:016x} (u2 -> u3)");
            for name in [
                "8000000000000121",
                "8000000000000180",
                "8000000000000045",
                "80000000000000e1",
            ] {
                let d = differing(&ours[name], &save(&after, name));
                eprintln!(
                    "{name}: {}",
                    if d.is_empty() {
                        "identical to the console's".into()
                    } else {
                        format!("DIFFERS {d:?}")
                    }
                );
                assert!(d.is_empty(), "{name}: {d:?}");
            }
            // ns: the record file is gone and the index equals the console's (entries and counter).
            let ns = &ours["8000000000000040"];
            assert!(
                !files_of(ns).contains_key(&kvs_path(app)),
                "the ns record file is deleted"
            );
            let real_ns = save(&after, "8000000000000040");
            assert_eq!(
                files_of(ns).keys().collect::<Vec<_>>(),
                files_of(&real_ns).keys().collect::<Vec<_>>(),
                "same ns files"
            );
            let (io, ir) = (index_of(ns), index_of(&real_ns));
            assert_eq!(
                io.entries, ir.entries,
                "the index entries equal the console's"
            );
            assert_eq!(
                io.counter, ir.counter,
                "the index header counter (+3) equals the console's"
            );
            eprintln!(
                "ns: record file gone, {} index entries and header counter {} equal the console's",
                io.entries.len(),
                io.counter
            );
            // The SD side: database entry and the four encrypted files.
            let removed_sd: Vec<u64> = plan
                .removes
                .iter()
                .map(|r| u64::from_str_radix(&r.title_id, 16).unwrap())
                .collect();
            target.db_remove(&removed_sd, 1795755000).unwrap();
            for r in &plan.removes {
                for id in &r.content_to_delete {
                    target.delete_nca(&id16(id).unwrap()).unwrap();
                }
            }
            let target_after = SdTarget::open(&sd_after, &keys, &private).unwrap();
            assert_eq!(
                target.db_imkv().unwrap(),
                target_after.db_imkv().unwrap(),
                "the SD database is an empty IMKV like the console's"
            );
            assert_eq!(target.db_imkv().unwrap().map(|d| d.len()), Some(12));
            let files = |sd: &Path| -> BTreeSet<String> {
                fn walk(dir: &Path, out: &mut BTreeSet<String>, base: &Path) {
                    for e in std::fs::read_dir(dir).unwrap().flatten() {
                        let p = e.path();
                        if p.is_dir() {
                            walk(&p, out, base);
                        } else {
                            out.insert(p.strip_prefix(base).unwrap().display().to_string());
                        }
                    }
                }
                let base = sd.join("emuMMC/RAW1/Nintendo/Contents");
                let mut out = BTreeSet::new();
                walk(&base, &mut out, &base);
                out
            };
            assert_eq!(
                files(&sd_before),
                files(&sd_after),
                "the SD content files left equal the console's"
            );
            let hash_dirs = |sd: &Path| -> BTreeSet<String> {
                std::fs::read_dir(sd.join("emuMMC/RAW1/Nintendo/Contents/registered"))
                    .unwrap()
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            };
            // The console keeps the (now empty) hash folders (the capture lists files only, so this is
            // checked against the folders the removed files lived in); so do we.
            let expected: BTreeSet<String> = names_of(&plan)
                .iter()
                .map(|n| n.split('/').next().unwrap().to_string())
                .collect();
            assert_eq!(
                hash_dirs(&sd_before),
                expected,
                "the emptied hash folders stay, as on the console"
            );
            eprintln!(
                "SD files equal; the {} empty hash folders stay, as on the console",
                hash_dirs(&sd_before).len()
            );
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// A synthetic NCA (0x4000-byte header plus a body) and its content id.
    fn synthetic_nca(body_len: usize) -> (Vec<u8>, [u8; 16]) {
        let mut nca: Vec<u8> = (0..0x4000u32).map(|i| (i * 7 % 253) as u8).collect();
        nca.extend((0..body_len as u32).map(|i| ((i / 3) % 241) as u8));
        let id: [u8; 16] = Sha256::digest(&nca)[..16].try_into().unwrap();
        (nca, id)
    }

    /// A package file holding the NCZ of `nca` after some filler, and the matching copy item.
    fn compressed_item(dir: &Path, nca: &[u8], id: [u8; 16]) -> CopyItem {
        let ncz = ncz::wrap_nca_as_ncz(nca, 3).unwrap();
        let package = dir.join("package.nsz");
        let mut data = vec![0xEEu8; 100];
        data.extend_from_slice(&ncz);
        data.extend_from_slice(&[0xDD; 50]);
        std::fs::write(&package, data).unwrap();
        CopyItem {
            content_id: id,
            package,
            offset: 100,
            size: nca.len() as u64,
            compressed: true,
            source_size: ncz.len() as u64,
        }
    }

    #[test]
    fn a_compressed_content_file_is_decoded_hashed_and_installed_byte_exact() {
        let dir = temp("ncz-copy");
        let (nca, id) = synthetic_nca(400_000);
        let item = compressed_item(&dir, &nca, id);
        assert!(
            item.source_size < item.size,
            "the NCZ really is smaller than the NCA"
        );
        let fs = fat();
        let registered = fs.root_dir().open_dir("Contents/registered").unwrap();
        assert!(copy_nca(&registered, &item).unwrap());
        let path = format!("{}/{}.nca/00", hash_dir(&id), hex(&id));
        let mut stored = Vec::new();
        registered
            .open_file(&path)
            .unwrap()
            .read_to_end(&mut stored)
            .unwrap();
        assert_eq!(stored, nca, "the installed file is the original NCA");
        assert!(!copy_nca(&registered, &item).unwrap(), "reused on a rerun");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_compressed_content_file_with_a_wrong_id_or_size_is_refused_and_leaves_nothing() {
        let dir = temp("ncz-bad");
        let (nca, id) = synthetic_nca(50_000);
        let fs = fat();
        let registered = fs.root_dir().open_dir("Contents/registered").unwrap();
        // The id does not match the decoded bytes.
        let mut wrong_id = compressed_item(&dir, &nca, id);
        wrong_id.content_id[0] ^= 0x55;
        let error = copy_nca(&registered, &wrong_id).unwrap_err().to_string();
        assert!(error.contains("does not hash to its id"), "{error}");
        let folder = registered
            .open_dir(&hash_dir(&wrong_id.content_id))
            .unwrap();
        assert!(
            folder
                .open_dir(&format!("{}.nca", hex(&wrong_id.content_id)))
                .is_err()
        );
        // The package lists a different decoded size than the NCZ really has.
        let mut wrong_size = compressed_item(&dir, &nca, id);
        wrong_size.size += 1;
        let error = copy_nca(&registered, &wrong_size).unwrap_err().to_string();
        assert!(error.contains("package is damaged"), "{error}");
        // A file that is not an NCZ at all.
        let mut not_ncz = compressed_item(&dir, &nca, id);
        not_ncz.offset = 0;
        assert!(copy_nca(&registered, &not_ncz).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real data: re-pack a small real NSP as an NSZ (every game NCA stored as an NCZ, meta NCAs,
    /// tickets and certificates untouched), plan and install it, and check that every installed
    /// content file equals the original NCA byte for byte. Run with
    /// `SWITCH_SD_MGR_TEST_NSP=<a small .nsp> cargo test -- --ignored real_nsp_repacked`.
    #[test]
    #[ignore = "needs a real package in SWITCH_SD_MGR_TEST_NSP and prod.keys"]
    fn real_nsp_repacked_as_an_nsz_installs_the_original_bytes() {
        let Some(nsp) = std::env::var_os("SWITCH_SD_MGR_TEST_NSP") else {
            return;
        };
        let keys_path = std::env::var_os("SWITCH_SD_MGR_KEYS")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap())
                    .join("switch-sd-backups/keys/prod.keys")
            });
        let keys = Keys::load(&keys_path).expect("prod.keys");
        let dir = temp("real-nsz");
        // Read the original package's files.
        let mut file = File::open(&nsp).unwrap();
        let len = file.metadata().unwrap().len();
        let (_, listing, _) = nspfile::list_package(&mut file, len).unwrap();
        let mut originals: Vec<(String, Vec<u8>)> = Vec::new();
        for entry in &listing.entries {
            let mut bytes = vec![0u8; entry.size as usize];
            Window::new(&mut file, entry.offset, entry.size)
                .read_exact(&mut bytes)
                .unwrap();
            originals.push((entry.name.clone(), bytes));
        }
        // Build the NSZ: game NCAs become `<id>.ncz`, everything else stays.
        let mut packed: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, bytes) in &originals {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".nca") && !lower.ends_with(".cnmt.nca") {
                let stem = name.trim_end_matches(".nca").trim_end_matches(".NCA");
                packed.push((
                    format!("{stem}.ncz"),
                    ncz::wrap_nca_as_ncz(bytes, 3).unwrap(),
                ));
            } else {
                packed.push((name.clone(), bytes.clone()));
            }
        }
        let header = crate::core::nspwrite::pfs0_header(
            &packed
                .iter()
                .map(|(n, b)| (n.clone(), b.len() as u64))
                .collect::<Vec<_>>(),
        );
        let nsz = dir.join("repacked.nsz");
        let mut data = header;
        for (_, bytes) in &packed {
            data.extend_from_slice(bytes);
        }
        std::fs::write(&nsz, &data).unwrap();
        // The package reads as compressed and plans as installable now.
        let report = nspfile::inspect(&nsz, Some(&keys), true).unwrap();
        assert!(
            report.compressed && report.compressed_files > 0,
            "{:?}",
            report.shape
        );
        let inventory = Inventory::default();
        let ctx = InstallContext {
            installed: &inventory,
            target: Target::NandUser,
            firmware: installplan::pack_firmware("23.5.0"),
            free_bytes: Some(1 << 40),
            free_ticket_slots: Some(1000),
            reinstall: false,
            allow_downgrade: false,
            compressed_supported: true,
        };
        let plan = installplan::plan(&report, &ctx);
        assert!(plan.installable(), "{:?}", plan.refusals);
        let work = build_work(
            &nsz,
            &report,
            &plan,
            &inventory,
            &keys,
            BuildOptions::default(),
        )
        .unwrap();
        // Install every content file into an in-memory FAT and compare with the original NCAs.
        let mut disk = Cursor::new(vec![0u8; 160 * 1024 * 1024]);
        fatfs::format_volume(&mut disk, fatfs::FormatVolumeOptions::new()).unwrap();
        let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new()).unwrap();
        fs.root_dir()
            .create_dir("Contents")
            .unwrap()
            .create_dir("registered")
            .unwrap();
        let registered = fs.root_dir().open_dir("Contents/registered").unwrap();
        let (mut compressed, mut checked) = (0, 0);
        for title in &work {
            for item in &title.copies {
                compressed += usize::from(item.compressed);
                assert!(copy_nca(&registered, item).unwrap());
                let id = hex(&item.content_id);
                let path = format!("{}/{id}.nca/00", hash_dir(&item.content_id));
                let mut stored = Vec::new();
                registered
                    .open_file(&path)
                    .unwrap()
                    .read_to_end(&mut stored)
                    .unwrap();
                let original = originals
                    .iter()
                    .find(|(n, _)| n.to_ascii_lowercase().starts_with(&id))
                    .map(|(_, b)| b)
                    .expect("the original NCA");
                assert_eq!(
                    &stored, original,
                    "content {id} differs from the original NCA"
                );
                checked += 1;
            }
        }
        assert!(
            compressed > 0 && checked >= compressed,
            "{compressed}/{checked}"
        );
        eprintln!(
            "repacked {} as NSZ ({} -> {} bytes): {checked} content file(s), {compressed} decoded from NCZ, all byte-identical",
            Path::new(&nsp).display(),
            len,
            data.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real data: the content database value built for a real UPDATE package has the shape of a
    /// native console entry: a 24-byte extended header, the content infos without delta fragments,
    /// and after them exactly as many extended-data bytes as the extended header's size field says.
    /// Run with `SWITCH_SD_MGR_TEST_NSP=<an update .nsp> cargo test -- --ignored --nocapture real_update_value`.
    #[test]
    #[ignore = "needs a real update package in SWITCH_SD_MGR_TEST_NSP and prod.keys"]
    fn real_update_value_has_the_shape_of_a_native_patch_entry() {
        let Some(nsp) = std::env::var_os("SWITCH_SD_MGR_TEST_NSP") else {
            return;
        };
        let keys_path = std::env::var_os("SWITCH_SD_MGR_KEYS")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap())
                    .join("switch-sd-backups/keys/prod.keys")
            });
        let keys = Keys::load(&keys_path).expect("prod.keys");
        let nsp = PathBuf::from(nsp);
        let report = nspfile::inspect(&nsp, Some(&keys), true).unwrap();
        let inventory = Inventory::default();
        let ctx = InstallContext {
            installed: &inventory,
            target: Target::NandUser,
            firmware: installplan::pack_firmware("23.5.0"),
            free_bytes: Some(1 << 40),
            free_ticket_slots: Some(1000),
            reinstall: false,
            allow_downgrade: false,
            compressed_supported: true,
        };
        let plan = installplan::plan(&report, &ctx);
        assert!(plan.installable(), "{:?}", plan.refusals);
        let work = build_work(
            &nsp,
            &report,
            &plan,
            &inventory,
            &keys,
            BuildOptions::default(),
        )
        .unwrap();
        let patch = work
            .iter()
            .find(|w| w.meta_type == 0x81)
            .expect("an update package");
        let value = &patch.ncm_value;
        let (ext_len, contents, meta_infos) = (
            u16::from_le_bytes([value[0], value[1]]) as usize,
            u16::from_le_bytes([value[2], value[3]]) as usize,
            u16::from_le_bytes([value[4], value[5]]) as usize,
        );
        assert_eq!(ext_len, 24, "a patch has a 24-byte extended header");
        let size = u32::from_le_bytes(value[8 + 12..8 + 16].try_into().unwrap()) as usize;
        let expected = 8 + ext_len + contents * 24 + meta_infos * 16 + size;
        assert_eq!(value.len(), expected, "extra bytes == the size field");
        assert_eq!(
            u32::from_le_bytes(value[8 + 8..8 + 12].try_into().unwrap()),
            0,
            "the required system version is zeroed, as the console does"
        );
        let meta = report.metas.iter().find(|m| m.meta_type == 0x81).unwrap();
        let non_delta = meta
            .contents
            .iter()
            .filter(|c| c.content_type != "DeltaFragment")
            .count();
        assert_eq!(
            contents,
            non_delta + 1,
            "the meta NCA plus every non-delta content"
        );
        assert_eq!(
            Some(size as u32),
            meta.extended_data_size,
            "the package's own extended data size"
        );
        eprintln!(
            "{}: patch value {} bytes = 8 + {ext_len} + {contents} content info(s) + {size} extended-data bytes (package says {:?}); delta fragments dropped: {}",
            nsp.file_name().unwrap().to_string_lossy(),
            value.len(),
            meta.extended_data_size,
            meta.contents.len() - non_delta
        );
    }
}
