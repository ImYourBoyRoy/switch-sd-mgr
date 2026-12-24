// ./src-tauri/src/core/gamelibrary.rs
//! The game library as people see it: one row per GAME (not per file), built from the scanned package index.
//! Operational Notes: read-only. `build` groups every indexed title by application (base game, newest update, every extra),
//! picking the best package per title (usable before damaged, highest version, source priority, plain before compressed, path),
//! and takes the game's name, maker, version label and artwork from the Control content the scan read (`IndexedControl`),
//! never from a file name; a game nothing can name gets a plain stand-in built from its title id. `list` filters, sorts, groups
//! and pages those games into light rows (about 300 bytes each) so thousands stay fast; `game` is the detail of one game (every
//! part as its own row, every file with its folder); `select` turns "add this game" into the packages and parts to install,
//! with sensible defaults (what the card lacks or has older). When a card's inventory is given, each row also says how the
//! card compares (new to the card, update ready, extras to add, newer on the card than in the library). The folder status
//! (`folders`) counts what the index holds per folder, so it is right before any scan has run in this session. Nothing here
//! reads a package or writes a file: the scan (`library::scan_with`) fills the index; `core::api` adds the card and the names.
use super::library::{
    IndexedPackage, IndexedTitle, LibraryConfig, LibraryIndex, LibrarySource, PURPOSE_GAMES,
};
use super::titlenames::{self, NameBook};
use super::titles::Inventory;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------------------------
// The model: one entry per game

/// One part of a game the library holds: the best package for one title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub title_id: String,
    pub version: u32,
    /// What the title's own contents add up to (delta fragments left out), not the size of the file around it.
    pub size_bytes: u64,
    pub path: String,
    pub folder: String,
    pub compressed: bool,
    pub damaged: bool,
    pub has_ticket: bool,
    /// Extras: the game version the extra says it needs.
    pub needs_version: Option<u32>,
    /// How many titles share the file (a cartridge image holds a game with its update and extras).
    pub titles_in_file: usize,
    pub mtime_secs: i64,
}

/// A file that holds something of the game (for the detail: "found in folder X as file Y").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub path: String,
    pub folder: String,
    pub size_bytes: u64,
    pub kinds: Vec<&'static str>,
    pub damaged: bool,
    pub problem: Option<String>,
    pub compressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Game {
    pub application_id: String,
    pub name: Option<String>,
    pub publisher: String,
    pub icon: Option<String>,
    pub display_version: String,
    /// `base` or `update`: which of the two the version label belongs to.
    pub display_from: &'static str,
    pub base: Option<Part>,
    pub update: Option<Part>,
    pub extras: BTreeMap<String, Part>,
    pub files: Vec<FileRef>,
    pub folders: Vec<String>,
    pub damaged: bool,
    pub duplicate: bool,
    pub newest_mtime: i64,
}

/// The whole library as games, ordered by application id.
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub games: Vec<Game>,
    /// Packages of games that carry Control content and have not had it read yet (the scan reads it).
    pub names_pending: usize,
    pub packages: usize,
}

fn kind_label(meta_type: u8) -> &'static str {
    match meta_type {
        0x80 => "application",
        0x81 => "patch",
        _ => "add-on",
    }
}

pub fn title_size(title: &IndexedTitle) -> u64 {
    title
        .contents
        .iter()
        .filter(|c| c.content_type != "DeltaFragment")
        .map(|c| c.size)
        .sum()
}

fn better(a: &(Part, i32), b: &(Part, i32)) -> std::cmp::Ordering {
    a.0.damaged
        .cmp(&b.0.damaged)
        .then(b.0.version.cmp(&a.0.version))
        .then(b.1.cmp(&a.1))
        .then(a.0.compressed.cmp(&b.0.compressed))
        .then(a.0.path.cmp(&b.0.path))
}

/// Groups an index into games. Only packages found through a folder that is in the list, switched on and meant for games count, so a
/// folder the person removed or paused takes its games with it.
pub fn build(index: &LibraryIndex, config: &LibraryConfig) -> Library {
    let active: BTreeMap<&str, i32> = config
        .sources
        .iter()
        .filter(|s| s.scans_games())
        .map(|s| (s.label.as_str(), s.priority))
        .collect();
    #[derive(Default)]
    struct Pile {
        bases: Vec<(Part, i32)>,
        patches: Vec<(Part, i32)>,
        addons: BTreeMap<String, Vec<(Part, i32)>>,
        files: Vec<FileRef>,
        // (title id, version) -> packages holding it
        seen: BTreeMap<(String, u32), usize>,
        control: Option<Control>,
    }
    struct Control {
        version: u32,
        name: String,
        publisher: String,
        display: String,
        icon: Option<String>,
        from: &'static str,
    }
    let mut piles: BTreeMap<String, Pile> = BTreeMap::new();
    let mut names_pending = 0usize;
    let mut packages = 0usize;
    for package in index.packages.values() {
        let Some(&priority) = active.get(package.source.as_str()) else {
            continue;
        };
        packages += 1;
        let damaged = package.damaged();
        let controls = index.controls_of(package);
        if controls.is_none()
            && package.error.is_none()
            && package
                .titles
                .iter()
                .any(|t| matches!(t.meta_type, 0x80 | 0x81))
        {
            names_pending += 1;
        }
        let mut kinds_by_app: BTreeMap<&str, Vec<&'static str>> = BTreeMap::new();
        for title in &package.titles {
            if !matches!(title.meta_type, 0x80..=0x82) {
                continue;
            }
            kinds_by_app
                .entry(title.application_id.as_str())
                .or_default()
                .push(kind_label(title.meta_type));
            let part = Part {
                title_id: title.title_id.clone(),
                version: title.version,
                size_bytes: title_size(title),
                path: package.path.clone(),
                folder: package.source.clone(),
                compressed: package.compressed,
                damaged,
                has_ticket: package.has_ticket_for(&title.title_id),
                needs_version: title.required_application_version,
                titles_in_file: package.titles.len(),
                mtime_secs: package.mtime_secs,
            };
            let pile = piles.entry(title.application_id.clone()).or_default();
            *pile
                .seen
                .entry((title.title_id.clone(), title.version))
                .or_default() += 1;
            match title.meta_type {
                0x80 => pile.bases.push((part, priority)),
                0x81 => pile.patches.push((part, priority)),
                _ => pile
                    .addons
                    .entry(title.title_id.clone())
                    .or_default()
                    .push((part, priority)),
            }
        }
        for (app, kinds) in kinds_by_app {
            let pile = piles.entry(app.to_string()).or_default();
            pile.files.push(FileRef {
                path: package.path.clone(),
                folder: package.source.clone(),
                size_bytes: package.size_bytes,
                kinds,
                damaged,
                problem: package
                    .error
                    .clone()
                    .or_else(|| package.problems.first().filter(|_| damaged).cloned()),
                compressed: package.compressed,
            });
            if let Some(found) = controls.and_then(|c| {
                c.apps
                    .iter()
                    .find(|a| a.application_id == app && !a.name.is_empty())
            }) {
                // The newest Control content wins (an update brings the newest name and artwork).
                let version = found.control_version.unwrap_or(0);
                let newer = pile.control.as_ref().is_none_or(|c| version > c.version);
                if newer {
                    pile.control = Some(Control {
                        version,
                        name: found.name.clone(),
                        publisher: found.publisher.clone(),
                        display: found.display_version.clone(),
                        icon: found.icon.clone(),
                        from: if found.from == "application" {
                            "base"
                        } else {
                            "update"
                        },
                    });
                }
            }
        }
    }
    let mut games = Vec::with_capacity(piles.len());
    for (application_id, mut pile) in piles {
        pile.bases.sort_by(better);
        pile.patches.sort_by(better);
        let mut extras = BTreeMap::new();
        for (id, mut list) in std::mem::take(&mut pile.addons) {
            list.sort_by(better);
            if let Some((part, _)) = list.into_iter().next() {
                extras.insert(id, part);
            }
        }
        let duplicate = pile.seen.values().any(|&n| n > 1);
        let base = pile.bases.into_iter().next().map(|(p, _)| p);
        let update = pile.patches.into_iter().next().map(|(p, _)| p);
        let damaged = base.as_ref().is_some_and(|p| p.damaged)
            || update.as_ref().is_some_and(|p| p.damaged)
            || extras.values().any(|p| p.damaged);
        let mut folders: Vec<String> = pile.files.iter().map(|f| f.folder.clone()).collect();
        folders.sort();
        folders.dedup();
        let newest_mtime = pile
            .files
            .iter()
            .map(|f| f.path.as_str())
            .filter_map(|p| index.packages.get(p))
            .map(|p| p.mtime_secs)
            .max()
            .unwrap_or(0);
        let (name, publisher, display_version, icon, display_from) = match pile.control {
            Some(c) => (Some(c.name), c.publisher, c.display, c.icon, c.from),
            None => (None, String::new(), String::new(), None, "base"),
        };
        games.push(Game {
            application_id,
            name,
            publisher,
            icon,
            display_version,
            display_from,
            base,
            update,
            extras,
            files: pile.files,
            folders,
            damaged,
            duplicate,
            newest_mtime,
        });
    }
    Library {
        games,
        names_pending,
        packages,
    }
}

// ---------------------------------------------------------------------------------------------
// The card, as far as the library needs to know

/// What one card holds of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardApp {
    pub base: Option<u32>,
    pub patch: Option<u32>,
    /// Extras by title id with the installed version.
    pub addons: BTreeMap<String, u32>,
    /// `sd` or `nand`: where the base lives (updates and extras follow it).
    pub storage: &'static str,
    /// Archived parts (the console lists the update or extra, its files are gone) by title id with where the console keeps
    /// the entry, `sd` or `nand`: bringing a part back goes to the entry's own storage, not to the base's.
    pub hollow: BTreeMap<String, &'static str>,
}

/// The games on a card, by application id. An archived game (the console keeps an entry, the files are gone) is not on the
/// card, and neither is a hollow record.
pub fn card_apps(inventory: &Inventory) -> BTreeMap<String, CardApp> {
    let mut out = BTreeMap::new();
    for app in inventory.apps.iter().filter(|a| !a.is_archived()) {
        let mut entry = CardApp {
            storage: "nand",
            ..CardApp::default()
        };
        for record in app.records.iter().filter(|r| r.is_hollow()) {
            entry.hollow.insert(
                record.title_id.to_ascii_lowercase(),
                if record.storage.contains("sd") {
                    "sd"
                } else {
                    "nand"
                },
            );
        }
        for record in app.records.iter().filter(|r| !r.is_hollow()) {
            match record.kind {
                "application" => {
                    entry.base = Some(record.version);
                    entry.storage = if record.storage.contains("sd") {
                        "sd"
                    } else {
                        "nand"
                    };
                }
                "patch" => entry.patch = Some(record.version),
                "add-on" => {
                    entry
                        .addons
                        .insert(record.title_id.to_ascii_lowercase(), record.version);
                }
                _ => {}
            }
        }
        out.insert(app.application_id.to_ascii_lowercase(), entry);
    }
    out
}

/// The card a list is compared with.
#[derive(Debug, Clone)]
pub struct CardView<'a> {
    pub label: String,
    pub apps: &'a BTreeMap<String, CardApp>,
}

/// How a card compares with one game.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct CardState {
    pub on_card: bool,
    pub base_version: Option<u32>,
    pub update_version: Option<u32>,
    /// Extras on the card.
    pub extras: usize,
    /// The library has the game and the card does not.
    pub new_to_card: bool,
    /// The library's update is newer than the card's (or the card has none).
    pub update_ready: bool,
    /// Extras the library has that the card lacks (or has older).
    pub extras_to_add: usize,
    /// The card has a newer update than the library holds: the library is missing it.
    pub library_missing_update: bool,
    /// Extras on the card the library does not hold.
    pub extras_only_on_card: usize,
    /// `damaged` or `no_game` when the library cannot add it, else null.
    pub cant_add: Option<&'static str>,
    /// What "Add" brings by default (the part title ids), and how much it is.
    pub add_title_ids: Vec<String>,
    pub add_bytes: u64,
}

fn default_parts<'a>(game: &'a Game, card: Option<&CardApp>) -> Vec<&'a Part> {
    let mut out = Vec::new();
    let usable = |p: &&Part| !p.damaged;
    let base_on_card = card.is_some_and(|c| c.base.is_some());
    if !base_on_card {
        out.extend(game.base.iter().filter(usable));
    }
    let have_update = card.and_then(|c| c.patch).unwrap_or(0);
    if let Some(update) = game.update.as_ref().filter(usable)
        && update.version > have_update
        && (base_on_card || game.base.as_ref().is_some_and(|b| !b.damaged))
    {
        out.push(update);
    }
    for (id, extra) in &game.extras {
        let have = card.and_then(|c| c.addons.get(id)).copied();
        if !extra.damaged
            && have.is_none_or(|v| extra.version > v)
            && (base_on_card || game.base.as_ref().is_some_and(|b| !b.damaged))
        {
            out.push(extra);
        }
    }
    out
}

fn card_state(game: &Game, card: &CardApp) -> CardState {
    let on_card = card.base.is_some() || card.patch.is_some() || !card.addons.is_empty();
    let base_on_card = card.base.is_some();
    let new_to_card = !base_on_card && game.base.as_ref().is_some_and(|b| !b.damaged);
    let update_ready = base_on_card
        && game
            .update
            .as_ref()
            .is_some_and(|u| !u.damaged && u.version > card.patch.unwrap_or(0));
    let extras_to_add = game
        .extras
        .iter()
        .filter(|(id, e)| !e.damaged && card.addons.get(*id).is_none_or(|v| e.version > *v))
        .count();
    let library_update = game.update.as_ref().map_or(0, |u| u.version);
    let extras_only_on_card = card
        .addons
        .keys()
        .filter(|id| !game.extras.contains_key(*id))
        .count();
    let parts = default_parts(game, Some(card));
    let cant_add = if !base_on_card && game.base.is_none() {
        Some("no_game")
    } else if !base_on_card && game.base.as_ref().is_some_and(|b| b.damaged) {
        Some("damaged")
    } else {
        None
    };
    CardState {
        on_card,
        base_version: card.base,
        update_version: card.patch,
        extras: card.addons.len(),
        new_to_card,
        update_ready,
        extras_to_add,
        library_missing_update: card.patch.is_some_and(|p| p > library_update),
        extras_only_on_card,
        cant_add,
        add_title_ids: parts.iter().map(|p| p.title_id.clone()).collect(),
        add_bytes: parts.iter().map(|p| p.size_bytes).sum(),
    }
}

/// The state of a game the card does not hold at all.
fn card_state_absent(game: &Game) -> CardState {
    card_state(
        game,
        &CardApp {
            storage: "nand",
            ..CardApp::default()
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Rows

/// The tags a row can carry, most important first (the screen says each in words; colour is never the only signal).
pub const TAGS: [&str; 12] = [
    "damaged",
    "no_base",
    "missing_update",
    "missing_extras",
    "duplicate",
    "new_to_card",
    "update_ready",
    "extras_ready",
    "on_card",
    "not_on_card",
    "cant_add",
    "complete",
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VersionInfo {
    pub version: u32,
    /// The release number (`version >> 16`) of an update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<u32>,
    /// The version label the game shows ("1.0.4") when its Control content belongs to this part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ExtrasCount {
    /// Extras the library holds.
    pub have: usize,
    /// Extras known for the game: the library's, plus any the card holds that the library does not.
    pub known: usize,
}

/// One game as a light row.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GameRow {
    pub id: String,
    /// The game's own name; null when nothing could name it (then `label` is a stand-in built from its title id).
    pub name: Option<String>,
    /// `control` (its Control content), `online` (the optional title list) or `title_id`.
    pub name_source: &'static str,
    /// Always set: the name, or a plain stand-in such as `Game 0100e63013e60000`.
    pub label: String,
    pub publisher: String,
    /// The artwork in the icon cache, when the scan stored it.
    pub icon: Option<String>,
    pub base: Option<VersionInfo>,
    pub update: Option<VersionInfo>,
    pub extras: ExtrasCount,
    /// The game, its newest update and every extra the library holds.
    pub size_bytes: u64,
    /// The folders the game's files were found in.
    pub folders: Vec<String>,
    pub files: usize,
    pub tags: Vec<&'static str>,
    /// The group the row sits in for the chosen grouping (a letter, a folder or a status).
    pub group: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<CardState>,
}

pub fn standin(application_id: &str) -> String {
    format!("Game {application_id}")
}

fn letter_of(label: &str) -> String {
    label
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| {
            if c.is_ascii_alphabetic() {
                c.to_ascii_uppercase().to_string()
            } else {
                "#".to_string()
            }
        })
        .unwrap_or_else(|| "#".to_string())
}

/// The needed-version check: an extra that says it needs a newer game than the library holds means the library is missing an update.
fn needs_newer_game(game: &Game) -> bool {
    let have = game
        .update
        .as_ref()
        .map(|u| u.version)
        .or_else(|| game.base.as_ref().map(|b| b.version))
        .unwrap_or(0);
    game.extras
        .values()
        .filter_map(|e| e.needs_version)
        .any(|needed| needed > have)
}

fn tags_of(game: &Game, card: Option<&CardState>) -> Vec<&'static str> {
    let mut tags = Vec::new();
    if game.damaged {
        tags.push("damaged");
    }
    if game.base.is_none() {
        tags.push("no_base");
    }
    let missing_update = needs_newer_game(game) || card.is_some_and(|c| c.library_missing_update);
    if missing_update {
        tags.push("missing_update");
    }
    let missing_extras = card.is_some_and(|c| c.extras_only_on_card > 0);
    if missing_extras {
        tags.push("missing_extras");
    }
    if game.duplicate {
        tags.push("duplicate");
    }
    if let Some(c) = card {
        if c.new_to_card {
            tags.push("new_to_card");
        }
        if c.update_ready {
            tags.push("update_ready");
        }
        // Extras for a game that is already there. A game that is new to the card brings its extras with it, so it is "new to the card", not
        // "extras ready": counting it would tell the person their card is behind on content for games it does not even hold.
        if c.extras_to_add > 0 && c.on_card && !c.new_to_card {
            tags.push("extras_ready");
        }
        tags.push(if c.on_card { "on_card" } else { "not_on_card" });
        if c.cant_add.is_some() {
            tags.push("cant_add");
        }
    }
    let problem = game.damaged || game.base.is_none() || missing_update || missing_extras;
    if !problem {
        tags.push("complete");
    }
    tags
}

fn status_group(tags: &[&str]) -> &'static str {
    if tags.iter().any(|t| {
        matches!(
            *t,
            "damaged" | "no_base" | "missing_update" | "missing_extras"
        )
    }) {
        "needs_attention"
    } else if tags
        .iter()
        .any(|t| matches!(*t, "new_to_card" | "update_ready" | "extras_ready"))
    {
        "ready"
    } else {
        "complete"
    }
}

/// Names a game: its Control name, else the optional online list, else a stand-in.
fn name_of(game: &Game, names: &dyn NameBook) -> (Option<String>, &'static str, String) {
    if let Some(name) = game.name.as_ref().filter(|n| !n.is_empty()) {
        return (Some(name.clone()), "control", name.clone());
    }
    if let Some((name, _)) = names.name_of(&game.application_id) {
        return (Some(name.clone()), "online", name);
    }
    (None, "title_id", standin(&game.application_id))
}

fn version_info(part: &Part, display: Option<&str>) -> VersionInfo {
    VersionInfo {
        version: part.version,
        release: (part.version.is_multiple_of(65536) && part.version > 0)
            .then_some(part.version >> 16),
        display: display.filter(|d| !d.is_empty()).map(str::to_string),
    }
}

fn row_of(game: &Game, names: &dyn NameBook, card: Option<&CardView>, group: GroupBy) -> GameRow {
    let (name, name_source, label) = name_of(game, names);
    let card_state = card.map(|c| match c.apps.get(&game.application_id) {
        Some(app) => self::card_state(game, app),
        None => card_state_absent(game),
    });
    let tags = tags_of(game, card_state.as_ref());
    let size_bytes = game.base.as_ref().map_or(0, |p| p.size_bytes)
        + game.update.as_ref().map_or(0, |p| p.size_bytes)
        + game.extras.values().map(|p| p.size_bytes).sum::<u64>();
    let known = game.extras.len()
        + card.map_or(0, |c| {
            c.apps.get(&game.application_id).map_or(0, |a| {
                a.addons
                    .keys()
                    .filter(|id| !game.extras.contains_key(*id))
                    .count()
            })
        });
    let display = (!game.display_version.is_empty()).then_some(game.display_version.as_str());
    let group_key = match group {
        GroupBy::None => String::new(),
        GroupBy::Letter => letter_of(&label),
        GroupBy::Folder => game
            .base
            .as_ref()
            .map(|b| b.folder.clone())
            .or_else(|| game.folders.first().cloned())
            .unwrap_or_default(),
        GroupBy::Status => status_group(&tags).to_string(),
    };
    GameRow {
        id: game.application_id.clone(),
        name,
        name_source,
        label,
        publisher: game.publisher.clone(),
        icon: game.icon.clone(),
        base: game.base.as_ref().map(|p| {
            version_info(
                p,
                (game.display_from == "base").then_some(display).flatten(),
            )
        }),
        update: game.update.as_ref().map(|p| {
            version_info(
                p,
                (game.display_from == "update").then_some(display).flatten(),
            )
        }),
        extras: ExtrasCount {
            have: game.extras.len(),
            known,
        },
        size_bytes,
        folders: game.folders.clone(),
        files: game.files.len(),
        tags,
        group: group_key,
        card: card_state,
    }
}

// ---------------------------------------------------------------------------------------------
// The list

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupBy {
    #[default]
    None,
    Letter,
    Folder,
    Status,
}

impl GroupBy {
    pub fn parse(text: Option<&str>) -> Result<Self, String> {
        match text.unwrap_or("none") {
            "none" | "" => Ok(Self::None),
            "letter" => Ok(Self::Letter),
            "folder" => Ok(Self::Folder),
            "status" => Ok(Self::Status),
            other => Err(format!(
                "group must be none, letter, folder or status, not {other}"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Name,
    Newest,
    Size,
}

impl SortBy {
    pub fn parse(text: Option<&str>) -> Result<Self, String> {
        match text.unwrap_or("name") {
            "name" | "" => Ok(Self::Name),
            "newest" => Ok(Self::Newest),
            "size" => Ok(Self::Size),
            other => Err(format!("sort must be name, newest or size, not {other}")),
        }
    }
}

/// The filters a screen offers (any of the chosen ones matches). Every one also has a live count.
pub const FILTERS: [&str; 13] = [
    "complete",
    "missing_update",
    "missing_extras",
    "damaged",
    "duplicate",
    "no_base",
    "on_card",
    "not_on_card",
    "new_to_card",
    "update_ready",
    "extras_ready",
    "ready",
    "cant_add",
];

pub fn is_filter(id: &str) -> bool {
    FILTERS.contains(&id)
}

fn has_filter(row: &GameRow, id: &str) -> bool {
    if id == "ready" {
        return row
            .tags
            .iter()
            .any(|t| matches!(*t, "new_to_card" | "update_ready" | "extras_ready"));
    }
    row.tags.contains(&id)
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub query: String,
    pub filters: Vec<String>,
    pub folder: Option<String>,
    pub sort: SortBy,
    pub group: GroupBy,
    pub offset: usize,
    /// Rows to send; 0 means 5,000 (the most one call sends).
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct FilterCounts {
    pub all: usize,
    pub complete: usize,
    pub missing_update: usize,
    pub missing_extras: usize,
    pub damaged: usize,
    pub duplicate: usize,
    pub no_base: usize,
    pub on_card: usize,
    pub not_on_card: usize,
    pub new_to_card: usize,
    pub update_ready: usize,
    pub extras_ready: usize,
    pub ready: usize,
    pub cant_add: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GroupInfo {
    pub key: String,
    pub count: usize,
    /// Position of the group's first row among all matching rows.
    pub start: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FolderCount {
    pub label: String,
    pub games: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ListView {
    /// Games in the library (active folders), whatever the query says.
    pub total: usize,
    /// Games that match the query and filters.
    pub matched: usize,
    pub offset: usize,
    pub limit: usize,
    pub rows: Vec<GameRow>,
    /// Counts per filter over the games that match the search and the folder, so a chip's number is what it would show.
    pub counts: FilterCounts,
    pub groups: Vec<GroupInfo>,
    pub folders: Vec<FolderCount>,
    /// Packages the library holds, and how many of them still wait for their game name to be read (the next scan reads it).
    pub packages: usize,
    pub names_pending: usize,
    /// The card the rows were compared with.
    pub card: Option<String>,
}

fn matches_query(game: &Game, row: &GameRow, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let mut hay = String::new();
    hay.push_str(&row.label.to_lowercase());
    hay.push(' ');
    hay.push_str(&row.publisher.to_lowercase());
    hay.push(' ');
    hay.push_str(&game.application_id);
    for id in game.extras.keys() {
        hay.push(' ');
        hay.push_str(id);
    }
    for folder in &game.folders {
        hay.push(' ');
        hay.push_str(&folder.to_lowercase());
    }
    tokens.iter().all(|t| hay.contains(t))
}

fn count_into(counts: &mut FilterCounts, row: &GameRow) {
    counts.all += 1;
    for tag in &row.tags {
        match *tag {
            "complete" => counts.complete += 1,
            "missing_update" => counts.missing_update += 1,
            "missing_extras" => counts.missing_extras += 1,
            "damaged" => counts.damaged += 1,
            "duplicate" => counts.duplicate += 1,
            "no_base" => counts.no_base += 1,
            "on_card" => counts.on_card += 1,
            "not_on_card" => counts.not_on_card += 1,
            "new_to_card" => counts.new_to_card += 1,
            "update_ready" => counts.update_ready += 1,
            "extras_ready" => counts.extras_ready += 1,
            "cant_add" => counts.cant_add += 1,
            _ => {}
        }
    }
    if has_filter(row, "ready") {
        counts.ready += 1;
    }
}

fn group_order(group: GroupBy, key: &str) -> (usize, String) {
    match group {
        GroupBy::Status => (
            match key {
                "needs_attention" => 0,
                "ready" => 1,
                _ => 2,
            },
            String::new(),
        ),
        // "#" (names that do not start with a letter) goes last.
        GroupBy::Letter => (usize::from(key == "#"), key.to_string()),
        _ => (0, key.to_lowercase()),
    }
}

/// Filters, sorts, groups and pages the games of a library into light rows.
pub fn list(
    library: &Library,
    names: &dyn NameBook,
    card: Option<&CardView>,
    query: &ListQuery,
) -> ListView {
    let tokens: Vec<String> = query
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let mut counts = FilterCounts::default();
    let mut folder_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut rows: Vec<(&Game, GameRow)> = Vec::new();
    for game in &library.games {
        let row = row_of(game, names, card, query.group);
        if !matches_query(game, &row, &tokens) {
            continue;
        }
        for folder in &game.folders {
            *folder_counts.entry(folder.clone()).or_default() += 1;
        }
        if let Some(folder) = &query.folder
            && !game.folders.contains(folder)
        {
            continue;
        }
        count_into(&mut counts, &row);
        if !query.filters.is_empty() && !query.filters.iter().any(|f| has_filter(&row, f)) {
            continue;
        }
        rows.push((game, row));
    }
    let sort_key = |row: &GameRow| row.label.to_lowercase();
    rows.sort_by(|(ga, a), (gb, b)| {
        let order = match query.sort {
            SortBy::Name => std::cmp::Ordering::Equal,
            SortBy::Newest => gb.newest_mtime.cmp(&ga.newest_mtime),
            SortBy::Size => b.size_bytes.cmp(&a.size_bytes),
        };
        group_order(query.group, &a.group)
            .cmp(&group_order(query.group, &b.group))
            .then(order)
            .then_with(|| sort_key(a).cmp(&sort_key(b)))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut groups: Vec<GroupInfo> = Vec::new();
    if query.group != GroupBy::None {
        for (position, (_, row)) in rows.iter().enumerate() {
            match groups.last_mut() {
                Some(last) if last.key == row.group => last.count += 1,
                _ => groups.push(GroupInfo {
                    key: row.group.clone(),
                    count: 1,
                    start: position,
                }),
            }
        }
    }
    let matched = rows.len();
    let limit = if query.limit == 0 {
        5000
    } else {
        query.limit.min(5000)
    };
    let page: Vec<GameRow> = rows
        .into_iter()
        .skip(query.offset)
        .take(limit)
        .map(|(_, r)| r)
        .collect();
    ListView {
        total: library.games.len(),
        matched,
        offset: query.offset,
        limit,
        rows: page,
        counts,
        groups,
        folders: folder_counts
            .into_iter()
            .map(|(label, games)| FolderCount { label, games })
            .collect(),
        packages: library.packages,
        names_pending: library.names_pending,
        card: card.map(|c| c.label.clone()),
    }
}

// ---------------------------------------------------------------------------------------------
// One game, part by part

/// One part of a game: the game itself, its update, or one extra.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PartRow {
    pub title_id: String,
    /// `application`, `patch` (update) or `add-on` (extra), the same words as the card's parts.
    pub kind: &'static str,
    /// Extras: the number shown ("Extra 3").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    /// `…b003`: the end of the id.
    pub short_id: String,
    pub version: u32,
    /// Updates: the release number (`version >> 16`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<u32>,
    pub size_bytes: u64,
    /// The name when one is known (extras: the optional title list or a package's file name; the game: its Control content).
    pub name: Option<String>,
    pub name_source: Option<&'static str>,
    /// Always set: the name or a plain stand-in.
    pub label: String,
    /// The library holds it (false: only the card has it).
    pub in_library: bool,
    pub folder: Option<String>,
    /// Only the file name (the folder is `folder`); the full path is in `files`.
    pub file: Option<String>,
    pub compressed: bool,
    pub damaged: bool,
    /// With a card: the card holds it, and at which version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_card: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_version: Option<u32>,
    /// With a card: adding would bring it (the card lacks it or has an older one).
    pub addable: bool,
    /// Ticked by default when the game is added.
    pub selected_by_default: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FoundFile {
    pub path: String,
    pub folder: String,
    pub file: String,
    pub size_bytes: u64,
    /// What the file holds: `application`, `patch`, `add-on`.
    pub kinds: Vec<&'static str>,
    pub damaged: bool,
    pub problem: Option<String>,
    pub compressed: bool,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct ExtrasSummary {
    pub have: usize,
    pub known: usize,
    pub size_bytes: u64,
    pub named: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameDetail {
    pub game: GameRow,
    pub base: Option<PartRow>,
    pub update: Option<PartRow>,
    pub extras: Vec<PartRow>,
    pub extras_summary: ExtrasSummary,
    pub files: Vec<FoundFile>,
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Numbers for extras (the id's own index when every extra has one and they differ; else the position in id order).
fn numbers(application_id: &str, ids: &[String]) -> Vec<(u32, u32)> {
    let indexes: Vec<Option<u32>> = ids
        .iter()
        .map(|id| titlenames::addon_index(application_id, id))
        .collect();
    let mut sorted: Vec<u32> = indexes.iter().flatten().copied().collect();
    sorted.sort_unstable();
    sorted.dedup();
    let unique =
        sorted.len() == ids.len() && indexes.iter().all(Option::is_some) && !sorted.contains(&0);
    ids.iter()
        .enumerate()
        .map(|(position, _)| {
            let ordinal = position as u32 + 1;
            let number = if unique {
                indexes[position].unwrap_or(ordinal)
            } else {
                ordinal
            };
            (ordinal, number)
        })
        .collect()
}

fn part_row(
    part: &Part,
    kind: &'static str,
    card: Option<&CardApp>,
    selected: &BTreeSet<&str>,
) -> PartRow {
    let card_version = card.and_then(|app| match kind {
        "application" => app.base,
        "patch" => app.patch,
        _ => app.addons.get(&part.title_id).copied(),
    });
    PartRow {
        title_id: part.title_id.clone(),
        kind,
        number: None,
        short_id: titlenames::short_id(&part.title_id),
        version: part.version,
        release: (kind == "patch").then_some(part.version >> 16),
        size_bytes: part.size_bytes,
        name: None,
        name_source: None,
        label: String::new(),
        in_library: true,
        folder: Some(part.folder.clone()),
        file: Some(file_name(&part.path)),
        compressed: part.compressed,
        damaged: part.damaged,
        on_card: card.map(|_| card_version.is_some()),
        card_version,
        addable: card.is_some() && card_version.is_none_or(|v| part.version > v) && !part.damaged,
        selected_by_default: selected.contains(part.title_id.as_str()),
    }
}

/// The detail of one game: the base, the update and every extra as its own row, and every file with its folder.
pub fn detail(
    library: &Library,
    application_id: &str,
    names: &dyn NameBook,
    card: Option<&CardView>,
) -> Option<GameDetail> {
    let id = application_id.to_ascii_lowercase();
    let game = library.games.iter().find(|g| g.application_id == id)?;
    let row = row_of(game, names, card, GroupBy::None);
    let card_app = card.and_then(|c| c.apps.get(&id));
    let absent = CardApp {
        storage: "nand",
        ..CardApp::default()
    };
    let card_pair = card.map(|_| card_app.unwrap_or(&absent));
    let selected: BTreeSet<&str> = match row.card.as_ref() {
        Some(c) => c.add_title_ids.iter().map(String::as_str).collect(),
        None => default_parts(game, None)
            .into_iter()
            .map(|p| p.title_id.as_str())
            .collect(),
    };
    let mut base = game
        .base
        .as_ref()
        .map(|p| part_row(p, "application", card_pair, &selected));
    if let Some(b) = base.as_mut() {
        b.name = row.name.clone();
        b.name_source = row.name.as_ref().map(|_| row.name_source);
        b.label = row.label.clone();
    }
    let mut update = game
        .update
        .as_ref()
        .map(|p| part_row(p, "patch", card_pair, &selected));
    if let Some(u) = update.as_mut() {
        u.label = format!("Update {}", u.release.unwrap_or(0));
    }
    // Every extra the library holds, then the ones only the card holds, in id order.
    let mut ids: Vec<String> = game.extras.keys().cloned().collect();
    if let Some(app) = card_app {
        for id in app.addons.keys() {
            if !game.extras.contains_key(id) {
                ids.push(id.clone());
            }
        }
    }
    ids.sort();
    let numbered = numbers(&game.application_id, &ids);
    let mut extras = Vec::with_capacity(ids.len());
    let mut summary = ExtrasSummary::default();
    for (position, extra_id) in ids.iter().enumerate() {
        let (_, number) = numbered[position];
        let mut r = match game.extras.get(extra_id) {
            Some(part) => part_row(part, "add-on", card_pair, &selected),
            None => {
                let version = card_app
                    .and_then(|a| a.addons.get(extra_id))
                    .copied()
                    .unwrap_or(0);
                PartRow {
                    title_id: extra_id.clone(),
                    kind: "add-on",
                    number: None,
                    short_id: titlenames::short_id(extra_id),
                    version,
                    release: None,
                    size_bytes: 0,
                    name: None,
                    name_source: None,
                    label: String::new(),
                    in_library: false,
                    folder: None,
                    file: None,
                    compressed: false,
                    damaged: false,
                    on_card: Some(true),
                    card_version: Some(version),
                    addable: false,
                    selected_by_default: false,
                }
            }
        };
        r.number = Some(number);
        if let Some((name, source)) = names.name_of(extra_id) {
            r.label = name.clone();
            r.name = Some(name);
            r.name_source = Some(source);
            summary.named += 1;
        } else {
            r.label = titlenames::extra_standin(number, &r.short_id);
        }
        if r.in_library {
            summary.have += 1;
            summary.size_bytes += r.size_bytes;
        }
        summary.known += 1;
        extras.push(r);
    }
    let files = game
        .files
        .iter()
        .map(|f| FoundFile {
            path: f.path.clone(),
            folder: f.folder.clone(),
            file: file_name(&f.path),
            size_bytes: f.size_bytes,
            kinds: f.kinds.clone(),
            damaged: f.damaged,
            problem: f.problem.clone(),
            compressed: f.compressed,
        })
        .collect();
    Some(GameDetail {
        game: row,
        base,
        update,
        extras,
        extras_summary: summary,
        files,
    })
}

// ---------------------------------------------------------------------------------------------
// Choosing what to add

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SelectItem {
    pub application_id: String,
    /// The parts to add (title ids); empty means the sensible default: what the card lacks or has older.
    #[serde(default)]
    pub title_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SelectedPart {
    pub title_id: String,
    pub kind: &'static str,
    pub version: u32,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SelectedPackage {
    pub path: String,
    pub folder: String,
    pub application_id: String,
    pub title_ids: Vec<String>,
    /// `sd` or `nand` when the game is on the card already (updates and extras follow its base); else null (the person chooses).
    pub storage: Option<&'static str>,
    pub size_bytes: u64,
    /// The file holds more titles than were chosen: the installer takes everything in a file.
    pub whole_file: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SelectedGame {
    pub application_id: String,
    pub label: String,
    pub parts: Vec<SelectedPart>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Refused {
    pub application_id: String,
    pub label: String,
    /// `unknown_game`, `damaged`, `no_game` or `nothing_to_add`.
    pub code: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Selection {
    pub packages: Vec<SelectedPackage>,
    pub games: Vec<SelectedGame>,
    pub refused: Vec<Refused>,
    pub size_bytes: u64,
}

/// Turns "add these games (or these parts)" into the packages to install. A package is listed once even when several parts
/// live in it.
pub fn select(
    library: &Library,
    names: &dyn NameBook,
    card: Option<&CardView>,
    items: &[SelectItem],
) -> Selection {
    let mut out = Selection {
        packages: Vec::new(),
        games: Vec::new(),
        refused: Vec::new(),
        size_bytes: 0,
    };
    let mut by_path: BTreeMap<String, usize> = BTreeMap::new();
    for item in items {
        let id = item.application_id.to_ascii_lowercase();
        let Some(game) = library.games.iter().find(|g| g.application_id == id) else {
            out.refused.push(Refused {
                label: standin(&id),
                application_id: id,
                code: "unknown_game",
            });
            continue;
        };
        let (_, _, label) = name_of(game, names);
        let card_app = card.and_then(|c| c.apps.get(&id));
        let mut parts: Vec<(&Part, &'static str)> = Vec::new();
        if item.title_ids.is_empty() {
            for p in default_parts(game, card_app) {
                let kind = if game.base.as_ref().is_some_and(|b| b.title_id == p.title_id) {
                    "application"
                } else if game
                    .update
                    .as_ref()
                    .is_some_and(|u| u.title_id == p.title_id)
                {
                    "patch"
                } else {
                    "add-on"
                };
                parts.push((p, kind));
            }
        } else {
            for wanted in &item.title_ids {
                let wanted = wanted.to_ascii_lowercase();
                if let Some(b) = game.base.as_ref().filter(|b| b.title_id == wanted) {
                    parts.push((b, "application"));
                } else if let Some(u) = game.update.as_ref().filter(|u| u.title_id == wanted) {
                    parts.push((u, "patch"));
                } else if let Some(e) = game.extras.get(&wanted) {
                    parts.push((e, "add-on"));
                }
            }
        }
        if parts.is_empty() {
            let code = if game.base.is_none() && !card_app.is_some_and(|c| c.base.is_some()) {
                "no_game"
            } else if game.damaged {
                "damaged"
            } else {
                "nothing_to_add"
            };
            out.refused.push(Refused {
                application_id: id,
                label,
                code,
            });
            continue;
        }
        if parts.iter().any(|(p, _)| p.damaged) {
            out.refused.push(Refused {
                application_id: id,
                label,
                code: "damaged",
            });
            continue;
        }
        let game_storage = card_app.filter(|c| c.base.is_some()).map(|c| c.storage);
        for (part, _) in &parts {
            // A part the console lists but has no files for goes back where its entry is; the rest follow the base.
            let storage = card_app
                .filter(|c| c.base.is_some())
                .and_then(|c| c.hollow.get(&part.title_id.to_ascii_lowercase()).copied())
                .or(game_storage);
            let at = *by_path.entry(part.path.clone()).or_insert_with(|| {
                out.packages.push(SelectedPackage {
                    path: part.path.clone(),
                    folder: part.folder.clone(),
                    application_id: id.clone(),
                    title_ids: Vec::new(),
                    storage,
                    size_bytes: 0,
                    whole_file: false,
                });
                out.packages.len() - 1
            });
            let package = &mut out.packages[at];
            if !package.title_ids.contains(&part.title_id) {
                package.title_ids.push(part.title_id.clone());
                package.size_bytes += part.size_bytes;
                package.whole_file = package.title_ids.len() < part.titles_in_file;
            }
        }
        let selected = SelectedGame {
            application_id: id,
            label,
            parts: parts
                .iter()
                .map(|&(p, kind)| SelectedPart {
                    title_id: p.title_id.clone(),
                    kind,
                    version: p.version,
                    size_bytes: p.size_bytes,
                })
                .collect(),
        };
        out.size_bytes += selected.parts.iter().map(|p| p.size_bytes).sum::<u64>();
        out.games.push(selected);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Folders

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct FolderCounts {
    /// Package files the index holds for the folder.
    pub files: usize,
    pub games: usize,
    pub updates: usize,
    pub extras: usize,
    pub damaged: usize,
}

/// One folder of the library as the screen shows it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FolderStatus {
    pub label: String,
    pub path: String,
    /// `games`, `firmware`, `apps` or `themes`.
    pub purpose: String,
    pub enabled: bool,
    pub priority: i32,
    /// `ready`, `not_scanned`, `paused`, `unreachable` or `not_scanned_here` (a folder for another purpose).
    pub state: &'static str,
    /// Whether the folder answered just now; null when it was not asked (paused folders, other purposes).
    pub reachable: Option<bool>,
    /// When this folder was last looked through (unix seconds; an index from before folders were marked one by one gives the time
    /// the whole index was last brought up to date); null when the folder has nothing indexed and was never looked through.
    pub last_scan: Option<i64>,
    pub counts: FolderCounts,
    /// What the packages the index holds for this folder add up to, in bytes (the files themselves).
    pub size_bytes: u64,
    /// Free and total space of the drive the folder is on, when it answered and the system could say.
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// Whether the folder looks different from when it was last looked through (something added, removed or renamed at its top or
    /// one level down; changes deeper than that are found by looking through it). Null when that cannot be told: never looked
    /// through, paused, not reachable, or looked through before folders were marked.
    pub changed: Option<bool>,
}

/// What asking one folder just now found (the caller does the reading, with its own time limit).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderProbe {
    pub reachable: bool,
    /// `library::folder_fingerprint` of the folder now.
    pub fingerprint: Option<String>,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// The folders with the counts the saved index holds for each. `reachable` is asked once per enabled games folder.
pub fn folders(
    config: &LibraryConfig,
    index: &LibraryIndex,
    reachable: &dyn Fn(&LibrarySource) -> bool,
) -> Vec<FolderStatus> {
    folders_with(config, index, &|source| FolderProbe {
        reachable: reachable(source),
        ..FolderProbe::default()
    })
}

/// `folders` with everything the probe knows: free space, and whether the folder changed since it was looked through.
pub fn folders_with(
    config: &LibraryConfig,
    index: &LibraryIndex,
    probe: &dyn Fn(&LibrarySource) -> FolderProbe,
) -> Vec<FolderStatus> {
    config
        .sources
        .iter()
        .map(|source| {
            let mut counts = FolderCounts::default();
            let mut size_bytes = 0u64;
            for package in index.packages.values().filter(|p| p.source == source.label) {
                count_package(&mut counts, package);
                size_bytes += package.size_bytes;
            }
            let games_folder = source.purpose == PURPOSE_GAMES;
            let asked = (source.enabled && games_folder).then(|| probe(source));
            let reach = asked.as_ref().map(|p| p.reachable);
            let mark = index.folder_marks.get(&source.label);
            let state = if !games_folder {
                "not_scanned_here"
            } else if !source.enabled {
                "paused"
            } else if reach == Some(false) {
                "unreachable"
            } else if counts.files == 0 && mark.is_none() {
                "not_scanned"
            } else {
                "ready"
            };
            let changed = match (&asked, mark) {
                (Some(now), Some(mark)) if now.reachable && !mark.fingerprint.is_empty() => now
                    .fingerprint
                    .as_ref()
                    .map(|fingerprint| *fingerprint != mark.fingerprint),
                _ => None,
            };
            FolderStatus {
                label: source.label.clone(),
                path: source.path.display().to_string(),
                purpose: source.purpose.clone(),
                enabled: source.enabled,
                priority: source.priority,
                state,
                reachable: reach,
                last_scan: mark.map(|m| m.looked_at).or_else(|| {
                    (counts.files > 0 && index.updated_at > 0).then_some(index.updated_at)
                }),
                counts,
                size_bytes,
                free_bytes: asked.as_ref().and_then(|p| p.free_bytes),
                total_bytes: asked.as_ref().and_then(|p| p.total_bytes),
                changed,
            }
        })
        .collect()
}

fn count_package(counts: &mut FolderCounts, package: &IndexedPackage) {
    counts.files += 1;
    if package.damaged() {
        counts.damaged += 1;
    }
    for title in &package.titles {
        match title.meta_type {
            0x80 => counts.games += 1,
            0x81 => counts.updates += 1,
            0x82 => counts.extras += 1,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::library::{
        IndexedContent, IndexedControl, LibraryConfig, LibrarySource, PackageControls,
    };
    use crate::core::titlenames::NoNames;

    const APP: &str = "0100aaaa00000000";
    const APP2: &str = "0100bbbb00000000";

    fn title(
        id: &str,
        version: u32,
        meta_type: u8,
        app: &str,
        size: u64,
        needs: Option<u32>,
    ) -> IndexedTitle {
        IndexedTitle {
            title_id: id.into(),
            version,
            meta_type,
            kind: kind_label(meta_type).into(),
            application_id: app.into(),
            application_id_from_meta: true,
            meta_nca: String::new(),
            attributes: 0,
            related_id: None,
            required_system_version: None,
            required_application_version: needs,
            extended_header_len: 0,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: vec![
                IndexedContent {
                    id: "aa".into(),
                    size,
                    content_type: "Program".into(),
                    present: true,
                },
                IndexedContent {
                    id: "bb".into(),
                    size: 999,
                    content_type: "DeltaFragment".into(),
                    present: true,
                },
            ],
        }
    }

    fn package(path: &str, source: &str, titles: Vec<IndexedTitle>) -> IndexedPackage {
        IndexedPackage {
            path: path.into(),
            source: source.into(),
            size_bytes: 1000,
            mtime_secs: 5,
            mtime_nanos: 0,
            extension: "nsp".into(),
            container: "nsp".into(),
            compressed: false,
            entries: 1,
            nca_files: 1,
            meta_ncas: 1,
            compressed_files: 0,
            ticket_files: 0,
            certificate_files: 0,
            problems: vec![],
            error: None,
            titles,
            tickets: vec![],
            display_hint: "Some File Name [0100aaaa00000000][v0]".into(),
            scanned_at: 1,
        }
    }

    fn config() -> LibraryConfig {
        LibraryConfig {
            version: 1,
            sources: vec![
                LibrarySource {
                    label: "one".into(),
                    path: "/games/one".into(),
                    priority: 1,
                    enabled: true,
                    include: vec![],
                    exclude: vec![],
                    purpose: "games".into(),
                },
                LibrarySource {
                    label: "two".into(),
                    path: "/games/two".into(),
                    priority: 2,
                    enabled: true,
                    include: vec![],
                    exclude: vec![],
                    purpose: "games".into(),
                },
                LibrarySource {
                    label: "fw".into(),
                    path: "/firmware".into(),
                    priority: 0,
                    enabled: true,
                    include: vec![],
                    exclude: vec![],
                    purpose: "firmware".into(),
                },
            ],
        }
    }

    fn index() -> LibraryIndex {
        let mut index = LibraryIndex::default();
        let mut add = |p: IndexedPackage| {
            index.packages.insert(p.path.clone(), p);
        };
        add(package(
            "/games/one/a/base.nsp",
            "one",
            vec![title(APP, 0, 0x80, APP, 5000, None)],
        ));
        add(package(
            "/games/one/a/upd.nsp",
            "one",
            vec![title("0100aaaa00000800", 131072, 0x81, APP, 700, None)],
        ));
        add(package(
            "/games/one/a/dlc1.nsp",
            "one",
            vec![title("0100aaaa00001001", 0, 0x82, APP, 300, Some(196608))],
        ));
        add(package(
            "/games/two/a/dlc2.nsp",
            "two",
            vec![title("0100aaaa00001002", 0, 0x82, APP, 200, None)],
        ));
        // The same update in a second folder: a duplicate.
        add(package(
            "/games/two/a/upd.nsp",
            "two",
            vec![title("0100aaaa00000800", 131072, 0x81, APP, 700, None)],
        ));
        add(package(
            "/games/one/b/base.nsp",
            "one",
            vec![title(APP2, 0, 0x80, APP2, 100, None)],
        ));
        // A folder of another purpose and a package of a folder that is not in the list never count.
        add(package(
            "/firmware/x.nsp",
            "fw",
            vec![title(
                "0100cccc00000000",
                0,
                0x80,
                "0100cccc00000000",
                1,
                None,
            )],
        ));
        add(package(
            "/gone/y.nsp",
            "removed",
            vec![title(
                "0100dddd00000000",
                0,
                0x80,
                "0100dddd00000000",
                1,
                None,
            )],
        ));
        index.updated_at = 77;
        index.controls.insert(
            "/games/one/a/base.nsp".into(),
            PackageControls {
                size_bytes: 1000,
                mtime_secs: 5,
                mtime_nanos: 0,
                apps: vec![IndexedControl {
                    application_id: APP.into(),
                    name: "Alpha Quest".into(),
                    publisher: "Alpha Games".into(),
                    display_version: "1.0.0".into(),
                    from: "application".into(),
                    control_version: Some(0),
                    icon: Some("/cache/icons/a.jpg".into()),
                    problem: None,
                }],
                error: None,
            },
        );
        index
    }

    fn library() -> Library {
        build(&index(), &config())
    }

    #[test]
    fn games_are_grouped_by_application_and_only_active_games_folders_count() {
        let lib = library();
        assert_eq!(
            lib.games.len(),
            2,
            "firmware folder and removed folder are not games"
        );
        let a = &lib.games[0];
        assert_eq!(a.application_id, APP);
        assert_eq!(a.name.as_deref(), Some("Alpha Quest"));
        assert_eq!(a.extras.len(), 2);
        assert_eq!(a.update.as_ref().unwrap().version, 131072);
        assert_eq!(
            a.base.as_ref().unwrap().size_bytes,
            5000,
            "delta fragments are not counted"
        );
        assert!(a.duplicate, "the same update is in two folders");
        assert_eq!(a.folders, vec!["one".to_string(), "two".to_string()]);
        assert_eq!(
            lib.names_pending, 3,
            "the update, the second update and the other game have no Control read yet"
        );
        assert!(lib.games[1].name.is_none());
    }

    #[test]
    fn a_game_without_a_name_gets_a_stand_in_from_its_title_id_never_the_file_name() {
        let view = list(&library(), &NoNames, None, &ListQuery::default());
        let b = view.rows.iter().find(|r| r.id == APP2).unwrap();
        assert_eq!(b.name, None);
        assert_eq!(b.name_source, "title_id");
        assert_eq!(b.label, format!("Game {APP2}"));
        assert!(!b.label.contains("Some File Name"));
    }

    #[test]
    fn rows_carry_versions_extras_size_tags_and_the_missing_update_from_what_an_extra_needs() {
        let view = list(&library(), &NoNames, None, &ListQuery::default());
        let a = view.rows.iter().find(|r| r.id == APP).unwrap();
        assert_eq!(a.base.as_ref().unwrap().display.as_deref(), Some("1.0.0"));
        assert_eq!(a.update.as_ref().unwrap().release, Some(2));
        assert_eq!(a.extras, ExtrasCount { have: 2, known: 2 });
        assert_eq!(a.size_bytes, 5000 + 700 + 300 + 200);
        assert_eq!(a.files, 5);
        // The first extra says it needs version 196608 (release 3); the library's update is release 2.
        assert!(a.tags.contains(&"missing_update"));
        assert!(a.tags.contains(&"duplicate"));
        assert!(!a.tags.contains(&"complete"));
        let b = view.rows.iter().find(|r| r.id == APP2).unwrap();
        assert_eq!(b.tags, vec!["complete"]);
        assert_eq!(view.total, 2);
        assert_eq!(view.counts.all, 2);
        assert_eq!(view.counts.complete, 1);
        assert_eq!(view.counts.duplicate, 1);
        assert_eq!(view.names_pending, 3);
    }

    #[test]
    fn search_filter_sort_group_and_paging_work_over_light_rows() {
        let lib = library();
        let q = |text: &str| ListQuery {
            query: text.into(),
            ..ListQuery::default()
        };
        assert_eq!(list(&lib, &NoNames, None, &q("alpha")).matched, 1);
        assert_eq!(
            list(&lib, &NoNames, None, &q("games")).matched,
            1,
            "the maker is searched"
        );
        assert_eq!(
            list(&lib, &NoNames, None, &q("0100bbbb")).matched,
            1,
            "the id is searched"
        );
        assert_eq!(
            list(&lib, &NoNames, None, &q("0100aaaa00001002")).matched,
            1,
            "an extra's id finds its game"
        );
        assert_eq!(
            list(&lib, &NoNames, None, &q("alpha nope")).matched,
            0,
            "every word must match"
        );
        let filtered = list(
            &lib,
            &NoNames,
            None,
            &ListQuery {
                filters: vec!["complete".into()],
                ..ListQuery::default()
            },
        );
        assert_eq!(filtered.matched, 1);
        assert_eq!(
            filtered.counts.all, 2,
            "counts ignore the filter so a chip shows what it would give"
        );
        let by_folder = list(
            &lib,
            &NoNames,
            None,
            &ListQuery {
                folder: Some("two".into()),
                ..ListQuery::default()
            },
        );
        assert_eq!(by_folder.matched, 1);
        let grouped = list(
            &lib,
            &NoNames,
            None,
            &ListQuery {
                group: GroupBy::Letter,
                ..ListQuery::default()
            },
        );
        // "Alpha Quest" is A; "Game 0100bbbb..." is G.
        assert_eq!(
            grouped
                .groups
                .iter()
                .map(|g| g.key.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "G"]
        );
        let by_size = list(
            &lib,
            &NoNames,
            None,
            &ListQuery {
                sort: SortBy::Size,
                ..ListQuery::default()
            },
        );
        assert_eq!(by_size.rows[0].id, APP);
        let paged = list(
            &lib,
            &NoNames,
            None,
            &ListQuery {
                offset: 1,
                limit: 1,
                ..ListQuery::default()
            },
        );
        assert_eq!(
            (paged.matched, paged.rows.len(), paged.rows[0].id.as_str()),
            (2, 1, APP2)
        );
        let status = list(
            &lib,
            &NoNames,
            None,
            &ListQuery {
                group: GroupBy::Status,
                ..ListQuery::default()
            },
        );
        assert_eq!(
            status
                .groups
                .iter()
                .map(|g| g.key.as_str())
                .collect::<Vec<_>>(),
            vec!["needs_attention", "complete"]
        );
    }

    fn card_with(entries: Vec<(&str, CardApp)>) -> BTreeMap<String, CardApp> {
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
    }

    #[test]
    fn a_game_new_to_the_card_is_not_also_extras_ready() {
        let apps = card_with(vec![]);
        let card = CardView {
            label: "SWITCHTEST".into(),
            apps: &apps,
        };
        let view = list(&library(), &NoNames, Some(&card), &ListQuery::default());
        let a = view.rows.iter().find(|r| r.id == APP).unwrap();
        let state = a.card.as_ref().unwrap();
        assert!(state.new_to_card && state.extras_to_add == 2);
        assert!(a.tags.contains(&"new_to_card") && !a.tags.contains(&"extras_ready"));
        assert_eq!(view.counts.extras_ready, 0);
    }

    #[test]
    fn a_card_makes_rows_say_new_update_ready_and_extras_to_add() {
        let apps = card_with(vec![(
            APP,
            CardApp {
                base: Some(0),
                patch: Some(65536),
                addons: BTreeMap::from([("0100aaaa00001001".to_string(), 0u32)]),
                storage: "sd",
                hollow: BTreeMap::new(),
            },
        )]);
        let card = CardView {
            label: "SWITCHTEST".into(),
            apps: &apps,
        };
        let lib = library();
        let view = list(&lib, &NoNames, Some(&card), &ListQuery::default());
        let a = view.rows.iter().find(|r| r.id == APP).unwrap();
        let state = a.card.as_ref().unwrap();
        assert!(state.on_card && !state.new_to_card && state.update_ready);
        assert_eq!(
            state.extras_to_add, 1,
            "extra 1002 is not on the card, 1001 is"
        );
        assert_eq!(state.add_title_ids.len(), 2, "the update and the one extra");
        assert_eq!(state.add_bytes, 700 + 200);
        assert!(
            a.tags.contains(&"update_ready")
                && a.tags.contains(&"extras_ready")
                && a.tags.contains(&"on_card")
        );
        let b = view.rows.iter().find(|r| r.id == APP2).unwrap();
        assert!(b.card.as_ref().unwrap().new_to_card);
        assert!(b.tags.contains(&"new_to_card") && b.tags.contains(&"not_on_card"));
        assert_eq!(view.counts.ready, 2);
        assert_eq!(view.card.as_deref(), Some("SWITCHTEST"));
        let ready = list(
            &lib,
            &NoNames,
            Some(&card),
            &ListQuery {
                filters: vec!["new_to_card".into()],
                ..ListQuery::default()
            },
        );
        assert_eq!(ready.matched, 1);
    }

    #[test]
    fn the_card_holding_a_newer_update_or_extras_the_library_lacks_is_a_gap_in_the_library() {
        let apps = card_with(vec![(
            APP2,
            CardApp {
                base: Some(0),
                patch: Some(65536),
                addons: BTreeMap::from([("0100bbbb00001001".to_string(), 0u32)]),
                storage: "nand",
                hollow: BTreeMap::new(),
            },
        )]);
        let card = CardView {
            label: "T".into(),
            apps: &apps,
        };
        let view = list(&library(), &NoNames, Some(&card), &ListQuery::default());
        let b = view.rows.iter().find(|r| r.id == APP2).unwrap();
        assert_eq!(b.extras, ExtrasCount { have: 0, known: 1 });
        assert!(b.tags.contains(&"missing_update") && b.tags.contains(&"missing_extras"));
        assert!(!b.tags.contains(&"complete"));
    }

    #[test]
    fn the_detail_lists_every_part_and_every_file_with_its_folder() {
        let lib = library();
        let detail = detail(&lib, APP, &NoNames, None).unwrap();
        assert_eq!(detail.base.as_ref().unwrap().label, "Alpha Quest");
        assert_eq!(detail.update.as_ref().unwrap().label, "Update 2");
        assert_eq!(detail.extras.len(), 2);
        assert_eq!(detail.extras[0].number, Some(1));
        assert_eq!(detail.extras[1].number, Some(2));
        assert_eq!(detail.extras[0].label, "Extra 1 (…1001)");
        assert_eq!(detail.extras_summary.have, 2);
        assert_eq!(detail.extras_summary.size_bytes, 500);
        assert_eq!(detail.files.len(), 5);
        let file = detail
            .files
            .iter()
            .find(|f| f.path.ends_with("dlc1.nsp"))
            .unwrap();
        assert_eq!(
            (file.folder.as_str(), file.file.as_str()),
            ("one", "dlc1.nsp")
        );
        assert!(detail.base.unwrap().selected_by_default);
        assert!(super::detail(&lib, "0100ffff00000000", &NoNames, None).is_none());
    }

    #[test]
    fn selecting_a_game_resolves_default_parts_and_lists_each_package_once() {
        let lib = library();
        let all = select(
            &lib,
            &NoNames,
            None,
            &[SelectItem {
                application_id: APP.into(),
                title_ids: vec![],
            }],
        );
        assert_eq!(all.games[0].parts.len(), 4, "base, update and both extras");
        assert_eq!(all.packages.len(), 4);
        assert_eq!(all.size_bytes, 5000 + 700 + 300 + 200);
        // Only the update, by title id.
        let only = select(
            &lib,
            &NoNames,
            None,
            &[SelectItem {
                application_id: APP.into(),
                title_ids: vec!["0100aaaa00000800".into()],
            }],
        );
        assert_eq!(only.packages.len(), 1);
        assert_eq!(only.games[0].parts[0].kind, "patch");
        let apps = card_with(vec![(
            APP,
            CardApp {
                base: Some(0),
                patch: Some(131072),
                addons: BTreeMap::new(),
                storage: "sd",
                hollow: BTreeMap::new(),
            },
        )]);
        let card = CardView {
            label: "T".into(),
            apps: &apps,
        };
        let mixed = select(
            &lib,
            &NoNames,
            Some(&card),
            &[
                SelectItem {
                    application_id: APP.into(),
                    title_ids: vec![],
                },
                SelectItem {
                    application_id: "0100ffff00000000".into(),
                    title_ids: vec![],
                },
            ],
        );
        assert_eq!(
            mixed.games[0].parts.len(),
            2,
            "both extras; the update is already on the card"
        );
        assert!(mixed.packages.iter().all(|p| p.storage == Some("sd")));
        assert_eq!(mixed.refused[0].code, "unknown_game");
    }

    #[test]
    fn an_archived_part_is_selected_for_the_storage_where_the_console_keeps_its_entry() {
        // The base runs from the console storage; its update is only remembered, on the memory card.
        let lib = library();
        let apps = card_with(vec![(
            APP,
            CardApp {
                base: Some(0),
                patch: None,
                addons: BTreeMap::new(),
                storage: "nand",
                hollow: BTreeMap::from([("0100aaaa00000800".to_string(), "sd")]),
            },
        )]);
        let card = CardView {
            label: "T".into(),
            apps: &apps,
        };
        let update = select(
            &lib,
            &NoNames,
            Some(&card),
            &[SelectItem {
                application_id: APP.into(),
                title_ids: vec!["0100aaaa00000800".into()],
            }],
        );
        assert_eq!(update.packages.len(), 1);
        assert_eq!(update.packages[0].storage, Some("sd"));
        // An extra with no archived entry still follows the base.
        let extra = select(
            &lib,
            &NoNames,
            Some(&card),
            &[SelectItem {
                application_id: APP.into(),
                title_ids: vec!["0100aaaa00001001".into()],
            }],
        );
        assert_eq!(extra.packages[0].storage, Some("nand"));
    }

    #[test]
    fn card_apps_remember_where_each_archived_part_is_kept() {
        use crate::core::titles::{App, ContentRef, Record};
        let record = |id: &str, kind: &'static str, storage: &str, hollow: bool| Record {
            title_id: id.into(),
            version: 0,
            kind,
            storage: storage.into(),
            in_content_db: Some(!hollow),
            contents: if hollow {
                Vec::new()
            } else {
                vec![ContentRef {
                    content_id: "aa".into(),
                    size: 1,
                    content_type: 1,
                }]
            },
            ticket: None,
        };
        let inventory = Inventory {
            apps: vec![App {
                application_id: APP.into(),
                registered_at: 0,
                records: vec![
                    record(APP, "application", "built-in user", false),
                    record("0100aaaa00000800", "patch", "sd card", true),
                    record("0100aaaa00001001", "add-on", "built-in user", true),
                ],
                listed_version: None,
                required_version: None,
            }],
            ..Inventory::default()
        };
        let apps = card_apps(&inventory);
        let app = &apps[APP];
        assert_eq!(app.storage, "nand");
        assert_eq!(app.patch, None, "an archived update is not on the card");
        assert_eq!(app.hollow.get("0100aaaa00000800"), Some(&"sd"));
        assert_eq!(app.hollow.get("0100aaaa00001001"), Some(&"nand"));
        assert_eq!(app.hollow.len(), 2);
    }

    #[test]
    fn a_damaged_package_is_refused_with_its_reason() {
        let mut idx = index();
        idx.packages.get_mut("/games/one/b/base.nsp").unwrap().error = Some("cannot read".into());
        let lib = build(&idx, &config());
        let sel = select(
            &lib,
            &NoNames,
            None,
            &[SelectItem {
                application_id: APP2.into(),
                title_ids: vec![],
            }],
        );
        assert!(sel.packages.is_empty());
        assert_eq!(sel.refused[0].code, "damaged");
        let view = list(&lib, &NoNames, None, &ListQuery::default());
        let b = view.rows.iter().find(|r| r.id == APP2).unwrap();
        assert!(b.tags.contains(&"damaged"));
    }

    #[test]
    fn folders_count_what_the_saved_index_holds_even_before_any_scan_this_session() {
        let idx = index();
        let cfg = config();
        let statuses = folders(&cfg, &idx, &|s| s.label != "two");
        let one = &statuses[0];
        assert_eq!(one.state, "ready");
        assert_eq!(
            one.counts,
            FolderCounts {
                files: 4,
                games: 2,
                updates: 1,
                extras: 1,
                damaged: 0
            }
        );
        assert_eq!(one.last_scan, Some(77));
        assert_eq!(statuses[1].state, "unreachable");
        assert_eq!(statuses[1].reachable, Some(false));
        assert_eq!(statuses[2].state, "not_scanned_here");
        assert_eq!(statuses[2].reachable, None);
        let mut paused = cfg.clone();
        paused.sources[0].enabled = false;
        assert_eq!(folders(&paused, &idx, &|_| true)[0].state, "paused");
        let empty = folders(&cfg, &LibraryIndex::default(), &|_| true);
        assert_eq!(empty[0].state, "not_scanned");
        assert_eq!(empty[0].last_scan, None);
    }

    #[test]
    fn letters_and_numbers_are_sorted_into_hash_and_letters() {
        assert_eq!(letter_of("Zelda"), "Z");
        assert_eq!(letter_of("1-2-Switch"), "#");
        assert_eq!(letter_of("  ... "), "#");
        assert_eq!(GroupBy::parse(Some("folder")).unwrap(), GroupBy::Folder);
        assert!(GroupBy::parse(Some("moon")).is_err());
        assert!(SortBy::parse(Some("moon")).is_err());
    }

    /// The real saved index on this computer (the owner's library), grouped into games. Read only; prints counts and the first rows.
    /// Run on the laptop with `cargo test real_library_index -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the owner's saved library index on this computer"]
    fn real_library_index_groups_into_games() {
        let index =
            LibraryIndex::load(&crate::core::api::library_index_path()).expect("the saved index");
        let config = crate::core::api::library_config(None).expect("the library folders");
        let library = build(&index, &config);
        let view = list(
            &library,
            &NoNames,
            None,
            &ListQuery {
                group: GroupBy::Letter,
                limit: 12,
                ..ListQuery::default()
            },
        );
        println!(
            "{} packages in the index, {} games, {} still waiting for a name",
            index.packages.len(),
            view.total,
            view.names_pending
        );
        println!("counts: {}", serde_json::to_string(&view.counts).unwrap());
        for folder in folders(&config, &index, &|_| true) {
            println!("{}: {:?} {:?}", folder.label, folder.state, folder.counts);
        }
        for row in &view.rows {
            println!(
                "{:<28} base {:?} update {:?} extras {}/{} {:?}",
                row.label, row.base, row.update, row.extras.have, row.extras.known, row.tags
            );
        }
        assert!(view.total > 0);
    }
}
