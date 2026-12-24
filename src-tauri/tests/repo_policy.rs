// ./src-tauri/tests/repo_policy.rs
//! Repository policy guard (runs in `cargo test --all-targets`, so in CI and in scripts/Run-Tests.ps1).
//!
//! Policy (docs/PRODUCT_DESIGN.md section 3): the shipped product is Rust (plus the TypeScript front end).
//! * No Python anywhere in the repository (`.py`, notebooks, or a `python` shebang).
//! * Shell, batch and PowerShell scripts exist only for building and packaging (`scripts/`, `Build.bat`,
//!   `.github/`). Everything operational lives in the Rust binary: card access, the passwordless helper,
//!   the labs, the image tools. There is no exception list.
//!
//! The walk skips build output and local scratch (`node_modules`, `target`, `scratch`, `.git`, `dist`).
#![allow(clippy::pedantic)]
use std::path::{Path, PathBuf};

const SKIPPED_DIRS: [&str; 7] = [
    "node_modules",
    "target",
    "scratch",
    ".git",
    "dist",
    "gen",
    "coverage",
];

/// Permanent script locations (build and packaging only). A trailing `/` allows everything below it.
const BUILD_SCRIPTS: [&str; 3] = ["scripts/", "Build.bat", ".github/"];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has a parent")
        .to_path_buf()
}

/// Root-level folders that `.gitignore` excludes (`/Reference/`, `/scratch/` ...): local material that is
/// not part of the repository, so the policy does not apply to it. Only simple `/name/` entries count.
fn ignored_root_dirs(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join(".gitignore"))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter_map(|line| {
            let name = line.strip_prefix('/')?.strip_suffix('/')?;
            (!name.is_empty() && !name.contains(['/', '*', '?', '!'])).then(|| name.to_string())
        })
        .collect()
}

fn walk(dir: &Path, root: &Path, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(&path, root, found);
            }
        } else if kind.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            found.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn all_files() -> Vec<String> {
    let root = repo_root();
    let ignored = ignored_root_dirs(&root);
    let mut found = Vec::new();
    walk(&root, &root, &mut found);
    found.retain(|f| {
        f.split_once('/')
            .is_none_or(|(top, _)| !ignored.iter().any(|i| i == top))
    });
    found.sort();
    found
}

fn is_python(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.ends_with(".py") || lower.ends_with(".pyw") || lower.ends_with(".ipynb")
}

fn is_script(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    [".sh", ".bash", ".zsh", ".bat", ".cmd", ".ps1"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn is_build_script(rel: &str) -> bool {
    BUILD_SCRIPTS.iter().any(|entry| {
        if entry.ends_with('/') {
            rel.starts_with(entry)
        } else {
            rel == *entry
        }
    })
}

/// First line of a text file, for shebang checks (binary or unreadable files yield "").
fn first_line(rel: &str) -> String {
    let Ok(bytes) = std::fs::read(repo_root().join(rel)) else {
        return String::new();
    };
    let head = &bytes[..bytes.len().min(200)];
    String::from_utf8_lossy(head)
        .lines()
        .next()
        .unwrap_or("")
        .to_string()
}

#[test]
fn no_python_anywhere_in_the_repository() {
    let files = all_files();
    let python: Vec<&String> = files.iter().filter(|f| is_python(f)).collect();
    assert!(
        python.is_empty(),
        "Python is not allowed in this repository (docs/PRODUCT_DESIGN.md section 3). Port each file to Rust \
         (a core module in src-tauri/src/core plus a CLI command in src-tauri/src/main.rs), then delete it: \
         {python:?}"
    );
    // A script without a Python extension can still be Python.
    let shebang: Vec<&String> = files
        .iter()
        .filter(|f| !f.contains('.') || is_script(f))
        .filter(|f| first_line(f).starts_with("#!") && first_line(f).contains("python"))
        .collect();
    assert!(
        shebang.is_empty(),
        "scripts with a python shebang are not allowed; port them to Rust and delete them: {shebang:?}"
    );
}

#[test]
fn scripts_exist_only_for_building_and_packaging() {
    let stray: Vec<String> = all_files()
        .into_iter()
        .filter(|f| is_script(f) && !is_build_script(f))
        .collect();
    assert!(
        stray.is_empty(),
        "shell, batch and PowerShell scripts are only allowed for building and packaging (under {BUILD_SCRIPTS:?}). \
         Move this logic into the Rust binary (a CLI command in src-tauri/src/main.rs, so it works the same on \
         Linux, Windows and macOS). Found: {stray:?}"
    );
}

#[test]
fn the_build_script_locations_still_exist() {
    // A stale entry would silently allow a future script in a place that is no longer a build folder.
    let root = repo_root();
    for entry in BUILD_SCRIPTS {
        assert!(
            root.join(entry.trim_end_matches('/')).exists(),
            "build script location {entry} no longer exists: remove it from BUILD_SCRIPTS"
        );
    }
}

#[test]
fn the_removed_card_tools_stay_removed() {
    // The shell and Python card tools were ported to the Rust binary (see tools/README.md for where each
    // went). Nothing may come back under tools/, whatever its extension.
    let back: Vec<String> = all_files()
        .into_iter()
        .filter(|f| f.starts_with("tools/") && f != "tools/README.md")
        .collect();
    assert!(
        back.is_empty(),
        "tools/ holds only its README now: implement the feature as a command of the Rust binary instead: {back:?}"
    );
}

#[test]
fn code_help_and_docs_never_point_at_the_removed_tools() {
    // The legacy helper and its scripts are gone: anything that still names them would send a person to
    // a file that does not exist. tools/README.md alone lists them, as the map to their replacements.
    let root = repo_root();
    let needles = [
        "tools/card",
        "install-sudo-helpers",
        "switch-sd-mgr-apply-delta",
        "/usr/local/sbin",
    ];
    let mut hits = Vec::new();
    for f in all_files() {
        let scanned = f.starts_with("src-tauri/src/")
            || f.starts_with("src/")
            || f.starts_with(".claude/")
            || f.starts_with("scripts/")
            || (f.starts_with("docs/") && f != "docs/UPDATE_AUDIT.md")
            || ["README.md", "AGENTS.md", "CLAUDE.md"].contains(&f.as_str());
        if !scanned {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        for needle in needles {
            if text.contains(needle) {
                hits.push(format!("{f}: `{needle}`"));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "these still point at the removed card tools or the legacy helper (use `delta-apply` and `helper-install`): {hits:?}"
    );
}

#[test]
fn gitignored_root_folders_are_outside_the_policy() {
    // `/Reference/` (the retired Python app) and similar local folders are listed in .gitignore.
    let ignored = ignored_root_dirs(&repo_root());
    assert!(ignored.iter().any(|d| d == "scratch" || d == "Reference"));
    assert!(
        all_files().iter().all(|f| !f.starts_with("scratch/")),
        "ignored folders must not be scanned"
    );
}

#[test]
fn the_guard_recognises_what_it_forbids() {
    assert!(is_script("tools/lab/capture.sh"));
    assert!(is_script("x/y/Run.PS1"));
    assert!(!is_script("src/main.rs"));
    assert!(is_python("tools/lab/diff-capture.py"));
    assert!(!is_python("docs/FORMATS.md"));
    assert!(is_build_script("scripts/build.ps1"));
    assert!(is_build_script("Build.bat"));
    assert!(!is_build_script("tools/lab/capture.sh"));
    assert!(!is_build_script("Build.bat.old"));
}

/// Where the architecture index applies: source, tests, scripts, tools, docs, CI and agent configuration.
const INDEXED_PREFIXES: [&str; 8] = [
    "src-tauri/src/",
    "src-tauri/tests/",
    "src/",
    "scripts/",
    "tools/",
    "docs/",
    ".github/",
    ".claude/",
];
const INDEXED_ROOT_FILES: [&str; 10] = [
    "AGENTS.md",
    "CLAUDE.md",
    "Makefile",
    "Build.bat",
    "package.json",
    "eslint.config.js",
    "vite.config.ts",
    "vitest.config.ts",
    "rust-toolchain.toml",
    "src-tauri/Cargo.toml",
];

fn is_indexed(rel: &str) -> bool {
    let binary = [".png", ".ico", ".icns", ".svg", ".woff", ".woff2", ".lock"];
    if binary.iter().any(|e| rel.ends_with(e)) {
        return false;
    }
    INDEXED_PREFIXES.iter().any(|p| rel.starts_with(p)) || INDEXED_ROOT_FILES.contains(&rel)
}

/// The file paths named in the index, written as `` `path` `` in the first column of a table row.
fn indexed_paths(doc: &str) -> Vec<String> {
    doc.lines()
        .filter_map(|l| l.strip_prefix("| `"))
        .filter_map(|l| l.split_once("` |").map(|(p, _)| p.to_string()))
        .collect()
}

#[test]
fn every_source_file_is_in_the_architecture_index() {
    let doc = std::fs::read_to_string(repo_root().join("docs/ARCHITECTURE.md"))
        .expect("docs/ARCHITECTURE.md must exist");
    let listed = indexed_paths(&doc);
    let missing: Vec<String> = all_files()
        .into_iter()
        .filter(|f| is_indexed(f) && !listed.contains(f))
        .collect();
    assert!(
        missing.is_empty(),
        "add these files to docs/ARCHITECTURE.md (a row with what the file does): {missing:?}"
    );
}

#[test]
fn the_architecture_index_lists_no_deleted_files() {
    let doc = std::fs::read_to_string(repo_root().join("docs/ARCHITECTURE.md"))
        .expect("docs/ARCHITECTURE.md must exist");
    let stale: Vec<String> = indexed_paths(&doc)
        .into_iter()
        .filter(|p| !repo_root().join(p).exists())
        .collect();
    assert!(
        stale.is_empty(),
        "these files are listed in docs/ARCHITECTURE.md but no longer exist: {stale:?}"
    );
}

/// The refusal to write the main card is ONE switch (`core/guard.rs`, owner decision 1 in docs/DESIGN_SD_CARE.md section 21):
/// no write path compares the main card's label itself. The two files that still compare it only READ: `lab.rs` refuses to
/// capture the main card as a lab card, and `clonescan.rs` marks a clone's source as the main card (it is only read).
#[test]
fn the_main_card_refusal_is_decided_in_one_place() {
    let read_only = [
        "src-tauri/src/core/lab.rs",
        "src-tauri/src/core/clonescan.rs",
    ];
    let mut found = Vec::new();
    for rel in all_files() {
        if !rel.starts_with("src-tauri/src/")
            || !rel.ends_with(".rs")
            || rel.ends_with("core/guard.rs")
            || read_only.contains(&rel.as_str())
        {
            continue;
        }
        let text = std::fs::read_to_string(repo_root().join(&rel)).unwrap_or_default();
        for (index, line) in text.lines().enumerate() {
            if line.contains("eq_ignore_ascii_case(main_label")
                || line.contains("eq_ignore_ascii_case(MAIN_CARD_LABEL")
                || line.contains("eq_ignore_ascii_case(&req.main_label")
            {
                found.push(format!("{rel}:{}", index + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "ask core::guard (main_card_write_allowed, refuses_label, refuses_write) instead of comparing the main card's label: {found:?}"
    );
    let guard = std::fs::read_to_string(repo_root().join("src-tauri/src/core/guard.rs")).unwrap();
    assert!(
        guard.contains("pub fn main_card_write_allowed"),
        "the one switch must exist"
    );
}

/// The text of one top-level function: from its header line to the closing brace at column 0.
fn function_block(text: &str, header: &str) -> Option<String> {
    let start = text.find(header)?;
    let rest = &text[start..];
    let end = rest.find("\n}\n").map_or(rest.len(), |e| e + 3);
    Some(rest[..end].to_string())
}

/// Source text before its first `#[cfg(test)]` (the tests of a module may write freely in temporary folders).
fn production_part(text: &str) -> &str {
    text.split("\n#[cfg(test)]").next().unwrap_or(text)
}

/// "Make this card current" is the first file-level writer of the care design (docs/DESIGN_SD_CARE.md 7.5): every way to write a card
/// goes through `WritableCard::open`, which asks `core::guard`. This test fails if a public function of the writer module writes
/// without taking the gate's proof (`&WritableCard`), if a care entry point of the API forgets the gate, if the gate stops asking the
/// guard, or if the gate is opened anywhere but the one place in the API.
#[test]
fn every_care_write_entry_point_takes_the_main_card_guard() {
    let root = repo_root().join("src-tauri/src");
    let write_text =
        std::fs::read_to_string(root.join("core/carewrite.rs")).expect("core/carewrite.rs");
    let write = production_part(&write_text);
    // 1. Public functions of the writer module: only `apply` and `undo_run` may change a card, and both demand a `&WritableCard`.
    let writes = [
        "fs::rename(",
        "fs::remove_file(",
        "fs::remove_dir(",
        "fs::remove_dir_all(",
        "fs::write(",
        "fs::create_dir",
        "fs::copy(",
        "copy_hashed(",
        "OpenOptions",
        "fs::set_permissions(",
        "contents::quarantine(",
        "contents::restore(",
    ];
    let mut current: Option<(String, String)> = None;
    let mut blocks: Vec<(String, String)> = Vec::new();
    for line in write.lines() {
        let top = line.starts_with("pub fn ")
            || line.starts_with("fn ")
            || line.starts_with("pub(crate) fn ");
        if top {
            if let Some(done) = current.take() {
                blocks.push(done);
            }
            current = Some((line.to_string(), String::new()));
        } else if !line.is_empty()
            && !line.starts_with(' ')
            && !line.starts_with('}')
            && !line.starts_with(')')
            && !line.starts_with("//")
            && !line.starts_with('#')
            && let Some(done) = current.take()
        {
            blocks.push(done);
        }
        if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(done) = current.take() {
        blocks.push(done);
    }
    assert!(
        blocks.iter().any(|(h, _)| h.starts_with("pub fn apply(")),
        "the writer's apply must exist"
    );
    assert!(
        blocks
            .iter()
            .any(|(h, _)| h.starts_with("pub fn undo_run(")),
        "the writer's undo must exist"
    );
    for (header, body) in &blocks {
        let public = header.starts_with("pub ");
        let writes_something = writes.iter().any(|w| body.contains(w));
        if public && writes_something {
            let name = header.split('(').next().unwrap_or(header);
            assert!(
                name == "pub fn apply" || name == "pub fn undo_run",
                "`{header}` is public and writes: only apply and undo_run may, and they must take `&WritableCard`"
            );
        }
    }
    for name in ["pub fn apply(", "pub fn undo_run("] {
        let block = function_block(write, name).expect("the writer function");
        let signature = block.split(") ->").next().unwrap_or("");
        assert!(
            signature.contains("&WritableCard"),
            "{name} must take `&WritableCard`: it is the proof that the guard was asked"
        );
    }
    // 2. The gate asks the guard.
    let gate =
        function_block(write, "    pub fn open(handle: &CardHandle)").expect("WritableCard::open");
    assert!(
        gate.contains("guard::write_refusal_code"),
        "the gate must ask the guard about the main card"
    );
    assert!(
        gate.contains("guard::refuse_folder_on_main_card"),
        "the gate must refuse a folder on the main card"
    );
    // 3. The API's writing entry points take the gate; the gate is opened in one place only.
    let api = std::fs::read_to_string(root.join("core/api.rs")).expect("core/api.rs");
    // `care_apply_with` and `care_undo_with` hand over to `care_apply_steps` and `care_undo_steps` (the same bodies with the emuMMC half
    // behind a seam the tests replace); the gate is asked in the steps, and the public functions must really call them.
    for (name, steps) in [
        ("pub fn care_apply_with(", "care_apply_steps("),
        ("pub fn care_undo_with(", "care_undo_steps("),
    ] {
        let block = function_block(&api, name).unwrap_or_else(|| panic!("{name} must exist"));
        assert!(
            block.contains(steps),
            "{name} must run the writer through `{steps}`, which asks the guard"
        );
    }
    for name in [
        "pub fn care_build_with(",
        "pub fn care_leave_alone_with(",
        "fn care_apply_steps(",
        "fn care_undo_steps(",
    ] {
        let block = function_block(&api, name).unwrap_or_else(|| panic!("{name} must exist"));
        assert!(
            block.contains("open_writable("),
            "{name} must open the card through `open_writable` (the guard)"
        );
    }
    let opener = function_block(&api, "fn open_writable(").expect("open_writable");
    assert!(
        opener.contains("WritableCard::open"),
        "open_writable must be the gate"
    );
    let mut opened = Vec::new();
    let mut appliers = Vec::new();
    for rel in all_files() {
        if !rel.starts_with("src-tauri/src/") || !rel.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(repo_root().join(&rel)).unwrap_or_default();
        let text = production_part(&text);
        if text.contains("WritableCard::open(")
            && !rel.ends_with("core/carewrite.rs")
            && !rel.ends_with("core/api.rs")
        {
            opened.push(rel.clone());
        }
        if (text.contains("carewrite::apply(") || text.contains("carewrite::undo_run("))
            && !rel.ends_with("core/api.rs")
        {
            appliers.push(rel.clone());
        }
    }
    assert!(
        opened.is_empty(),
        "only core/api.rs (open_writable) may open the gate: {opened:?}"
    );
    assert!(
        appliers.is_empty(),
        "only core/api.rs may call the care writer: {appliers:?}"
    );
    assert_eq!(
        production_part(&api).matches("WritableCard::open(").count(),
        1,
        "the API opens the gate in exactly one place"
    );
}

// ---------------------------------------------------------------------------------------------
// Secret and privacy hygiene (docs/TESTING.md, "Secrets and private data")
//
// Every file that is part of the repository (tracked, or new and not ignored) is scanned for credentials and for private data. The scan is
// a hand-written reader, so the policy needs no extra dependency, and it never prints the text it found: a finding names the file, the line
// and the rule only. The patterns below are assembled from pieces, so this file does not contain what it looks for.

/// The files of the repository: what git lists (tracked, plus new files that are not ignored) when this is a git checkout, otherwise every
/// file the walk finds (the build server gets a copy without `.git`, made from exactly that list).
fn repository_files() -> Vec<String> {
    let root = repo_root();
    if root.join(".git").exists()
        && let Ok(output) = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .output()
        && output.status.success()
    {
        let mut files: Vec<String> = output
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).to_string())
            // A path git lists may have been deleted from the working tree and not yet committed.
            .filter(|p| root.join(p).is_file())
            .collect();
        files.sort();
        files.dedup();
        return files;
    }
    all_files()
}

fn is_text_file(bytes: &[u8]) -> bool {
    !bytes[..bytes.len().min(8000)].contains(&0)
}

/// Machine-written lists (versions and checksums of packages): not hand-written, nothing private in them.
fn is_generated_lock(rel: &str) -> bool {
    rel.ends_with("Cargo.lock") || rel.ends_with("package-lock.json")
}

fn word_chars(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// What one rule found on one line (never the text itself).
struct Finding {
    file: String,
    line: usize,
    rule: &'static str,
}

/// Private key blocks: five dashes, `BEGIN`, a label of capital letters ending in the private-key words, five dashes.
fn has_private_key_block(line: &str) -> bool {
    let begin = ["-----", "BEGIN "].concat();
    let end = ["PRIVATE", " KEY-----"].concat();
    let mut rest = line;
    while let Some(at) = rest.find(&begin) {
        let after = &rest[at + begin.len()..];
        if let Some(close) = after.find("-----") {
            let label = &after[..close + 5];
            let only_caps = label
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == ' ' || c == '-');
            if only_caps && label.ends_with(&end) {
                return true;
            }
        }
        rest = after;
    }
    false
}

/// Token shapes of the common services (GitHub, AWS, Google, Slack, OpenAI style).
fn has_service_token(line: &str) -> bool {
    type Shape = (String, usize, fn(char) -> bool);
    let shapes: [Shape; 8] = [
        (["gh", "p_"].concat(), 20, |c| c.is_ascii_alphanumeric()),
        (["gh", "o_"].concat(), 20, |c| c.is_ascii_alphanumeric()),
        (["gh", "u_"].concat(), 20, |c| c.is_ascii_alphanumeric()),
        (["gh", "s_"].concat(), 20, |c| c.is_ascii_alphanumeric()),
        (["github", "_pat_"].concat(), 20, |c| {
            c.is_ascii_alphanumeric() || c == '_'
        }),
        (["AK", "IA"].concat(), 16, |c| {
            c.is_ascii_uppercase() || c.is_ascii_digit()
        }),
        (["AI", "za"].concat(), 35, |c| {
            c.is_ascii_alphanumeric() || c == '_' || c == '-'
        }),
        (["s", "k-"].concat(), 32, |c| c.is_ascii_alphanumeric()),
    ];
    let bytes = line.as_bytes();
    for (prefix, need, ok) in &shapes {
        for (at, _) in line.match_indices(prefix.as_str()) {
            // The shape must start a token, not sit inside a longer word (`disk-...`, `task-...`).
            if at > 0 && word_chars(bytes[at - 1] as char) {
                continue;
            }
            let run = line[at + prefix.len()..]
                .chars()
                .take_while(|c| ok(*c))
                .count();
            if run >= *need {
                return true;
            }
        }
    }
    let slack = ["xo", "x"].concat();
    line.match_indices(slack.as_str()).any(|(at, _)| {
        let after = &line[at + 3..];
        after.starts_with(['b', 'a', 'p', 'r', 's'])
            && after[1..].starts_with('-')
            && after[2..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .count()
                >= 10
    })
}

/// The one dummy key the repository documents (a pattern that is not a key), repeated, and a few published or obviously synthetic test vectors.
fn is_allowed_key_value(hex: &str) -> bool {
    let dummy = "00112233445566778899aabbccddeeff";
    let lower = hex.to_ascii_lowercase();
    let vectors = [
        // AES test vectors: counting bytes, a rising pattern and the NIST sample key.
        "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
        "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf",
        "2b7e151628aed2a6abf7158809cf4f3c",
    ];
    (lower.len().is_multiple_of(dummy.len()) && lower == dummy.repeat(lower.len() / dummy.len()))
        || vectors.contains(&lower.as_str())
}

/// A hex run of 32 or more digits that is assigned to something whose name has "key" in it (`master_key_00 = ...`, `"title_key": "..."`).
fn has_key_assignment(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_hexdigit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_hexdigit() {
            index += 1;
        }
        let standalone = (start == 0 || !word_chars(bytes[start - 1] as char))
            && (index == bytes.len() || !word_chars(bytes[index] as char));
        if index - start < 32 || !standalone {
            continue;
        }
        let before = &line[start.saturating_sub(60)..start];
        let named_key = before.to_ascii_lowercase().contains("key");
        let assigned = before.contains(['=', ':']);
        if named_key && assigned && !is_allowed_key_value(&line[start..index]) {
            return true;
        }
    }
    false
}

/// `password = "value"`, `"token": "value"` and the like, with a real-looking quoted value (placeholders are fine).
fn has_secret_assignment(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let placeholders = [
        "fixture", "example", "changeme", "dummy", "test", "xxx", "password", "secret", "token",
        "redacted", "none", "null", "value",
    ];
    for word in ["password", "passwd", "secret", "api_key", "apikey", "token"] {
        for (at, _) in lower.match_indices(word) {
            let mut after = lower[at + word.len()..].trim_start_matches(['"', '\'', '`']);
            after = after.trim_start();
            if !after.starts_with([':', '=']) {
                continue;
            }
            let value = after[1..].trim_start();
            let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                continue;
            };
            let inner: String = value[1..].chars().take_while(|c| *c != quote).collect();
            if inner.len() >= 4
                && !inner.contains(['<', '{', '$', '*', '%', ' ', '.'])
                && !placeholders.iter().any(|p| inner.contains(p))
            {
                return true;
            }
        }
    }
    false
}

/// Addresses with a local part and a real-looking domain (the domains reserved for examples, and file names such as `icon@2x.png`, are fine).
fn has_email_address(line: &str) -> bool {
    let bytes = line.as_bytes();
    for (at, _) in line.match_indices('@') {
        let local = line[..at]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || "._%+-".contains(*c))
            .count();
        if local == 0 {
            continue;
        }
        let domain: String = line[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
            .collect();
        let domain = domain.trim_end_matches('.');
        let Some((_, tld)) = domain.rsplit_once('.') else {
            continue;
        };
        if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let tld = tld.to_ascii_lowercase();
        let file_like = [
            "png", "jpg", "jpeg", "gif", "svg", "webp", "ico", "icns", "css", "js", "ts", "json",
            "md", "rs", "toml", "html", "tsx", "mjs",
        ];
        let reserved = ["example.com", "example.org", "example.net", "localhost"];
        let d = domain.to_ascii_lowercase();
        if file_like.contains(&tld.as_str())
            || reserved
                .iter()
                .any(|r| d == *r || d.ends_with(&format!(".{r}")))
            || d == "users.noreply.github.com"
        {
            continue;
        }
        let _ = bytes;
        return true;
    }
    false
}

/// IPv4 addresses, except loopback, "any", broadcast, the documentation ranges and the four-part version string a test uses as bad input.
fn has_ip_address(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if !chars[index].is_ascii_digit()
            || (index > 0 && (chars[index - 1].is_ascii_alphanumeric() || chars[index - 1] == '.'))
        {
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && (chars[index].is_ascii_digit() || chars[index] == '.') {
            index += 1;
        }
        let token: String = chars[start..index].iter().collect();
        let token = token.trim_end_matches('.');
        let followed_by_word = chars
            .get(start + token.len())
            .is_some_and(|c| c.is_ascii_alphabetic());
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 4 || followed_by_word {
            continue;
        }
        let octets: Vec<Option<u32>> = parts
            .iter()
            .map(|p| {
                (p.len() <= 3)
                    .then(|| p.parse().ok())
                    .flatten()
                    .filter(|n| *n <= 255)
            })
            .collect();
        if octets.iter().any(Option::is_none) {
            continue;
        }
        let o: Vec<u32> = octets.into_iter().flatten().collect();
        let allowed = o[0] == 127
            || token == "0.0.0.0"
            || token == "255.255.255.255"
            || (o[0] == 192 && o[1] == 0 && o[2] == 2)
            || (o[0] == 198 && o[1] == 51 && o[2] == 100)
            || (o[0] == 203 && o[1] == 0 && o[2] == 113)
            // A four-part version string, used as bad input by the version parsers' tests.
            || token == "23.5.0.1";
        if !allowed {
            return true;
        }
    }
    false
}

/// A home folder of a named person: `/home/NAME`, `/Users/NAME`, `C:\Users\NAME`, `/run/media/NAME`, `/media/NAME`. A placeholder name is fine.
fn has_home_path(line: &str) -> bool {
    let placeholders = [
        "me", "kid", "u", "x", "demo", "fixture", "user", "username", "you", "name", "example",
        "someone", "it", "public", "runner", "default", "all", "foo", "bar", "a", "b", "usb", "sd",
        "card", "switch", "mnt",
    ];
    let starts = [
        "/home/",
        "/Users/",
        "/run/media/",
        "/media/",
        "C:\\Users\\",
        "C:/Users/",
    ];
    for start in starts {
        for (at, _) in line.match_indices(start) {
            let name: String = line[at + start.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || "_.-".contains(*c))
                .collect();
            if !name.is_empty() && !placeholders.contains(&name.to_ascii_lowercase().as_str()) {
                return true;
            }
        }
    }
    false
}

/// SHA-256 of names that must not appear anywhere in the repository (the owner's account and machine names). Only the hashes are kept here,
/// so this file does not contain the names; this keeps them out of casual sight and is not a secret (a short name can be guessed).
const PRIVATE_NAME_HASHES: [&str; 3] = [
    "33e99489127f7b0b9c998a14107636d33f1b191af67a6cd3410cb6eda4a0686f",
    "e601d33670b83295b7ae577180b9b6320434114f51dc96f1737bc04139d2559d",
    "7c01b268f3483e4e488e4114abf73d6d903c69de06db737c7b93a4828639c0cf",
];

fn private_names_of_this_machine() -> Vec<String> {
    let common = [
        "root",
        "runner",
        "user",
        "admin",
        "build",
        "ubuntu",
        "test",
        "localhost",
        "github",
        "docker",
        "builder",
        "buildbot",
        "jenkins",
        "nobody",
        "default",
    ];
    let accounts: Vec<String> = ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .collect();
    let mut hosts: Vec<String> = ["HOSTNAME", "COMPUTERNAME"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .collect();
    if let Ok(host) = std::fs::read_to_string("/etc/hostname") {
        hosts.push(host.trim().to_string());
    }
    // A machine name is a private name only when it is not an ordinary word ("laptop"): it has a digit in it.
    accounts
        .into_iter()
        .chain(
            hosts
                .into_iter()
                .filter(|h| h.chars().any(|c| c.is_ascii_digit())),
        )
        .map(|n| n.trim().to_ascii_lowercase())
        .filter(|n| n.len() >= 4 && !common.contains(&n.as_str()))
        .collect()
}

/// Files where the project's public GitHub handle and the author's name belong: the licence, the readme, the manifest, the updater's own
/// repository name and the pages and workflows that link to the public repository.
fn names_belong_in(rel: &str) -> bool {
    [
        "LICENSE",
        "README.md",
        "Todos.md",
        "docs/API_SURFACE.md",
        "src-tauri/Cargo.toml",
        "src-tauri/src/core/selfupdate.rs",
    ]
    .contains(&rel)
        || rel.starts_with(".github/")
}

fn scan_line(rel: &str, line: &str, machine: &[String]) -> Vec<&'static str> {
    let mut rules = Vec::new();
    if has_private_key_block(line) {
        rules.push("a private key block");
    }
    if has_service_token(line) {
        rules.push("a service token");
    }
    if has_key_assignment(line) {
        rules.push("a long hex value assigned to a key (only the documented dummy key is allowed)");
    }
    if has_secret_assignment(line) {
        rules.push("a password, secret or token assigned a literal value");
    }
    if has_email_address(line) {
        rules.push("an email address");
    }
    if has_ip_address(line) {
        rules.push("an IPv4 address (only loopback and the documentation ranges are allowed)");
    }
    if has_home_path(line) {
        rules.push("a path in a named person's home folder");
    }
    let lower = line.to_ascii_lowercase();
    let handle = ["imy", "ourboyroy"].concat();
    let author = ["roy daw", "son"].concat();
    if !names_belong_in(rel) && (lower.contains(&handle) || lower.contains(&author)) {
        rules.push("the owner's public handle or name outside the files where it belongs");
    }
    for word in lower
        .split(|c: char| !word_chars(c))
        .filter(|w| w.len() >= 3)
    {
        let private_here = machine.iter().any(|m| m == word);
        let hashed = word.len() <= 24
            && PRIVATE_NAME_HASHES
                .contains(&hex::encode(sha2::Sha256::digest(word.as_bytes())).as_str());
        if private_here || hashed {
            rules.push("the owner's account or machine name");
            break;
        }
    }
    rules
}

use sha2::Digest as _;

#[test]
fn no_file_of_the_repository_holds_a_credential_or_private_data() {
    let root = repo_root();
    let machine = private_names_of_this_machine();
    let mut findings: Vec<Finding> = Vec::new();
    for rel in repository_files() {
        if is_generated_lock(&rel) {
            continue;
        }
        let Ok(bytes) = std::fs::read(root.join(&rel)) else {
            continue;
        };
        if bytes.len() > 4 * 1024 * 1024 || !is_text_file(&bytes) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (number, line) in text.lines().enumerate() {
            for rule in scan_line(&rel, line, &machine) {
                findings.push(Finding {
                    file: rel.clone(),
                    line: number + 1,
                    rule,
                });
            }
        }
    }
    let report: Vec<String> = findings
        .iter()
        .map(|f| format!("{}:{}: {}", f.file, f.line, f.rule))
        .collect();
    assert!(
        report.is_empty(),
        "credentials or private data in the repository (the text is not shown; open the line). Make it neutral: a placeholder name, a temporary folder, an environment variable, or the documented dummy key. docs/TESTING.md, \"Secrets and private data\":\n{}",
        report.join("\n")
    );
}

#[test]
fn the_privacy_scan_recognises_what_it_forbids_and_allows_what_it_documents() {
    let machine: Vec<String> = Vec::new();
    let hits = |line: &str| scan_line("docs/X.md", line, &machine);
    // Built from pieces, so none of these is a real value and this file does not contain what the scan looks for.
    let key = format!("master_key_00 = {}", "ab".repeat(16));
    assert!(!hits(&key).is_empty());
    assert!(
        hits(&format!(
            "master_key_00 = {}",
            "00112233445566778899aabbccddeeff"
        ))
        .is_empty()
    );
    assert!(
        hits(&format!(
            "bis_key_02 = {}",
            "00112233445566778899aabbccddeeff".repeat(2)
        ))
        .is_empty()
    );
    assert!(!hits(&format!("\"title_key\": \"{}\"", "cd".repeat(16))).is_empty());
    assert!(hits(&format!("sha256 = {}", "ef".repeat(32))).is_empty());
    let pem = ["-----", "BEGIN RSA ", "PRIVATE KEY-----"].concat();
    assert!(!hits(&pem).is_empty());
    assert!(hits("a pattern: -----BEGIN [^-]*PRIVATE KEY-----").is_empty());
    let token = ["gh", "p_", &"a1B2".repeat(6)].concat();
    assert!(!hits(&format!("export T={token}")).is_empty());
    assert!(hits("the ghp_ prefix of GitHub tokens").is_empty());
    assert!(!hits("password = \"hunter2hunter2\"").is_empty());
    assert!(hits("password = \"fixture\"").is_empty());
    assert!(hits("let password = read_hidden();").is_empty());
    assert!(!hits(&["someone", "@", "company.io"].concat()).is_empty());
    assert!(hits(&["a", "@", "example.com"].concat()).is_empty());
    assert!(hits("icon@2x.png and @types/node").is_empty());
    assert!(!hits(&["192", "168", "1", "21"].join(".")).is_empty());
    assert!(!hits(&["100", "64", "0", "7"].join(".")).is_empty());
    assert!(hits("127.0.0.1 and 203.0.113.9 and 0.0.0.0").is_empty());
    assert!(hits("the version 23.5.0.1 is not valid").is_empty());
    assert!(!hits(&["/home", "/", "someonereal", "/Games"].concat()).is_empty());
    assert!(!hits(&["/run/media/", "someonereal", "/SD"].concat()).is_empty());
    assert!(
        hits("/home/kid/x and /Users/me/y and C:/Users/Public/z and /run/media/u/SD").is_empty()
    );
    assert!(hits("/home/$USER/x and /home/<name>/y").is_empty());
    // A name is found only by what is known about it: this machine's own names, as whole words.
    let here = vec!["someoneelse".to_string()];
    assert!(!scan_line("docs/X.md", "my account is someoneelse here", &here).is_empty());
    assert!(scan_line("docs/X.md", "someoneelsewhere", &here).is_empty());
    // The owner's public handle belongs in a few files only.
    let handle = ["Imy", "ourboyroy"].concat();
    assert!(scan_line("README.md", &handle, &machine).is_empty());
    assert!(!scan_line("docs/DESIGN_SD_CARE.md", &handle, &machine).is_empty());
}

#[test]
fn private_files_are_git_ignored_and_never_tracked() {
    let root = repo_root();
    let ignore = std::fs::read_to_string(root.join(".gitignore")).expect(".gitignore");
    let lines: Vec<&str> = ignore.lines().map(str::trim).collect();
    for needed in [".env", "keys/", "/scratch/", "*.keys"] {
        assert!(
            lines.contains(&needed),
            ".gitignore must list `{needed}`: it holds keys, secrets or private working files"
        );
    }
    // The files the repository holds must include none of them (a checkout without git is checked by name).
    let forbidden = |rel: &str| {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        (name == ".env" || (name.starts_with(".env.") && name != ".env.example"))
            || rel.starts_with("keys/")
            || rel.starts_with("scratch/")
            || name.ends_with(".keys")
            || name.ends_with(".pem")
            || name == "prod.keys"
            || name == "title.keys"
    };
    let tracked: Vec<String> = repository_files()
        .into_iter()
        .filter(|f| forbidden(f))
        .collect();
    assert!(
        tracked.is_empty(),
        "private files are in the repository (remove them from git and keep them ignored): {tracked:?}"
    );
    // With git, the ignore rules themselves are asked: these paths must be ignored whether or not the files exist.
    if root.join(".git").exists() {
        for path in [
            ".env",
            "keys/prod.keys",
            "scratch/lab/capture.txt",
            "console.keys",
            "a/b/prod.keys",
        ] {
            let ignored = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["check-ignore", "-q", path])
                .status();
            if let Ok(status) = ignored {
                assert!(status.success(), "`{path}` must be ignored by .gitignore");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The lab tools write only through the guard

const LAB_MODULES: [&str; 6] = [
    "core/labfiles.rs",
    "core/labengine.rs",
    "core/labfixture.rs",
    "core/labrun.rs",
    "core/labfake.rs",
    "labcli.rs",
];

/// The hardware-lab tools (manifests, fixtures, scenarios) write a card only through `api::lab_apply` and `api::lab_undo`, which open the card
/// through the one gate (`open_writable`, which asks `core::guard`). This test fails if a lab module opens the gate or the writer itself, if it
/// writes with plain file calls (only the generated-card module may, and it refuses the main card's folder first), or if the API's lab entry
/// points stop going through the gate.
#[test]
fn every_lab_writer_goes_through_the_guard() {
    let src = repo_root().join("src-tauri/src");
    let read = |rel: &str| {
        let text =
            std::fs::read_to_string(src.join(rel)).unwrap_or_else(|_| panic!("{rel} must exist"));
        production_part(&text).to_string()
    };
    // 1. No lab module opens the gate or calls the writer itself.
    for rel in LAB_MODULES {
        let text = read(rel);
        for forbidden in [
            "WritableCard::open(",
            "carewrite::apply(",
            "carewrite::undo_run(",
            "fn open_writable(",
        ] {
            assert!(
                !text.contains(forbidden),
                "{rel} must not call `{forbidden}`: a lab writes a card only through api::lab_apply and api::lab_undo"
            );
        }
    }
    // 2. Plain file writes are kept out of every lab module except the generated-card module, and that one refuses the main card's folder.
    let raw = [
        "fs::write(",
        "fs::rename(",
        "fs::copy(",
        "OpenOptions",
        "fs::create_dir",
        "fs::remove_dir",
        "File::create(",
        "fs::set_permissions(",
    ];
    for rel in LAB_MODULES.iter().filter(|r| **r != "core/labfake.rs") {
        let text = read(rel);
        for call in raw {
            assert!(
                !text.contains(call),
                "{rel} must not write with `{call}`: card changes go through the care writer"
            );
        }
        // Deleting a file is allowed only for the lab journal and its baseline, which are files on this computer.
        if *rel != "core/labfixture.rs" {
            assert!(
                !text.contains("fs::remove_file("),
                "{rel} must not delete files"
            );
        }
    }
    let fake = read("core/labfake.rs");
    for name in ["pub fn build_card(", "pub fn remove_generated("] {
        let block = function_block(&fake, name).unwrap_or_else(|| panic!("{name} must exist"));
        assert!(
            block.contains("guard::refuse_folder_on_main_card"),
            "{name} must refuse a folder on the main card through the guard"
        );
    }
    // 3. The API's lab entry points open the card through the gate, and the engines use them.
    let api = std::fs::read_to_string(src.join("core/api.rs")).expect("core/api.rs");
    for name in ["pub fn lab_apply(", "pub fn lab_undo("] {
        let block = function_block(&api, name).unwrap_or_else(|| panic!("{name} must exist"));
        assert!(
            block.contains("lab_open("),
            "{name} must open the card through lab_open"
        );
    }
    let open = function_block(&api, "pub fn lab_open(").expect("lab_open");
    assert!(
        open.contains("open_writable("),
        "lab_open must be the gate (open_writable)"
    );
    let engine = read("core/labengine.rs");
    assert!(
        engine.contains("api::lab_apply(") && engine.contains("api::lab_undo("),
        "the lab engines must write through api::lab_apply and api::lab_undo"
    );
    // 4. A generated card is recognised by its marker only.
    let handle = function_block(&api, "fn lab_handle(").expect("lab_handle");
    assert!(
        handle.contains("is_fake_card("),
        "a folder is a lab card only when it carries the marker"
    );
}
