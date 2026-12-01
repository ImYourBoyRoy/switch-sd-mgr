// ./src-tauri/src/core/ncmdb.rs
//! Content meta database (`/save/8000000000000120`) records, generated from a firmware package.
//! Operational Notes: read-only. Every firmware update replaces records of this database; this
//! module rebuilds them from the `*.cnmt.nca` files of an unpacked firmware so a generated set can be
//! compared with what a real install wrote. The database payload is an `IMKV` list of
//! `IMEN` entries (key, value). A value is the CNMT body with the content hashes removed and the
//! meta NCA itself added as the first content record.
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// One content (NCA) a title consists of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentRecord {
    pub id: [u8; 16],
    pub size: u64,
    pub content_type: u8,
    pub id_offset: u8,
}

#[derive(Debug, Clone)]
pub struct Cnmt {
    pub title_id: u64,
    pub version: u32,
    pub meta_type: u8,
    pub attributes: u8,
    pub extended_header: Vec<u8>,
    pub contents: Vec<ContentRecord>,
    /// Raw 16-byte ContentMetaInfo records (used by system update titles).
    pub meta_infos: Vec<[u8; 16]>,
    /// Extended data that follows the meta infos (system updates: its size is the first u32 of
    /// the extended header; patches: the u32 at offset 12 of the extended header).
    pub extended_data: Vec<u8>,
}

pub fn parse_cnmt(data: &[u8]) -> Result<Cnmt> {
    if data.len() < 0x20 {
        bail!("CNMT is too short");
    }
    let le16 = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]) as usize;
    let title_id = u64::from_le_bytes(data[0..8].try_into()?);
    let version = u32::from_le_bytes(data[8..12].try_into()?);
    let meta_type = data[12];
    let ext_size = le16(0x0E);
    let content_count = le16(0x10);
    let meta_count = le16(0x12);
    let attributes = data[0x14];
    let mut at = 0x20;
    let end_of = |from: usize, len: usize| -> Result<usize> {
        if from + len > data.len() {
            bail!("CNMT is truncated");
        }
        Ok(from + len)
    };
    let extended_header = data[at..end_of(at, ext_size)?].to_vec();
    at += ext_size;
    let mut contents = Vec::new();
    for _ in 0..content_count {
        let end = end_of(at, 0x38)?;
        let record = &data[at..end];
        let mut size = [0u8; 8];
        size[..6].copy_from_slice(&record[0x30..0x36]);
        contents.push(ContentRecord {
            id: record[0x20..0x30].try_into()?,
            size: u64::from_le_bytes(size),
            content_type: record[0x36],
            id_offset: record[0x37],
        });
        at = end;
    }
    let mut meta_infos = Vec::new();
    for _ in 0..meta_count {
        let end = end_of(at, 0x10)?;
        meta_infos.push(data[at..end].try_into()?);
        at = end;
    }
    // Extended data follows the meta infos. Its size is the first u32 of a system update's extended
    // header and the u32 at offset 12 of a patch's (PatchMetaExtendedHeader: application id,
    // required system version, extended data size, reserved): the console keeps a patch's extended
    // data (patch histories, deltas) after the content infos in its database value.
    let mut extended_data = Vec::new();
    let extended_size = match meta_type {
        0x03 if extended_header.len() >= 4 => {
            Some(u32::from_le_bytes(extended_header[..4].try_into()?) as usize)
        }
        0x81 if extended_header.len() >= 16 => {
            Some(u32::from_le_bytes(extended_header[12..16].try_into()?) as usize)
        }
        _ => None,
    };
    if let Some(size) = extended_size {
        extended_data = data[at..end_of(at, size)?].to_vec();
    }
    Ok(Cnmt {
        title_id,
        version,
        meta_type,
        attributes,
        extended_header,
        contents,
        meta_infos,
        extended_data,
    })
}

/// Database key: title id, version, meta type, install type (0 = full), padding.
pub fn db_key(cnmt: &Cnmt) -> Vec<u8> {
    let mut key = Vec::with_capacity(16);
    key.extend_from_slice(&cnmt.title_id.to_le_bytes());
    key.extend_from_slice(&cnmt.version.to_le_bytes());
    key.push(cnmt.meta_type);
    key.extend_from_slice(&[0, 0, 0]);
    key
}

fn push_content(out: &mut Vec<u8>, record: &ContentRecord) {
    out.extend_from_slice(&record.id);
    out.extend_from_slice(&record.size.to_le_bytes()[..6]);
    out.push(record.content_type);
    out.push(record.id_offset);
}

/// Database value for a title. `meta_nca` is the meta NCA that carried the CNMT.
pub fn db_value(cnmt: &Cnmt, meta_nca: &ContentRecord) -> Vec<u8> {
    let mut value = Vec::new();
    value.extend_from_slice(&(cnmt.extended_header.len() as u16).to_le_bytes());
    value.extend_from_slice(&((cnmt.contents.len() + 1) as u16).to_le_bytes());
    value.extend_from_slice(&(cnmt.meta_infos.len() as u16).to_le_bytes());
    value.push(cnmt.attributes);
    value.push(0);
    value.extend_from_slice(&cnmt.extended_header);
    push_content(&mut value, meta_nca);
    for record in &cnmt.contents {
        push_content(&mut value, record);
    }
    for info in &cnmt.meta_infos {
        value.extend_from_slice(info);
    }
    value.extend_from_slice(&cnmt.extended_data);
    value
}

/// Sort order of a record: title id, version, meta type.
type DbOrder = (u64, u32, u8);

/// Generates the database entries for every `*.cnmt.nca` of an unpacked firmware folder.
/// Keys are ordered numerically (title id, then version), as the real database stores them.
pub fn generate_from_folder(
    dir: &std::path::Path,
    keys: &super::nand::Keys,
) -> Result<BTreeMap<Vec<u8>, Vec<u8>>> {
    let mut sorted: Vec<(DbOrder, Vec<u8>, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let Some(stem) = name.strip_suffix(".cnmt.nca") else {
            continue;
        };
        let id_bytes = hex::decode(stem)?;
        let id: [u8; 16] = id_bytes
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("{name} is not a content id"))?;
        let mut file = std::fs::File::open(&path)?;
        let size = file.metadata()?.len();
        let Some(raw) = super::nand::read_cnmt(&mut file, keys)? else {
            continue;
        };
        let cnmt = parse_cnmt(&raw)?;
        let meta = ContentRecord {
            id,
            size,
            content_type: 0,
            id_offset: 0,
        };
        sorted.push((
            (cnmt.title_id, cnmt.version, cnmt.meta_type),
            db_key(&cnmt),
            db_value(&cnmt, &meta),
        ));
    }
    sorted.sort_by_key(|(order, _, _)| *order);
    // The map is keyed by raw bytes; callers needing stored order use `ordered`.
    Ok(sorted.into_iter().map(|(_, k, v)| (k, v)).collect())
}

/// Numeric sort order of a database key: title id, then version.
pub fn key_order(key: &[u8]) -> (u64, u32) {
    (
        u64::from_le_bytes(key[..8].try_into().unwrap_or_default()),
        u32::from_le_bytes(key[8..12].try_into().unwrap_or_default()),
    )
}

/// New database content after installing a firmware: every old entry whose title id is not in
/// the package is kept, every package entry is added; the result is in stored (numeric) order.
pub fn merge_entries(
    old: &[(Vec<u8>, Vec<u8>)],
    generated: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    let titles: std::collections::HashSet<&[u8]> = generated.keys().map(|key| &key[..8]).collect();
    let mut merged: Vec<(Vec<u8>, Vec<u8>)> = old
        .iter()
        .filter(|(key, _)| !titles.contains(&key[..8]))
        .cloned()
        .collect();
    merged.extend(generated.iter().map(|(k, v)| (k.clone(), v.clone())));
    merged.sort_by_key(|(key, _)| key_order(key));
    merged
}

/// Serialises entries exactly in the given order.
pub fn build_imkv_ordered(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"IMKV");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (key, value) in entries {
        out.extend_from_slice(b"IMEN");
        out.extend_from_slice(&(key.len() as u32).to_le_bytes());
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(key);
        out.extend_from_slice(value);
    }
    out
}

/// Content ids (NCAs) a database value refers to.
pub fn content_ids(value: &[u8]) -> Vec<[u8; 16]> {
    if value.len() < 8 {
        return Vec::new();
    }
    let extended = u16::from_le_bytes([value[0], value[1]]) as usize;
    let count = u16::from_le_bytes([value[2], value[3]]) as usize;
    (0..count)
        .filter_map(|i| {
            let at = 8 + extended + i * 24;
            value.get(at..at + 16)?.try_into().ok()
        })
        .collect()
}

/// The content records (id, size, type) a database value refers to, in stored order (the meta NCA first).
pub fn content_records(value: &[u8]) -> Vec<ContentRecord> {
    if value.len() < 8 {
        return Vec::new();
    }
    let extended = u16::from_le_bytes([value[0], value[1]]) as usize;
    let count = u16::from_le_bytes([value[2], value[3]]) as usize;
    (0..count)
        .filter_map(|i| {
            let at = 8 + extended + i * 24;
            let raw = value.get(at..at + 24)?;
            let mut size = [0u8; 8];
            size[..6].copy_from_slice(&raw[16..22]);
            Some(ContentRecord {
                id: raw[..16].try_into().ok()?,
                size: u64::from_le_bytes(size),
                content_type: raw[22],
                id_offset: raw[23],
            })
        })
        .collect()
}

/// Parses an `IMKV` block into its entries, in stored order.
pub fn parse_imkv(block: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    if block.len() < 12 || &block[..4] != b"IMKV" {
        bail!("Not an IMKV block");
    }
    let count = u32::from_le_bytes(block[8..12].try_into()?) as usize;
    let mut at = 12;
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        if block
            .get(at..at + 12)
            .is_none_or(|head| &head[..4] != b"IMEN")
        {
            bail!("IMEN entry {index} not found at {at:#x}");
        }
        let key_size = u32::from_le_bytes(block[at + 4..at + 8].try_into()?) as usize;
        let value_size = u32::from_le_bytes(block[at + 8..at + 12].try_into()?) as usize;
        at += 12;
        let Some(body) = block.get(at..at + key_size + value_size) else {
            bail!("IMEN entry {index} is truncated");
        };
        out.push((body[..key_size].to_vec(), body[key_size..].to_vec()));
        at += key_size + value_size;
    }
    Ok(out)
}

/// Serialises entries (key order as given by the map's numeric key order).
pub fn build_imkv(entries: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"IMKV");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (key, value) in entries {
        out.extend_from_slice(b"IMEN");
        out.extend_from_slice(&(key.len() as u32).to_le_bytes());
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(key);
        out.extend_from_slice(value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cnmt_bytes() -> Vec<u8> {
        let mut data = vec![0u8; 0x20];
        data[0..8].copy_from_slice(&0x0100000000000006u64.to_le_bytes());
        data[8..12].copy_from_slice(&0x5c500280u32.to_le_bytes());
        data[12] = 1;
        data[0x10] = 1; // one content
        let mut record = vec![0u8; 0x38];
        record[0x20..0x30].copy_from_slice(&[7u8; 16]);
        record[0x30..0x33].copy_from_slice(&[0x00, 0x56, 0x08]);
        record[0x36] = 1;
        data.extend_from_slice(&record);
        data
    }

    #[test]
    fn a_value_is_the_cnmt_body_without_hashes_plus_the_meta_nca() {
        let cnmt = parse_cnmt(&cnmt_bytes()).unwrap();
        let meta = ContentRecord {
            id: [9u8; 16],
            size: 0xe00,
            content_type: 0,
            id_offset: 0,
        };
        let value = db_value(&cnmt, &meta);
        assert_eq!(value.len(), 8 + 2 * 24);
        assert_eq!(&value[..8], &[0, 0, 2, 0, 0, 0, 0, 0]);
        assert_eq!(&value[8..24], &[9u8; 16]);
        assert_eq!(&value[32..48], &[7u8; 16]);
        assert_eq!(db_key(&cnmt).len(), 16);
    }

    #[test]
    fn imkv_blocks_round_trip() {
        let mut entries = BTreeMap::new();
        entries.insert(vec![1u8; 16], vec![2u8; 56]);
        entries.insert(vec![3u8; 16], vec![4u8; 32]);
        let block = build_imkv(&entries);
        let parsed = parse_imkv(&block).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[1].1, vec![4u8; 32]);
        assert!(parse_imkv(&block[..block.len() - 3]).is_err());
    }

    #[test]
    fn merging_replaces_package_titles_keeps_others_and_orders_numerically() {
        let key = |title: u64, version: u32| {
            let mut k = title.to_le_bytes().to_vec();
            k.extend_from_slice(&version.to_le_bytes());
            k.extend_from_slice(&[1, 0, 0, 0]);
            k
        };
        let old = vec![
            (key(2, 1), vec![1u8; 8]),
            (key(300, 1), vec![2u8; 8]),
            (key(5, 1), vec![3u8; 8]),
        ];
        let mut generated = BTreeMap::new();
        generated.insert(key(5, 2), vec![9u8; 8]);
        generated.insert(key(256, 1), vec![8u8; 8]);
        let merged = merge_entries(&old, &generated);
        let titles: Vec<u64> = merged.iter().map(|(k, _)| key_order(k).0).collect();
        assert_eq!(
            titles,
            vec![2, 5, 256, 300],
            "numeric, not byte-wise, order"
        );
        assert_eq!(
            merged[1].1,
            vec![9u8; 8],
            "the package entry replaced the old one"
        );
        assert_eq!(parse_imkv(&build_imkv_ordered(&merged)).unwrap().len(), 4);
    }

    #[test]
    fn content_ids_follow_the_extended_header() {
        let mut value = vec![4, 0, 2, 0, 0, 0, 0, 0, 0xaa, 0xbb, 0xcc, 0xdd];
        for id in [1u8, 2u8] {
            value.extend_from_slice(&[id; 16]);
            value.extend_from_slice(&[0u8; 8]);
        }
        let ids = content_ids(&value);
        assert_eq!(ids, vec![[1u8; 16], [2u8; 16]]);
    }

    #[test]
    fn truncated_cnmt_is_rejected() {
        let mut data = cnmt_bytes();
        data.truncate(0x30);
        assert!(parse_cnmt(&data).is_err());
    }

    /// A synthetic patch CNMT: 0x20-byte header, 24-byte extended header (application id, required
    /// system version, extended data size, reserved), one content record and the extended data.
    fn patch_cnmt(extended: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; 0x20];
        out[0..8].copy_from_slice(&0x01005d100807a800u64.to_le_bytes());
        out[8..12].copy_from_slice(&65536u32.to_le_bytes());
        out[12] = 0x81;
        out[0x0e..0x10].copy_from_slice(&24u16.to_le_bytes());
        out[0x10..0x12].copy_from_slice(&1u16.to_le_bytes());
        let mut ext = vec![0u8; 24];
        ext[..8].copy_from_slice(&0x01005d100807a000u64.to_le_bytes());
        ext[8..12].copy_from_slice(&0x14100000u32.to_le_bytes());
        ext[12..16].copy_from_slice(&(extended.len() as u32).to_le_bytes());
        out.extend_from_slice(&ext);
        let mut record = vec![0u8; 0x38];
        record[0x20..0x30].copy_from_slice(&[0xAB; 16]);
        record[0x30..0x36].copy_from_slice(&123456u64.to_le_bytes()[..6]);
        record[0x36] = 1;
        out.extend_from_slice(&record);
        out.extend_from_slice(extended);
        out.extend_from_slice(&[0u8; 32]); // the digest that ends a real CNMT
        out
    }

    #[test]
    fn a_patchs_extended_data_is_parsed_and_stored_after_the_content_infos() {
        let extended: Vec<u8> = (0..180u32).map(|i| (i * 3 % 251) as u8).collect();
        let cnmt = parse_cnmt(&patch_cnmt(&extended)).unwrap();
        assert_eq!(
            cnmt.extended_data, extended,
            "180 bytes of patch extended data"
        );
        let meta = ContentRecord {
            id: [0xCD; 16],
            size: 3584,
            content_type: 0,
            id_offset: 0,
        };
        let value = db_value(&cnmt, &meta);
        // Header 8, extended header 24, two content infos (the meta NCA and the data NCA), then the data.
        assert_eq!(value.len(), 8 + 24 + 2 * 24 + 180);
        assert_eq!(&value[value.len() - 180..], extended.as_slice());
        assert_eq!(u16::from_le_bytes([value[0], value[1]]), 24);
        assert_eq!(
            u32::from_le_bytes(value[8 + 12..8 + 16].try_into().unwrap()),
            180,
            "the extended-data size stays in the extended header"
        );
        // A patch without extended data stays as before, and a truncated one is refused.
        assert!(
            parse_cnmt(&patch_cnmt(&[]))
                .unwrap()
                .extended_data
                .is_empty()
        );
        let mut cut = patch_cnmt(&extended);
        cut.truncate(cut.len() - 32 - 100);
        assert!(parse_cnmt(&cut).is_err());
    }
}
