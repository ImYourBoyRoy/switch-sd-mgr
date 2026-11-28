// ./src-tauri/tests/repo_policy.rs
//! Repository policy guard (runs in `cargo test --all-targets`, so in CI and in scripts/Run-Tests.ps1).
//!
//! Policy (docs/PRODUCT_DESIGN.md section 3): the shipped product is Rust (plus the TypeScript front end).
//! * No Python anywhere in the repository (`.py`, notebooks, or a `python` shebang).
//! * Shell, batch and PowerShell scripts exist only for building and packaging (`scripts/`, `Build.bat`,
//!   `.github/`). Everything operational lives in the Rust binary.
//! * `PENDING_REMOVAL` lists, by exact file name, the card tools that are still in use until the Rust
//!   `delta-apply` has been exercised on a real card. The list can only shrink: when it is empty the policy is
//!   complete, and the test that checks it fails if a listed file no longer exists.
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

/// Pending removal after the first real-card use of delta-apply: these Python and shell card tools are
/// still used by hand until the Rust path (`delta-apply`, `delta-undo`, `device-hash`, ...) has written a
/// real card. Exact file names only. When a file is deleted, delete its entry here in the same change.
const PENDING_REMOVAL: [&str; 10] = [
    "tools/card/apply-delta.py",
    "tools/card/hash-device.py",
    "tools/card/apply-delta.sh",
    "tools/card/copy-image-verified.sh",
    "tools/card/install-sudo-helpers.sh",
    "tools/card/lib/cards.sh",
    "tools/card/patch-card-boot-regions.sh",
    "tools/card/prepare-testsd.sh",
    "tools/card/repair-sd-fat.sh",
    "tools/card/verify-image-on-card.sh",
];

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

fn is_pending(rel: &str) -> bool {
    PENDING_REMOVAL.contains(&rel)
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
    let python: Vec<&String> = files
        .iter()
        .filter(|f| is_python(f) && !is_pending(f))
        .collect();
    assert!(
        python.is_empty(),
        "Python is not allowed in this repository (docs/PRODUCT_DESIGN.md section 3). Port each file to Rust \
         (a core module in src-tauri/src/core plus a CLI command in src-tauri/src/main.rs), then delete it: \
         {python:?}"
    );
    // A script without a Python extension can still be Python.
    let shebang: Vec<&String> = files
        .iter()
        .filter(|f| !is_pending(f))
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
        .filter(|f| is_script(f) && !is_build_script(f) && !is_pending(f))
        .collect();
    assert!(
        stray.is_empty(),
        "shell, batch and PowerShell scripts are only allowed for building and packaging (under {BUILD_SCRIPTS:?}). \
         Move this logic into the Rust binary (a CLI command in src-tauri/src/main.rs, so it works the same on \
         Linux, Windows and macOS). Found: {stray:?}"
    );
}

#[test]
fn the_pending_removal_list_only_shrinks() {
    // Every entry must still exist (a stale entry would silently allow a future file of that name) and must
    // be an exact file name, never a folder.
    let root = repo_root();
    for entry in PENDING_REMOVAL {
        assert!(
            !entry.ends_with('/'),
            "{entry}: PENDING_REMOVAL takes exact file names"
        );
        assert!(
            root.join(entry).is_file(),
            "{entry} no longer exists: remove it from PENDING_REMOVAL in src-tauri/tests/repo_policy.rs \
             (when the list is empty the no-Python, no-shipped-scripts policy is complete)"
        );
    }
    for entry in BUILD_SCRIPTS {
        assert!(
            root.join(entry.trim_end_matches('/')).exists(),
            "build script location {entry} no longer exists: remove it from BUILD_SCRIPTS"
        );
    }
}

#[test]
fn the_pending_card_tools_are_all_listed() {
    // A new file in tools/card/ is a violation, not a new pending entry: only files that existed when the
    // Rust port started may wait there.
    let unlisted: Vec<String> = all_files()
        .into_iter()
        .filter(|f| {
            f.starts_with("tools/card/") && (is_python(f) || is_script(f)) && !is_pending(f)
        })
        .collect();
    assert!(
        unlisted.is_empty(),
        "new scripts under tools/card/ are not allowed; implement the feature in the Rust binary instead: {unlisted:?}"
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
    assert!(is_pending("tools/card/apply-delta.py"));
    assert!(!is_pending("tools/card/new-tool.sh"));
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
