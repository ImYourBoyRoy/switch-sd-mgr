// ./src-tauri/src/core/nspwrite.rs
//! Creates NSP packages from the titles installed in an emuMMC (read-only on the card).
//! Operational Notes: an installed title is spread over the USER partition (NCAs), the content
//! database (which NCAs a title owns), the ES save (ticket) and its certificate store; this module
//! gathers them into the NSP layout used by the library (`.cert`, `.tik`, `.nca`, `.cnmt.nca`),
//! streaming each NCA from the BIS-decrypted FAT without holding it in memory and checking that
//! its SHA-256 matches its content id on the way. Verified byte-for-byte against real NSPs
//! (docs/FORMATS.md). Titles stored on the SD card are exported too when the card's SD side is
//! given (`SdFiles`, `MixedFiles`): their NCAs are NAX0 files that are decrypted on the fly.
use super::nand::{Keys, PartitionFiles};
use super::titles::{self, Inventory, RawTitleData, Record};
use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// ncm content type of a meta NCA (its file name carries the `.cnmt.nca` suffix).
const CONTENT_TYPE_META: u8 = 0;
/// Size of a ticket body (everything after the signature and its padding).
const TICKET_BODY_SIZE: usize = 0x180;

/// Where an item's bytes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemData {
    Bytes(Vec<u8>),
    /// A file of the USER partition, to be streamed and hashed against its content id.
    Nca {
        path: String,
        content_id: [u8; 16],
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageItem {
    pub name: String,
    pub size: u64,
    pub data: ItemData,
}

/// One NSP to write.
#[derive(Debug, Clone)]
pub struct Package {
    pub file_name: String,
    pub items: Vec<PackageItem>,
}

/// Which of an application's records to export.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub base: bool,
    pub update: bool,
    pub all_dlc: bool,
    pub dlc: Vec<u64>,
}

impl Selection {
    pub fn everything() -> Self {
        Self {
            base: true,
            update: true,
            all_dlc: true,
            dlc: Vec::new(),
        }
    }

    /// Parses `base,update,dlc,dlc:<title id>,all`.
    pub fn parse(text: &str) -> Result<Self> {
        let mut selection = Self::default();
        for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part {
                "all" => selection = Self::everything(),
                "base" | "application" => selection.base = true,
                "update" | "patch" => selection.update = true,
                "dlc" | "add-on" => selection.all_dlc = true,
                other => {
                    let id = other
                        .strip_prefix("dlc:")
                        .ok_or_else(|| anyhow!("Unknown record selector \"{other}\""))?;
                    selection.dlc.push(
                        u64::from_str_radix(id.trim_start_matches("0x"), 16)
                            .with_context(|| format!("\"{id}\" is not a hex title id"))?,
                    );
                }
            }
        }
        if selection == Self::default() {
            bail!("The record selection is empty");
        }
        Ok(selection)
    }

    fn wants(&self, record: &Record) -> bool {
        match record.kind {
            "application" => self.base,
            "patch" => self.update,
            "add-on" => {
                self.all_dlc
                    || u64::from_str_radix(&record.title_id, 16)
                        .is_ok_and(|id| self.dlc.contains(&id))
            }
            _ => false,
        }
    }
}

/// The bytes of a PFS0 header for `entries` (name, size) laid out back to back: magic, counts,
/// entry table, then the string table padded so that the header ends on a 16-byte boundary (the
/// padding rule of the NSPs in the library).
pub fn pfs0_header(entries: &[(String, u64)]) -> Vec<u8> {
    let mut strings = Vec::new();
    let mut offsets = Vec::with_capacity(entries.len());
    for (name, _) in entries {
        offsets.push(strings.len() as u32);
        strings.extend_from_slice(name.as_bytes());
        strings.push(0);
    }
    let fixed = 16 + 24 * entries.len();
    while !(fixed + strings.len()).is_multiple_of(16) {
        strings.push(0);
    }
    let mut out = Vec::with_capacity(fixed + strings.len());
    out.extend_from_slice(b"PFS0");
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let mut at = 0u64;
    for ((_, size), offset) in entries.iter().zip(&offsets) {
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        at += size;
    }
    out.extend_from_slice(&strings);
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_content_id(text: &str) -> Result<[u8; 16]> {
    if text.len() != 32 {
        bail!("content id \"{text}\" is not 32 hex digits");
    }
    let mut id = [0u8; 16];
    for (i, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)
            .with_context(|| format!("content id \"{text}\" is not hex"))?;
    }
    Ok(id)
}

/// Path of an installed NCA in the USER partition: the folder is the first byte of the SHA-256 of
/// the 16-byte content id, written as `%08X`; the NCA is a directory holding the file `00`.
pub fn registered_path(content_id: &[u8; 16]) -> String {
    let digest = Sha256::digest(content_id);
    format!(
        "Contents/registered/{:08X}/{}.nca/00",
        digest[0],
        hex(content_id)
    )
}

/// Prefix of an item path that lives on the SD card instead of the USER partition.
pub const SD_PREFIX: &str = "sd:";

/// Streams the NAX0-wrapped content files of an SD card (decrypting on the fly, so a multi-gigabyte
/// NCA is never held in memory). Paths are `sd:Contents/registered/<hash>/<id>.nca/00`.
pub struct SdFiles {
    nintendo: std::path::PathBuf,
    sd: super::sdstorage::SdKeys,
}

impl SdFiles {
    pub fn new(nintendo: std::path::PathBuf, sd: super::sdstorage::SdKeys) -> Self {
        Self { nintendo, sd }
    }

    fn folder(&self, path: &str) -> Result<std::path::PathBuf> {
        let rest = path
            .strip_prefix(SD_PREFIX)
            .ok_or_else(|| anyhow!("{path} is not an SD path"))?;
        Ok(self.nintendo.join(rest.strip_suffix("/00").unwrap_or(rest)))
    }

    fn reader(
        &self,
        path: &str,
    ) -> Result<super::sdstorage::NaxReader<super::sdstorage::ChunkedFile>> {
        let folder = self.folder(path)?;
        let nax = super::sdstorage::nax_path(&self.nintendo, &folder)?;
        let chunks = super::sdstorage::ChunkedFile::open(&folder)
            .with_context(|| format!("{path} is not on the SD card"))?;
        super::sdstorage::NaxReader::open(chunks, &nax, &self.sd)
    }
}

impl PartitionFiles for SdFiles {
    fn file_len(&self, path: &str) -> Result<u64> {
        Ok(self.reader(path)?.len())
    }

    fn read_file(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64> {
        use std::io::Read;
        let mut reader = self.reader(path)?;
        let mut buffer = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            let n = reader.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            sink(&buffer[..n])?;
            total += n as u64;
        }
        Ok(total)
    }
}

/// Routes `sd:` paths to the SD card and every other path to the USER partition.
pub struct MixedFiles<'a> {
    pub nand: &'a dyn PartitionFiles,
    pub sd: Option<&'a SdFiles>,
}

impl PartitionFiles for MixedFiles<'_> {
    fn file_len(&self, path: &str) -> Result<u64> {
        if path.starts_with(SD_PREFIX) {
            self.sd
                .ok_or_else(|| anyhow!("{path} is on the SD card, which was not given (--sd)"))?
                .file_len(path)
        } else {
            self.nand.file_len(path)
        }
    }

    fn read_file(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64> {
        if path.starts_with(SD_PREFIX) {
            self.sd
                .ok_or_else(|| anyhow!("{path} is on the SD card, which was not given (--sd)"))?
                .read_file(path, sink)
        } else {
            self.nand.read_file(path, sink)
        }
    }
}

/// Total length of a ticket for its signature type, or None for an unknown type.
pub fn ticket_length(signature_type: u32) -> Option<usize> {
    titles::ticket_body_offset(signature_type).map(|offset| offset + TICKET_BODY_SIZE)
}

/// Certificate files that make up the chain of a ticket issuer such as
/// `Root-CA00000003-XS00000020`: the chain is the CA certificate followed by the XS certificate
/// (the order real NSPs use).
pub fn cert_chain_names(issuer: &str) -> Result<Vec<String>> {
    let parts: Vec<&str> = issuer.split('-').collect();
    if parts.len() < 3 || parts[0] != "Root" {
        bail!("Unrecognised ticket issuer \"{issuer}\"");
    }
    Ok(parts[1..].iter().map(|p| p.to_string()).collect())
}

/// Builds the NSPs for the selected records of one application.
pub fn plan(
    raw: &RawTitleData,
    inventory: &Inventory,
    wanted_id: u64,
    selection: &Selection,
    certs: &BTreeMap<String, Vec<u8>>,
    combine: bool,
) -> Result<Vec<Package>> {
    let wanted = format!("{wanted_id:016x}");
    let app = inventory
        .apps
        .iter()
        .find(|app| {
            app.application_id == wanted || app.records.iter().any(|r| r.title_id == wanted)
        })
        .ok_or_else(|| anyhow!("No installed application or title with id {wanted}"))?;
    let mut packages: Vec<Package> = Vec::new();
    let mut combined: Vec<PackageItem> = Vec::new();
    let mut selected = 0usize;
    for record in app.records.iter().filter(|r| selection.wants(r)) {
        selected += 1;
        let items = record_items(raw, record, certs)?;
        if combine {
            for item in items {
                if !combined.iter().any(|c| c.name == item.name) {
                    combined.push(item);
                }
            }
        } else {
            packages.push(Package {
                file_name: format!(
                    "{} {} [{}][v{}].nsp",
                    app.application_id, record.kind, record.title_id, record.version
                ),
                items,
            });
        }
    }
    if selected == 0 {
        bail!(
            "Application {} has no record matching the selection",
            app.application_id
        );
    }
    if combine {
        packages.push(Package {
            file_name: format!("{} [export].nsp", app.application_id),
            items: combined,
        });
    }
    Ok(packages)
}

fn record_items(
    raw: &RawTitleData,
    record: &Record,
    certs: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<PackageItem>> {
    let on_sd = match record.storage.as_str() {
        "built-in user" => false,
        "sd card" => true,
        other => bail!(
            "{} ({}) is stored on \"{other}\": only titles on the NAND USER partition or the SD card can be exported",
            record.title_id,
            record.kind
        ),
    };
    if record.in_content_db != Some(true) || record.contents.is_empty() {
        bail!(
            "{} ({}) has no content in the content database{}; it cannot be exported",
            record.title_id,
            record.kind,
            if on_sd && record.in_content_db.is_none() {
                " (its SD card database was not given: pass the card with --sd)"
            } else {
                ""
            }
        );
    }
    let mut items = Vec::new();
    if let Some(ticket) = &record.ticket {
        let (list_bytes, bin) = &raw.tickets;
        let _ = list_bytes;
        let slot = bin
            .get(ticket.slot * titles::TICKET_SLOT..(ticket.slot + 1) * titles::TICKET_SLOT)
            .ok_or_else(|| anyhow!("ticket slot {} is outside ticket.bin", ticket.slot))?;
        let length = ticket_length(ticket.signature_type).ok_or_else(|| {
            anyhow!(
                "{}: unsupported ticket signature type {:#x}",
                record.title_id,
                ticket.signature_type
            )
        })?;
        if ticket.key_type != "common" {
            bail!(
                "{}: the ticket is {} (only common tickets can be exported)",
                record.title_id,
                ticket.key_type
            );
        }
        let mut chain = Vec::new();
        for name in cert_chain_names(&ticket.issuer)? {
            chain.extend_from_slice(certs.get(&name).ok_or_else(|| {
                anyhow!("certificate {name} (issuer of the ticket) is missing from the ES store")
            })?);
        }
        items.push(PackageItem {
            name: format!("{}.cert", ticket.rights_id),
            size: chain.len() as u64,
            data: ItemData::Bytes(chain),
        });
        items.push(PackageItem {
            name: format!("{}.tik", ticket.rights_id),
            size: length as u64,
            data: ItemData::Bytes(slot[..length].to_vec()),
        });
    }
    // Content NCAs in database order, the meta NCA last.
    let mut meta = Vec::new();
    for content in &record.contents {
        let id = parse_content_id(&content.content_id)?;
        let is_meta = content.content_type == CONTENT_TYPE_META;
        let item = PackageItem {
            name: format!(
                "{}{}",
                content.content_id,
                if is_meta { ".cnmt.nca" } else { ".nca" }
            ),
            size: content.size,
            data: ItemData::Nca {
                path: if on_sd {
                    format!("{SD_PREFIX}{}", registered_path(&id))
                } else {
                    registered_path(&id)
                },
                content_id: id,
            },
        };
        if is_meta {
            meta.push(item);
        } else {
            items.push(item);
        }
    }
    items.extend(meta);
    Ok(items)
}

/// Reads the certificate store of the ES save (`80000000000000e0`): file name -> bytes.
pub fn load_certificates<R: std::io::Read + std::io::Seek>(
    source: R,
    base: u64,
    keys: &Keys,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let files = super::nand::extract_system_files(
        source,
        base,
        keys,
        &["/save/80000000000000e0".to_string()],
    )?;
    let save = super::savefs::SaveContainer::parse(files.into_iter().next().unwrap().1)?;
    let mut certs = BTreeMap::new();
    for (path, _) in save.list_files()? {
        if let Some(name) = path.strip_prefix("/certificate/") {
            certs.insert(name.to_string(), save.read_file(&path)?);
        }
    }
    Ok(certs)
}

/// Result of writing one package.
#[derive(Debug, Clone)]
pub struct Written {
    pub path: PathBuf,
    pub bytes: u64,
    pub hash_mismatches: Vec<String>,
}

fn create_private(path: &Path) -> Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .with_context(|| format!("Unable to create {} (it must not exist)", path.display()))
}

/// Writes a package to `dir`, streaming NCAs from `files`. The file is written under a `.partial`
/// name and renamed when complete; nothing is overwritten. A content hash that does not match
/// the content id is an error unless `allow_hash_mismatch` (then it is reported).
pub fn write_package(
    dir: &Path,
    package: &Package,
    files: &dyn PartitionFiles,
    allow_hash_mismatch: bool,
    progress: &mut dyn FnMut(&str),
) -> Result<Written> {
    let final_path = dir.join(&package.file_name);
    if final_path.exists() {
        bail!("{} already exists", final_path.display());
    }
    let partial = dir.join(format!("{}.partial", package.file_name));
    let result = write_partial(&partial, package, files, allow_hash_mismatch, progress);
    match result {
        Ok((bytes, mismatches)) => {
            std::fs::rename(&partial, &final_path)?;
            Ok(Written {
                path: final_path,
                bytes,
                hash_mismatches: mismatches,
            })
        }
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            Err(error)
        }
    }
}

fn write_partial(
    partial: &Path,
    package: &Package,
    files: &dyn PartitionFiles,
    allow_hash_mismatch: bool,
    progress: &mut dyn FnMut(&str),
) -> Result<(u64, Vec<String>)> {
    // Sizes must match the files before anything is written: the header records them.
    for item in &package.items {
        if let ItemData::Nca { path, .. } = &item.data {
            let actual = files
                .file_len(path)
                .with_context(|| format!("content {} is not installed", item.name))?;
            if actual != item.size {
                bail!(
                    "{} is {actual} bytes in the USER partition but the content database says {}",
                    item.name,
                    item.size
                );
            }
        }
    }
    let entries: Vec<(String, u64)> = package
        .items
        .iter()
        .map(|i| (i.name.clone(), i.size))
        .collect();
    let mut out = std::io::BufWriter::with_capacity(1 << 20, create_private(partial)?);
    let header = pfs0_header(&entries);
    out.write_all(&header)?;
    let mut written = header.len() as u64;
    let mut mismatches = Vec::new();
    for item in &package.items {
        progress(&format!("{} ({} bytes)", item.name, item.size));
        match &item.data {
            ItemData::Bytes(bytes) => out.write_all(bytes)?,
            ItemData::Nca { path, content_id } => {
                let mut hasher = Sha256::new();
                files.read_file(path, &mut |chunk| {
                    hasher.update(chunk);
                    out.write_all(chunk)?;
                    Ok(())
                })?;
                if hasher.finalize()[..16] != content_id[..] {
                    let message = format!("{} does not hash to its content id", item.name);
                    if !allow_hash_mismatch {
                        bail!(
                            "{message} (it may be damaged; --allow-hash-mismatch exports it anyway)"
                        );
                    }
                    mismatches.push(message);
                }
            }
        }
        written += item.size;
    }
    out.flush()?;
    Ok((written, mismatches))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_header_is_sixteen_byte_aligned_and_lists_back_to_back_entries() {
        for n in 1..9usize {
            let entries: Vec<(String, u64)> = (0..n)
                .map(|i| (format!("{:032x}.nca", i), 100 + i as u64))
                .collect();
            let header = pfs0_header(&entries);
            assert_eq!(&header[..4], b"PFS0");
            assert_eq!(header.len() % 16, 0, "{n} entries");
            assert_eq!(
                u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize,
                n
            );
            // Entry 1 starts where entry 0 ends.
            if n > 1 {
                let at = |i: usize| {
                    u64::from_le_bytes(header[16 + 24 * i..24 + 24 * i].try_into().unwrap())
                };
                assert_eq!(at(1), 100);
            }
        }
    }

    #[test]
    fn the_header_matches_a_real_nsp_header_length_rule() {
        // Real NSPs from the library: 7 names totalling 270 bytes -> header 0x1d0; 5 names
        // totalling 196 bytes -> header 0x150; 4 names totalling 154 bytes -> 0x110.
        let name = |len: usize| "x".repeat(len - 1);
        let seven: Vec<(String, u64)> = [38usize, 37, 37, 37, 42, 42, 37]
            .iter()
            .map(|l| (name(*l), 1))
            .collect();
        assert_eq!(pfs0_header(&seven).len(), 0x1d0);
        let five: Vec<(String, u64)> = [38usize, 37, 37, 42, 42]
            .iter()
            .map(|l| (name(*l), 1))
            .collect();
        assert_eq!(pfs0_header(&five).len(), 0x150);
        let four: Vec<(String, u64)> = [38usize, 37, 37, 42]
            .iter()
            .map(|l| (name(*l), 1))
            .collect();
        assert_eq!(pfs0_header(&four).len(), 0x110);
    }

    #[test]
    fn registered_paths_use_the_first_hash_byte() {
        let id = parse_content_id("28d2c4909e7d870c373b22e482da385e").unwrap();
        assert_eq!(
            registered_path(&id),
            "Contents/registered/00000002/28d2c4909e7d870c373b22e482da385e.nca/00"
        );
    }

    #[test]
    fn selections_parse_and_refuse_nonsense() {
        let s = Selection::parse("base,update,dlc:0x01005d100807b001").unwrap();
        assert!(s.base && s.update && !s.all_dlc);
        assert_eq!(s.dlc, vec![0x01005d100807b001]);
        assert_eq!(Selection::parse("all").unwrap(), Selection::everything());
        assert!(Selection::parse("").is_err());
        assert!(Selection::parse("bogus").is_err());
        assert!(Selection::parse("dlc:zz").is_err());
    }

    #[test]
    fn ticket_lengths_and_cert_chains() {
        assert_eq!(ticket_length(0x10004), Some(0x2c0));
        assert_eq!(ticket_length(0x10003), Some(0x3c0));
        assert_eq!(ticket_length(0x1), None);
        assert_eq!(
            cert_chain_names("Root-CA00000003-XS00000020").unwrap(),
            vec!["CA00000003", "XS00000020"]
        );
        assert!(cert_chain_names("nonsense").is_err());
    }

    struct FakeFiles(BTreeMap<String, Vec<u8>>, RefCell<usize>);

    impl PartitionFiles for FakeFiles {
        fn file_len(&self, path: &str) -> Result<u64> {
            self.0
                .get(path)
                .map(|d| d.len() as u64)
                .ok_or_else(|| anyhow!("{path} not found"))
        }
        fn read_file(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64> {
            *self.1.borrow_mut() += 1;
            let data = self
                .0
                .get(path)
                .ok_or_else(|| anyhow!("{path} not found"))?;
            for chunk in data.chunks(7) {
                sink(chunk)?;
            }
            Ok(data.len() as u64)
        }
    }

    fn nca_for(content: &[u8]) -> ([u8; 16], PackageItem, (String, Vec<u8>)) {
        let digest = Sha256::digest(content);
        let id: [u8; 16] = digest[..16].try_into().unwrap();
        let path = registered_path(&id);
        (
            id,
            PackageItem {
                name: format!("{}.nca", hex(&id)),
                size: content.len() as u64,
                data: ItemData::Nca {
                    path: path.clone(),
                    content_id: id,
                },
            },
            (path, content.to_vec()),
        )
    }

    #[test]
    fn a_package_round_trips_through_the_pfs0_reader_and_verifies_hashes() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-nspw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (_, nca_item, file) = nca_for(b"hello nca contents, long enough to span chunks");
        let package = Package {
            file_name: "t.nsp".into(),
            items: vec![
                PackageItem {
                    name: "ab.tik".into(),
                    size: 4,
                    data: ItemData::Bytes(vec![1, 2, 3, 4]),
                },
                nca_item.clone(),
            ],
        };
        let files = FakeFiles([file].into_iter().collect(), RefCell::new(0));
        let written = write_package(&dir, &package, &files, false, &mut |_| {}).unwrap();
        let bytes = std::fs::read(&written.path).unwrap();
        // Read the entries back with the survey's reader.
        let mut cursor = std::io::Cursor::new(bytes.clone());
        let (_, listing, _) =
            super::super::nspfile::list_package(&mut cursor, bytes.len() as u64).unwrap();
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["ab.tik", nca_item.name.as_str()]);
        assert_eq!(&bytes[bytes.len() - 5..], b"hunks");
        // Refuses to overwrite, and leaves no partial file behind.
        assert!(write_package(&dir, &package, &files, false, &mut |_| {}).is_err());
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(leftovers.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_hash_or_size_is_refused_without_leaving_a_file() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-nspw2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (_, nca_item, (path, mut data)) = nca_for(b"some content");
        data[0] ^= 1; // damaged on the card
        let files = FakeFiles(
            [(path.clone(), data.clone())].into_iter().collect(),
            RefCell::new(0),
        );
        let package = Package {
            file_name: "bad.nsp".into(),
            items: vec![nca_item.clone()],
        };
        let error = write_package(&dir, &package, &files, false, &mut |_| {}).unwrap_err();
        assert!(error.to_string().contains("does not hash"));
        assert!(!dir.join("bad.nsp").exists() && !dir.join("bad.nsp.partial").exists());
        // With the override it is exported and reported.
        let kept = write_package(&dir, &package, &files, true, &mut |_| {}).unwrap();
        assert_eq!(kept.hash_mismatches.len(), 1);
        // A size that disagrees with the database is refused before anything is written.
        let mut wrong = package.clone();
        wrong.file_name = "size.nsp".into();
        wrong.items[0].size += 1;
        assert!(write_package(&dir, &wrong, &files, true, &mut |_| {}).is_err());
        assert!(!dir.join("size.nsp.partial").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sd_files_stream_a_nax0_content_file_and_mixed_files_route_by_prefix() {
        use super::super::sdstorage as sdst;
        let hex16 =
            |seed: u8| -> String { (0..16u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        let hex32 =
            |seed: u8| -> String { (0..32u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        let keys = Keys::parse(&format!(
            "master_key_00 = {}\naes_kek_generation_source = {}\naes_key_generation_source = {}\nsd_card_kek_source = {}\nsd_card_save_key_source = {}\nsd_card_nca_key_source = {}\n",
            hex16(1),
            hex16(2),
            hex16(3),
            hex16(4),
            hex32(5),
            hex32(6)
        ));
        let sd = sdst::derive_sd_keys(&keys, &[9u8; 16]).unwrap();
        let nintendo =
            std::env::temp_dir().join(format!("switch-sd-mgr-sdfiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&nintendo);
        let id = [0xabu8; 16];
        let path = registered_path(&id);
        let folder = nintendo.join(path.strip_suffix("/00").unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let body: Vec<u8> = (0..70_000u32).map(|i| (i % 241) as u8).collect();
        let nax = sdst::nax_path(&nintendo, &folder).unwrap();
        let file = sdst::encrypt_nax(&body, &nax, sdst::NaxKind::Nca, &sd, &[3u8; 32]);
        std::fs::write(folder.join("00"), file).unwrap();
        let files = SdFiles::new(nintendo.clone(), sd);
        let sd_path = format!("{SD_PREFIX}{path}");
        assert_eq!(files.file_len(&sd_path).unwrap(), body.len() as u64);
        let mut got = Vec::new();
        files
            .read_file(&sd_path, &mut |chunk| {
                got.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        assert_eq!(got, body);
        assert!(
            files.file_len("Contents/registered/x").is_err(),
            "not an SD path"
        );
        struct NoNand;
        impl PartitionFiles for NoNand {
            fn file_len(&self, _: &str) -> Result<u64> {
                Ok(7)
            }
            fn read_file(&self, _: &str, _: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64> {
                Ok(7)
            }
        }
        let mixed = MixedFiles {
            nand: &NoNand,
            sd: Some(&files),
        };
        assert_eq!(mixed.file_len("Contents/registered/y").unwrap(), 7);
        assert_eq!(mixed.file_len(&sd_path).unwrap(), body.len() as u64);
        let without = MixedFiles {
            nand: &NoNand,
            sd: None,
        };
        assert!(without.file_len(&sd_path).is_err());
        let _ = std::fs::remove_dir_all(&nintendo);
    }
}
