// ./src-tauri/src/core/namesdb.rs
//! The Game names database: a public list of game names and pictures that the app downloads as ONE file and keeps up to date, so a game the card cannot
//! name (or cannot show a picture for) is still known. This module owns WHEN and HOW it is fetched; `core::titlenames` owns what is in it and how a name is
//! looked up. Operational Notes:
//! * What it is: the public `blawar/titledb` list (MIT), its `US.en.json` (about 90 MB of text, about 26 MB on the wire because the host compresses it,
//!   about 29 000 titles with a name). One file, one language: the app's screens are English, and a name the card itself holds always wins over this list.
//!   Nothing about the card, the games or the person is sent; a request is a plain GET of that one file.
//! * Cheap to keep current: the copy on this computer carries the host's validators (`ETag`), so asking again costs one tiny conditional request and
//!   an unchanged list is never downloaded twice. A new list is parsed and checked (it must be the expected JSON, hold at least 1 000 titles and not be
//!   less than half the size of the old list) BEFORE it replaces the old file, in one atomic step; any failure leaves the old copy in use. Offline, the
//!   copy on this computer keeps working and the result says so.
//! * Automatic: `Settings::keep_up_to_date` (default ON, the owner's decision) lets the app look once a day when it starts ([`due`]: the last look was more
//!   than a day ago, or more than an hour ago when it failed). The command line and the MCP server never look by themselves; they have `names_db_update`.
//! * Pictures: the list also names a picture for most titles on a public image host (`img-eshop.cdn.nintendo.net`). A picture is fetched ONLY when
//!   `Settings::fetch_pictures` is ON (default OFF, because fetching an image tells the image host which game is being looked at), ONLY for a game the
//!   card itself could not show a picture for, ONLY from that one host (the list's hash is the only part used to build the address), and is kept in the icon cache
//!   (`known/<title id>.jpg`) so it is fetched once.
//! * Settings live in `names-db.json` in the app's config folder (the same for the app, the command line and the MCP server).
use super::careonline::{self, OnlineSource};
use super::titlenames::{self, OnlineCache};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file the list is read from (`titlenames::ONLINE_LIST_URL`).
pub const SOURCE_URL: &str = titlenames::ONLINE_LIST_URL;
/// One plain sentence about what it is, for every face (the screen has its own copy in `en.json`).
pub const DESCRIPTION: &str = "A public list of game names and pictures; the app downloads it as one file and nothing about you or your card is sent.";
/// How big the download is on the wire (compressed), measured 2026-12-02: about 26 MB.
pub const DOWNLOAD_SIZE_HINT_BYTES: u64 = 26_000_000;
/// The list is looked at again when the last look is older than this (and the switch is on).
pub const CHECK_EVERY_SECONDS: i64 = 24 * 3600;
/// After a look that failed (offline, a busy host) the next automatic look waits only this long.
pub const RETRY_AFTER_FAILURE_SECONDS: i64 = 3600;
/// The biggest picture accepted (the real ones are a few hundred kilobytes).
const MAX_PICTURE_BYTES: u64 = 2 * 1024 * 1024;
/// A call fetches at most this many pictures.
pub const MAX_PICTURES_PER_CALL: usize = 60;
/// Stop a batch after this many failures in a row (the host is not answering).
const MAX_FAILURES_IN_A_ROW: usize = 3;

/// Where everything the database keeps lives (the engine fills it from the app's folders; tests use a scratch folder).
#[derive(Debug, Clone)]
pub struct Paths {
    /// The cached list (`title-names.json`).
    pub list: PathBuf,
    /// The settings file (`names-db.json`).
    pub settings: PathBuf,
    /// The icon cache folder: a fetched picture is `<icons>/known/<title id>.jpg`.
    pub icons: PathBuf,
}

// ---------------------------------------------------------------------------------------------
// Settings

fn yes() -> bool {
    true
}

/// The two switches, and when the app last looked.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    /// Look again once a day (when the app starts). Default ON.
    #[serde(default = "yes")]
    pub keep_up_to_date: bool,
    /// Also fetch a picture for a game the card cannot show. Default OFF.
    #[serde(default)]
    pub fetch_pictures: bool,
    /// The last look, ok or not (RFC 3339).
    #[serde(default)]
    pub last_attempt_at: Option<String>,
    #[serde(default)]
    pub last_attempt_ok: Option<bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keep_up_to_date: true,
            fetch_pictures: false,
            last_attempt_at: None,
            last_attempt_ok: None,
        }
    }
}

impl Settings {
    /// Reads the settings; a missing or damaged file is the defaults.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        super::utils::atomic_write(path, text.as_bytes()).map_err(|e| e.to_string())
    }
}

/// What `names_db_settings` is asked: only what is given changes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsChange {
    #[serde(default)]
    pub keep_up_to_date: Option<bool>,
    #[serde(default)]
    pub fetch_pictures: Option<bool>,
}

/// Changes the switches that were given and returns the settings now.
pub fn set_settings(paths: &Paths, change: &SettingsChange) -> Result<Settings, String> {
    let mut settings = Settings::load(&paths.settings);
    if let Some(value) = change.keep_up_to_date {
        settings.keep_up_to_date = value;
    }
    if let Some(value) = change.fetch_pictures {
        settings.fetch_pictures = value;
    }
    settings.save(&paths.settings)?;
    Ok(settings)
}

// ---------------------------------------------------------------------------------------------
// Status

/// What the database is and how it stands, without asking anyone.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Status {
    /// One plain sentence about what it is.
    pub description: &'static str,
    /// The one file it is downloaded from.
    pub source: &'static str,
    /// `not_downloaded` (no list on this computer yet) or `ready`.
    pub state: &'static str,
    /// How many titles with a name the list holds.
    pub entries: usize,
    /// How many of them have a picture listed on the public image host.
    pub pictures_listed: usize,
    /// How many pictures are kept on this computer (fetched while the picture switch was on).
    pub pictures_cached: usize,
    /// When this computer got the list it holds (RFC 3339): the list changed then.
    pub updated_at: Option<String>,
    /// When the list was last confirmed current (RFC 3339).
    pub checked_at: Option<String>,
    pub age_seconds: Option<i64>,
    /// The size of a download, about (bytes on the wire).
    pub download_size_hint_bytes: u64,
    pub keep_up_to_date: bool,
    pub fetch_pictures: bool,
    /// The app should look now (the switch is on and the last look is older than a day, or there is no list yet).
    pub auto_check_due: bool,
    /// The last look, and whether it worked.
    pub last_attempt_at: Option<String>,
    pub last_attempt_ok: Option<bool>,
    /// One plain line for the command line and agents.
    pub message: String,
}

fn count_pictures(icons: &Path) -> usize {
    std::fs::read_dir(icons.join("known")).map_or(0, |dir| {
        dir.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jpg"))
            .count()
    })
}

fn age_words(seconds: i64) -> String {
    let days = seconds / 86_400;
    match days {
        0 => "today".to_string(),
        1 => "1 day ago".to_string(),
        n => format!("{n} days ago"),
    }
}

/// Is an automatic look due? On, and (no list yet, or the last look older than a day; a failed look is retried after an hour).
pub fn due(settings: &Settings, cache: Option<&OnlineCache>, now: DateTime<Utc>) -> bool {
    if !settings.keep_up_to_date {
        return false;
    }
    let seconds_since = |text: Option<&str>| {
        text.and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| (now - t.with_timezone(&Utc)).num_seconds().max(0))
    };
    let since_confirmed = cache.and_then(|c| seconds_since(Some(c.fetched_at.as_str())));
    let since_attempt = seconds_since(settings.last_attempt_at.as_deref());
    if settings.last_attempt_ok == Some(false)
        && since_attempt.is_some_and(|s| s < RETRY_AFTER_FAILURE_SECONDS)
    {
        return false;
    }
    match since_confirmed {
        Some(age) => age >= CHECK_EVERY_SECONDS,
        None => true,
    }
}

/// The state of the database on this computer. Never touches the network.
pub fn status(paths: &Paths, now: DateTime<Utc>) -> Status {
    let settings = Settings::load(&paths.settings);
    let cache = OnlineCache::load(&paths.list);
    let age_seconds = cache.as_ref().and_then(|c| c.age_seconds(now));
    let entries = cache.as_ref().map_or(0, |c| c.names.len());
    let message = match &cache {
        None => format!(
            "No list yet. Getting it is one download of about {} MB.",
            DOWNLOAD_SIZE_HINT_BYTES / 1_000_000
        ),
        Some(_) => format!(
            "{entries} titles, checked {}.{}",
            age_words(age_seconds.unwrap_or(0)),
            if settings.keep_up_to_date {
                " It is kept up to date automatically."
            } else {
                " It is not kept up to date automatically."
            }
        ),
    };
    Status {
        description: DESCRIPTION,
        source: SOURCE_URL,
        state: if cache.is_some() {
            "ready"
        } else {
            "not_downloaded"
        },
        entries,
        pictures_listed: cache.as_ref().map_or(0, |c| c.pictures.len()),
        pictures_cached: count_pictures(&paths.icons),
        updated_at: cache.as_ref().and_then(|c| {
            let at = if c.updated_at.is_empty() {
                &c.fetched_at
            } else {
                &c.updated_at
            };
            (!at.is_empty()).then(|| at.clone())
        }),
        checked_at: cache
            .as_ref()
            .map(|c| c.fetched_at.clone())
            .filter(|t| !t.is_empty()),
        age_seconds,
        download_size_hint_bytes: DOWNLOAD_SIZE_HINT_BYTES,
        keep_up_to_date: settings.keep_up_to_date,
        fetch_pictures: settings.fetch_pictures,
        auto_check_due: due(&settings, cache.as_ref(), now),
        last_attempt_at: settings.last_attempt_at,
        last_attempt_ok: settings.last_attempt_ok,
        message,
    }
}

// ---------------------------------------------------------------------------------------------
// Updating

/// What `names_db_update` is asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateRequest {
    /// The app's own look when it starts: it asks nobody unless the switch is on and a look is due ([`due`]).
    #[serde(default)]
    pub auto: bool,
}

/// What an update did.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateOutcome {
    /// `not_asked` (an automatic look with the switch off), `not_due` (an automatic look, too soon), `downloaded` (the first list), `updated` (a newer
    /// list replaced the old one), `up_to_date` (asked, nothing new: one tiny request) or `offline` (nobody answered or the answer was refused; the
    /// copy on this computer, if any, stays in use).
    pub result: &'static str,
    /// Requests made now (0 or 1).
    pub requests: usize,
    /// Titles gained (negative when the new list is smaller).
    pub titles_changed_by: i64,
    /// The reason when `result` is `offline`.
    pub note: Option<String>,
    pub status: Status,
}

/// Looks at the list: with `auto` only when the switch is on and a look is due; otherwise now (one conditional request, so an up to date list costs a few
/// hundred bytes). The result always carries the status afterwards.
pub fn update(
    paths: &Paths,
    source: &dyn OnlineSource,
    now: DateTime<Utc>,
    request: &UpdateRequest,
) -> UpdateOutcome {
    let settings = Settings::load(&paths.settings);
    let before = OnlineCache::load(&paths.list);
    let outcome = |result: &'static str, requests, by, note: Option<String>| UpdateOutcome {
        result,
        requests,
        titles_changed_by: by,
        note,
        status: status(paths, now),
    };
    if request.auto {
        if !settings.keep_up_to_date {
            return outcome("not_asked", 0, 0, None);
        }
        if !due(&settings, before.as_ref(), now) {
            return outcome("not_due", 0, 0, None);
        }
    }
    let state = titlenames::refresh_online(&paths.list, source, now, !request.auto);
    let mut settings = settings;
    if state.requests > 0 {
        settings.last_attempt_at = Some(now.to_rfc3339());
        settings.last_attempt_ok = Some(state.state != "offline");
        let _ = settings.save(&paths.settings);
    }
    let held_before = before.as_ref().map_or(0, |c| c.names.len()) as i64;
    let by = state.titles_known as i64 - held_before;
    match state.state {
        "checked" | "fresh" | "cached" => {
            let result = if state.changed && before.is_none() {
                "downloaded"
            } else if state.changed {
                "updated"
            } else {
                "up_to_date"
            };
            outcome(result, state.requests, by, None)
        }
        _ => outcome("offline", state.requests, 0, Some(state.message)),
    }
}

/// Looks at the list over the network (the real source).
pub fn update_online(paths: &Paths, request: &UpdateRequest) -> Result<UpdateOutcome, String> {
    let now = Utc::now();
    // An automatic look that is not due must not even build a network client.
    if request.auto {
        let settings = Settings::load(&paths.settings);
        let cache = OnlineCache::load(&paths.list);
        if !due(&settings, cache.as_ref(), now) {
            return Ok(update(paths, &careonline::NoNetwork, now, request));
        }
    }
    let http = careonline::HttpSource::for_large_list(titlenames::ONLINE_LIST_MAX_BYTES)?;
    Ok(update(paths, &http, now, request))
}

// ---------------------------------------------------------------------------------------------
// Pictures

/// Where a picture is fetched from; the real one is [`HttpPictures`], tests use a fake.
pub trait PictureSource {
    /// Fetches `url` into `dest` (at most 2 MB).
    fn fetch(&self, url: &str, dest: &Path) -> Result<(), String>;
}

/// The real picture source: the approved-host downloader.
pub struct HttpPictures;

impl PictureSource for HttpPictures {
    fn fetch(&self, url: &str, dest: &Path) -> Result<(), String> {
        careonline::fetch_binary(url, dest, MAX_PICTURE_BYTES)
    }
}

/// What a picture fetch did.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct PicturesOutcome {
    pub requested: usize,
    /// Pictures that were already kept: no request was made for them.
    pub already_here: usize,
    pub fetched: usize,
    /// Titles the list has no picture for.
    pub not_listed: usize,
    pub failed: usize,
    /// Ids left for another call (a call fetches at most 60, and stops when the host stops answering).
    pub left: usize,
    pub note: Option<String>,
}

/// The kept picture of a title, if there is one: `<icons>/known/<title id>.jpg`.
pub fn picture_path(icons: &Path, title_id: &str) -> PathBuf {
    icons
        .join("known")
        .join(format!("{}.jpg", title_id.to_ascii_lowercase()))
}

fn plain_id(id: &str) -> Option<String> {
    let id = id.trim().to_ascii_lowercase();
    (id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

/// Fetches the pictures of these games that the list has and this computer does not (only with the switch on: the refusal is in three plain parts
/// otherwise). Each is fetched from the one image host the list names, once, and kept. Nothing is changed on a card.
pub fn fetch_pictures(
    paths: &Paths,
    title_ids: &[String],
    source: &dyn PictureSource,
) -> Result<PicturesOutcome, super::api::ApiError> {
    let settings = Settings::load(&paths.settings);
    if !settings.fetch_pictures {
        return Err(super::api::ApiError::refused(
            "Fetching pictures is off, so no picture was fetched.",
        )
        .safe("Nothing was asked from any website, and nothing on the card was touched.")
        .hint(
            "Turn on \"Also fetch pictures for games the card cannot show\" first. Fetching a picture tells the image host which game you are looking at.",
        ));
    }
    let cache = OnlineCache::load(&paths.list);
    let mut out = PicturesOutcome::default();
    let mut in_a_row = 0usize;
    let mut asked = 0usize;
    let mut seen = std::collections::BTreeSet::new();
    for raw in title_ids {
        let Some(id) = plain_id(raw) else { continue };
        if !seen.insert(id.clone()) {
            continue;
        }
        out.requested += 1;
        let target = picture_path(&paths.icons, &id);
        if target.is_file() {
            out.already_here += 1;
            continue;
        }
        let Some(hash) = cache.as_ref().and_then(|c| c.pictures.get(&id)) else {
            out.not_listed += 1;
            continue;
        };
        if asked >= MAX_PICTURES_PER_CALL || in_a_row >= MAX_FAILURES_IN_A_ROW {
            out.left += 1;
            continue;
        }
        asked += 1;
        let url = format!("{}{hash}.jpg", titlenames::PICTURE_HOST_PREFIX);
        match source.fetch(&url, &target) {
            Ok(()) if is_jpeg(&target) => {
                out.fetched += 1;
                in_a_row = 0;
            }
            Ok(()) => {
                let _ = std::fs::remove_file(&target);
                out.failed += 1;
                in_a_row += 1;
            }
            Err(error) => {
                let _ = std::fs::remove_file(&target);
                out.failed += 1;
                in_a_row += 1;
                out.note = Some(error);
            }
        }
    }
    if out.left > 0 {
        out.note
            .get_or_insert_with(|| "more pictures are left for the next look".to_string());
    }
    Ok(out)
}

fn is_jpeg(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| bytes.starts_with(&[0xff, 0xd8]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::careonline::Fetched;
    use std::cell::RefCell;

    fn scratch(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("ssm-namesdb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Paths {
            list: dir.join("cache/title-names.json"),
            settings: dir.join("config/names-db.json"),
            icons: dir.join("cache/icons"),
        }
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-02T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    const HASH: &str = "572379cee509d9dcd8ca11f8d41217d34889ea83c44aa320e22b7dd87093cedc";

    fn list() -> String {
        format!(
            r#"{{
              "1": {{"id": "01008F6008C5E000", "name": "Pokémon™ Violet", "publisher": "Nintendo", "iconUrl": "{prefix}{HASH}.jpg"}},
              "2": {{"id": "01008F6008C5E000", "name": "Pokémon™ Violet + AOC bundle", "publisher": null, "iconUrl": null}},
              "3": {{"id": "0100F2C0115B6000", "name": "Tears of the Kingdom", "publisher": "Nintendo", "iconUrl": "https://elsewhere.example/x.jpg"}},
              "4": {{"id": "0100000000001000", "name": "Other"}}
            }}"#,
            prefix = titlenames::PICTURE_HOST_PREFIX
        )
    }

    struct Fake {
        answers: RefCell<Vec<Result<Fetched, String>>>,
        asked: RefCell<Vec<Option<String>>>,
    }

    impl Fake {
        fn new(answers: Vec<Result<Fetched, String>>) -> Self {
            Self {
                answers: RefCell::new(answers),
                asked: RefCell::new(Vec::new()),
            }
        }
    }

    impl OnlineSource for Fake {
        fn fetch(
            &self,
            _url: &str,
            etag: Option<&str>,
            _last_modified: Option<&str>,
        ) -> Result<Fetched, String> {
            self.asked.borrow_mut().push(etag.map(str::to_string));
            self.answers.borrow_mut().remove(0)
        }
    }

    fn body(text: &str) -> Result<Fetched, String> {
        Ok(Fetched::Body {
            text: text.to_string(),
            etag: Some("W/\"e1\"".to_string()),
            last_modified: None,
        })
    }

    #[test]
    fn the_defaults_are_keep_it_up_to_date_on_and_pictures_off_and_a_damaged_file_is_the_defaults()
    {
        let paths = scratch("defaults");
        let settings = Settings::load(&paths.settings);
        assert!(settings.keep_up_to_date && !settings.fetch_pictures);
        std::fs::create_dir_all(paths.settings.parent().unwrap()).unwrap();
        std::fs::write(&paths.settings, "not json").unwrap();
        assert!(Settings::load(&paths.settings).keep_up_to_date);
        // An old file that only knows one switch keeps the other at its default.
        std::fs::write(&paths.settings, r#"{"fetch_pictures": true}"#).unwrap();
        let old = Settings::load(&paths.settings);
        assert!(old.keep_up_to_date && old.fetch_pictures);
    }

    #[test]
    fn nothing_downloaded_says_so_and_is_due_when_the_switch_is_on() {
        let paths = scratch("none");
        let status = status(&paths, now());
        assert_eq!((status.state, status.entries), ("not_downloaded", 0));
        assert!(status.auto_check_due && status.keep_up_to_date);
        assert!(status.message.contains("No list yet"));
        assert_eq!(status.description, DESCRIPTION);
        let off = set_settings(
            &paths,
            &SettingsChange {
                keep_up_to_date: Some(false),
                fetch_pictures: None,
            },
        )
        .unwrap();
        assert!(!off.keep_up_to_date);
        assert!(
            !super::status(&paths, now()).auto_check_due,
            "off never looks"
        );
    }

    #[test]
    fn the_first_update_downloads_then_a_check_costs_one_conditional_request() {
        let paths = scratch("update");
        let source = Fake::new(vec![body(&list()), Ok(Fetched::NotModified)]);
        let first = update(&paths, &source, now(), &UpdateRequest { auto: false });
        assert_eq!((first.result, first.requests), ("downloaded", 1));
        assert_eq!(
            first.status.entries, 3,
            "the plain entry of each title wins"
        );
        assert_eq!(
            first.status.pictures_listed, 1,
            "only the image host's hash is kept"
        );
        assert_eq!(first.titles_changed_by, 3);
        let cache = OnlineCache::load(&paths.list).unwrap();
        assert_eq!(cache.names["01008f6008c5e000"], "Pokémon™ Violet");
        assert_eq!(cache.publishers["01008f6008c5e000"], "Nintendo");
        assert_eq!(cache.pictures["01008f6008c5e000"], HASH);
        assert!(
            !cache.pictures.contains_key("0100f2c0115b6000"),
            "a picture on another host is never listed"
        );
        // A button press a day later: one conditional request with the validator, nothing downloaded.
        let again = update(
            &paths,
            &source,
            now() + chrono::Duration::days(1),
            &UpdateRequest { auto: false },
        );
        assert_eq!((again.result, again.requests), ("up_to_date", 1));
        assert_eq!(source.asked.borrow()[1].as_deref(), Some("W/\"e1\""));
        let settings = Settings::load(&paths.settings);
        assert_eq!(settings.last_attempt_ok, Some(true));
    }

    #[test]
    fn an_automatic_look_waits_for_the_day_and_for_the_switch_and_retries_a_failure_after_an_hour()
    {
        let paths = scratch("auto");
        let source = Fake::new(vec![
            body(&list()),
            Err("offline".to_string()),
            Ok(Fetched::NotModified),
        ]);
        // No list yet: due. It downloads.
        let first = update(&paths, &source, now(), &UpdateRequest { auto: true });
        assert_eq!(first.result, "downloaded");
        // Hours later: not due, and nobody is asked.
        let soon = update(
            &paths,
            &source,
            now() + chrono::Duration::hours(5),
            &UpdateRequest { auto: true },
        );
        assert_eq!((soon.result, soon.requests), ("not_due", 0));
        // Two days later: due. Offline this time; the copy on this computer stays in use.
        let late = now() + chrono::Duration::days(2);
        let offline = update(&paths, &source, late, &UpdateRequest { auto: true });
        assert_eq!(offline.result, "offline");
        assert_eq!(offline.status.entries, 3, "the old list keeps working");
        assert_eq!(offline.status.last_attempt_ok, Some(false));
        // Ten minutes after the failure it does not ask again; an hour and a minute after it does.
        let retry_early = update(
            &paths,
            &source,
            late + chrono::Duration::minutes(10),
            &UpdateRequest { auto: true },
        );
        assert_eq!(retry_early.result, "not_due");
        let retry = update(
            &paths,
            &source,
            late + chrono::Duration::minutes(61),
            &UpdateRequest { auto: true },
        );
        assert_eq!((retry.result, retry.requests), ("up_to_date", 1));
        // With the switch off an automatic look asks nobody, however old the list is.
        set_settings(
            &paths,
            &SettingsChange {
                keep_up_to_date: Some(false),
                fetch_pictures: None,
            },
        )
        .unwrap();
        let off = update(
            &paths,
            &source,
            late + chrono::Duration::days(30),
            &UpdateRequest { auto: true },
        );
        assert_eq!((off.result, off.requests), ("not_asked", 0));
    }

    #[test]
    fn a_damaged_or_much_smaller_list_never_replaces_the_good_one() {
        let paths = scratch("damaged");
        let big: String = {
            let mut entries = Vec::new();
            for i in 0..10 {
                entries.push(format!(
                    r#""{i}": {{"id": "01000000000{i:01x}0000", "name": "Game {i}"}}"#
                ));
            }
            format!("{{{}}}", entries.join(","))
        };
        let source = Fake::new(vec![
            body(&big),
            body("<html>rate limited</html>"),
            body(r#"{"1": {"id": "0100000000000000", "name": "Only one"}}"#),
        ]);
        update(&paths, &source, now(), &UpdateRequest { auto: false });
        assert_eq!(status(&paths, now()).entries, 10);
        let html = update(&paths, &source, now(), &UpdateRequest { auto: false });
        assert_eq!(html.result, "offline");
        let small = update(&paths, &source, now(), &UpdateRequest { auto: false });
        assert_eq!(small.result, "offline");
        assert!(small.note.unwrap().contains("not kept"));
        assert_eq!(
            OnlineCache::load(&paths.list).unwrap().names.len(),
            10,
            "the good list is still the one in use"
        );
    }

    struct FakePictures {
        asked: RefCell<Vec<String>>,
        body: Vec<u8>,
    }

    impl PictureSource for FakePictures {
        fn fetch(&self, url: &str, dest: &Path) -> Result<(), String> {
            self.asked.borrow_mut().push(url.to_string());
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            std::fs::write(dest, &self.body).unwrap();
            Ok(())
        }
    }

    #[test]
    fn pictures_are_fetched_only_with_the_switch_on_only_once_and_only_from_the_image_host() {
        let paths = scratch("pictures");
        let source = Fake::new(vec![body(&list())]);
        update(&paths, &source, now(), &UpdateRequest { auto: false });
        let fake = FakePictures {
            asked: RefCell::new(Vec::new()),
            body: vec![0xff, 0xd8, 1, 2, 3],
        };
        let ids = vec![
            "01008F6008C5E000".to_string(),
            "0100F2C0115B6000".to_string(),
            "not an id".to_string(),
        ];
        // Off by default: refused in three plain parts, nothing asked.
        let refused = fetch_pictures(&paths, &ids, &fake).unwrap_err();
        assert!(refused.message.contains("off"));
        assert!(refused.still_safe.is_some() && refused.hint.is_some());
        assert!(fake.asked.borrow().is_empty());
        set_settings(
            &paths,
            &SettingsChange {
                keep_up_to_date: None,
                fetch_pictures: Some(true),
            },
        )
        .unwrap();
        let done = fetch_pictures(&paths, &ids, &fake).unwrap();
        assert_eq!(
            (done.requested, done.fetched, done.not_listed, done.failed),
            (2, 1, 1, 0)
        );
        assert_eq!(
            fake.asked.borrow().as_slice(),
            [format!("{}{HASH}.jpg", titlenames::PICTURE_HOST_PREFIX)]
        );
        assert!(picture_path(&paths.icons, "01008f6008c5e000").is_file());
        // The second time the kept picture is used and nobody is asked.
        let again = fetch_pictures(&paths, &ids, &fake).unwrap();
        assert_eq!((again.already_here, again.fetched), (1, 0));
        assert_eq!(fake.asked.borrow().len(), 1);
        assert_eq!(status(&paths, now()).pictures_cached, 1);
        // Something that is not a JPEG is thrown away, not kept.
        std::fs::remove_file(picture_path(&paths.icons, "01008f6008c5e000")).unwrap();
        let bad = FakePictures {
            asked: RefCell::new(Vec::new()),
            body: b"<html>".to_vec(),
        };
        let failed = fetch_pictures(&paths, &ids, &bad).unwrap();
        assert_eq!((failed.fetched, failed.failed), (0, 1));
        assert!(!picture_path(&paths.icons, "01008f6008c5e000").exists());
    }
}
