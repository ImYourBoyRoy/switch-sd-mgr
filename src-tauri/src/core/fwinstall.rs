// ./src-tauri/src/core/fwinstall.rs
//! Offline firmware install into an emuMMC image: planning and application.
//! Operational Notes: `analyze` is read-only and works on any image or device. It compares an
//! unpacked firmware with what the image holds and works out which NCAs to add and remove, the new
//! content database, and the boot packages. `apply` performs the writes, and only ever on a regular
//! file opened read-write (a rehearsal copy); it refuses block devices. The writes are: the new
//! NCAs as archive-bit directories, removal of replaced NCAs, the content database save rebuilt
//! through the save container writer, and the BCPKG2 boot packages. BOOT0/BOOT1 are reported as
//! not updated: their BCT signing data cannot be generated offline.
use super::bootimages::{
    BootChoice, BootTitles, PACKAGE2_OFFSET, choose_unique, package1_from_folder, package1_writes,
    package2_from_folder,
};
use super::fatraw::set_archive_on_nca_dirs;
use super::nand::{Keys, extract_romfs, open_system_rw, partition_range};
use super::ncmdb::{content_ids, content_records, generate_from_folder, merge_entries, parse_imkv};
use super::savefs::SaveContainer;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const DB_SAVE: &str = "save/8000000000000120";
const DB_FILE: &str = "/meta/imkvdb.arc";
const DB_MAX: usize = 0x4000;

/// Everything `apply` needs, computed without writing.
pub struct Analysis {
    pub adds: Vec<(String, PathBuf, u64)>,
    pub removes: Vec<String>,
    pub old_entries: usize,
    pub new_db: Vec<u8>,
    pub new_entries: usize,
    pub normal_package2: Vec<u8>,
    pub safe_package2: Vec<u8>,
    pub normal_package1: Vec<u8>,
    pub safe_package1: Vec<u8>,
    pub missing_content: Vec<String>,
    /// Package NCAs whose SHA-256 does not match their own content id (a damaged package).
    pub damaged_package: Vec<String>,
    /// NCAs already in the image whose content does not match their id; they are replaced.
    pub corrupt_registered: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanReport {
    pub nca_to_add: usize,
    pub bytes_to_add: u64,
    pub nca_to_remove: usize,
    pub database_entries_before: usize,
    pub database_entries_after: usize,
    pub database_bytes_after: usize,
    pub database_fits_one_block: bool,
    pub content_referenced_but_missing: Vec<String>,
    pub damaged_package_files: Vec<String>,
    pub corrupt_nca_in_image_to_replace: Vec<String>,
    pub normal_package2_bytes: usize,
    pub safe_package2_bytes: usize,
    pub not_updated: Vec<&'static str>,
}

impl Analysis {
    pub fn report(&self) -> PlanReport {
        PlanReport {
            nca_to_add: self.adds.len(),
            bytes_to_add: self.adds.iter().map(|(_, _, size)| size).sum(),
            nca_to_remove: self.removes.len(),
            database_entries_before: self.old_entries,
            database_entries_after: self.new_entries,
            database_bytes_after: self.new_db.len(),
            database_fits_one_block: self.new_db.len() <= DB_MAX,
            content_referenced_but_missing: self.missing_content.clone(),
            damaged_package_files: self.damaged_package.clone(),
            corrupt_nca_in_image_to_replace: self.corrupt_registered.clone(),
            normal_package2_bytes: self.normal_package2.len(),
            safe_package2_bytes: self.safe_package2.len(),
            not_updated: vec![
                "BOOT0 BCT slots (per-console signing data; not used by Hekate when it boots an emuMMC)",
                "system saves other than the content database (Horizon refreshes them at first boot)",
            ],
        }
    }

    pub fn ok_to_apply(&self) -> bool {
        self.missing_content.is_empty()
            && self.damaged_package.is_empty()
            && self.new_db.len() <= DB_MAX
    }
}

/// True when the SHA-256 of everything `reader` yields starts with `id` (a content id is the
/// first 16 bytes of the NCA's SHA-256, so a genuine NCA hashes to its own name).
fn matches_content_id<R: Read>(reader: &mut R, id: &str) -> Result<bool> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(&hasher.finalize()[..16]) == id.to_ascii_lowercase())
}

fn package_ncas(dir: &Path) -> Result<BTreeMap<String, (PathBuf, u64)>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let Some(stem) = name.strip_suffix(".nca") else {
            continue;
        };
        let id = stem
            .strip_suffix(".cnmt")
            .unwrap_or(stem)
            .to_ascii_lowercase();
        let size = path.metadata()?.len();
        out.insert(id, (path, size));
    }
    Ok(out)
}

fn registered_ids<IO: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<IO>,
) -> Result<BTreeSet<String>> {
    let dir = fs
        .root_dir()
        .open_dir("Contents/registered")
        .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;
    let mut ids = BTreeSet::new();
    for entry in dir.iter() {
        let name = entry
            .map_err(|e| anyhow!("FAT read error: {e:?}"))?
            .file_name();
        if let Some(stem) = name.strip_suffix(".nca") {
            ids.insert(stem.to_ascii_lowercase());
        }
    }
    Ok(ids)
}

/// Read-only: works out what installing `fw_dir` would change in the image behind `fs`.
pub fn analyze<IO: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<IO>,
    fw_dir: &Path,
    keys: &Keys,
    titles: impl Into<BootTitles>,
) -> Result<Analysis> {
    let titles = titles.into();
    let package = package_ncas(fw_dir)?;
    let mut damaged_package = Vec::new();
    for (id, (path, _)) in &package {
        if !matches_content_id(&mut File::open(path)?, id)? {
            damaged_package.push(id.clone());
        }
    }
    let registered_all = registered_ids(fs)?;
    // An NCA that is already installed but does not hash to its own id is replaced from the
    // (verified) package; names alone are never trusted.
    let mut corrupt_registered = Vec::new();
    {
        let dir = fs
            .root_dir()
            .open_dir("Contents/registered")
            .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;
        for id in registered_all.iter().filter(|id| package.contains_key(*id)) {
            let name = format!("{id}.nca");
            let ok = match dir.open_dir(&name) {
                Ok(parts) => match parts.open_file("00") {
                    Ok(mut file) => matches_content_id(&mut file, id)?,
                    Err(_) => false,
                },
                Err(_) => match dir.open_file(&name) {
                    Ok(mut file) => matches_content_id(&mut file, id)?,
                    Err(_) => false,
                },
            };
            if !ok {
                corrupt_registered.push(id.clone());
            }
        }
    }
    let registered: BTreeSet<String> = registered_all
        .iter()
        .filter(|id| !corrupt_registered.contains(*id))
        .cloned()
        .collect();
    let mut save_bytes = Vec::new();
    fs.root_dir()
        .open_file(DB_SAVE)
        .map_err(|e| anyhow!("{DB_SAVE} not found: {e:?}"))?
        .read_to_end(&mut save_bytes)?;
    let container = SaveContainer::parse(save_bytes)?;
    let old_file = container.read_file(DB_FILE)?;
    let old = parse_imkv(&old_file)?;
    let generated = generate_from_folder(fw_dir, keys)?;
    let merged = merge_entries(&old, &generated);
    let new_db = super::ncmdb::build_imkv_ordered(&merged);

    let old_refs: BTreeSet<String> = old
        .iter()
        .flat_map(|(_, value)| content_ids(value))
        .map(hex::encode)
        .collect();
    let new_refs: BTreeSet<String> = merged
        .iter()
        .flat_map(|(_, value)| content_ids(value))
        .map(hex::encode)
        .collect();
    let mut removes: Vec<String> = old_refs
        .difference(&new_refs)
        .filter(|id| registered.contains(*id))
        .cloned()
        .collect();
    removes.extend(corrupt_registered.iter().cloned());
    let adds: Vec<(String, PathBuf, u64)> = package
        .iter()
        .filter(|(id, _)| !registered.contains(*id))
        .map(|(id, (path, size))| (id.clone(), path.clone(), *size))
        .collect();
    let available: BTreeSet<&String> = registered
        .iter()
        .filter(|id| !removes.contains(id))
        .chain(adds.iter().map(|(id, _, _)| id))
        .collect();
    let missing_content: Vec<String> = new_refs
        .iter()
        .filter(|id| !available.contains(id))
        .cloned()
        .collect();
    let (normal, safe) = (titles.normal, titles.safe);
    Ok(Analysis {
        adds,
        removes,
        old_entries: old.len(),
        new_entries: merged.len(),
        new_db,
        normal_package2: package2_from_folder(fw_dir, keys, normal)?,
        safe_package2: package2_from_folder(fw_dir, keys, safe)?,
        normal_package1: package1_from_folder(fw_dir, keys, normal)?,
        safe_package1: package1_from_folder(fw_dir, keys, safe)?,
        missing_content,
        damaged_package,
        corrupt_registered,
    })
}

/// Opens an image read-only, analyses it and returns the analysis.
pub fn analyze_image(
    image: &Path,
    base: u64,
    fw_dir: &Path,
    keys: &Keys,
    titles: impl Into<BootTitles>,
) -> Result<Analysis> {
    let file = super::nand::SplitImage::from_store(
        super::nandstore::open_single_or_set(image)
            .with_context(|| format!("Unable to open {}", image.display()))?,
    );
    analyze_device(file, base, fw_dir, keys, titles)
}

/// Like `analyze_image` for any device handle (a file, or a view of a copy-on-write overlay over a card: nothing is written).
pub fn analyze_device<D: Read + Write + Seek>(
    device: D,
    base: u64,
    fw_dir: &Path,
    keys: &Keys,
    titles: impl Into<BootTitles>,
) -> Result<Analysis> {
    let volume = open_system_rw(device, base, keys)?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;
    analyze(&fs, fw_dir, keys, titles)
}

const NORMAL_PARTITION: &str = "BCPKG2-1-Normal-Main";
const SAFE_PARTITION: &str = "BCPKG2-3-SafeMode-Main";

/// Why the boot image packages of an emuMMC could not be proven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootDiscovery {
    pub titles: Option<BootTitles>,
    /// One plain line per finding (what matched, or why nothing could be proven).
    pub notes: Vec<String>,
}

/// The `nx/package2` of the registered boot image package `title_id` (any version the database holds) that equals `partition_package2`, if one does.
fn installed_package_equals<IO: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<IO>,
    old: &[(Vec<u8>, Vec<u8>)],
    title_id: u64,
    keys: &Keys,
    partition: &[u8],
) -> Result<Option<bool>> {
    let registered = fs
        .root_dir()
        .open_dir("Contents/registered")
        .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;
    let mut read_any = false;
    for (key, value) in old {
        if key.len() < 8 || u64::from_le_bytes(key[..8].try_into()?) != title_id {
            continue;
        }
        let Some(data) = content_records(value)
            .into_iter()
            .find(|record| record.content_type == 2)
        else {
            continue;
        };
        let name = format!("{}.nca", hex::encode(data.id));
        let mut bytes = Vec::new();
        let read = match registered.open_dir(&name) {
            Ok(parts) => parts
                .open_file("00")
                .map(|mut file| file.read_to_end(&mut bytes)),
            Err(_) => registered
                .open_file(&name)
                .map(|mut file| file.read_to_end(&mut bytes)),
        };
        if !matches!(read, Ok(Ok(_))) {
            continue;
        }
        let Ok(mut files) = extract_romfs(&mut std::io::Cursor::new(bytes), keys, 64 * 1024 * 1024)
        else {
            continue;
        };
        let Some(package2) = files.remove("nx/package2") else {
            continue;
        };
        read_any = true;
        if partition.get(PACKAGE2_OFFSET..PACKAGE2_OFFSET + package2.len()) == Some(&package2[..]) {
            return Ok(Some(true));
        }
    }
    Ok(read_any.then_some(false))
}

/// Read-only: finds which boot image packages THIS emuMMC uses, from the emuMMC itself and nothing remembered. The normal-start boot partition
/// holds the `nx/package2` of the firmware that was last installed, and the registered contents hold that firmware's boot image packages; the
/// candidate whose package2 equals the partition's bytes is the one this emuMMC (and so this console's hardware generation) uses. Exactly one
/// match per boot partition is accepted. None or several is "not proven" and the caller refuses: nothing is guessed and no hardware name is asked.
pub fn discover_boot_titles<D: Read + Write + Seek, R: Read + Seek>(
    device: D,
    raw: &mut R,
    base: u64,
    keys: &Keys,
) -> Result<BootDiscovery> {
    let volume = open_system_rw(device, base, keys)?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;
    let mut save_bytes = Vec::new();
    fs.root_dir()
        .open_file(DB_SAVE)
        .map_err(|e| anyhow!("{DB_SAVE} not found: {e:?}"))?
        .read_to_end(&mut save_bytes)?;
    let container = SaveContainer::parse(save_bytes)?;
    let old = parse_imkv(&container.read_file(DB_FILE)?)?;
    let mut notes = Vec::new();
    let mut chosen: Vec<u64> = Vec::new();
    for (partition_name, candidates, what) in [
        (
            NORMAL_PARTITION,
            &BootTitles::NORMAL_CANDIDATES,
            "normal start-up",
        ),
        (SAFE_PARTITION, &BootTitles::SAFE_CANDIDATES, "safe mode"),
    ] {
        let (offset, length) = partition_range(raw, base, partition_name)?;
        let mut partition = vec![0u8; length.min(32 << 20) as usize];
        raw.seek(SeekFrom::Start(offset))?;
        raw.read_exact(&mut partition)?;
        let mut results = Vec::new();
        for title in candidates {
            if let Some(equal) = installed_package_equals(&fs, &old, *title, keys, &partition)? {
                results.push((*title, equal));
            }
        }
        match choose_unique(&results) {
            BootChoice::Found(title) => {
                notes.push(format!(
                    "The {what} boot package of this emuMMC is the one of boot image package {title:016x}."
                ));
                chosen.push(title);
            }
            BootChoice::NoMatch => notes.push(format!(
                "The {what} boot partition does not hold the package of any boot image package registered in this emuMMC ({} readable), so which one it uses is not proven.",
                results.len()
            )),
            BootChoice::Ambiguous(ids) => notes.push(format!(
                "More than one registered boot image package ({}) matches the {what} boot partition, so they cannot be told apart.",
                ids.iter().map(|i| format!("{i:016x}")).collect::<Vec<_>>().join(", ")
            )),
        }
    }
    let titles = match chosen.as_slice() {
        [normal, safe] => Some(BootTitles {
            normal: *normal,
            safe: *safe,
        }),
        _ => None,
    };
    Ok(BootDiscovery { titles, notes })
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyReport {
    pub nca_added: usize,
    pub nca_removed: usize,
    pub archive_bits_set: usize,
    pub database_bytes: usize,
    pub boot_partitions_written: Vec<String>,
    pub package1_copies_written: usize,
}

/// The files of a file-based emuMMC are one storage on a card, never a rehearsal image: they are written only through a delta.
fn refuse_set(work: &Path) -> Result<()> {
    if super::nandstore::names_a_set(work) {
        bail!(
            "{} is part of an emuMMC kept as files on a card: it is never written as an image copy (use emummc-firmware, which writes it through a delta with an undo file)",
            work.display()
        );
    }
    Ok(())
}

fn copy_into<W: Write>(source: &Path, target: &mut W) -> Result<()> {
    let mut file = File::open(source)?;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        target.write_all(&buffer[..read])?;
    }
}

/// Applies `analysis` to the rehearsal image `work`. Refuses anything that is not a regular
/// file, and relies on the operating system to refuse read-only files (the base image is one).
pub fn apply(
    work: &Path,
    base: u64,
    keys: &Keys,
    analysis: &Analysis,
    timestamp: u32,
) -> Result<ApplyReport> {
    let metadata = std::fs::symlink_metadata(work)?;
    refuse_set(work)?;
    if !metadata.file_type().is_file() {
        bail!(
            "{} is not a regular file; the rehearsal only writes to image copies",
            work.display()
        );
    }
    let report = apply_on(
        &|| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(work)
                .with_context(|| {
                    format!(
                        "Unable to open {} for writing (is it read-only?)",
                        work.display()
                    )
                })
        },
        base,
        keys,
        analysis,
        timestamp,
    )?;
    OpenOptions::new().write(true).open(work)?.sync_all()?;
    Ok(report)
}

/// The same writes as `apply`, on any device handle `open` makes: a file, or a view of a copy-on-write overlay over a card (then nothing reaches
/// the card: the overlay's changes are exported as a delta and applied by the card writer, `core::emmcfw`). Every write of an install is made here,
/// so the delta carries exactly what the proven file install wrote.
pub fn apply_on<D: Read + Write + Seek>(
    open: &dyn Fn() -> Result<D>,
    base: u64,
    keys: &Keys,
    analysis: &Analysis,
    timestamp: u32,
) -> Result<ApplyReport> {
    if !analysis.ok_to_apply() {
        bail!("the analysis is not safe to apply (missing content or database too large)");
    }
    let mac: [u8; 16] = keys
        .get("save_mac_key", 16)?
        .try_into()
        .map_err(|_| anyhow!("save_mac_key has the wrong length"))?;

    let volume = open_system_rw(open()?, base, keys)?;
    let fs = fatfs::FileSystem::new(volume, crate::core::clock::fat_options())
        .map_err(|e| anyhow!("SYSTEM is not a readable FAT volume: {e:?}"))?;
    let root = fs.root_dir();
    let registered = root
        .open_dir("Contents/registered")
        .map_err(|e| anyhow!("Contents/registered not found: {e:?}"))?;

    // Replaced NCAs go first, which also frees their space.
    for id in &analysis.removes {
        let name = format!("{id}.nca");
        if let Ok(dir) = registered.open_dir(&name) {
            let parts: Vec<String> = dir
                .iter()
                .filter_map(|e| e.ok())
                .map(|e| e.file_name())
                .filter(|n| n != "." && n != "..")
                .collect();
            for part in parts {
                dir.remove(&part)
                    .map_err(|e| anyhow!("remove {name}/{part}: {e:?}"))?;
            }
        }
        registered
            .remove(&name)
            .map_err(|e| anyhow!("remove {name}: {e:?}"))?;
    }
    for (id, source, _) in &analysis.adds {
        let dir = registered
            .create_dir(&format!("{id}.nca"))
            .map_err(|e| anyhow!("create {id}.nca: {e:?}"))?;
        let mut part = dir
            .create_file("00")
            .map_err(|e| anyhow!("create {id}.nca/00: {e:?}"))?;
        part.truncate().map_err(|e| anyhow!("truncate: {e:?}"))?;
        copy_into(source, &mut part).with_context(|| format!("writing {id}.nca"))?;
        part.flush().map_err(|e| anyhow!("flush: {e:?}"))?;
    }

    // The content database save, rebuilt by the container writer and written back in place.
    let mut save = root
        .open_file(DB_SAVE)
        .map_err(|e| anyhow!("{DB_SAVE}: {e:?}"))?;
    let mut old_bytes = Vec::new();
    save.read_to_end(&mut old_bytes)?;
    let container = SaveContainer::parse(old_bytes.clone())?;
    let new_bytes = container.replace_file(DB_FILE, &analysis.new_db, &mac, timestamp)?;
    if new_bytes.len() != old_bytes.len() {
        bail!("the rebuilt save changed size; refusing to write it");
    }
    save.seek(SeekFrom::Start(0))?;
    save.write_all(&new_bytes)?;
    save.flush().map_err(|e| anyhow!("flush: {e:?}"))?;
    drop(save);
    drop(registered);
    drop(root);
    fs.unmount().map_err(|e| anyhow!("unmount: {e:?}"))?;

    // Horizon needs the archive bit on every NCA directory.
    let mut volume = open_system_rw(open()?, base, keys)?;
    let archive_bits_set = set_archive_on_nca_dirs(&mut volume, &["Contents", "registered"])?;
    volume.flush()?;
    drop(volume);

    // Boot packages: only the package region is written, as a real install does.
    let mut file = open()?;
    let mut written = Vec::new();
    for (name, package) in [
        ("BCPKG2-1-Normal-Main", &analysis.normal_package2),
        ("BCPKG2-2-Normal-Sub", &analysis.normal_package2),
        ("BCPKG2-3-SafeMode-Main", &analysis.safe_package2),
        ("BCPKG2-4-SafeMode-Sub", &analysis.safe_package2),
    ] {
        let (offset, length) = partition_range(&mut file, base, name)?;
        if (PACKAGE2_OFFSET + package.len()) as u64 > length {
            bail!("package2 does not fit {name}");
        }
        file.seek(SeekFrom::Start(offset + PACKAGE2_OFFSET as u64))?;
        file.write_all(package)?;
        written.push(name.to_string());
    }
    let package1_copies_written = write_package1(&mut file, base, analysis)?;
    file.flush()?;
    Ok(ApplyReport {
        nca_added: analysis.adds.len(),
        nca_removed: analysis.removes.len(),
        archive_bits_set,
        database_bytes: analysis.new_db.len(),
        boot_partitions_written: written,
        package1_copies_written,
    })
}

fn write_package1<W: Write + Seek>(file: &mut W, base: u64, analysis: &Analysis) -> Result<usize> {
    let writes = package1_writes(base, &analysis.normal_package1, &analysis.safe_package1)?;
    for (offset, data) in &writes {
        file.seek(SeekFrom::Start(*offset))?;
        file.write_all(data)?;
    }
    Ok(writes.len())
}

/// Writes only the package1 copies into BOOT0/BOOT1 of an image copy (used to bring an image that
/// was installed before this step existed up to date). Same safety rules as `apply`.
pub fn apply_boot_images_only(work: &Path, base: u64, analysis: &Analysis) -> Result<usize> {
    let metadata = std::fs::symlink_metadata(work)?;
    refuse_set(work)?;
    if !metadata.file_type().is_file() {
        bail!(
            "{} is not a regular file; the rehearsal only writes to image copies",
            work.display()
        );
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(work)
        .with_context(|| {
            format!(
                "Unable to open {} for writing (is it read-only?)",
                work.display()
            )
        })?;
    let count = write_package1(&mut file, base, analysis)?;
    file.sync_all()?;
    Ok(count)
}
