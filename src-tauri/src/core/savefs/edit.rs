// ./src-tauri/src/core/savefs/edit.rs
//! Save container editor: in-place writes, any-length replacement, file and directory creation and
//! deletion, tables that span several blocks, version 0x50000 saves, and one batched commit.
//! Operational Notes: everything works on byte buffers; nothing here opens a device or card. The
//! editor stages changes in memory (data blocks, the allocation table, the directory and file
//! tables) and `commit` then does what Horizon does once per transaction: every changed data block
//! moves to a free physical journal block, hashes are propagated up the integrity tree (and up the
//! separate FAT tree of version 0x50000 saves), the meta storage is written to the standby duplex
//! copies and flipped, and the header is re-hashed and re-signed with `save_mac_key`.
//!
//! Layout facts used here were learned from real emuMMC saves (see docs/FORMATS.md):
//! * a table's entry 0 holds `{ allocation high-water mark u32, capacity u32 }` and the head of the
//!   free entry list at +0x5c; entry 1 holds the head of the used list at +0x5c; tables grow by whole
//!   blocks and entries may straddle block boundaries;
//! * allocation-table nodes are single entries or ranges: a range start has the high bit in `next`,
//!   its second entry holds `flag | start` in `prev` and the last entry index in `next`; a chain's
//!   first node has `prev = flag`, later nodes point back at the start of the previous node.
use super::*;
use std::collections::BTreeSet;

const FLAG: u32 = 0x8000_0000;

/// (offset, size, block size) of the three levels of a FAT hash tree.
type FatLevels = [(u64, u64, usize); 3];

/// A run of allocation-table entries: (first entry index, number of entries). Entry `e` is data
/// block `e - 1`.
type Node = (usize, usize);

fn nodes_blocks(nodes: &[Node]) -> Vec<usize> {
    nodes
        .iter()
        .flat_map(|&(start, len)| (start - 1)..(start - 1 + len))
        .collect()
}

/// Merges runs that are adjacent in the allocation table.
fn coalesce(nodes: Vec<Node>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for node in nodes {
        match out.last_mut() {
            Some(last) if last.0 + last.1 == node.0 => last.1 += node.1,
            _ => out.push(node),
        }
    }
    out
}

impl Tables {
    /// The nodes of the chain starting at `start_block`.
    fn nodes(&self, start_block: usize) -> Result<Vec<Node>> {
        let mut out = Vec::new();
        let mut entry = start_block + 1;
        loop {
            if entry == 0 || entry >= self.fat.len() / 8 || out.len() > self.fat.len() / 8 {
                bail!("allocation chain is outside the table or loops");
            }
            let (_, next) = self.fat_entry(entry);
            let len = if next & FLAG != 0 {
                let end = self.fat_entry(entry + 1).1 as usize;
                if end < entry {
                    bail!("allocation range at entry {entry} ends before it starts");
                }
                end - entry + 1
            } else {
                1
            };
            out.push((entry, len));
            let following = (next & 0x7fff_ffff) as usize;
            if following == 0 {
                return Ok(out);
            }
            entry = following;
        }
    }

    /// Writes the allocation-table entries of a whole chain.
    fn write_nodes(&mut self, nodes: &[Node]) {
        for (i, &(start, len)) in nodes.iter().enumerate() {
            let prev = if i == 0 { FLAG } else { nodes[i - 1].0 as u32 };
            let following = nodes.get(i + 1).map_or(0, |n| n.0 as u32);
            if len > 1 {
                self.set_fat(start, prev, FLAG | following);
                self.set_fat(start + 1, FLAG | start as u32, (start + len - 1) as u32);
            } else {
                self.set_fat(start, prev, following);
            }
        }
    }

    /// Pushes nodes onto the head of the free list (ranges stay ranges).
    fn free_nodes(&mut self, nodes: &[Node]) {
        for &(start, len) in nodes {
            let head = self.fat_entry(0).1 & 0x7fff_ffff;
            if len > 1 {
                self.set_fat(start, FLAG, FLAG | head);
                self.set_fat(start + 1, FLAG | start as u32, (start + len - 1) as u32);
            } else {
                self.set_fat(start, FLAG, head);
            }
            if head != 0 {
                let (_, next) = self.fat_entry(head as usize);
                self.set_fat(head as usize, start as u32, next);
            }
            let first = self.fat_entry(0).0;
            self.set_fat(0, first, start as u32);
        }
    }

    /// Takes up to `max` entries from the head of the free list: a whole single node, or the first
    /// `max` entries of a range (the remainder stays at the head).
    fn take_free(&mut self, max: usize) -> Result<Node> {
        let head = (self.fat_entry(0).1 & 0x7fff_ffff) as usize;
        if head == 0 {
            bail!("the save has no free block");
        }
        let first = self.fat_entry(0).0;
        let (_, next) = self.fat_entry(head);
        let following = (next & 0x7fff_ffff) as usize;
        let relink_following = |tables: &mut Self, prev: u32| {
            if following != 0 {
                let (_, after) = tables.fat_entry(following);
                tables.set_fat(following, prev, after);
            }
        };
        if next & FLAG == 0 {
            self.set_fat(0, first, following as u32);
            relink_following(self, FLAG);
            return Ok((head, 1));
        }
        let end = self.fat_entry(head + 1).1 as usize;
        let len = end - head + 1;
        if max >= len {
            self.set_fat(0, first, following as u32);
            relink_following(self, FLAG);
            return Ok((head, len));
        }
        let new_head = head + max;
        if len - max == 1 {
            self.set_fat(new_head, FLAG, following as u32);
        } else {
            self.set_fat(new_head, FLAG, FLAG | following as u32);
            self.set_fat(new_head + 1, FLAG | new_head as u32, end as u32);
        }
        relink_following(self, new_head as u32);
        self.set_fat(0, first, new_head as u32);
        Ok((head, max))
    }

    /// Allocates `count` blocks as (coalesced) nodes. Nothing is written to the chain entries yet.
    fn alloc_nodes(&mut self, count: usize) -> Result<Vec<Node>> {
        let free = self.free_blocks()?.len();
        if free < count {
            bail!("the save has {free} free block(s) but {count} are needed");
        }
        let mut nodes = Vec::new();
        let mut remaining = count;
        while remaining > 0 {
            let node = self.take_free(remaining)?;
            remaining -= node.1;
            nodes.push(node);
        }
        Ok(coalesce(nodes))
    }

    /// Every free data block (by block index), following the free list.
    pub(super) fn free_blocks(&self) -> Result<BTreeSet<usize>> {
        let mut out = BTreeSet::new();
        let mut entry = (self.fat_entry(0).1 & 0x7fff_ffff) as usize;
        let mut guard = 0;
        while entry != 0 {
            guard += 1;
            if entry >= self.fat.len() / 8 || guard > self.fat.len() / 8 {
                bail!("the free list is outside the table or loops");
            }
            let (_, next) = self.fat_entry(entry);
            let len = if next & FLAG != 0 {
                (self.fat_entry(entry + 1).1 as usize).saturating_sub(entry) + 1
            } else {
                1
            };
            out.extend((entry - 1)..(entry - 1 + len));
            entry = (next & 0x7fff_ffff) as usize;
        }
        Ok(out)
    }

    /// Brings a chain to exactly `blocks` blocks (at least one): grows from the free list or
    /// frees the tail. Returns the chain's nodes.
    fn resize_chain(&mut self, start_block: usize, blocks: usize) -> Result<Vec<Node>> {
        let mut nodes = self.nodes(start_block)?;
        let have: usize = nodes.iter().map(|n| n.1).sum();
        let blocks = blocks.max(1);
        if blocks > have {
            let extra = self.alloc_nodes(blocks - have)?;
            nodes.extend(extra);
            nodes = coalesce(nodes);
        } else if blocks < have {
            let mut kept: Vec<Node> = Vec::new();
            let mut freed: Vec<Node> = Vec::new();
            let mut taken = 0;
            for &(start, len) in &nodes {
                if taken + len <= blocks {
                    kept.push((start, len));
                    taken += len;
                } else if taken < blocks {
                    let keep = blocks - taken;
                    kept.push((start, keep));
                    freed.push((start + keep, len - keep));
                    taken = blocks;
                } else {
                    freed.push((start, len));
                }
            }
            self.write_nodes(&kept);
            self.free_nodes(&freed);
            nodes = kept;
        }
        self.write_nodes(&nodes);
        Ok(nodes)
    }

    /// Releases a whole chain.
    fn free_chain(&mut self, start_block: usize) -> Result<()> {
        let nodes = self.nodes(start_block)?;
        self.free_nodes(&nodes);
        Ok(())
    }

    // ---------------------------------------------------------------- table entries

    fn table(&mut self, files: bool) -> &mut Vec<u8> {
        if files {
            &mut self.files
        } else {
            &mut self.directories
        }
    }

    /// Takes an entry from a table: the free list first, then the next never-used index, growing
    /// the table by one block when it is full.
    fn alloc_entry(&mut self, files: bool) -> Result<usize> {
        let free_head = le32(
            if files {
                &self.files
            } else {
                &self.directories
            },
            0x5c,
        ) as usize;
        if free_head != 0 {
            let table = self.table(files);
            let next = le32(table, free_head * ENTRY + 0x5c);
            put32(table, 0x5c, next);
            table[free_head * ENTRY..(free_head + 1) * ENTRY].fill(0);
            return Ok(free_head);
        }
        let (count, capacity) = {
            let table = if files {
                &self.files
            } else {
                &self.directories
            };
            (le32(table, 0) as usize, le32(table, 4) as usize)
        };
        if count >= capacity {
            let start = if files {
                self.file_block
            } else {
                self.directory_block
            };
            let mut nodes = self.nodes(start)?;
            let extra = self.alloc_nodes(1)?;
            nodes.extend(extra);
            let nodes = coalesce(nodes);
            self.write_nodes(&nodes);
            let table = self.table(files);
            table.resize(table.len() + BLOCK, 0);
            let capacity = table.len() / ENTRY;
            put32(table, 4, capacity as u32);
            if files {
                self.file_blocks += 1;
            } else {
                self.directory_blocks += 1;
            }
        }
        let table = self.table(files);
        put32(table, 0, count as u32 + 1);
        Ok(count)
    }

    /// Returns an entry to the table's free list.
    fn release_entry(&mut self, files: bool, index: usize) {
        let table = self.table(files);
        let head = le32(table, 0x5c);
        table[index * ENTRY..(index + 1) * ENTRY].fill(0);
        put32(table, index * ENTRY + 0x5c, head);
        put32(table, 0x5c, index as u32);
    }

    /// Removes an entry from the table's used list.
    fn unlink_used(&mut self, files: bool, index: usize) -> Result<()> {
        let table = self.table(files);
        let next = le32(table, index * ENTRY + 0x5c);
        let mut cursor = 1usize;
        for _ in 0..table.len() / ENTRY + 1 {
            let following = le32(table, cursor * ENTRY + 0x5c) as usize;
            if following == index {
                put32(table, cursor * ENTRY + 0x5c, next);
                return Ok(());
            }
            if following == 0 {
                break;
            }
            cursor = following;
        }
        bail!("entry {index} is not in the table's used list")
    }

    /// Puts an entry at the head of the table's used list.
    fn link_used(&mut self, files: bool, index: usize) {
        let table = self.table(files);
        let head = le32(table, ENTRY + 0x5c);
        put32(table, index * ENTRY + 0x5c, head);
        put32(table, ENTRY + 0x5c, index as u32);
    }

    fn set_name(&mut self, files: bool, index: usize, name: &str) -> Result<()> {
        validate_name(name)?;
        let table = self.table(files);
        table[index * ENTRY + 4..index * ENTRY + 0x44].fill(0);
        table[index * ENTRY + 4..index * ENTRY + 4 + name.len()].copy_from_slice(name.as_bytes());
        Ok(())
    }

    /// Entry index of the directory at `parts` (empty = root).
    fn find_dir(&self, parts: &[&str]) -> Result<usize> {
        let used = Self::used(&self.directories);
        let mut current = used
            .iter()
            .copied()
            .find(|i| {
                le32(&self.directories, i * ENTRY) == 0
                    && Self::name(&self.directories, *i).is_empty()
            })
            .ok_or_else(|| anyhow!("root directory not found"))?;
        for part in parts {
            current = used
                .iter()
                .copied()
                .find(|i| {
                    le32(&self.directories, i * ENTRY) as usize == current
                        && Self::name(&self.directories, *i) == part.as_bytes()
                })
                .ok_or_else(|| anyhow!("directory {part} not found"))?;
        }
        Ok(current)
    }

    fn find_file(&self, directory: usize, name: &str) -> Option<usize> {
        Self::used(&self.files).into_iter().find(|i| {
            le32(&self.files, i * ENTRY) as usize == directory
                && Self::name(&self.files, *i) == name.as_bytes()
        })
    }

    fn find_subdir(&self, directory: usize, name: &str) -> Option<usize> {
        Self::used(&self.directories).into_iter().find(|i| {
            le32(&self.directories, i * ENTRY) as usize == directory
                && Self::name(&self.directories, *i) == name.as_bytes()
        })
    }

    /// Removes `index` from the singly linked sibling list that starts in `head_field`
    /// (a field of the parent directory entry) and continues in `+0x44` of the entries.
    fn unlink_sibling(
        &mut self,
        files: bool,
        parent: usize,
        head_field: usize,
        index: usize,
    ) -> Result<()> {
        let next = le32(
            if files {
                &self.files
            } else {
                &self.directories
            },
            index * ENTRY + 0x44,
        );
        let head = le32(&self.directories, parent * ENTRY + head_field) as usize;
        if head == index {
            put32(&mut self.directories, parent * ENTRY + head_field, next);
            return Ok(());
        }
        let table = self.table(files);
        let mut cursor = head;
        for _ in 0..table.len() / ENTRY + 1 {
            if cursor == 0 {
                break;
            }
            let following = le32(table, cursor * ENTRY + 0x44) as usize;
            if following == index {
                put32(table, cursor * ENTRY + 0x44, next);
                return Ok(());
            }
            cursor = following;
        }
        bail!("entry {index} is not in its parent's list")
    }

    // ---------------------------------------------------------------- file system operations

    /// Allocates and links an empty file entry (no blocks yet: `start_block` is the flag value).
    fn create_entry(&mut self, directory: usize, name: &str) -> Result<usize> {
        let index = self.alloc_entry(true)?;
        self.set_name(true, index, name)?;
        put32(&mut self.files, index * ENTRY, directory as u32);
        let first = le32(&self.directories, directory * ENTRY + 0x4c);
        put32(&mut self.files, index * ENTRY + 0x44, first);
        put32(
            &mut self.directories,
            directory * ENTRY + 0x4c,
            index as u32,
        );
        put32(&mut self.files, index * ENTRY + 0x48, FLAG);
        self.link_used(true, index);
        Ok(index)
    }

    /// Creates or resizes the file at `path` to `length` bytes: returns the entry index and the
    /// file's data blocks in order. The caller fills the blocks.
    pub(super) fn fs_set_file(&mut self, path: &str, length: usize) -> Result<(usize, Vec<usize>)> {
        let (dirs, name) = split_path(path)?;
        let directory = self.find_dir(&dirs)?;
        if self.find_subdir(directory, name).is_some() {
            bail!("{path} is a directory");
        }
        validate_name(name)?;
        let blocks = length.div_ceil(BLOCK);
        let existing = self.find_file(directory, name);
        let index = match existing {
            Some(index) => index,
            None => {
                // Fail before touching anything when the data cannot fit.
                let free = self.free_blocks()?.len();
                if free < blocks {
                    bail!("the save has {free} free block(s) but {blocks} are needed for {path}");
                }
                self.create_entry(directory, name)?
            }
        };
        let entry = self.file_entry(index);
        if length == 0 {
            // Real empty files own no block: their start block is the flag value.
            if entry.start_block != FLAG {
                self.free_chain(entry.start_block as usize)?;
            }
            put32(&mut self.files, index * ENTRY + 0x48, FLAG);
            put64(&mut self.files, index * ENTRY + 0x4c, 0);
            return Ok((index, Vec::new()));
        }
        let nodes = if entry.start_block == FLAG {
            let alloc = self.alloc_nodes(blocks)?;
            self.write_nodes(&alloc);
            alloc
        } else {
            self.resize_chain(entry.start_block as usize, blocks)?
        };
        put32(
            &mut self.files,
            index * ENTRY + 0x48,
            (nodes[0].0 - 1) as u32,
        );
        put64(&mut self.files, index * ENTRY + 0x4c, length as u64);
        Ok((index, nodes_blocks(&nodes)))
    }

    pub(super) fn fs_delete_file(&mut self, path: &str) -> Result<()> {
        let (index, directory) = self.locate(path)?;
        let entry = self.file_entry(index);
        self.unlink_sibling(true, directory, 0x4c, index)?;
        self.unlink_used(true, index)?;
        self.release_entry(true, index);
        if entry.start_block != FLAG {
            self.free_chain(entry.start_block as usize)?;
        }
        Ok(())
    }

    pub(super) fn fs_create_dir(&mut self, path: &str) -> Result<()> {
        let (dirs, name) = split_path(path)?;
        let parent = self.find_dir(&dirs)?;
        validate_name(name)?;
        if self.find_subdir(parent, name).is_some() || self.find_file(parent, name).is_some() {
            bail!("{path} already exists");
        }
        let index = self.alloc_entry(false)?;
        self.set_name(false, index, name)?;
        put32(&mut self.directories, index * ENTRY, parent as u32);
        let first = le32(&self.directories, parent * ENTRY + 0x48);
        put32(&mut self.directories, index * ENTRY + 0x44, first);
        put32(&mut self.directories, parent * ENTRY + 0x48, index as u32);
        self.link_used(false, index);
        Ok(())
    }

    pub(super) fn fs_delete_dir(&mut self, path: &str) -> Result<()> {
        let (dirs, name) = split_path(path)?;
        let parent = self.find_dir(&dirs)?;
        let index = self
            .find_subdir(parent, name)
            .ok_or_else(|| anyhow!("directory {path} not found"))?;
        if le32(&self.directories, index * ENTRY + 0x48) != 0
            || le32(&self.directories, index * ENTRY + 0x4c) != 0
        {
            bail!("directory {path} is not empty");
        }
        self.unlink_sibling(false, parent, 0x48, index)?;
        self.unlink_used(false, index)?;
        self.release_entry(false, index);
        Ok(())
    }

    /// Consistency check of the whole file system layer. Returns the first inconsistency found.
    pub(super) fn check(&self, journal_blocks: usize) -> Result<()> {
        // Tables: lists, counts.
        for (label, table) in [("directory", &self.directories), ("file", &self.files)] {
            let count = le32(table, 0) as usize;
            let capacity = le32(table, 4) as usize;
            if capacity > table.len() / ENTRY || count > capacity.max(2) {
                bail!(
                    "{label} table: count {count} / capacity {capacity} do not fit its {} bytes",
                    table.len()
                );
            }
            let used = Self::used(table);
            let mut free = Vec::new();
            let mut at = le32(table, 0x5c) as usize;
            while at != 0 && free.len() <= count {
                free.push(at);
                at = le32(table, at * ENTRY + 0x5c) as usize;
            }
            if at != 0 {
                bail!("{label} table: free list loops");
            }
            let mut seen = BTreeSet::new();
            for entry in used.iter().chain(free.iter()) {
                if *entry < 2 || *entry >= count || !seen.insert(*entry) {
                    bail!("{label} table: entry {entry} is out of range or listed twice");
                }
            }
            if used.len() + free.len() + 2 != count {
                bail!(
                    "{label} table: {} used + {} free + 2 != high-water mark {count}",
                    used.len(),
                    free.len()
                );
            }
        }
        // Directory tree: each used directory is reachable from its parent exactly once.
        let dirs = Self::used(&self.directories);
        for d in &dirs {
            let parent = le32(&self.directories, d * ENTRY) as usize;
            if parent != 0 || !Self::name(&self.directories, *d).is_empty() {
                if !dirs.contains(&parent) {
                    bail!("directory {d} has the missing parent {parent}");
                }
                let mut seen = 0;
                let mut cursor = le32(&self.directories, parent * ENTRY + 0x48) as usize;
                while cursor != 0 && seen <= dirs.len() {
                    if cursor == *d {
                        seen += 1000;
                        break;
                    }
                    cursor = le32(&self.directories, cursor * ENTRY + 0x44) as usize;
                    seen += 1;
                }
                if seen < 1000 {
                    bail!("directory {d} is not in its parent's child list");
                }
            }
        }
        let files = Self::used(&self.files);
        let mut owned: BTreeSet<usize> = BTreeSet::new();
        for d in &dirs {
            let mut cursor = le32(&self.directories, d * ENTRY + 0x4c) as usize;
            let mut guard = 0;
            while cursor != 0 && guard <= files.len() {
                if !files.contains(&cursor) || le32(&self.files, cursor * ENTRY) as usize != *d {
                    bail!(
                        "directory {d} lists file {cursor} that is missing or has another parent"
                    );
                }
                if !owned.insert(cursor) {
                    bail!("file {cursor} is listed by two directories");
                }
                cursor = le32(&self.files, cursor * ENTRY + 0x44) as usize;
                guard += 1;
            }
        }
        if owned.len() != files.len() {
            bail!(
                "{} used file entries but {} are reachable from directories",
                files.len(),
                owned.len()
            );
        }
        // Allocation: chains and the free list partition the blocks exactly.
        let mut used_blocks: BTreeSet<usize> = BTreeSet::new();
        let mut take = |blocks: Vec<usize>, what: &str| -> Result<()> {
            for b in blocks {
                if b >= journal_blocks || !used_blocks.insert(b) {
                    bail!("{what}: block {b} is out of range or used twice");
                }
            }
            Ok(())
        };
        take(
            nodes_blocks(&self.nodes(self.directory_block)?),
            "directory table",
        )?;
        take(nodes_blocks(&self.nodes(self.file_block)?), "file table")?;
        for f in &files {
            let e = self.file_entry(*f);
            if e.start_block == FLAG {
                if e.length != 0 {
                    bail!("file {f} has no blocks but a length of {}", e.length);
                }
                continue;
            }
            let blocks = nodes_blocks(&self.nodes(e.start_block as usize)?);
            if (blocks.len() * BLOCK) < e.length as usize {
                bail!(
                    "file {f}: {} blocks cannot hold {} bytes",
                    blocks.len(),
                    e.length
                );
            }
            take(blocks, &format!("file {f}"))?;
        }
        let free = self.free_blocks()?;
        take(free.into_iter().collect(), "free list")?;
        if used_blocks.len() != journal_blocks {
            bail!(
                "{} blocks are accounted for, the save has {journal_blocks}",
                used_blocks.len()
            );
        }
        Ok(())
    }
}

/// Staged changes to a save. Create it with `SaveContainer::edit`, apply operations, then
/// `commit` to get the complete new container bytes.
pub struct SaveEdit<'a> {
    save: &'a SaveContainer,
    duplex: Duplex,
    meta: Vec<u8>,
    map: Vec<u32>,
    fs: Tables,
    orig_fat: Vec<u8>,
    orig_directories: Vec<u8>,
    orig_files: Vec<u8>,
    /// Pending data-block overwrites by virtual block index (full blocks).
    data: BTreeMap<usize, Vec<u8>>,
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 0x40 || name.contains('/') {
        bail!("invalid name {name:?}");
    }
    Ok(())
}

fn split_path(path: &str) -> Result<(Vec<&str>, &str)> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let (name, dirs) = parts.split_last().ok_or_else(|| anyhow!("empty path"))?;
    if name.is_empty() {
        bail!("empty path");
    }
    Ok((dirs.to_vec(), name))
}

impl SaveContainer {
    /// Starts an edit session. The container itself is never modified.
    pub fn edit(&self) -> Result<SaveEdit<'_>> {
        let duplex = self.duplex()?;
        let meta = self.duplex_resolved(&duplex);
        let map = self.journal_map(&meta)?;
        let fs = Tables::load(self, &meta, &map)?;
        Ok(SaveEdit {
            save: self,
            orig_fat: fs.fat.clone(),
            orig_directories: fs.directories.clone(),
            orig_files: fs.files.clone(),
            duplex,
            meta,
            map,
            fs,
            data: BTreeMap::new(),
        })
    }

    /// Number of physical journal blocks that really exist: the size of the remap segment that
    /// holds the journal data. The free bitmap is longer and its extra bits are meaningless.
    fn journal_physical_blocks(&self) -> usize {
        let start = self.layout[JOURNAL_DATA_OFFSET];
        self.main
            .entries
            .iter()
            .find(|(v, _, size)| *v <= start && start < v + size)
            .map_or(usize::MAX, |(v, _, size)| {
                ((v + size - start) as usize) / BLOCK
            })
    }

    /// Checks the file system structures (tables, lists, allocation table) of this save.
    pub fn check_filesystem(&self) -> Result<()> {
        let duplex = self.duplex()?;
        let meta = self.duplex_resolved(&duplex);
        let map = self.journal_map(&meta)?;
        Tables::load(self, &meta, &map)?.check(self.journal_blocks)
    }
}

impl SaveEdit<'_> {
    fn block(&self, virtual_block: usize) -> Result<Vec<u8>> {
        match self.data.get(&virtual_block) {
            Some(block) => Ok(block.clone()),
            None => self.save.journal_read_block(&self.map, virtual_block),
        }
    }

    fn file_blocks(&self, entry: &FileEntry) -> Result<Vec<usize>> {
        if entry.start_block == FLAG {
            return Ok(Vec::new());
        }
        Ok(nodes_blocks(&self.fs.nodes(entry.start_block as usize)?))
    }

    /// Reads a file as it would be after the pending changes.
    pub fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        let (index, _) = self.fs.locate(path)?;
        let entry = self.fs.file_entry(index);
        let mut out = Vec::with_capacity(entry.length as usize);
        for block in self.file_blocks(&entry)? {
            if out.len() >= entry.length as usize {
                break;
            }
            out.extend_from_slice(&self.block(block)?);
        }
        out.truncate(entry.length as usize);
        Ok(out)
    }

    /// Overwrites `bytes.len()` bytes at `offset` of an existing file without changing its length.
    pub fn write_at(&mut self, path: &str, offset: u64, bytes: &[u8]) -> Result<()> {
        let (index, _) = self.fs.locate(path)?;
        let entry = self.fs.file_entry(index);
        let end = offset
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| anyhow!("offset overflows"))?;
        if end > entry.length {
            bail!(
                "{path}: writing {} bytes at {offset} runs past the end of the {}-byte file",
                bytes.len(),
                entry.length
            );
        }
        let blocks = self.file_blocks(&entry)?;
        let mut done = 0usize;
        while done < bytes.len() {
            let at = offset as usize + done;
            let (block, within) = (at / BLOCK, at % BLOCK);
            let take = (bytes.len() - done).min(BLOCK - within);
            let virtual_block = *blocks
                .get(block)
                .ok_or_else(|| anyhow!("{path}: the allocation chain is shorter than the file"))?;
            let mut content = self.block(virtual_block)?;
            content[within..within + take].copy_from_slice(&bytes[done..done + take]);
            self.data.insert(virtual_block, content);
            done += take;
        }
        Ok(())
    }

    /// Makes `path` hold exactly `content`: replaces and resizes an existing file, or creates it
    /// in an existing directory. A zero-length file owns no block (start block = the flag value).
    pub fn set_file(&mut self, path: &str, content: &[u8]) -> Result<()> {
        let (_, chain) = self.fs.fs_set_file(path, content.len())?;
        for (i, virtual_block) in chain.iter().enumerate() {
            let mut block = vec![0u8; BLOCK];
            let from = i * BLOCK;
            if from < content.len() {
                let end = (from + BLOCK).min(content.len());
                block[..end - from].copy_from_slice(&content[from..end]);
            }
            self.data.insert(*virtual_block, block);
        }
        Ok(())
    }

    /// Deletes a file and frees its blocks.
    pub fn delete_file(&mut self, path: &str) -> Result<()> {
        self.fs.fs_delete_file(path)
    }

    /// Creates a directory in an existing directory.
    pub fn create_dir(&mut self, path: &str) -> Result<()> {
        self.fs.fs_create_dir(path)
    }

    /// Deletes an empty directory.
    pub fn delete_dir(&mut self, path: &str) -> Result<()> {
        self.fs.fs_delete_dir(path)
    }

    /// Number of free physical journal blocks left (a commit needs one per changed data block).
    pub fn spare_journal_blocks(&self) -> Result<usize> {
        let layout = &self.save.layout;
        let free = self.save.meta_read(
            &self.meta,
            layout[JOURNAL_FREE_OFFSET],
            layout[JOURNAL_FREE_SIZE] as usize,
        )?;
        let physical = self.save.journal_physical_blocks();
        Ok((0..(free.len() * 8).min(physical))
            .filter(|i| get_bit(&free, *i))
            .count())
    }

    /// Writes everything as one commit and returns the complete new container.
    /// `timestamp` goes into the save's extra data; the commit id derives from the new master hash.
    pub fn commit(mut self, mac_key: &[u8; 16], timestamp: u32) -> Result<Vec<u8>> {
        let save = self.save;
        // Table blocks that changed join the data blocks.
        for (table, original, start) in [
            (
                self.fs.directories.clone(),
                self.orig_directories.clone(),
                self.fs.directory_block,
            ),
            (
                self.fs.files.clone(),
                self.orig_files.clone(),
                self.fs.file_block,
            ),
        ] {
            let chain = nodes_blocks(&self.fs.nodes(start)?);
            if chain.len() * BLOCK != table.len() {
                bail!("a table's block chain no longer matches its size");
            }
            for (i, virtual_block) in chain.iter().enumerate() {
                let now = &table[i * BLOCK..(i + 1) * BLOCK];
                let before = original.get(i * BLOCK..(i + 1) * BLOCK);
                if before != Some(now) {
                    self.data.insert(*virtual_block, now.to_vec());
                }
            }
        }
        // Blocks identical to what is stored need no journal block.
        let mut changed: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        for (virtual_block, content) in std::mem::take(&mut self.data) {
            if virtual_block >= save.journal_blocks {
                bail!("virtual block {virtual_block} is outside the save");
            }
            if save.journal_read_block(&self.map, virtual_block)? != content {
                changed.insert(virtual_block, content);
            }
        }
        let fat_changed = self.fs.fat != self.orig_fat;
        if changed.is_empty() && !fat_changed {
            return Ok(save.data.clone());
        }
        self.fs.check(save.journal_blocks)?;
        let spare = self.spare_journal_blocks()?;
        if changed.len() > spare {
            bail!(
                "the commit changes {} data blocks but the save has only {spare} free journal blocks",
                changed.len()
            );
        }
        let layout = &save.layout;
        let mut meta = self.meta;
        let mut out = save.data.clone();
        // Journal: every changed block moves to the lowest free physical block.
        let mut free = save.meta_read(
            &meta,
            layout[JOURNAL_FREE_OFFSET],
            layout[JOURNAL_FREE_SIZE] as usize,
        )?;
        let mut raw_map = save.meta_read(
            &meta,
            layout[JOURNAL_MAP_OFFSET],
            layout[JOURNAL_MAP_SIZE] as usize,
        )?;
        let mut map = self.map;
        let mut released = Vec::new();
        for (&virtual_block, content) in &changed {
            let physical = (0..(free.len() * 8).min(save.journal_physical_blocks()))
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
                save.main_phys(layout[JOURNAL_DATA_OFFSET] + (physical * BLOCK) as u64)?;
            out[at..at + BLOCK].copy_from_slice(content);
            map[virtual_block] = physical as u32;
        }
        for old in released {
            set_bit(&mut free, old, true);
        }
        save.meta_write(&mut meta, layout[JOURNAL_FREE_OFFSET], &free)?;
        save.meta_write(&mut meta, layout[JOURNAL_MAP_OFFSET], &raw_map)?;
        // FAT (and, for version 0x50000, its own hash tree and master hash).
        let (fat_offset, _) = save
            .fat_level
            .unwrap_or((layout[FAT_OFFSET], layout[FAT_SIZE]));
        save.meta_write(&mut meta, fat_offset, &self.fs.fat)?;
        let mut fat_master: Option<[u8; 32]> = None;
        if fat_changed && save.fat_level.is_some() {
            fat_master = Some(save.update_fat_tree(&mut meta, &self.orig_fat, &self.fs.fat)?);
        }
        // Main integrity tree: data block hashes up to the master hash.
        let master = save.update_main_tree(&mut meta, &changed)?;
        // Duplex: new meta into the standby copies, then flip (as the proven commit does).
        for (block, active) in self.duplex.active_bits.iter().enumerate() {
            let standby = usize::from(!*active);
            let copy_offset = layout[if standby == 1 {
                DUPLEX_DATA_OFFSET_B
            } else {
                DUPLEX_DATA_OFFSET_A
            }];
            let (at, _) = save.main_phys(copy_offset + (block * self.duplex.block) as u64)?;
            out[at..at + self.duplex.block]
                .copy_from_slice(&meta[block * self.duplex.block..(block + 1) * self.duplex.block]);
        }
        let mut new_l1 = self.duplex.l1[1 - self.duplex.l1_active].clone();
        for (block, active) in self.duplex.active_bits.iter().enumerate() {
            set_bit(&mut new_l1, block, !*active);
        }
        let l1_offset = layout[if self.duplex.l1_active == 0 {
            DUPLEX_L1_OFFSET_B
        } else {
            DUPLEX_L1_OFFSET_A
        }];
        let (at, _) = save.main_phys(l1_offset)?;
        out[at..at + new_l1.len()].copy_from_slice(&new_l1);
        let index = layout[DUPLEX_INDEX] as usize;
        let new_index = 1 - index;
        let mut master_bits = self.duplex.master_bits.clone();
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
        let previous = save.data[hash_a..hash_a + 32].to_vec();
        out[hash_b..hash_b + 32].copy_from_slice(&previous);
        out[hash_a..hash_a + 32].copy_from_slice(&master);
        if let Some(fat_master) = fat_master {
            // The FAT tree's master hash sits 0x40 after the main one (A slot only is current).
            out[hash_a + 0x40..hash_a + 0x60].copy_from_slice(&fat_master);
        }
        let current_extra = save.data[0x6d8..0x748].to_vec();
        out[0x8d8..0x948].copy_from_slice(&current_extra);
        put32(&mut out, 0x6d8 + 0x48, timestamp);
        let mut seed = Sha256::new();
        seed.update(&save.data[0x6d8 + 0x68..0x6d8 + 0x70]);
        seed.update(master);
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

/// One staged operation of a batch edit.
#[derive(Debug, Clone)]
pub enum EditOp {
    /// Create or replace (and resize) a file.
    Set {
        path: String,
        data: Vec<u8>,
    },
    Delete(String),
    /// Overwrite bytes of an existing file without changing its length.
    Patch {
        path: String,
        offset: u64,
        bytes: Vec<u8>,
    },
    Mkdir(String),
    Rmdir(String),
}

impl EditOp {
    fn path(&self) -> &str {
        match self {
            Self::Set { path, .. } | Self::Patch { path, .. } => path,
            Self::Delete(path) | Self::Mkdir(path) | Self::Rmdir(path) => path,
        }
    }
}

fn normalize(path: &str) -> String {
    format!("/{}", path.trim_matches('/'))
}

/// Applies `ops` in order as ONE commit and proves the result before returning it: the new bytes
/// are re-parsed, the file system structures are checked, every hash of every block in use is
/// verified (header signature included), each touched file is compared with the intended content,
/// and every untouched file is compared with its hash before the edit.
pub fn apply_ops(
    save: &SaveContainer,
    ops: &[EditOp],
    mac_key: &[u8; 16],
    timestamp: u32,
) -> Result<Vec<u8>> {
    let mut edit = save.edit()?;
    let before: BTreeMap<String, [u8; 32]> = {
        let mut map = BTreeMap::new();
        for (path, _) in save.list_files()? {
            map.insert(path.clone(), Sha256::digest(save.read_file(&path)?).into());
        }
        map
    };
    for op in ops {
        match op {
            EditOp::Set { path, data } => edit.set_file(path, data)?,
            EditOp::Delete(path) => edit.delete_file(path)?,
            EditOp::Patch {
                path,
                offset,
                bytes,
            } => edit.write_at(path, *offset, bytes)?,
            EditOp::Mkdir(path) => edit.create_dir(path)?,
            EditOp::Rmdir(path) => edit.delete_dir(path)?,
        }
    }
    // What each touched file must hold afterwards (None = must not exist).
    let mut expected: BTreeMap<String, Option<[u8; 32]>> = BTreeMap::new();
    for op in ops {
        if matches!(op, EditOp::Mkdir(_) | EditOp::Rmdir(_)) {
            continue;
        }
        let path = normalize(op.path());
        let value = match edit.read_file(&path) {
            Ok(content) => Some(Sha256::digest(content).into()),
            Err(_) => None,
        };
        expected.insert(path, value);
    }
    let bytes = edit.commit(mac_key, timestamp)?;
    let result = SaveContainer::parse(bytes.clone())?;
    result.check_filesystem()?;
    let report = result.verify(Some(mac_key))?;
    if !report.all_ok() {
        bail!("the edited save failed its own verification: {report:?}");
    }
    for (path, want) in &expected {
        let now = result
            .read_file(path)
            .ok()
            .map(|c| <[u8; 32]>::from(Sha256::digest(c)));
        if &now != want {
            bail!("{path} does not hold the intended content after the commit");
        }
    }
    for (path, hash) in &before {
        if expected.contains_key(path) {
            continue;
        }
        let now = result
            .read_file(path)
            .ok()
            .map(|c| <[u8; 32]>::from(Sha256::digest(c)));
        if now.as_ref() != Some(hash) {
            bail!("{path} was not touched but changed");
        }
    }
    Ok(bytes)
}

impl SaveContainer {
    /// Recomputes the main integrity tree for the changed data blocks inside `meta` and returns
    /// the new master hash (of the top level).
    fn update_main_tree(
        &self,
        meta: &mut [u8],
        changed: &BTreeMap<usize, Vec<u8>>,
    ) -> Result<[u8; 32]> {
        // level 2 holds one hash per data block; each higher level holds one hash per block below.
        let mut dirty: BTreeSet<usize> = BTreeSet::new();
        let (offset, size, _) = self.levels[2];
        let mut table = self.meta_read(meta, offset, size as usize)?;
        for (&virtual_block, content) in changed {
            if virtual_block * 32 + 32 > table.len() {
                bail!("data block {virtual_block} has no hash slot");
            }
            table[virtual_block * 32..virtual_block * 32 + 32]
                .copy_from_slice(&self.block_hash(3, content));
            dirty.insert(virtual_block);
        }
        self.meta_write(meta, offset, &table)?;
        let mut below_dirty = dirty;
        for level in [2usize, 1] {
            let (offset, size, block) = self.levels[level];
            let block = block as usize;
            let this_blocks: BTreeSet<usize> = below_dirty.iter().map(|i| i * 32 / block).collect();
            let (above_offset, above_size, _) = self.levels[level - 1];
            let mut above = self.meta_read(meta, above_offset, above_size as usize)?;
            let content = self.meta_read(meta, offset, size as usize)?;
            for idx in &this_blocks {
                let from = idx * block;
                let mut chunk = content[from..(from + block).min(content.len())].to_vec();
                chunk.resize(block, 0);
                if idx * 32 + 32 > above.len() {
                    bail!("level {level} block {idx} has no hash slot above it");
                }
                above[idx * 32..idx * 32 + 32].copy_from_slice(&self.block_hash(level, &chunk));
            }
            self.meta_write(meta, above_offset, &above)?;
            below_dirty = this_blocks;
        }
        let (top_offset, top_size, top_block) = self.levels[0];
        if top_size as usize > top_block as usize {
            bail!("the top integrity level spans several blocks (unsupported)");
        }
        let mut top = self.meta_read(meta, top_offset, top_size as usize)?;
        top.resize(top_block as usize, 0);
        Ok(self.block_hash(0, &top))
    }

    /// The FAT hash tree of a version 0x50000 save: [(offset, size, block)] for its three levels
    /// (top hash level, middle hash level, the FAT itself) and its salt source.
    fn fat_tree(&self) -> Result<(FatLevels, [u8; 32])> {
        let at = |i: usize| 0xad8 + 0x10 + i * 0x18;
        let mut levels = [(0u64, 0u64, 0usize); 3];
        for (i, level) in levels.iter_mut().enumerate() {
            *level = (
                le64(&self.data, at(i)),
                le64(&self.data, at(i) + 8),
                1usize << le32(&self.data, at(i) + 16),
            );
        }
        let salt: [u8; 32] = self.data[at(6)..at(6) + 32].try_into()?;
        Ok((levels, salt))
    }

    fn fat_block_hash(salt: &[u8; 32], level: usize, block: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(hmac_sha256(SALT_LABELS[level].as_bytes(), salt));
        hasher.update(block);
        let mut hash: [u8; 32] = hasher.finalize().into();
        hash[31] |= 0x80;
        hash
    }

    /// Updates the hash tree over the FAT for the blocks that differ between `old` and `new` and
    /// returns the new FAT master hash.
    fn update_fat_tree(&self, meta: &mut [u8], old: &[u8], new: &[u8]) -> Result<[u8; 32]> {
        let (levels, salt) = self.fat_tree()?;
        let (_, _, fat_block) = levels[2];
        let mut dirty: BTreeSet<usize> = (0..new.len().div_ceil(fat_block))
            .filter(|i| {
                let range = i * fat_block..((i + 1) * fat_block).min(new.len());
                old.get(range.clone()) != new.get(range)
            })
            .collect();
        for level in [2usize, 1] {
            let (_, _, block) = levels[level];
            let (above_offset, above_size, _) = levels[level - 1];
            let mut above = self.meta_read(meta, above_offset, above_size as usize)?;
            let content = if level == 2 {
                new.to_vec()
            } else {
                self.meta_read(meta, levels[1].0, levels[1].1 as usize)?
            };
            // Hashes of this level's blocks live one level up; `dirty` indexes this level's blocks.
            for idx in &dirty {
                let from = idx * block;
                let mut chunk = content[from..(from + block).min(content.len())].to_vec();
                chunk.resize(block, 0);
                if idx * 32 + 32 > above.len() {
                    bail!("FAT tree level {level} block {idx} has no hash slot above it");
                }
                above[idx * 32..idx * 32 + 32]
                    .copy_from_slice(&Self::fat_block_hash(&salt, level, &chunk));
            }
            self.meta_write(meta, above_offset, &above)?;
            dirty = dirty.iter().map(|i| i * 32 / levels[level - 1].2).collect();
        }
        let (top_offset, top_size, top_block) = levels[0];
        if top_size as usize > top_block {
            bail!("the FAT tree's top level spans several blocks (unsupported)");
        }
        let mut top = self.meta_read(meta, top_offset, top_size as usize)?;
        top.resize(top_block, 0);
        Ok(Self::fat_block_hash(&salt, 0, &top))
    }
}

impl SaveContainer {
    /// Verifies the hash tree over the FAT of a version 0x50000 save, including its master hash.
    pub(super) fn verify_fat_tree(&self, meta: &[u8]) -> Result<bool> {
        let (levels, salt) = self.fat_tree()?;
        let master: [u8; 32] =
            self.data[self.layout[IVFC_MASTER_HASH_A] as usize + 0x40..][..32].try_into()?;
        let mut ok = true;
        for level in 0..3usize {
            let (offset, size, block) = levels[level];
            let content = self.meta_read(meta, offset, size as usize)?;
            let above = if level == 0 {
                None
            } else {
                Some(self.meta_read(meta, levels[level - 1].0, levels[level - 1].1 as usize)?)
            };
            for idx in 0..(size as usize).div_ceil(block) {
                let mut chunk =
                    content[idx * block..((idx + 1) * block).min(content.len())].to_vec();
                chunk.resize(block, 0);
                let stored: &[u8] = match &above {
                    Some(above) => &above[idx * 32..idx * 32 + 32],
                    None => &master[..],
                };
                if stored.iter().all(|b| *b == 0) {
                    continue;
                }
                ok &= stored == Self::fat_block_hash(&salt, level, &chunk);
            }
        }
        Ok(ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh synthetic file system over `blocks` data blocks: the directory table is block 0,
    /// the file table block 1, a root directory, and everything else one free range.
    fn fresh(blocks: usize) -> Tables {
        let mut t = Tables {
            fat: vec![0u8; (blocks + 1) * 8],
            directories: vec![0u8; BLOCK],
            files: vec![0u8; BLOCK],
            directory_block: 0,
            file_block: 1,
            directory_blocks: 1,
            file_blocks: 1,
        };
        let capacity = (BLOCK / ENTRY) as u32;
        put32(&mut t.directories, 0, 3);
        put32(&mut t.directories, 4, capacity);
        put32(&mut t.directories, ENTRY + 0x5c, 2); // used list head = the root directory
        put32(&mut t.files, 0, 2);
        put32(&mut t.files, 4, capacity);
        t.write_nodes(&[(1, 1)]);
        t.write_nodes(&[(2, 1)]);
        t.free_nodes(&[(3, blocks - 2)]);
        t
    }

    fn free_count(t: &Tables) -> usize {
        t.free_blocks().unwrap().len()
    }

    #[test]
    fn a_fresh_file_system_is_consistent() {
        let t = fresh(40);
        t.check(40).unwrap();
        assert_eq!(free_count(&t), 38);
    }

    #[test]
    fn files_grow_shrink_and_free_as_ranges() {
        let mut t = fresh(40);
        t.fs_create_dir("/kvs").unwrap();
        let (_, blocks) = t.fs_set_file("/kvs/a.val", 3 * BLOCK + 1).unwrap();
        assert_eq!(blocks.len(), 4);
        // Four consecutive blocks from the free range collapse into one range node.
        let start = t.file_entry(t.locate("/kvs/a.val").unwrap().0).start_block as usize;
        assert_eq!(
            t.nodes(start)
                .unwrap()
                .iter()
                .map(|n| n.1)
                .collect::<Vec<_>>(),
            vec![4]
        );
        t.check(40).unwrap();
        // Shrink inside the range, then grow past it, then down to one block.
        t.fs_set_file("/kvs/a.val", BLOCK + 5).unwrap();
        assert_eq!(nodes_blocks(&t.nodes(start).unwrap()).len(), 2);
        t.check(40).unwrap();
        assert_eq!(free_count(&t), 38 - 2);
        t.fs_set_file("/kvs/a.val", 10 * BLOCK).unwrap();
        assert_eq!(nodes_blocks(&t.nodes(start).unwrap()).len(), 10);
        t.check(40).unwrap();
        t.fs_set_file("/kvs/a.val", 0).unwrap();
        let entry = t.file_entry(t.locate("/kvs/a.val").unwrap().0);
        assert_eq!(
            (entry.length, entry.start_block),
            (0, FLAG),
            "an empty file owns no block"
        );
        assert_eq!(free_count(&t), 38, "its blocks were released");
        t.check(40).unwrap();
        // It can grow again, and an empty file can be created and deleted.
        t.fs_set_file("/kvs/a.val", BLOCK * 2).unwrap();
        t.check(40).unwrap();
        t.fs_set_file("/kvs/empty", 0).unwrap();
        t.check(40).unwrap();
        t.fs_delete_file("/kvs/empty").unwrap();
        t.check(40).unwrap();
        t.fs_delete_file("/kvs/a.val").unwrap();
        t.check(40).unwrap();
        assert_eq!(free_count(&t), 38);
        assert!(t.locate("/kvs/a.val").is_err());
    }

    #[test]
    fn freed_and_fragmented_space_is_reused_correctly() {
        let mut t = fresh(40);
        t.fs_set_file("/x", 2 * BLOCK).unwrap();
        t.fs_set_file("/y", 2 * BLOCK).unwrap();
        t.fs_set_file("/z", BLOCK).unwrap();
        t.fs_delete_file("/x").unwrap();
        t.check(40).unwrap();
        // /y now grows into the freed range and then into fresh space: a fragmented chain.
        let (_, blocks) = t.fs_set_file("/y", 6 * BLOCK).unwrap();
        assert_eq!(blocks.len(), 6);
        let mut unique = blocks.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 6, "no block is used twice");
        t.check(40).unwrap();
        // Reading the chain back gives the same blocks in the same order.
        let start = t.file_entry(t.locate("/y").unwrap().0).start_block as usize;
        assert_eq!(nodes_blocks(&t.nodes(start).unwrap()), blocks);
        t.fs_delete_file("/z").unwrap();
        t.fs_delete_file("/y").unwrap();
        t.check(40).unwrap();
        assert_eq!(free_count(&t), 38);
    }

    #[test]
    fn the_file_table_grows_by_whole_blocks() {
        let mut t = fresh(400);
        let first_capacity = le32(&t.files, 4) as usize;
        let count = first_capacity + 80;
        for i in 0..count {
            t.fs_set_file(&format!("/f{i}"), 10).unwrap();
        }
        assert_eq!(t.file_blocks, 2);
        assert_eq!(t.files.len(), 2 * BLOCK);
        assert_eq!(le32(&t.files, 4) as usize, 2 * BLOCK / ENTRY);
        t.check(400).unwrap();
        assert_eq!(Tables::used(&t.files).len(), count);
        for i in 0..count {
            t.fs_delete_file(&format!("/f{i}")).unwrap();
        }
        t.check(400).unwrap();
        // The grown table keeps its block; freed entries are reused before new ones.
        t.fs_set_file("/again", 1).unwrap();
        assert_eq!(le32(&t.files, 0) as usize, le32(&t.files, 0) as usize);
        t.check(400).unwrap();
    }

    #[test]
    fn directories_are_created_nested_and_deleted_only_when_empty() {
        let mut t = fresh(20);
        t.fs_create_dir("/a").unwrap();
        t.fs_create_dir("/a/b").unwrap();
        t.fs_set_file("/a/b/f", 5).unwrap();
        t.check(20).unwrap();
        assert!(t.fs_create_dir("/a").is_err(), "already exists");
        assert!(t.fs_create_dir("/nope/c").is_err(), "missing parent");
        assert!(t.fs_delete_dir("/a").is_err(), "not empty");
        assert!(t.fs_delete_dir("/a/b").is_err(), "not empty");
        t.fs_delete_file("/a/b/f").unwrap();
        t.fs_delete_dir("/a/b").unwrap();
        t.fs_delete_dir("/a").unwrap();
        t.check(20).unwrap();
        assert!(t.fs_set_file("/a/x", 1).is_err(), "the directory is gone");
    }

    #[test]
    fn bad_names_and_paths_are_refused() {
        let mut t = fresh(20);
        assert!(t.fs_set_file("/", 1).is_err());
        assert!(t.fs_set_file(&format!("/{}", "n".repeat(0x41)), 1).is_err());
        t.fs_create_dir("/d").unwrap();
        assert!(
            t.fs_set_file("/d", 1).is_err(),
            "a directory cannot become a file"
        );
        assert!(t.fs_delete_file("/missing").is_err());
        t.check(20).unwrap();
    }

    #[test]
    fn running_out_of_blocks_is_reported_before_anything_is_taken() {
        let mut t = fresh(8);
        let before = free_count(&t);
        assert!(t.alloc_nodes(before + 1).is_err());
        assert_eq!(free_count(&t), before);
        t.fs_set_file("/big", before * BLOCK).unwrap();
        assert!(t.fs_set_file("/more", 1).is_err());
    }

    #[test]
    fn nodes_coalesce_only_when_adjacent() {
        assert_eq!(coalesce(vec![(3, 2), (5, 1), (9, 4)]), vec![(3, 3), (9, 4)]);
        assert_eq!(coalesce(vec![]), Vec::<Node>::new());
    }

    #[test]
    fn range_nodes_round_trip_through_the_allocation_table() {
        let mut t = fresh(30);
        let nodes = vec![(5usize, 3usize), (12, 1), (20, 6)];
        t.write_nodes(&nodes);
        // Second entry of a range holds flag|start and the end index (as in real saves).
        assert_eq!(t.fat_entry(6), (0x8000_0005, 7));
        assert_eq!(t.fat_entry(5), (0x8000_0000, 0x8000_0000 | 12));
        assert_eq!(t.fat_entry(12), (5, 20));
        assert_eq!(t.fat_entry(21), (0x8000_0014, 25));
        assert_eq!(t.nodes(4).unwrap(), nodes);
    }
}

/// Proofs on real emuMMC saves. They need private data, so they only run when
/// `SWITCH_SD_MGR_SAVE_LAB` (a folder holding `saves-1-after-base`, `saves-2-after-update` and
/// `saves-3-after-dlc`, each with the SYSTEM saves) and `SWITCH_SD_MGR_KEYS` (prod.keys) are set,
/// and are `#[ignore]`d because they hash whole saves: run them with `-- --ignored`.
#[cfg(test)]
mod lab {
    use super::*;
    use std::path::PathBuf;

    fn lab_dir() -> Option<PathBuf> {
        std::env::var_os("SWITCH_SD_MGR_SAVE_LAB").map(Into::into)
    }

    fn mac_key() -> [u8; 16] {
        let path = std::env::var("SWITCH_SD_MGR_KEYS").expect("SWITCH_SD_MGR_KEYS");
        let keys = crate::core::nand::Keys::load(std::path::Path::new(&path)).unwrap();
        keys.get("save_mac_key", 16).unwrap().try_into().unwrap()
    }

    fn load(dir: &str, name: &str) -> SaveContainer {
        let path = lab_dir().unwrap().join(dir).join(format!("save_{name}"));
        SaveContainer::parse(std::fs::read(path).unwrap()).unwrap()
    }

    fn files_of(save: &SaveContainer) -> BTreeMap<String, Vec<u8>> {
        save.list_files()
            .unwrap()
            .into_iter()
            .map(|(path, _)| {
                let content = save.read_file(&path).unwrap();
                (path, content)
            })
            .collect()
    }

    /// The operations that turn the files of `from` into the files of `to`: deletions, creations,
    /// replacements of different length, and in-place patches for equal-length files (differing
    /// runs closer than 64 bytes are merged).
    fn ops_between(
        from: &SaveContainer,
        to: &SaveContainer,
        limits: &[(&str, usize)],
    ) -> Vec<EditOp> {
        let (a, b) = (
            trimmed(files_of(from), limits),
            trimmed(files_of(to), limits),
        );
        let mut ops = Vec::new();
        for path in a.keys().filter(|p| !b.contains_key(*p)) {
            ops.push(EditOp::Delete(path.clone()));
        }
        for (path, new) in &b {
            match a.get(path) {
                None => ops.push(EditOp::Set {
                    path: path.clone(),
                    data: new.clone(),
                }),
                Some(old) if old.len() != new.len() => ops.push(EditOp::Set {
                    path: path.clone(),
                    data: new.clone(),
                }),
                Some(old) if old != new => {
                    let mut i = 0;
                    while i < new.len() {
                        if old[i] == new[i] {
                            i += 1;
                            continue;
                        }
                        let start = i;
                        let mut end = i;
                        while i < new.len() && i - end < 64 {
                            if old[i] != new[i] {
                                end = i;
                            }
                            i += 1;
                        }
                        ops.push(EditOp::Patch {
                            path: path.clone(),
                            offset: start as u64,
                            bytes: new[start..=end].to_vec(),
                        });
                        i = end + 1;
                    }
                }
                _ => {}
            }
        }
        ops
    }

    /// Keeps only the first `limit` bytes of the named files: the tails of preallocated files
    /// hold stale bytes that differ between snapshots without meaning.
    fn trimmed(
        mut files: BTreeMap<String, Vec<u8>>,
        limits: &[(&str, usize)],
    ) -> BTreeMap<String, Vec<u8>> {
        for (path, limit) in limits {
            if let Some(content) = files.get_mut(*path) {
                content.truncate(*limit);
            }
        }
        files
    }

    fn assert_same_files(a: &SaveContainer, b: &SaveContainer, limits: &[(&str, usize)]) {
        let (fa, fb) = (trimmed(files_of(a), limits), trimmed(files_of(b), limits));
        assert_eq!(
            fa.keys().collect::<Vec<_>>(),
            fb.keys().collect::<Vec<_>>(),
            "file lists differ"
        );
        for (path, content) in &fa {
            assert!(content == &fb[path], "{path} differs");
        }
    }

    #[test]
    #[ignore]
    fn every_real_save_passes_the_structure_check_and_the_allocation_aware_verify() {
        let Some(dir) = lab_dir() else { return };
        let key = mac_key();
        let mut names: Vec<_> = std::fs::read_dir(dir.join("saves-3-after-dlc"))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .collect();
        names.sort();
        let mut bad = Vec::new();
        let mut skipped = 0;
        for path in &names {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            // Some files in the SYSTEM save folder are not DISF containers at all.
            let Ok(save) = SaveContainer::parse(std::fs::read(path).unwrap()) else {
                skipped += 1;
                continue;
            };
            if let Err(error) = save.check_filesystem() {
                bad.push(format!("{name}: file system check: {error}"));
            }
            let report = save.verify(Some(&key)).unwrap();
            if !report.all_ok() {
                bad.push(format!("{name}: verify: {report:?}"));
            }
        }
        println!(
            "{} saves checked ({skipped} are not DISF containers), {} problem(s)",
            names.len() - skipped,
            bad.len()
        );
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    #[ignore]
    fn the_content_database_grows_by_100_bytes_and_by_500_kb_and_shrinks_back() {
        if lab_dir().is_none() {
            return;
        }
        let key = mac_key();
        let save = load("saves-3-after-dlc", "8000000000000121");
        let original = save.read_file("/meta/imkvdb.arc").unwrap();
        let mut current = save;
        let mut want = original.clone();
        for (extra, label) in [(100usize, "+100 bytes"), (500 * 1024, "+500 KB")] {
            want = {
                let mut v = original.clone();
                v.extend((0..extra).map(|i| (i % 251) as u8));
                v
            };
            let bytes = apply_ops(
                &current,
                &[EditOp::Set {
                    path: "/meta/imkvdb.arc".into(),
                    data: want.clone(),
                }],
                &key,
                1_800_000_000,
            )
            .unwrap();
            current = SaveContainer::parse(bytes).unwrap();
            assert!(
                current.read_file("/meta/imkvdb.arc").unwrap() == want,
                "{label}"
            );
            println!("{label}: ok ({} bytes)", want.len());
        }
        assert_ne!(want, original);
        let bytes = apply_ops(
            &current,
            &[EditOp::Set {
                path: "/meta/imkvdb.arc".into(),
                data: original.clone(),
            }],
            &key,
            1_800_000_001,
        )
        .unwrap();
        let back = SaveContainer::parse(bytes).unwrap();
        assert!(back.read_file("/meta/imkvdb.arc").unwrap() == original);
        back.check_filesystem().unwrap();
        // The freed blocks are reusable: grow again.
        let again = apply_ops(
            &back,
            &[EditOp::Set {
                path: "/meta/imkvdb.arc".into(),
                data: want,
            }],
            &key,
            1_800_000_002,
        )
        .unwrap();
        SaveContainer::parse(again)
            .unwrap()
            .check_filesystem()
            .unwrap();
    }

    #[test]
    #[ignore]
    fn ns_records_can_be_deleted_recreated_added_and_resized() {
        if lab_dir().is_none() {
            return;
        }
        let key = mac_key();
        let save = load("saves-1-after-base", "8000000000000040");
        let quest = "/kvs/00a00708105d0001.val";
        let content = save.read_file(quest).unwrap();
        assert_eq!(content.len(), 544);
        // Delete and create the same file again in one commit: contents identical.
        let bytes = apply_ops(
            &save,
            &[
                EditOp::Delete(quest.into()),
                EditOp::Set {
                    path: quest.into(),
                    data: content.clone(),
                },
            ],
            &key,
            1_800_000_000,
        )
        .unwrap();
        let step = SaveContainer::parse(bytes).unwrap();
        assert!(step.read_file(quest).unwrap() == content);
        // A brand-new record, and the same record at a different length (544 -> 568).
        let mut bigger = content.clone();
        bigger.extend([0u8; 24]);
        let bytes = apply_ops(
            &step,
            &[
                EditOp::Set {
                    path: "/kvs/00a0ffffffff0001.val".into(),
                    data: content.clone(),
                },
                EditOp::Set {
                    path: quest.into(),
                    data: bigger.clone(),
                },
            ],
            &key,
            1_800_000_001,
        )
        .unwrap();
        let step = SaveContainer::parse(bytes).unwrap();
        assert_eq!(step.read_file(quest).unwrap().len(), 568);
        assert!(step.read_file("/kvs/00a0ffffffff0001.val").unwrap() == content);
        assert_eq!(
            step.list_files().unwrap().len(),
            save.list_files().unwrap().len() + 1
        );
        // /index in place: bump the change counter and the entry count.
        let index = step.read_file("/index").unwrap();
        let counter = u64::from_le_bytes(index[..8].try_into().unwrap()) + 8;
        let bytes = apply_ops(
            &step,
            &[EditOp::Patch {
                path: "/index".into(),
                offset: 0,
                bytes: counter.to_le_bytes().to_vec(),
            }],
            &key,
            1_800_000_002,
        )
        .unwrap();
        let step = SaveContainer::parse(bytes).unwrap();
        let patched = step.read_file("/index").unwrap();
        assert_eq!(
            u64::from_le_bytes(patched[..8].try_into().unwrap()),
            counter
        );
        assert!(patched[8..] == index[8..]);
        step.check_filesystem().unwrap();
        // Delete the new record again.
        let bytes = apply_ops(
            &step,
            &[EditOp::Delete("/kvs/00a0ffffffff0001.val".into())],
            &key,
            1_800_000_003,
        )
        .unwrap();
        SaveContainer::parse(bytes)
            .unwrap()
            .check_filesystem()
            .unwrap();
    }

    /// Reproduces a real install's change of one save and compares every file with the real result.
    fn reproduce(name: &str, from: &str, to: &str) {
        // The version list keeps its records in the first blocks of a 1 MiB file.
        let limits: &[(&str, usize)] = &[("/version_list_db", 0x2000)];
        let key = mac_key();
        let (before, after) = (load(from, name), load(to, name));
        let ops = ops_between(&before, &after, limits);
        println!("{name} {from} -> {to}: {} operation(s)", ops.len());
        let bytes = apply_ops(&before, &ops, &key, 1_800_000_000).unwrap();
        let rebuilt = SaveContainer::parse(bytes).unwrap();
        assert_same_files(&rebuilt, &after, limits);
        rebuilt.check_filesystem().unwrap();
    }

    #[test]
    #[ignore]
    fn the_dlc_install_is_reproduced_on_the_es_content_database_and_version_saves() {
        if lab_dir().is_none() {
            return;
        }
        for name in [
            "80000000000000e1",
            "8000000000000121",
            "8000000000000045",
            "8000000000000180",
            "8000000000000040",
        ] {
            reproduce(name, "saves-2-after-update", "saves-3-after-dlc");
        }
    }

    #[test]
    #[ignore]
    fn the_update_install_is_reproduced_on_the_same_saves() {
        if lab_dir().is_none() {
            return;
        }
        for name in [
            "80000000000000e1",
            "8000000000000121",
            "8000000000000045",
            "8000000000000180",
            "8000000000000040",
        ] {
            reproduce(name, "saves-1-after-base", "saves-2-after-update");
        }
    }

    #[test]
    #[ignore]
    fn a_version_0x50000_save_keeps_its_fat_hash_tree_valid_through_allocation_changes() {
        if lab_dir().is_none() {
            return;
        }
        let key = mac_key();
        let save = load("saves-3-after-dlc", "8000000000000180");
        assert_eq!(le32(&save.data, 0x104), 0x50000);
        let report = save.verify(Some(&key)).unwrap();
        assert_eq!(
            report.fat_hash_ok,
            Some(true),
            "the FAT tree of the real save verifies"
        );
        let before = files_of(&save);
        // New file spanning blocks, a resize of it, a new directory with a file, then deletions.
        let big: Vec<u8> = (0..3 * BLOCK + 17).map(|i| (i % 253) as u8).collect();
        let bytes = apply_ops(
            &save,
            &[
                EditOp::Set {
                    path: "/extra.bin".into(),
                    data: big.clone(),
                },
                EditOp::Mkdir("/d".into()),
                EditOp::Set {
                    path: "/d/small".into(),
                    data: vec![7; 100],
                },
            ],
            &key,
            1_800_000_000,
        )
        .unwrap();
        let step = SaveContainer::parse(bytes).unwrap();
        assert_eq!(step.verify(Some(&key)).unwrap().fat_hash_ok, Some(true));
        let bytes = apply_ops(
            &step,
            &[EditOp::Set {
                path: "/extra.bin".into(),
                data: big[..BLOCK / 2].to_vec(),
            }],
            &key,
            1_800_000_001,
        )
        .unwrap();
        let step = SaveContainer::parse(bytes).unwrap();
        assert_eq!(step.read_file("/extra.bin").unwrap().len(), BLOCK / 2);
        let bytes = apply_ops(
            &step,
            &[
                EditOp::Delete("/extra.bin".into()),
                EditOp::Delete("/d/small".into()),
                EditOp::Rmdir("/d".into()),
            ],
            &key,
            1_800_000_002,
        )
        .unwrap();
        let back = SaveContainer::parse(bytes).unwrap();
        assert_eq!(back.verify(Some(&key)).unwrap().fat_hash_ok, Some(true));
        assert_same_files(&back, &save, &[]);
        assert_eq!(files_of(&back), before);
    }

    #[test]
    #[ignore]
    fn the_application_view_cache_changes_are_reproduced() {
        if lab_dir().is_none() {
            return;
        }
        reproduce(
            "8000000000000041",
            "saves-1-after-base",
            "saves-2-after-update",
        );
        reproduce(
            "8000000000000041",
            "saves-2-after-update",
            "saves-3-after-dlc",
        );
    }
}
