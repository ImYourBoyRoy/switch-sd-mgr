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
    for name in [
        "pub fn care_build_with(",
        "pub fn care_apply_with(",
        "pub fn care_undo_with(",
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
