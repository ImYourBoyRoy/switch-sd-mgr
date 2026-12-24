// ./src-tauri/src/core/gamescheck.rs
//! The full integrity check of the games installed on a card ("Check my games"): every content file of every game (base, update, add-on) is read
//! from where it lives and compared with what it should be. Read-only: nothing is written, and a check that could not run is never a problem.
//! Operational Notes: the mapping application -> records -> contents is the one `titles::inventory` already makes (the same one Card health and My
//! Games use); the files come from the two scans `cardhealth` makes (`scan_card`, `scan_registered`), so the two screens cannot disagree about what is
//! there. A file is read through a `ContentStore`: the memory card's NAX0 files (decrypted with the card's own keys, a split `<id>.nca` folder or a single
//! file) or the console storage inside the emuMMC (the USER partition's FAT). Each file is streamed in 1 MiB steps, never loaded whole, and is judged by
//! four things: it can be opened (else `unreadable`, never "damaged"), it exists (else `missing`, the game is `incomplete`), the first 16 bytes of the
//! SHA-256 of the plain NCA equal its content id (a genuine NCA hashes to its own name: else `does_not_match`, or `wrong_size` when the length is also
//! not what the file or the console's records state) and, when the hash fails, the length is compared with the console's record. A file whose bytes hash
//! to its id is intact whatever the record says (the bytes are provably the named file), so a record that states another size on its own is not a
//! problem. Archived games (the console keeps the entry, the files are gone) are `archived`, never problems. Games whose files live in the console's own
//! storage (`cardgames::Home::Sysnand`) are listed as `not_checked` with three plain parts. Progress is in BYTES (the total is computed first from the
//! scans, so it is a true percentage). A stopped check returns the engine's `Cancelled` error. `core::api::games_check` is the thin adapter that
//! reads the card and holds the operation lock; the same JSON goes to the GUI, the CLI (`games check`) and the MCP tool `games_check`.
use super::api::{ApiError, ApiResult, ErrorCode, Progress, ProgressEvent};
use super::cardhealth::{ContentFile, ContentScan, Unchecked};
use super::sdstorage as sdst;
use super::titles::{App, Inventory, Record};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The size of one read step.
const BUFFER: usize = 1 << 20;
/// How often a progress event is sent while a file is read.
const THROTTLE: Duration = Duration::from_millis(150);
/// A record size above this is written oddly by some installers and is not compared.
const SANE_CONTENT_BYTES: u64 = 1 << 40;

// ---------------------------------------------------------------------------------------------
// The result (the JSON every face prints; the front end is built against these exact names)

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Good,
    Damaged,
    Incomplete,
    Unreadable,
    Archived,
    NotChecked,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Base,
    Update,
    AddOn,
    Other,
}

impl PartKind {
    fn of(record: &Record) -> Self {
        match record.kind {
            "application" => Self::Base,
            "patch" => Self::Update,
            "add-on" => Self::AddOn,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum What {
    DoesNotMatch,
    Missing,
    WrongSize,
    Unreadable,
}

/// One content file that is not as it should be.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Problem {
    pub content_id: String,
    pub kind: PartKind,
    pub what: What,
    /// The size involved: what was found for `does_not_match` and `wrong_size`, what the console's records state for `missing`; null for
    /// `unreadable` (and when nothing states it).
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GameCheck {
    pub application_id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub status: Status,
    /// `memory card`, `console storage` or `both`.
    pub storage: &'static str,
    pub files_checked: u64,
    pub files_total: u64,
    pub bytes_checked: u64,
    pub problems: Vec<Problem>,
    pub what_happened: Option<String>,
    pub still_safe: Option<String>,
    pub what_to_do: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Totals {
    pub games: u64,
    pub good: u64,
    pub damaged: u64,
    pub incomplete: u64,
    pub unreadable: u64,
    pub archived: u64,
    pub not_checked: u64,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GamesCheck {
    pub card: String,
    /// RFC 3339.
    pub checked_at: String,
    /// `all` or `some` (a list of games was asked for).
    pub scope: &'static str,
    /// `good`, `problem` (a game is damaged or incomplete) or `not_checked` (nothing could be checked).
    pub overall: &'static str,
    pub headline: String,
    pub games: Vec<GameCheck>,
    pub totals: Totals,
    /// Whole-check things that could not run.
    pub unchecked: Vec<Unchecked>,
}

/// What the other screens call a game: its name when known, and the version the card shows.
#[derive(Debug, Clone, Default)]
pub struct GameLabel {
    pub name: Option<String>,
    pub version: Option<String>,
}

/// Three plain parts for something that could not be checked.
#[derive(Debug, Clone)]
pub struct Reason {
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

impl From<&Unchecked> for Reason {
    fn from(note: &Unchecked) -> Self {
        Self {
            what_happened: note.what_happened.clone(),
            still_safe: note.still_safe.clone(),
            what_to_do: note.what_to_do.clone(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Where the files are read from

/// What a read of one content file delivered.
#[derive(Debug, Clone, Copy)]
pub struct ReadSummary {
    /// Plain bytes delivered to the sink.
    pub bytes: u64,
    /// The length the file itself states (the NAX0 header), when it has one.
    pub declared: Option<u64>,
    /// The file holds fewer bytes than it states (a cut-off copy).
    pub short: bool,
}

#[derive(Debug)]
pub enum ReadFailure {
    /// No such file (or an empty folder where it should be).
    Missing,
    /// The file is there but could not be opened or read (a header that does not open, an input/output error).
    Unreadable(String),
    /// The sink asked to stop.
    Stopped,
}

/// A place content files can be read from. `read` streams the PLAIN bytes of one file to `sink` (which returns false to stop the read).
pub trait ContentStore {
    fn read(
        &self,
        folder: &str,
        content_id: &str,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<ReadSummary, ReadFailure>;
}

/// Reads until `buf` is full or the reader ends.
fn fill(reader: &mut dyn Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Feeds a reader to the sink in `BUFFER` steps; returns the number of bytes delivered.
fn pump(reader: &mut dyn Read, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<u64, ReadFailure> {
    let mut buffer = vec![0u8; BUFFER];
    let mut total = 0u64;
    loop {
        let n = fill(reader, &mut buffer).map_err(|e| ReadFailure::Unreadable(e.to_string()))?;
        if n == 0 {
            return Ok(total);
        }
        total += n as u64;
        if !sink(&buffer[..n]) {
            return Err(ReadFailure::Stopped);
        }
        if n < buffer.len() {
            return Ok(total);
        }
    }
}

/// The memory card's own content files: NAX0 files below `Nintendo/Contents/registered`, decrypted with the card's keys.
pub struct CardStore<'a> {
    pub nintendo: &'a Path,
    pub keys: &'a sdst::SdKeys,
}

/// The `<id>.nca` file or folder inside a hash folder (the name is matched without regard to case).
fn find_nca(dir: &Path, content_id: &str) -> Option<PathBuf> {
    let exact = dir.join(format!("{content_id}.nca"));
    if exact.exists() {
        return Some(exact);
    }
    let wanted = format!("{content_id}.nca");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().to_ascii_lowercase() == wanted)
        .map(|e| e.path())
}

/// (bytes on disk, number of numbered chunk files) of a split NAX0 folder.
fn chunk_sizes(folder: &Path) -> std::io::Result<(u64, usize)> {
    let mut total = 0u64;
    let mut count = 0usize;
    for entry in std::fs::read_dir(folder)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.len() == 2 && name.chars().all(|c| c.is_ascii_digit()) {
            total += entry.metadata()?.len();
            count += 1;
        }
    }
    Ok((total, count))
}

fn stream_nax<R: Read + Seek>(
    inner: R,
    on_disk: u64,
    nax_path: &str,
    keys: &sdst::SdKeys,
    sink: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<ReadSummary, ReadFailure> {
    let mut reader = sdst::NaxReader::open(inner, nax_path, keys).map_err(|_| {
        ReadFailure::Unreadable("the file's header does not open with this card's keys".into())
    })?;
    let declared = reader.len();
    let short = on_disk < sdst::NAX0_HEADER as u64 + declared;
    let bytes = pump(&mut reader, sink)?;
    Ok(ReadSummary {
        bytes,
        declared: Some(declared),
        short,
    })
}

impl ContentStore for CardStore<'_> {
    fn read(
        &self,
        folder: &str,
        content_id: &str,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<ReadSummary, ReadFailure> {
        let dir = self.nintendo.join("Contents/registered").join(folder);
        let path = find_nca(&dir, content_id).ok_or(ReadFailure::Missing)?;
        let nax_path = sdst::nax_path(self.nintendo, &path)
            .map_err(|e| ReadFailure::Unreadable(format!("{e:#}")))?;
        if path.is_dir() {
            let (on_disk, count) =
                chunk_sizes(&path).map_err(|e| ReadFailure::Unreadable(e.to_string()))?;
            if count == 0 {
                return Err(ReadFailure::Missing);
            }
            let chunks = sdst::ChunkedFile::open(&path)
                .map_err(|e| ReadFailure::Unreadable(format!("{e:#}")))?;
            stream_nax(chunks, on_disk, &nax_path, self.keys, sink)
        } else {
            let on_disk = std::fs::metadata(&path)
                .map_err(|e| ReadFailure::Unreadable(e.to_string()))?
                .len();
            let file =
                std::fs::File::open(&path).map_err(|e| ReadFailure::Unreadable(e.to_string()))?;
            stream_nax(file, on_disk, &nax_path, self.keys, sink)
        }
    }
}

/// The console storage inside the emuMMC: the USER partition's FAT volume, `Contents/registered/<hash folder>/<id>.nca` (a folder of parts or a file).
pub struct FatStore<'a, T: Read + Write + Seek> {
    pub fs: &'a fatfs::FileSystem<T>,
}

impl<T: Read + Write + Seek> ContentStore for FatStore<'_, T> {
    fn read(
        &self,
        folder: &str,
        content_id: &str,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<ReadSummary, ReadFailure> {
        let path = format!("Contents/registered/{folder}/{content_id}.nca");
        let root = self.fs.root_dir();
        let mut total = 0u64;
        if let Ok(dir) = root.open_dir(&path) {
            let mut parts: Vec<String> = dir
                .iter()
                .flatten()
                .map(|e| e.file_name())
                .filter(|n| n != "." && n != "..")
                .collect();
            parts.sort();
            if parts.is_empty() {
                return Err(ReadFailure::Missing);
            }
            for part in parts {
                let mut file = dir
                    .open_file(&part)
                    .map_err(|e| ReadFailure::Unreadable(format!("{part}: {e:?}")))?;
                total += pump(&mut file, sink)?;
            }
        } else if let Ok(mut file) = root.open_file(&path) {
            total = pump(&mut file, sink)?;
        } else {
            return Err(ReadFailure::Missing);
        }
        Ok(ReadSummary {
            bytes: total,
            declared: None,
            short: false,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The check

/// Everything the check needs, gathered by the (read-only) adapter or built by hand in tests.
pub struct Inputs<'a> {
    /// The card's label (`SWITCHTEST`).
    pub card: String,
    pub inventory: &'a Inventory,
    pub console_scan: Option<&'a ContentScan>,
    pub card_scan: Option<&'a ContentScan>,
    pub console_store: Option<&'a dyn ContentStore>,
    pub card_store: Option<&'a dyn ContentStore>,
    /// Why the memory card's games cannot be read, when `card_store` is None.
    pub card_unavailable: Option<Unchecked>,
    pub labels: &'a BTreeMap<String, GameLabel>,
    /// Only these games (lower-case 16-digit application ids); None checks every game.
    pub only: Option<BTreeSet<String>>,
    /// Whole-check notes to carry into the result.
    pub unchecked: Vec<Unchecked>,
}

/// The application ids a caller asked for, as lower-case 16-digit hex; anything else is an invalid argument.
pub fn parse_only(ids: &[String]) -> ApiResult<BTreeSet<String>> {
    ids.iter()
        .map(|raw| {
            let text = raw.trim().trim_start_matches("0x").to_ascii_lowercase();
            if text.len() == 16 && text.chars().all(|c| c.is_ascii_hexdigit()) {
                Ok(text)
            } else {
                Err(ApiError::invalid(format!(
                    "{raw:?} is not a game number: a game number is 16 hexadecimal digits, like 0100000000001000"
                ))
                .hint("copy the game number from the Games screen or from `games installed-titles`"))
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Where {
    Console,
    Card,
}

impl Where {
    fn of(record: &Record) -> Self {
        if record.storage == "sd card" {
            Self::Card
        } else {
            Self::Console
        }
    }
}

enum Slot<'a> {
    /// The file is there and can be read.
    Read(&'a ContentFile),
    Missing,
    /// The file is there but its header does not open.
    Unreadable,
    /// Nothing can be said about it (its storage cannot be read, or it lives on another card).
    Cannot(Reason),
}

struct Part<'a> {
    id: String,
    kind: PartKind,
    place: Where,
    expected: Option<u64>,
    slot: Slot<'a>,
}

struct Planned<'a> {
    app: &'a App,
    label: GameLabel,
    parts: Vec<Part<'a>>,
}

impl Planned<'_> {
    fn shown(&self) -> String {
        self.label
            .name
            .clone()
            .unwrap_or_else(|| super::gamelibrary::standin(&self.app.application_id))
    }

    fn reads(&self) -> bool {
        self.parts.iter().any(|p| matches!(p.slot, Slot::Read(_)))
    }
}

fn index(scan: Option<&ContentScan>) -> HashMap<&str, &ContentFile> {
    scan.map(|s| s.files.iter().map(|f| (f.id.as_str(), f)).collect())
        .unwrap_or_default()
}

struct Sources<'a> {
    inputs: &'a Inputs<'a>,
    console: HashMap<&'a str, &'a ContentFile>,
    card: HashMap<&'a str, &'a ContentFile>,
    /// Ids really on the card (readable and not empty).
    on_card: BTreeSet<&'a str>,
}

impl<'a> Sources<'a> {
    fn new(inputs: &'a Inputs<'a>) -> Self {
        Self {
            inputs,
            console: index(inputs.console_scan),
            card: index(inputs.card_scan),
            on_card: inputs
                .card_scan
                .map(|s| {
                    s.files
                        .iter()
                        .filter(|f| f.readable && f.bytes > 0)
                        .map(|f| f.id.as_str())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn unavailable(&self, place: Where) -> Reason {
        match (place, &self.inputs.card_unavailable) {
            (Where::Card, Some(note)) => Reason::from(note),
            (Where::Card, None) => Reason {
                what_happened:
                    "The games this card keeps on its memory card could not be read this time."
                        .into(),
                still_safe: "Nothing was changed, and nothing is known to be wrong with the games."
                    .into(),
                what_to_do: "Plug the card in again and check again.".into(),
            },
            (Where::Console, _) => Reason {
                what_happened:
                    "The games the emuMMC keeps in its own storage could not be read this time."
                        .into(),
                still_safe: "Nothing was changed, and nothing is known to be wrong with the games."
                    .into(),
                what_to_do: "Plug the card in again and check again.".into(),
            },
        }
    }

    fn slot(&self, place: Where, id: &str) -> Slot<'a> {
        let (scan, store_ready, files) = match place {
            Where::Console => (
                self.inputs.console_scan,
                self.inputs.console_store.is_some(),
                &self.console,
            ),
            Where::Card => (
                self.inputs.card_scan,
                self.inputs.card_store.is_some(),
                &self.card,
            ),
        };
        if scan.is_none() || !store_ready {
            return Slot::Cannot(self.unavailable(place));
        }
        match files.get(id) {
            None => Slot::Missing,
            // An empty folder is what the console leaves behind: the file is not there.
            Some(file) if file.bytes == 0 && place == Where::Console => Slot::Missing,
            Some(file) if !file.readable => Slot::Unreadable,
            Some(file) => Slot::Read(file),
        }
    }

    fn parts(&self, app: &'a App, shown: &str) -> Vec<Part<'a>> {
        let mut seen: BTreeSet<(Where, String)> = BTreeSet::new();
        let mut parts = Vec::new();
        for record in app.records.iter().filter(|r| !r.is_hollow()) {
            let place = Where::of(record);
            // A part recorded on "a memory card" that this card does not have lives on another card (for example a copy of a card that stays in the console).
            let elsewhere = place == Where::Card
                && self.inputs.card_scan.is_some()
                && record.in_content_db == Some(false)
                && !record.contents.iter().any(|c| {
                    self.on_card
                        .contains(c.content_id.to_ascii_lowercase().as_str())
                });
            for content in &record.contents {
                let id = content.content_id.to_ascii_lowercase();
                if !seen.insert((place, id.clone())) {
                    continue;
                }
                let slot = if elsewhere {
                    Slot::Cannot(Reason {
                        what_happened: format!(
                            "{shown} is recorded as stored on a memory card, but the card in the computer does not hold it. It is probably on another card."
                        ),
                        still_safe:
                            "Nothing was changed, and nothing is known to be wrong with the game."
                                .into(),
                        what_to_do: "Plug in the card this game was installed to and check again."
                            .into(),
                    })
                } else {
                    self.slot(place, &id)
                };
                parts.push(Part {
                    id,
                    kind: PartKind::of(record),
                    place,
                    expected: (content.size > 0 && content.size <= SANE_CONTENT_BYTES)
                        .then_some(content.size),
                    slot,
                });
            }
        }
        parts
    }
}

/// Progress in bytes, throttled, and the stop request.
struct Tracker<'a> {
    progress: &'a dyn Progress,
    total: u64,
    done: u64,
    games_total: u64,
    games_done: u64,
    message: String,
    last: Option<Instant>,
}

impl Tracker<'_> {
    fn emit(&mut self, force: bool) {
        if !force && self.last.is_some_and(|t| t.elapsed() < THROTTLE) {
            return;
        }
        self.last = Some(Instant::now());
        self.progress.report(&ProgressEvent {
            operation: "games_check".into(),
            stage: "check".into(),
            message: self.message.clone(),
            done: Some(self.done.min(self.total)),
            total: Some(self.total),
            found: Some(BTreeMap::from([
                ("games_done".to_string(), self.games_done),
                ("games_total".to_string(), self.games_total),
            ])),
            ..Default::default()
        });
    }

    fn advance(&mut self, bytes: u64) {
        self.done += bytes;
        self.emit(false);
    }

    fn stopped(&self) -> bool {
        self.progress.is_cancelled()
    }
}

/// The error of a stopped check: nothing was changed, the card was only read.
pub fn stopped_error() -> ApiError {
    ApiError::new(
        ErrorCode::Cancelled,
        "The check of your games was stopped before it finished.",
    )
    .safe("Nothing was changed: the check only reads the card.")
    .hint("Start the check again when you are ready; it begins from the start.")
}

fn first16_hex(digest: &[u8]) -> String {
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn storage_label(app: &App) -> &'static str {
    let card = app.records.iter().any(|r| Where::of(r) == Where::Card);
    let console = app.records.iter().any(|r| Where::of(r) == Where::Console);
    match (card, console) {
        (true, true) => "both",
        (true, false) => "memory card",
        _ => "console storage",
    }
}

const SAFE_READ_ONLY: &str =
    "Nothing was changed: the check only reads the card, and your saved progress was not touched.";

/// The three plain parts of a game that is not good (None for good and archived).
fn words(
    status: Status,
    shown: &str,
    problems: &[Problem],
    total: u64,
    cannot: Option<&Reason>,
) -> Option<Reason> {
    let count = |what: &[What]| problems.iter().filter(|p| what.contains(&p.what)).count() as u64;
    match status {
        Status::Good | Status::Archived => None,
        Status::Damaged => {
            let bad = count(&[What::DoesNotMatch, What::WrongSize]);
            let missing = count(&[What::Missing]);
            let mut what = format!(
                "{} of {shown} {} not what {} should be, so the game may crash or not start.",
                plural(bad, "file", "files"),
                if bad == 1 { "is" } else { "are" },
                if bad == 1 { "it" } else { "they" },
            );
            if missing > 0 {
                what.push_str(&format!(
                    " {} also not on the card.",
                    plural(missing, "more file is", "more files are")
                ));
            }
            Some(Reason {
                what_happened: what,
                still_safe: SAFE_READ_ONLY.into(),
                what_to_do: format!(
                    "Add {shown} again from a copy you trust, then check it again. Remove the game first if the console still shows it."
                ),
            })
        }
        Status::Incomplete => {
            let missing = count(&[What::Missing]);
            Some(Reason {
                what_happened: format!(
                    "{shown} is listed as installed, but {missing} of its {} {} not where the console keeps it, so it will not start.",
                    plural(total, "file", "files"),
                    if missing == 1 { "is" } else { "are" },
                ),
                still_safe: SAFE_READ_ONLY.into(),
                what_to_do: format!(
                    "Add {shown} again from your library to fill in what is missing, or remove it to clean up."
                ),
            })
        }
        Status::Unreadable => {
            let n = count(&[What::Unreadable]);
            Some(Reason {
                what_happened: format!(
                    "{} of {shown} could not be read, so the app cannot say whether the game is fine.",
                    plural(n, "file", "files"),
                ),
                still_safe: "Nothing was changed, and nothing is known to be wrong with the game itself.".into(),
                what_to_do: "Plug the card in again and check again. If the same files fail again, the card or its reader may be failing: copy your games somewhere safe and try another reader.".into(),
            })
        }
        Status::NotChecked => Some(cannot.cloned().unwrap_or(Reason {
            what_happened: format!("{shown} could not be checked this time."),
            still_safe:
                "Nothing was changed, and nothing is known to be wrong with the game.".into(),
            what_to_do: "Check again later.".into(),
        })),
    }
}

fn status_of(problems: &[Problem], cannot: bool) -> Status {
    let has = |what: &[What]| problems.iter().any(|p| what.contains(&p.what));
    if has(&[What::DoesNotMatch, What::WrongSize]) {
        Status::Damaged
    } else if has(&[What::Missing]) {
        Status::Incomplete
    } else if has(&[What::Unreadable]) {
        Status::Unreadable
    } else if cannot {
        Status::NotChecked
    } else {
        Status::Good
    }
}

struct Stores<'a> {
    console: Option<&'a dyn ContentStore>,
    card: Option<&'a dyn ContentStore>,
}

/// Reads every file of one game; the only things that stop it are a stop request (an error) and nothing else.
fn run_game(
    planned: &Planned<'_>,
    stores: &Stores<'_>,
    tracker: &mut Tracker<'_>,
) -> ApiResult<GameCheck> {
    let app = planned.app;
    let shown = planned.shown();
    let mut problems: Vec<Problem> = Vec::new();
    let (mut files_checked, mut bytes_checked) = (0u64, 0u64);
    let mut cannot: Option<Reason> = None;
    if planned.reads() {
        tracker.message = format!("Checking {shown}");
        tracker.emit(true);
    }
    for part in &planned.parts {
        let mut problem = |what: What, bytes: Option<u64>| {
            problems.push(Problem {
                content_id: part.id.clone(),
                kind: part.kind,
                what,
                bytes,
            });
        };
        match &part.slot {
            Slot::Cannot(reason) => {
                cannot.get_or_insert_with(|| reason.clone());
            }
            Slot::Missing => problem(What::Missing, part.expected),
            Slot::Unreadable => problem(What::Unreadable, None),
            Slot::Read(file) => {
                if tracker.stopped() {
                    return Err(stopped_error());
                }
                let store = match part.place {
                    Where::Console => stores.console,
                    Where::Card => stores.card,
                };
                let Some(store) = store else {
                    cannot.get_or_insert(Reason {
                        what_happened: format!("{shown} could not be read this time."),
                        still_safe:
                            "Nothing was changed, and nothing is known to be wrong with the game."
                                .into(),
                        what_to_do: "Plug the card in again and check again.".into(),
                    });
                    continue;
                };
                let mut hasher = Sha256::new();
                let outcome = store.read(&file.folder, &part.id, &mut |chunk| {
                    hasher.update(chunk);
                    tracker.advance(chunk.len() as u64);
                    !tracker.stopped()
                });
                match outcome {
                    Err(ReadFailure::Stopped) => return Err(stopped_error()),
                    Err(ReadFailure::Missing) => problem(What::Missing, part.expected),
                    Err(ReadFailure::Unreadable(_)) => problem(What::Unreadable, None),
                    Ok(summary) => {
                        files_checked += 1;
                        bytes_checked += summary.bytes;
                        if first16_hex(&hasher.finalize()) != part.id {
                            let wrong_size = summary.short
                                || part.expected.is_some_and(|e| e != summary.bytes)
                                || summary.declared.is_some_and(|d| d != summary.bytes);
                            problem(
                                if wrong_size {
                                    What::WrongSize
                                } else {
                                    What::DoesNotMatch
                                },
                                Some(summary.bytes),
                            );
                        }
                    }
                }
            }
        }
    }
    if planned.reads() {
        tracker.games_done += 1;
        tracker.emit(true);
    }
    let status = status_of(&problems, cannot.is_some());
    let files_total = planned.parts.len() as u64;
    let said = words(status, &shown, &problems, files_total, cannot.as_ref());
    Ok(GameCheck {
        application_id: app.application_id.clone(),
        name: planned.label.name.clone(),
        version: planned.label.version.clone(),
        status,
        storage: storage_label(app),
        files_checked,
        files_total,
        bytes_checked,
        problems,
        what_happened: said.as_ref().map(|s| s.what_happened.clone()),
        still_safe: said.as_ref().map(|s| s.still_safe.clone()),
        what_to_do: said.map(|s| s.what_to_do),
    })
}

/// Checks the games. Read-only. Every game's files are read; the progress total is computed first.
pub fn check(inputs: &Inputs<'_>, progress: &dyn Progress) -> ApiResult<GamesCheck> {
    let sources = Sources::new(inputs);
    let mut unchecked = inputs.unchecked.clone();
    let wanted = |app: &App| {
        inputs
            .only
            .as_ref()
            .is_none_or(|only| only.contains(&app.application_id.to_ascii_lowercase()))
    };
    if let Some(only) = &inputs.only {
        for id in only {
            if !inputs
                .inventory
                .apps
                .iter()
                .any(|a| a.application_id.eq_ignore_ascii_case(id))
            {
                unchecked.push(Unchecked::new(
                    "game_not_found",
                    "A game that was asked for",
                    format!("The game {id} is not installed on this card, so there was nothing to check."),
                    "Check the game number, or look at the Games screen for what is installed.",
                ));
            }
        }
    }
    let mut planned: Vec<Planned<'_>> = Vec::new();
    for app in inputs.inventory.apps.iter().filter(|a| wanted(a)) {
        let label = inputs
            .labels
            .get(&app.application_id)
            .cloned()
            .unwrap_or_default();
        let mut game = Planned {
            app,
            label,
            parts: Vec::new(),
        };
        if !app.is_archived() {
            let shown = game.shown();
            game.parts = sources.parts(app, &shown);
        }
        planned.push(game);
    }
    planned.sort_by_cached_key(|p| (p.shown().to_lowercase(), p.app.application_id.clone()));
    let total: u64 = planned
        .iter()
        .flat_map(|p| p.parts.iter())
        .filter_map(|part| match part.slot {
            Slot::Read(file) => Some(file.bytes),
            _ => None,
        })
        .sum();
    let mut tracker = Tracker {
        progress,
        total,
        done: 0,
        games_total: planned.iter().filter(|p| p.reads()).count() as u64,
        games_done: 0,
        message: "Getting ready to check the games".into(),
        last: None,
    };
    if progress.is_cancelled() {
        return Err(stopped_error());
    }
    tracker.emit(true);
    let stores = Stores {
        console: inputs.console_store,
        card: inputs.card_store,
    };
    let mut games = Vec::with_capacity(planned.len());
    for game in &planned {
        if game.app.is_archived() {
            games.push(archived_game(game));
            continue;
        }
        games.push(run_game(game, &stores, &mut tracker)?);
    }
    tracker.done = tracker.total;
    tracker.message = "Checked the games".into();
    tracker.emit(true);
    Ok(result(
        &inputs.card,
        inputs.only.is_some(),
        games,
        unchecked,
    ))
}

fn archived_game(planned: &Planned<'_>) -> GameCheck {
    GameCheck {
        application_id: planned.app.application_id.clone(),
        name: planned.label.name.clone(),
        version: planned.label.version.clone(),
        status: Status::Archived,
        storage: storage_label(planned.app),
        files_checked: 0,
        files_total: 0,
        bytes_checked: 0,
        problems: Vec::new(),
        what_happened: None,
        still_safe: None,
        what_to_do: None,
    }
}

/// The result for a card whose games the check cannot read yet (the console's own storage): every game is listed as `not_checked`, with the three plain
/// parts, never as good and never as a problem.
pub fn not_read(
    card: &str,
    games: &[(String, GameLabel)],
    only: Option<&BTreeSet<String>>,
    why: &Reason,
    unchecked: Vec<Unchecked>,
) -> GamesCheck {
    let mut list: Vec<GameCheck> = games
        .iter()
        .filter(|(id, _)| only.is_none_or(|o| o.contains(&id.to_ascii_lowercase())))
        .map(|(id, label)| GameCheck {
            application_id: id.clone(),
            name: label.name.clone(),
            version: label.version.clone(),
            status: Status::NotChecked,
            storage: "memory card",
            files_checked: 0,
            files_total: 0,
            bytes_checked: 0,
            problems: Vec::new(),
            what_happened: Some(why.what_happened.clone()),
            still_safe: Some(why.still_safe.clone()),
            what_to_do: Some(why.what_to_do.clone()),
        })
        .collect();
    list.sort_by_cached_key(|g| (shown_of(g).to_lowercase(), g.application_id.clone()));
    result(card, only.is_some(), list, unchecked)
}

/// The result when nothing could be started (the keys do not open, the console's list cannot be read): a check that cannot run is never a problem.
pub fn cannot_run(card: &str, only: bool, note: Unchecked) -> GamesCheck {
    result(card, only, Vec::new(), vec![note])
}

fn shown_of(game: &GameCheck) -> String {
    game.name
        .clone()
        .unwrap_or_else(|| super::gamelibrary::standin(&game.application_id))
}

fn result(card: &str, some: bool, games: Vec<GameCheck>, unchecked: Vec<Unchecked>) -> GamesCheck {
    let mut totals = Totals {
        games: games.len() as u64,
        ..Totals::default()
    };
    for game in &games {
        match game.status {
            Status::Good => totals.good += 1,
            Status::Damaged => totals.damaged += 1,
            Status::Incomplete => totals.incomplete += 1,
            Status::Unreadable => totals.unreadable += 1,
            Status::Archived => totals.archived += 1,
            Status::NotChecked => totals.not_checked += 1,
        }
        totals.files += game.files_checked;
        totals.bytes += game.bytes_checked;
    }
    let bad = totals.damaged + totals.incomplete;
    let considered = totals.good + bad + totals.unreadable + totals.not_checked;
    let overall = if bad > 0 {
        "problem"
    } else if totals.good == 0
        && (totals.unreadable + totals.not_checked > 0 || !unchecked.is_empty())
    {
        "not_checked"
    } else {
        "good"
    };
    let headline = match overall {
        "problem" => {
            let names: Vec<String> = games
                .iter()
                .filter(|g| matches!(g.status, Status::Damaged | Status::Incomplete))
                .map(shown_of)
                .collect();
            let listed = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            let more = names.len().saturating_sub(3);
            let and_more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            if considered == 1 {
                format!("{listed} has damaged or missing files.")
            } else {
                format!(
                    "{bad} of {considered} games {} damaged or missing files: {listed}{and_more}.",
                    if bad == 1 { "has" } else { "have" },
                )
            }
        }
        "not_checked" => "The games on this card could not be checked this time.".to_string(),
        _ if considered == 0 => "There are no installed games on this card to check.".to_string(),
        _ if considered == totals.good && considered == 1 => {
            "Your game checked out fine.".to_string()
        }
        _ if considered == totals.good => format!("All {considered} games checked out fine."),
        _ => format!(
            "{} of {considered} games checked out fine; {} could not be checked.",
            totals.good,
            totals.unreadable + totals.not_checked
        ),
    };
    GamesCheck {
        card: card.to_string(),
        checked_at: super::clock::now_rfc3339(),
        scope: if some { "some" } else { "all" },
        overall,
        headline,
        games,
        totals,
        unchecked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::cardhealth::{scan_card, scan_registered};
    use crate::core::nand::Keys;
    use crate::core::sdinstall::SdTarget;
    use crate::core::titles::{ContentRef, Ticket};
    use std::io::Cursor;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn keys() -> Keys {
        let hex16 =
            |seed: u8| -> String { (0..16u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        let hex32 =
            |seed: u8| -> String { (0..32u8).map(|i| format!("{:02x}", i ^ seed)).collect() };
        Keys::parse(&format!(
            "master_key_00 = {}\naes_kek_generation_source = {}\naes_key_generation_source = {}\nsd_card_kek_source = {}\nsd_card_save_key_source = {}\nsd_card_nca_key_source = {}\nsave_mac_sd_card_kek_source = {}\nsave_mac_sd_card_key_source = {}\n",
            hex16(1),
            hex16(2),
            hex16(3),
            hex16(4),
            hex32(5),
            hex32(6),
            hex16(7),
            hex16(8)
        ))
    }

    fn body(seed: u8, len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| ((i as u32).wrapping_mul(u32::from(seed) + 3) % 251) as u8)
            .collect()
    }

    fn hex_of(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn id_of(content: &[u8]) -> String {
        hex_of(&Sha256::digest(content)[..16])
    }

    fn record(id: &str, kind: &'static str, storage: &str, contents: &[(&str, u64)]) -> Record {
        Record {
            title_id: id.into(),
            version: 0,
            kind,
            storage: storage.into(),
            in_content_db: Some(true),
            contents: contents
                .iter()
                .map(|(c, s)| ContentRef {
                    content_id: (*c).into(),
                    size: *s,
                    content_type: 1,
                })
                .collect(),
            ticket: None::<Ticket>,
        }
    }

    fn app(id: &str, records: Vec<Record>) -> App {
        App {
            application_id: id.into(),
            registered_at: 1,
            records,
            listed_version: None,
            required_version: None,
        }
    }

    /// A scratch memory card with one console-side FAT volume, six games and a seventh recorded on another card.
    struct Fixture {
        root: PathBuf,
        target: SdTarget,
        fs: fatfs::FileSystem<Cursor<Vec<u8>>>,
        inventory: Inventory,
        labels: BTreeMap<String, GameLabel>,
        card_scan: ContentScan,
        console_scan: ContentScan,
        good_bytes: u64,
        damaged_id: String,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "switch-sd-mgr-gamescheck-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("Nintendo/Contents/registered")).unwrap();
            std::fs::create_dir_all(root.join("Nintendo/save")).unwrap();
            let mut private = vec![0u8; 512];
            for (i, b) in private.iter_mut().enumerate().take(0x20) {
                *b = (i as u8).wrapping_mul(7).wrapping_add(3);
            }
            std::fs::write(root.join("Nintendo/Contents/private"), &private[..16]).unwrap();
            let target = SdTarget::open(&root, &keys(), &private).unwrap();
            let put = |content: &[u8]| -> String {
                let id: [u8; 16] = Sha256::digest(content)[..16].try_into().unwrap();
                target
                    .write_nca_reader(&id, content.len() as u64, || {
                        Ok(Cursor::new(content.to_vec()))
                    })
                    .unwrap();
                hex_of(&id)
            };
            let first = body(1, 2_500_000);
            let second = body(2, 40_000);
            let damaged = body(3, 1_200_000);
            let patch = body(4, 30_000);
            let header = body(6, 20_000);
            let (first_id, second_id) = (put(&first), put(&second));
            let (damaged_id, patch_id) = (put(&damaged), put(&patch));
            let header_id = put(&header);
            // A flipped byte in the body of one file, and one in the header of another.
            let flip = |id: &str, at: u64| {
                let bytes: [u8; 16] = (0..16)
                    .map(|i| u8::from_str_radix(&id[i * 2..i * 2 + 2], 16).unwrap())
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                let file = target.nca_folder(&bytes).join("00");
                let mut data = std::fs::read(&file).unwrap();
                data[at as usize] ^= 0x55;
                std::fs::write(&file, data).unwrap();
            };
            flip(&damaged_id, sdst::NAX0_HEADER as u64 + 700_000);
            flip(&header_id, 0x30);
            let never_written = id_of(b"this file was never written");
            let elsewhere_id = id_of(b"this one is on another card");

            // The console storage: one good file in two parts, as the console keeps it.
            let console_body = body(5, 70_000);
            let console_id = id_of(&console_body);
            let mut disk = Cursor::new(vec![0u8; 16 * 1024 * 1024]);
            fatfs::format_volume(&mut disk, fatfs::FormatVolumeOptions::new()).unwrap();
            let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new()).unwrap();
            {
                let contents = fs.root_dir().create_dir("Contents").unwrap();
                let registered = contents.create_dir("registered").unwrap();
                let folder = registered.create_dir("000000BB").unwrap();
                let nca = folder.create_dir(&format!("{console_id}.nca")).unwrap();
                nca.create_file("00")
                    .unwrap()
                    .write_all(&console_body[..50_000])
                    .unwrap();
                nca.create_file("01")
                    .unwrap()
                    .write_all(&console_body[50_000..])
                    .unwrap();
            }

            let mut archived = record("0100000000004000", "application", "sd card", &[]);
            archived.in_content_db = Some(false);
            let mut elsewhere = record(
                "0100000000007000",
                "application",
                "sd card",
                &[(&elsewhere_id, 5000)],
            );
            elsewhere.in_content_db = Some(false);
            let inventory = Inventory {
                apps: vec![
                    app(
                        "0100000000001000",
                        vec![record(
                            "0100000000001000",
                            "application",
                            "sd card",
                            &[(&first_id, 2_500_000), (&second_id, 40_000)],
                        )],
                    ),
                    app(
                        "0100000000002000",
                        vec![
                            record(
                                "0100000000002000",
                                "application",
                                "sd card",
                                &[(&damaged_id, 1_200_000)],
                            ),
                            record(
                                "0100000000002800",
                                "patch",
                                "sd card",
                                &[(&patch_id, 30_000)],
                            ),
                        ],
                    ),
                    app(
                        "0100000000003000",
                        vec![record(
                            "0100000000003000",
                            "application",
                            "sd card",
                            &[(&never_written, 5000)],
                        )],
                    ),
                    app("0100000000004000", vec![archived]),
                    app(
                        "0100000000005000",
                        vec![record(
                            "0100000000005000",
                            "application",
                            "built-in user",
                            &[(&console_id, 70_000)],
                        )],
                    ),
                    app(
                        "0100000000006000",
                        vec![record(
                            "0100000000006000",
                            "application",
                            "sd card",
                            &[(&header_id, 20_000)],
                        )],
                    ),
                    app("0100000000007000", vec![elsewhere]),
                ],
                ..Inventory::default()
            };
            let labels = BTreeMap::from([(
                "0100000000001000".to_string(),
                GameLabel {
                    name: Some("Garden Friends".into()),
                    version: Some("1.2.0".into()),
                },
            )]);
            let card_scan = scan_card(&target.nintendo, target.keys()).unwrap();
            let console_scan = scan_registered(&fs).unwrap();
            Self {
                root,
                target,
                fs,
                inventory,
                labels,
                card_scan,
                console_scan,
                good_bytes: 2_500_000 + 40_000 + 1_200_000 + 30_000 + 70_000,
                damaged_id,
            }
        }

        fn inputs<'a>(
            &'a self,
            card: &'a CardStore<'a>,
            console: &'a FatStore<'a, Cursor<Vec<u8>>>,
        ) -> Inputs<'a> {
            Inputs {
                card: "SWITCHTEST".into(),
                inventory: &self.inventory,
                console_scan: Some(&self.console_scan),
                card_scan: Some(&self.card_scan),
                console_store: Some(console),
                card_store: Some(card),
                card_unavailable: None,
                labels: &self.labels,
                only: None,
                unchecked: Vec::new(),
            }
        }

        fn card_store(&self) -> CardStore<'_> {
            CardStore {
                nintendo: &self.target.nintendo,
                keys: self.target.keys(),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// One digest of every path and byte below a folder.
    fn tree_hash(dir: &Path) -> String {
        fn walk(dir: &Path, hasher: &mut Sha256) {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            entries.sort();
            for path in entries {
                hasher.update(path.to_string_lossy().as_bytes());
                if path.is_dir() {
                    walk(&path, hasher);
                } else {
                    hasher.update(std::fs::read(&path).unwrap());
                }
            }
        }
        let mut hasher = Sha256::new();
        walk(dir, &mut hasher);
        hex_of(&hasher.finalize())
    }

    #[derive(Default)]
    struct Collect {
        events: Mutex<Vec<ProgressEvent>>,
    }

    impl Progress for Collect {
        fn report(&self, event: &ProgressEvent) {
            self.events.lock().unwrap().push(event.clone());
        }
        fn is_cancelled(&self) -> bool {
            false
        }
    }

    struct StopAfter {
        checks: AtomicUsize,
        after: usize,
    }

    impl Progress for StopAfter {
        fn report(&self, _: &ProgressEvent) {}
        fn is_cancelled(&self) -> bool {
            self.checks.fetch_add(1, Ordering::SeqCst) >= self.after
        }
    }

    fn game<'a>(result: &'a GamesCheck, id: &str) -> &'a GameCheck {
        result
            .games
            .iter()
            .find(|g| g.application_id == id)
            .unwrap_or_else(|| panic!("{id} is not in the result"))
    }

    #[test]
    fn every_file_of_every_game_is_read_and_each_game_gets_its_one_plain_status() {
        let fx = Fixture::new("statuses");
        let (card, console) = (fx.card_store(), FatStore { fs: &fx.fs });
        let collect = Collect::default();
        let result = check(&fx.inputs(&card, &console), &collect).unwrap();

        let good = game(&result, "0100000000001000");
        assert_eq!(good.status, Status::Good);
        assert_eq!(good.name.as_deref(), Some("Garden Friends"));
        assert_eq!(good.version.as_deref(), Some("1.2.0"));
        assert_eq!(good.storage, "memory card");
        assert_eq!((good.files_checked, good.files_total), (2, 2));
        assert_eq!(good.bytes_checked, 2_540_000);
        assert!(good.what_happened.is_none() && good.problems.is_empty());

        let damaged = game(&result, "0100000000002000");
        assert_eq!(damaged.status, Status::Damaged);
        assert_eq!(
            damaged.name, None,
            "no known name: null, the sentences use the stand-in"
        );
        assert_eq!(
            damaged.problems,
            vec![Problem {
                content_id: fx.damaged_id.clone(),
                kind: PartKind::Base,
                what: What::DoesNotMatch,
                bytes: Some(1_200_000),
            }]
        );
        assert_eq!((damaged.files_checked, damaged.files_total), (2, 2));
        let said = damaged.what_happened.as_deref().unwrap();
        assert!(
            said.contains("Game 0100000000002000") && said.contains("1 file"),
            "{said}"
        );
        assert!(
            damaged
                .still_safe
                .as_deref()
                .unwrap()
                .contains("Nothing was changed")
        );
        assert!(
            damaged
                .what_to_do
                .as_deref()
                .unwrap()
                .contains("Add Game 0100000000002000 again")
        );

        let incomplete = game(&result, "0100000000003000");
        assert_eq!(incomplete.status, Status::Incomplete);
        assert_eq!(incomplete.problems.len(), 1);
        assert_eq!(incomplete.problems[0].what, What::Missing);
        assert_eq!(incomplete.problems[0].bytes, Some(5000));
        assert_eq!((incomplete.files_checked, incomplete.files_total), (0, 1));

        let archived = game(&result, "0100000000004000");
        assert_eq!(archived.status, Status::Archived);
        assert!(archived.problems.is_empty() && archived.what_happened.is_none());

        let console_game = game(&result, "0100000000005000");
        assert_eq!(console_game.status, Status::Good);
        assert_eq!(console_game.storage, "console storage");
        assert_eq!(console_game.bytes_checked, 70_000);

        let unreadable = game(&result, "0100000000006000");
        assert_eq!(
            unreadable.status,
            Status::Unreadable,
            "a header that does not open is never called damaged"
        );
        assert_eq!(unreadable.problems[0].what, What::Unreadable);
        assert_eq!(unreadable.problems[0].bytes, None);
        assert_eq!(unreadable.files_checked, 0);

        let elsewhere = game(&result, "0100000000007000");
        assert_eq!(elsewhere.status, Status::NotChecked);
        assert!(
            elsewhere
                .what_happened
                .as_deref()
                .unwrap()
                .contains("another card")
        );
        assert!(elsewhere.problems.is_empty());

        assert_eq!(
            result.totals,
            Totals {
                games: 7,
                good: 2,
                damaged: 1,
                incomplete: 1,
                unreadable: 1,
                archived: 1,
                not_checked: 1,
                files: 5,
                bytes: fx.good_bytes,
            }
        );
        assert_eq!(result.overall, "problem");
        assert_eq!(
            result.headline,
            "2 of 6 games have damaged or missing files: Game 0100000000002000, Game 0100000000003000."
        );
        assert_eq!((result.card.as_str(), result.scope), ("SWITCHTEST", "all"));
        assert!(result.checked_at.contains('T'), "{}", result.checked_at);
        assert!(result.unchecked.is_empty());
        let json = serde_json::to_value(&result).unwrap();
        // Sorted by the name shown (a game with no known name sorts by its stand-in "Game <id>"); the JSON names are the pinned ones.
        assert_eq!(json["games"][0]["application_id"], "0100000000002000");
        assert_eq!(json["games"][0]["status"], "damaged");
        assert_eq!(json["games"][0]["name"], serde_json::Value::Null);
        assert_eq!(json["games"][0]["problems"][0]["what"], "does_not_match");
        assert_eq!(json["games"][6]["status"], "good");
        assert_eq!(json["games"][6]["name"], "Garden Friends");
        assert_eq!(json["overall"], "problem");
        assert_eq!(json["scope"], "all");
        assert!(json["games"].as_array().unwrap().iter().any(|g| {
            g["problems"]
                .as_array()
                .is_some_and(|p| p.iter().any(|x| x["kind"] == "base"))
        }));
    }

    #[test]
    fn progress_is_in_bytes_with_a_true_total_and_ends_at_the_total() {
        let fx = Fixture::new("progress");
        let (card, console) = (fx.card_store(), FatStore { fs: &fx.fs });
        let collect = Collect::default();
        check(&fx.inputs(&card, &console), &collect).unwrap();
        let events = collect.events.lock().unwrap();
        assert!(events.len() >= 3, "{}", events.len());
        assert!(
            events
                .iter()
                .all(|e| e.operation == "games_check" && e.stage == "check")
        );
        // The total is every byte that is read (the files that can be read), the same on every event.
        assert!(events.iter().all(|e| e.total == Some(fx.good_bytes)));
        let done: Vec<u64> = events.iter().map(|e| e.done.unwrap()).collect();
        assert!(done.windows(2).all(|w| w[0] <= w[1]), "{done:?}");
        let last = events.last().unwrap();
        assert_eq!(
            (last.done, last.total),
            (Some(fx.good_bytes), Some(fx.good_bytes))
        );
        let found = last.found.as_ref().unwrap();
        // The games that were read (the missing, archived, unreadable and other-card ones have nothing to read).
        assert_eq!(found["games_total"], 3);
        assert_eq!(found["games_done"], 3);
        assert!(
            events
                .iter()
                .any(|e| e.message == "Checking Garden Friends")
        );
    }

    #[test]
    fn a_stopped_check_returns_cancelled_with_three_plain_parts() {
        let fx = Fixture::new("stop");
        let (card, console) = (fx.card_store(), FatStore { fs: &fx.fs });
        let stop = StopAfter {
            checks: AtomicUsize::new(0),
            after: 3,
        };
        let error = check(&fx.inputs(&card, &console), &stop).unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled);
        let plain = error.plain();
        assert!(plain.what_happened.contains("stopped"));
        assert!(plain.still_safe.contains("Nothing was changed"));
        assert!(plain.what_to_do.contains("Start the check again"));
        // A stop between the 1 MiB steps of one large file also ends the read.
        let stop = StopAfter {
            checks: AtomicUsize::new(0),
            after: 2,
        };
        assert_eq!(
            check(&fx.inputs(&card, &console), &stop).unwrap_err().code,
            ErrorCode::Cancelled
        );
    }

    #[test]
    fn the_check_changes_nothing_on_the_card() {
        let fx = Fixture::new("readonly");
        let before = tree_hash(&fx.root);
        let (card, console) = (fx.card_store(), FatStore { fs: &fx.fs });
        check(&fx.inputs(&card, &console), &Collect::default()).unwrap();
        assert_eq!(tree_hash(&fx.root), before);
    }

    #[test]
    fn asking_for_some_games_checks_only_those_and_names_a_game_that_is_not_there() {
        let fx = Fixture::new("only");
        let (card, console) = (fx.card_store(), FatStore { fs: &fx.fs });
        let mut inputs = fx.inputs(&card, &console);
        inputs.only =
            Some(parse_only(&["0x0100000000001000".into(), "0100000000009999".into()]).unwrap());
        let result = check(&inputs, &Collect::default()).unwrap();
        assert_eq!(result.scope, "some");
        assert_eq!(result.games.len(), 1);
        assert_eq!(result.games[0].application_id, "0100000000001000");
        assert_eq!(result.overall, "good");
        assert_eq!(result.headline, "Your game checked out fine.");
        assert_eq!(result.totals.bytes, 2_540_000);
        assert_eq!(result.unchecked.len(), 1);
        assert_eq!(result.unchecked[0].code, "game_not_found");
        let bad = parse_only(&["zelda".into()]).unwrap_err();
        assert_eq!(bad.code, ErrorCode::InvalidArgument);
    }

    #[test]
    fn a_card_that_cannot_be_read_leaves_its_games_not_checked_never_good_and_never_a_problem() {
        let fx = Fixture::new("nocard");
        let console = FatStore { fs: &fx.fs };
        let card = fx.card_store();
        let mut inputs = fx.inputs(&card, &console);
        inputs.card_scan = None;
        inputs.card_store = None;
        let note = Unchecked::new(
            "card_pairing",
            "Whether the card belongs to this emuMMC",
            "The memory card could not be matched to this emuMMC's storage.",
            "Check the key file on the card, then check again.",
        );
        inputs.card_unavailable = Some(note.clone());
        inputs.unchecked = vec![note];
        let result = check(&inputs, &Collect::default()).unwrap();
        let on_card = game(&result, "0100000000002000");
        assert_eq!(on_card.status, Status::NotChecked);
        assert_eq!(
            on_card.what_happened.as_deref(),
            Some("The memory card could not be matched to this emuMMC's storage.")
        );
        assert!(on_card.still_safe.is_some() && on_card.what_to_do.is_some());
        assert_eq!(game(&result, "0100000000005000").status, Status::Good);
        assert_eq!(result.totals.damaged + result.totals.incomplete, 0);
        assert_eq!(result.overall, "good");
        assert_eq!(result.unchecked.len(), 1);
    }

    #[test]
    fn games_in_the_consoles_own_storage_are_listed_not_checked_with_three_parts() {
        let why = Reason {
            what_happened:
                "These games live in the console's own storage, which this check cannot read yet."
                    .into(),
            still_safe: "Nothing was changed, and nothing is known to be wrong with them.".into(),
            what_to_do: "Nothing to do for now.".into(),
        };
        let games = vec![
            ("0100000000001000".to_string(), GameLabel::default()),
            (
                "0100000000002000".to_string(),
                GameLabel {
                    name: Some("Block Quest".into()),
                    version: None,
                },
            ),
        ];
        let result = not_read("SWITCH2", &games, None, &why, Vec::new());
        assert_eq!(result.overall, "not_checked");
        assert_eq!(result.totals.not_checked, 2);
        assert_eq!(result.totals.good, 0);
        assert!(result.games.iter().all(|g| g.status == Status::NotChecked
            && g.what_happened.is_some()
            && g.still_safe.is_some()
            && g.what_to_do.is_some()));
        assert_eq!(
            result.headline,
            "The games on this card could not be checked this time."
        );
        let some = BTreeSet::from(["0100000000002000".to_string()]);
        assert_eq!(
            not_read("SWITCH2", &games, Some(&some), &why, Vec::new())
                .games
                .len(),
            1
        );
    }

    #[test]
    fn a_check_that_could_not_start_is_not_checked_and_a_card_with_no_games_is_not_a_problem() {
        let note = Unchecked::new(
            "keys",
            "The key file",
            "The key file could not be opened.",
            "Check it.",
        );
        let result = cannot_run("SWITCHTEST", false, note);
        assert_eq!((result.overall, result.totals.games), ("not_checked", 0));
        assert_eq!(result.unchecked.len(), 1);
        let empty = result_for_no_games();
        assert_eq!(empty.overall, "good");
        assert_eq!(
            empty.headline,
            "There are no installed games on this card to check."
        );
    }

    fn result_for_no_games() -> GamesCheck {
        let inventory = Inventory::default();
        let labels = BTreeMap::new();
        check(
            &Inputs {
                card: "X".into(),
                inventory: &inventory,
                console_scan: None,
                card_scan: None,
                console_store: None,
                card_store: None,
                card_unavailable: None,
                labels: &labels,
                only: None,
                unchecked: Vec::new(),
            },
            &Collect::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_cut_off_copy_is_a_wrong_size_and_the_card_and_console_stores_agree_on_what_they_read() {
        // A file whose chunk lost its tail: the header states more than the file holds.
        let fx = Fixture::new("short");
        let content = body(9, 100_000);
        let id: [u8; 16] = Sha256::digest(&content)[..16].try_into().unwrap();
        fx.target
            .write_nca_reader(&id, 100_000, || Ok(Cursor::new(content.clone())))
            .unwrap();
        let file = fx.target.nca_folder(&id).join("00");
        let data = std::fs::read(&file).unwrap();
        std::fs::write(&file, &data[..data.len() - 30_000]).unwrap();
        let card = fx.card_store();
        let mut hasher = Sha256::new();
        let summary = card
            .read(&sdst::registered_folder(&id), &hex_of(&id), &mut |c| {
                hasher.update(c);
                true
            })
            .unwrap();
        assert!(summary.short);
        assert_eq!(summary.declared, Some(100_000));
        assert_ne!(hex_of(&hasher.finalize()[..16]), hex_of(&id));
        // A file that is not there is `Missing`, and a stop is `Stopped`.
        assert!(matches!(
            card.read("00000000", &"ab".repeat(16), &mut |_| true),
            Err(ReadFailure::Missing)
        ));
        let first = fx.inventory.apps[0].records[0].contents[0]
            .content_id
            .clone();
        let folder = fx
            .card_scan
            .files
            .iter()
            .find(|f| f.id == first)
            .unwrap()
            .folder
            .clone();
        assert!(matches!(
            card.read(&folder, &first, &mut |_| false),
            Err(ReadFailure::Stopped)
        ));
    }
}
