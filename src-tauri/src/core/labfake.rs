// ./src-tauri/src/core/labfake.rs
//! A deterministic fake world for the lab scenarios: releases and downloads with no network, and a Switch-card-shaped folder with no hardware.
//! Operational Notes: the care engine reads a card folder and asks a `Sources` value where releases and files come from. Here both are
//! generated in Rust from fixed bytes, so the same scenario runs on the build server, in CI and on a laptop with the same result.
//! * `FakeSources` is the in-process source (it was the test helper of the care modules; the tests now share it from here).
//! * `build_card` makes the card: Atmosphere and Hekate with their real version markers (`package3` and the payload's own block), a Home
//!   Menu theme, settings the person owns, console data under `Nintendo/` and a marker file. It refuses a folder that is not empty and a
//!   folder on the main card (through `guard`), so it can never touch somebody's card.
//! * `FakeWorld` is the matching online side: the newest Atmosphere (1.12.2), Hekate (6.5.5) and one fake app, `labpad`, with a small zip
//!   whose files are made up here. `FakeWorld::status` builds the care status of the folder the way the real status does, with the app's
//!   state read from the card's own install record.
//!
//! Everything written lives in the folder the caller names; nothing is downloaded and no key is involved.
use super::cards::{Card, CardPartition};
use super::care::{self, AppsRead, CardStatus, DeepRead};
use super::careapps::{AppIcon, AppItem, AppReason, InstalledApp, LatestApp};
use super::carecurrent::FirmwareOffer;
use super::careonline::{AtmosphereLatest, HekateLatest, Latest, OfficialFirmware, OnlineState};
use super::carestage::{
    DownloadSpec, ReleaseInfo, ReleaseQuery, SourceError, Sources as SourcesTrait,
};
use super::downloader::{Asset, Source};
use super::firmware::FirmwareRelease;
use super::fwverdict::Hos;
use super::{cardrecord, catalog, guard};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The label of a generated card.
pub const FAKE_LABEL: &str = "LABFAKE";
/// The file every generated card carries, so a lab tool can tell a generated card from a real one.
pub const MARKER: &str = "LAB-FAKE-CARD.txt";
/// The fake app every scenario installs, updates and keeps.
pub const ITEM_ID: &str = "labpad";
pub const ITEM_NAME: &str = "Lab Pad";
pub const ITEM_REPO: &str = "lab/labpad";
/// The newest version the fake source offers.
pub const ITEM_NEWEST: &str = "2.0.1";
/// The theme folder a generated card has (a Home Menu theme title id).
pub const THEME_ID: &str = "0100000000001000";
const ASSET_NAME: &str = "labpad-2.0.1.zip";

// ---------------------------------------------------------------------------------------------
// The fake source

/// A source with no network: releases and files are whatever the caller put in.
#[derive(Default)]
pub struct FakeSources {
    pub releases: RefCell<HashMap<String, ReleaseInfo>>,
    pub files: RefCell<HashMap<String, Vec<u8>>>,
    pub downloads: RefCell<Vec<String>>,
    /// Nothing may be downloaded (the network was not asked).
    pub offline: bool,
}

impl SourcesTrait for FakeSources {
    fn can_download(&self) -> bool {
        !self.offline
    }

    fn release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo, SourceError> {
        self.releases
            .borrow()
            .get(&query.repo.to_ascii_lowercase())
            .cloned()
            .ok_or(SourceError {
                code: "not_found",
                message: format!("no release for {}", query.repo),
            })
    }

    fn download(
        &self,
        spec: &DownloadSpec,
        dest: &Path,
        on_bytes: &mut dyn FnMut(u64),
    ) -> Result<(), SourceError> {
        self.downloads.borrow_mut().push(spec.name.clone());
        let bytes = self
            .files
            .borrow()
            .get(&spec.url)
            .cloned()
            .ok_or(SourceError {
                code: "network",
                message: format!("nothing at {}", spec.url),
            })?;
        let io_error = |e: io::Error| SourceError {
            code: "network",
            message: format!("the fake download could not be written: {e}"),
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        fs::write(dest, &bytes).map_err(io_error)?;
        on_bytes(bytes.len() as u64);
        Ok(())
    }
}

/// A zip of `(name, bytes)` entries.
pub fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(io::Cursor::new(&mut out));
        for (name, data) in entries {
            writer
                .start_file(
                    *name,
                    // A fixed time stamp: the same bytes every time, so a hash taken in one second equals one taken in the next.
                    zip::write::SimpleFileOptions::default()
                        .last_modified_time(zip::DateTime::default()),
                )
                .expect("a zip entry can be started in memory");
            writer
                .write_all(data)
                .expect("a zip entry can be written in memory");
        }
        writer.finish().expect("a zip can be finished in memory");
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ---------------------------------------------------------------------------------------------
// The bytes of the fake world

/// A `package3` header with the given release word and supported-system word (what the card reader parses).
pub fn package3(release: u32, supports: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x40];
    bytes[0..4].copy_from_slice(b"PK31");
    bytes[0x34..0x38].copy_from_slice(&supports.to_le_bytes());
    bytes[0x38..0x3c].copy_from_slice(&release.to_le_bytes());
    bytes
}

/// A Hekate payload carrying its own version block.
pub fn hekate_payload(major: u8, minor: u8, fix: u8) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x200];
    bytes[0x118..0x11c].copy_from_slice(b"ICTC");
    bytes[0x11c] = b'0' + major;
    bytes[0x11d] = b'0' + minor;
    bytes[0x11e] = b'0' + fix;
    bytes
}

/// Deterministic filler: `len` bytes that depend on `seed`, so two fake files are never equal by accident.
pub fn filler(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// The fake app's release zip: a payload at the card's root (a boot-time program, like a real payload tool, so the engine keeps another build
/// of it unless the install record proves it is its own), a program in `switch/` and a settings file.
pub fn item_zip() -> Vec<u8> {
    zip_of(&[
        ("LabPad.bin", &filler(3, 4096)),
        ("switch/labpad/labpad.nro", &filler(5, 2048)),
        ("config/labpad/config.ini", b"volume=5\n"),
    ])
}

fn ams_zip() -> Vec<u8> {
    zip_of(&[
        ("atmosphere/package3", &package3(0x010c0200, 0x17050000)),
        ("atmosphere/stratosphere.romfs", b"romfs"),
        ("hbmenu.nro", b"hbmenu 2"),
    ])
}

fn hekate_zip() -> Vec<u8> {
    let new = hekate_payload(6, 5, 5);
    zip_of(&[
        ("hekate_ctcaer_6.5.5.bin", &new),
        ("bootloader/update.bin", &new),
        ("bootloader/sys/nyx.bin", b"nyx 2"),
    ])
}

/// The fake system update: its version, archive name, address and how many files it has.
pub const FIRMWARE_VERSION: &str = "23.5.0";
pub const FIRMWARE_ASSET: &str = "Firmware.23.5.0.zip";
pub const FIRMWARE_URL: &str = "https://github.com/lab/Firmware.23.5.0.zip";
pub const FIRMWARE_REPO: &str = "lab/firmware";
pub const FIRMWARE_FILES: usize = 30;

/// One fake system update file: its bytes depend on `seed`, and (like a real NCA) its name is the first 32 hex characters of its own SHA-256.
pub fn firmware_nca(seed: u8, meta: bool) -> (String, Vec<u8>) {
    let mut bytes = filler(seed, 700 + usize::from(seed) * 3);
    bytes.extend_from_slice(if meta { b"CNMT" } else { b"NCA3" });
    let id = sha256_hex(&bytes)[..32].to_string();
    (
        if meta {
            format!("{id}.cnmt.nca")
        } else {
            format!("{id}.nca")
        },
        bytes,
    )
}

/// A fake system update of `count` files (every fifth one a content meta); another `seed_base` makes another version's set.
pub fn firmware_files(count: usize, seed_base: u8) -> Vec<(String, Vec<u8>)> {
    (0..count)
        .map(|i| firmware_nca(seed_base.wrapping_add(i as u8), i % 5 == 0))
        .collect()
}

/// The zip of a fake system update.
pub fn firmware_zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let entries: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    zip_of(&entries)
}

// ---------------------------------------------------------------------------------------------
// The generated card

/// What `build_card` can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAge {
    /// Atmosphere 1.12.2 and Hekate 6.5.5: the newest the fake world offers.
    Current,
    /// Atmosphere 1.12.1 and Hekate 6.5.4: one release behind, with a Home Menu theme the update will switch off.
    Behind,
    /// Nothing but the lab marker and the operating system's own folder: a blank card, which the plan sets up.
    Blank,
    /// The newest Atmosphere and Hekate, and a `firmware/` folder that already holds an older system update, a note and a file in a sub-folder.
    FirmwareFolder,
    /// The newest Atmosphere and Hekate, sys-patch, old signature patches next to the person's own patches, and an emuMMC kept as files whose
    /// Nintendo folder holds empty hash folders next to one that holds a game file: what the card tidy-up works on.
    Tidy,
}

/// The empty hash folders `CardAge::Tidy` puts under the emuMMC's `Contents/registered`, and the one that holds a file.
pub const TIDY_EMPTY_FOLDERS: usize = 6;
pub const TIDY_REGISTERED: &str = "emuMMC/SD00/Nintendo/Contents/registered";
pub const TIDY_KEPT_FOLDER: &str = "0000007F";

fn put(root: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{rel}: {e}"))?;
    }
    fs::write(&path, bytes).map_err(|e| format!("{rel}: {e}"))
}

/// Makes a Switch-card-shaped folder at `dir`. Refuses a folder that already holds anything (so a real card's folder can never be used by
/// mistake) and a folder on the main card.
pub fn build_card(dir: &Path, age: CardAge) -> Result<(), String> {
    guard::refuse_folder_on_main_card_for_labs_text(dir)?;
    match fs::read_dir(dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(format!(
                    "{} is not empty, so no lab card is made there. Choose a new or empty folder.",
                    dir.display()
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(dir)
                .map_err(|e| format!("{} could not be made: {e}", dir.display()))?;
        }
        Err(e) => return Err(format!("{} could not be read: {e}", dir.display())),
    }
    let (release, supports, hekate_fix) = match age {
        CardAge::Current | CardAge::FirmwareFolder | CardAge::Tidy => (0x010c0200, 0x17050000, 5),
        CardAge::Behind => (0x010c0100, 0x17000000, 4),
        CardAge::Blank => (0, 0, 0),
    };
    put(
        dir,
        MARKER,
        b"Generated by switch-sd-mgr lab-fake-card. Not a real card.\n",
    )?;
    if age == CardAge::Blank {
        // What a card looks like when the computer has only just formatted it.
        put(dir, "System Volume Information/IndexerVolumeGuid", b"{lab}")?;
        return Ok(());
    }
    put(dir, "atmosphere/package3", &package3(release, supports))?;
    put(dir, "atmosphere/stratosphere.romfs", b"romfs")?;
    put(
        dir,
        "atmosphere/config/system_settings.ini",
        b"[atmosphere]\nlab_setting = on\n",
    )?;
    put(
        dir,
        "bootloader/update.bin",
        &hekate_payload(6, 5, hekate_fix),
    )?;
    put(dir, "bootloader/sys/nyx.bin", b"nyx")?;
    put(
        dir,
        "bootloader/hekate_ipl.ini",
        b"[config]\nautoboot=0\n{Lab CFW}\nfss0=atmosphere/package3\n",
    )?;
    put(dir, "hbmenu.nro", b"hbmenu")?;
    put(dir, "switch/the-persons-own-app.nro", &filler(9, 1024))?;
    put(
        dir,
        &format!("atmosphere/contents/{THEME_ID}/romfs/theme.bin"),
        b"theme",
    )?;
    put(dir, "Nintendo/Contents/registered/x", b"console data")?;
    if age == CardAge::FirmwareFolder {
        for (name, bytes) in firmware_files(25, 100) {
            put(dir, &format!("firmware/{name}"), &bytes)?;
        }
        put(dir, "firmware/notes.txt", b"the person's own note")?;
        put(dir, "firmware/old/keep.bin", &filler(5, 2048))?;
    }
    if age == CardAge::Tidy {
        build_tidy_extras(dir)?;
    }
    Ok(())
}

/// What `CardAge::Tidy` adds to a current card.
fn build_tidy_extras(dir: &Path) -> Result<(), String> {
    // sys-patch is installed (its title id folder), so the old signature patches are redundant.
    put(
        dir,
        "atmosphere/contents/420000000000000B/exefs.nsp",
        b"sys-patch",
    )?;
    put(
        dir,
        "atmosphere/exefs_patches/es_patches/x.ips",
        b"PATCH-es",
    )?;
    put(
        dir,
        "atmosphere/exefs_patches/nfim_ctest/y.ips",
        b"PATCH-nfim",
    )?;
    // The person's own patch: another folder name, so it is never a signature patch.
    put(
        dir,
        "atmosphere/exefs_patches/bluetooth_patches/keep.ips",
        b"PATCH-bluetooth",
    )?;
    put(dir, "atmosphere/kip_patches/fs_patches/z.ips", b"PATCH-fs")?;
    // An emuMMC kept as files (sparse and tiny: only the layout is read), paired with its own Nintendo folder.
    put(
        dir,
        "emuMMC/emummc.ini",
        b"[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nnintendo_path=emuMMC/SD00/Nintendo\n",
    )?;
    put(dir, "emuMMC/SD00/file_based", b"")?;
    for (name, len) in [("BOOT0", 4u64 << 20), ("BOOT1", 4 << 20), ("00", 1 << 20)] {
        let path = dir.join("emuMMC/SD00/eMMC").join(name);
        fs::create_dir_all(path.parent().expect("a parent")).map_err(|e| format!("{name}: {e}"))?;
        let file = fs::File::create(&path).map_err(|e| format!("{name}: {e}"))?;
        file.set_len(len).map_err(|e| format!("{name}: {e}"))?;
    }
    for n in 0..TIDY_EMPTY_FOLDERS {
        let folder = dir.join(format!("{TIDY_REGISTERED}/{:08X}", 0x10 + n));
        fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    put(
        dir,
        &format!("{TIDY_REGISTERED}/{TIDY_KEPT_FOLDER}/00aa11bb22cc33dd44ee55ff66778899.nca"),
        &filler(3, 512),
    )?;
    Ok(())
}

/// The folder as the care code sees a card: a USB test card with one FAT partition mounted at `dir`.
pub fn card_of_dir(dir: &Path) -> Card {
    Card {
        device: "lab-fake".into(),
        size_bytes: 58_000_000_000,
        model: Some("Lab fake card".into()),
        role: "test_card",
        partitions: vec![CardPartition {
            device: "lab-fake-1".into(),
            label: Some(FAKE_LABEL.into()),
            fstype: Some("vfat".into()),
            size_bytes: 58_000_000_000,
            mounted_at: vec![dir.display().to_string()],
            emummc_partition: false,
            total_bytes: Some(58_000_000_000),
            free_bytes: Some(40_000_000_000),
        }],
        total_bytes: Some(58_000_000_000),
        free_bytes: Some(40_000_000_000),
    }
}

/// True when the folder carries the marker of a generated card.
pub fn is_fake_card(dir: &Path) -> bool {
    dir.join(MARKER).is_file()
}

// ---------------------------------------------------------------------------------------------
// The fake online side

/// The online facts, the sources and the definitions of the fake world.
pub struct FakeWorld {
    pub sources: FakeSources,
    pub latest: Latest,
    pub source_defs: Vec<Source>,
    /// The fake system update the firmware source offers (`FIRMWARE_VERSION`, `FIRMWARE_FILES` files).
    pub firmware: FirmwareOffer,
}

fn online_state() -> OnlineState {
    OnlineState {
        state: "checked",
        checked_at: None,
        age_seconds: Some(1),
        requests: 0,
        failed: 0,
        notes: vec![],
        message: String::new(),
        limited_until: None,
        limited_host: None,
    }
}

fn asset(name: &str, bytes: &[u8]) -> Asset {
    Asset {
        name: name.to_string(),
        browser_download_url: format!("https://github.com/lab/{name}"),
        sha256: Some(sha256_hex(bytes)),
        size: Some(bytes.len() as u64),
    }
}

impl FakeWorld {
    pub fn new() -> Self {
        let sources = FakeSources::default();
        let ams = ams_zip();
        let hekate = hekate_zip();
        let item = item_zip();
        let firmware_bytes = firmware_zip(&firmware_files(FIRMWARE_FILES, 1));
        let firmware_release = FirmwareRelease {
            version: FIRMWARE_VERSION.to_string(),
            asset_name: FIRMWARE_ASSET.to_string(),
            url: FIRMWARE_URL.to_string(),
            sha256: Some(sha256_hex(&firmware_bytes)),
            size: Some(firmware_bytes.len() as u64),
            published: None,
        };
        let release = |repo: &str, tag: &str, assets: Vec<Asset>| ReleaseInfo {
            tag: tag.into(),
            published: None,
            repo: repo.into(),
            assets,
            from_cache: false,
        };
        {
            let mut releases = sources.releases.borrow_mut();
            releases.insert(
                "atmosphere-nx/atmosphere".into(),
                release(
                    "Atmosphere-NX/Atmosphere",
                    "1.12.2",
                    vec![
                        asset("atmosphere-1.12.2.zip", &ams),
                        asset("fusee.bin", b"fusee"),
                    ],
                ),
            );
            releases.insert(
                "ctcaer/hekate".into(),
                release(
                    "CTCaer/hekate",
                    "6.5.5",
                    vec![asset("hekate_ctcaer_6.5.5_Nyx_1.9.5.zip", &hekate)],
                ),
            );
            releases.insert(
                ITEM_REPO.into(),
                release(ITEM_REPO, ITEM_NEWEST, vec![asset(ASSET_NAME, &item)]),
            );
        }
        {
            let mut files = sources.files.borrow_mut();
            for (name, bytes) in [
                ("atmosphere-1.12.2.zip", ams),
                ("fusee.bin", b"fusee".to_vec()),
                ("hekate_ctcaer_6.5.5_Nyx_1.9.5.zip", hekate),
                (ASSET_NAME, item),
            ] {
                files.insert(format!("https://github.com/lab/{name}"), bytes);
            }
            files.insert(FIRMWARE_URL.to_string(), firmware_bytes.clone());
        }
        let mut latest = Latest {
            official: Some(OfficialFirmware {
                version: Hos(23, 5, 0),
                published: None,
                source: "lab",
            }),
            atmosphere: Some(AtmosphereLatest {
                release: Hos(1, 12, 2),
                published: None,
                supports_up_to: Hos(23, 5, 0),
                read_from: "lab".into(),
                headers_disagree: false,
            }),
            hekate: Some(HekateLatest {
                release: Hos(6, 5, 5),
                published: None,
                nyx: None,
                supports_up_to: Some(Hos(23, 5, 0)),
                read_from: "lab",
            }),
            hekate_releases: Vec::new(),
            catalog: Some(vec![firmware_release.clone()]),
            firmware_repo: FIRMWARE_REPO.to_string(),
            online: online_state(),
            catalogue: None,
            catalogue_from: None,
            app_releases: Default::default(),
        };
        latest
            .hekate_releases
            .push((Hos(6, 5, 5), Some(Hos(23, 5, 0))));
        let source_defs = vec![
            serde_json::from_value(serde_json::json!({
                "id": ITEM_ID, "name": ITEM_NAME,
                "source": {"type": "github_release", "repo": ITEM_REPO}
            }))
            .expect("the fake source definition parses"),
        ];
        Self {
            sources,
            latest,
            source_defs,
            firmware: FirmwareOffer {
                release: firmware_release,
                repo: FIRMWARE_REPO.to_string(),
            },
        }
    }

    /// The fake app as the care status shows it, read from the install record on the card.
    fn app_item(root: &Path) -> AppItem {
        let record = cardrecord::read_record(root);
        let recorded = record.items.iter().find(|i| i.id == ITEM_ID);
        let installed_path = "LabPad.bin".to_string();
        let (status, code, message) = match recorded {
            None => ("not_installed", "not_on_card", "not on the card"),
            Some(item) => match item.version.as_deref() {
                None => (
                    "version_unknown",
                    "version_unreadable",
                    "installed, its version cannot be read",
                ),
                Some(v) => match catalog::compare_versions(v, ITEM_NEWEST) {
                    catalog::VersionOrder::Older => {
                        ("behind", "update_ready", "behind the newest version")
                    }
                    catalog::VersionOrder::Same => ("current", "up_to_date", "up to date"),
                    catalog::VersionOrder::Newer => {
                        ("ahead", "newer_than_list", "newer than the list")
                    }
                    catalog::VersionOrder::Unknown => {
                        ("different", "version_differs", "a different version")
                    }
                },
            },
        };
        AppItem {
            id: ITEM_ID.to_string(),
            name: ITEM_NAME.to_string(),
            summary: None,
            category: None,
            author: None,
            license: None,
            project_url: None,
            kind: "app",
            status,
            installed: recorded.map(|item| InstalledApp {
                version: item.version.clone(),
                read_from: "record",
                path: Some(installed_path),
            }),
            latest: Some(LatestApp {
                version: ITEM_NEWEST.to_string(),
                from: "github",
                updated: None,
            }),
            origins: Vec::new(),
            tracked_by: recorded.map(|_| "record"),
            recommended: false,
            left_alone: false,
            icon: AppIcon {
                kind: "monogram",
                path: None,
                name: None,
                letter: "L".to_string(),
            },
            reason: AppReason {
                code,
                message: message.to_string(),
            },
        }
    }

    /// The care status of the generated card at `dir`, the way the real status builds it, with the fake app's state from the card's record.
    pub fn status(&self, dir: &Path, now: &str) -> CardStatus {
        let card = card_of_dir(dir);
        let mut status = care::card_status_with_apps(
            &card,
            now,
            &self.latest,
            &DeepRead::default(),
            &AppsRead::none(),
        );
        status.apps.items = vec![Self::app_item(dir)];
        status
    }
}

impl Default for FakeWorld {
    fn default() -> Self {
        Self::new()
    }
}

/// A temporary work folder for a fake run: new, empty, below the system's temporary folder.
pub fn work_dir(name: &str) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ssm-lab-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{} could not be made: {e}", dir.display()))?;
    Ok(dir)
}

/// Removes a folder this module made: a generated lab card (it carries the marker) or a work folder below the system's temporary folder.
/// Anything else, and the main card's folder, is refused, so this can never delete a real card's files.
pub fn remove_generated(dir: &Path) -> Result<(), String> {
    guard::refuse_folder_on_main_card_for_labs_text(dir)?;
    if !dir.exists() {
        return Ok(());
    }
    let canonical = dir
        .canonicalize()
        .map_err(|e| format!("{} cannot be opened: {e}", dir.display()))?;
    let in_temp = std::env::temp_dir()
        .canonicalize()
        .is_ok_and(|temp| canonical.starts_with(&temp) && canonical != temp);
    if !(in_temp || is_fake_card(&canonical)) {
        return Err(format!(
            "{} is neither a generated lab card nor a temporary work folder, so it is not removed.",
            dir.display()
        ));
    }
    fs::remove_dir_all(&canonical)
        .map_err(|e| format!("{} could not be removed: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_lab_card_is_a_blank_card_to_the_classifier() {
        let base = std::env::temp_dir().join(format!("ssm-labfake-blank-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        build_card(&base, CardAge::Blank).unwrap();
        assert!(is_fake_card(&base));
        let card = card_of_dir(&base);
        let class = crate::core::cardfacts::classify(&crate::core::cardfacts::ClassifyInput {
            role: "test_card",
            fs_type: Some("vfat"),
            has_partitions: true,
            has_emummc_partition: false,
            root: Some(&base),
        });
        assert_eq!(class.kind, "blank", "{class:?}");
        assert!(card.partitions[0].mounted_at[0].contains("ssm-labfake-blank"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn only_what_this_module_made_is_removed() {
        let base = work_dir("remove").unwrap();
        let card = base.join("card");
        build_card(&card, CardAge::Current).unwrap();
        remove_generated(&card).unwrap();
        assert!(!card.exists());
        let plain = base.join("plain");
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("x"), b"x").unwrap();
        // A folder inside the temporary folder is a work folder; the temporary folder itself is never removed.
        remove_generated(&plain).unwrap();
        assert!(remove_generated(&std::env::temp_dir()).is_err());
        let _ = remove_generated(&base);
    }

    #[test]
    fn a_generated_card_is_a_switch_card_with_its_marker_and_a_second_one_is_refused_in_the_same_place()
     {
        let base = work_dir("fake-card").unwrap();
        let root = base.join("card");
        build_card(&root, CardAge::Behind).unwrap();
        assert!(is_fake_card(&root));
        let status = FakeWorld::new().status(&root, "2026-11-29T10:00:00Z");
        assert_eq!(status.card.kind, "switch_card");
        assert_eq!(status.start_up.atmosphere.status, "behind");
        assert_eq!(status.start_up.hekate.status, "behind");
        assert_eq!(status.apps.items[0].status, "not_installed");
        // A folder with anything in it is never used.
        let again = build_card(&root, CardAge::Current).unwrap_err();
        assert!(again.contains("not empty"), "{again}");
        let current = base.join("current");
        build_card(&current, CardAge::Current).unwrap();
        let status = FakeWorld::new().status(&current, "2026-11-29T10:00:00Z");
        assert_eq!(status.start_up.atmosphere.status, "current");
        assert_eq!(status.start_up.hekate.status, "current");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_fake_source_gives_the_same_bytes_every_time() {
        assert_eq!(item_zip(), item_zip());
        assert_ne!(filler(1, 16), filler(2, 16));
        let world = FakeWorld::new();
        let release = world
            .sources
            .release(&ReleaseQuery {
                repo: ITEM_REPO.into(),
                alt_repo: None,
                kind: "github_release".into(),
                alt_kind: None,
                prerelease: false,
            })
            .unwrap();
        assert_eq!(release.tag, ITEM_NEWEST);
        assert_eq!(release.assets[0].sha256, Some(sha256_hex(&item_zip())));
    }
}
