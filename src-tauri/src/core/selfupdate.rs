// ./src-tauri/src/core/selfupdate.rs
//! Self-update from GitHub releases: one implementation for the command line, the MCP server and the
//! desktop app (same pattern as the owner's other tools: check is read-only, install is an explicit step).
//! Operational Notes: the latest release of `REPO` is looked up through the app's own approved-host HTTPS
//! release code (`core::downloader`, no second HTTP stack). The download is verified against the release's
//! checksum files (`SHA256SUMS`, and the asset's own `.sha256`) before anything is touched; only the
//! program file is replaced (never `configs/`, `SD/` or any user data), through a staged copy with the
//! old file parked aside so a failed swap puts everything back. Nothing that was downloaded is ever run,
//! nothing happens silently (the app only CHECKS at start, when the `update_check` setting allows it),
//! and an install owned by a package manager or in a read-only place is told what to do instead.
//! The asset names the code expects are defined once, in `assets`, and the release workflow
//! (`.github/workflows/release.yml`) produces exactly these.
use super::api::{ApiError, ApiResult, ErrorCode, OperationGuard, Progress, ProgressEvent};
use super::downloader::Downloader;
use serde::Serialize;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The repository releases are read from.
pub const REPO: &str = "ImYourBoyRoy/switch-sd-mgr";
/// Where a person can read the latest release by hand.
pub const RELEASES_URL: &str = "https://github.com/ImYourBoyRoy/switch-sd-mgr/releases/latest";

/// The release asset names: the ONE place they are written down. The release workflow publishes exactly
/// these, with stable names (no version in the name, so "latest" always has the same files).
pub mod assets {
    /// Portable bundle for Windows (zip).
    pub const WINDOWS: &str = "Switch-SD-Manager_Windows_Portable.zip";
    /// Portable bundle for macOS (universal binary, tar.gz).
    pub const MACOS: &str = "Switch-SD-Manager_macOS_Portable.tar.gz";
    /// Portable bundle for Linux x86_64 (tar.gz).
    pub const LINUX: &str = "Switch-SD-Manager_Linux_Portable.tar.gz";
    /// The combined checksum list: `<sha256>  <asset name>` per line.
    pub const SUMS: &str = "SHA256SUMS";
    /// Software bill of materials (CycloneDX JSON).
    pub const SBOM: &str = "Switch-SD-Manager.sbom.cdx.json";
    /// Every platform archive, in the order the release lists them.
    pub const ALL_ARCHIVES: [&str; 3] = [WINDOWS, MACOS, LINUX];

    /// The per-asset checksum file: `<asset>.sha256` holds `<sha256>  <asset>`.
    pub fn checksum_file(asset: &str) -> String {
        format!("{asset}.sha256")
    }

    /// The program file inside every portable bundle.
    pub fn executable_name(os: &str) -> &'static str {
        if os == "windows" {
            "Switch_SD_Manager.exe"
        } else {
            "Switch_SD_Manager"
        }
    }

    /// The archive for this operating system and CPU, when a release ships one.
    pub fn archive_for(os: &str, arch: &str) -> Option<&'static str> {
        match (os, arch) {
            ("windows", "x86_64") => Some(WINDOWS),
            // The macOS bundle is a universal binary.
            ("macos", _) => Some(MACOS),
            ("linux", "x86_64") => Some(LINUX),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Versions

/// Parses `7.0.1`, `v7.0.1` or `7.0.1-rc.1`.
pub fn parse_version(text: &str) -> Option<semver::Version> {
    semver::Version::parse(text.trim().trim_start_matches(['v', 'V'])).ok()
}

/// True when `latest` is a newer release than `current`. Both must be versions; a tag that is not one
/// is never "newer" (the check reports it instead of guessing).
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// The release source (injected, so tests never touch the network)

#[derive(Debug, Clone)]
pub struct AssetRef {
    pub name: String,
    pub url: String,
    /// A digest the release API itself published for this asset (GitHub's `sha256:` digest), when any.
    pub sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    /// The tag without a leading `v`.
    pub version: String,
    pub notes: Option<String>,
    pub published_at: Option<String>,
    pub assets: Vec<AssetRef>,
}

/// Where releases and files come from. The real one is `GithubSource`; tests use a fake.
pub trait ReleaseSource {
    /// The newest stable release.
    fn latest(&self) -> Result<ReleaseInfo, String>;
    /// A small text file of a release (a checksum file), at most 1 MiB.
    fn text(&self, url: &str) -> Result<String, String>;
    /// Downloads `url` to `dest` and returns the SHA-256 (hex) of what was written.
    fn download(&self, url: &str, dest: &Path) -> Result<String, String>;
}

/// The real source: the app's approved-host release downloader. It owns a small runtime and runs its
/// futures on a helper thread, so it works the same from the command line, the app and a test, whether
/// or not the caller is already inside a tokio runtime.
pub struct GithubSource {
    downloader: Downloader,
    runtime: Option<tokio::runtime::Runtime>,
}

impl GithubSource {
    pub fn new() -> Result<Self, String> {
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
        })
    }

    fn run<F>(&self, future: F) -> F::Output
    where
        F: std::future::Future + Send,
        F::Output: Send,
    {
        let runtime = self.runtime.as_ref().expect("the runtime lives until drop");
        std::thread::scope(|scope| {
            scope
                .spawn(|| runtime.block_on(future))
                .join()
                .expect("the update thread did not panic")
        })
    }
}

impl Drop for GithubSource {
    fn drop(&mut self) {
        // Dropping a runtime inside another runtime's thread would panic; this does not.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl ReleaseSource for GithubSource {
    fn latest(&self) -> Result<ReleaseInfo, String> {
        let metadata = self
            .run(
                self.downloader
                    .get_release_metadata(REPO, None, "github_release", None, false),
            )
            .map_err(|e| e.to_string())?;
        // Release notes are a nicety: a failure to read them is not a failure to check.
        let notes = self
            .run(self.downloader.recent_release_notes(REPO, 5))
            .ok()
            .and_then(|list| {
                list.into_iter()
                    .find(|(tag, _, _)| tag.trim_start_matches(['v', 'V']) == metadata.tag_name)
                    .map(|(_, body, _)| body)
            })
            .filter(|body| !body.trim().is_empty());
        Ok(ReleaseInfo {
            version: metadata.tag_name,
            notes,
            published_at: metadata.published_at.map(crate::core::clock::rfc3339),
            assets: metadata
                .assets
                .into_iter()
                .map(|a| AssetRef {
                    name: a.name,
                    url: a.browser_download_url,
                    sha256: a.sha256,
                })
                .collect(),
        })
    }

    fn text(&self, url: &str) -> Result<String, String> {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-update-text-{}-{}",
            std::process::id(),
            unique()
        ));
        let file = dir.join("checksums.txt");
        let result = self
            .run(self.downloader.download_file(url, &file))
            .map_err(|e| e.to_string())
            .and_then(|_| {
                let meta = fs::metadata(&file).map_err(|e| e.to_string())?;
                if meta.len() > 1 << 20 {
                    return Err("the checksum file is unexpectedly large".to_string());
                }
                fs::read_to_string(&file).map_err(|e| e.to_string())
            });
        let _ = fs::remove_dir_all(&dir);
        result
    }

    fn download(&self, url: &str, dest: &Path) -> Result<String, String> {
        self.run(self.downloader.download_file(url, dest))
            .map_err(|e| e.to_string())
    }
}

fn unique() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// What kind of install this is

/// Whether (and how) this copy of the program can replace itself.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InstallSupport {
    /// `portable`, `package`, `read_only` or `unsupported_platform`.
    pub kind: &'static str,
    pub can_update_itself: bool,
    /// Why not, in plain words (None when it can).
    pub reason: Option<String>,
    /// What to do instead (None when it can update itself).
    pub what_to_do: Option<String>,
    /// The program file that would be replaced.
    pub executable: String,
}

/// The package format that owns this install, from a marker file a package puts at
/// `<prefix>/share/switch-sd-mgr/install-source` (the first line names the format).
fn package_marker(exe: &Path) -> Option<String> {
    let resolved = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let prefix = resolved.parent()?.parent()?;
    let text = fs::read_to_string(prefix.join("share/switch-sd-mgr/install-source")).ok()?;
    let token = text.lines().next()?.trim().to_ascii_lowercase();
    (!token.is_empty()
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    .then_some(token)
}

/// A package-managed place by its path (system folders a person does not install a portable app into).
fn package_path_reason(exe: &Path) -> Option<&'static str> {
    let text = exe.to_string_lossy().replace('\\', "/");
    if text.contains(".app/Contents/") {
        return Some("this copy is inside a macOS app bundle");
    }
    let system = [
        "/usr/",
        "/opt/",
        "/snap/",
        "/nix/store/",
        "/var/lib/flatpak/",
        "/app/",
    ];
    if system.iter().any(|p| text.starts_with(p)) {
        return Some("this copy belongs to a package or a system folder");
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains(":/program files") || lower.contains(":/windows/") {
        return Some("this copy is in a Windows system folder (an installed program)");
    }
    None
}

/// Whether files can be created next to `exe` (a staged copy and the parked old file need that).
fn folder_is_writable(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else {
        return false;
    };
    let probe = dir.join(format!(".switch-sd-mgr-write-test-{}", unique()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Decides whether the program at `exe` can replace itself. `writable` is a probe (injected for tests).
pub fn classify_install(
    exe: &Path,
    os: &str,
    arch: &str,
    writable: &dyn Fn(&Path) -> bool,
) -> InstallSupport {
    let executable = exe.display().to_string();
    let refuse = |kind: &'static str, reason: String, todo: String| InstallSupport {
        kind,
        can_update_itself: false,
        reason: Some(reason),
        what_to_do: Some(todo),
        executable: executable.clone(),
    };
    if assets::archive_for(os, arch).is_none() {
        return refuse(
            "unsupported_platform",
            format!("there is no download for {os} on {arch} yet"),
            format!("Look for a build for this computer at {RELEASES_URL}."),
        );
    }
    if let Some(format) = package_marker(exe) {
        return refuse(
            "package",
            format!("this copy was installed by a package ({format})"),
            "Update it with the same package manager (or installer) that installed it.".into(),
        );
    }
    if let Some(reason) = package_path_reason(exe) {
        return refuse(
            "package",
            reason.to_string(),
            format!(
                "Update it the way you installed it, or download the portable bundle from {RELEASES_URL} and run that instead."
            ),
        );
    }
    if !writable(exe) {
        return refuse(
            "read_only",
            "the folder this program is in cannot be written to".into(),
            format!(
                "Move the program to a folder you can write to (such as your Documents or a USB drive), or download the new version from {RELEASES_URL}."
            ),
        );
    }
    InstallSupport {
        kind: "portable",
        can_update_itself: true,
        reason: None,
        what_to_do: None,
        executable,
    }
}

/// The install support of the running program.
pub fn current_install_support() -> InstallSupport {
    let exe = std::env::current_exe().unwrap_or_default();
    classify_install(
        &exe,
        std::env::consts::OS,
        std::env::consts::ARCH,
        &folder_is_writable,
    )
}

// ---------------------------------------------------------------------------------------------
// Check (read-only)

/// The result of looking for an update: what `cmd_app_update_check`, `app_update_check` and
/// `self-update --check` return.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    /// True when `latest` is a newer version than `current`.
    pub newer: bool,
    /// The release notes (shortened), when the release has any.
    pub notes: Option<String>,
    pub published_at: Option<String>,
    /// The download for this computer, when the release has one.
    pub asset: Option<String>,
    pub asset_url: Option<String>,
    /// Whether the release has checksum files for that asset (an update is refused without them).
    pub has_checksums: bool,
    pub install: InstallSupport,
    pub releases_url: &'static str,
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.trim().to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}...", cut.trim_end())
}

fn offline_error(why: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Io,
        format!("Could not look for a new version: the release server did not answer ({why})."),
    )
    .safe("Nothing was changed and the app works as before.")
    .hint("Check your internet connection and try again later.")
}

/// Looks up the latest release and compares it with `current`. Read-only: nothing is downloaded or
/// changed. Fails with a plain message when the release server cannot be reached.
pub fn check(
    source: &dyn ReleaseSource,
    current: &str,
    os: &str,
    arch: &str,
    install: InstallSupport,
) -> ApiResult<UpdateInfo> {
    let release = source.latest().map_err(|why| offline_error(&why))?;
    if parse_version(&release.version).is_none() {
        return Err(ApiError::new(
            ErrorCode::Io,
            format!(
                "The newest release is called \"{}\", which is not a version number, so it was not compared.",
                release.version
            ),
        )
        .safe("Nothing was changed and the app works as before.")
        .hint(format!("Look at {RELEASES_URL} yourself.")));
    }
    let newer = is_newer(current, &release.version);
    let archive = assets::archive_for(os, arch);
    let asset = archive.and_then(|name| release.assets.iter().find(|a| a.name == name));
    let has_checksums = asset.is_some()
        && release.assets.iter().any(|a| {
            a.name == assets::SUMS || Some(&a.name) == archive.map(assets::checksum_file).as_ref()
        });
    Ok(UpdateInfo {
        current: current.trim_start_matches(['v', 'V']).to_string(),
        latest: release.version.clone(),
        newer,
        notes: release.notes.as_deref().map(|n| shorten(n, 2000)),
        published_at: release.published_at.clone(),
        asset: asset.map(|a| a.name.clone()),
        asset_url: asset.map(|a| a.url.clone()),
        has_checksums,
        install,
        releases_url: RELEASES_URL,
    })
}

// ---------------------------------------------------------------------------------------------
// Checksums

/// The expected SHA-256 of `asset` from a checksum file: a combined `SHA256SUMS` (`<hash>  <name>` or
/// `<hash> *<name>` per line) or a per-asset `.sha256` file (`<hash>  <name>` or just `<hash>`).
pub fn expected_hash(text: &str, asset: &str) -> Option<String> {
    let is_hash = |s: &str| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit());
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if let [only] = lines.as_slice() {
        let mut parts = only.split_whitespace();
        if let (Some(hash), None) = (parts.next(), parts.next()) {
            return is_hash(hash).then(|| hash.to_ascii_lowercase());
        }
    }
    lines.iter().find_map(|line| {
        let mut parts = line.split_whitespace();
        let (hash, name) = (parts.next()?, parts.next()?.trim_start_matches('*'));
        (is_hash(hash) && name == asset).then(|| hash.to_ascii_lowercase())
    })
}

/// Every checksum the release publishes for `asset` (the combined list, the per-asset file and the
/// API's own digest), failing when there is none or when they disagree.
fn trusted_hash(
    source: &dyn ReleaseSource,
    release: &ReleaseInfo,
    asset: &AssetRef,
) -> Result<String, ApiError> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut read = |file: &str| -> Result<(), ApiError> {
        if let Some(entry) = release.assets.iter().find(|a| a.name == file) {
            let text = source.text(&entry.url).map_err(|why| {
                offline_error(&format!(
                    "the checksum file {file} could not be read: {why}"
                ))
            })?;
            if let Some(hash) = expected_hash(&text, &asset.name) {
                found.push((file.to_string(), hash));
            }
        }
        Ok(())
    };
    read(assets::SUMS)?;
    read(&assets::checksum_file(&asset.name))?;
    if let Some(digest) = &asset.sha256 {
        found.push((
            "the release's own digest".into(),
            digest.to_ascii_lowercase(),
        ));
    }
    let Some((_, first)) = found.first().cloned() else {
        return Err(ApiError::refused(format!(
            "The release has no checksum for {}, so the download cannot be checked and was not made.",
            asset.name
        ))
        .safe("Nothing was downloaded or changed.")
        .hint(format!("Download it yourself from {RELEASES_URL} if you trust it.")));
    };
    if let Some((other, _)) = found.iter().find(|(_, hash)| *hash != first) {
        return Err(ApiError::refused(format!(
            "The release's checksums disagree about {} ({other} says something different), so it was not installed.",
            asset.name
        ))
        .safe("Nothing was changed.")
        .hint("Try again later, and report it if it keeps happening."));
    }
    Ok(first)
}

// ---------------------------------------------------------------------------------------------
// Unpacking (only the program file)

const MAX_PROGRAM_BYTES: u64 = 512 * 1024 * 1024;

fn same_member(name: &str, wanted: &str) -> bool {
    name.replace('\\', "/").trim_start_matches("./") == wanted
}

/// Copies the member `wanted` of a zip to `dest`.
fn extract_zip_member(archive: &Path, wanted: &str, dest: &Path) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(archive)?).map_err(io::Error::other)?;
    let index = (0..zip.len())
        .find(|i| {
            zip.by_index_raw(*i)
                .map(|f| f.name().map(|n| same_member(&n, wanted)).unwrap_or(false))
                .unwrap_or(false)
        })
        .ok_or_else(|| missing_member(wanted))?;
    let mut entry = zip.by_index(index).map_err(io::Error::other)?;
    copy_capped(&mut entry, dest)
}

/// Copies the regular file `wanted` of a `.tar.gz` to `dest` (a small ustar reader: names, sizes and
/// types only; links, devices and extended headers are skipped).
fn extract_tar_gz_member(archive: &Path, wanted: &str, dest: &Path) -> io::Result<()> {
    let mut tar = flate2::read::GzDecoder::new(io::BufReader::new(fs::File::open(archive)?));
    let mut header = [0u8; 512];
    loop {
        match tar.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let field = |range: std::ops::Range<usize>| -> String {
            let bytes = &header[range];
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        };
        let size = u64::from_str_radix(field(124..136).trim(), 8)
            .map_err(|_| io::Error::other("the archive has a damaged header"))?;
        let kind = header[156];
        let mut name = field(0..100);
        if &header[257..262] == b"ustar" {
            let prefix = field(345..500);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        if (kind == b'0' || kind == 0) && same_member(&name, wanted) {
            let mut limited = (&mut tar).take(size);
            return copy_capped(&mut limited, dest);
        }
        // Skip this entry's data, padded to 512 bytes.
        let padded = size.div_ceil(512) * 512;
        io::copy(&mut (&mut tar).take(padded), &mut io::sink())?;
    }
    Err(missing_member(wanted))
}

fn missing_member(wanted: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("the download does not contain {wanted}"),
    )
}

fn copy_capped(reader: &mut dyn Read, dest: &Path) -> io::Result<()> {
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)?;
    let copied = io::copy(&mut reader.take(MAX_PROGRAM_BYTES + 1), &mut out)?;
    out.flush()?;
    out.sync_all()?;
    if copied == 0 || copied > MAX_PROGRAM_BYTES {
        let _ = fs::remove_file(dest);
        return Err(io::Error::other(
            "the program inside the download has an unexpected size",
        ));
    }
    Ok(())
}

fn extract_program(
    archive_name: &str,
    archive: &Path,
    member: &str,
    dest: &Path,
) -> io::Result<()> {
    if archive_name.ends_with(".zip") {
        extract_zip_member(archive, member, dest)
    } else {
        extract_tar_gz_member(archive, member, dest)
    }
}

// ---------------------------------------------------------------------------------------------
// Replacing the program, with a way back

/// Replaces `old` with the staged `new` by parking `old` beside it first, so the swap can be undone:
/// if putting the new file in place fails, the old one is moved back. `rename` is injected for tests.
/// Returns the parked old file (to delete later or to keep as a way back).
pub fn swap_keeping_old(
    new: &Path,
    old: &Path,
    rename: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let name = old
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::other("the program has no file name"))?;
    let parked = old.with_file_name(format!("{name}.old-{}", unique()));
    rename(old, &parked)?;
    if let Err(error) = rename(new, old) {
        // Put the old program back; the failure to do so is reported with the first one.
        if let Err(restore) = rename(&parked, old) {
            return Err(io::Error::other(format!(
                "{error}; putting the old program back also failed ({restore}): it is saved as {}",
                parked.display()
            )));
        }
        return Err(error);
    }
    Ok(parked)
}

/// Removes parked files an earlier update left beside the program (`<name>.old-*`, and unfinished
/// `.<name>.new-*` copies). A file still in use is skipped and retried on a later start.
pub fn sweep_leftovers(exe: &Path) -> usize {
    let (Some(dir), Some(name)) = (
        exe.parent(),
        exe.file_name().and_then(|n| n.to_str()).map(str::to_string),
    ) else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let found = entry.file_name().to_string_lossy().into_owned();
        let leftover = found.starts_with(&format!("{name}.old-"))
            || (found.starts_with(&format!(".{name}.new-")))
            || found.starts_with(".switch-sd-mgr-update-");
        if leftover {
            let path = entry.path();
            let done = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            if done.is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Apply

/// What `app_update_apply` returns.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateResult {
    /// False when the program was already the newest version.
    pub updated: bool,
    pub from: String,
    pub to: String,
    pub asset: Option<String>,
    /// The SHA-256 of the download that was installed.
    pub sha256: Option<String>,
    /// The program file that was replaced.
    pub replaced: Option<String>,
    /// The old program, parked beside the new one as a way back until the next start sweeps it.
    pub previous_kept_as: Option<String>,
    /// Always true after an update: the new version runs after the app is started again. The app never
    /// starts the downloaded program itself.
    pub restart_required: bool,
    /// How to check where the download came from (build provenance).
    pub verify_hint: String,
}

/// Everything `apply_with` needs besides the release source.
pub struct ApplyRequest<'a> {
    pub current: &'a str,
    pub os: &'a str,
    pub arch: &'a str,
    /// The program file to replace.
    pub exe: &'a Path,
    pub install: InstallSupport,
    /// Must be the `latest` version the person saw in the check.
    pub confirm: &'a str,
}

fn stage_error(why: impl std::fmt::Display) -> ApiError {
    ApiError::new(
        ErrorCode::Io,
        format!("The update could not be put in place ({why})."),
    )
    .safe("The program you are running was not changed.")
    .hint("Try again. If it keeps failing, download the new version from the releases page.")
}

/// Downloads, verifies and installs the update; see the module notes for the guarantees. `confirm` must
/// equal the version the person was shown. Never runs anything it downloaded.
pub fn apply_with(
    source: &dyn ReleaseSource,
    request: &ApplyRequest<'_>,
    progress: &dyn Progress,
) -> ApiResult<UpdateResult> {
    let step = |stage: &str, message: &str| {
        progress.report(&ProgressEvent {
            operation: "app_update_apply".into(),
            stage: stage.into(),
            message: message.into(),
            done: None,
            total: None,
            ..Default::default()
        });
    };
    if !request.install.can_update_itself {
        return Err(ApiError::refused(format!(
            "This copy cannot update itself: {}.",
            request
                .install
                .reason
                .as_deref()
                .unwrap_or("it is managed elsewhere")
        ))
        .safe("Nothing was changed.")
        .hint(
            request
                .install
                .what_to_do
                .clone()
                .unwrap_or_else(|| format!("Download the new version from {RELEASES_URL}.")),
        ));
    }
    step("check", "looking for the newest version");
    let release = source.latest().map_err(|why| offline_error(&why))?;
    let current = request.current.trim_start_matches(['v', 'V']);
    if !is_newer(current, &release.version) {
        return Ok(UpdateResult {
            updated: false,
            from: current.to_string(),
            to: current.to_string(),
            asset: None,
            sha256: None,
            replaced: None,
            previous_kept_as: None,
            restart_required: false,
            verify_hint: String::new(),
        });
    }
    if request.confirm.trim().trim_start_matches(['v', 'V']) != release.version {
        return Err(ApiError::new(
            ErrorCode::ConfirmationRequired,
            format!(
                "The newest version is now {}, which is not the version you confirmed.",
                release.version
            ),
        )
        .safe("Nothing was downloaded or changed.")
        .hint("Check for an update again and confirm the version shown."));
    }
    let asset_name = assets::archive_for(request.os, request.arch).ok_or_else(|| {
        ApiError::refused(format!(
            "There is no download for {} on {} yet.",
            request.os, request.arch
        ))
        .safe("Nothing was changed.")
        .hint(format!(
            "Look for a build for this computer at {RELEASES_URL}."
        ))
    })?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .ok_or_else(|| {
            ApiError::refused(format!(
                "Release {} has no {asset_name} download for this computer.",
                release.version
            ))
            .safe("Nothing was changed.")
            .hint(format!("Look at {RELEASES_URL}."))
        })?;
    step("checksums", "reading the release's checksums");
    let expected = trusted_hash(source, &release, asset)?;

    let exe = request.exe;
    let dir = exe
        .parent()
        .ok_or_else(|| stage_error("the program's folder is unknown"))?;
    let name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| stage_error("the program has no file name"))?;
    let staging = dir.join(format!(".switch-sd-mgr-update-{}", unique()));
    fs::create_dir_all(&staging).map_err(stage_error)?;
    let outcome = (|| -> ApiResult<UpdateResult> {
        let archive = staging.join(asset_name);
        step("download", &format!("downloading {asset_name}"));
        let actual = source
            .download(&asset.url, &archive)
            .map_err(|why| offline_error(&why))?;
        if actual.to_ascii_lowercase() != expected {
            return Err(ApiError::refused(format!(
                "The download of {asset_name} does not match the release's checksum, so it was thrown away."
            ))
            .safe("Nothing was installed or changed.")
            .hint("Try again. If it happens again, the file may have been tampered with: report it."));
        }
        step("unpack", "unpacking the program");
        let staged = dir.join(format!(".{name}.new-{}", unique()));
        extract_program(
            asset_name,
            &archive,
            assets::executable_name(request.os),
            &staged,
        )
        .map_err(|e| {
            let _ = fs::remove_file(&staged);
            stage_error(e)
        })?;
        let result = (|| {
            make_executable(&staged).map_err(stage_error)?;
            step("replace", "replacing the program");
            swap_keeping_old(&staged, exe, &|from, to| fs::rename(from, to)).map_err(stage_error)
        })();
        let parked = match result {
            Ok(parked) => parked,
            Err(error) => {
                let _ = fs::remove_file(&staged);
                return Err(error);
            }
        };
        Ok(UpdateResult {
            updated: true,
            from: current.to_string(),
            to: release.version.clone(),
            asset: Some(asset_name.to_string()),
            sha256: Some(actual),
            replaced: Some(exe.display().to_string()),
            previous_kept_as: Some(parked.display().to_string()),
            restart_required: true,
            verify_hint: format!(
                "To check where the download came from: gh attestation verify <the downloaded file> --repo {REPO}"
            ),
        })
    })();
    let _ = fs::remove_dir_all(&staging);
    outcome
}

// ---------------------------------------------------------------------------------------------
// The calls the three faces use

/// `app_update_check`: looks for a newer release. Read-only.
pub fn app_update_check() -> ApiResult<UpdateInfo> {
    let source = GithubSource::new().map_err(|why| offline_error(&why))?;
    check(
        &source,
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        current_install_support(),
    )
}

/// `app_update_apply`: installs the newer release after the person confirmed its version. Writes the
/// program file only (and a parked copy of the old one beside it).
pub fn app_update_apply(confirm: &str, progress: &dyn Progress) -> ApiResult<UpdateResult> {
    let _guard = OperationGuard::acquire("app_update_apply")?;
    let source = GithubSource::new().map_err(|why| offline_error(&why))?;
    let exe = std::env::current_exe().map_err(stage_error)?;
    apply_with(
        &source,
        &ApplyRequest {
            current: env!("CARGO_PKG_VERSION"),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            exe: &exe,
            install: current_install_support(),
            confirm,
        },
        progress,
    )
}

/// Start-up housekeeping: removes the parked old program an earlier update left. Never fails.
pub fn cleanup_after_update() {
    if let Ok(exe) = std::env::current_exe() {
        sweep_leftovers(&exe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api::NoProgress;
    use sha2::{Digest, Sha256};
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    const OLD: &[u8] = b"old program";
    const NEW: &[u8] = b"new program bytes";

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn work_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-selfupdate-{tag}-{}-{}",
            std::process::id(),
            unique()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A tar.gz holding `Switch_SD_Manager` and a config the update must never touch.
    fn tar_gz(program: &[u8]) -> Vec<u8> {
        fn entry(name: &str, data: &[u8]) -> Vec<u8> {
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..107].copy_from_slice(b"0000755");
            let size = format!("{:011o}", data.len());
            header[124..135].copy_from_slice(size.as_bytes());
            header[156] = b'0';
            header[257..262].copy_from_slice(b"ustar");
            header[148..156].copy_from_slice(b"        ");
            let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
            header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            let mut out = header.to_vec();
            out.extend_from_slice(data);
            out.resize(out.len().div_ceil(512) * 512, 0);
            out
        }
        let mut tar = entry("./configs/config.json", b"{}");
        tar.extend(entry("./Switch_SD_Manager", program));
        tar.extend([0u8; 1024]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar).unwrap();
        gz.finish().unwrap()
    }

    /// An in-memory release: file name -> bytes. No network.
    struct Fake {
        version: String,
        files: BTreeMap<String, Vec<u8>>,
        online: bool,
        downloads: RefCell<Vec<String>>,
    }

    impl Fake {
        fn release(version: &str, archive: Vec<u8>) -> Self {
            let name = assets::archive_for("linux", "x86_64").unwrap();
            let mut files = BTreeMap::new();
            files.insert(
                assets::SUMS.to_string(),
                format!("{}  {name}\n{}  other.zip\n", sha(&archive), "0".repeat(64)).into_bytes(),
            );
            files.insert(
                assets::checksum_file(name),
                format!("{}  {name}\n", sha(&archive)).into_bytes(),
            );
            files.insert(name.to_string(), archive);
            Self {
                version: version.to_string(),
                files,
                online: true,
                downloads: RefCell::new(Vec::new()),
            }
        }
    }

    impl ReleaseSource for Fake {
        fn latest(&self) -> Result<ReleaseInfo, String> {
            if !self.online {
                return Err("no route to host".into());
            }
            Ok(ReleaseInfo {
                version: self.version.clone(),
                notes: Some("Fixes things.".into()),
                published_at: None,
                assets: self
                    .files
                    .keys()
                    .map(|name| AssetRef {
                        name: name.clone(),
                        url: format!("https://github.com/x/y/releases/download/v/{name}"),
                        sha256: None,
                    })
                    .collect(),
            })
        }
        fn text(&self, url: &str) -> Result<String, String> {
            let name = url.rsplit('/').next().unwrap();
            self.files
                .get(name)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .ok_or_else(|| "404".into())
        }
        fn download(&self, url: &str, dest: &Path) -> Result<String, String> {
            let name = url.rsplit('/').next().unwrap();
            self.downloads.borrow_mut().push(name.to_string());
            let bytes = self.files.get(name).ok_or("404")?;
            fs::write(dest, bytes).map_err(|e| e.to_string())?;
            Ok(sha(bytes))
        }
    }

    fn portable() -> InstallSupport {
        classify_install(
            Path::new("/home/u/Switch_SD_Manager/Switch_SD_Manager"),
            "linux",
            "x86_64",
            &|_| true,
        )
    }

    fn request<'a>(exe: &'a Path, confirm: &'a str) -> ApplyRequest<'a> {
        ApplyRequest {
            current: "7.0.0",
            os: "linux",
            arch: "x86_64",
            exe,
            install: portable(),
            confirm,
        }
    }

    fn installed_program(tag: &str) -> (PathBuf, PathBuf) {
        let dir = work_dir(tag);
        let exe = dir.join("Switch_SD_Manager");
        fs::write(&exe, OLD).unwrap();
        fs::create_dir_all(dir.join("configs")).unwrap();
        fs::write(dir.join("configs/config.json"), b"mine").unwrap();
        (dir, exe)
    }

    #[test]
    fn versions_compare_the_way_releases_are_numbered() {
        assert!(is_newer("7.0.0", "7.0.1"));
        assert!(is_newer("7.0.0", "v7.1.0"));
        assert!(is_newer("7.9.0", "7.10.0"), "numbers, not text");
        assert!(!is_newer("7.0.0", "7.0.0"));
        assert!(
            !is_newer("7.1.0", "7.0.9"),
            "an older release is not an update"
        );
        assert!(is_newer("7.0.0", "7.1.0-rc.1"));
        assert!(
            !is_newer("7.1.0", "7.1.0-rc.1"),
            "a pre-release is older than its release"
        );
        assert!(
            !is_newer("7.0.0", "nightly"),
            "a tag that is not a version is never newer"
        );
        assert_eq!(parse_version(" v1.2.3 ").unwrap().to_string(), "1.2.3");
    }

    #[test]
    fn the_asset_for_this_computer_is_chosen_by_system_and_cpu() {
        assert_eq!(
            assets::archive_for("windows", "x86_64"),
            Some(assets::WINDOWS)
        );
        assert_eq!(assets::archive_for("macos", "aarch64"), Some(assets::MACOS));
        assert_eq!(assets::archive_for("macos", "x86_64"), Some(assets::MACOS));
        assert_eq!(assets::archive_for("linux", "x86_64"), Some(assets::LINUX));
        assert_eq!(assets::archive_for("linux", "aarch64"), None);
        assert_eq!(assets::archive_for("freebsd", "x86_64"), None);
        assert_eq!(assets::executable_name("windows"), "Switch_SD_Manager.exe");
        assert_eq!(assets::executable_name("linux"), "Switch_SD_Manager");
        assert_eq!(
            assets::checksum_file(assets::LINUX),
            "Switch-SD-Manager_Linux_Portable.tar.gz.sha256"
        );
        // The workflow publishes every one of these names (one place to keep in step).
        let workflow = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows/release.yml"),
        )
        .unwrap();
        for name in assets::ALL_ARCHIVES {
            assert!(workflow.contains(name), "release.yml does not build {name}");
        }
        for name in [assets::SUMS, assets::SBOM] {
            assert!(
                workflow.contains(name),
                "release.yml does not publish {name}"
            );
        }
    }

    #[test]
    fn a_check_reports_current_latest_notes_and_the_asset() {
        let release = Fake::release("7.1.0", tar_gz(NEW));
        let info = check(&release, "7.0.0", "linux", "x86_64", portable()).unwrap();
        assert!(info.newer);
        assert_eq!(
            (info.current.as_str(), info.latest.as_str()),
            ("7.0.0", "7.1.0")
        );
        assert_eq!(info.asset.as_deref(), Some(assets::LINUX));
        assert_eq!(info.notes.as_deref(), Some("Fixes things."));
        assert!(info.has_checksums && info.install.can_update_itself);
        assert!(
            release.downloads.borrow().is_empty(),
            "a check downloads nothing"
        );
        let same = check(&release, "7.1.0", "linux", "x86_64", portable()).unwrap();
        assert!(!same.newer);
        let json = serde_json::to_value(&info).unwrap();
        for key in ["current", "latest", "newer", "notes", "asset", "install"] {
            assert!(json.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn being_offline_is_a_plain_message_with_what_is_safe_and_what_to_do() {
        let mut release = Fake::release("7.1.0", tar_gz(NEW));
        release.online = false;
        let error = check(&release, "7.0.0", "linux", "x86_64", portable()).unwrap_err();
        assert_eq!(error.code, ErrorCode::Io);
        let plain = error.plain();
        assert!(
            plain
                .what_happened
                .contains("Could not look for a new version")
        );
        assert!(plain.still_safe.contains("Nothing was changed"));
        assert!(plain.what_to_do.contains("internet connection"));
        let (_dir, exe) = installed_program("offline");
        let error = apply_with(&release, &request(&exe, "7.1.0"), &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::Io);
        assert_eq!(fs::read(&exe).unwrap(), OLD);
    }

    #[test]
    fn a_good_update_replaces_only_the_program_and_never_runs_it() {
        let (dir, exe) = installed_program("good");
        let release = Fake::release("7.1.0", tar_gz(NEW));
        let result = apply_with(&release, &request(&exe, "v7.1.0"), &NoProgress).unwrap();
        assert!(result.updated && result.restart_required);
        assert_eq!(
            (result.from.as_str(), result.to.as_str()),
            ("7.0.0", "7.1.0")
        );
        assert_eq!(fs::read(&exe).unwrap(), NEW);
        assert_eq!(
            fs::read(dir.join("configs/config.json")).unwrap(),
            b"mine",
            "user files are never touched"
        );
        let parked = PathBuf::from(result.previous_kept_as.unwrap());
        assert_eq!(
            fs::read(&parked).unwrap(),
            OLD,
            "the old program is kept as a way back"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&exe).unwrap().permissions().mode() & 0o111,
                0o111
            );
        }
        // No staging folder or staged copy is left; the next start sweeps the parked file.
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names
                .iter()
                .all(|n| !n.starts_with(".switch-sd-mgr-update-") && !n.contains(".new-")),
            "{names:?}"
        );
        assert_eq!(sweep_leftovers(&exe), 1);
        assert!(!parked.exists());
    }

    #[test]
    fn an_up_to_date_program_downloads_nothing() {
        let (_dir, exe) = installed_program("current");
        let release = Fake::release("7.0.0", tar_gz(NEW));
        let result = apply_with(&release, &request(&exe, "7.0.0"), &NoProgress).unwrap();
        assert!(!result.updated);
        assert!(release.downloads.borrow().is_empty());
        assert_eq!(fs::read(&exe).unwrap(), OLD);
    }

    #[test]
    fn a_download_that_does_not_match_its_checksum_is_refused_and_nothing_changes() {
        let (dir, exe) = installed_program("mismatch");
        let mut release = Fake::release("7.1.0", tar_gz(NEW));
        // The archive is swapped after the checksums were written.
        release
            .files
            .insert(assets::LINUX.into(), tar_gz(b"tampered program"));
        let error = apply_with(&release, &request(&exe, "7.1.0"), &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::Refused);
        assert!(
            error
                .message
                .contains("does not match the release's checksum")
        );
        assert!(error.plain().still_safe.contains("Nothing was installed"));
        assert_eq!(fs::read(&exe).unwrap(), OLD);
        let names: Vec<_> = fs::read_dir(&dir).unwrap().collect();
        assert_eq!(names.len(), 2, "only the program and configs remain");
    }

    #[test]
    fn a_release_without_checksums_or_with_disagreeing_ones_is_not_installed() {
        let (_dir, exe) = installed_program("nosums");
        let mut release = Fake::release("7.1.0", tar_gz(NEW));
        release.files.remove(assets::SUMS);
        release.files.remove(&assets::checksum_file(assets::LINUX));
        let error = apply_with(&release, &request(&exe, "7.1.0"), &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::Refused);
        assert!(error.message.contains("no checksum"));
        assert!(
            release.downloads.borrow().is_empty(),
            "nothing is downloaded without a checksum"
        );

        let mut release = Fake::release("7.1.0", tar_gz(NEW));
        release.files.insert(
            assets::checksum_file(assets::LINUX),
            format!("{}  {}\n", "a".repeat(64), assets::LINUX).into_bytes(),
        );
        let error = apply_with(&release, &request(&exe, "7.1.0"), &NoProgress).unwrap_err();
        assert!(error.message.contains("disagree"));
        assert_eq!(fs::read(&exe).unwrap(), OLD);
    }

    #[test]
    fn package_managed_and_read_only_installs_are_refused_with_what_to_do() {
        let writable = |_: &Path| true;
        for path in [
            "/usr/bin/switch-sd-manager",
            "/opt/Switch SD Manager/Switch_SD_Manager",
            "/Applications/Switch SD Manager.app/Contents/MacOS/Switch_SD_Manager",
        ] {
            let support = classify_install(Path::new(path), "linux", "x86_64", &writable);
            assert_eq!(support.kind, "package", "{path}");
            assert!(!support.can_update_itself);
            assert!(support.what_to_do.unwrap().contains("Update it"));
        }
        let windows = classify_install(
            Path::new("C:\\Program Files\\Switch SD Manager\\Switch_SD_Manager.exe"),
            "windows",
            "x86_64",
            &writable,
        );
        assert_eq!(windows.kind, "package");
        let read_only = classify_install(
            Path::new("/home/u/app/Switch_SD_Manager"),
            "linux",
            "x86_64",
            &|_| false,
        );
        assert_eq!(read_only.kind, "read_only");
        assert!(
            read_only
                .what_to_do
                .unwrap()
                .contains("folder you can write to")
        );
        let odd = classify_install(Path::new("/home/u/app/x"), "linux", "aarch64", &writable);
        assert_eq!(odd.kind, "unsupported_platform");

        // A package marker (like a .deb ships) also counts, wherever the program is.
        let dir = work_dir("marker");
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("share/switch-sd-mgr")).unwrap();
        fs::write(dir.join("bin/Switch_SD_Manager"), b"x").unwrap();
        fs::write(dir.join("share/switch-sd-mgr/install-source"), "deb\n").unwrap();
        let marked = classify_install(
            &dir.join("bin/Switch_SD_Manager"),
            "linux",
            "x86_64",
            &writable,
        );
        assert_eq!(marked.kind, "package");
        assert!(marked.reason.unwrap().contains("deb"));

        // Applying on such an install changes nothing and downloads nothing.
        let (_d, exe) = installed_program("refused");
        let release = Fake::release("7.1.0", tar_gz(NEW));
        let mut req = request(&exe, "7.1.0");
        req.install = windows;
        let error = apply_with(&release, &req, &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::Refused);
        assert!(error.message.contains("cannot update itself"));
        assert!(release.downloads.borrow().is_empty());
        assert_eq!(fs::read(&exe).unwrap(), OLD);
    }

    #[test]
    fn the_version_must_be_confirmed() {
        let (_dir, exe) = installed_program("confirm");
        let release = Fake::release("7.1.0", tar_gz(NEW));
        for given in ["", "7.0.9", "7.2.0"] {
            let error = apply_with(&release, &request(&exe, given), &NoProgress).unwrap_err();
            assert_eq!(error.code, ErrorCode::ConfirmationRequired, "{given}");
        }
        assert!(release.downloads.borrow().is_empty());
        assert_eq!(fs::read(&exe).unwrap(), OLD);
    }

    #[test]
    fn a_failed_swap_puts_the_old_program_back() {
        let dir = work_dir("rollback");
        let (old, new) = (dir.join("prog"), dir.join("prog.new"));
        fs::write(&old, OLD).unwrap();
        fs::write(&new, NEW).unwrap();
        // Parking the old file works, putting the new one in place fails.
        let calls = RefCell::new(0);
        let flaky = |from: &Path, to: &Path| -> io::Result<()> {
            *calls.borrow_mut() += 1;
            if from.file_name().unwrap() == "prog.new" {
                return Err(io::Error::other("disk is full"));
            }
            fs::rename(from, to)
        };
        let error = swap_keeping_old(&new, &old, &flaky).unwrap_err();
        assert!(error.to_string().contains("disk is full"));
        assert_eq!(
            fs::read(&old).unwrap(),
            OLD,
            "the old program is back in place"
        );
        assert!(
            new.exists(),
            "the staged copy is left for the caller to remove"
        );
        assert_eq!(*calls.borrow(), 3, "park, fail, restore");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "no parked file is left behind: {names:?}");

        // When even the restore fails the error says where the old program is.
        let broken = |from: &Path, to: &Path| -> io::Result<()> {
            if from.file_name().unwrap() == "prog.new" || to.file_name().unwrap() == "prog" {
                return Err(io::Error::other("locked"));
            }
            fs::rename(from, to)
        };
        let error = swap_keeping_old(&new, &old, &broken)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("saved as") && error.contains(".old-"),
            "{error}"
        );
    }

    #[test]
    fn a_swap_that_works_keeps_the_old_file_aside() {
        let dir = work_dir("swap");
        let (old, new) = (dir.join("prog"), dir.join("prog.new"));
        fs::write(&old, OLD).unwrap();
        fs::write(&new, NEW).unwrap();
        let parked = swap_keeping_old(&new, &old, &|a, b| fs::rename(a, b)).unwrap();
        assert_eq!(fs::read(&old).unwrap(), NEW);
        assert_eq!(fs::read(&parked).unwrap(), OLD);
        assert!(!new.exists());
    }

    #[test]
    fn only_the_program_is_taken_out_of_the_archive_and_odd_archives_are_refused() {
        let dir = work_dir("unpack");
        let archive = dir.join("bundle.tar.gz");
        fs::write(&archive, tar_gz(NEW)).unwrap();
        let out = dir.join("out");
        extract_program("bundle.tar.gz", &archive, "Switch_SD_Manager", &out).unwrap();
        assert_eq!(fs::read(&out).unwrap(), NEW);
        // A bundle without the program is refused.
        let missing =
            extract_program("bundle.tar.gz", &archive, "Other", &dir.join("o2")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        // Not an archive at all.
        fs::write(&archive, b"not a tarball").unwrap();
        assert!(
            extract_program(
                "bundle.tar.gz",
                &archive,
                "Switch_SD_Manager",
                &dir.join("o3")
            )
            .is_err()
        );
        // A zip (the Windows bundle).
        let zip_path = dir.join("bundle.zip");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("configs/config.json", options).unwrap();
            zip.write_all(b"{}").unwrap();
            zip.start_file("Switch_SD_Manager.exe", options).unwrap();
            zip.write_all(NEW).unwrap();
            zip.finish().unwrap();
        }
        let exe_out = dir.join("exe-out");
        extract_program("bundle.zip", &zip_path, "Switch_SD_Manager.exe", &exe_out).unwrap();
        assert_eq!(fs::read(&exe_out).unwrap(), NEW);
    }

    #[test]
    fn checksum_files_are_read_in_both_layouts() {
        let hash = "ab".repeat(32);
        let combined = format!("{hash}  a.zip\n{} *b.zip\n", "cd".repeat(32));
        assert_eq!(
            expected_hash(&combined, "a.zip").as_deref(),
            Some(hash.as_str())
        );
        assert_eq!(expected_hash(&combined, "b.zip").unwrap(), "cd".repeat(32));
        assert_eq!(expected_hash(&combined, "c.zip"), None);
        assert_eq!(
            expected_hash(&format!("{hash}\n"), "anything").as_deref(),
            Some(hash.as_str())
        );
        assert_eq!(
            expected_hash(&format!("{hash}  a.zip"), "a.zip").as_deref(),
            Some(hash.as_str())
        );
        assert_eq!(expected_hash("not a hash  a.zip", "a.zip"), None);
    }
}
