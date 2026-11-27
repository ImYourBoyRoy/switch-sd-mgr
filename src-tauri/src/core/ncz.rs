// ./src-tauri/src/core/ncz.rs
//! Streaming reader for NCZ files (the compressed NCAs inside NSZ and XCZ packages) and content-id
//! verification of any package entry.
//! Operational Notes: an NCZ is an NCA whose body is stored decrypted and zstd-compressed. It keeps
//! the first 0x4000 bytes (the encrypted NCA header) untouched, then a `NCZSECTN` table (offset,
//! size, crypto type, key and counter of every section) and the compressed body, either as one zstd
//! stream (solid) or as independent blocks behind an `NCZBLOCK` header (random access). Re-encrypting
//! sections of crypto type 3 and 4 with AES-128-CTR gives back the original NCA bit for bit, which
//! proves itself: the first 16 bytes of the SHA-256 of an NCA are its content id (its file name).
//! Nothing here writes; the reader yields bytes and the caller decides where they go.
//! Format reference: the open source `nsz` project (nicoboss/nsz, `Decompressor.py`,
//! `BlockDecompressorReader.py`, `Header.py`); this is an independent implementation.
use super::nspfile::{self, EntryKind, Window};
use aes::Aes128;
use aes::cipher::{KeyIvInit, StreamCipher};
use anyhow::{Context, Result, anyhow, bail};
use ctr::Ctr128BE;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Instant;

type Aes128Ctr = Ctr128BE<Aes128>;

/// Size of the NCA header that every NCZ stores unchanged.
pub const NCA_HEADER_SIZE: u64 = 0x4000;
const SECTION_MAGIC: &[u8; 8] = b"NCZSECTN";
const BLOCK_MAGIC: &[u8; 8] = b"NCZBLOCK";
/// A real NCA has at most four sections; NCZ tables list the crypto regions, so allow some slack.
const MAX_SECTIONS: u64 = 4096;
const MAX_BLOCKS: u32 = 1 << 24;
const READ_BUFFER: usize = 1 << 20;

/// How a section of the original NCA is encrypted. Only 3 (AES-CTR) and 4 (AES-CTR-EX) are
/// re-encrypted; every other type is stored as it was.
fn is_ctr(crypto_type: u64) -> bool {
    matches!(crypto_type, 3 | 4)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NczSection {
    /// Absolute offset in the NCA.
    pub offset: u64,
    pub size: u64,
    pub crypto_type: u64,
    pub crypto_key: [u8; 16],
    pub crypto_counter: [u8; 16],
}

/// How the body is compressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NczBody {
    /// One zstd stream.
    Solid,
    /// Independent zstd blocks of `1 << block_size_exponent` decoded bytes each.
    Blocks {
        block_size_exponent: u8,
        decompressed_size: u64,
        compressed_sizes: Vec<u32>,
    },
}

#[derive(Debug, Clone)]
pub struct NczInfo {
    /// Sections covering the NCA from byte 0x4000 on, without gaps (a gap before the first
    /// listed section is filled with an unencrypted section).
    pub sections: Vec<NczSection>,
    pub body: NczBody,
    /// Size of the original NCA.
    pub nca_size: u64,
}

fn read_u64(source: &mut impl Read) -> Result<u64> {
    let mut bytes = [0u8; 8];
    source.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// Reads the NCZ header from the start of `source` and leaves `source` at the first byte of the
/// compressed body. Returns the stored NCA header and the parsed table.
pub fn parse_header<R: Read + Seek>(source: &mut R) -> Result<(Vec<u8>, NczInfo)> {
    source.seek(SeekFrom::Start(0))?;
    let mut header = vec![0u8; NCA_HEADER_SIZE as usize];
    source
        .read_exact(&mut header)
        .context("The file is too short to hold an NCA header")?;
    let mut magic = [0u8; 8];
    source
        .read_exact(&mut magic)
        .context("The file ends after the NCA header")?;
    if &magic != SECTION_MAGIC {
        bail!("No NCZSECTN table after the NCA header: not an NCZ file");
    }
    let count = read_u64(source)?;
    if count == 0 || count > MAX_SECTIONS {
        bail!("Implausible NCZ section count {count}");
    }
    let mut listed = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let offset = read_u64(source)?;
        let size = read_u64(source)?;
        let crypto_type = read_u64(source)?;
        let _padding = read_u64(source)?;
        let mut crypto_key = [0u8; 16];
        let mut crypto_counter = [0u8; 16];
        source.read_exact(&mut crypto_key)?;
        source.read_exact(&mut crypto_counter)?;
        listed.push(NczSection {
            offset,
            size,
            crypto_type,
            crypto_key,
            crypto_counter,
        });
    }
    // Everything between the header and the first listed section is stored unencrypted.
    let first = listed[0].offset;
    if first < NCA_HEADER_SIZE {
        bail!("First NCZ section starts at {first:#x}, inside the NCA header");
    }
    let mut sections = Vec::with_capacity(listed.len() + 1);
    if first > NCA_HEADER_SIZE {
        sections.push(NczSection {
            offset: NCA_HEADER_SIZE,
            size: first - NCA_HEADER_SIZE,
            crypto_type: 0,
            crypto_key: [0; 16],
            crypto_counter: [0; 16],
        });
    }
    sections.extend(listed);
    let mut end = NCA_HEADER_SIZE;
    for section in &sections {
        if section.offset != end {
            bail!(
                "NCZ sections are not contiguous: one starts at {:#x}, expected {end:#x}",
                section.offset
            );
        }
        end = end
            .checked_add(section.size)
            .filter(|e| *e < 1 << 48)
            .ok_or_else(|| anyhow!("Implausible NCZ section size"))?;
    }
    let nca_size = end;
    let mut probe = [0u8; 8];
    source
        .read_exact(&mut probe)
        .context("The file ends after the NCZ section table")?;
    let body = if &probe == BLOCK_MAGIC {
        let mut fields = [0u8; 16];
        source
            .read_exact(&mut fields)
            .context("The NCZBLOCK header is truncated")?;
        let (version, kind, exponent) = (fields[0], fields[1], fields[3]);
        let blocks = u32::from_le_bytes(fields[4..8].try_into()?);
        let decompressed_size = u64::from_le_bytes(fields[8..16].try_into()?);
        if version != 2 || kind != 1 {
            bail!("Unsupported NCZBLOCK version {version} / type {kind} (only version 2, zstd)");
        }
        if !(14..=32).contains(&exponent) {
            bail!("Corrupted NCZBLOCK header: block size exponent {exponent} is not in 14..=32");
        }
        if blocks > MAX_BLOCKS {
            bail!("Implausible NCZBLOCK block count {blocks}");
        }
        if decompressed_size != nca_size - NCA_HEADER_SIZE {
            bail!(
                "NCZBLOCK says {decompressed_size} decoded bytes but the sections cover {}",
                nca_size - NCA_HEADER_SIZE
            );
        }
        let block_size = 1u64 << exponent;
        if u64::from(blocks) != decompressed_size.div_ceil(block_size) {
            bail!("NCZBLOCK block count does not match the decoded size");
        }
        let mut sizes = vec![0u8; blocks as usize * 4];
        source
            .read_exact(&mut sizes)
            .context("The NCZBLOCK size table is truncated")?;
        NczBody::Blocks {
            block_size_exponent: exponent,
            decompressed_size,
            compressed_sizes: sizes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect(),
        }
    } else {
        // Not a block header: the 8 bytes already read belong to the zstd stream.
        source.seek(SeekFrom::Current(-8))?;
        NczBody::Solid
    };
    Ok((
        header,
        NczInfo {
            sections,
            body,
            nca_size,
        },
    ))
}

/// Decodes the (single) zstd frame of a block into exactly `expected` bytes.
fn decode_block(compressed: &[u8], expected: usize) -> io::Result<Vec<u8>> {
    let out = zstd::bulk::decompress(compressed, expected)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("zstd: {e}")))?;
    if out.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block decoded to {} bytes, expected {expected}", out.len()),
        ));
    }
    Ok(out)
}

enum Body<R: Read> {
    /// One zstd stream; libzstd's reader continues across concatenated frames.
    Solid(zstd::stream::read::Decoder<'static, BufReader<R>>),
    Blocks {
        source: BufReader<R>,
        next: usize,
        current: Vec<u8>,
        used: usize,
    },
}

/// Yields the original NCA: the stored header, then every body byte re-encrypted as the NCA had it.
pub struct NczReader<R: Read> {
    header: Vec<u8>,
    header_pos: usize,
    info: NczInfo,
    body: Body<R>,
    /// Offset of the next body byte in the NCA.
    pos: u64,
    section: usize,
    cipher: Option<Aes128Ctr>,
}

impl<R: Read + Seek> NczReader<R> {
    /// Parses the header of the NCZ in `source` (which must start at the NCZ's first byte).
    pub fn open(mut source: R) -> Result<Self> {
        let (header, info) = parse_header(&mut source)?;
        let source = BufReader::with_capacity(READ_BUFFER, source);
        let body = match &info.body {
            NczBody::Solid => Body::Solid(
                zstd::stream::read::Decoder::with_buffer(source)
                    .context("The zstd stream could not be started")?,
            ),
            NczBody::Blocks { .. } => Body::Blocks {
                source,
                next: 0,
                current: Vec::new(),
                used: 0,
            },
        };
        Ok(Self {
            header,
            header_pos: 0,
            pos: NCA_HEADER_SIZE,
            section: 0,
            cipher: None,
            info,
            body,
        })
    }
}

impl<R: Read> NczReader<R> {
    /// Size of the NCA this reader produces.
    pub fn nca_size(&self) -> u64 {
        self.info.nca_size
    }

    pub fn info(&self) -> &NczInfo {
        &self.info
    }

    fn read_body(&mut self, out: &mut [u8]) -> io::Result<usize> {
        match &mut self.body {
            Body::Solid(decoder) => decoder.read(out),
            Body::Blocks {
                source,
                next,
                current,
                used,
            } => {
                if *used >= current.len() {
                    let NczBody::Blocks {
                        block_size_exponent,
                        decompressed_size,
                        compressed_sizes,
                    } = &self.info.body
                    else {
                        return Ok(0);
                    };
                    if *next >= compressed_sizes.len() {
                        return Ok(0);
                    }
                    let block_size = 1u64 << block_size_exponent;
                    let start = *next as u64 * block_size;
                    let expected = block_size.min(decompressed_size - start) as usize;
                    let stored = compressed_sizes[*next] as usize;
                    if stored > expected + 64 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("block {next} claims {stored} stored bytes for {expected}"),
                        ));
                    }
                    let mut raw = vec![0u8; stored];
                    source.read_exact(&mut raw)?;
                    // A block that did not shrink is stored as it was.
                    *current = if stored < expected {
                        decode_block(&raw, expected)?
                    } else if stored == expected {
                        raw
                    } else {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "stored block is longer than its decoded size",
                        ));
                    };
                    *used = 0;
                    *next += 1;
                }
                let take = out.len().min(current.len() - *used);
                out[..take].copy_from_slice(&current[*used..*used + take]);
                *used += take;
                Ok(take)
            }
        }
    }
}

impl<R: Read> Read for NczReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.header_pos < self.header.len() {
            let take = out.len().min(self.header.len() - self.header_pos);
            out[..take].copy_from_slice(&self.header[self.header_pos..self.header_pos + take]);
            self.header_pos += take;
            return Ok(take);
        }
        // Skip sections that are already used up.
        while let Some(section) = self.info.sections.get(self.section) {
            if self.pos < section.offset + section.size {
                break;
            }
            self.section += 1;
            self.cipher = None;
        }
        let Some(section) = self.info.sections.get(self.section) else {
            return Ok(0);
        };
        let room = (section.offset + section.size - self.pos).min(out.len() as u64) as usize;
        let section = section.clone();
        let got = self.read_body(&mut out[..room])?;
        if got == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!(
                    "NCZ body ended at {:#x}, expected {:#x} bytes of NCA",
                    self.pos, self.info.nca_size
                ),
            ));
        }
        if is_ctr(section.crypto_type) {
            let cipher = self.cipher.get_or_insert_with(|| {
                // Counter block: the section's 8-byte prefix, then the AES block index of the
                // section start as a big-endian u64; it keeps counting from there.
                let mut iv = [0u8; 16];
                iv[..8].copy_from_slice(&section.crypto_counter[..8]);
                iv[8..].copy_from_slice(&(section.offset >> 4).to_be_bytes());
                Aes128Ctr::new(&section.crypto_key.into(), &iv.into())
            });
            cipher.apply_keystream(&mut out[..got]);
        }
        self.pos += got as u64;
        Ok(got)
    }
}

/// The content id an NCA or NCZ file name carries: its first 32 hex digits, lowercase.
pub fn content_id_of(name: &str) -> Option<String> {
    let file = name.rsplit('/').next().unwrap_or(name);
    let stem = file.split('.').next().unwrap_or("");
    (stem.len() == 32 && stem.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| stem.to_ascii_lowercase())
}

/// SHA-256 of a stream: (first 16 bytes as hex, the content id form; bytes read).
pub fn content_id_of_stream(source: &mut impl Read) -> io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; READ_BUFFER];
    let mut total = 0u64;
    loop {
        let got = source.read(&mut buffer)?;
        if got == 0 {
            break;
        }
        hasher.update(&buffer[..got]);
        total += got as u64;
    }
    let digest = hasher.finalize();
    Ok((
        digest[..16].iter().map(|b| format!("{b:02x}")).collect(),
        total,
    ))
}

/// The outcome of hashing one package entry against the content id in its name.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContentCheck {
    pub name: String,
    pub expected: String,
    pub actual: String,
    pub ok: bool,
    /// Bytes of the original NCA that were hashed.
    pub bytes: u64,
    pub compressed: bool,
    /// Set when the entry could not be read at all.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageVerification {
    pub container: nspfile::Container,
    pub checks: Vec<ContentCheck>,
    /// Entries that are not content-addressed (tickets, certificates, XML, images, odd names).
    pub skipped: Vec<String>,
    pub problems: Vec<String>,
    pub verified_bytes: u64,
    pub seconds: f64,
}

impl PackageVerification {
    pub fn all_ok(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.ok)
    }

    /// Decoded megabytes per second over the whole run.
    pub fn megabytes_per_second(&self) -> f64 {
        self.verified_bytes as f64 / 1e6 / self.seconds.max(1e-9)
    }
}

/// Hashes every NCA and NCZ of a package (NSP, NSZ, XCI, XCZ) and compares it with its content id.
/// Streams one entry at a time; never writes. `progress` is called after each entry.
pub fn verify_package(
    path: &Path,
    mut progress: impl FnMut(&ContentCheck),
) -> Result<PackageVerification> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("Unable to open {}", path.display()))?;
    let file_len = file.metadata()?.len();
    let (container, listing, _) = nspfile::list_package(&mut file, file_len)?;
    // XCZ keeps the original partition sizes in its root table, so a partition "extends past the
    // end of the file"; the entries inside are laid out as stored and are what matters here.
    let compressed_container = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("xcz") || e.eq_ignore_ascii_case("nsz"));
    let problems = listing
        .problems
        .iter()
        .filter(|p| !(compressed_container && p.starts_with("entry ") && is_partition_name(p)))
        .cloned()
        .collect();
    let started = Instant::now();
    let mut checks = Vec::new();
    let mut skipped = Vec::new();
    let mut verified_bytes = 0u64;
    for entry in &listing.entries {
        let kind = nspfile::classify(&entry.name);
        let Some(expected) = content_id_of(&entry.name).filter(|_| {
            matches!(
                kind,
                EntryKind::Nca | EntryKind::MetaNca | EntryKind::CompressedNca
            )
        }) else {
            skipped.push(entry.name.clone());
            continue;
        };
        let compressed = kind == EntryKind::CompressedNca;
        let outcome = (|| -> Result<(String, u64)> {
            let mut window = Window::new(&mut file, entry.offset, entry.size);
            if compressed {
                let mut reader = NczReader::open(&mut window)?;
                Ok(content_id_of_stream(&mut reader)?)
            } else {
                Ok(content_id_of_stream(&mut window)?)
            }
        })();
        let check = match outcome {
            Ok((actual, bytes)) => {
                verified_bytes += bytes;
                ContentCheck {
                    ok: actual == expected,
                    name: entry.name.clone(),
                    expected,
                    actual,
                    bytes,
                    compressed,
                    error: None,
                }
            }
            Err(error) => ContentCheck {
                name: entry.name.clone(),
                expected,
                actual: String::new(),
                ok: false,
                bytes: 0,
                compressed,
                error: Some(format!("{error:#}")),
            },
        };
        progress(&check);
        checks.push(check);
    }
    Ok(PackageVerification {
        container,
        checks,
        skipped,
        problems,
        verified_bytes,
        seconds: started.elapsed().as_secs_f64(),
    })
}

/// Compares what the meta NCAs say (content ids and sizes) with what hashing found: a listed content
/// must have been hashed and its decoded size must equal the size the meta records. Returns the
/// disagreements (empty when everything lines up).
pub fn cross_check(
    report: &nspfile::PackageReport,
    verification: &PackageVerification,
) -> Vec<String> {
    let mut out = Vec::new();
    for meta in &report.metas {
        for content in meta.contents.iter().filter(|c| c.present) {
            match verification
                .checks
                .iter()
                .find(|c| c.expected == content.id)
            {
                None => out.push(format!(
                    "{}: content {} is listed as present but was not hashed",
                    meta.title_id, content.id
                )),
                Some(check) if check.error.is_none() && check.bytes != content.size => {
                    out.push(format!(
                        "{}: content {} is {} bytes but the meta records {}",
                        meta.title_id, content.id, check.bytes, content.size
                    ))
                }
                Some(_) => {}
            }
        }
    }
    out
}

/// True for the "entry secure extends beyond the end of the file" kind of message about an XCI
/// root partition (secure, normal, update, logo) rather than about a file inside one.
fn is_partition_name(problem: &str) -> bool {
    ["secure", "normal", "update", "logo"]
        .iter()
        .any(|p| problem.starts_with(&format!("entry {p} ")))
}

/// Wraps an NCA as a valid NCZ whose whole body is ONE plaintext section (crypto type 1): the header
/// is stored as it is, then a one-entry `NCZSECTN` table, then the zstd-compressed body. A real
/// compressor splits the encrypted sections and stores them decrypted (so it compresses far better);
/// this form is for tests and demonstrations: reading it back yields the original NCA exactly, which
/// exercises every compressed-install code path with real data.
pub fn wrap_nca_as_ncz(nca: &[u8], level: i32) -> Result<Vec<u8>> {
    if (nca.len() as u64) <= NCA_HEADER_SIZE {
        bail!("an NCA is larger than its 0x4000-byte header");
    }
    let body = &nca[NCA_HEADER_SIZE as usize..];
    let mut out = nca[..NCA_HEADER_SIZE as usize].to_vec();
    out.extend_from_slice(SECTION_MAGIC);
    out.extend_from_slice(&1u64.to_le_bytes());
    for value in [NCA_HEADER_SIZE, body.len() as u64, 1u64, 0u64] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[0u8; 32]); // key and counter are unused for a plaintext section
    out.extend_from_slice(&zstd::bulk::compress(body, level)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compress_to_vec(data: &[u8]) -> Vec<u8> {
        zstd::bulk::compress(data, 3).unwrap()
    }
    use std::io::Cursor;

    const KEY: [u8; 16] = *b"0123456789abcdef";
    const COUNTER: [u8; 16] = [
        1, 2, 3, 4, 5, 6, 7, 8, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x11, 0x22,
    ];

    /// Deterministic compressible-but-not-trivial bytes.
    fn pattern(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed.wrapping_mul(2654435761).wrapping_add(12345);
        (0..len)
            .map(|i| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                if i % 7 < 4 {
                    (i % 251) as u8
                } else {
                    (state >> 24) as u8
                }
            })
            .collect()
    }

    fn encrypt(plain: &[u8], offset: u64) -> Vec<u8> {
        let mut iv = [0u8; 16];
        iv[..8].copy_from_slice(&COUNTER[..8]);
        iv[8..].copy_from_slice(&(offset >> 4).to_be_bytes());
        let mut data = plain.to_vec();
        Aes128Ctr::new(&KEY.into(), &iv.into()).apply_keystream(&mut data);
        data
    }

    struct Fixture {
        /// The original NCA, as the console stores it.
        nca: Vec<u8>,
        ncz: Vec<u8>,
        content_id: String,
    }

    fn section_bytes(offset: u64, size: u64, crypto_type: u64) -> Vec<u8> {
        let mut out = Vec::new();
        for value in [offset, size, crypto_type, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&KEY);
        out.extend_from_slice(&COUNTER);
        out
    }

    /// Sections: (offset, size, crypto type). They must be contiguous from 0x4000 (or later).
    fn build(sections: &[(u64, u64, u64)], block_exponent: Option<u8>, raw_block: bool) -> Fixture {
        let header = pattern(NCA_HEADER_SIZE as usize, 1);
        let first = sections[0].0;
        let gap_len = (first - NCA_HEADER_SIZE) as usize;
        let mut plain_body = pattern(gap_len, 2); // the gap is stored unencrypted
        let mut nca = header.clone();
        nca.extend_from_slice(&plain_body);
        for (index, (offset, size, crypto)) in sections.iter().enumerate() {
            let plain = pattern(*size as usize, 10 + index as u32);
            plain_body.extend_from_slice(&plain);
            if is_ctr(*crypto) {
                nca.extend_from_slice(&encrypt(&plain, *offset));
            } else {
                nca.extend_from_slice(&plain);
            }
        }
        let mut ncz = header;
        ncz.extend_from_slice(SECTION_MAGIC);
        ncz.extend_from_slice(&(sections.len() as u64).to_le_bytes());
        for (offset, size, crypto) in sections {
            ncz.extend_from_slice(&section_bytes(*offset, *size, *crypto));
        }
        match block_exponent {
            None => ncz.extend_from_slice(&compress_to_vec(plain_body.as_slice())),
            Some(exponent) => {
                let block_size = 1usize << exponent;
                let blocks: Vec<Vec<u8>> = plain_body
                    .chunks(block_size)
                    .enumerate()
                    .map(|(i, chunk)| {
                        let packed = compress_to_vec(chunk);
                        // A block that did not shrink is stored as it was, as real tools do.
                        if (raw_block && i == 0) || packed.len() >= chunk.len() {
                            chunk.to_vec()
                        } else {
                            packed
                        }
                    })
                    .collect();
                ncz.extend_from_slice(BLOCK_MAGIC);
                ncz.extend_from_slice(&[2, 1, 0, exponent]);
                ncz.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
                ncz.extend_from_slice(&(plain_body.len() as u64).to_le_bytes());
                for block in &blocks {
                    ncz.extend_from_slice(&(block.len() as u32).to_le_bytes());
                }
                for block in &blocks {
                    ncz.extend_from_slice(block);
                }
            }
        }
        let content_id = content_id_of_stream(&mut Cursor::new(&nca)).unwrap().0;
        Fixture {
            nca,
            ncz,
            content_id,
        }
    }

    fn roundtrip(fixture: &Fixture) -> Vec<u8> {
        let mut reader = NczReader::open(Cursor::new(&fixture.ncz)).unwrap();
        assert_eq!(reader.nca_size(), fixture.nca.len() as u64);
        let mut out = Vec::new();
        // Odd read sizes exercise the section and block boundaries.
        let mut chunk = vec![0u8; 4093];
        loop {
            let got = reader.read(&mut chunk).unwrap();
            if got == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..got]);
        }
        out
    }

    #[test]
    fn a_solid_ncz_round_trips_to_the_original_nca_and_content_id() {
        let fixture = build(
            &[
                (0x4000, 0x6000, 3),
                (0xa000, 0x3000, 1),
                (0xd000, 0x5010, 4),
            ],
            None,
            false,
        );
        let out = roundtrip(&fixture);
        assert_eq!(out, fixture.nca);
        assert_eq!(
            content_id_of_stream(&mut Cursor::new(&out)).unwrap().0,
            fixture.content_id
        );
    }

    #[test]
    fn a_block_ncz_round_trips_including_a_stored_block_and_a_short_last_block() {
        let fixture = build(&[(0x4000, 0x9000, 3), (0xd000, 0x2345, 3)], Some(14), true);
        assert_eq!(roundtrip(&fixture), fixture.nca);
    }

    #[test]
    fn a_gap_before_the_first_section_is_stored_unencrypted() {
        let fixture = build(&[(0x4200, 0x5000, 3)], Some(14), false);
        assert_eq!(roundtrip(&fixture), fixture.nca);
        let solid = build(&[(0x4200, 0x5000, 3)], None, false);
        assert_eq!(roundtrip(&solid), solid.nca);
    }

    #[test]
    fn concatenated_zstd_frames_in_a_solid_body_are_read_through() {
        let mut fixture = build(&[(0x4000, 0x6000, 1)], None, false);
        // Rebuild the body as two frames.
        let body_start = fixture.ncz.len() - compress_to_vec(pattern(0x6000, 10).as_slice()).len();
        fixture.ncz.truncate(body_start);
        let plain = pattern(0x6000, 10);
        for part in plain.chunks(0x2000) {
            fixture.ncz.extend_from_slice(&compress_to_vec(part));
        }
        assert_eq!(roundtrip(&fixture), fixture.nca);
    }

    #[test]
    fn a_damaged_or_truncated_ncz_is_an_error_not_wrong_data() {
        let fixture = build(&[(0x4000, 0x6000, 3)], Some(14), false);
        let mut cut = fixture.ncz.clone();
        cut.truncate(cut.len() - 10);
        let mut reader = NczReader::open(Cursor::new(&cut)).unwrap();
        let mut sink = Vec::new();
        assert!(reader.read_to_end(&mut sink).is_err());
        // A corrupted byte changes the hash, which is how verification notices.
        let mut bad = fixture.ncz.clone();
        let last = bad.len() - 5;
        bad[last] ^= 0xff;
        if let Ok(mut reader) = NczReader::open(Cursor::new(&bad)) {
            let mut out = Vec::new();
            if reader.read_to_end(&mut out).is_ok() {
                assert_ne!(
                    content_id_of_stream(&mut Cursor::new(&out)).unwrap().0,
                    fixture.content_id
                );
            }
        }
    }

    #[test]
    fn malformed_headers_are_refused() {
        let fixture = build(&[(0x4000, 0x4000, 3)], None, false);
        // Not an NCZ.
        let mut no_magic = fixture.ncz.clone();
        no_magic[NCA_HEADER_SIZE as usize] = b'X';
        assert!(parse_header(&mut Cursor::new(&no_magic)).is_err());
        // Too short.
        assert!(parse_header(&mut Cursor::new(vec![0u8; 100])).is_err());
        // A section starting inside the NCA header.
        let early = build(&[(0x4000, 0x4000, 3)], None, false);
        let mut bytes = early.ncz.clone();
        let at = NCA_HEADER_SIZE as usize + 16;
        bytes[at..at + 8].copy_from_slice(&0x100u64.to_le_bytes());
        assert!(parse_header(&mut Cursor::new(&bytes)).is_err());
        // Non-contiguous sections.
        let gapped = build(&[(0x4000, 0x1000, 3), (0x6000, 0x1000, 3)], None, false);
        assert!(parse_header(&mut Cursor::new(&gapped.ncz)).is_err());
        // A block exponent outside 14..=32.
        let blocks = build(&[(0x4000, 0x4000, 3)], Some(14), false);
        let mut bad = blocks.ncz.clone();
        let at = NCA_HEADER_SIZE as usize + 8 + 8 + 64 + 8 + 3;
        bad[at] = 9;
        assert!(parse_header(&mut Cursor::new(&bad)).is_err());
    }

    #[test]
    fn content_ids_are_taken_from_file_names() {
        let id = "0123456789abcdef0123456789ABCDEF";
        assert_eq!(
            content_id_of(&format!("secure/{id}.cnmt.nca")).as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert_eq!(content_id_of("secure/short.nca"), None);
        assert_eq!(content_id_of("title.tik"), None);
    }

    /// Builds a PFS0 (NSP) from `(name, bytes)` entries.
    fn pfs0(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
        let mut names = Vec::new();
        let mut table = Vec::new();
        let mut offset = 0u64;
        for (name, data) in entries {
            table.extend_from_slice(&offset.to_le_bytes());
            table.extend_from_slice(&(data.len() as u64).to_le_bytes());
            table.extend_from_slice(&(names.len() as u32).to_le_bytes());
            table.extend_from_slice(&0u32.to_le_bytes());
            names.extend_from_slice(name.as_bytes());
            names.push(0);
            offset += data.len() as u64;
        }
        while (16 + table.len() + names.len()) % 0x20 != 0 {
            names.push(0);
        }
        let mut out = b"PFS0".to_vec();
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        out.extend_from_slice(&(names.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&table);
        out.extend_from_slice(&names);
        for (_, data) in entries {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn a_package_of_plain_and_compressed_ncas_is_verified_by_content_id() {
        let plain = build(&[(0x4000, 0x3000, 3)], None, false);
        let packed = build(&[(0x4000, 0x5000, 4)], Some(14), false);
        let wrong = build(&[(0x4000, 0x2000, 1)], None, false);
        let entries = vec![
            (format!("{}.nca", plain.content_id), plain.nca.clone()),
            (format!("{}.ncz", packed.content_id), packed.ncz.clone()),
            // Named after the wrong id: must be reported, not accepted.
            (
                format!("{}.nca", packed.content_id.replace('0', "1")),
                wrong.nca.clone(),
            ),
            ("title.tik".to_string(), vec![0u8; 16]),
        ];
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-ncz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.nsz");
        std::fs::write(&path, pfs0(&entries)).unwrap();
        let mut seen = 0;
        let result = verify_package(&path, |_| seen += 1).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(seen, 3);
        assert_eq!(result.checks.len(), 3);
        assert!(result.checks[0].ok && !result.checks[0].compressed);
        assert!(result.checks[1].ok && result.checks[1].compressed);
        assert!(!result.checks[2].ok);
        assert_eq!(result.skipped, vec!["title.tik".to_string()]);
        assert!(!result.all_ok());
        assert_eq!(
            result.verified_bytes,
            (plain.nca.len() + packed.nca.len() + wrong.nca.len()) as u64
        );
    }

    #[test]
    fn the_meta_cross_check_flags_missing_and_wrong_sized_content() {
        let content = |id: &str, size: u64, present: bool| nspfile::ContentInfo {
            id: id.to_string(),
            size,
            content_type: "Program",
            present,
        };
        let meta = nspfile::MetaInfo {
            meta_nca: "m.cnmt.nca".into(),
            title_id: "0100000000000000".into(),
            version: 0,
            meta_type: 0x80,
            meta_type_name: "Application",
            attributes: 0,
            related_id: None,
            required_system_version: None,
            required_application_version: None,
            extended_header_len: 16,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: vec![
                content("aa", 100, true),
                content("bb", 200, true),
                content("cc", 300, true),
                content("dd", 400, false),
            ],
        };
        let report = nspfile::PackageReport {
            metas: vec![meta],
            ..Default::default()
        };
        let check = |id: &str, bytes: u64| ContentCheck {
            name: format!("{id}.nca"),
            expected: id.to_string(),
            actual: id.to_string(),
            ok: true,
            bytes,
            compressed: false,
            error: None,
        };
        let verification = PackageVerification {
            container: nspfile::Container::Nsp,
            checks: vec![check("aa", 100), check("bb", 199)],
            skipped: Vec::new(),
            problems: Vec::new(),
            verified_bytes: 299,
            seconds: 1.0,
        };
        let issues = cross_check(&report, &verification);
        assert_eq!(issues.len(), 2);
        assert!(issues.iter().any(|i| i.contains("bb") && i.contains("199")));
        assert!(
            issues
                .iter()
                .any(|i| i.contains("cc") && i.contains("not hashed"))
        );
    }
}
