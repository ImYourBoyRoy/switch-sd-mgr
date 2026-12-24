// ./src-tauri/src/core/clonescan.rs
//! Read-only inventory of the card a clone starts from (docs/PRODUCT_DESIGN.md section 9.2).
//! Operational Notes: the source is a card by label (`card:LABEL`), a mounted folder (the FAT side only)
//! or a disk image file (an MBR with a FAT32 data partition and, optionally, an emuMMC partition of type
//! 0xE0; a bare FAT32 image works too). Nothing here opens anything for writing: folders are walked with
//! `read_dir`, a FAT volume inside a card or an image is read through the `fatfs` crate behind a wrapper
//! whose `write` always fails, and the console storage is read through the existing NAND readers. A walk
//! streams the directory tree once and sorts every file into a plain category by the role of its folder
//! (never by file name alone; games are told apart by title id and content id from the console's own
//! records): memory is bounded by the number of folders near the top of the card (`MAX_FRAMES`), the
//! number of game content files (`MAX_REGISTERED`) and the oversize list (`MAX_OVERSIZE`), whatever the
//! number of files. Sizes come from directory entries; nothing is hashed. Progress is reported and the
//! caller's cancellation is honoured every few hundred entries. The plan itself is `core::cloneplan`.
use super::api::{ApiError, ApiResult, ErrorCode, Progress, ProgressEvent};
use super::ini_parser::SwitchIni;
use super::{cards, nand, titleinfo};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Cluster sizes the tallies are kept for (the destination's cluster size is chosen from these).
pub const CLUSTER_SIZES: [u64; 5] = [4096, 8192, 16384, 32768, 65536];
/// The largest file FAT32 can store.
pub const FAT32_MAX_FILE: u64 = 0xFFFF_FFFF;
/// Chunk size the console's own file layer uses for a content file over the FAT32 limit
/// (docs/FORMATS.md: "split into chunk files 00, 01, ...").
pub const NCA_CHUNK: u64 = 0xFFFF_0000;
/// Space in front of the emuMMC's BOOT0 inside a partition-based emuMMC (marker area, 16 MiB), then
/// BOOT0 and BOOT1 of 4 MiB each; the GPP follows (docs/FORMATS.md, "emuMMC (partition-based) layout").
pub const EMUMMC_HEAD_BYTES: u64 = 16 << 20;
pub const BOOT_PARTITION_BYTES: u64 = 4 << 20;
/// Everything in a partition-based emuMMC that is not the GPP.
pub const EMUMMC_OVERHEAD_BYTES: u64 = EMUMMC_HEAD_BYTES + 2 * BOOT_PARTITION_BYTES;

const MAX_FRAME_DEPTH: usize = 4;
const MAX_FRAMES: usize = 40_000;
const MAX_REGISTERED: usize = 400_000;
const MAX_OVERSIZE: usize = 200;
const CHECK_EVERY: u64 = 256;
const REPORT_EVERY: Duration = Duration::from_millis(250);
/// Content sizes above this are corrupt records, not real files (the same guard the title list uses).
const MAX_PLAUSIBLE_CONTENT: u64 = 1 << 40;

fn round_up(value: u64, to: u64) -> u64 {
    value.div_ceil(to) * to
}

// ---------------------------------------------------------------------------------------------
// Categories

/// The plain groups a card is divided into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cat {
    Homebrew,
    Settings,
    Emummc,
    Games,
    Saves,
    Captures,
    SysnandSd,
    Other,
}

impl Cat {
    pub const ALL: [Cat; 8] = [
        Cat::Homebrew,
        Cat::Settings,
        Cat::Emummc,
        Cat::Games,
        Cat::Saves,
        Cat::Captures,
        Cat::SysnandSd,
        Cat::Other,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Cat::Homebrew => "homebrew_system",
            Cat::Settings => "settings",
            Cat::Emummc => "emummc",
            Cat::Games => "games_on_card",
            Cat::Saves => "saves_backups",
            Cat::Captures => "captures",
            Cat::SysnandSd => "sysnand_sd_content",
            Cat::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<Cat> {
        Cat::ALL.into_iter().find(|c| c.id() == id)
    }
}

// ---------------------------------------------------------------------------------------------
// Sizes

/// What a set of files costs: apparent bytes, and the space they take on a FAT32 volume for each
/// cluster size in `CLUSTER_SIZES` (whole clusters per file, and the clusters of the folders that
/// hold the directory entries).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub alloc_files: [u64; 5],
    pub alloc_dirs: [u64; 5],
}

impl Tally {
    pub fn add_file(&mut self, size: u64) {
        self.bytes += size;
        self.files += 1;
        for (slot, cluster) in self.alloc_files.iter_mut().zip(CLUSTER_SIZES) {
            *slot += round_up(size, cluster);
        }
    }

    /// A folder whose directory entries take `entry_bytes` (at least one cluster is allocated).
    pub fn add_dir(&mut self, entry_bytes: u64) {
        self.dirs += 1;
        for (slot, cluster) in self.alloc_dirs.iter_mut().zip(CLUSTER_SIZES) {
            *slot += round_up(entry_bytes.max(1), cluster);
        }
    }

    pub fn add(&mut self, other: &Tally) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.dirs += other.dirs;
        for (a, b) in self.alloc_files.iter_mut().zip(other.alloc_files) {
            *a += b;
        }
        for (a, b) in self.alloc_dirs.iter_mut().zip(other.alloc_dirs) {
            *a += b;
        }
    }

    pub fn sub(&mut self, other: &Tally) {
        self.bytes = self.bytes.saturating_sub(other.bytes);
        self.files = self.files.saturating_sub(other.files);
        self.dirs = self.dirs.saturating_sub(other.dirs);
        for (a, b) in self.alloc_files.iter_mut().zip(other.alloc_files) {
            *a = a.saturating_sub(b);
        }
        for (a, b) in self.alloc_dirs.iter_mut().zip(other.alloc_dirs) {
            *a = a.saturating_sub(b);
        }
    }

    /// Space on a FAT32 volume with the cluster size at `index` of `CLUSTER_SIZES`.
    pub fn alloc(&self, index: usize) -> u64 {
        self.alloc_files[index] + self.alloc_dirs[index]
    }

    pub fn is_empty(&self) -> bool {
        self.bytes == 0 && self.files == 0 && self.dirs == 0
    }
}

// ---------------------------------------------------------------------------------------------
// Reading a FAT side: a folder, or a FAT32 volume inside a card or an image

#[derive(Debug, Clone)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Read-only view of the card's FAT32 side. Paths use `/` and are relative to the volume root.
pub trait SourceFs {
    fn list(&self, dir: &str) -> io::Result<Vec<FsEntry>>;
    /// The first `max` bytes of a small file.
    fn read_file(&self, path: &str, max: usize) -> io::Result<Vec<u8>>;
    /// The real path of an entry when the volume is an ordinary folder on this computer.
    fn host_path(&self, _rel: &str) -> Option<PathBuf> {
        None
    }
}

/// A mounted folder.
pub struct DirFs {
    root: PathBuf,
}

impl DirFs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn at(&self, rel: &str) -> PathBuf {
        let mut path = self.root.clone();
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            path.push(part);
        }
        path
    }
}

impl SourceFs for DirFs {
    fn list(&self, dir: &str) -> io::Result<Vec<FsEntry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(self.at(dir))? {
            let Ok(entry) = entry else { continue };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            // A link is never followed and never carried.
            if kind.is_symlink() {
                continue;
            }
            let size = if kind.is_dir() {
                0
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            };
            out.push(FsEntry {
                name: entry.file_name().to_string_lossy().to_string(),
                is_dir: kind.is_dir(),
                size,
            });
        }
        Ok(out)
    }

    fn read_file(&self, path: &str, max: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        File::open(self.at(path))?
            .take(max as u64)
            .read_to_end(&mut out)?;
        Ok(out)
    }

    fn host_path(&self, rel: &str) -> Option<PathBuf> {
        Some(self.at(rel))
    }
}

const CHUNK: u64 = 64 * 1024;
const CHUNKS_KEPT: usize = 32;

/// A byte window of a file or device, read-only: reads go through a small chunk cache (FAT
/// directory walks seek a lot) and every write fails, so nothing can be changed through it.
pub struct ReadOnlyWindow {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
    cache: Vec<(u64, Vec<u8>)>,
}

impl ReadOnlyWindow {
    pub fn new(file: File, start: u64, len: u64) -> Self {
        Self {
            file,
            start,
            len,
            pos: 0,
            cache: Vec::new(),
        }
    }

    fn chunk(&mut self, index: u64) -> io::Result<usize> {
        if let Some(found) = self.cache.iter().position(|(i, _)| *i == index) {
            return Ok(found);
        }
        let from = index * CHUNK;
        let want = CHUNK.min(self.len.saturating_sub(from)) as usize;
        let mut data = vec![0u8; want];
        self.file.seek(SeekFrom::Start(self.start + from))?;
        let mut filled = 0;
        while filled < want {
            let n = self.file.read(&mut data[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if self.cache.len() >= CHUNKS_KEPT {
            self.cache.remove(0);
        }
        self.cache.push((index, data));
        Ok(self.cache.len() - 1)
    }
}

impl Read for ReadOnlyWindow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let index = self.pos / CHUNK;
        let slot = self.chunk(index)?;
        let data = &self.cache[slot].1;
        let inside = (self.pos - index * CHUNK) as usize;
        if inside >= data.len() {
            return Ok(0);
        }
        let n = buf.len().min(data.len() - inside);
        buf[..n].copy_from_slice(&data[inside..inside + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Write for ReadOnlyWindow {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the clone plan only reads: writing is not possible here",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for ReadOnlyWindow {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.len as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

fn fat_error<E: std::fmt::Debug>(error: E) -> io::Error {
    io::Error::other(format!("{error:?}"))
}

/// A FAT32 volume read through the FAT library.
pub struct ImageFs {
    fs: fatfs::FileSystem<ReadOnlyWindow>,
}

impl ImageFs {
    pub fn open(file: File, start: u64, len: u64) -> io::Result<Self> {
        let window = ReadOnlyWindow::new(file, start, len);
        let fs =
            fatfs::FileSystem::new(window, crate::core::clock::fat_options()).map_err(fat_error)?;
        Ok(Self { fs })
    }
}

impl SourceFs for ImageFs {
    fn list(&self, dir: &str) -> io::Result<Vec<FsEntry>> {
        let root = self.fs.root_dir();
        let folder = dir.trim_matches('/');
        let listed = if folder.is_empty() {
            root
        } else {
            root.open_dir(folder).map_err(fat_error)?
        };
        let mut out = Vec::new();
        for entry in listed.iter() {
            let entry = entry.map_err(fat_error)?;
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            out.push(FsEntry {
                name,
                is_dir: entry.is_dir(),
                size: if entry.is_dir() { 0 } else { entry.len() },
            });
        }
        Ok(out)
    }

    fn read_file(&self, path: &str, max: usize) -> io::Result<Vec<u8>> {
        let mut file = self
            .fs
            .root_dir()
            .open_file(path.trim_matches('/'))
            .map_err(fat_error)?;
        let mut out = Vec::new();
        (&mut file).take(max as u64).read_to_end(&mut out)?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------
// Disks: the partition table of a card or an image

#[derive(Debug, Clone)]
pub struct MbrPartition {
    pub kind: u8,
    pub start_lba: u64,
    pub sectors: u64,
}

impl MbrPartition {
    pub fn is_fat32(&self) -> bool {
        matches!(self.kind, 0x0b | 0x0c)
    }
    pub fn is_emummc(&self) -> bool {
        self.kind == 0xe0
    }
    pub fn size_bytes(&self) -> u64 {
        self.sectors * 512
    }
}

/// The partitions of an MBR disk, `None` when sector 0 carries no MBR signature.
pub fn parse_mbr(sector: &[u8]) -> Option<Vec<MbrPartition>> {
    if sector.len() < 512 || sector[510] != 0x55 || sector[511] != 0xaa {
        return None;
    }
    let mut out = Vec::new();
    for slot in 0..4 {
        let entry = &sector[446 + slot * 16..462 + slot * 16];
        let kind = entry[4];
        let start = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as u64;
        let sectors = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as u64;
        if kind != 0 && sectors > 0 {
            out.push(MbrPartition {
                kind,
                start_lba: start,
                sectors,
            });
        }
    }
    Some(out)
}

/// A bare FAT32 boot sector (an image of just the data partition).
fn is_fat32_boot_sector(sector: &[u8]) -> bool {
    sector.len() >= 512 && sector[510] == 0x55 && sector[511] == 0xaa && &sector[82..87] == b"FAT32"
}

// ---------------------------------------------------------------------------------------------
// The opened source

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Card,
    Folder,
    Image,
}

impl SourceKind {
    pub fn name(self) -> &'static str {
        match self {
            SourceKind::Card => "card",
            SourceKind::Folder => "folder",
            SourceKind::Image => "image",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PartInfo {
    pub label: Option<String>,
    pub fstype: Option<String>,
    pub size_bytes: u64,
    pub emummc: bool,
}

/// A source ready to be walked.
pub struct Opened {
    pub kind: SourceKind,
    pub label: Option<String>,
    pub path: Option<PathBuf>,
    pub model: Option<String>,
    /// The whole card or image, in bytes.
    pub size_bytes: Option<u64>,
    pub is_main_card: bool,
    pub fs: Box<dyn SourceFs>,
    /// The mounted folder of the FAT side (SD-stored game names are read from it).
    pub sd_root: Option<PathBuf>,
    /// The raw emuMMC partition, when the source has one: its size in bytes.
    pub emummc_partition_bytes: Option<u64>,
    /// The whole device or image the emuMMC partition can be read from.
    pub raw_device: Option<PathBuf>,
    pub partitions: Vec<PartInfo>,
    /// The disk node of a card (to refuse a destination on the same device).
    pub device: Option<String>,
    pub mounts: Vec<String>,
    pub notes: Vec<String>,
}

fn size_of_file(file: &mut File) -> io::Result<u64> {
    match file.metadata()?.len() {
        0 => file.seek(SeekFrom::End(0)),
        n => Ok(n),
    }
}

fn io_error(error: io::Error, what: &str) -> ApiError {
    let code = match error.kind() {
        io::ErrorKind::NotFound => ErrorCode::NotFound,
        _ => ErrorCode::Io,
    };
    ApiError::new(code, format!("{what}: {error}"))
}

/// Opens the source named by the person: `card:LABEL`, a folder or a disk image file. Device nodes are
/// never accepted (cards are addressed by label).
pub fn open_source(spec: &str, main_label: &str) -> ApiResult<Opened> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(ApiError::invalid(
            "the source is empty: use card:LABEL, a folder of the card, or a disk image file",
        ));
    }
    if let Some(label) = cards::card_ref(spec) {
        return open_card(label, main_label);
    }
    let path = std::fs::canonicalize(spec).map_err(|e| {
        ApiError::new(
            if e.kind() == io::ErrorKind::NotFound {
                ErrorCode::NotFound
            } else {
                ErrorCode::Io
            },
            format!("the source {spec} cannot be opened: {e}"),
        )
        .hint("use card:LABEL for an attached card, or the path of a folder or a disk image file")
    })?;
    let meta = std::fs::metadata(&path).map_err(|e| io_error(e, "the source cannot be read"))?;
    if meta.is_dir() {
        return Ok(Opened {
            kind: SourceKind::Folder,
            label: None,
            path: Some(path.clone()),
            model: None,
            size_bytes: None,
            is_main_card: false,
            fs: Box::new(DirFs::new(&path)),
            sd_root: Some(path.clone()),
            emummc_partition_bytes: None,
            raw_device: None,
            partitions: Vec::new(),
            device: None,
            mounts: vec![path.display().to_string()],
            notes: Vec::new(),
        });
    }
    if !meta.is_file() {
        return Err(ApiError::refused(format!(
            "{} is a device, not a folder or an image file: cards are named by label",
            path.display()
        ))
        .hint("use card:LABEL (see `cards`)"));
    }
    open_image(&path)
}

fn open_image(path: &Path) -> ApiResult<Opened> {
    let mut file = File::open(path).map_err(|e| io_error(e, "the image cannot be read"))?;
    let size = size_of_file(&mut file).map_err(|e| io_error(e, "the image cannot be read"))?;
    let mut sector = [0u8; 512];
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_exact(&mut sector))
        .map_err(|e| io_error(e, "the image is too short to be a disk"))?;
    let mut notes = Vec::new();
    let (fat_start, fat_len, emu_bytes, partitions) = if let Some(parts) = parse_mbr(&sector) {
        let fat = parts.iter().find(|p| p.is_fat32()).ok_or_else(|| {
            ApiError::refused(
                "the image has no FAT32 data partition: this program clones cards made for the Switch (FAT32, with an optional emuMMC partition)",
            )
        })?;
        let emu = parts.iter().find(|p| p.is_emummc());
        let infos = parts
            .iter()
            .map(|p| PartInfo {
                label: None,
                fstype: p.is_fat32().then(|| "vfat".to_string()),
                size_bytes: p.size_bytes(),
                emummc: p.is_emummc(),
            })
            .collect();
        (
            fat.start_lba * 512,
            fat.size_bytes(),
            emu.map(MbrPartition::size_bytes),
            infos,
        )
    } else if is_fat32_boot_sector(&sector) {
        notes.push("The image is a bare FAT32 volume (no partition table).".to_string());
        (
            0,
            size,
            None,
            vec![PartInfo {
                label: None,
                fstype: Some("vfat".into()),
                size_bytes: size,
                emummc: false,
            }],
        )
    } else {
        return Err(ApiError::refused(
            "the image is neither a disk with a partition table (MBR) nor a FAT32 volume",
        ));
    };
    let reader =
        File::open(path).map_err(|e| io_error(e, "the image cannot be read a second time"))?;
    let fs = ImageFs::open(reader, fat_start, fat_len).map_err(|e| {
        ApiError::refused(format!(
            "the FAT32 data partition of the image cannot be read: {e}"
        ))
    })?;
    Ok(Opened {
        kind: SourceKind::Image,
        label: None,
        path: Some(path.to_path_buf()),
        model: None,
        size_bytes: Some(size),
        is_main_card: false,
        fs: Box::new(fs),
        sd_root: None,
        emummc_partition_bytes: emu_bytes,
        raw_device: Some(path.to_path_buf()),
        partitions,
        device: None,
        mounts: Vec::new(),
        notes,
    })
}

fn open_card(label: &str, main_label: &str) -> ApiResult<Opened> {
    let all = cards::list_cards(main_label)?;
    let card = all
        .iter()
        .find(|c| {
            c.partitions.iter().any(|p| {
                p.label
                    .as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case(label))
            })
        })
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("No attached USB card has a partition labelled \"{label}\""),
            )
            .hint("plug the card in and check `cards`; only USB or removable cards are listed")
        })?;
    let data = card
        .partitions
        .iter()
        .find(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(label))
        })
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "the card has no data partition"))?;
    let is_main = card.role == "main_card"
        || card.partitions.iter().any(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(main_label))
        });
    let mounts: Vec<String> = card
        .partitions
        .iter()
        .flat_map(|p| p.mounted_at.iter().cloned())
        .collect();
    let mut notes = Vec::new();
    let (fs, sd_root): (Box<dyn SourceFs>, Option<PathBuf>) = match data.mounted_at.first() {
        Some(mount) => (Box::new(DirFs::new(mount)), Some(PathBuf::from(mount))),
        None => {
            // Not mounted: read the FAT32 partition directly (read-only), which needs read access.
            let file = File::open(&data.device).map_err(|e| {
                ApiError::new(
                    ErrorCode::Io,
                    format!(
                        "the card \"{label}\" is not mounted and its partition cannot be read directly: {e}"
                    ),
                )
                .hint("mount the card (its files are only read), or run helper-status to see how to allow reading it")
            })?;
            let fs = ImageFs::open(file, 0, data.size_bytes).map_err(|e| {
                ApiError::refused(format!(
                    "the FAT32 partition of the card \"{label}\" cannot be read: {e}"
                ))
            })?;
            notes.push(
                "The card is not mounted, so its FAT32 partition was read directly and the names of games stored on the memory card are not read."
                    .to_string(),
            );
            (Box::new(fs), None)
        }
    };
    Ok(Opened {
        kind: SourceKind::Card,
        label: data.label.clone(),
        path: None,
        model: card.model.clone(),
        size_bytes: Some(card.size_bytes),
        is_main_card: is_main,
        fs,
        sd_root,
        emummc_partition_bytes: card
            .partitions
            .iter()
            .find(|p| p.emummc_partition)
            .map(|p| p.size_bytes),
        raw_device: Some(PathBuf::from(&card.device)),
        partitions: card
            .partitions
            .iter()
            .map(|p| PartInfo {
                label: p.label.clone(),
                fstype: p.fstype.clone(),
                size_bytes: p.size_bytes,
                emummc: p.emummc_partition,
            })
            .collect(),
        device: Some(card.device.clone()),
        mounts,
        notes,
    })
}

// ---------------------------------------------------------------------------------------------
// The emuMMC and what is inside it

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmuKind {
    Partition,
    File,
    Unknown,
}

impl EmuKind {
    pub fn name(self) -> &'static str {
        match self {
            EmuKind::Partition => "partition",
            EmuKind::File => "file",
            EmuKind::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EmummcFacts {
    /// The active emuMMC's folder as stored on the card (`emuMMC/RAW1`).
    pub folder: String,
    pub kind: EmuKind,
    pub enabled: bool,
    pub sector: Option<u64>,
    /// The folder the console's SD files of this emuMMC live in (`emuMMC/RAW1/Nintendo_x`).
    pub nintendo_folder: Option<String>,
    /// File-based: sizes of the NAND parts in order, and of BOOT0 and BOOT1.
    pub file_parts: Vec<u64>,
    pub boot0: Option<u64>,
    pub boot1: Option<u64>,
    /// File-based: the first NAND part (to read the console storage from).
    pub first_part: Option<String>,
    /// Size of the raw emuMMC partition (partition-based), when known.
    pub partition_bytes: Option<u64>,
    /// Other emuMMC folders on the card (not the active one).
    pub other_folders: Vec<String>,
}

impl EmummcFacts {
    /// Bytes of the NAND data itself (the GPP): from the parts of a file-based emuMMC, or the
    /// partition size less BOOT0, BOOT1 and the head of a partition-based one.
    pub fn gpp_bytes(&self) -> Option<u64> {
        match self.kind {
            EmuKind::File if !self.file_parts.is_empty() => Some(self.file_parts.iter().sum()),
            EmuKind::Partition => self
                .partition_bytes
                .map(|p| p.saturating_sub(EMUMMC_OVERHEAD_BYTES)),
            _ => None,
        }
    }

    /// Size of the raw partition this emuMMC needs on a new card (before rounding), when known.
    pub fn raw_partition_bytes(&self) -> Option<u64> {
        match self.kind {
            EmuKind::Partition => self.partition_bytes,
            EmuKind::File => self.gpp_bytes().map(|g| g + EMUMMC_OVERHEAD_BYTES),
            EmuKind::Unknown => None,
        }
    }
}

/// `name` below `dir`, found whatever its letter case (FAT is case-insensitive).
fn find_child(fs: &dyn SourceFs, dir: &str, name: &str) -> Option<FsEntry> {
    fs.list(dir)
        .ok()?
        .into_iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
}

/// The path as stored on the card for a path typed in any letter case, when it exists.
fn resolve(fs: &dyn SourceFs, path: &str) -> Option<String> {
    let mut stored = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        let found = find_child(fs, &stored, part)?;
        if !stored.is_empty() {
            stored.push('/');
        }
        stored.push_str(&found.name);
    }
    Some(stored)
}

fn join(base: &str, name: &str) -> String {
    if base.is_empty() {
        name.to_string()
    } else {
        format!("{base}/{name}")
    }
}

fn clean_ini_path(value: &str) -> String {
    value.replace('\\', "/").trim_matches('/').to_string()
}

/// Finds the active emuMMC from `emuMMC/emummc.ini` and reads what the card itself tells about it.
fn detect_emummc(
    fs: &dyn SourceFs,
    partition_bytes: Option<u64>,
    notes: &mut Vec<String>,
) -> Option<EmummcFacts> {
    let root_name = find_child(fs, "", "emuMMC").filter(|e| e.is_dir)?.name;
    let ini_entry = find_child(fs, &root_name, "emummc.ini").filter(|e| !e.is_dir)?;
    let text = fs
        .read_file(&join(&root_name, &ini_entry.name), 64 * 1024)
        .ok()?;
    let ini = SwitchIni::from_text(PathBuf::new(), &String::from_utf8_lossy(&text)).ok()?;
    let value = |key: &str| {
        ini.get_value("emummc", key)
            .map(|e| e.value.trim().to_string())
    };
    let enabled = value("enabled").as_deref() == Some("1");
    let sector = value("sector").and_then(|s| {
        u64::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
    });
    let folder_typed = value("path")
        .map(|p| clean_ini_path(&p))
        .unwrap_or_default();
    let folder = resolve(fs, &folder_typed);
    let Some(folder) = folder.filter(|f| !f.is_empty()) else {
        notes.push(
            "emummc.ini points at a folder that is not on the card: the emuMMC is not counted."
                .to_string(),
        );
        return None;
    };
    let entries = fs.list(&folder).unwrap_or_default();
    let has_raw_marker = entries
        .iter()
        .any(|e| !e.is_dir && e.name.eq_ignore_ascii_case("raw_based"));
    let emmc_dir = entries
        .iter()
        .find(|e| e.is_dir && e.name.eq_ignore_ascii_case("eMMC"))
        .map(|e| e.name.clone());
    let kind = if has_raw_marker {
        EmuKind::Partition
    } else if emmc_dir.is_some() {
        EmuKind::File
    } else if sector.is_some_and(|s| s != 0) {
        EmuKind::Partition
    } else {
        EmuKind::Unknown
    };
    let mut facts = EmummcFacts {
        folder: folder.clone(),
        kind,
        enabled,
        sector,
        nintendo_folder: None,
        file_parts: Vec::new(),
        boot0: None,
        boot1: None,
        first_part: None,
        partition_bytes: None,
        other_folders: Vec::new(),
    };
    if kind == EmuKind::Partition {
        facts.partition_bytes = partition_bytes;
        if partition_bytes.is_none() {
            notes.push(
                "The emuMMC is on a separate partition and the size of that partition is not known from a folder: give the card (card:LABEL) or its disk image."
                    .to_string(),
            );
        }
    }
    if kind == EmuKind::File {
        for e in &entries {
            if !e.is_dir && e.name.eq_ignore_ascii_case("boot0") {
                facts.boot0 = Some(e.size);
            }
            if !e.is_dir && e.name.eq_ignore_ascii_case("boot1") {
                facts.boot1 = Some(e.size);
            }
        }
        if let Some(dir) = &emmc_dir {
            let mut parts: Vec<FsEntry> = fs
                .list(&join(&folder, dir))
                .unwrap_or_default()
                .into_iter()
                .filter(|e| !e.is_dir && e.name.chars().all(|c| c.is_ascii_digit()))
                .collect();
            parts.sort_by(|a, b| a.name.cmp(&b.name));
            facts.first_part = parts.first().map(|p| join(&join(&folder, dir), &p.name));
            facts.file_parts = parts.iter().map(|p| p.size).collect();
        }
    }
    // The folder the console's SD files of this emuMMC live in.
    let nintendo_typed = value("nintendo_path")
        .map(|p| clean_ini_path(&p))
        .unwrap_or_else(|| format!("{folder}/Nintendo"));
    facts.nintendo_folder = resolve(fs, &nintendo_typed).filter(|p| fs.list(p).is_ok());
    // Other emuMMC folders next to the active one.
    let active = folder.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    if let Ok(children) = fs.list(&root_name) {
        facts.other_folders = children
            .into_iter()
            .filter(|e| e.is_dir && e.name.to_ascii_lowercase() != active)
            .map(|e| join(&root_name, &e.name))
            .collect();
    }
    Some(facts)
}

#[derive(Debug, Clone)]
pub struct ConsoleGame {
    pub application_id: String,
    pub name: Option<String>,
    /// Bytes the game's records list on the console storage.
    pub bytes: u64,
    pub has_update: bool,
    pub dlc_count: usize,
}

#[derive(Debug, Clone)]
pub struct SdGame {
    pub application_id: String,
    pub name: Option<String>,
    /// Bytes the console's records list for the content stored on the memory card.
    pub logical_bytes: u64,
    pub content_ids: Vec<String>,
    pub has_update: bool,
    pub dlc_count: usize,
    /// What the game's files really take on the card (found by content id in the walk).
    pub physical: Tally,
    pub files_found: usize,
}

/// What the console's own records say, read with the keys (None of it is needed for sizes).
#[derive(Debug, Clone, Default)]
pub struct Insight {
    pub firmware: Option<String>,
    pub console_games: Vec<ConsoleGame>,
    pub sd_games: Vec<SdGame>,
    /// Number and total size of the save files on the console storage.
    pub saves: Option<(u64, u64)>,
    pub available: bool,
    pub notes: Vec<String>,
}

fn plausible(size: u64) -> u64 {
    if size > MAX_PLAUSIBLE_CONTENT {
        0
    } else {
        size
    }
}

/// Where the emuMMC's NAND is read from, as `(path, offset of the GPP)`: the card's device and `emummc_gpp_offset(sector)` for an emuMMC on its own
/// partition; for files, the first part file, which opens as the whole logical device (BOOT0, BOOT1, then the GPP), so the GPP starts 8 MiB in.
/// (A real card's part `00` begins with the 512 zero bytes of the GPP's first sector, and its GPT header sits 512 bytes after that: the first
/// part is NOT a device of its own, and reading it at offset 0 finds no GPT.) The error is the plain note the screen shows.
fn nand_source(opened: &Opened, emu: &EmummcFacts) -> Result<(PathBuf, u64), String> {
    match emu.kind {
        EmuKind::Partition => {
            let (Some(device), Some(sector)) = (&opened.raw_device, emu.sector) else {
                return Err(
                    "The emuMMC is on a separate partition, which a folder cannot show: give the card (card:LABEL) or its disk image to list what is inside."
                        .to_string(),
                );
            };
            Ok((device.clone(), nand::emummc_gpp_offset(sector)))
        }
        EmuKind::File => {
            let Some(host) = emu
                .first_part
                .as_deref()
                .and_then(|p| opened.fs.host_path(p))
            else {
                return Err(
                    "The emuMMC files are inside a disk image, so the games inside them are not listed (their total size is exact)."
                        .to_string(),
                );
            };
            Ok((host, super::nandstore::GPP_OFFSET))
        }
        EmuKind::Unknown => Err(String::new()),
    }
}

/// Reads the firmware, the games and the saves inside the emuMMC. Every failure becomes a note.
fn read_insight(
    opened: &Opened,
    emu: &EmummcFacts,
    keys: Option<&Path>,
    registered: &HashMap<String, Tally>,
) -> Insight {
    let mut out = Insight::default();
    let Some(keys_path) = keys else {
        out.notes.push(
            "The console keys were not found, so the games and saves inside the emuMMC are not listed (its size is exact). Put prod.keys in keys/ or in ~/.switch/."
                .to_string(),
        );
        return out;
    };
    let keys = match nand::Keys::load(keys_path) {
        Ok(k) => k,
        Err(error) => {
            out.notes
                .push(format!("The console keys could not be read: {error:#}"));
            return out;
        }
    };
    let (image, base) = match nand_source(opened, emu) {
        Ok(found) => found,
        Err(note) => {
            if !note.is_empty() {
                out.notes.push(note);
            }
            return out;
        }
    };
    match nand::SplitImage::open(&image)
        .and_then(|source| nand::read_firmware(source, base, &keys, "clone plan"))
    {
        Ok(report) => out.firmware = report.version.map(|v| v.as_triplet()),
        Err(error) => out
            .notes
            .push(format!("The firmware version could not be read: {error:#}")),
    }
    let options = titleinfo::InstalledOptions {
        image: &image,
        base_offset: base,
        keys: &keys,
        sd_root: opened.sd_root.as_deref(),
        sd_access: None,
        only: None,
        cache: None,
        on_event: None,
    };
    match titleinfo::installed_inventory_and_info(&options) {
        Ok((inventory, infos)) => {
            out.available = true;
            let names: HashMap<&str, &titleinfo::TitleInfo> = infos
                .iter()
                .map(|i| (i.application_id.as_str(), i))
                .collect();
            for app in &inventory.apps {
                let name = names
                    .get(app.application_id.as_str())
                    .map(|i| i.name.clone())
                    .filter(|n| !n.is_empty());
                let (mut nand_bytes, mut sd_bytes) = (0u64, 0u64);
                let mut content_ids = Vec::new();
                for record in &app.records {
                    let bytes: u64 = record.contents.iter().map(|c| plausible(c.size)).sum();
                    if record.storage == "sd card" {
                        sd_bytes += bytes;
                        content_ids
                            .extend(record.contents.iter().map(|c| c.content_id.to_lowercase()));
                    } else {
                        nand_bytes += bytes;
                    }
                }
                let has_update = app.records.iter().any(|r| r.kind == "patch");
                let dlc_count = app.records.iter().filter(|r| r.kind == "add-on").count();
                if nand_bytes > 0 {
                    out.console_games.push(ConsoleGame {
                        application_id: app.application_id.clone(),
                        name: name.clone(),
                        bytes: nand_bytes,
                        has_update,
                        dlc_count,
                    });
                }
                if !content_ids.is_empty() {
                    let mut physical = Tally::default();
                    let mut found = 0;
                    for id in &content_ids {
                        if let Some(t) = registered.get(id) {
                            physical.add(t);
                            found += 1;
                        }
                    }
                    out.sd_games.push(SdGame {
                        application_id: app.application_id.clone(),
                        name,
                        logical_bytes: sd_bytes,
                        content_ids,
                        has_update,
                        dlc_count,
                        physical,
                        files_found: found,
                    });
                }
            }
        }
        Err(error) => out.notes.push(format!(
            "The games inside the emuMMC could not be listed: {error:#}"
        )),
    }
    match nand::SplitImage::open(&image)
        .and_then(|source| nand::partition_folder_sizes(source, base, &keys, "USER", "save"))
    {
        Ok(list) => {
            let files: Vec<&(String, bool, u64)> = list.iter().filter(|e| !e.1).collect();
            out.saves = Some((files.len() as u64, files.iter().map(|e| e.2).sum()));
        }
        Err(error) => out
            .notes
            .push(format!("The save files could not be sized: {error:#}")),
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The scan

#[derive(Debug, Clone)]
pub struct Frame {
    /// The folder as stored on the card.
    pub path: String,
    pub cat: Cat,
    pub depth: usize,
    pub tally: Tally,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Oversize {
    pub path: String,
    pub bytes: u64,
    pub cat: Cat,
    /// A game content file the console itself stores in chunks on FAT32: it can be split.
    pub splittable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Counters {
    pub apps: u64,
    pub overlays: u64,
    pub sysmodules: u64,
    pub game_mods: u64,
}

/// Everything the planner needs to know about the source.
pub struct SourceScan {
    pub kind: SourceKind,
    pub label: Option<String>,
    pub path: Option<String>,
    pub model: Option<String>,
    pub size_bytes: Option<u64>,
    pub is_main_card: bool,
    pub partitions: Vec<PartInfo>,
    pub device: Option<String>,
    pub mounts: Vec<String>,
    pub cats: BTreeMap<Cat, Tally>,
    /// Files of a category that do not sit in a folder of that category (for example the `.ini`
    /// files in `bootloader/`).
    pub loose: BTreeMap<Cat, Tally>,
    pub frames: Vec<Frame>,
    pub frames_truncated: bool,
    /// Game content files below `Contents/registered`, by content id.
    pub registered: HashMap<String, Tally>,
    /// Totals under each watched (skipped) folder, per category.
    pub watched: BTreeMap<String, BTreeMap<Cat, Tally>>,
    pub oversize: Vec<Oversize>,
    pub oversize_total: u64,
    pub files: u64,
    pub dirs: u64,
    pub unreadable_dirs: u64,
    pub elapsed_ms: u64,
    pub counters: Counters,
    pub emummc: Option<EmummcFacts>,
    /// The folder of the games on the memory card.
    pub games_folder: Option<String>,
    pub insight: Insight,
    pub notes: Vec<String>,
}

pub struct ScanOptions {
    pub source: String,
    pub main_label: String,
    pub keys: Option<PathBuf>,
    /// Folders the person leaves out, normalised (see `normalize_rel`): their totals are kept apart.
    pub watch: Vec<String>,
}

/// A path typed by the person, as the lower-case `a/b/c` the walk compares with.
pub fn normalize_rel(path: &str) -> Result<String, String> {
    let unified = path.replace('\\', "/");
    let parts: Vec<&str> = unified.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("an empty folder name".to_string());
    }
    if parts.iter().any(|p| *p == ".." || *p == ".") {
        return Err(format!(
            "{path}: folder names with . or .. are not accepted"
        ));
    }
    Ok(parts.join("/").to_lowercase())
}

fn lfn_entries(name: &str) -> u64 {
    1 + (name.encode_utf16().count() as u64).div_ceil(13)
}

fn dir_entry_bytes(entries: &[FsEntry]) -> u64 {
    64 + entries
        .iter()
        .map(|e| 32 * lfn_entries(&e.name))
        .sum::<u64>()
}

fn static_rules() -> &'static [(&'static str, Cat)] {
    &[
        ("atmosphere", Cat::Homebrew),
        ("atmosphere/config", Cat::Settings),
        ("atmosphere/hosts", Cat::Settings),
        ("bootloader", Cat::Homebrew),
        ("bootloader/ini", Cat::Settings),
        ("switch", Cat::Homebrew),
        ("switch/checkpoint/saves", Cat::Saves),
        ("switch/checkpoint/extdata", Cat::Saves),
        ("switch/edizon/saves", Cat::Saves),
        ("config", Cat::Settings),
        ("sept", Cat::Homebrew),
        ("firmware", Cat::Homebrew),
        ("themes", Cat::Homebrew),
        ("tegraexplorer", Cat::Homebrew),
        ("payloads", Cat::Homebrew),
        ("jksv", Cat::Saves),
        ("checkpoint", Cat::Saves),
        ("edizon", Cat::Saves),
        ("backup", Cat::Saves),
        ("nintendo/album", Cat::Captures),
    ]
}

/// The category a file belongs to, from the folder it sits in (and, for the few loose files the
/// boot chain needs, its place in the card's root or in `bootloader/`).
fn file_category(dir_lower: &str, name_lower: &str, dir_cat: Cat) -> Cat {
    if dir_lower == "bootloader" && name_lower.ends_with(".ini") {
        return Cat::Settings;
    }
    if dir_lower.is_empty() {
        if name_lower.ends_with(".ini") {
            return Cat::Settings;
        }
        if name_lower.ends_with(".bin") || name_lower.ends_with(".dat") {
            return Cat::Homebrew;
        }
        return Cat::Other;
    }
    dir_cat
}

/// `.../Contents/registered/XXXXXXXX`: the folder that holds a game's content files.
fn is_registered_bucket(dir_lower: &str) -> bool {
    let mut parts = dir_lower.rsplit('/');
    let bucket = parts.next().unwrap_or("");
    parts.next() == Some("registered")
        && parts.next() == Some("contents")
        && bucket.len() == 8
        && bucket.chars().all(|c| c.is_ascii_hexdigit())
}

struct Walker<'a> {
    fs: &'a dyn SourceFs,
    rules: HashMap<String, Cat>,
    watch: Vec<String>,
    active_watch: Vec<usize>,
    stack: Vec<usize>,
    scan: SourceScan,
    progress: &'a dyn Progress,
    seen: u64,
    last_report: Instant,
}

impl Walker<'_> {
    fn tick(&mut self) -> ApiResult<()> {
        self.seen += 1;
        if self.seen.is_multiple_of(CHECK_EVERY) {
            if self.progress.is_cancelled() {
                return Err(ApiError::new(
                    ErrorCode::Cancelled,
                    "cancelled by the caller",
                ));
            }
            if self.last_report.elapsed() >= REPORT_EVERY {
                self.last_report = Instant::now();
                self.progress.report(&ProgressEvent {
                    operation: "clone_plan".into(),
                    stage: "scan".into(),
                    message: format!("reading the card: {} files so far", self.scan.files),
                    done: Some(self.scan.files),
                    total: None,
                    ..Default::default()
                });
            }
        }
        Ok(())
    }

    /// Adds a tally to the category, the open frames of that category, the loose list and the
    /// watched folders in force.
    fn account(&mut self, cat: Cat, tally: &Tally) {
        self.scan.cats.entry(cat).or_default().add(tally);
        for index in &self.stack {
            let frame = &mut self.scan.frames[*index];
            if frame.cat == cat {
                frame.tally.add(tally);
            }
        }
        let in_frame = self
            .stack
            .last()
            .is_some_and(|last| self.scan.frames[*last].cat == cat);
        if !in_frame {
            self.scan.loose.entry(cat).or_default().add(tally);
        }
        for index in &self.active_watch {
            self.scan
                .watched
                .entry(self.watch[*index].clone())
                .or_default()
                .entry(cat)
                .or_default()
                .add(tally);
        }
    }

    fn walk_dir(&mut self, rel: &str, rel_lower: &str, cat: Cat, depth: usize) -> ApiResult<Tally> {
        let entries = match self.fs.list(rel) {
            Ok(entries) => entries,
            Err(_) => {
                self.scan.unreadable_dirs += 1;
                return Ok(Tally::default());
            }
        };
        let mut own = Tally::default();
        if depth > 0 {
            own.add_dir(dir_entry_bytes(&entries));
            self.scan.dirs += 1;
        }
        // Frames near the top of the card, to list the biggest folders.
        let framed = depth > 0 && depth <= MAX_FRAME_DEPTH && self.scan.frames.len() < MAX_FRAMES;
        if depth > 0 && depth <= MAX_FRAME_DEPTH && !framed {
            self.scan.frames_truncated = true;
        }
        if framed {
            self.scan.frames.push(Frame {
                path: rel.to_string(),
                cat,
                depth,
                tally: Tally::default(),
                parent: self.stack.last().copied(),
            });
            self.stack.push(self.scan.frames.len() - 1);
        }
        let watch_here = self.watch.iter().position(|w| w == rel_lower);
        if let Some(index) = watch_here {
            self.active_watch.push(index);
        }
        if depth > 0 {
            self.account(cat, &own);
        }
        // Atmosphere's per-title folders: system modules and mods.
        if rel_lower.rsplit_once('/').map(|(p, _)| p) == Some("atmosphere/contents") {
            if entries
                .iter()
                .any(|e| !e.is_dir && e.name.eq_ignore_ascii_case("exefs.nsp"))
            {
                self.scan.counters.sysmodules += 1;
            } else if entries.iter().any(|e| {
                e.is_dir
                    && (e.name.eq_ignore_ascii_case("romfs")
                        || e.name.eq_ignore_ascii_case("exefs"))
            }) {
                self.scan.counters.game_mods += 1;
            }
        }
        let bucket = is_registered_bucket(rel_lower);
        let mut sub = own;
        let mut result = Ok(());
        for entry in &entries {
            if let Err(error) = self.tick() {
                result = Err(error);
                break;
            }
            let name_lower = entry.name.to_lowercase();
            let child_rel = join(rel, &entry.name);
            let child_lower = join(rel_lower, &name_lower);
            if entry.is_dir {
                let child_cat = self
                    .rules
                    .get(&child_lower)
                    .copied()
                    .unwrap_or(if depth == 0 { Cat::Other } else { cat });
                match self.walk_dir(&child_rel, &child_lower, child_cat, depth + 1) {
                    Ok(t) => {
                        if bucket
                            && let Some(id) = name_lower.strip_suffix(".nca")
                            && self.scan.registered.len() < MAX_REGISTERED
                        {
                            self.scan.registered.insert(id.to_string(), t.clone());
                        }
                        sub.add(&t);
                    }
                    Err(error) => {
                        result = Err(error);
                        break;
                    }
                }
            } else {
                let fcat = file_category(rel_lower, &name_lower, cat);
                let mut t = Tally::default();
                t.add_file(entry.size);
                let watch_file = self.watch.iter().position(|w| *w == child_lower);
                if let Some(index) = watch_file {
                    self.active_watch.push(index);
                }
                self.account(fcat, &t);
                if watch_file.is_some() {
                    self.active_watch.pop();
                }
                self.scan.files += 1;
                if entry.size > FAT32_MAX_FILE {
                    self.scan.oversize_total += 1;
                    if self.scan.oversize.len() < MAX_OVERSIZE {
                        self.scan.oversize.push(Oversize {
                            path: child_rel.clone(),
                            bytes: entry.size,
                            cat: fcat,
                            splittable: bucket && name_lower.ends_with(".nca"),
                        });
                    }
                }
                if fcat == Cat::Homebrew {
                    if name_lower.ends_with(".nro") {
                        self.scan.counters.apps += 1;
                    } else if name_lower.ends_with(".ovl") {
                        self.scan.counters.overlays += 1;
                    }
                }
                if bucket
                    && let Some(id) = name_lower.strip_suffix(".nca")
                    && self.scan.registered.len() < MAX_REGISTERED
                {
                    self.scan.registered.insert(id.to_string(), t.clone());
                }
                sub.add(&t);
            }
        }
        if watch_here.is_some() {
            self.active_watch.pop();
        }
        if framed {
            self.stack.pop();
        }
        result.map(|_| sub)
    }
}

fn report(progress: &dyn Progress, stage: &str, message: &str) -> ApiResult<()> {
    if progress.is_cancelled() {
        return Err(ApiError::new(
            ErrorCode::Cancelled,
            "cancelled by the caller",
        ));
    }
    progress.report(&ProgressEvent {
        operation: "clone_plan".into(),
        stage: stage.into(),
        message: message.into(),
        done: None,
        total: None,
        ..Default::default()
    });
    Ok(())
}

/// Opens the source and reads it once, top to bottom. Read-only.
pub fn scan_source(options: &ScanOptions, progress: &dyn Progress) -> ApiResult<SourceScan> {
    report(progress, "open", "opening the source card")?;
    let opened = open_source(&options.source, &options.main_label)?;
    scan_opened(opened, options, progress)
}

/// The walk over an already opened source.
pub fn scan_opened(
    opened: Opened,
    options: &ScanOptions,
    progress: &dyn Progress,
) -> ApiResult<SourceScan> {
    let started = Instant::now();
    report(progress, "emummc", "looking for the emuMMC")?;
    let mut notes = opened.notes.clone();
    let emu = detect_emummc(
        opened.fs.as_ref(),
        opened.emummc_partition_bytes,
        &mut notes,
    );
    let mut rules: HashMap<String, Cat> = static_rules()
        .iter()
        .map(|(p, c)| ((*p).to_string(), *c))
        .collect();
    let games_folder: Option<String>;
    match &emu {
        Some(e) => {
            let root = e.folder.rsplit_once('/').map(|(r, _)| r).unwrap_or("");
            rules.insert(root.to_lowercase(), Cat::Emummc);
            for other in &e.other_folders {
                rules.insert(other.to_lowercase(), Cat::Other);
            }
            // The active folder stays part of the emuMMC even when another is listed with it.
            rules.insert(e.folder.to_lowercase(), Cat::Emummc);
            if e.enabled
                && let Some(n) = &e.nintendo_folder
            {
                rules.insert(n.to_lowercase(), Cat::Games);
                rules.insert(join(&n.to_lowercase(), "album"), Cat::Captures);
                games_folder = Some(n.clone());
                if !n.eq_ignore_ascii_case("nintendo") {
                    rules.insert("nintendo".to_string(), Cat::SysnandSd);
                }
            } else {
                rules.insert("nintendo".to_string(), Cat::Games);
                games_folder = find_child(opened.fs.as_ref(), "", "Nintendo")
                    .filter(|c| c.is_dir)
                    .map(|c| c.name);
            }
        }
        None => {
            rules.insert("nintendo".to_string(), Cat::Games);
            games_folder = find_child(opened.fs.as_ref(), "", "Nintendo")
                .filter(|c| c.is_dir)
                .map(|c| c.name);
        }
    }
    if let Some(e) = &emu
        && !e.enabled
    {
        notes.push(
            "emummc.ini has the emuMMC switched off, so the console starts from its own storage and the games on the memory card are the ones in the Nintendo folder."
                .to_string(),
        );
    }
    let scan = SourceScan {
        kind: opened.kind,
        label: opened.label.clone(),
        path: opened.path.as_ref().map(|p| p.display().to_string()),
        model: opened.model.clone(),
        size_bytes: opened.size_bytes,
        is_main_card: opened.is_main_card,
        partitions: opened.partitions.clone(),
        device: opened.device.clone(),
        mounts: opened.mounts.clone(),
        cats: BTreeMap::new(),
        loose: BTreeMap::new(),
        frames: Vec::new(),
        frames_truncated: false,
        registered: HashMap::new(),
        watched: BTreeMap::new(),
        oversize: Vec::new(),
        oversize_total: 0,
        files: 0,
        dirs: 0,
        unreadable_dirs: 0,
        elapsed_ms: 0,
        counters: Counters::default(),
        emummc: emu.clone(),
        games_folder,
        insight: Insight::default(),
        notes,
    };
    report(progress, "scan", "reading the card")?;
    let mut walker = Walker {
        fs: opened.fs.as_ref(),
        rules,
        watch: options.watch.clone(),
        active_watch: Vec::new(),
        stack: Vec::new(),
        scan,
        progress,
        seen: 0,
        last_report: Instant::now(),
    };
    walker.walk_dir("", "", Cat::Other, 0)?;
    let mut scan = walker.scan;
    if let Some(e) = &emu {
        report(progress, "console", "reading the console storage")?;
        scan.insight = read_insight(&opened, e, options.keys.as_deref(), &scan.registered);
        let notes: Vec<String> = scan.insight.notes.clone();
        scan.notes.extend(notes);
    }
    scan.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(scan)
}

// ---------------------------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod fixtures {
    //! Fake cards for the tests: folders of the real layout, and disk images built with the FAT
    //! library. Sizes are small; large files are made sparse with `set_len`.
    use std::io::{Cursor, Write};
    use std::path::{Path, PathBuf};

    pub fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-clone-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Writes `size` bytes (a sparse file) at `rel` below `root`.
    pub fn put(root: &Path, rel: &str, size: u64) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(size).unwrap();
    }

    pub fn put_text(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub const GAME_A: &str = "0123456789abcdef0123456789abcdef";
    pub const GAME_B: &str = "fedcba9876543210fedcba9876543210";

    /// A card with a partition-based emuMMC: every kind of folder the scan knows.
    pub fn partition_card(root: &Path) {
        put_text(
            root,
            "emuMMC/emummc.ini",
            "[emummc]\nenabled=1\nsector=0x3a30000\npath=emuMMC/RAW1\nnintendo_path=emuMMC/RAW1/Nintendo_abcd\n",
        );
        put(root, "emuMMC/RAW1/raw_based", 4);
        // Games stored on the memory card: one folder-style content file in two parts, one plain file.
        put(
            root,
            &format!("emuMMC/RAW1/Nintendo_abcd/Contents/registered/AAAAAAAA/{GAME_A}.nca/00"),
            100_000,
        );
        put(
            root,
            &format!("emuMMC/RAW1/Nintendo_abcd/Contents/registered/AAAAAAAA/{GAME_A}.nca/01"),
            30_000,
        );
        put(
            root,
            &format!("emuMMC/RAW1/Nintendo_abcd/Contents/registered/BBBBBBBB/{GAME_B}.nca"),
            70_000,
        );
        put(
            root,
            "emuMMC/RAW1/Nintendo_abcd/save/8000000000000120",
            5_000,
        );
        put(
            root,
            "emuMMC/RAW1/Nintendo_abcd/Album/2024/01/shot1.jpg",
            11_000,
        );
        put(
            root,
            "emuMMC/RAW1/Nintendo_abcd/Album/2024/01/clip.mp4",
            50_000,
        );
        // The console's own storage content on the card (not the emuMMC's).
        put(
            root,
            "Nintendo/Contents/registered/CCCCCCCC/cccccccccccccccccccccccccccccccc.nca",
            9_000,
        );
        // Homebrew and system files.
        put(root, "atmosphere/package3", 3_000_000);
        put(root, "atmosphere/stratosphere.romfs", 400_000);
        put(
            root,
            "atmosphere/contents/420000000000000e/exefs.nsp",
            20_000,
        );
        put(
            root,
            "atmosphere/contents/420000000000000e/flags/boot2.flag",
            0,
        );
        put(
            root,
            "atmosphere/contents/0100000000010000/romfs/mod.bin",
            8_000,
        );
        put(root, "bootloader/update.bin", 200_000);
        put(root, "bootloader/payloads/fusee.bin", 150_000);
        put(root, "switch/appstore/appstore.nro", 900_000);
        put(root, "switch/.overlays/ovlmenu.ovl", 60_000);
        put(root, "sept/sept-primary.bin", 100_000);
        put(root, "payload.bin", 120_000);
        // Settings and configs.
        put(root, "atmosphere/config/system_settings.ini", 1_000);
        put(root, "atmosphere/hosts/default.txt", 500);
        put(root, "bootloader/hekate_ipl.ini", 700);
        put(root, "bootloader/ini/more.ini", 300);
        put(root, "config/sys-clk/config.ini", 2_000);
        put(root, "boot.ini", 100);
        // Saves and backups.
        put(root, "JKSV/Some Game/save1.bin", 600_000);
        put(
            root,
            "switch/Checkpoint/saves/0100 Game/2024/save.bin",
            200_000,
        );
        put(root, "backup/ABCDEF/PRODINFO.bin", 4_000_000);
        // Everything else.
        put(root, "roms/gba/game.gba", 8_000_000);
        put(root, "roms/snes/game.sfc", 2_000_000);
        put(root, "RetroArch/config.cfg", 3_000);
        put(root, "notes.txt", 42);
    }

    /// A card with a file-based emuMMC (boot0, boot1 and the NAND in two parts).
    pub fn file_card(root: &Path) {
        put_text(
            root,
            "emuMMC/emummc.ini",
            "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nnintendo_path=emuMMC/SD00/Nintendo_1234\n",
        );
        put(root, "emuMMC/SD00/file_based", 0);
        put(root, "emuMMC/SD00/boot0", 4 << 20);
        put(root, "emuMMC/SD00/boot1", 4 << 20);
        put(root, "emuMMC/SD00/eMMC/00", 4_000_000);
        put(root, "emuMMC/SD00/eMMC/01", 1_500_000);
        put(
            root,
            "emuMMC/SD00/Nintendo_1234/Contents/registered/AAAAAAAA/0123456789abcdef0123456789abcdef.nca",
            70_000,
        );
        put(root, "atmosphere/package3", 1_000_000);
        put(root, "bootloader/hekate_ipl.ini", 700);
        put(root, "switch/tool.nro", 100_000);
    }

    /// A FAT32 volume of `size` bytes holding the given `(path, content)` files.
    pub fn fat32_volume(size: usize, files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut disk = Cursor::new(vec![0u8; size]);
        fatfs::format_volume(
            &mut disk,
            fatfs::FormatVolumeOptions::new()
                .fat_type(fatfs::FatType::Fat32)
                .bytes_per_cluster(512),
        )
        .unwrap();
        {
            let fs = fatfs::FileSystem::new(&mut disk, fatfs::FsOptions::new()).unwrap();
            let root = fs.root_dir();
            for (path, content) in files {
                let mut dir = root.clone();
                let parts: Vec<&str> = path.split('/').collect();
                for part in &parts[..parts.len() - 1] {
                    dir = dir.create_dir(part).unwrap();
                }
                let mut file = dir.create_file(parts[parts.len() - 1]).unwrap();
                file.write_all(content).unwrap();
                file.flush().unwrap();
            }
        }
        disk.into_inner()
    }

    /// A disk image: MBR, a FAT32 partition at 1 MiB and, after it, an emuMMC partition (type 0xE0)
    /// of `emu_bytes` (left empty, so the file stays sparse).
    pub fn disk_image(path: &Path, fat: &[u8], emu_bytes: u64) {
        let start = 1u64 << 20;
        let emu_start = start + fat.len() as u64;
        let total = emu_start + emu_bytes;
        let file = std::fs::File::create(path).unwrap();
        file.set_len(total).unwrap();
        let mut mbr = [0u8; 512];
        let entry = |buf: &mut [u8], slot: usize, kind: u8, start: u64, len: u64| {
            let at = 446 + slot * 16;
            buf[at + 4] = kind;
            buf[at + 8..at + 12].copy_from_slice(&((start / 512) as u32).to_le_bytes());
            buf[at + 12..at + 16].copy_from_slice(&((len / 512) as u32).to_le_bytes());
        };
        entry(&mut mbr, 0, 0x0c, start, fat.len() as u64);
        if emu_bytes > 0 {
            entry(&mut mbr, 1, 0xe0, emu_start, emu_bytes);
        }
        mbr[510] = 0x55;
        mbr[511] = 0xaa;
        let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        use std::io::{Seek, SeekFrom};
        file.write_all(&mbr).unwrap();
        file.seek(SeekFrom::Start(start)).unwrap();
        file.write_all(fat).unwrap();
        file.flush().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::core::api::NoProgress;

    fn scan_folder(root: &Path, watch: &[&str]) -> SourceScan {
        let options = ScanOptions {
            source: root.display().to_string(),
            main_label: "SWITCH SD".into(),
            keys: None,
            watch: watch.iter().map(|w| w.to_string()).collect(),
        };
        scan_source(&options, &NoProgress).unwrap()
    }

    fn bytes(scan: &SourceScan, cat: Cat) -> u64 {
        scan.cats.get(&cat).map_or(0, |t| t.bytes)
    }

    #[test]
    fn every_category_is_found_by_the_role_of_its_folder() {
        let root = temp("categories");
        partition_card(&root);
        let scan = scan_folder(&root, &[]);
        // Games on the memory card: the emuMMC's Nintendo folder, less its Album.
        assert_eq!(bytes(&scan, Cat::Games), 100_000 + 30_000 + 70_000 + 5_000);
        assert_eq!(bytes(&scan, Cat::Captures), 11_000 + 50_000);
        // The console's own Nintendo folder is not the emuMMC's.
        assert_eq!(bytes(&scan, Cat::SysnandSd), 9_000);
        // The emuMMC folder itself: the partition marker only (the partition is raw).
        let ini_len = std::fs::metadata(root.join("emuMMC/emummc.ini"))
            .unwrap()
            .len();
        assert_eq!(bytes(&scan, Cat::Emummc), ini_len + 4);
        let homebrew = 3_000_000
            + 400_000
            + 20_000
            + 8_000
            + 200_000
            + 150_000
            + 900_000
            + 60_000
            + 100_000
            + 120_000;
        assert_eq!(bytes(&scan, Cat::Homebrew), homebrew);
        assert_eq!(
            bytes(&scan, Cat::Settings),
            1_000 + 500 + 700 + 300 + 2_000 + 100
        );
        assert_eq!(bytes(&scan, Cat::Saves), 600_000 + 200_000 + 4_000_000);
        assert_eq!(bytes(&scan, Cat::Other), 8_000_000 + 2_000_000 + 3_000 + 42);
        // Counters and the loose files of the settings (the .ini files beside the boot chain).
        assert_eq!(scan.counters.apps, 1);
        assert_eq!(scan.counters.overlays, 1);
        assert_eq!(scan.counters.sysmodules, 1);
        assert_eq!(scan.counters.game_mods, 1);
        let loose = &scan.loose[&Cat::Settings];
        assert_eq!(loose.bytes, 700 + 100);
        assert_eq!(
            scan.games_folder.as_deref(),
            Some("emuMMC/RAW1/Nintendo_abcd")
        );
        let emu = scan.emummc.as_ref().unwrap();
        assert_eq!(emu.kind, EmuKind::Partition);
        assert_eq!(emu.sector, Some(0x3a30000));
        assert!(
            emu.partition_bytes.is_none(),
            "a folder cannot show the partition"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// The Clone screen's "No GPT found" on the owner's real card: the emuMMC's first part must be read as the whole logical device, with the GPP 8 MiB in.
    #[test]
    fn the_clone_scan_reads_a_file_based_emummc_of_the_real_layout_at_the_gpp() {
        let root = temp("real-layout");
        crate::core::nandstore::tests::real_card_layout(&root);
        let opened = open_source(&root.display().to_string(), "SWITCH SD").unwrap();
        let mut notes = Vec::new();
        let emu = detect_emummc(opened.fs.as_ref(), None, &mut notes).unwrap();
        assert_eq!(emu.kind, EmuKind::File);
        assert_eq!(emu.file_parts.len(), 8);
        let (image, base) = nand_source(&opened, &emu).unwrap();
        assert_eq!(base, crate::core::nandstore::GPP_OFFSET);
        let mut source = nand::SplitImage::open(&image).unwrap();
        let partitions = nand::read_partitions(&mut source, base).unwrap();
        assert_eq!(partitions.len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn game_content_files_are_found_by_content_id_in_both_storage_forms() {
        let root = temp("registered");
        partition_card(&root);
        let scan = scan_folder(&root, &[]);
        let a = &scan.registered[GAME_A];
        assert_eq!((a.bytes, a.files, a.dirs), (130_000, 2, 1));
        let b = &scan.registered[GAME_B];
        assert_eq!((b.bytes, b.files, b.dirs), (70_000, 1, 0));
        // Allocation: whole clusters per part, and one cluster for the folder holding the parts.
        assert_eq!(a.alloc_files[4], 2 * 65536 + 65536);
        assert_eq!(a.alloc_dirs[4], 65536);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_based_emummc_is_sized_from_its_parts() {
        let root = temp("filebased");
        file_card(&root);
        let scan = scan_folder(&root, &[]);
        let emu = scan.emummc.as_ref().unwrap();
        assert_eq!(emu.kind, EmuKind::File);
        assert_eq!(emu.file_parts, vec![4_000_000, 1_500_000]);
        assert_eq!(emu.boot0, Some(4 << 20));
        assert_eq!(emu.gpp_bytes(), Some(5_500_000));
        assert_eq!(emu.raw_partition_bytes(), Some(5_500_000 + (24 << 20)));
        assert!(emu.first_part.as_deref().unwrap().ends_with("eMMC/00"));
        // The parts are in the emuMMC category, the Nintendo folder in the games.
        assert!(bytes(&scan, Cat::Emummc) >= 5_500_000 + 8 * 1024 * 1024);
        assert_eq!(bytes(&scan, Cat::Games), 70_000);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn another_emummc_folder_is_not_the_active_one() {
        let root = temp("otheremu");
        file_card(&root);
        put(&root, "emuMMC/SD01/eMMC/00", 1_000_000);
        let scan = scan_folder(&root, &[]);
        let emu = scan.emummc.as_ref().unwrap();
        assert_eq!(emu.other_folders, vec!["emuMMC/SD01".to_string()]);
        assert_eq!(bytes(&scan, Cat::Other), 1_000_000);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_without_an_emummc_has_its_nintendo_folder_as_the_games() {
        let root = temp("noemu");
        put(
            &root,
            "Nintendo/Contents/registered/AAAAAAAA/0123456789abcdef0123456789abcdef.nca",
            5_000,
        );
        put(&root, "Nintendo/Album/a.jpg", 100);
        put(&root, "atmosphere/package3", 10);
        let scan = scan_folder(&root, &[]);
        assert!(scan.emummc.is_none());
        assert_eq!(bytes(&scan, Cat::Games), 5_000);
        assert_eq!(bytes(&scan, Cat::Captures), 100);
        assert_eq!(bytes(&scan, Cat::SysnandSd), 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn watched_folders_are_totalled_per_category_and_oversize_files_are_listed() {
        let root = temp("watch");
        partition_card(&root);
        put(&root, "roms/big/huge.iso", FAT32_MAX_FILE + 1);
        let scan = scan_folder(&root, &["roms/gba", "ROMS/BIG".to_lowercase().as_str()]);
        let gba = &scan.watched["roms/gba"][&Cat::Other];
        assert_eq!(gba.bytes, 8_000_000);
        assert_eq!(
            scan.watched["roms/big"][&Cat::Other].bytes,
            FAT32_MAX_FILE + 1
        );
        assert_eq!(scan.oversize.len(), 1);
        assert_eq!(scan.oversize[0].path, "roms/big/huge.iso");
        assert!(!scan.oversize[0].splittable);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_biggest_folders_are_framed_by_category() {
        let root = temp("frames");
        partition_card(&root);
        let scan = scan_folder(&root, &[]);
        let frame = |path: &str, cat: Cat| {
            scan.frames
                .iter()
                .find(|f| f.path == path && f.cat == cat)
                .map(|f| f.tally.bytes)
        };
        assert_eq!(frame("roms", Cat::Other), Some(10_000_000));
        // atmosphere/config is its own settings folder, and is not part of the homebrew total.
        assert_eq!(frame("atmosphere/config", Cat::Settings), Some(1_000));
        let atmo = frame("atmosphere", Cat::Homebrew).unwrap();
        assert_eq!(atmo, 3_000_000 + 400_000 + 20_000 + 8_000);
        assert_eq!(frame("JKSV", Cat::Saves), Some(600_000));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_disk_image_is_read_through_its_fat32_partition_and_sizes_the_emummc_partition() {
        let dir = temp("image");
        let ini = "[emummc]\nenabled=1\nsector=0x8000\npath=emuMMC/RAW1\n";
        let fat = fat32_volume(
            40 << 20,
            &[
                ("emuMMC/emummc.ini", ini.as_bytes().to_vec()),
                ("emuMMC/RAW1/raw_based", vec![0, 0, 0, 0]),
                ("atmosphere/package3", vec![1u8; 5_000]),
                ("roms/a.bin", vec![2u8; 9_000]),
            ],
        );
        let image = dir.join("card.img");
        disk_image(&image, &fat, 30 << 20);
        let length = std::fs::metadata(&image).unwrap().len();
        let options = ScanOptions {
            source: image.display().to_string(),
            main_label: "SWITCH SD".into(),
            keys: None,
            watch: Vec::new(),
        };
        let scan = scan_source(&options, &NoProgress).unwrap();
        assert_eq!(scan.kind, SourceKind::Image);
        assert_eq!(bytes(&scan, Cat::Homebrew), 5_000);
        assert_eq!(bytes(&scan, Cat::Other), 9_000);
        assert_eq!(bytes(&scan, Cat::Emummc), ini.len() as u64 + 4);
        let emu = scan.emummc.as_ref().unwrap();
        assert_eq!(emu.kind, EmuKind::Partition);
        assert_eq!(emu.partition_bytes, Some(30 << 20));
        assert_eq!(emu.raw_partition_bytes(), Some(30 << 20));
        assert_eq!(scan.size_bytes, Some(length));
        // The image was only read: its length is unchanged and the window refuses every write.
        assert_eq!(std::fs::metadata(&image).unwrap().len(), length);
        let mut window = ReadOnlyWindow::new(File::open(&image).unwrap(), 0, 512);
        assert!(window.write(&[1]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sources_that_are_not_cards_images_or_folders_are_refused_plainly() {
        let dir = temp("refuse");
        assert_eq!(
            open_source("", "SWITCH SD").err().map(|e| e.code),
            Some(ErrorCode::InvalidArgument)
        );
        assert_eq!(
            open_source(&dir.join("nope").display().to_string(), "SWITCH SD")
                .err()
                .map(|e| e.code),
            Some(ErrorCode::NotFound)
        );
        // A file that is not a disk image.
        let junk = dir.join("junk.bin");
        std::fs::write(&junk, vec![3u8; 2048]).unwrap();
        assert_eq!(
            open_source(&junk.display().to_string(), "SWITCH SD")
                .err()
                .map(|e| e.code),
            Some(ErrorCode::Refused)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scanning_honours_cancellation() {
        struct Stop;
        impl Progress for Stop {
            fn report(&self, _event: &ProgressEvent) {}
            fn is_cancelled(&self) -> bool {
                true
            }
        }
        let root = temp("cancel");
        partition_card(&root);
        let options = ScanOptions {
            source: root.display().to_string(),
            main_label: "SWITCH SD".into(),
            keys: None,
            watch: Vec::new(),
        };
        let error = scan_source(&options, &Stop).err().unwrap();
        assert_eq!(error.code, ErrorCode::Cancelled);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_scan_changes_nothing_on_the_source() {
        fn digest(root: &Path) -> Vec<(String, u64)> {
            let mut out = Vec::new();
            let mut stack = vec![root.to_path_buf()];
            while let Some(dir) = stack.pop() {
                for e in std::fs::read_dir(&dir).unwrap().flatten() {
                    let meta = e.metadata().unwrap();
                    let rel = e.path().strip_prefix(root).unwrap().display().to_string();
                    if meta.is_dir() {
                        stack.push(e.path());
                    }
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos() as u64);
                    out.push((format!("{rel}:{}", meta.len()), mtime));
                }
            }
            out.sort();
            out
        }
        let root = temp("readonly");
        partition_card(&root);
        let before = digest(&root);
        let _ = scan_folder(&root, &["roms"]);
        assert_eq!(before, digest(&root));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn normalised_paths_are_lower_case_and_reject_dots() {
        assert_eq!(normalize_rel("\\ROMs/GBA/").unwrap(), "roms/gba");
        assert!(normalize_rel("").is_err());
        assert!(normalize_rel("a/../b").is_err());
    }

    #[test]
    fn the_mbr_is_parsed_and_a_bare_boot_sector_is_recognised() {
        let mut sector = [0u8; 512];
        sector[510] = 0x55;
        sector[511] = 0xaa;
        sector[446 + 4] = 0x0c;
        sector[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
        sector[446 + 12..446 + 16].copy_from_slice(&4096u32.to_le_bytes());
        let parts = parse_mbr(&sector).unwrap();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].is_fat32() && !parts[0].is_emummc());
        assert_eq!(parts[0].size_bytes(), 4096 * 512);
        assert!(parse_mbr(&[0u8; 512]).is_none());
        let mut boot = [0u8; 512];
        boot[510] = 0x55;
        boot[511] = 0xaa;
        boot[82..87].copy_from_slice(b"FAT32");
        assert!(is_fat32_boot_sector(&boot));
    }

    #[test]
    fn tallies_count_whole_clusters_and_directory_entries() {
        let mut t = Tally::default();
        t.add_file(1);
        t.add_file(65_536);
        t.add_file(0);
        assert_eq!((t.bytes, t.files), (65_537, 3));
        assert_eq!(t.alloc_files[4], 65_536 + 65_536);
        assert_eq!(t.alloc_files[0], 4096 + 65_536);
        t.add_dir(10);
        assert_eq!(t.alloc_dirs[0], 4096);
        let mut u = t.clone();
        u.sub(&t);
        assert!(u.is_empty());
        assert_eq!(u.alloc(0), 0);
    }
}
