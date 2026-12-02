// ./src-tauri/src/core/deltaapply.rs
//! Applies a delta file (built by `install --delta-out`) to a card, or undoes it. This is the only
//! writer: it replaced the shell and Python tools the first hardware labs used.
//! Operational Notes: this is the only code in the project that changes a card from an install, so it
//! is strict. Every gate runs BEFORE the first byte is written: the device must be a block device
//! (a regular file only for tests), its size, disk signature and first sector must match the delta's
//! target, the partition table read from the bytes must still contain the emuMMC partition at the
//! delta's window, every range must lie inside that window, every range must still hold exactly the
//! old bytes the delta was computed from, and (new) the delta's own data must hash to what its
//! manifest says. The undo file (the same format with old and new swapped) is written owner-only,
//! flushed and re-parsed before the card changes. After the write the card is read back through a
//! fresh reader and hashed. Nothing outside the listed ranges is written. Applying an undo file with
//! the same function restores the card.
//!
//! Device access goes through two small traits so the very same code runs against a real card (see
//! `platform::rawio`) and against a regular file in tests; there is no second, test-only code path.
use super::overlay::{DeltaManifest, DeltaRange, PAGE, check_ranges, read_manifest, write_header};
use crate::platform::{GateCode, GateError, parse_mbr};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

type Result<T> = std::result::Result<T, GateError>;

const CHUNK: usize = 1 << 20;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn io_error(context: &str, error: io::Error) -> GateError {
    GateError::new(GateCode::Io, format!("{context}: {error}"))
}

// ---------------------------------------------------------------------------------------------
// Device access

/// Read access to a device or image.
pub trait DeviceReader {
    fn size(&mut self) -> io::Result<u64>;
    /// Fills `buf` exactly from `offset`; a short read is an error.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    /// True for a block device (or the platform's raw-disk equivalent).
    fn is_block_device(&self) -> bool;
    /// Asks the system to forget cached pages so the next read comes from the medium (best effort).
    fn drop_cache(&mut self) {}
}

/// The one guarded write handle.
pub trait DeviceWriter {
    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()>;
    /// Flushes to the medium.
    fn sync(&mut self) -> io::Result<()>;
}

pub type ReaderFactory<'a> = &'a dyn Fn() -> io::Result<Box<dyn DeviceReader>>;
pub type WriterFactory<'a> = &'a dyn Fn() -> io::Result<Box<dyn DeviceWriter>>;
/// Creates the undo file (exclusive, owner-only); the elevated process substitutes one that creates it
/// with the invoking user's permissions.
pub type FileCreator<'a> = &'a dyn Fn(&Path) -> io::Result<File>;

#[cfg(unix)]
pub(crate) fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
pub(crate) fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
    while !buf.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(file, buf, offset)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn write_all_at(file: &File, offset: u64, data: &[u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, offset)
}

#[cfg(windows)]
pub(crate) fn write_all_at(file: &File, mut offset: u64, mut data: &[u8]) -> io::Result<()> {
    while !data.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, data, offset)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        offset += n as u64;
        data = &data[n..];
    }
    Ok(())
}

/// A regular file or a block device opened through the standard library.
pub struct FileDevice {
    file: File,
    block: bool,
}

impl FileDevice {
    pub fn open_read(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let block = is_block(&file.metadata()?);
        Ok(Self { file, block })
    }

    pub fn open_write(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let block = is_block(&file.metadata()?);
        Ok(Self { file, block })
    }

    pub fn from_file(file: File, block: bool) -> Self {
        Self { file, block }
    }
}

fn is_block(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileTypeExt::is_block_device(&meta.file_type())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

impl DeviceReader for FileDevice {
    fn size(&mut self) -> io::Result<u64> {
        self.file.seek(SeekFrom::End(0))
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        read_exact_at(&self.file, offset, buf)
    }

    fn is_block_device(&self) -> bool {
        self.block
    }

    fn drop_cache(&mut self) {
        crate::platform::rawio::drop_cache(&self.file);
    }
}

impl DeviceWriter for FileDevice {
    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        write_all_at(&self.file, offset, data)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_all()?;
        crate::platform::rawio::drop_cache(&self.file);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Options and reports

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApplyPhase {
    Checking,
    SavingUndo,
    Writing,
    Verifying,
    Done,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyProgress {
    pub phase: ApplyPhase,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApplyStatus {
    /// The delta was written and read back.
    Applied,
    /// Every range already held the new bytes: nothing to do.
    AlreadyApplied,
    /// Every gate passed; nothing was written (dry run).
    DryRun,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyReport {
    pub status: ApplyStatus,
    pub ranges: usize,
    pub bytes: u64,
    pub holding_old: usize,
    pub holding_new: usize,
    pub undo_file: Option<String>,
    pub verified: bool,
    pub window: [u64; 2],
    pub description: String,
    pub kind: String,
}

pub struct ApplyOptions<'a> {
    /// The bytes the delta may touch: the emuMMC partition of the card.
    pub window: (u64, u64),
    /// Accept a regular file instead of a block device (tests only; never set by the privileged path).
    pub allow_regular_file: bool,
    /// Require that the partition table read from the device contains an emuMMC (0xe0) partition
    /// exactly at `window` (real cards; off for plain test files that have no partition table).
    pub require_mbr_window: bool,
    pub dry_run: bool,
    /// Where the undo file goes; required unless `dry_run`.
    pub undo_out: Option<&'a Path>,
    pub create_file: Option<FileCreator<'a>>,
    pub progress: Option<&'a mut dyn FnMut(&ApplyProgress)>,
    /// Checked before the first write only: once writing has begun the apply completes (or the undo
    /// file restores the card).
    pub cancel: Option<&'a AtomicBool>,
}

impl<'a> ApplyOptions<'a> {
    pub fn new(window: (u64, u64)) -> Self {
        Self {
            window,
            allow_regular_file: false,
            require_mbr_window: true,
            dry_run: false,
            undo_out: None,
            create_file: None,
            progress: None,
            cancel: None,
        }
    }

    fn report(&mut self, phase: ApplyPhase, done: u64, total: u64) {
        if let Some(p) = self.progress.as_deref_mut() {
            p(&ApplyProgress {
                phase,
                bytes_done: done,
                bytes_total: total,
            });
        }
    }

    fn check_cancel(&self) -> Result<()> {
        if self.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(GateError::new(
                GateCode::Cancelled,
                "cancelled before anything was written",
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Gates that need the device

fn hash_device_range(dev: &mut dyn DeviceReader, offset: u64, length: u64) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    while done < length {
        let n = (length - done).min(CHUNK as u64) as usize;
        dev.read_at(offset + done, &mut buf[..n])
            .map_err(|e| io_error(&format!("short read at {:#x}", offset + done), e))?;
        hasher.update(&buf[..n]);
        done += n as u64;
    }
    Ok(hex(&hasher.finalize()))
}

/// Size, disk signature, first sector and (for real cards) the partition table.
pub fn check_identity(
    dev: &mut dyn DeviceReader,
    manifest: &DeltaManifest,
    options: &ApplyOptions<'_>,
) -> Result<()> {
    let target = &manifest.target;
    let size = dev.size().map_err(|e| io_error("reading the size", e))?;
    if size != target.device_size {
        return Err(GateError::new(
            GateCode::SizeMismatch,
            format!(
                "device size {size} differs from the delta's target {}",
                target.device_size
            ),
        ));
    }
    let mut first = [0u8; 512];
    dev.read_at(0, &mut first)
        .map_err(|e| io_error("reading the first sector", e))?;
    if hex(&first[0x1b8..0x1bc]) != target.mbr_signature {
        return Err(GateError::new(
            GateCode::SignatureMismatch,
            "the disk signature differs from the delta's target: this is a different card",
        ));
    }
    if hex(&Sha256::digest(first)) != target.first_sector_sha256 {
        return Err(GateError::new(
            GateCode::FirstSectorMismatch,
            "the first sector differs from the delta's target: the card was repartitioned",
        ));
    }
    if options.require_mbr_window {
        let ok = parse_mbr(&first).is_some_and(|parts| {
            parts.iter().any(|p| {
                p.mbr_type == crate::platform::EMUMMC_MBR_TYPE
                    && (p.start_bytes, p.start_bytes + p.size_bytes) == options.window
            })
        });
        if !ok {
            return Err(GateError::new(
                GateCode::PartitionTableMismatch,
                "the partition table on the card has no emuMMC partition at the permitted window",
            ));
        }
    }
    Ok(())
}

fn enforce_window(manifest: &DeltaManifest, window: (u64, u64)) -> Result<()> {
    for (i, r) in manifest.ranges.iter().enumerate() {
        if r.offset < window.0 || r.offset + r.length > window.1 {
            return Err(GateError::new(
                GateCode::OutsideWindow,
                format!(
                    "range {i} lies outside the permitted window {:#x}..{:#x}",
                    window.0, window.1
                ),
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
struct Classified {
    old: usize,
    new: usize,
    bad: Vec<usize>,
}

fn classify_ranges(dev: &mut dyn DeviceReader, manifest: &DeltaManifest) -> Result<Classified> {
    let mut out = Classified::default();
    for (i, r) in manifest.ranges.iter().enumerate() {
        let now = hash_device_range(dev, r.offset, r.length)?;
        if now == r.old_sha256 {
            out.old += 1;
        } else if now == r.new_sha256 {
            out.new += 1;
        } else {
            out.bad.push(i);
        }
    }
    Ok(out)
}

fn damaged(error: impl std::fmt::Display) -> GateError {
    GateError::new(GateCode::DeltaDamaged, error.to_string())
}

/// Loads and structurally validates a delta file, mapping failures to `delta_damaged`.
pub fn load_delta(path: &Path) -> Result<(DeltaManifest, u64)> {
    let (manifest, data_start) = read_manifest(path).map_err(damaged)?;
    check_ranges(&manifest).map_err(damaged)?;
    Ok((manifest, data_start))
}

/// Hashes the delta file's own data region against the manifest, before anything is written.
pub fn verify_delta_data(delta: &Path, manifest: &DeltaManifest, data_start: u64) -> Result<()> {
    let mut file = File::open(delta).map_err(|e| io_error("opening the delta", e))?;
    let mut buf = vec![0u8; CHUNK];
    for (i, r) in manifest.ranges.iter().enumerate() {
        file.seek(SeekFrom::Start(data_start + r.data_offset))
            .map_err(|e| io_error("seeking in the delta", e))?;
        let mut hasher = Sha256::new();
        let mut left = r.length;
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            file.read_exact(&mut buf[..n])
                .map_err(|_| damaged("the delta file ended early"))?;
            hasher.update(&buf[..n]);
            left -= n as u64;
        }
        if hex(&hasher.finalize()) != r.new_sha256 {
            return Err(damaged(format!(
                "range {i} of the delta file does not match its recorded hash"
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Undo file

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// The undo delta: the same ranges with old and new hashes swapped and the current bytes as data.
pub fn undo_manifest(manifest: &DeltaManifest) -> DeltaManifest {
    let mut undo = manifest.clone();
    undo.kind = "undo".to_string();
    undo.description = format!("undo of: {}", manifest.description);
    undo.ranges = manifest
        .ranges
        .iter()
        .map(|r| DeltaRange {
            old_sha256: r.new_sha256.clone(),
            new_sha256: r.old_sha256.clone(),
            ..r.clone()
        })
        .collect();
    undo
}

fn write_undo(
    dev: &mut dyn DeviceReader,
    manifest: &DeltaManifest,
    path: &Path,
    create: &dyn Fn(&Path) -> io::Result<File>,
) -> Result<()> {
    let mut out = create(path).map_err(|e| {
        GateError::new(
            GateCode::UndoPath,
            format!("cannot create the undo file {}: {e}", path.display()),
        )
    })?;
    let result = (|| -> Result<()> {
        write_header(&mut out, &undo_manifest(manifest))
            .map_err(|e| GateError::new(GateCode::Io, format!("writing the undo header: {e}")))?;
        let mut buf = vec![0u8; CHUNK];
        for r in &manifest.ranges {
            let mut hasher = Sha256::new();
            let mut done = 0u64;
            while done < r.length {
                let n = (r.length - done).min(CHUNK as u64) as usize;
                dev.read_at(r.offset + done, &mut buf[..n])
                    .map_err(|e| io_error("short read while writing the undo file", e))?;
                hasher.update(&buf[..n]);
                out.write_all(&buf[..n])
                    .map_err(|e| io_error("writing the undo file", e))?;
                done += n as u64;
            }
            if hex(&hasher.finalize()) != r.old_sha256 {
                return Err(GateError::new(
                    GateCode::CardChanged,
                    "the device changed while the undo file was written",
                ));
            }
        }
        out.sync_all()
            .map_err(|e| io_error("flushing the undo file", e))
    })();
    drop(out);
    if let Err(error) = result {
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    // The undo file must parse and have the right size before the card is touched.
    load_delta(path).map(|_| ()).inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

// ---------------------------------------------------------------------------------------------
// The apply

/// Applies `delta` to the device behind `open_reader`/`open_writer`.
///
/// Gate order (every one before the first write): window containment, undo path free, delta data
/// hashes, block device, identity (size, signature, first sector, partition table), every range holds
/// the old bytes. Then the undo file, then the write, a flush, and a read-back through a fresh reader.
pub fn apply_delta(
    delta: &Path,
    open_reader: ReaderFactory<'_>,
    open_writer: WriterFactory<'_>,
    mut options: ApplyOptions<'_>,
) -> Result<ApplyReport> {
    let (manifest, data_start) = load_delta(delta)?;
    enforce_window(&manifest, options.window)?;
    if manifest.ranges.is_empty() {
        return Err(damaged("the delta has no ranges"));
    }
    if !options.dry_run {
        let undo = options
            .undo_out
            .ok_or_else(|| GateError::new(GateCode::UndoPath, "an undo file path is required"))?;
        if undo.exists() {
            return Err(GateError::new(
                GateCode::UndoPath,
                format!("{} already exists", undo.display()),
            ));
        }
    }
    let total: u64 = manifest.ranges.iter().map(|r| r.length).sum();
    options.report(ApplyPhase::Checking, 0, total);
    options.check_cancel()?;
    verify_delta_data(delta, &manifest, data_start)?;
    let mut dev = open_reader().map_err(|e| io_error("opening the device for reading", e))?;
    if !dev.is_block_device() && !options.allow_regular_file {
        return Err(GateError::new(
            GateCode::NotBlockDevice,
            "the target is not a block device",
        ));
    }
    check_identity(dev.as_mut(), &manifest, &options)?;
    let state = classify_ranges(dev.as_mut(), &manifest)?;
    let count = manifest.ranges.len();
    let mut report = ApplyReport {
        status: ApplyStatus::Applied,
        ranges: count,
        bytes: total,
        holding_old: state.old,
        holding_new: state.new,
        undo_file: options.undo_out.map(|p| p.display().to_string()),
        verified: false,
        window: [options.window.0, options.window.1],
        description: manifest.description.clone(),
        kind: manifest.kind.clone(),
    };
    if !state.bad.is_empty() {
        return Err(GateError::new(
            GateCode::CardChanged,
            format!(
                "{} of {count} range(s) hold neither the old nor the new bytes: the card changed since the delta was built (first: range {}); nothing was written",
                state.bad.len(),
                state.bad[0]
            ),
        ));
    }
    if state.new == count {
        report.status = ApplyStatus::AlreadyApplied;
        report.undo_file = None;
        report.verified = true;
        return Ok(report);
    }
    if state.old != count {
        return Err(GateError::new(
            GateCode::PartialApply,
            format!(
                "only {} of {count} range(s) hold the old bytes and {} hold the new bytes: a partial apply; nothing was written",
                state.old, state.new
            ),
        ));
    }
    if options.dry_run {
        report.status = ApplyStatus::DryRun;
        report.undo_file = None;
        return Ok(report);
    }
    let undo_path: PathBuf = options.undo_out.expect("checked above").to_path_buf();
    options.report(ApplyPhase::SavingUndo, 0, total);
    let default_create: &dyn Fn(&Path) -> io::Result<File> = &create_private_file;
    let create = options.create_file.unwrap_or(default_create);
    write_undo(dev.as_mut(), &manifest, &undo_path, create)?;
    options.check_cancel().inspect_err(|_| {
        let _ = std::fs::remove_file(&undo_path);
    })?;
    drop(dev);

    // Write phase: the only place a device is opened for writing.
    let mut writer = open_writer().map_err(|e| {
        let _ = std::fs::remove_file(&undo_path);
        GateError::new(
            GateCode::NeedsAdministrator,
            format!("cannot open the card for writing (administrator rights are needed): {e}"),
        )
    })?;
    let mut data = File::open(delta).map_err(|e| io_error("opening the delta", e))?;
    let mut buf = vec![0u8; CHUNK];
    let mut written = 0u64;
    for r in &manifest.ranges {
        data.seek(SeekFrom::Start(data_start + r.data_offset))
            .map_err(|e| io_error("seeking in the delta", e))?;
        let mut done = 0u64;
        while done < r.length {
            let n = (r.length - done).min(CHUNK as u64) as usize;
            data.read_exact(&mut buf[..n])
                .map_err(|_| damaged("the delta file ended early"))?;
            writer.write_at(r.offset + done, &buf[..n]).map_err(|e| {
                GateError::new(
                    GateCode::Io,
                    format!(
                        "write failed after {written} bytes: {e}; apply the undo file {} to restore",
                        undo_path.display()
                    ),
                )
            })?;
            done += n as u64;
            written += n as u64;
            options.report(ApplyPhase::Writing, written, total);
        }
    }
    writer
        .sync()
        .map_err(|e| io_error("flushing the card", e))?;
    drop(writer);

    // Verify phase: a fresh read of every range.
    options.report(ApplyPhase::Verifying, 0, total);
    let mut check =
        open_reader().map_err(|e| io_error("reopening the card for verification", e))?;
    check.drop_cache();
    let after = classify_ranges(check.as_mut(), &manifest)?;
    if after.new != count {
        return Err(GateError::new(
            GateCode::VerifyFailed,
            format!(
                "VERIFY FAILED: {} range(s) do not read back as written; apply {} to restore",
                count - after.new,
                undo_path.display()
            ),
        ));
    }
    options.report(ApplyPhase::Done, total, total);
    report.holding_old = 0;
    report.holding_new = count;
    report.verified = true;
    Ok(report)
}

/// Applies a delta to a regular FILE (tests, rehearsals): the same code as a real card with the
/// block-device and partition-table gates relaxed. Never used for cards.
pub fn apply_delta_to_file(
    delta: &Path,
    target: &Path,
    undo_out: Option<&Path>,
    dry_run: bool,
) -> Result<ApplyReport> {
    // The files of a file-based emuMMC are one storage, not one image: a delta for it is applied to the whole set (never to a single part).
    if super::nandstore::names_a_set(target) {
        return super::filebased::apply_to_set(delta, target, undo_out, dry_run);
    }
    let meta =
        std::fs::symlink_metadata(target).map_err(|e| io_error("inspecting the target", e))?;
    if !meta.file_type().is_file() {
        return Err(GateError::new(
            GateCode::NotBlockDevice,
            format!("{} is not a regular file", target.display()),
        ));
    }
    let (manifest, _) = load_delta(delta)?;
    let mut options = ApplyOptions::new((manifest.window[0], manifest.window[1]));
    options.allow_regular_file = true;
    options.require_mbr_window = false;
    options.dry_run = dry_run;
    options.undo_out = undo_out;
    let t = target.to_path_buf();
    let t2 = t.clone();
    apply_delta(
        delta,
        &move || Ok(Box::new(FileDevice::open_read(&t)?) as Box<dyn DeviceReader>),
        &move || Ok(Box::new(FileDevice::open_write(&t2)?) as Box<dyn DeviceWriter>),
        options,
    )
}

// ---------------------------------------------------------------------------------------------
// Hashing a device range (the `device-hash` command)

/// SHA-256 of `length` bytes (or to the end) from `start` of a file or device, failing loudly on a
/// short read or an empty read (the hash of empty input is easy to mistake for a real mismatch).
pub fn hash_path_range(path: &Path, start: u64, length: Option<u64>) -> Result<(String, u64)> {
    let mut dev = FileDevice::open_read(path).map_err(|e| io_error("opening", e))?;
    let size = dev.size().map_err(|e| io_error("reading the size", e))?;
    let end = match length {
        Some(l) => start.checked_add(l).filter(|e| *e <= size).ok_or_else(|| {
            GateError::new(
                GateCode::Io,
                format!("short read: wanted {l} bytes from {start:#x}, the device has {size}"),
            )
        })?,
        None => size,
    };
    if end <= start {
        return Err(GateError::new(
            GateCode::Io,
            "read nothing: wrong device, wrong offset, or the card was removed",
        ));
    }
    let digest = hash_device_range(&mut dev, start, end - start)?;
    Ok((digest, end - start))
}

/// Page size shared with the overlay (re-exported for callers building ranges).
pub const RANGE_PAGE: u64 = PAGE;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::overlay::{DeltaManifest, DeltaTarget};

    struct Rng(u64);
    impl Rng {
        fn byte(&mut self) -> u8 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u8
        }
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.byte()).collect()
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ssm-deltaapply-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    /// Builds a delta file straight from the format description (independent of the Rust exporter).
    fn build_delta(
        path: &Path,
        base: &[u8],
        edits: &[(usize, Vec<u8>)],
        label: Option<&str>,
        window: Option<(u64, u64)>,
    ) {
        let mut ranges = Vec::new();
        let mut data = Vec::new();
        let mut at = 0u64;
        for (offset, new) in edits {
            ranges.push(DeltaRange {
                offset: *offset as u64,
                length: new.len() as u64,
                data_offset: at,
                old_sha256: sha(&base[*offset..*offset + new.len()]),
                new_sha256: sha(new),
            });
            data.extend_from_slice(new);
            at += new.len() as u64;
        }
        let window = window.unwrap_or((0, base.len() as u64));
        let manifest = DeltaManifest {
            format: 1,
            kind: "install".into(),
            created: 1,
            tool: "test".into(),
            description: "test delta".into(),
            target: DeltaTarget {
                label: label.map(str::to_string),
                source: "image_file".into(),
                device_size: base.len() as u64,
                mbr_signature: hex(&base[0x1b8..0x1bc]),
                first_sector_sha256: sha(&base[..512]),
                base_offset: 0,
                layout: None,
            },
            window: [window.0, window.1],
            partitions: vec![],
            ranges,
            total_bytes: at,
        };
        let mut out = File::create(path).unwrap();
        write_header(&mut out, &manifest).unwrap();
        out.write_all(&data).unwrap();
    }

    fn image(pages: usize, seed: u64) -> Vec<u8> {
        Rng(seed).bytes(pages * PAGE as usize)
    }

    fn apply_file(delta: &Path, target: &Path, undo: &Path) -> Result<ApplyReport> {
        apply_delta_to_file(delta, target, Some(undo), false)
    }

    #[test]
    fn apply_writes_the_new_bytes_verifies_them_and_its_undo_file_restores_the_original() {
        let d = dir("apply");
        let base = image(32, 1);
        let mut rng = Rng(5);
        let edits = vec![
            (3 * PAGE as usize, rng.bytes(2 * PAGE as usize)),
            (20 * PAGE as usize, rng.bytes(PAGE as usize)),
        ];
        let mut expected = base.clone();
        for (o, n) in &edits {
            expected[*o..*o + n.len()].copy_from_slice(n);
        }
        build_delta(&d.join("x.delta"), &base, &edits, Some("SWITCHTEST"), None);
        std::fs::write(d.join("dev.img"), &base).unwrap();
        let report = apply_file(
            &d.join("x.delta"),
            &d.join("dev.img"),
            &d.join("undo.delta"),
        )
        .unwrap();
        assert_eq!(report.status, ApplyStatus::Applied);
        assert!(report.verified);
        assert_eq!(std::fs::read(d.join("dev.img")).unwrap(), expected);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.join("undo.delta"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "the undo file is owner-only");
        }
        // Applying again changes nothing; the undo file restores the original exactly.
        let again = apply_file(
            &d.join("x.delta"),
            &d.join("dev.img"),
            &d.join("undo-again.delta"),
        )
        .unwrap();
        assert_eq!(again.status, ApplyStatus::AlreadyApplied);
        assert!(!d.join("undo-again.delta").exists());
        let back = apply_file(
            &d.join("undo.delta"),
            &d.join("dev.img"),
            &d.join("undo2.delta"),
        )
        .unwrap();
        assert_eq!(back.status, ApplyStatus::Applied);
        assert_eq!(std::fs::read(d.join("dev.img")).unwrap(), base);
    }

    #[test]
    fn a_dry_run_passes_every_gate_and_writes_nothing() {
        let d = dir("dry");
        let base = image(16, 2);
        build_delta(
            &d.join("x.delta"),
            &base,
            &[(2 * PAGE as usize, Rng(9).bytes(PAGE as usize))],
            Some("SWITCHTEST"),
            None,
        );
        std::fs::write(d.join("dev.img"), &base).unwrap();
        let report =
            apply_delta_to_file(&d.join("x.delta"), &d.join("dev.img"), None, true).unwrap();
        assert_eq!(report.status, ApplyStatus::DryRun);
        assert_eq!(report.holding_old, 1);
        assert_eq!(std::fs::read(d.join("dev.img")).unwrap(), base);
    }

    /// Runs an apply that must be refused and checks it wrote nothing and left no undo file.
    fn refused(
        d: &Path,
        delta: &Path,
        image: &[u8],
        name: &str,
        window: Option<(u64, u64)>,
    ) -> GateError {
        let dev = d.join(format!("{name}.img"));
        std::fs::write(&dev, image).unwrap();
        let undo = d.join(format!("{name}.undo"));
        let (manifest, _) = load_delta(delta).unwrap();
        let mut options =
            ApplyOptions::new(window.unwrap_or((manifest.window[0], manifest.window[1])));
        options.allow_regular_file = true;
        options.require_mbr_window = false;
        options.undo_out = Some(&undo);
        let (a, b) = (dev.clone(), dev.clone());
        let error = apply_delta(
            delta,
            &move || Ok(Box::new(FileDevice::open_read(&a)?) as Box<dyn DeviceReader>),
            &move || Ok(Box::new(FileDevice::open_write(&b)?) as Box<dyn DeviceWriter>),
            options,
        )
        .expect_err(&format!("{name} must be refused"));
        assert_eq!(
            std::fs::read(&dev).unwrap(),
            image,
            "{name}: a refused apply must not write"
        );
        assert!(!undo.exists(), "{name}: no undo file for a refused apply");
        error
    }

    #[test]
    fn apply_refuses_and_writes_nothing_when_the_card_changed_is_another_card_or_the_window_is_wrong()
     {
        let d = dir("refuse");
        let base = image(32, 3);
        let mut rng = Rng(11);
        let edits = vec![
            (4 * PAGE as usize, rng.bytes(PAGE as usize)),
            (10 * PAGE as usize, rng.bytes(PAGE as usize)),
        ];
        let delta = d.join("x.delta");
        build_delta(&delta, &base, &edits, Some("SWITCHTEST"), None);
        // One byte differs inside the second range.
        let mut changed = base.clone();
        changed[10 * PAGE as usize + 5] ^= 1;
        let e = refused(&d, &delta, &changed, "changed", None);
        assert_eq!(e.code, GateCode::CardChanged);
        assert!(e.message.contains("neither"), "{}", e.message);
        // A different disk signature, a different size, a repartitioned first sector.
        let mut other = base.clone();
        other[0x1b8] ^= 0xff;
        let e = refused(&d, &delta, &other, "signature", None);
        assert_eq!(e.code, GateCode::SignatureMismatch);
        assert!(e.message.contains("different card"));
        let mut bigger = base.clone();
        bigger.extend(vec![0u8; PAGE as usize]);
        assert_eq!(
            refused(&d, &delta, &bigger, "size", None).code,
            GateCode::SizeMismatch
        );
        let mut resectored = base.clone();
        resectored[100] ^= 1;
        assert_eq!(
            refused(&d, &delta, &resectored, "first", None).code,
            GateCode::FirstSectorMismatch
        );
        // A window that does not contain the ranges.
        let e = refused(&d, &delta, &base, "window", Some((0, 8 * PAGE)));
        assert_eq!(e.code, GateCode::OutsideWindow);
        assert!(e.message.contains("outside the permitted window"));
    }

    #[test]
    fn a_regular_file_needs_the_explicit_test_flag_and_an_existing_undo_path_is_never_overwritten()
    {
        let d = dir("flags");
        let base = image(16, 4);
        let delta = d.join("x.delta");
        build_delta(
            &delta,
            &base,
            &[(2 * PAGE as usize, Rng(1).bytes(PAGE as usize))],
            Some("T"),
            None,
        );
        let dev = d.join("plain.img");
        std::fs::write(&dev, &base).unwrap();
        // Without the test flag a regular file is not accepted.
        let (manifest, _) = load_delta(&delta).unwrap();
        let mut options = ApplyOptions::new((manifest.window[0], manifest.window[1]));
        options.require_mbr_window = false;
        let undo = d.join("u1");
        options.undo_out = Some(&undo);
        let p = dev.clone();
        let e = apply_delta(
            &delta,
            &move || Ok(Box::new(FileDevice::open_read(&p)?) as Box<dyn DeviceReader>),
            &|| unreachable!("the writer must not be opened"),
            options,
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::NotBlockDevice);
        assert!(e.message.contains("not a block device"));
        // An existing undo path is refused before anything else.
        std::fs::write(d.join("taken"), "x").unwrap();
        let e = apply_file(&delta, &dev, &d.join("taken")).unwrap_err();
        assert_eq!(e.code, GateCode::UndoPath);
        assert_eq!(std::fs::read(&dev).unwrap(), base);
    }

    #[test]
    fn a_damaged_delta_file_is_rejected_before_the_device_is_opened() {
        let d = dir("damaged");
        let base = image(16, 6);
        let good = d.join("good.delta");
        build_delta(
            &good,
            &base,
            &[(2 * PAGE as usize, Rng(2).bytes(PAGE as usize))],
            Some("T"),
            None,
        );
        let bytes = std::fs::read(&good).unwrap();
        let dev = d.join("dev.img");
        std::fs::write(&dev, &base).unwrap();
        let mut bad_magic = bytes.clone();
        bad_magic[..8].copy_from_slice(b"XXXXXXXX");
        for (name, data) in [
            ("truncated", bytes[..bytes.len() - 1].to_vec()),
            ("magic", bad_magic),
        ] {
            let f = d.join(format!("{name}.delta"));
            std::fs::write(&f, data).unwrap();
            let e = apply_file(&f, &dev, &d.join(format!("{name}.undo"))).unwrap_err();
            assert_eq!(e.code, GateCode::DeltaDamaged, "{name}");
        }
        // Data bytes that no longer hash to the manifest are caught before the first write.
        let mut flipped = bytes.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        let f = d.join("flipped.delta");
        std::fs::write(&f, flipped).unwrap();
        let e = apply_file(&f, &dev, &d.join("flipped.undo")).unwrap_err();
        assert_eq!(e.code, GateCode::DeltaDamaged);
        assert!(e.message.contains("recorded hash"));
        assert_eq!(std::fs::read(&dev).unwrap(), base);
        assert!(!d.join("flipped.undo").exists());
    }

    #[test]
    fn a_partial_apply_is_refused_and_the_partition_table_is_checked_for_real_cards() {
        let d = dir("partial");
        let base = image(16, 8);
        let mut rng = Rng(3);
        let edits = vec![
            (2 * PAGE as usize, rng.bytes(PAGE as usize)),
            (6 * PAGE as usize, rng.bytes(PAGE as usize)),
        ];
        let delta = d.join("x.delta");
        build_delta(&delta, &base, &edits, Some("T"), None);
        // The first range already holds its new bytes, the second its old ones.
        let mut half = base.clone();
        half[2 * PAGE as usize..3 * PAGE as usize].copy_from_slice(&edits[0].1);
        assert_eq!(
            refused(&d, &delta, &half, "half", None).code,
            GateCode::PartialApply
        );
        // With the partition-table gate on, an image without an emuMMC entry at the window fails.
        let dev = d.join("mbr.img");
        std::fs::write(&dev, &base).unwrap();
        let (manifest, _) = load_delta(&delta).unwrap();
        let mut options = ApplyOptions::new((manifest.window[0], manifest.window[1]));
        options.allow_regular_file = true;
        options.dry_run = true;
        let p = dev.clone();
        let e = apply_delta(
            &delta,
            &move || Ok(Box::new(FileDevice::open_read(&p)?) as Box<dyn DeviceReader>),
            &|| unreachable!(),
            options,
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::PartitionTableMismatch);
    }

    #[test]
    fn progress_is_reported_in_phases_and_cancellation_stops_before_the_first_write() {
        let d = dir("progress");
        let base = image(16, 12);
        let delta = d.join("x.delta");
        build_delta(
            &delta,
            &base,
            &[(2 * PAGE as usize, Rng(4).bytes(PAGE as usize))],
            Some("T"),
            None,
        );
        let dev = d.join("dev.img");
        std::fs::write(&dev, &base).unwrap();
        let (manifest, _) = load_delta(&delta).unwrap();
        let mut phases = Vec::new();
        let mut cb = |p: &ApplyProgress| phases.push(p.phase);
        let mut options = ApplyOptions::new((manifest.window[0], manifest.window[1]));
        options.allow_regular_file = true;
        options.require_mbr_window = false;
        let undo = d.join("u");
        options.undo_out = Some(&undo);
        options.progress = Some(&mut cb);
        let (a, b) = (dev.clone(), dev.clone());
        apply_delta(
            &delta,
            &move || Ok(Box::new(FileDevice::open_read(&a)?) as Box<dyn DeviceReader>),
            &move || Ok(Box::new(FileDevice::open_write(&b)?) as Box<dyn DeviceWriter>),
            options,
        )
        .unwrap();
        assert_eq!(
            phases,
            vec![
                ApplyPhase::Checking,
                ApplyPhase::SavingUndo,
                ApplyPhase::Writing,
                ApplyPhase::Verifying,
                ApplyPhase::Done
            ]
        );
        // Cancelled up front: nothing written.
        let dev2 = d.join("dev2.img");
        std::fs::write(&dev2, &base).unwrap();
        let cancel = AtomicBool::new(true);
        let mut options = ApplyOptions::new((manifest.window[0], manifest.window[1]));
        options.allow_regular_file = true;
        options.require_mbr_window = false;
        let undo2 = d.join("u2");
        options.undo_out = Some(&undo2);
        options.cancel = Some(&cancel);
        let (a, b) = (dev2.clone(), dev2.clone());
        let e = apply_delta(
            &delta,
            &move || Ok(Box::new(FileDevice::open_read(&a)?) as Box<dyn DeviceReader>),
            &move || Ok(Box::new(FileDevice::open_write(&b)?) as Box<dyn DeviceWriter>),
            options,
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::Cancelled);
        assert_eq!(std::fs::read(&dev2).unwrap(), base);
        assert!(!undo2.exists());
    }

    #[test]
    fn hashing_a_range_fails_loudly_on_a_short_or_empty_read() {
        let d = dir("hash");
        let data = image(4, 14);
        let f = d.join("f.img");
        std::fs::write(&f, &data).unwrap();
        let (digest, n) = hash_path_range(&f, 0, None).unwrap();
        assert_eq!(digest, sha(&data));
        assert_eq!(n, data.len() as u64);
        let (digest, n) = hash_path_range(&f, PAGE, Some(PAGE)).unwrap();
        assert_eq!(digest, sha(&data[PAGE as usize..2 * PAGE as usize]));
        assert_eq!(n, PAGE);
        // Past the end: a short read, never the hash of nothing.
        assert!(hash_path_range(&f, 3 * PAGE, Some(2 * PAGE)).is_err());
        let e = hash_path_range(&f, data.len() as u64, None).unwrap_err();
        assert!(e.message.contains("read nothing"));
    }

    #[test]
    fn the_undo_manifest_swaps_old_and_new() {
        let base = image(4, 20);
        let d = dir("undoman");
        build_delta(
            &d.join("x"),
            &base,
            &[(PAGE as usize, Rng(7).bytes(PAGE as usize))],
            Some("T"),
            None,
        );
        let (manifest, _) = load_delta(&d.join("x")).unwrap();
        let undo = undo_manifest(&manifest);
        assert_eq!(undo.kind, "undo");
        assert_eq!(undo.ranges[0].old_sha256, manifest.ranges[0].new_sha256);
        assert_eq!(undo.ranges[0].new_sha256, manifest.ranges[0].old_sha256);
        assert!(undo.description.starts_with("undo of:"));
    }
}
