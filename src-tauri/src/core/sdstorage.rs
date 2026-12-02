// ./src-tauri/src/core/sdstorage.rs
//! The SD-card side of an installed title: the console-specific NAX0 encryption of the files under
//! `Nintendo/` (content NCAs and the SD saves, including the SD content meta database).
//! Operational Notes: a console encrypts everything it keeps on the SD card. Each file is wrapped in
//! a NAX0 container: a 0x4000-byte header (HMAC, magic `NAX0`, two wrapped XTS keys, size) followed
//! by the body in AES-128-XTS with 0x4000-byte sectors and a big-endian sector-number tweak. The
//! wrapping keys come from the console's SD seed (`Nintendo/Contents/private`, the first 16 bytes of
//! NAND save `8000000000000043` `/private`), the SD key sources in `prod.keys` and the file's path
//! relative to the `Nintendo` folder. The layout and derivation were learned from hactool's NAX0
//! support (SciresM/hactool, ISC licence) and confirmed against real files; this is an independent
//! implementation. Reading never writes; `encrypt_nax` only builds bytes in memory.
use super::nand::Keys;
use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use xts_mode::Xts128;

pub const NAX0_HEADER: usize = 0x4000;
pub const NAX0_SECTOR: usize = 0x4000;
/// A file larger than this is stored as a folder of numbered chunk files (`00`, `01`, ...) on FAT32.
pub const SPLIT_CHUNK: u64 = 0xFFFF_0000;

/// Which of the two SD keys protects a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum NaxKind {
    /// `sd_card_save_key_source`: files under `Nintendo/save`.
    Save,
    /// `sd_card_nca_key_source`: files under `Nintendo/Contents`.
    Nca,
}

/// The two 32-byte SD card keys: bytes 0..16 derive a file's wrapping keys, bytes 16..32 sign its header.
#[derive(Clone)]
pub struct SdKeys {
    save: [u8; 32],
    nca: [u8; 32],
}

impl SdKeys {
    fn get(&self, kind: NaxKind) -> &[u8; 32] {
        match kind {
            NaxKind::Save => &self.save,
            NaxKind::Nca => &self.nca,
        }
    }
}

fn ecb_decrypt(key: &[u8], data: &mut [u8]) {
    let cipher = crate::core::utils::aes128(key);
    let (blocks, _) = data.as_chunks_mut::<16>();
    for block in blocks {
        cipher.decrypt_block(crate::core::utils::aes_block(block));
    }
}

fn ecb_encrypt(key: &[u8], data: &mut [u8]) {
    let cipher = crate::core::utils::aes128(key);
    let (blocks, _) = data.as_chunks_mut::<16>();
    for block in blocks {
        cipher.encrypt_block(crate::core::utils::aes_block(block));
    }
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut padded = [0u8; BLOCK];
    if key.len() > BLOCK {
        padded[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        padded[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(padded.map(|b| b ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(padded.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

fn big_endian_tweak(sector: u128) -> aes::cipher::Array<u8, aes::cipher::consts::U16> {
    crate::core::utils::be_tweak(sector)
}

/// Derives the SD card keys: the SD kek is built from `master_key_00` and the kek/key generation
/// sources, the seed is XORed into each 32-byte key source, and each source is ECB-decrypted.
pub fn derive_sd_keys(keys: &Keys, seed: &[u8; 16]) -> Result<SdKeys> {
    let master = keys.get("master_key_00", 16)?;
    let mut kek = keys.get("aes_kek_generation_source", 16)?.to_vec();
    ecb_decrypt(master, &mut kek);
    let mut src_kek = keys.get("sd_card_kek_source", 16)?.to_vec();
    ecb_decrypt(&kek, &mut src_kek);
    let mut sd_kek = keys.get("aes_key_generation_source", 16)?.to_vec();
    ecb_decrypt(&src_kek, &mut sd_kek);
    let derive = |name: &str| -> Result<[u8; 32]> {
        let mut key: [u8; 32] = keys.get(name, 32)?.try_into().unwrap();
        for (i, byte) in key.iter_mut().enumerate() {
            *byte ^= seed[i & 0xf];
        }
        ecb_decrypt(&sd_kek, &mut key);
        Ok(key)
    };
    Ok(SdKeys {
        save: derive("sd_card_save_key_source")?,
        nca: derive("sd_card_nca_key_source")?,
    })
}

/// The key that signs the header (AES-CMAC) of saves stored on the SD card. Unlike the SD file keys
/// it uses the short key chain (`master_key_00` -> `aes_kek_generation_source` ->
/// `save_mac_sd_card_kek_source`) and the SD seed is XORed into `save_mac_sd_card_key_source` before
/// it is decrypted. Found by testing the variants against the header CMAC of a real SD save (the
/// system `save_mac_key` does not verify SD saves).
pub fn derive_sd_save_mac_key(keys: &Keys, seed: &[u8; 16]) -> Result<[u8; 16]> {
    let master = keys.get("master_key_00", 16)?;
    let mut kek = keys.get("aes_kek_generation_source", 16)?.to_vec();
    ecb_decrypt(master, &mut kek);
    let mut sd_kek = keys.get("save_mac_sd_card_kek_source", 16)?.to_vec();
    ecb_decrypt(&kek, &mut sd_kek);
    let mut key = keys.get("save_mac_sd_card_key_source", 16)?.to_vec();
    for (i, byte) in key.iter_mut().enumerate() {
        *byte ^= seed[i];
    }
    ecb_decrypt(&sd_kek, &mut key);
    key.try_into()
        .map_err(|_| anyhow!("derived SD save MAC key has the wrong length"))
}

/// Encrypts a run of NAX0 body bytes in place. `first_sector` is the index of the sector the run
/// starts in (the run must start on a sector boundary); the last sector may be partial, which is how
/// a file's body ends on disk (XTS works block by block, so the zero-padded sector's prefix is kept,
/// the exact inverse of what `NaxReader` does).
pub fn encrypt_run(xts_key: &[u8; 32], first_sector: u64, data: &mut [u8]) {
    let xts = xts_of(xts_key);
    for (i, sector) in data.chunks_mut(NAX0_SECTOR).enumerate() {
        let tweak = big_endian_tweak(u128::from(first_sector + i as u64));
        if sector.len() == NAX0_SECTOR {
            xts.encrypt_sector(sector, tweak);
        } else {
            let mut padded = vec![0u8; NAX0_SECTOR];
            padded[..sector.len()].copy_from_slice(sector);
            xts.encrypt_sector(&mut padded, tweak);
            sector.copy_from_slice(&padded[..sector.len()]);
        }
    }
}

/// The SD encryption seed from NAND save `8000000000000043` file `/private` (512 bytes): bytes
/// 0x10..0x20. Bytes 0..0x10 are a token that must equal `Nintendo/Contents/private` on the card
/// (the console refuses a card whose token differs); `check_card_token` verifies that.
pub fn seed_from_ns_private(private: &[u8]) -> Result<[u8; 16]> {
    private
        .get(0x10..0x20)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| anyhow!("ns /private is shorter than 0x20 bytes"))
}

/// Checks that the card's `Contents/private` token matches the first 16 bytes of the NAND `/private`.
pub fn check_card_token(nintendo_dir: &Path, ns_private: &[u8]) -> Result<bool> {
    let path = nintendo_dir.join("Contents/private");
    let card =
        std::fs::read(&path).with_context(|| format!("Unable to read {}", path.display()))?;
    Ok(card.len() >= 16 && ns_private.len() >= 16 && card[..16] == ns_private[..16])
}

/// Reads the SD encryption seed from the NAND of an emuMMC (read-only) and returns it with the full
/// `/private` bytes for the card token check.
pub fn read_seed_from_nand<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
) -> Result<([u8; 16], Vec<u8>)> {
    let files = super::nand::extract_system_files(
        source,
        base,
        keys,
        &["/save/8000000000000043".to_string()],
    )?;
    let save = super::savefs::SaveContainer::parse(files.into_iter().next().unwrap().1)?;
    let private = save.read_file("/private")?;
    Ok((seed_from_ns_private(&private)?, private))
}

/// A parsed, validated NAX0 header.
#[derive(Debug, Clone)]
pub struct NaxHeader {
    pub kind: NaxKind,
    /// Size of the plaintext content (the body on disk is padded to whole sectors).
    pub content_size: u64,
    /// The unwrapped AES-XTS key pair for the body.
    pub xts_key: [u8; 32],
}

/// The path string used for key derivation: the file's path relative to the folder of its kind,
/// with forward slashes and a leading `/`. Saves are relative to `Nintendo/save` (for example
/// `/8000000000000124`); content is relative to `Nintendo/Contents` (for example
/// `/registered/3D/<content id>.nca`). Learned by brute force against a real save and Switchbrew's
/// NAX0 page; the MAC check rejects any other choice.
pub fn nax_path(nintendo_dir: &Path, file: &Path) -> Result<String> {
    let base = if file.starts_with(nintendo_dir.join("save")) {
        nintendo_dir.join("save")
    } else if file.starts_with(nintendo_dir.join("Contents")) {
        nintendo_dir.join("Contents")
    } else {
        bail!(
            "{} is not below {}/save or {}/Contents",
            file.display(),
            nintendo_dir.display(),
            nintendo_dir.display()
        );
    };
    let relative = file.strip_prefix(&base).unwrap();
    let mut text = String::new();
    for part in relative.components() {
        text.push('/');
        text.push_str(&part.as_os_str().to_string_lossy());
    }
    Ok(text)
}

fn wrap_keys(sd: &SdKeys, kind: NaxKind, path: &str) -> [u8; 32] {
    hmac_sha256(&sd.get(kind)[..16], path.as_bytes())
}

/// The header MAC: HMAC-SHA256 whose key is the header bytes 0x20..0x80 (with the unwrapped XTS
/// keys) and whose data is the second half of the SD key (the roles are easy to swap: see docs).
fn header_mac(sd: &SdKeys, kind: NaxKind, header: &[u8]) -> [u8; 32] {
    hmac_sha256(&header[0x20..0x80], &sd.get(kind)[16..])
}

/// Validates and unwraps a NAX0 header for `path`. Tries both SD keys and reports which one fits.
pub fn parse_header(header: &[u8], path: &str, sd: &SdKeys) -> Result<NaxHeader> {
    if header.len() < 0x80 || &header[0x20..0x24] != b"NAX0" {
        bail!("Not a NAX0 file");
    }
    for kind in [NaxKind::Save, NaxKind::Nca] {
        let wrapping = wrap_keys(sd, kind, path);
        let mut plain = header.to_vec();
        for i in 0..2 {
            let range = 0x28 + i * 16..0x38 + i * 16;
            ecb_decrypt(&wrapping[i * 16..i * 16 + 16], &mut plain[range]);
        }
        if header_mac(sd, kind, &plain) == header[..0x20] {
            return Ok(NaxHeader {
                kind,
                content_size: u64::from_le_bytes(header[0x48..0x50].try_into().unwrap()),
                xts_key: plain[0x28..0x48].try_into().unwrap(),
            });
        }
    }
    bail!("NAX0 key derivation failed: wrong SD seed, keys, or file path ({path})")
}

/// Builds the 0x4000-byte header for a file with the given XTS key pair. The inverse of `parse_header`.
pub fn build_header(
    sd: &SdKeys,
    kind: NaxKind,
    path: &str,
    xts_key: &[u8; 32],
    content_size: u64,
) -> Vec<u8> {
    let mut header = vec![0u8; NAX0_HEADER];
    header[0x20..0x24].copy_from_slice(b"NAX0");
    header[0x28..0x48].copy_from_slice(xts_key);
    header[0x48..0x50].copy_from_slice(&content_size.to_le_bytes());
    // The MAC covers the header with the plain (unwrapped) keys; the keys are wrapped afterwards.
    let mac = header_mac(sd, kind, &header);
    header[..0x20].copy_from_slice(&mac);
    let wrapping = wrap_keys(sd, kind, path);
    for i in 0..2 {
        ecb_encrypt(
            &wrapping[i * 16..i * 16 + 16],
            &mut header[0x28 + i * 16..0x38 + i * 16],
        );
    }
    header
}

fn xts_of(key: &[u8; 32]) -> Xts128<Aes128> {
    Xts128::new(
        crate::core::utils::aes128(&key[..16]),
        crate::core::utils::aes128(&key[16..]),
    )
}

/// Decrypts a whole NAX0 file held in memory (suitable for saves). Returns the header and the content.
pub fn decrypt_nax(file: &[u8], path: &str, sd: &SdKeys) -> Result<(NaxHeader, Vec<u8>)> {
    let header = parse_header(
        file.get(..NAX0_HEADER)
            .ok_or_else(|| anyhow!("NAX0 file is truncated"))?,
        path,
        sd,
    )?;
    let mut body = file[NAX0_HEADER..].to_vec();
    let padded = (header.content_size as usize).div_ceil(NAX0_SECTOR) * NAX0_SECTOR;
    if body.len() < padded {
        bail!("NAX0 body is shorter than its recorded size");
    }
    body.truncate(padded);
    xts_of(&header.xts_key).decrypt_area(&mut body, NAX0_SECTOR, 0, big_endian_tweak);
    body.truncate(header.content_size as usize);
    Ok((header, body))
}

/// Builds a complete NAX0 file from plaintext. `xts_key` is the per-file key pair (random for a new
/// file; the original pair to re-create an existing file). The last sector is padded with zeros.
pub fn encrypt_nax(
    plain: &[u8],
    path: &str,
    kind: NaxKind,
    sd: &SdKeys,
    xts_key: &[u8; 32],
) -> Vec<u8> {
    let mut out = build_header(sd, kind, path, xts_key, plain.len() as u64);
    let start = out.len();
    out.extend_from_slice(plain);
    out.resize(start + plain.len().div_ceil(NAX0_SECTOR) * NAX0_SECTOR, 0);
    xts_of(xts_key).encrypt_area(&mut out[start..], NAX0_SECTOR, 0, big_endian_tweak);
    out
}

/// A random XTS key pair for a new NAX0 file.
pub fn random_xts_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    // The OS random source, read directly so no extra dependency is needed.
    if let Ok(mut f) = std::fs::File::open("/dev/urandom")
        && f.read_exact(&mut key).is_ok()
    {
        return key;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let digest = Sha256::digest(nanos.to_le_bytes());
    key.copy_from_slice(&digest);
    key
}

/// Read/Seek view of the decrypted content of one NAX0 file (a single file, or the chunk files of a
/// split file concatenated). Sectors are decrypted on demand, so a multi-gigabyte NCA is never loaded.
pub struct NaxReader<R: Read + Seek> {
    inner: R,
    header: NaxHeader,
    xts: Xts128<Aes128>,
    pos: u64,
    cache: Option<(u64, Vec<u8>)>,
}

impl<R: Read + Seek> NaxReader<R> {
    pub fn open(mut inner: R, path: &str, sd: &SdKeys) -> Result<Self> {
        let mut head = vec![0u8; NAX0_HEADER];
        inner.seek(SeekFrom::Start(0))?;
        inner
            .read_exact(&mut head)
            .context("NAX0 header is truncated")?;
        let header = parse_header(&head, path, sd)?;
        let xts = xts_of(&header.xts_key);
        Ok(Self {
            inner,
            header,
            xts,
            pos: 0,
            cache: None,
        })
    }

    pub fn header(&self) -> &NaxHeader {
        &self.header
    }

    pub fn len(&self) -> u64 {
        self.header.content_size
    }

    pub fn is_empty(&self) -> bool {
        self.header.content_size == 0
    }

    fn sector(&mut self, index: u64) -> std::io::Result<&[u8]> {
        if self.cache.as_ref().is_none_or(|(i, _)| *i != index) {
            let mut buf = vec![0u8; NAX0_SECTOR];
            self.inner.seek(SeekFrom::Start(
                NAX0_HEADER as u64 + index * NAX0_SECTOR as u64,
            ))?;
            let mut filled = 0;
            while filled < buf.len() {
                let n = self.inner.read(&mut buf[filled..])?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            self.xts
                .decrypt_area(&mut buf, NAX0_SECTOR, index as u128, big_endian_tweak);
            self.cache = Some((index, buf));
        }
        Ok(&self.cache.as_ref().unwrap().1)
    }
}

impl<R: Read + Seek> Read for NaxReader<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.header.content_size || out.is_empty() {
            return Ok(0);
        }
        let index = self.pos / NAX0_SECTOR as u64;
        let within = (self.pos % NAX0_SECTOR as u64) as usize;
        let remaining = (self.header.content_size - self.pos) as usize;
        let sector = self.sector(index)?;
        let n = out.len().min(NAX0_SECTOR - within).min(remaining);
        out[..n].copy_from_slice(&sector[within..within + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for NaxReader<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let target = match to {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.header.content_size as i128 + d as i128,
        };
        if target < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek before the start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

/// Several chunk files presented as one seekable file (a split NCA: folder `<id>.nca` holding `00`, `01`...).
pub struct ChunkedFile {
    chunks: Vec<(std::fs::File, u64)>,
    total: u64,
    pos: u64,
}

impl ChunkedFile {
    pub fn open(folder: &Path) -> Result<Self> {
        let mut names: Vec<PathBuf> = std::fs::read_dir(folder)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.len() == 2 && n.chars().all(|c| c.is_ascii_digit()))
            })
            .collect();
        names.sort();
        if names.is_empty() {
            bail!("{} holds no numbered chunk files", folder.display());
        }
        let mut chunks = Vec::new();
        let mut total = 0;
        for path in names {
            let file = std::fs::File::open(&path)?;
            let len = file.metadata()?.len();
            total += len;
            chunks.push((file, len));
        }
        Ok(Self {
            chunks,
            total,
            pos: 0,
        })
    }
}

impl Read for ChunkedFile {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.total || out.is_empty() {
            return Ok(0);
        }
        let mut start = 0;
        for (file, len) in &mut self.chunks {
            if self.pos < start + *len {
                let within = self.pos - start;
                file.seek(SeekFrom::Start(within))?;
                let n = out.len().min((*len - within) as usize);
                let got = file.read(&mut out[..n])?;
                self.pos += got as u64;
                return Ok(got);
            }
            start += *len;
        }
        Ok(0)
    }
}

impl Seek for ChunkedFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let target = match to {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.total as i128 + d as i128,
        };
        if target < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek before the start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

/// The `Nintendo` folder of an emuMMC on a mounted card, from `emuMMC/emummc.ini` (`nintendo_path`, else `<path>/Nintendo`). The emuMMC is bound to
/// the folder its own ini names: when that folder is not there yet (an emuMMC whose games are all on its own storage never made one) the path is
/// still the answer, so nothing is ever read from or written to the card's root `Nintendo` folder, which belongs to the console's own storage and
/// holds content for another system. Only a card without an emuMMC ini uses `<root>/Nintendo`.
pub fn nintendo_dir(sd_root: &Path) -> Result<PathBuf> {
    let ini = sd_root.join("emuMMC/emummc.ini");
    if ini.is_file() {
        let text = std::fs::read_to_string(&ini)
            .map_err(|e| anyhow!("Unable to read emuMMC/emummc.ini: {e}"))?;
        let ini = super::nandstore::parse_ini(&text);
        let declared = ini
            .nintendo_path
            .as_deref()
            .and_then(|p| super::nandstore::card_relative(sd_root, p))
            .or_else(|| {
                ini.path
                    .as_deref()
                    .and_then(|p| super::nandstore::card_relative(sd_root, p))
                    .map(|folder| folder.join("Nintendo"))
            });
        if let Some(dir) = declared {
            return Ok(dir);
        }
    }
    let plain = sd_root.join("Nintendo");
    if plain.is_dir() {
        Ok(plain)
    } else {
        bail!("No Nintendo folder found under {}", sd_root.display())
    }
}

/// Folder name of a content id below `Contents/registered`: the first byte of the id's SHA-256 as `%08X`.
pub fn registered_folder(content_id: &[u8; 16]) -> String {
    format!("{:08X}", Sha256::digest(content_id)[0])
}

/// One SD-resident content file.
#[derive(Debug, Clone, Serialize)]
pub struct SdContent {
    pub content_id: String,
    pub path: String,
    pub size_on_disk: u64,
    /// Plaintext size from the NAX0 header (None when the header did not validate).
    pub content_size: Option<u64>,
    pub split: bool,
    /// True when the NAX0 header validated for this file's path.
    pub header_valid: bool,
}

/// Lists the files below `Contents/registered`, validating each NAX0 header. Read-only.
pub fn list_registered(nintendo_dir: &Path, sd: &SdKeys) -> Result<Vec<SdContent>> {
    let registered = nintendo_dir.join("Contents/registered");
    let mut out = Vec::new();
    if !registered.is_dir() {
        return Ok(out);
    }
    let mut folders: Vec<PathBuf> = std::fs::read_dir(&registered)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    folders.sort();
    for folder in folders {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with(".nca"))
            })
            .collect();
        files.sort();
        for file in files {
            let split = file.is_dir();
            let name = file.file_name().unwrap().to_string_lossy().to_string();
            let path = nax_path(nintendo_dir, &file)?;
            let (size_on_disk, header) = if split {
                match ChunkedFile::open(&file) {
                    Ok(mut chunks) => {
                        let total = chunks.total;
                        (
                            total,
                            NaxReader::open(&mut chunks, &path, sd).map(|r| r.header().clone()),
                        )
                    }
                    Err(e) => (0, Err(e)),
                }
            } else {
                let size = std::fs::metadata(&file)?.len();
                let header = std::fs::File::open(&file)
                    .map_err(anyhow::Error::from)
                    .and_then(|f| NaxReader::open(f, &path, sd).map(|r| r.header().clone()));
                (size, header)
            };
            out.push(SdContent {
                content_id: name
                    .trim_end_matches(".nca")
                    .trim_end_matches(".NCA")
                    .to_string(),
                path,
                size_on_disk,
                content_size: header.as_ref().ok().map(|h| h.content_size),
                split,
                header_valid: header.is_ok(),
            });
        }
    }
    Ok(out)
}

/// One file below `Nintendo/save`.
#[derive(Debug, Clone, Serialize)]
pub struct SdSave {
    pub name: String,
    pub size_on_disk: u64,
    pub content_size: Option<u64>,
    pub header_valid: bool,
}

/// Lists the files below `Nintendo/save`, validating each NAX0 header. Read-only.
pub fn list_saves(nintendo_dir: &Path, sd: &SdKeys) -> Result<Vec<SdSave>> {
    let dir = nintendo_dir.join("save");
    let mut out = Vec::new();
    if !dir.is_dir() {
        return Ok(out);
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    for file in files {
        let path = nax_path(nintendo_dir, &file)?;
        let header = std::fs::File::open(&file)
            .map_err(anyhow::Error::from)
            .and_then(|f| NaxReader::open(f, &path, sd).map(|r| r.header().clone()));
        out.push(SdSave {
            name: file.file_name().unwrap().to_string_lossy().to_string(),
            size_on_disk: std::fs::metadata(&file)?.len(),
            content_size: header.as_ref().ok().map(|h| h.content_size),
            header_valid: header.is_ok(),
        });
    }
    Ok(out)
}

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// One NCA checked after removing the NAX0 layer.
#[derive(Debug, Clone, Serialize)]
pub struct NcaCheck {
    pub content_id: String,
    /// The SHA-256 of the whole decrypted file starts with the content id (a genuine, undamaged NCA).
    pub hash_matches_id: bool,
    /// The NCA header decrypts with the console's header key (proves the XTS layer is right).
    pub header_decrypts: bool,
    /// The size recorded in the NCA header equals the decrypted file size.
    pub size_matches: bool,
}

/// Result of `verify`: proofs that the decryption is right, not just that headers parse.
#[derive(Debug, Clone, Serialize, Default)]
pub struct SdVerify {
    /// Saves decrypted to a valid save container: (name, ok).
    pub saves: Vec<(String, bool)>,
    /// Entries in the decrypted SD content database (None when the card has none).
    pub content_db_entries: Option<usize>,
    /// Smallest valid NCAs checked after decryption.
    pub ncas: Vec<NcaCheck>,
    /// A save re-encrypted from its decrypted content with its own key reproduces the file's
    /// header and every full sector byte for byte (name, identical).
    pub reencrypt: Vec<(String, bool)>,
}

/// Decrypts and checks real data: every save must parse as a save container, the content database
/// must parse, the `nca_limit` smallest NCAs must hash to their content id (genuine NCAs hash to
/// their own name), and each save must re-encrypt to identical bytes. Read-only.
pub fn verify(
    nintendo_dir: &Path,
    keys: &Keys,
    seed: &[u8; 16],
    nca_limit: usize,
) -> Result<SdVerify> {
    let sd = derive_sd_keys(keys, seed)?;
    let mut out = SdVerify::default();
    for save in list_saves(nintendo_dir, &sd)? {
        let file = nintendo_dir.join("save").join(&save.name);
        let path = nax_path(nintendo_dir, &file)?;
        let bytes = std::fs::read(&file)?;
        let Ok((header, plain)) = decrypt_nax(&bytes, &path, &sd) else {
            out.saves.push((save.name.clone(), false));
            continue;
        };
        out.saves.push((
            save.name.clone(),
            super::savefs::SaveContainer::parse(plain.clone()).is_ok(),
        ));
        let again = encrypt_nax(&plain, &path, header.kind, &sd, &header.xts_key);
        let whole = (plain.len() / NAX0_SECTOR) * NAX0_SECTOR;
        let same = again[..0x80] == bytes[..0x80]
            && again[NAX0_HEADER..NAX0_HEADER + whole] == bytes[NAX0_HEADER..NAX0_HEADER + whole];
        out.reencrypt.push((save.name, same));
    }
    out.content_db_entries = match read_content_db(nintendo_dir, keys, seed)? {
        Some(db) => Some(super::ncmdb::parse_imkv(&db)?.len()),
        None => None,
    };
    let mut candidates: Vec<SdContent> = list_registered(nintendo_dir, &sd)?
        .into_iter()
        .filter(|c| c.header_valid)
        .collect();
    candidates.sort_by_key(|c| c.size_on_disk);
    for content in candidates.into_iter().take(nca_limit) {
        let file = nintendo_dir
            .join("Contents")
            .join(content.path.trim_start_matches('/'));
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut reader: Box<dyn ReadSeek> = if content.split {
            Box::new(NaxReader::open(
                ChunkedFile::open(&file)?,
                &content.path,
                &sd,
            )?)
        } else {
            Box::new(NaxReader::open(
                std::fs::File::open(&file)?,
                &content.path,
                &sd,
            )?)
        };
        let info = super::nand::nca_header_info(&mut reader, keys).ok();
        reader.seek(SeekFrom::Start(0))?;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let digest = hasher.finalize();
        let ok = digest[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            == content.content_id.to_ascii_lowercase();
        out.ncas.push(NcaCheck {
            content_id: content.content_id,
            hash_matches_id: ok,
            header_decrypts: info.is_some(),
            size_matches: info
                .as_ref()
                .is_some_and(|i| Some(i.content_size) == content.content_size),
        });
    }
    Ok(out)
}

/// Reads and decrypts an SD save (for example `8000000000000124`) below `Nintendo/save`.
pub fn read_save(nintendo_dir: &Path, name: &str, sd: &SdKeys) -> Result<Option<Vec<u8>>> {
    let file = nintendo_dir.join("save").join(name);
    if !file.is_file() {
        return Ok(None);
    }
    let path = nax_path(nintendo_dir, &file)?;
    let (_, plain) = decrypt_nax(&std::fs::read(&file)?, &path, sd)?;
    Ok(Some(plain))
}

/// The SD content meta database (`Nintendo/save/8000000000000124`, file `/meta/imkvdb.arc` inside).
/// Ok(None) when the card has no such save.
pub fn read_content_db(
    nintendo_dir: &Path,
    keys: &Keys,
    seed: &[u8; 16],
) -> Result<Option<Vec<u8>>> {
    let sd = derive_sd_keys(keys, seed)?;
    let Some(save) = read_save(nintendo_dir, "8000000000000124", &sd)? else {
        return Ok(None);
    };
    let container = super::savefs::SaveContainer::parse(save)
        .context("the decrypted SD content save is not a valid save container")?;
    // A card that never had a title installed to it has a save without the database file.
    if !container
        .list_files()?
        .iter()
        .any(|(path, _)| path == "/meta/imkvdb.arc")
    {
        return Ok(None);
    }
    Ok(Some(container.read_file("/meta/imkvdb.arc")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys_text() -> String {
        let hex = |seed: u8| -> String { (0..16u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        let hex32 =
            |seed: u8| -> String { (0..32u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        format!(
            "master_key_00 = {}\naes_kek_generation_source = {}\naes_key_generation_source = {}\nsd_card_kek_source = {}\nsd_card_save_key_source = {}\nsd_card_nca_key_source = {}\n",
            hex(1),
            hex(2),
            hex(3),
            hex(4),
            hex32(5),
            hex32(6)
        )
    }

    fn sd_keys() -> SdKeys {
        derive_sd_keys(&Keys::parse(&keys_text()), &[7u8; 16]).unwrap()
    }

    #[test]
    fn hmac_matches_the_rfc_4231_vector() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(mac[..8], [0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e]);
    }

    #[test]
    fn the_two_sd_keys_differ_and_depend_on_the_seed() {
        let a = derive_sd_keys(&Keys::parse(&keys_text()), &[7u8; 16]).unwrap();
        let b = derive_sd_keys(&Keys::parse(&keys_text()), &[8u8; 16]).unwrap();
        assert_ne!(a.save, a.nca);
        assert_ne!(a.save, b.save);
    }

    #[test]
    fn a_file_round_trips_and_the_header_binds_the_path() {
        let sd = sd_keys();
        let plain: Vec<u8> = (0..40_000u32).map(|i| (i * 7 + 3) as u8).collect();
        let key = [9u8; 32];
        let file = encrypt_nax(&plain, "/save/8000000000000124", NaxKind::Save, &sd, &key);
        assert_eq!(file.len(), NAX0_HEADER + 3 * NAX0_SECTOR);
        let (header, back) = decrypt_nax(&file, "/save/8000000000000124", &sd).unwrap();
        assert_eq!(back, plain);
        assert_eq!(header.kind, NaxKind::Save);
        assert_eq!(header.xts_key, key);
        // The wrong path (or a different file location) must not validate.
        assert!(decrypt_nax(&file, "/save/8000000000000000", &sd).is_err());
        // A damaged header byte must not validate either.
        let mut damaged = file.clone();
        damaged[0x48] ^= 1;
        assert!(decrypt_nax(&damaged, "/save/8000000000000124", &sd).is_err());
    }

    #[test]
    fn the_kind_is_detected_from_the_header() {
        let sd = sd_keys();
        let file = encrypt_nax(
            b"nca",
            "/Contents/registered/00000001/x.nca",
            NaxKind::Nca,
            &sd,
            &[1u8; 32],
        );
        let (header, _) = decrypt_nax(&file, "/Contents/registered/00000001/x.nca", &sd).unwrap();
        assert_eq!(header.kind, NaxKind::Nca);
    }

    #[test]
    fn the_reader_streams_arbitrary_ranges() {
        let sd = sd_keys();
        let plain: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let file = encrypt_nax(&plain, "/a", NaxKind::Nca, &sd, &[5u8; 32]);
        let mut reader = NaxReader::open(std::io::Cursor::new(file), "/a", &sd).unwrap();
        assert_eq!(reader.len(), 70_000);
        reader.seek(SeekFrom::Start(16_380)).unwrap();
        let mut got = vec![0u8; 20];
        reader.read_exact(&mut got).unwrap();
        assert_eq!(got, plain[16_380..16_400]);
        let mut all = Vec::new();
        reader.seek(SeekFrom::Start(0)).unwrap();
        reader.read_to_end(&mut all).unwrap();
        assert_eq!(all, plain);
    }

    #[test]
    fn a_split_file_reads_as_one() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-chunks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("00"), b"hello ").unwrap();
        std::fs::write(dir.join("01"), b"world").unwrap();
        let mut chunked = ChunkedFile::open(&dir).unwrap();
        let mut all = String::new();
        chunked.read_to_string(&mut all).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(all, "hello world");
    }

    #[test]
    fn paths_are_relative_to_the_save_or_contents_folder() {
        let nintendo = Path::new("/mnt/sd/emuMMC/RAW1/Nintendo");
        let save = nintendo.join("save").join("8000000000000124");
        assert_eq!(nax_path(nintendo, &save).unwrap(), "/8000000000000124");
        let nca = nintendo.join("Contents/registered/3D/ab.nca");
        assert_eq!(nax_path(nintendo, &nca).unwrap(), "/registered/3D/ab.nca");
        assert!(nax_path(nintendo, Path::new("/elsewhere/x")).is_err());
    }

    #[test]
    fn the_registered_folder_is_the_first_hash_byte_in_eight_digits() {
        let id = [0u8; 16];
        let expected = format!("{:08X}", Sha256::digest(id)[0]);
        assert_eq!(registered_folder(&id), expected);
        assert_eq!(expected.len(), 8);
    }

    #[test]
    fn a_synthetic_card_lists_saves_and_split_and_single_ncas() {
        let sd = sd_keys();
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-sdcard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let nintendo = root.join("Nintendo");
        std::fs::create_dir_all(nintendo.join("save")).unwrap();
        // A save: the path used for the key is relative to Nintendo/save.
        let save = encrypt_nax(
            &[7u8; 5000],
            "/8000000000000124",
            NaxKind::Save,
            &sd,
            &[3u8; 32],
        );
        std::fs::write(nintendo.join("save/8000000000000124"), save).unwrap();
        // A save written for the wrong name must not validate.
        let wrong = encrypt_nax(
            &[7u8; 5000],
            "/8000000000000000",
            NaxKind::Save,
            &sd,
            &[3u8; 32],
        );
        std::fs::write(nintendo.join("save/8000000000000099"), wrong).unwrap();
        // Content: one single file and one split folder, in the hash-named folder.
        let id = [0xabu8; 16];
        let name = format!("{}.nca", "ab".repeat(16));
        let folder = nintendo
            .join("Contents/registered")
            .join(registered_folder(&id));
        std::fs::create_dir_all(folder.join(&name)).unwrap();
        let rel = format!("/registered/{}/{name}", registered_folder(&id));
        let nca = encrypt_nax(&[9u8; 20_000], &rel, NaxKind::Nca, &sd, &[4u8; 32]);
        // Store it split in two chunk files, as FAT32 requires for large files.
        let cut = 20_000;
        std::fs::write(folder.join(&name).join("00"), &nca[..cut]).unwrap();
        std::fs::write(folder.join(&name).join("01"), &nca[cut..]).unwrap();
        let saves = list_saves(&nintendo, &sd).unwrap();
        let content = list_registered(&nintendo, &sd).unwrap();
        let validity: Vec<(String, bool)> = saves
            .iter()
            .map(|s| (s.name.clone(), s.header_valid))
            .collect();
        let found = (
            content.len(),
            content[0].split,
            content[0].header_valid,
            content[0].content_size,
        );
        let plain = read_save(&nintendo, "8000000000000124", &sd).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            validity,
            vec![
                ("8000000000000099".to_string(), false),
                ("8000000000000124".to_string(), true)
            ]
        );
        assert_eq!(found, (1, true, true, Some(20_000)));
        assert_eq!(plain.unwrap(), vec![7u8; 5000]);
    }
}
