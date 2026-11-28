// ./src-tauri/src/core/titleops.rs
//! Record-level edits for installing and removing games, as pure functions over file contents.
//! Operational Notes: every function takes the bytes of a file inside a system save (content meta
//! database, ns records and index, version list, required versions, ES tickets) and returns the
//! new bytes; nothing here touches an image. `installer.rs` feeds them the real files, diffs the
//! result and hands the difference to the save writer (`savefs::apply_ops`). Layouts and the
//! behaviour reproduced here were decoded from real installs (docs/FORMATS.md); behaviour that no
//! real console run has shown yet (removals) is marked "unverified" and is only used on request.
use super::ncmdb;
use super::savefs::EditOp;
use super::titles::{NS_RECORD_HEADER, NS_RECORD_SIZE, StorageRecord};
use anyhow::{Result, anyhow, bail};
use std::collections::BTreeMap;

/// ES ticket arrays: slot counts and sizes.
pub const ES_SLOTS: usize = 16000;
pub const ES_LIST_SLOT: usize = 32;
pub const ES_TICKET_SLOT: usize = 1024;
/// The end marker slot of `ticket_list.bin`: 28 bytes of 0xff and 4 zero bytes.
pub const ES_END_MARKER: [u8; 32] = {
    let mut m = [0xffu8; 32];
    m[28] = 0;
    m[29] = 0;
    m[30] = 0;
    m[31] = 0;
    m
};

fn u32le(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap_or_default())
}

fn u64le(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().unwrap_or_default())
}

// ---------------------------------------------------------------------------------------------
// Content meta database (8000000000000121 /meta/imkvdb.arc)

/// Adds (or replaces) title entries. Every existing entry of the same title id is dropped first, so
/// an update replaces the older version's entry; the result is in the database's numeric order.
pub fn ncm_upsert(db: &[u8], entries: &[(Vec<u8>, Vec<u8>)]) -> Result<Vec<u8>> {
    let old = ncmdb::parse_imkv(db)?;
    let generated: BTreeMap<Vec<u8>, Vec<u8>> = entries.iter().cloned().collect();
    Ok(ncmdb::build_imkv_ordered(&ncmdb::merge_entries(
        &old, &generated,
    )))
}

/// Removes every entry of a title id (all versions).
pub fn ncm_remove(db: &[u8], title_id: u64) -> Result<Vec<u8>> {
    let kept: Vec<(Vec<u8>, Vec<u8>)> = ncmdb::parse_imkv(db)?
        .into_iter()
        .filter(|(key, _)| key.len() < 8 || u64le(key, 0) != title_id)
        .collect();
    Ok(ncmdb::build_imkv_ordered(&kept))
}

// ---------------------------------------------------------------------------------------------
// ns application record (8000000000000040 /kvs/<id>.val)

/// An ns application record: the 0x208-byte header and its content storage records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NsValue {
    pub header: Vec<u8>,
    pub records: Vec<StorageRecord>,
}

impl NsValue {
    /// A record for an application that was never recorded: zero header, registration `time` at
    /// 0x68 and no records yet (the update counter byte at 0x72 starts at 0).
    pub fn new(time: u32) -> Self {
        let mut header = vec![0u8; NS_RECORD_HEADER];
        header[0x68..0x6c].copy_from_slice(&time.to_le_bytes());
        Self {
            header,
            records: Vec::new(),
        }
    }

    pub fn parse(value: &[u8]) -> Result<Self> {
        if value.len() < NS_RECORD_HEADER {
            bail!("ns record is shorter than its header");
        }
        let count = u32le(value, 0) as usize;
        if value.len() != NS_RECORD_HEADER + count * NS_RECORD_SIZE {
            bail!(
                "ns record is {} bytes, expected {} for {count} record(s)",
                value.len(),
                NS_RECORD_HEADER + count * NS_RECORD_SIZE
            );
        }
        let records = (0..count)
            .map(|i| {
                let at = NS_RECORD_HEADER + i * NS_RECORD_SIZE;
                StorageRecord {
                    title_id: u64le(value, at),
                    version: u32le(value, at + 8),
                    meta_type: value[at + 12],
                    install_type: value[at + 13],
                    storage_id: value[at + 16],
                }
            })
            .collect();
        Ok(Self {
            header: value[..NS_RECORD_HEADER].to_vec(),
            records,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.header.clone();
        out[..4].copy_from_slice(&(self.records.len() as u32).to_le_bytes());
        for r in &self.records {
            out.extend_from_slice(&r.title_id.to_le_bytes());
            out.extend_from_slice(&r.version.to_le_bytes());
            out.extend_from_slice(&[r.meta_type, r.install_type, 0, 0, r.storage_id]);
            out.extend_from_slice(&[0u8; 7]);
        }
        out
    }

    /// Adds a record, or replaces the record of the same title id; records stay in title id order
    /// (base, update, add-ons ascending, as on real consoles).
    pub fn upsert(&mut self, record: StorageRecord) {
        self.records.retain(|r| r.title_id != record.title_id);
        let at = self
            .records
            .iter()
            .position(|r| r.title_id > record.title_id)
            .unwrap_or(self.records.len());
        self.records.insert(at, record);
    }

    pub fn remove(&mut self, title_id: u64) -> bool {
        let before = self.records.len();
        self.records.retain(|r| r.title_id != title_id);
        self.records.len() != before
    }

    /// The storage id (4 = console user storage, 5 = memory card) of one record.
    pub fn storage_of(&self, title_id: u64) -> Option<u8> {
        self.records
            .iter()
            .find(|r| r.title_id == title_id)
            .map(|r| r.storage_id)
    }

    /// Points one record at another storage (the flip of a move, docs/FORMATS.md 'Lab round 7').
    /// Returns false when the record does not exist or is there already.
    pub fn set_storage(&mut self, title_id: u64, storage_id: u8) -> bool {
        match self.records.iter_mut().find(|r| r.title_id == title_id) {
            Some(record) if record.storage_id != storage_id => {
                record.storage_id = storage_id;
                true
            }
            _ => false,
        }
    }

    /// Clears the eight-byte update-information field at header offset 0x10 (on launched
    /// applications it holds the application id + 0x800; the console zeroes it when a move
    /// completes). Returns false when it was zero already.
    pub fn clear_update_field(&mut self) -> bool {
        let field = &mut self.header[0x10..0x18];
        let changed = field.iter().any(|b| *b != 0);
        field.fill(0);
        changed
    }

    /// The counter byte at 0x72: 1 after the base install, +1 for every update install, unchanged by
    /// add-on installs (observed on Pokemon Quest and Pokemon Cafe Mix). UNCONFIRMED meaning; see
    /// `note_removal` for what removals do to it.
    pub fn revision(&self) -> u8 {
        self.header[0x72]
    }

    pub fn set_revision(&mut self, value: u8) {
        self.header[0x72] = value;
    }

    /// Version of the newest update (patch) record, 0 when the application has none.
    pub fn latest_patch_version(&self) -> u32 {
        self.records
            .iter()
            .filter(|r| r.meta_type == 0x81)
            .map(|r| r.version)
            .max()
            .unwrap_or(0)
    }

    /// Bookkeeping after records were removed (uninstall labs, docs/FORMATS.md "Lab round 6"): the
    /// time at 0x68 becomes the removal time and the counter byte at 0x72 is reset to 1. Everything
    /// else in the header (play statistics at 0x10..0x48) is kept.
    ///
    /// The 0x72 rule is the simplest one that fits all five observed transitions (base install ->1,
    /// update install ->2, DLC install unchanged, DLC removal 2->1, update removal 1->1): Sphaira
    /// removes by deleting the application record and pushing it again with the remaining records
    /// (research in docs/FORMATS.md), which would restart the counter. A decrement would fit the
    /// same observations; the two differ only for counters of 3 or more. UNCONFIRMED.
    pub fn note_removal(&mut self, time: u32) {
        self.header[0x68..0x6c].copy_from_slice(&time.to_le_bytes());
        self.set_revision(1);
    }
}

// ---------------------------------------------------------------------------------------------
// ns /index (most recently changed first)

/// Size of the real `/index` file: a 16-byte header and 8192 entries of 24 bytes.
pub const NS_INDEX_SIZE: usize = 196_624;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NsIndex {
    /// Header change counter.
    pub counter: u64,
    /// `(application id, flags, change counter)`, newest first.
    pub entries: Vec<(u64, u64, u64)>,
    raw: Vec<u8>,
}

impl NsIndex {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 16 {
            bail!("ns index is too short");
        }
        let counter = u64le(bytes, 0);
        let count = u64le(bytes, 8) as usize;
        let capacity = (bytes.len() - 16) / 24;
        if count > capacity {
            bail!("ns index claims {count} entries but holds at most {capacity}");
        }
        let entries = (0..count)
            .map(|i| {
                let at = 16 + i * 24;
                (
                    u64le(bytes, at),
                    u64le(bytes, at + 8),
                    u64le(bytes, at + 16),
                )
            })
            .collect();
        Ok(Self {
            counter,
            entries,
            raw: bytes.to_vec(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.raw.clone();
        out[..8].copy_from_slice(&self.counter.to_le_bytes());
        out[8..16].copy_from_slice(&(self.entries.len() as u64).to_le_bytes());
        for (i, (id, flags, ctr)) in self.entries.iter().enumerate() {
            let at = 16 + i * 24;
            out[at..at + 8].copy_from_slice(&id.to_le_bytes());
            out[at + 8..at + 16].copy_from_slice(&flags.to_le_bytes());
            out[at + 16..at + 24].copy_from_slice(&ctr.to_le_bytes());
        }
        let used_end = 16 + self.entries.len() * 24;
        let old_end = (16 + u64le(&self.raw, 8) as usize * 24).min(out.len());
        if old_end > used_end {
            out[used_end..old_end].fill(0);
        }
        out
    }

    /// Marks an application as just changed: it moves to the front with change counter
    /// `counter + 5` and the header counter becomes that plus 3 (a console install session raises
    /// the header counter by 8 in total). A new application gets flags 1.
    pub fn touch(&mut self, app: u64) -> Result<()> {
        let new_counter = self.counter + 5;
        let flags = match self.entries.iter().position(|e| e.0 == app) {
            Some(at) => self.entries.remove(at).1,
            None => 1,
        };
        if 16 + (self.entries.len() + 1) * 24 > self.raw.len() {
            bail!("the ns index is full");
        }
        self.entries.insert(0, (app, flags, new_counter));
        self.counter = new_counter + 3;
        Ok(())
    }

    pub fn remove(&mut self, app: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.0 != app);
        self.entries.len() != before
    }

    /// Index bookkeeping after a WHOLE application was deleted (uninstall lab 3, an application
    /// stored on the SD card): its entry is removed, the other entries keep their flags and counters
    /// and move up, and the header counter rises by 3. Returns false when it was not indexed.
    pub fn note_deletion(&mut self, app: u64) -> bool {
        if !self.remove(app) {
            return false;
        }
        self.counter += 3;
        true
    }

    /// Index bookkeeping when a move of an application finished (lab round 7 and the Pokemon Quest
    /// move): the flag word becomes 0xf (the move-finished event; every other bit is cleared, as in
    /// `0x210 -> 0xf` and `0x1 -> 0xf`), the entry's change counter becomes the header counter after
    /// the move and the header counter rises by the number of records moved plus 2 (1 record:
    /// 8730 -> 8733; 3 records: 8868 -> 8873). The entry keeps position 0; any other entry moves to
    /// position 1 behind the most recently launched application, like after a removal (both
    /// observed moves were at position 0; the other placement is UNCONFIRMED and only affects the
    /// order of the menu). Returns false when the application is not indexed.
    pub fn note_move_done(&mut self, app: u64, records: usize) -> bool {
        let Some(at) = self.entries.iter().position(|e| e.0 == app) else {
            return false;
        };
        self.entries.remove(at);
        self.counter += records as u64 + 2;
        let position = if at == 0 {
            0
        } else {
            1.min(self.entries.len())
        };
        self.entries.insert(position, (app, 0xf, self.counter));
        true
    }

    /// The flag word of an application's entry.
    pub fn flags_of(&self, app: u64) -> Option<u64> {
        self.entries.iter().find(|e| e.0 == app).map(|e| e.1)
    }

    /// Index bookkeeping after content of an application was removed (observed in uninstall labs
    /// 1 and 2, confirmed by the Sphaira flow of deleting and re-pushing the application record):
    /// the entry moves to position 1, behind the most recently launched application at position 0
    /// (it stays at 0 when it already is there), its event byte goes 1 -> 3 (other flag bits such
    /// as 0x200 or 0x10 are kept; any other event value is left alone), its change counter becomes
    /// the header counter + 5 and the header counter that plus 2. Returns false when the
    /// application is not indexed (nothing is changed then).
    pub fn note_removal(&mut self, app: u64) -> bool {
        let Some(at) = self.entries.iter().position(|e| e.0 == app) else {
            return false;
        };
        let (id, flags, _) = self.entries.remove(at);
        let flags = if flags & 0xff == 1 {
            (flags & !0xff) | 3
        } else {
            flags
        };
        let counter = self.counter + 5;
        let position = if at == 0 {
            0
        } else {
            1.min(self.entries.len())
        };
        self.entries.insert(position, (id, flags, counter));
        self.counter = counter + 2;
        true
    }
}

// ---------------------------------------------------------------------------------------------
// Version list (8000000000000180) and required versions (8000000000000045)

fn vmdb_count(header: &[u8]) -> Result<(usize, usize)> {
    if header.len() < 24 || &header[4..8] != b"VMDB" {
        bail!("Not a VMDB header");
    }
    Ok((u32le(header, 16) as usize, u32le(header, 20) as usize))
}

/// Sets (inserting when missing, sorted by application id after the zero-id sentinel) the latest
/// update version of an application in the version list and stamps the header time. Returns the
/// new `(header, db)` contents.
pub fn vlist_set(
    header: &[u8],
    db: &[u8],
    app: u64,
    version: u32,
    time: u32,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let (count, capacity) = vmdb_count(header)?;
    if count > capacity || count * 16 > db.len() {
        bail!("version list header is inconsistent with its data");
    }
    let mut records: Vec<(u64, u32, u32)> = (0..count)
        .map(|i| {
            (
                u64le(db, i * 16),
                u32le(db, i * 16 + 8),
                u32le(db, i * 16 + 12),
            )
        })
        .collect();
    match records.iter_mut().find(|r| r.0 == app) {
        Some(r) => {
            r.1 = version;
            r.2 = version;
        }
        None => {
            if count + 1 > capacity || (count + 1) * 16 > db.len() {
                bail!("the version list is full");
            }
            let at = records
                .iter()
                .position(|r| r.0 > app)
                .unwrap_or(records.len());
            records.insert(at, (app, version, version));
        }
    }
    Ok(vlist_write(header, db, &records, time))
}

/// Only stamps the header time (what an add-on install changes in the version list).
pub fn vlist_stamp(header: &[u8], time: u32) -> Result<Vec<u8>> {
    vmdb_count(header)?;
    let mut out = header.to_vec();
    out[8..12].copy_from_slice(&time.to_le_bytes());
    Ok(out)
}

/// Removes an application from the version list.
pub fn vlist_remove(header: &[u8], db: &[u8], app: u64, time: u32) -> Result<(Vec<u8>, Vec<u8>)> {
    let (count, _) = vmdb_count(header)?;
    let mut records: Vec<(u64, u32, u32)> = (0..count)
        .map(|i| {
            (
                u64le(db, i * 16),
                u32le(db, i * 16 + 8),
                u32le(db, i * 16 + 12),
            )
        })
        .collect();
    records.retain(|r| r.0 != app);
    Ok(vlist_write(header, db, &records, time))
}

fn vlist_write(
    header: &[u8],
    db: &[u8],
    records: &[(u64, u32, u32)],
    time: u32,
) -> (Vec<u8>, Vec<u8>) {
    let old_count = u32le(header, 16) as usize;
    let mut new_header = header.to_vec();
    new_header[8..12].copy_from_slice(&time.to_le_bytes());
    new_header[16..20].copy_from_slice(&(records.len() as u32).to_le_bytes());
    let mut new_db = db.to_vec();
    for (i, (id, a, b)) in records.iter().enumerate() {
        new_db[i * 16..i * 16 + 8].copy_from_slice(&id.to_le_bytes());
        new_db[i * 16 + 8..i * 16 + 12].copy_from_slice(&a.to_le_bytes());
        new_db[i * 16 + 12..i * 16 + 16].copy_from_slice(&b.to_le_bytes());
    }
    for i in records.len()..old_count {
        new_db[i * 16..i * 16 + 16].fill(0);
    }
    (new_header, new_db)
}

/// Required-version list: appends a new application (in install order) or sets the version of an
/// existing one. The header time is left alone (a real update install does not change it).
pub fn req_set(header: &[u8], db: &[u8], app: u64, version: u32) -> Result<(Vec<u8>, Vec<u8>)> {
    let (count, capacity) = vmdb_count(header)?;
    if count > capacity || count * 16 > db.len() {
        bail!("required-version header is inconsistent with its data");
    }
    let mut new_db = db.to_vec();
    let mut new_header = header.to_vec();
    match (0..count).find(|i| u64le(db, i * 16) == app) {
        Some(i) => new_db[i * 16 + 8..i * 16 + 12].copy_from_slice(&version.to_le_bytes()),
        None => {
            if count + 1 > capacity || (count + 1) * 16 > db.len() {
                bail!("the required-version list is full");
            }
            new_db[count * 16..count * 16 + 8].copy_from_slice(&app.to_le_bytes());
            new_db[count * 16 + 8..count * 16 + 12].copy_from_slice(&version.to_le_bytes());
            new_header[16..20].copy_from_slice(&((count + 1) as u32).to_le_bytes());
        }
    }
    Ok((new_header, new_db))
}

/// Removes an application from the required-version list, keeping the order of the rest.
pub fn req_remove(header: &[u8], db: &[u8], app: u64) -> Result<(Vec<u8>, Vec<u8>)> {
    let (count, _) = vmdb_count(header)?;
    let mut records: Vec<[u8; 16]> = (0..count)
        .map(|i| db[i * 16..i * 16 + 16].try_into().unwrap_or_default())
        .collect();
    records.retain(|r| u64le(r, 0) != app);
    let mut new_db = db.to_vec();
    for (i, r) in records.iter().enumerate() {
        new_db[i * 16..i * 16 + 16].copy_from_slice(r);
    }
    for i in records.len()..count {
        new_db[i * 16..i * 16 + 16].fill(0);
    }
    let mut new_header = header.to_vec();
    new_header[16..20].copy_from_slice(&(records.len() as u32).to_le_bytes());
    Ok((new_header, new_db))
}

// ---------------------------------------------------------------------------------------------
// ES tickets (80000000000000e1)

/// Index of the end marker slot (the number of tickets in use).
pub fn es_used(list: &[u8]) -> Result<usize> {
    (0..list.len() / ES_LIST_SLOT)
        .find(|i| list[i * ES_LIST_SLOT..(i + 1) * ES_LIST_SLOT] == ES_END_MARKER)
        .ok_or_else(|| anyhow!("ticket_list.bin has no end marker slot"))
}

/// Slot of a rights id, when its ticket is installed.
pub fn es_find(list: &[u8], rights_id: &[u8; 16]) -> Result<Option<usize>> {
    let used = es_used(list)?;
    Ok((0..used).find(|i| &list[i * ES_LIST_SLOT..i * ES_LIST_SLOT + 16] == rights_id))
}

/// Installs a ticket: an existing slot of the same rights id is overwritten, otherwise the ticket
/// goes into the first free slot and the end marker moves down one slot. The ticket is stored
/// zero-padded to 1024 bytes, its list entry is the rights id followed by 16 zero bytes.
pub fn es_install(
    list: &[u8],
    bin: &[u8],
    rights_id: &[u8; 16],
    ticket: &[u8],
) -> Result<(Vec<u8>, Vec<u8>, usize)> {
    if ticket.len() > ES_TICKET_SLOT {
        bail!(
            "a ticket of {} bytes does not fit a 1024-byte slot",
            ticket.len()
        );
    }
    let used = es_used(list)?;
    let slot = match es_find(list, rights_id)? {
        Some(slot) => slot,
        None => {
            if used + 1 >= list.len() / ES_LIST_SLOT || (used + 1) * ES_TICKET_SLOT > bin.len() {
                bail!("the ES ticket list is full");
            }
            used
        }
    };
    let mut new_list = list.to_vec();
    let mut new_bin = bin.to_vec();
    let entry = &mut new_list[slot * ES_LIST_SLOT..(slot + 1) * ES_LIST_SLOT];
    entry[..16].copy_from_slice(rights_id);
    entry[16..].fill(0);
    if slot == used {
        let marker = (slot + 1) * ES_LIST_SLOT;
        new_list[marker..marker + ES_LIST_SLOT].copy_from_slice(&ES_END_MARKER);
    }
    let at = slot * ES_TICKET_SLOT;
    new_bin[at..at + ES_TICKET_SLOT].fill(0);
    new_bin[at..at + ticket.len()].copy_from_slice(ticket);
    Ok((new_list, new_bin, slot))
}

/// Removes a ticket: later slots shift down one place and the end marker moves up. UNVERIFIED on
/// a real console (only installs have been observed).
pub fn es_remove(list: &[u8], bin: &[u8], rights_id: &[u8; 16]) -> Result<(Vec<u8>, Vec<u8>)> {
    let used = es_used(list)?;
    let Some(slot) = es_find(list, rights_id)? else {
        return Ok((list.to_vec(), bin.to_vec()));
    };
    let mut new_list = list.to_vec();
    let mut new_bin = bin.to_vec();
    new_list.copy_within(
        (slot + 1) * ES_LIST_SLOT..(used + 1) * ES_LIST_SLOT,
        slot * ES_LIST_SLOT,
    );
    new_bin.copy_within(
        (slot + 1) * ES_TICKET_SLOT..used * ES_TICKET_SLOT,
        slot * ES_TICKET_SLOT,
    );
    // The old marker slot is now the last list slot: it becomes zero.
    new_list[used * ES_LIST_SLOT..(used + 1) * ES_LIST_SLOT].fill(0);
    new_bin[(used - 1) * ES_TICKET_SLOT..used * ES_TICKET_SLOT].fill(0);
    Ok((new_list, new_bin))
}

// ---------------------------------------------------------------------------------------------
// Turning new file contents into save edits

/// Edits that turn `old` into `new` for one save file: in-place patches for changed ranges when the
/// length is unchanged (nearby changes are merged), a whole-file set otherwise.
pub fn file_ops(path: &str, old: &[u8], new: &[u8]) -> Vec<EditOp> {
    if old == new {
        return Vec::new();
    }
    if old.len() != new.len() {
        return vec![EditOp::Set {
            path: path.to_string(),
            data: new.to_vec(),
        }];
    }
    const MERGE_GAP: usize = 64;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < old.len() {
        if old[i] == new[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i + 1;
        let mut j = end;
        while j < old.len() && j - end <= MERGE_GAP {
            if old[j] != new[j] {
                end = j + 1;
            }
            j += 1;
        }
        ranges.push((start, end));
        i = end;
    }
    ranges
        .into_iter()
        .map(|(s, e)| EditOp::Patch {
            path: path.to_string(),
            offset: s as u64,
            bytes: new[s..e].to_vec(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vmdb_header(count: u32, capacity: u32) -> Vec<u8> {
        let mut h = vec![0u8; 24];
        h[0] = 1;
        h[4..8].copy_from_slice(b"VMDB");
        h[16..20].copy_from_slice(&count.to_le_bytes());
        h[20..24].copy_from_slice(&capacity.to_le_bytes());
        h
    }

    fn rec(id: u64, version: u32, ty: u8) -> StorageRecord {
        StorageRecord {
            title_id: id,
            version,
            meta_type: ty,
            install_type: 0,
            storage_id: 4,
        }
    }

    #[test]
    fn ns_records_round_trip_stay_sorted_and_count_revisions() {
        let mut v = NsValue::new(1_795_722_760);
        v.upsert(rec(0x01005d100807b001, 0, 0x82));
        v.upsert(rec(0x01005d100807a000, 0, 0x80));
        v.upsert(rec(0x01005d100807a800, 65536, 0x81));
        v.set_revision(2);
        let bytes = v.to_bytes();
        assert_eq!(bytes.len(), NS_RECORD_HEADER + 3 * NS_RECORD_SIZE);
        assert_eq!(&bytes[..4], &3u32.to_le_bytes());
        let parsed = NsValue::parse(&bytes).unwrap();
        assert_eq!(parsed.records, v.records);
        assert_eq!(parsed.to_bytes(), bytes);
        let ids: Vec<u64> = parsed.records.iter().map(|r| r.title_id).collect();
        assert_eq!(
            ids,
            vec![0x01005d100807a000, 0x01005d100807a800, 0x01005d100807b001]
        );
        assert_eq!(parsed.revision(), 2);
        // Replacing the update keeps one record; removing works and reports absence.
        let mut p = parsed;
        p.upsert(rec(0x01005d100807a800, 131072, 0x81));
        assert_eq!(p.records.len(), 3);
        assert!(p.remove(0x01005d100807b001));
        assert!(!p.remove(0x01005d100807b001));
        assert!(NsValue::parse(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn a_real_layout_byte_for_byte() {
        // The exact bytes the console wrote for a base-only install (Pokemon Quest after the base).
        let mut v = NsValue::new(0x6b088e08);
        v.set_revision(1);
        v.upsert(rec(0x01005d100807a000, 0, 0x80));
        let b = v.to_bytes();
        assert_eq!(&b[0x68..0x70], &[0x08, 0x8e, 0x08, 0x6b, 0, 0, 0, 0]);
        assert_eq!(b[0x72], 1);
        assert_eq!(
            &b[0x208..0x218],
            &[
                0x00, 0xa0, 0x07, 0x08, 0x10, 0x5d, 0x00, 0x01, 0, 0, 0, 0, 0x80, 0, 0, 0
            ]
        );
        assert_eq!(&b[0x218..0x220], &[4, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn the_index_moves_touched_applications_to_the_front() {
        let mut raw = vec![0u8; NS_INDEX_SIZE];
        raw[..8].copy_from_slice(&8640u64.to_le_bytes());
        raw[8..16].copy_from_slice(&2u64.to_le_bytes());
        for (i, (id, flags, ctr)) in [(7u64, 0x210u64, 8640u64), (9, 1, 8601)].iter().enumerate() {
            raw[16 + i * 24..24 + i * 24].copy_from_slice(&id.to_le_bytes());
            raw[24 + i * 24..32 + i * 24].copy_from_slice(&flags.to_le_bytes());
            raw[32 + i * 24..40 + i * 24].copy_from_slice(&ctr.to_le_bytes());
        }
        let mut idx = NsIndex::parse(&raw).unwrap();
        idx.touch(42).unwrap(); // new application
        assert_eq!(idx.entries[0], (42, 1, 8645));
        assert_eq!(idx.counter, 8648);
        idx.touch(9).unwrap(); // existing application keeps its flags
        assert_eq!(idx.entries[0], (9, 1, 8653));
        assert_eq!(idx.entries.len(), 3);
        let bytes = idx.to_bytes();
        assert_eq!(bytes.len(), NS_INDEX_SIZE);
        assert_eq!(NsIndex::parse(&bytes).unwrap().entries, idx.entries);
        assert!(idx.remove(42));
        let shrunk = idx.to_bytes();
        // The vacated entry slot is zeroed.
        assert_eq!(&shrunk[16 + 2 * 24..16 + 3 * 24], &[0u8; 24]);
    }

    #[test]
    fn version_lists_insert_sorted_set_and_remove() {
        let mut db = vec![0u8; 16 * 8];
        db[8..12].copy_from_slice(&0xdead0000u32.to_le_bytes());
        db[12..16].copy_from_slice(&0xdead0000u32.to_le_bytes());
        for (i, id) in [(1usize, 10u64), (2, 30)] {
            db[i * 16..i * 16 + 8].copy_from_slice(&id.to_le_bytes());
        }
        let (h, d) = vlist_set(&vmdb_header(3, 8), &db, 20, 0, 77).unwrap();
        assert_eq!(u32le(&h, 16), 4);
        assert_eq!(u32le(&h, 8), 77);
        assert_eq!(u64le(&d, 32), 20, "inserted between 10 and 30");
        assert_eq!(u64le(&d, 48), 30);
        let (h, d) = vlist_set(&h, &d, 20, 65536, 78).unwrap();
        assert_eq!((u32le(&d, 40), u32le(&d, 44)), (65536, 65536));
        assert_eq!(u32le(&h, 16), 4);
        let (h, d) = vlist_remove(&h, &d, 20, 79).unwrap();
        assert_eq!(u32le(&h, 16), 3);
        assert_eq!(u64le(&d, 32), 30);
        assert_eq!(&d[48..64], &[0u8; 16]);
        assert!(vlist_set(&vmdb_header(8, 8), &d, 99, 0, 1).is_err(), "full");
        assert!(vlist_set(&[0u8; 24], &d, 1, 0, 1).is_err());
    }

    #[test]
    fn required_versions_append_set_and_remove_in_order() {
        let db = vec![0u8; 16 * 6];
        let (h, d) = req_set(&vmdb_header(0, 6), &db, 5, 0).unwrap();
        let (h, d) = req_set(&h, &d, 3, 0).unwrap();
        assert_eq!(
            (u64le(&d, 0), u64le(&d, 16)),
            (5, 3),
            "install order, not sorted"
        );
        let (h, d) = req_set(&h, &d, 5, 65536).unwrap();
        assert_eq!(u32le(&d, 8), 65536);
        assert_eq!(u32le(&h, 16), 2);
        let (h, d) = req_remove(&h, &d, 5).unwrap();
        assert_eq!(u32le(&h, 16), 1);
        assert_eq!(u64le(&d, 0), 3);
        assert_eq!(&d[16..32], &[0u8; 16]);
    }

    fn es_files(tickets: usize) -> (Vec<u8>, Vec<u8>) {
        let mut list = vec![0u8; ES_LIST_SLOT * 8];
        let mut bin = vec![0u8; ES_TICKET_SLOT * 8];
        for i in 0..tickets {
            list[i * 32] = i as u8 + 1;
            bin[i * 1024] = 0xaa;
        }
        list[tickets * 32..tickets * 32 + 32].copy_from_slice(&ES_END_MARKER);
        (list, bin)
    }

    #[test]
    fn tickets_are_appended_before_the_marker_and_padded() {
        let (list, bin) = es_files(2);
        let mut rid = [0u8; 16];
        rid[0] = 9;
        rid[15] = 4;
        let ticket = vec![0x5au8; 0x2c0];
        let (l, b, slot) = es_install(&list, &bin, &rid, &ticket).unwrap();
        assert_eq!(slot, 2);
        assert_eq!(&l[64..80], &rid);
        assert_eq!(&l[80..96], &[0u8; 16]);
        assert_eq!(&l[96..128], &ES_END_MARKER);
        assert_eq!(&b[2048..2048 + 0x2c0], &ticket[..]);
        assert!(b[2048 + 0x2c0..3072].iter().all(|&x| x == 0));
        assert_eq!(es_used(&l).unwrap(), 3);
        // The same rights id again overwrites its slot instead of appending.
        let (l2, _, slot2) = es_install(&l, &b, &rid, &ticket).unwrap();
        assert_eq!(slot2, 2);
        assert_eq!(es_used(&l2).unwrap(), 3);
        assert!(es_install(&list, &bin, &rid, &vec![0u8; 2000]).is_err());
    }

    #[test]
    fn a_full_ticket_list_is_refused() {
        let (list, bin) = es_files(7);
        let rid = [9u8; 16];
        assert!(es_install(&list, &bin, &rid, &[1, 2, 3]).is_err());
    }

    #[test]
    fn removing_a_ticket_shifts_later_slots_down_and_moves_the_marker() {
        let (list, bin) = es_files(3);
        let mut rid = [0u8; 16];
        rid[0] = 1; // slot 0
        let (l, b) = es_remove(&list, &bin, &rid).unwrap();
        assert_eq!(l[0], 2);
        assert_eq!(l[32], 3);
        assert_eq!(es_used(&l).unwrap(), 2);
        assert_eq!(b[0], 0xaa);
        assert_eq!(b[2048], 0, "the vacated last ticket slot is cleared");
        // Removing something that is not installed changes nothing.
        let (l2, b2) = es_remove(&l, &b, &[7u8; 16]).unwrap();
        assert_eq!((l2, b2), (l, b));
    }

    #[test]
    fn file_ops_patch_changed_ranges_or_set_resized_files() {
        let old = vec![0u8; 1000];
        let mut new = old.clone();
        new[10] = 1;
        new[20] = 2; // within the merge gap of the first change
        new[900] = 3;
        let ops = file_ops("/f", &old, &new);
        assert_eq!(ops.len(), 2);
        match &ops[0] {
            EditOp::Patch { offset, bytes, .. } => {
                assert_eq!(*offset, 10);
                assert_eq!(bytes.len(), 11);
            }
            other => panic!("{other:?}"),
        }
        assert!(file_ops("/f", &old, &old).is_empty());
        let longer = vec![0u8; 1100];
        assert!(matches!(
            file_ops("/f", &old, &longer)[0],
            EditOp::Set { .. }
        ));
    }

    #[test]
    fn content_database_entries_replace_by_title_and_remove() {
        let a = (vec![1u8; 16], vec![0u8; 20]);
        let mut a2 = a.clone();
        a2.1 = vec![9u8; 20];
        let b = (
            {
                let mut k = vec![0u8; 16];
                k[0] = 2;
                k
            },
            vec![5u8; 8],
        );
        let db = ncmdb::build_imkv_ordered(std::slice::from_ref(&a));
        let merged = ncm_upsert(&db, &[b.clone(), a2.clone()]).unwrap();
        let entries = ncmdb::parse_imkv(&merged).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.contains(&a2) && entries.contains(&b));
        let removed = ncm_remove(&merged, u64le(&a.0, 0)).unwrap();
        assert_eq!(ncmdb::parse_imkv(&removed).unwrap(), vec![b]);
    }

    fn index_with(entries: &[(u64, u64, u64)], counter: u64) -> NsIndex {
        let mut raw = vec![0u8; NS_INDEX_SIZE];
        raw[..8].copy_from_slice(&counter.to_le_bytes());
        raw[8..16].copy_from_slice(&(entries.len() as u64).to_le_bytes());
        let mut index = NsIndex::parse(&raw).unwrap();
        index.entries = entries.to_vec();
        NsIndex::parse(&index.to_bytes()).unwrap()
    }

    #[test]
    fn a_removal_keeps_the_header_stats_stamps_the_time_and_resets_the_counter_byte() {
        let mut v = NsValue::new(100);
        v.upsert(rec(0x01005d100807a000, 0, 0x80));
        v.upsert(rec(0x01005d100807a800, 65536, 0x81));
        v.upsert(rec(0x01005d100807b001, 0, 0x82));
        v.set_revision(2);
        v.header[0x10..0x18].copy_from_slice(&[9, 8, 7, 6, 5, 4, 3, 2]); // play statistics
        assert_eq!(v.latest_patch_version(), 65536);
        assert!(v.remove(0x01005d100807b001));
        v.note_removal(0x6b0905e2);
        assert_eq!(v.revision(), 1);
        assert_eq!(&v.header[0x68..0x6c], &0x6b0905e2u32.to_le_bytes());
        assert_eq!(
            &v.header[0x10..0x18],
            &[9, 8, 7, 6, 5, 4, 3, 2],
            "statistics are kept"
        );
        assert_eq!(v.to_bytes().len(), NS_RECORD_HEADER + 2 * NS_RECORD_SIZE);
        assert!(v.remove(0x01005d100807a800));
        assert_eq!(v.latest_patch_version(), 0);
    }

    #[test]
    fn deleting_a_whole_application_removes_its_entry_and_raises_the_counter_by_three() {
        let mut index = index_with(
            &[(0xaa, 0x210, 8668), (0xbb, 1, 8645), (0xcc, 0x210, 8601)],
            8668,
        );
        assert!(index.note_deletion(0xbb));
        assert_eq!(
            index.entries,
            vec![(0xaa, 0x210, 8668), (0xcc, 0x210, 8601)]
        );
        assert_eq!(index.counter, 8671);
        let before = index.clone();
        assert!(!index.note_deletion(0xdd));
        assert_eq!(index, before);
    }

    #[test]
    fn a_removal_moves_the_index_entry_behind_the_launched_one_and_sets_event_3() {
        // Lab round 6, step 1: position 2 -> 1, flags 0x1 -> 0x3, counter = header + 5, header + 2.
        let mut index = index_with(
            &[(0xaa, 0x210, 8648), (0xbb, 1, 8645), (0xcc, 1, 8637)],
            8648,
        );
        assert!(index.note_removal(0xcc));
        assert_eq!(
            index.entries,
            vec![(0xaa, 0x210, 8648), (0xcc, 3, 8653), (0xbb, 1, 8645)]
        );
        assert_eq!(index.counter, 8655);
        // Only an event byte of 1 becomes 3, extra flag bits (0x200) are kept, other event values
        // (0x10) are left alone; an entry already at position 0 stays there.
        let mut launched = index_with(&[(0xaa, 0x210, 8648), (0xbb, 0x201, 8645)], 8648);
        assert!(launched.note_removal(0xaa));
        assert_eq!(launched.entries[0], (0xaa, 0x210, 8653));
        assert!(launched.note_removal(0xbb));
        assert_eq!(launched.entries[1], (0xbb, 0x203, 8660));
        // A step-2 style second removal keeps flags 0x3.
        let mut again = index_with(&[(0xaa, 0x210, 8655), (0xcc, 3, 8653)], 8655);
        assert!(again.note_removal(0xcc));
        assert_eq!(again.entries[1], (0xcc, 3, 8660));
        assert_eq!(again.counter, 8662);
        // An application that is not indexed changes nothing.
        let before = again.clone();
        assert!(!again.note_removal(0xdd));
        assert_eq!(again, before);
    }

    #[test]
    fn upserting_an_update_replaces_its_existing_database_entry_in_place() {
        let key = |version: u32| {
            let mut k = Vec::new();
            k.extend_from_slice(&0x01005d100807a800u64.to_le_bytes());
            k.extend_from_slice(&version.to_le_bytes());
            k.push(0x81);
            k.extend_from_slice(&[0, 0, 0]);
            k
        };
        // The entry as a homebrew installer wrote it (no extended data) ...
        let old_value = vec![24, 0, 2, 0, 0, 0, 0, 0, 9, 9, 9];
        let db = ncm_upsert(
            &ncmdb::build_imkv_ordered(&[]),
            &[(key(65536), old_value.clone())],
        )
        .unwrap();
        // ... is replaced by the corrected one (same key: a reinstall of the same version).
        let mut new_value = old_value.clone();
        new_value.extend_from_slice(&[7u8; 180]);
        let db = ncm_upsert(&db, &[(key(65536), new_value.clone())]).unwrap();
        let entries = ncmdb::parse_imkv(&db).unwrap();
        assert_eq!(entries.len(), 1, "replaced, not duplicated");
        assert_eq!(entries[0].1, new_value);
        // A newer version of the update replaces the older entry too.
        let db = ncm_upsert(&db, &[(key(131072), new_value.clone())]).unwrap();
        let entries = ncmdb::parse_imkv(&db).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(&entries[0].0[8..12], &131072u32.to_le_bytes());
    }
    #[test]
    fn a_finished_move_sets_the_event_and_counters_like_the_console_did() {
        // Pokemon Quest (3 records, never launched, position 0): flags 0x1 -> 0xf, header
        // 8868 -> 8873 and the entry's counter becomes the new header counter.
        let mut index = index_with(&[(0xaa, 1, 8865), (0xbb, 0x210, 8800)], 8868);
        assert!(index.note_move_done(0xaa, 3));
        assert_eq!(index.entries, vec![(0xaa, 0xf, 8873), (0xbb, 0x210, 8800)]);
        assert_eq!(index.counter, 8873);
        // Big Pharma (1 record, launched: flags 0x210): 0x210 -> 0xf, 8730 -> 8733.
        let mut launched = index_with(&[(0xaa, 0x210, 8730)], 8730);
        assert!(launched.note_move_done(0xaa, 1));
        assert_eq!(launched.entries, vec![(0xaa, 0xf, 8733)]);
        assert_eq!(launched.counter, 8733);
        // An interrupted move left 0xc; finishing it makes 0xf.
        let mut interrupted = index_with(&[(0xaa, 0xc, 100)], 103);
        assert!(interrupted.note_move_done(0xaa, 2));
        assert_eq!(interrupted.flags_of(0xaa), Some(0xf));
        // An entry deeper in the list moves to position 1; an unindexed one changes nothing.
        let mut deep = index_with(&[(0xaa, 0x210, 9), (0xbb, 1, 8), (0xcc, 1, 7)], 9);
        assert!(deep.note_move_done(0xcc, 1));
        assert_eq!(deep.entries[1].0, 0xcc);
        let before = deep.clone();
        assert!(!deep.note_move_done(0xdd, 1));
        assert_eq!(deep, before);
    }

    #[test]
    fn the_storage_flip_and_the_update_field_clear_touch_only_what_they_name() {
        let mut value = NsValue::new(77);
        for (id, kind) in [(0x1000u64, 0x80u8), (0x1800, 0x81), (0x2001, 0x82)] {
            value.upsert(StorageRecord {
                title_id: id,
                version: 0,
                meta_type: kind,
                install_type: 0,
                storage_id: 4,
            });
        }
        value.header[0x10..0x18].copy_from_slice(&0x1800u64.to_le_bytes());
        let before = value.to_bytes();
        assert_eq!(value.storage_of(0x1800), Some(4));
        assert!(value.set_storage(0x1800, 5));
        assert!(!value.set_storage(0x1800, 5), "already there");
        assert!(!value.set_storage(0x9999, 5), "no such record");
        let flipped = value.to_bytes();
        let differing: Vec<usize> = (0..before.len())
            .filter(|i| before[*i] != flipped[*i])
            .collect();
        // Exactly the storage byte of the second record changes.
        assert_eq!(differing, vec![NS_RECORD_HEADER + NS_RECORD_SIZE + 16]);
        assert!(value.clear_update_field());
        assert!(!value.clear_update_field(), "already zero");
        assert_eq!(&value.header[0x10..0x18], &[0u8; 8]);
        assert_eq!(value.header[0x68..0x6c], 77u32.to_le_bytes());
    }
}
