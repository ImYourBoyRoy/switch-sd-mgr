// ./src-tauri/src/core/cardfacts.rs
//! What a memory card says about itself: classification and versions read from the card's own files (docs/DESIGN_SD_CARE.md section 8).
//! Operational Notes: everything here is read-only and works with no network, no keys and no workspace. A card is
//! classified by what is ON it (never by its label alone). Atmosphere's version comes from the header of
//! `atmosphere/package3` (magic `PK31`; at 0x34 the newest firmware it supports, at 0x38 its release, at
//! 0x3C the first eight hex digits of its git commit, each a little-endian `major<<24 | minor<<16 | micro<<8 | 0`
//! word), Hekate's from the version block of its payload (the magic `ICTC` followed by the three version digits as
//! ASCII, at 0x118 in `bootloader/update.bin` and the root `hekate_ctcaer_*.bin`); a file name is only a hint when
//! no payload carries the block. A damaged, short or unknown file gives "version unknown", never a panic and never a
//! guess. Both layouts were verified on 2026-11-28 against a real card's files (docs/FORMATS.md "Reading the card").
use super::contents;
use super::fwverdict::Hos;
use serde::Serialize;
use std::io::Read;
use std::path::Path;

/// Bytes read from `atmosphere/package3` (the header fields end at 0x40).
pub const PACKAGE3_HEADER_BYTES: usize = 0x40;
/// Bytes read from a Hekate payload (its version block sits at 0x118).
pub const HEKATE_HEADER_BYTES: usize = 0x400;
const HEKATE_BLOCK_OFFSET: usize = 0x118;

// ---------------------------------------------------------------------------------------------
// package3 (Atmosphere)

/// What the header of `atmosphere/package3` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Package3Info {
    /// The Atmosphere release (for example 1.12.2).
    pub release: Hos,
    /// The newest firmware this Atmosphere supports.
    pub supports_up_to: Hos,
    /// The first eight hex digits of the git commit it was built from.
    pub git_revision: String,
}

fn hos_word(word: u32) -> Hos {
    Hos(word >> 24, (word >> 16) & 0xff, (word >> 8) & 0xff)
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Reads the version fields of a `package3` header. The error is a stable code: `too_short`,
/// `not_package3` (no `PK31` magic) or `implausible` (the fields do not look like versions).
pub fn parse_package3(bytes: &[u8]) -> Result<Package3Info, &'static str> {
    if bytes.len() < PACKAGE3_HEADER_BYTES {
        return Err("too_short");
    }
    if &bytes[0..4] != b"PK31" {
        return Err("not_package3");
    }
    let supports_up_to = hos_word(le32(bytes, 0x34));
    let release = hos_word(le32(bytes, 0x38));
    let plausible =
        (1..=99).contains(&supports_up_to.0) && release.0 <= 99 && release != Hos(0, 0, 0);
    if !plausible {
        return Err("implausible");
    }
    Ok(Package3Info {
        release,
        supports_up_to,
        git_revision: format!("{:08x}", le32(bytes, 0x3c)),
    })
}

/// Reads the first `limit` bytes of a file (fewer when it is shorter).
fn read_prefix(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut buffer = Vec::with_capacity(limit);
    std::fs::File::open(path)?
        .take(limit as u64)
        .read_to_end(&mut buffer)?;
    Ok(buffer)
}

/// Atmosphere on a card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AtmosphereFacts {
    /// The `atmosphere/` folder exists.
    pub folder: bool,
    /// `atmosphere/package3` exists.
    pub package3: bool,
    pub version: Option<Hos>,
    pub supports_up_to: Option<Hos>,
    pub git_revision: Option<String>,
    /// `package3_header`, or why there is no version: `not_on_card`, `package3_missing`, `package3_unreadable`,
    /// `package3_too_short`, `package3_unknown_layout`.
    pub read_from: &'static str,
}

/// Reads Atmosphere's facts from a mounted card.
pub fn read_atmosphere(root: &Path) -> AtmosphereFacts {
    let folder = root.join("atmosphere").is_dir();
    let path = root.join("atmosphere/package3");
    let package3 = path.is_file();
    let mut facts = AtmosphereFacts {
        folder,
        package3,
        version: None,
        supports_up_to: None,
        git_revision: None,
        read_from: if folder {
            "package3_missing"
        } else {
            "not_on_card"
        },
    };
    if !package3 {
        return facts;
    }
    match read_prefix(&path, PACKAGE3_HEADER_BYTES) {
        Err(_) => facts.read_from = "package3_unreadable",
        Ok(bytes) => match parse_package3(&bytes) {
            Ok(info) => {
                facts.version = Some(info.release);
                facts.supports_up_to = Some(info.supports_up_to);
                facts.git_revision = Some(info.git_revision);
                facts.read_from = "package3_header";
            }
            Err("too_short") => facts.read_from = "package3_too_short",
            Err(_) => facts.read_from = "package3_unknown_layout",
        },
    }
    facts
}

// ---------------------------------------------------------------------------------------------
// Hekate

/// The version block of a Hekate payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HekateInfo {
    pub version: Hos,
    /// Where the block was found (0x118 in every payload seen so far).
    pub offset: usize,
}

fn version_digit(byte: u8) -> Option<u32> {
    (b'0'..=b'0' + 35)
        .contains(&byte)
        .then(|| u32::from(byte - b'0'))
}

fn block_at(bytes: &[u8], at: usize) -> Option<Hos> {
    let block = bytes.get(at..at + 8)?;
    if &block[0..4] != b"ICTC" {
        return None;
    }
    Some(Hos(
        version_digit(block[4])?,
        version_digit(block[5])?,
        version_digit(block[6])?,
    ))
}

/// Finds the version block of a Hekate payload: at 0x118, else (other builds) anywhere in the first 1 KiB.
pub fn parse_hekate_payload(bytes: &[u8]) -> Option<HekateInfo> {
    if let Some(version) = block_at(bytes, HEKATE_BLOCK_OFFSET) {
        return Some(HekateInfo {
            version,
            offset: HEKATE_BLOCK_OFFSET,
        });
    }
    let end = bytes.len().min(HEKATE_HEADER_BYTES);
    (0x80..end.saturating_sub(8)).find_map(|at| {
        block_at(bytes, at).map(|version| HekateInfo {
            version,
            offset: at,
        })
    })
}

/// The version in a name like `hekate_ctcaer_6.5.5.bin` (a hint only).
pub fn hekate_version_from_name(name: &str) -> Option<Hos> {
    let lower = name.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("hekate_ctcaer_")?
        .strip_suffix(".bin")?
        .to_string();
    let first = inner.split(['_', '-']).next()?;
    Hos::parse(first)
}

/// Where Nyx (Hekate's menu program) keeps its version: four ASCII bytes, `major`, `minor`, `hotfix` and a release byte, at 0x9C of
/// `bootloader/sys/nyx.bin` (`NYX_VER_OFF` in Hekate's `bootloader/main.c`; Hekate compares the first three digits with the Nyx it
/// expects and prints "Old Nyx GUI found!" when the file is older).
pub const NYX_VERSION_OFFSET: usize = 0x9C;
/// Bytes read from `nyx.bin` to find its version.
pub const NYX_HEADER_BYTES: usize = 0x100;

/// The Nyx version stamped in the head of a `nyx.bin`: three ASCII digits at 0x9C. None when the bytes are too short or not digits.
pub fn parse_nyx_version(bytes: &[u8]) -> Option<Hos> {
    let at = bytes.get(NYX_VERSION_OFFSET..NYX_VERSION_OFFSET + 4)?;
    Some(Hos(
        version_digit(at[0])?,
        version_digit(at[1])?,
        version_digit(at[2])?,
    ))
}

/// One Hekate payload file on the card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HekatePayload {
    /// Path below the card root, with `/`.
    pub path: String,
    pub size_bytes: u64,
    /// The version from the payload's own block.
    pub version: Option<Hos>,
    /// `start_up` (`bootloader/update.bin`, the copy Hekate starts itself from), `restart` (`atmosphere/reboot_payload.bin`, the copy
    /// Atmosphere restarts into; listed only when it is a Hekate payload) or `extra` (a `hekate_ctcaer_*.bin` in the card's main folder).
    pub role: &'static str,
}

/// Hekate on a card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HekateFacts {
    /// The `bootloader/` folder exists.
    pub folder: bool,
    /// A Hekate payload or its core files are on the card.
    pub present: bool,
    pub version: Option<Hos>,
    /// `payload_header`, `file_name` (a hint: no payload carried the block), `not_on_card`, `unreadable` or `unknown_layout`.
    pub read_from: &'static str,
    /// The file the version was read from.
    pub payload: Option<String>,
    /// Every payload considered: `bootloader/update.bin` and the root `hekate_ctcaer_*.bin`.
    pub payloads: Vec<HekatePayload>,
    pub update_bin: bool,
    pub nyx_bin: bool,
    /// The Nyx version stamped in `bootloader/sys/nyx.bin` (None when the file is missing or carries no readable stamp).
    pub nyx_version: Option<Hos>,
    /// More than one version of Hekate sits on the card (an update left old copies behind).
    pub stale_payloads: bool,
}

fn root_hekate_payloads(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower.starts_with("hekate_ctcaer_") && lower.ends_with(".bin")
        })
        .collect();
    names.sort();
    names
}

/// Reads Hekate's facts from a mounted card.
pub fn read_hekate(root: &Path) -> HekateFacts {
    let folder = root.join("bootloader").is_dir();
    let update_bin = root.join("bootloader/update.bin").is_file();
    let nyx_bin = root.join("bootloader/sys/nyx.bin").is_file();
    let mut candidates: Vec<String> = Vec::new();
    if update_bin {
        candidates.push("bootloader/update.bin".to_string());
    }
    candidates.extend(root_hekate_payloads(root));
    let mut payloads = Vec::new();
    let mut unreadable = false;
    for path in &candidates {
        let full = root.join(path);
        let size_bytes = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
        let version = match read_prefix(&full, HEKATE_HEADER_BYTES) {
            Ok(bytes) => parse_hekate_payload(&bytes).map(|info| info.version),
            Err(_) => {
                unreadable = true;
                None
            }
        };
        payloads.push(HekatePayload {
            path: path.clone(),
            size_bytes,
            version,
            role: if path == "bootloader/update.bin" {
                "start_up"
            } else {
                "extra"
            },
        });
    }
    let present = update_bin || nyx_bin || !payloads.is_empty();
    let nyx_version = if nyx_bin {
        read_prefix(&root.join("bootloader/sys/nyx.bin"), NYX_HEADER_BYTES)
            .ok()
            .and_then(|bytes| parse_nyx_version(&bytes))
    } else {
        None
    };
    // The first payload with the block wins (`bootloader/update.bin` comes first), then the highest root payload.
    let from_block = payloads
        .iter()
        .find(|p| p.version.is_some())
        .map(|p| (p.version, p.path.clone()));
    let (version, read_from, payload) = match from_block {
        Some((version, path)) => (version, "payload_header", Some(path)),
        None => {
            let from_name = payloads
                .iter()
                .filter_map(|p| {
                    let name = p.path.rsplit('/').next().unwrap_or(&p.path);
                    hekate_version_from_name(name).map(|v| (v, p.path.clone()))
                })
                .max();
            match from_name {
                Some((version, path)) => (Some(version), "file_name", Some(path)),
                None if !present => (None, "not_on_card", None),
                None if unreadable => (None, "unreadable", None),
                None => (None, "unknown_layout", None),
            }
        }
    };
    let root_payloads = payloads
        .iter()
        .filter(|p| !p.path.starts_with("bootloader/"))
        .count();
    // The copy Atmosphere restarts into is Hekate's only when it carries Hekate's stamp (it may be Atmosphere's own payload or another
    // one the person chose: then it is theirs and is not part of Hekate). It never decides the version or whether Hekate is present.
    let restart = "atmosphere/reboot_payload.bin";
    if let Ok(bytes) = read_prefix(&root.join(restart), HEKATE_HEADER_BYTES)
        && let Some(info) = parse_hekate_payload(&bytes)
    {
        payloads.push(HekatePayload {
            path: restart.to_string(),
            size_bytes: std::fs::metadata(root.join(restart)).map_or(0, |m| m.len()),
            version: Some(info.version),
            role: "restart",
        });
    }
    let mut distinct: Vec<Hos> = payloads.iter().filter_map(|p| p.version).collect();
    distinct.sort();
    distinct.dedup();
    HekateFacts {
        folder,
        present,
        version,
        read_from,
        payload,
        payloads,
        update_bin,
        nyx_bin,
        nyx_version,
        stale_payloads: distinct.len() > 1 || root_payloads > 1,
    }
}

// ---------------------------------------------------------------------------------------------
// Other things on the card

/// The `firmware/` folder Daybreak installs from.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct FirmwareFolder {
    pub present: bool,
    /// `.nca` files (content meta files included).
    pub nca_files: usize,
    pub other_files: usize,
    pub bytes: u64,
}

/// Looks at `<root>/firmware`: counts only, no file is opened.
pub fn read_firmware_folder(root: &Path) -> FirmwareFolder {
    let dir = root.join("firmware");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return FirmwareFolder::default();
    };
    let mut folder = FirmwareFolder {
        present: true,
        ..Default::default()
    };
    for entry in entries.filter_map(Result::ok) {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if entry
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(".nca")
        {
            folder.nca_files += 1;
        } else {
            folder.other_files += 1;
        }
        folder.bytes += meta.len();
    }
    folder
}

/// Title id of the sys-patch sysmodule (also named in `contents`).
const SYS_PATCH_TITLE_ID: &str = "420000000000000B";

/// Where the signature-patch packages put their patches, and what they are called. A folder is a STATIC SIGNATURE PATCH only when it is a direct
/// child of one of these parents AND its name (compared in lower case) is in the list beside it; everything else in `atmosphere/exefs_patches` and
/// `atmosphere/kip_patches` (Bluetooth, HID, audio-volume, SaltyNX and game-mod patches, the person's own) is NOT a signature patch, is never
/// reported as one and is never removed by this app. The names are the ones the signature-patch packages and their generators write:
/// * `es_patches` and `nfim_ctest` in `atmosphere/exefs_patches`, `fs_patches` and `loader_patches` in `atmosphere/kip_patches`, and the file
///   `bootloader/patches.ini` (Hekate's list of kip patches): the IPS Patch Creator (the generator of the ITotalJustice/patches sigpatches) says
///   "the sigpatches are generated on the sub-folder `\atmosphere\exefs_patches\es_patches\`", "...`nfim_ctest`", "...`\atmosphere\kip_patches\fs_patches`",
///   "...`\atmosphere\kip_patches\loader_patches`" and "the file `\bootloader\patches.ini`" (gamebrew.org/wiki/IPS_Patch_Creator_Switch; the
///   original ITotalJustice/patches repository was taken down, so its README could not be read).
/// * `nifm_ctest`: the same patch spelled by the sys-patch README ("nifm ... a ctest patch"; sys-patch applies the fs, es, ldr, nifm and nim patches
///   itself, github.com/impeeza/sys-patch) and by packs that spell it correctly; the spelling differs between sources.
/// * `nim-prodinfo-blank-fix`: shipped inside `exefs_patches` by current sigpatch packs, and named with the other folders in the community guide to
///   moving from sigpatches to sys-patch (GBAtemp, "Hacking Sigpatches for Atmosphere", the folders to delete when sys-patch is installed).
///
/// A name that is not here is never touched: the list grows only when a package's own documentation names a new folder.
pub const SIGNATURE_PATCH_FOLDERS: [(&str, &[&str]); 2] = [
    (
        "atmosphere/exefs_patches",
        &[
            "es_patches",
            "nfim_ctest",
            "nifm_ctest",
            "nim-prodinfo-blank-fix",
        ],
    ),
    ("atmosphere/kip_patches", &["fs_patches", "loader_patches"]),
];

/// The file Hekate reads its kip patch list from; the signature-patch packages ship it.
pub const SIGNATURE_PATCH_FILE: &str = "bootloader/patches.ini";

/// Is `rel_lower` (a path below the card root, lower case, `/`) a file or folder that belongs to a static signature patch: the file
/// `bootloader/patches.ini`, or a path at or below one of the known folders? The one test the planner and the writer's build use.
pub fn is_signature_patch_path(rel_lower: &str) -> bool {
    let rel = rel_lower.trim_end_matches('/');
    if rel == SIGNATURE_PATCH_FILE {
        return true;
    }
    SIGNATURE_PATCH_FOLDERS.iter().any(|(parent, names)| {
        rel.strip_prefix(parent)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| {
                let top = rest.split('/').next().unwrap_or_default();
                names.contains(&top)
            })
    })
}

/// How signature patches are provided.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Sigpatches {
    /// Static signature patches are on the card (a known signature folder that holds something, or `bootloader/patches.ini`). Other patch folders
    /// (the person's own) never count.
    pub static_patches: bool,
    /// The sys-patch sysmodule is installed (its folder exists).
    pub sys_patch: bool,
    /// `static`, `sys_patch`, `both` or `none`.
    pub kind: &'static str,
    /// Names of the static signature patch folders found (at most 20), for example `es_patches`.
    pub folders: Vec<String>,
    /// The same things as paths below the card root (`atmosphere/exefs_patches/es_patches`, and `bootloader/patches.ini` when it is there).
    pub paths: Vec<String>,
}

impl Sigpatches {
    /// The static patches in plain words for a sentence: "es_patches and nfim_ctest in atmosphere/exefs_patches and fs_patches in
    /// atmosphere/kip_patches, and bootloader/patches.ini".
    pub fn describe(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (parent, _) in SIGNATURE_PATCH_FOLDERS {
            let names: Vec<&str> = self
                .paths
                .iter()
                .filter_map(|p| p.strip_prefix(parent).and_then(|r| r.strip_prefix('/')))
                .collect();
            if !names.is_empty() {
                parts.push(format!("{} in {parent}", join_words(&names)));
            }
        }
        if self.paths.iter().any(|p| p == SIGNATURE_PATCH_FILE) {
            parts.push(SIGNATURE_PATCH_FILE.to_string());
        }
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        join_words(&refs)
    }
}

fn join_words(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn dir_has_entries(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
}

/// Reads how signature patches are provided. A folder listing only. "Static" means ONLY the known signature-patch folders
/// (`SIGNATURE_PATCH_FOLDERS`) that hold something, and `bootloader/patches.ini`; the person's own patches in the same parents are not looked at.
pub fn read_sigpatches(root: &Path) -> Sigpatches {
    let mut paths: Vec<String> = Vec::new();
    for (parent, names) in SIGNATURE_PATCH_FOLDERS {
        let Ok(entries) = std::fs::read_dir(root.join(parent)) else {
            continue;
        };
        let mut found: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| names.contains(&name.to_ascii_lowercase().as_str()))
            .filter(|name| dir_has_entries(&root.join(parent).join(name)))
            .collect();
        found.sort();
        paths.extend(found.into_iter().map(|name| format!("{parent}/{name}")));
    }
    let mut folders: Vec<String> = paths
        .iter()
        .filter_map(|p| p.rsplit('/').next().map(str::to_string))
        .collect();
    folders.sort();
    folders.truncate(20);
    if root.join(SIGNATURE_PATCH_FILE).is_file() {
        paths.push(SIGNATURE_PATCH_FILE.to_string());
    }
    let static_patches = !paths.is_empty();
    let sys_patch = root
        .join("atmosphere/contents")
        .join(SYS_PATCH_TITLE_ID)
        .is_dir();
    Sigpatches {
        static_patches,
        sys_patch,
        kind: match (static_patches, sys_patch) {
            (true, true) => "both",
            (true, false) => "static",
            (false, true) => "sys_patch",
            (false, false) => "none",
        },
        folders,
        paths,
    }
}

/// The emuMMC of a card.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct EmummcFacts {
    /// `partition` (a type 0xE0 partition), `files` (an emuMMC folder with its parts), `config_only` or none.
    pub kind: Option<&'static str>,
    /// `enabled` in `emuMMC/emummc.ini` (None when there is no readable file or no such key).
    pub enabled: Option<bool>,
    /// For an emuMMC kept as files whose parts add up: how many parts, how long each is and how much storage they hold.
    pub files: Option<EmummcFiles>,
    /// Why an emuMMC that is there cannot be used, as a layout code (`gap`, `wrong_size`, `boot_missing`, `boot_size`, `no_parts`,
    /// `partition_missing`, `no_ini`, `folder_missing`, ...). None when it can be used or there is none.
    pub problem: Option<&'static str>,
    /// The Nintendo folder the emuMMC is paired with (its `nintendo_path`) exists on the card (None when there is no usable emuMMC).
    pub nintendo_present: Option<bool>,
    /// What can be done with it: `list_games`, `install_games`, `update_system` and `restore_image`. Empty when it cannot be used.
    pub can: Vec<&'static str>,
}

/// The part files of an emuMMC kept as files.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EmummcFiles {
    pub parts: usize,
    /// The length of every part but the last (the length of part 00).
    pub segment_bytes: u64,
    /// The storage the parts add up to (BOOT0 and BOOT1 are not counted).
    pub storage_bytes: u64,
}

fn emummc_enabled(root: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(root.join("emuMMC/emummc.ini")).ok()?;
    super::nandstore::parse_ini(&text).enabled
}

/// What a usable emuMMC of either kind lets the app do.
const EMUMMC_CAN: [&str; 4] = [
    "list_games",
    "install_games",
    "update_system",
    "restore_image",
];

/// Reads the emuMMC facts: the partition comes from the disk listing, the rest from the card's files (`emuMMC/emummc.ini` and the markers and
/// part files of the folder it names).
pub fn read_emummc(root: Option<&Path>, has_partition: bool) -> EmummcFacts {
    use super::nandstore::{Discovery, NandKind, discover};
    let enabled = root.and_then(emummc_enabled);
    let files_folder = root.is_some_and(|r| {
        std::fs::read_dir(r.join("emuMMC")).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|e| e.path().join("eMMC").is_dir())
        })
    });
    let config = root.is_some_and(|r| r.join("emuMMC/emummc.ini").is_file());
    let kind = if has_partition {
        Some("partition")
    } else if files_folder {
        Some("files")
    } else if config {
        Some("config_only")
    } else {
        None
    };
    let mut facts = EmummcFacts {
        kind,
        enabled,
        ..Default::default()
    };
    match root.map(|r| discover(r, has_partition)) {
        Some(Discovery::Found(found)) => {
            facts.kind = Some(if found.kind == NandKind::SplitFiles {
                "files"
            } else {
                "partition"
            });
            facts.files = found.split.as_ref().map(|s| EmummcFiles {
                parts: s.parts.len(),
                segment_bytes: s.segment,
                storage_bytes: s.gpp_bytes,
            });
            facts.nintendo_present = Some(found.nintendo_present);
            facts.can = EMUMMC_CAN.to_vec();
        }
        Some(Discovery::Broken(error)) => facts.problem = Some(error.code),
        _ => {}
    }
    facts
}

/// Home Menu themes and the background modules, from `atmosphere/contents`.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ContentsFacts {
    /// Home Menu theme folders that are switched on.
    pub themes: Vec<ThemeFact>,
    /// Home Menu theme folders that were switched off (kept in `atmosphere/contents_quarantine`).
    pub themes_switched_off: usize,
    /// The theme update-detection module is installed and starts at boot.
    pub theme_guard: bool,
    pub sysmodules: Vec<SysmoduleFact>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ThemeFact {
    pub title_id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SysmoduleFact {
    pub title_id: String,
    pub name: Option<String>,
    /// Starts at boot.
    pub enabled: bool,
    /// Switched off by this app (its autostart flag is renamed).
    pub switched_off: bool,
    /// The version the module states in its own `toolbox.json` (`"version"`), when it does; most modules say none.
    pub version: Option<String>,
}

/// The version a module states in its `toolbox.json` (a small file; anything that is not a short plain text is no version).
fn toolbox_version(root: &Path, title_id: &str, switched_off: bool) -> Option<String> {
    let folder = if switched_off {
        "atmosphere/contents_quarantine"
    } else {
        "atmosphere/contents"
    };
    let path = root.join(folder).join(title_id).join("toolbox.json");
    if std::fs::metadata(&path).ok()?.len() > 64 * 1024 {
        return None;
    }
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let version = json["version"].as_str()?.trim();
    (!version.is_empty() && version.len() <= 40 && !version.chars().any(char::is_control))
        .then(|| version.to_string())
}

/// Reads themes and sysmodules from `atmosphere/contents` (a listing and a few tiny files; nothing is changed).
pub fn read_contents(root: &Path) -> ContentsFacts {
    let Ok(entries) = contents::inventory(root) else {
        return ContentsFacts::default();
    };
    let mut facts = ContentsFacts {
        theme_guard: contents::theme_guard_active(&entries),
        ..Default::default()
    };
    for entry in &entries {
        match entry.kind {
            contents::ContentKind::AppletMod if entry.quarantined => facts.themes_switched_off += 1,
            contents::ContentKind::AppletMod => facts.themes.push(ThemeFact {
                title_id: entry.title_id.clone(),
                name: entry.name.clone(),
            }),
            contents::ContentKind::Sysmodule if facts.sysmodules.len() < 100 => {
                facts.sysmodules.push(SysmoduleFact {
                    title_id: entry.title_id.clone(),
                    name: entry.name.clone(),
                    enabled: entry.boot2_enabled,
                    switched_off: entry.quarantined,
                    version: toolbox_version(root, &entry.title_id, entry.quarantined),
                })
            }
            _ => {}
        }
    }
    facts
}

// ---------------------------------------------------------------------------------------------
// Gathering and classification

/// The cheap facts of one card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CardFacts {
    pub atmosphere: AtmosphereFacts,
    pub hekate: HekateFacts,
    pub hbmenu: bool,
    pub emummc: EmummcFacts,
    pub firmware_folder: FirmwareFolder,
    pub sigpatches: Sigpatches,
    /// Where the card's games live and what the app may do with them (`core::cardgames`).
    pub games: super::cardgames::GamesFacts,
    /// Where the keys this card is read with came from: `card_file` (its own `switch/prod.keys`), `workspace`, `environment`, `home_folder`;
    /// None when there are none. Never a key.
    pub keys_source: Option<&'static str>,
    /// A short code for the console the keys belong to (a hash of device-unique key material, never the key). None without keys.
    pub console_fingerprint: Option<String>,
}

/// Reads the facts of a mounted card. `has_emummc_partition` comes from the disk listing.
pub fn gather(root: &Path, has_emummc_partition: bool) -> CardFacts {
    let keys = super::keyfile::card_key_facts(&super::keyfile::workspace_or_cwd(), root);
    CardFacts {
        games: super::cardgames::assess(root, has_emummc_partition),
        keys_source: keys.keys_source,
        console_fingerprint: keys.console_fingerprint,
        atmosphere: read_atmosphere(root),
        hekate: read_hekate(root),
        hbmenu: root.join("hbmenu.nro").is_file(),
        emummc: read_emummc(Some(root), has_emummc_partition),
        firmware_folder: read_firmware_folder(root),
        sigpatches: read_sigpatches(root),
    }
}

/// The five kinds of card, plus the one that says nothing could be read.
pub const KINDS: [&str; 6] = [
    "switch_card",
    "blank",
    "needs_format",
    "data_card",
    "rcm_loader",
    "not_mounted",
];

/// What the classifier is told about a card.
#[derive(Debug, Clone)]
pub struct ClassifyInput<'a> {
    /// The role from the card listing (`main_card`, `test_card`, `rcm_loader`, `switch_card`, `other`).
    pub role: &'a str,
    /// The file system of the data partition (`vfat`, `exfat`, ...), when there is one.
    pub fs_type: Option<&'a str>,
    /// The card has any partition at all.
    pub has_partitions: bool,
    pub has_emummc_partition: bool,
    /// Where the data partition is mounted (None: not mounted, nothing can be read).
    pub root: Option<&'a Path>,
}

/// The result of classifying a card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Classification {
    /// One of [`KINDS`].
    pub kind: &'static str,
    /// What was found that decided it: `atmosphere_folder`, `hekate_folder`, `hekate_payload`, `emummc_folder`,
    /// `emummc_partition`, `hbmenu`, `sxos`, `nintendo_folder`, `switch_folder`, `own_files`.
    pub evidence: Vec<&'static str>,
    /// For `needs_format`, `not_mounted` and `blank` on an odd file system: `no_file_system`, `not_fat32`, `not_mounted`.
    pub reason: Option<&'static str>,
    /// The card's file system in plain letters (`fat32`, `exfat`, `ntfs`, ...), when known.
    pub file_system: Option<String>,
}

/// `fat32` for every FAT flavour a card reader reports, else the lower-case name.
pub fn plain_file_system(fs: &str) -> String {
    let lower = fs.trim().to_ascii_lowercase();
    match lower.as_str() {
        "vfat" | "fat" | "fat32" | "msdos" | "fat16" | "fat12" => "fat32".to_string(),
        _ => lower,
    }
}

/// Classifies a card by what is on it. Read-only.
pub fn classify(input: &ClassifyInput<'_>) -> Classification {
    let file_system = input.fs_type.map(plain_file_system);
    let mut evidence: Vec<&'static str> = Vec::new();
    let mut meaningful = 0usize;
    if input.has_emummc_partition {
        evidence.push("emummc_partition");
    }
    if let Some(root) = input.root
        && let Ok(entries) = std::fs::read_dir(root)
    {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if super::preflight::is_ignored_root_entry(&name) {
                continue;
            }
            meaningful += 1;
            let is_dir = entry.path().is_dir();
            match name.as_str() {
                "atmosphere" if is_dir => evidence.push("atmosphere_folder"),
                "bootloader" if is_dir => evidence.push("hekate_folder"),
                "emummc" if is_dir => evidence.push("emummc_folder"),
                "sxos" if is_dir => evidence.push("sxos"),
                "boot.dat" => evidence.push("sxos"),
                "hbmenu.nro" => evidence.push("hbmenu"),
                "nintendo" if is_dir => evidence.push("nintendo_folder"),
                "switch" if is_dir => evidence.push("switch_folder"),
                n if n.starts_with("hekate_ctcaer_") && n.ends_with(".bin") => {
                    evidence.push("hekate_payload")
                }
                _ => {}
            }
        }
    }
    evidence.sort_unstable();
    evidence.dedup();
    let finish = |kind: &'static str, evidence: Vec<&'static str>, reason: Option<&'static str>| {
        Classification {
            kind,
            evidence,
            reason,
            file_system: file_system.clone(),
        }
    };
    if !evidence.is_empty() {
        return finish("switch_card", evidence, None);
    }
    if input.role == "rcm_loader" {
        return finish("rcm_loader", evidence, None);
    }
    if input.root.is_none() {
        // Nothing was read. A card with no file system at all is a card that needs formatting; one whose
        // file system is there but not mounted is only "not mounted" (we do not guess).
        return if !input.has_partitions || file_system.is_none() {
            finish("needs_format", evidence, Some("no_file_system"))
        } else {
            finish("not_mounted", evidence, Some("not_mounted"))
        };
    }
    let fat = file_system.as_deref() == Some("fat32");
    if meaningful == 0 {
        if fat || file_system.is_none() {
            finish("blank", evidence, None)
        } else {
            finish("needs_format", evidence, Some("not_fat32"))
        }
    } else {
        evidence.push("own_files");
        finish("data_card", evidence, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 64 bytes at the start of a real `atmosphere/package3` (Atmosphere 1.12.2, read 2026-11-28).
    const REAL_PACKAGE3_HEAD: &str = "504b3331200000000000000000700a00\
07000000cccccccccccccccccccccccc\
4653533000008000cccccccc40000000\
0f00000000000517 00020c0103373f4e";

    /// 0x30 bytes at 0x100 of a real `bootloader/update.bin` (Hekate 6.5.5): the block "ICTC6551" is at 0x118.
    const REAL_HEKATE_SLICE: &str = "00000000000000000000000000000000\
00000000000000004943544336353531\
0000004 30a2020202020202020202020";

    fn unhex(text: &str) -> Vec<u8> {
        let clean: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        (0..clean.len() / 2)
            .map(|i| u8::from_str_radix(&clean[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    fn package3(release: u32, supports: u32, git: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; PACKAGE3_HEADER_BYTES];
        bytes[0..4].copy_from_slice(b"PK31");
        bytes[0x34..0x38].copy_from_slice(&supports.to_le_bytes());
        bytes[0x38..0x3c].copy_from_slice(&release.to_le_bytes());
        bytes[0x3c..0x40].copy_from_slice(&git.to_le_bytes());
        bytes
    }

    fn hekate(digits: &[u8; 3], at: usize, total: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; total];
        bytes[at..at + 4].copy_from_slice(b"ICTC");
        for (i, d) in digits.iter().enumerate() {
            bytes[at + 4 + i] = b'0' + d;
        }
        bytes[at + 7] = b'1';
        bytes
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-cardfacts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, path: &str, bytes: &[u8]) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }

    #[test]
    fn the_real_package3_header_reads_as_atmosphere_1_12_2_supporting_23_5_0() {
        let info = parse_package3(&unhex(REAL_PACKAGE3_HEAD)).unwrap();
        assert_eq!(info.release, Hos(1, 12, 2));
        assert_eq!(info.supports_up_to, Hos(23, 5, 0));
        assert_eq!(info.git_revision, "4e3f3703");
    }

    #[test]
    fn a_card_folder_holding_the_real_header_bytes_reads_as_1_12_2_and_6_5_5() {
        // The real 64-byte package3 head and the real slice of the Hekate payload, written where a card keeps them.
        let root = temp("real-bytes");
        write(&root, "atmosphere/package3", &unhex(REAL_PACKAGE3_HEAD));
        let mut payload = vec![0u8; 0x100];
        payload.extend(unhex(REAL_HEKATE_SLICE));
        write(&root, "bootloader/update.bin", &payload);
        write(&root, "hekate_ctcaer_6.5.5.bin", &payload);
        let facts = gather(&root, false);
        assert_eq!(facts.atmosphere.version, Some(Hos(1, 12, 2)));
        assert_eq!(facts.atmosphere.supports_up_to, Some(Hos(23, 5, 0)));
        assert_eq!(facts.atmosphere.git_revision.as_deref(), Some("4e3f3703"));
        assert_eq!(facts.hekate.version, Some(Hos(6, 5, 5)));
        assert_eq!(facts.hekate.read_from, "payload_header");
        assert!(
            !facts.hekate.stale_payloads,
            "the two real copies are the same version"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_synthetic_package3_follows_the_same_layout() {
        let bytes = package3(0x010c_0200, 0x1705_0000, 0x4e3f_3703);
        let info = parse_package3(&bytes).unwrap();
        assert_eq!(info.release.to_string(), "1.12.2");
        assert_eq!(info.supports_up_to.to_string(), "23.5.0");
        let newer = parse_package3(&package3(0x010d_0000, 0x1800_0100, 0x0000_0001)).unwrap();
        assert_eq!(
            (newer.release, newer.supports_up_to),
            (Hos(1, 13, 0), Hos(24, 0, 1))
        );
        assert_eq!(newer.git_revision, "00000001");
    }

    #[test]
    fn a_damaged_short_or_foreign_package3_gives_a_code_not_a_panic_or_a_guess() {
        assert_eq!(parse_package3(&[]), Err("too_short"));
        assert_eq!(parse_package3(&[0u8; 0x3f]), Err("too_short"));
        let mut bad = package3(0x010c_0200, 0x1705_0000, 0);
        bad[0] = b'X';
        assert_eq!(parse_package3(&bad), Err("not_package3"));
        // The magic is right but the fields are not versions (all zero, or a release of 0.0.0).
        assert_eq!(parse_package3(&package3(0, 0, 0)), Err("implausible"));
        assert_eq!(
            parse_package3(&package3(0, 0x1705_0000, 0)),
            Err("implausible")
        );
        assert_eq!(
            parse_package3(&package3(0x010c_0200, 0, 0)),
            Err("implausible")
        );
    }

    #[test]
    fn the_real_hekate_slice_reads_as_6_5_5() {
        let mut payload = vec![0u8; 0x100];
        payload.extend(unhex(REAL_HEKATE_SLICE));
        let info = parse_hekate_payload(&payload).unwrap();
        assert_eq!(info.version, Hos(6, 5, 5));
        assert_eq!(info.offset, 0x118);
    }

    #[test]
    fn hekate_versions_above_9_and_blocks_at_other_offsets_are_found_and_junk_is_not() {
        let payload = hekate(&[6, 10, 0], 0x118, 0x200);
        assert_eq!(
            parse_hekate_payload(&payload).unwrap().version,
            Hos(6, 10, 0)
        );
        let moved = hekate(&[7, 0, 1], 0x1a0, 0x400);
        let info = parse_hekate_payload(&moved).unwrap();
        assert_eq!((info.version, info.offset), (Hos(7, 0, 1), 0x1a0));
        assert_eq!(parse_hekate_payload(&[0u8; 0x300]), None);
        assert_eq!(parse_hekate_payload(&[]), None);
        let mut broken = hekate(&[6, 5, 5], 0x118, 0x200);
        broken[0x11c] = 0xff;
        assert_eq!(parse_hekate_payload(&broken), None);
    }

    #[test]
    fn a_hekate_file_name_is_only_a_hint() {
        assert_eq!(
            hekate_version_from_name("hekate_ctcaer_6.5.5.bin"),
            Some(Hos(6, 5, 5))
        );
        assert_eq!(
            hekate_version_from_name("hekate_ctcaer_6.5.5__ram8GB.bin"),
            Some(Hos(6, 5, 5))
        );
        assert_eq!(hekate_version_from_name("payload.bin"), None);
    }

    #[test]
    fn atmosphere_is_read_from_the_card_and_missing_pieces_say_why() {
        let root = temp("ams");
        assert_eq!(read_atmosphere(&root).read_from, "not_on_card");
        std::fs::create_dir_all(root.join("atmosphere")).unwrap();
        assert_eq!(read_atmosphere(&root).read_from, "package3_missing");
        write(&root, "atmosphere/package3", &[1, 2, 3]);
        assert_eq!(read_atmosphere(&root).read_from, "package3_too_short");
        write(&root, "atmosphere/package3", &[7u8; 0x80]);
        assert_eq!(read_atmosphere(&root).read_from, "package3_unknown_layout");
        write(
            &root,
            "atmosphere/package3",
            &package3(0x010c_0200, 0x1705_0000, 0x4e3f_3703),
        );
        let facts = read_atmosphere(&root);
        assert_eq!(facts.read_from, "package3_header");
        assert_eq!(facts.version, Some(Hos(1, 12, 2)));
        assert_eq!(facts.supports_up_to, Some(Hos(23, 5, 0)));
        assert!(facts.folder && facts.package3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hekate_prefers_update_bin_notes_stale_copies_and_falls_back_to_the_name() {
        let root = temp("hekate");
        assert_eq!(read_hekate(&root).read_from, "not_on_card");
        write(
            &root,
            "bootloader/update.bin",
            &hekate(&[6, 5, 5], 0x118, 0x200),
        );
        write(&root, "bootloader/sys/nyx.bin", b"nyx");
        write(
            &root,
            "hekate_ctcaer_6.5.4.bin",
            &hekate(&[6, 5, 4], 0x118, 0x200),
        );
        let facts = read_hekate(&root);
        assert_eq!(facts.version, Some(Hos(6, 5, 5)));
        assert_eq!(facts.read_from, "payload_header");
        assert_eq!(facts.payload.as_deref(), Some("bootloader/update.bin"));
        assert!(facts.stale_payloads, "two versions on the card");
        assert!(facts.update_bin && facts.nyx_bin && facts.present);
        // A payload with no block: the name is a hint, and the result says so.
        let other = temp("hekate-name");
        write(&other, "hekate_ctcaer_6.4.0.bin", &[0u8; 0x300]);
        let facts = read_hekate(&other);
        assert_eq!(
            (facts.version, facts.read_from),
            (Some(Hos(6, 4, 0)), "file_name")
        );
        // Present but unreadable (not a payload, no useful name).
        let odd = temp("hekate-odd");
        write(&odd, "bootloader/update.bin", &[0u8; 0x300]);
        let facts = read_hekate(&odd);
        assert_eq!(
            (facts.version, facts.read_from, facts.present),
            (None, "unknown_layout", true)
        );
        for dir in [root, other, odd] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn every_hekate_file_is_read_from_the_card_the_payload_copies_with_their_role_and_nyx_with_its_stamp()
     {
        let root = temp("hekate-set");
        write(
            &root,
            "bootloader/update.bin",
            &hekate(&[6, 5, 5], 0x118, 0x200),
        );
        let mut nyx = vec![0u8; 0x200];
        nyx[0x9c..0xa0].copy_from_slice(b"1700");
        write(&root, "bootloader/sys/nyx.bin", &nyx);
        write(
            &root,
            "atmosphere/reboot_payload.bin",
            &hekate(&[6, 5, 5], 0x118, 0x200),
        );
        write(
            &root,
            "hekate_ctcaer_6.3.1.bin",
            &hekate(&[6, 3, 1], 0x118, 0x200),
        );
        let facts = read_hekate(&root);
        assert_eq!(facts.nyx_version, Some(Hos(1, 7, 0)));
        let by_role: Vec<(&str, &str, Option<Hos>)> = facts
            .payloads
            .iter()
            .map(|p| (p.role, p.path.as_str(), p.version))
            .collect();
        assert_eq!(
            by_role,
            vec![
                ("start_up", "bootloader/update.bin", Some(Hos(6, 5, 5))),
                ("extra", "hekate_ctcaer_6.3.1.bin", Some(Hos(6, 3, 1))),
                (
                    "restart",
                    "atmosphere/reboot_payload.bin",
                    Some(Hos(6, 5, 5))
                ),
            ]
        );
        assert_eq!(
            facts.version,
            Some(Hos(6, 5, 5)),
            "the start-up copy decides, as before"
        );
        assert!(facts.stale_payloads);
        // A restart payload that is not Hekate's (Atmosphere's own, or one the person chose) is theirs: not listed, never counted.
        write(&root, "atmosphere/reboot_payload.bin", &[7u8; 0x300]);
        assert!(
            read_hekate(&root)
                .payloads
                .iter()
                .all(|p| p.role != "restart")
        );
        // A Nyx with no readable stamp is not guessed at.
        write(&root, "bootloader/sys/nyx.bin", b"nyx");
        let facts = read_hekate(&root);
        assert!(facts.nyx_bin && facts.nyx_version.is_none());
        // A card with only the restart copy has no Hekate on it: the copy never makes Hekate "present".
        let alone = temp("hekate-restart-only");
        write(
            &alone,
            "atmosphere/reboot_payload.bin",
            &hekate(&[6, 5, 5], 0x118, 0x200),
        );
        let facts = read_hekate(&alone);
        assert!(!facts.present && facts.version.is_none());
        for dir in [root, alone] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_firmware_folder_is_counted_without_opening_a_file() {
        let root = temp("fw");
        assert!(!read_firmware_folder(&root).present);
        write(&root, "firmware/aaaa.nca", &[0u8; 10]);
        write(&root, "firmware/bbbb.cnmt.nca", &[0u8; 6]);
        write(&root, "firmware/readme.txt", &[0u8; 4]);
        let folder = read_firmware_folder(&root);
        assert_eq!(
            (
                folder.present,
                folder.nca_files,
                folder.other_files,
                folder.bytes
            ),
            (true, 2, 1, 20)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signature_patches_are_static_sys_patch_both_or_none() {
        let root = temp("sig");
        assert_eq!(read_sigpatches(&root).kind, "none");
        write(&root, "atmosphere/exefs_patches/es_patches/x.ips", b"x");
        let facts = read_sigpatches(&root);
        assert_eq!(
            (facts.kind, facts.folders.clone()),
            ("static", vec!["es_patches".to_string()])
        );
        std::fs::create_dir_all(root.join("atmosphere/contents/420000000000000B")).unwrap();
        let both = read_sigpatches(&root);
        assert_eq!(both.kind, "both");
        assert_eq!(both.paths, vec!["atmosphere/exefs_patches/es_patches"]);
        assert_eq!(both.describe(), "es_patches in atmosphere/exefs_patches");
        let _ = std::fs::remove_dir_all(root);
        let only = temp("sig2");
        std::fs::create_dir_all(only.join("atmosphere/contents/420000000000000B")).unwrap();
        assert_eq!(read_sigpatches(&only).kind, "sys_patch");
        let _ = std::fs::remove_dir_all(only);
    }

    #[test]
    fn the_real_switchtest_layout_other_peoples_exefs_patches_are_not_signature_patches() {
        // The owner's test card: sys-patch installed, and in atmosphere/exefs_patches only patches of other tools (Bluetooth, HID, audio volume,
        // SaltyNX). No es_patches, no nfim_ctest, no kip_patches, no bootloader/patches.ini. This is NOT "both": nothing is reported, nothing is removed.
        let root = temp("sig-real");
        std::fs::create_dir_all(root.join("atmosphere/contents/420000000000000B")).unwrap();
        for folder in [
            "bluetooth_patches",
            "btm_patches",
            "hid_patches",
            "audio_mastervolume",
            "SaltyNX_Fixes",
        ] {
            write(
                &root,
                &format!("atmosphere/exefs_patches/{folder}/0123456789abcdef.ips"),
                b"IPS",
            );
        }
        let facts = read_sigpatches(&root);
        assert_eq!(facts.kind, "sys_patch");
        assert!(!facts.static_patches);
        assert!(facts.folders.is_empty() && facts.paths.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signature_folders_are_found_by_name_in_both_parents_with_the_ini_and_the_persons_own_patches_stay_out()
     {
        let root = temp("sig-all");
        std::fs::create_dir_all(root.join("atmosphere/contents/420000000000000B")).unwrap();
        write(&root, "atmosphere/exefs_patches/ES_Patches/a.ips", b"x");
        write(&root, "atmosphere/exefs_patches/nfim_ctest/b.ips", b"x");
        write(
            &root,
            "atmosphere/exefs_patches/bluetooth_patches/keep.ips",
            b"x",
        );
        write(&root, "atmosphere/kip_patches/fs_patches/c.ips", b"x");
        write(&root, "atmosphere/kip_patches/my_kip_mod/d.ips", b"x");
        write(&root, "bootloader/patches.ini", b"[x]");
        // An empty signature folder holds no patch.
        std::fs::create_dir_all(root.join("atmosphere/exefs_patches/nifm_ctest")).unwrap();
        let facts = read_sigpatches(&root);
        assert_eq!(facts.kind, "both");
        assert_eq!(
            facts.paths,
            vec![
                "atmosphere/exefs_patches/ES_Patches",
                "atmosphere/exefs_patches/nfim_ctest",
                "atmosphere/kip_patches/fs_patches",
                "bootloader/patches.ini"
            ]
        );
        assert_eq!(
            facts.describe(),
            "ES_Patches and nfim_ctest in atmosphere/exefs_patches, fs_patches in atmosphere/kip_patches and bootloader/patches.ini"
        );
        assert!(is_signature_patch_path(
            "atmosphere/exefs_patches/es_patches/a.ips"
        ));
        assert!(is_signature_patch_path(
            "atmosphere/exefs_patches/es_patches"
        ));
        assert!(is_signature_patch_path("bootloader/patches.ini"));
        assert!(!is_signature_patch_path(
            "atmosphere/exefs_patches/bluetooth_patches/keep.ips"
        ));
        assert!(!is_signature_patch_path("atmosphere/exefs_patches"));
        assert!(!is_signature_patch_path(
            "atmosphere/kip_patches/my_kip_mod/d.ips"
        ));
        assert!(!is_signature_patch_path(
            "atmosphere/exefs_patches/es_patches_mine/x"
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn themes_and_background_modules_come_from_the_contents_folder() {
        let root = temp("themes");
        write(
            &root,
            "atmosphere/contents/0100000000001000/romfs/lyt/x.szs",
            b"t",
        );
        write(
            &root,
            "atmosphere/contents/420000000000000B/exefs.nsp",
            b"s",
        );
        write(
            &root,
            "atmosphere/contents/420000000000000B/flags/boot2.flag",
            b"",
        );
        let facts = read_contents(&root);
        assert_eq!(facts.themes.len(), 1);
        assert_eq!(facts.themes[0].title_id, "0100000000001000");
        assert_eq!(facts.sysmodules.len(), 1);
        assert!(facts.sysmodules[0].enabled && !facts.theme_guard);
        assert_eq!(facts.sysmodules[0].name.as_deref(), Some("sys-patch"));
        let _ = std::fs::remove_dir_all(root);
    }

    fn classify_folder(
        root: Option<&Path>,
        role: &str,
        fs: Option<&str>,
        partitions: bool,
        emummc: bool,
    ) -> Classification {
        classify(&ClassifyInput {
            role,
            fs_type: fs,
            has_partitions: partitions,
            has_emummc_partition: emummc,
            root,
        })
    }

    #[test]
    fn a_card_with_atmosphere_hekate_or_an_emummc_is_a_switch_card() {
        let root = temp("class-switch");
        std::fs::create_dir_all(root.join("atmosphere")).unwrap();
        std::fs::create_dir_all(root.join("bootloader")).unwrap();
        write(&root, "hbmenu.nro", b"x");
        let c = classify_folder(Some(&root), "other", Some("vfat"), true, false);
        assert_eq!(c.kind, "switch_card");
        assert_eq!(
            c.evidence,
            vec!["atmosphere_folder", "hbmenu", "hekate_folder"]
        );
        assert_eq!(c.file_system.as_deref(), Some("fat32"));
        // The label plays no part: only what is on the card.
        let c = classify_folder(Some(&root), "rcm_loader", Some("vfat"), true, false);
        assert_eq!(c.kind, "switch_card");
        // An emuMMC partition alone (nothing mounted) is a Switch card too, with nothing readable.
        let c = classify_folder(None, "other", None, true, true);
        assert_eq!(
            (c.kind, c.evidence),
            ("switch_card", vec!["emummc_partition"])
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_stock_switch_card_is_a_switch_card_without_cfw_evidence() {
        let root = temp("class-stock");
        std::fs::create_dir_all(root.join("Nintendo/Album")).unwrap();
        let c = classify_folder(Some(&root), "other", Some("exfat"), true, false);
        assert_eq!(c.kind, "switch_card");
        assert_eq!(c.evidence, vec!["nintendo_folder"]);
        assert_eq!(c.file_system.as_deref(), Some("exfat"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_with_only_operating_system_leftovers_is_blank() {
        let root = temp("class-blank");
        std::fs::create_dir_all(root.join("System Volume Information")).unwrap();
        write(&root, ".DS_Store", b"");
        write(&root, "FSCK0000.REC", b"");
        let c = classify_folder(Some(&root), "other", Some("vfat"), true, false);
        assert_eq!((c.kind, c.reason), ("blank", None));
        // Blank on a file system the console cannot start from needs formatting first.
        let c = classify_folder(Some(&root), "other", Some("ntfs"), true, false);
        assert_eq!((c.kind, c.reason), ("needs_format", Some("not_fat32")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_with_the_persons_own_files_is_a_data_card() {
        let root = temp("class-data");
        write(&root, "Photos/holiday.jpg", b"x");
        let c = classify_folder(Some(&root), "other", Some("vfat"), true, false);
        assert_eq!(c.kind, "data_card");
        assert_eq!(c.evidence, vec!["own_files"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_tiny_disk_is_a_payload_dongle_unless_it_holds_switch_folders() {
        let root = temp("class-rcm");
        write(&root, "payload.bin", b"x");
        let c = classify_folder(Some(&root), "rcm_loader", Some("vfat"), true, false);
        assert_eq!(c.kind, "rcm_loader");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_that_is_not_mounted_is_not_guessed_about() {
        let c = classify_folder(None, "other", Some("vfat"), true, false);
        assert_eq!((c.kind, c.reason), ("not_mounted", Some("not_mounted")));
        let c = classify_folder(None, "other", None, false, false);
        assert_eq!((c.kind, c.reason), ("needs_format", Some("no_file_system")));
        let c = classify_folder(None, "other", None, true, false);
        assert_eq!(c.kind, "needs_format");
        assert!(KINDS.contains(&c.kind));
    }

    #[test]
    fn the_emummc_kind_prefers_the_partition_then_files_then_the_config() {
        let root = temp("emummc");
        assert_eq!(read_emummc(Some(&root), false).kind, None);
        write(
            &root,
            "emuMMC/emummc.ini",
            b"[emummc]\nenabled=1\nsector=0x1000\n",
        );
        let facts = read_emummc(Some(&root), false);
        assert_eq!(
            (facts.kind, facts.enabled),
            (Some("config_only"), Some(true))
        );
        std::fs::create_dir_all(root.join("emuMMC/RAW1/eMMC")).unwrap();
        assert_eq!(read_emummc(Some(&root), false).kind, Some("files"));
        assert_eq!(read_emummc(Some(&root), true).kind, Some("partition"));
        assert_eq!(read_emummc(None, true).kind, Some("partition"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn gathering_a_whole_card_reads_every_fact_once() {
        let root = temp("gather");
        write(
            &root,
            "atmosphere/package3",
            &package3(0x010c_0200, 0x1705_0000, 0x4e3f_3703),
        );
        write(
            &root,
            "bootloader/update.bin",
            &hekate(&[6, 5, 5], 0x118, 0x200),
        );
        write(&root, "hbmenu.nro", b"x");
        let facts = gather(&root, false);
        assert_eq!(facts.atmosphere.version, Some(Hos(1, 12, 2)));
        assert_eq!(facts.hekate.version, Some(Hos(6, 5, 5)));
        assert!(facts.hbmenu && !facts.firmware_folder.present);
        let json = serde_json::to_value(&facts).unwrap();
        assert_eq!(json["atmosphere"]["version"], "1.12.2");
        assert_eq!(json["atmosphere"]["supports_up_to"], "23.5.0");
        assert_eq!(json["hekate"]["version"], "6.5.5");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Prints versions only (never a file's contents) from the real cards or the real file copy. Run with
    /// `cargo test real_card -- --ignored --nocapture`; set `SSM_REAL_CARD_ROOTS` to a `:`-separated list of
    /// mounted card roots (or a folder holding a copy of one) to look elsewhere.
    #[test]
    #[ignore = "reads the real cards or the real file copy under scratch/; prints versions only"]
    fn real_card_versions() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        // The mount points come from the account running the test, never from a name written in the repository.
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_default();
        let default_roots = [
            manifest.join("../scratch/ws-rcm/SD"),
            Path::new("/run/media").join(&user).join("SWITCHTEST"),
            Path::new("/run/media").join(&user).join("SWITCH SD"),
        ];
        let roots: Vec<std::path::PathBuf> = match std::env::var("SSM_REAL_CARD_ROOTS") {
            Ok(list) => list.split(':').map(std::path::PathBuf::from).collect(),
            Err(_) => default_roots.to_vec(),
        };
        let mut looked = 0;
        for root in roots.iter().filter(|r| r.is_dir()) {
            looked += 1;
            let facts = gather(root, false);
            let class = classify(&ClassifyInput {
                role: "other",
                fs_type: Some("vfat"),
                has_partitions: true,
                has_emummc_partition: false,
                root: Some(root),
            });
            println!(
                "{}: kind {} | Atmosphere {} (supports up to {}, from {}) | Hekate {} (from {}) | firmware folder {} ({} nca files) | sigpatches {}",
                root.display(),
                class.kind,
                facts
                    .atmosphere
                    .version
                    .map_or("unknown".into(), |v| v.to_string()),
                facts
                    .atmosphere
                    .supports_up_to
                    .map_or("unknown".into(), |v| v.to_string()),
                facts.atmosphere.read_from,
                facts
                    .hekate
                    .version
                    .map_or("unknown".into(), |v| v.to_string()),
                facts.hekate.read_from,
                facts.firmware_folder.present,
                facts.firmware_folder.nca_files,
                facts.sigpatches.kind,
            );
            if root.ends_with("ws-rcm/SD") {
                // The file copy of a real card: the verified values.
                assert_eq!(facts.atmosphere.version, Some(Hos(1, 12, 2)));
                assert_eq!(facts.atmosphere.supports_up_to, Some(Hos(23, 5, 0)));
                assert_eq!(facts.hekate.version, Some(Hos(6, 5, 5)));
            }
        }
        assert!(looked > 0, "no real card or file copy was found to look at");
    }
}
