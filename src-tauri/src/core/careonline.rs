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
//! Robustness (phase 2): GitHub's web feeds (`releases.atom`) and raw files are asked before its API (the API allows 60 requests
//! an hour without a token); a host that says "slow down" (HTTP 429, or 403 with an exhausted allowance, `Retry-After`,
//! `X-RateLimit-Reset`) is never asked again until the time it named, which is remembered in the cache and said plainly
//! ("try again at 18:42") while the last good answers keep the verdict working; an answer confirmed less than two minutes ago is
//! not asked again; `GITHUB_TOKEN`, when the person set it, goes only to GitHub's hosts (the downloader enforces it). The
//! Homebrew App Store catalogue (`repo.json`, read-only) and the latest release of the apps found on a card come through the same gate.
use super::catalog::{self, Catalogue};
use super::downloader::{Downloader, TextFetch};
use super::firmware::{self, FirmwareRelease};
use super::fwverdict::{CatalogEntry, Hos};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const NINUPDATES_FEED: &str = "https://yls8.mtheall.com/ninupdates/feed.php";
/// An answer confirmed this recently is not asked for again, however often the person presses Look again.
pub const MIN_RECHECK_SECONDS: i64 = 120;
/// When a host says "slow down" and does not say for how long.
const DEFAULT_LIMIT_SECONDS: i64 = 30 * 60;
/// The longest a "try again later" is remembered, whatever the host says.
const MAX_LIMIT_SECONDS: i64 = 24 * 3600;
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
    /// The host is limiting requests: do not ask again before the time it named (`Retry-After` seconds, or the epoch second of
    /// `X-RateLimit-Reset`).
    Limited {
        retry_after_secs: Option<u64>,
        reset_epoch: Option<i64>,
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
            Ok(TextFetch::Limited {
                retry_after_secs,
                reset_epoch,
            }) => Ok(Fetched::Limited {
                retry_after_secs,
                reset_epoch,
            }),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Downloads one small file (an icon) from an approved host to `dest`. The file is at most `max_bytes`; a bigger one is removed and
/// refused. Used only when the caller said the network may be used. The token for GitHub is never sent to another host.
pub fn fetch_binary(url: &str, dest: &Path, max_bytes: u64) -> Result<(), String> {
    let agent = format!("Switch-SD-Manager/{}", env!("CARGO_PKG_VERSION"));
    let downloader = Downloader::new(Some(&agent)).map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let result = std::thread::scope(|scope| {
        scope
            .spawn(|| runtime.block_on(downloader.download_file(url, dest)))
            .join()
            .expect("the request thread did not panic")
    });
    runtime.shutdown_background();
    result.map_err(|e| e.to_string())?;
    let size = std::fs::metadata(dest).map_or(0, |m| m.len());
    if size == 0 || size > max_bytes {
        let _ = std::fs::remove_file(dest);
        return Err(format!("the file was {size} bytes, which is not an icon"));
    }
    Ok(())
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
    /// Hosts that said "slow down": host -> the time (RFC 3339) before which they are not asked again.
    #[serde(default)]
    pub limits: BTreeMap<String, String>,
}

impl OnlineCache {
    /// Reads the cache; a missing or damaged file is an empty cache.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .filter(|cache| cache.version == 1)
            .unwrap_or_else(Self::empty)
    }

    pub fn empty() -> Self {
        Self {
            version: 1,
            entries: BTreeMap::new(),
            limits: BTreeMap::new(),
        }
    }

    /// Until when `host` should be left alone, when that is still in the future.
    pub fn limited_until(&self, host: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.limits
            .get(host)
            .and_then(|until| DateTime::parse_from_rfc3339(until).ok())
            .map(|until| until.with_timezone(&Utc))
            .filter(|until| *until > now)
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
    /// `checked` (every source answered now), `partial` (some did, the rest come from the cache), `limited` (asked, a host
    /// said "slow down" and nobody else answered: the cache is used), `offline` (asked, nobody answered), `cached` (not asked,
    /// the cache was used) or `not_checked` (not asked, nothing cached).
    pub state: &'static str,
    /// The oldest answer used, RFC 3339.
    pub checked_at: Option<String>,
    pub age_seconds: Option<i64>,
    pub requests: usize,
    pub failed: usize,
    /// Plain notes about what could not be read.
    pub notes: Vec<String>,
    pub message: String,
    /// When a host asked to be left alone, the time (RFC 3339) before which this app does not ask it again; None otherwise.
    pub limited_until: Option<String>,
    /// Which host asked (`api.github.com`), for the plain sentence.
    pub limited_host: Option<String>,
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
    /// Hosts that asked to be left alone during this run (the note is said once).
    limited: Vec<String>,
}

fn host_of(url: &str) -> String {
    url.split('/').nth(2).unwrap_or(url).to_string()
}

/// "GitHub" for GitHub's hosts, the host name otherwise (for plain sentences).
fn host_name(host: &str) -> String {
    if host.ends_with("github.com") || host.ends_with("githubusercontent.com") {
        "GitHub".to_string()
    } else {
        host.to_string()
    }
}

/// The local clock time of `time`, `18:42`.
fn clock(time: DateTime<Utc>) -> String {
    time.with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string()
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
            limited: Vec::new(),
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

    /// Writes down that `host` asked to be left alone, and says so once.
    fn limit(&mut self, host: &str, retry_after: Option<u64>, reset_epoch: Option<i64>) {
        let wait = retry_after
            .map(|s| s as i64)
            .or_else(|| reset_epoch.map(|epoch| epoch - self.now.timestamp()))
            .filter(|s| *s > 0)
            .unwrap_or(DEFAULT_LIMIT_SECONDS)
            .min(MAX_LIMIT_SECONDS);
        let until = self.now + chrono::Duration::seconds(wait);
        self.cache
            .limits
            .insert(host.to_string(), until.to_rfc3339());
        self.dirty = true;
        self.say_limited(host, until);
    }

    fn say_limited(&mut self, host: &str, until: DateTime<Utc>) {
        if self.limited.iter().any(|h| h == host) {
            return;
        }
        self.limited.push(host.to_string());
        self.notes.push(format!(
            "{} is limiting requests from this computer; this app will not ask again before {}",
            host_name(host),
            clock(until)
        ));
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
        let host = host_of(url);
        let recently = cached.as_ref().is_some_and(|e| {
            DateTime::parse_from_rfc3339(&e.fetched_at).is_ok_and(|t| {
                (self.now - t.with_timezone(&Utc)).num_seconds() < MIN_RECHECK_SECONDS
            })
        });
        // A host that said "slow down" is left alone until the time it named, however often the person looks again.
        let blocked = self.cache.limited_until(&host, self.now);
        if let Some(until) = blocked {
            self.say_limited(&host, until);
        }
        let ask = self.mode == Mode::Refresh
            && !(immutable && cached.is_some())
            && !recently
            && blocked.is_none();
        if ask {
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
                Ok(Fetched::Limited {
                    retry_after_secs,
                    reset_epoch,
                }) => {
                    self.failed += 1;
                    self.limit(&host, retry_after_secs, reset_epoch);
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
        // The latest "try again at" among the hosts still waiting.
        let waiting = self
            .cache
            .limits
            .keys()
            .filter_map(|host| {
                self.cache
                    .limited_until(host, self.now)
                    .map(|until| (host.clone(), until))
            })
            .max_by_key(|(_, until)| *until);
        let limited_hit = !self.limited.is_empty();
        let state = match self.mode {
            Mode::CacheOnly if self.used == 0 => "not_checked",
            Mode::CacheOnly => "cached",
            Mode::Refresh if limited_hit && self.answered == 0 => "limited",
            Mode::Refresh if self.requests > 0 && self.failed == 0 && !limited_hit => "checked",
            Mode::Refresh if self.requests == 0 && self.used > 0 && !limited_hit => "checked",
            Mode::Refresh if self.answered > 0 => "partial",
            Mode::Refresh => "offline",
        };
        let age = age_seconds.map(ago);
        let retry = waiting.as_ref().map(|(host, until)| {
            format!(
                "{} is limiting requests from this computer. Try again at {}",
                host_name(host),
                clock(*until)
            )
        });
        let message = match (state, age.as_deref()) {
            ("checked", Some(age)) if age != "just now" => format!("Checked online {age}."),
            ("checked", _) => "Checked online just now.".to_string(),
            ("limited", Some(age)) => format!(
                "{}. The answers from the last time are shown ({age}).",
                retry.clone().unwrap_or_default()
            ),
            ("limited", None) => format!(
                "{}. Nothing was saved from an earlier look, so the newest versions are not known yet.",
                retry.clone().unwrap_or_default()
            ),
            ("partial", Some(age)) => match &retry {
                Some(retry) => format!("{retry}. Some answers are from the last time they could be read ({age})."),
                None => format!("Some online sources could not be reached; those answers are from the last time they could ({age})."),
            },
            ("partial", None) => "Some online sources could not be reached.".to_string(),
            ("cached", Some(age)) => match &retry {
                Some(retry) => format!("Not checked online this time; these answers were found {age}. {retry}."),
                None => format!("Not checked online this time; these answers were found {age}. Look again to check."),
            },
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
            limited_until: waiting.as_ref().map(|(_, until)| until.to_rfc3339()),
            limited_host: waiting.map(|(host, _)| host),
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
    /// The Nyx version the release ships with (Hekate releases only), from its title, its asset names or its notes: `hekate v6.5.5 and Nyx v1.9.5`.
    pub nyx: Option<Hos>,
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
                nyx: nyx_in_release(r),
            })
        })
        .collect();
    Some(notes)
}

/// Replaces the few entities a feed uses and drops tags, keeping line breaks where a block ended.
fn plain_text_of_html(escaped: &str) -> String {
    let html = escaped
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for c in html.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name = tag
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "br" | "p" | "li" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" | "div"
                ) {
                    out.push('\n');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    out
}

/// The releases of a GitHub `releases.atom` feed, newest first (GitHub's web feed is not part of the API allowance). A feed
/// cannot say which release is a pre-release, so callers use only tags that are plain versions. None when the text is not a feed.
pub fn parse_releases_atom(text: &str) -> Option<Vec<ReleaseNote>> {
    if !text.contains("<feed") {
        return None;
    }
    let notes: Vec<ReleaseNote> = text
        .split("<entry>")
        .skip(1)
        .filter_map(|entry| {
            let at = entry.find("/releases/tag/")? + "/releases/tag/".len();
            let tag: String = entry[at..]
                .chars()
                .take_while(|c| *c != '"' && *c != '<')
                .collect();
            let tag = urlencoding::decode(&tag).ok()?.into_owned();
            let tag = tag.trim().trim_start_matches('v').to_string();
            if tag.is_empty() {
                return None;
            }
            let published = between(entry, "<updated>", "</updated>")
                .map(|d| d.trim().chars().take(10).collect::<String>())
                .filter(|d| d.len() == 10);
            let title = between(entry, "<title>", "</title>").map(plain_text_of_html);
            let body = entry
                .find("<content")
                .and_then(|start| {
                    let after = &entry[start..];
                    let open = after.find('>')? + 1;
                    let close = after.find("</content>")?;
                    Some(plain_text_of_html(&after[open..close]))
                })
                .unwrap_or_default();
            let nyx = parse_nyx_version_text(title.as_deref().unwrap_or(""))
                .or_else(|| parse_nyx_version_text(&body));
            Some(ReleaseNote {
                tag,
                published,
                body,
                nyx,
            })
        })
        .collect();
    Some(notes)
}

/// The Nyx version named in a text: `hekate v6.5.5 and Nyx v1.9.5`, `hekate_ctcaer_6.5.5_Nyx_1.9.5.zip` (the first `Nyx` followed by a version).
pub fn parse_nyx_version_text(text: &str) -> Option<Hos> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("nyx") {
        let after = &lower[from + at + 3..];
        let start = after.find(|c: char| c.is_ascii_digit());
        // Only a few separator characters may sit between the word and its number (`_`, ` `, `v`).
        if let Some(start) = start.filter(|s| *s <= 3) {
            let token: String = after[start..]
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Some(v) = Hos::parse(token.trim_end_matches('.')) {
                return Some(v);
            }
        }
        from += at + 3;
    }
    None
}

/// The Nyx version of one release of a GitHub release list: its name, then its asset names, then its notes.
fn nyx_in_release(release: &serde_json::Value) -> Option<Hos> {
    release["name"]
        .as_str()
        .and_then(parse_nyx_version_text)
        .or_else(|| {
            release["assets"].as_array()?.iter().find_map(|a| {
                a["name"]
                    .as_str()
                    .filter(|n| n.to_ascii_lowercase().ends_with(".zip"))
                    .and_then(parse_nyx_version_text)
            })
        })
        .or_else(|| release["body"].as_str().and_then(parse_nyx_version_text))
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
    /// The Nyx version that release ships (the menu program in its `bootloader/sys/nyx.bin`); None when the release does not say.
    pub nyx: Option<Hos>,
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

/// What an app's latest release says (the tag as text: apps use free-form versions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRelease {
    pub tag: String,
    pub published: Option<String>,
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
    /// The Homebrew App Store catalogue (only when asked for), and which address answered (`appstore` or `mirror`).
    pub catalogue: Option<Catalogue>,
    pub catalogue_from: Option<&'static str>,
    /// The latest release of each app repository that was asked about (key: the repository in lower case).
    pub app_releases: BTreeMap<String, AppRelease>,
}

/// Which repositories have their latest release asked for, given the catalogue once it is known.
pub type RepoChooser<'a> = &'a dyn Fn(Option<&Catalogue>) -> Vec<String>;

/// What a look should also fetch besides the start-up files and the system software.
#[derive(Default)]
pub struct Wants<'a> {
    /// The Homebrew App Store catalogue.
    pub catalogue: bool,
    /// Which repositories (`owner/name`) have their latest release asked for, given the catalogue once it is known (the apps found
    /// on the cards that the catalogue does not carry).
    pub app_repos: Option<RepoChooser<'a>>,
}

/// One finished lookup, for a screen that shows "checked 12 of 48".
#[derive(Debug, Clone)]
pub struct Step {
    pub done: usize,
    pub total: usize,
    /// `official`, `atmosphere`, `hekate`, `firmware`, `catalogue` or `app:<repo>`.
    pub what: String,
    /// The lookup gave an answer (from the network or the cache).
    pub got: bool,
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

fn atom_url(repo: &str) -> String {
    format!("https://github.com/{repo}/releases.atom")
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
            && !owner.starts_with('.')
            && !name.starts_with('.')
            && !name.contains('/')
            && repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
    })
}

/// The stable-looking releases of a repository, newest first: GitHub's web feed first (it has no hourly allowance), the API as
/// the second choice, and the cached copy of either when neither answers.
fn releases(gate: &mut Gate, repo: &str, count: u8) -> Option<Vec<ReleaseNote>> {
    let non_empty = |text: &str, atom: bool| {
        let parsed = if atom {
            parse_releases_atom(text)
        } else {
            parse_release_notes(text)
        };
        parsed.is_some_and(|n| !n.is_empty())
    };
    gate.text(&atom_url(repo), &|text| non_empty(text, true), false)
        .and_then(|text| parse_releases_atom(&text))
        .filter(|notes| !notes.is_empty())
        .or_else(|| {
            gate.text(
                &releases_url(repo, count),
                &|text| non_empty(text, false),
                false,
            )
            .and_then(|text| parse_release_notes(&text))
            .filter(|notes| !notes.is_empty())
        })
}

/// The Homebrew App Store catalogue from its address (then its mirror), or the last good copy.
fn read_catalogue(gate: &mut Gate) -> (Option<Catalogue>, Option<&'static str>) {
    for (url, name) in [
        (catalog::CATALOGUE_URL, "appstore"),
        (catalog::MIRROR_URL, "mirror"),
    ] {
        if let Some(found) = gate
            .text(
                url,
                &|text| catalog::parse_repo(text).is_some_and(|c| !c.packages.is_empty()),
                false,
            )
            .and_then(|text| catalog::parse_repo(&text))
            .filter(|c| !c.packages.is_empty())
        {
            return (Some(found), Some(name));
        }
    }
    (None, None)
}

/// The catalogue on its own (the app browser): one request at most, conditional, cached; offline the last copy is used.
#[derive(Debug, Clone)]
pub struct CatalogueFetch {
    pub catalogue: Option<Catalogue>,
    /// `appstore` or `mirror`.
    pub from: Option<&'static str>,
    pub online: OnlineState,
}

pub fn fetch_catalogue(
    source: &dyn OnlineSource,
    mode: Mode,
    cache_path: Option<&Path>,
    now: DateTime<Utc>,
) -> CatalogueFetch {
    let cache = cache_path
        .map(OnlineCache::load)
        .unwrap_or_else(OnlineCache::empty);
    let mut gate = Gate::new(source, mode, cache, now);
    let (catalogue, from) = read_catalogue(&mut gate);
    CatalogueFetch {
        catalogue,
        from,
        online: gate.finish(cache_path),
    }
}

/// One of Atmosphere's source headers at `tag` (a file at a release tag never changes: a cached copy is used without asking).
fn ams_header(gate: &mut Gate, tag: &str, file: &str, immutable: bool) -> Option<String> {
    gate.text(
        &raw_url(ATMOSPHERE_REPO, tag, file),
        &|text| {
            parse_ams_api_version(text).is_some()
                || parse_ams_target_firmware_current(text).is_some()
        },
        immutable,
    )
}

/// Asks (or reads the cache for) every online fact. `firmware_repo` is the firmware source (`owner/name`).
pub fn collect(
    source: &dyn OnlineSource,
    mode: Mode,
    cache_path: Option<&Path>,
    now: DateTime<Utc>,
    firmware_repo: &str,
) -> Latest {
    collect_with(
        source,
        mode,
        cache_path,
        now,
        firmware_repo,
        &Wants::default(),
        &mut |_| {},
    )
}

/// Like [`collect`], and also the catalogue and the latest release of the asked repositories; `step` is told after every lookup.
pub fn collect_with(
    source: &dyn OnlineSource,
    mode: Mode,
    cache_path: Option<&Path>,
    now: DateTime<Utc>,
    firmware_repo: &str,
    wants: &Wants<'_>,
    step: &mut dyn FnMut(&Step),
) -> Latest {
    let cache = cache_path
        .map(OnlineCache::load)
        .unwrap_or_else(OnlineCache::empty);
    let mut gate = Gate::new(source, mode, cache, now);
    let total = std::cell::Cell::new(4 + usize::from(wants.catalogue));
    let done = std::cell::Cell::new(0usize);
    let mut tick = |what: &str, got: bool| {
        done.set(done.get() + 1);
        step(&Step {
            done: done.get(),
            total: total.get(),
            what: what.to_string(),
            got,
        });
    };

    // 1. The newest official system software.
    let official = gate
        .text(
            NINUPDATES_FEED,
            &|text| parse_ninupdates_feed(text).is_some(),
            false,
        )
        .and_then(|text| parse_ninupdates_feed(&text));
    tick("official", official.is_some());

    // 2. The Homebrew App Store catalogue (the one place that names Hekate's version without GitHub, and every app's).
    let (mut catalogue, mut catalogue_from) = (None, None);
    if wants.catalogue {
        (catalogue, catalogue_from) = read_catalogue(&mut gate);
        tick("catalogue", catalogue.is_some());
    }

    // 3. The latest Atmosphere and what it supports.
    let ams_notes = releases(&mut gate, ATMOSPHERE_REPO, 5)
        .and_then(|notes| notes.into_iter().find(|n| Hos::parse(&n.tag).is_some()));
    const API_H: &str = "libraries/libvapours/include/vapours/ams/ams_api_version.h";
    const TARGET_H: &str = "libraries/libvapours/include/vapours/ams/ams_target_firmware.h";
    let atmosphere = match ams_notes {
        Some(release) => {
            let tag = release.tag.clone();
            let api = ams_header(&mut gate, &tag, API_H, true)
                .and_then(|text| parse_ams_api_version(&text));
            let target = ams_header(&mut gate, &tag, TARGET_H, true)
                .and_then(|text| parse_ams_target_firmware_current(&text));
            let release_hos = Hos::parse(&tag);
            let facts = match (&api, target) {
                (Some(api), Some(target)) => Some((
                    api.release,
                    api.supports_up_to.min(target),
                    format!("ams_api_version.h@{tag}"),
                    api.supports_up_to != target,
                )),
                (Some(api), None) => Some((
                    api.release,
                    api.supports_up_to,
                    format!("ams_api_version.h@{tag}"),
                    false,
                )),
                (None, Some(target)) => {
                    release_hos.map(|r| (r, target, format!("ams_target_firmware.h@{tag}"), false))
                }
                (None, None) => {
                    let (_, highest) = firmware::support_notes(&release.body);
                    release_hos
                        .zip(highest.as_deref().and_then(Hos::parse))
                        .map(|(r, supports)| (r, supports, "release_notes".to_string(), false))
                }
            };
            facts.map(
                |(rel, supports_up_to, read_from, headers_disagree)| AtmosphereLatest {
                    release: rel,
                    published: release.published.clone(),
                    supports_up_to,
                    read_from,
                    headers_disagree,
                },
            )
        }
        // No release list at all (GitHub is limiting and nothing is cached): the header on the main branch names the release.
        None => ams_header(&mut gate, "master", API_H, false)
            .and_then(|text| parse_ams_api_version(&text))
            .map(|api| AtmosphereLatest {
                release: api.release,
                published: None,
                supports_up_to: api.supports_up_to,
                read_from: "ams_api_version.h@master".to_string(),
                headers_disagree: false,
            }),
    };
    tick("atmosphere", atmosphere.is_some());

    // 4. Hekate: the latest release and what each recent release supports (release notes), else the catalogue's version.
    let hekate_notes: Vec<ReleaseNote> = releases(&mut gate, HEKATE_REPO, 10)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| Hos::parse(&n.tag).is_some())
        .collect();
    let hekate_releases: Vec<(Hos, Option<Hos>)> = hekate_notes
        .iter()
        .filter_map(|n| Some((Hos::parse(&n.tag)?, parse_hekate_support(&n.body))))
        .collect();
    let hekate = hekate_notes
        .first()
        .and_then(|n| {
            Some(HekateLatest {
                release: Hos::parse(&n.tag)?,
                published: n.published.clone(),
                nyx: n.nyx,
                supports_up_to: parse_hekate_support(&n.body),
                read_from: "release_notes",
            })
        })
        .or_else(|| {
            let package = catalogue.as_ref()?.find("hekate")?;
            Some(HekateLatest {
                release: Hos::parse(&package.version)?,
                published: package.updated.clone(),
                nyx: None,
                supports_up_to: None,
                read_from: "appstore",
            })
        });
    tick("hekate", hekate.is_some());

    // 5. The firmware source's catalogue (key files are filtered out by `releases_from_metadata`). Only GitHub's API lists the
    // archives' digests, so this is the one place the API is the first choice; the cache keeps the verdict working when it is limited.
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
    tick("firmware", catalog.is_some());

    // 6. The apps found on the cards whose latest version the catalogue does not carry.
    let mut app_releases = BTreeMap::new();
    let app_repos = wants
        .app_repos
        .map(|which| which(catalogue.as_ref()))
        .unwrap_or_default();
    total.set(total.get() + app_repos.len());
    for app_repo in &app_repos {
        let found = if valid_repo(app_repo) {
            releases(&mut gate, app_repo, 5).and_then(|notes| {
                notes
                    .into_iter()
                    .find(|n| !n.tag.is_empty())
                    .map(|n| AppRelease {
                        tag: n.tag,
                        published: n.published,
                    })
            })
        } else {
            None
        };
        tick(&format!("app:{app_repo}"), found.is_some());
        if let Some(found) = found {
            app_releases.insert(app_repo.to_ascii_lowercase(), found);
        }
    }

    let online = gate.finish(cache_path);
    Latest {
        official,
        atmosphere,
        hekate,
        hekate_releases,
        catalog,
        firmware_repo: repo.to_string(),
        online,
        catalogue,
        catalogue_from,
        app_releases,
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

    /// GitHub's `releases.atom` of Atmosphere (trimmed): the title is the release name, the tag is in the link, the notes are escaped HTML.
    const AMS_ATOM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en-US"><title>Release notes from Atmosphere</title>
<entry><id>tag:github.com,2008:Repository/1/1.12.2</id><updated>2026-11-11T00:09:15Z</updated>
<link rel="alternate" type="text/html" href="https://github.com/Atmosphere-NX/Atmosphere/releases/tag/1.12.2"/><title>atmosphère-1.12.2</title>
<content type="html">&lt;p&gt;Basic support was added for 23.5.0.&lt;/p&gt;</content></entry>
<entry><id>tag:github.com,2008:Repository/1/1.12.1</id><updated>2026-10-16T00:05:51Z</updated>
<link rel="alternate" type="text/html" href="https://github.com/Atmosphere-NX/Atmosphere/releases/tag/1.12.1"/><title>atmosphère-1.12.1</title>
<content type="html">&lt;p&gt;Support for 23.0.1.&lt;/p&gt;</content></entry></feed>"#;

    const HEKATE_ATOM: &str = r#"<feed xmlns="http://www.w3.org/2005/Atom">
<entry><updated>2026-11-11T17:43:29Z</updated><link rel="alternate" type="text/html" href="https://github.com/CTCaer/hekate/releases/tag/v6.5.5"/><title>hekate v6.5.5 and Nyx v1.9.5</title>
<content type="html">&lt;h3&gt;Latest HOS supported: 23.5.0&lt;/h3&gt;&lt;p&gt;hekate v6.5.5 changes&lt;/p&gt;</content></entry>
<entry><updated>2026-09-28T00:06:10Z</updated><link rel="alternate" type="text/html" href="https://github.com/CTCaer/hekate/releases/tag/v6.5.4"/><title>hekate v6.5.4</title>
<content type="html">&lt;h3&gt;Latest HOS supported: 23.0.1&lt;/h3&gt;</content></entry></feed>"#;

    /// A trimmed `repo.json` of the Homebrew App Store.
    const STORE: &str = r#"{"packages":[
      {"name":"hekate","title":"Hekate","version":"6.5.5","updated":"12/11/2026","url":"https://github.com/CTCaer/hekate"},
      {"name":"Checkpoint","title":"Checkpoint","version":"3.8.0","binary":"/switch/Checkpoint/Checkpoint.nro"}]}"#;

    /// A fake network that answers by address, counts every request and can be switched off.
    struct Fake {
        answers: BTreeMap<String, String>,
        requests: RefCell<Vec<String>>,
        offline: bool,
        etag: Option<&'static str>,
        /// Hosts (a part of the address) that answer "slow down", with the `Retry-After` they name.
        limited: Vec<(&'static str, Option<u64>, Option<i64>)>,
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
            answers.insert(atom_url(ATMOSPHERE_REPO), AMS_ATOM.to_string());
            answers.insert(atom_url(HEKATE_REPO), HEKATE_ATOM.to_string());
            answers.insert(
                releases_url(firmware::DEFAULT_FIRMWARE_REPO, 30),
                firmware_releases(),
            );
            Self {
                answers,
                requests: RefCell::new(Vec::new()),
                offline: false,
                etag: Some("\"v1\""),
                limited: Vec::new(),
            }
        }
        fn asked(&self, part: &str) -> usize {
            self.requests
                .borrow()
                .iter()
                .filter(|u| u.contains(part))
                .count()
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
            if let Some((_, retry_after, reset)) =
                self.limited.iter().find(|(part, _, _)| url.contains(part))
            {
                return Ok(Fetched::Limited {
                    retry_after_secs: *retry_after,
                    reset_epoch: *reset,
                });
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
            "six requests: the feed, the two release feeds, the two Atmosphere headers and the firmware list"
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
        // The two GitHub release feeds, the NinUpdates feed and the firmware list.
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
    fn the_releases_feed_gives_the_tag_the_date_and_the_notes_as_plain_text() {
        let notes = parse_releases_atom(AMS_ATOM).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].tag, "1.12.2");
        assert_eq!(notes[0].published.as_deref(), Some("2026-11-11"));
        assert!(
            notes[0]
                .body
                .contains("Basic support was added for 23.5.0.")
        );
        let hekate = parse_releases_atom(HEKATE_ATOM).unwrap();
        assert_eq!(hekate[0].tag, "6.5.5", "a leading v is dropped");
        assert_eq!(parse_hekate_support(&hekate[0].body), Some(Hos(23, 5, 0)));
        assert_eq!(parse_hekate_support(&hekate[1].body), Some(Hos(23, 0, 1)));
        assert!(parse_releases_atom("<html>not a feed</html>").is_none());
        assert_eq!(parse_releases_atom("<feed></feed>").unwrap().len(), 0);
    }

    #[test]
    fn github_is_asked_through_its_web_feed_not_its_api() {
        let fake = Fake::all();
        collect(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(fake.asked("api.github.com/repos/Atmosphere-NX"), 0);
        assert_eq!(fake.asked("api.github.com/repos/CTCaer"), 0);
        assert_eq!(fake.asked("releases.atom"), 2);
        // Only the firmware list (which carries the archives' digests) needs the API.
        assert_eq!(fake.asked("api.github.com"), 1);
    }

    #[test]
    fn when_the_feed_is_missing_the_api_answers_and_when_both_are_missing_the_main_branch_header_names_the_release()
     {
        let mut fake = Fake::all();
        fake.answers.remove(&atom_url(ATMOSPHERE_REPO));
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(latest.atmosphere.as_ref().unwrap().release, Hos(1, 12, 2));
        assert!(fake.asked("api.github.com/repos/Atmosphere-NX") >= 1);
        // Neither feed nor API: the header on the main branch is read.
        fake.answers.remove(&releases_url(ATMOSPHERE_REPO, 5));
        fake.answers.insert(
            raw_url(
                ATMOSPHERE_REPO,
                "master",
                "libraries/libvapours/include/vapours/ams/ams_api_version.h",
            ),
            AMS_API.to_string(),
        );
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let ams = latest.atmosphere.unwrap();
        assert_eq!(
            (ams.release, ams.supports_up_to),
            (Hos(1, 12, 2), Hos(23, 5, 0))
        );
        assert_eq!(ams.read_from, "ams_api_version.h@master");
    }

    #[test]
    fn a_host_that_says_slow_down_is_left_alone_until_the_time_it_named_and_the_verdict_keeps_working()
     {
        let mut fake = Fake::all();
        let cache = temp_cache("limited");
        collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T10:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        // Four hours later every GitHub address says "slow down" for two hours; NinUpdates still answers.
        fake.limited = vec![("github", Some(7200), None)];
        fake.requests.borrow_mut().clear();
        let latest = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T14:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        // The last good answers still give the verdict's inputs.
        assert_eq!(latest.official.as_ref().unwrap().version, Hos(23, 5, 0));
        assert_eq!(
            latest.atmosphere.as_ref().unwrap().supports_up_to,
            Hos(23, 5, 0)
        );
        assert_eq!(latest.hekate.as_ref().unwrap().release, Hos(6, 5, 5));
        assert_eq!(latest.online.state, "partial");
        let until =
            DateTime::parse_from_rfc3339(latest.online.limited_until.as_deref().unwrap()).unwrap();
        assert_eq!(
            until.with_timezone(&Utc),
            at("2026-11-28T16:00:00Z"),
            "Retry-After is respected"
        );
        assert!(
            latest
                .online
                .notes
                .iter()
                .any(|n| n.contains("GitHub is limiting requests")
                    && n.contains("will not ask again before"))
        );
        assert!(
            latest.online.message.contains("Try again at"),
            "{}",
            latest.online.message
        );
        // GitHub was asked once per host before the first "slow down" and never again after it (no hammering).
        let github_asked = fake.asked("github");
        assert!(github_asked <= 2, "{github_asked}");
        // Ten minutes later: no GitHub request at all; the answers come from the cache and the age is said.
        fake.requests.borrow_mut().clear();
        let again = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T14:10:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(fake.asked("github"), 0);
        assert_eq!(again.atmosphere.as_ref().unwrap().release, Hos(1, 12, 2));
        assert!(again.online.limited_until.is_some());
        // Not asked at all (the person did not press Look again): the cache says the same, plainly.
        let quiet = collect(
            &fake,
            Mode::CacheOnly,
            Some(&cache),
            at("2026-11-28T14:11:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(quiet.online.state, "cached");
        assert!(
            quiet.online.limited_until.is_some() && quiet.online.message.contains("Try again at")
        );
        // After the time has passed GitHub is asked again.
        fake.limited.clear();
        fake.requests.borrow_mut().clear();
        let later = collect(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T16:30:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert!(fake.asked("github") > 0);
        assert_eq!(later.online.state, "checked");
        assert!(later.online.limited_until.is_none());
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn when_every_source_is_limited_and_nothing_is_cached_the_state_is_limited_and_claims_nothing()
    {
        let mut fake = Fake::all();
        fake.limited = vec![("github", None, None), ("yls8", None, None)];
        let none = temp_cache("limited-empty");
        let latest = collect(
            &fake,
            Mode::Refresh,
            Some(&none),
            at("2026-11-28T14:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(latest.online.state, "limited");
        assert!(
            latest.official.is_none() && latest.atmosphere.is_none() && latest.hekate.is_none()
        );
        // No time named: the default wait is used (a short, remembered one).
        let until =
            DateTime::parse_from_rfc3339(latest.online.limited_until.as_deref().unwrap()).unwrap();
        assert_eq!(until.with_timezone(&Utc), at("2026-11-28T14:30:00Z"));
        assert!(
            latest
                .online
                .message
                .contains("Nothing was saved from an earlier look"),
            "{}",
            latest.online.message
        );
        let _ = std::fs::remove_dir_all(none.parent().unwrap());
    }

    #[test]
    fn a_rate_limit_reset_time_is_used_when_there_is_no_retry_after_and_is_capped() {
        let mut fake = Fake::all();
        let now = at("2026-11-28T14:00:00Z");
        fake.limited = vec![("github", None, Some(now.timestamp() + 1500))];
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            now,
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let until =
            DateTime::parse_from_rfc3339(latest.online.limited_until.as_deref().unwrap()).unwrap();
        assert_eq!(
            until.with_timezone(&Utc),
            now + chrono::Duration::seconds(1500)
        );
        // A host that names a week is asked again after a day at most.
        fake.limited = vec![("github", Some(7 * 86_400), None)];
        let latest = collect(
            &fake,
            Mode::Refresh,
            None,
            now,
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        let until =
            DateTime::parse_from_rfc3339(latest.online.limited_until.as_deref().unwrap()).unwrap();
        assert_eq!(
            until.with_timezone(&Utc),
            now + chrono::Duration::seconds(86_400)
        );
    }

    #[test]
    fn pressing_look_again_twice_in_a_row_asks_the_network_once() {
        let fake = Fake::all();
        let cache = temp_cache("twice");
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
            at("2026-11-28T18:00:30Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
        );
        assert_eq!(
            fake.count(),
            first,
            "answers confirmed seconds ago are not asked again"
        );
        assert_eq!(again.online.state, "checked");
        assert_eq!(again.official.as_ref().unwrap().version, Hos(23, 5, 0));
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn the_catalogue_and_the_latest_release_of_chosen_apps_are_read_with_progress_and_hekate_falls_back_to_the_store()
     {
        let mut fake = Fake::all();
        fake.answers
            .insert(catalog::CATALOGUE_URL.to_string(), STORE.to_string());
        fake.answers.insert(
            atom_url("NaGaa95/sphaira"),
            "<feed><entry><updated>2026-11-01T00:00:00Z</updated><link href=\"https://github.com/NaGaa95/sphaira/releases/tag/v1.1.1\"/></entry></feed>".to_string(),
        );
        // The repositories asked about depend on the catalogue (the one the store carries is not asked about).
        let asked_for = |catalogue: Option<&Catalogue>| {
            assert_eq!(catalogue.map(|c| c.packages.len()), Some(2));
            vec!["NaGaa95/sphaira".to_string(), "../bad".to_string()]
        };
        let mut steps = Vec::new();
        let latest = collect_with(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
            &Wants {
                catalogue: true,
                app_repos: Some(&asked_for),
            },
            &mut |step| steps.push((step.done, step.total, step.what.clone(), step.got)),
        );
        assert_eq!(latest.catalogue.as_ref().unwrap().packages.len(), 2);
        assert_eq!(latest.catalogue_from, Some("appstore"));
        assert_eq!(latest.app_releases["nagaa95/sphaira"].tag, "1.1.1");
        assert!(
            !latest.app_releases.contains_key("../bad"),
            "an unsafe repository name is never asked about"
        );
        // Every lookup was announced, in order, and the total grew once the repositories were known.
        let names: Vec<&str> = steps.iter().map(|s| s.2.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "official",
                "catalogue",
                "atmosphere",
                "hekate",
                "firmware",
                "app:NaGaa95/sphaira",
                "app:../bad"
            ]
        );
        assert_eq!(steps.last().unwrap().0, steps.last().unwrap().1);
        assert!(steps.iter().map(|s| s.0).eq(1..=7));
        assert!(steps[0].3 && !steps[6].3);
        // Without any release notes Hekate's version still comes from the store.
        fake.answers.remove(&atom_url(HEKATE_REPO));
        fake.answers.remove(&releases_url(HEKATE_REPO, 10));
        let latest = collect_with(
            &fake,
            Mode::Refresh,
            None,
            at("2026-11-28T18:00:00Z"),
            firmware::DEFAULT_FIRMWARE_REPO,
            &Wants {
                catalogue: true,
                app_repos: None,
            },
            &mut |_| {},
        );
        let hekate = latest.hekate.unwrap();
        assert_eq!(
            (hekate.release, hekate.supports_up_to, hekate.read_from),
            (Hos(6, 5, 5), None, "appstore")
        );
    }

    #[test]
    fn the_catalogue_alone_is_one_request_cached_with_a_mirror_as_the_second_choice() {
        let mut fake = Fake::all();
        fake.answers
            .insert(catalog::MIRROR_URL.to_string(), STORE.to_string());
        let cache = temp_cache("catalogue");
        let first = fetch_catalogue(
            &fake,
            Mode::Refresh,
            Some(&cache),
            at("2026-11-28T18:00:00Z"),
        );
        assert_eq!(first.from, Some("mirror"), "the main address had no answer");
        assert_eq!(first.catalogue.unwrap().packages.len(), 2);
        // Not asked: the cached copy, with its age.
        let before = fake.count();
        let cached = fetch_catalogue(
            &fake,
            Mode::CacheOnly,
            Some(&cache),
            at("2026-11-28T20:00:00Z"),
        );
        assert_eq!(fake.count(), before);
        assert_eq!(cached.online.state, "cached");
        assert_eq!(cached.online.age_seconds, Some(7200));
        assert!(cached.catalogue.is_some());
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn the_old_cache_without_limits_still_loads() {
        let cache = temp_cache("oldcache");
        std::fs::write(
            &cache,
            r#"{"version":1,"entries":{"u":{"fetched_at":"2026-11-28T10:00:00Z","body":"y"}}}"#,
        )
        .unwrap();
        let loaded = OnlineCache::load(&cache);
        assert_eq!(loaded.entries.len(), 1);
        assert!(loaded.limits.is_empty());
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
