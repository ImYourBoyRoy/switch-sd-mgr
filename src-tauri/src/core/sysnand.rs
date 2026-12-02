// ./src-tauri/src/core/sysnand.rs
//! The games of a card whose games live in the console's own storage (SysNAND), read from the card's `Nintendo/Contents` folder alone.
//! Operational Notes: the console keeps the registry of such games (which titles exist, their updates and extras) in its internal storage, which
//! this app cannot reach from the SD. The card still holds the content: every file below `Nintendo/Contents/registered` is wrapped in NAX0 with the
//! console's SD seed. That seed is the first 16 bytes of the SD seed of the console and sits in the console's own `prod.keys` as `sd_seed` (Lockpick
//! writes it): with it the wrapping opens, each file's first bytes say what the content is, and a Meta NCA carries a CNMT with the title id, the
//! version, the kind and the list of contents. So a game list is built from the card alone: sizes are the real sizes of the files, the title id,
//! the update and extras come from the CNMTs, and names and icons from the Control NCAs the usual way.
//!
//! Nothing is guessed and nothing is written. A seed that does not open the files (a keys file of another console) is found out by the header MAC of the
//! first files and reported as such (`Problem::SeedDoesNotOpen`); a keys file without `sd_seed` is `Problem::NoSeed`. Both leave the card's files
//! counted by size only (`survey`), never named. A Meta NCA that needs a newer key than the keys file holds is listed in `need_newer_keys`, not
//! treated as damaged.
use super::nand::Keys;
use super::ncmdb::{self, Cnmt};
use super::sdstorage::{self, ChunkedFile, NaxReader, SdContent, SdKeys};
use super::titles::{self, App, ContentRef, Inventory, Record};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The console's own `Nintendo/Contents/registered` folder of a card, when it holds anything.
pub fn registered_folder(root: &Path) -> PathBuf {
    root.join("Nintendo").join("Contents").join("registered")
}

/// What the card's own `Nintendo` folder holds, counted without any key: how many content files and how many bytes they use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Survey {
    pub files: usize,
    pub bytes: u64,
}

fn folder_bytes(path: &Path) -> u64 {
    if path.is_dir() {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|m| m.len())
            .sum()
    } else {
        std::fs::metadata(path).map_or(0, |m| m.len())
    }
}

/// Counts the content files below `<root>/Nintendo/Contents/registered` (a split file counts once) and their size on the card.
pub fn survey(root: &Path) -> Survey {
    let mut out = Survey::default();
    for folder in std::fs::read_dir(registered_folder(root))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
    {
        for file in std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with(".nca"))
            })
        {
            out.files += 1;
            out.bytes += folder_bytes(&file);
        }
    }
    out
}

/// Why the card's own game files could not be opened (each is a reason in plain words, never an error to show raw).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The card has no `Nintendo` folder with content.
    NoFolder,
    /// The keys file has no `sd_seed` line, so the files cannot be unwrapped.
    NoSeed,
    /// The keys file has a seed but the files do not open with it (the keys belong to another console).
    SeedDoesNotOpen,
    /// A key that unwrapping needs is missing from the keys file (named, never its value).
    KeyMissing(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoFolder => write!(f, "the card has no game files of its own"),
            Self::NoSeed => write!(
                f,
                "the keys file does not hold the console's SD seed (sd_seed), so the game files cannot be opened"
            ),
            Self::SeedDoesNotOpen => write!(
                f,
                "the keys file does not open this card's game files (its keys belong to another console)"
            ),
            Self::KeyMissing(name) => write!(f, "the keys file is missing {name}"),
        }
    }
}

/// An open card: the folder and the SD keys that unwrap its files.
pub struct Access {
    pub nintendo: PathBuf,
    pub sd: SdKeys,
}

/// Opens the card's own game files with the keys file's SD seed, proving the seed on the first files (their NAX0 header MAC).
pub fn open(root: &Path, keys: &Keys) -> Result<Access, Problem> {
    let nintendo = root.join("Nintendo");
    if survey(root).files == 0 {
        return Err(Problem::NoFolder);
    }
    let seed: [u8; 16] = keys
        .get("sd_seed", 16)
        .ok()
        .and_then(|s| s.try_into().ok())
        .filter(|s: &[u8; 16]| s.iter().any(|b| *b != 0))
        .ok_or(Problem::NoSeed)?;
    let sd = sdstorage::derive_sd_keys(keys, &seed).map_err(|e| {
        let text = format!("{e:#}");
        let name = text
            .strip_prefix("Key ")
            .and_then(|t| t.split(' ').next())
            .unwrap_or("a key")
            .to_string();
        Problem::KeyMissing(name)
    })?;
    // Prove the seed on a few files: a wrong seed opens none of them.
    let mut proved = false;
    'probe: for folder in std::fs::read_dir(registered_folder(root))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .take(8)
    {
        for file in std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nca")))
            .take(2)
        {
            if open_file(&nintendo, &sd, &file, |_| Ok(())).is_ok() {
                proved = true;
                break 'probe;
            }
        }
    }
    if proved {
        Ok(Access { nintendo, sd })
    } else {
        Err(Problem::SeedDoesNotOpen)
    }
}

/// Opens one content file (a single file or a folder of chunks) as decrypted content and runs `work` on it.
fn open_file<T>(
    nintendo: &Path,
    sd: &SdKeys,
    file: &Path,
    work: impl FnOnce(&mut dyn ReadSeek) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let path = sdstorage::nax_path(nintendo, file)?;
    if file.is_dir() {
        let mut reader = NaxReader::open(ChunkedFile::open(file)?, &path, sd)?;
        work(&mut reader)
    } else {
        let mut reader = NaxReader::open(std::fs::File::open(file)?, &path, sd)?;
        work(&mut reader)
    }
}

/// `Read + Seek` as one object, so one closure serves a file and a folder of chunks.
pub trait ReadSeek: std::io::Read + std::io::Seek {}
impl<T: std::io::Read + std::io::Seek> ReadSeek for T {}

/// One content the CNMT of a title lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub content_id: String,
    /// ncm content type: 0 meta, 1 program, 2 data, 3 control, 4 html document, 5 legal, 6 delta.
    pub content_type: u8,
    /// The size the CNMT says.
    pub size: u64,
    /// The file is on the card.
    pub present: bool,
}

/// One title (a game, an update or an extra) found through the CNMT of its Meta NCA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub title_id: u64,
    pub version: u32,
    /// 0x80 application, 0x81 patch, 0x82 add-on.
    pub meta_type: u8,
    /// The game this belongs to (the title id itself for a base game).
    pub application_id: u64,
    pub meta_id: String,
    pub meta_bytes: u64,
    pub contents: Vec<Listed>,
}

impl Part {
    /// The listed contents that are not on the card (delta fragments are optional and never count).
    pub fn missing(&self) -> Vec<&Listed> {
        self.contents
            .iter()
            .filter(|c| !c.present && c.content_type != 6)
            .collect()
    }
}

/// A Meta file that needs a key the keys file does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyGap {
    pub content_id: String,
    /// The title the Meta file belongs to (from its header), when the header opened.
    pub title_id: Option<u64>,
    /// The game that title belongs to: itself for a game, the game an update or an extra is for.
    pub application_id: Option<u64>,
    /// 0x80 application, 0x81 patch, 0x82 add-on, from the title id's layout.
    pub meta_type: Option<u8>,
    /// The name of the missing key (a name, never a value), for example `key_area_key_application_13`.
    pub needs_key: String,
    /// The key generation in that name (0x13), when it has one.
    pub key_generation: Option<u8>,
}

/// The game and the kind of a title id by its layout: a game ends in `000`, its update in `800`, an extra's id is in the next block up.
pub fn kind_and_application_of_title(title_id: u64) -> (u8, u64) {
    match title_id & 0xFFF {
        0 => (0x80, title_id),
        0x800 => (0x81, title_id & !0xFFF),
        _ => (0x82, (title_id & !0xFFF).saturating_sub(0x1000)),
    }
}

/// The key name in an error such as `Key key_area_key_application_13 is missing from the keys file`, and its generation.
fn missing_key_of(error: &str) -> (String, Option<u8>) {
    let name = error
        .split_whitespace()
        .skip_while(|w| *w != "Key")
        .nth(1)
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .to_string();
    let generation = name
        .rsplit('_')
        .next()
        .and_then(|tail| u8::from_str_radix(tail, 16).ok());
    (name, generation)
}

/// Everything read from the card's own game files.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    /// Content files whose wrapping opened, by id, with their real size.
    pub files: BTreeMap<String, u64>,
    /// Content files whose wrapping did not open (damaged, or wrapped by another console).
    pub unreadable: Vec<String>,
    /// Meta NCAs that need a newer key than the keys file holds: the game cannot be named from this file.
    pub need_newer_keys: Vec<String>,
    /// For each of those, what could be learned without the missing key: the title the file belongs to (its header opens with the header key
    /// alone) and which key it needs. This is how a screen can say WHICH game needs a newer key file.
    pub key_gaps: Vec<KeyGap>,
    pub parts: Vec<Part>,
    /// Older versions of a title that the card also holds (only the newest is shown as the title's version).
    pub superseded: Vec<(u64, u32)>,
    /// Content files no CNMT names (only said when every Meta NCA could be read).
    pub unreferenced: Vec<(String, u64)>,
    pub total_bytes: u64,
}

fn id_of(name: &str) -> String {
    name.trim_end_matches(".nca")
        .trim_end_matches(".NCA")
        .to_ascii_lowercase()
}

fn file_of(nintendo: &Path, content_id: &str) -> Option<PathBuf> {
    let bytes: Vec<u8> = (0..content_id.len() / 2)
        .map(|i| u8::from_str_radix(content_id.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    let id: [u8; 16] = bytes.try_into().ok()?;
    Some(
        nintendo
            .join("Contents/registered")
            .join(sdstorage::registered_folder(&id))
            .join(format!("{content_id}.nca")),
    )
}

fn application_of(cnmt: &Cnmt) -> Option<u64> {
    match cnmt.meta_type {
        0x80 => Some(cnmt.title_id),
        0x81 | 0x82 => cnmt
            .extended_header
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes),
        _ => None,
    }
}

fn to_part(
    cnmt: &Cnmt,
    meta_id: &str,
    meta_bytes: u64,
    files: &BTreeMap<String, u64>,
) -> Option<Part> {
    let application_id = application_of(cnmt)?;
    let contents = cnmt
        .contents
        .iter()
        .map(|c| {
            let id = c.id.iter().map(|b| format!("{b:02x}")).collect::<String>();
            Listed {
                present: files.contains_key(&id),
                content_id: id,
                content_type: c.content_type,
                size: c.size,
            }
        })
        .collect();
    Some(Part {
        title_id: cnmt.title_id,
        version: cnmt.version,
        meta_type: cnmt.meta_type,
        application_id,
        meta_id: meta_id.to_string(),
        meta_bytes,
        contents,
    })
}

/// Reads every content file's first bytes and every Meta NCA's CNMT. `on_progress(done, total)` is told as it goes. Read-only.
pub fn scan(
    access: &Access,
    keys: &Keys,
    on_progress: &mut dyn FnMut(usize, usize),
) -> anyhow::Result<Scan> {
    let listing: Vec<SdContent> = sdstorage::list_registered(&access.nintendo, &access.sd)?;
    let mut out = Scan::default();
    for item in &listing {
        let id = id_of(&item.content_id);
        if item.header_valid {
            out.files
                .insert(id, item.content_size.unwrap_or(item.size_on_disk));
        } else {
            out.unreadable.push(id);
        }
        out.total_bytes += item.size_on_disk;
    }
    let total = out.files.len();
    let mut metas: Vec<(String, u64, Cnmt)> = Vec::new();
    for (index, (id, bytes)) in out.files.clone().into_iter().enumerate() {
        on_progress(index, total);
        let Some(file) = file_of(&access.nintendo, &id) else {
            continue;
        };
        match open_file(&access.nintendo, &access.sd, &file, |reader| {
            super::nand::read_cnmt(&mut { reader }, keys)
        }) {
            Ok(Some(raw)) => match ncmdb::parse_cnmt(&raw) {
                Ok(cnmt) => metas.push((id, bytes, cnmt)),
                Err(_) => out.unreadable.push(id),
            },
            Ok(None) => {}
            Err(error) => {
                let text = format!("{error:#}");
                if text.contains("is missing from the keys file") {
                    let (needs_key, key_generation) = missing_key_of(&text);
                    let title_id = open_file(&access.nintendo, &access.sd, &file, |reader| {
                        super::nand::nca_header_info(&mut { reader }, keys)
                    })
                    .ok()
                    .map(|info| info.program_id);
                    let kind = title_id.map(kind_and_application_of_title);
                    out.key_gaps.push(KeyGap {
                        content_id: id.clone(),
                        title_id,
                        application_id: kind.map(|k| k.1),
                        meta_type: kind.map(|k| k.0),
                        needs_key,
                        key_generation,
                    });
                    out.need_newer_keys.push(id);
                } else {
                    out.unreadable.push(id);
                }
            }
        }
    }
    on_progress(total, total);
    // The newest version of each title is the one shown; an older copy is said once.
    let mut newest: BTreeMap<u64, u32> = BTreeMap::new();
    for (_, _, cnmt) in &metas {
        let entry = newest.entry(cnmt.title_id).or_insert(cnmt.version);
        *entry = (*entry).max(cnmt.version);
    }
    let mut referenced: BTreeSet<String> = BTreeSet::new();
    for (id, bytes, cnmt) in &metas {
        referenced.insert(id.clone());
        for c in &cnmt.contents {
            referenced.insert(c.id.iter().map(|b| format!("{b:02x}")).collect());
        }
        if newest.get(&cnmt.title_id) != Some(&cnmt.version) {
            out.superseded.push((cnmt.title_id, cnmt.version));
            continue;
        }
        if let Some(part) = to_part(cnmt, id, *bytes, &out.files) {
            out.parts.push(part);
        }
    }
    out.parts
        .sort_by_key(|p| (p.application_id, p.meta_type, p.title_id));
    // Files nothing names: only said when nothing was left unread (a Meta NCA we could not open might name them).
    if out.need_newer_keys.is_empty() && out.unreadable.is_empty() {
        out.unreferenced = out
            .files
            .iter()
            .filter(|(id, _)| !referenced.contains(*id))
            .map(|(id, bytes)| (id.clone(), *bytes))
            .collect();
    }
    Ok(out)
}

impl Scan {
    /// The games as the console's registry would list them, built from the CNMTs: every record on the memory card, sizes from the real files.
    pub fn inventory(&self) -> Inventory {
        let mut by_app: BTreeMap<u64, Vec<&Part>> = BTreeMap::new();
        for part in &self.parts {
            by_app.entry(part.application_id).or_default().push(part);
        }
        let mut inventory = Inventory::default();
        for (application_id, parts) in by_app {
            let records = parts
                .iter()
                .map(|part| {
                    let mut contents = vec![ContentRef {
                        content_id: part.meta_id.clone(),
                        size: part.meta_bytes,
                        content_type: 0,
                    }];
                    contents.extend(part.contents.iter().filter(|c| c.present).map(|c| {
                        ContentRef {
                            content_id: c.content_id.clone(),
                            size: self.files.get(&c.content_id).copied().unwrap_or(c.size),
                            content_type: c.content_type,
                        }
                    }));
                    Record {
                        title_id: format!("{:016x}", part.title_id),
                        version: part.version,
                        kind: titles::kind_of(part.meta_type),
                        storage: "sd card".to_string(),
                        in_content_db: None,
                        contents,
                        ticket: None,
                    }
                })
                .collect();
            inventory.apps.push(App {
                application_id: format!("{application_id:016x}"),
                registered_at: 0,
                records,
                listed_version: None,
                required_version: None,
            });
        }
        // An update or an extra whose base game is not on the card still shows under its game id; the game then has no application record.
        inventory
    }

    /// Games (application ids) that have at least one part with a listed content missing from the card, with the ids of the missing files.
    pub fn damaged_games(&self) -> BTreeMap<u64, Vec<String>> {
        let mut out: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for part in &self.parts {
            let missing: Vec<String> = part
                .missing()
                .iter()
                .map(|c| c.content_id.clone())
                .collect();
            if !missing.is_empty() {
                out.entry(part.application_id).or_default().extend(missing);
            }
        }
        out
    }

    /// Updates or extras whose game is not on the card.
    pub fn parts_without_game(&self) -> Vec<u64> {
        let bases: BTreeSet<u64> = self
            .parts
            .iter()
            .filter(|p| p.meta_type == 0x80)
            .map(|p| p.title_id)
            .collect();
        self.parts
            .iter()
            .filter(|p| p.meta_type != 0x80 && !bases.contains(&p.application_id))
            .map(|p| p.application_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_missing_key_is_named_with_its_generation_and_a_title_id_says_game_update_or_extra() {
        let (name, generation) = super::missing_key_of(
            "opening the file: Key key_area_key_application_13 is missing from the keys file",
        );
        assert_eq!(
            (name.as_str(), generation),
            ("key_area_key_application_13", Some(0x13))
        );
        assert_eq!(
            super::missing_key_of("something else"),
            (String::new(), None)
        );
        // A game ends in 000, its update in 800, an extra's id is in the next block up.
        assert_eq!(
            super::kind_and_application_of_title(0x0100_f430_08c4_4000),
            (0x80, 0x0100_f430_08c4_4000)
        );
        assert_eq!(
            super::kind_and_application_of_title(0x0100_f430_08c4_4800),
            (0x81, 0x0100_f430_08c4_4000)
        );
        assert_eq!(
            super::kind_and_application_of_title(0x0100_f430_08c4_5001),
            (0x82, 0x0100_f430_08c4_4000)
        );
    }

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-sysnand-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_survey_counts_files_and_bytes_without_any_key_and_a_split_file_counts_once() {
        let root = temp("survey");
        let registered = registered_folder(&root);
        std::fs::create_dir_all(registered.join("00000001")).unwrap();
        std::fs::create_dir_all(registered.join("000000AB/aa.nca")).unwrap();
        std::fs::write(registered.join("00000001/bb.nca"), vec![0u8; 300]).unwrap();
        std::fs::write(registered.join("000000AB/aa.nca/00"), vec![0u8; 500]).unwrap();
        std::fs::write(registered.join("000000AB/aa.nca/01"), vec![0u8; 200]).unwrap();
        std::fs::write(registered.join("00000001/notes.txt"), b"ignored").unwrap();
        assert_eq!(
            survey(&root),
            Survey {
                files: 2,
                bytes: 1000
            }
        );
        assert_eq!(survey(&temp("empty")), Survey::default());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_keys_file_without_the_seed_or_a_card_without_content_is_said_in_words() {
        let root = temp("problems");
        let keys = Keys::parse("master_key_00 = 00112233445566778899aabbccddeeff\n");
        assert_eq!(open(&root, &keys).err(), Some(Problem::NoFolder));
        let registered = registered_folder(&root);
        std::fs::create_dir_all(registered.join("00000001")).unwrap();
        std::fs::write(registered.join("00000001/bb.nca"), vec![0u8; 0x4100]).unwrap();
        assert_eq!(open(&root, &keys).err(), Some(Problem::NoSeed));
        assert!(Problem::NoSeed.to_string().contains("sd_seed"));
        let _ = std::fs::remove_dir_all(root);
    }

    fn cnmt_part(
        id: u64,
        version: u32,
        meta_type: u8,
        app: u64,
        listed: &[(&str, u8, bool)],
    ) -> Part {
        Part {
            title_id: id,
            version,
            meta_type,
            application_id: app,
            meta_id: format!("{id:032x}"),
            meta_bytes: 16384,
            contents: listed
                .iter()
                .map(|(c, t, present)| Listed {
                    content_id: (*c).to_string(),
                    content_type: *t,
                    size: 1000,
                    present: *present,
                })
                .collect(),
        }
    }

    // ---- a generated card: real NAX0 wrapping and real Meta NCAs, with made-up keys ----------------------------------------------------------

    const HEADER_KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    fn fake_keys(seed: &str) -> Keys {
        // Made-up key material, built at run time (no key-looking value is written in the source).
        let (master, kek, generation, sd_kek) = (
            "11".repeat(16),
            "22".repeat(16),
            "33".repeat(16),
            "44".repeat(16),
        );
        Keys::parse(&format!(
            "header_key = {HEADER_KEY}\nkey_area_key_application_00 = a0a1a2a3a4a5a6a7a8a9aaabacadaeaf\n\
             master_key_00 = {master}\naes_kek_generation_source = {kek}\n\
             aes_key_generation_source = {generation}\nsd_card_kek_source = {sd_kek}\n\
             sd_card_save_key_source = {s32}\nsd_card_nca_key_source = {n32}\nsd_seed = {seed}\n",
            s32 = "55".repeat(32),
            n32 = "66".repeat(32),
        ))
    }

    fn pfs0(name: &str, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"PFS0");
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&((name.len() + 1) as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(data);
        out
    }

    /// A CNMT of one content (a program NCA of `size` bytes) for a title of the given kind.
    fn cnmt(
        title_id: u64,
        version: u32,
        meta_type: u8,
        application: u64,
        content_id: [u8; 16],
        size: u8,
    ) -> Vec<u8> {
        let ext_len: usize = if meta_type == 0x80 { 0x10 } else { 0x18 };
        let mut data = vec![0u8; 0x20 + ext_len + 0x38];
        data[0..8].copy_from_slice(&title_id.to_le_bytes());
        data[8..12].copy_from_slice(&version.to_le_bytes());
        data[12] = meta_type;
        data[14..16].copy_from_slice(&(ext_len as u16).to_le_bytes());
        data[16..18].copy_from_slice(&1u16.to_le_bytes());
        data[0x20..0x28].copy_from_slice(&application.to_le_bytes());
        let record = 0x20 + ext_len;
        data[record + 0x20..record + 0x30].copy_from_slice(&content_id);
        data[record + 0x30..record + 0x36].copy_from_slice(&[size, 0, 0, 0, 0, 0]);
        data[record + 0x36] = 1;
        data
    }

    /// A Meta NCA (header encrypted with the fake header key, one PFS0 section holding the CNMT).
    fn meta_nca(cnmt_bytes: &[u8]) -> Vec<u8> {
        nca(1, &pfs0("meta.cnmt", cnmt_bytes))
    }

    /// An NCA of the given content type (0 program, 1 meta, 3 control, ...) with one section of `inner`, its header encrypted with the fake header key.
    fn nca(content_type: u8, inner: &[u8]) -> Vec<u8> {
        use xts_mode::Xts128;
        let mut section = inner.to_vec();
        section.resize(inner.len().div_ceil(0x200) * 0x200, 0);
        let mut header = vec![0u8; 0xC00];
        header[0x200..0x204].copy_from_slice(b"NCA3");
        header[0x205] = content_type;
        header[0x206] = 1;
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
        let key: Vec<u8> = (0..32).map(|i| i as u8).collect();
        let xts = Xts128::new(
            crate::core::utils::aes128(&key[..16]),
            crate::core::utils::aes128(&key[16..]),
        );
        xts.encrypt_area(&mut header, 0x200, 0, crate::core::utils::be_tweak);
        let mut nca = header;
        nca.extend_from_slice(&section);
        nca
    }

    /// Writes one content file below the card's `Nintendo/Contents/registered`, NAX0-wrapped for its path.
    fn put(root: &Path, sd: &SdKeys, id: [u8; 16], plain: &[u8]) {
        let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let folder = registered_folder(root).join(sdstorage::registered_folder(&id));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("{hex}.nca"));
        let path = sdstorage::nax_path(&root.join("Nintendo"), &file).unwrap();
        let wrapped = sdstorage::encrypt_nax(plain, &path, sdstorage::NaxKind::Nca, sd, &[7u8; 32]);
        std::fs::write(file, wrapped).unwrap();
    }

    const SEED: &str = "0f0e0d0c0b0a09080706050403020100";

    /// A card whose console installed one game, its update and one extra into the card's own Nintendo folder, plus one file nothing names.
    fn generated_card(name: &str) -> (PathBuf, Keys) {
        let root = temp(name);
        let keys = fake_keys(SEED);
        let seed: [u8; 16] = keys.get("sd_seed", 16).unwrap().try_into().unwrap();
        let sd = sdstorage::derive_sd_keys(&keys, &seed).unwrap();
        let game = 0x0100_0000_0000_a000u64;
        let (program, update_program, dlc_data) = ([1u8; 16], [2u8; 16], [3u8; 16]);
        let metas = [
            ([0x11u8; 16], cnmt(game, 0, 0x80, game, program, 9)),
            (
                [0x12u8; 16],
                cnmt(game + 0x800, 65536, 0x81, game, update_program, 4),
            ),
            (
                [0x13u8; 16],
                cnmt(game + 0x1001, 0, 0x82, game, dlc_data, 2),
            ),
        ];
        for (id, cnmt_bytes) in &metas {
            put(&root, &sd, *id, &meta_nca(cnmt_bytes));
        }
        put(&root, &sd, program, &nca(0, &vec![9u8; 5000]));
        put(&root, &sd, update_program, &nca(0, &vec![4u8; 300]));
        put(&root, &sd, dlc_data, &nca(2, &[2u8; 70]));
        put(&root, &sd, [0x99u8; 16], &nca(0, &[1u8; 40]));
        (root, keys)
    }

    #[test]
    fn a_generated_card_is_read_from_its_own_files_with_the_keys_files_seed() {
        let (root, keys) = generated_card("generated");
        assert_eq!(survey(&root).files, 7);
        let access = open(&root, &keys).expect("the seed opens the files");
        let scan = scan(&access, &keys, &mut |_, _| {}).unwrap();
        assert!(scan.unreadable.is_empty() && scan.need_newer_keys.is_empty());
        assert_eq!(scan.files.len(), 7);
        // Three titles under one game, sizes from the real files (never the CNMT's), and the file nothing names is said.
        let inventory = scan.inventory();
        assert_eq!(inventory.apps.len(), 1);
        let app = &inventory.apps[0];
        assert_eq!(app.application_id, "010000000000a000");
        let kinds: Vec<&str> = app.records.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, ["application", "patch", "add-on"]);
        let base: u64 = app.records[0].contents.iter().map(|c| c.size).sum();
        assert!(
            base > 5000,
            "the meta file and the program, real sizes: {base}"
        );
        assert_eq!(scan.unreferenced.len(), 1);
        assert!(scan.damaged_games().is_empty() && scan.parts_without_game().is_empty());
        // The card's own keys do not open another console's files: a different seed opens none, and that is said in words.
        let other = fake_keys("a0a1a2a3a4a5a6a7a8a9aaabacadaeaf");
        assert_eq!(open(&root, &other).err(), Some(Problem::SeedDoesNotOpen));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_part_a_games_own_list_names_that_is_not_on_the_card_is_found() {
        let (root, keys) = generated_card("missing-part");
        // The update's program file is gone from the card.
        let id = [2u8; 16];
        let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let file = registered_folder(&root)
            .join(sdstorage::registered_folder(&id))
            .join(format!("{hex}.nca"));
        std::fs::remove_file(file).unwrap();
        let access = open(&root, &keys).unwrap();
        let scan = scan(&access, &keys, &mut |_, _| {}).unwrap();
        let damaged = scan.damaged_games();
        assert_eq!(damaged.len(), 1);
        assert_eq!(damaged[&0x0100_0000_0000_a000].len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_inventory_groups_updates_and_extras_under_their_game_and_sizes_come_from_the_files() {
        let mut scan = Scan::default();
        for (id, bytes) in [("p1", 5000u64), ("c1", 700), ("p2", 300), ("d1", 90)] {
            scan.files.insert(id.to_string(), bytes);
        }
        scan.parts = vec![
            cnmt_part(
                0x0100_0000_0000_a000,
                0,
                0x80,
                0x0100_0000_0000_a000,
                &[
                    ("p1", 1, true),
                    ("c1", 3, true),
                    ("gone", 2, false),
                    ("delta", 6, false),
                ],
            ),
            cnmt_part(
                0x0100_0000_0000_a800,
                65536,
                0x81,
                0x0100_0000_0000_a000,
                &[("p2", 1, true)],
            ),
            cnmt_part(
                0x0100_0000_0000_b001,
                0,
                0x82,
                0x0100_0000_0000_a000,
                &[("d1", 2, true)],
            ),
        ];
        let inventory = scan.inventory();
        assert_eq!(inventory.apps.len(), 1);
        let app = &inventory.apps[0];
        assert_eq!(app.application_id, "010000000000a000");
        let kinds: Vec<&str> = app.records.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, ["application", "patch", "add-on"]);
        assert!(app.records.iter().all(|r| r.storage == "sd card"));
        // The size is the real size of the files that are there: the meta NCA, the program and the control (never 0 B when files exist).
        let base: u64 = app.records[0].contents.iter().map(|c| c.size).sum();
        assert_eq!(base, 16384 + 5000 + 700);
        assert!(!app.is_archived());
        // One content the CNMT lists is missing (a delta is optional and never counts).
        let damaged = scan.damaged_games();
        assert_eq!(damaged.len(), 1);
        assert_eq!(damaged[&0x0100_0000_0000_a000], ["gone"]);
        assert!(scan.parts_without_game().is_empty());
        // An update whose game is not on the card is found.
        scan.parts.remove(0);
        assert_eq!(scan.parts_without_game(), [0x0100_0000_0000_a000]);
    }
}
