// ./src-tauri/src/core/careonline.rs
//! The online facts the care status compares a card with, fetched politely and cached (docs/DESIGN_SD_CARE.md sections 8.4, 9.1 and 9.4).
//! Operational Notes: the newest official system software (the NinUpdates feed), what the latest Atmosphere release supports
//! (`ams_api_version.h` and `ams_target_firmware.h` at the release's tag, the release notes only as a fallback), what the latest Hekate
//! releases support (the "Latest HOS supported" line of their notes) and the firmware source's catalogue (the project's earlier firmware
//! repository, key files filtered out). Every request goes through the approved-host downloader (HTTPS, a fixed host list), is a
//! conditional request when the cache holds an answer (a 304 keeps the cached copy), and is made only when the caller asks to
//! refresh: with `Mode::CacheOnly` the network is never touched. Offline, the last cached answer is used and the result says so.
//! A fresh answer that cannot be understood is not cached, so a malformed feed never replaces a good answer. No version list is
//! kept in this file: the only constants are where to look.
use super::downloader::{Downloader, TextFetch};
use super::firmware::{self, FirmwareRelease};
use super::fwverdict::{CatalogEntry, Hos};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const NINUPDATES_FEED: &str = "https://yls8.mtheall.com/ninupdates/feed.php";
pub const ATMOSPHERE_REPO: &str = "Atmosphere-NX/Atmosphere";
pub const HEKATE_REPO: &str = "CTCaer/hekate";
const MAX_ANSWER_BYTES: u64 = 3 * 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// Fetching and the cache

/// The answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// The copy the caller holds is still current.
    NotModified,
    Body {
        text: String,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// Where answers come from. The real one is [`HttpSource`]; tests use a fake that counts its requests.
pub trait OnlineSource {
    /// `etag` and `last_modified` are the validators of the cached copy, when there is one.
    fn fetch(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<Fetched, String>;
}

/// The real source: the approved-host downloader on a small runtime of its own (it works the same from the
/// command line, the app and a test, whether or not the caller is already inside a tokio runtime).
pub struct HttpSource {
    downloader: Downloader,
    runtime: Option<tokio::runtime::Runtime>,
    /// The most text one answer may hold (after decompression).
    max_bytes: u64,
    /// Ask the server to compress the answer (for the big public lists).
    gzip: bool,
}

impl HttpSource {
    pub fn new() -> Result<Self, String> {
        Self::with_limits(MAX_ANSWER_BYTES, false)
    }

    /// A source for one big public list: a larger answer limit, compression asked for.
    pub fn for_large_list(max_bytes: u64) -> Result<Self, String> {
        Self::with_limits(max_bytes, true)
    }

    fn with_limits(max_bytes: u64, gzip: bool) -> Result<Self, String> {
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
            max_bytes,
            gzip,
        })
    }
}

impl Drop for HttpSource {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl OnlineSource for HttpSource {
    fn fetch(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<Fetched, String> {
        let runtime = self.runtime.as_ref().expect("the runtime lives until drop");
        let result = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    runtime.block_on(self.downloader.get_text_conditional_with(
                        url,
                        etag,
                        last_modified,
                        self.max_bytes,
                        self.gzip,
                    ))
                })
                .join()
                .expect("the request thread did not panic")
        });
        match result {
            Ok(TextFetch::NotModified) => Ok(Fetched::NotModified),
            Ok(TextFetch::Body {
                text,
                etag,
                last_modified,
            }) => Ok(Fetched::Body {
                text,
                etag,
                last_modified,
            }),
            Err(error) => {
                let text = error.to_string();
                Err(
                    if url.contains("api.github.com")
                        && (text.contains("403") || text.contains("429"))
                    {
                        "GitHub is limiting requests from this computer for now".to_string()
                    } else {
                        text
                    },
                )
            }
        }
    }
}

/// A source that is never asked: used when the caller did not ask to refresh, so the network cannot be touched by mistake.
pub struct NoNetwork;

impl OnlineSource for NoNetwork {
    fn fetch(
        &self,
        _url: &str,
        _etag: Option<&str>,
        _last_modified: Option<&str>,
    ) -> Result<Fetched, String> {
        Err("the network is not used unless a refresh is asked for".to_string())
    }
}

/// One cached answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CacheEntry {
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    /// When the answer was last confirmed current (RFC 3339).
    pub fetched_at: String,
    pub body: String,
}

/// The cache file: the last good answer of each address.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OnlineCache {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, CacheEntry>,
}

impl OnlineCache {
    /// Reads the cache; a missing or damaged file is an empty cache.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .filter(|cache| cache.version == 1)
            .unwrap_or_else(|| Self {
                version: 1,
                entries: BTreeMap::new(),
            })
    }

    /// Writes the cache atomically. A failure is reported, never fatal to the caller.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        super::utils::atomic_write(path, text.as_bytes()).map_err(|e| e.to_string())
    }
}

/// Whether the network may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Never touch the network: use the cache only.
    CacheOnly,
    /// Ask the sources (conditional requests), falling back to the cache when they cannot be reached.
    Refresh,
}

/// How the online facts were obtained, for the result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OnlineState {
    /// `checked` (every source answered now), `partial` (some did, the rest come from the cache), `offline`
    /// (asked, nobody answered), `cached` (not asked, the cache was used) or `not_checked` (not asked, nothing cached).
    pub state: &'static str,
    /// The oldest answer used, RFC 3339.
    pub checked_at: Option<String>,
    pub age_seconds: Option<i64>,
    pub requests: usize,
    pub failed: usize,
    /// Plain notes about what could not be read.
    pub notes: Vec<String>,
    pub message: String,
}

fn ago(seconds: i64) -> String {
    let (n, unit) = match seconds {
        s if s < 90 => return "just now".to_string(),
        s if s < 5400 => ((s + 30) / 60, "minute"),
        s if s < 129_600 => ((s + 1800) / 3600, "hour"),
        s => ((s + 43_200) / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// One run of lookups against the cache and the sources.
pub struct Gate<'a> {
    source: &'a dyn OnlineSource,
    mode: Mode,
    cache: OnlineCache,
    now: DateTime<Utc>,
    requests: usize,
    answered: usize,
    failed: usize,
    used: usize,
    notes: Vec<String>,
    oldest: Option<DateTime<Utc>>,
    dirty: bool,
}

impl<'a> Gate<'a> {
    pub fn new(
        source: &'a dyn OnlineSource,
        mode: Mode,
        cache: OnlineCache,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            source,
            mode,
            cache,
            now,
            requests: 0,
            answered: 0,
            failed: 0,
            used: 0,
            notes: Vec::new(),
            oldest: None,
            dirty: false,
        }
    }

    /// Counts an answer as used. An answer that never goes stale (a file at a release tag) does not set the age.
    fn remember(&mut self, fetched_at: &str, ages: bool) {
        self.used += 1;
        if ages && let Ok(time) = DateTime::parse_from_rfc3339(fetched_at) {
            let time = time.with_timezone(&Utc);
            if self.oldest.is_none_or(|oldest| time < oldest) {
                self.oldest = Some(time);
            }
        }
    }

    /// The text of `url` and when it was last confirmed current, or None when there is none. `validate` says whether
    /// a fresh answer is understood (only an understood answer replaces the cached one). `immutable` marks an address
    /// whose content never changes (a file at a release tag): a cached copy is used without asking.
    pub fn text(
        &mut self,
        url: &str,
        validate: &dyn Fn(&str) -> bool,
        immutable: bool,
    ) -> Option<String> {
        let cached = self.cache.entries.get(url).cloned();
        let host = url.split('/').nth(2).unwrap_or(url).to_string();
        if self.mode == Mode::Refresh && !(immutable && cached.is_some()) {
            self.requests += 1;
            let result = self.source.fetch(
                url,
                cached.as_ref().and_then(|e| e.etag.as_deref()),
                cached.as_ref().and_then(|e| e.last_modified.as_deref()),
            );
            match result {
                Ok(Fetched::NotModified) if cached.is_some() => {
                    let mut entry = cached.expect("checked above");
                    entry.fetched_at = self.now.to_rfc3339();
                    self.cache.entries.insert(url.to_string(), entry.clone());
                    self.dirty = true;
                    self.answered += 1;
                    self.remember(&entry.fetched_at, !immutable);
                    return Some(entry.body);
                }
                Ok(Fetched::NotModified) => {
                    self.failed += 1;
                    self.notes.push(format!(
                        "{host} said nothing changed, but nothing was kept from before"
                    ));
                }
                Ok(Fetched::Body {
                    text,
                    etag,
                    last_modified,
                }) => {
                    if validate(&text) {
                        let entry = CacheEntry {
                            etag,
                            last_modified,
                            fetched_at: self.now.to_rfc3339(),
                            body: text.clone(),
                        };
                        self.remember(&entry.fetched_at, !immutable);
                        self.cache.entries.insert(url.to_string(), entry);
                        self.dirty = true;
                        self.answered += 1;
                        return Some(text);
                    }
                    self.failed += 1;
                    self.notes.push(format!(
                        "the answer from {host} was not understood, so the earlier one was kept"
                    ));
                }
                Err(error) => {
                    self.failed += 1;
                    self.notes.push(format!("could not reach {host}: {error}"));
                }
            }
        }
        // Not asked, or asking did not give a usable answer: the cached copy, when there is one.
        let entry = cached?;
        if !validate(&entry.body) {
            return None;
        }
        self.remember(&entry.fetched_at, !immutable);
        Some(entry.body)
    }

    /// Saves the cache when anything changed. A failure is a note, not an error.
    pub fn finish(mut self, cache_path: Option<&Path>) -> OnlineState {
        if self.dirty
            && let Some(path) = cache_path
            && let Err(error) = self.cache.save(path)
        {
            self.notes.push(format!(
                "the answers could not be saved for next time: {error}"
            ));
        }
        let age_seconds = self.oldest.map(|t| (self.now - t).num_seconds().max(0));
        let checked_at = self.oldest.map(|t| t.to_rfc3339());
        let state = match self.mode {
            Mode::CacheOnly if self.used == 0 => "not_checked",
            Mode::CacheOnly => "cached",
            Mode::Refresh if self.requests > 0 && self.failed == 0 => "checked",
            Mode::Refresh if self.answered > 0 => "partial",
            Mode::Refresh => "offline",
        };
        let age = age_seconds.map(ago);
        let message = match (state, age.as_deref()) {
            ("checked", _) => "Checked online just now.".to_string(),
            ("partial", Some(age)) => format!(
                "Some online sources could not be reached; those answers are from the last time they could ({age})."
            ),
            ("partial", None) => "Some online sources could not be reached.".to_string(),
            ("cached", Some(age)) => format!(
                "Not checked online this time; these answers were found {age}. Look again to check."
            ),
            ("cached", None) => "Not checked online this time.".to_string(),
            ("offline", Some(age)) => format!(
                "Could not reach the online sources, so the answers from the last time are shown ({age})."
            ),
            ("offline", None) => "Could not reach the online sources, and nothing was saved from an earlier look, so the newest versions are not known.".to_string(),
            _ => "Not checked online yet. Look again to compare with the newest versions."
                .to_string(),
        };
        OnlineState {
            state,
            checked_at,
            age_seconds,
            requests: self.requests,
            failed: self.failed,
            notes: self.notes,
            message,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Parsers (pure)

/// The newest official Switch system software the feed names.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OfficialFirmware {
    pub version: Hos,
    /// The feed's date for it (`2026-11-10`), when it has one.
    pub published: Option<String>,
    pub source: &'static str,
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

/// Reads the NinUpdates feed: the highest `Switch X.Y.Z` item. An item for "Switch 2" is another console's and is
/// ignored (the title must be exactly `Switch` and a version).
pub fn parse_ninupdates_feed(text: &str) -> Option<OfficialFirmware> {
    if !text.contains("<rss") {
        return None;
    }
    let mut best: Option<OfficialFirmware> = None;
    for item in text.split("<item>").skip(1) {
        let Some(title) = between(item, "<title>", "</title>") else {
            continue;
        };
        let title = title
            .trim()
            .trim_start_matches("<![CDATA[")
            .trim_end_matches("]]>")
            .trim();
        let Some(version) = title.strip_prefix("Switch ").and_then(Hos::parse) else {
            continue;
        };
        if best.as_ref().is_some_and(|b| b.version >= version) {
            continue;
        }
        let published = between(item, "<pubDate>", "</pubDate>")
            .and_then(|date| DateTime::parse_from_rfc2822(date.trim()).ok())
            .map(|date| date.format("%Y-%m-%d").to_string());
        best = Some(OfficialFirmware {
            version,
            published,
            source: "ninupdates_feed",
        });
    }
    best
}

fn define_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == "#define" && words.next()? == name)
            .then(|| words.next().map(str::to_string))
            .flatten()
    })
}

fn define_number(text: &str, name: &str) -> Option<u32> {
    define_value(text, name)?.parse().ok()
}

/// What `ams_api_version.h` says: the release number and the newest system software this build supports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmsApiVersion {
    pub release: Hos,
    pub supports_up_to: Hos,
}

pub fn parse_ams_api_version(text: &str) -> Option<AmsApiVersion> {
    let release = Hos(
        define_number(text, "ATMOSPHERE_RELEASE_VERSION_MAJOR")?,
        define_number(text, "ATMOSPHERE_RELEASE_VERSION_MINOR")?,
        define_number(text, "ATMOSPHERE_RELEASE_VERSION_MICRO")?,
    );
    let supports_up_to = Hos(
        define_number(text, "ATMOSPHERE_SUPPORTED_HOS_VERSION_MAJOR")?,
        define_number(text, "ATMOSPHERE_SUPPORTED_HOS_VERSION_MINOR")?,
        define_number(text, "ATMOSPHERE_SUPPORTED_HOS_VERSION_MICRO")?,
    );
    Some(AmsApiVersion {
        release,
        supports_up_to,
    })
}

/// `ATMOSPHERE_TARGET_FIRMWARE_CURRENT` of `ams_target_firmware.h`, the cross-check of the supported system software.
pub fn parse_ams_target_firmware_current(text: &str) -> Option<Hos> {
    let value = define_value(text, "ATMOSPHERE_TARGET_FIRMWARE_CURRENT")?;
    let digits = value.strip_prefix("ATMOSPHERE_TARGET_FIRMWARE_")?;
    let mut parts = digits.split('_');
    let version = Hos(
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

/// One release of a project, as far as the care status needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNote {
    /// The tag with a leading `v` removed.
    pub tag: String,
    /// The date (`2026-11-11`).
    pub published: Option<String>,
    pub body: String,
}

/// The stable releases of a GitHub release list, newest first as GitHub lists them. None when the text is not a release list.
pub fn parse_release_notes(text: &str) -> Option<Vec<ReleaseNote>> {
    let list: Vec<serde_json::Value> = serde_json::from_str(text).ok()?;
    let notes: Vec<ReleaseNote> = list
        .iter()
        .filter(|r| {
            !r["draft"].as_bool().unwrap_or(false) && !r["prerelease"].as_bool().unwrap_or(false)
        })
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?.trim().trim_start_matches('v');
            Some(ReleaseNote {
                tag: tag.to_string(),
                published: r["published_at"]
                    .as_str()
                    .map(|d| d.chars().take(10).collect()),
                body: r["body"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect();
    Some(notes)
}

/// The version after "Latest HOS supported" in a Hekate release's notes (`### Latest HOS supported: 23.5.0`).
pub fn parse_hekate_support(body: &str) -> Option<Hos> {
    body.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        let at = lower.find("latest hos supported")?;
        line[at..]
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|token| !token.is_empty())
            .find_map(|token| Hos::parse(token.trim_matches('.')))
    })
}

// ---------------------------------------------------------------------------------------------
// The online facts

/// The latest Atmosphere release and what it supports.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AtmosphereLatest {
    pub release: Hos,
    pub published: Option<String>,
    /// The newest system software it supports.
    pub supports_up_to: Hos,
    /// Where `supports_up_to` was read: `ams_api_version.h@<tag>` or `release_notes` (the fallback).
    pub read_from: String,
    /// The two source headers named different versions (the lower is used).
    pub headers_disagree: bool,
}

/// The latest Hekate release and what it supports.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HekateLatest {
    pub release: Hos,
    pub published: Option<String>,
    /// None when the release notes do not say.
    pub supports_up_to: Option<Hos>,
    pub read_from: &'static str,
}

/// The firmware source's catalogue, as shown.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FirmwareSourceView {
    pub repo: String,
    pub kind: &'static str,
    /// How many versions it lists (key files are never listed).
    pub versions: usize,
    /// The newest few: version, date and whether a SHA-256 is published for the archive.
    pub newest: Vec<FirmwareEntryView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FirmwareEntryView {
    pub version: Hos,
    pub published: Option<String>,
    pub verified_digest: bool,
}

/// Everything fetched online (each part is None when it could not be found out).
#[derive(Debug, Clone)]
pub struct Latest {
    pub official: Option<OfficialFirmware>,
    pub atmosphere: Option<AtmosphereLatest>,
    pub hekate: Option<HekateLatest>,
    /// Hekate releases (stable) with what each says it supports, for looking up the one on a card.
    pub hekate_releases: Vec<(Hos, Option<Hos>)>,
    pub catalog: Option<Vec<FirmwareRelease>>,
    pub firmware_repo: String,
    pub online: OnlineState,
}

impl Latest {
    pub fn catalog_entries(&self) -> Option<Vec<CatalogEntry>> {
        self.catalog.as_ref().map(|list| {
            list.iter()
                .filter_map(|r| {
                    Some(CatalogEntry {
                        version: Hos::parse(&r.version)?,
                        has_digest: r.sha256.is_some(),
                    })
                })
                .collect()
        })
    }

    pub fn firmware_source(&self) -> FirmwareSourceView {
        let mut newest: Vec<FirmwareEntryView> = self
            .catalog
            .iter()
            .flatten()
            .filter_map(|r| {
                Some(FirmwareEntryView {
                    version: Hos::parse(&r.version)?,
                    published: r.published.clone(),
                    verified_digest: r.sha256.is_some(),
                })
            })
            .collect();
        newest.sort_by_key(|e| std::cmp::Reverse(e.version));
        let versions = newest.len();
        newest.truncate(5);
        FirmwareSourceView {
            repo: self.firmware_repo.clone(),
            kind: "github_releases",
            versions,
            newest,
        }
    }

    /// What the Hekate release `version` supports, when its notes were among the releases looked at.
    pub fn hekate_supports(&self, version: Hos) -> Option<Hos> {
        self.hekate_releases
            .iter()
            .find(|(release, _)| *release == version)
            .and_then(|(_, supports)| *supports)
    }
}

fn releases_url(repo: &str, count: u8) -> String {
    format!("https://api.github.com/repos/{repo}/releases?per_page={count}")
}

fn raw_url(repo: &str, tag: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/{tag}/{path}")
}

fn valid_repo(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, name)| {
        !owner.is_empty()
            && !name.is_empty()
            && !name.contains('/')
            && repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
    })
}

/// Asks (or reads the cache for) every online fact. `firmware_repo` is the firmware source (`owner/name`).
pub fn collect(
    source: &dyn OnlineSource,
    mode: Mode,
    cache_path: Option<&Path>,
    now: DateTime<Utc>,
    firmware_repo: &str,
) -> Latest {
    let cache = cache_path
        .map(OnlineCache::load)
        .unwrap_or_else(|| OnlineCache {
            version: 1,
            entries: BTreeMap::new(),
        });
    let mut gate = Gate::new(source, mode, cache, now);

    // 1. The newest official system software.
    let official = gate
        .text(
            NINUPDATES_FEED,
            &|text| parse_ninupdates_feed(text).is_some(),
            false,
        )
        .and_then(|text| parse_ninupdates_feed(&text));

    // 2. The latest Atmosphere and what it supports.
    let atmosphere = gate
        .text(
            &releases_url(ATMOSPHERE_REPO, 5),
            &|text| parse_release_notes(text).is_some_and(|n| !n.is_empty()),
            false,
        )
        .and_then(|text| parse_release_notes(&text))
        .and_then(|notes| notes.into_iter().next())
        .and_then(|release| {
            let tag = release.tag.clone();
            let release_hos = Hos::parse(&tag)?;
            let api = gate
                .text(
                    &raw_url(
                        ATMOSPHERE_REPO,
                        &tag,
                        "libraries/libvapours/include/vapours/ams/ams_api_version.h",
                    ),
                    &|text| parse_ams_api_version(text).is_some(),
                    true,
                )
                .and_then(|text| parse_ams_api_version(&text));
            let target = gate
                .text(
                    &raw_url(
                        ATMOSPHERE_REPO,
                        &tag,
                        "libraries/libvapours/include/vapours/ams/ams_target_firmware.h",
                    ),
                    &|text| parse_ams_target_firmware_current(text).is_some(),
                    true,
                )
                .and_then(|text| parse_ams_target_firmware_current(&text));
            let (supports_up_to, read_from, headers_disagree) = match (&api, target) {
                (Some(api), Some(target)) => (
                    api.supports_up_to.min(target),
                    format!("ams_api_version.h@{tag}"),
                    api.supports_up_to != target,
                ),
                (Some(api), None) => (
                    api.supports_up_to,
                    format!("ams_api_version.h@{tag}"),
                    false,
                ),
                (None, Some(target)) => (target, format!("ams_target_firmware.h@{tag}"), false),
                (None, None) => {
                    let (_, highest) = firmware::support_notes(&release.body);
                    (
                        highest.as_deref().and_then(Hos::parse)?,
                        "release_notes".to_string(),
                        false,
                    )
                }
            };
            Some(AtmosphereLatest {
                release: api.as_ref().map_or(release_hos, |a| a.release),
                published: release.published,
                supports_up_to,
                read_from,
                headers_disagree,
            })
        });

    // 3. Hekate: the latest release and what each recent release supports.
    let hekate_notes = gate
        .text(
            &releases_url(HEKATE_REPO, 10),
            &|text| parse_release_notes(text).is_some_and(|n| !n.is_empty()),
            false,
        )
        .and_then(|text| parse_release_notes(&text))
        .unwrap_or_default();
    let hekate_releases: Vec<(Hos, Option<Hos>)> = hekate_notes
        .iter()
        .filter_map(|n| Some((Hos::parse(&n.tag)?, parse_hekate_support(&n.body))))
        .collect();
    let hekate = hekate_notes.first().and_then(|n| {
        Some(HekateLatest {
            release: Hos::parse(&n.tag)?,
            published: n.published.clone(),
            supports_up_to: parse_hekate_support(&n.body),
            read_from: "release_notes",
        })
    });

    // 4. The firmware source's catalogue (key files are filtered out by `releases_from_metadata`).
    let repo = if valid_repo(firmware_repo) {
        firmware_repo
    } else {
        firmware::DEFAULT_FIRMWARE_REPO
    };
    let catalog = gate
        .text(
            &releases_url(repo, 30),
            &|text| Downloader::parse_release_list(text).is_ok(),
            false,
        )
        .and_then(|text| Downloader::parse_release_list(&text).ok())
        .map(firmware::releases_from_metadata);

    let online = gate.finish(cache_path);
    Latest {
        official,
        atmosphere,
        hekate,
        hekate_releases,
        catalog,
        firmware_repo: repo.to_string(),
        online,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// The real NinUpdates feed of 2026-11-28 (trimmed): a Switch 2 item and a Switch item per update.
    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<rss xmlns:atom="http://www.w3.org/2005/Atom" version="2.0"><channel><title>Sysupdate Reports</title>
<item><title>Switch 2 23.5.0</title><pubDate>Tue, 10 Nov 2026 01:05:07 +0000</pubDate></item>
<item><title>Switch 23.5.0</title><pubDate>Tue, 10 Nov 2026 01:05:07 +0000</pubDate></item>
<item><title>Switch 2 23.0.1</title><pubDate>Thu, 01 Oct 2026 01:02:36 +0000</pubDate></item>
<item><title>Switch 23.0.1</title><pubDate>Thu, 01 Oct 2026 01:02:36 +0000</pubDate></item>
</channel></rss>"#;

    /// Lines of the real `ams_api_version.h` at tag 1.12.2.
    const AMS_API: &str = "#define ATMOSPHERE_RELEASE_VERSION_MAJOR    1\n#define ATMOSPHERE_RELEASE_VERSION_MINOR    12\n#define ATMOSPHERE_RELEASE_VERSION_MICRO    2\n\n#define ATMOSPHERE_RELEASE_VERSION ATMOSPHERE_RELEASE_VERSION_MAJOR, ATMOSPHERE_RELEASE_VERSION_MINOR, ATMOSPHERE_RELEASE_VERSION_MICRO\n\n#define ATMOSPHERE_SUPPORTED_HOS_VERSION_MAJOR 23\n#define ATMOSPHERE_SUPPORTED_HOS_VERSION_MINOR 5\n#define ATMOSPHERE_SUPPORTED_HOS_VERSION_MICRO 0\n";

    /// Lines of the real `ams_target_firmware.h` at tag 1.12.2.
    const AMS_TARGET: &str = "#define ATMOSPHERE_TARGET_FIRMWARE_23_0_1 ATMOSPHERE_TARGET_FIRMWARE(23,  0,  1)\n#define ATMOSPHERE_TARGET_FIRMWARE_23_5_0 ATMOSPHERE_TARGET_FIRMWARE(23,  5,  0)\n\n#define ATMOSPHERE_TARGET_FIRMWARE_CURRENT ATMOSPHERE_TARGET_FIRMWARE_23_5_0\n\n#define ATMOSPHERE_TARGET_FIRMWARE_MAX ATMOSPHERE_TARGET_FIRMWARE_CURRENT\n";

    fn ams_releases() -> String {
        r#"[{"tag_name":"1.12.2","published_at":"2026-11-11T00:09:15Z","draft":false,"prerelease":false,"body":"Basic support was added for 23.5.0."},
            {"tag_name":"1.12.1","published_at":"2026-10-16T00:05:51Z","draft":false,"prerelease":false,"body":"Support for 23.0.1."}]"#
            .to_string()
    }

    fn hekate_releases() -> String {
        r####"[{"tag_name":"v6.5.5","published_at":"2026-11-11T17:43:29Z","draft":false,"prerelease":false,"body":"### Latest HOS supported: 23.5.0\n\nhekate v6.5.5 changes\n- **HOS 23.5.0 support**"},
              {"tag_name":"v6.5.4","published_at":"2026-09-28T00:06:10Z","draft":false,"prerelease":false,"body":"### Latest HOS supported: 23.0.1"}]"####
            .to_string()
    }

    fn firmware_releases() -> String {
        r#"[{"tag_name":"23.5.0","published_at":"2026-11-10T01:55:37Z","draft":false,"prerelease":false,"assets":[{"name":"Firmware.23.5.0.zip","browser_download_url":"https://github.com/THZoria/NX_Firmware/releases/download/23.5.0/Firmware.23.5.0.zip","digest":"sha256:b54b3cb2"}]},
            {"tag_name":"23.0.1","published_at":"2026-10-01T01:54:25Z","draft":false,"prerelease":false,"assets":[{"name":"Firmware.23.0.1.zip","browser_download_url":"https://github.com/THZoria/NX_Firmware/releases/download/23.0.1/Firmware.23.0.1.zip","digest":"sha256:53376477"}]}]"#
            .to_string()
    }

    /// A fake network that answers by address, counts every request and can be switched off.
    struct Fake {
        answers: BTreeMap<String, String>,
        requests: RefCell<Vec<String>>,
        offline: bool,
        etag: Option<&'static str>,
    }

    impl Fake {
        fn all() -> Self {
            let mut answers = BTreeMap::new();
            answers.insert(NINUPDATES_FEED.to_string(), FEED.to_string());
            answers.insert(releases_url(ATMOSPHERE_REPO, 5), ams_releases());
            answers.insert(
                raw_url(
                    ATMOSPHERE_REPO,
                    "1.12.2",
                    "libraries/libvapours/include/vapours/ams/ams_api_version.h",
                ),
                AMS_API.to_string(),
            );
            answers.insert(
                raw_url(
                    ATMOSPHERE_REPO,
                    "1.12.2",
                    "libraries/libvapours/include/vapours/ams/ams_target_firmware.h",
                ),
                AMS_TARGET.to_string(),
            );
            answers.insert(releases_url(HEKATE_REPO, 10), hekate_releases());
            answers.insert(
                releases_url(firmware::DEFAULT_FIRMWARE_REPO, 30),
                firmware_releases(),
            );
            Self {
                answers,
                requests: RefCell::new(Vec::new()),
                offline: false,
                etag: Some("\"v1\""),
            }
        }
        fn count(&self) -> usize {
            self.requests.borrow().len()
        }
    }

    impl OnlineSource for Fake {
        fn fetch(
            &self,
            url: &str,
            etag: Option<&str>,
            _last_modified: Option<&str>,
        ) -> Result<Fetched, String> {
            self.requests.borrow_mut().push(url.to_string());
            if self.offline {
                return Err("HTTP request failed: no route to host".to_string());
            }
            if etag.is_some() && etag == self.etag {
                return Ok(Fetched::NotModified);
            }
            self.answers
                .get(url)
                .map(|text| Fetched::Body {
                    text: text.clone(),
                    etag: self.etag.map(str::to_string),
                    last_modified: None,
                })
                .ok_or_else(|| "HTTP status 404 Not Found".to_string())
        }
    }

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn temp_cache(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-careonline-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("cache.json")
    }

    #[test]
    fn the_feed_names_the_highest_switch_item_and_ignores_switch_2() {
        let official = parse_ninupdates_feed(FEED).unwrap();
        assert_eq!(official.version, Hos(23, 5, 0));
        assert_eq!(official.published.as_deref(), Some("2026-11-10"));
        // Only Switch 2 items: nothing is claimed.
        let only_two = FEED
            .replace(
                "<title>Switch 23.5.0</title>",
                "<title>Switch 2 24.0.0</title>",
            )
            .replace(
                "<title>Switch 23.0.1</title>",
                "<title>Switch 2 23.0.0</title>",
            );
        assert_eq!(parse_ninupdates_feed(&only_two), None);
        assert_eq!(parse_ninupdates_feed("<html>not a feed</html>"), None);
        assert_eq!(parse_ninupdates_feed("<rss></rss>"), None);
        let cdata = "<rss><item><title><![CDATA[Switch 24.0.0]]></title></item></rss>";
        assert_eq!(parse_ninupdates_feed(cdata).unwrap().version, Hos(24, 0, 0));
    }

    #[test]
    fn the_atmosphere_headers_give_the_release_and_the_supported_system_software() {
        let api = parse_ams_api_version(AMS_API).unwrap();
        assert_eq!(
            (api.release, api.supports_up_to),
            (Hos(1, 12, 2), Hos(23, 5, 0))
        );
        assert_eq!(
            parse_ams_target_firmware_current(AMS_TARGET),
            Some(Hos(23, 5, 0))
        );
        assert_eq!(parse_ams_api_version("#define SOMETHING 1"), None);
        assert_eq!(parse_ams_target_firmware_current("#define X 1"), None);
        assert_eq!(
            parse_ams_target_firmware_current(
                "#define ATMOSPHERE_TARGET_FIRMWARE_CURRENT ATMOSPHERE_TARGET_FIRMWARE_MAX"
            ),
            None
        );
    }

    #[test]
    fn hekate_notes_say_what_each_release_supports() {
        let notes = parse_release_notes(&hekate_releases()).unwrap();
        assert_eq!(notes[0].tag, "6.5.5");
        assert_eq!(parse_hekate_support(&notes[0].body), Some(Hos(23, 5, 0)));
        assert_eq!(parse_hekate_support(&notes[1].body), Some(Hos(23, 0, 1)));
        assert_eq!(
            parse_hekate_support("Supports booting ALL current CFWs"),
            None
        );
        assert_eq!(parse_hekate_support("Latest HOS supported: soon"), None);
        assert!(parse_release_notes("not json").is_none());
        assert_eq!(parse_release_notes("[]").unwrap().len(), 0);
    }

    #[test]
    fn a_refresh_reads_every_fact_and_caches_it() {
        let fake = Fake::all();
        let cache = temp_cache("refresh");
        let latest = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(latest.online.state, "checked");
        assert_eq!(latest.official.as_ref().unwrap().version, Hos(23, 5, 0));
        let ams = latest.atmosphere.as_ref().unwrap();
        assert_eq!(
            (ams.release, ams.supports_up_to),
            (Hos(1, 12, 2), Hos(23, 5, 0))
        );
        assert_eq!(ams.read_from, "ams_api_version.h@1.12.2");
        assert!(!ams.headers_disagree);
        let hekate = latest.hekate.as_ref().unwrap();
        assert_eq!(
            (hekate.release, hekate.supports_up_to),
            (Hos(6, 5, 5), Some(Hos(23, 5, 0)))
        );
        assert_eq!(latest.hekate_supports(Hos(6, 5, 4)), Some(Hos(23, 0, 1)));
        assert_eq!(latest.hekate_supports(Hos(5, 0, 0)), None);
        let entries = latest.catalog_entries().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.has_digest));
        assert_eq!(latest.firmware_source().versions, 2);
        assert_eq!(
            fake.count(),
            6,
            "six requests: feed, two releases, two headers, firmware"
        );
        assert!(cache.is_file());
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn without_a_refresh_the_network_is_never_touched_and_the_cache_is_used() {
        let fake = Fake::all();
        let cache = temp_cache("cacheonly");
        // Nothing cached: nothing known, and nothing was asked.
        let empty = collect(
            &fake,
            Mode::CacheOnly,
            Some(&cache),
            at("2026-11-28T18:00:00Z"),
            "x/y",
        );
        assert_eq!(empty.online.state, "not_checked");
        assert!(empty.official.is_none() && empty.atmosphere.is_none() && empty.catalog.is_none());
        assert_eq!(fake.count(), 0, "no network call without a look");
        // After a refresh, the cache answers by itself.
        collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let before = fake.count();
        let cached = collect(
            &fake,
            Mode::CacheOnly,
            Some(&cache),
            at("2026-11-28T18:30:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(fake.count(), before);
        assert_eq!(cached.online.state, "cached");
        assert_eq!(cached.official.as_ref().unwrap().version, Hos(23, 5, 0));
        assert_eq!(cached.online.age_seconds, Some(1800));
        assert!(
            cached.online.message.contains("30 minutes ago"),
            "{}",
            cached.online.message
        );
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn a_second_refresh_sends_validators_and_a_304_keeps_the_cached_copy() {
        let fake = Fake::all();
        let cache = temp_cache("conditional");
        collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let first = fake.count();
        let again = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T19:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        // The four mutable addresses are asked again (the two header files at a tag never change: not asked).
        assert_eq!(fake.count() - first, 4);
        assert_eq!(again.online.state, "checked");
        assert_eq!(again.official.as_ref().unwrap().version, Hos(23, 5, 0));
        assert_eq!(again.online.age_seconds, Some(0));
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn offline_the_last_answer_is_used_and_the_result_says_it_is_offline() {
        let mut fake = Fake::all();
        let cache = temp_cache("offline");
        collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T10:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        fake.offline = true;
        let latest = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T14:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(latest.online.state, "offline");
        assert!(latest.online.failed > 0 && !latest.online.notes.is_empty());
        assert_eq!(latest.official.as_ref().unwrap().version, Hos(23, 5, 0));
        assert!(
            latest.online.message.contains("4 hours ago"),
            "{}",
            latest.online.message
        );
        // Offline with nothing cached: says so, claims nothing.
        let none = temp_cache("offline-empty");
        let nothing = collect(
            &fake,
            Mode::Refresh,
            Some(&none),
            at("2026-11-28T14:00:00Z"),
            "a/b",
        );
        assert_eq!(nothing.online.state, "offline");
        assert!(nothing.official.is_none() && nothing.atmosphere.is_none());
        assert!(nothing.online.message.contains("nothing was saved"));
        for dir in [cache, none] {
            let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        }
    }

    #[test]
    fn a_malformed_feed_never_replaces_a_good_answer() {
        let mut fake = Fake::all();
        fake.etag = None;
        let cache = temp_cache("malformed");
        collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T10:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        fake.answers.insert(
            NINUPDATES_FEED.to_string(),
            "<rss><item><title>Switch 99.0.0 and junk</title></item></rss>".to_string(),
        );
        let latest = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T11:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(
            latest.official.as_ref().unwrap().version,
            Hos(23, 5, 0),
            "the good answer stays"
        );
        assert!(
            latest
                .online
                .notes
                .iter()
                .any(|n| n.contains("not understood"))
        );
        assert_eq!(latest.online.state, "partial");
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn the_two_atmosphere_headers_disagreeing_uses_the_lower_and_says_so() {
        let mut fake = Fake::all();
        fake.answers.insert(
            raw_url(
                ATMOSPHERE_REPO,
                "1.12.2",
                "libraries/libvapours/include/vapours/ams/ams_target_firmware.h",
            ),
            AMS_TARGET.replace(
                "TARGET_FIRMWARE_23_5_0\n\n#define ATMOSPHERE_TARGET_FIRMWARE_MAX",
                "TARGET_FIRMWARE_23_0_1\n\n#define ATMOSPHERE_TARGET_FIRMWARE_MAX",
            ),
        );
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T10:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let ams = latest.atmosphere.unwrap();
        assert!(ams.headers_disagree);
        assert_eq!(ams.supports_up_to, Hos(23, 0, 1));
    }

    #[test]
    fn without_the_headers_the_release_notes_are_the_fallback() {
        let mut fake = Fake::all();
        fake.answers
            .retain(|url, _| !url.contains("raw.githubusercontent.com"));
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T10:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let ams = latest.atmosphere.unwrap();
        assert_eq!(ams.read_from, "release_notes");
        assert_eq!(ams.supports_up_to, Hos(23, 5, 0));
    }

    #[test]
    fn the_cache_file_survives_damage_and_an_unsafe_firmware_repo_falls_back_to_the_default() {
        let cache = temp_cache("damaged");
        std::fs::write(&cache, "{{{ not json").unwrap();
        assert!(OnlineCache::load(&cache).entries.is_empty());
        std::fs::write(
            &cache,
            r#"{"version":9,"entries":{"a":{"fetched_at":"x","body":"y"}}}"#,
        )
        .unwrap();
        assert!(
            OnlineCache::load(&cache).entries.is_empty(),
            "another version is not trusted"
        );
        let fake = Fake::all();
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T10:00:00Z"),
            "../../etc/passwd",
        );
        assert_eq!(latest.firmware_repo, firmware::DEFAULT_FIRMWARE_REPO);
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn ages_are_said_in_plain_words() {
        assert_eq!(ago(10), "just now");
        assert_eq!(ago(60 * 3), "3 minutes ago");
        assert_eq!(ago(3600), "60 minutes ago");
        assert_eq!(ago(3600 * 5), "5 hours ago");
        assert_eq!(ago(86_400 * 3), "3 days ago");
    }
}
