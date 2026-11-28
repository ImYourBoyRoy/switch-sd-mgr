// ./src-tauri/src/core/mover/tests.rs
//! Tests of the move engine against an in-memory world: every step is cut at every possible
//! point, and the interrupted state must lose nothing and finish (or undo) cleanly.
use super::*;
use std::collections::BTreeMap;

const APP: u64 = 0x0100_0000_000A_0000;
const BASE: u64 = APP;
const PATCH: u64 = APP + 0x800;
const DLC: u64 = APP + 0x1001;
const OTHER_APP: u64 = 0x0100_0000_000B_0000;

fn ix(side: Storage) -> usize {
    match side {
        Storage::Console => 0,
        Storage::Card => 1,
    }
}

/// A fake content file whose id is the first 16 bytes of the SHA-256 of its bytes.
fn blob(seed: u8, len: usize) -> ([u8; 16], Vec<u8>) {
    let bytes: Vec<u8> = (0..len)
        .map(|i| (i as u8).wrapping_mul(seed).wrapping_add(seed ^ 0x5a))
        .collect();
    (Sha256::digest(&bytes)[..16].try_into().unwrap(), bytes)
}

/// A content list entry: key (title, version, type) and a value listing `files`.
fn entry(title: u64, version: u32, ty: u8, files: &[([u8; 16], u64)], ext: usize) -> DbEntry {
    let mut key = title.to_le_bytes().to_vec();
    key.extend_from_slice(&version.to_le_bytes());
    key.extend_from_slice(&[ty, 0, 0, 0]);
    let mut value = vec![0u8; 8 + ext];
    value[0..2].copy_from_slice(&(ext as u16).to_le_bytes());
    value[2..4].copy_from_slice(&(files.len() as u16).to_le_bytes());
    for (id, size) in files {
        value.extend_from_slice(id);
        value.extend_from_slice(&size.to_le_bytes()[..6]);
        value.extend_from_slice(&[0, 0]);
    }
    (key, value)
}

/// A record of the fixture: title, version, meta type and its files as (seed, length).
type Spec = (u64, u32, u8, &'static [(u8, usize)]);

#[derive(Clone, PartialEq, Eq, Debug)]
struct Snapshot {
    files: [BTreeMap<[u8; 16], Vec<u8>>; 2],
    dbs: [Vec<DbEntry>; 2],
    ns: BTreeMap<u64, Vec<u8>>,
    index: Vec<u8>,
}

struct Mem {
    files: [BTreeMap<[u8; 16], Vec<u8>>; 2],
    dbs: [Vec<DbEntry>; 2],
    ns: BTreeMap<u64, NsValue>,
    index: NsIndex,
    writable: bool,
    defer: bool,
    ticks: usize,
    crash_at: Option<usize>,
}

impl Mem {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            files: self.files.clone(),
            dbs: self.dbs.clone(),
            ns: self.ns.iter().map(|(k, v)| (*k, v.to_bytes())).collect(),
            index: self.index.to_bytes(),
        }
    }

    fn tick(&mut self) -> Result<()> {
        self.ticks += 1;
        if Some(self.ticks) == self.crash_at {
            bail!("power cut at mutation {}", self.ticks);
        }
        Ok(())
    }

    fn put_db(&mut self, side: Storage, entry: DbEntry) {
        let db = &mut self.dbs[ix(side)];
        let title = key_title(&entry.0);
        db.retain(|(k, _)| key_title(k) != title);
        db.push(entry);
        db.sort();
    }

    /// The Pokemon Quest shaped application: base (3 files), update (2) and extra content (1), all
    /// on `side`, with an unrelated application on the same side.
    fn quest(side: Storage) -> Self {
        let mut mem = Mem {
            files: [BTreeMap::new(), BTreeMap::new()],
            dbs: [Vec::new(), Vec::new()],
            ns: BTreeMap::new(),
            index: NsIndex::parse(&{
                let mut raw = vec![0u8; ops::NS_INDEX_SIZE];
                raw[..8].copy_from_slice(&8868u64.to_le_bytes());
                raw
            })
            .unwrap(),
            writable: true,
            defer: false,
            ticks: 0,
            crash_at: None,
        };
        let spec: [Spec; 3] = [
            (BASE, 0, 0x80, &[(1, 70_000), (2, 20_000), (3, 5_000)]),
            (PATCH, 65536, 0x81, &[(4, 30_000), (5, 9_000)]),
            (DLC, 0, 0x82, &[(6, 12_000)]),
        ];
        let mut value = NsValue::new(1000);
        value.header[0x10..0x18].copy_from_slice(&(APP + 0x800).to_le_bytes());
        for (title, version, ty, files) in spec {
            let mut listed = Vec::new();
            for (seed, len) in files {
                let (id, bytes) = blob(*seed, *len);
                listed.push((id, bytes.len() as u64));
                mem.files[ix(side)].insert(id, bytes);
            }
            let ext = if ty == 0x81 { 24 } else { 0 };
            mem.put_db(side, entry(title, version, ty, &listed, ext));
            value.upsert(StorageRecord {
                title_id: title,
                version,
                meta_type: ty,
                install_type: 0,
                storage_id: storage_id(side),
            });
        }
        mem.ns.insert(APP, value);
        mem.index.entries = vec![(OTHER_APP, 0x210, 8800), (APP, 1, 8865)];
        mem
    }

    fn with_other_app_sharing_a_file(mut self, side: Storage) -> Self {
        // The other application lists the extra content's file too.
        let (shared, bytes) = blob(6, 12_000);
        let (own, own_bytes) = blob(9, 4_000);
        self.files[ix(side)].insert(own, own_bytes);
        self.put_db(
            side,
            entry(
                OTHER_APP,
                0,
                0x80,
                &[(own, 4_000), (shared, bytes.len() as u64)],
                0,
            ),
        );
        let mut value = NsValue::new(900);
        value.upsert(StorageRecord {
            title_id: OTHER_APP,
            version: 0,
            meta_type: 0x80,
            install_type: 0,
            storage_id: storage_id(side),
        });
        self.ns.insert(OTHER_APP, value);
        self
    }

    fn app_contents(&self) -> Vec<([u8; 16], u64)> {
        let mut out = Vec::new();
        for side in [Storage::Console, Storage::Card] {
            for (key, value) in &self.dbs[ix(side)] {
                if key_title(key).is_some_and(|t| [BASE, PATCH, DLC].contains(&t)) {
                    out.extend(content_infos(value).unwrap());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

impl World for Mem {
    fn ns_value(&self, app: u64) -> Result<NsValue> {
        self.ns
            .get(&app)
            .cloned()
            .ok_or_else(|| anyhow!("no record"))
    }

    fn ns_index(&self) -> Result<NsIndex> {
        Ok(self.index.clone())
    }

    fn db_entries(&self, side: Storage) -> Result<Vec<DbEntry>> {
        Ok(self.dbs[ix(side)].clone())
    }

    fn presence(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<Presence> {
        Ok(match self.files[ix(side)].get(id) {
            None => Presence::Missing,
            Some(bytes) if bytes.len() as u64 == size => Presence::Complete,
            Some(_) => Presence::Partial,
        })
    }

    fn verify(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<bool> {
        Ok(self.files[ix(side)]
            .get(id)
            .is_some_and(|b| b.len() as u64 == size && Sha256::digest(b)[..16] == *id))
    }

    fn can_write_console(&self) -> bool {
        self.writable
    }

    fn defers_cleanup(&self, side: Storage) -> bool {
        side == Storage::Card && self.defer
    }

    fn copy(&mut self, from: Storage, to: Storage, id: &[u8; 16], size: u64) -> Result<()> {
        self.tick()?;
        if to == Storage::Console && !self.writable {
            bail!("console storage is read-only");
        }
        let bytes = self.files[ix(from)]
            .get(id)
            .filter(|b| b.len() as u64 == size)
            .cloned()
            .ok_or_else(|| anyhow!("source is not complete"))?;
        if Sha256::digest(&bytes)[..16] != *id {
            bail!("content does not hash to its id");
        }
        // The power can fail halfway through the copy and leave a partial file.
        self.files[ix(to)].insert(*id, bytes[..bytes.len() / 2].to_vec());
        self.tick()?;
        self.files[ix(to)].insert(*id, bytes);
        Ok(())
    }

    fn delete(&mut self, side: Storage, id: &[u8; 16]) -> Result<bool> {
        self.tick()?;
        if side == Storage::Console && !self.writable {
            bail!("console storage is read-only");
        }
        Ok(self.files[ix(side)].remove(id).is_some())
    }

    fn db_put(&mut self, side: Storage, entry: &DbEntry) -> Result<()> {
        self.tick()?;
        if side == Storage::Console && !self.writable {
            bail!("console storage is read-only");
        }
        self.put_db(side, entry.clone());
        Ok(())
    }

    fn db_remove(&mut self, side: Storage, title_id: u64) -> Result<()> {
        self.tick()?;
        if side == Storage::Console && !self.writable {
            bail!("console storage is read-only");
        }
        self.dbs[ix(side)].retain(|(k, _)| key_title(k) != Some(title_id));
        Ok(())
    }

    fn ns_edit(
        &mut self,
        app: u64,
        edit: &mut dyn FnMut(&mut NsValue, &mut NsIndex) -> Result<()>,
    ) -> Result<()> {
        self.tick()?;
        if !self.writable {
            bail!("console storage is read-only");
        }
        let mut value = self.ns_value(app)?;
        let mut index = self.index.clone();
        edit(&mut value, &mut index)?;
        self.ns.insert(app, value);
        self.index = index;
        Ok(())
    }
}

fn go(mem: &mut Mem, to: Storage) -> Result<MoveReport> {
    run(mem, APP, to, &MoveOptions::default())
}

/// Every content file of the application is a complete, correct copy on at least one storage.
fn nothing_lost(mem: &Mem) {
    for (id, size) in mem.app_contents() {
        let somewhere = [Storage::Console, Storage::Card]
            .into_iter()
            .any(|s| mem.verify(s, &id, size).unwrap());
        assert!(somewhere, "content {} was lost", hex(&id));
    }
}

fn storages(mem: &Mem) -> Vec<u8> {
    mem.ns[&APP].records.iter().map(|r| r.storage_id).collect()
}

#[test]
fn a_whole_application_moves_both_ways_the_way_the_console_does_it() {
    for (from, to) in [
        (Storage::Console, Storage::Card),
        (Storage::Card, Storage::Console),
    ] {
        let mut mem = Mem::quest(from).with_other_app_sharing_a_file(from);
        let before = mem.snapshot();
        let report = go(&mut mem, to).unwrap();
        assert_eq!(report.files_copied, 6);
        assert_eq!(report.records_flipped, 3);
        assert!(report.completed && !report.source_cleanup_pending);
        assert_eq!(report.files_deleted, 5, "the file another game lists stays");
        // Records: all three flipped, in order, nothing else in the record changed.
        assert_eq!(storages(&mem), vec![storage_id(to); 3]);
        let value = &mem.ns[&APP];
        assert_eq!(&value.header[0x10..0x18], &[0u8; 8], "update field cleared");
        assert_eq!(value.header[0x68..0x6c], 1000u32.to_le_bytes());
        // Index: finished event, counter = header after the move (8868 + 3 records + 2).
        assert_eq!(mem.index.counter, 8873);
        assert_eq!(mem.index.entries[1], (APP, 0xf, 8873));
        assert_eq!(mem.index.entries[0], (OTHER_APP, 0x210, 8800), "untouched");
        // Databases: the application's three entries moved, the other game's entry stayed.
        assert_eq!(mem.dbs[ix(to)].len(), 3);
        assert!(
            mem.dbs[ix(to)]
                .iter()
                .all(|e| before.dbs[ix(from)].contains(e))
        );
        assert_eq!(mem.dbs[ix(from)].len(), 1);
        assert_eq!(
            mem.dbs[ix(from)][0],
            before.dbs[ix(from)]
                .iter()
                .find(|e| key_title(&e.0) == Some(OTHER_APP))
                .cloned()
                .unwrap()
        );
        // Files: the five private files moved, the shared one is on both storages.
        assert_eq!(mem.files[ix(to)].len(), 6);
        assert_eq!(mem.files[ix(from)].len(), 2, "the other game's two files");
        nothing_lost(&mem);
        // A second run has nothing to do.
        let again = go(&mut mem, to).unwrap();
        assert_eq!(
            (
                again.files_copied,
                again.files_deleted,
                again.records_flipped
            ),
            (0, 0, 0)
        );
        assert!(!again.completed);
    }
}

#[test]
fn moving_there_and_back_restores_the_files_the_lists_and_the_records() {
    let mut mem = Mem::quest(Storage::Console);
    let start = mem.snapshot();
    go(&mut mem, Storage::Card).unwrap();
    go(&mut mem, Storage::Console).unwrap();
    let end = mem.snapshot();
    assert_eq!(end.files, start.files);
    assert_eq!(end.dbs, start.dbs);
    let (a, b) = (&mem.ns[&APP], NsValue::parse(&start.ns[&APP]).unwrap());
    assert_eq!(a.records, b.records);
}

#[test]
fn the_power_cut_at_every_step_loses_nothing_and_the_move_finishes_or_undoes_cleanly() {
    for (from, to) in [
        (Storage::Console, Storage::Card),
        (Storage::Card, Storage::Console),
    ] {
        let reference = {
            let mut mem = Mem::quest(from).with_other_app_sharing_a_file(from);
            go(&mut mem, to).unwrap();
            mem.snapshot()
        };
        let untouched = Mem::quest(from)
            .with_other_app_sharing_a_file(from)
            .snapshot();
        let mut crash = 1;
        loop {
            let mut mem = Mem::quest(from).with_other_app_sharing_a_file(from);
            mem.crash_at = Some(crash);
            if go(&mut mem, to).is_ok() {
                assert!(crash > 20, "a move has many steps, saw {crash}");
                break;
            }
            nothing_lost(&mem);
            // Finish: the same state as an uninterrupted move.
            let mut forward = Mem {
                crash_at: None,
                ..clone_mem(&mem)
            };
            go(&mut forward, to).unwrap();
            assert_eq!(
                forward.snapshot(),
                reference,
                "roll forward after cut {crash}"
            );
            // Undo: everything is back on the source and nothing is left on the destination.
            let mut back = Mem {
                crash_at: None,
                ..clone_mem(&mem)
            };
            go(&mut back, from).unwrap();
            nothing_lost(&back);
            assert_eq!(
                storages(&back),
                vec![storage_id(from); 3],
                "after cut {crash}"
            );
            assert_eq!(
                back.files[ix(from)],
                untouched.files[ix(from)],
                "files after cut {crash}"
            );
            assert_eq!(
                back.dbs[ix(from)],
                untouched.dbs[ix(from)],
                "list after cut {crash}"
            );
            assert_eq!(back.files[ix(to)].len(), 0, "left behind after cut {crash}");
            assert_eq!(
                back.dbs[ix(to)].len(),
                0,
                "list left behind after cut {crash}"
            );
            crash += 1;
        }
    }
}

fn clone_mem(mem: &Mem) -> Mem {
    Mem {
        files: mem.files.clone(),
        dbs: mem.dbs.clone(),
        ns: mem.ns.clone(),
        index: mem.index.clone(),
        writable: mem.writable,
        defer: mem.defer,
        ticks: 0,
        crash_at: mem.crash_at,
    }
}

#[test]
fn a_damaged_source_file_is_refused_and_nothing_changes() {
    let mut mem = Mem::quest(Storage::Console);
    // The base's first file: same length, wrong bytes.
    let (id, _) = blob(1, 70_000);
    mem.files[0].get_mut(&id).unwrap()[10] ^= 0xff;
    let before = mem.snapshot();
    let error = go(&mut mem, Storage::Card).unwrap_err().to_string();
    assert!(
        error.contains("does not hash") || error.contains("reads back"),
        "{error}"
    );
    // Whatever the first part needed was refused before any list or record changed.
    assert_eq!(storages(&mem), vec![4; 3]);
    assert_eq!(mem.dbs[1], Vec::<DbEntry>::new());
    assert_eq!(mem.files[0], before.files[0]);
}

#[test]
fn a_copy_that_reads_back_wrong_is_removed_and_the_source_stays() {
    // A world whose destination write silently corrupts a byte.
    struct Flaky(Mem);
    impl World for Flaky {
        fn ns_value(&self, a: u64) -> Result<NsValue> {
            self.0.ns_value(a)
        }
        fn ns_index(&self) -> Result<NsIndex> {
            self.0.ns_index()
        }
        fn db_entries(&self, s: Storage) -> Result<Vec<DbEntry>> {
            self.0.db_entries(s)
        }
        fn presence(&self, s: Storage, i: &[u8; 16], z: u64) -> Result<Presence> {
            self.0.presence(s, i, z)
        }
        fn verify(&self, s: Storage, i: &[u8; 16], z: u64) -> Result<bool> {
            self.0.verify(s, i, z)
        }
        fn can_write_console(&self) -> bool {
            true
        }
        fn defers_cleanup(&self, _: Storage) -> bool {
            false
        }
        fn copy(&mut self, f: Storage, t: Storage, i: &[u8; 16], z: u64) -> Result<()> {
            self.0.copy(f, t, i, z)?;
            self.0.files[ix(t)].get_mut(i).unwrap()[0] ^= 1;
            Ok(())
        }
        fn delete(&mut self, s: Storage, i: &[u8; 16]) -> Result<bool> {
            self.0.delete(s, i)
        }
        fn db_put(&mut self, s: Storage, e: &DbEntry) -> Result<()> {
            self.0.db_put(s, e)
        }
        fn db_remove(&mut self, s: Storage, t: u64) -> Result<()> {
            self.0.db_remove(s, t)
        }
        fn ns_edit(
            &mut self,
            a: u64,
            e: &mut dyn FnMut(&mut NsValue, &mut NsIndex) -> Result<()>,
        ) -> Result<()> {
            self.0.ns_edit(a, e)
        }
    }
    let mut world = Flaky(Mem::quest(Storage::Console));
    let before = world.0.snapshot();
    let error = run(&mut world, APP, Storage::Card, &MoveOptions::default())
        .unwrap_err()
        .to_string();
    assert!(error.contains("reads back wrongly"), "{error}");
    assert_eq!(
        world.0.snapshot(),
        before,
        "the bad copy is gone and nothing else changed"
    );
}

#[test]
fn deferred_card_cleanup_finishes_in_a_later_run_without_touching_the_console_storage() {
    // SD -> NAND in a delta run: the console storage side is done, the card keeps its files.
    let reference = {
        let mut mem = Mem::quest(Storage::Card);
        go(&mut mem, Storage::Console).unwrap();
        mem.snapshot()
    };
    let mut mem = Mem::quest(Storage::Card);
    mem.defer = true;
    let first = go(&mut mem, Storage::Console).unwrap();
    assert!(first.completed && first.source_cleanup_pending);
    assert_eq!(first.files_deleted, 0);
    assert_eq!(mem.files[1].len(), 6, "the card still has every file");
    assert_eq!(mem.dbs[1].len(), 3);
    // The delta is applied; the next run may not write the console storage at all.
    mem.defer = false;
    mem.writable = false;
    let second = go(&mut mem, Storage::Console).unwrap();
    assert_eq!(second.files_deleted, 6);
    assert!(
        !second.completed,
        "the record was finished in the first run"
    );
    assert_eq!(mem.snapshot(), reference);
}

#[test]
fn a_run_that_needs_the_console_storage_refuses_before_changing_anything() {
    let mut mem = Mem::quest(Storage::Console);
    mem.writable = false;
    let before = mem.snapshot();
    let error = go(&mut mem, Storage::Card).unwrap_err().to_string();
    assert!(error.contains("--delta-out"), "{error}");
    assert_eq!(mem.snapshot(), before);
}

#[test]
fn what_is_pending_says_what_a_run_will_do_and_nothing_when_it_is_done() {
    let mut mem = Mem::quest(Storage::Console);
    let g = gather(&mem, APP, Storage::Card).unwrap();
    let steps = pending_steps(&mem, APP, &g, Storage::Card).unwrap();
    let kinds: Vec<&str> = steps.iter().map(|s| s.kind).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "copy_content").count(), 3);
    assert_eq!(kinds.iter().filter(|k| **k == "ns_storage_flip").count(), 3);
    assert_eq!(kinds.iter().filter(|k| **k == "source_delete").count(), 3);
    assert!(kinds.ends_with(&["header_field_clear", "index_event"]));
    go(&mut mem, Storage::Card).unwrap();
    let g = gather(&mem, APP, Storage::Card).unwrap();
    assert!(
        pending_steps(&mem, APP, &g, Storage::Card)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_unfinished_console_move_that_only_needs_its_source_cleaned_is_marked_finished() {
    // The console flipped everything and copied everything but died before deleting the source
    // (menu flag 0xc): finishing deletes the leftovers and marks the entry finished.
    let mut mem = Mem::quest(Storage::Console);
    let copies = mem.files[0].clone();
    mem.files[1] = copies;
    mem.dbs[1] = mem.dbs[0].clone();
    let mut value = mem.ns[&APP].clone();
    for r in value.records.clone() {
        value.set_storage(r.title_id, 5);
    }
    mem.ns.insert(APP, value);
    mem.index.entries[1].1 = 0xc;
    let report = go(&mut mem, Storage::Card).unwrap();
    assert_eq!(report.records_flipped, 0);
    assert!(report.completed);
    assert_eq!(mem.index.flags_of(APP), Some(0xf));
    assert!(mem.files[0].is_empty() && mem.dbs[0].is_empty());
    nothing_lost(&mem);
}

#[test]
fn undoing_a_move_whose_copies_sit_on_the_card_changes_nothing_on_the_console_storage() {
    // The console storage still holds the whole game; a copy was made on the card (with a
    // differently serialised list entry). Putting the game back only cleans the card, so a run that
    // cannot write the console storage works, and the console's own list entries stay as they are.
    let mut mem = Mem::quest(Storage::Console);
    mem.files[1] = mem.files[0].clone();
    mem.dbs[1] = mem.dbs[0]
        .iter()
        .map(|(k, v)| {
            let mut v = v.clone();
            v.extend_from_slice(&[0u8; 8]); // trailing bytes the console's entry does not have
            (k.clone(), v)
        })
        .collect();
    mem.writable = false;
    let console_before = (
        mem.files[0].clone(),
        mem.dbs[0].clone(),
        mem.ns[&APP].to_bytes(),
    );
    let report = go(&mut mem, Storage::Console).unwrap();
    assert_eq!(report.files_deleted, 6);
    assert_eq!(report.records_flipped, 0);
    assert!(mem.files[1].is_empty() && mem.dbs[1].is_empty());
    assert_eq!(
        (
            mem.files[0].clone(),
            mem.dbs[0].clone(),
            mem.ns[&APP].to_bytes()
        ),
        console_before
    );
}

#[test]
fn a_record_that_is_stored_elsewhere_or_has_no_content_list_is_refused() {
    let mut mem = Mem::quest(Storage::Console);
    let mut value = mem.ns[&APP].clone();
    value.set_storage(PATCH, 2); // game card
    mem.ns.insert(APP, value);
    assert!(
        go(&mut mem, Storage::Card)
            .unwrap_err()
            .to_string()
            .contains("not supported")
    );
    let mut mem = Mem::quest(Storage::Console);
    mem.dbs[0].retain(|(k, _)| key_title(k) != Some(DLC));
    assert!(
        go(&mut mem, Storage::Card)
            .unwrap_err()
            .to_string()
            .contains("no content list entry")
    );
}

/// Runs another world but cuts the power before the `at`-th mutation, and never defers cleanup.
struct Cut<'a, W: World>(&'a mut W, usize, usize);

impl<W: World> Cut<'_, W> {
    fn tick(&mut self) -> Result<()> {
        self.1 += 1;
        if self.1 == self.2 {
            bail!("power cut at mutation {}", self.1);
        }
        Ok(())
    }
}

impl<W: World> World for Cut<'_, W> {
    fn ns_value(&self, a: u64) -> Result<NsValue> {
        self.0.ns_value(a)
    }
    fn ns_index(&self) -> Result<NsIndex> {
        self.0.ns_index()
    }
    fn db_entries(&self, s: Storage) -> Result<Vec<DbEntry>> {
        self.0.db_entries(s)
    }
    fn presence(&self, s: Storage, i: &[u8; 16], z: u64) -> Result<Presence> {
        self.0.presence(s, i, z)
    }
    fn verify(&self, s: Storage, i: &[u8; 16], z: u64) -> Result<bool> {
        self.0.verify(s, i, z)
    }
    fn can_write_console(&self) -> bool {
        self.0.can_write_console()
    }
    fn defers_cleanup(&self, _: Storage) -> bool {
        false
    }
    fn copy(&mut self, f: Storage, t: Storage, i: &[u8; 16], z: u64) -> Result<()> {
        self.tick()?;
        self.0.copy(f, t, i, z)
    }
    fn delete(&mut self, s: Storage, i: &[u8; 16]) -> Result<bool> {
        self.tick()?;
        self.0.delete(s, i)
    }
    fn db_put(&mut self, s: Storage, e: &DbEntry) -> Result<()> {
        self.tick()?;
        self.0.db_put(s, e)
    }
    fn db_remove(&mut self, s: Storage, t: u64) -> Result<()> {
        self.tick()?;
        self.0.db_remove(s, t)
    }
    fn ns_edit(
        &mut self,
        a: u64,
        e: &mut dyn FnMut(&mut NsValue, &mut NsIndex) -> Result<()>,
    ) -> Result<()> {
        self.tick()?;
        self.0.ns_edit(a, e)
    }
}

/// Proof A: the engine replays the console's own move of Pokemon Quest (captures `r5` before and
/// `r6` after, base + update + extra content, console storage -> memory card) and ends with the
/// console's records, content databases and file sets byte for byte.
mod replay {
    use super::*;
    use crate::core::installer;
    use crate::core::nand::Keys;
    use crate::core::savefs::SaveContainer;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    const QUEST: u64 = 0x01005d100807a000;

    fn lab() -> Option<PathBuf> {
        let dir = PathBuf::from(
            std::env::var("SWITCH_SD_MGR_SDLAB").unwrap_or_else(|_| "../scratch/sd-lab".into()),
        );
        (dir.join("r5-quest-fixed-baseline/saves").is_dir()
            && dir.join("r6-quest-moved/saves").is_dir())
        .then_some(dir)
    }

    fn keys() -> Keys {
        Keys::load(Path::new(&format!(
            "{}/switch-sd-backups/keys/prod.keys",
            std::env::var("HOME").unwrap()
        )))
        .unwrap()
    }

    fn save(dir: &Path, name: &str) -> SaveContainer {
        SaveContainer::parse(std::fs::read(dir.join(format!("saves/save_{name}"))).unwrap())
            .unwrap()
    }

    /// A scratch SD root rebuilt from a capture: the card token and the encrypted saves.
    fn sd_root(root: &Path, capture: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        let nintendo = dir.join("emuMMC/RAW1/Nintendo");
        std::fs::create_dir_all(nintendo.join("Contents/registered")).unwrap();
        std::fs::create_dir_all(nintendo.join("save")).unwrap();
        std::fs::copy(
            capture.join("sd/private"),
            nintendo.join("Contents/private"),
        )
        .unwrap();
        for f in std::fs::read_dir(capture.join("sd/save")).unwrap() {
            let f = f.unwrap();
            std::fs::copy(f.path(), nintendo.join("save").join(f.file_name())).unwrap();
        }
        std::fs::write(
            dir.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x3a30000\npath=emuMMC/RAW1\nid=0x00000000\nnintendo_path=emuMMC/RAW1/Nintendo\n",
        )
        .unwrap();
        dir
    }

    /// `<HASH>/<id>.nca` names of the card's registered content listed in a capture's tree.
    fn card_names(capture: &Path) -> BTreeSet<String> {
        std::fs::read_to_string(capture.join("sd/tree.txt"))
            .unwrap()
            .lines()
            .filter_map(|line| {
                let (_, rel) = line.split_once('\t')?;
                let rest = rel.split("Contents/registered/").nth(1)?;
                let mut parts = rest.split('/');
                Some(format!("{}/{}", parts.next()?, parts.next()?))
            })
            .collect()
    }

    fn user_names(capture: &Path) -> BTreeSet<String> {
        std::fs::read_to_string(capture.join("user-registered.txt"))
            .unwrap()
            .split_whitespace()
            .map(str::to_string)
            .collect()
    }

    fn name_of(id: &[u8; 16]) -> String {
        format!("{}/{}.nca", hash_dir(id), hex(id))
    }

    struct Replay {
        ns: BTreeMap<u64, NsValue>,
        index: NsIndex,
        nand_db: Vec<u8>,
        sd: SdTarget,
        user: BTreeSet<String>,
        card: BTreeSet<String>,
    }

    impl World for Replay {
        fn ns_value(&self, app: u64) -> Result<NsValue> {
            Ok(self.ns[&app].clone())
        }
        fn ns_index(&self) -> Result<NsIndex> {
            Ok(self.index.clone())
        }
        fn db_entries(&self, side: Storage) -> Result<Vec<DbEntry>> {
            match side {
                Storage::Console => ncmdb::parse_imkv(&self.nand_db),
                Storage::Card => self.sd.db_entries(),
            }
        }
        fn presence(&self, side: Storage, id: &[u8; 16], _: u64) -> Result<Presence> {
            let set = match side {
                Storage::Console => &self.user,
                Storage::Card => &self.card,
            };
            Ok(if set.contains(&name_of(id)) {
                Presence::Complete
            } else {
                Presence::Missing
            })
        }
        fn verify(&self, side: Storage, id: &[u8; 16], size: u64) -> Result<bool> {
            Ok(self.presence(side, id, size)? == Presence::Complete)
        }
        fn can_write_console(&self) -> bool {
            true
        }
        fn defers_cleanup(&self, _: Storage) -> bool {
            false
        }
        fn copy(&mut self, _: Storage, to: Storage, id: &[u8; 16], _: u64) -> Result<()> {
            match to {
                Storage::Console => self.user.insert(name_of(id)),
                Storage::Card => self.card.insert(name_of(id)),
            };
            Ok(())
        }
        fn delete(&mut self, side: Storage, id: &[u8; 16]) -> Result<bool> {
            Ok(match side {
                Storage::Console => self.user.remove(&name_of(id)),
                Storage::Card => self.card.remove(&name_of(id)),
            })
        }
        fn db_put(&mut self, side: Storage, entry: &DbEntry) -> Result<()> {
            match side {
                Storage::Console => {
                    self.nand_db = ops::ncm_upsert(&self.nand_db, std::slice::from_ref(entry))?;
                }
                Storage::Card => {
                    self.sd.db_upsert(std::slice::from_ref(entry), 1795770772)?;
                }
            }
            Ok(())
        }
        fn db_remove(&mut self, side: Storage, title_id: u64) -> Result<()> {
            match side {
                Storage::Console => self.nand_db = ops::ncm_remove(&self.nand_db, title_id)?,
                Storage::Card => {
                    self.sd.db_remove(&[title_id], 1795770772)?;
                }
            }
            Ok(())
        }
        fn ns_edit(
            &mut self,
            app: u64,
            edit: &mut dyn FnMut(&mut NsValue, &mut NsIndex) -> Result<()>,
        ) -> Result<()> {
            let mut value = self.ns[&app].clone();
            edit(&mut value, &mut self.index)?;
            self.ns.insert(app, value);
            Ok(())
        }
    }

    #[test]
    #[ignore = "needs the lab captures r5-quest-fixed-baseline and r6-quest-moved (SWITCH_SD_MGR_SDLAB) and prod.keys"]
    fn lab_replay_of_the_console_move_of_pokemon_quest_matches_the_capture() {
        let Some(lab) = lab() else {
            eprintln!("no lab data: skipping");
            return;
        };
        let keys = keys();
        let (before, after) = (
            lab.join("r5-quest-fixed-baseline"),
            lab.join("r6-quest-moved"),
        );
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-move-lab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (sd_before, sd_after) = (
            sd_root(&root, &before, "before"),
            sd_root(&root, &after, "after"),
        );
        let private = save(&before, "8000000000000043")
            .read_file("/private")
            .unwrap();
        let sd = SdTarget::open(&sd_before, &keys, &private).unwrap();
        let ns_before = save(&before, "8000000000000040");
        let mut world = Replay {
            ns: BTreeMap::from([(
                QUEST,
                NsValue::parse(&ns_before.read_file(&installer::kvs_path(QUEST)).unwrap()).unwrap(),
            )]),
            index: NsIndex::parse(&ns_before.read_file("/index").unwrap()).unwrap(),
            nand_db: save(&before, "8000000000000121")
                .read_file("/meta/imkvdb.arc")
                .unwrap(),
            sd,
            user: user_names(&before),
            card: card_names(&before),
        };
        let report = run(&mut world, QUEST, Storage::Card, &MoveOptions::default()).unwrap();
        eprintln!("{}", report.steps.join("\n"));
        assert_eq!(
            (
                report.files_copied,
                report.files_deleted,
                report.records_flipped
            ),
            (10, 10, 3)
        );
        // The ns record and the menu index equal the console's.
        let ns_after = save(&after, "8000000000000040");
        assert_eq!(
            world.ns[&QUEST].to_bytes(),
            ns_after.read_file(&installer::kvs_path(QUEST)).unwrap(),
            "the application record"
        );
        let real_index = NsIndex::parse(&ns_after.read_file("/index").unwrap()).unwrap();
        assert_eq!(world.index.entries, real_index.entries, "the index entries");
        assert_eq!(world.index.counter, real_index.counter, "the index counter");
        // Both content databases equal the console's, byte for byte.
        assert_eq!(
            world.nand_db,
            save(&after, "8000000000000121")
                .read_file("/meta/imkvdb.arc")
                .unwrap(),
            "the console storage's content database"
        );
        let target_after = SdTarget::open(&sd_after, &keys, &private).unwrap();
        assert_eq!(
            world.sd.db_imkv().unwrap(),
            target_after.db_imkv().unwrap(),
            "the memory card's content database"
        );
        // The files: what left the console storage and what arrived on the card.
        assert_eq!(
            world.user,
            user_names(&after),
            "the console storage's files"
        );
        assert_eq!(world.card, card_names(&after), "the memory card's files");
        eprintln!("records, index, both content databases and both file sets equal the console's");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "needs the lab captures r5-quest-fixed-baseline and r6-quest-moved (SWITCH_SD_MGR_SDLAB) and prod.keys"]
    fn lab_replay_cut_at_every_step_finishes_to_the_same_result() {
        let Some(lab) = lab() else {
            eprintln!("no lab data: skipping");
            return;
        };
        let keys = keys();
        let before = lab.join("r5-quest-fixed-baseline");
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-move-cut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let private = save(&before, "8000000000000043")
            .read_file("/private")
            .unwrap();
        let ns_before = save(&before, "8000000000000040");
        let fresh = |tag: &str| -> Replay {
            let sd_dir = sd_root(&root, &before, tag);
            Replay {
                ns: BTreeMap::from([(
                    QUEST,
                    NsValue::parse(&ns_before.read_file(&installer::kvs_path(QUEST)).unwrap())
                        .unwrap(),
                )]),
                index: NsIndex::parse(&ns_before.read_file("/index").unwrap()).unwrap(),
                nand_db: save(&before, "8000000000000121")
                    .read_file("/meta/imkvdb.arc")
                    .unwrap(),
                sd: SdTarget::open(&sd_dir, &keys, &private).unwrap(),
                user: user_names(&before),
                card: card_names(&before),
            }
        };
        let finished = |w: &Replay| {
            (
                w.ns[&QUEST].to_bytes(),
                w.index.entries.clone(),
                w.index.counter,
                w.nand_db.clone(),
                w.sd.db_imkv().unwrap(),
                w.user.clone(),
                w.card.clone(),
            )
        };
        let mut reference = fresh("reference");
        run(
            &mut reference,
            QUEST,
            Storage::Card,
            &MoveOptions::default(),
        )
        .unwrap();
        let want = finished(&reference);
        let mut cut = 1;
        loop {
            let mut world = fresh(&format!("cut{cut}"));
            let crashed = run(
                &mut Cut(&mut world, 0, cut),
                QUEST,
                Storage::Card,
                &MoveOptions::default(),
            )
            .is_err();
            if !crashed {
                break;
            }
            run(&mut world, QUEST, Storage::Card, &MoveOptions::default()).unwrap();
            assert_eq!(finished(&world), want, "cut at step {cut}");
            cut += 1;
        }
        eprintln!(
            "the real Quest move, cut at each of its {} steps, always finishes to the console's result",
            cut - 1
        );
        // 10 copies, 10 deletes, 3 list entries added and removed, 3 record flips.
        assert_eq!(cut - 1, 29);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Proof B: the real write paths (BIS-encrypted FAT, NAX0, content databases, ns saves) on a
/// rehearsal copy of a card: the power is cut at every mutation of a real move and the resumed
/// move must end in the state of an uninterrupted one. The console storage is a copy-on-write
/// overlay over a read-only image (nothing of it is ever written), the memory card a scratch copy
/// of its folder (files hard-linked, so every round starts clean without copying gigabytes).
mod real {
    use super::*;
    use crate::core::installer::Image;
    use crate::core::nand::Keys;
    use crate::core::overlay as ov;
    use crate::core::sdinstall::SdTarget;
    use std::path::{Path, PathBuf};

    fn setup() -> Option<(PathBuf, u64, PathBuf, Storage, u64)> {
        let image = PathBuf::from(std::env::var_os("SWITCH_SD_MGR_MOVE_IMAGE")?);
        let base: u64 = std::env::var("SWITCH_SD_MGR_MOVE_BASE")
            .ok()?
            .parse()
            .ok()?;
        let sd = PathBuf::from(std::env::var_os("SWITCH_SD_MGR_MOVE_SD")?);
        let to = match std::env::var("SWITCH_SD_MGR_MOVE_TO").ok()?.as_str() {
            "nand" => Storage::Console,
            "sd" => Storage::Card,
            _ => return None,
        };
        let app = u64::from_str_radix(&std::env::var("SWITCH_SD_MGR_MOVE_APP").ok()?, 16).ok()?;
        Some((image, base, sd, to, app))
    }

    /// Recreates `from` below `to`: folders are made, files hard-linked (copied when that fails).
    fn link_tree(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                link_tree(&entry.path(), &target);
            } else if std::fs::hard_link(entry.path(), &target).is_err() {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }

    fn overlay(image: &Path, base: u64, spill: &Path) -> ov::OverlayShared {
        let partitions = ov::gpp_partitions(image, base).unwrap();
        let end = partitions.iter().map(|p| p.start + p.len).max().unwrap();
        ov::OverlayShared::new(ov::OverlayDevice::open(image, spill, Some((base, end))).unwrap())
    }

    type State = (
        Vec<u8>,
        Vec<u8>,
        Vec<DbEntry>,
        Vec<DbEntry>,
        Vec<(String, bool, bool)>,
    );

    /// Everything a move changes, read back: the record, the index, both content lists and, for
    /// every file of the game, whether each storage holds a verified copy of it.
    fn state(world: &RealWorld, app: u64) -> State {
        let value = world.ns_value(app).unwrap();
        let mut files = Vec::new();
        for side in [Storage::Console, Storage::Card] {
            for (key, entry) in world.db_entries(side).unwrap() {
                if value
                    .records
                    .iter()
                    .any(|r| key_title(&key) == Some(r.title_id))
                {
                    for (id, size) in content_infos(&entry).unwrap() {
                        let name = hex(&id);
                        if !files.iter().any(|(n, _, _)| *n == name) {
                            files.push((
                                name,
                                world.verify(Storage::Console, &id, size).unwrap(),
                                world.verify(Storage::Card, &id, size).unwrap(),
                            ));
                        }
                    }
                }
            }
        }
        files.sort();
        let own = |db: Vec<DbEntry>| -> Vec<DbEntry> {
            db.into_iter()
                .filter(|(k, _)| {
                    value
                        .records
                        .iter()
                        .any(|r| key_title(k) == Some(r.title_id))
                })
                .collect()
        };
        (
            value.to_bytes(),
            world.ns_index().unwrap().to_bytes(),
            own(world.db_entries(Storage::Console).unwrap()),
            own(world.db_entries(Storage::Card).unwrap()),
            files,
        )
    }

    #[test]
    #[ignore = "needs a rehearsal image and SD copy: SWITCH_SD_MGR_MOVE_{IMAGE,BASE,SD,TO,APP} and prod.keys"]
    fn a_real_move_cut_at_every_step_finishes_to_the_state_of_an_uninterrupted_one() {
        let Some((image_path, base, sd_source, to, app)) = setup() else {
            eprintln!("no rehearsal data: skipping");
            return;
        };
        let keys = Keys::load(Path::new(&format!(
            "{}/switch-sd-backups/keys/prod.keys",
            std::env::var("HOME").unwrap()
        )))
        .unwrap();
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-move-real-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let from = if to == Storage::Console {
            Storage::Card
        } else {
            Storage::Console
        };
        // One round: build a fresh rehearsal, cut the move at mutation `cut` (0 = no cut), then run
        // towards `finish` and return the state. None when the move had fewer than `cut` mutations.
        let round = |tag: &str, cut: usize, finish: Storage| -> Option<State> {
            let dir = root.join(tag);
            let outcome = {
                let sd_root = dir.join("sd");
                link_tree(&sd_source, &sd_root);
                let shared = overlay(&image_path, base, &dir.join("spill"));
                let image = Image::overlaid(&image_path, base, &keys, &shared);
                let target = SdTarget::for_image(&sd_root, &image).unwrap();
                let job = MoveJob {
                    image: &image,
                    target: &target,
                    sd_root: &sd_root,
                    timestamp: 1795770772,
                    nand_writable: true,
                };
                let mut world = RealWorld::new(&job).unwrap();
                let options = MoveOptions::default();
                if cut == 0 && finish == from {
                    // The state before anything happens.
                    Some(state(&world, app))
                } else if cut > 0 && run(&mut Cut(&mut world, 0, cut), app, to, &options).is_ok() {
                    None
                } else {
                    // A fresh program start looks at the card the same way as this rerun.
                    run(&mut Cut(&mut world, 0, usize::MAX), app, finish, &options).unwrap();
                    Some(state(&world, app))
                }
            };
            let _ = std::fs::remove_dir_all(&dir);
            outcome
        };
        // The state before the move, and the uninterrupted move as the reference.
        let initial = round("initial", 0, from).unwrap();
        let want = round("reference", 0, to).unwrap();
        let (to_console, to_card) = (to == Storage::Console, to == Storage::Card);
        assert!(
            want.4
                .iter()
                .all(|(_, c, s)| *c == to_console && *s == to_card),
            "{:?}",
            want.4
        );
        let storage_ids = |state: &State| -> Vec<u8> {
            NsValue::parse(&state.0)
                .unwrap()
                .records
                .iter()
                .map(|r| r.storage_id)
                .collect()
        };
        let mut cut = 1usize;
        while let Some(finished) = round(&format!("forward{cut}"), cut, to) {
            assert_eq!(finished, want, "finishing after a cut at mutation {cut}");
            let undone = round(&format!("back{cut}"), cut, from).unwrap();
            // Put back: every file only on the source, its lists as they were, every record there.
            assert_eq!(undone.4, initial.4, "files after undoing a cut at {cut}");
            assert_eq!(
                (&undone.2, &undone.3),
                (&initial.2, &initial.3),
                "lists, cut {cut}"
            );
            assert_eq!(
                storage_ids(&undone),
                storage_ids(&initial),
                "records, cut {cut}"
            );
            eprintln!("cut at mutation {cut}: finishing and undoing both end clean");
            cut += 1;
        }
        eprintln!(
            "the move has {} mutations; every cut finished and undid correctly",
            cut - 1
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
