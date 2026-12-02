// ./src-tauri/src/core/lab.rs
//! Hardware-lab tooling in Rust: a read-only "light snapshot" of a test card (`lab-capture`) and a
//! decoded comparison of two snapshots (`lab-diff`).
//! Operational Notes: replaces the former `tools/lab/capture.sh` and `diff-capture.py`, so the labs need no
//! shell, Python or external tool (`lsblk`, `find`, `awk`). A capture holds every SYSTEM save of the
//! emuMMC, the names in the USER partition's `Contents/registered`, the card's `Nintendo` folder (SD
//! content, SD saves) and the installed-titles inventory; it takes minutes because no game data is hashed.
//! The diff decodes the records the installer cares about (ns application records and index, version
//! lists, ES tickets, content databases) and reports what changed. Nothing here ever writes a card;
//! capture output goes to a new owner-only folder. The text rendering of `lab-diff` is byte-for-byte the
//! output of the Python script it replaced (checked on the real captures), so earlier notes stay valid.
use super::fatraw;
use super::nand::{self, Keys};
use super::savefs::SaveContainer;
use super::{sdstorage, titles};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The label of the user's main card: never captured (a lab card is a test card).
pub const MAIN_CARD_LABEL: &str = crate::core::guard::MAIN_CARD_LABEL;

// ---------------------------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------------------------

pub struct CaptureOptions<'a> {
    /// The emuMMC device or image file (already resolved from `card:LABEL`).
    pub image: &'a Path,
    pub base_offset: u64,
    pub keys: &'a Keys,
    pub out: &'a Path,
    /// The mounted SD card root, when the SD side should be captured too.
    pub sd_root: Option<&'a Path>,
    /// The label the card was addressed by, when known (refused when it is the main card's).
    pub card_label: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureReport {
    pub out: String,
    pub saves: usize,
    pub user_registered: usize,
    pub sd_files: Option<usize>,
}

#[cfg(unix)]
fn private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .with_context(|| format!("Unable to create {}", path.display()))
}

#[cfg(not(unix))]
fn private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).with_context(|| format!("Unable to create {}", path.display()))
}

/// A new owner-only file (refuses to overwrite).
fn private_file(path: &Path) -> Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .with_context(|| format!("Unable to create {}", path.display()))
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    private_file(path)?.write_all(data)?;
    Ok(())
}

/// Names (`8000000000000040` ...) of the files in the SYSTEM partition's `save` directory.
/// The NAND of a card or image as one readable device: the joined files of a file-based emuMMC, or the file or device itself.
fn open_nand(image: &Path) -> Result<nand::SplitImage> {
    let store = super::nandstore::open_single_or_set(image)
        .with_context(|| format!("Unable to read {}", image.display()))?;
    Ok(nand::SplitImage::from_store(store))
}

fn system_save_names(image: &Path, base: u64, keys: &Keys) -> Result<Vec<String>> {
    let file = open_nand(image)?;
    let mut volume = nand::open_partition_rw(file, base, keys, "SYSTEM")?;
    let mut names: Vec<String> = fatraw::list_attributes(&mut volume, &["save"])?
        .into_iter()
        .filter(|(name, attribute)| *attribute == 0x20 && name.len() == 16)
        .map(|(name, _)| name)
        .collect();
    names.sort();
    Ok(names)
}

/// `Contents/registered/<hash dir>/<entry>` names of the USER partition, as `dir/entry` lines.
fn user_registered(image: &Path, base: u64, keys: &Keys) -> Result<Vec<String>> {
    let file = open_nand(image)?;
    let mut volume = nand::open_partition_rw(file, base, keys, "USER")?;
    let dirs: Vec<String> = fatraw::list_attributes(&mut volume, &["Contents", "registered"])?
        .into_iter()
        .filter(|(name, attribute)| *attribute == 0x10 && !name.chars().all(|c| c == '.'))
        .map(|(name, _)| name)
        .collect();
    let mut lines = Vec::new();
    for dir in dirs {
        for (name, _) in fatraw::list_attributes(&mut volume, &["Contents", "registered", &dir])? {
            if !name.chars().all(|c| c == '.') {
                lines.push(format!("{dir}/{name}"));
            }
        }
    }
    lines.sort();
    Ok(lines)
}

/// Plain-text rendering of an inventory (the format `installed-titles` prints).
pub fn render_inventory(inventory: &titles::Inventory) -> String {
    let mut out = String::new();
    for app in &inventory.apps {
        out.push_str(&format!(
            "{}  (registered {}, listed v{}, requires v{})\n",
            app.application_id,
            app.registered_at,
            app.listed_version.map_or("-".into(), |v| v.to_string()),
            app.required_version.map_or("-".into(), |v| v.to_string())
        ));
        for r in &app.records {
            out.push_str(&format!(
                "    {} {:<11} v{:<8} {:<14} {} NCA(s){}{}\n",
                r.title_id,
                r.kind,
                r.version,
                r.storage,
                r.contents.len(),
                if r.in_content_db == Some(false) {
                    "  [NOT IN CONTENT DB]"
                } else {
                    ""
                },
                r.ticket.as_ref().map_or(String::new(), |t| format!(
                    "  ticket slot {} ({})",
                    t.slot, t.key_type
                ))
            ));
        }
    }
    out.push_str(&format!(
        "\n{} application(s), {} ticket(s)\n",
        inventory.apps.len(),
        inventory.ticket_count
    ));
    for w in &inventory.warnings {
        out.push_str(&format!("warning: {w}\n"));
    }
    for u in &inventory.unreferenced_content_meta {
        out.push_str(&format!("unreferenced content meta: {u}\n"));
    }
    out
}

fn copy_private(from: &Path, to: &Path) -> Result<()> {
    let mut input = File::open(from)?;
    let mut output = private_file(to)?;
    std::io::copy(&mut input, &mut output)?;
    Ok(())
}

/// Takes a light snapshot of a test card. `progress` receives one line per stage.
pub fn capture(opts: &CaptureOptions, progress: &mut dyn FnMut(&str)) -> Result<CaptureReport> {
    if opts
        .card_label
        .is_some_and(|l| l.eq_ignore_ascii_case(MAIN_CARD_LABEL))
    {
        bail!("Refusing the main card label ({MAIN_CARD_LABEL}): captures are for test cards");
    }
    if opts.out.exists() {
        bail!("{} already exists; choose a new folder", opts.out.display());
    }
    let saves_dir = opts.out.join("saves");
    private_dir(&saves_dir)?;
    private_dir(&opts.out.join("sd"))?;

    // 1. SYSTEM saves, streamed one at a time.
    let names = system_save_names(opts.image, opts.base_offset, opts.keys)?;
    let file = open_nand(opts.image)?;
    nand::with_partition_files(file, opts.base_offset, opts.keys, "SYSTEM", |files| {
        for name in &names {
            let mut out =
                std::io::BufWriter::new(private_file(&saves_dir.join(format!("save_{name}")))?);
            files.read_file(&format!("/save/{name}"), &mut |chunk| {
                out.write_all(chunk)?;
                Ok(())
            })?;
            out.flush()?;
        }
        Ok(())
    })?;
    progress(&format!("saves: {}", names.len()));

    // 2. USER registered content (names only).
    let registered = user_registered(opts.image, opts.base_offset, opts.keys)?;
    let mut text = registered.join("\n");
    if !registered.is_empty() {
        text.push('\n');
    }
    write_private(&opts.out.join("user-registered.txt"), text.as_bytes())?;
    progress(&format!("USER registered entries: {}", registered.len()));

    // 3. The SD side (the card's Nintendo folder).
    let mut sd_files = None;
    let mut notes = Vec::new();
    let mut raw = titles::load_from_system(
        nand::SplitImage::open(opts.image)?,
        opts.base_offset,
        opts.keys,
    )?;
    if let Some(sd) = opts.sd_root {
        let nintendo = sdstorage::nintendo_dir(sd)?;
        if nintendo.is_dir() {
            let mut tree: Vec<(String, u64)> = Vec::new();
            for entry in walkdir::WalkDir::new(&nintendo).follow_links(false) {
                let entry = entry?;
                if entry.file_type().is_file() {
                    let rel = entry
                        .path()
                        .strip_prefix(&nintendo)
                        .map_err(|e| anyhow!(e.to_string()))?
                        .to_string_lossy()
                        .replace('\\', "/");
                    tree.push((format!("./{rel}"), entry.metadata()?.len()));
                }
            }
            tree.sort();
            let tree_text: String = tree.iter().map(|(p, n)| format!("{n}\t{p}\n")).collect();
            write_private(&opts.out.join("sd").join("tree.txt"), tree_text.as_bytes())?;
            let save_dir = nintendo.join("save");
            if save_dir.is_dir() {
                for entry in walkdir::WalkDir::new(&save_dir).follow_links(false) {
                    let entry = entry?;
                    let rel = entry.path().strip_prefix(&save_dir)?;
                    let target = opts.out.join("sd").join("save").join(rel);
                    if entry.file_type().is_dir() {
                        private_dir(&target)?;
                    } else if entry.file_type().is_file() {
                        copy_private(entry.path(), &target)?;
                    }
                }
            }
            for name in ["private", "private1"] {
                let from = nintendo.join("Contents").join(name);
                if from.is_file() {
                    copy_private(&from, &opts.out.join("sd").join(name))?;
                }
            }
            sd_files = Some(tree.len());
            progress(&format!("SD files: {}", tree.len()));
        }
        // The SD card's own content database, for the inventory.
        let seed = nand::SplitImage::open(opts.image).and_then(|src| {
            sdstorage::read_seed_from_nand(src, opts.base_offset, opts.keys).map(|(seed, _)| seed)
        });
        match seed.and_then(|seed| titles::read_sd_content_db(sd, opts.keys, &seed)) {
            Ok(db) => raw.ncm_sd_db = db,
            Err(error) => notes.push(format!(
                "[note] SD-stored titles are not cross-checked: {error}"
            )),
        }
    }

    // 4. Inventory.
    let inventory = titles::inventory(&raw)?;
    let mut inv_text = render_inventory(&inventory);
    for note in notes {
        inv_text.push_str(&note);
        inv_text.push('\n');
    }
    write_private(&opts.out.join("installed-titles.txt"), inv_text.as_bytes())?;
    progress(&format!("capture written to {}", opts.out.display()));
    Ok(CaptureReport {
        out: opts.out.display().to_string(),
        saves: names.len(),
        user_registered: registered.len(),
        sd_files,
    })
}

// ---------------------------------------------------------------------------------------------
// Diff
// ---------------------------------------------------------------------------------------------

fn u32le(d: &[u8], at: usize) -> u32 {
    d.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])))
}

fn u64le(d: &[u8], at: usize) -> u64 {
    d.get(at..at + 8)
        .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A decoded ns application record (`/kvs/<app>.val` of save 8000000000000040).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NsRecordView {
    pub count: u32,
    pub registered: u32,
    pub byte72: Option<u8>,
    /// `(title id, version, meta type as 0x.., storage id)` per content storage record.
    pub records: Vec<(String, u32, String, u8)>,
    /// Non-zero 8-byte words of the 0x208-byte header, as `(offset, hex)`.
    pub header_nonzero: Vec<(String, String)>,
}

pub fn ns_record_view(d: &[u8]) -> NsRecordView {
    let count = u32le(d, 0);
    let records = (0..count as usize)
        .filter_map(|i| {
            let at = 0x208 + 24 * i;
            let rec = d.get(at..at + 24)?;
            Some((
                format!("{:016x}", u64le(rec, 0)),
                u32le(rec, 8),
                format!("{:#x}", rec[12]),
                rec[16],
            ))
        })
        .collect();
    let header_nonzero = (0..0x208usize / 8)
        .filter_map(|i| {
            let word = d.get(i * 8..i * 8 + 8)?;
            (word.iter().any(|&b| b != 0)).then(|| (format!("{:#x}", i * 8), hex(word)))
        })
        .collect();
    NsRecordView {
        count,
        registered: u32le(d, 0x68),
        byte72: d.get(0x72).copied(),
        records,
        header_nonzero,
    }
}

/// The application's ns record changed between two captures.
#[derive(Debug, Clone, Serialize)]
pub struct NsRecordDiff {
    pub application_id: String,
    pub before: Option<NsRecordView>,
    pub after: Option<NsRecordView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexEntry {
    pub application_id: u64,
    pub flags: u64,
    pub counter: u64,
}

/// `(header counter, entries)` of an ns `/index` file.
pub fn index_entries(d: &[u8]) -> (u64, Vec<IndexEntry>) {
    let counter = u64le(d, 0);
    let count = u64le(d, 8) as usize;
    let entries = (0..count)
        .filter(|i| d.len() >= 0x10 + 24 * (i + 1))
        .map(|i| IndexEntry {
            application_id: u64le(d, 0x10 + 24 * i),
            flags: u64le(d, 0x18 + 24 * i),
            counter: u64le(d, 0x20 + 24 * i),
        })
        .collect();
    (counter, entries)
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexLine {
    pub application_id: String,
    pub flags_before: Option<u64>,
    pub flags_after: u64,
    pub counter_before: Option<u64>,
    pub counter_after: u64,
    pub position_before: Option<usize>,
    pub position_after: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexRemoved {
    pub application_id: String,
    pub flags: u64,
    pub counter: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexDiff {
    pub counter_before: u64,
    pub counter_after: u64,
    pub entries_before: usize,
    pub entries_after: usize,
    pub changed: Vec<IndexLine>,
    pub removed: Vec<IndexRemoved>,
}

pub fn index_diff(before: &[u8], after: &[u8]) -> IndexDiff {
    let (ca, ea) = index_entries(before);
    let (cb, eb) = index_entries(after);
    let positions: BTreeMap<u64, usize> = ea
        .iter()
        .enumerate()
        .map(|(i, e)| (e.application_id, i))
        .collect();
    let mut changed = Vec::new();
    for (i, e) in eb.iter().enumerate() {
        let old = ea.iter().find(|x| x.application_id == e.application_id);
        let was = positions.get(&e.application_id).copied();
        if old != Some(e) || was != Some(i) {
            changed.push(IndexLine {
                application_id: format!("{:016x}", e.application_id),
                flags_before: old.map(|o| o.flags),
                flags_after: e.flags,
                counter_before: old.map(|o| o.counter),
                counter_after: e.counter,
                position_before: was,
                position_after: i,
            });
        }
    }
    let kept: BTreeSet<u64> = eb.iter().map(|e| e.application_id).collect();
    let removed = ea
        .iter()
        .filter(|e| !kept.contains(&e.application_id))
        .map(|e| IndexRemoved {
            application_id: format!("{:016x}", e.application_id),
            flags: e.flags,
            counter: e.counter,
        })
        .collect();
    IndexDiff {
        counter_before: ca,
        counter_after: cb,
        entries_before: ea.len(),
        entries_after: eb.len(),
        changed,
        removed,
    }
}

/// Decoded `VMDB` list (version list or required versions): `(count, time, records in order)`.
pub fn vmdb_view(header: &[u8], db: &[u8]) -> (u32, u32, Vec<(u64, u32)>) {
    let count = u32le(header, 16);
    let records = (0..count as usize)
        .filter(|i| db.len() >= (i + 1) * 16)
        .filter_map(|i| {
            let id = u64le(db, i * 16);
            (id != 0).then(|| (id, u32le(db, i * 16 + 8)))
        })
        .collect();
    (count, u32le(header, 8), records)
}

#[derive(Debug, Clone, Serialize)]
pub struct VmdbChange {
    pub application_id: String,
    pub before: Option<u32>,
    pub after: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VmdbDiff {
    pub name: String,
    pub count_before: u32,
    pub count_after: u32,
    pub time_before: u32,
    pub time_after: u32,
    pub changes: Vec<VmdbChange>,
    pub order_changed: bool,
}

fn vmdb_diff(name: &str, (ha, da): (&[u8], &[u8]), (hb, db): (&[u8], &[u8])) -> Option<VmdbDiff> {
    let cut = |d: &[u8], h: &[u8]| d[..(u32le(h, 16) as usize * 16).min(d.len())].to_vec();
    if ha == hb && cut(da, ha) == cut(db, hb) {
        return None;
    }
    let (count_before, time_before, ra) = vmdb_view(ha, da);
    let (count_after, time_after, rb) = vmdb_view(hb, db);
    let ma: BTreeMap<u64, u32> = ra.iter().copied().collect();
    let mb: BTreeMap<u64, u32> = rb.iter().copied().collect();
    let keys: BTreeSet<u64> = ma.keys().chain(mb.keys()).copied().collect();
    let changes = keys
        .into_iter()
        .filter(|k| ma.get(k) != mb.get(k))
        .map(|k| VmdbChange {
            application_id: format!("{k:016x}"),
            before: ma.get(&k).copied(),
            after: mb.get(&k).copied(),
        })
        .collect();
    let surviving_a: Vec<u64> = ra
        .iter()
        .filter(|(k, _)| mb.contains_key(k))
        .map(|(k, _)| *k)
        .collect();
    let surviving_b: Vec<u64> = rb
        .iter()
        .filter(|(k, _)| ma.contains_key(k))
        .map(|(k, _)| *k)
        .collect();
    Some(VmdbDiff {
        name: name.to_string(),
        count_before,
        count_after,
        time_before,
        time_after,
        changes,
        order_changed: surviving_a != surviving_b,
    })
}

/// Rights ids of the used slots of `ticket_list.bin`, in slot order.
pub fn ticket_rights_ids(list: &[u8]) -> Vec<String> {
    let mut end = [0xffu8; 32];
    end[28..].fill(0);
    let mut out = Vec::new();
    let (slots, _) = list.as_chunks::<32>();
    for slot in slots {
        if *slot == end || slot.iter().all(|&b| b == 0) {
            break;
        }
        out.push(hex(&slot[..16]));
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct TicketDiff {
    pub before: Vec<String>,
    pub after: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbChange {
    pub title_id: String,
    pub version: u32,
    pub meta_type: u8,
    /// "added", "removed" or "changed".
    pub change: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContentDbDiff {
    pub entries_before: usize,
    pub entries_after: usize,
    pub changes: Vec<DbChange>,
}

/// Entries of an `IMKV` block keyed by `(title id, version, meta type)`.
fn imkv_entries(block: &[u8]) -> BTreeMap<(u64, u32, u8), Vec<u8>> {
    let mut out = BTreeMap::new();
    if block.len() < 12 || &block[..4] != b"IMKV" {
        return out;
    }
    let mut at = 12usize;
    for _ in 0..u32le(block, 8) {
        let (Some(head), true) = (block.get(at + 4..at + 12), at + 12 <= block.len()) else {
            break;
        };
        let key_size = u32le(head, 0) as usize;
        let value_size = u32le(head, 4) as usize;
        at += 12;
        let (Some(key), Some(value)) = (
            block.get(at..at + key_size),
            block.get(at + key_size..at + key_size + value_size),
        ) else {
            break;
        };
        at += key_size + value_size;
        if key.len() >= 13 {
            out.insert((u64le(key, 0), u32le(key, 8), key[12]), value.to_vec());
        }
    }
    out
}

/// Everything that differs between two captures.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CaptureDiff {
    /// Names of the SYSTEM save files whose bytes differ (`save_8000000000000040`).
    pub changed_saves: Vec<String>,
    pub ns_records: Vec<NsRecordDiff>,
    pub index: Option<IndexDiff>,
    pub version_list: Option<VmdbDiff>,
    pub required_versions: Option<VmdbDiff>,
    pub tickets: Option<TicketDiff>,
    pub content_db: Option<ContentDbDiff>,
    pub user_removed: Vec<String>,
    pub user_added: Vec<String>,
    pub sd_removed: Vec<String>,
    pub sd_added: Vec<String>,
}

struct Saves {
    dir: PathBuf,
    cache: BTreeMap<String, Option<SaveContainer>>,
}

impl Saves {
    fn new(root: &Path) -> Self {
        Self {
            dir: root.join("saves"),
            cache: BTreeMap::new(),
        }
    }

    fn open(&mut self, name: &str) -> Option<&SaveContainer> {
        if !self.cache.contains_key(name) {
            let parsed = std::fs::read(self.dir.join(format!("save_{name}")))
                .ok()
                .and_then(|bytes| SaveContainer::parse(bytes).ok());
            self.cache.insert(name.to_string(), parsed);
        }
        self.cache.get(name).and_then(Option::as_ref)
    }

    fn read(&mut self, name: &str, path: &str) -> Option<Vec<u8>> {
        self.open(name)?.read_file(path).ok()
    }

    fn files(&mut self, name: &str) -> BTreeMap<String, u64> {
        self.open(name)
            .and_then(|s| s.list_files().ok())
            .map(|f| f.into_iter().collect())
            .unwrap_or_default()
    }
}

fn read_lines_set(path: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Lines of `sd/tree.txt` split on '\n' (so a missing file is `[]` and a present one keeps its
/// trailing empty element, as the Python script did).
fn tree_lines(root: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(root.join("sd").join("tree.txt"))
        .map(|t| t.split('\n').map(str::to_string).collect())
        .unwrap_or_default()
}

/// Compares two capture folders (made by `capture`).
pub fn diff(before: &Path, after: &Path) -> Result<CaptureDiff> {
    let dir_a = before.join("saves");
    let dir_b = after.join("saves");
    if !dir_a.is_dir() || !dir_b.is_dir() {
        bail!("both folders must be captures with a saves/ directory");
    }
    let mut names: Vec<String> = std::fs::read_dir(&dir_a)?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    let mut out = CaptureDiff::default();
    for name in names {
        let a = std::fs::read(dir_a.join(&name))?;
        match std::fs::read(dir_b.join(&name)) {
            Ok(b) if a == b => {}
            _ => out.changed_saves.push(name),
        }
    }
    let mut sa = Saves::new(before);
    let mut sb = Saves::new(after);

    // ns application records.
    let ns = "8000000000000040";
    let (fa, fb) = (sa.files(ns), sb.files(ns));
    let paths: BTreeSet<&String> = fa.keys().chain(fb.keys()).collect();
    for path in paths {
        let Some(hexname) = path
            .strip_prefix("/kvs/")
            .and_then(|p| p.strip_suffix(".val"))
        else {
            continue;
        };
        let da = fa.contains_key(path).then(|| sa.read(ns, path)).flatten();
        let db = fb.contains_key(path).then(|| sb.read(ns, path)).flatten();
        if da == db {
            continue;
        }
        let va = da.as_deref().filter(|d| !d.is_empty()).map(ns_record_view);
        let vb = db.as_deref().filter(|d| !d.is_empty()).map(ns_record_view);
        if va == vb {
            continue;
        }
        let id = (0..hexname.len() / 2)
            .map(|i| u8::from_str_radix(&hexname[i * 2..i * 2 + 2], 16).unwrap_or(0))
            .collect::<Vec<u8>>();
        let mut id8 = [0u8; 8];
        for (slot, byte) in id8.iter_mut().zip(id) {
            *slot = byte;
        }
        out.ns_records.push(NsRecordDiff {
            application_id: format!("{:016x}", u64::from_le_bytes(id8)),
            before: va,
            after: vb,
        });
    }

    // ns index.
    if let (Some(ia), Some(ib)) = (sa.read(ns, "/index"), sb.read(ns, "/index"))
        && !ia.is_empty()
        && !ib.is_empty()
        && ia != ib
    {
        out.index = Some(index_diff(&ia, &ib));
    }

    // Version list and required versions.
    for (name, save, header, db, slot) in [
        (
            "version list",
            "8000000000000180",
            "/version_list_header",
            "/version_list_db",
            0,
        ),
        (
            "required versions",
            "8000000000000045",
            "/req_version_header",
            "/req_version_db",
            1,
        ),
    ] {
        let (ha, da) = (sa.read(save, header), sa.read(save, db));
        let (hb, db_b) = (sb.read(save, header), sb.read(save, db));
        if let (Some(ha), Some(da), Some(hb), Some(db_b)) = (ha, da, hb, db_b)
            && !ha.is_empty()
            && !hb.is_empty()
        {
            let diff = vmdb_diff(name, (&ha, &da), (&hb, &db_b));
            if slot == 0 {
                out.version_list = diff;
            } else {
                out.required_versions = diff;
            }
        }
    }

    // ES tickets.
    let es = "80000000000000e1";
    if let (Some(la), Some(lb)) = (
        sa.read(es, "/ticket_list.bin"),
        sb.read(es, "/ticket_list.bin"),
    ) && !la.is_empty()
        && !lb.is_empty()
        && la != lb
    {
        out.tickets = Some(TicketDiff {
            before: ticket_rights_ids(&la),
            after: ticket_rights_ids(&lb),
        });
    }

    // NAND content database.
    let ncm = "8000000000000121";
    if let (Some(ma), Some(mb)) = (
        sa.read(ncm, "/meta/imkvdb.arc"),
        sb.read(ncm, "/meta/imkvdb.arc"),
    ) && !ma.is_empty()
        && !mb.is_empty()
        && ma != mb
    {
        let (a, b) = (imkv_entries(&ma), imkv_entries(&mb));
        let keys: BTreeSet<&(u64, u32, u8)> = a.keys().chain(b.keys()).collect();
        let changes = keys
            .into_iter()
            .filter(|k| a.get(*k) != b.get(*k))
            .map(|k| DbChange {
                title_id: format!("{:016x}", k.0),
                version: k.1,
                meta_type: k.2,
                change: if !b.contains_key(k) {
                    "removed"
                } else if !a.contains_key(k) {
                    "added"
                } else {
                    "changed"
                },
            })
            .collect();
        out.content_db = Some(ContentDbDiff {
            entries_before: a.len(),
            entries_after: b.len(),
            changes,
        });
    }

    // USER partition content and the SD tree.
    let (ra, rb) = (
        read_lines_set(&before.join("user-registered.txt")),
        read_lines_set(&after.join("user-registered.txt")),
    );
    out.user_removed = ra.difference(&rb).cloned().collect();
    out.user_added = rb.difference(&ra).cloned().collect();
    let (ta, tb) = (tree_lines(before), tree_lines(after));
    out.sd_removed = ta.difference(&tb).cloned().collect();
    out.sd_added = tb.difference(&ta).cloned().collect();
    Ok(out)
}

// --- text rendering (identical to the former Python script) -------------------------------------

fn opt_u<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or("None".to_string(), |v| v.to_string())
}

fn py_str(s: &str) -> String {
    format!("'{s}'")
}

fn py_ns_value(key: &str, v: &NsRecordView) -> String {
    match key {
        "count" => v.count.to_string(),
        "registered" => v.registered.to_string(),
        "byte72" => opt_u(v.byte72),
        "records" => format!(
            "[{}]",
            v.records
                .iter()
                .map(|(id, ver, ty, st)| format!("({}, {ver}, {}, {st})", py_str(id), py_str(ty)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => format!(
            "{{{}}}",
            v.header_nonzero
                .iter()
                .map(|(o, h)| format!("{}: {}", py_str(o), py_str(h)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn py_ns_whole(v: &NsRecordView) -> String {
    format!(
        "{{'count': {}, 'registered': {}, 'byte72': {}, 'records': {}, 'header_nonzero': {}}}",
        py_ns_value("count", v),
        py_ns_value("registered", v),
        py_ns_value("byte72", v),
        py_ns_value("records", v),
        py_ns_value("header_nonzero", v)
    )
}

/// The plain-text report of a diff.
pub fn render_text(d: &CaptureDiff) -> String {
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line(format!(
        "changed saves ({}): {}",
        d.changed_saves.len(),
        d.changed_saves
            .iter()
            .map(|n| n
                .chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    for r in &d.ns_records {
        line(String::new());
        line(format!("== ns record {}", r.application_id));
        match (&r.before, &r.after) {
            (Some(a), Some(b)) => {
                for key in ["byte72", "count", "header_nonzero", "records", "registered"] {
                    let (x, y) = (py_ns_value(key, a), py_ns_value(key, b));
                    if x != y {
                        line(format!("  {key}: {x}  ->  {y}"));
                    }
                }
            }
            (a, b) => {
                let show = |v: &Option<NsRecordView>| {
                    v.as_ref().map_or("'(absent)'".to_string(), py_ns_whole)
                };
                line(format!("  {}  ->  {}", show(a), show(b)));
            }
        }
    }
    if let Some(i) = &d.index {
        line(String::new());
        line(format!(
            "== ns index: header counter {} -> {}; entries {} -> {}",
            i.counter_before, i.counter_after, i.entries_before, i.entries_after
        ));
        for c in &i.changed {
            line(format!(
                "  {} flags {} -> {:#x} ctr {} -> {} position {} -> {}",
                c.application_id,
                c.flags_before
                    .map_or("-".to_string(), |f| format!("{f:#x}")),
                c.flags_after,
                c.counter_before.map_or("-".to_string(), |v| v.to_string()),
                c.counter_after,
                c.position_before.map_or("-".to_string(), |v| v.to_string()),
                c.position_after
            ));
        }
        for r in &i.removed {
            line(format!(
                "  removed {} flags {:#x} ctr {}",
                r.application_id, r.flags, r.counter
            ));
        }
    }
    for v in [&d.version_list, &d.required_versions]
        .into_iter()
        .flatten()
    {
        line(String::new());
        line(format!(
            "== {}: count {} -> {}, time {} -> {}",
            v.name, v.count_before, v.count_after, v.time_before, v.time_after
        ));
        for c in &v.changes {
            line(format!(
                "  {} version {} -> {}",
                c.application_id,
                opt_u(c.before),
                opt_u(c.after)
            ));
        }
        if v.order_changed {
            line("  (order of surviving records changed)".to_string());
        }
    }
    if let Some(t) = &d.tickets {
        if t.before != t.after {
            line(String::new());
            line("== ES ticket list (rights ids in slot order)".to_string());
            let sa: BTreeSet<&String> = t.before.iter().collect();
            let sb: BTreeSet<&String> = t.after.iter().collect();
            for x in &t.before {
                if !sb.contains(x) {
                    line(format!("  -  {x}"));
                }
            }
            for x in &t.after {
                if !sa.contains(x) {
                    line(format!("  +  {x}"));
                }
            }
            if sa == sb {
                line("  (same entries, different order)".to_string());
            }
            line(format!("  count {} -> {}", t.before.len(), t.after.len()));
        }
        if let Some((i, (x, y))) = t
            .before
            .iter()
            .zip(t.after.iter())
            .enumerate()
            .find(|(_, (x, y))| x != y)
        {
            line(format!("  first differing slot {i}: {x} -> {y}"));
        }
        line(format!(
            "  end marker slot {} -> {}",
            t.before.len(),
            t.after.len()
        ));
    }
    if let Some(c) = &d.content_db {
        line(String::new());
        line(format!(
            "== NAND content database: {} -> {} entries",
            c.entries_before, c.entries_after
        ));
        for ch in &c.changes {
            line(format!(
                "  {} v{} type {:#x}: {}",
                ch.title_id, ch.version, ch.meta_type, ch.change
            ));
        }
    }
    for x in &d.user_removed {
        line(format!("USER content removed: {x}"));
    }
    for x in &d.user_added {
        line(format!("USER content added:   {x}"));
    }
    for x in &d.sd_removed {
        line(format!("SD removed: {x}"));
    }
    for x in &d.sd_added {
        line(format!("SD added:   {x}"));
    }
    out
}

/// The mount point of the card whose partition is labelled `label`, when it is mounted.
pub fn card_mount_point(label: &str) -> Option<PathBuf> {
    let cards = super::cards::list_cards(MAIN_CARD_LABEL).ok()?;
    cards
        .iter()
        .flat_map(|c| c.partitions.iter())
        .find(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(label))
        })
        .and_then(|p| p.mounted_at.first())
        .map(PathBuf::from)
}

/// Reads a file fully (helper for callers that want the bytes of a capture's text files).
pub fn read_capture_file(root: &Path, name: &str) -> Result<String> {
    let mut text = String::new();
    File::open(root.join(name))?.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ns_value(count: u32, time: u32, byte72: u8, records: &[(u64, u32, u8, u8)]) -> Vec<u8> {
        let mut v = vec![0u8; 0x208];
        v[..4].copy_from_slice(&count.to_le_bytes());
        v[0x68..0x6c].copy_from_slice(&time.to_le_bytes());
        v[0x72] = byte72;
        for (id, version, ty, storage) in records {
            v.extend_from_slice(&id.to_le_bytes());
            v.extend_from_slice(&version.to_le_bytes());
            v.extend_from_slice(&[*ty, 0, 0, 0, *storage, 0, 0, 0, 0, 0, 0, 0]);
        }
        v
    }

    fn index(counter: u64, entries: &[(u64, u64, u64)]) -> Vec<u8> {
        let mut v = vec![0u8; 0x10];
        v[..8].copy_from_slice(&counter.to_le_bytes());
        v[8..16].copy_from_slice(&(entries.len() as u64).to_le_bytes());
        for (id, flags, ctr) in entries {
            v.extend_from_slice(&id.to_le_bytes());
            v.extend_from_slice(&flags.to_le_bytes());
            v.extend_from_slice(&ctr.to_le_bytes());
        }
        v
    }

    #[test]
    fn an_ns_record_view_lists_records_header_words_and_the_counter_byte() {
        let v = ns_record_view(&ns_value(
            2,
            0x6b088e08,
            2,
            &[
                (0x01005d100807a000, 0, 0x80, 4),
                (0x01005d100807a800, 65536, 0x81, 4),
            ],
        ));
        assert_eq!(v.count, 2);
        assert_eq!(v.byte72, Some(2));
        assert_eq!(
            v.records[1],
            ("01005d100807a800".into(), 65536, "0x81".into(), 4)
        );
        let offsets: Vec<&str> = v.header_nonzero.iter().map(|(o, _)| o.as_str()).collect();
        assert_eq!(offsets, vec!["0x0", "0x68", "0x70"]);
    }

    #[test]
    fn the_ns_record_text_matches_the_python_repr_style() {
        let a = ns_record_view(&ns_value(1, 5, 1, &[(1, 0, 0x80, 4)]));
        let b = ns_record_view(&ns_value(0, 6, 1, &[]));
        let d = CaptureDiff {
            ns_records: vec![
                NsRecordDiff {
                    application_id: "0000000000000001".into(),
                    before: Some(a.clone()),
                    after: Some(b),
                },
                NsRecordDiff {
                    application_id: "0000000000000002".into(),
                    before: Some(a),
                    after: None,
                },
            ],
            ..CaptureDiff::default()
        };
        let text = render_text(&d);
        assert!(text.contains(
            "  count: 1  ->  0\n  header_nonzero: {'0x0': '0100000000000000', '0x68': '0500000000000000', '0x70': '0000010000000000'}  ->  {'0x68': '0600000000000000', '0x70': '0000010000000000'}\n  records: [('0000000000000001', 0, '0x80', 4)]  ->  []\n  registered: 5  ->  6\n"
        ));
        assert!(text.contains("->  '(absent)'"));
        assert!(text.starts_with("changed saves (0): \n"));
    }

    #[test]
    fn the_index_diff_reports_moves_flag_changes_and_removals() {
        let before = index(8648, &[(1, 0x210, 8648), (2, 1, 8645), (3, 1, 8637)]);
        let after = index(8655, &[(1, 0x210, 8655), (3, 3, 8653)]);
        let d = index_diff(&before, &after);
        assert_eq!((d.entries_before, d.entries_after), (3, 2));
        assert_eq!(d.changed.len(), 2);
        assert_eq!(d.changed[1].flags_before, Some(1));
        assert_eq!(d.changed[1].position_before, Some(2));
        assert_eq!(d.changed[1].position_after, 1);
        assert_eq!(d.removed.len(), 1);
        let text = render_text(&CaptureDiff {
            index: Some(d),
            ..CaptureDiff::default()
        });
        assert!(text.contains("== ns index: header counter 8648 -> 8655; entries 3 -> 2"));
        assert!(
            text.contains("  0000000000000003 flags 0x1 -> 0x3 ctr 8637 -> 8653 position 2 -> 1")
        );
        assert!(text.contains("  removed 0000000000000002 flags 0x1 ctr 8645"));
    }

    #[test]
    fn version_lists_report_changes_and_order() {
        let header = |count: u32, time: u32| {
            let mut h = vec![0u8; 24];
            h[8..12].copy_from_slice(&time.to_le_bytes());
            h[16..20].copy_from_slice(&count.to_le_bytes());
            h
        };
        let db = |recs: &[(u64, u32)]| {
            let mut d = vec![0u8; 16 * 4];
            for (i, (id, v)) in recs.iter().enumerate() {
                d[i * 16..i * 16 + 8].copy_from_slice(&id.to_le_bytes());
                d[i * 16 + 8..i * 16 + 12].copy_from_slice(&v.to_le_bytes());
            }
            d
        };
        let a = vmdb_diff(
            "required versions",
            (&header(2, 0), &db(&[(1, 0), (2, 65536)])),
            (&header(2, 0), &db(&[(1, 0), (2, 0)])),
        )
        .unwrap();
        assert_eq!(a.changes.len(), 1);
        assert_eq!(a.changes[0].before, Some(65536));
        assert!(!a.order_changed);
        assert!(
            vmdb_diff(
                "x",
                (&header(1, 0), &db(&[(1, 0)])),
                (&header(1, 0), &db(&[(1, 0)]))
            )
            .is_none()
        );
        let moved = vmdb_diff(
            "x",
            (&header(2, 0), &db(&[(1, 0), (2, 0)])),
            (&header(2, 0), &db(&[(2, 0), (1, 0)])),
        )
        .unwrap();
        assert!(moved.order_changed && moved.changes.is_empty());
        let text = render_text(&CaptureDiff {
            required_versions: Some(a),
            ..CaptureDiff::default()
        });
        assert!(text.contains("== required versions: count 2 -> 2, time 0 -> 0\n  0000000000000002 version 65536 -> 0\n"));
    }

    #[test]
    fn tickets_stop_at_the_end_marker_and_the_marker_line_prints_even_without_changes() {
        let mut end = vec![0xffu8; 32];
        end[28..].fill(0);
        let mut list = vec![0u8; 32 * 4];
        list[..16].copy_from_slice(&[1; 16]);
        list[32..64].copy_from_slice(&end);
        list[64..96].fill(0x55); // stale garbage after the marker
        assert_eq!(ticket_rights_ids(&list), vec!["01".repeat(16)]);
        let same = TicketDiff {
            before: ticket_rights_ids(&list),
            after: ticket_rights_ids(&list),
        };
        let text = render_text(&CaptureDiff {
            tickets: Some(same),
            ..CaptureDiff::default()
        });
        assert_eq!(
            text, "changed saves (0): \n  end marker slot 1 -> 1\n",
            "the Python script printed the marker line whenever the lists differed as files"
        );
    }

    #[test]
    fn content_database_entries_are_diffed_by_key() {
        let block = |entries: &[(u64, u32, u8, u8)]| {
            let mut b = b"IMKV".to_vec();
            b.extend_from_slice(&[0; 4]);
            b.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for (id, ver, ty, tag) in entries {
                b.extend_from_slice(b"IMEN");
                b.extend_from_slice(&16u32.to_le_bytes());
                b.extend_from_slice(&1u32.to_le_bytes());
                b.extend_from_slice(&id.to_le_bytes());
                b.extend_from_slice(&ver.to_le_bytes());
                b.extend_from_slice(&[*ty, 0, 0, 0]);
                b.push(*tag);
            }
            b
        };
        let a = imkv_entries(&block(&[(1, 0, 0x80, 1), (2, 5, 0x81, 1)]));
        let b = imkv_entries(&block(&[(1, 0, 0x80, 2), (3, 0, 0x82, 1)]));
        assert_eq!(a.len(), 2);
        let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
        assert_eq!(keys.len(), 3);
        assert!(imkv_entries(b"not an imkv block").is_empty());
    }

    #[test]
    fn capture_refuses_the_main_card_label_and_an_existing_folder() {
        let keys = Keys::parse("");
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-lab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut progress = |_: &str| {};
        let refused = capture(
            &CaptureOptions {
                image: Path::new("/nonexistent"),
                base_offset: 0,
                keys: &keys,
                out: &dir.join("new"),
                sd_root: None,
                card_label: Some("switch sd"),
            },
            &mut progress,
        );
        assert!(refused.unwrap_err().to_string().contains("main card"));
        let existing = capture(
            &CaptureOptions {
                image: Path::new("/nonexistent"),
                base_offset: 0,
                keys: &keys,
                out: &dir,
                sd_root: None,
                card_label: None,
            },
            &mut progress,
        );
        assert!(existing.unwrap_err().to_string().contains("already exists"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tree_and_user_lists_diff_like_the_script() {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-labtree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, files, tree) in [
            ("a", "x/1\nx/2\n", "5\t./a\n6\t./b\n"),
            ("b", "x/2\nx/3\n", "5\t./a\n"),
        ] {
            let root = dir.join(name);
            std::fs::create_dir_all(root.join("saves")).unwrap();
            std::fs::create_dir_all(root.join("sd")).unwrap();
            std::fs::write(root.join("user-registered.txt"), files).unwrap();
            std::fs::write(root.join("sd").join("tree.txt"), tree).unwrap();
        }
        let d = diff(&dir.join("a"), &dir.join("b")).unwrap();
        let text = render_text(&d);
        assert_eq!(
            text,
            "changed saves (0): \nUSER content removed: x/1\nUSER content added:   x/3\nSD removed: 6\t./b\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
