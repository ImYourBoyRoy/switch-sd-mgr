// ./src-tauri/src/core/titles.rs
//! Read-only inventory of the games installed in an emuMMC (or any NAND image).
//! Operational Notes: Horizon spreads what it knows about an installed title over several system
//! saves; this module decodes them and cross-checks them so the toolkit can list, and later add or
//! remove, applications, updates and DLC without the console:
//!   * `8000000000000121` content meta database (what content each title owns),
//!   * `8000000000000040` ns application records (`/kvs/<app id, little-endian hex>.val` plus `/index`),
//!   * `8000000000000180` version list and `8000000000000045` required-version list,
//!   * `80000000000000e1` ES tickets (`ticket_list.bin` and `ticket.bin`, parallel 16000-slot arrays).
//!
//! An application whose records are all hollow (no content, not in the content database) is *archived*:
//! the console keeps the entry of a game that was uninstalled (`App::is_archived`, docs/FORMATS.md).
//!
//! Layouts were learned from before/after snapshots of real installs (docs/FORMATS.md).
use super::ncmdb;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::collections::BTreeMap;

/// ns application record: header size before the content storage records.
pub const NS_RECORD_HEADER: usize = 0x208;
/// One content storage record: content meta key (0x10) + storage id + padding.
pub const NS_RECORD_SIZE: usize = 0x18;
/// Slot sizes of the ES ticket arrays.
pub const TICKET_LIST_SLOT: usize = 32;
pub const TICKET_SLOT: usize = 1024;
/// A free-slot marker ends the used part of `ticket_list.bin`.
const TICKET_LIST_END: [u8; 32] = {
    let mut marker = [0xffu8; 32];
    marker[28] = 0;
    marker[29] = 0;
    marker[30] = 0;
    marker[31] = 0;
    marker
};

/// Raw bytes of the files the inventory reads. Build it with `load_from_system` or by hand in tests.
#[derive(Default, Clone)]
pub struct RawTitleData {
    /// `/meta/imkvdb.arc` of save 0121.
    pub ncm_user_db: Vec<u8>,
    /// `/meta/imkvdb.arc` of the SD card's `Nintendo/save/8000000000000124` (content stored on the
    /// SD card). None when the card was not given, so SD content cannot be cross-checked.
    pub ncm_sd_db: Option<Vec<u8>>,
    /// `(file name without ".val", bytes)` for every `/kvs/*.val` of save 0040.
    pub ns_records: Vec<(String, Vec<u8>)>,
    /// `/version_list_header` and `/version_list_db` of save 0180.
    pub version_list: (Vec<u8>, Vec<u8>),
    /// `/req_version_header` and `/req_version_db` of save 0045.
    pub required_versions: (Vec<u8>, Vec<u8>),
    /// `/ticket_list.bin` and `/ticket.bin` of save 00e1.
    pub tickets: (Vec<u8>, Vec<u8>),
}

/// The save files the inventory needs: (save path in SYSTEM, [files inside it]).
pub const SAVES: [(&str, &[&str]); 4] = [
    ("/save/8000000000000121", &["/meta/imkvdb.arc"]),
    (
        "/save/8000000000000180",
        &["/version_list_header", "/version_list_db"],
    ),
    (
        "/save/8000000000000045",
        &["/req_version_header", "/req_version_db"],
    ),
    (
        "/save/80000000000000e1",
        &["/ticket_list.bin", "/ticket.bin"],
    ),
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContentRef {
    pub content_id: String,
    pub size: u64,
    /// ncm content type: 0 meta, 1 program, 2 data, 3 control, 4 html document, 5 legal, 6 delta.
    pub content_type: u8,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Ticket {
    pub slot: usize,
    pub rights_id: String,
    /// "common" or "personalized".
    pub key_type: &'static str,
    pub master_key_revision: u8,
    pub issuer: String,
    pub signature_type: u32,
}

#[derive(Debug, Clone)]
pub struct Record {
    pub title_id: String,
    pub version: u32,
    /// "application", "patch" (update), "add-on" (DLC) or "other".
    pub kind: &'static str,
    /// "built-in user" (the NAND USER partition), "sd card" or a raw id.
    pub storage: String,
    /// Content meta found in the content database of the record's storage (the console can only
    /// start what it lists). None when that database was not available to check.
    pub in_content_db: Option<bool>,
    pub contents: Vec<ContentRef>,
    pub ticket: Option<Ticket>,
}

impl Record {
    /// The console keeps this record but has nothing behind it: no content is registered and the
    /// content database of its storage, which was read, does not list it. A record whose database
    /// could not be read (`in_content_db` None) is never hollow: nothing can be said about it.
    /// A hollow update or add-on of a game that still has content is an *archived part*: the game
    /// runs, the console would download that part again (docs/FORMATS.md "Archived games").
    pub fn is_hollow(&self) -> bool {
        self.contents.is_empty() && self.in_content_db == Some(false)
    }
}

/// The JSON of a record: its fields plus `archived` (the record is hollow), derived so the two never disagree.
impl Serialize for Record {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("Record", 8)?;
        out.serialize_field("title_id", &self.title_id)?;
        out.serialize_field("version", &self.version)?;
        out.serialize_field("kind", &self.kind)?;
        out.serialize_field("storage", &self.storage)?;
        out.serialize_field("in_content_db", &self.in_content_db)?;
        out.serialize_field("contents", &self.contents)?;
        out.serialize_field("ticket", &self.ticket)?;
        out.serialize_field("archived", &self.is_hollow())?;
        out.end()
    }
}

#[derive(Debug, Clone)]
pub struct App {
    pub application_id: String,
    /// Unix time the record was last registered (header offset 0x68).
    pub registered_at: u32,
    pub records: Vec<Record>,
    /// Latest update version in the version list (None when the app is not listed).
    pub listed_version: Option<u32>,
    pub required_version: Option<u32>,
}

impl App {
    /// An archived game: the console still keeps the application's ns record (and usually its
    /// ticket) but the game was uninstalled, so **every** record is hollow. The Home screen shows
    /// such a game greyed out with a download icon. One record with content, or one that is listed
    /// in the content database, makes the application a real installation (a game that merely lost
    /// some files, or an update that is missing, is damaged, not archived). docs/FORMATS.md.
    pub fn is_archived(&self) -> bool {
        !self.records.is_empty() && self.records.iter().all(Record::is_hollow)
    }
}

/// The JSON of an application: its fields plus `archived`, derived from the records so the two can
/// never disagree (every face prints the same JSON).
impl Serialize for App {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("App", 6)?;
        out.serialize_field("application_id", &self.application_id)?;
        out.serialize_field("registered_at", &self.registered_at)?;
        out.serialize_field("records", &self.records)?;
        out.serialize_field("listed_version", &self.listed_version)?;
        out.serialize_field("required_version", &self.required_version)?;
        out.serialize_field("archived", &self.is_archived())?;
        out.end()
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Inventory {
    pub apps: Vec<App>,
    pub ticket_count: usize,
    /// Cross-check findings (inconsistencies an installer or the console would trip over).
    pub warnings: Vec<String>,
    /// Content database entries that no application record references.
    pub unreferenced_content_meta: Vec<String>,
}

fn u32le(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn u64le(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

/// Application id from a kvs file name: the id's little-endian bytes as hex.
pub fn app_id_from_kvs_name(name: &str) -> Option<u64> {
    let bytes: Vec<u8> = (0..name.len() / 2)
        .map(|i| u8::from_str_radix(name.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

/// The kvs file name for an application id (the inverse of `app_id_from_kvs_name`).
pub fn kvs_name(app_id: u64) -> String {
    app_id
        .to_le_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn kind_of(meta_type: u8) -> &'static str {
    match meta_type {
        0x80 => "application",
        0x81 => "patch",
        0x82 => "add-on",
        _ => "other",
    }
}

fn storage_name(id: u8) -> String {
    match id {
        3 => "built-in system".into(),
        4 => "built-in user".into(),
        5 => "sd card".into(),
        other => format!("storage {other}"),
    }
}

/// One content storage record of an ns application record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRecord {
    pub title_id: u64,
    pub version: u32,
    pub meta_type: u8,
    pub install_type: u8,
    pub storage_id: u8,
}

/// Parses an ns application record value: a 0x208-byte header (record count in its first u32, the
/// registration time at 0x68) followed by `count` 0x18-byte content storage records.
pub fn parse_ns_record(value: &[u8]) -> Result<(u32, Vec<StorageRecord>)> {
    let count = u32le(value, 0).ok_or_else(|| anyhow!("ns record is empty"))? as usize;
    let expected = NS_RECORD_HEADER + count * NS_RECORD_SIZE;
    if value.len() != expected {
        bail!(
            "ns record is {} bytes, expected {expected} for {count} content record(s)",
            value.len()
        );
    }
    let registered = u32le(value, 0x68).unwrap_or(0);
    let records = (0..count)
        .map(|i| {
            let at = NS_RECORD_HEADER + i * NS_RECORD_SIZE;
            StorageRecord {
                title_id: u64le(value, at).unwrap_or(0),
                version: u32le(value, at + 8).unwrap_or(0),
                meta_type: value[at + 12],
                install_type: value[at + 13],
                storage_id: value[at + 16],
            }
        })
        .collect();
    Ok((registered, records))
}

/// Parses the `VMDB` header shared by the version list and the required-version list:
/// returns (record count, capacity in records).
pub fn parse_vmdb_header(header: &[u8]) -> Result<(usize, usize)> {
    if header.len() < 24 || &header[4..8] != b"VMDB" {
        bail!("Not a VMDB header");
    }
    Ok((
        u32le(header, 16).unwrap_or(0) as usize,
        u32le(header, 20).unwrap_or(0) as usize,
    ))
}

/// Version list: 16-byte records `{ application id, version, version }`, sorted by id, led by a
/// zero-id sentinel record. Returns application id -> latest update version.
pub fn parse_version_list(header: &[u8], db: &[u8]) -> Result<BTreeMap<u64, u32>> {
    let (count, capacity) = parse_vmdb_header(header)?;
    if count > capacity || count * 16 > db.len() {
        bail!("version list header is inconsistent with its data");
    }
    Ok((0..count)
        .filter_map(|i| {
            let id = u64le(db, i * 16)?;
            (id != 0).then(|| (id, u32le(db, i * 16 + 8).unwrap_or(0)))
        })
        .collect())
}

/// Required-version list: 16-byte records `{ application id, version, padding }` in install order.
pub fn parse_required_versions(header: &[u8], db: &[u8]) -> Result<BTreeMap<u64, u32>> {
    let (count, capacity) = parse_vmdb_header(header)?;
    if count > capacity || count * 16 > db.len() {
        bail!("required-version header is inconsistent with its data");
    }
    Ok((0..count)
        .filter_map(|i| Some((u64le(db, i * 16)?, u32le(db, i * 16 + 8)?)))
        .collect())
}

/// Tickets in use: `ticket_list.bin` holds 32-byte slots (rights id first) up to an end marker slot
/// (28 bytes of 0xff); `ticket.bin` holds the ticket of each slot in a 1024-byte slot.
pub fn parse_tickets(list: &[u8], bin: &[u8]) -> Vec<Ticket> {
    let mut out = Vec::new();
    for slot in 0..list.len() / TICKET_LIST_SLOT {
        let entry = &list[slot * TICKET_LIST_SLOT..(slot + 1) * TICKET_LIST_SLOT];
        if entry == TICKET_LIST_END || entry.iter().all(|&b| b == 0) {
            break;
        }
        let rights_id = hex(&entry[..16]);
        let body = bin.get(slot * TICKET_SLOT..(slot + 1) * TICKET_SLOT);
        // The master key revision is the rights id's last byte: the ticket's own field at 0x145
        // disagrees with it in about a third of real tickets and is not what the console uses.
        let (key_type, _field_revision, issuer, sig) =
            body.and_then(ticket_fields)
                .unwrap_or(("unknown", 0, String::new(), 0));
        out.push(Ticket {
            slot,
            rights_id,
            key_type,
            master_key_revision: entry[15],
            issuer,
            signature_type: sig,
        });
    }
    out
}

/// Body offset of a ticket for each signature type (signature + padding before the issuer).
pub fn ticket_body_offset(signature_type: u32) -> Option<usize> {
    match signature_type {
        0x10000 | 0x10003 => Some(4 + 0x200 + 0x3c),
        0x10001 | 0x10004 => Some(4 + 0x100 + 0x3c),
        0x10002 | 0x10005 => Some(4 + 0x3c + 0x40),
        _ => None,
    }
}

fn ticket_fields(slot: &[u8]) -> Option<(&'static str, u8, String, u32)> {
    let sig = u32le(slot, 0)?;
    let body = slot.get(ticket_body_offset(sig)?..)?;
    let issuer = String::from_utf8_lossy(body.get(..0x40)?)
        .trim_end_matches('\0')
        .to_string();
    let key_type = match *body.get(0x141)? {
        0 => "common",
        1 => "personalized",
        _ => "unknown",
    };
    Some((key_type, *body.get(0x145)?, issuer, sig))
}

/// Normalizes a ticket the way the console's own copy is stored: some tools (158 of the 510 real
/// tickets of the survey) put the master key generation in the properties field and leave the
/// ticket's master key revision byte at 0. The revision byte is what selects the title key, so it
/// is set from the rights id's last byte and the properties field is cleared. Only that exact
/// pattern is touched; returns true when the ticket was changed. Checked against the Pokemon Quest
/// base ticket, whose installed copy has the two bytes swapped relative to the NSP.
pub fn normalize_ticket(ticket: &mut [u8]) -> bool {
    let Some(sig) = u32le(ticket, 0) else {
        return false;
    };
    let Some(body) = ticket_body_offset(sig) else {
        return false;
    };
    let Some(generation) = ticket.get(body + 0x160 + 15).copied() else {
        return false;
    };
    let (rev_at, props_at) = (body + 0x145, body + 0x146);
    let Some(&revision) = ticket.get(rev_at) else {
        return false;
    };
    let props = u16::from_le_bytes([
        ticket.get(props_at).copied().unwrap_or(0xff),
        ticket.get(props_at + 1).copied().unwrap_or(0xff),
    ]);
    if generation != 0 && revision == 0 && props == u16::from(generation) {
        ticket[rev_at] = generation;
        ticket[props_at] = 0;
        ticket[props_at + 1] = 0;
        return true;
    }
    false
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Builds the inventory from raw save data, cross-checking the databases.
pub fn inventory(raw: &RawTitleData) -> Result<Inventory> {
    let mut inv = Inventory::default();
    type MetaDb = BTreeMap<(u64, u32, u8), Vec<u8>>;
    let load_db = |bytes: &[u8]| -> Result<MetaDb> {
        Ok(ncmdb::parse_imkv(bytes)?
            .into_iter()
            .filter(|(key, _)| key.len() >= 13)
            .map(|(key, value)| {
                (
                    (
                        u64le(&key, 0).unwrap_or(0),
                        u32le(&key, 8).unwrap_or(0),
                        key[12],
                    ),
                    value,
                )
            })
            .collect())
    };
    let meta = load_db(&raw.ncm_user_db)?;
    let sd_meta = raw.ncm_sd_db.as_deref().map(load_db).transpose()?;
    let listed = parse_version_list(&raw.version_list.0, &raw.version_list.1)?;
    let required = parse_required_versions(&raw.required_versions.0, &raw.required_versions.1)?;
    let tickets = parse_tickets(&raw.tickets.0, &raw.tickets.1);
    inv.ticket_count = tickets.len();
    let by_title: BTreeMap<u64, &Ticket> = tickets
        .iter()
        .filter_map(|t| {
            let id = u64::from_str_radix(&t.rights_id[..16], 16).ok()?;
            Some((id, t))
        })
        .collect();
    let mut referenced = std::collections::BTreeSet::new();
    for (name, value) in &raw.ns_records {
        let Some(app_id) = app_id_from_kvs_name(name) else {
            inv.warnings
                .push(format!("unrecognised ns record file name {name}"));
            continue;
        };
        let (registered_at, storage) = match parse_ns_record(value) {
            Ok(parsed) => parsed,
            Err(error) => {
                inv.warnings.push(format!("{app_id:016x}: {error}"));
                continue;
            }
        };
        let mut records = Vec::new();
        // Findings about this application; an archived game's are dropped (see below).
        let mut app_warnings: Vec<String> = Vec::new();
        for s in storage {
            let key = (s.title_id, s.version, s.meta_type);
            // The record's storage decides which content database must list it.
            let db: Option<&MetaDb> = match s.storage_id {
                4 => Some(&meta),
                5 => sd_meta.as_ref(),
                _ => None,
            };
            if s.storage_id == 4 {
                referenced.insert(key);
            }
            let value = db.and_then(|d| d.get(&key));
            let contents = value
                .map(|v| {
                    let count = u16::from_le_bytes([v[2], v[3]]) as usize;
                    let ext = u16::from_le_bytes([v[0], v[1]]) as usize;
                    (0..count)
                        .filter_map(|i| {
                            let at = 8 + ext + i * 24;
                            let rec = v.get(at..at + 24)?;
                            let mut size = [0u8; 8];
                            size[..6].copy_from_slice(&rec[16..22]);
                            Some(ContentRef {
                                content_id: hex(&rec[..16]),
                                size: u64::from_le_bytes(size),
                                content_type: rec[22],
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Patches share the application's rights id in some packages; match the title id.
            let ticket = by_title.get(&s.title_id).map(|t| (*t).clone());
            // A record the content database does not list has no content either: it is hollow, an
            // archived game or an archived update or add-on, which is how the console keeps what was
            // uninstalled. That is not a disagreement, so it is not a warning.
            records.push(Record {
                title_id: format!("{:016x}", s.title_id),
                version: s.version,
                kind: kind_of(s.meta_type),
                storage: storage_name(s.storage_id),
                in_content_db: db.map(|_| value.is_some()),
                contents,
                ticket,
            });
        }
        let archived = !records.is_empty() && records.iter().all(Record::is_hollow);
        let newest_patch = records
            .iter()
            .filter(|r| r.kind == "patch" && r.storage == "built-in user" && !r.is_hollow())
            .map(|r| r.version)
            .max();
        let listed_version = listed.get(&app_id).copied();
        if let Some(patch) = newest_patch
            && listed_version != Some(patch)
            && let list = listed_version.unwrap_or(0)
        {
            app_warnings.push(format!(
                "{app_id:016x}: newest patch is v{patch} but the version list says v{list}"
            ));
        }
        // An archived game has nothing in the content database on purpose, so "missing from the
        // content database" is how it looks, not a disagreement.
        if !archived {
            inv.warnings.extend(app_warnings);
        }
        inv.apps.push(App {
            application_id: format!("{app_id:016x}"),
            registered_at,
            records,
            listed_version,
            required_version: required.get(&app_id).copied(),
        });
    }
    inv.apps
        .sort_by(|a, b| a.application_id.cmp(&b.application_id));
    inv.unreferenced_content_meta = meta
        .keys()
        .filter(|k| !referenced.contains(k) && matches!(k.2, 0x80..=0x82))
        .map(|k| format!("{:016x} v{} ({})", k.0, k.1, kind_of(k.2)))
        .collect();
    Ok(inv)
}

/// Reads the SD-storage content database of the emuMMC on a mounted card (the NAX0-encrypted save
/// `Nintendo/save/8000000000000124`, decrypted with the console's SD seed; see `sdstorage`).
/// Ok(None) when the card has no such save or it holds no database (nothing was ever installed to the
/// SD card).
pub fn read_sd_content_db(
    sd_root: &std::path::Path,
    keys: &super::nand::Keys,
    seed: &[u8; 16],
) -> Result<Option<Vec<u8>>> {
    let nintendo = super::sdstorage::nintendo_dir(sd_root)?;
    super::sdstorage::read_content_db(&nintendo, keys, seed)
}

/// Reads the databases out of the SYSTEM partition of an emuMMC (read-only).
pub fn load_from_system<R: std::io::Read + std::io::Seek>(
    source: R,
    base: u64,
    keys: &super::nand::Keys,
) -> Result<RawTitleData> {
    use super::savefs::SaveContainer;
    let mut source = source;
    let mut wanted: Vec<String> = SAVES.iter().map(|(path, _)| path.to_string()).collect();
    wanted.push("/save/8000000000000040".to_string());
    let files = super::nand::extract_system_files(&mut source, base, keys, &wanted)?;
    let save = |path: &str| -> Result<SaveContainer> {
        let bytes = files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, d)| d.clone())
            .ok_or_else(|| anyhow!("{path} missing"))?;
        SaveContainer::parse(bytes)
    };
    let ncm = save("/save/8000000000000121")?;
    let vlist = save("/save/8000000000000180")?;
    let req = save("/save/8000000000000045")?;
    let es = save("/save/80000000000000e1")?;
    let ns = save("/save/8000000000000040")?;
    let mut ns_records = Vec::new();
    for (path, _) in ns.list_files()? {
        if let Some(name) = path
            .strip_prefix("/kvs/")
            .and_then(|n| n.strip_suffix(".val"))
        {
            ns_records.push((name.to_string(), ns.read_file(&path)?));
        }
    }
    Ok(RawTitleData {
        ncm_sd_db: None,
        ncm_user_db: ncm.read_file("/meta/imkvdb.arc")?,
        ns_records,
        version_list: (
            vlist.read_file("/version_list_header")?,
            vlist.read_file("/version_list_db")?,
        ),
        required_versions: (
            req.read_file("/req_version_header")?,
            req.read_file("/req_version_db")?,
        ),
        tickets: (
            es.read_file("/ticket_list.bin")?,
            es.read_file("/ticket.bin")?,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ns_value(count: u32, time: u32, records: &[(u64, u32, u8, u8)]) -> Vec<u8> {
        let mut v = vec![0u8; NS_RECORD_HEADER];
        v[..4].copy_from_slice(&count.to_le_bytes());
        v[0x68..0x6c].copy_from_slice(&time.to_le_bytes());
        for (id, version, ty, storage) in records {
            v.extend_from_slice(&id.to_le_bytes());
            v.extend_from_slice(&version.to_le_bytes());
            v.extend_from_slice(&[*ty, 0, 0, 0, *storage, 0, 0, 0, 0, 0, 0, 0]);
        }
        v
    }

    fn vmdb_header(count: u32, capacity: u32) -> Vec<u8> {
        let mut h = vec![0u8; 24];
        h[0] = 1;
        h[4..8].copy_from_slice(b"VMDB");
        h[16..20].copy_from_slice(&count.to_le_bytes());
        h[20..24].copy_from_slice(&capacity.to_le_bytes());
        h
    }

    #[test]
    fn kvs_names_are_the_little_endian_hex_of_the_application_id() {
        assert_eq!(kvs_name(0x01005d100807a000), "00a00708105d0001");
        assert_eq!(
            app_id_from_kvs_name("00a00708105d0001"),
            Some(0x01005d100807a000)
        );
        assert_eq!(app_id_from_kvs_name("zz"), None);
        assert_eq!(app_id_from_kvs_name("00a0"), None);
    }

    #[test]
    fn an_ns_record_lists_base_update_and_dlc() {
        let value = ns_value(
            3,
            0x6b088e08,
            &[
                (0x01005d100807a000, 0, 0x80, 4),
                (0x01005d100807a800, 65536, 0x81, 4),
                (0x01005d100807b001, 0, 0x82, 4),
            ],
        );
        let (time, records) = parse_ns_record(&value).unwrap();
        assert_eq!(time, 0x6b088e08);
        assert_eq!(records.len(), 3);
        assert_eq!(records[1].version, 65536);
        assert_eq!(kind_of(records[2].meta_type), "add-on");
        assert_eq!(records[0].storage_id, 4);
        // A wrong length is refused rather than guessed at.
        assert!(parse_ns_record(&value[..value.len() - 1]).is_err());
        assert!(parse_ns_record(&[]).is_err());
    }

    #[test]
    fn version_lists_skip_the_zero_sentinel() {
        let mut db = vec![0u8; 16 * 4];
        db[..8].copy_from_slice(&0u64.to_le_bytes());
        db[8..12].copy_from_slice(&0xdead0000u32.to_le_bytes());
        db[16..24].copy_from_slice(&0x01005d100807a000u64.to_le_bytes());
        db[24..28].copy_from_slice(&65536u32.to_le_bytes());
        db[28..32].copy_from_slice(&65536u32.to_le_bytes());
        let list = parse_version_list(&vmdb_header(2, 4), &db).unwrap();
        assert_eq!(list.get(&0x01005d100807a000), Some(&65536));
        assert_eq!(list.len(), 1);
        assert!(parse_version_list(&vmdb_header(9, 4), &db).is_err());
        assert!(parse_version_list(&[0u8; 24], &db).is_err());
    }

    #[test]
    fn required_versions_are_read_in_install_order() {
        let mut db = vec![0u8; 32];
        db[..8].copy_from_slice(&1u64.to_le_bytes());
        db[16..24].copy_from_slice(&2u64.to_le_bytes());
        db[24..28].copy_from_slice(&0x20000u32.to_le_bytes());
        let list = parse_required_versions(&vmdb_header(2, 2), &db).unwrap();
        assert_eq!(list.get(&2), Some(&0x20000));
    }

    fn slot_ticket(rights_id: [u8; 16], key_gen: u8) -> Vec<u8> {
        let mut slot = vec![0u8; TICKET_SLOT];
        slot[..4].copy_from_slice(&0x10004u32.to_le_bytes());
        let body = ticket_body_offset(0x10004).unwrap();
        slot[body..body + 25].copy_from_slice(b"Root-CA00000003-XS0000002");
        slot[body + 0x141] = 0;
        slot[body + 0x145] = key_gen;
        slot[body + 0x160..body + 0x170].copy_from_slice(&rights_id);
        slot
    }

    #[test]
    fn tickets_are_read_up_to_the_end_marker() {
        let mut rid = [0u8; 16];
        rid[..8].copy_from_slice(&0x01005d100807b001u64.to_be_bytes());
        rid[15] = 4;
        let mut list = vec![0u8; 32 * 4];
        list[..16].copy_from_slice(&rid);
        list[32..64].copy_from_slice(&TICKET_LIST_END);
        // Garbage after the marker must be ignored.
        list[64..96].fill(0x55);
        let mut bin = vec![0u8; TICKET_SLOT * 4];
        bin[..TICKET_SLOT].copy_from_slice(&slot_ticket(rid, 4));
        let tickets = parse_tickets(&list, &bin);
        assert_eq!(tickets.len(), 1);
        assert_eq!(tickets[0].rights_id, "01005d100807b0010000000000000004");
        assert_eq!(tickets[0].master_key_revision, 4);
        // A ticket whose own revision field disagrees still reports the rights id's byte.
        bin[..TICKET_SLOT].copy_from_slice(&slot_ticket(rid, 9));
        assert_eq!(parse_tickets(&list, &bin)[0].master_key_revision, 4);
        assert_eq!(tickets[0].key_type, "common");
        assert!(tickets[0].issuer.starts_with("Root-CA"));
    }

    /// A content database entry for `(title, version, meta type)` with the given contents
    /// (`(content id byte, size)`), in the layout the inventory reads.
    fn db_entry(
        title: u64,
        version: u32,
        meta_type: u8,
        contents: &[(u8, u64)],
    ) -> (Vec<u8>, Vec<u8>) {
        let mut key = vec![0u8; 16];
        key[..8].copy_from_slice(&title.to_le_bytes());
        key[8..12].copy_from_slice(&version.to_le_bytes());
        key[12] = meta_type;
        let mut value = vec![0u8; 8];
        value[2..4].copy_from_slice(&(contents.len() as u16).to_le_bytes());
        for (id, size) in contents {
            let mut record = [0u8; 24];
            record[..16].fill(*id);
            record[16..22].copy_from_slice(&size.to_le_bytes()[..6]);
            record[22] = 1;
            value.extend_from_slice(&record);
        }
        (key, value)
    }

    fn raw_with(
        ns: Vec<(String, Vec<u8>)>,
        user_db: &[(Vec<u8>, Vec<u8>)],
        sd_db: Option<&[(Vec<u8>, Vec<u8>)]>,
    ) -> RawTitleData {
        RawTitleData {
            ncm_sd_db: sd_db.map(ncmdb::build_imkv_ordered),
            ncm_user_db: ncmdb::build_imkv_ordered(user_db),
            ns_records: ns,
            version_list: (vmdb_header(0, 4), vec![0u8; 64]),
            required_versions: (vmdb_header(0, 4), vec![0u8; 64]),
            tickets: (Vec::new(), Vec::new()),
        }
    }

    #[test]
    fn the_inventory_cross_checks_records_and_flags_gaps() {
        let app = 0x01005d100807a000u64;
        // The base and the update are installed, and the empty version list disagrees with the update.
        let raw = raw_with(
            vec![(
                kvs_name(app),
                ns_value(2, 1, &[(app, 0, 0x80, 4), (app + 0x800, 65536, 0x81, 4)]),
            )],
            &[
                db_entry(app, 0, 0x80, &[(1, 100)]),
                db_entry(app + 0x800, 65536, 0x81, &[(2, 50)]),
            ],
            None,
        );
        let inv = inventory(&raw).unwrap();
        assert_eq!(inv.apps.len(), 1);
        assert_eq!(inv.apps[0].records.len(), 2);
        assert_eq!(inv.warnings.len(), 1);
        assert!(inv.warnings[0].contains("version list says v0"));
        assert!(
            inv.apps[0]
                .records
                .iter()
                .all(|r| r.in_content_db == Some(true))
        );
        assert!(!inv.apps[0].is_archived());
    }

    #[test]
    fn a_hollow_update_of_a_game_with_content_is_an_archived_part_not_a_disagreement() {
        let app = 0x0100853015e86000u64;
        // Base installed, update recorded but not listed and with no content: the console would
        // download it again. No warning, the game is not archived, only that record is.
        let raw = raw_with(
            vec![(
                kvs_name(app),
                ns_value(2, 1, &[(app, 0, 0x80, 4), (app + 0x800, 65536, 0x81, 4)]),
            )],
            &[db_entry(app, 0, 0x80, &[(1, 100)])],
            None,
        );
        let inv = inventory(&raw).unwrap();
        assert!(inv.warnings.is_empty(), "{:?}", inv.warnings);
        assert!(!inv.apps[0].is_archived());
        assert!(!inv.apps[0].records[0].is_hollow() && inv.apps[0].records[1].is_hollow());
        let json = serde_json::to_value(&inv.apps[0]).unwrap();
        assert_eq!(json["archived"], false);
        assert_eq!(json["records"][0]["archived"], false);
        assert_eq!(json["records"][1]["archived"], true);
    }

    #[test]
    fn a_game_the_console_keeps_without_any_content_is_archived() {
        let app = 0x0100e65002bb8000u64;
        let sd_db: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        let raw = raw_with(
            vec![(
                kvs_name(app),
                ns_value(2, 1, &[(app, 0, 0x80, 5), (app + 0x800, 262144, 0x81, 5)]),
            )],
            &[],
            Some(&sd_db),
        );
        let inv = inventory(&raw).unwrap();
        assert!(inv.apps[0].is_archived());
        // The expected gaps of an archived game are not reported as disagreements.
        assert!(inv.warnings.is_empty(), "{:?}", inv.warnings);
        let json = serde_json::to_value(&inv.apps[0]).unwrap();
        assert_eq!(json["archived"], true);
        assert_eq!(json["application_id"], "0100e65002bb8000");
    }

    #[test]
    fn one_record_with_content_makes_the_application_a_real_installation() {
        let app = 0x0100853015e86000u64;
        // Base on the NAND with content, update recorded on the SD card with no content: not archived.
        let sd_db: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        let raw = raw_with(
            vec![(
                kvs_name(app),
                ns_value(2, 1, &[(app, 0, 0x80, 4), (app + 0x800, 262144, 0x81, 5)]),
            )],
            &[db_entry(app, 0, 0x80, &[(1, 100)])],
            Some(&sd_db),
        );
        let inv = inventory(&raw).unwrap();
        assert!(!inv.apps[0].is_archived());
        assert!(inv.warnings.is_empty(), "{:?}", inv.warnings);
        assert!(inv.apps[0].records[1].is_hollow());
        // A listed record with no files at all is not hollow either (the console lists it).
        let raw = raw_with(
            vec![(kvs_name(app), ns_value(1, 1, &[(app, 0, 0x80, 4)]))],
            &[db_entry(app, 0, 0x80, &[])],
            None,
        );
        assert!(!inventory(&raw).unwrap().apps[0].is_archived());
    }

    #[test]
    fn a_record_whose_database_could_not_be_read_is_never_called_archived() {
        let app = 0x0100e65002bb8000u64;
        // Stored on the SD card but the card's database was not given: nothing can be said.
        let raw = raw_with(
            vec![(kvs_name(app), ns_value(1, 1, &[(app, 0, 0x80, 5)]))],
            &[],
            None,
        );
        let inv = inventory(&raw).unwrap();
        assert_eq!(inv.apps[0].records[0].in_content_db, None);
        assert!(!inv.apps[0].is_archived());
        // An application with no records at all is not archived either.
        assert!(
            !App {
                application_id: "0100000000000000".into(),
                registered_at: 0,
                records: Vec::new(),
                listed_version: None,
                required_version: None,
            }
            .is_archived()
        );
    }

    #[test]
    fn tickets_with_the_generation_in_the_properties_field_are_normalized() {
        let mut rid = [0u8; 16];
        rid[15] = 4;
        let mut slot = slot_ticket(rid, 0);
        let body = ticket_body_offset(0x10004).unwrap();
        slot[body + 0x146] = 4; // properties = generation, revision byte left at 0
        assert!(normalize_ticket(&mut slot));
        assert_eq!(slot[body + 0x145], 4);
        assert_eq!(&slot[body + 0x146..body + 0x148], &[0, 0]);
        // Already normalized or unrelated tickets are left alone, and a second pass is a no-op.
        assert!(!normalize_ticket(&mut slot));
        let mut other = slot_ticket(rid, 0);
        other[body + 0x146] = 7; // properties that are not the generation
        let before = other.clone();
        assert!(!normalize_ticket(&mut other));
        assert_eq!(other, before);
        assert!(!normalize_ticket(&mut [0u8; 3]));
    }
}
