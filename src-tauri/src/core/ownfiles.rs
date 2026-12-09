// ./src-tauri/src/core/ownfiles.rs
//! "Your own files": the person's own folder of things they put on every card (themes, boot pictures, scripts, homebrew), compared with
//! one card, planned, and put on the card through the one journaled writer (docs/DESIGN_SD_CARE.md section 43).
//! Operational Notes: pure decisions and small file reads; the card is only ever READ here. The folder (the library) mirrors the card's own
//! layout (`themes/`, `scripts/`, `bootloader/res/`, `switch/`); a library file's place on the card follows its path in the folder, and what
//! it IS comes from its content (a theme starts with `Yaz0`, a picture with `BM`, a homebrew program carries `NRO0`, a TegraExplorer script
//! is text), never from its name. A file whose content contradicts its place is left out, never placed. Rules:
//! * Only these places take your files: `themes/`, `scripts/`, `config/`, `switch/` (never this app's own `switch/switch-sd-mgr/`) and the
//!   look of the boot menu (`bootloader/bootlogo.bmp`, `bootloader/res/`, `bootloader/ini/`, `bootloader/payloads/`). Hekate's own files
//!   and `hekate_ipl.ini` (the Boot menu screen owns it), `emuMMC/`, `Nintendo/` and every other folder are left out and said so once.
//! * A file that is on the card byte for byte is "already there". A file the card has with other bytes is "different": it is shown and KEPT
//!   unless the person ticked "replace the ones that differ" (the old file is then saved first and Undo puts it back).
//! * Folder names are matched without regard to case against the card, because the card is FAT (`Themes/` in the folder is the card's `themes/`).
//! * The plan's hash covers the card, the choice and the exact bytes of every file before and after; the apply plans again and must give the
//!   same hash, so a changed card or a changed file in the folder is refused before anything is written.
//! * The reverse direction ("save what is on my card into my folder") reads the card and writes only the folder, adds files that are new and
//!   never replaces one the folder already has.
use super::carewrite::{self, Blob, CardIdentity};
use super::utils;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// The writer's id for these files.
pub const ITEM_ID: &str = "own_files";
/// Every plan hash of this feature starts with this (the undo of another kind of run refuses it).
pub const PLAN_PREFIX: &str = "own-";
/// How much of a file is read to tell what it is.
const SNIFF_BYTES: usize = 4096;

/// What a file is, from its content.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A Home Menu theme (`.nxtheme`: a Yaz0 packed SARC).
    Theme,
    /// A TegraExplorer script (text).
    Script,
    /// A boot picture (a BMP).
    BootPicture,
    /// A payload for the boot menu (`bootloader/payloads/*.bin`).
    Payload,
    /// A homebrew program (an NRO).
    App,
    /// Anything else the places allow.
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Theme => "theme",
            Kind::Script => "script",
            Kind::BootPicture => "boot_picture",
            Kind::Payload => "payload",
            Kind::App => "app",
            Kind::Other => "other",
        }
    }
}

/// A file that is not placed, and why, in the three plain parts every message in the product has.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LeftOut {
    /// The file's path in the folder.
    pub path: String,
    /// `protected`, `hekate`, `boot_menu`, `ours`, `not_placed`, `not_a_theme`, `not_a_picture`, `not_a_script`, `not_an_app`, `link`,
    /// `name_not_allowed`, `same_place`, `in_the_way`, `unreadable`.
    pub code: String,
    pub what_happened: String,
    pub still_safe: String,
    pub what_to_do: String,
}

fn left_out(path: &str, code: &str, what: String, todo: &str) -> LeftOut {
    LeftOut {
        path: path.to_string(),
        code: code.to_string(),
        what_happened: what,
        still_safe: "Nothing was changed on your card, and the file in your folder is untouched."
            .to_string(),
        what_to_do: todo.to_string(),
    }
}

/// One file of the folder that may be placed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibFile {
    /// Path in the folder, `/` separated.
    pub rel: String,
    /// Where it belongs on the card (folder names in the card's usual spelling).
    pub dest: String,
    pub kind: Kind,
    pub size: u64,
    pub sha256: String,
}

/// The folder, read.
#[derive(Debug, Clone, Serialize)]
pub struct Library {
    pub root: PathBuf,
    /// The folder exists.
    pub exists: bool,
    pub files: Vec<LibFile>,
    pub left_out: Vec<LeftOut>,
}

/// Names the operating systems drop into folders; they are never the person's files.
fn is_junk(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".ds_store" | "thumbs.db" | "desktop.ini"
    )
}

/// What a file is, from its first bytes (and, only for a script and a payload, where it sits).
pub fn sniff(dest: &str, head: &[u8]) -> Kind {
    let lower = dest.to_ascii_lowercase();
    if head.starts_with(b"Yaz0") || head.starts_with(b"SARC") {
        return Kind::Theme;
    }
    if head.len() >= 54 && head.starts_with(b"BM") {
        return Kind::BootPicture;
    }
    if head.len() >= 20 && &head[16..20] == b"NRO0" {
        return Kind::App;
    }
    let text = !head.is_empty() && !head.contains(&0) && std::str::from_utf8(head).is_ok();
    if text && (head.starts_with(b"#REQUIRE") || lower.ends_with(".te")) {
        return Kind::Script;
    }
    if lower.starts_with("bootloader/payloads/") && lower.ends_with(".bin") {
        return Kind::Payload;
    }
    Kind::Other
}

/// Where a folder file belongs on the card, or why it is not placed (`code`, what happened).
fn destination(rel: &str) -> Result<String, (&'static str, String)> {
    let parts: Vec<&str> = rel.split('/').collect();
    let first = parts[0].to_ascii_lowercase();
    let rest = |from: usize| parts[from..].join("/");
    let second = parts.get(1).map(|p| p.to_ascii_lowercase());
    let sub = second.clone().unwrap_or_default();
    match first.as_str() {
        "nintendo" | "emummc" | "emu-mmc" => Err((
            "protected",
            format!(
                "{rel} would go into {}, which holds the console's own data and games.",
                parts[0]
            ),
        )),
        "themes" | "scripts" | "config" if parts.len() >= 2 => Ok(format!("{first}/{}", rest(1))),
        "switch" if parts.len() >= 2 => {
            if second.as_deref() == Some("switch-sd-mgr") {
                Err((
                    "ours",
                    format!(
                        "{rel} is inside this app's own folder on the card, which the app keeps for itself."
                    ),
                ))
            } else {
                Ok(format!("switch/{}", rest(1)))
            }
        }
        "bootloader" if parts.len() >= 2 => match (sub.as_str(), parts.len()) {
            ("bootlogo.bmp", 2) => Ok("bootloader/bootlogo.bmp".to_string()),
            ("res" | "ini" | "payloads", n) if n >= 3 => {
                Ok(format!("bootloader/{sub}/{}", rest(2)))
            }
            ("hekate_ipl.ini", 2) => Err((
                "boot_menu",
                format!("{rel} is the boot menu's own file, which the Boot menu screen changes."),
            )),
            ("nyx.ini" | "update.bin" | "sys", _) => Err((
                "hekate",
                format!("{rel} belongs to Hekate, which this app updates with the start-up files."),
            )),
            _ => Err((
                "not_placed",
                format!("{rel} is in a part of the boot folder this app does not place files in."),
            )),
        },
        _ => Err((
            "not_placed",
            format!("{rel} is in a folder this app does not place your files in yet."),
        )),
    }
}

/// Whether a file's content agrees with its place and name: a `.nxtheme` is a theme, a boot picture is a BMP, a `.te` is a script, an `.nro` is
/// a program. Returns the code and the words when it does not.
fn content_disagrees(dest: &str, kind: Kind) -> Option<(&'static str, String)> {
    let lower = dest.to_ascii_lowercase();
    if lower.ends_with(".nxtheme") && kind != Kind::Theme {
        return Some((
            "not_a_theme",
            format!("{dest} is named as a theme, but its content is not a theme file."),
        ));
    }
    if lower.starts_with("bootloader/") && lower.ends_with(".bmp") && kind != Kind::BootPicture {
        return Some((
            "not_a_picture",
            format!("{dest} is named as a picture, but its content is not a BMP picture."),
        ));
    }
    if lower.starts_with("scripts/") && lower.ends_with(".te") && kind != Kind::Script {
        return Some((
            "not_a_script",
            format!("{dest} is named as a script, but its content is not text."),
        ));
    }
    if lower.starts_with("switch/") && lower.ends_with(".nro") && kind != Kind::App {
        return Some((
            "not_an_app",
            format!("{dest} is named as a homebrew program, but its content is not one."),
        ));
    }
    None
}

fn read_head(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut head = vec![0u8; SNIFF_BYTES];
    let mut got = 0;
    while got < head.len() {
        let n = file.read(&mut head[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    head.truncate(got);
    Ok(head)
}

/// Reads the folder: every file that may be placed (with its content kind and hash) and every file that is left out, with the reason.
pub fn scan(root: &Path) -> Library {
    let mut library = Library {
        root: root.to_path_buf(),
        exists: root.is_dir(),
        files: Vec::new(),
        left_out: Vec::new(),
    };
    if !library.exists {
        return library;
    }
    let mut seen = BTreeSet::new();
    for entry in WalkDir::new(root).follow_links(false).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        let relative = match entry.path().strip_prefix(root) {
            Ok(r) if !r.as_os_str().is_empty() => r.to_string_lossy().replace('\\', "/"),
            _ => continue,
        };
        if entry.file_type().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if is_junk(&name) {
            continue;
        }
        if entry.file_type().is_symlink() {
            library.left_out.push(left_out(
                &relative,
                "link",
                format!("{relative} is a shortcut (a link), and links are never copied to a card."),
                "put the real file in your folder instead of a link",
            ));
            continue;
        }
        if utils::safe_relative_path(&relative).is_err() {
            library.left_out.push(left_out(
                &relative,
                "name_not_allowed",
                format!("{relative} has a name a memory card cannot keep (a character such as : ? * or a name ending in a dot or a space)."),
                "rename the file in your folder",
            ));
            continue;
        }
        let dest = match destination(&relative) {
            Ok(dest) => dest,
            Err((code, what)) => {
                let todo = match code {
                    "boot_menu" => "change the boot menu on the Boot menu screen",
                    "hekate" => "update Hekate from My SD",
                    _ => "leave it out of this folder, or put it on the card yourself",
                };
                library.left_out.push(left_out(&relative, code, what, todo));
                continue;
            }
        };
        let head = match read_head(entry.path()) {
            Ok(head) => head,
            Err(error) => {
                library.left_out.push(left_out(
                    &relative,
                    "unreadable",
                    format!("{relative} could not be read ({error})."),
                    "check the file in your folder, then look again",
                ));
                continue;
            }
        };
        let kind = sniff(&dest, &head);
        if let Some((code, what)) = content_disagrees(&dest, kind) {
            library.left_out.push(left_out(
                &relative,
                code,
                what,
                "replace it with a good copy, or rename it",
            ));
            continue;
        }
        if !seen.insert(dest.to_ascii_lowercase()) {
            library.left_out.push(left_out(
                &relative,
                "same_place",
                format!("{relative} would go to the same place on the card as another file in your folder ({dest})."),
                "keep only one of them in your folder",
            ));
            continue;
        }
        match carewrite::sha256_file(entry.path()) {
            Ok(blob) => library.files.push(LibFile {
                rel: relative,
                dest,
                kind,
                size: blob.size,
                sha256: blob.sha256,
            }),
            Err(error) => library.left_out.push(left_out(
                &relative,
                "unreadable",
                format!("{relative} could not be read ({error})."),
                "check the file in your folder, then look again",
            )),
        }
    }
    library
}

/// A path below `root` in the spelling `root` already uses: every folder or file that exists is matched without regard to case; what does not
/// exist keeps the spelling given. (The card is FAT: `Themes/` and `themes/` are one folder.)
pub fn resolve_spelling(root: &Path, path: &str) -> String {
    let mut current = root.to_path_buf();
    let mut out: Vec<String> = Vec::new();
    let mut exists = true;
    for part in path.split('/') {
        let mut chosen = part.to_string();
        if exists {
            let found = fs::read_dir(&current).ok().and_then(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .find(|name| name.eq_ignore_ascii_case(part))
            });
            match found {
                Some(name) => chosen = name,
                None => exists = false,
            }
        }
        current.push(&chosen);
        out.push(chosen);
    }
    out.join("/")
}

/// How a folder file compares with the card.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// On the card byte for byte.
    Same,
    /// Not on the card.
    Missing,
    /// On the card with other bytes.
    Different,
}

/// One folder file set against one card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub rel: String,
    /// Where it is (or goes) on the card, in the card's own spelling.
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    pub sha256: String,
    pub state: State,
    /// What the card has there now (`Different` only).
    pub old: Option<Blob>,
}

/// Sets every placeable folder file against the card. A card path that is a folder or a link is left out (it is in the way).
pub fn compare(library: &Library, card_root: &Path) -> (Vec<Entry>, Vec<LeftOut>) {
    let mut entries = Vec::new();
    let mut left = Vec::new();
    for file in &library.files {
        let path = resolve_spelling(card_root, &file.dest);
        let on_card = card_root.join(&path);
        let meta = fs::symlink_metadata(&on_card);
        let (state, old) = match meta {
            Err(_) => (State::Missing, None),
            Ok(m) if m.file_type().is_symlink() || m.is_dir() => {
                left.push(left_out(
                    &file.rel,
                    "in_the_way",
                    format!(
                        "{path} on the card is a folder or a link, so {} cannot be put there.",
                        file.rel
                    ),
                    "move that item off the card yourself, then look again",
                ));
                continue;
            }
            Ok(_) => match carewrite::sha256_file(&on_card) {
                Ok(blob) if blob.sha256 == file.sha256 => (State::Same, None),
                Ok(blob) => (State::Different, Some(blob)),
                Err(error) => {
                    left.push(left_out(
                        &file.rel,
                        "unreadable",
                        format!("{path} on the card could not be read ({error})."),
                        "check the card is plugged in, then look again",
                    ));
                    continue;
                }
            },
        };
        entries.push(Entry {
            rel: file.rel.clone(),
            path,
            kind: file.kind,
            size: file.size,
            sha256: file.sha256.clone(),
            state,
            old,
        });
    }
    (entries, left)
}

/// What the person chose.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Options {
    /// Replace the files the card has with other bytes (each is saved first; Undo puts it back).
    #[serde(default)]
    pub replace_different: bool,
}

/// The counts a screen and a sentence need.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Counts {
    /// Files that may be placed.
    pub total: usize,
    pub same: usize,
    pub missing: usize,
    pub different: usize,
    /// Files left out of the folder (not placed at all).
    pub left_out: usize,
    /// Files this plan puts on the card.
    pub will_put: usize,
    /// Of those, files that replace a different one.
    pub replaces: usize,
    /// Different files this plan leaves alone.
    pub kept: usize,
}

/// One file the plan puts: the bytes before and after.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PutSpec {
    pub rel: String,
    pub path: String,
    pub new: Blob,
    pub old: Option<Blob>,
}

/// The plan: every file's state, what is put, what is left out, and the sentence.
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub entries: Vec<Entry>,
    pub left_out: Vec<LeftOut>,
    pub counts: Counts,
    pub puts: Vec<PutSpec>,
    pub bytes_new: u64,
}

impl Plan {
    /// There is something to write.
    pub fn executable(&self) -> bool {
        !self.puts.is_empty()
    }
}

/// Counts of a comparison (before a choice is made).
pub fn counts_of(entries: &[Entry], left: usize) -> Counts {
    let mut c = Counts {
        total: entries.len(),
        left_out: left,
        ..Counts::default()
    };
    for e in entries {
        match e.state {
            State::Same => c.same += 1,
            State::Missing => c.missing += 1,
            State::Different => c.different += 1,
        }
    }
    c
}

/// The plan for a folder and a card under a choice.
pub fn make_plan(library: &Library, card_root: &Path, options: Options) -> Plan {
    let (entries, in_the_way) = compare(library, card_root);
    let mut left = library.left_out.clone();
    left.extend(in_the_way);
    let mut counts = counts_of(&entries, left.len());
    let mut puts = Vec::new();
    for e in &entries {
        let put = match e.state {
            State::Missing => true,
            State::Different => options.replace_different,
            State::Same => false,
        };
        if put {
            puts.push(PutSpec {
                rel: e.rel.clone(),
                path: e.path.clone(),
                new: Blob {
                    sha256: e.sha256.clone(),
                    size: e.size,
                },
                old: e.old.clone(),
            });
        }
    }
    counts.will_put = puts.len();
    counts.replaces = puts.iter().filter(|p| p.old.is_some()).count();
    counts.kept = if options.replace_different {
        0
    } else {
        counts.different
    };
    let bytes_new = puts.iter().map(|p| p.new.size).sum();
    Plan {
        entries,
        left_out: left,
        counts,
        puts,
        bytes_new,
    }
}

/// One plain sentence about the comparison, said before anything is written.
pub fn sentence(counts: &Counts, options: Options) -> String {
    let files = |n: usize| {
        if n == 1 {
            "1 file".to_string()
        } else {
            format!("{n} files")
        }
    };
    if counts.total == 0 {
        return "Your folder has no files this app can put on a card.".to_string();
    }
    if counts.will_put == 0 {
        let mut text = if counts.total == 1 {
            "Your file is already on this card.".to_string()
        } else {
            format!("All {} are already on this card.", files(counts.total))
        };
        if counts.kept > 0 {
            text = format!(
                "{} of your {} are already on this card; {} on the card differ from yours and are kept as they are.",
                counts.same,
                files(counts.total),
                files(counts.kept)
            );
        }
        return text;
    }
    let mut text = format!("This puts {} on the card", files(counts.will_put));
    if counts.replaces > 0 {
        text.push_str(&format!(
            " ({} replace{} a different file, saved first)",
            counts.replaces,
            if counts.replaces == 1 { "s" } else { "" }
        ));
    }
    text.push('.');
    if counts.same > 0 {
        text.push_str(&format!(" {} already there.", files(counts.same)));
    }
    if counts.kept > 0 && !options.replace_different {
        text.push_str(&format!(
            " {} on the card differ from yours and are kept.",
            files(counts.kept)
        ));
    }
    text
}

/// The hash that is the confirmation: the card, the choice and the exact bytes of every file before and after.
pub fn plan_hash(card: &CardIdentity, options: Options, puts: &[PutSpec]) -> String {
    let canonical = serde_json::json!({
        "card": card,
        "replace_different": options.replace_different,
        "puts": puts.iter().map(|p| serde_json::json!({
            "path": p.path,
            "old": p.old.as_ref().map(|b| b.sha256.clone()),
            "new": p.new.sha256,
        })).collect::<Vec<_>>(),
    });
    let sha = carewrite::sha256_bytes(canonical.to_string().as_bytes());
    format!("{PLAN_PREFIX}{}", &sha[..24])
}

/// What was kept on this computer between the plan and the apply: the folder, the choice and the files (to plan again, and to finish a
/// stopped run from the same files).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPlan {
    pub version: u32,
    pub plan_hash: String,
    pub card: CardIdentity,
    pub folder: String,
    pub options: Options,
    pub created_at: String,
    pub puts: Vec<PutSpec>,
}

impl SavedPlan {
    pub fn path(plans_root: &Path, hash: &str) -> PathBuf {
        plans_root.join(format!("{hash}.json"))
    }

    pub fn save(&self, plans_root: &Path) -> Result<(), String> {
        fs::create_dir_all(plans_root).map_err(|e| format!("the plan could not be saved: {e}"))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        utils::atomic_write(&Self::path(plans_root, &self.plan_hash), text.as_bytes())
            .map_err(|e| format!("the plan could not be saved: {e}"))
    }

    pub fn load(plans_root: &Path, hash: &str) -> Result<Self, String> {
        if !hash.starts_with(PLAN_PREFIX) || hash.contains(['/', '\\', '.']) {
            return Err("that is not the hash of a plan for your own files".to_string());
        }
        let text = fs::read_to_string(Self::path(plans_root, hash)).map_err(|_| {
            "there is no saved plan for your own files with that hash on this computer".to_string()
        })?;
        serde_json::from_str(&text).map_err(|e| format!("the saved plan is not readable: {e}"))
    }
}

/// Makes the staging folder for a plan's files (on this computer) from the folder, checking every file against the hash the plan promised, and
/// returns the sealed manifest: one `Put` per file with the card's old bytes as the identity check the writer makes before it writes.
pub fn build_stage(
    stage: &carewrite::StageDir,
    library_root: &Path,
    card: &CardIdentity,
    plan_hash: &str,
    puts: &[PutSpec],
    now: &str,
) -> Result<carewrite::StageManifest, String> {
    stage.reset()?;
    let mut ops = Vec::new();
    for p in puts {
        let relative = utils::safe_relative_path(&p.rel).map_err(|e| e.to_string())?;
        let source = library_root.join(relative);
        let target = stage.file_path(&p.path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("the staging folder could not be made: {e}"))?;
        }
        fs::copy(&source, &target)
            .map_err(|e| format!("{} could not be copied from your folder: {e}", p.rel))?;
        let staged = carewrite::sha256_file(&target).map_err(|e| e.to_string())?;
        if staged != p.new {
            return Err(format!(
                "{} was changed in your folder after the plan was made",
                p.rel
            ));
        }
        ops.push(carewrite::Op::Put {
            path: p.path.clone(),
            item: ITEM_ID.to_string(),
            stage_file: p.path.clone(),
            new: p.new.clone(),
            old: p.old.clone(),
            mode: "G".to_string(),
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
        notes: vec![
            "Your own files (themes, boot pictures, scripts and homebrew from your folder)."
                .to_string(),
        ],
        steps: vec![
            serde_json::json!({"id": ITEM_ID, "name": "your own files", "kind": "own_files"}),
        ],
        stage_hash: String::new(),
    }
    .seal();
    stage.save_manifest(&manifest)?;
    Ok(manifest)
}

/// What reading the files back from the card found.
#[derive(Debug, Clone, Serialize)]
pub struct Verify {
    pub ok: bool,
    pub checked: usize,
    pub files: Vec<VerifiedFile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifiedFile {
    pub path: String,
    pub expected_sha256: String,
    pub found_sha256: Option<String>,
    pub same: bool,
}

/// Reads every planned file back from the card and compares its hash with what the plan promised.
pub fn verify(card_root: &Path, puts: &[PutSpec]) -> Verify {
    let files: Vec<VerifiedFile> = puts
        .iter()
        .map(|p| {
            let found = carewrite::sha256_file(&card_root.join(&p.path))
                .ok()
                .map(|b| b.sha256);
            VerifiedFile {
                path: p.path.clone(),
                expected_sha256: p.new.sha256.clone(),
                same: found.as_deref() == Some(p.new.sha256.as_str()),
                found_sha256: found,
            }
        })
        .collect();
    Verify {
        ok: files.iter().all(|f| f.same),
        checked: files.len(),
        files,
    }
}

// ---------------------------------------------------------------------------------------------
// The other direction: save what is on the card into the folder

/// Where on a card files are looked for to save into the folder: the things the person adds themselves, not what this app installs.
fn saved_place(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("themes/")
        || lower.starts_with("scripts/")
        || lower == "bootloader/bootlogo.bmp"
        || lower.starts_with("bootloader/res/")
}

/// One card file set against the folder.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SaveEntry {
    /// Path on the card.
    pub path: String,
    /// Where it goes in the folder (the folder's own spelling of folders it already has).
    pub rel: String,
    pub kind: Kind,
    pub size: u64,
    pub sha256: String,
    /// `Missing`: the folder does not have it (it is added). `Same`: it already has it. `Different`: it has it with other bytes (kept).
    pub state: State,
}

/// The files of the places on a card, set against the folder.
pub fn save_compare(card_root: &Path, library_root: &Path) -> Vec<SaveEntry> {
    let mut out = Vec::new();
    for entry in WalkDir::new(card_root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(path) = entry.path().strip_prefix(card_root) else {
            continue;
        };
        let path = path.to_string_lossy().replace('\\', "/");
        if !saved_place(&path)
            || is_junk(&entry.file_name().to_string_lossy())
            || utils::safe_relative_path(&path).is_err()
        {
            continue;
        }
        let Ok(blob) = carewrite::sha256_file(entry.path()) else {
            continue;
        };
        let head = read_head(entry.path()).unwrap_or_default();
        let kind = sniff(&path, &head);
        if content_disagrees(&path, kind).is_some() {
            continue;
        }
        let rel = resolve_spelling(library_root, &path);
        let state = match carewrite::sha256_file(&library_root.join(&rel)) {
            Err(_) => State::Missing,
            Ok(b) if b.sha256 == blob.sha256 => State::Same,
            Ok(_) => State::Different,
        };
        out.push(SaveEntry {
            path,
            rel,
            kind,
            size: blob.size,
            sha256: blob.sha256,
            state,
        });
    }
    out
}

/// The hash of a save plan: which card, and the exact bytes of every file that would be added.
pub fn save_hash(card: &CardIdentity, entries: &[SaveEntry]) -> String {
    let canonical = serde_json::json!({
        "card": card,
        "adds": entries.iter().filter(|e| e.state == State::Missing).map(|e| serde_json::json!({
            "path": e.path, "rel": e.rel, "sha256": e.sha256,
        })).collect::<Vec<_>>(),
    });
    let sha = carewrite::sha256_bytes(canonical.to_string().as_bytes());
    format!("ownsave-{}", &sha[..24])
}

/// Copies the files the folder does not have into the folder (each under a temporary name, hash-checked, then renamed); never replaces one.
/// Returns the paths added.
pub fn save_apply(
    card_root: &Path,
    library_root: &Path,
    entries: &[SaveEntry],
) -> Result<Vec<String>, String> {
    let mut added = Vec::new();
    for e in entries.iter().filter(|e| e.state == State::Missing) {
        let relative = utils::safe_relative_path(&e.rel).map_err(|x| x.to_string())?;
        let target = library_root.join(relative);
        if target.exists() {
            continue;
        }
        let source = card_root.join(utils::safe_relative_path(&e.path).map_err(|x| x.to_string())?);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|x| format!("the folder {} could not be made: {x}", parent.display()))?;
        }
        let temp = target.with_extension("saving.tmp");
        fs::copy(&source, &temp)
            .map_err(|x| format!("{} could not be copied from the card: {x}", e.path))?;
        let blob = carewrite::sha256_file(&temp).map_err(|x| x.to_string())?;
        if blob.sha256 != e.sha256 {
            let _ = fs::remove_file(&temp);
            return Err(format!(
                "{} changed on the card while it was being copied",
                e.path
            ));
        }
        fs::rename(&temp, &target)
            .map_err(|x| format!("{} could not be put in your folder: {x}", e.rel))?;
        added.push(e.path.clone());
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A folder in the temporary folder, removed when it goes out of scope.
    pub(crate) struct Dir {
        pub root: PathBuf,
    }

    impl Dir {
        pub fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "switch-sd-mgr-ownfiles-{name}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        pub fn put(&self, path: &str, bytes: &[u8]) {
            let full = self.root.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, bytes).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    const THEME: &[u8] = b"Yaz0\0\x01\0\0 a theme";
    const SCRIPT: &[u8] = b"#REQUIRE SD\nexit()\n";

    fn bmp() -> Vec<u8> {
        let mut b = vec![0u8; 80];
        b[0] = b'B';
        b[1] = b'M';
        b
    }

    fn nro() -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[16..20].copy_from_slice(b"NRO0");
        b
    }

    fn identity() -> CardIdentity {
        CardIdentity {
            label: "SWITCHTEST".to_string(),
            size_bytes: 1,
            model: None,
        }
    }

    #[test]
    fn a_file_is_known_by_its_content_not_its_name() {
        assert_eq!(sniff("themes/a.nxtheme", THEME), Kind::Theme);
        assert_eq!(sniff("themes/renamed.bin", THEME), Kind::Theme);
        assert_eq!(sniff("bootloader/bootlogo.bmp", &bmp()), Kind::BootPicture);
        assert_eq!(sniff("switch/x.nro", &nro()), Kind::App);
        assert_eq!(sniff("scripts/a.te", SCRIPT), Kind::Script);
        assert_eq!(sniff("scripts/other.txt", SCRIPT), Kind::Script);
        assert_eq!(sniff("scripts/a.te", b"\0\x01binary"), Kind::Other);
        assert_eq!(
            sniff("bootloader/payloads/x.bin", b"\x01\x02\x03"),
            Kind::Payload
        );
        assert_eq!(sniff("switch/readme.txt", b"hello"), Kind::Other);
        assert_eq!(sniff("switch/empty", b""), Kind::Other);
    }

    #[test]
    fn only_the_listed_places_take_files_and_the_rest_is_said_once() {
        for (rel, dest) in [
            ("Themes/ThemezerNX/a.nxtheme", "themes/ThemezerNX/a.nxtheme"),
            ("scripts/a.te", "scripts/a.te"),
            ("bootloader/bootlogo.bmp", "bootloader/bootlogo.bmp"),
            (
                "Bootloader/Res/background.bmp",
                "bootloader/res/background.bmp",
            ),
            (
                "switch/appstore/.appstore.nro.star",
                "switch/appstore/.appstore.nro.star",
            ),
            ("config/x/y.ini", "config/x/y.ini"),
        ] {
            assert_eq!(destination(rel).unwrap(), dest, "{rel}");
        }
        for (rel, code) in [
            ("Nintendo/Contents/x", "protected"),
            ("emuMMC/RAW1/x", "protected"),
            ("switch/switch-sd-mgr/installed.json", "ours"),
            ("bootloader/hekate_ipl.ini", "boot_menu"),
            ("bootloader/sys/nyx.bin", "hekate"),
            ("bootloader/nyx.ini", "hekate"),
            ("bootloader/other/x", "not_placed"),
            ("atmosphere/contents/0100/exefs.nsp", "not_placed"),
            ("README.md", "not_placed"),
            ("Games/x.nsp", "not_placed"),
        ] {
            assert_eq!(destination(rel).unwrap_err().0, code, "{rel}");
        }
    }

    #[test]
    fn the_folder_is_read_and_a_file_that_says_one_thing_and_is_another_is_left_out() {
        let lib = Dir::new("scan");
        lib.put("Themes/ok.nxtheme", THEME);
        lib.put("Themes/fake.nxtheme", b"this is not a theme");
        lib.put("scripts/a.te", SCRIPT);
        lib.put("scripts/b.te", b"\0\x01\x02");
        lib.put("bootloader/bootlogo.bmp", &bmp());
        lib.put("bootloader/res/bad.bmp", b"not a picture");
        lib.put("switch/tool.nro", &nro());
        lib.put("switch/fake.nro", b"no");
        lib.put("emuMMC/x", b"x");
        lib.put("Thumbs.db", b"junk");
        lib.put("bootloader/hekate_ipl.ini", b"[config]");
        let library = scan(&lib.root);
        let ok: Vec<&str> = library.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(
            ok,
            [
                "Themes/ok.nxtheme",
                "bootloader/bootlogo.bmp",
                "scripts/a.te",
                "switch/tool.nro"
            ]
        );
        let kinds: Vec<Kind> = library.files.iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Theme, Kind::BootPicture, Kind::Script, Kind::App]
        );
        let mut codes: Vec<(&str, &str)> = library
            .left_out
            .iter()
            .map(|l| (l.path.as_str(), l.code.as_str()))
            .collect();
        codes.sort();
        assert_eq!(
            codes,
            [
                ("Themes/fake.nxtheme", "not_a_theme"),
                ("bootloader/hekate_ipl.ini", "boot_menu"),
                ("bootloader/res/bad.bmp", "not_a_picture"),
                ("emuMMC/x", "protected"),
                ("scripts/b.te", "not_a_script"),
                ("switch/fake.nro", "not_an_app"),
            ]
        );
        for l in &library.left_out {
            assert!(
                !l.what_happened.is_empty() && !l.still_safe.is_empty() && !l.what_to_do.is_empty(),
                "{}",
                l.path
            );
        }
        assert!(!scan(&lib.root.join("missing")).exists);
    }

    #[test]
    fn a_link_in_the_folder_is_never_followed() {
        #[cfg(unix)]
        {
            let lib = Dir::new("link");
            lib.put("scripts/real.te", SCRIPT);
            std::os::unix::fs::symlink(
                lib.root.join("scripts/real.te"),
                lib.root.join("scripts/link.te"),
            )
            .unwrap();
            let library = scan(&lib.root);
            assert_eq!(library.files.len(), 1);
            assert_eq!(library.left_out[0].code, "link");
        }
    }

    #[test]
    fn folder_names_match_the_card_without_regard_to_case() {
        let card = Dir::new("case-card");
        card.put("themes/ThemezerNX/Home Menu/a.nxtheme", THEME);
        assert_eq!(
            resolve_spelling(&card.root, "themes/themezernx/home menu/a.nxtheme"),
            "themes/ThemezerNX/Home Menu/a.nxtheme"
        );
        // What the card does not have keeps the folder's spelling, from the first missing part on.
        assert_eq!(
            resolve_spelling(&card.root, "themes/New Folder/x.nxtheme"),
            "themes/New Folder/x.nxtheme"
        );
        assert_eq!(resolve_spelling(&card.root, "scripts/a.te"), "scripts/a.te");
    }

    fn fixture() -> (Dir, Dir) {
        let lib = Dir::new("lib");
        lib.put("Themes/ThemezerNX/same.nxtheme", THEME);
        lib.put("Themes/ThemezerNX/new.nxtheme", b"Yaz0 brand new theme");
        lib.put(
            "Themes/ThemezerNX/changed.nxtheme",
            b"Yaz0 the folder's version",
        );
        lib.put("scripts/a.te", SCRIPT);
        let card = Dir::new("card");
        card.put("themes/ThemezerNX/same.nxtheme", THEME);
        card.put(
            "themes/ThemezerNX/changed.nxtheme",
            b"Yaz0 the card's version",
        );
        card.put("themes/ThemezerNX/only-on-card.nxtheme", b"Yaz0 only here");
        (lib, card)
    }

    #[test]
    fn the_folder_is_set_against_the_card_and_a_different_file_is_kept_by_default() {
        let (lib, card) = fixture();
        let library = scan(&lib.root);
        let plan = make_plan(&library, &card.root, Options::default());
        let by: Vec<(&str, State)> = plan
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.state))
            .collect();
        assert_eq!(
            by,
            [
                ("themes/ThemezerNX/changed.nxtheme", State::Different),
                ("themes/ThemezerNX/new.nxtheme", State::Missing),
                ("themes/ThemezerNX/same.nxtheme", State::Same),
                ("scripts/a.te", State::Missing),
            ]
        );
        assert_eq!(
            plan.counts,
            Counts {
                total: 4,
                same: 1,
                missing: 2,
                different: 1,
                left_out: 0,
                will_put: 2,
                replaces: 0,
                kept: 1
            }
        );
        assert_eq!(
            plan.puts
                .iter()
                .map(|p| p.path.as_str())
                .collect::<Vec<_>>(),
            ["themes/ThemezerNX/new.nxtheme", "scripts/a.te"]
        );
        let said = sentence(&plan.counts, Options::default());
        assert!(
            said.contains("2 files")
                && said.contains("1 file already there")
                && said.contains("kept"),
            "{said}"
        );
        // Ticking "replace" puts the different one too, saved first.
        let replace = make_plan(
            &library,
            &card.root,
            Options {
                replace_different: true,
            },
        );
        assert_eq!(replace.counts.will_put, 3);
        assert_eq!(replace.counts.replaces, 1);
        assert_eq!(replace.counts.kept, 0);
        assert!(replace.puts.iter().any(|p| p.old.is_some()));
        assert!(
            sentence(
                &replace.counts,
                Options {
                    replace_different: true
                }
            )
            .contains("replace")
        );
    }

    #[test]
    fn a_card_that_is_already_current_says_so_and_has_nothing_to_write() {
        let lib = Dir::new("lib2");
        lib.put("scripts/a.te", SCRIPT);
        let card = Dir::new("card2");
        card.put("scripts/a.te", SCRIPT);
        let plan = make_plan(&scan(&lib.root), &card.root, Options::default());
        assert!(!plan.executable());
        assert_eq!(
            sentence(&plan.counts, Options::default()),
            "Your file is already on this card."
        );
    }

    #[test]
    fn the_plan_hash_changes_with_the_card_the_choice_and_every_byte() {
        let (lib, card) = fixture();
        let library = scan(&lib.root);
        let a = make_plan(&library, &card.root, Options::default());
        let h = plan_hash(&identity(), Options::default(), &a.puts);
        assert!(h.starts_with(PLAN_PREFIX));
        assert_eq!(h, plan_hash(&identity(), Options::default(), &a.puts));
        let other_card = CardIdentity {
            label: "OTHER".into(),
            ..identity()
        };
        assert_ne!(h, plan_hash(&other_card, Options::default(), &a.puts));
        let b = make_plan(
            &library,
            &card.root,
            Options {
                replace_different: true,
            },
        );
        assert_ne!(
            h,
            plan_hash(
                &identity(),
                Options {
                    replace_different: true
                },
                &b.puts
            )
        );
        lib.put("scripts/a.te", b"#REQUIRE SD\nexit(1)\n");
        let c = make_plan(&scan(&lib.root), &card.root, Options::default());
        assert_ne!(h, plan_hash(&identity(), Options::default(), &c.puts));
    }

    #[test]
    fn the_stage_holds_exactly_the_planned_files_and_a_changed_file_is_refused() {
        let (lib, card) = fixture();
        let plan = make_plan(&scan(&lib.root), &card.root, Options::default());
        let stage_dir = Dir::new("stage");
        let stage = carewrite::StageDir::new(stage_dir.root.join("s"));
        let manifest =
            build_stage(&stage, &lib.root, &identity(), "own-x", &plan.puts, "now").unwrap();
        assert_eq!(manifest.ops.len(), 2);
        assert!(stage.load().is_ok());
        assert_eq!(
            fs::read(stage.file_path("scripts/a.te").unwrap()).unwrap(),
            SCRIPT
        );
        // A file changed in the folder after the plan is refused, not staged.
        lib.put("scripts/a.te", b"#REQUIRE SD\nsomething else\n");
        let error =
            build_stage(&stage, &lib.root, &identity(), "own-x", &plan.puts, "now").unwrap_err();
        assert!(
            error.contains("scripts/a.te") && error.contains("changed"),
            "{error}"
        );
    }

    #[test]
    fn a_saved_plan_round_trips_and_only_its_own_kind_of_hash_loads() {
        let (lib, card) = fixture();
        let plan = make_plan(&scan(&lib.root), &card.root, Options::default());
        let hash = plan_hash(&identity(), Options::default(), &plan.puts);
        let plans = Dir::new("plans");
        let saved = SavedPlan {
            version: 1,
            plan_hash: hash.clone(),
            card: identity(),
            folder: lib.root.to_string_lossy().to_string(),
            options: Options::default(),
            created_at: "now".into(),
            puts: plan.puts.clone(),
        };
        saved.save(&plans.root).unwrap();
        let loaded = SavedPlan::load(&plans.root, &hash).unwrap();
        assert_eq!(loaded.puts, plan.puts);
        assert!(SavedPlan::load(&plans.root, "boot-abc").is_err());
        assert!(SavedPlan::load(&plans.root, "own-../x").is_err());
        assert!(SavedPlan::load(&plans.root, "own-missing").is_err());
    }

    #[test]
    fn reading_back_names_a_file_that_is_not_what_the_plan_promised() {
        let (lib, card) = fixture();
        let plan = make_plan(&scan(&lib.root), &card.root, Options::default());
        // Nothing written yet: every file is missing.
        let before = verify(&card.root, &plan.puts);
        assert!(!before.ok && before.files.iter().all(|f| f.found_sha256.is_none()));
        for p in &plan.puts {
            let bytes = fs::read(lib.root.join(&p.rel)).unwrap();
            card.put(&p.path, &bytes);
        }
        let after = verify(&card.root, &plan.puts);
        assert!(after.ok);
        assert_eq!(after.checked, 2);
        card.put("scripts/a.te", b"changed");
        assert!(!verify(&card.root, &plan.puts).ok);
    }

    /// Every file of a folder with its hash, to compare two states byte for byte.
    fn snapshot(root: &Path) -> std::collections::BTreeMap<String, String> {
        let mut map = std::collections::BTreeMap::new();
        for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            let rel = entry
                .path()
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel.is_empty() {
                continue;
            }
            if entry.file_type().is_file() {
                map.insert(rel, carewrite::sha256_file(entry.path()).unwrap().sha256);
            } else {
                map.insert(rel, "dir".to_string());
            }
        }
        map
    }

    #[test]
    fn applying_puts_exactly_the_planned_files_reads_back_and_undo_restores_the_card_byte_for_byte()
    {
        let (lib, card) = fixture();
        let plans = Dir::new("e2e");
        let dirs = carewrite::CareDirs {
            plans_root: plans.root.join("plans"),
            downloads_root: plans.root.join("downloads"),
            stage_root: plans.root.join("stage"),
            backup_root: plans.root.join("backups"),
        };
        let handle = carewrite::CardHandle {
            identity: identity(),
            mount: card.root.clone(),
            is_main: false,
            kind: "switch_card".to_string(),
            free_bytes: Some(1 << 40),
        };
        let wc = carewrite::WritableCard::open(&handle).unwrap();
        let before = snapshot(&card.root);
        // Replace the different one too, so the undo has an old file to put back.
        let options = Options {
            replace_different: true,
        };
        let plan = make_plan(&scan(&lib.root), wc.root(), options);
        assert_eq!(plan.puts.len(), 3);
        let hash = plan_hash(&identity(), options, &plan.puts);
        let stage = carewrite::StageDir::new(dirs.stage_dir(&hash));
        build_stage(&stage, &lib.root, &identity(), &hash, &plan.puts, "now").unwrap();
        let outcome =
            carewrite::apply(&wc, &stage, &dirs, &carewrite::Hooks::none(), &mut |_| {}).unwrap();
        assert_eq!(outcome.files_written, 3);
        assert!(verify(wc.root(), &plan.puts).ok);
        // The card now has every one of the folder's files, byte for byte, and what the card alone had is untouched.
        let again = make_plan(&scan(&lib.root), wc.root(), options);
        assert!(!again.executable(), "{:?}", again.counts);
        assert_eq!(again.counts.same, 4);
        assert_eq!(
            fs::read(card.root.join("themes/ThemezerNX/only-on-card.nxtheme")).unwrap(),
            b"Yaz0 only here"
        );
        assert_eq!(
            fs::read(card.root.join("themes/ThemezerNX/changed.nxtheme")).unwrap(),
            b"Yaz0 the folder's version"
        );
        // The run is of this kind, and Undo puts everything back exactly.
        let record = carewrite::RunRecord::load(&dirs, &outcome.run).unwrap();
        assert!(record.plan_hash.starts_with(PLAN_PREFIX));
        carewrite::undo_run(
            &wc,
            &dirs,
            &outcome.run,
            &carewrite::Hooks::none(),
            &mut |_| {},
        )
        .unwrap();
        // The writer's own journal folder lives under `switch/`; once the run is undone that folder is empty (remove_dir refuses a folder with anything in it).
        if !before.contains_key("switch") {
            fs::remove_dir(card.root.join("switch")).unwrap();
        }
        assert_eq!(snapshot(&card.root), before);
    }

    #[test]
    fn saving_what_is_on_the_card_adds_new_files_and_never_replaces_one() {
        let card = Dir::new("save-card");
        card.put("themes/ThemezerNX/Smash.nxtheme", b"Yaz0 smash");
        card.put("themes/ThemezerNX/mine.nxtheme", b"Yaz0 the card's");
        card.put("scripts/a.te", SCRIPT);
        card.put("bootloader/bootlogo.bmp", &bmp());
        card.put("bootloader/payloads/fusee.bin", b"\x01\x02");
        card.put("switch/tool.nro", &nro());
        card.put("Games/x.nsp", b"nsp");
        let lib = Dir::new("save-lib");
        lib.put("Themes/ThemezerNX/mine.nxtheme", b"Yaz0 the folder's");
        lib.put("scripts/a.te", SCRIPT);
        let entries = save_compare(&card.root, &lib.root);
        let by: Vec<(&str, &str, State)> = entries
            .iter()
            .map(|e| (e.path.as_str(), e.rel.as_str(), e.state))
            .collect();
        assert_eq!(
            by,
            [
                (
                    "bootloader/bootlogo.bmp",
                    "bootloader/bootlogo.bmp",
                    State::Missing
                ),
                ("scripts/a.te", "scripts/a.te", State::Same),
                (
                    "themes/ThemezerNX/Smash.nxtheme",
                    "Themes/ThemezerNX/Smash.nxtheme",
                    State::Missing
                ),
                (
                    "themes/ThemezerNX/mine.nxtheme",
                    "Themes/ThemezerNX/mine.nxtheme",
                    State::Different
                ),
            ]
        );
        let hash = save_hash(&identity(), &entries);
        assert!(hash.starts_with("ownsave-"));
        let added = save_apply(&card.root, &lib.root, &entries).unwrap();
        assert_eq!(
            added,
            ["bootloader/bootlogo.bmp", "themes/ThemezerNX/Smash.nxtheme"]
        );
        assert_eq!(
            fs::read(lib.root.join("Themes/ThemezerNX/mine.nxtheme")).unwrap(),
            b"Yaz0 the folder's"
        );
        assert_eq!(
            fs::read(lib.root.join("Themes/ThemezerNX/Smash.nxtheme")).unwrap(),
            b"Yaz0 smash"
        );
        assert!(!lib.root.join("switch").exists() && !lib.root.join("Games").exists());
        // Run again: nothing new.
        assert!(
            save_compare(&card.root, &lib.root)
                .iter()
                .all(|e| e.state != State::Missing)
        );
    }
}
