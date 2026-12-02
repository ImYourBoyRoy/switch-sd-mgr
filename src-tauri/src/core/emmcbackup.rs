// ./src-tauri/src/core/emmcbackup.rs
//! Backups of an emuMMC: the image, its record (manifest), the guards that decide whether a backup may be put back on a card.
//! Operational Notes: a backup is ONE raw image file in the repository folder (`~/switch-sd-backups`), named `emummc-<card>-<date>.img`, next to
//! `<image>.sha256` (the checksum, `sha256sum` style) and `<image>.manifest.json` (the record). The image is the layout `emmcrestore` already reads:
//! 16 MiB the console never reads, then BOOT0, BOOT1 and the GPP. For an emuMMC on its own partition that is the partition itself; for one kept as
//! files it is 16 MiB of zeros followed by the joined files (BOOT0, BOOT1, the parts), so one format serves both and the restore path is the one that
//! exists. The copy is read-only on the card, written to `<name>.img.part`, hashed in the same single pass, renamed when complete, then read back from
//! the repository and compared with the hash before the record says it was checked. Nothing here ever writes a card.
//! The record ties a backup to the card (MBR disk signature, FAT volume serial, size, the emuMMC partition) and the console (a short code made from
//! device-unique key material, never a key; unknown when there is none or it is all zeros). `classify_identity` and `classify_layout` turn a record and
//! a target card into the guard of a restore: `match`, `different_card`, `different_console`, `unknown`, and the refusals `missing`, `size_differs`,
//! `type_differs`. Pure functions and file work only; the card is found and read by `core::api::backups`.
use super::deltaapply::{DeviceReader, FileDevice};
use super::emmcfw::Refusal;
use super::emmcrestore::Opener;
use super::nandstore::IMAGE_RESERVED_BYTES;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The record format this version writes and reads.
pub const FORMAT: u32 = 1;
/// A backup is only started when this much stays free on the computer afterwards, so the disk is never filled.
pub const RESERVE_BYTES: u64 = 15 << 30;
/// How much is read, written and hashed at a time.
pub const CHUNK: usize = 4 << 20;
/// The 16 MiB an image begins with.
pub const HEADER_BYTES: u64 = IMAGE_RESERVED_BYTES;
/// Why a backup was made.
pub const REASONS: [&str; 3] = ["manual", "before firmware update", "before restore"];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn refuse(code: &'static str, what: impl Into<String>, todo: impl Into<String>) -> Refusal {
    Refusal {
        code,
        what_happened: what.into(),
        still_safe:
            "Nothing was written to any card, and nothing on the console's own storage was touched."
                .to_string(),
        what_to_do: todo.into(),
    }
}

fn cancelled() -> Refusal {
    refuse(
        "cancelled",
        "It was stopped, and the unfinished copy was deleted.",
        "Run it again when you are ready.",
    )
}

pub fn valid_reason(reason: &str) -> bool {
    REASONS.contains(&reason)
}

// ---------------------------------------------------------------------------------------------
// The record

/// Which card the emuMMC was on. Every field is optional: what could not be read is left out, never guessed.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardIdentity {
    /// The label of the card's data partition (`SWITCHTEST`).
    #[serde(default)]
    pub label: Option<String>,
    /// The disk signature in the card's partition table (4 bytes, lowercase hex).
    #[serde(default)]
    pub mbr_signature: Option<String>,
    /// The volume serial of the card's data partition (`8A7B-667C`).
    #[serde(default)]
    pub fat_serial: Option<String>,
    /// The size of the whole card in bytes.
    #[serde(default)]
    pub size_bytes: Option<u64>,
    /// Where the emuMMC partition starts and how long it is (an emuMMC on its own partition only).
    #[serde(default)]
    pub partition_start: Option<u64>,
    #[serde(default)]
    pub partition_bytes: Option<u64>,
}

/// Which console the card belongs to: a short code made from device-unique key material (never a key). `None` when the keys hold none, or only zeros.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConsoleId {
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// Where the keys came from (`card_file`, `workspace`, `environment`, `home_folder`); never the path of a key.
    #[serde(default)]
    pub keys_source: Option<String>,
}

/// How the emuMMC is kept.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EmummcKind {
    Partition,
    Files,
}

impl EmummcKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Partition => "partition",
            Self::Files => "files",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmummcInfo {
    /// `partition` or `files`; `None` for an image whose record was added later (nothing says which).
    #[serde(default)]
    pub kind: Option<EmummcKind>,
    /// The emuMMC's own size: the partition, or the joined files (the image of files is 16 MiB longer).
    #[serde(default)]
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImageInfo {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

/// The record of one backup (`<image>.manifest.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupManifest {
    pub format: u32,
    pub id: String,
    /// RFC 3339, UTC.
    pub created: String,
    pub app_version: String,
    /// One of [`REASONS`].
    pub reason: String,
    #[serde(default)]
    pub source: CardIdentity,
    #[serde(default)]
    pub console: ConsoleId,
    #[serde(default)]
    pub emummc: EmummcInfo,
    /// The system software the emuMMC held, when the keys let the app read it.
    #[serde(default)]
    pub firmware_version: Option<String>,
    pub image: ImageInfo,
    /// When the image was last read back and found to match `image.sha256` (RFC 3339, UTC); `None`: not checked yet.
    #[serde(default)]
    pub verified_at: Option<String>,
    /// When a check last found the image is NOT what was recorded (RFC 3339, UTC); cleared by a check that matches. A damaged backup is never shown as good.
    #[serde(default)]
    pub check_failed_at: Option<String>,
}

/// `<image>.manifest.json`
pub fn manifest_path(image: &Path) -> PathBuf {
    let mut name = image.as_os_str().to_os_string();
    name.push(".manifest.json");
    PathBuf::from(name)
}

/// `<image>.part`: where the copy is made before it is renamed.
pub fn part_path(image: &Path) -> PathBuf {
    let mut name = image.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}

/// What sits next to an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Present(Box<BackupManifest>),
    Absent,
    /// A record file that cannot be read (the reason).
    Damaged(String),
}

pub fn read_record(image: &Path) -> Record {
    let path = manifest_path(image);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Record::Absent;
    };
    match serde_json::from_str::<BackupManifest>(&text) {
        Ok(m) if m.format <= FORMAT => Record::Present(Box::new(m)),
        Ok(m) => Record::Damaged(format!(
            "it was written by a newer version of this app (record format {})",
            m.format
        )),
        Err(e) => Record::Damaged(e.to_string()),
    }
}

/// Writes the record under a temporary name and renames it, so a record is whole or absent.
pub fn write_record(image: &Path, manifest: &BackupManifest) -> io::Result<()> {
    let path = manifest_path(image);
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    let text = serde_json::to_string_pretty(manifest).map_err(io::Error::other)?;
    {
        let mut file = open_new_private(&tmp, true)?;
        file.write_all(text.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, &path)
}

/// `<hash>  <file name>\n`, the `sha256sum` format that `emmcrestore::parse_checksum_file` reads.
pub fn write_checksum_file(image: &Path, sha256: &str) -> io::Result<()> {
    let path = super::emmcrestore::sibling_checksum_path(image);
    let name = image
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    std::fs::write(path, format!("{sha256}  {name}\n"))
}

fn open_new_private(path: &Path, replace: bool) -> io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.write(true);
    if replace {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// `emummc-<card>-<yyyymmdd-hhmmss>`: the id of a backup and the stem of its files.
pub fn backup_id(label: Option<&str>, created: chrono::DateTime<chrono::Utc>) -> String {
    let card: String = label
        .unwrap_or("card")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let card = card.trim_matches('-');
    format!(
        "emummc-{}-{}",
        if card.is_empty() { "card" } else { card },
        created.format("%Y%m%d-%H%M%S")
    )
}

/// A path for `<stem>.img` in `folder` that does not exist yet (and has no `.part` or record of that name either).
pub fn free_image_path(folder: &Path, stem: &str) -> PathBuf {
    let taken = |name: &str| {
        let image = folder.join(format!("{name}.img"));
        image.exists() || part_path(&image).exists() || manifest_path(&image).exists()
    };
    if !taken(stem) {
        return folder.join(format!("{stem}.img"));
    }
    (2..1000)
        .map(|n| format!("{stem}-{n}"))
        .find(|name| !taken(name))
        .map(|name| folder.join(format!("{name}.img")))
        .unwrap_or_else(|| folder.join(format!("{stem}-x.img")))
}

// ---------------------------------------------------------------------------------------------
// The guards

/// What a card is, as far as it can be told now (the same facts a record holds).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetFacts {
    pub card: CardIdentity,
    pub console: ConsoleId,
    /// `None`: the card has no emuMMC the app can use.
    pub kind: Option<EmummcKind>,
    /// The size of its emuMMC (the partition, or the joined files).
    pub bytes: Option<u64>,
}

/// Whether a backup came from this card and this console.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IdentityClass {
    /// The same card and the same console.
    Match,
    /// The same console, another card.
    DifferentCard,
    /// The console codes differ.
    DifferentConsole,
    /// There is no record, or either side has no console code: the app cannot tell.
    Unknown,
}

impl IdentityClass {
    pub fn word(self) -> &'static str {
        match self {
            Self::Match => "match",
            Self::DifferentCard => "different_card",
            Self::DifferentConsole => "different_console",
            Self::Unknown => "unknown",
        }
    }

    /// Everything but a match needs the stronger confirmation (the card's name typed, and an extra tick).
    pub fn needs_strong_confirmation(self) -> bool {
        self != Self::Match
    }
}

/// True when every identity fact both sides have agrees, and at least the disk signature is known on both. A fact only one side has proves nothing
/// either way, but a card whose disk signature cannot be read is never claimed to be the same card.
pub fn same_card(a: &CardIdentity, b: &CardIdentity) -> bool {
    fn agree<T: PartialEq>(x: &Option<T>, y: &Option<T>) -> bool {
        match (x, y) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        }
    }
    let signature = matches!((&a.mbr_signature, &b.mbr_signature), (Some(x), Some(y)) if x.eq_ignore_ascii_case(y));
    signature
        && agree(&a.fat_serial, &b.fat_serial)
        && agree(&a.size_bytes, &b.size_bytes)
        && agree(&a.partition_start, &b.partition_start)
        && agree(&a.partition_bytes, &b.partition_bytes)
}

pub fn classify_identity(manifest: Option<&BackupManifest>, target: &TargetFacts) -> IdentityClass {
    let Some(m) = manifest else {
        return IdentityClass::Unknown;
    };
    let (Some(from), Some(to)) = (&m.console.fingerprint, &target.console.fingerprint) else {
        return IdentityClass::Unknown;
    };
    if !from.eq_ignore_ascii_case(to) {
        return IdentityClass::DifferentConsole;
    }
    if same_card(&m.source, &target.card) {
        IdentityClass::Match
    } else {
        IdentityClass::DifferentCard
    }
}

/// Whether the backup's emuMMC is the same kind and size as the card's.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LayoutClass {
    Ok,
    /// The card has no emuMMC to put the backup onto.
    Missing,
    SizeDiffers,
    TypeDiffers,
}

impl LayoutClass {
    pub fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Missing => "missing",
            Self::SizeDiffers => "size_differs",
            Self::TypeDiffers => "type_differs",
        }
    }
}

pub fn classify_layout(manifest: Option<&BackupManifest>, target: &TargetFacts) -> LayoutClass {
    let Some(kind) = target.kind else {
        return LayoutClass::Missing;
    };
    let Some(m) = manifest else {
        return LayoutClass::Ok;
    };
    if m.emummc.kind.is_some_and(|k| k != kind) {
        return LayoutClass::TypeDiffers;
    }
    if let (Some(from), Some(to)) = (m.emummc.bytes, target.bytes)
        && from != to
    {
        return LayoutClass::SizeDiffers;
    }
    LayoutClass::Ok
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

/// The refusal for a layout that is not `Ok` (three plain parts), or `None`.
pub fn layout_refusal(
    class: LayoutClass,
    manifest: Option<&BackupManifest>,
    target: &TargetFacts,
    card: &str,
) -> Option<Refusal> {
    let kind_words = |kind: Option<EmummcKind>| match kind {
        Some(EmummcKind::Partition) => "on its own partition",
        Some(EmummcKind::Files) => "as files on the card",
        None => "in a way the app cannot see",
    };
    match class {
        LayoutClass::Ok => None,
        LayoutClass::Missing => Some(refuse(
            "guard_missing",
            format!(
                "{card} does not have an emuMMC to put this backup onto. A backup can only go back to where an emuMMC already is: making a new emuMMC partition is a separate job that can erase what is on the card, so it is not done here."
            ),
            "To use this card, make an emuMMC on it with Hekate on the console first (that can erase the card's other data, so copy what matters first), or choose a card that already has one. The backup itself is untouched.",
        )),
        LayoutClass::SizeDiffers => Some(refuse(
            "guard_size_differs",
            format!(
                "The emuMMC of {card} is {} but this backup is of an emuMMC of {}, so it does not fit exactly and is not put on the card.",
                gib(target.bytes.unwrap_or_default()),
                gib(manifest.and_then(|m| m.emummc.bytes).unwrap_or_default())
            ),
            "Use a backup made from this card's own emuMMC, or a card whose emuMMC is the same size. Nothing is resized here.",
        )),
        LayoutClass::TypeDiffers => Some(refuse(
            "guard_type_differs",
            format!(
                "{card} keeps its emuMMC {}, but this backup is of an emuMMC kept {}, so it is not put on the card.",
                kind_words(target.kind),
                kind_words(manifest.and_then(|m| m.emummc.kind))
            ),
            "Use a backup made from the same kind of emuMMC as the card has.",
        )),
    }
}

fn console_text(console: &ConsoleId) -> String {
    match &console.fingerprint {
        Some(code) => format!("console {code}"),
        None => "a console the app could not identify".to_string(),
    }
}

/// The plain sentence that names both sides, said before a restore and typed against for anything that is not a match.
pub fn identity_sentence(
    class: IdentityClass,
    manifest: Option<&BackupManifest>,
    target: &TargetFacts,
    target_name: &str,
) -> String {
    let to = format!(
        "you are about to replace the emuMMC on card {target_name} ({})",
        console_text(&target.console)
    );
    let Some(m) = manifest else {
        return format!("This backup has no record of where it came from; {to}.");
    };
    let from_card = match &m.source.label {
        Some(label) => format!("card {label}"),
        None => "a card the app did not record".to_string(),
    };
    if class == IdentityClass::Match {
        return format!(
            "This backup came from this card ({target_name}) and this console ({}).",
            m.console.fingerprint.as_deref().unwrap_or("?")
        );
    }
    format!(
        "This backup came from {} on {from_card}; {to}.",
        console_text(&m.console)
    )
}

/// One short reason the class is what it is.
pub fn identity_reason(
    class: IdentityClass,
    manifest: Option<&BackupManifest>,
    target: &TargetFacts,
) -> &'static str {
    match class {
        IdentityClass::Match => "Same card, same console.",
        IdentityClass::DifferentCard => "The same console, but not the same card.",
        IdentityClass::DifferentConsole => {
            "The console codes differ: this backup is from another console."
        }
        IdentityClass::Unknown => {
            if manifest.is_none() {
                "There is no record of where this backup came from."
            } else if manifest.is_some_and(|m| m.console.fingerprint.is_none()) {
                "The backup's record has no console code, so the app cannot tell which console it belongs to."
            } else if target.console.fingerprint.is_none() {
                "This card has no console code (no usable keys were found for it), so the app cannot tell which console it belongs to."
            } else {
                "The app cannot tell where this backup came from."
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Space and time

/// Whether there is room for an image of `need` bytes with the reserve left over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    Enough,
    /// How many more bytes would have to be free.
    Short(u64),
    /// The free space could not be read, so nothing is started.
    Unknown,
}

pub fn space_for(free: Option<u64>, need: u64) -> Space {
    let Some(free) = free else {
        return Space::Unknown;
    };
    let wanted = need.saturating_add(RESERVE_BYTES);
    if free >= wanted {
        Space::Enough
    } else {
        Space::Short(wanted - free)
    }
}

/// A fair range in whole minutes for a copy and the read-back of `bytes`: a card reader gives 15 to 90 MB/s (24 MB/s measured on a real card over USB,
/// 2026-12-02) and the computer's own disk 50 to 300 MB/s (62 MB/s measured for the read-back of the 29 GiB image).
pub fn estimate_minutes(bytes: u64) -> (u64, u64) {
    let b = bytes as f64;
    let low = b / 90e6 + b / 300e6;
    let high = b / 15e6 + b / 50e6;
    (
        (low / 60.0).ceil().max(1.0) as u64,
        (high / 60.0).ceil().max(1.0) as u64,
    )
}

// ---------------------------------------------------------------------------------------------
// The copy and the read-back

/// What a copy made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub bytes: u64,
    pub sha256: String,
}

fn write_failure(error: &dyn std::fmt::Display) -> Refusal {
    refuse(
        "backup_write_failed",
        format!("The backup file could not be written ({error})."),
        "Check the free space and that the backups folder can be written, then try again. The unfinished copy was deleted.",
    )
}

/// Copies `total` bytes read from `window_start` of the source into `part` (which must not exist), after `header_zeros` zero bytes, hashing everything
/// that is written in the same pass. The source is only read. On any failure or a stop the unfinished file is deleted.
pub fn copy_hash(
    open_source: Opener<'_>,
    window_start: u64,
    total: u64,
    header_zeros: u64,
    part: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> Result<Copied, Refusal> {
    let all = header_zeros + total;
    let mut source =
        open_source().map_err(|e| super::emmcrestore::read_refusal("The card's emuMMC", &e))?;
    // A file that is already there is never touched: only a file this call made is deleted when it fails.
    let mut out = open_new_private(part, false).map_err(|e| write_failure(&e))?;
    let result = (|| -> Result<Copied, Refusal> {
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        let zeros = vec![0u8; CHUNK];
        while done < header_zeros {
            if cancel() {
                return Err(cancelled());
            }
            let n = (header_zeros - done).min(CHUNK as u64) as usize;
            hasher.update(&zeros[..n]);
            out.write_all(&zeros[..n]).map_err(|e| write_failure(&e))?;
            done += n as u64;
            progress(done, all);
        }
        let mut buf = vec![0u8; CHUNK];
        let mut at = 0u64;
        while at < total {
            if cancel() {
                return Err(cancelled());
            }
            let n = (total - at).min(CHUNK as u64) as usize;
            source
                .read_at(window_start + at, &mut buf[..n])
                .map_err(|e| super::emmcrestore::read_refusal("The card's emuMMC", &e))?;
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| write_failure(&e))?;
            at += n as u64;
            done += n as u64;
            progress(done, all);
        }
        out.flush().map_err(|e| write_failure(&e))?;
        out.sync_all().map_err(|e| write_failure(&e))?;
        Ok(Copied {
            bytes: all,
            sha256: hex(&hasher.finalize()),
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(part);
    }
    result
}

/// Reads a whole file again from the medium and returns its SHA-256, checking it is `expected_len` long.
pub fn hash_file(
    path: &Path,
    expected_len: Option<u64>,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> Result<(String, u64), Refusal> {
    let mut reader = FileDevice::open_read(path)
        .map_err(|e| super::emmcrestore::read_refusal("The backup image", &e))?;
    reader.drop_cache();
    let len = reader
        .size()
        .map_err(|e| super::emmcrestore::read_refusal("The backup image", &e))?;
    if let Some(expected) = expected_len
        && expected != len
    {
        return Err(refuse(
            "image_size_changed",
            format!(
                "The backup image is {len} bytes, but its record says {expected}: it is not the file that was backed up."
            ),
            "Do not use this image. Make a new backup.",
        ));
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut at = 0u64;
    while at < len {
        if cancel() {
            return Err(cancelled());
        }
        let n = (len - at).min(CHUNK as u64) as usize;
        reader
            .read_at(at, &mut buf[..n])
            .map_err(|e| super::emmcrestore::read_refusal("The backup image", &e))?;
        hasher.update(&buf[..n]);
        at += n as u64;
        progress(at, len);
    }
    Ok((hex(&hasher.finalize()), len))
}

/// The volume serial of a FAT or exFAT boot sector (`8A7B-667C`), or `None` when the sector is not one.
pub fn fat_volume_serial(sector: &[u8]) -> Option<String> {
    if sector.len() < 512 || sector[510] != 0x55 || sector[511] != 0xaa {
        return None;
    }
    let at = if &sector[3..11] == b"EXFAT   " {
        0x64
    } else if sector[0x42] == 0x29 {
        0x43
    } else if sector[0x26] == 0x29 {
        0x27
    } else {
        return None;
    };
    let serial = u32::from_le_bytes([sector[at], sector[at + 1], sector[at + 2], sector[at + 3]]);
    Some(format!("{:04X}-{:04X}", serial >> 16, serial & 0xffff))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::deltaapply::FileDevice;
    use crate::core::overlay::PAGE;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-emmcbackup-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn bytes(seed: u8, n: usize) -> Vec<u8> {
        (0..n)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    fn opener(path: PathBuf) -> impl Fn() -> io::Result<Box<dyn DeviceReader>> + Sync {
        move || Ok(Box::new(FileDevice::open_read(&path)?) as Box<dyn DeviceReader>)
    }

    fn manifest(console: Option<&str>, signature: Option<&str>) -> BackupManifest {
        BackupManifest {
            format: FORMAT,
            id: "emummc-SWITCH2-20261202-101500".into(),
            created: "2026-12-02T10:15:00Z".into(),
            app_version: "0.0.0".into(),
            reason: "manual".into(),
            source: CardIdentity {
                label: Some("SWITCH2".into()),
                mbr_signature: signature.map(str::to_string),
                fat_serial: Some("18EF-3940".into()),
                size_bytes: Some(1000),
                partition_start: Some(4096),
                partition_bytes: Some(8192),
            },
            console: ConsoleId {
                fingerprint: console.map(str::to_string),
                keys_source: Some("card_file".into()),
            },
            emummc: EmummcInfo {
                kind: Some(EmummcKind::Partition),
                bytes: Some(8192),
            },
            firmware_version: Some("23.5.0".into()),
            image: ImageInfo {
                file: "x.img".into(),
                bytes: 8192,
                sha256: "0".repeat(64),
            },
            verified_at: None,
            check_failed_at: None,
        }
    }

    fn target(console: Option<&str>, signature: Option<&str>) -> TargetFacts {
        TargetFacts {
            card: CardIdentity {
                label: Some("SWITCHTEST".into()),
                mbr_signature: signature.map(str::to_string),
                fat_serial: Some("18EF-3940".into()),
                size_bytes: Some(1000),
                partition_start: Some(4096),
                partition_bytes: Some(8192),
            },
            console: ConsoleId {
                fingerprint: console.map(str::to_string),
                keys_source: None,
            },
            kind: Some(EmummcKind::Partition),
            bytes: Some(8192),
        }
    }

    #[test]
    fn every_identity_class_is_decided_from_the_record_and_the_card() {
        let code = "B855-E5CA-1234-ABCD";
        let m = manifest(Some(code), Some("85f737ee"));
        assert_eq!(
            classify_identity(Some(&m), &target(Some(code), Some("85F737EE"))),
            IdentityClass::Match
        );
        // The same console but another card: a different disk signature, serial, size or partition each make it another card.
        assert_eq!(
            classify_identity(Some(&m), &target(Some(code), Some("11111111"))),
            IdentityClass::DifferentCard
        );
        let mut other_serial = target(Some(code), Some("85f737ee"));
        other_serial.card.fat_serial = Some("0000-0000".into());
        assert_eq!(
            classify_identity(Some(&m), &other_serial),
            IdentityClass::DifferentCard
        );
        let mut other_size = target(Some(code), Some("85f737ee"));
        other_size.card.partition_bytes = Some(4096);
        assert_eq!(
            classify_identity(Some(&m), &other_size),
            IdentityClass::DifferentCard
        );
        // A card whose disk signature cannot be read is never claimed to be the same card.
        assert_eq!(
            classify_identity(Some(&m), &target(Some(code), None)),
            IdentityClass::DifferentCard
        );
        // The console codes differ.
        assert_eq!(
            classify_identity(
                Some(&m),
                &target(Some("0795-1111-2222-3333"), Some("85f737ee"))
            ),
            IdentityClass::DifferentConsole
        );
        // No record, or no console code on either side: unknown.
        assert_eq!(
            classify_identity(None, &target(Some(code), Some("85f737ee"))),
            IdentityClass::Unknown
        );
        assert_eq!(
            classify_identity(
                Some(&manifest(None, Some("85f737ee"))),
                &target(Some(code), Some("85f737ee"))
            ),
            IdentityClass::Unknown
        );
        assert_eq!(
            classify_identity(Some(&m), &target(None, Some("85f737ee"))),
            IdentityClass::Unknown
        );
        assert!(IdentityClass::Unknown.needs_strong_confirmation());
        assert!(IdentityClass::DifferentCard.needs_strong_confirmation());
        assert!(IdentityClass::DifferentConsole.needs_strong_confirmation());
        assert!(!IdentityClass::Match.needs_strong_confirmation());
    }

    #[test]
    fn the_layout_refuses_a_missing_partition_another_size_and_another_kind() {
        let m = manifest(Some("A"), Some("1"));
        let ok = target(Some("A"), Some("1"));
        assert_eq!(classify_layout(Some(&m), &ok), LayoutClass::Ok);
        assert_eq!(classify_layout(None, &ok), LayoutClass::Ok);
        let mut none = ok.clone();
        none.kind = None;
        none.bytes = None;
        assert_eq!(classify_layout(Some(&m), &none), LayoutClass::Missing);
        assert_eq!(classify_layout(None, &none), LayoutClass::Missing);
        let mut size = ok.clone();
        size.bytes = Some(4096);
        assert_eq!(classify_layout(Some(&m), &size), LayoutClass::SizeDiffers);
        let mut files = ok.clone();
        files.kind = Some(EmummcKind::Files);
        assert_eq!(classify_layout(Some(&m), &files), LayoutClass::TypeDiffers);
        // Every refusal is three plain parts with its own code, and the missing one says that making a partition is a separate job.
        for (class, code) in [
            (LayoutClass::Missing, "guard_missing"),
            (LayoutClass::SizeDiffers, "guard_size_differs"),
            (LayoutClass::TypeDiffers, "guard_type_differs"),
        ] {
            let r = layout_refusal(class, Some(&m), &size, "SWITCHTEST").unwrap();
            assert_eq!(r.code, code);
            assert!(!r.what_happened.is_empty() && !r.what_to_do.is_empty());
            assert!(r.still_safe.contains("Nothing was written"));
        }
        let missing = layout_refusal(LayoutClass::Missing, Some(&m), &none, "SWITCHTEST").unwrap();
        assert!(
            missing
                .what_happened
                .contains("separate job that can erase")
        );
        assert!(layout_refusal(LayoutClass::Ok, Some(&m), &ok, "X").is_none());
    }

    #[test]
    fn the_sentence_names_both_consoles_and_both_cards() {
        let a = "B855-E5CA-1234-ABCD";
        let b = "0795-1111-2222-3333";
        let m = manifest(Some(a), Some("1"));
        let t = target(Some(b), Some("2"));
        let s = identity_sentence(IdentityClass::DifferentConsole, Some(&m), &t, "SWITCHTEST");
        assert_eq!(
            s,
            format!(
                "This backup came from console {a} on card SWITCH2; you are about to replace the emuMMC on card SWITCHTEST (console {b})."
            )
        );
        let none = identity_sentence(IdentityClass::Unknown, None, &t, "SWITCHTEST");
        assert!(
            none.starts_with("This backup has no record of where it came from;")
                && none.contains(b)
        );
        let nocode = identity_sentence(
            IdentityClass::Unknown,
            Some(&manifest(None, None)),
            &target(None, None),
            "SWITCHTEST",
        );
        assert!(
            nocode.contains("a console the app could not identify")
                && !nocode.contains("console None")
        );
        let same = identity_sentence(
            IdentityClass::Match,
            Some(&m),
            &target(Some(a), Some("1")),
            "SWITCH2",
        );
        assert!(same.contains("this card") && same.contains(a));
        assert!(identity_reason(IdentityClass::Unknown, None, &t).contains("no record"));
        assert!(
            identity_reason(IdentityClass::Unknown, Some(&manifest(None, None)), &t)
                .contains("no console code")
        );
        assert!(
            identity_reason(IdentityClass::Unknown, Some(&m), &target(None, Some("1")))
                .contains("no console code")
        );
    }

    #[test]
    fn the_free_space_rule_keeps_the_reserve_and_an_unknown_answer_starts_nothing() {
        let need = 30u64 << 30;
        assert_eq!(space_for(Some(need + RESERVE_BYTES), need), Space::Enough);
        assert_eq!(
            space_for(Some(need + RESERVE_BYTES - 1), need),
            Space::Short(1)
        );
        assert_eq!(space_for(Some(0), need), Space::Short(need + RESERVE_BYTES));
        assert_eq!(space_for(None, need), Space::Unknown);
        let (low, high) = estimate_minutes(31_305_236_480);
        assert!(low >= 5 && low < high && high < 60, "{low} {high}");
        assert_eq!(estimate_minutes(1), (1, 1));
    }

    #[test]
    fn a_copy_is_hashed_in_one_pass_with_the_header_and_matches_a_second_reading() {
        let dir = temp("copy");
        let data = bytes(7, 6 * PAGE as usize + 100);
        let disk: Vec<u8> = [bytes(1, 1 << 16), data.clone()].concat();
        let src = dir.join("disk.img");
        std::fs::write(&src, &disk).unwrap();
        let open = opener(src);
        let part = dir.join("b.img.part");
        let mut seen = Vec::new();
        // A window inside the disk, with a header of 2 pages of zeros in front (the image of an emuMMC kept as files).
        let copied = copy_hash(
            &open,
            1 << 16,
            data.len() as u64,
            2 * PAGE,
            &part,
            &mut |d, t| seen.push((d, t)),
            &|| false,
        )
        .unwrap();
        let expected: Vec<u8> = [vec![0u8; 2 * PAGE as usize], data.clone()].concat();
        assert_eq!(copied.bytes, expected.len() as u64);
        assert_eq!(copied.sha256, sha(&expected));
        assert_eq!(std::fs::read(&part).unwrap(), expected);
        assert_eq!(
            seen.last(),
            Some(&(expected.len() as u64, expected.len() as u64))
        );
        assert!(seen.windows(2).all(|w| w[0].0 < w[1].0));
        // The read-back of the finished file gives the same hash and length.
        let (again, len) = hash_file(&part, Some(expected.len() as u64), &mut |_, _| {}, &|| {
            false
        })
        .unwrap();
        assert_eq!((again, len), (copied.sha256.clone(), expected.len() as u64));
        let wrong = hash_file(&part, Some(5), &mut |_, _| {}, &|| false).unwrap_err();
        assert_eq!(wrong.code, "image_size_changed");
        // The part file is never overwritten: a second copy to the same name fails and keeps the first.
        let clash = copy_hash(
            &open,
            1 << 16,
            data.len() as u64,
            0,
            &part,
            &mut |_, _| {},
            &|| false,
        )
        .unwrap_err();
        assert_eq!(clash.code, "backup_write_failed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stop_or_an_unreadable_source_deletes_the_unfinished_file() {
        let dir = temp("stop");
        let data = bytes(3, 20 * PAGE as usize);
        let src = dir.join("disk.img");
        std::fs::write(&src, &data).unwrap();
        let open = opener(src.clone());
        let stopped = copy_hash(
            &open,
            0,
            data.len() as u64,
            0,
            &dir.join("t.img.part"),
            &mut |_, _| {},
            &|| true,
        )
        .unwrap_err();
        assert_eq!(stopped.code, "cancelled");
        assert!(
            !dir.join("t.img.part").exists(),
            "a stopped copy leaves nothing behind"
        );
        assert!(
            stopped
                .still_safe
                .contains("Nothing was written to any card")
        );
        // A source shorter than the window is a read failure, and the partial file is deleted too.
        let short = copy_hash(
            &open,
            0,
            data.len() as u64 + 4096,
            0,
            &dir.join("u.img.part"),
            &mut |_, _| {},
            &|| false,
        )
        .unwrap_err();
        assert_eq!(short.code, "emummc_unreadable");
        assert!(!dir.join("u.img.part").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_record_is_written_whole_read_back_and_a_damaged_or_newer_one_is_named() {
        let dir = temp("record");
        let image = dir.join("emummc-x.img");
        assert_eq!(read_record(&image), Record::Absent);
        let m = manifest(Some("A"), Some("1"));
        write_record(&image, &m).unwrap();
        assert_eq!(read_record(&image), Record::Present(Box::new(m.clone())));
        assert!(!PathBuf::from(format!("{}.tmp", manifest_path(&image).display())).exists());
        let text = std::fs::read_to_string(manifest_path(&image)).unwrap();
        for field in [
            "\"format\"",
            "\"console\"",
            "\"fingerprint\"",
            "\"mbr_signature\"",
            "\"fat_serial\"",
            "\"verified_at\"",
            "\"reason\"",
        ] {
            assert!(text.contains(field), "{field}");
        }
        std::fs::write(manifest_path(&image), "{ not json").unwrap();
        assert!(matches!(read_record(&image), Record::Damaged(_)));
        let mut newer = m.clone();
        newer.format = FORMAT + 1;
        std::fs::write(
            manifest_path(&image),
            serde_json::to_string(&newer).unwrap(),
        )
        .unwrap();
        assert!(
            matches!(read_record(&image), Record::Damaged(why) if why.contains("newer version"))
        );
        write_checksum_file(&image, &"a".repeat(64)).unwrap();
        let line =
            std::fs::read_to_string(super::super::emmcrestore::sibling_checksum_path(&image))
                .unwrap();
        assert_eq!(
            super::super::emmcrestore::parse_checksum_file(&line),
            Some("a".repeat(64))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_are_made_from_the_card_and_the_time_and_never_collide() {
        let when = chrono::DateTime::parse_from_rfc3339("2026-12-02T10:15:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(
            backup_id(Some("SWITCHTEST"), when),
            "emummc-SWITCHTEST-20261202-101500"
        );
        assert_eq!(
            backup_id(Some("my card/1"), when),
            "emummc-my-card-1-20261202-101500"
        );
        assert_eq!(backup_id(None, when), "emummc-card-20261202-101500");
        let dir = temp("names");
        let first = free_image_path(&dir, "emummc-a");
        assert_eq!(first, dir.join("emummc-a.img"));
        std::fs::write(&first, b"x").unwrap();
        assert_eq!(
            free_image_path(&dir, "emummc-a"),
            dir.join("emummc-a-2.img")
        );
        assert!(
            valid_reason("manual") && valid_reason("before restore") && !valid_reason("because")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_volume_serial_is_read_from_fat32_fat16_and_exfat_boot_sectors() {
        let mut fat32 = vec![0u8; 512];
        fat32[0x42] = 0x29;
        fat32[0x43..0x47].copy_from_slice(&[0x7c, 0x66, 0x7b, 0x8a]);
        fat32[510] = 0x55;
        fat32[511] = 0xaa;
        assert_eq!(fat_volume_serial(&fat32).as_deref(), Some("8A7B-667C"));
        let mut fat16 = vec![0u8; 512];
        fat16[0x26] = 0x29;
        fat16[0x27..0x2b].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        fat16[510] = 0x55;
        fat16[511] = 0xaa;
        assert_eq!(fat_volume_serial(&fat16).as_deref(), Some("0403-0201"));
        let mut exfat = vec![0u8; 512];
        exfat[3..11].copy_from_slice(b"EXFAT   ");
        exfat[0x64..0x68].copy_from_slice(&[0xef, 0xbe, 0xad, 0xde]);
        exfat[510] = 0x55;
        exfat[511] = 0xaa;
        assert_eq!(fat_volume_serial(&exfat).as_deref(), Some("DEAD-BEEF"));
        assert_eq!(fat_volume_serial(&vec![0u8; 512]), None);
        assert_eq!(fat_volume_serial(&[0u8; 10]), None);
    }
}
