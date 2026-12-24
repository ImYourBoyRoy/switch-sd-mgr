// ./src-tauri/src/core/userdata.rs
//! Where the app keeps its own files, and the reviewed public defaults it carries inside itself.
//! Operational Notes: a portable package keeps everything beside the program (`configs/` or a settings file
//! sits next to it). Everything else (a development run, an installed app whose folder is read-only) keeps its
//! files in a per-user folder the person can always write: `$XDG_DATA_HOME` or `~/.local/share` on Linux,
//! `~/Library/Application Support` on macOS, `%APPDATA%` on Windows, each with a `switch-sd-mgr` folder. The
//! reviewed public configs (`configs/*.json`) are compiled into the program, so a first start anywhere seeds
//! a missing data folder, and "Use starter sources" works without any file next to the program. Seeding only
//! ever creates a file that is missing; it never overwrites one. Nothing here reads or returns a key.
use super::downloader::{Source, validate_sources};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The settings file next to a portable program (and, per user, in the per-user folder).
pub const SETTINGS_FILE: &str = "switch-sd-updater_settings.json";
/// The older name of the same file.
pub const LEGACY_SETTINGS_FILE: &str = "portable_settings.json";
/// The name of the per-user folder.
pub const APP_DIR_NAME: &str = "switch-sd-mgr";

/// The reviewed public defaults, compiled in. The same files are what the packages ship in `configs/`.
const STARTER_SOURCES: &str = include_str!("../../../configs/sources.defaults.json");
const SEED_FILES: [(&str, &str); 5] = [
    ("config.json", include_str!("../../../configs/config.json")),
    (
        "switch_configs.json",
        include_str!("../../../configs/switch_configs.json"),
    ),
    (
        "hosts_config.json",
        include_str!("../../../configs/hosts_config.json"),
    ),
    (
        "web_config.json",
        include_str!("../../../configs/web_config.json"),
    ),
    ("sources.defaults.json", STARTER_SOURCES),
];

/// SHA-256 of the canonical JSON (compact, keys in order) of every `sources.defaults.json` an earlier version of this program seeded into a data
/// folder. A data folder's copy that equals one of them was never changed by the person, so a newer reviewed list replaces it (a new
/// starter source, such as EdiZon-SE, then reaches people who already ran the program); a copy that differs in any way is the person's own and is never touched.
const SUPERSEDED_DEFAULTS: [&str; 2] = [
    "8dc9fc747359512d53eb863e77f7fce3b69d3933dde9800b894fe6196aebcf0d",
    // The list before Sysmodules Manager and Pack Manager moved to the forks their releases come from (2026-12-19).
    "47be6b90071667a40e2067f9b183ab0d06d8c6964e87f87245833ed1cc1054f8",
];

/// The canonical hash of a sources list (compact JSON, keys in order), whatever its spacing.
fn canonical_hash(text: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
    let digest = Sha256::digest(value.to_string().as_bytes());
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `text` is an untouched earlier default starter list.
fn is_superseded_default(text: &str) -> bool {
    canonical_hash(text).is_some_and(|h| SUPERSEDED_DEFAULTS.contains(&h.as_str()))
}

/// Where the app's files live.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Beside the program (a portable package, or an existing settings file there).
    Portable,
    /// In the per-user app-data folder.
    PerUser,
}

/// The folders the app works with, and where its settings file is.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Layout {
    pub mode: Mode,
    /// The folder that holds the settings file (and, by default, every other folder).
    pub base: PathBuf,
    pub settings_path: PathBuf,
    pub workspace_root: PathBuf,
    pub data_root: PathBuf,
    pub sd_root: PathBuf,
    pub rcm_root: PathBuf,
    pub custom_stuff_root: PathBuf,
}

/// The operating systems whose app-data conventions differ (a parameter, so every case is testable here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// The per-user folder for this operating system, from the given environment lookup.
pub fn per_user_dir_with(os: Os, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let get = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = match os {
        Os::Windows => get("APPDATA")
            .or_else(|| get("USERPROFILE").map(|h| h.join("AppData").join("Roaming")))?,
        Os::MacOs => get("HOME")?.join("Library").join("Application Support"),
        Os::Linux => get("XDG_DATA_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| get("HOME").map(|h| h.join(".local").join("share")))?,
    };
    Some(base.join(APP_DIR_NAME))
}

/// The per-user folder of this computer.
pub fn per_user_dir() -> Option<PathBuf> {
    per_user_dir_with(Os::current(), &|name| std::env::var_os(name))
}

/// True when the program sits in a portable package: a `configs/` folder or a settings file beside it.
pub fn is_portable(exe_dir: &Path) -> bool {
    exe_dir.join("configs").is_dir()
        || exe_dir.join(SETTINGS_FILE).is_file()
        || exe_dir.join(LEGACY_SETTINGS_FILE).is_file()
}

#[derive(Deserialize, Default)]
struct StoredPaths {
    workspace_root: Option<PathBuf>,
    data_root: Option<PathBuf>,
    sd_root: Option<PathBuf>,
    rcm_root: Option<PathBuf>,
    custom_stuff_root: Option<PathBuf>,
}

impl Layout {
    /// The layout for a program in `exe_dir`, with `per_user` as the per-user folder (None: this
    /// computer has none, so the program's own folder is used). A saved settings file wins over the
    /// defaults, the way it always has.
    pub fn resolve(exe_dir: &Path, per_user: Option<&Path>) -> Self {
        let (mode, base) = match per_user {
            Some(dir) if !is_portable(exe_dir) => (Mode::PerUser, dir.to_path_buf()),
            _ => (Mode::Portable, exe_dir.to_path_buf()),
        };
        let current = base.join(SETTINGS_FILE);
        let legacy = base.join(LEGACY_SETTINGS_FILE);
        let mut layout = Self {
            mode,
            settings_path: current.clone(),
            workspace_root: base.clone(),
            data_root: base.join("configs"),
            sd_root: base.join("SD"),
            rcm_root: base.join("RCMLoader"),
            custom_stuff_root: base.join("Custom_stuff"),
            base,
        };
        let stored = [current, legacy]
            .iter()
            .find(|p| p.is_file())
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str::<StoredPaths>(&text).ok());
        if let Some(stored) = stored {
            if let Some(p) = stored.workspace_root {
                layout.workspace_root = p;
            }
            if let Some(p) = stored.data_root {
                layout.data_root = p;
            }
            if let Some(p) = stored.sd_root {
                layout.sd_root = p;
            }
            if let Some(p) = stored.rcm_root {
                layout.rcm_root = p;
            }
            if let Some(p) = stored.custom_stuff_root {
                layout.custom_stuff_root = p;
            }
        }
        layout
    }

    /// The layout of the running program (its folder, this computer's per-user folder).
    pub fn current() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        Self::resolve(&exe_dir, per_user_dir().as_deref())
    }
}

/// The compiled-in starter sources as text.
pub fn embedded_starter_json() -> &'static str {
    STARTER_SOURCES
}

/// Where a starter list came from.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StarterOrigin {
    /// `sources.defaults.json` in the data folder (a person or a package put it there).
    DataFolder,
    /// The older `build/configs/sources.json` under the workspace.
    LegacyBuildFolder,
    /// The reviewed defaults compiled into the program.
    BuiltIn,
}

/// The starter sources: the data folder's `sources.defaults.json` when it is there, else the legacy build
/// folder's, else the list compiled into the program, so the choice always works. A file that is there but
/// cannot be read as a sources list is an error that names it (it is not silently replaced).
pub fn starter_sources(
    data_root: &Path,
    workspace_root: &Path,
) -> Result<(Vec<Source>, StarterOrigin), String> {
    let on_disk = [
        (
            data_root.join("sources.defaults.json"),
            StarterOrigin::DataFolder,
        ),
        (
            workspace_root
                .join("build")
                .join("configs")
                .join("sources.json"),
            StarterOrigin::LegacyBuildFolder,
        ),
    ];
    for (path, origin) in on_disk {
        if path.is_file() {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
            // An untouched copy of an older reviewed list gives way to the one compiled in.
            if origin == StarterOrigin::DataFolder && is_superseded_default(&text) {
                break;
            }
            return Ok((parse_sources(&text, &path.display().to_string())?, origin));
        }
    }
    Ok((
        parse_sources(STARTER_SOURCES, "the built-in starter list")?,
        StarterOrigin::BuiltIn,
    ))
}

fn parse_sources(text: &str, what: &str) -> Result<Vec<Source>, String> {
    let sources: Vec<Source> =
        serde_json::from_str(text).map_err(|e| format!("{what} is not a sources list: {e}"))?;
    validate_sources(&sources)?;
    Ok(sources)
}

/// Creates the data folder and the reviewed public configs that are missing from it. Never overwrites a
/// file. Returns the names of the files it created. A folder that cannot be written is an error.
pub fn seed_data_dir(data_root: &Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(data_root)
        .map_err(|e| format!("Cannot create {}: {e}", data_root.display()))?;
    let mut created = Vec::new();
    for (name, content) in SEED_FILES {
        let path = data_root.join(name);
        if path.exists() {
            // The reviewed starter list moves on: an untouched older copy is replaced, the person's own is never overwritten.
            let superseded = name == "sources.defaults.json"
                && std::fs::read_to_string(&path).is_ok_and(|t| is_superseded_default(&t));
            if !superseded {
                continue;
            }
            super::utils::atomic_write(&path, content.as_bytes())
                .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
            created.push(format!("{name} (updated)"));
            continue;
        }
        super::utils::atomic_write(&path, content.as_bytes())
            .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        created.push(name.to_string());
    }
    Ok(created)
}

/// True when a file can be created in `dir` (it is made, then removed, when the folder exists).
pub fn is_writable_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".switch-sd-mgr-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-userdata-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn the_per_user_folder_follows_each_platform_convention() {
        let linux = per_user_dir_with(Os::Linux, &env_of(&[("HOME", "/home/kid")])).unwrap();
        assert_eq!(linux, PathBuf::from("/home/kid/.local/share/switch-sd-mgr"));
        let xdg = per_user_dir_with(
            Os::Linux,
            &env_of(&[("HOME", "/home/kid"), ("XDG_DATA_HOME", "/data/xdg")]),
        )
        .unwrap();
        assert_eq!(xdg, PathBuf::from("/data/xdg/switch-sd-mgr"));
        // A relative XDG_DATA_HOME is ignored (the specification says so).
        let relative = per_user_dir_with(
            Os::Linux,
            &env_of(&[("HOME", "/home/kid"), ("XDG_DATA_HOME", "data")]),
        )
        .unwrap();
        assert_eq!(
            relative,
            PathBuf::from("/home/kid/.local/share/switch-sd-mgr")
        );
        let mac = per_user_dir_with(Os::MacOs, &env_of(&[("HOME", "/Users/kid")])).unwrap();
        assert_eq!(
            mac,
            PathBuf::from("/Users/kid/Library/Application Support/switch-sd-mgr")
        );
        let windows = per_user_dir_with(
            Os::Windows,
            &env_of(&[("APPDATA", "C:/Users/kid/AppData/Roaming")]),
        )
        .unwrap();
        assert_eq!(
            windows,
            PathBuf::from("C:/Users/kid/AppData/Roaming/switch-sd-mgr")
        );
        assert!(per_user_dir_with(Os::Linux, &env_of(&[])).is_none());
    }

    #[test]
    fn a_folder_without_configs_or_settings_is_not_portable_and_uses_the_per_user_folder() {
        let exe = temp("dev-exe");
        let user = temp("dev-user");
        assert!(!is_portable(&exe));
        let layout = Layout::resolve(&exe, Some(&user));
        assert_eq!(layout.mode, Mode::PerUser);
        assert_eq!(layout.workspace_root, user);
        assert_eq!(layout.data_root, user.join("configs"));
        assert_eq!(layout.settings_path, user.join(SETTINGS_FILE));
        let _ = std::fs::remove_dir_all(&exe);
        let _ = std::fs::remove_dir_all(&user);
    }

    #[test]
    fn configs_beside_the_program_keep_portable_mode() {
        let exe = temp("portable-exe");
        let user = temp("portable-user");
        std::fs::create_dir_all(exe.join("configs")).unwrap();
        let layout = Layout::resolve(&exe, Some(&user));
        assert_eq!(layout.mode, Mode::Portable);
        assert_eq!(layout.data_root, exe.join("configs"));
        assert_eq!(layout.settings_path, exe.join(SETTINGS_FILE));
        let _ = std::fs::remove_dir_all(&exe);
        let _ = std::fs::remove_dir_all(&user);
    }

    #[test]
    fn a_settings_file_beside_the_program_keeps_portable_mode_and_wins_over_defaults() {
        let exe = temp("settings-exe");
        let user = temp("settings-user");
        std::fs::write(
            exe.join(SETTINGS_FILE),
            r#"{"workspace_root":"/w","data_root":"/d","sd_root":"/s","rcm_root":"/r","custom_stuff_root":"/c"}"#,
        )
        .unwrap();
        let layout = Layout::resolve(&exe, Some(&user));
        assert_eq!(layout.mode, Mode::Portable);
        assert_eq!(layout.data_root, PathBuf::from("/d"));
        assert_eq!(layout.sd_root, PathBuf::from("/s"));
        let _ = std::fs::remove_dir_all(&exe);
        let _ = std::fs::remove_dir_all(&user);
    }

    #[test]
    fn a_computer_without_a_per_user_folder_falls_back_to_the_program_folder() {
        let exe = temp("nouser-exe");
        let layout = Layout::resolve(&exe, None);
        assert_eq!(layout.mode, Mode::Portable);
        assert_eq!(layout.workspace_root, exe);
        let _ = std::fs::remove_dir_all(&exe);
    }

    #[test]
    fn the_built_in_starter_list_is_valid_and_works_with_no_file_anywhere() {
        let data = temp("starter-none");
        let (sources, origin) = starter_sources(&data.join("configs"), &data).unwrap();
        assert_eq!(origin, StarterOrigin::BuiltIn);
        assert!(sources.iter().any(|s| s.id == "atmosphere"));
        assert!(sources.len() > 10);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_defaults_file_in_the_data_folder_wins_and_a_broken_one_is_an_error_naming_it() {
        let ws = temp("starter-file");
        let data = ws.join("configs");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("sources.defaults.json"),
            r#"[{"id":"mine","name":"Mine","source":{"type":"github_release","repo":"a/b"}}]"#,
        )
        .unwrap();
        let (sources, origin) = starter_sources(&data, &ws).unwrap();
        assert_eq!(origin, StarterOrigin::DataFolder);
        assert_eq!(sources.len(), 1);
        std::fs::write(data.join("sources.defaults.json"), "not json").unwrap();
        let error = starter_sources(&data, &ws).unwrap_err();
        assert!(error.contains("sources.defaults.json"), "{error}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn seeding_creates_what_is_missing_and_never_overwrites() {
        let ws = temp("seed");
        let data = ws.join("configs");
        let created = seed_data_dir(&data).unwrap();
        assert!(created.iter().any(|n| n == "config.json"));
        assert!(data.join("switch_configs.json").is_file());
        assert!(data.join("sources.defaults.json").is_file());
        // Not a sources list of the person's: the active list is theirs to choose.
        assert!(!data.join("sources.json").exists());
        std::fs::write(data.join("config.json"), "mine").unwrap();
        assert!(seed_data_dir(&data).unwrap().is_empty());
        assert_eq!(
            std::fs::read_to_string(data.join("config.json")).unwrap(),
            "mine"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_development_run_seeds_its_per_user_folder_and_the_starter_choice_works() {
        // The reported bug: the program's own folder (target/debug) has no configs, so the old lookup
        // found no starter file. Now the per-user folder is seeded and the list can be written there.
        let exe = temp("e2e-exe");
        let user = temp("e2e-user");
        let layout = Layout::resolve(&exe, Some(&user));
        assert_eq!(layout.mode, Mode::PerUser);
        seed_data_dir(&layout.data_root).unwrap();
        assert!(layout.data_root.join("config.json").is_file());
        let (sources, origin) = starter_sources(&layout.data_root, &layout.workspace_root).unwrap();
        assert_eq!(origin, StarterOrigin::DataFolder);
        let target = layout.data_root.join("sources.json");
        let json = serde_json::to_string_pretty(&sources).unwrap();
        super::super::utils::atomic_write(&target, json.as_bytes()).unwrap();
        let back: Vec<Source> =
            serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
        assert_eq!(back.len(), sources.len());
        validate_sources(&back).unwrap();
        // The program's own folder was never written to.
        assert_eq!(std::fs::read_dir(&exe).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&exe);
        let _ = std::fs::remove_dir_all(&user);
    }

    #[test]
    fn the_compiled_in_copy_is_the_same_reviewed_file_the_packages_ship() {
        let shipped = include_str!("../../../configs/sources.defaults.json");
        assert_eq!(embedded_starter_json(), shipped);
        let list: Vec<serde_json::Value> = serde_json::from_str(embedded_starter_json()).unwrap();
        assert!(list.len() >= 40);
    }

    #[test]
    fn an_untouched_older_starter_list_is_recognised_by_its_json_and_the_persons_own_is_kept() {
        let list: Vec<serde_json::Value> = serde_json::from_str(embedded_starter_json()).unwrap();
        // The recognised hash is of the canonical JSON: spacing does not matter, any change does.
        let compact = serde_json::to_string(&list).unwrap();
        let pretty = serde_json::to_string_pretty(&list).unwrap();
        assert_eq!(canonical_hash(&compact), canonical_hash(&pretty));
        let mut edited = list.clone();
        edited[0]["name"] = serde_json::json!("My own name");
        assert_ne!(
            canonical_hash(&compact),
            canonical_hash(&serde_json::to_string(&edited).unwrap())
        );
        assert!(canonical_hash("not json").is_none());
        // The list compiled in now is not a superseded one; a copy the person changed is kept by the seeding and read as it is.
        assert!(!is_superseded_default(&compact));
        let data = temp("superseded");
        std::fs::write(
            data.join("sources.defaults.json"),
            serde_json::to_string(&edited).unwrap(),
        )
        .unwrap();
        assert!(
            !seed_data_dir(&data)
                .unwrap()
                .contains(&"sources.defaults.json (updated)".to_string())
        );
        let (sources, origin) = starter_sources(&data, &data).unwrap();
        assert_eq!(origin, StarterOrigin::DataFolder);
        assert_eq!(sources[0].name, "My own name");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn writable_means_a_file_can_be_made_there() {
        let dir = temp("writable");
        assert!(is_writable_dir(&dir));
        assert!(!is_writable_dir(&dir.join("missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
