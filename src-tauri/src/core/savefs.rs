// ./src-tauri/src/core/savefs.rs
//! Switch save container (`DISF`) reader and committer, for system saves such as the content
//! meta database (`/save/8000000000000120`).
//! Operational Notes: the container is a stack: remap -> duplex (A/B copies selected by bitmaps) ->
//! journal (virtual to physical block map) -> IVFC hash tree -> allocation-table file system, with a
//! hashed and CMAC-signed header stored twice. This module reads that stack, verifies every hash and
//! the header signature, and can replace the content of a single-block file the way Horizon does
//! (create the new file, then delete the old one), producing a complete new container. It works
//! on byte buffers only: it never opens a device or card, and writing the result anywhere is the
//! caller's decision. The layout was derived from, and is validated byte for byte against, a real
//! save before and after a firmware update; hactool (ISC) documents the read side.
use aes::cipher::BlockCipherEncrypt;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

mod edit;
pub use edit::{EditOp, SaveEdit, apply_ops};

const BLOCK: usize = 0x4000;
const ENTRY: usize = 0x60;
const HEADER_SIZE: usize = 0x4000;

fn le32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().expect("4 bytes"))
}
fn le64(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().expect("8 bytes"))
}
fn put32(d: &mut [u8], at: usize, value: u32) {
    d[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn put64(d: &mut [u8], at: usize, value: u64) {
    d[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// Bit `index` of a bitmap stored as little-endian u32 words, most significant bit first.
fn get_bit(bitmap: &[u8], index: usize) -> bool {
    le32(bitmap, (index / 32) * 4) >> (31 - (index % 32)) & 1 == 1
}

fn set_bit(bitmap: &mut [u8], index: usize, value: bool) {
    let at = (index / 32) * 4;
    let mask = 1u32 << (31 - (index % 32));
    let word = le32(bitmap, at);
    put32(bitmap, at, if value { word | mask } else { word & !mask });
}

// ------------------------------------------------------------------ crypto helpers

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|b| b ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(block.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// AES-128-CMAC (RFC 4493).
pub fn aes_cmac(key: &[u8; 16], data: &[u8]) -> [u8; 16] {
    let cipher = crate::core::utils::aes128(key);
    let encrypt = |block: [u8; 16]| -> [u8; 16] {
        let mut b = aes::cipher::Array::from(block);
        cipher.encrypt_block(&mut b);
        b.into()
    };
    let double = |value: [u8; 16]| -> [u8; 16] {
        let mut out = [0u8; 16];
        let mut carry = 0u8;
        for i in (0..16).rev() {
            out[i] = (value[i] << 1) | carry;
            carry = value[i] >> 7;
        }
        if value[0] & 0x80 != 0 {
            out[15] ^= 0x87;
        }
        out
    };
    let k1 = double(encrypt([0u8; 16]));
    let k2 = double(k1);
    let blocks = data.len().div_ceil(16).max(1);
    let complete = !data.is_empty() && data.len().is_multiple_of(16);
    let mut state = [0u8; 16];
    for index in 0..blocks - 1 {
        for i in 0..16 {
            state[i] ^= data[index * 16 + i];
        }
        state = encrypt(state);
    }
    let rest = &data[(blocks - 1) * 16..];
    let mut last = [0u8; 16];
    if complete {
        last.copy_from_slice(rest);
        for i in 0..16 {
            last[i] ^= k1[i];
        }
    } else {
        last[..rest.len()].copy_from_slice(rest);
        last[rest.len()] = 0x80;
        for i in 0..16 {
            last[i] ^= k2[i];
        }
    }
    for i in 0..16 {
        state[i] ^= last[i];
    }
    encrypt(state)
}

// ------------------------------------------------------------------ container structure

const LAYOUT_BASE: usize = 0x128;
// Indexes into the u64 layout array that starts at 0x128 of the header.
const FILE_MAP_ENTRY_OFFSET: usize = 0;
const META_MAP_ENTRY_OFFSET: usize = 2;
const FILE_MAP_DATA_OFFSET: usize = 4;
const DUPLEX_L1_OFFSET_A: usize = 6;
const DUPLEX_L1_OFFSET_B: usize = 7;
const DUPLEX_L1_SIZE: usize = 8;
const DUPLEX_DATA_OFFSET_A: usize = 9;
const DUPLEX_DATA_OFFSET_B: usize = 10;
const DUPLEX_DATA_SIZE: usize = 11;
const JOURNAL_DATA_OFFSET: usize = 12;
const DUPLEX_MASTER_OFFSET_A: usize = 16;
const DUPLEX_MASTER_OFFSET_B: usize = 17;
const DUPLEX_MASTER_SIZE: usize = 18;
const IVFC_MASTER_HASH_A: usize = 19;
const IVFC_MASTER_HASH_B: usize = 20;
const JOURNAL_MAP_OFFSET: usize = 22;
const JOURNAL_MAP_SIZE: usize = 23;
const JOURNAL_FREE_OFFSET: usize = 28;
const JOURNAL_FREE_SIZE: usize = 29;
const FAT_OFFSET: usize = 36;
const FAT_SIZE: usize = 37;
const DUPLEX_INDEX: usize = 38;

const SALT_LABELS: [&str; 4] = [
    "HierarchicalIntegrityVerificationStorage::Master",
    "HierarchicalIntegrityVerificationStorage::L1",
    "HierarchicalIntegrityVerificationStorage::L2",
    "HierarchicalIntegrityVerificationStorage::L3",
];

struct Remap {
    entries: Vec<(u64, u64, u64)>,
}

impl Remap {
    fn parse(header: &[u8], table: &[u8]) -> Result<Self> {
        if &header[..4] != b"RMAP" {
            bail!("Remap header is missing");
        }
        let count = le32(header, 8) as usize;
        if count * 0x20 > table.len() {
            bail!("Remap table is truncated");
        }
        let entries = (0..count)
            .map(|i| {
                (
                    le64(table, i * 0x20),
                    le64(table, i * 0x20 + 8),
                    le64(table, i * 0x20 + 16),
                )
            })
            .collect();
        Ok(Self { entries })
    }

    /// Physical offset and bytes left in the entry for a virtual offset.
    fn map(&self, voff: u64) -> Result<(u64, u64)> {
        self.entries
            .iter()
            .find(|(v, _, size)| *v <= voff && voff < v + size)
            .map(|(v, p, size)| (p + (voff - v), v + size - voff))
            .ok_or_else(|| anyhow!("remap offset {voff:#x} is out of range"))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LevelReport {
    pub level: usize,
    pub blocks: usize,
    pub valid: usize,
    /// Every block whose stored hash does not match, allocated or not (the strict figure).
    pub invalid: usize,
    /// The part of `invalid` that is in use. Blocks that are free in the allocation table keep
    /// stale hashes from earlier use and are not checked by the console, so only this figure
    /// says whether the save is intact.
    pub invalid_allocated: usize,
    pub empty: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub header_hash_ok: bool,
    /// None when no `save_mac_key` was supplied.
    pub header_cmac_ok: Option<bool>,
    pub header_copies_equal: bool,
    /// Version 0x50000 saves hash their allocation table separately; None for older saves.
    pub fat_hash_ok: Option<bool>,
    pub levels: Vec<LevelReport>,
}

impl VerifyReport {
    /// The save is intact: header, signature, FAT tree and every hash of every block in use.
    pub fn all_ok(&self) -> bool {
        self.header_hash_ok
            && self.header_cmac_ok != Some(false)
            && self.header_copies_equal
            && self.fat_hash_ok != Some(false)
            && self.levels.iter().all(|level| level.invalid_allocated == 0)
    }

    /// Like `all_ok`, but also demands that blocks which are free (and carry stale hashes) hash
    /// correctly. Real saves usually fail this.
    pub fn all_ok_strict(&self) -> bool {
        self.all_ok() && self.levels.iter().all(|level| level.invalid == 0)
    }
}

/// A parsed container: raw bytes plus decoded layers.
pub struct SaveContainer {
    data: Vec<u8>,
    layout: [u64; 39],
    block_power_l1: u32,
    block_power_data: u32,
    levels: [(u64, u64, u64); 4], // (logical offset, size, block size)
    salt_source: [u8; 32],
    journal_blocks: usize,
    fat_header: [u8; 0x30],
    /// (offset, size) of the FAT inside the meta storage for version 0x50000 saves, which keep it
    /// under a separate integrity tree; None for older saves (the layout fields locate it).
    fat_level: Option<(u64, u64)>,
    main: Remap,
    meta: Remap,
}

struct Duplex {
    master_bits: Vec<u8>,
    l1: [Vec<u8>; 2],
    l1_active: usize,
    active_bits: Vec<bool>,
    copies: [Vec<u8>; 2],
    block: usize,
}

impl SaveContainer {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        if data.len() < HEADER_SIZE * 2 || &data[0x100..0x104] != b"DISF" {
            bail!("Not a DISF save container");
        }
        if &data[0x300..0x304] != b"DPFS"
            || &data[0x344..0x348] != b"IVFC"
            || &data[0x408..0x40c] != b"JNGL"
            || &data[0x608..0x60c] != b"SAVE"
        {
            bail!("Save header is corrupt");
        }
        let fat_level = if le32(&data, 0x104) >= 0x50000 {
            // The FAT has its own IVFC header (0xAD8); its third level is the table itself.
            if &data[0xad8..0xadc] != b"IVFC" {
                bail!(
                    "Save version {:#x} has no FAT hash tree header",
                    le32(&data, 0x104)
                );
            }
            let at = 0xad8 + 0x10 + 2 * 0x18;
            Some((le64(&data, at), le64(&data, at + 8)))
        } else {
            None
        };
        let mut layout = [0u64; 39];
        for (i, slot) in layout.iter_mut().enumerate() {
            *slot = le64(&data, LAYOUT_BASE + i * 8);
        }
        let levels_at = 0x344 + 0x10;
        let mut levels = [(0u64, 0u64, 0u64); 4];
        for (i, level) in levels.iter_mut().enumerate() {
            let at = levels_at + i * 0x18;
            *level = (
                le64(&data, at),
                le64(&data, at + 8),
                1u64 << le32(&data, at + 16),
            );
        }
        let salt_at = levels_at + 6 * 0x18;
        let mut salt_source = [0u8; 32];
        salt_source.copy_from_slice(&data[salt_at..salt_at + 32]);
        let entry_table = |offset: u64| -> Result<&[u8]> {
            data.get(offset as usize..offset as usize + 0x400)
                .ok_or_else(|| anyhow!("remap entry table is outside the file"))
        };
        let main = Remap::parse(
            &data[0x650..0x690],
            entry_table(layout[FILE_MAP_ENTRY_OFFSET])?,
        )?;
        let meta = Remap::parse(
            &data[0x690..0x6d0],
            entry_table(layout[META_MAP_ENTRY_OFFSET])?,
        )?;
        let mut fat_header = [0u8; 0x30];
        fat_header.copy_from_slice(&data[0x620..0x650]);
        let journal_block = le64(&data, 0x410 + 16) as usize;
        if journal_block != BLOCK || le64(&fat_header, 0) as usize != BLOCK {
            bail!("Only 0x4000-byte save blocks are supported");
        }
        Ok(Self {
            block_power_l1: le32(&data, 0x308 + 20 + 16),
            block_power_data: le32(&data, 0x308 + 40 + 16),
            levels,
            salt_source,
            journal_blocks: le32(&data, 0x428 + 4) as usize,
            fat_header,
            fat_level,
            main,
            meta,
            layout,
            data,
        })
    }

    fn main_phys(&self, voff: u64) -> Result<(usize, usize)> {
        let (physical, left) = self.main.map(voff)?;
        Ok((
            (self.layout[FILE_MAP_DATA_OFFSET] + physical) as usize,
            left as usize,
        ))
    }

    fn main_read(&self, mut voff: u64, mut count: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(count);
        while count > 0 {
            let (at, left) = self.main_phys(voff)?;
            let take = count.min(left);
            let slice = self
                .data
                .get(at..at + take)
                .ok_or_else(|| anyhow!("save is truncated at {at:#x}"))?;
            out.extend_from_slice(slice);
            voff += take as u64;
            count -= take;
        }
        Ok(out)
    }

    fn duplex(&self) -> Result<Duplex> {
        let index = self.layout[DUPLEX_INDEX] as usize;
        let master_at = self.layout[if index == 1 {
            DUPLEX_MASTER_OFFSET_B
        } else {
            DUPLEX_MASTER_OFFSET_A
        }] as usize;
        let master_len = self.layout[DUPLEX_MASTER_SIZE] as usize;
        let master_bits = self.data[master_at..master_at + master_len].to_vec();
        let l1_size = self.layout[DUPLEX_L1_SIZE] as usize;
        let l1 = [
            self.main_read(self.layout[DUPLEX_L1_OFFSET_A], l1_size)?,
            self.main_read(self.layout[DUPLEX_L1_OFFSET_B], l1_size)?,
        ];
        let l1_block = 1usize << self.block_power_l1;
        let mut resolved = Vec::with_capacity(l1_size);
        for block in 0..l1_size / l1_block {
            let copy = usize::from(get_bit(&master_bits, block));
            resolved.extend_from_slice(&l1[copy][block * l1_block..(block + 1) * l1_block]);
        }
        let data_size = self.layout[DUPLEX_DATA_SIZE] as usize;
        let block = 1usize << self.block_power_data;
        let active_bits = (0..data_size / block)
            .map(|i| get_bit(&resolved, i))
            .collect();
        // The A/B selection of the L1 bitmap itself is its master bit 0 (a single L1 block).
        let l1_active = usize::from(get_bit(&master_bits, 0));
        Ok(Duplex {
            master_bits,
            l1,
            l1_active,
            active_bits,
            copies: [
                self.main_read(self.layout[DUPLEX_DATA_OFFSET_A], data_size)?,
                self.main_read(self.layout[DUPLEX_DATA_OFFSET_B], data_size)?,
            ],
            block,
        })
    }

    /// The meta storage (journal map, bitmaps, hash levels, FAT) with the active duplex copy of
    /// every block resolved.
    fn duplex_resolved(&self, duplex: &Duplex) -> Vec<u8> {
        let mut out = Vec::with_capacity(duplex.copies[0].len());
        for (block, active) in duplex.active_bits.iter().enumerate() {
            let copy = usize::from(*active);
            out.extend_from_slice(
                &duplex.copies[copy][block * duplex.block..(block + 1) * duplex.block],
            );
        }
        out
    }

    fn meta_read(&self, meta: &[u8], mut voff: u64, mut count: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(count);
        while count > 0 {
            let (p, left) = self.meta.map(voff)?;
            let take = count.min(left as usize);
            out.extend_from_slice(
                meta.get(p as usize..p as usize + take)
                    .ok_or_else(|| anyhow!("meta offset {p:#x} is out of range"))?,
            );
            voff += take as u64;
            count -= take;
        }
        Ok(out)
    }

    fn meta_write(&self, meta: &mut [u8], mut voff: u64, data: &[u8]) -> Result<()> {
        let mut rest = data;
        while !rest.is_empty() {
            let (p, left) = self.meta.map(voff)?;
            let take = rest.len().min(left as usize);
            meta.get_mut(p as usize..p as usize + take)
                .ok_or_else(|| anyhow!("meta offset {p:#x} is out of range"))?
                .copy_from_slice(&rest[..take]);
            voff += take as u64;
            rest = &rest[take..];
        }
        Ok(())
    }

    fn journal_map(&self, meta: &[u8]) -> Result<Vec<u32>> {
        let raw = self.meta_read(
            meta,
            self.layout[JOURNAL_MAP_OFFSET],
            self.layout[JOURNAL_MAP_SIZE] as usize,
        )?;
        Ok((0..self.journal_blocks)
            .map(|i| le32(&raw, i * 8) & 0x7fff_ffff)
            .collect())
    }

    fn journal_read_block(&self, map: &[u32], block: usize) -> Result<Vec<u8>> {
        let physical = *map
            .get(block)
            .ok_or_else(|| anyhow!("virtual block {block} is out of range"))?
            as u64;
        self.main_read(
            self.layout[JOURNAL_DATA_OFFSET] + physical * BLOCK as u64,
            BLOCK,
        )
    }

    fn salt(&self, level: usize) -> [u8; 32] {
        hmac_sha256(SALT_LABELS[level].as_bytes(), &self.salt_source)
    }

    fn block_hash(&self, level: usize, block: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(self.salt(level));
        hasher.update(block);
        let mut hash: [u8; 32] = hasher.finalize().into();
        hash[31] |= 0x80;
        hash
    }

    /// Reads from IVFC level `level` (0..=3; 3 is the journal-backed data).
    fn level_read(
        &self,
        meta: &[u8],
        map: &[u32],
        level: usize,
        offset: usize,
        count: usize,
    ) -> Result<Vec<u8>> {
        let (base, _, _) = self.levels[level];
        if level < 3 {
            return self.meta_read(meta, base + offset as u64, count);
        }
        let mut out = Vec::with_capacity(count);
        let mut at = base as usize + offset;
        let mut left = count;
        while left > 0 {
            let (block, within) = (at / BLOCK, at % BLOCK);
            let take = left.min(BLOCK - within);
            out.extend_from_slice(&self.journal_read_block(map, block)?[within..within + take]);
            at += take;
            left -= take;
        }
        Ok(out)
    }

    /// Verifies the header hash, the header signature (when `mac_key` is given), both header
    /// copies and every block of every IVFC level.
    pub fn verify(&self, mac_key: Option<&[u8; 16]>) -> Result<VerifyReport> {
        let header_hash_ok =
            Sha256::digest(&self.data[0x300..0x300 + 0x3d00])[..] == self.data[0x108..0x128];
        let header_cmac_ok =
            mac_key.map(|key| aes_cmac(key, &self.data[0x100..0x300])[..] == self.data[..16]);
        let duplex = self.duplex()?;
        let meta = self.duplex_resolved(&duplex);
        let map = self.journal_map(&meta)?;
        let master = &self.data[self.layout[IVFC_MASTER_HASH_A] as usize..][..32];
        // Data blocks that are free in the allocation table keep stale hashes.
        let free = Tables::load(self, &meta, &map)
            .and_then(|fs| fs.free_blocks())
            .unwrap_or_default();
        let mut levels = Vec::new();
        for level in 0..4 {
            let (_, size, block) = self.levels[level];
            let (size, block) = (size as usize, block as usize);
            let blocks = size.div_ceil(block);
            let (mut valid, mut invalid, mut empty, mut invalid_allocated) = (0, 0, 0, 0);
            for index in 0..blocks {
                let take = block.min(size - index * block);
                let mut content = self.level_read(&meta, &map, level, index * block, take)?;
                content.resize(block, 0);
                let stored = if level == 0 {
                    master[index * 32..index * 32 + 32].to_vec()
                } else {
                    self.level_read(&meta, &map, level - 1, index * 32, 32)?
                };
                if stored.iter().all(|b| *b == 0) {
                    empty += 1;
                } else if stored[..] == self.block_hash(level, &content) {
                    valid += 1;
                } else {
                    invalid += 1;
                    if level < 3 || !free.contains(&index) {
                        invalid_allocated += 1;
                    }
                }
            }
            levels.push(LevelReport {
                level,
                blocks,
                valid,
                invalid,
                invalid_allocated,
                empty,
            });
        }
        let fat_hash_ok = if self.fat_level.is_some() {
            Some(self.verify_fat_tree(&meta)?)
        } else {
            None
        };
        Ok(VerifyReport {
            header_hash_ok,
            header_cmac_ok,
            header_copies_equal: self.data[..HEADER_SIZE]
                == self.data[HEADER_SIZE..HEADER_SIZE * 2],
            fat_hash_ok,
            levels,
        })
    }

    // -------------------------------------------------------------- file system (single block files)

    /// Reads a file of at most one block. Paths look like `/meta/imkvdb.arc`.
    pub fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        let duplex = self.duplex()?;
        let meta = self.duplex_resolved(&duplex);
        let map = self.journal_map(&meta)?;
        let fs = Tables::load(self, &meta, &map)?;
        let (index, _) = fs.locate(path)?;
        let entry = fs.file_entry(index);
        if entry.length == 0 {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(entry.length as usize);
        for block in fs.chain(entry.start_block as usize)? {
            if out.len() >= entry.length as usize {
                break;
            }
            out.extend_from_slice(&self.journal_read_block(&map, block)?);
        }
        if out.len() < entry.length as usize {
            bail!("{path}: the allocation chain is shorter than the file size");
        }
        out.truncate(entry.length as usize);
        Ok(out)
    }

    /// Every file in the save as (path, length), in directory order. Read-only.
    pub fn list_files(&self) -> Result<Vec<(String, u64)>> {
        let duplex = self.duplex()?;
        let meta = self.duplex_resolved(&duplex);
        let map = self.journal_map(&meta)?;
        let fs = Tables::load(self, &meta, &map)?;
        let directories = Tables::used(&fs.directories);
        let path_of = |mut directory: usize| -> String {
            let mut parts = Vec::new();
            for _ in 0..64 {
                let name = Tables::name(&fs.directories, directory);
                let parent = le32(&fs.directories, directory * ENTRY) as usize;
                if parent == 0 && name.is_empty() {
                    break;
                }
                parts.push(String::from_utf8_lossy(name).to_string());
                if !directories.contains(&parent) {
                    break;
                }
                directory = parent;
            }
            parts.reverse();
            format!("/{}", parts.join("/"))
        };
        let mut out = Vec::new();
        for index in Tables::used(&fs.files) {
            let entry = fs.file_entry(index);
            let dir = path_of(le32(&fs.files, index * ENTRY) as usize);
            let name = String::from_utf8_lossy(Tables::name(&fs.files, index)).to_string();
            let path = if dir == "/" {
                format!("/{name}")
            } else {
                format!("{dir}/{name}")
            };
            out.push((path, entry.length));
        }
        Ok(out)
    }

    /// Returns a complete new container in which `path` holds `content`, using Horizon's
    /// sequence: create the new file, then delete the old one, then commit.
    /// `timestamp` is stored in the save's extra data; the commit id is derived from the new
    /// master hash, so the same input always yields the same output.
    pub fn replace_file(
        &self,
        path: &str,
        content: &[u8],
        mac_key: &[u8; 16],
        timestamp: u32,
    ) -> Result<Vec<u8>> {
        if self.fat_level.is_some() {
            bail!(
                "version 0x50000 saves are read-only for now (their FAT has a separate hash tree)"
            );
        }
        if content.len() > BLOCK {
            bail!(
                "{path}: the new content ({} bytes) needs more than one block",
                content.len()
            );
        }
        let duplex = self.duplex()?;
        let mut meta = self.duplex_resolved(&duplex);
        let map = self.journal_map(&meta)?;
        let mut fs = Tables::load(self, &meta, &map)?;
        let (blocks, order) = fs.replace(path, content)?;
        self.commit(
            duplex, &mut meta, map, blocks, &order, &fs.fat, mac_key, timestamp,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn commit(
        &self,
        duplex: Duplex,
        meta: &mut [u8],
        mut map: Vec<u32>,
        blocks: BTreeMap<usize, Vec<u8>>,
        order: &[usize],
        fat: &[u8],
        mac_key: &[u8; 16],
        timestamp: u32,
    ) -> Result<Vec<u8>> {
        let mut out = self.data.clone();
        let layout = &self.layout;
        // Journal: every written virtual block moves to the lowest free physical block.
        let mut free = self.meta_read(
            meta,
            layout[JOURNAL_FREE_OFFSET],
            layout[JOURNAL_FREE_SIZE] as usize,
        )?;
        let mut raw_map = self.meta_read(
            meta,
            layout[JOURNAL_MAP_OFFSET],
            layout[JOURNAL_MAP_SIZE] as usize,
        )?;
        let mut released = Vec::new();
        for &virtual_block in order {
            let physical = (0..free.len() * 8)
                .find(|i| get_bit(&free, *i))
                .ok_or_else(|| anyhow!("the save has no free journal block"))?;
            set_bit(&mut free, physical, false);
            released.push(map[virtual_block] as usize);
            put32(
                &mut raw_map,
                virtual_block * 8,
                physical as u32 | 0x8000_0000,
            );
            let (at, _) =
                self.main_phys(layout[JOURNAL_DATA_OFFSET] + (physical * BLOCK) as u64)?;
            out[at..at + BLOCK].copy_from_slice(&blocks[&virtual_block]);
            map[virtual_block] = physical as u32;
        }
        for old in released {
            set_bit(&mut free, old, true);
        }
        self.meta_write(meta, layout[JOURNAL_FREE_OFFSET], &free)?;
        self.meta_write(meta, layout[JOURNAL_MAP_OFFSET], &raw_map)?;
        self.meta_write(meta, layout[FAT_OFFSET], fat)?;
        // IVFC: hashes of the written data blocks, then each level into the one above.
        let (l3_offset, l3_size, _) = self.levels[2];
        let mut l3 = self.meta_read(meta, l3_offset, l3_size as usize)?;
        for (&virtual_block, content) in &blocks {
            l3[virtual_block * 32..virtual_block * 32 + 32]
                .copy_from_slice(&self.block_hash(3, content));
        }
        self.meta_write(meta, l3_offset, &l3)?;
        for level in [2usize, 1] {
            let (offset, size, block) = self.levels[level];
            let mut content = self.meta_read(meta, offset, size as usize)?;
            content.resize(block as usize, 0);
            let (above_offset, above_size, _) = self.levels[level - 1];
            let mut above = self.meta_read(meta, above_offset, above_size as usize)?;
            above[..32].copy_from_slice(&self.block_hash(level, &content));
            self.meta_write(meta, above_offset, &above)?;
        }
        let (top_offset, top_size, top_block) = self.levels[0];
        let mut top = self.meta_read(meta, top_offset, top_size as usize)?;
        top.resize(top_block as usize, 0);
        let new_master = self.block_hash(0, &top);
        // Duplex: write the new meta storage into the standby copies, then flip.
        for (block, active) in duplex.active_bits.iter().enumerate() {
            let standby = usize::from(!*active);
            let copy_offset = layout[if standby == 1 {
                DUPLEX_DATA_OFFSET_B
            } else {
                DUPLEX_DATA_OFFSET_A
            }];
            let (at, _) = self.main_phys(copy_offset + (block * duplex.block) as u64)?;
            out[at..at + duplex.block]
                .copy_from_slice(&meta[block * duplex.block..(block + 1) * duplex.block]);
        }
        let mut new_l1 = duplex.l1[1 - duplex.l1_active].clone();
        for (block, active) in duplex.active_bits.iter().enumerate() {
            set_bit(&mut new_l1, block, !*active);
        }
        let l1_offset = layout[if duplex.l1_active == 0 {
            DUPLEX_L1_OFFSET_B
        } else {
            DUPLEX_L1_OFFSET_A
        }];
        let (at, _) = self.main_phys(l1_offset)?;
        out[at..at + new_l1.len()].copy_from_slice(&new_l1);
        let index = layout[DUPLEX_INDEX] as usize;
        let new_index = 1 - index;
        let mut master_bits = duplex.master_bits.clone();
        let flipped = !get_bit(&master_bits, 0);
        set_bit(&mut master_bits, 0, flipped);
        let master_at = layout[if new_index == 1 {
            DUPLEX_MASTER_OFFSET_B
        } else {
            DUPLEX_MASTER_OFFSET_A
        }] as usize;
        out[master_at..master_at + master_bits.len()].copy_from_slice(&master_bits);
        put64(&mut out, LAYOUT_BASE + DUPLEX_INDEX * 8, new_index as u64);
        // Header: previous master hash kept in B, extra data rotated, new commit written.
        let (hash_a, hash_b) = (
            layout[IVFC_MASTER_HASH_A] as usize,
            layout[IVFC_MASTER_HASH_B] as usize,
        );
        let previous = self.data[hash_a..hash_a + 32].to_vec();
        out[hash_b..hash_b + 32].copy_from_slice(&previous);
        out[hash_a..hash_a + 32].copy_from_slice(&new_master);
        let current_extra = self.data[0x6d8..0x748].to_vec();
        out[0x8d8..0x948].copy_from_slice(&current_extra);
        put32(&mut out, 0x6d8 + 0x48, timestamp);
        let mut seed = Sha256::new();
        seed.update(&self.data[0x6d8 + 0x68..0x6d8 + 0x70]);
        seed.update(new_master);
        out[0x6d8 + 0x68..0x6d8 + 0x70].copy_from_slice(&seed.finalize()[..8]);
        let header_hash = Sha256::digest(&out[0x300..0x300 + 0x3d00]);
        out[0x108..0x128].copy_from_slice(&header_hash);
        let cmac = aes_cmac(mac_key, &out[0x100..0x300]);
        out[..16].copy_from_slice(&cmac);
        let (first, second) = out.split_at_mut(HEADER_SIZE);
        second[..HEADER_SIZE].copy_from_slice(first);
        Ok(out)
    }
}

// ------------------------------------------------------------------ allocation table and tables

/// Virtual blocks to write (by index) and the order in which they are journaled.
type WrittenBlocks = (BTreeMap<usize, Vec<u8>>, Vec<usize>);

struct FileEntry {
    sibling: u32,
    start_block: u32,
    length: u64,
    next: u32,
}

struct Tables {
    fat: Vec<u8>,
    directories: Vec<u8>,
    files: Vec<u8>,
    directory_block: usize,
    file_block: usize,
    directory_blocks: usize,
    file_blocks: usize,
}

impl Tables {
    fn load(save: &SaveContainer, meta: &[u8], map: &[u32]) -> Result<Self> {
        let directory_block = le32(&save.fat_header, 0x28) as usize;
        let file_block = le32(&save.fat_header, 0x2c) as usize;
        let (fat_offset, fat_size) = save
            .fat_level
            .unwrap_or((save.layout[FAT_OFFSET], save.layout[FAT_SIZE]));
        let mut tables = Self {
            fat: save.meta_read(meta, fat_offset, fat_size as usize)?,
            directories: Vec::new(),
            files: Vec::new(),
            directory_block,
            file_block,
            directory_blocks: 0,
            file_blocks: 0,
        };
        // Large saves keep their directory and file tables in several blocks.
        for (start, is_directory) in [(directory_block, true), (file_block, false)] {
            let chain = tables.chain(start)?;
            let mut data = Vec::with_capacity(chain.len() * BLOCK);
            for block in &chain {
                data.extend_from_slice(&save.journal_read_block(map, *block)?);
            }
            if is_directory {
                tables.directories = data;
                tables.directory_blocks = chain.len();
            } else {
                tables.files = data;
                tables.file_blocks = chain.len();
            }
        }
        Ok(tables)
    }

    fn name(table: &[u8], index: usize) -> &[u8] {
        let raw = &table[index * ENTRY + 4..index * ENTRY + 0x44];
        let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        &raw[..end]
    }

    fn file_entry(&self, index: usize) -> FileEntry {
        let at = index * ENTRY;
        FileEntry {
            sibling: le32(&self.files, at + 0x44),
            start_block: le32(&self.files, at + 0x48),
            length: le64(&self.files, at + 0x4c),
            next: le32(&self.files, at + 0x5c),
        }
    }

    /// Entries of the used list of a table, in list order.
    fn used(table: &[u8]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut index = le32(table, ENTRY + 0x5c) as usize;
        while index != 0 && out.len() < table.len() / ENTRY {
            out.push(index);
            index = le32(table, index * ENTRY + 0x5c) as usize;
        }
        out
    }

    /// Returns (file entry index, directory index) for a path.
    fn locate(&self, path: &str) -> Result<(usize, usize)> {
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let (file_name, directories) = parts.split_last().ok_or_else(|| anyhow!("empty path"))?;
        let used = Self::used(&self.directories);
        let mut current = used
            .iter()
            .copied()
            .find(|i| {
                le32(&self.directories, i * ENTRY) == 0
                    && Self::name(&self.directories, *i).is_empty()
            })
            .ok_or_else(|| anyhow!("root directory not found"))?;
        for part in directories {
            current = used
                .iter()
                .copied()
                .find(|i| {
                    le32(&self.directories, i * ENTRY) as usize == current
                        && Self::name(&self.directories, *i) == part.as_bytes()
                })
                .ok_or_else(|| anyhow!("directory {part} not found"))?;
        }
        let file = Self::used(&self.files)
            .into_iter()
            .find(|i| {
                le32(&self.files, i * ENTRY) as usize == current
                    && Self::name(&self.files, *i) == file_name.as_bytes()
            })
            .ok_or_else(|| anyhow!("file {path} not found"))?;
        Ok((file, current))
    }

    /// The blocks of a file in order. A node whose next field has the high bit set starts a
    /// range: the following entry's next field is the entry index where the range ends.
    fn chain(&self, start_block: usize) -> Result<Vec<usize>> {
        let mut blocks = Vec::new();
        let mut block = start_block as u32;
        let limit = self.fat.len() / 8 + 1;
        loop {
            let entry_index = block as usize + 1;
            if entry_index >= self.fat.len() / 8 || blocks.len() > limit {
                bail!("allocation chain is outside the table or loops");
            }
            let (_, next) = self.fat_entry(entry_index);
            let length = if next & 0x8000_0000 != 0 {
                let (_, end) = self.fat_entry(entry_index + 1);
                (end as usize).saturating_sub(entry_index) + 1
            } else {
                1
            };
            blocks.extend(block as usize..block as usize + length);
            let following = next & 0x7fff_ffff;
            if following == 0 {
                return Ok(blocks);
            }
            block = following - 1;
        }
    }

    fn fat_entry(&self, index: usize) -> (u32, u32) {
        (le32(&self.fat, index * 8), le32(&self.fat, index * 8 + 4))
    }

    fn set_fat(&mut self, index: usize, prev: u32, next: u32) {
        put32(&mut self.fat, index * 8, prev);
        put32(&mut self.fat, index * 8 + 4, next);
    }

    fn alloc_block(&mut self) -> Result<usize> {
        let head = (self.fat_entry(0).1 & 0x7fff_ffff) as usize;
        if head == 0 {
            bail!("the save has no free block");
        }
        let (_, next) = self.fat_entry(head);
        // A node whose next field is flagged belongs to a multi-block range: not handled.
        if next & 0x8000_0000 != 0 {
            bail!("the head of the free list is a range node (unsupported)");
        }
        let first = self.fat_entry(0).0;
        self.set_fat(0, first, next);
        if next != 0 {
            let (_, after) = self.fat_entry(next as usize);
            self.set_fat(next as usize, 0x8000_0000, after);
        }
        self.set_fat(head, 0x8000_0000, 0);
        Ok(head - 1)
    }

    fn free_block(&mut self, block: usize) {
        let entry = block + 1;
        let head = self.fat_entry(0).1 & 0x7fff_ffff;
        self.set_fat(entry, 0x8000_0000, head);
        if head != 0 {
            let (_, after) = self.fat_entry(head as usize);
            self.set_fat(head as usize, entry as u32, after);
        }
        let first = self.fat_entry(0).0;
        self.set_fat(0, first, entry as u32);
    }

    /// Horizon-style replacement; returns the written virtual blocks and the order to journal them.
    fn replace(&mut self, path: &str, content: &[u8]) -> Result<WrittenBlocks> {
        if self.directory_blocks != 1 || self.file_blocks != 1 {
            bail!(
                "this save's directory or file table spans several blocks; replacing files is not supported"
            );
        }
        let (old_index, directory) = self.locate(path)?;
        let old = self.file_entry(old_index);
        if old.length as usize > BLOCK {
            bail!("{path} spans more than one block");
        }
        // Create: take the first free file entry and the first free block.
        let new_index = le32(&self.files, 0x5c) as usize;
        if new_index == 0 {
            bail!("the file table is full");
        }
        let free_next = le32(&self.files, new_index * ENTRY + 0x5c);
        put32(&mut self.files, 0x5c, free_next);
        let block = self.alloc_block()?;
        let at = new_index * ENTRY;
        put32(&mut self.files, at, directory as u32);
        let name = Self::name(&self.files, old_index).to_vec();
        self.files[at + 4..at + 0x44].fill(0);
        self.files[at + 4..at + 4 + name.len()].copy_from_slice(&name);
        let used_head = le32(&self.files, ENTRY + 0x5c);
        put32(&mut self.files, at + 0x5c, used_head);
        put32(&mut self.files, ENTRY + 0x5c, new_index as u32);
        put32(&mut self.files, at + 0x48, block as u32);
        put64(&mut self.files, at + 0x4c, content.len() as u64);
        let first_file = le32(&self.directories, directory * ENTRY + 0x4c);
        put32(&mut self.files, at + 0x44, first_file);
        put32(
            &mut self.directories,
            directory * ENTRY + 0x4c,
            new_index as u32,
        );
        // Delete the old entry: it now follows the new one in the used list.
        put32(&mut self.files, at + 0x5c, old.next);
        if le32(&self.directories, directory * ENTRY + 0x4c) as usize == old_index {
            put32(&mut self.directories, directory * ENTRY + 0x4c, old.sibling);
        } else {
            let mut cursor = le32(&self.directories, directory * ENTRY + 0x4c) as usize;
            let mut guard = 0;
            while cursor != 0 && guard < self.files.len() / ENTRY {
                let entry = self.file_entry(cursor);
                if entry.sibling as usize == old_index {
                    put32(&mut self.files, cursor * ENTRY + 0x44, old.sibling);
                    break;
                }
                cursor = entry.sibling as usize;
                guard += 1;
            }
        }
        let free_head = le32(&self.files, 0x5c);
        put32(&mut self.files, old_index * ENTRY + 0x5c, free_head);
        put32(&mut self.files, 0x5c, old_index as u32);
        self.free_block(old.start_block as usize);
        let mut blocks = BTreeMap::new();
        let mut data = content.to_vec();
        data.resize(BLOCK, 0);
        blocks.insert(block, data);
        blocks.insert(self.directory_block, self.directories.clone());
        blocks.insert(self.file_block, self.files.clone());
        Ok((blocks, vec![block, self.directory_block, self.file_block]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex16(text: &str) -> [u8; 16] {
        hex::decode(text).unwrap().try_into().unwrap()
    }

    #[test]
    fn cmac_matches_the_rfc_4493_vectors() {
        let key = hex16("2b7e151628aed2a6abf7158809cf4f3c");
        assert_eq!(
            hex::encode(aes_cmac(&key, b"")),
            "bb1d6929e95937287fa37d129b756746"
        );
        let message = hex::decode("6bc1bee22e409f96e93d7e117393172a").unwrap();
        assert_eq!(
            hex::encode(aes_cmac(&key, &message)),
            "070a16b46b4d4144f79bdd9dd04a287c"
        );
        let longer = hex::decode(
            "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411",
        )
        .unwrap();
        assert_eq!(
            hex::encode(aes_cmac(&key, &longer)),
            "dfa66747de9ae63030ca32611497c827"
        );
    }

    #[test]
    fn hmac_sha256_matches_the_rfc_4231_vector() {
        let mac = hmac_sha256(&[0x0b; 20], b"Hi There");
        assert_eq!(
            hex::encode(mac),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn bitmaps_are_msb_first_in_little_endian_words() {
        let mut bitmap = vec![0u8; 8];
        set_bit(&mut bitmap, 0, true);
        set_bit(&mut bitmap, 33, true);
        assert_eq!(bitmap, vec![0, 0, 0, 0x80, 0, 0, 0, 0x40]);
        assert!(get_bit(&bitmap, 0) && get_bit(&bitmap, 33) && !get_bit(&bitmap, 1));
        set_bit(&mut bitmap, 0, false);
        assert!(!get_bit(&bitmap, 0));
    }

    fn tables_with_free_blocks() -> Tables {
        // entry 0 = free list head -> 4 -> 5; entry 3 is a used block
        let mut tables = Tables {
            fat: vec![0u8; 8 * 8],
            directories: vec![0u8; BLOCK],
            files: vec![0u8; BLOCK],
            directory_block: 0,
            file_block: 1,
            directory_blocks: 1,
            file_blocks: 1,
        };
        tables.set_fat(0, 0, 4);
        tables.set_fat(3, 0x8000_0000, 0);
        tables.set_fat(4, 0x8000_0000, 5);
        tables.set_fat(5, 4, 0);
        tables
    }

    #[test]
    fn allocation_takes_the_head_block_and_free_puts_one_back() {
        let mut tables = tables_with_free_blocks();
        let block = tables.alloc_block().unwrap();
        assert_eq!(block, 3, "entry 4 is block 3");
        assert_eq!(tables.fat_entry(0).1, 5);
        assert_eq!(
            tables.fat_entry(5).0,
            0x8000_0000,
            "the new head starts the list"
        );
        tables.free_block(2);
        assert_eq!(tables.fat_entry(0).1, 3);
        assert_eq!(tables.fat_entry(3), (0x8000_0000, 5));
        assert_eq!(tables.fat_entry(5).0, 3);
    }

    #[test]
    fn a_files_blocks_follow_plain_links_and_range_nodes() {
        // Plain chain: block 0 -> block 2 (entry 1 -> entry 3), then end.
        let mut tables = tables_with_free_blocks();
        tables.fat = vec![0u8; 16 * 8];
        tables.set_fat(1, 0x8000_0000, 3);
        tables.set_fat(3, 1, 0);
        assert_eq!(tables.chain(0).unwrap(), vec![0, 2]);
        // Range node: block 5 starts a range that ends at entry 9, so blocks 5..=8 belong to the file.
        tables.set_fat(6, 0x8000_0000, 0x8000_0000);
        tables.set_fat(7, 0, 9);
        assert_eq!(tables.chain(5).unwrap(), vec![5, 6, 7, 8]);
        // A chain that loops, or points outside the table, is refused instead of followed forever.
        tables.set_fat(10, 0x8000_0000, 11);
        tables.set_fat(11, 10, 10);
        assert!(tables.chain(9).is_err());
        tables.set_fat(12, 0x8000_0000, 200);
        assert!(tables.chain(11).is_err());
    }

    #[test]
    fn a_range_node_at_the_head_of_the_free_list_is_refused() {
        let mut tables = tables_with_free_blocks();
        tables.set_fat(4, 0x8000_0000, 0x8000_0000);
        assert!(tables.alloc_block().is_err());
    }

    #[test]
    fn non_save_data_is_rejected() {
        assert!(SaveContainer::parse(vec![0u8; 0x10000]).is_err());
    }

    /// Real-data check, skipped unless SWITCH_SD_MGR_TEST_SAVES points at a folder holding
    /// `before` (a save), `after` (the same save after an update) and `mac_key` (32 hex digits).
    /// Those files are private to the console, so they are never part of the repository.
    #[test]
    fn real_save_pair_round_trips_when_available() {
        let Some(dir) = std::env::var_os("SWITCH_SD_MGR_TEST_SAVES") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let before = std::fs::read(dir.join("before")).unwrap();
        let after = std::fs::read(dir.join("after")).unwrap();
        let key = hex16(std::fs::read_to_string(dir.join("mac_key")).unwrap().trim());
        let old = SaveContainer::parse(before).unwrap();
        let new = SaveContainer::parse(after.clone()).unwrap();
        assert!(old.verify(Some(&key)).unwrap().all_ok());
        assert!(new.verify(Some(&key)).unwrap().all_ok());
        assert_eq!(
            old.list_files().unwrap(),
            vec![("/meta/imkvdb.arc".to_string(), 12064)]
        );
        let content = new.read_file("/meta/imkvdb.arc").unwrap();
        let timestamp = le32(&after, 0x6d8 + 0x48);
        let rebuilt = old
            .replace_file("/meta/imkvdb.arc", &content, &key, timestamp)
            .unwrap();
        // Everything matches except the commit id, which the real console draws at random.
        let mut expected = after.clone();
        expected[0x6d8 + 0x68..0x6d8 + 0x70].copy_from_slice(&rebuilt[0x6d8 + 0x68..0x6d8 + 0x70]);
        let header_hash = Sha256::digest(&expected[0x300..0x300 + 0x3d00]);
        expected[0x108..0x128].copy_from_slice(&header_hash);
        let cmac = aes_cmac(&key, &expected[0x100..0x300]);
        expected[..16].copy_from_slice(&cmac);
        let (first, second) = expected.split_at_mut(HEADER_SIZE);
        second[..HEADER_SIZE].copy_from_slice(first);
        // The previous-commit copy at 0x948 carries the old commit id, which also differs.
        expected[0x8d8..0x948].copy_from_slice(&rebuilt[0x8d8..0x948]);
        let header_hash = Sha256::digest(&expected[0x300..0x300 + 0x3d00]);
        expected[0x108..0x128].copy_from_slice(&header_hash);
        let cmac = aes_cmac(&key, &expected[0x100..0x300]);
        expected[..16].copy_from_slice(&cmac);
        let (first, second) = expected.split_at_mut(HEADER_SIZE);
        second[..HEADER_SIZE].copy_from_slice(first);
        assert!(
            rebuilt == expected,
            "rebuilt save differs from the real one"
        );
        assert!(
            SaveContainer::parse(rebuilt)
                .unwrap()
                .verify(Some(&key))
                .unwrap()
                .all_ok()
        );
    }
}
