// ./src-tauri/src/core/titleinfo.rs
//! Names, publishers, display versions and icons of installed titles and packages (read-only).
//! Operational Notes: a title's Control content (ncm content type 3) is an NCA whose RomFS holds
//! `control.nacp` (the 0x4000-byte `nn::ns::ApplicationControlProperty`) and `icon_<Language>.dat`
//! (256x256 JPEG). The newest installed patch's Control overrides the base game's, exactly as the
//! console's menu does. Control NCAs are normally key-area encrypted; when a rights id is set the
//! ticket's title key is unwrapped with `titlekek_XX` (key material is never printed or kept).
//! An archived game (the console keeps its record, the files are gone) has no Control content; its name
//! and icon are read from the console's own application view cache (system save `8000000000000041`,
//! docs/FORMATS.md "Archived games") and nothing is reported as a problem for it.
//! Sources: the emuMMC's USER partition (BIS), the SD card's `Nintendo` folder (NAX0, core/sdstorage.rs)
//! and package files (NSP, NSZ, XCI, XCZ via core/nspfile.rs and core/ncz.rs). Nothing here writes
//! to a card; the only writes are the icon files of the owner-only icon cache the caller names.
use super::nand::{self, Keys};
use super::nspfile::{self, PackageReport};
use super::savefs::SaveContainer;
use super::sdstorage;
use super::titles::{self, Inventory, Record};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};

/// Size of a NACP.
pub const NACP_SIZE: usize = 0x4000;
const TITLE_ENTRY: usize = 0x300;
const MAX_CONTROL_NCA: u64 = 32 * 1024 * 1024;
const MAX_ROMFS: usize = 24 * 1024 * 1024;

/// The 16 language slots of the title table, in entry order: (icon file name, display name).
/// Entries 16 and 17 (Polish, Thai) exist only on 21.0.0+ and live outside the 0x3000-byte table.
pub const LANGUAGES: [(&str, &str); 16] = [
    ("AmericanEnglish", "American English"),
    ("BritishEnglish", "British English"),
    ("Japanese", "Japanese"),
    ("French", "French"),
    ("German", "German"),
    ("LatinAmericanSpanish", "Latin American Spanish"),
    ("Spanish", "Spanish"),
    ("Italian", "Italian"),
    ("Dutch", "Dutch"),
    ("CanadianFrench", "Canadian French"),
    ("Portuguese", "Portuguese"),
    ("Russian", "Russian"),
    ("Korean", "Korean"),
    ("TraditionalChinese", "Traditional Chinese"),
    ("SimplifiedChinese", "Simplified Chinese"),
    ("BrazilianPortuguese", "Brazilian Portuguese"),
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LanguageEntry {
    /// Icon file language name, for example `AmericanEnglish`.
    pub language: &'static str,
    pub name: String,
    pub publisher: String,
}

/// The parts of a NACP the manager shows or filters on.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Nacp {
    /// Non-empty title entries in table order.
    pub entries: Vec<LanguageEntry>,
    pub display_version: String,
    /// Languages the game supports (SupportedLanguageFlag bits, same order as the title table).
    pub supported_languages: Vec<&'static str>,
    /// Raw AttributeFlag (bit 0 demo, bit 1 retail interactive display).
    pub attributes: u32,
    pub startup_user_account: u8,
    pub parental_control_flags: u32,
    pub screenshot: u8,
    pub video_capture: u8,
    pub user_account_save_size: u64,
    pub user_account_save_journal_size: u64,
    pub device_save_size: u64,
    pub device_save_journal_size: u64,
    pub add_on_content_base_id: u64,
    pub save_data_owner_id: u64,
    pub presence_group_id: u64,
}

fn le32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap_or_default())
}

fn le64(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().unwrap_or_default())
}

fn text(d: &[u8]) -> String {
    let end = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    String::from_utf8_lossy(&d[..end]).trim().to_string()
}

/// Parses a NACP (layout verified against Switchbrew's NACP page).
pub fn parse_nacp(data: &[u8]) -> Result<Nacp> {
    if data.len() < NACP_SIZE {
        bail!("control.nacp is {} bytes, expected {NACP_SIZE}", data.len());
    }
    let entries = (0..LANGUAGES.len())
        .filter_map(|i| {
            let at = i * TITLE_ENTRY;
            let name = text(&data[at..at + 0x200]);
            let publisher = text(&data[at + 0x200..at + 0x300]);
            (!name.is_empty() || !publisher.is_empty()).then(|| LanguageEntry {
                language: LANGUAGES[i].0,
                name,
                publisher,
            })
        })
        .collect();
    let flags = le32(data, 0x302C);
    let supported_languages = (0..LANGUAGES.len())
        .filter(|i| flags & (1 << i) != 0)
        .map(|i| LANGUAGES[i].0)
        .collect();
    Ok(Nacp {
        entries,
        display_version: text(&data[0x3060..0x3070]),
        supported_languages,
        attributes: le32(data, 0x3028),
        startup_user_account: data[0x3025],
        parental_control_flags: le32(data, 0x3030),
        screenshot: data[0x3034],
        video_capture: data[0x3035],
        user_account_save_size: le64(data, 0x3080),
        user_account_save_journal_size: le64(data, 0x3088),
        device_save_size: le64(data, 0x3090),
        device_save_journal_size: le64(data, 0x3098),
        add_on_content_base_id: le64(data, 0x3070),
        save_data_owner_id: le64(data, 0x3078),
        presence_group_id: le64(data, 0x3038),
    })
}

/// Picks the entry to show: American English, then British English, then the first filled entry.
pub fn best_entry(entries: &[LanguageEntry]) -> Option<&LanguageEntry> {
    ["AmericanEnglish", "BritishEnglish"]
        .iter()
        .find_map(|lang| {
            entries
                .iter()
                .find(|e| e.language == *lang && !e.name.is_empty())
        })
        .or_else(|| entries.iter().find(|e| !e.name.is_empty()))
        .or_else(|| entries.first())
}

/// The decoded content of a Control NCA.
#[derive(Debug, Clone)]
pub struct ControlData {
    pub nacp: Nacp,
    /// The 0x4000 bytes of `control.nacp` as read (kept so the owner-only names cache can store them).
    pub nacp_raw: Vec<u8>,
    /// Icon JPEGs by language name.
    pub icons: BTreeMap<String, Vec<u8>>,
}

/// Picks the icon to show: the best name's language, then American English, then the first one.
pub fn best_icon<'a>(
    icons: &'a BTreeMap<String, Vec<u8>>,
    preferred: Option<&str>,
) -> Option<(&'a str, &'a [u8])> {
    preferred
        .and_then(|p| icons.get_key_value(p))
        .or_else(|| icons.get_key_value("AmericanEnglish"))
        .or_else(|| icons.iter().next())
        .map(|(k, v)| (k.as_str(), v.as_slice()))
}

/// Builds the control data from the files of a Control NCA's RomFS.
pub fn control_from_romfs(files: &BTreeMap<String, Vec<u8>>) -> Result<ControlData> {
    let nacp = files
        .get("control.nacp")
        .ok_or_else(|| anyhow!("the Control RomFS has no control.nacp"))?;
    let mut icons = BTreeMap::new();
    for (name, data) in files {
        if let Some(language) = name
            .strip_prefix("icon_")
            .and_then(|n| n.strip_suffix(".dat"))
            && data.starts_with(&[0xff, 0xd8])
        {
            icons.insert(language.to_string(), data.clone());
        }
    }
    Ok(ControlData {
        nacp: parse_nacp(nacp)?,
        nacp_raw: nacp.clone(),
        icons,
    })
}

/// Extracts `control.nacp` and the icons from a Control NCA (read-only). `title_key` is the unwrapped
/// title key when the NCA carries a rights id.
pub fn read_control<R: Read + Seek>(
    nca: &mut R,
    keys: &Keys,
    title_key: Option<[u8; 16]>,
) -> Result<ControlData> {
    let files = nand::extract_romfs_with_title_key(nca, keys, MAX_ROMFS, title_key)?;
    control_from_romfs(&files)
}

/// Rights id and key-revision of an NCA, and whether it needs a title key.
fn nca_rights(nca: &mut (impl Read + Seek), keys: &Keys) -> Result<(String, bool)> {
    let info = nand::nca_header_info(nca, keys)?;
    Ok((info.rights_id, info.uses_title_key))
}

/// The unwrapped title key for an NCA's rights id, from tickets given as (rights id hex, ticket bytes).
fn title_key_for(keys: &Keys, rights_id: &str, tickets: &[(String, Vec<u8>)]) -> Result<[u8; 16]> {
    let (_, ticket) = tickets
        .iter()
        .find(|(rid, _)| rid.eq_ignore_ascii_case(rights_id))
        .ok_or_else(|| {
            anyhow!(
                "no ticket for rights id {rights_id}: the Control content is title-key encrypted"
            )
        })?;
    let signature = u32::from_le_bytes(ticket.get(..4).context("ticket too short")?.try_into()?);
    let body = titles::ticket_body_offset(signature).context("unknown ticket signature type")?;
    let block = ticket
        .get(body + 0x40..body + 0x50)
        .context("ticket too short for its title key block")?;
    let revision = u8::from_str_radix(rights_id.get(30..32).unwrap_or("00"), 16).unwrap_or(0);
    nand::unwrap_title_key(keys, block, revision)
}

/// Reads a control NCA with the right key (key area, or the title key from `tickets`).
fn read_control_bytes(
    nca: &[u8],
    keys: &Keys,
    tickets: &[(String, Vec<u8>)],
) -> Result<ControlData> {
    let mut cursor = Cursor::new(nca);
    let (rights_id, uses_title_key) = nca_rights(&mut cursor, keys)?;
    let key = if uses_title_key {
        Some(title_key_for(keys, &rights_id, tickets)?)
    } else {
        None
    };
    read_control(&mut Cursor::new(nca), keys, key)
}

// ---------------------------------------------------------------------------------------------
// Results

/// Content sizes above this are treated as corrupt records (a real NCA is far smaller).
const MAX_PLAUSIBLE_CONTENT: u64 = 1 << 40;

/// Sums content sizes, skipping implausible ones; returns the sum and how many were skipped.
fn plausible_sum(sizes: impl Iterator<Item = u64>) -> (u64, usize) {
    sizes.fold((0, 0), |(sum, bad), size| {
        if size > MAX_PLAUSIBLE_CONTENT {
            (sum, bad + 1)
        } else {
            (sum + size, bad)
        }
    })
}

/// Bytes by kind of title, and where the application lives.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct SizeBreakdown {
    pub base: u64,
    pub update: u64,
    pub dlc: u64,
    pub other: u64,
    pub total: u64,
}

impl SizeBreakdown {
    fn add(&mut self, kind: &str, bytes: u64) {
        match kind {
            "application" => self.base += bytes,
            "patch" => self.update += bytes,
            "add-on" => self.dlc += bytes,
            _ => self.other += bytes,
        }
        self.total += bytes;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IconInfo {
    /// Language the icon belongs to.
    pub language: String,
    pub bytes: usize,
    /// File in the icon cache, when a cache was given.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TitleInfo {
    pub application_id: String,
    /// Best name and publisher (American English first), empty when no metadata could be read.
    pub name: String,
    pub publisher: String,
    pub display_version: String,
    /// Where the metadata came from: the title id and version of the record, and the Control content id.
    pub control_title_id: Option<String>,
    pub control_version: Option<u32>,
    pub control_content_id: Option<String>,
    pub entries: Vec<LanguageEntry>,
    pub nacp: Option<Nacp>,
    pub icon: Option<IconInfo>,
    /// The icon JPEG itself (not serialized; the GUI/MCP layer takes it from here or from the cache).
    #[serde(skip)]
    pub icon_bytes: Option<Vec<u8>>,
    pub sizes: SizeBreakdown,
    /// Storage of the application's records: "built-in user", "sd card" or "mixed".
    pub storage: String,
    pub update_version: Option<u32>,
    pub dlc_count: usize,
    /// The game is archived (uninstalled on the console, which still keeps its entry): there is no
    /// Control content on the card, so `problem` stays empty and the name, when there is one, comes
    /// from the console's own cache (`name_source` says so).
    pub archived: bool,
    /// Where the name came from: `control` (the game's Control content), `console_cache` (what the
    /// console cached for an archived game) or None (no name known).
    pub name_source: Option<&'static str>,
    /// Why the metadata is missing, when it is.
    pub problem: Option<String>,
    /// Things worth showing next to the title (for example sizes that look corrupt).
    pub warnings: Vec<String>,
}

impl TitleInfo {
    fn empty(application_id: &str) -> Self {
        Self {
            application_id: application_id.to_string(),
            name: String::new(),
            publisher: String::new(),
            display_version: String::new(),
            control_title_id: None,
            control_version: None,
            control_content_id: None,
            entries: Vec::new(),
            nacp: None,
            icon: None,
            icon_bytes: None,
            sizes: SizeBreakdown::default(),
            storage: String::new(),
            update_version: None,
            dlc_count: 0,
            archived: false,
            name_source: None,
            problem: None,
            warnings: Vec::new(),
        }
    }

    fn apply_control(
        &mut self,
        control: ControlData,
        source: (&str, u32, &str),
        cache: Option<&IconCache>,
    ) {
        if let Some(cache) = cache
            && source.2 != CONSOLE_CACHE_ID
        {
            cache.keep_control(&self.application_id, source.1, source.2, &control);
        }
        let best = best_entry(&control.nacp.entries).cloned();
        self.name = best.as_ref().map(|e| e.name.clone()).unwrap_or_default();
        self.publisher = best
            .as_ref()
            .map(|e| e.publisher.clone())
            .unwrap_or_default();
        self.display_version = control.nacp.display_version.clone();
        self.entries = control.nacp.entries.clone();
        self.control_title_id = Some(source.0.to_string());
        self.control_version = Some(source.1);
        self.control_content_id = Some(source.2.to_string());
        if let Some((language, bytes)) =
            best_icon(&control.icons, best.as_ref().map(|e| e.language))
        {
            let path = cache.and_then(|c| {
                c.store(&self.application_id, source.1, source.2, bytes)
                    .ok()
                    .map(|p| p.display().to_string())
            });
            self.icon = Some(IconInfo {
                language: language.to_string(),
                bytes: bytes.len(),
                path,
            });
            self.icon_bytes = Some(bytes.to_vec());
        }
        self.nacp = Some(control.nacp);
        self.name_source = Some(if source.2 == CONSOLE_CACHE_ID {
            "console_cache"
        } else {
            "control"
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Icon cache

/// Owner-only cache of icon JPEGs. A file is named
/// `<application id>-v<version>-<first 8 hex of the Control content id>.jpg`: the Control content id
/// changes whenever an update changes the artwork, so a stale icon can never be served.
///
/// It can also remember what a Control said about a game (its `control.nacp`: name, publisher, display version) in an owner-only folder of the
/// console whose keys opened it (`with_names`: `<folder>/<console code>/<application id>-v<version>-<content id>.nacp`), so the next look at the same
/// card is instant and one console's cache is never read for another. The cache holds no key and nothing the card does not already show.
#[derive(Debug, Clone)]
pub struct IconCache {
    dir: PathBuf,
    /// Where the names of the console that was read are kept (None: they are not).
    names: Option<PathBuf>,
}

impl IconCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            names: None,
        }
    }

    /// Also keeps (and reuses) what each Control said, under `folder/<console code of these keys>`. Without a console code (a keys file with no
    /// device-unique key) nothing is kept.
    pub fn with_names(mut self, folder: impl Into<PathBuf>, keys: &Keys) -> Self {
        self.names = super::keyfile::console_fingerprint(keys).map(|code| folder.into().join(code));
        self
    }

    fn names_path(&self, application_id: &str, version: u32, control_id: &str) -> Option<PathBuf> {
        let short: String = control_id.chars().take(16).collect();
        self.names
            .as_ref()
            .map(|dir| dir.join(format!("{application_id}-v{version}-{short}.nacp")))
    }

    /// What this console's Control for the game said last time, if it was kept and its picture is still there: the next look needs no
    /// decryption at all.
    pub fn load_control(
        &self,
        application_id: &str,
        version: u32,
        control_id: &str,
    ) -> Option<ControlData> {
        let raw = std::fs::read(self.names_path(application_id, version, control_id)?).ok()?;
        let nacp = parse_nacp(&raw).ok()?;
        let mut icons = BTreeMap::new();
        // A kept name without its kept picture is read again, so the picture comes back too.
        let jpeg = std::fs::read(self.find(application_id, version, control_id)?).ok()?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return None;
        }
        icons.insert("AmericanEnglish".to_string(), jpeg);
        Some(ControlData {
            nacp,
            nacp_raw: raw,
            icons,
        })
    }

    /// Keeps what a Control said (atomically, owner-only). Failing to keep it is never a problem for the read.
    pub fn keep_control(
        &self,
        application_id: &str,
        version: u32,
        control_id: &str,
        control: &ControlData,
    ) {
        let Some(path) = self.names_path(application_id, version, control_id) else {
            return;
        };
        if control.nacp_raw.len() != NACP_SIZE || path.is_file() {
            return;
        }
        if let Some(dir) = path.parent() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            if builder.create(dir).is_err() {
                return;
            }
        }
        let temp = path.with_extension("nacp.partial");
        let written = {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options
                .open(&temp)
                .and_then(|mut file| file.write_all(&control.nacp_raw))
        };
        if written.is_err() || std::fs::rename(&temp, &path).is_err() {
            let _ = std::fs::remove_file(&temp);
        }
    }

    pub fn path_for(&self, application_id: &str, version: u32, control_id: &str) -> PathBuf {
        let short: String = control_id.chars().take(8).collect();
        self.dir
            .join(format!("{application_id}-v{version}-{short}.jpg"))
    }

    /// The cached icon file, if present.
    pub fn find(&self, application_id: &str, version: u32, control_id: &str) -> Option<PathBuf> {
        let path = self.path_for(application_id, version, control_id);
        path.is_file().then_some(path)
    }

    /// Writes the icon (atomically, mode 0600; the folder is created 0700) unless it is already cached.
    pub fn store(
        &self,
        application_id: &str,
        version: u32,
        control_id: &str,
        jpeg: &[u8],
    ) -> Result<PathBuf> {
        let path = self.path_for(application_id, version, control_id);
        if path.is_file() {
            return Ok(path);
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.dir)?;
        let temp = path.with_extension("jpg.partial");
        {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&temp)?;
            file.write_all(jpeg)?;
        }
        std::fs::rename(&temp, &path)?;
        Ok(path)
    }
}

// ---------------------------------------------------------------------------------------------
// Installed titles

fn storage_label(records: &[Record]) -> String {
    let mut kinds: Vec<&str> = records.iter().map(|r| r.storage.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    match kinds.len() {
        0 => String::new(),
        1 => kinds[0].to_string(),
        _ => "mixed".to_string(),
    }
}

/// The record whose Control supplies the metadata (newest patch with a Control, else the base) and
/// that Control content.
fn control_source(records: &[Record]) -> Option<(&Record, &titles::ContentRef)> {
    let mut candidates: Vec<&Record> = records
        .iter()
        .filter(|r| r.kind == "patch" || r.kind == "application")
        .collect();
    // Newest patch first, then the base.
    candidates.sort_by_key(|r| (r.kind != "patch", std::cmp::Reverse(r.version)));
    candidates.into_iter().find_map(|r| {
        r.contents
            .iter()
            .find(|c| c.content_type == 3)
            .map(|c| (r, c))
    })
}

fn id16(content_id: &str) -> Option<[u8; 16]> {
    let bytes: Vec<u8> = (0..content_id.len() / 2)
        .map(|i| u8::from_str_radix(content_id.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    bytes.try_into().ok()
}

/// Everything the metadata pass needs from an emuMMC.
pub struct InstalledOptions<'a> {
    /// First part of the image or the card device (a `card:LABEL` is resolved by the caller).
    pub image: &'a Path,
    pub base_offset: u64,
    pub keys: &'a Keys,
    /// Mounted SD card root, for SD-stored titles.
    pub sd_root: Option<&'a Path>,
    /// Keys and folder for the SD content when they are already known (a card read without its emuMMC: the SD seed then comes from the keys file,
    /// see `core::sysnand`). `None`: the seed is read from the emuMMC's own NAND, as always.
    pub sd_access: Option<(&'a sdstorage::SdKeys, &'a Path)>,
    /// Only this application.
    pub only: Option<u64>,
    pub cache: Option<&'a IconCache>,
    /// Told as the read goes on (a screen can show each game as its name arrives). None for callers that only want the result.
    pub on_event: Option<&'a dyn Fn(TitleEvent<'_>)>,
}

/// What the metadata pass reports while it works.
pub enum TitleEvent<'a> {
    /// The Control data of one installed (not archived) game was read; `index` counts from 1 of `total`.
    Title {
        index: usize,
        total: usize,
        info: &'a TitleInfo,
    },
    /// The console's name cache is about to be read for `archived` archived games (the long read).
    RememberedNames { archived: usize },
    /// The name cache read is over (it worked or it did not).
    RememberedDone,
}

fn sd_access(
    opts: &InstalledOptions,
    seed_source: &Path,
) -> Result<Option<(sdstorage::SdKeys, PathBuf)>> {
    let Some(root) = opts.sd_root else {
        return Ok(None);
    };
    let source = nand::SplitImage::open(seed_source)?;
    let (seed, _) = sdstorage::read_seed_from_nand(source, opts.base_offset, opts.keys)?;
    let sd = sdstorage::derive_sd_keys(opts.keys, &seed)?;
    Ok(Some((sd, sdstorage::nintendo_dir(root)?)))
}

/// Reads one SD-resident NCA (decrypted) into memory.
fn read_sd_nca(nintendo: &Path, sd: &sdstorage::SdKeys, content_id: &str) -> Result<Vec<u8>> {
    let id = id16(content_id).context("bad content id")?;
    let file = nintendo
        .join("Contents/registered")
        .join(sdstorage::registered_folder(&id))
        .join(format!("{content_id}.nca"));
    let path = sdstorage::nax_path(nintendo, &file)?;
    let mut out = Vec::new();
    if file.is_dir() {
        let chunks = sdstorage::ChunkedFile::open(&file)?;
        sdstorage::NaxReader::open(chunks, &path, sd)?.read_to_end(&mut out)?;
    } else {
        let f = std::fs::File::open(&file)
            .with_context(|| format!("{} is not on the SD card", file.display()))?;
        sdstorage::NaxReader::open(f, &path, sd)?.read_to_end(&mut out)?;
    }
    Ok(out)
}

/// Names, versions and icons of the games of an inventory built from the card's own files (`core::sysnand`), where every record is on the memory card
/// and no emuMMC is read. Read-only.
pub fn infos_for_card_inventory(
    inventory: &Inventory,
    opts: &InstalledOptions,
) -> Result<Vec<TitleInfo>> {
    infos_from_inventory(inventory, &[], opts)
}

/// Metadata for every installed application of an emuMMC (or the one in `only`), read-only.
pub fn installed_titles_info(opts: &InstalledOptions) -> Result<Vec<TitleInfo>> {
    installed_inventory_and_info(opts).map(|(_, infos)| infos)
}

/// Like `installed_titles_info`, and also the inventory (records with their storage and contents) the
/// infos were built from, so a caller can split sizes by storage without reading the system saves twice.
pub fn installed_inventory_and_info(
    opts: &InstalledOptions,
) -> Result<(Inventory, Vec<TitleInfo>)> {
    let source = nand::SplitImage::open(opts.image)?;
    let mut raw = titles::load_from_system(source, opts.base_offset, opts.keys)?;
    // SD-stored titles are listed in the SD card's own content database (encrypted with the SD seed).
    if let Some(root) = opts.sd_root
        && let Ok(source) = nand::SplitImage::open(opts.image)
        && let Ok((seed, _)) = sdstorage::read_seed_from_nand(source, opts.base_offset, opts.keys)
    {
        raw.ncm_sd_db = titles::read_sd_content_db(root, opts.keys, &seed).unwrap_or(None);
    }
    let inventory = titles::inventory(&raw)?;
    let tickets: Vec<(String, Vec<u8>)> = titles::parse_tickets(&raw.tickets.0, &raw.tickets.1)
        .into_iter()
        .filter_map(|t| {
            let bytes = raw
                .tickets
                .1
                .get(t.slot * titles::TICKET_SLOT..(t.slot + 1) * titles::TICKET_SLOT)?;
            Some((t.rights_id, bytes.to_vec()))
        })
        .collect();
    let infos = infos_from_inventory(&inventory, &tickets, opts)?;
    Ok((inventory, infos))
}

fn infos_from_inventory(
    inventory: &Inventory,
    tickets: &[(String, Vec<u8>)],
    opts: &InstalledOptions,
) -> Result<Vec<TitleInfo>> {
    let wanted: Vec<_> = inventory
        .apps
        .iter()
        .filter(|a| {
            opts.only
                .is_none_or(|id| u64::from_str_radix(&a.application_id, 16).ok() == Some(id))
        })
        .collect();
    let mut infos: Vec<TitleInfo> = wanted
        .iter()
        .map(|app| {
            let mut info = TitleInfo::empty(&app.application_id);
            for r in &app.records {
                let (bytes, bad) = plausible_sum(r.contents.iter().map(|c| c.size));
                info.sizes.add(r.kind, bytes);
                if bad > 0 {
                    info.warnings.push(format!(
                        "{} content size(s) of {} look corrupt and are not counted",
                        bad, r.title_id
                    ));
                }
            }
            info.storage = storage_label(&app.records);
            info.update_version = app
                .records
                .iter()
                .filter(|r| r.kind == "patch")
                .map(|r| r.version)
                .max();
            info.dlc_count = app.records.iter().filter(|r| r.kind == "add-on").count();
            info
        })
        .collect();

    // Fetch the NAND-resident Control NCAs in one pass over the USER partition.
    let plan: Vec<Option<(&Record, &titles::ContentRef)>> = wanted
        .iter()
        .map(|app| control_source(&app.records))
        .collect();
    let mut nand_ncas: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    // A Control this console said before (kept with its picture) is not read from the card again.
    let kept = |app: &str, record: &Record, content: &titles::ContentRef| {
        opts.cache.is_some_and(|c| {
            c.load_control(app, record.version, &content.content_id)
                .is_some()
        })
    };
    let needs_nand: Vec<&titles::ContentRef> = plan
        .iter()
        .zip(&wanted)
        .filter_map(|(entry, app)| entry.as_ref().map(|e| (e, app)))
        .filter(|((r, c), app)| r.storage == "built-in user" && !kept(&app.application_id, r, c))
        .map(|((_, c), _)| *c)
        .collect();
    if !needs_nand.is_empty() {
        let source = nand::SplitImage::open(opts.image)?;
        nand::with_partition_files(source, opts.base_offset, opts.keys, "USER", |files| {
            for content in &needs_nand {
                let Some(id) = id16(&content.content_id) else {
                    continue;
                };
                let path = format!(
                    "Contents/registered/{}/{}.nca/00",
                    sdstorage::registered_folder(&id),
                    content.content_id
                );
                if files.file_len(&path).is_ok_and(|n| n <= MAX_CONTROL_NCA) {
                    let mut data = Vec::new();
                    files.read_file(&path, &mut |chunk| {
                        data.extend_from_slice(chunk);
                        Ok(())
                    })?;
                    nand_ncas.insert(content.content_id.clone(), data);
                }
            }
            Ok(())
        })?;
    }
    let sd = if plan.iter().flatten().any(|(r, _)| r.storage == "sd card") {
        match opts.sd_access {
            Some((keys, folder)) => Some((keys.clone(), folder.to_path_buf())),
            None => sd_access(opts, opts.image).unwrap_or(None),
        }
    } else {
        None
    };

    for (info, app) in infos.iter_mut().zip(&wanted) {
        info.archived = app.is_archived();
    }
    let total_installed = infos.iter().filter(|i| !i.archived).count();
    let mut index = 0usize;
    for (info, entry) in infos.iter_mut().zip(plan) {
        // An archived game has no Control content on purpose: that is not a problem.
        if info.archived {
            continue;
        }
        index += 1;
        let report = |info: &TitleInfo| {
            if let Some(on_event) = opts.on_event {
                on_event(TitleEvent::Title {
                    index,
                    total: total_installed,
                    info,
                });
            }
        };
        let Some((record, content)) = entry else {
            info.problem = Some("the application has no Control content registered".into());
            report(info);
            continue;
        };
        if let Some(control) = opts
            .cache
            .and_then(|c| c.load_control(&info.application_id, record.version, &content.content_id))
        {
            info.apply_control(
                control,
                (&record.title_id, record.version, &content.content_id),
                opts.cache,
            );
            report(info);
            continue;
        }
        let nca = match record.storage.as_str() {
            "built-in user" => nand_ncas
                .get(&content.content_id)
                .cloned()
                .ok_or_else(|| anyhow!("the Control NCA is not in the USER partition")),
            "sd card" => match &sd {
                Some((keys, nintendo)) => read_sd_nca(nintendo, keys, &content.content_id),
                None => Err(anyhow!(
                    "the application is stored on the SD card: give the mounted card with --sd"
                )),
            },
            other => Err(anyhow!("unsupported storage {other}")),
        };
        match nca.and_then(|n| read_control_bytes(&n, opts.keys, tickets)) {
            Ok(control) => info.apply_control(
                control,
                (&record.title_id, record.version, &content.content_id),
                opts.cache,
            ),
            Err(error) => info.problem = Some(format!("{error:#}")),
        }
        report(info);
    }
    // Archived games: the console's own cache still knows their name and icon.
    let archived: BTreeSet<u64> = infos
        .iter()
        .filter(|i| i.archived)
        .filter_map(|i| u64::from_str_radix(&i.application_id, 16).ok())
        .collect();
    if !archived.is_empty() {
        if let Some(on_event) = opts.on_event {
            on_event(TitleEvent::RememberedNames {
                archived: archived.len(),
            });
        }
        let read = nand::SplitImage::open(opts.image)
            .and_then(|source| read_console_cache(source, opts.base_offset, opts.keys, &archived));
        if let Some(on_event) = opts.on_event {
            on_event(TitleEvent::RememberedDone);
        }
        match read {
            Ok(found) => {
                for info in infos.iter_mut().filter(|i| i.archived) {
                    let Some(cached) = u64::from_str_radix(&info.application_id, 16)
                        .ok()
                        .and_then(|id| found.get(&id))
                    else {
                        continue;
                    };
                    let id = info.application_id.clone();
                    info.apply_control(
                        cached.control.clone(),
                        (&id, cached.version, CONSOLE_CACHE_ID),
                        opts.cache,
                    );
                    // The sizes and kinds come from the records, not from the cache.
                    info.control_content_id = None;
                }
            }
            Err(error) => {
                for info in infos.iter_mut().filter(|i| i.archived) {
                    info.warnings.push(format!(
                        "the console's name cache could not be read ({error:#}), so this game has no name"
                    ));
                }
            }
        }
    }
    Ok(infos)
}

// ---------------------------------------------------------------------------------------------
// The console's name cache (what it remembers of an archived game)

/// The system save the console keeps its application view cache in (docs/FORMATS.md).
pub const NS_VIEW_CACHE_SAVE: &str = "/save/8000000000000041";
/// Stands in for the Control content id of a name that came from the console's cache.
pub const CONSOLE_CACHE_ID: &str = "console-cache";

/// What the console's cache holds for one application: the Control data of its newest cached version.
#[derive(Debug, Clone)]
pub struct CachedControl {
    pub version: u32,
    pub control: ControlData,
}

/// Splits the name of a cache file (without `.val`) into application id, version and language tag:
/// 20 bytes in hex, the application id and the version little endian, then the tag (for example
/// `en-US`) padded with zero bytes.
pub fn parse_cache_key(name: &str) -> Option<(u64, u32, String)> {
    if name.len() != 40 {
        return None;
    }
    let bytes: Vec<u8> = (0..20)
        .map(|i| u8::from_str_radix(name.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    let id = u64::from_le_bytes(bytes[..8].try_into().ok()?);
    let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let end = bytes[12..].iter().position(|b| *b == 0).unwrap_or(8);
    let tag = std::str::from_utf8(&bytes[12..12 + end]).ok()?.to_string();
    Some((id, version, tag))
}

/// The Control data in one cache value: the 0x4000-byte NACP, then the icon (a 256x256 JPEG in
/// `cache0`, a smaller copy in `cache1`).
pub fn control_from_cache_value(value: &[u8], tag: &str) -> Result<ControlData> {
    if value.len() < NACP_SIZE {
        bail!(
            "a cache entry is {} bytes, expected at least {NACP_SIZE}",
            value.len()
        );
    }
    let nacp = parse_nacp(&value[..NACP_SIZE])?;
    let mut icons = BTreeMap::new();
    let jpeg = &value[NACP_SIZE..];
    if jpeg.starts_with(&[0xff, 0xd8]) {
        let language = match tag {
            "en-US" => "AmericanEnglish",
            "en-GB" => "BritishEnglish",
            _ => "AmericanEnglish",
        };
        icons.insert(language.to_string(), jpeg.to_vec());
    }
    Ok(ControlData {
        nacp,
        nacp_raw: value[..NACP_SIZE].to_vec(),
        icons,
    })
}

/// For each wanted application, the `cache0` file of its newest cached version, from a listing of the
/// cache save's file paths.
pub fn pick_cache_files<'a>(
    paths: impl Iterator<Item = &'a str>,
    wanted: &BTreeSet<u64>,
) -> BTreeMap<u64, (u32, String, String)> {
    let mut best: BTreeMap<u64, (u32, String, String)> = BTreeMap::new();
    for path in paths {
        let Some(name) = path
            .strip_prefix("/cache0/")
            .and_then(|n| n.strip_suffix(".val"))
        else {
            continue;
        };
        let Some((id, version, tag)) = parse_cache_key(name) else {
            continue;
        };
        if !wanted.contains(&id) {
            continue;
        }
        if best.get(&id).is_none_or(|(v, _, _)| version > *v) {
            best.insert(id, (version, tag, path.to_string()));
        }
    }
    best
}

/// Reads the console's cached Control data for these applications (read-only). An application the
/// cache does not know is simply missing from the result.
pub fn read_console_cache<R: Read + Seek>(
    source: R,
    base: u64,
    keys: &Keys,
    wanted: &BTreeSet<u64>,
) -> Result<BTreeMap<u64, CachedControl>> {
    let files = nand::extract_system_files(source, base, keys, &[NS_VIEW_CACHE_SAVE.to_string()])?;
    let bytes = files
        .into_iter()
        .next()
        .map(|(_, data)| data)
        .context("the application view cache save is missing")?;
    let save = SaveContainer::parse(bytes)?;
    let listing = save.list_files()?;
    let picked = pick_cache_files(listing.iter().map(|(p, _)| p.as_str()), wanted);
    let mut found = BTreeMap::new();
    for (id, (version, tag, path)) in picked {
        // One unreadable entry costs only that game's name.
        let Ok(value) = save.read_file(&path) else {
            continue;
        };
        if let Ok(control) = control_from_cache_value(&value, &tag) {
            found.insert(id, CachedControl { version, control });
        }
    }
    Ok(found)
}

// ---------------------------------------------------------------------------------------------
// Packages

/// Metadata for the applications in a package file (NSP, NSZ, XCI, XCZ): one entry per application
/// (a patch-only package yields its base application id).
pub fn package_titles_info(
    path: &Path,
    keys: &Keys,
    cache: Option<&IconCache>,
) -> Result<Vec<TitleInfo>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let report = nspfile::inspect_source(
        &mut file,
        len,
        &path.display().to_string(),
        &extension,
        Some(keys),
        false,
    )?;
    let (_, listing, _) = nspfile::list_package(&mut file, len)?;
    let entry_for = |stem: &str| {
        listing.entries.iter().find(|e| {
            let name = e.name.rsplit('/').next().unwrap_or(&e.name);
            name.split('.').next() == Some(stem)
                && (name.ends_with(".nca") || name.ends_with(".ncz"))
        })
    };
    // Ticket bytes by rights id.
    let mut tickets: Vec<(String, Vec<u8>)> = Vec::new();
    for t in &report.tickets {
        if let Some(entry) = listing
            .entries
            .iter()
            .find(|e| e.name.rsplit('/').next() == Some(t.name.as_str()))
            && entry.size <= 4096
        {
            let mut data = vec![0u8; entry.size as usize];
            let mut window = nspfile::Window::new(&mut file, entry.offset, entry.size);
            window.read_exact(&mut data)?;
            tickets.push((t.rights_id.clone(), data));
        }
    }
    let id_of = |s: &str| u64::from_str_radix(s, 16).unwrap_or(0);
    let mut by_app: BTreeMap<u64, Vec<&nspfile::MetaInfo>> = BTreeMap::new();
    for meta in &report.metas {
        let app = match meta.meta_type {
            0x80 => id_of(&meta.title_id),
            0x81 | 0x82 => meta.related_id.as_deref().map(id_of).unwrap_or(0),
            _ => continue,
        };
        by_app.entry(app).or_default().push(meta);
    }
    let mut infos = Vec::new();
    for (app, metas) in by_app {
        let mut info = TitleInfo::empty(&format!("{app:016x}"));
        for meta in &metas {
            let kind = match meta.meta_type {
                0x80 => "application",
                0x81 => "patch",
                _ => "add-on",
            };
            let bytes = meta
                .contents
                .iter()
                .filter(|c| c.content_type != "DeltaFragment")
                .map(|c| c.size)
                .sum();
            info.sizes.add(kind, bytes);
        }
        info.storage = "package".into();
        info.update_version = metas
            .iter()
            .filter(|m| m.meta_type == 0x81)
            .map(|m| m.version)
            .max();
        info.dlc_count = metas.iter().filter(|m| m.meta_type == 0x82).count();
        // Newest patch's Control first, then the base's.
        let mut sources: Vec<&&nspfile::MetaInfo> = metas
            .iter()
            .filter(|m| m.meta_type == 0x80 || m.meta_type == 0x81)
            .collect();
        sources.sort_by_key(|m| (m.meta_type != 0x81, std::cmp::Reverse(m.version)));
        let control = sources.iter().find_map(|m| {
            m.contents
                .iter()
                .find(|c| c.content_type == "Control" && c.present)
                .map(|c| (*m, c))
        });
        match control {
            None => {
                info.problem =
                    Some("the package has no Control content for this application".into());
            }
            Some((meta, content)) => {
                let result = (|| -> Result<ControlData> {
                    let entry = entry_for(&content.id)
                        .ok_or_else(|| anyhow!("the Control NCA is not in the package"))?;
                    if entry.size > MAX_CONTROL_NCA {
                        bail!("the Control NCA is implausibly large");
                    }
                    let mut window = nspfile::Window::new(&mut file, entry.offset, entry.size);
                    let mut nca = Vec::new();
                    if entry.name.ends_with(".ncz") {
                        super::ncz::NczReader::open(&mut window)?.read_to_end(&mut nca)?;
                    } else {
                        window.read_to_end(&mut nca)?;
                    }
                    read_control_bytes(&nca, keys, &tickets)
                })();
                match result {
                    Ok(control) => info.apply_control(
                        control,
                        (&meta.title_id, meta.version, &content.id),
                        cache,
                    ),
                    Err(error) => info.problem = Some(format!("{error:#}")),
                }
            }
        }
        infos.push(info);
    }
    Ok(infos)
}

/// The report of a package, for callers that need both (for example the GUI's package preview).
pub fn package_report(path: &Path, keys: &Keys) -> Result<PackageReport> {
    nspfile::inspect(path, Some(keys), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::titles::{App, ContentRef};

    fn nacp_bytes() -> Vec<u8> {
        let mut d = vec![0u8; NACP_SIZE];
        let put =
            |d: &mut Vec<u8>, at: usize, s: &str| d[at..at + s.len()].copy_from_slice(s.as_bytes());
        put(&mut d, 0, "Pokemon Quest");
        put(&mut d, 0x200, "Game Freak");
        put(&mut d, TITLE_ENTRY * 2, "ポケモンクエスト");
        put(&mut d, TITLE_ENTRY * 2 + 0x200, "ゲームフリーク");
        put(&mut d, 0x3060, "1.0.4");
        d[0x3025] = 1;
        d[0x3028..0x302C].copy_from_slice(&1u32.to_le_bytes());
        d[0x302C..0x3030].copy_from_slice(&0b101u32.to_le_bytes());
        d[0x3070..0x3078].copy_from_slice(&0x01005d100807b000u64.to_le_bytes());
        d[0x3080..0x3088].copy_from_slice(&0x80000u64.to_le_bytes());
        d
    }

    #[test]
    fn a_nacp_is_parsed_at_the_documented_offsets() {
        let nacp = parse_nacp(&nacp_bytes()).unwrap();
        assert_eq!(nacp.entries.len(), 2);
        assert_eq!(nacp.entries[0].language, "AmericanEnglish");
        assert_eq!(nacp.entries[0].name, "Pokemon Quest");
        assert_eq!(nacp.entries[0].publisher, "Game Freak");
        assert_eq!(nacp.entries[1].language, "Japanese");
        assert_eq!(nacp.entries[1].publisher, "ゲームフリーク");
        assert_eq!(nacp.display_version, "1.0.4");
        assert_eq!(nacp.startup_user_account, 1);
        assert_eq!(nacp.attributes, 1);
        assert_eq!(
            nacp.supported_languages,
            vec!["AmericanEnglish", "Japanese"]
        );
        assert_eq!(nacp.add_on_content_base_id, 0x01005d100807b000);
        assert_eq!(nacp.user_account_save_size, 0x80000);
        assert!(parse_nacp(&[0u8; 100]).is_err());
    }

    #[test]
    fn language_selection_prefers_american_then_british_then_the_first_filled() {
        let entry = |language: &'static str, name: &str| LanguageEntry {
            language,
            name: name.into(),
            publisher: String::new(),
        };
        let all = vec![
            entry("Japanese", "J"),
            entry("BritishEnglish", "B"),
            entry("AmericanEnglish", "A"),
        ];
        assert_eq!(best_entry(&all).unwrap().name, "A");
        assert_eq!(best_entry(&all[..2]).unwrap().name, "B");
        assert_eq!(best_entry(&all[..1]).unwrap().name, "J");
        let blank = vec![entry("AmericanEnglish", ""), entry("French", "F")];
        assert_eq!(best_entry(&blank).unwrap().name, "F");
        assert!(best_entry(&[]).is_none());
    }

    #[test]
    fn control_romfs_files_become_nacp_and_icons() {
        let mut files = BTreeMap::new();
        files.insert("control.nacp".to_string(), nacp_bytes());
        files.insert(
            "icon_AmericanEnglish.dat".to_string(),
            vec![0xff, 0xd8, 1, 2],
        );
        files.insert("icon_Japanese.dat".to_string(), vec![0xff, 0xd8, 3]);
        files.insert("icon_French.dat".to_string(), vec![9, 9, 9]); // not a JPEG: ignored
        files.insert("other.bin".to_string(), vec![1]);
        let control = control_from_romfs(&files).unwrap();
        assert_eq!(control.icons.len(), 2);
        assert_eq!(
            best_icon(&control.icons, Some("Japanese")).unwrap().0,
            "Japanese"
        );
        assert_eq!(
            best_icon(&control.icons, Some("German")).unwrap().0,
            "AmericanEnglish"
        );
        let mut only_ja = control.icons.clone();
        only_ja.remove("AmericanEnglish");
        assert_eq!(best_icon(&only_ja, None).unwrap().0, "Japanese");
        files.remove("control.nacp");
        assert!(control_from_romfs(&files).is_err());
    }

    #[test]
    fn what_a_control_said_is_kept_per_console_and_the_next_look_needs_no_decryption() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let one = Keys::parse(&format!("device_key = {}\n", "ab".repeat(16)));
        let other = Keys::parse(&format!("device_key = {}\n", "cd".repeat(16)));
        let none = Keys::parse("master_key_00 = 00\n");
        let cache = IconCache::new(dir.join("icons")).with_names(dir.join("controls"), &one);
        let (app, version, content) = (
            "01005d100807a000",
            65536,
            "0123456789abcdef0123456789abcdef",
        );
        // A synthetic romfs of a Control: the NACP and one icon.
        let mut files = BTreeMap::new();
        files.insert("control.nacp".to_string(), nacp_bytes());
        files.insert(
            "icon_AmericanEnglish.dat".to_string(),
            vec![0xff, 0xd8, 7, 7],
        );
        let control = control_from_romfs(&files).unwrap();
        assert_eq!(
            control.nacp_raw.len(),
            NACP_SIZE,
            "the raw NACP is kept for the cache"
        );
        assert!(
            cache.load_control(app, version, content).is_none(),
            "nothing kept yet"
        );
        // Applying a control stores its picture and keeps what it said.
        let mut info = TitleInfo::empty(app);
        info.apply_control(
            control,
            ("01005d100807a800", version, content),
            Some(&cache),
        );
        assert_eq!(
            (
                info.name.as_str(),
                info.publisher.as_str(),
                info.display_version.as_str()
            ),
            ("Pokemon Quest", "Game Freak", "1.0.4")
        );
        assert_eq!(info.name_source, Some("control"));
        let kept = cache.load_control(app, version, content).expect("kept");
        assert_eq!(kept.nacp.display_version, "1.0.4");
        assert_eq!(kept.icons["AmericanEnglish"], vec![0xff, 0xd8, 7, 7]);
        // A hit gives the same name and picture as the read did.
        let mut again = TitleInfo::empty(app);
        again.apply_control(kept, ("01005d100807a800", version, content), Some(&cache));
        assert_eq!(
            (again.name.as_str(), again.icon.as_ref().map(|i| i.bytes)),
            ("Pokemon Quest", Some(4))
        );
        // Another console never reads this console's names; a key file with no device-unique key keeps nothing at all.
        let theirs = IconCache::new(dir.join("icons")).with_names(dir.join("controls"), &other);
        assert!(theirs.load_control(app, version, content).is_none());
        let nobody = IconCache::new(dir.join("icons")).with_names(dir.join("controls"), &none);
        assert!(nobody.load_control(app, version, content).is_none());
        // A new Control content (the artwork changed) is a new key: the old name is not served for it.
        assert!(
            cache
                .load_control(app, version, "ffffffffffffffffffffffffffffffff")
                .is_none()
        );
        // A kept name whose picture is gone is read again, so the picture comes back too.
        std::fs::remove_file(cache.path_for(app, version, content)).unwrap();
        assert!(cache.load_control(app, version, content).is_none());
        // The kept files are private to the owner and sit in a folder named by the console's code.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let code = super::super::keyfile::console_fingerprint(&one).unwrap();
            let file = dir
                .join("controls")
                .join(&code)
                .join(format!("{app}-v{version}-{}.nacp", &content[..16]));
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(file.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_icon_cache_key_changes_with_the_control_content_and_files_are_private() {
        let dir = std::env::temp_dir().join(format!("switch-sd-mgr-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = IconCache::new(dir.join("icons"));
        let a = cache.path_for(
            "01005d100807a000",
            65536,
            "0123456789abcdef0123456789abcdef",
        );
        let b = cache.path_for(
            "01005d100807a000",
            65536,
            "ffffffff89abcdef0123456789abcdef",
        );
        assert_ne!(a, b, "a new Control content must not reuse the old icon");
        assert!(
            a.to_string_lossy()
                .ends_with("01005d100807a000-v65536-01234567.jpg")
        );
        assert!(
            cache
                .find(
                    "01005d100807a000",
                    65536,
                    "0123456789abcdef0123456789abcdef"
                )
                .is_none()
        );
        let stored = cache
            .store(
                "01005d100807a000",
                65536,
                "0123456789abcdef0123456789abcdef",
                &[0xff, 0xd8, 1],
            )
            .unwrap();
        assert_eq!(std::fs::read(&stored).unwrap(), vec![0xff, 0xd8, 1]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&stored).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(dir.join("icons"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        // A second store keeps the first file untouched.
        cache
            .store(
                "01005d100807a000",
                65536,
                "0123456789abcdef0123456789abcdef",
                &[9],
            )
            .unwrap();
        assert_eq!(std::fs::read(&stored).unwrap(), vec![0xff, 0xd8, 1]);
        assert!(
            cache
                .find(
                    "01005d100807a000",
                    65536,
                    "0123456789abcdef0123456789abcdef"
                )
                .is_some()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn record(
        id: &str,
        kind: &'static str,
        version: u32,
        storage: &str,
        contents: &[(&str, u8, u64)],
    ) -> Record {
        Record {
            title_id: id.into(),
            version,
            kind,
            storage: storage.into(),
            in_content_db: Some(true),
            contents: contents
                .iter()
                .map(|(c, t, s)| ContentRef {
                    content_id: (*c).into(),
                    size: *s,
                    content_type: *t,
                })
                .collect(),
            ticket: None,
        }
    }

    #[test]
    fn the_newest_patchs_control_overrides_the_bases() {
        let records = vec![
            record(
                "01005d100807a000",
                "application",
                0,
                "built-in user",
                &[("base-control", 3, 10), ("base-program", 1, 100)],
            ),
            record(
                "01005d100807a800",
                "patch",
                65536,
                "built-in user",
                &[("p1-control", 3, 10)],
            ),
            record(
                "01005d100807a800",
                "patch",
                131072,
                "built-in user",
                &[("p2-program", 1, 5), ("p2-control", 3, 10)],
            ),
            record(
                "01005d100807b001",
                "add-on",
                0,
                "built-in user",
                &[("dlc", 2, 7)],
            ),
        ];
        let (r, c) = control_source(&records).unwrap();
        assert_eq!((r.version, c.content_id.as_str()), (131072, "p2-control"));
        // A patch without a Control falls back to the base.
        let records = vec![
            record(
                "01005d100807a000",
                "application",
                0,
                "sd card",
                &[("base-control", 3, 10)],
            ),
            record(
                "01005d100807a800",
                "patch",
                65536,
                "sd card",
                &[("p-program", 1, 5)],
            ),
        ];
        assert_eq!(
            control_source(&records).unwrap().1.content_id,
            "base-control"
        );
        assert!(control_source(&[record("x", "add-on", 0, "sd card", &[("d", 3, 1)])]).is_none());
    }

    #[test]
    fn sizes_and_storage_are_summarised_per_application() {
        let inv = Inventory {
            apps: vec![App {
                application_id: "01005d100807a000".into(),
                registered_at: 0,
                listed_version: None,
                required_version: None,
                records: vec![
                    record(
                        "01005d100807a000",
                        "application",
                        0,
                        "built-in user",
                        &[("a", 1, 100), ("b", 3, 10)],
                    ),
                    record(
                        "01005d100807a800",
                        "patch",
                        65536,
                        "sd card",
                        &[("c", 1, 40)],
                    ),
                    record(
                        "01005d100807b001",
                        "add-on",
                        0,
                        "built-in user",
                        &[("d", 2, 5)],
                    ),
                ],
            }],
            ..Inventory::default()
        };
        let dir = std::env::temp_dir();
        let keys = Keys::parse("");
        let opts = InstalledOptions {
            image: &dir,
            base_offset: 0,
            keys: &keys,
            sd_root: None,
            sd_access: None,
            only: Some(0x1234),
            cache: None,
            on_event: None,
        };
        assert!(infos_from_inventory(&inv, &[], &opts).unwrap().is_empty());
        // Sizes and storage come from the records without touching any image when nothing is readable.
        let mut info = TitleInfo::empty("01005d100807a000");
        for r in &inv.apps[0].records {
            info.sizes
                .add(r.kind, r.contents.iter().map(|c| c.size).sum());
        }
        info.storage = storage_label(&inv.apps[0].records);
        assert_eq!(
            info.sizes,
            SizeBreakdown {
                base: 110,
                update: 40,
                dlc: 5,
                other: 0,
                total: 155
            }
        );
        assert_eq!(info.storage, "mixed");
    }

    #[test]
    fn a_title_key_is_taken_from_the_matching_ticket_only() {
        let keys = Keys::parse("");
        assert!(title_key_for(&keys, "aa", &[]).is_err());
        let tickets = vec![("0100000000000000000000000000000b".to_string(), vec![0u8; 4])];
        // The ticket matches but is too short / has an unknown signature type: a clear error, no panic.
        assert!(title_key_for(&keys, "0100000000000000000000000000000b", &tickets).is_err());
    }

    #[test]
    fn implausible_content_sizes_are_skipped_not_summed() {
        // A damaged record on a real card reported 54975581392384 bytes for a meta NCA.
        let (sum, bad) =
            plausible_sum([54_975_581_392_384u64, 2_306_211_840, 1_016_832].into_iter());
        assert_eq!((sum, bad), (2_307_228_672, 1));
        assert_eq!(plausible_sum(std::iter::empty()), (0, 0));
    }

    #[test]
    fn a_cache_file_name_is_the_application_the_version_and_the_language_tag() {
        // The names seen on a real card: application 0100e63013e60000, version 0x120000, en-US.
        assert_eq!(
            parse_cache_key("0000e61330e6000100001200656e2d5553000000"),
            Some((0x0100e63013e60000, 0x120000, "en-US".to_string()))
        );
        assert_eq!(parse_cache_key("0000e61330e60001"), None);
        assert_eq!(parse_cache_key(&"zz".repeat(20)), None);
    }

    fn cache_value(name: &str, jpeg: &[u8]) -> Vec<u8> {
        let mut value = vec![0u8; NACP_SIZE];
        value[..name.len()].copy_from_slice(name.as_bytes());
        value[0x200..0x208].copy_from_slice(b"Nintendo");
        value[0x3060..0x3065].copy_from_slice(b"1.0.2");
        value.extend_from_slice(jpeg);
        value
    }

    #[test]
    fn a_cache_value_is_a_nacp_followed_by_the_icon() {
        let value = cache_value("Stray", &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);
        let control = control_from_cache_value(&value, "en-US").unwrap();
        assert_eq!(best_entry(&control.nacp.entries).unwrap().name, "Stray");
        assert_eq!(control.nacp.display_version, "1.0.2");
        assert_eq!(control.icons["AmericanEnglish"].len(), 7);
        // Anything after the NACP that is not a JPEG is not taken for an icon.
        let plain = control_from_cache_value(&cache_value("Stray", &[1, 2, 3]), "en-US").unwrap();
        assert!(plain.icons.is_empty());
        assert!(control_from_cache_value(&value[..100], "en-US").is_err());
    }

    #[test]
    fn the_newest_cached_version_of_each_wanted_application_is_picked() {
        let paths = [
            "/cache0/0000e61330e6000100001200656e2d5553000000.val",
            "/cache1/0000e61330e6000100003000656e2d5553000000.val", // cache1 holds the small icon
            "/cache0/0000e61330e6000100000500656e2d5553000000.val",
            "/cache0/00a00708105d000100000100656e2d5553000000.val", // not wanted
            "/cache2/cache.dat",
        ];
        let wanted = BTreeSet::from([0x0100e63013e60000u64]);
        let picked = pick_cache_files(paths.iter().copied(), &wanted);
        assert_eq!(picked.len(), 1);
        let (version, tag, path) = &picked[&0x0100e63013e60000];
        assert_eq!((*version, tag.as_str()), (0x120000, "en-US"));
        assert!(path.starts_with("/cache0/"));
    }

    #[test]
    fn content_ids_parse_to_sixteen_bytes() {
        assert_eq!(id16("0123456789abcdef0123456789abcdef").unwrap()[15], 0xef);
        assert!(id16("zz").is_none());
        assert!(id16("0123").is_none());
    }
}
