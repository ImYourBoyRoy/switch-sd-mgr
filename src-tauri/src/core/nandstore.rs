// ./src-tauri/src/core/nandstore.rs
//! Where an emuMMC's NAND bytes live, behind one small interface: a raw partition on the card, a set of split part files on the card's FAT
//! partition (Hekate's file-based emuMMC), a single image file, and (read only) a per-partition backup set.
//! Operational Notes: every reader in `nand.rs` (GPT, BIS, FAT of SYSTEM and USER, firmware version, content database) takes a `Read + Seek` and a
//! `base` offset of the GPP. A `NandStore` is the logical device those readers are written for: byte 0 is the first byte of BOOT0, BOOT1 follows,
//! then the GPP at `gpp_offset()`. For a partition-based emuMMC that is the card's device itself; for a file-based one it is BOOT0, BOOT1 and the
//! numbered part files joined in order, which is exactly the layout of a partition-based emuMMC at sector 0 (`GPP_OFFSET`, 8 MiB). So the
//! firmware, install and move code that already works on `(image, base)` works on a file-based card unchanged.
//!
//! The segment rule (learned from a real card, `docs/FORMATS.md`): the numbered parts are one GPP stream cut into equal segments. The segment
//! size is the length of part `00` and is never assumed (Hekate writes 0xFE000000 bytes, other tools differ). Every part but the last must be
//! exactly that long, the last may be shorter but not empty, the numbers must run from `00` without a gap, and BOOT0 and BOOT1 must be 4 MiB each.
//! A set that breaks any of this is refused with the exact reason; nothing is guessed.
//!
//! Writing a file-based emuMMC patches the part files in place through the card's normal mount. The files are already allocated, so a write of
//! the same bytes never changes the file allocation; `write_at` refuses anything past the end of a file (it could never grow one) and `sync`
//! checks that no file changed size. Who may write, and the undo file, are `core::filebased`'s business; this module only moves bytes.
use super::deltaapply::{DeviceReader, DeviceWriter, read_exact_at, write_all_at};
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

/// BOOT0 and BOOT1 are 4 MiB each.
pub const BOOT_REGION_BYTES: u64 = 4 << 20;
/// Where the GPP starts in a file-based emuMMC's logical device (and in a partition-based one at sector 0): after BOOT0 and BOOT1.
pub const GPP_OFFSET: u64 = 2 * BOOT_REGION_BYTES;
/// A partition-based emuMMC image starts with 16 MiB that hold nothing the console reads; BOOT0 follows.
pub const IMAGE_RESERVED_BYTES: u64 = 16 << 20;
const SECTOR: u64 = 512;

// ---------------------------------------------------------------------------------------------
// The interface

/// Which kind of storage holds the NAND.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NandKind {
    /// A raw partition (type 0xE0) on the card, read as the card's own device.
    RawPartition,
    /// BOOT0, BOOT1 and numbered part files on the card's FAT partition.
    SplitFiles,
    /// One image file (a copy of an emuMMC, or of its partition).
    ImageFile,
    /// A per-partition backup set (BOOT0, BOOT1 and one file per GPT partition), read only.
    PartitionSet,
}

impl NandKind {
    /// The word the JSON carries for the card's layout: `partition`, `files`, `image` or `backup_set`.
    pub fn layout_code(self) -> &'static str {
        match self {
            Self::RawPartition => "partition",
            Self::SplitFiles => "files",
            Self::ImageFile => "image",
            Self::PartitionSet => "backup_set",
        }
    }
}

fn read_only() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "this NAND storage is read-only here",
    )
}

/// The logical device an emuMMC's NAND is read (and, for files and images, patched) through.
pub trait NandStore: Send {
    fn kind(&self) -> NandKind;
    /// Length of the logical device (BOOT0, BOOT1 and the GPP for the file-based and backup-set layouts).
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Offset of the GPP in the logical device: what every `nand.rs` reader takes as `base`.
    fn gpp_offset(&self) -> u64;
    /// Fills `buf` exactly from `offset`; reading past the end is an error.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Writes `data` at `offset`. Read-only storage refuses; a writable one never grows.
    fn write_at(&self, _offset: u64, _data: &[u8]) -> io::Result<()> {
        Err(read_only())
    }
    fn writable(&self) -> bool {
        false
    }
    /// Flushes to the card and checks nothing changed size.
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
    /// Best effort: forget cached pages so the next read comes from the medium.
    fn drop_cache(&self) {}
    fn is_block_device(&self) -> bool {
        false
    }
}

/// A store as the delta writer's reader and writer.
pub struct StoreDevice(pub Box<dyn NandStore>);

impl DeviceReader for StoreDevice {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.0.len())
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.0.read_at(offset, buf)
    }
    fn is_block_device(&self) -> bool {
        self.0.is_block_device()
    }
    fn drop_cache(&mut self) {
        self.0.drop_cache();
    }
}

impl DeviceWriter for StoreDevice {
    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.0.write_at(offset, data)
    }
    fn sync(&mut self) -> io::Result<()> {
        self.0.sync()
    }
}

// ---------------------------------------------------------------------------------------------
// Errors in plain words

/// Why a layout is not usable, with a stable code and a sentence a person can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutError {
    pub code: &'static str,
    pub message: String,
}

impl LayoutError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LayoutError {}

impl From<LayoutError> for io::Error {
    fn from(error: LayoutError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, error.message)
    }
}

// ---------------------------------------------------------------------------------------------
// Split part files

/// One file of a set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartFile {
    pub name: String,
    pub path: PathBuf,
    pub len: u64,
}

/// A file-based emuMMC as the card holds it: BOOT0, BOOT1 and the numbered parts of the GPP, with the segment size taken from part `00`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitLayout {
    /// The `eMMC` folder.
    pub folder: PathBuf,
    pub boot0: PartFile,
    pub boot1: PartFile,
    pub parts: Vec<PartFile>,
    /// The length of part `00`: every part but the last is exactly this long.
    pub segment: u64,
    /// The GPP stream: the parts added up.
    pub gpp_bytes: u64,
}

fn digits_name(name: &str) -> Option<usize> {
    (name.len() >= 2 && name.bytes().all(|b| b.is_ascii_digit()))
        .then(|| name.parse().ok())
        .flatten()
}

fn regular_len(path: &Path) -> Result<u64, LayoutError> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| {
        LayoutError::new(
            "unreadable",
            format!("{} could not be read ({e}).", path.display()),
        )
    })?;
    if !meta.file_type().is_file() {
        return Err(LayoutError::new(
            "not_regular",
            format!(
                "{} is not a plain file (a link or a folder is never used as part of an emuMMC).",
                path.display()
            ),
        ));
    }
    Ok(meta.len())
}

impl SplitLayout {
    /// Reads the layout of the `eMMC` folder `folder` and proves the segment rule. Only metadata is read.
    pub fn discover(folder: &Path) -> Result<Self, LayoutError> {
        let entries = std::fs::read_dir(folder).map_err(|e| {
            LayoutError::new(
                "unreadable",
                format!(
                    "The emuMMC folder {} could not be read ({e}).",
                    folder.display()
                ),
            )
        })?;
        let (mut boot0, mut boot1) = (None, None);
        let mut numbered: Vec<(usize, String, PathBuf)> = Vec::new();
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if lower == "boot0" {
                boot0 = Some((name, entry.path()));
            } else if lower == "boot1" {
                boot1 = Some((name, entry.path()));
            } else if let Some(index) = digits_name(&name) {
                numbered.push((index, name, entry.path()));
            }
        }
        let boot = |found: Option<(String, PathBuf)>,
                    which: &str|
         -> Result<PartFile, LayoutError> {
            let (name, path) = found.ok_or_else(|| {
                LayoutError::new(
                    "boot_missing",
                    format!("The emuMMC has no {which} file, so it is not a complete emuMMC."),
                )
            })?;
            let len = regular_len(&path)?;
            if len != BOOT_REGION_BYTES {
                return Err(LayoutError::new(
                    "boot_size",
                    format!(
                        "{name} is {len} bytes but an emuMMC boot region is exactly {BOOT_REGION_BYTES} bytes, so this is not a complete emuMMC."
                    ),
                ));
            }
            Ok(PartFile { name, path, len })
        };
        let boot0 = boot(boot0, "BOOT0")?;
        let boot1 = boot(boot1, "BOOT1")?;
        if numbered.is_empty() {
            return Err(LayoutError::new(
                "no_parts",
                "The emuMMC has no numbered part files (00, 01, ...), so it holds no system storage.",
            ));
        }
        numbered.sort();
        let width = numbered[0].1.len();
        if numbered.iter().any(|(_, name, _)| name.len() != width) {
            return Err(LayoutError::new(
                "part_names",
                "The numbered part files are not all named with the same number of digits, so their order is not certain.",
            ));
        }
        for (position, (index, name, _)) in numbered.iter().enumerate() {
            if *index != position {
                let missing = format!("{position:0width$}");
                return Err(LayoutError::new(
                    "gap",
                    format!(
                        "Part {missing} of the emuMMC is missing (the next file is {name}), so the parts do not join into one storage."
                    ),
                ));
            }
        }
        let mut parts = Vec::new();
        for (_, name, path) in numbered {
            let len = regular_len(&path)?;
            parts.push(PartFile { name, path, len });
        }
        let segment = parts[0].len;
        if segment == 0 || segment % SECTOR != 0 {
            return Err(LayoutError::new(
                "part_size",
                format!(
                    "Part {} is {segment} bytes, which is not a whole number of 512-byte sectors, so it cannot be a part of the emuMMC.",
                    parts[0].name
                ),
            ));
        }
        let last = parts.len() - 1;
        for (index, part) in parts.iter().enumerate() {
            if index < last && part.len != segment {
                return Err(LayoutError::new(
                    "wrong_size",
                    format!(
                        "Part {} is {} bytes but part {} is {segment} bytes: every part but the last must be the same length, so the parts do not join into one storage.",
                        part.name, part.len, parts[0].name
                    ),
                ));
            }
        }
        let tail = &parts[last];
        if tail.len == 0 || tail.len > segment || tail.len % SECTOR != 0 {
            return Err(LayoutError::new(
                "wrong_size",
                format!(
                    "The last part {} is {} bytes: it must be a whole number of sectors, not empty and not longer than a part ({segment} bytes).",
                    tail.name, tail.len
                ),
            ));
        }
        let gpp_bytes = parts.iter().map(|p| p.len).sum();
        Ok(Self {
            folder: folder.to_path_buf(),
            boot0,
            boot1,
            parts,
            segment,
            gpp_bytes,
        })
    }

    /// The path that names the whole set to the rest of the engine (a card is addressed by label; this is the same set by path).
    pub fn first_part(&self) -> &Path {
        &self.parts[0].path
    }

    /// Length of the logical device: BOOT0, BOOT1, then the GPP.
    pub fn len(&self) -> u64 {
        GPP_OFFSET + self.gpp_bytes
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Every file's length in logical order (BOOT0, BOOT1, 00, 01, ...): what a delta records so it is only applied to the same set.
    pub fn sizes(&self) -> Vec<u64> {
        let mut sizes = vec![self.boot0.len, self.boot1.len];
        sizes.extend(self.parts.iter().map(|p| p.len));
        sizes
    }
}

/// The part files joined as one logical device.
pub struct SplitFiles {
    layout: SplitLayout,
    /// BOOT0, BOOT1, then the parts, with the length each had when the layout was proven.
    files: Vec<(File, u64)>,
    write: bool,
}

impl SplitFiles {
    fn open_with(layout: SplitLayout, write: bool) -> io::Result<Self> {
        let paths: Vec<&PartFile> = [&layout.boot0, &layout.boot1]
            .into_iter()
            .chain(layout.parts.iter())
            .collect();
        let mut files = Vec::new();
        for part in paths {
            let file = OpenOptions::new()
                .read(true)
                .write(write)
                .open(&part.path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", part.path.display())))?;
            if file.metadata()?.len() != part.len {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} changed size while it was being opened", part.name),
                ));
            }
            files.push((file, part.len));
        }
        Ok(Self {
            layout,
            files,
            write,
        })
    }

    /// Opens the set for reading only.
    pub fn open(layout: SplitLayout) -> io::Result<Self> {
        Self::open_with(layout, false)
    }

    /// Opens the set so its files can be patched in place (never grown).
    pub fn open_write(layout: SplitLayout) -> io::Result<Self> {
        Self::open_with(layout, true)
    }

    pub fn layout(&self) -> &SplitLayout {
        &self.layout
    }

    /// (index into `files`, offset inside that file) of a logical offset below the end.
    fn locate(&self, offset: u64) -> (usize, u64) {
        if offset < BOOT_REGION_BYTES {
            (0, offset)
        } else if offset < GPP_OFFSET {
            (1, offset - BOOT_REGION_BYTES)
        } else {
            let gpp = offset - GPP_OFFSET;
            (
                (gpp / self.layout.segment) as usize + 2,
                gpp % self.layout.segment,
            )
        }
    }

    /// Runs `step(file, offset in file, bytes done so far, bytes in this step)` over `[offset, offset + length)` one file at a time.
    fn each_chunk(
        &self,
        offset: u64,
        length: usize,
        mut step: impl FnMut(&File, u64, usize, usize) -> io::Result<()>,
    ) -> io::Result<()> {
        let end = offset
            .checked_add(length as u64)
            .filter(|end| *end <= self.layout.len())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!(
                        "the range at {offset:#x} of {length} bytes is past the end of the emuMMC ({} bytes)",
                        self.layout.len()
                    ),
                )
            })?;
        let mut at = offset;
        let mut done = 0usize;
        while at < end {
            let (index, inside) = self.locate(at);
            let (file, file_len) = &self.files[index];
            let room = file_len - inside;
            let n = (end - at).min(room) as usize;
            step(file, inside, done, n)?;
            at += n as u64;
            done += n;
        }
        Ok(())
    }
}

impl NandStore for SplitFiles {
    fn kind(&self) -> NandKind {
        NandKind::SplitFiles
    }

    fn len(&self) -> u64 {
        self.layout.len()
    }

    fn gpp_offset(&self) -> u64 {
        GPP_OFFSET
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let length = buf.len();
        self.each_chunk(offset, length, |file, inside, done, n| {
            read_exact_at(file, inside, &mut buf[done..done + n])
        })
    }

    fn write_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        if !self.write {
            return Err(read_only());
        }
        self.each_chunk(offset, data.len(), |file, inside, done, n| {
            write_all_at(file, inside, &data[done..done + n])
        })
    }

    fn writable(&self) -> bool {
        self.write
    }

    fn sync(&self) -> io::Result<()> {
        for ((file, len), part) in self.files.iter().zip(
            [&self.layout.boot0, &self.layout.boot1]
                .into_iter()
                .chain(self.layout.parts.iter()),
        ) {
            if self.write {
                file.sync_all()?;
            }
            if file.metadata()?.len() != *len {
                return Err(io::Error::other(format!(
                    "{} changed size: the emuMMC files must never grow or shrink",
                    part.name
                )));
            }
        }
        Ok(())
    }

    fn drop_cache(&self) {
        for (file, _) in &self.files {
            crate::platform::rawio::drop_cache(file);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// One file or device

/// One file or device read as it is: a raw partition (the whole card device, with the GPP at `gpp_offset`) or an image file.
pub struct FileBacked {
    kind: NandKind,
    file: File,
    len: u64,
    gpp_offset: u64,
    block: bool,
    write: bool,
}

impl FileBacked {
    fn new(kind: NandKind, path: &Path, gpp_offset: u64, write: bool) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(write).open(path)?;
        let meta = file.metadata()?;
        #[cfg(unix)]
        let block = std::os::unix::fs::FileTypeExt::is_block_device(&meta.file_type());
        #[cfg(not(unix))]
        let block = false;
        // A raw block device reports a length of 0 in its metadata; its real size is where a seek to the end lands.
        let len = match meta.len() {
            0 => io::Seek::seek(&mut &file, io::SeekFrom::End(0))?,
            length => length,
        };
        Ok(Self {
            kind,
            file,
            len,
            gpp_offset,
            block,
            write,
        })
    }

    /// The card's device read at the GPP of its raw-partition emuMMC (`sector` from `emummc.ini`).
    pub fn raw_partition(device: &Path, sector: u64) -> io::Result<Self> {
        Self::new(
            NandKind::RawPartition,
            device,
            super::nand::emummc_gpp_offset(sector),
            false,
        )
    }

    /// An image file whose GPP starts at `gpp_offset`.
    pub fn image(path: &Path, gpp_offset: u64, write: bool) -> io::Result<Self> {
        Self::new(NandKind::ImageFile, path, gpp_offset, write)
    }
}

impl NandStore for FileBacked {
    fn kind(&self) -> NandKind {
        self.kind
    }
    fn len(&self) -> u64 {
        self.len
    }
    fn gpp_offset(&self) -> u64 {
        self.gpp_offset
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        read_exact_at(&self.file, offset, buf)
    }
    fn write_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        if !self.write || self.block {
            return Err(read_only());
        }
        if offset
            .checked_add(data.len() as u64)
            .is_none_or(|end| end > self.len)
        {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "write past the end of the image",
            ));
        }
        write_all_at(&self.file, offset, data)
    }
    fn writable(&self) -> bool {
        self.write && !self.block
    }
    fn sync(&self) -> io::Result<()> {
        if self.write {
            self.file.sync_all()?;
        }
        Ok(())
    }
    fn drop_cache(&self) {
        crate::platform::rawio::drop_cache(&self.file);
    }
    fn is_block_device(&self) -> bool {
        self.block
    }
}

/// Files joined in the order given with nothing proven about them (`rawnand.bin.00`, `.01`, ...): what `SplitImage::from_paths` always was.
pub struct ConcatFiles {
    parts: Vec<(File, u64)>,
    total: u64,
}

impl ConcatFiles {
    pub fn open(paths: &[PathBuf]) -> io::Result<Self> {
        let mut parts = Vec::new();
        let mut total = 0;
        for path in paths {
            let file = File::open(path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            let len = match file.metadata()?.len() {
                0 => io::Seek::seek(&mut &file, io::SeekFrom::End(0))?,
                length => length,
            };
            total += len;
            parts.push((file, len));
        }
        if parts.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "No image files given",
            ));
        }
        Ok(Self { parts, total })
    }
}

impl NandStore for ConcatFiles {
    fn kind(&self) -> NandKind {
        NandKind::ImageFile
    }
    fn len(&self) -> u64 {
        self.total
    }
    fn gpp_offset(&self) -> u64 {
        0
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = offset
            .checked_add(buf.len() as u64)
            .filter(|end| *end <= self.total)
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let (mut at, mut done) = (offset, 0usize);
        let mut start = 0u64;
        for (file, len) in &self.parts {
            if at >= end {
                break;
            }
            if at < start + len {
                let n = (end - at).min(start + len - at) as usize;
                read_exact_at(file, at - start, &mut buf[done..done + n])?;
                at += n as u64;
                done += n;
            }
            start += len;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// A per-partition backup set (read only)

/// A backup that keeps every GPP partition in its own file (`partitions/SYSTEM`, `partitions/PRODINFO`, ...) beside `BOOT0` and `BOOT1`. The
/// logical device is made up: BOOT0, BOOT1, then a GPP with a partition table written in memory that places each file, so the readers of
/// `nand.rs` find `SYSTEM` by name as they do on a real GPP. USER is usually not in such a set, and then it is simply not found. Read only.
pub struct PartitionSet {
    boot: [Option<File>; 2],
    parts: Vec<SetPart>,
    /// The first sectors of the made-up GPP (protective MBR, GPT header, entries).
    head: Vec<u8>,
    total: u64,
}

struct SetPart {
    name: String,
    file: File,
    /// Offset of the partition in the logical device.
    start: u64,
    len: u64,
}

/// The first partition starts 16 MiB into the made-up GPP; each next one at the next 4 MiB boundary.
const SET_FIRST_LBA: u64 = 0x8000;
const SET_ALIGN_SECTORS: u64 = 0x2000;
const GPT_ENTRY_BYTES: usize = 128;

pub(crate) fn gpt_head(entries: &[(String, u64, u64)], total_sectors: u64) -> Vec<u8> {
    let table_sectors = (entries.len() * GPT_ENTRY_BYTES).div_ceil(512).max(1);
    let mut head = vec![0u8; (2 + table_sectors) * 512];
    head[0x1fe] = 0x55;
    head[0x1ff] = 0xaa;
    let mut table = vec![0u8; entries.len() * GPT_ENTRY_BYTES];
    for (i, (name, first, last)) in entries.iter().enumerate() {
        let entry = &mut table[i * GPT_ENTRY_BYTES..(i + 1) * GPT_ENTRY_BYTES];
        // A fixed, non-zero type and a unique id made from the position: nothing reads them, but a zero type means an unused entry.
        entry[..16].copy_from_slice(&[0x11; 16]);
        entry[16..24].copy_from_slice(&(i as u64 + 1).to_le_bytes());
        entry[32..40].copy_from_slice(&first.to_le_bytes());
        entry[40..48].copy_from_slice(&last.to_le_bytes());
        for (k, unit) in name.encode_utf16().take(36).enumerate() {
            entry[56 + 2 * k..58 + 2 * k].copy_from_slice(&unit.to_le_bytes());
        }
    }
    let header = &mut head[512..1024];
    header[..8].copy_from_slice(b"EFI PART");
    header[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    header[12..16].copy_from_slice(&92u32.to_le_bytes());
    header[24..32].copy_from_slice(&1u64.to_le_bytes());
    header[32..40].copy_from_slice(&(total_sectors - 1).to_le_bytes());
    header[40..48].copy_from_slice(&SET_FIRST_LBA.to_le_bytes());
    header[48..56].copy_from_slice(&(total_sectors - 1).to_le_bytes());
    header[72..80].copy_from_slice(&2u64.to_le_bytes());
    header[80..84].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    header[84..88].copy_from_slice(&(GPT_ENTRY_BYTES as u32).to_le_bytes());
    header[88..92].copy_from_slice(&crc32fast::hash(&table).to_le_bytes());
    let crc = crc32fast::hash(&header[..92]);
    header[16..20].copy_from_slice(&crc.to_le_bytes());
    head[1024..1024 + table.len()].copy_from_slice(&table);
    head
}

impl PartitionSet {
    /// `folder` holds `partitions/` (and BOOT0, BOOT1 when the backup has them), or is the `partitions` folder itself.
    pub fn open(folder: &Path) -> Result<Self, LayoutError> {
        let (partitions, parent) = if folder
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("partitions"))
        {
            (
                folder.to_path_buf(),
                folder.parent().unwrap_or(folder).to_path_buf(),
            )
        } else {
            (folder.join("partitions"), folder.to_path_buf())
        };
        let entries = std::fs::read_dir(&partitions).map_err(|e| {
            LayoutError::new(
                "unreadable",
                format!(
                    "The backup folder {} could not be read ({e}).",
                    partitions.display()
                ),
            )
        })?;
        let mut found: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                (!name.contains('.')
                    && name.len() <= 36
                    && e.file_type().is_ok_and(|t| t.is_file()))
                .then(|| (name, e.path()))
            })
            .collect();
        found.sort();
        if found.is_empty() {
            return Err(LayoutError::new(
                "no_parts",
                format!("{} holds no partition files.", partitions.display()),
            ));
        }
        let open_boot = |name: &str| -> Option<File> {
            let path = parent.join(name);
            let file = File::open(&path).ok()?;
            (file.metadata().ok()?.len() == BOOT_REGION_BYTES).then_some(file)
        };
        let boot = [open_boot("BOOT0"), open_boot("BOOT1")];
        let mut next_lba = SET_FIRST_LBA;
        let mut entries_table = Vec::new();
        let mut parts = Vec::new();
        for (name, path) in found {
            let file = File::open(&path).map_err(|e| {
                LayoutError::new(
                    "unreadable",
                    format!("{} could not be read ({e}).", path.display()),
                )
            })?;
            let len = file
                .metadata()
                .map_err(|e| LayoutError::new("unreadable", e.to_string()))?
                .len();
            if len == 0 || len % SECTOR != 0 {
                return Err(LayoutError::new(
                    "part_size",
                    format!("{name} is {len} bytes, which is not a whole number of sectors."),
                ));
            }
            let first = next_lba;
            let last = first + len / SECTOR - 1;
            entries_table.push((name.clone(), first, last));
            parts.push(SetPart {
                name,
                file,
                start: GPP_OFFSET + first * SECTOR,
                len,
            });
            next_lba = (last + 1).div_ceil(SET_ALIGN_SECTORS) * SET_ALIGN_SECTORS;
        }
        let total_sectors = next_lba;
        Ok(Self {
            boot,
            parts,
            head: gpt_head(&entries_table, total_sectors),
            total: GPP_OFFSET + total_sectors * SECTOR,
        })
    }

    /// The partitions the set holds, in order.
    pub fn names(&self) -> Vec<&str> {
        self.parts.iter().map(|p| p.name.as_str()).collect()
    }

    /// Both boot regions are in the set (otherwise they read as zeros).
    pub fn has_boot_regions(&self) -> bool {
        self.boot.iter().all(Option::is_some)
    }
}

impl NandStore for PartitionSet {
    fn kind(&self) -> NandKind {
        NandKind::PartitionSet
    }
    fn len(&self) -> u64 {
        self.total
    }
    fn gpp_offset(&self) -> u64 {
        GPP_OFFSET
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = offset
            .checked_add(buf.len() as u64)
            .filter(|end| *end <= self.total)
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        buf.fill(0);
        // Fill from every region that overlaps the range; the rest stays zero (the gaps of the made-up GPP).
        let mut overlay =
            |region_start: u64,
             region_len: u64,
             source: &dyn Fn(u64, &mut [u8]) -> io::Result<()>| {
                let from = offset.max(region_start);
                let to = end.min(region_start + region_len);
                if from < to {
                    source(
                        from - region_start,
                        &mut buf[(from - offset) as usize..(to - offset) as usize],
                    )?;
                }
                Ok::<(), io::Error>(())
            };
        for (i, boot) in self.boot.iter().enumerate() {
            if let Some(file) = boot {
                overlay(
                    i as u64 * BOOT_REGION_BYTES,
                    BOOT_REGION_BYTES,
                    &|at, out| read_exact_at(file, at, out),
                )?;
            }
        }
        overlay(GPP_OFFSET, self.head.len() as u64, &|at, out| {
            out.copy_from_slice(&self.head[at as usize..at as usize + out.len()]);
            Ok(())
        })?;
        for part in &self.parts {
            overlay(part.start, part.len, &|at, out| {
                read_exact_at(&part.file, at, out)
            })?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Opening by path

/// The name of a file that is a numbered part of a file-based emuMMC (`00`, `01`, ...).
pub fn is_part_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(digits_name)
        .is_some()
}

fn has_boot0(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|e| {
            e.file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("boot0")
        })
    })
}

/// The `eMMC` folder (or backup set) a path names, when it names one: a part file (`.../eMMC/00` with BOOT0 beside it), the `eMMC` folder, the
/// emuMMC folder that holds it, or a backup folder with `partitions/`. None for an ordinary file or device.
enum Special {
    Files(PathBuf),
    Set(PathBuf),
}

fn special(path: &Path) -> Result<Option<Special>, LayoutError> {
    if path.is_dir() {
        let inner = path.join("eMMC");
        if inner.is_dir() {
            return Ok(Some(Special::Files(inner)));
        }
        // A backup folder (BOOT0, BOOT1 and a partitions folder) before an eMMC folder of parts: it has no numbered files.
        if path.join("partitions").is_dir()
            || path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("partitions"))
        {
            return Ok(Some(Special::Set(path.to_path_buf())));
        }
        if has_boot0(path) {
            return Ok(Some(Special::Files(path.to_path_buf())));
        }
        return Err(LayoutError::new(
            "not_an_image",
            format!(
                "{} is a folder, but not an emuMMC (no eMMC folder with BOOT0 and numbered parts) or a partition backup (no partitions folder).",
                path.display()
            ),
        ));
    }
    if is_part_name(path)
        && let Some(parent) = path.parent()
        && has_boot0(parent)
    {
        return Ok(Some(Special::Files(parent.to_path_buf())));
    }
    Ok(None)
}

/// The store a path names when it is a file-based emuMMC (a part file or a folder) or a partition backup set; None for an ordinary file or
/// device, which the callers open the way they always did. `write` opens a file-based emuMMC for patching (a backup set is never writable).
pub fn open_special(path: &Path, write: bool) -> Result<Option<Box<dyn NandStore>>, LayoutError> {
    let io_failure = |e: io::Error| LayoutError::new("unreadable", e.to_string());
    Ok(match special(path)? {
        Some(Special::Files(folder)) => {
            let layout = SplitLayout::discover(&folder)?;
            let store = if write {
                SplitFiles::open_write(layout)
            } else {
                SplitFiles::open(layout)
            }
            .map_err(io_failure)?;
            Some(Box::new(store) as Box<dyn NandStore>)
        }
        Some(Special::Set(folder)) => {
            Some(Box::new(PartitionSet::open(&folder)?) as Box<dyn NandStore>)
        }
        None => None,
    })
}

/// The store a path names: a file-based emuMMC or backup set as `open_special` says, otherwise the one file or device as it is (no numbered
/// siblings are joined: that is `SplitImage::open`'s older, looser rule for `rawnand.bin.00`).
pub fn open_single_or_set(path: &Path) -> io::Result<Box<dyn NandStore>> {
    match open_special(path, false)? {
        Some(store) => Ok(store),
        None => Ok(Box::new(ConcatFiles::open(&[path.to_path_buf()])?)),
    }
}

/// The layout of the file-based emuMMC a path names (None for anything else).
pub fn split_layout_of(path: &Path) -> Result<Option<SplitLayout>, LayoutError> {
    Ok(match special(path)? {
        Some(Special::Files(folder)) => Some(SplitLayout::discover(&folder)?),
        _ => None,
    })
}

/// A positioned reader for the delta writer and the overlay: the joined files of a file-based emuMMC, otherwise the file or device as it is.
pub fn open_device_reader(path: &Path) -> io::Result<Box<dyn DeviceReader>> {
    match open_special(path, false)? {
        Some(store) => Ok(Box::new(StoreDevice(store))),
        None => crate::platform::rawio::open_reader(path),
    }
}

/// True when `path` is part of a file-based emuMMC or a backup set: such a path is never written as a plain image file.
pub fn names_a_set(path: &Path) -> bool {
    matches!(special(path), Ok(Some(_)))
}

// ---------------------------------------------------------------------------------------------
// Discovery on a mounted card

/// What `emuMMC/emummc.ini` says (Hekate's file; unknown keys are ignored).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmummcIni {
    pub enabled: Option<bool>,
    pub sector: Option<u64>,
    pub path: Option<String>,
    pub id: Option<String>,
    pub nintendo_path: Option<String>,
}

pub fn parse_ini(text: &str) -> EmummcIni {
    let mut ini = EmummcIni::default();
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_section = name.eq_ignore_ascii_case("emummc");
            continue;
        }
        if !in_section || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        match key.as_str() {
            "enabled" => ini.enabled = Some(value == "1"),
            "sector" => {
                let digits = value.trim_start_matches("0x").trim_start_matches("0X");
                ini.sector = u64::from_str_radix(digits, 16).ok();
            }
            "path" if !value.is_empty() => ini.path = Some(value.to_string()),
            "id" if !value.is_empty() => ini.id = Some(value.to_string()),
            "nintendo_path" if !value.is_empty() => ini.nintendo_path = Some(value.to_string()),
            _ => {}
        }
    }
    ini
}

/// A path from the card's own files, made absolute below `root`. A path that leaves the card (a `..`, a drive, a leading slash) is refused: the
/// card's files are data, not instructions.
pub fn card_relative(root: &Path, relative: &str) -> Option<PathBuf> {
    let cleaned = relative.replace('\\', "/");
    let cleaned = cleaned.trim_matches('/');
    if cleaned.is_empty() {
        return None;
    }
    let mut out = root.to_path_buf();
    for component in Path::new(cleaned).components() {
        match component {
            // A name with a colon is a drive or a stream on some systems and cannot be a name on a FAT card.
            Component::Normal(part) if !part.to_string_lossy().contains(':') => out.push(part),
            _ => return None,
        }
    }
    Some(out)
}

/// The emuMMC a mounted card keeps, found from `emuMMC/emummc.ini` and the markers in the folder it names, not from folder names.
#[derive(Debug, Clone)]
pub struct Found {
    /// `RawPartition` or `SplitFiles`.
    pub kind: NandKind,
    pub ini: EmummcIni,
    /// The emuMMC's own folder on the card (`emuMMC/SD00`).
    pub folder: PathBuf,
    /// The start sector, for a raw partition.
    pub sector: Option<u64>,
    /// The proven part files, for a file-based emuMMC.
    pub split: Option<SplitLayout>,
    /// The Nintendo folder this emuMMC is paired with (`nintendo_path`), whether or not it exists yet.
    pub nintendo_dir: Option<PathBuf>,
    pub nintendo_present: bool,
}

#[derive(Debug, Clone)]
pub enum Discovery {
    Found(Box<Found>),
    /// The card has no emuMMC of either kind.
    Absent,
    /// There is one, but it cannot be used (the reason is exact).
    Broken(LayoutError),
}

/// Reads the card's emuMMC. `mount` is the root of the card's FAT partition; `has_partition` says whether the disk has a type 0xE0 partition.
pub fn discover(mount: &Path, has_partition: bool) -> Discovery {
    let ini_path = mount.join("emuMMC/emummc.ini");
    let Ok(text) = std::fs::read_to_string(&ini_path) else {
        return if has_partition {
            Discovery::Broken(LayoutError::new(
                "no_ini",
                "The card has an emuMMC partition but no emuMMC/emummc.ini, so where its system storage starts is not known.",
            ))
        } else {
            Discovery::Absent
        };
    };
    let ini = parse_ini(&text);
    let folder = ini.path.as_deref().and_then(|p| card_relative(mount, p));
    let nintendo_dir = ini
        .nintendo_path
        .as_deref()
        .and_then(|p| card_relative(mount, p))
        .or_else(|| folder.as_ref().map(|f| f.join("Nintendo")));
    let nintendo_present = nintendo_dir.as_ref().is_some_and(|d| d.is_dir());
    let marker = |folder: &Path, name: &str| {
        std::fs::read_dir(folder).is_ok_and(|entries| {
            entries.filter_map(Result::ok).any(|e| {
                e.file_name().to_string_lossy().eq_ignore_ascii_case(name)
                    && e.file_type().is_ok_and(|t| t.is_file())
            })
        })
    };
    let found = |kind, folder: PathBuf, split| {
        Discovery::Found(Box::new(Found {
            kind,
            sector: ini.sector,
            ini: ini.clone(),
            folder,
            split,
            nintendo_dir: nintendo_dir.clone(),
            nintendo_present,
        }))
    };
    let Some(folder) = folder.filter(|f| f.is_dir()) else {
        // No folder to read markers in: a card that has a partition and a sector in its ini is the layout this app always supported.
        return if has_partition && ini.sector.is_some() {
            found(NandKind::RawPartition, mount.join("emuMMC"), None)
        } else if ini.path.is_some() && ini.enabled != Some(false) {
            Discovery::Broken(LayoutError::new(
                "folder_missing",
                format!(
                    "emuMMC/emummc.ini points at {}, which is not on the card.",
                    ini.path.as_deref().unwrap_or("?")
                ),
            ))
        } else {
            Discovery::Absent
        };
    };
    let file_based = marker(&folder, "file_based");
    let raw_based = marker(&folder, "raw_based");
    let has_emmc_folder = folder.join("eMMC").is_dir();
    if file_based && raw_based {
        Discovery::Broken(LayoutError::new(
            "both_markers",
            "The emuMMC folder is marked both file_based and raw_based, so it is not clear where its system storage is.",
        ))
    } else if raw_based || (!file_based && !has_emmc_folder) {
        if !has_partition {
            Discovery::Broken(LayoutError::new(
                "partition_missing",
                "emuMMC/emummc.ini points at an emuMMC on its own partition, but the card has no such partition.",
            ))
        } else if ini.sector.is_none() {
            Discovery::Broken(LayoutError::new(
                "no_sector",
                "emuMMC/emummc.ini has no valid sector for the emuMMC partition.",
            ))
        } else {
            found(NandKind::RawPartition, folder, None)
        }
    } else {
        match SplitLayout::discover(&folder.join("eMMC")) {
            Ok(layout) => found(NandKind::SplitFiles, folder, Some(layout)),
            Err(error) => Discovery::Broken(error),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-nandstore-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Bytes that tell every offset apart.
    fn pattern(len: u64, salt: u64) -> Vec<u8> {
        (0..len)
            .map(|i| ((i.wrapping_mul(2654435761).wrapping_add(salt)) >> 7) as u8)
            .collect()
    }

    /// A file-based emuMMC folder with the given part lengths (BOOT0 and BOOT1 are 4 MiB of pattern).
    fn emmc(dir: &Path, parts: &[u64]) -> PathBuf {
        let folder = dir.join("emuMMC/SD00/eMMC");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("BOOT0"), pattern(BOOT_REGION_BYTES, 1)).unwrap();
        std::fs::write(folder.join("BOOT1"), pattern(BOOT_REGION_BYTES, 2)).unwrap();
        for (i, len) in parts.iter().enumerate() {
            std::fs::write(folder.join(format!("{i:02}")), pattern(*len, 10 + i as u64)).unwrap();
        }
        folder
    }

    /// What the logical device holds, built from the same pattern files.
    fn expected(folder: &Path) -> Vec<u8> {
        let mut all = std::fs::read(folder.join("BOOT0")).unwrap();
        all.extend(std::fs::read(folder.join("BOOT1")).unwrap());
        let mut i = 0;
        while let Ok(part) = std::fs::read(folder.join(format!("{i:02}"))) {
            all.extend(part);
            i += 1;
        }
        all
    }

    const SEG: u64 = 1 << 20;

    /// The layout of a real card (the owner's SWITCH2, `docs/FORMATS.md`): BOOT0 and BOOT1 of 4 MiB, then parts `00`..`07` of 4064 MiB each with a
    /// short last part, where part `00` is the GPP itself: its first 512 bytes are zeros (the protective MBR's place), the GPT header sits at byte 512
    /// of that part and the table after it. The files are sparse (nothing is written but the first sector of the GPP), so the real sizes are used.
    pub(crate) fn real_card_layout(dir: &Path) -> PathBuf {
        use std::io::Write;
        let folder = dir.join("emuMMC/SD00/eMMC");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("BOOT0"), pattern(BOOT_REGION_BYTES, 1)).unwrap();
        std::fs::write(folder.join("BOOT1"), pattern(BOOT_REGION_BYTES, 2)).unwrap();
        let segment: u64 = 4_261_412_864;
        let last: u64 = 1_438_646_272;
        let total = 7 * segment + last;
        let head = gpt_head(
            &[
                ("PRODINFO".to_string(), 0x22, 0x3FFF),
                ("USER".to_string(), 0x8000, total / 512 - 0x2000),
            ],
            total / 512,
        );
        // The real card has zeros where the protective MBR would be, not a boot signature.
        let mut head = head;
        head[0x1fe] = 0;
        head[0x1ff] = 0;
        assert!(head[..512].iter().all(|b| *b == 0));
        for i in 0..8u64 {
            let mut file = File::create(folder.join(format!("{i:02}"))).unwrap();
            file.set_len(if i == 7 { last } else { segment }).unwrap();
            if i == 0 {
                file.write_all(&head).unwrap();
            }
        }
        std::fs::write(folder.parent().unwrap().join("file_based"), b"").unwrap();
        std::fs::write(
            dir.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nid=0x30304453\nnintendo_path=emuMMC/SD00/Nintendo\n",
        )
        .unwrap();
        folder
    }

    #[test]
    fn a_real_card_with_zeros_in_front_of_the_gpt_in_part_00_reads_its_partitions() {
        let dir = temp("real-layout");
        let folder = real_card_layout(&dir);
        let layout = SplitLayout::discover(&folder).unwrap();
        assert_eq!(layout.segment, 4_261_412_864);
        assert_eq!(layout.parts.len(), 8);
        assert_eq!(layout.gpp_bytes, 31_268_536_320);
        // The first part is NOT a device of its own: it opens as BOOT0, BOOT1, then the GPP, and the GPP starts 8 MiB in.
        let mut view = super::super::nand::SplitImage::open(&folder.join("00")).unwrap();
        assert_eq!(view.len(), GPP_OFFSET + 31_268_536_320);
        let found = super::super::nand::read_partitions(&mut view, GPP_OFFSET).unwrap();
        let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["PRODINFO", "USER"]);
        // Reading the first part as if it were the image (offset 0, or 8 MiB into the part) finds no GPT: this was the Clone screen's bug.
        let mut part_only = File::open(folder.join("00")).unwrap();
        assert!(super::super::nand::read_partitions(&mut part_only, 0).is_ok());
        let mut wrong = super::super::nand::SplitImage::open(&folder.join("00")).unwrap();
        let error = super::super::nand::read_partitions(&mut wrong, 0).unwrap_err();
        assert!(format!("{error:#}").contains("No GPT"), "{error:#}");
        // Discovery from the card's own files (ini and markers) agrees.
        match discover(&dir, false) {
            Discovery::Found(found) => {
                assert_eq!(found.kind, NandKind::SplitFiles);
                assert_eq!(found.split.unwrap().gpp_bytes, 31_268_536_320);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_segment_size_is_the_length_of_part_00_and_the_last_part_may_be_short() {
        let dir = temp("segment");
        let folder = emmc(&dir, &[SEG, SEG, SEG / 2]);
        let layout = SplitLayout::discover(&folder).unwrap();
        assert_eq!(layout.segment, SEG);
        assert_eq!(layout.parts.len(), 3);
        assert_eq!(layout.gpp_bytes, SEG * 2 + SEG / 2);
        assert_eq!(layout.len(), GPP_OFFSET + SEG * 2 + SEG / 2);
        assert_eq!(layout.sizes().len(), 5);
        // A different part size is just as good: nothing is hard-coded.
        let other = temp("segment-other");
        let folder = emmc(&other, &[3 * 4096, 4096]);
        assert_eq!(SplitLayout::discover(&folder).unwrap().segment, 3 * 4096);
        // A single part is its own segment.
        let single = temp("segment-single");
        let folder = emmc(&single, &[SEG / 4]);
        let layout = SplitLayout::discover(&folder).unwrap();
        assert_eq!((layout.segment, layout.parts.len()), (SEG / 4, 1));
    }

    #[test]
    fn reads_span_part_boundaries_and_the_boot_regions_exactly() {
        let dir = temp("read");
        let folder = emmc(&dir, &[SEG, SEG, SEG / 2]);
        let want = expected(&folder);
        let store = SplitFiles::open(SplitLayout::discover(&folder).unwrap()).unwrap();
        assert_eq!(store.len() as usize, want.len());
        assert_eq!(store.gpp_offset(), 8 << 20);
        let ranges = [
            (0u64, 512usize),
            (BOOT_REGION_BYTES - 8, 16),
            (GPP_OFFSET - 4, 8),
            // Across 00 and 01, and across 01 and the short last part.
            (GPP_OFFSET + SEG - 100, 300),
            (GPP_OFFSET + 2 * SEG - 7, 4096),
            // Everything, in one read: boot0, boot1 and every part.
            (0, want.len()),
        ];
        for (offset, len) in ranges {
            let mut got = vec![0u8; len];
            store.read_at(offset, &mut got).unwrap();
            assert_eq!(
                got,
                want[offset as usize..offset as usize + len],
                "at {offset:#x}"
            );
        }
        // The last byte is readable, one past it is not.
        let mut one = [0u8; 1];
        store.read_at(store.len() - 1, &mut one).unwrap();
        assert!(store.read_at(store.len(), &mut one).is_err());
        assert!(store.read_at(store.len() - 4, &mut [0u8; 8]).is_err());
        // The Read + Seek view that nand.rs uses sees the same bytes.
        let mut view = super::super::nand::SplitImage::open(&folder.join("00")).unwrap();
        assert_eq!(view.len() as usize, want.len());
        let mut got = vec![0u8; 600];
        io::Seek::seek(&mut view, io::SeekFrom::Start(GPP_OFFSET + SEG - 300)).unwrap();
        io::Read::read_exact(&mut view, &mut got).unwrap();
        assert_eq!(got, want[(GPP_OFFSET + SEG - 300) as usize..][..600]);
    }

    #[test]
    fn a_gap_a_wrong_size_part_and_incomplete_boot_regions_are_refused() {
        let code = |parts: &[u64], tweak: &dyn Fn(&Path)| {
            let dir = temp(&format!(
                "bad-{}-{}",
                parts.len(),
                parts.first().copied().unwrap_or(0)
            ));
            let folder = emmc(&dir, parts);
            tweak(&folder);
            SplitLayout::discover(&folder).unwrap_err().code
        };
        let nothing = |_: &Path| {};
        // 02 is missing: 00, 01, 03.
        assert_eq!(
            code(&[SEG, SEG, SEG, SEG / 2], &|f| std::fs::rename(
                f.join("02"),
                f.join("03x")
            )
            .unwrap()),
            "gap"
        );
        assert_eq!(
            code(&[SEG, SEG, SEG], &|f| {
                std::fs::rename(f.join("02"), f.join("04")).unwrap();
            }),
            "gap"
        );
        // A middle part of another length.
        assert_eq!(code(&[SEG, SEG / 2, SEG], &nothing), "wrong_size");
        // A last part longer than a segment.
        assert_eq!(code(&[SEG, SEG + 512], &nothing), "wrong_size");
        // An empty last part, and a part that is not whole sectors.
        assert_eq!(code(&[SEG, 0], &nothing), "wrong_size");
        assert_eq!(code(&[SEG, 1000], &nothing), "wrong_size");
        assert_eq!(code(&[1000], &nothing), "part_size");
        // No parts, no BOOT0, a short BOOT1.
        assert_eq!(code(&[], &nothing), "no_parts");
        assert_eq!(
            code(&[SEG], &|f| std::fs::remove_file(f.join("BOOT0")).unwrap()),
            "boot_missing"
        );
        assert_eq!(
            code(&[SEG], &|f| std::fs::write(f.join("BOOT1"), b"x").unwrap()),
            "boot_size"
        );
        // Different digit widths do not name one order.
        assert_eq!(
            code(&[SEG, SEG], &|f| std::fs::rename(
                f.join("01"),
                f.join("001")
            )
            .unwrap()),
            "part_names"
        );
        // The messages are plain sentences that name the part.
        let dir = temp("bad-message");
        let folder = emmc(&dir, &[SEG, SEG / 2, SEG]);
        let error = SplitLayout::discover(&folder).unwrap_err();
        assert!(
            error.message.contains("01") && error.message.contains("must be the same length"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_used_as_a_part() {
        let dir = temp("link");
        let folder = emmc(&dir, &[SEG, SEG]);
        let real = dir.join("elsewhere");
        std::fs::rename(folder.join("01"), &real).unwrap();
        std::os::unix::fs::symlink(&real, folder.join("01")).unwrap();
        assert_eq!(
            SplitLayout::discover(&folder).unwrap_err().code,
            "not_regular"
        );
    }

    #[test]
    fn a_write_spans_parts_never_grows_a_file_and_a_read_only_set_refuses() {
        let dir = temp("write");
        let folder = emmc(&dir, &[SEG, SEG, SEG / 2]);
        let mut want = expected(&folder);
        let layout = SplitLayout::discover(&folder).unwrap();
        let read_only = SplitFiles::open(layout.clone()).unwrap();
        assert!(!read_only.writable());
        assert_eq!(
            read_only.write_at(0, b"x").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let store = SplitFiles::open_write(layout).unwrap();
        assert!(store.writable());
        // A write across 00 / 01, one across 01 / 02, one across BOOT1 / 00, and the very last bytes.
        let patches = [
            (GPP_OFFSET + SEG - 5, vec![0xa5u8; 10]),
            (GPP_OFFSET + 2 * SEG - 4096, vec![0x5au8; 8192]),
            (GPP_OFFSET - 3, vec![0xc3u8; 6]),
            (store.len() - 16, vec![0x99u8; 16]),
        ];
        for (offset, data) in &patches {
            store.write_at(*offset, data).unwrap();
            want[*offset as usize..*offset as usize + data.len()].copy_from_slice(data);
        }
        store.sync().unwrap();
        assert_eq!(expected(&folder), want);
        // Nothing past the end is accepted, so no file can grow.
        assert!(store.write_at(store.len() - 4, &[0u8; 8]).is_err());
        assert!(store.write_at(store.len(), &[0u8; 1]).is_err());
        let sizes: Vec<u64> = ["BOOT0", "BOOT1", "00", "01", "02"]
            .iter()
            .map(|n| std::fs::metadata(folder.join(n)).unwrap().len())
            .collect();
        assert_eq!(sizes, SplitLayout::discover(&folder).unwrap().sizes());
        // A file that changes size behind the store's back is noticed at the next sync.
        std::fs::OpenOptions::new()
            .write(true)
            .open(folder.join("02"))
            .unwrap()
            .set_len(SEG / 4)
            .unwrap();
        assert!(store.sync().is_err());
    }

    #[test]
    fn a_part_path_a_folder_and_a_card_folder_all_open_the_same_set() {
        let dir = temp("paths");
        let folder = emmc(&dir, &[SEG, SEG / 2]);
        let want = expected(&folder);
        for path in [folder.join("00"), folder.clone(), dir.join("emuMMC/SD00")] {
            let store = open_special(&path, false).unwrap().unwrap();
            assert_eq!(store.kind(), NandKind::SplitFiles, "{}", path.display());
            assert_eq!(store.len() as usize, want.len());
            let mut device = open_device_reader(&path).unwrap();
            assert_eq!(device.size().unwrap() as usize, want.len());
            let mut got = vec![0u8; 64];
            device.read_at(GPP_OFFSET + SEG - 32, &mut got).unwrap();
            assert_eq!(got, want[(GPP_OFFSET + SEG - 32) as usize..][..64]);
            assert!(names_a_set(&path));
        }
        // An ordinary file named 00 with no BOOT0 beside it is an ordinary file.
        let plain = temp("paths-plain");
        std::fs::write(plain.join("00"), b"image").unwrap();
        assert!(open_special(&plain.join("00"), false).unwrap().is_none());
        assert!(!names_a_set(&plain.join("00")));
        // A folder that is neither is refused with a reason.
        assert_eq!(
            open_special(&plain, false).err().unwrap().code,
            "not_an_image"
        );
    }

    /// The raw-partition and single-image backends read at the GPP offset the readers expect.
    #[test]
    fn the_image_and_raw_partition_backends_read_and_the_image_can_be_patched_in_place() {
        let dir = temp("image");
        let bytes = pattern(100_000, 3);
        std::fs::write(dir.join("a.img"), &bytes).unwrap();
        let store = FileBacked::image(&dir.join("a.img"), 24 << 20, true).unwrap();
        assert_eq!(
            (store.kind(), store.len(), store.gpp_offset()),
            (NandKind::ImageFile, 100_000, 24 << 20)
        );
        let mut got = [0u8; 100];
        store.read_at(4000, &mut got).unwrap();
        assert_eq!(got, bytes[4000..4100]);
        store.write_at(10, b"patched").unwrap();
        assert!(
            store.write_at(99_999, b"too long").is_err(),
            "an image never grows"
        );
        store.sync().unwrap();
        assert_eq!(
            &std::fs::read(dir.join("a.img")).unwrap()[10..17],
            b"patched"
        );
        let raw = FileBacked::raw_partition(&dir.join("a.img"), 0x3a30000).unwrap();
        assert_eq!(
            (raw.kind(), raw.gpp_offset()),
            (NandKind::RawPartition, (0x3a30000 + 0x4000) * 512)
        );
        assert!(!raw.writable() && raw.write_at(0, b"x").is_err());
        let concat = ConcatFiles::open(&[dir.join("a.img"), dir.join("a.img")]).unwrap();
        assert_eq!(concat.len(), 200_000);
        let mut across = [0u8; 8];
        concat.read_at(99_996, &mut across).unwrap();
        assert_eq!(
            across[..4],
            std::fs::read(dir.join("a.img")).unwrap()[99_996..]
        );
        assert!(ConcatFiles::open(&[]).is_err());
    }

    #[test]
    fn a_partition_backup_set_reads_like_a_gpp_with_a_partition_table() {
        let dir = temp("set");
        let partitions = dir.join("partitions");
        std::fs::create_dir_all(&partitions).unwrap();
        std::fs::write(dir.join("BOOT0"), pattern(BOOT_REGION_BYTES, 5)).unwrap();
        std::fs::write(dir.join("BOOT1"), pattern(BOOT_REGION_BYTES, 6)).unwrap();
        let system = pattern(3 * 4096 * 2, 7);
        let safe = pattern(4096 * 4, 8);
        std::fs::write(partitions.join("SYSTEM"), &system).unwrap();
        std::fs::write(partitions.join("SAFE"), &safe).unwrap();
        std::fs::write(partitions.join("SYSTEM.sha256"), b"ignored").unwrap();
        let set = open_special(&dir, false).unwrap().unwrap();
        assert_eq!(
            (set.kind(), set.gpp_offset()),
            (NandKind::PartitionSet, GPP_OFFSET)
        );
        let mut cursor = super::super::nand::SplitImage::from_store(set);
        let found = super::super::nand::read_partitions(&mut cursor, GPP_OFFSET).unwrap();
        let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["SAFE", "SYSTEM"]);
        // Each partition's bytes are exactly its file, found by name at the offset the table gives.
        let (start, len) =
            super::super::nand::partition_range(&mut cursor, GPP_OFFSET, "SYSTEM").unwrap();
        assert_eq!(len as usize, system.len());
        let mut got = vec![0u8; system.len()];
        io::Seek::seek(&mut cursor, io::SeekFrom::Start(start)).unwrap();
        io::Read::read_exact(&mut cursor, &mut got).unwrap();
        assert_eq!(got, system);
        assert!(super::super::nand::partition_range(&mut cursor, GPP_OFFSET, "USER").is_err());
        // The boot regions come from the set's own files, and a set cannot be written.
        let mut boot = [0u8; 16];
        io::Seek::seek(&mut cursor, io::SeekFrom::Start(BOOT_REGION_BYTES + 100)).unwrap();
        io::Read::read_exact(&mut cursor, &mut boot).unwrap();
        assert_eq!(boot, pattern(BOOT_REGION_BYTES, 6)[100..116]);
        let set = PartitionSet::open(&dir).unwrap();
        assert!(set.has_boot_regions() && !set.writable());
        assert_eq!(set.names(), ["SAFE", "SYSTEM"]);
        assert!(set.write_at(0, b"x").is_err());
        // Open it from the partitions folder itself too.
        assert!(open_special(&partitions, false).unwrap().is_some());
        assert_eq!(
            PartitionSet::open(&dir.join("nothing")).err().unwrap().code,
            "unreadable"
        );
    }

    const SWITCH2_INI: &str = "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nid=0x30304453\nnintendo_path=emuMMC/SD00/Nintendo\n";

    #[test]
    fn the_ini_is_read_the_way_hekate_writes_it() {
        let ini = parse_ini(SWITCH2_INI);
        assert_eq!(ini.enabled, Some(true));
        assert_eq!(ini.sector, Some(0));
        assert_eq!(ini.path.as_deref(), Some("emuMMC/SD00"));
        assert_eq!(ini.id.as_deref(), Some("0x30304453"));
        assert_eq!(ini.nintendo_path.as_deref(), Some("emuMMC/SD00/Nintendo"));
        let other = parse_ini(
            "[other]\nsector=0x1\n[emummc]\r\nenabled = 0\r\nsector = 0x3a30000\r\n; comment\r\npath=emuMMC\\RAW1\r\n",
        );
        assert_eq!(
            (other.enabled, other.sector),
            (Some(false), Some(0x3a30000))
        );
        assert_eq!(other.path.as_deref(), Some("emuMMC\\RAW1"));
        assert_eq!(parse_ini("nonsense"), EmummcIni::default());
    }

    #[test]
    fn a_path_from_the_card_cannot_leave_the_card() {
        let root = Path::new("/mnt/card");
        assert_eq!(
            card_relative(root, "emuMMC/SD00"),
            Some(root.join("emuMMC/SD00"))
        );
        assert_eq!(
            card_relative(root, "emuMMC\\SD00\\Nintendo"),
            Some(root.join("emuMMC/SD00/Nintendo"))
        );
        assert_eq!(
            card_relative(root, "/emuMMC/SD00/"),
            Some(root.join("emuMMC/SD00"))
        );
        for bad in ["", "..", "emuMMC/../../etc", "C:/x", "./a/../b"] {
            assert_eq!(card_relative(root, bad), None, "{bad}");
        }
    }

    fn card(dir: &Path, ini: &str) {
        std::fs::create_dir_all(dir.join("emuMMC")).unwrap();
        std::fs::write(dir.join("emuMMC/emummc.ini"), ini).unwrap();
    }

    #[test]
    fn a_card_with_files_is_found_from_the_ini_and_the_marker_not_from_the_folder_name() {
        let dir = temp("discover-files");
        // The folder is NOT called SD00: only the ini and the marker say what it is.
        card(
            &dir,
            "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/Alt\nnintendo_path=emuMMC/Alt/Nintendo\n",
        );
        let folder = dir.join("emuMMC/Alt/eMMC");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(dir.join("emuMMC/Alt/file_based"), b"").unwrap();
        for (name, len) in [
            ("BOOT0", BOOT_REGION_BYTES),
            ("BOOT1", BOOT_REGION_BYTES),
            ("00", SEG),
            ("01", SEG / 2),
        ] {
            std::fs::write(folder.join(name), vec![0u8; len as usize]).unwrap();
        }
        let Discovery::Found(found) = discover(&dir, false) else {
            panic!("not found")
        };
        assert_eq!(found.kind, NandKind::SplitFiles);
        assert_eq!(found.split.as_ref().unwrap().segment, SEG);
        assert_eq!(
            found.nintendo_dir.as_deref(),
            Some(dir.join("emuMMC/Alt/Nintendo").as_path())
        );
        assert!(
            !found.nintendo_present,
            "the paired Nintendo folder is named even when it does not exist yet"
        );
        std::fs::create_dir_all(dir.join("emuMMC/Alt/Nintendo")).unwrap();
        let Discovery::Found(found) = discover(&dir, false) else {
            panic!("not found")
        };
        assert!(found.nintendo_present);
        // A broken set is reported with the reason, not as "no emuMMC".
        std::fs::remove_file(folder.join("00")).unwrap();
        let Discovery::Broken(error) = discover(&dir, false) else {
            panic!("not broken")
        };
        assert_eq!(error.code, "gap");
    }

    #[test]
    fn a_card_with_a_partition_a_marker_and_a_sector_is_the_partition_layout() {
        let dir = temp("discover-raw");
        card(
            &dir,
            "[emummc]\nenabled=1\nsector=0x3a30000\npath=emuMMC/RAW1\nnintendo_path=emuMMC/RAW1/Nintendo\n",
        );
        std::fs::create_dir_all(dir.join("emuMMC/RAW1/Nintendo")).unwrap();
        std::fs::write(dir.join("emuMMC/RAW1/raw_based"), b"RAW1").unwrap();
        let Discovery::Found(found) = discover(&dir, true) else {
            panic!("not found")
        };
        assert_eq!(
            (found.kind, found.sector),
            (NandKind::RawPartition, Some(0x3a30000))
        );
        assert!(found.nintendo_present && found.split.is_none());
        // Without the partition the same files are a broken card, not a file-based one.
        let Discovery::Broken(error) = discover(&dir, false) else {
            panic!()
        };
        assert_eq!(error.code, "partition_missing");
        // A card with a partition and an ini but no marker folder keeps working the way it always did.
        let old = temp("discover-raw-old");
        card(&old, "[emummc]\nenabled=1\nsector=0x3a30000\n");
        let Discovery::Found(found) = discover(&old, true) else {
            panic!()
        };
        assert_eq!(found.kind, NandKind::RawPartition);
    }

    #[test]
    fn a_card_with_no_emummc_is_absent_and_odd_cards_are_named() {
        let dir = temp("discover-none");
        assert!(matches!(discover(&dir, false), Discovery::Absent));
        // An ini that is switched off and points nowhere is nothing to read.
        card(&dir, "[emummc]\nenabled=0\n");
        assert!(matches!(discover(&dir, false), Discovery::Absent));
        // An ini that points at a missing folder is a card that is not right.
        card(&dir, "[emummc]\nenabled=1\npath=emuMMC/SD00\n");
        let Discovery::Broken(error) = discover(&dir, false) else {
            panic!()
        };
        assert_eq!(error.code, "folder_missing");
        // A partition with no ini cannot be placed.
        let none = temp("discover-noini");
        let Discovery::Broken(error) = discover(&none, true) else {
            panic!()
        };
        assert_eq!(error.code, "no_ini");
        // Both markers do not say where the storage is.
        let both = temp("discover-both");
        card(&both, "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\n");
        std::fs::create_dir_all(both.join("emuMMC/SD00")).unwrap();
        std::fs::write(both.join("emuMMC/SD00/file_based"), b"").unwrap();
        std::fs::write(both.join("emuMMC/SD00/raw_based"), b"").unwrap();
        let Discovery::Broken(error) = discover(&both, true) else {
            panic!()
        };
        assert_eq!(error.code, "both_markers");
        // A path that leaves the card is never followed.
        let escape = temp("discover-escape");
        card(&escape, "[emummc]\nenabled=1\npath=../../etc\n");
        assert!(!matches!(discover(&escape, false), Discovery::Found(_)));
    }
}
