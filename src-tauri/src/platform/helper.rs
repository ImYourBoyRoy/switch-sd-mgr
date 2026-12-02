// ./src-tauri/src/platform/helper.rs
//! The one-time, passwordless card-write helper for Linux: `helper-install`, `helper-uninstall` and
//! `helper-status`.
//! Operational Notes: Linux can let a person run ONE narrow elevated entry point without a password
//! after a one-time setup run with `sudo`. Windows and macOS have no such step: they ask through the
//! operating system's own prompt (UAC, the administrator dialog) every time, see `elevate`.
//! The install puts three things in place, all owned by root so a normal user cannot edit them:
//! (1) a copy of THIS program in `/usr/local/lib/switch-sd-mgr/` (the user's own copy can be edited by
//! the user, so a sudo rule must never point at it); (2) a drop-in `/etc/sudoers.d/switch-sd-mgr` that
//! lets the invoking user run exactly `<that copy> elevated-apply ...` as root, nothing else, written
//! to a temporary name and checked with `visudo` BEFORE it becomes active, and checked again after (a
//! broken sudoers file locks everyone out of sudo, so a rule that fails the check is removed); (3) the
//! udev rule that gives the user read-only access to USB-attached disks, so building a delta (a
//! read-only step) needs no rights at all. The elevated entry point trusts nothing it is told: it
//! re-runs every card gate itself (`core::cardapply`). All system touching goes through the `System`
//! trait and a `Paths` value, so the whole install, status and uninstall logic is tested against a
//! temporary folder and a fake system, never against `/etc`.
//! Staleness: the installed copy is a copy, so a newer program does not change it. Whether it is still
//! good enough is decided by the protocol number the copy reports about itself (`helper-protocol`, see
//! `helperproto`), never by comparing builds, bytes or modification times: a rebuild alone changes nothing,
//! and a copy that is too old, lacks an entry point or cannot say is refused before it is asked to write.
#![cfg_attr(not(unix), allow(dead_code, unused_variables))]
use super::helperproto::{self, AskError, Compat, HelperProtocol};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Folder of the root-owned copy.
pub const HELPER_DIR: &str = "/usr/local/lib/switch-sd-mgr";
/// The root-owned copy itself: the only program the sudo rule names.
pub const HELPER_BINARY: &str = "/usr/local/lib/switch-sd-mgr/switch-sd-mgr";
/// The sudo drop-in.
pub const SUDOERS_FILE: &str = "/etc/sudoers.d/switch-sd-mgr";
/// The udev rule that grants read-only access to USB disks.
pub const UDEV_RULE_FILE: &str = "/etc/udev/rules.d/99-switch-sd-mgr-read.rules";
/// The hidden command the rule allows.
pub const ENTRY_POINT: &str = "elevated-apply";
/// First words of every file this module writes: lets `helper-uninstall` recognise its own files.
pub const MARKER: &str = "Managed by switch-sd-mgr helper-install";
/// Where the removed shell helper installed its root-owned scripts.
pub const LEGACY_SBIN: &str = concat!("/usr/local/", "sbin");
/// The four scripts of the removed shell helper (installed as `switch-sd-mgr-<name>` in `LEGACY_SBIN`).
const LEGACY_SCRIPTS: [&str; 4] = [
    "repair-sd-fat",
    "prepare-testsd",
    "patch-card-boot-regions",
    "apply-delta",
];
/// What the removed helper left inside `HELPER_DIR`.
const LEGACY_LIB_FILES: [&str; 3] = ["lib/cards.sh", "hash-device.py", "apply-delta.py"];
/// Words that mark a sudo or udev file as the removed helper's (it named its scripts and its rule file).
const LEGACY_SUDOERS_HINT: &str = concat!("/usr/local/", "sbin/switch-sd-mgr-");
const LEGACY_UDEV_HINT: &str = "99-switch-sd-mgr-read.rules";
/// The command a person runs once, for a binary installed on the PATH.
pub const SETUP_COMMAND: &str = "sudo switch-sd-mgr helper-install";

/// Where everything goes; tests point it at a temporary folder.
#[derive(Debug, Clone)]
pub struct Paths {
    pub dir: PathBuf,
    pub sudoers: PathBuf,
    pub udev_rule: PathBuf,
    /// Where the removed shell helper put its root-owned scripts (cleaned up when found).
    pub legacy_sbin: PathBuf,
}

impl Paths {
    pub fn system() -> Self {
        Self {
            dir: HELPER_DIR.into(),
            sudoers: SUDOERS_FILE.into(),
            udev_rule: UDEV_RULE_FILE.into(),
            legacy_sbin: LEGACY_SBIN.into(),
        }
    }

    /// The same layout below `root` (tests).
    pub fn under(root: &Path) -> Self {
        let rel = |p: &str| root.join(p.trim_start_matches('/'));
        Self {
            dir: rel(HELPER_DIR),
            sudoers: rel(SUDOERS_FILE),
            udev_rule: rel(UDEV_RULE_FILE),
            legacy_sbin: rel(LEGACY_SBIN),
        }
    }

    pub fn binary(&self) -> PathBuf {
        self.dir.join("switch-sd-mgr")
    }
}

/// Everything the install touches that is not a plain file in `Paths`.
pub trait System {
    fn is_root(&self) -> bool;
    /// Makes `path` owned by root:root.
    fn chown_root(&self, path: &Path) -> io::Result<()>;
    /// `visudo -c -f FILE`: the syntax check of one drop-in.
    fn check_sudoers_file(&self, path: &Path) -> Result<(), String>;
    /// `visudo -c`: the check of the whole sudo configuration with every drop-in.
    fn check_sudoers_all(&self) -> Result<(), String>;
    fn find_setfacl(&self) -> Option<PathBuf>;
    fn reload_udev(&self) -> Result<(), String>;
    /// Whether `user` may run the entry point of `binary` without a password (None: could not tell).
    fn passwordless(&self, user: &str, binary: &Path) -> Option<bool>;
    /// What the installed copy `binary` says about itself (`helper-protocol`), asked as the current user.
    fn ask_protocol(&self, binary: &Path) -> Result<HelperProtocol, AskError>;
}

/// The live system.
pub struct RealSystem;

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let output = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{program} could not be run: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let text = String::from_utf8_lossy(&output.stderr);
        let first = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("it reported a problem");
        Err(format!("{program} said: {}", first.trim()))
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/usr/sbin", "/bin", "/sbin", "/usr/local/bin"]
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

impl System for RealSystem {
    fn is_root(&self) -> bool {
        super::elevate::is_privileged()
    }

    fn chown_root(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::chown(path, Some(0), Some(0))
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
    }

    fn check_sudoers_file(&self, path: &Path) -> Result<(), String> {
        let visudo =
            on_path("visudo").ok_or("visudo was not found, so the sudo rule cannot be checked")?;
        run(
            &visudo.display().to_string(),
            &["-c", "-q", "-f", &path.display().to_string()],
        )
    }

    fn check_sudoers_all(&self) -> Result<(), String> {
        let visudo =
            on_path("visudo").ok_or("visudo was not found, so the sudo rule cannot be checked")?;
        run(&visudo.display().to_string(), &["-c", "-q"])
    }

    fn find_setfacl(&self) -> Option<PathBuf> {
        on_path("setfacl")
    }

    fn reload_udev(&self) -> Result<(), String> {
        let udevadm = on_path("udevadm").ok_or("udevadm was not found")?;
        let program = udevadm.display().to_string();
        run(&program, &["control", "--reload"])?;
        run(
            &program,
            &["trigger", "--subsystem-match=block", "--action=change"],
        )
    }

    fn passwordless(&self, user: &str, binary: &Path) -> Option<bool> {
        let sudo = on_path("sudo")?;
        if user.is_empty() && self.is_root() {
            return None;
        }
        let mut command = std::process::Command::new(sudo);
        // As root, `-U` asks what another user may run; as that user, plain `-l` does.
        if self.is_root() {
            command.args(["-n", "-U", user, "-l"]);
        } else {
            command.args(["-n", "-l"]);
        }
        command
            .arg(binary)
            .args([ENTRY_POINT, "--probe"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()
            .map(|s| s.success())
    }

    fn ask_protocol(&self, binary: &Path) -> Result<HelperProtocol, AskError> {
        use std::sync::Mutex;
        // The answer is remembered for as long as the installed file itself is the same file (the
        // status is asked for often); a reinstall replaces the file and so asks again. A copy that
        // could not be run is never remembered.
        type Key = (PathBuf, u64, Option<std::time::SystemTime>);
        static MEMO: Mutex<Option<(Key, Result<HelperProtocol, AskError>)>> = Mutex::new(None);
        let key: Key = {
            let meta =
                std::fs::metadata(binary).map_err(|e| AskError::CouldNotRun(e.to_string()))?;
            (binary.to_path_buf(), meta.len(), meta.modified().ok())
        };
        if let Ok(memo) = MEMO.lock()
            && let Some((known, answer)) = memo.as_ref()
            && *known == key
        {
            return answer.clone();
        }
        let answer = helperproto::ask(binary);
        if !matches!(answer, Err(AskError::CouldNotRun(_)))
            && let Ok(mut memo) = MEMO.lock()
        {
            *memo = Some((key, answer.clone()));
        }
        answer
    }
}

// ---------------------------------------------------------------------------------------------
// Pure rendering and validation

/// A conservative account name: letters, digits, `_`, `.` and `-`, starting with a letter or `_`.
/// Anything else (spaces, `#`, `!`, `,`, `:`, `=`, a leading `%` or `+`) could change what the sudoers
/// line means, so it is refused rather than quoted.
pub fn valid_user_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    first_ok
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        && !name.eq_ignore_ascii_case("root")
        && !name.eq_ignore_ascii_case("ALL")
}

/// A path that can be written into a sudoers or udev line without escaping.
pub fn plain_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with('/')
        && !text.contains("..")
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+'))
}

/// The sudoers drop-in: this user, as root, may run exactly `<binary> elevated-apply <anything>`.
pub fn render_sudoers(user: &str, binary: &Path) -> Result<String, String> {
    if !valid_user_name(user) {
        return Err(format!(
            "`{user}` is not an account name this setup will write into the sudo rule"
        ));
    }
    if !plain_path(binary) {
        return Err(format!(
            "{} has characters that cannot go into a sudo rule safely",
            binary.display()
        ));
    }
    Ok(format!(
        "# {MARKER}. Remove with: sudo switch-sd-mgr helper-uninstall\n\
         # Lets {user} run exactly the card-write entry point of the root-owned copy of switch-sd-mgr\n\
         # without a password. The entry point re-checks every safety gate itself: a USB card only,\n\
         # never the main card, only the emuMMC partition, the old bytes must match, an undo file is\n\
         # written and checked first, and everything is read back afterwards.\n\
         {user} ALL=(root) NOPASSWD: {binary} {ENTRY_POINT} *\n",
        binary = binary.display()
    ))
}

/// The udev rule: a read-only ACL for `user` on every USB-attached disk and partition.
pub fn render_udev_rule(user: &str, setfacl: &Path) -> Result<String, String> {
    if !valid_user_name(user) || !plain_path(setfacl) {
        return Err(
            "the account name or the setfacl path cannot go into a udev rule safely".into(),
        );
    }
    Ok(format!(
        "# {MARKER}. Remove with: sudo switch-sd-mgr helper-uninstall\n\
         # Read-only raw access to USB-attached disks for {user}, so switch-sd-mgr can read a\n\
         # partition-based emuMMC and build deltas without running as root. The ACL grants \"r\" only,\n\
         # never write; internal drives are never matched; it is re-applied every time a card is plugged in.\n\
         ACTION==\"add|change\", SUBSYSTEM==\"block\", ENV{{DEVTYPE}}==\"disk|partition\", ENV{{ID_BUS}}==\"usb\", RUN+=\"{setfacl} -m u:{user}:r $env{{DEVNAME}}\"\n",
        setfacl = setfacl.display()
    ))
}

// ---------------------------------------------------------------------------------------------
// Files

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Writes `bytes` (or a copy of `source`) to `dir/.name.new`, then renames it over `dir/name`, so a
/// reader never sees a half-written file. The new file is owned by root and has `mode`.
fn place_file(
    sys: &dyn System,
    set_owner: bool,
    dir: &Path,
    name: &str,
    mode: u32,
    content: Content<'_>,
) -> io::Result<PathBuf> {
    let temp = dir.join(format!(".{name}.new"));
    let _ = std::fs::remove_file(&temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
    }
    let mut out = options.open(&temp)?;
    let result = (|| -> io::Result<()> {
        match content {
            Content::Bytes(bytes) => out.write_all(bytes)?,
            Content::CopyOf(source) => {
                let mut input = std::fs::File::open(source)?;
                io::copy(&mut input, &mut out)?;
            }
        }
        // The creation mode is cut by the umask: set the exact mode afterwards.
        #[cfg(unix)]
        out.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(mode))?;
        out.sync_all()?;
        if set_owner {
            sys.chown_root(&temp)?;
        }
        Ok(())
    })();
    drop(out);
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    Ok(temp)
}

enum Content<'a> {
    Bytes(&'a [u8]),
    CopyOf(&'a Path),
}

fn make_dir_owned_by_root(sys: &dyn System, set_owner: bool, dir: &Path) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if !meta.is_dir() {
            return Err(format!(
                "{} exists but is not a folder (or is a link); remove it and run this again",
                dir.display()
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if set_owner && meta.uid() != 0 {
                return Err(format!(
                    "{} exists and is not owned by root, so it cannot be trusted; remove it and run this again",
                    dir.display()
                ));
            }
        }
    } else {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .map_err(|e| format!("cannot set the permissions of {}: {e}", dir.display()))?;
    if set_owner {
        sys.chown_root(dir)
            .map_err(|e| format!("cannot make {} owned by root: {e}", dir.display()))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Install

#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// The account that may use the helper without a password.
    pub user: String,
    /// The program to copy (a running copy of this program).
    pub source: PathBuf,
    /// Also install the udev read rule.
    pub udev_rule: bool,
    /// Production sets owners to root; tests (not root) do not.
    pub set_owner: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InstallReport {
    pub user: String,
    pub helper_binary: String,
    pub sudoers_file: String,
    pub udev_rule_file: Option<String>,
    /// Whether the user can now run the entry point without a password (None: could not be tested).
    pub passwordless_verified: Option<bool>,
    /// Files of the removed shell helper that were found and removed (the old sudo rule is replaced).
    pub legacy_removed: Vec<String>,
    /// Things that did not stop the install but a person should know.
    pub warnings: Vec<String>,
}

/// What is already at a path we write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Existing {
    Absent,
    /// Written by this program.
    Ours,
    /// Written by the removed shell helper.
    Legacy,
    /// Someone else's: never overwritten or removed.
    Foreign,
}

fn classify(path: &Path, legacy_hint: &str) -> Existing {
    if std::fs::symlink_metadata(path).is_err() {
        return Existing::Absent;
    }
    match std::fs::read_to_string(path) {
        Ok(text) if text.contains(MARKER) => Existing::Ours,
        Ok(text) if text.contains(legacy_hint) => Existing::Legacy,
        _ => Existing::Foreign,
    }
}

/// Removes the root-owned files the removed shell helper left (exact names only, regular files only).
fn remove_legacy_files(paths: &Paths) -> Vec<String> {
    let mut candidates: Vec<PathBuf> = LEGACY_SCRIPTS
        .iter()
        .map(|name| paths.legacy_sbin.join(format!("switch-sd-mgr-{name}")))
        .collect();
    candidates.extend(LEGACY_LIB_FILES.iter().map(|name| paths.dir.join(name)));
    let mut removed = Vec::new();
    for file in candidates {
        let is_file = std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file());
        if is_file && std::fs::remove_file(&file).is_ok() {
            removed.push(file.display().to_string());
        }
    }
    let _ = std::fs::remove_dir(paths.dir.join("lib"));
    removed
}

pub fn install(
    paths: &Paths,
    sys: &dyn System,
    options: &InstallOptions,
) -> Result<InstallReport, String> {
    if options.set_owner && !sys.is_root() {
        return Err(format!(
            "this setup changes system files, so it needs administrator rights: run `{SETUP_COMMAND}` (nothing was changed)"
        ));
    }
    let binary = paths.binary();
    // Render and check the rule first: nothing is changed on disk if it cannot be made valid.
    let sudoers_text = render_sudoers(&options.user, &binary)?;
    let sudoers_dir = paths
        .sudoers
        .parent()
        .ok_or("the sudoers path has no folder")?;
    if !sudoers_dir.is_dir() {
        return Err(format!(
            "{} does not exist: this system's sudo does not read drop-in files, so the passwordless rule cannot be installed safely (nothing was changed)",
            sudoers_dir.display()
        ));
    }
    let existing_sudoers = classify(&paths.sudoers, LEGACY_SUDOERS_HINT);
    if existing_sudoers == Existing::Foreign {
        return Err(format!(
            "{} already exists and was not written by this program, so it was not touched; rename or remove it and run this again (nothing was changed)",
            paths.sudoers.display()
        ));
    }
    let previous_sudoers = std::fs::read(&paths.sudoers).ok();
    let sudoers_temp = place_file(
        sys,
        options.set_owner,
        sudoers_dir,
        file_name(&paths.sudoers)?,
        0o440,
        Content::Bytes(sudoers_text.as_bytes()),
    )
    .map_err(|e| format!("cannot write the sudo rule: {e}"))?;
    if let Err(why) = sys.check_sudoers_file(&sudoers_temp) {
        let _ = std::fs::remove_file(&sudoers_temp);
        return Err(format!(
            "the sudo rule did not pass the sudo syntax check ({why}); nothing was installed and sudo is untouched"
        ));
    }

    // The root-owned copy of this program.
    let installed = (|| -> Result<PathBuf, String> {
        make_dir_owned_by_root(sys, options.set_owner, &paths.dir)?;
        let temp = place_file(
            sys,
            options.set_owner,
            &paths.dir,
            file_name(&binary)?,
            0o755,
            Content::CopyOf(&options.source),
        )
        .map_err(|e| format!("cannot copy the program into {}: {e}", paths.dir.display()))?;
        let want =
            sha256_file(&options.source).map_err(|e| format!("cannot read the program: {e}"))?;
        let got = sha256_file(&temp).map_err(|e| format!("cannot read the copy back: {e}"))?;
        if want != got {
            let _ = std::fs::remove_file(&temp);
            return Err(
                "the copy of the program did not read back identical; nothing was installed".into(),
            );
        }
        std::fs::rename(&temp, &binary)
            .map_err(|e| format!("cannot put the program in place: {e}"))?;
        Ok(binary.clone())
    })();
    if let Err(error) = installed {
        let _ = std::fs::remove_file(&sudoers_temp);
        return Err(error);
    }

    // Activate the rule last, so it never points at a program that is not there yet.
    std::fs::rename(&sudoers_temp, &paths.sudoers).map_err(|e| {
        let _ = std::fs::remove_file(&sudoers_temp);
        format!("cannot activate the sudo rule: {e}")
    })?;
    if let Err(why) = sys.check_sudoers_all() {
        // Put back what was there before (the old rule, if any), so sudo works as it did.
        match &previous_sudoers {
            Some(old) => {
                // A new file, not a write into the read-only one that was just activated.
                let _ = std::fs::remove_file(&paths.sudoers);
                let _ = std::fs::write(&paths.sudoers, old);
                #[cfg(unix)]
                let _ = std::fs::set_permissions(
                    &paths.sudoers,
                    std::os::unix::fs::PermissionsExt::from_mode(0o440),
                );
            }
            None => {
                let _ = std::fs::remove_file(&paths.sudoers);
            }
        }
        return Err(format!(
            "sudo's own check of all its rules failed after the new rule was added ({why}); the rule was removed again so sudo works as before"
        ));
    }
    let mut legacy_removed = remove_legacy_files(paths);
    if existing_sudoers == Existing::Legacy {
        legacy_removed.push(format!(
            "{} (the old sudo rule, replaced by the new one)",
            paths.sudoers.display()
        ));
    }

    let mut warnings = Vec::new();
    let mut udev_rule_file = None;
    if options.udev_rule && classify(&paths.udev_rule, LEGACY_UDEV_HINT) == Existing::Foreign {
        warnings.push(format!(
            "{} already exists and was not written by this program, so it was left as it is",
            paths.udev_rule.display()
        ));
    } else if options.udev_rule {
        match sys.find_setfacl() {
            None => warnings.push(
                "setfacl was not found (install the `acl` package), so the read-only access rule for the card reader was not installed; building a change still works when you run it with administrator rights"
                    .to_string(),
            ),
            Some(setfacl) => match install_udev_rule(paths, sys, options, &setfacl) {
                Ok(()) => {
                    udev_rule_file = Some(paths.udev_rule.display().to_string());
                    if let Err(why) = sys.reload_udev() {
                        warnings.push(format!(
                            "the card reader access rule is installed but udev did not reload it ({why}); unplug and plug the card in again"
                        ));
                    }
                }
                Err(why) => warnings.push(format!(
                    "the card reader access rule was not installed: {why}"
                )),
            },
        }
    }
    let passwordless_verified = sys.passwordless(&options.user, &binary);
    if passwordless_verified == Some(false) {
        warnings.push(
            "sudo does not report the new rule for this account: check that /etc/sudoers includes /etc/sudoers.d".to_string(),
        );
    }
    Ok(InstallReport {
        user: options.user.clone(),
        helper_binary: binary.display().to_string(),
        sudoers_file: paths.sudoers.display().to_string(),
        udev_rule_file,
        passwordless_verified,
        legacy_removed,
        warnings,
    })
}

fn install_udev_rule(
    paths: &Paths,
    sys: &dyn System,
    options: &InstallOptions,
    setfacl: &Path,
) -> Result<(), String> {
    let text = render_udev_rule(&options.user, setfacl)?;
    let dir = paths
        .udev_rule
        .parent()
        .ok_or("the udev rule path has no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = place_file(
        sys,
        options.set_owner,
        dir,
        file_name(&paths.udev_rule)?,
        0o644,
        Content::Bytes(text.as_bytes()),
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &paths.udev_rule).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        e.to_string()
    })
}

fn file_name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{} has no file name", path.display()))
}

// ---------------------------------------------------------------------------------------------
// Uninstall

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UninstallReport {
    pub removed: Vec<String>,
    pub warnings: Vec<String>,
}

/// Removes what `install` put in place (and only that): the sudo rule first, so the passwordless route
/// closes before anything else changes. A file of the same name that this program did not write is left
/// alone and reported.
pub fn uninstall(
    paths: &Paths,
    sys: &dyn System,
    set_owner: bool,
) -> Result<UninstallReport, String> {
    if set_owner && !sys.is_root() {
        return Err("removing the helper changes system files, so it needs administrator rights: run `sudo switch-sd-mgr helper-uninstall` (nothing was changed)".to_string());
    }
    let mut removed = Vec::new();
    let mut warnings = Vec::new();
    for (rule, hint) in [
        (&paths.sudoers, LEGACY_SUDOERS_HINT),
        (&paths.udev_rule, LEGACY_UDEV_HINT),
    ] {
        match classify(rule, hint) {
            Existing::Absent => continue,
            Existing::Ours | Existing::Legacy => {}
            Existing::Foreign => {
                warnings.push(format!(
                    "{} was not written by this program, so it was left alone",
                    rule.display()
                ));
                continue;
            }
        }
        std::fs::remove_file(rule).map_err(|e| format!("cannot remove {}: {e}", rule.display()))?;
        removed.push(rule.display().to_string());
        if rule == &paths.udev_rule
            && let Err(why) = sys.reload_udev()
        {
            warnings.push(format!(
                "udev did not reload ({why}); the access rule ends at the next restart"
            ));
        }
    }
    removed.extend(remove_legacy_files(paths));
    let binary = paths.binary();
    if binary.exists() {
        std::fs::remove_file(&binary)
            .map_err(|e| format!("cannot remove {}: {e}", binary.display()))?;
        removed.push(binary.display().to_string());
    }
    // The folder only if it is now empty: it is ours alone, but never recurse into a root folder.
    if paths.dir.is_dir() && std::fs::remove_dir(&paths.dir).is_ok() {
        removed.push(paths.dir.display().to_string());
    }
    Ok(UninstallReport { removed, warnings })
}

// ---------------------------------------------------------------------------------------------
// Status (no rights needed)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperState {
    pub binary: String,
    pub installed: bool,
    /// What the installed copy reported about itself (None: not installed, or it could not say).
    pub protocol: Option<HelperProtocol>,
    /// Whether this program may hand the card write to the installed copy (None: nothing installed).
    pub compat: Option<Compat>,
    pub udev_rule_installed: bool,
    /// Whether sudo lets this account run the entry point without a password (None: not tested).
    pub passwordless: Option<bool>,
}

/// What is installed, and whether the installed copy is still good enough for this program: decided by
/// the protocol the copy reports (`helperproto::judge`), never by comparing builds, bytes or times.
pub fn state(paths: &Paths, sys: &dyn System) -> HelperState {
    let binary = paths.binary();
    let installed = std::fs::metadata(&binary).is_ok_and(|m| m.is_file());
    let answer = installed.then(|| sys.ask_protocol(&binary));
    let compat = answer.as_ref().map(helperproto::judge_for_this_build);
    let passwordless = if installed {
        sys.passwordless("", &binary)
    } else {
        None
    };
    HelperState {
        binary: binary.display().to_string(),
        installed,
        protocol: answer.and_then(Result::ok),
        compat,
        udev_rule_installed: paths.udev_rule.is_file(),
        passwordless,
    }
}

/// The write gate for the installed copy: `Ok` when nothing is installed (the operating system's own
/// prompt is used then) or when the copy is current; the plain reason when the copy must be reinstalled.
pub fn gate(paths: &Paths, sys: &dyn System) -> Result<(), String> {
    match state(paths, sys).compat {
        Some(Compat::NeedsReinstall(reason)) => Err(reason),
        Some(Compat::Current) | None => Ok(()),
    }
}

/// The account that started a `sudo` or `pkexec` run: from the tool's own variables (an unprivileged
/// caller cannot forge them for a root process), checked against the account database.
#[cfg(unix)]
pub fn invoking_user(explicit: Option<&str>) -> Result<String, String> {
    use std::ffi::{CStr, CString};
    let from_uid = |uid: u32| -> Option<String> {
        // SAFETY: getpwuid returns static storage or null; the name is copied at once.
        unsafe {
            let pw = libc::getpwuid(uid);
            if pw.is_null() {
                return None;
            }
            Some(CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned())
        }
    };
    let name = if let Some(name) = explicit {
        name.to_string()
    } else {
        ["SUDO_UID", "PKEXEC_UID"]
            .iter()
            .find_map(|k| std::env::var(k).ok()?.parse::<u32>().ok())
            .and_then(from_uid)
            .ok_or("run it with sudo from your own account (`sudo switch-sd-mgr helper-install`), or pass --user NAME")?
    };
    if !valid_user_name(&name) {
        return Err(format!(
            "`{name}` is not an account name this setup accepts"
        ));
    }
    let c = CString::new(name.clone()).map_err(|_| "the account name is not valid".to_string())?;
    // SAFETY: getpwnam returns static storage or null; the uid is read at once.
    let uid = unsafe {
        let pw = libc::getpwnam(c.as_ptr());
        if pw.is_null() {
            return Err(format!(
                "there is no account called `{name}` on this computer"
            ));
        }
        (*pw).pw_uid
    };
    if uid == 0 {
        return Err("the passwordless rule is for your own account, not root".into());
    }
    Ok(name)
}

#[cfg(not(unix))]
pub fn invoking_user(_explicit: Option<&str>) -> Result<String, String> {
    Err("the passwordless helper exists on Linux only".into())
}

/// The root-owned copy the passwordless sudo route runs (Linux), when it is installed.
pub fn installed_copy() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let copy = Paths::system().binary();
    std::fs::metadata(&copy).ok()?.is_file().then_some(copy)
}

/// The path of the program running now, read from the kernel so a replaced file on disk is not
/// mistaken for it.
pub fn running_program() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let own = PathBuf::from("/proc/self/exe");
        if own.exists() {
            return Ok(own);
        }
    }
    std::env::current_exe()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        root: bool,
        sudoers_ok: bool,
        all_ok: bool,
        setfacl: Option<PathBuf>,
        calls: RefCell<Vec<String>>,
        /// What the installed copy answers when asked its protocol.
        protocol: Result<HelperProtocol, AskError>,
    }

    impl Fake {
        fn good() -> Self {
            Self {
                root: true,
                sudoers_ok: true,
                all_ok: true,
                setfacl: Some("/usr/bin/setfacl".into()),
                calls: RefCell::new(Vec::new()),
                protocol: Ok(HelperProtocol::ours()),
            }
        }
    }

    impl System for Fake {
        fn is_root(&self) -> bool {
            self.root
        }
        fn chown_root(&self, _: &Path) -> io::Result<()> {
            Ok(())
        }
        fn check_sudoers_file(&self, path: &Path) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .push(format!("check-file {}", path.display()));
            if self.sudoers_ok {
                Ok(())
            } else {
                Err("syntax error".into())
            }
        }
        fn check_sudoers_all(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("check-all".into());
            if self.all_ok {
                Ok(())
            } else {
                Err("syntax error".into())
            }
        }
        fn find_setfacl(&self) -> Option<PathBuf> {
            self.setfacl.clone()
        }
        fn reload_udev(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("udev".into());
            Ok(())
        }
        fn passwordless(&self, _: &str, _: &Path) -> Option<bool> {
            Some(true)
        }
        fn ask_protocol(&self, _: &Path) -> Result<HelperProtocol, AskError> {
            self.calls.borrow_mut().push("ask-protocol".into());
            self.protocol.clone()
        }
    }

    fn sandbox(name: &str) -> (PathBuf, Paths, PathBuf) {
        let root = std::env::temp_dir().join(format!("ssm-helper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::under(&root);
        std::fs::create_dir_all(paths.sudoers.parent().unwrap()).unwrap();
        let source = root.join("running-program");
        std::fs::write(&source, b"pretend this is the program").unwrap();
        (root, paths, source)
    }

    fn options(source: &Path) -> InstallOptions {
        InstallOptions {
            user: "kid".into(),
            source: source.to_path_buf(),
            udev_rule: true,
            set_owner: false,
        }
    }

    #[test]
    fn the_sudo_rule_names_one_user_one_root_owned_program_and_one_entry_point() {
        let rule = render_sudoers("kid", Path::new(HELPER_BINARY)).unwrap();
        let line = rule.lines().find(|l| !l.starts_with('#')).unwrap();
        assert_eq!(
            line,
            "kid ALL=(root) NOPASSWD: /usr/local/lib/switch-sd-mgr/switch-sd-mgr elevated-apply *"
        );
        assert!(rule.contains(MARKER));
        // Exactly one non-comment line: nothing else is granted.
        assert_eq!(rule.lines().filter(|l| !l.starts_with('#')).count(), 1);
    }

    #[test]
    fn names_and_paths_that_could_change_the_meaning_of_a_rule_are_refused() {
        for bad in [
            "",
            "root",
            "ALL",
            "a b",
            "a,b",
            "a#b",
            "%wheel",
            "+group",
            "a:b",
            "a=b",
            "a!b",
            "-x",
            "kid\nroot ALL=(ALL) NOPASSWD: ALL",
            "1abc",
        ] {
            assert!(!valid_user_name(bad), "{bad:?} must be refused");
            assert!(render_sudoers(bad, Path::new(HELPER_BINARY)).is_err());
        }
        for good in ["kid", "k1d0r", "_svc", "first.last", "a-b"] {
            assert!(valid_user_name(good), "{good}");
        }
        for bad in [
            "relative/path",
            "/a b/c",
            "/a/../b",
            "/a;rm",
            "/a\nb",
            "/a*b",
        ] {
            assert!(!plain_path(Path::new(bad)), "{bad:?}");
        }
        assert!(plain_path(Path::new(HELPER_BINARY)));
        assert!(render_sudoers("kid", Path::new("/with space/x")).is_err());
    }

    #[test]
    fn the_udev_rule_grants_read_only_and_only_for_usb_disks() {
        let rule = render_udev_rule("kid", Path::new("/usr/bin/setfacl")).unwrap();
        let line = rule.lines().find(|l| !l.starts_with('#')).unwrap();
        assert!(line.contains("ENV{ID_BUS}==\"usb\""));
        assert!(line.contains("-m u:kid:r "));
        assert!(!line.contains(":rw"));
        assert!(render_udev_rule("a b", Path::new("/usr/bin/setfacl")).is_err());
    }

    #[test]
    fn install_places_a_copy_a_rule_and_a_udev_rule_and_checks_sudo_twice() {
        let (root, paths, source) = sandbox("ok");
        let sys = Fake::good();
        let report = install(&paths, &sys, &options(&source)).unwrap();
        assert_eq!(
            std::fs::read(paths.binary()).unwrap(),
            b"pretend this is the program"
        );
        let rule = std::fs::read_to_string(&paths.sudoers).unwrap();
        assert!(rule.contains("kid ALL=(root) NOPASSWD:"));
        assert!(rule.contains(&paths.binary().display().to_string()));
        assert!(
            std::fs::read_to_string(&paths.udev_rule)
                .unwrap()
                .contains("u:kid:r")
        );
        assert_eq!(report.passwordless_verified, Some(true));
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let calls = sys.calls.borrow();
        assert!(
            calls[0].starts_with("check-file "),
            "the rule is checked before it is active: {calls:?}"
        );
        assert!(calls.contains(&"check-all".to_string()));
        // No temporary file is left behind.
        for dir in [
            paths.dir.clone(),
            paths.sudoers.parent().unwrap().to_path_buf(),
        ] {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                assert!(
                    !entry.file_name().to_string_lossy().starts_with('.'),
                    "{:?}",
                    entry.path()
                );
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&paths.sudoers), 0o440);
            assert_eq!(mode(&paths.binary()), 0o755);
            assert_eq!(mode(&paths.dir), 0o755);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_rule_that_fails_the_sudo_check_installs_nothing() {
        let (root, paths, source) = sandbox("bad");
        let sys = Fake {
            sudoers_ok: false,
            ..Fake::good()
        };
        let error = install(&paths, &sys, &options(&source)).unwrap_err();
        assert!(error.contains("nothing was installed"), "{error}");
        assert!(!paths.sudoers.exists());
        assert!(!paths.binary().exists());
        let left: Vec<_> = std::fs::read_dir(paths.sudoers.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert!(left.is_empty(), "a temporary file was left: {left:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_failing_whole_sudo_check_removes_the_rule_again() {
        let (root, paths, source) = sandbox("all");
        let sys = Fake {
            all_ok: false,
            ..Fake::good()
        };
        let error = install(&paths, &sys, &options(&source)).unwrap_err();
        assert!(error.contains("removed again"), "{error}");
        assert!(
            !paths.sudoers.exists(),
            "a rule that breaks sudo must not stay"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn install_needs_administrator_rights_and_changes_nothing_without_them() {
        let (root, paths, source) = sandbox("noroot");
        let sys = Fake {
            root: false,
            ..Fake::good()
        };
        let mut o = options(&source);
        o.set_owner = true;
        let error = install(&paths, &sys, &o).unwrap_err();
        assert!(error.contains("helper-install"), "{error}");
        assert!(!paths.binary().exists() && !paths.sudoers.exists());
        // The error tells the one command to run.
        assert!(error.contains(SETUP_COMMAND));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_setfacl_is_a_warning_not_a_failure() {
        let (root, paths, source) = sandbox("nofacl");
        let sys = Fake {
            setfacl: None,
            ..Fake::good()
        };
        let report = install(&paths, &sys, &options(&source)).unwrap();
        assert!(report.udev_rule_file.is_none());
        assert!(report.warnings.iter().any(|w| w.contains("setfacl")));
        assert!(paths.sudoers.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn installing_again_replaces_the_copy_and_a_new_build_alone_never_makes_it_stale() {
        let (root, paths, source) = sandbox("again");
        let sys = Fake::good();
        install(&paths, &sys, &options(&source)).unwrap();
        let before = state(&paths, &sys);
        assert!(before.installed);
        assert_eq!(before.compat, Some(Compat::Current));
        assert_eq!(before.protocol, Some(HelperProtocol::ours()));
        assert!(before.udev_rule_installed);
        // The program is rebuilt (other bytes, newer time): the installed copy still reports the same
        // protocol, so it is still current. This is the whole point of the protocol number.
        std::fs::write(&source, b"a newer program build").unwrap();
        assert_eq!(state(&paths, &sys).compat, Some(Compat::Current));
        // A reinstall still replaces the copy with the running program.
        install(&paths, &sys, &options(&source)).unwrap();
        assert_eq!(
            std::fs::read(paths.binary()).unwrap(),
            b"a newer program build"
        );
        assert_eq!(state(&paths, &sys).compat, Some(Compat::Current));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_installed_copy_with_an_older_protocol_needs_a_reinstall_and_the_gate_refuses_it() {
        let (root, paths, source) = sandbox("older");
        let mut sys = Fake::good();
        install(&paths, &sys, &options(&source)).unwrap();
        let mut older = HelperProtocol::ours();
        older.protocol = helperproto::MIN_HELPER_PROTOCOL.saturating_sub(1);
        sys.protocol = Ok(older);
        let s = state(&paths, &sys);
        assert!(matches!(s.compat, Some(Compat::NeedsReinstall(_))), "{s:?}");
        assert!(gate(&paths, &sys).unwrap_err().contains("protocol"));
        // A copy made before protocol numbers existed cannot say, so it is refused too.
        sys.protocol = Err(AskError::NotReported);
        assert!(gate(&paths, &sys).unwrap_err().contains("older version"));
        // A copy that lacks the entry point the program calls is refused by name.
        let mut no_verb = HelperProtocol::ours();
        no_verb.verbs.clear();
        sys.protocol = Ok(no_verb);
        assert!(gate(&paths, &sys).unwrap_err().contains("elevated-apply"));
        // A current copy passes.
        sys.protocol = Ok(HelperProtocol::ours());
        assert_eq!(gate(&paths, &sys), Ok(()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn with_nothing_installed_the_gate_passes_and_nothing_is_asked() {
        let (root, paths, _) = sandbox("gate-none");
        let sys = Fake::good();
        assert_eq!(gate(&paths, &sys), Ok(()));
        assert!(!sys.calls.borrow().iter().any(|c| c == "ask-protocol"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn status_of_nothing_installed_is_quiet() {
        let (root, paths, _) = sandbox("none");
        let s = state(&paths, &Fake::good());
        assert!(!s.installed && !s.udev_rule_installed);
        assert_eq!(s.compat, None);
        assert_eq!(s.protocol, None);
        assert_eq!(s.passwordless, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_removes_only_our_files_and_closes_the_rule_first() {
        let (root, paths, source) = sandbox("remove");
        let sys = Fake::good();
        install(&paths, &sys, &options(&source)).unwrap();
        let report = uninstall(&paths, &sys, false).unwrap();
        assert!(!paths.sudoers.exists() && !paths.binary().exists() && !paths.udev_rule.exists());
        assert!(!paths.dir.exists(), "the empty folder goes too");
        assert_eq!(
            report.removed[0],
            paths.sudoers.display().to_string(),
            "the rule goes first"
        );
        // Again: nothing to do, no error.
        assert!(uninstall(&paths, &sys, false).unwrap().removed.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_leaves_a_file_it_did_not_write_alone() {
        let (root, paths, _) = sandbox("foreign");
        std::fs::write(&paths.sudoers, "someone else's rule\n").unwrap();
        let report = uninstall(&paths, &Fake::good(), false).unwrap();
        assert!(paths.sudoers.exists());
        assert!(report.warnings.iter().any(|w| w.contains("left alone")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_helper_folder_is_refused() {
        let (root, paths, source) = sandbox("link");
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(paths.dir.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &paths.dir).unwrap();
        let error = install(&paths, &Fake::good(), &options(&source)).unwrap_err();
        assert!(error.contains("not a folder"), "{error}");
        assert!(
            !paths.sudoers.exists(),
            "the rule is not activated when the copy failed"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// Lays out what the removed shell helper left on a machine that used it.
    fn legacy_layout(paths: &Paths) -> Vec<PathBuf> {
        std::fs::create_dir_all(&paths.legacy_sbin).unwrap();
        std::fs::create_dir_all(paths.dir.join("lib")).unwrap();
        let old_rule = format!(
            "kid ALL=(root) NOPASSWD: {}/switch-sd-mgr-{}\n",
            paths.legacy_sbin.display(),
            LEGACY_SCRIPTS[3]
        );
        std::fs::write(&paths.sudoers, old_rule).unwrap();
        std::fs::create_dir_all(paths.udev_rule.parent().unwrap()).unwrap();
        std::fs::write(
            &paths.udev_rule,
            "# ./tools/old/99-switch-sd-mgr-read.rules\nACTION==\"add\"\n",
        )
        .unwrap();
        let mut files = Vec::new();
        for name in LEGACY_SCRIPTS {
            let f = paths.legacy_sbin.join(format!("switch-sd-mgr-{name}"));
            std::fs::write(&f, "#!/bin/sh\n").unwrap();
            files.push(f);
        }
        for name in LEGACY_LIB_FILES {
            let f = paths.dir.join(name);
            std::fs::write(&f, "old").unwrap();
            files.push(f);
        }
        files
    }

    #[test]
    fn installing_over_the_removed_shell_helper_replaces_its_rule_and_removes_its_scripts() {
        let (root, paths, source) = sandbox("legacy");
        let files = legacy_layout(&paths);
        // An unrelated program in the same folder is not ours to remove.
        let other = paths.legacy_sbin.join("someone-elses-tool");
        std::fs::write(&other, "x").unwrap();
        let report = install(&paths, &Fake::good(), &options(&source)).unwrap();
        for f in &files {
            assert!(!f.exists(), "{} should be gone", f.display());
        }
        assert!(other.exists(), "only the helper's own names are removed");
        assert_eq!(
            report.legacy_removed.len(),
            files.len() + 1,
            "{:?}",
            report.legacy_removed
        );
        let rule = std::fs::read_to_string(&paths.sudoers).unwrap();
        assert!(rule.contains(MARKER) && !rule.contains(LEGACY_SUDOERS_HINT));
        assert!(
            std::fs::read_to_string(&paths.udev_rule)
                .unwrap()
                .contains(MARKER)
        );
        assert!(
            !paths.dir.join("lib").exists(),
            "the emptied lib folder goes too"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_also_cleans_up_the_removed_shell_helper() {
        let (root, paths, _) = sandbox("legacy-uninstall");
        let files = legacy_layout(&paths);
        let report = uninstall(&paths, &Fake::good(), false).unwrap();
        for f in &files {
            assert!(!f.exists());
        }
        assert!(!paths.sudoers.exists() && !paths.udev_rule.exists());
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_foreign_sudo_rule_of_the_same_name_blocks_the_install_and_is_never_overwritten() {
        let (root, paths, source) = sandbox("foreign-install");
        std::fs::write(&paths.sudoers, "someone else's rule\n").unwrap();
        let error = install(&paths, &Fake::good(), &options(&source)).unwrap_err();
        assert!(error.contains("was not written by this program"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&paths.sudoers).unwrap(),
            "someone else's rule\n"
        );
        assert!(!paths.binary().exists(), "nothing was installed");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_failing_whole_check_puts_the_previous_rule_back() {
        let (root, paths, source) = sandbox("restore");
        legacy_layout(&paths);
        let before = std::fs::read_to_string(&paths.sudoers).unwrap();
        let sys = Fake {
            all_ok: false,
            ..Fake::good()
        };
        let error = install(&paths, &sys, &options(&source)).unwrap_err();
        assert!(error.contains("removed again"), "{error}");
        assert_eq!(std::fs::read_to_string(&paths.sudoers).unwrap(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_defaults_are_the_documented_paths() {
        let p = Paths::system();
        assert_eq!(p.binary(), Path::new(HELPER_BINARY));
        assert_eq!(p.sudoers, Path::new(SUDOERS_FILE));
        assert!(SETUP_COMMAND.contains("helper-install"));
    }
}
