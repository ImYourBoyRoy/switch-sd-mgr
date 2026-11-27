// ./src-tauri/src/core/nspfile.rs
//! Read-only inspector for Switch packages: NSP (PFS0), XCI (HFS0 partitions) and their
//! compressed forms NSZ/XCZ.
//! Operational Notes: nothing here writes or loads file data. It reads only the container
//! headers, each `.tik` (about 0x2C0 bytes) and, with the console's keys, the small meta NCA of every
//! title to learn what the package installs (title id, version, meta type, content records,
//! requirements). With `deep` it also reads the 0xC00-byte header of every NCA to see which ones need a
//! title key. The facts are what an offline installer must accept or refuse; keys stay in memory.
use super::nand::{Keys, nca_header_info, read_cnmt};
use super::ncmdb::{Cnmt, parse_cnmt};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_ENTRIES: u32 = 200_000;
const MAX_STRING_TABLE: u32 = 16 * 1024 * 1024;
const MAX_TICKET_READ: u64 = 0x400;
const TICKET_BODY: usize = 0x180;

/// What kind of package file this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    Nsp,
    Xci,
}

/// One file inside a package; `offset` is absolute in the package file.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}

/// A byte range of a file that reads and seeks like a file of its own.
pub struct Window<'a, R: Read + Seek> {
    inner: &'a mut R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<'a, R: Read + Seek> Window<'a, R> {
    pub fn new(inner: &'a mut R, start: u64, len: u64) -> Self {
        Self {
            inner,
            start,
            len,
            pos: 0,
        }
    }
}

impl<R: Read + Seek> Read for Window<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let want = buf.len().min((self.len - self.pos) as usize);
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let got = self.inner.read(&mut buf[..want])?;
        self.pos += got as u64;
        Ok(got)
    }
}

impl<R: Read + Seek> Seek for Window<'_, R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let next = match from {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::Current(n) => i128::from(self.pos) + i128::from(n),
            SeekFrom::End(n) => i128::from(self.len) + i128::from(n),
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the window",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

fn le32(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap_or_default())
}

fn le64(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().unwrap_or_default())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A listing of one PFS0/HFS0 header plus anything wrong with it.
#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub problems: Vec<String>,
}

/// Reads a PFS0 (`entry_size` 0x18) or HFS0 (0x40) header at `at` and lists its files with absolute
/// offsets. Only the header and string table are read.
pub fn read_partition_fs<R: Read + Seek>(
    source: &mut R,
    at: u64,
    magic: &[u8; 4],
    file_len: u64,
) -> Result<Listing> {
    let entry_size: usize = if magic == b"HFS0" { 0x40 } else { 0x18 };
    source.seek(SeekFrom::Start(at))?;
    let mut head = [0u8; 0x10];
    source
        .read_exact(&mut head)
        .context("Unable to read the file system header")?;
    if &head[..4] != magic {
        bail!(
            "Expected {} at offset {at:#x}, found {:02x?}",
            String::from_utf8_lossy(magic),
            &head[..4]
        );
    }
    let count = le32(&head, 4);
    let strings = le32(&head, 8);
    if count > MAX_ENTRIES || strings > MAX_STRING_TABLE {
        bail!("Implausible header: {count} entries, {strings} bytes of names");
    }
    let table_len = count as usize * entry_size + strings as usize;
    let mut table = vec![0u8; table_len];
    source
        .read_exact(&mut table)
        .context("The file ends inside the entry table")?;
    let data_start = at + 0x10 + table_len as u64;
    let names = &table[count as usize * entry_size..];
    let mut listing = Listing::default();
    for index in 0..count as usize {
        let entry = &table[index * entry_size..(index + 1) * entry_size];
        let offset = le64(entry, 0);
        let size = le64(entry, 8);
        let name_at = le32(entry, 16) as usize;
        let name = names
            .get(name_at..)
            .map(|rest| {
                let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
                String::from_utf8_lossy(&rest[..end]).into_owned()
            })
            .unwrap_or_default();
        let absolute = data_start.saturating_add(offset);
        if absolute.saturating_add(size) > file_len {
            listing.problems.push(format!(
                "entry {name} extends beyond the end of the file (truncated or damaged)"
            ));
        }
        listing.entries.push(Entry {
            name,
            offset: absolute,
            size,
        });
    }
    Ok(listing)
}

/// Detects the container type and lists every file. For an XCI the names are prefixed with their
/// partition (`secure/...`).
pub fn list_package<R: Read + Seek>(
    source: &mut R,
    file_len: u64,
) -> Result<(Container, Listing, Vec<String>)> {
    let mut magic = [0u8; 4];
    source.seek(SeekFrom::Start(0))?;
    let _ = source.read(&mut magic)?;
    if &magic == b"PFS0" {
        let listing = read_partition_fs(source, 0, b"PFS0", file_len)?;
        return Ok((Container::Nsp, listing, Vec::new()));
    }
    let mut head = [0u8; 0x200];
    source.seek(SeekFrom::Start(0))?;
    let read = source.read(&mut head)?;
    if read >= 0x148 && &head[0x100..0x104] == b"HEAD" {
        let root_at = le64(&head, 0x130);
        let root = read_partition_fs(source, root_at, b"HFS0", file_len)
            .context("XCI root partition table")?;
        let mut listing = Listing {
            problems: root.problems,
            ..Default::default()
        };
        let mut partitions = Vec::new();
        for partition in &root.entries {
            partitions.push(partition.name.clone());
            match read_partition_fs(source, partition.offset, b"HFS0", file_len) {
                Ok(inner) => {
                    listing.problems.extend(inner.problems);
                    for entry in inner.entries {
                        listing.entries.push(Entry {
                            name: format!("{}/{}", partition.name, entry.name),
                            ..entry
                        });
                    }
                }
                Err(error) => listing
                    .problems
                    .push(format!("partition {}: {error}", partition.name)),
            }
        }
        return Ok((Container::Xci, listing, partitions));
    }
    bail!(
        "Not a PFS0 (NSP) or XCI file (first bytes {:02x?})",
        &magic[..read.min(4)]
    )
}

/// How a package file is named, for the installer's decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Nca,
    MetaNca,
    CompressedNca,
    Ticket,
    Certificate,
    MetaXml,
    Other,
}

/// Classifies one file name (the part after any `partition/` prefix).
pub fn classify(name: &str) -> EntryKind {
    let file = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    if file.ends_with(".cnmt.nca") {
        EntryKind::MetaNca
    } else if file.ends_with(".nca") {
        EntryKind::Nca
    } else if file.ends_with(".ncz") {
        EntryKind::CompressedNca
    } else if file.ends_with(".tik") {
        EntryKind::Ticket
    } else if file.ends_with(".cert") {
        EntryKind::Certificate
    } else if file.ends_with(".xml") {
        EntryKind::MetaXml
    } else {
        EntryKind::Other
    }
}

/// True when `name` is `<32 hex digits>` plus a known extension (the layout every real package has).
fn has_content_id_stem(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name);
    let stem = file.split('.').next().unwrap_or("");
    stem.len() == 32 && stem.chars().all(|c| c.is_ascii_hexdigit())
}

/// Parsed `.tik` ticket.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TicketInfo {
    pub name: String,
    pub size_bytes: u64,
    pub signature_type: String,
    pub signature_type_raw: u32,
    pub issuer: String,
    /// "common", "personalized" or "unknown(n)".
    pub key_type: String,
    pub format_version: u8,
    pub license_type: u8,
    pub master_key_revision: u8,
    /// Last byte of the rights id: the master key generation the title key is wrapped for.
    pub rights_id_generation: u8,
    pub properties: u16,
    pub ticket_id: String,
    pub device_id: String,
    pub rights_id: String,
    pub account_id: u32,
}

/// Signature name and the number of bytes the signature block (including padding) occupies.
fn signature_layout(kind: u32) -> Option<(&'static str, usize)> {
    Some(match kind {
        0x0001_0000 => ("rsa4096_sha1", 0x4 + 0x200 + 0x3C),
        0x0001_0001 => ("rsa2048_sha1", 0x4 + 0x100 + 0x3C),
        0x0001_0002 => ("ecdsa_sha1", 0x4 + 0x3C + 0x40),
        0x0001_0003 => ("rsa4096_sha256", 0x4 + 0x200 + 0x3C),
        0x0001_0004 => ("rsa2048_sha256", 0x4 + 0x100 + 0x3C),
        0x0001_0005 => ("ecdsa_sha256", 0x4 + 0x3C + 0x40),
        _ => return None,
    })
}

/// Parses a ticket from its bytes (the title key block itself is never decoded or shown).
pub fn parse_ticket(name: &str, data: &[u8], full_size: u64) -> Result<TicketInfo> {
    if data.len() < 4 {
        bail!("Ticket is too short");
    }
    let raw = le32(data, 0);
    let (signature_type, skip) =
        signature_layout(raw).ok_or_else(|| anyhow!("Unknown ticket signature type {raw:#x}"))?;
    let body = data
        .get(skip..skip + TICKET_BODY)
        .ok_or_else(|| anyhow!("Ticket ends before its body"))?;
    let issuer_end = body[..0x40].iter().position(|b| *b == 0).unwrap_or(0x40);
    let key_type = match body[0x141] {
        0 => "common".to_string(),
        1 => "personalized".to_string(),
        other => format!("unknown({other})"),
    };
    Ok(TicketInfo {
        name: name.to_string(),
        size_bytes: full_size,
        signature_type: signature_type.to_string(),
        signature_type_raw: raw,
        issuer: String::from_utf8_lossy(&body[..issuer_end]).into_owned(),
        key_type,
        format_version: body[0x140],
        license_type: body[0x144],
        master_key_revision: body[0x145],
        rights_id_generation: body[0x16F],
        properties: u16::from_le_bytes([body[0x146], body[0x147]]),
        ticket_id: format!("{:016x}", le64(body, 0x150)),
        device_id: format!("{:016x}", le64(body, 0x158)),
        rights_id: hex(&body[0x160..0x170]),
        account_id: le32(body, 0x170),
    })
}

/// Content meta type names (Horizon `ContentMetaType`).
pub fn meta_type_name(kind: u8) -> &'static str {
    match kind {
        0x01 => "SystemProgram",
        0x02 => "SystemData",
        0x03 => "SystemUpdate",
        0x04 => "BootImagePackage",
        0x05 => "BootImagePackageSafe",
        0x80 => "Application",
        0x81 => "Patch",
        0x82 => "AddOnContent",
        0x83 => "Delta",
        0x84 => "DataPatch",
        _ => "Unknown",
    }
}

fn content_type_name(kind: u8) -> &'static str {
    match kind {
        0 => "Meta",
        1 => "Program",
        2 => "Data",
        3 => "Control",
        4 => "HtmlDocument",
        5 => "LegalInformation",
        6 => "DeltaFragment",
        _ => "Unknown",
    }
}

/// One content (NCA) a title lists.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContentInfo {
    pub id: String,
    pub size: u64,
    pub content_type: &'static str,
    /// Whether a file for this content is in the package (as `.nca` or compressed `.ncz`).
    pub present: bool,
}

/// What a meta NCA says about one title.
#[derive(Debug, Clone, Serialize)]
pub struct MetaInfo {
    pub meta_nca: String,
    pub title_id: String,
    pub version: u32,
    pub meta_type: u8,
    pub meta_type_name: &'static str,
    pub attributes: u8,
    /// The base game for patches, add-on content and deltas; the patch id for an application.
    pub related_id: Option<String>,
    pub required_system_version: Option<u32>,
    pub required_application_version: Option<u32>,
    pub extended_header_len: usize,
    pub extended_data_size: Option<u32>,
    /// Delta fragments the meta lists that the package does not carry (normal for patches).
    pub delta_fragments_absent: usize,
    pub contents: Vec<ContentInfo>,
}

/// Decodes the extended header fields an installer needs, by meta type.
fn describe_meta(meta_nca: &str, cnmt: &Cnmt, names: &[String]) -> MetaInfo {
    let ext = &cnmt.extended_header;
    let id = |at: usize| (ext.len() >= at + 8).then(|| format!("{:016x}", le64(ext, at)));
    let word = |at: usize| (ext.len() >= at + 4).then(|| le32(ext, at));
    let (related_id, system, application, data_size) = match cnmt.meta_type {
        0x80 => (id(0), word(8), word(12), None),
        0x81 => (id(0), word(8), None, word(12)),
        0x82 => (id(0), None, word(8), None),
        0x83 => (id(0), None, None, word(8)),
        _ => (None, None, None, None),
    };
    let present = |content_id: &str| {
        names.iter().any(|name| {
            let file = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
            file == format!("{content_id}.nca") || file == format!("{content_id}.ncz")
        })
    };
    MetaInfo {
        meta_nca: meta_nca.to_string(),
        title_id: format!("{:016x}", cnmt.title_id),
        version: cnmt.version,
        meta_type: cnmt.meta_type,
        meta_type_name: meta_type_name(cnmt.meta_type),
        attributes: cnmt.attributes,
        related_id,
        required_system_version: system,
        required_application_version: application,
        extended_header_len: ext.len(),
        extended_data_size: data_size,
        delta_fragments_absent: cnmt
            .contents
            .iter()
            .filter(|c| c.content_type == 6 && !present(&hex(&c.id)))
            .count(),
        contents: cnmt
            .contents
            .iter()
            .map(|c| {
                let id_hex = hex(&c.id);
                ContentInfo {
                    present: present(&id_hex),
                    id: id_hex,
                    size: c.size,
                    content_type: content_type_name(c.content_type),
                }
            })
            .collect(),
    }
}

/// Everything learned about one package file.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PackageReport {
    pub path: String,
    pub extension: String,
    pub container: Option<Container>,
    pub size_bytes: u64,
    pub entries: usize,
    pub nca_files: usize,
    pub meta_ncas: usize,
    pub compressed_files: usize,
    pub ticket_files: usize,
    pub certificate_files: usize,
    /// File name suffixes of everything that is not an NCA, ticket or certificate.
    pub other_suffixes: BTreeMap<String, usize>,
    /// Names that do not follow the `<32 hex>.<ext>` layout.
    pub odd_entries: Vec<String>,
    pub partitions: Vec<String>,
    pub tickets: Vec<TicketInfo>,
    pub metas: Vec<MetaInfo>,
    /// With `deep`: NCAs (other than meta NCAs) whose header says they need a title key.
    pub title_key_ncas: Option<usize>,
    /// With `deep`: NCA header read failures (for example a missing master key).
    pub nca_header_failures: Option<usize>,
    pub compressed: bool,
    pub problems: Vec<String>,
    /// A short description of the package kind, for grouping many files.
    pub shape: String,
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Inspects one package file. Reads headers only; `keys` enables the meta NCA decode and `deep` the
/// per-NCA header reads.
pub fn inspect(path: &Path, keys: Option<&Keys>, deep: bool) -> Result<PackageReport> {
    let mut file =
        File::open(path).with_context(|| format!("Unable to open {}", path.display()))?;
    let file_len = file.metadata()?.len();
    inspect_source(
        &mut file,
        file_len,
        &path.display().to_string(),
        &extension_of(path),
        keys,
        deep,
    )
}

/// `inspect` over any seekable source (the tests use in-memory buffers).
pub fn inspect_source<R: Read + Seek>(
    source: &mut R,
    file_len: u64,
    path: &str,
    extension: &str,
    keys: Option<&Keys>,
    deep: bool,
) -> Result<PackageReport> {
    let (container, listing, partitions) = list_package(source, file_len)?;
    let mut report = PackageReport {
        path: path.to_string(),
        extension: extension.to_string(),
        container: Some(container),
        size_bytes: file_len,
        entries: listing.entries.len(),
        nca_files: 0,
        meta_ncas: 0,
        compressed_files: 0,
        ticket_files: 0,
        certificate_files: 0,
        other_suffixes: BTreeMap::new(),
        odd_entries: Vec::new(),
        partitions,
        tickets: Vec::new(),
        metas: Vec::new(),
        title_key_ncas: None,
        nca_header_failures: None,
        compressed: matches!(extension, "nsz" | "xcz"),
        problems: listing.problems,
        shape: String::new(),
    };
    // An XCZ keeps the ORIGINAL partition sizes in its root table although its compressed files are
    // smaller, so the root entries (`secure`, `update`...) can extend past the end of the file; the
    // files inside are located by their own tables and are checked content by content.
    if extension.eq_ignore_ascii_case("xcz") {
        let partition_names = report.partitions.clone();
        report.problems.retain(|problem| {
            !partition_names.iter().any(|name| {
                *problem
                    == format!(
                        "entry {name} extends beyond the end of the file (truncated or damaged)"
                    )
            })
        });
    }
    // The XCI "update" partition is firmware for the console, not part of the game.
    let in_update = |name: &str| name.starts_with("update/");
    let names: Vec<String> = listing.entries.iter().map(|e| e.name.clone()).collect();
    for entry in &listing.entries {
        match classify(&entry.name) {
            EntryKind::Nca => report.nca_files += 1,
            EntryKind::MetaNca => report.meta_ncas += 1,
            EntryKind::CompressedNca => {
                report.compressed_files += 1;
                report.compressed = true;
            }
            EntryKind::Ticket => report.ticket_files += 1,
            EntryKind::Certificate => report.certificate_files += 1,
            EntryKind::MetaXml | EntryKind::Other => {
                let file = entry.name.rsplit('/').next().unwrap_or(&entry.name);
                let suffix = file
                    .split_once('.')
                    .map_or("", |(_, s)| s)
                    .to_ascii_lowercase();
                *report.other_suffixes.entry(suffix).or_default() += 1;
            }
        }
        if !has_content_id_stem(&entry.name) && !in_update(&entry.name) {
            report.odd_entries.push(entry.name.clone());
        }
    }
    for entry in listing
        .entries
        .iter()
        .filter(|e| classify(&e.name) == EntryKind::Ticket)
    {
        let take = entry.size.min(MAX_TICKET_READ) as usize;
        let mut data = vec![0u8; take];
        let read = source
            .seek(SeekFrom::Start(entry.offset))
            .and_then(|_| source.read_exact(&mut data));
        match read {
            Ok(()) => match parse_ticket(&entry.name, &data, entry.size) {
                Ok(ticket) => report.tickets.push(ticket),
                Err(error) => report
                    .problems
                    .push(format!("ticket {}: {error}", entry.name)),
            },
            Err(error) => report
                .problems
                .push(format!("ticket {}: unreadable ({error})", entry.name)),
        }
    }
    if let Some(keys) = keys {
        for entry in listing
            .entries
            .iter()
            .filter(|e| classify(&e.name) == EntryKind::MetaNca && !in_update(&e.name))
        {
            let mut window = Window::new(source, entry.offset, entry.size);
            let result = read_cnmt(&mut window, keys)
                .and_then(|bytes| bytes.ok_or_else(|| anyhow!("not a meta NCA")))
                .and_then(|bytes| parse_cnmt(&bytes));
            match result {
                Ok(cnmt) => report.metas.push(describe_meta(&entry.name, &cnmt, &names)),
                Err(error) => report
                    .problems
                    .push(format!("meta {}: {error}", entry.name)),
            }
        }
        if deep {
            let (mut title_key, mut failures) = (0usize, 0usize);
            for entry in listing
                .entries
                .iter()
                .filter(|e| classify(&e.name) == EntryKind::Nca && !in_update(&e.name))
            {
                let mut window = Window::new(source, entry.offset, entry.size);
                match nca_header_info(&mut window, keys) {
                    Ok(info) if info.uses_title_key => title_key += 1,
                    Ok(_) => {}
                    Err(_) => failures += 1,
                }
            }
            report.title_key_ncas = Some(title_key);
            report.nca_header_failures = Some(failures);
        }
    } else {
        report
            .problems
            .push("no keys given: meta NCAs were not decoded".to_string());
    }
    for meta in &report.metas {
        // Delta fragments are listed by a patch's meta but are never shipped in the package.
        for content in meta
            .contents
            .iter()
            .filter(|c| !c.present && c.content_type != "DeltaFragment")
        {
            report.problems.push(format!(
                "title {} lists content {} that is not in the package",
                meta.title_id, content.id
            ));
        }
    }
    report.shape = shape_of(&report);
    Ok(report)
}

/// A compact label such as `nsp/Application+Patch/tik:common/plain`.
fn shape_of(report: &PackageReport) -> String {
    let mut types: Vec<&str> = report.metas.iter().map(|m| m.meta_type_name).collect();
    types.sort_unstable();
    types.dedup();
    let types = if types.is_empty() {
        "no-meta".to_string()
    } else {
        types.join("+")
    };
    let mut keys: Vec<&str> = report.tickets.iter().map(|t| t.key_type.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    let tickets = if keys.is_empty() {
        "no-ticket".to_string()
    } else {
        format!("tik:{}", keys.join("+"))
    };
    format!(
        "{}/{types}/{tickets}/{}",
        report.container.map_or("?", |c| match c {
            Container::Nsp => "nsp",
            Container::Xci => "xci",
        }),
        if report.compressed {
            "compressed"
        } else {
            "plain"
        }
    )
}

/// Counts of every facet found across many packages.
#[derive(Debug, Default, Serialize)]
pub struct Survey {
    pub packages: usize,
    pub failures: usize,
    pub by_extension: BTreeMap<String, usize>,
    pub by_container: BTreeMap<String, usize>,
    pub by_shape: BTreeMap<String, usize>,
    pub by_meta_type: BTreeMap<String, usize>,
    pub by_ticket_key_type: BTreeMap<String, usize>,
    pub by_signature_type: BTreeMap<String, usize>,
    pub by_master_key_revision: BTreeMap<String, usize>,
    pub by_rights_id_generation: BTreeMap<String, usize>,
    pub by_ticket_presence: BTreeMap<String, usize>,
    pub by_compression: BTreeMap<String, usize>,
    pub by_nca_count: BTreeMap<String, usize>,
    pub by_meta_count: BTreeMap<String, usize>,
    pub by_other_suffix: BTreeMap<String, usize>,
    pub by_required_system_version: BTreeMap<String, usize>,
    pub by_problem: BTreeMap<String, usize>,
    pub by_failure: BTreeMap<String, usize>,
    pub packages_with_odd_entries: usize,
    pub packages_with_title_key_ncas: usize,
    pub title_key_ncas_without_ticket: usize,
}

fn bump(map: &mut BTreeMap<String, usize>, key: impl Into<String>) {
    *map.entry(key.into()).or_default() += 1;
}

fn bucket(count: usize) -> &'static str {
    match count {
        0 => "0",
        1..=5 => "1-5",
        6..=20 => "6-20",
        21..=100 => "21-100",
        _ => "101+",
    }
}

/// Firmware version number as `major.minor.micro` (the `u32` packs 6/6/4 bits plus a build).
pub fn system_version_text(version: u32) -> String {
    format!(
        "{}.{}.{}",
        (version >> 26) & 0x3F,
        (version >> 20) & 0x3F,
        (version >> 16) & 0xF
    )
}

/// Groups a failure message so equal causes count together: byte dumps are cut off and runs of
/// eight or more hex digits (ids, hashes) or of three or more digits (offsets, sizes) become `#`.
fn reason_group(message: &str) -> String {
    let message: String = message
        .split(" (first bytes")
        .next()
        .unwrap_or(message)
        .chars()
        .take(110)
        .collect();
    let mut out = String::new();
    let mut run = String::new();
    for c in message.chars().chain(std::iter::once('\n')) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        let all_digits = run.chars().all(|d| d.is_ascii_digit());
        if run.len() >= 8 || (run.len() >= 3 && all_digits) {
            out.push('#');
        } else {
            out.push_str(&run);
        }
        run.clear();
        if c != '\n' {
            out.push(c);
        }
    }
    out
}

impl Survey {
    pub fn add_report(&mut self, report: &PackageReport) {
        self.packages += 1;
        bump(&mut self.by_extension, report.extension.clone());
        bump(
            &mut self.by_container,
            report.container.map_or("?", |c| match c {
                Container::Nsp => "nsp",
                Container::Xci => "xci",
            }),
        );
        bump(&mut self.by_shape, report.shape.clone());
        bump(
            &mut self.by_ticket_presence,
            if report.tickets.is_empty() {
                "no ticket"
            } else {
                "ticket"
            },
        );
        bump(
            &mut self.by_compression,
            if report.compressed {
                "compressed"
            } else {
                "plain"
            },
        );
        bump(
            &mut self.by_nca_count,
            bucket(report.nca_files + report.compressed_files),
        );
        bump(
            &mut self.by_meta_count,
            format!("{} meta", report.metas.len()),
        );
        for (suffix, count) in &report.other_suffixes {
            *self.by_other_suffix.entry(suffix.clone()).or_default() += count;
        }
        for meta in &report.metas {
            bump(&mut self.by_meta_type, meta.meta_type_name);
            if let Some(version) = meta.required_system_version {
                bump(
                    &mut self.by_required_system_version,
                    system_version_text(version),
                );
            }
        }
        for ticket in &report.tickets {
            bump(&mut self.by_ticket_key_type, ticket.key_type.clone());
            bump(&mut self.by_signature_type, ticket.signature_type.clone());
            bump(
                &mut self.by_master_key_revision,
                format!("{:02x}", ticket.master_key_revision),
            );
            bump(
                &mut self.by_rights_id_generation,
                format!("{:02x}", ticket.rights_id_generation),
            );
        }
        for problem in &report.problems {
            bump(&mut self.by_problem, reason_group(problem));
        }
        if !report.odd_entries.is_empty() {
            self.packages_with_odd_entries += 1;
        }
        if let Some(count) = report.title_key_ncas.filter(|c| *c > 0) {
            self.packages_with_title_key_ncas += 1;
            if report.tickets.is_empty() {
                self.title_key_ncas_without_ticket += count;
            }
        }
    }

    pub fn add_failure(&mut self, message: &str) {
        self.packages += 1;
        self.failures += 1;
        bump(&mut self.by_failure, reason_group(message));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use xts_mode::Xts128;

    const HEADER_KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const AREA_KEY: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";

    fn test_keys() -> Keys {
        Keys::parse(&format!(
            "header_key = {HEADER_KEY}\nkey_area_key_application_00 = {AREA_KEY}\n"
        ))
    }

    /// A PFS0 holding `files` (name, bytes).
    fn pfs0(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut names = Vec::new();
        let mut name_offsets = Vec::new();
        for (name, _) in files {
            name_offsets.push(names.len() as u32);
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"PFS0");
        out.extend_from_slice(&(files.len() as u32).to_le_bytes());
        out.extend_from_slice(&(names.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut offset = 0u64;
        for (index, (_, data)) in files.iter().enumerate() {
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(&name_offsets[index].to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            offset += data.len() as u64;
        }
        out.extend_from_slice(&names);
        for (_, data) in files {
            out.extend_from_slice(data);
        }
        out
    }

    /// An HFS0 holding `files`.
    fn hfs0(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut names = Vec::new();
        let mut name_offsets = Vec::new();
        for (name, _) in files {
            name_offsets.push(names.len() as u32);
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"HFS0");
        out.extend_from_slice(&(files.len() as u32).to_le_bytes());
        out.extend_from_slice(&(names.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut offset = 0u64;
        for (index, (_, data)) in files.iter().enumerate() {
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(&name_offsets[index].to_le_bytes());
            out.extend_from_slice(&0x200u32.to_le_bytes());
            out.extend_from_slice(&[0u8; 8]);
            out.extend_from_slice(&[0u8; 0x20]);
            offset += data.len() as u64;
        }
        out.extend_from_slice(&names);
        for (_, data) in files {
            out.extend_from_slice(data);
        }
        out
    }

    fn ticket(sig_kind: u32, key_type: u8, revision: u8) -> Vec<u8> {
        let (_, skip) = signature_layout(sig_kind).unwrap();
        let mut data = vec![0u8; skip + TICKET_BODY];
        data[..4].copy_from_slice(&sig_kind.to_le_bytes());
        let body = &mut data[skip..];
        body[..15].copy_from_slice(b"Root-CA00000003");
        body[0x140] = 2;
        body[0x141] = key_type;
        body[0x145] = revision;
        body[0x150..0x158].copy_from_slice(&0x0123_4567_89ab_cdefu64.to_le_bytes());
        body[0x160..0x170].copy_from_slice(&[0x11; 16]);
        data
    }

    /// A 16-byte-hash-free CNMT for an application with one program content.
    fn cnmt(meta_type: u8, content_id: [u8; 16]) -> Vec<u8> {
        let ext_len: usize = if meta_type == 0x81 { 0x18 } else { 0x10 };
        let mut data = vec![0u8; 0x20 + ext_len + 0x38];
        data[0..8].copy_from_slice(&0x0100_5d10_0807_a000u64.to_le_bytes());
        data[8..12].copy_from_slice(&65536u32.to_le_bytes());
        data[12] = meta_type;
        data[14..16].copy_from_slice(&(ext_len as u16).to_le_bytes());
        data[16..18].copy_from_slice(&1u16.to_le_bytes());
        // Extended header: related id, required system version.
        data[0x20..0x28].copy_from_slice(&0x0100_5d10_0807_8000u64.to_le_bytes());
        data[0x28..0x2C].copy_from_slice(&(15u32 << 26).to_le_bytes());
        let record = 0x20 + ext_len;
        data[record + 0x20..record + 0x30].copy_from_slice(&content_id);
        data[record + 0x30..record + 0x36].copy_from_slice(&[0x40, 0, 0, 0, 0, 0]);
        data[record + 0x36] = 1; // Program
        data
    }

    /// A meta NCA (header encrypted with the test header key) holding `cnmt_bytes` in a PFS0 section
    /// stored without section encryption.
    fn meta_nca(cnmt_bytes: Vec<u8>) -> Vec<u8> {
        let inner = pfs0(&[("meta.cnmt", cnmt_bytes)]);
        let mut section = inner.clone();
        section.resize(inner.len().div_ceil(0x200) * 0x200, 0);
        let mut header = vec![0u8; 0xC00];
        header[0x200..0x204].copy_from_slice(b"NCA3");
        header[0x205] = 1; // Meta
        header[0x206] = 1; // key generation
        header[0x207] = 0; // application key area
        let start = 0xC00u32 / 0x200;
        let end = start + (section.len() / 0x200) as u32;
        header[0x240..0x244].copy_from_slice(&start.to_le_bytes());
        header[0x244..0x248].copy_from_slice(&end.to_le_bytes());
        let fs = 0x400;
        header[fs + 2] = 1; // PartitionFs
        header[fs + 3] = 2; // HierarchicalSha256
        header[fs + 4] = 1; // no encryption
        header[fs + 0x30 + 0x10..fs + 0x30 + 0x18].copy_from_slice(&0u64.to_le_bytes());
        header[fs + 0x30 + 0x18..fs + 0x30 + 0x20]
            .copy_from_slice(&(inner.len() as u64).to_le_bytes());
        let keys: Vec<u8> = (0..32).map(|i| i as u8).collect();
        let xts = Xts128::new(
            crate::core::utils::aes128(&keys[..16]),
            crate::core::utils::aes128(&keys[16..]),
        );
        xts.encrypt_area(&mut header, 0x200, 0, crate::core::utils::be_tweak);
        let mut nca = header;
        nca.extend_from_slice(&section);
        nca
    }

    const CONTENT_ID: [u8; 16] = [0xab; 16];

    fn sample_nsp(meta_type: u8) -> Vec<u8> {
        let content_name = format!("{}.nca", hex(&CONTENT_ID));
        pfs0(&[
            (
                "0123456789abcdef0123456789abcdef.cnmt.nca",
                meta_nca(cnmt(meta_type, CONTENT_ID)),
            ),
            (content_name.as_str(), vec![0u8; 64]),
            (
                "0123456789abcdef0123456789abcdef.tik",
                ticket(0x0001_0004, 0, 15),
            ),
            ("0123456789abcdef0123456789abcdef.cert", vec![0u8; 0x700]),
            (
                "0123456789abcdef0123456789abcdef.cnmt.xml",
                b"<x/>".to_vec(),
            ),
        ])
    }

    #[test]
    fn classify_names() {
        assert_eq!(classify("a.cnmt.nca"), EntryKind::MetaNca);
        assert_eq!(classify("A.NCA"), EntryKind::Nca);
        assert_eq!(classify("secure/a.ncz"), EntryKind::CompressedNca);
        assert_eq!(classify("a.tik"), EntryKind::Ticket);
        assert_eq!(classify("a.cert"), EntryKind::Certificate);
        assert_eq!(classify("a.cnmt.xml"), EntryKind::MetaXml);
        assert_eq!(classify("a.jpg"), EntryKind::Other);
    }

    #[test]
    fn a_pfs0_listing_has_absolute_offsets_and_flags_truncation() {
        let bytes = pfs0(&[("a.nca", vec![1, 2, 3]), ("b.tik", vec![4, 5])]);
        let len = bytes.len() as u64;
        let listing = read_partition_fs(&mut Cursor::new(&bytes), 0, b"PFS0", len).unwrap();
        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.entries[0].name, "a.nca");
        let first = listing.entries[0].offset as usize;
        assert_eq!(&bytes[first..first + 3], &[1, 2, 3]);
        assert!(listing.problems.is_empty());
        let short = &bytes[..bytes.len() - 1];
        let cut =
            read_partition_fs(&mut Cursor::new(short), 0, b"PFS0", short.len() as u64).unwrap();
        assert!(cut.problems[0].contains("extends beyond"));
        assert!(read_partition_fs(&mut Cursor::new(&bytes), 0, b"HFS0", len).is_err());
    }

    #[test]
    fn an_xci_is_read_through_its_root_partition_table() {
        let secure = hfs0(&[("a.nca", vec![9; 10]), ("a.cnmt.nca", vec![8; 10])]);
        let update = hfs0(&[("u.nca", vec![7; 4])]);
        let root = hfs0(&[("update", update), ("secure", secure)]);
        let root_at = 0x400u64;
        let mut file = vec![0u8; root_at as usize];
        file[0x100..0x104].copy_from_slice(b"HEAD");
        file[0x130..0x138].copy_from_slice(&root_at.to_le_bytes());
        file.extend_from_slice(&root);
        let len = file.len() as u64;
        let (container, listing, partitions) = list_package(&mut Cursor::new(&file), len).unwrap();
        assert_eq!(container, Container::Xci);
        assert_eq!(partitions, vec!["update", "secure"]);
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["update/u.nca", "secure/a.nca", "secure/a.cnmt.nca"]
        );
        let nca = &listing.entries[1];
        assert_eq!(
            &file[nca.offset as usize..(nca.offset + nca.size) as usize],
            &[9u8; 10]
        );
        assert!(listing.problems.is_empty());
    }

    #[test]
    fn something_that_is_not_a_package_is_refused() {
        let bytes = vec![0x7fu8; 0x400];
        assert!(list_package(&mut Cursor::new(&bytes), 0x400).is_err());
    }

    #[test]
    fn tickets_report_signature_key_type_and_revision_without_the_key_block() {
        let data = ticket(0x0001_0004, 1, 17);
        let info = parse_ticket("x.tik", &data, data.len() as u64).unwrap();
        assert_eq!(info.signature_type, "rsa2048_sha256");
        assert_eq!(info.key_type, "personalized");
        assert_eq!(info.master_key_revision, 17);
        assert_eq!(info.issuer, "Root-CA00000003");
        assert_eq!(info.ticket_id, "0123456789abcdef");
        assert_eq!(info.rights_id, "11".repeat(16));
        for kind in [
            0x0001_0000,
            0x0001_0001,
            0x0001_0002,
            0x0001_0003,
            0x0001_0005,
        ] {
            let t = ticket(kind, 0, 1);
            assert_eq!(parse_ticket("t", &t, 0).unwrap().key_type, "common");
        }
        assert!(parse_ticket("x", &[1, 2, 3, 4], 4).is_err());
        assert!(parse_ticket("x", &data[..0x120], 0x120).is_err());
    }

    #[test]
    fn a_whole_package_is_inspected_with_its_meta_and_ticket() {
        let bytes = sample_nsp(0x81);
        let len = bytes.len() as u64;
        let report = inspect_source(
            &mut Cursor::new(&bytes),
            len,
            "x.nsp",
            "nsp",
            Some(&test_keys()),
            true,
        )
        .unwrap();
        assert_eq!(report.container, Some(Container::Nsp));
        assert_eq!(
            (report.nca_files, report.meta_ncas, report.ticket_files),
            (1, 1, 1)
        );
        assert_eq!(report.metas.len(), 1);
        let meta = &report.metas[0];
        assert_eq!(meta.meta_type_name, "Patch");
        assert_eq!(meta.title_id, "01005d100807a000");
        assert_eq!(meta.version, 65536);
        assert_eq!(meta.related_id.as_deref(), Some("01005d1008078000"));
        assert_eq!(meta.required_system_version, Some(15 << 26));
        assert_eq!(system_version_text(15 << 26), "15.0.0");
        assert!(meta.contents[0].present);
        assert_eq!(report.tickets.len(), 1);
        assert_eq!(report.other_suffixes.get("cnmt.xml"), Some(&1));
        assert_eq!(report.shape, "nsp/Patch/tik:common/plain");
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(report.title_key_ncas, Some(0));
        // The one plain NCA is not a real NCA, so its header read counts as a failure.
        assert_eq!(report.nca_header_failures, Some(1));
    }

    #[test]
    fn missing_content_wrong_keys_and_missing_keys_are_reported_not_fatal() {
        let content_name = format!("{}.nca", hex(&CONTENT_ID));
        let without_content = pfs0(&[
            (
                "0123456789abcdef0123456789abcdef.cnmt.nca",
                meta_nca(cnmt(0x80, CONTENT_ID)),
            ),
            ("not a content name.bin", vec![1]),
        ]);
        let len = without_content.len() as u64;
        let report = inspect_source(
            &mut Cursor::new(&without_content),
            len,
            "x.nsz",
            "nsz",
            Some(&test_keys()),
            false,
        )
        .unwrap();
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("not in the package"))
        );
        assert_eq!(report.odd_entries, vec!["not a content name.bin"]);
        assert!(report.compressed);
        assert_eq!(report.shape, "nsp/Application/no-ticket/compressed");
        // A compressed body (.ncz) satisfies the content check.
        let compressed = pfs0(&[
            (
                "0123456789abcdef0123456789abcdef.cnmt.nca",
                meta_nca(cnmt(0x80, CONTENT_ID)),
            ),
            (&content_name.replace(".nca", ".ncz"), vec![0u8; 8]),
        ]);
        let len = compressed.len() as u64;
        let report = inspect_source(
            &mut Cursor::new(&compressed),
            len,
            "x.nsz",
            "nsz",
            Some(&test_keys()),
            false,
        )
        .unwrap();
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(report.compressed_files, 1);
        // Without keys the meta NCA is skipped with a note; with the wrong key it is a problem.
        let report =
            inspect_source(&mut Cursor::new(&compressed), len, "x", "nsp", None, false).unwrap();
        assert!(report.metas.is_empty());
        assert!(report.problems.iter().any(|p| p.contains("no keys")));
        let wrong = Keys::parse(&format!(
            "header_key = {}\nkey_area_key_application_00 = {AREA_KEY}\n",
            "ff".repeat(32)
        ));
        let report = inspect_source(
            &mut Cursor::new(&compressed),
            len,
            "x",
            "nsp",
            Some(&wrong),
            false,
        )
        .unwrap();
        assert!(report.problems.iter().any(|p| p.starts_with("meta ")));
    }

    #[test]
    fn the_survey_counts_every_facet() {
        let bytes = sample_nsp(0x81);
        let len = bytes.len() as u64;
        let report = inspect_source(
            &mut Cursor::new(&bytes),
            len,
            "a.nsp",
            "nsp",
            Some(&test_keys()),
            false,
        )
        .unwrap();
        let mut survey = Survey::default();
        survey.add_report(&report);
        survey.add_report(&report);
        survey.add_failure("Not a PFS0 (NSP) or XCI file (first bytes [7f, 7f, 7f, 7f])");
        survey.add_failure("Not a PFS0 (NSP) or XCI file (first bytes [00, 00, 00, 00])");
        assert_eq!(survey.packages, 4);
        assert_eq!(survey.failures, 2);
        assert_eq!(survey.by_meta_type.get("Patch"), Some(&2));
        assert_eq!(survey.by_ticket_key_type.get("common"), Some(&2));
        assert_eq!(survey.by_signature_type.get("rsa2048_sha256"), Some(&2));
        assert_eq!(survey.by_master_key_revision.get("0f"), Some(&2));
        assert_eq!(survey.by_shape.get("nsp/Patch/tik:common/plain"), Some(&2));
        assert_eq!(survey.by_failure.len(), 1, "{:?}", survey.by_failure);
        assert_eq!(survey.by_required_system_version.get("15.0.0"), Some(&2));
    }

    #[test]
    fn absent_delta_fragments_are_counted_but_are_not_a_problem() {
        use crate::core::ncmdb::ContentRecord;
        let record = |id: u8, content_type: u8| ContentRecord {
            id: [id; 16],
            size: 1,
            content_type,
            id_offset: 0,
        };
        let cnmt = Cnmt {
            title_id: 1,
            version: 2,
            meta_type: 0x81,
            attributes: 0,
            extended_header: vec![0; 0x18],
            contents: vec![record(1, 1), record(2, 6), record(3, 6)],
            meta_infos: Vec::new(),
            extended_data: Vec::new(),
        };
        let names = vec![format!("{}.nca", hex(&[1u8; 16]))];
        let meta = describe_meta("m.cnmt.nca", &cnmt, &names);
        assert_eq!(meta.delta_fragments_absent, 2);
        assert!(meta.contents[0].present && !meta.contents[1].present);
    }
}
