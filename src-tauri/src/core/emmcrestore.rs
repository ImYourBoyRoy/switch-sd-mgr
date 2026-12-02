// ./src-tauri/src/core/emmcrestore.rs
//! Put a card's emuMMC back from a backup IMAGE of the emuMMC partition, as a delta through the one card writer.
//! Operational Notes: a backup image is the raw dd of the card's emuMMC partition (the 0xe0 partition: 16 MiB reserved, BOOT0, BOOT1, then the
//! GPP at 24 MiB). Restoring it needs no keys and no knowledge of the system inside: the target is the same byte range, so the work is
//! "make this partition equal to that file". The steps:
//! * `compare` (read-only): streams the card's partition and the image side by side in large chunks (two reader threads, bounded memory),
//!   hashes the whole image on the way, and merges the pages that differ into ranges (`RangeBuilder`, with the old and the new hash of each).
//!   Only the differing ranges are ever written, so a card that is already close to the image costs little.
//! * `build_delta` (writes only a delta file on this computer): the ranges with the IMAGE's bytes and the card's old hashes, in the delta format
//!   `delta-apply` already writes and checks (identity, window, old bytes, an undo file holding the card's bytes of every range first, read-back).
//!   So the restore is undone exactly by the undo file, with the same command as any other delta.
//! * `verify` (read-only): every written range is read back from the card (a fresh reader that drops the cache) and compared with the image itself.
//!
//! The partition window of a card is the one emuMMC partition in its MBR (`window_from_mbr`); a card whose emuMMC is kept as files is found from its own files instead
//! (`cards::locate_nand`) and its window is the joined files (BOOT0, BOOT1, the GPP), with the image read 16 MiB in (`ShiftedReader`).
//! For an image-file copy (rehearsal, CI) the window is the whole file. The module never opens anything for writing except the delta file it makes.
use super::deltaapply::DeviceReader;
use super::emmcfw::Refusal;
use super::overlay::{self as ov, DeltaManifest, DeltaPartition, DeltaRange, DeltaTarget, PAGE};
use crate::platform::{self, EMUMMC_MBR_TYPE};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// How much of each side is read and compared at a time.
pub const CHUNK: usize = 4 << 20;
/// Identical pages between two differing ranges that are written anyway (they hold the same bytes), so a scatter of small changes does not become
/// thousands of tiny ranges.
pub const BRIDGE_PAGES: u64 = 16;
/// The longest single range (the same limit the overlay uses for its ranges).
pub const MAX_RANGE: u64 = 64 << 20;
/// How many bytes one pass over a range reads at a time (build and verify).
const IO_CHUNK: usize = 1 << 20;

/// A way to open a device or image for positioned reads (called once per reader thread).
pub type Opener<'a> = &'a (dyn Fn() -> io::Result<Box<dyn DeviceReader>> + Sync);

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn refuse(code: &'static str, what: impl Into<String>, todo: impl Into<String>) -> Refusal {
    Refusal {
        code,
        what_happened: what.into(),
        still_safe: "Nothing was written to your card, and nothing on the console's own storage is ever changed by this.".to_string(),
        what_to_do: todo.into(),
    }
}

/// A read that failed, with the permission case named (the one-time setup that lets this computer read the card).
pub fn read_refusal(what: &str, error: &io::Error) -> Refusal {
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("permission denied") || lower.contains("access is denied") {
        refuse(
            "emummc_unreadable",
            format!("{what} could not be read ({text})."),
            "This computer does not let you read the card directly yet. Run the one-time setup `helper-status` shows (on Linux: sudo switch-sd-mgr helper-install), unplug and plug the card in again, then try again.",
        )
    } else {
        refuse(
            "emummc_unreadable",
            format!("{what} could not be read ({text})."),
            "Check that the card is plugged in and the image file is where you said, then try again.",
        )
    }
}

/// A reader that starts `skip` bytes into what it wraps. A backup image of an emuMMC partition begins with 16 MiB the console never reads; the
/// files of a file-based emuMMC begin at BOOT0, which is where the image's 16 MiB end, so the image is read through this to line up with them.
pub struct ShiftedReader {
    inner: Box<dyn DeviceReader>,
    skip: u64,
}

impl ShiftedReader {
    pub fn new(inner: Box<dyn DeviceReader>, skip: u64) -> Self {
        Self { inner, skip }
    }
}

impl DeviceReader for ShiftedReader {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.inner.size()?.saturating_sub(self.skip))
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.inner.read_at(offset + self.skip, buf)
    }

    fn is_block_device(&self) -> bool {
        self.inner.is_block_device()
    }

    fn drop_cache(&mut self) {
        self.inner.drop_cache();
    }
}
// ---------------------------------------------------------------------------------------------
// The partition window of a card

/// The byte range (absolute on the disk) of the card's one emuMMC partition, from the MBR in `sector0`. A card without one keeps its emuMMC as
/// files on the memory card (file-based), which this does not restore.
pub fn window_from_mbr(sector0: &[u8]) -> Result<(u64, u64), Refusal> {
    let Some(parts) = platform::parse_mbr(sector0) else {
        return Err(refuse(
            "no_partition_table",
            "The card has no partition table this app can read, so its emuMMC partition cannot be found.",
            "Check that this is the right card. Nothing is guessed about a card whose layout is not known.",
        ));
    };
    let mut emummc = parts.iter().filter(|p| p.mbr_type == EMUMMC_MBR_TYPE);
    match (emummc.next(), emummc.next()) {
        (Some(p), None) => Ok((p.start_bytes, p.start_bytes + p.size_bytes)),
        (None, _) => Err(refuse(
            "no_emummc",
            "This card has no emuMMC partition, and no emuMMC kept as files was found on it either, so there is nothing to put the image onto.",
            "Use a card that has an emuMMC (on its own partition or as files), or make one with Hekate on the console.",
        )),
        (Some(_), Some(_)) => Err(refuse(
            "several_emummc",
            "This card has more than one emuMMC partition, so it is not clear which one the image belongs to.",
            "Use a card with a single emuMMC partition.",
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// Ranges

/// One stretch to write: absolute disk offset, length, and the SHA-256 of what the card holds there now and of what the image holds there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Range {
    pub offset: u64,
    pub length: u64,
    pub old_sha256: String,
    pub new_sha256: String,
}

struct Open {
    start: u64,
    length: u64,
    old: Sha256,
    new: Sha256,
}

/// Merges the differing pages of two streams into ranges. Feed the two sides chunk by chunk, in order (`feed`), then `finish`. Pages are
/// compared one by one; consecutive differing pages join one range, identical stretches up to `bridge` bytes between two differing pages are
/// written with them (they hold the same bytes on both sides), and a range never exceeds `max_range`.
pub struct RangeBuilder {
    window_start: u64,
    bridge: u64,
    max_range: u64,
    done: Vec<Range>,
    open: Option<Open>,
    /// Identical bytes seen since the open range's last differing page.
    gap: Vec<u8>,
    next: u64,
}

impl RangeBuilder {
    /// `window_start` is where the compared stretch begins on the disk (it must be a multiple of the page size).
    pub fn new(window_start: u64) -> Self {
        Self::with_limits(window_start, BRIDGE_PAGES * PAGE, MAX_RANGE)
    }

    pub fn with_limits(window_start: u64, bridge: u64, max_range: u64) -> Self {
        Self {
            window_start,
            bridge,
            max_range: max_range.max(PAGE),
            done: Vec::new(),
            open: None,
            gap: Vec::new(),
            next: 0,
        }
    }

    fn close(&mut self) {
        self.gap.clear();
        if let Some(open) = self.open.take() {
            self.done.push(Range {
                offset: self.window_start + open.start,
                length: open.length,
                old_sha256: hex(&open.old.finalize()),
                new_sha256: hex(&open.new.finalize()),
            });
        }
    }

    /// The next stretch: `pos` is its offset inside the compared window (a multiple of the page size, following the previous stretch), `card`
    /// and `image` hold the same number of bytes.
    pub fn feed(&mut self, pos: u64, card: &[u8], image: &[u8]) {
        debug_assert_eq!(card.len(), image.len());
        debug_assert_eq!(pos, self.next, "stretches must follow each other");
        debug_assert_eq!(pos % PAGE, 0);
        self.next = pos + card.len() as u64;
        if card == image {
            if self.open.is_some() {
                if (self.gap.len() + card.len()) as u64 > self.bridge {
                    self.close();
                } else {
                    self.gap.extend_from_slice(card);
                }
            }
            return;
        }
        for (k, (c, i)) in card
            .chunks(PAGE as usize)
            .zip(image.chunks(PAGE as usize))
            .enumerate()
        {
            let at = pos + k as u64 * PAGE;
            if c == i {
                if self.open.is_some() {
                    self.gap.extend_from_slice(c);
                    if self.gap.len() as u64 > self.bridge {
                        self.close();
                    }
                }
                continue;
            }
            if let Some(open) = &self.open
                && open.length + self.gap.len() as u64 + c.len() as u64 > self.max_range
            {
                self.close();
            }
            let open = self.open.get_or_insert_with(|| Open {
                start: at,
                length: 0,
                old: Sha256::new(),
                new: Sha256::new(),
            });
            if !self.gap.is_empty() {
                open.old.update(&self.gap);
                open.new.update(&self.gap);
                open.length += self.gap.len() as u64;
                self.gap.clear();
            }
            open.old.update(c);
            open.new.update(i);
            open.length += c.len() as u64;
        }
    }

    pub fn finish(mut self) -> Vec<Range> {
        self.close();
        self.done
    }
}

/// What the read-only comparison found.
#[derive(Debug, Clone)]
pub struct Compared {
    pub ranges: Vec<Range>,
    /// How many bytes were compared (the whole partition).
    pub compared_bytes: u64,
    /// SHA-256 of the whole image, computed on the way.
    pub image_sha256: String,
}

impl Compared {
    pub fn bytes_to_write(&self) -> u64 {
        self.ranges.iter().map(|r| r.length).sum()
    }
}

/// What the two reader threads hand over: a chunk, or the reason a read failed.
type ChunkResult = io::Result<Vec<u8>>;

/// Reads `total` bytes from `start` in `chunk` sized pieces and sends them; returns the SHA-256 of everything read when `hash` is set. Ends early
/// (with `Ok(None)`) when the receiving side went away.
fn read_side(
    open: Opener<'_>,
    start: u64,
    total: u64,
    chunk: usize,
    hash: bool,
    tx: &mpsc::SyncSender<ChunkResult>,
) -> io::Result<Option<String>> {
    let mut reader = match open() {
        Ok(reader) => reader,
        Err(error) => {
            let _ = tx.send(Err(io::Error::new(error.kind(), error.to_string())));
            return Err(error);
        }
    };
    let mut hasher = hash.then(Sha256::new);
    let mut pos = 0u64;
    while pos < total {
        let len = (total - pos).min(chunk as u64) as usize;
        let mut buf = vec![0u8; len];
        if let Err(error) = reader.read_at(start + pos, &mut buf) {
            let _ = tx.send(Err(io::Error::new(error.kind(), error.to_string())));
            return Err(error);
        }
        if let Some(hasher) = hasher.as_mut() {
            hasher.update(&buf);
        }
        if tx.send(Ok(buf)).is_err() {
            return Ok(None);
        }
        pos += len as u64;
    }
    Ok(hasher.map(|h| hex(&h.finalize())))
}

/// What the comparison reads.
pub struct CompareInput<'a> {
    pub open_card: Opener<'a>,
    pub open_image: Opener<'a>,
    /// Where the partition begins on the card's reader (absolute disk offset; 0 for an image file copy).
    pub window_start: u64,
    /// The partition's length, which is also the image's length.
    pub total: u64,
    pub chunk: usize,
}

fn cancelled() -> Refusal {
    refuse(
        "cancelled",
        "It was stopped before anything was written.",
        "Run it again when you are ready.",
    )
}

/// Read-only: compares the card's partition with the image, byte for byte, and returns the ranges that differ. `progress` is told the bytes done
/// and the total after every chunk; `cancel` is checked between chunks.
pub fn compare(
    input: &CompareInput<'_>,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> Result<Compared, Refusal> {
    let total = input.total;
    let chunk = input.chunk.max(PAGE as usize);
    std::thread::scope(|scope| {
        let (card_tx, card_rx) = mpsc::sync_channel::<ChunkResult>(2);
        let (image_tx, image_rx) = mpsc::sync_channel::<ChunkResult>(2);
        let card_thread = scope.spawn(move || {
            read_side(
                input.open_card,
                input.window_start,
                total,
                chunk,
                false,
                &card_tx,
            )
        });
        let image_thread =
            scope.spawn(move || read_side(input.open_image, 0, total, chunk, true, &image_tx));
        let result = (|| -> Result<RangeBuilder, Refusal> {
            let mut builder = RangeBuilder::new(input.window_start);
            let mut pos = 0u64;
            while pos < total {
                if cancel() {
                    return Err(cancelled());
                }
                let card = card_rx
                    .recv()
                    .map_err(|_| {
                        read_refusal("The card's emuMMC", &io::Error::other("the reader stopped"))
                    })?
                    .map_err(|e| read_refusal("The card's emuMMC", &e))?;
                let image = image_rx
                    .recv()
                    .map_err(|_| {
                        read_refusal("The image file", &io::Error::other("the reader stopped"))
                    })?
                    .map_err(|e| read_refusal("The image file", &e))?;
                builder.feed(pos, &card, &image);
                pos += card.len() as u64;
                progress(pos, total);
            }
            Ok(builder)
        })();
        // Whatever happened, the readers must be able to stop: dropping the receivers makes their next send fail.
        drop(card_rx);
        drop(image_rx);
        let _ = card_thread.join();
        let image_hash = image_thread.join();
        let builder = result?;
        let image_sha256 = match image_hash {
            Ok(Ok(Some(hash))) => hash,
            _ => {
                return Err(read_refusal(
                    "The image file",
                    &io::Error::other("it could not be read to the end"),
                ));
            }
        };
        Ok(Compared {
            ranges: builder.finish(),
            compared_bytes: total,
            image_sha256,
        })
    })
}

// ---------------------------------------------------------------------------------------------
// The image's own checksum file

/// What the checksum file next to the image says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumStatus {
    /// The image hashes to what its `.sha256` file recorded.
    Match,
    /// It does not: the image is not the one that was backed up (damaged, changed or the wrong file).
    Mismatch,
    /// The file is there but holds no SHA-256 this app can read.
    Unreadable,
    /// There is no `.sha256` file next to the image: nothing to check it against (the hash is still shown).
    Absent,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageChecksum {
    pub status: ChecksumStatus,
    /// The file that was read, when there is one.
    pub file: Option<String>,
    /// What it recorded.
    pub recorded: Option<String>,
    /// What the image hashes to now.
    pub actual: String,
}

/// `<image>.sha256`
pub fn sibling_checksum_path(image: &Path) -> PathBuf {
    let mut name = image.as_os_str().to_os_string();
    name.push(".sha256");
    PathBuf::from(name)
}

/// The first 64-hex-digit word of a `sha256sum` style file (lowercase), or `None`.
pub fn parse_checksum_file(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_start_matches('*').to_ascii_lowercase())
        .find(|w| w.len() == 64 && w.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Compares the image's hash with its sibling file (`file` is the path and the text of the file when it exists).
pub fn judge_checksum(file: Option<(&Path, &str)>, actual: &str) -> ImageChecksum {
    let actual = actual.to_ascii_lowercase();
    let Some((path, text)) = file else {
        return ImageChecksum {
            status: ChecksumStatus::Absent,
            file: None,
            recorded: None,
            actual,
        };
    };
    let recorded = parse_checksum_file(text);
    let status = match &recorded {
        None => ChecksumStatus::Unreadable,
        Some(r) if *r == actual => ChecksumStatus::Match,
        Some(_) => ChecksumStatus::Mismatch,
    };
    ImageChecksum {
        status,
        file: Some(path.display().to_string()),
        recorded,
        actual,
    }
}

/// The refusal for a checksum file that does not vouch for the image.
pub fn checksum_refusal(checksum: &ImageChecksum) -> Option<Refusal> {
    match checksum.status {
        ChecksumStatus::Mismatch => Some(refuse(
            "checksum_mismatch",
            format!(
                "The image does not match the checksum recorded next to it (it hashes to {}, the file says {}), so it is not the backup that was made: it may be damaged or be another file.",
                checksum.actual,
                checksum.recorded.as_deref().unwrap_or("?")
            ),
            "Use the right backup image. If you changed the image on purpose, delete its .sha256 file and try again.",
        )),
        ChecksumStatus::Unreadable => Some(refuse(
            "checksum_unreadable",
            format!(
                "The checksum file next to the image ({}) does not hold a SHA-256 this app can read.",
                checksum.file.as_deref().unwrap_or("?")
            ),
            "Fix or delete that .sha256 file, then try again.",
        )),
        ChecksumStatus::Match | ChecksumStatus::Absent => None,
    }
}

// ---------------------------------------------------------------------------------------------
// The plan hash

/// What a plan is bound to besides its ranges.
pub struct PlanIdentity<'a> {
    pub label: Option<&'a str>,
    pub device_size: u64,
    pub mbr_signature: &'a str,
    pub first_sector_sha256: &'a str,
    pub window: (u64, u64),
    pub image_bytes: u64,
    pub image_sha256: &'a str,
}

/// The confirmation of a plan: a digest of the card's identity, the window, the image's hash and every range with its hashes. A plan whose
/// card or image changed has another hash, so a confirmation never carries over to a different situation.
pub fn plan_hash(identity: &PlanIdentity<'_>, ranges: &[Range]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"emummc-restore-plan-v1\n");
    hasher.update(
        format!(
            "{}|{}|{}|{}|{}-{}|{}|{}\n",
            identity.label.unwrap_or("-"),
            identity.device_size,
            identity.mbr_signature,
            identity.first_sector_sha256,
            identity.window.0,
            identity.window.1,
            identity.image_bytes,
            identity.image_sha256
        )
        .as_bytes(),
    );
    for r in ranges {
        hasher.update(
            format!(
                "{}:{}:{}:{}\n",
                r.offset, r.length, r.old_sha256, r.new_sha256
            )
            .as_bytes(),
        );
    }
    hex(&hasher.finalize())[..16].to_string()
}

/// True when a range starts at the very first byte of an image file copy: its first sector is the file's identity for the writer and for the undo,
/// so a restore that changes it could not be undone.
pub fn changes_first_page(window_start: u64, ranges: &[Range]) -> bool {
    window_start == 0 && ranges.first().is_some_and(|r| r.offset == 0)
}

// ---------------------------------------------------------------------------------------------
// The delta

/// What the delta needs to know about the target (the same description every delta carries).
pub struct DeltaMeta {
    pub target: DeltaTarget,
    pub partitions: Vec<DeltaPartition>,
    pub window: (u64, u64),
    pub description: String,
    pub created: u64,
}

/// What a build made.
#[derive(Debug, Clone, Serialize)]
pub struct Built {
    pub delta: String,
    pub ranges: usize,
    pub bytes: u64,
}

fn open_new_private(path: &Path) -> io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Writes the delta file `out` (it must not exist): the manifest, then the IMAGE's bytes of every range. Each range's new bytes are hashed as
/// they are copied and must equal what the comparison saw, so an image that changed since the plan is caught here. Only this computer's disk
/// is written; the file is built under a temporary name and renamed when complete.
pub fn build_delta(
    open_image: Opener<'_>,
    ranges: &[Range],
    meta: DeltaMeta,
    out: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> Result<Built, Refusal> {
    let write_failure = |e: &dyn std::fmt::Display| {
        refuse(
            "build_failed",
            format!("The change file could not be written ({e})."),
            "Check the free space on this computer, then try again.",
        )
    };
    if out.exists() {
        return Err(refuse(
            "build_failed",
            format!("{} already exists.", out.display()),
            "Run it again (a new file name is made each time).",
        ));
    }
    let mut data_offset = 0u64;
    let delta_ranges: Vec<DeltaRange> = ranges
        .iter()
        .map(|r| {
            let range = DeltaRange {
                offset: r.offset,
                length: r.length,
                data_offset,
                old_sha256: r.old_sha256.clone(),
                new_sha256: r.new_sha256.clone(),
            };
            data_offset += r.length;
            range
        })
        .collect();
    let total_bytes = data_offset;
    let manifest = DeltaManifest {
        format: 1,
        kind: "install".to_string(),
        created: meta.created,
        tool: format!("switch-sd-mgr {}", env!("CARGO_PKG_VERSION")),
        description: meta.description,
        target: meta.target,
        window: [meta.window.0, meta.window.1],
        partitions: meta.partitions,
        ranges: delta_ranges,
        total_bytes,
    };
    ov::check_ranges(&manifest).map_err(|e| {
        refuse(
            "build_failed",
            format!("The areas to write do not form a valid change ({e})."),
            "This is a fault in the app: nothing was written. Run the plan again.",
        )
    })?;
    let partial = PathBuf::from(format!("{}.partial", out.display()));
    let _ = std::fs::remove_file(&partial);
    let result = (|| -> Result<(), Refusal> {
        let mut image = open_image().map_err(|e| read_refusal("The image file", &e))?;
        let mut file = open_new_private(&partial).map_err(|e| write_failure(&e))?;
        ov::write_header(&mut file, &manifest).map_err(|e| write_failure(&e))?;
        let mut buf = vec![0u8; IO_CHUNK];
        let mut done = 0u64;
        for r in &manifest.ranges {
            let mut hasher = Sha256::new();
            let mut at = 0u64;
            while at < r.length {
                if cancel() {
                    return Err(cancelled());
                }
                let n = (r.length - at).min(IO_CHUNK as u64) as usize;
                image
                    .read_at(r.offset - meta.window.0 + at, &mut buf[..n])
                    .map_err(|e| read_refusal("The image file", &e))?;
                hasher.update(&buf[..n]);
                file.write_all(&buf[..n]).map_err(|e| write_failure(&e))?;
                at += n as u64;
                done += n as u64;
            }
            if hex(&hasher.finalize()) != r.new_sha256 {
                return Err(refuse(
                    "image_changed",
                    "The image file changed while the change was being prepared.",
                    "Do not change the image while it is being used; run the plan again.",
                ));
            }
            progress(done, total_bytes);
        }
        file.flush().map_err(|e| write_failure(&e))?;
        file.sync_all().map_err(|e| write_failure(&e))?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    std::fs::rename(&partial, out).map_err(|e| write_failure(&e))?;
    Ok(Built {
        delta: out.display().to_string(),
        ranges: manifest.ranges.len(),
        bytes: total_bytes,
    })
}

// ---------------------------------------------------------------------------------------------
// The read-back

/// What the read-back found.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Verified {
    pub ranges_checked: usize,
    pub bytes_checked: u64,
    /// Every range reads back exactly as the image holds it.
    pub ok: bool,
    /// The first range (its disk offset) that does not, when there is one.
    pub first_difference: Option<u64>,
}

fn hash_range(reader: &mut dyn DeviceReader, offset: u64, length: u64) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; IO_CHUNK];
    let mut at = 0u64;
    while at < length {
        let n = (length - at).min(IO_CHUNK as u64) as usize;
        reader.read_at(offset + at, &mut buf[..n])?;
        hasher.update(&buf[..n]);
        at += n as u64;
    }
    Ok(hex(&hasher.finalize()))
}

/// Read-only: reads every range back from the card (a fresh reader that forgets its cache first) and from the image, and checks both hash to what
/// the plan said the image holds there.
pub fn verify(
    open_card: Opener<'_>,
    open_image: Opener<'_>,
    window_start: u64,
    ranges: &[Range],
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> Result<Verified, Refusal> {
    let mut card = open_card().map_err(|e| read_refusal("The card's emuMMC", &e))?;
    card.drop_cache();
    let mut image = open_image().map_err(|e| read_refusal("The image file", &e))?;
    let total: u64 = ranges.iter().map(|r| r.length).sum();
    let mut done = 0u64;
    let mut first_difference = None;
    for r in ranges {
        if cancel() {
            return Err(cancelled());
        }
        let on_card = hash_range(card.as_mut(), r.offset, r.length)
            .map_err(|e| read_refusal("The card's emuMMC", &e))?;
        let in_image = hash_range(image.as_mut(), r.offset - window_start, r.length)
            .map_err(|e| read_refusal("The image file", &e))?;
        if (on_card != in_image || on_card != r.new_sha256) && first_difference.is_none() {
            first_difference = Some(r.offset);
        }
        done += r.length;
        progress(done, total);
    }
    Ok(Verified {
        ranges_checked: ranges.len(),
        bytes_checked: total,
        ok: first_difference.is_none(),
        first_difference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::deltaapply::FileDevice;

    struct Rng(u64);
    impl Rng {
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n)
                .map(|_| {
                    self.0 = self
                        .0
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (self.0 >> 33) as u8
                })
                .collect()
        }
    }

    fn page(n: u64) -> usize {
        (n * PAGE) as usize
    }

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    /// The reference: byte ranges that differ, page by page, then every range applied onto the card must give the image.
    fn build(
        card: &[u8],
        image: &[u8],
        start: u64,
        chunk: usize,
        bridge: u64,
        max: u64,
    ) -> Vec<Range> {
        let mut builder = RangeBuilder::with_limits(start, bridge, max);
        let mut pos = 0usize;
        while pos < card.len() {
            let end = (pos + chunk).min(card.len());
            builder.feed(pos as u64, &card[pos..end], &image[pos..end]);
            pos = end;
        }
        builder.finish()
    }

    fn apply(card: &[u8], image: &[u8], start: u64, ranges: &[Range]) -> Vec<u8> {
        let mut out = card.to_vec();
        for r in ranges {
            let from = (r.offset - start) as usize;
            let to = from + r.length as usize;
            assert_eq!(sha(&card[from..to]), r.old_sha256, "old hash");
            assert_eq!(sha(&image[from..to]), r.new_sha256, "new hash");
            out[from..to].copy_from_slice(&image[from..to]);
        }
        out
    }

    #[test]
    fn identical_sides_give_no_ranges() {
        let data = Rng(1).bytes(page(40));
        let ranges = build(&data, &data, 0, page(8), 0, MAX_RANGE);
        assert!(ranges.is_empty());
        assert_eq!(
            Compared {
                ranges,
                compared_bytes: data.len() as u64,
                image_sha256: String::new()
            }
            .bytes_to_write(),
            0
        );
    }

    #[test]
    fn one_page_different_gives_one_page_range_at_the_right_disk_offset() {
        let card = Rng(2).bytes(page(40));
        let mut image = card.clone();
        image[page(13) + 5] ^= 0xff;
        let start = 1 << 20;
        let ranges = build(&card, &image, start, page(8), 0, MAX_RANGE);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0].offset, start + 13 * PAGE);
        assert_eq!(ranges[0].length, PAGE);
        assert_eq!(apply(&card, &image, start, &ranges), image);
    }

    #[test]
    fn a_trailing_partial_page_is_a_short_last_range() {
        let card = Rng(3).bytes(page(5) + 100);
        let mut image = card.clone();
        let last = image.len() - 1;
        image[last] ^= 1;
        let ranges = build(&card, &image, 0, page(2), 0, MAX_RANGE);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0].offset, 5 * PAGE);
        assert_eq!(ranges[0].length, 100);
        assert_eq!(apply(&card, &image, 0, &ranges), image);
    }

    #[test]
    fn everything_different_is_split_only_at_the_longest_range() {
        let card = Rng(4).bytes(page(20));
        let image = Rng(5).bytes(page(20));
        let ranges = build(&card, &image, 0, page(8), 0, 6 * PAGE);
        let lengths: Vec<u64> = ranges.iter().map(|r| r.length).collect();
        assert_eq!(lengths, vec![6 * PAGE, 6 * PAGE, 6 * PAGE, 2 * PAGE]);
        assert_eq!(ranges[1].offset, 6 * PAGE, "ranges follow each other");
        assert_eq!(apply(&card, &image, 0, &ranges), image);
        // With no split needed it is a single range.
        let single = build(&card, &image, 0, page(8), 0, MAX_RANGE);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].length, 20 * PAGE);
    }

    #[test]
    fn a_short_stretch_of_identical_pages_is_bridged_and_a_long_one_is_not() {
        let card = Rng(6).bytes(page(60));
        let mut image = card.clone();
        image[10] ^= 1; // page 0
        image[page(3) + 10] ^= 1; // page 3: two identical pages (1 and 2) between
        image[page(40) + 10] ^= 1; // page 40: far away
        let bridged = build(&card, &image, 0, page(7), 4 * PAGE, MAX_RANGE);
        assert_eq!(bridged.len(), 2, "{bridged:?}");
        assert_eq!((bridged[0].offset, bridged[0].length), (0, 4 * PAGE));
        assert_eq!((bridged[1].offset, bridged[1].length), (40 * PAGE, PAGE));
        assert_eq!(apply(&card, &image, 0, &bridged), image);
        let unbridged = build(&card, &image, 0, page(7), 0, MAX_RANGE);
        assert_eq!(unbridged.len(), 3);
        assert_eq!(apply(&card, &image, 0, &unbridged), image);
    }

    #[test]
    fn the_chunk_size_never_changes_the_ranges() {
        let card = Rng(7).bytes(page(97) + 33);
        let mut image = card.clone();
        let mut rng = Rng(8);
        for _ in 0..12 {
            let at = (rng.bytes(1)[0] as usize * 4099 + rng.bytes(1)[0] as usize) % image.len();
            image[at] ^= 0x5a;
        }
        let whole = build(&card, &image, 8192, card.len(), 3 * PAGE, MAX_RANGE);
        for chunk in [page(1), page(3), page(8), page(50)] {
            assert_eq!(
                build(&card, &image, 8192, chunk, 3 * PAGE, MAX_RANGE),
                whole,
                "chunk {chunk}"
            );
        }
        assert_eq!(apply(&card, &image, 8192, &whole), image);
        for pair in whole.windows(2) {
            assert!(pair[0].offset + pair[0].length <= pair[1].offset);
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-emmcrestore-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opener(path: PathBuf) -> impl Fn() -> io::Result<Box<dyn DeviceReader>> + Sync {
        move || Ok(Box::new(FileDevice::open_read(&path)?) as Box<dyn DeviceReader>)
    }

    #[test]
    fn compare_streams_two_files_and_hashes_the_image_and_reports_progress() {
        let dir = temp("compare");
        // The "card" is a bigger disk file; the partition starts 16 pages in.
        let start = 16 * PAGE;
        let card_part = Rng(9).bytes(page(50) + 7);
        let mut image = card_part.clone();
        image[page(20)] ^= 1;
        image[page(21) + 100] ^= 1;
        let mut disk = Rng(10).bytes(start as usize);
        disk.extend_from_slice(&card_part);
        let (card_path, image_path) = (dir.join("disk.img"), dir.join("backup.img"));
        std::fs::write(&card_path, &disk).unwrap();
        std::fs::write(&image_path, &image).unwrap();
        let (open_card, open_image) = (opener(card_path), opener(image_path));
        let mut seen = Vec::new();
        let compared = compare(
            &CompareInput {
                open_card: &open_card,
                open_image: &open_image,
                window_start: start,
                total: image.len() as u64,
                chunk: page(8),
            },
            &mut |done, total| seen.push((done, total)),
            &|| false,
        )
        .unwrap();
        assert_eq!(compared.image_sha256, sha(&image));
        assert_eq!(compared.compared_bytes, image.len() as u64);
        assert_eq!(
            compared.ranges.len(),
            1,
            "pages 20 and 21 are next to each other"
        );
        assert_eq!(compared.ranges[0].offset, start + 20 * PAGE);
        assert_eq!(compared.ranges[0].length, 2 * PAGE);
        assert_eq!(compared.bytes_to_write(), 2 * PAGE);
        assert_eq!(seen.last(), Some(&(image.len() as u64, image.len() as u64)));
        assert!(
            seen.windows(2).all(|w| w[0].0 < w[1].0),
            "progress only moves forward"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn compare_stops_when_asked_and_names_an_unreadable_side() {
        let dir = temp("stop");
        let data = Rng(11).bytes(page(30));
        let (a, b) = (dir.join("a.img"), dir.join("b.img"));
        std::fs::write(&a, &data).unwrap();
        std::fs::write(&b, &data).unwrap();
        let (open_a, open_b) = (opener(a.clone()), opener(b));
        let input = CompareInput {
            open_card: &open_a,
            open_image: &open_b,
            window_start: 0,
            total: data.len() as u64,
            chunk: page(4),
        };
        let stopped = compare(&input, &mut |_, _| {}, &|| true).unwrap_err();
        assert_eq!(stopped.code, "cancelled");
        // A side shorter than the partition is a read failure, not a silent partial compare.
        std::fs::write(&a, &data[..page(10)]).unwrap();
        let short = compare(&input, &mut |_, _| {}, &|| false).unwrap_err();
        assert_eq!(short.code, "emummc_unreadable");
        assert!(short.still_safe.contains("Nothing was written"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_delta_holds_the_images_bytes_and_the_cards_old_hashes_and_catches_a_changed_image() {
        let dir = temp("delta");
        let card = Rng(12).bytes(page(30));
        let mut image = card.clone();
        image[page(4)..page(6)].copy_from_slice(&Rng(13).bytes(page(2)));
        image[page(20)] ^= 9;
        let ranges = build(&card, &image, 0, page(8), 0, MAX_RANGE);
        assert_eq!(ranges.len(), 2);
        let image_path = dir.join("backup.img");
        std::fs::write(&image_path, &image).unwrap();
        let open_image = opener(image_path.clone());
        let copy = dir.join("copy.img");
        std::fs::write(&copy, &card).unwrap();
        let meta = |created| DeltaMeta {
            target: ov::describe_target(&copy, None, 0).unwrap(),
            partitions: Vec::new(),
            window: (0, card.len() as u64),
            description: "restore test".to_string(),
            created,
        };
        let out = dir.join("restore.delta");
        let built = build_delta(&open_image, &ranges, meta(1), &out, &mut |_, _| {}, &|| {
            false
        })
        .unwrap();
        assert_eq!((built.ranges, built.bytes), (2, 3 * PAGE));
        let (manifest, start) = ov::read_manifest(&out).unwrap();
        assert_eq!(manifest.kind, "install");
        assert_eq!(manifest.total_bytes, 3 * PAGE);
        let delta = std::fs::read(&out).unwrap();
        let first = &manifest.ranges[0];
        assert_eq!(
            &delta[(start + first.data_offset) as usize
                ..(start + first.data_offset + first.length) as usize],
            &image[page(4)..page(6)]
        );
        // The writer applies it onto a copy of the card and the copy becomes the image; the undo file puts it back.
        let undo = dir.join("undo.delta");
        let report =
            crate::core::deltaapply::apply_delta_to_file(&out, &copy, Some(&undo), false).unwrap();
        assert!(report.verified);
        assert_eq!(std::fs::read(&copy).unwrap(), image);
        let undone = crate::core::deltaapply::apply_delta_to_file(
            &undo,
            &copy,
            Some(&dir.join("undo-of-undo.delta")),
            false,
        );
        assert!(undone.is_ok(), "{undone:?}");
        assert_eq!(std::fs::read(&copy).unwrap(), card);
        // A file that already exists is never overwritten, and a changed image is caught and leaves no half file.
        let again = build_delta(&open_image, &ranges, meta(1), &out, &mut |_, _| {}, &|| {
            false
        })
        .unwrap_err();
        assert_eq!(again.code, "build_failed");
        let mut changed = image.clone();
        changed[page(20)] ^= 1;
        std::fs::write(&image_path, &changed).unwrap();
        let out2 = dir.join("restore2.delta");
        let error = build_delta(
            &open_image,
            &ranges,
            meta(2),
            &out2,
            &mut |_, _| {},
            &|| false,
        )
        .unwrap_err();
        assert_eq!(error.code, "image_changed");
        assert!(!out2.exists() && !PathBuf::from(format!("{}.partial", out2.display())).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn verify_reads_every_range_back_and_names_the_first_difference() {
        let dir = temp("verify");
        let card = Rng(14).bytes(page(30));
        let mut image = card.clone();
        image[page(2)] ^= 1;
        image[page(25)] ^= 1;
        let ranges = build(&card, &image, 0, page(8), 0, MAX_RANGE);
        let (image_path, copy) = (dir.join("backup.img"), dir.join("copy.img"));
        std::fs::write(&image_path, &image).unwrap();
        let (open_image, open_copy) = (opener(image_path), opener(copy.clone()));
        // Not restored yet: the first range is the first difference.
        std::fs::write(&copy, &card).unwrap();
        let before = verify(&open_copy, &open_image, 0, &ranges, &mut |_, _| {}, &|| {
            false
        })
        .unwrap();
        assert!(!before.ok);
        assert_eq!(before.first_difference, Some(2 * PAGE));
        std::fs::write(&copy, &image).unwrap();
        let after = verify(&open_copy, &open_image, 0, &ranges, &mut |_, _| {}, &|| {
            false
        })
        .unwrap();
        assert_eq!(
            after,
            Verified {
                ranges_checked: 2,
                bytes_checked: 2 * PAGE,
                ok: true,
                first_difference: None
            }
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn mbr(entries: &[(u8, u32, u32)]) -> Vec<u8> {
        let mut sector = vec![0u8; 512];
        for (i, (kind, start, count)) in entries.iter().enumerate() {
            let e = 0x1be + i * 16;
            sector[e + 4] = *kind;
            sector[e + 8..e + 12].copy_from_slice(&start.to_le_bytes());
            sector[e + 12..e + 16].copy_from_slice(&count.to_le_bytes());
        }
        sector[510] = 0x55;
        sector[511] = 0xaa;
        sector
    }

    #[test]
    fn the_window_of_a_card_is_its_one_emummc_partition_and_anything_else_is_refused() {
        let ok = mbr(&[(0x0c, 8192, 1000), (0xe0, 60_981_248, 61_143_040)]);
        assert_eq!(
            window_from_mbr(&ok).unwrap(),
            (60_981_248 * 512, (60_981_248 + 61_143_040) * 512)
        );
        let none = window_from_mbr(&mbr(&[(0x0c, 8192, 1000)])).unwrap_err();
        assert_eq!(none.code, "no_emummc");
        assert!(
            none.what_happened
                .contains("no emuMMC kept as files was found")
        );
        assert!(!none.what_to_do.is_empty() && none.still_safe.contains("Nothing was written"));
        let two = window_from_mbr(&mbr(&[(0xe0, 100, 100), (0xe0, 300, 100)])).unwrap_err();
        assert_eq!(two.code, "several_emummc");
        let blank = window_from_mbr(&vec![0u8; 512]).unwrap_err();
        assert_eq!(blank.code, "no_partition_table");
    }

    #[test]
    fn the_checksum_file_is_matched_and_a_mismatch_or_unreadable_file_refuses() {
        let image = "7ed261498f92d3580cd5dbb7c8a8ac2067ff808fac6092351ce94ef5e2e99b3e";
        let path = Path::new("/x/backup.img.sha256");
        assert_eq!(sibling_checksum_path(Path::new("/x/backup.img")), path);
        assert_eq!(
            parse_checksum_file(&format!("{image}  backup.img\n")).as_deref(),
            Some(image)
        );
        assert_eq!(
            parse_checksum_file(&image.to_ascii_uppercase()).as_deref(),
            Some(image)
        );
        assert_eq!(parse_checksum_file("not a hash\n"), None);
        let absent = judge_checksum(None, image);
        assert_eq!(absent.status, ChecksumStatus::Absent);
        assert!(checksum_refusal(&absent).is_none());
        let good = judge_checksum(Some((path, &format!("{image}  backup.img"))), image);
        assert_eq!(good.status, ChecksumStatus::Match);
        assert!(checksum_refusal(&good).is_none());
        let other = "0".repeat(64);
        let bad = judge_checksum(Some((path, &other)), image);
        assert_eq!(bad.status, ChecksumStatus::Mismatch);
        let refusal = checksum_refusal(&bad).unwrap();
        assert_eq!(refusal.code, "checksum_mismatch");
        assert!(
            refusal.what_happened.contains(image)
                && refusal.still_safe.contains("Nothing was written")
        );
        let junk = judge_checksum(Some((path, "hello")), image);
        assert_eq!(junk.status, ChecksumStatus::Unreadable);
        assert_eq!(checksum_refusal(&junk).unwrap().code, "checksum_unreadable");
    }

    #[test]
    fn the_plan_hash_changes_with_the_card_the_image_and_every_range() {
        let identity = |label, image_sha| PlanIdentity {
            label,
            device_size: 1000,
            mbr_signature: "aabbccdd",
            first_sector_sha256: "ff",
            window: (10, 20),
            image_bytes: 10,
            image_sha256: image_sha,
        };
        let range = |offset| Range {
            offset,
            length: PAGE,
            old_sha256: "a".repeat(64),
            new_sha256: "b".repeat(64),
        };
        let base = plan_hash(&identity(Some("SWITCHTEST"), "11"), &[range(0)]);
        assert_eq!(base.len(), 16);
        assert_eq!(
            base,
            plan_hash(&identity(Some("SWITCHTEST"), "11"), &[range(0)])
        );
        assert_ne!(
            base,
            plan_hash(&identity(Some("SWITCHTEST"), "12"), &[range(0)])
        );
        assert_ne!(base, plan_hash(&identity(Some("OTHER"), "11"), &[range(0)]));
        assert_ne!(
            base,
            plan_hash(&identity(Some("SWITCHTEST"), "11"), &[range(PAGE)])
        );
        assert_ne!(base, plan_hash(&identity(Some("SWITCHTEST"), "11"), &[]));
    }

    #[test]
    fn a_change_to_the_first_page_of_an_image_file_is_noticed_but_not_on_a_card() {
        let r = |offset| Range {
            offset,
            length: PAGE,
            old_sha256: String::new(),
            new_sha256: String::new(),
        };
        assert!(changes_first_page(0, &[r(0), r(PAGE * 9)]));
        assert!(!changes_first_page(0, &[r(PAGE)]));
        assert!(!changes_first_page(0, &[]));
        assert!(!changes_first_page(
            60_981_248 * 512,
            &[r(60_981_248 * 512)]
        ));
    }
}
