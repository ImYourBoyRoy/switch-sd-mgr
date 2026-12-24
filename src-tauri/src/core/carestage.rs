// ./src-tauri/src/core/carestage.rs
//! Sources and staging for "make this card current": download, prove, unpack and list the exact files, writing nothing to any card.
//! Operational Notes: phase 3 of docs/DESIGN_SD_CARE.md (7.1 "Build"). Downloads go through the approved-host downloader (HTTPS, a fixed host
//! list) behind the `Sources` trait, so tests use a fake and never touch the network. Every download is proven before it is used
//! ("byte exact or refuse"): the size the host reported, the SHA-256 the host published (GitHub's `digest`), or, for a Homebrew App
//! Store package, the catalogue's MD5 (the only checksum it publishes); a download with no published checksum is refused unless the person
//! asked for it (`allow_unproven`) and every zip's entries are read to the end so a damaged or truncated archive is caught. Proven downloads
//! are kept (by checksum) in the downloads folder and reused. Unpacking uses the existing safe archive code (every entry name is checked
//! before the first write: no `..`, no absolute or drive paths, no links, never console data) into a work folder of the staging area;
//! the result is the exact list of files with their final hashes (`StageManifest`), including the card's own record (`installed.json`).
//! The card is only READ here (the old bytes of each file, the install record, a Hekate payload's own version block).
use super::archive::ArchiveHandler;
use super::cardfacts;
use super::cardrecord::{self, InstalledRecord, Origin, RecordFile, RecordItem};
use super::carefirmware;
use super::careremove::{self, StageRemoval};
use super::caretidy;
use super::carewrite::{self, Blob, CardIdentity, CareDirs, Op, StageDir, StageManifest};
use super::catalog;
use super::downloader::{Asset, Downloader};
use super::fwverdict::Hos;
use super::nro_scanner;
use super::utils;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------------------------
// What a download must prove

/// What proves a download is the file the host meant to give.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proof {
    /// The SHA-256 the host published (GitHub's `digest`).
    Sha256 { value: String },
    /// The Homebrew App Store catalogue's MD5 (the only checksum the store publishes).
    Md5 { value: String },
    /// Nothing published: only the size and the archive's own checks can be done.
    None,
}

impl Proof {
    pub fn word(&self) -> &'static str {
        match self {
            Proof::Sha256 { .. } => "sha256",
            Proof::Md5 { .. } => "md5",
            Proof::None => "none",
        }
    }
}

/// One file to download.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadSpec {
    /// The file's own name (no folders).
    pub name: String,
    pub url: String,
    /// The size the host reported and the download must have exactly (None: not enforced).
    pub bytes: Option<u64>,
    /// A size to show before the download (it is not enforced).
    #[serde(default)]
    pub size_hint: Option<u64>,
    pub proof: Proof,
}

impl DownloadSpec {
    /// The host name of the address, for the plan ("from github.com").
    pub fn host(&self) -> String {
        url::Url::parse(&self.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// The size to show.
    pub fn shown_bytes(&self) -> Option<u64> {
        self.bytes.or(self.size_hint)
    }
}

/// One thing the plan will fetch and put on the card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageItem {
    pub id: String,
    pub name: String,
    /// `startup` (Atmosphere, Hekate) or `app`.
    pub kind: String,
    /// `update` or `install`.
    pub action: String,
    pub from: Option<String>,
    pub to: String,
    pub origin: Origin,
    pub main: DownloadSpec,
    #[serde(default)]
    pub extras: Vec<DownloadSpec>,
    /// Release files to leave out (glob patterns, matched in lower case).
    #[serde(default)]
    pub blacklist: Vec<String>,
    /// For a single-file download: the folder below the card root (None: chosen by the file's extension).
    #[serde(default)]
    pub install_dir: Option<String>,
    /// Firmware only: the person approved emptying the card's `firmware/` folder first (every file in it is saved, then removed).
    #[serde(default)]
    pub replace_folder: bool,
    /// Firmware only: `emummc` (installed into the card's emuMMC offline; nothing goes in the card's files) or empty (the `firmware/` folder).
    #[serde(default)]
    pub route: String,
    /// The card's version is PROVEN older than this one (a start-up item the status calls behind, even when the payload Hekate starts from is current):
    /// a program file that differs is replaced.
    #[serde(default)]
    pub proven_older: bool,
    /// The person asked for exactly this version where the order of the two versions cannot be proven (or the installed one cannot be read):
    /// program files that differ are replaced, the person's settings still never are.
    #[serde(default)]
    pub force: bool,
    /// The card's version came from a trusted source (`trusted_version_source`): with a proven older version a boot file of this app that
    /// differs is replaced too (the person still sees the plan first, every replaced file is saved and Undo puts it back).
    #[serde(default)]
    pub trusted_version: bool,
    /// Files the card has byte for byte as an OLDER remembered version of this same app shipped them (by lower case path, the card's checksum):
    /// each counts like a file the install record proves untouched, so the newest package's copy replaces it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub proven_files: BTreeMap<String, String>,
    /// The app's old program file is replaced by the package's own (see `StageMove`). A move installs the package's files at the new places
    /// like a fresh install (the card has none of them) and removes the old program file after they are written.
    #[serde(default)]
    pub moves: Vec<StageMove>,
}

/// A layout move: the newest package puts an app's files somewhere else than where the card has the app (an older release kept the program
/// loose in `switch/`, the newer one keeps it in its own folder). The plan proves the old program file is this app (see
/// `carecontent::plan_move`), the build removes exactly that one file after the new files are written, and the undo puts it back.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageMove {
    /// The old program file, in the card's own spelling.
    pub from: String,
    /// The package's program file that replaces it.
    pub to: String,
    /// How the old file was proven to be this app: `record` (the install record names it with its checksum), `nacp` (the name inside the
    /// file matches the new version's) or `chosen` (nothing could prove it, and the person chose to use the newest build, so the files this app
    /// knows belong to the app are replaced: they are saved first and Undo puts them back).
    pub proof: String,
    /// The proof in plain words.
    pub why: String,
    /// The old file's SHA-256 and size when the plan was made: the build refuses a card whose file is different.
    pub old_sha256: String,
    pub old_size: u64,
}

/// The name and author inside an NRO or overlay (its NACP), the proof that two program files are one app.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NroIdentity {
    pub title: Option<String>,
    pub author: Option<String>,
}

/// A Home Menu theme the plan switches off.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThemeStep {
    pub title_id: String,
    pub name: Option<String>,
    /// The theme folder's listing hash when the plan was made.
    pub tree: String,
}

// ---------------------------------------------------------------------------------------------
// Where downloads come from

/// Why a source could not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    /// `not_looked_up` (nothing cached and the network was not asked), `network`, `not_found`.
    pub code: &'static str,
    pub message: String,
}

/// A request for the latest release of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseQuery {
    pub repo: String,
    pub alt_repo: Option<String>,
    /// `github_release` or `codeberg_release`.
    pub kind: String,
    pub alt_kind: Option<String>,
    pub prerelease: bool,
}

/// The latest release of a repository: its tag and downloadable files.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub published: Option<String>,
    /// The repository the release came from (the primary or its alternate).
    pub repo: String,
    pub assets: Vec<Asset>,
    /// The answer is an earlier one (the network was not asked, or could not be reached).
    #[serde(default)]
    pub from_cache: bool,
}

/// Where releases and files come from. The real one is [`NetSources`]; tests use a fake.
pub trait Sources {
    fn release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo, SourceError>;
    /// Downloads `spec` to `dest` (replacing it); `on_bytes` is told how many bytes have arrived.
    fn download(
        &self,
        spec: &DownloadSpec,
        dest: &Path,
        on_bytes: &mut dyn FnMut(u64),
    ) -> Result<(), SourceError>;
    /// Whether a file that is not in the downloads folder yet may be fetched (the real source: only when the person asked to look online).
    fn can_download(&self) -> bool {
        true
    }
}

/// The release answers kept between runs, so a plan can be made again without the network.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ReleaseCache {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    repos: BTreeMap<String, ReleaseInfo>,
}

impl ReleaseCache {
    fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Self>(&t).ok())
            .filter(|c| c.version == 1)
            .unwrap_or(Self {
                version: 1,
                repos: BTreeMap::new(),
            })
    }

    fn save(&self, path: &Path) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = utils::atomic_write(path, text.as_bytes());
        }
    }
}

/// The real source: the approved-host downloader on a small runtime of its own.
pub struct NetSources {
    downloader: Downloader,
    runtime: Option<tokio::runtime::Runtime>,
    cache_path: PathBuf,
    /// Ask GitHub (and Codeberg) for the latest release; without it only the cache is read.
    refresh: bool,
    /// A file that is not in the downloads folder yet may be fetched (through the approved-host downloader).
    downloads: bool,
}

impl NetSources {
    pub fn new(cache_path: PathBuf, refresh: bool) -> Result<Self, String> {
        let agent = format!("Switch-SD-Manager/{}", env!("CARGO_PKG_VERSION"));
        let downloader = Downloader::new(Some(&agent)).map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            downloader,
            runtime: Some(runtime),
            cache_path,
            refresh,
            downloads: refresh,
        })
    }

    /// Whether files not yet on this computer may be downloaded (the plan's addresses and proofs decide what is accepted). The build
    /// allows it unless the person asked for `offline`; looking at the newest releases stays a separate say-so (`refresh`).
    pub fn allow_downloads(mut self, on: bool) -> Self {
        self.downloads = on;
        self
    }
}

impl Drop for NetSources {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Sources for NetSources {
    fn can_download(&self) -> bool {
        self.downloads
    }

    fn release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo, SourceError> {
        let key = query.repo.to_ascii_lowercase();
        let mut cache = ReleaseCache::load(&self.cache_path);
        if self.refresh {
            let runtime = self.runtime.as_ref().expect("the runtime lives until drop");
            let fetched = std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        runtime.block_on(self.downloader.get_release_metadata(
                            &query.repo,
                            query.alt_repo.as_deref(),
                            &query.kind,
                            query.alt_kind.as_deref(),
                            query.prerelease,
                        ))
                    })
                    .join()
                    .expect("the request thread did not panic")
            });
            match fetched {
                Ok(meta) => {
                    let info = ReleaseInfo {
                        tag: meta.tag_name,
                        published: meta.published_at.map(crate::core::clock::rfc3339),
                        repo: meta.repo.unwrap_or_else(|| query.repo.clone()),
                        assets: meta.assets,
                        from_cache: false,
                    };
                    cache.repos.insert(key, info.clone());
                    cache.save(&self.cache_path);
                    return Ok(info);
                }
                Err(error) => {
                    if let Some(old) = cache.repos.get(&key) {
                        let mut old = old.clone();
                        old.from_cache = true;
                        return Ok(old);
                    }
                    return Err(SourceError {
                        code: "network",
                        message: format!(
                            "The latest release of {} could not be fetched: {error}",
                            query.repo
                        ),
                    });
                }
            }
        }
        cache
            .repos
            .get(&key)
            .cloned()
            .map(|mut info| {
                info.from_cache = true;
                info
            })
            .ok_or(SourceError {
                code: "not_looked_up",
                message: format!(
                    "The download for {} has not been looked up yet, and the network was not asked.",
                    query.repo
                ),
            })
    }

    fn download(
        &self,
        spec: &DownloadSpec,
        dest: &Path,
        on_bytes: &mut dyn FnMut(u64),
    ) -> Result<(), SourceError> {
        let runtime = self.runtime.as_ref().expect("the runtime lives until drop");
        let file_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let partial_prefix = format!(".{file_name}.part-");
        let result = std::thread::scope(|scope| {
            let handle =
                scope.spawn(|| runtime.block_on(self.downloader.download_file(&spec.url, dest)));
            while !handle.is_finished() {
                // The downloader writes `.<name>.part-<n>` and renames it when complete: its size is the progress.
                if let Some(parent) = dest.parent()
                    && let Ok(entries) = fs::read_dir(parent)
                {
                    let got = entries
                        .filter_map(Result::ok)
                        .filter(|e| e.file_name().to_string_lossy().starts_with(&partial_prefix))
                        .filter_map(|e| e.metadata().ok())
                        .map(|m| m.len())
                        .max();
                    if let Some(bytes) = got {
                        on_bytes(bytes);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            handle.join().expect("the download thread did not panic")
        });
        match result {
            Ok(_) => {
                on_bytes(fs::metadata(dest).map_or(0, |m| m.len()));
                Ok(())
            }
            Err(error) => Err(SourceError {
                code: "network",
                message: format!("{} could not be downloaded: {error}", spec.name),
            }),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Proving a download

/// Why staging stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageError {
    pub code: &'static str,
    /// The thing it was about (an app's id).
    pub item: Option<String>,
    pub message: String,
}

fn stage_error(code: &'static str, item: Option<&str>, message: impl Into<String>) -> StageError {
    StageError {
        code,
        item: item.map(str::to_string),
        message: message.into(),
    }
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// The MD5 of a file as lower-case hex.
fn md5_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut context = md5::Context::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        context.consume(&buffer[..read]);
    }
    Ok(format!("{:x}", context.finalize()))
}

/// Reads every entry of a zip to its end (which checks each entry's CRC) and returns how many files it holds.
pub fn check_zip(path: &Path) -> Result<usize, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("it is not a complete zip file ({e})"))?;
    let mut files = 0usize;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("an entry cannot be opened ({e})"))?;
        if entry.is_dir() {
            continue;
        }
        io::copy(&mut entry, &mut io::sink()).map_err(|e| format!("an entry is damaged ({e})"))?;
        files += 1;
    }
    Ok(files)
}

/// The names of every entry of a zip (read from the central directory, nothing is unpacked).
fn zip_entry_names(path: &Path) -> Vec<String> {
    let Some(mut archive) = File::open(path)
        .ok()
        .and_then(|file| zip::ZipArchive::new(file).ok())
    else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for index in 0..archive.len() {
        if let Ok(entry) = archive.by_index(index) {
            names.push(utils::entry_name(&entry));
        }
    }
    names
}

/// The text of one top-level entry of a zip (None when it is not there or is not text).
fn zip_entry_text(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut entry = archive.by_name(name).ok()?;
    if entry.size() > 1024 * 1024 {
        return None;
    }
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// A download that has been proven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proven {
    pub path: PathBuf,
    pub blob: Blob,
    /// It was in the downloads folder already.
    pub reused: bool,
}

fn check_download(
    spec: &DownloadSpec,
    path: &Path,
    item: &str,
    allow_unproven: bool,
) -> Result<Blob, StageError> {
    let blob = carewrite::sha256_file(path).map_err(|e| {
        stage_error(
            "unreadable",
            Some(item),
            format!("{} could not be read: {e}", spec.name),
        )
    })?;
    if let Some(expected) = spec.bytes
        && expected != blob.size
    {
        return Err(stage_error(
            "size_mismatch",
            Some(item),
            format!(
                "{} is {} bytes, but the host said {expected}. The download was thrown away.",
                spec.name, blob.size
            ),
        ));
    }
    match &spec.proof {
        Proof::Sha256 { value } => {
            if !value.eq_ignore_ascii_case(&blob.sha256) {
                return Err(stage_error(
                    "checksum_mismatch",
                    Some(item),
                    format!(
                        "{} does not match the checksum the host published (SHA-256). The download was thrown away.",
                        spec.name
                    ),
                ));
            }
        }
        Proof::Md5 { value } => {
            let got =
                md5_file(path).map_err(|e| stage_error("unreadable", Some(item), e.to_string()))?;
            if !value.eq_ignore_ascii_case(&got) {
                return Err(stage_error(
                    "checksum_mismatch",
                    Some(item),
                    format!(
                        "{} does not match the checksum the store published (MD5). The download was thrown away.",
                        spec.name
                    ),
                ));
            }
        }
        Proof::None => {
            if !allow_unproven {
                return Err(stage_error(
                    "unproven",
                    Some(item),
                    format!(
                        "{} has no published checksum, so it cannot be proven to be the real file.",
                        spec.name
                    ),
                ));
            }
        }
    }
    if spec.name.to_ascii_lowercase().ends_with(".zip") {
        check_zip(path).map_err(|why| {
            stage_error(
                "archive_damaged",
                Some(item),
                format!(
                    "{} is damaged: {why}. The download was thrown away.",
                    spec.name
                ),
            )
        })?;
    }
    Ok(blob)
}

fn cache_key(spec: &DownloadSpec) -> Result<String, StageError> {
    match &spec.proof {
        Proof::Sha256 { value } if is_hex(value, 64) => {
            Ok(value.to_ascii_lowercase()[..24].to_string())
        }
        Proof::Md5 { value } if is_hex(value, 32) => {
            Ok(format!("md5-{}", value.to_ascii_lowercase()))
        }
        Proof::None => Ok(format!(
            "none-{}",
            &carewrite::sha256_bytes(spec.url.as_bytes())[..24]
        )),
        _ => Err(stage_error(
            "bad_checksum",
            None,
            format!(
                "The checksum the host gave for {} is not a checksum, so it was not trusted.",
                spec.name
            ),
        )),
    }
}

/// Fetches `spec` (or reuses the proven copy in the downloads folder) and proves it.
pub fn fetch_verified(
    sources: &dyn Sources,
    spec: &DownloadSpec,
    downloads_root: &Path,
    item: &str,
    allow_unproven: bool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Proven, StageError> {
    let name = utils::safe_file_name(&spec.name).map_err(|e| {
        stage_error(
            "bad_name",
            Some(item),
            format!("{} is not a safe file name: {e}", spec.name),
        )
    })?;
    let dir = downloads_root.join(cache_key(spec).map_err(|mut e| {
        e.item = Some(item.to_string());
        e
    })?);
    let path = dir.join(&name);
    if path.is_file() {
        if let Ok(blob) = check_download(spec, &path, item, allow_unproven) {
            return Ok(Proven {
                path,
                blob,
                reused: true,
            });
        }
        // A damaged or stale copy in the folder is not trusted: fetch it again.
        let _ = fs::remove_file(&path);
    }
    fs::create_dir_all(&dir).map_err(|e| {
        stage_error(
            "io",
            Some(item),
            format!("The downloads folder could not be made: {e}"),
        )
    })?;
    if !sources.can_download() {
        return Err(stage_error(
            "not_downloaded",
            Some(item),
            format!(
                "{} is not on this computer yet, and the network was not asked.",
                spec.name
            ),
        ));
    }
    sources.download(spec, &path, on_bytes).map_err(|e| {
        let _ = fs::remove_file(&path);
        stage_error(e.code, Some(item), e.message)
    })?;
    match check_download(spec, &path, item, allow_unproven) {
        Ok(blob) => Ok(Proven {
            path,
            blob,
            reused: false,
        }),
        Err(error) => {
            let _ = fs::remove_file(&path);
            Err(error)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Rules for what lands where

const VALID_TOPS: [&str; 6] = [
    "switch",
    "atmosphere",
    "bootloader",
    "config",
    ".overlays",
    "SaltySD",
];
const ROOT_EXTS: [&str; 4] = [".nro", ".ovl", ".bin", ".kip"];
const SKIP_STEMS: [&str; 2] = ["readme", "license"];
const GLOBAL_BLACKLIST: [&str; 8] = [
    "version.txt",
    "Debug_files.zip",
    "Debug.zip",
    "*.elf",
    "*.nsp",
    "*.debug",
    "*.pdb",
    "*8GB.bin",
];

/// The same archive rules the shipped `configs/config.json` carries (what a release may put at the card's top level).
fn archive_handler() -> ArchiveHandler {
    let strings = |list: &[&str]| list.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    ArchiveHandler::new(
        strings(&VALID_TOPS),
        strings(&GLOBAL_BLACKLIST),
        strings(&ROOT_EXTS),
        strings(&SKIP_STEMS),
    )
}

/// The folder a loose file goes to (the shipped `smart_paths`), when the release gives a single file and not a zip.
fn single_file_dir(name: &str, install_dir: Option<&str>) -> Result<String, String> {
    if let Some(dir) = install_dir {
        let dir = dir.replace('\\', "/");
        let dir = dir.trim_matches('/');
        let dir = dir
            .strip_prefix("sd/")
            .or_else(|| (dir == "sd").then_some(""))
            .unwrap_or(dir);
        if !dir.is_empty() {
            utils::safe_relative_path(dir).map_err(|e| e.to_string())?;
        }
        return Ok(dir.to_string());
    }
    let lower = name.to_ascii_lowercase();
    let dir = if lower.ends_with(".nro") {
        "switch"
    } else if lower.ends_with(".ovl") {
        "switch/.overlays"
    } else if lower.ends_with(".bin") {
        "bootloader/payloads"
    } else if lower.ends_with(".kip") {
        "atmosphere/kips"
    } else {
        return Err(format!(
            "{name} is not a kind of file this app knows where to put"
        ));
    };
    Ok(dir.to_string())
}

/// Where an app's boot payload goes: a loose `.bin` at the top of an app's archive (`TegraExplorer.bin`, `Lockpick_RCM.bin`) is a payload for the
/// Hekate boot menu, so it is put in `bootloader/payloads/` (where the card's own payloads are, and where a loose `.bin` release already goes), not
/// at the card's top level. None for any other path. Atmosphere and Hekate themselves are not apps: their archives keep their own layout.
pub fn app_payload_home(rel: &str) -> Option<String> {
    (!rel.contains('/') && rel.to_ascii_lowercase().ends_with(".bin"))
        .then(|| format!("bootloader/payloads/{rel}"))
}

/// Whether an archive is a payload package: its files hold no program of their own (an app, an overlay, a module or a content file). A package that
/// ships a `.bin` beside such a program keeps its layout, because the `.bin` is part of that program and not a payload for the boot menu.
pub fn is_payload_package<'a>(paths: impl IntoIterator<Item = &'a str>) -> bool {
    !paths.into_iter().any(|p| {
        let lower = p.to_ascii_lowercase();
        [".nro", ".ovl", ".nsp", ".kip", ".nso"]
            .iter()
            .any(|ext| lower.ends_with(ext))
    })
}

/// Moves the payloads at the top of an app's unpacked archive into `bootloader/payloads/` (see [`app_payload_home`]) when the archive is a payload
/// package (see [`is_payload_package`]); a payload whose place is already taken in the same archive stays where it is.
fn relocate_app_payloads(
    work: &Path,
    written: &mut [PathBuf],
    item: &str,
) -> Result<(), StageError> {
    let rels: Vec<String> = written.iter().filter_map(|f| rel_of(work, f)).collect();
    if !is_payload_package(rels.iter().map(String::as_str)) {
        return Ok(());
    }
    for file in written.iter_mut() {
        let Some(home) = rel_of(work, file).and_then(|rel| app_payload_home(&rel)) else {
            continue;
        };
        let target = work.join(&home);
        if target.exists() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| stage_error("io", Some(item), e.to_string()))?;
        }
        fs::rename(&*file, &target).map_err(|e| stage_error("io", Some(item), e.to_string()))?;
        *file = target;
    }
    Ok(())
}

/// Files the person's own settings live in: a release may ship a copy, an existing one is kept (never replaced).
fn user_owned(rel_lower: &str) -> bool {
    rel_lower == "bootloader/hekate_ipl.ini"
        || rel_lower.starts_with("bootloader/ini/")
        || rel_lower.starts_with("bootloader/res/")
        || rel_lower.starts_with("atmosphere/hosts/")
}

/// A file that holds the person's settings or a program's configuration: never replaced when it differs, unless the install record proves the
/// person never changed it (the card's bytes are exactly what was installed before).
pub fn is_config_like(rel_lower: &str) -> bool {
    rel_lower.starts_with("config/")
        || rel_lower.starts_with("atmosphere/config/")
        || [".ini", ".json", ".cfg", ".conf", ".txt"]
            .iter()
            .any(|ext| rel_lower.ends_with(ext))
}

/// What happens to one file of a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The card already has exactly these bytes.
    Same,
    /// The card's file differs and stays (the person's settings).
    Keep,
    /// The card's program file differs and nothing proves the card's copy is older (another build of the same thing, maybe newer): it stays.
    KeepBuild,
    /// The card has no such file and an update does not add it (a sample or optional file the person's card never had, or one they removed).
    Absent,
    /// The card has no such file: it is added.
    Create,
    /// The card's file differs and is replaced (a program file proven older, or settings the person never changed).
    Replace,
}

/// What is known about the package and the card around one file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    /// Atmosphere or Hekate themselves (their installed versions are proven by `package3` and the payload's own block).
    pub startup: bool,
    /// A trusted version of the same scheme proves the card's copy is older than the package.
    pub older_proven: bool,
    /// An update of something already on the card (not a fresh install).
    pub update: bool,
    /// The install record has an entry listing files for this item.
    pub record_has_item: bool,
    /// ... and this path is one of them.
    pub in_record: bool,
    /// The person asked for exactly this version (the order of the versions cannot be proven): a differing program file is replaced.
    pub forced: bool,
    /// The card's version came from something that can be trusted (see [`trusted_version_source`]): the record, the Homebrew App Store's
    /// records, the module's own `toolbox.json` or the package's files byte for byte, and not a file's own label or a title id. With a proven
    /// older version it lets a boot file of an ordinary app be replaced like any other program file.
    pub trusted_version: bool,
}

/// True when the version on the card was read from the card's own content: `toolbox` (the module's own `toolbox.json`) or `files` (every file
/// of one remembered package is on the card byte for byte). A record (this app's or the Homebrew App Store's) says what was installed, not what
/// the bytes are now: a program file the person changed afterwards still has the old version in the record, so it proves nothing about the
/// file (`record` and `libget` are therefore not trusted here; a file the record proves untouched is replaced by the record check instead).
/// A file's own label (`nro`), a title id and a file name prove nothing.
pub fn trusted_version_source(read_from: &str) -> bool {
    matches!(read_from, "toolbox" | "files")
}

/// Files whose replacement by another build can stop the console from starting: only Atmosphere and Hekate themselves replace them, with proven versions.
pub fn boot_critical(rel_lower: &str) -> bool {
    rel_lower.starts_with("atmosphere/contents/")
        || rel_lower.starts_with("bootloader/")
        || rel_lower.starts_with("sept/")
        || (rel_lower.starts_with("atmosphere/")
            && [".bin", ".kip"].iter().any(|e| rel_lower.ends_with(e)))
        || rel_lower == "atmosphere/package3"
        || (!rel_lower.contains('/') && rel_lower.ends_with(".bin"))
}

/// The version facts of one item: whether the card's version is proven older, and whether it is Atmosphere or Hekate.
pub fn facts_of(kind: &str, from: Option<&str>, to: &str, update: bool) -> Facts {
    Facts {
        startup: kind == "startup",
        older_proven: from
            .is_some_and(|f| catalog::compare_versions(f, to) == catalog::VersionOrder::Older),
        update,
        record_has_item: false,
        in_record: false,
        forced: false,
        trusted_version: false,
    }
}

/// The checksum that proves the card's copy of one file is a known older one: what the install record says this app put there, or (when the card
/// has exactly that) the bytes an older remembered version of the same app shipped (`StageItem::proven_files`, by lower case path).
pub fn proof_sha<'a>(
    recorded: Option<&'a str>,
    proven_files: &'a BTreeMap<String, String>,
    rel_lower: &str,
    card_sha: Option<&str>,
) -> Option<&'a str> {
    match (proven_files.get(rel_lower), card_sha) {
        (Some(proven), Some(card)) if proven.eq_ignore_ascii_case(card) => Some(proven.as_str()),
        _ => recorded,
    }
}

/// The one rule for a file of a package against the card: `mode` is `G` for what is written once and kept, `recorded_sha` is what the install
/// record says this app put there before. Safe by default: a file the card has that differs is replaced only when the record proves the card's
/// bytes are what this app installed (or the same bytes an older version of the same app shipped), or a proven older version says the card's is
/// older (and for boot files, only Atmosphere and Hekate themselves, or an app whose version came from a trusted source).
pub fn decide(
    rel_lower: &str,
    mode: &str,
    new_sha: &str,
    old_sha: Option<&str>,
    recorded_sha: Option<&str>,
    facts: &Facts,
) -> Decision {
    match old_sha {
        None => {
            // A fresh install adds everything; an update of Atmosphere or Hekate adds what the release introduced; any other update adds only
            // what the install record shows the package newly introduced (a file the record lists and the card lacks was removed by the person).
            if !facts.update || facts.startup || (facts.record_has_item && !facts.in_record) {
                Decision::Create
            } else {
                Decision::Absent
            }
        }
        Some(old) if old.eq_ignore_ascii_case(new_sha) => Decision::Same,
        Some(old) => {
            let untouched = recorded_sha.is_some_and(|r| r.eq_ignore_ascii_case(old));
            if mode == "G" {
                Decision::Keep
            } else if is_config_like(rel_lower) {
                if untouched {
                    Decision::Replace
                } else {
                    Decision::Keep
                }
            } else if untouched
                || facts.forced
                || (facts.older_proven
                    && (facts.startup || facts.trusted_version || !boot_critical(rel_lower)))
            {
                Decision::Replace
            } else {
                Decision::KeepBuild
            }
        }
    }
}

/// Never removed by a clean-up, whatever an old record says.
pub(crate) fn clean_up_protected(rel_lower: &str) -> bool {
    [
        "nintendo/",
        "emummc/",
        "atmosphere/config/",
        "config/",
        "bootloader/ini/",
        "bootloader/res/",
        "atmosphere/hosts/",
        "atmosphere/contents_quarantine/",
        "switch/switch-sd-mgr/",
        "backup/",
        "atmosphere/crash_reports/",
        "atmosphere/automatic_backups/",
    ]
    .iter()
    .any(|p| rel_lower.starts_with(p))
        || rel_lower == "bootloader/hekate_ipl.ini"
}

// ---------------------------------------------------------------------------------------------
// Building the stage

/// How far the build has got, for a progress line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// `download`, `prove` (a system update being checked and unpacked), `check`, `unpack` or `prepare`.
    pub stage: &'static str,
    /// The thing being worked on, in plain words (an app's name).
    pub item: Option<String>,
    pub done: u64,
    pub total: Option<u64>,
    /// Running counts: items finished, files listed.
    pub items_done: u64,
    pub files: u64,
}

/// One file of a package and what the card needs for it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ItemFile {
    /// Below the card root, in the card's own spelling.
    pub path: String,
    pub sha256: String,
    pub size: u64,
    /// `U` replaced on update, `G` written once and kept.
    pub mode: String,
    /// `create`, `replace`, `same`, `kept` or `remove`.
    pub action: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// What one item contributed.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ItemReport {
    pub id: String,
    pub name: String,
    pub files_new: usize,
    pub files_replaced: usize,
    pub files_same: usize,
    pub files_kept: usize,
    pub files_removed: usize,
    /// Empty folders a card tidy-up removes (`Op::RemoveDir`), after the files.
    #[serde(skip_serializing_if = "is_zero")]
    pub folders_removed: usize,
    pub bytes: u64,
    pub download_reused: bool,
    /// The real sizes of what was downloaded (the main file, then each extra), measured on this computer.
    pub download_sizes: Vec<u64>,
    pub notes: Vec<String>,
    /// Every file of the package with what the card needs for it (the exact net list of changes is the `create`, `replace` and `remove` ones).
    #[serde(skip_serializing)]
    pub files: Vec<ItemFile>,
    /// The name and author inside every `.nro` and `.ovl` of the package, by lower case path (the proof of a layout move).
    #[serde(skip_serializing)]
    pub identities: BTreeMap<String, NroIdentity>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct BuildReport {
    pub items: Vec<ItemReport>,
    pub themes: usize,
    pub files_total: usize,
    pub bytes_new: u64,
    pub bytes_needed: u64,
    pub notes: Vec<String>,
}

/// Everything the build needs besides the sources.
pub struct BuildInput<'a> {
    pub plan_hash: &'a str,
    pub card: &'a CardIdentity,
    /// The card's folder: READ only here.
    pub card_root: &'a Path,
    pub free_bytes: Option<u64>,
    pub items: &'a [StageItem],
    /// Apps taken off the card: every file is removed through the writer (saved first), and the app leaves the card's record.
    pub removals: &'a [StageRemoval],
    pub themes: &'a [ThemeStep],
    pub steps: Vec<serde_json::Value>,
    pub allow_unproven: bool,
    /// What the tool writes into the record's `tool` field.
    pub tool: &'a str,
    pub now: &'a str,
    /// Asked between items: true stops the build (nothing is left half done: the staging folder is only a work area).
    pub cancel: &'a dyn Fn() -> bool,
}

struct Candidate {
    item: usize,
    /// The path the release gave (its own spelling).
    rel: String,
    abs: PathBuf,
    mode: &'static str,
}

fn rel_of(base: &Path, file: &Path) -> Option<String> {
    file.strip_prefix(base)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

fn blob_of_file(path: &Path) -> Result<Blob, StageError> {
    carewrite::sha256_file(path).map_err(|e| {
        stage_error(
            "unreadable",
            None,
            format!("{} could not be read: {e}", path.display()),
        )
    })
}

/// Downloads, proves, unpacks and lists every item; returns the manifest (already written to `stage.json`) and a report.
/// Writes only below the staging folder and the downloads folder; the card is only read.
pub fn build_stage(
    input: &BuildInput<'_>,
    sources: &dyn Sources,
    dirs: &CareDirs,
    progress: &mut dyn FnMut(Event),
) -> Result<(StageManifest, BuildReport), StageError> {
    let stage = StageDir::new(dirs.stage_dir(input.plan_hash));
    let _ = fs::remove_dir_all(&stage.root);
    let work_root = stage.root.join("work");
    let files_root = stage.files_root();
    for dir in [&work_root, &files_root] {
        fs::create_dir_all(dir).map_err(|e| {
            stage_error(
                "io",
                None,
                format!("The staging folder could not be made: {e}"),
            )
        })?;
    }
    let total_items = input.items.len() as u64;
    let handler = archive_handler();
    let mut report = BuildReport::default();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut item_proofs: HashMap<usize, Blob> = HashMap::new();
    let mut manifest_modes: HashMap<String, &'static str> = HashMap::new();
    let mut files_listed = 0u64;
    // The firmware is proven, unpacked and decided by `carefirmware`, not by the package rules below.
    let mut system_ops: Vec<Op> = Vec::new();
    let mut system_placed: BTreeMap<usize, Vec<RecordFile>> = BTreeMap::new();

    // 1. Fetch, prove and unpack every item.
    for (index, item) in input.items.iter().enumerate() {
        // The id names a work folder: it must be one plain name, whatever a saved plan says.
        if utils::safe_file_name(&item.id).is_err() {
            return Err(stage_error(
                "bad_name",
                None,
                format!(
                    "\"{}\" is not a name this app can prepare files under.",
                    item.id
                ),
            ));
        }
        if (input.cancel)() {
            return Err(stage_error(
                "cancelled",
                None,
                "The preparation was stopped.",
            ));
        }
        let mut item_report = ItemReport {
            id: item.id.clone(),
            name: item.name.clone(),
            ..Default::default()
        };
        if item.kind == carefirmware::KIND {
            let built = carefirmware::build_item(
                item,
                index as u64,
                input.card_root,
                input.free_bytes,
                sources,
                dirs,
                &stage,
                input.cancel,
                progress,
            )?;
            let placement = built.placement;
            item_report.download_reused = built.reused;
            item_report.download_sizes.push(built.download_size);
            item_report.files_new = placement.created;
            item_report.files_replaced = placement.replaced;
            item_report.files_same = placement.same;
            item_report.files_removed = placement.removed;
            item_report.bytes = placement.bytes;
            item_report.files = placement.files;
            if !placement.left_alone.is_empty() {
                item_report.notes.push(format!(
                    "left alone in the firmware folder: {}",
                    placement.left_alone.join(", ")
                ));
            }
            files_listed += placement.record_files.len() as u64;
            item_proofs.insert(index, built.proof);
            system_ops.extend(placement.ops);
            system_placed.insert(index, placement.record_files);
            progress(Event {
                stage: "check",
                item: Some(item.name.clone()),
                done: index as u64 + 1,
                total: Some(total_items),
                items_done: index as u64 + 1,
                files: files_listed,
            });
            report.items.push(item_report);
            continue;
        }
        let say = |stage: &'static str,
                   done: u64,
                   total: Option<u64>,
                   files: u64,
                   progress: &mut dyn FnMut(Event)| {
            progress(Event {
                stage,
                item: Some(item.name.clone()),
                done,
                total,
                items_done: index as u64,
                files,
            })
        };
        say(
            "download",
            0,
            item.main.shown_bytes(),
            files_listed,
            progress,
        );
        let main = fetch_verified(
            sources,
            &item.main,
            &dirs.downloads_root,
            &item.id,
            input.allow_unproven,
            &mut |bytes| {
                say(
                    "download",
                    bytes,
                    item.main.shown_bytes(),
                    files_listed,
                    progress,
                )
            },
        )?;
        item_report.download_reused = main.reused;
        if matches!(item.main.proof, Proof::Md5 { .. }) {
            item_report.notes.push(format!(
                "{} is proven by the store's MD5 only (the store publishes no stronger checksum), plus the size and a full read of the archive.",
                item.main.name
            ));
        }
        item_report
            .download_sizes
            .push(fs::metadata(&main.path).map_or(0, |m| m.len()));
        let mut extra_paths: Vec<(PathBuf, String)> = Vec::new();
        for extra in &item.extras {
            let got = fetch_verified(
                sources,
                extra,
                &dirs.downloads_root,
                &item.id,
                input.allow_unproven,
                &mut |bytes| {
                    say(
                        "download",
                        bytes,
                        extra.shown_bytes(),
                        files_listed,
                        progress,
                    )
                },
            )?;
            item_report
                .download_sizes
                .push(fs::metadata(&got.path).map_or(0, |m| m.len()));
            extra_paths.push((got.path, extra.name.clone()));
        }
        say("unpack", 0, None, files_listed, progress);
        let work = work_root.join(&item.id);
        fs::create_dir_all(&work).map_err(|e| stage_error("io", Some(&item.id), e.to_string()))?;
        let work = work
            .canonicalize()
            .map_err(|e| stage_error("io", Some(&item.id), e.to_string()))?;
        let main_name = item.main.name.to_ascii_lowercase();
        let mut written: Vec<PathBuf> = Vec::new();
        if main_name.ends_with(".zip") {
            // A name FAT cannot hold is refused before anything is unpacked.
            for name in zip_entry_names(&main.path) {
                if let Some(part) = carewrite::name_too_long(&name) {
                    return Err(stage_error(
                        "name_too_long",
                        Some(&item.id),
                        format!(
                            "A file name in {} is too long for the card's file system (over 255 characters): {part}",
                            item.name
                        ),
                    ));
                }
            }
            written.extend(
                handler
                    .extract_zip(&main.path, &work, &item.blacklist)
                    .map_err(|e| {
                        stage_error(
                            "archive_refused",
                            Some(&item.id),
                            format!("{} was refused: {e}", item.main.name),
                        )
                    })?,
            );
            if item.kind != "startup" {
                relocate_app_payloads(&work, &mut written, &item.id)?;
            }
            if let Some(text) = zip_entry_text(&main.path, "manifest.install") {
                for file in cardrecord::parse_manifest_install(&text) {
                    manifest_modes.insert(
                        file.path.to_ascii_lowercase(),
                        if file.mode == "G" { "G" } else { "U" },
                    );
                }
            }
        } else {
            let dir = single_file_dir(&item.main.name, item.install_dir.as_deref())
                .map_err(|e| stage_error("unknown_file", Some(&item.id), e))?;
            let target = place_loose(&work, &dir, &item.main.name, &main.path)?;
            written.push(target);
        }
        for (path, name) in &extra_paths {
            let dir = single_file_dir(name, None)
                .map_err(|e| stage_error("unknown_file", Some(&item.id), e))?;
            written.push(place_loose(&work, &dir, name, path)?);
        }
        for file in written {
            let Some(rel) = rel_of(&work, &file) else {
                return Err(stage_error(
                    "outside",
                    Some(&item.id),
                    "A file came out of the archive outside its folder.",
                ));
            };
            candidates.push(Candidate {
                item: index,
                rel,
                abs: file,
                mode: "U",
            });
            files_listed += 1;
        }
        // Hekate's release also replaces the copy Atmosphere restarts into, when the person put Hekate there (it is Hekate's copy, so it
        // must agree with the rest of the set): the release's own payload goes to `atmosphere/reboot_payload.bin`. Any other payload there is
        // the person's choice and is never touched.
        if item.id == "hekate"
            && main_name.ends_with(".zip")
            && restart_payload_is_hekate(input.card_root)
        {
            let payload = candidates
                .iter()
                .rev()
                .find(|c| {
                    let lower = c.rel.to_ascii_lowercase();
                    c.item == index
                        && !lower.contains('/')
                        && lower.starts_with("hekate_ctcaer_")
                        && lower.ends_with(".bin")
                })
                .map(|c| c.abs.clone());
            if let Some(payload) = payload {
                let target = work.join(RESTART_PAYLOAD);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| stage_error("io", Some(&item.id), e.to_string()))?;
                }
                fs::copy(&payload, &target)
                    .map_err(|e| stage_error("io", Some(&item.id), e.to_string()))?;
                candidates.push(Candidate {
                    item: index,
                    rel: RESTART_PAYLOAD.to_string(),
                    abs: target,
                    mode: "U",
                });
                files_listed += 1;
            }
        }
        item_proofs.insert(index, main.blob.clone());
        progress(Event {
            stage: "check",
            item: Some(item.name.clone()),
            done: index as u64 + 1,
            total: Some(total_items),
            items_done: index as u64 + 1,
            files: files_listed,
        });
        report.items.push(item_report);
    }

    // 2. One winner per card path (a later item replaces an earlier one's copy), casing as the card has it.
    let mut winners: BTreeMap<String, Candidate> = BTreeMap::new();
    for candidate in candidates {
        winners.insert(candidate.rel.to_ascii_lowercase(), candidate);
    }
    let full = cardrecord::read_full_record(input.card_root);
    let mut ops: Vec<Op> = Vec::new();
    let mut new_paths_lower: BTreeSet<String> = BTreeSet::new();
    let mut placed: BTreeMap<usize, Vec<RecordFile>> = BTreeMap::new();
    // The firmware's operations come first (its removals, then its files), then the package files.
    ops.extend(system_ops);
    placed.extend(system_placed);
    for (lower, candidate) in winners {
        let item = &input.items[candidate.item];
        if let Some(part) = carewrite::name_too_long(&candidate.rel) {
            return Err(stage_error(
                "name_too_long",
                Some(&item.id),
                format!(
                    "A file name in {} is too long for the card's file system (over 255 characters): {part}",
                    item.name
                ),
            ));
        }
        let rel = match carewrite::resolve_existing(input.card_root, &candidate.rel) {
            carewrite::Resolved::Path(p) => p,
            carewrite::Resolved::Ambiguous(both) => {
                return Err(stage_error(
                    "name_clash",
                    Some(&item.id),
                    format!(
                        "The card has two entries that differ only by upper and lower case ({both}), so {} cannot be put in place safely.",
                        candidate.rel
                    ),
                ));
            }
        };
        let rel_lower = rel.to_ascii_lowercase();
        let new = blob_of_file(&candidate.abs)?;
        if rel_lower.ends_with(".nro") || rel_lower.ends_with(".ovl") {
            let info = nro_scanner::read_nro(&candidate.abs, false).unwrap_or_default();
            report.items[candidate.item].identities.insert(
                rel_lower.clone(),
                NroIdentity {
                    title: info.title,
                    author: info.author,
                },
            );
        }
        let old = carewrite::file_state(input.card_root, &rel)
            .map_err(|e| stage_error("card_unreadable", Some(&item.id), e))?;
        // Who keeps what: a mode from the store's own manifest, the person's settings files, a module the person switched off.
        let mode = if manifest_modes.get(&lower).copied() == Some("G") || user_owned(&rel_lower) {
            "G"
        } else {
            candidate.mode
        };
        if rel_lower.ends_with("/flags/boot2.flag")
            && let Some(dir) = rel_lower.strip_suffix("boot2.flag")
            && let carewrite::Resolved::Path(off) = carewrite::resolve_existing(
                input.card_root,
                &format!("{}boot2.flag.disabled", &rel[..dir.len()]),
            )
            && input.card_root.join(off).exists()
        {
            report.items[candidate.item]
                .notes
                .push(format!("kept off: {rel} (the module was switched off)"));
            report.items[candidate.item].files_kept += 1;
            new_paths_lower.insert(rel_lower);
            continue;
        }
        new_paths_lower.insert(rel_lower.clone());
        // What the install record says this app put there before (the proof the person never changed a settings file).
        let recorded_sha = full
            .record
            .as_ref()
            .and_then(|r| r.items.get(&item.id))
            .and_then(|e| e.files.iter().find(|f| f.path.eq_ignore_ascii_case(&rel)))
            .and_then(|f| f.sha256.clone());
        let mut facts = facts_of(
            &item.kind,
            item.from.as_deref(),
            &item.to,
            item.action == "update" && item.moves.is_empty(),
        );
        facts.older_proven |= item.proven_older;
        facts.forced = item.force;
        facts.trusted_version = item.trusted_version;
        if let Some(entry) = full.record.as_ref().and_then(|r| r.items.get(&item.id))
            && !entry.files.is_empty()
        {
            facts.record_has_item = true;
            facts.in_record = entry
                .files
                .iter()
                .any(|f| f.path.eq_ignore_ascii_case(&rel));
        }
        // The copy Atmosphere restarts into belongs to the person when it is Hekate's: Atmosphere's own update leaves it be.
        let decision = if rel_lower == RESTART_PAYLOAD
            && item.id != "hekate"
            && old.is_some()
            && restart_payload_is_hekate(input.card_root)
        {
            Decision::Keep
        } else {
            decide(
                &rel_lower,
                mode,
                &new.sha256,
                old.as_ref().map(|o| o.sha256.as_str()),
                proof_sha(
                    recorded_sha.as_deref(),
                    &item.proven_files,
                    &rel_lower,
                    old.as_ref().map(|o| o.sha256.as_str()),
                ),
                &facts,
            )
        };
        let entry = report
            .items
            .get_mut(candidate.item)
            .expect("one report per item");
        entry.files.push(ItemFile {
            path: rel.clone(),
            sha256: new.sha256.clone(),
            size: new.size,
            mode: mode.to_string(),
            action: match decision {
                Decision::Same => "same",
                Decision::Keep => "kept",
                Decision::KeepBuild => "kept_build",
                Decision::Absent => "absent",
                Decision::Create => "create",
                Decision::Replace => "replace",
            }
            .to_string(),
        });
        match decision {
            Decision::Same => {
                entry.files_same += 1;
                placed.entry(candidate.item).or_default().push(RecordFile {
                    path: rel,
                    sha256: Some(new.sha256),
                    mode: Some(mode.to_string()),
                });
                continue;
            }
            Decision::Keep => {
                entry.files_kept += 1;
                if mode != "G" {
                    entry.notes.push(format!(
                        "kept: {rel} (your settings; they differ from the package)"
                    ));
                }
                continue;
            }
            Decision::KeepBuild => {
                entry.files_kept += 1;
                entry.notes.push(format!(
                    "kept: {rel} (your card has a different build of it, and nothing proves it is older)"
                ));
                continue;
            }
            Decision::Absent => continue,
            Decision::Replace => entry.files_replaced += 1,
            Decision::Create => entry.files_new += 1,
        }
        entry.bytes += new.size;
        // Stage the file where `files/<card path>` says.
        let staged = stage
            .file_path(&rel)
            .map_err(|e| stage_error("outside", Some(&item.id), e))?;
        if let Some(parent) = staged.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| stage_error("io", Some(&item.id), e.to_string()))?;
        }
        fs::rename(&candidate.abs, &staged).map_err(|e| {
            stage_error(
                "io",
                Some(&item.id),
                format!("{rel} could not be staged: {e}"),
            )
        })?;
        placed.entry(candidate.item).or_default().push(RecordFile {
            path: rel.clone(),
            sha256: Some(new.sha256.clone()),
            mode: Some(mode.to_string()),
        });
        ops.push(Op::Put {
            path: rel.clone(),
            item: item.id.clone(),
            stage_file: rel,
            new,
            old,
            mode: mode.to_string(),
        });
    }

    // 3. Files the old version had and the new one does not: only those the install record proves, and an older Hekate payload.
    let mut claimed_by_others: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if let Some(record) = &full.record {
        for (id, entry) in &record.items {
            claimed_by_others
                .entry(id.clone())
                .or_default()
                .extend(entry.files.iter().map(|f| f.path.to_ascii_lowercase()));
        }
    }
    let mut removed_lower: BTreeSet<String> = BTreeSet::new();
    for (index, item) in input.items.iter().enumerate() {
        // The firmware replaces its own older files in `carefirmware::place`; the package rules never touch it.
        if item.kind == carefirmware::KIND {
            continue;
        }
        let entry = full.record.as_ref().and_then(|r| r.items.get(&item.id));
        if entry.is_some_and(|e| e.left_alone) {
            continue;
        }
        // A layout move: the one old program file the plan proved to be this app goes, after the new files are in place (they are put
        // above, and operations run in this order). Only that file: never a folder, a setting or a save.
        for mv in &item.moves {
            let lower = mv.from.to_ascii_lowercase();
            if new_paths_lower.contains(&lower)
                || clean_up_protected(&lower)
                || removed_lower.contains(&lower)
            {
                continue;
            }
            match carewrite::file_state(input.card_root, &mv.from) {
                Ok(Some(now)) if now.sha256.eq_ignore_ascii_case(&mv.old_sha256) => {
                    removed_lower.insert(lower);
                    report.items[index].files_removed += 1;
                    report.items[index].files.push(ItemFile {
                        path: mv.from.clone(),
                        sha256: now.sha256.clone(),
                        size: now.size,
                        mode: "U".to_string(),
                        action: "remove".to_string(),
                    });
                    report.items[index]
                        .notes
                        .push(format!("moved: {} is now {}", mv.from, mv.to));
                    ops.push(Op::Remove {
                        path: mv.from.clone(),
                        item: item.id.clone(),
                        old: now,
                        reason: format!(
                            "{} now lives at {} (the old program file, proved to be this app)",
                            item.name, mv.to
                        ),
                    });
                }
                _ => {
                    return Err(stage_error(
                        "card_changed",
                        Some(&item.id),
                        format!(
                            "{} is not the file it was when the plan was made, so {} is not moved. Nothing was changed.",
                            mv.from, item.name
                        ),
                    ));
                }
            }
        }
        // Files the install record proves old (a card with no record for this item has none to name).
        for file in entry.map_or(&[][..], |e| e.files.as_slice()) {
            let lower = file.path.to_ascii_lowercase();
            if file.mode.as_deref() == Some("G")
                || new_paths_lower.contains(&lower)
                || clean_up_protected(&lower)
                || removed_lower.contains(&lower)
                || claimed_by_others
                    .iter()
                    .any(|(id, set)| id != &item.id && set.contains(&lower))
            {
                continue;
            }
            let Some(recorded) = file.sha256.as_deref() else {
                continue;
            };
            match carewrite::file_state(input.card_root, &file.path) {
                Ok(Some(now)) if now.sha256.eq_ignore_ascii_case(recorded) => {
                    removed_lower.insert(lower);
                    report.items[index].files_removed += 1;
                    report.items[index].files.push(ItemFile {
                        path: file.path.clone(),
                        sha256: now.sha256.clone(),
                        size: now.size,
                        mode: "U".to_string(),
                        action: "remove".to_string(),
                    });
                    ops.push(Op::Remove {
                        path: file.path.clone(),
                        item: item.id.clone(),
                        old: now,
                        reason: format!("{} no longer has this file in the new version", item.name),
                    });
                }
                Ok(Some(_)) => report.items[index].notes.push(format!(
                    "kept: {} (you changed it since it was installed)",
                    file.path
                )),
                _ => {}
            }
        }
        if item.id == "hekate"
            && let Some(new_version) = Hos::parse(&item.to)
        {
            for (path, blob) in
                older_hekate_payloads(input.card_root, new_version, &new_paths_lower)
            {
                if removed_lower.insert(path.to_ascii_lowercase()) {
                    report.items[index].files_removed += 1;
                    report.items[index].files.push(ItemFile {
                        path: path.clone(),
                        sha256: blob.sha256.clone(),
                        size: blob.size,
                        mode: "U".to_string(),
                        action: "remove".to_string(),
                    });
                    ops.push(Op::Remove {
                        path,
                        item: item.id.clone(),
                        old: blob,
                        reason:
                            "an older Hekate payload (its own version is lower than the new one)"
                                .to_string(),
                    });
                }
            }
        }
    }

    // 3b. Apps taken off the card: every file the plan proved to be the app's, looked at once more against the plan's checksum, then removed by the
    // writer (which saves it first, so Undo puts it back). Only these files: never a folder, a setting or a save.
    for removal in input.removals {
        let mut item_report = ItemReport {
            id: removal.id.clone(),
            name: removal.name.clone(),
            ..Default::default()
        };
        for file in &removal.files {
            let lower = file.path.to_ascii_lowercase();
            // A card tidy-up removes only provable signature patch files (the known folders and bootloader/patches.ini); an app's files are held to the
            // app rules, which never allow anything below bootloader/.
            let not_allowed = if removal.tidy {
                !cardfacts::is_signature_patch_path(&lower)
            } else {
                careremove::never_remove(&lower) || clean_up_protected(&lower)
            };
            if not_allowed {
                return Err(stage_error(
                    "unsafe_removal",
                    Some(&removal.id),
                    format!(
                        "{} is not a file this app removes, so {} is not removed. Nothing was changed.",
                        file.path, removal.name
                    ),
                ));
            }
            if removed_lower.contains(&lower) || new_paths_lower.contains(&lower) {
                continue;
            }
            match carewrite::file_state(input.card_root, &file.path) {
                Ok(Some(now)) if now.sha256.eq_ignore_ascii_case(&file.sha256) => {
                    removed_lower.insert(lower);
                    item_report.files_removed += 1;
                    item_report.files.push(ItemFile {
                        path: file.path.clone(),
                        sha256: now.sha256.clone(),
                        size: now.size,
                        mode: "U".to_string(),
                        action: "remove".to_string(),
                    });
                    ops.push(Op::Remove {
                        path: file.path.clone(),
                        item: removal.id.clone(),
                        old: now,
                        reason: if removal.tidy {
                            "a signature patch, now provided by sys-patch".to_string()
                        } else {
                            format!(
                                "{} was taken off the card ({})",
                                removal.name,
                                careremove::proof_words(&file.proof)
                            )
                        },
                    });
                }
                _ => {
                    return Err(stage_error(
                        "card_changed",
                        Some(&removal.id),
                        format!(
                            "{} is not the file it was when the plan was made, so {} is not removed. Nothing was changed.",
                            file.path, removal.name
                        ),
                    ));
                }
            }
        }
        // The folders of a card tidy-up, after the files they held: each must still hold nothing but what this run removes first.
        for dir in &removal.dirs {
            let op = Op::RemoveDir {
                path: dir.path.clone(),
                item: removal.id.clone(),
                reason: if removal.id == caretidy::STATIC_PATCHES {
                    "left empty once its signature patches are removed".to_string()
                } else {
                    "an empty folder the console left behind".to_string()
                },
                holds: dir.holds.clone(),
            };
            match carewrite::state_of(input.card_root, &op) {
                Ok(carewrite::OpState::Old) => {}
                Ok(_) => {
                    return Err(stage_error(
                        "card_changed",
                        Some(&removal.id),
                        format!(
                            "{}/ is not the folder it was when the plan was made (it has gained content or is gone), so {} is not removed. Nothing was changed.",
                            dir.path, removal.name
                        ),
                    ));
                }
                Err(message) => {
                    return Err(stage_error("unsafe_removal", Some(&removal.id), message));
                }
            }
            item_report.folders_removed += 1;
            ops.push(op);
        }
        item_report.notes.push(if removal.tidy {
            format!(
                "removed {} file{} and {} folder{}; your other files stay",
                item_report.files_removed,
                if item_report.files_removed == 1 {
                    ""
                } else {
                    "s"
                },
                item_report.folders_removed,
                if item_report.folders_removed == 1 {
                    ""
                } else {
                    "s"
                }
            )
        } else {
            format!(
                "removed {} file{}; its settings and saves stay",
                item_report.files_removed,
                if item_report.files_removed == 1 {
                    ""
                } else {
                    "s"
                }
            )
        });
        report.items.push(item_report);
    }

    // 4. Home Menu themes: switched off, folder and all kept.
    for theme in input.themes {
        ops.push(Op::Quarantine {
            title_id: theme.title_id.clone(),
            name: theme.name.clone(),
            tree: theme.tree.clone(),
        });
    }
    report.themes = input.themes.len();

    // 5. The card's own record: what was put there, from where, with which checksum.
    // A removal that the record does not know about and that changes nothing else leaves the record alone (no empty record is made for it).
    let record_needed = !input.items.is_empty()
        || !input.themes.is_empty()
        || input.removals.is_empty()
        || input.removals.iter().any(|r| r.in_record);
    if record_needed {
        let record_op = record_op(input, &stage, &full, &item_proofs, &placed, &removed_lower)?;
        ops.push(record_op);
    }

    // 6. Seal, check the space, write stage.json.
    let manifest = StageManifest {
        version: 1,
        plan_hash: input.plan_hash.to_string(),
        card: input.card.clone(),
        created_at: input.now.to_string(),
        ops,
        bytes_new: 0,
        bytes_needed: 0,
        notes: Vec::new(),
        steps: input.steps.clone(),
        stage_hash: String::new(),
    }
    .seal();
    if let Some(free) = input.free_bytes
        && free < manifest.bytes_needed
    {
        return Err(stage_error(
            "no_space",
            None,
            format!(
                "There is not enough space on the card: it has {free} bytes free and this update needs {}.",
                manifest.bytes_needed
            ),
        ));
    }
    let _ = fs::remove_dir_all(&work_root);
    let text = serde_json::to_string_pretty(&manifest)
        .map_err(|e| stage_error("io", None, e.to_string()))?;
    utils::atomic_write(&stage.manifest_path(), text.as_bytes())
        .map_err(|e| stage_error("io", None, format!("stage.json could not be written: {e}")))?;
    report.files_total = manifest.ops.len();
    report.bytes_new = manifest.bytes_new;
    report.bytes_needed = manifest.bytes_needed;
    Ok((manifest, report))
}

/// What one item would do to the card, found out by staging it alone (nothing is written to the card; the staging folder is thrown away).
/// The download is proven and kept in the downloads folder, so the real build reuses it. The report lists every file of the package with what
/// the card needs for it.
pub fn probe_item(
    item: &StageItem,
    card: &CardIdentity,
    card_root: &Path,
    sources: &dyn Sources,
    dirs: &CareDirs,
    allow_unproven: bool,
) -> Result<ItemReport, StageError> {
    let hash = format!("probe-{}", item.id);
    let input = BuildInput {
        plan_hash: &hash,
        card,
        card_root,
        free_bytes: None,
        items: std::slice::from_ref(item),
        removals: &[],
        themes: &[],
        steps: Vec::new(),
        allow_unproven,
        tool: "probe",
        now: "",
        cancel: &|| false,
    };
    let result = build_stage(&input, sources, dirs, &mut |_| {});
    let _ = fs::remove_dir_all(dirs.stage_dir(&hash));
    result.map(|(_, mut report)| report.items.remove(0))
}

/// Puts a loose downloaded file in the work folder under its folder.
fn place_loose(work: &Path, dir: &str, name: &str, source: &Path) -> Result<PathBuf, StageError> {
    let safe =
        utils::safe_file_name(name).map_err(|e| stage_error("bad_name", None, e.to_string()))?;
    let target_dir = if dir.is_empty() {
        work.to_path_buf()
    } else {
        let rel = utils::safe_relative_path(dir)
            .map_err(|e| stage_error("bad_name", None, e.to_string()))?;
        utils::safe_join(work, &rel).map_err(|e| stage_error("outside", None, e.to_string()))?
    };
    fs::create_dir_all(&target_dir).map_err(|e| stage_error("io", None, e.to_string()))?;
    let target = target_dir.join(safe);
    fs::copy(source, &target)
        .map_err(|e| stage_error("io", None, format!("{name} could not be staged: {e}")))?;
    Ok(target)
}

/// Where Atmosphere restarts into a payload from.
pub const RESTART_PAYLOAD: &str = "atmosphere/reboot_payload.bin";

/// The card's restart payload is a Hekate payload (it carries Hekate's version block): the person restarts into Hekate from Atmosphere.
pub fn restart_payload_is_hekate(root: &Path) -> bool {
    let Ok(mut file) = File::open(root.join(RESTART_PAYLOAD)) else {
        return false;
    };
    let mut head = vec![0u8; cardfacts::HEKATE_HEADER_BYTES];
    let read = file.read(&mut head).unwrap_or(0);
    head.truncate(read);
    cardfacts::parse_hekate_payload(&head).is_some()
}

/// Hekate payloads in the card's root whose own version block is lower than `newest` and which the new release does not replace.
fn older_hekate_payloads(
    root: &Path,
    newest: Hos,
    new_paths_lower: &BTreeSet<String>,
) -> Vec<(String, Blob)> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if !(lower.starts_with("hekate_ctcaer_") && lower.ends_with(".bin"))
            || new_paths_lower.contains(&lower)
        {
            continue;
        }
        let Ok(mut file) = File::open(entry.path()) else {
            continue;
        };
        let mut head = vec![0u8; cardfacts::HEKATE_HEADER_BYTES];
        let read = file.read(&mut head).unwrap_or(0);
        head.truncate(read);
        let Some(info) = cardfacts::parse_hekate_payload(&head) else {
            continue;
        };
        if info.version >= newest {
            continue;
        }
        if let Ok(Some(blob)) = carewrite::file_state(root, &name) {
            found.push((name, blob));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Builds the new `installed.json` and stages it as one more file.
fn record_op(
    input: &BuildInput<'_>,
    stage: &StageDir,
    full: &cardrecord::FullRecord,
    proofs: &HashMap<usize, Blob>,
    placed: &BTreeMap<usize, Vec<RecordFile>>,
    removed_lower: &BTreeSet<String>,
) -> Result<Op, StageError> {
    if full.state == "newer_format" {
        return Err(stage_error(
            "record_newer",
            None,
            "The record on the card was written by a newer version of this app, so this version does not change it.",
        ));
    }
    let mut record: InstalledRecord = full.record.clone().unwrap_or_default();
    record.version = cardrecord::RECORD_VERSION;
    record.tool = Some(input.tool.to_string());
    for (index, item) in input.items.iter().enumerate() {
        let mut files = placed.get(&index).cloned().unwrap_or_default();
        // An item keeps recording the files it had that are still its own and still there.
        if let Some(old) = record.items.get(&item.id) {
            for f in &old.files {
                let lower = f.path.to_ascii_lowercase();
                if !files.iter().any(|n| n.path.eq_ignore_ascii_case(&f.path))
                    && !removed_lower.contains(&lower)
                    && f.mode.as_deref() == Some("G")
                {
                    files.push(f.clone());
                }
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let blob = proofs.get(&index).cloned().expect("one proof per item");
        let asset = cardrecord::Asset {
            name: Some(item.main.name.clone()),
            sha256: Some(blob.sha256),
            md5: match &item.main.proof {
                Proof::Md5 { value } => Some(value.to_ascii_lowercase()),
                _ => None,
            },
        };
        let left_alone = record.items.get(&item.id).is_some_and(|i| i.left_alone);
        record.items.insert(
            item.id.clone(),
            RecordItem {
                origin: item.origin.clone(),
                version: Some(item.to.clone()),
                installed_at: Some(input.now.to_string()),
                asset: Some(asset),
                files,
                left_alone,
            },
        );
    }
    // An app that was taken off the card is no longer installed: it leaves the record too.
    for removal in input.removals {
        let key = record
            .items
            .keys()
            .find(|k| k.eq_ignore_ascii_case(&removal.id))
            .cloned();
        if let Some(key) = key {
            record.items.remove(&key);
        }
    }
    let text = cardrecord::record_text(&record);
    let rel = carewrite::RECORD_REL.to_string();
    let new = Blob {
        sha256: carewrite::sha256_bytes(text.as_bytes()),
        size: text.len() as u64,
    };
    let old = carewrite::file_state(input.card_root, &rel)
        .map_err(|e| stage_error("card_unreadable", None, e))?;
    let staged = stage
        .file_path(&rel)
        .map_err(|e| stage_error("outside", None, e))?;
    if let Some(parent) = staged.parent() {
        fs::create_dir_all(parent).map_err(|e| stage_error("io", None, e.to_string()))?;
    }
    fs::write(&staged, text.as_bytes())
        .map_err(|e| stage_error("io", None, format!("The record could not be staged: {e}")))?;
    Ok(Op::Put {
        path: rel.clone(),
        item: "record".to_string(),
        stage_file: rel,
        new,
        old,
        mode: "U".to_string(),
    })
}

/// What the person asked of one thing: its id, its name for the words, and whether it is left alone from now on (true) or not any more (false).
#[derive(Debug, Clone, Copy)]
pub struct LeaveAloneChange<'a> {
    pub item: &'a str,
    pub name: &'a str,
    pub leave_alone: bool,
}

/// Stages the card's install record after "leave this one alone" was set or cleared (`next` is the changed record; its version and tool are filled in
/// here): the new text on this computer and a sealed manifest with ONE `Put`, the old record's hash as the identity check the writer makes before it
/// writes. The returned folder goes straight to `carewrite::apply`; the run it makes is undone like any other (the old record returns byte for byte,
/// or is removed again when the card had none). Nothing here touches the card.
pub fn stage_leave_alone(
    root: &Path,
    identity: &CardIdentity,
    dirs: &CareDirs,
    next: &InstalledRecord,
    change: &LeaveAloneChange<'_>,
    now: &str,
) -> Result<StageDir, String> {
    let LeaveAloneChange {
        item,
        name,
        leave_alone,
    } = *change;
    let mut record = next.clone();
    record.version = cardrecord::RECORD_VERSION;
    record.tool = Some(format!("switch-sd-mgr {}", env!("CARGO_PKG_VERSION")));
    let text = cardrecord::record_text(&record);
    let rel = carewrite::RECORD_REL.to_string();
    let old = carewrite::file_state(root, &rel)?;
    let new = Blob {
        sha256: carewrite::sha256_bytes(text.as_bytes()),
        size: text.len() as u64,
    };
    let plan_hash = format!(
        "leave-{}",
        &carewrite::sha256_bytes(
            format!(
                "{}|{item}|{leave_alone}|{}|{}",
                identity.label,
                old.as_ref().map_or("none", |b| b.sha256.as_str()),
                new.sha256
            )
            .as_bytes()
        )[..24]
    );
    let stage = StageDir::new(dirs.stage_dir(&plan_hash));
    stage.reset()?;
    stage.write_file(&rel, text.as_bytes())?;
    let verb = if leave_alone {
        "leave alone"
    } else {
        "stop leaving alone"
    };
    let manifest = StageManifest {
        version: 1,
        plan_hash,
        card: identity.clone(),
        created_at: now.to_string(),
        ops: vec![Op::Put {
            path: rel.clone(),
            item: item.to_string(),
            stage_file: rel,
            new,
            old,
            mode: "U".to_string(),
        }],
        bytes_new: 0,
        bytes_needed: 0,
        notes: vec![format!("The person asked to {verb} {name}.")],
        steps: vec![serde_json::json!({"id": item, "name": name, "kind": "leave_alone"})],
        stage_hash: String::new(),
    }
    .seal();
    stage.save_manifest(&manifest)?;
    Ok(stage)
}

#[cfg(test)]
pub(crate) mod testkit {
    //! A fake source and small builders shared by the tests of the care modules (no network, no card).
    use super::*;
    pub use crate::core::labfake::{FakeSources, sha256_hex, zip_of};

    pub fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-care-{name}-{}-{}", std::process::id(), {
                use std::sync::atomic::{AtomicU64, Ordering};
                static N: AtomicU64 = AtomicU64::new(0);
                N.fetch_add(1, Ordering::SeqCst)
            }));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn dirs_in(base: &Path) -> CareDirs {
        CareDirs {
            plans_root: base.join("plans"),
            downloads_root: base.join("downloads"),
            stage_root: base.join("stage"),
            backup_root: base.join("backups"),
        }
    }

    pub fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    fn item(id: &str, zip: &[u8], url: &str, proof: Proof) -> StageItem {
        StageItem {
            id: id.to_string(),
            name: id.to_string(),
            kind: "app".to_string(),
            action: "update".to_string(),
            from: Some("1.0.0".to_string()),
            to: "1.1.0".to_string(),
            origin: Origin {
                kind: "github".to_string(),
                repo: Some("o/r".to_string()),
                name: None,
            },
            main: DownloadSpec {
                name: format!("{id}.zip"),
                url: url.to_string(),
                bytes: Some(zip.len() as u64),
                size_hint: None,
                proof,
            },
            extras: Vec::new(),
            blacklist: Vec::new(),
            install_dir: None,
            replace_folder: false,
            route: String::new(),
            proven_older: false,
            force: false,
            trusted_version: false,
            proven_files: BTreeMap::new(),
            moves: Vec::new(),
        }
    }

    fn input<'a>(
        card: &'a CardIdentity,
        root: &'a Path,
        items: &'a [StageItem],
        themes: &'a [ThemeStep],
    ) -> BuildInput<'a> {
        BuildInput {
            plan_hash: "abc123",
            card,
            card_root: root,
            free_bytes: None,
            items,
            removals: &[],
            themes,
            steps: Vec::new(),
            allow_unproven: false,
            tool: "switch-sd-mgr test",
            now: "2026-11-28T10:00:00Z",
            cancel: &|| false,
        }
    }

    fn identity() -> CardIdentity {
        CardIdentity {
            label: "SWITCHTEST".to_string(),
            size_bytes: 1000,
            model: None,
        }
    }

    #[test]
    fn a_proven_download_is_staged_with_final_hashes_and_the_record() {
        let base = temp("stage-ok");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(&card, "switch/App/App.nro", b"old app");
        let zip = zip_of(&[
            ("switch/App/App.nro", b"new app"),
            ("switch/App/readme.txt", b"hi"),
        ]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/app.zip".into(), zip.clone());
        let items = [item(
            "app",
            &zip,
            "https://x/app.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        let id = identity();
        let dirs = dirs_in(&base);
        let (manifest, report) = build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        // The app file replaces the old one; the record is one more file; nothing was written to the card.
        // An update does not add the readme the card never had (nothing says the package newly introduced it).
        let puts: Vec<&Op> = manifest.ops.iter().collect();
        assert_eq!(puts.len(), 2, "{puts:?}");
        assert!(manifest.ops.iter().any(
            |o| matches!(o, Op::Put { path, old: Some(_), .. } if path == "switch/App/App.nro")
        ));
        assert!(
            manifest
                .ops
                .iter()
                .any(|o| matches!(o, Op::Put { path, .. } if path == carewrite::RECORD_REL))
        );
        assert_eq!(
            fs::read(card.join("switch/App/App.nro")).unwrap(),
            b"old app"
        );
        assert!(!card.join(carewrite::RECORD_REL).exists());
        assert_eq!(report.items[0].files_replaced, 1);
        assert_eq!(report.items[0].files_new, 0);
        // The manifest on disk loads and checks out.
        let stage = StageDir::new(dirs.stage_dir("abc123"));
        assert_eq!(stage.load().unwrap(), manifest);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_wrong_checksum_a_wrong_size_a_missing_checksum_and_a_truncated_zip_are_refused() {
        let base = temp("stage-refuse");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        let zip = zip_of(&[("switch/App/App.nro", b"new app")]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/app.zip".into(), zip.clone());
        let id = identity();
        let dirs = dirs_in(&base);
        let run = |items: &[StageItem], allow: bool| {
            let mut i = input(&id, &card, items, &[]);
            i.allow_unproven = allow;
            build_stage(&i, &sources, &dirs, &mut |_| {}).unwrap_err()
        };
        let bad = [item(
            "app",
            &zip,
            "https://x/app.zip",
            Proof::Sha256 {
                value: "0".repeat(64),
            },
        )];
        assert_eq!(run(&bad, false).code, "checksum_mismatch");
        let md5 = [item(
            "app",
            &zip,
            "https://x/app.zip",
            Proof::Md5 {
                value: "0".repeat(32),
            },
        )];
        assert_eq!(run(&md5, false).code, "checksum_mismatch");
        let mut sized = item(
            "app",
            &zip,
            "https://x/app.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        );
        sized.main.bytes = Some(zip.len() as u64 + 1);
        assert_eq!(run(&[sized], false).code, "size_mismatch");
        let unproven = [item("app", &zip, "https://x/app.zip", Proof::None)];
        assert_eq!(run(&unproven, false).code, "unproven");
        // With the person's say-so an unproven zip is still read to the end.
        assert!(
            build_stage(
                &{
                    let mut i = input(&id, &card, &unproven, &[]);
                    i.allow_unproven = true;
                    i
                },
                &sources,
                &dirs,
                &mut |_| {}
            )
            .is_ok()
        );
        let cut = &zip[..zip.len() - 10];
        sources
            .files
            .borrow_mut()
            .insert("https://x/cut.zip".into(), cut.to_vec());
        let truncated = [item(
            "cut",
            cut,
            "https://x/cut.zip",
            Proof::Sha256 {
                value: sha256_hex(cut),
            },
        )];
        assert_eq!(run(&truncated, false).code, "archive_damaged");
        // A bad download leaves nothing in the downloads folder to be reused.
        let kept: Vec<_> = walkdir::WalkDir::new(&dirs.downloads_root)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file() && e.file_name().to_string_lossy() == "cut.zip")
            .collect();
        assert!(kept.is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_proven_download_is_reused_and_a_damaged_copy_is_fetched_again() {
        let base = temp("stage-reuse");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        let zip = zip_of(&[("switch/App/App.nro", b"new app")]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/app.zip".into(), zip.clone());
        let items = [item(
            "app",
            &zip,
            "https://x/app.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        let id = identity();
        let dirs = dirs_in(&base);
        build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            sources.downloads.borrow().len(),
            1,
            "the second build reused the proven download"
        );
        // Damage the cached copy: it is not trusted.
        let cached: Vec<PathBuf> = walkdir::WalkDir::new(&dirs.downloads_root)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .collect();
        fs::write(&cached[0], b"garbage").unwrap();
        build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(sources.downloads.borrow().len(), 2);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn zip_slip_entries_never_reach_the_stage_or_the_card() {
        for (n, name) in [
            "../evil.txt",
            "a/../../evil.txt",
            "/etc/evil.txt",
            r"..\evil.txt",
            "C:/evil.txt",
            "Nintendo/Contents/x",
        ]
        .iter()
        .enumerate()
        {
            let base = temp(&format!("slip-{n}"));
            let card = base.join("card");
            fs::create_dir_all(&card).unwrap();
            let zip = zip_of(&[("switch/App/App.nro", b"ok"), (name, b"evil")]);
            let sources = FakeSources::default();
            sources
                .files
                .borrow_mut()
                .insert("https://x/a.zip".into(), zip.clone());
            let items = [item(
                "app",
                &zip,
                "https://x/a.zip",
                Proof::Sha256 {
                    value: sha256_hex(&zip),
                },
            )];
            let id = identity();
            let dirs = dirs_in(&base);
            let error = build_stage(
                &input(&id, &card, &items, &[]),
                &sources,
                &dirs,
                &mut |_| {},
            )
            .unwrap_err();
            assert_eq!(error.code, "archive_refused", "{name}: {error:?}");
            assert!(
                !base.join("evil.txt").exists() && !base.join("stage").join("evil.txt").exists()
            );
            assert!(
                fs::read_dir(&card).unwrap().next().is_none(),
                "the card was not touched"
            );
            let _ = fs::remove_dir_all(base);
        }
    }

    #[test]
    fn names_that_differ_only_by_case_collapse_to_the_cards_own_spelling_and_long_names_are_refused()
     {
        let base = temp("stage-case");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(&card, "Switch/App/APP.NRO", b"old");
        let zip = zip_of(&[("switch/app/app.nro", b"new")]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/a.zip".into(), zip.clone());
        let items = [item(
            "app",
            &zip,
            "https://x/a.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        let id = identity();
        let dirs = dirs_in(&base);
        let (manifest, _) = build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        assert!(
            manifest.ops.iter().any(
                |o| matches!(o, Op::Put { path, old: Some(_), .. } if path == "Switch/App/APP.NRO")
            ),
            "{:?}",
            manifest.ops
        );
        // Two files in one release that differ only by case are refused before any write.
        let dup = zip_of(&[("switch/a.nro", b"1"), ("switch/A.NRO", b"2")]);
        sources
            .files
            .borrow_mut()
            .insert("https://x/d.zip".into(), dup.clone());
        let items = [item(
            "dup",
            &dup,
            "https://x/d.zip",
            Proof::Sha256 {
                value: sha256_hex(&dup),
            },
        )];
        assert_eq!(
            build_stage(
                &input(&id, &card, &items, &[]),
                &sources,
                &dirs,
                &mut |_| {}
            )
            .unwrap_err()
            .code,
            "archive_refused"
        );
        // A name over 255 characters does not fit FAT.
        let long = format!("switch/{}.nro", "x".repeat(260));
        let zip = zip_of(&[(long.as_str(), b"1")]);
        sources
            .files
            .borrow_mut()
            .insert("https://x/l.zip".into(), zip.clone());
        let items = [item(
            "long",
            &zip,
            "https://x/l.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        assert_eq!(
            build_stage(
                &input(&id, &card, &items, &[]),
                &sources,
                &dirs,
                &mut |_| {}
            )
            .unwrap_err()
            .code,
            "name_too_long"
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn stale_files_are_removed_only_when_the_record_proves_them_and_the_person_has_not_changed_them()
     {
        let base = temp("stage-stale");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(&card, "switch/App/App.nro", b"v1");
        put(&card, "switch/App/old.dat", b"old data");
        put(&card, "switch/App/edited.dat", b"edited by the person");
        put(&card, "switch/App/own.cfg", b"settings");
        put(&card, "switch/Other/shared.dat", b"shared");
        let record = InstalledRecord {
            version: 1,
            tool: None,
            items: BTreeMap::from([
                (
                    "app".to_string(),
                    RecordItem {
                        origin: Origin::default(),
                        version: Some("1.0.0".into()),
                        installed_at: None,
                        asset: None,
                        left_alone: false,
                        files: vec![
                            RecordFile {
                                path: "switch/App/App.nro".into(),
                                sha256: Some(sha256_hex(b"v1")),
                                mode: Some("U".into()),
                            },
                            RecordFile {
                                path: "switch/App/old.dat".into(),
                                sha256: Some(sha256_hex(b"old data")),
                                mode: Some("U".into()),
                            },
                            RecordFile {
                                path: "switch/App/edited.dat".into(),
                                sha256: Some(sha256_hex(b"what it was")),
                                mode: Some("U".into()),
                            },
                            RecordFile {
                                path: "switch/App/own.cfg".into(),
                                sha256: Some(sha256_hex(b"settings")),
                                mode: Some("G".into()),
                            },
                            RecordFile {
                                path: "switch/Other/shared.dat".into(),
                                sha256: Some(sha256_hex(b"shared")),
                                mode: Some("U".into()),
                            },
                        ],
                    },
                ),
                (
                    "other".to_string(),
                    RecordItem {
                        files: vec![RecordFile {
                            path: "switch/Other/shared.dat".into(),
                            sha256: Some(sha256_hex(b"shared")),
                            mode: Some("U".into()),
                        }],
                        ..Default::default()
                    },
                ),
            ]),
        };
        put(
            &card,
            carewrite::RECORD_REL,
            cardrecord::record_text(&record).as_bytes(),
        );
        // A file the record never mentioned is the person's own and is never touched.
        put(&card, "switch/App/mine.txt", b"mine");
        let zip = zip_of(&[("switch/App/App.nro", b"v2")]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/a.zip".into(), zip.clone());
        let items = [item(
            "app",
            &zip,
            "https://x/a.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        let id = identity();
        let dirs = dirs_in(&base);
        let (manifest, report) = build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        let removed: Vec<String> = manifest
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::Remove { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            removed,
            vec!["switch/App/old.dat".to_string()],
            "{:?}",
            manifest.ops
        );
        assert!(
            report.items[0]
                .notes
                .iter()
                .any(|n| n.contains("edited.dat"))
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn an_older_hekate_payload_is_removed_by_its_own_version_block_and_the_new_one_is_not() {
        let base = temp("stage-hekate");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        let payload = |major: u8, minor: u8, fix: u8| {
            let mut bytes = vec![0u8; 0x200];
            bytes[0x118..0x11c].copy_from_slice(b"ICTC");
            bytes[0x11c] = b'0' + major;
            bytes[0x11d] = b'0' + minor;
            bytes[0x11e] = b'0' + fix;
            bytes
        };
        put(&card, "hekate_ctcaer_6.5.4.bin", &payload(6, 5, 4));
        put(&card, "hekate_ctcaer_notes.bin", b"not a payload");
        let new = payload(6, 5, 5);
        let zip = zip_of(&[
            ("hekate_ctcaer_6.5.5.bin", &new),
            ("bootloader/update.bin", &new),
        ]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/h.zip".into(), zip.clone());
        let mut hekate = item(
            "hekate",
            &zip,
            "https://x/h.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        );
        hekate.to = "6.5.5".into();
        let items = [hekate];
        let id = identity();
        let dirs = dirs_in(&base);
        let (manifest, _) = build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        let removed: Vec<String> = manifest
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::Remove { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(removed, vec!["hekate_ctcaer_6.5.4.bin".to_string()]);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn settings_the_person_owns_are_kept_and_never_replaced_without_proof() {
        let base = temp("stage-own");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(
            &card,
            "bootloader/hekate_ipl.ini",
            b"[config]\nautoboot=1\n",
        );
        put(
            &card,
            "atmosphere/config/system_settings.ini",
            b"[atmosphere]\nmy_setting = u32!7\n",
        );
        let zip = zip_of(&[
            ("bootloader/hekate_ipl.ini", b"[config]\nautoboot=0\n"),
            (
                "atmosphere/config/system_settings.ini",
                b"[atmosphere]\nmy_setting = u32!1\nnew_setting = u32!2\n",
            ),
            ("bootloader/sys/nyx.bin", b"nyx"),
        ]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/h.zip".into(), zip.clone());
        let items = [item(
            "hekate",
            &zip,
            "https://x/h.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        let id = identity();
        let dirs = dirs_in(&base);
        let (manifest, report) = build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        assert!(
            !manifest
                .ops
                .iter()
                .any(|o| matches!(o, Op::Put { path, .. } if path == "bootloader/hekate_ipl.ini"))
        );
        // The person's settings stay as they are: both settings files differ and no record proves the person never changed them.
        assert_eq!(report.items[0].files_kept, 2);
        assert!(!manifest.ops.iter().any(
            |o| matches!(o, Op::Put { path, .. } if path == "atmosphere/config/system_settings.ini")
        ));
        assert!(
            report.items[0]
                .notes
                .iter()
                .any(|n| n.contains("system_settings.ini"))
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_module_the_person_switched_off_stays_off() {
        let base = temp("stage-off");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(
            &card,
            "atmosphere/contents/420000000000000B/flags/boot2.flag.disabled",
            b"",
        );
        let zip = zip_of(&[
            ("atmosphere/contents/420000000000000B/flags/boot2.flag", b""),
            ("atmosphere/contents/420000000000000B/exefs.nsp", b"new"),
        ]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/s.zip".into(), zip.clone());
        let mut module = item(
            "sys_patch",
            &zip,
            "https://x/s.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        );
        module.action = "install".to_string();
        let items = [module];
        let id = identity();
        let dirs = dirs_in(&base);
        let (manifest, _) = build_stage(
            &input(&id, &card, &items, &[]),
            &sources,
            &dirs,
            &mut |_| {},
        )
        .unwrap();
        assert!(
            !manifest
                .ops
                .iter()
                .any(|o| matches!(o, Op::Put { path, .. } if path.ends_with("boot2.flag")))
        );
        assert!(
            manifest
                .ops
                .iter()
                .any(|o| matches!(o, Op::Put { path, .. } if path.ends_with("exefs.nsp")))
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn not_enough_space_is_refused_at_build() {
        let base = temp("stage-space");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        let zip = zip_of(&[("switch/App/App.nro", &vec![7u8; 100_000])]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/a.zip".into(), zip.clone());
        let items = [item(
            "app",
            &zip,
            "https://x/a.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        )];
        let id = identity();
        let dirs = dirs_in(&base);
        let mut i = input(&id, &card, &items, &[]);
        i.free_bytes = Some(1024);
        assert_eq!(
            build_stage(&i, &sources, &dirs, &mut |_| {})
                .unwrap_err()
                .code,
            "no_space"
        );
        let _ = fs::remove_dir_all(base);
    }

    /// Shapes of the real SWITCHTEST card: an overlay package whose launcher's own version label is not the package's number, a package whose
    /// settings files the person has changed, and one whose program file already matches.
    fn ultrahand_zip(overlay: &[u8], theme: &[u8]) -> Vec<u8> {
        zip_of(&[
            ("switch/.overlays/ovlmenu.ovl", overlay),
            ("switch/Ultrahand-Reload/Ultrahand-Reload.nro", b"launcher"),
            ("config/ultrahand/themes/ultra.ini", theme),
            ("config/ultrahand/lang/en.json", b"{}"),
        ])
    }

    #[test]
    fn a_package_whose_program_files_match_changes_nothing_and_the_persons_theme_is_kept() {
        let base = temp("stage-same");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(&card, "switch/.overlays/ovlmenu.ovl", b"overlay 2.5.4");
        put(
            &card,
            "switch/Ultrahand-Reload/Ultrahand-Reload.nro",
            b"launcher",
        );
        put(
            &card,
            "config/ultrahand/themes/ultra.ini",
            b"2783 bytes of the persons colours",
        );
        let zip = ultrahand_zip(b"overlay 2.5.4", b"package colours");
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/u.zip".into(), zip.clone());
        let it = item(
            "ultrahand_overlay",
            &zip,
            "https://x/u.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        );
        let id = identity();
        let dirs = dirs_in(&base);
        let report = probe_item(&it, &id, &card, &sources, &dirs, false).unwrap();
        let action = |p: &str| {
            report
                .files
                .iter()
                .find(|f| f.path == p)
                .map(|f| f.action.clone())
        };
        assert_eq!(
            action("switch/.overlays/ovlmenu.ovl").as_deref(),
            Some("same")
        );
        assert_eq!(
            action("config/ultrahand/themes/ultra.ini").as_deref(),
            Some("kept")
        );
        assert_eq!(
            action("config/ultrahand/lang/en.json").as_deref(),
            Some("absent")
        );
        assert!(report.notes.iter().any(|n| n.contains("ultra.ini")));
        // Probing writes nothing to the card and leaves no staging folder behind.
        assert_eq!(
            fs::read(card.join("config/ultrahand/themes/ultra.ini")).unwrap(),
            b"2783 bytes of the persons colours"
        );
        assert!(!dirs.stage_dir("probe-ultrahand_overlay").exists());
        // A second probe reuses the proven download.
        probe_item(&it, &id, &card, &sources, &dirs, false).unwrap();
        assert_eq!(sources.downloads.borrow().len(), 1);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_settings_file_is_replaced_only_when_the_record_proves_the_person_never_changed_it() {
        let base = temp("stage-record-proof");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        put(&card, "config/app/config.ini", b"as installed");
        put(&card, "config/app/mine.ini", b"changed by the person");
        put(&card, "switch/app/app.nro", b"old program");
        let record = InstalledRecord {
            version: 1,
            tool: None,
            items: BTreeMap::from([(
                "app".to_string(),
                RecordItem {
                    files: vec![
                        RecordFile {
                            path: "config/app/config.ini".into(),
                            sha256: Some(sha256_hex(b"as installed")),
                            mode: Some("U".into()),
                        },
                        RecordFile {
                            path: "config/app/mine.ini".into(),
                            sha256: Some(sha256_hex(b"as installed")),
                            mode: Some("U".into()),
                        },
                    ],
                    ..Default::default()
                },
            )]),
        };
        put(
            &card,
            carewrite::RECORD_REL,
            cardrecord::record_text(&record).as_bytes(),
        );
        let zip = zip_of(&[
            ("config/app/config.ini", b"new defaults"),
            ("config/app/mine.ini", b"new defaults"),
            ("switch/app/app.nro", b"new program"),
        ]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/a.zip".into(), zip.clone());
        let it = item(
            "app",
            &zip,
            "https://x/a.zip",
            Proof::Sha256 {
                value: sha256_hex(&zip),
            },
        );
        let id = identity();
        let report = probe_item(&it, &id, &card, &sources, &dirs_in(&base), false).unwrap();
        let action = |p: &str| {
            report
                .files
                .iter()
                .find(|f| f.path == p)
                .map(|f| f.action.clone())
        };
        assert_eq!(
            action("config/app/config.ini").as_deref(),
            Some("replace"),
            "untouched since installed"
        );
        assert_eq!(
            action("config/app/mine.ini").as_deref(),
            Some("kept"),
            "the person changed it"
        );
        assert_eq!(action("switch/app/app.nro").as_deref(), Some("replace"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_trusted_older_version_replaces_a_boot_file_of_an_app_and_an_untrusted_one_does_not() {
        use Decision::*;
        let nsp = "atmosphere/contents/420000000007e51a/exefs.nsp";
        let trusted = Facts {
            update: true,
            older_proven: true,
            trusted_version: true,
            ..Default::default()
        };
        // The version came from the record, the store's records, the module's own toolbox.json or the package's files: the boot file is replaced.
        assert_eq!(decide(nsp, "U", "n", Some("o"), None, &trusted), Replace);
        assert_eq!(
            decide("bootloader/ini/x.bin", "U", "n", Some("o"), None, &trusted),
            Replace
        );
        // The same older version read from a file's own label or a title id proves nothing about the card's boot file.
        let untrusted = Facts {
            trusted_version: false,
            ..trusted
        };
        assert_eq!(
            decide(nsp, "U", "n", Some("o"), None, &untrusted),
            KeepBuild
        );
        // Trusted but not proven older (the numbers cannot be ordered, or the card is current): kept.
        let not_older = Facts {
            older_proven: false,
            ..trusted
        };
        assert_eq!(
            decide(nsp, "U", "n", Some("o"), None, &not_older),
            KeepBuild
        );
        // The person's settings and the files the store says to write once are never replaced by this proof.
        assert_eq!(
            decide("config/a/c.ini", "U", "n", Some("o"), None, &trusted),
            Keep
        );
        assert_eq!(decide(nsp, "G", "n", Some("o"), None, &trusted), Keep);
        for source in ["toolbox", "files"] {
            assert!(trusted_version_source(source), "{source}");
        }
        for source in [
            "record",
            "libget",
            "nro",
            "title_id",
            "file_name",
            "",
            "package3_header",
        ] {
            assert!(!trusted_version_source(source), "{source}");
        }
    }

    #[test]
    fn the_bytes_of_an_older_build_count_like_a_record_proof_only_when_the_card_has_exactly_them() {
        let proven = BTreeMap::from([("a/x.nro".to_string(), "AAAA".to_string())]);
        assert_eq!(
            proof_sha(None, &proven, "a/x.nro", Some("aaaa")),
            Some("AAAA")
        );
        // The card's file is something else now: the record's proof (if any) is what is left.
        assert_eq!(proof_sha(None, &proven, "a/x.nro", Some("bbbb")), None);
        assert_eq!(
            proof_sha(Some("rec"), &proven, "a/x.nro", Some("bbbb")),
            Some("rec")
        );
        assert_eq!(
            proof_sha(Some("rec"), &proven, "a/y.nro", Some("aaaa")),
            Some("rec")
        );
        assert_eq!(proof_sha(None, &proven, "a/x.nro", None), None);
    }

    #[test]
    fn the_build_replaces_a_boot_file_when_the_version_is_trusted_or_the_bytes_are_an_older_builds_own()
     {
        let base = temp("stage-trusted-boot");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        let nsp = "atmosphere/contents/420000000007e51a/exefs.nsp";
        put(&card, nsp, b"old module");
        put(&card, "switch/app/app.nro", b"old program");
        let zip = zip_of(&[(nsp, b"new module"), ("switch/app/app.nro", b"new program")]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/a.zip".into(), zip.clone());
        let make = || {
            item(
                "app",
                &zip,
                "https://x/a.zip",
                Proof::Sha256 {
                    value: sha256_hex(&zip),
                },
            )
        };
        let id = identity();
        let actions = |it: &StageItem| {
            let report = probe_item(it, &id, &card, &sources, &dirs_in(&base), false).unwrap();
            let action = |p: &str| {
                report
                    .files
                    .iter()
                    .find(|f| f.path == p)
                    .map(|f| f.action.clone())
                    .unwrap_or_default()
            };
            (action(nsp), action("switch/app/app.nro"))
        };
        // The version is older (1.0.0 against 1.1.0) but not from a trusted source: the program is replaced, the boot file is kept.
        let it = make();
        assert_eq!(
            actions(&it),
            ("kept_build".to_string(), "replace".to_string())
        );
        // The version came from a trusted source: the boot file is replaced too.
        let mut trusted = make();
        trusted.trusted_version = true;
        assert_eq!(
            actions(&trusted),
            ("replace".to_string(), "replace".to_string())
        );
        // Trusted, but the order is not proven older: kept.
        let mut same = make();
        same.trusted_version = true;
        same.from = Some("1.1.0".to_string());
        assert_eq!(actions(&same).0, "kept_build");
        // The card has exactly the bytes an older remembered version of this app shipped: they count like the record's proof.
        let mut older_bytes = make();
        older_bytes
            .proven_files
            .insert(nsp.to_string(), sha256_hex(b"old module"));
        assert_eq!(actions(&older_bytes).0, "replace");
        // A proof for other bytes than the card has proves nothing.
        let mut wrong = make();
        wrong
            .proven_files
            .insert(nsp.to_string(), sha256_hex(b"some other build"));
        assert_eq!(actions(&wrong).0, "kept_build");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_rule_for_one_file_is_the_same_everywhere() {
        use Decision::*;
        let fresh = Facts::default();
        let proven = Facts {
            update: true,
            older_proven: true,
            ..Default::default()
        };
        let unproven = Facts {
            update: true,
            ..Default::default()
        };
        assert_eq!(decide("a/x.nro", "U", "n", None, None, &fresh), Create);
        assert_eq!(decide("a/x.nro", "U", "n", Some("N"), None, &fresh), Same);
        // A program that differs is replaced only when something proves the card's is older, or the record proves the bytes are the app's own.
        assert_eq!(
            decide("a/x.nro", "U", "n", Some("o"), None, &proven),
            Replace
        );
        assert_eq!(
            decide("a/x.nro", "U", "n", Some("o"), None, &unproven),
            KeepBuild
        );
        assert_eq!(
            decide("a/x.nro", "U", "n", Some("o"), Some("o"), &unproven),
            Replace
        );
        assert_eq!(decide("a/x.ini", "U", "n", Some("o"), None, &proven), Keep);
        assert_eq!(
            decide("a/x.ini", "U", "n", Some("o"), Some("o"), &proven),
            Replace
        );
        assert_eq!(
            decide("config/x/y.bin", "U", "n", Some("o"), None, &proven),
            Keep
        );
        assert_eq!(
            decide("a/x.nro", "G", "n", Some("o"), Some("o"), &proven),
            Keep
        );
        // Boot files: only Atmosphere and Hekate themselves, with a proven version (or the record's proof).
        let nsp = "atmosphere/contents/420000000007e51a/exefs.nsp";
        assert_eq!(decide(nsp, "U", "n", Some("o"), None, &proven), KeepBuild);
        assert_eq!(
            decide(nsp, "U", "n", Some("o"), Some("o"), &proven),
            Replace
        );
        let startup = Facts {
            startup: true,
            ..proven
        };
        assert_eq!(decide(nsp, "U", "n", Some("o"), None, &startup), Replace);
        // An order that cannot be proven, asked for by name: the person's call. Program files and boot modules that differ are replaced,
        // their own settings and the files the store says to write once are still kept.
        let forced = Facts {
            forced: true,
            ..unproven
        };
        assert_eq!(
            decide("a/x.nro", "U", "n", Some("o"), None, &forced),
            Replace
        );
        assert_eq!(decide(nsp, "U", "n", Some("o"), None, &forced), Replace);
        assert_eq!(
            decide("config/a/c.ini", "U", "n", Some("o"), None, &forced),
            Keep
        );
        assert_eq!(decide("a/x.nro", "G", "n", Some("o"), None, &forced), Keep);
        assert_eq!(decide("a/x.nro", "U", "n", Some("N"), None, &forced), Same);
        let startup_unknown = Facts {
            older_proven: false,
            ..startup
        };
        assert_eq!(
            decide(nsp, "U", "n", Some("o"), None, &startup_unknown),
            KeepBuild
        );
        assert_eq!(
            decide("bootloader/update.bin", "U", "n", Some("o"), None, &proven),
            KeepBuild
        );
        assert!(boot_critical("sept/payload.bin") && boot_critical("hekate_ctcaer_6.5.5.bin"));
        assert!(!boot_critical("switch/.overlays/x.ovl"));
        // An update adds a missing file only when the record shows the package newly introduced it; a fresh install adds all.
        assert_eq!(
            decide("a/example.ovl", "U", "n", None, None, &unproven),
            Absent
        );
        let introduced = Facts {
            record_has_item: true,
            in_record: false,
            ..unproven
        };
        assert_eq!(
            decide("a/new.ovl", "U", "n", None, None, &introduced),
            Create
        );
        let removed_by_person = Facts {
            in_record: true,
            ..introduced
        };
        assert_eq!(
            decide("a/old.ovl", "U", "n", None, None, &removed_by_person),
            Absent
        );
        assert_eq!(decide("a/x.ovl", "U", "n", None, None, &startup), Create);
        for name in ["a.INI", "b.json", "c.cfg", "d.conf", "e.txt"] {
            assert!(is_config_like(&name.to_ascii_lowercase()), "{name}");
        }
        for name in ["a.nro", "b.ovl", "c.kip", "d.nsp", "e.bin", "f.nso"] {
            assert!(!is_config_like(name), "{name}");
        }
    }

    #[test]
    fn an_apps_loose_payload_is_staged_in_the_payload_folder_and_atmosphere_and_hekate_keep_their_layout()
     {
        assert_eq!(
            app_payload_home("TegraExplorer.bin").as_deref(),
            Some("bootloader/payloads/TegraExplorer.bin")
        );
        assert_eq!(app_payload_home("switch/x.bin"), None);
        assert_eq!(app_payload_home("hbmenu.nro"), None);
        let base = temp("payload-home");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        assert!(is_payload_package(["Lockpick_RCM.bin", "README.md"]));
        assert!(!is_payload_package([
            "LabPad.bin",
            "switch/labpad/labpad.nro"
        ]));
        let zip = zip_of(&[
            ("Lockpick_RCM.bin", b"payload"),
            ("switch/other.txt", b"notes"),
        ]);
        let sources = FakeSources::default();
        sources
            .files
            .borrow_mut()
            .insert("https://x/p.zip".into(), zip.clone());
        let proof = Proof::Sha256 {
            value: sha256_hex(&zip),
        };
        let id = identity();
        let dirs = dirs_in(&base);
        let app = item("lockpick", &zip, "https://x/p.zip", proof.clone());
        let report = probe_item(&app, &id, &card, &sources, &dirs, false).unwrap();
        let mut paths: Vec<&str> = report.files.iter().map(|f| f.path.as_str()).collect();
        paths.sort();
        assert_eq!(
            paths,
            vec!["bootloader/payloads/Lockpick_RCM.bin", "switch/other.txt"]
        );
        // A package that ships a program beside its `.bin` keeps its layout: the `.bin` belongs to that program.
        let mixed = zip_of(&[
            ("LabPad.bin", b"part of the program"),
            ("switch/labpad/labpad.nro", b"program"),
        ]);
        sources
            .files
            .borrow_mut()
            .insert("https://x/m.zip".into(), mixed.clone());
        let kept = item(
            "labpad",
            &mixed,
            "https://x/m.zip",
            Proof::Sha256 {
                value: sha256_hex(&mixed),
            },
        );
        let report = probe_item(&kept, &id, &card, &sources, &dirs, false).unwrap();
        assert!(report.files.iter().any(|f| f.path == "LabPad.bin"));
        assert!(
            !report
                .files
                .iter()
                .any(|f| f.path.starts_with("bootloader/payloads/"))
        );
        // Hekate's own release keeps its payload at the top level (its layout is its own).
        let mut hekate = item("hekate", &zip, "https://x/p.zip", proof);
        hekate.kind = "startup".to_string();
        let report = probe_item(&hekate, &id, &card, &sources, &dirs, false).unwrap();
        assert!(report.files.iter().any(|f| f.path == "Lockpick_RCM.bin"));
        let _ = fs::remove_dir_all(base);
    }

    /// Real store packages unpacked by the staging code, to see their layout (file lists only; nothing is written to any card).
    /// Needs the network: `cargo test real_store_zips -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network: downloads three small store packages into a temporary folder"]
    fn real_store_zips_unpack_into_the_expected_card_paths() {
        let base = temp("real-store");
        let card = base.join("card");
        fs::create_dir_all(&card).unwrap();
        let sources = NetSources::new(base.join("releases.json"), true).unwrap();
        let id = identity();
        let dirs = dirs_in(&base);
        for name in ["TegraExplorer", "FuseCheck", "LockSmith-RCM"] {
            let url = catalog::zip_url(name).expect("a safe store name");
            let mut it = item(name, &[], &url, Proof::None);
            it.action = "install".to_string();
            it.main.name = format!("{name}.zip");
            it.main.bytes = None;
            let report = probe_item(&it, &id, &card, &sources, &dirs, true)
                .unwrap_or_else(|e| panic!("{name}: {}", e.message));
            println!("{name}: {} files", report.files.len());
            for file in &report.files {
                println!("  {} {} ({} bytes)", file.action, file.path, file.size);
            }
            assert!(
                report.files.iter().any(|f| f.action == "create"),
                "{name} adds files to a fresh card"
            );
            assert!(
                report
                    .files
                    .iter()
                    .all(|f| !f.path.starts_with('/') && !f.path.contains("..")),
                "{name}: only paths inside the card"
            );
        }
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn leave_this_one_alone_is_written_through_the_journaled_writer_read_back_and_undone_byte_for_byte()
     {
        let base = temp("leave-alone");
        let root = base.join("card");
        put(&root, "atmosphere/package3", b"p3");
        let identity = CardIdentity {
            label: "SWITCHTEST".into(),
            size_bytes: 1,
            model: None,
        };
        let wc = carewrite::WritableCard::open(&carewrite::CardHandle {
            identity: identity.clone(),
            mount: root.clone(),
            is_main: false,
            kind: "switch_card".into(),
            free_bytes: Some(1 << 30),
        })
        .unwrap();
        let dirs = dirs_in(&base);
        let flagged = |root: &Path| {
            cardrecord::read_record(root)
                .items
                .iter()
                .any(|i| i.id == "hekate" && i.left_alone)
        };
        // A card with no record at all: the record is made with the one bare entry.
        assert!(!flagged(&root));
        let next =
            cardrecord::with_left_alone(&InstalledRecord::default(), "hekate", true).unwrap();
        let stage = stage_leave_alone(
            &root,
            &identity,
            &dirs,
            &next,
            &LeaveAloneChange {
                item: "hekate",
                name: "Hekate",
                leave_alone: true,
            },
            "now",
        )
        .unwrap();
        let outcome =
            carewrite::apply(&wc, &stage, &dirs, &carewrite::Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(outcome.files_written, 1);
        assert!(flagged(&root), "read back from the card");
        let after = fs::read(root.join(carewrite::RECORD_REL)).unwrap();
        // Setting it again with the new record as the base changes nothing (the pure rule says so before anything is staged).
        let full = cardrecord::read_full_record(&root);
        assert!(
            cardrecord::with_left_alone(&full.record.clone().unwrap(), "hekate", true).is_none()
        );
        // Stopping writes the record again, with the entry gone, and its own undo.
        let cleared = cardrecord::with_left_alone(&full.record.unwrap(), "hekate", false).unwrap();
        let stage = stage_leave_alone(
            &root,
            &identity,
            &dirs,
            &cleared,
            &LeaveAloneChange {
                item: "hekate",
                name: "Hekate",
                leave_alone: false,
            },
            "later",
        )
        .unwrap();
        let second =
            carewrite::apply(&wc, &stage, &dirs, &carewrite::Hooks::none(), &mut |_| {}).unwrap();
        assert!(!flagged(&root));
        // Undo of the second run puts the first record back byte for byte; undo of the first removes the record the run made.
        carewrite::undo_run(
            &wc,
            &dirs,
            &second.run,
            &carewrite::Hooks::none(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(fs::read(root.join(carewrite::RECORD_REL)).unwrap(), after);
        carewrite::undo_run(
            &wc,
            &dirs,
            &outcome.run,
            &carewrite::Hooks::none(),
            &mut |_| {},
        )
        .unwrap();
        assert!(!root.join(carewrite::RECORD_REL).exists());
        // With the lock on, the main card is refused by the one gate before any of this can start.
        let _lock = crate::core::guard::lock_on_for_test();
        assert_eq!(
            carewrite::WritableCard::open(&carewrite::CardHandle {
                identity,
                mount: root,
                is_main: true,
                kind: "switch_card".into(),
                free_bytes: None,
            })
            .unwrap_err()
            .code,
            "main_card"
        );
        let _ = fs::remove_dir_all(base);
    }
}
