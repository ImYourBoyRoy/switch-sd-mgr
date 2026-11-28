// ./src-tauri/src/platform/elevate.rs
//! Asking the operating system for administrator rights for the one card-write step.
//! Operational Notes: this program never asks for, reads or stores a password. It re-runs ITS OWN
//! executable in the hidden `elevated-apply` mode through the platform's own prompt: polkit (`pkexec`)
//! or `sudo` on Linux, an "administrator privileges" dialog (`osascript`) on macOS, a UAC prompt
//! (`ShellExecute runas`) on Windows. The unprivileged side passes only the delta path, the card label,
//! the undo/result paths and a confirmation flag; the elevated process re-runs every gate from scratch.
//! Quoting is the dangerous part of any elevation, so every quoting function here is pure and tested
//! with hostile labels. Method selection is a pure function of a snapshot of the environment.
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

/// The operating system families this module knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
    MacOs,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Already running with administrator rights: run directly.
    AlreadyPrivileged,
    /// polkit's graphical or text prompt.
    Pkexec,
    /// `sudo -n`: works when the user's sudoers already allows it (no prompt).
    SudoNonInteractive,
    /// `sudo` in a terminal: sudo asks for the password itself.
    SudoTerminal,
    /// macOS "do shell script ... with administrator privileges".
    MacAdminPrompt,
    /// Windows UAC (`runas`).
    WindowsUac,
}

/// A snapshot of what the environment offers, so method choice is a pure function.
#[derive(Debug, Clone, Copy, Default)]
pub struct Env {
    pub privileged: bool,
    pub graphical_session: bool,
    pub terminal: bool,
    pub has_pkexec: bool,
    pub has_sudo: bool,
}

pub fn detect_env() -> Env {
    let on_path = |name: &str| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(name).is_file()))
    };
    Env {
        privileged: is_privileged(),
        graphical_session: std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some(),
        terminal: {
            use std::io::IsTerminal;
            std::io::stdin().is_terminal()
        },
        has_pkexec: on_path("pkexec"),
        has_sudo: on_path("sudo"),
    }
}

/// True when this process already has administrator rights.
pub fn is_privileged() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and cannot fail.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(windows)]
    {
        super::windows::is_elevated()
    }
}

/// Ordered candidates for getting administrator rights, best first. An empty list means there is no
/// way to ask (a headless system with neither polkit nor sudo): the caller says so plainly.
pub fn choose_methods(os: Os, env: &Env, forced: Option<&str>) -> Vec<Method> {
    if env.privileged {
        return vec![Method::AlreadyPrivileged];
    }
    match os {
        Os::Windows => vec![Method::WindowsUac],
        Os::MacOs => vec![Method::MacAdminPrompt],
        Os::Linux => {
            let mut all = Vec::new();
            match forced {
                Some("none") => return Vec::new(),
                Some("pkexec") => {
                    if env.has_pkexec {
                        all.push(Method::Pkexec);
                    }
                    return all;
                }
                Some("sudo-n") => {
                    if env.has_sudo {
                        all.push(Method::SudoNonInteractive);
                    }
                    return all;
                }
                Some("sudo") => {
                    if env.has_sudo {
                        all.push(Method::SudoNonInteractive);
                        if env.terminal {
                            all.push(Method::SudoTerminal);
                        }
                    }
                    return all;
                }
                _ => {}
            }
            // A passwordless sudo rule, if the user set one up, is the quietest route.
            if env.has_sudo {
                all.push(Method::SudoNonInteractive);
            }
            if env.has_pkexec && (env.graphical_session || env.terminal) {
                all.push(Method::Pkexec);
            }
            if env.has_sudo && env.terminal {
                all.push(Method::SudoTerminal);
            }
            all
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Quoting (pure)

/// POSIX shell single-quote quoting.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// An AppleScript string literal.
pub fn applescript_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// One argument quoted for `CommandLineToArgvW` (the rules Windows programs parse their command line by).
pub fn windows_quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// What to run elevated: this program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

impl Invocation {
    pub fn new(exe: impl Into<PathBuf>, args: Vec<String>) -> Self {
        Self {
            exe: exe.into(),
            args,
        }
    }
}

/// The argv that runs `inv` through `method` (program first). Windows and macOS use their own launch
/// calls; their argv is the shape those calls need.
pub fn argv_for(method: Method, inv: &Invocation) -> Vec<String> {
    let exe = inv.exe.display().to_string();
    match method {
        Method::AlreadyPrivileged => std::iter::once(exe).chain(inv.args.clone()).collect(),
        Method::Pkexec => ["pkexec".to_string(), exe]
            .into_iter()
            .chain(inv.args.clone())
            .collect(),
        Method::SudoNonInteractive => ["sudo".into(), "-n".into(), "--".into(), exe]
            .into_iter()
            .chain(inv.args.clone())
            .collect(),
        Method::SudoTerminal => ["sudo".into(), "--".into(), exe]
            .into_iter()
            .chain(inv.args.clone())
            .collect(),
        Method::MacAdminPrompt => {
            let command = std::iter::once(shell_quote(&exe))
                .chain(inv.args.iter().map(|a| shell_quote(a)))
                .collect::<Vec<_>>()
                .join(" ");
            vec![
                "osascript".into(),
                "-e".into(),
                format!(
                    "do shell script {} with administrator privileges",
                    applescript_quote(&command)
                ),
            ]
        }
        Method::WindowsUac => vec![exe, windows_parameters(&inv.args)],
    }
}

/// The parameter string for `ShellExecute`.
pub fn windows_parameters(args: &[String]) -> String {
    args.iter()
        .map(|a| windows_quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------------------------
// Running

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The elevated process ran and exited with this code.
    Ran(i32),
    /// This method is not usable here (try the next).
    Unavailable(String),
    /// The person declined or authentication failed: stop, do not try other prompts.
    Declined,
}

/// Runs `inv` through one method, with the child's output passed through.
pub fn run_method(method: Method, inv: &Invocation) -> io::Result<Outcome> {
    match method {
        #[cfg(windows)]
        Method::WindowsUac => {
            let code =
                super::windows::shell_execute_runas(&inv.exe, &windows_parameters(&inv.args))?;
            Ok(Outcome::Ran(code))
        }
        #[cfg(not(windows))]
        Method::WindowsUac => Ok(Outcome::Unavailable("Windows only".into())),
        other => {
            let argv = argv_for(other, inv);
            let output = std::process::Command::new(&argv[0])
                .args(&argv[1..])
                .status();
            let status = match output {
                Ok(s) => s,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Ok(Outcome::Unavailable(format!("{} not found", argv[0])));
                }
                Err(e) => return Err(e),
            };
            let code = status.code().unwrap_or(-1);
            Ok(match (other, code) {
                // pkexec: 126 = not authorized or dialog dismissed, 127 = could not run.
                (Method::Pkexec, 126) => Outcome::Declined,
                (Method::Pkexec, 127) => {
                    Outcome::Unavailable("pkexec could not start the program".into())
                }
                // sudo -n: exit 1 with "a password is required" means no passwordless rule: try the next method.
                (Method::SudoNonInteractive, 1) => {
                    Outcome::Unavailable("sudo needs a password (no passwordless rule)".into())
                }
                _ => Outcome::Ran(code),
            })
        }
    }
}

/// The invocation to run for `method`: the passwordless sudo route runs the root-owned copy of the
/// program (the only file the sudo rule names), every other route runs the program that is running.
pub fn invocation_for(method: Method, inv: &Invocation, helper: Option<&Path>) -> Invocation {
    match (method, helper) {
        (Method::SudoNonInteractive, Some(copy)) => Invocation::new(copy, inv.args.clone()),
        _ => inv.clone(),
    }
}

/// Tries each method in order until one runs; returns the method used and the exit code.
/// `helper` is the root-owned copy installed by `helper-install`, when there is one.
pub fn run_elevated(
    inv: &Invocation,
    forced: Option<&str>,
    helper: Option<&Path>,
) -> io::Result<(Method, i32)> {
    let env = detect_env();
    let methods = choose_methods(Os::current(), &env, forced);
    if methods.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no way to ask for administrator rights here (no polkit, no sudo, no terminal); \
             run this command from an administrator shell instead",
        ));
    }
    let mut last = String::new();
    for method in methods {
        match run_method(method, &invocation_for(method, inv, helper))? {
            Outcome::Ran(code) => return Ok((method, code)),
            Outcome::Declined => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "administrator rights were not granted",
                ));
            }
            Outcome::Unavailable(why) => last = why,
        }
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("could not get administrator rights ({last})"),
    ))
}

// ---------------------------------------------------------------------------------------------
// The elevated side: files created with the invoking user's permissions

/// The user that asked for the elevation: `SUDO_UID` / `PKEXEC_UID` (set by those tools and not
/// forgeable by an unprivileged caller), else the `--invoker-uid` argument (macOS, where the prompt
/// does not pass it on).
#[cfg(unix)]
pub fn invoker_uid(argument: Option<u32>) -> Option<u32> {
    ["SUDO_UID", "PKEXEC_UID"]
        .iter()
        .find_map(|k| std::env::var(k).ok()?.parse().ok())
        .or(argument)
}

/// Creates a file exclusively, owner-only, AS the invoking user when running as root: the kernel then
/// refuses any path that user could not create, so an elevated process never creates files for them in
/// places they cannot reach. Unprivileged callers just create the file.
#[cfg(unix)]
pub fn create_file_as(path: &Path, uid: Option<u32>) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).read(true).create_new(true).mode(0o600);
    options.custom_flags(libc::O_NOFOLLOW);
    // SAFETY: geteuid cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    match (root, uid) {
        (true, Some(uid)) if uid != 0 => {
            let _guard = DropPrivileges::to(uid)?;
            options.open(path)
        }
        _ => options.open(path),
    }
}

/// Temporarily takes the effective uid/gid of another user and restores root on drop.
#[cfg(unix)]
struct DropPrivileges {
    old_uid: libc::uid_t,
    old_gid: libc::gid_t,
}

#[cfg(unix)]
impl DropPrivileges {
    fn to(uid: u32) -> io::Result<Self> {
        // SAFETY: getpwuid returns a pointer to static storage or null; it is read immediately.
        let gid = unsafe {
            let pw = libc::getpwuid(uid);
            if pw.is_null() {
                return Err(io::Error::other("unknown invoking user"));
            }
            (*pw).pw_gid
        };
        // SAFETY: plain credential syscalls; failures are checked.
        unsafe {
            let guard = Self {
                old_uid: libc::geteuid(),
                old_gid: libc::getegid(),
            };
            if libc::setegid(gid) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::seteuid(uid) != 0 {
                let error = io::Error::last_os_error();
                libc::setegid(guard.old_gid);
                std::mem::forget(guard);
                return Err(error);
            }
            Ok(guard)
        }
    }
}

#[cfg(unix)]
impl Drop for DropPrivileges {
    fn drop(&mut self) {
        // SAFETY: restoring the credentials this guard saved; the saved set-user-id is root.
        unsafe {
            libc::seteuid(self.old_uid);
            libc::setegid(self.old_gid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(privileged: bool, display: bool, tty: bool, pkexec: bool, sudo: bool) -> Env {
        Env {
            privileged,
            graphical_session: display,
            terminal: tty,
            has_pkexec: pkexec,
            has_sudo: sudo,
        }
    }

    #[test]
    fn method_choice_is_a_pure_function_of_the_environment() {
        // Already administrator: run directly, whatever else exists.
        assert_eq!(
            choose_methods(Os::Linux, &env(true, true, true, true, true), None),
            vec![Method::AlreadyPrivileged]
        );
        // A desktop session with polkit: the passwordless sudo rule first (if any), then polkit.
        assert_eq!(
            choose_methods(Os::Linux, &env(false, true, false, true, true), None),
            vec![Method::SudoNonInteractive, Method::Pkexec]
        );
        // A terminal adds interactive sudo last.
        assert_eq!(
            choose_methods(Os::Linux, &env(false, false, true, true, true), None),
            vec![
                Method::SudoNonInteractive,
                Method::Pkexec,
                Method::SudoTerminal
            ]
        );
        // Headless without either tool: nothing to try, said plainly by the caller.
        assert!(
            choose_methods(Os::Linux, &env(false, false, false, false, false), None).is_empty()
        );
        // A headless box without a terminal never tries a password prompt.
        assert_eq!(
            choose_methods(Os::Linux, &env(false, false, false, false, true), None),
            vec![Method::SudoNonInteractive]
        );
        assert_eq!(
            choose_methods(Os::Windows, &env(false, false, false, false, false), None),
            vec![Method::WindowsUac]
        );
        assert_eq!(
            choose_methods(Os::MacOs, &env(false, false, false, false, false), None),
            vec![Method::MacAdminPrompt]
        );
    }

    #[test]
    fn the_method_can_be_forced_for_scripts_and_tests() {
        let e = env(false, true, true, true, true);
        assert_eq!(
            choose_methods(Os::Linux, &e, Some("pkexec")),
            vec![Method::Pkexec]
        );
        assert_eq!(
            choose_methods(Os::Linux, &e, Some("sudo-n")),
            vec![Method::SudoNonInteractive]
        );
        assert_eq!(
            choose_methods(Os::Linux, &e, Some("sudo")),
            vec![Method::SudoNonInteractive, Method::SudoTerminal]
        );
        assert!(choose_methods(Os::Linux, &e, Some("none")).is_empty());
        // Forcing a method that is not installed yields nothing rather than a doomed attempt.
        assert!(
            choose_methods(
                Os::Linux,
                &env(false, true, true, false, false),
                Some("pkexec")
            )
            .is_empty()
        );
    }

    #[test]
    fn quoting_survives_hostile_labels_and_paths() {
        assert_eq!(shell_quote("plain"), "'plain'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("a b; rm -rf /"), "'a b; rm -rf /'");
        assert_eq!(
            applescript_quote("say \"hi\" \\ there"),
            "\"say \\\"hi\\\" \\\\ there\""
        );
        assert_eq!(windows_quote_arg("plain"), "plain");
        assert_eq!(windows_quote_arg(""), "\"\"");
        assert_eq!(windows_quote_arg("SWITCH SD"), "\"SWITCH SD\"");
        assert_eq!(windows_quote_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(
            windows_quote_arg("C:\\Program Files\\x\\"),
            "\"C:\\Program Files\\x\\\\\""
        );
        assert_eq!(windows_quote_arg("back\\slash"), "back\\slash");
    }

    #[test]
    fn only_the_passwordless_sudo_route_runs_the_root_owned_copy() {
        let mine = Invocation::new("/home/kid/switch-sd-mgr", vec!["elevated-apply".into()]);
        let copy = Path::new("/usr/local/lib/switch-sd-mgr/switch-sd-mgr");
        let sudo = invocation_for(Method::SudoNonInteractive, &mine, Some(copy));
        assert_eq!(sudo.exe, copy);
        assert_eq!(sudo.args, mine.args);
        // Polkit and the other routes authenticate the person themselves and run what is running.
        for method in [
            Method::Pkexec,
            Method::SudoTerminal,
            Method::AlreadyPrivileged,
        ] {
            assert_eq!(invocation_for(method, &mine, Some(copy)), mine);
        }
        // With no installed copy nothing changes.
        assert_eq!(
            invocation_for(Method::SudoNonInteractive, &mine, None),
            mine
        );
    }

    #[test]
    fn argv_shapes_for_each_method() {
        let inv = Invocation::new(
            "/opt/ssm/switch-sd-mgr",
            vec!["elevated-apply".into(), "--card".into(), "MY CARD'S".into()],
        );
        assert_eq!(
            argv_for(Method::Pkexec, &inv),
            vec![
                "pkexec",
                "/opt/ssm/switch-sd-mgr",
                "elevated-apply",
                "--card",
                "MY CARD'S"
            ]
        );
        assert_eq!(
            argv_for(Method::SudoNonInteractive, &inv)[..4],
            ["sudo", "-n", "--", "/opt/ssm/switch-sd-mgr"]
        );
        let mac = argv_for(Method::MacAdminPrompt, &inv);
        assert_eq!(mac[0], "osascript");
        assert_eq!(
            mac[2],
            "do shell script \"'/opt/ssm/switch-sd-mgr' 'elevated-apply' '--card' 'MY CARD'\\\\''S'\" with administrator privileges"
        );
        let win = argv_for(
            Method::WindowsUac,
            &Invocation::new(
                "C:\\ssm\\switch-sd-mgr.exe",
                vec![
                    "elevated-apply".into(),
                    "--card".into(),
                    "SWITCH TEST".into(),
                ],
            ),
        );
        assert_eq!(win[1], "elevated-apply --card \"SWITCH TEST\"");
        assert_eq!(
            argv_for(Method::AlreadyPrivileged, &inv)[0],
            "/opt/ssm/switch-sd-mgr"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_invoking_user_is_taken_from_the_tool_that_elevated_not_from_the_caller() {
        // SAFETY of env mutation: single-threaded within this test's use; keys are test-specific here.
        let none = invoker_uid(Some(1234));
        // When neither tool variable is set the argument is used.
        if std::env::var("SUDO_UID").is_err() && std::env::var("PKEXEC_UID").is_err() {
            assert_eq!(none, Some(1234));
        }
    }

    #[cfg(unix)]
    #[test]
    fn files_are_created_exclusively_owner_only_and_never_through_a_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ssm-elevate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("undo");
        let f = create_file_as(&file, None).unwrap();
        drop(f);
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(create_file_as(&file, None).is_err(), "never overwrites");
        std::os::unix::fs::symlink(&file, dir.join("link")).unwrap();
        assert!(
            create_file_as(&dir.join("link"), None).is_err(),
            "never follows a symlink"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
