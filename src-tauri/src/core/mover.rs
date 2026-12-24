// ./src-tauri/src/core/mover.rs
//! Moves an installed application between the console storage (NAND USER) and the memory card, the
//! way the console does it (docs/FORMATS.md 'Lab round 7' and the move sections after it), and
//! finishes or undoes a move that was interrupted.
//! Operational Notes: one engine, `run`, makes an application live entirely on the destination
//! storage. It is a state machine that looks at what exists, never at what a previous run meant to
//! do, so the same code serves a fresh move, a rerun after a crash, a roll forward and a roll back:
//! per record (base, update, extra content) it copies the content files to the destination (hashing
//! the original bytes, refusing on a content id mismatch), reads the copy back, adds the content
//! list entry to the destination database (the same value), flips the storage id in the ns record,
//! deletes the source files and removes the source's content list entry. The last flip also clears
//! the update-information field of the record header and sets the menu entry's flag word to 0xf.
//! Source files are only deleted after a verified copy exists on the destination, and a content file
//! another application still lists is never deleted. Tickets, the version list and the required
//! versions are never touched. Everything the engine needs from the card goes through the `World`
//! trait: `RealWorld` reads and writes an emuMMC image (or a copy-on-write overlay for a delta) and
//! a mounted SD folder; the tests run the same engine against an in-memory world and cut the power
//! at every step.
use super::cardhealth::Storage;
use super::installer::{
    Image, SAVE_NCM, SAVE_NS, copy_nca_from, delete_nca, edit_save, hash_dir, hex, kvs_path,
    read_save, set_archive_bits,
};
use super::nand;
use super::ncmdb;
use super::savefs::EditOp;
use super::sdinstall::{SD_STORAGE_ID, SdTarget, inventory_with_sd, refuse_main_card};
use super::titleops::{self as ops, NsIndex, NsValue};
use super::titles::{self, StorageRecord};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::io::Read;
use std::path::Path;

/// Storage id of the console's user storage in ns records.
const CONSOLE_STORAGE_ID: u8 = 4;

type DbEntry = (Vec<u8>, Vec<u8>);

fn other(side: Storage) -> Storage {
    match side {
        Storage::Console => Storage::Card,
        Storage::Card => Storage::Console,
    }
}

fn storage_id(side: Storage) -> u8 {
    match side {
        Storage::Console => CONSOLE_STORAGE_ID,
        Storage::Card => SD_STORAGE_ID,
    }
}

fn name(side: Storage) -> &'static str {
    match side {
        Storage::Console => "console storage",
        Storage::Card => "memory card",
    }
}

// ---------------------------------------------------------------------------------------------
// The world the engine acts on

/// How much of a content file a storage holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    Missing,
    /// Something is there (an empty folder, an interrupted copy) but not the whole file.
    Partial,
    Complete,
}

/// Everything the engine reads from and writes to. Reads never change anything.
pub(crate) trait World {
    fn ns_value(&self, app: u64) -> Result<NsValue>;
    fn ns_index(&self) -> Result<NsIndex>;
    /// The `(key, value)` entries of one storage's content database.
    fn db_entries(&self, side: Storage) -> Result<Vec<DbEntry>>;
    fn presence(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<Presence>;
    /// Reads the file back and checks its length and that it hashes to its content id.
    fn verify(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<bool>;
    /// True when changes to the console storage's records and files can be made in this run.
    fn can_write_console(&self) -> bool;
    /// True when deleting source files on `side` must wait for a later run (the console storage
    /// changes of this run only exist in a delta file, which has not been applied yet).
    fn defers_cleanup(&self, side: Storage) -> bool;

    /// Copies one file: the source bytes are hashed while they are read and nothing is left on the
    /// destination when they do not hash to the content id.
    fn copy(&mut self, from: Storage, to: Storage, id: &[u8; 16], size: u64) -> Result<()>;
    /// Deletes one file (and its folder); false when there was nothing.
    fn delete(&mut self, side: Storage, id: &[u8; 16]) -> Result<bool>;
    fn db_put(&mut self, side: Storage, entry: &DbEntry) -> Result<()>;
    fn db_remove(&mut self, side: Storage, title_id: u64) -> Result<()>;
    /// Edits one application's ns record and the ns index in one commit.
    fn ns_edit(
        &mut self,
        app: u64,
        edit: &mut dyn FnMut(&mut NsValue, &mut NsIndex) -> Result<()>,
    ) -> Result<()>;
}

// ---------------------------------------------------------------------------------------------
// What the engine reports

#[derive(Debug, Clone, Copy)]
pub struct MoveOptions {
    /// Read every copy back from the destination and check its hash before anything is deleted
    /// from the source (default). Switching it off saves one read of the data but trusts the write.
    pub verify_readback: bool,
}

impl Default for MoveOptions {
    fn default() -> Self {
        Self {
            verify_readback: true,
        }
    }
}

/// One thing a move still has to do.
#[derive(Debug, Clone, Serialize)]
pub struct PendingStep {
    pub record: Option<String>,
    /// `copy_content`, `destination_db_add`, `ns_storage_flip`, `source_delete`, `source_db_remove`,
    /// `header_field_clear`, `index_event`.
    pub kind: &'static str,
    pub description: String,
    #[serde(skip)]
    touches_console: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MoveReport {
    pub application_id: String,
    pub to: &'static str,
    pub files_copied: usize,
    pub files_reused: usize,
    pub files_deleted: usize,
    pub bytes_copied: u64,
    pub records_flipped: usize,
    /// The record header field was cleared and the menu flag word set to 0xf in this run.
    pub completed: bool,
    /// Source files and the source content list entries are left for a later run (the console
    /// storage changes of this run are in a delta file that has to be applied first).
    pub source_cleanup_pending: bool,
    pub steps: Vec<String>,
}

impl MoveReport {
    fn log(&mut self, step: String) {
        eprintln!("[done] {step}");
        self.steps.push(step);
    }
}

// ---------------------------------------------------------------------------------------------
// Reading the application

struct Part {
    title_id: u64,
    meta_type: u8,
    /// The content list entry to put on the destination (the source's, else the destination's).
    entry: DbEntry,
    contents: Vec<([u8; 16], u64)>,
    storage_id: u8,
    /// The destination's content list already has an entry for this record (it is kept as it is).
    in_dest: bool,
}

struct Gathered {
    parts: Vec<Part>,
    from_db: Vec<DbEntry>,
}

fn key_title(key: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(key.get(..8)?.try_into().ok()?))
}

/// The entry whose key is exactly the record's (title, version, type).
fn find_exact<'a>(db: &'a [DbEntry], record: &StorageRecord) -> Option<&'a DbEntry> {
    db.iter().find(|(key, _)| {
        key.len() >= 13
            && key_title(key) == Some(record.title_id)
            && key[8..12] == record.version.to_le_bytes()
            && key[12] == record.meta_type
    })
}

/// The entry of a record: an exact (title, version, type) match, else any entry of the title.
fn find_entry<'a>(db: &'a [DbEntry], record: &StorageRecord) -> Option<&'a DbEntry> {
    find_exact(db, record).or_else(|| {
        db.iter()
            .find(|(key, _)| key_title(key) == Some(record.title_id))
    })
}

/// The content files an entry lists: `(content id, size)`.
pub(crate) fn content_infos(value: &[u8]) -> Result<Vec<([u8; 16], u64)>> {
    if value.len() < 8 {
        bail!("a content list entry is shorter than its header");
    }
    let ext = u16::from_le_bytes([value[0], value[1]]) as usize;
    let count = u16::from_le_bytes([value[2], value[3]]) as usize;
    (0..count)
        .map(|i| {
            let at = 8 + ext + i * 24;
            let record = value
                .get(at..at + 24)
                .ok_or_else(|| anyhow!("a content list entry is shorter than its file list"))?;
            let mut size = [0u8; 8];
            size[..6].copy_from_slice(&record[16..22]);
            Ok((record[..16].try_into()?, u64::from_le_bytes(size)))
        })
        .collect()
}

fn gather(world: &dyn World, app: u64, to: Storage) -> Result<Gathered> {
    let ns = world.ns_value(app)?;
    if ns.records.is_empty() {
        bail!("{app:016x} has no records: there is nothing to move");
    }
    let from = other(to);
    let from_db = world.db_entries(from)?;
    let to_db = world.db_entries(to)?;
    let mut parts = Vec::new();
    for record in &ns.records {
        if record.storage_id != CONSOLE_STORAGE_ID && record.storage_id != SD_STORAGE_ID {
            bail!(
                "{:016x} is recorded on storage {} (not the console storage or the memory card); moving it is not supported",
                record.title_id,
                record.storage_id
            );
        }
        // An entry the destination already has is kept as it is (it may be the original of a move
        // that is being undone); otherwise the source's entry is copied.
        let exact_to = find_exact(&to_db, record);
        let entry = exact_to
            .or_else(|| find_entry(&from_db, record))
            .or_else(|| find_entry(&to_db, record))
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "{:016x} ({}) has no content list entry on either storage; it cannot be moved",
                    record.title_id,
                    titles::kind_of(record.meta_type)
                )
            })?;
        let contents = content_infos(&entry.1)?;
        parts.push(Part {
            title_id: record.title_id,
            meta_type: record.meta_type,
            entry,
            contents,
            storage_id: record.storage_id,
            in_dest: exact_to.is_some(),
        });
    }
    parts.sort_by_key(|p| (p.meta_type, p.title_id));
    Ok(Gathered { parts, from_db })
}

fn has_entry_of(db: &[DbEntry], title_id: u64) -> bool {
    db.iter().any(|(key, _)| key_title(key) == Some(title_id))
}

/// Content ids that entries of OTHER applications (anything but `titles`) still list: those files
/// stay where they are.
fn used_by_others(db: &[DbEntry], titles: &BTreeSet<u64>) -> HashSet<[u8; 16]> {
    db.iter()
        .filter(|(key, _)| key_title(key).is_none_or(|t| !titles.contains(&t)))
        .filter_map(|(_, value)| content_infos(value).ok())
        .flatten()
        .map(|(id, _)| id)
        .collect()
}

fn titles_of(g: &Gathered) -> BTreeSet<u64> {
    g.parts.iter().map(|p| p.title_id).collect()
}

fn kind(part: &Part) -> &'static str {
    titles::kind_of(part.meta_type)
}

// ---------------------------------------------------------------------------------------------
// What is left to do (read-only)

fn pending_steps(
    world: &dyn World,
    app: u64,
    g: &Gathered,
    to: Storage,
) -> Result<Vec<PendingStep>> {
    let from = other(to);
    let defer = world.defers_cleanup(from);
    let others = used_by_others(&g.from_db, &titles_of(g));
    let mut steps = Vec::new();
    let mut seen = HashSet::new();
    let mut flips = 0;
    let mut cleanup = false;
    for part in &g.parts {
        let record = Some(format!("{:016x}", part.title_id));
        let mut to_copy = 0;
        for (id, size) in &part.contents {
            if seen.insert(*id) && world.presence(to, id, *size)? != Presence::Complete {
                to_copy += 1;
            }
        }
        if to_copy > 0 {
            steps.push(PendingStep {
                record: record.clone(),
                kind: "copy_content",
                description: format!(
                    "copy {to_copy} game file(s) of {} {:016x} to the {}",
                    kind(part),
                    part.title_id,
                    name(to)
                ),
                touches_console: to == Storage::Console,
            });
        }
        if !part.in_dest {
            steps.push(PendingStep {
                record: record.clone(),
                kind: "destination_db_add",
                description: format!(
                    "add {:016x} to the {}'s content list",
                    part.title_id,
                    name(to)
                ),
                touches_console: to == Storage::Console,
            });
        }
        if part.storage_id != storage_id(to) {
            flips += 1;
            steps.push(PendingStep {
                record: record.clone(),
                kind: "ns_storage_flip",
                description: format!(
                    "record {:016x} as stored on the {} in the console's application record",
                    part.title_id,
                    name(to)
                ),
                touches_console: true,
            });
        }
        let mut leftovers = 0;
        for (id, size) in &part.contents {
            if !others.contains(id) && world.presence(from, id, *size)? != Presence::Missing {
                leftovers += 1;
            }
        }
        if leftovers > 0 {
            cleanup = true;
            steps.push(PendingStep {
                record: record.clone(),
                kind: "source_delete",
                description: format!(
                    "delete {leftovers} game file(s) of {:016x} from the {}{}",
                    part.title_id,
                    name(from),
                    if defer {
                        " (in a later run, after the delta is applied)"
                    } else {
                        ""
                    }
                ),
                touches_console: from == Storage::Console,
            });
        }
        if has_entry_of(&g.from_db, part.title_id) {
            cleanup = true;
            steps.push(PendingStep {
                record,
                kind: "source_db_remove",
                description: format!(
                    "remove {:016x} from the {}'s content list{}",
                    part.title_id,
                    name(from),
                    if defer {
                        " (in a later run, after the delta is applied)"
                    } else {
                        ""
                    }
                ),
                touches_console: from == Storage::Console,
            });
        }
    }
    let unfinished = world
        .ns_index()?
        .flags_of(app)
        .is_some_and(|flags| flags & 0xf == 0xc);
    if flips > 0 || (cleanup && !defer && unfinished) {
        steps.push(PendingStep {
            record: None,
            kind: "header_field_clear",
            description: "clear the update-information field in the application record header"
                .into(),
            touches_console: true,
        });
        steps.push(PendingStep {
            record: None,
            kind: "index_event",
            description: "set the game's menu flag word to finished (0xf)".into(),
            touches_console: true,
        });
    }
    Ok(steps)
}

// ---------------------------------------------------------------------------------------------
// The engine

/// Makes `app` live entirely on `to`. Safe to run again after any interruption.
pub(crate) fn run(
    world: &mut dyn World,
    app: u64,
    to: Storage,
    options: &MoveOptions,
) -> Result<MoveReport> {
    let from = other(to);
    let g = gather(world, app, to)?;
    let pending = pending_steps(world, app, &g, to)?;
    if pending.iter().any(|p| p.touches_console) && !world.can_write_console() {
        bail!(
            "this move has to change the console storage, which cannot be written in this run: use --delta-out (or an image file) for the console side"
        );
    }
    let mut report = MoveReport {
        application_id: format!("{app:016x}"),
        to: name(to),
        ..MoveReport::default()
    };
    let defer = world.defers_cleanup(from);
    let titles = titles_of(&g);
    let total = g.parts.len();
    let mut flips_left = g
        .parts
        .iter()
        .filter(|p| p.storage_id != storage_id(to))
        .count();
    let mut cleaned = false;
    let mut seen = HashSet::new();
    for part in &g.parts {
        let label = format!("{} {:016x}", kind(part), part.title_id);
        // 1. The content files, verified on the destination.
        for (id, size) in &part.contents {
            if seen.insert(*id) {
                ensure_content(world, from, to, id, *size, options, &mut report)?;
            }
        }
        // 2. The destination's content list.
        if !part.in_dest {
            world.db_put(to, &part.entry)?;
            report.log(format!("{label}: added to the {}'s content list", name(to)));
        }
        // 3. The storage flip; the last one also finishes the application's record and menu entry.
        if part.storage_id != storage_id(to) {
            flips_left -= 1;
            let last = flips_left == 0;
            let (title_id, destination) = (part.title_id, storage_id(to));
            world.ns_edit(app, &mut |value, index| {
                value.set_storage(title_id, destination);
                if last {
                    value.clear_update_field();
                    index.note_move_done(app, total);
                }
                Ok(())
            })?;
            report.records_flipped += 1;
            report.completed |= last;
            report.log(format!(
                "{label}: recorded on the {}{}",
                name(to),
                if last {
                    "; update information cleared, menu entry marked finished"
                } else {
                    ""
                }
            ));
        }
        // 4. The source: its files, then its content list entry.
        if defer {
            report.source_cleanup_pending |= source_leftovers(world, from, &g, part)?;
        } else {
            cleaned |= clean_source(world, from, &titles, part, &label, &mut report)?;
        }
    }
    // A move the console left unfinished (menu flag 0xc) and that only needed its source cleaned up:
    // finishing it marks the entry finished.
    if cleaned
        && report.records_flipped == 0
        && world
            .ns_index()?
            .flags_of(app)
            .is_some_and(|flags| flags & 0xf == 0xc)
    {
        world.ns_edit(app, &mut |value, index| {
            value.clear_update_field();
            index.note_move_done(app, total);
            Ok(())
        })?;
        report.completed = true;
        report.log("menu entry marked finished".into());
    }
    Ok(report)
}

/// True when the source still holds files or a content list entry of `part`.
fn source_leftovers(world: &dyn World, from: Storage, g: &Gathered, part: &Part) -> Result<bool> {
    let others = used_by_others(&g.from_db, &titles_of(g));
    for (id, size) in &part.contents {
        if !others.contains(id) && world.presence(from, id, *size)? != Presence::Missing {
            return Ok(true);
        }
    }
    Ok(has_entry_of(&g.from_db, part.title_id))
}

/// Makes sure `id` is a verified copy on `to`, copying it from `from` when it is not.
fn ensure_content(
    world: &mut dyn World,
    from: Storage,
    to: Storage,
    id: &[u8; 16],
    size: u64,
    options: &MoveOptions,
    report: &mut MoveReport,
) -> Result<()> {
    let present = world.presence(to, id, size)?;
    if present == Presence::Complete && world.verify(to, id, size)? {
        report.files_reused += 1;
        return Ok(());
    }
    // Only touch the destination's leftovers once a good source copy is known to exist.
    if world.presence(from, id, size)? != Presence::Complete {
        bail!(
            "game file {} is not complete on the {} and there is no complete copy on the {}: nothing was changed for it",
            hex(id),
            name(to),
            name(from)
        );
    }
    if present != Presence::Missing {
        world.delete(to, id)?;
    }
    world.copy(from, to, id, size)?;
    if options.verify_readback && !world.verify(to, id, size)? {
        let _ = world.delete(to, id);
        bail!(
            "game file {} reads back wrongly from the {}: the copy was removed and the {} was not changed",
            hex(id),
            name(to),
            name(from)
        );
    }
    report.files_copied += 1;
    report.bytes_copied += size;
    report.log(format!(
        "copied {} ({size} bytes) to the {}",
        hex(id),
        name(to)
    ));
    Ok(())
}

/// Deletes the source files of `part` that no other application lists, then its source content list
/// entry. True when anything was removed.
fn clean_source(
    world: &mut dyn World,
    from: Storage,
    titles: &BTreeSet<u64>,
    part: &Part,
    label: &str,
    report: &mut MoveReport,
) -> Result<bool> {
    let mut did = false;
    let others = used_by_others(&world.db_entries(from)?, titles);
    let mut deleted = 0;
    for (id, size) in &part.contents {
        if others.contains(id) || world.presence(from, id, *size)? == Presence::Missing {
            continue;
        }
        if world.delete(from, id)? {
            deleted += 1;
        }
    }
    if deleted > 0 {
        report.files_deleted += deleted;
        report.log(format!(
            "{label}: deleted {deleted} game file(s) from the {}",
            name(from)
        ));
        did = true;
    }
    if has_entry_of(&world.db_entries(from)?, part.title_id) {
        world.db_remove(from, part.title_id)?;
        report.log(format!(
            "{label}: removed from the {}'s content list",
            name(from)
        ));
        did = true;
    }
    Ok(did)
}

// ---------------------------------------------------------------------------------------------
// The real card: an emuMMC image (or overlay) and a mounted SD folder

/// Chains the part files of a console-storage content folder (`00`, `01`, ...) into one reader.
struct PartsReader<'a> {
    files: Vec<Box<dyn Read + 'a>>,
    at: usize,
}

impl Read for PartsReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        while self.at < self.files.len() {
            let n = self.files[self.at].read(buffer)?;
            if n > 0 || buffer.is_empty() {
                return Ok(n);
            }
            self.at += 1;
        }
        Ok(0)
    }
}

/// Everything a move on a real card needs.
pub struct MoveJob<'a> {
    pub image: &'a Image<'a>,
    pub target: &'a SdTarget,
    pub sd_root: &'a Path,
    pub timestamp: u32,
    /// False when the image can only be read (a card without `--delta-out`): the run then only does
    /// what needs no change to the console storage (for example the card cleanup after a delta).
    pub nand_writable: bool,
}

struct RealWorld<'a> {
    job: &'a MoveJob<'a>,
    mac: [u8; 16],
}

impl<'a> RealWorld<'a> {
    fn new(job: &'a MoveJob<'a>) -> Result<Self> {
        let mac: [u8; 16] = job
            .image
            .keys
            .get("save_mac_key", 16)?
            .try_into()
            .map_err(|_| anyhow!("save_mac_key has the wrong length"))?;
        Ok(Self { job, mac })
    }

    /// Opens `Contents/registered` of USER (writable or not), runs `f`, and unmounts.
    fn with_registered<R>(
        &self,
        writable: bool,
        f: impl FnOnce(&fatfs::Dir<'_, nand::BisXtsRw<super::overlay::Device<'a>>>) -> Result<R>,
    ) -> Result<R> {
        let image = self.job.image;
        let device = if writable {
            if !self.job.nand_writable {
                bail!("the console storage cannot be written in this run (use --delta-out)");
            }
            image.open_rw_pub()?
        } else {
            image.open_ro()?
        };
        let volume = nand::open_partition_rw(device, image.base, image.keys, "USER")?;
        let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
            .map_err(|e| anyhow!("USER is not a readable FAT volume: {e:?}"))?;
        let result = {
            let registered = fs
                .root_dir()
                .open_dir("Contents/registered")
                .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;
            f(&registered)?
        };
        if writable {
            fs.unmount().map_err(|e| anyhow!("unmount USER: {e:?}"))?;
        }
        Ok(result)
    }

    fn nand_parts<'b>(
        registered: &'b fatfs::Dir<'_, nand::BisXtsRw<super::overlay::Device<'a>>>,
        id: &[u8; 16],
    ) -> Option<(PartsReader<'b>, u64)> {
        let folder = registered
            .open_dir(&hash_dir(id))
            .ok()?
            .open_dir(&format!("{}.nca", hex(id)))
            .ok()?;
        let mut names: Vec<(String, u64)> = folder
            .iter()
            .flatten()
            .filter(|e| e.file_name() != "." && e.file_name() != "..")
            .map(|e| (e.file_name(), e.len()))
            .collect();
        names.sort();
        let total = names.iter().map(|(_, len)| len).sum();
        let files = names
            .iter()
            .filter_map(|(file, _)| {
                folder
                    .open_file(file)
                    .ok()
                    .map(|f| Box::new(f) as Box<dyn Read + 'b>)
            })
            .collect();
        Some((PartsReader { files, at: 0 }, total))
    }

    fn ncm_entries_of_nand(&self) -> Result<Vec<DbEntry>> {
        let save = read_save(self.job.image, SAVE_NCM)?;
        ncmdb::parse_imkv(&save.read_file("/meta/imkvdb.arc")?)
    }
}

impl World for RealWorld<'_> {
    fn ns_value(&self, app: u64) -> Result<NsValue> {
        let save = read_save(self.job.image, SAVE_NS)?;
        NsValue::parse(
            &save
                .read_file(&kvs_path(app))
                .with_context(|| format!("{app:016x} has no application record on the console"))?,
        )
    }

    fn ns_index(&self) -> Result<NsIndex> {
        NsIndex::parse(&read_save(self.job.image, SAVE_NS)?.read_file("/index")?)
    }

    fn db_entries(&self, side: Storage) -> Result<Vec<DbEntry>> {
        match side {
            Storage::Console => self.ncm_entries_of_nand(),
            Storage::Card => self.job.target.db_entries(),
        }
    }

    fn presence(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<Presence> {
        match side {
            Storage::Card => {
                let target = self.job.target;
                Ok(if target.has_complete_nca(id, size) {
                    Presence::Complete
                } else if target.has_nca_folder(id) {
                    Presence::Partial
                } else {
                    Presence::Missing
                })
            }
            Storage::Console => self.with_registered(false, |registered| {
                Ok(match Self::nand_parts(registered, id) {
                    None => Presence::Missing,
                    Some((_, total)) if total == size => Presence::Complete,
                    Some(_) => Presence::Partial,
                })
            }),
        }
    }

    fn verify(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<bool> {
        match side {
            Storage::Card => self.job.target.verify_nca(id, size),
            Storage::Console => self.with_registered(false, |registered| {
                let Some((mut reader, total)) = Self::nand_parts(registered, id) else {
                    return Ok(false);
                };
                if total != size {
                    return Ok(false);
                }
                let mut hasher = Sha256::new();
                let mut buffer = vec![0u8; 1 << 20];
                loop {
                    let n = reader.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buffer[..n]);
                }
                Ok(hasher.finalize()[..16] == *id)
            }),
        }
    }

    fn can_write_console(&self) -> bool {
        self.job.nand_writable
    }

    fn defers_cleanup(&self, side: Storage) -> bool {
        side == Storage::Card && self.job.image.overlay.is_some()
    }

    fn copy(&mut self, from: Storage, to: Storage, id: &[u8; 16], size: u64) -> Result<()> {
        match (from, to) {
            (Storage::Console, Storage::Card) => self.with_registered(false, |registered| {
                let (reader, total) = Self::nand_parts(registered, id).ok_or_else(|| {
                    anyhow!("game file {} is not on the console storage", hex(id))
                })?;
                if total != size {
                    bail!("game file {} is incomplete on the console storage", hex(id));
                }
                self.job
                    .target
                    .write_nca_reader(id, size, || Ok(reader))
                    .map(|_| ())
            }),
            (Storage::Card, Storage::Console) => {
                self.with_registered(true, |registered| {
                    let mut reader = self.job.target.open_nca(id)?;
                    copy_nca_from(registered, id, size, &mut reader)?;
                    Ok(())
                })?;
                let hashes = BTreeSet::from([hash_dir(id)]);
                set_archive_bits(self.job.image, &hashes)?;
                Ok(())
            }
            _ => bail!("a move goes between the two storages"),
        }
    }

    fn delete(&mut self, side: Storage, id: &[u8; 16]) -> Result<bool> {
        match side {
            Storage::Card => self.job.target.delete_nca(id),
            Storage::Console => self.with_registered(true, |registered| delete_nca(registered, id)),
        }
    }

    fn db_put(&mut self, side: Storage, entry: &DbEntry) -> Result<()> {
        match side {
            Storage::Card => {
                self.job
                    .target
                    .db_upsert(std::slice::from_ref(entry), self.job.timestamp)?;
            }
            Storage::Console => {
                if !self.job.nand_writable {
                    bail!("the console storage cannot be written in this run (use --delta-out)");
                }
                edit_save(
                    self.job.image,
                    SAVE_NCM,
                    &self.mac,
                    self.job.timestamp,
                    |c| {
                        let old = c.read_file("/meta/imkvdb.arc")?;
                        let new = ops::ncm_upsert(&old, std::slice::from_ref(entry))?;
                        Ok(ops::file_ops("/meta/imkvdb.arc", &old, &new))
                    },
                )?;
            }
        }
        Ok(())
    }

    fn db_remove(&mut self, side: Storage, title_id: u64) -> Result<()> {
        match side {
            Storage::Card => {
                self.job.target.db_remove(&[title_id], self.job.timestamp)?;
            }
            Storage::Console => {
                if !self.job.nand_writable {
                    bail!("the console storage cannot be written in this run (use --delta-out)");
                }
                edit_save(
                    self.job.image,
                    SAVE_NCM,
                    &self.mac,
                    self.job.timestamp,
                    |c| {
                        let old = c.read_file("/meta/imkvdb.arc")?;
                        let new = ops::ncm_remove(&old, title_id)?;
                        Ok(ops::file_ops("/meta/imkvdb.arc", &old, &new))
                    },
                )?;
            }
        }
        Ok(())
    }

    fn ns_edit(
        &mut self,
        app: u64,
        edit: &mut dyn FnMut(&mut NsValue, &mut NsIndex) -> Result<()>,
    ) -> Result<()> {
        if !self.job.nand_writable {
            bail!("the console storage cannot be written in this run (use --delta-out)");
        }
        edit_save(
            self.job.image,
            SAVE_NS,
            &self.mac,
            self.job.timestamp,
            |c| {
                let path = kvs_path(app);
                let (old_value, old_index) = (c.read_file(&path)?, c.read_file("/index")?);
                let mut value = NsValue::parse(&old_value)?;
                let mut index = NsIndex::parse(&old_index)?;
                edit(&mut value, &mut index)?;
                let mut operations: Vec<EditOp> =
                    ops::file_ops(&path, &old_value, &value.to_bytes());
                operations.extend(ops::file_ops("/index", &old_index, &index.to_bytes()));
                Ok(operations)
            },
        )?;
        Ok(())
    }
}

/// What a move of `app` to `to` still has to do on this card (read-only).
pub fn pending(job: &MoveJob<'_>, app: u64, to: Storage) -> Result<Vec<PendingStep>> {
    let world = RealWorld::new(job)?;
    let g = gather(&world, app, to)?;
    pending_steps(&world, app, &g, to)
}

/// Warnings of an inventory that are not about this application (a half-moved one explains its own).
fn foreign_warnings(inventory: &titles::Inventory, app: u64) -> Vec<String> {
    let id = format!("{app:016x}");
    let own: Vec<String> = inventory
        .apps
        .iter()
        .filter(|a| a.application_id == id)
        .flat_map(|a| a.records.iter().map(|r| r.title_id.clone()))
        .collect();
    inventory
        .warnings
        .iter()
        .filter(|w| !w.contains(&id) && !own.iter().any(|t| w.contains(t.as_str())))
        .cloned()
        .collect()
}

/// Moves (or finishes moving, or moves back) application `app` to `to` on a real card or image.
pub fn apply(
    job: &MoveJob<'_>,
    app: u64,
    to: Storage,
    options: &MoveOptions,
) -> Result<MoveReport> {
    if job.nand_writable {
        job.image.check_target()?;
    }
    refuse_main_card(job.sd_root)?;
    // The console's own records (the memory card's list is not needed for this check: titles that
    // live on another card are legitimately absent from it). Warnings about the application being
    // moved are expected in a half-moved state and tolerated.
    let before = job
        .image
        .inventory()
        .context("pre-flight consistency check")?;
    let unrelated = foreign_warnings(&before, app);
    if !unrelated.is_empty() {
        bail!(
            "pre-flight: the emuMMC is not consistent ({} warning(s) about other games, first: {}); refusing to write",
            unrelated.len(),
            unrelated[0]
        );
    }
    let mut world = RealWorld::new(job)?;
    let mut report = run(&mut world, app, to, options).map_err(|error| {
        error.context("the move stopped; run it again to continue, or use move-repair")
    })?;
    // Post-flight: every record of the application is on the destination, listed there.
    let after =
        inventory_with_sd(job.image, job.target).context("post-flight consistency check")?;
    let id = format!("{app:016x}");
    let listed = after
        .apps
        .iter()
        .find(|a| a.application_id == id)
        .ok_or_else(|| anyhow!("post-flight: {id} is no longer listed"))?;
    let destination = if to == Storage::Card {
        "sd card"
    } else {
        "built-in user"
    };
    if let Some(bad) = listed
        .records
        .iter()
        .find(|r| r.storage != destination || r.in_content_db != Some(true))
    {
        bail!(
            "post-flight: {} ({}) is not listed on the {} after the move",
            bad.title_id,
            bad.kind,
            name(to)
        );
    }
    let now = foreign_warnings(
        &job.image
            .inventory()
            .context("post-flight consistency check")?,
        app,
    );
    if !now.is_empty() {
        bail!(
            "post-flight: the emuMMC reports {} warning(s): {}",
            now.len(),
            now[0]
        );
    }
    report.log("post-flight consistency check passed".into());
    Ok(report)
}

#[cfg(test)]
mod tests;
