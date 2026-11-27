// ./src-tauri/src/core/overlay.rs
//! Copy-on-write overlay over a device or image, and the DELTA file it exports.
//! Operational Notes: the installer needs to change an emuMMC that lives on a card, but a 31 GB
//! image copy per install is slow and a direct write to a device is exactly what this project never
//! does. The overlay solves both: reads come from the base (a card or an image, opened READ-ONLY),
//! every write lands in 4 KiB pages of a private spill file, and the touched pages are exported as a
//! delta: a list of byte ranges with the SHA-256 of the old bytes and of the new bytes, plus the new
//! bytes. `tools/card/apply-delta.sh` (sudo, user-run) applies a delta to the card only when the card
//! still holds exactly the old bytes, writes an undo file first and verifies by read-back. The base
//! is never opened for writing here, so no bug in this module can modify a card.
//!
//! Memory: only an index (page number to spill slot, 16 bytes per touched page) lives in memory; page
//! data lives in the spill file. Reading touches the base only where the overlay has no page.
//!
//! Delta file layout (little endian): `"SSMDELT1"` (8), manifest length u64, the manifest as JSON,
//! zero padding up to the next multiple of 4096, then the data region: the new bytes of every range
//! in manifest order (`data_offset` is relative to the data region).
use super::deltaapply::DeviceReader;
use super::nand;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Granularity of the overlay and of delta ranges.
pub const PAGE: u64 = 4096;
pub const DELTA_MAGIC: &[u8; 8] = b"SSMDELT1";
/// Longest single range (pages are merged into ranges up to this many bytes).
const MAX_RANGE_BYTES: u64 = 64 << 20;
const CHUNK_PAGES: usize = 256;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn io_err(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.into())
}

fn open_new_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

// ---------------------------------------------------------------------------------------------
// The overlay

/// A read-only base plus a private page store. Implements neither `Read` nor `Write` itself: use
/// `OverlayShared::handle()` so several consumers can share one overlay.
pub struct OverlayDevice {
    /// The read-only base: positioned reads (aligned on raw Windows disks through `platform::rawio`).
    base: Box<dyn DeviceReader>,
    size: u64,
    /// Writes are allowed only inside `[window.0, window.1)`.
    window: (u64, u64),
    pages: BTreeMap<u64, u64>,
    spill: File,
    spill_path: PathBuf,
    next_slot: u64,
    track: Option<BTreeSet<u64>>,
}

impl OverlayDevice {
    /// Opens `base` read-only (a block device or an image file) and creates the spill file
    /// (owner-only, must not exist). Writes are limited to `window`, default the whole base.
    pub fn open(base: &Path, spill: &Path, window: Option<(u64, u64)>) -> Result<Self> {
        let mut file = crate::platform::rawio::open_reader(base)
            .with_context(|| format!("Unable to open {} for reading", base.display()))?;
        let size = file.size()?;
        if size == 0 {
            bail!("{} has size 0", base.display());
        }
        let spill_file = open_new_private(spill)
            .with_context(|| format!("Unable to create the spill file {}", spill.display()))?;
        Ok(Self {
            base: file,
            size,
            window: window.unwrap_or((0, size)),
            pages: BTreeMap::new(),
            spill: spill_file,
            spill_path: spill.to_path_buf(),
            next_slot: 0,
            track: None,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn window(&self) -> (u64, u64) {
        self.window
    }

    /// Number of pages that hold written data.
    pub fn touched_pages(&self) -> usize {
        self.pages.len()
    }

    /// Starts recording which base pages are read (for `write_read_pages_image`).
    pub fn track_reads(&mut self) {
        self.track.get_or_insert_with(BTreeSet::new);
    }

    pub fn tracked_pages(&self) -> usize {
        self.track.as_ref().map_or(0, BTreeSet::len)
    }

    fn page_len(&self, page: u64) -> usize {
        (self.size - page * PAGE).min(PAGE) as usize
    }

    fn read_base(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.base.read_at(offset, buf)?;
        if let Some(track) = &mut self.track
            && !buf.is_empty()
        {
            for page in offset / PAGE..=(offset + buf.len() as u64 - 1) / PAGE {
                track.insert(page);
            }
        }
        Ok(())
    }

    /// Reads up to `buf.len()` bytes at `pos`; stops at the end of the run (the overlay page or the
    /// stretch of base before the next overlay page), so callers loop as with any `Read`.
    pub fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<usize> {
        if pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let len = (buf.len() as u64).min(self.size - pos);
        let first = pos / PAGE;
        if let Some(&slot) = self.pages.get(&first) {
            let within = pos % PAGE;
            let n = len.min(PAGE - within) as usize;
            self.spill.seek(SeekFrom::Start(slot * PAGE + within))?;
            self.spill.read_exact(&mut buf[..n])?;
            return Ok(n);
        }
        let next = self
            .pages
            .range(first + 1..)
            .next()
            .map_or(u64::MAX, |(page, _)| page * PAGE);
        let n = len.min(next - pos) as usize;
        self.read_base(pos, &mut buf[..n])?;
        Ok(n)
    }

    /// Writes all of `buf` at `pos` into overlay pages (never to the base).
    pub fn write_at(&mut self, pos: u64, buf: &[u8]) -> io::Result<()> {
        let end = pos + buf.len() as u64;
        if end > self.size {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "write past the end of the device",
            ));
        }
        if !buf.is_empty() && (pos < self.window.0 || end > self.window.1) {
            return Err(io_err(format!(
                "write at {pos:#x}..{end:#x} is outside the allowed window {:#x}..{:#x}",
                self.window.0, self.window.1
            )));
        }
        let mut done = 0usize;
        while done < buf.len() {
            let at = pos + done as u64;
            let page = at / PAGE;
            let within = at % PAGE;
            let n = (buf.len() - done).min((PAGE - within) as usize);
            let slot = match self.pages.get(&page) {
                Some(&slot) => slot,
                None => {
                    let slot = self.next_slot;
                    self.next_slot += 1;
                    let mut data = vec![0u8; PAGE as usize];
                    if (n as u64) < PAGE {
                        let len = self.page_len(page);
                        self.read_base(page * PAGE, &mut data[..len])?;
                    }
                    self.spill.seek(SeekFrom::Start(slot * PAGE))?;
                    self.spill.write_all(&data)?;
                    self.pages.insert(page, slot);
                    slot
                }
            };
            self.spill.seek(SeekFrom::Start(slot * PAGE + within))?;
            self.spill.write_all(&buf[done..done + n])?;
            done += n;
        }
        Ok(())
    }

    /// Writes a sparse image with the same size as the base that holds only the base pages read so
    /// far (`track_reads` must have been on). A run replayed on this image behaves exactly like the
    /// run on the real device, which makes it a minimal rehearsal copy of a card.
    pub fn write_read_pages_image(&mut self, out: &Path) -> Result<usize> {
        let pages: Vec<u64> = self
            .track
            .as_ref()
            .ok_or_else(|| anyhow!("read tracking was not enabled"))?
            .iter()
            .copied()
            .collect();
        let mut image =
            open_new_private(out).with_context(|| format!("Unable to create {}", out.display()))?;
        image.set_len(self.size)?;
        let mut data = vec![0u8; PAGE as usize];
        for &page in &pages {
            let len = self.page_len(page);
            self.base.read_at(page * PAGE, &mut data[..len])?;
            image.seek(SeekFrom::Start(page * PAGE))?;
            image.write_all(&data[..len])?;
        }
        image.flush()?;
        Ok(pages.len())
    }
}

impl Drop for OverlayDevice {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.spill_path);
    }
}

/// An overlay several consumers can open handles on (the installer opens a fresh view for every
/// step, like it opens a file again for every step).
pub struct OverlayShared {
    inner: Mutex<OverlayDevice>,
}

impl OverlayShared {
    pub fn new(device: OverlayDevice) -> Self {
        Self {
            inner: Mutex::new(device),
        }
    }

    /// A view that reads and writes (writes go to the overlay, never to the base).
    pub fn handle(&self) -> OverlayHandle<'_> {
        OverlayHandle {
            shared: self,
            pos: 0,
            read_only: false,
        }
    }

    /// A view that refuses every write, like a file opened read-only: code that only looks (for
    /// example a free-space check, whose file system library may try to write an info sector back
    /// when it is dropped) must not change the overlay.
    pub fn handle_read_only(&self) -> OverlayHandle<'_> {
        OverlayHandle {
            shared: self,
            pos: 0,
            read_only: true,
        }
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut OverlayDevice) -> T) -> T {
        f(&mut self.inner.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// A `Read + Write + Seek` view of a shared overlay with its own position.
pub struct OverlayHandle<'a> {
    shared: &'a OverlayShared,
    pos: u64,
    read_only: bool,
}

impl Read for OverlayHandle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.pos;
        let n = self.shared.with(|d| d.read_at(pos, buf))?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Write for OverlayHandle<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.read_only {
            return Err(io_err("this view of the overlay is read-only"));
        }
        let pos = self.pos;
        self.shared.with(|d| d.write_at(pos, buf))?;
        self.pos += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for OverlayHandle<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let size = self.shared.with(|d| d.size());
        let target = match from {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::End(n) => i128::from(size) + i128::from(n),
            SeekFrom::Current(n) => i128::from(self.pos) + i128::from(n),
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

/// Either a plain file (an image) or a view of an overlay: what the installer opens.
pub enum Device<'a> {
    File(File),
    Overlay(OverlayHandle<'a>),
}

impl Read for Device<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Device::File(f) => f.read(buf),
            Device::Overlay(o) => o.read(buf),
        }
    }
}

impl Write for Device<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Device::File(f) => f.write(buf),
            Device::Overlay(o) => o.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Device::File(f) => f.flush(),
            Device::Overlay(o) => o.flush(),
        }
    }
}

impl Seek for Device<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        match self {
            Device::File(f) => f.seek(from),
            Device::Overlay(o) => o.seek(from),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The delta file

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeltaTarget {
    /// Label of the card's FAT partition the delta was built for (None for a bare image).
    pub label: Option<String>,
    /// "block_device" or "image_file".
    pub source: String,
    pub device_size: u64,
    /// Disk signature (MBR bytes 0x1b8..0x1bc) and a hash of the first sector: identity checks.
    pub mbr_signature: String,
    pub first_sector_sha256: String,
    /// Byte offset of the emuMMC's GPP on the device.
    pub base_offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeltaPartition {
    pub name: String,
    pub start: u64,
    pub len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeltaRange {
    pub offset: u64,
    pub length: u64,
    /// Offset of this range's new bytes inside the data region.
    pub data_offset: u64,
    pub old_sha256: String,
    pub new_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeltaManifest {
    pub format: u32,
    /// "install" (new bytes) or "undo" (the old bytes of a delta that was applied).
    pub kind: String,
    pub created: u64,
    pub tool: String,
    pub description: String,
    pub target: DeltaTarget,
    /// Ranges may only lie inside this window (the emuMMC's GPP).
    pub window: [u64; 2],
    pub partitions: Vec<DeltaPartition>,
    pub ranges: Vec<DeltaRange>,
    pub total_bytes: u64,
}

/// What the exporter needs to know about the target.
pub struct DeltaMeta {
    pub target: DeltaTarget,
    pub partitions: Vec<DeltaPartition>,
    pub description: String,
    pub created: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeltaSummary {
    pub ranges: usize,
    pub bytes: u64,
    pub pages_written: usize,
    /// Pages the installer wrote with exactly the bytes already on the base (left out).
    pub pages_unchanged: usize,
}

/// Identity of a device or image: size, disk signature and first-sector hash.
pub fn describe_target(
    path: &Path,
    label: Option<String>,
    base_offset: u64,
) -> Result<DeltaTarget> {
    let mut file = File::open(path)?;
    let size = file.seek(SeekFrom::End(0))?;
    let mut first = [0u8; 512];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut first)?;
    let block = std::fs::metadata(path)
        .map(|m| {
            #[cfg(unix)]
            {
                std::os::unix::fs::FileTypeExt::is_block_device(&m.file_type())
            }
            #[cfg(not(unix))]
            {
                let _ = m;
                false
            }
        })
        .unwrap_or(false);
    Ok(DeltaTarget {
        label,
        source: if block { "block_device" } else { "image_file" }.to_string(),
        device_size: size,
        mbr_signature: hex(&first[0x1b8..0x1bc]),
        first_sector_sha256: hex(&Sha256::digest(first)),
        base_offset,
    })
}

/// The partitions of the GPP at `base` (absolute byte ranges), read from the unencrypted GPT.
pub fn gpp_partitions(path: &Path, base: u64) -> Result<Vec<DeltaPartition>> {
    let mut file = File::open(path)?;
    Ok(nand::read_partitions(&mut file, base)?
        .into_iter()
        .map(|p| DeltaPartition {
            start: base + p.first_lba * 512,
            len: (p.last_lba + 1 - p.first_lba) * 512,
            name: p.name,
        })
        .collect())
}

struct Run {
    start_page: u64,
    pages: u64,
    old: Sha256,
    new: Sha256,
    length: u64,
}

impl OverlayDevice {
    /// Exports every page whose bytes differ from the base as a delta file (`out` must not exist).
    /// Pages written with identical bytes are left out.
    pub fn export_delta(&mut self, out: &Path, meta: DeltaMeta) -> Result<DeltaSummary> {
        let page_list: Vec<(u64, u64)> = self.pages.iter().map(|(p, s)| (*p, *s)).collect();
        let mut changed = vec![false; page_list.len()];
        let mut runs: Vec<(Run, u64)> = Vec::new();
        let mut current: Option<Run> = None;
        let mut data_offset = 0u64;
        let flush = |run: Option<Run>, runs: &mut Vec<(Run, u64)>, data_offset: &mut u64| {
            if let Some(run) = run {
                let at = *data_offset;
                *data_offset += run.length;
                runs.push((run, at));
            }
        };
        let mut index = 0;
        while index < page_list.len() {
            // A group of consecutive pages is compared with one base read.
            let first = page_list[index].0;
            let mut group = 1;
            while index + group < page_list.len()
                && group < CHUNK_PAGES
                && page_list[index + group].0 == first + group as u64
            {
                group += 1;
            }
            let start = first * PAGE;
            let end = ((first + group as u64) * PAGE).min(self.size);
            let mut old = vec![0u8; (end - start) as usize];
            self.base.read_at(start, &mut old)?;
            let mut new_page = vec![0u8; PAGE as usize];
            for k in 0..group {
                let (page, slot) = page_list[index + k];
                let len = self.page_len(page);
                self.spill.seek(SeekFrom::Start(slot * PAGE))?;
                self.spill.read_exact(&mut new_page[..len])?;
                let old_page = &old[k * PAGE as usize..k * PAGE as usize + len];
                if old_page == &new_page[..len] {
                    flush(current.take(), &mut runs, &mut data_offset);
                    continue;
                }
                changed[index + k] = true;
                let extend = current
                    .as_ref()
                    .is_some_and(|r| r.start_page + r.pages == page && r.length < MAX_RANGE_BYTES);
                if !extend {
                    flush(current.take(), &mut runs, &mut data_offset);
                    current = Some(Run {
                        start_page: page,
                        pages: 0,
                        old: Sha256::new(),
                        new: Sha256::new(),
                        length: 0,
                    });
                }
                let run = current.as_mut().expect("a run is open");
                run.old.update(old_page);
                run.new.update(&new_page[..len]);
                run.pages += 1;
                run.length += len as u64;
            }
            index += group;
        }
        flush(current.take(), &mut runs, &mut data_offset);

        let ranges: Vec<DeltaRange> = runs
            .into_iter()
            .map(|(run, at)| DeltaRange {
                offset: run.start_page * PAGE,
                length: run.length,
                data_offset: at,
                old_sha256: hex(&run.old.finalize()),
                new_sha256: hex(&run.new.finalize()),
            })
            .collect();
        let total_bytes = ranges.iter().map(|r| r.length).sum();
        let manifest = DeltaManifest {
            format: 1,
            kind: "install".to_string(),
            created: meta.created,
            tool: format!("switch-sd-mgr {}", env!("CARGO_PKG_VERSION")),
            description: meta.description,
            target: meta.target,
            window: [self.window.0, self.window.1],
            partitions: meta.partitions,
            ranges,
            total_bytes,
        };
        let summary = DeltaSummary {
            ranges: manifest.ranges.len(),
            bytes: total_bytes,
            pages_written: changed.iter().filter(|c| **c).count(),
            pages_unchanged: page_list.len() - changed.iter().filter(|c| **c).count(),
        };

        // The file is built under a temporary name and renamed when complete.
        if out.exists() {
            bail!("{} already exists", out.display());
        }
        let partial = PathBuf::from(format!("{}.partial", out.display()));
        let _ = std::fs::remove_file(&partial);
        let result = (|| -> Result<()> {
            let mut file = open_new_private(&partial)?;
            write_header(&mut file, &manifest)?;
            let mut new_page = vec![0u8; PAGE as usize];
            for (i, (page, slot)) in page_list.iter().enumerate() {
                if !changed[i] {
                    continue;
                }
                let len = self.page_len(*page);
                self.spill.seek(SeekFrom::Start(slot * PAGE))?;
                self.spill.read_exact(&mut new_page[..len])?;
                file.write_all(&new_page[..len])?;
            }
            file.flush()?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        std::fs::rename(&partial, out)?;
        Ok(summary)
    }
}

fn align_up(value: u64) -> u64 {
    value.div_ceil(PAGE) * PAGE
}

/// Writes magic, manifest length, manifest and padding to the start of the data region.
pub fn write_header<W: Write>(out: &mut W, manifest: &DeltaManifest) -> Result<()> {
    let json = serde_json::to_vec(manifest)?;
    out.write_all(DELTA_MAGIC)?;
    out.write_all(&(json.len() as u64).to_le_bytes())?;
    out.write_all(&json)?;
    let used = 16 + json.len() as u64;
    out.write_all(&vec![0u8; (align_up(used) - used) as usize])?;
    Ok(())
}

/// Reads the manifest of a delta or undo file and returns it with the file offset of the data region.
pub fn read_manifest(path: &Path) -> Result<(DeltaManifest, u64)> {
    let mut file =
        File::open(path).with_context(|| format!("Unable to open {}", path.display()))?;
    let mut head = [0u8; 16];
    file.read_exact(&mut head)
        .map_err(|_| anyhow!("{} is too short to be a delta file", path.display()))?;
    if &head[..8] != DELTA_MAGIC {
        bail!("{} is not a delta file (bad magic)", path.display());
    }
    let length = u64::from_le_bytes(head[8..16].try_into()?);
    if length == 0 || length > (256 << 20) {
        bail!("{}: implausible manifest length {length}", path.display());
    }
    let mut json = vec![0u8; length as usize];
    file.read_exact(&mut json)
        .map_err(|_| anyhow!("{} is truncated inside its manifest", path.display()))?;
    let manifest: DeltaManifest = serde_json::from_slice(&json).context("manifest is not valid")?;
    if manifest.format != 1 {
        bail!("unsupported delta format {}", manifest.format);
    }
    let data_start = align_up(16 + length);
    let file_len = file.metadata()?.len();
    let expect = data_start + manifest.ranges.iter().map(|r| r.length).sum::<u64>();
    if file_len != expect {
        bail!(
            "{} is {file_len} bytes but its manifest needs {expect}: truncated or damaged",
            path.display()
        );
    }
    check_ranges(&manifest)?;
    Ok((manifest, data_start))
}

/// Structural checks every consumer relies on: ranges inside the window, page aligned, in order,
/// non overlapping, and a consistent data layout.
pub fn check_ranges(manifest: &DeltaManifest) -> Result<()> {
    let [start, end] = manifest.window;
    let mut previous_end = 0u64;
    let mut data = 0u64;
    for (i, r) in manifest.ranges.iter().enumerate() {
        if r.offset % PAGE != 0 || r.length == 0 {
            bail!("range {i} is not page aligned or is empty");
        }
        let stop = r
            .offset
            .checked_add(r.length)
            .ok_or_else(|| anyhow!("range {i} overflows"))?;
        if r.offset < start || stop > end || stop > manifest.target.device_size {
            bail!(
                "range {i} ({:#x}..{stop:#x}) lies outside the allowed window",
                r.offset
            );
        }
        if r.offset < previous_end {
            bail!("range {i} overlaps or is out of order");
        }
        if r.data_offset != data {
            bail!("range {i} has an inconsistent data offset");
        }
        if r.old_sha256.len() != 64 || r.new_sha256.len() != 64 {
            bail!("range {i} has a malformed hash");
        }
        previous_end = stop;
        data += r.length;
    }
    Ok(())
}

/// Result of comparing a delta with a device or image.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct DeltaCheck {
    pub ranges: usize,
    /// Ranges that still hold the old bytes (ready to apply).
    pub holding_old: usize,
    /// Ranges that already hold the new bytes (applied).
    pub holding_new: usize,
    /// Ranges that hold neither: the device changed since the delta was built.
    pub mismatched: Vec<usize>,
}

impl DeltaCheck {
    pub fn ready(&self) -> bool {
        self.mismatched.is_empty() && self.holding_old == self.ranges
    }

    pub fn applied(&self) -> bool {
        self.mismatched.is_empty() && self.holding_new == self.ranges
    }
}

fn hash_range<R: Read + Seek>(device: &mut R, offset: u64, length: u64) -> Result<String> {
    device.seek(SeekFrom::Start(offset))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut left = length;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        device.read_exact(&mut buf[..n])?;
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(hex(&hasher.finalize()))
}

/// Read-only comparison of a delta with a device: which ranges still hold the old bytes.
pub fn check_delta<R: Read + Seek>(manifest: &DeltaManifest, device: &mut R) -> Result<DeltaCheck> {
    let mut check = DeltaCheck {
        ranges: manifest.ranges.len(),
        ..DeltaCheck::default()
    };
    for (i, r) in manifest.ranges.iter().enumerate() {
        let now = hash_range(device, r.offset, r.length)?;
        if now == r.old_sha256 {
            check.holding_old += 1;
        } else if now == r.new_sha256 {
            check.holding_new += 1;
        } else {
            check.mismatched.push(i);
        }
    }
    Ok(check)
}

/// Bytes and ranges per partition (by the partition holding the range's first byte; ranges that
/// leave their partition are counted under "spans"; bytes outside every partition under "other").
pub fn classify(manifest: &DeltaManifest) -> BTreeMap<String, (usize, u64)> {
    let mut out: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for r in &manifest.ranges {
        let home = manifest
            .partitions
            .iter()
            .find(|p| r.offset >= p.start && r.offset < p.start + p.len);
        let name = match home {
            Some(p) if r.offset + r.length <= p.start + p.len => p.name.clone(),
            Some(_) => "spans".to_string(),
            None => "other".to_string(),
        };
        let entry = out.entry(name).or_default();
        entry.0 += 1;
        entry.1 += r.length;
    }
    out
}

/// Reference implementation of "apply" on an image FILE, used by tests and by the harness that
/// compares the overlay route with a direct install. Never opens anything but a regular file.
pub fn apply_to_file(delta: &Path, target: &Path) -> Result<DeltaCheck> {
    let (manifest, data_start) = read_manifest(delta)?;
    if !std::fs::symlink_metadata(target)?.file_type().is_file() {
        bail!("{} is not a regular file", target.display());
    }
    let mut file = OpenOptions::new().read(true).write(true).open(target)?;
    let check = check_delta(&manifest, &mut file)?;
    if !check.ready() {
        bail!("the target does not hold the delta's old bytes (check: {check:?})");
    }
    let mut data = File::open(delta)?;
    let mut buf = vec![0u8; 1 << 20];
    for r in &manifest.ranges {
        data.seek(SeekFrom::Start(data_start + r.data_offset))?;
        file.seek(SeekFrom::Start(r.offset))?;
        let mut left = r.length;
        while left > 0 {
            let n = left.min(buf.len() as u64) as usize;
            data.read_exact(&mut buf[..n])?;
            file.write_all(&buf[..n])?;
            left -= n as u64;
        }
    }
    file.sync_all()?;
    check_delta(&manifest, &mut file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ssm-overlay-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Deterministic pseudo random numbers (no dependency).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn base_image(path: &Path, size: usize) -> Vec<u8> {
        let mut rng = Rng(7);
        let data: Vec<u8> = (0..size).map(|_| rng.next() as u8).collect();
        std::fs::write(path, &data).unwrap();
        data
    }

    fn meta(path: &Path) -> DeltaMeta {
        DeltaMeta {
            target: describe_target(path, Some("TEST".into()), 0).unwrap(),
            partitions: vec![DeltaPartition {
                name: "ALL".into(),
                start: 0,
                len: std::fs::metadata(path).unwrap().len(),
            }],
            description: "test".into(),
            created: 1,
        }
    }

    #[test]
    fn reads_and_writes_match_a_plain_buffer_and_never_touch_the_base() {
        let d = dir("model");
        let base = d.join("base.img");
        // An odd size: the last page is partial.
        let mut model = base_image(&base, 1_048_576 + 512 * 3);
        let original = model.clone();
        let mut dev = OverlayDevice::open(&base, &d.join("spill"), None).unwrap();
        let mut rng = Rng(99);
        for _ in 0..400 {
            let len = 1 + rng.below(9000) as usize;
            let pos = rng.below(model.len() as u64 - len as u64) as usize;
            if rng.below(2) == 0 {
                let data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
                dev.write_at(pos as u64, &data).unwrap();
                model[pos..pos + len].copy_from_slice(&data);
            } else {
                let mut got = vec![0u8; len];
                let mut at = 0;
                while at < len {
                    let n = dev.read_at((pos + at) as u64, &mut got[at..]).unwrap();
                    assert!(n > 0);
                    at += n;
                }
                assert_eq!(got, model[pos..pos + len], "read at {pos}");
            }
        }
        // The very end of the device (partial last page) is writable and readable.
        dev.write_at(model.len() as u64 - 5, b"ABCDE").unwrap();
        let tail = model.len() - 5;
        model[tail..].copy_from_slice(b"ABCDE");
        let mut all = vec![0u8; model.len()];
        let mut at = 0;
        while at < all.len() {
            at += dev.read_at(at as u64, &mut all[at..]).unwrap();
        }
        assert_eq!(all, model);
        assert_eq!(
            std::fs::read(&base).unwrap(),
            original,
            "the base must stay untouched"
        );
        assert!(dev.write_at(model.len() as u64 - 2, b"xyz").is_err());
        drop(dev);
        assert!(
            !d.join("spill").exists(),
            "the spill file is removed on drop"
        );
    }

    #[test]
    fn writes_outside_the_window_are_refused() {
        let d = dir("window");
        let base = d.join("base.img");
        base_image(&base, 64 * 1024);
        let mut dev = OverlayDevice::open(&base, &d.join("spill"), Some((8192, 16384))).unwrap();
        assert!(dev.write_at(4096, b"x").is_err());
        assert!(dev.write_at(16384, b"x").is_err());
        assert!(dev.write_at(8190, &[0u8; 4]).is_err());
        dev.write_at(8192, b"ok").unwrap();
        assert_eq!(dev.touched_pages(), 1);
    }

    #[test]
    fn a_spill_file_is_never_overwritten() {
        let d = dir("spill");
        let base = d.join("base.img");
        base_image(&base, 8192);
        std::fs::write(d.join("spill"), b"x").unwrap();
        assert!(OverlayDevice::open(&base, &d.join("spill"), None).is_err());
    }

    #[test]
    fn a_delta_holds_only_changed_pages_and_applies_exactly() {
        let d = dir("delta");
        let base = d.join("base.img");
        let mut model = base_image(&base, 40 * PAGE as usize);
        let mut dev = OverlayDevice::open(&base, &d.join("spill"), None).unwrap();
        // Two adjacent pages, one distant page, and a page rewritten with identical bytes.
        let a = vec![0xAAu8; 2 * PAGE as usize];
        dev.write_at(3 * PAGE, &a).unwrap();
        model[3 * PAGE as usize..5 * PAGE as usize].copy_from_slice(&a);
        dev.write_at(20 * PAGE + 100, b"hello").unwrap();
        model[20 * PAGE as usize + 100..20 * PAGE as usize + 105].copy_from_slice(b"hello");
        let same = model[30 * PAGE as usize..31 * PAGE as usize].to_vec();
        dev.write_at(30 * PAGE, &same).unwrap();
        let out = d.join("x.delta");
        let summary = dev.export_delta(&out, meta(&base)).unwrap();
        assert_eq!(
            summary.ranges, 2,
            "adjacent pages merge, identical pages are dropped"
        );
        assert_eq!(summary.pages_written, 3);
        assert_eq!(summary.pages_unchanged, 1);
        assert_eq!(summary.bytes, 3 * PAGE);
        let (manifest, _) = read_manifest(&out).unwrap();
        assert_eq!(manifest.ranges[0].offset, 3 * PAGE);
        assert_eq!(manifest.ranges[0].length, 2 * PAGE);
        assert_eq!(classify(&manifest)["ALL"], (2, 3 * PAGE));
        // The same delta refuses to be overwritten.
        assert!(dev.export_delta(&out, meta(&base)).is_err());

        let copy = d.join("copy.img");
        std::fs::copy(&base, &copy).unwrap();
        let before = check_delta(&manifest, &mut File::open(&copy).unwrap()).unwrap();
        assert!(before.ready());
        let after = apply_to_file(&out, &copy).unwrap();
        assert!(after.applied());
        assert_eq!(std::fs::read(&copy).unwrap(), model);
        // Applying twice is refused: the target no longer holds the old bytes.
        assert!(apply_to_file(&out, &copy).is_err());
    }

    #[test]
    fn a_changed_byte_makes_the_check_fail_and_a_truncated_delta_is_refused() {
        let d = dir("mismatch");
        let base = d.join("base.img");
        base_image(&base, 16 * PAGE as usize);
        let mut dev = OverlayDevice::open(&base, &d.join("spill"), None).unwrap();
        dev.write_at(2 * PAGE, &[1u8; 100]).unwrap();
        let out = d.join("x.delta");
        dev.export_delta(&out, meta(&base)).unwrap();
        let copy = d.join("copy.img");
        std::fs::copy(&base, &copy).unwrap();
        let mut bytes = std::fs::read(&copy).unwrap();
        bytes[2 * PAGE as usize + 7] ^= 0xff;
        std::fs::write(&copy, &bytes).unwrap();
        let err = apply_to_file(&out, &copy).unwrap_err().to_string();
        assert!(err.contains("does not hold"), "{err}");
        assert_eq!(
            std::fs::read(&copy).unwrap(),
            bytes,
            "a refused apply writes nothing"
        );
        // Truncation and a wrong magic are detected.
        let delta = std::fs::read(&out).unwrap();
        std::fs::write(d.join("t.delta"), &delta[..delta.len() - 1]).unwrap();
        assert!(read_manifest(&d.join("t.delta")).is_err());
        let mut bad = delta.clone();
        bad[0] = b'X';
        std::fs::write(d.join("m.delta"), &bad).unwrap();
        assert!(read_manifest(&d.join("m.delta")).is_err());
    }

    #[test]
    fn reads_are_tracked_and_replayed_on_a_minimal_image() {
        let d = dir("track");
        let base = d.join("base.img");
        let model = base_image(&base, 64 * PAGE as usize);
        let mut dev = OverlayDevice::open(&base, &d.join("spill"), None).unwrap();
        dev.track_reads();
        let mut buf = vec![0u8; 4000];
        dev.read_at(10 * PAGE + 4000, &mut buf).unwrap();
        dev.write_at(40 * PAGE + 1, b"x").unwrap();
        let min = d.join("min.img");
        let pages = dev.write_read_pages_image(&min).unwrap();
        // Pages 10 and 11 from the read (it starts 96 bytes before the end of page 10), page 40
        // from the read-modify-write of the partial page.
        assert_eq!(pages, 3);
        let image = std::fs::read(&min).unwrap();
        assert_eq!(image.len(), model.len());
        for page in [10usize, 11, 40] {
            let range = page * 4096..(page + 1) * 4096;
            assert_eq!(image[range.clone()], model[range], "page {page}");
        }
        assert!(image[12 * 4096..13 * 4096].iter().all(|b| *b == 0));
    }

    fn python() -> Option<PathBuf> {
        std::process::Command::new("python3")
            .arg("--version")
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/card/apply-delta.py");
        script.exists().then_some(script)
    }

    fn run_apply(script: &Path, args: &[&str]) -> std::process::Output {
        std::process::Command::new("python3")
            .arg("-I")
            .arg(script)
            .args(args)
            .output()
            .unwrap()
    }

    #[test]
    fn the_apply_tool_and_the_undo_file_agree_with_the_rust_side() {
        let Some(script) = python() else {
            return;
        };
        let d = dir("python");
        let base = d.join("base.img");
        let mut model = base_image(&base, 64 * PAGE as usize);
        let original = model.clone();
        let mut dev = OverlayDevice::open(&base, &d.join("spill"), None).unwrap();
        let payload = vec![0x5Au8; 3 * PAGE as usize + 17];
        dev.write_at(7 * PAGE + 3, &payload).unwrap();
        model[7 * PAGE as usize + 3..7 * PAGE as usize + 3 + payload.len()]
            .copy_from_slice(&payload);
        dev.write_at(50 * PAGE, b"tail").unwrap();
        model[50 * PAGE as usize..50 * PAGE as usize + 4].copy_from_slice(b"tail");
        let delta = d.join("x.delta");
        dev.export_delta(&delta, meta(&base)).unwrap();
        let (manifest, _) = read_manifest(&delta).unwrap();
        let size = std::fs::metadata(&base).unwrap().len();
        let window = format!("0:{size}");
        let target = d.join("target.img");
        std::fs::copy(&base, &target).unwrap();
        let undo = d.join("undo.delta");
        let args = |delta: &Path, undo: &Path| {
            vec![
                "apply".to_string(),
                delta.display().to_string(),
                "--device".into(),
                target.display().to_string(),
                "--window".into(),
                window.clone(),
                "--undo-out".into(),
                undo.display().to_string(),
                "--allow-regular-file".into(),
            ]
        };
        let a = args(&delta, &undo);
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        let out = run_apply(&script, &refs);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            model,
            "python applied the same bytes"
        );
        assert!(
            check_delta(&manifest, &mut File::open(&target).unwrap())
                .unwrap()
                .applied()
        );
        // The undo file is a delta in the same format and restores the original byte for byte.
        let (undo_manifest, _) = read_manifest(&undo).unwrap();
        assert_eq!(undo_manifest.kind, "undo");
        let back = args(&undo, &d.join("undo2.delta"));
        let refs: Vec<&str> = back.iter().map(String::as_str).collect();
        let out = run_apply(&script, &refs);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(std::fs::read(&target).unwrap(), original);
        // A second apply of the install delta after a change is refused and writes nothing.
        let mut changed = original.clone();
        changed[7 * PAGE as usize + 100] ^= 1;
        std::fs::write(&target, &changed).unwrap();
        let a = args(&delta, &d.join("undo3.delta"));
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        let out = run_apply(&script, &refs);
        assert!(!out.status.success());
        assert_eq!(std::fs::read(&target).unwrap(), changed);
        assert!(
            !d.join("undo3.delta").exists(),
            "no undo file for a refused apply"
        );
        // A window that does not contain the ranges is refused too.
        std::fs::write(&target, &original).unwrap();
        let mut narrow = args(&delta, &d.join("undo4.delta"));
        let i = narrow.iter().position(|a| a == "--window").unwrap();
        narrow[i + 1] = format!("0:{}", 8 * PAGE);
        let refs: Vec<&str> = narrow.iter().map(String::as_str).collect();
        assert!(!run_apply(&script, &refs).status.success());
        assert_eq!(std::fs::read(&target).unwrap(), original);
    }

    #[test]
    fn a_read_only_view_refuses_writes_and_leaves_the_overlay_unchanged() {
        let d = dir("readonly");
        let base = d.join("base.img");
        base_image(&base, 16 * PAGE as usize);
        let shared =
            OverlayShared::new(OverlayDevice::open(&base, &d.join("spill"), None).unwrap());
        let mut view = shared.handle_read_only();
        let mut buf = [0u8; 8];
        view.read_exact(&mut buf).unwrap();
        assert!(view.write(b"x").is_err());
        assert!(view.write_all(b"x").is_err());
        assert_eq!(shared.with(|d| d.touched_pages()), 0);
        let mut rw = shared.handle();
        rw.write_all(b"y").unwrap();
        assert_eq!(shared.with(|d| d.touched_pages()), 1);
    }
}
