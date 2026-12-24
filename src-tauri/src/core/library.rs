// ./src-tauri/src/core/library.rs
//! Multi-source package library: an on-disk index of every game package below one or more folders
//! (local disks, mounted network shares) and a planner that compares it with what an emuMMC has
//! installed, to find installs, updates and DLC to add.
//! Operational Notes: what a package IS (base game, update, DLC, which application it belongs to,
//! which version) is decided only from its content meta (cnmt) through `nspfile`; file names are
//! kept as display hints and never parsed. The scan reads headers only (never game data), keeps a
//! JSON index keyed by (path, size, modification time) so a rescan reads only changed files, flushes
//! it as it goes so a cancelled or crashed scan resumes, and treats an unreadable source as a status
//! line instead of an error. Planning is read-only: it produces actions and an ordered install queue
//! that the installer layer runs; nothing here writes to a card.
use super::installplan::{self, InstallContext, Target};
use super::nand::Keys;
use super::nspfile::{self, Container, ContentInfo, MetaInfo, PackageReport, TicketInfo};
use super::titleinfo::{self, IconCache};
use super::titles::Inventory;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Version of the index file format; an index with another version is rebuilt from scratch.
pub const INDEX_VERSION: u32 = 1;
const PACKAGE_EXTENSIONS: [&str; 4] = ["nsp", "nsz", "xci", "xcz"];

// ---------------------------------------------------------------------------------------------
// Sources and their configuration
// ---------------------------------------------------------------------------------------------

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

fn games_purpose() -> String {
    PURPOSE_GAMES.to_string()
}

/// What a library folder is for. `games` folders hold packages (they are scanned); the others are plain folders the
/// firmware, apps and themes screens offer wherever they need a folder (older files without the field are `games`).
pub const PURPOSE_GAMES: &str = "games";
pub const PURPOSES: [&str; 4] = [PURPOSE_GAMES, "firmware", "apps", "themes"];

/// One place packages live: a folder or the mount point of a share.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibrarySource {
    pub label: String,
    pub path: PathBuf,
    /// Higher wins when two sources hold the same title at the same version.
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// File name or relative path globs a package must match (empty: everything).
    #[serde(default)]
    pub include: Vec<String>,
    /// Globs that exclude a package.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// `games` (default), `firmware`, `apps` or `themes`: only `games` folders are scanned for packages.
    #[serde(default = "games_purpose")]
    pub purpose: String,
}

impl LibrarySource {
    /// A folder that holds game packages and is switched on: the ones the scan reads.
    pub fn scans_games(&self) -> bool {
        self.enabled && self.purpose == PURPOSE_GAMES
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryConfig {
    #[serde(default = "one")]
    pub version: u32,
    pub sources: Vec<LibrarySource>,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            version: 1,
            sources: Vec::new(),
        }
    }
}

impl LibraryConfig {
    /// A configuration from plain folders: the first has the highest priority.
    pub fn from_roots(roots: &[PathBuf]) -> Self {
        let sources = roots
            .iter()
            .enumerate()
            .map(|(index, path)| LibrarySource {
                label: path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("source{}", index + 1)),
                path: path.clone(),
                priority: (roots.len() - index) as i32,
                enabled: true,
                include: Vec::new(),
                exclude: Vec::new(),
                purpose: games_purpose(),
            })
            .collect();
        Self {
            version: 1,
            sources,
        }
    }

    /// Rejects a configuration the scan could not use safely.
    pub fn validate(&self) -> Result<()> {
        if self.version != 1 {
            bail!("unsupported library configuration version {}", self.version);
        }
        let mut seen = BTreeSet::new();
        for source in &self.sources {
            let label = source.label.trim();
            if label.is_empty() || label.len() > 64 || label.contains('\0') {
                bail!("a library source has an empty or invalid label");
            }
            if !seen.insert(label.to_lowercase()) {
                bail!("library source label {label:?} is used twice");
            }
            if source.path.as_os_str().is_empty() || source.path.to_string_lossy().contains('\0') {
                bail!("library source {label:?} has no path");
            }
            if !(-1000..=1000).contains(&source.priority) {
                bail!("library source {label:?}: priority must be between -1000 and 1000");
            }
            if !PURPOSES.contains(&source.purpose.as_str()) {
                bail!(
                    "library source {label:?}: the purpose must be games, firmware, apps or themes"
                );
            }
            for glob in source.include.iter().chain(&source.exclude) {
                if glob.is_empty() || glob.len() > 256 || glob.contains('\0') {
                    bail!("library source {label:?} has an invalid glob");
                }
            }
        }
        Ok(())
    }

    /// Loads and validates a configuration file; a missing file is an empty configuration.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            bail!("{} is not a usable library configuration", path.display());
        }
        let config: Self = serde_json::from_slice(&std::fs::read(path)?)
            .with_context(|| format!("{} is not valid library JSON", path.display()))?;
        config.validate()?;
        Ok(config)
    }

    /// Writes the configuration atomically with owner-only permissions.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        write_private_atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder (owner-only on Unix).
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("{} has no file name", path.display()))?
        .to_string_lossy()
        .to_string();
    let temp = path.with_file_name(format!(".{name}.tmp-{}-{nonce}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    super::utils::atomic_replace_file(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

// ---------------------------------------------------------------------------------------------
// The index
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexedContent {
    pub id: String,
    pub size: u64,
    /// Meta, Program, Data, Control, HtmlDocument, LegalInformation or DeltaFragment.
    pub content_type: String,
    pub present: bool,
}

/// One title inside a package, as its content meta says.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexedTitle {
    pub title_id: String,
    pub version: u32,
    pub meta_type: u8,
    /// "application", "patch", "add-on" or "other".
    pub kind: String,
    /// The application (base game) this title belongs to.
    pub application_id: String,
    /// False when the meta carried no related id and the application id was derived from the
    /// title id's layout (patch: low bits cleared; add-on: one step below).
    pub application_id_from_meta: bool,
    pub meta_nca: String,
    pub attributes: u8,
    pub related_id: Option<String>,
    pub required_system_version: Option<u32>,
    pub required_application_version: Option<u32>,
    pub extended_header_len: usize,
    pub extended_data_size: Option<u32>,
    pub delta_fragments_absent: usize,
    pub contents: Vec<IndexedContent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexedTicket {
    pub name: String,
    pub size_bytes: u64,
    pub signature_type: String,
    pub signature_type_raw: u32,
    pub issuer: String,
    pub key_type: String,
    pub format_version: u8,
    pub license_type: u8,
    pub master_key_revision: u8,
    pub rights_id_generation: u8,
    pub properties: u16,
    pub ticket_id: String,
    pub device_id: String,
    pub rights_id: String,
    pub account_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexedPackage {
    pub path: String,
    /// Label of the source the file was found through.
    pub source: String,
    pub size_bytes: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub extension: String,
    /// "nsp", "xci" or empty when the container could not be read.
    pub container: String,
    pub compressed: bool,
    pub entries: usize,
    pub nca_files: usize,
    pub meta_ncas: usize,
    pub compressed_files: usize,
    pub ticket_files: usize,
    pub certificate_files: usize,
    pub problems: Vec<String>,
    /// Why the package could not be read at all (then it holds no titles).
    pub error: Option<String>,
    pub titles: Vec<IndexedTitle>,
    pub tickets: Vec<IndexedTicket>,
    /// The file name without its extension: a hint for people, never used to decide anything.
    pub display_hint: String,
    pub scanned_at: i64,
}

impl IndexedPackage {
    /// A package that cannot be installed as it is. XCZ/NSZ containers legitimately list the
    /// partition sizes of the uncompressed original, so that one complaint is not damage there.
    pub fn damaged(&self) -> bool {
        self.error.is_some()
            || self
                .problems
                .iter()
                .any(|p| !(self.compressed && p.contains("extends beyond the end of the file")))
    }

    pub fn has_ticket_for(&self, title_id: &str) -> bool {
        self.tickets
            .iter()
            .any(|t| t.rights_id.get(..16).is_some_and(|r| r == title_id))
    }
}

/// The game's own name, maker, version label and artwork as one package's Control content says (read once, next to the headers).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexedControl {
    pub application_id: String,
    /// Empty when the Control content could not be read (`problem` says why).
    pub name: String,
    pub publisher: String,
    /// The version label the game shows ("1.0.4"): of the newest update when the Control content came from one, else of the base.
    pub display_version: String,
    /// `application` or `patch`: which of the package's titles the Control content belongs to.
    pub from: String,
    /// The version of the title that carries the Control content.
    pub control_version: Option<u32>,
    /// The artwork in the icon cache (`icons` folder of the cache), when it could be stored.
    pub icon: Option<String>,
    pub problem: Option<String>,
}

/// What reading one package's Control content gave, valid while the package keeps its size and modification time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct PackageControls {
    pub size_bytes: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub apps: Vec<IndexedControl>,
    /// The package could not be opened for this read; it is tried again only with `rescan`.
    pub error: Option<String>,
}

/// What one folder looked like when it was last looked through: when, and a cheap fingerprint of its top two levels, so the folder
/// manager can say "something changed here, look again" without reading a single package.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FolderMark {
    /// Unix seconds this folder was last looked through (a scan of one folder marks only that folder).
    pub looked_at: i64,
    /// `folder_fingerprint` taken just before that look; empty when the folder could not be read then.
    #[serde(default)]
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryIndex {
    #[serde(default)]
    pub version: u32,
    /// Keyed by the package path.
    pub packages: BTreeMap<String, IndexedPackage>,
    pub updated_at: i64,
    /// Names and artwork per package path (added after the first index format; an index without it just reads them on the next
    /// scan, so `INDEX_VERSION` did not change).
    #[serde(default)]
    pub controls: BTreeMap<String, PackageControls>,
    /// When each folder (by label) was last looked through and what it looked like then (added later, same rule as `controls`).
    #[serde(default)]
    pub folder_marks: BTreeMap<String, FolderMark>,
}

/// How many top-level entries `folder_fingerprint` reads at most (a folder with more still counts them all).
const FINGERPRINT_ENTRIES: usize = 20_000;

/// A cheap fingerprint of a folder: how many entries it has at the top and, for each (up to 20,000 of them, by name), its name,
/// whether it is a folder, its modification time and, for a file, its size. A subfolder's own modification time moves when a file
/// is added to or removed from it, so this notices changes at the top and one level down without reading any package. Changes
/// deeper than that are found by looking through the folder. `None` when the folder cannot be read.
pub fn folder_fingerprint(root: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut entries: Vec<(String, bool, (i64, u32), u64)> = Vec::new();
    let mut count = 0u64;
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        count += 1;
        if entries.len() >= FINGERPRINT_ENTRIES {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        entries.push((
            entry.file_name().to_string_lossy().to_string(),
            is_dir,
            mtime_of(&meta),
            if is_dir { 0 } else { meta.len() },
        ));
    }
    entries.sort();
    let mut hasher = Sha256::new();
    hasher.update(count.to_le_bytes());
    for (name, is_dir, mtime, size) in &entries {
        hasher.update(name.as_bytes());
        hasher.update([0, u8::from(*is_dir)]);
        hasher.update(mtime.0.to_le_bytes());
        hasher.update(mtime.1.to_le_bytes());
        hasher.update(size.to_le_bytes());
    }
    let digest = hex::encode(hasher.finalize());
    Some(digest[..32].to_string())
}

impl LibraryIndex {
    /// The Control data of a package, when it was read and the package has not changed since.
    pub fn controls_of(&self, package: &IndexedPackage) -> Option<&PackageControls> {
        self.controls.get(&package.path).filter(|c| {
            c.size_bytes == package.size_bytes
                && (c.mtime_secs, c.mtime_nanos) == (package.mtime_secs, package.mtime_nanos)
        })
    }
}

impl LibraryIndex {
    /// Loads an index; a missing file or one of another version is empty.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self {
                version: INDEX_VERSION,
                ..Self::default()
            });
        }
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() || meta.len() > 512 * 1024 * 1024 {
            bail!("{} is not a usable library index", path.display());
        }
        match serde_json::from_slice::<Self>(&std::fs::read(path)?) {
            Ok(index) if index.version == INDEX_VERSION => Ok(index),
            // A damaged or older index only costs a rescan.
            _ => Ok(Self {
                version: INDEX_VERSION,
                ..Self::default()
            }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_private_atomic(path, &serde_json::to_vec(self)?)
    }
}

fn kind_of(meta_type: u8) -> &'static str {
    match meta_type {
        0x80 => "application",
        0x81 => "patch",
        0x82 => "add-on",
        _ => "other",
    }
}

fn hex_id(value: u64) -> String {
    format!("{value:016x}")
}

fn parse_id(id: &str) -> u64 {
    u64::from_str_radix(id, 16).unwrap_or(0)
}

/// The application id of a title: the meta's related id for a patch or add-on, the title id itself
/// for an application. The second value tells whether it came from the meta.
fn application_of(meta: &MetaInfo) -> (String, bool) {
    let id = parse_id(&meta.title_id);
    match meta.meta_type {
        0x80 => (meta.title_id.clone(), true),
        _ => match &meta.related_id {
            Some(related) => (related.clone(), true),
            None => {
                let base = match meta.meta_type {
                    0x81 => id & !0xfff,
                    0x82 => (id & !0xfff).wrapping_sub(0x1000),
                    _ => id & !0xfff,
                };
                (hex_id(base), false)
            }
        },
    }
}

fn static_content_type(name: &str) -> &'static str {
    match name {
        "Meta" => "Meta",
        "Program" => "Program",
        "Data" => "Data",
        "Control" => "Control",
        "HtmlDocument" => "HtmlDocument",
        "LegalInformation" => "LegalInformation",
        "DeltaFragment" => "DeltaFragment",
        _ => "Unknown",
    }
}

/// What the index keeps of an inspected package.
pub fn index_report(
    report: &PackageReport,
    source: &str,
    size: u64,
    mtime: (i64, u32),
) -> IndexedPackage {
    let titles = report
        .metas
        .iter()
        .map(|m| {
            let (application_id, from_meta) = application_of(m);
            IndexedTitle {
                title_id: m.title_id.clone(),
                version: m.version,
                meta_type: m.meta_type,
                kind: kind_of(m.meta_type).to_string(),
                application_id,
                application_id_from_meta: from_meta,
                meta_nca: m.meta_nca.clone(),
                attributes: m.attributes,
                related_id: m.related_id.clone(),
                required_system_version: m.required_system_version,
                required_application_version: m.required_application_version,
                extended_header_len: m.extended_header_len,
                extended_data_size: m.extended_data_size,
                delta_fragments_absent: m.delta_fragments_absent,
                contents: m
                    .contents
                    .iter()
                    .map(|c| IndexedContent {
                        id: c.id.clone(),
                        size: c.size,
                        content_type: c.content_type.to_string(),
                        present: c.present,
                    })
                    .collect(),
            }
        })
        .collect();
    let tickets = report
        .tickets
        .iter()
        .map(|t| IndexedTicket {
            name: t.name.clone(),
            size_bytes: t.size_bytes,
            signature_type: t.signature_type.clone(),
            signature_type_raw: t.signature_type_raw,
            issuer: t.issuer.clone(),
            key_type: t.key_type.clone(),
            format_version: t.format_version,
            license_type: t.license_type,
            master_key_revision: t.master_key_revision,
            rights_id_generation: t.rights_id_generation,
            properties: t.properties,
            ticket_id: t.ticket_id.clone(),
            device_id: t.device_id.clone(),
            rights_id: t.rights_id.clone(),
            account_id: t.account_id,
        })
        .collect();
    IndexedPackage {
        path: report.path.clone(),
        source: source.to_string(),
        size_bytes: size,
        mtime_secs: mtime.0,
        mtime_nanos: mtime.1,
        extension: report.extension.clone(),
        container: match report.container {
            Some(Container::Nsp) => "nsp".into(),
            Some(Container::Xci) => "xci".into(),
            None => String::new(),
        },
        compressed: report.compressed,
        entries: report.entries,
        nca_files: report.nca_files,
        meta_ncas: report.meta_ncas,
        compressed_files: report.compressed_files,
        ticket_files: report.ticket_files,
        certificate_files: report.certificate_files,
        problems: report.problems.clone(),
        error: None,
        titles,
        tickets,
        display_hint: display_hint(&report.path),
        scanned_at: now_secs(),
    }
}

fn failed_package(
    path: &Path,
    source: &str,
    size: u64,
    mtime: (i64, u32),
    error: String,
) -> IndexedPackage {
    IndexedPackage {
        path: path.display().to_string(),
        source: source.to_string(),
        size_bytes: size,
        mtime_secs: mtime.0,
        mtime_nanos: mtime.1,
        extension: extension_of(path),
        container: String::new(),
        compressed: matches!(extension_of(path).as_str(), "nsz" | "xcz"),
        entries: 0,
        nca_files: 0,
        meta_ncas: 0,
        compressed_files: 0,
        ticket_files: 0,
        certificate_files: 0,
        problems: Vec::new(),
        error: Some(error),
        titles: Vec::new(),
        tickets: Vec::new(),
        display_hint: display_hint(&path.display().to_string()),
        scanned_at: now_secs(),
    }
}

fn display_hint(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn mtime_of(meta: &std::fs::Metadata) -> (i64, u32) {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or((0, 0), |d| (d.as_secs() as i64, d.subsec_nanos()))
}

/// Rebuilds a `PackageReport` from an indexed package, limited to some titles, so the install
/// planner can judge exactly the titles an action would install.
pub fn report_for(
    package: &IndexedPackage,
    title_ids: &BTreeSet<String>,
    deep: Option<(usize, usize)>,
) -> PackageReport {
    let metas: Vec<MetaInfo> = package
        .titles
        .iter()
        .filter(|t| title_ids.contains(&t.title_id))
        .map(|t| MetaInfo {
            meta_nca: t.meta_nca.clone(),
            title_id: t.title_id.clone(),
            version: t.version,
            meta_type: t.meta_type,
            meta_type_name: nspfile::meta_type_name(t.meta_type),
            attributes: t.attributes,
            related_id: t.related_id.clone(),
            required_system_version: t.required_system_version,
            required_application_version: t.required_application_version,
            extended_header_len: t.extended_header_len,
            extended_data_size: t.extended_data_size,
            delta_fragments_absent: t.delta_fragments_absent,
            contents: t
                .contents
                .iter()
                .map(|c| ContentInfo {
                    id: c.id.clone(),
                    size: c.size,
                    content_type: static_content_type(&c.content_type),
                    present: c.present,
                })
                .collect(),
        })
        .collect();
    let tickets: Vec<TicketInfo> = package
        .tickets
        .iter()
        .filter(|t| t.rights_id.get(..16).is_some_and(|r| title_ids.contains(r)))
        .map(|t| TicketInfo {
            name: t.name.clone(),
            size_bytes: t.size_bytes,
            signature_type: t.signature_type.clone(),
            signature_type_raw: t.signature_type_raw,
            issuer: t.issuer.clone(),
            key_type: t.key_type.clone(),
            format_version: t.format_version,
            license_type: t.license_type,
            master_key_revision: t.master_key_revision,
            rights_id_generation: t.rights_id_generation,
            properties: t.properties,
            ticket_id: t.ticket_id.clone(),
            device_id: t.device_id.clone(),
            rights_id: t.rights_id.clone(),
            account_id: t.account_id,
        })
        .collect();
    PackageReport {
        path: package.path.clone(),
        extension: package.extension.clone(),
        container: match package.container.as_str() {
            "nsp" => Some(Container::Nsp),
            "xci" => Some(Container::Xci),
            _ => None,
        },
        size_bytes: package.size_bytes,
        entries: package.entries,
        nca_files: package.nca_files,
        meta_ncas: package.meta_ncas,
        compressed_files: package.compressed_files,
        ticket_files: package.ticket_files,
        certificate_files: package.certificate_files,
        tickets,
        metas,
        title_key_ncas: deep.map(|d| d.0),
        nca_header_failures: deep.map(|d| d.1),
        compressed: package.compressed,
        problems: package
            .problems
            .iter()
            .filter(|p| !(package.compressed && p.contains("extends beyond the end of the file")))
            .cloned()
            .chain(package.error.clone())
            .collect(),
        ..PackageReport::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScanPhase {
    Walking,
    Inspecting,
    Done,
}

/// What a scan has found so far, counted from the packages' own content meta (titles, not files).
#[derive(Debug, Clone, Copy, Serialize, Default, PartialEq, Eq)]
pub struct ScanFound {
    /// Base games.
    pub games: usize,
    /// Updates.
    pub updates: usize,
    /// Extra content (DLC).
    pub extras: usize,
    /// Packages that cannot be installed as they are.
    pub damaged: usize,
}

/// One thing a scan came across, for a screen that shows the list filling while it runs.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ScanDiscovery {
    /// Stable (title id and version), so a screen never shows one thing twice.
    pub id: String,
    /// The game's name from its own Control content when it was read, else a tidied file name, else the title id: a label, never a path.
    pub label: String,
    /// `game`, `update` or `extra`.
    pub kind: &'static str,
    pub version: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanProgress {
    pub phase: ScanPhase,
    pub source: String,
    /// Packages handled so far (inspected or reused) and the total found. While walking, `done` is the files seen so far and `total` is 0.
    pub done: usize,
    pub total: usize,
    /// The path being looked at (for logs and the command line; screens use `name`).
    pub current: Option<String>,
    /// A short friendly name for the item being looked at (a tidied file name, or the folder while walking): never a path.
    pub name: Option<String>,
    pub found: ScanFound,
    /// The things found since the previous event.
    pub discovered: Vec<ScanDiscovery>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceStatus {
    pub label: String,
    pub path: String,
    pub enabled: bool,
    pub readable: bool,
    pub files_found: usize,
    pub skipped_folders: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ScanReport {
    pub sources: Vec<SourceStatus>,
    pub packages: usize,
    pub inspected: usize,
    pub reused: usize,
    pub failed: usize,
    pub removed: usize,
    /// Packages whose game name and artwork were read in this scan.
    pub names_read: usize,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

#[derive(Default)]
pub struct ScanOptions {
    /// Ignore the cache and read every package again.
    pub rescan: bool,
    /// Stop after this many packages (for tests and quick looks).
    pub limit: Option<usize>,
    /// Save the index after this many inspected packages (0: only at the end).
    pub flush_every: usize,
    /// Look through only the games folder with this label: only it is walked, only its own vanished files are dropped and only
    /// its mark is renewed (`None`: every enabled games folder).
    pub only_source: Option<String>,
}

#[derive(Default)]
pub struct ScanControl<'a> {
    pub cancel: Option<&'a AtomicBool>,
    pub progress: Option<&'a dyn Fn(&ScanProgress)>,
}

/// Asks a scan to also read each game's name, maker, version label and artwork from its Control content (a small read per base
/// or update package, once; unchanged packages keep what was read).
pub struct NameReading<'a> {
    /// Where the artwork is stored; None reads the names only.
    pub icons: Option<&'a IconCache>,
}

fn glob_matches(globs: &[String], relative: &str, name: &str) -> bool {
    globs.iter().any(|g| {
        let pattern = wildmatch::WildMatch::new(&g.to_lowercase());
        pattern.matches(&relative.to_lowercase()) || pattern.matches(&name.to_lowercase())
    })
}

/// Walks the enabled sources and returns the package files found, each with the source it came
/// through (the highest-priority source wins when folders overlap), plus the status of every source.
pub fn walk_sources(config: &LibraryConfig) -> (BTreeMap<PathBuf, String>, Vec<SourceStatus>) {
    walk_sources_with(config, &mut |_, _| {})
}

/// `walk_sources` that tells `on_file(source label, files found so far in it)` as it goes (walking a share can take a while).
/// Only folders whose purpose is `games` are walked.
pub fn walk_sources_with(
    config: &LibraryConfig,
    on_file: &mut dyn FnMut(&str, usize),
) -> (BTreeMap<PathBuf, String>, Vec<SourceStatus>) {
    let mut ordered: Vec<&LibrarySource> = config
        .sources
        .iter()
        .filter(|s| s.purpose == PURPOSE_GAMES)
        .collect();
    ordered.sort_by_key(|s| std::cmp::Reverse(s.priority));
    let mut found: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut statuses = Vec::new();
    for source in ordered {
        let mut status = SourceStatus {
            label: source.label.clone(),
            path: source.path.display().to_string(),
            enabled: source.enabled,
            readable: false,
            files_found: 0,
            skipped_folders: 0,
            error: None,
        };
        if !source.enabled {
            statuses.push(status);
            continue;
        }
        match std::fs::read_dir(&source.path) {
            Err(error) => {
                status.error = Some(error.to_string());
                statuses.push(status);
                continue;
            }
            Ok(_) => status.readable = true,
        }
        for entry in walkdir::WalkDir::new(&source.path).follow_links(false) {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    status.skipped_folders += 1;
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !PACKAGE_EXTENSIONS.contains(&extension_of(path).as_str()) {
                continue;
            }
            let relative = path
                .strip_prefix(&source.path)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if !source.include.is_empty() && !glob_matches(&source.include, &relative, &name) {
                continue;
            }
            if glob_matches(&source.exclude, &relative, &name) {
                continue;
            }
            status.files_found += 1;
            on_file(&source.label, status.files_found);
            found
                .entry(path.to_path_buf())
                .or_insert_with(|| source.label.clone());
        }
        statuses.push(status);
    }
    (found, statuses)
}

/// Reads the Control content of a package: one entry per application in it.
fn read_package_controls(
    path: &Path,
    keys: &Keys,
    icons: Option<&IconCache>,
    stamp: (u64, (i64, u32)),
) -> PackageControls {
    let mut out = PackageControls {
        size_bytes: stamp.0,
        mtime_secs: (stamp.1).0,
        mtime_nanos: (stamp.1).1,
        ..PackageControls::default()
    };
    match titleinfo::package_titles_info(path, keys, icons) {
        Ok(infos) => {
            out.apps = infos
                .into_iter()
                .map(|info| {
                    let from =
                        if info.control_title_id.as_deref() == Some(info.application_id.as_str()) {
                            "application"
                        } else {
                            "patch"
                        };
                    IndexedControl {
                        from: from.to_string(),
                        application_id: info.application_id,
                        name: info.name,
                        publisher: info.publisher,
                        display_version: info.display_version,
                        control_version: info.control_version,
                        icon: info.icon.and_then(|i| i.path),
                        problem: info.problem,
                    }
                })
                .collect();
        }
        Err(error) => out.error = Some(format!("{error:#}")),
    }
    out
}

/// A package whose titles can carry Control content (a base game or an update).
fn can_carry_control(package: &IndexedPackage) -> bool {
    package.error.is_none()
        && package
            .titles
            .iter()
            .any(|t| matches!(t.meta_type, 0x80 | 0x81))
}

/// The label a screen shows for something a scan came across.
fn discovery_label(index: &LibraryIndex, package: &IndexedPackage, title: &IndexedTitle) -> String {
    index
        .controls_of(package)
        .and_then(|c| {
            c.apps
                .iter()
                .find(|a| a.application_id == title.application_id && !a.name.is_empty())
        })
        .map(|a| a.name.clone())
        .or_else(|| super::titlenames::clean_file_name(&package.display_hint))
        .unwrap_or_else(|| title.title_id.clone())
}

/// Collects what a scan has found and sends progress at a calm pace (every inspected package, otherwise about every 150 ms).
struct Streamer<'a> {
    control: &'a ScanControl<'a>,
    found: ScanFound,
    pending: Vec<ScanDiscovery>,
    last: Option<Instant>,
}

impl<'a> Streamer<'a> {
    fn new(control: &'a ScanControl<'a>) -> Self {
        Self {
            control,
            found: ScanFound::default(),
            pending: Vec::new(),
            last: None,
        }
    }

    /// Counts a package's titles and queues them as discoveries.
    fn note(&mut self, index: &LibraryIndex, package: &IndexedPackage) {
        if package.damaged() {
            self.found.damaged += 1;
        }
        for title in &package.titles {
            let kind = match title.meta_type {
                0x80 => {
                    self.found.games += 1;
                    "game"
                }
                0x81 => {
                    self.found.updates += 1;
                    "update"
                }
                0x82 => {
                    self.found.extras += 1;
                    "extra"
                }
                _ => continue,
            };
            self.pending.push(ScanDiscovery {
                id: format!("{}-{}", title.title_id, title.version),
                label: discovery_label(index, package, title),
                kind,
                version: title.version,
            });
        }
    }

    fn say(
        &mut self,
        phase: ScanPhase,
        source: &str,
        done: usize,
        total: usize,
        current: Option<&str>,
        force: bool,
    ) {
        let Some(progress) = self.control.progress else {
            return;
        };
        if !force
            && self
                .last
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(150))
        {
            return;
        }
        self.last = Some(Instant::now());
        let name = match phase {
            ScanPhase::Walking => (!source.is_empty()).then(|| source.to_string()),
            _ => current.map(|c| {
                let stem = display_hint(c);
                super::titlenames::clean_file_name(&stem).unwrap_or(stem)
            }),
        };
        progress(&ScanProgress {
            phase,
            source: source.to_string(),
            done,
            total,
            current: current.map(str::to_string),
            name,
            found: self.found,
            discovered: std::mem::take(&mut self.pending),
        });
    }
}

/// Updates the index at `index_path` from the sources. Packages whose (path, size, mtime) are
/// unchanged are reused; changed or new ones are inspected (headers only); files that vanished
/// from a readable source are dropped. The index is saved every `flush_every` inspections so a
/// stopped scan resumes where it stopped.
pub fn scan(
    config: &LibraryConfig,
    index_path: &Path,
    keys: &Keys,
    options: &ScanOptions,
    control: &ScanControl,
) -> Result<(LibraryIndex, ScanReport)> {
    scan_with(config, index_path, keys, options, control, None)
}

/// `scan` that can also read the names and artwork of the games (`names`), and streams what it finds through
/// `control.progress` (`found` counts and `discovered` items) while it runs.
pub fn scan_with(
    config: &LibraryConfig,
    index_path: &Path,
    keys: &Keys,
    options: &ScanOptions,
    control: &ScanControl,
    names: Option<&NameReading>,
) -> Result<(LibraryIndex, ScanReport)> {
    config.validate()?;
    let started = Instant::now();
    let mut index = LibraryIndex::load(index_path)?;
    let mut report = ScanReport::default();
    let mut stream = Streamer::new(control);
    stream.say(ScanPhase::Walking, "", 0, 0, None, true);
    // One folder only: walk just it. A file it shares with a folder of higher priority stays with that folder, as in a full scan.
    let scoped_config;
    let walk_config: &LibraryConfig = match options.only_source.as_deref() {
        Some(label) => {
            let source = config
                .sources
                .iter()
                .find(|s| s.label == label && s.purpose == PURPOSE_GAMES)
                .ok_or_else(|| {
                    anyhow!("there is no games folder called {label:?} in the library")
                })?;
            scoped_config = LibraryConfig {
                version: config.version,
                sources: vec![source.clone()],
            };
            &scoped_config
        }
        None => config,
    };
    // What each folder looks like just before it is walked (a change made during the walk then shows up as "changed" next time).
    let fingerprints: BTreeMap<String, Option<String>> = walk_config
        .sources
        .iter()
        .filter(|s| s.scans_games())
        .map(|s| (s.label.clone(), folder_fingerprint(&s.path)))
        .collect();
    let mut walked = 0usize;
    let (mut found, statuses) = {
        let stream = &mut stream;
        let mut on_file = |label: &str, count: usize| {
            walked += 1;
            // While walking, `done` is every file seen so far across the folders.
            stream.say(ScanPhase::Walking, label, walked.max(count), 0, None, false);
        };
        walk_sources_with(walk_config, &mut on_file)
    };
    if let Some(label) = options.only_source.as_deref() {
        let priority_of = |name: &str| {
            config
                .sources
                .iter()
                .find(|s| s.label == name && s.scans_games())
                .map(|s| s.priority)
        };
        let mine = priority_of(label).unwrap_or(0);
        found.retain(|path, _| {
            index
                .packages
                .get(&path.display().to_string())
                .filter(|old| old.source != label)
                .and_then(|old| priority_of(&old.source))
                .is_none_or(|other| other <= mine)
        });
    }
    report.sources = statuses;
    let readable_roots: Vec<&Path> = walk_config
        .sources
        .iter()
        .filter(|s| {
            report
                .sources
                .iter()
                .any(|st| st.label == s.label && st.readable)
        })
        .map(|s| s.path.as_path())
        .collect();
    // Packages that vanished from a readable source (when one folder is looked through, only that folder's own).
    let gone: Vec<String> = index
        .packages
        .iter()
        .filter(|(p, package)| {
            let path = Path::new(p.as_str());
            readable_roots.iter().any(|root| path.starts_with(root))
                && !found.contains_key(path)
                && options
                    .only_source
                    .as_deref()
                    .is_none_or(|label| package.source == label)
        })
        .map(|(p, _)| p.clone())
        .collect();
    for path in &gone {
        index.packages.remove(path);
        index.controls.remove(path);
    }
    report.removed = gone.len();

    let total = options.limit.map_or(found.len(), |l| l.min(found.len()));
    let mut done = 0usize;
    let mut since_flush = 0usize;
    for (path, source) in found.iter().take(total) {
        if control.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            report.cancelled = true;
            break;
        }
        let key = path.display().to_string();
        let meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(error) => {
                let failed = failed_package(path, source, 0, (0, 0), error.to_string());
                stream.note(&index, &failed);
                index.packages.insert(key, failed);
                report.failed += 1;
                done += 1;
                continue;
            }
        };
        let mtime = mtime_of(&meta);
        let unchanged = index.packages.get(&key).is_some_and(|old| {
            old.size_bytes == meta.len()
                && (old.mtime_secs, old.mtime_nanos) == mtime
                && old.error.is_none()
        });
        // A package that will be read is announced at once; reused ones go out at a calm pace.
        stream.say(
            ScanPhase::Inspecting,
            source,
            done,
            total,
            Some(&key),
            !(unchanged && !options.rescan),
        );
        if unchanged && !options.rescan {
            // The source label may have changed (priority reshuffle); keep it current.
            if let Some(old) = index.packages.get_mut(&key) {
                old.source = source.clone();
            }
            report.reused += 1;
        } else {
            let entry = match nspfile::inspect(path, Some(keys), false) {
                Ok(inspected) => index_report(&inspected, source, meta.len(), mtime),
                Err(error) => {
                    report.failed += 1;
                    failed_package(path, source, meta.len(), mtime, error.to_string())
                }
            };
            index.packages.insert(key.clone(), entry);
            report.inspected += 1;
            since_flush += 1;
        }
        // The game's name and artwork: once per package (again with `rescan`, or when the package changed).
        if let Some(reading) = names {
            let wanted = index.packages.get(&key).is_some_and(|package| {
                can_carry_control(package)
                    && (options.rescan || index.controls_of(package).is_none())
            });
            if wanted {
                let read = read_package_controls(path, keys, reading.icons, (meta.len(), mtime));
                index.controls.insert(key.clone(), read);
                report.names_read += 1;
                since_flush += 1;
            }
        }
        if let Some(package) = index.packages.get(&key) {
            stream.note(&index, package);
        }
        done += 1;
        if options.flush_every > 0 && since_flush >= options.flush_every {
            index.updated_at = now_secs();
            index.save(index_path)?;
            since_flush = 0;
        }
    }
    index.updated_at = now_secs();
    index.version = INDEX_VERSION;
    // Every folder that was walked to the end is marked as looked through now (not after a stop or a quick look, which left some of
    // it unread), with what it looked like before the walk.
    if !report.cancelled && options.limit.is_none() {
        for status in report.sources.iter().filter(|s| s.readable) {
            index.folder_marks.insert(
                status.label.clone(),
                FolderMark {
                    looked_at: index.updated_at,
                    fingerprint: fingerprints
                        .get(&status.label)
                        .cloned()
                        .flatten()
                        .unwrap_or_default(),
                },
            );
        }
    }
    index.save(index_path)?;
    report.packages = index.packages.len();
    report.elapsed_ms = started.elapsed().as_millis() as u64;
    stream.say(ScanPhase::Done, "", done, total, None, true);
    Ok((index, report))
}

// ---------------------------------------------------------------------------------------------
// Aggregation by application
// ---------------------------------------------------------------------------------------------

/// One package that can supply a title.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Candidate {
    pub title_id: String,
    pub version: u32,
    pub kind: String,
    pub path: String,
    pub source: String,
    pub priority: i32,
    pub size_bytes: u64,
    pub compressed: bool,
    pub damaged: bool,
    pub has_ticket: bool,
    /// Titles inside the file (an XCI can hold a game with its update and many DLC).
    pub titles_in_package: usize,
    pub display_hint: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct LibraryApp {
    pub application_id: String,
    /// Base-game packages, best first.
    pub bases: Vec<Candidate>,
    /// Update packages (all versions), best first.
    pub patches: Vec<Candidate>,
    /// Add-on packages per add-on title id, best first.
    pub addons: BTreeMap<String, Vec<Candidate>>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum IssueCode {
    /// The same title and version is in more than one package.
    DuplicateTitle,
    /// A package is unreadable or damaged.
    DamagedPackage,
    /// Add-on content whose base game is not in the library.
    AddonWithoutBase,
    /// An update whose base game is not in the library.
    UpdateWithoutBase,
    /// A package that holds no title.
    NoTitles,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryIssue {
    pub code: IssueCode,
    pub application_id: Option<String>,
    pub title_id: Option<String>,
    pub paths: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct LibraryView {
    pub apps: BTreeMap<String, LibraryApp>,
    pub issues: Vec<LibraryIssue>,
    pub packages: usize,
    pub titles: usize,
}

/// Best first: usable before damaged, then highest version, then source priority, then plain
/// before compressed, then the path (so the choice is deterministic).
fn candidate_order(a: &Candidate, b: &Candidate) -> std::cmp::Ordering {
    a.damaged
        .cmp(&b.damaged)
        .then(b.version.cmp(&a.version))
        .then(b.priority.cmp(&a.priority))
        .then(a.compressed.cmp(&b.compressed))
        .then(a.path.cmp(&b.path))
}

/// Groups every indexed title by application and picks candidates. `priorities` maps a source label
/// to its priority.
pub fn aggregate(index: &LibraryIndex, priorities: &BTreeMap<String, i32>) -> LibraryView {
    let mut view = LibraryView {
        packages: index.packages.len(),
        ..LibraryView::default()
    };
    let mut seen: BTreeMap<(String, u32), Vec<String>> = BTreeMap::new();
    for package in index.packages.values() {
        let damaged = package.damaged();
        if damaged {
            view.issues.push(LibraryIssue {
                code: IssueCode::DamagedPackage,
                application_id: None,
                title_id: None,
                paths: vec![package.path.clone()],
                message: package
                    .error
                    .clone()
                    .unwrap_or_else(|| package.problems.join("; ")),
            });
        }
        if package.titles.is_empty() && package.error.is_none() {
            view.issues.push(LibraryIssue {
                code: IssueCode::NoTitles,
                application_id: None,
                title_id: None,
                paths: vec![package.path.clone()],
                message: "the package holds no title".into(),
            });
        }
        let priority = priorities.get(&package.source).copied().unwrap_or(0);
        for title in &package.titles {
            if !matches!(title.meta_type, 0x80..=0x82) {
                continue;
            }
            view.titles += 1;
            seen.entry((title.title_id.clone(), title.version))
                .or_default()
                .push(package.path.clone());
            let candidate = Candidate {
                title_id: title.title_id.clone(),
                version: title.version,
                kind: title.kind.clone(),
                path: package.path.clone(),
                source: package.source.clone(),
                priority,
                size_bytes: package.size_bytes,
                compressed: package.compressed,
                damaged,
                has_ticket: package.has_ticket_for(&title.title_id),
                titles_in_package: package.titles.len(),
                display_hint: package.display_hint.clone(),
            };
            let app = view
                .apps
                .entry(title.application_id.clone())
                .or_insert_with(|| LibraryApp {
                    application_id: title.application_id.clone(),
                    ..LibraryApp::default()
                });
            match title.meta_type {
                0x80 => app.bases.push(candidate),
                0x81 => app.patches.push(candidate),
                _ => app
                    .addons
                    .entry(title.title_id.clone())
                    .or_default()
                    .push(candidate),
            }
        }
    }
    for ((title_id, version), paths) in seen {
        if paths.len() > 1 {
            view.issues.push(LibraryIssue {
                code: IssueCode::DuplicateTitle,
                application_id: None,
                title_id: Some(title_id.clone()),
                message: format!("{title_id} v{version} is in {} packages", paths.len()),
                paths,
            });
        }
    }
    for app in view.apps.values_mut() {
        app.bases.sort_by(candidate_order);
        app.patches.sort_by(candidate_order);
        for list in app.addons.values_mut() {
            list.sort_by(candidate_order);
        }
        if app.bases.is_empty() {
            if !app.patches.is_empty() {
                view.issues.push(LibraryIssue {
                    code: IssueCode::UpdateWithoutBase,
                    application_id: Some(app.application_id.clone()),
                    title_id: None,
                    paths: app.patches.iter().map(|c| c.path.clone()).collect(),
                    message: format!(
                        "{} has an update in the library but no base game",
                        app.application_id
                    ),
                });
            }
            if !app.addons.is_empty() {
                view.issues.push(LibraryIssue {
                    code: IssueCode::AddonWithoutBase,
                    application_id: Some(app.application_id.clone()),
                    title_id: None,
                    paths: app
                        .addons
                        .values()
                        .flat_map(|l| l.iter().map(|c| c.path.clone()))
                        .collect(),
                    message: format!(
                        "{} has {} add-on(s) in the library but no base game",
                        app.application_id,
                        app.addons.len()
                    ),
                });
            }
        }
    }
    view.issues
        .sort_by(|a, b| a.code.cmp(&b.code).then(a.paths.cmp(&b.paths)));
    view
}

// ---------------------------------------------------------------------------------------------
// Planning against an emuMMC
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    /// A base game in the library that is not installed.
    Install,
    /// A newer update than the installed one (or an update for a base installed without one).
    Update,
    /// DLC the library has that is not installed (or a newer version of installed DLC).
    AddDlc,
    /// Library items with no base game anywhere (library or emuMMC).
    OrphanInLibrary,
    /// An installed game with no package in the library (it cannot be reinstalled).
    InstalledNotInLibrary,
    /// The console's records say a newer update exists but no package for it is in the library.
    OutdatedButNoSource,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StoragePolicy {
    Nand,
    Sd,
    /// New installs go to the SD card when it is given and has room, else to the NAND.
    Auto,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StorageChoice {
    Nand,
    Sd,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageRef {
    pub path: String,
    pub source: String,
    pub size_bytes: u64,
    pub compressed: bool,
    /// File name without extension: a display hint only.
    pub display_hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    pub installable: bool,
    pub refusals: Vec<String>,
    pub warnings: Vec<String>,
    pub bytes_to_copy: u64,
    /// What this action needs on its storage, the free space left for it when the planner reached it
    /// (earlier queued actions already counted) and how far over it is (0 when it fits).
    pub needed_bytes: u64,
    pub free_bytes: Option<u64>,
    pub over_by_bytes: u64,
    /// The action was refused for lack of space (and for nothing else it can be fixed by freeing space).
    pub no_space: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryAction {
    pub kind: ActionKind,
    pub application_id: String,
    pub title_id: Option<String>,
    pub from_version: Option<u32>,
    pub to_version: Option<u32>,
    pub reason: String,
    pub package: Option<PackageRef>,
    pub storage: Option<StorageChoice>,
    /// Bytes this action copies (content already registered by another title is not counted).
    pub bytes: u64,
    pub verdict: Option<Verdict>,
    /// Whether the queue includes this action under the policy.
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct QueueStep {
    pub order: usize,
    pub application_id: String,
    pub package: PackageRef,
    pub storage: StorageChoice,
    /// The titles to install from the package, base before update before DLC.
    pub title_ids: Vec<String>,
    pub bytes: u64,
    /// The package holds more titles than this step wants: the installer installs all of them.
    pub installs_whole_package: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PlanTotals {
    pub installs: usize,
    pub updates: usize,
    pub dlc: usize,
    pub nand_bytes: u64,
    pub sd_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct LibrarySpace {
    pub nand: installplan::StorageBudget,
    pub sd: installplan::StorageBudget,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct LibraryPlan {
    pub actions: Vec<LibraryAction>,
    pub queue: Vec<QueueStep>,
    /// Selected actions the installer would refuse (not queued).
    pub blocked: Vec<LibraryAction>,
    pub totals: PlanTotals,
    /// Space per storage: what everything wanted needs (the queue plus what was blocked for lack of
    /// space), what is free and how far over it is. `nand` is the console storage, `sd` the card.
    pub space: LibrarySpace,
    pub warnings: Vec<String>,
}

#[derive(Clone)]
pub struct PlanPolicy {
    /// Only these applications (empty: all). Naming an application also selects its install.
    pub only: BTreeSet<u64>,
    pub exclude: BTreeSet<u64>,
    /// Never update an application past this patch version.
    pub pin: BTreeMap<u64, u32>,
    pub include_dlc: bool,
    pub include_installs: bool,
    pub no_updates: bool,
    pub storage: StoragePolicy,
    /// Read NCA headers of the chosen packages to catch missing keys and ticketless encrypted content.
    pub deep: bool,
    pub compressed_supported: bool,
}

impl Default for PlanPolicy {
    fn default() -> Self {
        Self {
            only: BTreeSet::new(),
            exclude: BTreeSet::new(),
            pin: BTreeMap::new(),
            include_dlc: false,
            include_installs: false,
            no_updates: false,
            storage: StoragePolicy::Auto,
            deep: true,
            // The installer streams NSZ and XCZ, so a plan must not block them by default.
            compressed_supported: true,
        }
    }
}

/// What the emuMMC offers the planner besides its inventory.
pub struct PlanEnvironment<'a> {
    pub installed: &'a Inventory,
    pub firmware: Option<u32>,
    pub free_nand: Option<u64>,
    pub free_sd: Option<u64>,
    pub free_ticket_slots: Option<usize>,
    pub keys: Option<&'a Keys>,
}

#[derive(Default)]
struct InstalledApp {
    base: Option<(u32, String)>,
    patch: Option<(u32, String)>,
    addons: BTreeMap<u64, u32>,
    required: Option<u32>,
    listed: Option<u32>,
    /// Archived parts (an update or extra the console lists but has no files for): the storage its entry is on.
    hollow: BTreeMap<u64, StorageChoice>,
}

fn installed_view(inv: &Inventory) -> BTreeMap<u64, InstalledApp> {
    let mut out: BTreeMap<u64, InstalledApp> = BTreeMap::new();
    // An archived game is not installed (the console keeps an entry but no files): the library offers it.
    for app in inv.apps.iter().filter(|a| !a.is_archived()) {
        let id = parse_id(&app.application_id);
        let entry = out.entry(id).or_default();
        entry.required = app.required_version;
        entry.listed = app.listed_version;
        // A hollow record (an archived update or extra) is not installed: the library offers it, for the storage its
        // entry is on.
        for record in app.records.iter().filter(|r| r.is_hollow()) {
            entry
                .hollow
                .insert(parse_id(&record.title_id), storage_of(&record.storage));
        }
        for record in app.records.iter().filter(|r| !r.is_hollow()) {
            match record.kind {
                "application" => entry.base = Some((record.version, record.storage.clone())),
                "patch" => entry.patch = Some((record.version, record.storage.clone())),
                "add-on" => {
                    entry
                        .addons
                        .insert(parse_id(&record.title_id), record.version);
                }
                _ => {}
            }
        }
    }
    out
}

fn storage_of(name: &str) -> StorageChoice {
    if name.contains("sd") {
        StorageChoice::Sd
    } else {
        StorageChoice::Nand
    }
}

fn package_ref(c: &Candidate) -> PackageRef {
    PackageRef {
        path: c.path.clone(),
        source: c.source.clone(),
        size_bytes: c.size_bytes,
        compressed: c.compressed,
        display_hint: c.display_hint.clone(),
    }
}

struct Budget {
    nand: Option<u64>,
    sd: Option<u64>,
}

impl Budget {
    fn remaining(&self, storage: StorageChoice) -> Option<u64> {
        match storage {
            StorageChoice::Nand => self.nand,
            StorageChoice::Sd => self.sd,
        }
    }

    fn spend(&mut self, storage: StorageChoice, bytes: u64) {
        let slot = match storage {
            StorageChoice::Nand => &mut self.nand,
            StorageChoice::Sd => &mut self.sd,
        };
        if let Some(free) = slot {
            *free = free.saturating_sub(bytes);
        }
    }
}

/// Plans library actions for an emuMMC and builds the install queue.
pub fn plan(
    view: &LibraryView,
    package_index: &LibraryIndex,
    env: &PlanEnvironment,
    policy: &PlanPolicy,
) -> LibraryPlan {
    let installed = installed_view(env.installed);
    let mut out = LibraryPlan::default();
    let mut budget = Budget {
        nand: env.free_nand,
        sd: env.free_sd,
    };
    let mut free_slots = env.free_ticket_slots;
    let mut deep_cache: BTreeMap<String, Option<(usize, usize)>> = BTreeMap::new();
    if env.free_nand.is_none() {
        out.warnings
            .push("free space on the NAND was not checked".into());
    }
    let wanted = |app: u64| -> bool {
        (policy.only.is_empty() || policy.only.contains(&app)) && !policy.exclude.contains(&app)
    };

    // Every application either side knows, in id order.
    let mut app_ids: BTreeSet<u64> = installed.keys().copied().collect();
    app_ids.extend(view.apps.keys().map(|k| parse_id(k)));

    for app_id in app_ids {
        if !wanted(app_id) {
            continue;
        }
        let id_text = hex_id(app_id);
        let lib = view.apps.get(&id_text);
        let inst = installed.get(&app_id);
        let base_installed = inst.is_some_and(|i| i.base.is_some());
        let named = policy.only.contains(&app_id);

        // Nothing in the library for an installed game.
        if base_installed && lib.is_none() {
            out.actions.push(LibraryAction {
                kind: ActionKind::InstalledNotInLibrary,
                application_id: id_text.clone(),
                title_id: None,
                from_version: None,
                to_version: None,
                reason: "installed, but no package for it is in the library".into(),
                package: None,
                storage: inst
                    .and_then(|i| i.base.as_ref())
                    .map(|(_, s)| storage_of(s)),
                bytes: 0,
                verdict: None,
                selected: false,
            });
            continue;
        }
        let Some(lib) = lib else { continue };

        // Library items whose base game exists nowhere.
        if !base_installed && lib.bases.is_empty() {
            out.actions.push(LibraryAction {
                kind: ActionKind::OrphanInLibrary,
                application_id: id_text.clone(),
                title_id: None,
                from_version: None,
                to_version: None,
                reason: format!(
                    "{} update package(s) and {} add-on(s) in the library, but no base game in the library or on the emuMMC",
                    lib.patches.len(),
                    lib.addons.len()
                ),
                package: None,
                storage: None,
                bytes: 0,
                verdict: None,
                selected: false,
            });
            continue;
        }

        // Is this application going to exist on the emuMMC? (installed, or its install selected)
        let install_selected = !base_installed && (policy.include_installs || named);
        let mut storage = inst
            .and_then(|i| i.base.as_ref())
            .map(|(_, s)| storage_of(s));

        if !base_installed {
            let Some(base) = lib.bases.first() else {
                continue;
            };
            let chosen = match policy.storage {
                StoragePolicy::Nand => StorageChoice::Nand,
                StoragePolicy::Sd => StorageChoice::Sd,
                StoragePolicy::Auto => match budget.sd {
                    Some(free) if free >= base.size_bytes => StorageChoice::Sd,
                    _ => StorageChoice::Nand,
                },
            };
            storage = Some(chosen);
            let mut action = LibraryAction {
                kind: ActionKind::Install,
                application_id: id_text.clone(),
                title_id: Some(base.title_id.clone()),
                from_version: None,
                to_version: Some(base.version),
                reason: if base.damaged {
                    "the only copy in the library is damaged".into()
                } else {
                    "in the library, not installed".into()
                },
                package: Some(package_ref(base)),
                storage: Some(chosen),
                bytes: 0,
                verdict: None,
                selected: install_selected,
            };
            if install_selected {
                judge(
                    &mut action,
                    base,
                    package_index,
                    env,
                    policy,
                    &mut budget,
                    &mut free_slots,
                    &mut deep_cache,
                );
            }
            out.actions.push(action);
        }

        let Some(storage) = storage else { continue };
        // An archived part goes back to the storage its entry is on; every other part follows the base.
        let part_storage = |title: &str| {
            inst.and_then(|i| i.hollow.get(&parse_id(title)).copied())
                .unwrap_or(storage)
        };
        // Updates and DLC only make sense for an installed game, or one being installed now.
        if !base_installed && !install_selected {
            continue;
        }
        let installed_patch = inst.and_then(|i| i.patch.as_ref()).map_or(0, |(v, _)| *v);
        let have_patch = inst.is_some_and(|i| i.patch.is_some());
        let pin = policy.pin.get(&app_id).copied();

        // Updates.
        let eligible_patch = lib
            .patches
            .iter()
            .find(|c| pin.is_none_or(|p| c.version <= p));
        if let Some(patch) = eligible_patch
            && (patch.version > installed_patch || (!have_patch && !base_installed))
        {
            let mut action = LibraryAction {
                kind: ActionKind::Update,
                application_id: id_text.clone(),
                title_id: Some(patch.title_id.clone()),
                from_version: have_patch.then_some(installed_patch),
                to_version: Some(patch.version),
                reason: if !base_installed {
                    "update for the base game being installed".into()
                } else if have_patch {
                    format!(
                        "library has v{} (installed v{installed_patch})",
                        patch.version
                    )
                } else {
                    "the base game is installed without an update".into()
                },
                package: Some(package_ref(patch)),
                storage: Some(part_storage(&patch.title_id)),
                bytes: 0,
                verdict: None,
                selected: !policy.no_updates,
            };
            if action.selected {
                judge(
                    &mut action,
                    patch,
                    package_index,
                    env,
                    policy,
                    &mut budget,
                    &mut free_slots,
                    &mut deep_cache,
                );
            }
            out.actions.push(action);
        }

        // DLC.
        for (title_id, candidates) in &lib.addons {
            let Some(best) = candidates.first() else {
                continue;
            };
            let have = inst.and_then(|i| i.addons.get(&parse_id(title_id)).copied());
            let reason = match have {
                None => "DLC in the library, not installed".to_string(),
                Some(v) if v < best.version => {
                    format!("library has v{} of this DLC (installed v{v})", best.version)
                }
                Some(_) => continue,
            };
            let mut action = LibraryAction {
                kind: ActionKind::AddDlc,
                application_id: id_text.clone(),
                title_id: Some(title_id.clone()),
                from_version: have,
                to_version: Some(best.version),
                reason,
                package: Some(package_ref(best)),
                storage: Some(part_storage(title_id)),
                bytes: 0,
                verdict: None,
                selected: policy.include_dlc,
            };
            if action.selected {
                judge(
                    &mut action,
                    best,
                    package_index,
                    env,
                    policy,
                    &mut budget,
                    &mut free_slots,
                    &mut deep_cache,
                );
            }
            out.actions.push(action);
        }

        // The console's own records say a newer update exists.
        if base_installed && !policy.no_updates {
            let hint = inst
                .map(|i| i.required.unwrap_or(0).max(i.listed.unwrap_or(0)))
                .unwrap_or(0);
            let best_available = lib.patches.first().map_or(0, |c| c.version);
            if hint > installed_patch.max(best_available) {
                out.actions.push(LibraryAction {
                    kind: ActionKind::OutdatedButNoSource,
                    application_id: id_text.clone(),
                    title_id: None,
                    from_version: Some(installed_patch),
                    to_version: Some(hint),
                    reason: format!(
                        "the console's version records mention v{hint}, newer than the installed v{installed_patch} and anything in the library"
                    ),
                    package: None,
                    storage: Some(storage),
                    bytes: 0,
                    verdict: None,
                    selected: false,
                });
            }
        }
    }

    finish_queue(&mut out, package_index, policy, env);
    let wanted = |storage: StorageChoice, queued: u64| -> u64 {
        queued
            + out
                .blocked
                .iter()
                .filter(|a| a.storage == Some(storage))
                .filter(|a| a.verdict.as_ref().is_some_and(|v| v.no_space))
                .map(|a| a.verdict.as_ref().map_or(0, |v| v.needed_bytes))
                .sum::<u64>()
    };
    out.space = LibrarySpace {
        nand: installplan::StorageBudget::new(
            wanted(StorageChoice::Nand, out.totals.nand_bytes),
            env.free_nand,
        ),
        sd: installplan::StorageBudget::new(
            wanted(StorageChoice::Sd, out.totals.sd_bytes),
            env.free_sd,
        ),
    };
    out.actions.sort_by(|a, b| {
        a.application_id
            .cmp(&b.application_id)
            .then(a.kind.cmp(&b.kind))
            .then(a.title_id.cmp(&b.title_id))
    });
    out
}

#[allow(clippy::too_many_arguments)]
fn judge(
    action: &mut LibraryAction,
    candidate: &Candidate,
    index: &LibraryIndex,
    env: &PlanEnvironment,
    policy: &PlanPolicy,
    budget: &mut Budget,
    free_slots: &mut Option<usize>,
    deep_cache: &mut BTreeMap<String, Option<(usize, usize)>>,
) {
    let Some(package) = index.packages.get(&candidate.path) else {
        return;
    };
    let storage = action.storage.unwrap_or(StorageChoice::Nand);
    let ids: BTreeSet<String> = [candidate.title_id.clone()].into();
    let deep = if policy.deep {
        *deep_cache
            .entry(candidate.path.clone())
            .or_insert_with(|| deep_counts(&candidate.path, env.keys))
    } else {
        None
    };
    let report = report_for(package, &ids, deep);
    let ctx = InstallContext {
        installed: env.installed,
        target: match storage {
            StorageChoice::Nand => Target::NandUser,
            StorageChoice::Sd => Target::SdCard,
        },
        firmware: env.firmware,
        free_bytes: budget.remaining(storage),
        free_ticket_slots: *free_slots,
        reinstall: false,
        allow_downgrade: false,
        compressed_supported: policy.compressed_supported,
    };
    let verdict = installplan::plan(&report, &ctx);
    let installable = verdict.installable();
    if installable {
        budget.spend(storage, verdict.bytes_to_copy);
        if let Some(slots) = free_slots {
            *slots = slots.saturating_sub(verdict.tickets_to_add);
        }
    }
    action.bytes = verdict.bytes_to_copy;
    action.verdict = Some(Verdict {
        installable,
        refusals: verdict.refusals.iter().map(|r| r.message.clone()).collect(),
        warnings: verdict.warnings.clone(),
        bytes_to_copy: verdict.bytes_to_copy,
        needed_bytes: verdict.needed_bytes,
        free_bytes: verdict.free_bytes,
        over_by_bytes: verdict.over_by_bytes,
        no_space: verdict
            .refusals
            .iter()
            .any(|r| r.code == installplan::RefusalCode::NoSpace),
    });
}

/// Reads the NCA headers of one package to count NCAs that need a title key and header read
/// failures. None when keys are missing or the package cannot be read.
fn deep_counts(path: &str, keys: Option<&Keys>) -> Option<(usize, usize)> {
    let keys = keys?;
    let report = nspfile::inspect(Path::new(path), Some(keys), true).ok()?;
    Some((
        report.title_key_ncas.unwrap_or(0),
        report.nca_header_failures.unwrap_or(0),
    ))
}

fn finish_queue(
    out: &mut LibraryPlan,
    index: &LibraryIndex,
    policy: &PlanPolicy,
    _env: &PlanEnvironment,
) {
    let rank = |k: ActionKind| match k {
        ActionKind::Install => 0,
        ActionKind::Update => 1,
        _ => 2,
    };
    let mut chosen: Vec<LibraryAction> = out
        .actions
        .iter()
        .filter(|a| {
            a.selected
                && matches!(
                    a.kind,
                    ActionKind::Install | ActionKind::Update | ActionKind::AddDlc
                )
        })
        .cloned()
        .collect();
    chosen.sort_by(|a, b| {
        a.application_id
            .cmp(&b.application_id)
            .then(rank(a.kind).cmp(&rank(b.kind)))
            .then(a.title_id.cmp(&b.title_id))
    });
    let mut blocked = Vec::new();
    let mut steps: Vec<QueueStep> = Vec::new();
    for action in &chosen {
        let installable = action.verdict.as_ref().is_some_and(|v| v.installable);
        if !installable {
            blocked.push(action.clone());
            continue;
        }
        let (Some(package), Some(storage), Some(title)) =
            (&action.package, action.storage, &action.title_id)
        else {
            continue;
        };
        out.totals_for(action, storage);
        if let Some(last) = steps.last_mut()
            && last.package.path == package.path
            && last.application_id == action.application_id
            && last.storage == storage
        {
            last.title_ids.push(title.clone());
            last.bytes += action.bytes;
            continue;
        }
        let in_package = index
            .packages
            .get(&package.path)
            .map_or(1, |p| p.titles.len());
        steps.push(QueueStep {
            order: 0,
            application_id: action.application_id.clone(),
            package: package.clone(),
            storage,
            title_ids: vec![title.clone()],
            bytes: action.bytes,
            installs_whole_package: in_package > 1,
        });
    }
    for step in &mut steps {
        let in_package = index
            .packages
            .get(&step.package.path)
            .map_or(1, |p| p.titles.len());
        step.installs_whole_package = in_package > step.title_ids.len();
    }
    for (i, step) in steps.iter_mut().enumerate() {
        step.order = i + 1;
    }
    let _ = policy;
    out.queue = steps;
    out.blocked = blocked;
}

impl LibraryPlan {
    fn totals_for(&mut self, action: &LibraryAction, storage: StorageChoice) {
        match action.kind {
            ActionKind::Install => self.totals.installs += 1,
            ActionKind::Update => self.totals.updates += 1,
            ActionKind::AddDlc => self.totals.dlc += 1,
            _ => {}
        }
        match storage {
            StorageChoice::Nand => self.totals.nand_bytes += action.bytes,
            StorageChoice::Sd => self.totals.sd_bytes += action.bytes,
        }
    }
}

/// Priorities by source label, for `aggregate`.
pub fn priorities(config: &LibraryConfig) -> BTreeMap<String, i32> {
    config
        .sources
        .iter()
        .map(|s| (s.label.clone(), s.priority))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::titles::{App, ContentRef, Record};
    use xts_mode::Xts128;

    const HEADER_KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const AREA_KEY: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";

    fn test_keys() -> Keys {
        Keys::parse(&format!(
            "header_key = {HEADER_KEY}\nkey_area_key_application_00 = {AREA_KEY}\n"
        ))
    }

    fn pfs0(files: &[(String, Vec<u8>)]) -> Vec<u8> {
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

    /// A common-key RSA-2048 ticket whose rights id starts with the title id.
    fn ticket(title_id: u64, key_type: u8) -> Vec<u8> {
        let skip = 4 + 0x100 + 0x3c;
        let mut data = vec![0u8; skip + 0x180];
        data[..4].copy_from_slice(&0x0001_0004u32.to_le_bytes());
        let body = &mut data[skip..];
        body[..15].copy_from_slice(b"Root-CA00000003");
        body[0x140] = 2;
        body[0x141] = key_type;
        body[0x160..0x168].copy_from_slice(&title_id.to_be_bytes());
        body[0x16f] = 4;
        data
    }

    fn cnmt(
        title_id: u64,
        version: u32,
        meta_type: u8,
        related: u64,
        content_id: [u8; 16],
    ) -> Vec<u8> {
        let ext_len: usize = if meta_type == 0x81 { 0x18 } else { 0x10 };
        let mut data = vec![0u8; 0x20 + ext_len + 0x38];
        data[0..8].copy_from_slice(&title_id.to_le_bytes());
        data[8..12].copy_from_slice(&version.to_le_bytes());
        data[12] = meta_type;
        data[14..16].copy_from_slice(&(ext_len as u16).to_le_bytes());
        data[16..18].copy_from_slice(&1u16.to_le_bytes());
        data[0x20..0x28].copy_from_slice(&related.to_le_bytes());
        data[0x28..0x2C].copy_from_slice(&(15u32 << 26).to_le_bytes());
        let record = 0x20 + ext_len;
        data[record + 0x20..record + 0x30].copy_from_slice(&content_id);
        data[record + 0x30..record + 0x36].copy_from_slice(&[0x40, 0, 0, 0, 0, 0]);
        data[record + 0x36] = 1;
        data
    }

    fn meta_nca(cnmt_bytes: Vec<u8>) -> Vec<u8> {
        let inner = pfs0(&[("meta.cnmt".to_string(), cnmt_bytes)]);
        let mut section = inner.clone();
        section.resize(inner.len().div_ceil(0x200) * 0x200, 0);
        let mut header = vec![0u8; 0xC00];
        header[0x200..0x204].copy_from_slice(b"NCA3");
        header[0x205] = 1;
        header[0x206] = 1;
        header[0x207] = 0;
        let start = 0xC00u32 / 0x200;
        let end = start + (section.len() / 0x200) as u32;
        header[0x240..0x244].copy_from_slice(&start.to_le_bytes());
        header[0x244..0x248].copy_from_slice(&end.to_le_bytes());
        let fs = 0x400;
        header[fs + 2] = 1;
        header[fs + 3] = 2;
        header[fs + 4] = 1;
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

    fn hex32(bytes: &[u8; 16]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A real NSP (PFS0, encrypted meta NCA, ticket) for one title.
    fn nsp(title_id: u64, version: u32, meta_type: u8, related: u64, seed: u8) -> Vec<u8> {
        let content_id = [seed; 16];
        pfs0(&[
            (
                format!("{}.cnmt.nca", hex32(&[seed.wrapping_add(1); 16])),
                meta_nca(cnmt(title_id, version, meta_type, related, content_id)),
            ),
            (format!("{}.nca", hex32(&content_id)), vec![0u8; 64]),
            (
                format!("{}.tik", hex32(&[seed.wrapping_add(2); 16])),
                ticket(title_id, 0),
            ),
        ])
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-lib-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const BASE: u64 = 0x0100_5d10_0807_a000;
    const PATCH: u64 = 0x0100_5d10_0807_a800;
    const DLC1: u64 = 0x0100_5d10_0807_b001;

    fn config_for(dir: &Path) -> LibraryConfig {
        LibraryConfig::from_roots(&[dir.to_path_buf()])
    }

    fn scan_dir(dir: &Path, index: &Path) -> (LibraryIndex, ScanReport) {
        scan(
            &config_for(dir),
            index,
            &test_keys(),
            &ScanOptions::default(),
            &ScanControl::default(),
        )
        .unwrap()
    }

    #[test]
    fn what_a_package_is_comes_from_its_meta_never_from_its_name() {
        let dir = temp_dir("lying");
        // Names that lie in every way: a DLC called like the base, an update called game.nsp, a
        // base game with another game's id and version tags in its name.
        std::fs::write(
            dir.join("Pokemon Quest [01005d100807a000][v0].nsp"),
            nsp(DLC1, 0, 0x82, BASE, 0x10),
        )
        .unwrap();
        std::fs::write(dir.join("game.nsp"), nsp(PATCH, 65536, 0x81, BASE, 0x20)).unwrap();
        std::fs::write(
            dir.join("Totally Different Game [0100ffffffffe000][v999].nsp"),
            nsp(BASE, 0, 0x80, PATCH, 0x30),
        )
        .unwrap();
        let (index, report) = scan_dir(&dir, &dir.join("index.json"));
        let _ = std::fs::remove_file(dir.join("index.json"));
        assert_eq!(report.packages, 3, "{report:?}");
        let by_name = |name: &str| {
            index
                .packages
                .values()
                .find(|p| p.path.ends_with(name))
                .unwrap_or_else(|| panic!("{name} not indexed"))
        };
        let dlc = &by_name("Pokemon Quest [01005d100807a000][v0].nsp").titles[0];
        assert_eq!(
            (dlc.kind.as_str(), dlc.title_id.as_str(), dlc.version),
            ("add-on", "01005d100807b001", 0)
        );
        assert_eq!(dlc.application_id, "01005d100807a000");
        let update = &by_name("game.nsp").titles[0];
        assert_eq!((update.kind.as_str(), update.version), ("patch", 65536));
        let base = &by_name("Totally Different Game [0100ffffffffe000][v999].nsp").titles[0];
        assert_eq!(
            (base.kind.as_str(), base.title_id.as_str(), base.version),
            ("application", "01005d100807a000", 0)
        );
        // The view groups them by the application the metas name, not by the file names.
        let view = aggregate(&index, &priorities(&config_for(&dir)));
        let app = &view.apps["01005d100807a000"];
        assert_eq!(
            (app.bases.len(), app.patches.len(), app.addons.len()),
            (1, 1, 1)
        );
        assert!(by_name("game.nsp").has_ticket_for("01005d100807a800"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn two_folders(root: &Path) -> (PathBuf, PathBuf, LibraryConfig) {
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut config = LibraryConfig::from_roots(&[a.clone(), b.clone()]);
        config.sources[0].label = "One".into();
        config.sources[1].label = "Two".into();
        (a, b, config)
    }

    fn only(label: &str) -> ScanOptions {
        ScanOptions {
            only_source: Some(label.into()),
            ..ScanOptions::default()
        }
    }

    #[test]
    fn looking_through_one_folder_reads_only_that_folder_and_marks_only_it() {
        let root = temp_dir("one-folder");
        let (a, b, config) = two_folders(&root);
        std::fs::write(a.join("base.nsp"), nsp(BASE, 0, 0x80, PATCH, 0x10)).unwrap();
        std::fs::write(b.join("dlc.nsp"), nsp(DLC1, 0, 0x82, BASE, 0x20)).unwrap();
        let index_path = root.join("idx").join("index.json");
        let run = |options: &ScanOptions| {
            scan(
                &config,
                &index_path,
                &test_keys(),
                options,
                &ScanControl::default(),
            )
        };

        let (index, report) = run(&only("One")).unwrap();
        assert_eq!(report.sources.len(), 1, "{report:?}");
        assert_eq!(report.sources[0].label, "One");
        assert_eq!((report.inspected, report.packages), (1, 1));
        assert!(
            index
                .packages
                .values()
                .all(|p| p.source == "One" && p.path.starts_with(a.to_str().unwrap()))
        );
        assert!(index.folder_marks.contains_key("One"));
        assert!(
            !index.folder_marks.contains_key("Two"),
            "the other folder was not looked through"
        );

        // Then the other one: both are in the index, each with its own mark.
        let (index, _) = run(&only("Two")).unwrap();
        assert_eq!(index.packages.len(), 2);
        assert!(index.folder_marks.contains_key("One") && index.folder_marks.contains_key("Two"));

        // A file gone from each folder: looking through One drops only One's, Two's stays until Two is looked through.
        std::fs::remove_file(a.join("base.nsp")).unwrap();
        std::fs::remove_file(b.join("dlc.nsp")).unwrap();
        let (index, report) = run(&only("One")).unwrap();
        assert_eq!(report.removed, 1);
        assert_eq!(index.packages.len(), 1);
        assert!(index.packages.values().all(|p| p.source == "Two"));
        let (index, _) = run(&ScanOptions::default()).unwrap();
        assert!(index.packages.is_empty());

        // A folder that is not in the list, or is not for games, is refused.
        assert!(run(&only("Nope")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_stopped_or_quick_look_does_not_mark_the_folder_as_looked_through() {
        let root = temp_dir("marks-quick");
        let (a, _b, config) = two_folders(&root);
        std::fs::write(a.join("base.nsp"), nsp(BASE, 0, 0x80, PATCH, 0x10)).unwrap();
        let index_path = root.join("index.json");
        let (index, _) = scan(
            &config,
            &index_path,
            &test_keys(),
            &ScanOptions {
                limit: Some(1),
                ..ScanOptions::default()
            },
            &ScanControl::default(),
        )
        .unwrap();
        assert!(index.folder_marks.is_empty(), "{:?}", index.folder_marks);
        let (index, _) = scan_dir_config(&config, &index_path);
        assert_eq!(index.folder_marks.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn scan_dir_config(config: &LibraryConfig, index: &Path) -> (LibraryIndex, ScanReport) {
        scan(
            config,
            index,
            &test_keys(),
            &ScanOptions::default(),
            &ScanControl::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_folders_fingerprint_moves_when_something_is_added_or_removed_at_the_top_or_one_level_down()
    {
        let dir = temp_dir("fingerprint");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.nsp"), b"one").unwrap();
        let first = folder_fingerprint(&dir).unwrap();
        assert_eq!(first, folder_fingerprint(&dir).unwrap(), "it is steady");
        // One level down: the subfolder's own modification time moves.
        std::thread::sleep(std::time::Duration::from_millis(40));
        std::fs::write(dir.join("sub").join("b.nsp"), b"two").unwrap();
        let second = folder_fingerprint(&dir).unwrap();
        assert_ne!(first, second);
        // At the top: a file removed.
        std::fs::remove_file(dir.join("a.nsp")).unwrap();
        let third = folder_fingerprint(&dir).unwrap();
        assert_ne!(second, third);
        // A folder that cannot be read has none.
        assert!(folder_fingerprint(&dir.join("missing")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rescan_reads_only_changed_files_and_drops_vanished_ones() {
        let dir = temp_dir("incremental");
        let index_path = dir.join("idx").join("index.json");
        std::fs::write(dir.join("a.nsp"), nsp(BASE, 0, 0x80, PATCH, 0x10)).unwrap();
        std::fs::write(dir.join("b.nsp"), nsp(DLC1, 0, 0x82, BASE, 0x20)).unwrap();
        let (_, first) = scan_dir(&dir, &index_path);
        assert_eq!((first.inspected, first.reused, first.packages), (2, 0, 2));
        let (_, second) = scan_dir(&dir, &index_path);
        assert_eq!((second.inspected, second.reused), (0, 2));
        // A changed file is read again; a deleted one leaves the index.
        std::fs::write(dir.join("b.nsp"), nsp(DLC1, 5, 0x82, BASE, 0x21)).unwrap();
        std::fs::remove_file(dir.join("a.nsp")).unwrap();
        let (index, third) = scan_dir(&dir, &index_path);
        assert_eq!((third.inspected, third.reused, third.removed), (1, 0, 1));
        assert_eq!(index.packages.len(), 1);
        assert_eq!(index.packages.values().next().unwrap().titles[0].version, 5);
        // The index file is private.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&index_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_scan_keeps_its_progress_and_resumes() {
        let dir = temp_dir("cancel");
        let index_path = dir.join("index.json");
        for i in 0..4u8 {
            std::fs::write(
                dir.join(format!("p{i}.nsp")),
                nsp(DLC1 + u64::from(i), 0, 0x82, BASE, 0x40 + i * 4),
            )
            .unwrap();
        }
        let cancel = AtomicBool::new(false);
        let seen = std::cell::Cell::new(0);
        let progress = |p: &ScanProgress| {
            if p.phase == ScanPhase::Inspecting {
                seen.set(seen.get() + 1);
                if seen.get() == 3 {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        };
        let (index, report) = scan(
            &config_for(&dir),
            &index_path,
            &test_keys(),
            &ScanOptions {
                flush_every: 1,
                ..ScanOptions::default()
            },
            &ScanControl {
                cancel: Some(&cancel),
                progress: Some(&progress),
            },
        )
        .unwrap();
        assert!(report.cancelled);
        assert_eq!(
            index.packages.len(),
            3,
            "the package in flight finishes, the fourth is not read"
        );
        let (resumed, again) = scan_dir(&dir, &index_path);
        assert_eq!((again.reused, again.inspected), (3, 1));
        assert_eq!(resumed.packages.len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_sources_and_bad_files_are_reported_not_fatal() {
        let dir = temp_dir("bad");
        std::fs::write(dir.join("junk.nsp"), b"not a package at all").unwrap();
        std::fs::write(dir.join("ok.nsp"), nsp(BASE, 0, 0x80, PATCH, 0x10)).unwrap();
        let mut config = config_for(&dir);
        config.sources.push(LibrarySource {
            label: "gone".into(),
            path: dir.join("missing-share"),
            priority: 1,
            enabled: true,
            include: vec![],
            exclude: vec![],
            purpose: games_purpose(),
        });
        let (index, report) = scan(
            &config,
            &dir.join("index.json"),
            &test_keys(),
            &ScanOptions::default(),
            &ScanControl::default(),
        )
        .unwrap();
        assert_eq!(report.failed, 1);
        let gone = report.sources.iter().find(|s| s.label == "gone").unwrap();
        assert!(!gone.readable && gone.error.is_some());
        let junk = index
            .packages
            .values()
            .find(|p| p.path.ends_with("junk.nsp"))
            .unwrap();
        assert!(junk.error.is_some() && junk.titles.is_empty() && junk.damaged());
        let view = aggregate(&index, &priorities(&config));
        assert!(
            view.issues
                .iter()
                .any(|i| i.code == IssueCode::DamagedPackage)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn include_and_exclude_globs_and_source_overlap_follow_priority() {
        let dir = temp_dir("globs");
        std::fs::create_dir_all(dir.join("keep")).unwrap();
        std::fs::create_dir_all(dir.join("skip")).unwrap();
        std::fs::write(dir.join("keep/a.nsp"), nsp(BASE, 0, 0x80, PATCH, 0x10)).unwrap();
        std::fs::write(dir.join("skip/b.nsp"), nsp(DLC1, 0, 0x82, BASE, 0x20)).unwrap();
        std::fs::write(dir.join("keep/notes.txt"), b"x").unwrap();
        let config = LibraryConfig {
            version: 1,
            sources: vec![
                LibrarySource {
                    label: "low".into(),
                    path: dir.clone(),
                    priority: 1,
                    enabled: true,
                    include: vec![],
                    exclude: vec!["skip/*".into()],
                    purpose: games_purpose(),
                },
                LibrarySource {
                    label: "high".into(),
                    path: dir.join("keep"),
                    priority: 9,
                    enabled: true,
                    include: vec!["*.NSP".into()],
                    exclude: vec![],
                    purpose: games_purpose(),
                },
            ],
        };
        let (found, statuses) = walk_sources(&config);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found.values().next().unwrap(),
            "high",
            "overlapping folders: the higher priority wins"
        );
        assert_eq!(statuses.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_configuration_is_validated_and_saved_privately() {
        let dir = temp_dir("config");
        let path = dir.join("configs").join("library.json");
        assert!(LibraryConfig::load(&path).unwrap().sources.is_empty());
        let good =
            LibraryConfig::from_roots(&[PathBuf::from("/srv/games"), PathBuf::from("/mnt/more")]);
        good.save(&path).unwrap();
        assert_eq!(LibraryConfig::load(&path).unwrap(), good);
        assert_eq!(
            good.sources[0].priority, 2,
            "the first root has the highest priority"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let mut dup = good.clone();
        dup.sources[1].label = dup.sources[0].label.to_uppercase();
        assert!(
            dup.validate().is_err(),
            "labels are unique, case-insensitively"
        );
        let mut empty = good.clone();
        empty.sources[0].label = " ".into();
        assert!(empty.validate().is_err());
        let mut wild = good.clone();
        wild.sources[0].priority = 5000;
        assert!(wild.validate().is_err());
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(LibraryConfig::load(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- planning against an inventory, on hand-made indexed packages ----

    fn titled(id: u64, version: u32, kind: &str, meta_type: u8, app: u64) -> IndexedTitle {
        IndexedTitle {
            title_id: hex_id(id),
            version,
            meta_type,
            kind: kind.into(),
            application_id: hex_id(app),
            application_id_from_meta: true,
            meta_nca: format!("{id:x}.cnmt.nca"),
            attributes: 0,
            related_id: Some(hex_id(app)),
            required_system_version: None,
            required_application_version: None,
            extended_header_len: 16,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: vec![IndexedContent {
                id: format!("{:032x}", id as u128 * 7 + u128::from(version)),
                size: 1000,
                content_type: "Program".into(),
                present: true,
            }],
        }
    }

    fn pkg(path: &str, source: &str, size: u64, titles: Vec<IndexedTitle>) -> IndexedPackage {
        let tickets = titles
            .iter()
            .map(|t| IndexedTicket {
                name: format!("{}.tik", t.title_id),
                size_bytes: 704,
                signature_type: "rsa2048_sha256".into(),
                signature_type_raw: 0x10004,
                issuer: "Root-CA00000003-XS00000020".into(),
                key_type: "common".into(),
                format_version: 2,
                license_type: 0,
                master_key_revision: 4,
                rights_id_generation: 4,
                properties: 0,
                ticket_id: "0".into(),
                device_id: "0".into(),
                rights_id: format!("{}0000000000000004", t.title_id),
                account_id: 0,
            })
            .collect();
        IndexedPackage {
            path: path.into(),
            source: source.into(),
            size_bytes: size,
            mtime_secs: 1,
            mtime_nanos: 0,
            extension: "nsp".into(),
            container: "nsp".into(),
            compressed: false,
            entries: 4,
            nca_files: 1,
            meta_ncas: 1,
            compressed_files: 0,
            ticket_files: 1,
            certificate_files: 0,
            problems: vec![],
            error: None,
            titles,
            tickets,
            display_hint: Path::new(path)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            scanned_at: 0,
        }
    }

    fn index_of(packages: Vec<IndexedPackage>) -> LibraryIndex {
        LibraryIndex {
            version: INDEX_VERSION,
            packages: packages.into_iter().map(|p| (p.path.clone(), p)).collect(),
            updated_at: 0,
            controls: BTreeMap::new(),
            folder_marks: BTreeMap::new(),
        }
    }

    fn record(id: u64, kind: &'static str, version: u32, storage: &str) -> Record {
        Record {
            title_id: hex_id(id),
            version,
            kind,
            storage: storage.into(),
            in_content_db: Some(true),
            contents: vec![ContentRef {
                content_id: format!("{:032x}", id as u128 * 13 + u128::from(version)),
                size: 1,
                content_type: 1,
            }],
            ticket: None,
        }
    }

    fn app_with(app: u64, records: Vec<Record>, required: Option<u32>, listed: Option<u32>) -> App {
        App {
            application_id: hex_id(app),
            registered_at: 0,
            records,
            listed_version: listed,
            required_version: required,
        }
    }

    fn environment<'a>(inv: &'a Inventory) -> PlanEnvironment<'a> {
        PlanEnvironment {
            installed: inv,
            firmware: installplan::pack_firmware("23.5.0"),
            free_nand: Some(1 << 40),
            free_sd: Some(1 << 40),
            free_ticket_slots: Some(1000),
            keys: None,
        }
    }

    fn policy() -> PlanPolicy {
        PlanPolicy {
            deep: false,
            ..PlanPolicy::default()
        }
    }

    fn library() -> (LibraryIndex, LibraryView) {
        let index = index_of(vec![
            pkg(
                "/lib/base.nsp",
                "main",
                5000,
                vec![titled(BASE, 0, "application", 0x80, BASE)],
            ),
            pkg(
                "/lib/u1.nsp",
                "main",
                600,
                vec![titled(PATCH, 65536, "patch", 0x81, BASE)],
            ),
            pkg(
                "/lib/u2.nsp",
                "main",
                700,
                vec![titled(PATCH, 131072, "patch", 0x81, BASE)],
            ),
            pkg(
                "/lib/d1.nsp",
                "main",
                100,
                vec![titled(DLC1, 0, "add-on", 0x82, BASE)],
            ),
            pkg(
                "/lib/d2.nsp",
                "main",
                100,
                vec![titled(DLC1 + 1, 0, "add-on", 0x82, BASE)],
            ),
            pkg(
                "/lib/d3.nsp",
                "main",
                100,
                vec![titled(DLC1 + 4, 3, "add-on", 0x82, BASE)],
            ),
        ]);
        let view = aggregate(&index, &BTreeMap::from([("main".to_string(), 5)]));
        (index, view)
    }

    #[test]
    fn candidates_prefer_usable_then_version_then_priority_then_plain() {
        let mut damaged = pkg(
            "/lib/d.nsp",
            "a",
            10,
            vec![titled(PATCH, 999999, "patch", 0x81, BASE)],
        );
        damaged.problems.push("truncated".into());
        let mut compressed = pkg(
            "/lib/c.nsz",
            "a",
            10,
            vec![titled(PATCH, 131072, "patch", 0x81, BASE)],
        );
        compressed.compressed = true;
        let plain_low_priority = pkg(
            "/lib/p.nsp",
            "b",
            10,
            vec![titled(PATCH, 131072, "patch", 0x81, BASE)],
        );
        let index = index_of(vec![damaged, compressed, plain_low_priority]);
        let priorities = BTreeMap::from([("a".to_string(), 9), ("b".to_string(), 1)]);
        let view = aggregate(&index, &priorities);
        let patches = &view.apps[&hex_id(BASE)].patches;
        // The damaged v999999 never beats a usable copy; between equal versions the higher
        // source priority wins even over a plain copy in a lower-priority source.
        assert_eq!(patches[0].path, "/lib/c.nsz");
        assert_eq!(patches[1].path, "/lib/p.nsp");
        assert!(patches[2].damaged);
        // With equal priority the plain package beats the compressed one.
        let equal = aggregate(
            &index,
            &BTreeMap::from([("a".to_string(), 1), ("b".to_string(), 1)]),
        );
        assert_eq!(equal.apps[&hex_id(BASE)].patches[0].path, "/lib/p.nsp");
    }

    #[test]
    fn xcz_partition_size_complaints_are_not_damage_but_other_problems_are() {
        let mut xcz = pkg("/lib/g.xcz", "a", 10, vec![]);
        xcz.compressed = true;
        xcz.problems
            .push("entry secure extends beyond the end of the file (truncated or damaged)".into());
        assert!(!xcz.damaged());
        xcz.problems.push("entry foo has a bad offset".into());
        assert!(xcz.damaged());
        let mut plain = pkg("/lib/g.nsp", "a", 10, vec![]);
        plain
            .problems
            .push("entry secure extends beyond the end of the file".into());
        assert!(plain.damaged());
    }

    #[test]
    fn duplicates_orphans_and_titles_without_a_base_are_flagged() {
        let index = index_of(vec![
            pkg(
                "/a/u.nsp",
                "main",
                1,
                vec![titled(PATCH, 65536, "patch", 0x81, BASE)],
            ),
            pkg(
                "/b/u.nsp",
                "main",
                1,
                vec![titled(PATCH, 65536, "patch", 0x81, BASE)],
            ),
            pkg(
                "/a/d.nsp",
                "main",
                1,
                vec![titled(DLC1, 0, "add-on", 0x82, BASE)],
            ),
        ]);
        let view = aggregate(&index, &BTreeMap::new());
        let codes: Vec<IssueCode> = view.issues.iter().map(|i| i.code).collect();
        assert!(codes.contains(&IssueCode::DuplicateTitle));
        assert!(codes.contains(&IssueCode::UpdateWithoutBase));
        assert!(codes.contains(&IssueCode::AddonWithoutBase));
        // Against an empty emuMMC the application is an orphan in the library.
        let inv = Inventory::default();
        let result = plan(&view, &index, &environment(&inv), &policy());
        assert!(
            result
                .actions
                .iter()
                .any(|a| a.kind == ActionKind::OrphanInLibrary)
        );
        assert!(result.queue.is_empty());
    }

    #[test]
    fn an_installed_game_gets_the_newest_update_and_only_the_missing_dlc() {
        let (index, view) = library();
        let inv = Inventory {
            apps: vec![app_with(
                BASE,
                vec![
                    record(BASE, "application", 0, "built-in user"),
                    record(PATCH, "patch", 65536, "built-in user"),
                    record(DLC1, "add-on", 0, "built-in user"),
                    record(DLC1 + 4, "add-on", 1, "built-in user"),
                ],
                Some(65536),
                Some(65536),
            )],
            ..Inventory::default()
        };
        let mut p = policy();
        p.include_dlc = true;
        let result = plan(&view, &index, &environment(&inv), &p);
        let kinds: Vec<(ActionKind, Option<String>)> = result
            .actions
            .iter()
            .map(|a| (a.kind, a.title_id.clone()))
            .collect();
        // v131072 is newer than the installed v65536.
        assert!(kinds.contains(&(ActionKind::Update, Some(hex_id(PATCH)))));
        let update = result
            .actions
            .iter()
            .find(|a| a.kind == ActionKind::Update)
            .unwrap();
        assert_eq!(
            (update.from_version, update.to_version),
            (Some(65536), Some(131072))
        );
        // DLC1 is installed, DLC1+1 is missing, DLC1+4 has a newer version (3 vs 1).
        let dlc: Vec<&LibraryAction> = result
            .actions
            .iter()
            .filter(|a| a.kind == ActionKind::AddDlc)
            .collect();
        assert_eq!(dlc.len(), 2);
        assert!(
            dlc.iter()
                .any(|a| a.title_id.as_deref() == Some(&hex_id(DLC1 + 1))
                    && a.from_version.is_none())
        );
        assert!(
            dlc.iter()
                .any(|a| a.title_id.as_deref() == Some(&hex_id(DLC1 + 4))
                    && a.from_version == Some(1))
        );
        // No install action for the already installed base; the queue runs update before DLC.
        assert!(!result.actions.iter().any(|a| a.kind == ActionKind::Install));
        let order: Vec<&str> = result
            .queue
            .iter()
            .map(|s| s.title_ids[0].as_str())
            .collect();
        assert_eq!(order[0], hex_id(PATCH));
        assert_eq!(result.queue.len(), 3);
        assert_eq!(result.totals.updates, 1);
        assert_eq!(result.totals.dlc, 2);
        assert!(result.blocked.is_empty(), "{:?}", result.blocked);
        // --no-updates removes the update from the queue; DLC stay.
        let mut p = policy();
        p.include_dlc = true;
        p.no_updates = true;
        let result = plan(&view, &index, &environment(&inv), &p);
        assert!(result.queue.iter().all(|s| s.title_ids[0] != hex_id(PATCH)));
        // A pin below the library's newest update picks the best allowed one; pinned at the
        // installed version there is nothing to do.
        let mut p = policy();
        p.pin.insert(BASE, 65536);
        let result = plan(&view, &index, &environment(&inv), &p);
        assert!(!result.actions.iter().any(|a| a.kind == ActionKind::Update));
    }

    #[test]
    fn dlc_and_installs_are_listed_but_only_selected_by_policy() {
        let (index, view) = library();
        let inv = Inventory::default();
        let none = plan(&view, &index, &environment(&inv), &policy());
        let install = none
            .actions
            .iter()
            .find(|a| a.kind == ActionKind::Install)
            .unwrap();
        assert!(!install.selected, "installs are only queued on request");
        assert!(none.queue.is_empty());
        // Naming the application selects its install plus its update (DLC wait for include_dlc).
        let mut named = policy();
        named.only.insert(BASE);
        let result = plan(&view, &index, &environment(&inv), &named);
        let queue: Vec<String> = result.queue.iter().map(|s| s.title_ids.join("+")).collect();
        assert_eq!(queue[0], hex_id(BASE));
        assert_eq!(queue[1], hex_id(PATCH));
        assert_eq!(queue.len(), 2);
        assert_eq!(result.totals.installs, 1);
        // --exclude wins.
        let mut excluded = policy();
        excluded.include_installs = true;
        excluded.exclude.insert(BASE);
        assert!(
            plan(&view, &index, &environment(&inv), &excluded)
                .actions
                .is_empty()
        );
    }

    #[test]
    fn storage_follows_the_installed_base_and_auto_uses_the_sd_when_it_fits() {
        let (index, view) = library();
        // Installed on the SD: updates go to the SD whatever the policy says.
        let inv = Inventory {
            apps: vec![app_with(
                BASE,
                vec![record(BASE, "application", 0, "sd card")],
                None,
                None,
            )],
            ..Inventory::default()
        };
        let mut p = policy();
        p.storage = StoragePolicy::Nand;
        let result = plan(&view, &index, &environment(&inv), &p);
        assert!(
            result
                .actions
                .iter()
                .filter(|a| a.kind == ActionKind::Update)
                .all(|a| a.storage == Some(StorageChoice::Sd))
        );
        // A new install: auto picks the SD when it has room, the NAND when it does not.
        let fresh = Inventory::default();
        let mut p = policy();
        p.include_installs = true;
        let mut env = environment(&fresh);
        let result = plan(&view, &index, &env, &p);
        assert_eq!(
            result
                .actions
                .iter()
                .find(|a| a.kind == ActionKind::Install)
                .unwrap()
                .storage,
            Some(StorageChoice::Sd)
        );
        env.free_sd = Some(100);
        let result = plan(&view, &index, &env, &p);
        assert_eq!(
            result
                .actions
                .iter()
                .find(|a| a.kind == ActionKind::Install)
                .unwrap()
                .storage,
            Some(StorageChoice::Nand)
        );
        env.free_sd = None;
        let result = plan(&view, &index, &env, &p);
        assert_eq!(
            result
                .actions
                .iter()
                .find(|a| a.kind == ActionKind::Install)
                .unwrap()
                .storage,
            Some(StorageChoice::Nand)
        );
    }

    #[test]
    fn an_archived_update_or_extra_is_offered_for_the_storage_its_entry_is_on() {
        let (index, view) = library();
        // The base runs from the console storage; its update and one extra are only remembered, on the memory card.
        let hollow = |id: u64, kind: &'static str, version: u32| Record {
            in_content_db: Some(false),
            contents: Vec::new(),
            ..record(id, kind, version, "sd card")
        };
        let inv = Inventory {
            apps: vec![app_with(
                BASE,
                vec![
                    record(BASE, "application", 0, "built-in user"),
                    hollow(PATCH, "patch", 131072),
                    hollow(DLC1 + 1, "add-on", 0),
                ],
                Some(131072),
                Some(131072),
            )],
            ..Inventory::default()
        };
        let mut p = policy();
        p.include_dlc = true;
        let result = plan(&view, &index, &environment(&inv), &p);
        let storage_of_action = |kind: ActionKind, title: u64| {
            result
                .actions
                .iter()
                .find(|a| a.kind == kind && a.title_id.as_deref() == Some(&hex_id(title)))
                .unwrap_or_else(|| panic!("no {kind:?} action for {title:x}"))
                .storage
        };
        assert_eq!(
            storage_of_action(ActionKind::Update, PATCH),
            Some(StorageChoice::Sd)
        );
        assert_eq!(
            storage_of_action(ActionKind::AddDlc, DLC1 + 1),
            Some(StorageChoice::Sd)
        );
        // An extra with no entry of its own follows the base.
        assert_eq!(
            storage_of_action(ActionKind::AddDlc, DLC1),
            Some(StorageChoice::Nand)
        );
    }

    #[test]
    fn refused_and_oversized_actions_are_blocked_not_queued() {
        let (index, view) = library();
        let fresh = Inventory::default();
        let mut p = policy();
        p.include_installs = true;
        p.storage = StoragePolicy::Nand;
        let mut env = environment(&fresh);
        env.free_nand = Some(10);
        let result = plan(&view, &index, &env, &p);
        assert!(result.queue.is_empty());
        assert!(!result.blocked.is_empty());
        let verdict = result.blocked[0].verdict.as_ref().unwrap();
        assert!(!verdict.installable && !verdict.refusals.is_empty());
        // A compressed package is planned like a plain one by default (the installer streams it) and
        // blocked only when compressed sources are switched off.
        let mut compressed = pkg(
            "/lib/c.nsz",
            "main",
            50,
            vec![titled(BASE, 0, "application", 0x80, BASE)],
        );
        compressed.compressed = true;
        let index = index_of(vec![compressed]);
        let view = aggregate(&index, &BTreeMap::new());
        assert!(PlanPolicy::default().compressed_supported);
        let mut plain_only = p.clone();
        plain_only.compressed_supported = false;
        let result = plan(&view, &index, &environment(&fresh), &plain_only);
        assert!(
            result.blocked[0]
                .verdict
                .as_ref()
                .unwrap()
                .refusals
                .iter()
                .any(|r| r.contains("compressed"))
        );
        let mut p = policy();
        p.include_installs = true;
        assert_eq!(plan(&view, &index, &environment(&fresh), &p).queue.len(), 1);
    }

    #[test]
    fn installed_games_without_packages_and_unfilled_version_hints_are_reported() {
        let (index, view) = library();
        let other = 0x0100_0000_0000_2000u64;
        let inv = Inventory {
            apps: vec![
                app_with(
                    other,
                    vec![record(other, "application", 0, "built-in user")],
                    None,
                    None,
                ),
                // Installed, no update, the console's records mention v300000, the library has less.
                app_with(
                    BASE,
                    vec![record(BASE, "application", 0, "built-in user")],
                    Some(300000),
                    Some(300000),
                ),
            ],
            ..Inventory::default()
        };
        let result = plan(&view, &index, &environment(&inv), &policy());
        let not_in_lib = result
            .actions
            .iter()
            .find(|a| a.kind == ActionKind::InstalledNotInLibrary)
            .unwrap();
        assert_eq!(not_in_lib.application_id, hex_id(other));
        let outdated = result
            .actions
            .iter()
            .find(|a| a.kind == ActionKind::OutdatedButNoSource)
            .unwrap();
        assert_eq!(outdated.to_version, Some(300000));
        assert!(!outdated.selected);
        // The base installed without an update still gets the library's best update.
        let update = result
            .actions
            .iter()
            .find(|a| a.kind == ActionKind::Update)
            .unwrap();
        assert_eq!(
            (update.from_version, update.to_version),
            (None, Some(131072))
        );
    }

    #[test]
    fn an_xci_with_several_titles_becomes_one_step_that_says_it_installs_everything() {
        let xci = pkg(
            "/lib/all.nsp",
            "main",
            9000,
            vec![
                titled(BASE, 0, "application", 0x80, BASE),
                titled(PATCH, 65536, "patch", 0x81, BASE),
                titled(DLC1, 0, "add-on", 0x82, BASE),
                titled(DLC1 + 1, 0, "add-on", 0x82, BASE),
            ],
        );
        let index = index_of(vec![xci]);
        let view = aggregate(&index, &BTreeMap::new());
        let inv = Inventory::default();
        let mut p = policy();
        p.only.insert(BASE);
        p.include_dlc = true;
        let result = plan(&view, &index, &environment(&inv), &p);
        assert_eq!(result.queue.len(), 1, "{:?}", result.queue);
        assert_eq!(result.queue[0].title_ids.len(), 4);
        assert!(!result.queue[0].installs_whole_package);
        // Wanting only the base (the update is selected by default) flags that the installer
        // installs everything the file holds.
        let mut p = policy();
        p.only.insert(BASE);
        let result = plan(&view, &index, &environment(&inv), &p);
        assert_eq!(result.queue.len(), 1, "{:?}", result.queue);
        assert_eq!(result.queue[0].title_ids, vec![hex_id(BASE), hex_id(PATCH)]);
        assert!(result.queue[0].installs_whole_package);
    }

    #[test]
    fn indexed_packages_round_trip_through_the_report_for_the_planner() {
        let package = pkg(
            "/lib/x.nsp",
            "main",
            1234,
            vec![
                titled(BASE, 0, "application", 0x80, BASE),
                titled(DLC1, 0, "add-on", 0x82, BASE),
            ],
        );
        let ids: BTreeSet<String> = [hex_id(DLC1)].into();
        let report = report_for(&package, &ids, Some((0, 0)));
        assert_eq!(report.metas.len(), 1);
        assert_eq!(report.metas[0].meta_type_name, "AddOnContent");
        assert_eq!(report.tickets.len(), 1, "only the wanted title's ticket");
        assert_eq!(report.size_bytes, 1234);
        let json = serde_json::to_string(&package).unwrap();
        let back: IndexedPackage = serde_json::from_str(&json).unwrap();
        assert_eq!(back, package);
    }

    #[test]
    fn an_application_id_without_a_related_id_is_derived_from_the_title_id_layout() {
        let mut meta = MetaInfo {
            meta_nca: "x.cnmt.nca".into(),
            title_id: hex_id(PATCH),
            version: 1,
            meta_type: 0x81,
            meta_type_name: "Patch",
            attributes: 0,
            related_id: None,
            required_system_version: None,
            required_application_version: None,
            extended_header_len: 0,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: vec![],
        };
        assert_eq!(application_of(&meta), (hex_id(BASE), false));
        meta.title_id = hex_id(DLC1);
        meta.meta_type = 0x82;
        assert_eq!(application_of(&meta), (hex_id(BASE), false));
        meta.related_id = Some("0100aaaaaaaaa000".into());
        assert_eq!(application_of(&meta), ("0100aaaaaaaaa000".into(), true));
    }

    #[test]
    fn a_scan_streams_found_counts_and_discoveries_and_reads_each_games_names_once() {
        let dir = temp_dir("stream");
        std::fs::write(dir.join("a.nsp"), nsp(BASE, 0, 0x80, BASE, 0x10)).unwrap();
        std::fs::write(dir.join("b.nsp"), nsp(PATCH, 65536, 0x81, BASE, 0x20)).unwrap();
        std::fs::write(dir.join("c.nsp"), nsp(DLC1, 0, 0x82, BASE, 0x30)).unwrap();
        let index_path = dir.join("index.json");
        let events: std::cell::RefCell<Vec<ScanProgress>> = std::cell::RefCell::new(Vec::new());
        let progress = |p: &ScanProgress| events.borrow_mut().push(p.clone());
        let config = config_for(&dir);
        let run = |progress: &dyn Fn(&ScanProgress)| {
            scan_with(
                &config,
                &index_path,
                &test_keys(),
                &ScanOptions {
                    flush_every: 1,
                    ..ScanOptions::default()
                },
                &ScanControl {
                    cancel: None,
                    progress: Some(progress),
                },
                Some(&NameReading { icons: None }),
            )
            .unwrap()
        };
        let (index, report) = run(&progress);
        let events = events.into_inner();
        let last = events.last().unwrap();
        assert_eq!(last.phase, ScanPhase::Done);
        assert_eq!(
            last.found,
            ScanFound {
                games: 1,
                updates: 1,
                extras: 1,
                damaged: 0
            }
        );
        // Counts only grow, every discovery arrives once, and no event names a path.
        let mut previous = ScanFound::default();
        let mut seen = std::collections::BTreeSet::new();
        for event in &events {
            assert!(event.found.games >= previous.games && event.found.extras >= previous.extras);
            previous = event.found;
            for d in &event.discovered {
                assert!(seen.insert(d.id.clone()), "{} arrived twice", d.id);
            }
            assert!(
                event.name.as_deref().is_none_or(|n| !n.contains('/')),
                "a short name, never a path: {:?}",
                event.name
            );
        }
        let kinds: std::collections::BTreeSet<&str> = events
            .iter()
            .flat_map(|e| e.discovered.iter().map(|d| d.kind))
            .collect();
        assert_eq!(
            kinds,
            std::collections::BTreeSet::from(["game", "update", "extra"])
        );
        assert_eq!(
            report.names_read, 2,
            "the base and the update carry Control content"
        );
        assert_eq!(index.controls.len(), 2);
        assert!(index.controls.values().all(|c| c.error.is_none()));
        assert!(
            index
                .packages
                .values()
                .all(|p| index.controls_of(p).is_some() || p.titles[0].meta_type == 0x82)
        );
        // A second pass reads nothing again.
        let (_, again) = run(&|_| {});
        assert_eq!((again.reused, again.inspected, again.names_read), (3, 0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_without_a_purpose_is_a_games_folder_and_other_purposes_are_not_scanned() {
        let json = r#"{"version":1,"sources":[{"label":"a","path":"/x"},{"label":"b","path":"/y","purpose":"firmware"}]}"#;
        let config: LibraryConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.sources[0].purpose, "games");
        config.validate().unwrap();
        assert!(config.sources[0].scans_games() && !config.sources[1].scans_games());
        let mut bad = config.clone();
        bad.sources[1].purpose = "movies".into();
        assert!(bad.validate().is_err());
        let dir = temp_dir("purposes");
        std::fs::create_dir_all(dir.join("games")).unwrap();
        std::fs::create_dir_all(dir.join("fw")).unwrap();
        std::fs::write(dir.join("games/a.nsp"), nsp(BASE, 0, 0x80, BASE, 0x10)).unwrap();
        std::fs::write(dir.join("fw/b.nsp"), nsp(PATCH, 65536, 0x81, BASE, 0x20)).unwrap();
        let config = LibraryConfig {
            version: 1,
            sources: vec![
                LibrarySource {
                    purpose: "games".into(),
                    ..LibraryConfig::from_roots(&[dir.join("games")]).sources[0].clone()
                },
                LibrarySource {
                    label: "fw".into(),
                    purpose: "firmware".into(),
                    ..LibraryConfig::from_roots(&[dir.join("fw")]).sources[0].clone()
                },
            ],
        };
        let (found, statuses) = walk_sources(&config);
        assert_eq!(found.len(), 1);
        assert_eq!(statuses.len(), 1, "a firmware folder is not a games folder");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
