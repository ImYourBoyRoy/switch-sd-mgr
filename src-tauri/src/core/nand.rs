// ./src-tauri/src/core/nand.rs
//! Read-only Horizon NAND reader that reports the installed system firmware version.
//! Operational Notes: it opens images and devices read-only and never writes. It decrypts the
//! BIS SYSTEM partition with the console's own keys (prod.keys), reads the FAT32 volume,
//! finds the SystemVersion data archive (title 0100000000000809) and reads its version
//! record. Keys are only used in memory and are never printed or logged. Works on a raw
//! GPP image (for example Hekate's rawnand.bin parts) or on a partition-based emuMMC read
//! from the card's block device.
use super::nandstore::{self, NandStore};
use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, KeyIvInit, StreamCipher};
use anyhow::{Context, Result, anyhow, bail};
use ctr::Ctr128BE;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use xts_mode::Xts128;

const SECTOR: u64 = 512;
const BIS_BLOCK: u64 = 0x4000;
const SYSTEM_VERSION_TITLE: u64 = 0x0100_0000_0000_0809;
const MAX_NCA_FILES: usize = 4000;

/// prod.keys contents, kept in memory only.
pub struct Keys(HashMap<String, Vec<u8>>);

impl Keys {
    pub fn parse(text: &str) -> Self {
        let mut map = HashMap::new();
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            if value.len() % 2 != 0 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let bytes: Vec<u8> = (0..value.len() / 2)
                .filter_map(|i| u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).ok())
                .collect();
            map.insert(name.trim().to_ascii_lowercase(), bytes);
        }
        Self(map)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("Unable to read keys file {}", path.display()))?;
        Ok(Self::parse(&text))
    }

    pub fn get(&self, name: &str, len: usize) -> Result<&[u8]> {
        match self.0.get(name) {
            Some(bytes) if bytes.len() == len => Ok(bytes),
            Some(_) => bail!("Key {name} has an unexpected length"),
            None => bail!("Key {name} is missing from the keys file"),
        }
    }

    fn xts(&self, name: &str) -> Result<Xts128<Aes128>> {
        let bytes = self.get(name, 32)?;
        Ok(Xts128::new(
            crate::core::utils::aes128(&bytes[..16]),
            crate::core::utils::aes128(&bytes[16..]),
        ))
    }
}

fn big_endian_tweak(sector: u128) -> aes::cipher::Array<u8, aes::cipher::consts::U16> {
    crate::core::utils::be_tweak(sector)
}

/// A read-only `Read + Seek` view of a `NandStore`: one or more files that behave as a single image, a file-based emuMMC (BOOT0, BOOT1 and the
/// numbered parts joined), a partition backup set or a card's device. Every reader of this module reads through it.
pub struct SplitImage {
    store: Box<dyn NandStore>,
    pos: u64,
}

impl SplitImage {
    /// Opens what `first` names. A part file of a file-based emuMMC (`.../eMMC/00` with BOOT0 beside it), the emuMMC folder and a partition
    /// backup folder open as the whole logical device (BOOT0, BOOT1, then the GPP: read it at `GPP_OFFSET`). Anything else is `first` and every
    /// following numbered sibling (`rawnand.bin.00`, `.01`, ...); a path without a numeric suffix is opened as a single file.
    pub fn open(first: &Path) -> Result<Self> {
        if let Some(store) = nandstore::open_special(first, false)? {
            return Ok(Self::from_store(store));
        }
        let mut paths = vec![first.to_path_buf()];
        if let Some(name) = first.file_name().and_then(|n| n.to_str())
            && let Some((stem, suffix)) = name.rsplit_once('.')
            && let Ok(width) = suffix.parse::<u32>().map(|_| suffix.len())
        {
            let mut index = suffix.parse::<u32>()? + 1;
            loop {
                let next = first.with_file_name(format!("{stem}.{index:0width$}"));
                if !next.is_file() {
                    break;
                }
                paths.push(next);
                index += 1;
            }
        }
        Self::from_paths(&paths)
    }

    pub fn from_paths(paths: &[PathBuf]) -> Result<Self> {
        // A raw block device reports a length of 0 in its metadata; seeking to the end gives its real size.
        let store = nandstore::ConcatFiles::open(paths)
            .map_err(|e| anyhow!("Unable to open the image: {e}"))?;
        Ok(Self::from_store(Box::new(store)))
    }

    pub fn from_store(store: Box<dyn NandStore>) -> Self {
        Self { store, pos: 0 }
    }

    pub fn len(&self) -> u64 {
        self.store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.len() == 0
    }
}

impl Read for SplitImage {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let total = self.store.len();
        if self.pos >= total || buf.is_empty() {
            return Ok(0);
        }
        let n = buf.len().min((total - self.pos) as usize);
        self.store.read_at(self.pos, &mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

/// The FAT driver needs `Write`; this view is deliberately read-only.
impl Write for SplitImage {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "NAND access is read-only",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for SplitImage {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.store.len() as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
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

/// Reads a sub-range of a seekable source.
struct Window<R> {
    inner: R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<R: Read + Seek> Window<R> {
    fn new(inner: R, start: u64, len: u64) -> Self {
        Self {
            inner,
            start,
            len,
            pos: 0,
        }
    }
}

impl<R: Read + Seek> Read for Window<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let want = buf.len().min((self.len - self.pos) as usize);
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let read = self.inner.read(&mut buf[..want])?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl<R: Read + Seek> Seek for Window<R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.len as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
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

/// BIS AES-XTS view: 0x4000-byte blocks with a big-endian block-number tweak.
struct BisXts<R> {
    inner: R,
    xts: Xts128<Aes128>,
    len: u64,
    pos: u64,
    cache: Option<(u64, Vec<u8>)>,
}

impl<R: Read + Seek> BisXts<R> {
    fn new(inner: R, xts: Xts128<Aes128>, len: u64) -> Self {
        Self {
            inner,
            xts,
            len,
            pos: 0,
            cache: None,
        }
    }

    fn block(&mut self, index: u64) -> io::Result<&[u8]> {
        if self
            .cache
            .as_ref()
            .is_none_or(|(cached, _)| *cached != index)
        {
            let mut data = vec![0u8; BIS_BLOCK as usize];
            self.inner.seek(SeekFrom::Start(index * BIS_BLOCK))?;
            let mut filled = 0;
            while filled < data.len() {
                let read = self.inner.read(&mut data[filled..])?;
                if read == 0 {
                    break;
                }
                filled += read;
            }
            if filled < data.len() {
                data[filled..].fill(0);
            }
            self.xts.decrypt_area(
                &mut data,
                BIS_BLOCK as usize,
                index as u128,
                big_endian_tweak,
            );
            self.cache = Some((index, data));
        }
        Ok(&self.cache.as_ref().expect("cache was just filled").1)
    }
}

impl<R: Read + Seek> Read for BisXts<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let index = self.pos / BIS_BLOCK;
        let within = (self.pos % BIS_BLOCK) as usize;
        let remaining = (self.len - self.pos) as usize;
        let block = self.block(index)?;
        let count = buf.len().min(block.len() - within).min(remaining);
        buf[..count].copy_from_slice(&block[within..within + count]);
        self.pos += count as u64;
        Ok(count)
    }
}

impl<R: Read + Seek> Seek for BisXts<R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.len as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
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

/// The FAT driver needs `Write`; this view is deliberately read-only.
impl<R> Write for BisXts<R> {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "NAND access is read-only",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Read-write BIS AES-XTS view of a byte range of a seekable file (for example the SYSTEM
/// partition of a rehearsal image). Blocks of 0x4000 bytes are decrypted on first use, changed in
/// memory and written back encrypted on `flush`. It is only ever created on purpose by the
/// install rehearsal code; nothing opens a card or device through it by accident.
pub struct BisXtsRw<R: Read + Write + Seek> {
    inner: R,
    xts: Xts128<Aes128>,
    start: u64,
    len: u64,
    pos: u64,
    cache: HashMap<u64, (Vec<u8>, bool)>,
}

const CACHE_BLOCKS: usize = 256;

impl<R: Read + Write + Seek> BisXtsRw<R> {
    pub fn new(inner: R, xts: Xts128<Aes128>, start: u64, len: u64) -> Self {
        Self {
            inner,
            xts,
            start,
            len,
            pos: 0,
            cache: HashMap::new(),
        }
    }

    fn load(&mut self, index: u64) -> io::Result<()> {
        if self.cache.contains_key(&index) {
            return Ok(());
        }
        if self.cache.len() >= CACHE_BLOCKS {
            self.flush_blocks()?;
            self.cache.clear();
        }
        let mut data = vec![0u8; BIS_BLOCK as usize];
        self.inner
            .seek(SeekFrom::Start(self.start + index * BIS_BLOCK))?;
        self.inner.read_exact(&mut data)?;
        self.xts.decrypt_area(
            &mut data,
            BIS_BLOCK as usize,
            index as u128,
            big_endian_tweak,
        );
        self.cache.insert(index, (data, false));
        Ok(())
    }

    fn flush_blocks(&mut self) -> io::Result<()> {
        let mut dirty: Vec<u64> = self
            .cache
            .iter()
            .filter(|(_, (_, changed))| *changed)
            .map(|(index, _)| *index)
            .collect();
        dirty.sort_unstable();
        for index in dirty {
            let (plain, changed) = self.cache.get_mut(&index).expect("block is cached");
            let mut data = plain.clone();
            self.xts.encrypt_area(
                &mut data,
                BIS_BLOCK as usize,
                index as u128,
                big_endian_tweak,
            );
            self.inner
                .seek(SeekFrom::Start(self.start + index * BIS_BLOCK))?;
            self.inner.write_all(&data)?;
            *changed = false;
        }
        Ok(())
    }
}

impl<R: Read + Write + Seek> Read for BisXtsRw<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let index = self.pos / BIS_BLOCK;
        let within = (self.pos % BIS_BLOCK) as usize;
        let remaining = (self.len - self.pos) as usize;
        self.load(index)?;
        let block = &self.cache[&index].0;
        let count = buf.len().min(block.len() - within).min(remaining);
        buf[..count].copy_from_slice(&block[within..within + count]);
        self.pos += count as u64;
        Ok(count)
    }
}

impl<R: Read + Write + Seek> Write for BisXtsRw<R> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos >= self.len {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "write past the end of the partition",
            ));
        }
        let index = self.pos / BIS_BLOCK;
        let within = (self.pos % BIS_BLOCK) as usize;
        let remaining = (self.len - self.pos) as usize;
        self.load(index)?;
        let entry = self.cache.get_mut(&index).expect("block is cached");
        let count = buf.len().min(entry.0.len() - within).min(remaining);
        entry.0[within..within + count].copy_from_slice(&buf[..count]);
        entry.1 = true;
        self.pos += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_blocks()?;
        self.inner.flush()
    }
}

impl<R: Read + Write + Seek> Seek for BisXtsRw<R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.len as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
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

impl<R: Read + Write + Seek> Drop for BisXtsRw<R> {
    fn drop(&mut self) {
        let _ = self.flush_blocks();
        let _ = self.inner.flush();
    }
}

/// Opens the SYSTEM partition of the GPP image that starts at `base` inside `file` for reading
/// and writing, returning the encrypted view and the partition's absolute byte range.
pub fn open_system_rw<R: Read + Write + Seek>(
    file: R,
    base: u64,
    keys: &Keys,
) -> Result<BisXtsRw<R>> {
    open_partition_rw(file, base, keys, "SYSTEM")
}

/// Like `open_system_rw` for any BIS-encrypted FAT partition (`SYSTEM`, `USER`).
pub fn open_partition_rw<R: Read + Write + Seek>(
    mut file: R,
    base: u64,
    keys: &Keys,
    name: &str,
) -> Result<BisXtsRw<R>> {
    let partitions = read_partitions(&mut file, base)?;
    let system = partitions
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| anyhow!("{name} partition not found"))?;
    let start = base + system.first_lba * SECTOR;
    let len = (system.last_lba + 1 - system.first_lba) * SECTOR;
    let xts = keys.xts("bis_key_02").or_else(|_| keys.xts("bis_key_03"))?;
    Ok(BisXtsRw::new(file, xts, start, len))
}

/// Absolute byte offset and length of a named partition of the GPP image at `base`.
pub fn partition_range<R: Read + Seek>(file: &mut R, base: u64, name: &str) -> Result<(u64, u64)> {
    let partitions = read_partitions(file, base)?;
    let found = partitions
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| anyhow!("partition {name} not found"))?;
    Ok((
        base + found.first_lba * SECTOR,
        (found.last_lba + 1 - found.first_lba) * SECTOR,
    ))
}

#[derive(Debug, Clone, Serialize)]
pub struct Partition {
    pub name: String,
    pub first_lba: u64,
    pub last_lba: u64,
}

/// Parses the GPT of a raw GPP image (`base` is the byte offset of the image start).
pub fn read_partitions<R: Read + Seek>(source: &mut R, base: u64) -> Result<Vec<Partition>> {
    let mut header = [0u8; 512];
    source.seek(SeekFrom::Start(base + SECTOR))?;
    source.read_exact(&mut header)?;
    if &header[..8] != b"EFI PART" {
        bail!("No GPT found: this does not look like a Switch GPP image (wrong offset?)");
    }
    let entries_lba = u64::from_le_bytes(header[72..80].try_into()?);
    let count = u32::from_le_bytes(header[80..84].try_into()?).min(128) as usize;
    let entry_size = u32::from_le_bytes(header[84..88].try_into()?) as usize;
    if !(128..=512).contains(&entry_size) {
        bail!("Unexpected GPT entry size {entry_size}");
    }
    let mut table = vec![0u8; count * entry_size];
    source.seek(SeekFrom::Start(base + entries_lba * SECTOR))?;
    source.read_exact(&mut table)?;
    let mut partitions = Vec::new();
    for entry in table.chunks(entry_size) {
        if entry[..16].iter().all(|b| *b == 0) {
            continue;
        }
        let units: Vec<u16> = entry[56..128]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        partitions.push(Partition {
            name: String::from_utf16_lossy(&units),
            first_lba: u64::from_le_bytes(entry[32..40].try_into()?),
            last_lba: u64::from_le_bytes(entry[40..48].try_into()?),
        });
    }
    Ok(partitions)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SystemVersion {
    pub major: u8,
    pub minor: u8,
    pub micro: u8,
    pub display_version: String,
    pub display_title: String,
}

impl SystemVersion {
    /// Parses the 0x100-byte SystemVersion record.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 0x100 {
            bail!("SystemVersion record is too short");
        }
        let text = |range: std::ops::Range<usize>| {
            let bytes = &data[range];
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).to_string()
        };
        Ok(Self {
            major: data[0],
            minor: data[1],
            micro: data[2],
            display_version: text(0x68..0x80),
            display_title: text(0x80..0x100),
        })
    }

    pub fn as_triplet(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.micro)
    }
}

struct NcaHeader {
    content_type: u8,
    key_area_index: u8,
    key_generation: u8,
    program_id: u64,
    encrypted_keys: [u8; 64],
    sections: Vec<NcaSection>,
}

struct NcaSection {
    start: u64,
    end: u64,
    fs_type: u8,
    encryption: u8,
    ivfc_data_offset: u64,
    /// Offset and size, inside the section, of the PFS0 data layer (HierarchicalSha256 only).
    pfs_data: Option<(u64, u64)>,
    counter: [u8; 8],
}

impl NcaHeader {
    /// Parses a decrypted 0xC00-byte NCA header.
    fn parse(header: &[u8]) -> Result<Self> {
        if header.len() < 0xC00 {
            bail!("NCA header is too short");
        }
        if &header[0x200..0x204] != b"NCA3" {
            bail!("Not an NCA3 header");
        }
        let le64 = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap());
        let le32 = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let mut sections = Vec::new();
        for index in 0..4usize {
            let entry = 0x240 + index * 0x10;
            let start = u64::from(le32(entry)) * 0x200;
            let end = u64::from(le32(entry + 4)) * 0x200;
            if end <= start {
                continue;
            }
            let fs = 0x400 + index * 0x200;
            let mut ivfc_data_offset = 0;
            if &header[fs + 8..fs + 12] == b"IVFC" {
                // Six level descriptors of 0x18 bytes follow the 0x10-byte IVFC preamble
                // (magic, id, master hash size, level count); the last one is the data level.
                ivfc_data_offset = le64(fs + 8 + 0x10 + 5 * 0x18);
            }
            // HierarchicalSha256 (PFS0): master hash, block size, layer count, then (offset,
            // size) regions; the second region is the PFS0 data.
            let pfs_data =
                (header[fs + 3] == 2).then(|| (le64(fs + 0x30 + 0x10), le64(fs + 0x30 + 0x18)));
            let mut counter = [0u8; 8];
            for (i, byte) in counter.iter_mut().enumerate() {
                *byte = header[fs + 0x140 + 7 - i];
            }
            sections.push(NcaSection {
                start,
                end,
                fs_type: header[fs + 2],
                encryption: header[fs + 4],
                ivfc_data_offset,
                pfs_data,
                counter,
            });
        }
        let mut encrypted_keys = [0u8; 64];
        encrypted_keys.copy_from_slice(&header[0x300..0x340]);
        Ok(Self {
            content_type: header[0x205],
            key_area_index: header[0x207],
            key_generation: header[0x206].max(header[0x220]),
            program_id: le64(0x210),
            encrypted_keys,
            sections,
        })
    }

    fn content_key(&self, keys: &Keys) -> Result<[u8; 16]> {
        let generation = self.key_generation.saturating_sub(1);
        let family = match self.key_area_index {
            0 => "application",
            1 => "ocean",
            _ => "system",
        };
        let kek = keys.get(&format!("key_area_key_{family}_{generation:02x}"), 16)?;
        let mut key = aes::cipher::Array::<u8, aes::cipher::consts::U16>::try_from(
            &self.encrypted_keys[32..48],
        )
        .expect("a wrapped key is 16 bytes");
        crate::core::utils::aes128(kek).decrypt_block(&mut key);
        Ok(key.into())
    }
}

fn decrypt_nca_header(raw: &[u8], keys: &Keys) -> Result<Vec<u8>> {
    let mut header = raw.to_vec();
    keys.xts("header_key")?
        .decrypt_area(&mut header, 0x200, 0, big_endian_tweak);
    Ok(header)
}

/// AES-CTR decrypt of NCA data located at an absolute NCA offset.
fn ctr_decrypt(key: &[u8; 16], section_counter: &[u8; 8], absolute_offset: u64, data: &mut [u8]) {
    let mut iv = [0u8; 16];
    iv[..8].copy_from_slice(section_counter);
    iv[8..].copy_from_slice(&(absolute_offset / 16).to_be_bytes());
    let mut cipher =
        Ctr128BE::<Aes128>::new_from_slices(key, &iv).expect("a 16-byte key and a 16-byte counter");
    cipher.apply_keystream(data);
}

/// What one NCA turned out to be.
struct NcaProbe {
    program_id: u64,
    content_type: u8,
    version: Option<SystemVersion>,
}

/// Decrypts an NCA header and, for the SystemVersion data archive, reads the version record.
/// Returns None when the file is not a readable NCA3.
fn probe_nca<R: Read + Seek>(nca: &mut R, keys: &Keys) -> Result<Option<NcaProbe>> {
    let mut raw = vec![0u8; 0xC00];
    nca.seek(SeekFrom::Start(0))?;
    if nca.read_exact(&mut raw).is_err() {
        return Ok(None);
    }
    let header = match decrypt_nca_header(&raw, keys).and_then(|h| NcaHeader::parse(&h)) {
        Ok(header) => header,
        Err(_) => return Ok(None),
    };
    if header.program_id != SYSTEM_VERSION_TITLE || header.content_type != 4 {
        return Ok(Some(NcaProbe {
            program_id: header.program_id,
            content_type: header.content_type,
            version: None,
        }));
    }
    let key = header.content_key(keys)?;
    let section = header
        .sections
        .iter()
        .find(|s| s.fs_type == 0 && s.encryption == 3)
        .ok_or_else(|| anyhow!("SystemVersion NCA has no AES-CTR RomFS section"))?;

    let mut read_at = |section_offset: u64, len: usize| -> Result<Vec<u8>> {
        let absolute = section.start + section.ivfc_data_offset + section_offset;
        let aligned = absolute & !0xF;
        let lead = (absolute - aligned) as usize;
        let mut data = vec![0u8; lead + len];
        nca.seek(SeekFrom::Start(aligned))?;
        nca.read_exact(&mut data)?;
        ctr_decrypt(&key, &section.counter, aligned, &mut data);
        Ok(data[lead..].to_vec())
    };

    // RomFS header: header size, then (offset, size) pairs for hash/meta tables, then data offset.
    let romfs = read_at(0, 0x50)?;
    let le = |at: usize| u64::from_le_bytes(romfs[at..at + 8].try_into().unwrap());
    let file_meta_offset = le(0x38);
    let data_offset = le(0x48);
    // Walk the file table (entries link through `sibling`) and pick the SystemVersion record
    // named "file"; the archive also holds a small digest file.
    // Entry layout: parent u32, sibling u32, data offset u64, data size u64, hash u32,
    // name length u32, name bytes.
    let mut next = 0u64;
    let mut found: Option<(u64, u64)> = None;
    for _ in 0..16 {
        let entry = read_at(file_meta_offset + next, 0x40)?;
        let sibling = u32::from_le_bytes(entry[4..8].try_into().unwrap());
        let file_data_offset = u64::from_le_bytes(entry[8..16].try_into().unwrap());
        let file_size = u64::from_le_bytes(entry[16..24].try_into().unwrap());
        let name_len = (u32::from_le_bytes(entry[28..32].try_into().unwrap()) as usize).min(0x20);
        if &entry[32..32 + name_len] == b"file" {
            found = Some((file_data_offset, file_size));
            break;
        }
        if sibling == u32::MAX {
            break;
        }
        next = u64::from(sibling);
    }
    let (file_data_offset, file_size) =
        found.ok_or_else(|| anyhow!("SystemVersion archive has no file named \"file\""))?;
    if !(0x100..=0x1000).contains(&file_size) {
        bail!("SystemVersion file has an unexpected size {file_size}");
    }
    let record = read_at(data_offset + file_data_offset, file_size as usize)?;
    Ok(Some(NcaProbe {
        program_id: header.program_id,
        content_type: header.content_type,
        version: Some(SystemVersion::parse(&record)?),
    }))
}

/// Program id and content type from an NCA header (read-only).
pub fn nca_brief<R: Read + Seek>(nca: &mut R, keys: &Keys) -> Result<(u64, u8)> {
    let mut raw = vec![0u8; 0xC00];
    nca.seek(SeekFrom::Start(0))?;
    nca.read_exact(&mut raw)?;
    let header = decrypt_nca_header(&raw, keys).and_then(|h| NcaHeader::parse(&h))?;
    Ok((header.program_id, header.content_type))
}

/// Facts from an NCA header that matter to an installer (read-only).
#[derive(Debug, Clone, Serialize)]
pub struct NcaHeaderInfo {
    /// 0 Program, 1 Meta, 2 Control, 3 Manual, 4 Data, 5 PublicData.
    pub content_type: u8,
    pub distribution_type: u8,
    pub program_id: u64,
    pub content_size: u64,
    /// Master key generation the NCA was built for.
    pub key_generation: u8,
    /// Lower-case hex of the 16-byte rights id; all zeros means the NCA does not use a title key.
    pub rights_id: String,
    pub uses_title_key: bool,
}

/// Decrypts the 0xC00-byte header of an NCA and reports installer-relevant fields.
pub fn nca_header_info<R: Read + Seek>(nca: &mut R, keys: &Keys) -> Result<NcaHeaderInfo> {
    let mut raw = vec![0u8; 0xC00];
    nca.seek(SeekFrom::Start(0))?;
    nca.read_exact(&mut raw)?;
    let header = decrypt_nca_header(&raw, keys)?;
    NcaHeader::parse(&header)?;
    let rights = &header[0x230..0x240];
    Ok(NcaHeaderInfo {
        content_type: header[0x205],
        distribution_type: header[0x204],
        program_id: u64::from_le_bytes(header[0x210..0x218].try_into()?),
        content_size: u64::from_le_bytes(header[0x208..0x210].try_into()?),
        key_generation: header[0x206].max(header[0x220]),
        rights_id: rights.iter().map(|b| format!("{b:02x}")).collect(),
        uses_title_key: rights.iter().any(|b| *b != 0),
    })
}

/// One section of an NCA as found in its header.
#[derive(Debug, Clone, Serialize)]
pub struct NcaSectionInfo {
    pub index: usize,
    pub start: u64,
    pub end: u64,
    pub fs_type: u8,
    pub encryption: u8,
}

/// Decrypts every section of an NCA into memory (read-only; for analysis of small NCAs).
pub fn decrypt_nca_sections<R: Read + Seek>(
    nca: &mut R,
    keys: &Keys,
    max_total: u64,
) -> Result<Vec<(NcaSectionInfo, Vec<u8>)>> {
    let mut raw = vec![0u8; 0xC00];
    nca.seek(SeekFrom::Start(0))?;
    nca.read_exact(&mut raw)?;
    let header = decrypt_nca_header(&raw, keys).and_then(|h| NcaHeader::parse(&h))?;
    let key = header.content_key(keys)?;
    let mut out = Vec::new();
    let mut total = 0u64;
    for (index, section) in header.sections.iter().enumerate() {
        let len = section.end.saturating_sub(section.start);
        total += len;
        if total > max_total {
            bail!("NCA sections exceed {max_total} bytes");
        }
        let data = read_section(nca, section, &key, 0, len as usize)?;
        out.push((
            NcaSectionInfo {
                index,
                start: section.start,
                end: section.end,
                fs_type: section.fs_type,
                encryption: section.encryption,
            },
            data,
        ));
    }
    Ok(out)
}

/// Reads and decrypts `len` bytes at `offset` inside a section of an NCA.
fn read_section<R: Read + Seek>(
    nca: &mut R,
    section: &NcaSection,
    key: &[u8; 16],
    offset: u64,
    len: usize,
) -> Result<Vec<u8>> {
    let absolute = section.start + offset;
    let aligned = absolute & !0xF;
    let lead = (absolute - aligned) as usize;
    let mut data = vec![0u8; lead + len];
    nca.seek(SeekFrom::Start(aligned))?;
    nca.read_exact(&mut data)?;
    if section.encryption == 3 {
        ctr_decrypt(key, &section.counter, aligned, &mut data);
    } else if section.encryption != 1 {
        bail!("Unsupported NCA section encryption {}", section.encryption);
    }
    Ok(data[lead..].to_vec())
}

/// For a Meta NCA (content type 1), returns the raw `*.cnmt` file inside its PFS0 section.
/// Returns None for any other NCA. Read-only.
pub fn read_cnmt<R: Read + Seek>(nca: &mut R, keys: &Keys) -> Result<Option<Vec<u8>>> {
    let mut raw = vec![0u8; 0xC00];
    nca.seek(SeekFrom::Start(0))?;
    nca.read_exact(&mut raw)?;
    let header = decrypt_nca_header(&raw, keys).and_then(|h| NcaHeader::parse(&h))?;
    if header.content_type != 1 {
        return Ok(None);
    }
    let key = header.content_key(keys)?;
    let section = header
        .sections
        .iter()
        .find(|s| s.fs_type == 1 && s.pfs_data.is_some())
        .ok_or_else(|| anyhow!("Meta NCA has no PFS0 section"))?;
    let (data_offset, data_size) = section.pfs_data.unwrap_or_default();
    if data_size == 0 || data_size > 0x10_0000 {
        bail!("Unexpected PFS0 size {data_size}");
    }
    let pfs = read_section(nca, section, &key, data_offset, data_size as usize)?;
    if pfs.len() < 0x10 || &pfs[..4] != b"PFS0" {
        bail!("Meta NCA section is not a PFS0");
    }
    let count = u32::from_le_bytes(pfs[4..8].try_into()?) as usize;
    let strings = u32::from_le_bytes(pfs[8..12].try_into()?) as usize;
    let table = 0x10 + count * 0x18;
    let data_start = table + strings;
    for index in 0..count.min(32) {
        let entry = &pfs[0x10 + index * 0x18..0x10 + (index + 1) * 0x18];
        let offset = u64::from_le_bytes(entry[..8].try_into()?) as usize;
        let size = u64::from_le_bytes(entry[8..16].try_into()?) as usize;
        let name_at = table + u32::from_le_bytes(entry[16..20].try_into()?) as usize;
        let name_end = pfs[name_at..]
            .iter()
            .position(|b| *b == 0)
            .map_or(pfs.len(), |n| name_at + n);
        if pfs[name_at..name_end].ends_with(b".cnmt") {
            let start = data_start + offset;
            return pfs
                .get(start..start + size)
                .map(|bytes| Some(bytes.to_vec()))
                .ok_or_else(|| anyhow!("CNMT lies outside the PFS0 data"));
        }
    }
    bail!("Meta NCA holds no .cnmt file")
}

/// Reads every file of the RomFS section of an NCA into memory (read-only, size limited).
/// Keys are full paths such as `nx/package2`.
pub fn extract_romfs<R: Read + Seek>(
    nca: &mut R,
    keys: &Keys,
    max_total: usize,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>> {
    extract_romfs_with_title_key(nca, keys, max_total, None)
}

/// Unwraps a ticket's encrypted title key (the first 16 bytes of its title key block) with the
/// `titlekek` of the given master key revision (the last byte of the rights id).
pub fn unwrap_title_key(keys: &Keys, encrypted: &[u8], revision: u8) -> Result<[u8; 16]> {
    if encrypted.len() < 16 {
        bail!("title key block is too short");
    }
    let kek = keys.get(&format!("titlekek_{revision:02x}"), 16)?;
    let mut key = aes::cipher::Array::<u8, aes::cipher::consts::U16>::try_from(&encrypted[..16])
        .expect("a wrapped key is 16 bytes");
    crate::core::utils::aes128(kek).decrypt_block(&mut key);
    Ok(key.into())
}

/// Like `extract_romfs`, for NCAs whose rights id is set: `title_key` (already unwrapped, see
/// `unwrap_title_key`) replaces the key-area key. `None` keeps the key-area behaviour.
pub fn extract_romfs_with_title_key<R: Read + Seek>(
    nca: &mut R,
    keys: &Keys,
    max_total: usize,
    title_key: Option<[u8; 16]>,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>> {
    let mut raw = vec![0u8; 0xC00];
    nca.seek(SeekFrom::Start(0))?;
    nca.read_exact(&mut raw)?;
    let header = decrypt_nca_header(&raw, keys).and_then(|h| NcaHeader::parse(&h))?;
    let key = match title_key {
        Some(key) => key,
        None => header.content_key(keys)?,
    };
    let section = header
        .sections
        .iter()
        .find(|s| s.fs_type == 0 && s.ivfc_data_offset != 0)
        .ok_or_else(|| anyhow!("NCA has no RomFS section"))?;
    let base = section.ivfc_data_offset;
    let head = read_section(nca, section, &key, base, 0x50)?;
    let le = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().unwrap());
    let (dir_off, dir_size) = (le(0x18), le(0x20));
    let (file_off, file_size) = (le(0x38), le(0x40));
    let data_off = le(0x48);
    if dir_size > 0x40_0000 || file_size > 0x40_0000 {
        bail!("RomFS tables are implausibly large");
    }
    let dirs = read_section(nca, section, &key, base + dir_off, dir_size as usize)?;
    let files = read_section(nca, section, &key, base + file_off, file_size as usize)?;
    let u32_at = |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let name_at = |data: &[u8], at: usize, len_at: usize| {
        let len = u32_at(data, len_at) as usize;
        String::from_utf8_lossy(&data[at..(at + len).min(data.len())]).to_string()
    };
    // Directory path by walking parent links.
    let dir_path = |mut index: usize| -> String {
        let mut parts = Vec::new();
        for _ in 0..32 {
            if index == 0 {
                break;
            }
            parts.push(name_at(&dirs, index + 0x18, index + 0x14));
            index = u32_at(&dirs, index) as usize;
        }
        parts.reverse();
        parts.join("/")
    };
    let mut out = std::collections::BTreeMap::new();
    let mut total = 0usize;
    let mut at = 0usize;
    while at + 0x20 <= files.len() {
        let parent = u32_at(&files, at) as usize;
        let offset = u64::from_le_bytes(files[at + 8..at + 16].try_into().unwrap());
        let size = u64::from_le_bytes(files[at + 16..at + 24].try_into().unwrap());
        let name_len = u32_at(&files, at + 28) as usize;
        let name = name_at(&files, at + 0x20, at + 28);
        let entry_len = (0x20 + name_len).div_ceil(4) * 4;
        total += size as usize;
        if total > max_total {
            bail!("RomFS holds more than {max_total} bytes");
        }
        let data = read_section(nca, section, &key, base + data_off + offset, size as usize)?;
        let dir = dir_path(parent);
        let path = if dir.is_empty() {
            name
        } else {
            format!("{dir}/{name}")
        };
        out.insert(path, data);
        at += entry_len;
    }
    Ok(out)
}

/// Decrypts a whole raw GPP partition (for example `BCPKG2-1-Normal-Main`) with a BIS key.
pub fn read_partition_decrypted<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    partition: &str,
    bis_key: &str,
) -> Result<Vec<u8>> {
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let found = partitions
        .iter()
        .find(|p| p.name == partition)
        .ok_or_else(|| anyhow!("partition {partition} not found"))?;
    let len = (found.last_lba + 1 - found.first_lba) * SECTOR;
    if len > 64 * 1024 * 1024 {
        bail!("Refusing to load a {len} byte partition into memory");
    }
    let window = Window::new(source, base + found.first_lba * SECTOR, len);
    let mut bis = BisXts::new(window, keys.xts(bis_key)?, len);
    let mut data = vec![0u8; len as usize];
    bis.read_exact(&mut data)?;
    Ok(data)
}

/// Reads a whole raw (undecrypted) partition into memory; BCPKG2 partitions are stored plain.
pub fn read_partition_raw<R: Read + Seek>(
    source: R,
    base: u64,
    partition: &str,
) -> Result<Vec<u8>> {
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let found = partitions
        .iter()
        .find(|p| p.name == partition)
        .ok_or_else(|| anyhow!("partition {partition} not found"))?;
    let len = (found.last_lba + 1 - found.first_lba) * SECTOR;
    if len > 64 * 1024 * 1024 {
        bail!("Refusing to load a {len} byte partition into memory");
    }
    let mut data = vec![0u8; len as usize];
    source.seek(SeekFrom::Start(base + found.first_lba * SECTOR))?;
    source.read_exact(&mut data)?;
    Ok(data)
}

fn collect_ncas<IO: fatfs::ReadWriteSeek>(
    dir: fatfs::Dir<'_, IO>,
    out: &mut Vec<String>,
    prefix: &str,
) -> Result<()> {
    for entry in dir.iter() {
        let entry = entry.map_err(|e| anyhow!("FAT read error: {e:?}"))?;
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let path = format!("{prefix}/{name}");
        let is_nca_name = name.to_ascii_lowercase().ends_with(".nca");
        if entry.is_dir() && is_nca_name {
            // Horizon stores many contents as a folder `<id>.nca/` holding numbered parts;
            // the header (and every small archive) lives in the first part.
            out.push(format!("{path}/00"));
        } else if entry.is_dir() {
            collect_ncas(entry.to_dir(), out, &path)?;
        } else if is_nca_name {
            out.push(path);
        }
        if out.len() > MAX_NCA_FILES {
            bail!("Too many NCA files; refusing to scan further");
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareReport {
    pub source: String,
    pub partitions: Vec<String>,
    pub nca_files_scanned: usize,
    /// How many of them decrypted to a valid NCA3 header (tells whether header_key is right).
    pub nca_headers_decrypted: usize,
    /// Title ids of the Data archives that were seen (a diagnostic when no version is found).
    pub data_titles_seen: Vec<String>,
    /// Why individual archives could not be read (key names only, never key values).
    pub archive_errors: Vec<String>,
    pub version: Option<SystemVersion>,
    pub note: String,
}

/// The firmware version the console's own content database names: the newest SystemUpdate meta (title `0100000000000816`, meta type 0x03) in
/// the SYSTEM save `8000000000000120`. Unlike the SystemVersion archive, this needs only the BIS keys, so it works when the key file is older than the
/// firmware. `None` when the database lists no system update. Read-only.
pub fn read_system_update_version<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
) -> Result<Option<SystemVersion>> {
    const SYSTEM_UPDATE: u64 = 0x0100_0000_0000_0816;
    let files = extract_system_files(source, base, keys, &["/save/8000000000000120".to_string()])?;
    let save = super::savefs::SaveContainer::parse(
        files
            .into_iter()
            .next()
            .map(|(_, bytes)| bytes)
            .ok_or_else(|| anyhow!("the content database save was not found"))?,
    )?;
    let db = save.read_file("/meta/imkvdb.arc")?;
    let newest = super::ncmdb::parse_imkv(&db)?
        .into_iter()
        .filter(|(key, _)| key.len() >= 13 && key[12] == 0x03)
        .filter(|(key, _)| {
            u64::from_le_bytes(key[0..8].try_into().unwrap_or_default()) == SYSTEM_UPDATE
        })
        .map(|(key, _)| u32::from_le_bytes(key[8..12].try_into().unwrap_or_default()))
        .max();
    Ok(newest.map(system_version_of_meta))
}

/// The firmware version a SystemUpdate meta's version number says (`major << 26 | minor << 20 | micro << 16 | revision`).
fn system_version_of_meta(version: u32) -> SystemVersion {
    let (major, minor, micro) = (
        (version >> 26) as u8,
        ((version >> 20) & 0x3f) as u8,
        ((version >> 16) & 0xf) as u8,
    );
    SystemVersion {
        major,
        minor,
        micro,
        display_version: format!("{major}.{minor}.{micro}"),
        display_title: format!(
            "Firmware {major}.{minor}.{micro} (from the console's content list)"
        ),
    }
}

/// Reads the installed firmware from a GPP image. `base` is the byte offset of the GPP
/// image inside `source` (0 for a Hekate rawnand dump, emuMMC sector * 512 + 0x4000 * 512
/// for a partition-based emuMMC read from the whole card device).
pub fn read_firmware<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    label: &str,
) -> Result<FirmwareReport> {
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let names: Vec<String> = partitions.iter().map(|p| p.name.clone()).collect();
    let system = partitions
        .iter()
        .find(|p| p.name == "SYSTEM")
        .ok_or_else(|| {
            anyhow!(
                "SYSTEM partition not found; partitions: {}",
                names.join(", ")
            )
        })?;
    let (scanned, mut best, decrypted, data_titles, errors) = {
        let len = (system.last_lba + 1 - system.first_lba) * SECTOR;
        let window = Window::new(&mut source, base + system.first_lba * SECTOR, len);
        let xts = keys.xts("bis_key_02").or_else(|_| keys.xts("bis_key_03"))?;
        let bis = BisXts::new(window, xts, len);
        let fs = fatfs::FileSystem::new(bis, crate::core::clock::fat_options()).map_err(|e| {
            anyhow!("SYSTEM is not a readable FAT volume (wrong keys or offset?): {e:?}")
        })?;

        let mut paths = Vec::new();
        let root = fs.root_dir();
        let registered = root
            .open_dir("Contents/registered")
            .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;
        collect_ncas(registered, &mut paths, "Contents/registered")?;
        let scanned = paths.len();

        let mut best: Option<SystemVersion> = None;
        let mut decrypted = 0usize;
        let mut data_titles: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        for path in &paths {
            let mut file = match root.open_file(path) {
                Ok(file) => file,
                Err(_) => continue,
            };
            let probe = match probe_nca(&mut file, keys) {
                Ok(Some(probe)) => probe,
                Ok(None) => continue,
                Err(error) => {
                    if errors.len() < 5 {
                        errors.push(format!("{path}: {error}"));
                    }
                    continue;
                }
            };
            decrypted += 1;
            if probe.content_type == 4 && data_titles.len() < 40 {
                data_titles.push(format!("{:016x}", probe.program_id));
            }
            if let Some(version) = probe.version {
                let newer = best
                    .as_ref()
                    .is_none_or(|current| version.as_triplet() > current.as_triplet());
                if newer {
                    best = Some(version);
                }
            }
        }
        (scanned, best, decrypted, data_titles, errors)
    };
    // Keys older than the firmware cannot open its SystemVersion archive, but the console's own content database (not encrypted with a firmware
    // key) names the system update that is installed: the version comes from there, said as such.
    let mut from_list = false;
    if best.is_none()
        && let Ok(Some(version)) = read_system_update_version(&mut source, base, keys)
    {
        best = Some(version);
        from_list = true;
    }
    let note = if from_list {
        "Version read from the console's own content list: the keys are older than this firmware, so its SystemVersion archive could not be opened.".to_string()
    } else if best.is_some() {
        "Version read from the SystemVersion archive in the SYSTEM partition.".to_string()
    } else {
        "No SystemVersion archive was found; the keys may not match this NAND.".to_string()
    };
    Ok(FirmwareReport {
        source: label.to_string(),
        partitions: names,
        nca_files_scanned: scanned,
        nca_headers_decrypted: decrypted,
        data_titles_seen: data_titles,
        archive_errors: errors,
        version: best,
        note,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct PartitionDiff {
    pub name: String,
    pub blocks: u64,
    pub blocks_changed: u64,
    /// Offset in bytes, inside the partition, of the first differing block.
    pub first_changed_offset: Option<u64>,
}

/// Compares two GPP images partition by partition in 16 KiB blocks, on the raw (still
/// encrypted) bytes. XTS maps equal plaintext to equal ciphertext at the same position, so
/// unchanged areas stay identical and the count shows where an update wrote.
pub fn diff_partitions<A: Read + Seek, B: Read + Seek>(
    before: &mut A,
    before_base: u64,
    after: &mut B,
    after_base: u64,
) -> Result<Vec<PartitionDiff>> {
    let partitions = read_partitions(after, after_base)?;
    let mut result = Vec::new();
    let mut left = vec![0u8; BIS_BLOCK as usize];
    let mut right = vec![0u8; BIS_BLOCK as usize];
    for partition in partitions {
        let bytes = (partition.last_lba + 1 - partition.first_lba) * SECTOR;
        let blocks = bytes.div_ceil(BIS_BLOCK);
        let mut changed = 0u64;
        let mut first = None;
        for index in 0..blocks {
            let offset = partition.first_lba * SECTOR + index * BIS_BLOCK;
            let take = (bytes - index * BIS_BLOCK).min(BIS_BLOCK) as usize;
            before.seek(SeekFrom::Start(before_base + offset))?;
            after.seek(SeekFrom::Start(after_base + offset))?;
            left[..take].fill(0);
            right[..take].fill(0);
            before.read_exact(&mut left[..take])?;
            after.read_exact(&mut right[..take])?;
            if left[..take] != right[..take] {
                changed += 1;
                first.get_or_insert(index * BIS_BLOCK);
            }
        }
        result.push(PartitionDiff {
            name: partition.name,
            blocks,
            blocks_changed: changed,
            first_changed_offset: first,
        });
    }
    Ok(result)
}

/// Path -> (size, SHA-256) for every file in the decrypted SYSTEM partition.
pub fn system_file_map<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
) -> Result<std::collections::BTreeMap<String, (u64, String)>> {
    partition_file_map(source, base, keys, "SYSTEM")
}

/// Like `system_file_map` for any BIS-encrypted FAT partition (`SYSTEM`, `USER`).
pub fn partition_file_map<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    partition: &str,
) -> Result<std::collections::BTreeMap<String, (u64, String)>> {
    use sha2::{Digest, Sha256};
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let system = partitions
        .iter()
        .find(|p| p.name == partition)
        .ok_or_else(|| anyhow!("{partition} partition not found"))?;
    let len = (system.last_lba + 1 - system.first_lba) * SECTOR;
    let window = Window::new(source, base + system.first_lba * SECTOR, len);
    let xts = keys.xts("bis_key_02").or_else(|_| keys.xts("bis_key_03"))?;
    let fs = fatfs::FileSystem::new(
        BisXts::new(window, xts, len),
        crate::core::clock::fat_options(),
    )
    .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;

    fn walk<IO: fatfs::ReadWriteSeek>(
        dir: fatfs::Dir<'_, IO>,
        prefix: &str,
        out: &mut std::collections::BTreeMap<String, (u64, String)>,
    ) -> Result<()> {
        for entry in dir.iter() {
            let entry = entry.map_err(|e| anyhow!("FAT read error: {e:?}"))?;
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let path = format!("{prefix}/{name}");
            if entry.is_dir() {
                walk(entry.to_dir(), &path, out)?;
            } else {
                let mut file = entry.to_file();
                let mut hasher = Sha256::new();
                let mut buffer = vec![0u8; 64 * 1024];
                let mut size = 0u64;
                loop {
                    let read = file.read(&mut buffer)?;
                    if read == 0 {
                        break;
                    }
                    size += read as u64;
                    hasher.update(&buffer[..read]);
                }
                out.insert(path, (size, hex::encode(hasher.finalize())));
            }
        }
        Ok(())
    }
    let mut map = std::collections::BTreeMap::new();
    walk(fs.root_dir(), "", &mut map)?;
    Ok(map)
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct FileDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

pub fn diff_file_maps(
    before: &std::collections::BTreeMap<String, (u64, String)>,
    after: &std::collections::BTreeMap<String, (u64, String)>,
) -> FileDiff {
    let mut diff = FileDiff::default();
    for (path, entry) in after {
        match before.get(path) {
            None => diff.added.push(path.clone()),
            Some(old) if old != entry => diff.changed.push(path.clone()),
            Some(_) => {}
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            diff.removed.push(path.clone());
        }
    }
    diff
}

/// Partitions that a snapshot records, in this order.
pub const SNAPSHOT_PARTITIONS: [&str; 2] = ["SYSTEM", "USER"];

pub type FileMap = std::collections::BTreeMap<String, (u64, String)>;

/// Writes `<dir>/SYSTEM.json` and `<dir>/USER.json`: a path, size and hash for every file in each
/// decrypted partition. `dir` must not exist yet and is created owner-only. Returns the file counts.
pub fn write_snapshot<R: Read + Seek>(
    mut source: R,
    base: u64,
    keys: &Keys,
    dir: &std::path::Path,
) -> Result<Vec<(String, usize)>> {
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    let mut counts = Vec::new();
    for name in SNAPSHOT_PARTITIONS {
        source.seek(SeekFrom::Start(0))?;
        let map = partition_file_map(&mut source, base, keys, name)?;
        std::fs::write(dir.join(format!("{name}.json")), serde_json::to_vec(&map)?)?;
        counts.push((name.to_string(), map.len()));
    }
    Ok(counts)
}

/// Compares two snapshot folders partition by partition.
pub fn diff_snapshots(
    before: &std::path::Path,
    after: &std::path::Path,
) -> Result<Vec<(String, FileDiff)>> {
    let load = |dir: &std::path::Path, name: &str| -> Result<FileMap> {
        let path = dir.join(format!("{name}.json"));
        serde_json::from_slice(
            &std::fs::read(&path).with_context(|| format!("Unable to read {}", path.display()))?,
        )
        .with_context(|| format!("{} is not a file map", path.display()))
    };
    SNAPSHOT_PARTITIONS
        .iter()
        .map(|name| {
            Ok((
                name.to_string(),
                diff_file_maps(&load(before, name)?, &load(after, name)?),
            ))
        })
        .collect()
}

/// Copies the given files (paths like `/save/8000000000000120`) out of the decrypted SYSTEM
/// partition. Read-only; used to study how a firmware install changes system databases.
pub fn extract_system_files<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    wanted: &[String],
) -> Result<Vec<(String, Vec<u8>)>> {
    extract_partition_files(source, base, keys, "SYSTEM", wanted)
}

/// Like `extract_system_files` for any BIS-encrypted FAT partition (`SYSTEM`, `USER`).
pub fn extract_partition_files<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    partition: &str,
    wanted: &[String],
) -> Result<Vec<(String, Vec<u8>)>> {
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let system = partitions
        .iter()
        .find(|p| p.name == partition)
        .ok_or_else(|| anyhow!("{partition} partition not found"))?;
    let len = (system.last_lba + 1 - system.first_lba) * SECTOR;
    let window = Window::new(source, base + system.first_lba * SECTOR, len);
    let xts = keys.xts("bis_key_02").or_else(|_| keys.xts("bis_key_03"))?;
    let fs = fatfs::FileSystem::new(
        BisXts::new(window, xts, len),
        crate::core::clock::fat_options(),
    )
    .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;
    let mut found = Vec::new();
    for path in wanted {
        let mut file = fs
            .root_dir()
            .open_file(path.trim_start_matches('/'))
            .map_err(|e| anyhow!("{path} not found in SYSTEM: {e:?}"))?;
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        found.push((path.clone(), data));
    }
    Ok(found)
}

/// Streaming read access to the files of a BIS-encrypted FAT partition (`SYSTEM`, `USER`), for
/// callers that must not hold whole files in memory (an NCA can be gigabytes).
pub trait PartitionFiles {
    /// Length of a file, or an error when it does not exist.
    fn file_len(&self, path: &str) -> Result<u64>;
    /// Streams a file to `sink` in chunks; returns the number of bytes read.
    fn read_file(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64>;
}

struct FatFiles<'a, T: Read + Write + Seek> {
    fs: &'a fatfs::FileSystem<T>,
}

impl<T: Read + Write + Seek> PartitionFiles for FatFiles<'_, T> {
    fn file_len(&self, path: &str) -> Result<u64> {
        let mut file = self
            .fs
            .root_dir()
            .open_file(path.trim_start_matches('/'))
            .map_err(|e| anyhow!("{path} not found: {e:?}"))?;
        Ok(file.seek(SeekFrom::End(0))?)
    }

    fn read_file(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64> {
        let mut file = self
            .fs
            .root_dir()
            .open_file(path.trim_start_matches('/'))
            .map_err(|e| anyhow!("{path} not found: {e:?}"))?;
        let mut buffer = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                return Ok(total);
            }
            sink(&buffer[..read])?;
            total += read as u64;
        }
    }
}

/// Opens a BIS-encrypted FAT partition read-only and hands `f` a streaming file reader.
pub fn with_partition_files<R: Read + Seek, T>(
    source: R,
    base: u64,
    keys: &Keys,
    partition: &str,
    f: impl FnOnce(&dyn PartitionFiles) -> Result<T>,
) -> Result<T> {
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let part = partitions
        .iter()
        .find(|p| p.name == partition)
        .ok_or_else(|| anyhow!("{partition} partition not found"))?;
    let len = (part.last_lba + 1 - part.first_lba) * SECTOR;
    let window = Window::new(source, base + part.first_lba * SECTOR, len);
    let xts = keys.xts("bis_key_02").or_else(|_| keys.xts("bis_key_03"))?;
    let fs = fatfs::FileSystem::new(
        BisXts::new(window, xts, len),
        crate::core::clock::fat_options(),
    )
    .map_err(|e| anyhow!("{partition} is not a readable FAT volume: {e:?}"))?;
    f(&FatFiles { fs: &fs })
}

/// Lists one folder of a BIS-encrypted FAT partition (`USER`, `SYSTEM`) with the size of each entry,
/// without reading any file: `(name, is_dir, size)`. Read-only; used to size the console's save files.
pub fn partition_folder_sizes<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    partition: &str,
    folder: &str,
) -> Result<Vec<(String, bool, u64)>> {
    let mut source = source;
    let partitions = read_partitions(&mut source, base)?;
    let part = partitions
        .iter()
        .find(|p| p.name == partition)
        .ok_or_else(|| anyhow!("{partition} partition not found"))?;
    let len = (part.last_lba + 1 - part.first_lba) * SECTOR;
    let window = Window::new(source, base + part.first_lba * SECTOR, len);
    let xts = keys.xts("bis_key_02").or_else(|_| keys.xts("bis_key_03"))?;
    let fs = fatfs::FileSystem::new(
        BisXts::new(window, xts, len),
        crate::core::clock::fat_options(),
    )
    .map_err(|e| anyhow!("{partition} is not a readable FAT volume: {e:?}"))?;
    let root = fs.root_dir();
    let dir = if folder.trim_matches('/').is_empty() {
        root
    } else {
        root.open_dir(folder.trim_matches('/'))
            .map_err(|e| anyhow!("{folder} not found in {partition}: {e:?}"))?
    };
    let mut out = Vec::new();
    for entry in dir.iter() {
        let entry = entry.map_err(|e| anyhow!("FAT read error: {e:?}"))?;
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        out.push((name, entry.is_dir(), entry.len()));
    }
    Ok(out)
}

/// Reads the firmware version out of an unpacked firmware folder (the `*.nca` files Daybreak
/// installs from, for example `SD/firmware`). Read-only. When the keys are older than the
/// firmware, the SystemVersion archive cannot be decrypted and `archive_errors` names the key.
pub fn read_firmware_from_folder(dir: &Path, keys: &Keys) -> Result<FirmwareReport> {
    let mut scanned = 0usize;
    let mut decrypted = 0usize;
    let mut best: Option<SystemVersion> = None;
    let mut errors: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.ends_with(".nca") || name.ends_with(".cnmt.nca") {
            continue;
        }
        scanned += 1;
        let mut file = File::open(&path)?;
        match probe_nca(&mut file, keys) {
            Ok(Some(probe)) => {
                decrypted += 1;
                if let Some(version) = probe.version {
                    best = Some(version);
                }
            }
            Ok(None) => {}
            Err(error) if errors.len() < 5 => errors.push(format!("{name}: {error}")),
            Err(_) => {}
        }
    }
    let note = if best.is_some() {
        "Version read from the SystemVersion archive in the firmware folder.".to_string()
    } else {
        "No SystemVersion archive could be read; the keys may predate this firmware.".to_string()
    };
    Ok(FirmwareReport {
        source: format!("firmware folder {}", dir.display()),
        partitions: Vec::new(),
        nca_files_scanned: scanned,
        nca_headers_decrypted: decrypted,
        data_titles_seen: Vec::new(),
        archive_errors: errors,
        version: best,
        note,
    })
}

/// Byte offset of the GPP image of a partition-based emuMMC on the whole card device:
/// `emummc.ini` stores the start sector of the emuMMC; BOOT0 and BOOT1 take 0x4000 sectors.
pub fn emummc_gpp_offset(sector: u64) -> u64 {
    (sector + 0x4000) * SECTOR
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::KeyIvInit;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("switch-sd-mgr-nand-{}-{name}", std::process::id()))
    }

    #[test]
    fn keys_parse_hex_and_ignore_other_lines() {
        let keys = Keys::parse(
            "# comment\nbis_key_02 = 00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff\nbad = zz\n\nheader_key=0011\n",
        );
        assert!(keys.xts("bis_key_02").is_ok());
        assert!(keys.get("bad", 1).is_err());
        assert!(
            keys.xts("header_key").is_err(),
            "wrong length must be rejected"
        );
        assert!(keys.xts("missing").is_err());
    }

    #[test]
    fn system_version_record_is_decoded() {
        let mut record = vec![0u8; 0x100];
        record[..3].copy_from_slice(&[18, 1, 0]);
        record[0x68..0x68 + 6].copy_from_slice(b"18.1.0");
        record[0x80..0x80 + 17].copy_from_slice(b"NintendoSDK Firmw");
        let version = SystemVersion::parse(&record).unwrap();
        assert_eq!(version.as_triplet(), "18.1.0");
        assert_eq!(version.display_version, "18.1.0");
        assert!(SystemVersion::parse(&record[..10]).is_err());
    }

    #[test]
    fn split_images_read_across_part_boundaries() {
        let a = temp("img.00");
        let b = temp("img.01");
        std::fs::write(&a, b"abcdef").unwrap();
        std::fs::write(&b, b"ghij").unwrap();
        let mut image = SplitImage::open(&a).unwrap();
        assert_eq!(image.len(), 10);
        image.seek(SeekFrom::Start(4)).unwrap();
        let mut out = [0u8; 4];
        image.read_exact(&mut out).unwrap();
        let _ = std::fs::remove_file(&a);
        let _ = std::fs::remove_file(&b);
        assert_eq!(&out, b"efgh");
    }

    #[test]
    fn bis_view_decrypts_big_endian_xts_blocks() {
        let key = [7u8; 32];
        let make = || {
            Xts128::new(
                crate::core::utils::aes128(&key[..16]),
                crate::core::utils::aes128(&key[16..]),
            )
        };
        let plain: Vec<u8> = (0..(BIS_BLOCK * 2) as usize)
            .map(|i| (i % 251) as u8)
            .collect();
        let mut encrypted = plain.clone();
        make().encrypt_area(&mut encrypted, BIS_BLOCK as usize, 0, big_endian_tweak);
        assert_ne!(encrypted, plain);
        let mut view = BisXts::new(
            Window::new(std::io::Cursor::new(encrypted), 0, BIS_BLOCK * 2),
            make(),
            BIS_BLOCK * 2,
        );
        view.seek(SeekFrom::Start(BIS_BLOCK - 8)).unwrap();
        let mut out = [0u8; 16];
        view.read_exact(&mut out).unwrap();
        assert_eq!(
            out.as_slice(),
            &plain[(BIS_BLOCK - 8) as usize..(BIS_BLOCK + 8) as usize]
        );
    }

    #[test]
    fn gpt_names_and_ranges_are_parsed() {
        let mut image = vec![0u8; 512 * 40];
        image[512..520].copy_from_slice(b"EFI PART");
        image[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes());
        image[512 + 80..512 + 84].copy_from_slice(&1u32.to_le_bytes());
        image[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes());
        let entry = 1024;
        image[entry..entry + 16].copy_from_slice(&[1u8; 16]);
        image[entry + 32..entry + 40].copy_from_slice(&0x400u64.to_le_bytes());
        image[entry + 40..entry + 48].copy_from_slice(&0x7ffu64.to_le_bytes());
        for (i, unit) in "SYSTEM".encode_utf16().enumerate() {
            image[entry + 56 + i * 2..entry + 58 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        let partitions = read_partitions(&mut std::io::Cursor::new(image), 0).unwrap();
        assert_eq!(partitions.len(), 1);
        assert_eq!(partitions[0].name, "SYSTEM");
        assert_eq!(
            (partitions[0].first_lba, partitions[0].last_lba),
            (0x400, 0x7ff)
        );
        assert!(read_partitions(&mut std::io::Cursor::new(vec![0u8; 4096]), 0).is_err());
    }

    #[test]
    fn nca_ctr_counter_uses_the_absolute_offset_in_sixteen_byte_units() {
        let key = [3u8; 16];
        let counter = [0, 0, 0, 0, 0, 0, 0, 5];
        let plain = *b"0123456789abcdef0123456789abcdef";
        let mut data = plain;
        ctr_decrypt(&key, &counter, 0x1000, &mut data);
        // The first block must equal AES-CTR with iv = counter || 0x100 (big endian).
        let mut expected = plain;
        let mut iv = [0u8; 16];
        iv[..8].copy_from_slice(&counter);
        iv[8..].copy_from_slice(&0x100u64.to_be_bytes());
        Ctr128BE::<Aes128>::new_from_slices(&key, &iv)
            .unwrap()
            .apply_keystream(&mut expected);
        assert_eq!(data, expected);
        ctr_decrypt(&key, &counter, 0x1000, &mut data);
        assert_eq!(data, plain, "CTR decryption is its own inverse");
    }

    #[test]
    fn partition_diff_counts_changed_blocks_per_partition() {
        let mut image = vec![0u8; 512 * 40];
        image[512..520].copy_from_slice(b"EFI PART");
        image[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes());
        image[512 + 80..512 + 84].copy_from_slice(&1u32.to_le_bytes());
        image[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes());
        let entry = 1024;
        image[entry..entry + 16].copy_from_slice(&[1u8; 16]);
        image[entry + 32..entry + 40].copy_from_slice(&0u64.to_le_bytes());
        image[entry + 40..entry + 48]
            .copy_from_slice(&((BIS_BLOCK * 4 / SECTOR) - 1).to_le_bytes());
        for (i, unit) in "SYSTEM".encode_utf16().enumerate() {
            image[entry + 56 + i * 2..entry + 58 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        image.resize((BIS_BLOCK * 4) as usize, 0);
        let mut changed = image.clone();
        changed[(BIS_BLOCK * 2 + 5) as usize] = 9;
        let diff = diff_partitions(
            &mut std::io::Cursor::new(image),
            0,
            &mut std::io::Cursor::new(changed),
            0,
        )
        .unwrap();
        assert_eq!(diff.len(), 1);
        assert_eq!((diff[0].blocks, diff[0].blocks_changed), (4, 1));
        assert_eq!(diff[0].first_changed_offset, Some(BIS_BLOCK * 2));
    }

    #[test]
    fn file_map_diff_reports_added_removed_and_changed_paths() {
        let map = |items: &[(&str, u64, &str)]| {
            items
                .iter()
                .map(|(p, s, h)| ((*p).to_string(), (*s, (*h).to_string())))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let before = map(&[("/a", 1, "x"), ("/b", 2, "y"), ("/c", 3, "z")]);
        let after = map(&[("/a", 1, "x"), ("/b", 2, "CHANGED"), ("/d", 4, "w")]);
        let diff = diff_file_maps(&before, &after);
        assert_eq!(diff.added, vec!["/d"]);
        assert_eq!(diff.removed, vec!["/c"]);
        assert_eq!(diff.changed, vec!["/b"]);
    }

    #[test]
    fn emummc_offset_skips_boot0_and_boot1() {
        assert_eq!(emummc_gpp_offset(0x380b8000), (0x380b8000 + 0x4000) * 512);
    }

    #[test]
    fn snapshot_folders_are_diffed_per_partition() {
        let root = std::env::temp_dir().join(format!("switch-sd-mgr-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |name: &str, partition: &str, files: &[(&str, u64, &str)]| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let map: FileMap = files
                .iter()
                .map(|(p, n, h)| (p.to_string(), (*n, h.to_string())))
                .collect();
            std::fs::write(
                dir.join(format!("{partition}.json")),
                serde_json::to_vec(&map).unwrap(),
            )
            .unwrap();
        };
        write("a", "SYSTEM", &[("/save/1", 1, "x"), ("/save/2", 2, "y")]);
        write("a", "USER", &[("/Contents/a.nca", 5, "h")]);
        write("b", "SYSTEM", &[("/save/1", 1, "x2"), ("/save/3", 3, "z")]);
        write("b", "USER", &[("/Contents/a.nca", 5, "h")]);
        let diff = diff_snapshots(&root.join("a"), &root.join("b")).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(diff[0].0, "SYSTEM");
        assert_eq!(diff[0].1.changed, vec!["/save/1"]);
        assert_eq!(diff[0].1.added, vec!["/save/3"]);
        assert_eq!(diff[0].1.removed, vec!["/save/2"]);
        assert!(diff[1].1.changed.is_empty() && diff[1].1.added.is_empty());
        assert!(diff_snapshots(&root.join("none"), &root.join("b")).is_err());
    }

    #[test]
    fn a_system_update_meta_version_is_read_as_the_firmware_version() {
        // The owner's SWITCH2 emuMMC: the SystemUpdate meta says 1347420260, which is 20.5.0.
        let v = system_version_of_meta(1_347_420_260);
        assert_eq!((v.major, v.minor, v.micro), (20, 5, 0));
        assert_eq!(v.display_version, "20.5.0");
        let older = system_version_of_meta((9 << 26) | (1 << 20) | (1 << 16));
        assert_eq!(older.display_version, "9.1.1");
    }
}
