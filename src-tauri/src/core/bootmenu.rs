// ./src-tauri/src/core/bootmenu.rs
//! The boot menu of a card: Hekate's entries read in plain words, and the plan for one change to them.
//! Operational Notes: the engine behind `boot_menu_status` and `boot_menu_plan` (docs/DESIGN_SD_CARE.md section 32). It reads
//! `bootloader/hekate_ipl.ini` and every `bootloader/ini/*.ini` through `bootini` (line-preserving: whatever this app does not own
//! stays byte for byte), names what each entry does (emuMMC with Atmosphere, SysNAND with Atmosphere, original firmware, a payload,
//! other), checks the files each entry points to and the card's emuMMC, and, for one change, returns the new text of the files that
//! change and nothing else, with the plain sentence, the warnings and the refusals. It writes nothing. The writing is the care writer's
//! (`carewrite`, through `core::api`): the plan's bytes become `Put` operations with the old file's hash as the identity check.
//! Rules: an emuMMC entry only on a card with a usable emuMMC and Atmosphere's package3; a SysNAND entry only with package3; the
//! original-firmware entry never starts by itself (it can burn fuses after an update); the last entry is never removed; a waiting
//! time of 0 (which hides the menu) is refused; the default keeps pointing at the same entry when entries move or go.
use super::bootini::{Ini, LineDiff, LineEndings, line_diff};
use super::carewrite::{self, Blob, CardIdentity};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAIN_INI: &str = "bootloader/hekate_ipl.ini";
pub const INI_DIR: &str = "bootloader/ini";
pub const RES_DIR: &str = "bootloader/res";
/// The item name the care writer shows for these files.
pub const ITEM_ID: &str = "boot_menu";
/// The longest wait Hekate honours (it resets a longer one to 3).
pub const MAX_WAIT: u32 = 20;
const NAME_MAX: usize = 40;
const CAPTION_MAX: usize = 100;

// ---------------------------------------------------------------------------------------------
// The card, as far as the boot menu cares

/// What the boot menu needs to know about the card besides its files (the care status computes these; nothing is rediscovered here).
#[derive(Debug, Clone, Serialize, Default)]
pub struct CardInfo {
    #[serde(skip)]
    pub root: PathBuf,
    /// `partition`, `files`, `config_only` or none.
    pub emummc: Option<String>,
    /// An emuMMC this app can use (found and whole).
    pub emummc_usable: bool,
    /// `enabled` in `emuMMC/emummc.ini`, when the file says.
    pub emummc_enabled: Option<bool>,
    /// Why an emuMMC that is there cannot be used.
    pub emummc_problem: Option<String>,
    /// `atmosphere/package3` is on the card.
    pub package3: bool,
    pub atmosphere: Option<String>,
}

impl CardInfo {
    /// The card's facts read from its folder alone (a file-based emuMMC is found; an emuMMC on its own partition cannot be seen from a
    /// folder, so the app passes what the care status knows instead). Used by tests and the generated-card labs.
    pub fn from_folder(root: &Path) -> Self {
        let emummc = super::cardfacts::read_emummc(Some(root), false);
        let atmosphere = super::cardfacts::read_atmosphere(root);
        Self {
            root: root.to_path_buf(),
            emummc: emummc.kind.map(str::to_string),
            emummc_usable: !emummc.can.is_empty(),
            emummc_enabled: emummc.enabled,
            emummc_problem: emummc.problem.map(str::to_string),
            package3: atmosphere.package3,
            atmosphere: atmosphere.version.map(|v| v.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Words: a finding in three parts

/// One finding in the three plain parts every message in the product has.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Note {
    pub code: String,
    /// `problem` (it will not work or cannot be done), `warning` (it works, take care) or `note` (good to know).
    pub severity: String,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
    /// The entry it is about, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
}

fn note(code: &str, severity: &str, what: String, safe: &str, todo: &str) -> Note {
    Note {
        code: code.to_string(),
        severity: severity.to_string(),
        what_happened: what,
        still_safe: safe.to_string(),
        what_to_do: todo.to_string(),
        entry: None,
    }
}

fn about(mut n: Note, id: &str) -> Note {
    n.entry = Some(id.to_string());
    n
}

fn refusal(code: &str, what: String, todo: &str) -> Note {
    note(
        code,
        "problem",
        what,
        "Nothing was changed on your card.",
        todo,
    )
}

pub const FUSE_WARNING: &str = "Starting the original firmware after an update you may want to roll back can burn fuses, and burnt fuses cannot be undone. Never make this the entry that starts by itself.";

// ---------------------------------------------------------------------------------------------
// Entry kinds

pub fn kind_of(block: &super::bootini::Block) -> &'static str {
    if block.get("payload").is_some() {
        "payload"
    } else if block.flag("stock") {
        "stock"
    } else if block.flag("emummcforce") {
        "emummc_cfw"
    } else if block.flag("emummc_force_disable")
        && (block.get("pkg3").is_some() || block.get("fss0").is_some() || block.flag("atmosphere"))
    {
        "sysnand_cfw"
    } else {
        "other"
    }
}

pub fn kind_words(kind: &str) -> &'static str {
    match kind {
        "emummc_cfw" => "emuMMC with custom firmware",
        "sysnand_cfw" => "SysNAND with custom firmware",
        "stock" => "Original firmware (stock)",
        "payload" => "Starts a program (payload)",
        _ => "Another way to start",
    }
}

fn kind_explain(kind: &str, block: &super::bootini::Block) -> String {
    match kind {
        "emummc_cfw" => "Starts the console from the copy of its firmware kept on this memory card (the emuMMC), with Atmosphere.".to_string(),
        "sysnand_cfw" => "Starts the console from its own built-in storage (SysNAND) with Atmosphere. Use it to update the console's own software.".to_string(),
        "stock" => "Starts the original firmware with no custom firmware. After an update you may want to roll back this can burn fuses.".to_string(),
        "payload" => format!("Runs the program {}.", block.get("payload").unwrap_or_default()),
        _ => "A start-up option this app keeps exactly as it is.".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Templates

/// One way to start the console that can be added.
#[derive(Debug, Clone, Serialize)]
pub struct TemplateInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub words: &'static str,
    /// Said before anything is added, always.
    pub warning: Option<&'static str>,
    pub can_be_default: bool,
    /// The lines the entry will have.
    pub keys: Vec<String>,
    pub available: bool,
    pub why_not: Option<Note>,
}

fn template_keys(id: &str) -> Vec<(String, String)> {
    let pairs: &[(&str, &str)] = match id {
        "emummc" => &[
            ("pkg3", "atmosphere/package3"),
            ("atmosphere", "1"),
            ("emummcforce", "1"),
        ],
        "sysnand" => &[
            ("pkg3", "atmosphere/package3"),
            ("atmosphere", "1"),
            ("emummc_force_disable", "1"),
        ],
        // README: stock needs emummc_force_disable=1 when an emuMMC is enabled, so the entry always carries it.
        "stock" => &[("stock", "1"), ("emummc_force_disable", "1")],
        _ => &[],
    };
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn template_defs() -> [(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
); 3] {
    [
        (
            "emummc",
            "CFW - emuMMC",
            "emummc_cfw",
            "Start the console from the emuMMC kept on this memory card, with Atmosphere. The everyday way to play and to try things safely.",
            None,
        ),
        (
            "sysnand",
            "CFW - SysNAND",
            "sysnand_cfw",
            "Start the console from its own built-in storage with Atmosphere. Choose this to update the console's own software.",
            None,
        ),
        (
            "stock",
            "Stock - original firmware",
            "stock",
            "Start the original firmware with nothing added.",
            Some(FUSE_WARNING),
        ),
    ]
}

fn templates(card: &CardInfo, hekate: bool) -> Vec<TemplateInfo> {
    template_defs()
        .into_iter()
        .map(|(id, name, kind, words, warning)| {
            let why_not = template_refusal(card, id, hekate);
            TemplateInfo {
                id,
                name,
                kind,
                words,
                warning,
                can_be_default: id != "stock",
                keys: template_keys(id)
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect(),
                available: why_not.is_none(),
                why_not,
            }
        })
        .collect()
}

fn no_hekate_refusal() -> Note {
    refusal(
        "no_hekate",
        "This card has no Hekate (its start-up menu), so there is no menu to change.".to_string(),
        "Put Hekate on the card first (Homebrew, then Make current), then come back here.",
    )
}

fn template_refusal(card: &CardInfo, id: &str, hekate: bool) -> Option<Note> {
    if !hekate {
        return Some(no_hekate_refusal());
    }
    if id == "emummc" && !card.emummc_usable {
        let why = match card.emummc_problem.as_deref() {
            Some(code) => format!(
                "This card has an emuMMC that cannot be used right now ({}).",
                code.replace('_', " ")
            ),
            None => "This card has no emuMMC (a copy of the console's firmware kept on the card)."
                .to_string(),
        };
        return Some(refusal(
            "no_emummc",
            why,
            "Set up an emuMMC first, or add the SysNAND entry to start the console's own storage instead.",
        ));
    }
    if (id == "emummc" || id == "sysnand") && !card.package3 {
        return Some(refusal(
            "no_package3",
            "Atmosphere is not on this card (atmosphere/package3 is missing), so custom firmware cannot start from it.".to_string(),
            "Put Atmosphere on the card first (Homebrew, then Make current), then add this entry.",
        ));
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Reading the files

/// One boot menu file as it is on the card.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub path: String,
    /// What is on the card now (None: the file is not there).
    pub blob: Option<Blob>,
    pub text: String,
    pub ini: Ini,
    pub readable: bool,
}

fn atoi(value: &str) -> u32 {
    let digits: String = value
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap_or(0)
}

fn read_one(root: &Path, rel: &str) -> Option<Loaded> {
    let path = match carewrite::resolve_existing(root, rel) {
        carewrite::Resolved::Path(p) => p,
        _ => rel.to_string(),
    };
    let full = root.join(&path);
    if !full.is_file() {
        return None;
    }
    let bytes = std::fs::read(&full).ok()?;
    let blob = Blob {
        sha256: carewrite::sha256_bytes(&bytes),
        size: bytes.len() as u64,
    };
    match String::from_utf8(bytes) {
        Ok(text) => Some(Loaded {
            path,
            blob: Some(blob),
            ini: Ini::parse(&text),
            text,
            readable: true,
        }),
        Err(_) => Some(Loaded {
            path,
            blob: Some(blob),
            text: String::new(),
            ini: Ini::default(),
            readable: false,
        }),
    }
}

/// The main file first (when there is one), then the files of the `ini` folder in the order Hekate lists them (by name).
pub fn load_files(root: &Path) -> Vec<Loaded> {
    let mut files = Vec::new();
    if let Some(main) = read_one(root, MAIN_INI) {
        files.push(main);
    }
    let dir = match carewrite::resolve_existing(root, INI_DIR) {
        carewrite::Resolved::Path(p) => p,
        _ => INI_DIR.to_string(),
    };
    if let Ok(entries) = std::fs::read_dir(root.join(&dir)) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.to_ascii_lowercase().ends_with(".ini"))
            .collect();
        names.sort();
        for name in names {
            if let Some(file) = read_one(root, &format!("{dir}/{name}")) {
                files.push(file);
            }
        }
    }
    files
}

fn is_main(file: &Loaded) -> bool {
    file.path.eq_ignore_ascii_case(MAIN_INI)
}

// ---------------------------------------------------------------------------------------------
// Entries

/// Where an entry is: the file and the block in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pos {
    file: usize,
    uid: u32,
}

fn entry_id(file: &Loaded, block: usize) -> String {
    let name = file.ini.blocks[block].name();
    let nth = file.ini.blocks[..block]
        .iter()
        .filter(|b| b.name() == name)
        .count();
    format!("{}#{nth}#{name}", file.path)
}

/// Finds an entry by its id in the loaded files.
fn find_entry(files: &[Loaded], id: &str) -> Option<(usize, usize)> {
    let (path, rest) = id.split_once('#')?;
    let (nth, name) = rest.split_once('#')?;
    let nth: usize = nth.parse().ok()?;
    let file = files.iter().position(|f| f.path == path)?;
    let mut seen = 0;
    for (i, b) in files[file].ini.blocks.iter().enumerate() {
        if !b.is_config() && b.name() == name {
            if seen == nth {
                return Some((file, i));
            }
            seen += 1;
        }
    }
    None
}

/// The entries in the order Hekate numbers them: the main file's, and the ini folder's (a separate list, files by name).
fn numbered(files: &[Loaded]) -> (Vec<Pos>, Vec<Pos>) {
    let (mut main, mut folder) = (Vec::new(), Vec::new());
    for (fi, file) in files.iter().enumerate() {
        if !file.readable {
            continue;
        }
        for &bi in &file.ini.entry_indexes() {
            let pos = Pos {
                file: fi,
                uid: file.ini.blocks[bi].uid,
            };
            if is_main(file) {
                main.push(pos);
            } else {
                folder.push(pos);
            }
        }
    }
    (main, folder)
}

fn main_settings(files: &[Loaded]) -> (u32, bool, Option<u32>) {
    let Some(main) = files.iter().find(|f| is_main(f) && f.readable) else {
        return (0, false, None);
    };
    let Some(ci) = main.ini.config_index() else {
        return (0, false, None);
    };
    let cfg = &main.ini.blocks[ci];
    (
        cfg.get("autoboot").map_or(0, |v| atoi(&v)),
        cfg.get("autoboot_list").is_some_and(|v| atoi(&v) != 0),
        cfg.get("bootwait").map(|v| atoi(&v)),
    )
}

fn default_pos(files: &[Loaded]) -> Option<Pos> {
    let (autoboot, list, _) = main_settings(files);
    if autoboot == 0 {
        return None;
    }
    let (main, folder) = numbered(files);
    let from = if list { folder } else { main };
    from.get(autoboot as usize - 1).copied()
}

fn block_of(files: &[Loaded], pos: Pos) -> Option<(usize, &super::bootini::Block)> {
    let file = files.get(pos.file)?;
    let i = file.ini.index_of(pos.uid)?;
    Some((i, &file.ini.blocks[i]))
}

/// The files an entry's keys point to, and whether each is on the card.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileCheck {
    /// `package3`, `payload`, `icon`, `logo`, `kip`, `secmon`, `warmboot` or `kernel`.
    pub role: &'static str,
    pub path: String,
    pub exists: bool,
}

fn clean_path(value: &str) -> String {
    let v = value.trim().replace('\\', "/");
    v.trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

fn exists_on_card(root: &Path, rel: &str) -> bool {
    if rel.is_empty() {
        return false;
    }
    let target = rel.strip_suffix("/*").unwrap_or(rel);
    if super::utils::safe_relative_path(target).is_err() {
        return false;
    }
    match carewrite::resolve_existing(root, target) {
        carewrite::Resolved::Path(p) => {
            let full = root.join(p);
            if rel.ends_with("/*") {
                full.is_dir()
            } else {
                full.is_file()
            }
        }
        _ => false,
    }
}

fn file_checks(root: &Path, block: &super::bootini::Block) -> Vec<FileCheck> {
    let keys: [(&str, &'static str); 8] = [
        ("pkg3", "package3"),
        ("fss0", "package3"),
        ("payload", "payload"),
        ("icon", "icon"),
        ("logopath", "logo"),
        ("kip1", "kip"),
        ("secmon", "secmon"),
        ("warmboot", "warmboot"),
    ];
    let mut out = Vec::new();
    for (key, role) in keys {
        for value in block.get_all(key) {
            let path = clean_path(&value);
            out.push(FileCheck {
                role,
                exists: exists_on_card(root, &path),
                path,
            });
        }
    }
    if let Some(value) = block.get("kernel") {
        let path = clean_path(&value);
        out.push(FileCheck {
            role: "kernel",
            exists: exists_on_card(root, &path),
            path,
        });
    }
    out
}

/// One boot entry, in plain words.
#[derive(Debug, Clone, Serialize)]
pub struct BootEntry {
    /// What the other commands take as `entry`.
    pub id: String,
    pub file: String,
    /// `main` (hekate_ipl.ini) or `ini_folder` (bootloader/ini).
    pub list: &'static str,
    /// The number Hekate gives it in its list (what `autoboot` counts), starting at 1.
    pub position: usize,
    pub name: String,
    pub caption: Option<String>,
    pub kind: &'static str,
    pub kind_words: &'static str,
    pub explain: String,
    pub is_default: bool,
    /// The icon the entry names and the card has (a path), else the picture named like the entry in `bootloader/res`.
    pub icon: Option<String>,
    pub files: Vec<FileCheck>,
    pub problems: Vec<Note>,
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub can_be_default: bool,
    pub can_remove: bool,
}

fn entry_problems(
    card: &CardInfo,
    name: &str,
    kind: &str,
    block: &super::bootini::Block,
    files: &[FileCheck],
    id: &str,
) -> Vec<Note> {
    let mut out = Vec::new();
    if kind == "emummc_cfw" {
        if !card.emummc_usable {
            out.push(about(
                note(
                    "emummc_missing",
                    "problem",
                    format!("\"{name}\" starts the emuMMC, but this card has no emuMMC this app can use."),
                    "Nothing is changed by looking; if you pick it on the console it will show an error and nothing starts.",
                    "Choose another entry, remove this one, or set up an emuMMC first.",
                ),
                id,
            ));
        } else if card.emummc_enabled == Some(false) {
            out.push(about(
                note(
                    "emummc_disabled",
                    "problem",
                    format!("\"{name}\" forces the emuMMC, but the card's emuMMC is switched off in emuMMC/emummc.ini."),
                    "Nothing is changed by looking; on the console Hekate will show an error for this entry.",
                    "Switch the emuMMC on again, or use the SysNAND entry.",
                ),
                id,
            ));
        }
    }
    if kind == "stock" {
        out.push(about(
            note(
                "stock_fuses",
                "warning",
                format!("\"{name}\" starts the original firmware."),
                FUSE_WARNING,
                "Use it only to look at the console as it is. Keep your custom firmware entry for everyday use.",
            ),
            id,
        ));
        if card.emummc_usable && !block.flag("emummc_force_disable") {
            out.push(about(
                note(
                    "stock_needs_disable",
                    "warning",
                    format!("\"{name}\" does not switch the emuMMC off, and Hekate needs that to start the original firmware when an emuMMC is on."),
                    "Nothing is changed by looking.",
                    "Add the line emummc_force_disable=1 to this entry, or remove the entry.",
                ),
                id,
            ));
        }
    }
    for f in files.iter().filter(|f| !f.exists) {
        let (severity, what, todo) = match f.role {
            "package3" => (
                "problem",
                format!("\"{name}\" needs {}, and it is not on the card.", f.path),
                "Put Atmosphere on the card (Homebrew, then Make current), or remove this entry.",
            ),
            "payload" => (
                "problem",
                format!("\"{name}\" runs {}, and it is not on the card.", f.path),
                "Put the program back on the card, or remove this entry.",
            ),
            "icon" => (
                "note",
                format!(
                    "The picture {} for \"{name}\" is not on the card; the menu shows a plain one.",
                    f.path
                ),
                "Pick another picture, or leave it.",
            ),
            "logo" => (
                "note",
                format!(
                    "The start-up picture {} for \"{name}\" is not on the card; the standard one is shown.",
                    f.path
                ),
                "Put the picture back, or leave it.",
            ),
            _ => (
                "warning",
                format!("\"{name}\" uses {}, and it is not on the card.", f.path),
                "Put the file back on the card, or remove this entry.",
            ),
        };
        let safe = if severity == "problem" {
            "Nothing is changed by looking; this entry will not start on the console until the file is back."
        } else {
            "Nothing is changed by looking."
        };
        out.push(about(
            note(&format!("{}_missing", f.role), severity, what, safe, todo),
            id,
        ));
    }
    out
}

fn icon_for(root: &Path, name: &str, block: &super::bootini::Block) -> Option<String> {
    if let Some(value) = block.get("icon") {
        let path = clean_path(&value);
        if exists_on_card(root, &path) {
            return Some(path);
        }
        return None;
    }
    let guess = format!("{RES_DIR}/{name}.bmp");
    exists_on_card(root, &guess).then_some(guess)
}

/// The card's own pictures for entries (`bootloader/res/*.bmp`).
pub fn icons_on_card(root: &Path) -> Vec<String> {
    let dir = match carewrite::resolve_existing(root, RES_DIR) {
        carewrite::Resolved::Path(p) => p,
        _ => RES_DIR.to_string(),
    };
    let mut names: Vec<String> = std::fs::read_dir(root.join(&dir))
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.to_ascii_lowercase().ends_with(".bmp"))
                .map(|n| format!("{dir}/{n}"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

// ---------------------------------------------------------------------------------------------
// The status

#[derive(Debug, Clone, Serialize)]
pub struct BootFileInfo {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    /// `crlf`, `lf`, `mixed` or `none`.
    pub line_endings: &'static str,
    pub readable: bool,
    pub entries: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct DefaultInfo {
    pub entry: String,
    pub name: String,
    pub position: usize,
    pub list: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct BootStatus {
    /// `ready`, `no_hekate`, `no_menu_file`, `no_entries` or `unreadable`.
    pub state: &'static str,
    /// One plain sentence about the menu.
    pub summary: String,
    /// For a card with no menu: the calm explanation (not an error).
    pub explain: Option<Note>,
    /// What the care status knows about the card that the menu depends on.
    pub facts: CardInfo,
    pub files: Vec<BootFileInfo>,
    pub entries: Vec<BootEntry>,
    pub default: Option<DefaultInfo>,
    /// The raw settings (`autoboot`, `autoboot_list`), for anyone who wants the numbers.
    pub autoboot: u32,
    pub autoboot_list: bool,
    /// How long Hekate waits for the volume-down button before it starts the default (3 when the file does not say).
    pub wait_seconds: u32,
    pub wait_is_set: bool,
    pub icons: Vec<String>,
    pub templates: Vec<TemplateInfo>,
    /// Findings about the menu as a whole (not about one entry).
    pub problems: Vec<Note>,
}

fn line_endings_word(e: LineEndings) -> &'static str {
    e.word()
}

fn entries_of(card: &CardInfo, files: &[Loaded]) -> Vec<BootEntry> {
    let root = card.root.as_path();
    let (main, folder) = numbered(files);
    let default = default_pos(files);
    let total = main.len() + folder.len();
    let mut out = Vec::new();
    for (list, positions) in [("main", &main), ("ini_folder", &folder)] {
        for (n, pos) in positions.iter().enumerate() {
            let Some((bi, block)) = block_of(files, *pos) else {
                continue;
            };
            let file = &files[pos.file];
            let name = block.name();
            let id = entry_id(file, bi);
            let kind = kind_of(block);
            let checks = file_checks(root, block);
            let problems = entry_problems(card, &name, kind, block, &checks, &id);
            let same_file: Vec<usize> = file.ini.entry_indexes();
            let at = same_file.iter().position(|&i| i == bi).unwrap_or(0);
            let blocking = problems.iter().any(|p| p.severity == "problem");
            out.push(BootEntry {
                id,
                file: file.path.clone(),
                list,
                position: n + 1,
                caption: block.caption(),
                kind,
                kind_words: kind_words(kind),
                explain: kind_explain(kind, block),
                is_default: default == Some(*pos),
                icon: icon_for(root, &name, block),
                files: checks,
                problems,
                can_move_up: at > 0,
                can_move_down: at + 1 < same_file.len(),
                can_be_default: kind != "stock" && !blocking,
                can_remove: total > 1,
                name,
            });
        }
    }
    out
}

/// Reads the card's boot menu. Read-only.
pub fn status(card: &CardInfo) -> BootStatus {
    let root = card.root.as_path();
    let files = load_files(root);
    status_of(card, &files)
}

fn calm(state: &'static str, what: &str, todo: &str) -> Note {
    note(
        state,
        "note",
        what.to_string(),
        "Nothing on this card is changed by looking.",
        todo,
    )
}

fn status_of(card: &CardInfo, files: &[Loaded]) -> BootStatus {
    let root = card.root.as_path();
    let hekate = root.join("bootloader").is_dir();
    let entries = entries_of(card, files);
    let (autoboot, list, wait) = main_settings(files);
    let default = entries.iter().find(|e| e.is_default).map(|e| DefaultInfo {
        entry: e.id.clone(),
        name: e.name.clone(),
        position: e.position,
        list: e.list,
    });
    let mut problems: Vec<Note> = Vec::new();
    for f in files.iter().filter(|f| !f.readable) {
        problems.push(note(
            "file_unreadable",
            "problem",
            format!("{} is not plain text this app can read, so its entries are not shown and it will not be changed.", f.path),
            "The file is exactly as it was.",
            "Open it in a text editor, or restore it from a backup.",
        ));
    }
    if autoboot > 0 && default.is_none() {
        problems.push(note(
            "default_missing",
            "warning",
            format!("The menu is set to start entry number {autoboot} by itself, and there is no such entry."),
            "Nothing is changed by looking; Hekate will just show its menu.",
            "Choose which entry should start by itself, or choose none.",
        ));
    }
    if let Some(d) = entries.iter().find(|e| e.is_default && e.kind == "stock") {
        problems.push(about(
            note(
                "stock_default",
                "problem",
                format!("\"{}\" (the original firmware) starts by itself.", d.name),
                FUSE_WARNING,
                "Choose another entry to start by itself, or none.",
            ),
            &d.id,
        ));
    }
    if wait == Some(0) {
        problems.push(note(
            "menu_hidden",
            "warning",
            "The waiting time is 0, so the menu never appears and you cannot choose an entry."
                .to_string(),
            "Nothing is changed by looking.",
            "Set the waiting time to 1 second or more.",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut said = std::collections::BTreeSet::new();
    for e in &entries {
        if !seen.insert(e.name.clone()) && said.insert(e.name.clone()) {
            problems.push(note(
                "name_twice",
                "note",
                format!("Two entries are called \"{}\".", e.name),
                "Both still work.",
                "Rename one so you can tell them apart.",
            ));
        }
    }
    let infos: Vec<BootFileInfo> = files
        .iter()
        .map(|f| BootFileInfo {
            path: f.path.clone(),
            bytes: f.blob.as_ref().map_or(0, |b| b.size),
            sha256: f
                .blob
                .as_ref()
                .map(|b| b.sha256.clone())
                .unwrap_or_default(),
            line_endings: line_endings_word(f.ini.line_endings()),
            readable: f.readable,
            entries: f.ini.entry_indexes().len(),
        })
        .collect();
    let (state, explain, summary) = if !hekate {
        let n = calm(
            "no_hekate",
            "This card has no Hekate, the program that shows the start-up menu, so there are no boot entries to look at.",
            "To start your console from this card with a menu, put Hekate on it first (Homebrew, then Make current).",
        );
        (
            "no_hekate",
            Some(n),
            "This card has no start-up menu (Hekate) yet.".to_string(),
        )
    } else if files.iter().any(|f| !f.readable) && entries.is_empty() {
        (
            "unreadable",
            None,
            "The start-up menu file cannot be read as text.".to_string(),
        )
    } else if !files.iter().any(is_main) && entries.is_empty() {
        let n = calm(
            "no_menu_file",
            "Hekate is on this card, but its menu file (bootloader/hekate_ipl.ini) is not, so it shows only what it makes up by itself.",
            "Add a way to start your console below; this app will make the menu file for you.",
        );
        (
            "no_menu_file",
            Some(n),
            "Hekate is here, but its menu file is missing.".to_string(),
        )
    } else if entries.is_empty() {
        let n = calm(
            "no_entries",
            "The menu file has no entries, so there is nothing to start from the menu.",
            "Add a way to start your console below.",
        );
        (
            "no_entries",
            Some(n),
            "The start-up menu has no entries.".to_string(),
        )
    } else {
        let blocked = entries
            .iter()
            .filter(|e| e.problems.iter().any(|p| p.severity == "problem"))
            .count();
        let word = if entries.len() == 1 {
            "way".to_string()
        } else {
            "ways".to_string()
        };
        let mut s = format!(
            "Your start-up menu has {} {word} to start the console",
            entries.len()
        );
        s.push_str(&match &default {
            Some(d) => format!(
                "; \"{}\" starts by itself after {} seconds.",
                d.name,
                wait.unwrap_or(3)
            ),
            None => "; none starts by itself, so the menu waits for you.".to_string(),
        });
        if blocked > 0 {
            s.push_str(&format!(" {blocked} of them need a look."));
        }
        ("ready", None, s)
    };
    BootStatus {
        state,
        summary,
        explain,
        facts: CardInfo {
            root: PathBuf::new(),
            ..card.clone()
        },
        files: infos,
        entries,
        default,
        autoboot,
        autoboot_list: list,
        wait_seconds: wait.unwrap_or(3),
        wait_is_set: wait.is_some(),
        icons: icons_on_card(root),
        templates: templates(card, hekate),
        problems,
    }
}

// ---------------------------------------------------------------------------------------------
// Changes and the plan

/// One change to the boot menu (one per plan).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BootChange {
    /// Add a way to start the console from a template (`emummc`, `sysnand` or `stock`).
    Add {
        template: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        caption: Option<String>,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        make_default: bool,
    },
    Rename {
        entry: String,
        name: String,
    },
    /// The caption (the label above an entry); none removes it.
    Caption {
        entry: String,
        #[serde(default)]
        caption: Option<String>,
    },
    MoveUp {
        entry: String,
    },
    MoveDown {
        entry: String,
    },
    SetDefault {
        entry: String,
    },
    ClearDefault,
    Wait {
        seconds: u32,
    },
    /// A picture from `bootloader/res`; none removes the icon line.
    Icon {
        entry: String,
        #[serde(default)]
        icon: Option<String>,
    },
    Remove {
        entry: String,
    },
}

/// What a plan says one file will become.
#[derive(Debug, Clone, Serialize)]
pub struct FileEdit {
    pub path: String,
    /// The file as it is now (None: it will be made).
    pub old: Option<Blob>,
    pub new: Blob,
    /// How the lines differ: how many stay byte for byte, how many go, how many are new.
    pub lines: LineDiff,
    #[serde(skip)]
    pub old_text: String,
    #[serde(skip)]
    pub new_text: String,
}

/// One line of "what will change", in plain words.
#[derive(Debug, Clone, Serialize)]
pub struct ChangeLine {
    /// `add`, `rename`, `caption`, `move`, `default`, `wait`, `icon` or `remove`.
    pub kind: &'static str,
    pub text: String,
}

/// A row of the menu as it will be after the change.
#[derive(Debug, Clone, Serialize)]
pub struct EntryAfter {
    pub position: usize,
    pub name: String,
    pub kind_words: &'static str,
    pub is_default: bool,
}

/// The plan of one change: everything it would do, and nothing written.
#[derive(Debug, Clone, Serialize)]
pub struct PlanCore {
    /// One plain sentence: what pressing the button will do.
    pub sentence: String,
    pub changes: Vec<ChangeLine>,
    pub files: Vec<FileEdit>,
    pub entries_after: Vec<EntryAfter>,
    pub warnings: Vec<Note>,
    /// Anything here means the change cannot be made, and says why in three parts.
    pub refusals: Vec<Note>,
    /// The change would leave the files as they are.
    pub nothing_to_do: bool,
    /// Everything the change leaves alone, in one line.
    pub kept: String,
}

impl PlanCore {
    pub fn executable(&self) -> bool {
        self.refusals.is_empty() && !self.files.is_empty()
    }
}

fn valid_text(text: &str, max: usize, what: &str, bracket_free: bool) -> Result<String, Box<Note>> {
    let t = text.trim();
    if t.is_empty() {
        return Err(Box::new(refusal(
            "name_empty",
            format!("The {what} is empty."),
            "Type a few words.",
        )));
    }
    if t.chars().count() > max {
        return Err(Box::new(refusal(
            "name_long",
            format!("The {what} is longer than {max} characters."),
            "Use fewer words.",
        )));
    }
    if t.chars().any(char::is_control)
        || (bracket_free && t.chars().any(|c| matches!(c, '[' | ']' | '{' | '}')))
    {
        return Err(Box::new(refusal(
            "name_chars",
            format!("The {what} has a character the menu file cannot hold."),
            "Use letters, numbers, spaces and simple punctuation (no square or curly brackets).",
        )));
    }
    Ok(t.to_string())
}

fn clean_icon(root: &Path, icon: &str) -> Result<String, Box<Note>> {
    let path = clean_path(icon);
    let lower = path.to_ascii_lowercase();
    if !lower.starts_with(&format!("{RES_DIR}/"))
        || !lower.ends_with(".bmp")
        || !exists_on_card(root, &path)
    {
        return Err(Box::new(refusal(
            "icon_missing",
            format!("{icon} is not one of the pictures in the card's bootloader/res folder."),
            "Pick one of the pictures the card has.",
        )));
    }
    Ok(path)
}

fn no_entry(id: &str) -> Note {
    refusal(
        "no_such_entry",
        format!("There is no entry called {id:?} in the menu any more."),
        "Look at the menu again and pick an entry from the list.",
    )
}

fn all_names(files: &[Loaded]) -> Vec<String> {
    files
        .iter()
        .filter(|f| f.readable)
        .flat_map(|f| {
            f.ini
                .entry_indexes()
                .into_iter()
                .map(|i| f.ini.blocks[i].name())
        })
        .collect()
}

fn unreadable_refusal(files: &[Loaded]) -> Option<Note> {
    files.iter().find(|f| !f.readable).map(|f| {
        refusal(
            "file_unreadable",
            format!("{} is not plain text this app can read.", f.path),
            "Open it in a text editor or restore it from a backup; this app will not change a file it cannot read.",
        )
    })
}

/// Writes `autoboot` (and `autoboot_list`) so the entry at `pos` is the default (none: 0). Only a value that differs is written.
fn set_default_to(files: &mut [Loaded], main: usize, pos: Option<Pos>) -> bool {
    let (main_list, folder_list) = numbered(files);
    let (target, list) = match pos {
        None => (0u32, None),
        Some(p) => {
            if let Some(n) = main_list.iter().position(|x| *x == p) {
                ((n + 1) as u32, Some(false))
            } else if let Some(n) = folder_list.iter().position(|x| *x == p) {
                ((n + 1) as u32, Some(true))
            } else {
                return false;
            }
        }
    };
    let ini = &mut files[main].ini;
    let ci = ini.ensure_config();
    let cur = ini.blocks[ci].get("autoboot").map_or(0, |v| atoi(&v));
    let cur_list = ini.blocks[ci]
        .get("autoboot_list")
        .is_some_and(|v| atoi(&v) != 0);
    if cur != target {
        ini.set_pair(ci, "autoboot", &target.to_string());
    }
    if let Some(wanted) = list
        && cur_list != wanted
    {
        ini.set_pair(ci, "autoboot_list", if wanted { "1" } else { "0" });
    }
    true
}

fn files_after(files: &[Loaded]) -> Vec<FileEdit> {
    files
        .iter()
        .filter(|f| f.readable)
        .filter_map(|f| {
            let new_text = f.ini.to_text();
            if f.blob.is_some() && new_text == f.text {
                return None;
            }
            if f.blob.is_none() && new_text.is_empty() {
                return None;
            }
            Some(FileEdit {
                path: f.path.clone(),
                old: f.blob.clone(),
                new: Blob {
                    sha256: carewrite::sha256_bytes(new_text.as_bytes()),
                    size: new_text.len() as u64,
                },
                lines: line_diff(&f.text, &new_text),
                old_text: f.text.clone(),
                new_text,
            })
        })
        .collect()
}

fn unique_name(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|n| n == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|c| !taken.iter().any(|n| n == c))
        .unwrap_or_else(|| base.to_string())
}

/// Plans one change. Reads the card's files and facts; writes nothing. A change that cannot be made comes back with its refusals (and
/// no files), so the person can read why.
pub fn plan_change(card: &CardInfo, change: &BootChange) -> PlanCore {
    let root = card.root.as_path();
    let hekate = root.join("bootloader").is_dir();
    let mut files = load_files(root);
    let mut plan = PlanCore {
        sentence: String::new(),
        changes: Vec::new(),
        files: Vec::new(),
        entries_after: Vec::new(),
        warnings: Vec::new(),
        refusals: Vec::new(),
        nothing_to_do: false,
        kept: String::new(),
    };
    let fail = |plan: &mut PlanCore, n: Note| {
        plan.refusals.push(n);
    };
    if let Some(n) = unreadable_refusal(&files) {
        fail(&mut plan, n);
        return plan;
    }
    if !hekate {
        fail(&mut plan, no_hekate_refusal());
        return plan;
    }
    let main_idx = files.iter().position(is_main);
    let default_before = default_pos(&files);
    let mut default_now = default_before;
    let mut removed_default = false;
    let mut changes: Vec<ChangeLine> = Vec::new();
    let mut sentence = String::new();

    match change {
        BootChange::Add {
            template,
            name,
            caption,
            icon,
            make_default,
        } => {
            let Some(def) = template_defs().into_iter().find(|d| d.0 == template) else {
                fail(
                    &mut plan,
                    refusal(
                        "bad_template",
                        format!(
                            "{template:?} is not one of the ways to start the console this app knows."
                        ),
                        "Use emummc, sysnand or stock.",
                    ),
                );
                return plan;
            };
            if let Some(n) = template_refusal(card, def.0, true) {
                fail(&mut plan, n);
                return plan;
            }
            if def.0 == "stock" && *make_default {
                fail(
                    &mut plan,
                    refusal(
                        "stock_not_default",
                        "The original firmware entry can never be the one that starts by itself."
                            .into(),
                        "Add it without the default, or make a custom firmware entry the default.",
                    ),
                );
                return plan;
            }
            let taken = all_names(&files);
            let wanted = match name {
                Some(n) => match valid_text(n, NAME_MAX, "name", true) {
                    Ok(v) => v,
                    Err(e) => {
                        fail(&mut plan, *e);
                        return plan;
                    }
                },
                None => unique_name(def.1, &taken),
            };
            if wanted == "config" || taken.contains(&wanted) {
                fail(
                    &mut plan,
                    refusal(
                        "name_taken",
                        format!("There is already an entry called \"{wanted}\"."),
                        "Pick a different name.",
                    ),
                );
                return plan;
            }
            let caption = match caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                Some(c) => match valid_text(c, CAPTION_MAX, "note", false) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        fail(&mut plan, *e);
                        return plan;
                    }
                },
                None => None,
            };
            let mut keys = template_keys(def.0);
            if let Some(i) = icon.as_deref().filter(|i| !i.trim().is_empty()) {
                match clean_icon(root, i) {
                    Ok(p) => keys.push(("icon".to_string(), p)),
                    Err(e) => {
                        fail(&mut plan, *e);
                        return plan;
                    }
                }
            }
            let mi = match main_idx {
                Some(i) => i,
                None => {
                    // Hekate is here and its menu file is not: make one with Hekate's own usual settings.
                    files.insert(
                        0,
                        Loaded {
                            path: match carewrite::resolve_existing(root, MAIN_INI) {
                                carewrite::Resolved::Path(p) => p,
                                _ => MAIN_INI.to_string(),
                            },
                            blob: None,
                            text: String::new(),
                            ini: Ini::parse("[config]\r\nautoboot=0\r\nautoboot_list=0\r\nbootwait=3\r\nbacklight=100\r\n"),
                            readable: true,
                        },
                    );
                    changes.push(ChangeLine {
                        kind: "add",
                        text: format!("Make the menu file {MAIN_INI} with Hekate's usual settings"),
                    });
                    0
                }
            };
            if !*make_default && main_settings(&files).0 > 0 && default_before.is_none() {
                plan.warnings.push(note(
                    "default_was_missing",
                    "warning",
                    "The menu is set to start an entry number that did not exist, so the new entry may take that place.".to_string(),
                    "Undo puts the file back exactly.",
                    "After this, check which entry starts by itself and change it if it is not the one you want.",
                ));
            }
            let uid = files[mi]
                .ini
                .append_entry(&wanted, caption.as_deref(), &keys);
            changes.push(ChangeLine {
                kind: "add",
                text: format!(
                    "Add \"{wanted}\" at the end of the menu: {}",
                    def.3.split('.').next().unwrap_or(def.3)
                ),
            });
            sentence = format!("Add \"{wanted}\" to your start-up menu.");
            if let Some(w) = def.4 {
                plan.warnings.push(note("stock_fuses", "warning", "The original firmware entry can burn fuses.".to_string(), w, "Do not make it the entry that starts by itself, and use it only when you know you need it."));
            }
            if *make_default && set_default_to(&mut files, mi, Some(Pos { file: mi, uid })) {
                changes.push(ChangeLine {
                    kind: "default",
                    text: format!("\"{wanted}\" will start by itself"),
                });
                default_now = Some(Pos { file: mi, uid });
                sentence.push_str(" It will start by itself.");
            }
        }
        BootChange::Rename { entry, name } => {
            let Some((fi, bi)) = find_entry(&files, entry) else {
                fail(&mut plan, no_entry(entry));
                return plan;
            };
            let wanted = match valid_text(name, NAME_MAX, "name", true) {
                Ok(v) => v,
                Err(e) => {
                    fail(&mut plan, *e);
                    return plan;
                }
            };
            let old = files[fi].ini.blocks[bi].name();
            if wanted == old {
                plan.nothing_to_do = true;
            } else if wanted == "config" || all_names(&files).contains(&wanted) {
                fail(
                    &mut plan,
                    refusal(
                        "name_taken",
                        format!("There is already an entry called \"{wanted}\"."),
                        "Pick a different name.",
                    ),
                );
                return plan;
            } else {
                files[fi].ini.rename(bi, &wanted);
                changes.push(ChangeLine {
                    kind: "rename",
                    text: format!("Rename \"{old}\" to \"{wanted}\""),
                });
                sentence = format!("Rename \"{old}\" to \"{wanted}\".");
            }
        }
        BootChange::Caption { entry, caption } => {
            let Some((fi, bi)) = find_entry(&files, entry) else {
                fail(&mut plan, no_entry(entry));
                return plan;
            };
            let name = files[fi].ini.blocks[bi].name();
            let wanted = match caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                Some(c) => match valid_text(c, CAPTION_MAX, "note", false) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        fail(&mut plan, *e);
                        return plan;
                    }
                },
                None => None,
            };
            if files[fi].ini.set_caption(bi, wanted.as_deref()) {
                match &wanted {
                    Some(c) => {
                        changes.push(ChangeLine {
                            kind: "caption",
                            text: format!("Show \"{c}\" above \"{name}\""),
                        });
                        sentence = format!("Change the note shown above \"{name}\".");
                    }
                    None => {
                        changes.push(ChangeLine {
                            kind: "caption",
                            text: format!("Remove the note above \"{name}\""),
                        });
                        sentence = format!("Remove the note shown above \"{name}\".");
                    }
                }
            } else {
                plan.nothing_to_do = true;
            }
        }
        BootChange::MoveUp { entry } | BootChange::MoveDown { entry } => {
            let up = matches!(change, BootChange::MoveUp { .. });
            let Some((fi, bi)) = find_entry(&files, entry) else {
                fail(&mut plan, no_entry(entry));
                return plan;
            };
            let name = files[fi].ini.blocks[bi].name();
            if files[fi].ini.move_entry(bi, up) {
                let word = if up { "up" } else { "down" };
                changes.push(ChangeLine {
                    kind: "move",
                    text: format!("Move \"{name}\" one place {word}"),
                });
                sentence = format!("Move \"{name}\" one place {word} in your menu.");
            } else {
                fail(
                    &mut plan,
                    refusal(
                        if up { "already_first" } else { "already_last" },
                        format!(
                            "\"{name}\" is already {} in its list.",
                            if up { "first" } else { "last" }
                        ),
                        "Pick another entry to move.",
                    ),
                );
                return plan;
            }
        }
        BootChange::SetDefault { entry } => {
            let Some((fi, bi)) = find_entry(&files, entry) else {
                fail(&mut plan, no_entry(entry));
                return plan;
            };
            let block = &files[fi].ini.blocks[bi];
            let (name, kind, uid) = (block.name(), kind_of(block), block.uid);
            if kind == "stock" {
                fail(
                    &mut plan,
                    refusal(
                        "stock_not_default",
                        format!(
                            "\"{name}\" is the original firmware entry, and it can never be the one that starts by itself."
                        ),
                        "Pick a custom firmware entry to start by itself.",
                    ),
                );
                return plan;
            }
            let id = entry_id(&files[fi], bi);
            let current = entries_of(card, &files).into_iter().find(|e| e.id == id);
            if let Some(e) = &current {
                if let Some(p) = e.problems.iter().find(|p| p.severity == "problem") {
                    fail(
                        &mut plan,
                        refusal(
                            "entry_not_ready",
                            format!("\"{name}\" cannot start right now: {}", p.what_happened),
                            "Fix that first, or pick another entry.",
                        ),
                    );
                    return plan;
                }
                if e.is_default {
                    plan.nothing_to_do = true;
                }
            }
            let Some(mi) = main_idx else {
                fail(&mut plan, refusal("no_menu_file", "The menu file (hekate_ipl.ini) is missing, so there is nowhere to say which entry starts by itself.".into(), "Add an entry first; that makes the menu file."));
                return plan;
            };
            if !plan.nothing_to_do {
                set_default_to(&mut files, mi, Some(Pos { file: fi, uid }));
                default_now = Some(Pos { file: fi, uid });
                changes.push(ChangeLine {
                    kind: "default",
                    text: format!("\"{name}\" will start by itself"),
                });
                sentence = format!("Make \"{name}\" start by itself.");
            }
        }
        BootChange::ClearDefault => {
            let Some(mi) = main_idx else {
                plan.nothing_to_do = true;
                return finish(
                    card,
                    files,
                    plan,
                    changes,
                    sentence,
                    default_now,
                    removed_default,
                );
            };
            if default_before.is_none() {
                plan.nothing_to_do = true;
            } else {
                set_default_to(&mut files, mi, None);
                default_now = None;
                changes.push(ChangeLine {
                    kind: "default",
                    text: "No entry will start by itself; the menu waits for you".to_string(),
                });
                sentence = "Stop any entry starting by itself.".to_string();
            }
        }
        BootChange::Wait { seconds } => {
            if *seconds == 0 || *seconds > MAX_WAIT {
                fail(
                    &mut plan,
                    refusal(
                        "bad_wait",
                        if *seconds == 0 {
                            "A waiting time of 0 would hide the menu, and then you could never choose an entry.".to_string()
                        } else {
                            format!(
                                "{seconds} seconds is longer than the menu allows ({MAX_WAIT} at most)."
                            )
                        },
                        "Pick a number from 1 to 20.",
                    ),
                );
                return plan;
            }
            let Some(mi) = main_idx else {
                fail(&mut plan, refusal("no_menu_file", "The menu file (hekate_ipl.ini) is missing, so there is nowhere to keep the waiting time.".into(), "Add an entry first; that makes the menu file."));
                return plan;
            };
            let ini = &mut files[mi].ini;
            let ci = ini.ensure_config();
            let now = ini.blocks[ci].get("bootwait").map(|v| atoi(&v));
            if now == Some(*seconds) {
                plan.nothing_to_do = true;
            } else {
                ini.set_pair(ci, "bootwait", &seconds.to_string());
                let was = now.unwrap_or(3);
                changes.push(ChangeLine {
                    kind: "wait",
                    text: format!(
                        "The menu waits {seconds} second{} for you (it waited {was})",
                        if *seconds == 1 { "" } else { "s" }
                    ),
                });
                sentence = format!(
                    "Make the menu wait {seconds} second{} before it starts the default.",
                    if *seconds == 1 { "" } else { "s" }
                );
            }
        }
        BootChange::Icon { entry, icon } => {
            let Some((fi, bi)) = find_entry(&files, entry) else {
                fail(&mut plan, no_entry(entry));
                return plan;
            };
            let name = files[fi].ini.blocks[bi].name();
            match icon.as_deref().map(str::trim).filter(|i| !i.is_empty()) {
                Some(i) => {
                    let path = match clean_icon(root, i) {
                        Ok(p) => p,
                        Err(e) => {
                            fail(&mut plan, *e);
                            return plan;
                        }
                    };
                    if files[fi].ini.set_pair(bi, "icon", &path) {
                        changes.push(ChangeLine {
                            kind: "icon",
                            text: format!("\"{name}\" will show the picture {path}"),
                        });
                        sentence = format!("Change the picture of \"{name}\".");
                    } else {
                        plan.nothing_to_do = true;
                    }
                }
                None => {
                    if files[fi].ini.remove_pair(bi, "icon") > 0 {
                        changes.push(ChangeLine {
                            kind: "icon",
                            text: format!("\"{name}\" will show the plain picture"),
                        });
                        sentence = format!("Remove the picture of \"{name}\".");
                    } else {
                        plan.nothing_to_do = true;
                    }
                }
            }
        }
        BootChange::Remove { entry } => {
            let Some((fi, bi)) = find_entry(&files, entry) else {
                fail(&mut plan, no_entry(entry));
                return plan;
            };
            let total: usize = files
                .iter()
                .filter(|f| f.readable)
                .map(|f| f.ini.entry_indexes().len())
                .sum();
            let name = files[fi].ini.blocks[bi].name();
            if total <= 1 {
                fail(
                    &mut plan,
                    refusal(
                        "last_entry",
                        format!(
                            "\"{name}\" is the only entry in the menu, and a menu with nothing in it cannot start the console."
                        ),
                        "Add another way to start the console first, then remove this one.",
                    ),
                );
                return plan;
            }
            let uid = files[fi].ini.blocks[bi].uid;
            if default_before == Some(Pos { file: fi, uid }) {
                removed_default = true;
                default_now = None;
            }
            files[fi].ini.remove_block(bi);
            changes.push(ChangeLine {
                kind: "remove",
                text: format!("Remove \"{name}\" from the menu (its lines go with it)"),
            });
            sentence = format!("Remove \"{name}\" from your start-up menu.");
            if removed_default {
                plan.warnings.push(note(
                    "default_removed",
                    "warning",
                    format!("\"{name}\" was the entry that starts by itself."),
                    "Undo puts the entry and the setting back exactly.",
                    "After this, no entry starts by itself and the menu waits for you; pick a new one if you want.",
                ));
            }
        }
    }
    finish(
        card,
        files,
        plan,
        changes,
        sentence,
        default_now,
        removed_default,
    )
}

/// Keeps the default pointing at the same entry after the change, builds the files and the picture of the menu afterwards.
fn finish(
    card: &CardInfo,
    mut files: Vec<Loaded>,
    mut plan: PlanCore,
    changes: Vec<ChangeLine>,
    sentence: String,
    default_now: Option<Pos>,
    removed_default: bool,
) -> PlanCore {
    if !plan.nothing_to_do && plan.refusals.is_empty() {
        let main = files.iter().position(is_main);
        let (before_autoboot, ..) = main_settings(&files);
        // The numbers shift when entries move, go or arrive before the default: write them again for the entry that was the default.
        if let Some(mi) = main {
            if removed_default {
                set_default_to(&mut files, mi, None);
            } else if let Some(pos) = default_now
                && before_autoboot > 0
            {
                set_default_to(&mut files, mi, Some(pos));
            }
        }
    }
    plan.files = files_after(&files);
    if !plan.nothing_to_do && plan.refusals.is_empty() && plan.files.is_empty() {
        plan.nothing_to_do = true;
    }
    plan.changes = changes;
    plan.sentence = if plan.nothing_to_do {
        "Nothing to change: the menu already is that way.".to_string()
    } else {
        sentence
    };
    let after = entries_of(card, &files);
    plan.entries_after = after
        .iter()
        .map(|e| EntryAfter {
            position: e.position,
            name: e.name.clone(),
            kind_words: e.kind_words,
            is_default: e.is_default,
        })
        .collect();
    if plan.refusals.is_empty() && !plan.nothing_to_do {
        let kept: usize = plan.files.iter().map(|f| f.lines.kept).sum();
        let total: usize = plan
            .files
            .iter()
            .map(|f| f.lines.kept + f.lines.removed)
            .sum();
        plan.kept = if total > 0 {
            format!(
                "Everything else stays exactly as it is: {kept} of the {total} lines already in the file{} are not touched, including your other entries, settings and comments.",
                if plan.files.len() == 1 { "" } else { "s" }
            )
        } else {
            "The file is new; nothing that was there is touched.".to_string()
        };
    }
    plan
}

// ---------------------------------------------------------------------------------------------
// The plan's identity

/// The hash that is the confirmation: the card, the change and the exact bytes of every file before and after.
pub fn plan_hash(card: &CardIdentity, change: &BootChange, files: &[FileEdit]) -> String {
    let canonical = serde_json::json!({
        "card": card,
        "change": change,
        "files": files.iter().map(|f| serde_json::json!({
            "path": f.path,
            "old": f.old.as_ref().map(|b| b.sha256.clone()),
            "new": f.new.sha256,
        })).collect::<Vec<_>>(),
    });
    let sha = carewrite::sha256_bytes(canonical.to_string().as_bytes());
    format!("boot-{}", &sha[..24])
}

/// One file of a saved plan: the bytes before and after (they are small), so a run that was stopped can be finished from the plan itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedFile {
    pub path: String,
    pub old: Option<Blob>,
    pub old_text: String,
    pub new_text: String,
}

impl SavedFile {
    pub fn of(edit: &FileEdit) -> Self {
        Self {
            path: edit.path.clone(),
            old: edit.old.clone(),
            old_text: edit.old_text.clone(),
            new_text: edit.new_text.clone(),
        }
    }

    pub fn edit(&self) -> FileEdit {
        FileEdit {
            path: self.path.clone(),
            old: self.old.clone(),
            new: Blob {
                sha256: carewrite::sha256_bytes(self.new_text.as_bytes()),
                size: self.new_text.len() as u64,
            },
            lines: line_diff(&self.old_text, &self.new_text),
            old_text: self.old_text.clone(),
            new_text: self.new_text.clone(),
        }
    }
}

/// What was kept on this computer between the plan and the apply: the change (to plan it again and compare, which proves the card is
/// as it was) and the files (to finish a stopped run).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedBootPlan {
    pub version: u32,
    pub plan_hash: String,
    pub card: CardIdentity,
    pub change: BootChange,
    pub created_at: String,
    pub files: Vec<SavedFile>,
}

impl SavedBootPlan {
    pub fn path(plans_root: &Path, hash: &str) -> PathBuf {
        plans_root.join(format!("{hash}.json"))
    }

    pub fn save(&self, plans_root: &Path) -> Result<(), String> {
        std::fs::create_dir_all(plans_root)
            .map_err(|e| format!("the plan could not be saved: {e}"))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        super::utils::atomic_write(&Self::path(plans_root, &self.plan_hash), text.as_bytes())
            .map_err(|e| format!("the plan could not be saved: {e}"))
    }

    pub fn load(plans_root: &Path, hash: &str) -> Result<Self, String> {
        if !hash.starts_with("boot-") || hash.contains(['/', '\\', '.']) {
            return Err("that is not the hash of a boot menu plan".to_string());
        }
        let text = std::fs::read_to_string(Self::path(plans_root, hash)).map_err(|_| {
            "there is no saved boot menu plan with that hash on this computer".to_string()
        })?;
        serde_json::from_str(&text).map_err(|e| format!("the saved plan is not readable: {e}"))
    }
}

/// Whether the files on the card now are what a plan wrote: each file's hash, and whether the lines the plan did not mean to change are
/// still byte for byte what they were.
#[derive(Debug, Clone, Serialize)]
pub struct BootVerify {
    pub ok: bool,
    pub files: Vec<VerifiedFile>,
    pub lines_kept: usize,
    pub lines_changed: usize,
    /// Every line the plan left alone is exactly as it was.
    pub unknown_content_preserved: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifiedFile {
    pub path: String,
    pub expected_sha256: String,
    pub found_sha256: Option<String>,
    pub same: bool,
}

pub fn verify_files(root: &Path, files: &[FileEdit]) -> BootVerify {
    let mut out = Vec::new();
    let (mut kept, mut changed) = (0, 0);
    let mut preserved = true;
    for f in files {
        let found = std::fs::read(root.join(&f.path)).ok();
        let found_sha = found.as_ref().map(|b| carewrite::sha256_bytes(b));
        let same = found_sha.as_deref() == Some(f.new.sha256.as_str());
        if let Some(bytes) = &found {
            let on_card = String::from_utf8_lossy(bytes);
            let d = line_diff(&f.old_text, &on_card);
            kept += d.kept;
            changed += d.removed + d.added;
            if d != f.lines {
                preserved = false;
            }
        } else {
            preserved = false;
        }
        out.push(VerifiedFile {
            path: f.path.clone(),
            expected_sha256: f.new.sha256.clone(),
            found_sha256: found_sha,
            same,
        });
    }
    BootVerify {
        ok: out.iter().all(|f| f.same),
        files: out,
        lines_kept: kept,
        lines_changed: changed,
        unknown_content_preserved: preserved,
    }
}

/// Makes the staging folder for a plan's files (on this computer) and returns its sealed manifest: one `Put` per file, with the old file's
/// hash as the identity check the writer makes before it writes.
pub fn build_stage(
    stage: &carewrite::StageDir,
    card: &CardIdentity,
    plan_hash: &str,
    files: &[FileEdit],
    now: &str,
) -> Result<carewrite::StageManifest, String> {
    stage.reset()?;
    let mut ops = Vec::new();
    for f in files {
        stage.write_file(&f.path, f.new_text.as_bytes())?;
        ops.push(carewrite::Op::Put {
            path: f.path.clone(),
            item: ITEM_ID.to_string(),
            stage_file: f.path.clone(),
            new: f.new.clone(),
            old: f.old.clone(),
            mode: "U".to_string(),
        });
    }
    let manifest = carewrite::StageManifest {
        version: 1,
        plan_hash: plan_hash.to_string(),
        card: card.clone(),
        created_at: now.to_string(),
        ops,
        bytes_new: 0,
        bytes_needed: 0,
        notes: vec!["A change to the boot menu (Hekate's menu files).".to_string()],
        steps: vec![
            serde_json::json!({"id": ITEM_ID, "name": "the boot menu", "kind": "boot_menu"}),
        ],
        stage_hash: String::new(),
    }
    .seal();
    stage.save_manifest(&manifest)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A card folder in the temporary folder, removed when it goes out of scope.
    struct Card {
        root: PathBuf,
    }

    impl Card {
        fn new(files: &[(&str, &[u8])]) -> Self {
            let root = std::env::temp_dir().join(format!(
                "switch-sd-mgr-bootmenu-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let card = Self { root };
            for (path, bytes) in files {
                card.put(path, bytes);
            }
            card
        }

        fn put(&self, path: &str, bytes: &[u8]) {
            let full = self.root.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, bytes).unwrap();
        }

        fn info(&self, emummc: bool, package3: bool) -> CardInfo {
            CardInfo {
                root: self.root.clone(),
                emummc: emummc.then(|| "partition".to_string()),
                emummc_usable: emummc,
                emummc_enabled: emummc.then_some(true),
                emummc_problem: None,
                package3,
                atmosphere: package3.then(|| "1.12.2".to_string()),
            }
        }

        fn read(&self, path: &str) -> String {
            std::fs::read_to_string(self.root.join(path)).unwrap()
        }
    }

    impl Drop for Card {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// The file the owner's test card holds: Windows line endings in the top half, Unix in the entry added by hand.
    const OWNER: &str = "[config]\r\nautoboot=0\r\nautoboot_list=0\r\nbootwait=3\r\nbacklight=100\r\nnoticker=0\r\nautohosoff=0\r\nautonogc=1\r\nupdater2p=1\r\nbootprotect=0\r\n\r\n{TESTSD - emuMMC only (firmware built offline)}\r\n[CFW - emuMMC]\r\npkg3=atmosphere/package3\r\nemummcforce=1\r\natmosphere=1\r\nicon=bootloader/res/icon_payload.bmp\r\n\r\n{TESTSD - SysNAND with Atmosphere (the console's own storage: backup it first)}\n[CFW - SysNAND]\npkg3=atmosphere/package3\nemummc_force_disable=1\natmosphere=1\nicon=bootloader/res/icon_switch.bmp\n";

    fn owner_card() -> Card {
        Card::new(&[
            ("bootloader/hekate_ipl.ini", OWNER.as_bytes()),
            ("bootloader/res/icon_payload.bmp", b"BM1"),
            ("bootloader/res/icon_switch.bmp", b"BM2"),
            ("bootloader/update.bin", b"x"),
            ("atmosphere/package3", b"pk"),
        ])
    }

    fn entry_id(status: &BootStatus, name: &str) -> String {
        status
            .entries
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("no entry {name}"))
            .id
            .clone()
    }

    #[test]
    fn it_reads_the_owners_file_in_plain_words() {
        let card = owner_card();
        let s = status(&card.info(true, true));
        assert_eq!(s.state, "ready");
        assert_eq!(s.entries.len(), 2);
        let (a, b) = (&s.entries[0], &s.entries[1]);
        assert_eq!(
            (a.name.as_str(), a.kind, a.position),
            ("CFW - emuMMC", "emummc_cfw", 1)
        );
        assert_eq!(
            (b.name.as_str(), b.kind, b.position),
            ("CFW - SysNAND", "sysnand_cfw", 2)
        );
        assert_eq!(
            a.caption.as_deref(),
            Some("TESTSD - emuMMC only (firmware built offline)")
        );
        assert_eq!(b.kind_words, "SysNAND with custom firmware");
        assert_eq!(b.icon.as_deref(), Some("bootloader/res/icon_switch.bmp"));
        assert!(s.default.is_none() && s.autoboot == 0);
        assert_eq!((s.wait_seconds, s.wait_is_set), (3, true));
        assert!(
            a.problems.is_empty() && b.problems.is_empty(),
            "{:?}",
            (&a.problems, &b.problems)
        );
        assert!(a.files.iter().all(|f| f.exists) && a.files.len() == 2);
        assert_eq!(s.files.len(), 1);
        assert_eq!(s.files[0].line_endings, "mixed");
        assert_eq!(
            s.icons,
            vec![
                "bootloader/res/icon_payload.bmp",
                "bootloader/res/icon_switch.bmp"
            ]
        );
        assert!(s.templates.iter().all(|t| t.available));
        assert!(a.can_move_down && !a.can_move_up && b.can_move_up && !b.can_move_down);
        assert!(s.summary.contains("2 ways"), "{}", s.summary);
    }

    #[test]
    fn an_emummc_entry_on_a_card_with_no_emummc_is_flagged_in_three_parts() {
        let card = owner_card();
        let s = status(&card.info(false, true));
        let a = &s.entries[0];
        let p = a
            .problems
            .iter()
            .find(|p| p.code == "emummc_missing")
            .expect("flagged");
        assert_eq!(p.severity, "problem");
        assert!(
            !p.what_happened.is_empty() && !p.still_safe.is_empty() && !p.what_to_do.is_empty()
        );
        assert!(
            !a.can_be_default,
            "an entry that cannot start is not offered as the default"
        );
        assert!(s.entries[1].problems.is_empty());
        let emummc = s.templates.iter().find(|t| t.id == "emummc").unwrap();
        assert!(!emummc.available);
        assert_eq!(emummc.why_not.as_ref().unwrap().code, "no_emummc");
    }

    #[test]
    fn an_emummc_that_is_switched_off_is_flagged() {
        let card = owner_card();
        let mut info = card.info(true, true);
        info.emummc_enabled = Some(false);
        let s = status(&info);
        assert!(
            s.entries[0]
                .problems
                .iter()
                .any(|p| p.code == "emummc_disabled")
        );
    }

    #[test]
    fn missing_files_are_named() {
        let card = Card::new(&[("bootloader/hekate_ipl.ini", b"[config]\nautoboot=0\n[A]\npkg3=atmosphere/package3\nicon=bootloader/res/none.bmp\nkip1=atmosphere/kips/*\n[P]\npayload=bootloader/payloads/x.bin\n")]);
        let s = status(&card.info(true, false));
        let a = &s.entries[0];
        let codes: Vec<&str> = a.problems.iter().map(|p| p.code.as_str()).collect();
        assert!(
            codes.contains(&"package3_missing")
                && codes.contains(&"icon_missing")
                && codes.contains(&"kip_missing"),
            "{codes:?}"
        );
        assert_eq!(s.entries[1].kind, "payload");
        assert!(
            s.entries[1]
                .problems
                .iter()
                .any(|p| p.code == "payload_missing")
        );
    }

    #[test]
    fn a_card_with_no_hekate_gets_a_calm_explanation() {
        let card = Card::new(&[("switch/app.nro", b"x")]);
        let s = status(&card.info(false, false));
        assert_eq!(s.state, "no_hekate");
        let n = s.explain.expect("explained");
        assert_eq!(n.severity, "note");
        assert!(s.entries.is_empty());
        assert!(s.templates.iter().all(|t| !t.available));
        let plan = plan_change(&card.info(false, false), &BootChange::Wait { seconds: 5 });
        assert_eq!(plan.refusals[0].code, "no_hekate");
    }

    #[test]
    fn hekate_with_no_menu_file_can_be_given_one() {
        let card = Card::new(&[
            ("bootloader/update.bin", b"x"),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(false, true);
        assert_eq!(status(&info).state, "no_menu_file");
        let plan = plan_change(
            &info,
            &BootChange::Add {
                template: "sysnand".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: true,
            },
        );
        assert!(plan.executable(), "{:?}", plan.refusals);
        let f = &plan.files[0];
        assert!(f.old.is_none());
        assert!(
            f.new_text.starts_with(
                "[config]\r\nautoboot=1\r\nautoboot_list=0\r\nbootwait=3\r\nbacklight=100\r\n"
            ),
            "{:?}",
            f.new_text
        );
        assert!(f.new_text.contains("[CFW - SysNAND]\r\npkg3=atmosphere/package3\r\natmosphere=1\r\nemummc_force_disable=1\r\n"));
    }

    #[test]
    fn adding_a_sysnand_entry_changes_only_the_end_of_the_file() {
        let card = owner_card();
        let plan = plan_change(
            &card.info(true, true),
            &BootChange::Add {
                template: "sysnand".into(),
                name: Some("Update my console".into()),
                caption: Some("For updating".into()),
                icon: Some("bootloader/res/icon_switch.bmp".into()),
                make_default: false,
            },
        );
        assert!(plan.executable(), "{:?}", plan.refusals);
        assert_eq!(plan.files.len(), 1);
        let f = &plan.files[0];
        assert!(
            f.new_text.starts_with(OWNER),
            "everything that was there is still there, in place"
        );
        let added = &f.new_text[OWNER.len()..];
        assert_eq!(
            added,
            "\n{For updating}\n[Update my console]\npkg3=atmosphere/package3\natmosphere=1\nemummc_force_disable=1\nicon=bootloader/res/icon_switch.bmp\n"
        );
        assert_eq!((f.lines.removed, f.lines.added), (0, 7));
        assert_eq!(f.lines.kept, OWNER.lines().count());
        assert_eq!(plan.entries_after.len(), 3);
        assert!(plan.sentence.contains("Update my console"));
    }

    #[test]
    fn adding_picks_a_free_name_and_refuses_a_taken_one() {
        let card = owner_card();
        let info = card.info(true, true);
        let plan = plan_change(
            &info,
            &BootChange::Add {
                template: "sysnand".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert!(plan.files[0].new_text.contains("[CFW - SysNAND 2]"));
        let taken = plan_change(
            &info,
            &BootChange::Add {
                template: "sysnand".into(),
                name: Some("CFW - SysNAND".into()),
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert_eq!(taken.refusals[0].code, "name_taken");
        for bad in ["", "   ", "a]b", "x{y", "line\nbreak"] {
            let p = plan_change(
                &info,
                &BootChange::Add {
                    template: "sysnand".into(),
                    name: Some(bad.into()),
                    caption: None,
                    icon: None,
                    make_default: false,
                },
            );
            assert!(!p.executable(), "{bad:?}");
        }
        let long = plan_change(
            &info,
            &BootChange::Add {
                template: "sysnand".into(),
                name: Some("x".repeat(41)),
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert_eq!(long.refusals[0].code, "name_long");
        let config = plan_change(
            &info,
            &BootChange::Add {
                template: "sysnand".into(),
                name: Some("config".into()),
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert_eq!(config.refusals[0].code, "name_taken");
        let unknown = plan_change(
            &info,
            &BootChange::Add {
                template: "linux".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert_eq!(unknown.refusals[0].code, "bad_template");
        let icon = plan_change(
            &info,
            &BootChange::Add {
                template: "sysnand".into(),
                name: None,
                caption: None,
                icon: Some("../../etc/passwd".into()),
                make_default: false,
            },
        );
        assert_eq!(icon.refusals[0].code, "icon_missing");
    }

    #[test]
    fn an_emummc_entry_is_refused_on_a_card_with_no_usable_emummc() {
        let card = Card::new(&[
            (
                "bootloader/hekate_ipl.ini",
                b"[config]\nautoboot=0\n[A]\nstock=1\n",
            ),
            ("atmosphere/package3", b"p"),
        ]);
        let p = plan_change(
            &card.info(false, true),
            &BootChange::Add {
                template: "emummc".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert!(!p.executable() && p.files.is_empty());
        assert_eq!(p.refusals[0].code, "no_emummc");
        assert!(!p.refusals[0].still_safe.is_empty() && !p.refusals[0].what_to_do.is_empty());
    }

    #[test]
    fn a_sysnand_entry_is_refused_on_a_card_with_no_package3() {
        let card = Card::new(&[(
            "bootloader/hekate_ipl.ini",
            b"[config]\nautoboot=0\n[A]\nstock=1\n",
        )]);
        let p = plan_change(
            &card.info(true, false),
            &BootChange::Add {
                template: "sysnand".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert_eq!(p.refusals[0].code, "no_package3");
        let e = plan_change(
            &card.info(true, false),
            &BootChange::Add {
                template: "emummc".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert_eq!(e.refusals[0].code, "no_package3");
    }

    #[test]
    fn the_stock_entry_always_warns_and_is_never_the_default() {
        let card = owner_card();
        let info = card.info(true, true);
        let p = plan_change(
            &info,
            &BootChange::Add {
                template: "stock".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        );
        assert!(p.executable());
        assert!(
            p.warnings
                .iter()
                .any(|w| w.code == "stock_fuses" && w.still_safe.contains("burn fuses"))
        );
        assert!(
            p.files[0]
                .new_text
                .contains("[Stock - original firmware]\nstock=1\nemummc_force_disable=1\n")
        );
        let d = plan_change(
            &info,
            &BootChange::Add {
                template: "stock".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: true,
            },
        );
        assert_eq!(d.refusals[0].code, "stock_not_default");
        // And an existing stock entry cannot be made the default either.
        card.put(
            "bootloader/ini/stock.ini",
            b"[Stock]\nstock=1\nemummc_force_disable=1\n",
        );
        let s = status(&info);
        let stock = s.entries.iter().find(|e| e.kind == "stock").unwrap();
        assert!(!stock.can_be_default);
        assert!(stock.problems.iter().any(|p| p.code == "stock_fuses"));
        let refused = plan_change(
            &info,
            &BootChange::SetDefault {
                entry: stock.id.clone(),
            },
        );
        assert_eq!(refused.refusals[0].code, "stock_not_default");
    }

    #[test]
    fn a_stock_entry_that_already_starts_by_itself_is_reported() {
        let card = Card::new(&[
            (
                "bootloader/hekate_ipl.ini",
                b"[config]\nautoboot=1\n[S]\nstock=1\n[B]\npkg3=atmosphere/package3\n",
            ),
            ("atmosphere/package3", b"p"),
        ]);
        let s = status(&card.info(false, true));
        assert!(
            s.problems
                .iter()
                .any(|p| p.code == "stock_default" && p.severity == "problem")
        );
        assert_eq!(s.default.as_ref().unwrap().name, "S");
    }

    #[test]
    fn the_last_entry_cannot_be_removed() {
        let card = Card::new(&[
            (
                "bootloader/hekate_ipl.ini",
                b"[config]\nautoboot=0\n[Only]\npkg3=atmosphere/package3\n",
            ),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(false, true);
        let s = status(&info);
        assert!(!s.entries[0].can_remove);
        let p = plan_change(
            &info,
            &BootChange::Remove {
                entry: s.entries[0].id.clone(),
            },
        );
        assert_eq!(p.refusals[0].code, "last_entry");
        assert!(p.files.is_empty());
    }

    #[test]
    fn removing_the_default_clears_it_and_removing_another_keeps_the_default_on_the_same_entry() {
        let text = "[config]\nautoboot=2\nautoboot_list=0\n[A]\npkg3=atmosphere/package3\n[B]\npkg3=atmosphere/package3\n[C]\npkg3=atmosphere/package3\n";
        let card = Card::new(&[
            ("bootloader/hekate_ipl.ini", text.as_bytes()),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(false, true);
        let s = status(&info);
        assert_eq!(s.default.as_ref().unwrap().name, "B");
        // Removing A shifts B to number 1: autoboot follows it.
        let p = plan_change(
            &info,
            &BootChange::Remove {
                entry: entry_id(&s, "A"),
            },
        );
        assert_eq!(
            p.files[0].new_text,
            "[config]\nautoboot=1\nautoboot_list=0\n[B]\npkg3=atmosphere/package3\n[C]\npkg3=atmosphere/package3\n"
        );
        assert!(
            p.entries_after
                .iter()
                .any(|e| e.name == "B" && e.is_default)
        );
        // Removing C changes nothing about the number.
        let c = plan_change(
            &info,
            &BootChange::Remove {
                entry: entry_id(&s, "C"),
            },
        );
        assert!(c.files[0].new_text.contains("autoboot=2\n"));
        // Removing B (the default) clears it, and says so.
        let b = plan_change(
            &info,
            &BootChange::Remove {
                entry: entry_id(&s, "B"),
            },
        );
        assert!(
            b.files[0].new_text.starts_with("[config]\nautoboot=0\n"),
            "{}",
            b.files[0].new_text
        );
        assert!(b.warnings.iter().any(|w| w.code == "default_removed"));
        assert!(b.entries_after.iter().all(|e| !e.is_default));
    }

    #[test]
    fn moving_an_entry_keeps_the_default_on_the_same_entry() {
        let text =
            "[config]\nautoboot=1\n[A]\npkg3=atmosphere/package3\n[B]\npkg3=atmosphere/package3\n";
        let card = Card::new(&[
            ("bootloader/hekate_ipl.ini", text.as_bytes()),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(false, true);
        let s = status(&info);
        let down = plan_change(
            &info,
            &BootChange::MoveDown {
                entry: entry_id(&s, "A"),
            },
        );
        assert_eq!(
            down.files[0].new_text,
            "[config]\nautoboot=2\n[B]\npkg3=atmosphere/package3\n[A]\npkg3=atmosphere/package3\n"
        );
        assert!(
            down.entries_after
                .iter()
                .any(|e| e.name == "A" && e.is_default && e.position == 2)
        );
        let edge = plan_change(
            &info,
            &BootChange::MoveUp {
                entry: entry_id(&s, "A"),
            },
        );
        assert_eq!(edge.refusals[0].code, "already_first");
        let edge = plan_change(
            &info,
            &BootChange::MoveDown {
                entry: entry_id(&s, "B"),
            },
        );
        assert_eq!(edge.refusals[0].code, "already_last");
    }

    #[test]
    fn set_default_writes_the_number_and_the_list_and_never_for_a_broken_entry() {
        let card = owner_card();
        card.put(
            "bootloader/ini/more.ini",
            b"[Extra]\npkg3=atmosphere/package3\nemummc_force_disable=1\n",
        );
        let info = card.info(true, true);
        let s = status(&info);
        let p = plan_change(
            &info,
            &BootChange::SetDefault {
                entry: entry_id(&s, "CFW - SysNAND"),
            },
        );
        assert_eq!(p.files.len(), 1);
        assert!(
            p.files[0]
                .new_text
                .contains("autoboot=2\r\nautoboot_list=0\r\n"),
            "{}",
            p.files[0].new_text
        );
        assert_eq!(
            (p.files[0].lines.removed, p.files[0].lines.added),
            (1, 1),
            "only the autoboot line changed"
        );
        // An entry of the ini folder is a separate list.
        let extra = plan_change(
            &info,
            &BootChange::SetDefault {
                entry: entry_id(&s, "Extra"),
            },
        );
        assert!(
            extra.files[0]
                .new_text
                .contains("autoboot=1\r\nautoboot_list=1\r\n"),
            "{}",
            extra.files[0].new_text
        );
        assert_eq!(extra.files[0].path, "bootloader/hekate_ipl.ini");
        // Already the default: nothing to do.
        card.put(
            "bootloader/hekate_ipl.ini",
            OWNER.replace("autoboot=0", "autoboot=2").as_bytes(),
        );
        let again = plan_change(
            &info,
            &BootChange::SetDefault {
                entry: entry_id(&status(&info), "CFW - SysNAND"),
            },
        );
        assert!(again.nothing_to_do && !again.executable());
        // An entry that cannot start is refused as the default.
        let none = card.info(false, true);
        let bad = plan_change(
            &none,
            &BootChange::SetDefault {
                entry: entry_id(&status(&none), "CFW - emuMMC"),
            },
        );
        assert_eq!(bad.refusals[0].code, "entry_not_ready");
        let clear = plan_change(&info, &BootChange::ClearDefault);
        assert!(clear.files[0].new_text.contains("autoboot=0"));
    }

    #[test]
    fn a_default_in_the_ini_folder_is_found_and_follows_a_move() {
        let card = Card::new(&[
            (
                "bootloader/hekate_ipl.ini",
                b"[config]\nautoboot=2\nautoboot_list=1\n[M]\nstock=1\n",
            ),
            (
                "bootloader/ini/a.ini",
                b"[One]\npkg3=atmosphere/package3\n[Two]\npkg3=atmosphere/package3\n",
            ),
            (
                "bootloader/ini/b.ini",
                b"[Three]\npkg3=atmosphere/package3\n",
            ),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(false, true);
        let s = status(&info);
        assert_eq!(s.default.as_ref().unwrap().name, "Two");
        assert_eq!(
            s.entries
                .iter()
                .map(|e| (e.list, e.position, e.name.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("main", 1, "M"),
                ("ini_folder", 1, "One"),
                ("ini_folder", 2, "Two"),
                ("ini_folder", 3, "Three")
            ]
        );
        let up = plan_change(
            &info,
            &BootChange::MoveUp {
                entry: entry_id(&s, "Two"),
            },
        );
        assert_eq!(
            up.files.len(),
            2,
            "the ini file and the number in hekate_ipl.ini"
        );
        let main = up
            .files
            .iter()
            .find(|f| f.path == "bootloader/hekate_ipl.ini")
            .unwrap();
        assert!(main.new_text.contains("autoboot=1\nautoboot_list=1\n"));
        let ini = up
            .files
            .iter()
            .find(|f| f.path == "bootloader/ini/a.ini")
            .unwrap();
        assert_eq!(
            ini.new_text,
            "[Two]\npkg3=atmosphere/package3\n[One]\npkg3=atmosphere/package3\n"
        );
    }

    #[test]
    fn rename_and_caption_touch_one_line_each() {
        let card = owner_card();
        let info = card.info(true, true);
        let s = status(&info);
        let r = plan_change(
            &info,
            &BootChange::Rename {
                entry: entry_id(&s, "CFW - SysNAND"),
                name: "Update my console".into(),
            },
        );
        let f = &r.files[0];
        assert_eq!((f.lines.removed, f.lines.added), (1, 1));
        assert_eq!(
            f.new_text,
            OWNER.replace("[CFW - SysNAND]", "[Update my console]")
        );
        let same = plan_change(
            &info,
            &BootChange::Rename {
                entry: entry_id(&s, "CFW - SysNAND"),
                name: "CFW - SysNAND".into(),
            },
        );
        assert!(same.nothing_to_do);
        let clash = plan_change(
            &info,
            &BootChange::Rename {
                entry: entry_id(&s, "CFW - SysNAND"),
                name: "CFW - emuMMC".into(),
            },
        );
        assert_eq!(clash.refusals[0].code, "name_taken");
        let c = plan_change(
            &info,
            &BootChange::Caption {
                entry: entry_id(&s, "CFW - emuMMC"),
                caption: Some("My games".into()),
            },
        );
        assert_eq!(
            c.files[0].new_text,
            OWNER.replace(
                "{TESTSD - emuMMC only (firmware built offline)}",
                "{My games}"
            )
        );
        let gone = plan_change(
            &info,
            &BootChange::Caption {
                entry: entry_id(&s, "CFW - emuMMC"),
                caption: None,
            },
        );
        assert_eq!(
            (gone.files[0].lines.removed, gone.files[0].lines.added),
            (1, 0)
        );
        let missing = plan_change(
            &info,
            &BootChange::Rename {
                entry: "bootloader/hekate_ipl.ini#0#Nope".into(),
                name: "X".into(),
            },
        );
        assert_eq!(missing.refusals[0].code, "no_such_entry");
    }

    #[test]
    fn the_wait_is_one_line_and_zero_is_refused() {
        let card = owner_card();
        let info = card.info(true, true);
        let p = plan_change(&info, &BootChange::Wait { seconds: 4 });
        let f = &p.files[0];
        assert_eq!(f.new_text, OWNER.replace("bootwait=3", "bootwait=4"));
        assert_eq!(
            (f.lines.kept, f.lines.removed, f.lines.added),
            (OWNER.lines().count() - 1, 1, 1)
        );
        assert!(p.sentence.contains("4 seconds"));
        assert!(plan_change(&info, &BootChange::Wait { seconds: 3 }).nothing_to_do);
        for bad in [0, 21, 500] {
            assert_eq!(
                plan_change(&info, &BootChange::Wait { seconds: bad }).refusals[0].code,
                "bad_wait"
            );
        }
    }

    #[test]
    fn a_picture_must_be_one_the_card_has() {
        let card = owner_card();
        let info = card.info(true, true);
        let s = status(&info);
        let ok = plan_change(
            &info,
            &BootChange::Icon {
                entry: entry_id(&s, "CFW - SysNAND"),
                icon: Some("bootloader/res/icon_payload.bmp".into()),
            },
        );
        assert_eq!(
            ok.files[0].new_text,
            OWNER.replace(
                "icon=bootloader/res/icon_switch.bmp",
                "icon=bootloader/res/icon_payload.bmp"
            )
        );
        for bad in [
            "bootloader/res/nope.bmp",
            "atmosphere/package3",
            "bootloader/res/../../atmosphere/package3.bmp",
        ] {
            let p = plan_change(
                &info,
                &BootChange::Icon {
                    entry: entry_id(&s, "CFW - SysNAND"),
                    icon: Some(bad.into()),
                },
            );
            assert_eq!(p.refusals[0].code, "icon_missing", "{bad}");
        }
        let removed = plan_change(
            &info,
            &BootChange::Icon {
                entry: entry_id(&s, "CFW - SysNAND"),
                icon: None,
            },
        );
        assert_eq!(
            (removed.files[0].lines.removed, removed.files[0].lines.added),
            (1, 0)
        );
    }

    #[test]
    fn a_bom_unknown_keys_comments_and_duplicates_survive_every_kind_of_change() {
        let text = "\u{feff}# my menu\r\n[config]\r\nautoboot=0\r\nunknown_key=keep me\r\nbootwait=3\r\n; odd comment\r\n\r\n[A]\r\npkg3=atmosphere/package3\r\nemummcforce=1\r\nfoo=1\r\nfoo=2\r\n# inside\r\n\r\n[B]\r\nstock=1\r\nlogopath=bootloader/x.bmp\r\n";
        let card = Card::new(&[
            ("bootloader/hekate_ipl.ini", text.as_bytes()),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(true, true);
        let s = status(&info);
        let changes = vec![
            BootChange::Wait { seconds: 5 },
            BootChange::Rename {
                entry: entry_id(&s, "A"),
                name: "A2".into(),
            },
            BootChange::MoveDown {
                entry: entry_id(&s, "A"),
            },
            BootChange::SetDefault {
                entry: entry_id(&s, "A"),
            },
            BootChange::Add {
                template: "sysnand".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
            BootChange::Remove {
                entry: entry_id(&s, "B"),
            },
        ];
        for change in changes {
            let p = plan_change(&info, &change);
            assert!(p.executable(), "{change:?}: {:?}", p.refusals);
            let f = &p.files[0];
            for kept in [
                "\u{feff}# my menu\r\n",
                "unknown_key=keep me\r\n",
                "; odd comment\r\n",
                "# inside\r\n",
                "foo=1\r\n",
                "foo=2\r\n",
            ] {
                assert!(f.new_text.contains(kept), "{change:?} lost {kept:?}");
            }
            assert!(f.new_text.starts_with("\u{feff}# my menu\r\n"));
        }
    }

    #[test]
    fn a_file_that_is_not_text_is_never_changed() {
        let card = Card::new(&[
            ("bootloader/hekate_ipl.ini", &[0xff, 0xfe, 0x00, 0x5b]),
            ("atmosphere/package3", b"p"),
        ]);
        let info = card.info(false, true);
        let s = status(&info);
        assert_eq!(s.state, "unreadable");
        assert!(s.problems.iter().any(|p| p.code == "file_unreadable"));
        let p = plan_change(&info, &BootChange::Wait { seconds: 5 });
        assert_eq!(p.refusals[0].code, "file_unreadable");
    }

    #[test]
    fn the_plan_hash_names_the_card_the_change_and_the_bytes() {
        let card = owner_card();
        let info = card.info(true, true);
        let id = CardIdentity {
            label: "T".into(),
            size_bytes: 1,
            model: None,
        };
        let a = plan_change(&info, &BootChange::Wait { seconds: 4 });
        let b = plan_change(&info, &BootChange::Wait { seconds: 5 });
        let ha = plan_hash(&id, &BootChange::Wait { seconds: 4 }, &a.files);
        assert_eq!(
            ha,
            plan_hash(
                &id,
                &BootChange::Wait { seconds: 4 },
                &plan_change(&info, &BootChange::Wait { seconds: 4 }).files
            )
        );
        assert_ne!(
            ha,
            plan_hash(&id, &BootChange::Wait { seconds: 5 }, &b.files)
        );
        assert_ne!(
            ha,
            plan_hash(
                &CardIdentity {
                    label: "U".into(),
                    ..id.clone()
                },
                &BootChange::Wait { seconds: 4 },
                &a.files
            )
        );
        assert!(ha.starts_with("boot-"));
        // The card changed: the same change gives another hash.
        card.put(
            "bootloader/hekate_ipl.ini",
            OWNER.replace("backlight=100", "backlight=90").as_bytes(),
        );
        let c = plan_change(&info, &BootChange::Wait { seconds: 4 });
        assert_ne!(
            ha,
            plan_hash(&id, &BootChange::Wait { seconds: 4 }, &c.files)
        );
    }

    #[test]
    fn a_saved_plan_round_trips_and_only_boot_hashes_load() {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-bootplans-{}", std::process::id()));
        let card = owner_card();
        let plan = plan_change(&card.info(true, true), &BootChange::Wait { seconds: 4 });
        let id = CardIdentity {
            label: "T".into(),
            size_bytes: 1,
            model: None,
        };
        let hash = plan_hash(&id, &BootChange::Wait { seconds: 4 }, &plan.files);
        let saved = SavedBootPlan {
            version: 1,
            plan_hash: hash.clone(),
            card: id,
            change: BootChange::Wait { seconds: 4 },
            created_at: "now".into(),
            files: plan.files.iter().map(SavedFile::of).collect(),
        };
        saved.save(&dir).unwrap();
        let loaded = SavedBootPlan::load(&dir, &hash).unwrap();
        assert_eq!(loaded.change, BootChange::Wait { seconds: 4 });
        assert_eq!(loaded.files[0].edit().new.sha256, plan.files[0].new.sha256);
        assert!(SavedBootPlan::load(&dir, "care-123").is_err());
        assert!(SavedBootPlan::load(&dir, "boot-../x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_change_is_the_flat_json_every_face_sends() {
        let c: BootChange = serde_json::from_value(
            serde_json::json!({"action": "add", "template": "sysnand", "make_default": true}),
        )
        .unwrap();
        assert_eq!(
            c,
            BootChange::Add {
                template: "sysnand".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: true
            }
        );
        let c: BootChange =
            serde_json::from_value(serde_json::json!({"action": "move_up", "entry": "f#0#n"}))
                .unwrap();
        assert_eq!(
            c,
            BootChange::MoveUp {
                entry: "f#0#n".into()
            }
        );
        let c: BootChange =
            serde_json::from_value(serde_json::json!({"action": "clear_default"})).unwrap();
        assert_eq!(c, BootChange::ClearDefault);
        assert!(
            serde_json::from_value::<BootChange>(
                serde_json::json!({"action": "rename", "entry": "x"})
            )
            .is_err()
        );
    }

    #[test]
    fn what_is_read_back_matches_the_plan_or_it_says_so() {
        let card = owner_card();
        let info = card.info(true, true);
        let plan = plan_change(&info, &BootChange::Wait { seconds: 4 });
        // Not applied yet: the card still has the old bytes.
        let before = verify_files(&card.root, &plan.files);
        assert!(!before.ok && !before.unknown_content_preserved);
        card.put(&plan.files[0].path, plan.files[0].new_text.as_bytes());
        let after = verify_files(&card.root, &plan.files);
        assert!(after.ok && after.unknown_content_preserved);
        assert_eq!(
            (after.lines_changed, after.lines_kept),
            (2, OWNER.lines().count() - 1)
        );
        // Someone else changed another line too: the hash differs and the untouched lines are no longer all intact.
        card.put(
            &plan.files[0].path,
            card.read(&plan.files[0].path)
                .replace("backlight=100", "backlight=1")
                .as_bytes(),
        );
        let other = verify_files(&card.root, &plan.files);
        assert!(!other.ok && !other.unknown_content_preserved);
    }

    #[test]
    fn the_stage_holds_one_put_per_file_with_the_old_hash_as_identity() {
        let card = owner_card();
        let plan = plan_change(&card.info(true, true), &BootChange::Wait { seconds: 4 });
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-bootstage-{}", std::process::id()));
        let stage = carewrite::StageDir::new(dir.clone());
        let id = CardIdentity {
            label: "T".into(),
            size_bytes: 1,
            model: None,
        };
        let manifest = build_stage(&stage, &id, "boot-x", &plan.files, "now").unwrap();
        assert_eq!(manifest.ops.len(), 1);
        match &manifest.ops[0] {
            carewrite::Op::Put {
                path,
                old,
                new,
                item,
                ..
            } => {
                assert_eq!(path, "bootloader/hekate_ipl.ini");
                assert_eq!(item, ITEM_ID);
                assert_eq!(
                    old.as_ref().unwrap().sha256,
                    carewrite::sha256_bytes(OWNER.as_bytes())
                );
                assert_eq!(new.sha256, plan.files[0].new.sha256);
            }
            other => panic!("{other:?}"),
        }
        assert!(
            stage.load().is_ok(),
            "the staged files match their sizes and the manifest its hash"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_here_writes_the_card() {
        let card = owner_card();
        let info = card.info(true, true);
        let before = card.read("bootloader/hekate_ipl.ini");
        let s = status(&info);
        for change in [
            BootChange::Wait { seconds: 9 },
            BootChange::Remove {
                entry: entry_id(&s, "CFW - emuMMC"),
            },
            BootChange::Add {
                template: "stock".into(),
                name: None,
                caption: None,
                icon: None,
                make_default: false,
            },
        ] {
            let _ = plan_change(&info, &change);
        }
        assert_eq!(card.read("bootloader/hekate_ipl.ini"), before);
    }
}
