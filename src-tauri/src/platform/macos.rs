// ./src-tauri/src/platform/macos.rs
//! macOS disk enumeration through `diskutil ... -plist` (a system tool, always present), with a small
//! hand-written XML property-list parser so no extra crate is needed.
//! Operational Notes: the parsing and mapping are pure functions fed with the text `diskutil` prints, so
//! they are unit-tested on every host from recorded samples; only `enumerate()`/`prepare_for_write()`
//! run `diskutil` and are compiled for macOS alone. Disks are addressed by their RAW nodes
//! (`/dev/rdisk4`, `/dev/rdisk4s2`), which want sector-aligned I/O (see `rawio::AlignedReader`).
//! Status: written against Apple's documented `diskutil` plist keys and the samples in the tests; it
//! has not been run on a Mac from this project (see docs/TOOLKIT_ROADMAP.md, "Platform verification").
use super::{DiskInfo, PartInfo};
use std::collections::BTreeMap;

/// The plist value kinds `diskutil` emits.
#[derive(Debug, Clone, PartialEq)]
pub enum Plist {
    Dict(BTreeMap<String, Plist>),
    Array(Vec<Plist>),
    Str(String),
    Int(i64),
    Bool(bool),
    Real(f64),
}

impl Plist {
    pub fn get(&self, key: &str) -> Option<&Plist> {
        match self {
            Plist::Dict(d) => d.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Plist::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Plist::Int(i) if *i >= 0 => Some(*i as u64),
            Plist::Real(r) if *r >= 0.0 => Some(*r as u64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Plist::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Plist]> {
        match self {
            Plist::Array(a) => Some(a),
            _ => None,
        }
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

struct Parser<'a> {
    rest: &'a str,
}

impl<'a> Parser<'a> {
    /// The next tag, with the text that preceded it: `(text, tag)`; tag is the content between `<` and `>`.
    fn next_tag(&mut self) -> Option<(&'a str, &'a str)> {
        loop {
            let start = self.rest.find('<')?;
            let text = &self.rest[..start];
            let end = self.rest[start..].find('>')? + start;
            let tag = &self.rest[start + 1..end];
            self.rest = &self.rest[end + 1..];
            // Skip the XML declaration, DOCTYPE and comments.
            if tag.starts_with('?') || tag.starts_with('!') {
                continue;
            }
            return Some((text, tag));
        }
    }

    fn value(&mut self, tag: &str) -> Result<Plist, String> {
        let name = tag.trim_end_matches('/').trim();
        let selfclosed = tag.ends_with('/');
        match name {
            "true" => Ok(Plist::Bool(true)),
            "false" => Ok(Plist::Bool(false)),
            "dict" if selfclosed => Ok(Plist::Dict(BTreeMap::new())),
            "array" if selfclosed => Ok(Plist::Array(Vec::new())),
            "string" | "data" | "date" if selfclosed => Ok(Plist::Str(String::new())),
            "dict" => {
                let mut map = BTreeMap::new();
                loop {
                    let (_, t) = self.next_tag().ok_or("unterminated dict")?;
                    if t == "/dict" {
                        return Ok(Plist::Dict(map));
                    }
                    if t != "key" {
                        return Err(format!("expected <key>, found <{t}>"));
                    }
                    let (key, close) = self.next_tag().ok_or("unterminated key")?;
                    if close != "/key" {
                        return Err("malformed key".into());
                    }
                    let key = unescape(key);
                    let (_, vt) = self.next_tag().ok_or("missing value")?;
                    map.insert(key, self.value(vt)?);
                }
            }
            "array" => {
                let mut items = Vec::new();
                loop {
                    let (_, t) = self.next_tag().ok_or("unterminated array")?;
                    if t == "/array" {
                        return Ok(Plist::Array(items));
                    }
                    items.push(self.value(t)?);
                }
            }
            "string" | "data" | "date" | "integer" | "real" => {
                let (text, close) = self.next_tag().ok_or("unterminated scalar")?;
                if close.trim_start_matches('/') != name {
                    return Err(format!("expected </{name}>, found <{close}>"));
                }
                let text = unescape(text);
                Ok(match name {
                    "integer" => Plist::Int(text.trim().parse().map_err(|_| "bad integer")?),
                    "real" => Plist::Real(text.trim().parse().map_err(|_| "bad real")?),
                    _ => Plist::Str(text),
                })
            }
            other => Err(format!("unsupported plist element <{other}>")),
        }
    }
}

/// Parses an XML property list.
pub fn parse_plist(xml: &str) -> Result<Plist, String> {
    let mut parser = Parser { rest: xml };
    loop {
        let (_, tag) = parser.next_tag().ok_or("no plist content")?;
        if tag.starts_with("plist") {
            continue;
        }
        return parser.value(tag);
    }
}

/// MBR partition type from the `Content` string `diskutil` prints: a hex type for kinds it has no name
/// for (`0xE0`), or one of the common names.
pub fn mbr_type_from_content(content: &str) -> Option<u8> {
    let c = content.trim();
    if let Some(hex) = c.strip_prefix("0x").or_else(|| c.strip_prefix("0X")) {
        return u8::from_str_radix(hex, 16).ok();
    }
    match c {
        "Windows_FAT_32" => Some(0x0c),
        "Windows_FAT_16" => Some(0x06),
        "Windows_NTFS" => Some(0x07),
        "Linux" => Some(0x83),
        "DOS_FAT_32" => Some(0x0b),
        _ => None,
    }
}

fn str_of(p: &Plist, key: &str) -> Option<String> {
    p.get(key)
        .and_then(Plist::as_str)
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// Builds the disk list from `diskutil list -plist external physical` output and a lookup of
/// `diskutil info -plist <id>` text for any identifier.
pub fn disks_from_plists(
    list_xml: &str,
    info: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<DiskInfo>, String> {
    let list = parse_plist(list_xml)?;
    let entries = list
        .get("AllDisksAndPartitions")
        .and_then(Plist::as_array)
        .ok_or("diskutil list has no AllDisksAndPartitions")?;
    let info_of = |id: &str| info(id).and_then(|t| parse_plist(&t).ok());
    let mut disks = Vec::new();
    for entry in entries {
        let Some(id) = str_of(entry, "DeviceIdentifier") else {
            continue;
        };
        let disk_info = info_of(&id);
        let usb = disk_info
            .as_ref()
            .and_then(|i| str_of(i, "BusProtocol"))
            .is_some_and(|b| b.eq_ignore_ascii_case("USB"));
        let removable = disk_info
            .as_ref()
            .and_then(|i| {
                i.get("RemovableMediaOrExternalDevice")
                    .and_then(Plist::as_bool)
            })
            .unwrap_or(false);
        let size_bytes = entry
            .get("Size")
            .and_then(Plist::as_u64)
            .or_else(|| disk_info.as_ref().and_then(|i| i.get("Size")?.as_u64()))
            .unwrap_or(0);
        let model = disk_info
            .as_ref()
            .and_then(|i| str_of(i, "MediaName").or_else(|| str_of(i, "IORegistryEntryName")));
        let mut partitions = Vec::new();
        for (n, part) in entry
            .get("Partitions")
            .and_then(Plist::as_array)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let Some(pid) = str_of(part, "DeviceIdentifier") else {
                continue;
            };
            let pinfo = info_of(&pid);
            let get_str = |key: &str| {
                str_of(part, key).or_else(|| pinfo.as_ref().and_then(|i| str_of(i, key)))
            };
            let content = get_str("Content").unwrap_or_default();
            partitions.push(PartInfo {
                path: format!("/dev/r{pid}"),
                index: n as u32 + 1,
                label: get_str("VolumeName"),
                fstype: pinfo
                    .as_ref()
                    .and_then(|i| str_of(i, "FilesystemType"))
                    .or_else(|| (!content.is_empty()).then(|| content.clone())),
                start_bytes: pinfo
                    .as_ref()
                    .and_then(|i| i.get("PartitionMapPartitionOffset")?.as_u64())
                    .unwrap_or(0),
                size_bytes: part
                    .get("Size")
                    .and_then(Plist::as_u64)
                    .or_else(|| pinfo.as_ref().and_then(|i| i.get("Size")?.as_u64()))
                    .unwrap_or(0),
                mbr_type: mbr_type_from_content(&content),
                mounted_at: get_str("MountPoint").into_iter().collect(),
            });
        }
        if partitions.is_empty()
            && let Some(mount) = str_of(entry, "MountPoint")
        {
            partitions.push(PartInfo {
                path: format!("/dev/r{id}"),
                index: 0,
                label: str_of(entry, "VolumeName"),
                fstype: str_of(entry, "Content"),
                start_bytes: 0,
                size_bytes,
                mbr_type: None,
                mounted_at: vec![mount],
            });
        }
        disks.push(DiskInfo {
            path: format!("/dev/r{id}"),
            size_bytes,
            model,
            usb,
            removable,
            partitions,
        });
    }
    Ok(disks)
}

/// Runs `diskutil` and lists the external physical disks. macOS only.
#[cfg(target_os = "macos")]
pub fn enumerate() -> std::io::Result<Vec<DiskInfo>> {
    use std::process::Command;
    let run = |args: &[&str]| -> std::io::Result<String> {
        let out = Command::new("diskutil").args(args).output()?;
        if !out.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let list = run(&["list", "-plist", "external", "physical"])?;
    disks_from_plists(&list, &|id| run(&["info", "-plist", id]).ok()).map_err(std::io::Error::other)
}

/// Unmounts every volume of a disk before it is written (`diskutil unmountDisk`). Best effort: a card
/// with no mounted volume reports success too. `disk_path` is `/dev/rdiskN`.
#[cfg(target_os = "macos")]
pub fn prepare_for_write(disk_path: &str) -> std::io::Result<()> {
    let block = disk_path.replacen("/dev/rdisk", "/dev/disk", 1);
    let status = std::process::Command::new("diskutil")
        .args(["unmountDisk", &block])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("diskutil unmountDisk failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AllDisks</key>
	<array>
		<string>disk4</string>
		<string>disk4s1</string>
		<string>disk4s2</string>
		<string>disk5</string>
	</array>
	<key>AllDisksAndPartitions</key>
	<array>
		<dict>
			<key>Content</key>
			<string>FDisk_partition_scheme</string>
			<key>DeviceIdentifier</key>
			<string>disk4</string>
			<key>Partitions</key>
			<array>
				<dict>
					<key>Content</key>
					<string>Windows_FAT_32</string>
					<key>DeviceIdentifier</key>
					<string>disk4s1</string>
					<key>MountPoint</key>
					<string>/Volumes/SWITCH SD</string>
					<key>Size</key>
					<integer>31200000000</integer>
					<key>VolumeName</key>
					<string>SWITCHTEST</string>
				</dict>
				<dict>
					<key>Content</key>
					<string>0xE0</string>
					<key>DeviceIdentifier</key>
					<string>disk4s2</string>
					<key>Size</key>
					<integer>31300000000</integer>
				</dict>
			</array>
			<key>Size</key>
			<integer>62534975488</integer>
		</dict>
		<dict>
			<key>Content</key>
			<string>Windows_FAT_16</string>
			<key>DeviceIdentifier</key>
			<string>disk5</string>
			<key>MountPoint</key>
			<string>/Volumes/RCMLOADER</string>
			<key>Size</key>
			<integer>2097152</integer>
			<key>VolumeName</key>
			<string>RCM &amp; LOADER</string>
		</dict>
	</array>
	<key>VolumesFromDisks</key>
	<array>
		<string>SWITCHTEST</string>
	</array>
	<key>WholeDisks</key>
	<array>
		<string>disk4</string>
	</array>
</dict>
</plist>"#;

    fn info(id: &str) -> Option<String> {
        let body = match id {
            "disk4" => {
                "<key>BusProtocol</key><string>USB</string><key>RemovableMediaOrExternalDevice</key><true/><key>MediaName</key><string>Card Reader</string><key>Size</key><integer>62534975488</integer>"
            }
            "disk4s1" => {
                "<key>FilesystemType</key><string>msdos</string><key>PartitionMapPartitionOffset</key><integer>4194304</integer><key>VolumeName</key><string>SWITCHTEST</string>"
            }
            "disk4s2" => {
                "<key>PartitionMapPartitionOffset</key><integer>31246368768</integer><key>Content</key><string>0xE0</string>"
            }
            "disk5" => {
                "<key>BusProtocol</key><string>USB</string><key>RemovableMediaOrExternalDevice</key><true/><key>MediaName</key><string>RCMLoader One</string>"
            }
            _ => return None,
        };
        Some(format!(
            "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>{body}</dict></plist>"
        ))
    }

    #[test]
    fn the_plist_parser_reads_nested_dicts_arrays_scalars_and_entities() {
        let p = parse_plist(LIST).unwrap();
        let all = p.get("AllDisks").and_then(Plist::as_array).unwrap();
        assert_eq!(all.len(), 4);
        let disk = &p.get("AllDisksAndPartitions").unwrap().as_array().unwrap()[1];
        assert_eq!(
            disk.get("VolumeName").and_then(Plist::as_str),
            Some("RCM & LOADER")
        );
        assert_eq!(disk.get("Size").and_then(Plist::as_u64), Some(2_097_152));
        let t = parse_plist("<plist><dict><key>a</key><true/><key>b</key><false/><key>c</key><real>1.5</real><key>d</key><array/><key>e</key><string/></dict></plist>").unwrap();
        assert_eq!(t.get("a").and_then(Plist::as_bool), Some(true));
        assert_eq!(t.get("c"), Some(&Plist::Real(1.5)));
        assert_eq!(t.get("d"), Some(&Plist::Array(vec![])));
        assert_eq!(t.get("e").and_then(Plist::as_str), Some(""));
        assert!(parse_plist("<plist><dict><key>a</key></dict>").is_err());
        assert!(parse_plist("not a plist").is_err());
    }

    #[test]
    fn diskutil_output_becomes_disks_partitions_labels_types_and_raw_paths() {
        let disks = disks_from_plists(LIST, &info).unwrap();
        assert_eq!(disks.len(), 2);
        let card = &disks[0];
        assert_eq!(card.path, "/dev/rdisk4");
        assert!(card.usb && card.removable);
        assert_eq!(card.model.as_deref(), Some("Card Reader"));
        assert_eq!(card.size_bytes, 62_534_975_488);
        assert_eq!(card.partitions[0].label.as_deref(), Some("SWITCHTEST"));
        assert_eq!(card.partitions[0].mounted_at, vec!["/Volumes/SWITCH SD"]);
        assert_eq!(card.partitions[0].start_bytes, 4_194_304);
        assert_eq!(card.partitions[0].mbr_type, Some(0x0c));
        assert_eq!(card.partitions[1].path, "/dev/rdisk4s2");
        assert!(card.partitions[1].is_emummc());
        assert_eq!(card.partitions[1].start_bytes, 31_246_368_768);
        // A card with no partition table: the disk entry itself carries the volume.
        let loader = &disks[1];
        assert_eq!(loader.partitions.len(), 1);
        assert_eq!(loader.partitions[0].label.as_deref(), Some("RCM & LOADER"));
        assert_eq!(loader.partitions[0].start_bytes, 0);
    }

    #[test]
    fn content_strings_map_to_mbr_types() {
        assert_eq!(mbr_type_from_content("0xE0"), Some(0xe0));
        assert_eq!(mbr_type_from_content("0xe0"), Some(0xe0));
        assert_eq!(mbr_type_from_content("Windows_FAT_32"), Some(0x0c));
        assert_eq!(mbr_type_from_content("Apple_APFS"), None);
    }

    #[test]
    fn a_missing_info_lookup_degrades_to_a_non_usb_disk_that_the_gates_refuse() {
        let disks = disks_from_plists(LIST, &|_| None).unwrap();
        assert!(!disks[0].usb, "unknown bus is treated as not USB");
        // The partition type still comes from the list output, so the card is recognisable.
        assert!(disks[0].partitions[1].is_emummc());
    }
}
