// ./src-tauri/src/core/fatraw.rs
//! Raw FAT32 directory access for the one thing the FAT library cannot do: set the archive bit.
//! Operational Notes: Horizon stores every registered NCA as a *directory* named `<id>.nca`
//! holding the numbered parts, and marks that directory with the archive attribute so it is treated
//! as one concatenated file. The FAT library creates plain directories, so after an install this
//! module walks the directory by hand and sets the bit on `*.nca` directories. It only changes one
//! attribute byte per entry.
use anyhow::{Result, anyhow, bail};
use std::io::{Read, Seek, SeekFrom, Write};

struct Geometry {
    bytes_per_sector: u64,
    sectors_per_cluster: u64,
    fat_start: u64,
    data_start: u64,
    root_cluster: u32,
}

struct DirRecord {
    name: String,
    attributes: u8,
    first_cluster: u32,
    /// Absolute offset of the 32-byte short entry in the volume.
    entry_offset: u64,
    /// The 32-byte short entry as stored, and the number of long-name entries before it.
    raw: [u8; 32],
    lfn_entries: usize,
}

fn geometry<T: Read + Seek>(volume: &mut T) -> Result<Geometry> {
    let mut sector = [0u8; 512];
    volume.seek(SeekFrom::Start(0))?;
    volume.read_exact(&mut sector)?;
    let bytes_per_sector = u64::from(u16::from_le_bytes([sector[11], sector[12]]));
    let sectors_per_cluster = u64::from(sector[13]);
    let reserved = u64::from(u16::from_le_bytes([sector[14], sector[15]]));
    let fats = u64::from(sector[16]);
    let fat_size = u64::from(u32::from_le_bytes(sector[36..40].try_into()?));
    if bytes_per_sector == 0 || sectors_per_cluster == 0 || fat_size == 0 || fats == 0 {
        bail!("Not a FAT32 volume");
    }
    Ok(Geometry {
        bytes_per_sector,
        sectors_per_cluster,
        fat_start: reserved * bytes_per_sector,
        data_start: (reserved + fats * fat_size) * bytes_per_sector,
        root_cluster: u32::from_le_bytes(sector[44..48].try_into()?),
    })
}

fn next_cluster<T: Read + Seek>(volume: &mut T, g: &Geometry, cluster: u32) -> Result<Option<u32>> {
    let mut raw = [0u8; 4];
    volume.seek(SeekFrom::Start(g.fat_start + u64::from(cluster) * 4))?;
    volume.read_exact(&mut raw)?;
    let next = u32::from_le_bytes(raw) & 0x0fff_ffff;
    Ok((2..0x0fff_fff0).contains(&next).then_some(next))
}

fn read_directory<T: Read + Seek>(
    volume: &mut T,
    g: &Geometry,
    first: u32,
) -> Result<Vec<DirRecord>> {
    let cluster_bytes = g.bytes_per_sector * g.sectors_per_cluster;
    let mut records = Vec::new();
    let mut lfn: Vec<Vec<u16>> = Vec::new();
    let mut cluster = Some(if first == 0 { g.root_cluster } else { first });
    let mut guard = 0u32;
    while let Some(current) = cluster {
        guard += 1;
        if guard > 1_000_000 {
            bail!("directory chain is implausibly long");
        }
        let base = g.data_start + u64::from(current - 2) * cluster_bytes;
        let mut data = vec![0u8; cluster_bytes as usize];
        volume.seek(SeekFrom::Start(base))?;
        volume.read_exact(&mut data)?;
        for (index, entry) in data.chunks(32).enumerate() {
            if entry[0] == 0x00 {
                return Ok(records);
            }
            if entry[0] == 0xe5 {
                lfn.clear();
                continue;
            }
            if entry[11] == 0x0f {
                let mut units = Vec::new();
                for range in [1..11, 14..26, 28..32] {
                    for pair in entry[range].chunks(2) {
                        units.push(u16::from_le_bytes([pair[0], pair[1]]));
                    }
                }
                lfn.push(units);
                continue;
            }
            let name = if lfn.is_empty() {
                let stem = String::from_utf8_lossy(&entry[..8]).trim_end().to_string();
                let ext = String::from_utf8_lossy(&entry[8..11])
                    .trim_end()
                    .to_string();
                if ext.is_empty() {
                    stem
                } else {
                    format!("{stem}.{ext}")
                }
            } else {
                let units: Vec<u16> = lfn
                    .iter()
                    .rev()
                    .flatten()
                    .copied()
                    .take_while(|u| *u != 0 && *u != 0xffff)
                    .collect();
                String::from_utf16_lossy(&units)
            };
            let lfn_entries = lfn.len();
            lfn.clear();
            let high = u32::from(u16::from_le_bytes([entry[20], entry[21]]));
            let low = u32::from(u16::from_le_bytes([entry[26], entry[27]]));
            records.push(DirRecord {
                name,
                attributes: entry[11],
                first_cluster: (high << 16) | low,
                entry_offset: base + (index as u64) * 32,
                raw: entry.try_into().unwrap_or([0; 32]),
                lfn_entries,
            });
        }
        cluster = next_cluster(volume, g, current)?;
    }
    Ok(records)
}

/// Rewrites the first cluster of one `*.nca` directory the way the console writes it: only the short
/// entries (`.`, `..`, `00`, `01`...), no long-name entries and no deleted entries, and the archive
/// attribute on the part files. The FAT library creates these directories with long-name entries for
/// `.`, `..` and the part files and without the archive bit; the console reads such folders but
/// reports "corrupted data" when it deletes or moves them. Returns true when the cluster changed.
/// Only single-cluster directories are rewritten (an NCA directory holds a handful of entries).
fn normalize_nca_dir<T: Read + Write + Seek>(
    volume: &mut T,
    g: &Geometry,
    first_cluster: u32,
) -> Result<bool> {
    if first_cluster < 2 || next_cluster(volume, g, first_cluster)?.is_some() {
        return Ok(false);
    }
    let cluster_bytes = (g.bytes_per_sector * g.sectors_per_cluster) as usize;
    let at = g.data_start + u64::from(first_cluster - 2) * cluster_bytes as u64;
    let mut data = vec![0u8; cluster_bytes];
    volume.seek(SeekFrom::Start(at))?;
    volume.read_exact(&mut data)?;
    let mut kept: Vec<[u8; 32]> = Vec::new();
    let mut dirty = false;
    for chunk in data.chunks(32) {
        if chunk[0] == 0x00 {
            break;
        }
        if chunk[0] == 0xe5 || chunk[11] == 0x0f {
            dirty = true;
            continue;
        }
        let mut entry = [0u8; 32];
        entry.copy_from_slice(chunk);
        if entry[11] & 0x10 == 0 && entry[11] & 0x20 == 0 {
            entry[11] |= 0x20;
            dirty = true;
        }
        kept.push(entry);
    }
    if !dirty {
        return Ok(false);
    }
    let mut out = vec![0u8; cluster_bytes];
    for (i, entry) in kept.iter().enumerate() {
        out[i * 32..i * 32 + 32].copy_from_slice(entry);
    }
    volume.seek(SeekFrom::Start(at))?;
    volume.write_all(&out)?;
    Ok(true)
}

/// Normalizes every `*.nca` directory inside `path` (see `normalize_nca_dir`). Returns how many
/// directories were rewritten. Idempotent.
pub fn normalize_nca_dirs<T: Read + Write + Seek>(volume: &mut T, path: &[&str]) -> Result<usize> {
    let g = geometry(volume)?;
    let mut cluster = 0u32;
    for part in path {
        let found = read_directory(volume, &g, cluster)?
            .into_iter()
            .find(|r| r.attributes & 0x10 != 0 && r.name.eq_ignore_ascii_case(part))
            .ok_or_else(|| anyhow!("directory {part} not found"))?;
        cluster = found.first_cluster;
    }
    let mut changed = 0;
    for record in read_directory(volume, &g, cluster)? {
        if record.attributes & 0x10 != 0
            && record.name.to_ascii_lowercase().ends_with(".nca")
            && normalize_nca_dir(volume, &g, record.first_cluster)?
        {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Sets the archive attribute on every directory named `*.nca` inside `path` (for example
/// `["Contents", "registered"]`). Returns how many entries were changed.
pub fn set_archive_on_nca_dirs<T: Read + Write + Seek>(
    volume: &mut T,
    path: &[&str],
) -> Result<usize> {
    // Make the folders the way the console writes them (no long-name entries, archive-bit part
    // files) before the folder attribute is set: every install path calls this.
    normalize_nca_dirs(volume, path)?;
    let g = geometry(volume)?;
    let mut cluster = 0u32;
    for part in path {
        let found = read_directory(volume, &g, cluster)?
            .into_iter()
            .find(|r| r.attributes & 0x10 != 0 && r.name.eq_ignore_ascii_case(part))
            .ok_or_else(|| anyhow!("directory {part} not found"))?;
        cluster = found.first_cluster;
    }
    let mut changed = 0;
    for record in read_directory(volume, &g, cluster)? {
        let is_nca = record.name.to_ascii_lowercase().ends_with(".nca");
        if is_nca && record.attributes & 0x10 != 0 && record.attributes & 0x20 == 0 {
            volume.seek(SeekFrom::Start(record.entry_offset + 11))?;
            volume.write_all(&[record.attributes | 0x20])?;
            changed += 1;
        }
    }
    volume.flush()?;
    Ok(changed)
}

/// Lists (name, attribute byte) of the entries of a directory; used to check real images.
pub fn list_attributes<T: Read + Seek>(volume: &mut T, path: &[&str]) -> Result<Vec<(String, u8)>> {
    let g = geometry(volume)?;
    let mut cluster = 0u32;
    for part in path {
        let found = read_directory(volume, &g, cluster)?
            .into_iter()
            .find(|r| r.attributes & 0x10 != 0 && r.name.eq_ignore_ascii_case(part))
            .ok_or_else(|| anyhow!("directory {part} not found"))?;
        cluster = found.first_cluster;
    }
    Ok(read_directory(volume, &g, cluster)?
        .into_iter()
        .map(|r| (r.name, r.attributes))
        .collect())
}

/// One directory entry as stored on the volume, for diagnostics.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RawEntry {
    pub name: String,
    pub short_name: String,
    pub attributes: u8,
    /// Byte 12 of the short entry (case flags).
    pub case_flags: u8,
    pub created: String,
    pub accessed: String,
    pub modified: String,
    pub first_cluster: u32,
    pub size: u32,
    pub lfn_entries: usize,
}

fn fat_time(time: u16, date: u16) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        1980 + (date >> 9),
        (date >> 5) & 0xf,
        date & 0x1f,
        time >> 11,
        (time >> 5) & 0x3f,
        (time & 0x1f) * 2
    )
}

/// Lists the entries of a directory with their raw FAT fields (short name, case flags, timestamps,
/// first cluster, size, number of long-name entries). Read-only; for comparing how different tools
/// write the same kind of directory entry.
pub fn dump_directory<T: Read + Seek>(volume: &mut T, path: &[&str]) -> Result<Vec<RawEntry>> {
    let g = geometry(volume)?;
    let mut cluster = 0u32;
    for part in path {
        let found = read_directory(volume, &g, cluster)?
            .into_iter()
            .find(|r| r.attributes & 0x10 != 0 && r.name.eq_ignore_ascii_case(part))
            .ok_or_else(|| anyhow!("directory {part} not found"))?;
        cluster = found.first_cluster;
    }
    let le16 = |e: &[u8; 32], at: usize| u16::from_le_bytes([e[at], e[at + 1]]);
    Ok(read_directory(volume, &g, cluster)?
        .into_iter()
        .map(|r| RawEntry {
            short_name: String::from_utf8_lossy(&r.raw[..11]).to_string(),
            case_flags: r.raw[12],
            created: fat_time(le16(&r.raw, 14), le16(&r.raw, 16)),
            accessed: fat_time(0, le16(&r.raw, 18)),
            modified: fat_time(le16(&r.raw, 22), le16(&r.raw, 24)),
            size: u32::from_le_bytes(r.raw[28..32].try_into().unwrap_or([0; 4])),
            name: r.name,
            attributes: r.attributes,
            first_cluster: r.first_cluster,
            lfn_entries: r.lfn_entries,
        })
        .collect())
}

/// Every raw 32-byte entry of a directory's first cluster chain up to the end marker (long-name
/// entries and deleted entries included), as hex, for diagnostics.
pub fn dump_directory_hex<T: Read + Seek>(volume: &mut T, path: &[&str]) -> Result<Vec<String>> {
    let g = geometry(volume)?;
    let mut cluster = 0u32;
    for part in path {
        let found = read_directory(volume, &g, cluster)?
            .into_iter()
            .find(|r| r.attributes & 0x10 != 0 && r.name.eq_ignore_ascii_case(part))
            .ok_or_else(|| anyhow!("directory {part} not found"))?;
        cluster = found.first_cluster;
    }
    let cluster_bytes = g.bytes_per_sector * g.sectors_per_cluster;
    let mut out = Vec::new();
    let mut current = Some(if cluster == 0 {
        g.root_cluster
    } else {
        cluster
    });
    while let Some(c) = current {
        let mut data = vec![0u8; cluster_bytes as usize];
        volume.seek(SeekFrom::Start(
            g.data_start + u64::from(c - 2) * cluster_bytes,
        ))?;
        volume.read_exact(&mut data)?;
        for entry in data.chunks(32) {
            let hex: String = entry.iter().map(|b| format!("{b:02x}")).collect();
            out.push(hex);
            if entry[0] == 0 {
                return Ok(out);
            }
        }
        current = next_cluster(volume, &g, c)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn volume_with_nca_dirs() -> Cursor<Vec<u8>> {
        let mut disk = Cursor::new(vec![0u8; 40 * 1024 * 1024]);
        fatfs::format_volume(
            &mut disk,
            fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32),
        )
        .unwrap();
        {
            let fs = fatfs::FileSystem::new(&mut disk, fatfs::FsOptions::new()).unwrap();
            {
                let contents = fs.root_dir().create_dir("Contents").unwrap();
                let registered = contents.create_dir("registered").unwrap();
                for name in ["00e7f53ae3ee4d6fd915b1ae26fbd1be.nca", "0155.nca", "notes"] {
                    let dir = registered.create_dir(name).unwrap();
                    dir.create_file("00").unwrap().write_all(b"data").unwrap();
                }
                registered
                    .create_file("plain.nca")
                    .unwrap()
                    .write_all(b"x")
                    .unwrap();
            }
            fs.unmount().unwrap();
        }
        disk
    }

    #[test]
    fn the_archive_bit_is_set_on_nca_directories_only() {
        let mut disk = volume_with_nca_dirs();
        let changed = set_archive_on_nca_dirs(&mut disk, &["Contents", "registered"]).unwrap();
        assert_eq!(
            changed, 2,
            "the two *.nca directories, not the plain file or 'notes'"
        );
        let after = list_attributes(&mut disk, &["Contents", "registered"]).unwrap();
        let attribute = |name: &str| after.iter().find(|(n, _)| n == name).map(|(_, a)| *a);
        assert_eq!(
            attribute("00e7f53ae3ee4d6fd915b1ae26fbd1be.nca"),
            Some(0x30)
        );
        assert_eq!(attribute("0155.nca"), Some(0x30));
        assert_eq!(attribute("notes"), Some(0x10));
        assert_eq!(
            attribute("plain.nca"),
            Some(0),
            "plain files are left alone"
        );
        // The library can still read the volume and sees the attribute.
        disk.set_position(0);
        {
            let fs = fatfs::FileSystem::new(&mut disk, fatfs::FsOptions::new()).unwrap();
            let seen = {
                let dir = fs.root_dir().open_dir("Contents/registered").unwrap();
                dir.iter()
                    .map(|e| e.unwrap())
                    .find(|e| e.file_name() == "0155.nca")
                    .map(|e| {
                        (
                            e.is_dir(),
                            e.attributes().contains(fatfs::FileAttributes::ARCHIVE),
                        )
                    })
            };
            assert_eq!(seen, Some((true, true)));
        }
        // Running it again changes nothing.
        assert_eq!(
            set_archive_on_nca_dirs(&mut disk, &["Contents", "registered"]).unwrap(),
            0
        );
    }

    #[test]
    fn nca_folders_are_rewritten_like_the_console_writes_them() {
        let mut disk = volume_with_nca_dirs();
        // The FAT library writes long-name entries for the dot entries and part files.
        let before =
            dump_directory_hex(&mut disk, &["Contents", "registered", "0155.nca"]).unwrap();
        let lfn_before = before
            .iter()
            .filter(|l| l.get(22..24) == Some("0f"))
            .count();
        let changed = normalize_nca_dirs(&mut disk, &["Contents", "registered"]).unwrap();
        assert!(
            changed >= 1 || lfn_before == 0,
            "folders with long-name entries are rewritten"
        );
        let after = dump_directory_hex(&mut disk, &["Contents", "registered", "0155.nca"]).unwrap();
        assert!(
            after.iter().all(|l| l.get(22..24) != Some("0f")),
            "no long-name entries are left: {after:?}"
        );
        let entries = dump_directory(&mut disk, &["Contents", "registered", "0155.nca"]).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec![".", "..", "00"]);
        assert_eq!(
            entries[2].attributes, 0x20,
            "the part file has the archive bit"
        );
        assert_eq!(entries[2].size, 4);
        // The result is a valid volume whose file content is intact, and a second pass is a no-op.
        assert_eq!(
            normalize_nca_dirs(&mut disk, &["Contents", "registered"]).unwrap(),
            0
        );
        disk.seek(SeekFrom::Start(0)).unwrap();
        let fs = fatfs::FileSystem::new(&mut disk, fatfs::FsOptions::new()).unwrap();
        let mut text = String::new();
        fs.root_dir()
            .open_file("Contents/registered/0155.nca/00")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "data");
    }
}
