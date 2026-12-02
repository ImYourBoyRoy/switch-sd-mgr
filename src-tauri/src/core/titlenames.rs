// ./src-tauri/src/core/titlenames.rs
//! The parts of each game (base, update and every extra) with their numbers, sizes, state and, where it can be known, a name.
//! Operational Notes: the card stores no names for extra content (DLC): its control data belongs to the base game only, and
//! store names are store data. So a name has exactly three possible origins, tried in this order, and the JSON says which one
//! it was (`name_source`): `online` (an optional public title list, `blawar/titledb`'s `US.en.json`, fetched only when asked
//! to, cached on this computer, conditional requests; the app calls it the Game names list and `core::namesdb` owns when it is fetched),
//! `library` (the file name of a package in a scanned library folder that
//! holds exactly that one extra, a hint for people and never used to decide anything else) and, when neither knows, no name at
//! all: `name` is null and `label` is a plain stand-in such as `Extra 3 (…b003)`. Nothing is guessed and nothing is ever
//! called "Extra pack". The online list is one whole public file: no request names a title, a card or a person.
//! The part numbers come from the content's own title id: an add-on of application `0100XXXXXXXXY000` has the id
//! `0100XXXXXXXX(Y+1)NNN`, so `NNN` (the low 12 bits) is its index; when the ids do not follow that layout the number is its
//! position in id order. This file is read-only: nothing here writes a card.
use super::careonline::{Fetched, OnlineSource};
use super::titles::{App, Record};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Where the online title list is read from: a raw file of a public repository (MIT), on a host the downloader already approves.
pub const ONLINE_LIST_URL: &str =
    "https://raw.githubusercontent.com/blawar/titledb/master/US.en.json";
/// The most text the list may hold after decompression (the real file is about 90 MB).
pub const ONLINE_LIST_MAX_BYTES: u64 = 192 * 1024 * 1024;
/// A cached list confirmed more recently than this is used without asking again, unless the caller forces a look (one day: an up to date list
/// then costs one tiny conditional request a day).
pub const MAX_AGE_SECONDS: i64 = 24 * 3600;
/// The cache layout: 2 adds the publishers, the picture hashes and the date the list last changed. Version 1 files still read (names only) and
/// are replaced by the next look, which then ignores their validators.
const CACHE_VERSION: u32 = 2;
/// A new list with fewer titles than this, or fewer than half of the old one, is not a list: it is never kept. (The real list holds about 29 000
/// titles with a name; the tests use tiny lists.)
#[cfg(not(test))]
const MIN_TITLES: usize = 1000;
#[cfg(test)]
const MIN_TITLES: usize = 1;
/// Where a title's picture is kept by the public list (a 64-digit hash and `.jpg`).
pub const PICTURE_HOST_PREFIX: &str = "https://img-eshop.cdn.nintendo.net/i/";

pub const SOURCE_CARD: &str = "card";
pub const SOURCE_ONLINE: &str = "online";
pub const SOURCE_LIBRARY: &str = "library";

// ---------------------------------------------------------------------------------------------
// The parts of a game

/// One record of a game as the panel shows it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PartRow {
    pub title_id: String,
    /// `application`, `patch` (update), `add-on` (extra) or `other`.
    pub kind: &'static str,
    /// Extras only: the number shown ("Extra 3"): the index in the title id when it follows the add-on layout and is unique
    /// among this game's extras, otherwise the position in id order.
    pub number: Option<u32>,
    /// Extras only: the position (1 based) in id order.
    pub ordinal: Option<u32>,
    /// Extras only: the low 12 bits of the id when the id follows the add-on layout of this game (`NNN` of `...(Y+1)NNN`).
    pub id_index: Option<u32>,
    /// `…b003`: the end of the id, enough to tell extras apart.
    pub short_id: String,
    pub version: u32,
    /// Updates only: the release number (`version >> 16`).
    pub release: Option<u32>,
    pub size_bytes: u64,
    /// `installed`, `archived` (no files, the console keeps the entry), `not_listed` (files present but the content database
    /// does not list them) or `unknown` (the database could not be read).
    pub state: &'static str,
    /// `console` or `card`: where the files are.
    pub storage: &'static str,
    pub in_content_db: Option<bool>,
    pub has_ticket: bool,
    /// The name, when one is known.
    pub name: Option<String>,
    /// `card`, `online` or `library` when `name` is set.
    pub name_source: Option<&'static str>,
    /// Always set: the name, or a plain stand-in (`Extra 3 (…b003)`).
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct ExtrasSummary {
    pub count: usize,
    pub installed: usize,
    pub archived: usize,
    /// Size of the extras that have files.
    pub size_bytes: u64,
    pub on_card: usize,
    pub on_console: usize,
    /// How many extras have a name from a source.
    pub named: usize,
}

/// The parts of one application.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct AppParts {
    pub base: Option<PartRow>,
    /// The newest update record.
    pub update: Option<PartRow>,
    /// Every extra, in id order.
    pub extras: Vec<PartRow>,
    pub extras_summary: ExtrasSummary,
    /// Anything else the console keeps for the application (a second update record, an unknown kind).
    pub other: Vec<PartRow>,
}

/// A source of names, asked by title id (16 lower-case hex digits).
pub trait NameBook {
    fn name_of(&self, title_id: &str) -> Option<(String, &'static str)>;
}

/// A game the local caches know: its name, where the name came from and a picture when one is cached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownGame {
    pub name: String,
    /// `online` (the optional online list already on this computer) or `library` (the library's file names).
    pub source: &'static str,
    pub icon: Option<PathBuf>,
}

/// THE hook for the Game names database: resolves a game's title id to a name and a picture from what this computer already has, never from the
/// network and never from the card. Today the sources are the cached online name list and the library's file names; the picture is
/// `<icon_dir>/known/<title id>.jpg` (or `.png`) when one was cached. The database that will fill these caches plugs in here and nowhere else.
pub fn resolve_known_game(title_id: &str, names: &Names, icon_dir: &Path) -> Option<KnownGame> {
    let id = title_id.to_ascii_lowercase();
    let (name, source) = names.name_of(&id)?;
    let icon = known_picture(&id, icon_dir);
    Some(KnownGame { name, source, icon })
}

/// The picture of a game kept from the Game names database (`<icon_dir>/known/<title id>.jpg`, or `.png`), if one is. Local only.
pub fn known_picture(title_id: &str, icon_dir: &Path) -> Option<PathBuf> {
    let id = title_id.to_ascii_lowercase();
    ["jpg", "png"]
        .iter()
        .map(|ext| icon_dir.join("known").join(format!("{id}.{ext}")))
        .find(|p| p.is_file())
}

/// No names known: every extra gets its stand-in.
pub struct NoNames;

impl NameBook for NoNames {
    fn name_of(&self, _title_id: &str) -> Option<(String, &'static str)> {
        None
    }
}

/// The online list (when the caller allows it) first, then the library's file names.
#[derive(Default, Clone)]
pub struct Names {
    online: Option<Arc<BTreeMap<String, String>>>,
    library: Arc<BTreeMap<String, String>>,
}

impl Names {
    pub fn new(
        online: Option<Arc<BTreeMap<String, String>>>,
        library: Arc<BTreeMap<String, String>>,
    ) -> Self {
        Self { online, library }
    }

    pub fn online_count(&self) -> usize {
        self.online.as_ref().map_or(0, |m| m.len())
    }

    pub fn library_count(&self) -> usize {
        self.library.len()
    }
}

impl NameBook for Names {
    fn name_of(&self, title_id: &str) -> Option<(String, &'static str)> {
        let id = title_id.to_ascii_lowercase();
        if let Some(name) = self.online.as_ref().and_then(|m| m.get(&id)) {
            return Some((name.clone(), SOURCE_ONLINE));
        }
        self.library
            .get(&id)
            .map(|name| (name.clone(), SOURCE_LIBRARY))
    }
}

fn id_value(id: &str) -> Option<u64> {
    u64::from_str_radix(id, 16).ok()
}

/// `…b003` for `01005d100807b003`.
pub fn short_id(title_id: &str) -> String {
    let tail: String = title_id
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{}", tail.to_ascii_lowercase())
}

/// The index of an add-on in its application's layout: an add-on of application `...Y000` is `...(Y+1)NNN`, so
/// `NNN` is the index. None when the id does not follow that layout for this application.
pub fn addon_index(application_id: &str, title_id: &str) -> Option<u32> {
    let app = id_value(application_id)?;
    let id = id_value(title_id)?;
    ((id >> 12) == (app >> 12).wrapping_add(1) && (id >> 12) != 0).then_some((id & 0xfff) as u32)
}

fn storage_of(record: &Record) -> &'static str {
    if record.storage.contains("sd") {
        "card"
    } else {
        "console"
    }
}

fn state_of(record: &Record) -> &'static str {
    if record.is_hollow() {
        "archived"
    } else if !record.contents.is_empty() {
        if record.in_content_db == Some(false) {
            "not_listed"
        } else {
            "installed"
        }
    } else if record.in_content_db == Some(true) {
        "installed"
    } else {
        "unknown"
    }
}

fn row(record: &Record) -> PartRow {
    let release = (record.kind == "patch").then_some(record.version >> 16);
    PartRow {
        title_id: record.title_id.clone(),
        kind: record.kind,
        number: None,
        ordinal: None,
        id_index: None,
        short_id: short_id(&record.title_id),
        version: record.version,
        release,
        size_bytes: record.contents.iter().map(|c| c.size).sum(),
        state: state_of(record),
        storage: storage_of(record),
        in_content_db: record.in_content_db,
        has_ticket: record.ticket.is_some(),
        name: None,
        name_source: None,
        label: String::new(),
    }
}

/// The stand-in label of an extra with no known name: "Extra 3 (…b003)".
pub fn extra_standin(number: u32, short_id: &str) -> String {
    format!("Extra {number} ({short_id})")
}

/// Builds the parts of one application. `base_name` is the name from the card's own control data (the base game's), with
/// `base_name_source` saying which kind of name it is; extras are named from `names` only.
pub fn describe(app: &App, base_name: Option<&str>, names: &dyn NameBook) -> AppParts {
    let mut parts = AppParts::default();
    let mut records: Vec<&Record> = app.records.iter().collect();
    records.sort_by(|a, b| {
        (id_value(&a.title_id), &a.title_id).cmp(&(id_value(&b.title_id), &b.title_id))
    });
    let mut extras: Vec<(PartRow, Option<u32>)> = Vec::new();
    for record in records {
        let mut r = row(record);
        match record.kind {
            "application" if parts.base.is_none() => {
                r.name = base_name.map(str::to_string);
                r.name_source = base_name.map(|_| SOURCE_CARD);
                r.label = base_name.unwrap_or("Game").to_string();
                parts.base = Some(r);
            }
            "patch" => {
                r.label = format!("Update {}", r.release.unwrap_or(0));
                match &parts.update {
                    Some(old) if old.version >= r.version => parts.other.push(r),
                    Some(_) => {
                        if let Some(old) = parts.update.replace(r) {
                            parts.other.push(old);
                        }
                    }
                    None => parts.update = Some(r),
                }
            }
            "add-on" => {
                let index = addon_index(&app.application_id, &record.title_id);
                extras.push((r, index));
            }
            _ => {
                r.label = short_id(&record.title_id);
                parts.other.push(r);
            }
        }
    }
    // The number: the id's own index when every extra has one and they are all different (and not zero), else the position.
    let indexes: Vec<u32> = extras.iter().filter_map(|(_, i)| *i).collect();
    let unique = {
        let mut sorted = indexes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.len() == extras.len() && indexes.len() == extras.len() && !sorted.contains(&0)
    };
    for (position, (mut r, index)) in extras.into_iter().enumerate() {
        let ordinal = position as u32 + 1;
        r.ordinal = Some(ordinal);
        r.id_index = index;
        let number = if unique {
            index.unwrap_or(ordinal)
        } else {
            ordinal
        };
        r.number = Some(number);
        if let Some((name, source)) = names.name_of(&r.title_id) {
            r.label = name.clone();
            r.name = Some(name);
            r.name_source = Some(source);
        } else {
            r.label = extra_standin(number, &r.short_id);
        }
        parts.extras.push(r);
    }
    let summary = &mut parts.extras_summary;
    for r in &parts.extras {
        summary.count += 1;
        if r.state == "archived" {
            summary.archived += 1;
        } else {
            summary.installed += 1;
            summary.size_bytes += r.size_bytes;
        }
        if r.storage == "card" {
            summary.on_card += 1;
        } else {
            summary.on_console += 1;
        }
        if r.name.is_some() {
            summary.named += 1;
        }
    }
    parts
}

// ---------------------------------------------------------------------------------------------
// Names from the library's file names

/// "Game - Expansion Pass [01005D100807B001][v0]" becomes "Game - Expansion Pass": the bracketed and parenthesised tags are
/// dropped, spaces tidied. None when nothing readable is left or what is left is only an id.
pub fn clean_file_name(hint: &str) -> Option<String> {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in hint.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let out = out
        .trim_matches(|c: char| c == '-' || c == '_' || c == '.' || c.is_whitespace())
        .to_string();
    let only_id = out.len() == 16 && out.chars().all(|c| c.is_ascii_hexdigit());
    if out.is_empty() || only_id {
        None
    } else {
        Some(out.chars().take(120).collect())
    }
}

/// Names for extras from a scanned library: a package that holds exactly one title, an add-on, lends its file name to that
/// title. A package with several titles (a bundle, a cartridge image) says nothing about which part is which, so it is skipped.
pub fn library_names(index: &super::library::LibraryIndex) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for package in index.packages.values() {
        if package.error.is_some() || package.titles.len() != 1 {
            continue;
        }
        let title = &package.titles[0];
        if title.kind != "add-on" {
            continue;
        }
        let Some(name) = clean_file_name(&package.display_hint) else {
            continue;
        };
        // `packages` is ordered by path, so the first package for an id wins, the same on every run.
        out.entry(title.title_id.to_ascii_lowercase())
            .or_insert(name);
    }
    out
}

type LibraryCacheSlot = Mutex<
    Option<(
        PathBuf,
        std::time::SystemTime,
        u64,
        Arc<BTreeMap<String, String>>,
    )>,
>;
static LIBRARY_CACHE: LibraryCacheSlot = Mutex::new(None);

/// The library's names, read from its index file (cached in memory until the file changes). A missing or unreadable index is
/// an empty list.
pub fn library_names_from(index_path: &Path) -> Arc<BTreeMap<String, String>> {
    let Ok(meta) = std::fs::metadata(index_path) else {
        return Arc::default();
    };
    let stamp = (meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len());
    if let Ok(slot) = LIBRARY_CACHE.lock()
        && let Some((path, modified, len, names)) = slot.as_ref()
        && path == index_path
        && (*modified, *len) == stamp
    {
        return names.clone();
    }
    let names = Arc::new(
        super::library::LibraryIndex::load(index_path)
            .map(|index| library_names(&index))
            .unwrap_or_default(),
    );
    if let Ok(mut slot) = LIBRARY_CACHE.lock() {
        *slot = Some((index_path.to_path_buf(), stamp.0, stamp.1, names.clone()));
    }
    names
}

// ---------------------------------------------------------------------------------------------
// The online list and its cache

/// The cache file (`title-names.json` in the cache folder): only what the engine uses, not the whole public file.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct OnlineCache {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub source: String,
    /// When the list was last confirmed current (RFC 3339).
    #[serde(default)]
    pub fetched_at: String,
    /// When the list last CHANGED (the day this computer got the copy it holds, RFC 3339); empty in a version 1 file.
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    /// Title id (16 lower-case hex digits) -> name.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Title id -> publisher (only the titles that have one).
    #[serde(default)]
    pub publishers: BTreeMap<String, String>,
    /// Title id -> the 64-digit hash of its picture on the public image host (only the titles that have one). A hash, never a URL: the only
    /// address the app ever builds from it is `PICTURE_HOST_PREFIX` + hash + `.jpg`.
    #[serde(default)]
    pub pictures: BTreeMap<String, String>,
}

impl OnlineCache {
    /// Reads the cache; a missing, damaged or foreign file is no cache.
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let cache: Self = serde_json::from_str(&text).ok()?;
        ((1..=CACHE_VERSION).contains(&cache.version) && !cache.names.is_empty()).then_some(cache)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        super::utils::atomic_write(path, text.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn age_seconds(&self, now: DateTime<Utc>) -> Option<i64> {
        DateTime::parse_from_rfc3339(&self.fetched_at)
            .ok()
            .map(|t| (now - t.with_timezone(&Utc)).num_seconds().max(0))
    }
}

#[derive(Deserialize)]
struct ListEntry {
    #[serde(default)]
    id: Option<serde_json::Value>,
    #[serde(default)]
    name: Option<serde_json::Value>,
    #[serde(default)]
    publisher: Option<serde_json::Value>,
    #[serde(default, rename = "iconUrl")]
    icon_url: Option<serde_json::Value>,
}

/// What the public list gives for each title the app can use: the name, the publisher and the hash of the picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Database {
    pub names: BTreeMap<String, String>,
    pub publishers: BTreeMap<String, String>,
    pub pictures: BTreeMap<String, String>,
}

/// The picture hash in an address of the public image host (`PICTURE_HOST_PREFIX` + 64 hex digits + `.jpg`); any other address gives none.
fn picture_hash(url: &str) -> Option<String> {
    let hash = url
        .strip_prefix(PICTURE_HOST_PREFIX)?
        .strip_suffix(".jpg")?;
    (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
}

/// The public list has several entries for one title id (the game, its bundles, its editions): the plain one is wanted. Ranks an entry: one with a
/// publisher, not a bundle or an edition, and the shortest name wins.
fn entry_rank(name: &str, has_publisher: bool) -> (bool, bool, std::cmp::Reverse<usize>) {
    let lower = name.to_ascii_lowercase();
    let extra = lower.contains("bundle")
        || lower.contains("edition")
        || lower.contains("+ ")
        || lower.contains(" - ")
        || lower.contains(" – ");
    (
        has_publisher,
        !extra,
        std::cmp::Reverse(name.chars().count()),
    )
}

/// Reads the public list's text (`{ "<nsuId>": { "id": "0100…", "name": "…", "publisher": …, "iconUrl": …, ... }, ... }`) into what the app uses.
/// Entries without a 16-digit id or without a name are skipped; a text that is not that object is an error (so a page of an error never
/// replaces a good list).
pub fn parse_database(text: &str) -> Result<Database, String> {
    let entries: BTreeMap<String, ListEntry> = serde_json::from_str(text)
        .map_err(|e| format!("the list is not the expected JSON: {e}"))?;
    type Best = (
        (bool, bool, std::cmp::Reverse<usize>),
        String,
        Option<String>,
        Option<String>,
    );
    let mut best: BTreeMap<String, Best> = BTreeMap::new();
    for entry in entries.into_values() {
        let (Some(serde_json::Value::String(id)), Some(serde_json::Value::String(name))) =
            (entry.id, entry.name)
        else {
            continue;
        };
        let id = id.trim().to_ascii_lowercase();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if id.len() != 16 || !id.chars().all(|c| c.is_ascii_hexdigit()) || name.is_empty() {
            continue;
        }
        let publisher = match entry.publisher {
            Some(serde_json::Value::String(p)) => {
                Some(p.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|p| !p.is_empty())
            }
            _ => None,
        };
        let picture = match entry.icon_url {
            Some(serde_json::Value::String(url)) => picture_hash(url.trim()),
            _ => None,
        };
        let rank = entry_rank(&name, publisher.is_some());
        match best.get_mut(&id) {
            Some(current) if current.0 >= rank => {
                // A worse entry may still know the picture or the publisher the better one lacks.
                if current.2.is_none() {
                    current.2 = publisher;
                }
                if current.3.is_none() {
                    current.3 = picture;
                }
            }
            Some(current) => {
                let (old_publisher, old_picture) = (current.2.take(), current.3.take());
                *current = (
                    rank,
                    name,
                    publisher.or(old_publisher),
                    picture.or(old_picture),
                );
            }
            None => {
                best.insert(id, (rank, name, publisher, picture));
            }
        }
    }
    if best.is_empty() {
        return Err("the list holds no titles".to_string());
    }
    let mut database = Database::default();
    for (id, (_, name, publisher, picture)) in best {
        database.names.insert(id.clone(), name);
        if let Some(publisher) = publisher {
            database.publishers.insert(id.clone(), publisher);
        }
        if let Some(picture) = picture {
            database.pictures.insert(id, picture);
        }
    }
    Ok(database)
}

/// The names alone of [`parse_database`].
pub fn parse_online_list(text: &str) -> Result<BTreeMap<String, String>, String> {
    parse_database(text).map(|database| database.names)
}

type OnlineCacheSlot = Mutex<
    Option<(
        PathBuf,
        std::time::SystemTime,
        u64,
        Arc<BTreeMap<String, String>>,
    )>,
>;
static ONLINE_MEMORY: OnlineCacheSlot = Mutex::new(None);

/// The cached online names, read from the cache file (kept in memory until the file changes). Never touches the network.
pub fn cached_online_names(path: &Path) -> Option<Arc<BTreeMap<String, String>>> {
    let meta = std::fs::metadata(path).ok()?;
    let stamp = (meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len());
    if let Ok(slot) = ONLINE_MEMORY.lock()
        && let Some((p, modified, len, names)) = slot.as_ref()
        && p == path
        && (*modified, *len) == stamp
    {
        return Some(names.clone());
    }
    let cache = OnlineCache::load(path)?;
    let names = Arc::new(cache.names);
    if let Ok(mut slot) = ONLINE_MEMORY.lock() {
        *slot = Some((path.to_path_buf(), stamp.0, stamp.1, names.clone()));
    }
    Some(names)
}

/// How the online list stands, for the result and the screen's hint.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OnlineState {
    /// `off` (not asked to use it), `not_checked` (no list on this computer and none asked for), `cached` (the list on this
    /// computer was used, not asked for again), `fresh` (asked, but the list was confirmed less than a day ago), `checked` (asked
    /// and the source answered now) or `offline` (asked and nobody answered: the list on this computer, if any, is used).
    pub state: &'static str,
    pub source: &'static str,
    /// When the list was last confirmed current (RFC 3339).
    pub fetched_at: Option<String>,
    pub age_seconds: Option<i64>,
    /// How many titles with a name the list holds.
    pub titles_known: usize,
    /// Requests made now (0 or 1).
    pub requests: usize,
    /// True when the list on this computer changed during this call.
    pub changed: bool,
    pub message: String,
}

fn state_message(state: &str, age: Option<i64>, known: usize, note: Option<&str>) -> String {
    let age_text = age.map(|s| {
        let days = s / 86_400;
        if days >= 1 {
            format!("{days} day{} ago", if days == 1 { "" } else { "s" })
        } else {
            "today".to_string()
        }
    });
    match state {
        "off" => "The Game names list is not being used.".to_string(),
        "not_checked" => "The Game names list has not been downloaded yet.".to_string(),
        "cached" | "fresh" => format!(
            "Using the Game names list from this computer ({known} titles, checked {}).",
            age_text.unwrap_or_default()
        ),
        "checked" => format!("The Game names list is up to date ({known} titles)."),
        _ => format!(
            "Could not reach the Game names list{}{}.",
            note.map(|n| format!(" ({n})")).unwrap_or_default(),
            if known > 0 {
                format!("; using the copy from this computer ({known} titles)")
            } else {
                String::new()
            }
        ),
    }
}

/// The state of the list on this computer without asking anyone.
pub fn online_state_cached(path: &Path, now: DateTime<Utc>, use_it: bool) -> OnlineState {
    if !use_it {
        return OnlineState {
            state: "off",
            source: ONLINE_LIST_URL,
            fetched_at: None,
            age_seconds: None,
            titles_known: 0,
            requests: 0,
            changed: false,
            message: state_message("off", None, 0, None),
        };
    }
    match OnlineCache::load(path) {
        Some(cache) => {
            let age = cache.age_seconds(now);
            OnlineState {
                state: "cached",
                source: ONLINE_LIST_URL,
                fetched_at: Some(cache.fetched_at.clone()),
                age_seconds: age,
                titles_known: cache.names.len(),
                requests: 0,
                changed: false,
                message: state_message("cached", age, cache.names.len(), None),
            }
        }
        None => OnlineState {
            state: "not_checked",
            source: ONLINE_LIST_URL,
            fetched_at: None,
            age_seconds: None,
            titles_known: 0,
            requests: 0,
            changed: false,
            message: state_message("not_checked", None, 0, None),
        },
    }
}

/// Looks again at the Game names list: a cached list confirmed less than a day ago is left alone unless `force`; otherwise one
/// conditional request (a 304 only renews the date). A fresh answer that is not understood, or that is much smaller than the list already held,
/// is not kept, so a damaged answer never replaces a good list; the old copy stays in place until the new one has parsed and passed the checks
/// (the file is then replaced in one step). Offline, the list on this computer stays in use and the result says so.
pub fn refresh_online(
    path: &Path,
    source: &dyn OnlineSource,
    now: DateTime<Utc>,
    force: bool,
) -> OnlineState {
    let cache = OnlineCache::load(path);
    if let Some(cache) = &cache
        && !force
        && cache
            .age_seconds(now)
            .is_some_and(|age| age < MAX_AGE_SECONDS)
    {
        let age = cache.age_seconds(now);
        return OnlineState {
            state: "fresh",
            source: ONLINE_LIST_URL,
            fetched_at: Some(cache.fetched_at.clone()),
            age_seconds: age,
            titles_known: cache.names.len(),
            requests: 0,
            changed: false,
            message: state_message("fresh", age, cache.names.len(), None),
        };
    }
    let finish = |state: &'static str,
                  cache: Option<&OnlineCache>,
                  requests: usize,
                  changed: bool,
                  note: Option<String>| {
        let age = cache.and_then(|c| c.age_seconds(now));
        let titles = cache.map_or(0, |c| c.names.len());
        OnlineState {
            state,
            source: ONLINE_LIST_URL,
            fetched_at: cache.map(|c| c.fetched_at.clone()),
            age_seconds: age,
            titles_known: titles,
            requests,
            changed,
            message: state_message(state, age, titles, note.as_deref()),
        }
    };
    // A copy from before the publishers and pictures were kept has no use for its validators: the whole list is wanted once.
    let validators = cache.as_ref().filter(|c| c.version >= CACHE_VERSION);
    let result = source.fetch(
        ONLINE_LIST_URL,
        validators.and_then(|c| c.etag.as_deref()),
        validators.and_then(|c| c.last_modified.as_deref()),
    );
    match result {
        Ok(Fetched::NotModified) => match cache {
            Some(mut cache) => {
                cache.fetched_at = now.to_rfc3339();
                let note = cache.save(path).err();
                finish("checked", Some(&cache), 1, false, note)
            }
            None => finish(
                "offline",
                None,
                1,
                false,
                Some(
                    "the source said nothing changed, but nothing was kept from before".to_string(),
                ),
            ),
        },
        Ok(Fetched::Body {
            text,
            etag,
            last_modified,
        }) => match parse_database(&text) {
            Ok(database) => {
                let held = cache.as_ref().map_or(0, |c| c.names.len());
                if database.names.len() < MIN_TITLES || database.names.len() * 2 < held {
                    return finish(
                        "offline",
                        cache.as_ref(),
                        1,
                        false,
                        Some(format!(
                            "the new list holds only {} titles ({held} before), so it was not kept",
                            database.names.len()
                        )),
                    );
                }
                let changed = Some(&database.names) != cache.as_ref().map(|c| &c.names)
                    || Some(&database.pictures) != cache.as_ref().map(|c| &c.pictures);
                let updated_at = match (&cache, changed) {
                    (Some(old), false) if !old.updated_at.is_empty() => old.updated_at.clone(),
                    _ => now.to_rfc3339(),
                };
                let fresh = OnlineCache {
                    version: CACHE_VERSION,
                    source: ONLINE_LIST_URL.to_string(),
                    fetched_at: now.to_rfc3339(),
                    updated_at,
                    etag,
                    last_modified,
                    names: database.names,
                    publishers: database.publishers,
                    pictures: database.pictures,
                };
                match fresh.save(path) {
                    Ok(()) => finish("checked", Some(&fresh), 1, changed, None),
                    Err(error) => finish("offline", cache.as_ref(), 1, false, Some(error)),
                }
            }
            Err(error) => finish("offline", cache.as_ref(), 1, false, Some(error)),
        },
        Ok(Fetched::Limited { .. }) => finish(
            "offline",
            cache.as_ref(),
            1,
            false,
            Some("the host asked this app to wait before asking again".to_string()),
        ),
        Err(error) => finish("offline", cache.as_ref(), 1, false, Some(error)),
    }
}

// ---------------------------------------------------------------------------------------------
// Looking names up

/// The result of `title_names`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TitleNamesView {
    /// Title id -> where the name came from and the name, for the ids that were asked about and have one.
    pub names: BTreeMap<String, NamedTitle>,
    /// The asked ids with no name from any source.
    pub missing: Vec<String>,
    pub online: OnlineState,
    /// How many extras the library's file names name.
    pub library_titles_named: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NamedTitle {
    pub name: String,
    /// `online` or `library`.
    pub name_source: &'static str,
}

/// Names of the asked ids from `names`, sorted and deduplicated, with the ids nothing knows listed apart.
pub fn lookup(ids: &[String], names: &Names, online: OnlineState) -> TitleNamesView {
    let mut found = BTreeMap::new();
    let mut missing = Vec::new();
    for id in ids {
        let id = id.trim().to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        match names.name_of(&id) {
            Some((name, name_source)) => {
                found.insert(id, NamedTitle { name, name_source });
            }
            None => {
                if !missing.contains(&id) {
                    missing.push(id);
                }
            }
        }
    }
    TitleNamesView {
        names: found,
        missing,
        online,
        library_titles_named: names.library_count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::titles::{ContentRef, Ticket};
    use std::cell::RefCell;

    const APP: &str = "01005d100807a000";

    fn record(
        id: &str,
        kind: &'static str,
        version: u32,
        storage: &str,
        bytes: &[u64],
        db: Option<bool>,
    ) -> Record {
        Record {
            title_id: id.to_string(),
            version,
            kind,
            storage: storage.to_string(),
            in_content_db: db,
            contents: bytes
                .iter()
                .enumerate()
                .map(|(i, size)| ContentRef {
                    content_id: format!("{i:032x}"),
                    size: *size,
                    content_type: 2,
                })
                .collect(),
            ticket: None,
        }
    }

    fn app(records: Vec<Record>) -> App {
        App {
            application_id: APP.to_string(),
            registered_at: 0,
            records,
            listed_version: None,
            required_version: None,
        }
    }

    struct Fixed(BTreeMap<String, (String, &'static str)>);
    impl NameBook for Fixed {
        fn name_of(&self, id: &str) -> Option<(String, &'static str)> {
            self.0.get(id).cloned()
        }
    }

    #[test]
    fn the_add_on_index_comes_from_the_id_layout() {
        assert_eq!(addon_index(APP, "01005d100807b001"), Some(1));
        assert_eq!(addon_index(APP, "01005d100807b063"), Some(99));
        assert_eq!(
            addon_index(APP, "01005d100807c001"),
            None,
            "two blocks away"
        );
        assert_eq!(
            addon_index(APP, "01005d100807a800"),
            None,
            "an update's block"
        );
        assert_eq!(short_id("01005d100807b003"), "…b003");
    }

    #[test]
    fn every_extra_is_its_own_row_with_a_number_a_state_and_a_stand_in() {
        let a = app(vec![
            record(APP, "application", 0, "sd card", &[100], Some(true)),
            record(
                "01005d100807a800",
                "patch",
                65536 * 3,
                "sd card",
                &[40, 2],
                Some(true),
            ),
            record(
                "01005d100807b003",
                "add-on",
                65536,
                "sd card",
                &[7],
                Some(true),
            ),
            record(
                "01005d100807b001",
                "add-on",
                0,
                "built-in user",
                &[5, 5],
                Some(true),
            ),
            record("01005d100807b002", "add-on", 0, "sd card", &[], Some(false)),
        ]);
        let parts = describe(&a, Some("Great Game"), &NoNames);
        let base = parts.base.as_ref().unwrap();
        assert_eq!(
            (base.name.as_deref(), base.name_source, base.size_bytes),
            (Some("Great Game"), Some("card"), 100)
        );
        let update = parts.update.as_ref().unwrap();
        assert_eq!(
            (update.release, update.size_bytes, update.label.as_str()),
            (Some(3), 42, "Update 3")
        );
        let numbers: Vec<_> = parts
            .extras
            .iter()
            .map(|e| (e.number.unwrap(), e.state, e.storage, e.size_bytes))
            .collect();
        assert_eq!(
            numbers,
            vec![
                (1, "installed", "console", 10),
                (2, "archived", "card", 0),
                (3, "installed", "card", 7)
            ],
            "id order, the id's index is the number"
        );
        assert_eq!(parts.extras[2].label, "Extra 3 (…b003)");
        assert!(
            parts
                .extras
                .iter()
                .all(|e| e.name.is_none() && e.name_source.is_none())
        );
        let s = &parts.extras_summary;
        assert_eq!(
            (
                s.count,
                s.installed,
                s.archived,
                s.size_bytes,
                s.on_card,
                s.on_console,
                s.named
            ),
            (3, 2, 1, 17, 2, 1, 0)
        );
    }

    #[test]
    fn a_known_name_wins_and_says_where_it_came_from() {
        let a = app(vec![
            record(APP, "application", 0, "sd card", &[1], Some(true)),
            record("01005d100807b001", "add-on", 0, "sd card", &[1], Some(true)),
            record("01005d100807b002", "add-on", 0, "sd card", &[1], Some(true)),
        ]);
        let names = Fixed(BTreeMap::from([(
            "01005d100807b001".to_string(),
            ("Expansion Pass".to_string(), SOURCE_ONLINE),
        )]));
        let parts = describe(&a, None, &names);
        assert_eq!(parts.extras[0].name.as_deref(), Some("Expansion Pass"));
        assert_eq!(parts.extras[0].name_source, Some("online"));
        assert_eq!(parts.extras[0].label, "Expansion Pass");
        assert_eq!(parts.extras[1].name, None);
        assert_eq!(parts.extras[1].label, "Extra 2 (…b002)");
        assert_eq!(parts.extras_summary.named, 1);
    }

    #[test]
    fn ids_outside_the_layout_are_numbered_by_position() {
        let a = app(vec![
            record(APP, "application", 0, "sd card", &[1], Some(true)),
            record("0100aaaaaaaaa001", "add-on", 0, "sd card", &[1], Some(true)),
            record("01005d100807b001", "add-on", 0, "sd card", &[1], Some(true)),
        ]);
        let parts = describe(&a, None, &NoNames);
        let numbers: Vec<_> = parts
            .extras
            .iter()
            .map(|e| (e.number.unwrap(), e.id_index))
            .collect();
        // In id order `01005d100807b001` (index 1) comes first, then `0100aaaaaaaaa001` (outside the layout).
        assert_eq!(
            numbers,
            vec![(1, Some(1)), (2, None)],
            "no mixing of an id's index and a position"
        );
    }

    #[test]
    fn ninety_nine_extras_stay_distinct_and_in_order() {
        let mut records = vec![record(APP, "application", 0, "sd card", &[1], Some(true))];
        for i in (1..=99).rev() {
            records.push(record(
                &format!("01005d100807b{i:03x}"),
                "add-on",
                0,
                "sd card",
                &[1000],
                Some(true),
            ));
        }
        let parts = describe(&app(records), None, &NoNames);
        assert_eq!(parts.extras.len(), 99);
        assert_eq!(parts.extras.first().unwrap().number, Some(1));
        assert_eq!(parts.extras.last().unwrap().number, Some(99));
        assert_eq!(parts.extras.last().unwrap().short_id, "…b063");
        assert_eq!(parts.extras_summary.size_bytes, 99_000);
    }

    #[test]
    fn record_states_follow_the_archived_rule() {
        let hollow = record("01005d100807b001", "add-on", 0, "sd card", &[], Some(false));
        assert_eq!(state_of(&hollow), "archived");
        let not_listed = record(
            "01005d100807b001",
            "add-on",
            0,
            "sd card",
            &[5],
            Some(false),
        );
        assert_eq!(state_of(&not_listed), "not_listed");
        let unread = record("01005d100807b001", "add-on", 0, "sd card", &[], None);
        assert_eq!(state_of(&unread), "unknown");
        let mut ticketed = record("01005d100807b001", "add-on", 0, "sd card", &[5], Some(true));
        ticketed.ticket = Some(Ticket {
            slot: 0,
            rights_id: String::new(),
            key_type: "common",
            master_key_revision: 0,
            issuer: String::new(),
            signature_type: 0,
        });
        assert!(row(&ticketed).has_ticket);
    }

    #[test]
    fn the_json_of_the_parts_has_the_documented_shape() {
        let a = app(vec![
            record(APP, "application", 0, "sd card", &[100], Some(true)),
            record(
                "01005d100807a800",
                "patch",
                65536,
                "sd card",
                &[40],
                Some(true),
            ),
            record(
                "01005d100807b001",
                "add-on",
                65536,
                "built-in user",
                &[7],
                Some(true),
            ),
        ]);
        let value = serde_json::to_value(describe(&a, Some("Great Game"), &NoNames)).unwrap();
        for key in ["base", "update", "extras", "extras_summary", "other"] {
            assert!(value.get(key).is_some(), "{key}");
        }
        let extra = &value["extras"][0];
        assert_eq!(extra["title_id"], "01005d100807b001");
        assert_eq!(extra["kind"], "add-on");
        assert_eq!(extra["number"], 1);
        assert_eq!(extra["ordinal"], 1);
        assert_eq!(extra["id_index"], 1);
        assert_eq!(extra["short_id"], "…b001");
        assert_eq!(extra["version"], 65536);
        assert_eq!(extra["size_bytes"], 7);
        assert_eq!(extra["state"], "installed");
        assert_eq!(extra["storage"], "console");
        assert_eq!(extra["name"], serde_json::Value::Null);
        assert_eq!(extra["name_source"], serde_json::Value::Null);
        assert_eq!(extra["label"], "Extra 1 (…b001)");
        assert_eq!(value["update"]["release"], 1);
        assert_eq!(value["base"]["name_source"], "card");
        assert_eq!(value["extras_summary"]["count"], 1);
    }

    #[test]
    fn library_file_names_lose_their_tags_and_ids() {
        assert_eq!(
            clean_file_name("Great Game - Expansion Pass [01005D100807B001][v0]").as_deref(),
            Some("Great Game - Expansion Pass")
        );
        assert_eq!(
            clean_file_name("Costume Pack (DLC) [01005d100807b002]").as_deref(),
            Some("Costume Pack")
        );
        assert_eq!(clean_file_name("[01005d100807b003][v0]"), None);
        assert_eq!(clean_file_name("01005d100807b003"), None);
        assert_eq!(clean_file_name("  - "), None);
    }

    fn indexed_title(id: &str, kind: &str) -> crate::core::library::IndexedTitle {
        crate::core::library::IndexedTitle {
            title_id: id.to_string(),
            version: 0,
            meta_type: 0x82,
            kind: kind.to_string(),
            application_id: APP.to_string(),
            application_id_from_meta: true,
            meta_nca: String::new(),
            attributes: 0,
            related_id: None,
            required_system_version: None,
            required_application_version: None,
            extended_header_len: 0,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: Vec::new(),
        }
    }

    fn indexed_package(
        path: &str,
        hint: &str,
        titles: Vec<crate::core::library::IndexedTitle>,
        error: Option<&str>,
    ) -> crate::core::library::IndexedPackage {
        crate::core::library::IndexedPackage {
            path: path.to_string(),
            source: "Server".to_string(),
            size_bytes: 1,
            mtime_secs: 0,
            mtime_nanos: 0,
            extension: "nsp".to_string(),
            container: "nsp".to_string(),
            compressed: false,
            entries: 0,
            nca_files: 0,
            meta_ncas: 0,
            compressed_files: 0,
            ticket_files: 0,
            certificate_files: 0,
            problems: Vec::new(),
            error: error.map(str::to_string),
            titles,
            tickets: Vec::new(),
            display_hint: hint.to_string(),
            scanned_at: 0,
        }
    }

    #[test]
    fn only_a_package_with_exactly_one_extra_lends_its_file_name() {
        let mut index = crate::core::library::LibraryIndex::default();
        let mut put = |p: crate::core::library::IndexedPackage| {
            index.packages.insert(p.path.clone(), p);
        };
        put(indexed_package(
            "/g/a.nsp",
            "Game - Expansion Pass [01005D100807B001][v0]",
            vec![indexed_title("01005D100807B001", "add-on")],
            None,
        ));
        // A bundle of two titles says nothing about which part is which; a base game is named by the card; a damaged package is not trusted.
        put(indexed_package(
            "/g/b.nsp",
            "Game + DLC",
            vec![
                indexed_title("01005d100807b002", "add-on"),
                indexed_title("01005d100807b003", "add-on"),
            ],
            None,
        ));
        put(indexed_package(
            "/g/c.nsp",
            "Game",
            vec![indexed_title(APP, "application")],
            None,
        ));
        put(indexed_package(
            "/g/d.nsp",
            "Broken Pack",
            vec![indexed_title("01005d100807b004", "add-on")],
            Some("cannot be read"),
        ));
        // The first package (in path order) wins for the same title.
        put(indexed_package(
            "/g/e.nsp",
            "Another Copy",
            vec![indexed_title("01005d100807b001", "add-on")],
            None,
        ));
        let names = library_names(&index);
        assert_eq!(names.len(), 1);
        assert_eq!(names["01005d100807b001"], "Game - Expansion Pass");
    }

    #[test]
    fn the_online_list_is_read_by_id_and_a_wrong_text_is_refused() {
        let list = r#"{
          "1": {"id": "01005D100807B001", "name": "Expansion  Pass", "iconUrl": "x", "nsuId": 1},
          "2": {"id": null, "name": "No id"},
          "3": {"id": "0100000000000001", "name": null},
          "4": {"id": "short", "name": "Bad id"},
          "5": {"id": "01005D100807B002", "name": "Costume Set"}
        }"#;
        let names = parse_online_list(list).unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(names["01005d100807b001"], "Expansion Pass");
        assert!(parse_online_list("<html>rate limited</html>").is_err());
        assert!(parse_online_list("{}").is_err());
        assert!(parse_online_list("[]").is_err());
    }

    #[test]
    fn the_plain_entry_of_a_title_wins_and_only_the_image_hosts_pictures_are_kept() {
        let hash = "572379cee509d9dcd8ca11f8d41217d34889ea83c44aa320e22b7dd87093cedc";
        let list = format!(
            r#"{{
              "10": {{"id": "01008F6008C5E000", "name": "Pokémon™ Violet + AOC bundle (for GP distribution)", "publisher": null, "iconUrl": "{PICTURE_HOST_PREFIX}{hash}.jpg"}},
              "11": {{"id": "01008F6008C5E000", "name": "Pokémon™ Violet", "publisher": "Nintendo", "iconUrl": null}},
              "12": {{"id": "0100F2C0115B6000", "name": "Tears of the Kingdom – Nintendo Switch™ 2 Edition", "publisher": "Nintendo"}},
              "13": {{"id": "0100F2C0115B6000", "name": "Tears of the Kingdom", "publisher": "Nintendo"}},
              "14": {{"id": "0100000000001000", "name": "Elsewhere", "iconUrl": "https://elsewhere.example/{hash}.jpg"}},
              "15": {{"id": "0100000000002000", "name": "Bad hash", "iconUrl": "{PICTURE_HOST_PREFIX}notahash.jpg"}}
            }}"#
        );
        let db = parse_database(&list).unwrap();
        assert_eq!(db.names["01008f6008c5e000"], "Pokémon™ Violet");
        assert_eq!(db.names["0100f2c0115b6000"], "Tears of the Kingdom");
        assert_eq!(db.publishers["01008f6008c5e000"], "Nintendo");
        // The worse entry still lends the picture the better one lacks; a picture on any other host, or with a bad hash, is never kept.
        assert_eq!(db.pictures["01008f6008c5e000"], hash);
        assert!(!db.pictures.contains_key("0100000000001000"));
        assert!(!db.pictures.contains_key("0100000000002000"));
        assert_eq!(db.names.len(), 4);
    }

    #[test]
    fn a_version_one_cache_still_names_games_but_its_validators_are_not_used_so_the_whole_list_comes_once()
     {
        let path = scratch("v1");
        let old = serde_json::json!({"version": 1, "source": ONLINE_LIST_URL, "fetched_at": "2026-11-20T12:00:00Z", "etag": "\"old\"", "last_modified": "Mon", "names": {"0100000000001000": "Old Name"}});
        std::fs::write(&path, old.to_string()).unwrap();
        assert_eq!(
            cached_online_names(&path).unwrap()["0100000000001000"],
            "Old Name"
        );
        let source = FakeSource::new(vec![body(LIST)]);
        let state = refresh_online(&path, &source, now(), false);
        assert_eq!((state.state, state.changed), ("checked", true));
        assert_eq!(
            source.asked.borrow()[0],
            (None, None),
            "no validators were sent for a version 1 copy"
        );
        let fresh = OnlineCache::load(&path).unwrap();
        assert_eq!(fresh.version, CACHE_VERSION);
        assert!(!fresh.updated_at.is_empty());
    }

    #[test]
    fn a_much_smaller_list_is_not_kept_and_the_date_it_changed_moves_only_when_it_did() {
        let path = scratch("sanity");
        let big = (0..8)
            .map(|i| format!(r#""{i}": {{"id": "01000000000{i:01x}0000", "name": "Game {i}"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let source = FakeSource::new(vec![
            body(&format!("{{{big}}}")),
            body(r#"{"1": {"id": "0100000000000000", "name": "Only one"}}"#),
            body(&format!("{{{big}}}")),
        ]);
        refresh_online(&path, &source, now(), false);
        let first = OnlineCache::load(&path).unwrap();
        let small = refresh_online(&path, &source, now() + chrono::Duration::days(2), true);
        assert_eq!((small.state, small.titles_known), ("offline", 8));
        assert!(small.message.contains("not kept"));
        // The same list again a week later: confirmed again, but it did not change.
        let same = refresh_online(&path, &source, now() + chrono::Duration::days(7), true);
        assert_eq!((same.state, same.changed), ("checked", false));
        let after = OnlineCache::load(&path).unwrap();
        assert_eq!(
            after.updated_at, first.updated_at,
            "unchanged list: the day it changed stays"
        );
        assert_ne!(after.fetched_at, first.fetched_at);
    }

    struct FakeSource {
        answers: RefCell<Vec<Result<Fetched, String>>>,
        asked: RefCell<Vec<(Option<String>, Option<String>)>>,
    }

    impl FakeSource {
        fn new(answers: Vec<Result<Fetched, String>>) -> Self {
            Self {
                answers: RefCell::new(answers),
                asked: RefCell::new(Vec::new()),
            }
        }
    }

    impl OnlineSource for FakeSource {
        fn fetch(
            &self,
            url: &str,
            etag: Option<&str>,
            last_modified: Option<&str>,
        ) -> Result<Fetched, String> {
            assert_eq!(url, ONLINE_LIST_URL);
            self.asked
                .borrow_mut()
                .push((etag.map(str::to_string), last_modified.map(str::to_string)));
            self.answers.borrow_mut().remove(0)
        }
    }

    fn body(text: &str) -> Result<Fetched, String> {
        Ok(Fetched::Body {
            text: text.to_string(),
            etag: Some("\"e1\"".to_string()),
            last_modified: Some("Mon".to_string()),
        })
    }

    const LIST: &str = r#"{"1": {"id": "01005D100807B001", "name": "Expansion Pass"}}"#;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-28T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-titlenames-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("title-names.json")
    }

    #[test]
    fn a_refresh_caches_the_list_then_waits_a_day_then_asks_with_validators() {
        let path = scratch("refresh");
        let source = FakeSource::new(vec![body(LIST), Ok(Fetched::NotModified)]);
        let first = refresh_online(&path, &source, now(), false);
        assert_eq!(
            (
                first.state,
                first.requests,
                first.changed,
                first.titles_known
            ),
            ("checked", 1, true, 1)
        );
        assert_eq!(
            cached_online_names(&path).unwrap()["01005d100807b001"],
            "Expansion Pass"
        );
        // Hours later nobody is asked.
        let soon = refresh_online(&path, &source, now() + chrono::Duration::hours(6), false);
        assert_eq!((soon.state, soon.requests), ("fresh", 0));
        assert_eq!(source.asked.borrow().len(), 1);
        // Four days later (any time after a day) it asks again with the validators and a 304 only renews the date.
        let later = refresh_online(&path, &source, now() + chrono::Duration::days(4), false);
        assert_eq!(
            (later.state, later.requests, later.changed),
            ("checked", 1, false)
        );
        assert_eq!(
            source.asked.borrow()[1],
            (Some("\"e1\"".to_string()), Some("Mon".to_string()))
        );
        assert!(
            OnlineCache::load(&path)
                .unwrap()
                .age_seconds(now() + chrono::Duration::days(4))
                .unwrap()
                < 5
        );
    }

    #[test]
    fn offline_or_a_damaged_answer_keeps_the_list_on_this_computer() {
        let path = scratch("offline");
        let source = FakeSource::new(vec![
            body(LIST),
            Err("could not reach raw.githubusercontent.com".to_string()),
            body("<html>"),
        ]);
        refresh_online(&path, &source, now(), false);
        let offline = refresh_online(&path, &source, now(), true);
        assert_eq!((offline.state, offline.titles_known), ("offline", 1));
        assert!(offline.message.contains("copy from this computer"));
        let damaged = refresh_online(&path, &source, now(), true);
        assert_eq!((damaged.state, damaged.titles_known), ("offline", 1));
        assert_eq!(
            OnlineCache::load(&path).unwrap().names.len(),
            1,
            "the good list was not replaced"
        );
    }

    #[test]
    fn offline_with_nothing_cached_says_so_without_inventing_names() {
        let path = scratch("empty");
        let source = FakeSource::new(vec![Err("offline".to_string())]);
        let state = refresh_online(&path, &source, now(), false);
        assert_eq!((state.state, state.titles_known), ("offline", 0));
        assert!(cached_online_names(&path).is_none());
        assert_eq!(online_state_cached(&path, now(), true).state, "not_checked");
        assert_eq!(online_state_cached(&path, now(), false).state, "off");
    }

    #[test]
    fn online_names_come_before_library_names_and_a_lookup_lists_the_unknown() {
        let online = Arc::new(BTreeMap::from([(
            "01005d100807b001".to_string(),
            "Expansion Pass".to_string(),
        )]));
        let library = Arc::new(BTreeMap::from([
            ("01005d100807b001".to_string(), "My Own Name".to_string()),
            ("01005d100807b002".to_string(), "Costume Set".to_string()),
        ]));
        let names = Names::new(Some(online), library.clone());
        let view = lookup(
            &[
                "01005D100807B001".into(),
                "01005d100807b002".into(),
                "01005d100807b003".into(),
            ],
            &names,
            online_state_cached(Path::new("/nonexistent"), now(), true),
        );
        assert_eq!(view.names["01005d100807b001"].name_source, "online");
        assert_eq!(view.names["01005d100807b002"].name_source, "library");
        assert_eq!(view.missing, vec!["01005d100807b003".to_string()]);
        // With the online list off, the library alone names it.
        let off = Names::new(None, library);
        assert_eq!(
            off.name_of("01005d100807b001").unwrap(),
            ("My Own Name".to_string(), "library")
        );
    }

    #[test]
    fn the_known_game_hook_names_a_game_from_local_caches_only_and_finds_a_cached_picture() {
        let dir = std::env::temp_dir().join(format!("ssm-known-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("known")).unwrap();
        let online = Arc::new(BTreeMap::from([(
            "0100000000001000".to_string(),
            "Fake Game".to_string(),
        )]));
        let names = Names::new(Some(online), Arc::new(BTreeMap::new()));
        // Not in any cache: no name, and the caller says "name not known".
        assert_eq!(resolve_known_game("0100000000009999", &names, &dir), None);
        let known = resolve_known_game("0100000000001000", &names, &dir).unwrap();
        assert_eq!((known.name.as_str(), known.source), ("Fake Game", "online"));
        assert!(known.icon.is_none());
        std::fs::write(dir.join("known/0100000000001000.jpg"), b"jpg").unwrap();
        let known = resolve_known_game("0100000000001000", &names, &dir).unwrap();
        assert!(known.icon.unwrap().ends_with("known/0100000000001000.jpg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
